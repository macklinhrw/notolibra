//! Editing commands from Sublime Text, VS Code and Zed that the Electron
//! editor didn't have: joining lines, transposing characters, deleting to
//! either end of a line, sorting lines, changing case, and splitting a
//! selection into a cursor per line.
//!
//! Like [`crate::lines`], each takes every selection and returns a [`Plan`]
//! (edits in offsets before the change, selections after it). Offsets are
//! UTF-8 bytes.

use std::collections::HashSet;
use std::ops::Range;

use crate::indent::map_selection;
use crate::js;
use crate::movement::word_at;
use crate::plans::{Bias, Edit, Plan, Selection, leading_whitespace, map_offset, tidy_edits};
use crate::text::Text;

/// The first and last rows a selection covers. A range ending at column 0
/// leaves that row out, as [`crate::selected_rows`] does.
fn rows_of<T: Text + ?Sized>(text: &T, s: &Selection) -> (usize, usize) {
    let first = text.point_at(s.start()).0;
    let (row, column) = text.point_at(s.end());
    (first, if column == 0 && row > first { row - 1 } else { row })
}

/// Row runs sorted, with runs that share a row merged. Runs that only touch
/// stay apart, so two cursors on neighbouring rows join or sort separately.
fn merge_runs(mut runs: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    runs.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(runs.len());
    for (first, last) in runs {
        match out.last_mut() {
            Some(prev) if first <= prev.1 => prev.1 = prev.1.max(last),
            _ => out.push((first, last)),
        }
    }
    out
}

/// Cursors sorted, once each.
fn sorted_cursors(mut cursors: Vec<Selection>) -> Vec<Selection> {
    cursors.sort_by_key(|s| (s.start(), s.end()));
    cursors.dedup();
    cursors
}

/// Join each selection's rows into one line (Sublime's ⌘J, VS Code's Join
/// Lines). A cursor or a one-row selection joins its row with the next.
///
/// Each line break and the next line's indentation become one space, with
/// no space before an empty line or a `)`, `]`, `}`, `,` or `.`, or after a
/// `(` or `[`. Whitespace before a join is removed, and blank lines in the
/// middle of a selection vanish. A cursor lands where its line was joined;
/// a selection stays over the joined text. `None` when nothing joins (a
/// cursor on the last line).
pub fn join_lines<T: Text + ?Sized>(text: &T, selections: &[Selection]) -> Option<Plan> {
    let last_row = text.line_count() - 1;
    let runs = merge_runs(
        selections
            .iter()
            .map(|s| {
                let (first, last) = rows_of(text, s);
                (first, if last == first { (first + 1).min(last_row) } else { last })
            })
            .collect(),
    );
    let mut edits = Vec::new();
    for (first, last) in runs {
        if first == last {
            continue;
        }
        // The text kept from the run's first row: everything but trailing whitespace.
        let line = text.line(first);
        let start = text.line_start(first);
        let mut kept_end = start + js::trim_end(&line).len();
        let mut kept_last = js::last_char(js::trim_end(&line));
        for row in first + 1..=last {
            let line = text.line(row);
            let start = text.line_start(row);
            let body = js::trim_start(&line);
            let body = if row < last { js::trim_end(body) } else { body };
            if body.is_empty() && row < last {
                continue;
            }
            let no_space = body.is_empty()
                || body.starts_with([')', ']', '}', ',', '.'])
                || kept_last.is_none_or(|c| matches!(c, '(' | '[') || js::is_space(c));
            let body_start = start + line.len() - js::trim_start(&line).len();
            edits.push(Edit::new(kept_end, body_start, if no_space { "" } else { " " }));
            kept_end = body_start + body.len();
            kept_last = js::last_char(body).or(kept_last);
        }
    }
    if edits.is_empty() {
        return None;
    }
    let selections = selections
        .iter()
        .map(|s| {
            if !s.is_empty() {
                return map_selection(&edits, s);
            }
            // The join that took this row's line break.
            let newline = text.line_end(text.point_at(s.head).0);
            match edits.iter().find(|e| e.start <= newline && newline < e.end) {
                Some(e) => Selection::cursor(map_offset(&edits, e.start, Bias::Before)),
                None => Selection::cursor(map_offset(&edits, s.head, Bias::Before)),
            }
        })
        .collect();
    Some(Plan { edits, selections })
}

/// Swap the characters on either side of each cursor and step past them
/// (macOS ⌃T). At the end of a line, swap the two characters before the
/// cursor; at the start of a line, do nothing. Selections are left alone.
/// `None` when no cursor can swap.
pub fn transpose<T: Text + ?Sized>(text: &T, selections: &[Selection]) -> Option<Plan> {
    let mut swaps: Vec<(Selection, Edit)> = Vec::new();
    for s in selections.iter().filter(|s| s.is_empty()) {
        let (row, column) = text.point_at(s.head);
        if column == 0 {
            continue;
        }
        let line = text.line(row);
        let start = text.line_start(row);
        // `from..middle` and `middle..to` are the two characters.
        let (from, middle, to) = if column == line.len() {
            let mut back = line.char_indices().rev();
            let (Some((middle, _)), Some((from, _))) = (back.next(), back.next()) else {
                continue;
            };
            (from, middle, column)
        } else {
            let before = line[..column].chars().next_back().map_or(1, char::len_utf8);
            let after = line[column..].chars().next().map_or(1, char::len_utf8);
            (column - before, column, column + after)
        };
        let swapped = format!("{}{}", &line[middle..to], &line[from..middle]);
        swaps.push((*s, Edit::new(start + from, start + to, swapped)));
    }
    let edits = tidy_edits(&swaps.iter().map(|(_, e)| e.clone()).collect::<Vec<_>>());
    if edits.is_empty() {
        return None;
    }
    // A swap keeps the length, so nothing else moves.
    let selections = selections
        .iter()
        .map(|s| match swaps.iter().find(|(from, e)| from == s && edits.contains(e)) {
            Some((_, e)) => Selection::cursor(e.end),
            None => *s,
        })
        .collect();
    Some(Plan { edits, selections })
}

/// Delete each selection, or for a cursor the range `range_of` gives, and
/// leave a cursor where each deletion started. Overlapping deletions merge.
fn delete_ranges<T, F>(text: &T, selections: &[Selection], range_of: F) -> Plan
where
    T: Text + ?Sized,
    F: Fn(usize) -> Range<usize>,
{
    let ranges: Vec<Range<usize>> = selections
        .iter()
        .map(|s| if s.is_empty() { range_of(s.head.min(text.len())) } else { s.start()..s.end() })
        .collect();
    let mut sorted: Vec<Range<usize>> = ranges.iter().filter(|r| !r.is_empty()).cloned().collect();
    sorted.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(sorted.len());
    for r in sorted {
        match merged.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }
    let edits: Vec<Edit> = merged.into_iter().map(|r| Edit::new(r.start, r.end, "")).collect();
    let cursors = ranges.iter().map(|r| Selection::cursor(map_offset(&edits, r.start, Bias::Before))).collect();
    Plan { edits, selections: sorted_cursors(cursors) }
}

/// Delete from each cursor back to the start of its line (⌘⌫): to the end
/// of the indentation when the cursor is past it, else to column 0, and at
/// column 0 the line break before. Selections are deleted.
pub fn delete_to_line_start<T: Text + ?Sized>(text: &T, selections: &[Selection]) -> Plan {
    delete_ranges(text, selections, |offset| {
        let (row, column) = text.point_at(offset);
        if column == 0 {
            return offset.saturating_sub(1)..offset;
        }
        let start = text.line_start(row);
        let indent = leading_whitespace(&text.line(row)).len();
        if column > indent { start + indent..offset } else { start..offset }
    })
}

/// Delete from each cursor to the end of its line (⌃K), or the line break
/// when the cursor is already there. Selections are deleted.
pub fn delete_to_line_end<T: Text + ?Sized>(text: &T, selections: &[Selection]) -> Plan {
    delete_ranges(text, selections, |offset| {
        let end = text.line_end(text.point_at(offset).0);
        if offset == end { offset..(end + 1).min(text.len()) } else { offset..end }
    })
}

/// Sort the rows each selection covers, comparing case-sensitively and
/// keeping equal lines in order. A cursor or a one-row selection sorts
/// nothing. Selections keep their offsets. `None` when every run is already
/// sorted.
pub fn sort_lines<T: Text + ?Sized>(text: &T, selections: &[Selection]) -> Option<Plan> {
    let runs = merge_runs(selections.iter().map(|s| rows_of(text, s)).collect());
    let mut edits = Vec::new();
    for (first, last) in runs.into_iter().filter(|(first, last)| last > first) {
        let lines: Vec<String> = (first..=last).map(|row| text.line(row).into_owned()).collect();
        let mut sorted = lines.clone();
        sorted.sort();
        if sorted != lines {
            edits.push(Edit::new(text.line_start(first), text.line_end(last), sorted.join("\n")));
        }
    }
    (!edits.is_empty()).then(|| Plan { edits, selections: selections.to_vec() })
}

/// Upper- or lower-case each selection, or the word at a cursor; the
/// selections stay where they were. `None` when nothing changes.
pub fn case<T: Text + ?Sized>(text: &T, selections: &[Selection], upper: bool) -> Option<Plan> {
    let convert = |s: &str| if upper { s.to_uppercase() } else { s.to_lowercase() };
    let mut edits = Vec::new();
    for s in selections {
        let range = if s.is_empty() { word_at(text, s.head) } else { s.start()..s.end() };
        let old = text.slice(range.start, range.end);
        let new = convert(&old);
        if new != old {
            edits.push(Edit::new(range.start, range.end, new));
        }
    }
    let edits = tidy_edits(&edits);
    if edits.is_empty() {
        return None;
    }
    // Case changes can change lengths (`ß` → `SS`): an offset inside a
    // change lands after the converted text before it.
    let map = |offset: usize| {
        let mut shift: isize = 0;
        for e in &edits {
            if offset <= e.start {
                break;
            }
            if offset < e.end {
                let prefix = convert(&text.slice(e.start, offset)).len();
                return (e.start as isize + shift) as usize + prefix;
            }
            shift += e.text.len() as isize - (e.end - e.start) as isize;
        }
        (offset as isize + shift) as usize
    };
    let selections = selections.iter().map(|s| Selection::new(map(s.tail), map(s.head))).collect();
    Some(Plan { edits, selections })
}

/// A cursor at the end of each row a selection covers (VS Code's ⇧⌥I,
/// Sublime's Split into Lines): on its last row, at the selection's end,
/// unless that is column 0. Cursors stay as they are.
pub fn select_line_ends<T: Text + ?Sized>(text: &T, selections: &[Selection]) -> Vec<Selection> {
    let mut out = Vec::new();
    for s in selections {
        if s.is_empty() {
            out.push(*s);
            continue;
        }
        let first = text.point_at(s.start()).0;
        let (last, column) = text.point_at(s.end());
        out.extend((first..last).map(|row| Selection::cursor(text.line_end(row))));
        if column > 0 {
            out.push(Selection::cursor(s.end()));
        }
    }
    let mut seen = HashSet::new();
    out.retain(|s| seen.insert(*s));
    out
}
