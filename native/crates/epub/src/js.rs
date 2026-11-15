//! JavaScript string, number and URI semantics the ports rely on.

/// JavaScript's `\s` (and what `String.prototype.trim` removes): WhiteSpace
/// plus LineTerminator. Unlike `char::is_whitespace` it includes U+FEFF and
/// excludes U+0085.
pub(crate) fn is_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n'
            | '\u{0B}'
            | '\u{0C}'
            | '\r'
            | ' '
            | '\u{A0}'
            | '\u{1680}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    ) || ('\u{2000}'..='\u{200A}').contains(&c)
}

/// `String.prototype.trim`.
pub(crate) fn trim(s: &str) -> &str {
    s.trim_matches(is_space)
}

pub(crate) fn trim_start(s: &str) -> &str {
    s.trim_start_matches(is_space)
}

pub(crate) fn trim_end(s: &str) -> &str {
    s.trim_end_matches(is_space)
}

/// `.replace(/\s+/g, ' ')`.
pub(crate) fn collapse_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_space = false;
    for c in s.chars() {
        if is_space(c) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

/// JavaScript's multiline line terminators (what `.` doesn't match).
pub(crate) fn is_line_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// The UTF-16 length (`string.length`).
pub(crate) fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// `String(number)` / `Number.prototype.toString()`.
pub(crate) fn number(value: f64) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value == 0.0 {
        return "0".into();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    let sign = if value < 0.0 { "-" } else { "" };
    // Rust's `{:e}` gives the shortest round-trip digits, as JavaScript does.
    let formatted = format!("{:e}", value.abs());
    let (mantissa, exponent) = formatted.split_once('e').unwrap_or((&formatted, "0"));
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let exponent: i64 = exponent.parse().unwrap_or(0);
    let k = digits.len() as i64;
    let n = exponent + 1;
    let body = if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let e = n - 1;
        let sign = if e < 0 { '-' } else { '+' };
        if k == 1 { format!("{digits}e{sign}{}", e.abs()) } else { format!("{}.{}e{sign}{}", &digits[..1], &digits[1..], e.abs()) }
    };
    format!("{sign}{body}")
}

/// `parseFloat` for the strings the CFI tokenizer collects (digits and
/// dots): the longest `digits [. digits]` prefix, NaN without digits.
pub(crate) fn parse_float(value: &str) -> f64 {
    let s = trim_start(value);
    let bytes = s.as_bytes();
    let mut end = 0;
    let mut digits = 0;
    if end < bytes.len() && (bytes[end] == b'+' || bytes[end] == b'-') {
        end += 1;
    }
    let sign_end = end;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
        digits += 1;
    }
    if end < bytes.len() && bytes[end] == b'.' {
        let dot = end;
        end += 1;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
            digits += 1;
        }
        if digits == 0 {
            end = dot;
        }
    }
    if digits == 0 {
        return if s[sign_end..].starts_with("Infinity") {
            if s.starts_with('-') { f64::NEG_INFINITY } else { f64::INFINITY }
        } else {
            f64::NAN
        };
    }
    // Exponent part.
    let mut exp_end = end;
    if exp_end < bytes.len() && (bytes[exp_end] == b'e' || bytes[exp_end] == b'E') {
        let mut at = exp_end + 1;
        if at < bytes.len() && (bytes[at] == b'+' || bytes[at] == b'-') {
            at += 1;
        }
        let start = at;
        while at < bytes.len() && bytes[at].is_ascii_digit() {
            at += 1;
        }
        if at > start {
            exp_end = at;
        }
    }
    let text = s[..exp_end].trim_end_matches('.');
    let text = if text.ends_with(['+', '-']) || text.is_empty() { "0" } else { text };
    text.parse().unwrap_or(f64::NAN)
}

/// `parseInt(digits)` for a string of ASCII digits: NaN when empty.
pub(crate) fn parse_digits(value: &str) -> f64 {
    if value.is_empty() { f64::NAN } else { value.parse().unwrap_or(f64::NAN) }
}

/// A JavaScript number stored in a `u32` field (CFI indices and offsets):
/// NaN reads as 0 and larger values saturate.
pub(crate) fn to_u32(value: f64) -> u32 {
    if value.is_nan() || value <= 0.0 {
        0
    } else if value >= u32::MAX as f64 {
        u32::MAX
    } else {
        value as u32
    }
}

const HEX: &[u8; 16] = b"0123456789ABCDEF";

fn percent_encode(s: &str, keep: impl Fn(char) -> bool) -> String {
    let mut out = String::with_capacity(s.len());
    let mut buffer = [0u8; 4];
    for c in s.chars() {
        if keep(c) {
            out.push(c);
        } else {
            for byte in c.encode_utf8(&mut buffer).bytes() {
                out.push('%');
                out.push(HEX[(byte >> 4) as usize] as char);
                out.push(HEX[(byte & 15) as usize] as char);
            }
        }
    }
    out
}

fn uri_unreserved(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '!' | '~' | '*' | '\'' | '(' | ')')
}

/// `encodeURIComponent`.
pub(crate) fn encode_uri_component(s: &str) -> String {
    percent_encode(s, uri_unreserved)
}

/// `decodeURIComponent`; `None` where it throws a URIError.
pub(crate) fn decode_uri_component(s: &str) -> Option<String> {
    decode(s, "")
}

/// `decodeURI`: escapes of `;/?:@&=+$,#` stay encoded; `None` where it throws.
pub(crate) fn decode_uri(s: &str) -> Option<String> {
    decode(s, ";/?:@&=+$,#")
}

/// The byte a `%XX` escape at `at` encodes.
fn hex_byte(bytes: &[u8], at: usize) -> Option<u8> {
    let digit = |b: u8| (b as char).to_digit(16);
    Some((digit(*bytes.get(at + 1)?)? * 16 + digit(*bytes.get(at + 2)?)?) as u8)
}

fn decode(s: &str, reserved: &str) -> Option<String> {
    if !s.contains('%') {
        return Some(s.to_owned());
    }
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] != b'%' {
            let c = s[at..].chars().next()?;
            out.push(c);
            at += c.len_utf8();
            continue;
        }
        let first = hex_byte(bytes, at)?;
        if first < 0x80 {
            let c = first as char;
            if reserved.contains(c) {
                out.push_str(&s[at..at + 3])
            } else {
                out.push(c)
            }
            at += 3;
            continue;
        }
        let count = if first & 0xE0 == 0xC0 {
            2
        } else if first & 0xF0 == 0xE0 {
            3
        } else if first & 0xF8 == 0xF0 {
            4
        } else {
            return None;
        };
        let mut sequence = vec![first];
        let mut next = at + 3;
        for _ in 1..count {
            if bytes.get(next) != Some(&b'%') {
                return None;
            }
            let byte = hex_byte(bytes, next)?;
            if byte & 0xC0 != 0x80 {
                return None;
            }
            sequence.push(byte);
            next += 3;
        }
        // Overlong forms, surrogates and values past U+10FFFF throw.
        out.push_str(std::str::from_utf8(&sequence).ok()?);
        at = next;
    }
    Some(out)
}

/// `new URLSearchParams(init).get(name)`: the first value, `+` as a space,
/// percent-decoded bytes (invalid escapes kept), UTF-8 with replacement.
pub(crate) fn search_param(init: &str, name: &str) -> Option<String> {
    let init = init.strip_prefix('?').unwrap_or(init);
    for pair in init.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if form_decode(key) == name {
            return Some(form_decode(value));
        }
    }
    None
}

/// `application/x-www-form-urlencoded` parsing of one name or value.
fn form_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'+' => {
                out.push(b' ');
                at += 1;
            }
            b'%' => match hex_byte(bytes, at) {
                Some(byte) => {
                    out.push(byte);
                    at += 3;
                }
                None => {
                    out.push(b'%');
                    at += 1;
                }
            },
            byte => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `JSON.stringify(string)`.
pub(crate) fn json_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| format!("\"{s}\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_print_as_javascript_does() {
        for (value, text) in [
            (0.5, "0.5"),
            (1.0, "1"),
            (1.5, "1.5"),
            (1e21, "1e+21"),
            (1e-7, "1e-7"),
            (123456.0, "123456"),
            (0.000001, "0.000001"),
            (-2.25, "-2.25"),
            (1.2345e-9, "1.2345e-9"),
        ] {
            assert_eq!(number(value), text);
        }
    }

    #[test]
    fn uri_decoding_keeps_reserved_escapes_and_rejects_malformed() {
        assert_eq!(decode_uri("a%20b%2Fc").as_deref(), Some("a b%2Fc"));
        assert_eq!(decode_uri_component("a%20b%2Fc").as_deref(), Some("a b/c"));
        assert_eq!(decode_uri("%C3%A9").as_deref(), Some("é"));
        assert_eq!(decode_uri("%zz"), None);
        assert_eq!(decode_uri("%C3"), None);
        assert_eq!(decode_uri("%"), None);
        assert_eq!(encode_uri_component("a b[]|é"), "a%20b%5B%5D%7C%C3%A9");
    }

    #[test]
    fn search_params_follow_url_search_params() {
        assert_eq!(search_param("cfi=a+b&cfi=c", "cfi").as_deref(), Some("a b"));
        assert_eq!(search_param("x=%5B%zz", "x").as_deref(), Some("[%zz"));
        assert_eq!(search_param("?x=1", "x").as_deref(), Some("1"));
        assert_eq!(search_param("x", "x").as_deref(), Some(""));
        assert_eq!(search_param("y=1", "x"), None);
    }

    #[test]
    fn parse_float_takes_the_longest_prefix() {
        assert_eq!(parse_float("1.2.3"), 1.2);
        assert!(parse_float(".").is_nan());
        assert_eq!(parse_float(".5"), 0.5);
        assert_eq!(parse_float("5."), 5.0);
        assert!(parse_float("").is_nan());
    }
}
