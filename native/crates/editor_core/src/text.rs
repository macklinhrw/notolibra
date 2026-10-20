//! String helpers with JavaScript's semantics, so ported code reads like the
//! original: `\s`, `trim`, `slice`, CodeMirror's `countColumn` and character
//! categories, plus the list-marker patterns the list commands match with
//! regular expressions in TypeScript.

use unicode_segmentation::UnicodeSegmentation;

/// JavaScript's `\s` (WhiteSpace and LineTerminator). Differs from
/// `char::is_whitespace` at U+0085 and U+FEFF.
pub(crate) fn js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// `!/\S/.test(s)`.
pub(crate) fn is_blank(s: &str) -> bool {
    s.chars().all(js_space)
}

/// `s.trimEnd()`.
pub(crate) fn trim_end(s: &str) -> &str {
    s.trim_end_matches(js_space)
}

/// `s.trim()`.
pub(crate) fn trim(s: &str) -> &str {
    s.trim_matches(js_space)
}

/// Length of `/^\s*/` in `s`.
pub(crate) fn leading_space(s: &str) -> usize {
    s.len() - s.trim_start_matches(js_space).len()
}

/// Length of `/^[ \t]*/` from `from`, as an end offset.
pub(crate) fn blanks_end(s: &str, from: usize) -> usize {
    from + s[from..]
        .bytes()
        .take_while(|&b| b == b' ' || b == b'\t')
        .count()
}

/// `s.slice(from, to)`: clamped, and empty when `from >= to`. An offset
/// inside a character widens the slice to take all of it: the commands
/// ported from UTF-16 code apply offsets measured on one line (where a
/// list or quote starts) to another, where JavaScript's slice would split a
/// character rather than fail, and they only ask whether what's sliced is
/// blank, which a part of a character never is, as the whole never is
/// (`commands_fuzz` test; October 20, 2026).
pub(crate) fn js_slice(s: &str, from: usize, to: usize) -> &str {
    let to = to.min(s.len());
    let from = from.min(to);
    let mut to = to;
    while !s.is_char_boundary(to) {
        to += 1;
    }
    &s[floor_boundary(s, from)..to]
}

/// The largest character boundary `<= at`.
pub(crate) fn floor_boundary(s: &str, at: usize) -> usize {
    let mut at = at.min(s.len());
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// The character ending at `pos`.
pub(crate) fn char_before(s: &str, pos: usize) -> Option<char> {
    s.get(..pos)?.chars().next_back()
}

/// The character starting at `pos`.
pub(crate) fn char_at(s: &str, pos: usize) -> Option<char> {
    s.get(pos..)?.chars().next()
}

/// Start of the line containing `pos` in `s`
/// (`s.lastIndexOf('\n', pos - 1) + 1`).
pub(crate) fn line_start(s: &str, pos: usize) -> usize {
    s[..pos].rfind('\n').map_or(0, |i| i + 1)
}

/// End of the line containing `pos` (`s.indexOf('\n', pos)`, or the end).
pub(crate) fn line_end(s: &str, pos: usize) -> usize {
    s[pos..].find('\n').map_or(s.len(), |i| pos + i)
}

/// CodeMirror's `countColumn(string, tabSize, to)`: columns up to byte
/// `to`, counting a tab to the next tab stop and a grapheme as one column.
pub(crate) fn count_column(s: &str, tab_size: usize, to: usize) -> usize {
    let mut n = 0;
    for (i, g) in s.grapheme_indices(true) {
        if i >= to {
            break;
        }
        if g == "\t" {
            n += tab_size - n % tab_size;
        } else {
            n += 1;
        }
    }
    n
}

/// The grapheme cluster boundary after (`forward`) or before `pos` in `s`,
/// standing in for CodeMirror's `findClusterBreak`. Uses extended grapheme
/// clusters, so deleting backward removes a whole cluster where CodeMirror
/// removes a trailing combining mark on its own.
pub(crate) fn cluster_break(s: &str, pos: usize, forward: bool) -> usize {
    if forward {
        if pos >= s.len() {
            return s.len();
        }
        s[pos..]
            .graphemes(true)
            .next()
            .map_or(s.len(), |g| pos + g.len())
    } else {
        if pos == 0 {
            return 0;
        }
        s[..pos]
            .graphemes(true)
            .next_back()
            .map_or(0, |g| pos - g.len())
    }
}

/// CodeMirror's `CharCategory`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharCategory {
    Word,
    Space,
    Other,
}

/// `state.charCategorizer(pos)` with no extra word characters (Markdown
/// language data defines none): Space if `s` has no non-space, Word if it
/// has an alphabetic or numeric character or `_`, otherwise Other.
pub fn categorize(s: &str) -> CharCategory {
    if is_blank(s) {
        CharCategory::Space
    } else if s
        .chars()
        .any(|c| c.is_alphabetic() || c.is_numeric() || c == '_')
    {
        CharCategory::Word
    } else {
        CharCategory::Other
    }
}

/// The end of `(?:[-+*]|\d+[.)])` at `i`, if a list marker starts there.
pub(crate) fn list_marker_end(s: &str, i: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    match bytes.get(i)? {
        b'-' | b'+' | b'*' => Some(i + 1),
        b'0'..=b'9' => {
            let digits = bytes[i..].iter().take_while(|b| b.is_ascii_digit()).count();
            matches!(bytes.get(i + digits), Some(b'.' | b')')).then_some(i + digits + 1)
        }
        _ => None,
    }
}

/// Whether `\[[ xX]\]` matches at `i`.
pub(crate) fn checkbox_at(s: &str, i: usize) -> bool {
    let bytes = s.as_bytes();
    bytes.get(i) == Some(&b'[')
        && matches!(bytes.get(i + 1), Some(b' ' | b'x' | b'X'))
        && bytes.get(i + 2) == Some(&b']')
}

/// `^[ \t]*` then a list marker: returns the marker's end.
pub(crate) fn leading_marker(s: &str) -> Option<usize> {
    list_marker_end(s, blanks_end(s, 0))
}

/// Replaces the first match of `/\d+(?=[.)])/` with the number plus one.
pub(crate) fn increment_list_number(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let end = i + bytes[i..].iter().take_while(|b| b.is_ascii_digit()).count();
            if matches!(bytes.get(end), Some(b'.' | b')')) {
                return format!("{}{}{}", &s[..i], increment_number(&s[i..end]), &s[end..]);
            }
            i = end;
        } else {
            i += 1;
        }
    }
    s.to_string()
}

/// Replaces the first match of `/\d+/` with the number plus one.
pub(crate) fn increment_first_number(s: &str) -> String {
    let bytes = s.as_bytes();
    match bytes.iter().position(u8::is_ascii_digit) {
        Some(i) => {
            let end = i + bytes[i..].iter().take_while(|b| b.is_ascii_digit()).count();
            format!("{}{}{}", &s[..i], increment_number(&s[i..end]), &s[end..])
        }
        None => s.to_string(),
    }
}

/// `String(Number(digits) + 1)`.
pub(crate) fn increment_number(digits: &str) -> String {
    match digits.parse::<u128>() {
        Ok(n) => (n + 1).to_string(),
        Err(_) => digits.to_string(),
    }
}

/// `s.replace(/\[[xX]\]/, '[ ]')`.
pub(crate) fn uncheck_first_task(s: &str) -> String {
    for (i, _) in s.match_indices('[') {
        if matches!(s.as_bytes().get(i + 1), Some(b'x' | b'X'))
            && s.as_bytes().get(i + 2) == Some(&b']')
        {
            return format!("{}[ ]{}", &s[..i], &s[i + 3..]);
        }
    }
    s.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_and_clusters() {
        assert_eq!(count_column("\tab", 4, 3), 6);
        assert_eq!(count_column(" \t", 4, 2), 4);
        assert_eq!(count_column("e\u{301}x", 4, usize::MAX), 2);
        assert_eq!(cluster_break("ae\u{301}b", 1, true), 4);
        assert_eq!(cluster_break("ae\u{301}b", 4, false), 1);
        assert_eq!(cluster_break("👍🏽!", 8, false), 0);
    }

    #[test]
    fn markers_and_numbers() {
        assert_eq!(leading_marker("  12. x"), Some(5));
        assert_eq!(leading_marker("-x"), Some(1));
        assert_eq!(leading_marker("12"), None);
        assert_eq!(increment_list_number("  9) "), "  10) ");
        assert_eq!(increment_list_number("a1b2."), "a1b3.");
        assert_eq!(increment_first_number("09."), "10.");
        assert_eq!(uncheck_first_task("- [X] "), "- [ ] ");
    }

    #[test]
    fn categories() {
        assert_eq!(categorize("é"), CharCategory::Word);
        assert_eq!(categorize("_"), CharCategory::Word);
        assert_eq!(categorize("\n"), CharCategory::Space);
        assert_eq!(categorize("*"), CharCategory::Other);
    }
}
