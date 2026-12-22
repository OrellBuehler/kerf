//! The Chat Completions format, which most servers that are not Anthropic's speak: the loop's request said in it,
//! and its stream told back as the Messages API's events. The conversation stays in the Messages API's shape; a
//! block this format does not know is left out of the request.
//!
//! A server's reasoning (`reasoning_content`, `reasoning`, `reasoning_details`) is not shown; it is kept with the
//! turn in a block of its own and sent back under the name it came with, which DeepSeek requires of a request that
//! carries tools and OpenRouter asks for.

use std::collections::HashSet;

use serde_json::{json, Map, Value};

use super::api::RequestSpec;
use super::provider::{name_for_wire, stream_error};

const REASONING: &str = "chat_reasoning";
/// The places of an answer's blocks: reasoning first, as it comes first, then the words, then the calls.
const REASONING_AT: usize = 0;
const TEXT_AT: usize = 1;
const CALLS_AT: usize = 2;

// ---- the request --------------------------------------------------------------

fn words(text: impl Into<String>) -> Value {
    json!({ "type": "text", "text": text.into() })
}

fn picture(block: &Value) -> Value {
    let source = &block["source"];
    let url = format!(
        "data:{};base64,{}",
        source["media_type"].as_str().unwrap_or(""),
        source["data"].as_str().unwrap_or("")
    );
    json!({ "type": "image_url", "image_url": { "url": url } })
}

/// A tool result's text, and the pictures it holds (a tool message takes none).
fn result_parts(content: &Value) -> (String, Vec<Value>) {
    if let Some(text) = content.as_str() {
        return (text.to_string(), Vec::new());
    }
    let mut text = Vec::new();
    let mut pictures = Vec::new();
    for block in content.as_array().into_iter().flatten() {
        match block["type"].as_str() {
            Some("text") => text.extend(block["text"].as_str()),
            Some("image") => pictures.push(picture(block)),
            _ => {}
        }
    }
    (text.join("\n"), pictures)
}

/// A user message: the tool results become `tool` messages, and the pictures they carry, with the user's own
/// words, one `user` message after all of them.
fn user_message(message: &Value, out: &mut Vec<Value>) {
    let Some(blocks) = message["content"].as_array() else {
        out.push(json!({ "role": "user", "content": message["content"] }));
        return;
    };
    let mut pictures = Vec::new();
    let mut own = Vec::new();
    for block in blocks {
        match block["type"].as_str() {
            Some("tool_result") => {
                let id = block["tool_use_id"].as_str().unwrap_or("");
                let (mut text, found) = result_parts(&block["content"]);
                if text.is_empty() {
                    text = "(the result is in the pictures that follow)".to_string();
                }
                if block["is_error"] == true {
                    text = format!("Error: {text}");
                }
                out.push(json!({ "role": "tool", "tool_call_id": id, "content": text }));
                if !found.is_empty() {
                    pictures.push(words(format!("Pictures from the tool call {id}:")));
                    pictures.extend(found);
                }
            }
            Some("text") => own.push(words(block["text"].as_str().unwrap_or(""))),
            Some("image") => pictures.push(picture(block)),
            _ => {}
        }
    }
    if pictures.is_empty() {
        // Plain words as a string, which every server takes.
        let text: Vec<&str> = own.iter().filter_map(|part| part["text"].as_str()).collect();
        if !text.is_empty() {
            out.push(json!({ "role": "user", "content": text.join("\n\n") }));
        }
        return;
    }
    pictures.extend(own);
    out.push(json!({ "role": "user", "content": pictures }));
}

fn assistant_message(message: &Value) -> Value {
    let mut text = Vec::new();
    let mut calls = Vec::new();
    let mut reasoning = Map::new();
    match message["content"].as_array() {
        Some(blocks) => {
            for block in blocks {
                match block["type"].as_str() {
                    Some("text") => text.extend(block["text"].as_str()),
                    Some("tool_use") => calls.push(json!({
                        "id": block["id"],
                        "type": "function",
                        "function": {
                            "name": name_for_wire(block["name"].as_str().unwrap_or("")),
                            "arguments": block.get("input").cloned().unwrap_or_else(|| json!({})).to_string(),
                        },
                    })),
                    Some(REASONING) => {
                        if let Some(kept) = block.as_object() {
                            reasoning.extend(kept.iter().filter(|(k, _)| *k != "type").map(|(k, v)| (k.clone(), v.clone())));
                        }
                    }
                    _ => {}
                }
            }
        }
        None => text.extend(message["content"].as_str()),
    }
    let mut out = json!({ "role": "assistant", "content": text.join("\n\n") });
    if !calls.is_empty() {
        if text.is_empty() {
            out["content"] = Value::Null;
        }
        out["tool_calls"] = Value::Array(calls);
    }
    for (name, value) in reasoning {
        out[name] = value;
    }
    out
}

pub(crate) fn request_body(spec: &RequestSpec) -> Value {
    let mut messages = vec![json!({ "role": "system", "content": spec.system })];
    for message in spec.messages {
        match message["role"].as_str() {
            Some("assistant") => messages.push(assistant_message(message)),
            _ => user_message(message, &mut messages),
        }
    }
    let tools: Vec<Value> = spec
        .tools
        .iter()
        .filter(|tool| tool["input_schema"].is_object())
        .map(|tool| {
            json!({
                "type": "function",
                "function": { "name": tool["name"], "description": tool["description"], "parameters": tool["input_schema"] },
            })
        })
        .collect();
    let mut body = json!({
        "model": spec.model,
        "stream": true,
        "stream_options": { "include_usage": true },
        "messages": messages,
    });
    if !tools.is_empty() {
        body["tools"] = Value::Array(tools);
    }
    body
}

// ---- the stream ---------------------------------------------------------------

#[derive(Debug, Default)]
struct Call {
    index: Option<u64>,
    id: String,
    name: String,
    arguments: String,
}

fn whole(arguments: &str) -> bool {
    serde_json::from_str::<Value>(arguments).is_ok_and(|v| v.is_object())
}

#[derive(Default)]
struct Reasoning {
    content: String,
    plain: String,
    details: Vec<Value>,
}

impl Reasoning {
    fn push(&mut self, delta: &Value) {
        self.content.push_str(delta["reasoning_content"].as_str().unwrap_or(""));
        self.plain.push_str(delta["reasoning"].as_str().unwrap_or(""));
        for piece in delta["reasoning_details"].as_array().into_iter().flatten() {
            self.detail(piece);
        }
    }

    /// Fragments of one detail (same type and index, and not two ids) are one detail.
    fn detail(&mut self, piece: &Value) {
        let id = |detail: &Value| detail["id"].as_str().filter(|id| !id.is_empty()).map(str::to_string);
        let same = self.details.last_mut().filter(|last| {
            last["type"] == piece["type"]
                && last["index"] == piece["index"]
                && id(last).zip(id(piece)).is_none_or(|(a, b)| a == b)
        });
        let (Some(last), Some(piece_fields)) = (same, piece.as_object()) else {
            self.details.push(piece.clone());
            return;
        };
        for (name, value) in piece_fields {
            if matches!(name.as_str(), "text" | "summary" | "data") {
                let so_far = last[name].as_str().unwrap_or("");
                if let Some(more) = value.as_str() {
                    last[name] = Value::String(format!("{so_far}{more}"));
                }
            } else if last[name].is_null() {
                last[name] = value.clone();
            }
        }
    }

    fn block(&mut self) -> Option<Value> {
        let (name, value) = if !self.details.is_empty() {
            ("reasoning_details", Value::Array(std::mem::take(&mut self.details)))
        } else if !self.content.is_empty() {
            ("reasoning_content", Value::String(std::mem::take(&mut self.content)))
        } else if !self.plain.is_empty() {
            ("reasoning", Value::String(std::mem::take(&mut self.plain)))
        } else {
            return None;
        };
        let mut block = json!({ "type": REASONING });
        block[name] = value;
        Some(block)
    }
}

/// One answer's chunks, told as Messages API events. Tolerant of what compatible servers get wrong: a call in one
/// chunk or many, `index`, `id` and `name` missing or repeated, `stop` with calls, no usage and no `[DONE]`.
pub(crate) struct Translator {
    /// The call ids the conversation already holds: a new call gets another when its own is one of them.
    used: HashSet<String>,
    started: bool,
    text_open: bool,
    calls: Vec<Call>,
    reasoning: Reasoning,
    finish_reason: Option<String>,
    usage: Value,
}

fn start(index: usize, block: Value) -> Value {
    json!({ "type": "content_block_start", "index": index, "content_block": block })
}

fn stop(index: usize) -> Value {
    json!({ "type": "content_block_stop", "index": index })
}

impl Translator {
    pub(crate) fn new(spec: &RequestSpec) -> Self {
        let used = spec
            .messages
            .iter()
            .flat_map(|m| m["content"].as_array().into_iter().flatten())
            .filter(|block| block["type"] == "tool_use")
            .filter_map(|block| block["id"].as_str().map(str::to_string))
            .collect();
        Self {
            used,
            started: false,
            text_open: false,
            calls: Vec::new(),
            reasoning: Reasoning::default(),
            finish_reason: None,
            usage: Value::Null,
        }
    }

    pub(crate) fn push(&mut self, chunk: &Value) -> Vec<Value> {
        let mut out = Vec::new();
        if let Some(error) = chunk.get("error").filter(|e| !e.is_null()) {
            // Once the answer has said it is over, there is nothing left of it to lose.
            if self.finish_reason.is_none() {
                out.push(stream_error(error));
            }
            return out;
        }
        if !self.started {
            self.started = true;
            out.push(json!({ "type": "message_start", "message": { "usage": {} } }));
        }
        if let Some(usage) = chunk.get("usage").filter(|u| u.is_object()) {
            self.usage = usage.clone();
        }
        let Some(choice) = chunk["choices"].get(0) else {
            return out;
        };
        let delta = &choice["delta"];
        self.reasoning.push(delta);
        self.text(&delta["content"], &mut out);
        self.text(&delta["refusal"], &mut out);
        for call in delta["tool_calls"].as_array().into_iter().flatten() {
            self.call(call);
        }
        if delta["function_call"].is_object() {
            self.call(&json!({ "index": 0, "function": delta["function_call"] }));
        }
        // An empty one says nothing: some servers put it in every chunk.
        if let Some(reason) = choice["finish_reason"].as_str().filter(|r| !r.is_empty()) {
            if reason == "error" {
                out.push(stream_error(
                    &json!({ "message": "the server ended the answer with an error" }),
                ));
            }
            self.finish_reason = Some(reason.to_string());
        }
        out
    }

    /// Words of the answer: a string, or a list of parts of which only the text ones are words.
    fn text(&mut self, content: &Value, out: &mut Vec<Value>) {
        let text = match content {
            Value::String(text) => text.clone(),
            Value::Array(parts) => parts
                .iter()
                .filter(|p| p["type"] == "text")
                .filter_map(|p| p["text"].as_str())
                .collect(),
            _ => return,
        };
        if text.is_empty() {
            return;
        }
        if !self.text_open {
            self.text_open = true;
            out.push(start(TEXT_AT, json!({ "type": "text", "text": "" })));
        }
        out.push(json!({ "type": "content_block_delta", "index": TEXT_AT, "delta": { "type": "text_delta", "text": text } }));
    }

    /// The call a piece belongs to, or `None` when it begins one.
    fn belongs(&self, index: Option<u64>, id: Option<&str>, name: Option<&str>, arguments: &str) -> Option<usize> {
        let at = match (index, id) {
            (Some(index), _) => self.calls.iter().rposition(|c| c.index == Some(index)),
            (None, Some(id)) => self.calls.iter().rposition(|c| c.id == id),
            (None, None) => self.calls.len().checked_sub(1),
        }?;
        let call = &self.calls[at];
        match id {
            Some(id) if call.id == id => Some(at),
            Some(_) if !call.id.is_empty() => None,
            Some(_) => Some(at),
            None => {
                let other = name.is_some_and(|n| !call.name.is_empty() && call.name != n);
                // Its name again after arguments that are already whole is the next call of the same tool.
                let again = name.is_some() && !arguments.is_empty() && whole(&call.arguments);
                (!other && !again).then_some(at)
            }
        }
    }

    fn call(&mut self, entry: &Value) {
        let index = entry["index"].as_u64();
        let id = entry["id"].as_str().filter(|s| !s.is_empty());
        let name = entry["function"]["name"].as_str().filter(|s| !s.is_empty());
        let arguments = match &entry["function"]["arguments"] {
            Value::String(text) => text.clone(),
            Value::Null => String::new(),
            other => other.to_string(),
        };
        let at = match self.belongs(index, id, name, &arguments) {
            Some(at) => at,
            None => {
                self.calls.push(Call {
                    index,
                    ..Call::default()
                });
                self.calls.len() - 1
            }
        };
        let call = &mut self.calls[at];
        if call.id.is_empty() {
            call.id = id.unwrap_or_default().to_string();
        }
        if call.name.is_empty() {
            call.name = name.unwrap_or_default().to_string();
        }
        call.arguments.push_str(&arguments);
    }

    /// The end of the stream. Without a finish reason the answer was cut off, and nothing more is said, so the
    /// loop treats it so.
    pub(crate) fn finish(&mut self) -> Vec<Value> {
        let Some(reason) = self.finish_reason.take() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Some(block) = self.reasoning.block() {
            out.extend([start(REASONING_AT, block), stop(REASONING_AT)]);
        }
        if self.text_open {
            out.push(stop(TEXT_AT));
        }
        let calls: Vec<Call> = std::mem::take(&mut self.calls)
            .into_iter()
            .filter(|c| !c.name.is_empty())
            .collect();
        let called = !calls.is_empty();
        for (n, call) in calls.into_iter().enumerate() {
            let id = if call.id.is_empty() || self.used.contains(&call.id) {
                format!("call_{}", uuid::Uuid::new_v4().simple())
            } else {
                call.id
            };
            self.used.insert(id.clone());
            let at = CALLS_AT + n;
            out.push(start(
                at,
                json!({ "type": "tool_use", "id": id, "name": call.name, "input": {} }),
            ));
            out.push(json!({
                "type": "content_block_delta", "index": at,
                "delta": { "type": "input_json_delta", "partial_json": call.arguments },
            }));
            out.push(stop(at));
        }
        let stop_reason = match reason.as_str() {
            "length" => "max_tokens",
            "content_filter" => "refusal",
            _ if called => "tool_use",
            _ => "end_turn",
        };
        out.push(json!({ "type": "message_delta", "delta": { "stop_reason": stop_reason }, "usage": usage_of(&self.usage) }));
        out.push(json!({ "type": "message_stop" }));
        out
    }
}

/// The counts in the Messages API's names: its input tokens are the ones not read from a cache.
fn usage_of(usage: &Value) -> Value {
    if !usage.is_object() {
        return json!({});
    }
    let cached = usage["prompt_tokens_details"]["cached_tokens"]
        .as_u64()
        .or_else(|| usage["prompt_cache_hit_tokens"].as_u64())
        .unwrap_or(0);
    json!({
        "input_tokens": usage["prompt_tokens"].as_u64().unwrap_or(0).saturating_sub(cached),
        "output_tokens": usage["completion_tokens"].as_u64().unwrap_or(0),
        "cache_read_input_tokens": cached,
        "cache_creation_input_tokens": 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::api::{Accumulator, ErrorKind, ModelTurn, StopReason};

    fn spec<'a>(messages: &'a [Value], tools: &'a [Value]) -> RequestSpec<'a> {
        RequestSpec {
            model: "qwen3:4b",
            system: "be brief",
            tools,
            messages,
        }
    }

    fn image(data: &str) -> Value {
        json!({ "type": "image", "source": { "type": "base64", "media_type": "image/jpeg", "data": data } })
    }

    #[test]
    fn a_conversation_with_parallel_calls_an_error_and_pictures_is_said_as_chat_messages() {
        let messages = [
            json!({ "role": "user", "content": "trim it" }),
            json!({ "role": "assistant", "content": [
                { "type": "text", "text": "Looking." },
                { "type": "thinking", "thinking": "", "signature": "s" },
                { "type": "tool_use", "id": "call_1", "name": "get_frame", "input": { "time": 2.0 } },
                { "type": "tool_use", "id": "call_2", "name": "split.at", "input": {} },
            ] }),
            json!({ "role": "user", "content": [
                { "type": "tool_result", "tool_use_id": "call_1", "content": [{ "type": "text", "text": "a frame" }, image("QUJD")] },
                { "type": "tool_result", "tool_use_id": "call_2", "is_error": true, "content": [{ "type": "text", "text": "no clip" }] },
                { "type": "text", "text": "and be quick" },
            ] }),
            json!({ "role": "assistant", "content": [{ "type": "text", "text": "Done." }] }),
            json!({ "role": "user", "content": "thanks" }),
        ];
        let tools = [
            json!({ "name": "get_frame", "description": "a frame", "input_schema": { "type": "object" } }),
            json!({ "type": "tool_search_tool_regex_20251119", "name": "tool_search_tool_regex" }),
        ];
        let body = request_body(&spec(&messages, &tools));
        assert_eq!(
            body,
            json!({
                "model": "qwen3:4b",
                "stream": true,
                "stream_options": { "include_usage": true },
                "messages": [
                    { "role": "system", "content": "be brief" },
                    { "role": "user", "content": "trim it" },
                    { "role": "assistant", "content": "Looking.", "tool_calls": [
                        { "id": "call_1", "type": "function", "function": { "name": "get_frame", "arguments": "{\"time\":2.0}" } },
                        { "id": "call_2", "type": "function", "function": { "name": "split_at", "arguments": "{}" } },
                    ] },
                    { "role": "tool", "tool_call_id": "call_1", "content": "a frame" },
                    { "role": "tool", "tool_call_id": "call_2", "content": "Error: no clip" },
                    { "role": "user", "content": [
                        { "type": "text", "text": "Pictures from the tool call call_1:" },
                        { "type": "image_url", "image_url": { "url": "data:image/jpeg;base64,QUJD" } },
                        { "type": "text", "text": "and be quick" },
                    ] },
                    { "role": "assistant", "content": "Done." },
                    { "role": "user", "content": "thanks" },
                ],
                "tools": [
                    { "type": "function", "function": { "name": "get_frame", "description": "a frame", "parameters": { "type": "object" } } },
                ],
            }),
            "no token limit, temperature or reasoning field, and nothing this format does not know"
        );
        assert!(request_body(&spec(&messages, &[])).get("tools").is_none());
    }

    #[test]
    fn words_after_results_without_pictures_are_one_plain_message_and_a_picture_alone_is_still_answered() {
        let messages = [json!({ "role": "user", "content": [
            { "type": "tool_result", "tool_use_id": "c1", "content": [image("QUJD")] },
            { "type": "text", "text": "[an earlier image was removed]" },
        ] })];
        let sent = request_body(&spec(&messages, &[]))["messages"].clone();
        assert_eq!(sent[1]["content"], "(the result is in the pictures that follow)");
        assert_eq!(sent[2]["content"].as_array().unwrap().len(), 3);

        let messages = [json!({ "role": "user", "content": [
            { "type": "tool_result", "tool_use_id": "c1", "content": [{ "type": "text", "text": "ok" }] },
            { "type": "text", "text": "one" },
            { "type": "text", "text": "two" },
        ] })];
        let sent = request_body(&spec(&messages, &[]))["messages"].clone();
        assert_eq!(sent[2], json!({ "role": "user", "content": "one\n\ntwo" }));
    }

    #[test]
    fn reasoning_is_sent_back_under_the_name_it_came_with() {
        for (name, value) in [
            ("reasoning_content", json!("because")),
            ("reasoning", json!("because")),
            (
                "reasoning_details",
                json!([{ "type": "reasoning.text", "text": "because", "index": 0 }]),
            ),
        ] {
            let mut block = json!({ "type": REASONING });
            block[name] = value.clone();
            let messages = [json!({ "role": "assistant", "content": [
                block,
                { "type": "tool_use", "id": "c1", "name": "split", "input": {} },
            ] })];
            let sent = request_body(&spec(&messages, &[]))["messages"][1].clone();
            assert_eq!(sent[name], value, "{name}");
            assert_eq!(sent["content"], Value::Null);
        }
    }

    /// The chunks folded through the translator into the loop's answer, as `chat.rs` does it.
    fn answer(history: &[Value], chunks: Vec<Value>) -> (Result<ModelTurn, ErrorKind>, String) {
        let mut translator = Translator::new(&spec(history, &[]));
        let mut acc = Accumulator::default();
        let mut shown = String::new();
        let mut failed = None;
        let mut events: Vec<Value> = chunks.iter().flat_map(|c| translator.push(c)).collect();
        events.extend(translator.finish());
        for event in events {
            match acc.push(&event) {
                Ok(Some(crate::agent::api::Delta::Text { text, .. })) => shown.push_str(&text),
                Ok(None) => {}
                Err(e) => failed = failed.or(Some(e.kind)),
            }
        }
        let turn = match failed {
            Some(kind) => Err(kind),
            None => acc.finish().map_err(|e| e.kind),
        };
        (turn, shown)
    }

    fn delta(delta: Value) -> Value {
        json!({ "choices": [{ "index": 0, "delta": delta, "finish_reason": null }] })
    }

    #[test]
    fn what_follows_a_finish_reason_cannot_spoil_the_answer_and_an_empty_one_is_none() {
        let late = json!({ "error": { "message": "late" } });
        let (turn, shown) = answer(&[], vec![delta(json!({ "content": "Done." })), finish("stop"), late]);
        assert_eq!((turn.unwrap().stop_reason, shown.as_str()), (StopReason::EndTurn, "Done."));
        let half = json!({ "choices": [{ "delta": { "content": "half" }, "finish_reason": "" }] });
        let (turn, _) = answer(&[], vec![half]);
        assert_eq!(turn.unwrap_err(), ErrorKind::CutOff);
    }

    fn finish(reason: &str) -> Value {
        json!({ "choices": [{ "index": 0, "delta": {}, "finish_reason": reason }] })
    }

    fn calls(turn: &ModelTurn) -> Vec<(String, String, Value)> {
        turn.tool_uses().into_iter().map(|u| (u.id, u.name, u.input)).collect()
    }

    #[test]
    fn text_and_arguments_split_anywhere_are_put_together() {
        let (turn, shown) = answer(
            &[],
            vec![
                delta(json!({ "role": "assistant", "content": "" })),
                delta(json!({ "content": "Cut" })),
                delta(json!({ "content": "ting." })),
                delta(
                    json!({ "tool_calls": [{ "index": 0, "id": "call_a", "type": "function", "function": { "name": "split", "arguments": "" } }] }),
                ),
                delta(
                    json!({ "tool_calls": [{ "index": 1, "id": "call_b", "function": { "name": "list_assets", "arguments": "{}" } }] }),
                ),
                delta(json!({ "tool_calls": [{ "index": 0, "function": { "arguments": "{\"clip" } }] })),
                delta(json!({ "tool_calls": [{ "index": 0, "function": { "arguments": "_id\":\"c1\"}" } }] })),
                finish("tool_calls"),
                json!({ "choices": [], "usage": { "prompt_tokens": 100, "completion_tokens": 7, "prompt_tokens_details": { "cached_tokens": 60 } } }),
            ],
        );
        let turn = turn.unwrap();
        assert_eq!(shown, "Cutting.");
        assert_eq!(turn.text(), "Cutting.");
        assert_eq!(turn.stop_reason, StopReason::ToolUse);
        assert_eq!(
            calls(&turn),
            vec![
                ("call_a".into(), "split".into(), json!({ "clip_id": "c1" })),
                ("call_b".into(), "list_assets".into(), json!({})),
            ]
        );
        assert_eq!(
            (
                turn.usage.input_tokens,
                turn.usage.cache_read_input_tokens,
                turn.usage.output_tokens
            ),
            (40, 60, 7)
        );
    }

    #[test]
    fn a_whole_call_in_one_chunk_missing_index_id_or_name_and_stop_with_calls_all_run() {
        // Index 0 for every call, no ids, and `stop`.
        let (turn, _) = answer(
            &[],
            vec![
                delta(json!({ "tool_calls": [{ "index": 0, "function": { "name": "split", "arguments": "{\"at\":1}" } }] })),
                delta(json!({ "tool_calls": [{ "index": 0, "function": { "name": "split", "arguments": "{\"at\":2}" } }] })),
                delta(
                    json!({ "tool_calls": [{ "index": 0, "id": "", "function": { "name": "trim", "arguments": { "at": 3 } } }] }),
                ),
                finish("stop"),
            ],
        );
        let turn = turn.unwrap();
        assert_eq!(turn.stop_reason, StopReason::ToolUse);
        let found = calls(&turn);
        assert_eq!(
            found.iter().map(|c| (c.1.as_str(), c.2.clone())).collect::<Vec<_>>(),
            vec![
                ("split", json!({ "at": 1 })),
                ("split", json!({ "at": 2 })),
                ("trim", json!({ "at": 3 }))
            ]
        );
        assert!(
            found.iter().all(|c| c.0.starts_with("call_")) && found[0].0 != found[1].0,
            "{found:?}"
        );

        // No index at all; the name, then the id again, on later pieces of the same call.
        let (turn, _) = answer(
            &[],
            vec![
                delta(json!({ "tool_calls": [{ "id": "x1", "function": { "name": "split", "arguments": "{\"at\"" } }] })),
                delta(json!({ "tool_calls": [{ "id": "x1", "function": { "name": "split", "arguments": ":1" } }] })),
                delta(json!({ "tool_calls": [{ "function": { "arguments": "}" } }] })),
                delta(json!({ "tool_calls": [{ "id": "x2", "function": { "name": "split", "arguments": "{}" } }] })),
                delta(json!({ "tool_calls": [{ "function": { "name": "trim", "arguments": "{}" } }] })),
                finish("tool_calls"),
            ],
        );
        assert_eq!(
            calls(&turn.unwrap())
                .iter()
                .map(|c| (c.1.clone(), c.2.clone()))
                .collect::<Vec<_>>(),
            vec![
                ("split".to_string(), json!({ "at": 1 })),
                ("split".to_string(), json!({})),
                ("trim".to_string(), json!({}))
            ]
        );

        // A legacy `function_call`, and a call without a name, which cannot be run.
        let (turn, _) = answer(
            &[],
            vec![
                delta(json!({ "function_call": { "name": "split", "arguments": "{}" } })),
                delta(json!({ "tool_calls": [{ "index": 7, "function": { "arguments": "{}" } }] })),
                finish("function_call"),
            ],
        );
        assert_eq!(calls(&turn.unwrap()).len(), 1);
    }

    #[test]
    fn a_call_id_the_conversation_already_holds_is_given_another() {
        let history =
            [json!({ "role": "assistant", "content": [{ "type": "tool_use", "id": "call_0", "name": "split", "input": {} }] })];
        let (turn, _) = answer(
            &history,
            vec![
                delta(
                    json!({ "tool_calls": [{ "index": 0, "id": "call_0", "function": { "name": "split", "arguments": "{}" } }] }),
                ),
                finish("tool_calls"),
            ],
        );
        let found = calls(&turn.unwrap());
        assert_ne!(found[0].0, "call_0", "rows and results are told apart by it");
    }

    #[test]
    fn the_endings_other_than_a_finished_answer() {
        let (turn, _) = answer(&[], vec![delta(json!({ "content": "half" })), finish("length")]);
        assert_eq!(turn.unwrap().stop_reason, StopReason::MaxTokens);
        let (turn, _) = answer(&[], vec![finish("content_filter")]);
        assert_eq!(turn.unwrap().stop_reason, StopReason::Refusal);
        // No usage and nothing after the finish reason: complete.
        let (turn, _) = answer(&[], vec![delta(json!({ "content": "ok" })), finish("eos_token")]);
        let turn = turn.unwrap();
        assert_eq!(turn.stop_reason, StopReason::EndTurn);
        assert_eq!(turn.usage.output_tokens, 0);
        // A refusal's words are the answer's.
        let (turn, _) = answer(&[], vec![delta(json!({ "refusal": "I will not." })), finish("stop")]);
        assert_eq!(turn.unwrap().text(), "I will not.");
        // No finish reason at all: the stream was cut.
        let (turn, _) = answer(&[], vec![delta(json!({ "content": "half" }))]);
        assert_eq!(turn.unwrap_err(), ErrorKind::CutOff);
        let (turn, _) = answer(&[], vec![]);
        assert_eq!(turn.unwrap_err(), ErrorKind::CutOff);
    }

    #[test]
    fn an_error_in_the_stream_is_an_error_of_its_kind() {
        for (error, kind) in [
            (json!({ "message": "busy", "code": 429 }), ErrorKind::RateLimited),
            (json!({ "message": "busy", "code": "overloaded" }), ErrorKind::Overloaded),
            (
                json!({ "message": "too long", "code": "context_length_exceeded" }),
                ErrorKind::TooLarge,
            ),
            (
                json!({ "message": "bad", "type": "invalid_request_error" }),
                ErrorKind::BadRequest,
            ),
            (json!("it broke"), ErrorKind::Server),
        ] {
            let (turn, _) = answer(&[], vec![delta(json!({ "content": "par" })), json!({ "error": error })]);
            assert_eq!(turn.unwrap_err(), kind, "{error}");
        }
        let (turn, _) = answer(&[], vec![finish("error")]);
        assert_eq!(turn.unwrap_err(), ErrorKind::Server);
    }

    #[test]
    fn reasoning_is_kept_apart_from_the_words_and_its_fragments_are_put_together() {
        let (turn, shown) = answer(
            &[],
            vec![
                delta(
                    json!({ "reasoning": "th", "reasoning_details": [{ "type": "reasoning.text", "text": "th", "index": 0 }] }),
                ),
                delta(
                    json!({ "reasoning": "ink", "reasoning_details": [{ "type": "reasoning.text", "text": "ink", "index": 0 }] }),
                ),
                delta(json!({ "reasoning_details": [{ "type": "reasoning.text", "signature": "sig", "index": 0 }] })),
                delta(json!({ "content": "Answer." })),
                finish("stop"),
            ],
        );
        let turn = turn.unwrap();
        assert_eq!(shown, "Answer.");
        assert_eq!(
            turn.content[0],
            json!({ "type": REASONING, "reasoning_details": [{ "type": "reasoning.text", "text": "think", "index": 0, "signature": "sig" }] })
        );
        // Alike but for their ids: two details, neither one's data run into the other's.
        let one = json!({ "type": "reasoning.encrypted", "id": "rs_1", "data": "AAA", "index": 0 });
        let two = json!({ "type": "reasoning.encrypted", "id": "rs_2", "data": "BBB", "index": 0 });
        let (turn, _) = answer(
            &[],
            vec![delta(json!({ "reasoning_details": [one, two] })), finish("stop")],
        );
        assert_eq!(turn.unwrap().content[0]["reasoning_details"], json!([one, two]));
        let (turn, _) = answer(&[], vec![delta(json!({ "reasoning_content": "hm" })), finish("stop")]);
        assert_eq!(
            turn.unwrap().content,
            vec![json!({ "type": REASONING, "reasoning_content": "hm" })]
        );
    }

    #[test]
    fn words_in_parts_leave_out_what_is_not_words() {
        let (turn, _) = answer(
            &[],
            vec![
                delta(json!({ "content": [{ "type": "thinking", "thinking": "x" }, { "type": "text", "text": "Hi" }] })),
                finish("stop"),
            ],
        );
        assert_eq!(turn.unwrap().text(), "Hi");
    }
}
