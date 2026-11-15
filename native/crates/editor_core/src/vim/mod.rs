//! A Vim engine for the editor: a state machine from keys to transactions
//! and host requests, without gpui. See docs/native-editor.md → Vim engine.
//!
//! The host (an editor element) owns the [`EditorState`] and one [`Vim`] per
//! editor:
//!
//! - every key goes to [`Vim::handle_key`] first. The [`Outcome`] lists
//!   transactions to apply in order, [`HostRequest`]s (clipboard, search
//!   and command-line prompts, scrolling, save, close, formatting,
//!   options), a status [`Message`], and when the key isn't the engine's, a
//!   [`Pass`]: to the editor's own input handling (typed text, Enter,
//!   Backspace, arrows, Cocoa's ⌃ keys and ⌘ shortcuts in insert mode) or
//!   to the app (Space and `\` leaders, ⌃W, `gt`, Escape with nothing
//!   pending, unbound keys);
//! - every transaction, the engine's and the host's own (typing, IME,
//!   paste, collaborators' edits), is applied through [`Vim::apply`], which
//!   keeps an insert session one undo step, maps marks, and keeps the mode
//!   in step with the selection (a mouse drag enters visual mode);
//! - the prompts come back through [`Vim::submit_search`],
//!   [`Vim::submit_command_line`] and [`Vim::cancel_prompt`].
//!
//! Layout comes from [`VimHost`]: the visible lines (`H` `M` `L`, `⌃D` and
//! the other scrolls), display-line motion (`gj` `gk`), the clipboard, and
//! the editor's typing pipeline for replays (`.` and macros).
//!
//! Edits are transactions on the existing model, so undo, the text CRDT and
//! collaboration work as for any other edit: a Vim change is one undo step
//! (an insert session joins its typing to the change that began it, through
//! [`Transaction::join_previous`]).

mod buf;
mod ex;
mod exec;
mod format;
mod insert;
pub mod key;
mod motion;
mod object;
mod parse;
pub mod registers;
mod search;
mod visual;

use std::collections::HashMap;

use crate::change::ChangeSet;
use crate::input::EditorCommand;
use crate::search::SearchQuery;
use crate::selection::EditorSelection;
use crate::state::{EditorState, Isolate, Transaction};
use crate::view::CommandContext;

pub use key::{Key, KeyCode, NotationError, format_keys, parse_keys};
pub use registers::{Register, RegisterKind, RegisterStore};

use buf::Buf;
use parse::{Cmd, InsertAt, Parsed, VKind};

/// The engine's mode, for the status badge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Normal,
    Insert,
    Replace,
    Visual,
    VisualLine,
    VisualBlock,
    /// An operator waits for its motion (`d` typed).
    OperatorPending,
}

impl Mode {
    /// Vim's label: `NORMAL`, `INSERT`, `REPLACE`, `VISUAL`, `V-LINE`,
    /// `V-BLOCK`, `O-PENDING`.
    pub fn label(self) -> &'static str {
        match self {
            Mode::Normal => "NORMAL",
            Mode::Insert => "INSERT",
            Mode::Replace => "REPLACE",
            Mode::Visual => "VISUAL",
            Mode::VisualLine => "V-LINE",
            Mode::VisualBlock => "V-BLOCK",
            Mode::OperatorPending => "O-PENDING",
        }
    }

    pub fn is_visual(self) -> bool {
        matches!(self, Mode::Visual | Mode::VisualLine | Mode::VisualBlock)
    }

    pub fn is_insert(self) -> bool {
        matches!(self, Mode::Insert | Mode::Replace)
    }
}

/// How the host draws the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CursorShape {
    /// Over the grapheme after the cursor (normal and visual modes).
    Block,
    /// A caret (insert mode).
    Bar,
    /// Under the grapheme (replace mode, operator pending).
    Underline,
}

/// Where a scroll puts the cursor's line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScreenPos {
    Top,
    Center,
    Bottom,
}

/// A scroll the host performs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scroll {
    /// By lines, down when positive (`⌃E` `⌃Y` `⌃D` `⌃U` `⌃F` `⌃B`). The
    /// engine has already moved the cursor where Vim puts it.
    Lines(i64),
    /// So the cursor's line is at the top, centre or bottom (`zt` `zz` `zb`).
    Cursor(ScreenPos),
}

/// Host options `:set` changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HostOption {
    Wrap,
    Number,
    RelativeNumber,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OptionValue {
    On,
    Off,
    Toggle,
}

/// Something only the host can do.
#[derive(Clone, Debug, PartialEq)]
pub enum HostRequest {
    /// Write the system clipboard (yanks and deletes to `"+`/`"*`, and to
    /// the unnamed register with [`VimOptions::unnamed_clipboard`]).
    SetClipboard(String),
    /// Show the `/` (forward) or `?` prompt; answer with
    /// [`Vim::submit_search`] or [`Vim::cancel_prompt`].
    SearchPrompt {
        forward: bool,
    },
    /// Show the `:` prompt holding `initial` (`'<,'>` from visual mode);
    /// answer with [`Vim::submit_command_line`] or [`Vim::cancel_prompt`].
    CommandLine {
        initial: String,
    },
    Scroll(Scroll),
    /// `:w`, `ZZ`.
    Save,
    /// `:q` (`force`: `:q!`, `ZQ`).
    Close {
        force: bool,
    },
    /// `=`: reformat these lines (1-based), or ignore it.
    Format {
        first_line: usize,
        last_line: usize,
    },
    /// Highlight matches of this query (after a search), or none (`:noh`).
    Highlight(Option<SearchQuery>),
    SetOption(HostOption, OptionValue),
    /// `:s///c`: show `message` (`replace with x (y/n/a/q/l/^E/^Y)?`) and
    /// highlight `from..to`, the match it asks about; the cursor is already
    /// on it. The answer is the next key, through [`Vim::handle_key`] (or
    /// [`Vim::answer_confirm`]); the engine asks again for each match.
    ConfirmPrompt {
        message: String,
        from: usize,
        to: usize,
    },
    /// `:e[dit][!] [file]`: open `path` (relative to the current file's
    /// folder, as typed), or reload the current file when `None` (`force`:
    /// discard changes).
    Edit {
        path: Option<String>,
        force: bool,
    },
    /// `:r [file]`: read `path`'s text (the current file's when `None`) and
    /// answer with [`Vim::read_text`]`(after_line, text)` (0: above the
    /// first line).
    ReadFile {
        path: Option<String>,
        after_line: usize,
    },
    /// `:r !cmd`: run `command` and answer with [`Vim::read_text`] and its
    /// output.
    ReadCommand {
        command: String,
        after_line: usize,
    },
    /// `!{motion}cmd`, `:{range}!cmd`: run `command` with `input` (the
    /// lines' text) on its standard input and answer with
    /// [`Vim::filter_text`]`(first_line, last_line, output)`.
    Filter {
        command: String,
        first_line: usize,
        last_line: usize,
        input: String,
    },
    /// `:!cmd` without a range: run `command` and show its output; the text
    /// is unchanged.
    Shell {
        command: String,
    },
    /// `q:` (`Command`), `q/` and `q?` (`Search`): show that history
    /// ([`Vim::history`]); a chosen line is answered as the prompt's would
    /// be, through [`Vim::submit_command_line`] or [`Vim::submit_search`].
    HistoryWindow(HistoryKind),
    /// `m{A-Z}`: remember this position for global mark `name` (the host
    /// keeps the file). `line` is 1-based, `column` a byte offset in it.
    SetGlobalMark {
        name: char,
        pos: usize,
        line: usize,
        column: usize,
    },
    /// `'{A-Z0-9}` and `` `{A-Z0-9} ``: go to global mark `name` (to its
    /// line's first non-blank when `linewise`); in this text, answer with
    /// [`Vim::jump_to`].
    JumpToGlobalMark {
        name: char,
        linewise: bool,
    },
}

/// The prompt histories, `q:` and `q/`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HistoryKind {
    Command,
    Search,
}

/// Who handles a key the engine passes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PassTo {
    /// The editor's own (non-Vim) input handling: typed text, IME, Enter,
    /// Backspace, Tab, arrows, ⌘ shortcuts, Cocoa's ⌃A ⌃E ⌃F ⌃B ⌃N ⌃P ⌃K.
    Editor,
    /// The app's leader, pane and workspace layer.
    App,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pass {
    pub to: PassTo,
    /// The keys, in order (`gt` is two; a count or register typed before
    /// is included).
    pub keys: Vec<Key>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Info(String),
    Error(String),
}

impl Message {
    pub fn text(&self) -> &str {
        match self {
            Message::Info(t) | Message::Error(t) => t,
        }
    }
}

/// What a key (or a prompt's answer) did.
#[derive(Debug)]
pub struct Outcome {
    /// Apply in order, each through [`Vim::apply`]; each was made for the
    /// state the one before leaves.
    pub transactions: Vec<Transaction>,
    pub requests: Vec<HostRequest>,
    /// Set when the engine didn't take the key.
    pub pass: Option<Pass>,
    pub message: Option<Message>,
    pub mode: Mode,
    pub cursor_shape: CursorShape,
    /// The keys typed so far of an unfinished command (`"a2d`), for the
    /// status line and a which-key popup.
    pub pending: String,
}

impl Outcome {
    /// Whether the engine took the key.
    pub fn handled(&self) -> bool {
        self.pass.is_none()
    }
}

/// What the engine needs from the editor it runs in. Every method has a
/// default, so a host implements only what it has.
pub trait VimHost {
    /// The first and last logical lines (1-based) in view, for `H` `M` `L`
    /// and the scrolls. `None`: unknown (`H` `M` `L` fail; scrolls assume
    /// 30 lines).
    fn visible_lines(&self, _state: &EditorState) -> Option<(usize, usize)> {
        None
    }

    /// `gj`/`gk`: the position `count` display (wrapped) lines below or
    /// above `pos`, keeping the column. `None` falls back to `j`/`k`.
    fn display_line_move(&self, _state: &EditorState, _pos: usize, _down: bool, _count: usize) -> Option<usize> {
        None
    }

    /// The system clipboard's text (`"+`, `"*`, and the unnamed register
    /// with [`VimOptions::unnamed_clipboard`]).
    fn clipboard(&self) -> Option<String> {
        None
    }

    /// Typed text, when the engine types itself (macro replays and
    /// replace mode): the editor's pipeline, so pairing and math aids
    /// apply as when the user types.
    fn type_text(&self, state: &EditorState, text: &str) -> Option<Transaction> {
        crate::input::insert_text(state, text)
    }

    /// An editor key command, when the engine runs one itself (macro
    /// replays of insert-mode keys, `⌃H`).
    fn editor_command(&self, state: &EditorState, command: EditorCommand) -> Option<Transaction> {
        crate::input::run_command(state, command, &CommandContext::default())
    }
}

/// A host with no layout or clipboard.
pub struct NoHost;

impl VimHost for NoHost {}

/// Options. The defaults are the app's: the unnamed register is the
/// system clipboard (docs/research/keymaps.md §5.4), and search ignores
/// case unless the pattern has a capital (LazyVim's `ignorecase` and
/// `smartcase`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VimOptions {
    pub unnamed_clipboard: bool,
    pub ignore_case: bool,
    pub smart_case: bool,
    /// Two spaces after `.` when joining (`'joinspaces'`; Neovim's default
    /// is off).
    pub join_spaces: bool,
    /// `'textwidth'` for `gq` and `gw` (`:set tw=72`).
    pub text_width: usize,
}

impl Default for VimOptions {
    fn default() -> Self {
        VimOptions { unnamed_clipboard: true, ignore_case: true, smart_case: true, join_spaces: false, text_width: 80 }
    }
}

/// An insert or replace session: from entering insert mode to Escape.
#[derive(Clone, Debug)]
pub(crate) struct Session {
    /// What began it, for `.` and for a count (`3o`).
    pub begin: Option<Repeatable>,
    pub at: InsertAt,
    pub count: usize,
    /// The inserted text's range, mapped through every change.
    pub start: usize,
    pub end: usize,
    pub replace: bool,
    /// Replace mode: what each typed grapheme overwrote (empty: appended).
    pub replaced: Vec<String>,
    /// A visual-block insert: collapse to the top line's cursor at Escape.
    pub block: bool,
    /// Graphemes deleted before where the insert began (Backspace past
    /// its start), which `.` deletes again.
    pub backspaced: usize,
}

/// The visual selection: its kind, and the anchor and head graphemes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Visual {
    pub kind: VKind,
    pub anchor: usize,
    pub head: usize,
}

#[derive(Clone, Debug)]
pub(crate) enum ModeState {
    Normal,
    Insert(Session),
    Visual(Visual),
}

/// A change `.` repeats.
#[derive(Clone, Debug)]
pub(crate) enum Repeatable {
    Normal(Cmd),
    /// A visual-mode command, on the same extent from the cursor: lines and
    /// (for one line) graphemes, or the block's height and width.
    Visual {
        cmd: Cmd,
        kind: VKind,
        lines: usize,
        width: usize,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct RepeatRec {
    pub what: Repeatable,
    /// The text an insert session typed.
    pub inserted: Option<String>,
    pub replace: bool,
    /// Graphemes the session backspaced over before its start.
    pub backspaced: usize,
}

/// A prompt the engine waits on.
#[derive(Clone, Debug)]
pub(crate) enum Prompt {
    Search {
        forward: bool,
        cmd: Cmd,
        visual: bool,
    },
    Command,
    /// `:s///c` asking about each match.
    Confirm(Box<ex::Confirm>),
}

/// What `U` restores: a line's text before the latest run of changes on
/// it, and the cursor's column then.
#[derive(Clone, Debug)]
pub(crate) struct LineUndo {
    pub start: usize,
    pub original: String,
    pub col: usize,
}

/// The last `:s`.
#[derive(Clone, Debug)]
pub(crate) struct Substitution {
    pub pattern: String,
    pub replacement: String,
    pub global: bool,
}

/// The Vim engine for one editor.
#[derive(Clone, Debug)]
pub struct Vim {
    pub(crate) options: VimOptions,
    pub(crate) mode: ModeState,
    /// Keys of an unfinished normal or visual command.
    pub(crate) pending: Vec<Key>,
    /// Insert mode: `⌃R` or `⌃V` waiting for its key.
    pub(crate) insert_pending: Option<Key>,
    /// `⌃O`: the insert session to resume after one normal command.
    pub(crate) resume: Option<Session>,
    pub(crate) last_visual: Option<Visual>,
    pub(crate) registers: registers::Registers,
    pub(crate) marks: HashMap<char, usize>,
    /// Vim's `curswant`: the column vertical motion keeps, valid while the
    /// cursor stays at `.0`. `usize::MAX` is "the line end" (`$`).
    pub(crate) want: Option<(usize, usize)>,
    pub(crate) last_find: Option<(char, bool, bool)>,
    pub(crate) last_search: Option<(String, bool)>,
    pub(crate) pattern_cache: Option<(String, bool, search::Pattern)>,
    pub(crate) last_sub: Option<Substitution>,
    pub(crate) repeat: Option<RepeatRec>,
    pub(crate) recording: Option<(char, Vec<Key>)>,
    pub(crate) last_play: Option<char>,
    /// Nesting of open changes (one undo step each, outermost wins).
    pub(crate) change_depth: usize,
    /// The open change has made its first transaction.
    pub(crate) change_has_tr: bool,
    pub(crate) prompt: Option<Prompt>,
    /// A prompt's text typed during a replay.
    pub(crate) collect: Option<String>,
    pub(crate) replay_depth: usize,
    /// `.` is running: its replay doesn't replace the record.
    pub(crate) replay_depth_dot: usize,
    pub(crate) message: Option<Message>,
    pub(crate) highlight: bool,
    /// The highlight changed: tell the host.
    pub(crate) highlight_dirty: bool,
    /// `⌃O` at a line end: where insert resumes if the cursor stays.
    pub(crate) resume_pos: Option<usize>,
    /// The search offset (`/foo/e+1`) `n` and `N` reuse.
    pub(crate) last_offset: exec::Offset,
    /// The jump list (`⌃O` `⌃I`) and where in it the cursor is.
    pub(crate) jumps: Vec<usize>,
    pub(crate) jump_idx: usize,
    /// The change list (`g;` `g,`).
    pub(crate) change_list: Vec<usize>,
    pub(crate) change_idx: usize,
    /// `U`'s line.
    pub(crate) line_undo: Option<LineUndo>,
    /// `U` is running: its own edit doesn't reset what it restores.
    pub(crate) undoing_line: bool,
    /// Line starts `:g` and ranged `:normal` still have to visit (a deleted
    /// line becomes `None`), innermost last.
    pub(crate) line_marks: Vec<Vec<Option<usize>>>,
    /// `:g` is running (`:s` sums its counts; nested `:g` is refused).
    pub(crate) global_busy: bool,
    pub(crate) global_subs: (usize, usize),
    /// `:p` lines printed during `:g`.
    pub(crate) printed: Vec<String>,
    pub(crate) last_shell: Option<String>,
    pub(crate) command_history: Vec<String>,
    pub(crate) search_history: Vec<String>,
    /// Insert-mode completion (`⌃X⌃L`, `⌃X⌃N`, `⌃X⌃P`) in progress.
    pub(crate) completion: Option<insert::Completion>,
    /// A key was just passed to the editor while recording: the host's next
    /// transaction is that key's (already recorded), not IME text.
    pub(crate) pass_token: bool,
    /// The last IME text recorded: its range and the recording's length
    /// before it, so a composition that replaces itself is recorded once.
    pub(crate) ime_recorded: Option<(usize, usize, usize)>,
    /// The keys of the command being run (`⌃O` passes them on when the
    /// jump list is exhausted).
    pub(crate) last_keys: Vec<Key>,
}

impl Default for Vim {
    fn default() -> Self {
        Vim::new(VimOptions::default())
    }
}

/// The transactions a key makes, worked out one after another: later ones
/// are made for the state the earlier ones leave, held in a scratch copy
/// (the rope and caches are shared; the undo history only when an undo in
/// a replay needs it).
pub(crate) struct Run<'a> {
    base: &'a EditorState,
    scratch: Option<EditorState>,
    scratch_history: bool,
    applied: usize,
    pub out: Vec<Transaction>,
    pub requests: Vec<HostRequest>,
    pub pass: Option<Pass>,
    pub host: &'a dyn VimHost,
    pub replaying: bool,
}

impl<'a> Run<'a> {
    fn new(base: &'a EditorState, host: &'a dyn VimHost) -> Run<'a> {
        Run { base, scratch: None, scratch_history: false, applied: 0, out: vec![], requests: vec![], pass: None, host, replaying: false }
    }

    /// The state after the transactions made so far.
    pub fn state(&mut self) -> &EditorState {
        if self.applied < self.out.len() {
            let base = self.base;
            let history = self.scratch_history;
            let scratch = self.scratch.get_or_insert_with(|| base.scratch(history));
            for tr in &self.out[self.applied..] {
                let undo = tr.from_history.is_some();
                scratch.apply(tr.clone());
                if undo && let Some(fix) = undo_cursor_fix(scratch) {
                    scratch.apply(fix);
                }
            }
            self.applied = self.out.len();
        }
        self.scratch.as_ref().unwrap_or(self.base)
    }

    /// The state after the transactions made so far, with its undo history.
    pub fn state_with_history(&mut self) -> &EditorState {
        if !self.scratch_history {
            self.scratch_history = true;
            if self.scratch.is_some() {
                self.scratch = None;
                self.applied = 0;
            }
        }
        self.state()
    }

    pub fn request(&mut self, request: HostRequest) {
        self.requests.push(request);
    }
}

/// After an undo or redo: one cursor at the start of the restored
/// selection, on a grapheme (Vim's cursor after `u`).
fn undo_cursor_fix(state: &EditorState) -> Option<Transaction> {
    let buf = Buf::new(state);
    let main = state.selection().main();
    // The top of a restored block, as Vim's cursor after `u`.
    let from = state.selection().ranges().iter().map(|r| r.from).min().unwrap_or(main.from);
    let pos = buf.clamp_normal(from);
    let sel = state.selection();
    (sel.ranges().len() > 1 || !main.is_empty() || main.head() != pos)
        .then(|| state.select(EditorSelection::single_cursor(pos)).add_to_history(false))
}

impl Vim {
    pub fn new(options: VimOptions) -> Vim {
        Vim {
            options,
            mode: ModeState::Normal,
            pending: vec![],
            insert_pending: None,
            resume: None,
            last_visual: None,
            registers: Default::default(),
            marks: HashMap::new(),
            want: None,
            last_find: None,
            last_search: None,
            pattern_cache: None,
            last_sub: None,
            repeat: None,
            recording: None,
            last_play: None,
            change_depth: 0,
            change_has_tr: false,
            prompt: None,
            collect: None,
            replay_depth: 0,
            replay_depth_dot: 0,
            message: None,
            highlight: false,
            highlight_dirty: false,
            resume_pos: None,
            last_offset: exec::Offset::None,
            jumps: vec![],
            jump_idx: 0,
            change_list: vec![],
            change_idx: 0,
            line_undo: None,
            undoing_line: false,
            line_marks: vec![],
            global_busy: false,
            global_subs: (0, 0),
            printed: vec![],
            last_shell: None,
            command_history: vec![],
            search_history: vec![],
            completion: None,
            pass_token: false,
            ime_recorded: None,
            last_keys: vec![],
        }
    }

    /// A prompt history, oldest first (`q:` shows it).
    pub fn history(&self, kind: HistoryKind) -> &[String] {
        match kind {
            HistoryKind::Command => &self.command_history,
            HistoryKind::Search => &self.search_history,
        }
    }

    /// For a prompt's Up and Down (or ⌃P and ⌃N): the entry older (or
    /// newer) than the one at `from` (`None`: the line being typed) that
    /// starts with `prefix` (what was typed before recalling; ⌃P and ⌃N
    /// pass `""`). Returns its index and text, or `None` past either end,
    /// where the prompt shows what was typed again.
    pub fn recall(&self, kind: HistoryKind, prefix: &str, from: Option<usize>, older: bool) -> Option<(usize, &str)> {
        let list = self.history(kind);
        let from = from.unwrap_or(list.len()).min(list.len());
        let found = if older {
            (0..from).rev().find(|&i| list[i].starts_with(prefix))
        } else {
            (from + 1..list.len()).find(|&i| list[i].starts_with(prefix))
        };
        found.map(|i| (i, list[i].as_str()))
    }

    pub(crate) fn add_history(&mut self, kind: HistoryKind, text: &str) {
        if text.is_empty() {
            return;
        }
        let list = match kind {
            HistoryKind::Command => &mut self.command_history,
            HistoryKind::Search => &mut self.search_history,
        };
        list.retain(|t| t != text);
        list.push(text.to_string());
        if list.len() > 100 {
            list.remove(0);
        }
    }

    /// The insert-mode completion menu, for a host that draws one: the
    /// candidates and the one inserted (`None`: back at what was typed).
    pub fn completion_menu(&self) -> Option<(&[String], Option<usize>)> {
        self.completion.as_ref().map(|c| (c.items.as_slice(), c.index.checked_sub(1)))
    }

    pub fn options(&self) -> &VimOptions {
        &self.options
    }

    pub fn set_options(&mut self, options: VimOptions) {
        self.options = options;
    }

    /// The current mode.
    pub fn mode(&self) -> Mode {
        match &self.mode {
            ModeState::Insert(s) if s.replace => Mode::Replace,
            ModeState::Insert(_) => Mode::Insert,
            ModeState::Visual(v) => match v.kind {
                VKind::Char => Mode::Visual,
                VKind::Line => Mode::VisualLine,
                VKind::Block => Mode::VisualBlock,
            },
            ModeState::Normal if self.operator_pending() => Mode::OperatorPending,
            ModeState::Normal => Mode::Normal,
        }
    }

    /// `⌃O` in insert mode: one normal command, then back to insert
    /// (Vim's `-- (insert) --`).
    pub fn in_insert_command(&self) -> bool {
        self.resume.is_some()
    }

    /// The register a macro is being recorded into (`recording @a`).
    pub fn recording(&self) -> Option<char> {
        self.recording.as_ref().map(|(r, _)| *r)
    }

    pub fn cursor_shape(&self) -> CursorShape {
        match self.mode() {
            Mode::Insert => CursorShape::Bar,
            Mode::Replace | Mode::OperatorPending => CursorShape::Underline,
            _ => CursorShape::Block,
        }
    }

    /// The keys of an unfinished command, in Vim notation.
    pub fn pending_keys(&self) -> &[Key] {
        &self.pending
    }

    pub fn pending_text(&self) -> String {
        let mut text = format_keys(&self.pending);
        if let Some(k) = self.insert_pending {
            text.push_str(if k.is_ctrl('r') {
                "^R"
            } else if k.is_ctrl('x') {
                "^X"
            } else {
                "^V"
            });
        }
        text
    }

    /// Whether search matches should be highlighted (until `:noh`).
    pub fn search_highlight(&self) -> Option<SearchQuery> {
        if !self.highlight {
            return None;
        }
        let (pattern, _) = self.last_search.as_ref()?;
        let replacement = self.last_sub.as_ref().map(|s| s.replacement.as_str());
        search::translate(pattern, self.options.ignore_case, self.options.smart_case, replacement).ok().map(|p| p.query())
    }

    /// A register's contents (`'"'` for the unnamed one), without the
    /// clipboard.
    pub fn register(&self, name: char) -> Option<Register> {
        self.registers.get(Some(name), || None, false)
    }

    /// Sets a register (the host restoring them, say).
    pub fn set_register(&mut self, name: char, register: Register) {
        self.registers.set(name, register);
    }

    /// Uses `store` for the named, numbered and unnamed registers, shared
    /// with every engine given the same store (one Vim's registers across
    /// its buffers). What this engine's own store held is dropped.
    pub fn share_registers(&mut self, store: &RegisterStore) {
        self.registers.shared = store.clone();
    }

    /// The store this engine's registers live in.
    pub fn register_store(&self) -> &RegisterStore {
        &self.registers.shared
    }

    /// A mark's position (`a`–`z`, `<` `>` `[` `]` `.` `^` and `` ` ``).
    pub fn mark(&self, name: char) -> Option<usize> {
        self.marks.get(&if name == '\'' { '`' } else { name }).copied()
    }

    /// The Vim cursor: where the block is drawn (in visual mode, the head
    /// grapheme, not the selection's end).
    pub fn cursor(&self, state: &EditorState) -> usize {
        match &self.mode {
            ModeState::Visual(v) => v.head.min(state.doc().len()),
            _ => state.selection().main().head(),
        }
    }

    /// Enters insert mode without a key, as focusing a text field does
    /// (docs/research/keymaps.md §4.3: insert is decided by focus).
    pub fn enter_insert(&mut self, state: &EditorState) {
        self.pending.clear();
        let pos = state.selection().main().head();
        self.begin_change();
        self.mode = ModeState::Insert(Session {
            begin: None,
            at: InsertAt::Before,
            count: 1,
            start: pos,
            end: pos,
            replace: false,
            replaced: vec![],
            block: false,
            backspaced: 0,
        });
    }

    /// The host replaced the whole text (a chat composer cleared after
    /// sending, a note reloaded from disk) rather than changing it through
    /// [`Vim::apply`]: positions kept from the old text (marks, `gv`'s
    /// selection, `gi`'s session) can't be mapped onto the new one, so the
    /// marks are clamped to it and the rest forgotten. Call it before the
    /// next transaction; mapping a position past the new text's end would
    /// panic.
    pub fn text_replaced(&mut self, state: &EditorState) {
        let len = state.doc().len();
        for pos in self.marks.values_mut().chain(self.jumps.iter_mut()).chain(self.change_list.iter_mut()) {
            *pos = (*pos).min(len);
        }
        self.last_visual = None;
        self.resume = None;
        self.want = None;
        self.line_undo = None;
        self.completion = None;
        self.ime_recorded = None;
        for frame in &mut self.line_marks {
            frame.iter_mut().for_each(|m| *m = None);
        }
        if matches!(self.prompt, Some(Prompt::Confirm(_))) {
            self.prompt = None;
            self.change_depth = 0;
            self.change_has_tr = false;
        }
        match &mut self.mode {
            ModeState::Visual(v) => {
                v.anchor = v.anchor.min(len);
                v.head = v.head.min(len);
            }
            ModeState::Insert(s) => {
                s.start = s.start.min(len);
                s.end = s.end.min(len).max(s.start);
            }
            ModeState::Normal => {}
        }
    }

    /// Back to normal mode without a key (the editor lost focus); returns
    /// the transaction that puts the cursor on a grapheme, if any.
    pub fn enter_normal(&mut self, state: &EditorState) -> Option<Transaction> {
        let mut run = Run::new(state, &NoHost);
        match &self.mode {
            ModeState::Insert(_) => self.leave_insert(&mut run),
            ModeState::Visual(_) => self.leave_visual(&mut run, None),
            ModeState::Normal => {}
        }
        self.pending.clear();
        self.prompt = None;
        self.resume = None;
        run.out.into_iter().reduce(|a, b| a.merge(b, true))
    }

    /// Handles one key.
    pub fn handle_key(&mut self, state: &EditorState, key: Key, host: &dyn VimHost) -> Outcome {
        let mut run = Run::new(state, host);
        self.pass_token = false;
        self.ime_recorded = None;
        if let Some((_, keys)) = &mut self.recording {
            keys.push(key);
        }
        self.key(&mut run, key);
        self.finish(run)
    }

    /// The answer to a [`HostRequest::ConfirmPrompt`] (`y` `n` `a` `q` `l`,
    /// Escape, `⌃E` `⌃Y`), for a host whose prompt takes the key itself;
    /// the same as passing it to [`Vim::handle_key`].
    pub fn answer_confirm(&mut self, state: &EditorState, key: Key, host: &dyn VimHost) -> Outcome {
        self.handle_key(state, key, host)
    }

    /// The answer to [`HostRequest::ReadFile`] and
    /// [`HostRequest::ReadCommand`]: `text` goes in as lines below line
    /// `after_line` (0: above the first), as one undo step, with the cursor
    /// on the first new line.
    pub fn read_text(&mut self, state: &EditorState, after_line: usize, text: &str, host: &dyn VimHost) -> Outcome {
        let mut run = Run::new(state, host);
        self.insert_lines(&mut run, after_line, text);
        self.finish(run)
    }

    /// The answer to [`HostRequest::Filter`]: lines `first_line` to
    /// `last_line` become `output` (one undo step).
    pub fn filter_text(&mut self, state: &EditorState, first_line: usize, last_line: usize, output: &str, host: &dyn VimHost) -> Outcome {
        let mut run = Run::new(state, host);
        self.replace_lines(&mut run, first_line, last_line, output);
        self.finish(run)
    }

    /// Moves to `pos` in this text as a jump (the jump list and `` ` ``
    /// remember where the cursor was): how the host answers
    /// [`HostRequest::JumpToGlobalMark`] for a mark in this file.
    pub fn jump_to(&mut self, state: &EditorState, pos: usize, linewise: bool) -> Outcome {
        let mut run = Run::new(state, &NoHost);
        let tr = {
            let st = run.state();
            let buf = Buf::new(st);
            let from = exec::cursor(st);
            let pos = buf.floor(pos.min(buf.len()));
            let pos = if linewise { buf.first_non_blank(buf.line_at(pos)) } else { buf.clamp_normal(pos) };
            self.set_pcmark(from);
            st.select(EditorSelection::single_cursor(pos)).scroll()
        };
        if matches!(self.mode, ModeState::Visual(_)) {
            self.leave_visual(&mut run, None);
        }
        self.push(&mut run, tr);
        self.finish(run)
    }

    /// Handles keys written in Vim notation, one after another, as if
    /// typed (a host keymap's `"keys"` binding, say). Pass-throughs are
    /// dropped.
    pub fn handle_keys(&mut self, state: &EditorState, keys: &[Key], host: &dyn VimHost) -> Outcome {
        let mut run = Run::new(state, host);
        self.pass_token = false;
        self.ime_recorded = None;
        for &key in keys {
            if let Some((_, rec)) = &mut self.recording {
                rec.push(key);
            }
            self.key(&mut run, key);
        }
        self.finish(run)
    }

    /// The `/` or `?` prompt's answer. An empty pattern searches for the
    /// last one again.
    pub fn submit_search(&mut self, state: &EditorState, pattern: &str, host: &dyn VimHost) -> Outcome {
        let mut run = Run::new(state, host);
        if let Some((_, keys)) = &mut self.recording {
            keys.extend(pattern.chars().map(Key::char));
            keys.push(Key::new(KeyCode::Enter));
        }
        self.add_history(HistoryKind::Search, pattern);
        self.search_submitted(&mut run, pattern);
        self.finish(run)
    }

    /// The `:` prompt's answer.
    pub fn submit_command_line(&mut self, state: &EditorState, line: &str, host: &dyn VimHost) -> Outcome {
        let mut run = Run::new(state, host);
        if let Some((_, keys)) = &mut self.recording {
            keys.extend(line.chars().map(Key::char));
            keys.push(Key::new(KeyCode::Enter));
        }
        self.add_history(HistoryKind::Command, line.trim());
        self.prompt = None;
        self.ex(&mut run, line);
        self.after_command(&mut run);
        self.finish(run)
    }

    /// The prompt was dismissed: drop the operator waiting on it.
    pub fn cancel_prompt(&mut self, state: &EditorState) -> Outcome {
        let mut run = Run::new(state, &NoHost);
        if let Some((_, keys)) = &mut self.recording {
            keys.push(Key::esc());
        }
        if matches!(self.prompt, Some(Prompt::Confirm(_))) {
            self.confirm_key(&mut run, Key::esc());
            return self.finish(run);
        }
        self.prompt = None;
        self.after_command(&mut run);
        self.finish(run)
    }

    /// Applies `tr` to `state`, as every transaction must be: the engine's
    /// own (from an [`Outcome`]) and the host's (typing, IME, paste, mouse,
    /// collaborators). Returns it as applied, like [`EditorState::apply`].
    pub fn apply(&mut self, state: &mut EditorState, tr: Transaction) -> Transaction {
        if tr.from_vim {
            let undo = tr.from_history.is_some();
            let applied = state.apply(tr);
            if undo && let Some(fix) = undo_cursor_fix(state) {
                state.apply(fix);
            }
            return applied;
        }
        // The first host transaction after a key passed to the editor is
        // that key's, which the recording already has.
        let from_key = std::mem::take(&mut self.pass_token);
        // Filtered first: a filter may rebuild the transaction, and the undo
        // grouping must survive it.
        let mut tr = state.filter(tr);
        self.group(&mut tr);
        let undo = tr.from_history.is_some();
        if tr.doc_changed() {
            self.observe(state, &tr);
            if from_key {
                self.ime_recorded = None;
            } else {
                self.record_typed(state, &tr);
            }
        }
        if tr.doc_changed() || tr.selection.is_some() {
            // The host's own edit or click ends a completion.
            self.completion = None;
        }
        let applied = state.apply(tr);
        if applied.doc_changed() {
            self.map_positions(&applied.changes);
        }
        let selection = state.selection().clone();
        self.track_session(Some(&applied), &selection);
        self.sync_mode(state, undo);
        applied
    }

    /// The engine's own transaction: filtered now (so marks map exactly),
    /// grouped into the open change's undo step, and recorded.
    pub(crate) fn push(&mut self, run: &mut Run, tr: Transaction) {
        if tr.is_noop() {
            return;
        }
        let (mut tr, selection) = {
            let st = run.state();
            let tr = st.filter(tr);
            let selection = tr.new_selection(st.selection());
            (tr, selection)
        };
        tr.from_vim = true;
        self.group(&mut tr);
        if tr.doc_changed() {
            let st = run.state();
            self.observe(st, &tr);
            self.map_positions(&tr.changes);
        }
        self.track_session(Some(&tr), &selection);
        run.out.push(tr);
    }

    /// Before an edit is applied to `old`: the change list, `U`'s line, and
    /// Backspace past an insert's start.
    fn observe(&mut self, old: &EditorState, tr: &Transaction) {
        let text = old.text();
        let mut ranges: Vec<(usize, usize, bool, bool)> = vec![];
        tr.changes.iter_changes(|_, fa, ta, _, _, ins| ranges.push((fa, ta, ins.contains('\n'), ins.is_empty())), false);
        let Some(&(first, ..)) = ranges.first() else { return };
        if tr.from_history.is_some() {
            self.line_undo = None;
            return;
        }
        // The change list: a new entry unless close to the last one (Vim:
        // the same line, within 'textwidth' columns).
        let line = old.line_at(first);
        let width = if self.options.text_width == 0 { 79 } else { self.options.text_width };
        let close = self.change_list.last().is_some_and(|&p| {
            let pl = old.line_at(p.min(text.len()));
            pl.number == line.number && (p - pl.from).abs_diff(first - line.from) <= width
        });
        if close {
            *self.change_list.last_mut().expect("close to one") = first;
        } else {
            self.change_list.push(first);
            if self.change_list.len() > 100 {
                self.change_list.remove(0);
            }
        }
        self.change_idx = self.change_list.len();
        // `U`: the line's text before the latest run of changes on it.
        if !self.undoing_line {
            let lo = ranges.iter().map(|r| r.0).min().unwrap_or(first);
            let hi = ranges.iter().map(|r| r.1).max().unwrap_or(first);
            let line = old.line_at(lo);
            if ranges.iter().any(|r| r.2) || hi > line.to {
                self.line_undo = None;
            } else if self.line_undo.as_ref().is_none_or(|u| u.start != line.from) {
                let head = old.selection().main().head();
                let col = if (line.from..=line.to).contains(&head) { head - line.from } else { 0 };
                self.line_undo = Some(LineUndo { start: line.from, original: old.line_text(line).to_string(), col });
            }
        }
        // Backspace (or ⌃W, ⌃U) past where the insert began.
        if let ModeState::Insert(s) = &mut self.mode
            && !s.replace
            && let [(fa, ta, false, true)] = ranges[..]
            && fa < s.start
            && ta >= s.start
            && s.start <= text.len()
        {
            s.backspaced += unicode_segmentation::UnicodeSegmentation::graphemes(&text[fa..s.start], true).count();
        }
    }

    /// While recording a macro, text the host typed that no key passed
    /// to the editor accounts for (IME, dictation): recorded as the keys
    /// that type it, a composition that replaces itself once.
    fn record_typed(&mut self, old: &EditorState, tr: &Transaction) {
        if !matches!(self.mode, ModeState::Insert(_)) {
            return;
        }
        let Some((_, keys)) = &mut self.recording else { return };
        let text = old.text();
        let previous = self.ime_recorded;
        let mut last = None;
        tr.changes.iter_changes(
            |_, fa, ta, fb, _, ins| {
                match previous {
                    Some((from, to, len)) if from == fa && to == ta && len <= keys.len() => keys.truncate(len),
                    _ => {
                        let deleted = unicode_segmentation::UnicodeSegmentation::graphemes(&text[fa..ta], true).count();
                        keys.extend(std::iter::repeat_n(Key::new(KeyCode::Backspace), deleted));
                    }
                }
                let len = keys.len();
                keys.extend(ins.chars().map(|c| if c == '\n' { Key::new(KeyCode::Enter) } else { Key::char(c) }));
                last = Some((fb, fb + ins.len(), len));
            },
            false,
        );
        self.ime_recorded = last;
    }

    /// Records a jump from `pos`: the `` ` `` mark and the jump list.
    pub(crate) fn set_pcmark(&mut self, pos: usize) {
        self.marks.insert('`', pos);
        self.jumps.push(pos);
        if self.jumps.len() > 100 {
            self.jumps.remove(0);
        }
        self.jump_idx = self.jumps.len();
    }

    /// Undo grouping: a change's first transaction starts an undo step and
    /// the rest join it; outside a change, every edit is a step of its own.
    fn group(&mut self, tr: &mut Transaction) {
        if !tr.doc_changed() || tr.from_history.is_some() || tr.add_to_history == Some(false) {
            return;
        }
        if self.change_depth > 0 {
            if self.change_has_tr {
                tr.join_history = true;
            } else {
                tr.isolate = Some(match tr.isolate {
                    Some(Isolate::After | Isolate::Full) => Isolate::Full,
                    _ => Isolate::Before,
                });
                self.change_has_tr = true;
            }
        } else {
            tr.isolate = Some(Isolate::Full);
        }
    }

    pub(crate) fn begin_change(&mut self) {
        if self.change_depth == 0 {
            self.change_has_tr = false;
        }
        self.change_depth += 1;
    }

    pub(crate) fn end_change(&mut self) {
        self.change_depth = self.change_depth.saturating_sub(1);
        if self.change_depth == 0 {
            self.change_has_tr = false;
        }
    }

    /// Marks, the visual ends and the insert session follow edits.
    fn map_positions(&mut self, changes: &ChangeSet) {
        for pos in self.marks.values_mut().chain(self.jumps.iter_mut()).chain(self.change_list.iter_mut()) {
            *pos = changes.map_pos(*pos, -1);
        }
        if let Some(u) = &mut self.line_undo {
            u.start = changes.map_pos(u.start, -1);
        }
        for frame in &mut self.line_marks {
            for mark in frame.iter_mut() {
                *mark = mark.and_then(|p| changes.map_pos_mode(p, 1, crate::change::MapMode::TrackDel));
            }
        }
        if let Some(c) = &mut self.completion {
            c.start = changes.map_pos(c.start, -1);
            c.end = changes.map_pos(c.end, 1).max(c.start);
        }
        if let Some(Prompt::Confirm(c)) = &mut self.prompt {
            c.map(changes);
        }
        if let Some(v) = &mut self.last_visual {
            v.anchor = changes.map_pos(v.anchor, -1);
            v.head = changes.map_pos(v.head, -1);
        }
        match &mut self.mode {
            ModeState::Visual(v) => {
                v.anchor = changes.map_pos(v.anchor, -1);
                v.head = changes.map_pos(v.head, -1);
            }
            ModeState::Insert(s) => {
                s.start = changes.map_pos(s.start, -1);
                s.end = changes.map_pos(s.end, 1).max(s.start);
            }
            ModeState::Normal => {}
        }
        if let Some(s) = &mut self.resume {
            s.start = changes.map_pos(s.start, -1);
            s.end = changes.map_pos(s.end, 1).max(s.start);
        }
    }

    /// Insert sessions: typing grows the inserted range; moving the cursor
    /// out of it starts a new undo step and a new range (Vim breaks undo
    /// and `.` at cursor keys in insert mode).
    fn track_session(&mut self, tr: Option<&Transaction>, selection: &EditorSelection) {
        let ModeState::Insert(s) = &mut self.mode else { return };
        let head = selection.main().head();
        let changed = tr.is_some_and(|t| t.doc_changed());
        if changed {
            if head >= s.start && head > s.end {
                s.end = head;
            }
            if head < s.start {
                s.start = head;
                s.end = head;
            }
        } else if tr.is_some_and(|t| t.selection.is_some()) && head != s.end {
            s.start = head;
            s.end = head;
            if s.begin.is_some() {
                s.begin = Some(Repeatable::Normal(Cmd { reg: None, count: None, act: parse::Act::Insert(InsertAt::Before) }));
            }
            s.at = InsertAt::Before;
            s.count = 1;
            s.backspaced = 0;
            self.change_has_tr = false;
        }
    }

    /// After the host's transaction: the mode follows the selection.
    fn sync_mode(&mut self, state: &mut EditorState, undo: bool) {
        let fix = match &mut self.mode {
            ModeState::Insert(_) => None,
            ModeState::Normal => {
                if undo {
                    undo_cursor_fix(state)
                } else {
                    let main = state.selection().main();
                    let buf = Buf::new(state);
                    if !main.is_empty() && state.selection().ranges().len() == 1 {
                        // A mouse selection: visual mode, as in Zed.
                        let (anchor, head) = visual::from_selection(&buf, main.anchor(), main.head());
                        self.mode = ModeState::Visual(Visual { kind: VKind::Char, anchor, head });
                        self.pending.clear();
                        None
                    } else {
                        let pos = buf.clamp_normal(main.head());
                        (pos != main.head() || state.selection().ranges().len() > 1)
                            .then(|| state.select(EditorSelection::single_cursor(pos)).add_to_history(false))
                    }
                }
            }
            ModeState::Visual(v) => {
                let main = state.selection().main();
                let buf = Buf::new(state);
                if main.is_empty() {
                    let pos = buf.clamp_normal(main.head());
                    self.mode = ModeState::Normal;
                    (pos != main.head()).then(|| state.select(EditorSelection::single_cursor(pos)).add_to_history(false))
                } else {
                    let shown = visual::selection(&buf, v, self.want.filter(|w| w.0 == v.head).map(|w| w.1));
                    if !shown.eq(state.selection(), false) {
                        let (anchor, head) = visual::from_selection(&buf, main.anchor(), main.head());
                        *v = Visual { kind: VKind::Char, anchor, head };
                    }
                    None
                }
            }
        };
        if let Some(fix) = fix {
            state.apply(fix);
        }
    }

    fn operator_pending(&self) -> bool {
        let keys = &self.pending;
        let mut i = 0;
        if keys.first().and_then(|k| k.plain_char()) == Some('"') {
            i = 2;
        }
        while keys.get(i).and_then(|k| k.plain_char()).is_some_and(|c| c.is_ascii_digit()) {
            i += 1;
        }
        match keys.get(i).and_then(|k| k.plain_char()) {
            Some('d' | 'c' | 'y' | '>' | '<' | '=' | '!') => true,
            Some('g') => matches!(keys.get(i + 1).and_then(|k| k.plain_char()), Some('~' | 'u' | 'U' | '?' | 'q' | 'w')),
            _ => false,
        }
    }

    fn finish(&mut self, mut run: Run) -> Outcome {
        if std::mem::take(&mut self.highlight_dirty) {
            run.requests.push(HostRequest::Highlight(self.search_highlight()));
        }
        self.pass_token = run.pass.as_ref().is_some_and(|p| p.to == PassTo::Editor);
        let mode = self.mode();
        Outcome {
            transactions: run.out,
            requests: run.requests,
            pass: run.pass,
            message: self.message.take(),
            mode,
            cursor_shape: self.cursor_shape(),
            pending: self.pending_text(),
        }
    }

    /// One key, in whatever mode.
    pub(crate) fn key(&mut self, run: &mut Run, key: Key) {
        if matches!(self.prompt, Some(Prompt::Confirm(_))) {
            self.confirm_key(run, key);
            return;
        }
        if self.collect.is_some() {
            self.collect_key(run, key);
            return;
        }
        if self.prompt.is_some() && !run.replaying {
            // The host's prompt has the keys; one reaching us cancels it.
            self.prompt = None;
        }
        match &self.mode {
            ModeState::Insert(_) => self.insert_key(run, key),
            ModeState::Normal | ModeState::Visual(_) => {
                let visual = matches!(self.mode, ModeState::Visual(_));
                self.pending.push(key);
                match parse::parse(&self.pending, visual, self.recording.is_some()) {
                    Parsed::More => {}
                    Parsed::Bad => {
                        self.pending.clear();
                        self.after_command(run);
                    }
                    Parsed::App => {
                        let keys = std::mem::take(&mut self.pending);
                        if self.resume.is_some() && key.is_escape() {
                            // Escape in `⌃O`'s command: back to insert.
                            self.after_command(run);
                            return;
                        }
                        if !run.replaying {
                            let to = if keys.iter().any(|k| k.cmd || k.alt) { PassTo::Editor } else { PassTo::App };
                            run.pass = Some(Pass { to, keys });
                        }
                        self.after_command(run);
                    }
                    Parsed::Done(cmd) => {
                        self.last_keys = std::mem::take(&mut self.pending);
                        if visual {
                            self.visual_command(run, cmd);
                        } else {
                            self.normal_command(run, cmd);
                        }
                        self.after_command(run);
                    }
                }
            }
        }
    }

    /// After a complete normal command: `⌃O` returns to insert.
    pub(crate) fn after_command(&mut self, run: &mut Run) {
        if self.prompt.is_some() || !self.pending.is_empty() {
            return;
        }
        if matches!(self.mode, ModeState::Normal)
            && let Some(mut session) = self.resume.take()
        {
            let (head, restore) = {
                let st = run.state();
                let head = st.selection().main().head();
                match self.resume_pos.take() {
                    Some(p) if p != head && p <= st.doc().len() && Buf::new(st).clamp_normal(p) == head => {
                        (p, Some(st.select(EditorSelection::single_cursor(p))))
                    }
                    _ => (head, None),
                }
            };
            if let Some(tr) = restore {
                self.push(run, tr);
            }
            session.start = head;
            session.end = head;
            session.begin = None;
            session.count = 1;
            self.begin_change();
            self.mode = ModeState::Insert(session);
        }
    }

    /// A prompt's keys during a replay.
    fn collect_key(&mut self, run: &mut Run, key: Key) {
        let text = self.collect.as_mut().expect("collecting");
        if key.is_escape() {
            self.collect = None;
            self.prompt = None;
            self.after_command(run);
        } else if key.code == KeyCode::Enter {
            let text = self.collect.take().unwrap_or_default();
            match self.prompt.clone() {
                Some(Prompt::Search { .. }) => self.search_submitted(run, &text),
                Some(Prompt::Command) => {
                    self.prompt = None;
                    self.ex(run, &text);
                    self.after_command(run);
                }
                Some(Prompt::Confirm(_)) | None => {}
            }
        } else if key.code == KeyCode::Backspace {
            text.pop();
        } else if let Some(c) = key.plain_char() {
            text.push(c);
        }
    }

    /// Asks for a prompt: the host shows it, or during a replay the keys
    /// that follow are its text.
    pub(crate) fn open_prompt(&mut self, run: &mut Run, prompt: Prompt, initial: &str) {
        let request = match &prompt {
            Prompt::Search { forward, .. } => HostRequest::SearchPrompt { forward: *forward },
            Prompt::Command => HostRequest::CommandLine { initial: initial.to_string() },
            Prompt::Confirm(_) => return,
        };
        self.prompt = Some(prompt);
        if run.replaying {
            self.collect = Some(initial.to_string());
        } else {
            run.request(request);
        }
    }

    pub(crate) fn error(&mut self, text: impl Into<String>) {
        self.message = Some(Message::Error(text.into()));
    }

    pub(crate) fn info(&mut self, text: impl Into<String>) {
        if !matches!(self.message, Some(Message::Error(_))) {
            self.message = Some(Message::Info(text.into()));
        }
    }

    /// Writes a register, asking the host to write the clipboard if needed.
    pub(crate) fn store(&mut self, run: &mut Run, name: Option<char>, reg: Register, delete: bool) {
        let written = self.registers.store(name, reg, delete, self.options.unnamed_clipboard);
        if let Some(text) = written.clipboard {
            run.request(HostRequest::SetClipboard(text));
        }
    }

    /// Reads a register (`None`: the unnamed one).
    pub(crate) fn read(&self, run: &Run, name: Option<char>) -> Option<Register> {
        let host = run.host;
        self.registers.get(name, || host.clipboard(), self.options.unnamed_clipboard)
    }
}
