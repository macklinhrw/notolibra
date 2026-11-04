//! JSON as nbformat writes it: Python's `json.dumps(nb, sort_keys=True,
//! indent=1, ensure_ascii=False) + "\n"`.

use serde_json::Value;

/// `value` in nbformat's layout, with the final newline.
pub fn to_jupyter_json(value: &Value) -> String {
    let mut out = String::new();
    write(value, 0, &mut out);
    out.push('\n');
    out
}

fn indent(depth: usize, out: &mut String) {
    out.push('\n');
    for _ in 0..depth {
        out.push(' ');
    }
}

fn write(value: &Value, depth: usize, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&number(n)),
        Value::String(s) => string(s, out),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                indent(depth + 1, out);
                write(item, depth + 1, out);
            }
            indent(depth, out);
            out.push(']');
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            let mut keys: Vec<&String> = map.keys().collect();
            // Python sorts by code point; Rust's `str` order is the same (UTF-8 bytes).
            keys.sort();
            out.push('{');
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                indent(depth + 1, out);
                string(key, out);
                out.push_str(": ");
                write(&map[key.as_str()], depth + 1, out);
            }
            indent(depth, out);
            out.push('}');
        }
    }
}

/// Python's `repr` for floats where it differs from Rust's (`1e-05`,
/// `1e+16`, `1.0`); integers as they are.
fn number(n: &serde_json::Number) -> String {
    if let Some(f) = n.as_f64().filter(|_| n.is_f64()) {
        if f.is_finite() {
            let abs = f.abs();
            if abs != 0. && !(1e-4..1e16).contains(&abs) {
                // Exponent form, as Python: mantissa digits, then e±XX.
                let s = format!("{f:e}");
                let (mantissa, exponent) = s.split_once('e').unwrap_or((&s, "0"));
                let exponent: i32 = exponent.parse().unwrap_or(0);
                return format!("{mantissa}e{}{:02}", if exponent < 0 { '-' } else { '+' }, exponent.abs());
            }
            let s = format!("{f}");
            return if s.contains('.') { s } else { format!("{s}.0") };
        }
    }
    n.to_string()
}

/// A JSON string as Python's `json` escapes it with `ensure_ascii=False`.
fn string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}
