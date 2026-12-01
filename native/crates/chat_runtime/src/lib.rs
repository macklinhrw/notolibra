//! The native Chat applet's provider runtime (docs/native-chat.md, D1, D2,
//! D3, D7), with no gpui and no async runtime:
//! - [`process`]: the login PATH, finding Codex's native binary, process groups.
//! - [`transport`]: newline-delimited JSON-RPC over stdio.
//! - [`codex`]: the `codex app-server` driver.
//! - [`claude`]: the Claude Code driver (stream-json and its control
//!   protocol, our MCP server in the same channel).
//! - [`opencode`]: the OpenCode driver (one shared `opencode serve`, its
//!   HTTP API and event stream).
//! - [`antigravity`]: the Antigravity driver (`agy acp`, the Agent Client
//!   Protocol over stdio).
//! - [`mcp_http`]: the app tools as an MCP server over HTTP, for OpenCode
//!   and Antigravity.
//! - [`service`]: `ChatService`, the engine, store and sessions together.
//! - [`tools`]: the app tools both drivers serve (`ToolHost`).
//! - [`titles`]: generated chat titles, one short CLI run each.
//! - [`usage`]: the Usage page's reading of the CLIs' transcripts.
//!
//! The `fake-codex` binary is a Rust port of `archive/electron/scripts/fake-codex.mjs`, and
//! `fake-claude` plays Claude Code's protocol, for tests and the hidden chat
//! check.

pub mod antigravity;
pub mod claude;
pub mod claude_skills;
pub mod codex;
pub mod limits;
pub mod mcp_http;
pub mod opencode;
pub mod process;
pub mod service;
pub mod titles;
pub mod tools;
pub mod transport;
pub mod usage;

pub use service::{ChatService, LimitsState, TextModelSource, Update, Waker};
