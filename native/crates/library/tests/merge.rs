//! Record-level merges of library notes (docs/note-merging.md, Native app →
//! Structured notes): items, folders and groups by id, tags as sets,
//! nothing changed that wasn't merged.

use library::format::{parse_library, serialize_library};
use library::merge::{LibraryFormat, merge3};
use std::path::Path;
use text_crdt::RecordFormat;

fn item(id: &str, rating: u8, tags: &[&str]) -> String {
    let tags = tags.iter().map(|t| format!("\"{t}\"")).collect::<Vec<_>>().join(",");
    format!(
        r#"{{"id":"{id}","src":"[[Lib/{id}.png]]","name":"{id}","ext":"png","size":1,"added":1,"modified":1,"tags":[{tags}],"rating":{rating}}}"#
    )
}

/// A library as the view saves it.
fn library(items: &[String], starred: &[&str]) -> String {
    let starred = starred.iter().map(|t| format!("\"{t}\"")).collect::<Vec<_>>().join(",");
    let raw = format!(
        "---\nlibrary: v1\n---\nMy notes.\n%%\n```library\n{{\"version\":1,\"files\":\"Lib\",\"starredTags\":[{starred}],\"items\":[\n{}\n]}}\n```\n%%\n",
        items.join(",\n")
    );
    let parsed = parse_library(&raw).expect("parses");
    serialize_library(&parsed, &parsed.data)
}

#[test]
fn edits_to_different_items_and_tags_added_on_both_sides_all_survive() {
    let base = library(&[item("a", 1, &["x"]), item("b", 1, &[])], &["x"]);
    let ours = library(&[item("a", 4, &["x", "mine"]), item("b", 1, &[]), item("c", 2, &[])], &["x", "mine"]);
    let theirs = library(&[item("a", 1, &["x", "theirs"]), item("b", 5, &[])], &["theirs"]);
    let merged = merge3(&base, &ours, &theirs);
    // Starred: x removed by theirs; "theirs" added at the start (before
    // where x was), "mine" after x.
    assert_eq!(merged, library(&[item("a", 4, &["x", "mine", "theirs"]), item("b", 5, &[]), item("c", 2, &[])], &["theirs", "mine"]));
    assert_eq!(merged, merge3(&base, &theirs, &ours));
}

#[test]
fn edits_to_one_item_converge() {
    let base = library(&[item("a", 1, &[])], &[]);
    let ours = library(&[item("a", 2, &[])], &[]);
    let theirs = library(&[item("a", 3, &[])], &[]);
    let one = merge3(&base, &ours, &theirs);
    assert_eq!(one, merge3(&base, &theirs, &ours));
    assert_eq!(one, library(&[item("a", 3, &[])], &[]));
}

#[test]
fn records_write_back_as_the_view_saves_the_electron_libraries() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/libraries");
    let mut checked = 0;
    for entry in std::fs::read_dir(&folder).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        let Ok(parsed) = parse_library(&text) else { continue };
        let saved = serialize_library(&parsed, &parsed.data);
        let Ok(parsed) = parse_library(&saved) else { continue };
        let saved = serialize_library(&parsed, &parsed.data);
        assert_eq!(LibraryFormat.write(&LibraryFormat.read(&saved).unwrap()), saved, "{}", path.display());
        checked += 1;
    }
    assert!(checked >= 20, "{checked}");
}

#[test]
fn a_disk_text_that_cannot_be_read_is_set_aside() {
    let base = library(&[item("a", 1, &[]), item("b", 1, &[])], &[]);
    let mine = library(&[item("a", 4, &[]), item("b", 1, &[])], &[]);
    let broken = "---\nlibrary: v1\n---\n%%\n```library\n{\"version\":1, broken\n```\n%%\n";
    assert!(LibraryFormat.read(broken).is_none(), "{:?}", LibraryFormat.read(broken));
    let mut file = text_crdt::FileText::new(3, &base);
    file.edit_text(&mine);
    let ingested = file.ingest_structured(broken, &LibraryFormat);
    assert_eq!(ingested.set_aside.as_deref(), Some(broken));
    assert_eq!(file.text(), mine);
}
