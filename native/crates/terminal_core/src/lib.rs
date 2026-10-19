//! Shells for the Terminal applet (docs/terminal.md; `electron/terminal-service.ts`
//! and `src/terminal/TerminalPane.tsx`), without gpui: a pseudo-terminal running
//! the login shell, with [alacritty_terminal] (Apache-2.0) as the emulator.
//!
//! - [`session`]: [`Terminal`], one shell and its screen. Output is parsed on
//!   alacritty's reader thread; [`Terminal::snapshot`] reads what a frame
//!   draws under the screen's lock. Closing a terminal ends only the shell
//!   it started.
//! - [`render`]: the snapshot: runs of styled text, backgrounds, the
//!   selection and the cursor, in the theme's colours and xterm.js's palette.
//! - [`input`]: keys, pastes and mouse reports as xterm.js encodes them, and
//!   web links in the output.

pub mod input;
pub mod render;
pub mod session;

pub use alacritty_terminal::vte::ansi::Rgb;
pub use render::{Cursor, CursorKind, Fill, Palette, Row, Run, Snapshot, XTERM_ANSI};
pub use session::{SelectionKind, SpawnOptions, Terminal, TerminalEvent};

#[cfg(test)]
mod tests;
