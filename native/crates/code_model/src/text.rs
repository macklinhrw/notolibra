//! The part of a text buffer the editing rules read: the `Text` interface of
//! `src/code/editor/plans.ts`, which the Electron editor's `TextBuffer`
//! implements.
//!
//! Offsets and columns are UTF-8 bytes and must fall on character
//! boundaries. Lines are separated by `"\n"` only, and a text ending in
//! `"\n"` has an empty last line (CodeMirror's rule). Rows past the last
//! line and offsets past the end are clamped, as `TextBuffer` clamps them.
//!
//! The `str` implementation scans the text and is meant for tests and short
//! strings; the [`ropey::Rope`] implementation is O(log n) per call and never
//! builds the whole text.

use std::borrow::Cow;

use ropey::Rope;

/// Read access to a document by lines and byte offsets.
pub trait Text {
    /// The length in bytes.
    fn len(&self) -> usize;
    /// Whether the text is empty.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// The number of lines: one more than the number of `"\n"`.
    fn line_count(&self) -> usize;
    /// A line's text, without its `"\n"`.
    fn line(&self, row: usize) -> Cow<'_, str>;
    /// The offset where a line starts.
    fn line_start(&self, row: usize) -> usize;
    /// The offset where a line ends, before its `"\n"`.
    fn line_end(&self, row: usize) -> usize;
    /// The row of an offset, and its byte column in that row.
    fn point_at(&self, offset: usize) -> (usize, usize);
    /// The offset of a row and byte column, clamped to the line.
    fn offset_at(&self, row: usize, column: usize) -> usize {
        let row = row.min(self.line_count() - 1);
        (self.line_start(row) + column).min(self.line_end(row))
    }
    /// The text between two offsets; empty when `from >= to`.
    fn slice(&self, from: usize, to: usize) -> Cow<'_, str>;
}

impl Text for str {
    fn len(&self) -> usize {
        str::len(self)
    }

    fn line_count(&self) -> usize {
        self.bytes().filter(|&b| b == b'\n').count() + 1
    }

    fn line(&self, row: usize) -> Cow<'_, str> {
        Cow::Borrowed(&self[self.line_start(row)..self.line_end(row)])
    }

    fn line_start(&self, row: usize) -> usize {
        if row == 0 {
            return 0;
        }
        let mut seen = 0;
        let mut start = 0;
        for (at, b) in self.bytes().enumerate() {
            if b == b'\n' {
                seen += 1;
                start = at + 1;
                if seen == row {
                    return start;
                }
            }
        }
        start
    }

    fn line_end(&self, row: usize) -> usize {
        let start = self.line_start(row);
        self[start..].find('\n').map_or(str::len(self), |at| start + at)
    }

    fn point_at(&self, offset: usize) -> (usize, usize) {
        let offset = offset.min(str::len(self));
        let before = &self[..offset];
        let row = before.bytes().filter(|&b| b == b'\n').count();
        let start = before.rfind('\n').map_or(0, |at| at + 1);
        (row, offset - start)
    }

    fn slice(&self, from: usize, to: usize) -> Cow<'_, str> {
        let to = to.min(str::len(self));
        if from >= to {
            return Cow::Borrowed("");
        }
        Cow::Borrowed(&self[from..to])
    }
}

impl Text for String {
    fn len(&self) -> usize {
        self.as_str().len()
    }
    fn line_count(&self) -> usize {
        self.as_str().line_count()
    }
    fn line(&self, row: usize) -> Cow<'_, str> {
        self.as_str().line(row)
    }
    fn line_start(&self, row: usize) -> usize {
        self.as_str().line_start(row)
    }
    fn line_end(&self, row: usize) -> usize {
        self.as_str().line_end(row)
    }
    fn point_at(&self, offset: usize) -> (usize, usize) {
        self.as_str().point_at(offset)
    }
    fn slice(&self, from: usize, to: usize) -> Cow<'_, str> {
        Text::slice(self.as_str(), from, to)
    }
}

/// A rope slice as a string, borrowed when it sits in one chunk.
fn rope_text(slice: ropey::RopeSlice<'_>) -> Cow<'_, str> {
    match slice.as_str() {
        Some(text) => Cow::Borrowed(text),
        None => Cow::Owned(slice.to_string()),
    }
}

/// Ropey built without `unicode_lines` and `cr_lines` (as this workspace
/// builds it) breaks lines at `"\n"` only, and counts a trailing `"\n"` as
/// starting an empty line, as [`Text`] requires.
///
/// `Rope`'s inherent `line` and `slice` (which index by characters) shadow
/// this trait's on a `Rope` value: call `Text::line(&rope, row)`, or go
/// through a generic or `&dyn Text`.
impl Text for Rope {
    fn len(&self) -> usize {
        self.len_bytes()
    }

    fn line_count(&self) -> usize {
        self.len_lines()
    }

    fn line(&self, row: usize) -> Cow<'_, str> {
        rope_text(self.byte_slice(self.line_start(row)..self.line_end(row)))
    }

    fn line_start(&self, row: usize) -> usize {
        self.line_to_byte(row.min(self.len_lines() - 1))
    }

    fn line_end(&self, row: usize) -> usize {
        let row = row.min(self.len_lines() - 1);
        if row + 1 < self.len_lines() { self.line_to_byte(row + 1) - 1 } else { self.len_bytes() }
    }

    fn point_at(&self, offset: usize) -> (usize, usize) {
        let offset = offset.min(self.len_bytes());
        let row = self.byte_to_line(offset);
        (row, offset - self.line_to_byte(row))
    }

    fn slice(&self, from: usize, to: usize) -> Cow<'_, str> {
        let to = to.min(self.len_bytes());
        if from >= to {
            return Cow::Borrowed("");
        }
        rope_text(self.byte_slice(from..to))
    }
}
