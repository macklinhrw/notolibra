//! Message handling without a server: the conversions `tests/code-lsp.test.ts`
//! checks through its scripted server, on the JSON directly.

use super::*;
use serde_json::json;

const TEXT: &str = "hello world\nsecond line\n";

fn range(a: (usize, usize), b: (usize, usize)) -> Value {
    json!({ "start": { "line": a.0, "character": a.1 }, "end": { "line": b.0, "character": b.1 } })
}

#[test]
fn positions_count_utf16_units_and_offsets_are_bytes() {
    let text = Rope::from_str("a😀b\nçd\n");
    assert_eq!(position_at(&text, 5), Position { line: 0, character: 3 });
    assert_eq!(offset_at(&text, Position { line: 0, character: 3 }), 5);
    assert_eq!(position_at(&text, 9), Position { line: 1, character: 1 });
    // Past the line's end: its end. Past the last line: the last line.
    assert_eq!(offset_at(&text, Position { line: 0, character: 99 }), 6);
    assert_eq!(offset_at(&text, Position { line: 9, character: 0 }), text.len_bytes());
}

#[test]
fn offsets_map_through_patches_with_their_bias() {
    let patches = vec![Patch { start: 2, end: 2, text: "XY".into() }, Patch { start: 6, end: 8, text: String::new() }];
    assert_eq!(map_offset(1, &patches, Bias::Right), 1);
    assert_eq!(map_offset(2, &patches, Bias::Left), 2);
    assert_eq!(map_offset(2, &patches, Bias::Right), 4);
    assert_eq!(map_offset(5, &patches, Bias::Right), 6);
    assert_eq!(map_offset(9, &patches, Bias::Right), 9);
}

#[test]
fn maps_diagnostics_to_offsets_with_the_rule_code_in_the_source() {
    let view = View::current(Rope::from_str(TEXT));
    let items = [
        json!({ "range": range((0, 6), (0, 11)), "severity": 2, "message": "bad word", "code": "E1" }),
        json!({ "range": range((1, 0), (1, 6)), "message": "no severity", "source": "lint" }),
        json!({ "range": range((0, 0), (0, 1)), "message": "ts said", "source": "ts", "code": { "value": 2304 } }),
        json!({ "message": "no range" }),
    ];
    let list = diagnostics(&view, "Fake", &items);
    assert_eq!(list.len(), 3);
    assert_eq!(
        list[0],
        Diagnostic {
            start: 6,
            end: 11,
            severity: Severity::Warning,
            message: "bad word".into(),
            source: Some("Fake (E1)".into()),
            unnecessary: false,
            deprecated: false
        }
    );
    assert_eq!(
        list[1],
        Diagnostic {
            start: 12,
            end: 18,
            severity: Severity::Error,
            message: "no severity".into(),
            source: Some("lint".into()),
            unnecessary: false,
            deprecated: false
        }
    );
    assert_eq!(list[2].source.as_deref(), Some("Fake (2304)"));
}

#[test]
fn diagnostics_for_an_older_version_land_on_the_text_now() {
    // The server answered for TEXT; "XX" was typed at the start since.
    let view = View { text: Rope::from_str(TEXT), patches: vec![Patch { start: 0, end: 0, text: "XX".into() }] };
    let list = diagnostics(&view, "Fake", &[json!({ "range": range((0, 6), (0, 11)), "message": "m" })]);
    assert_eq!((list[0].start, list[0].end), (8, 13));
}

#[test]
fn flattens_hover_contents() {
    let contents = json!([{ "language": "python", "value": "def f()" }, "plain", { "kind": "markdown", "value": "md" }]);
    assert_eq!(text_of(&contents), "```python\ndef f()\n```\n\nplain\n\nmd");
    assert_eq!(text_of(&json!({ "kind": "plaintext", "value": "x" })), "x");
    assert_eq!(text_of(&Value::Null), "");
}

fn sample_list() -> Value {
    json!({
        "isIncomplete": true,
        "items": [
            { "label": "world", "kind": 6, "textEdit": { "range": range((0, 6), (0, 8)), "newText": "world" }, "documentation": { "kind": "markdown", "value": "**docs**" }, "detail": "str", "sortText": "1", "filterText": "wor" },
            { "label": " print", "kind": 3, "insertText": "print(${1:value})", "insertTextFormat": 2, "additionalTextEdits": [{ "range": range((0, 0), (0, 0)), "newText": "import x\n" }] },
            { "label": "replaced", "textEdit": { "insert": range((0, 6), (0, 7)), "replace": range((0, 6), (0, 8)), "newText": "replaced" }, "preselect": true },
        ],
    })
}

#[test]
fn converts_completion_items() {
    let view = View::current(Rope::from_str(TEXT));
    let list = completion(&view, 8, &sample_list()).unwrap();
    assert!(list.incomplete);
    let (world, print, replaced) = (&list.items[0], &list.items[1], &list.items[2]);
    assert_eq!(world.label, "world");
    assert_eq!(world.kind, Some("variable"));
    assert_eq!(world.detail.as_deref(), Some("str"));
    assert_eq!(world.documentation.as_deref(), Some("**docs**"));
    assert_eq!((world.filter_text.as_str(), world.sort_text.as_str()), ("wor", "1"));
    assert_eq!(world.edit, Edit { start: 6, end: 8, text: "world".into() });
    assert!(!world.snippet);
    // No textEdit: the identifier before the cursor ("wo", 6 to 8).
    assert_eq!(print.label, "print");
    assert_eq!(print.kind, Some("function"));
    assert_eq!((print.filter_text.as_str(), print.sort_text.as_str()), ("print", "print"));
    assert_eq!(print.edit, Edit { start: 6, end: 8, text: "print(${1:value})".into() });
    assert!(print.snippet);
    assert_eq!(print.additional_edits, vec![Edit { start: 0, end: 0, text: "import x\n".into() }]);
    assert_eq!((replaced.edit.start, replaced.edit.end, replaced.preselect), (6, 8, true));
}

#[test]
fn carries_completion_through_edits_made_while_it_was_asked() {
    // "XX" typed at the start: everything shifts by two.
    let view = View { text: Rope::from_str(TEXT), patches: vec![Patch { start: 0, end: 0, text: "XX".into() }] };
    let list = completion(&view, 8, &sample_list()).unwrap();
    assert_eq!((list.items[0].edit.start, list.items[0].edit.end), (8, 10));
    assert_eq!((list.items[1].edit.start, list.items[1].edit.end), (8, 10));
    // A point at the top stays before what was typed there.
    assert_eq!((list.items[1].additional_edits[0].start, list.items[1].additional_edits[0].end), (0, 0));
    // Typed at the end of the word: the edit grows to cover it.
    let view = View { text: Rope::from_str(TEXT), patches: vec![Patch { start: 8, end: 8, text: "r".into() }] };
    let list = completion(&view, 8, &sample_list()).unwrap();
    assert_eq!((list.items[0].edit.start, list.items[0].edit.end), (6, 9));
}

#[test]
fn caps_long_lists_keeping_matches_for_the_typed_word() {
    let items: Vec<Value> =
        (0..2400).map(|i| json!({ "label": if i == 2399 { "worldly".to_owned() } else { format!("item{i}") } })).collect();
    let view = View::current(Rope::from_str(TEXT));
    let list = completion(&view, 8, &Value::Array(items)).unwrap();
    assert_eq!(list.items.len(), MAX_COMPLETIONS);
    assert_eq!(list.items[0].label, "worldly");
    assert!(list.incomplete);
}

#[test]
fn completion_uses_the_lists_default_edit_range_and_format() {
    let view = View::current(Rope::from_str(TEXT));
    let result = json!({ "itemDefaults": { "editRange": { "insert": range((0, 6), (0, 7)), "replace": range((0, 6), (0, 8)) }, "insertTextFormat": 2 }, "items": [{ "label": "w", "labelDetails": { "detail": "(x)", "description": "mod" } }] });
    let item = &completion(&view, 8, &result).unwrap().items[0];
    assert_eq!((item.edit.start, item.edit.end, item.snippet), (6, 8, true));
    assert_eq!(item.detail.as_deref(), Some("(x) mod"));
}

#[test]
fn converts_signature_parameters_to_byte_offsets() {
    let help = signature_help(&json!({
        "activeSignature": 1, "activeParameter": 1,
        "signatures": [
            { "label": "f(a)", "parameters": [{ "label": "a" }] },
            { "label": "f(a: int, ab: str)", "documentation": "Does f.", "parameters": [{ "label": "a: int" }, { "label": "ab: str" }] },
        ],
    }))
    .unwrap();
    assert_eq!(help.label, "f(a: int, ab: str)");
    assert_eq!(help.documentation.as_deref(), Some("Does f."));
    assert_eq!(help.parameters, vec![(2, 8), (10, 17)]);
    assert_eq!((help.active_parameter, help.overloads.as_deref()), (1, Some("2/2")));
    // Offsets as given, in UTF-16 units of the label.
    let help = signature_help(
        &json!({ "signatures": [{ "label": "g(é, y)", "parameters": [{ "label": [2, 3] }, { "label": [5, 6] }] }], "activeParameter": 1 }),
    )
    .unwrap();
    assert_eq!(help.parameters, vec![(2, 4), (6, 7)]);
    assert_eq!((help.active_parameter, help.overloads), (1, None));
    assert!(signature_help(&json!({ "signatures": [] })).is_none());
}

#[test]
fn resolves_definitions_from_location_and_location_link() {
    let link = json!([{ "targetUri": "file:///tmp/other%20file.py", "targetRange": range((0, 0), (9, 0)), "targetSelectionRange": range((3, 4), (3, 5)) }]);
    assert_eq!(definition(&link), Some(Location { absolute: "/tmp/other file.py".into(), line: 3, character: 4 }));
    let location = json!({ "uri": "file:///tmp/a.py", "range": range((1, 2), (1, 3)) });
    assert_eq!(definition(&location), Some(Location { absolute: "/tmp/a.py".into(), line: 1, character: 2 }));
    assert_eq!(definition(&json!([{ "uri": "untitled:1", "range": range((0, 0), (0, 0)) }])), None);
    assert_eq!(definition(&Value::Null), None);
}

#[test]
fn maps_formatting_edits() {
    let view = View::current(Rope::from_str(TEXT));
    assert_eq!(
        formatting(&view, &json!([{ "range": range((1, 0), (1, 6)), "newText": "SECOND" }])),
        vec![Edit { start: 12, end: 18, text: "SECOND".into() }]
    );
    assert_eq!(formatting(&view, &Value::Null), vec![]);
}

#[test]
fn file_uris_round_trip() {
    let path = std::path::Path::new("/tmp/Interview Prep/two_sum ü#1.py");
    let uri = file_uri(path);
    assert_eq!(uri, "file:///tmp/Interview%20Prep/two_sum%20%C3%BC%231.py");
    assert_eq!(path_of_uri(&uri).as_deref(), Some(path));
    assert_eq!(path_of_uri("file://localhost/a/b"), Some("/a/b".into()));
    assert_eq!(path_of_uri("https://x"), None);
}
