//! Notes the Feeds and Piano applets write, as `createConfiguredNote`
//! writes its `feeds` and `piano` kinds (`electron/note-creation.ts`): in
//! the applet's folder (a saved article in a folder per feed), with the
//! content the applet gives and no template, starting with the new-note
//! properties (untagged). Written exclusively; a taken name gains ` 2`,
//! ` 3`… (a space, as books' notes do), except the Subscriptions note,
//! which is never written twice.

use chrono::NaiveDateTime;
use note_model::creation::properties::with_note_properties;
use std::io::Write as _;
use std::path::Path;
use vault_ops::creation::{Created, LIMIT, workspace_settings};
use vault_ops::paths::safe_path;

/// What a taken name does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    /// ` 2`, ` 3`… (saved articles, recordings).
    Number,
    /// "A note with this name already exists." (the Subscriptions note).
    Refuse,
}

/// `title` as a file name may be: no filename punctuation, at most 240
/// characters, no leading or trailing dot.
pub fn valid_title(title: &str) -> bool {
    !(title.is_empty()
        || title.encode_utf16().count() > 240
        || title.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 0x20)
        || title.starts_with('.')
        || title.ends_with('.'))
}

/// Writes `content` as the note `title` in `folder` (vault-relative). The
/// caller tells the vault index (`touched`).
pub fn create(root: &Path, folder: &str, title: &str, content: &str, now: NaiveDateTime, taken: Taken) -> Result<Created, String> {
    let settings = workspace_settings(root)?;
    if !valid_title(title) {
        return Err("Choose a valid filename without slashes or filename punctuation.".into());
    }
    let folder = folder.trim_matches('/');
    let path_for = |name: &str| if folder.is_empty() { format!("{name}.md") } else { format!("{folder}/{name}.md") };
    let (content, _) = with_note_properties(content, now.date(), Some(settings.periodic_notes.daily()), false);
    if content.len() > LIMIT {
        return Err("The template exceeds the 5 MB editor limit.".into());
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
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                if taken == Taken::Refuse {
                    return Err("A note with this name already exists. Choose another title.".into());
                }
                relative = path_for(&format!("{title} {}", attempt + 2));
            }
            Err(error) => return Err(error.to_string()),
        }
    }
    Err("Could not find an available unique filename.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_feeds_and_piano_notes_as_electron_does() {
        let dir = std::env::temp_dir().join(format!("notolibra-kind-notes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let now = chrono::NaiveDate::from_ymd_opt(2026, 9, 28).unwrap().and_hms_opt(9, 0, 0).unwrap();
        // `createConfiguredNote(root, { kind: 'feeds', feed: 'Example: Co', title: 'First post?' })`.
        let folder = format!("Feeds/{}", ::feeds::article::article_name("Example: Co"));
        let title = ::feeds::article::article_name("First post?");
        let first =
            create(&dir, &folder, &title, "---\nsource: \"https://example.com/posts/1\"\n---\n# First post\n", now, Taken::Number).unwrap();
        assert_eq!(first.path, "Feeds/Example Co/First post.md");
        assert!(first.content.contains("source: \"https://example.com/posts/1\""));
        assert!(first.content.contains("related:\n  - \"[[2026-09-28]]\""));
        assert!(!first.content.contains("unique-note"));
        assert_eq!(create(&dir, &folder, &title, "again", now, Taken::Number).unwrap().path, "Feeds/Example Co/First post 2.md");
        assert_eq!(create(&dir, "Feeds", "Subscriptions", "# Subscriptions\n", now, Taken::Refuse).unwrap().path, "Feeds/Subscriptions.md");
        assert!(create(&dir, "Feeds", "Subscriptions", "# Subscriptions\n", now, Taken::Refuse).is_err());
        // A recording, and a second take in the same minute.
        let piano =
            create(&dir, "Piano", "2026-09-28 09.00 Recording", "---\ninstrument: \"Test Piano\"\n---\n# Piano\n", now, Taken::Number)
                .unwrap();
        assert_eq!(piano.path, "Piano/2026-09-28 09.00 Recording.md");
        assert!(piano.content.starts_with("---\ndate: \"2026-09-28\"\ntags: []\naliases: []\nrelated:\n  - \"[[2026-09-28]]\"\ninstrument: \"Test Piano\"\n---\n# Piano\n"), "{}", piano.content);
        assert_eq!(
            create(&dir, "Piano", "2026-09-28 09.00 Recording", "x", now, Taken::Number).unwrap().path,
            "Piano/2026-09-28 09.00 Recording 2.md"
        );
        assert!(create(&dir, "Piano", "bad/name", "x", now, Taken::Number).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
