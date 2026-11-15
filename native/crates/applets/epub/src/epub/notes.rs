//! A book's notes, as the Electron reader keeps them (`annotations.ts`,
//! `EpubPane.tsx` `editNote`): Markdown is the only store. Any note linking
//! to the book with a `cfi=` fragment draws a highlight, a `bookmark=`
//! fragment marks a page; the book note names the book with `book:` (else
//! holds the most highlights) and the bookmarks note with `bookmarks:`.
//!
//! The notes' references come from the vault index (`crate::index`), read
//! once per version of each note; nothing is read here (until October 18,
//! 2026 the reader kept its own cache and walked the vault every 3 s).
//! Edits are line splices (`epub::book_note`) written to the
//! note's file, serialized per reader; the first creates the note in the
//! book's folder under the books folder (`readingNotesFolder`). An open
//! note view picks the change up from disk, as it picks up the Electron
//! app's edits (it reloads unless it holds unsaved edits of its own).

use epub::annotations::{self, ReaderBookmark, ReaderHighlight};
use std::path::Path;
use std::time::SystemTime;

/// What the reader knows of its book's notes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BookNotes {
    pub highlights: Vec<ReaderHighlight>,
    pub bookmarks: Vec<ReaderBookmark>,
    pub book_note: Option<String>,
    pub bookmark_note: Option<String>,
}

/// Every `.epub` in the vault (vault-relative) with its modification time,
/// from the vault index's catalog.
pub fn vault_books(root: &Path) -> Vec<(String, SystemTime)> {
    let index = crate::index::of(root);
    if !index.wait_ready(std::time::Duration::from_secs(5)) {
        return walk_books(root);
    }
    let mut books: Vec<(String, SystemTime)> = index
        .catalog()
        .with_extension("epub")
        .map(|e| (e.path.clone(), SystemTime::UNIX_EPOCH + std::time::Duration::from_nanos(e.stamp.modified.max(0) as u64)))
        .collect();
    books.sort();
    books
}

/// The books by a walk, before the index has scanned.
fn walk_books(root: &Path) -> Vec<(String, SystemTime)> {
    let mut books: Vec<(String, SystemTime)> = vault_index::catalog::walk(root, "")
        .into_iter()
        .filter(|e| !e.folder && vault_index::catalog::has_extension(&e.path, "epub"))
        .map(|e| (e.path, SystemTime::UNIX_EPOCH + std::time::Duration::from_nanos(e.stamp.modified.max(0) as u64)))
        .collect();
    books.sort();
    books
}

/// `bookNotesSelector`: this book's highlights and bookmarks from every
/// note, and which notes are its book and bookmarks notes. Blocking (it
/// waits for the index's first scan): run it off the UI thread.
pub fn scan(root: &Path, book: &str) -> BookNotes {
    let index = crate::index::of(root);
    index.wait_ready(std::time::Duration::from_secs(10));
    let resolver = index.epub_resolver();
    let resolve = |from: &str, target: &str| resolver.resolve(from, target);
    let mut records = index.records();
    records.sort_by(|a, b| a.path.cmp(&b.path));
    let mut scans = Vec::new();
    for note in &records {
        // Notes that never mention a book need no look.
        if !note.references.iter().any(|r| {
            let target = r.target.to_ascii_lowercase();
            target.contains(".epub") || target.contains("cfi") || target.contains("bookmark")
        }) {
            continue;
        }
        scans.push(annotations::scan(&note.path, &note.title, &note.references, book, &resolve));
    }
    let selected = annotations::select(&scans);
    BookNotes {
        highlights: selected.highlights,
        bookmarks: selected.bookmarks,
        book_note: selected.book_note,
        bookmark_note: selected.bookmark_note,
    }
}

/// Which of the book's two notes an edit goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Highlights,
    Bookmarks,
}

/// One serialized edit (`editNote`): the target note if known, the other
/// note (for the shared book folder), and the change.
pub struct Edit {
    pub which: Which,
    pub book: String,
    pub title: String,
    pub author: String,
    pub existing: Option<String>,
    pub sibling: Option<String>,
    pub change: Box<dyn FnOnce(&str) -> String + Send>,
}

/// The outcome: the note's path, and whether it was created.
pub struct Edited {
    pub path: String,
    pub created: bool,
}

/// Applies an edit on disk. An existing note is read, changed and written
/// back through a temporary file; a missing one is created in the book's
/// folder (`createConfigured({ kind: 'book', … })`).
pub fn apply(root: &Path, edit: Edit) -> Result<Option<Edited>, String> {
    if let Some(target) = &edit.existing {
        let absolute = vault_ops::paths::safe_path(root, target, false)?;
        if absolute.is_file() {
            let current = std::fs::read_to_string(&absolute).map_err(|e| e.to_string())?;
            let crlf = current.contains("\r\n");
            let text = current.replace("\r\n", "\n");
            let next = (edit.change)(&text);
            if next == text {
                return Ok(None);
            }
            let out = if crlf { next.replace('\n', "\r\n") } else { next };
            let temporary = absolute.with_extension(format!("md.tmp-{}", std::process::id()));
            std::fs::write(&temporary, out).map_err(|e| e.to_string())?;
            std::fs::rename(&temporary, &absolute).map_err(|e| e.to_string())?;
            return Ok(Some(Edited { path: target.clone(), created: false }));
        }
    }
    let name = if edit.title.trim().is_empty() {
        edit.book.rsplit('/').next().unwrap_or(&edit.book).trim_end_matches(".epub").to_owned()
    } else {
        edit.title.clone()
    };
    let folder = epub::book_note::book_note_title(&name);
    let books = epub::notes_folder::reading_notes_folder(root).trim_matches('/').to_owned();
    // A note created when its sibling already sits in a book folder joins it.
    let book_folder = edit
        .sibling
        .as_deref()
        .map(|sibling| sibling.split('/').collect::<Vec<_>>())
        .filter(|parts| parts.len() == books.split('/').count() + 2 && parts[..parts.len() - 2].join("/") == books)
        .map(|parts| parts[parts.len() - 2].to_owned())
        .unwrap_or_else(|| folder.clone());
    let (title, template) = match edit.which {
        Which::Highlights => (folder.clone(), epub::book_note::book_note_template(&edit.book, &edit.author)),
        Which::Bookmarks => {
            (epub::book_note::bookmark_note_title(&name), epub::book_note::bookmark_note_template(&edit.book, &edit.author))
        }
    };
    let content = (edit.change)(&template);
    let now = chrono::Local::now().naive_local();
    let path = epub::notes_folder::create_book_note(root, &books, &book_folder, &title, &content, now)?;
    Ok(Some(Edited { path, created: true }))
}
