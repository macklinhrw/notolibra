//! The Markdown text field for drawing text (`DrawingTextField.tsx`): the
//! note editor's document model and commands (`editor_core`: list
//! continuation and indenting, Markdown pairing, undo) over the shape's text,
//! laid out and painted by the canvas's own renderer with the caret's lines
//! showing their source (`drawing::field`), so text stays in place when
//! editing starts and ends. Escape or ⌘Enter finishes.

use editor_core::{CompositionPhase, EditorCommand, EditorSelection, EditorState, Transaction};
use gpui_kit::Keystroke;
use std::ops::Range;
use std::time::Instant;

pub struct TextField {
    /// The shape whose text this edits.
    pub id: String,
    pub state: EditorState,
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
        Self { id, state, marked: None, moved: Instant::now(), anchor: None, plain }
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
        self.state.apply(transaction);
        self.moved = Instant::now();
        if self.plain && self.state.text().contains('\n') {
            let flat = self.state.text().replace('\n', " ");
            let caret = self.selection().1.min(flat.len());
            self.state = EditorState::new(&flat, editor_core::Config { auto_pair: false, live: false, ..editor_core::Config::default() }).with_selection(EditorSelection::single_cursor(caret));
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
        self.state.apply(transaction);
        self.moved = Instant::now();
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
