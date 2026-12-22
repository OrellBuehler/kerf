//! A run against a real server, so its owner can confirm by hand what every other test only checks against a
//! script: that it accepts the request this module builds and answers in the stream shape it parses.
//!
//! It is `#[ignore]`d, so nothing runs it but `--ignored`, and it does nothing without a server named in the
//! environment. A key is read from the environment and used for the request; it is never printed, logged or put
//! in an assertion message.
//!
//! Anthropic (one request: the version header, the tool search tool, a deferred tool, `cache_control`; it costs a
//! few cents). `KERF_SMOKE_MODEL` picks another model than the default:
//!
//! ```text
//! ANTHROPIC_API_KEY=sk-ant-... RUSTUP_TOOLCHAIN=1.100.0 \
//!   cargo test -p kerf-app --no-default-features -- --ignored real_api
//! ```
//!
//! Another server, with `KERF_SMOKE_URL` set (the rules of the custom provider's address apply): a whole run of
//! the loop with two stand-in tools, one found with `find_tools` and answering a picture. `KERF_SMOKE_FORMAT` is
//! `chat_completions` (the default), `responses` or `messages`; `KERF_SMOKE_MODEL` is required;
//! `KERF_SMOKE_KEY` only where the server takes one. It prints the rows of the conversation:
//!
//! ```text
//! KERF_SMOKE_URL=http://localhost:11434/v1 KERF_SMOKE_MODEL=qwen3:4b RUSTUP_TOOLCHAIN=1.100.0 \
//!   cargo test -p kerf-app --no-default-features -- --ignored real_api --nocapture
//! ```

use std::sync::Mutex;

use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::api::{request_body, Accumulator, HttpTransport, RequestSpec, StopReason, Transport, API_VERSION, DEFAULT_MODEL};
use super::chat::{system_prompt, ChatEvent, ChatItem, ChatLevel, Conversation, Outcome, Run, RunConfig};
use super::key::ApiKey;
use super::provider::{self, AgentFormat, AgentProvider, Place};
use super::tools::{definitions, fake::spec, fake::FakeTools, Part, ToolOutput};

/// A 64x64 red square.
const PICTURE: &str = "iVBORw0KGgoAAAANSUhEUgAAAEAAAABACAIAAAAlC+aJAAAAT0lEQVR42u3PQQkAAAgEsItz/VMYywi+hcEKLNO+FgEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQGBywLvDoEAVSaz4wAAAABJRU5ErkJggg==";

#[tokio::test]
#[ignore = "sends real requests: needs a server named in the environment (see the module docs)"]
async fn real_api_takes_the_request_shape_the_loop_sends() {
    match std::env::var("KERF_SMOKE_URL") {
        Ok(url) => own_server(url).await,
        Err(_) => anthropic().await,
    }
}

#[allow(clippy::print_stderr)]
async fn own_server(url: String) {
    let format = std::env::var("KERF_SMOKE_FORMAT").map_or_else(
        |_| AgentFormat::default(),
        |raw| serde_json::from_value(json!(raw)).expect("KERF_SMOKE_FORMAT is chat_completions, responses or messages"),
    );
    let model = std::env::var("KERF_SMOKE_MODEL").expect("set KERF_SMOKE_MODEL to a model the server has");
    let key = std::env::var("KERF_SMOKE_KEY")
        .ok()
        .map(|raw| ApiKey::parse(AgentProvider::Custom, &raw).expect("KERF_SMOKE_KEY is not a usable key"));
    let settings = crate::settings::Settings {
        agent_provider: AgentProvider::Custom,
        agent_custom_url: url,
        agent_custom_format: format,
        ..crate::settings::Settings::default()
    };
    let place = provider::place(&settings).expect("KERF_SMOKE_URL is not an address the assistant sends to");

    let tools = FakeTools::new()
        .with(spec("timeline_summary", true), |_| {
            ToolOutput::text("{\"total_duration_secs\":24.0,\"total_clip_count\":3}")
        })
        .with(spec("get_frame", true), |_| ToolOutput {
            parts: vec![
                Part::Text("the frame at 2.0 s".into()),
                Part::Image {
                    media_type: "image/png".into(),
                    data: PICTURE.into(),
                },
            ],
            is_error: false,
        });
    let convo = Mutex::new(Conversation::default());
    let sink: Mutex<Vec<ChatEvent>> = Mutex::new(Vec::new());
    let cancel = CancellationToken::new();
    let system = system_prompt("This is a test of the connection: the tools are stand-ins.", false);
    let transport = HttpTransport::to(&place, key);
    let mut cfg = RunConfig::new(model);
    cfg.place = place;
    cfg.max_requests = 8;
    let outcome = Run {
        cfg: &cfg,
        transport: &transport,
        tools: &tools,
        definitions: &[],
        system: &system,
        convo: &convo,
        sink: &sink,
        cancel: &cancel,
        moved: &|| false,
    }
    .send("Call timeline_summary. Then find the tool that shows a frame, call it, and say in one sentence what you got.")
    .await;

    let items = convo.into_inner().unwrap().items;
    for item in &items {
        eprintln!("{item:?}");
    }
    assert_eq!(outcome, Outcome::Done, "see the rows above");
    assert!(
        !items.iter().any(|i| matches!(
            i,
            ChatItem::Notice {
                level: ChatLevel::Error,
                ..
            }
        )),
        "see the rows above"
    );
    assert!(
        items.iter().any(|i| matches!(i, ChatItem::Assistant { .. })),
        "the model did not say anything"
    );
}

async fn anthropic() {
    let Ok(raw) = std::env::var("ANTHROPIC_API_KEY") else {
        return;
    };
    let key = ApiKey::parse(AgentProvider::Anthropic, &raw).expect("ANTHROPIC_API_KEY does not look like an Anthropic API key");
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
    let place = Place::anthropic();
    let result = transport.stream(&body, &mut on_event, &CancellationToken::new()).await;
    if let Err(e) = result {
        panic!(
            "the API refused the request (version {API_VERSION}, model {model}): {}",
            e.user_message(&place)
        );
    }
    if let Some(e) = failure {
        panic!("the stream held an error event: {}", e.user_message(&place));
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
