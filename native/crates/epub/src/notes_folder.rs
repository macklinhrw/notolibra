//! Book notes' files: the `book` kind of `createConfiguredNote`
//! (`electron/note-creation.ts`) and the `readingNotesFolder` setting
//! (`src/shared/settings.ts`, labelled Books folder).
//!
//! Every book has a folder of notes under the books folder:
//! `<books folder>/<Book title>/<Book title>.md` holds highlights and
//! `<Book title> - Bookmarks.md` bookmarks (docs/epub-reader.md, "Book
//! folders and bookmarks"). Notes are created exclusively; a title an
//! unrelated note already uses gains ` 2`, ` 3`…

use crate::js;
use chrono::NaiveDateTime;
use note_model::creation::properties::with_note_properties;
use note_model::frontmatter::{PropertyValue, inspect_frontmatter};
use std::io::Write as _;
use std::path::Path;
use vault_ops::creation::{LIMIT, settings_text, workspace_settings};
use vault_ops::paths::safe_path;

/// `defaultBooksFolder`.
pub const DEFAULT_BOOKS_FOLDER: &str = "Book notes";

/// The settings note's `readingNotesFolder`, `Book notes` when unset (an
/// empty value is kept: [`create_book_note`] reads it as the default). A
/// value that isn't text fails the settings read, as the schema's decode
/// does.
pub fn reading_notes_folder_checked(root: &Path) -> Result<String, String> {
    let text = settings_text(root)?;
    let header = inspect_frontmatter(&text);
    match header.properties().iter().find(|property| property.name == "readingNotesFolder").map(|property| &property.value) {
        None => Ok(DEFAULT_BOOKS_FOLDER.into()),
        Some(PropertyValue::Text(folder)) => Ok(folder.clone()),
        Some(_) => Err("readingNotesFolder must be text.".into()),
    }
}

/// `settings.readingNotesFolder`: [`reading_notes_folder_checked`], with
/// the default when the settings can't be read.
pub fn reading_notes_folder(root: &Path) -> String {
    reading_notes_folder_checked(root).unwrap_or_else(|_| DEFAULT_BOOKS_FOLDER.into())
}

/// The filename rule both names follow: `/[<>:"/\\|?*\x00-\x1f]/`, at most
/// 240 UTF-16 units, no leading or trailing dot.
fn invalid_name(name: &str) -> bool {
    name.is_empty()
        || js::utf16_len(name) > 240
        || name.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '\u{0}'..='\u{1f}'))
        || name.starts_with('.')
        || name.ends_with('.')
}

/// `createConfiguredNote(root, { kind: 'book', book, title, content })`:
/// the new note's vault-relative path. `books_folder` is the
/// `readingNotesFolder` setting (empty for the default); `book` names the
/// book's folder (the title when empty).
pub fn create_book_note(
    root: &Path,
    books_folder: &str,
    book: &str,
    title: &str,
    content: &str,
    now: NaiveDateTime,
) -> Result<String, String> {
    let settings = workspace_settings(root)?;
    let mut title = js::trim(title);
    if title.len() >= 3 && title[title.len() - 3..].eq_ignore_ascii_case(".md") {
        title = &title[..title.len() - 3];
    }
    let book = match js::trim(book) {
        "" => title,
        book => book,
    };
    if invalid_name(book) {
        return Err("The book needs a valid folder name.".into());
    }
    let base = if books_folder.is_empty() { DEFAULT_BOOKS_FOLDER } else { books_folder };
    let folder = format!("{}/{book}", base.trim_matches('/'));
    if invalid_name(title) {
        return Err("Choose a valid filename without slashes or filename punctuation.".into());
    }
    let mut relative = format!("{folder}/{title}.md");
    for attempt in 0..1000 {
        // Every new note but a periodic one starts with the Unique Note
        // properties, linked to today's daily note.
        let (content, _) = with_note_properties(content, now.date(), Some(settings.periodic_notes.daily()), false);
        let absolute = safe_path(root, &relative, true)?;
        if content.len() > LIMIT {
            return Err("The template exceeds the 5 MB editor limit.".into());
        }
        if let Some(parent) = absolute.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&absolute) {
            Ok(mut file) => {
                file.write_all(content.as_bytes()).map_err(|error| error.to_string())?;
                return Ok(relative);
            }
            // An unrelated note may already use a book's title; never write into it.
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => relative = format!("{folder}/{title} {}.md", attempt + 2),
            Err(error) => return Err(error.to_string()),
        }
    }
    Err("Could not find an available unique filename.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn vault(name: &str) -> PathBuf {
        let dir = PathBuf::from(format!("/tmp/epub-notes-folder-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn now() -> NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2026, 10, 18).unwrap().and_hms_opt(9, 30, 0).unwrap()
    }

    #[test]
    fn creates_book_notes_in_a_folder_per_book_with_numbered_suffixes() {
        let root = vault("create");
        let first =
            create_book_note(&root, "", "Letters from a Stoic", "Letters from a Stoic", "---\nbook: \"[[a.epub]]\"\n---\n", now()).unwrap();
        assert_eq!(first, "Book notes/Letters from a Stoic/Letters from a Stoic.md");
        let text = std::fs::read_to_string(root.join(&first)).unwrap();
        assert!(text.starts_with("---\n") && text.contains("\nbook: \"[[a.epub]]\"\n"));
        assert!(text.contains("date: \"2026-10-18\""));
        assert!(text.contains("tags: []"));
        let second = create_book_note(&root, "", "Letters from a Stoic", "Letters from a Stoic.md", "x", now()).unwrap();
        assert_eq!(second, "Book notes/Letters from a Stoic/Letters from a Stoic 2.md");
        let marks = create_book_note(&root, "/Reading/Books/", "", "Stoic - Bookmarks", "", now()).unwrap();
        assert_eq!(marks, "Reading/Books/Stoic - Bookmarks/Stoic - Bookmarks.md");
        assert_eq!(create_book_note(&root, "", "Bad: name", "T", "", now()), Err("The book needs a valid folder name.".into()));
        assert_eq!(create_book_note(&root, "", "Book.", "T", "", now()), Err("The book needs a valid folder name.".into()));
        assert_eq!(
            create_book_note(&root, "", "Book", "a/b", "", now()),
            Err("Choose a valid filename without slashes or filename punctuation.".into())
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reads_the_books_folder_setting() {
        let root = vault("setting");
        assert_eq!(reading_notes_folder(&root), "Book notes");
        std::fs::create_dir_all(root.join(".second-brain")).unwrap();
        std::fs::write(root.join(".second-brain/settings.md"), "---\nreadingNotesFolder: Reading/Books\n---\n").unwrap();
        assert_eq!(reading_notes_folder(&root), "Reading/Books");
        std::fs::write(root.join(".second-brain/settings.md"), "---\nreadingNotesFolder: 3\n---\n").unwrap();
        assert_eq!(reading_notes_folder_checked(&root), Err("readingNotesFolder must be text.".into()));
        assert_eq!(reading_notes_folder(&root), "Book notes");
        let _ = std::fs::remove_dir_all(&root);
    }
}
