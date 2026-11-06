//! The view's document model: a thin adapter over `editor_core`'s
//! `EditorState` (CodeMirror's state, history and the Electron editor's
//! Markdown commands, ported). Offsets are UTF-8 bytes.

use editor_core::{
    ChangeSpec, EditorState,
    math::{self, MathEdit, MathKey, MathSettings},
    snippet::{ActiveSnippet, move_field},
    commands::{self, group_at, line_range_at},
    input::{self, CompositionPhase, EditorCommand},
    selection::EditorSelection,
    state::{Config, Transaction},
    view::{CommandContext, ViewHooks},
};
use std::ops::Range;

/// A selection range by byte offsets; `anchor` stays put while `head` moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sel {
    pub anchor: u32,
    pub head: u32,
}

impl Sel {
    pub fn caret(pos: u32) -> Self {
        Sel { anchor: pos, head: pos }
    }

    pub fn from(&self) -> u32 {
        self.anchor.min(self.head)
    }

    pub fn to(&self) -> u32 {
        self.anchor.max(self.head)
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    pub fn range(&self) -> Range<u32> {
        self.from()..self.to()
    }
}

pub struct Model {
    state: EditorState,
    /// Increments on every document change (also across `replacing`).
    version: u64,
    /// The last copy that was line-wise (copied with empty selections),
    /// so pasting it back with cursors inserts whole lines.
    linewise_copy: Option<String>,
    /// What each applied transaction did, for state that follows the
    /// document (folds): changes as `(from, to, inserted_len)` in the old
    /// document, and the new selection heads when it set a selection.
    applied: Vec<(Vec<(usize, usize, usize)>, Option<Vec<usize>>)>,
    /// The math typing aids' settings (`src/math/typing.ts`).
    math: MathSettings,
    /// A snippet being filled in (its tab stops), from the math aids.
    snippet: Option<ActiveSnippet>,
    /// The focused bullet's or section's range (`focusBoundary`): typing and
    /// deleting outside it are refused, and selections stay inside it.
    focus_scope: Option<(usize, usize)>,
    /// How the text changed since version `.0`, joined across transactions,
    /// for a view that updates only what changed ([`Self::take_edit`]).
    edit: Option<(u64, markdown::Edit)>,
    /// Each document change's exact edits (offsets in the text before it),
    /// for the note's text CRDT (`crate::text_files`), while a pane records
    /// them ([`Self::record_text_edits`]). `Lost` when too many piled up
    /// untaken: the pane then diffs instead.
    text_edits: TextEdits,
    /// Vim mode's engine (docs/keymaps.md → Vim mode in editors), while it
    /// is on. Every transaction is applied through it ([`Self::apply`]):
    /// typing, IME, paste, the mouse, external and collaborators' edits.
    vim: Option<Box<editor_core::vim::Vim>>,
}

/// The exact edits waiting for the note's text CRDT.
#[derive(Clone, Debug, Default)]
pub enum TextEdits {
    #[default]
    Off,
    /// Each transaction's edits, with its undo history step (so an undo
    /// reaches the CRDT as a flip of the ops it takes back).
    On(Vec<crate::text_files::StepEdit>),
    Lost,
}

/// Untaken edit groups kept before giving up on them.
const TEXT_EDITS_LIMIT: usize = 4096;

impl Model {
    pub fn new(text: String) -> Self {
        Model {
            state: EditorState::new(&text, Config::default()),
            version: 0,
            linewise_copy: None,
            applied: Vec::new(),
            math: MathSettings::default(),
            snippet: None,
            focus_scope: None,
            edit: None,
            text_edits: TextEdits::Off,
            vim: None,
        }
    }

    /// Starts recording each change's exact edits for [`Self::take_text_edits`].
    pub fn record_text_edits(&mut self) {
        if matches!(self.text_edits, TextEdits::Off) {
            self.text_edits = TextEdits::On(Vec::new());
        }
    }

    /// The changes made since the last call, each as edits in the text
    /// before it; `Lost` when they can't be known (too many untaken).
    pub fn take_text_edits(&mut self) -> TextEdits {
        match &mut self.text_edits {
            TextEdits::Off => TextEdits::Off,
            TextEdits::On(groups) => TextEdits::On(std::mem::take(groups)),
            TextEdits::Lost => std::mem::replace(&mut self.text_edits, TextEdits::On(Vec::new())),
        }
    }

    /// A model whose version continues from `previous`, so views that cache
    /// by version see the new text as a change; it keeps `previous`'s
    /// settings.
    pub fn replacing(text: String, previous: &Model) -> Self {
        let mut model = Model::new(text);
        model.version = previous.version + 1;
        // The whole text was replaced, outside any edit the shared text
        // (`text_crdt`) could follow: the next push diffs the texts instead
        // (`NotePane::push_typing`). Starting from no edits made the next
        // key's edit land on the old text, and the CRDT panicked.
        if !matches!(previous.text_edits, TextEdits::Off) {
            model.text_edits = TextEdits::Lost;
        }
        model.state.reconfigure(previous.state.config().clone());
        model.math = previous.math.clone();
        model
    }

    /// A model over `text` driven by a Vim engine (tests).
    #[cfg(test)]
    pub fn with_vim(text: &str, insert: bool) -> Self {
        let mut model = Model::new(text.to_owned());
        model.set_vim(true, insert);
        model
    }

    /// Takes the editor settings (`autoPair` and the math switches), as
    /// `MarkdownEditor` rebuilds its extensions when they change.
    pub fn configure(&mut self, auto_pair: bool, math: &note_model::settings::MathSwitches) {
        if self.state.config().auto_pair != auto_pair {
            self.state.reconfigure(Config { auto_pair, ..self.state.config().clone() });
        }
        let settings = MathSettings {
            snippets: math.snippets,
            auto_expand: math.auto_expand,
            pairs: math.pairs,
            auto_fraction: math.auto_fraction,
            auto_subscript: math.auto_subscript,
            matrix_shortcuts: math.matrix_shortcuts,
            tab_out: math.tab_out,
            selection_shortcuts: math.selection_shortcuts,
            entries: std::mem::take(&mut self.math.entries),
        };
        self.math = settings;
    }

    /// Drains what transactions applied since the last call.
    pub fn take_applied(&mut self) -> Vec<(Vec<(usize, usize, usize)>, Option<Vec<usize>>)> {
        std::mem::take(&mut self.applied)
    }

    /// How the text changed since the version returned with it: the edits
    /// since the last call, joined. `None` if it hasn't changed (a model
    /// made by [`Self::replacing`] starts with none).
    pub fn take_edit(&mut self) -> Option<(u64, markdown::Edit)> {
        self.edit.take()
    }

    /// The text, shared.
    pub fn text_arc(&self) -> std::sync::Arc<str> {
        self.state.text_arc()
    }

    /// The tree, shared.
    pub fn tree_arc(&self) -> std::sync::Arc<markdown::Tree> {
        self.state.tree_arc()
    }

    /// The changes of the last transaction not yet taken, without draining.
    pub fn last_changes(&self) -> Option<&[(usize, usize, usize)]> {
        self.applied.last().map(|(changes, _)| changes.as_slice())
    }

    pub fn text(&self) -> &str {
        self.state.text()
    }

    /// The syntax tree, parsed once per document version.
    pub fn tree(&self) -> &markdown::Tree {
        self.state.tree()
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn state(&self) -> &EditorState {
        &self.state
    }

    pub fn selections(&self) -> Vec<Sel> {
        self.state
            .selection()
            .ranges()
            .iter()
            .map(|r| Sel {
                anchor: r.anchor() as u32,
                head: r.head() as u32,
            })
            .collect()
    }

    pub fn main_selection(&self) -> Sel {
        let main = self.state.selection().main();
        Sel {
            anchor: main.anchor() as u32,
            head: main.head() as u32,
        }
    }

    /// Applies a math edit, keeping the snippet it starts (if any).
    fn apply_math(&mut self, edit: MathEdit) -> bool {
        let changed = self.apply(edit.tr);
        if let Some(snippet) = edit.snippet {
            self.snippet = snippet;
        }
        changed
    }

    /// Accepts a math `\command` completion option.
    pub fn accept_math_completion(&mut self, completion: &math::MathCompletion, index: usize) -> bool {
        match math::accept_completion(&self.state, completion, index) {
            Some(edit) => self.apply_math(edit),
            None => false,
        }
    }

    /// The math completion for the caret, if `\name` precedes it in math.
    pub fn math_completion(&self) -> Option<math::MathCompletion> {
        let main = self.state.selection().main();
        if !main.is_empty() || self.state.selection().ranges().len() != 1 {
            return None;
        }
        math::math_completion(&self.state, main.head())
    }

    /// The active snippet's field ranges, for drawing (`.cm-snippetField`).
    pub fn snippet_fields(&self) -> Vec<Range<u32>> {
        self.snippet
            .as_ref()
            .map(|s| s.ranges.iter().map(|r| r.from as u32..r.to as u32).collect())
            .unwrap_or_default()
    }

    /// Sets the bullet focus range the edits are kept inside (`None` for
    /// the full note).
    pub fn set_focus_scope(&mut self, scope: Option<(usize, usize)>) {
        self.focus_scope = scope;
    }

    /// `focusBoundary`: refuses typing and deleting outside the focus, and
    /// keeps an explicit selection inside its range (mapped through the
    /// transaction's changes).
    fn bound_to_focus(&self, tr: Transaction) -> Option<Transaction> {
        let Some((from, to)) = self.focus_scope.filter(|_| tr.filter) else { return Some(tr) };
        if tr.doc_changed() && (tr.is_user_event("input") || tr.is_user_event("delete")) {
            let mut outside = false;
            tr.changes.iter_changes(
                |_, from_a, to_a, _, _, _| {
                    if from_a < from || to_a > to {
                        outside = true;
                    }
                },
                false,
            );
            if outside {
                return None;
            }
        }
        if tr.selection.is_none() {
            return Some(tr);
        }
        let (lo, hi) = (tr.changes.desc().map_pos(from, -1), tr.changes.desc().map_pos(to, 1));
        let clamp = |pos: usize| pos.clamp(lo, hi.max(lo));
        let selection = tr.new_selection(self.state.selection());
        let ranges = selection.ranges().iter().map(|r| EditorSelection::range(clamp(r.anchor()), clamp(r.head()))).collect();
        let main = selection.main_index();
        Some(tr.with_selection(EditorSelection::create(ranges, main)))
    }

    /// Applies a transaction; returns whether the document changed. With
    /// Vim mode on, through the engine (`Vim::apply`), so it groups undo,
    /// maps its marks and follows the mode (a mouse selection is visual).
    fn apply(&mut self, tr: Transaction) -> bool {
        let Some(tr) = self.bound_to_focus(tr) else { return false };
        let applied = match self.vim.as_deref_mut() {
            Some(vim) => vim.apply(&mut self.state, tr),
            None => self.state.apply(tr),
        };
        if applied.doc_changed()
            && let Some((from, to)) = self.focus_scope
        {
            self.focus_scope = Some((applied.changes.desc().map_pos(from, -1), applied.changes.desc().map_pos(to, 1)));
        }
        if let Some(snippet) = self.snippet.take() {
            self.snippet = snippet.update(&applied, self.state.selection());
        }
        let changed = applied.doc_changed();
        let mut changes = Vec::new();
        if changed {
            applied.changes.iter_changes(
                |_, from_a, to_a, from_b, to_b, _| changes.push((from_a, to_a, to_b - from_b)),
                false,
            );
            if let TextEdits::On(groups) = &mut self.text_edits {
                if groups.len() >= TEXT_EDITS_LIMIT {
                    self.text_edits = TextEdits::Lost;
                } else {
                    let mut edits = Vec::new();
                    applied.changes.iter_changes(|_, start, end, _, _, text| edits.push(text_crdt::Edit { start, end, text: text.to_owned() }), false);
                    groups.push(crate::text_files::StepEdit { edits, step: applied.history_step.clone() });
                }
            }
            let mut first: Option<usize> = None;
            let mut last = (0, 0);
            applied.changes.iter_changed_ranges(
                |from_a, to_a, _, to_b| {
                    first.get_or_insert(from_a);
                    last = (to_a, to_b);
                },
                false,
            );
            // Text changed with no changed range can't be followed: the next
            // `take_edit` starts over from this version.
            self.edit = first.map(|from| {
                let edit = markdown::Edit { from, old_to: last.0, new_to: last.1 };
                match self.edit {
                    Some((base, earlier)) => (base, earlier.then(edit)),
                    None => (self.version, edit),
                }
            });
        }
        let heads = applied.selection.as_ref().map(|selection| {
            selection.ranges().iter().map(|range| range.head()).collect()
        });
        if changed || heads.is_some() {
            self.applied.push((changes, heads));
        }
        if changed {
            self.version += 1;
        }
        changed
    }

    /// Sets the selection from a pointer or programmatic move.
    pub fn set_selection(&mut self, sel: Sel) {
        let len = self.text().len();
        let anchor = (sel.anchor as usize).min(len);
        let head = (sel.head as usize).min(len);
        let tr = self
            .state
            .select(EditorSelection::single(anchor, head))
            .user_event("select.pointer");
        self.apply(tr);
    }

    /// Runs a command closure; `Some(document changed)` when it applied.
    pub fn run_selection_with(&mut self, command: impl FnOnce(&EditorState) -> Option<Transaction>) -> Option<bool> {
        let tr = command(&self.state)?;
        Some(self.apply(tr))
    }

    /// Runs a selection command (`selectNextOccurrence` and the like).
    /// Returns whether it applied.
    pub fn run_selection(&mut self, command: fn(&EditorState) -> Option<Transaction>) -> bool {
        match command(&self.state) {
            Some(tr) => {
                self.apply(tr);
                true
            }
            None => false,
        }
    }

    /// Adds a range and makes it the main one (Mod-click,
    /// `clickAddsSelectionRange`); overlapping ranges merge.
    pub fn add_selection(&mut self, sel: Sel) {
        let len = self.text().len();
        let range = EditorSelection::range((sel.anchor as usize).min(len), (sel.head as usize).min(len));
        let selection = self.state.selection().add_range(range, true);
        let tr = self.state.select(selection).user_event("select.pointer");
        self.apply(tr);
    }

    /// Replaces only the main range (dragging a range Mod-click added).
    pub fn set_main_selection(&mut self, sel: Sel) {
        let len = self.text().len();
        let range = EditorSelection::range((sel.anchor as usize).min(len), (sel.head as usize).min(len));
        let current = self.state.selection();
        let selection = current.replace_range(range, current.main_index());
        let tr = self.state.select(selection).user_event("select.pointer");
        self.apply(tr);
    }

    /// Typed text (not IME composition): the math aids, then pairing and
    /// list repair apply (`input::type_text`).
    pub fn insert(&mut self, text: &str) -> bool {
        let main = self.state.selection().main();
        self.insert_in_range(main.from as u32..main.to as u32, text)
    }

    /// Typed text replacing a range the platform names (the math aids only
    /// when it is the selection).
    pub fn insert_in_range(&mut self, range: Range<u32>, text: &str) -> bool {
        match input::type_text(&self.state, range.start as usize, range.end as usize, text, &self.math) {
            Some(edit) => self.apply_math(edit),
            None => false,
        }
    }

    /// An IME composition change (one undo step for the whole composition).
    pub fn compose(
        &mut self,
        range: Range<u32>,
        text: &str,
        selected: Option<(usize, usize)>,
        start: bool,
    ) -> bool {
        let phase = if start {
            CompositionPhase::Start
        } else {
            CompositionPhase::Update
        };
        match input::compose(
            &self.state,
            range.start as usize,
            range.end as usize,
            text,
            selected,
            phase,
        ) {
            Some(tr) => self.apply(tr),
            None => false,
        }
    }

    /// Replaces the document with `text` outside the undo history (an
    /// external edit, or another view's draft): small separate changes
    /// where the texts differ (`shared-draft.ts`), so local undo maps across
    /// them and a caret between them stays.
    pub fn apply_external(&mut self, text: &str) -> bool {
        match editor_core::diff::draft_update(&self.state, text) {
            Some(tr) => self.apply(tr),
            None => false,
        }
    }

    /// Replaces a range directly (widgets: toggling a checkbox).
    pub fn replace(&mut self, range: Range<u32>, text: &str) -> bool {
        let tr = self
            .state
            .update([ChangeSpec::replace(range.start as usize, range.end as usize, text)])
            .user_event("input");
        self.apply(tr)
    }

    /// Insert template (App.tsx's `insertTemplate`): `text` in place of the
    /// main selection with the caret `caret` bytes into it, as one input
    /// transaction; `header` also replaces the text's first `header.0` bytes
    /// with `header.1` (source mode's merged properties). Returns `None` when
    /// the selection starts inside that header.
    pub fn insert_template(&mut self, text: &str, caret: usize, header: Option<(usize, &str)>) -> Option<bool> {
        let main = self.state.selection().main();
        let (from, to) = (main.from, main.to);
        let mut specs = Vec::new();
        let mut at = from + caret;
        if let Some((end, header)) = header {
            if from < end {
                return None;
            }
            specs.push(ChangeSpec::replace(0, end, header));
            at = from - end + header.len() + caret;
        }
        specs.push(ChangeSpec::replace(from, to, text));
        let tr = self.state.update(specs).with_cursor(at).user_event("input");
        Some(self.apply(tr))
    }

    /// Runs a key command. Returns `(handled, document changed)`.
    /// `collapsed` and `focus` are the view's folds and bullet focus, which
    /// list commands consult (where Enter puts a new item, what Tab may move).
    pub fn command(
        &mut self,
        command: EditorCommand,
        view: &dyn ViewHooks,
        collapsed: &[editor_core::view::FoldRegion],
        focus: Option<editor_core::view::FocusTarget>,
    ) -> (bool, bool) {
        // The math keymap and snippet fields come first (`Prec.highest`).
        let field = |forward: bool, model: &Model| {
            let snippet = model.snippet.as_ref()?;
            if forward && !snippet.has_next() || !forward && !snippet.has_prev() {
                return None;
            }
            move_field(&model.state, snippet, forward)
        };
        match command {
            EditorCommand::Tab | EditorCommand::ShiftTab => {
                if let Some((tr, next)) = field(command == EditorCommand::Tab, self) {
                    let changed = self.apply(tr);
                    self.snippet = next;
                    return (true, changed);
                }
            }
            EditorCommand::SimplifySelection if self.snippet.is_some() => {
                self.snippet = None;
                return (true, false);
            }
            _ => {}
        }
        let key = match command {
            EditorCommand::Tab => Some(MathKey::Tab),
            EditorCommand::Backspace => Some(MathKey::Backspace),
            EditorCommand::Enter => Some(MathKey::Enter),
            EditorCommand::ShiftEnter => Some(MathKey::Row),
            _ => None,
        };
        if let Some(edit) = key.and_then(|key| math::key(&self.state, &self.math, key)) {
            return (true, self.apply_math(edit));
        }
        let ctx = CommandContext { view, focus, collapsed_folds: collapsed };
        match input::run_command(&self.state, command, &ctx) {
            Some(tr) => (true, self.apply(tr)),
            None => (false, false),
        }
    }

    pub fn copy(&mut self) -> Option<String> {
        let copied = commands::copied(&self.state);
        if copied.text.is_empty() {
            return None;
        }
        self.linewise_copy = copied.linewise.then(|| copied.text.clone());
        Some(copied.text)
    }

    pub fn cut(&mut self) -> Option<String> {
        let (copied, tr) = commands::cut(&self.state)?;
        self.linewise_copy = copied.linewise.then(|| copied.text.clone());
        self.apply(tr);
        Some(copied.text)
    }

    pub fn paste(&mut self, text: &str) -> bool {
        match input::paste(&self.state, text, self.linewise_copy.as_deref()) {
            Some(tr) => self.apply(tr),
            None => false,
        }
    }

    // ----- Vim mode -------------------------------------------------------

    pub fn vim(&self) -> Option<&editor_core::vim::Vim> {
        self.vim.as_deref()
    }

    /// Turns the engine on (in insert mode with `insert`) or off.
    pub fn set_vim(&mut self, on: bool, insert: bool) {
        match (on, self.vim.is_some()) {
            (true, false) => self.vim = Some(Box::new(crate::vim_mode::new_vim(&self.state, insert))),
            (false, true) => self.vim = None,
            _ => {}
        }
    }

    /// Applies a whole transaction the view made (a line command); whether
    /// the text changed.
    pub fn apply_edit(&mut self, tr: Transaction) -> bool {
        self.apply(tr)
    }

    /// Back to Vim's normal mode without a key (after a command on a visual
    /// selection), the cursor on a grapheme.
    pub fn vim_enter_normal(&mut self) {
        let Some(vim) = self.vim.as_deref_mut() else { return };
        if let Some(fix) = vim.enter_normal(&self.state) {
            self.apply(fix);
        }
    }

    /// Into Vim's insert mode without a key, as focusing a text field does
    /// (a host moving focus into the box to type: Learn's Tab and `i`).
    pub fn vim_enter_insert(&mut self) {
        let Some(vim) = self.vim.as_deref_mut() else { return };
        if !vim.mode().is_insert() {
            vim.enter_insert(&self.state);
        }
    }

    /// Takes the engine (a model replacing this one keeps its registers).
    pub fn take_vim(&mut self) -> Option<Box<editor_core::vim::Vim>> {
        self.vim.take()
    }

    /// Gives this model the engine of the one it replaced, in the same
    /// mode, with its session and pending keys started over on this text.
    pub fn put_vim(&mut self, vim: Option<Box<editor_core::vim::Vim>>) {
        self.vim = vim;
        let Some(vim) = self.vim.as_deref_mut() else { return };
        // Its marks are the old text's (a sent message's `^` and `.`).
        vim.text_replaced(&self.state);
        let insert = vim.mode().is_insert();
        let fix = vim.enter_normal(&self.state);
        if insert {
            vim.enter_insert(&self.state);
        } else if let Some(fix) = fix {
            self.apply(fix);
        }
    }

    /// Runs `run` on the engine with this model's typing pipeline (math
    /// aids, pairing, list repair) as the host's, then applies its
    /// transactions in order. `None` with Vim mode off; else the outcome
    /// and whether the document changed.
    pub fn vim_run(
        &mut self,
        clipboard: &dyn Fn() -> Option<String>,
        visible: Option<(usize, usize)>,
        run: impl FnOnce(&mut editor_core::vim::Vim, &EditorState, &dyn editor_core::vim::VimHost) -> editor_core::vim::Outcome,
    ) -> Option<(editor_core::vim::Outcome, bool)> {
        self.vim_run_in(clipboard, visible, None, run)
    }

    /// [`Self::vim_run`] with the view's side of the host: its key commands
    /// (folds, bullet focus and wrapped rows, for a macro's replayed
    /// insert-mode keys) and display-line moves (`gj` `gk`).
    pub fn vim_run_in(
        &mut self,
        clipboard: &dyn Fn() -> Option<String>,
        visible: Option<(usize, usize)>,
        view: Option<VimView<'_>>,
        run: impl FnOnce(&mut editor_core::vim::Vim, &EditorState, &dyn editor_core::vim::VimHost) -> editor_core::vim::Outcome,
    ) -> Option<(editor_core::vim::Outcome, bool)> {
        let math = &self.math;
        let type_text = |state: &EditorState, text: &str| {
            let main = state.selection().main();
            input::type_text(state, main.from, main.to, text, math).map(|edit| edit.tr)
        };
        let editor_command = view.as_ref().map(|view| {
            move |state: &EditorState, command: EditorCommand| {
                let key = match command {
                    EditorCommand::Tab => Some(MathKey::Tab),
                    EditorCommand::Backspace => Some(MathKey::Backspace),
                    EditorCommand::Enter => Some(MathKey::Enter),
                    EditorCommand::ShiftEnter => Some(MathKey::Row),
                    _ => None,
                };
                if let Some(edit) = key.and_then(|key| math::key(state, math, key)) {
                    return Some(edit.tr);
                }
                let ctx = CommandContext { view: view.hooks, focus: view.focus, collapsed_folds: view.collapsed };
                input::run_command(state, command, &ctx)
            }
        });
        let mut host = crate::vim_mode::Host::new(clipboard, visible);
        host.type_text = Some(&type_text);
        if let Some(f) = &editor_command {
            host.editor_command = Some(f);
        }
        host.display_line_move = view.as_ref().and_then(|view| view.display_line_move);
        let vim = self.vim.as_deref_mut()?;
        crate::vim_app::prepare(vim);
        let mut outcome = run(vim, &self.state, &host);
        crate::vim_app::settle(vim);
        let mut changed = false;
        for tr in std::mem::take(&mut outcome.transactions) {
            changed |= self.apply(tr);
        }
        Some((outcome, changed))
    }

    /// The word (or punctuation group) at `pos`, for double click.
    pub fn word_at(&self, pos: u32) -> Range<u32> {
        let range = group_at(&self.state, pos as usize, 1);
        range.from as u32..range.to as u32
    }

    /// The line at `pos` with its newline, for triple click.
    pub fn line_at(&self, pos: u32) -> Range<u32> {
        let range = line_range_at(&self.state, pos as usize);
        range.from as u32..range.to as u32
    }
}

/// The note view's side of the Vim engine's host ([`Model::vim_run_in`]).
pub struct VimView<'a> {
    pub hooks: &'a dyn ViewHooks,
    pub collapsed: &'a [editor_core::view::FoldRegion],
    pub focus: Option<editor_core::view::FocusTarget>,
    pub display_line_move: Option<&'a dyn Fn(&EditorState, usize, bool, usize) -> Option<usize>>,
}

#[cfg(test)]
mod vim_tests {
    //! The note editor's Vim wiring: the host's own transactions (typing,
    //! paste, the mouse, external edits) go through the engine.
    use super::*;

    #[test]
    fn a_replaced_text_loses_its_edits_so_the_shared_text_diffs() {
        let mut model = Model::new("old words".to_owned());
        model.record_text_edits();
        let mut model = Model::replacing("new".to_owned(), &model);
        assert!(matches!(model.take_text_edits(), TextEdits::Lost));
        assert!(matches!(model.take_text_edits(), TextEdits::On(ref g) if g.is_empty()));
    }
    use editor_core::vim::{Mode, parse_keys};

    fn keys(model: &mut Model, notation: &str) -> bool {
        let mut changed = false;
        for key in parse_keys(notation).unwrap() {
            let (outcome, c) = model.vim_run(&|| None, None, |vim, state, host| vim.handle_key(state, key, host)).unwrap();
            changed |= c;
            // A key passed to the editor in insert mode is typed, as the
            // platform's text input would.
            if let Some(pass) = outcome.pass
                && let Some(ch) = pass.keys[0].plain_char()
                && model.vim().unwrap().mode().is_insert()
            {
                changed |= model.insert(&ch.to_string());
            }
        }
        changed
    }

    #[test]
    fn typing_goes_through_the_engine() {
        let mut model = Model::with_vim("world", false);
        assert_eq!(model.vim().unwrap().mode(), Mode::Normal);
        keys(&mut model, "ihello <Esc>");
        assert_eq!(model.text(), "hello world");
        assert_eq!(model.vim().unwrap().mode(), Mode::Normal);
        // The insert session, typed through the model, is one undo step:
        // only the engine's apply groups it.
        keys(&mut model, "u");
        assert_eq!(model.text(), "world");
        keys(&mut model, "0dw");
        assert_eq!(model.text(), "");
    }

    #[test]
    fn paste_and_external_edits_map_marks() {
        let mut model = Model::with_vim("one two", false);
        keys(&mut model, "wma0");
        // A paste at the start and an external edit move the mark with the text.
        model.paste("zero ");
        model.apply_external("zero one two three");
        keys(&mut model, "`a");
        assert_eq!(model.main_selection().head as usize, "zero one ".len());
    }

    #[test]
    fn a_mouse_selection_is_visual() {
        let mut model = Model::with_vim("alpha beta", false);
        model.set_selection(Sel { anchor: 0, head: 5 });
        assert_eq!(model.vim().unwrap().mode(), Mode::Visual);
        keys(&mut model, "d");
        assert_eq!(model.text(), " beta");
        assert_eq!(model.vim().unwrap().mode(), Mode::Normal);
    }

    #[test]
    fn the_composer_starts_in_insert() {
        let mut model = Model::with_vim("", true);
        assert_eq!(model.vim().unwrap().mode(), Mode::Insert);
        keys(&mut model, "hi<Esc>");
        assert_eq!(model.text(), "hi");
        assert_eq!(model.vim().unwrap().mode(), Mode::Normal);
    }

    #[test]
    fn a_replacing_model_keeps_the_mode() {
        let mut model = Model::with_vim("", true);
        let vim = model.take_vim();
        let mut next = Model::replacing(String::new(), &model);
        next.put_vim(vim);
        assert_eq!(next.vim().unwrap().mode(), Mode::Insert);
        keys(&mut next, "ok<Esc>u");
        assert_eq!(next.text(), "");
    }

    #[test]
    fn off_is_untouched() {
        let mut model = Model::new("abc".into());
        assert!(model.vim_run(&|| None, None, |vim, state, host| vim.handle_key(state, editor_core::vim::Key::char('x'), host)).is_none());
        assert!(model.insert("d"));
        assert_eq!(model.text(), "dabc");
    }
}
