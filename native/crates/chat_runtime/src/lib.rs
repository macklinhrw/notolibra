//! The native Chat applet's provider runtime (docs/native-chat.md, D1, D2,
//! D3, D7), with no gpui and no async runtime:
//! - [`process`]: the login PATH, finding Codex's native binary, process groups.
//! - [`transport`]: newline-delimited JSON-RPC over stdio.
//! - [`codex`]: the `codex app-server` driver.
//! - [`claude`]: the Claude Code driver (stream-json and its control
//!   protocol, our MCP server in the same channel).
//! - [`service`]: `ChatService`, the engine, store and sessions together.
//!
//! The `fake-codex` binary is a Rust port of `scripts/fake-codex.mjs`, and
//! `fake-claude` plays Claude Code's protocol, for tests and the hidden chat
//! check.

pub mod claude;
pub mod codex;
pub mod process;
pub mod service;
pub mod transport;

pub use service::{ChatService, LimitsState, Update, Waker};
