//! Port of `src/code/editor/lines.ts`: moving, copying, deleting and
//! opening whole lines.
//!
//! Offsets are UTF-8 bytes.

use std::collections::BTreeSet;

use crate::indent::EnterText;
use crate::plans::{Edit, Plan, Selection, row_groups, selected_rows};
use crate::text::Text;

/// The groups of consecutive selected rows, and a lookup from an offset to
/// the group holding its row.
struct Groups {
    groups: Vec<(usize, usize)>,
}

impl Groups {
    fn of<T: Text + ?Sized>(text: &T, selections: &[Selection]) -> Groups {
        Groups { groups: row_groups(&selected_rows(text, selections)) }
    }

    /// The group holding the offset's row; an offset on the row just after a
    /// group (a selection's end at column 0) belongs to it.
    fn group_of<T: Text + ?Sized>(&self, text: &T, offset: usize) -> Option<usize> {
        let row = text.point_at(offset).0;
        self.groups
            .iter()
            .position(|&(first, last)| row >= first && row <= last)
            .or_else(|| self.groups.iter().position(|&(_, last)| row == last + 1))
    }
}

/// Which way a line operation goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    Up,
    Down,
}

/// Move the selected lines up or down one row, swapping them with the line
/// they pass. `None` when no group can move.
pub fn move_lines<T: Text + ?Sized>(text: &T, selections: &[Selection], direction: Direction) -> Option<Plan> {
    let groups = Groups::of(text, selections);
    let mut shifts: Vec<isize> = vec![0; groups.groups.len()];
    let mut edits = Vec::new();
    for (k, &(first, last)) in groups.groups.iter().enumerate() {
        let other = match direction {
            Direction::Up => match first.checked_sub(1) {
                Some(row) => row,
                None => continue,
            },
            Direction::Down => last + 1,
        };
        if other >= text.line_count() {
            continue;
        }
        let block = text.slice(text.line_start(first), text.line_end(last));
        let swapped = text.line(other);
        let (start, end, moved) = match direction {
            Direction::Up => (text.line_start(other), text.line_end(last), format!("{block}\n{swapped}")),
            Direction::Down => (text.line_start(first), text.line_end(other), format!("{swapped}\n{block}")),
        };
        edits.push(Edit::new(start, end, moved));
        let size = swapped.len() as isize + 1;
        shifts[k] = if direction == Direction::Up { -size } else { size };
    }
    if edits.is_empty() {
        return None;
    }
    let shift = |offset: usize| {
        let by = groups.group_of(text, offset).map_or(0, |k| shifts[k]);
        (offset as isize + by).max(0) as usize
    };
    let selections = selections
        .iter()
        .map(|s| Selection { tail: shift(s.tail), head: shift(s.head), goal: s.goal })
        .collect();
    Some(Plan { edits, selections })
}

/// Duplicate the selected lines above or below; the selection stays on the
/// copy at the same height (up) or moves to the new lower copy (down).
pub fn copy_lines<T: Text + ?Sized>(text: &T, selections: &[Selection], direction: Direction) -> Plan {
    let groups = Groups::of(text, selections);
    let sizes: Vec<usize> =
        groups.groups.iter().map(|&(first, last)| text.line_end(last) - text.line_start(first) + 1).collect();
    let edits = groups
        .groups
        .iter()
        .map(|&(first, last)| {
            let block = text.slice(text.line_start(first), text.line_end(last));
            match direction {
                Direction::Up => Edit::insert(text.line_start(first), format!("{block}\n")),
                Direction::Down => Edit::insert(text.line_end(last), format!("\n{block}")),
            }
        })
        .collect();
    let map = |offset: usize| {
        let Some(k) = groups.group_of(text, offset) else {
            return offset;
        };
        let mut shift: usize = sizes[..k].iter().sum();
        if direction == Direction::Down {
            shift += sizes[k];
        }
        offset + shift
    };
    let selections = selections.iter().map(|s| Selection { tail: map(s.tail), head: map(s.head), goal: s.goal }).collect();
    Plan { edits, selections }
}

/// Delete the selected lines, line breaks and all.
pub fn delete_lines<T: Text + ?Sized>(text: &T, selections: &[Selection]) -> Plan {
    let groups = Groups::of(text, selections);
    let mut edits = Vec::new();
    let mut cursors = Vec::new();
    let mut removed = 0;
    for &(first, last) in &groups.groups {
        let last_line = last == text.line_count() - 1;
        // The last line has no break after it, so take the one before.
        let start = if last_line && first > 0 { text.line_end(first - 1) } else { text.line_start(first) };
        let end = if last_line { text.len() } else { text.line_start(last + 1) };
        edits.push(Edit::new(start, end, ""));
        let cursor = if last_line && first > 0 { text.line_start(first - 1) } else { start };
        cursors.push(Selection::cursor(cursor - removed));
        removed += end - start;
    }
    Plan { edits, selections: cursors }
}

/// A new line below each cursor's, indented as Enter at its end would.
/// `enter(before, after)` is what Enter inserts in a line (usually
/// [`crate::enter_text`] with the document's language and indentation); the
/// TypeScript passes a function returning the Enter context instead.
pub fn insert_line_below<T, F>(text: &T, selections: &[Selection], enter: F) -> Plan
where
    T: Text + ?Sized,
    F: Fn(&str, &str) -> EnterText,
{
    let rows: BTreeSet<usize> = selections.iter().map(|s| text.point_at(s.head).0).collect();
    let mut shift = 0;
    let mut edits = Vec::new();
    let mut cursors = Vec::new();
    for row in rows {
        let line = text.line(row);
        let EnterText { text: inserted, cursor } = enter(&line, "");
        let end = text.line_end(row);
        cursors.push(Selection::cursor(end + shift + cursor));
        shift += inserted.len();
        edits.push(Edit::insert(end, inserted));
    }
    Plan { edits, selections: cursors }
}
