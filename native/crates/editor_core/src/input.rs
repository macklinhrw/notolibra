//! The editor's input pipeline: typed text, IME composition, paste, and key
//! commands, each resolved through the same chain of handlers, in the same
//! precedence, as the Electron editor's CodeMirror extensions:
//!
//! - typed text: `markdownPairing`'s input handler, then `emptyListInput`
//!   (live editor), then the default insert;
//! - keys: `markdownPairing`'s and the live list keymap (both
//!   `Prec.highest`, pairing first), then `@codemirror/lang-markdown`'s
//!   keymap (`Prec.high`), then `indentWithTab`, then `defaultKeymap` and
//!   `historyKeymap` with their macOS bindings.
//!
//! Each function returns the transaction to apply, or `None` when nothing
//! handles the input (the element may then beep or pass it on).

use crate::change::ChangeSpec;
use crate::commands as cmd;
use crate::history;
use crate::lists;
use crate::markup;
use crate::pairing::{apply_markdown_pair, pairing_command};
use crate::selection::EditorSelection;
use crate::state::{EditorState, Transaction};
use crate::view::CommandContext;

/// Text typed outside IME composition, replacing the selection.
pub fn insert_text(state: &EditorState, text: &str) -> Option<Transaction> {
    let range = state.selection().main();
    insert_text_in_range(state, range.from, range.to, text)
}

/// Text typed outside IME composition replacing `from..to` (usually the
/// main selection; the platform may name another range, e.g. autocorrect).
/// `EditorView.inputHandler`s, then `applyDefaultInsert`: when the range is
/// the selection, every cursor gets the text (`replaceSelection`);
/// otherwise just that range changes and the selection maps over it.
pub fn insert_text_in_range(
    state: &EditorState,
    from: usize,
    to: usize,
    text: &str,
) -> Option<Transaction> {
    if state.read_only() || text.is_empty() && from == to {
        return None;
    }
    if let Some(tr) = apply_markdown_pair(state, from, to, text) {
        return Some(tr);
    }
    // `closeBrackets` (basicSetup, default precedence): only for the
    // selection itself, one character at a time.
    let main = state.selection().main();
    if from == main.from
        && to == main.to
        && text.chars().count() == 1
        && let Some(tr) = crate::close_brackets::insert_bracket(state, text)
    {
        return Some(tr);
    }
    if state.config().live
        && let Some(tr) = lists::empty_list_input(state, from, to, text)
    {
        return Some(tr);
    }
    let main = state.selection().main();
    let tr = if from >= main.from && to <= main.to && (to - from) * 3 >= main.to - main.from {
        state.replace_selection(text)
    } else {
        state.update([ChangeSpec::replace(from, to, text)])
    };
    Some(tr.user_event("input.type").scroll())
}

/// Where an IME composition update stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompositionPhase {
    /// The first change of a composition (`input.type.compose.start`).
    Start,
    /// Later changes and the commit (`input.type.compose`). These always
    /// join the composition's undo step.
    Update,
}

/// An IME composition change: replace `from..to` (the marked text, or the
/// selection when the composition starts) with `text`, and put the
/// selection at `selected` (offsets within `text`; its end when `None`).
/// Pairing and list repair don't run during composition, as in CodeMirror,
/// which skips input handlers while `view.composing`.
pub fn compose(
    state: &EditorState,
    from: usize,
    to: usize,
    text: &str,
    selected: Option<(usize, usize)>,
    phase: CompositionPhase,
) -> Option<Transaction> {
    if state.read_only() {
        return None;
    }
    let (anchor, head) = selected.unwrap_or((text.len(), text.len()));
    let tr = state
        .update([ChangeSpec::replace(from, to, text)])
        .with_selection(EditorSelection::single(from + anchor, from + head))
        .user_event(match phase {
            CompositionPhase::Start => "input.type.compose.start",
            CompositionPhase::Update => "input.type.compose",
        })
        .scroll();
    Some(tr)
}

/// Paste (`doPaste`), then the live editor's paste filters.
pub fn paste(
    state: &EditorState,
    text: &str,
    last_linewise_copy: Option<&str>,
) -> Option<Transaction> {
    cmd::paste(state, text, last_linewise_copy)
}

/// Key commands, named after the keys that run them on macOS.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EditorCommand {
    /// Enter.
    Enter,
    /// Shift-Enter.
    ShiftEnter,
    /// Cmd-Enter (`insertBlankLine`).
    InsertBlankLine,
    /// Tab.
    Tab,
    /// Shift-Tab.
    ShiftTab,
    /// Cmd-] (`indentMore`).
    IndentMore,
    /// Cmd-[ (`indentLess`).
    IndentLess,
    /// Backspace.
    Backspace,
    /// Delete (forward delete) and Ctrl-D.
    Delete,
    /// Ctrl-H: plain `deleteCharBackward`.
    DeleteCharBackward,
    /// Option-Backspace.
    DeleteGroupBackward,
    /// Option-Delete.
    DeleteGroupForward,
    /// Cmd-Backspace.
    DeleteLineBoundaryBackward,
    /// Cmd-Delete.
    DeleteLineBoundaryForward,
    /// Ctrl-K.
    DeleteToLineEnd,
    /// ArrowLeft / ArrowRight, with Shift to extend.
    CharLeft {
        extend: bool,
    },
    CharRight {
        extend: bool,
    },
    /// Option-ArrowLeft / Option-ArrowRight.
    GroupLeft {
        extend: bool,
    },
    GroupRight {
        extend: bool,
    },
    /// ArrowUp / ArrowDown.
    LineUp {
        extend: bool,
    },
    LineDown {
        extend: bool,
    },
    /// PageUp / PageDown (and Ctrl-ArrowUp/Down).
    PageUp {
        extend: bool,
    },
    PageDown {
        extend: bool,
    },
    /// Home and Cmd-ArrowLeft: list text start, else the line boundary.
    Home {
        extend: bool,
    },
    /// End and Cmd-ArrowRight.
    End {
        extend: bool,
    },
    /// Ctrl-A: list text start, else the logical line start.
    LineStart {
        extend: bool,
    },
    /// Ctrl-E.
    LineEnd {
        extend: bool,
    },
    /// Cmd-ArrowUp / Cmd-Home.
    DocStart {
        extend: bool,
    },
    /// Cmd-ArrowDown / Cmd-End.
    DocEnd {
        extend: bool,
    },
    /// Cmd-A.
    SelectAll,
    /// Ctrl-L.
    SelectLine,
    /// Escape.
    SimplifySelection,
    /// Cmd-Z.
    Undo,
    /// Cmd-Shift-Z.
    Redo,
    /// Cmd-U.
    UndoSelection,
    /// Cmd-Shift-U.
    RedoSelection,
}

/// Runs the first handler for `command` in the Electron editor's precedence.
pub fn run_command(
    state: &EditorState,
    command: EditorCommand,
    ctx: &CommandContext,
) -> Option<Transaction> {
    use EditorCommand::*;
    // Every edit declines in a read-only document. (A few CodeMirror
    // fallbacks, like lang-markdown's Enter, don't check themselves.)
    let edits = matches!(
        command,
        Enter
            | ShiftEnter
            | InsertBlankLine
            | Tab
            | ShiftTab
            | IndentMore
            | IndentLess
            | Backspace
            | Delete
            | DeleteCharBackward
            | DeleteGroupBackward
            | DeleteGroupForward
            | DeleteLineBoundaryBackward
            | DeleteLineBoundaryForward
            | DeleteToLineEnd
    );
    if edits && state.read_only() {
        return None;
    }
    let live = state.config().live;
    let view = ctx.view;
    // `markdownPairing`'s keymap, then the live list keymap (both highest).
    let first = |pairing: Option<&str>, list: &dyn Fn() -> Option<Transaction>| {
        pairing
            .and_then(|key| pairing_command(state, key))
            .or_else(|| if live { list() } else { None })
    };
    match command {
        Enter => first(Some("\n"), &|| lists::continue_list(state, ctx))
            // lang-markdown's own Enter (in the source editor; in the live one
            // it declines whenever continueList's fallback did).
            .or_else(|| markup::continue_markup(state, true))
            .or_else(|| markup::insert_newline_and_indent(state, false)),
        ShiftEnter => first(None, &|| lists::list_line_break(state))
            .or_else(|| markup::insert_newline_and_indent(state, false)),
        InsertBlankLine => markup::insert_newline_and_indent(state, true),
        Tab => {
            first(None, &|| lists::indent_list(state, false)).or_else(|| cmd::indent_more(state))
        }
        ShiftTab => {
            first(None, &|| lists::indent_list(state, true)).or_else(|| cmd::indent_less(state))
        }
        IndentMore => cmd::indent_more(state),
        IndentLess => cmd::indent_less(state),
        Backspace => first(Some("Backspace"), &|| lists::list_backspace(state, ctx))
            .or_else(|| {
                if state.read_only() {
                    None
                } else {
                    markup::delete_markup_backward(state)
                }
            })
            // `closeBracketsKeymap` (basicSetup), before the default keymap.
            .or_else(|| crate::close_brackets::delete_bracket_pair(state))
            .or_else(|| cmd::delete_char_backward(state, view)),
        Delete => first(None, &|| lists::list_delete(state, ctx))
            .or_else(|| cmd::delete_char_forward(state, view)),
        DeleteCharBackward => cmd::delete_char_backward(state, view),
        DeleteGroupBackward => cmd::delete_group(state, view, false),
        DeleteGroupForward => cmd::delete_group(state, view, true),
        DeleteLineBoundaryBackward => cmd::delete_line_boundary(state, view, false),
        DeleteLineBoundaryForward => cmd::delete_line_boundary(state, view, true),
        DeleteToLineEnd => cmd::delete_to_line_edge(state, view, true),
        CharLeft { extend } => motion(
            extend,
            || cmd::select_char(state, view, false),
            || cmd::cursor_char(state, view, false),
        ),
        CharRight { extend } => motion(
            extend,
            || cmd::select_char(state, view, true),
            || cmd::cursor_char(state, view, true),
        ),
        GroupLeft { extend } => motion(
            extend,
            || cmd::select_group(state, view, false),
            || cmd::cursor_group(state, view, false),
        ),
        GroupRight { extend } => motion(
            extend,
            || cmd::select_group(state, view, true),
            || cmd::cursor_group(state, view, true),
        ),
        LineUp { extend } => motion(
            extend,
            || cmd::select_vertical(state, view, false, false),
            || cmd::cursor_vertical(state, view, false, false),
        ),
        LineDown { extend } => motion(
            extend,
            || cmd::select_vertical(state, view, true, false),
            || cmd::cursor_vertical(state, view, true, false),
        ),
        PageUp { extend } => motion(
            extend,
            || cmd::select_vertical(state, view, false, true),
            || cmd::cursor_vertical(state, view, false, true),
        ),
        PageDown { extend } => motion(
            extend,
            || cmd::select_vertical(state, view, true, true),
            || cmd::cursor_vertical(state, view, true, true),
        ),
        // listHome is bound without Shift, so extending skips it.
        Home { extend } => motion(
            extend,
            || cmd::select_line_boundary(state, view, false),
            || {
                first(None, &|| lists::list_home(state))
                    .or_else(|| cmd::cursor_line_boundary(state, view, false))
            },
        ),
        End { extend } => motion(
            extend,
            || cmd::select_line_boundary(state, view, true),
            || cmd::cursor_line_boundary(state, view, true),
        ),
        LineStart { extend } => motion(
            extend,
            || cmd::select_line_edge(state, false),
            || {
                first(None, &|| lists::list_home(state))
                    .or_else(|| cmd::cursor_line_edge(state, view, false))
            },
        ),
        LineEnd { extend } => motion(
            extend,
            || cmd::select_line_edge(state, true),
            || cmd::cursor_line_edge(state, view, true),
        ),
        DocStart { extend } => motion(
            extend,
            || cmd::select_doc_edge(state, false),
            || cmd::cursor_doc_edge(state, false),
        ),
        DocEnd { extend } => motion(
            extend,
            || cmd::select_doc_edge(state, true),
            || cmd::cursor_doc_edge(state, true),
        ),
        SelectAll => cmd::select_all(state),
        SelectLine => cmd::select_line(state),
        SimplifySelection => cmd::simplify_selection(state),
        Undo => history::undo(state),
        Redo => history::redo(state),
        UndoSelection => history::undo_selection(state),
        RedoSelection => history::redo_selection(state),
    }
}

fn motion(
    extend: bool,
    select: impl FnOnce() -> Option<Transaction>,
    cursor: impl FnOnce() -> Option<Transaction>,
) -> Option<Transaction> {
    if extend { select() } else { cursor() }
}
