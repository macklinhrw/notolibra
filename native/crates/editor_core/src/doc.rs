//! The text buffer: a rope for cheap edits plus lazily built caches (the
//! contiguous text and a line index) that commands and the parser read.
//!
//! Positions are UTF-8 byte offsets. Lines follow CodeMirror's `Text`: they
//! are separated by `"\n"` only, numbered from 1, and `to` excludes the break.

use std::fmt;
use std::sync::{Arc, OnceLock};

use ropey::Rope;

/// A line of the document, like CodeMirror's `Line`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    /// 1-based line number.
    pub number: usize,
    /// Offset of the first byte of the line.
    pub from: usize,
    /// Offset just past the line's last byte, before its `"\n"`.
    pub to: usize,
}

impl Line {
    pub fn len(&self) -> usize {
        self.to - self.from
    }

    pub fn is_empty(&self) -> bool {
        self.from == self.to
    }
}

/// The document. Cloning is cheap: the rope shares its nodes and the caches
/// are reference counted.
#[derive(Clone)]
pub struct Document {
    rope: Rope,
    /// The whole text, built on first use. The parser needs a `&str`, and
    /// most Markdown commands are ports of string code, so one contiguous copy
    /// per document version is simpler and faster than rope slicing.
    text: OnceLock<Arc<str>>,
    /// Byte offset of the start of every line, built on first use. Kept here
    /// rather than using ropey's line metrics so the line rules can't change
    /// with ropey's feature flags (which Cargo unifies across the workspace).
    line_starts: OnceLock<Arc<[usize]>>,
}

impl Document {
    /// A document holding `text` as is. Use [`normalize_line_breaks`] first
    /// for text from outside (files, clipboard): CodeMirror keeps only `"\n"`.
    pub fn new(text: &str) -> Document {
        let document = Document {
            rope: Rope::from_str(text),
            text: OnceLock::new(),
            line_starts: OnceLock::new(),
        };
        let _ = document.text.set(Arc::from(text));
        document
    }

    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    /// Length in bytes.
    pub fn len(&self) -> usize {
        self.rope.len_bytes()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The whole text.
    pub fn text(&self) -> &str {
        self.text
            .get_or_init(|| Arc::from(String::from(&self.rope)))
    }

    /// The whole text, shared.
    pub fn text_arc(&self) -> Arc<str> {
        self.text();
        self.text.get().expect("built").clone()
    }

    /// The text between two offsets. Panics if they are out of range or not
    /// on character boundaries, as slicing a `str` does.
    pub fn slice(&self, from: usize, to: usize) -> &str {
        &self.text()[from..to]
    }

    fn line_starts(&self) -> &[usize] {
        self.line_starts.get_or_init(|| {
            let text = self.text();
            std::iter::once(0)
                .chain(
                    text.bytes()
                        .enumerate()
                        .filter(|&(_, b)| b == b'\n')
                        .map(|(i, _)| i + 1),
                )
                .collect::<Vec<_>>()
                .into()
        })
    }

    /// Number of lines (at least 1).
    pub fn lines(&self) -> usize {
        self.line_starts().len()
    }

    /// The line containing `pos`, like `Text.lineAt`.
    pub fn line_at(&self, pos: usize) -> Line {
        assert!(
            pos <= self.len(),
            "position {pos} outside document of length {}",
            self.len()
        );
        let starts = self.line_starts();
        let index = starts.partition_point(|&start| start <= pos) - 1;
        self.line_by_index(index)
    }

    /// Line `number` (1-based), like `Text.line`.
    pub fn line(&self, number: usize) -> Line {
        assert!(
            number >= 1 && number <= self.lines(),
            "line {number} out of range"
        );
        self.line_by_index(number - 1)
    }

    fn line_by_index(&self, index: usize) -> Line {
        let starts = self.line_starts();
        let from = starts[index];
        let to = starts.get(index + 1).map_or(self.len(), |next| next - 1);
        Line {
            number: index + 1,
            from,
            to,
        }
    }

    pub fn line_text(&self, line: Line) -> &str {
        self.slice(line.from, line.to)
    }

    /// The character ending at `pos`, if any.
    pub fn char_before(&self, pos: usize) -> Option<char> {
        self.text()[..pos].chars().next_back()
    }

    /// The character starting at `pos`, if any.
    pub fn char_after(&self, pos: usize) -> Option<char> {
        self.text()[pos..].chars().next()
    }

    /// Replaces `from..to` with `insert` in place. Callers go through
    /// [`crate::ChangeSet::apply`]; this is the primitive it uses.
    pub(crate) fn replace(&mut self, from: usize, to: usize, insert: &str) {
        debug_assert!(from <= to && to <= self.len());
        let char_from = self.rope.byte_to_char(from);
        if to > from {
            let char_to = self.rope.byte_to_char(to);
            self.rope.remove(char_from..char_to);
        }
        if !insert.is_empty() {
            self.rope.insert(char_from, insert);
        }
        self.text = OnceLock::new();
        self.line_starts = OnceLock::new();
    }
}

impl Default for Document {
    fn default() -> Self {
        Document::new("")
    }
}

impl PartialEq for Document {
    fn eq(&self, other: &Self) -> bool {
        self.rope == other.rope
    }
}

impl Eq for Document {}

impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Document").field(&self.text()).finish()
    }
}

impl From<&str> for Document {
    fn from(text: &str) -> Self {
        Document::new(text)
    }
}

/// Converts `"\r\n"` and lone `"\r"` to `"\n"`, as CodeMirror does when it
/// splits text into lines (`/\r\n?|\n/`).
pub fn normalize_line_breaks(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('\r') {
        return std::borrow::Cow::Borrowed(text);
    }
    std::borrow::Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_match_codemirror() {
        let doc = Document::new("ab\n\ncd");
        assert_eq!(doc.lines(), 3);
        assert_eq!(
            doc.line_at(0),
            Line {
                number: 1,
                from: 0,
                to: 2
            }
        );
        assert_eq!(
            doc.line_at(2),
            Line {
                number: 1,
                from: 0,
                to: 2
            }
        );
        assert_eq!(
            doc.line_at(3),
            Line {
                number: 2,
                from: 3,
                to: 3
            }
        );
        assert_eq!(
            doc.line_at(6),
            Line {
                number: 3,
                from: 4,
                to: 6
            }
        );
        assert_eq!(doc.line(3).from, 4);
        assert_eq!(
            Document::new("").line_at(0),
            Line {
                number: 1,
                from: 0,
                to: 0
            }
        );
        assert_eq!(
            Document::new("a\n").line_at(2),
            Line {
                number: 2,
                from: 2,
                to: 2
            }
        );
    }

    #[test]
    fn edits_and_unicode_separators() {
        let mut doc = Document::new("héllo\u{2028}x");
        assert_eq!(doc.lines(), 1, "only \\n breaks lines");
        doc.replace(1, 3, "e");
        assert_eq!(doc.text(), "hello\u{2028}x");
        doc.replace(5, 5, "\n");
        assert_eq!(doc.lines(), 2);
        assert_eq!(normalize_line_breaks("a\r\nb\rc"), "a\nb\nc");
    }
}
