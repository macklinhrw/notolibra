//! Port of `src/code/editor/plans.ts` (and the `Selection` shape of
//! `selections.ts`): edits and selections as the pure editing functions
//! describe them, and the helpers they share.
//!
//! Offsets are UTF-8 bytes where the TypeScript counts UTF-16 code units.

use std::collections::BTreeSet;

use crate::text::Text;

/// Replace `start..end` with `text`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Edit {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

impl Edit {
    pub fn new(start: usize, end: usize, text: impl Into<String>) -> Edit {
        Edit { start, end, text: text.into() }
    }

    /// Insert `text` at `at`.
    pub fn insert(at: usize, text: impl Into<String>) -> Edit {
        Edit::new(at, at, text)
    }
}

/// A selection in offsets. The cursor is at `head`; `tail` is where the
/// selection began. `goal` is the display column moving up and down aims
/// for, so passing through a short line doesn't lose your place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Selection {
    pub tail: usize,
    pub head: usize,
    pub goal: Option<usize>,
}

impl Selection {
    /// A selection from `tail` to `head`, without a goal column.
    pub fn new(tail: usize, head: usize) -> Selection {
        Selection { tail, head, goal: None }
    }

    /// A cursor at `offset` (`cursorAt`).
    pub fn cursor(offset: usize) -> Selection {
        Selection::new(offset, offset)
    }

    /// The smaller end.
    pub fn start(&self) -> usize {
        self.tail.min(self.head)
    }

    /// The larger end.
    pub fn end(&self) -> usize {
        self.tail.max(self.head)
    }

    /// Whether this is a cursor.
    pub fn is_empty(&self) -> bool {
        self.tail == self.head
    }
}

/// An edit as a pure function describes it: edits in offsets before the
/// change, selections after it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub edits: Vec<Edit>,
    pub selections: Vec<Selection>,
}

/// How a file indents: tabs, or `size` spaces per level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct IndentConfig {
    pub tabs: bool,
    pub size: usize,
}

/// Which side of an insertion an offset at the insertion point lands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bias {
    /// Stay before the new text (the TypeScript's `-1`).
    Before,
    /// Go after it (`1`).
    After,
}

/// One level of indentation: a tab, or `size` spaces.
pub fn indent_unit(indent: IndentConfig) -> String {
    if indent.tabs { "\t".to_string() } else { " ".repeat(indent.size) }
}

/// The line's leading spaces and tabs (`/^[ \t]*/`).
pub fn leading_whitespace(line: &str) -> &str {
    let end = line.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
    &line[..end]
}

/// Where an offset lands after ascending, non-overlapping edits. At an
/// insertion point, [`Bias::Before`] stays before the new text and
/// [`Bias::After`] goes after it.
pub fn map_offset(edits: &[Edit], offset: usize, bias: Bias) -> usize {
    let mut shift: isize = 0;
    for e in edits {
        if offset < e.start {
            break;
        }
        if offset == e.start {
            if e.end > e.start || bias == Bias::Before {
                break;
            }
            shift += e.text.len() as isize;
            continue;
        }
        if offset < e.end {
            let inserted = if bias == Bias::After { e.text.len() } else { 0 };
            return (e.start as isize + shift + inserted as isize).max(0) as usize;
        }
        shift += e.text.len() as isize - (e.end as isize - e.start as isize);
    }
    (offset as isize + shift).max(0) as usize
}

/// The text after applying edits (ascending, non-overlapping). Like the
/// TypeScript's `slice`, an edit starting before the previous one's end
/// adds nothing from between them.
pub fn apply_edits(text: &str, edits: &[Edit]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for e in edits {
        if e.start > at {
            out.push_str(&text[at.min(text.len())..e.start.min(text.len())]);
        }
        out.push_str(&e.text);
        at = e.end;
    }
    if at < text.len() {
        out.push_str(&text[at..]);
    }
    out
}

/// Sort edits and drop any that overlap an earlier one.
pub fn tidy_edits(edits: &[Edit]) -> Vec<Edit> {
    let mut sorted = edits.to_vec();
    sorted.sort_by(|a, b| a.start.cmp(&b.start).then(a.end.cmp(&b.end)));
    let mut out: Vec<Edit> = Vec::with_capacity(sorted.len());
    for e in sorted {
        if out.last().is_some_and(|last| e.start < last.end) {
            continue;
        }
        out.push(e);
    }
    out
}

/// The rows the selections touch, once each, ascending. A range ending at
/// column 0 doesn't include that row.
pub fn selected_rows<T: Text + ?Sized>(text: &T, selections: &[Selection]) -> Vec<usize> {
    let mut rows = BTreeSet::new();
    for s in selections {
        let a = text.point_at(s.start()).0;
        let (b_row, b_column) = text.point_at(s.end());
        let last = if b_column == 0 && b_row > a { b_row - 1 } else { b_row };
        rows.extend(a..=last);
    }
    rows.into_iter().collect()
}

/// Consecutive rows grouped into `(first, last)` runs.
pub fn row_groups(rows: &[usize]) -> Vec<(usize, usize)> {
    let mut groups: Vec<(usize, usize)> = Vec::new();
    for &row in rows {
        match groups.last_mut() {
            Some(last) if row == last.1 + 1 => last.1 = row,
            _ => groups.push((row, row)),
        }
    }
    groups
}
