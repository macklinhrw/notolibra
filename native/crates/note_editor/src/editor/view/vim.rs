//! Vim mode in the note editor (docs/keymaps.md → Vim mode in editors), and
//! with it in the chat composer and every note box another view embeds.
//!
//! Keys reach [`NoteEditor::vim_keystroke`] from `crate::vim_mode`'s
//! interceptor, before the editor's bindings and text input. The engine's
//! transactions, like the editor's own, are applied through
//! `Model::apply`, which hands each to `Vim::apply`.

use super::*;
use crate::vim_mode::{self, Answer, Gate, PromptKind};
use editor_core::vim::{CursorShape, HistoryKind, HostOption, HostRequest, Message, Mode, Outcome, ScreenPos, Scroll, Vim, VimHost};
use gpui::{AnyElement, Div, Keystroke, Stateful, WeakEntity};

actions!(
    note_editor,
    [
        ToggleTask,
        MoveLineUp,
        MoveLineDown,
        FoldHere,
        UnfoldHere,
        ToggleFoldHere,
        FoldAll,
        UnfoldAll,
        ToggleComment,
        ReadingDown,
        ReadingUp,
        ReadingHalfDown,
        ReadingHalfUp,
        ReadingTop,
        ReadingBottom,
    ]
);

/// What the editor keeps for Vim mode beside the model's engine.
#[derive(Default)]
pub(super) struct VimState {
    pub ui: vim_mode::VimUi,
    /// Starts in insert mode (the chat composer).
    pub starts_insert: bool,
    /// Enter in normal mode is the host's (the chat composer sends).
    pub enter_passes: bool,
    /// Where Escape in normal mode sends focus (the pane holding the editor).
    pub escape_focus: Option<FocusHandle>,
    /// What is above the editor (the chat's timeline over its composer):
    /// `k` on the first line in normal mode moves focus there, and the `k`
    /// goes on to it.
    pub up_focus: Option<FocusHandle>,
    /// The host draws the mode badge (the chat composer's footer): the
    /// editor's own line shows only while it has a prompt or message.
    pub hosted_badge: bool,
    /// The note's file and how many of its lines come before the editor's
    /// text (its frontmatter), for `:e`, `:r`, the shell and global marks.
    pub file: Option<(std::path::PathBuf, usize)>,
}

impl NoteEditor {
    /// Hands this editor's keys to it first while Vim mode is on.
    pub(super) fn register_vim(focus: &FocusHandle, editor: WeakEntity<NoteEditor>) {
        vim_mode::register(focus, move |keystroke, window, cx| {
            editor.update(cx, |editor, cx| editor.vim_keystroke(keystroke, window, cx)).unwrap_or(vim_mode::EditorKey::Own)
        });
    }

    /// Starts this editor in insert mode in Vim mode (the chat composer:
    /// typing a message just works).
    pub fn set_vim_starts_insert(&mut self, insert: bool) {
        self.vim.starts_insert = insert;
    }

    /// Into insert mode now (Vim mode on; nothing otherwise): a host moving
    /// focus here to type (Learn's Tab and `i`).
    pub fn vim_enter_insert(&mut self, cx: &mut Context<Self>) {
        // A box not drawn yet has no engine: make it now.
        self.sync_vim(cx);
        self.model.vim_enter_insert();
        cx.notify();
    }

    /// Enter in normal mode goes to the host (the chat composer sends).
    pub fn set_vim_enter_passes(&mut self, passes: bool) {
        self.vim.enter_passes = passes;
    }

    /// What `k` on the first line in normal mode moves focus up to.
    pub fn set_vim_up_focus(&mut self, focus: FocusHandle) {
        self.vim.up_focus = Some(focus);
    }

    /// Where a second Escape (normal mode, nothing pending) sends focus.
    pub fn set_vim_escape_focus(&mut self, focus: FocusHandle) {
        self.vim.escape_focus = Some(focus);
    }

    /// The host draws the mode badge ([`Self::vim_badge`]).
    pub fn set_vim_hosted_badge(&mut self, hosted: bool) {
        self.vim.hosted_badge = hosted;
    }

    /// The note's file, and the lines of it before the editor's text (the
    /// frontmatter the note pane keeps), for `:e`, `:r` and global marks.
    pub fn set_vim_file(&mut self, file: Option<std::path::PathBuf>, lines_before: usize) {
        self.vim.file = file.map(|f| (f, lines_before));
    }

    /// The `:s///c` match asked about, for verification runs.
    pub fn vim_confirm_for_test(&self) -> Option<(usize, usize)> {
        self.vim.ui.confirm
    }

    /// The mode badge, for a host's footer; `None` with Vim mode off.
    pub fn vim_badge(&self) -> Option<(::ui::Badge, String)> {
        let vim = self.model.vim()?;
        Some((vim_mode::badge(vim), vim_mode::status_text(vim, None)))
    }

    /// The mode, for verification runs.
    pub fn vim_mode_for_test(&self) -> Option<Mode> {
        self.model.vim().map(|vim| vim.mode())
    }

    /// Whether the `/` `?` `:` prompt is open, for verification runs.
    pub fn vim_prompt_open_for_test(&self) -> bool {
        self.vim.ui.prompt.is_some()
    }

    /// The last message, for verification runs.
    pub fn vim_message_for_test(&self) -> Option<String> {
        self.vim.ui.message.as_ref().map(|m| m.text().to_owned())
    }

    /// The prompt's field, for verification runs.
    pub fn vim_prompt_for_test(&self) -> Option<Entity<::ui::TextInput>> {
        self.vim.ui.prompt.as_ref().map(|p| p.input.clone())
    }

    /// Follows the app's mode: the engine is made when Vim mode turns on
    /// (normal mode, or insert for the composer) and dropped when it turns
    /// off. Reading view has none (it takes no text). Whether it is on.
    pub(super) fn sync_vim(&mut self, cx: &App) -> bool {
        let on = vim_mode::enabled(cx) && self.mode != ViewMode::Reading;
        self.model.set_vim(on, self.vim.starts_insert);
        if !on && (self.vim.ui.prompt.is_some() || self.vim.ui.message.is_some() || self.vim.ui.highlight.is_some()) {
            self.vim.ui = Default::default();
        }
        on
    }

    /// The editor's popups and in-place editors, whose keys stay theirs.
    fn vim_popup_open(&self) -> bool {
        self.cell.is_some()
            || self.completion.is_some()
            || self.slash.is_some()
            || self.mention.is_some()
            || self.math_completion.is_some()
            || self.media.ui.resizing()
    }

    /// A key, before the bindings: what the engine did with it.
    fn vim_keystroke(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> vim_mode::EditorKey {
        use vim_mode::EditorKey;
        if !self.sync_vim(cx) {
            // Reading view: the app's keys, as in any view.
            return EditorKey::Off;
        }
        let Some(key) = vim_mode::key_of(keystroke) else { return EditorKey::Own };
        let Some(vim) = self.model.vim() else { return EditorKey::Own };
        let gate = Gate { composing: self.marked.is_some(), popup: self.vim_popup_open(), enter_passes: self.vim.enter_passes };
        // `:s///c` waits for its answer: every key is the engine's.
        let pending = !vim.pending_keys().is_empty() || self.vim.ui.confirm.is_some();
        if !vim_mode::engine_sees(&key, vim.mode(), pending, gate) {
            return EditorKey::Own;
        }
        // ⌃C in the chat composer's normal mode, with nothing pending, is
        // the chat's Stop (docs/keymaps.md → Chat), not a second Escape.
        if self.vim.enter_passes
            && key.ctrl
            && !key.alt
            && !key.cmd
            && key.code == editor_core::vim::KeyCode::Char('c')
            && vim.mode() == Mode::Normal
            && vim.pending_keys().is_empty()
        {
            return EditorKey::App(vec![key]);
        }
        let plain_k = key.code == editor_core::vim::KeyCode::Char('k') && !key.ctrl && !key.alt && !key.cmd;
        if plain_k
            && vim.mode() == Mode::Normal
            && vim.pending_keys().is_empty()
            && let Some(up) = self.vim.up_focus.clone()
        {
            let state = self.model.state();
            if state.doc().line_at(self.model.main_selection().head as usize).number == 1 {
                window.focus(&up, cx);
                return EditorKey::App(vec![key]);
            }
        }
        // `gg` on the first line and `G` on the last go on to what is above
        // (the chat's first and last message, from its composer), where
        // they had nothing to move (Macklin, November 3, 2026: "gg and G
        // don't always work" in the chat: focus was in the composer).
        if let Some(up) = self.vim.up_focus.clone()
            && let Some(vim) = self.model.vim()
            && vim.mode() == Mode::Normal
            && !key.ctrl
            && !key.alt
            && !key.cmd
        {
            let pending = vim.pending_keys().to_vec();
            let doc = self.model.state().doc();
            let line = doc.line_at(self.model.main_selection().head as usize).number;
            let last = doc.line_at(doc.len()).number;
            let big_g = key.code == editor_core::vim::KeyCode::Char('G') || (key.code == editor_core::vim::KeyCode::Char('g') && key.shift);
            let small_g = key.code == editor_core::vim::KeyCode::Char('g') && !key.shift;
            let gg = small_g
                && pending.len() == 1
                && pending[0].code == editor_core::vim::KeyCode::Char('g')
                && !pending[0].shift
                && !pending[0].ctrl;
            if (big_g && pending.is_empty() && line == last) || (gg && line == 1) {
                if gg {
                    // The engine's pending `g` goes.
                    let _ = self.run_vim(cx, |vim, state, host| vim.handle_key(state, editor_core::vim::Key::esc(), host));
                }
                window.focus(&up, cx);
                return EditorKey::App(if gg { vec![key, key] } else { vec![key] });
            }
        }
        let Some((outcome, changed)) = self.run_vim(cx, |vim, state, host| vim.handle_key(state, key, host)) else { return EditorKey::Own };
        self.marked = None;
        let pass = outcome.pass.clone();
        if self.vim_outcome(outcome, changed, window, cx) {
            return EditorKey::Taken;
        }
        match pass {
            Some(pass) if pass.to == editor_core::vim::PassTo::App => EditorKey::App(pass.keys),
            _ => EditorKey::Own,
        }
    }

    /// Runs the engine with this editor as its host: the clipboard, the
    /// lines in view, the model's typing, and the view's key commands (its
    /// folds, bullet focus and wrapped rows, which a macro's replayed
    /// insert-mode keys go through) and display-line moves (`gj` `gk`).
    fn run_vim(
        &mut self,
        cx: &App,
        run: impl FnOnce(&mut Vim, &editor_core::EditorState, &dyn VimHost) -> Outcome,
    ) -> Option<(Outcome, bool)> {
        let visible = self.visible_lines();
        let (collapsed, focus) = self.command_context();
        let hooks = Hooks { lines: &self.lines, layouts: &self.layouts, atomic: &self.atomic };
        let laid_out = self.model.text().len();
        let rows = |state: &editor_core::EditorState, pos: usize, down: bool, count: usize| -> Option<usize> {
            // Only the text the view laid out (not a replay's scratch).
            if state.doc().len() != laid_out || hooks.layouts.len() != hooks.lines.len() {
                return None;
            }
            let pos = pos as u32;
            let index = hooks.line_index(pos);
            let layout = hooks.layouts.get(index)?;
            let x = layout.caret(pos.checked_sub(hooks.lines[index].start)?).1;
            hooks.vertical_target(pos, x, down, count.max(1)).map(|t| t as usize)
        };
        let view = super::super::model::VimView { hooks: &hooks, collapsed: &collapsed, focus, display_line_move: Some(&rows) };
        let clipboard = || vim_mode::read_clipboard(cx);
        self.model.vim_run_in(&clipboard, visible, Some(view), run)
    }

    /// Applies what the engine asked for; true when it took the key.
    fn vim_outcome(&mut self, outcome: Outcome, changed: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let taken = outcome.pass.is_none();
        if !outcome.requests.iter().any(|r| matches!(r, HostRequest::ConfirmPrompt { .. })) {
            self.vim.ui.confirm = None;
        }
        match outcome.message {
            Some(message) => self.vim.ui.message = Some(message),
            None if taken => self.vim.ui.message = None,
            None => {}
        }
        if changed {
            self.changed(cx);
        } else if taken {
            self.selection_changed(cx);
        }
        for request in outcome.requests {
            self.vim_request(request, window, cx);
        }
        taken
    }

    fn vim_request(&mut self, request: HostRequest, window: &mut Window, cx: &mut Context<Self>) {
        // `:s///c`, `:e`, `:r`, the shell, `q:` and global marks.
        if vim_mode::handle_request(self, &request, window, cx) {
            cx.notify();
            return;
        }
        match request {
            HostRequest::SetClipboard(text) => vim_mode::write_clipboard(text, cx),
            HostRequest::SearchPrompt { forward } => self.open_vim_prompt(PromptKind::Search { forward }, "", window, cx),
            HostRequest::CommandLine { initial } => self.open_vim_prompt(PromptKind::Command, &initial, window, cx),
            HostRequest::Scroll(scroll) => self.vim_scroll(scroll, window, cx),
            // The note pane's ⌘S; a composer or answer box has nothing to save.
            HostRequest::Save => {
                if !vim_mode::dispatch("notes::Save", window, cx) {
                    self.vim.ui.message = Some(Message::Error("E32: Nothing to save here (only notes are saved)".into()));
                }
            }
            HostRequest::Close { .. } => {
                if !vim_mode::dispatch("pane::CloseTab", window, cx) {
                    self.vim.ui.message = Some(Message::Error("E444: Nothing to close here".into()));
                }
            }
            // `=`: list items to their parent's text column.
            HostRequest::Format { first_line, last_line } => self.reindent_lists(first_line, last_line, cx),
            HostRequest::Highlight(query) => self.vim.ui.highlight = query,
            HostRequest::SetOption(option, _) => {
                let name = match option {
                    HostOption::Wrap => "wrap",
                    HostOption::Number => "number",
                    HostOption::RelativeNumber => "relativenumber",
                };
                self.vim.ui.message =
                    Some(Message::Error(format!("E518: Notes have no '{name}' option (they always wrap, without line numbers)")));
            }
            other => log::debug!("vim: unhandled host request {other:?}"),
        }
        cx.notify();
    }

    fn open_vim_prompt(&mut self, kind: PromptKind, initial: &str, window: &mut Window, cx: &mut Context<Self>) {
        let editor = cx.weak_entity();
        self.vim.ui.open_prompt(
            kind,
            initial,
            move |answer, window, cx| {
                let _ = editor.update(cx, |editor, cx| editor.vim_answer(answer, window, cx));
            },
            window,
            cx,
        );
        let history = if kind == PromptKind::Command { HistoryKind::Command } else { HistoryKind::Search };
        let editor = cx.weak_entity();
        let recall = vim_mode::recall_from(history, move |cx, read| editor.upgrade().and_then(|e| e.read(cx).model.vim().and_then(read)));
        self.vim.ui.set_recall(recall, cx);
    }

    /// The prompt's Enter or Escape.
    fn vim_answer(&mut self, answer: Answer, window: &mut Window, cx: &mut Context<Self>) {
        self.vim.ui.prompt = None;
        window.focus(&self.focus_handle, cx);
        // `:split`, `:tabnew` and the app's other commands (`vim_layer::command`).
        let mut app_error = None;
        let app = matches!(&answer, Answer::Submit(PromptKind::Command, line) if crate::vim_layer::editor_command(line, window, cx, &mut app_error));
        let answer = if app { Answer::Cancel } else { answer };
        let result = self.run_vim(cx, |vim, state, host| match &answer {
            Answer::Submit(PromptKind::Search { .. }, text) => vim.submit_search(state, text, host),
            Answer::Submit(PromptKind::Command, text) => vim.submit_command_line(state, text, host),
            Answer::Submit(PromptKind::Page, _) => vim.cancel_prompt(state),
            Answer::Cancel => vim.cancel_prompt(state),
        });
        if let Some((outcome, changed)) = result {
            self.vim_outcome(outcome, changed, window, cx);
        }
        if let Some(error) = app_error {
            self.vim.ui.message = Some(Message::Error(error));
        }
        cx.notify();
    }

    /// The editor's Escape binding (`SimplifySelection`): collapses
    /// cursors and closes the find bar as without Vim; in normal mode with
    /// nothing of that to do it returns focus to the pane (§4.3).
    pub(super) fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let used = self.vim_popup_open()
            || self.search_panel.is_some()
            || self.model.selections().len() > 1
            || !self.model.main_selection().is_empty();
        let mode = self.model.vim().map(|vim| vim.mode());
        self.exec(EditorCommand::SimplifySelection, cx);
        if vim_mode::escape_returns_focus(mode, used)
            && let Some(focus) = self.vim.escape_focus.clone()
        {
            window.focus(&focus, cx);
        }
    }

    /// The first and last logical lines (1-based) in view.
    fn visible_lines(&self) -> Option<(usize, usize)> {
        if self.layouts.is_empty() || self.tops.len() != self.lines.len() || self.bounds.size.height <= px(0.) {
            return None;
        }
        let top = self.bounds.top() - self.text_origin.y;
        let bottom = self.bounds.bottom() - self.text_origin.y - self.vim_line_height();
        let first = self.tops.partition_point(|t| *t < top).min(self.lines.len() - 1);
        let last = self.tops.partition_point(|t| *t < bottom).saturating_sub(1).max(first).min(self.lines.len() - 1);
        let doc = self.model.state().doc();
        Some((doc.line_at(self.lines[first].start as usize).number, doc.line_at(self.lines[last].start as usize).number))
    }

    /// ⌃E ⌃Y ⌃D ⌃U ⌃F ⌃B and `zt` `zz` `zb`, smoothly
    /// (`app_core::key_scroll`); the cursor has already moved.
    fn vim_scroll(&mut self, scroll: Scroll, window: &mut Window, cx: &mut Context<Self>) {
        let viewport = self.bounds.size.height - self.vim_line_height();
        let max = (self.content_height() - self.bounds.size.height).max(px(0.));
        let by = match scroll {
            Scroll::Lines(n) => self.metrics.line_height * n as f32,
            Scroll::Cursor(at) => {
                let Some((caret, height)) = self.caret_rect(self.model.main_selection().head) else { return };
                let top = caret.y + px(self.pad().0) + self.header_height();
                let y = match at {
                    ScreenPos::Top => top,
                    ScreenPos::Center => top - (viewport - height) / 2.,
                    ScreenPos::Bottom => top + height - viewport,
                };
                self.key_scroll.stop();
                self.autoscroll = false;
                y.clamp(px(0.), max) - self.scroll_y
            }
        };
        app_core::key_scroll::scroll(self, point(px(0.), by), window, cx);
    }

    /// The Vim line's height when it shows (room the text keeps below).
    pub(super) fn vim_line_height(&self) -> Pixels {
        if self.vim_line_shows() { px(vim_mode::STATUS_HEIGHT) } else { px(0.) }
    }

    fn vim_line_shows(&self) -> bool {
        self.model.vim().is_some()
            && (!self.vim.hosted_badge && self.compact.is_none() || self.vim.ui.prompt.is_some() || self.vim.ui.message.is_some())
    }

    /// The Vim line at the editor's foot (with the find bar above it).
    pub(super) fn vim_line(&self, cx: &App) -> Option<AnyElement> {
        let vim = self.model.vim().filter(|_| self.vim_line_shows())?;
        Some(vim_mode::status_line(vim, &self.vim.ui, !self.vim.hosted_badge, cx))
    }

    /// The Vim cursor to draw instead of the caret (normal, visual,
    /// replace and operator-pending modes), in text coordinates, and its
    /// shape; `None` for the platform caret.
    pub(super) fn vim_cursor(&self) -> Option<(Bounds<Pixels>, CursorShape)> {
        let vim = self.model.vim()?;
        let shape = vim.cursor_shape();
        if shape == CursorShape::Bar {
            return None;
        }
        let text = self.model.text();
        let pos = vim.cursor(self.model.state()).min(text.len());
        let (at, height) = self.caret_rect(pos as u32)?;
        let end = vim_mode::grapheme_end(text, pos);
        let width = match self.caret_rect(end as u32) {
            Some((next, _)) if end > pos && next.y == at.y && next.x > at.x => next.x - at.x,
            _ => self.metrics.font_size * 0.55,
        };
        Some((vim_mode::cursor_rect(shape, at, width, height, px(1.2)), shape))
    }

    /// The search highlight's query while no find bar shows its own.
    pub(super) fn vim_highlight(&self) -> Option<&editor_core::search::SearchQuery> {
        self.vim.ui.highlight.as_ref().filter(|q| q.valid() && self.model.vim().is_some())
    }
}

impl vim_mode::VimEditor for NoteEditor {
    fn vim_ui_mut(&mut self) -> &mut vim_mode::VimUi {
        &mut self.vim.ui
    }

    fn vim_file(&self, _: &App) -> Option<(std::path::PathBuf, usize)> {
        self.vim.file.clone()
    }

    fn vim_text(&self, _: &App) -> String {
        self.model.text().to_owned()
    }

    fn vim_history(&self, kind: HistoryKind) -> Vec<String> {
        self.model.vim().map(|vim| vim.history(kind).to_vec()).unwrap_or_default()
    }

    fn vim_focus(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    fn vim_continue(
        &mut self,
        run: Box<dyn FnOnce(&mut Vim, &editor_core::EditorState, &dyn VimHost) -> Outcome>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((outcome, changed)) = self.run_vim(cx, run) {
            self.vim_outcome(outcome, changed, window, cx);
        }
        cx.notify();
    }

    /// Notes follow their file on disk and save as they change, so there
    /// is never anything to read again or discard.
    fn vim_reload(&mut self, _force: bool, _: &mut Window, cx: &mut Context<Self>) {
        let message = match &self.vim.file {
            Some((file, _)) => Message::Info(format!(
                "\"{}\" is up to date (notes follow their file and save as you type)",
                file.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()
            )),
            None => Message::Error("E32: No file name".into()),
        };
        self.vim.ui.message = Some(message);
        cx.notify();
    }
}

// ---- line commands, folds and Reading view's keys --------------------------

impl NoteEditor {
    /// Applies a line command's edit as one transaction; true when it changed the text.
    fn apply_line_edit(&mut self, edit: Option<crate::editor::line_ops::LineEdit>, cx: &mut Context<Self>) -> bool {
        let Some(edit) = edit else { return false };
        if self.mode == ViewMode::Reading || self.cell.is_some() {
            return false;
        }
        let specs: Vec<editor_core::ChangeSpec> =
            edit.changes.iter().map(|(from, to, text)| editor_core::ChangeSpec::replace(*from, *to, text.as_str())).collect();
        let (anchor, head) = edit.selection;
        let tr = self.model.state().update(specs).with_selection(EditorSelection::single(anchor, head)).user_event("input").scroll();
        let changed = self.model.apply_edit(tr);
        if changed {
            self.changed(cx);
        }
        changed
    }

    /// The main selection as (anchor, head).
    fn line_selection(&self) -> (usize, usize) {
        let sel = self.model.main_selection();
        (sel.anchor as usize, sel.head as usize)
    }

    /// A line command (Toggle task, Comment) on the lines the selection
    /// touches. From Vim's visual modes it ends in normal mode at the
    /// selection's start, as Vim's operators do.
    fn line_command(&mut self, command: fn(&str, usize, usize) -> Option<crate::editor::line_ops::LineEdit>, cx: &mut Context<Self>) {
        let (anchor, head) = self.line_selection();
        let Some(mut edit) = command(self.model.text(), anchor, head) else { return };
        if self.model.vim().is_some_and(|vim| vim.mode().is_visual()) {
            self.model.vim_enter_normal();
            let start = edit.selection.0.min(edit.selection.1);
            edit.selection = (start, start);
        }
        self.apply_line_edit(Some(edit), cx);
    }

    fn move_line(&mut self, up: bool, cx: &mut Context<Self>) {
        let (anchor, head) = self.line_selection();
        let edit = crate::editor::line_ops::move_lines(self.model.text(), anchor, head, up);
        self.apply_line_edit(edit, cx);
    }

    /// `=`: re-indents list items in lines `first..=last`.
    fn reindent_lists(&mut self, first: usize, last: usize, cx: &mut Context<Self>) {
        let changes = crate::editor::line_ops::reindent_lists(self.model.text(), first, last);
        if changes.is_empty() {
            return;
        }
        let head = self.model.main_selection().head as usize;
        let edit = crate::editor::line_ops::LineEdit { selection: (head, head), changes };
        // The cursor where `=` leaves it: the first line's first non-blank.
        let text = self.model.text();
        let start = crate::vim_app::offset_of(text, first, 0);
        let line_end = text[start..].find('\n').map_or(text.len(), |i| start + i);
        let first_non_blank = text[start..line_end].find(|c: char| c != ' ' && c != '\t').unwrap_or(0);
        let indent_change: isize =
            edit.changes.iter().find(|(from, _, _)| *from == start).map_or(0, |(from, to, s)| s.len() as isize - (to - from) as isize);
        let caret = (start as isize + first_non_blank as isize + indent_change).max(start as isize) as usize;
        let edit = crate::editor::line_ops::LineEdit { selection: (caret, caret), ..edit };
        self.apply_line_edit(Some(edit), cx);
    }

    /// The fold the cursor is in or on: the innermost region whose anchor
    /// line or hidden range holds it.
    fn fold_here(&self) -> Option<usize> {
        let head = self.model.main_selection().head as usize;
        let text = self.model.text();
        let line_of = |pos: usize| text[..pos.min(text.len())].matches('\n').count();
        let line = line_of(head);
        self.folds
            .regions()
            .iter()
            .filter(|r| line_of(r.anchor) == line || (head > r.from && head <= r.to))
            .max_by_key(|r| r.anchor)
            .map(|r| r.anchor)
    }

    fn fold_at_cursor(&mut self, fold: Option<bool>, cx: &mut Context<Self>) {
        let Some(anchor) = self.fold_here() else { return };
        let collapsed = self.folds.is_collapsed(anchor);
        if fold.is_none_or(|fold| fold != collapsed) {
            self.toggle_fold(anchor as u32, cx);
        }
    }

    fn fold_all(&mut self, fold: bool, cx: &mut Context<Self>) {
        let anchors = if fold { note_model::folding::collapse_all(self.folds.regions()) } else { Vec::new() };
        self.set_folds(anchors, cx);
    }

    /// Reading view's scroll keys (`j` `k` `d` `u` `gg` `G`): it has no
    /// cursor, so they scroll, as a reader's do; smoothly
    /// (`app_core::key_scroll`), but `gg` `G` jump.
    fn reading_scroll(&mut self, by: ReadingStep, window: &mut Window, cx: &mut Context<Self>) {
        let line = self.metrics.line_height;
        let page = (self.bounds.size.height - line).max(line);
        let max = (self.content_height() - self.bounds.size.height).max(px(0.));
        self.autoscroll = false;
        let by = match by {
            ReadingStep::Lines(n) => line * n as f32,
            ReadingStep::HalfPage(down) => {
                if down {
                    page / 2.
                } else {
                    -page / 2.
                }
            }
            ReadingStep::Top | ReadingStep::Bottom => {
                self.key_scroll.stop();
                self.scroll_y = if matches!(by, ReadingStep::Top) { px(0.) } else { max };
                cx.notify();
                return;
            }
        };
        app_core::key_scroll::scroll(self, point(px(0.), by), window, cx);
    }

    /// The listeners for the commands above, on the editor's element.
    pub(super) fn line_listeners(&self, root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let count = |cx: &mut App| crate::vim_layer::take_count(cx).unwrap_or(1) as i64;
        root.on_action(cx.listener(|this, _: &ToggleTask, _, cx| this.line_command(crate::editor::line_ops::toggle_task, cx)))
            .on_action(cx.listener(|this, _: &ToggleComment, _, cx| this.line_command(crate::editor::line_ops::toggle_comment, cx)))
            .on_action(cx.listener(|this, _: &MoveLineUp, _, cx| this.move_line(true, cx)))
            .on_action(cx.listener(|this, _: &MoveLineDown, _, cx| this.move_line(false, cx)))
            .on_action(cx.listener(|this, _: &FoldHere, _, cx| this.fold_at_cursor(Some(true), cx)))
            .on_action(cx.listener(|this, _: &UnfoldHere, _, cx| this.fold_at_cursor(Some(false), cx)))
            .on_action(cx.listener(|this, _: &ToggleFoldHere, _, cx| this.fold_at_cursor(None, cx)))
            .on_action(cx.listener(|this, _: &FoldAll, _, cx| this.fold_all(true, cx)))
            .on_action(cx.listener(|this, _: &UnfoldAll, _, cx| this.fold_all(false, cx)))
            .on_action(cx.listener(move |this, _: &ReadingDown, window, cx| {
                let n = count(cx);
                this.reading_scroll(ReadingStep::Lines(n), window, cx)
            }))
            .on_action(cx.listener(move |this, _: &ReadingUp, window, cx| {
                let n = count(cx);
                this.reading_scroll(ReadingStep::Lines(-n), window, cx)
            }))
            .on_action(cx.listener(|this, _: &ReadingHalfDown, window, cx| this.reading_scroll(ReadingStep::HalfPage(true), window, cx)))
            .on_action(cx.listener(|this, _: &ReadingHalfUp, window, cx| this.reading_scroll(ReadingStep::HalfPage(false), window, cx)))
            .on_action(cx.listener(|this, _: &ReadingTop, window, cx| this.reading_scroll(ReadingStep::Top, window, cx)))
            .on_action(cx.listener(|this, _: &ReadingBottom, window, cx| this.reading_scroll(ReadingStep::Bottom, window, cx)))
    }

    /// The insert-mode completion's candidates while its menu shows, for
    /// verification runs.
    pub fn vim_completion_for_test(&self) -> Option<usize> {
        self.model.vim().and_then(|vim| vim.completion_menu()).map(|(items, _)| items.len())
    }

    /// Reading view's scroll position, for verification runs.
    pub fn scroll_for_test(&self) -> f32 {
        f32::from(self.scroll_y)
    }

    /// The bounds last drawn in, for verification runs.
    pub fn bounds_for_test(&self) -> Bounds<Pixels> {
        self.bounds
    }

    /// The fold anchors collapsed, for verification runs.
    pub fn folds_collapsed_for_test(&self) -> Vec<usize> {
        self.folds.collapsed().to_vec()
    }

    // ---- the insert-mode completion menu ----

    /// ⌃X⌃L, ⌃X⌃N and ⌃X⌃P's candidates below the cursor's line, the one
    /// inserted lit (`Vim::completion_menu`). The keys stay the engine's
    /// (⌃N ⌃P cycle, ⌃Y accepts, ⌃E restores what was typed).
    pub(super) fn vim_completion_popup(&self, cx: &App) -> Option<AnyElement> {
        let vim = self.model.vim()?;
        let (items, selected) = vim.completion_menu()?;
        if items.is_empty() {
            return None;
        }
        let (caret, height) = self.caret_rect(self.model.main_selection().head)?;
        let at = crate::popup_place::Anchor { x: self.text_origin.x + caret.x, top: self.text_origin.y + caret.y, height, gap: px(4.) };
        Some(vim_mode::completion_menu(items, selected, self.theme.mono_family.clone(), at, cx))
    }
}

#[derive(Clone, Copy)]
enum ReadingStep {
    Lines(i64),
    HalfPage(bool),
    Top,
    Bottom,
}

impl app_core::key_scroll::KeyScrolled for NoteEditor {
    fn key_scroll(&mut self) -> &mut app_core::key_scroll::KeyScroll {
        &mut self.key_scroll
    }

    fn scroll_view(&mut self, delta: Point<Pixels>, _: &mut Window, cx: &mut Context<Self>) -> Point<Pixels> {
        let max = (self.content_height() - self.bounds.size.height).max(px(0.));
        let before = self.scroll_y;
        self.scroll_y = (self.scroll_y + delta.y).clamp(px(0.), max);
        cx.notify();
        point(px(0.), self.scroll_y - before)
    }
}
