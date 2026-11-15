//! Compares `rename_links` with the Electron app's `renameLinks` (resolving
//! through `pageResolver`, as `renameNote` does) on every case in
//! `tests/golden/rename.json.zst` (written by
//! archive/electron/scripts/native-editor/rename.golden.test.ts).

use note_model::rename::{PageResolver, RenameOptions, rename_links};
use serde_json::Value;

#[test]
fn rename_links_match_the_typescript() {
    let file = std::fs::File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/rename.json.zst"))
        .expect("golden renames (run the generator)");
    let decoder = ruzstd::decoding::StreamingDecoder::new(file).expect("zstd golden");
    let golden: Value = serde_json::from_reader(std::io::BufReader::new(decoder)).expect("golden JSON");
    let root = golden["root"].as_str().unwrap();
    let strings = |value: &Value| value.as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect::<Vec<_>>();
    let notes: Vec<(String, Vec<String>)> = golden["vault"]
        .as_array()
        .unwrap()
        .iter()
        .map(|note| (note["path"].as_str().unwrap().to_owned(), strings(&note["aliases"])))
        .collect();
    let pages = PageResolver::new(root, &notes, &strings(&golden["folders"]), &strings(&golden["linkPaths"]));
    let mut failures = Vec::new();
    let cases = golden["cases"].as_array().unwrap();
    for case in cases {
        let (from, content) = (case["from"].as_str().unwrap(), case["content"].as_str().unwrap());
        let (old, new) = (case["oldPath"].as_str().unwrap(), case["newPath"].as_str().unwrap());
        let resolve = |raw: &str| pages.resolve(from, raw);
        let got = rename_links(content, old, new, &resolve, RenameOptions { root: Some(root), ..Default::default() });
        let expected = match (case.get("ok"), case.get("error")) {
            (Some(ok), _) => Ok(ok.as_str().unwrap().to_owned()),
            (_, Some(error)) => Err(error.as_str().unwrap().to_owned()),
            _ => panic!("no outcome"),
        };
        let got = got.map_err(str::to_owned);
        if got != expected {
            failures.push(format!("{from}: {old} -> {new}\n{content}\n  expected {expected:?}\n  got      {got:?}"));
        }
    }
    if !failures.is_empty() {
        panic!(
            "{} of {} renames differ:\n{}",
            failures.len(),
            cases.len(),
            failures.iter().take(6).cloned().collect::<Vec<_>>().join("\n")
        );
    }
}
