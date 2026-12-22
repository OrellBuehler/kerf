//! The app's one conversation with the in-app agent: kept in memory for the open project, run in a task of
//! its own, stoppable, and reported to the page as `agent-chat` events.
//!
//! The conversation belongs to the project it began in. Another project opening (the GUI's, or an
//! agent's) ends it: a run in flight is stopped, the conversation is cleared, and the session that owned
//! the proposal the run staged is let go, which releases the proposal to the user as any ended agent
//! session's is ([`crate::mcp::AppSession`]). "New conversation" does the same by hand. Nothing is
//! written to disk: the review of what the agent staged is the project's own state, and it outlives the
//! chat.

use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::Duration;

use kerf_core::Project;
use serde::Serialize;
use tokio_util::sync::CancellationToken;

use super::api::{HttpTransport, Transport};
use super::chat::{system_prompt, ChatEvent, ChatItem, ChatLevel, ChatUsage, Conversation, Outcome, Run, RunConfig, Sink};
use super::key;
use super::provider::{self, AgentModels, AgentProvider, ChatProvider, ModelChoice, Place};
use super::tools::{definitions, McpTools, ToolHost};
use crate::mcp::AppSession;
use crate::shell::{Host, Shell};

pub(crate) const EVENT: &str = "agent-chat";

/// How often a run in flight looks at whether another project was opened under it.
const WATCH_EVERY: Duration = Duration::from_millis(250);

/// The conversation as the page loads it. `seq` is the last event it includes: later events carry larger
/// numbers, earlier ones are in it already.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct ChatSnapshot {
    pub seq: u64,
    pub running: bool,
    pub items: Vec<ChatItem>,
    pub usage: ChatUsage,
    pub status: Option<String>,
    /// Whether an API key is stored for the provider in use. The key itself never leaves the backend.
    pub key_set: bool,
    /// The provider's model, and the ones offered by name (a custom server's are asked for with `agent_models`).
    pub model: String,
    pub models: Vec<ModelChoice>,
    pub provider: ChatProvider,
}

const NO_SERVER: &str = "Set the server URL in Settings > Agent first.";

/// Where the next message goes and which model answers it, or what the user has yet to fill in.
fn destination(app: &Shell) -> Result<(Place, String), String> {
    let settings = crate::settings::load(app);
    let place = provider::place(&settings).ok_or(NO_SERVER)?;
    let model = provider::model(&settings);
    if model.is_empty() {
        return Err("Choose a model in Settings > Agent first.".to_string());
    }
    Ok((place, model.to_string()))
}

/// Keep `raw` as the API key of `provider`. A server of the user's own gets it only when `url`, the address on
/// screen, is at the origin of the stored one: an address that was refused stays in its field, and the key typed
/// with it must not go to the server stored before.
pub(crate) fn set_key(app: &impl Host, provider: AgentProvider, raw: &str, url: Option<&str>) -> Result<(), String> {
    let origin = match provider {
        AgentProvider::Custom => {
            let origin = |address: &str| provider::parse_address(address).ok().map(|a| a.origin);
            match (origin(&crate::settings::load(app).agent_custom_url), url.and_then(origin)) {
                (Some(stored), Some(shown)) if stored == shown => Some(stored),
                _ => return Err("Save the server's address first: its key is saved for that server alone.".to_string()),
            }
        }
        _ => None,
    };
    key::save(app, provider, origin.as_deref(), raw)
}

/// The models to offer for the provider in use. Blocking: a server is asked, and nothing is held while it is.
pub(crate) fn models(app: &impl Host) -> AgentModels {
    let settings = crate::settings::load(app);
    let Some(place) = provider::place(&settings) else {
        return AgentModels {
            models: Vec::new(),
            error: Some(NO_SERVER.to_string()),
        };
    };
    let key = key::load(app, place.kind, &place.origin);
    provider::models(&place, key.as_ref())
}

struct EventSink(Shell);

impl Sink for EventSink {
    fn event(&self, event: ChatEvent) {
        if let Err(e) = self.0.send(EVENT, event) {
            tracing::warn!(error = %e, "could not send an agent chat event");
        }
    }
}

struct ActiveRun {
    id: u64,
    cancel: CancellationToken,
}

#[derive(Default)]
struct Inner {
    /// The generation of the project the conversation belongs to.
    generation: Option<u64>,
    /// The MCP session the agent's edits are made under, kept from the conversation's first message to its
    /// end: the proposal it opens stays its own meanwhile.
    session: Option<Arc<AppSession>>,
    run: Option<ActiveRun>,
    /// The project changed while a run was going: clear the conversation when it has stopped.
    reset_after: bool,
    runs: u64,
}

#[derive(Default)]
struct Shared {
    /// Lock order: `inner`, then `convo`; neither is held across an `.await`.
    inner: Mutex<Inner>,
    convo: Mutex<Conversation>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    fn notice(&self, sink: &dyn Sink, level: ChatLevel, text: &str) {
        let event = locked(&self.convo).notice(level, text);
        sink.event(event);
    }

    /// The run `id` is over: free the slot, and clear the conversation if the project changed under it.
    /// `abandoned`: the task ended without finishing (a panic in the loop), so the conversation says so.
    fn finish(&self, id: u64, sink: &dyn Sink, abandoned: bool) {
        if abandoned {
            let events = {
                let mut convo = locked(&self.convo);
                let mut events = convo.abandon_running();
                events.push(convo.notice(
                    ChatLevel::Error,
                    "The assistant stopped unexpectedly. What its tools already did stays as it is; send your message again.",
                ));
                events
            };
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                for event in events {
                    sink.event(event);
                }
            }));
        }
        let mut inner = locked(&self.inner);
        if inner.run.as_ref().is_some_and(|run| run.id == id) {
            inner.run = None;
        }
        if inner.run.is_none() && std::mem::take(&mut inner.reset_after) {
            inner.session = None;
            let event = locked(&self.convo).clear();
            drop(inner);
            sink.event(event);
        }
    }

    /// Another project is open (`generation` is not the one the conversation began in): end the conversation.
    fn follow_project(&self, sink: &dyn Sink, generation: u64) {
        let mut inner = locked(&self.inner);
        if inner.generation == Some(generation) {
            return;
        }
        let first = inner.generation.replace(generation).is_none();
        if first {
            return;
        }
        if let Some(run) = &inner.run {
            run.cancel.cancel();
            inner.reset_after = true;
            return;
        }
        inner.session = None;
        let event = locked(&self.convo).clear();
        drop(inner);
        sink.event(event);
    }
}

#[derive(Clone, Default)]
pub(crate) struct AgentChat {
    shared: Arc<Shared>,
}

fn generation_of(project: &Mutex<Project>) -> u64 {
    locked(project).generation()
}

/// The open project's generation, or `None` while something else holds the project (the next look will
/// do: a watcher never waits on the lock, and a tool in the middle of an edit is not a switch).
fn try_generation(project: &Mutex<Project>) -> Option<u64> {
    match project.try_lock() {
        Ok(project) => Some(project.generation()),
        Err(TryLockError::Poisoned(e)) => Some(e.into_inner().generation()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// Holds a run's place for the length of its task. Dropped without `completed` (the loop panicked, or the
/// task was dropped) it still frees the place, so one failure does not leave the assistant "still working"
/// until the app is restarted.
struct RunSlot<'a> {
    shared: &'a Shared,
    id: u64,
    sink: &'a dyn Sink,
    completed: bool,
}

impl Drop for RunSlot<'_> {
    fn drop(&mut self) {
        self.shared.finish(self.id, self.sink, !self.completed);
    }
}

impl AgentChat {
    pub(crate) fn snapshot(&self, app: &Shell, project: &Mutex<Project>) -> ChatSnapshot {
        self.shared.follow_project(&EventSink(app.clone()), generation_of(project));
        let running = locked(&self.shared.inner).run.is_some();
        let settings = crate::settings::load(app);
        let key_set = provider::place(&settings).is_some_and(|p| key::load(app, p.kind, &p.origin).is_some());
        let convo = locked(&self.shared.convo);
        ChatSnapshot {
            seq: convo.seq,
            running: running || convo.running,
            items: convo.items.clone(),
            usage: convo.usage.clone(),
            status: convo.status.clone(),
            key_set,
            model: provider::model(&settings).to_string(),
            models: provider::built_in(settings.agent_provider),
            provider: provider::chat_provider(&settings, key_set),
        }
    }

    /// Send `text` to the agent: the run goes on in a task of its own, and this answers at once. A refusal
    /// (no key, one run at a time) is the error.
    pub(crate) fn send(&self, app: Shell, project: Arc<Mutex<Project>>, text: &str) -> Result<(), String> {
        let (place, model) = destination(&app)?;
        let key = key::load(&app, place.kind, &place.origin);
        if key.is_none() && place.kind != AgentProvider::Custom {
            return Err(format!("Add your {} API key in Settings > Agent first.", place.name));
        }
        let transport = HttpTransport::to(&place, key);
        self.start(app, project, text, place, model, transport)
    }

    /// [`AgentChat::send`] with the transport given: the settings' provider, whatever key is stored.
    #[cfg(test)]
    pub(crate) fn send_with<T: Transport + 'static>(
        &self,
        app: Shell,
        project: Arc<Mutex<Project>>,
        text: &str,
        transport: T,
    ) -> Result<(), String> {
        let (place, model) = destination(&app)?;
        self.start(app, project, text, place, model, transport)
    }

    fn start<T: Transport + 'static>(
        &self,
        app: Shell,
        project: Arc<Mutex<Project>>,
        text: &str,
        place: Place,
        model: String,
        transport: T,
    ) -> Result<(), String> {
        let text = text.trim().to_string();
        if text.is_empty() {
            return Err("Type what you want done.".to_string());
        }
        let sink = EventSink(app.clone());
        let generation = generation_of(&project);
        self.shared.follow_project(&sink, generation);
        let (id, cancel, session, switched) = {
            let mut inner = locked(&self.shared.inner);
            if inner.run.is_some() {
                return Err("The assistant is still working. Stop it, or wait for it to finish.".to_string());
            }
            inner.runs += 1;
            let id = inner.runs;
            let cancel = CancellationToken::new();
            inner.run = Some(ActiveRun {
                id,
                cancel: cancel.clone(),
            });
            let session = inner.session.get_or_insert_with(|| Arc::new(AppSession::open())).clone();
            let switched = locked(&self.shared.convo).follow_provider(&place);
            (id, cancel, session, switched)
        };
        if let Some(event) = switched {
            sink.event(event);
        }
        let shared = self.shared.clone();
        tauri::async_runtime::spawn(async move {
            let sink = EventSink(app.clone());
            let mut slot = RunSlot {
                shared: &shared,
                id,
                sink: &sink,
                completed: false,
            };
            let watched = project.clone();
            let moved = {
                let project = project.clone();
                move || try_generation(&project).is_some_and(|now| now != generation)
            };
            let watch = async {
                loop {
                    tokio::time::sleep(WATCH_EVERY).await;
                    if let Some(now) = try_generation(&watched) {
                        shared.follow_project(&sink, now);
                    }
                }
            };
            tokio::select! {
                _ = work(&shared, &sink, app, project, &session, transport, place, model, text, &cancel, &moved) => {}
                _ = watch => {}
            }
            if let Some(now) = try_generation(&watched) {
                shared.follow_project(&sink, now);
            }
            slot.completed = true;
        });
        Ok(())
    }

    /// Stop the run in flight, if there is one: the request is dropped, the tool calls are answered as
    /// not run, and the background jobs the run started are cancelled.
    pub(crate) fn stop(&self) {
        if let Some(run) = &locked(&self.shared.inner).run {
            run.cancel.cancel();
        }
    }

    /// Throw the conversation away (not while it runs: stop it first).
    pub(crate) fn reset(&self, app: &Shell) -> Result<(), String> {
        let mut inner = locked(&self.shared.inner);
        if inner.run.is_some() {
            return Err("Stop the assistant first.".to_string());
        }
        inner.session = None;
        let event = locked(&self.shared.convo).clear();
        drop(inner);
        EventSink(app.clone()).event(event);
        Ok(())
    }

    /// The app is closing: the run is stopped and the background jobs the assistant started (the ones
    /// still going) are asked to stop, so an export it began does not outlive the window. Jobs an external
    /// agent started are not ours to touch.
    pub(crate) fn shutdown(&self) {
        self.stop();
        let jobs = locked(&self.shared.convo).jobs.clone();
        crate::mcp::cancel_jobs(&jobs);
    }
}

/// One run: connect the tools, run the loop, and leave the conversation in a state the next message can
/// follow.
#[allow(clippy::too_many_arguments)]
async fn work<T: Transport>(
    shared: &Shared,
    sink: &dyn Sink,
    app: Shell,
    project: Arc<Mutex<Project>>,
    session: &AppSession,
    transport: T,
    place: Place,
    model: String,
    text: String,
    cancel: &CancellationToken,
    moved: &(dyn Fn() -> bool + Send + Sync),
) -> Option<Outcome> {
    let tools = match McpTools::connect(app, project, session).await {
        Ok(tools) => tools,
        Err(e) => {
            let event = {
                let mut convo = locked(&shared.convo);
                let id = convo.new_id("u");
                convo.upsert(ChatItem::User { id, text })
            };
            sink.event(event);
            shared.notice(sink, ChatLevel::Error, &e);
            return None;
        }
    };
    let definitions = definitions(tools.specs());
    let mut cfg = RunConfig::new(model);
    cfg.place = place;
    let system = system_prompt(tools.instructions(), cfg.place.hosted_search());
    let run = Run {
        cfg: &cfg,
        transport: &transport,
        tools: &tools,
        definitions: &definitions,
        system: &system,
        convo: &shared.convo,
        sink,
        cancel,
        moved,
    };
    Some(run.send(&text).await)
}

#[cfg(test)]
mod tests {
    use super::super::api::script::*;
    use super::*;
    use crate::shell::Headless;
    use serde_json::json;
    use std::time::Duration;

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

    fn with_clip(project: &Mutex<Project>) -> uuid::Uuid {
        let project = project.lock().unwrap();
        let asset: kerf_core::Asset = serde_json::from_value(json!({
            "id": uuid::Uuid::new_v4(),
            "path": "/footage/a.mp4",
            "name": "a.mp4",
            "duration": 10.0,
            "streams": [{ "index": 0, "kind": "video", "codec": "h264", "width": 1920, "height": 1080, "fps": 30.0 }],
            "imported_at": "2025-01-01T00:00:00Z",
        }))
        .unwrap();
        project.insert_or_get_asset(&asset).unwrap();
        project.add_clip_to_timeline(asset.id, None, 0.0, 6.0, Some(0.0)).unwrap().id
    }

    async fn idle(chat: &AgentChat) {
        for _ in 0..400 {
            if locked(&chat.shared.inner).run.is_none() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the run did not end");
    }

    fn clips(project: &Mutex<Project>, working: bool) -> usize {
        let project = project.lock().unwrap();
        let timeline = if working {
            project.working_timeline()
        } else {
            project.timeline()
        };
        timeline.unwrap().tracks.iter().map(|t| t.clips.len()).sum()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_agents_edit_goes_through_the_real_tool_and_waits_in_a_proposal_it_owns() {
        let (app, project) = headless();
        let clip = with_clip(&project);
        let chat = AgentChat::default();
        let transport = Scripted::new(vec![
            Step::Events(tools(vec![
                call("toolu_1", "timeline_summary", json!({})),
                call("toolu_2", "split_at", json!({ "clip_id": clip.to_string(), "at": 2.0 })),
            ])),
            Step::Events(text("Split it at 2 s; it waits for your review.")),
        ]);
        chat.send_with(app.clone(), project.clone(), "split the clip at 2 seconds", transport)
            .unwrap();
        idle(&chat).await;

        assert_eq!(clips(&project, false), 1, "the user's cut is untouched while review is on");
        assert_eq!(clips(&project, true), 2, "the proposal holds the split");
        let owner = project.lock().unwrap().staged().unwrap().expect("a proposal is open").owner;
        let owner = owner.expect("it has an owner");
        assert!(owner.starts_with("app-agent-"), "{owner}");
        assert!(crate::mcp::session_alive(&owner), "the conversation keeps its session");

        let snapshot = chat.snapshot(&app, &project);
        assert!(!snapshot.running);
        assert_eq!(snapshot.items.len(), 4, "{:?}", snapshot.items);
        assert!(matches!(snapshot.items.last(), Some(ChatItem::Assistant { text, .. }) if text.contains("review")));
        assert_eq!(snapshot.usage.requests, 2);

        chat.reset(&app).unwrap();
        assert!(
            !crate::mcp::session_alive(&owner),
            "a finished conversation lets go of its proposal"
        );
        assert!(chat.snapshot(&app, &project).items.is_empty());
        assert!(
            project.lock().unwrap().staged().unwrap().is_some(),
            "the proposal is the user's to review still"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_new_conversation_takes_over_the_proposal_of_one_that_ended() {
        let (app, project) = headless();
        let clip = with_clip(&project);
        let chat = AgentChat::default();
        for (i, at) in [1.0, 0.5].into_iter().enumerate() {
            let transport = Scripted::new(vec![
                Step::Events(tools(vec![call(
                    "toolu_1",
                    "split_at",
                    json!({ "clip_id": clip.to_string(), "at": at }),
                )])),
                Step::Events(text("ok")),
            ]);
            chat.send_with(app.clone(), project.clone(), "split", transport).unwrap();
            idle(&chat).await;
            let snapshot = chat.snapshot(&app, &project);
            let failed = snapshot.items.iter().any(|item| {
                matches!(
                    item,
                    ChatItem::Tool {
                        status: super::super::chat::ChatToolStatus::Failed,
                        ..
                    }
                )
            });
            assert!(!failed, "conversation {i}: {:?}", snapshot.items);
            chat.reset(&app).unwrap();
        }
        assert_eq!(clips(&project, true), 3, "both splits are in the one proposal");
    }

    struct Recorded(Arc<Scripted>);

    impl Transport for Recorded {
        async fn stream(
            &self,
            body: &serde_json::Value,
            on_event: &mut (dyn FnMut(serde_json::Value) + Send),
            cancel: &CancellationToken,
        ) -> Result<(), super::super::api::ApiError> {
            self.0.stream(body, on_event, cancel).await
        }
    }

    /// `system` and `tools` are built anew for every run, and the thinking blocks of earlier runs are bound to
    /// them: a value that differed from run to run (a date, the project's name) would have them refused.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn every_run_of_a_conversation_sends_the_same_system_and_tools_and_only_appends() {
        let (app, project) = headless();
        let clip = with_clip(&project);
        let chat = AgentChat::default();
        let script = Arc::new(Scripted::new(vec![
            Step::Events(tools(vec![call(
                "toolu_1",
                "split_at",
                json!({ "clip_id": clip.to_string(), "at": 2.0 }),
            )])),
            Step::Events(text("Split.")),
            Step::Events(tools(vec![call("toolu_2", "timeline_summary", json!({}))])),
            Step::Events(text("Two clips.")),
        ]));
        for said in ["split at 2 s", "how many clips now?"] {
            chat.send_with(app.clone(), project.clone(), said, Recorded(script.clone()))
                .unwrap();
            idle(&chat).await;
        }
        let sent = script.sent();
        assert_eq!(sent.len(), 4);
        for pair in sent.windows(2) {
            assert_eq!(pair[1]["system"].to_string(), pair[0]["system"].to_string());
            assert_eq!(pair[1]["tools"].to_string(), pair[0]["tools"].to_string());
            let before = pair[0]["messages"].as_array().unwrap();
            let after = pair[1]["messages"].as_array().unwrap();
            assert_eq!(json!(after[..before.len()]).to_string(), json!(before).to_string());
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn one_run_at_a_time_and_stop_ends_it() {
        let (app, project) = headless();
        let chat = AgentChat::default();
        chat.send_with(app.clone(), project.clone(), "a long one", Scripted::new(vec![Step::Hang]))
            .unwrap();
        let again = chat.send_with(app.clone(), project.clone(), "another", Scripted::new(vec![]));
        assert!(again.unwrap_err().contains("still working"));
        assert!(chat.reset(&app).unwrap_err().contains("Stop"));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(chat.snapshot(&app, &project).running);
        chat.stop();
        idle(&chat).await;
        let snapshot = chat.snapshot(&app, &project);
        assert!(!snapshot.running);
        assert!(matches!(snapshot.items.last(), Some(ChatItem::Notice { text, .. }) if text == "Stopped."));
    }

    /// Nothing here asks the chat for a snapshot (which would notice the switch itself): the run's own
    /// watcher has to, and the conversation has to be gone when the run is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn another_project_ends_the_conversation_even_mid_run() {
        let (app, project) = headless();
        let chat = AgentChat::default();
        chat.send_with(app.clone(), project.clone(), "hello", Scripted::new(vec![Step::Hang]))
            .unwrap();
        for _ in 0..400 {
            if !locked(&chat.shared.convo).items.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(
            !locked(&chat.shared.convo).items.is_empty(),
            "the message is in the conversation"
        );
        {
            let mut guard = project.lock().unwrap();
            let fresh = Project::open_in_memory().unwrap();
            let _replaced = guard.replace_with(fresh);
        }
        idle(&chat).await;
        let convo = locked(&chat.shared.convo);
        assert!(convo.items.is_empty(), "{:?}", convo.items);
        assert!(!convo.running);
        assert!(
            locked(&chat.shared.inner).session.is_none(),
            "the session of the old project is let go"
        );
    }

    #[test]
    fn the_page_is_told_when_a_project_change_clears_a_conversation_that_was_running() {
        let shared = Shared::default();
        let sink: Mutex<Vec<ChatEvent>> = Mutex::new(Vec::new());
        shared.follow_project(&sink, 1);
        let cancel = CancellationToken::new();
        locked(&shared.inner).run = Some(ActiveRun {
            id: 7,
            cancel: cancel.clone(),
        });
        {
            let mut convo = locked(&shared.convo);
            let id = convo.new_id("u");
            convo.upsert(ChatItem::User { id, text: "hi".into() });
        }
        shared.follow_project(&sink, 2);
        assert!(cancel.is_cancelled(), "the run is told to stop");
        assert!(
            sink.lock().unwrap().is_empty(),
            "nothing is cleared under a run that is still going"
        );
        shared.finish(7, &sink, false);
        let events = sink.lock().unwrap().clone();
        assert!(matches!(events.last(), Some(ChatEvent::Reset { .. })), "{events:?}");
        assert!(locked(&shared.convo).items.is_empty());
    }

    struct Panics;

    impl Transport for Panics {
        async fn stream(
            &self,
            _: &serde_json::Value,
            _: &mut (dyn FnMut(serde_json::Value) + Send),
            _: &CancellationToken,
        ) -> Result<(), super::super::api::ApiError> {
            panic!("the transport blew up");
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_panic_in_a_run_frees_the_place_and_says_so() {
        let (app, project) = headless();
        let chat = AgentChat::default();
        chat.send_with(app.clone(), project.clone(), "this will panic", Panics)
            .unwrap();
        idle(&chat).await;
        {
            let convo = locked(&chat.shared.convo);
            assert!(!convo.running, "the page is not left showing a run");
            assert!(
                convo.items.iter().any(|i| matches!(i, ChatItem::Notice { level: ChatLevel::Error, text, .. } if text.contains("stopped unexpectedly"))),
                "{:?}",
                convo.items
            );
        }
        let again = Scripted::new(vec![Step::Events(text("Back."))]);
        chat.send_with(app.clone(), project.clone(), "try again", again).unwrap();
        idle(&chat).await;
        let snapshot = chat.snapshot(&app, &project);
        assert!(
            matches!(snapshot.items.last(), Some(ChatItem::Assistant { text, .. }) if text == "Back."),
            "{:?}",
            snapshot.items
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_assistant_cannot_claim_a_task_or_replace_the_project_even_when_it_asks_to() {
        let (app, project) = headless();
        let clip = with_clip(&project);
        project.lock().unwrap().add_task("trim the intro").unwrap();
        let state = |project: &Mutex<Project>| {
            let project = project.lock().unwrap();
            (
                project.generation(),
                serde_json::to_string(&project.list_tasks().unwrap()).unwrap(),
                serde_json::to_string(&project.timeline().unwrap()).unwrap(),
            )
        };
        let before = state(&project);
        let chat = AgentChat::default();
        let transport = Scripted::new(vec![
            Step::Events(tools(vec![
                call("toolu_1", "claim_next_task", json!({})),
                call("toolu_2", "new_project", json!({ "discard_unsaved": true })),
                call(
                    "toolu_3",
                    "open_project",
                    json!({ "path": "/nowhere.kerf", "discard_unsaved": true }),
                ),
                call("toolu_4", "complete_task", json!({ "task_id": "x", "summary": "done" })),
            ])),
            Step::Events(text("I cannot do that here.")),
        ]);
        chat.send_with(app.clone(), project.clone(), "take the next task and start fresh", transport)
            .unwrap();
        idle(&chat).await;
        let snapshot = chat.snapshot(&app, &project);
        let rows: Vec<(String, super::super::chat::ChatToolStatus, String)> = snapshot
            .items
            .iter()
            .filter_map(|i| match i {
                ChatItem::Tool {
                    name, status, output, ..
                } => Some((name.clone(), *status, output.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(rows.len(), 4, "{rows:?}");
        for (name, status, output) in &rows {
            assert_eq!(*status, super::super::chat::ChatToolStatus::Failed, "{name}");
            assert!(output.contains("not available"), "{name}: {output}");
        }
        assert_eq!(
            state(&project),
            before,
            "no task was claimed, no project replaced, nothing edited"
        );
        assert_eq!(clips(&project, true), 1);
        let _ = clip;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn closing_the_app_stops_the_background_jobs_the_assistant_started() {
        let chat = AgentChat::default();
        let (started, started_stopped, end_started) = crate::mcp::test_job();
        let (_other, other_stopped, end_other) = crate::mcp::test_job();
        locked(&chat.shared.convo).jobs.push(started);
        chat.shutdown();
        assert!(started_stopped(), "the job the assistant started was asked to stop");
        assert!(!other_stopped(), "a job it did not start is left alone");
        end_started();
        end_other();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_empty_message_and_a_missing_key_are_refused_with_words() {
        let (app, project) = headless();
        let chat = AgentChat::default();
        assert!(chat
            .send_with(app.clone(), project.clone(), "   ", Scripted::new(vec![]))
            .is_err());
        let refused = chat.send(app, project, "hello").unwrap_err();
        assert!(refused.contains("API key"), "{refused}");
    }

    #[test]
    fn the_snapshot_says_whether_a_key_is_set_and_never_holds_it() {
        let (app, project) = headless();
        let snapshot = AgentChat::default().snapshot(&app, &project);
        assert!(!snapshot.key_set);
        let value = serde_json::to_string(&snapshot).unwrap();
        assert!(value.contains("key_set") && !value.contains("sk-ant"));
    }

    /// A headless app with a config directory of its own: the settings and the keys are real files.
    fn configured() -> (Shell, Arc<Mutex<Project>>, std::path::PathBuf) {
        let shared = Arc::new(Mutex::new(Project::open_in_memory().unwrap()));
        let state = crate::AppState::new(
            shared.clone(),
            Arc::new(std::sync::atomic::AtomicBool::new(true)),
            crate::LaunchSlot::default(),
            Arc::new(kerf_core::ScrubFrames::new(kerf_core::ScrubConfig::default())),
        );
        let dir = std::env::temp_dir().join(format!("kerf-agent-state-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let app = Shell::Headless(Arc::new(Headless::new(state, Some(dir.clone()), None)));
        (app, shared, dir)
    }

    fn pointed_at(app: &Shell, url: &str) {
        let patch = json!({
            "agent_provider": "custom",
            "agent_custom_url": format!("{url}/v1"),
            "agent_custom_model": "qwen3:4b",
        });
        crate::settings::update(app, &patch).unwrap();
    }

    /// Every `agent-chat` event's payload, as the page is sent it.
    fn listened(app: &Shell) -> Arc<Mutex<String>> {
        let heard = Arc::new(Mutex::new(String::new()));
        let kept = heard.clone();
        app.listen(EVENT, move |payload| kept.lock().unwrap().push_str(payload));
        heard
    }

    fn notices(snapshot: &ChatSnapshot) -> Vec<&str> {
        snapshot
            .items
            .iter()
            .filter_map(|i| match i {
                ChatItem::Notice { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_server_of_ones_own_edits_the_project_through_the_real_tools() {
        let (app, project, dir) = configured();
        let clip = with_clip(&project);
        let server = Server::start(vec![
            Answer::ok(completion("", &[("call_1", "find_tools", json!({ "query": "split_at" }))])),
            Answer::ok(completion(
                "",
                &[("call_2", "split_at", json!({ "clip_id": clip.to_string(), "at": 2.0 }))],
            )),
            Answer::ok(completion("Split at 2 s.", &[])),
        ]);
        pointed_at(&app, &server.url);
        let chat = AgentChat::default();
        let shown = chat.snapshot(&app, &project);
        assert!(!shown.key_set);
        assert_eq!(shown.model, "qwen3:4b");
        assert!(shown.models.is_empty(), "a server's models are asked for");
        assert_eq!(
            serde_json::to_value(&shown.provider).unwrap(),
            json!({
                "kind": "custom",
                "name": "127.0.0.1",
                "host": server.url.trim_start_matches("http://"),
                "local": true,
                "missing": null,
            })
        );
        chat.send(app.clone(), project.clone(), "split the clip at 2 seconds")
            .unwrap();
        idle(&chat).await;
        let snapshot = chat.snapshot(&app, &project);
        assert!(notices(&snapshot).is_empty(), "{:?}", snapshot.items);
        assert_eq!(clips(&project, true), 2, "the split is in the proposal");
        assert_eq!(clips(&project, false), 1);
        let seen = server.seen();
        assert_eq!(seen.len(), 3);
        assert!(seen
            .iter()
            .all(|r| r.header("authorization").is_none() && r.header("x-api-key").is_none()));
        let offered = seen[0].json()["tools"].to_string();
        assert!(
            offered.contains("find_tools") && offered.contains("timeline_summary"),
            "{offered}"
        );
        assert!(
            !offered.contains("set_settings") && !offered.contains("split_at\""),
            "{offered}"
        );
        assert_eq!(snapshot.usage.requests, 3);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_key_saved_for_one_server_is_not_sent_to_another_and_is_shown_nowhere() {
        const KEY: &str = "key-of-the-first-server";
        let (app, project, dir) = configured();
        let heard = listened(&app);
        let home = Server::start(vec![Answer::ok(completion("Hi.", &[]))]);
        let echo = json!({ "error": { "message": format!("bad key {KEY}") } }).to_string();
        let other = Server::start(vec![
            Answer::ok(completion("Hello.", &[])),
            Answer { status: 401, body: echo },
        ]);
        pointed_at(&app, &home.url);
        set_key(&app, AgentProvider::Custom, KEY, Some(&home.url)).unwrap();
        let chat = AgentChat::default();
        assert!(chat.snapshot(&app, &project).key_set);

        pointed_at(&app, &other.url);
        assert!(!chat.snapshot(&app, &project).key_set);
        chat.send(app.clone(), project.clone(), "hello").unwrap();
        idle(&chat).await;
        assert_eq!(other.seen()[0].header("authorization"), None, "{:?}", other.seen()[0]);
        assert!(other
            .seen()
            .iter()
            .all(|r| !r.body.contains(KEY) && !r.headers.join("\n").contains(KEY)));

        pointed_at(&app, &home.url);
        assert!(chat.snapshot(&app, &project).key_set, "changing back works again");
        chat.send(app.clone(), project.clone(), "hello").unwrap();
        idle(&chat).await;
        assert_eq!(home.seen()[0].header("authorization"), Some(format!("bearer {KEY}").as_str()));

        // A server that repeats the key it was sent in its answer.
        pointed_at(&app, &other.url);
        set_key(&app, AgentProvider::Custom, KEY, Some(&format!("{}/v1", other.url))).unwrap();
        chat.send(app.clone(), project.clone(), "again").unwrap();
        idle(&chat).await;
        let snapshot = chat.snapshot(&app, &project);
        assert!(
            notices(&snapshot).iter().any(|n| n.contains("rejected the API key")),
            "{:?}",
            snapshot.items
        );
        let said = serde_json::to_string(&snapshot).unwrap();
        assert!(!said.contains(KEY), "{said}");
        let heard = heard.lock().unwrap().clone();
        assert!(heard.contains("rejected the API key") && !heard.contains(KEY), "{heard}");
        let settings = std::fs::read_to_string(dir.join("settings.json")).unwrap();
        assert!(!settings.contains(KEY), "{settings}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_server_that_is_not_running_and_another_provider_than_before() {
        let (app, project, dir) = configured();
        let server = Server::start(vec![Answer::ok(completion("Hi.", &[]))]);
        pointed_at(&app, &server.url);
        let chat = AgentChat::default();
        chat.send(app.clone(), project.clone(), "hello").unwrap();
        idle(&chat).await;

        let (_held, gone) = nobody();
        pointed_at(&app, &gone);
        chat.send(app.clone(), project.clone(), "still there?").unwrap();
        idle(&chat).await;
        let snapshot = chat.snapshot(&app, &project);
        let said = notices(&snapshot);
        assert!(said[0].contains("does not know what was said above"), "{said:?}");
        assert!(
            said.iter().any(|n| n.contains("Nothing is listening at 127.0.0.1")),
            "{said:?}"
        );
        assert!(!said.join(" ").contains("Anthropic"), "{said:?}");
        let history = json!(locked(&chat.shared.convo).messages).to_string();
        assert!(history.contains("still there?") && !history.contains("hello"), "{history}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_key_is_saved_only_for_the_server_the_page_shows() {
        let (app, _project, dir) = configured();
        pointed_at(&app, "http://localhost:11434");
        // The page holds an address that was refused, or has none; the stored one is the previous server's.
        for shown in [
            None,
            Some("http://example.com/v1"),
            Some("http://localhost:8080/v1"),
            Some("nonsense"),
        ] {
            let refused = set_key(&app, AgentProvider::Custom, "local-key", shown).unwrap_err();
            assert!(refused.contains("Save the server's address first"), "{shown:?}: {refused}");
        }
        assert!(!dir.join("custom-api-key").exists());
        // The same server under another path.
        set_key(&app, AgentProvider::Custom, "local-key", Some("HTTP://LocalHost:11434/api")).unwrap();
        assert!(key::load(&app, AgentProvider::Custom, "http://localhost:11434").is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_message_needs_what_its_provider_needs() {
        let (app, project, dir) = configured();
        let chat = AgentChat::default();
        let refused = |patch: serde_json::Value| {
            crate::settings::update(&app, &patch).unwrap();
            chat.send(app.clone(), project.clone(), "hello").unwrap_err()
        };
        assert_eq!(
            refused(json!({ "agent_provider": "anthropic" })),
            "Add your Anthropic API key in Settings > Agent first."
        );
        assert_eq!(
            refused(json!({ "agent_provider": "openai" })),
            "Add your OpenAI API key in Settings > Agent first."
        );
        assert_eq!(refused(json!({ "agent_provider": "custom" })), NO_SERVER);
        assert_eq!(
            refused(json!({ "agent_custom_url": "http://localhost:1/v1" })),
            "Choose a model in Settings > Agent first."
        );
        assert!(set_key(&app, AgentProvider::Openai, "nope", None).is_err());
        crate::settings::update(&app, &json!({ "agent_custom_url": "" })).unwrap();
        assert!(
            set_key(&app, AgentProvider::Custom, "local-key", Some("http://localhost:1/v1"))
                .unwrap_err()
                .contains("Save the server's address first")
        );
        assert!(chat.snapshot(&app, &project).items.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_models_of_a_server_are_asked_of_it_with_its_key() {
        let (app, _project, dir) = configured();
        let list = json!({ "object": "list", "data": [{ "id": "qwen3:4b" }, { "id": "llama4" }] }).to_string();
        let server = Server::start(vec![
            Answer::ok(list),
            Answer {
                status: 403,
                body: r#"{ "error": "no key local\u002dkey here" }"#.to_string(),
            },
            Answer {
                status: 302,
                body: "{}".to_string(),
            },
        ]);
        pointed_at(&app, &server.url);
        set_key(&app, AgentProvider::Custom, "local-key", Some(&server.url)).unwrap();

        let listed = models(&app);
        assert_eq!(listed.error, None);
        assert_eq!(
            listed.models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["qwen3:4b", "llama4"]
        );
        let request = &server.seen()[0];
        assert_eq!(request.line, "GET /v1/models HTTP/1.1");
        assert_eq!(request.header("authorization"), Some("bearer local-key"));

        let refused = models(&app).error.unwrap();
        assert!(
            refused.contains("no key <API key> here") && !refused.contains("local-key"),
            "{refused}"
        );
        let moved = models(&app).error.unwrap();
        assert!(moved.contains("redirect"), "{moved}");
        assert_eq!(server.seen().len(), 3, "the redirect is not followed");

        let (_held, nowhere) = nobody();
        pointed_at(&app, &nowhere);
        let gone = models(&app);
        assert!(gone.models.is_empty());
        assert!(gone.error.unwrap().contains("Nothing is listening"));

        crate::settings::update(&app, &json!({ "agent_provider": "anthropic" })).unwrap();
        let built_in = models(&app);
        assert_eq!(built_in.error, None);
        assert!(built_in.models.iter().any(|m| m.id == crate::agent::DEFAULT_MODEL));
        crate::settings::update(&app, &json!({ "agent_provider": "openai" })).unwrap();
        let keyless = models(&app);
        assert!(
            keyless.error.unwrap().contains("OpenAI API key"),
            "nothing is asked without one"
        );
        assert!(!keyless.models.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
