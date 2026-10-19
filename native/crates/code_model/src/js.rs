//! String helpers with JavaScript's semantics, so the ported rules read like
//! the TypeScript: `\s`, `\w`, `trim` and friends.

/// JavaScript's `\s` (WhiteSpace and LineTerminator). Differs from
/// `char::is_whitespace` at U+0085 and U+FEFF.
pub(crate) fn is_space(c: char) -> bool {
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

/// JavaScript's `\w` without the `u` flag: ASCII letters, digits and `_`.
pub(crate) fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `s.trim()`.
pub(crate) fn trim(s: &str) -> &str {
    s.trim_matches(is_space)
}

/// `s.trimStart()`.
pub(crate) fn trim_start(s: &str) -> &str {
    s.trim_start_matches(is_space)
}

/// `s.trimEnd()`.
pub(crate) fn trim_end(s: &str) -> &str {
    s.trim_end_matches(is_space)
}

/// `/\S/.test(s)`.
pub(crate) fn has_non_space(s: &str) -> bool {
    s.chars().any(|c| !is_space(c))
}

/// The last character of `s` (`s.at(-1)`, reading a whole character).
pub(crate) fn last_char(s: &str) -> Option<char> {
    s.chars().next_back()
}

/// The first character of `s` (`s[0]`, reading a whole character).
pub(crate) fn first_char(s: &str) -> Option<char> {
    s.chars().next()
}

/// The largest character boundary `<= at`.
pub(crate) fn floor_boundary(s: &str, at: usize) -> usize {
    let mut at = at.min(s.len());
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// The smallest character boundary `>= at`.
pub(crate) fn ceil_boundary(s: &str, at: usize) -> usize {
    let mut at = at.min(s.len());
    while !s.is_char_boundary(at) {
        at += 1;
    }
    at
}

/// `s.length`: UTF-16 code units.
pub(crate) fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}
