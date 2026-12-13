//! The in-app agent's chat: load it, send to it, stop it, start over, and keep its API key and model.
//! The key goes in and nothing comes back but whether one is set.

use crate::agent::{self, AgentChat, ChatSnapshot};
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

/// Keep `key` as the Anthropic API key. Returns that one is set.
#[tauri::command(async)]
pub(crate) fn set_agent_api_key(app: AppHandle, key: String) -> CmdResult<bool> {
    agent::key::save(&app, &key)?;
    Ok(true)
}

/// Forget the stored API key. Returns that none is set.
#[tauri::command(async)]
pub(crate) fn clear_agent_api_key(app: AppHandle) -> CmdResult<bool> {
    agent::key::clear(&app)?;
    Ok(false)
}
