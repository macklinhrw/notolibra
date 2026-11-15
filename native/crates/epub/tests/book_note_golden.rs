//! Parity with `src/epub/book-note.ts`: tests/data/book-note-golden.json
//! holds random edit sequences run through the TypeScript (Node 26, see
//! tests/data/book-note-golden.mjs), with the note and its entries after
//! each step.

use epub::book_note::*;
use epub::cfi::compare_str;
use epub::highlights::HighlightColor;
use serde_json::{Value, json};

fn entries(list: &[NoteEntry]) -> Value {
    Value::Array(
        list.iter().map(|e| json!([e.cfi, e.color.id(), e.start, e.end, e.link, e.section.map_or(-1, |s| s as i64), e.comment])).collect(),
    )
}

#[test]
fn edit_sequences_match_book_note_ts() {
    let data: Value = serde_json::from_str(include_str!("data/book-note-golden.json")).unwrap();
    let text = |v: &Value| v.as_str().unwrap_or("").to_owned();
    let mut steps_checked = 0;
    for (number, case) in data["cases"].as_array().unwrap().iter().enumerate() {
        let book = case["book"].as_str().unwrap();
        let mut markdown = text(&case["start"]);
        for step in case["steps"].as_array().unwrap() {
            let args = &step["args"];
            let cfi = text(&args["cfi"]);
            let color = HighlightColor::parse(args["color"].as_str().unwrap_or(""));
            let before = markdown.clone();
            markdown = match step["op"].as_str().unwrap() {
                "addHighlight" => add_highlight(
                    &markdown,
                    book,
                    &BookHighlight { cfi, color, text: text(&args["text"]), chapter: text(&args["chapter"]) },
                    &compare_str,
                    &text(&args["comment"]),
                ),
                "addBookmark" => add_bookmark(
                    &markdown,
                    book,
                    &BookBookmark { cfi, text: text(&args["text"]), chapter: text(&args["chapter"]) },
                    &compare_str,
                ),
                "setColor" => set_highlight_color(&markdown, book, &cfi, color),
                "setComment" => set_highlight_comment(&markdown, book, &cfi, &text(&args["comment"])),
                "removeHighlight" => remove_highlight(&markdown, book, &cfi),
                "removeBookmark" => remove_bookmark(&markdown, book, &cfi),
                other => panic!("unknown op {other}"),
            };
            assert_eq!(markdown, text(&step["markdown"]), "case {number}, {} {args} on {before:?}", step["op"]);
            assert_eq!(entries(&note_entries(&markdown, book)), step["highlights"], "case {number} highlights");
            assert_eq!(entries(&bookmark_entries(&markdown, book)), step["bookmarks"], "case {number} bookmarks");
            steps_checked += 1;
        }
    }
    assert!(steps_checked > 1000);
    for title in data["titles"].as_array().unwrap() {
        assert_eq!(book_note_title(title[0].as_str().unwrap()), title[1].as_str().unwrap());
        assert_eq!(bookmark_note_title(title[0].as_str().unwrap()), title[2].as_str().unwrap());
    }
}
