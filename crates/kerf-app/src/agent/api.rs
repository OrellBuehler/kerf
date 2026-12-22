//! The Messages API as the in-app agent uses it: the request it sends, the stream it answers with, the
//! errors it can answer instead, and the HTTP transport that carries them. The errors and the transport serve
//! the other formats too (`provider.rs`): whatever a server speaks, its stream is told as this API's events.
//! Nothing here touches the project, a tool or the page.
//!
//! The wire facts (endpoint, `anthropic-version`, the stream's events, the error shapes and which of
//! them to retry) are from Anthropic's API reference, `build-with-claude/streaming` and `api/errors`.

use std::future::Future;
use std::io::{BufRead, Read};
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::chat::cut;
use super::key::ApiKey;
use super::provider::{AgentProvider, Place};

pub(crate) const ENDPOINT: &str = "https://api.anthropic.com/v1/messages";
/// The API version header. `2026-10-21` is the one the reference recommends; it drops `temperature`,
/// `top_p` and `top_k`, which nothing here sends.
pub(crate) const API_VERSION: &str = "2026-10-21";
pub(crate) const DEFAULT_MODEL: &str = "claude-sonnet-5-6";
/// Room for a long answer and the tool calls inside it; the models allow far more.
pub(crate) const MAX_OUTPUT_TOKENS: u32 = 32_000;

/// The models the settings offer by name (a custom id is allowed too): id, label.
pub(crate) const MODELS: [(&str, &str); 6] = [
    ("claude-fable-5-2", "Fable 5.2"),
    ("claude-opus-5-6", "Opus 5.6"),
    ("claude-opus-5-5", "Opus 5.5"),
    ("claude-sonnet-5-6", "Sonnet 5.6"),
    ("claude-sonnet-5-5", "Sonnet 5.5"),
    ("claude-haiku-5-5", "Haiku 5.5"),
];

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Time to the first byte of the answer: a long conversation takes a while to read.
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(120);
/// Nothing at all on the stream (it pings every few seconds) for this long is a dead connection.
const STALL_TIMEOUT: Duration = Duration::from_secs(120);
/// A server of the user's own may load its model first and then read the whole conversation on a slow machine, and
/// a reasoning model of OpenAI's may say nothing for minutes while it thinks.
const PATIENT_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// ureq's own backstop for one read lies this far behind the stall timer (which cuts the request itself).
const READ_MARGIN: Duration = Duration::from_secs(60);
const BODY_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// How long a stream is still read once a Chat Completions answer has said why it finished: its token counts may
/// follow, but a server that sends no `[DONE]` and keeps the connection open is not waited on.
const LINGER: Duration = Duration::from_secs(2);
const MAX_STREAM_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ERROR_BODY: u64 = 64 * 1024;
/// As much of what another server says went wrong as a notice holds.
const SAID_CHARS: usize = 500;
/// A `retry-after` is believed up to a day; a header that claims more (or is not a duration `Duration` can
/// hold, which would panic) is the day.
const RETRY_AFTER_MAX: Duration = Duration::from_secs(24 * 60 * 60);

/// A model id as the settings may hold it: what the API accepts, nothing a header or a log line could be
/// hurt by.
pub(crate) fn check_model(raw: &str) -> Result<String, String> {
    let id = raw.trim();
    let fine = !id.is_empty()
        && id.len() <= 80
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b':'));
    if fine {
        Ok(id.to_string())
    } else {
        Err("a model id is letters, digits and - . _ : only (claude-sonnet-5-6)".to_string())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub(crate) struct TokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_input_tokens: u64,
    pub cache_creation_input_tokens: u64,
}

impl TokenUsage {
    /// Fold in the `usage` object of a stream event, whose counts are cumulative: a field present
    /// replaces what was there.
    fn merge(&mut self, usage: &Value) {
        let field = |name: &str, into: &mut u64| {
            if let Some(n) = usage.get(name).and_then(Value::as_u64) {
                *into = n;
            }
        };
        field("input_tokens", &mut self.input_tokens);
        field("output_tokens", &mut self.output_tokens);
        field("cache_read_input_tokens", &mut self.cache_read_input_tokens);
        field("cache_creation_input_tokens", &mut self.cache_creation_input_tokens);
    }

    pub(crate) fn add(&mut self, other: &TokenUsage) {
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        self.cache_read_input_tokens += other.cache_read_input_tokens;
        self.cache_creation_input_tokens += other.cache_creation_input_tokens;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StopReason {
    EndTurn,
    MaxTokens,
    StopSequence,
    ToolUse,
    PauseTurn,
    Refusal,
    ContextExceeded,
    Other(String),
}

impl StopReason {
    fn parse(raw: &str) -> Self {
        match raw {
            "end_turn" => Self::EndTurn,
            "max_tokens" => Self::MaxTokens,
            "stop_sequence" => Self::StopSequence,
            "tool_use" => Self::ToolUse,
            "pause_turn" => Self::PauseTurn,
            "refusal" => Self::Refusal,
            "model_context_window_exceeded" => Self::ContextExceeded,
            other => Self::Other(other.to_string()),
        }
    }
}

/// One tool call the model asked for.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ToolUse {
    pub id: String,
    pub name: String,
    pub input: Value,
}

/// One answer of the model, streamed to its end.
#[derive(Debug, Clone)]
pub(crate) struct ModelTurn {
    /// The content blocks as the API gave them, to be sent back unchanged (thinking blocks, a tool
    /// search's blocks and all), minus the empty text blocks the API refuses to be sent.
    pub content: Vec<Value>,
    pub stop_reason: StopReason,
    pub usage: TokenUsage,
    /// `tool_use` blocks whose streamed input was not JSON (a reply cut off by `max_tokens`).
    pub bad_inputs: Vec<String>,
}

impl ModelTurn {
    pub(crate) fn tool_uses(&self) -> Vec<ToolUse> {
        self.content
            .iter()
            .filter(|block| block["type"] == "tool_use")
            .filter_map(|block| {
                Some(ToolUse {
                    id: block["id"].as_str()?.to_string(),
                    name: block["name"].as_str()?.to_string(),
                    input: block.get("input").cloned().unwrap_or_else(|| json!({})),
                })
            })
            .collect()
    }

    pub(crate) fn text(&self) -> String {
        self.content
            .iter()
            .filter(|block| block["type"] == "text")
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

// ---- errors -------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ErrorKind {
    InvalidKey,
    Billing,
    Permission,
    NotFound,
    BadRequest,
    TooLarge,
    RateLimited,
    SpendLimit,
    Overloaded,
    Server,
    Network,
    Timeout,
    /// The stream ended, or broke, before `message_stop`.
    CutOff,
    /// A server on this computer or its network refused the connection: it is not running.
    NotListening,
    Cancelled,
}

#[derive(Debug, Clone)]
pub(crate) struct ApiError {
    pub kind: ErrorKind,
    /// What the API (or the network layer) said.
    pub message: String,
    pub retry_after: Option<Duration>,
    /// The API's `x-should-retry`, when it sent one; `false` too where a limit of our own ended the answer.
    pub should_retry: Option<bool>,
    pub request_id: Option<String>,
}

impl ApiError {
    fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            retry_after: None,
            should_retry: None,
            request_id: None,
        }
    }

    pub(crate) fn cancelled() -> Self {
        Self::new(ErrorKind::Cancelled, "cancelled")
    }

    pub(crate) fn network(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Network, message)
    }

    fn cut_off(why: &str) -> Self {
        Self::new(ErrorKind::CutOff, why)
    }

    /// Reading the stream failed. Running into the size or time limit of a stream is no passing fault: the same
    /// request would run into it again.
    fn broke(error: &std::io::Error) -> Self {
        let limit = error.get_ref().and_then(|e| e.downcast_ref::<ureq::Error>());
        let ours = matches!(
            limit,
            Some(ureq::Error::BodyExceedsLimit(_) | ureq::Error::Timeout(ureq::Timeout::RecvBody))
        );
        Self {
            should_retry: ours.then_some(false),
            ..Self::cut_off(&error.to_string())
        }
    }

    /// An HTTP answer that is not a success: `body` is the error JSON, if it is one. The other formats' servers
    /// shape theirs in their own ways, and name some causes in `error.code`.
    pub(crate) fn from_response(status: u16, headers: &ureq::http::HeaderMap, body: &str) -> Self {
        let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
        let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        let said = |v: &Value| v.as_str().filter(|m| !m.is_empty()).map(str::to_string);
        let message = said(&parsed["error"]["message"])
            .or_else(|| said(&parsed["error"]))
            .or_else(|| said(&parsed["message"]))
            .or_else(|| said(&parsed["detail"]))
            .unwrap_or_else(|| match status {
                300..=399 => format!("HTTP {status}, a redirect, which is not followed"),
                _ => format!("HTTP {status}"),
            });
        let code = parsed["error"]["details"]["error_code"].as_str().unwrap_or("");
        let named = parsed["error"]["code"].as_str().unwrap_or("");
        let kind = match status {
            _ if named == "insufficient_quota" => ErrorKind::Billing,
            _ if named == "context_length_exceeded" => ErrorKind::TooLarge,
            _ if named == "model_not_found" => ErrorKind::NotFound,
            401 => ErrorKind::InvalidKey,
            402 => ErrorKind::Billing,
            403 => ErrorKind::Permission,
            404 => ErrorKind::NotFound,
            413 => ErrorKind::TooLarge,
            429 if code == "enforced_spend_limit_reached" => ErrorKind::SpendLimit,
            429 => ErrorKind::RateLimited,
            400 if message.contains("API usage limits") => ErrorKind::SpendLimit,
            400 => ErrorKind::BadRequest,
            529 => ErrorKind::Overloaded,
            408 | 409 | 500..=599 => ErrorKind::Server,
            _ => ErrorKind::BadRequest,
        };
        Self {
            kind,
            message,
            retry_after: text("retry-after")
                .and_then(|v| v.trim().parse::<f64>().ok())
                .filter(|s| *s >= 0.0)
                .map(|s| Duration::try_from_secs_f64(s).unwrap_or(RETRY_AFTER_MAX).min(RETRY_AFTER_MAX)),
            should_retry: text("x-should-retry").and_then(|v| match v.trim() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            }),
            request_id: text("request-id").or_else(|| text("x-request-id")),
        }
    }

    /// With the key taken out of the server's words as they read once parsed: escaped in the body, it was not
    /// there to be found.
    pub(crate) fn scrubbed(mut self, key: Option<&ApiKey>) -> Self {
        self.message = scrub(self.message, key);
        self.request_id = self.request_id.map(|id| scrub(id, key));
        self
    }

    /// An `error` event in the middle of a stream (`overloaded_error` is the usual one).
    fn from_stream(event: &Value) -> Self {
        let kind = match event["error"]["type"].as_str().unwrap_or("") {
            "overloaded_error" => ErrorKind::Overloaded,
            "rate_limit_error" => ErrorKind::RateLimited,
            "authentication_error" => ErrorKind::InvalidKey,
            "permission_error" => ErrorKind::Permission,
            "invalid_request_error" => ErrorKind::BadRequest,
            "billing_error" => ErrorKind::Billing,
            "not_found_error" => ErrorKind::NotFound,
            "request_too_large" => ErrorKind::TooLarge,
            _ => ErrorKind::Server,
        };
        let message = event["error"]["message"].as_str().unwrap_or("the stream reported an error");
        let mut error = Self::new(kind, message);
        error.request_id = event["request_id"].as_str().map(str::to_string);
        error
    }

    /// `near`: the server is this computer or one on its network, where a refused connection means it is not
    /// running (and asking again is no use).
    pub(crate) fn from_ureq(error: ureq::Error, near: bool) -> Self {
        match error {
            ureq::Error::Timeout(_) => Self::new(ErrorKind::Timeout, error.to_string()),
            ureq::Error::Io(ref e) if near && e.kind() == std::io::ErrorKind::ConnectionRefused => {
                Self::new(ErrorKind::NotListening, error.to_string())
            }
            other => Self::network(other.to_string()),
        }
    }

    /// Whether the request was refused because of a picture in it: a model that takes none says so in its own words.
    pub(crate) fn refuses_images(&self) -> bool {
        let said = self.message.to_lowercase();
        match self.kind {
            ErrorKind::BadRequest => ["image", "multimodal", "support vision", "mmproj"]
                .iter()
                .any(|w| said.contains(w)),
            ErrorKind::NotFound => said.contains("support image input"),
            ErrorKind::Server => said.contains("image input is not supported") || said.contains("mmproj"),
            _ => false,
        }
    }

    /// Whether asking again can help. The API's own `x-should-retry` wins when it says.
    pub(crate) fn retryable(&self) -> bool {
        let by_kind = matches!(
            self.kind,
            ErrorKind::RateLimited
                | ErrorKind::Overloaded
                | ErrorKind::Server
                | ErrorKind::Network
                | ErrorKind::Timeout
                | ErrorKind::CutOff
        );
        by_kind && self.should_retry != Some(false)
    }

    /// What the user reads: the cause and what to do about it, in a sentence or two, naming the provider asked.
    pub(crate) fn user_message(&self, place: &Place) -> String {
        let said = self.message.trim();
        let id = self
            .request_id
            .as_deref()
            .map(|id| format!(" (request {id})"))
            .unwrap_or_default();
        if place.kind != AgentProvider::Anthropic {
            return self.other_provider_message(place, &cut(said, SAID_CHARS), &cut(&id, SAID_CHARS));
        }
        match self.kind {
            ErrorKind::InvalidKey => "Anthropic rejected the API key. Check it in Settings > Agent.".to_string(),
            ErrorKind::Billing => format!(
                "Anthropic reports a billing problem with this account: {said}. Check the plan and credit in the Anthropic Console.{id}"
            ),
            ErrorKind::Permission => format!(
                "This API key may not do that: {said}. Pick another model in Settings > Agent, or check the key's permissions in the Anthropic Console.{id}"
            ),
            ErrorKind::NotFound => format!(
                "Anthropic does not know the model (or the endpoint): {said}. Check the model in Settings > Agent.{id}"
            ),
            ErrorKind::BadRequest => format!(
                "Anthropic refused the request: {said}. If the conversation is long, start a new one.{id}"
            ),
            ErrorKind::TooLarge => {
                format!("The conversation has grown too large to send. Start a new conversation.{id}")
            }
            ErrorKind::RateLimited => match self.retry_after {
                Some(wait) => format!(
                    "Anthropic is rate limiting this key; it asks for {} s before the next request. Try again then.{id}",
                    wait.as_secs().max(1)
                ),
                None => format!("Anthropic is rate limiting this key: {said}. Try again in a minute.{id}"),
            },
            ErrorKind::SpendLimit => format!(
                "The API spend limit is reached: {said}. Raise the limit in the Anthropic Console, then try again.{id}"
            ),
            ErrorKind::Overloaded => format!("Anthropic is overloaded right now. Try again in a moment.{id}"),
            ErrorKind::Server => format!("Anthropic had an internal error: {said}. Try again in a moment.{id}"),
            ErrorKind::Network => format!("Could not reach Anthropic: {said}. Check the network connection."),
            ErrorKind::Timeout => format!("Anthropic stopped answering: {said}. Check the network connection and try again."),
            ErrorKind::CutOff => format!("The connection to Anthropic broke before the answer was complete: {said}."),
            ErrorKind::NotListening => format!("Could not reach Anthropic: {said}. Check the network connection."),
            ErrorKind::Cancelled => "Stopped.".to_string(),
        }
    }

    fn other_provider_message(&self, place: &Place, said: &str, id: &str) -> String {
        let (who, host) = (&place.name, &place.host);
        let own = place.kind == AgentProvider::Custom;
        let settings = if own { "the model and the server URL" } else { "the model" };
        match self.kind {
            ErrorKind::InvalidKey => format!("{who} rejected the API key. Check it in Settings > Agent."),
            ErrorKind::Billing => {
                format!("{who} reports a billing problem with this account: {said}. Check its plan and credit there.{id}")
            }
            ErrorKind::Permission => format!(
                "{who} does not allow this: {said}. Pick another model in Settings > Agent, or check what the key may do.{id}"
            ),
            ErrorKind::NotFound => {
                format!("{who} does not know the model (or the address): {said}. Check {settings} in Settings > Agent.{id}")
            }
            ErrorKind::BadRequest => {
                format!("{who} refused the request: {said}. If the conversation is long, start a new one.{id}")
            }
            ErrorKind::TooLarge => {
                format!("The conversation has grown too large to send. Start a new conversation.{id}")
            }
            ErrorKind::RateLimited => match self.retry_after {
                Some(wait) => format!(
                    "{who} is rate limiting these requests; it asks for {} s before the next one. Try again then.{id}",
                    wait.as_secs().max(1)
                ),
                None => format!("{who} is rate limiting these requests: {said}. Try again in a minute.{id}"),
            },
            ErrorKind::SpendLimit => {
                format!("The spend limit at {who} is reached: {said}. Raise it there, then try again.{id}")
            }
            ErrorKind::Overloaded => format!("{who} is overloaded right now. Try again in a moment.{id}"),
            ErrorKind::Server => format!("{who} had an internal error: {said}. Try again in a moment.{id}"),
            ErrorKind::Network if own => format!(
                "Could not reach {host}: {said}. Check the server URL in Settings > Agent, and that the server is running."
            ),
            ErrorKind::Network => format!("Could not reach {who}: {said}. Check the network connection."),
            ErrorKind::Timeout if own => {
                format!("{host} did not answer in time: {said}. Check that the server is still working, or try a smaller model.")
            }
            ErrorKind::Timeout => format!("{who} stopped answering: {said}. Check the network connection and try again."),
            ErrorKind::CutOff => format!("The connection to {who} broke before the answer was complete: {said}."),
            ErrorKind::NotListening => {
                format!("Nothing is listening at {host}. Start the server, then try again.")
            }
            ErrorKind::Cancelled => "Stopped.".to_string(),
        }
    }
}

// ---- the request --------------------------------------------------------------

pub(crate) struct RequestSpec<'a> {
    pub model: &'a str,
    pub system: &'a str,
    /// The tool definitions, as the API takes them (`tools.rs` builds them).
    pub tools: &'a [Value],
    pub messages: &'a [Value],
}

/// The body of one streamed request. Two cache breakpoints: one after the tools and the system prompt,
/// which no conversation changes, and the top-level one, which the API keeps on the newest cacheable
/// block as the conversation grows.
pub(crate) fn request_body(spec: &RequestSpec) -> Value {
    json!({
        "model": spec.model,
        "max_tokens": MAX_OUTPUT_TOKENS,
        "stream": true,
        "cache_control": { "type": "ephemeral" },
        "system": [{ "type": "text", "text": spec.system, "cache_control": { "type": "ephemeral" } }],
        "tools": spec.tools,
        "messages": spec.messages,
    })
}

// ---- the stream ---------------------------------------------------------------

/// Server-sent events a line at a time: the `data:` of an event, handed back when its blank line comes.
#[derive(Default)]
pub(crate) struct SseLines {
    data: String,
    has_data: bool,
}

impl SseLines {
    pub(crate) fn push(&mut self, line: &str) -> Option<String> {
        if line.is_empty() {
            let done = self.has_data.then(|| std::mem::take(&mut self.data));
            self.has_data = false;
            return done;
        }
        if line.starts_with(':') {
            return None;
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        if field == "data" {
            if self.has_data {
                self.data.push('\n');
            }
            self.data.push_str(value.strip_prefix(' ').unwrap_or(value));
            self.has_data = true;
        }
        None
    }
}

/// A piece of the answer for the page to show while the rest arrives.
#[derive(Debug, PartialEq)]
pub(crate) enum Delta {
    Text { block: usize, text: String },
}

struct Open {
    block: Value,
    json: String,
}

/// The events of one stream folded into the answer they describe.
#[derive(Default)]
pub(crate) struct Accumulator {
    started: bool,
    done: bool,
    blocks: Vec<Option<Open>>,
    stop_reason: Option<String>,
    usage: TokenUsage,
    bad_inputs: Vec<String>,
}

fn append(block: &mut Value, field: &str, text: &str) {
    let mut now = block[field].as_str().unwrap_or("").to_string();
    now.push_str(text);
    block[field] = Value::String(now);
}

impl Accumulator {
    /// Whether the answer has ended: what comes after it changes nothing.
    pub(crate) fn is_done(&self) -> bool {
        self.done
    }

    pub(crate) fn push(&mut self, event: &Value) -> Result<Option<Delta>, ApiError> {
        if self.done {
            return Ok(None);
        }
        let index = event["index"].as_u64().map(|i| i as usize);
        match event["type"].as_str().unwrap_or("") {
            "message_start" => {
                self.started = true;
                self.usage.merge(&event["message"]["usage"]);
            }
            "content_block_start" => {
                let index = index.ok_or_else(|| ApiError::cut_off("a content block without an index"))?;
                if index > 4096 {
                    return Err(ApiError::cut_off("a content block index out of range"));
                }
                if self.blocks.len() <= index {
                    self.blocks.resize_with(index + 1, || None);
                }
                self.blocks[index] = Some(Open {
                    block: event["content_block"].clone(),
                    json: String::new(),
                });
            }
            "content_block_delta" => {
                let Some(Some(open)) = index.and_then(|i| self.blocks.get_mut(i)) else {
                    return Ok(None);
                };
                let delta = &event["delta"];
                match delta["type"].as_str().unwrap_or("") {
                    "text_delta" => {
                        let text = delta["text"].as_str().unwrap_or("");
                        append(&mut open.block, "text", text);
                        if !text.is_empty() {
                            return Ok(Some(Delta::Text {
                                block: index.unwrap_or(0),
                                text: text.to_string(),
                            }));
                        }
                    }
                    "input_json_delta" => open.json.push_str(delta["partial_json"].as_str().unwrap_or("")),
                    "thinking_delta" => append(&mut open.block, "thinking", delta["thinking"].as_str().unwrap_or("")),
                    "signature_delta" => append(&mut open.block, "signature", delta["signature"].as_str().unwrap_or("")),
                    "citations_delta" => {
                        if let Some(citation) = delta.get("citation") {
                            match open.block.get_mut("citations").and_then(Value::as_array_mut) {
                                Some(list) => list.push(citation.clone()),
                                None => open.block["citations"] = json!([citation]),
                            }
                        }
                    }
                    _ => {}
                }
            }
            "content_block_stop" => {
                if let Some(Some(open)) = index.and_then(|i| self.blocks.get_mut(i)) {
                    let takes_input = matches!(open.block["type"].as_str(), Some("tool_use" | "server_tool_use"));
                    if takes_input && !open.json.trim().is_empty() {
                        match serde_json::from_str::<Value>(&open.json) {
                            Ok(input) => open.block["input"] = input,
                            Err(_) => {
                                if let Some(id) = open.block["id"].as_str() {
                                    self.bad_inputs.push(id.to_string());
                                }
                                open.block["input"] = json!({});
                            }
                        }
                    }
                }
            }
            "message_delta" => {
                if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                    self.stop_reason = Some(reason.to_string());
                }
                self.usage.merge(&event["usage"]);
            }
            "message_stop" => self.done = true,
            "error" => return Err(ApiError::from_stream(event)),
            _ => {}
        }
        Ok(None)
    }

    pub(crate) fn finish(self) -> Result<ModelTurn, ApiError> {
        if !self.started || !self.done {
            return Err(ApiError::cut_off("the stream ended before the answer was complete"));
        }
        let content = self
            .blocks
            .into_iter()
            .flatten()
            .map(|open| open.block)
            .filter(|block| !(block["type"] == "text" && block["text"].as_str().is_none_or(str::is_empty)))
            .collect();
        Ok(ModelTurn {
            content,
            stop_reason: StopReason::parse(self.stop_reason.as_deref().unwrap_or("end_turn")),
            usage: self.usage,
            bad_inputs: self.bad_inputs,
        })
    }
}

// ---- the transport ------------------------------------------------------------

/// One streamed request to the model: its events, one by one, until the stream ends. The loop is
/// generic over this, so a test answers from a script and the app from the network.
pub(crate) trait Transport: Send + Sync {
    fn stream(
        &self,
        body: &Value,
        on_event: &mut (dyn FnMut(Value) + Send),
        cancel: &CancellationToken,
    ) -> impl Future<Output = Result<(), ApiError>> + Send;
}

enum Msg {
    Event(Value),
    Done,
    Failed(ApiError),
}

#[derive(Clone)]
pub(crate) struct HttpTransport {
    /// The headers that carry the key, and the version header where the server takes one.
    headers: Vec<(&'static str, String)>,
    /// Taken out of what the server sends back: a server can quote it.
    key: Option<ApiKey>,
    endpoint: String,
    /// Time to the first byte of an answer, and the longest silence inside one.
    patience: Duration,
    stall: Duration,
    near: bool,
}

impl HttpTransport {
    #[cfg(test)]
    pub(crate) fn new(key: ApiKey) -> Self {
        Self::to(&Place::anthropic(), Some(key))
    }

    pub(crate) fn to(place: &Place, key: Option<ApiKey>) -> Self {
        let (patience, stall) = match place.kind {
            AgentProvider::Anthropic => (RESPONSE_TIMEOUT, STALL_TIMEOUT),
            AgentProvider::Openai | AgentProvider::Custom => (PATIENT_TIMEOUT, PATIENT_TIMEOUT),
        };
        Self {
            headers: place.auth(key.as_ref()),
            key,
            endpoint: place.endpoint.clone(),
            patience,
            stall,
            near: place.near,
        }
    }

    #[cfg(test)]
    pub(crate) fn pointed_at(key: ApiKey, endpoint: String, stall: Duration) -> Self {
        Self {
            endpoint,
            stall,
            ..Self::new(key)
        }
    }
}

/// What every request of the assistant's is sent with: no redirects (the key would go along), and no proxy to a
/// server on this computer or its network, which a proxy could not reach and would be handed the key in clear.
pub(crate) fn base_config(near: bool) -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    let config = ureq::Agent::config_builder()
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .accept_encoding("identity")
        .user_agent(concat!("kerf/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_resolve(Some(CONNECT_TIMEOUT));
    if near {
        config.proxy(None)
    } else {
        config
    }
}

fn agent(patience: Duration, stall: Duration, near: bool) -> ureq::Agent {
    let config = base_config(near)
        .timeout_send_request(Some(patience))
        .timeout_recv_response(Some(patience))
        .timeout_per_read(Some(stall + READ_MARGIN))
        .timeout_recv_body(Some(BODY_TIMEOUT))
        .build();
    ureq::Agent::new_with_config(config)
}

/// Keys this short are the placeholders local servers take ("ollama"): replacing one would mangle the answer.
const SECRET_LEN: usize = 8;

/// `text` with the key taken out of it.
pub(crate) fn scrub(text: String, key: Option<&ApiKey>) -> String {
    match key.map(ApiKey::expose) {
        Some(key) if key.len() >= SECRET_LEN && text.contains(key) => text.replace(key, "<API key>"),
        _ => text,
    }
}

/// [`scrub`] over every string of a parsed event.
fn scrub_strings(value: &mut Value, key: Option<&ApiKey>) {
    match value {
        Value::String(text) => *text = scrub(std::mem::take(text), key),
        Value::Array(list) => list.iter_mut().for_each(|v| scrub_strings(v, key)),
        Value::Object(map) => map.values_mut().for_each(|v| scrub_strings(v, key)),
        _ => {}
    }
}

/// The request, on its own thread: events go to `tx` as they arrive.
fn run_request(agent: &ureq::Agent, transport: &HttpTransport, payload: &[u8], tx: &tokio::sync::mpsc::UnboundedSender<Msg>) {
    let key = transport.key.as_ref();
    let outcome = (|| -> Result<(), ApiError> {
        let mut request = agent.post(&transport.endpoint);
        for (name, value) in &transport.headers {
            request = request.header(*name, value.as_str());
        }
        let response = request
            .header("content-type", "application/json")
            .header("accept", "text/event-stream")
            .send(payload)
            .map_err(|e| ApiError::from_ureq(e, transport.near))?;
        let status = response.status().as_u16();
        let (parts, body) = response.into_parts();
        if !(200..300).contains(&status) {
            let mut text = String::new();
            let _ = body.into_reader().take(MAX_ERROR_BODY).read_to_string(&mut text);
            return Err(ApiError::from_response(status, &parts.headers, &scrub(text, key)).scrubbed(key));
        }
        let reader = body.into_with_config().limit(MAX_STREAM_BYTES).reader();
        let mut sse = SseLines::default();
        for line in std::io::BufReader::new(reader).lines() {
            let line = line.map_err(|e| ApiError::broke(&e))?;
            if let Some(data) = sse.push(&line) {
                // Chat Completions and Responses end with this; a server may keep the connection open past it.
                if data.trim() == "[DONE]" {
                    break;
                }
                if let Ok(mut event) = serde_json::from_str::<Value>(&scrub(data, key)) {
                    // Once more over what parsing made of it: a key in JSON escapes was not there to be found.
                    scrub_strings(&mut event, key);
                    // Messages and Responses say it is over in an event, and a server may keep the connection open
                    // past it.
                    let last = matches!(
                        event["type"].as_str(),
                        Some("message_stop" | "response.completed" | "response.incomplete" | "response.failed")
                    );
                    if tx.send(Msg::Event(event)).is_err() {
                        return Ok(());
                    }
                    if last {
                        break;
                    }
                }
            }
        }
        Ok(())
    })();
    let _ = tx.send(match outcome {
        Ok(()) => Msg::Done,
        Err(e) => Msg::Failed(e),
    });
}

impl Transport for HttpTransport {
    async fn stream(
        &self,
        body: &Value,
        on_event: &mut (dyn FnMut(Value) + Send),
        cancel: &CancellationToken,
    ) -> Result<(), ApiError> {
        let payload = serde_json::to_vec(body).map_err(|e| ApiError::network(format!("could not encode the request: {e}")))?;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let agent = agent(self.patience, self.stall, self.near);
        {
            let (agent, transport) = (agent.clone(), self.clone());
            std::thread::Builder::new()
                .name("agent-request".into())
                .spawn(move || run_request(&agent, &transport, &payload, &tx))
                .map_err(|e| ApiError::network(format!("could not start the request: {e}")))?;
        }
        let mut linger: Option<tokio::time::Instant> = None;
        loop {
            let wait = linger.map_or(self.stall, |end| end.saturating_duration_since(tokio::time::Instant::now()));
            let next = tokio::select! {
                _ = cancel.cancelled() => {
                    agent.shutdown();
                    return Err(ApiError::cancelled());
                }
                next = tokio::time::timeout(wait, rx.recv()) => next,
            };
            match next {
                Err(_) if linger.is_some() => {
                    agent.shutdown();
                    return Ok(());
                }
                Err(_) => {
                    agent.shutdown();
                    return Err(ApiError::new(
                        ErrorKind::Timeout,
                        format!("nothing arrived for {} s", self.stall.as_secs()),
                    ));
                }
                Ok(None) | Ok(Some(Msg::Done)) => return Ok(()),
                Ok(Some(Msg::Failed(e))) => return Err(e),
                Ok(Some(Msg::Event(event))) => {
                    let finished = event["choices"][0]["finish_reason"].as_str().is_some_and(|r| !r.is_empty());
                    if linger.is_none() && finished {
                        linger = Some(tokio::time::Instant::now() + LINGER);
                    }
                    on_event(event);
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod script {
    //! Streams written out as the events the API sends, for the loop's tests.

    use super::*;

    pub(crate) fn usage(input: u64, output: u64) -> Value {
        json!({ "input_tokens": input, "output_tokens": output, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0 })
    }

    /// A whole answer: blocks (`text`, `tool_use`, or any other block, whole) and why it stopped.
    pub(crate) fn answer(blocks: Vec<Value>, stop_reason: &str) -> Vec<Value> {
        let mut events = vec![
            json!({ "type": "message_start", "message": { "id": "msg_1", "role": "assistant", "content": [], "usage": usage(100, 1) } }),
            json!({ "type": "ping" }),
        ];
        for (index, block) in blocks.into_iter().enumerate() {
            match block["type"].as_str().unwrap_or("") {
                "text" => {
                    let text = block["text"].as_str().unwrap_or("").to_string();
                    events.push(
                        json!({ "type": "content_block_start", "index": index, "content_block": { "type": "text", "text": "" } }),
                    );
                    let middle = text.char_indices().nth(text.chars().count() / 2).map_or(0, |(i, _)| i);
                    for part in [&text[..middle], &text[middle..]] {
                        events.push(json!({ "type": "content_block_delta", "index": index, "delta": { "type": "text_delta", "text": part } }));
                    }
                }
                "tool_use" => {
                    let input = block["input"].to_string();
                    events.push(json!({ "type": "content_block_start", "index": index, "content_block": { "type": "tool_use", "id": block["id"], "name": block["name"], "input": {} } }));
                    let middle = input.len() / 2;
                    for part in [&input[..middle], &input[middle..]] {
                        events.push(json!({ "type": "content_block_delta", "index": index, "delta": { "type": "input_json_delta", "partial_json": part } }));
                    }
                }
                _ => events.push(json!({ "type": "content_block_start", "index": index, "content_block": block })),
            }
            events.push(json!({ "type": "content_block_stop", "index": index }));
        }
        events.push(json!({ "type": "message_delta", "delta": { "stop_reason": stop_reason, "stop_sequence": null }, "usage": { "output_tokens": 42 } }));
        events.push(json!({ "type": "message_stop" }));
        events
    }

    pub(crate) fn text(text: &str) -> Vec<Value> {
        answer(vec![json!({ "type": "text", "text": text })], "end_turn")
    }

    pub(crate) fn call(id: &str, name: &str, input: Value) -> Value {
        json!({ "type": "tool_use", "id": id, "name": name, "input": input })
    }

    pub(crate) fn tools(calls: Vec<Value>) -> Vec<Value> {
        answer(calls, "tool_use")
    }

    /// What one scripted request does: answers with these events, or fails.
    pub(crate) enum Step {
        Events(Vec<Value>),
        /// Some events, then the failure (a stream that breaks).
        Broken(Vec<Value>, ApiError),
        Fail(ApiError),
        /// Never answers: the request waits for the cancel.
        Hang,
    }

    pub(crate) struct Scripted {
        steps: std::sync::Mutex<std::collections::VecDeque<Step>>,
        pub(crate) requests: std::sync::Mutex<Vec<Value>>,
    }

    impl Scripted {
        pub(crate) fn new(steps: Vec<Step>) -> Self {
            Self {
                steps: std::sync::Mutex::new(steps.into()),
                requests: std::sync::Mutex::new(Vec::new()),
            }
        }

        pub(crate) fn sent(&self) -> Vec<Value> {
            self.requests.lock().unwrap().clone()
        }
    }

    impl Transport for Scripted {
        async fn stream(
            &self,
            body: &Value,
            on_event: &mut (dyn FnMut(Value) + Send),
            cancel: &CancellationToken,
        ) -> Result<(), ApiError> {
            self.requests.lock().unwrap().push(body.clone());
            let step = self
                .steps
                .lock()
                .unwrap()
                .pop_front()
                .expect("the script has no step for this request");
            match step {
                Step::Events(events) => {
                    events.into_iter().for_each(on_event);
                    Ok(())
                }
                Step::Broken(events, error) => {
                    events.into_iter().for_each(on_event);
                    Err(error)
                }
                Step::Fail(error) => Err(error),
                Step::Hang => {
                    cancel.cancelled().await;
                    Err(ApiError::cancelled())
                }
            }
        }
    }

    pub(crate) fn error(status: u16, kind: &str, message: &str) -> ApiError {
        let body =
            json!({ "type": "error", "error": { "type": kind, "message": message }, "request_id": "req_test" }).to_string();
        ApiError::from_response(status, &ureq::http::HeaderMap::new(), &body)
    }

    /// What one request to a [`Server`] is answered with.
    pub(crate) struct Answer {
        pub status: u16,
        pub body: String,
    }

    impl Answer {
        pub(crate) fn ok(body: impl Into<String>) -> Self {
            Self {
                status: 200,
                body: body.into(),
            }
        }
    }

    /// The Messages API's events as it streams them.
    pub(crate) fn sse(events: &[Value]) -> String {
        events
            .iter()
            .map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap_or("")))
            .collect()
    }

    /// One Responses answer as a server streams it: each item when done, then the whole response.
    pub(crate) fn response(items: &[Value]) -> String {
        let mut events = vec![json!({ "type": "response.created", "response": { "status": "in_progress" } })];
        for (index, item) in items.iter().enumerate() {
            events.push(json!({ "type": "response.output_item.added", "output_index": index, "item": { "type": item["type"] } }));
            events.push(json!({ "type": "response.output_item.done", "output_index": index, "item": item }));
        }
        events.push(json!({ "type": "response.completed", "response": { "status": "completed", "output": items, "usage": { "input_tokens": 10, "output_tokens": 2 } } }));
        sse(&events)
    }

    /// One Chat Completions answer as a server streams it: words, or calls with their arguments in two pieces.
    pub(crate) fn completion(text: &str, calls: &[(&str, &str, Value)]) -> String {
        let mut chunks = Vec::new();
        let delta = |delta: Value| json!({ "choices": [{ "index": 0, "delta": delta, "finish_reason": null }] });
        if !text.is_empty() {
            chunks.push(delta(json!({ "role": "assistant", "content": text })));
        }
        for (index, (id, name, input)) in calls.iter().enumerate() {
            let arguments = input.to_string();
            let (head, tail) = arguments.split_at(arguments.len() / 2);
            chunks.push(delta(json!({ "tool_calls": [{ "index": index, "id": id, "type": "function", "function": { "name": name, "arguments": head } }] })));
            chunks.push(delta(
                json!({ "tool_calls": [{ "index": index, "function": { "arguments": tail } }] }),
            ));
        }
        let reason = if calls.is_empty() { "stop" } else { "tool_calls" };
        chunks.push(json!({ "choices": [{ "index": 0, "delta": {}, "finish_reason": reason }] }));
        chunks.push(json!({ "choices": [], "usage": { "prompt_tokens": 10, "completion_tokens": 2 } }));
        let mut body: String = chunks.iter().map(|c| format!("data: {c}\n\n")).collect();
        body.push_str("data: [DONE]\n\n");
        body
    }

    #[derive(Debug, Clone)]
    pub(crate) struct Seen {
        /// `POST /v1/chat/completions HTTP/1.1`
        pub line: String,
        /// The header lines, lower case.
        pub headers: Vec<String>,
        pub body: String,
    }

    impl Seen {
        pub(crate) fn header(&self, name: &str) -> Option<&str> {
            self.headers
                .iter()
                .find_map(|h| h.strip_prefix(name).and_then(|rest| rest.strip_prefix(':')).map(str::trim))
        }

        pub(crate) fn json(&self) -> Value {
            serde_json::from_str(&self.body).unwrap_or_else(|e| panic!("{e}: {}", self.body))
        }
    }

    /// An address nothing listens on: a port that is bound, so no other test is given it, and never listened to. macOS
    /// drops what is sent to such a port instead of refusing it, so there it is one the system never gives out.
    pub(crate) fn nobody() -> (Option<tokio::net::TcpSocket>, String) {
        if cfg!(target_os = "macos") {
            return (None, "http://127.0.0.1:1".to_string());
        }
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let url = format!("http://{}", socket.local_addr().unwrap());
        (Some(socket), url)
    }

    /// A server on a local socket that answers one request with each of `answers`, in order, and then stops
    /// listening.
    pub(crate) struct Server {
        /// `http://127.0.0.1:port`
        pub url: String,
        seen: std::sync::Arc<std::sync::Mutex<Vec<Seen>>>,
    }

    impl Server {
        pub(crate) fn start(answers: Vec<Answer>) -> Self {
            use std::io::{BufRead, BufReader, Read, Write};
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let kept = seen.clone();
            std::thread::spawn(move || {
                for answer in answers {
                    let Ok((socket, _)) = listener.accept() else { return };
                    let mut reader = BufReader::new(socket);
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let mut headers = Vec::new();
                    loop {
                        let mut header = String::new();
                        reader.read_line(&mut header).unwrap();
                        let header = header.trim();
                        if header.is_empty() {
                            break;
                        }
                        headers.push(header.to_ascii_lowercase());
                    }
                    let length = headers
                        .iter()
                        .find_map(|h| h.strip_prefix("content-length:"))
                        .map_or(0, |v| v.trim().parse::<usize>().unwrap());
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    kept.lock().unwrap().push(Seen {
                        line: line.trim().to_string(),
                        headers,
                        body: String::from_utf8(body).unwrap(),
                    });
                    let kind = if answer.body.starts_with('{') {
                        "application/json"
                    } else {
                        "text/event-stream"
                    };
                    let head = format!(
                        "HTTP/1.1 {} Answered\r\ncontent-type: {kind}\r\nconnection: close\r\ncontent-length: {}\r\n\r\n",
                        answer.status,
                        answer.body.len()
                    );
                    let mut socket = reader.into_inner();
                    let _ = socket.write_all(head.as_bytes());
                    let _ = socket.write_all(answer.body.as_bytes());
                }
            });
            Self { url, seen }
        }

        pub(crate) fn seen(&self) -> Vec<Seen> {
            self.seen.lock().unwrap().clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::provider::AgentFormat;
    use super::script::*;
    use super::*;

    fn fold(events: Vec<Value>) -> Result<(ModelTurn, String), ApiError> {
        let mut acc = Accumulator::default();
        let mut shown = String::new();
        for event in &events {
            if let Some(Delta::Text { text, .. }) = acc.push(event)? {
                shown.push_str(&text);
            }
        }
        acc.finish().map(|turn| (turn, shown))
    }

    #[test]
    fn a_text_answer_streams_its_words_and_ends_the_turn() {
        let (turn, shown) = fold(text("Cut the intro, keep the joke.")).unwrap();
        assert_eq!(shown, "Cut the intro, keep the joke.");
        assert_eq!(turn.text(), shown);
        assert_eq!(turn.stop_reason, StopReason::EndTurn);
        assert_eq!(turn.usage.input_tokens, 100);
        assert_eq!(turn.usage.output_tokens, 42, "the cumulative count of message_delta wins");
        assert!(turn.tool_uses().is_empty());
    }

    #[test]
    fn tool_input_arrives_in_pieces_and_is_parsed_at_the_block_stop() {
        let calls = vec![
            call("toolu_1", "split", json!({ "clip_id": "c1", "at": 1.5 })),
            call("toolu_2", "list_assets", json!({})),
        ];
        let (turn, _) = fold(tools(calls)).unwrap();
        assert_eq!(turn.stop_reason, StopReason::ToolUse);
        let uses = turn.tool_uses();
        assert_eq!(uses.len(), 2);
        assert_eq!(uses[0].name, "split");
        assert_eq!(uses[0].input, json!({ "clip_id": "c1", "at": 1.5 }));
        assert_eq!(uses[1].input, json!({}), "a call with no arguments streams no json at all");
        assert!(turn.bad_inputs.is_empty());
    }

    #[test]
    fn a_reply_cut_by_max_tokens_names_the_calls_it_garbled() {
        let mut events = tools(vec![call("toolu_1", "split", json!({ "clip_id": "c1", "at": 1.5 }))]);
        let cut = events.iter().position(|e| e["delta"]["type"] == "input_json_delta").unwrap();
        events[cut]["delta"]["partial_json"] = json!("{\"clip_id\": \"c1\", \"a");
        events.remove(cut + 1);
        let (turn, _) = fold(events).unwrap();
        assert_eq!(turn.bad_inputs, vec!["toolu_1".to_string()]);
    }

    #[test]
    fn blocks_that_must_be_replayed_are_kept_whole_and_empty_text_is_dropped() {
        let thinking = json!({ "type": "thinking", "thinking": "", "signature": "sig" });
        let server = json!({ "type": "server_tool_use", "id": "srvtoolu_1", "name": "tool_search_tool_regex", "input": { "pattern": "split" } });
        let found = json!({ "type": "tool_search_tool_result", "tool_use_id": "srvtoolu_1", "content": { "type": "tool_search_tool_search_result", "tool_references": [{ "type": "tool_reference", "tool_name": "split" }] } });
        let events = answer(
            vec![
                thinking.clone(),
                json!({ "type": "text", "text": "" }),
                server.clone(),
                found.clone(),
                call("toolu_1", "split", json!({})),
            ],
            "tool_use",
        );
        let (turn, _) = fold(events).unwrap();
        assert_eq!(turn.content.len(), 4);
        assert_eq!(turn.content[0], thinking);
        assert_eq!(turn.content[1]["input"], server["input"]);
        assert_eq!(turn.content[2], found);
        assert_eq!(turn.tool_uses().len(), 1, "a server tool call is not one for us to run");
    }

    #[test]
    fn thinking_and_signature_deltas_build_the_block_the_api_wants_back() {
        let events = vec![
            json!({ "type": "message_start", "message": { "usage": usage(1, 1) } }),
            json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "thinking", "thinking": "" } }),
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "thinking_delta", "thinking": "Let me " } }),
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "thinking_delta", "thinking": "see." } }),
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "signature_delta", "signature": "abc" } }),
            json!({ "type": "content_block_stop", "index": 0 }),
            json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" }, "usage": { "output_tokens": 3 } }),
            json!({ "type": "message_stop" }),
        ];
        let (turn, shown) = fold(events).unwrap();
        assert_eq!(shown, "", "thinking is not shown as the answer");
        assert_eq!(
            turn.content,
            vec![json!({ "type": "thinking", "thinking": "Let me see.", "signature": "abc" })]
        );
    }

    #[test]
    fn unknown_events_are_ignored_and_a_stream_error_is_an_error() {
        let mut acc = Accumulator::default();
        assert_eq!(acc.push(&json!({ "type": "something_new", "x": 1 })).unwrap(), None);
        let error = acc
            .push(&json!({ "type": "error", "error": { "type": "overloaded_error", "message": "Overloaded" } }))
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Overloaded);
        assert!(error.retryable());
    }

    #[test]
    fn a_stream_that_stops_short_is_cut_off_not_a_short_answer() {
        let mut events = text("half an ans");
        events.truncate(events.len() - 2);
        let error = fold(events).unwrap_err();
        assert_eq!(error.kind, ErrorKind::CutOff);
        assert!(error.retryable());
    }

    #[test]
    fn server_sent_events_are_read_line_by_line() {
        let mut sse = SseLines::default();
        let mut out = Vec::new();
        for line in [
            "event: message_start",
            "data: {\"type\":\"message_start\"}",
            "",
            ": a comment",
            "data:{\"a\":",
            "data: 1}",
            "",
            "",
            "retry: 5",
            "",
        ] {
            out.extend(sse.push(line));
        }
        assert_eq!(
            out,
            vec!["{\"type\":\"message_start\"}".to_string(), "{\"a\":\n1}".to_string()]
        );
    }

    fn headers(pairs: &[(&str, &str)]) -> ureq::http::HeaderMap {
        let mut map = ureq::http::HeaderMap::new();
        for (name, value) in pairs {
            map.insert(
                ureq::http::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                ureq::http::HeaderValue::from_str(value).unwrap(),
            );
        }
        map
    }

    #[test]
    fn http_errors_are_told_apart_by_what_the_user_can_do() {
        let body =
            |kind: &str, message: &str| json!({ "type": "error", "error": { "type": kind, "message": message } }).to_string();
        let kind = |status: u16, text: &str| ApiError::from_response(status, &headers(&[]), text).kind;
        assert_eq!(
            kind(401, &body("authentication_error", "invalid x-api-key")),
            ErrorKind::InvalidKey
        );
        assert_eq!(kind(402, &body("billing_error", "credit")), ErrorKind::Billing);
        assert_eq!(kind(403, &body("permission_error", "no")), ErrorKind::Permission);
        assert_eq!(kind(404, &body("not_found_error", "model")), ErrorKind::NotFound);
        assert_eq!(kind(413, &body("request_too_large", "big")), ErrorKind::TooLarge);
        assert_eq!(kind(429, &body("rate_limit_error", "slow down")), ErrorKind::RateLimited);
        assert_eq!(kind(500, &body("api_error", "oops")), ErrorKind::Server);
        assert_eq!(kind(504, "<html>gateway</html>"), ErrorKind::Server);
        assert_eq!(kind(529, &body("overloaded_error", "Overloaded")), ErrorKind::Overloaded);
        assert_eq!(
            kind(
                400,
                &body("invalid_request_error", "You have reached your specified API usage limits.")
            ),
            ErrorKind::SpendLimit
        );
        let spend = json!({ "type": "error", "error": { "type": "rate_limit_error", "message": "limit", "details": { "error_code": "enforced_spend_limit_reached" } } }).to_string();
        assert_eq!(kind(429, &spend), ErrorKind::SpendLimit);
        for fatal in [
            ErrorKind::InvalidKey,
            ErrorKind::Billing,
            ErrorKind::Permission,
            ErrorKind::NotFound,
            ErrorKind::BadRequest,
            ErrorKind::TooLarge,
            ErrorKind::SpendLimit,
        ] {
            let mut error = ApiError::new(fatal, "x");
            assert!(!error.retryable(), "{fatal:?}");
            error.should_retry = Some(true);
            assert!(!error.retryable(), "{fatal:?} stays fatal whatever the header says");
        }
    }

    #[test]
    fn retry_after_and_should_retry_come_from_the_headers() {
        let error = ApiError::from_response(
            429,
            &headers(&[("retry-after", "12"), ("request-id", "req_abc"), ("x-should-retry", "true")]),
            "{}",
        );
        assert_eq!(error.retry_after, Some(Duration::from_secs(12)));
        assert_eq!(error.request_id.as_deref(), Some("req_abc"));
        assert!(error.retryable());
        let said = error.user_message(&Place::anthropic());
        assert!(said.contains("12 s"), "{said}");
        let told_not = ApiError::from_response(529, &headers(&[("x-should-retry", "false")]), "{}");
        assert!(!told_not.retryable());
    }

    #[test]
    fn a_retry_after_no_duration_can_hold_is_capped_and_never_panics() {
        for huge in ["1e30", "99999999999999999999", "1.8446744073709552e19"] {
            let error = ApiError::from_response(429, &headers(&[("retry-after", huge)]), "{}");
            assert_eq!(error.retry_after, Some(RETRY_AFTER_MAX), "{huge}");
        }
        let forever = ApiError::from_response(429, &headers(&[("retry-after", "inf")]), "{}");
        assert_eq!(forever.retry_after, Some(RETRY_AFTER_MAX));
        for odd in ["-5", "NaN", "soon", ""] {
            let error = ApiError::from_response(429, &headers(&[("retry-after", odd)]), "{}");
            assert_eq!(error.retry_after, None, "{odd:?}");
        }
        let day_and_a_bit = ApiError::from_response(429, &headers(&[("retry-after", "100000")]), "{}");
        assert_eq!(day_and_a_bit.retry_after, Some(RETRY_AFTER_MAX));
    }

    #[test]
    fn user_messages_say_what_to_do_and_never_hold_a_key() {
        let key = "sk-ant-api03-secret-secret-secret-1234";
        for kind in [
            ErrorKind::InvalidKey,
            ErrorKind::Billing,
            ErrorKind::Permission,
            ErrorKind::NotFound,
            ErrorKind::BadRequest,
            ErrorKind::TooLarge,
            ErrorKind::RateLimited,
            ErrorKind::SpendLimit,
            ErrorKind::Overloaded,
            ErrorKind::Server,
            ErrorKind::Network,
            ErrorKind::Timeout,
            ErrorKind::CutOff,
            ErrorKind::NotListening,
            ErrorKind::Cancelled,
        ] {
            let message = ApiError::new(kind, "it broke").user_message(&Place::anthropic());
            assert!(!message.is_empty() && !message.contains(key), "{kind:?}");
        }
        assert!(ApiError::new(ErrorKind::InvalidKey, "")
            .user_message(&Place::anthropic())
            .contains("Settings > Agent"));
    }

    #[test]
    fn the_request_names_the_model_and_marks_what_to_cache() {
        let tools = [json!({ "name": "t" })];
        let messages = [json!({ "role": "user", "content": "hi" })];
        let body = request_body(&RequestSpec {
            model: "claude-sonnet-5-5",
            system: "be brief",
            tools: &tools,
            messages: &messages,
        });
        assert_eq!(body["model"], "claude-sonnet-5-5");
        assert_eq!(body["stream"], true);
        assert_eq!(body["cache_control"], json!({ "type": "ephemeral" }));
        assert_eq!(body["system"][0]["cache_control"], json!({ "type": "ephemeral" }));
        assert!(body.get("temperature").is_none() && body.get("thinking").is_none());
        assert_eq!(body["messages"], json!(messages));
    }

    #[test]
    fn a_model_id_is_checked_before_it_is_kept() {
        assert_eq!(check_model("  claude-opus-5-5 ").unwrap(), "claude-opus-5-5");
        for bad in ["", "   ", "a b", "claude\nx", "x/y", &"a".repeat(81)] {
            assert!(check_model(bad).is_err(), "{bad:?}");
        }
        for (id, _) in MODELS {
            assert!(check_model(id).is_ok());
        }
        assert!(MODELS.iter().any(|(id, _)| *id == DEFAULT_MODEL));
    }

    /// One HTTP answer on a local socket: `status`, `extra` headers, then `body`. Returns the address and
    /// what the client sent.
    fn serve_once(status: &str, extra: &str, body: String) -> (String, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}/v1/messages", listener.local_addr().unwrap());
        let head = format!(
            "HTTP/1.1 {status}\r\n{extra}Connection: close\r\ncontent-length: {}\r\n\r\n",
            body.len()
        );
        let handle = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut seen = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = socket.read(&mut chunk).unwrap();
                seen.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&seen).to_string();
                if let Some((head_text, rest)) = text.split_once("\r\n\r\n") {
                    let want = head_text
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if rest.len() >= want {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            socket.write_all(head.as_bytes()).unwrap();
            socket.write_all(body.as_bytes()).unwrap();
            String::from_utf8_lossy(&seen).to_string()
        });
        (addr, handle)
    }

    fn test_key() -> ApiKey {
        ApiKey::parse(AgentProvider::Anthropic, "sk-ant-api03-abcdefghijklmnopqrstuvwxyz").unwrap()
    }

    #[tokio::test]
    async fn the_http_transport_sends_the_headers_and_streams_the_events() {
        let sse: String = text("Hello there")
            .iter()
            .map(|e| format!("event: {}\ndata: {}\n\n", e["type"].as_str().unwrap(), e))
            .collect();
        let (addr, server) = serve_once("200 OK", "content-type: text/event-stream\r\n", sse);
        let transport = HttpTransport::pointed_at(test_key(), addr, Duration::from_secs(10));
        let mut acc = Accumulator::default();
        let body = json!({ "model": "m", "messages": [] });
        transport
            .stream(&body, &mut |event| drop(acc.push(&event)), &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(acc.finish().unwrap().text(), "Hello there");
        let request = server.join().unwrap().to_ascii_lowercase();
        assert!(request.starts_with("post /v1/messages"), "{request}");
        assert!(request.contains("x-api-key: sk-ant-api03-abcdefghijklmnopqrstuvwxyz"));
        assert!(request.contains(&format!("anthropic-version: {API_VERSION}")));
        assert!(request.contains("content-type: application/json"));
        assert!(request.contains(r#"{"messages":[],"model":"m"}"#), "{request}");
    }

    #[tokio::test]
    async fn the_http_transport_turns_an_error_answer_into_a_classified_error() {
        let body = json!({ "type": "error", "error": { "type": "rate_limit_error", "message": "slow down" } }).to_string();
        let (addr, server) = serve_once("429 Too Many Requests", "retry-after: 7\r\nrequest-id: req_9\r\n", body);
        let transport = HttpTransport::pointed_at(test_key(), addr, Duration::from_secs(10));
        let error = transport
            .stream(&json!({}), &mut |_| {}, &CancellationToken::new())
            .await
            .unwrap_err();
        server.join().unwrap();
        assert_eq!(error.kind, ErrorKind::RateLimited);
        assert_eq!(error.retry_after, Some(Duration::from_secs(7)));
        assert_eq!(error.request_id.as_deref(), Some("req_9"));
        assert_eq!(error.message, "slow down");
    }

    #[tokio::test]
    async fn the_http_transport_reports_a_refused_connection_as_the_network() {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let transport = HttpTransport::pointed_at(
            test_key(),
            format!("http://127.0.0.1:{port}/v1/messages"),
            Duration::from_secs(10),
        );
        let error = transport
            .stream(&json!({}), &mut |_| {}, &CancellationToken::new())
            .await
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Network);
        assert!(error.retryable());
    }

    #[tokio::test]
    async fn the_http_transport_stops_on_cancel_and_on_a_silent_connection() {
        use std::io::Read;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}/v1/messages", listener.local_addr().unwrap());
        let (done, wait) = std::sync::mpsc::channel::<()>();
        let silent = std::thread::spawn(move || {
            let mut held = Vec::new();
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().unwrap();
                socket.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
                let _ = socket.read(&mut [0u8; 8192]);
                held.push(socket);
            }
            let _ = wait.recv_timeout(Duration::from_secs(30));
        });
        let cancel = CancellationToken::new();
        let stopper = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            stopper.cancel();
        });
        let transport = HttpTransport::pointed_at(test_key(), addr.clone(), Duration::from_secs(30));
        let started = std::time::Instant::now();
        let error = transport.stream(&json!({}), &mut |_| {}, &cancel).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
        assert!(started.elapsed() < Duration::from_secs(5));
        let quick = HttpTransport::pointed_at(test_key(), addr, Duration::from_millis(300));
        let error = quick
            .stream(&json!({}), &mut |_| {}, &CancellationToken::new())
            .await
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Timeout);
        assert!(error.retryable());
        drop(done);
        silent.join().unwrap();
    }

    #[test]
    fn another_servers_error_shapes_are_told_apart_too() {
        let of = |status: u16, body: &str| ApiError::from_response(status, &headers(&[]), body);
        assert_eq!(of(404, r#"{"error":"model 'x' not found"}"#).message, "model 'x' not found");
        assert_eq!(of(400, r#"{"object":"error","message":"bad tool"}"#).message, "bad tool");
        assert_eq!(of(422, r#"{"detail":"unknown field"}"#).message, "unknown field");
        assert_eq!(of(302, "").message, "HTTP 302, a redirect, which is not followed");
        assert_eq!(of(500, "<html>").message, "HTTP 500");
        for (status, code, kind) in [
            (429, "insufficient_quota", ErrorKind::Billing),
            (400, "context_length_exceeded", ErrorKind::TooLarge),
            (400, "model_not_found", ErrorKind::NotFound),
        ] {
            let body = json!({ "error": { "message": "m", "code": code } }).to_string();
            assert_eq!(of(status, &body).kind, kind, "{code}");
        }
        let named = ApiError::from_response(500, &headers(&[("x-request-id", "req_o")]), "{}");
        assert_eq!(named.request_id.as_deref(), Some("req_o"));
    }

    #[test]
    fn a_picture_refused_in_another_servers_words_is_known() {
        let refused = |status: u16, said: &str| {
            let body = json!({ "error": { "message": said } }).to_string();
            ApiError::from_response(status, &headers(&[]), &body).refuses_images()
        };
        for (status, said) in [
            (400, "this model does not support multimodal requests"),
            (400, "this model is missing data required for image input"),
            (400, "qwen3 does not support vision"),
            (404, "No endpoints found that support image input"),
            (500, "image input is not supported - hint: you may need to provide the mmproj"),
        ] {
            assert!(refused(status, said), "{status} {said}");
        }
        for (status, said) in [(404, "model not found"), (500, "out of memory"), (401, "image")] {
            assert!(!refused(status, said), "{status} {said}");
        }
    }

    fn own_server(url: &str, format: AgentFormat) -> Place {
        super::super::provider::place(&crate::settings::Settings {
            agent_provider: AgentProvider::Custom,
            agent_custom_url: url.to_string(),
            agent_custom_format: format,
            ..Default::default()
        })
        .unwrap()
    }

    /// Answers one request with `pieces`, a moment apart, and then neither ends the stream nor closes the
    /// connection. Says when the client gave the connection up.
    fn serve_and_stay(pieces: Vec<String>) -> (String, std::sync::mpsc::Receiver<()>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let (tx, left) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut chunk = [0u8; 4096];
            let _ = socket.read(&mut chunk);
            let _ = socket.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n");
            for piece in pieces {
                let _ = socket.write_all(piece.as_bytes());
                std::thread::sleep(Duration::from_millis(200));
            }
            while socket.read(&mut chunk).is_ok_and(|n| n > 0) {}
            let _ = tx.send(());
        });
        (url, left)
    }

    #[tokio::test]
    async fn a_server_that_keeps_the_connection_open_after_its_last_word_is_not_waited_on() {
        let data = |event: Value| format!("data: {event}\n\n");
        // Chat Completions without `[DONE]`: the token counts still come in.
        let completions = vec![
            data(json!({ "choices": [{ "delta": { "content": "Hi." }, "finish_reason": "stop" }] })),
            data(json!({ "choices": [], "usage": { "prompt_tokens": 5 } })),
        ];
        let messages = vec![text("Hi.").into_iter().map(data).collect::<String>()];
        let whole = text("Hi.").len();
        for (format, pieces, events) in [
            (AgentFormat::ChatCompletions, completions, 2),
            (AgentFormat::Messages, messages, whole),
        ] {
            let (url, left) = serve_and_stay(pieces);
            let transport = HttpTransport::to(&own_server(&url, format), None);
            let body = json!({});
            let mut seen = Vec::new();
            let mut on_event = |event| seen.push(event);
            let cancel = CancellationToken::new();
            tokio::time::timeout(Duration::from_secs(15), transport.stream(&body, &mut on_event, &cancel))
                .await
                .unwrap_or_else(|_| panic!("{format:?}: still waiting"))
                .unwrap();
            assert_eq!(seen.len(), events, "{format:?}: {seen:?}");
            left.recv_timeout(Duration::from_secs(10)).unwrap();
        }
    }

    #[tokio::test]
    async fn running_into_a_limit_of_our_own_is_not_asked_again() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let _ = socket.read(&mut [0u8; 4096]);
            let _ = socket.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n");
            // Comment lines, which carry no event: more of them than a stream may hold.
            let line = format!(":{}\n", "x".repeat(64 * 1024 - 2));
            for _ in 0..=MAX_STREAM_BYTES / line.len() as u64 {
                if socket.write_all(line.as_bytes()).is_err() {
                    break;
                }
            }
            // Closed with the request unread, the connection is reset and the end of the stream lost.
            while socket.read(&mut [0u8; 4096]).is_ok_and(|n| n > 0) {}
        });
        let transport = HttpTransport::to(&own_server(&url, AgentFormat::ChatCompletions), None);
        let too_much = transport
            .stream(&json!({}), &mut |_| {}, &CancellationToken::new())
            .await
            .unwrap_err();
        assert_eq!(too_much.kind, ErrorKind::CutOff, "{too_much:?}");
        assert!(!too_much.retryable(), "{too_much:?}");

        let too_long = ureq::Error::Timeout(ureq::Timeout::RecvBody).into_io();
        assert!(!ApiError::broke(&too_long).retryable());
        assert!(ApiError::broke(&std::io::ErrorKind::ConnectionReset.into()).retryable());

        let openai = super::super::provider::place(&crate::settings::Settings {
            agent_provider: AgentProvider::Openai,
            ..Default::default()
        })
        .unwrap();
        let transport = HttpTransport::to(&openai, None);
        assert_eq!((transport.patience, transport.stall), (PATIENT_TIMEOUT, PATIENT_TIMEOUT));
        let anthropic = HttpTransport::to(&Place::anthropic(), None);
        assert_eq!((anthropic.patience, anthropic.stall), (RESPONSE_TIMEOUT, STALL_TIMEOUT));
    }

    /// ureq takes its proxy from the environment, which is the whole process's: the request is made in a process of
    /// its own, this test run again with a proxy set that nothing listens at.
    #[tokio::test]
    async fn a_server_nearby_is_asked_directly_whatever_proxy_the_environment_names() {
        const CHILD: &str = "KERF_TEST_SERVER_BEHIND_A_PROXY";
        if let Ok(url) = std::env::var(CHILD) {
            let transport = HttpTransport::to(&own_server(&url, AgentFormat::ChatCompletions), None);
            transport
                .stream(&json!({}), &mut |_| {}, &CancellationToken::new())
                .await
                .unwrap();
            return;
        }
        let server = Server::start(vec![Answer::ok(completion("Hi.", &[]))]);
        let (_held, proxy) = nobody();
        let module = module_path!().split_once("::").unwrap().1;
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                &format!("{module}::a_server_nearby_is_asked_directly_whatever_proxy_the_environment_names"),
            ])
            .env(CHILD, format!("{}/v1", server.url))
            .env("ALL_PROXY", &proxy)
            .env_remove("NO_PROXY")
            .env_remove("no_proxy")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&child.stdout);
        assert!(child.status.success(), "{said}");
        assert_eq!(server.seen().len(), 1, "{said}");
    }

    #[tokio::test]
    async fn a_server_that_is_not_running_is_said_to_be_so_and_is_not_asked_again() {
        let (_held, nobody) = nobody();
        let place = own_server(&format!("{nobody}/v1"), AgentFormat::ChatCompletions);
        let transport = HttpTransport::to(&place, None);
        assert_eq!(
            (transport.patience, transport.stall),
            (PATIENT_TIMEOUT, PATIENT_TIMEOUT),
            "a local model is slow to its first word"
        );
        let error = transport
            .stream(&json!({}), &mut |_| {}, &CancellationToken::new())
            .await
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::NotListening, "{error:?}");
        assert!(!error.retryable());
    }

    #[tokio::test]
    async fn a_key_a_server_repeats_is_taken_out_of_what_is_read_from_it() {
        const KEY: &str = "local-secret-key";
        let in_stream = json!({ "type": "error", "error": { "type": "api_error", "message": format!("{KEY} is odd") } });
        let server = Server::start(vec![
            Answer::ok(format!("data: {in_stream}\n\n")),
            Answer {
                status: 500,
                body: json!({ "error": { "message": KEY } }).to_string(),
            },
        ]);
        let place = own_server(&format!("{}/v1", server.url), AgentFormat::Messages);
        let transport = HttpTransport::to(&place, ApiKey::parse(AgentProvider::Custom, KEY).ok());
        let mut heard = Vec::new();
        transport
            .stream(&json!({}), &mut |event| heard.push(event), &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(heard[0]["error"]["message"], "<API key> is odd");
        let error = transport
            .stream(&json!({}), &mut |_| {}, &CancellationToken::new())
            .await
            .unwrap_err();
        assert_eq!(error.message, "<API key>");
    }

    #[tokio::test]
    async fn a_key_repeated_in_json_escapes_is_taken_out_once_parsed() {
        const KEY: &str = "local/secret-key";
        let key = || ApiKey::parse(AgentProvider::Custom, KEY).unwrap();
        // Two spellings of the key that are not the key's own letters.
        let in_stream = r#"data: {"error":{"message":"local\/secret-key is odd"},"id":"\u006cocal/secret-key"}"#;
        let (addr, server) = serve_once("200 OK", "content-type: text/event-stream\r\n", format!("{in_stream}\n\n"));
        let mut heard = Vec::new();
        HttpTransport::pointed_at(key(), addr, Duration::from_secs(10))
            .stream(&json!({}), &mut |event| heard.push(event), &CancellationToken::new())
            .await
            .unwrap();
        server.join().unwrap();
        assert_eq!(
            heard,
            [json!({ "error": { "message": "<API key> is odd" }, "id": "<API key>" })]
        );

        let (addr, server) = serve_once(
            "401 Unauthorized",
            &format!("x-request-id: {KEY}\r\n"),
            r#"{"error":{"message":"no key local\/secret-key here"}}"#.to_string(),
        );
        let error = HttpTransport::pointed_at(key(), addr, Duration::from_secs(10))
            .stream(&json!({}), &mut |_| {}, &CancellationToken::new())
            .await
            .unwrap_err();
        server.join().unwrap();
        assert_eq!(error.message, "no key <API key> here");
        assert_eq!(error.request_id.as_deref(), Some("<API key>"));
    }

    #[test]
    fn a_server_that_says_a_great_deal_fills_no_notice() {
        let body = json!({ "error": { "message": "no ".repeat(20_000) } }).to_string();
        let mut error = ApiError::from_response(500, &ureq::http::HeaderMap::new(), &body);
        error.request_id = Some("r".repeat(20_000));
        let said = error.user_message(&own_server("http://localhost:11434/v1", AgentFormat::ChatCompletions));
        assert!(
            said.len() < 2 * SAID_CHARS + 200 && said.contains("no no no"),
            "{}",
            said.len()
        );
    }
}
