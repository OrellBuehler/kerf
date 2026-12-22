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

/// Put before the editing guide's text: the guide is written for an external agent and names tools this
/// assistant does not have.
const GUIDE_NOTE: &str = "[Written for external agents. In this chat the task queue (list_tasks, add_task, claim_next_task, complete_task, fail_task, resolve_task, remove_task) and open_project, new_project and save_project_as are not available: the user's messages are your tasks, you finish one by replying, and the project that is open stays open.]";

const SEARCH_TOOL: &str = "tool_search_tool_regex";
const SEARCH_TOOL_TYPE: &str = "tool_search_tool_regex_20251119";
/// Kerf's own tool search, for a provider without one: a tool the loop answers itself.
pub(crate) const FIND: &str = "find_tools";
/// The most tools one search names.
const FOUND_AT_MOST: usize = 10;
/// The most tools one request carries where the search is Kerf's (servers refuse more; OpenAI takes 128).
const MOST_TOOLS: usize = 100;
const ONE_LINE_CHARS: usize = 160;

/// A tool call that runs longer than this is given up on (a render takes `background: true` and a job).
const TOOL_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const LIST_TIMEOUT: Duration = Duration::from_secs(30);
/// What one tool answer may put in the conversation as text, the rest cut with a note.
const MAX_RESULT_CHARS: usize = 120_000;
/// What one turn's tool answers may put in the conversation as text between them, shared out evenly
/// (four parallel reads of 120,000 characters each would be a quarter of a million in one message).
const MAX_TURN_CHARS: usize = 240_000;
/// A turn with many calls still gives each answer this much.
const MIN_RESULT_CHARS: usize = 4_000;
/// The API takes an image up to 10 MB of base64 (a Bedrock or Vertex endpoint 5 MB, which this app does not
/// use); stay under it.
const MAX_IMAGE_BASE64: usize = 8 * 1024 * 1024;
/// The longest side of an image sent. The API takes 8,000 px, but a request with more than 20 images
/// (this conversation keeps up to 48, tool results included) applies a stricter limit to every one of them,
/// which the docs advise meeting with 3,000 px; the model downscales to under 2,600 px anyway.
const MAX_IMAGE_SIDE: u32 = 3_000;
const IMAGE_TYPES: [&str; 4] = ["image/jpeg", "image/png", "image/gif", "image/webp"];
/// How much of an image is decoded to read its size from the header.
const HEADER_BYTES: usize = 192 * 1024;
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

/// Whether the conversation is given `spec`'s tool, to be told of and to call.
fn listed(spec: &ToolSpec) -> bool {
    fine_name(&spec.name) && !DENIED.contains(&spec.name.as_str()) && spec.name != SEARCH_TOOL && spec.name != FIND
}

/// The tools the model may use, in a fixed order (the cache is keyed on the exact bytes of the request).
pub(crate) fn offered(specs: &[ToolSpec]) -> Vec<&ToolSpec> {
    let mut list: Vec<&ToolSpec> = specs.iter().filter(|spec| listed(spec)).collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

/// The answer to a call of `name` when the conversation was not offered it (a tool that is denied, that
/// the server does not have, or whose name the API would not take), or `None` when it may run. Leaving a
/// tool out of the request only keeps the model from reaching for it; this is what keeps it from calling it
/// anyway, by name, from the system prompt or the editing guide. `search` names the way to look for one.
pub(crate) fn refusal(specs: &[ToolSpec], name: &str, search: &str) -> Option<ToolOutput> {
    if specs.iter().any(|spec| spec.name == name && listed(spec)) {
        return None;
    }
    Some(ToolOutput::error(if DENIED.contains(&name) {
        format!(
            "{name} is not available in the built-in assistant, and nothing was run: the user's chat messages are your tasks and the project that is open stays open. Do not try it again; say what you need from the user instead."
        )
    } else {
        format!(
            "there is no tool named {name} for this assistant, and nothing was run. Search for the one you need with {search}."
        )
    }))
}

/// The answer to a call that Stop cut short. A read changed nothing; anything else may have gone through
/// before the answer was given up on, and saying "cancelled" would have the model redo it.
pub(crate) fn stopped_answer(read_only: bool) -> ToolOutput {
    ToolOutput::error(if read_only {
        "cancelled before the tool finished"
    } else {
        "stopped while this tool was running: it may or may not have taken effect. Check staged_diff and get_timeline_state before assuming either, and do not repeat it blindly."
    })
}

fn timed_out_answer(name: &str, read_only: bool) -> ToolOutput {
    let minutes = TOOL_TIMEOUT.as_secs() / 60;
    let unsure = if read_only {
        ""
    } else {
        " It may or may not have taken effect: check staged_diff and get_timeline_state before assuming either."
    };
    ToolOutput::error(format!(
        "{name} did not finish in {minutes} minutes and was given up on; a long tool takes `background: true` and answers a job_id.{unsure}"
    ))
}

fn define(spec: &ToolSpec) -> Value {
    let description = if spec.description.trim().is_empty() {
        spec.title.clone().unwrap_or_else(|| spec.name.clone())
    } else {
        spec.description.clone()
    };
    json!({ "name": spec.name, "description": description, "input_schema": spec.input_schema })
}

/// The `tools` of a request: the search tool, the [`HOT`] tools in full, then every other tool deferred
/// (`defer_loading`: its definition is sent, the model sees it only once a search finds it). A deferred
/// tool carries no `cache_control` (the API refuses one); the system prompt's breakpoint covers the rest.
pub(crate) fn definitions(specs: &[ToolSpec]) -> Vec<Value> {
    let list = offered(specs);
    let define = |spec: &ToolSpec, deferred: bool| {
        let mut tool = define(spec);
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

// ---- Kerf's own tool search ------------------------------------------------

/// The tools a conversation has found, in the order it loaded them: requests only ever grow at the end (a prompt
/// cache survives), until the cap, where the one unused the longest goes.
#[derive(Debug, Default, Clone)]
pub(crate) struct Loaded {
    /// Name and when it was last found or called.
    tools: Vec<(String, u64)>,
    clock: u64,
}

impl Loaded {
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.tools.iter().map(|(name, _)| name.as_str())
    }

    /// Note a use of `name`, loading it first if it is offered and not already at hand.
    pub(crate) fn load(&mut self, specs: &[ToolSpec], name: &str) {
        let list = offered(specs);
        if HOT.contains(&name) || !list.iter().any(|s| s.name == name) {
            return;
        }
        self.clock += 1;
        if let Some(found) = self.tools.iter_mut().find(|(n, _)| n == name) {
            found.1 = self.clock;
            return;
        }
        self.tools.push((name.to_string(), self.clock));
        let hot = list.iter().filter(|s| HOT.contains(&s.name.as_str())).count();
        while self.tools.len() > MOST_TOOLS - 1 - hot {
            let Some(oldest) = (0..self.tools.len()).min_by_key(|&i| self.tools[i].1) else {
                break;
            };
            self.tools.remove(oldest);
        }
    }
}

/// The `tools` of a request where the search is Kerf's: `find_tools`, the [`HOT`] tools, then those loaded.
pub(crate) fn found_definitions(specs: &[ToolSpec], loaded: &Loaded) -> Vec<Value> {
    let list = offered(specs);
    let named = |name: &str| list.iter().find(|s| s.name == name).map(|s| define(s));
    let find = json!({
        "name": FIND,
        "description": "Find editing tools and load them. Only a few tools are listed up front: give the exact name of the one you want, or words about the job, joined with | for any of them (\"split|trim\"). It answers up to 10 tools with what each does, and they can be called from your next step on.",
        "input_schema": {
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "A tool's name, or words about the job joined with |" },
                "limit": { "type": "integer", "description": "How many to answer at most (10)" }
            },
            "required": ["query"]
        }
    });
    let mut tools = vec![find];
    tools.extend(HOT.iter().filter_map(|hot| named(hot)));
    tools.extend(loaded.names().filter_map(named));
    tools
}

/// Named exactly, then the words found in the name, the title and the description.
type Score = (bool, usize, usize, usize);

/// The offered tools that match `query`, best first: the one named exactly, then by how many of its words are in
/// the name, the title and the description.
pub(crate) fn find<'a>(specs: &'a [ToolSpec], query: &str, limit: usize) -> Vec<&'a ToolSpec> {
    let query = query.to_lowercase();
    let words: Vec<&str> = query
        .split(|c: char| c == '|' || c.is_whitespace() || c == ',')
        .filter(|w| w.len() > 1)
        .collect();
    let mut found: Vec<(Score, &ToolSpec)> = offered(specs)
        .into_iter()
        .filter_map(|spec| {
            let name = spec.name.to_lowercase();
            let title = spec.title.as_deref().unwrap_or("").to_lowercase();
            let description = spec.description.to_lowercase();
            let hits = |text: &str| words.iter().filter(|w| text.contains(*w)).count();
            let exact = words.contains(&name.as_str());
            let score = (exact, hits(&name), hits(&title), hits(&description));
            (score != (false, 0, 0, 0)).then_some((score, spec))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    found
        .into_iter()
        .take(limit.clamp(1, FOUND_AT_MOST))
        .map(|(_, spec)| spec)
        .collect()
}

fn one_line(spec: &ToolSpec) -> String {
    let text = if spec.description.trim().is_empty() {
        spec.title.as_deref().unwrap_or("")
    } else {
        spec.description.trim()
    };
    let first = text.lines().next().unwrap_or("");
    let sentence = first.split_once(". ").map_or(first, |(before, _)| before);
    let mut line: String = sentence.chars().take(ONE_LINE_CHARS).collect();
    if line.len() < sentence.len() {
        line.push('…');
    }
    line
}

/// Answer a `find_tools` call and load what it names.
pub(crate) fn find_and_load(specs: &[ToolSpec], input: &Value, loaded: &mut Loaded) -> ToolOutput {
    let Some(query) = input["query"].as_str().filter(|q| !q.trim().is_empty()) else {
        return ToolOutput::error("find_tools needs a `query`: a tool's name, or words about the job joined with |");
    };
    let limit = input["limit"].as_u64().map_or(FOUND_AT_MOST, |n| n as usize);
    let found = find(specs, query, limit);
    let text = if found.is_empty() {
        format!("No tool matches {query:?}. Try other words about the job, joined with |.")
    } else {
        let mut text = String::from("Found, and yours to call from your next step on:");
        for spec in &found {
            loaded.load(specs, &spec.name);
            text.push_str(&format!("\n{}: {}", spec.name, one_line(spec)));
        }
        text
    };
    ToolOutput {
        parts: vec![Part::Text(text)],
        is_error: false,
    }
}

/// The pixel size an image's header declares, for the formats the API takes. `None` when it cannot be
/// read from the first [`HEADER_BYTES`] (the image is sent as it is, and the API has the last word).
fn image_size(media_type: &str, base64: &str) -> Option<(u32, u32)> {
    use base64::Engine as _;
    let take = (HEADER_BYTES / 3 * 4).min(base64.len());
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&base64.as_bytes()[..take - take % 4])
        .ok()?;
    let be16 = |at: usize| Some(u32::from(*bytes.get(at)?) << 8 | u32::from(*bytes.get(at + 1)?));
    let be32 = |at: usize| Some(be16(at)? << 16 | be16(at + 2)?);
    let le16 = |at: usize| Some(u32::from(*bytes.get(at)?) | u32::from(*bytes.get(at + 1)?) << 8);
    let le24 = |at: usize| Some(le16(at)? | u32::from(*bytes.get(at + 2)?) << 16);
    let le32 = |at: usize| Some(le16(at)? | le16(at + 2)? << 16);
    match media_type {
        "image/png" => {
            if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.get(12..16)? != b"IHDR" {
                return None;
            }
            Some((be32(16)?, be32(20)?))
        }
        "image/gif" => {
            if !bytes.starts_with(b"GIF8") {
                return None;
            }
            Some((le16(6)?, le16(8)?))
        }
        "image/webp" => {
            if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"WEBP" {
                return None;
            }
            match bytes.get(12..16)? {
                b"VP8 " => Some((le16(26)? & 0x3fff, le16(28)? & 0x3fff)),
                b"VP8L" => {
                    let bits = le32(21)?;
                    Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
                }
                b"VP8X" => Some((le24(24)? + 1, le24(27)? + 1)),
                _ => None,
            }
        }
        "image/jpeg" => {
            if !bytes.starts_with(&[0xff, 0xd8]) {
                return None;
            }
            let mut at = 2;
            loop {
                while *bytes.get(at)? != 0xff {
                    at += 1;
                }
                while *bytes.get(at)? == 0xff {
                    at += 1;
                }
                let marker = *bytes.get(at)?;
                at += 1;
                match marker {
                    0x01 | 0xd0..=0xd8 => {}
                    0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => return Some((be16(at + 5)?, be16(at + 3)?)),
                    0xd9 | 0xda => return None,
                    _ => at += be16(at)? as usize,
                }
            }
        }
        _ => None,
    }
}

/// Why `image` cannot be sent, as the note that stands in its place, or `None` when it can.
fn image_problem(media_type: &str, data: &str) -> Option<String> {
    if !IMAGE_TYPES.contains(&media_type) {
        return Some(format!("[an image of type {media_type} was left out]"));
    }
    if data.len() > MAX_IMAGE_BASE64 {
        return Some(format!(
            "[an image was left out: it is too large to send ({} MB; the limit is {} MB). Ask again for a smaller one, with a smaller max_width.]",
            data.len() / (1024 * 1024),
            MAX_IMAGE_BASE64 / (1024 * 1024)
        ));
    }
    match image_size(media_type, data) {
        Some((width, height)) if width > MAX_IMAGE_SIDE || height > MAX_IMAGE_SIDE => Some(format!(
            "[an image was left out: it is too large to send ({width}x{height} px; the longest side may be {MAX_IMAGE_SIDE} px). Ask again for a smaller one, with a smaller max_width.]"
        )),
        _ => None,
    }
}

/// `output` as a `tool_result` block for the call `id`: text and images as the API takes them, text
/// cut at [`MAX_RESULT_CHARS`], and never an empty `content`.
pub(crate) fn result_block(id: &str, output: &ToolOutput) -> Value {
    result_block_within(id, output, MAX_RESULT_CHARS)
}

/// How much text each of `calls` answers of one turn may put in the conversation.
pub(crate) fn text_share(calls: usize) -> usize {
    (MAX_TURN_CHARS / calls.max(1)).clamp(MIN_RESULT_CHARS, MAX_RESULT_CHARS)
}

/// [`result_block`] with room for `limit` characters of text.
pub(crate) fn result_block_within(id: &str, output: &ToolOutput, limit: usize) -> Value {
    let mut content = Vec::new();
    let mut room = limit;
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
            Part::Image { media_type, data } => match image_problem(media_type, data) {
                Some(note) => content.push(json!({ "type": "text", "text": note })),
                None => content.push(json!({
                    "type": "image",
                    "source": { "type": "base64", "media_type": media_type, "data": data },
                })),
            },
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
        if let Some(refused) = refusal(&self.specs, name, "the tool search") {
            return refused;
        }
        let arguments = match input {
            Value::Object(map) => Some(map),
            Value::Null => None,
            _ => return ToolOutput::error("the tool's arguments must be a JSON object"),
        };
        let read_only = self.specs.iter().any(|s| s.name == name && s.read_only);
        let mut params = CallToolRequestParams::new(name.to_string());
        if let Some(arguments) = arguments {
            params = params.with_arguments(arguments);
        }
        let call = self.client.peer().call_tool(params);
        tokio::select! {
            _ = cancel.cancelled() => stopped_answer(read_only),
            done = tokio::time::timeout(TOOL_TIMEOUT, call) => match done {
                Err(_) => timed_out_answer(name, read_only),
                Ok(Ok(result)) => {
                    let mut output = output_of(result);
                    if name == "get_editing_guide" && !output.is_error {
                        output.parts.insert(0, Part::Text(GUIDE_NOTE.to_string()));
                    }
                    output
                }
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
            let read_only = self.specs.iter().any(|s| s.name == name && s.read_only);
            let out = tokio::select! {
                _ = cancel.cancelled() => stopped_answer(read_only),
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

    fn b64(bytes: &[u8]) -> String {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    fn png(width: u32, height: u32) -> String {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        bytes.extend(width.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes.extend([8, 2, 0, 0, 0]);
        b64(&bytes)
    }

    fn gif(width: u16, height: u16) -> String {
        let mut bytes = b"GIF89a".to_vec();
        bytes.extend(width.to_le_bytes());
        bytes.extend(height.to_le_bytes());
        b64(&bytes)
    }

    /// A JPEG's start: JFIF and an EXIF block a header scan has to step over, then the frame header.
    fn jpeg(width: u16, height: u16) -> String {
        let mut bytes = vec![0xff, 0xd8, 0xff, 0xe0, 0, 16];
        bytes.extend(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
        bytes.extend([0xff, 0xe1, 0x01, 0x00]);
        bytes.extend(vec![0x41; 0x100 - 2]);
        bytes.extend([0xff, 0xdb, 0, 3, 0]);
        bytes.extend([0xff, 0xc0, 0, 17, 8]);
        bytes.extend(height.to_be_bytes());
        bytes.extend(width.to_be_bytes());
        bytes.extend([3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
        b64(&bytes)
    }

    fn riff(chunk: &[u8]) -> Vec<u8> {
        let mut bytes = b"RIFF\0\0\0\0WEBP".to_vec();
        bytes.extend(chunk);
        bytes
    }

    fn webp_lossy(width: u16, height: u16) -> String {
        let mut chunk = b"VP8 \0\0\0\0\0\0\0\x9d\x01\x2a".to_vec();
        chunk.extend(width.to_le_bytes());
        chunk.extend(height.to_le_bytes());
        b64(&riff(&chunk))
    }

    fn webp_lossless(width: u32, height: u32) -> String {
        let bits = (width - 1) | ((height - 1) << 14);
        let mut chunk = b"VP8L\0\0\0\0\x2f".to_vec();
        chunk.extend(bits.to_le_bytes());
        b64(&riff(&chunk))
    }

    fn webp_extended(width: u32, height: u32) -> String {
        let mut chunk = b"VP8X\x0a\0\0\0\0\0\0\0".to_vec();
        chunk.extend(&(width - 1).to_le_bytes()[..3]);
        chunk.extend(&(height - 1).to_le_bytes()[..3]);
        b64(&riff(&chunk))
    }

    #[test]
    fn an_images_size_is_read_from_its_header_in_every_format_the_api_takes() {
        assert_eq!(image_size("image/png", &png(1920, 1080)), Some((1920, 1080)));
        assert_eq!(
            image_size("image/png", &png(70_000, 5)),
            Some((70_000, 5)),
            "a width over 16 bits"
        );
        let one_pixel = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
        assert_eq!(image_size("image/png", one_pixel), Some((1, 1)), "a real file");
        assert_eq!(image_size("image/gif", &gif(640, 480)), Some((640, 480)));
        assert_eq!(image_size("image/jpeg", &jpeg(4000, 3000)), Some((4000, 3000)));
        assert_eq!(image_size("image/webp", &webp_lossy(800, 600)), Some((800, 600)));
        assert_eq!(image_size("image/webp", &webp_lossless(4096, 17)), Some((4096, 17)));
        assert_eq!(image_size("image/webp", &webp_extended(5000, 2000)), Some((5000, 2000)));
        for bad in ["", "QUJD", "not base64 at all!", &png(1, 1)[..8]] {
            for kind in ["image/png", "image/gif", "image/jpeg", "image/webp"] {
                assert_eq!(image_size(kind, bad), None, "{kind} {bad:?}");
            }
        }
        assert_eq!(
            image_size("image/png", &jpeg(10, 10)),
            None,
            "the type says png and the bytes are not"
        );
    }

    #[test]
    fn an_image_over_the_longest_side_is_replaced_by_a_note_that_says_how_to_ask_again() {
        let sent = |data: String| {
            result_block(
                "t",
                &ToolOutput {
                    parts: vec![Part::Image {
                        media_type: "image/png".into(),
                        data,
                    }],
                    is_error: false,
                },
            )["content"][0]
                .clone()
        };
        assert_eq!(sent(png(3000, 1500))["type"], "image", "3000 px is allowed");
        let note = sent(png(3840, 2160));
        let said = note["text"].as_str().unwrap();
        assert!(
            said.contains("too large") && said.contains("3840x2160") && said.contains("max_width"),
            "{said}"
        );
        let tall = sent(png(100, 8001));
        assert_eq!(tall["type"], "text");
        assert_eq!(
            sent("QUJD".into())["type"],
            "image",
            "a size that cannot be read is left to the API"
        );
    }

    #[test]
    fn four_answers_of_one_turn_share_the_text_budget() {
        assert_eq!(text_share(1), MAX_RESULT_CHARS);
        assert_eq!(text_share(4), MAX_TURN_CHARS / 4);
        assert_eq!(text_share(500), MIN_RESULT_CHARS);
        assert_eq!(text_share(0), MAX_RESULT_CHARS);
        let long = ToolOutput::text("y".repeat(10_000));
        let block = result_block_within("t", &long, 1_000);
        assert!(block["content"][0]["text"]
            .as_str()
            .unwrap()
            .ends_with("[cut: 9000 more characters]"));
    }

    #[test]
    fn a_tool_the_conversation_was_not_offered_is_refused_by_name() {
        let specs: Vec<ToolSpec> = [
            "split",
            "claim_next_task",
            "new_project",
            "bad name",
            "tool_search_tool_regex",
        ]
        .iter()
        .map(|n| spec(n))
        .collect();
        assert!(refusal(&specs, "split", "x").is_none());
        for denied in DENIED {
            let said = refusal(&specs, denied, "x").expect(denied);
            assert!(said.is_error && said.plain().contains("not available") && said.plain().contains("nothing was run"));
        }
        for unknown in ["no_such_tool", "bad name", "tool_search_tool_regex", ""] {
            let said = refusal(&specs, unknown, "x").expect(unknown);
            assert!(said.is_error && said.plain().contains("no tool named"), "{}", said.plain());
        }
    }

    #[test]
    fn a_stopped_edit_is_not_reported_as_cancelled() {
        assert_eq!(stopped_answer(true).plain(), "cancelled before the tool finished");
        let edit = stopped_answer(false).plain();
        assert!(
            edit.contains("may or may not have taken effect") && edit.contains("staged_diff"),
            "{edit}"
        );
        assert!(!edit.contains("cancelled"));
        assert!(timed_out_answer("split_at", false).plain().contains("may or may not"));
        assert!(!timed_out_answer("get_frame", true).plain().contains("may or may not"));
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

    #[tokio::test]
    async fn the_real_server_never_runs_a_tool_the_conversation_was_not_offered() {
        let (app, project) = headless();
        project.lock().unwrap().add_task("trim the intro").unwrap();
        let observe = |project: &Mutex<Project>| {
            let project = project.lock().unwrap();
            (
                project.generation(),
                serde_json::to_string(&project.list_tasks().unwrap()).unwrap(),
            )
        };
        let before = observe(&project);
        let session = AppSession::open();
        let tools = McpTools::connect(app, project.clone(), &session).await.unwrap();
        let cancel = CancellationToken::new();
        for (name, input) in [
            ("claim_next_task", json!({})),
            ("list_tasks", json!({})),
            ("new_project", json!({ "discard_unsaved": true })),
            ("open_project", json!({ "path": "/nowhere.kerf" })),
            ("save_project_as", json!({ "path": "/tmp/x.kerf" })),
        ] {
            let out = tools.call(name, input, &cancel).await;
            assert!(
                out.is_error && out.plain().contains("not available"),
                "{name}: {}",
                out.plain()
            );
        }
        let after = observe(&project);
        assert_eq!(before, after, "no task was claimed and no project was replaced");
        assert!(after.1.contains("queued") || after.1.contains("Queued"), "{}", after.1);
    }

    #[tokio::test]
    async fn the_editing_guide_arrives_with_a_note_about_the_tools_this_chat_does_not_have() {
        let (app, project) = headless();
        let session = AppSession::open();
        let tools = McpTools::connect(app, project, &session).await.unwrap();
        let guide = tools.call("get_editing_guide", json!({}), &CancellationToken::new()).await;
        assert!(!guide.is_error);
        let text = guide.plain();
        assert!(text.starts_with("[Written for external agents."), "{}", &text[..80]);
        assert!(text.contains("claim_next_task") && text.contains("not available"));
        assert!(text.len() > 3000, "the guide itself follows the note");
    }

    #[tokio::test]
    async fn stop_on_a_running_edit_says_it_may_have_gone_through_and_on_a_read_says_cancelled() {
        let (app, project) = headless();
        let session = AppSession::open();
        let tools = McpTools::connect(app, project, &session).await.unwrap();
        let stopped = CancellationToken::new();
        stopped.cancel();
        let edit = tools.call("split_at", json!({ "clip_id": "x", "at": 1.0 }), &stopped).await;
        assert!(edit.plain().contains("may or may not have taken effect"), "{}", edit.plain());
        let read = tools.call("timeline_summary", json!({}), &stopped).await;
        assert_eq!(read.plain(), "cancelled before the tool finished");
    }

    fn catalogue() -> Vec<ToolSpec> {
        let named = |name: &str, title: Option<&str>, description: &str| ToolSpec {
            title: title.map(str::to_string),
            description: description.to_string(),
            ..spec(name)
        };
        let mut specs = vec![
            named(
                "split_at",
                Some("Split a clip"),
                "Cut a clip in two at a time. The halves stay where they are.",
            ),
            named("trim_clip", None, "Move the start or end of a clip."),
            named("add_marker", None, "Put a marker on the timeline; a split point, say."),
            named("remove_clips", Some("Remove clips"), ""),
            named("timeline_summary", None, "What is on the timeline."),
            named(DENIED[0], None, "split"),
        ];
        specs.extend((0..120).map(|i| named(&format!("extra_{i:03}"), None, "Something else")));
        specs
    }

    fn defined(specs: &[ToolSpec], loaded: &Loaded) -> Vec<String> {
        found_definitions(specs, loaded)
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect()
    }

    fn found_names<'a>(specs: &'a [ToolSpec], query: &str, limit: usize) -> Vec<&'a str> {
        find(specs, query, limit).iter().map(|s| s.name.as_str()).collect()
    }

    #[test]
    fn a_tool_is_found_by_its_name_first_and_then_by_words_about_the_job() {
        let specs = catalogue();
        assert_eq!(
            found_names(&specs, "split_at", 10),
            ["split_at"],
            "the denied tool is never found"
        );
        assert_eq!(
            found_names(&specs, "SPLIT", 10),
            ["split_at", "add_marker"],
            "name before description"
        );
        assert_eq!(found_names(&specs, "trim|split", 10)[..2], ["split_at", "trim_clip"]);
        assert_eq!(
            found_names(&specs, "add_marker split", 10)[0],
            "add_marker",
            "an exact name leads"
        );
        assert_eq!(found_names(&specs, "remove", 10), ["remove_clips"]);
        assert!(found_names(&specs, "zzz", 10).is_empty());
        assert!(found_names(&specs, "| ,", 10).is_empty());
        assert_eq!(found_names(&specs, "extra", 50).len(), FOUND_AT_MOST);
        assert_eq!(found_names(&specs, "extra", 0).len(), 1);
    }

    #[test]
    fn what_is_found_is_loaded_in_the_order_it_was_found_after_the_hot_tools() {
        let specs = catalogue();
        let mut loaded = Loaded::default();
        assert_eq!(defined(&specs, &loaded), ["find_tools", "timeline_summary"]);
        let said = find_and_load(&specs, &json!({ "query": "trim_clip" }), &mut loaded);
        assert!(!said.is_error);
        let Part::Text(said) = &said.parts[0] else { panic!() };
        assert!(said.ends_with("\ntrim_clip: Move the start or end of a clip."), "{said}");
        let before = found_definitions(&specs, &loaded);
        find_and_load(&specs, &json!({ "query": "split_at|timeline_summary" }), &mut loaded);
        assert_eq!(
            defined(&specs, &loaded),
            ["find_tools", "timeline_summary", "trim_clip", "split_at"],
            "a hot tool is not listed twice"
        );
        let after = found_definitions(&specs, &loaded);
        assert_eq!(
            after[..before.len()],
            before[..],
            "only ever appended to, so a cached prefix holds"
        );
        assert_eq!(
            after[3]["description"],
            "Cut a clip in two at a time. The halves stay where they are."
        );
        assert!(after.iter().all(|t| t["input_schema"]["type"] == "object"));
        find_and_load(&specs, &json!({ "query": "trim_clip" }), &mut loaded);
        assert_eq!(found_definitions(&specs, &loaded), after, "finding it again moves nothing");

        loaded.load(&specs, DENIED[0]);
        loaded.load(&specs, "no_such_tool");
        loaded.load(&specs, "timeline_summary");
        assert_eq!(found_definitions(&specs, &loaded), after);
        for bad in [json!({}), json!({ "query": "  " }), json!({ "query": 3 })] {
            assert!(find_and_load(&specs, &bad, &mut loaded).is_error, "{bad}");
        }
        let none = find_and_load(&specs, &json!({ "query": "zzz" }), &mut loaded);
        assert!(!none.is_error && matches!(&none.parts[0], Part::Text(t) if t.starts_with("No tool matches")));
    }

    #[test]
    fn past_the_most_a_request_takes_the_tool_unused_longest_goes() {
        let specs = catalogue();
        let mut loaded = Loaded::default();
        for i in 0..98 {
            loaded.load(&specs, &format!("extra_{i:03}"));
        }
        assert_eq!(defined(&specs, &loaded).len(), MOST_TOOLS);
        loaded.load(&specs, "extra_000");
        loaded.load(&specs, "extra_098");
        let names = defined(&specs, &loaded);
        assert_eq!(names.len(), MOST_TOOLS);
        assert!(
            !names.contains(&"extra_001".to_string()),
            "the one not used since it was loaded"
        );
        for kept in ["find_tools", "timeline_summary", "extra_000", "extra_002", "extra_098"] {
            assert!(names.contains(&kept.to_string()), "{kept}");
        }
        assert_eq!(names.last().unwrap(), "extra_098");
    }

    #[test]
    fn a_long_or_missing_description_is_one_short_line() {
        let long = ToolSpec {
            description: "w".repeat(400),
            ..spec("t")
        };
        assert_eq!(one_line(&long).chars().count(), ONE_LINE_CHARS + 1);
        let titled = ToolSpec {
            title: Some("Its title".into()),
            description: String::new(),
            ..spec("t")
        };
        assert_eq!(one_line(&titled), "Its title");
        let two = ToolSpec {
            description: "Does one thing. And another.\nMore.".into(),
            ..spec("t")
        };
        assert_eq!(one_line(&two), "Does one thing");
    }
}
