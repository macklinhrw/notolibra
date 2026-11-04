//! Language servers for the Code applet, as the Electron app's code host runs
//! them (`electron/code/lsp.ts`, `servers.ts`, `language-servers.ts`; docs/code.md,
//! "Language servers"), without gpui.
//!
//! - [`jsonrpc`]: the `Content-Length` framing.
//! - [`client`]: a JSON-RPC client over a server process's pipes, with
//!   cancellation (dropping an unanswered request sends `$/cancelRequest`).
//! - [`servers`]: which server serves which language, how to find it
//!   (the login shell's PATH, the usual folders, an Electron app's bundled
//!   TypeScript and Pyright), install hints and project roots.
//! - [`convert`]: positions and the servers' answers in the editor's terms,
//!   pure and unit tested.
//! - [`service`]: [`LanguageServers`], the per-vault service the editor talks
//!   to: document sync, push and pull diagnostics, hover, definition,
//!   completion, signature help and formatting, lifecycle.
//!
//! It never installs anything: a server that isn't found reports how to
//! install it.

pub mod client;
pub mod convert;
pub mod jsonrpc;
pub mod servers;
pub mod service;
mod slot;

pub use convert::{Bias, CompletionItem, CompletionList, Diagnostic, Edit, Location, Patch, Resolved, Severity, SignatureHelp, map_offset};
pub use servers::{Launch, ServerChoices, ServerSpec, Source, Surface, Toolchain, ToolchainOptions, languages_with_choice};
pub use service::{Event, HoverReply, LanguageServers, Options, ServerInfo, ServerState, Status, Trigger, Versioned};
