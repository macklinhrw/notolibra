//! tests/epub-book-note.test.ts, "book note".

use super::*;
use crate::cfi::compare_str;
use crate::highlights::HighlightColor::{Important, Note, Red, Yellow};

const BOOK: &str = "Books/Letters from a Stoic.epub";

fn first() -> BookHighlight {
    BookHighlight {
        cfi: "epubcfi(/6/14!/4/2,/1:0,/1:40)".into(),
        color: Yellow,
        text: "Judging from what you tell me".into(),
        chapter: "Letter II".into(),
    }
}
fn later() -> BookHighlight {
    BookHighlight {
        cfi: "epubcfi(/6/14!/4/6,/1:0,/1:20)".into(),
        color: Red,
        text: "Be careful, however".into(),
        chapter: "Letter II".into(),
    }
}
fn earlier() -> BookHighlight {
    BookHighlight {
        cfi: "epubcfi(/6/12!/4/2,/1:0,/1:12)".into(),
        color: Note,
        text: "Continue to act thus".into(),
        chapter: "Letter I".into(),
    }
}
fn template() -> String {
    book_note_template(BOOK, "Seneca")
}
fn link(highlight: &BookHighlight, label: &str) -> String {
    highlight_link(BOOK, &HighlightLocation { cfi: highlight.cfi.clone(), color: highlight.color }, label)
}
fn add(markdown: &str, highlight: &BookHighlight) -> String {
    add_highlight(markdown, BOOK, highlight, &compare_str, "")
}

#[test]
fn creates_chapter_sections_and_keeps_highlights_in_book_order() {
    let note = add(&add(&add(&template(), &first()), &later()), &earlier());
    let expected = format!(
        "---\nbook: \"[[Books/Letters from a Stoic.epub]]\"\nauthor: \"Seneca\"\n---\n\n## Letter I\n\n- Continue to act thus ({})\n\n## Letter II\n\n- Judging from what you tell me ({})\n- Be careful, however ({})\n",
        link(&earlier(), "Letter I"),
        link(&first(), "Letter II"),
        link(&later(), "Letter II")
    );
    assert_eq!(note, expected);
    assert_eq!(note_entries(&note, BOOK).iter().map(|entry| entry.color).collect::<Vec<_>>(), [Note, Yellow, Red]);
}

#[test]
fn orders_within_a_chapter_and_never_duplicates_a_cfi() {
    let note = add(&add(&template(), &later()), &first());
    assert_eq!(note_entries(&note, BOOK).iter().map(|entry| entry.cfi.clone()).collect::<Vec<_>>(), [first().cfi, later().cfi]);
    let recoloured = add(&note, &BookHighlight { color: Important, ..first() });
    assert_eq!(note_entries(&recoloured, BOOK).iter().map(|entry| entry.color).collect::<Vec<_>>(), [Important, Red]);
}

#[test]
fn edits_comments_as_nested_bullets_and_preserves_surrounding_writing() {
    let note = format!("{}\nMy own summary paragraph.\n", add(&template(), &first()));
    let commented = set_highlight_comment(&note, BOOK, &first().cfi, "Restlessness\nsign of a sick mind");
    assert!(commented.contains(&format!(
        "- Judging from what you tell me ({})\n  - Restlessness\n  - sign of a sick mind\n\nMy own summary paragraph.",
        link(&first(), "Letter II")
    )));
    assert_eq!(find_entry(&commented, BOOK, &first().cfi).unwrap().comment, "Restlessness\nsign of a sick mind");
    let edited = set_highlight_comment(&commented, BOOK, &first().cfi, "Only this");
    assert_eq!(find_entry(&edited, BOOK, &first().cfi).unwrap().comment, "Only this");
    assert_eq!(set_highlight_comment(&edited, BOOK, &first().cfi, ""), note);
}

#[test]
fn changes_colour_only_in_the_matching_link() {
    let note = add(&add(&template(), &first()), &later());
    let changed = set_highlight_color(&note, BOOK, &later().cfi, Note);
    assert_eq!(note_entries(&changed, BOOK).iter().map(|entry| entry.color).collect::<Vec<_>>(), [Yellow, Note]);
    assert!(changed.contains("|Letter II]]"));
}

#[test]
fn removes_the_item_and_an_emptied_chapter_heading() {
    let note = add(&add(&template(), &first()), &earlier());
    let removed = remove_highlight(&note, BOOK, &earlier().cfi);
    assert_eq!(removed, add(&template(), &first()));
    assert_eq!(remove_highlight(&removed, BOOK, &first().cfi), format!("{}\n", js::trim_end(&template())));
}

#[test]
fn escapes_markdown_in_quotes_and_ignores_other_books_and_code() {
    let note = add(&template(), &BookHighlight { text: "# Not a heading *really* [x]\n\nSecond paragraph".into(), ..first() });
    assert!(note.contains(&format!("- \\# Not a heading \\*really\\* \\[x\\]\n  Second paragraph ({})\n", link(&first(), "Letter II"))));
    let other_link = highlight_link("Other.epub", &HighlightLocation { cfi: later().cfi, color: later().color }, "x");
    let other = format!("{note}\n```\n## Letter II\n- {other_link}\n```\n");
    assert_eq!(note_entries(&other, BOOK).len(), 1);
    assert_eq!(note_entries(&other, "Other.epub").len(), 0);
}

#[test]
fn moves_an_older_notes_own_line_source_links_to_the_end_of_their_quotes_on_the_next_edit() {
    let template = template();
    let (a, b) = (link(&first(), "Letter II"), link(&later(), "Letter II"));
    let older = format!(
        "{template}\n## Letter II\n\n- Judging from what you tell me\n  {a}\n  - A comment\n- Be careful,\n  however\n  {b}\n\nMy own writing.\n"
    );
    assert_eq!(note_entries(&older, BOOK).iter().map(|entry| entry.cfi.clone()).collect::<Vec<_>>(), [first().cfi, later().cfi]);
    let changed = set_highlight_color(&older, BOOK, &later().cfi, Note);
    let recoloured = link(&BookHighlight { color: Note, ..later() }, "Letter II");
    assert_eq!(
        changed,
        format!(
            "{template}\n## Letter II\n\n- Judging from what you tell me ({a})\n  - A comment\n- Be careful,\n  however ({recoloured})\n\nMy own writing.\n"
        )
    );
    assert_eq!(find_entry(&changed, BOOK, &first().cfi).unwrap().comment, "A comment");
}

#[test]
fn keeps_bookmarks_in_their_own_note_in_book_order_under_chapter_headings() {
    let page = BookBookmark {
        cfi: "epubcfi(/6/14!/4/2/1:0)".into(),
        text: "where they can find hospitality but no real friendships. The same must needs be the case".into(),
        chapter: "Letter II".into(),
    };
    let earlier_page = BookBookmark { cfi: "epubcfi(/6/12!/4/2/1:0)".into(), text: String::new(), chapter: "Letter I".into() };
    let template = bookmark_note_template(BOOK, "Seneca");
    assert_eq!(template, "---\nbookmarks: \"[[Books/Letters from a Stoic.epub]]\"\nauthor: \"Seneca\"\n---\n");
    let mut note = add_bookmark(&template, BOOK, &page, &compare_str);
    note = add_bookmark(&note, BOOK, &earlier_page, &compare_str);
    assert_eq!(add_bookmark(&note, BOOK, &page, &compare_str), note);
    assert_eq!(
        note,
        format!(
            "{template}\n## Letter I\n\n- {}\n\n## Letter II\n\n- where they can find hospitality but no real friendships. The same must… ({})\n",
            bookmark_link(BOOK, &earlier_page.cfi, "Letter I"),
            bookmark_link(BOOK, &page.cfi, "Letter II")
        )
    );
    assert_eq!(
        bookmark_entries(&note, BOOK).iter().map(|entry| entry.cfi.clone()).collect::<Vec<_>>(),
        [earlier_page.cfi.clone(), page.cfi.clone()]
    );
    // Bookmarks are not highlights, and highlights are not bookmarks.
    assert_eq!(note_entries(&note, BOOK), []);
    assert_eq!(bookmark_entries(&add(&book_note_template(BOOK, ""), &first()), BOOK), []);
    assert_eq!(remove_bookmark(&remove_bookmark(&note, BOOK, &page.cfi), BOOK, &earlier_page.cfi), template);
    assert_eq!(bookmark_note_title("Letters from a Stoic: Classics"), "Letters from a Stoic - Classics - Bookmarks");
}

#[test]
fn names_notes_after_the_book_with_filename_safe_punctuation() {
    assert_eq!(book_note_title("Man's Search for Meaning: An Introduction"), "Man's Search for Meaning - An Introduction");
    assert_eq!(book_note_title("A/B? \"C\""), "A B C");
    assert_eq!(book_note_title("..."), "Untitled book");
}

#[test]
fn regex_ports_match_the_typescript() {
    assert_eq!(heading("## Letter II ##"), Some("Letter II"));
    assert_eq!(heading("##   A # B  "), Some("A # B"));
    assert_eq!(heading("## #"), Some("#"));
    assert_eq!(heading("### x"), None);
    assert_eq!(child_bullet("    - x"), Some("x"));
    assert_eq!(child_bullet("     - x"), None);
    assert_eq!(escape_text("1. a == b === c"), "1\\. a =\\= b =\\== c");
    assert_eq!(escape_text("- x"), "\\- x");
    assert_eq!(escape_text("####### x"), "####### x");
    assert_eq!(paragraphs("a \n b  c\n\nd"), ["a", "b  c", "d"]);
    assert_eq!(book_note_title("a : : b"), "a - - b");
    let links = wiki_links("x [[a#b|c]] [[d#e]] [[f]] [[g#h|i]");
    assert_eq!(links.iter().map(|l| (l.target, l.fragment, l.label)).collect::<Vec<_>>(), [("a", "b", Some("c")), ("d", "e", None)]);
    assert!(same_book("Letters%20from%20a%20Stoic", BOOK));
    assert!(same_book("/Books/Letters from a Stoic.EPUB", "Books/Letters from a Stoic.EPUB"));
}
