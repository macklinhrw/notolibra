//! Merging two versions of a drawing note by record (docs/note-merging.md,
//! Native app → Structured notes): shapes by id, pages by id, the
//! frontmatter and notes as text. The header's bounds and frame boxes, and
//! the searchable text, are written afresh from the merged shapes, as a save
//! writes them.

use crate::format::{inert, parse_drawing, serialize_drawing};
use crate::model::{PageRecord, Shape, shape_json};
use canvas_core::json::{self, Map, Value};
use canvas_core::records::{records, value};
use std::sync::Arc;
use text_crdt::{Parts, RecordFormat};

/// The drawing note format, for `text_crdt`'s record merge.
pub struct DrawingFormat;

fn page_value(page: &PageRecord) -> Value {
    let mut map = Map::new();
    map.insert("id", page.id.as_str().into());
    map.insert("index", page.index.as_str().into());
    map.insert("name", page.name.as_str().into());
    Value::Object(map)
}

impl RecordFormat for DrawingFormat {
    fn read(&self, text: &str) -> Option<Parts> {
        let parsed = parse_drawing(text).ok()?;
        let shapes: Vec<Value> = parsed.shapes.iter().filter_map(|shape| json::parse(&shape_json(shape)).ok()).collect();
        let pages: Vec<Value> = parsed.pages.iter().map(page_value).collect();
        Some(Parts {
            texts: vec![("frontmatter".into(), parsed.frontmatter), ("notes".into(), parsed.notes)],
            lists: vec![
                ("pages".into(), records(&pages, "id", &[])),
                ("shapes".into(), records(&shapes, "id", &[])),
                ("unknown".into(), records(&parsed.unknown, "id", &[])),
            ],
        })
    }

    fn write(&self, parts: &Parts) -> String {
        let list = |name: &str| parts.list(name).iter().map(value).collect::<Vec<Value>>();
        let mut data = Map::new();
        data.insert("version", 1.0.into());
        data.insert("pages", Value::Array(list("pages")));
        let mut shapes = list("shapes");
        shapes.extend(list("unknown"));
        data.insert("shapes", Value::Array(shapes));
        // Read back through the format's own parser, so its checks apply (a
        // merged record it can't draw is kept among the unknown records).
        // The data goes first: the parser takes the first block, and the
        // notes may hold another.
        let raw = format!(
            "{}%%\n```drawing\n{}\n```\n%%\n{}",
            parts.text("frontmatter").unwrap_or(""),
            inert(&json::stringify(&Value::Object(data))),
            parts.text("notes").unwrap_or("")
        );
        let Ok(parsed) = parse_drawing(&raw) else { return raw };
        let shapes: Vec<Arc<Shape>> = parsed.shapes.iter().cloned().map(Arc::new).collect();
        serialize_drawing(parsed.kept(), &shapes, &parsed.pages, &crate::preview::save_extras(&shapes, &parsed.pages))
    }
}

/// The note `ours` and `theirs` make together, both changed from `base`:
/// by record when all three read, else as text (`text_crdt::merge3`).
pub fn merge3(base: &str, ours: &str, theirs: &str) -> String {
    text_crdt::merge3_structured(&DrawingFormat, base, ours, theirs)
}
