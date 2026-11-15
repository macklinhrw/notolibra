//! The parts of `.second-brain/settings.md` file operations read and write:
//! the configured folders a folder move carries along (`FileOperations.run`)
//! and the daily-note format a new note's `related` link uses. The app's
//! display settings (`showMarkdownExtensions` …) are `note_model::settings`'.
//!
//! Folder moves see the settings as the Electron app does
//! (`readWorkspaceSettings`): `defaultSettings`, then what an Obsidian
//! configuration supplies (`obsidianNoteSettings`), then the settings note.
//! Whatever a move changes is written to the note, defaults included.

use std::collections::BTreeMap;
use std::path::Path;

use note_model::frontmatter::{PropertyValue, inspect_frontmatter};

use crate::paths::remap_path;

/// Vault-relative path of the workspace settings note.
pub const SETTINGS_FILE: &str = ".second-brain/settings.md";

/// What a settings note created by a move holds below its frontmatter
/// (`patchSettingsDocument`).
const DEFAULT_BODY: &str = "\n# Workspace settings\n\nNote creation, templates, and periodic notes are configured below.\n";

/// The folder and template settings a folder move updates
/// (`FileOperations.run`'s key list), with `defaultSettings`' values.
const MOVED_KEYS: [(&str, &str); 14] = [
    ("inbox", "01 Inbox"),
    ("uniqueFolder", ""),
    ("readingNotesFolder", "Book notes"),
    ("conversationsFolder", "Conversations"),
    ("tasksFolder", "Tasks"),
    ("pomodoroFolder", "Pomodoro"),
    ("feedsFolder", "Feeds"),
    ("pianoFolder", "Piano"),
    ("artboardsFolder", "Artboards"),
    ("libraryFolder", "Library"),
    ("codeFolder", "Code"),
    ("uniqueTemplate", ""),
    ("templatesFolder", "Templates"),
    ("defaultTemplate", ""),
];

/// One periodic-note rule (`PeriodSettings`).
#[derive(Clone, Debug, PartialEq)]
struct Period {
    enabled: bool,
    folder: String,
    format: String,
    template: String,
}

const PERIODS: [&str; 5] = ["daily", "weekly", "monthly", "quarterly", "yearly"];

/// `defaultPeriods` (`src/creation/model.ts`).
fn default_periods() -> Vec<Period> {
    let rule =
        |enabled, folder: &str, format: &str| Period { enabled, folder: folder.into(), format: format.into(), template: String::new() };
    vec![
        rule(true, "Journal", "YYYY-MM-DD"),
        rule(false, "Journal/Weekly", "gggg-[W]ww"),
        rule(false, "Journal/Monthly", "YYYY-MM"),
        rule(false, "Journal/Quarterly", "YYYY-[Q]Q"),
        rule(false, "Journal/Yearly", "YYYY"),
    ]
}

/// `attachmentFolder(root, note)`: Obsidian's `attachmentFolderPath` for a
/// note (`.`/`./` its folder, `./x` below it, empty or `/` the vault root),
/// as a vault-relative folder.
pub fn attachment_folder(root: &Path, note: &str) -> String {
    let config = obsidian_config(root, "app.json");
    let setting = config.get("attachmentFolderPath").and_then(|v| v.as_str()).unwrap_or("").trim().to_owned();
    let folder = note.rsplit_once('/').map(|(folder, _)| folder.to_owned()).unwrap_or_default();
    if setting.is_empty() || setting == "/" {
        return String::new();
    }
    if setting == "." || setting == "./" {
        return folder;
    }
    if let Some(rest) = setting.strip_prefix("./") {
        return [folder.as_str(), rest.trim_end_matches('/')].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("/");
    }
    setting.trim_matches('/').to_owned()
}

/// A known Obsidian config file (`config` in `electron/obsidian-settings.ts`):
/// never through a symbolic link, at most 512 kB, `{}` when missing or not JSON.
pub fn obsidian_config(root: &Path, relative: &str) -> serde_json::Map<String, serde_json::Value> {
    let mut path = root.join(".obsidian");
    for part in std::iter::once("").chain(relative.split('/')) {
        if !part.is_empty() {
            path.push(part);
        }
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() => return Default::default(),
            Ok(_) => {}
            Err(_) => return Default::default(),
        }
    }
    if std::fs::metadata(&path).map_or(true, |m| m.len() > 512_000) {
        return Default::default();
    }
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default()
}

/// The effective folder settings and periodic rules before the settings
/// note: `defaultSettings` overlaid with `obsidianNoteSettings(root)`.
fn inherited(root: &Path) -> (BTreeMap<&'static str, String>, Vec<Period>) {
    let mut values: BTreeMap<&'static str, String> = MOVED_KEYS.iter().map(|(k, v)| (*k, (*v).to_owned())).collect();
    let mut periods = default_periods();
    let [app, unique, daily, templates, templater, periodic] = [
        "app.json",
        "zk-prefixer.json",
        "daily-notes.json",
        "templates.json",
        "plugins/templater-obsidian/data.json",
        "plugins/periodic-notes/data.json",
    ]
    .map(|file| obsidian_config(root, file));
    if [&app, &unique, &daily, &templates, &templater, &periodic].iter().all(|config| config.is_empty()) {
        return (values, periods);
    }
    let text = |map: &serde_json::Map<String, serde_json::Value>, key: &str| map.get(key).and_then(|v| v.as_str()).map(str::to_owned);
    let template = |value: Option<String>| {
        let name = value.unwrap_or_default();
        if name.is_empty() || crate::paths::is_markdown(&name) { name } else { format!("{name}.md") }
    };
    for (index, kind) in PERIODS.iter().enumerate() {
        let mut source = periodic.get(*kind).and_then(|v| v.as_object()).cloned().unwrap_or_default();
        if *kind == "daily" {
            let mut merged = daily.clone();
            merged.extend(source);
            source = merged;
        }
        let rule = &mut periods[index];
        rule.enabled = source.get("enabled").and_then(|v| v.as_bool()).unwrap_or(*kind == "daily");
        if let Some(folder) = text(&source, "folder") {
            rule.folder = folder;
        }
        if let Some(format) = text(&source, "format").filter(|f| !f.is_empty()) {
            rule.format = format;
        }
        rule.template = template(text(&source, "template"));
    }
    if app.get("newFileLocation").and_then(|v| v.as_str()) == Some("folder")
        && let Some(folder) = text(&app, "newFileFolderPath")
    {
        values.insert("inbox", folder);
    }
    values.insert("uniqueFolder", text(&unique, "folder").or_else(|| text(&app, "newFileFolderPath")).unwrap_or_default());
    values.insert("uniqueTemplate", template(text(&unique, "template")));
    values.insert(
        "templatesFolder",
        text(&templater, "templates_folder").or_else(|| text(&templates, "folder")).unwrap_or_else(|| "Templates".into()),
    );
    (values, periods)
}

/// A YAML scalar as written in the note: unquoted, or a quoted string.
fn unquote(raw: &str) -> String {
    let raw = raw.trim();
    match raw.chars().next() {
        Some('"') if raw.len() >= 2 && raw.ends_with('"') => serde_json::from_str(raw).unwrap_or_else(|_| raw[1..raw.len() - 1].to_owned()),
        Some('\'') if raw.len() >= 2 && raw.ends_with('\'') => raw[1..raw.len() - 1].replace("''", "'"),
        _ => raw.to_owned(),
    }
}

/// The note's `periodicNotes` block, rule by rule (a block map of block maps,
/// as the Electron app writes it). `None` without one.
fn periodic_in_note(frontmatter: &str) -> Option<Vec<Period>> {
    let mut periods: Option<Vec<Period>> = None;
    let mut current: Option<usize> = None;
    let mut inside = false;
    let mut period_indent = None;
    for line in frontmatter.lines() {
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - trimmed.len();
        if indent == 0 {
            inside = trimmed.starts_with("periodicNotes:");
            current = None;
            if inside {
                periods = Some(default_periods());
            }
            continue;
        }
        if !inside {
            continue;
        }
        let Some((key, value)) = trimmed.split_once(':') else { continue };
        if period_indent.is_none_or(|level| indent <= level) && value.trim().is_empty() {
            period_indent = Some(indent);
            current = PERIODS.iter().position(|kind| *kind == key.trim());
            continue;
        }
        let (Some(index), Some(rules)) = (current, periods.as_mut()) else { continue };
        let value = unquote(value);
        let rule = &mut rules[index];
        match key.trim() {
            "enabled" => rule.enabled = value == "true",
            "folder" => rule.folder = value,
            "format" => rule.format = value,
            "template" => rule.template = value,
            _ => {}
        }
    }
    periods
}

/// The settings note after `moves` (`FileOperations.run`'s settings patch),
/// or `None` when no configured folder moved. `content` is the note's text,
/// `None` when the vault has none (a moved default creates it).
pub fn remap_settings(root: &Path, content: Option<&str>, moves: &[(String, String)]) -> Result<Option<String>, String> {
    let text = content.unwrap_or("");
    let header = inspect_frontmatter(text);
    if content.is_some() && !header.is_valid() && !text.trim().is_empty() && text.starts_with("---") {
        // Unreadable settings: the Electron app's read would throw first.
        return Err("Settings must begin with valid YAML properties. Fix .second-brain/settings.md and try again.".into());
    }
    let (mut values, mut periods) = inherited(root);
    for property in header.properties() {
        if let (Some(entry), PropertyValue::Text(value)) = (values.get_mut(property.name.as_str()), &property.value) {
            *entry = value.clone();
        }
    }
    let end = header.body_start().unwrap_or(0);
    if let Some(rules) = periodic_in_note(&text[..end]) {
        periods = rules;
    }
    let mut next =
        if header.is_valid() { text.to_owned() } else { format!("---\n---\n{}", if text.is_empty() { DEFAULT_BODY } else { text }) };
    let before = next.clone();
    for (key, _) in MOVED_KEYS {
        let value = &values[key];
        let moved = remap_path(value, moves);
        if moved != *value {
            next = set_scalar(&next, key, &yaml_scalar(&moved));
        }
    }
    let moved_periods: Vec<Period> = periods
        .iter()
        .map(|rule| Period { folder: remap_path(&rule.folder, moves), template: remap_path(&rule.template, moves), ..rule.clone() })
        .collect();
    if moved_periods != periods {
        let mut block = String::from("periodicNotes:\n");
        for (kind, rule) in PERIODS.iter().zip(&moved_periods) {
            block.push_str(&format!(
                "  {kind}:\n    enabled: {}\n    folder: {}\n    format: {}\n    template: {}\n",
                rule.enabled,
                yaml_scalar(&rule.folder),
                yaml_scalar(&rule.format),
                yaml_scalar(&rule.template)
            ));
        }
        next = set_block(&next, "periodicNotes", &block);
    }
    Ok((next != before).then_some(next))
}

/// `value` as the `yaml` package writes a string: plain when that reads
/// back as the same string, else double-quoted.
fn yaml_scalar(value: &str) -> String {
    let plain = !value.is_empty()
        && value == value.trim()
        && !value.starts_with(['-', '?', ':', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`'])
        && !value.contains(": ")
        && !value.contains(" #")
        && !value.ends_with(':')
        && !matches!(value.to_lowercase().as_str(), "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "~")
        && value.parse::<f64>().is_err();
    if plain { value.to_owned() } else { note_model::frontmatter::json_string(value) }
}

/// Replaces a top-level key and its nested lines with `block` (a whole
/// `key:` block, newline-terminated), or adds it before the closing `---`.
fn set_block(content: &str, key: &str, block: &str) -> String {
    let end = inspect_frontmatter(content).body_start().unwrap_or(0);
    let prefix = format!("{key}:");
    let mut out = String::with_capacity(content.len() + block.len());
    let mut done = false;
    let mut lines = content[..end].split_inclusive('\n').peekable();
    let mut first = true;
    while let Some(line) = lines.next() {
        let closing = !first && line.trim_end() == "---";
        first = false;
        if !done && line.starts_with(&prefix) {
            out.push_str(block);
            done = true;
            while lines.peek().is_some_and(|next| next.starts_with([' ', '\t']) || next.trim().is_empty()) {
                lines.next();
            }
            continue;
        }
        if !done && closing {
            out.push_str(block);
            done = true;
        }
        out.push_str(line);
    }
    out.push_str(&content[end..]);
    out
}

/// Sets a top-level frontmatter key to an already written YAML scalar:
/// its line is replaced, or a new line goes before the closing `---`.
fn set_scalar(content: &str, key: &str, scalar: &str) -> String {
    let end = inspect_frontmatter(content).body_start().unwrap_or(0);
    let header = &content[..end];
    let prefix = format!("{key}:");
    let mut out = String::with_capacity(content.len() + key.len() + scalar.len() + 2);
    let mut done = false;
    let mut lines = header.split_inclusive('\n').peekable();
    let mut first = true;
    while let Some(line) = lines.next() {
        let closing = !first && line.trim_end() == "---";
        first = false;
        if !done && line.starts_with(&prefix) {
            let eol = &line[line.trim_end_matches(['\n', '\r']).len()..];
            out.push_str(&format!("{key}: {scalar}{eol}"));
            done = true;
            // A block value's continuation lines go with it.
            while lines.peek().is_some_and(|next| next.starts_with([' ', '\t'])) {
                lines.next();
            }
            continue;
        }
        if !done && closing {
            out.push_str(&format!("{key}: {scalar}\n"));
            done = true;
        }
        out.push_str(line);
    }
    out.push_str(&content[end..]);
    out
}

/// The daily note format's last path segment, for the new-note `related`
/// link (`dailyNoteLink`): `periodicNotes.daily.format`, else `YYYY-MM-DD`.
pub fn daily_format(root: &Path) -> String {
    let content = std::fs::read_to_string(root.join(SETTINGS_FILE)).unwrap_or_default();
    let end = inspect_frontmatter(&content).body_start().unwrap_or(0);
    let (mut periodic, mut daily) = (false, None::<usize>);
    for line in content[..end].lines() {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        if indent == 0 {
            periodic = trimmed.starts_with("periodicNotes:");
            daily = None;
        } else if periodic && trimmed.starts_with("daily:") {
            daily = Some(indent);
        } else if let Some(level) = daily {
            if indent <= level {
                daily = None;
            } else if let Some(value) = trimmed.strip_prefix("format:") {
                let value = value.trim().trim_matches(['"', '\'']);
                if !value.is_empty() {
                    return value.to_owned();
                }
            }
        }
    }
    "YYYY-MM-DD".to_owned()
}

/// `moment(day).format(format)` for the date tokens daily notes use
/// (`YYYY`, `YY`, `MMMM`, `MMM`, `MM`, `M`, `DD`, `D`, `dddd`, `ddd`, and
/// `[literal]` text); other characters are kept.
pub fn format_date(date: chrono::NaiveDate, format: &str) -> String {
    use chrono::Datelike;
    const MONTHS: [&str; 12] =
        ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
    let mut out = String::new();
    let mut rest = format;
    while !rest.is_empty() {
        if let Some(inner) = rest.strip_prefix('[') {
            let close = inner.find(']').unwrap_or(inner.len());
            out.push_str(&inner[..close]);
            rest = inner.get(close + 1..).unwrap_or("");
            continue;
        }
        let month = MONTHS[date.month0() as usize];
        let day = DAYS[date.weekday().num_days_from_monday() as usize];
        let tokens: [(&str, String); 10] = [
            ("YYYY", format!("{:04}", date.year())),
            ("YY", format!("{:02}", date.year() % 100)),
            ("MMMM", month.to_owned()),
            ("MMM", month[..3].to_owned()),
            ("MM", format!("{:02}", date.month())),
            ("M", date.month().to_string()),
            ("DD", format!("{:02}", date.day())),
            ("D", date.day().to_string()),
            ("dddd", day.to_owned()),
            ("ddd", day[..3].to_owned()),
        ];
        match tokens.iter().find(|(token, _)| rest.starts_with(token)) {
            Some((token, value)) => {
                out.push_str(value);
                rest = &rest[token.len()..];
            }
            None => {
                let c = rest.chars().next().unwrap();
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out
}

/// A new explorer note's text: `withNoteProperties('', now, daily)`, the
/// Unique Note template's properties, through the same model as every other
/// new note (`note_model::creation`), with the vault's daily rule
/// (`crate::creation::workspace_settings`, Obsidian's included). Unreadable
/// settings fall back to the default rule.
pub fn new_note_text(root: &Path, today: chrono::NaiveDate) -> String {
    let settings = crate::creation::workspace_settings(root).unwrap_or_default();
    note_model::creation::properties::with_note_properties("", today, Some(settings.periodic_notes.daily()), false).0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("vault-ops-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn remaps_written_and_periodic_settings() {
        let root = scratch("remap");
        let text = "---\ninbox: A\nuniqueFolder: Other\nperiodicNotes:\n  daily:\n    enabled: true\n    folder: \"A/Daily\"\n    format: YYYY-MM-DD\n    template: A/T.md\n---\nBody\n";
        let moves = vec![("A".to_owned(), "B/A".to_owned())];
        let next = remap_settings(&root, Some(text), &moves).unwrap().unwrap();
        assert!(next.contains("inbox: B/A\n"), "{next}");
        assert!(next.contains("uniqueFolder: Other\n"));
        // The rules are written whole, as `yaml.set('periodicNotes', …)` does.
        assert!(next.contains("periodicNotes:\n  daily:\n    enabled: true\n    folder: B/A/Daily\n    format: YYYY-MM-DD\n    template: B/A/T.md\n  weekly:\n    enabled: false\n    folder: Journal/Weekly\n"), "{next}");
        assert!(next.ends_with("---\nBody\n"));
        assert_eq!(remap_settings(&root, Some("---\ninbox: C\n---\n"), &moves).unwrap(), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn moved_defaults_are_written() {
        let root = scratch("defaults");
        let moves = vec![("01 Inbox".to_owned(), "Archive/01 Inbox".to_owned())];
        // No settings note: one is created with the moved default.
        let created = remap_settings(&root, None, &moves).unwrap().unwrap();
        assert_eq!(created, format!("---\ninbox: Archive/01 Inbox\n---\n{DEFAULT_BODY}"));
        // A note that doesn't spell it out gains it.
        let next = remap_settings(&root, Some("---\ntheme: gruvbox\n---\nBody\n"), &moves).unwrap().unwrap();
        assert_eq!(next, "---\ntheme: gruvbox\ninbox: Archive/01 Inbox\n---\nBody\n");
        // Moving the default journal folder rewrites every rule under it.
        let journal = remap_settings(&root, None, &[("Journal".to_owned(), "Notes/Journal".to_owned())]).unwrap().unwrap();
        assert!(
            journal.contains("  daily:\n    enabled: true\n    folder: Notes/Journal\n    format: YYYY-MM-DD\n    template: \"\"\n"),
            "{journal}"
        );
        assert!(journal.contains("  yearly:\n    enabled: false\n    folder: Notes/Journal/Yearly\n    format: YYYY\n"), "{journal}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn obsidian_configuration_is_inherited() {
        let root = scratch("obsidian");
        std::fs::create_dir_all(root.join(".obsidian")).unwrap();
        std::fs::write(root.join(".obsidian/app.json"), r#"{"newFileLocation":"folder","newFileFolderPath":"Inbox"}"#).unwrap();
        std::fs::write(root.join(".obsidian/daily-notes.json"), r#"{"folder":"Daily","template":"Templates/Day"}"#).unwrap();
        let moves = vec![("Inbox".to_owned(), "Old/Inbox".to_owned())];
        let next = remap_settings(&root, None, &moves).unwrap().unwrap();
        // `uniqueFolder` falls back to the new-file folder too.
        assert!(next.contains("inbox: Old/Inbox\nuniqueFolder: Old/Inbox\n"), "{next}");
        let daily = remap_settings(&root, None, &[("Templates".to_owned(), "T".to_owned())]).unwrap().unwrap();
        assert!(daily.contains("templatesFolder: T\n"), "{daily}");
        assert!(
            daily.contains("  daily:\n    enabled: true\n    folder: Daily\n    format: YYYY-MM-DD\n    template: T/Day.md\n"),
            "{daily}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dates_and_new_notes() {
        let day = chrono::NaiveDate::from_ymd_opt(2026, 10, 7).unwrap();
        assert_eq!(format_date(day, "YYYY-MM-DD"), "2026-10-07");
        assert_eq!(format_date(day, "[Week] D MMM, dddd"), "Week 7 Oct, Wednesday");
        let root = std::env::temp_dir().join(format!("vault-ops-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".second-brain")).unwrap();
        assert_eq!(new_note_text(&root, day), "---\ndate: \"2026-10-07\"\ntags: []\naliases: []\nrelated:\n  - \"[[2026-10-07]]\"\n---\n");
        // The settings schema needs every rule, as the Electron app's does.
        let mut rules = note_model::creation::Periods::default();
        rules.get_mut(note_model::creation::PeriodKind::Daily).format = "YYYY/MM/DD ddd".into();
        std::fs::write(root.join(SETTINGS_FILE), note_model::settings::set_periodic_notes("", &rules).unwrap()).unwrap();
        assert!(new_note_text(&root, day).contains("[[07 Wed]]"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
