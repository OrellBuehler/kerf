//! The Responses format, which OpenAI's own current models need for tool calls: the loop's request said in it, and
//! its stream told back as the Messages API's events.
//!
//! Nothing is stored on the server's side (`store: false`), so every item of an answer is replayed as it came,
//! its encrypted reasoning included. Each is kept whole in a block of a type only this format reads
//! (`responses_item`), beside the `text` and `tool_use` blocks the loop works with.

use std::collections::{BTreeMap, HashSet};

use serde_json::{json, Value};

use super::api::RequestSpec;
use super::provider::{name_for_wire, stream_error};

const ITEM: &str = "responses_item";

// ---- the request --------------------------------------------------------------

fn picture(block: &Value) -> Value {
    let source = &block["source"];
    let url = format!(
        "data:{};base64,{}",
        source["media_type"].as_str().unwrap_or(""),
        source["data"].as_str().unwrap_or("")
    );
    json!({ "type": "input_image", "image_url": url, "detail": "auto" })
}

fn input_text(text: &str) -> Value {
    json!({ "type": "input_text", "text": text })
}

/// What a tool answered: its text, or a list of parts when there are pictures (which an output takes).
fn output(block: &Value) -> Value {
    let content = &block["content"];
    let mut text: Vec<&str> = content.as_str().into_iter().collect();
    let mut pictures = Vec::new();
    for part in content.as_array().into_iter().flatten() {
        match part["type"].as_str() {
            Some("text") => text.extend(part["text"].as_str()),
            Some("image") => pictures.push(picture(part)),
            _ => {}
        }
    }
    let mut text = text.join("\n");
    if block["is_error"] == true {
        text = format!("Error: {text}");
    }
    if pictures.is_empty() {
        return Value::String(text);
    }
    if !text.is_empty() {
        pictures.insert(0, input_text(&text));
    }
    Value::Array(pictures)
}

/// A user message: each tool result an item of its own, then the user's words and pictures.
fn user_items(message: &Value, input: &mut Vec<Value>) {
    let Some(blocks) = message["content"].as_array() else {
        input.push(json!({ "type": "message", "role": "user", "content": message["content"] }));
        return;
    };
    let mut own = Vec::new();
    for block in blocks {
        match block["type"].as_str() {
            Some("tool_result") => input.push(json!({
                "type": "function_call_output",
                "call_id": block["tool_use_id"],
                "output": output(block),
            })),
            Some("text") => own.push(input_text(block["text"].as_str().unwrap_or(""))),
            Some("image") => own.push(picture(block)),
            _ => {}
        }
    }
    if !own.is_empty() {
        input.push(json!({ "type": "message", "role": "user", "content": own }));
    }
}

fn said(text: &str) -> Value {
    json!({
        "type": "message",
        "role": "assistant",
        "status": "completed",
        "content": [{ "type": "output_text", "text": text, "annotations": [] }],
    })
}

fn assistant_items(message: &Value, input: &mut Vec<Value>) {
    let Some(blocks) = message["content"].as_array() else {
        input.extend(message["content"].as_str().map(said));
        return;
    };
    let kept: Vec<&Value> = blocks.iter().filter(|b| b["type"] == ITEM).map(|b| &b["item"]).collect();
    if !kept.is_empty() {
        // Reasoning is refused without what it led to: one that ends a turn (an answer cut short) is left out.
        let upto = kept.iter().rposition(|i| i["type"] != "reasoning").map_or(0, |at| at + 1);
        input.extend(kept[..upto].iter().map(|item| {
            let mut item = (*item).clone();
            if item["type"] == "function_call" {
                item["name"] = Value::String(name_for_wire(item["name"].as_str().unwrap_or("")));
            }
            item
        }));
        return;
    }
    for block in blocks {
        match block["type"].as_str() {
            Some("text") => input.extend(block["text"].as_str().map(said)),
            Some("tool_use") => input.push(json!({
                "type": "function_call",
                "call_id": block["id"],
                "name": name_for_wire(block["name"].as_str().unwrap_or("")),
                "arguments": block.get("input").cloned().unwrap_or_else(|| json!({})).to_string(),
            })),
            _ => {}
        }
    }
}

pub(crate) fn request_body(spec: &RequestSpec) -> Value {
    let mut input = Vec::new();
    for message in spec.messages {
        match message["role"].as_str() {
            Some("assistant") => assistant_items(message, &mut input),
            _ => user_items(message, &mut input),
        }
    }
    // `strict` is said outright: left out, a server may hold a schema to rules Kerf's are not written for.
    let tools: Vec<Value> = spec
        .tools
        .iter()
        .filter(|tool| tool["input_schema"].is_object())
        .map(|tool| {
            json!({
                "type": "function",
                "name": tool["name"],
                "description": tool["description"],
                "parameters": tool["input_schema"],
                "strict": false,
            })
        })
        .collect();
    let mut body = json!({
        "model": spec.model,
        "instructions": spec.system,
        "input": input,
        "stream": true,
        "store": false,
        "include": ["reasoning.encrypted_content"],
    });
    if !tools.is_empty() {
        body["tools"] = Value::Array(tools);
    }
    body
}

// ---- the stream ---------------------------------------------------------------

/// What has been heard of one output item.
#[derive(Default)]
struct Heard {
    /// The item's id, where the events before it was whole named one.
    id: String,
    /// The words streamed so far, in a block that is open while this is not empty and the item is not done.
    words: String,
    arguments: String,
    done: bool,
}

impl Heard {
    /// Whether what was heard can be `item`'s, going by its id and by what kind of deltas came.
    fn may_be(&self, item: &Value) -> bool {
        let named = item["id"].as_str().unwrap_or("");
        !self.done
            && (self.id.is_empty() || named.is_empty() || self.id == named)
            && (self.words.is_empty() || item["type"] == "message")
            && (self.arguments.is_empty() || item["type"] == "function_call")
    }

    /// Whether it is `item`'s: the same id, or deltas that add up to what it says.
    fn is(&self, item: &Value) -> bool {
        self.may_be(item)
            && ((!self.id.is_empty() && item["id"] == self.id.as_str())
                || (!self.words.is_empty() && self.words == words_of(item))
                || (!self.arguments.is_empty() && item["arguments"] == self.arguments.as_str()))
    }
}

/// Whether `listed` is the item an event reported as `taken`: by the server's own `call_id` or `id`, or by what it
/// says where they have neither in common.
fn same_item(taken: &Value, listed: &Value) -> bool {
    if taken["type"] != listed["type"] {
        return false;
    }
    let id = |item: &Value, key: &str| item[key].as_str().filter(|id| !id.is_empty()).map(str::to_string);
    for key in ["call_id", "id"] {
        if let (Some(a), Some(b)) = (id(taken, key), id(listed, key)) {
            return a == b;
        }
    }
    taken["name"] == listed["name"] && taken["arguments"] == listed["arguments"] && words_of(taken) == words_of(listed)
}

/// One answer's events, told as Messages API events. An item's blocks are placed by its `output_index`: what the
/// loop reads at twice that, the item as it came right after.
pub(crate) struct Translator {
    /// The call ids the conversation already holds: a new call gets another when its own is one of them.
    used: HashSet<String>,
    started: bool,
    ended: bool,
    called: bool,
    items: BTreeMap<u64, Heard>,
    /// The items taken so far, as the server sent them: the response at the end lists them again.
    taken: Vec<Value>,
}

fn start(index: usize, block: Value) -> Value {
    json!({ "type": "content_block_start", "index": index, "content_block": block })
}

fn stop(index: usize) -> Value {
    json!({ "type": "content_block_stop", "index": index })
}

/// Where the loop's block of the item at `output_index` goes (an index no answer has is refused by the loop).
fn place_of(output_index: u64) -> usize {
    let at = usize::try_from(output_index).unwrap_or(usize::MAX);
    at.saturating_mul(2).min(usize::MAX - 1)
}

/// The words of a finished message item, a refusal's included.
fn words_of(item: &Value) -> String {
    item["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| match part["type"].as_str() {
            Some("output_text") => part["text"].as_str(),
            Some("refusal") => part["refusal"].as_str(),
            _ => None,
        })
        .collect()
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
            ended: false,
            called: false,
            items: BTreeMap::new(),
            taken: Vec::new(),
        }
    }

    pub(crate) fn push(&mut self, event: &Value) -> Vec<Value> {
        let mut out = Vec::new();
        if self.ended {
            return out;
        }
        let kind = event["type"].as_str().unwrap_or("");
        if kind == "error" || (kind.is_empty() && !event["error"].is_null()) {
            let nested = &event["error"];
            out.push(stream_error(if nested.is_null() { event } else { nested }));
            return out;
        }
        if !self.started && kind.starts_with("response.") {
            self.started = true;
            out.push(json!({ "type": "message_start", "message": { "usage": {} } }));
        }
        let at = event["output_index"].as_u64().unwrap_or(0);
        let delta = event["delta"].as_str().unwrap_or("");
        if let Some(id) = event["item_id"].as_str() {
            self.items.entry(at).or_default().id = id.to_string();
        }
        match kind {
            "response.output_text.delta" | "response.refusal.delta" => self.say(at, delta, &mut out),
            "response.function_call_arguments.delta" => self.items.entry(at).or_default().arguments.push_str(delta),
            "response.output_item.done" => self.item(at, &event["item"], &mut out),
            "response.completed" => self.end(&event["response"], None, &mut out),
            "response.incomplete" => {
                let response = &event["response"];
                let why = response["incomplete_details"]["reason"].as_str().unwrap_or("");
                self.end(response, Some(why), &mut out);
            }
            "response.failed" => {
                self.ended = true;
                out.push(stream_error(&event["response"]["error"]));
            }
            _ => {}
        }
        out
    }

    fn say(&mut self, at: u64, text: &str, out: &mut Vec<Value>) {
        let heard = self.items.entry(at).or_default();
        if text.is_empty() || heard.done {
            return;
        }
        if heard.words.is_empty() {
            out.push(start(place_of(at), json!({ "type": "text", "text": "" })));
        }
        heard.words.push_str(text);
        out.push(
            json!({ "type": "content_block_delta", "index": place_of(at), "delta": { "type": "text_delta", "text": text } }),
        );
    }

    /// An item is whole: its call is handed to the loop, and it is kept as it came.
    fn item(&mut self, at: u64, item: &Value, out: &mut Vec<Value>) {
        if !item.is_object() || self.items.get(&at).is_some_and(|h| h.done) {
            return;
        }
        let sent = item;
        let mut item = item.clone();
        let shown = place_of(at);
        match item["type"].as_str() {
            Some("message") => {
                // A server that streamed no deltas: its words are said now.
                if self.items.get(&at).is_none_or(|h| h.words.is_empty()) {
                    self.say(at, &words_of(&item), out);
                }
                if self.items.get(&at).is_some_and(|h| !h.words.is_empty()) {
                    out.push(stop(shown));
                }
            }
            Some("function_call") => {
                let Some(name) = item["name"].as_str().filter(|n| !n.is_empty()).map(str::to_string) else {
                    return;
                };
                let arguments = match item["arguments"].as_str() {
                    Some(text) if !text.is_empty() => text.to_string(),
                    _ => self.items.get(&at).map(|h| h.arguments.clone()).unwrap_or_default(),
                };
                let id = match item["call_id"].as_str().or_else(|| item["id"].as_str()) {
                    Some(id) if !id.is_empty() && !self.used.contains(id) => id.to_string(),
                    _ => format!("call_{}", uuid::Uuid::new_v4().simple()),
                };
                self.used.insert(id.clone());
                self.called = true;
                out.push(start(
                    shown,
                    json!({ "type": "tool_use", "id": id, "name": name, "input": {} }),
                ));
                out.push(json!({
                    "type": "content_block_delta", "index": shown,
                    "delta": { "type": "input_json_delta", "partial_json": arguments },
                }));
                out.push(stop(shown));
                // Replayed beside its result: under the id the loop answers, with arguments a server can read.
                item["call_id"] = Value::String(id);
                let whole = serde_json::from_str::<Value>(&arguments).is_ok_and(|v| v.is_object());
                item["arguments"] = Value::String(if whole { arguments } else { "{}".to_string() });
            }
            _ => {}
        }
        self.items.entry(at).or_default().done = true;
        self.taken.push(sent.clone());
        out.extend([start(shown + 1, json!({ "type": ITEM, "item": item })), stop(shown + 1)]);
    }

    /// Where a listed item no event reported goes: where its deltas were heard, else its place in the list, else past
    /// everything heard.
    fn unreported(&self, position: u64, item: &Value) -> u64 {
        if let Some((at, _)) = self.items.iter().find(|(_, h)| h.is(item)) {
            return *at;
        }
        if self.items.get(&position).is_none_or(|h| h.may_be(item)) {
            return position;
        }
        self.items.keys().next_back().map_or(0, |last| last.saturating_add(1))
    }

    /// The answer is over: whatever was not reported item by item is taken from the whole response. A reported one is
    /// known by the server's ids, not its place in the list, which may not be its `output_index`: taken twice, a call
    /// would run twice.
    fn end(&mut self, response: &Value, incomplete: Option<&str>, out: &mut Vec<Value>) {
        let mut reported = std::mem::take(&mut self.taken);
        for (position, item) in response["output"].as_array().into_iter().flatten().enumerate() {
            match reported.iter().position(|taken| same_item(taken, item)) {
                Some(found) => {
                    reported.swap_remove(found);
                }
                None => {
                    let at = self.unreported(position as u64, item);
                    self.item(at, item, out);
                }
            }
        }
        let unfinished: Vec<(u64, Value)> = self
            .items
            .iter()
            .filter(|(_, h)| !h.done && !h.words.is_empty())
            .map(|(at, h)| (*at, said(&h.words)))
            .collect();
        for (at, item) in unfinished {
            self.item(at, &item, out);
        }
        self.ended = true;
        let stop_reason = match incomplete {
            Some("content_filter") => "refusal",
            Some(_) => "max_tokens",
            None if self.called => "tool_use",
            None => "end_turn",
        };
        out.push(
            json!({ "type": "message_delta", "delta": { "stop_reason": stop_reason }, "usage": usage_of(&response["usage"]) }),
        );
        out.push(json!({ "type": "message_stop" }));
    }
}

/// The counts in the Messages API's names: its input tokens are the ones not read from a cache.
fn usage_of(usage: &Value) -> Value {
    if !usage.is_object() {
        return json!({});
    }
    let cached = usage["input_tokens_details"]["cached_tokens"].as_u64().unwrap_or(0);
    json!({
        "input_tokens": usage["input_tokens"].as_u64().unwrap_or(0).saturating_sub(cached),
        "output_tokens": usage["output_tokens"].as_u64().unwrap_or(0),
        "cache_read_input_tokens": cached,
        "cache_creation_input_tokens": 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::api::{Accumulator, Delta, ErrorKind, ModelTurn, StopReason};

    fn spec<'a>(messages: &'a [Value], tools: &'a [Value]) -> RequestSpec<'a> {
        RequestSpec {
            model: "gpt-6.2-sol",
            system: "be brief",
            tools,
            messages,
        }
    }

    fn image(data: &str) -> Value {
        json!({ "type": "image", "source": { "type": "base64", "media_type": "image/jpeg", "data": data } })
    }

    fn kept(item: Value) -> Value {
        json!({ "type": ITEM, "item": item })
    }

    #[test]
    fn a_conversation_with_parallel_calls_an_error_and_pictures_is_said_as_input_items() {
        let reasoning = json!({ "type": "reasoning", "id": "rs_1", "summary": [], "encrypted_content": "opaque" });
        let message = json!({ "type": "message", "id": "msg_1", "role": "assistant", "status": "completed", "phase": "commentary", "content": [{ "type": "output_text", "text": "Looking.", "annotations": [] }] });
        let first = json!({ "type": "function_call", "id": "fc_1", "call_id": "call_1", "name": "get_frame", "arguments": "{\"time\":2.0}", "status": "completed" });
        let second = json!({ "type": "function_call", "id": "fc_2", "call_id": "call_2", "name": "split", "arguments": "{}", "status": "completed" });
        let messages = [
            json!({ "role": "user", "content": "trim it" }),
            json!({ "role": "assistant", "content": [
                kept(reasoning.clone()),
                { "type": "text", "text": "Looking." },
                kept(message.clone()),
                { "type": "tool_use", "id": "call_1", "name": "get_frame", "input": { "time": 2.0 } },
                kept(first.clone()),
                { "type": "tool_use", "id": "call_2", "name": "split", "input": {} },
                kept(second.clone()),
            ] }),
            json!({ "role": "user", "content": [
                { "type": "tool_result", "tool_use_id": "call_1", "content": [{ "type": "text", "text": "a frame" }, image("QUJD")] },
                { "type": "tool_result", "tool_use_id": "call_2", "is_error": true, "content": [{ "type": "text", "text": "no clip" }] },
                { "type": "text", "text": "and be quick" },
            ] }),
        ];
        let tools = [
            json!({ "name": "get_frame", "description": "a frame", "input_schema": { "type": "object" } }),
            json!({ "type": "tool_search_tool_regex_20251119", "name": "tool_search_tool_regex" }),
        ];
        assert_eq!(
            request_body(&spec(&messages, &tools)),
            json!({
                "model": "gpt-6.2-sol",
                "instructions": "be brief",
                "stream": true,
                "store": false,
                "include": ["reasoning.encrypted_content"],
                "input": [
                    { "type": "message", "role": "user", "content": "trim it" },
                    reasoning,
                    message,
                    first,
                    second,
                    { "type": "function_call_output", "call_id": "call_1", "output": [
                        { "type": "input_text", "text": "a frame" },
                        { "type": "input_image", "image_url": "data:image/jpeg;base64,QUJD", "detail": "auto" },
                    ] },
                    { "type": "function_call_output", "call_id": "call_2", "output": "Error: no clip" },
                    { "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "and be quick" }] },
                ],
                "tools": [
                    { "type": "function", "name": "get_frame", "description": "a frame", "parameters": { "type": "object" }, "strict": false },
                ],
            })
        );
        assert!(request_body(&spec(&messages, &[])).get("tools").is_none());
    }

    #[test]
    fn a_tool_name_the_model_made_up_is_replayed_as_one_a_server_takes() {
        let call = json!({ "type": "function_call", "call_id": "c1", "name": "multi_tool_use.parallel", "arguments": "{}" });
        let block = json!({ "type": "tool_use", "id": "c1", "name": "multi_tool_use.parallel", "input": {} });
        for content in [vec![block.clone(), kept(call)], vec![block]] {
            let messages = [json!({ "role": "assistant", "content": content })];
            let input = request_body(&spec(&messages, &[]))["input"].clone();
            assert_eq!(input[0]["name"], "multi_tool_use_parallel", "{input}");
        }
    }

    #[test]
    fn reasoning_that_ends_a_turn_is_left_out_and_blocks_without_items_are_converted() {
        let messages = [
            json!({ "role": "assistant", "content": [kept(json!({ "type": "reasoning", "id": "rs_1" }))] }),
            json!({ "role": "assistant", "content": [
                { "type": "text", "text": "(nothing)" },
                { "type": "thinking", "thinking": "x", "signature": "s" },
                { "type": "tool_use", "id": "c1", "name": "split", "input": { "at": 1 } },
            ] }),
        ];
        let input = request_body(&spec(&messages, &[]))["input"].clone();
        assert_eq!(
            input,
            json!([
                said("(nothing)"),
                { "type": "function_call", "call_id": "c1", "name": "split", "arguments": "{\"at\":1}" },
            ])
        );
    }

    /// The events folded as `chat.rs` folds them.
    fn answer(history: &[Value], events: Vec<Value>) -> (Result<ModelTurn, ErrorKind>, String) {
        let mut translator = Translator::new(&spec(history, &[]));
        let mut acc = Accumulator::default();
        let mut shown = String::new();
        let mut failed = None;
        for event in events.iter().flat_map(|e| translator.push(e)) {
            match acc.push(&event) {
                Ok(Some(Delta::Text { text, .. })) => shown.push_str(&text),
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

    fn completed(output: Value) -> Value {
        json!({ "type": "response.completed", "response": { "status": "completed", "output": output, "usage": {
            "input_tokens": 100, "output_tokens": 9, "input_tokens_details": { "cached_tokens": 40 },
        } } })
    }

    fn done(at: u64, item: &Value) -> Value {
        json!({ "type": "response.output_item.done", "output_index": at, "item": item })
    }

    fn text_delta(at: u64, text: &str) -> Value {
        json!({ "type": "response.output_text.delta", "output_index": at, "content_index": 0, "delta": text })
    }

    fn calls(turn: &ModelTurn) -> Vec<(String, String, Value)> {
        turn.tool_uses().into_iter().map(|u| (u.id, u.name, u.input)).collect()
    }

    fn replayed(turn: ModelTurn) -> Value {
        let messages = [json!({ "role": "assistant", "content": turn.content })];
        request_body(&spec(&messages, &[]))["input"].clone()
    }

    #[test]
    fn an_item_the_events_reported_is_not_taken_again_when_the_response_lists_it() {
        let reasoning = json!({ "type": "reasoning", "id": "rs_1", "summary": [] });
        let message = json!({ "type": "message", "id": "msg_1", "role": "assistant", "status": "completed", "content": [{ "type": "output_text", "text": "Cut.", "annotations": [] }] });
        let call =
            json!({ "type": "function_call", "id": "fc_1", "call_id": "call_a", "name": "split", "arguments": "{\"at\":1}" });
        let ran = vec![("call_a".to_string(), "split".to_string(), json!({ "at": 1 }))];

        // Indices that count from 1.
        let (turn, shown) = answer(
            &[],
            vec![
                text_delta(1, "Cut."),
                done(1, &message),
                done(2, &call),
                completed(json!([message, call])),
            ],
        );
        let turn = turn.unwrap();
        assert_eq!((shown.as_str(), calls(&turn)), ("Cut.", ran.clone()));
        assert_eq!(replayed(turn), json!([message, call]));

        // A listed item that no event reported, ahead of those that were.
        let (turn, _) = answer(
            &[],
            vec![
                done(0, &message),
                done(1, &call),
                completed(json!([reasoning, message, call])),
            ],
        );
        assert_eq!(calls(&turn.unwrap()), ran);

        // A call no event reported, listed where a reported item's index is.
        let (turn, _) = answer(&[], vec![done(1, &message), completed(json!([message, call]))]);
        assert_eq!(calls(&turn.unwrap()), ran);

        // Deltas and no whole items: each is found by its id, or by what the deltas add up to.
        for named in [true, false] {
            let mut words = text_delta(1, "Cut.");
            let mut arguments =
                json!({ "type": "response.function_call_arguments.delta", "output_index": 2, "delta": "{\"at\":1}" });
            if named {
                words["item_id"] = json!("msg_1");
                arguments["item_id"] = json!("fc_1");
            }
            let (turn, shown) = answer(&[], vec![words, arguments, completed(json!([reasoning, message, call]))]);
            let turn = turn.unwrap();
            assert_eq!((shown.as_str(), calls(&turn)), ("Cut.", ran.clone()), "named: {named}");
            assert_eq!(turn.text(), "Cut.", "named: {named}");
        }

        // Items without ids are known by what they say, and two alike that no event reported are two calls.
        let bare = json!({ "type": "function_call", "name": "split", "arguments": "{}" });
        let (turn, _) = answer(&[], vec![done(1, &bare), completed(json!([bare]))]);
        assert_eq!(calls(&turn.unwrap()).len(), 1);
        let (turn, _) = answer(&[], vec![completed(json!([bare, bare]))]);
        assert_eq!(calls(&turn.unwrap()).len(), 2);
    }

    #[test]
    fn a_streamed_answer_is_shown_run_and_replayed_as_it_came() {
        let reasoning = json!({ "type": "reasoning", "id": "rs_1", "summary": [], "encrypted_content": "opaque" });
        let message = json!({ "type": "message", "id": "msg_1", "role": "assistant", "status": "completed", "phase": "commentary", "content": [{ "type": "output_text", "text": "Cutting.", "annotations": [] }] });
        let call = json!({ "type": "function_call", "id": "fc_1", "call_id": "call_a", "name": "split", "arguments": "{\"clip_id\":\"c1\"}", "status": "completed" });
        let (turn, shown) = answer(
            &[],
            vec![
                json!({ "type": "response.created", "response": { "status": "in_progress" } }),
                json!({ "type": "response.in_progress" }),
                json!({ "type": "response.output_item.added", "output_index": 0, "item": { "type": "reasoning" } }),
                json!({ "type": "response.reasoning_summary_text.delta", "output_index": 0, "delta": "not shown" }),
                done(0, &reasoning),
                json!({ "type": "response.output_item.added", "output_index": 1, "item": { "type": "message" } }),
                text_delta(1, "Cut"),
                text_delta(1, "ting."),
                done(1, &message),
                json!({ "type": "response.function_call_arguments.delta", "output_index": 2, "delta": "{\"clip_id\":" }),
                json!({ "type": "response.function_call_arguments.delta", "output_index": 2, "delta": "\"c1\"}" }),
                done(2, &call),
                completed(json!([reasoning, message, call])),
                text_delta(3, "after the end"),
            ],
        );
        let turn = turn.unwrap();
        assert_eq!(shown, "Cutting.");
        assert_eq!(turn.stop_reason, StopReason::ToolUse);
        assert_eq!(
            calls(&turn),
            vec![("call_a".into(), "split".into(), json!({ "clip_id": "c1" }))]
        );
        assert_eq!(
            (
                turn.usage.input_tokens,
                turn.usage.cache_read_input_tokens,
                turn.usage.output_tokens
            ),
            (60, 40, 9)
        );
        let messages = [json!({ "role": "assistant", "content": turn.content })];
        assert_eq!(
            request_body(&spec(&messages, &[]))["input"],
            json!([reasoning, message, call])
        );
    }

    #[test]
    fn what_a_server_leaves_out_of_its_events_is_taken_from_the_whole_response() {
        let message = json!({ "type": "message", "role": "assistant", "content": [{ "type": "output_text", "text": "Hi." }] });
        let call = json!({ "type": "function_call", "id": "fc_9", "name": "split", "arguments": "" });
        let (turn, shown) = answer(
            &[],
            vec![
                json!({ "type": "response.function_call_arguments.delta", "output_index": 1, "delta": "{\"at\":2}" }),
                completed(json!([message, call])),
            ],
        );
        let turn = turn.unwrap();
        assert_eq!(shown, "Hi.");
        assert_eq!(calls(&turn), vec![("fc_9".into(), "split".into(), json!({ "at": 2 }))]);

        // Deltas, and a response that lists nothing.
        let (turn, shown) = answer(&[], vec![text_delta(0, "Only deltas."), completed(json!([]))]);
        assert_eq!(shown, "Only deltas.");
        let turn = turn.unwrap();
        assert_eq!(turn.stop_reason, StopReason::EndTurn);
        let messages = [json!({ "role": "assistant", "content": turn.content })];
        assert_eq!(request_body(&spec(&messages, &[]))["input"], json!([said("Only deltas.")]));
    }

    #[test]
    fn a_call_id_is_made_when_missing_or_taken_and_arguments_cut_short_are_not_run_as_sent() {
        let history =
            [json!({ "role": "assistant", "content": [{ "type": "tool_use", "id": "call_0", "name": "split", "input": {} }] })];
        let taken = json!({ "type": "function_call", "call_id": "call_0", "name": "split", "arguments": "{}" });
        let none = json!({ "type": "function_call", "name": "trim", "arguments": "{\"at\":" });
        let nameless = json!({ "type": "function_call", "call_id": "x", "arguments": "{}" });
        let (turn, _) = answer(
            &history,
            vec![done(0, &taken), done(1, &none), done(2, &nameless), completed(json!([]))],
        );
        let turn = turn.unwrap();
        let found = calls(&turn);
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|c| c.0.starts_with("call_") && c.0 != "call_0"), "{found:?}");
        assert_eq!(turn.bad_inputs, vec![found[1].0.clone()]);
        let messages = [json!({ "role": "assistant", "content": turn.content })];
        let input = request_body(&spec(&messages, &[]))["input"].clone();
        assert_eq!(input[0]["call_id"], json!(found[0].0));
        assert_eq!(
            (input[1]["call_id"].clone(), input[1]["arguments"].clone()),
            (json!(found[1].0), json!("{}"))
        );
        assert_eq!(
            input.as_array().unwrap().len(),
            2,
            "a call that cannot be answered is not replayed"
        );
    }

    #[test]
    fn the_endings_other_than_a_finished_answer() {
        let incomplete = |reason: &str| json!({ "type": "response.incomplete", "response": { "status": "incomplete", "incomplete_details": { "reason": reason }, "output": [] } });
        for (reason, expected) in [
            ("max_output_tokens", StopReason::MaxTokens),
            ("max_messages", StopReason::MaxTokens),
            ("content_filter", StopReason::Refusal),
        ] {
            let (turn, _) = answer(&[], vec![text_delta(0, "half"), incomplete(reason)]);
            assert_eq!(turn.unwrap().stop_reason, expected, "{reason}");
        }
        let (turn, shown) = answer(
            &[],
            vec![
                json!({ "type": "response.refusal.delta", "output_index": 0, "delta": "I will not." }),
                completed(json!([])),
            ],
        );
        assert_eq!(shown, "I will not.");
        assert_eq!(turn.unwrap().stop_reason, StopReason::EndTurn);
        let (turn, _) = answer(&[], vec![text_delta(0, "half")]);
        assert_eq!(turn.unwrap_err(), ErrorKind::CutOff);
        let (turn, _) = answer(&[], vec![]);
        assert_eq!(turn.unwrap_err(), ErrorKind::CutOff);
        let (turn, _) = answer(&[], vec![done(u64::MAX, &said("x")), completed(json!([]))]);
        assert_eq!(turn.unwrap_err(), ErrorKind::CutOff, "an index no answer has");
    }

    #[test]
    fn a_failed_response_and_an_error_event_are_errors_of_their_kind() {
        let failed = |code: &str| json!({ "type": "response.failed", "response": { "status": "failed", "error": { "code": code, "message": "no" } } });
        for (event, kind) in [
            (failed("rate_limit_exceeded"), ErrorKind::RateLimited),
            (failed("server_error"), ErrorKind::Server),
            (failed("invalid_prompt"), ErrorKind::BadRequest),
            (
                json!({ "type": "error", "code": "insufficient_quota", "message": "pay" }),
                ErrorKind::Billing,
            ),
            (
                json!({ "type": "error", "error": { "code": 503, "message": "busy" } }),
                ErrorKind::Overloaded,
            ),
            (json!({ "error": { "message": "broke" } }), ErrorKind::Server),
            (json!({ "type": "response.failed", "response": {} }), ErrorKind::Server),
        ] {
            let (turn, _) = answer(&[], vec![text_delta(0, "par"), event.clone()]);
            assert_eq!(turn.unwrap_err(), kind, "{event}");
        }
    }
}
