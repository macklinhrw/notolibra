//! Golden test for the mhchem port: `chem_parse` against the TeX that KaTeX's
//! mhchem.js produces (tests/golden/mhchem.json, from
//! archive/electron/scripts/native-editor/gen-mhchem-goldens.mjs).

use math::mhchem::chem_parse;

#[test]
fn mhchem_matches_katex() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/mhchem.json");
    let text = std::fs::read_to_string(path).expect("read mhchem golden");
    let cases: serde_json::Value = serde_json::from_str(&text).expect("parse mhchem golden");
    let cases = cases.as_array().expect("golden is an array");
    let mut failures = Vec::new();
    for case in cases {
        let machine = case["machine"].as_str().unwrap();
        let input = case["input"].as_str().unwrap();
        let got = chem_parse(input, machine);
        let ok = match (
            case.get("tex").and_then(|v| v.as_str()),
            case.get("error").and_then(|v| v.as_str()),
        ) {
            (Some(tex), _) => got.as_deref() == Ok(tex),
            (None, Some(error)) => got.as_ref().err().map(String::as_str) == Some(error),
            _ => panic!("golden case without tex or error: {case}"),
        };
        if !ok {
            failures.push(format!(
                "\\{machine}{{{input:?}}}\n   want: {}\n    got: {got:?}",
                case.get("tex").or_else(|| case.get("error")).unwrap()
            ));
        }
    }
    let total = cases.len();
    assert!(
        failures.is_empty(),
        "{} of {total} mhchem cases differ ({} pass):\n{}",
        failures.len(),
        total - failures.len(),
        failures.join("\n")
    );
    eprintln!("mhchem: {total}/{total} golden cases match");
}
