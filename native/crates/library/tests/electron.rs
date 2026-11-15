//! The Electron corpus (`archive/electron/scripts/native-editor/library-fixtures.ts`): library
//! notes the Electron app wrote, and what its own modules make of them.

use library::controller::{Annotation, FolderPatch, ItemPatch, LibraryController};
use library::format::{is_library, library_knowledge_text, parse_library, serialize_library};
use library::layout::{Layout, layout_grid};
use library::model::{FolderColor, ShortcutKind};
use library::query::{
    ColorFilter, Filters, QueryInput, RatingFilter, Scope, Shape, Sort, SortKey, TagFilter, TagMode, color_distance, query_items,
};
use serde_json::Value;
use std::path::{Path, PathBuf};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn read_json(name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(fixtures().join(name)).unwrap()).unwrap()
}

fn strings(value: &Value) -> Vec<String> {
    value.as_array().map(|list| list.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default()
}

#[test]
fn libraries_round_trip_as_electron_writes_them() {
    let cases = read_json("cases.json");
    let mut checked = 0;
    for case in cases.as_array().unwrap() {
        let file = case["file"].as_str().unwrap();
        let text = std::fs::read_to_string(fixtures().join("libraries").join(file)).unwrap();
        assert_eq!(is_library(&text), case["isLibrary"].as_bool().unwrap(), "isLibrary {file}");
        assert_eq!(library_knowledge_text(&text), case["knowledge"].as_str().unwrap(), "knowledge text {file}");
        match (parse_library(&text), case.get("roundTrip").and_then(Value::as_str), case.get("error").and_then(Value::as_str)) {
            (Ok(parsed), Some(expected), _) => {
                let written = serialize_library(&parsed, &parsed.data);
                assert_eq!(written, expected, "round trip {file}");
                // Files Electron wrote from parsed data come back unchanged,
                // and writing what was written changes nothing.
                if file.starts_with("random") || file.starts_with("empty") {
                    assert_eq!(written, text, "byte for byte {file}");
                    let again = parse_library(&written).unwrap();
                    assert_eq!(serialize_library(&again, &again.data), written, "stable {file}");
                }
            }
            (Err(error), _, Some(message)) => assert_eq!(error.0, message, "error {file}"),
            (result, _, _) => panic!("{file}: {result:?} against {case}"),
        }
        checked += 1;
    }
    assert!(checked >= 37);
}

fn apply(controller: &mut LibraryController, op: &Value) {
    let ids = strings(&op["ids"]);
    let text = |key: &str| op[key].as_str().unwrap_or("").to_owned();
    match op["op"].as_str().unwrap() {
        "tag" => {
            controller.tag(&ids, &strings(&op["tags"]), op["remove"] == Value::Bool(true));
        }
        "file" => {
            controller.file(&ids, &text("folder"), op["move"] == Value::Bool(true), op["from"].as_str());
        }
        "unfile" => {
            controller.unfile(&ids, &text("folder"));
        }
        "rate" => {
            controller.rate(&ids, op["rating"].as_u64().unwrap() as u8);
        }
        "trash" => {
            controller.trash(&ids);
        }
        "restore" => {
            controller.restore(&ids);
        }
        "emptyTrash" => {
            controller.empty_trash(Some(&ids));
        }
        "update" => {
            let patch = &op["patch"];
            let optional = |key: &str| patch.get(key).map(|v| v.as_str().map(str::to_owned));
            let patch = ItemPatch {
                name: patch["name"].as_str().map(str::to_owned),
                url: optional("url"),
                note: optional("note"),
                ..Default::default()
            };
            controller.update_items(&ids, &patch, "Edit");
        }
        "renameTag" => {
            controller.rename_tag(&text("from"), &text("to"));
        }
        "deleteTag" => {
            controller.delete_tag(&text("tag"));
        }
        "star" => {
            controller.toggle_star(&text("tag"));
        }
        "updateFolder" => {
            let patch = &op["patch"];
            let folder = FolderPatch {
                name: patch["name"].as_str().map(str::to_owned),
                color: patch.get("color").map(|v| v.as_str().and_then(FolderColor::parse)),
                description: patch.get("description").map(|v| v.as_str().map(str::to_owned)),
                icon: None,
            };
            controller.update_folder(&text("id"), &folder);
        }
        "moveFolder" => {
            controller.move_folder(&text("id"), op["parent"].as_str(), op["before"].as_str());
        }
        "deleteFolder" => {
            controller.delete_folder(&text("id"));
        }
        "deleteSmartFolder" => {
            controller.delete_smart_folder(&text("id"));
        }
        "quickAccess" => {
            controller.toggle_quick_access(ShortcutKind::Folder, &text("id"));
        }
        "undo" => controller.undo(),
        "redo" => controller.redo(),
        "annotate" => {
            let patch = &op["patch"];
            let palette = patch["palette"]
                .as_array()
                .map(|list| list.iter().map(|pair| (pair[0].as_str().unwrap().to_owned(), pair[1].as_f64().unwrap())).collect());
            controller.annotate(&text("id"), &Annotation { palette, w: patch["w"].as_f64(), h: patch["h"].as_f64(), duration: None });
        }
        other => panic!("unknown op {other}"),
    }
}

#[test]
fn controller_edits_write_what_electron_writes() {
    let now = 1_791_892_800_000.; // Date.UTC(2026, 9, 13, 12)
    for case in read_json("edits.json").as_array().unwrap() {
        let input = case["input"].as_str().unwrap();
        let text = std::fs::read_to_string(fixtures().join("libraries").join(input)).unwrap();
        let parsed = parse_library(&text).unwrap();
        let mut controller = LibraryController::default();
        controller.load(parsed.data.clone());
        for (i, op) in case["ops"].as_array().unwrap().iter().enumerate() {
            let time = now + i as f64 * 1000.;
            controller.set_clock(move || time);
            apply(&mut controller, op);
        }
        let written = serialize_library(&parsed, &controller.data);
        let expected = std::fs::read_to_string(fixtures().join("edits").join(case["expected"].as_str().unwrap())).unwrap();
        if written != expected {
            let at = written.bytes().zip(expected.bytes()).position(|(a, b)| a != b).unwrap_or(written.len().min(expected.len()));
            let from = at.saturating_sub(200);
            panic!(
                "edits on {input}: {}\n  native: {:?}\nelectron: {:?}",
                case["ops"],
                &written[from..(at + 200).min(written.len())],
                &expected[from..(at + 200).min(expected.len())]
            );
        }
    }
}

fn scope(value: &Value) -> Scope {
    let id = value["id"].as_str().unwrap_or("").to_owned();
    match value["kind"].as_str().unwrap() {
        "all" => Scope::All,
        "uncategorized" => Scope::Uncategorized,
        "untagged" => Scope::Untagged,
        "recent" => Scope::Recent,
        "random" => Scope::Random,
        "trash" => Scope::Trash,
        "folder" => Scope::Folder { id },
        "smart" => Scope::Smart { id },
        _ => Scope::Tag { tag: value["tag"].as_str().unwrap().to_owned() },
    }
}

fn range(value: &Value) -> Option<(f64, f64)> {
    let list = value.as_array()?;
    let bound = |v: &Value| v.as_f64().map(|x| if x >= 1e308 { f64::INFINITY } else { x }).unwrap();
    Some((bound(&list[0]), bound(&list[1])))
}

fn filters(value: &Value) -> Filters {
    Filters {
        colors: value["colors"]
            .as_array()
            .map(|list| {
                list.iter()
                    .map(|c| ColorFilter { hex: c["hex"].as_str().unwrap().into(), tolerance: c["tolerance"].as_f64().unwrap() })
                    .collect()
            })
            .unwrap_or_default(),
        tags: value.get("tags").map(|t| TagFilter {
            values: strings(&t["values"]),
            mode: match t["mode"].as_str().unwrap() {
                "all" => TagMode::All,
                "none" => TagMode::None,
                _ => TagMode::Any,
            },
        }),
        rating: value.get("rating").map(|r| RatingFilter { min: r["min"].as_u64().unwrap() as u8, exact: false }),
        kinds: strings(&value["kinds"]),
        shapes: strings(&value["shapes"]).iter().map(|s| *Shape::ALL.iter().find(|shape| shape.as_str() == s).unwrap()).collect(),
        width: range(&value["width"]),
        has_url: value["hasUrl"].as_bool(),
        has_note: value["hasNote"].as_bool(),
        ..Default::default()
    }
}

#[test]
fn queries_list_what_electron_lists() {
    let computed = read_json("computed.json");
    let query = &computed["query"];
    let text = std::fs::read_to_string(fixtures().join("libraries").join(query["file"].as_str().unwrap())).unwrap();
    let data = parse_library(&text).unwrap().data;
    for case in query["cases"].as_array().unwrap() {
        let input = &case["input"];
        let key = match input["sort"]["key"].as_str().unwrap() {
            "added" => SortKey::Added,
            "modified" => SortKey::Modified,
            "size" => SortKey::Size,
            "dimensions" => SortKey::Dimensions,
            "rating" => SortKey::Rating,
            _ => SortKey::Random,
        };
        let input = QueryInput {
            scope: scope(&input["scope"]),
            search: input["search"].as_str().unwrap().into(),
            filters: filters(&input["filters"]),
            sort: Sort { key, descending: input["sort"]["descending"].as_bool().unwrap() },
            seed: input["seed"].as_f64().unwrap(),
            with_subfolders: input["withSubfolders"].as_bool().unwrap(),
            now: input["now"].as_f64().unwrap(),
        };
        let ids: Vec<String> = query_items(&data, &input).iter().map(|item| item.id.clone()).collect();
        assert_eq!(ids, strings(&case["ids"]), "{input:?}");
    }
}

#[test]
fn layouts_palettes_colours_and_keys_match() {
    let computed = read_json("computed.json");
    for case in computed["layouts"].as_array().unwrap() {
        let sizes: Vec<(Option<f64>, Option<f64>)> =
            case["sizes"].as_array().unwrap().iter().map(|s| (s["w"].as_f64(), s["h"].as_f64())).collect();
        let layout = match case["layout"].as_str().unwrap() {
            "justified" => Layout::Justified,
            "masonry" => Layout::Masonry,
            "grid" => Layout::Grid,
            _ => Layout::List,
        };
        let result =
            layout_grid(&sizes, layout, case["width"].as_f64().unwrap(), case["size"].as_f64().unwrap(), case["labels"].as_bool().unwrap());
        let tiles: Vec<Vec<f64>> = result.tiles.iter().map(|t| vec![t.index as f64, t.x, t.y, t.w, t.h]).collect();
        let expected: Vec<Vec<f64>> =
            case["tiles"].as_array().unwrap().iter().map(|t| t.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect()).collect();
        assert_eq!(tiles, expected, "{case}");
        assert_eq!(result.height, case["height"].as_f64().unwrap());
        assert_eq!(result.label, case["label"].as_f64().unwrap());
    }
    for case in computed["palettes"].as_array().unwrap() {
        let pixels: Vec<u8> = case["pixels"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as u8).collect();
        let palette = library::palette::extract_palette(&pixels, case["count"].as_u64().unwrap() as usize);
        let expected: Vec<(String, f64)> =
            case["palette"].as_array().unwrap().iter().map(|p| (p[0].as_str().unwrap().into(), p[1].as_f64().unwrap())).collect();
        assert_eq!(palette, expected);
    }
    for case in computed["colours"].as_array().unwrap() {
        let distance = color_distance(case["a"].as_str().unwrap(), case["b"].as_str().unwrap());
        match case["distance"].as_f64() {
            Some(expected) => assert!((distance - expected).abs() < 1e-9, "{case}: {distance}"),
            None => assert!(distance.is_nan(), "{case}"),
        }
    }
    for case in computed["fractional"].as_array().unwrap() {
        let (a, b) = (case["a"].as_str(), case["b"].as_str());
        let n = case["n"].as_u64().unwrap() as usize;
        let result = library::fractional::keys_between(a, b, n);
        match case.get("keys") {
            Some(keys) => assert_eq!(result.unwrap(), strings(keys), "{case}"),
            None => assert!(result.is_err(), "{case}"),
        }
    }
}

#[test]
fn names_sort_as_intl_collator_sorts_them() {
    let expected = strings(&read_json("computed.json")["collation"]);
    let mut names = expected.clone();
    names.reverse();
    names.sort_by(|a, b| library::js::collate_names(a, b).then_with(|| library::js::compare_utf16(a, b)));
    assert_eq!(names, expected);
}

/// Writes Rust-serialized libraries for the script's `--verify`.
#[test]
#[ignore]
fn rust_written() {
    let Ok(dir) = std::env::var("LIBRARY_WRITE_DIR") else { return };
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir(fixtures().join("libraries")).unwrap().flatten() {
        let text = std::fs::read_to_string(entry.path()).unwrap();
        // `numbers.md` holds a width that rounds to 0, which Electron writes and then drops on reading.
        let Ok(parsed) = parse_library(&text) else { continue };
        if entry.file_name() == "numbers.md" {
            continue;
        }
        let mut controller = LibraryController::default();
        controller.load(parsed.data.clone());
        let ids: Vec<String> = controller.data.items.iter().take(3).map(|item| item.id.clone()).collect();
        controller.tag(&ids, &["native %".into()], false);
        controller.rate(&ids, 4);
        controller.create_folder("From native `x`", None);
        std::fs::write(Path::new(&dir).join(entry.file_name()), serialize_library(&parsed, &controller.data)).unwrap();
    }
}
