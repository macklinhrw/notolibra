//! Byte compatibility with boards the Electron app wrote
//! (`archive/electron/scripts/native-editor/artboard-fixtures.ts` writes `tests/fixtures/`
//! with `src/artboard/format.ts`): opening and saving changes nothing, and an
//! edit saves exactly what Electron would.

use artboard::geometry::move_item;
use artboard::store::BoardStore;
use artboard::{RecordCache, board_bounds, parse_artboard, serialize_artboard};
use std::path::PathBuf;

fn fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Opens and saves as the view does: parse, load, serialize with the extent.
fn resave(text: &str) -> String {
    let parsed = parse_artboard(text).expect("parses");
    let store = BoardStore::with(parsed.items.clone());
    serialize_artboard(&parsed, &store.all(), board_bounds(&store), &mut RecordCache::default())
}

const BOARDS: [&str; 5] = ["empty", "images", "notes", "strokes", "groups"];

#[test]
fn electron_boards_round_trip_byte_for_byte() {
    for name in BOARDS {
        let text = fixture(&format!("{name}.md"));
        assert_eq!(resave(&text), text, "{name}");
        // With the header's own bounds too.
        let parsed = parse_artboard(&text).unwrap();
        let store = BoardStore::with(parsed.items.clone());
        assert_eq!(serialize_artboard(&parsed, &store.all(), parsed.bounds, &mut RecordCache::default()), text, "{name} (header bounds)");
    }
}

#[test]
fn an_edit_saves_what_electron_saves() {
    for name in BOARDS {
        let text = fixture(&format!("{name}.md"));
        let parsed = parse_artboard(&text).unwrap();
        let mut store = BoardStore::with(parsed.items.clone());
        let Some(a) = store.get("a") else { continue };
        store.put(vec![move_item(&a, 12.345, -7.5)]);
        let mut cache = RecordCache::default();
        let saved = serialize_artboard(&parsed, &store.all(), board_bounds(&store), &mut cache);
        assert_eq!(saved, fixture(&format!("{name}.moved.md")), "{name}");
        // Saving again from the cache gives the same bytes.
        assert_eq!(serialize_artboard(&parsed, &store.all(), board_bounds(&store), &mut cache), saved);
    }
}

#[test]
fn hand_written_boards_save_as_electron_saves_them() {
    assert_eq!(resave(&fixture("handwritten.input.md")), fixture("handwritten.md"));
}

#[test]
fn summaries_and_knowledge_text() {
    let text = fixture("images.md");
    assert_eq!(artboard::artboard_summary(&text), Some((1519.89, 124015.68)));
    let knowledge = artboard::artboard_knowledge_text(&text);
    assert!(knowledge.contains("Image: Sky.png") && !knowledge.contains("\"src\""));
    assert!(artboard::is_artboard(&text));
    assert!(!artboard::is_artboard("---\ntitle: x\n---\n"));
}
