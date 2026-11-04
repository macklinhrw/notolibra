//! A read view of the document in Vim's terms: lines, grapheme steps, the
//! character classes words are made of, screen columns, and Vim's
//! `inc`/`dec`, which step through line ends (the position of a line's
//! `"\n"`, Vim's NUL) as positions of their own.
//!
//! It reads the document's cached text and line index (built once per
//! document version), so a key never copies the document.

use crate::doc::Line;
use crate::state::EditorState;
use crate::text::{cluster_break, count_column};

#[derive(Clone, Copy)]
pub(crate) struct Buf<'a> {
    pub state: &'a EditorState,
    pub text: &'a str,
    pub tab: usize,
}

/// What `inc`/`dec` crossed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Within the line.
    Same,
    /// Onto the line end (Vim's 2 from `inc`).
    OntoEnd,
    /// Onto another line (Vim's 1).
    Line,
    /// Nowhere: the start or end of the document (Vim's -1).
    Edge,
}

impl<'a> Buf<'a> {
    pub fn new(state: &'a EditorState) -> Buf<'a> {
        Buf { state, text: state.text(), tab: state.config().tab_size.max(1) }
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn lines(&self) -> usize {
        self.state.doc().lines()
    }

    pub fn line_at(&self, pos: usize) -> Line {
        self.state.line_at(pos.min(self.len()))
    }

    pub fn line(&self, number: usize) -> Line {
        self.state.line(number.clamp(1, self.lines()))
    }

    pub fn line_text(&self, line: Line) -> &'a str {
        &self.text[line.from..line.to]
    }

    /// The next grapheme boundary (stays at the end).
    pub fn next(&self, pos: usize) -> usize {
        cluster_break(self.text, pos, true)
    }

    pub fn prev(&self, pos: usize) -> usize {
        cluster_break(self.text, pos, false)
    }

    pub fn char_at(&self, pos: usize) -> Option<char> {
        self.text.get(pos..)?.chars().next()
    }

    /// The last grapheme's start on the line, or its start when empty: as
    /// far right as the normal-mode cursor goes.
    pub fn last_char(&self, line: Line) -> usize {
        if line.is_empty() { line.from } else { self.prev(line.to).max(line.from) }
    }

    /// Where the normal-mode cursor may be: not on a line end of a
    /// non-empty line.
    pub fn clamp_normal(&self, pos: usize) -> usize {
        let pos = self.floor(pos.min(self.len()));
        let line = self.line_at(pos);
        if pos >= line.to && !line.is_empty() { self.last_char(line) } else { pos }
    }

    /// The largest grapheme-safe boundary `<= pos` (a char boundary).
    pub fn floor(&self, mut pos: usize) -> usize {
        pos = pos.min(self.len());
        while !self.text.is_char_boundary(pos) {
            pos -= 1;
        }
        pos
    }

    pub fn first_non_blank(&self, line: Line) -> usize {
        let text = self.line_text(line);
        line.from + (text.len() - text.trim_start_matches([' ', '\t']).len())
    }

    /// The last non-blank's start (`g_`), or the line start when blank.
    pub fn last_non_blank(&self, line: Line) -> usize {
        let text = self.line_text(line);
        let trimmed = text.trim_end_matches([' ', '\t']);
        if trimmed.is_empty() { line.from } else { self.prev(line.from + trimmed.len()).max(line.from) }
    }

    pub fn is_blank_line(&self, line: Line) -> bool {
        self.line_text(line).chars().all(|c| c == ' ' || c == '\t')
    }

    /// The screen column of `pos` (tabs to tab stops, a grapheme as one).
    pub fn col(&self, pos: usize) -> usize {
        let line = self.line_at(pos);
        count_column(self.line_text(line), self.tab, pos - line.from)
    }

    /// The position on `line` at screen column `col`, or its last grapheme
    /// (`past_end`: its end) when the line is shorter.
    pub fn pos_at_col(&self, line: Line, col: usize, past_end: bool) -> usize {
        let mut pos = line.from;
        let mut c = 0;
        while pos < line.to {
            let next = self.next(pos);
            let width = if &self.text[pos..next] == "\t" { self.tab - c % self.tab } else { 1 };
            if c + width > col {
                return pos;
            }
            c += width;
            pos = next;
        }
        if past_end { line.to } else { self.last_char(line) }
    }

    /// Vim's `inc`: one grapheme on, then off the line end onto the next.
    pub fn inc(&self, pos: usize) -> (usize, Step) {
        let line = self.line_at(pos);
        if pos < line.to {
            let next = self.next(pos).min(line.to);
            (next, if next == line.to { Step::OntoEnd } else { Step::Same })
        } else if line.number < self.lines() {
            (line.to + 1, Step::Line)
        } else {
            (pos, Step::Edge)
        }
    }

    /// Vim's `dec`: one grapheme back, from a line start onto the end of
    /// the line before.
    pub fn dec(&self, pos: usize) -> (usize, Step) {
        let line = self.line_at(pos);
        if pos > line.from {
            (self.prev(pos).max(line.from), Step::Same)
        } else if line.number > 1 {
            (pos - 1, Step::Line)
        } else {
            (pos, Step::Edge)
        }
    }

    /// Vim's `cls()`: 0 for blanks and line ends, then classes for
    /// punctuation (1), word characters (2) and, beyond ASCII, emoji and
    /// scripts that make words of their own. For `W` motions (`big`) every
    /// non-blank is one class.
    pub fn cls(&self, pos: usize, big: bool) -> u32 {
        let line = self.line_at(pos);
        if pos >= line.to {
            return 0;
        }
        let c = self.char_at(pos).unwrap_or(' ');
        let class = char_class(c);
        if big && class != 0 { 1 } else { class }
    }

    pub fn is_empty_line_at(&self, pos: usize) -> bool {
        self.line_at(pos).is_empty()
    }
}

/// Vim's `utf_class` for one character (blank 0, punctuation 1, word 2,
/// emoji 3, and a class per CJK script).
pub(crate) fn char_class(c: char) -> u32 {
    if c == ' ' || c == '\t' || c == '\u{a0}' || c == '\u{3000}' || (c as u32) < 0x100 && c.is_whitespace() {
        return 0;
    }
    if (c as u32) < 0x100 {
        return if c.is_alphanumeric() || c == '_' { 2 } else { 1 };
    }
    let u = c as u32;
    match u {
        0x2000..=0x206f | 0x3001..=0x303f | 0xff01..=0xff0f | 0xff1a..=0xff20 | 0xff3b..=0xff40 | 0xff5b..=0xff65 | 0x00a1..=0x00bf => 1,
        0x2600..=0x27bf | 0x1f000..=0x1faff => 3,
        0x3040..=0x309f => 0x3040,
        0x30a0..=0x30ff => 0x30a0,
        0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x2fa1f => 0x4e00,
        0xac00..=0xd7a3 => 0xac00,
        _ if c.is_whitespace() => 0,
        _ if c.is_alphanumeric() => 2,
        _ if c.is_alphabetic() || unicode_mark(c) => 2,
        _ => 1,
    }
}

fn unicode_mark(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036f | 0x200c | 0x200d | 0xfe00..=0xfe0f)
}

/// A keyword character (Vim's `iskeyword` default, for `*` and `#`).
pub(crate) fn is_keyword(c: char) -> bool {
    char_class(c) >= 2
}
