//! Vim mode in the Code editor (docs/keymaps.md → Vim mode in editors), and
//! with it in notebook cells, Learn's code questions and code in chat.
//!
//! Keys reach [`CodeEditor::vim_keystroke`] from `crate::vim_mode`'s
//! interceptor, before the editor's bindings and text input. Every
//! transaction, the engine's and the editor's own, is applied through
//! [`CodeEditor::apply_tr`], which hands it to `Vim::apply`.

use super::editor::{CodeEditor, Command};
use crate::vim_mode::{self, Answer, Gate, PromptKind};
use editor_core::vim::{
    CursorShape, HistoryKind, HostOption, HostRequest, Message, Mode, OptionValue, Outcome, ScreenPos, Scroll, Vim, VimHost,
};
use gpui_kit::*;

impl CodeEditor {
    /// Hands this editor's keys to it first while Vim mode is on.
    pub(super) fn register_vim(focus: &FocusHandle, editor: WeakEntity<CodeEditor>) {
        vim_mode::register(focus, move |keystroke, window, cx| {
            editor.update(cx, |editor, cx| editor.vim_keystroke(keystroke, window, cx)).unwrap_or(vim_mode::EditorKey::Own)
        });
    }

    /// The mode badge and pending keys, for the pane's status bar; `None`
    /// with Vim mode off.
    pub fn vim_badge(&self) -> Option<(::ui::Badge, String)> {
        let vim = self.vim.as_deref()?;
        Some((vim_mode::badge(vim), vim_mode::status_text(vim, None)))
    }

    /// The mode, for verification runs.
    pub fn vim_mode_for_test(&self) -> Option<Mode> {
        self.vim.as_deref().map(|vim| vim.mode())
    }

    /// The prompt's field, for verification runs.
    pub fn vim_prompt_for_test(&self) -> Option<Entity<::ui::TextInput>> {
        self.vim_ui.prompt.as_ref().map(|p| p.input.clone())
    }

    pub fn vim_message_for_test(&self) -> Option<String> {
        self.vim_ui.message.as_ref().map(|m| m.text().to_owned())
    }

    /// Vim's insert mode, as `i` would enter it (a notebook's `i` in command
    /// mode edits the cell in insert).
    pub fn vim_insert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.sync_vim(cx) {
            return;
        }
        let mode = self.vim.as_deref().map(|v| v.mode());
        if mode == Some(Mode::Normal)
            && let Some(outcome) = self.vim_run(cx, |vim, state, host| {
                vim.handle_key(state, editor_core::vim::Key::new(editor_core::vim::KeyCode::Char('i')), host)
            })
        {
            self.vim_outcome(outcome, window, cx);
        }
    }

    /// Follows the app's mode; whether Vim mode is on.
    pub(super) fn sync_vim(&mut self, cx: &App) -> bool {
        let on = vim_mode::enabled(cx);
        match (on, self.vim.is_some()) {
            (true, false) => self.vim = Some(Box::new(vim_mode::new_vim(&self.state, false))),
            (false, true) => {
                self.vim = None;
                self.vim_ui = Default::default();
            }
            _ => {}
        }
        on
    }

    /// A key, before the bindings: what the engine did with it.
    fn vim_keystroke(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> vim_mode::EditorKey {
        use vim_mode::EditorKey;
        if !self.sync_vim(cx) {
            return EditorKey::Off;
        }
        let Some(key) = vim_mode::key_of(keystroke) else { return EditorKey::Own };
        let Some(vim) = self.vim.as_deref() else { return EditorKey::Own };
        // A notebook cell's `j` on its last line or `k` on its first, in
        // normal mode with nothing pending: the next or previous cell.
        if self.features.context == Some("NotebookCell")
            && vim.mode() == Mode::Normal
            && vim.pending_keys().is_empty()
            && self.vim_ui.confirm.is_none()
            && !key.ctrl
            && !key.alt
            && !key.cmd
        {
            let down = match key.code {
                editor_core::vim::KeyCode::Char('j') | editor_core::vim::KeyCode::Down => Some(true),
                editor_core::vim::KeyCode::Char('k') | editor_core::vim::KeyCode::Up => Some(false),
                _ => None,
            };
            if let Some(down) = down {
                let rope = self.rope();
                let head = self.primary().head.min(rope.len_bytes());
                let row = rope.byte_to_line(head);
                if super::notebook::ops::leaves_cell(row, rope.len_lines(), down) {
                    let column = rope.byte_slice(rope.line_to_byte(row)..head).len_chars();
                    cx.emit(super::editor::EditorEvent::LeaveCell { down, column });
                    return EditorKey::Taken;
                }
            }
        }
        let gate = Gate { composing: self.marked.is_some(), popup: self.completion.session.is_some(), enter_passes: false };
        // `:s///c` waits for its answer: every key is the engine's.
        let pending = !vim.pending_keys().is_empty() || self.vim_ui.confirm.is_some();
        if !vim_mode::engine_sees(&key, vim.mode(), pending, gate) {
            return EditorKey::Own;
        }
        let Some(outcome) = self.vim_run(cx, |vim, state, host| vim.handle_key(state, key, host)) else { return EditorKey::Own };
        let pass = outcome.pass.clone();
        if self.vim_outcome(outcome, window, cx) {
            return EditorKey::Taken;
        }
        match pass {
            Some(pass) if pass.to == editor_core::vim::PassTo::App => EditorKey::App(pass.keys),
            _ => EditorKey::Own,
        }
    }

    /// Runs the engine with this editor as its host.
    fn vim_run(
        &mut self,
        cx: &App,
        run: impl FnOnce(&mut editor_core::vim::Vim, &editor_core::EditorState, &dyn editor_core::vim::VimHost) -> Outcome,
    ) -> Option<Outcome> {
        let visible = self.visible_lines(cx);
        let mut vim = self.vim.take()?;
        let clipboard = || vim_mode::read_clipboard(cx);
        let host = vim_mode::Host::new(&clipboard, visible);
        crate::vim_app::prepare(&mut vim);
        let outcome = run(&mut vim, &self.state, &host);
        crate::vim_app::settle(&vim);
        self.vim = Some(vim);
        Some(outcome)
    }

    /// Applies what the engine asked for; true when it took the key.
    fn vim_outcome(&mut self, mut outcome: Outcome, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let taken = outcome.pass.is_none();
        if !outcome.requests.iter().any(|r| matches!(r, HostRequest::ConfirmPrompt { .. })) {
            self.vim_ui.confirm = None;
        }
        match outcome.message.take() {
            Some(message) => self.vim_ui.message = Some(message),
            None if taken => self.vim_ui.message = None,
            None => {}
        }
        for tr in std::mem::take(&mut outcome.transactions) {
            self.dispatch(tr, cx);
        }
        for request in std::mem::take(&mut outcome.requests) {
            self.vim_request(request, window, cx);
        }
        if taken {
            self.pause_blink(cx);
            // The pane's status bar shows the mode.
            cx.emit(super::editor::EditorEvent::Selection);
            cx.notify();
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
            HostRequest::Save => self.command(Command::Save, window, cx),
            HostRequest::Close { .. } => {
                if !vim_mode::dispatch("pane::CloseTab", window, cx) {
                    self.vim_ui.message = Some(Message::Error("E444: Nothing to close here".into()));
                }
            }
            // `=`: the lines indented by the language's brackets.
            HostRequest::Format { first_line, last_line } => self.vim_reindent(first_line, last_line, cx),
            HostRequest::Highlight(query) => self.vim_ui.highlight = query,
            HostRequest::SetOption(option, value) => {
                let set = |current: bool| match value {
                    OptionValue::On => true,
                    OptionValue::Off => false,
                    OptionValue::Toggle => !current,
                };
                match option {
                    HostOption::Wrap if self.features.wrap.is_none() => {
                        self.wrap = set(self.wrap);
                        self.autoscroll = true;
                    }
                    HostOption::Number => self.features.line_numbers = set(self.features.line_numbers),
                    HostOption::Wrap => self.vim_ui.message = Some(Message::Error("E518: Wrapping is fixed in this editor".into())),
                    HostOption::RelativeNumber => {
                        self.vim_ui.message = Some(Message::Error("E518: No 'relativenumber' yet ('number' works)".into()))
                    }
                }
            }
            other => log::debug!("vim: unhandled host request {other:?}"),
        }
        cx.notify();
    }

    fn open_vim_prompt(&mut self, kind: PromptKind, initial: &str, window: &mut Window, cx: &mut Context<Self>) {
        let editor = cx.weak_entity();
        self.vim_ui.open_prompt(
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
        let recall =
            vim_mode::recall_from(history, move |cx, read| editor.upgrade().and_then(|e| e.read(cx).vim.as_deref().and_then(read)));
        self.vim_ui.set_recall(recall, cx);
    }

    fn vim_answer(&mut self, answer: Answer, window: &mut Window, cx: &mut Context<Self>) {
        self.vim_ui.prompt = None;
        window.focus(&self.focus_handle, cx);
        // `:split`, `:tabnew` and the app's other commands (`vim_layer::command`).
        let mut app_error = None;
        let app = matches!(&answer, Answer::Submit(PromptKind::Command, line) if crate::vim_layer::editor_command(line, window, cx, &mut app_error));
        let answer = if app { Answer::Cancel } else { answer };
        let outcome = self.vim_run(cx, |vim, state, host| match &answer {
            Answer::Submit(PromptKind::Search { .. }, text) => vim.submit_search(state, text, host),
            Answer::Submit(PromptKind::Command, text) => vim.submit_command_line(state, text, host),
            Answer::Submit(PromptKind::Page, _) => vim.cancel_prompt(state),
            Answer::Cancel => vim.cancel_prompt(state),
        });
        if let Some(outcome) = outcome {
            self.vim_outcome(outcome, window, cx);
        }
        if let Some(error) = app_error {
            self.vim_ui.message = Some(Message::Error(error));
        }
        cx.notify();
    }

    /// The first and last lines (1-based) in view.
    fn visible_lines(&self, cx: &App) -> Option<(usize, usize)> {
        let metrics = self.metrics?;
        if self.bounds.size.height <= metrics.line_height {
            return None;
        }
        let x = self.content_origin().x;
        let rope = self.rope();
        let top = self.offset_at(point(x, self.bounds.top() + metrics.line_height * 0.5), cx);
        let bottom = self.offset_at(point(x, self.bounds.bottom() - metrics.line_height * 0.5), cx);
        Some((rope.byte_to_line(top.min(rope.len_bytes())) + 1, rope.byte_to_line(bottom.min(rope.len_bytes())) + 1))
    }

    /// ⌃E ⌃Y ⌃D ⌃U ⌃F ⌃B and `zt` `zz` `zb`, smoothly
    /// (`app_core::key_scroll`); the cursor has already moved.
    fn vim_scroll(&mut self, scroll: Scroll, window: &mut Window, cx: &mut Context<Self>) {
        let Some(metrics) = self.metrics else { return };
        let max = self.max_scroll().y.max(px(0.));
        let lh = metrics.line_height;
        let by = match scroll {
            Scroll::Lines(n) => lh * n as f32,
            Scroll::Cursor(at) => {
                let (_, y) = self.offset_position(self.primary().head, cx);
                let height = self.bounds.size.height;
                let target = match at {
                    ScreenPos::Top => y,
                    ScreenPos::Center => y - (height - lh) / 2.,
                    ScreenPos::Bottom => y + lh - height,
                };
                self.key_scroll.stop();
                target.clamp(px(0.), max) - self.scroll.y
            }
        };
        self.autoscroll = false;
        app_core::key_scroll::scroll(self, point(px(0.), by), window, cx);
    }

    /// Vim's block or underline, as (head offset, end offset, shape), in
    /// place of the carets; `None` for the platform caret.
    pub(super) fn vim_cursor(&self) -> Option<(usize, usize, CursorShape)> {
        let vim = self.vim.as_deref()?;
        let shape = vim.cursor_shape();
        if shape == CursorShape::Bar {
            return None;
        }
        let rope = self.rope();
        let pos = vim.cursor(&self.state).min(rope.len_bytes());
        let line = rope.byte_to_line(pos);
        let line_end = rope.line_to_byte(line) + rope.line(line).len_bytes();
        let text = rope.byte_slice(pos..line_end).to_string();
        Some((pos, pos + vim_mode::grapheme_end(&text, 0), shape))
    }

    /// Vim's search highlight, for the find matches' look while the find
    /// bar is closed, and `:s///c`'s match as the current one.
    pub(super) fn vim_highlight_in(&self, start: usize, end: usize) -> Vec<((usize, usize), bool)> {
        let mut found: Vec<((usize, usize), bool)> = match self.vim_ui.highlight.as_ref().filter(|q| q.valid() && self.vim.is_some()) {
            Some(query) => query.highlight(&self.state, start, end).into_iter().map(|m| (m, false)).collect(),
            None => Vec::new(),
        };
        if let Some((from, to)) = self.vim_ui.confirm.filter(|(from, to)| self.vim.is_some() && *to >= start && *from <= end) {
            found.retain(|(m, _)| *m != (from, to));
            found.push(((from, to), true));
        }
        found
    }

    /// `=`: lines `first..=last` (1-based) indented by the language's
    /// brackets (`code_model::reindent_rows`), the cursor on the first
    /// line's first non-blank, as one undo step.
    fn vim_reindent(&mut self, first: usize, last: usize, cx: &mut Context<Self>) {
        let (language, indent) = {
            let document = self.document.read(cx);
            (document.language, document.indent)
        };
        let text = self.rope().to_string();
        let edits = code_model::indent::reindent_rows(
            &text,
            first.saturating_sub(1),
            last.saturating_sub(1),
            language.id,
            language.indent_after_regex(),
            indent,
        );
        if edits.is_empty() {
            return;
        }
        let start = crate::vim_app::offset_of(&text, first, 0);
        let line_end = text[start..].find('\n').map_or(text.len(), |i| start + i);
        let old_ws = text[start..line_end].len() - text[start..line_end].trim_start_matches([' ', '\t']).len();
        let new_ws = edits.iter().find(|e| e.start == start).map_or(old_ws, |e| e.text.len());
        let mut shift: isize = 0;
        for e in edits.iter().filter(|e| e.start < start) {
            shift += e.text.len() as isize - (e.end - e.start) as isize;
        }
        let caret = (start as isize + shift) as usize + new_ws;
        let selection = code_model::Selection { tail: caret, head: caret, goal: None };
        self.apply_plan(Some(code_model::Plan { edits, selections: vec![selection] }), cx);
    }

    /// The insert-mode completion menu (⌃X⌃L, ⌃X⌃N, ⌃X⌃P) under the cursor.
    pub(super) fn vim_completion_popup(&self, cx: &App) -> Option<AnyElement> {
        let vim = self.vim.as_deref()?;
        let (items, selected) = vim.completion_menu()?;
        let metrics = self.metrics?;
        if items.is_empty() {
            return None;
        }
        let (x, y) = self.offset_position(self.primary().head, cx);
        let origin = self.content_origin();
        let at = crate::popup_place::Anchor { x: origin.x + x, top: origin.y + y, height: metrics.line_height, gap: px(4.) };
        Some(vim_mode::completion_menu(items, selected, crate::code::MONO.into(), at, cx))
    }

    /// The `:s///c` match asked about, for verification runs.
    pub fn vim_confirm_for_test(&self) -> Option<(usize, usize)> {
        self.vim_ui.confirm
    }

    /// The Vim line at the editor's foot, while it has a prompt or a
    /// message (the pane's status bar shows the mode).
    pub(super) fn vim_line(&self, cx: &App) -> Option<AnyElement> {
        let vim = self.vim.as_deref()?;
        (self.vim_ui.prompt.is_some() || self.vim_ui.message.is_some()).then(|| vim_mode::status_line(vim, &self.vim_ui, false, cx))
    }
}

impl vim_mode::VimEditor for CodeEditor {
    fn vim_ui_mut(&mut self) -> &mut vim_mode::VimUi {
        &mut self.vim_ui
    }

    fn vim_file(&self, cx: &App) -> Option<(std::path::PathBuf, usize)> {
        let document = self.document.read(cx);
        document.is_file().then(|| (document.absolute.clone(), 0))
    }

    fn vim_text(&self, _: &App) -> String {
        self.rope().to_string()
    }

    fn vim_history(&self, kind: HistoryKind) -> Vec<String> {
        self.vim.as_deref().map(|vim| vim.history(kind).to_vec()).unwrap_or_default()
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
        if let Some(outcome) = self.vim_run(cx, run) {
            self.vim_outcome(outcome, window, cx);
        }
        cx.notify();
    }

    /// `:e` reads the file again when it has no unsaved changes (Code
    /// follows the file on disk already); `:e!` drops them (Don't Save).
    fn vim_reload(&mut self, force: bool, _: &mut Window, cx: &mut Context<Self>) {
        let (dirty, name) = {
            let document = self.document.read(cx);
            (document.dirty, document.path.clone())
        };
        let message = if !dirty {
            Message::Info(format!("\"{name}\" is up to date"))
        } else if force {
            self.document.update(cx, |document, cx| document.revert(cx));
            Message::Info(format!("\"{name}\": changes dropped, read again from disk"))
        } else {
            Message::Error("E37: No write since last change (add ! to override)".into())
        };
        self.vim_ui.message = Some(message);
        cx.notify();
    }
}

impl app_core::key_scroll::KeyScrolled for CodeEditor {
    fn key_scroll(&mut self) -> &mut app_core::key_scroll::KeyScroll {
        &mut self.key_scroll
    }

    fn scroll_view(&mut self, delta: Point<Pixels>, _: &mut Window, cx: &mut Context<Self>) -> Point<Pixels> {
        let max = self.max_scroll().y.max(px(0.));
        let before = self.scroll.y;
        self.scroll.y = (self.scroll.y + delta.y).clamp(px(0.), max);
        cx.notify();
        point(px(0.), self.scroll.y - before)
    }
}
