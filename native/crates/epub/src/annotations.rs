//! A reader's highlights and bookmarks, derived from notes: the pure part
//! of `src/epub/annotations.ts` (`itemText`, `scan`, and the book-note
//! choice in `bookNotesSelector`; the per-note cache stays with the caller).
//!
//! Any note linking to the book with a `cfi=` fragment draws a highlight,
//! and a `bookmark=` fragment marks a page. Positions are UTF-8 byte
//! offsets (`NoteReference::excerpt.from`), where the TypeScript's are UTF-16.

use crate::highlights::{HighlightColor, parse_bookmark_fragment, parse_highlight_fragment};
use crate::js;
use note_model::references::NoteReference;

/// `ReaderHighlight`: `text` is the quote without its source link,
/// `chapter` its heading.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReaderHighlight {
    pub cfi: String,
    pub color: HighlightColor,
    pub text: String,
    pub chapter: String,
    pub note_path: String,
    pub note_title: String,
    pub position: usize,
}

/// `ReaderBookmark`: `text` is the bookmark's words without its link.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReaderBookmark {
    pub cfi: String,
    pub text: String,
    pub chapter: String,
    pub note_path: String,
    pub position: usize,
}

/// `Scan`: one note's highlights and bookmarks of the book, and whether it
/// names the book as `book:` (`property`) or `bookmarks:`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scan {
    pub highlights: Vec<ReaderHighlight>,
    pub bookmarks: Vec<ReaderBookmark>,
    pub property: bool,
    pub bookmarks_property: bool,
    pub note_path: String,
}

/// `BookNotes`: every highlight and bookmark, and the chosen notes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selected {
    pub highlights: Vec<ReaderHighlight>,
    pub bookmarks: Vec<ReaderBookmark>,
    pub book_note: Option<String>,
    pub bookmark_note: Option<String>,
}

/// `fragmentOf(target)`: the fragment of a `brain-note:` address (decoded)
/// or a Markdown destination; empty without one, `None` where decoding fails.
fn fragment_of(target: &str) -> Option<String> {
    let value = match target.strip_prefix("brain-note:") {
        Some(rest) => js::decode_uri_component(rest)?,
        None => target.to_owned(),
    };
    Some(value.find('#').map(|hash| value[hash + 1..].to_owned()).unwrap_or_default())
}

/// `.replace(/\s*\([^()]*\)\s*$/, '')`: the last parenthesised group at the
/// end, with the whitespace around it.
fn without_trailing_parentheses(snippet: &str) -> &str {
    let trimmed = js::trim_end(snippet);
    if !trimmed.ends_with(')') {
        return snippet;
    }
    let inner = &trimmed[..trimmed.len() - 1];
    let Some(open) = inner.rfind(['(', ')']) else { return snippet };
    if inner.as_bytes()[open] != b'(' {
        return snippet;
    }
    js::trim_end(&inner[..open])
}

/// `itemText(snippet, chapter)`: an item's words without its source link,
/// the link in parentheses at its end, or on its own last line (notes
/// written before 0.2.201), where it shows as the chapter.
pub fn item_text(snippet: &str, chapter: &str) -> String {
    let mut lines: Vec<&str> = without_trailing_parentheses(snippet).split('\n').map(js::trim).filter(|line| !line.is_empty()).collect();
    if lines.len() > 1 && lines.last() == Some(&chapter) {
        lines.pop();
    }
    lines.join(" ")
}

/// `scan(note, references, book, resolve)`: `resolve(from note, raw target)`
/// gives the vault path a reference names.
pub fn scan(
    note_path: &str,
    note_title: &str,
    references: &[NoteReference],
    book: &str,
    resolve: &dyn Fn(&str, &str) -> Option<String>,
) -> Scan {
    let mut result = Scan { note_path: note_path.to_owned(), ..Scan::default() };
    for reference in references {
        let Some(fragment) = fragment_of(&reference.target) else { continue };
        if resolve(note_path, &reference.target).as_deref() != Some(book) {
            continue;
        }
        let excerpt = &reference.excerpt;
        let location = if fragment.is_empty() { None } else { parse_highlight_fragment(&fragment) };
        let bookmark = if fragment.is_empty() || location.is_some() { None } else { parse_bookmark_fragment(&fragment) };
        let chapter = excerpt.context.last().cloned().unwrap_or_default();
        let properties = |key: &str| {
            fragment.is_empty()
                && excerpt.context.first().map(String::as_str) == Some("Properties")
                && excerpt.context.get(1).map(String::as_str) == Some(key)
        };
        if let Some(location) = location {
            result.highlights.push(ReaderHighlight {
                cfi: location.cfi,
                color: location.color,
                text: item_text(&excerpt.snippet, &chapter),
                chapter,
                note_path: note_path.to_owned(),
                note_title: note_title.to_owned(),
                position: excerpt.from,
            });
        } else if let Some(cfi) = bookmark {
            result.bookmarks.push(ReaderBookmark {
                cfi,
                text: item_text(&excerpt.snippet, &chapter),
                chapter,
                note_path: note_path.to_owned(),
                position: excerpt.from,
            });
        } else if properties("book") {
            result.property = true;
        } else if properties("bookmarks") {
            result.bookmarks_property = true;
        }
    }
    result
}

#[derive(Clone, Copy)]
struct Candidate<'a> {
    path: &'a str,
    property: bool,
    count: usize,
}

/// `better(candidate, current)`: a declaring note beats a counting one,
/// then more items win; ties keep the earlier note.
fn better(candidate: Candidate, current: Option<Candidate>) -> bool {
    (candidate.property || candidate.count > 0)
        && match current {
            None => true,
            Some(current) => {
                (candidate.property && !current.property) || (candidate.property == current.property && candidate.count > current.count)
            }
        }
}

/// The selection in `bookNotesSelector`, over notes in vault order: the
/// book note declares `book: [[…]]`, otherwise it holds most highlights;
/// the bookmarks note likewise declares `bookmarks: [[…]]` and is never the
/// book note.
pub fn select(scans: &[Scan]) -> Selected {
    let mut selected = Selected::default();
    let (mut book_note, mut bookmark_note): (Option<Candidate>, Option<Candidate>) = (None, None);
    for scan in scans {
        selected.highlights.extend(scan.highlights.iter().cloned());
        selected.bookmarks.extend(scan.bookmarks.iter().cloned());
        let candidate = Candidate { path: &scan.note_path, property: scan.property, count: scan.highlights.len() };
        if !(scan.bookmarks_property && !scan.property) && better(candidate, book_note) {
            book_note = Some(candidate);
        }
        let marks = Candidate { path: &scan.note_path, property: scan.bookmarks_property, count: scan.bookmarks.len() };
        if better(marks, bookmark_note) {
            bookmark_note = Some(marks);
        }
    }
    selected.book_note = book_note.map(|note| note.path.to_owned());
    selected.bookmark_note = bookmark_note.map(|note| note.path.to_owned());
    selected
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book_note::{BookBookmark, BookHighlight, add_bookmark, add_highlight, book_note_template, bookmark_note_template};
    use crate::cfi::compare_str;
    use note_model::references::note_references;

    const BOOK: &str = "books/Letters from a Stoic.epub";

    /// Resolves wiki links by exact path, as `pageResolver` does for the book.
    fn resolve(_from: &str, target: &str) -> Option<String> {
        let path = target
            .strip_prefix("brain-note:")
            .map(|rest| js::decode_uri_component(rest).unwrap_or_default())
            .unwrap_or_else(|| target.to_owned());
        let path = path.split('#').next().unwrap_or("").to_owned();
        (path == BOOK || path == BOOK.trim_end_matches(".epub")).then(|| BOOK.to_owned())
    }

    fn note(path: &str, content: &str) -> Scan {
        let title = path.rsplit('/').next().unwrap().trim_end_matches(".md");
        scan(path, title, &note_references(content), BOOK, &resolve)
    }

    fn highlight() -> BookHighlight {
        BookHighlight {
            cfi: "epubcfi(/6/14!/4/2,/1:0,/1:40)".into(),
            color: HighlightColor::Yellow,
            text: "Judging from what you tell me".into(),
            chapter: "Letter II".into(),
        }
    }

    fn page() -> BookBookmark {
        BookBookmark {
            cfi: "epubcfi(/6/14!/4/6/1:0)".into(),
            text: "Be careful, however, that there is no element".into(),
            chapter: "Letter II".into(),
        }
    }

    /// tests/epub-annotations.test.ts
    #[test]
    fn finds_the_highlights_note_and_the_bookmarks_note_separately() {
        let highlights =
            note("Book notes/Stoic/Stoic.md", &add_highlight(&book_note_template(BOOK, ""), BOOK, &highlight(), &compare_str, ""));
        let marks =
            note("Book notes/Stoic/Stoic - Bookmarks.md", &add_bookmark(&bookmark_note_template(BOOK, ""), BOOK, &page(), &compare_str));
        let found = select(&[marks.clone(), highlights.clone()]);
        assert_eq!(found.book_note.as_deref(), Some(highlights.note_path.as_str()));
        assert_eq!(found.bookmark_note.as_deref(), Some(marks.note_path.as_str()));
        assert_eq!(found.highlights.iter().map(|item| item.cfi.as_str()).collect::<Vec<_>>(), [highlight().cfi]);
        assert_eq!(found.bookmarks.len(), 1);
        let bookmark = &found.bookmarks[0];
        assert_eq!(
            (bookmark.cfi.as_str(), bookmark.text.as_str(), bookmark.chapter.as_str(), bookmark.note_path.as_str()),
            (page().cfi.as_str(), "Be careful, however, that there is no element", "Letter II", marks.note_path.as_str())
        );
    }

    #[test]
    fn never_takes_the_bookmarks_note_for_the_highlights_note_even_when_it_is_empty() {
        let empty = note("Book notes/Stoic/Stoic - Bookmarks.md", &bookmark_note_template(BOOK, ""));
        let found = select(&[empty.clone()]);
        assert_eq!(found.book_note, None);
        assert_eq!(found.bookmark_note.as_deref(), Some(empty.note_path.as_str()));
    }

    #[test]
    fn item_text_drops_the_source_link() {
        assert_eq!(item_text("Judging from what you tell me ([[x|Letter II]])", "Letter II"), "Judging from what you tell me");
        assert_eq!(item_text("Quote\nsecond line\nLetter II", "Letter II"), "Quote second line");
        assert_eq!(item_text("A (b) c", "x"), "A (b) c");
        assert_eq!(item_text("A (b (c))", "x"), "A (b (c))");
    }
}
