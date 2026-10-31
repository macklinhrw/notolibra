//! Record-level merges of artboard notes (docs/note-merging.md, Native app →
//! Structured notes): items by id, bounds recomputed, nothing changed that
//! wasn't merged.

use artboard::merge::{ArtboardFormat, merge3};
use artboard::store::BoardStore;
use artboard::{RecordCache, board_bounds, parse_artboard, serialize_artboard};
use std::path::PathBuf;
use text_crdt::RecordFormat;

fn note_item(id: &str, z: &str, x: f64, text: &str) -> String {
    format!(r#"{{"id":"{id}","type":"note","z":"{z}","x":{x},"y":0,"added":1,"text":"{text}","w":100,"h":50,"color":"none"}}"#)
}

/// A board as the view saves it.
fn board(items: &[String]) -> String {
    let raw = format!("---\nartboard: v1\n---\n%%\n```artboard\n{{\"version\":1,\"items\":[\n{}\n]}}\n```\n%%\n", items.join(",\n"));
    let parsed = parse_artboard(&raw).expect("parses");
    let store = BoardStore::with(parsed.items.clone());
    serialize_artboard(&parsed, &store.all(), board_bounds(&store), &mut RecordCache::default())
}

fn x_of(text: &str, id: &str) -> Option<f64> {
    parse_artboard(text).ok()?.items.into_iter().find(|i| i.id == id).map(|i| i.x)
}

#[test]
fn edits_to_different_items_survive_with_the_bounds_recomputed() {
    let base = board(&[note_item("a", "a0", 0., "one"), note_item("b", "a1", 200., "two")]);
    let ours = board(&[note_item("a", "a0", -500., "one"), note_item("b", "a1", 200., "two")]);
    let theirs = board(&[note_item("a", "a0", 0., "one"), note_item("b", "a1", 900., "two")]);
    let merged = merge3(&base, &ours, &theirs);
    let expected = board(&[note_item("a", "a0", -500., "one"), note_item("b", "a1", 900., "two")]);
    assert_eq!(merged, expected);
    assert_eq!((x_of(&merged, "a"), x_of(&merged, "b")), (Some(-500.), Some(900.)));
    assert_eq!(parse_artboard(&merged).unwrap().bounds, Some([-550., -25., 1500., 50.]));
}

#[test]
fn edits_to_one_item_converge() {
    let base = board(&[note_item("a", "a0", 0., "one")]);
    let ours = board(&[note_item("a", "a0", 0., "mine")]);
    let theirs = board(&[note_item("a", "a0", 30., "theirs")]);
    let one = merge3(&base, &ours, &theirs);
    assert_eq!(one, merge3(&base, &theirs, &ours));
    // x changed on one side only; the text on both, so the later-sorting one.
    assert_eq!(one, board(&[note_item("a", "a0", 30., "theirs")]));
}

#[test]
fn an_item_deleted_on_one_side_and_moved_on_the_other_is_kept() {
    let base = board(&[note_item("a", "a0", 0., "one"), note_item("b", "a1", 200., "two")]);
    let ours = board(&[note_item("a", "a0", 0., "one")]);
    let theirs = board(&[note_item("a", "a0", 0., "one"), note_item("b", "a1", 250., "two")]);
    assert_eq!(merge3(&base, &ours, &theirs), theirs);
}

#[test]
fn records_write_back_as_the_view_saves_the_electron_boards() {
    for name in ["empty", "images", "notes", "strokes", "groups", "handwritten"] {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(format!("{name}.md"));
        let text = std::fs::read_to_string(&path).unwrap();
        let parsed = parse_artboard(&text).unwrap();
        let store = BoardStore::with(parsed.items.clone());
        let saved = serialize_artboard(&parsed, &store.all(), board_bounds(&store), &mut RecordCache::default());
        assert_eq!(ArtboardFormat.write(&ArtboardFormat.read(&saved).unwrap()), saved, "{name}");
    }
}
