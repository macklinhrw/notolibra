//! The Code applet's editor (`src/code/editor/editor.ts`, `commands.ts`):
//! one view of one [`CodeDocument`]. Typing, keys and clicks become edits
//! and selections through `editor_core` (the buffer, multi-cursor
//! selections, undo, search) and the Electron editor's rules
//! (`code_model`: pairs, indentation, comments, line moves); completion,
//! hover, signature help, go to definition and formatting come from the
//! document's language server.
//!
//! Each editor has its own selections and undo history; edits from other
//! panes on the same file arrive outside its history. Drawing is
//! [`super::element::CodeElement`]'s: only the rows on screen, positioned by
//! monospace arithmetic (column × character width), as the Electron view is.

use super::document::{CodeDocument, DocumentEvent};
use super::service;
use code_lsp::{Bias, Patch, Status, Trigger};
use code_model::{Edit, Plan, Selection, Text as _};
use editor_core::{ChangeSpec, EditorSelection, EditorState, Transaction};
use gpui_kit::*;
use ropey::Rope;
use std::ops::Range;
use std::time::Duration;

pub(super) const CONTEXT: &str = "CodeEditor";

actions!(
    code_editor,
    [
        Left, Right, Up, Down, WordLeft, WordRight, PageUp, PageDown, LineStart, LineEnd, DocumentStart, DocumentEnd,
        SelectLeft, SelectRight, SelectUp, SelectDown, SelectWordLeft, SelectWordRight, SelectPageUp, SelectPageDown,
        SelectLineStart, SelectLineEnd, SelectDocumentStart, SelectDocumentEnd, SelectAll, DeleteLeft, DeleteWordLeft,
        DeleteRight, Newline, Tab, Outdent, Undo, Redo, AddCursorAbove, AddCursorBelow, AddNextOccurrence, SingleCursor,
        Save, GoToDefinition, ToggleLineComment, MoveLinesUp, MoveLinesDown, CopyLinesUp, CopyLinesDown, DeleteLines,
        InsertLineBelow, Find, Replace, FindNext, FindPrevious, FormatDocument, TriggerCompletion, TriggerSignatureHelp,
        Copy, Cut, Paste
    ]
);

/// `EDITOR_COMMANDS`' keys, as gpui spells them.
pub fn init(cx: &mut App) {
    let c = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("left", Left, c),
        KeyBinding::new("right", Right, c),
        KeyBinding::new("up", Up, c),
        KeyBinding::new("down", Down, c),
        KeyBinding::new("alt-left", WordLeft, c),
        KeyBinding::new("alt-right", WordRight, c),
        KeyBinding::new("pageup", PageUp, c),
        KeyBinding::new("pagedown", PageDown, c),
        KeyBinding::new("home", LineStart, c),
        KeyBinding::new("cmd-left", LineStart, c),
        KeyBinding::new("end", LineEnd, c),
        KeyBinding::new("cmd-right", LineEnd, c),
        KeyBinding::new("cmd-home", DocumentStart, c),
        KeyBinding::new("cmd-up", DocumentStart, c),
        KeyBinding::new("cmd-end", DocumentEnd, c),
        KeyBinding::new("cmd-down", DocumentEnd, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new("shift-up", SelectUp, c),
        KeyBinding::new("shift-down", SelectDown, c),
        KeyBinding::new("alt-shift-left", SelectWordLeft, c),
        KeyBinding::new("alt-shift-right", SelectWordRight, c),
        KeyBinding::new("shift-pageup", SelectPageUp, c),
        KeyBinding::new("shift-pagedown", SelectPageDown, c),
        KeyBinding::new("shift-home", SelectLineStart, c),
        KeyBinding::new("cmd-shift-left", SelectLineStart, c),
        KeyBinding::new("shift-end", SelectLineEnd, c),
        KeyBinding::new("cmd-shift-right", SelectLineEnd, c),
        KeyBinding::new("cmd-shift-home", SelectDocumentStart, c),
        KeyBinding::new("cmd-shift-up", SelectDocumentStart, c),
        KeyBinding::new("cmd-shift-end", SelectDocumentEnd, c),
        KeyBinding::new("cmd-shift-down", SelectDocumentEnd, c),
        KeyBinding::new("cmd-a", SelectAll, c),
        KeyBinding::new("backspace", DeleteLeft, c),
        KeyBinding::new("shift-backspace", DeleteLeft, c),
        KeyBinding::new("alt-backspace", DeleteWordLeft, c),
        KeyBinding::new("delete", DeleteRight, c),
        KeyBinding::new("enter", Newline, c),
        KeyBinding::new("tab", Tab, c),
        KeyBinding::new("shift-tab", Outdent, c),
        KeyBinding::new("cmd-z", Undo, c),
        KeyBinding::new("cmd-shift-z", Redo, c),
        KeyBinding::new("cmd-y", Redo, c),
        KeyBinding::new("cmd-alt-up", AddCursorAbove, c),
        KeyBinding::new("cmd-alt-down", AddCursorBelow, c),
        KeyBinding::new("cmd-d", AddNextOccurrence, c),
        KeyBinding::new("escape", SingleCursor, c),
        KeyBinding::new("cmd-s", Save, c),
        KeyBinding::new("f12", GoToDefinition, c),
        KeyBinding::new("cmd-/", ToggleLineComment, c),
        KeyBinding::new("alt-up", MoveLinesUp, c),
        KeyBinding::new("alt-down", MoveLinesDown, c),
        KeyBinding::new("alt-shift-up", CopyLinesUp, c),
        KeyBinding::new("alt-shift-down", CopyLinesDown, c),
        KeyBinding::new("cmd-shift-k", DeleteLines, c),
        KeyBinding::new("cmd-enter", InsertLineBelow, c),
        KeyBinding::new("cmd-f", Find, c),
        KeyBinding::new("cmd-alt-f", Replace, c),
        KeyBinding::new("f3", FindNext, c),
        KeyBinding::new("cmd-g", FindNext, c),
        KeyBinding::new("shift-f3", FindPrevious, c),
        KeyBinding::new("cmd-shift-g", FindPrevious, c),
        KeyBinding::new("alt-shift-f", FormatDocument, c),
        KeyBinding::new("ctrl-space", TriggerCompletion, c),
        KeyBinding::new("ctrl-shift-space", TriggerSignatureHelp, c),
        KeyBinding::new("cmd-c", Copy, c),
        KeyBinding::new("cmd-x", Cut, c),
        KeyBinding::new("cmd-v", Paste, c),
    ]);
    super::find::init(cx);
}

/// What an editor asks of its pane.
pub enum EditorEvent {
    /// The selections changed (the status bar's position).
    Selection,
    /// Go to a definition in another vault file (`openLocation`): its path,
    /// line and character (UTF-16, as the server gave it).
    OpenLocation { path: String, line: usize, character: usize },
    /// A message for the workspace's status line.
    Notice(String),
    /// The pane was used (a click or a key keeps a preview tab).
    Used,
}

impl EventEmitter<EditorEvent> for CodeEditor {}

/// One selection's part of an edit (`Change` in editor.ts): offsets before
/// it, and where the cursor (and the anchor) go, counted from the start of
/// the new text.
pub(super) struct Change {
    pub start: usize,
    pub end: usize,
    pub text: String,
    pub cursor: Option<usize>,
    pub anchor: Option<usize>,
}

/// Mouse selection: what a double or triple click extends by.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Unit {
    Char,
    Word,
    Line,
}

pub(super) struct Drag {
    pub unit: Unit,
    /// The first word or line, for word and line drags.
    pub first: Range<usize>,
    /// Selections kept beside the dragged one (⌥-click).
    pub others: Vec<Selection>,
    pub tail: usize,
}

/// The editor's font: what the Electron applet's `--code-font` (SF Mono, else
/// Menlo) draws in Chromium, Menlo ([`super::MONO`]), 13 px on 20 px rows.
#[derive(Clone, Copy, Debug)]
pub struct Metrics {
    pub font_size: Pixels,
    pub line_height: Pixels,
    pub char_width: Pixels,
}

/// `.gutter`'s width and `.content`'s inset.
pub const GUTTER: f32 = 56.;
pub const CONTENT_LEFT: f32 = 6.;

pub struct CodeEditor {
    pub(super) document: Entity<CodeDocument>,
    pub(super) state: EditorState,
    pub(super) focus_handle: FocusHandle,
    pub(super) scroll: Point<Pixels>,
    pub(super) metrics: Option<Metrics>,
    /// The element's bounds at the last paint.
    pub(super) bounds: Bounds<Pixels>,
    /// The widest row drawn so far, in columns (`widest`).
    pub(super) widest: usize,
    pub(super) cursor_visible: bool,
    blink_epoch: u64,
    _blink: Option<Task<()>>,
    pub(super) drag: Option<Drag>,
    pub(super) marked: Option<Range<usize>>,
    pub(super) autoscroll: bool,
    pub(super) hover: super::popups::Hover,
    pub(super) completion: super::popups::Completion,
    pub(super) signature: super::popups::Signature,
    pub(super) snippet: Option<super::popups::SnippetSession>,
    pub(super) find: super::find::FindState,
    brackets: (u64, usize, Option<(usize, usize)>),
    /// A plain editor ([`CodeEditor::plain`]): no colours, problems,
    /// completion, hover or other language features, whatever its document
    /// runs for the Code panes sharing it.
    pub(super) plain: bool,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for CodeEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// `indentUnit`.
fn unit(indent: code_model::IndentConfig) -> String {
    code_model::indent_unit(indent)
}

fn config(document: &CodeDocument) -> editor_core::Config {
    editor_core::Config {
        read_only: false,
        auto_pair: false,
        live: false,
        history: true,
        history_config: editor_core::HistoryConfig::default(),
        tab_size: document.indent.size.max(1),
        indent_unit: unit(document.indent),
    }
}

/// `/[\w$]/`: what completion counts as part of a word.
pub(super) fn is_word(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '$'
}

impl CodeEditor {
    pub fn new(document: Entity<CodeDocument>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (text, config) = {
            let doc = document.read(cx);
            (doc.text().to_string(), config(doc))
        };
        let state = EditorState::new(&text, config);
        let subscriptions = vec![
            cx.subscribe(&document, |this, _, event: &DocumentEvent, cx| this.document_event(event, cx)),
            cx.on_focus_out(&cx.focus_handle(), window, |this, _, _, cx| {
                // `focusout` closes completion and signature help.
                this.completion.close();
                this.signature.close();
                cx.notify();
            }),
        ];
        let focus_handle = cx.focus_handle();
        let mut this = CodeEditor {
            document,
            state,
            focus_handle,
            scroll: point(px(0.), px(0.)),
            metrics: None,
            bounds: Bounds::default(),
            widest: 0,
            cursor_visible: true,
            blink_epoch: 0,
            _blink: None,
            drag: None,
            marked: None,
            autoscroll: false,
            hover: Default::default(),
            completion: Default::default(),
            signature: Default::default(),
            snippet: None,
            find: Default::default(),
            brackets: (u64::MAX, 0, None),
            plain: false,
            _subscriptions: subscriptions,
        };
        // `on_focus_out` needs the editor's own handle.
        this._subscriptions.pop();
        let handle = this.focus_handle.clone();
        this._subscriptions.push(cx.on_blur(&handle, window, |this, _, cx| {
            this.completion.close();
            this.signature.close();
            cx.notify();
        }));
        this
    }

    /// A plain text editor on `document` (a Learn code question's): the
    /// Code applet's editing, in monospace with line numbers, but no syntax
    /// colours, problems, completion, hover or other language features.
    /// Its document can be shared with Code panes, which show them.
    pub fn plain(document: Entity<CodeDocument>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut editor = Self::new(document, window, cx);
        editor.plain = true;
        editor
    }

    pub fn is_plain(&self) -> bool {
        self.plain
    }

    pub fn document(&self) -> &Entity<CodeDocument> {
        &self.document
    }

    pub fn rope(&self) -> &Rope {
        self.state.doc().rope()
    }

    pub fn language(&self, cx: &App) -> &'static code_model::CodeLanguage {
        self.document.read(cx).language
    }

    pub(super) fn indent(&self, cx: &App) -> code_model::IndentConfig {
        self.document.read(cx).indent
    }

    pub(super) fn tab_size(&self, cx: &App) -> usize {
        self.indent(cx).size.max(1)
    }

    /// Every selection, in document order.
    pub fn selections(&self) -> Vec<Selection> {
        self.state
            .selection()
            .ranges()
            .iter()
            .map(|r| Selection { tail: r.anchor(), head: r.head(), goal: r.goal_column.map(|g| g as usize) })
            .collect()
    }

    /// The selection typing and scrolling follow (the newest one).
    pub fn primary(&self) -> Selection {
        let main = self.state.selection().main();
        Selection { tail: main.anchor(), head: main.head(), goal: main.goal_column.map(|g| g as usize) }
    }

    /// Line and column (1-based) of the primary cursor, and the characters
    /// selected, for the status bar.
    pub fn position(&self) -> (usize, usize, usize) {
        let rope = self.rope();
        let head = self.primary().head.min(rope.len_bytes());
        let row = rope.byte_to_line(head);
        let column = rope.byte_slice(rope.line_to_byte(row)..head).len_chars();
        let selected = self.selections().iter().map(|s| rope.byte_slice(s.start()..s.end()).len_chars()).sum();
        (row + 1, column + 1, selected)
    }

    // Selections and edits.

    /// Replaces the selections; the last becomes the primary.
    pub(super) fn set_selections(&mut self, selections: Vec<Selection>, reveal: bool, cx: &mut Context<Self>) {
        if selections.is_empty() {
            return;
        }
        let len = self.rope().len_bytes();
        let ranges: Vec<_> = selections
            .iter()
            .map(|s| EditorSelection::range(s.tail.min(len), s.head.min(len)).with_goal_column(s.goal.map(|g| g as f32)))
            .collect();
        let main = ranges.len() - 1;
        let selection = EditorSelection::create(ranges, main);
        self.state.apply(self.state.select(selection));
        self.after_selection(reveal, cx);
    }

    fn after_selection(&mut self, reveal: bool, cx: &mut Context<Self>) {
        if reveal {
            self.autoscroll = true;
        }
        self.pause_blink(cx);
        self.completion.cursor_moved();
        if self.signature.active {
            self.schedule_signature(Duration::from_millis(40), cx);
        }
        cx.emit(EditorEvent::Selection);
        cx.notify();
    }

    /// Applies a transaction and tells the document (and through it the
    /// language server, colours, autosave and other panes).
    fn dispatch(&mut self, tr: Transaction, cx: &mut Context<Self>) {
        let applied = self.state.apply(tr);
        if !applied.doc_changed() {
            self.after_selection(true, cx);
            return;
        }
        let mut patches = Vec::new();
        let mut edits = Vec::new();
        applied.changes.iter_changes(
            |_, from_a, to_a, from_b, _, text| {
                patches.push(Patch { start: from_b, end: from_b + (to_a - from_a), text: text.to_owned() });
                edits.push(text_crdt::Edit { start: from_a, end: to_a, text: text.to_owned() });
            },
            false,
        );
        if let Some(session) = self.snippet.as_mut() {
            session.map(&patches);
        }
        self.find.text_changed();
        let id = cx.entity_id();
        let step = crate::text_files::StepEdit { edits, step: applied.history_step.clone() };
        self.document.update(cx, |document, cx| document.apply(patches, step, Some(id), cx));
        self.after_selection(true, cx);
        cx.emit(EditorEvent::Used);
    }

    /// Applies edits (ascending, in offsets before them) and the selections
    /// after them, as one step.
    pub(super) fn commit(&mut self, edits: Vec<Edit>, selections: Vec<Selection>, isolate: bool, cx: &mut Context<Self>) {
        let len = self.rope().len_bytes();
        let specs: Vec<ChangeSpec> = edits.iter().map(|e| ChangeSpec::replace(e.start.min(len), e.end.min(len), e.text.clone())).collect();
        let changes = self.state.changes(specs);
        let new_len = changes.new_len();
        let ranges: Vec<_> = selections
            .iter()
            .map(|s| EditorSelection::range(s.tail.min(new_len), s.head.min(new_len)).with_goal_column(s.goal.map(|g| g as f32)))
            .collect();
        let mut tr = Transaction::new(changes);
        if !ranges.is_empty() {
            let main = ranges.len() - 1;
            tr = tr.with_selection(EditorSelection::create(ranges, main));
        }
        if isolate {
            tr = tr.isolate(editor_core::Isolate::Full);
        }
        self.dispatch(tr, cx);
    }

    /// `applyPlan`: a pure rule's result as one undo step.
    pub(super) fn apply_plan(&mut self, plan: Option<Plan>, cx: &mut Context<Self>) {
        let Some(plan) = plan else { return };
        let mut edits = plan.edits;
        edits.sort_by_key(|e| (e.start, e.end));
        self.commit(edits, plan.selections, true, cx);
    }

    /// `replace`: one change per selection, applied together. Changes are
    /// in offsets before the edit; the new cursors are worked out after it.
    pub(super) fn replace_each(&mut self, mut change: impl FnMut(&Self, &Selection) -> Option<Change>, cx: &mut Context<Self>) {
        let len = self.rope().len_bytes();
        let mut changes: Vec<Change> = Vec::new();
        for s in self.selections() {
            let c = change(self, &s).unwrap_or(Change { start: s.head, end: s.head, text: String::new(), cursor: Some(0), anchor: None });
            let (start, end) = (c.start.min(len), c.end.min(len).max(c.start.min(len)));
            if changes.last().is_some_and(|last| start < last.end) {
                continue;
            }
            changes.push(Change { start, end, ..c });
        }
        let mut shift: isize = 0;
        let mut selections = Vec::new();
        for c in &changes {
            let base = (c.start as isize + shift) as usize;
            let cursor = c.cursor.unwrap_or(c.text.len());
            selections.push(match c.anchor {
                Some(anchor) => Selection::new(base + anchor, base + cursor),
                None => Selection::cursor(base + cursor),
            });
            shift += c.text.len() as isize - (c.end - c.start) as isize;
        }
        let edits = changes.into_iter().map(|c| Edit { start: c.start, end: c.end, text: c.text }).collect();
        self.commit(edits, selections, false, cx);
    }

    /// Replaces each selection with `text`.
    pub(super) fn type_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = editor_core::normalize_line_breaks(text).into_owned();
        self.replace_each(|_, s| Some(Change { start: s.start(), end: s.end(), text: text.clone(), cursor: None, anchor: None }), cx);
    }

    /// Edits from another pane on this file, or a reload: into the text
    /// outside this editor's undo history, selections carried along.
    fn document_event(&mut self, event: &DocumentEvent, cx: &mut Context<Self>) {
        match event {
            DocumentEvent::Changed { patches, from } => {
                if *from == Some(cx.entity_id()) {
                    return;
                }
                for patch in patches {
                    let len = self.rope().len_bytes();
                    let changes = self.state.changes([ChangeSpec::replace(patch.start.min(len), patch.end.min(len), patch.text.clone())]);
                    self.state.apply(Transaction::new(changes).add_to_history(false).unfiltered());
                }
                if let Some(session) = self.snippet.as_mut() {
                    session.map(patches);
                }
                self.find.text_changed();
                cx.notify();
            }
            DocumentEvent::Status | DocumentEvent::Highlighted => cx.notify(),
        }
    }

    // Movement.

    /// Moves every cursor (with `extend`, only each head). `to` gets the
    /// head and the selection and gives the new head and goal column.
    fn move_by(&mut self, extend: bool, to: impl Fn(&Self, usize, &Selection) -> (usize, Option<usize>), cx: &mut Context<Self>) {
        let moved = self
            .selections()
            .iter()
            .map(|s| {
                let (offset, goal) = to(self, s.head, s);
                if extend { Selection { tail: s.tail, head: offset, goal } } else { Selection { tail: offset, head: offset, goal } }
            })
            .collect();
        self.set_selections(moved, true, cx);
    }

    fn page_rows(&self) -> isize {
        let line_height = self.metrics.map_or(px(20.), |m| m.line_height);
        ((f32::from(self.bounds.size.height) / f32::from(line_height)).floor() as isize - 1).max(1)
    }

    fn vertical(&self, rows: isize, head: usize, s: &Selection, cx: &App) -> (usize, Option<usize>) {
        let (offset, goal) = code_model::movement::vertical(self.rope(), head, s.goal, rows, self.tab_size(cx));
        (offset, Some(goal))
    }

    pub(super) fn run_motion(&mut self, motion: Motion, extend: bool, cx: &mut Context<Self>) {
        if self.completion_key(motion_command(motion), cx) {
            return;
        }
        let tab = self.tab_size(cx);
        let page = self.page_rows();
        let rope = self.rope().clone();
        use code_model::movement as m;
        match motion {
            Motion::Left => self.move_by(extend, |_, head, s| (if !extend && !s.is_empty() { s.start() } else { m::char_left(&rope, head) }, None), cx),
            Motion::Right => self.move_by(extend, |_, head, s| (if !extend && !s.is_empty() { s.end() } else { m::char_right(&rope, head) }, None), cx),
            Motion::WordLeft => self.move_by(extend, |_, head, _| (m::word_left(&rope, head), None), cx),
            Motion::WordRight => self.move_by(extend, |_, head, _| (m::word_right(&rope, head), None), cx),
            Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown => {
                let rows = match motion {
                    Motion::Up => -1,
                    Motion::Down => 1,
                    Motion::PageUp => -page,
                    _ => page,
                };
                self.move_by(extend, |_, head, s| {
                    let (offset, goal) = m::vertical(&rope, head, s.goal, rows, tab);
                    (offset, Some(goal))
                }, cx)
            }
            Motion::LineStart => self.move_by(extend, |_, head, _| (m::line_home(&rope, head), None), cx),
            Motion::LineEnd => self.move_by(extend, |_, head, _| (m::line_end(&rope, head), None), cx),
            Motion::DocumentStart => self.move_by(extend, |_, _, _| (0, None), cx),
            Motion::DocumentEnd => self.move_by(extend, |_, _, _| (rope.len_bytes(), None), cx),
        }
        let _ = Self::vertical;
    }

    // Typing.

    /// What a typed character sees around a selection (`typingContext`).
    fn typing_context(&self, s: &Selection) -> (String, String, String) {
        let rope = self.rope();
        let (start, end) = (s.start(), s.end());
        let from = rope.line_to_byte(rope.byte_to_line(start.saturating_sub(4000)));
        let before = rope.byte_slice(from..start).to_string();
        let selected = if end - start < 10_000 { rope.byte_slice(start..end).to_string() } else { String::new() };
        let row = rope.byte_to_line(end);
        let line_end = code_model::Text::line_end(rope, row);
        let after = rope.byte_slice(end..line_end).to_string();
        (before, selected, after)
    }

    /// `typeChar`: closing pairs, typing over a closer, wrapping selections,
    /// then completion and signature help.
    pub(super) fn type_char(&mut self, ch: char, cx: &mut Context<Self>) {
        let language = self.language(cx).id;
        let changes: Vec<Option<code_model::TypedChange>> = self
            .selections()
            .iter()
            .map(|s| {
                let (before, selected, after) = self.typing_context(s);
                code_model::typed_change(&code_model::TypingContext { language, before: &before, selected: &selected, after: &after }, ch)
            })
            .collect();
        if !changes.is_empty() && changes.iter().all(|c| c.as_ref().is_some_and(|c| c.skip)) {
            let rope = self.rope().clone();
            self.move_by(false, |_, head, _| (code_model::movement::char_right(&rope, head), None), cx);
        } else {
            let mut index = 0;
            self.replace_each(
                |_, s| {
                    let c = changes.get(index).cloned().flatten();
                    index += 1;
                    let text = ch.to_string();
                    Some(match c {
                        None => Change { start: s.start(), end: s.end(), text, cursor: None, anchor: None },
                        // Typing over a closer where the others don't: still type something harmless.
                        Some(c) if c.skip => Change { start: s.head, end: s.head + ch.len_utf8(), text, cursor: None, anchor: None },
                        Some(c) => Change {
                            start: s.start() - c.delete_before,
                            end: s.end() + c.delete_after,
                            text: c.text,
                            cursor: Some(c.cursor),
                            anchor: c.select,
                        },
                    })
                },
                cx,
            );
        }
        self.typed_hooks(ch, cx);
    }

    /// Completion and signature help react to what was typed.
    pub(super) fn typed_hooks(&mut self, ch: char, cx: &mut Context<Self>) {
        let (completion, signature) = if is_word(ch) { (Vec::new(), Vec::new()) } else { self.triggers(cx) };
        self.completion_typed(ch, &completion, cx);
        if signature.iter().any(|t| t.chars().next() == Some(ch)) {
            self.open_signature(cx);
        }
    }

    /// The server's trigger characters for this document.
    fn triggers(&self, cx: &App) -> (Vec<String>, Vec<String>) {
        if self.plain {
            return Default::default();
        }
        let document = self.document.read(cx);
        document.languages().map(|l| l.triggers(&document.path)).unwrap_or_default()
    }

    pub(super) fn delete_left(&mut self, word: bool, cx: &mut Context<Self>) {
        let language = self.language(cx).id;
        let indent = self.indent(cx);
        let rope = self.rope().clone();
        self.replace_each(
            |_, s| {
                if !s.is_empty() {
                    return Some(Change { start: s.start(), end: s.end(), text: String::new(), cursor: None, anchor: None });
                }
                if !word {
                    let (row, column) = rope.point_at(s.head);
                    let line = code_model::Text::line(&rope, row);
                    // An empty pair goes together; leading spaces go a level at a time.
                    if code_model::inside_empty_pair(language, &line[..column], &line[column..]) {
                        let before = line[..column].chars().next_back().map_or(1, char::len_utf8);
                        let after = line[column..].chars().next().map_or(1, char::len_utf8);
                        return Some(Change { start: s.head - before, end: s.head + after, text: String::new(), cursor: None, anchor: None });
                    }
                    let spaces = code_model::backspace_indent(&line[..column], indent);
                    if spaces > 0 {
                        return Some(Change { start: s.head - spaces, end: s.head, text: String::new(), cursor: None, anchor: None });
                    }
                }
                let start = if word { code_model::movement::word_left(&rope, s.head) } else { code_model::movement::char_left(&rope, s.head) };
                Some(Change { start, end: s.head, text: String::new(), cursor: None, anchor: None })
            },
            cx,
        );
    }

    fn delete_right(&mut self, cx: &mut Context<Self>) {
        let rope = self.rope().clone();
        self.replace_each(
            |_, s| {
                if !s.is_empty() {
                    return Some(Change { start: s.start(), end: s.end(), text: String::new(), cursor: None, anchor: None });
                }
                Some(Change { start: s.head, end: code_model::movement::char_right(&rope, s.head), text: String::new(), cursor: None, anchor: None })
            },
            cx,
        );
    }

    /// The text of a selection's line before it starts and after it ends.
    fn line_around(&self, s: &Selection) -> (String, String) {
        let rope = self.rope();
        let (start_row, start_column) = rope.point_at(s.start());
        let (end_row, end_column) = rope.point_at(s.end());
        let first = code_model::Text::line(rope, start_row);
        let last = code_model::Text::line(rope, end_row);
        (first[..start_column].to_owned(), last[end_column..].to_owned())
    }

    /// A new line keeps the indentation and adds a level where the language
    /// opens a block.
    pub(super) fn newline(&mut self, cx: &mut Context<Self>) {
        let language = self.language(cx);
        let indent = self.indent(cx);
        self.replace_each(
            |this, s| {
                let (before, after) = this.line_around(s);
                let enter = code_model::enter_text(&code_model::EnterContext { language: language.id, before: &before, after: &after, indent, indent_after: language.indent_after_regex() });
                Some(Change { start: s.start(), end: s.end(), text: enter.text, cursor: Some(enter.cursor), anchor: None })
            },
            cx,
        );
    }

    /// Tab indents the selected lines; with a cursor it goes to the next tab stop.
    fn tab(&mut self, cx: &mut Context<Self>) {
        if self.snippet_next(cx) {
            return;
        }
        let indent = self.indent(cx);
        let tab = self.tab_size(cx);
        let rope = self.rope().clone();
        if self.selections().iter().any(|s| rope.byte_to_line(s.tail) != rope.byte_to_line(s.head)) {
            let plan = code_model::indent_lines(&rope, &self.selections(), indent);
            self.apply_plan(Some(plan), cx);
            return;
        }
        self.replace_each(
            |_, s| {
                let (row, column) = rope.point_at(s.start());
                let line = code_model::Text::line(&rope, row);
                let display = code_model::movement::display_column(&line, column, tab);
                Some(Change { start: s.start(), end: s.end(), text: code_model::tab_text(indent, display), cursor: None, anchor: None })
            },
            cx,
        );
    }

    fn add_cursor(&mut self, rows: isize, cx: &mut Context<Self>) {
        let primary = self.primary();
        let (offset, goal) = code_model::movement::vertical(self.rope(), primary.head, primary.goal, rows, self.tab_size(cx));
        let mut selections = self.selections();
        // The newest last, so it is the primary.
        selections.retain(|s| *s != primary);
        selections.push(primary);
        selections.push(Selection { tail: offset, head: offset, goal: Some(goal) });
        self.set_selections(selections, true, cx);
    }

    /// Selects the word at the cursor; then each press adds the next place
    /// that text appears.
    fn add_next_occurrence(&mut self, cx: &mut Context<Self>) {
        let primary = self.primary();
        let mut others = self.selections();
        others.retain(|s| *s != primary);
        if primary.is_empty() {
            let word = code_model::movement::word_at(self.rope(), primary.head);
            others.push(Selection::new(word.start, word.end));
            self.set_selections(others, true, cx);
            return;
        }
        let text = self.rope().to_string();
        let needle = &text[primary.start()..primary.end()];
        let after = self.selections().iter().map(Selection::end).max().unwrap_or(0);
        let found = text[after..].find(needle).map(|at| at + after).or_else(|| text.find(needle));
        let Some(found) = found else { return };
        let mut selections = self.selections();
        selections.retain(|s| *s != primary);
        selections.push(primary);
        selections.push(Selection::new(found, found + needle.len()));
        self.set_selections(selections, true, cx);
    }

    /// Back to one cursor; false when there's only one, so Escape can mean
    /// something else.
    fn single_cursor(&mut self, cx: &mut Context<Self>) -> bool {
        let selections = self.selections();
        if selections.len() == 1 && selections[0].is_empty() {
            return false;
        }
        let head = self.primary().head;
        self.set_selections(vec![Selection::cursor(head)], true, cx);
        true
    }

    fn undo(&mut self, redo: bool, cx: &mut Context<Self>) {
        let tr = if redo { editor_core::redo(&self.state) } else { editor_core::undo(&self.state) };
        if let Some(tr) = tr {
            self.dispatch(tr, cx);
        }
    }

    /// Puts the cursor at a line and character (UTF-16, as servers and
    /// templates give them) and scrolls it into view.
    pub fn reveal_position(&mut self, line: usize, character: usize, cx: &mut Context<Self>) {
        let offset = code_lsp::service::offset_in(self.rope(), line, character);
        self.set_selections(vec![Selection::cursor(offset)], true, cx);
    }

    // Clipboard.

    fn selected_text(&self) -> String {
        let rope = self.rope();
        self.selections().iter().filter(|s| !s.is_empty()).map(|s| rope.byte_slice(s.start()..s.end()).to_string()).collect::<Vec<_>>().join("\n")
    }

    fn copy(&mut self, cut: bool, cx: &mut Context<Self>) {
        let text = self.selected_text();
        if text.is_empty() {
            return;
        }
        service::copy(text, cx);
        if cut {
            self.type_text("", cx);
        }
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(text) = service::paste_text(cx) else { return };
        let text = editor_core::normalize_line_breaks(&text).into_owned();
        // Copied with several cursors, pasted with as many: each gets its own line.
        let lines: Vec<&str> = text.split('\n').collect();
        if self.selections().len() > 1 && lines.len() == self.selections().len() {
            let lines: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
            let mut index = 0;
            self.replace_each(
                |_, s| {
                    let text = lines[index].clone();
                    index += 1;
                    Some(Change { start: s.start(), end: s.end(), text, cursor: None, anchor: None })
                },
                cx,
            );
        } else {
            self.type_text(&text, cx);
        }
    }

    // Language features.

    pub(super) fn go_to_definition(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.plain {
            return;
        }
        let (languages, path, vault, version) = {
            let document = self.document.read(cx);
            (document.languages().cloned(), document.path.clone(), document.vault.clone(), document.version())
        };
        let Some(languages) = languages else { return };
        let answer = languages.definition(&path, offset);
        cx.spawn(async move |this, cx| {
            let Some(location) = answer.await else { return };
            let _ = this.update(cx, |this, cx| {
                let _ = version;
                let relative = location.absolute.strip_prefix(&vault).ok().map(|p| p.to_string_lossy().replace('\\', "/"));
                match relative {
                    Some(relative) if relative == path => this.reveal_position(location.line, location.character, cx),
                    Some(relative) => cx.emit(EditorEvent::OpenLocation { path: relative, line: location.line, character: location.character }),
                    None => cx.emit(EditorEvent::Notice(format!("The definition is outside the vault: {}:{}", location.absolute.display(), location.line + 1))),
                }
            });
        })
        .detach();
    }

    /// Formats the whole document with the language server; the changed
    /// lines are edited, as one undo step.
    fn format(&mut self, cx: &mut Context<Self>) {
        if self.plain {
            return;
        }
        let (languages, path, indent) = {
            let document = self.document.read(cx);
            (document.languages().cloned(), document.path.clone(), document.indent)
        };
        let Some(languages) = languages else { return };
        let answer = languages.format(&path, indent.size, !indent.tabs);
        cx.spawn(async move |this, cx| {
            let edits = answer.await;
            let _ = this.update(cx, |this, cx| {
                let Some(patches) = this.document.read(cx).since(edits.version) else { return };
                let rope = this.rope().clone();
                let mut changes: Vec<Edit> = edits
                    .value
                    .iter()
                    .flat_map(|edit| {
                        let start = code_lsp::map_offset(edit.start, &patches, Bias::Left).min(rope.len_bytes());
                        let end = code_lsp::map_offset(edit.end, &patches, Bias::Right).min(rope.len_bytes()).max(start);
                        code_model::minimal_edits(&rope.byte_slice(start..end).to_string(), &edit.text, start)
                    })
                    .collect();
                changes = code_model::tidy_edits(&changes);
                if changes.is_empty() {
                    return;
                }
                let selections = this
                    .selections()
                    .iter()
                    .map(|s| Selection { tail: code_model::map_offset(&changes, s.tail, code_model::Bias::After), head: code_model::map_offset(&changes, s.head, code_model::Bias::After), goal: None })
                    .collect();
                this.commit(changes, selections, true, cx);
            });
        })
        .detach();
    }

    /// The bracket pair next to the cursor (`bracketPair`), found by
    /// scanning the nearby text.
    pub(super) fn bracket_pair(&mut self, cx: &App) -> Option<(usize, usize)> {
        let head = self.primary().head;
        let version = self.document.read(cx).version();
        if self.brackets.0 == version && self.brackets.1 == head {
            return self.brackets.2;
        }
        let rope = self.rope();
        let mut pair = None;
        let near = rope.byte_slice(head.saturating_sub(1).min(rope.len_bytes())..(head + 1).min(rope.len_bytes())).to_string();
        if self.selections().len() == 1 && near.chars().any(|c| "()[]{}".contains(c)) {
            let from = rope.line_to_byte(rope.byte_to_line(head.saturating_sub(20_000)));
            let to = rope.char_to_byte(rope.byte_to_char((head + 20_000).min(rope.len_bytes())));
            let text = rope.byte_slice(from..to).to_string();
            pair = code_model::match_bracket(&text, head - from, self.document.read(cx).language.id).map(|(a, b)| (a + from, b + from));
        }
        self.brackets = (version, head, pair);
        pair
    }

    // The caret.

    pub(super) fn pause_blink(&mut self, cx: &mut Context<Self>) {
        self.cursor_visible = true;
        self.blink_epoch += 1;
        let epoch = self.blink_epoch;
        // `code-blink 1.1s steps(1) infinite`: 550 ms on, 550 ms off.
        self._blink = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(550)).await;
                let alive = this
                    .update(cx, |this, cx| {
                        if this.blink_epoch != epoch {
                            return false;
                        }
                        this.cursor_visible = !this.cursor_visible;
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
        }));
    }

    // Scrolling.

    pub(super) fn max_scroll(&self) -> Point<Pixels> {
        let Some(metrics) = self.metrics else { return point(px(0.), px(0.)) };
        let lines = self.rope().len_lines() as f32;
        let height = (lines - 1.).max(0.) * f32::from(metrics.line_height);
        let width = (self.widest as f32 + 4.) * f32::from(metrics.char_width) + CONTENT_LEFT - (f32::from(self.bounds.size.width) - GUTTER);
        point(px(width.max(0.)), px(height))
    }

    pub(super) fn scroll_by(&mut self, delta: Point<Pixels>, cx: &mut Context<Self>) {
        let max = self.max_scroll();
        let next = point((self.scroll.x + delta.x).clamp(px(0.), max.x), (self.scroll.y + delta.y).clamp(px(0.), max.y));
        if next != self.scroll {
            self.scroll = next;
            self.hover.hide();
            cx.notify();
        }
    }

    /// `reveal`: scrolls so the primary cursor is on screen.
    pub(super) fn reveal_head(&mut self, cx: &App) {
        let Some(metrics) = self.metrics else { return };
        let (x, y) = self.offset_position(self.primary().head, cx);
        let (lh, cw) = (metrics.line_height, metrics.char_width);
        let height = self.bounds.size.height;
        let width = self.bounds.size.width - px(GUTTER);
        if y < self.scroll.y {
            self.scroll.y = y;
        } else if y + lh > self.scroll.y + height {
            self.scroll.y = y + lh - height;
        }
        if x < self.scroll.x {
            self.scroll.x = (x - cw * 4.).max(px(0.));
        } else if x + cw > self.scroll.x + width - px(CONTENT_LEFT) {
            self.scroll.x = x - width + px(CONTENT_LEFT) + cw * 4.;
        }
        let max = self.max_scroll();
        self.scroll.y = self.scroll.y.clamp(px(0.), max.y.max(px(0.)));
        self.scroll.x = self.scroll.x.max(px(0.));
    }

    /// Where an offset is drawn, relative to the content's top-left: display
    /// column × character width, row × line height.
    pub(super) fn offset_position(&self, offset: usize, cx: &App) -> (Pixels, Pixels) {
        let Some(metrics) = self.metrics else { return (px(0.), px(0.)) };
        let rope = self.rope();
        let (row, column) = rope.point_at(offset.min(rope.len_bytes()));
        let line = code_model::Text::line(rope, row);
        let display = code_model::movement::display_column(&line, column, self.tab_size(cx));
        (metrics.char_width * display as f32, metrics.line_height * row as f32)
    }

    /// The offset under a window position (`offsetAt`).
    pub(super) fn offset_at(&self, position: Point<Pixels>, cx: &App) -> usize {
        let Some(metrics) = self.metrics else { return 0 };
        let rope = self.rope();
        let origin = self.content_origin();
        let row = ((f32::from(position.y - origin.y) / f32::from(metrics.line_height)).floor().max(0.) as usize).min(rope.len_lines() - 1);
        let line = code_model::Text::line(rope, row);
        let display = f32::from(position.x - origin.x) / f32::from(metrics.char_width);
        let column = code_model::movement::buffer_column(&line, display.max(0.) as usize, self.tab_size(cx));
        // `bufferColumn` picks the nearest boundary.
        let column = nearest_column(&line, display.max(0.), self.tab_size(cx)).unwrap_or(column);
        code_model::Text::line_start(rope, row) + column
    }

    /// The window position of the content's top-left (scrolled).
    pub(super) fn content_origin(&self) -> Point<Pixels> {
        point(self.bounds.left() + px(GUTTER + CONTENT_LEFT) - self.scroll.x, self.bounds.top() - self.scroll.y)
    }

    // Commands from the keyboard.

    pub(super) fn command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        if self.completion_key(command, cx) {
            return;
        }
        let rope = self.rope().clone();
        let selections = self.selections();
        let language = self.language(cx);
        let indent = self.indent(cx);
        match command {
            Command::SelectAll => self.set_selections(vec![Selection::new(0, rope.len_bytes())], false, cx),
            Command::DeleteLeft => self.delete_left(false, cx),
            Command::DeleteWordLeft => self.delete_left(true, cx),
            Command::DeleteRight => self.delete_right(cx),
            Command::Newline => self.newline(cx),
            Command::Tab => self.tab(cx),
            Command::Outdent => self.apply_plan(Some(code_model::outdent_lines(&rope, &selections, indent)), cx),
            Command::Undo => self.undo(false, cx),
            Command::Redo => self.undo(true, cx),
            Command::AddCursorAbove => self.add_cursor(-1, cx),
            Command::AddCursorBelow => self.add_cursor(1, cx),
            Command::AddNextOccurrence => self.add_next_occurrence(cx),
            Command::SingleCursor => {
                if self.snippet.take().is_some() || self.signature.dismiss() || self.find.close(window, &self.focus_handle, cx) {
                    cx.notify();
                    return;
                }
                if !self.single_cursor(cx) {
                    cx.propagate();
                }
            }
            Command::Save => {
                if let Err(error) = self.document.update(cx, |document, cx| document.save(cx)) {
                    cx.emit(EditorEvent::Notice(error));
                }
            }
            Command::GoToDefinition => self.go_to_definition(self.primary().head, cx),
            Command::ToggleLineComment => self.apply_plan(code_model::toggle_comment(&rope, &selections, language.into()), cx),
            Command::MoveLinesUp => self.apply_plan(code_model::move_lines(&rope, &selections, code_model::Direction::Up), cx),
            Command::MoveLinesDown => self.apply_plan(code_model::move_lines(&rope, &selections, code_model::Direction::Down), cx),
            Command::CopyLinesUp => self.apply_plan(Some(code_model::copy_lines(&rope, &selections, code_model::Direction::Up)), cx),
            Command::CopyLinesDown => self.apply_plan(Some(code_model::copy_lines(&rope, &selections, code_model::Direction::Down)), cx),
            Command::DeleteLines => self.apply_plan(Some(code_model::delete_lines(&rope, &selections)), cx),
            Command::InsertLineBelow => {
                let regex = language.indent_after_regex();
                let plan = code_model::insert_line_below(&rope, &selections, |before, after| {
                    code_model::enter_text(&code_model::EnterContext { language: language.id, before, after, indent, indent_after: regex })
                });
                self.apply_plan(Some(plan), cx);
            }
            Command::Find => self.open_find(false, window, cx),
            Command::Replace => self.open_find(true, window, cx),
            Command::FindNext => self.find_step(true, window, cx),
            Command::FindPrevious => self.find_step(false, window, cx),
            Command::FormatDocument => self.format(cx),
            Command::TriggerCompletion => self.invoke_completion(cx),
            Command::TriggerSignatureHelp => self.open_signature(cx),
            Command::Copy => self.copy(false, cx),
            Command::Cut => self.copy(true, cx),
            Command::Paste => self.paste(cx),
            Command::Up | Command::Down | Command::PageUp | Command::PageDown => {}
        }
    }

    // Verification runs.

    pub fn set_selection_for_test(&mut self, tail: usize, head: usize, cx: &mut Context<Self>) {
        self.set_selections(vec![Selection::new(tail, head)], true, cx);
    }

    pub fn text_for_test(&self) -> String {
        self.rope().to_string()
    }

    pub fn command_for_test(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        self.command(command, window, cx);
    }

    /// The coloured runs of the whole text, as text and style.
    pub fn tokens_for_test(&mut self, cx: &mut Context<Self>) -> Vec<(String, code_syntax::Style)> {
        let len = self.rope().len_bytes();
        let tokens = self.document.update(cx, |document, cx| document.tokens(0, len, cx));
        let rope = self.rope().clone();
        tokens.into_iter().map(|t| (rope.byte_slice(t.start..t.end).to_string(), t.style)).collect()
    }

    pub fn scroll_for_test(&self) -> Point<Pixels> {
        self.scroll
    }

    pub fn set_scroll_for_test(&mut self, y: Pixels, cx: &mut Context<Self>) {
        self.scroll.y = y.clamp(px(0.), self.max_scroll().y);
        cx.notify();
    }
}

/// The column nearest a display position: before a character when the
/// position is in its first half (`bufferColumn`).
fn nearest_column(line: &str, display: f32, tab: usize) -> Option<usize> {
    let mut current = 0usize;
    for (at, ch) in line.char_indices() {
        let width = if ch == '\t' { tab - current % tab } else { 1 };
        if display < current as f32 + width as f32 / 2. {
            return Some(at);
        }
        current += width;
    }
    Some(line.len())
}

/// Cursor motions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    PageUp,
    PageDown,
    LineStart,
    LineEnd,
    DocumentStart,
    DocumentEnd,
}

/// The other key commands (`EDITOR_COMMANDS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    SelectAll,
    DeleteLeft,
    DeleteWordLeft,
    DeleteRight,
    Newline,
    Tab,
    Outdent,
    Undo,
    Redo,
    AddCursorAbove,
    AddCursorBelow,
    AddNextOccurrence,
    SingleCursor,
    Save,
    GoToDefinition,
    ToggleLineComment,
    MoveLinesUp,
    MoveLinesDown,
    CopyLinesUp,
    CopyLinesDown,
    DeleteLines,
    InsertLineBelow,
    Find,
    Replace,
    FindNext,
    FindPrevious,
    FormatDocument,
    TriggerCompletion,
    TriggerSignatureHelp,
    Copy,
    Cut,
    Paste,
    /// Motions the completion list claims while open.
    Up,
    Down,
    PageUp,
    PageDown,
}

fn motion_command(motion: Motion) -> Command {
    match motion {
        Motion::Up => Command::Up,
        Motion::Down => Command::Down,
        Motion::PageUp => Command::PageUp,
        Motion::PageDown => Command::PageDown,
        // Not claimed by the list.
        _ => Command::Copy,
    }
}

impl CodeEditor {
    /// Wires the actions to the editor (in `render`).
    pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        macro_rules! motion {
            ($root:expr, $action:ty, $motion:expr, $extend:expr) => {
                $root.on_action(cx.listener(|this, _: &$action, _, cx| this.run_motion($motion, $extend, cx)))
            };
        }
        macro_rules! command {
            ($root:expr, $action:ty, $command:expr) => {
                $root.on_action(cx.listener(|this, _: &$action, window, cx| this.command($command, window, cx)))
            };
        }
        let root = motion!(root, Left, Motion::Left, false);
        let root = motion!(root, Right, Motion::Right, false);
        let root = motion!(root, Up, Motion::Up, false);
        let root = motion!(root, Down, Motion::Down, false);
        let root = motion!(root, WordLeft, Motion::WordLeft, false);
        let root = motion!(root, WordRight, Motion::WordRight, false);
        let root = motion!(root, PageUp, Motion::PageUp, false);
        let root = motion!(root, PageDown, Motion::PageDown, false);
        let root = motion!(root, LineStart, Motion::LineStart, false);
        let root = motion!(root, LineEnd, Motion::LineEnd, false);
        let root = motion!(root, DocumentStart, Motion::DocumentStart, false);
        let root = motion!(root, DocumentEnd, Motion::DocumentEnd, false);
        let root = motion!(root, SelectLeft, Motion::Left, true);
        let root = motion!(root, SelectRight, Motion::Right, true);
        let root = motion!(root, SelectUp, Motion::Up, true);
        let root = motion!(root, SelectDown, Motion::Down, true);
        let root = motion!(root, SelectWordLeft, Motion::WordLeft, true);
        let root = motion!(root, SelectWordRight, Motion::WordRight, true);
        let root = motion!(root, SelectPageUp, Motion::PageUp, true);
        let root = motion!(root, SelectPageDown, Motion::PageDown, true);
        let root = motion!(root, SelectLineStart, Motion::LineStart, true);
        let root = motion!(root, SelectLineEnd, Motion::LineEnd, true);
        let root = motion!(root, SelectDocumentStart, Motion::DocumentStart, true);
        let root = motion!(root, SelectDocumentEnd, Motion::DocumentEnd, true);
        let root = command!(root, SelectAll, Command::SelectAll);
        let root = command!(root, DeleteLeft, Command::DeleteLeft);
        let root = command!(root, DeleteWordLeft, Command::DeleteWordLeft);
        let root = command!(root, DeleteRight, Command::DeleteRight);
        let root = command!(root, Newline, Command::Newline);
        let root = command!(root, Tab, Command::Tab);
        let root = command!(root, Outdent, Command::Outdent);
        let root = command!(root, Undo, Command::Undo);
        let root = command!(root, Redo, Command::Redo);
        let root = command!(root, AddCursorAbove, Command::AddCursorAbove);
        let root = command!(root, AddCursorBelow, Command::AddCursorBelow);
        let root = command!(root, AddNextOccurrence, Command::AddNextOccurrence);
        let root = command!(root, SingleCursor, Command::SingleCursor);
        let root = command!(root, Save, Command::Save);
        let root = command!(root, GoToDefinition, Command::GoToDefinition);
        let root = command!(root, ToggleLineComment, Command::ToggleLineComment);
        let root = command!(root, MoveLinesUp, Command::MoveLinesUp);
        let root = command!(root, MoveLinesDown, Command::MoveLinesDown);
        let root = command!(root, CopyLinesUp, Command::CopyLinesUp);
        let root = command!(root, CopyLinesDown, Command::CopyLinesDown);
        let root = command!(root, DeleteLines, Command::DeleteLines);
        let root = command!(root, InsertLineBelow, Command::InsertLineBelow);
        let root = command!(root, Find, Command::Find);
        let root = command!(root, Replace, Command::Replace);
        let root = command!(root, FindNext, Command::FindNext);
        let root = command!(root, FindPrevious, Command::FindPrevious);
        let root = command!(root, FormatDocument, Command::FormatDocument);
        let root = command!(root, TriggerCompletion, Command::TriggerCompletion);
        let root = command!(root, TriggerSignatureHelp, Command::TriggerSignatureHelp);
        let root = command!(root, Copy, Command::Copy);
        let root = command!(root, Cut, Command::Cut);
        command!(root, Paste, Command::Paste)
    }

    /// The server's state, for completion's choice between server and words.
    pub(super) fn server_status(&self, cx: &App) -> Status {
        if self.plain {
            return Status::None;
        }
        self.document.read(cx).server.status
    }

    /// Maps an offset valid at `version` to now.
    pub(super) fn carry(&self, offset: usize, version: u64, bias: Bias, cx: &App) -> Option<usize> {
        self.document.read(cx).carry(offset, version, bias)
    }

    pub(super) fn completion_request(&self, offset: usize, trigger: Trigger, cx: &App) -> Option<impl std::future::Future<Output = Option<code_lsp::Versioned<code_lsp::CompletionList>>> + 'static + use<>> {
        if self.plain {
            return None;
        }
        let document = self.document.read(cx);
        Some(document.languages()?.completion(&document.path, offset, trigger))
    }
}
