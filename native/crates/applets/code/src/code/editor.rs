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
use super::features::EditorFeatures;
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
        Left,
        Right,
        Up,
        Down,
        WordLeft,
        WordRight,
        PageUp,
        PageDown,
        LineStart,
        LineEnd,
        DocumentStart,
        DocumentEnd,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectWordLeft,
        SelectWordRight,
        SelectPageUp,
        SelectPageDown,
        SelectLineStart,
        SelectLineEnd,
        SelectDocumentStart,
        SelectDocumentEnd,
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
        Fold,
        Unfold,
        FoldAll,
        UnfoldAll,
        ToggleWordWrap,
        ToggleLanguageServers,
        NextProblem,
        PreviousProblem,
        UndoSelection,
        SelectAllOccurrences,
        IndentLines,
        OutdentLines,
        DeleteWordRight,
        GoToLine,
        JoinLines,
        Transpose,
        DeleteToLineStart,
        DeleteToLineEnd,
        SubwordLeft,
        SubwordRight,
        SelectSubwordLeft,
        SelectSubwordRight,
        JumpToBracket,
        ExpandSelection,
        ShrinkSelection,
        AddCursorsToLineEnds,
        SortLines,
        UpperCase,
        LowerCase
    ]
);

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
    /// A web page from a link in the docs: the app's browser.
    OpenWeb(String),
    /// Vim's `j` or `k` on a notebook cell's last or first line, in normal
    /// mode with nothing pending: the notebook moves to the next or
    /// previous cell (Zed's and VS Code's Vim notebooks); `column` is the
    /// cursor's, in characters.
    LeaveCell { down: bool, column: usize },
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
    /// A column selection (⇧⌥-drag): the display row and column pressed.
    pub column: Option<(usize, f32)>,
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
    pub focus_handle: FocusHandle,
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
    /// The scroll keys' motion (`app_core::key_scroll`): ⌃E ⌃Y ⌃D ⌃U, `zz`.
    pub(super) key_scroll: app_core::key_scroll::KeyScroll,
    pub(super) hover: super::popups::Hover,
    pub completion: super::popups::Completion,
    pub(super) signature: super::popups::Signature,
    pub(super) snippet: Option<super::popups::SnippetSession>,
    pub(super) find: super::find::FindState,
    pub(super) goto: super::goto::GoToState,
    /// The text last copied as whole lines (a copy with nothing selected),
    /// so pasting it puts the lines above the cursor's.
    line_copy: Option<String>,
    brackets: (u64, usize, Option<(usize, usize)>),
    /// Folded regions, sorted, carried through edits.
    pub(super) folds: Vec<code_model::display::Fold>,
    fold_epoch: u64,
    /// Counts every change to this editor's text, for the display map.
    text_epoch: u64,
    /// Rows on screen: folds hidden, long lines wrapped.
    display: std::cell::RefCell<code_model::display::DisplayMap>,
    /// The pointer is over the gutter (its fold arrows show).
    pub(super) gutter_hover: bool,
    /// Where the ⋯ of each folded line was drawn, and the line.
    pub(super) fold_pills: Vec<(Bounds<Pixels>, usize)>,
    /// While a drag is past the top or bottom: the task scrolling, and
    /// where the pointer is.
    pub(super) drag_scroll: Option<Task<()>>,
    pub(super) drag_position: Point<Pixels>,
    /// A scrollbar being dragged, and where on its thumb it was grabbed.
    pub(super) scrollbar_drag: Option<(super::element::Axis, Pixels)>,
    /// Selections before each cursor-only change, for ⌘U.
    selection_history: Vec<Vec<Selection>>,
    /// Selections before each Expand selection, for Shrink selection.
    pub(super) expansions: Vec<Vec<Selection>>,
    /// What this editor shows and does ([`EditorFeatures`]), chosen by its
    /// surface; a plain one ([`CodeEditor::plain`]) has no colours,
    /// problems, completion, hover or other language features, whatever its
    /// document runs for the Code panes sharing it.
    pub(super) features: EditorFeatures,
    /// Long lines wrap at the view's width (Settings → Code, ⌥Z).
    pub(super) wrap: bool,
    /// Vim mode's engine while it is on (`super::vim`); every transaction
    /// is applied through it ([`CodeEditor::apply_tr`]).
    pub(super) vim: Option<Box<editor_core::vim::Vim>>,
    pub(super) vim_ui: crate::vim_mode::VimUi,
    /// Back and forward (⌃− ⌃⇧−, Vim's ⌃O ⌃I past its jump list): where
    /// the cursor was before each jump of ten lines or more (`super::history`).
    pub(super) nav: super::history::NavHistory,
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

fn config(document: &CodeDocument, read_only: bool) -> editor_core::Config {
    editor_core::Config {
        read_only,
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
    /// The Code applet's editor on `document`: every feature.
    pub fn new(document: Entity<CodeDocument>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_features(document, EditorFeatures::full(), window, cx)
    }

    /// An editor on `document` showing what `features` asks for (a
    /// notebook cell, a Learn question, code in chat).
    pub fn with_features(document: Entity<CodeDocument>, features: EditorFeatures, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (text, config) = {
            let doc = document.read(cx);
            (doc.text().to_string(), config(doc, features.read_only))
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
            key_scroll: Default::default(),
            hover: Default::default(),
            completion: Default::default(),
            signature: Default::default(),
            snippet: None,
            find: Default::default(),
            goto: Default::default(),
            line_copy: None,
            brackets: (u64::MAX, 0, None),
            folds: Vec::new(),
            fold_epoch: 0,
            text_epoch: 0,
            display: Default::default(),
            gutter_hover: false,
            fold_pills: Vec::new(),
            scrollbar_drag: None,
            drag_scroll: None,
            drag_position: point(px(0.), px(0.)),
            selection_history: Vec::new(),
            expansions: Vec::new(),
            features,
            wrap: features.wrap.unwrap_or(crate::appearance::settings(cx).code_word_wrap),
            vim: None,
            vim_ui: Default::default(),
            nav: Default::default(),
            _subscriptions: subscriptions,
        };
        Self::register_vim(&this.focus_handle, cx.weak_entity());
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

    /// A plain editor on `document` (a Learn code question's): the Code
    /// applet's editing, in monospace with line numbers and syntax colours,
    /// but no problems, completion, hover or other language features.
    /// Its document can be shared with Code panes, which show them.
    pub fn plain(document: Entity<CodeDocument>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // It has no ⌘S: its edits autosave even after a Code pane joins the document.
        let editor = cx.entity_id();
        document.update(cx, |document, _| document.autosave_edits_from(editor));
        Self::with_features(document, EditorFeatures::plain(), window, cx)
    }

    /// Without language features (a Learn question's, or a Code tab opened from one).
    pub fn is_plain(&self) -> bool {
        !self.features.language
    }

    pub fn features(&self) -> EditorFeatures {
        self.features
    }

    /// The gutter's width: line numbers and fold arrows, or a margin.
    pub(super) fn gutter(&self) -> f32 {
        if self.features.line_numbers {
            GUTTER
        } else if self.features.folding {
            24.
        } else {
            4.
        }
    }

    /// Whether language features run: the surface wants them and the
    /// document has a server.
    pub(super) fn language_on(&self) -> bool {
        self.features.language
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

    /// What Add to chat takes (⌘L): the first non-empty selection's text
    /// and its first and last lines, counted from 1 (a selection ending at
    /// a line's start stops on the line before).
    pub fn chat_selection(&self, cx: &App) -> Option<(String, usize, usize)> {
        let selection = self.selections().into_iter().find(|s| !s.is_empty())?;
        let rope = self.document.read(cx).text();
        let (start, end) = (selection.start(), selection.end());
        let last = if end > start && rope.byte(end - 1) == b'\n' { end - 1 } else { end };
        Some((rope.byte_slice(start..end).to_string(), rope.byte_to_line(start) + 1, rope.byte_to_line(last) + 1))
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
        let before = self.selections();
        let ranges: Vec<_> = selections
            .iter()
            .map(|s| EditorSelection::range(s.tail.min(len), s.head.min(len)).with_goal_column(s.goal.map(|g| g as f32)))
            .collect();
        let main = ranges.len() - 1;
        let selection = EditorSelection::create(ranges, main);
        self.apply_tr(self.state.select(selection));
        if self.selections() != before && self.drag.is_none() {
            let same =
                |a: &[Selection], b: &[Selection]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.tail == y.tail && x.head == y.head);
            if !self.selection_history.last().is_some_and(|last| same(last, &before)) {
                self.selection_history.push(before);
                if self.selection_history.len() > 100 {
                    self.selection_history.remove(0);
                }
            }
        }
        self.after_selection(reveal, cx);
    }

    /// ⌘U: back to the selections before the last cursor change.
    pub(super) fn undo_selection(&mut self, cx: &mut Context<Self>) {
        let Some(previous) = self.selection_history.pop() else { return };
        let len = self.selection_history.len();
        self.set_selections(previous, true, cx);
        self.selection_history.truncate(len);
    }

    fn after_selection(&mut self, reveal: bool, cx: &mut Context<Self>) {
        self.unfold_at_cursors();
        if reveal {
            self.autoscroll = true;
        }
        self.pause_blink(cx);
        self.completion.cursor_moved();
        // Escape's "stay closed" lasts while the cursor is in that word.
        if let Some(start) = self.completion.suppressed {
            let head = self.primary().head;
            if head <= start || self.word_start_before(head) != start {
                self.completion.suppressed = None;
            }
        }
        if self.signature.active {
            self.schedule_signature(super::popups::SIGNATURE_DEBOUNCE, cx);
        }
        // Off the word being typed, problems held back there show.
        let head = self.primary().head;
        let line = self.rope().byte_to_line(head.min(self.rope().len_bytes()));
        self.nav.moved(line, head - self.rope().line_to_byte(line));
        self.document.update(cx, |document, cx| document.cursor_moved(head, cx));
        cx.emit(EditorEvent::Selection);
        cx.notify();
    }

    /// Applies a transaction and tells the document (and through it the
    /// language server, colours, autosave and other panes).
    pub(super) fn dispatch(&mut self, tr: Transaction, cx: &mut Context<Self>) {
        // Read-only: selections move, the text never changes.
        if self.features.read_only && !tr.changes.is_empty() {
            return;
        }
        let applied = self.apply_tr(tr);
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
        self.text_changed(&patches);
        self.find.text_changed();
        // Typing closes the hover, as in VS Code and Zed.
        if self.hover.visible() || self.hover.task.is_some() {
            self.hover.hide();
        }
        let id = cx.entity_id();
        let step = crate::text_files::StepEdit { edits, step: applied.history_step.clone() };
        self.document.update(cx, |document, cx| document.apply(patches, step, Some(id), cx));
        self.after_selection(true, cx);
        cx.emit(EditorEvent::Used);
    }

    /// Applies a transaction to the state: through Vim mode's engine while
    /// it is on, so the editor's own edits (typing, IME, paste, the mouse,
    /// other panes' edits) group undo, map marks and follow the mode.
    pub(super) fn apply_tr(&mut self, tr: Transaction) -> Transaction {
        match self.vim.as_deref_mut() {
            Some(vim) => vim.apply(&mut self.state, tr),
            None => self.state.apply(tr),
        }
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
                    self.apply_tr(Transaction::new(changes).add_to_history(false).unfiltered());
                }
                if let Some(session) = self.snippet.as_mut() {
                    session.map(patches);
                }
                self.text_changed(patches);
                self.find.text_changed();
                cx.notify();
            }
            DocumentEvent::Status => {
                // The indentation menu: Tab, Enter and outdent follow.
                let config = config(self.document.read(cx), self.features.read_only);
                if self.state.config().tab_size != config.tab_size || self.state.config().indent_unit != config.indent_unit {
                    self.state.reconfigure(config);
                }
                // Language servers turned off: their popups go too.
                if !self.document.read(cx).has_language() {
                    self.completion.close();
                    self.hover.hide();
                    self.signature.close();
                }
                cx.notify();
            }
            DocumentEvent::Highlighted => cx.notify(),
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

    pub(super) fn run_motion(&mut self, motion: Motion, extend: bool, cx: &mut Context<Self>) {
        if self.completion_key(motion_command(motion), cx) {
            return;
        }
        let tab = self.tab_size(cx);
        let page = self.page_rows();
        let rope = self.rope().clone();
        use code_model::movement as m;
        match motion {
            Motion::Left => {
                self.move_by(extend, |_, head, s| (if !extend && !s.is_empty() { s.start() } else { m::char_left(&rope, head) }, None), cx)
            }
            Motion::Right => {
                self.move_by(extend, |_, head, s| (if !extend && !s.is_empty() { s.end() } else { m::char_right(&rope, head) }, None), cx)
            }
            Motion::WordLeft => self.move_by(extend, |_, head, _| (m::word_left(&rope, head), None), cx),
            Motion::WordRight => self.move_by(extend, |_, head, _| (m::word_right(&rope, head), None), cx),
            Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown => {
                let rows = match motion {
                    Motion::Up => -1,
                    Motion::Down => 1,
                    Motion::PageUp => -page,
                    _ => page,
                };
                self.move_by(extend, |this, head, s| this.vertical_display(head, s.goal, rows, tab), cx)
            }
            Motion::LineStart => self.move_by(extend, |this, head, _| (this.home(head, tab), None), cx),
            Motion::LineEnd => self.move_by(extend, |this, head, _| (this.end(head, tab), None), cx),
            Motion::DocumentStart => self.move_by(extend, |_, _, _| (0, None), cx),
            Motion::DocumentEnd => self.move_by(extend, |_, _, _| (rope.len_bytes(), None), cx),
        }
    }

    /// Up or down by display rows, aiming at the goal column (display
    /// columns on screen). Above the first row is the start of the text;
    /// below the last, its end.
    pub(super) fn vertical_display(&self, head: usize, goal: Option<usize>, rows: isize, tab: usize) -> (usize, Option<usize>) {
        let rope = self.rope();
        let map = self.display();
        let row = map.row_of(rope, head) as isize;
        let goal = goal.unwrap_or_else(|| map.x_of(rope, head, tab));
        let target = row + rows;
        if target < 0 {
            return (0, Some(goal));
        }
        let count = map.row_count(rope) as isize;
        if target >= count {
            return (rope.len_bytes(), Some(goal));
        }
        (map.offset_in_row(rope, target as usize, goal as f32, tab), Some(goal))
    }

    /// Home: on a wrapped continuation, the row's start; else the first
    /// non-blank character, then the line's start.
    fn home(&self, head: usize, tab: usize) -> usize {
        let rope = self.rope();
        let map = self.display();
        let row = map.row(rope, map.row_of(rope, head));
        let start = rope.line_to_byte(row.line) + row.start;
        if !row.first() && head != start {
            return start;
        }
        let _ = tab;
        code_model::movement::line_home(rope, head)
    }

    /// End: the end of the wrapped row, then the end of the line.
    fn end(&self, head: usize, tab: usize) -> usize {
        let rope = self.rope();
        let map = self.display();
        let index = map.row_of(rope, head);
        let row = map.row(rope, index);
        let line_end = code_model::movement::line_end(rope, head);
        if row.line == rope.byte_to_line(head.min(rope.len_bytes())) && rope.line_to_byte(row.line) + row.end < line_end {
            let end = map.offset_in_row(rope, index, f32::MAX / 4., tab);
            if end != head {
                return end;
            }
        }
        line_end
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
        if ch == ':' && language == "python" {
            self.python_dedent(cx);
        }
        self.typed_hooks(ch, cx);
    }

    /// After `else:`, `elif …:`, `except …:` or `finally:`, the line moves
    /// out to its `if` or `try`.
    fn python_dedent(&mut self, cx: &mut Context<Self>) {
        let indent = self.indent(cx);
        let rope = self.rope().clone();
        let mut rows: Vec<usize> = self.selections().iter().filter(|s| s.is_empty()).map(|s| rope.byte_to_line(s.head)).collect();
        rows.dedup();
        let mut edits: Vec<code_model::Edit> = rows.iter().filter_map(|&row| code_model::python_dedent(&rope, row, indent)).collect();
        if edits.is_empty() {
            return;
        }
        edits.sort_by_key(|e| e.start);
        let selections = self.selections().iter().map(|s| code_model::map_selection(&edits, s)).collect();
        self.commit(edits, selections, false, cx);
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
        if !self.language_on() {
            return Default::default();
        }
        let document = self.document.read(cx);
        document.lsp_triggers()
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
                        return Some(Change {
                            start: s.head - before,
                            end: s.head + after,
                            text: String::new(),
                            cursor: None,
                            anchor: None,
                        });
                    }
                    let spaces = code_model::backspace_indent(&line[..column], indent);
                    if spaces > 0 {
                        return Some(Change { start: s.head - spaces, end: s.head, text: String::new(), cursor: None, anchor: None });
                    }
                }
                let start =
                    if word { code_model::movement::word_left(&rope, s.head) } else { code_model::movement::char_left(&rope, s.head) };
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
                Some(Change {
                    start: s.head,
                    end: code_model::movement::char_right(&rope, s.head),
                    text: String::new(),
                    cursor: None,
                    anchor: None,
                })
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
                let enter = code_model::enter_text(&code_model::EnterContext {
                    language: language.id,
                    before: &before,
                    after: &after,
                    indent,
                    indent_after: language.indent_after_regex(),
                });
                // A line of only indentation left behind is emptied.
                let start = if !before.is_empty() && before.trim().is_empty() && after.trim().is_empty() {
                    s.start() - before.len()
                } else {
                    s.start()
                };
                Some(Change { start, end: s.end(), text: enter.text, cursor: Some(enter.cursor), anchor: None })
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
        let (offset, goal) = self.vertical_display(primary.head, primary.goal, rows, self.tab_size(cx));
        let mut selections = self.selections();
        // The newest last, so it is the primary.
        selections.retain(|s| *s != primary);
        selections.push(primary);
        selections.push(Selection { tail: offset, head: offset, goal });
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

    /// The newest undo step's number (`History::last_event`): a notebook
    /// sees a new step in a cell by it changing.
    pub(super) fn last_undo_event(&self) -> Option<u64> {
        self.state.history().last_event()
    }

    pub(super) fn undo_depths(&self) -> (usize, usize) {
        (self.state.history().undo_depth(), self.state.history().redo_depth())
    }

    pub(super) fn undo(&mut self, redo: bool, cx: &mut Context<Self>) {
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

    /// A link clicked in the docs (a hover, the completion list's docs):
    /// web pages open in the app's browser, files in the vault at their
    /// line; anything else says where it points.
    pub fn follow_doc_link(&mut self, target: &hover_docs::LinkTarget, cx: &mut Context<Self>) {
        self.hover.hide();
        match target {
            hover_docs::LinkTarget::Web(url) => cx.emit(EditorEvent::OpenWeb(url.clone())),
            hover_docs::LinkTarget::File { path, line, column } => {
                let (line, character) = (line.unwrap_or(1).saturating_sub(1) as usize, column.unwrap_or(1).saturating_sub(1) as usize);
                let (own, vault) = {
                    let document = self.document.read(cx);
                    (document.path.clone(), document.vault.clone())
                };
                match path.strip_prefix(&vault).ok().map(|p| p.to_string_lossy().replace('\\', "/")) {
                    Some(relative) if relative == own => self.reveal_position(line, character, cx),
                    Some(relative) => cx.emit(EditorEvent::OpenLocation { path: relative, line, character }),
                    None => cx.emit(EditorEvent::Notice(format!("That file is outside the vault: {}:{}", path.display(), line + 1))),
                }
            }
            hover_docs::LinkTarget::Server(uri) => {
                cx.emit(EditorEvent::Notice(format!("The language server’s link can’t be opened here: {uri}")))
            }
        }
        cx.notify();
    }

    /// The hover's docs in a large dialog, to read them whole: the same
    /// view at a larger size, scrolling inside the window's height.
    pub fn expand_docs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.hover.doc.clone() else { return };
        let doc = std::rc::Rc::new(doc);
        // The dialog's title: the name under the pointer.
        let title = self.hover.offset.map(|offset| {
            let rope = self.rope();
            let text = rope.byte_slice(offset.saturating_sub(200)..(offset + 200).min(rope.len_bytes())).to_string();
            let at = offset - offset.saturating_sub(200);
            let is_name = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
            let start = text.get(..at.min(text.len())).map_or(at, |before| before.rfind(|c: char| !is_name(c)).map_or(0, |i| i + 1));
            let end = text.get(at.min(text.len())..).map_or(at, |after| at + after.find(|c: char| !is_name(c)).unwrap_or(after.len()));
            text.get(start..end).unwrap_or_default().to_owned()
        });
        let title = title.filter(|t| !t.is_empty()).unwrap_or_else(|| "Documentation".to_owned());
        self.hover.hide();
        cx.notify();
        let editor = cx.entity().downgrade();
        let actions = super::docs_view::DocActions {
            on_link: std::rc::Rc::new(move |target, window, cx| {
                ::ui::close_dialog(window, cx);
                let _ = editor.update(cx, |editor, cx| editor.follow_doc_link(target, cx));
            }),
            on_copy: std::rc::Rc::new(|text, cx| super::service::copy(text, cx)),
        };
        ::ui::open_dialog(window, cx, move |window, cx| {
            let viewport = window.viewport_size();
            let width = (viewport.width - px(80.)).min(px(880.)).max(px(320.));
            let height = (viewport.height * 0.78).max(px(240.));
            let look = super::docs_view::DocLook { compact: false, signature: true, bare: false, large: true };
            ::ui::Dialog::new("code-docs-dialog").title(title.clone()).width(width).child(
                div().id("code-docs-dialog-body").max_h(height).overflow_y_scroll().pr(px(6.)).child(super::docs_view::doc_element(
                    "code-docs-dialog-doc",
                    &doc,
                    look,
                    actions.clone(),
                    cx,
                )),
            )
        });
    }

    /// What clicks in a docs view do, for this editor.
    pub fn doc_actions(&self, cx: &Context<Self>) -> super::docs_view::DocActions {
        let editor = cx.entity().downgrade();
        super::docs_view::DocActions {
            on_link: std::rc::Rc::new(move |target, _, cx| {
                let _ = editor.update(cx, |editor, cx| editor.follow_doc_link(target, cx));
            }),
            on_copy: std::rc::Rc::new(|text, cx| super::service::copy(text, cx)),
        }
    }

    // Clipboard.

    fn selected_text(&self) -> String {
        let rope = self.rope();
        self.selections()
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| rope.byte_slice(s.start()..s.end()).to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// With nothing selected, copy and cut take the cursors' whole lines.
    fn copy(&mut self, cut: bool, cx: &mut Context<Self>) {
        let selections = self.selections();
        if selections.iter().all(Selection::is_empty) {
            let rope = self.rope().clone();
            let mut rows: Vec<usize> = selections.iter().map(|s| rope.byte_to_line(s.head)).collect();
            rows.dedup();
            let text: String = rows.iter().map(|&row| format!("{}\n", code_model::Text::line(&rope, row))).collect();
            service::copy(text.clone(), cx);
            self.line_copy = Some(text);
            if cut {
                self.apply_plan(Some(code_model::delete_lines(&rope, &selections)), cx);
            }
            return;
        }
        let text = self.selected_text();
        if text.is_empty() {
            return;
        }
        self.line_copy = None;
        service::copy(text, cx);
        if cut {
            self.type_text("", cx);
        }
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(text) = service::paste_text(cx) else { return };
        let text = editor_core::normalize_line_breaks(&text).into_owned();
        // Whole lines copied with nothing selected go in above the cursor's line.
        if self.line_copy.as_deref() == Some(text.as_str()) && self.selections().iter().all(Selection::is_empty) {
            let rope = self.rope().clone();
            let count = self.selections().len();
            let lines: Vec<&str> = text.split_inclusive('\n').collect();
            let mut index = 0;
            self.replace_each(
                |_, s| {
                    let at = code_model::Text::line_start(&rope, rope.byte_to_line(s.head));
                    // One line per cursor when the counts match, else all of them.
                    let insert = if lines.len() == count && count > 1 { lines[index].to_owned() } else { text.clone() };
                    index += 1;
                    let cursor = s.head - at + insert.len();
                    Some(Change { start: at, end: at, text: insert, cursor: Some(cursor), anchor: None })
                },
                cx,
            );
            return;
        }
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
            // Several lines pasted on a blank stretch of a line keep their
            // shape at the cursor's indentation.
            let indent = self.indent(cx);
            let tab = self.tab_size(cx);
            self.replace_each(
                |this, s| {
                    let (before, _) = this.line_around(s);
                    let text = code_model::reindent_paste(&text, &before, indent, tab);
                    Some(Change { start: s.start(), end: s.end(), text, cursor: None, anchor: None })
                },
                cx,
            );
        }
    }

    // Language features.

    pub(super) fn go_to_definition(&mut self, offset: usize, cx: &mut Context<Self>) {
        if !self.language_on() {
            return;
        }
        let (answer, path, vault, version) = {
            let document = self.document.read(cx);
            (document.lsp_definition(offset), document.path.clone(), document.vault.clone(), document.version())
        };
        let Some(answer) = answer else { return };
        cx.spawn(async move |this, cx| {
            let Some(location) = answer.await else { return };
            let _ = this.update(cx, |this, cx| {
                let _ = version;
                let relative = location.absolute.strip_prefix(&vault).ok().map(|p| p.to_string_lossy().replace('\\', "/"));
                match relative {
                    Some(relative) if relative == path => this.reveal_position(location.line, location.character, cx),
                    Some(relative) => {
                        cx.emit(EditorEvent::OpenLocation { path: relative, line: location.line, character: location.character })
                    }
                    None => cx.emit(EditorEvent::Notice(format!(
                        "The definition is outside the vault: {}:{}",
                        location.absolute.display(),
                        location.line + 1
                    ))),
                }
            });
        })
        .detach();
    }

    /// Formats the whole document with the language server; the changed
    /// lines are edited, as one undo step.
    fn format(&mut self, cx: &mut Context<Self>) {
        if !self.language_on() {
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
                    .map(|s| Selection {
                        tail: code_model::map_offset(&changes, s.tail, code_model::Bias::After),
                        head: code_model::map_offset(&changes, s.head, code_model::Bias::After),
                        goal: None,
                    })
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
        let rows = self.display().row_count(self.rope()) as f32;
        let height = (rows - 1.).max(0.) * f32::from(metrics.line_height);
        if self.wrap_columns().is_some() {
            return point(px(0.), px(height));
        }
        let width =
            (self.widest as f32 + 4.) * f32::from(metrics.char_width) + CONTENT_LEFT - (f32::from(self.bounds.size.width) - self.gutter());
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
        let width = self.bounds.size.width - px(self.gutter());
        // A scroll key's motion in flight: what counts is where it lands.
        let headed = self.scroll.y + self.key_scroll.remaining().y;
        let lands_in_view = y >= headed && y + lh <= headed + height;
        if self.key_scroll.active() && !lands_in_view {
            self.key_scroll.stop();
        }
        if self.key_scroll.active() {
            // Where the motion lands shows it.
        } else if y < self.scroll.y {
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
        let map = self.display();
        let row = map.row_of(rope, offset);
        let x = map.x_of(rope, offset, self.tab_size(cx));
        (metrics.char_width * x as f32, metrics.line_height * row as f32)
    }

    /// The offset under a window position (`offsetAt`).
    pub(super) fn offset_at(&self, position: Point<Pixels>, cx: &App) -> usize {
        let Some(metrics) = self.metrics else { return 0 };
        let rope = self.rope();
        let origin = self.content_origin();
        let map = self.display();
        let row =
            ((f32::from(position.y - origin.y) / f32::from(metrics.line_height)).floor().max(0.) as usize).min(map.row_count(rope) - 1);
        let display = f32::from(position.x - origin.x) / f32::from(metrics.char_width);
        map.offset_in_row(rope, row, display.max(0.), self.tab_size(cx))
    }

    /// The character under a window position, if the position is on one:
    /// not in the gutter, past a line's end or below the last line (where
    /// VS Code and Zed start no hover).
    pub(super) fn text_offset_at(&self, position: Point<Pixels>, cx: &App) -> Option<usize> {
        let metrics = self.metrics?;
        if !self.bounds.contains(&position) {
            return None;
        }
        let rope = self.rope();
        let origin = self.content_origin();
        let map = self.display();
        let (x, y) = (f32::from(position.x - origin.x), f32::from(position.y - origin.y));
        if x < 0. || y < 0. {
            return None;
        }
        let row = (y / f32::from(metrics.line_height)).floor() as usize;
        if row >= map.row_count(rope) {
            return None;
        }
        let column = x / f32::from(metrics.char_width);
        // Past the row's last character: blank space.
        let end = map.offset_in_row(rope, row, f32::MAX, self.tab_size(cx));
        if column >= map.x_of(rope, end, self.tab_size(cx)) as f32 {
            return None;
        }
        // The character whose cell holds the pointer (not the nearest edge).
        Some(map.offset_in_row(rope, row, (column - 0.5).max(0.), self.tab_size(cx)))
    }

    /// The display row under a window position.
    pub(super) fn row_at(&self, position: Point<Pixels>) -> usize {
        let Some(metrics) = self.metrics else { return 0 };
        let origin = self.content_origin();
        let map = self.display();
        ((f32::from(position.y - origin.y) / f32::from(metrics.line_height)).floor().max(0.) as usize).min(map.row_count(self.rope()) - 1)
    }

    // Display rows, folds and wrapping.

    /// Columns a wrapped row may take, when word wrap is on.
    pub(super) fn wrap_columns(&self) -> Option<usize> {
        if !self.wrap {
            return None;
        }
        let metrics = self.metrics?;
        let width = f32::from(self.bounds.size.width) - self.gutter() - CONTENT_LEFT - 16.;
        Some(((width / f32::from(metrics.char_width)).floor() as usize).max(20))
    }

    /// The display map, brought up to date.
    pub(super) fn display(&self) -> std::cell::Ref<'_, code_model::display::DisplayMap> {
        // Already borrowed means a caller up the stack synced it just now.
        if let Ok(mut map) = self.display.try_borrow_mut() {
            map.sync(self.rope(), self.text_epoch, self.wrap_columns(), self.state.config().tab_size.max(1), &self.folds, self.fold_epoch);
        }
        self.display.borrow()
    }

    /// Carries folds and caches through an edit to the text.
    fn text_changed(&mut self, patches: &[Patch]) {
        self.text_epoch += 1;
        self.expansions.clear();
        if self.folds.is_empty() {
            return;
        }
        let rope = self.rope();
        let len = rope.len_bytes();
        let before = self.folds.len();
        let mut folds: Vec<_> = self
            .folds
            .iter()
            .map(|f| code_model::display::Fold {
                start: code_lsp::map_offset(f.start, patches, Bias::Right),
                end: code_lsp::map_offset(f.end, patches, Bias::Right),
            })
            .filter(|f| f.start < f.end && f.end <= len && rope.byte(f.start) == b'\n' && (f.end == len || rope.byte(f.end) == b'\n'))
            .collect();
        code_model::display::normalize(&mut folds);
        let _ = before;
        self.folds = folds;
        self.fold_epoch += 1;
    }

    /// A cursor inside a folded region opens it.
    fn unfold_at_cursors(&mut self) {
        if self.folds.is_empty() {
            return;
        }
        let heads: Vec<usize> = self.selections().iter().map(|s| s.head).collect();
        let before = self.folds.len();
        self.folds.retain(|f| !heads.iter().any(|&h| h > f.start && h <= f.end));
        if self.folds.len() != before {
            self.fold_epoch += 1;
        }
    }

    /// Folds the innermost region around each cursor that isn't folded yet.
    pub(super) fn fold(&mut self, cx: &mut Context<Self>) {
        let tab = self.tab_size(cx);
        let rope = self.rope().clone();
        let mut changed = false;
        for s in self.selections() {
            let row = rope.byte_to_line(s.head);
            let mut r = row as isize;
            while r >= 0 && row - (r as usize) < 5000 {
                if let Some((header, last)) = code_model::display::fold_region(&rope, r as usize, tab, 100_000)
                    && last >= row
                {
                    let fold = code_model::display::fold_for(&rope, header, last);
                    if !self.folds.iter().any(|f| f.start == fold.start) {
                        self.folds.push(fold);
                        changed = true;
                        break;
                    }
                }
                r -= 1;
            }
        }
        if changed {
            self.folds_changed(cx);
        }
    }

    /// Opens the folds on or around each cursor's line.
    pub(super) fn unfold(&mut self, cx: &mut Context<Self>) {
        let rope = self.rope().clone();
        let rows: Vec<usize> = self.selections().iter().map(|s| rope.byte_to_line(s.head)).collect();
        let before = self.folds.len();
        self.folds.retain(|f| {
            let header = rope.byte_to_line(f.start);
            let last = rope.byte_to_line(f.end);
            !rows.iter().any(|&r| r >= header && r <= last)
        });
        if self.folds.len() != before {
            self.fold_epoch += 1;
            cx.notify();
        }
    }

    pub(super) fn fold_all(&mut self, cx: &mut Context<Self>) {
        let rope = self.rope().clone();
        self.folds = code_model::display::all_fold_regions(&rope, self.tab_size(cx))
            .into_iter()
            .map(|(h, l)| code_model::display::fold_for(&rope, h, l))
            .collect();
        self.folds_changed(cx);
    }

    pub(super) fn unfold_all(&mut self, cx: &mut Context<Self>) {
        if !self.folds.is_empty() {
            self.folds.clear();
            self.fold_epoch += 1;
            cx.notify();
        }
    }

    /// Folds or unfolds the region headed by a line (the gutter's arrows).
    pub(super) fn toggle_fold_at(&mut self, line: usize, cx: &mut Context<Self>) {
        let rope = self.rope().clone();
        let end = code_model::Text::line_end(&rope, line);
        if let Some(index) = self.folds.iter().position(|f| f.start == end) {
            self.folds.remove(index);
            self.fold_epoch += 1;
            cx.notify();
            return;
        }
        if let Some((header, last)) = code_model::display::fold_region(&rope, line, self.tab_size(cx), 100_000) {
            self.folds.push(code_model::display::fold_for(&rope, header, last));
            self.folds_changed(cx);
        }
    }

    /// After folding: tidy the list and bring hidden cursors to the header.
    fn folds_changed(&mut self, cx: &mut Context<Self>) {
        code_model::display::normalize(&mut self.folds);
        self.fold_epoch += 1;
        let folds = self.folds.clone();
        let moved: Vec<Selection> = self
            .selections()
            .iter()
            .map(|s| match folds.iter().find(|f| s.head > f.start && s.head <= f.end) {
                Some(f) => Selection::cursor(f.start),
                None => *s,
            })
            .collect();
        if moved != self.selections() {
            self.set_selections(moved, true, cx);
        }
        cx.notify();
    }

    /// Whether a line heads a folded region.
    pub(super) fn folded_at(&self, line: usize) -> bool {
        let end = code_model::Text::line_end(self.rope(), line);
        self.folds.iter().any(|f| f.start == end)
    }

    /// The indentation menu's Convert: every line's indentation, as the
    /// file has it now, rewritten in the chosen indentation (one undo step).
    pub(super) fn convert_indentation(&mut self, cx: &mut Context<Self>) {
        let (from, to) = {
            let document = self.document.read(cx);
            (document.detected_indent(), document.indent)
        };
        let plan = code_model::convert_indentation(self.rope(), &self.selections(), from, to);
        if !plan.edits.is_empty() {
            self.apply_plan(Some(plan), cx);
        }
    }

    /// ⌥Z: word wrap on or off (Settings → Code → Wrap long lines).
    pub(super) fn toggle_wrap(&mut self, cx: &mut Context<Self>) {
        let on = !crate::appearance::settings(cx).code_word_wrap;
        if let Err(error) = crate::appearance::save("codeWordWrap", note_model::settings::SettingValue::Bool(on), cx) {
            log::warn!("code: cannot save word wrap: {error}");
        }
        self.wrap = on;
        self.autoscroll = true;
        cx.refresh_windows();
    }

    /// The window position of the content's top-left (scrolled).
    pub(super) fn content_origin(&self) -> Point<Pixels> {
        let pad = if self.features.grow { px(super::element::GROW_PADDING) } else { px(0.) };
        point(self.bounds.left() + px(self.gutter() + CONTENT_LEFT) - self.scroll.x, self.bounds.top() + pad - self.scroll.y)
    }

    // Commands from the keyboard.

    pub(super) fn command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        if self.completion_key(command, cx) {
            return;
        }
        // Commands for parts the surface turned off do nothing.
        let off = match command {
            Command::Find | Command::Replace | Command::FindNext | Command::FindPrevious | Command::GoToLine => !self.features.find,
            Command::Fold | Command::Unfold | Command::FoldAll | Command::UnfoldAll => !self.features.folding,
            Command::ToggleWordWrap => self.features.wrap.is_some(),
            _ => false,
        };
        if off {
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
                let hover = self.hover.visible();
                if hover {
                    self.hover.hide();
                }
                if hover || self.snippet.take().is_some() || self.signature.dismiss() || self.find.close(window, &self.focus_handle, cx) {
                    cx.notify();
                    return;
                }
                if !self.single_cursor(cx) {
                    // Also Vim's Escape in normal mode with nothing pending:
                    // the pane's (a notebook's command mode, Learn's page).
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
            Command::Fold => self.fold(cx),
            Command::Unfold => self.unfold(cx),
            Command::FoldAll => self.fold_all(cx),
            Command::UnfoldAll => self.unfold_all(cx),
            Command::ToggleWordWrap => self.toggle_wrap(cx),
            Command::ToggleLanguageServers => super::service::toggle(cx),
            Command::NextProblem => self.next_problem(true, cx),
            Command::PreviousProblem => self.next_problem(false, cx),
            Command::UndoSelection => self.undo_selection(cx),
            Command::SelectAllOccurrences => self.select_all_occurrences(cx),
            Command::IndentLines => self.apply_plan(Some(code_model::indent_lines(&rope, &selections, indent)), cx),
            Command::OutdentLines => self.apply_plan(Some(code_model::outdent_lines(&rope, &selections, indent)), cx),
            Command::DeleteWordRight => self.replace_each(
                |_, s| {
                    let end = if s.is_empty() { code_model::movement::word_right(&rope, s.head) } else { s.end() };
                    Some(Change { start: s.start(), end, text: String::new(), cursor: None, anchor: None })
                },
                cx,
            ),
            Command::GoToLine => self.open_go_to_line(window, cx),
            Command::JoinLines => self.apply_plan(code_model::join_lines(&rope, &selections), cx),
            Command::Transpose => self.apply_plan(code_model::transpose(&rope, &selections), cx),
            Command::DeleteToLineStart => self.apply_plan(Some(code_model::delete_to_line_start(&rope, &selections)), cx),
            Command::DeleteToLineEnd => self.apply_plan(Some(code_model::delete_to_line_end(&rope, &selections)), cx),
            Command::JumpToBracket => self.jump_to_bracket(cx),
            Command::ExpandSelection => self.expand_selection(cx),
            Command::ShrinkSelection => {
                if let Some(previous) = self.expansions.pop() {
                    let kept = std::mem::take(&mut self.expansions);
                    self.set_selections(previous, true, cx);
                    self.expansions = kept;
                }
            }
            Command::AddCursorsToLineEnds => {
                let ends = code_model::select_line_ends(&rope, &selections);
                self.set_selections(ends, true, cx);
            }
            Command::SortLines => self.apply_plan(code_model::sort_lines(&rope, &selections), cx),
            Command::UpperCase => self.apply_plan(code_model::case(&rope, &selections, true), cx),
            Command::LowerCase => self.apply_plan(code_model::case(&rope, &selections, false), cx),
            Command::Up | Command::Down | Command::PageUp | Command::PageDown => {}
        }
    }

    /// ⌘⇧L: a selection at every place the selected text (or the word at
    /// the cursor, as a whole word) appears.
    fn select_all_occurrences(&mut self, cx: &mut Context<Self>) {
        let primary = self.primary();
        let rope = self.rope().clone();
        let (needle, whole) = if primary.is_empty() {
            let word = code_model::movement::word_at(&rope, primary.head);
            (rope.byte_slice(word).to_string(), true)
        } else {
            (rope.byte_slice(primary.start()..primary.end()).to_string(), false)
        };
        if needle.is_empty() {
            return;
        }
        let text = rope.to_string();
        let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
        let mut found: Vec<Selection> = text
            .match_indices(needle.as_str())
            .filter(|(at, _)| {
                !whole
                    || !(text[..*at].chars().next_back().is_some_and(is_word)
                        || text[at + needle.len()..].chars().next().is_some_and(is_word))
            })
            .take(10_000)
            .map(|(at, _)| Selection::new(at, at + needle.len()))
            .collect();
        // The one at the cursor stays the primary (last).
        if let Some(index) = found.iter().position(|s| s.start() <= primary.head && primary.head <= s.end()) {
            let current = found.remove(index);
            found.push(current);
        }
        if !found.is_empty() {
            self.set_selections(found, true, cx);
        }
    }

    /// ⌃⌥←/→: by parts of a camelCase or snake_case name.
    fn subword(&mut self, forward: bool, extend: bool, cx: &mut Context<Self>) {
        let rope = self.rope().clone();
        self.move_by(
            extend,
            |_, head, _| {
                (
                    if forward {
                        code_model::movement::subword_right(&rope, head)
                    } else {
                        code_model::movement::subword_left(&rope, head)
                    },
                    None,
                )
            },
            cx,
        );
    }

    /// ⇧⌘\: to the matching bracket, or the end of the enclosing pair.
    fn jump_to_bracket(&mut self, cx: &mut Context<Self>) {
        let language = self.language(cx).id;
        let rope = self.rope().clone();
        let moved: Vec<Selection> = self
            .selections()
            .iter()
            .map(|s| {
                let (from, text) = window_around(&rope, s.head);
                match code_model::jump_to_bracket(&text, s.head - from, language) {
                    Some(at) => Selection::cursor(at + from),
                    None => *s,
                }
            })
            .collect();
        self.set_selections(moved, true, cx);
    }

    /// ⌃⇧⌘→: each selection grows to the next enclosing word, string,
    /// bracket contents, brackets, lines, then the whole file; ⌃⇧⌘← goes back.
    fn expand_selection(&mut self, cx: &mut Context<Self>) {
        let language = self.language(cx).id;
        let rope = self.rope().clone();
        let before = self.selections();
        let grown: Vec<Selection> = before
            .iter()
            .map(|s| {
                let (from, text) = window_around(&rope, s.head);
                let local = Selection::new(s.tail.saturating_sub(from).min(text.len()), s.head.saturating_sub(from).min(text.len()));
                let whole_window = from == 0 && from + text.len() == rope.len_bytes();
                match code_model::expand_selection(&text, local, language) {
                    // Past the window's edges, the whole file.
                    Some(next) if whole_window || (next.start() > 0 && next.end() < text.len()) => {
                        Selection::new(next.start() + from, next.end() + from)
                    }
                    _ => Selection::new(0, rope.len_bytes()),
                }
            })
            .collect();
        if grown == before {
            return;
        }
        let mut stack = std::mem::take(&mut self.expansions);
        stack.push(before);
        self.set_selections(grown, true, cx);
        self.expansions = stack;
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

    /// Rows on screen for the whole text (folds hidden, long lines wrapped).
    pub fn display_rows_for_test(&self) -> usize {
        self.display().row_count(self.rope())
    }

    pub fn go_to_line_for_test(&self) -> Option<Entity<super::goto::GoToLine>> {
        self.goto.bar.clone()
    }

    pub fn scroll_for_test(&self) -> Point<Pixels> {
        self.scroll
    }

    /// Where the editor was last drawn, in window coordinates.
    pub fn bounds_for_test(&self) -> Bounds<Pixels> {
        self.bounds
    }

    pub fn set_scroll_for_test(&mut self, y: Pixels, cx: &mut Context<Self>) {
        self.scroll.y = y.clamp(px(0.), self.max_scroll().y);
        cx.notify();
    }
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
    Fold,
    Unfold,
    FoldAll,
    UnfoldAll,
    ToggleWordWrap,
    ToggleLanguageServers,
    NextProblem,
    PreviousProblem,
    UndoSelection,
    SelectAllOccurrences,
    IndentLines,
    OutdentLines,
    DeleteWordRight,
    GoToLine,
    JoinLines,
    Transpose,
    DeleteToLineStart,
    DeleteToLineEnd,
    JumpToBracket,
    ExpandSelection,
    ShrinkSelection,
    AddCursorsToLineEnds,
    SortLines,
    UpperCase,
    LowerCase,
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
        let root = command!(root, Fold, Command::Fold);
        let root = command!(root, Unfold, Command::Unfold);
        let root = command!(root, FoldAll, Command::FoldAll);
        let root = command!(root, UnfoldAll, Command::UnfoldAll);
        let root = command!(root, ToggleWordWrap, Command::ToggleWordWrap);
        let root = command!(root, ToggleLanguageServers, Command::ToggleLanguageServers);
        let root = command!(root, NextProblem, Command::NextProblem);
        let root = command!(root, PreviousProblem, Command::PreviousProblem);
        let root = command!(root, UndoSelection, Command::UndoSelection);
        let root = command!(root, SelectAllOccurrences, Command::SelectAllOccurrences);
        let root = command!(root, IndentLines, Command::IndentLines);
        let root = command!(root, OutdentLines, Command::OutdentLines);
        let root = command!(root, DeleteWordRight, Command::DeleteWordRight);
        let root = command!(root, GoToLine, Command::GoToLine);
        let root = command!(root, JoinLines, Command::JoinLines);
        let root = command!(root, Transpose, Command::Transpose);
        let root = command!(root, DeleteToLineStart, Command::DeleteToLineStart);
        let root = command!(root, DeleteToLineEnd, Command::DeleteToLineEnd);
        let root = command!(root, JumpToBracket, Command::JumpToBracket);
        let root = command!(root, ExpandSelection, Command::ExpandSelection);
        let root = command!(root, ShrinkSelection, Command::ShrinkSelection);
        let root = command!(root, AddCursorsToLineEnds, Command::AddCursorsToLineEnds);
        let root = command!(root, SortLines, Command::SortLines);
        let root = command!(root, UpperCase, Command::UpperCase);
        let root = command!(root, LowerCase, Command::LowerCase);
        let root = root
            .on_action(cx.listener(|this, _: &SubwordLeft, _, cx| this.subword(false, false, cx)))
            .on_action(cx.listener(|this, _: &SubwordRight, _, cx| this.subword(true, false, cx)))
            .on_action(cx.listener(|this, _: &SelectSubwordLeft, _, cx| this.subword(false, true, cx)))
            .on_action(cx.listener(|this, _: &SelectSubwordRight, _, cx| this.subword(true, true, cx)));
        command!(root, Paste, Command::Paste)
    }

    /// The server's state, for completion's choice between server and words.
    pub(super) fn server_status(&self, cx: &App) -> Status {
        if !self.language_on() {
            return Status::None;
        }
        self.document.read(cx).server.status
    }

    /// Maps an offset valid at `version` to now.
    pub(super) fn carry(&self, offset: usize, version: u64, bias: Bias, cx: &App) -> Option<usize> {
        self.document.read(cx).carry(offset, version, bias)
    }

    pub(super) fn completion_request(
        &self,
        offset: usize,
        trigger: Trigger,
        cx: &App,
    ) -> Option<impl std::future::Future<Output = Option<code_lsp::Versioned<code_lsp::CompletionList>>> + 'static + use<>> {
        if !self.language_on() {
            return None;
        }
        self.document.read(cx).lsp_completion(offset, trigger)
    }
}

/// About 20 KB of text around an offset, from a line start, for rules that
/// read a window (brackets, selections): its start and text.
fn window_around(rope: &Rope, at: usize) -> (usize, String) {
    let from = rope.line_to_byte(rope.byte_to_line(at.saturating_sub(20_000)));
    let to = rope.char_to_byte(rope.byte_to_char((at + 20_000).min(rope.len_bytes())));
    (from, rope.byte_slice(from..to).to_string())
}
