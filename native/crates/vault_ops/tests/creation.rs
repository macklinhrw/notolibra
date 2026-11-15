//! `tests/note-creation.test.ts` and the creation cases of
//! `tests/note-properties.test.ts`, for the kinds the native app creates
//! (unique, named and periodic notes). Each test works in its own scratch
//! vault under the temporary folder.

use chrono::{NaiveDate, NaiveDateTime};
use note_model::creation::model::{date_from_note, dated_path, period_date};
use note_model::creation::{PeriodKind, PeriodSettings, Periods};
use note_model::settings::{SettingValue, set_periodic_notes, set_property};
use std::path::{Path, PathBuf};
use vault_ops::creation::{CreateKind, CreateRequest, create_configured_note, template_preview, workspace_settings};

struct Vault(PathBuf);

impl Drop for Vault {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn vault(name: &str) -> Vault {
    let root = std::env::temp_dir().join(format!("vault-ops-create-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    Vault(root)
}

fn write(root: &Path, file: &str, content: &str) {
    let path = root.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn settings_file(root: &Path) -> String {
    std::fs::read_to_string(root.join(".second-brain/settings.md")).unwrap_or_default()
}

/// `configureSettings(root, { key: text })`.
fn configure(root: &Path, key: &str, value: &str) {
    let text = set_property(&settings_file(root), key, &SettingValue::Text(value.into())).unwrap();
    write(root, ".second-brain/settings.md", &text);
}

fn configure_periods(root: &Path, rules: &Periods) {
    let text = set_periodic_notes(&settings_file(root), rules).unwrap();
    write(root, ".second-brain/settings.md", &text);
}

fn now() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 9, 23).unwrap().and_hms_opt(14, 35, 0).unwrap()
}

fn request(kind: CreateKind) -> CreateRequest {
    CreateRequest::new(kind)
}

const UNIQUE: &str = "---<%*\n// Title prompt from Templater\nlet title = tp.file.title\nif (title.startsWith(\"Untitled\")) {\n    title = await tp.system.prompt(\"Title\") ?? \"Untitled\";\n    await tp.file.rename(`${title}`);\n} %>\ndate: \"<% tp.file.creation_date(\"YYYY-MM-DD\") %>\"\ntags: [unique-note]\n---\n# <% tp.date.now(\"dddd, MMMM D\", 0, tp.file.title, \"YYYY-MM-DD\") %>\n<% tp.file.cursor(1) %>";

#[test]
fn inherits_actual_obsidian_plugin_settings_preserving_explicit_app_choices() {
    let v = vault("inherit");
    let root = &v.0;
    write(root, ".obsidian/app.json", r#"{"newFileLocation":"folder","newFileFolderPath":"Meta/Inbox"}"#);
    write(root, ".obsidian/zk-prefixer.json", r#"{"folder":"Meta/Capture","template":"Meta/Templates/Unique"}"#);
    write(root, ".obsidian/plugins/templater-obsidian/data.json", r#"{"templates_folder":"Meta/Templates"}"#);
    write(root, ".obsidian/daily-notes.json", r#"{"folder":"Journal","autorun":true}"#);
    write(
        root,
        ".obsidian/plugins/periodic-notes/data.json",
        r#"{"daily":{"template":"Meta/Templates/Daily.md"},"weekly":{"enabled":true,"folder":"Reviews"}}"#,
    );
    let settings = workspace_settings(root).unwrap();
    assert_eq!(settings.inbox, "Meta/Inbox");
    assert_eq!(settings.unique_template, "Meta/Templates/Unique.md");
    assert_eq!(settings.periodic_notes.daily().template, "Meta/Templates/Daily.md");
    assert_eq!(settings.periodic_notes.get(PeriodKind::Weekly).format, "gggg-[W]ww");
    assert!(settings.periodic_notes.get(PeriodKind::Weekly).enabled);
    configure(root, "uniqueFolder", "My captures");
    let settings = workspace_settings(root).unwrap();
    assert_eq!(settings.unique_folder, "My captures");
    assert_eq!(settings.templates_folder, "Meta/Templates");
}

#[test]
fn creates_collision_safe_unique_notes_from_the_configured_template() {
    let v = vault("unique");
    let root = &v.0;
    write(root, "Templates/Unique.md", UNIQUE);
    configure(root, "uniqueFolder", "Inbox/Zettels");
    configure(root, "uniqueTemplate", "Templates/Unique.md");
    let first = create_configured_note(root, &request(CreateKind::Unique), now()).unwrap();
    let second = create_configured_note(root, &request(CreateKind::Unique), now()).unwrap();
    assert_eq!(first.path, "Inbox/Zettels/202609231435.md");
    assert_eq!(second.path, "Inbox/Zettels/202609231435-2.md");
    assert!(!first.content.contains("<%"));
    assert_eq!(first.cursor, Some(first.content.len()));
    assert_eq!(std::fs::read_to_string(root.join(&first.path)).unwrap(), first.content);
    // The template set `date` and `tags`; the rest of the properties follow its own.
    assert!(first.content.starts_with("---\ndate: \"2026-09-23\"\ntags: [unique-note]\naliases: []\nrelated:\n  - \"[[2026-09-23]]\"\n---\n# Wednesday, September 23\n"), "{}", first.content);
}

#[test]
fn opens_periodic_notes_idempotently_including_formatted_subdirectories() {
    let v = vault("periodic");
    let root = &v.0;
    write(root, "Templates/Daily.md", "# {{date:dddd, MMMM D}}\n<% tp.date.now(\"YYYY-MM-DD\", 0, tp.file.title, \"YYYY-MM-DD\") %>");
    let mut rules = Periods::default();
    *rules.get_mut(PeriodKind::Daily) = PeriodSettings {
        enabled: true,
        folder: "Personal/Journal".into(),
        format: "YYYY/MM/YYYY-MM-DD".into(),
        template: "Templates/Daily.md".into(),
    };
    configure_periods(root, &rules);
    let day = CreateRequest { day: Some("2026-02-14".into()), ..request(CreateKind::Period(PeriodKind::Daily)) };
    let first = create_configured_note(root, &day, now()).unwrap();
    assert_eq!(first.path, "Personal/Journal/2026/02/2026-02-14.md");
    assert_eq!(first.content, "# Saturday, February 14\n2026-02-14");
    assert!(first.created);
    write(root, &first.path, "My real entry");
    write(root, "Templates/Daily.md", "New template");
    let again = create_configured_note(root, &day, now()).unwrap();
    assert_eq!(again.content, "My real entry");
    assert!(!again.created);
    assert_eq!(date_from_note(&first.path, rules.daily()).as_deref(), Some("2026-02-14"));
    assert_eq!(date_from_note("Archive/2026-02-14.md", rules.daily()), None);
}

#[test]
fn creates_all_enabled_review_periods_at_their_own_destinations() {
    let v = vault("reviews");
    let root = &v.0;
    let mut rules = Periods::default();
    for kind in PeriodKind::ALL {
        rules.get_mut(kind).enabled = true;
    }
    configure_periods(root, &rules);
    for kind in [PeriodKind::Weekly, PeriodKind::Monthly, PeriodKind::Quarterly, PeriodKind::Yearly] {
        let result =
            create_configured_note(root, &CreateRequest { day: Some("2026-09-23".into()), ..request(CreateKind::Period(kind)) }, now())
                .unwrap();
        assert_eq!(result.path, dated_path(rules.get(kind), period_date(kind, now().date())));
    }
}

#[test]
fn rejects_unsafe_paths_disabled_periods_unsupported_scripts_and_collisions_without_files() {
    let v = vault("rejects");
    let root = &v.0;
    let named = |title: &str| CreateRequest { title: Some(title.into()), ..request(CreateKind::Named) };
    assert!(create_configured_note(root, &named("../escape"), now()).is_err());
    assert!(create_configured_note(root, &request(CreateKind::Period(PeriodKind::Weekly)), now()).unwrap_err().contains("Enable weekly"));
    write(root, "Templates/Bad.md", "<%* process.exit() %>");
    let bad = CreateRequest { template: Some("Templates/Bad.md".into()), ..named("bad") };
    assert!(create_configured_note(root, &bad, now()).unwrap_err().contains("unsupported"));
    assert!(!root.join("01 Inbox/bad.md").exists());
    create_configured_note(root, &named("one"), now()).unwrap();
    assert!(create_configured_note(root, &named("one"), now()).unwrap_err().contains("already exists"));
    assert!(
        create_configured_note(root, &CreateRequest { day: Some("soon".into()), ..request(CreateKind::Period(PeriodKind::Daily)) }, now())
            .unwrap_err()
            .contains("valid date")
    );
}

#[test]
fn does_not_follow_symlink_templates() {
    let v = vault("links");
    let outside = vault("links-outside");
    let root = &v.0;
    write(&outside.0, "Secret.md", "private");
    std::os::unix::fs::symlink(outside.0.join("Secret.md"), root.join("Template.md")).unwrap();
    let error = template_preview(root, "Template.md", "test", &Default::default(), None, now()).unwrap_err();
    assert!(error.contains("Linked"), "{error}");
}

// `tests/note-properties.test.ts`: every creation path starts a note with them.

const STANDARD: &str = "---\ndate: \"2026-09-26\"\ntags: []\naliases: []\nrelated:\n  - \"[[2026-09-26]]\"\n";
const ZETTEL: &str = "---\ndate: \"2026-09-26\"\ntags:\n  - unique-note\naliases: []\nrelated:\n  - \"[[2026-09-26]]\"\n";

fn properties_now() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 9, 26).unwrap().and_hms_opt(9, 15, 0).unwrap()
}

#[test]
fn named_and_unique_notes_but_not_periodic_notes_only_unique_notes_are_tagged() {
    let v = vault("properties");
    let root = &v.0;
    let mut rules = Periods::default();
    *rules.get_mut(PeriodKind::Daily) =
        PeriodSettings { enabled: true, folder: "Journal".into(), format: "YYYY/MM/YYYY-MM-DD".into(), template: String::new() };
    configure_periods(root, &rules);
    let named =
        create_configured_note(root, &CreateRequest { title: Some("Reading list".into()), ..request(CreateKind::Named) }, properties_now())
            .unwrap();
    assert_eq!(named.content, format!("{STANDARD}---\n# Reading list\n\n"));
    assert_eq!(named.path, "01 Inbox/Reading list.md");
    let unique = create_configured_note(root, &request(CreateKind::Unique), properties_now()).unwrap();
    assert!(unique.content.starts_with(ZETTEL), "{}", unique.content);
    // A capture is a unique note with content: a Zettel too.
    let capture = CreateRequest { title: Some("quote".into()), content: Some("> passage\n".into()), ..request(CreateKind::Unique) };
    let capture = create_configured_note(root, &capture, properties_now()).unwrap();
    assert_eq!(capture.content, format!("{ZETTEL}---\n> passage\n"));
    assert_eq!(capture.path, "01 Inbox/202609260915 - quote.md");
    let day = create_configured_note(
        root,
        &CreateRequest { day: Some("2026-09-26".into()), ..request(CreateKind::Period(PeriodKind::Daily)) },
        properties_now(),
    )
    .unwrap();
    assert_eq!(day.content, "# 2026-09-26\n\n");
    assert_eq!(day.path, "Journal/2026/09/2026-09-26.md");
}

#[test]
fn keep_a_template_cursor_on_the_same_text_after_adding_them() {
    let v = vault("cursor");
    let root = &v.0;
    write(root, "Templates/Plain.md", "# {{title}}\nFirst line <% tp.file.cursor(1) %>here");
    configure(root, "uniqueTemplate", "Templates/Plain.md");
    let created = create_configured_note(root, &request(CreateKind::Unique), properties_now()).unwrap();
    assert!(created.content.starts_with(ZETTEL));
    assert_eq!(&created.content[created.cursor.unwrap()..], "here");
}

#[test]
fn explorer_notes_use_the_same_properties() {
    let v = vault("explorer");
    let root = &v.0;
    assert_eq!(vault_ops::settings::new_note_text(root, properties_now().date()), format!("{STANDARD}---\n"));
}
