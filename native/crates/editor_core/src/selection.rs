//! Selections: a port of `@codemirror/state`'s `SelectionRange` and
//! `EditorSelection`, without bidi levels (the native editor lays text out
//! left to right for now).

use crate::change::ChangeDesc;

/// One range: an anchor and a head, stored as `from <= to` plus direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectionRange {
    pub from: usize,
    pub to: usize,
    /// The head is at `from`.
    inverted: bool,
    /// For cursors: -1 when associated with the character before, 1 after.
    assoc: i8,
    /// macOS-style selections whose ends are exchangeable when extended.
    undirectional: bool,
    /// The remembered horizontal position for vertical motion, in whatever
    /// unit the layout uses (CodeMirror uses pixels).
    pub goal_column: Option<f32>,
}

impl SelectionRange {
    pub fn anchor(&self) -> usize {
        if self.inverted { self.to } else { self.from }
    }

    pub fn head(&self) -> usize {
        if self.inverted { self.from } else { self.to }
    }

    pub fn is_empty(&self) -> bool {
        self.from == self.to
    }

    pub fn assoc(&self) -> i8 {
        self.assoc
    }

    pub fn undirectional(&self) -> bool {
        self.undirectional
    }

    /// Maps the range through a change, like `SelectionRange.map`.
    pub fn map(&self, change: &ChangeDesc, assoc: i8) -> SelectionRange {
        let (from, to) = if self.is_empty() {
            let pos = change.map_pos(self.from, assoc);
            (pos, pos)
        } else {
            let (from, to) = (change.map_pos(self.from, 1), change.map_pos(self.to, -1));
            // A change replacing the whole range maps its start past the
            // inserted text and its end before it. CodeMirror keeps that
            // reversed range, and its next edit throws "Invalid change
            // range"; here it selects what replaced the range (the editor's
            // fuzz check: Redo after an outside edit, then typing, panicked;
            // October 20, 2026).
            (from.min(to), from.max(to))
        };
        if from == self.from && to == self.to {
            *self
        } else {
            SelectionRange { from, to, ..*self }
        }
    }

    /// Extends the range to cover at least `from..to`.
    pub fn extend(&self, from: usize, to: usize) -> SelectionRange {
        let anchor = self.anchor();
        if from <= anchor && to >= anchor {
            return EditorSelection::range(from, to);
        }
        let head = if from.abs_diff(anchor) > to.abs_diff(anchor) {
            from
        } else {
            to
        };
        EditorSelection::range(anchor, head)
    }

    /// Position equality (and goal column), like `SelectionRange.eq`.
    pub fn eq(&self, other: &SelectionRange, include_assoc: bool) -> bool {
        self.anchor() == other.anchor()
            && self.head() == other.head()
            && self.goal_column == other.goal_column
            && (!include_assoc || !self.is_empty() || self.assoc == other.assoc)
    }

    pub fn with_goal_column(mut self, goal: Option<f32>) -> SelectionRange {
        self.goal_column = goal;
        self
    }
}

/// One or more sorted, non-overlapping ranges and the index of the main one.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorSelection {
    ranges: Vec<SelectionRange>,
    main_index: usize,
}

impl EditorSelection {
    pub fn ranges(&self) -> &[SelectionRange] {
        &self.ranges
    }

    pub fn main_index(&self) -> usize {
        self.main_index
    }

    pub fn main(&self) -> SelectionRange {
        self.ranges[self.main_index]
    }

    /// A cursor range. `assoc` as in `EditorSelection.cursor`.
    pub fn cursor(pos: usize, assoc: i8) -> SelectionRange {
        SelectionRange {
            from: pos,
            to: pos,
            inverted: false,
            assoc,
            undirectional: false,
            goal_column: None,
        }
    }

    /// A range from `anchor` to `head`, like `EditorSelection.range`.
    pub fn range(anchor: usize, head: usize) -> SelectionRange {
        Self::range_with(anchor, head, None, 0)
    }

    pub fn range_with(
        anchor: usize,
        head: usize,
        goal_column: Option<f32>,
        assoc: i8,
    ) -> SelectionRange {
        let mut assoc = assoc;
        if assoc == 0 && anchor != head {
            assoc = if head < anchor { 1 } else { -1 };
        }
        if head < anchor {
            SelectionRange {
                from: head,
                to: anchor,
                inverted: true,
                assoc,
                undirectional: false,
                goal_column,
            }
        } else {
            SelectionRange {
                from: anchor,
                to: head,
                inverted: false,
                assoc,
                undirectional: false,
                goal_column,
            }
        }
    }

    /// An undirectional range (triple-click and `selectLine`).
    pub fn undirectional_range(from: usize, to: usize) -> SelectionRange {
        SelectionRange {
            from,
            to,
            inverted: false,
            assoc: 0,
            undirectional: true,
            goal_column: None,
        }
    }

    /// A selection with one range from `anchor` to `head`.
    pub fn single(anchor: usize, head: usize) -> EditorSelection {
        EditorSelection {
            ranges: vec![Self::range(anchor, head)],
            main_index: 0,
        }
    }

    /// A single cursor (with no association).
    pub fn single_cursor(pos: usize) -> EditorSelection {
        EditorSelection {
            ranges: vec![Self::cursor(pos, 0)],
            main_index: 0,
        }
    }

    /// Sorts and merges `ranges` into a valid selection, like
    /// `EditorSelection.create`.
    pub fn create(ranges: Vec<SelectionRange>, main_index: usize) -> EditorSelection {
        assert!(!ranges.is_empty(), "a selection needs at least one range");
        let mut pos = 0;
        for range in &ranges {
            if if range.is_empty() {
                range.from <= pos
            } else {
                range.from < pos
            } {
                // CodeMirror only re-sorts when out of order, which also
                // means a first cursor at 0 goes through normalisation.
                return Self::normalized(ranges, main_index);
            }
            pos = range.to;
        }
        EditorSelection { ranges, main_index }
    }

    fn normalized(mut ranges: Vec<SelectionRange>, main_index: usize) -> EditorSelection {
        let main = ranges[main_index];
        // A stable sort, as JavaScript's Array.prototype.sort is.
        ranges.sort_by_key(|range| range.from);
        let mut main_index = ranges.iter().position(|range| *range == main).unwrap_or(0);
        let mut i = 1;
        while i < ranges.len() {
            let (range, prev) = (ranges[i], ranges[i - 1]);
            if if range.is_empty() {
                range.from <= prev.to
            } else {
                range.from < prev.to
            } {
                let (from, to) = (prev.from, range.to.max(prev.to));
                if i <= main_index {
                    main_index -= 1;
                }
                let merged = if range.anchor() > range.head() {
                    EditorSelection::range(to, from)
                } else {
                    EditorSelection::range(from, to)
                };
                ranges.splice(i - 1..=i, [merged]);
            } else {
                i += 1;
            }
        }
        EditorSelection { ranges, main_index }
    }

    /// Maps every range through a change.
    pub fn map(&self, change: &ChangeDesc, assoc: i8) -> EditorSelection {
        if change.is_empty() {
            return self.clone();
        }
        Self::create(
            self.ranges
                .iter()
                .map(|range| range.map(change, assoc))
                .collect(),
            self.main_index,
        )
    }

    /// Like `EditorSelection.eq`.
    pub fn eq(&self, other: &EditorSelection, include_assoc: bool) -> bool {
        self.ranges.len() == other.ranges.len()
            && self.main_index == other.main_index
            && self
                .ranges
                .iter()
                .zip(&other.ranges)
                .all(|(a, b)| a.eq(b, include_assoc))
    }

    /// Only the main range.
    pub fn as_single(&self) -> EditorSelection {
        if self.ranges.len() == 1 {
            self.clone()
        } else {
            EditorSelection {
                ranges: vec![self.main()],
                main_index: 0,
            }
        }
    }

    /// Adds a range, making it the main one when `main`.
    pub fn add_range(&self, range: SelectionRange, main: bool) -> EditorSelection {
        let mut ranges = vec![range];
        ranges.extend_from_slice(&self.ranges);
        Self::create(ranges, if main { 0 } else { self.main_index + 1 })
    }

    /// Replaces range `which` and normalises.
    pub fn replace_range(&self, range: SelectionRange, which: usize) -> EditorSelection {
        let mut ranges = self.ranges.clone();
        ranges[which] = range;
        Self::create(ranges, self.main_index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalises_like_codemirror() {
        let sel = EditorSelection::create(
            vec![
                EditorSelection::range(8, 10),
                EditorSelection::range(1, 3),
                EditorSelection::range(2, 5),
                EditorSelection::cursor(10, 0),
            ],
            1,
        );
        let ranges: Vec<_> = sel
            .ranges()
            .iter()
            .map(|r| (r.anchor(), r.head()))
            .collect();
        assert_eq!(ranges, [(1, 5), (8, 10)]);
        assert_eq!(sel.main_index(), 0);
        let inverted = EditorSelection::range(9, 4);
        assert_eq!(
            (
                inverted.from,
                inverted.to,
                inverted.anchor(),
                inverted.head()
            ),
            (4, 9, 9, 4)
        );
    }
}
