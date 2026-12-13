//! One request to the real API, so its owner can confirm by hand what every other test only checks against a
//! script: that the API accepts the request this module builds (the version header, the tool search tool, a
//! deferred tool, `cache_control`) and answers in the stream shape it parses.
//!
//! It is `#[ignore]`d, so nothing runs it but `--ignored`, and it does nothing without `ANTHROPIC_API_KEY`
//! in the environment. It costs a few cents. The key is read from the environment and used for the request;
//! it is never printed, logged or put in an assertion message.
//!
//! ```text
//! ANTHROPIC_API_KEY=sk-ant-... RUSTUP_TOOLCHAIN=1.100.0 \
//!   cargo test -p kerf-app --no-default-features -- --ignored real_api
//! ```
//! `KERF_SMOKE_MODEL` picks another model than the default.

use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::api::{request_body, Accumulator, HttpTransport, RequestSpec, StopReason, Transport, API_VERSION, DEFAULT_MODEL};
use super::key::ApiKey;
use super::tools::{definitions, fake::spec};

#[tokio::test]
#[ignore = "sends one real request: needs ANTHROPIC_API_KEY and the network"]
async fn real_api_takes_the_request_shape_with_tool_search_a_deferred_tool_and_cache_control() {
    let Ok(raw) = std::env::var("ANTHROPIC_API_KEY") else {
        return;
    };
    let key = ApiKey::parse(&raw).expect("ANTHROPIC_API_KEY does not look like an Anthropic API key");
    let model = std::env::var("KERF_SMOKE_MODEL").unwrap_or_else(|_| DEFAULT_MODEL.to_string());

    let tools = definitions(&[spec("timeline_summary", true), spec("zoom_in", false)]);
    let system = "You are a test of the wire format. Answer in one short sentence.";
    let messages = [json!({
        "role": "user",
        "content": "Use the tool search tool to find a tool for zooming in, then call it with no arguments."
    })];
    let body = request_body(&RequestSpec {
        model: &model,
        system,
        tools: &tools,
        messages: &messages,
    });
    assert!(body["cache_control"].is_object() && body["system"][0]["cache_control"].is_object());
    assert!(
        tools.iter().any(|t| t["defer_loading"] == true),
        "the request has a deferred tool"
    );

    let mut acc = Accumulator::default();
    let mut failure = None;
    let transport = HttpTransport::new(key);
    let mut on_event = |event: Value| {
        if failure.is_none() {
            if let Err(e) = acc.push(&event) {
                failure = Some(e);
            }
        }
    };
    let result = transport.stream(&body, &mut on_event, &CancellationToken::new()).await;
    if let Err(e) = result {
        panic!(
            "the API refused the request (version {API_VERSION}, model {model}): {}",
            e.user_message()
        );
    }
    if let Some(e) = failure {
        panic!("the stream held an error event: {}", e.user_message());
    }
    let turn = acc.finish().expect("a whole answer");
    assert!(
        matches!(
            turn.stop_reason,
            StopReason::EndTurn | StopReason::ToolUse | StopReason::PauseTurn
        ),
        "the answer ended with {:?}",
        turn.stop_reason
    );
    assert!(!turn.content.is_empty(), "the answer has content");
    assert!(turn.usage.input_tokens + turn.usage.cache_creation_input_tokens + turn.usage.cache_read_input_tokens > 0);
    let searched = turn.content.iter().any(|b| b["type"] == "server_tool_use");
    let called = turn.tool_uses().iter().any(|u| u.name == "zoom_in");
    assert!(
        searched || called || !turn.text().is_empty(),
        "the model neither searched, called the tool, nor answered: {:?}",
        turn.content.iter().map(|b| b["type"].clone()).collect::<Vec<_>>()
    );
}
