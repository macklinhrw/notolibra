//! Reading and writing the notes' properties (`note_model::frontmatter`,
//! as the Properties panel does: edits replace only a value's range).

use chrono::{DateTime, SecondsFormat, Utc};
use note_model::frontmatter::{Frontmatter, PropertyValue, add_property, inspect_frontmatter, update_property};
use std::collections::HashMap;

/// A note's properties by name.
#[derive(Clone, Debug, Default)]
pub struct Props(HashMap<String, PropertyValue>);

impl Props {
    pub fn read(content: &str) -> Props {
        Props(inspect_frontmatter(content).properties().iter().map(|p| (p.name.clone(), p.value.clone())).collect())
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
        let exists = matches!(inspect_frontmatter(&next), Frontmatter::Valid { ref properties, .. } if properties.iter().any(|p| p.name == *name));
        next = if exists { update_property(&next, name, value) } else { add_property(&next, name, value) }.map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(next)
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
pub fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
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
    fn names_and_titles() {
        assert_eq!(link_name("[[Chain rule#Proof|the rule]]"), "Chain rule");
        assert_eq!(link_name("Chain rule"), "Chain rule");
        assert!(same_name("chain Rule", "Chain rule "));
        assert_eq!(file_title("Learn: calculus / derivatives?\nmore"), "Learn calculus derivatives");
    }
}
