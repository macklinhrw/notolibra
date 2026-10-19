//! Port of `src/editor/list-commands.ts`: Markdown list editing for Enter,
//! Shift-Enter, Tab, Shift-Tab, Backspace, Delete and Home, plus the repairs
//! for typing or pasting at a bare list marker.
//!
//! Bullet focus and folding are hooks: commands read
//! [`CommandContext::focus`] and [`CommandContext::collapsed_folds`] and emit
//! [`Effect::ClearFocus`] where the TypeScript dispatches `setFocus.of(null)`.

use markdown::{Node, NodeKind};

use crate::change::{ChangeSet, ChangeSpec};
use crate::doc::Line;
use crate::markup::continue_markup;
use crate::selection::EditorSelection;
use crate::state::{EditorState, Effect, Isolate, Transaction};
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

/// Port of `continueList` (Enter).
pub fn continue_list(state: &EditorState, ctx: &CommandContext) -> Option<Transaction> {
    let selection = state.selection();
    if state.read_only() || selection.ranges().len() != 1 || !selection.main().is_empty() {
        return None;
    }
    let position = selection.main().head();
    let Some(item) = list_item(state, position) else {
        return markdown_enter(state);
    };
    let line = state.line_at(position);
    let line_text = state.line_text(line);
    let item_text = state.line_text(item.line);
    let Some(prefix_len) = item_prefix(item_text) else {
        return markdown_enter(state);
    };
    let prefix = &item_text[..prefix_len];
    let at_prefix_only = trim_end(line_text) == trim_end(prefix);

    if let Some(first) = item.marker.next_sibling()
        && first.next_sibling().is_some()
        && position == to(first)
        && !at_prefix_only
    {
        // Continue after the complete item, never between a parent and its children.
        let end = state.line_at(to(item.node)).to;
        let insert = format!("\n{}", next_prefix(prefix));
        let focused = ctx
            .focus
            .is_some_and(|focus| focus.anchor == from(item.marker));
        let tr = state
            .update([ChangeSpec::insert(end, insert.as_str())])
            .with_cursor(end + insert.len())
            .with_effects(focused.then_some(Effect::ClearFocus))
            .scroll()
            .user_event("input")
            .isolate(Isolate::Full);
        return Some(tr);
    }

    if line.from == item.line.from
        && at_prefix_only
        && trim(state.slice_lenient(line.to, to(item.node))).is_empty()
    {
        let parent = item.node.parent().and_then(|list| list.parent());
        let parent_marker = parent
            .filter(|p| p.is(NodeKind::ListItem))
            .and_then(|p| p.child(NodeKind::ListMark));
        if let (Some(parent), Some(parent_marker)) = (parent, parent_marker) {
            let parent_line = state.line_at(from(parent_marker));
            let marker =
                increment_first_number(state.slice(from(parent_marker), to(parent_marker)));
            let next = format!(
                "{}{marker} ",
                state.slice(parent_line.from, from(parent_marker))
            );
            let end = state.line_at(to(parent)).to;
            // Outdent after the whole parent branch. Leaving an empty ancestor
            // above the remaining siblings reparents them or turns their
            // indentation into code.
            let moving = end > line.to;
            let (changes, anchor) = if moving {
                (
                    vec![
                        ChangeSpec::delete(line.from, line.to + 1),
                        ChangeSpec::insert(end, format!("\n{next}")),
                    ],
                    end - (line.to + 1 - line.from) + 1 + next.len(),
                )
            } else {
                (
                    vec![ChangeSpec::replace(line.from, line.to, next.as_str())],
                    line.from + next.len(),
                )
            };
            let leave_focus = ctx
                .focus
                .is_some_and(|focus| end >= focus.to && from(parent_marker) <= focus.anchor);
            let tr = state
                .update(changes)
                .with_cursor(anchor)
                .scroll()
                .user_event("input")
                .isolate(Isolate::Full)
                .with_effects(leave_focus.then_some(Effect::ClearFocus));
            return Some(tr);
        }
    }

    if line.from == item.line.from && at_prefix_only && from(item.marker) == line.from {
        let insert =
            if line.number > 1 && !trim(state.line_text(state.line(line.number - 1))).is_empty() {
                "\n"
            } else {
                ""
            };
        let tr = state
            .update([ChangeSpec::replace(line.from, line.to, insert)])
            .with_cursor(line.from + insert.len())
            .scroll()
            .user_event("input");
        return Some(tr);
    }

    let tabbed_bullet = prefix[..blanks_end(prefix, 0)].contains('\t')
        && matches!(
            state.slice(from(item.marker), to(item.marker)),
            "-" | "+" | "*"
        );
    if line.from != item.line.from || tabbed_bullet && !at_prefix_only {
        let insert = format!("\n{}", next_prefix(prefix));
        let tr = state
            .update([ChangeSpec::insert(position, insert.as_str())])
            .with_cursor(position + insert.len())
            .scroll()
            .user_event("input");
        return Some(tr);
    }
    markdown_enter(state)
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

/// Port of `indentList` (Tab, and Shift-Tab with `outdent`): moves whole
/// items with their children. Returns `None` outside lists so ordinary prose
/// keeps the normal Tab binding.
pub fn indent_list(state: &EditorState, outdent: bool) -> Option<Transaction> {
    if state.read_only() {
        return None;
    }
    let mut selected = vec![];
    for &range in state.selection().ranges() {
        selected.push((range, list_item(state, range.from)?));
    }
    let mut lines: std::collections::BTreeMap<usize, ChangeSpec> = Default::default();
    for (range, item) in selected {
        let parent_item = item.node.parent().and_then(|list| list.parent());
        let parent_marker = parent_item
            .filter(|p| p.is(NodeKind::ListItem))
            .and_then(|p| p.child(NodeKind::ListMark));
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
    }
    if lines.is_empty() {
        return Some(state.noop());
    }
    Some(
        state
            .update(lines.into_values())
            .scroll()
            .user_event("input.indent")
            .isolate(Isolate::Full),
    )
}

/// Port of `emptyListInput`: a bare Markdown marker is a valid empty item,
/// but typing still needs a separator. `None` lets the input through.
pub fn empty_list_input(
    state: &EditorState,
    from_pos: usize,
    to_pos: usize,
    text: &str,
) -> Option<Transaction> {
    if state.read_only() || from_pos != to_pos || text.is_empty() || text.contains(['\r', '\n']) {
        return None;
    }
    let item = list_item(state, from_pos)?;
    let line_text = state.line_text(item.line);
    if from_pos != item.line.to || !bare_marker(line_text) {
        return None;
    }
    // Consecutive hyphens are source syntax (---), not the start of item text.
    if text.starts_with([' ', '\t']) || trim(line_text) == "-" && text.bytes().all(|b| b == b'-') {
        return None;
    }
    Some(
        state
            .update([ChangeSpec::insert(from_pos, format!(" {text}"))])
            .with_cursor(from_pos + text.len() + 1)
            .user_event("input.type"),
    )
}

/// Port of `emptyListPaste`, a transaction filter: paste bypasses the input
/// handler, so add the separator after a bare marker here. Only insertions
/// at an actual bare marker are repaired; pasted whitespace, code,
/// selections and each cursor stay independent.
pub fn empty_list_paste(state: &EditorState, tr: Transaction) -> Transaction {
    if !tr.is_user_event("input.paste") || state.read_only() {
        return tr;
    }
    let mut separators = vec![];
    tr.changes.iter_changes(
        |_, from_a, to_a, inserted_from, _, text| {
            if from_a != to_a || text.is_empty() || text.starts_with(js_space) {
                return;
            }
            if let Some(item) = list_item(state, from_a)
                && from_a == item.line.to
                && bare_marker(state.line_text(item.line))
            {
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
        return indent_list(state, true);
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
