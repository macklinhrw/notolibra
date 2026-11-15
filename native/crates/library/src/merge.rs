//! Merging two versions of a library note by record (docs/note-merging.md,
//! Native app → Structured notes): items, folders, smart folders and tag
//! groups by id; the library's own settings (its files folder, quick
//! access, starred tags) as one record; the frontmatter and notes as text.
//! Tags, an item's folders, a tag group's tags and the starred tags are
//! sets, so members added on both sides are all kept. The searchable text
//! is written afresh from the merged items, as a save writes it.

use crate::format::{inert, parse_library, serialize_library};
use crate::model::{folder_value, item_json, shortcut_value, smart_folder_value, tag_group_value};
use canvas_core::json::{self, Map, Value};
use canvas_core::records::{record, records, value};
use text_crdt::{Parts, RecordFormat};

/// The library note format, for `text_crdt`'s record merge.
pub struct LibraryFormat;

impl RecordFormat for LibraryFormat {
    fn read(&self, text: &str) -> Option<Parts> {
        let parsed = parse_library(text).ok()?;
        let data = &parsed.data;
        let mut settings = Map::new();
        if let Some(files) = &parsed.files {
            settings.insert("files", files.as_str().into());
        }
        settings.insert("quickAccess", Value::Array(data.quick_access.iter().map(shortcut_value).collect()));
        settings.insert("starredTags", Value::from(data.starred_tags.to_vec()));
        let items: Vec<Value> = data.items.iter().filter_map(|item| json::parse(&item_json(item)).ok()).collect();
        Some(Parts {
            texts: vec![("frontmatter".into(), parsed.frontmatter), ("notes".into(), parsed.notes)],
            lists: vec![
                ("settings".into(), vec![record("library".into(), &Value::Object(settings), &["/starredTags"])]),
                ("folders".into(), records(&data.folders.iter().map(folder_value).collect::<Vec<_>>(), "id", &[])),
                ("smartFolders".into(), records(&data.smart_folders.iter().map(smart_folder_value).collect::<Vec<_>>(), "id", &[])),
                ("tagGroups".into(), records(&data.tag_groups.iter().map(tag_group_value).collect::<Vec<_>>(), "id", &["/tags"])),
                ("items".into(), records(&items, "id", &["/tags", "/folders"])),
                ("unknown".into(), records(&parsed.unknown, "id", &[])),
            ],
        })
    }

    fn write(&self, parts: &Parts) -> String {
        let list = |name: &str| parts.list(name).iter().map(value).collect::<Vec<Value>>();
        let settings = list("settings").into_iter().next().unwrap_or(Value::Object(Map::new()));
        let mut data = Map::new();
        data.insert("version", 1.0.into());
        if let Some(files) = settings.get("files") {
            data.insert("files", files.clone());
        }
        data.insert("folders", Value::Array(list("folders")));
        data.insert("smartFolders", Value::Array(list("smartFolders")));
        data.insert("tagGroups", Value::Array(list("tagGroups")));
        data.insert("quickAccess", settings.get("quickAccess").cloned().unwrap_or(Value::Array(Vec::new())));
        data.insert("starredTags", settings.get("starredTags").cloned().unwrap_or(Value::Array(Vec::new())));
        let mut items = list("items");
        items.extend(list("unknown"));
        data.insert("items", Value::Array(items));
        // Read back through the format's own parser (its checks apply; a
        // merged item it can't read is kept among the unknown records). The
        // data goes first: the parser takes the first block.
        let raw = format!(
            "{}%%\n```library\n{}\n```\n%%\n{}",
            parts.text("frontmatter").unwrap_or(""),
            inert(&json::stringify(&Value::Object(data))),
            parts.text("notes").unwrap_or("")
        );
        let Ok(parsed) = parse_library(&raw) else { return raw };
        serialize_library(&parsed, &parsed.data)
    }
}

/// The note `ours` and `theirs` make together, both changed from `base`:
/// by record when all three read, else as text (`text_crdt::merge3`).
pub fn merge3(base: &str, ours: &str, theirs: &str) -> String {
    text_crdt::merge3_structured(&LibraryFormat, base, ours, theirs)
}
