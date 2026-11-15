//! Editing a table cell in place, as `TableEditor`'s textarea does: the
//! cell's text is edited directly, and every change is written back to the
//! note as one replacement of the cell's source (`note_model::table::cell_input`,
//! which escapes `|`), so the note stays the source of truth for undo,
//! autosave and the file.

use std::ops::Range;
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellEditor {
    /// The table's start, which names it.
    pub table: u32,
    pub row: usize,
    pub column: usize,
    /// The cell's text as edited (decoded: `|` not escaped).
    pub value: String,
    pub anchor: usize,
    pub head: usize,
    /// The cell's source range, advanced with each change (`editing`).
    pub range: Option<note_model::table::CellRange>,
    /// IME composition within `value`.
    pub marked: Option<Range<usize>>,
}

impl CellEditor {
    pub fn new(table: u32, row: usize, column: usize, value: String, range: Option<note_model::table::CellRange>) -> Self {
        let end = value.len();
        CellEditor { table, row, column, value, anchor: end, head: end, range, marked: None }
    }

    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub fn selected_text(&self) -> &str {
        &self.value[self.selection()]
    }

    /// Replaces the selection (or `range`) with `text`; the caret follows.
    pub fn replace(&mut self, range: Option<Range<usize>>, text: &str) {
        // A cell is one line: newlines become spaces, as the textarea's
        // value is written back on one row.
        let text = text.replace(['\r', '\n'], " ");
        let range = range.unwrap_or_else(|| self.selection());
        self.value.replace_range(range.clone(), &text);
        let caret = range.start + text.len();
        self.anchor = caret;
        self.head = caret;
        self.marked = None;
    }

    fn prev_boundary(&self, pos: usize) -> usize {
        let mut cursor = GraphemeCursor::new(pos, self.value.len(), true);
        cursor.prev_boundary(&self.value, 0).ok().flatten().unwrap_or(0)
    }

    fn next_boundary(&self, pos: usize) -> usize {
        let mut cursor = GraphemeCursor::new(pos, self.value.len(), true);
        cursor.next_boundary(&self.value, 0).ok().flatten().unwrap_or(self.value.len())
    }

    fn word_left(&self, pos: usize) -> usize {
        self.value[..pos]
            .split_word_bound_indices()
            .filter(|(_, word)| word.chars().any(char::is_alphanumeric))
            .map(|(index, _)| index)
            .last()
            .unwrap_or(0)
    }

    fn word_right(&self, pos: usize) -> usize {
        self.value[pos..]
            .split_word_bound_indices()
            .find(|(_, word)| word.chars().any(char::is_alphanumeric))
            .map(|(index, word)| pos + index + word.len())
            .unwrap_or(self.value.len())
    }

    /// Moves the caret; `extend` keeps the anchor.
    pub fn motion(&mut self, motion: CellMotion, extend: bool) {
        let selection = self.selection();
        let head = match motion {
            CellMotion::Left if !extend && !selection.is_empty() => selection.start,
            CellMotion::Right if !extend && !selection.is_empty() => selection.end,
            CellMotion::Left => self.prev_boundary(self.head),
            CellMotion::Right => self.next_boundary(self.head),
            CellMotion::WordLeft => self.word_left(self.head),
            CellMotion::WordRight => self.word_right(self.head),
            CellMotion::Start => 0,
            CellMotion::End => self.value.len(),
        };
        self.head = head;
        if !extend {
            self.anchor = head;
        }
        self.marked = None;
    }

    /// Deletes the selection, or toward `motion` from the caret. Returns
    /// whether the value changed.
    pub fn delete(&mut self, motion: CellMotion) -> bool {
        let mut range = self.selection();
        if range.is_empty() {
            let target = match motion {
                CellMotion::Left => self.prev_boundary(self.head),
                CellMotion::Right => self.next_boundary(self.head),
                CellMotion::WordLeft => self.word_left(self.head),
                CellMotion::WordRight => self.word_right(self.head),
                CellMotion::Start => 0,
                CellMotion::End => self.value.len(),
            };
            range = target.min(self.head)..target.max(self.head);
        }
        if range.is_empty() {
            return false;
        }
        self.replace(Some(range), "");
        true
    }

    /// The word at `offset` (or the single other character there), for a
    /// double click.
    pub fn word_at(&self, offset: usize) -> Range<usize> {
        let offset = offset.min(self.value.len());
        for (index, word) in self.value.split_word_bound_indices() {
            if index <= offset && offset < index + word.len() {
                return index..index + word.len();
            }
        }
        // At the end: the word before.
        self.value
            .split_word_bound_indices()
            .last()
            .filter(|(i, w)| i + w.len() == offset && w.chars().any(char::is_alphanumeric))
            .map_or(offset..offset, |(i, w)| i..i + w.len())
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.head = self.value.len();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellMotion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Start,
    End,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_and_moves() {
        let mut cell = CellEditor::new(0, 1, 0, "hello world".into(), None);
        cell.motion(CellMotion::WordLeft, false);
        assert_eq!(cell.head, 6);
        cell.replace(None, "big ");
        assert_eq!(cell.value, "hello big world");
        cell.delete(CellMotion::WordLeft);
        assert_eq!(cell.value, "hello world");
        cell.select_all();
        cell.replace(None, "a\nb");
        assert_eq!(cell.value, "a b");
    }

    #[test]
    fn words_for_double_clicks() {
        let cell = CellEditor::new(0, 1, 0, "DOI 10.1201/b10274; ISBN".into(), None);
        assert_eq!(&cell.value[cell.word_at(1)], "DOI");
        assert_eq!(&cell.value[cell.word_at(20)], "ISBN");
        assert_eq!(&cell.value[cell.word_at(24)], "ISBN");
    }
}
