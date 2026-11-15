//! Vim mode in the app's text editors (docs/keymaps.md → Vim mode in
//! editors): the glue between gpui and `editor_core::vim` that the note
//! editor (and through it the chat composer and every note box embedded in
//! another view) and the Code editor share.
//!
//! - **Keys.** One keystroke interceptor for the app ([`init`]) hands each
//!   key, before the keymap's bindings and text input see it, to the focused
//!   editor that registered itself ([`register`]), while Vim mode is on. In
//!   regular mode it returns at once, so regular mode is exactly as before.
//! - [`key_of`] turns a gpui keystroke into the engine's [`Key`];
//!   [`engine_sees`] decides which keys go to the engine at all (⌘ chords,
//!   IME compositions and open popups stay the editor's).
//! - **Requests.** [`write_clipboard`] and [`read_clipboard`] are the system
//!   pasteboard (`app_clipboard`'s in-process one in hidden checks, so a run
//!   never touches the person's clipboard); [`dispatch`] runs a registry
//!   action (`:w` is the pane's ⌘S, `:q` Close tab).
//! - [`VimUi`]: an editor's `/`, `?` and `:` prompt, its last message and
//!   its search highlight; [`status_line`] draws them with the mode badge.

use ::ui::StyledExt as _;
use editor_core::search::SearchQuery;
use editor_core::vim::{self, CursorShape, Key, KeyCode, Message, Mode, Vim, VimOptions};
use editor_core::{EditorState, Transaction};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::RefCell;
use std::rc::Rc;

/// Whether Vim mode is on (Settings → Hotkeys; `keymap::Mode`).
pub fn enabled(cx: &App) -> bool {
    crate::keymap::mode(cx) == crate::keymap::Mode::Vim
}

/// A new editor's engine: normal mode, or insert (`insert`, the chat
/// composer, so typing a message just works).
pub fn new_vim(state: &EditorState, insert: bool) -> Vim {
    let mut vim = Vim::new(VimOptions::default());
    // The app's registers and `:set` options (`crate::vim_app`).
    crate::vim_app::prepare(&mut vim);
    if insert {
        vim.enter_insert(state);
    }
    vim
}

// ---- keys ----------------------------------------------------------------

/// The engine's key for a gpui keystroke, or `None` for one it has no name
/// for (a lone modifier, a media key).
pub fn key_of(keystroke: &Keystroke) -> Option<Key> {
    let m = &keystroke.modifiers;
    let named = match keystroke.key.as_str() {
        "escape" => Some(KeyCode::Escape),
        "enter" => Some(KeyCode::Enter),
        "backspace" => Some(KeyCode::Backspace),
        "delete" => Some(KeyCode::Delete),
        "tab" => Some(KeyCode::Tab),
        "left" => Some(KeyCode::Left),
        "right" => Some(KeyCode::Right),
        "up" => Some(KeyCode::Up),
        "down" => Some(KeyCode::Down),
        "home" => Some(KeyCode::Home),
        "end" => Some(KeyCode::End),
        "pageup" => Some(KeyCode::PageUp),
        "pagedown" => Some(KeyCode::PageDown),
        "space" => Some(KeyCode::Char(' ')),
        key if key.len() > 1 && key.starts_with('f') => key[1..].parse::<u8>().ok().filter(|n| (1..=35).contains(n)).map(KeyCode::Function),
        _ => None,
    };
    if let Some(code) = named {
        let shift = m.shift && !matches!(code, KeyCode::Char(_));
        return Some(Key { code, ctrl: m.control, alt: m.alt, shift, cmd: m.platform });
    }
    let mut chars = keystroke.key.chars();
    let (Some(base), None) = (chars.next(), chars.next()) else { return None };
    let ch = if m.control || m.platform || m.alt {
        // ⌃, ⌘ and ⌥ chords name the key itself (⌃W, not the control
        // character; ⌥E, not the dead key's accent).
        if m.shift && !m.control { base.to_uppercase().next().unwrap_or(base) } else { base }
    } else {
        // Typed: the character Shift (and the layout) made.
        keystroke
            .key_char
            .as_deref()
            .and_then(|c| {
                let mut it = c.chars();
                match (it.next(), it.next()) {
                    (Some(c), None) => Some(c),
                    _ => None,
                }
            })
            .unwrap_or(if m.shift { base.to_uppercase().next().unwrap_or(base) } else { base })
    };
    if m.control && !m.platform && !m.alt {
        return Some(Key::ctrl(ch));
    }
    Some(Key { code: KeyCode::Char(ch), ctrl: m.control, alt: m.alt, shift: false, cmd: m.platform })
}

/// What, besides the key, decides whether the engine sees it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gate {
    /// An IME composition is open (its keys are the input method's).
    pub composing: bool,
    /// One of the editor's own popups is open (`[[` and `/` menus,
    /// completion, a table cell being edited): their keys stay theirs.
    pub popup: bool,
    /// Enter in normal mode is the host's (the chat composer sends with it,
    /// docs/research/keymaps.md §5.6).
    pub enter_passes: bool,
}

/// Whether `key` goes to the engine, in `mode` with `pending` keys typed.
/// ⌘ chords never do: the ⌘ layer is the same in both modes (§4.3), and the
/// engine would only pass them back.
pub fn engine_sees(key: &Key, mode: Mode, pending: bool, gate: Gate) -> bool {
    if key.cmd || gate.composing || gate.popup {
        return false;
    }
    if gate.enter_passes && mode == Mode::Normal && !pending && key.code == KeyCode::Enter && !key.ctrl && !key.alt {
        return false;
    }
    true
}

/// Escape that the engine passed on (normal mode, nothing pending) and the
/// editor had nothing to undo with (one selection, no find bar): it returns
/// focus to the pane, so a second Escape leaves the editor (§4.3; Zed's
/// `ToggleProjectPanelFocus` pattern). `mode` is `None` with Vim mode off.
pub fn escape_returns_focus(mode: Option<Mode>, editor_used_it: bool) -> bool {
    mode == Some(Mode::Normal) && !editor_used_it
}

/// The `vim_mode` key-context value for an engine's mode (`insert`,
/// `normal`, `visual`, `replace`, `operator`).
pub fn context_mode(mode: Mode) -> &'static str {
    match mode {
        Mode::Insert => "insert",
        Mode::Replace => "replace",
        Mode::Visual | Mode::VisualLine | Mode::VisualBlock => "visual",
        Mode::OperatorPending => "operator",
        Mode::Normal => "normal",
    }
}

/// Whether the platform's text input reaches the editor: always without
/// Vim, and in insert and replace modes with it. In normal and visual
/// modes a key the engine passed to the app (Space, `K`) must not type.
pub fn takes_text(vim: Option<&Vim>) -> bool {
    vim.is_none_or(|vim| vim.mode().is_insert())
}

// ---- the interceptor -----------------------------------------------------

/// What an editor did with a key (`register`'s handler).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorKey {
    /// The engine took it.
    Taken,
    /// The engine passed these keys to the app (`PassTo::App`: Space, ⌃W,
    /// ⌃hjkl, `gt` with its count, an unbound letter): the app's Vim layer
    /// gets them (`crate::vim_layer::passed`), else they go on.
    App(Vec<Key>),
    /// The editor's own: typed text in insert mode, IME, a popup's keys, a
    /// key the engine passed to the editor. The Vim layer stays out.
    Own,
    /// No engine (Reading view): the key is the app's, as for any view.
    Off,
}

type KeyHandler = Rc<dyn Fn(&Keystroke, &mut Window, &mut App) -> EditorKey>;

struct Target {
    focus: WeakFocusHandle,
    handler: KeyHandler,
    /// The view decides ⌃H ⌃J ⌃K ⌃L itself (the terminal: a full-screen
    /// program keeps them; a page in passthrough).
    own_pane_keys: bool,
}

thread_local! {
    static TARGETS: RefCell<Vec<Target>> = const { RefCell::new(Vec::new()) };
}

/// Registers an editor: while Vim mode is on and `focus` is focused, its
/// keys go to `handler` first, which says what it did with the key.
pub fn register(focus: &FocusHandle, handler: impl Fn(&Keystroke, &mut Window, &mut App) -> EditorKey + 'static) {
    register_target(focus, Rc::new(handler), false);
}

/// [`register`] for a view that decides ⌃H ⌃J ⌃K ⌃L itself.
pub fn register_own_pane_keys(focus: &FocusHandle, handler: impl Fn(&Keystroke, &mut Window, &mut App) -> EditorKey + 'static) {
    register_target(focus, Rc::new(handler), true);
}

fn register_target(focus: &FocusHandle, handler: KeyHandler, own_pane_keys: bool) {
    TARGETS.with_borrow_mut(|targets| {
        targets.retain(|t| t.focus.upgrade().is_some());
        targets.push(Target { focus: focus.downgrade(), handler, own_pane_keys });
    });
}

/// ⌃Space, the leader from every focus (`vim_layer::leader_from_anywhere`).
pub fn is_leader_chord(keystroke: &Keystroke) -> bool {
    let m = &keystroke.modifiers;
    keystroke.key == "space" && m.control && !m.alt && !m.shift && !m.platform && !m.function
}

/// ⌃H ⌃J ⌃K ⌃L, the pane keys: from every mode of every view, insert
/// included, so switching to a tab whose editor starts in insert (the chat
/// composer) never strands them (Macklin, November 3, 2026). Insert gives
/// up Vim's ⌃H and ⌃J (Backspace and Return do the same) and Cocoa's ⌃K.
pub fn pane_key(keystroke: &Keystroke) -> Option<Key> {
    let m = &keystroke.modifiers;
    let plain_ctrl = m.control && !m.alt && !m.shift && !m.platform && !m.function;
    (plain_ctrl && matches!(keystroke.key.as_str(), "h" | "j" | "k" | "l")).then(|| key_of(keystroke)).flatten()
}

/// Installs the keystroke interceptor (once, at launch), and the app's
/// Vim layer with it. In Vim mode each key goes, before gpui's bindings:
///
/// 1. nowhere while Edit layout is open (it takes every key, in the
///    workspace's own interceptor);
/// 2. to the Vim layer while it holds keys (a pending sequence, which-key,
///    resize mode), so ⌃W's `l` never reaches an editor;
/// 3. to the focused editor's engine, and what the engine passes to the
///    app to the Vim layer;
/// 4. otherwise to the Vim layer, which takes it only with normal-mode
///    focus (`vim_layer::table::classify`).
pub fn init(cx: &mut App) {
    crate::vim_layer::init(cx);
    cx.intercept_keystrokes(|event, window, cx| {
        if !enabled(cx) {
            return;
        }
        if cx.try_global::<crate::host::LayoutEditing>().is_some_and(|editing| editing.0) {
            return;
        }
        // Nothing focused, or a focus no longer drawn (a dialog closed with
        // focus on its own field, as Settings did: the handle lives on, its
        // element is gone, so its context stack is empty): the active pane
        // takes the key, so Vim mode never goes silent until a click
        // (Macklin, November 3, 2026).
        if (window.focused(cx).is_none() || window.context_stack().is_empty())
            && !modal_open(window, cx)
            && let Some((host, handle)) = crate::host::for_chat(None, cx)
            && handle == window.window_handle()
        {
            host.focus_active_pane(window, cx);
        }
        let keystroke = &event.keystroke;
        if crate::vim_layer::holds_keys(window, cx) {
            if crate::vim_layer::modal_key(keystroke, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        // ⌃Space opens the leader from text too; Code keeps it for its
        // suggestions.
        if is_leader_chord(keystroke)
            && !window.context_stack().iter().any(|c| c.contains("CodeEditor"))
            && crate::vim_layer::leader_from_anywhere(window, cx)
        {
            cx.stop_propagation();
            return;
        }
        let target = TARGETS.with_borrow(|targets| {
            targets.iter().find(|t| t.focus.upgrade().is_some_and(|f| f.is_focused(window))).map(|t| (t.handler.clone(), t.own_pane_keys))
        });
        if let Some((_, false)) = &target
            && let Some(key) = pane_key(keystroke)
            && crate::vim_layer::passed(&[key], window, cx)
        {
            cx.stop_propagation();
            return;
        }
        let handler = target.map(|(handler, _)| handler);
        let taken = match handler.map(|handler| handler(keystroke, window, cx)) {
            Some(EditorKey::Taken) => true,
            Some(EditorKey::App(keys)) => crate::vim_layer::passed(&keys, window, cx),
            Some(EditorKey::Own) => false,
            Some(EditorKey::Off) | None => crate::vim_layer::key(keystroke, window, cx),
        };
        if taken {
            cx.stop_propagation();
        }
    })
    .detach();
}

/// Whether a dialog (the launcher, the palette, the address bar…) or
/// Settings is open: overlays take all input, so focus follows mouse and
/// the refocus above leave focus where it is. A page's pointer hook sees
/// moves under a dialog (gpui's hit test stops at the page's surface), and
/// moving over the launcher put focus back on the page, where the next `t`
/// opened a second launcher (Macklin, November 3, 2026).
pub fn modal_open(window: &mut Window, cx: &mut App) -> bool {
    crate::host::modal_open(window, cx)
}

/// Dispatches the registry action `id` (`notes::Save`) from the focused
/// element, as its key would; false when nothing on the focus path handles
/// it (`:w` in the chat composer).
pub fn dispatch(id: &str, window: &mut Window, cx: &mut App) -> bool {
    let Some(name) = crate::keymap::registry(cx).and_then(|r| r.get(id).map(|a| a.action)) else { return false };
    let Ok(action) = cx.build_action(name, None) else { return false };
    if !window.is_action_available(action.as_ref(), cx) {
        return false;
    }
    window.dispatch_action(action, cx);
    true
}

// ---- the clipboard ----

/// Writes the system clipboard (`HostRequest::SetClipboard`); hidden checks'
/// in-process one when they set it (`app_clipboard`), so a run never
/// touches the person's.
pub fn write_clipboard(text: String, cx: &mut App) {
    crate::app_clipboard::write_text(text, cx);
}

/// The clipboard's text, for puts.
pub fn read_clipboard(cx: &App) -> Option<String> {
    crate::app_clipboard::read_text(cx)
}

/// What an editor's host gives the engine: the clipboard (read only when a
/// put asks), the lines in view, and the note editor's typing pipeline,
/// key commands (with its folds, bullet focus and wrapped rows) and
/// display-line moves (`gj` `gk`).
pub struct Host<'a> {
    pub clipboard: &'a dyn Fn() -> Option<String>,
    pub visible: Option<(usize, usize)>,
    pub type_text: Option<&'a dyn Fn(&EditorState, &str) -> Option<Transaction>>,
    pub editor_command: Option<&'a dyn Fn(&EditorState, editor_core::EditorCommand) -> Option<Transaction>>,
    pub display_line_move: Option<&'a dyn Fn(&EditorState, usize, bool, usize) -> Option<usize>>,
}

impl<'a> Host<'a> {
    /// A host with the clipboard and the lines in view only.
    pub fn new(clipboard: &'a dyn Fn() -> Option<String>, visible: Option<(usize, usize)>) -> Host<'a> {
        Host { clipboard, visible, type_text: None, editor_command: None, display_line_move: None }
    }
}

impl vim::VimHost for Host<'_> {
    fn visible_lines(&self, _state: &EditorState) -> Option<(usize, usize)> {
        self.visible
    }

    fn display_line_move(&self, state: &EditorState, pos: usize, down: bool, count: usize) -> Option<usize> {
        self.display_line_move.and_then(|f| f(state, pos, down, count))
    }

    fn clipboard(&self) -> Option<String> {
        (self.clipboard)()
    }

    fn type_text(&self, state: &EditorState, text: &str) -> Option<Transaction> {
        match self.type_text {
            Some(f) => f(state, text),
            None => editor_core::input::insert_text(state, text),
        }
    }

    fn editor_command(&self, state: &EditorState, command: editor_core::EditorCommand) -> Option<Transaction> {
        match self.editor_command {
            Some(f) => f(state, command),
            None => editor_core::input::run_command(state, command, &editor_core::CommandContext::default()),
        }
    }
}

// ---- prompt, message, highlight ------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptKind {
    Search {
        forward: bool,
    },
    Command,
    /// A reader's Go to page (⌥⌘G in a book), answered by the view.
    Page,
}

impl PromptKind {
    pub fn sigil(self) -> &'static str {
        match self {
            PromptKind::Search { forward: true } => "/",
            PromptKind::Search { forward: false } => "?",
            PromptKind::Command => ":",
            PromptKind::Page => "Page",
        }
    }
}

/// The prompt's answer, for the editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Submit(PromptKind, String),
    Cancel,
}

pub struct Prompt {
    pub kind: PromptKind,
    pub input: Entity<::ui::TextInput>,
}

/// A prompt's history for Up and Down (and ⌃P and ⌃N): the entry older
/// (`true`) or newer than index `from` that starts with the prefix, as the
/// engine's `Vim::recall` gives it.
pub type Recall = Rc<dyn Fn(&str, Option<usize>, bool, &App) -> Option<(usize, String)>>;

/// An editor's Vim chrome.
#[derive(Default)]
pub struct VimUi {
    pub prompt: Option<Prompt>,
    pub message: Option<Message>,
    /// Matches of the last search, highlighted until `:noh`.
    pub highlight: Option<SearchQuery>,
    /// `:s///c`: the match it asks about (drawn as the current match).
    pub confirm: Option<(usize, usize)>,
}

/// Where a prompt's history recall stands: the text typed before the
/// first recall, and the entry shown.
#[derive(Default)]
struct Recalling {
    typed: Option<String>,
    at: Option<usize>,
}

/// What a recall key does: `(older, by prefix)`.
pub fn recall_key(keystroke: &Keystroke) -> Option<(bool, bool)> {
    let m = &keystroke.modifiers;
    if m.platform || m.alt || m.shift {
        return None;
    }
    match (keystroke.key.as_str(), m.control) {
        ("up", false) => Some((true, true)),
        ("down", false) => Some((false, true)),
        ("p", true) => Some((true, false)),
        ("n", true) => Some((false, false)),
        _ => None,
    }
}

/// The prompt's text after a recall key, and where recall stands: `None`
/// keeps the text (past the oldest entry, as Vim beeps).
fn recall_step(
    state: &mut Recalling,
    current: &str,
    older: bool,
    by_prefix: bool,
    recall: &dyn Fn(&str, Option<usize>, bool) -> Option<(usize, String)>,
) -> Option<String> {
    let typed = state.typed.get_or_insert_with(|| current.to_owned()).clone();
    let prefix = if by_prefix { typed.as_str() } else { "" };
    match recall(prefix, state.at, older) {
        Some((at, text)) => {
            state.at = Some(at);
            Some(text)
        }
        None if older => None,
        None => {
            // Past the newest: the line as typed.
            state.at = None;
            state.typed = None;
            Some(typed)
        }
    }
}

impl VimUi {
    /// Opens the prompt holding `initial`, focused; `answer` hears Enter
    /// (the text) and Escape. Backspace on an empty prompt cancels it, as
    /// in Vim.
    pub fn open_prompt(
        &mut self,
        kind: PromptKind,
        initial: &str,
        answer: impl Fn(Answer, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let answer: Rc<dyn Fn(Answer, &mut Window, &mut App)> = Rc::new(answer);
        let input = cx.new(|cx| ::ui::TextInput::sized("", initial, 13., window, cx, |_, _, _| {}));
        let weak = input.downgrade();
        input.update(cx, |input, _| {
            let answer = answer.clone();
            input.on_key(move |key, window, cx| match key {
                ::ui::InputKey::Enter { .. } => {
                    let text = weak.upgrade().map(|i| i.read(cx).text(cx)).unwrap_or_default();
                    answer(Answer::Submit(kind, text), window, cx);
                    true
                }
                ::ui::InputKey::Escape => {
                    answer(Answer::Cancel, window, cx);
                    true
                }
                _ => false,
            });
        });
        ::ui::focus_input(&input, window, cx);
        self.prompt = Some(Prompt { kind, input });
        self.message = None;
    }

    /// Up and Down (by what was typed) and ⌃P and ⌃N (every entry) in the
    /// open prompt recall its history, as Vim's command line does.
    pub fn set_recall(&mut self, recall: Recall, cx: &mut App) {
        let Some(prompt) = &self.prompt else { return };
        let input = prompt.input.downgrade();
        let focus = prompt.input.read(cx).state.read(cx).focus_handle(cx);
        let state = Rc::new(RefCell::new(Recalling::default()));
        register(&focus, move |keystroke, window, cx| {
            let Some((older, by_prefix)) = recall_key(keystroke) else { return EditorKey::Own };
            let Some(input) = input.upgrade() else { return EditorKey::Own };
            let current = input.read(cx).text(cx);
            let next = {
                let app: &App = cx;
                recall_step(&mut state.borrow_mut(), &current, older, by_prefix, &|prefix, from, older| recall(prefix, from, older, app))
            };
            if let Some(text) = next {
                input.update(cx, |input, cx| input.set_text(&text, window, cx));
            }
            EditorKey::Taken
        });
    }
}

/// [`VimUi::set_recall`]'s `Recall` for an engine's `kind` history,
/// read through `engine` when a key asks.
pub fn recall_from(
    kind: vim::HistoryKind,
    engine: impl Fn(&App, &dyn Fn(&Vim) -> Option<(usize, String)>) -> Option<(usize, String)> + 'static,
) -> Recall {
    Rc::new(move |prefix, from, older, cx| engine(cx, &|vim: &Vim| vim.recall(kind, prefix, from, older).map(|(i, t)| (i, t.to_owned()))))
}

// ---- host requests the app answers ----------------------------------------

/// An editor whose engine's host requests the app answers in one way for
/// every editor ([`handle_request`]): `:s///c`'s prompt, `:e`, `:r`, the
/// shell and filters, `q:`'s window and global marks.
pub trait VimEditor: Sized + 'static {
    fn vim_ui_mut(&mut self) -> &mut VimUi;
    /// The editor's file, and how many lines of the file come before the
    /// editor's text (a note's frontmatter, which its editor doesn't hold).
    fn vim_file(&self, cx: &App) -> Option<(std::path::PathBuf, usize)>;
    /// The editor's text.
    fn vim_text(&self, cx: &App) -> String;
    fn vim_history(&self, kind: vim::HistoryKind) -> Vec<String>;
    fn vim_focus(&self) -> FocusHandle;
    /// Runs `run` on the engine, with this editor as its host, and applies
    /// the outcome as a key's.
    fn vim_continue(
        &mut self,
        run: Box<dyn FnOnce(&mut Vim, &EditorState, &dyn vim::VimHost) -> vim::Outcome>,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
    /// `:e` or `:e!` without a file name: the file read again.
    fn vim_reload(&mut self, force: bool, window: &mut Window, cx: &mut Context<Self>);
}

fn say<T: VimEditor>(this: &mut T, message: Message, cx: &mut Context<T>) {
    this.vim_ui_mut().message = Some(message);
    cx.notify();
}

/// Where `:e`'s and `:r`'s relative names start: the file's folder, else
/// the vault.
fn base_folder<T: VimEditor>(this: &T, cx: &App) -> Option<std::path::PathBuf> {
    this.vim_file(cx).and_then(|(file, _)| file.parent().map(|p| p.to_path_buf())).or_else(|| crate::vim_app::vault(cx))
}

/// Answers the requests every editor answers alike; false leaves `request`
/// to the editor.
pub fn handle_request<T: VimEditor>(this: &mut T, request: &vim::HostRequest, window: &mut Window, cx: &mut Context<T>) -> bool {
    use vim::HostRequest as R;
    match request {
        R::ConfirmPrompt { message, from, to } => {
            let ui = this.vim_ui_mut();
            ui.message = Some(Message::Info(message.clone()));
            ui.confirm = Some((*from, *to));
            cx.notify();
        }
        R::Edit { path: Some(path), .. } => {
            let Some(base) = base_folder(this, cx) else {
                say(this, Message::Error("E32: No file name".into()), cx);
                return true;
            };
            let file = crate::vim_app::resolve(path, &base);
            if !file.is_file() {
                say(this, Message::Error(format!("E484: Can't open file {} (`:e` opens files that exist)", file.display())), cx);
                return true;
            }
            if !open_in_pane(&file, None, window, cx) {
                say(this, Message::Error(format!("E484: Can't open file {} here", file.display())), cx);
            }
        }
        R::Edit { path: None, force } => this.vim_reload(*force, window, cx),
        R::ReadFile { path, after_line } => {
            let file = match path {
                Some(path) => base_folder(this, cx).map(|base| crate::vim_app::resolve(path, &base)),
                None => this.vim_file(cx).map(|(file, _)| file),
            };
            let Some(file) = file else {
                say(this, Message::Error("E32: No file name".into()), cx);
                return true;
            };
            match std::fs::read_to_string(&file) {
                Ok(text) => {
                    let text = text.replace("\r\n", "\n");
                    let after = *after_line;
                    this.vim_continue(Box::new(move |vim, state, host| vim.read_text(state, after, &text, host)), window, cx);
                }
                Err(error) => say(this, Message::Error(format!("E484: Can't open file {}: {error}", file.display())), cx),
            }
        }
        R::ReadCommand { command, after_line } => {
            let after = *after_line;
            run_shell(this, command.clone(), None, window, cx, move |this, output, window, cx| {
                this.vim_continue(Box::new(move |vim, state, host| vim.read_text(state, after, &output, host)), window, cx);
            });
        }
        R::Filter { command, first_line, last_line, input } => {
            let (first, mut last) = (*first_line, *last_line);
            let mut input = input.clone();
            // A text ending in a line break has an empty last "line" the
            // editor counts and Vim doesn't: `:%!sort` leaves it out, so
            // the break stays at the end rather than sorting to the top.
            let text = this.vim_text(cx);
            let lines = text.split('\n').count();
            if last > first && last == lines && text.ends_with('\n') {
                last -= 1;
                if input.ends_with("\n\n") {
                    input.pop();
                }
            }
            run_shell(this, command.clone(), Some(input), window, cx, move |this, output, window, cx| {
                this.vim_continue(Box::new(move |vim, state, host| vim.filter_text(state, first, last, &output, host)), window, cx);
            });
        }
        R::Shell { command } => {
            let title = format!(":!{command}");
            run_shell(this, command.clone(), None, window, cx, move |this, output, window, cx| {
                let lines = crate::vim_app::output_lines(&output);
                if lines.len() <= 1 {
                    let text = lines.into_iter().next().unwrap_or_else(|| format!("{title}: no output"));
                    say(this, Message::Info(text), cx);
                } else {
                    crate::vim_layer::open_list(&title, lines, 0, None, window, cx);
                }
            });
        }
        R::HistoryWindow(kind) => {
            let items = this.vim_history(*kind);
            let (title, prompt) = match kind {
                vim::HistoryKind::Command => ("Command-line history (q:)", PromptKind::Command),
                vim::HistoryKind::Search => ("Search history (q/)", PromptKind::Search { forward: true }),
            };
            let editor = cx.weak_entity();
            let selected = items.len().saturating_sub(1);
            let choose: Rc<dyn Fn(String, &mut Window, &mut App)> = Rc::new(move |line, window, cx| {
                let _ = editor.update(cx, |this, cx| {
                    window.focus(&this.vim_focus(), cx);
                    this.vim_continue(
                        Box::new(move |vim, state, host| match prompt {
                            PromptKind::Search { .. } => vim.submit_search(state, &line, host),
                            _ => vim.submit_command_line(state, &line, host),
                        }),
                        window,
                        cx,
                    );
                });
            });
            crate::vim_layer::open_list(title, items, selected, Some(choose), window, cx);
        }
        R::SetGlobalMark { name, line, column, .. } => match this.vim_file(cx) {
            Some((path, before)) => {
                crate::vim_app::set_mark(*name, crate::vim_app::GlobalMark { path, line: line + before, column: *column })
            }
            None => say(this, Message::Error(format!("E20: Mark {name} needs a file, and this text has none")), cx),
        },
        R::JumpToGlobalMark { name, linewise } => {
            let Some(mark) = crate::vim_app::mark(*name) else {
                say(this, Message::Error(format!("E20: Mark not set: {name}")), cx);
                return true;
            };
            let linewise = *linewise;
            match this.vim_file(cx) {
                Some((path, before)) if path == mark.path => {
                    let text = this.vim_text(cx);
                    let pos = crate::vim_app::offset_of(&text, mark.line.saturating_sub(before).max(1), mark.column);
                    this.vim_continue(Box::new(move |vim, state, _| vim.jump_to(state, pos, linewise)), window, cx);
                }
                _ => {
                    if !mark.path.is_file() {
                        say(this, Message::Error(format!("E20: Mark {name}'s file is gone: {}", mark.path.display())), cx);
                    } else if !open_in_pane(&mark.path, Some((mark.line, mark.column, linewise)), window, cx) {
                        say(this, Message::Error(format!("E20: Can't open {} here", mark.path.display())), cx);
                    }
                }
            }
        }
        _ => return false,
    }
    true
}

/// Runs a shell command for an editor, in the vault folder; a failure is
/// the editor's error message, and `done` hears the output.
fn run_shell<T: VimEditor>(
    this: &mut T,
    command: String,
    input: Option<String>,
    window: &mut Window,
    cx: &mut Context<T>,
    done: impl FnOnce(&mut T, String, &mut Window, &mut Context<T>) + 'static,
) {
    let Some(cwd) = crate::vim_app::vault(cx).or_else(|| base_folder(this, cx)) else {
        say(this, Message::Error("E: No vault folder to run the command in".into()), cx);
        return;
    };
    say(this, Message::Info(format!("Running {command}…")), cx);
    crate::vim_app::spawn_shell(command, input, cwd, window, cx, move |this, result, window, cx| match result {
        Ok(output) => {
            this.vim_ui_mut().message = None;
            done(this, output, window, cx);
            cx.notify();
        }
        Err(error) => say(this, Message::Error(error), cx),
    });
}

/// Opens `file` in the focused pane's group (`:e`, a global mark in another
/// file), at a line (1-based in the file) and byte column; false when no
/// workspace can. It opens once the editor's key is done: the workspace
/// reads the departing view (its viewport), which is the editor asking.
fn open_in_pane(file: &std::path::Path, at: Option<(usize, usize, bool)>, window: &mut Window, cx: &mut App) -> bool {
    let Some(host) = crate::host::current() else { return false };
    let text = at.and_then(|_| std::fs::read_to_string(file).ok()).unwrap_or_default();
    let offset = at.map(|(line, column, linewise)| {
        let offset = crate::vim_app::offset_of(&text, line, column);
        if !linewise {
            return offset;
        }
        let start = text[..offset].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let line = &text[start..text[start..].find('\n').map_or(text.len(), |i| start + i)];
        start + line.find(|c: char| c != ' ' && c != '\t').unwrap_or(line.len())
    });
    let file = file.to_path_buf();
    window.defer(cx, move |window, cx| {
        let from = host.active_pane(cx);
        let options = crate::host::LinkOptions { keep: true, ..Default::default() };
        let Some(id) = host.open_note(&file, from.as_deref(), options, offset, window, cx) else { return };
        // Code files take a line and UTF-16 character instead.
        let vault = host.vault(cx);
        let relative = file.strip_prefix(&vault).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default();
        if let (Some(offset), true) = (offset, code_languages::is_code_path(&relative)) {
            let line = text[..offset].matches('\n').count();
            let start = text[..offset].rfind('\n').map(|i| i + 1).unwrap_or(0);
            let character = text[start..offset].encode_utf16().count();
            host.reveal_code(&id, line, character, window, cx);
        }
    });
    true
}

/// The status line's text after the badge: the pending keys, the
/// recording, or the message (`d2`, `recording @q`).
pub fn status_text(vim: &Vim, message: Option<&Message>) -> String {
    let mut parts = Vec::new();
    let pending = vim.pending_text();
    if !pending.is_empty() {
        parts.push(pending);
    }
    if let Some(reg) = vim.recording() {
        parts.push(format!("recording @{reg}"));
    }
    if let Some(message) = message {
        parts.push(message.text().to_owned());
    }
    parts.join("   ")
}

/// The badge's label: Vim's mode names, `(insert)` during ⌃O.
pub fn mode_label(vim: &Vim) -> &'static str {
    if vim.in_insert_command() { "(INSERT)" } else { vim.mode().label() }
}

/// The mode badge alone (a host's footer draws it: the chat composer's).
pub fn badge(vim: &Vim) -> ::ui::Badge {
    let tone = match vim.mode() {
        Mode::Normal | Mode::OperatorPending => ::ui::Tone::Neutral,
        Mode::Insert => ::ui::Tone::Accent,
        Mode::Replace => ::ui::Tone::Danger,
        Mode::Visual | Mode::VisualLine | Mode::VisualBlock => ::ui::Tone::Warning,
    };
    ::ui::Badge::new(mode_label(vim)).tone(tone)
}

/// The status line's height.
pub const STATUS_HEIGHT: f32 = 26.;

/// The editor's bottom line, as Vim's: the prompt while one is open, else
/// the mode badge with the pending keys and the last message. Solid chrome
/// inside the pane, like the find bar (docs/design-system.md: in-pane
/// chrome keeps the fill and stays solid).
pub fn status_line(vim: &Vim, ui: &VimUi, show_badge: bool, cx: &App) -> AnyElement {
    let c = ::ui::colors(cx);
    let row = div()
        .id("vim-status")
        .occlude()
        .w_full()
        .h(px(STATUS_HEIGHT))
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(8.))
        .bg(c.surface)
        .border_t_1()
        .border_color(c.border)
        .font_family(::ui::FONT)
        .text_size(::ui::Type::Small.size())
        .text_color(c.muted_foreground);
    if let Some(prompt) = &ui.prompt {
        return row
            .text_color(c.foreground)
            .child(div().font_family(::ui::MONO).child(prompt.kind.sigil()))
            .child(div().flex_1().min_w_0().font_family(::ui::MONO).child(prompt.input.clone()))
            .into_any_element();
    }
    let text = status_text(vim, ui.message.as_ref());
    let error = matches!(ui.message, Some(Message::Error(_)));
    row.when(show_badge, |row| row.child(badge(vim)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .font_family(::ui::MONO)
                .when(error, |d| d.text_color(c.danger))
                .child(text),
        )
        .into_any_element()
}

/// Rows the insert-mode completion menu shows at once.
const COMPLETION_ROWS: usize = 10;

/// The insert-mode completion menu (⌃X⌃L, ⌃X⌃N, ⌃X⌃P): the engine's
/// candidates on the floating material below the cursor's line (or above
/// it without room), the one inserted lit. It takes no keys of its own:
/// the engine's ⌃N ⌃P cycle, ⌃Y accepts and ⌃E goes back to what was typed.
pub fn completion_menu(
    items: &[String],
    selected: Option<usize>,
    mono: SharedString,
    at: crate::popup_place::Anchor,
    cx: &App,
) -> AnyElement {
    let c = ::ui::colors(cx);
    let first = selected.map_or(0, |s| s.saturating_sub(COMPLETION_ROWS - 1));
    let rows = items.iter().enumerate().skip(first).take(COMPLETION_ROWS).map(|(index, item)| {
        let line: String = item.lines().next().unwrap_or("").chars().take(120).collect();
        ::ui::MenuRow::new(("vim-completion", index), line).active(Some(index) == selected).into_any_element()
    });
    let footer = format!("{} of {} · ⌃N ⌃P · ⌃Y accepts · ⌃E undoes", selected.map_or(0, |s| s + 1), items.len());
    let popup = ::ui::Panel::popover()
        .min_w(px(220.))
        .max_w(px(560.))
        .p(px(4.))
        .font_family(mono)
        .child(div().flex().flex_col().children(rows))
        .child(
            div()
                .mt(px(4.))
                .px(px(8.))
                .pt(px(4.))
                .pb(px(2.))
                .border_t_1()
                .border_color(c.border)
                .font_family(::ui::FONT)
                .text_style(::ui::Type::Caption)
                .text_color(c.muted_foreground)
                .child(footer),
        );
    crate::popup_place::place(popup, at)
}

/// The cursor to draw for a shape, given the grapheme's box (`x`, `width`)
/// and the line's box (`top`, `height`): a block over the grapheme, a bar
/// before it, or an underline under it.
pub fn cursor_rect(shape: CursorShape, origin: Point<Pixels>, width: Pixels, height: Pixels, bar: Pixels) -> Bounds<Pixels> {
    match shape {
        CursorShape::Block => Bounds::new(origin, size(width.max(px(2.)), height)),
        CursorShape::Bar => Bounds::new(point(origin.x - bar / 2., origin.y), size(bar, height)),
        CursorShape::Underline => Bounds::new(point(origin.x, origin.y + height - px(2.)), size(width.max(px(2.)), px(2.))),
    }
}

/// The end of the grapheme at `pos` (the block's right edge), or `pos` at
/// a line's end.
pub fn grapheme_end(text: &str, pos: usize) -> usize {
    use unicode_segmentation::UnicodeSegmentation as _;
    let pos = pos.min(text.len());
    let rest = &text[pos..];
    match rest.graphemes(true).next() {
        Some(g) if g != "\n" && g != "\r\n" => pos + g.len(),
        _ => pos,
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's glob brings its own `test` attribute.
    use super::{
        EditorState, Gate, Key, KeyCode, Mode, Recalling, engine_sees, escape_returns_focus, grapheme_end, key_of, new_vim, recall_key,
        recall_step, takes_text,
    };
    use gpui_kit::{Keystroke, Modifiers};

    fn ks(text: &str) -> Keystroke {
        Keystroke::parse(text).unwrap()
    }

    #[test]
    fn keys_from_gpui() {
        assert_eq!(key_of(&ks("escape")), Some(Key::esc()));
        assert_eq!(key_of(&ks("d")), Some(Key::char('d')));
        assert_eq!(key_of(&Keystroke { key: "a".into(), key_char: Some("A".into()), modifiers: Modifiers::shift() }), Some(Key::char('A')));
        assert_eq!(key_of(&Keystroke { key: "4".into(), key_char: Some("$".into()), modifiers: Modifiers::shift() }), Some(Key::char('$')));
        assert_eq!(key_of(&ks("ctrl-w")), Some(Key::ctrl('w')));
        assert_eq!(key_of(&ks("ctrl-[")), Some(Key::ctrl('[')));
        assert_eq!(key_of(&ks("space")), Some(Key::char(' ')));
        assert_eq!(key_of(&ks("shift-tab")), Some(Key { shift: true, ..Key::new(KeyCode::Tab) }));
        assert_eq!(key_of(&ks("f6")), Some(Key::new(KeyCode::Function(6))));
        let cmd = key_of(&ks("cmd-s")).unwrap();
        assert!(cmd.cmd && cmd.code == KeyCode::Char('s'));
    }

    #[test]
    fn what_the_engine_sees() {
        let gate = Gate::default();
        assert!(engine_sees(&Key::char('d'), Mode::Normal, false, gate));
        // ⌘ chords stay the editor's and the app's in every mode.
        assert!(!engine_sees(&key_of(&ks("cmd-v")).unwrap(), Mode::Normal, false, gate));
        // IME and popups keep their keys.
        assert!(!engine_sees(&Key::esc(), Mode::Insert, false, Gate { composing: true, ..gate }));
        assert!(!engine_sees(&Key::new(KeyCode::Enter), Mode::Insert, false, Gate { popup: true, ..gate }));
        // The composer's Enter sends in normal mode, unless a command waits for it.
        let composer = Gate { enter_passes: true, ..gate };
        assert!(!engine_sees(&Key::new(KeyCode::Enter), Mode::Normal, false, composer));
        assert!(engine_sees(&Key::new(KeyCode::Enter), Mode::Normal, true, composer));
        assert!(engine_sees(&Key::new(KeyCode::Enter), Mode::Insert, false, composer));
    }

    #[test]
    fn escape_rule() {
        // Insert → normal is the engine's; Escape in normal with nothing
        // left returns focus to the pane; otherwise the editor's Escape
        // (collapse cursors, close find) comes first.
        assert!(escape_returns_focus(Some(Mode::Normal), false));
        assert!(!escape_returns_focus(Some(Mode::Normal), true));
        assert!(!escape_returns_focus(Some(Mode::Insert), false));
        assert!(!escape_returns_focus(None, false));
    }

    #[test]
    fn text_only_in_insert() {
        let state = EditorState::new("abc", Default::default());
        assert!(takes_text(None));
        let mut vim = new_vim(&state, false);
        assert!(!takes_text(Some(&vim)));
        vim.enter_insert(&state);
        assert!(takes_text(Some(&vim)));
        // The composer starts in insert.
        assert!(takes_text(Some(&new_vim(&state, true))));
    }

    #[test]
    fn prompt_history_recall() {
        // The engine's `recall` over a history, oldest first.
        let history = ["s/a/b/", "set tw=72", "sort", "s/x/y/"];
        let recall = |prefix: &str, from: Option<usize>, older: bool| -> Option<(usize, String)> {
            let from = from.unwrap_or(history.len());
            let found = if older {
                (0..from).rev().find(|&i| history[i].starts_with(prefix))
            } else {
                (from + 1..history.len()).find(|&i| history[i].starts_with(prefix))
            };
            found.map(|i| (i, history[i].to_owned()))
        };
        // Up by what was typed (`s`): the newest first, then older.
        let mut state = Recalling::default();
        assert_eq!(recall_step(&mut state, "s", true, true, &recall).as_deref(), Some("s/x/y/"));
        assert_eq!(recall_step(&mut state, "s/x/y/", true, true, &recall).as_deref(), Some("sort"));
        assert_eq!(recall_step(&mut state, "sort", true, true, &recall).as_deref(), Some("set tw=72"));
        assert_eq!(recall_step(&mut state, "set tw=72", true, true, &recall).as_deref(), Some("s/a/b/"));
        // Past the oldest: the text stays.
        assert_eq!(recall_step(&mut state, "s/a/b/", true, true, &recall), None);
        // Down to the newest, then the line as typed.
        assert_eq!(recall_step(&mut state, "s/a/b/", false, true, &recall).as_deref(), Some("set tw=72"));
        let mut state = Recalling::default();
        assert_eq!(recall_step(&mut state, "so", true, true, &recall).as_deref(), Some("sort"));
        assert_eq!(recall_step(&mut state, "sort", false, true, &recall).as_deref(), Some("so"));
        // ⌃P ignores what was typed.
        let mut state = Recalling::default();
        assert_eq!(recall_step(&mut state, "zz", true, false, &recall).as_deref(), Some("s/x/y/"));
        assert_eq!(recall_key(&gpui_kit::Keystroke::parse("up").unwrap()), Some((true, true)));
        assert_eq!(recall_key(&gpui_kit::Keystroke::parse("ctrl-n").unwrap()), Some((false, false)));
        assert_eq!(recall_key(&gpui_kit::Keystroke::parse("cmd-up").unwrap()), None);
    }

    #[test]
    fn graphemes() {
        assert_eq!(grapheme_end("ab", 0), 1);
        assert_eq!(grapheme_end("e\u{301}x", 0), 3);
        assert_eq!(grapheme_end("a\nb", 1), 1);
        assert_eq!(grapheme_end("a", 1), 1);
    }
}
