//! Plain editing commands: ports of the `@codemirror/commands` motion,
//! selection, deletion and indentation commands the default keymap binds on
//! macOS, plus clipboard and click-selection helpers from `@codemirror/view`.
//!
//! Text is assumed left to right, so "left" is backward. Visual-line and
//! vertical motion go through [`ViewHooks`]; without a layout they use
//! logical lines.

use crate::change::ChangeSpec;
use crate::doc::normalize_line_breaks;
use crate::selection::{EditorSelection, SelectionRange};
use crate::state::{EditorState, RangeChange, Transaction};
use crate::text::{
    CharCategory, categorize, cluster_break, count_column, floor_boundary, leading_space,
};
use crate::view::ViewHooks;

/// `setSel`: a selection change that scrolls into view.
fn set_sel(state: &EditorState, selection: EditorSelection) -> Transaction {
    state.select(selection).scroll().user_event("select")
}

/// `moveSel`: move every range; `None` when nothing moves.
fn move_sel(
    state: &EditorState,
    mut how: impl FnMut(SelectionRange) -> SelectionRange,
) -> Option<Transaction> {
    let selection = state.selection();
    let moved = EditorSelection::create(
        selection.ranges().iter().map(|&r| how(r)).collect(),
        selection.main_index(),
    );
    if moved.eq(selection, true) {
        None
    } else {
        Some(set_sel(state, moved))
    }
}

/// `extendSel`: move every range's head, keeping its anchor.
fn extend_sel(
    state: &EditorState,
    forward: bool,
    mut how: impl FnMut(SelectionRange) -> SelectionRange,
) -> Option<Transaction> {
    let selection = state.selection();
    let extended = EditorSelection::create(
        selection
            .ranges()
            .iter()
            .map(|&range| {
                let range = if range.undirectional() && (range.head() >= range.anchor()) != forward
                {
                    EditorSelection::range(range.head(), range.anchor())
                } else {
                    range
                };
                let head = how(range);
                EditorSelection::range_with(
                    range.anchor(),
                    head.head(),
                    head.goal_column,
                    head.assoc(),
                )
            })
            .collect(),
        selection.main_index(),
    );
    if extended.eq(selection, false) {
        None
    } else {
        Some(set_sel(state, extended))
    }
}

fn range_end(range: SelectionRange, forward: bool) -> SelectionRange {
    EditorSelection::cursor(if forward { range.to } else { range.from }, 0)
}

/// `view.moveByChar`: one grapheme, crossing line breaks, out of atomic
/// ranges.
pub fn move_by_char(
    state: &EditorState,
    view: &dyn ViewHooks,
    start: SelectionRange,
    forward: bool,
) -> SelectionRange {
    let pos = start.head();
    let line = state.line_at(pos);
    let target = if pos == if forward { line.to } else { line.from } {
        if line.number == if forward { state.doc().lines() } else { 1 } {
            pos
        } else if forward {
            pos + 1
        } else {
            pos - 1
        }
    } else {
        line.from + cluster_break(state.line_text(line), pos - line.from, forward)
    };
    let target = if target == pos {
        pos
    } else {
        view.skip_atomic(state, target, target > pos)
    };
    EditorSelection::cursor(target, if forward { -1 } else { 1 })
}

/// `view.moveByGroup`: across one group of word or non-word (but also
/// non-space) characters, like `byGroup`. Line breaks count as space.
pub fn move_by_group(
    state: &EditorState,
    view: &dyn ViewHooks,
    start: SelectionRange,
    forward: bool,
) -> SelectionRange {
    let mut cur = start.head();
    let mut line = state.line_at(cur);
    let mut cat: Option<CharCategory> = None;
    loop {
        let (next, category) = if cur == if forward { line.to } else { line.from } {
            if line.number == if forward { state.doc().lines() } else { 1 } {
                break;
            }
            line = state.line(if forward {
                line.number + 1
            } else {
                line.number - 1
            });
            (
                if forward { line.from } else { line.to },
                CharCategory::Space,
            )
        } else {
            let text = state.line_text(line);
            let next = line.from + cluster_break(text, cur - line.from, forward);
            (next, categorize(state.slice(cur.min(next), cur.max(next))))
        };
        match cat.as_mut() {
            None => cat = Some(category),
            Some(current) => {
                if *current == CharCategory::Space {
                    *current = category;
                }
                if *current != category {
                    break;
                }
            }
        }
        cur = next;
    }
    let pos = start.head();
    let cur = if cur == pos {
        pos
    } else {
        view.skip_atomic(state, cur, cur > pos)
    };
    EditorSelection::cursor(cur, if forward { -1 } else { 1 })
}

/// `view.moveToLineBoundary(start, forward, includeWrap)`.
pub fn move_to_line_boundary(
    state: &EditorState,
    view: &dyn ViewHooks,
    start: SelectionRange,
    forward: bool,
    include_wrap: bool,
) -> SelectionRange {
    let pos = view
        .line_boundary(state, start.head(), forward, include_wrap)
        .unwrap_or_else(|| {
            let line = state.line_at(start.head());
            if forward { line.to } else { line.from }
        });
    EditorSelection::cursor(pos, if forward { -1 } else { 1 })
}

/// `moveByLineBoundary`: to the visual line's edge, then the logical one;
/// backward stops at the end of indentation first.
fn move_by_line_boundary(
    state: &EditorState,
    view: &dyn ViewHooks,
    start: SelectionRange,
    forward: bool,
) -> SelectionRange {
    let line = state.line_at(start.head());
    let mut moved = move_to_line_boundary(state, view, start, forward, true);
    if moved.head() == start.head() && moved.head() != if forward { line.to } else { line.from } {
        moved = move_to_line_boundary(state, view, start, forward, false);
    }
    if !forward && moved.head() == line.from && !line.is_empty() {
        let text = state.line_text(line);
        let space = leading_space(&text[..floor_boundary(text, 100)]);
        if space > 0 && start.head() != line.from + space {
            moved = EditorSelection::cursor(line.from + space, 0);
        }
    }
    moved
}

/// `view.moveVertically`, with a logical-line fallback that keeps the
/// grapheme column in `goal_column`.
fn move_vertically(
    state: &EditorState,
    view: &dyn ViewHooks,
    start: SelectionRange,
    forward: bool,
    by_page: bool,
) -> SelectionRange {
    if let Some(range) = view.move_vertically(state, start, forward, by_page) {
        return range;
    }
    let line = state.line_at(start.head());
    let text = state.line_text(line);
    let goal = start.goal_column.unwrap_or_else(|| {
        count_column(text, state.config().tab_size, start.head() - line.from) as f32
    });
    let target_number = if forward {
        line.number + 1
    } else {
        line.number.wrapping_sub(1)
    };
    if target_number < 1 || target_number > state.doc().lines() {
        return EditorSelection::cursor(if forward { state.doc().len() } else { 0 }, 0)
            .with_goal_column(Some(goal));
    }
    let target = state.line(target_number);
    let target_text = state.line_text(target);
    let mut offset = 0;
    while offset < target_text.len() {
        let next = cluster_break(target_text, offset, true);
        if count_column(target_text, state.config().tab_size, next) as f32 > goal {
            break;
        }
        offset = next;
    }
    EditorSelection::cursor(target.from + offset, 0).with_goal_column(Some(goal))
}

/// `cursorCharLeft`/`Right` (ArrowLeft/ArrowRight).
pub fn cursor_char(
    state: &EditorState,
    view: &dyn ViewHooks,
    forward: bool,
) -> Option<Transaction> {
    move_sel(state, |r| {
        if r.is_empty() {
            move_by_char(state, view, r, forward)
        } else {
            range_end(r, forward)
        }
    })
}

/// `selectCharLeft`/`Right` (Shift-Arrow).
pub fn select_char(
    state: &EditorState,
    view: &dyn ViewHooks,
    forward: bool,
) -> Option<Transaction> {
    extend_sel(state, forward, |r| move_by_char(state, view, r, forward))
}

/// `cursorGroupLeft`/`Right` (Option-Arrow).
pub fn cursor_group(
    state: &EditorState,
    view: &dyn ViewHooks,
    forward: bool,
) -> Option<Transaction> {
    move_sel(state, |r| {
        if r.is_empty() {
            move_by_group(state, view, r, forward)
        } else {
            range_end(r, forward)
        }
    })
}

/// `selectGroupLeft`/`Right` (Shift-Option-Arrow).
pub fn select_group(
    state: &EditorState,
    view: &dyn ViewHooks,
    forward: bool,
) -> Option<Transaction> {
    extend_sel(state, forward, |r| move_by_group(state, view, r, forward))
}

/// `cursorLineBoundaryForward`/`Backward` (End/Home, Cmd-Right/Cmd-Left).
pub fn cursor_line_boundary(
    state: &EditorState,
    view: &dyn ViewHooks,
    forward: bool,
) -> Option<Transaction> {
    move_sel(state, |r| move_by_line_boundary(state, view, r, forward))
}

/// `selectLineBoundaryForward`/`Backward` (Shift-End/Shift-Home).
pub fn select_line_boundary(
    state: &EditorState,
    view: &dyn ViewHooks,
    forward: bool,
) -> Option<Transaction> {
    extend_sel(state, forward, |r| {
        move_by_line_boundary(state, view, r, forward)
    })
}

/// `cursorLineStart`/`End` (Ctrl-A/Ctrl-E): the logical line's ends.
pub fn cursor_line_edge(
    state: &EditorState,
    view: &dyn ViewHooks,
    forward: bool,
) -> Option<Transaction> {
    move_sel(state, |r| {
        move_to_line_boundary(state, view, r, forward, false)
    })
}

/// `selectLineStart`/`End` (Shift-Ctrl-A/E).
pub fn select_line_edge(state: &EditorState, forward: bool) -> Option<Transaction> {
    extend_sel(state, forward, |r| {
        let line = state.line_at(r.head());
        EditorSelection::cursor(if forward { line.to } else { line.from }, 0)
    })
}

/// `cursorLineUp`/`Down` (ArrowUp/ArrowDown); `by_page` for PageUp/Down.
pub fn cursor_vertical(
    state: &EditorState,
    view: &dyn ViewHooks,
    forward: bool,
    by_page: bool,
) -> Option<Transaction> {
    move_sel(state, |r| {
        if r.is_empty() || by_page {
            move_vertically(state, view, r, forward, by_page)
        } else {
            range_end(r, forward)
        }
    })
}

/// `selectLineUp`/`Down`, `selectPageUp`/`Down`.
pub fn select_vertical(
    state: &EditorState,
    view: &dyn ViewHooks,
    forward: bool,
    by_page: bool,
) -> Option<Transaction> {
    extend_sel(state, forward, |r| {
        move_vertically(state, view, r, forward, by_page)
    })
}

/// `cursorDocStart`/`End` (Cmd-Up/Cmd-Down).
pub fn cursor_doc_edge(state: &EditorState, forward: bool) -> Option<Transaction> {
    Some(set_sel(
        state,
        EditorSelection::single_cursor(if forward { state.doc().len() } else { 0 }),
    ))
}

/// `selectDocStart`/`End` (Shift-Cmd-Up/Down).
pub fn select_doc_edge(state: &EditorState, forward: bool) -> Option<Transaction> {
    let anchor = state.selection().main().anchor();
    Some(set_sel(
        state,
        EditorSelection::single(anchor, if forward { state.doc().len() } else { 0 }),
    ))
}

/// `selectAll` (Cmd-A).
pub fn select_all(state: &EditorState) -> Option<Transaction> {
    Some(
        state
            .select(EditorSelection::single(0, state.doc().len()))
            .user_event("select"),
    )
}

/// `selectedLineBlocks`: the line spans the selection touches.
fn selected_line_blocks(state: &EditorState) -> Vec<(usize, usize)> {
    let mut blocks: Vec<(usize, usize)> = vec![];
    let mut upto = 0;
    for range in state.selection().ranges() {
        let start_line = state.line_at(range.from);
        let mut end_line = state.line_at(range.to);
        if !range.is_empty() && range.to == end_line.from {
            end_line = state.line_at(range.to - 1);
        }
        if upto >= start_line.number && !blocks.is_empty() {
            blocks.last_mut().expect("non-empty").1 = end_line.to;
        } else {
            blocks.push((start_line.from, end_line.to));
        }
        upto = end_line.number + 1;
    }
    blocks
}

/// `selectLine` (Ctrl-L): expand to whole lines, including the break.
pub fn select_line(state: &EditorState) -> Option<Transaction> {
    let len = state.doc().len();
    let ranges = selected_line_blocks(state)
        .into_iter()
        .map(|(from, to)| EditorSelection::undirectional_range(from, (to + 1).min(len)))
        .collect();
    Some(
        state
            .select(EditorSelection::create(ranges, 0))
            .user_event("select"),
    )
}

/// `simplifySelection` (Escape): one range, then a cursor.
pub fn simplify_selection(state: &EditorState) -> Option<Transaction> {
    let current = state.selection();
    let selection = if current.ranges().len() > 1 {
        EditorSelection::create(vec![current.main()], 0)
    } else if !current.main().is_empty() {
        EditorSelection::create(vec![EditorSelection::cursor(current.main().head(), 0)], 0)
    } else {
        return None;
    };
    Some(set_sel(state, selection))
}

/// `groupAt` (double click): the word, space run or punctuation run at
/// `pos`. `bias` picks the side at a boundary.
pub fn group_at(state: &EditorState, pos: usize, bias: i8) -> SelectionRange {
    let line = state.line_at(pos);
    let text = state.line_text(line);
    let line_pos = pos - line.from;
    if line.is_empty() {
        return EditorSelection::cursor(pos, 0);
    }
    let bias = if line_pos == 0 {
        1
    } else if line_pos == line.len() {
        -1
    } else {
        bias
    };
    let (mut from, mut to) = (line_pos, line_pos);
    if bias < 0 {
        from = cluster_break(text, line_pos, false);
    } else {
        to = cluster_break(text, line_pos, true);
    }
    let cat = categorize(&text[from..to]);
    while from > 0 {
        let prev = cluster_break(text, from, false);
        if categorize(&text[prev..from]) != cat {
            break;
        }
        from = prev;
    }
    while to < text.len() {
        let next = cluster_break(text, to, true);
        if categorize(&text[to..next]) != cat {
            break;
        }
        to = next;
    }
    EditorSelection::range(from + line.from, to + line.from)
}

/// The triple-click range: the line and its break.
pub fn line_range_at(state: &EditorState, pos: usize) -> SelectionRange {
    let line = state.line_at(pos);
    let to = if line.to < state.doc().len() {
        line.to + 1
    } else {
        line.to
    };
    EditorSelection::range(line.from, to)
}

/// `deleteBy`: delete each selection, or for cursors from the cursor to
/// `by(range)`, skipping out of atomic ranges.
fn delete_by(
    state: &EditorState,
    view: &dyn ViewHooks,
    mut by: impl FnMut(SelectionRange) -> usize,
) -> Option<Transaction> {
    if state.read_only() {
        return None;
    }
    let mut event = "delete.selection";
    let tr = state.change_by_range(|state, range| {
        let (mut from, mut to) = (range.from, range.to);
        if from == to {
            let mut towards = by(range);
            if towards < from {
                event = "delete.backward";
                towards = view.skip_atomic(state, towards, false);
            } else if towards > from {
                event = "delete.forward";
                towards = view.skip_atomic(state, towards, true);
            }
            from = from.min(towards);
            to = to.max(towards);
        } else {
            from = view.skip_atomic(state, from, false);
            to = view.skip_atomic(state, to, true);
        }
        if from == to {
            RangeChange::keep(state, range)
        } else {
            RangeChange {
                changes: state.changes([ChangeSpec::delete(from, to)]),
                range: EditorSelection::cursor(from, if from < range.head() { -1 } else { 1 }),
                effects: vec![],
            }
        }
    });
    if tr.changes.is_empty() {
        return None;
    }
    Some(tr.scroll().user_event(event))
}

/// `deleteByChar`. Backward by indent unit within leading indentation (as
/// `deleteCharBackward` does), otherwise by grapheme.
fn delete_by_char(
    state: &EditorState,
    view: &dyn ViewHooks,
    forward: bool,
    by_indent_unit: bool,
) -> Option<Transaction> {
    delete_by(state, view, |range| {
        let mut pos = range.from;
        let line = state.line_at(pos);
        let text = state.line_text(line);
        let before = &text[..pos - line.from];
        if by_indent_unit
            && !forward
            && pos > line.from
            && pos < line.from + 200
            && before.bytes().all(|b| b == b' ' || b == b'\t')
        {
            if before.ends_with('\t') {
                return pos - 1;
            }
            let unit = state.config().indent_unit_width().max(1);
            let col = count_column(before, state.config().tab_size, usize::MAX);
            let drop = match col % unit {
                0 => unit,
                n => n,
            };
            let bytes = before.as_bytes();
            let mut i = 0;
            while i < drop && i < bytes.len() && bytes[bytes.len() - 1 - i] == b' ' {
                pos -= 1;
                i += 1;
            }
            return pos;
        }
        let mut target = line.from + cluster_break(text, pos - line.from, forward);
        if target == pos && line.number != if forward { state.doc().lines() } else { 1 } {
            target = if forward { target + 1 } else { target - 1 };
        }
        target
    })
}

/// `deleteCharBackward` (Backspace without list or markup handling).
pub fn delete_char_backward(state: &EditorState, view: &dyn ViewHooks) -> Option<Transaction> {
    delete_by_char(state, view, false, true)
}

/// `deleteCharForward` (Delete, Ctrl-D).
pub fn delete_char_forward(state: &EditorState, view: &dyn ViewHooks) -> Option<Transaction> {
    delete_by_char(state, view, true, false)
}

/// `deleteByGroup`: Option-Backspace / Option-Delete. A single space next to
/// the cursor is deleted with the following group.
pub fn delete_group(
    state: &EditorState,
    view: &dyn ViewHooks,
    forward: bool,
) -> Option<Transaction> {
    delete_by(state, view, |range| {
        let mut pos = range.head();
        let line = state.line_at(pos);
        let text = state.line_text(line);
        let mut cat: Option<CharCategory> = None;
        loop {
            if pos == if forward { line.to } else { line.from } {
                if pos == range.head()
                    && line.number != if forward { state.doc().lines() } else { 1 }
                {
                    pos = if forward { pos + 1 } else { pos - 1 };
                }
                break;
            }
            let next = line.from + cluster_break(text, pos - line.from, forward);
            let next_char = state.slice(pos.min(next), pos.max(next));
            let next_cat = categorize(next_char);
            if cat.is_some_and(|c| c != next_cat) {
                break;
            }
            if next_char != " " || pos != range.head() {
                cat = Some(next_cat);
            }
            pos = next;
        }
        pos
    })
}

/// `deleteLineBoundaryBackward`/`Forward` (Cmd-Backspace / Cmd-Delete): to
/// the visual line's edge, or the line break when already there.
pub fn delete_line_boundary(
    state: &EditorState,
    view: &dyn ViewHooks,
    forward: bool,
) -> Option<Transaction> {
    delete_by(state, view, |range| {
        let edge = move_to_line_boundary(state, view, range, forward, true).head();
        if forward {
            if range.head() < edge {
                edge
            } else {
                (range.head() + 1).min(state.doc().len())
            }
        } else if range.head() > edge {
            edge
        } else {
            range.head().saturating_sub(1)
        }
    })
}

/// `deleteToLineEnd` (Ctrl-K) and `deleteToLineStart`: to the logical line's
/// edge, or the line break when already there.
pub fn delete_to_line_edge(
    state: &EditorState,
    view: &dyn ViewHooks,
    forward: bool,
) -> Option<Transaction> {
    delete_by(state, view, |range| {
        let line = state.line_at(range.head());
        if forward {
            if range.head() < line.to {
                line.to
            } else {
                (range.head() + 1).min(state.doc().len())
            }
        } else if range.head() > line.from {
            line.from
        } else {
            range.head().saturating_sub(1)
        }
    })
}

/// `changeBySelectedLine`: `f` once per line touched by the selection.
fn change_by_selected_line(
    state: &EditorState,
    mut f: impl FnMut(crate::Line, &mut Vec<ChangeSpec>),
) -> Transaction {
    let mut at_line = 0;
    state.change_by_range(|state, range| {
        let mut changes = vec![];
        let mut pos = range.from;
        while pos <= range.to {
            let line = state.line_at(pos);
            if line.number > at_line && (range.is_empty() || range.to > line.from) {
                f(line, &mut changes);
                at_line = line.number;
            }
            pos = line.to + 1;
        }
        let set = state.changes(changes);
        RangeChange {
            range: EditorSelection::range(
                set.map_pos(range.anchor(), 1),
                set.map_pos(range.head(), 1),
            ),
            changes: set,
            effects: vec![],
        }
    })
}

/// `indentMore` (Tab outside lists, Cmd-]).
pub fn indent_more(state: &EditorState) -> Option<Transaction> {
    if state.read_only() {
        return None;
    }
    let unit = state.config().indent_unit.clone();
    Some(
        change_by_selected_line(state, |line, changes| {
            changes.push(ChangeSpec::insert(line.from, unit.as_str()))
        })
        .user_event("input.indent"),
    )
}

/// `indentLess` (Shift-Tab outside lists, Cmd-[).
pub fn indent_less(state: &EditorState) -> Option<Transaction> {
    if state.read_only() {
        return None;
    }
    let config = state.config().clone();
    Some(
        change_by_selected_line(state, |line, changes| {
            let text = state.line_text(line);
            let space = &text[..leading_space(text)];
            if space.is_empty() {
                return;
            }
            let col = count_column(space, config.tab_size, usize::MAX);
            let cols = col.saturating_sub(config.indent_unit_width());
            let insert = if config.indent_unit.starts_with('\t') {
                format!(
                    "{}{}",
                    "\t".repeat(cols / config.tab_size),
                    " ".repeat(cols % config.tab_size)
                )
            } else {
                " ".repeat(cols)
            };
            let keep = space
                .bytes()
                .zip(insert.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            changes.push(ChangeSpec::replace(
                line.from + keep,
                line.from + space.len(),
                &insert[keep..],
            ));
        })
        .user_event("delete.dedent"),
    )
}

/// What a copy or cut takes (`copiedRange`): the selected text, or whole
/// lines when every range is a cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copied {
    pub text: String,
    pub ranges: Vec<(usize, usize)>,
    /// Remember the text: pasting it back with cursors inserts whole lines.
    pub linewise: bool,
}

/// `copiedRange`.
pub fn copied(state: &EditorState) -> Copied {
    let mut content = vec![];
    let mut ranges = vec![];
    for range in state.selection().ranges().iter().filter(|r| !r.is_empty()) {
        content.push(state.slice(range.from, range.to));
        ranges.push((range.from, range.to));
    }
    let mut linewise = false;
    if content.is_empty() {
        let mut upto = 0;
        for range in state.selection().ranges() {
            let line = state.line_at(range.from);
            if line.number > upto {
                content.push(state.line_text(line));
                ranges.push((line.from, (line.to + 1).min(state.doc().len())));
            }
            upto = line.number;
        }
        linewise = true;
    }
    Copied {
        text: content.join("\n"),
        ranges,
        linewise,
    }
}

/// Cut: the copied text and the transaction deleting it (`delete.cut`).
pub fn cut(state: &EditorState) -> Option<(Copied, Transaction)> {
    if state.read_only() {
        return None;
    }
    let copied = copied(state);
    let tr = state
        .update(
            copied
                .ranges
                .iter()
                .map(|&(from, to)| ChangeSpec::delete(from, to)),
        )
        .scroll()
        .user_event("delete.cut");
    Some((copied, tr))
}

/// `doPaste`: one line per cursor when the counts match, whole lines after a
/// line-wise copy of the same text, otherwise replace the selection.
/// `last_linewise_copy` is the text of the last line-wise copy, if any.
pub fn paste(
    state: &EditorState,
    text: &str,
    last_linewise_copy: Option<&str>,
) -> Option<Transaction> {
    if state.read_only() {
        return None;
    }
    let text = normalize_line_breaks(text);
    let lines: Vec<&str> = text.split('\n').collect();
    let ranges = state.selection().ranges();
    let by_line = lines.len() == ranges.len();
    let linewise = last_linewise_copy.is_some_and(|copy| normalize_line_breaks(copy) == text)
        && ranges.iter().all(SelectionRange::is_empty);
    let mut i = 0;
    let tr = if linewise {
        let mut last_line: Option<usize> = None;
        state.change_by_range(|state, range| {
            let line = state.line_at(range.from);
            if last_line == Some(line.from) {
                return RangeChange::keep(state, range);
            }
            last_line = Some(line.from);
            let insert = format!("{}\n", if by_line { lines[i] } else { text.as_ref() });
            i += 1;
            RangeChange {
                changes: state.changes([ChangeSpec::insert(line.from, insert.as_str())]),
                range: EditorSelection::cursor(range.from + insert.len(), 0),
                effects: vec![],
            }
        })
    } else if by_line {
        state.change_by_range(|state, range| {
            let line = lines[i];
            i += 1;
            RangeChange {
                changes: state.changes([ChangeSpec::replace(range.from, range.to, line)]),
                range: EditorSelection::cursor(range.from + line.len(), 0),
                effects: vec![],
            }
        })
    } else {
        state.replace_selection(&text)
    };
    Some(tr.user_event("input.paste").scroll())
}

/// A bracket and its partner (`matchBrackets` in `@codemirror/language`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BracketMatch {
    pub start: (usize, usize),
    pub end: Option<(usize, usize)>,
    pub matched: bool,
}

/// `matchPlainBrackets`: scanning from the bracket beside `pos` (before it
/// when `dir < 0`), counting only brackets in the same kind of syntax node,
/// up to 10,000 characters.
fn match_plain_brackets(state: &EditorState, pos: usize, dir: i8) -> Option<BracketMatch> {
    const BRACKETS: &[u8] = b"()[]{}";
    let text = state.text().as_bytes();
    let start_ch = if dir < 0 { *text.get(pos.checked_sub(1)?)? } else { *text.get(pos)? };
    let bracket = BRACKETS.iter().position(|b| *b == start_ch)?;
    if (bracket % 2 == 0) != (dir > 0) {
        return None;
    }
    let tree = state.tree();
    let token = tree.resolve_inner(pos as u32, dir).kind();
    let start = if dir < 0 { (pos - 1, pos) } else { (pos, pos + 1) };
    let mut depth = 0;
    let mut scanned = 0;
    let mut at = if dir < 0 { pos } else { pos };
    loop {
        if dir > 0 && at >= text.len() || dir < 0 && at == 0 {
            return Some(BracketMatch { start, end: None, matched: false });
        }
        if scanned > 10_000 {
            return None;
        }
        let index = if dir > 0 { at } else { at - 1 };
        let ch = text[index];
        if let Some(found) = BRACKETS.iter().position(|b| *b == ch)
            && tree.resolve_inner(index as u32, 1).kind() == token
        {
            if (found % 2 == 0) == (dir > 0) {
                depth += 1;
            } else if depth == 1 {
                return Some(BracketMatch { start, end: Some((index, index + 1)), matched: found >> 1 == bracket >> 1 });
            } else {
                depth -= 1;
            }
        }
        scanned += 1;
        if dir > 0 { at += 1 } else { at -= 1 }
    }
}

/// `bracketDeco`: for each empty selection, the bracket before the caret,
/// after it, or beside those (`afterCursor`).
pub fn bracket_matches(state: &EditorState) -> Vec<BracketMatch> {
    let len = state.text().len();
    state
        .selection()
        .ranges()
        .iter()
        .filter(|range| range.is_empty())
        .filter_map(|range| {
            let head = range.head();
            match_plain_brackets(state, head, -1)
                .or_else(|| (head > 0).then(|| match_plain_brackets(state, head - 1, 1)).flatten())
                .or_else(|| match_plain_brackets(state, head, 1))
                .or_else(|| (head < len).then(|| match_plain_brackets(state, head + 1, -1)).flatten())
        })
        .collect()
}

/// `state.wordAt(pos)`: the run of word characters around `pos`, if any.
pub fn word_at(state: &EditorState, pos: usize) -> Option<SelectionRange> {
    let line = state.line_at(pos);
    let text = state.line_text(line);
    let (mut start, mut end) = (pos - line.from, pos - line.from);
    while start > 0 {
        let prev = cluster_break(text, start, false);
        if categorize(&text[prev..start]) != crate::text::CharCategory::Word {
            break;
        }
        start = prev;
    }
    while end < text.len() {
        let next = cluster_break(text, end, true);
        if categorize(&text[end..next]) != crate::text::CharCategory::Word {
            break;
        }
        end = next;
    }
    (start != end).then(|| EditorSelection::range(start + line.from, end + line.from))
}

/// `findNextOccurrence`: the next match of `query` after the last range,
/// wrapping once; whole words only when the main selection is a word.
fn find_next_occurrence(state: &EditorState, query: &str) -> Option<(usize, usize)> {
    let selection = state.selection();
    let ranges = selection.ranges();
    let main = selection.main();
    let full_word = word_at(state, main.head()).is_some_and(|w| w.from == main.from && w.to == main.to);
    let text = state.text();
    let last = ranges[ranges.len() - 1];
    let accept = |from: usize, to: usize, cycled: bool| {
        if cycled && ranges.iter().any(|r| r.from == from) {
            return false;
        }
        !full_word || word_at(state, from).is_some_and(|w| w.from == from && w.to == to)
    };
    let mut at = last.to;
    while let Some(found) = text[at..].find(query) {
        let from = at + found;
        if accept(from, from + query.len(), false) {
            return Some((from, from + query.len()));
        }
        at = from + query.len().max(1);
    }
    // `SearchCursor(doc, query, 0, max(0, last.from - 1))`.
    let limit = last.from.saturating_sub(1);
    let mut at = 0;
    while let Some(found) = text[at..limit.max(at)].find(query) {
        let from = at + found;
        if accept(from, from + query.len(), true) {
            return Some((from, from + query.len()));
        }
        at = from + query.len().max(1);
    }
    None
}

/// `selectNextOccurrence` (Mod-d): with an empty range, select the words
/// at the cursors; otherwise add the next occurrence of the selected text.
pub fn select_next_occurrence(state: &EditorState) -> Option<Transaction> {
    let selection = state.selection();
    let ranges = selection.ranges();
    if ranges.iter().any(|r| r.is_empty()) {
        let words: Vec<SelectionRange> = ranges
            .iter()
            .map(|r| word_at(state, r.head()).unwrap_or_else(|| EditorSelection::cursor(r.head(), 0)))
            .collect();
        let next = EditorSelection::create(words, selection.main_index());
        return (!next.eq(selection, false)).then(|| state.select(next));
    }
    let query = state.slice(ranges[0].from, ranges[0].to).to_owned();
    if ranges.iter().any(|r| state.slice(r.from, r.to) != query) {
        return None;
    }
    let (from, to) = find_next_occurrence(state, &query)?;
    Some(state.select(selection.add_range(EditorSelection::range(from, to), false)).scroll())
}

/// `selectSelectionMatches` (Mod-Shift-l): every occurrence of the main
/// selection's text becomes a range.
pub fn select_selection_matches(state: &EditorState) -> Option<Transaction> {
    let selection = state.selection();
    let main = selection.main();
    if selection.ranges().len() > 1 || main.is_empty() {
        return None;
    }
    let query = state.slice(main.from, main.to);
    let text = state.text();
    let mut ranges = Vec::new();
    let mut main_index = 0;
    let mut at = 0;
    while let Some(found) = text[at..].find(query) {
        let from = at + found;
        if from == main.from {
            main_index = ranges.len();
        }
        if ranges.len() > 1000 {
            return None;
        }
        ranges.push(EditorSelection::range(from, from + query.len()));
        at = from + query.len().max(1);
    }
    (!ranges.is_empty()).then(|| state.select(EditorSelection::create(ranges, main_index)).user_event("select.search.matches"))
}

#[cfg(test)]
mod occurrence_tests {
    use super::*;
    use crate::state::Config;

    #[test]
    fn next_occurrence_adds_ranges() {
        let mut state = EditorState::new("foo bar foo foobar foo", Config::default()).with_selection(EditorSelection::single(1, 1));
        let tr = select_next_occurrence(&state).unwrap();
        state.apply(tr);
        assert_eq!((state.selection().main().from, state.selection().main().to), (0, 3));
        let tr = select_next_occurrence(&state).unwrap();
        state.apply(tr);
        // Whole words: `foobar` is skipped.
        let ranges: Vec<(usize, usize)> = state.selection().ranges().iter().map(|r| (r.from, r.to)).collect();
        assert_eq!(ranges, vec![(0, 3), (8, 11)]);
        let tr = select_next_occurrence(&state).unwrap();
        state.apply(tr);
        assert_eq!(state.selection().ranges().len(), 3);
        // One range only (`sel.ranges.length > 1` declines).
        assert!(select_selection_matches(&state).is_none());
        state.apply(state.select(EditorSelection::single(0, 3)));
        let tr = select_selection_matches(&state).unwrap();
        state.apply(tr);
        assert_eq!(state.selection().ranges().len(), 4);
    }
}
