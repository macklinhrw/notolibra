//! Expand Selection (VS Code's ⌃⇧⌘→, Zed's ⌥↑): grow a selection to the
//! next larger piece of code around it, without a syntax tree.
//!
//! The editor keeps the earlier selections to shrink back through, so only
//! growing lives here. Offsets are UTF-8 bytes; callers may pass a window of
//! the document rather than all of it.

use std::ops::Range;

use crate::brackets::lex_brackets;
use crate::js;
use crate::languages::language as language_info;
use crate::movement::word_at;
use crate::pairs::quotes_for;
use crate::plans::Selection;
use crate::text::Text;

/// The quoted string on one line around `from..to`, as the offsets of its
/// opening and closing quotes. Quotes are the language's ([`quotes_for`];
/// `"` in plain text), a backslash escapes, and a line comment ends the
/// scan.
fn string_around(text: &str, from: usize, to: usize, language: &str) -> Option<(usize, usize)> {
    let (row, _) = text.point_at(from);
    if text.point_at(to).0 != row {
        return None;
    }
    let quotes = match quotes_for(language) {
        "" => "\"",
        quotes => quotes,
    };
    let comment = language_info(language).line_comment;
    let start = text.line_start(row);
    let line = text.line(row);
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if comment.is_some_and(|token| b[i..].starts_with(token.as_bytes())) {
            return None;
        }
        if !quotes.as_bytes().contains(&b[i]) {
            i += 1;
            continue;
        }
        let quote = b[i];
        let mut j = i + 1;
        while j < b.len() && b[j] != quote {
            j += if b[j] == b'\\' { 2 } else { 1 };
        }
        if j >= b.len() {
            return None;
        }
        if start + i <= from && to <= start + j + 1 {
            return Some((start + i, start + j));
        }
        i = j + 1;
    }
    None
}

/// The next larger range strictly around `selection`: the word at the
/// cursor, then a string's contents and the whole string, then each
/// enclosing bracket pair's contents without and with the whitespace inside
/// it and the pair with its brackets, then the selection's whole lines
/// (without the last line break), then everything. Brackets and quotes in
/// strings and comments don't count. Keeps the selection's direction;
/// `None` when it already covers the text.
pub fn expand_selection(text: &str, selection: Selection, language: &str) -> Option<Selection> {
    let from = js::floor_boundary(text, selection.start());
    let to = js::floor_boundary(text, selection.end());
    let mut candidates: Vec<Range<usize>> = vec![word_at(text, from)];
    if let Some((open, close)) = string_around(text, from, to, language) {
        candidates.extend([open + 1..close, open..close + 1]);
    }
    // Pairs come innermost first: an inner pair closes before its outer one.
    for (open, close) in lex_brackets(text, language).pairs {
        if open <= from && to <= close + 1 {
            let inside = &text[open + 1..close];
            let lead = inside.len() - js::trim_start(inside).len();
            let trail = inside.len() - js::trim_end(inside).len();
            let trimmed = (open + 1 + lead).min(close - trail)..close - trail;
            candidates.extend([trimmed, open + 1..close, open..close + 1]);
        }
    }
    candidates.push(text.line_start(text.point_at(from).0)..text.line_end(text.point_at(to).0));
    candidates.push(0..text.len());
    let next = candidates
        .into_iter()
        .filter(|r| r.start <= from && to <= r.end && r.len() > to - from)
        .min_by_key(|r| r.len())?;
    Some(if selection.head < selection.tail {
        Selection::new(next.end, next.start)
    } else {
        Selection::new(next.start, next.end)
    })
}
