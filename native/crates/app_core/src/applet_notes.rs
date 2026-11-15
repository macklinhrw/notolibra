//! Notes that applets open on a canvas of their own (artboards, libraries;
//! drawings can use it too): creating them as `createConfiguredNote` does
//! for its `artboard` and `library` kinds (`electron/note-creation.ts`), and
//! finding them.
//!
//! - **Creating:** in the applet's folder (a settings key, trimmed of
//!   slashes), with the content the applet gives, never a template, with the
//!   Unique Note properties every new note but a periodic one starts with
//!   (`withNoteProperties`, untagged). Written exclusively; a name in use
//!   gains `-2`, `-3`… as unique notes' do.
//! - **Finding:** an applet note is told by its frontmatter alone
//!   (`note_model::rename::applet_kind`: `artboard: v1`, `library: v1`).

use chrono::NaiveDateTime;
use note_model::creation::moment;
use note_model::creation::properties::with_note_properties;
use std::io::Write as _;
use std::path::Path;
use vault_ops::creation::{Created, LIMIT, workspace_settings};
use vault_ops::paths::safe_path;

/// `Artboard YYYY-MM-DD HH.mm.ss`, the title `createConfigured({ kind: 'artboard' })` gives.
pub fn artboard_title(now: NaiveDateTime) -> String {
    format!("Artboard {}", moment::format(now, "YYYY-MM-DD HH.mm.ss"))
}

/// A folder setting as `createConfiguredNote` uses it: `value || fallback`,
/// without leading or trailing slashes.
pub fn folder_setting(value: &str, fallback: &str) -> String {
    let value = if value.is_empty() { fallback } else { value };
    value.trim_matches('/').to_owned()
}

/// Writes a new applet note `title` in `folder` holding `content` (with the
/// new-note properties added), trying `title-2`, `title-3`… while taken.
pub fn create(root: &Path, folder: &str, title: &str, content: &str, now: NaiveDateTime) -> Result<Created, String> {
    let settings = workspace_settings(root)?;
    let invalid = title.is_empty()
        || title.encode_utf16().count() > 240
        || title.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '\u{0}'..='\u{1f}'))
        || title.starts_with('.')
        || title.ends_with('.');
    if invalid {
        return Err("Choose a valid filename without slashes or filename punctuation.".into());
    }
    let folder = folder.trim_matches('/');
    let path_for = |name: &str| if folder.is_empty() { format!("{name}.md") } else { format!("{folder}/{name}.md") };
    let (content, _) = with_note_properties(content, now.date(), Some(settings.periodic_notes.daily()), false);
    if content.len() > LIMIT {
        return Err("The note exceeds the 5 MB editor limit.".into());
    }
    let mut relative = path_for(title);
    for attempt in 0..1000 {
        let absolute = safe_path(root, &relative, true)?;
        if let Some(parent) = absolute.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&absolute) {
            Ok(mut file) => {
                file.write_all(content.as_bytes()).map_err(|e| e.to_string())?;
                return Ok(Created { path: relative, content, cursor: None, created: true });
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => relative = path_for(&format!("{title}-{}", attempt + 2)),
            Err(error) => return Err(error.to_string()),
        }
    }
    Err("Could not find an available unique filename.".into())
}

/// Whether the file at `absolute` is an applet note of `kind`, from its first 8 KB.
pub fn is_kind(absolute: &Path, kind: &str) -> bool {
    use std::io::Read as _;
    let Ok(mut file) = std::fs::File::open(absolute) else { return false };
    let mut head = vec![0u8; 8192];
    let Ok(read) = file.read(&mut head) else { return false };
    head.truncate(read);
    let text = String::from_utf8_lossy(&head);
    note_model::rename::applet_kind(&text) == Some(kind)
}

/// The first note of `kind` under `folder`, in the order of `notes` (vault paths).
pub fn first_of_kind<'a>(root: &Path, notes: impl IntoIterator<Item = &'a str>, folder: &str, kind: &str) -> Option<String> {
    let prefix = format!("{}/", folder.trim_matches('/'));
    notes
        .into_iter()
        .filter(|path| path.starts_with(&prefix) || folder.trim_matches('/').is_empty())
        .find(|path| is_kind(&root.join(path), kind))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2026, 10, 18).unwrap().and_hms_opt(14, 5, 9).unwrap()
    }

    #[test]
    fn creates_applet_notes_with_properties_and_suffixes() {
        let dir = std::env::temp_dir().join(format!("notolibra-applet-notes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.as_path();
        assert_eq!(artboard_title(now()), "Artboard 2026-10-18 14.05.09");
        assert_eq!(folder_setting("", "Artboards"), "Artboards");
        assert_eq!(folder_setting("/Boards/", "Artboards"), "Boards");
        let content = "---\nartboard: v1\n---\n%%\n```artboard\n{\"version\":1,\"items\":[]}\n```\n%%\n";
        let first = create(root, "Artboards", "Artboard 2026-10-18 14.05.09", content, now()).unwrap();
        assert_eq!(first.path, "Artboards/Artboard 2026-10-18 14.05.09.md");
        assert!(first.content.starts_with("---\n") && first.content.contains("artboard: v1"), "{}", first.content);
        assert!(!first.content.contains("unique-note"));
        let second = create(root, "Artboards", "Artboard 2026-10-18 14.05.09", content, now()).unwrap();
        assert_eq!(second.path, "Artboards/Artboard 2026-10-18 14.05.09-2.md");
        assert!(is_kind(&root.join(&first.path), "artboard"));
        assert!(!is_kind(&root.join(&first.path), "library"));
        assert_eq!(first_of_kind(root, ["Artboards/x.md", first.path.as_str()], "Artboards", "artboard"), Some(first.path.clone()));
        assert!(create(root, "Artboards", "bad/name", content, now()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
