//! Merging two versions of an artboard note by record (docs/note-merging.md,
//! Native app → Structured notes): items by id, the frontmatter and notes
//! as text. The header's bounds and the searchable text are written afresh
//! from the merged items, as a save writes them.

use crate::format::{RecordCache, board_bounds, inert, parse_artboard, serialize_artboard};
use crate::model::item_json;
use crate::store::BoardStore;
use canvas_core::json::{self, Map, Value};
use canvas_core::records::{records, value};
use std::sync::Arc;
use text_crdt::{Parts, RecordFormat};

/// The artboard note format, for `text_crdt`'s record merge.
pub struct ArtboardFormat;

impl RecordFormat for ArtboardFormat {
    fn read(&self, text: &str) -> Option<Parts> {
        let parsed = parse_artboard(text).ok()?;
        let items: Vec<Value> = parsed.items.iter().filter_map(|item| json::parse(&item_json(item)).ok()).collect();
        Some(Parts {
            texts: vec![("frontmatter".into(), parsed.frontmatter), ("notes".into(), parsed.notes)],
            lists: vec![("items".into(), records(&items, "id", &[])), ("unknown".into(), records(&parsed.unknown, "id", &[]))],
        })
    }

    fn write(&self, parts: &Parts) -> String {
        let list = |name: &str| parts.list(name).iter().map(value).collect::<Vec<Value>>();
        let mut items = list("items");
        items.extend(list("unknown"));
        let mut data = Map::new();
        data.insert("version", 1.0.into());
        data.insert("items", Value::Array(items));
        // Read back through the format's own parser (its checks apply; a
        // merged item it can't read is kept among the unknown records). The
        // data goes first: the parser takes the first block.
        let raw = format!(
            "{}%%\n```artboard\n{}\n```\n%%\n{}",
            parts.text("frontmatter").unwrap_or(""),
            inert(&json::stringify(&Value::Object(data))),
            parts.text("notes").unwrap_or("")
        );
        let Ok(parsed) = parse_artboard(&raw) else { return raw };
        let store = BoardStore::with(parsed.items.clone());
        let items: Vec<Arc<_>> = parsed.items.iter().cloned().map(Arc::new).collect();
        serialize_artboard(&parsed, &items, board_bounds(&store), &mut RecordCache::default())
    }
}

/// The note `ours` and `theirs` make together, both changed from `base`:
/// by record when all three read, else as text (`text_crdt::merge3`).
pub fn merge3(base: &str, ours: &str, theirs: &str) -> String {
    text_crdt::merge3_structured(&ArtboardFormat, base, ours, theirs)
}
