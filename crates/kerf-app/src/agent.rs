//! The in-app agent: a chat in the Agent panel whose model runs here, in Rust, with the user's own
//! Anthropic API key. The webview never sees the key and its CSP is unchanged: it sends text and hears of
//! the conversation as `agent-chat` events (`state.rs`).
//!
//! The agent works with the same tools an external agent has: [`tools`] serves the MCP server on an
//! in-memory pipe and calls it with rmcp's client, so a call takes the same router, the same checks and the
//! same staging as one over HTTP (an in-app conversation is an MCP session of its own,
//! [`crate::mcp::AppSession`]). [`chat`] is the loop and [`api`] the Messages API, both testable without
//! a network; [`key`] keeps the API key.

mod api;
mod chat;
pub(crate) mod key;
#[cfg(test)]
mod smoke;
mod state;
mod tools;

pub(crate) use api::{check_model, DEFAULT_MODEL};
pub(crate) use state::{AgentChat, ChatSnapshot};
