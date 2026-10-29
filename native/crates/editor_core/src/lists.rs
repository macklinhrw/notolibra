//! Port of `src/editor/list-commands.ts`: Markdown list editing for Enter,
//! Shift-Enter, Tab, Shift-Tab, Backspace, Delete and Home, plus the repairs
//! for text put after a bare list marker.
//!
//! Bullet focus and folding are hooks: commands read
//! [`CommandContext::focus`] and [`CommandContext::collapsed_folds`] and emit
//! [`Effect::ClearFocus`] where the TypeScript dispatches `setFocus.of(null)`.

use markdown::{Node, NodeKind};

use crate::change::{ChangeSet, ChangeSpec};
use crate::doc::Line;
use crate::markup::continue_markup;
use crate::selection::EditorSelection;
use crate::state::{EditorState, Isolate, Transaction};
use crate::text::{
    blanks_end, checkbox_at, count_column, increment_first_number, increment_list_number, is_blank,
    js_space, leading_marker, trim, trim_end, uncheck_first_task,
};
use crate::view::CommandContext;

fn from(node: Node<'_>) -> usize {
    node.from() as usize
}

fn to(node: Node<'_>) -> usize {
    node.to() as usize
}

/// An actual Markdown list item: its node, its `ListMark`, and the line the
/// marker is on.
#[derive(Clone, Copy, Debug)]
pub struct ListItem<'t> {
    pub node: Node<'t>,
    pub marker: Node<'t>,
    pub line: Line,
}

/// Port of `listItem`: the list item at `position`, excluding code, tables,
/// HTML and literal hyphens.
pub fn list_item(state: &EditorState, position: usize) -> Option<ListItem<'_>> {
    let line = state.line_at(position);
    let probe = position.min(line.from + trim_end(state.line_text(line)).len());
    let mut node = state.tree().resolve_inner(probe as u32, -1);
    while node.kind() != NodeKind::ListItem {
        if node.is(NodeKind::CodeBlock) && !trim(state.slice(from(node), to(node))).is_empty() {
            return None;
        }
        if matches!(
            node.kind(),
            NodeKind::FencedCode | NodeKind::Table | NodeKind::HTMLBlock | NodeKind::InlineCode
        ) {
            return None;
        }
        node = node.parent()?;
    }
    let marker = node.child(NodeKind::ListMark)?;
    let marker_line = state.line_at(from(marker));
    if !is_blank(state.slice(marker_line.from, from(marker))) {
        return None;
    }
    Some(ListItem {
        node,
        marker,
        line: marker_line,
    })
}

/// Port of `listTextPrefix`: the hidden list syntax,
/// `/^[ \t]*(?:[-+*]|\d+[.)])(?:[ \t]+\[[ xX]\])?[ \t]?/`, leaving further
/// user-entered spaces editable.
pub fn list_text_prefix(line: &str) -> Option<usize> {
    let marker = leading_marker(line)?;
    let blanks = blanks_end(line, marker);
    let mut end = if blanks > marker && checkbox_at(line, blanks) {
        blanks + 3
    } else {
        marker
    };
    if matches!(line.as_bytes().get(end), Some(b' ' | b'\t')) {
        end += 1;
    }
    Some(end)
}

/// `/^[ \t]*(?:[-+*]|\d+[.)])(?:[ \t]+(?:\[[ xX]\][ \t]*)?|$)/`: the marker,
/// its separator and an optional checkbox with its spaces.
fn item_prefix(line: &str) -> Option<usize> {
    let marker = leading_marker(line)?;
    let blanks = blanks_end(line, marker);
    if blanks == marker {
        return (marker == line.len()).then_some(marker);
    }
    Some(if checkbox_at(line, blanks) {
        blanks_end(line, blanks + 3)
    } else {
        blanks
    })
}

/// `/^[ \t]*(?:[-+*]|\d+[.)])(?:[ \t]+(?:\[[ xX]\][ \t]*)?)?$/`: a line with
/// only list syntax.
fn only_list_syntax(line: &str) -> bool {
    let Some(marker) = leading_marker(line) else {
        return false;
    };
    if marker == line.len() {
        return true;
    }
    let blanks = blanks_end(line, marker);
    blanks > marker
        && (blanks == line.len()
            || checkbox_at(line, blanks) && blanks_end(line, blanks + 3) == line.len())
}

/// `/^[ \t]*(?:[-+*]|\d+[.)])$/`: a bare marker.
fn bare_marker(line: &str) -> bool {
    leading_marker(line) == Some(line.len())
}

/// Group 1 of `/^([ \t]*(?:[-+*]|\d+[.)])(?:[ \t]+\[[ xX]\])?)[ \t]+$/`: the
/// marker (and checkbox) of a line that holds only them and spaces.
fn marker_before_spaces(line: &str) -> Option<usize> {
    let marker = leading_marker(line)?;
    let blanks = blanks_end(line, marker);
    if blanks > marker && checkbox_at(line, blanks) {
        let after = blanks + 3;
        if after < line.len() && blanks_end(line, after) == line.len() {
            return Some(after);
        }
    }
    (blanks > marker && blanks == line.len()).then_some(marker)
}

/// The next item's prefix: checked tasks become unchecked, numbers count
/// up, and one separator space follows.
fn next_prefix(prefix: &str) -> String {
    format!(
        "{} ",
        trim_end(&increment_list_number(&uncheck_first_task(prefix)))
    )
}

/// Port of `markdownEnter`: `insertNewlineContinueMarkup` without loose
/// lists, except that a fresh empty item gets one separator rather than the
/// parent's inherited spaces (which would behave like user-entered content).
pub fn markdown_enter(state: &EditorState) -> Option<Transaction> {
    let tr = continue_markup(state, false)?;
    let new_doc = tr.changes.apply(state.doc());
    let head = tr.new_selection(state.selection()).main().head();
    let line = new_doc.line_at(head);
    let text = new_doc.line_text(line);
    if let Some(marker) = marker_before_spaces(text)
        && text.len() > marker + 1
    {
        let from = line.from + marker;
        let fix = Transaction::new(ChangeSet::of(
            [ChangeSpec::replace(from, line.to, " ")],
            new_doc.len(),
        ))
        .with_cursor(from + 1);
        return Some(tr.merge(fix, true));
    }
    Some(tr)
}

/// A list item's child list (`BulletList` or `OrderedList`), if it has one.
fn child_list<'t>(item: &ListItem<'t>) -> Option<Node<'t>> {
    item.node.children().find(|node| matches!(node.kind(), NodeKind::BulletList | NodeKind::OrderedList))
}

/// Where the item's own text ends: before its child list, without the
/// newlines and blank lines in between.
fn own_end(state: &EditorState, item: &ListItem<'_>, text_start: usize) -> usize {
    let end = match child_list(item) {
        Some(list) => state.line_at(from(list)).from,
        None => to(item.node),
    };
    let end = end.max(text_start);
    text_start + trim_end(state.slice(text_start, end)).len()
}

/// Whether the item's subtree is folded away.
fn collapsed(ctx: &CommandContext, item: &ListItem<'_>) -> bool {
    ctx.collapsed_folds.iter().any(|region| region.anchor == from(item.marker))
}

/// The line prefix of a fresh first child: the first child's own
/// indentation and marker, or (with no children yet) the item's content
/// column and its marker.
fn child_prefix(state: &EditorState, item: &ListItem<'_>) -> String {
    if let Some(first) = child_list(item).and_then(|list| list.child(NodeKind::ListItem))
        && let Some(marker) = first.child(NodeKind::ListMark)
    {
        let line = state.line_at(from(marker));
        return format!("{} ", state.slice(line.from, to(marker)));
    }
    let indent = list_content_indent(state, from(item.marker), to(item.marker)).max(0) as usize;
    let own = state.slice(item.line.from, from(item.marker));
    let marker = state.slice(from(item.marker), to(item.marker));
    let marker = if marker.as_bytes()[0].is_ascii_digit() { "1." } else { marker };
    format!("{own}{}{marker} ", " ".repeat(indent))
}

/// The number an ordered item's marker shows (`3` for `3.`).
fn marker_number(state: &EditorState, marker: Node<'_>) -> Option<u64> {
    let text = state.slice(from(marker), to(marker));
    text[..text.len().saturating_sub(1)].parse().ok()
}

/// Renumbers ordered items from `first` on, so they count up from `next`
/// after an item was inserted before them (CodeMirror's continuation does
/// this too). Stops at the first item already numbered right.
fn renumber_from(state: &EditorState, first: Option<Node<'_>>, mut next: u64) -> Vec<ChangeSpec> {
    let mut changes = vec![];
    let mut item = first;
    while let Some(node) = item.filter(|n| n.is(NodeKind::ListItem)) {
        let Some(marker) = node.child(NodeKind::ListMark) else { break };
        let Some(number) = marker_number(state, marker) else { break };
        if number == next {
            break;
        }
        let delimiter = &state.slice(from(marker), to(marker))[number.to_string().len()..];
        changes.push(ChangeSpec::replace(from(marker), to(marker), format!("{next}{delimiter}")));
        next += 1;
        item = node.next_sibling();
    }
    changes
}

/// Text moved into a new item: its continuation lines re-indented from the
/// old item's content column to the new one's.
fn reindent(text: &str, old_column: usize, new_column: usize) -> String {
    let mut lines = text.split('\n');
    let mut out = lines.next().unwrap_or("").to_owned();
    for line in lines {
        out.push('\n');
        if !is_blank(line) {
            let strip = blanks_end(line, 0).min(old_column);
            out.push_str(&" ".repeat(new_column));
            out.push_str(&line[strip..]);
        }
    }
    out
}

/// Enter in a list item, after Logseq's outliner (`keydown-new-block` and
/// `insert-new-block!` in `frontend/handler/editor.cljs`, revision
/// 50e184962fb5e28f20c0ec34013284ecd09db8db; behavior only, no code):
///
/// - The text after the caret (left-trimmed, as `compute-fst-snd-block-text`
///   does; a selection is replaced) moves into a new item. An item with
///   children that are showing gets it as its **first child**; a leaf, or
///   an item whose children are folded away, gets it as the **next
///   sibling** after its whole subtree. Children never change parent.
/// - At the start of an item's text, an empty item opens **above** and the
///   caret stays with the text.
/// - An empty leaf: nested and the last child, it **outdents** (to just
///   after its parent); nested with siblings after it, a new empty sibling
///   opens below. A top-level empty item ends the list (in Logseq every
///   line is a block; in a Markdown note Enter must still leave a list).
/// - A focused item (bullet focus) keeps new items inside its branch: they
///   become its first children, and it never outdents.
///
/// Tasks continue unchecked and numbers count up; extra spaces after a
/// marker don't carry over.
pub fn continue_list(state: &EditorState, ctx: &CommandContext) -> Option<Transaction> {
    let selection = state.selection();
    if state.read_only() || selection.ranges().len() != 1 {
        return None;
    }
    let main = selection.main();
    let Some(item) = list_item(state, main.from) else {
        return main.is_empty().then(|| markdown_enter(state)).flatten();
    };
    let item_text = state.line_text(item.line);
    let Some(prefix_len) = item_prefix(item_text) else {
        return main.is_empty().then(|| markdown_enter(state)).flatten();
    };
    let prefix = &item_text[..prefix_len];
    let text_start = item.line.from + prefix_len;
    let own_to = own_end(state, &item, text_start);
    let (cut_from, cut_to) = (main.from.max(text_start), main.to.max(text_start));
    // A selection reaching past the item's own text is left to the default.
    if cut_to > own_to.max(text_start) && !is_blank(state.slice_lenient(own_to, cut_to)) {
        return None;
    }
    let cut_to = cut_to.min(own_to.max(cut_from));
    let before = state.slice(text_start, cut_from);
    let after_raw = state.slice(cut_to, own_to.max(cut_to));
    let after = after_raw.trim_start_matches(js_space);
    let children = child_list(&item).is_some();
    let focused = ctx.focus.is_some_and(|focus| focus.anchor == from(item.marker));
    let parent = item.node.parent().and_then(|list| list.parent()).filter(|p| p.is(NodeKind::ListItem));
    let parent_marker = parent.and_then(|p| p.child(NodeKind::ListMark));
    let has_next = item.node.next_sibling().is_some_and(|n| n.is(NodeKind::ListItem));
    let done = |tr: Transaction| Some(tr.scroll().user_event("input").isolate(Isolate::Full));

    // An empty leaf.
    if is_blank(before) && is_blank(after) && !children && !focused {
        let line_end = state.line_at(own_to.max(text_start)).to;
        let outdent_allowed = parent_marker.is_some_and(|pm| !ctx.focus.is_some_and(|focus| focus.anchor == from(pm)));
        if parent.is_some() && (has_next || !outdent_allowed) {
            let insert = format!("\n{}", next_prefix(prefix));
            let mut changes = vec![ChangeSpec::insert(line_end, insert.as_str())];
            if let Some(number) = marker_number(state, item.marker) {
                changes.extend(renumber_from(state, item.node.next_sibling(), number + 2));
            }
            return done(state.update(changes).with_cursor(line_end + insert.len()));
        }
        if let (Some(_), Some(parent_marker)) = (parent, parent_marker) {
            // The last child: outdent in place, which puts it right after its parent.
            let parent_line = state.line_at(from(parent_marker));
            let marker = increment_first_number(state.slice(from(parent_marker), to(parent_marker)));
            let next = format!("{}{marker} ", state.slice(parent_line.from, from(parent_marker)));
            let line = item.line;
            return done(state.update([ChangeSpec::replace(line.from, line_end.max(line.to), next.as_str())]).with_cursor(line.from + next.len()));
        }
        // A top-level empty item ends the list.
        let line = item.line;
        let insert = if line.number > 1 && !trim(state.line_text(state.line(line.number - 1))).is_empty() { "\n" } else { "" };
        return Some(
            state
                .update([ChangeSpec::replace(line.from, line_end.max(line.to), insert)])
                .with_cursor(line.from + insert.len())
                .scroll()
                .user_event("input"),
        );
    }

    // At the start of the text: an empty item above, the caret stays.
    if is_blank(before) && !is_blank(after) && !focused {
        // Its number is the item's own; the item keeps its text and spacing.
        let above = format!("{} \n", trim_end(&uncheck_first_task(prefix)));
        let mut changes = vec![ChangeSpec::insert(item.line.from, above.as_str())];
        if cut_from < cut_to {
            changes.push(ChangeSpec::delete(cut_from, cut_to));
        }
        if let Some(number) = marker_number(state, item.marker) {
            changes.extend(renumber_from(state, Some(item.node), number + 1));
        }
        return done(state.update(changes).with_cursor(text_start + above.len()));
    }

    // Split: the rest of the text moves into the new item.
    let old_column = text_start - item.line.from;
    let first_child = focused || children && !collapsed(ctx, &item);
    let (insert_at, new_prefix, trailing) = if first_child {
        let new_prefix = child_prefix(state, &item);
        match child_list(&item) {
            Some(list) => (state.line_at(from(list)).from, new_prefix, true),
            None => (own_to.max(cut_to), new_prefix, false),
        }
    } else {
        (state.line_at(to(item.node).max(own_to)).to.max(own_to.max(cut_to)), next_prefix(prefix), false)
    };
    let moved = reindent(after, old_column, new_prefix.len());
    let removed = own_to.max(cut_to) - cut_from;
    let (text, caret) = if trailing {
        (format!("{new_prefix}{moved}\n"), insert_at - removed + new_prefix.len())
    } else {
        (format!("\n{new_prefix}{moved}"), insert_at - removed + 1 + new_prefix.len())
    };
    let mut changes = if insert_at == own_to.max(cut_to) {
        vec![ChangeSpec::replace(cut_from, insert_at, text.as_str())]
    } else {
        vec![ChangeSpec::delete(cut_from, own_to.max(cut_to)), ChangeSpec::insert(insert_at, text.as_str())]
    };
    // Ordered items after the new one count up past it.
    let (following, number) = if first_child {
        let first = child_list(&item).and_then(|list| list.child(NodeKind::ListItem));
        (first, first.and_then(|f| f.child(NodeKind::ListMark)).and_then(|m| marker_number(state, m)).map(|n| n + 1))
    } else {
        (item.node.next_sibling(), marker_number(state, item.marker).map(|n| n + 2))
    };
    if let Some(number) = number {
        changes.extend(renumber_from(state, following, number));
    }
    done(state.update(changes).with_cursor(caret))
}

/// Port of `listLineBreak` (Shift-Enter): a continuation line inside the
/// item, aligned with its text, without another bullet.
pub fn list_line_break(state: &EditorState) -> Option<Transaction> {
    let selection = state.selection();
    if state.read_only() || selection.ranges().len() != 1 || !selection.main().is_empty() {
        return None;
    }
    let head = selection.main().head();
    let item = list_item(state, head)?;
    let prefix = state.slice(item.line.from, from(item.marker));
    let width = to(item.marker) - from(item.marker) + 1;
    let insert = format!("\n{prefix}{}", " ".repeat(width));
    Some(
        state
            .update([ChangeSpec::insert(head, insert.as_str())])
            .with_cursor(head + insert.len())
            .scroll()
            .user_event("input"),
    )
}

/// Port of `listContentIndent`: Markdown nests under the preceding item's
/// content column, including its separator width. Two spaces after `-`
/// require three columns of indentation.
fn list_content_indent(state: &EditorState, marker_from: usize, marker_to: usize) -> isize {
    let line = state.line_at(marker_from);
    let marker = state.slice(line.from, marker_to);
    let rest = state.slice(marker_to, line.to);
    let whitespace = match blanks_end(rest, 0) {
        0 => " ",
        n => &rest[..n],
    };
    let column = |s: &str| count_column(s, 4, usize::MAX) as isize;
    let padding = column(&format!("{marker}{whitespace}")) - column(marker);
    column(marker) - column(state.slice(line.from, marker_from))
        + if padding <= 4 { padding } else { 1 }
}

/// Tab, and Shift-Tab with `outdent`: moves whole items with their
/// children, as Logseq's outliner does (`indent-outdent-blocks` in
/// `deps/outliner/src/logseq/outliner/core.cljs`, revision 50e18496;
/// behavior only):
///
/// - Tab makes the item the **last child** of the item above it, which
///   unfolds if it was collapsed (the caret is set again, and a caret
///   inside a fold reveals it). The first item of a list stays put.
/// - Shift-Tab is Logseq's default "direct" outdenting: the item moves to
///   its parent's level, and the siblings that followed it become its
///   children, after its own (in Markdown, outdenting in place does that;
///   they are re-indented when the item's content column changes).
/// - A focused item (bullet focus) is not moved, and nothing outdents out
///   of its branch.
///
/// Returns `None` outside lists so ordinary prose keeps the normal Tab
/// binding.
pub fn indent_list(state: &EditorState, outdent: bool, ctx: &CommandContext) -> Option<Transaction> {
    if state.read_only() {
        return None;
    }
    let mut selected = vec![];
    for &range in state.selection().ranges() {
        selected.push((range, list_item(state, range.from)?));
    }
    let single = selected.len() == 1;
    let mut lines: std::collections::BTreeMap<usize, ChangeSpec> = Default::default();
    for (range, item) in selected {
        let parent_item = item.node.parent().and_then(|list| list.parent());
        let parent_marker = parent_item
            .filter(|p| p.is(NodeKind::ListItem))
            .and_then(|p| p.child(NodeKind::ListMark));
        let focus = ctx.focus.map(|focus| focus.anchor);
        if focus == Some(from(item.marker)) || outdent && parent_marker.is_some_and(|pm| focus == Some(from(pm))) {
            return Some(state.noop());
        }
        let previous = item.node.prev_sibling();
        // Indenting needs an older sibling to become the parent. Do not turn
        // the first item into code.
        if !outdent && !previous.is_some_and(|p| p.is(NodeKind::ListItem)) {
            return Some(state.noop());
        }
        let older_marker = previous.and_then(|p| p.child(NodeKind::ListMark));
        let own_indent = (from(item.marker) - item.line.from) as isize;
        let amount = if outdent {
            match parent_marker {
                Some(pm) => own_indent - (from(pm) - state.line_at(from(pm)).from) as isize,
                None => own_indent,
            }
        } else {
            older_marker.map_or(2, |m| list_content_indent(state, from(m), to(m)))
        };
        if amount <= 0 {
            continue;
        }
        let amount = amount as usize;
        let end = if range.is_empty() {
            to(item.node)
        } else {
            to(item.node).max(list_item(state, range.to).map_or(range.to, |i| to(i.node)))
        };
        let mut position = item.line.from;
        while position <= end {
            let line = state.line_at(position);
            if line.from == end && line.from != item.line.from {
                break;
            }
            lines.entry(line.from).or_insert_with(|| {
                let text = state.line_text(line);
                let whitespace = &text[..blanks_end(text, 0)];
                let remove = if whitespace.starts_with('\t') {
                    1
                } else {
                    amount.min(whitespace.len())
                };
                if outdent {
                    ChangeSpec::delete(line.from, line.from + remove)
                } else {
                    ChangeSpec::insert(line.from, " ".repeat(amount))
                }
            });
            position = line.to + 1;
        }
        // Direct outdenting: the following siblings must land inside the
        // outdented item's content column to become its children.
        if outdent && single && parent_marker.is_some() {
            let new_column = own_indent as usize - amount + list_content_indent(state, from(item.marker), to(item.marker)).max(0) as usize;
            let sibling_indent = own_indent as usize;
            let spaces = !state.slice(item.line.from, from(item.marker)).contains('\t');
            if spaces && sibling_indent < new_column {
                let shift = " ".repeat(new_column - sibling_indent);
                let mut next = item.node.next_sibling();
                while let Some(sibling) = next.filter(|n| n.is(NodeKind::ListItem)) {
                    let mut position = state.line_at(from(sibling)).from;
                    let end = to(sibling);
                    while position <= end {
                        let line = state.line_at(position);
                        if line.from == end && line.from != state.line_at(from(sibling)).from {
                            break;
                        }
                        if !is_blank(state.line_text(line)) {
                            lines.entry(line.from).or_insert_with(|| ChangeSpec::insert(line.from, shift.clone()));
                        }
                        position = line.to + 1;
                    }
                    next = sibling.next_sibling();
                }
            }
        }
    }
    if lines.is_empty() {
        return Some(state.noop());
    }
    let tr = state.update(lines.into_values());
    // The caret set again, not just mapped: a caret now inside a collapsed
    // item (Tab into it) reveals it, as Logseq expands the new parent.
    let selection = tr.new_selection(state.selection());
    Some(tr.with_selection(selection).scroll().user_event("input.indent").isolate(Isolate::Full))
}

/// Whether text typed at `from..to` lands right after a bare Markdown
/// marker (`-`, `1.`… with nothing after it) and so needs the marker's
/// separator first. Whitespace supplies the separator itself, and hyphens
/// after `-` stay source (`---`).
fn needs_separator(state: &EditorState, from_pos: usize, to_pos: usize, text: &str, typed: bool) -> bool {
    if state.read_only() || from_pos != to_pos || text.is_empty() || text.starts_with(js_space) {
        return false;
    }
    let Some(item) = list_item(state, from_pos) else { return false };
    let line = state.line_text(item.line);
    from_pos == item.line.to && bare_marker(line) && !(typed && trim(line) == "-" && text.chars().all(|c| c == '-'))
}

/// `emptyListInput`, for every typing aid: text typed at the caret right
/// after a bare marker is handled as if the separator had been typed
/// first. Returns the separator (a transaction without a user event, to
/// merge in front of the key's) and the state it leaves, for the key's
/// handlers to run on. Markdown pairing, closed brackets and the math aids
/// each handle their keys before plain typing would, so the repair can't
/// be one handler among them (`-` then `[` once made `-[]`, in Electron
/// too); running them after the separator keeps what they record (pairs,
/// snippets) where the text ends up.
pub fn separator_first(state: &EditorState, from_pos: usize, to_pos: usize, text: &str) -> Option<(Transaction, EditorState)> {
    let main = state.selection().main();
    if state.selection().ranges().len() != 1 || !main.is_empty() || main.head() != from_pos {
        return None;
    }
    if !needs_separator(state, from_pos, to_pos, text, true) {
        return None;
    }
    let separator = state.update([ChangeSpec::insert(from_pos, " ")]).with_cursor(from_pos + 1);
    let mut separated = state.clone();
    separated.apply(separator.clone());
    Some((separator, separated))
}

/// `emptyListPaste`, a transaction filter: paste and drop bypass the typing
/// aids, so the separator after a bare marker is added here. Only
/// insertions at an actual bare marker are repaired; pasted whitespace,
/// code, selections and each cursor stay independent.
pub fn bare_marker_paste(state: &EditorState, tr: Transaction) -> Transaction {
    if !(tr.is_user_event("input.paste") || tr.is_user_event("input.drop")) || state.read_only() {
        return tr;
    }
    let mut separators = vec![];
    tr.changes.iter_changes(
        |_, from_a, to_a, inserted_from, _, text| {
            if needs_separator(state, from_a, to_a, text, false) {
                separators.push(ChangeSpec::insert(inserted_from, " "));
            }
        },
        false,
    );
    if separators.is_empty() {
        return tr;
    }
    let len = tr.changes.new_len();
    tr.merge(Transaction::new(ChangeSet::of(separators, len)), true)
}

/// Port of `removeEmptyListItem`: deleting an empty leaf removes its line
/// without promoting a new parent above the following siblings.
fn remove_empty_list_item(
    state: &EditorState,
    ctx: &CommandContext,
    forward: bool,
) -> Option<Transaction> {
    let selection = state.selection();
    if state.read_only() || selection.ranges().len() != 1 || !selection.main().is_empty() {
        return None;
    }
    let position = selection.main().head();
    let item = list_item(state, position)?;
    let text = state.line_text(item.line);
    if position != item.line.to
        || !only_list_syntax(text)
        || !trim(state.slice_lenient(item.line.to, to(item.node))).is_empty()
        || text.len() > list_text_prefix(text).unwrap_or(0)
    {
        return None;
    }
    let line = item.line;
    let has_next = line.to < state.doc().len();
    let from_pos = if has_next || line.from == 0 {
        line.from
    } else {
        line.from - 1
    };
    let to_pos = if has_next { line.to + 1 } else { line.to };
    let next_prefix = if has_next {
        item_prefix(state.line_text(state.line(line.number + 1))).unwrap_or(0)
    } else {
        0
    };
    let mut anchor = if has_next && (forward || line.from == 0) {
        from_pos + next_prefix
    } else {
        line.from.saturating_sub(1)
    };
    if !forward
        && line.from > 0
        && let Some(region) = ctx
            .collapsed_folds
            .iter()
            .find(|region| anchor > region.from && anchor <= region.to)
    {
        anchor = region.from;
    }
    Some(
        state
            .update([ChangeSpec::delete(from_pos, to_pos)])
            .with_cursor(anchor)
            .scroll()
            .user_event(if forward {
                "delete.forward"
            } else {
                "delete.backward"
            })
            .isolate(Isolate::Full),
    )
}

/// Port of `listDelete` (Delete).
pub fn list_delete(state: &EditorState, ctx: &CommandContext) -> Option<Transaction> {
    remove_empty_list_item(state, ctx, true)
}

/// Port of `listBackspace`: at the text boundary, remove list structure
/// deliberately instead of deleting hidden syntax piecemeal.
pub fn list_backspace(state: &EditorState, ctx: &CommandContext) -> Option<Transaction> {
    if let Some(tr) = remove_empty_list_item(state, ctx, false) {
        return Some(tr);
    }
    let selection = state.selection();
    if state.read_only() || selection.ranges().len() != 1 || !selection.main().is_empty() {
        return None;
    }
    let position = selection.main().head();
    let item = list_item(state, position)?;
    let prefix = list_text_prefix(state.line_text(item.line))?;
    let text_start = item.line.from + prefix;
    if position > text_start
        && state
            .slice(text_start, position)
            .bytes()
            .all(|b| b == b' ' || b == b'\t')
    {
        return Some(
            state
                .update([ChangeSpec::delete(position - 1, position)])
                .with_cursor(position - 1)
                .user_event("delete.backward"),
        );
    }
    if position != text_start {
        return None;
    }
    if from(item.marker) > item.line.from {
        return indent_list(state, true, ctx);
    }
    Some(
        state
            .update([ChangeSpec::delete(item.line.from, position)])
            .with_selection(EditorSelection::create(
                vec![EditorSelection::cursor(item.line.from, 0)],
                0,
            ))
            .user_event("delete.backward"),
    )
}

/// Port of `listHome` (Home, Cmd-Left, Ctrl-A): go to the start of the
/// item's text rather than before its hidden marker.
pub fn list_home(state: &EditorState) -> Option<Transaction> {
    let selection = state.selection();
    if selection.ranges().len() != 1 || !selection.main().is_empty() {
        return None;
    }
    let head = selection.main().head();
    let item = list_item(state, head)?;
    if state.line_at(head).from != item.line.from {
        return None;
    }
    let prefix = list_text_prefix(state.line_text(item.line))?;
    Some(
        state
            .select(EditorSelection::single_cursor(item.line.from + prefix))
            .scroll()
            .user_event("select"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_patterns() {
        assert_eq!(list_text_prefix("-   "), Some(2));
        assert_eq!(list_text_prefix("- [ ]   "), Some(6));
        assert_eq!(list_text_prefix("1. x"), Some(3));
        assert_eq!(list_text_prefix("-"), Some(1));
        assert_eq!(item_prefix("-  First"), Some(3));
        assert_eq!(item_prefix("- [x]  First"), Some(7));
        assert_eq!(item_prefix("-"), Some(1));
        assert_eq!(item_prefix("-x"), None);
        assert!(only_list_syntax("- [ ] "));
        assert!(only_list_syntax("1."));
        assert!(!only_list_syntax("- x"));
        assert_eq!(marker_before_spaces("- [ ]  "), Some(5));
        assert_eq!(marker_before_spaces("  -   "), Some(3));
        assert_eq!(marker_before_spaces("- [ ]"), None);
        assert_eq!(next_prefix("- [x]  "), "- [ ] ");
        assert_eq!(next_prefix("1.  "), "2. ");
    }
}
