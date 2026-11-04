//! The editor's document model: buffer, selections, transactions, undo, and
//! Markdown editing commands. No gpui. See `docs/native-editor.md`.
//!
//! The model follows CodeMirror 6, which the Electron editor runs on, so the
//! ported commands keep their exact behaviour:
//!
//! - [`Document`]: a rope with UTF-8 byte offsets and CodeMirror's lines;
//! - [`ChangeSet`], [`EditorSelection`], [`Transaction`], [`EditorState`]:
//!   ports of `@codemirror/state`;
//! - [`history`]: `@codemirror/commands`' undo history;
//! - [`pairs`] and [`pairing`]: `markdown-pairs.ts` and `markdown-pairing.ts`;
//! - [`lists`] and [`markup`]: `list-commands.ts` and the
//!   `@codemirror/lang-markdown` commands it builds on;
//! - [`table_boundary`] ports `table-boundary.ts`;
//! - [`snippet`] and [`math`]: `@codemirror/autocomplete`'s snippets and
//!   the math typing aids of `src/math/typing.ts`;
//! - [`commands`]: plain motion, selection, deletion and clipboard commands;
//! - [`input`]: typed text, IME composition and key commands, resolved in
//!   the Electron editor's handler precedence. This is what the gpui element
//!   calls.

pub mod change;
pub mod close_brackets;
pub mod commands;
pub mod diff;
pub mod doc;
pub mod history;
pub mod input;
pub mod lists;
pub mod markup;
pub mod math;
pub mod pairing;
pub mod pairs;
pub mod search;
pub mod selection;
pub mod snippet;
pub mod state;
pub mod table_boundary;
pub mod text;
pub mod view;
pub mod vim;

#[cfg(test)]
mod tests;

pub use change::{ChangeDesc, ChangeSet, ChangeSpec, MapMode};
pub use doc::{Document, Line, normalize_line_breaks};
pub use history::{History, HistoryConfig, HistoryStep, redo, undo};
pub use input::{
    CompositionPhase, EditorCommand, compose, insert_text, insert_text_in_range, paste, run_command,
};
pub use pairs::{MarkdownPair, PairEdit, pair_edit, valid_pairs};
pub use selection::{EditorSelection, SelectionRange};
pub use state::{
    Clock, Config, EditorState, Effect, Isolate, RangeChange, Transaction, system_clock,
};
pub use view::{CommandContext, FocusTarget, FoldRegion, NoView, ViewHooks};
