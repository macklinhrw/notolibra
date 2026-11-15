//! Frontmatter and its properties, from `src/notes/frontmatter.ts`:
//! `inspectFrontmatter`, `updateProperty` and `addProperty`.
//!
//! The YAML is read by [`crate::yaml`], a port of the `yaml` package's
//! `parseDocument` that the TypeScript calls. Edits replace only a value's
//! source range, so unrelated YAML and the body stay byte for byte, and
//! produce exactly the TypeScript's text (`JSON.stringify` quoting).

use crate::text::{is_js_line_terminator, js_trim, utf16_len};
use crate::yaml::{self, Kind, Node, Style, Value};

/// The TypeScript's limit, in UTF-16 code units.
pub const MAX_FRONTMATTER: usize = 100_000;

/// `PropertyKind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PropertyKind {
    Text,
    Date,
    Number,
    Checkbox,
    List,
    /// Anything Properties can't edit (maps, anchors, tags, mixed lists):
    /// "Edit in source".
    Unsupported,
}

impl PropertyKind {
    pub fn name(self) -> &'static str {
        match self {
            PropertyKind::Text => "text",
            PropertyKind::Date => "date",
            PropertyKind::Number => "number",
            PropertyKind::Checkbox => "checkbox",
            PropertyKind::List => "list",
            PropertyKind::Unsupported => "unsupported",
        }
    }
}

/// `PropertyValue`: `string | number | boolean | null | string[]`.
#[derive(Clone, Debug, PartialEq)]
pub enum PropertyValue {
    Text(String),
    Number(f64),
    Bool(bool),
    Null,
    List(Vec<String>),
}

impl PropertyValue {
    /// `JSON.stringify(value)`.
    pub fn to_json(&self) -> String {
        match self {
            PropertyValue::Text(text) => json_string(text),
            PropertyValue::Number(number) => js_number(*number),
            PropertyValue::Bool(value) => value.to_string(),
            PropertyValue::Null => "null".to_owned(),
            PropertyValue::List(items) => {
                format!("[{}]", items.iter().map(|item| json_string(item)).collect::<Vec<_>>().join(","))
            }
        }
    }

    /// `String(value)` for the scalar kinds, as the inputs show them; empty
    /// for null.
    pub fn display(&self) -> String {
        match self {
            PropertyValue::Text(text) => text.clone(),
            PropertyValue::Number(number) => js_number(*number),
            PropertyValue::Bool(value) => value.to_string(),
            PropertyValue::Null => String::new(),
            PropertyValue::List(items) => items.join(","),
        }
    }

    /// `value === null || value === ''`.
    pub fn is_empty(&self) -> bool {
        match self {
            PropertyValue::Null => true,
            PropertyValue::Text(text) => text.is_empty(),
            _ => false,
        }
    }
}

/// `Property`.
#[derive(Clone, Debug, PartialEq)]
pub struct Property {
    pub name: String,
    pub kind: PropertyKind,
    pub value: PropertyValue,
    /// The value's source range in the note.
    pub from: usize,
    pub to: usize,
    pub raw: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Frontmatter {
    /// The note doesn't start with `---`.
    None,
    /// The header can't be read; the editor shows it as source.
    Invalid { message: &'static str },
    Valid {
        properties: Vec<Property>,
        /// Start of the YAML, after the opening line.
        yaml_start: usize,
        /// Start of the closing `---` line.
        yaml_end: usize,
        /// Start of the body, after the closing line.
        body_start: usize,
        /// The opening line's line ending, `"\n"` or `"\r\n"`.
        eol: &'static str,
        /// The YAML isn't a flow map (`{a: 1}`), so lines can be added.
        can_add: bool,
    },
}

impl Frontmatter {
    pub fn is_valid(&self) -> bool {
        matches!(self, Frontmatter::Valid { .. })
    }

    pub fn body_start(&self) -> Option<usize> {
        match self {
            Frontmatter::Valid { body_start, .. } => Some(*body_start),
            _ => None,
        }
    }

    pub fn properties(&self) -> &[Property] {
        match self {
            Frontmatter::Valid { properties, .. } => properties,
            _ => &[],
        }
    }

    pub fn can_add(&self) -> bool {
        match self {
            Frontmatter::Valid { can_add, .. } => *can_add,
            Frontmatter::None => true,
            Frontmatter::Invalid { .. } => false,
        }
    }
}

const NEEDS_SOURCE: &str = "These properties need to be edited in source mode. The original YAML is preserved.";
const NEEDS_ATTENTION: &str = "These properties need attention in source mode. The original YAML is preserved.";
const NAMES_NEED_SOURCE: &str = "These property names need to be edited in source mode. The original YAML is preserved.";

/// `inspectFrontmatter(content)`.
///
/// - Opening: `/^﻿?---[ \t]*\r?\n/`.
/// - Closing: the first `/^---[ \t]*(?:\r?\n|$)/m` after it. With the `m`
///   flag, `^` and `$` also match at `\r`, U+2028 and U+2029; this is kept,
///   so `---` before a lone `\r` closes without consuming it.
pub fn inspect_frontmatter(content: &str) -> Frontmatter {
    let Some(yaml_start) = opening(content) else {
        return Frontmatter::None;
    };
    let eol = if content[..yaml_start].ends_with("\r\n") { "\r\n" } else { "\n" };
    let rest = &content[yaml_start..];
    let Some((index, length)) = closing(rest) else {
        return Frontmatter::Invalid { message: "Frontmatter has no closing --- line. Edit the YAML in source mode." };
    };
    let yaml_end = yaml_start + index;
    let body_start = yaml_end + length;
    let yaml = &content[yaml_start..yaml_end];
    if yaml.len() > MAX_FRONTMATTER && utf16_len(yaml) > MAX_FRONTMATTER {
        return Frontmatter::Invalid { message: "This frontmatter is too large for Properties. Edit it in source mode." };
    }
    let doc = yaml::parse_document(yaml);
    if doc.threw {
        return Frontmatter::Invalid { message: NEEDS_SOURCE };
    }
    let is_map = matches!(doc.contents, Some(Node { kind: Kind::Map { .. }, .. }));
    if doc.problems || (doc.contents.is_some() && !is_map) {
        return Frontmatter::Invalid { message: NEEDS_ATTENTION };
    }
    let mut properties = Vec::new();
    let mut can_add = true;
    if let Some(Node { kind: Kind::Map { flow, items }, .. }) = &doc.contents {
        can_add = !flow;
        for pair in items {
            let Kind::Scalar { value: Value::Str(name), .. } = &pair.key.kind else {
                return Frontmatter::Invalid { message: NAMES_NEED_SOURCE };
            };
            let Some(node) = &pair.value else {
                return Frontmatter::Invalid { message: NEEDS_SOURCE };
            };
            let (kind, value) = property_kind(name, node);
            let [from, to, _] = node.range;
            properties.push(Property {
                name: name.clone(),
                kind,
                value,
                from: yaml_start + from,
                to: yaml_start + to,
                raw: yaml[from..to].to_owned(),
            });
        }
    }
    Frontmatter::Valid { properties, yaml_start, yaml_end, body_start, eol, can_add }
}

/// A value node's kind and value, as `parseFrontmatter` classifies them.
fn property_kind(name: &str, node: &Node) -> (PropertyKind, PropertyValue) {
    let plain = node.anchor.as_deref().is_none_or(str::is_empty) && node.tag.is_none();
    match &node.kind {
        Kind::Scalar { value, style }
            if plain && !(matches!(style, Style::BlockFolded | Style::BlockLiteral) && !node.comment.is_empty()) =>
        {
            let (mut kind, mut result) = match value {
                Value::Str(text) => {
                    (if is_date(text) { PropertyKind::Date } else { PropertyKind::Text }, PropertyValue::Text(text.clone()))
                }
                Value::Bool(value) => (PropertyKind::Checkbox, PropertyValue::Bool(*value)),
                Value::Num(number) if number.is_finite() && (number.fract() != 0. || number.abs() <= 9_007_199_254_740_991.) => {
                    (PropertyKind::Number, PropertyValue::Number(*number))
                }
                Value::Null => (PropertyKind::Text, PropertyValue::Null),
                _ => (PropertyKind::Unsupported, PropertyValue::Null),
            };
            // Quirk kept: an unsupported number under `tags` or `aliases`
            // (still `null` here) becomes an empty list.
            if (name == "tags" || name == "aliases") && matches!(result, PropertyValue::Null | PropertyValue::Text(_)) {
                kind = PropertyKind::List;
                result = match result {
                    PropertyValue::Text(text) => PropertyValue::List(vec![text]),
                    _ => PropertyValue::List(Vec::new()),
                };
            }
            (kind, result)
        }
        Kind::Seq { items } if plain && node.comment.is_empty() => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                match &item.kind {
                    Kind::Scalar { value: Value::Str(text), .. }
                        if item.anchor.as_deref().is_none_or(str::is_empty)
                            && item.tag.is_none()
                            && item.comment.is_empty()
                            && item.comment_before.is_empty() =>
                    {
                        values.push(text.clone())
                    }
                    _ => return (PropertyKind::Unsupported, PropertyValue::Null),
                }
            }
            (PropertyKind::List, PropertyValue::List(values))
        }
        _ => (PropertyKind::Unsupported, PropertyValue::Null),
    }
}

/// `/^\d{4}-\d{2}-\d{2}$/` and a real calendar day (`Date.parse` and
/// `toISOString` round-trip it).
pub fn is_date(text: &str) -> bool {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let digits = |s: &[u8]| s.iter().all(u8::is_ascii_digit);
    if !digits(&b[..4]) || !digits(&b[5..7]) || !digits(&b[8..]) {
        return false;
    }
    let year: u32 = text[..4].parse().unwrap_or(0);
    let month: u32 = text[5..7].parse().unwrap_or(0);
    let day: u32 = text[8..].parse().unwrap_or(0);
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&day)
}

fn opening(content: &str) -> Option<usize> {
    let bom = if content.starts_with('\u{FEFF}') { '\u{FEFF}'.len_utf8() } else { 0 };
    let rest = content[bom..].strip_prefix("---")?;
    let spaces = rest.len() - rest.trim_start_matches([' ', '\t']).len();
    let rest = &rest[spaces..];
    let newline = if rest.starts_with("\r\n") {
        2
    } else if rest.starts_with('\n') {
        1
    } else {
        return None;
    };
    Some(bom + 3 + spaces + newline)
}

/// The first closing line in `rest`: `(index, match length)`.
fn closing(rest: &str) -> Option<(usize, usize)> {
    let mut line = 0;
    loop {
        if let Some(after) = rest[line..].strip_prefix("---") {
            let spaces = after.len() - after.trim_start_matches([' ', '\t']).len();
            let tail = &after[spaces..];
            let length = 3 + spaces;
            if tail.starts_with("\r\n") {
                return Some((line, length + 2));
            }
            if tail.starts_with('\n') {
                return Some((line, length + 1));
            }
            if tail.chars().next().is_none_or(is_js_line_terminator) {
                return Some((line, length));
            }
        }
        // Advance to just after the next line terminator.
        let (offset, c) = rest[line..].char_indices().find(|&(_, c)| is_js_line_terminator(c))?;
        line += offset + c.len_utf8();
    }
}

/// `updateProperty(content, name, value)`: replaces just the value's
/// range. Errors are the TypeScript's messages.
pub fn update_property(content: &str, name: &str, value: &PropertyValue) -> Result<String, &'static str> {
    let frontmatter = inspect_frontmatter(content);
    let Frontmatter::Valid { properties, eol, .. } = &frontmatter else {
        return Err("Edit these properties in source mode.");
    };
    let Some(property) = properties.iter().find(|property| property.name == name) else {
        return Err("Edit this property in source mode.");
    };
    if property.kind == PropertyKind::Unsupported {
        return Err("Edit this property in source mode.");
    }
    if let PropertyValue::Number(number) = value
        && !number.is_finite()
    {
        return Err("Enter a finite number.");
    }
    let mut from = property.from;
    let mut replacement = value.to_json();
    let line_start = content[..property.from].rfind('\n').map_or(0, |i| i + 1);
    let indent = &content[line_start..property.from];
    let colon = content[..property.from].rfind(':');
    let blank = |s: &str| s.bytes().all(|c| c == b' ' || c == b'\t');
    // The value begins a line of its own, below its key (`related:` then
    // `- "[[a]]"`).
    let below = blank(indent)
        && colon.is_some_and(|colon| {
            let between = &content[colon + 1..property.from];
            let (head, tail) = match between.find('\n') {
                Some(i) => (&between[..i], &between[i + 1..]),
                None => return false,
            };
            let head = head.strip_suffix('\r').unwrap_or(head);
            blank(head) && blank(tail)
        });
    let list_items = match value {
        PropertyValue::List(items) if !items.is_empty() => Some(items),
        _ => None,
    };
    let raw_is_block_list = property.raw.starts_with('-') && property.raw[1..].chars().next().is_none_or(|c| c == ' ' || c == '\t');
    if below && list_items.is_some() && raw_is_block_list {
        // A block list stays a block list, items aligned with its first one
        // (Obsidian's own style).
        replacement = list_items
            .unwrap()
            .iter()
            .enumerate()
            .map(|(index, item)| format!("{}- {}", if index > 0 { indent } else { "" }, json_string(item)))
            .collect::<Vec<_>>()
            .join(eol);
    } else if below && {
        let colon = colon.unwrap();
        let key_line = content[..colon].rfind('\n').map_or(0, |i| i + 1);
        let key = &content[key_line..colon];
        indent.len() <= key.len() - key.trim_start_matches([' ', '\t']).len()
    } {
        // A one-line value can't start a line at its key's indent; it moves
        // up beside the key.
        from = colon.unwrap() + 1;
        replacement = format!(" {replacement}");
    } else if content.as_bytes().get(from.wrapping_sub(1)) == Some(&b':') {
        replacement = format!(" {replacement}");
    }
    // Block scalar and sequence ranges may include their terminal newline.
    if property.raw.ends_with('\n') {
        replacement.push_str(eol);
    }
    let next = format!("{}{}{}", &content[..from], replacement, &content[property.to..]);
    if !inspect_frontmatter(&next).is_valid() {
        return Err("This property needs to be edited in source mode.");
    }
    Ok(next)
}

/// `addProperty(content, name, value)`: a `"name": value` line at the end
/// of the header, or a new header when there is none.
pub fn add_property(content: &str, name: &str, value: &PropertyValue) -> Result<String, &'static str> {
    let clean = js_trim(name);
    if clean.is_empty() || clean.chars().any(|c| c < '\u{20}') {
        return Err("Enter a property name on one line.");
    }
    let frontmatter = inspect_frontmatter(content);
    match &frontmatter {
        Frontmatter::Invalid { .. } => return Err("Add properties to this YAML in source mode."),
        Frontmatter::Valid { can_add: false, .. } => return Err("Add properties to this YAML in source mode."),
        Frontmatter::Valid { properties, .. } if properties.iter().any(|property| property.name == clean) => {
            return Err("A property with this name already exists.");
        }
        _ => {}
    }
    let eol = match &frontmatter {
        Frontmatter::Valid { eol, .. } => eol,
        _ if content.contains("\r\n") => "\r\n",
        _ => "\n",
    };
    let line = format!("{}: {}{eol}", json_string(clean), value.to_json());
    Ok(match frontmatter {
        Frontmatter::Valid { yaml_end, .. } => format!("{}{line}{}", &content[..yaml_end], &content[yaml_end..]),
        _ => {
            let (bom, body) = match content.strip_prefix('\u{FEFF}') {
                Some(body) => ("\u{FEFF}", body),
                None => ("", content),
            };
            format!("{bom}---{eol}{line}---{eol}{eol}{body}")
        }
    })
}

/// `JSON.stringify(text)`.
pub fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < '\u{20}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `String(number)` (`Number.prototype.toString`), for finite numbers:
/// the shortest round-trip digits, in exponent form from 1e21 and below
/// 1e-6.
pub fn js_number(number: f64) -> String {
    if number.is_nan() {
        return "NaN".to_owned();
    }
    if number.is_infinite() {
        return if number > 0. { "Infinity" } else { "-Infinity" }.to_owned();
    }
    if number == 0. {
        return "0".to_owned();
    }
    // Rust's `{:e}` gives the shortest round-trip digits: `d.ddde±x`.
    let formatted = format!("{:e}", number.abs());
    let (mantissa, exponent) = formatted.split_once('e').unwrap();
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let exponent: i32 = exponent.parse().unwrap();
    let k = digits.len() as i32;
    let n = exponent + 1;
    let sign = if number < 0. { "-" } else { "" };
    let body = if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let e = n - 1;
        let e = if e >= 0 { format!("+{e}") } else { e.to_string() };
        if k == 1 { format!("{digits}e{e}") } else { format!("{}.{}e{e}", &digits[..1], &digits[1..]) }
    };
    format!("{sign}{body}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid(content: &str) -> (Vec<Property>, usize) {
        match inspect_frontmatter(content) {
            Frontmatter::Valid { properties, body_start, .. } => (properties, body_start),
            other => panic!("{other:?}"),
        }
    }

    fn text(s: &str) -> PropertyValue {
        PropertyValue::Text(s.to_owned())
    }

    fn list(items: &[&str]) -> PropertyValue {
        PropertyValue::List(items.iter().map(|s| s.to_string()).collect())
    }

    // tests/frontmatter.test.ts

    #[test]
    fn recognizes_common_obsidian_types_and_separates_the_exact_body() {
        let content =
            "---\ntype: lesson\ndate: 2026-09-17\ntags: [notes, notes/learning]\naliases:\nrating: 3\nfinished: false\n---\n\n# Body\n";
        let (properties, body_start) = valid(content);
        let kinds: Vec<_> = properties.iter().map(|p| p.kind).collect();
        use PropertyKind::*;
        assert_eq!(kinds, [Text, Date, List, List, Number, Checkbox]);
        assert_eq!(&content[body_start..], "\n# Body\n");
    }

    #[test]
    fn patches_one_value_preserving_comments_quotes_crlf_and_body() {
        let before = "---\r\n# Keep this comment\r\ntype: lesson # Keep this too\r\nuntouched: 'yes'\r\n---\r\n\r\n# Body\r\n[[Link]]\r\n";
        assert_eq!(update_property(before, "type", &text("journal")).unwrap(), before.replace("type: lesson", "type: \"journal\""));
    }

    #[test]
    fn handles_empty_values_and_block_lists_without_swallowing_the_next_property() {
        let before = "---\naliases:\ntags:\n  - first\n  - second\nnext: untouched\n---\nBody";
        let after = update_property(&update_property(before, "aliases", &list(&["An alias"])).unwrap(), "tags", &list(&["third"])).unwrap();
        let (properties, _) = valid(&after);
        let values: Vec<_> = properties.iter().map(|p| p.value.clone()).collect();
        assert_eq!(values, [list(&["An alias"]), list(&["third"]), text("untouched")]);
        assert!(after.contains("next: untouched\n---\nBody"));
    }

    #[test]
    fn safely_saves_unfinished_and_completed_reference_strings_in_the_final_list_property() {
        for value in ["related: [\"[[Before]]\"]\n", "related:\n  - \"[[Before]]\"\n", "related: []\n"] {
            let mut content = format!("---\n{value}---\n\nBody");
            for items in [&[][..], &["["], &["[["], &["[[Connected note]]"], &["[[Connected note]]", "#science"]] {
                content = update_property(&content, "related", &list(items)).unwrap();
                let (properties, _) = valid(&content);
                assert_eq!(properties[0].value, list(items));
                assert!(content.ends_with("---\n\nBody"));
            }
        }
    }

    #[test]
    fn edits_a_block_list_that_starts_at_the_left_edge_keeping_it_a_block_list() {
        let before = "---\ndate: \"2026-09-30\"\ntags:\n  [\"unique-note\",\"coding-interviews\",\"interview-prep\"]\naliases: []\nrelated: \n- \"[[2026-09-30]]\"\n\n---\n# Body\n";
        let mut content = update_property(before, "related", &list(&["[[2026-09-30]]", "[[Other note]]"])).unwrap();
        assert_eq!(content, before.replace("- \"[[2026-09-30]]\"\n", "- \"[[2026-09-30]]\"\n- \"[[Other note]]\"\n"));
        content = update_property(&content, "tags", &list(&["unique-note", "interview-prep"])).unwrap();
        assert!(content.contains("tags:\n  [\"unique-note\",\"interview-prep\"]\n"));
        content = update_property(&content, "related", &list(&[])).unwrap();
        assert!(content.contains("related: []\n"));
        content = update_property(&content, "related", &list(&["[[Back]]"])).unwrap();
        let (properties, _) = valid(&content);
        let values: Vec<_> = properties.iter().map(|p| p.value.clone()).collect();
        assert_eq!(values, [text("2026-09-30"), list(&["unique-note", "interview-prep"]), list(&[]), list(&["[[Back]]"])]);
        assert!(content.ends_with("---\n# Body\n"));
        // Indented block lists keep their indent.
        assert_eq!(
            update_property("---\nrelated:\n  - \"[[A]]\"\nnext: x\n---\n", "related", &list(&["[[A]]", "[[B]]"])).unwrap(),
            "---\nrelated:\n  - \"[[A]]\"\n  - \"[[B]]\"\nnext: x\n---\n"
        );
    }

    #[test]
    fn adds_safely_quoted_names_and_preserves_the_original_header_and_body() {
        let before = "---\n# Comment\ntitle: Original\n---\nBody";
        assert_eq!(add_property(before, "a: b", &text("true")).unwrap(), "---\n# Comment\ntitle: Original\n\"a: b\": \"true\"\n---\nBody");
        assert_eq!(add_property(before, "title", &text("new")), Err("A property with this name already exists."));
        assert_eq!(add_property("Body\r\n", "tags", &list(&[])).unwrap(), "---\r\n\"tags\": []\r\n---\r\n\r\nBody\r\n");
    }

    #[test]
    fn never_flattens_complex_yaml_or_resolves_anchors_and_preserves_invalid_source() {
        let before = "---\nconfig: { one: 1 }\nbase: &base item\nref: *base\ntags:\n  - one # preserve comment\n---\nBody";
        let (properties, _) = valid(before);
        assert!(properties.iter().all(|p| p.kind == PropertyKind::Unsupported), "{properties:?}");
        assert!(update_property(before, "base", &text("changed")).unwrap_err().contains("source"));
        for content in ["---\na: [oops\n---\nBody", "---\na: 1\na: 2\n---\nBody", "---\na: 1"] {
            assert!(matches!(inspect_frontmatter(content), Frontmatter::Invalid { .. }), "{content:?}");
            assert!(add_property(content, "x", &text("")).is_err());
        }
        assert_eq!(inspect_frontmatter("# Body\n\n---\n"), Frontmatter::None);
    }

    #[test]
    fn refreshes_inspection_after_header_body_and_line_ending_changes() {
        let before = "---\ntags: [one]\n---\nOld body";
        inspect_frontmatter(before);
        let after = update_property(before, "tags", &list(&["two"])).unwrap().replace("Old body", "New body").replace('\n', "\r\n");
        let (properties, body_start) = valid(&after);
        assert_eq!(properties[0].value, list(&["two"]));
        assert_eq!(&after[body_start..], "New body");
        assert!(matches!(inspect_frontmatter("---\ntags: [broken"), Frontmatter::Invalid { .. }));
        assert_eq!(inspect_frontmatter("# Plain note"), Frontmatter::None);
    }

    #[test]
    fn numbers_print_as_javascript_does() {
        for (n, s) in [
            (3., "3"),
            (-0.5, "-0.5"),
            (1e21, "1e+21"),
            (1e20, "100000000000000000000"),
            (1.5e-7, "1.5e-7"),
            (0.000001, "0.000001"),
            (123.456, "123.456"),
            (0.1 + 0.2, "0.30000000000000004"),
        ] {
            assert_eq!(js_number(n), s);
        }
        assert_eq!(json_string("a\"b\\\n\u{1}"), "\"a\\\"b\\\\\\n\\u0001\"");
    }

    #[test]
    fn dates_are_real_calendar_days() {
        assert!(is_date("2026-02-28"));
        assert!(is_date("2024-02-29"));
        assert!(!is_date("2026-02-29"));
        assert!(!is_date("2026-13-01"));
        assert!(!is_date("2026-1-01"));
    }
}
