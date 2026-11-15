//! JavaScript's string rules where the ported code depends on them: lengths
//! and slices count UTF-16 code units, `\s` and `trim` use ECMAScript's
//! whitespace, and `String(number)` prints as JavaScript does.

/// ECMAScript `WhiteSpace` and `LineTerminator` (what `\s` and `trim` match).
pub fn is_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'
    )
}

/// `String.prototype.trim`.
pub fn trim(s: &str) -> &str {
    s.trim_matches(is_space)
}

pub fn trim_start(s: &str) -> &str {
    s.trim_start_matches(is_space)
}

pub fn trim_end(s: &str) -> &str {
    s.trim_end_matches(is_space)
}

/// `string.length`.
pub fn len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// `string.slice(0, units)`, never splitting a character (a surrogate pair
/// cut in half is left out, where JavaScript would keep its first half).
pub fn slice_to(s: &str, units: usize) -> &str {
    let mut count = 0;
    for (at, c) in s.char_indices() {
        if count + c.len_utf16() > units {
            return &s[..at];
        }
        count += c.len_utf16();
    }
    s
}

/// `s.replace(/\s+/g, ' ')`.
pub fn collapse_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        if is_space(c) {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}

/// `String(number)` for the numbers feeds carry.
pub fn number(value: f64) -> String {
    if value.is_nan() {
        "NaN".into()
    } else if value.is_infinite() {
        if value > 0. { "Infinity".into() } else { "-Infinity".into() }
    } else if value.fract() == 0. && value.abs() < 1e21 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

/// `Number(text)`: blank is 0, anything unreadable NaN.
pub fn to_number(text: &str) -> f64 {
    let text = trim(text);
    if text.is_empty() {
        return 0.;
    }
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        return i64::from_str_radix(hex, 16).map(|v| v as f64).unwrap_or(f64::NAN);
    }
    if text.chars().any(|c| c.is_ascii_alphabetic() && !matches!(c, 'e' | 'E')) && text != "Infinity" {
        return f64::NAN;
    }
    text.parse::<f64>().unwrap_or(f64::NAN)
}

/// `String(value)` for JSON values (JSON Feed fields).
pub fn json_string(value: &serde_json::Value) -> String {
    use serde_json::Value;
    match value {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.as_f64().map(number).unwrap_or_else(|| n.to_string()),
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().map(|v| if v.is_null() { String::new() } else { json_string(v) }).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}

/// JavaScript truthiness of a JSON value.
pub fn truthy(value: &serde_json::Value) -> bool {
    use serde_json::Value;
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|v| v != 0. && !v.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// `JSON.stringify(string)`.
pub fn quote(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into())
}

/// SHA-256 as hex, cut to `length` (`hash` in electron/feeds.ts).
pub fn hash(value: &str, length: usize) -> String {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(value.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    hex[..length.min(hex.len())].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn javascript_string_rules() {
        assert_eq!(len("a😀"), 3);
        assert_eq!(slice_to("ab😀c", 3), "ab");
        assert_eq!(slice_to("abc", 10), "abc");
        assert_eq!(trim("\u{feff} x\u{a0}"), "x");
        assert_eq!(number(1234.), "1234");
        assert_eq!(number(1.5), "1.5");
        assert_eq!(to_number("1234"), 1234.);
        assert!(to_number("12abc").is_nan());
        assert_eq!(to_number(""), 0.);
        assert_eq!(quote("Digital \"Piano\""), "\"Digital \\\"Piano\\\"\"");
        assert_eq!(hash("x", 16).len(), 16);
    }
}
