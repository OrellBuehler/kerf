//! The tools the in-app agent works with: the MCP server's own, reached in-process.
//!
//! Nothing here is a second implementation. [`McpTools`] serves a [`KerfMcp`](crate::mcp) on one end of
//! an in-memory pipe and talks to it from the other with rmcp's client, so a tool call goes through the
//! same router, the same argument checks, the same `edit()` / staging / ownership path as an external
//! agent's, under a session of its own ([`AppSession`]). What is local to the agent is the shape the
//! model sees: which tools are listed up front and which are found by search, and how a tool's answer
//! (text and images) becomes a `tool_result`.

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kerf_core::Project;
use rmcp::model::{CallToolRequestParams, CallToolResult, ContentBlock, ResourceContents};
use rmcp::service::{RoleClient, RunningService, ServiceError};
use rmcp::ServiceExt;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::mcp::AppSession;
use crate::shell::Shell;

/// The tools the model sees on every request, without searching: the ones nearly every turn reaches
/// for. Everything else is deferred and found with the API's tool search, so a request carries one
/// definition for each of these and none for the other ~200.
pub(crate) const HOT: [&str; 7] = [
    "get_editing_guide",
    "timeline_summary",
    "list_assets",
    "get_timeline_state",
    "get_editor_context",
    "staged_diff",
    "job_status",
];

/// Tools the in-app agent is not given. The task queue is the external agent's way in (the chat
/// replaces it), and the tools that open, create or move the project would pull it out from under the
/// conversation (and the user) it belongs to.
pub(crate) const DENIED: [&str; 10] = [
    "list_tasks",
    "add_task",
    "claim_next_task",
    "complete_task",
    "fail_task",
    "resolve_task",
    "remove_task",
    "open_project",
    "new_project",
    "save_project_as",
];

const SEARCH_TOOL: &str = "tool_search_tool_regex";
const SEARCH_TOOL_TYPE: &str = "tool_search_tool_regex_20251119";

/// A tool call that runs longer than this is given up on (a render takes `background: true` and a job).
const TOOL_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const LIST_TIMEOUT: Duration = Duration::from_secs(30);
/// What one tool answer may put in the conversation as text, the rest cut with a note.
const MAX_RESULT_CHARS: usize = 120_000;
/// Anthropic takes images up to 10 MB of base64; stay under it.
const MAX_IMAGE_BASE64: usize = 8 * 1024 * 1024;
const IMAGE_TYPES: [&str; 4] = ["image/jpeg", "image/png", "image/gif", "image/webp"];
const PIPE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ToolSpec {
    pub name: String,
    pub title: Option<String>,
    pub description: String,
    pub input_schema: Value,
    /// The tool's `readOnlyHint`: it changes nothing, so it may run beside others.
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Part {
    Text(String),
    Image { media_type: String, data: String },
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ToolOutput {
    pub parts: Vec<Part>,
    pub is_error: bool,
}

impl ToolOutput {
    #[cfg(test)]
    pub(crate) fn text(text: impl Into<String>) -> Self {
        Self {
            parts: vec![Part::Text(text.into())],
            is_error: false,
        }
    }

    pub(crate) fn error(text: impl Into<String>) -> Self {
        Self {
            parts: vec![Part::Text(text.into())],
            is_error: true,
        }
    }

    pub(crate) fn plain(&self) -> String {
        self.parts
            .iter()
            .filter_map(|part| match part {
                Part::Text(text) => Some(text.as_str()),
                Part::Image { .. } => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub(crate) fn images(&self) -> usize {
        self.parts.iter().filter(|p| matches!(p, Part::Image { .. })).count()
    }
}

/// Where the loop gets its tools: listed once, called by name.
pub(crate) trait ToolHost: Send + Sync {
    fn specs(&self) -> &[ToolSpec];

    /// Run the tool `name` with `input`. A failure of any kind is an output with `is_error`, which is what
    /// the model reads and reacts to; `cancel` abandons the call (and, in-process, the work behind it).
    fn call(&self, name: &str, input: Value, cancel: &CancellationToken) -> impl Future<Output = ToolOutput> + Send;
}

// ---- what the model is told ------------------------------------------------

fn fine_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// The tools the model may use, in a fixed order (the cache is keyed on the exact bytes of the request).
pub(crate) fn offered(specs: &[ToolSpec]) -> Vec<&ToolSpec> {
    let mut list: Vec<&ToolSpec> = specs
        .iter()
        .filter(|spec| fine_name(&spec.name) && !DENIED.contains(&spec.name.as_str()) && spec.name != SEARCH_TOOL)
        .collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

/// The `tools` of a request: the search tool, the [`HOT`] tools in full, then every other tool deferred
/// (`defer_loading`: its definition is sent, the model sees it only once a search finds it). A deferred
/// tool carries no `cache_control` (the API refuses one); the system prompt's breakpoint covers the rest.
pub(crate) fn definitions(specs: &[ToolSpec]) -> Vec<Value> {
    let list = offered(specs);
    let define = |spec: &ToolSpec, deferred: bool| {
        let description = if spec.description.trim().is_empty() {
            spec.title.clone().unwrap_or_else(|| spec.name.clone())
        } else {
            spec.description.clone()
        };
        let mut tool = json!({ "name": spec.name, "description": description, "input_schema": spec.input_schema });
        if deferred {
            tool["defer_loading"] = Value::Bool(true);
        }
        tool
    };
    let mut tools = vec![json!({ "type": SEARCH_TOOL_TYPE, "name": SEARCH_TOOL })];
    tools.extend(
        HOT.iter()
            .filter_map(|hot| list.iter().find(|s| s.name == *hot))
            .map(|s| define(s, false)),
    );
    tools.extend(
        list.iter()
            .filter(|s| !HOT.contains(&s.name.as_str()))
            .map(|s| define(s, true)),
    );
    tools
}

/// `output` as a `tool_result` block for the call `id`: text and images as the API takes them, text
/// cut at [`MAX_RESULT_CHARS`], and never an empty `content`.
pub(crate) fn result_block(id: &str, output: &ToolOutput) -> Value {
    let mut content = Vec::new();
    let mut room = MAX_RESULT_CHARS;
    for part in &output.parts {
        match part {
            Part::Text(text) if text.is_empty() => {}
            Part::Text(text) => {
                let chars = text.chars().count();
                if chars <= room {
                    content.push(json!({ "type": "text", "text": text }));
                    room -= chars;
                } else {
                    let kept: String = text.chars().take(room).collect();
                    content.push(json!({
                        "type": "text",
                        "text": format!("{kept}\n[cut: {} more characters]", chars - room),
                    }));
                    room = 0;
                }
            }
            Part::Image { media_type, data } => {
                if !IMAGE_TYPES.contains(&media_type.as_str()) {
                    content.push(json!({ "type": "text", "text": format!("[an image of type {media_type} was left out]") }));
                } else if data.len() > MAX_IMAGE_BASE64 {
                    content.push(json!({ "type": "text", "text": "[an image was left out: it is too large to send]" }));
                } else {
                    content.push(json!({
                        "type": "image",
                        "source": { "type": "base64", "media_type": media_type, "data": data },
                    }));
                }
            }
        }
    }
    if content.is_empty() {
        content.push(json!({ "type": "text", "text": "(no output)" }));
    }
    let mut block = json!({ "type": "tool_result", "tool_use_id": id, "content": content });
    if output.is_error {
        block["is_error"] = Value::Bool(true);
    }
    block
}

// ---- the in-process MCP client -------------------------------------------------

fn text_of_resource(resource: &ResourceContents) -> String {
    match resource {
        ResourceContents::TextResourceContents { text, .. } => text.clone(),
        ResourceContents::BlobResourceContents { uri, .. } => format!("[a binary resource, {uri}, was left out]"),
        _ => "[a resource was left out]".to_string(),
    }
}

/// An MCP tool answer as the loop reads it.
pub(crate) fn output_of(result: CallToolResult) -> ToolOutput {
    let mut parts: Vec<Part> = result
        .content
        .iter()
        .map(|block| match block {
            ContentBlock::Text(text) => Part::Text(text.text.clone()),
            ContentBlock::Image(image) => Part::Image {
                media_type: image.mime_type.clone(),
                data: image.data.clone(),
            },
            ContentBlock::Audio(_) => Part::Text("[audio was left out]".to_string()),
            ContentBlock::Resource(resource) => Part::Text(text_of_resource(&resource.resource)),
            ContentBlock::ResourceLink(link) => Part::Text(format!("[a link to {}]", link.uri)),
            _ => Part::Text("[content of an unknown kind was left out]".to_string()),
        })
        .collect();
    if parts.is_empty() {
        if let Some(structured) = &result.structured_content {
            parts.push(Part::Text(structured.to_string()));
        }
    }
    ToolOutput {
        parts,
        is_error: result.is_error == Some(true),
    }
}

fn spec_of(tool: &rmcp::model::Tool) -> ToolSpec {
    ToolSpec {
        name: tool.name.to_string(),
        title: tool
            .title
            .clone()
            .or_else(|| tool.annotations.as_ref().and_then(|a| a.title.clone())),
        description: tool.description.as_deref().unwrap_or("").to_string(),
        input_schema: Value::Object((*tool.input_schema).clone()),
        read_only: tool.annotations.as_ref().and_then(|a| a.read_only_hint) == Some(true),
    }
}

fn error_text(error: &ServiceError) -> String {
    match error {
        ServiceError::McpError(e) => e.message.to_string(),
        other => other.to_string(),
    }
}

/// The MCP server of one conversation and the client that calls it.
pub(crate) struct McpTools {
    client: RunningService<RoleClient, ()>,
    specs: Vec<ToolSpec>,
    instructions: String,
    stop: CancellationToken,
}

impl McpTools {
    /// Start the session's server on an in-memory pipe and connect to it: the handshake, then the list of
    /// every tool it has.
    pub(crate) async fn connect(app: Shell, project: Arc<Mutex<Project>>, session: &AppSession) -> Result<Self, String> {
        let (client_io, server_io) = tokio::io::duplex(PIPE_BYTES);
        let stop = CancellationToken::new();
        let serving = session.serve(app, project, server_io, stop.clone());
        tokio::spawn(async move {
            if let Err(e) = serving.await {
                tracing::warn!("{e}");
            }
        });
        let connected = async {
            let client = ().serve(client_io).await.map_err(|e| format!("the in-app agent could not reach its tools: {e}"))?;
            let tools = tokio::time::timeout(LIST_TIMEOUT, client.peer().list_all_tools())
                .await
                .map_err(|_| "listing the tools took too long".to_string())?
                .map_err(|e| format!("could not list the tools: {}", error_text(&e)))?;
            Ok::<_, String>((client, tools))
        };
        let (client, tools) = match connected.await {
            Ok(connected) => connected,
            Err(e) => {
                stop.cancel();
                return Err(e);
            }
        };
        let instructions = client
            .peer_info()
            .and_then(|info| info.instructions.clone())
            .unwrap_or_default();
        Ok(Self {
            client,
            specs: tools.iter().map(spec_of).collect(),
            instructions,
            stop,
        })
    }

    /// What the server tells a client about how to work (the MCP `instructions`).
    pub(crate) fn instructions(&self) -> &str {
        &self.instructions
    }
}

impl Drop for McpTools {
    fn drop(&mut self) {
        self.client.cancellation_token().cancel();
        self.stop.cancel();
    }
}

impl ToolHost for McpTools {
    fn specs(&self) -> &[ToolSpec] {
        &self.specs
    }

    async fn call(&self, name: &str, input: Value, cancel: &CancellationToken) -> ToolOutput {
        let arguments = match input {
            Value::Object(map) => Some(map),
            Value::Null => None,
            _ => return ToolOutput::error("the tool's arguments must be a JSON object"),
        };
        let mut params = CallToolRequestParams::new(name.to_string());
        if let Some(arguments) = arguments {
            params = params.with_arguments(arguments);
        }
        let call = self.client.peer().call_tool(params);
        tokio::select! {
            _ = cancel.cancelled() => ToolOutput::error("cancelled before the tool finished"),
            done = tokio::time::timeout(TOOL_TIMEOUT, call) => match done {
                Err(_) => ToolOutput::error(format!(
                    "{name} did not finish in {} minutes and was given up on; a long tool takes `background: true` and answers a job_id",
                    TOOL_TIMEOUT.as_secs() / 60
                )),
                Ok(Ok(result)) => output_of(result),
                Ok(Err(e)) => ToolOutput::error(error_text(&e)),
            },
        }
    }
}

#[cfg(test)]
pub(crate) mod fake {
    //! A tool host that answers from a table, for the loop's tests.

    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    type Handler = Box<dyn Fn(&Value) -> ToolOutput + Send + Sync>;

    pub(crate) struct FakeTools {
        specs: Vec<ToolSpec>,
        handlers: HashMap<String, Handler>,
        /// `(name, input)` of every call, in the order they began.
        pub(crate) calls: Mutex<Vec<(String, Value)>>,
        pub(crate) running: AtomicUsize,
        pub(crate) most_at_once: AtomicUsize,
        /// How long every call takes (a real tool takes time; the overlap tests need it).
        pub(crate) delay: Duration,
    }

    pub(crate) fn spec(name: &str, read_only: bool) -> ToolSpec {
        ToolSpec {
            name: name.to_string(),
            title: None,
            description: format!("the {name} tool"),
            input_schema: json!({ "type": "object", "properties": {} }),
            read_only,
        }
    }

    impl FakeTools {
        pub(crate) fn new() -> Self {
            Self {
                specs: Vec::new(),
                handlers: HashMap::new(),
                calls: Mutex::new(Vec::new()),
                running: AtomicUsize::new(0),
                most_at_once: AtomicUsize::new(0),
                delay: Duration::ZERO,
            }
        }

        pub(crate) fn with(mut self, spec: ToolSpec, handler: impl Fn(&Value) -> ToolOutput + Send + Sync + 'static) -> Self {
            self.handlers.insert(spec.name.clone(), Box::new(handler));
            self.specs.push(spec);
            self
        }

        pub(crate) fn slow(mut self, delay: Duration) -> Self {
            self.delay = delay;
            self
        }

        pub(crate) fn names_called(&self) -> Vec<String> {
            self.calls.lock().unwrap().iter().map(|(n, _)| n.clone()).collect()
        }
    }

    impl ToolHost for FakeTools {
        fn specs(&self) -> &[ToolSpec] {
            &self.specs
        }

        async fn call(&self, name: &str, input: Value, cancel: &CancellationToken) -> ToolOutput {
            self.calls.lock().unwrap().push((name.to_string(), input.clone()));
            let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
            self.most_at_once.fetch_max(now, Ordering::SeqCst);
            let out = tokio::select! {
                _ = cancel.cancelled() => ToolOutput::error("cancelled before the tool finished"),
                _ = tokio::time::sleep(self.delay) => match self.handlers.get(name) {
                    Some(handler) => handler(&input),
                    None => ToolOutput::error(format!("tool not found: {name}")),
                },
            };
            self.running.fetch_sub(1, Ordering::SeqCst);
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::{Headless, Shell};

    fn spec(name: &str) -> ToolSpec {
        fake::spec(name, false)
    }

    #[test]
    fn the_list_leads_with_the_search_tool_then_the_hot_tools_and_defers_the_rest() {
        let mut specs: Vec<ToolSpec> = [
            "zoom",
            "job_status",
            "split",
            "claim_next_task",
            "timeline_summary",
            "open_project",
            "add_overlay",
        ]
        .iter()
        .map(|n| spec(n))
        .collect();
        specs.push(spec("tool_search_tool_regex"));
        specs.push(spec("not a name!"));
        let tools = definitions(&specs);
        let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            [
                "tool_search_tool_regex",
                "timeline_summary",
                "job_status",
                "add_overlay",
                "split",
                "zoom"
            ],
            "search tool, hot tools in their order, the rest by name; the denied and the unnamable are gone"
        );
        assert_eq!(tools[0]["type"], "tool_search_tool_regex_20251119");
        assert!(tools[0].get("defer_loading").is_none(), "the search tool is never deferred");
        for hot in &tools[1..3] {
            assert!(hot.get("defer_loading").is_none(), "{hot}");
        }
        for deferred in &tools[3..] {
            assert_eq!(deferred["defer_loading"], true, "{deferred}");
            assert!(deferred.get("cache_control").is_none(), "a deferred tool takes no breakpoint");
        }
        assert_eq!(tools[1]["input_schema"], json!({ "type": "object", "properties": {} }));
    }

    #[test]
    fn the_list_is_the_same_bytes_whatever_order_the_server_lists_in() {
        let forward: Vec<ToolSpec> = ["a", "b", "c", "timeline_summary"].iter().map(|n| spec(n)).collect();
        let mut backward = forward.clone();
        backward.reverse();
        assert_eq!(
            serde_json::to_string(&definitions(&forward)).unwrap(),
            serde_json::to_string(&definitions(&backward)).unwrap(),
            "the cache is keyed on the request's bytes"
        );
    }

    #[test]
    fn a_tool_without_a_description_is_still_defined() {
        let mut bare = spec("split");
        bare.description = String::new();
        bare.title = Some("Split a clip".into());
        assert_eq!(definitions(&[bare])[1]["description"], "Split a clip");
    }

    #[test]
    fn a_text_answer_is_a_tool_result_and_a_failure_says_so() {
        let ok = result_block("toolu_1", &ToolOutput::text("{\"clips\":2}"));
        assert_eq!(ok["type"], "tool_result");
        assert_eq!(ok["tool_use_id"], "toolu_1");
        assert_eq!(ok["content"], json!([{ "type": "text", "text": "{\"clips\":2}" }]));
        assert!(ok.get("is_error").is_none());
        let failed = result_block("toolu_2", &ToolOutput::error("track V1 is locked"));
        assert_eq!(failed["is_error"], true);
        assert_eq!(
            result_block("toolu_3", &ToolOutput::text(""))["content"][0]["text"],
            "(no output)"
        );
    }

    #[test]
    fn an_image_answer_reaches_the_model_as_image_content_after_its_text() {
        let output = ToolOutput {
            parts: vec![
                Part::Text("frame at 3.0 s".into()),
                Part::Image {
                    media_type: "image/jpeg".into(),
                    data: "QUJD".into(),
                },
            ],
            is_error: false,
        };
        let block = result_block("toolu_1", &output);
        assert_eq!(block["content"][0], json!({ "type": "text", "text": "frame at 3.0 s" }));
        assert_eq!(
            block["content"][1],
            json!({ "type": "image", "source": { "type": "base64", "media_type": "image/jpeg", "data": "QUJD" } })
        );
        assert_eq!(output.images(), 1);
        assert_eq!(output.plain(), "frame at 3.0 s");
    }

    #[test]
    fn an_image_the_api_would_refuse_is_replaced_by_a_note() {
        let odd = ToolOutput {
            parts: vec![Part::Image {
                media_type: "image/tiff".into(),
                data: "QUJD".into(),
            }],
            is_error: false,
        };
        assert!(result_block("t", &odd)["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("image/tiff"));
        let huge = ToolOutput {
            parts: vec![Part::Image {
                media_type: "image/png".into(),
                data: "A".repeat(MAX_IMAGE_BASE64 + 1),
            }],
            is_error: false,
        };
        assert!(result_block("t", &huge)["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("too large"));
    }

    #[test]
    fn a_huge_text_answer_is_cut_with_a_note_not_sent_whole() {
        let big = "é".repeat(MAX_RESULT_CHARS + 500);
        let block = result_block("t", &ToolOutput::text(big));
        let text = block["content"][0]["text"].as_str().unwrap();
        assert!(text.chars().count() < MAX_RESULT_CHARS + 60);
        assert!(text.ends_with("[cut: 500 more characters]"), "{}", &text[text.len() - 40..]);
    }

    #[test]
    fn an_mcp_answer_keeps_its_text_images_and_error_flag() {
        let mut result = CallToolResult::success(vec![
            ContentBlock::text("a contact sheet"),
            ContentBlock::image("QUJD", "image/jpeg"),
        ]);
        let out = output_of(result.clone());
        assert_eq!(
            out.parts,
            vec![
                Part::Text("a contact sheet".into()),
                Part::Image {
                    media_type: "image/jpeg".into(),
                    data: "QUJD".into()
                }
            ]
        );
        assert!(!out.is_error);
        result.is_error = Some(true);
        assert!(output_of(result).is_error);
        let mut structured = CallToolResult::success(vec![]);
        structured.structured_content = Some(json!({ "a": 1 }));
        assert_eq!(output_of(structured).plain(), "{\"a\":1}");
    }

    // ---- against the real server ----------------------------------------------

    fn headless() -> (Shell, Arc<Mutex<Project>>) {
        let shared = Arc::new(Mutex::new(Project::open_in_memory().unwrap()));
        let state = crate::AppState::new(
            shared.clone(),
            Arc::new(std::sync::atomic::AtomicBool::new(true)),
            crate::LaunchSlot::default(),
            Arc::new(kerf_core::ScrubFrames::new(kerf_core::ScrubConfig::default())),
        );
        (Shell::Headless(Arc::new(Headless::new(state, None, None))), shared)
    }

    #[tokio::test]
    async fn the_hot_and_denied_names_are_tools_the_server_really_has() {
        let (app, project) = headless();
        let session = AppSession::open();
        let tools = McpTools::connect(app, project, &session).await.unwrap();
        let names: Vec<&str> = tools.specs().iter().map(|s| s.name.as_str()).collect();
        for name in HOT.iter().chain(DENIED.iter()) {
            assert!(names.contains(name), "{name} is not a tool of the server any more");
        }
        assert!(
            names.len() > 150,
            "the whole router is listed, not a tool set: {}",
            names.len()
        );
        let defs = definitions(tools.specs());
        let hot: Vec<&Value> = defs.iter().filter(|d| d.get("defer_loading").is_none()).collect();
        assert_eq!(hot.len(), HOT.len() + 1);
        assert!(defs.iter().all(|d| d["name"] != "claim_next_task"));
        assert!(
            tools.specs().iter().any(|s| s.name == "timeline_summary" && s.read_only),
            "annotations come through"
        );
        assert!(tools.specs().iter().any(|s| s.name == "split_at" && !s.read_only));
        assert!(
            tools.instructions().contains("Kerf"),
            "the server's own instructions come through"
        );
    }

    #[tokio::test]
    async fn a_call_runs_the_real_tool_and_a_bad_call_answers_an_error_not_a_crash() {
        let (app, project) = headless();
        let session = AppSession::open();
        let tools = McpTools::connect(app, project, &session).await.unwrap();
        let cancel = CancellationToken::new();
        let ok = tools.call("timeline_summary", json!({}), &cancel).await;
        assert!(!ok.is_error, "{}", ok.plain());
        assert!(serde_json::from_str::<Value>(&ok.plain()).is_ok(), "{}", ok.plain());
        let unknown = tools.call("no_such_tool", json!({}), &cancel).await;
        assert!(unknown.is_error, "{}", unknown.plain());
        let wrong = tools
            .call("split_at", json!({ "clip_id": "x", "at": 1.0, "bogus": true }), &cancel)
            .await;
        assert!(wrong.is_error && wrong.plain().contains("bogus"), "{}", wrong.plain());
        let not_object = tools.call("timeline_summary", json!([1]), &cancel).await;
        assert!(not_object.is_error);
        let stopped = CancellationToken::new();
        stopped.cancel();
        assert!(tools.call("timeline_summary", json!({}), &stopped).await.is_error);
    }
}
