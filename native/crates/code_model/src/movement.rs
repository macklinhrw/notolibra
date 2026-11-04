//! Port of `src/code/editor/movement.ts` and `display.ts`: where cursor
//! movements land, and conversion between buffer and display columns.
//!
//! Offsets and buffer columns are UTF-8 bytes on character boundaries; the
//! steps go by whole characters (not grapheme clusters), where the
//! TypeScript steps by UTF-16 units and keeps surrogate pairs together.
//! Display columns count characters, a tab going to the next multiple of the
//! tab size; the Electron editor counts UTF-16 units, so the two differ for
//! characters outside the Basic Multilingual Plane (an emoji is one column
//! here, two there).

use std::ops::Range;

use crate::js;
use crate::text::Text;

/// One character left.
pub fn char_left<T: Text + ?Sized>(text: &T, offset: usize) -> usize {
    let offset = offset.min(text.len());
    if offset == 0 {
        return 0;
    }
    let (row, column) = text.point_at(offset);
    if column == 0 {
        return offset - 1;
    }
    let line = text.line(row);
    let width = line[..column].chars().next_back().map_or(1, char::len_utf8);
    offset - width
}

/// One character right.
pub fn char_right<T: Text + ?Sized>(text: &T, offset: usize) -> usize {
    if offset >= text.len() {
        return text.len();
    }
    let (row, column) = text.point_at(offset);
    let line = text.line(row);
    let width = line[column..].chars().next().map_or(1, char::len_utf8);
    offset + width
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Word,
    Space,
    Symbol,
}

fn kind(c: Option<char>) -> Kind {
    match c {
        Some(c) if js::is_word(c) => Kind::Word,
        Some(c) if !js::is_space(c) => Kind::Symbol,
        _ => Kind::Space,
    }
}

fn before(line: &str, i: usize) -> Option<char> {
    line[..i].chars().next_back()
}

fn after(line: &str, i: usize) -> Option<char> {
    line[i..].chars().next()
}

/// Back over spaces, then over one run of word characters or of symbols.
pub fn word_left<T: Text + ?Sized>(text: &T, offset: usize) -> usize {
    let (row, column) = text.point_at(offset);
    if column == 0 {
        return char_left(text, offset);
    }
    let line = text.line(row);
    let mut i = column;
    while i > 0 && kind(before(&line, i)) == Kind::Space {
        i -= before(&line, i).map_or(1, char::len_utf8);
    }
    let run = kind(before(&line, i));
    while i > 0 && kind(before(&line, i)) == run {
        i -= before(&line, i).map_or(1, char::len_utf8);
    }
    text.line_start(row) + i
}

/// Forward over spaces, then over one run of word characters or of symbols.
pub fn word_right<T: Text + ?Sized>(text: &T, offset: usize) -> usize {
    let (row, column) = text.point_at(offset);
    let line = text.line(row);
    if column == line.len() {
        return char_right(text, offset);
    }
    let mut i = column;
    while i < line.len() && kind(after(&line, i)) == Kind::Space {
        i += after(&line, i).map_or(1, char::len_utf8);
    }
    let run = kind(after(&line, i));
    while i < line.len() && kind(after(&line, i)) == run {
        i += after(&line, i).map_or(1, char::len_utf8);
    }
    text.line_start(row) + i
}

/// One step of a subword run over ASCII word bytes: lower-case letters,
/// upper-case letters or digits.
fn same_part(a: u8, b: u8) -> bool {
    (a.is_ascii_lowercase() && b.is_ascii_lowercase())
        || (a.is_ascii_uppercase() && b.is_ascii_uppercase())
        || (a.is_ascii_digit() && b.is_ascii_digit())
}

/// Like [`word_left`], but stopping inside identifiers (⌃⌥←): at camelCase
/// humps (`parse|Html`, `HTML|Parser`), after underscores and where digits
/// meet letters.
pub fn subword_left<T: Text + ?Sized>(text: &T, offset: usize) -> usize {
    let (row, column) = text.point_at(offset);
    if column == 0 {
        return char_left(text, offset);
    }
    let line = text.line(row);
    let mut i = column;
    while i > 0 && kind(before(&line, i)) == Kind::Space {
        i -= before(&line, i).map_or(1, char::len_utf8);
    }
    if kind(before(&line, i)) == Kind::Symbol {
        while i > 0 && kind(before(&line, i)) == Kind::Symbol {
            i -= before(&line, i).map_or(1, char::len_utf8);
        }
        return text.line_start(row) + i;
    }
    // Word characters are ASCII, so the rest steps by bytes.
    let b = line.as_bytes();
    while i > 0 && b[i - 1] == b'_' {
        i -= 1;
    }
    if i > 0 && b[i - 1].is_ascii_alphanumeric() {
        let last = b[i - 1];
        while i > 0 && same_part(b[i - 1], last) {
            i -= 1;
        }
        // `Parser|`: the hump's capital belongs to it.
        if last.is_ascii_lowercase() && i > 0 && b[i - 1].is_ascii_uppercase() {
            i -= 1;
        }
    }
    text.line_start(row) + i
}

/// Like [`word_right`], but stopping inside identifiers (⌃⌥→): at camelCase
/// humps (`parse|Html`, `HTML|Parser`), before underscores and where digits
/// meet letters.
pub fn subword_right<T: Text + ?Sized>(text: &T, offset: usize) -> usize {
    let (row, column) = text.point_at(offset);
    let line = text.line(row);
    if column == line.len() {
        return char_right(text, offset);
    }
    let mut i = column;
    while i < line.len() && kind(after(&line, i)) == Kind::Space {
        i += after(&line, i).map_or(1, char::len_utf8);
    }
    if kind(after(&line, i)) == Kind::Symbol {
        while i < line.len() && kind(after(&line, i)) == Kind::Symbol {
            i += after(&line, i).map_or(1, char::len_utf8);
        }
        return text.line_start(row) + i;
    }
    let b = line.as_bytes();
    while i < b.len() && b[i] == b'_' {
        i += 1;
    }
    if i < b.len() && b[i].is_ascii_alphanumeric() {
        let first = b[i];
        let start = i;
        while i < b.len() && same_part(b[i], first) {
            i += 1;
        }
        if first.is_ascii_uppercase() {
            let next_lower = i < b.len() && b[i].is_ascii_lowercase();
            if i - start == 1 {
                // `Foo`: a capital and its lower-case letters.
                while i < b.len() && b[i].is_ascii_lowercase() {
                    i += 1;
                }
            } else if next_lower {
                // `HTMLParser`: the last capital starts the next hump.
                i -= 1;
            }
        }
    }
    text.line_start(row) + i
}

/// The word around an offset, for double-click and "add next occurrence".
/// Empty when the offset isn't next to a word character.
pub fn word_at<T: Text + ?Sized>(text: &T, offset: usize) -> Range<usize> {
    let (row, column) = text.point_at(offset);
    let line = text.line(row);
    let bytes = line.as_bytes();
    // `\w` is ASCII, so bytes are enough.
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut start = column;
    let mut end = column;
    while start > 0 && word(bytes[start - 1]) {
        start -= 1;
    }
    while end < bytes.len() && word(bytes[end]) {
        end += 1;
    }
    let base = text.line_start(row);
    base + start..base + end
}

/// Home goes to the first non-blank character; pressed again, to the very
/// start of the line.
pub fn line_home<T: Text + ?Sized>(text: &T, offset: usize) -> usize {
    let (row, column) = text.point_at(offset);
    let line = text.line(row);
    let indent = line.len() - js::trim_start(&line).len();
    text.line_start(row) + if column == indent { 0 } else { indent }
}

/// The end of the offset's line.
pub fn line_end<T: Text + ?Sized>(text: &T, offset: usize) -> usize {
    text.line_end(text.point_at(offset).0)
}

/// Up or down by `rows`, aiming for the goal display column (the offset's
/// own when `None`). Returns the new offset and the goal. Above the first
/// line is the start of the text; below the last, its end.
pub fn vertical<T: Text + ?Sized>(
    text: &T,
    offset: usize,
    goal: Option<usize>,
    rows: isize,
    tab_size: usize,
) -> (usize, usize) {
    let (row, column) = text.point_at(offset);
    let goal = goal.unwrap_or_else(|| display_column(&text.line(row), column, tab_size));
    let target = row as isize + rows;
    if target < 0 {
        return (0, goal);
    }
    let target = target as usize;
    if target >= text.line_count() {
        return (text.len(), goal);
    }
    (text.line_start(target) + buffer_column(&text.line(target), goal, tab_size), goal)
}

/// The display column of a byte column: characters before it, a tab going
/// to the next multiple of `tab_size`.
pub fn display_column(line: &str, column: usize, tab_size: usize) -> usize {
    let tab_size = tab_size.max(1);
    let mut display = 0;
    for (i, c) in line.char_indices() {
        if i >= column {
            break;
        }
        display += if c == '\t' { tab_size - display % tab_size } else { 1 };
    }
    display
}

/// The byte column closest to a display column (a column inside a tab
/// rounds to the nearer side).
pub fn buffer_column(line: &str, display: usize, tab_size: usize) -> usize {
    let tab_size = tab_size.max(1);
    let mut current = 0;
    for (i, c) in line.char_indices() {
        let width = if c == '\t' { tab_size - current % tab_size } else { 1 };
        // display < current + width / 2
        if 2 * display < 2 * current + width {
            return i;
        }
        current += width;
    }
    line.len()
}
