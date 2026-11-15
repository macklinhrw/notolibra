//! Writing new notes: `createConfiguredNote` and `templatePreview`
//! (`electron/note-creation.ts`), with the settings they read
//! (`readWorkspaceSettings`: `defaultSettings`, then what an Obsidian
//! configuration supplies, `electron/obsidian-settings.ts`, then the
//! settings note). The pure parts are `note_model::creation`.
//!
//! The kinds are the ones the native app creates: unique notes (⌘N, the
//! launcher), named notes (the creation dialog) and periodic notes. Notes
//! are written exclusively (`wx`), so nothing is ever overwritten; unique
//! names that collide gain `-2`, `-3`… and existing periodic notes are
//! returned untouched.

use crate::paths::safe_path;
use crate::settings::obsidian_config;
use chrono::NaiveDateTime;
use note_model::creation::model::{dated_path, parse_day, period_date};
use note_model::creation::properties::with_note_properties;
use note_model::creation::templater::{RenderedTemplate, TemplateContext, render_template};
use note_model::creation::{NewNoteMode, PeriodKind, PeriodSettings, Periods, moment};
use note_model::settings::{Settings, read_settings_over};
use std::collections::HashMap;
use std::io::Write as _;
use std::path::Path;

/// The editor's 5 MB limit.
pub const LIMIT: usize = 5 * 1024 * 1024;

/// What to create (`CreateRequest`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreateKind {
    Unique,
    Named,
    Period(PeriodKind),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CreateRequest {
    pub kind: Option<CreateKind>,
    /// A named note's title, or a unique note's suffix.
    pub title: Option<String>,
    /// A periodic note's day (`YYYY-MM-DD`); today without one.
    pub day: Option<String>,
    /// A template path in place of the configured one; `Some("")` for none.
    pub template: Option<String>,
    /// The note's text in place of a template's.
    pub content: Option<String>,
    /// Prompt answers, by variable.
    pub values: HashMap<String, String>,
}

impl CreateRequest {
    pub fn new(kind: CreateKind) -> Self {
        CreateRequest { kind: Some(kind), ..CreateRequest::default() }
    }
}

/// A created (or, for periodic notes, existing) note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Created {
    /// Vault-relative.
    pub path: String,
    pub content: String,
    /// The template's first cursor, as a byte offset in `content`.
    pub cursor: Option<usize>,
    /// False for a periodic note that already existed.
    pub created: bool,
}

/// `settingsText`: the settings note's text, empty when missing; neither
/// the folder nor the file may be a link.
pub fn settings_text(root: &Path) -> Result<String, String> {
    let dir = root.join(".second-brain");
    for (path, message) in [
        (dir.clone(), "The settings directory cannot be a symbolic link."),
        (dir.join("settings.md"), "The settings file cannot be a symbolic link."),
    ] {
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() => return Err(message.into()),
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
            Err(error) => return Err(error.to_string()),
        }
    }
    std::fs::read_to_string(dir.join("settings.md")).map_err(|error| error.to_string())
}

/// `defaultSettings` with `obsidianNoteSettings(root)` over it: the note
/// creation settings an Obsidian vault's own configuration supplies, read
/// from known files only (never plugin code or links).
pub fn inherited_settings(root: &Path) -> Settings {
    let mut settings = Settings::default();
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
        return settings;
    }
    type Config = serde_json::Map<String, serde_json::Value>;
    let text = |map: &Config, key: &str| map.get(key).and_then(|v| v.as_str()).map(str::to_owned);
    let template = |value: Option<String>| {
        let name = value.unwrap_or_default();
        if name.is_empty() || crate::paths::is_markdown(&name) { name } else { format!("{name}.md") }
    };
    let mut rules = Periods::default();
    for kind in PeriodKind::ALL {
        let mut source: Config = periodic.get(kind.id()).and_then(|v| v.as_object()).cloned().unwrap_or_default();
        if kind == PeriodKind::Daily {
            let mut merged = daily.clone();
            merged.extend(source);
            source = merged;
        }
        let defaults = Periods::default().get(kind).clone();
        *rules.get_mut(kind) = PeriodSettings {
            enabled: source.get("enabled").and_then(|v| v.as_bool()).unwrap_or(kind == PeriodKind::Daily),
            folder: text(&source, "folder").unwrap_or(defaults.folder),
            format: text(&source, "format").filter(|f| !f.is_empty()).unwrap_or(defaults.format),
            template: template(text(&source, "template")),
        };
    }
    if app.get("newFileLocation").and_then(|v| v.as_str()) == Some("folder")
        && let Some(folder) = text(&app, "newFileFolderPath")
    {
        settings.inbox = folder;
    }
    settings.new_note_mode = NewNoteMode::Unique;
    settings.unique_folder = text(&unique, "folder").or_else(|| text(&app, "newFileFolderPath")).unwrap_or_default();
    settings.unique_format = text(&unique, "format").filter(|f| !f.is_empty()).unwrap_or_else(|| "YYYYMMDDHHmm".into());
    settings.unique_template = template(text(&unique, "template"));
    settings.templates_folder =
        text(&templater, "templates_folder").or_else(|| text(&templates, "folder")).unwrap_or_else(|| "Templates".into());
    settings.template_date_format = text(&templates, "dateFormat").filter(|f| !f.is_empty()).unwrap_or_else(|| "YYYY-MM-DD".into());
    settings.template_time_format = text(&templates, "timeFormat").filter(|f| !f.is_empty()).unwrap_or_else(|| "HH:mm".into());
    settings.periodic_notes = rules;
    settings
}

/// `readWorkspaceSettings(root)`: the settings note over the inherited
/// values. The inbox must be a visible vault path.
pub fn workspace_settings(root: &Path) -> Result<Settings, String> {
    let settings = read_settings_over(&settings_text(root)?, inherited_settings(root))?;
    safe_path(root, &settings.inbox, true)?;
    Ok(settings)
}

/// `readNote`'s checks: a Markdown path inside the vault, not a link, at
/// most 5 MB.
pub fn read_note(root: &Path, relative: &str) -> Result<String, std::io::Error> {
    let other = |message: &str| std::io::Error::other(message.to_owned());
    if !crate::paths::is_markdown(relative) {
        return Err(other("Only Markdown notes can be opened."));
    }
    let absolute = safe_path(root, relative, false).map_err(|error| {
        if error.contains("No such file") { std::io::Error::new(std::io::ErrorKind::NotFound, error) } else { other(&error) }
    })?;
    if std::fs::metadata(&absolute)?.len() as usize > LIMIT {
        return Err(other("This note exceeds the 5 MB editor limit."));
    }
    std::fs::read_to_string(absolute)
}

fn message(error: std::io::Error) -> String {
    error.to_string()
}

fn trim_folder(folder: &str) -> &str {
    folder.trim_matches('/')
}

/// `templatePreview`: a template rendered as it would be for a note titled
/// `title` (the creation dialog's preview).
pub fn template_preview(
    root: &Path,
    template: &str,
    title: &str,
    values: &HashMap<String, String>,
    day: Option<&str>,
    now: NaiveDateTime,
) -> Result<RenderedTemplate, String> {
    let settings = workspace_settings(root)?;
    let source = read_note(root, template).map_err(message)?;
    let date = day.and_then(parse_day).map(|d| d.and_hms_opt(12, 0, 0).unwrap()).unwrap_or(now);
    render_template(
        &source,
        &TemplateContext {
            title: title.to_owned(),
            date,
            now,
            date_format: settings.template_date_format.clone(),
            time_format: settings.template_time_format.clone(),
            values: values.clone(),
        },
    )
}

/// `createConfiguredNote(root, request, now)`.
pub fn create_configured_note(root: &Path, request: &CreateRequest, now: NaiveDateTime) -> Result<Created, String> {
    let settings = workspace_settings(root)?;
    create_with(root, &settings, request, now)
}

/// [`create_configured_note`] with settings already read.
pub fn create_with(root: &Path, settings: &Settings, request: &CreateRequest, now: NaiveDateTime) -> Result<Created, String> {
    let kind = request.kind.unwrap_or(CreateKind::Unique);
    let mut folder = settings.inbox.clone();
    let mut title = request.title.as_deref().map(str::trim).unwrap_or_default().to_owned();
    if crate::paths::is_markdown(&title) {
        title.truncate(title.len() - 3);
    }
    let mut date = now;
    let mut template = match kind {
        CreateKind::Unique => request.template.clone().unwrap_or_else(|| settings.unique_template.clone()),
        CreateKind::Named => request.template.clone().unwrap_or_else(|| settings.default_template.clone()),
        CreateKind::Period(_) => String::new(),
    };
    let mut relative;
    if let CreateKind::Period(period) = kind {
        let rule = settings.periodic_notes.get(period);
        if !rule.enabled {
            return Err(format!("Enable {} notes in Settings → Notes & templates.", period.id()));
        }
        let parsed = match &request.day {
            Some(day) => parse_day(day).ok_or("Choose a valid date.")?,
            None => now.date(),
        };
        date = period_date(period, parsed).and_hms_opt(0, 0, 0).unwrap();
        relative = dated_path(rule, date.date());
        title = relative.rsplit('/').next().unwrap_or(&relative).trim_end_matches(".md").to_owned();
        template = request.template.clone().unwrap_or_else(|| rule.template.clone());
        // Existing periodic notes always win: a template never applies again.
        match read_note(root, &relative) {
            Ok(content) => return Ok(Created { path: relative, content, cursor: None, created: false }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
    } else {
        if kind == CreateKind::Unique {
            folder = if settings.unique_folder.is_empty() { settings.inbox.clone() } else { settings.unique_folder.clone() };
            let stamp = moment::format(now, &settings.unique_format);
            title = if title.is_empty() { stamp } else { format!("{stamp} - {title}") };
        }
        let invalid = title.is_empty()
            || title.encode_utf16().count() > 240
            || title.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '\u{0}'..='\u{1f}'))
            || title.starts_with('.')
            || title.ends_with('.');
        if invalid {
            return Err("Choose a valid filename without slashes or filename punctuation.".into());
        }
        let folder = trim_folder(&folder);
        relative = if folder.is_empty() { format!("{title}.md") } else { format!("{folder}/{title}.md") };
    }
    let raw = if !template.is_empty() && request.content.is_none() { Some(read_note(root, &template).map_err(message)?) } else { None };
    let periodic = matches!(kind, CreateKind::Period(_));
    for attempt in 0..1000 {
        let name = relative.rsplit('/').next().unwrap_or(&relative).trim_end_matches(".md").to_owned();
        let output = match &raw {
            None => RenderedTemplate {
                content: request.content.clone().unwrap_or_else(|| format!("# {title}\n\n")),
                cursor: None,
                fields: Vec::new(),
                destination: None,
            },
            Some(source) => render_template(
                source,
                &TemplateContext {
                    title: name,
                    date,
                    now,
                    date_format: settings.template_date_format.clone(),
                    time_format: settings.template_time_format.clone(),
                    values: request.values.clone(),
                },
            )?,
        };
        // Every new note but a periodic one starts with the Unique Note
        // properties, linked to today's daily note; only unique notes are
        // tagged `unique-note`.
        let (content, shift) = if periodic {
            (output.content, 0)
        } else {
            with_note_properties(&output.content, now.date(), Some(settings.periodic_notes.daily()), kind == CreateKind::Unique)
        };
        let cursor = output.cursor.map(|cursor| cursor + shift);
        // Periodic and unique identities can't be changed by a template.
        let destination =
            if kind == CreateKind::Named { output.destination.clone().unwrap_or_else(|| relative.clone()) } else { relative.clone() };
        let absolute = safe_path(root, &destination, true)?;
        if !crate::paths::is_markdown(&destination) {
            return Err("Notes must use a Markdown filename.".into());
        }
        if content.len() > LIMIT {
            return Err("The template exceeds the 5 MB editor limit.".into());
        }
        if let Some(parent) = absolute.parent() {
            std::fs::create_dir_all(parent).map_err(message)?;
        }
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&absolute) {
            Ok(mut file) => {
                file.write_all(content.as_bytes()).map_err(message)?;
                return Ok(Created { path: destination, content, cursor, created: true });
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                if periodic {
                    let content = read_note(root, &destination).map_err(message)?;
                    return Ok(Created { path: destination, content, cursor: None, created: false });
                }
                if kind != CreateKind::Unique {
                    return Err("A note with this name already exists. Choose another title.".into());
                }
                // Stable suffixes keep the timestamp truthful, even with custom formats.
                let folder = trim_folder(&folder);
                let name = format!("{title}-{}.md", attempt + 2);
                relative = if folder.is_empty() { name } else { format!("{folder}/{name}") };
            }
            Err(error) => return Err(message(error)),
        }
    }
    Err("Could not find an available unique filename.".into())
}

/// The destination a request would create or open, for the creation
/// dialog's "Create: …" line (no files are read).
pub fn planned_destination(settings: &Settings, kind: CreateKind, title: &str, day: Option<&str>, now: NaiveDateTime) -> String {
    match kind {
        CreateKind::Period(period) => {
            let rule = settings.periodic_notes.get(period);
            let parsed = day.and_then(parse_day).unwrap_or(now.date());
            dated_path(rule, period_date(period, parsed))
        }
        CreateKind::Unique => {
            let stamp = moment::format(now, &settings.unique_format);
            let name = if title.trim().is_empty() { stamp } else { format!("{stamp} - {}", title.trim()) };
            let folder = if settings.unique_folder.is_empty() { &settings.inbox } else { &settings.unique_folder };
            format!("{folder}/{name}.md")
        }
        CreateKind::Named => format!("{}/{}.md", settings.inbox, if title.is_empty() { "Untitled" } else { title }),
    }
}
