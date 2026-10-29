//! Shells for the Terminal applet (docs/terminal.md; `electron/terminal-service.ts`
//! and `src/terminal/TerminalPane.tsx`), without gpui: a pseudo-terminal running
//! the login shell, with Ghostty's libghostty-vt (MIT; vendored prebuilt in
//! `native/vendor/libghostty-vt`, revision in its `VERSION`) as the emulator,
//! used as T3 Code uses it (`apps/web/src/terminal/ghostty/`): its terminal,
//! render state, selection, formatter, and key, mouse and paste encoders.
//! Until October 22, 2026 the emulator was alacritty_terminal.
//!
//! - [`session`]: [`Terminal`], one shell and its screen. Output is parsed on
//!   a reader thread; [`Terminal::snapshot`] reads what a frame draws
//!   through Ghostty's render state. Closing a terminal ends only the shell
//!   it started.
//! - [`render`]: the snapshot: runs of styled text, backgrounds, the
//!   selection and the cursor, in the theme's colours and xterm.js's palette.
//! - [`history`]: the scrollback and screen as bytes a new terminal
//!   replays, so a terminal comes back after a restart (VS Code's revived
//!   terminals).
//! - [`input`]: keys, pastes and mouse reports through Ghostty's encoders
//!   (the Kitty keyboard protocol when a program asks), and web links in the
//!   output.
//! - [`pty`]: the pseudo-terminal and the shell's process.

mod ffi;
pub mod history;
pub mod input;
pub mod pty;
pub mod render;
pub mod session;
mod vt;

pub use render::{Cursor, CursorKind, Fill, Palette, Rgb, Row, Run, Snapshot, XTERM_ANSI};
pub use session::{SelectionKind, SpawnOptions, Terminal, TerminalEvent};

/// The Ghostty revision linked (`native/vendor/libghostty-vt/VERSION`).
pub const GHOSTTY_REVISION: &str = env!("GHOSTTY_REVISION");

#[cfg(test)]
mod tests;
