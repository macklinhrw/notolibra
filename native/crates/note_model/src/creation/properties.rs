//! `src/creation/note-properties.ts`: every new note starts with the
//! properties of Macklin's Unique Note template (docs/note-creation.md,
//! "New-note properties (0.2.205)"): its creation `date`, `tags`, empty
//! `aliases`, and `related` linking to that day's daily note. Only unique
//! notes (Zettels) are tagged `unique-note`. Properties a template or the
//! note's own format already set are kept; lists only gain the tag and the
//! daily link. Periodic notes don't get them.

use super::model::PeriodSettings;
use super::moment;
use crate::frontmatter::{Frontmatter, PropertyKind, PropertyValue, inspect_frontmatter, json_string, update_property};
use chrono::NaiveDate;

/// `newNoteTag`.
pub const NEW_NOTE_TAG: &str = "unique-note";

/// `dailyNoteLink(daily, day)`: `[[name]]`, the name being the configured
/// daily format's last path segment.
pub fn daily_note_link(daily: Option<&PeriodSettings>, day: NaiveDate) -> String {
    let format = daily.map(|rule| rule.format.trim()).filter(|format| !format.is_empty()).unwrap_or("YYYY-MM-DD");
    let formatted = moment::format_date(day, format);
    let name = formatted
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| moment::format_date(day, "YYYY-MM-DD"));
    format!("[[{name}]]")
}

/// `withNoteProperties(content, now, daily, unique)`: the text with the
/// new-note properties, and how far text after the header moved (bytes).
/// Unreadable YAML is left alone.
pub fn with_note_properties(content: &str, now: NaiveDate, daily: Option<&PeriodSettings>, unique: bool) -> (String, usize) {
    let header = inspect_frontmatter(content);
    let (eol, yaml_start, yaml_end) = match &header {
        Frontmatter::Invalid { .. } => return (content.to_owned(), 0),
        Frontmatter::Valid { can_add: false, .. } => return (content.to_owned(), 0),
        Frontmatter::Valid { eol, yaml_start, yaml_end, .. } => (*eol, *yaml_start, *yaml_end),
        Frontmatter::None => (if content.contains("\r\n") { "\r\n" } else { "\n" }, 0, 0),
    };
    let date = moment::format_date(now, "YYYY-MM-DD");
    let link = daily_note_link(daily, now);
    let has = |name: &str| header.properties().iter().any(|property| property.name == name);
    let mut lines: Vec<String> = Vec::new();
    if !has("date") {
        lines.push(format!("date: \"{date}\""));
    }
    if !has("tags") {
        if unique {
            lines.push("tags:".into());
            lines.push(format!("  - {NEW_NOTE_TAG}"));
        } else {
            lines.push("tags: []".into());
        }
    }
    if !has("aliases") {
        lines.push("aliases: []".into());
    }
    if !has("related") {
        lines.push("related:".into());
        lines.push(format!("  - \"{link}\""));
    }
    let lines: String = lines.iter().map(|line| format!("{line}{eol}")).collect();
    // The template's layout: they lead a header that has none of them (a
    // drawing's, a book note's); a template that set some gets the rest
    // after its own.
    let mut next = match header {
        Frontmatter::None => format!("---{eol}{lines}---{eol}{content}"),
        _ => {
            let at = if ["date", "tags", "aliases", "related"].iter().any(|name| has(name)) { yaml_end } else { yaml_start };
            format!("{}{lines}{}", &content[..at], &content[at..])
        }
    };
    if unique {
        next = include(&next, "tags", NEW_NOTE_TAG);
    }
    next = include(&next, "related", &link);
    let shift = next.len() - content.len();
    (next, shift)
}

/// Adds `value` to a list property (or a single text value) that lacks it.
fn include(content: &str, name: &str, value: &str) -> String {
    let header = inspect_frontmatter(content);
    let Frontmatter::Valid { eol, .. } = &header else { return content.to_owned() };
    let Some(property) = header.properties().iter().find(|property| property.name == name) else { return content.to_owned() };
    let values: Vec<String> = match (&property.kind, &property.value) {
        (PropertyKind::List, PropertyValue::List(items)) => items.clone(),
        (PropertyKind::Text, PropertyValue::Text(text)) if !text.is_empty() => vec![text.clone()],
        (PropertyKind::Text, PropertyValue::Null) => Vec::new(),
        _ => return content.to_owned(),
    };
    if values.iter().any(|item| item == value) {
        return content.to_owned();
    }
    // A block list gains an item in its own layout (the Unique Note
    // template's lists sit at the key's indent).
    if property.raw.starts_with('-') {
        let line = content[..property.from].rfind('\n').map_or(0, |i| i + 1);
        let indent = &content[line..property.from];
        let closed = property.raw.ends_with('\n');
        let next = format!(
            "{}{}{indent}- {}{}{}",
            &content[..property.to],
            if closed { "" } else { eol },
            json_string(value),
            if closed { *eol } else { "" },
            &content[property.to..]
        );
        if indent.bytes().all(|c| c == b' ' || c == b'\t') && inspect_frontmatter(&next).is_valid() {
            return next;
        }
    }
    let mut list = values;
    list.push(value.to_owned());
    update_property(content, name, &PropertyValue::List(list)).unwrap_or_else(|_| content.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creation::model::Periods;

    fn now() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 9, 26).unwrap()
    }

    const STANDARD: &str = "---\ndate: \"2026-09-26\"\ntags: []\naliases: []\nrelated:\n  - \"[[2026-09-26]]\"\n";
    const ZETTEL: &str = "---\ndate: \"2026-09-26\"\ntags:\n  - unique-note\naliases: []\nrelated:\n  - \"[[2026-09-26]]\"\n";

    fn props(content: &str) -> Vec<(String, PropertyValue)> {
        inspect_frontmatter(content).properties().iter().map(|p| (p.name.clone(), p.value.clone())).collect()
    }

    fn list(items: &[&str]) -> PropertyValue {
        PropertyValue::List(items.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn give_a_note_without_a_header_the_unique_note_properties() {
        let periods = Periods::default();
        let daily = Some(periods.daily());
        assert_eq!(with_note_properties("# Title\n\n", now(), daily, false), (format!("{STANDARD}---\n# Title\n\n"), STANDARD.len() + 4));
        assert_eq!(with_note_properties("", now(), daily, false).0, format!("{STANDARD}---\n"));
        assert_eq!(with_note_properties("# 202609260915\n", now(), daily, true).0, format!("{ZETTEL}---\n# 202609260915\n"));
    }

    #[test]
    fn lead_an_existing_header() {
        let periods = Periods::default();
        let (content, _) = with_note_properties(
            "---\nbook: \"[[Stoic.epub]]\"\nauthor: \"Seneca\"\n---\n## Letter I\n",
            now(),
            Some(periods.daily()),
            false,
        );
        assert_eq!(content, format!("{STANDARD}book: \"[[Stoic.epub]]\"\nauthor: \"Seneca\"\n---\n## Letter I\n"));
    }

    #[test]
    fn keep_what_a_template_set() {
        let periods = Periods::default();
        let daily = Some(periods.daily());
        let template =
            "---\ndate: \"2026-09-24\"\ntags:\n  - unique-note\naliases: []\nrelated: \n- \"[[2026-09-24]]\"\n\n---\n# Thursday\n";
        assert_eq!(
            props(&with_note_properties(template, now(), daily, false).0),
            vec![
                ("date".into(), PropertyValue::Text("2026-09-24".into())),
                ("tags".into(), list(&["unique-note"])),
                ("aliases".into(), list(&[])),
                ("related".into(), list(&["[[2026-09-24]]", "[[2026-09-26]]"])),
            ]
        );
        let same = "---\ndate: \"2026-09-26\"\ntags:\n  - unique-note\naliases: []\nrelated:\n- \"[[2026-09-26]]\"\n---\n# Body\n";
        assert_eq!(with_note_properties(same, now(), daily, false), (same.to_owned(), 0));
        let partial = "---\ndate: \"2026-01-01\"\ntags: [idea]\nrelated: \"[[Other]]\"\n---\n";
        assert_eq!(
            with_note_properties(partial, now(), daily, true).0,
            "---\ndate: \"2026-01-01\"\ntags: [\"idea\",\"unique-note\"]\nrelated: [\"[[Other]]\",\"[[2026-09-26]]\"]\naliases: []\n---\n"
        );
        assert_eq!(
            with_note_properties(partial, now(), daily, false).0,
            "---\ndate: \"2026-01-01\"\ntags: [idea]\nrelated: [\"[[Other]]\",\"[[2026-09-26]]\"]\naliases: []\n---\n"
        );
    }

    #[test]
    fn leave_unreadable_yaml_and_name_the_daily_note() {
        let periods = Periods::default();
        let daily = periods.daily().clone();
        assert_eq!(with_note_properties("---\nbroken: [\n---\nBody", now(), Some(&daily), false).0, "---\nbroken: [\n---\nBody");
        assert_eq!(
            daily_note_link(Some(&PeriodSettings { format: "YYYY/MM/YYYY-MM-DD".into(), ..daily.clone() }), now()),
            "[[2026-09-26]]"
        );
        assert_eq!(
            daily_note_link(Some(&PeriodSettings { format: "dddd, D MMMM YYYY".into(), ..daily.clone() }), now()),
            "[[Saturday, 26 September 2026]]"
        );
        assert_eq!(daily_note_link(None, now()), "[[2026-09-26]]");
    }
}
