//! Compares `note_model::blocks::blocks_in` with the Electron app's
//! `blocksIn` on every note in `tests/golden/blocks.json` (written by
//! archive/electron/scripts/native-editor/blocks.golden.test.ts).

use serde_json::Value;

#[test]
fn matches_electron_blocks() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/blocks.json");
    let cases: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path).expect("golden file")).unwrap();
    let mut failures = Vec::new();
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let body = case["body"].as_str().unwrap();
        let ours = note_model::blocks::blocks_in(body, &markdown::parse(body));
        let ours: Vec<Value> = ours
            .iter()
            .map(|b| {
                serde_json::json!({
                    "from": b.from, "to": b.to, "ownTo": b.own_to, "id": b.id, "aliases": b.aliases,
                    "text": b.text, "context": b.context, "kind": b.kind.name(), "children": b.children,
                })
            })
            .collect();
        let theirs = case["blocks"].as_array().unwrap();
        if &ours != theirs {
            let first = ours.iter().zip(theirs).find(|(a, b)| a != b);
            failures.push(format!("{name}: {} vs {} blocks; first difference {first:?}", ours.len(), theirs.len()));
        }
    }
    assert!(failures.is_empty(), "{} of {} notes differ:\n{}", failures.len(), cases.len(), failures.join("\n"));
}
