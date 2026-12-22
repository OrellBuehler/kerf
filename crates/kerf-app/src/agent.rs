//! The in-app agent: a chat in the Agent panel whose model runs on the provider the settings name, called from
//! Rust with the user's own key. The webview never sees a key and its CSP is unchanged: it sends text and hears
//! of the conversation as `agent-chat` events (`state.rs`).
//!
//! The agent works with the same tools an external agent has: [`tools`] serves the MCP server on an
//! in-memory pipe and calls it with rmcp's client, so a call takes the same router, the same checks and the
//! same staging as one over HTTP (an in-app conversation is an MCP session of its own,
//! [`crate::mcp::AppSession`]). [`chat`] is the loop, [`provider`] where the requests go and in what format,
//! [`api`] the Messages API and the transport, [`chat_completions`] and [`responses`] the other formats, all
//! testable without a network; [`key`] keeps the API keys.

mod api;
mod chat;
mod chat_completions;
pub(crate) mod key;
mod provider;
mod responses;
#[cfg(test)]
mod smoke;
mod state;
mod tools;

pub(crate) use api::{check_model, DEFAULT_MODEL};
pub(crate) use provider::{check_custom_model, parse_address, AgentModels, DEFAULT_OPENAI_MODEL};
pub use provider::{AgentFormat, AgentProvider};
pub(crate) use state::{models, set_key, AgentChat, ChatSnapshot};
