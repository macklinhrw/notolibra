//! Reading and writing the notes' properties (`note_model::frontmatter`,
//! as the Properties panel does: edits replace only a value's range).

use chrono::{DateTime, SecondsFormat, Utc};
use note_model::frontmatter::{Frontmatter, PropertyValue, add_property, inspect_frontmatter, update_property};
use std::collections::HashMap;

/// A note's properties by name, with each value's source.
#[derive(Clone, Debug, Default)]
pub struct Props(HashMap<String, PropertyValue>, HashMap<String, String>);

impl Props {
    pub fn read(content: &str) -> Props {
        let properties = inspect_frontmatter(content);
        let properties = properties.properties();
        Props(
            properties.iter().map(|p| (p.name.clone(), p.value.clone())).collect(),
            properties.iter().map(|p| (p.name.clone(), p.raw.clone())).collect(),
        )
    }

    /// A list of objects, as `content:` and `grading:` are written: a YAML
    /// block sequence of maps (`- kind: video` then `  source: …`), or
    /// flow maps (`[{kind: video, source: "…"}]`). Each object is its keys
    /// (lowercased) and plain values, comments and quotes taken off. A
    /// single map counts as a list of one.
    pub fn objects(&self, name: &str) -> Vec<Vec<(String, String)>> {
        self.1.get(name).map(|raw| objects(raw)).unwrap_or_default()
    }

    /// Whether the note has the property at all (any value, `{}` too).
    pub fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    pub fn bool(&self, name: &str) -> Option<bool> {
        match self.0.get(name)? {
            PropertyValue::Bool(value) => Some(*value),
            PropertyValue::Text(text) => match text.trim().to_lowercase().as_str() {
                "true" | "yes" => Some(true),
                "false" | "no" => Some(false),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        match self.0.get(name)? {
            PropertyValue::Text(text) if !text.trim().is_empty() => Some(text.trim()),
            _ => None,
        }
    }

    pub fn number(&self, name: &str) -> Option<f64> {
        match self.0.get(name)? {
            PropertyValue::Number(number) if number.is_finite() => Some(*number),
            PropertyValue::Text(text) => text.trim().parse().ok().filter(|n: &f64| n.is_finite()),
            _ => None,
        }
    }

    /// A list, or a single text value as a list of one.
    pub fn list(&self, name: &str) -> Vec<String> {
        match self.0.get(name) {
            Some(PropertyValue::List(items)) => items.iter().map(|i| i.trim().to_owned()).filter(|i| !i.is_empty()).collect(),
            Some(PropertyValue::Text(text)) if !text.trim().is_empty() => vec![text.trim().to_owned()],
            _ => Vec::new(),
        }
    }

    pub fn time(&self, name: &str) -> Option<DateTime<Utc>> {
        DateTime::parse_from_rfc3339(self.text(name)?).ok().map(|t| t.with_timezone(&Utc))
    }
}

/// A time as the notes keep it: RFC 3339 in UTC, to the second.
pub fn time_value(time: DateTime<Utc>) -> PropertyValue {
    PropertyValue::Text(time.to_rfc3339_opts(SecondsFormat::Secs, true))
}

/// Sets each property, replacing its value or adding it at the header's end.
pub fn set(content: &str, changes: &[(&str, PropertyValue)]) -> Result<String, String> {
    let mut next = content.to_owned();
    for (name, value) in changes {
        let exists =
            matches!(inspect_frontmatter(&next), Frontmatter::Valid { ref properties, .. } if properties.iter().any(|p| p.name == *name));
        next = if exists { update_property(&next, name, value) } else { add_property(&next, name, value) }
            .map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(next)
}

/// Sets a property to a YAML block written as is (`yaml`, the value's
/// lines after `name:`, each indented), replacing its value or adding it at
/// the header's end. For values `PropertyValue` can't hold: lists of
/// objects ([`object_list`]).
pub fn set_raw(content: &str, name: &str, yaml: &str) -> Result<String, String> {
    let frontmatter = inspect_frontmatter(content);
    let Frontmatter::Valid { properties, yaml_start, yaml_end, eol, .. } = &frontmatter else {
        // No header yet: make one with a placeholder, then set it.
        let with = set(content, &[(name, PropertyValue::Null)])?;
        return if inspect_frontmatter(&with).is_valid() {
            set_raw(&with, name, yaml)
        } else {
            Err(format!("{name}: the note's properties can't be read"))
        };
    };
    let block = format!("{name}:{}", yaml.trim_end().replace('\n', eol));
    let block = if yaml.trim().is_empty() { format!("{name}: []") } else { block };
    match properties.iter().find(|p| p.name == name) {
        Some(property) => {
            // From the key's line to the end of its value's last line.
            let header = &content[*yaml_start..*yaml_end];
            let key_at = header
                .match_indices(&format!("{name}:"))
                .map(|(i, _)| yaml_start + i)
                .filter(|&i| i == *yaml_start || content.as_bytes()[i - 1] == b'\n')
                .filter(|&i| i <= property.from)
                .last();
            let Some(start) = key_at else { return Err(format!("{name}: couldn't find its line")) };
            let mut end = property.to.clamp(start, *yaml_end);
            while end > start && content.as_bytes()[end - 1].is_ascii_whitespace() {
                end -= 1;
            }
            let end = content[end..*yaml_end].find('\n').map_or(*yaml_end, |n| end + n);
            Ok(format!("{}{block}{}", &content[..start], &content[end..]))
        }
        None => {
            let mut out = content[..*yaml_end].to_owned();
            if !out.ends_with('\n') {
                out.push_str(eol);
            }
            Ok(format!("{out}{block}{eol}{}", &content[*yaml_end..]))
        }
    }
}

/// A list of objects as a YAML block for [`set_raw`]: each object's keys in
/// order, values quoted as JSON strings unless they are numbers or
/// booleans; empty values left out.
pub fn object_list(items: &[Vec<(&str, String)>]) -> String {
    let mut out = String::new();
    for item in items {
        let mut first = true;
        for (key, value) in item.iter().filter(|(_, v)| !v.trim().is_empty()) {
            let value = value.trim();
            let plain = value.parse::<f64>().is_ok_and(f64::is_finite) || matches!(value, "true" | "false");
            let value = if plain { value.to_owned() } else { note_model::frontmatter::json_string(value) };
            out.push_str(&format!("\n  {} {key}: {value}", if first { "-" } else { " " }));
            first = false;
        }
    }
    out
}

/// A raw YAML value's objects ([`Props::objects`]): a card's multi-line
/// property (`senses:`) is read the same way.
pub fn objects(raw: &str) -> Vec<Vec<(String, String)>> {
    let raw = raw.trim();
    if raw.starts_with('[') || raw.starts_with('{') {
        return flow_objects(raw);
    }
    let mut out: Vec<Vec<(String, String)>> = Vec::new();
    let indent = |line: &str| line.len() - line.trim_start().len();
    let is_item = |line: &str| line.trim_start().starts_with("- ") || line.trim() == "-";
    // The value's source starts at its first item, its indent cut off: the
    // items' indent is the other items'.
    let item_indent = raw.lines().skip(1).filter(|l| is_item(l)).map(indent).min().unwrap_or(0);
    for (n, line) in raw.lines().enumerate() {
        let text = line.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let rest = match text.strip_prefix("- ").or_else(|| (text == "-").then_some("")) {
            Some(rest) if n == 0 || indent(line) <= item_indent => {
                out.push(Vec::new());
                rest
            }
            _ => text,
        };
        if out.is_empty() {
            // A single map, not a list.
            out.push(Vec::new());
        }
        if rest.trim_start().starts_with('{') {
            if let Some(object) = flow_objects(rest).pop() {
                out.last_mut().unwrap().extend(object);
            }
            continue;
        }
        if let Some((key, value)) = rest.split_once(':') {
            let key = key.trim().trim_matches('"').to_lowercase();
            if !key.is_empty() {
                out.last_mut().unwrap().push((key, scalar(value)));
            }
        }
    }
    out.retain(|o| !o.is_empty());
    out
}

/// Flow maps: `{a: 1, b: "x, y"}` or a list of them.
fn flow_objects(raw: &str) -> Vec<Vec<(String, String)>> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut start = None;
    let mut quote: Option<char> = None;
    for (i, c) in raw.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '{') => {
                depth += 1;
                start = Some(i + 1);
            }
            (None, '}') if depth > 0 => {
                depth -= 1;
                if let Some(s) = start.take() {
                    out.push(
                        split_flow(&raw[s..i])
                            .into_iter()
                            .filter_map(|pair| pair.split_once(':').map(|(k, v)| (k.trim().trim_matches('"').to_lowercase(), scalar(v))))
                            .collect(),
                    );
                }
            }
            _ => {}
        }
    }
    out
}

/// A flow map's pairs, split at commas outside quotes and brackets
/// (`back: [reading, meaning]` is one pair).
fn split_flow(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut depth = 0usize;
    for c in text.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => {
                quote = None;
                current.push(c);
            }
            (None, '"' | '\'') => {
                quote = Some(c);
                current.push(c);
            }
            (None, '[' | '{') => {
                depth += 1;
                current.push(c);
            }
            (None, ']' | '}') => {
                depth = depth.saturating_sub(1);
                current.push(c);
            }
            (None, ',') if depth == 0 => parts.push(std::mem::take(&mut current)),
            _ => current.push(c),
        }
    }
    parts.push(current);
    parts.into_iter().filter(|p| !p.trim().is_empty()).collect()
}

/// A plain YAML scalar's text: a comment (` #` outside quotes) and quotes
/// taken off, JSON escapes read.
fn scalar(value: &str) -> String {
    let value = value.trim();
    if value.starts_with('"') {
        // A JSON string, then maybe a comment.
        let mut escaped = false;
        for (i, c) in value.char_indices().skip(1) {
            match c {
                '\\' if !escaped => escaped = true,
                '"' if !escaped => return unescape(&value[1..i]),
                _ => escaped = false,
            }
        }
        return value.trim_matches('"').to_owned();
    }
    if let Some(rest) = value.strip_prefix('\'') {
        return rest.split_once('\'').map_or(rest, |(inner, _)| inner).replace("''", "'");
    }
    let cut = value.find(" #").unwrap_or(value.len());
    let value = value[..cut].trim();
    if value == "null" || value == "~" { String::new() } else { value.to_owned() }
}

fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                if let Some(c) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    out.push(c);
                }
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// The note's body, after its properties.
pub fn body(content: &str) -> &str {
    match inspect_frontmatter(content).body_start() {
        Some(start) => &content[start..],
        None => content,
    }
}

/// The note a wiki link names: `[[Folder/Chain rule#x|alias]]` → `Chain rule`.
/// Plain text is taken as the name itself.
pub fn link_name(raw: &str) -> String {
    let inner = raw.trim().trim_start_matches('!').trim_start_matches("[[").trim_end_matches("]]");
    let target = inner.split('|').next().unwrap_or("").split('#').next().unwrap_or("");
    let name = target.rsplit('/').next().unwrap_or("").trim();
    name.strip_suffix(".md").unwrap_or(name).to_owned()
}

/// The file a wiki link points to, with its folders: `[[Teaching/Page.html|x]]` → `Teaching/Page.html`.
pub fn link_target(raw: &str) -> String {
    let inner = raw.trim().trim_start_matches('!').trim_start_matches("[[").trim_end_matches("]]");
    inner.split('|').next().unwrap_or("").split('#').next().unwrap_or("").trim().to_owned()
}

/// `[[name]]`.
pub fn link(name: &str) -> String {
    format!("[[{name}]]")
}

/// Whether two note names are the same note (Obsidian's links ignore case).
/// Compared a character at a time, without making lowercase copies (the
/// queue of an 11,000-atom course compared millions of names; November 5,
/// 2026); a capital sigma, whose lowercase depends on its place in a word,
/// is compared as `str::to_lowercase` makes it.
pub fn same_name(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    if a.contains('Σ') || b.contains('Σ') {
        return a.to_lowercase() == b.to_lowercase();
    }
    a.chars().flat_map(char::to_lowercase).eq(b.chars().flat_map(char::to_lowercase))
}

/// A title usable as a file name: no path or link characters, one line,
/// at most 80 characters.
pub fn file_title(text: &str) -> String {
    let line = text.lines().next().unwrap_or("");
    let cleaned: String = line.chars().map(|c| if "/\\:*?\"<>|#^[]".contains(c) { ' ' } else { c }).collect();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    let mut out = String::new();
    for word in words {
        if out.chars().count() + word.chars().count() + 1 > 80 {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out.trim_matches('.').trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_in_any_case_and_spacing() {
        assert!(same_name(" Chain rule ", "chain RULE"));
        assert!(same_name("Ünïcode Straße", "ünïcode straße"));
        assert!(same_name("使う も", "使う も"));
        assert!(!same_name("Chain rule", "Chain rules"));
        assert!(same_name("ΟΔΟΣ", "οδος") == ("ΟΔΟΣ".to_lowercase() == "οδος"));
    }

    #[test]
    fn reads_and_sets_properties() {
        let note = "---\ntype: memory-atom\nreps: 2\nrequires: [\"[[A]]\", \"[[Folder/B|b]]\"]\n---\n# Q\n";
        let props = Props::read(note);
        assert_eq!(props.text("type"), Some("memory-atom"));
        assert_eq!(props.number("reps"), Some(2.));
        assert_eq!(props.list("requires").iter().map(|r| link_name(r)).collect::<Vec<_>>(), ["A", "B"]);
        let at = DateTime::parse_from_rfc3339("2026-10-29T14:03:00Z").unwrap().with_timezone(&Utc);
        let next = set(note, &[("reps", PropertyValue::Number(3.)), ("due", time_value(at))]).unwrap();
        let props = Props::read(&next);
        assert_eq!(props.number("reps"), Some(3.));
        assert_eq!(props.time("due"), Some(at));
        assert!(next.ends_with("---\n# Q\n"), "{next}");
        // A note without properties gets a header.
        let bare = set("# Note\n", &[("type", PropertyValue::Text("lesson".into()))]).unwrap();
        assert_eq!(Props::read(&bare).text("type"), Some("lesson"));
    }

    #[test]
    fn a_flow_map_keeps_its_lists_whole() {
        let items = objects("\n  - { name: recognition, front: [word], back: [reading, meaning, pitch] }\n  - { name: x, kind: \"a, b\" }");
        assert_eq!(
            items[0],
            [
                ("name".to_owned(), "recognition".to_owned()),
                ("front".to_owned(), "[word]".to_owned()),
                ("back".to_owned(), "[reading, meaning, pitch]".to_owned())
            ]
        );
        assert_eq!(items[1][1].1, "a, b");
    }

    #[test]
    fn lists_of_objects_read_and_write() {
        let note = "---\ntype: skill-atom\ncontent:\n  - kind: video                  # a comment\n    source: \"https://youtu.be/x?t=1#a\"\n    range: \"01:48–32:17\"\n    minutes: 31\n  - kind: explainer\n    source: \"[[Trace shapes.html]]\"\nbloom: apply\n---\n# S\n";
        let props = Props::read(note);
        let content = props.objects("content");
        assert_eq!(content.len(), 2);
        assert_eq!(
            content[0],
            vec![
                ("kind".into(), "video".into()),
                ("source".into(), "https://youtu.be/x?t=1#a".into()),
                ("range".into(), "01:48–32:17".into()),
                ("minutes".into(), "31".into())
            ]
        );
        assert_eq!(props.text("bloom"), Some("apply"), "the properties after it still read");
        let flow = Props::read("---\ngrading: [{part: checks, weight: 0.8}, {part: memory, weight: 0.2, required: true}]\n---\n");
        assert_eq!(
            flow.objects("grading")[1],
            vec![("part".into(), "memory".into()), ("weight".into(), "0.2".into()), ("required".into(), "true".into())]
        );
        // Written back, replacing the old block; then added to a note without it.
        let block = object_list(&[vec![("kind", "reading".into()), ("source", "[[Book.pdf]]".into()), ("minutes", "20".into())]]);
        let next = set_raw(note, "content", &block).unwrap();
        assert_eq!(
            Props::read(&next).objects("content"),
            vec![vec![
                ("kind".to_owned(), "reading".to_owned()),
                ("source".into(), "[[Book.pdf]]".into()),
                ("minutes".into(), "20".into())
            ]]
        );
        assert_eq!(Props::read(&next).text("bloom"), Some("apply"));
        assert!(next.ends_with("---\n# S\n"), "{next}");
        let added = set_raw("---\ntype: lesson\n---\n# L\n", "grading", &block).unwrap();
        assert_eq!(Props::read(&added).objects("grading").len(), 1);
        assert_eq!(Props::read(&added).text("type"), Some("lesson"));
    }

    #[test]
    fn names_and_titles() {
        assert_eq!(link_name("[[Chain rule#Proof|the rule]]"), "Chain rule");
        assert_eq!(link_name("Chain rule"), "Chain rule");
        assert!(same_name("chain Rule", "Chain rule "));
        assert_eq!(file_title("Learn: calculus / derivatives?\nmore"), "Learn calculus derivatives");
    }
}
