//! Book titles and authors: `src/epub/book-names.ts` (`bookName`,
//! `localized`) and `contributors` (`src/epub/library.ts`).

use crate::js;
use serde_json::Value;

/// A title and author read from a filename.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BookName {
    pub title: String,
    pub author: String,
}

/// `noise`: `/^(?:[0-9a-f]{32}|\d{4}|anna[’']s archive|z-library|libgen(?:\.\w+)?)$/i`.
fn is_noise(part: &str) -> bool {
    let lower = part.to_ascii_lowercase();
    let hash = lower.len() == 32 && lower.bytes().all(|b| b.is_ascii_hexdigit());
    let year = part.len() == 4 && part.bytes().all(|b| b.is_ascii_digit());
    let libgen = lower == "libgen"
        || lower
            .strip_prefix("libgen.")
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
    hash || year || lower == "anna’s archive" || lower == "anna's archive" || lower == "z-library" || libgen
}

/// `/\b([A-Z])_/g → '$1.'`: a capital initial followed by `_` becomes `X.`.
fn initials(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::with_capacity(value.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let boundary = i == 0 || !word(chars[i - 1]);
        if c.is_ascii_uppercase() && boundary && chars.get(i + 1) == Some(&'_') {
            out.push(c);
            out.push('.');
            i += 2;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// `.replace(/\((?:translator|editor|ed\.?|trans\.?)\)/ig, '')`.
fn without_roles(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(open) = rest.find('(') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let matched = ["translator", "editor", "ed.", "ed", "trans.", "trans"].iter().find_map(|role| {
            let head = after.get(..role.len())?;
            (head.eq_ignore_ascii_case(role) && after[role.len()..].starts_with(')')).then_some(role.len() + 1)
        });
        match matched {
            Some(length) => rest = &after[length..],
            None => {
                out.push('(');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// `person(value)`: the first of several names, roles removed, and
/// "Tzu, Lao" as "Lao Tzu".
fn person(value: &str) -> String {
    let converted = initials(value);
    let mut first = converted.as_str();
    for separator in [";", "&", " and "] {
        if let Some(index) = first.find(separator) {
            first = &first[..index];
        }
    }
    let first = js::trim(&without_roles(first)).to_owned();
    let parts: Vec<&str> = first.split(',').map(js::trim).filter(|part| !part.is_empty()).collect();
    if parts.len() == 2 && !parts[0].contains(js::is_space) { format!("{} {}", parts[1], parts[0]) } else { first }
}

/// `/\s+--\s+/`: the shadow-library field separator.
fn split_fields(base: &str) -> Vec<String> {
    let chars: Vec<char> = base.chars().collect();
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut i = 0;
    while i < chars.len() {
        if js::is_space(chars[i]) {
            let mut j = i;
            while j < chars.len() && js::is_space(chars[j]) {
                j += 1;
            }
            if chars.get(j) == Some(&'-') && chars.get(j + 1) == Some(&'-') {
                let mut k = j + 2;
                let spaces = k;
                while k < chars.len() && js::is_space(chars[k]) {
                    k += 1;
                }
                if k > spaces {
                    fields.push(std::mem::take(&mut current));
                    i = k;
                    continue;
                }
            }
        }
        current.push(chars[i]);
        i += 1;
    }
    fields.push(current);
    fields
}

/// `bookName(path)`: a readable title and author from an EPUB filename,
/// including names such as "Title -- Last, First -- Year -- Publisher --
/// <md5> -- Source".
pub fn book_name(path: &str) -> BookName {
    let file = path.rsplit('/').next().unwrap_or(path);
    let base = if file.len() >= 5 && file[file.len() - 5..].eq_ignore_ascii_case(".epub") { &file[..file.len() - 5] } else { file };
    let segments: Vec<String> =
        split_fields(base).iter().map(|part| js::trim(part).to_owned()).filter(|part| !part.is_empty() && !is_noise(part)).collect();
    // Filenames can't contain ":"; these sources substitute "_".
    let title_source = segments.first().map(String::as_str).unwrap_or(base);
    let mut title = String::new();
    let chars: Vec<char> = title_source.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if *c == '_' && chars.get(i + 1).is_some_and(|next| js::is_space(*next)) {
            title.push(':');
        } else {
            title.push(*c);
        }
    }
    if title.ends_with('_') {
        title.pop();
    }
    let title = js::trim(&title).to_owned();
    let author = match segments.get(1) {
        Some(field) if segments.len() > 1 => {
            let mut author = person(field);
            if author.ends_with('_') {
                author.pop();
            }
            author
        }
        _ => String::new(),
    };
    BookName { title: if title.is_empty() { "Untitled book".into() } else { title }, author }
}

/// Whether a key is an array index, which JavaScript objects list first.
fn is_index(key: &str) -> bool {
    key == "0"
        || (!key.starts_with('0')
            && !key.is_empty()
            && key.len() <= 10
            && key.bytes().all(|b| b.is_ascii_digit())
            && key.parse::<u64>().is_ok_and(|n| n < u32::MAX as u64))
}

/// JavaScript object property order: array indices ascending, then the
/// other keys in insertion order.
fn js_order<'a, T>(entries: impl Iterator<Item = (&'a str, T)>) -> Vec<(&'a str, T)> {
    let (mut indices, others): (Vec<_>, Vec<_>) = entries.partition(|(key, _)| is_index(key));
    indices.sort_by_key(|(key, _)| key.parse::<u64>().unwrap_or(0));
    indices.extend(others);
    indices
}

/// `localized(value)`: a string, or an object's first string value (in
/// JavaScript property order; serde_json keeps insertion order with its
/// `preserve_order` feature, which this crate enables).
pub fn localized(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Object(map) => js_order(map.iter().map(|(k, v)| (k.as_str(), v)))
            .into_iter()
            .find_map(|(_, v)| v.as_str().map(str::to_owned))
            .unwrap_or_default(),
        _ => String::new(),
    }
}

/// `contributors(value)`: a string, one contributor object or a list of
/// them, as names joined by ", ".
pub fn contributors(value: &Value) -> String {
    let list: Vec<&Value> = match value {
        Value::Array(items) => items.iter().collect(),
        Value::Null => Vec::new(),
        other => vec![other],
    };
    list.into_iter()
        .map(|item| match item {
            Value::Object(map) if map.contains_key("name") => localized(&map["name"]),
            other => localized(other),
        })
        .map(|name| js::trim(&name).to_owned())
        .filter(|name| !name.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

/// A language map as `makeLanguageMap` builds it (key order as JavaScript
/// keeps it), for the package's titles and names.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Localized(Vec<(String, String)>);

impl Localized {
    pub(crate) fn set(&mut self, key: &str, value: &str) {
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some(entry) => entry.1 = value.to_owned(),
            None => self.0.push((key.to_owned(), value.to_owned())),
        }
    }

    pub(crate) fn has(&self, key: &str) -> bool {
        self.0.iter().any(|(k, _)| k == key)
    }

    /// `localized(map)`.
    pub(crate) fn first(&self) -> &str {
        js_order(self.0.iter().map(|(k, v)| (k.as_str(), v.as_str()))).first().map(|(_, v)| *v).unwrap_or("")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// tests/epub-library.test.ts
    #[test]
    fn derives_readable_titles_and_authors_from_library_filenames() {
        let name = |title: &str, author: &str| BookName { title: title.into(), author: author.into() };
        assert_eq!(
            book_name(
                "philosophy/Letters from a Stoic (Classics) -- Seneca -- 2004 -- Penguin Books Ltd -- c9c715c777a1d07231dd57c32fd8a799 -- Anna’s Archive.epub"
            ),
            name("Letters from a Stoic (Classics)", "Seneca")
        );
        assert_eq!(
            book_name("Tao Te Ching -- Tzu, Lao -- PENGUIN group -- c8239ceb04d7ce1571bdbb6b311a2957 -- Anna’s Archive.epub"),
            name("Tao Te Ching", "Lao Tzu")
        );
        assert_eq!(
            book_name("Man's Search For Happiness_ The Book of the Modern Beast -- Frankl, Viktor E_; Kushner, Harold S_.epub"),
            name("Man's Search For Happiness: The Book of the Modern Beast", "Viktor E. Frankl")
        );
        assert_eq!(book_name("Books/Meditations.epub"), name("Meditations", ""));
    }

    #[test]
    fn reads_contributors_from_strings_single_objects_and_lists() {
        assert_eq!(contributors(&json!("Seneca")), "Seneca");
        assert_eq!(contributors(&json!({ "name": "Lao Tzu" })), "Lao Tzu");
        assert_eq!(contributors(&json!([{ "name": { "en": "A" } }, { "name": "B" }])), "A, B");
        assert_eq!(contributors(&Value::Null), "");
    }

    #[test]
    fn edge_cases_follow_the_typescript() {
        assert_eq!(book_name(".epub").title, "Untitled book");
        assert_eq!(
            book_name("A -- Smith, John (editor) & Jane -- libgen.rs.epub"),
            BookName { title: "A".into(), author: "John Smith".into() }
        );
        assert_eq!(localized(&json!({ "b": "x", "1": "y" })), "y");
        assert_eq!(localized(&json!(3)), "");
    }
}
