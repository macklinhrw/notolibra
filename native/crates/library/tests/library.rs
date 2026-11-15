//! `tests/library.test.ts`, case for case where the logic is this crate's
//! (link rewriting on rename is `note_model::rename`'s), and the native
//! additions: the viewer's model, the grid's keys, files and adding.

use canvas_core::json::Value;
use library::adding::{add_found, linkable, merge_import};
use library::controller::{LibraryController, SelectMode, ViewPatch};
use library::eagle::{eagle_rules, import_eagle_library};
use library::files::{AddedFile, add_bytes, add_files, describe, free_name, header_dimensions, image_dimensions, safe_path};
use library::format::{ParsedLibrary, empty_library, is_library, library_knowledge_text, parse_library, serialize_library};
use library::grid::{GridCommand, Key, band_hits, grid_key, scroll_into_view};
use library::layout::{Direction, Layout, layout_grid, neighbour};
use library::model::*;
use library::palette::extract_palette;
use library::query::*;
use library::viewer::{self, FitMode, View, ViewerCommand, ViewerPreferences, ViewerSession, WheelInput};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const DAY: f64 = 86_400_000.;
const NOW: f64 = 1_791_892_800_000.; // Date.UTC(2026, 9, 13, 12)

fn item(id: &str) -> LibraryItem {
    let mut item = LibraryItem::new(id, format!("[[Library/Files/{id}.jpg]]"), id, "jpg", 1000., NOW - DAY);
    item.w = Some(400.);
    item.h = Some(300.);
    item
}

fn with(id: &str, edit: impl FnOnce(&mut LibraryItem)) -> LibraryItem {
    let mut item = item(id);
    edit(&mut item);
    item
}

fn folder(id: &str, name: &str, order: &str, parent: Option<&str>) -> LibraryFolder {
    LibraryFolder { parent: parent.map(str::to_owned), ..LibraryFolder::new(id, name, order) }
}

fn rule(field: &str, op: &str, value: Option<Value>) -> RuleNode {
    RuleNode::Rule(Rule::new(field, op, value))
}

fn strings(values: &[&str]) -> Value {
    Value::Array(values.iter().map(|v| Value::from(*v)).collect())
}

fn all(rules: Vec<RuleNode>) -> RuleGroup {
    RuleGroup { all: true, not: false, rules }
}

fn query(data: &LibraryData, edit: impl FnOnce(&mut QueryInput)) -> Vec<String> {
    let mut input = QueryInput {
        scope: Scope::All,
        search: String::new(),
        filters: Filters::default(),
        sort: Sort { key: SortKey::Name, descending: false },
        seed: 1.,
        with_subfolders: true,
        now: NOW,
    };
    edit(&mut input);
    query_items(data, &input).iter().map(|item| item.id.clone()).collect()
}

fn ids(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| (*v).to_owned()).collect()
}

// ── Format ───────────────────────────────────────────────────────────────

#[test]
fn round_trips_items_folders_smart_folders_tag_groups_and_unknown_records() {
    let a = with("a", |i| {
        i.tags = ids(&["ink", "study"]);
        i.folders = ids(&["f1"]);
        i.rating = Some(4);
        i.url = Some("https://example.com/a".into());
        i.note = Some("Line weight [[Miura]]".into());
        i.palette = Some(vec![("112233".into(), 40.5)]);
    });
    let b = with("b", |i| i.deleted = Some(NOW));
    let mut data = LibraryData::with_items(vec![a, b]);
    data.folders = Arc::new(vec![
        LibraryFolder { color: Some(FolderColor::Yellow), ..folder("f1", "Doré", "a0", None) },
        folder("f2", "Plates", "a0", Some("f1")),
    ]);
    data.smart_folders = Arc::new(vec![SmartFolder {
        id: "s1".into(),
        name: "Big".into(),
        parent: None,
        order: "a0".into(),
        color: None,
        rules: all(vec![rule("width", "gt", Some(Value::Array(vec![Value::Number(1000.)])))]),
    }]);
    data.tag_groups =
        Arc::new(vec![TagGroup { id: "t1".into(), name: "Media".into(), color: Some(FolderColor::Blue), tags: ids(&["ink"]) }]);
    data.quick_access = Arc::new(vec![Shortcut { kind: ShortcutKind::Folder, id: "f1".into() }]);
    data.starred_tags = Arc::new(ids(&["ink"]));
    let unknown = canvas_core::json::parse(r#"{"id":"future","kind":"x"}"#).unwrap();
    let previous = ParsedLibrary {
        frontmatter: "---\ntags: [art]\n---\n".into(),
        notes: "My references.\n".into(),
        unknown: vec![unknown.clone()],
        files: Some("Library/Files".into()),
        ..Default::default()
    };
    let text = serialize_library(&previous, &data);
    assert!(is_library(&text));
    assert!(text.contains("tags: [art]\nlibrary: v1"));
    assert!(text.contains("## Library text\na · \\#ink · \\#study\nLine weight \\[\\[Miura\\]\\]"));
    let generated = text.split("```library").next().unwrap();
    assert!(!generated.contains("\nb\n"));
    let parsed = parse_library(&text).unwrap();
    assert_eq!(parsed.files.as_deref(), Some("Library/Files"));
    assert_eq!(parsed.unknown, vec![unknown]);
    assert_eq!(parsed.data, data);
    assert_eq!(serialize_library(&parsed, &parsed.data), text);
    assert!(!library_knowledge_text(&text).contains("\"src\""));
    assert!(library_knowledge_text(&text).contains("Line weight"));
}

#[test]
fn reads_empty_libraries_and_rejects_bad_data() {
    assert_eq!(parse_library(&empty_library(Some("X"))).unwrap().files.as_deref(), Some("X"));
    assert_eq!(
        parse_library("---\nlibrary: v1\n---\n```library\n{bad\n```\n").unwrap_err().0,
        "The library data is not valid JSON. Open the source view to repair it."
    );
    assert!(parse_library("---\nlibrary: v1\n---\n```library\n{\"version\":5,\"items\":[]}\n```\n").unwrap_err().0.contains("newer"));
    assert!(parse_item(&canvas_core::json::parse(r#"{"id":"x","src":""}"#).unwrap()).is_none());
    assert_eq!(item_path("[[/A/b.png]]"), "A/b.png");
    // Folder cycles and missing parents are broken.
    let mut data = LibraryData::default();
    data.folders =
        Arc::new(vec![folder("a", "A", "a0", Some("b")), folder("b", "B", "a1", Some("a")), folder("c", "C", "a2", Some("gone"))]);
    let cyclic = parse_library(&serialize_library(&ParsedLibrary::default(), &data)).unwrap();
    assert!(cyclic.data.folders.iter().filter(|f| f.parent.is_some()).count() < 2);
    assert_eq!(cyclic.data.folder("c").unwrap().parent, None);
}

// ── Queries ──────────────────────────────────────────────────────────────

fn query_data() -> LibraryData {
    let cat = with("cat", |i| {
        i.name = "Black cat".into();
        i.tags = ids(&["animal", "ink"]);
        i.folders = ids(&["f1"]);
        i.rating = Some(5);
        i.url = Some("https://cats.example".into());
        i.added = NOW - 2. * DAY;
    });
    let dog = with("dog", |i| {
        i.name = "Dog sketch".into();
        i.tags = ids(&["animal"]);
        i.folders = ids(&["f2"]);
        i.w = Some(300.);
        i.h = Some(600.);
        i.note = Some("Charcoal study".into());
        i.added = NOW - 30. * DAY;
    });
    let sea = with("sea", |i| {
        i.name = "Séa".into();
        i.ext = "png".into();
        i.w = Some(3000.);
        i.h = Some(1000.);
        i.palette = Some(vec![("1e64c8".into(), 60.), ("ffffff".into(), 40.)]);
        i.size = 5_000_000.;
    });
    let gone = with("gone", |i| {
        i.name = "Old".into();
        i.deleted = Some(NOW);
    });
    let mut data = LibraryData::with_items(vec![cat, dog, sea, gone]);
    data.folders = Arc::new(vec![folder("f1", "Pets", "a0", None), folder("f2", "Dogs", "a0", Some("f1"))]);
    data
}

#[test]
fn scopes_all_folders_with_subfolders_uncategorized_untagged_recent_trash_tags() {
    let data = query_data();
    assert_eq!(query(&data, |_| {}), ["cat", "dog", "sea"]);
    assert_eq!(query(&data, |q| q.scope = Scope::Folder { id: "f1".into() }), ["cat", "dog"]);
    assert_eq!(
        query(&data, |q| {
            q.scope = Scope::Folder { id: "f1".into() };
            q.with_subfolders = false;
        }),
        ["cat"]
    );
    assert_eq!(query(&data, |q| q.scope = Scope::Uncategorized), ["sea"]);
    assert_eq!(query(&data, |q| q.scope = Scope::Untagged), ["sea"]);
    assert_eq!(query(&data, |q| q.scope = Scope::Recent), ["cat", "sea"]);
    assert_eq!(query(&data, |q| q.scope = Scope::Trash), ["gone"]);
    assert_eq!(query(&data, |q| q.scope = Scope::Tag { tag: "INK".into() }), ["cat"]);
}

#[test]
fn searches_names_tags_notes_and_addresses_with_fields_phrases_and_exclusions() {
    let terms = parse_search(r#"cat "red fox" -dog tag:ink"#);
    let expected = [
        SearchTerm { text: "cat".into(), exclude: false, field: None },
        SearchTerm { text: "red fox".into(), exclude: false, field: None },
        SearchTerm { text: "dog".into(), exclude: true, field: None },
        SearchTerm { text: "ink".into(), exclude: false, field: Some(Field::Tag) },
    ];
    assert_eq!(terms, expected);
    let data = query_data();
    let search = |text: &str| query(&data, |q| q.search = text.into());
    assert_eq!(search("animal -dog"), ["cat"]);
    assert_eq!(search("charcoal"), ["dog"]);
    assert_eq!(search("sea"), ["sea"]);
    assert_eq!(search("ext:png"), ["sea"]);
    assert_eq!(search("folder:pets"), ["cat"]);
    assert_eq!(search("charcoal OR ext:png"), ["dog", "sea"]);
}

#[test]
fn filters_by_tags_rating_shape_size_colour_and_kind() {
    let data = query_data();
    let filtered = |filters: Filters| query(&data, |q| q.filters = filters);
    assert_eq!(
        filtered(Filters { tags: Some(TagFilter { values: ids(&["animal", "ink"]), mode: TagMode::All }), ..Default::default() }),
        ["cat"]
    );
    assert_eq!(
        filtered(Filters { tags: Some(TagFilter { values: ids(&["ink"]), mode: TagMode::None }), ..Default::default() }),
        ["dog", "sea"]
    );
    assert_eq!(filtered(Filters { rating: Some(RatingFilter { min: 4, exact: false }), ..Default::default() }), ["cat"]);
    assert_eq!(filtered(Filters { shapes: vec![Shape::Portrait], ..Default::default() }), ["dog"]);
    assert_eq!(shape_of(Some(3000.), Some(1000.)), Some(Shape::PanoramicLandscape));
    assert_eq!(filtered(Filters { size: Some((1_000_000., f64::INFINITY)), ..Default::default() }), ["sea"]);
    assert_eq!(filtered(Filters { colors: vec![ColorFilter { hex: "2266cc".into(), tolerance: 15. }], ..Default::default() }), ["sea"]);
    assert!(color_distance("000000", "ffffff") > 99.);
    assert_eq!(filtered(Filters { kinds: ids(&["image"]), ..Default::default() }), ["cat", "dog", "sea"]);
    assert_eq!(Filters { kinds: ids(&["image"]), has_url: Some(true), ..Default::default() }.active(), 2);
}

#[test]
fn sorts_and_shuffles_stably_by_seed() {
    let data = query_data();
    assert_eq!(query(&data, |q| q.sort = Sort { key: SortKey::Added, descending: true }), ["sea", "cat", "dog"]);
    assert_eq!(query(&data, |q| q.sort = Sort { key: SortKey::Size, descending: true })[0], "sea");
    let once = query(&data, |q| {
        q.scope = Scope::Random;
        q.seed = 7.;
    });
    assert_eq!(
        query(&data, |q| {
            q.scope = Scope::Random;
            q.seed = 7.;
        }),
        once
    );
}

#[test]
fn evaluates_smart_folder_rules_like_eagle() {
    let data = query_data();
    let (cat, dog, sea) = (data.items[0].clone(), data.items[1].clone(), data.items[2].clone());
    let none = |_: &str| None;
    let names = |id: &str| data.folder(id).map(|f| f.name.clone());
    let group = |rules: Vec<RuleNode>| RuleNode::Group(all(rules));
    assert!(matches_rule(
        &cat,
        &group(vec![rule("tags", "all", Some(strings(&["animal", "ink"]))), rule("rating", "in", Some(strings(&["4", "5"])))]),
        NOW,
        &none
    ));
    let negated = RuleNode::Group(RuleGroup { all: false, not: true, rules: vec![rule("name", "contains", Some(Value::from("dog")))] });
    assert!(!matches_rule(&dog, &group(vec![negated]), NOW, &none));
    let within = |days: f64| group(vec![rule("added", "within", Some(Value::Array(vec![Value::Number(days)])))]);
    assert!(matches_rule(&cat, &within(7.), NOW, &none));
    assert!(!matches_rule(&dog, &within(7.), NOW, &none));
    let mut size = Rule::new("size", "gt", Some(Value::Array(vec![Value::Number(4.)])));
    size.unit = Some("mb".into());
    assert!(matches_rule(&sea, &group(vec![RuleNode::Rule(size)]), NOW, &none));
    assert!(matches_rule(
        &sea,
        &group(vec![rule("type", "is", Some(Value::from("image"))), rule("shape", "is", Some(Value::from("panoramic-landscape")))]),
        NOW,
        &none
    ));
    assert!(matches_rule(&cat, &group(vec![rule("folderName", "is", Some(Value::from("pets")))]), NOW, &names));
    assert!(matches_rule(&sea, &group(vec![rule("tags", "empty", None)]), NOW, &none));
    assert!(matches_color(&sea, "#1e64c8", 20.));
    let mut nested = data.clone();
    nested.smart_folders = Arc::new(vec![
        SmartFolder {
            id: "p".into(),
            name: "Animals".into(),
            parent: None,
            order: "a0".into(),
            color: None,
            rules: all(vec![rule("tags", "any", Some(strings(&["animal"])))]),
        },
        SmartFolder {
            id: "c".into(),
            name: "Inked".into(),
            parent: Some("p".into()),
            order: "a0".into(),
            color: None,
            rules: all(vec![rule("tags", "any", Some(strings(&["ink", "charcoal"])))]),
        },
    ]);
    assert_eq!(query(&nested, |q| q.scope = Scope::Smart { id: "c".into() }), ["cat"]);
}

#[test]
fn maps_eagle_conditions_to_rule_groups() {
    let conditions = canvas_core::json::parse(
        r#"[{"match":"OR","boolean":"TRUE","rules":[{"property":"tags","method":"union","value":["a"]},{"property":"fileSize","method":">","value":[1],"unit":"mb"}]},{"match":"AND","boolean":"FALSE","rules":[{"property":"rating","method":"contain","value":["5"]},{"property":"bogus","method":"x"}]}]"#,
    )
    .unwrap();
    let rules = eagle_rules(Some(&conditions));
    let expected = canonical(
        r#"{"match":"all","rules":[{"match":"any","rules":[{"field":"tags","op":"any","value":["a"]},{"field":"size","op":"gt","value":[1],"unit":"mb"}]},{"match":"all","not":true,"rules":[{"field":"rating","op":"in","value":["5"]}]}]}"#,
    );
    assert_eq!(canvas_core::json::stringify(&group_value(&rules)), expected);
}

fn canonical(text: &str) -> String {
    canvas_core::json::stringify(&canvas_core::json::parse(text).unwrap())
}

// ── Grid layout ──────────────────────────────────────────────────────────

fn sized() -> Vec<(Option<f64>, Option<f64>)> {
    vec![(Some(400.), Some(300.)), (Some(300.), Some(300.)), (Some(800.), Some(400.)), (None, None), (Some(100.), Some(400.))]
}

#[test]
fn justifies_rows_to_the_width_leaving_the_last_row_unstretched() {
    let layout = layout_grid(&sized(), Layout::Justified, 1000., 200., true);
    let mut rows: Vec<(f64, Vec<_>)> = Vec::new();
    for tile in &layout.tiles {
        match rows.iter_mut().find(|(y, _)| *y == tile.y) {
            Some((_, row)) => row.push(*tile),
            None => rows.push((tile.y, vec![*tile])),
        }
    }
    let first = rows.first().unwrap().1.last().unwrap();
    assert!((first.x + first.w - 1000.).abs() < 0.5);
    let last = rows.last().unwrap().1.last().unwrap();
    assert!(last.x + last.w < 1000.);
    assert_eq!(layout.tiles.iter().map(|t| t.index).collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
}

#[test]
fn fills_the_shortest_masonry_column_squares_a_grid_and_stacks_a_list() {
    let masonry = layout_grid(&sized(), Layout::Masonry, 620., 200., false);
    assert!(masonry.tiles.iter().all(|t| t.w == masonry.tiles[0].w));
    assert_eq!(masonry.tiles[3].x, masonry.tiles[2].x);
    let grid = layout_grid(&sized(), Layout::Grid, 650., 200., true);
    assert!(grid.tiles.iter().all(|t| t.w == t.h));
    assert_eq!(layout_grid(&sized(), Layout::List, 500., 200., true).height, 5. * 44.);
    assert_eq!(neighbour(&grid, 0, Direction::Down), Some(3));
    assert_eq!(neighbour(&grid, 1, Direction::Left), Some(0));
}

#[test]
fn rubber_bands_and_scrolling_cards_into_view() {
    let grid = layout_grid(&sized(), Layout::Grid, 650., 200., true);
    assert_eq!(band_hits(&grid, (10., 10.), (300., 20.)), [0, 1]);
    assert_eq!(band_hits(&grid, (300., 400.), (10., 10.)), [0, 1, 3, 4]);
    assert_eq!(scroll_into_view(&grid, 0, 0., 500.), None);
    let below = scroll_into_view(&grid, 3, 0., 100.).unwrap();
    assert!(below > 0.);
}

// ── Palette ──────────────────────────────────────────────────────────────

#[test]
fn finds_dominant_colours_with_their_shares_and_skips_transparency() {
    let mut pixels = Vec::new();
    for i in 0..100 {
        pixels.extend_from_slice(if i < 70 {
            &[220, 20, 30, 255]
        } else if i < 90 {
            &[10, 10, 200, 255]
        } else {
            &[0, 0, 0, 0]
        });
    }
    let palette = extract_palette(&pixels, 8);
    assert_eq!(palette[0].0, "dc141e");
    assert!((palette[0].1 - 77.8).abs() < 0.5);
    assert_eq!(palette[1].0, "0a0ac8");
    assert_eq!(palette.len(), 2);
}

// ── Controller ───────────────────────────────────────────────────────────

fn fresh() -> LibraryController {
    let mut controller = LibraryController::default();
    controller.set_clock(|| NOW);
    let mut data = LibraryData::with_items(vec![item("a"), item("b"), with("c", |i| i.tags = ids(&["old"]))]);
    data.folders = Arc::new(vec![folder("f", "F", "a0", None), folder("g", "G", "a1", Some("f"))]);
    controller.load(data);
    controller
}

#[test]
fn tags_files_rates_and_trashes_as_undoable_steps() {
    let mut controller = fresh();
    controller.tag(&ids(&["a", "b"]), &ids(&["ink", "Ink"]), false);
    assert_eq!(controller.item("a").unwrap().tags, ["ink"]);
    controller.file(&ids(&["a"]), "f", false, None);
    controller.file(&ids(&["a"]), "g", true, Some("f"));
    assert_eq!(controller.item("a").unwrap().folders, ["g"]);
    controller.rate(&ids(&["b"]), 3);
    assert_eq!(controller.item("b").unwrap().rating, Some(3));
    controller.trash(&ids(&["c"]));
    assert!(!controller.visible().iter().any(|i| i.id == "c"));
    controller.undo();
    controller.undo();
    assert_eq!(controller.item("c").unwrap().deleted, None);
    assert_eq!(controller.item("b").unwrap().rating, None);
    controller.redo();
    assert_eq!(controller.item("b").unwrap().rating, Some(3));
    assert!(controller.take_edits());
}

#[test]
fn renames_and_merges_tags_deletes_folders_without_losing_items_and_empties_the_trash() {
    let mut controller = fresh();
    controller.tag(&ids(&["a"]), &ids(&["new"]), false);
    controller.rename_tag("old", "new");
    assert_eq!(controller.item("c").unwrap().tags, ["new"]);
    controller.file(&ids(&["a"]), "g", false, None);
    controller.delete_folder("f");
    assert!(controller.data.folders.is_empty());
    assert!(controller.item("a").unwrap().folders.is_empty());
    controller.trash(&ids(&["a", "b"]));
    assert_eq!(controller.empty_trash(Some(&ids(&["a"]))), ["Library/Files/a.jpg"]);
    assert!(controller.item("a").is_none());
    assert!(controller.move_folder("missing", None, None));
}

#[test]
fn refuses_to_nest_a_folder_inside_itself_and_selects_ranges_in_view_order() {
    let mut controller = fresh();
    assert!(!controller.move_folder("f", Some("g"), None));
    controller.set_view(ViewPatch { sort: Some(Sort { key: SortKey::Name, descending: false }), ..Default::default() });
    controller.select("a", SelectMode::Replace);
    controller.select("c", SelectMode::Extend);
    assert_eq!(controller.view.selection, ["a", "b", "c"]);
    controller.select("b", SelectMode::Toggle);
    assert_eq!(controller.view.selection, ["a", "c"]);
}

#[test]
fn annotations_reach_history_and_scopes_reset_selection() {
    let mut controller = fresh();
    controller.rate(&ids(&["a"]), 2);
    controller.annotate("a", &library::controller::Annotation { palette: Some(vec![("aabbcc".into(), 50.)]), ..Default::default() });
    controller.undo();
    assert_eq!(controller.item("a").unwrap().palette, Some(vec![("aabbcc".into(), 50.)]));
    assert_eq!(controller.item("a").unwrap().rating, None);
    controller.set_selection(ids(&["a"]));
    controller.set_random(|| 0.5);
    controller.set_view(ViewPatch { scope: Some(Scope::Random), ..Default::default() });
    assert!(controller.view.selection.is_empty());
    assert_eq!(controller.view.seed, 5e8);
    controller.readonly = true;
    assert!(!controller.rate(&ids(&["a"]), 5));
    let created = fresh().create_folder("  ", Some("f"));
    assert_eq!((created.name.as_str(), created.order.as_str()), ("New folder", "a2"));
}

#[test]
fn new_items_land_in_the_viewed_folder_and_report_duplicates() {
    let mut controller = fresh();
    controller.set_view(ViewPatch { scope: Some(Scope::Folder { id: "g".into() }), ..Default::default() });
    let found = |path: &str| AddedFile {
        path: path.into(),
        name: "x".into(),
        ext: "jpg".into(),
        size: 1000.,
        w: Some(400.),
        h: Some(300.),
        modified: 0.,
    };
    let (added, notice) = add_found(&mut controller, &[found("Library/Files/x.jpg"), found("Library/Files/y.jpg")], None);
    assert_eq!(notice, "Added 2 items · 2 may already be in the library");
    assert_eq!(controller.view.selection, added);
    assert_eq!(controller.item(&added[0]).unwrap().folders, ["g"]);
    assert_eq!(controller.item(&added[1]).unwrap().added, NOW + 1.);
    assert_eq!(linkable(&controller, &ids(&["Library/Files/x.jpg", "Note.md", "Other.png"])), ["Other.png"]);
}

// ── Viewer ───────────────────────────────────────────────────────────────

#[test]
fn smart_zoom_fits_large_shows_small_and_reads_tall_screenshots_from_the_top() {
    let (w, h) = (1000., 800.);
    assert_eq!(viewer::smart_view("big", 4000., 3000., w, h, FitMode::Smart).zoom, 0.25);
    assert_eq!(viewer::smart_view("small", 200., 100., w, h, FitMode::Smart).zoom, 1.);
    assert_eq!(viewer::smart_view("small", 200., 100., w, h, FitMode::Window).zoom, 5.);
    let tall = viewer::smart_view("page", 1200., 5000., w, h, FitMode::Smart);
    assert_eq!(tall.zoom, 1000. / 1200.);
    assert!(tall.y > 0.);
    assert_eq!(viewer::smart_view("icon@2x", 400., 400., w, h, FitMode::Smart).zoom, 0.5);
    assert_eq!(viewer::smart_view("icon@1.5X", 300., 300., w, h, FitMode::Smart).zoom, 1. / 1.5);
}

#[test]
fn wheel_steps_ladder_and_clamping() {
    assert_eq!(viewer::wheel_zoom(1., 0.5, WheelInput::Scroll { legacy: 120. }), Some(1.2));
    assert_eq!(viewer::wheel_zoom(1., 0.5, WheelInput::Scroll { legacy: 50. }), Some(1.1));
    assert_eq!(viewer::wheel_zoom(1., 0.5, WheelInput::Scroll { legacy: 0.5 }), None);
    assert_eq!(viewer::wheel_zoom(0.5, 0.5, WheelInput::Scroll { legacy: -120. }), Some(0.5));
    assert_eq!(viewer::wheel_zoom(7.9, 0.5, WheelInput::Scroll { legacy: 120. }), Some(8.));
    assert_eq!(viewer::wheel_zoom(1., 0.5, WheelInput::Pinch { delta_y: -5. }), Some(1.1));
    assert_eq!(viewer::ladder_step(1., true), Some(2.));
    assert_eq!(viewer::ladder_step(1., false), Some(0.5));
    assert_eq!(viewer::ladder_step(8., true), None);
    let clamped = viewer::clamp_view(View { zoom: 1., x: 5000., y: 30. }, 2000., 500., 1000., 800.);
    assert_eq!((clamped.x, clamped.y), (500., 0.));
    let anchored = viewer::zoom_at(View::default(), 2., 100., 0.);
    assert_eq!(anchored.x, -100.);
    let order = ids(&["a", "b"]);
    assert_eq!(viewer::step(&order, "a", 1), Ok("b"));
    assert_eq!(viewer::step(&order, "b", 1), Err("Last item"));
    assert_eq!(viewer::step(&order, "a", -1), Err("First item"));
    let prefs = ViewerPreferences::default();
    let mut session = ViewerSession::default();
    let target = session.go(&prefs, "a", View { zoom: 2., x: 10., y: 0. }, 2000., 2000., 1000., 800.);
    assert_eq!(session.opening_view(&prefs, "a", "a", 2000., 2000., 1000., 800.), target);
    let (eased, done) = viewer::ease(View::default(), target);
    assert!(!done && eased.zoom > 1.);
}

#[test]
fn viewer_and_grid_keys() {
    let key =
        |key: &str, code: &str, modifier: bool, shift: bool| Key { key: key.into(), code: code.into(), r#mod: modifier, shift, alt: false };
    assert_eq!(viewer::viewer_key(&key("Escape", "Escape", false, false), FileKind::Image, false), Some(ViewerCommand::Close));
    assert_eq!(viewer::viewer_key(&key("d", "KeyD", false, false), FileKind::Image, false), Some(ViewerCommand::Step(1)));
    assert_eq!(viewer::viewer_key(&key("0", "Digit0", true, false), FileKind::Image, false), Some(ViewerCommand::ActualSize));
    assert_eq!(viewer::viewer_key(&key("3", "Digit3", false, false), FileKind::Image, false), Some(ViewerCommand::Rate(3)));
    assert_eq!(viewer::viewer_key(&key(" ", "Space", false, false), FileKind::Video, false), Some(ViewerCommand::PlayPause));
    assert_eq!(viewer::viewer_key(&key(" ", "Space", false, false), FileKind::Image, false), Some(ViewerCommand::Close));
    assert_eq!(
        grid_key(&key("ArrowDown", "ArrowDown", false, true), &Scope::All, true, false),
        Some(GridCommand::Move { direction: Direction::Down, extend: true })
    );
    assert_eq!(grid_key(&key("2", "Digit2", true, false), &Scope::All, true, false), Some(GridCommand::Scope(Scope::Uncategorized)));
    assert_eq!(
        grid_key(&Key { alt: true, ..key("¡", "Digit1", false, false) }, &Scope::All, true, false),
        Some(GridCommand::Layout(Layout::Grid))
    );
    assert_eq!(grid_key(&key("4", "Digit4", false, false), &Scope::All, false, false), None);
    assert_eq!(grid_key(&key("4", "Digit4", false, false), &Scope::All, true, false), Some(GridCommand::Rate(4)));
    assert_eq!(grid_key(&key("r", "KeyR", false, false), &Scope::Random, false, false), Some(GridCommand::Reshuffle));
}

// ── Files and Eagle import ───────────────────────────────────────────────

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("notolibra-library-{name}-{}-{}", std::process::id(), new_id("")));
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut bytes = hex("89504e470d0a1a0a0000000d49484452");
    bytes.extend(w.to_be_bytes());
    bytes.extend(h.to_be_bytes());
    bytes.extend(hex("080600000000000000"));
    bytes
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
}

/// A JPEG header: SOI, an EXIF APP1 with an orientation, SOF0 with the size.
fn jpeg(w: u16, h: u16, orientation: u16) -> Vec<u8> {
    let mut tiff = b"II*\0".to_vec();
    tiff.extend(8u32.to_le_bytes());
    tiff.extend(1u16.to_le_bytes());
    tiff.extend(0x0112u16.to_le_bytes());
    tiff.extend(3u16.to_le_bytes());
    tiff.extend(1u32.to_le_bytes());
    tiff.extend(orientation.to_le_bytes());
    tiff.extend([0, 0, 0, 0, 0, 0]);
    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend(tiff);
    let mut bytes = vec![0xff, 0xd8, 0xff, 0xe1];
    bytes.extend(((app1.len() + 2) as u16).to_be_bytes());
    bytes.extend(app1);
    bytes.extend([0xff, 0xc0, 0, 17, 8]);
    bytes.extend(h.to_be_bytes());
    bytes.extend(w.to_be_bytes());
    bytes.extend([3; 12]);
    bytes
}

#[test]
fn header_sizes_free_names_and_copies() {
    assert_eq!(header_dimensions(&png(2, 3)), Some((2., 3.)));
    assert_eq!(header_dimensions(&jpeg(640, 480, 1)), Some((640., 480.)));
    assert_eq!(header_dimensions(&jpeg(640, 480, 6)), Some((480., 640.)));
    let mut gif = b"GIF89a".to_vec();
    gif.extend([10, 0, 20, 0, 0, 0]);
    assert_eq!(header_dimensions(&gif), Some((10., 20.)));
    let temp = Temp::new("files");
    let root = temp.0.join("vault");
    std::fs::create_dir_all(root.join("Library/Files")).unwrap();
    std::fs::write(root.join("Library/Files/Plate 1.png"), png(5, 6)).unwrap();
    assert_eq!(free_name(&root, "Library/Files", "Plate 1.PNG").unwrap(), "Library/Files/Plate 1 2.png");
    assert_eq!(free_name(&root, "Library/Files", "a:b#c?.jpg").unwrap(), "Library/Files/a b c.jpg");
    // As Node's `path.extname` reads it, "...." ends in the extension ".".
    assert_eq!(free_name(&root, "Library/Files", "....").unwrap(), "Library/Files/Untitled.");
    assert!(safe_path(&root, "../x", true).is_err());
    assert!(safe_path(&root, ".hidden/x", true).is_err());
    let described = describe(&root, "Library/Files/Plate 1.png").unwrap();
    assert_eq!(
        (described.name.as_str(), described.ext.as_str(), described.w, described.h, described.size),
        ("Plate 1", "png", Some(5.), Some(6.), 33.)
    );
    let outside = temp.0.join("Plate 1.png");
    std::fs::write(&outside, png(7, 8)).unwrap();
    let added = add_files(&root, "Library/Files", &[outside, temp.0.join("missing.png"), PathBuf::from("relative.png")]).unwrap();
    assert_eq!(added.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["Library/Files/Plate 1 2.png"]);
    let pasted = add_bytes(&root, "Library/New", "", &png(1, 1)).unwrap();
    assert_eq!(pasted.path, "Library/New/Pasted image.png");
    assert!(image_dimensions(&root.join(&pasted.path)).is_some());
}

fn eagle_fixture(temp: &Path) -> (PathBuf, PathBuf) {
    let (vault, source) = (temp.join("vault"), temp.join("Refs.library"));
    std::fs::create_dir_all(&vault).unwrap();
    for info in ["AAA.info", "BBB.info"] {
        std::fs::create_dir_all(source.join("images").join(info)).unwrap();
    }
    std::fs::write(source.join("metadata.json"), r#"{"folders":[{"id":"F1","name":"Doré","iconColor":"yellow","children":[{"id":"F2","name":"Plates","children":[]}]}],"smartFolders":[{"id":"S1","name":"Big","conditions":[{"match":"AND","rules":[{"property":"width","method":">","value":[1000]}]}]}],"quickAccess":[{"type":"folder","id":"F1"}],"tagsGroups":[{"id":"G1","name":"Media","tags":["ink"],"color":"blue"}]}"#).unwrap();
    std::fs::write(source.join("tags.json"), r#"{"historyTags":["ink"],"starredTags":["ink"]}"#).unwrap();
    let image = hex("89504e470d0a1a0a0000000d49484452000000020000000308060000009d74cb2b");
    std::fs::write(source.join("images/AAA.info/Plate 1.png"), &image).unwrap();
    std::fs::write(source.join("images/AAA.info/Plate 1_thumbnail.png"), "thumb").unwrap();
    std::fs::write(source.join("images/AAA.info/metadata.json"), r#"{"id":"AAA","name":"Plate 1","ext":"png","size":33,"btime":1,"mtime":2,"modificationTime":1000,"lastModified":2000,"width":2,"height":3,"tags":["ink"],"folders":["F2","GONE"],"isDeleted":false,"url":"https://x","annotation":"Note","star":4,"palettes":[{"color":[255,0,0],"ratio":60,"$$hashKey":"x"}]}"#).unwrap();
    std::fs::write(source.join("images/BBB.info/Plate 1.png"), &image).unwrap();
    std::fs::write(source.join("images/BBB.info/metadata.json"), r#"{"id":"BBB","name":"Plate 1","ext":"png","size":33,"modificationTime":500,"tags":[],"folders":[],"isDeleted":true,"deletedTime":900,"url":"","annotation":""}"#).unwrap();
    (vault, source)
}

#[test]
fn eagle_import_copies_originals_and_keeps_ids_folders_tags_ratings_notes_palettes_and_the_trash() {
    let temp = Temp::new("eagle");
    let (vault, source) = eagle_fixture(&temp.0);
    let mut progress = Vec::new();
    let result = import_eagle_library(&vault, &source, "Library/Refs", |done, total| progress.push((done, total))).unwrap();
    assert_eq!((result.name.as_str(), result.skipped), ("Refs", 0));
    assert_eq!(progress.last(), Some(&(2, 2)));
    let mut files: Vec<String> =
        std::fs::read_dir(vault.join("Library/Refs")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    files.sort();
    assert_eq!(files, ["Plate 1 2.png", "Plate 1.png"]);
    let data = &result.data;
    assert_eq!(data.folders.len(), 2);
    assert_eq!(
        (data.folders[0].id.as_str(), data.folders[0].name.as_str(), data.folders[0].color),
        ("F1", "Doré", Some(FolderColor::Yellow))
    );
    assert_eq!((data.folders[1].id.as_str(), data.folders[1].parent.as_deref()), ("F2", Some("F1")));
    assert_eq!(
        canvas_core::json::stringify(&group_value(&data.smart_folders[0].rules)),
        r#"{"match":"all","rules":[{"field":"width","op":"gt","value":[1000]}]}"#
    );
    assert_eq!(*data.tag_groups, [TagGroup { id: "G1".into(), name: "Media".into(), tags: ids(&["ink"]), color: Some(FolderColor::Blue) }]);
    assert_eq!(*data.quick_access, [Shortcut { kind: ShortcutKind::Folder, id: "F1".into() }]);
    assert_eq!(*data.starred_tags, ["ink"]);
    let (trashed, plate) = (&data.items[0], &data.items[1]);
    assert_eq!((plate.id.as_str(), plate.src.as_str(), plate.name.as_str()), ("AAA", "[[Library/Refs/Plate 1.png]]", "Plate 1"));
    assert_eq!((plate.w, plate.h, plate.added, plate.modified), (Some(2.), Some(3.), 1000., 2000.));
    assert_eq!((plate.tags.clone(), plate.folders.clone(), plate.rating), (ids(&["ink"]), ids(&["F2"]), Some(4)));
    assert_eq!((plate.url.as_deref(), plate.note.as_deref()), (Some("https://x"), Some("Note")));
    assert_eq!(plate.palette, Some(vec![("ff0000".into(), 60.)]));
    assert_eq!((trashed.id.as_str(), trashed.deleted, trashed.src.as_str()), ("BBB", Some(900.), "[[Library/Refs/Plate 1 2.png]]"));
    assert_eq!(image_dimensions(&vault.join("Library/Refs/Plate 1.png")), Some((2., 3.)));
    // Merged into a library holding one of the ids already: that one gets a new id.
    let mut controller = LibraryController::default();
    controller.load(LibraryData::with_items(vec![item("AAA")]));
    assert!(merge_import(&mut controller, data));
    assert_eq!(controller.data.items.len(), 3);
    assert_eq!(controller.data.items.iter().filter(|i| i.id == "AAA").count(), 1);
}

#[test]
fn eagle_import_refuses_folders_that_are_not_eagle_libraries() {
    let temp = Temp::new("not-eagle");
    let error = import_eagle_library(&temp.0, &temp.0, "X", |_, _| {}).unwrap_err();
    assert!(error.message.contains("not an Eagle library"));
}
