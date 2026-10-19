//! Character classification as `@lezer/markdown`'s JavaScript performs it.
//!
//! The JS works on UTF-16 code units and tests single code units with
//! regexes (`/\s/`, `Punctuation`), so an astral character seen through
//! `slice(pos, pos + 1)` is a lone surrogate that matches neither class. The
//! port works on UTF-8 bytes; these helpers recover the JS view of the
//! character next to a byte position.

use crate::unicode::{JS_WHITESPACE, PUNCTUATION};

/// `space` in markdown.ts: space, tab, newline, carriage return.
#[inline]
pub fn space(ch: i32) -> bool {
    ch == 32 || ch == 9 || ch == 10 || ch == 13
}

/// JavaScript's `\s` for one code point.
#[inline]
pub fn is_js_whitespace(c: u32) -> bool {
    if c < 0x80 {
        return c == 32 || (9..=13).contains(&c);
    }
    c < 0x10000 && JS_WHITESPACE.binary_search(&(c as u16)).is_ok()
}

/// `Punctuation.test(ch)` in markdown.ts (`/[\p{S}|\p{P}]/u`) for one code unit.
#[inline]
pub fn is_punctuation(c: u32) -> bool {
    if c < 0x80 {
        return (0x21..=0x2f).contains(&c)
            || (0x3a..=0x40).contains(&c)
            || (0x5b..=0x60).contains(&c)
            || (0x7b..=0x7e).contains(&c);
    }
    if c >= 0x10000 {
        return false;
    }
    let c = c as u16;
    PUNCTUATION
        .binary_search_by(|&(lo, hi)| {
            if hi < c {
                std::cmp::Ordering::Less
            } else if lo > c {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// JS `\w` (ASCII only without the `u` flag).
#[inline]
pub fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[inline]
pub fn is_continuation(b: u8) -> bool {
    (0x80..0xc0).contains(&b)
}

/// Decodes the character starting at byte `i`; returns (code point, byte length).
pub fn decode_at(s: &[u8], i: usize) -> (u32, usize) {
    let b = s[i];
    let (len, init) = match b {
        0x00..=0x7f => return (b as u32, 1),
        0xc0..=0xdf => (2, (b & 0x1f) as u32),
        0xe0..=0xef => (3, (b & 0x0f) as u32),
        0xf0..=0xf7 => (4, (b & 0x07) as u32),
        _ => return (0xfffd, 1),
    };
    if i + len > s.len() {
        return (0xfffd, 1);
    }
    let mut c = init;
    for k in 1..len {
        c = (c << 6) | (s[i + k] & 0x3f) as u32;
    }
    (c, len)
}

/// Decodes the character ending just before byte `i`.
pub fn decode_before(s: &[u8], i: usize) -> (u32, usize) {
    let mut start = i - 1;
    while start > 0 && i - start < 4 && is_continuation(s[start]) {
        start -= 1;
    }
    let (c, len) = decode_at(s, start);
    if start + len == i {
        (c, len)
    } else {
        (s[i - 1] as u32, 1)
    }
}

/// The JS view of `text.slice(i, i + 1)` for a character starting at byte `i`:
/// `None` for the empty string, a lone surrogate (0xD800) for astral characters.
#[inline]
pub fn unit_at(s: &[u8], i: usize) -> Option<u32> {
    if i >= s.len() {
        return None;
    }
    let (c, _) = decode_at(s, i);
    Some(if c >= 0x10000 { 0xd800 } else { c })
}

/// The JS view of `text.slice(i - 1, i)` for the character ending at byte `i`.
#[inline]
pub fn unit_before(s: &[u8], i: usize) -> Option<u32> {
    if i == 0 || i > s.len() {
        return None;
    }
    let (c, _) = decode_before(s, i);
    Some(if c >= 0x10000 { 0xdc00 } else { c })
}

/// Byte length of the JS-whitespace character at `i`, or 0.
#[inline]
pub fn js_ws_len_at(s: &[u8], i: usize) -> usize {
    if i >= s.len() {
        return 0;
    }
    let b = s[i];
    if b < 0x80 {
        return usize::from(b == 32 || (9..=13).contains(&b));
    }
    let (c, len) = decode_at(s, i);
    if is_js_whitespace(c) { len } else { 0 }
}

/// Skips JS whitespace (`\s*`) from `i`.
#[inline]
pub fn skip_js_ws(s: &[u8], mut i: usize) -> usize {
    loop {
        let n = js_ws_len_at(s, i);
        if n == 0 {
            return i;
        }
        i += n;
    }
}

/// `String.prototype.trim`.
pub fn js_trim(s: &[u8]) -> &[u8] {
    let start = skip_js_ws(s, 0);
    let mut end = s.len();
    while end > start {
        let (c, len) = decode_before(s, end);
        if !is_js_whitespace(c) {
            break;
        }
        end -= len;
    }
    &s[start..end]
}
