//! JavaScript semantics the TypeScript relies on and Rust doesn't share:
//! UTF-16 string limits, `trim` and `\s`, `Math.round`, `String(value)`,
//! `Number(text)`, `parseInt(text, 16)`, `ToInt32`, and `Intl.Collator`'s
//! ordering (approximated: see [`collate`]).

use canvas_core::json::{self, Value};
use std::cmp::Ordering;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Whether `c` is white space to JavaScript's `trim` and `\s` (WhiteSpace and
/// LineTerminator: Zs, tab, VT, FF, U+FEFF, LF, CR, U+2028, U+2029).
pub fn is_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}'
    )
}

/// The `\s` class as a regex fragment (inside brackets).
pub const SPACE_CLASS: &str = r"\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}";

/// `String.prototype.trim`.
pub fn trim(s: &str) -> &str {
    s.trim_matches(is_space)
}

/// `s.slice(0, limit)` counted in UTF-16 code units. A surrogate pair the
/// limit would split is left out (JavaScript would keep its first half).
pub fn slice(s: &str, limit: usize) -> &str {
    let mut units = 0;
    for (at, c) in s.char_indices() {
        units += c.len_utf16();
        if units > limit {
            return &s[..at];
        }
    }
    s
}

/// A string's length in UTF-16 code units.
pub fn len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// `Math.round`: halves round up, toward +∞.
pub fn round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let floor = x.floor();
    if x - floor >= 0.5 { floor + 1. } else { floor }
}

/// `String(value)` for a parsed JSON value.
pub fn string(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => json::number(*n),
        Value::String(s) => s.clone(),
        Value::Array(items) => {
            items.iter().map(|item| if item.is_null() { String::new() } else { string(item) }).collect::<Vec<_>>().join(",")
        }
        Value::Object(_) => "[object Object]".into(),
    }
}

/// `Number(text)`: decimal, `Infinity`, or `0x`/`0o`/`0b` literals with
/// surrounding white space; empty text is 0, anything else NaN.
pub fn number(text: &str) -> f64 {
    let text = trim(text);
    if text.is_empty() {
        return 0.;
    }
    let (sign, body) = match text.as_bytes()[0] {
        b'-' => (-1., &text[1..]),
        b'+' => (1., &text[1..]),
        _ => (1., text),
    };
    if body == "Infinity" {
        return sign * f64::INFINITY;
    }
    // Radix literals take no sign.
    if std::ptr::eq(body.as_ptr(), text.as_ptr()) && body.len() > 2 && body.as_bytes()[0] == b'0' {
        let radix = match body.as_bytes()[1] {
            b'x' | b'X' => 16,
            b'o' | b'O' => 8,
            b'b' | b'B' => 2,
            _ => 0,
        };
        if radix != 0 {
            let mut value = 0f64;
            for c in body[2..].chars() {
                match c.to_digit(radix) {
                    Some(d) => value = value * radix as f64 + d as f64,
                    None => return f64::NAN,
                }
            }
            return value;
        }
    }
    let bytes = body.as_bytes();
    let mut at = 0;
    let digits = |at: &mut usize| {
        let start = *at;
        while *at < bytes.len() && bytes[*at].is_ascii_digit() {
            *at += 1;
        }
        *at - start
    };
    let whole = digits(&mut at);
    let mut fraction = 0;
    if at < bytes.len() && bytes[at] == b'.' {
        at += 1;
        fraction = digits(&mut at);
    }
    if whole + fraction == 0 {
        return f64::NAN;
    }
    if at < bytes.len() && (bytes[at] == b'e' || bytes[at] == b'E') {
        at += 1;
        if at < bytes.len() && (bytes[at] == b'+' || bytes[at] == b'-') {
            at += 1;
        }
        if digits(&mut at) == 0 {
            return f64::NAN;
        }
    }
    if at != bytes.len() {
        return f64::NAN;
    }
    body.parse::<f64>().map(|v| sign * v).unwrap_or(f64::NAN)
}

/// `Number(value)` for a parsed JSON value (`String` first for arrays and objects).
pub fn number_of(value: &Value) -> f64 {
    match value {
        Value::Null => 0.,
        Value::Bool(b) => f64::from(u8::from(*b)),
        Value::Number(n) => *n,
        _ => number(&string(value)),
    }
}

/// `parseInt(text, 16)`: the leading hex digits, NaN without one.
pub fn parse_hex(text: &str) -> f64 {
    let text = trim(text);
    let (sign, body) = match text.as_bytes().first() {
        Some(b'-') => (-1., &text[1..]),
        Some(b'+') => (1., &text[1..]),
        _ => (1., text),
    };
    let body = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")).unwrap_or(body);
    let mut value = None::<f64>;
    for c in body.chars() {
        match c.to_digit(16) {
            Some(d) => value = Some(value.unwrap_or(0.) * 16. + d as f64),
            None => break,
        }
    }
    value.map_or(f64::NAN, |v| sign * v)
}

/// `ToInt32` (`x | 0`).
pub fn to_int32(x: f64) -> i32 {
    if !x.is_finite() {
        return 0;
    }
    let truncated = x.trunc();
    let modulo = truncated.rem_euclid(4294967296.);
    (modulo as u64 as u32) as i32
}

/// `s.toLowerCase()`.
pub fn lower(s: &str) -> String {
    s.to_lowercase()
}

/// `value.normalize('NFKD').replace(/\p{M}/gu, '').toLowerCase()`: what
/// search and text rules compare.
pub fn fold(value: &str) -> String {
    value.nfkd().filter(|c| !is_combining_mark(*c)).collect::<String>().to_lowercase()
}

/// UTF-16 code units, for `charCodeAt`.
pub fn utf16(s: &str) -> impl Iterator<Item = u16> + '_ {
    s.encode_utf16()
}

/// JavaScript's `<` on strings: UTF-16 code unit order.
pub fn compare_utf16(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// How [`collate`] tells strings apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strength {
    /// `sensitivity: 'base'`: letters only; case and accents are equal.
    Base,
    /// The default (`localeCompare`): accents, then case (lowercase first),
    /// break ties left by the base letters.
    Tertiary,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Token {
    // Root collation order: white space and punctuation, symbols, digits, letters.
    Space,
    Punctuation(u32),
    Number(Vec<u8>),
    Letter(char),
}

fn tokens(s: &str, numeric: bool) -> Vec<Token> {
    let folded = fold(s);
    let mut out = Vec::new();
    let mut chars = folded.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            if numeric {
                let mut digits = vec![c as u8 - b'0'];
                while let Some(next) = chars.peek().filter(|n| n.is_ascii_digit()) {
                    digits.push(*next as u8 - b'0');
                    chars.next();
                }
                // The numeric value: leading zeros don't count, longer is larger.
                let first = digits.iter().position(|d| *d != 0).unwrap_or(digits.len().saturating_sub(1));
                let mut value = digits[first..].to_vec();
                value.insert(0, value.len() as u8);
                out.push(Token::Number(value));
            } else {
                out.push(Token::Number(vec![1, c as u8 - b'0']));
            }
        } else if is_space(c) {
            out.push(Token::Space);
        } else if c.is_alphabetic() {
            out.push(Token::Letter(c));
        } else {
            out.push(Token::Punctuation(punctuation_rank(c)));
        }
    }
    out
}

/// Where ASCII punctuation and symbols sort in the root collation
/// (punctuation, then symbols, then currency); others follow by code point.
fn punctuation_rank(c: char) -> u32 {
    const ORDER: &str = "_-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";
    match ORDER.find(c) {
        Some(at) => at as u32,
        None => 0x100 + c as u32,
    }
}

/// `Intl.Collator(undefined, { numeric, sensitivity })` and `localeCompare`,
/// approximately: the root collation's classes (spaces and punctuation, then
/// digits, then letters), letters compared without case and accents, digit
/// runs by value when `numeric`. Exact ICU ordering of symbols and scripts
/// isn't reproduced; names of reference images compare the same.
pub fn collate(a: &str, b: &str, numeric: bool, strength: Strength) -> Ordering {
    let primary = tokens(a, numeric).cmp(&tokens(b, numeric));
    if primary != Ordering::Equal || strength == Strength::Base {
        return primary;
    }
    // Accents: unaccented first.
    let marks = |s: &str| s.nfd().filter(|c| is_combining_mark(*c)).collect::<Vec<char>>();
    let secondary = marks(a).cmp(&marks(b));
    if secondary != Ordering::Equal {
        return secondary;
    }
    // Case: lowercase first, position by position.
    for (x, y) in a.chars().zip(b.chars()) {
        let (xl, yl) = (x.is_lowercase(), y.is_lowercase());
        if x != y && xl != yl {
            return if xl { Ordering::Less } else { Ordering::Greater };
        }
    }
    compare_utf16(a, b)
}

/// `Intl.Collator(undefined, { numeric: true, sensitivity: 'base' }).compare`.
pub fn collate_names(a: &str, b: &str) -> Ordering {
    collate(a, b, true, Strength::Base)
}

/// `a.localeCompare(b)`.
pub fn locale_compare(a: &str, b: &str) -> Ordering {
    collate(a, b, false, Strength::Tertiary)
}

/// Node's `path.extname`: the last `.` and what follows, unless the name
/// starts with it.
pub fn extname(name: &str) -> &str {
    let bytes = name.as_bytes();
    let (mut start_dot, mut start_part, mut end) = (None, 0, None);
    let mut matched_slash = true;
    // 0: nothing before the last dot; 1: only dots; -1: something else.
    let mut pre_dot = 0;
    for i in (0..bytes.len()).rev() {
        if bytes[i] == b'/' {
            if !matched_slash {
                start_part = i + 1;
                break;
            }
            continue;
        }
        if end.is_none() {
            matched_slash = false;
            end = Some(i + 1);
        }
        if bytes[i] == b'.' {
            if start_dot.is_none() {
                start_dot = Some(i);
            } else if pre_dot != 1 {
                pre_dot = 1;
            }
        } else if start_dot.is_some() {
            pre_dot = -1;
        }
    }
    match (start_dot, end) {
        (Some(dot), Some(end)) if pre_dot != 0 && !(pre_dot == 1 && dot == end - 1 && dot == start_part + 1) => &name[dot..end],
        _ => "",
    }
}

/// Node's `path.basename(name, ext)`.
pub fn basename<'a>(name: &'a str, ext: &str) -> &'a str {
    let base = name.trim_end_matches('/').rsplit('/').next().unwrap_or(name);
    if !ext.is_empty() && base != ext { base.strip_suffix(ext).unwrap_or(base) } else { base }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_strings_as_javascript() {
        assert_eq!(number(" 12 "), 12.);
        assert_eq!(number(""), 0.);
        assert!(number("abc").is_nan());
        assert_eq!(number("0x1f"), 31.);
        assert!(number("-0x1f").is_nan());
        assert_eq!(number("-Infinity"), f64::NEG_INFINITY);
        assert!(number("inf").is_nan());
        assert_eq!(number(".5"), 0.5);
        assert_eq!(number("5."), 5.);
        assert_eq!(parse_hex("1z"), 1.);
        assert!(parse_hex("zz").is_nan());
        assert_eq!(round(2.5), 3.);
        assert_eq!(round(-2.5), -2.);
        assert_eq!(to_int32(4294967297.), 1);
        assert_eq!(to_int32(2654435761.), -1640531535);
        assert_eq!(slice("héllo", 2), "hé");
        assert_eq!(slice("a😀b", 2), "a");
        assert_eq!(trim("\u{FEFF} x \u{3000}"), "x");
        assert_eq!(string(&Value::Array(vec![Value::Number(1.), Value::Null, Value::String("a".into())])), "1,,a");
        assert_eq!(fold("Séa"), "sea");
    }

    #[test]
    fn collation_is_numeric_and_case_blind() {
        assert_eq!(collate_names("Plate 2", "plate 10"), Ordering::Less);
        assert_eq!(collate_names("a", "A"), Ordering::Equal);
        assert_eq!(collate_names("é", "e"), Ordering::Equal);
        assert_eq!(locale_compare("a", "A"), Ordering::Less);
        assert_eq!(locale_compare("animal", "ink"), Ordering::Less);
        assert_eq!(collate_names("Black cat", "Dog sketch"), Ordering::Less);
        assert_eq!(extname("Plate 1.png"), ".png");
        assert_eq!(extname(".hidden"), "");
        assert_eq!(extname(".."), "");
        assert_eq!(extname("...."), ".");
        assert_eq!(extname("a..b"), ".b");
        assert_eq!(extname("a.b."), ".");
        assert_eq!(basename("Plate 1.png", ".png"), "Plate 1");
    }
}
