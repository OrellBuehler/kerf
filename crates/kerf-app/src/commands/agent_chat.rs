//! The in-app agent's chat: load it, send to it, stop it, start over, keep its API keys and list its models.
//! A key goes in and nothing comes back but whether one is set.

use crate::agent::{self, AgentChat, AgentModels, AgentProvider, ChatSnapshot};
use crate::shell::Shell;
use crate::*;

/// The conversation of the open project, and whether a key and which model are set.
#[tauri::command(async)]
pub(crate) fn agent_chat_state(app: AppHandle, chat: State<'_, AgentChat>, state: State<'_, AppState>) -> ChatSnapshot {
    chat.snapshot(&Shell::Gui(app), &state.project)
}

/// Send `text` to the agent. It answers at once; the run streams to the page as `agent-chat` events.
#[tauri::command(async)]
pub(crate) fn agent_chat_send(
    app: AppHandle,
    chat: State<'_, AgentChat>,
    state: State<'_, AppState>,
    text: String,
) -> CmdResult<()> {
    chat.send(Shell::Gui(app), state.project.clone(), &text)
}

#[tauri::command(async)]
pub(crate) fn agent_chat_stop(chat: State<'_, AgentChat>) {
    chat.stop();
}

/// Throw the conversation away and let its session go (the proposal it staged stays for review).
#[tauri::command(async)]
pub(crate) fn agent_chat_reset(app: AppHandle, chat: State<'_, AgentChat>) -> CmdResult<()> {
    chat.reset(&Shell::Gui(app))
}

/// Keep `key` as the API key of `provider`. For `custom`, `url` is the server address the page shows, which must
/// be at the origin of the stored one. Returns that one is set.
#[tauri::command(async)]
pub(crate) fn set_agent_api_key(app: AppHandle, provider: AgentProvider, key: String, url: Option<String>) -> CmdResult<bool> {
    agent::set_key(&app, provider, &key, url.as_deref())?;
    Ok(true)
}

/// Forget the stored API key of `provider`. Returns that none is set.
#[tauri::command(async)]
pub(crate) fn clear_agent_api_key(app: AppHandle, provider: AgentProvider) -> CmdResult<bool> {
    agent::key::clear(&app, provider)?;
    Ok(false)
}

/// The models of the provider in use. A server that cannot be asked is an `error` in the answer.
#[tauri::command]
pub(crate) async fn agent_models(app: AppHandle) -> CmdResult<AgentModels> {
    blocking(move || Ok(agent::models(&app))).await
}
