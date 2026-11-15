//! The Markdown text field for drawing text (`DrawingTextField.tsx`): the
//! note editor's document model and commands (`editor_core`: list
//! continuation and indenting, Markdown pairing, undo) over the shape's text,
//! laid out and painted by the canvas's own renderer with the caret's lines
//! showing their source (`drawing::field`), so text stays in place when
//! editing starts and ends. Escape or ⌘Enter finishes.
//!
//! In Vim mode a multi-line field (a shape's or an Artboard note's text,
//! not a frame's one-line name) runs `editor_core::vim` as the note editor
//! does ([`TextField::vim_key`]): editing starts in insert mode, Escape
//! goes to normal mode, and Escape there finishes. Normal mode's cursor is
//! a block over the grapheme ([`TextField::vim_block`]).

use editor_core::{CompositionPhase, EditorCommand, EditorSelection, EditorState, Transaction};
use gpui_kit::Keystroke;
use std::ops::Range;
use std::time::Instant;

pub struct TextField {
    /// The shape whose text this edits.
    pub id: String,
    pub state: EditorState,
    /// Vim mode's engine, while Vim mode is on (multi-line fields only).
    pub vim: Option<Box<editor_core::vim::Vim>>,
    /// IME composition in progress (bytes).
    pub marked: Option<Range<usize>>,
    /// When the caret last moved, for blinking.
    pub moved: Instant,
    /// A drag selecting text: its anchor.
    pub anchor: Option<usize>,
    /// Frame names are one plain line.
    pub plain: bool,
}

impl TextField {
    pub fn new(id: String, text: &str, caret: Option<usize>, plain: bool, auto_pair: bool) -> Self {
        let config = editor_core::Config { auto_pair: auto_pair && !plain, live: !plain, ..editor_core::Config::default() };
        let state = EditorState::new(text, config);
        let caret = caret.unwrap_or(state.text().len()).min(state.text().len());
        // A frame name starts selected, as its textarea does.
        let selection = if plain { EditorSelection::single(0, state.text().len()) } else { EditorSelection::single_cursor(caret) };
        let state = state.with_selection(selection);
        Self { id, state, vim: None, marked: None, moved: Instant::now(), anchor: None, plain }
    }

    pub fn text(&self) -> &str {
        self.state.text()
    }

    /// The main selection as (anchor, head).
    pub fn selection(&self) -> (usize, usize) {
        let main = self.state.selection().main();
        (main.anchor(), main.head())
    }

    pub fn range(&self) -> (usize, usize) {
        let (a, h) = self.selection();
        (a.min(h), a.max(h))
    }

    /// Applies a transaction; returns whether the text changed.
    pub fn apply(&mut self, transaction: Option<Transaction>) -> bool {
        let Some(transaction) = transaction else { return false };
        let changed = transaction.doc_changed();
        match self.vim.as_deref_mut() {
            Some(vim) => {
                vim.apply(&mut self.state, transaction);
            }
            None => {
                self.state.apply(transaction);
            }
        }
        self.moved = Instant::now();
        if self.plain && self.state.text().contains('\n') {
            let flat = self.state.text().replace('\n', " ");
            let caret = self.selection().1.min(flat.len());
            self.state = EditorState::new(&flat, editor_core::Config { auto_pair: false, live: false, ..editor_core::Config::default() })
                .with_selection(EditorSelection::single_cursor(caret));
        }
        changed
    }

    pub fn command(&mut self, command: EditorCommand) -> bool {
        let transaction = editor_core::run_command(&self.state, command, &editor_core::CommandContext::default());
        self.apply(transaction)
    }

    pub fn insert(&mut self, text: &str) -> bool {
        let transaction = editor_core::insert_text(&self.state, text);
        self.apply(transaction)
    }

    pub fn replace(&mut self, range: Range<usize>, text: &str) -> bool {
        let transaction = editor_core::insert_text_in_range(&self.state, range.start, range.end, text);
        self.apply(transaction)
    }

    pub fn paste(&mut self, text: &str) -> bool {
        let transaction = editor_core::paste(&self.state, text, None);
        self.apply(transaction)
    }

    pub fn compose(&mut self, range: Range<usize>, text: &str, selected: Option<(usize, usize)>, phase: CompositionPhase) -> bool {
        let transaction = editor_core::compose(&self.state, range.start, range.end, text, selected, phase);
        let changed = self.apply(transaction);
        self.marked = (!text.is_empty()).then(|| range.start..range.start + text.len());
        changed
    }

    pub fn set_selection(&mut self, anchor: usize, head: usize) {
        let len = self.state.text().len();
        let selection = EditorSelection::single(floor(self.state.text(), anchor.min(len)), floor(self.state.text(), head.min(len)));
        let transaction = self.state.select(selection);
        self.apply(Some(transaction));
    }

    // ---- Vim mode ----

    /// Follows the app's mode: an engine, in insert mode, while Vim mode is
    /// on; none for a one-line field (single-line fields stay insert-only,
    /// as in Zed and VSCodeVim).
    pub fn sync_vim(&mut self, on: bool) {
        match (on && !self.plain, self.vim.is_some()) {
            (true, false) => self.vim = Some(Box::new(crate::vim_mode::new_vim(&self.state, true))),
            (false, true) => self.vim = None,
            _ => {}
        }
    }

    /// Whether typed text goes in: always without Vim, and in insert mode.
    pub fn takes_text(&self) -> bool {
        crate::vim_mode::takes_text(self.vim.as_deref())
    }

    /// The mode, for verification runs.
    pub fn vim_mode(&self) -> Option<editor_core::vim::Mode> {
        self.vim.as_deref().map(|vim| vim.mode())
    }

    /// Normal mode's block: the grapheme under the cursor (`None` for the
    /// usual caret).
    pub fn vim_block(&self) -> Option<(usize, usize)> {
        let vim = self.vim.as_deref()?;
        if vim.cursor_shape() == editor_core::vim::CursorShape::Bar || vim.mode().is_visual() {
            return None;
        }
        let pos = vim.cursor(&self.state).min(self.text().len());
        let end = crate::vim_mode::grapheme_end(self.text(), pos);
        Some((pos, end.max(pos)))
    }

    /// A key in Vim mode, before the field's own keys: the engine's
    /// commands (with the app's registers and the clipboard), or the field's
    /// typing in insert mode.
    pub fn vim_key(&mut self, keystroke: &Keystroke, clipboard: &dyn Fn() -> Option<String>) -> VimField {
        let Some(vim) = self.vim.as_deref() else { return VimField::Own };
        let Some(key) = crate::vim_mode::key_of(keystroke) else { return VimField::Own };
        let gate = crate::vim_mode::Gate { composing: self.marked.is_some(), popup: false, enter_passes: false };
        if !crate::vim_mode::engine_sees(&key, vim.mode(), !vim.pending_keys().is_empty(), gate) {
            return VimField::Own;
        }
        let mut vim = self.vim.take().expect("vim");
        let host = crate::vim_mode::Host::new(clipboard, None);
        crate::vim_app::prepare(&mut vim);
        let outcome = vim.handle_key(&self.state, key, &host);
        crate::vim_app::settle(&vim);
        self.vim = Some(vim);
        let mut changed = false;
        for tr in outcome.transactions {
            changed |= tr.doc_changed();
            self.apply(Some(tr));
        }
        let clip = outcome.requests.into_iter().find_map(|r| match r {
            editor_core::vim::HostRequest::SetClipboard(text) => Some(text),
            _ => None,
        });
        self.moved = Instant::now();
        match outcome.pass {
            None => VimField::Taken { changed, clipboard: clip },
            Some(pass) if pass.to == editor_core::vim::PassTo::Editor => VimField::Own,
            // Escape with nothing pending, in normal mode: editing ends.
            Some(pass) if pass.keys.first().is_some_and(|k| k.code == editor_core::vim::KeyCode::Escape) => VimField::Finish,
            // The app's keys (the leader, ⌃W) don't reach a canvas's text;
            // nothing types in normal mode.
            Some(_) => VimField::Taken { changed, clipboard: clip },
        }
    }

    pub fn selected_text(&self) -> String {
        let (from, to) = self.range();
        self.state.text()[from..to].to_owned()
    }

    // UTF-16 offsets for the platform's input methods.
    pub fn to_utf16(&self, offset: usize) -> usize {
        self.state.text()[..floor(self.state.text(), offset)].encode_utf16().count()
    }
    pub fn from_utf16(&self, offset: usize) -> usize {
        let mut units = 0;
        for (i, c) in self.state.text().char_indices() {
            if units >= offset {
                return i;
            }
            units += c.len_utf16();
        }
        self.state.text().len()
    }
}

fn floor(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// What [`TextField::vim_key`] did with a key.
#[derive(Debug, PartialEq, Eq)]
pub enum VimField {
    /// The engine took it; the text changed, and a yank to copy.
    Taken { changed: bool, clipboard: Option<String> },
    /// The field's own (typing, ⌘ keys, an IME's).
    Own,
    /// Escape in normal mode: editing ends.
    Finish,
}

/// What a key does in the field, as the note editor binds it (`editor/view.rs`).
pub enum FieldKey {
    Command(EditorCommand),
    Finish,
    Copy,
    Cut,
    Paste,
}

pub fn field_key(keystroke: &Keystroke, plain: bool) -> Option<FieldKey> {
    use EditorCommand::*;
    let m = &keystroke.modifiers;
    let (cmd, shift, alt, ctrl) = (m.platform, m.shift, m.alt, m.control);
    let extend = shift;
    Some(FieldKey::Command(match keystroke.key.as_str() {
        "escape" => return Some(FieldKey::Finish),
        "enter" if cmd || plain => return Some(FieldKey::Finish),
        "enter" if shift => ShiftEnter,
        "enter" => Enter,
        "c" if cmd => return Some(FieldKey::Copy),
        "x" if cmd => return Some(FieldKey::Cut),
        "v" if cmd => return Some(FieldKey::Paste),
        "z" if cmd && shift => Redo,
        "z" if cmd => Undo,
        "y" if cmd => Redo,
        "a" if cmd => SelectAll,
        "a" if ctrl => LineStart { extend },
        "e" if ctrl => LineEnd { extend },
        "k" if ctrl => DeleteToLineEnd,
        "left" if cmd => Home { extend },
        "right" if cmd => End { extend },
        "left" if alt => GroupLeft { extend },
        "right" if alt => GroupRight { extend },
        "left" => CharLeft { extend },
        "right" => CharRight { extend },
        "up" if cmd => DocStart { extend },
        "down" if cmd => DocEnd { extend },
        "up" => LineUp { extend },
        "down" => LineDown { extend },
        "home" => Home { extend },
        "end" => End { extend },
        "backspace" if cmd => DeleteLineBoundaryBackward,
        "backspace" if alt => DeleteGroupBackward,
        "backspace" => Backspace,
        "delete" if alt => DeleteGroupForward,
        "delete" => Delete,
        "tab" if shift => ShiftTab,
        "tab" => Tab,
        "]" if cmd => IndentMore,
        "[" if cmd => IndentLess,
        _ => return None,
    }))
}

#[cfg(test)]
mod vim_tests {
    use super::{TextField, VimField};
    use gpui_kit::Keystroke;

    fn key(field: &mut TextField, k: &str) -> VimField {
        let stroke = Keystroke::parse(k).unwrap();
        let result = field.vim_key(&stroke, &|| None);
        // A key the engine passed to the field types, as the platform would.
        if result == VimField::Own && stroke.key.chars().count() == 1 && !stroke.modifiers.platform && !stroke.modifiers.control {
            field.insert(&stroke.key);
        }
        result
    }

    #[test]
    fn a_canvas_text_field_has_vims_normal_mode() {
        let mut field = TextField::new("shape".into(), "hello world", Some(11), false, true);
        field.sync_vim(true);
        // Editing starts in insert mode: letters type.
        assert_eq!(field.vim_mode(), Some(editor_core::vim::Mode::Insert));
        key(&mut field, "x");
        assert_eq!(field.text(), "hello worldx");
        // Escape: normal mode, a block cursor, and no typing.
        assert!(matches!(key(&mut field, "escape"), VimField::Taken { .. }));
        assert_eq!(field.vim_mode(), Some(editor_core::vim::Mode::Normal));
        assert!(!field.takes_text() && field.vim_block().is_some());
        for k in ["0", "d", "w"] {
            key(&mut field, k);
        }
        assert_eq!(field.text(), "worldx");
        key(&mut field, "u");
        assert_eq!(field.text(), "hello worldx");
        // A second Escape ends the editing.
        assert_eq!(key(&mut field, "escape"), VimField::Finish);
        // One-line fields (a frame's name) stay insert-only.
        let mut name = TextField::new("frame".into(), "Frame", None, true, false);
        name.sync_vim(true);
        assert!(name.vim.is_none() && name.takes_text());
        // Vim mode off: nothing runs.
        field.sync_vim(false);
        assert!(field.vim.is_none() && field.takes_text());
    }
}
