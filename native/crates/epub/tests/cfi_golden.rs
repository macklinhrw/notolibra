//! Parity with the vendored `epubcfi.js`: `tests/data/cfi-golden.json` holds
//! its `collapse` (parse then print) of random and structured CFIs, its
//! `compare` of random pairs, and `buildRange` (through
//! `fromCalibreHighlight`). Cases where the JavaScript throws or prints
//! `NaN` are left out. Regenerate with `node cfi-golden.mjs` (the script is
//! described in the JSON's provenance: Node 26, the repository's
//! src/epub/vendor/epubcfi.js).

use epub::cfi;
use serde_json::Value;
use std::cmp::Ordering;

fn golden() -> Value {
    serde_json::from_str(include_str!("data/cfi-golden.json")).unwrap()
}

#[test]
fn collapse_matches_epubcfi_js() {
    let data = golden();
    let mut checked = 0;
    for case in data["cases"].as_array().unwrap() {
        let s = case["s"].as_str().unwrap();
        if let (Some(start), Some(end)) = (case["start"].as_str(), case["end"].as_str()) {
            assert_eq!(cfi::collapse_str(s, false), start, "collapse({s:?})");
            assert_eq!(cfi::collapse_str(s, true), end, "collapse({s:?}, true)");
            checked += 1;
        }
    }
    assert!(checked > 400);
}

#[test]
fn compare_matches_epubcfi_js() {
    let data = golden();
    for case in data["compares"].as_array().unwrap() {
        let (a, b) = (case[0].as_str().unwrap(), case[1].as_str().unwrap());
        let expected = match case[2].as_i64().unwrap() {
            -1 => Ordering::Less,
            0 => Ordering::Equal,
            _ => Ordering::Greater,
        };
        assert_eq!(cfi::compare_str(a, b), expected, "compare({a:?}, {b:?})");
    }
}

#[test]
fn build_range_matches_epubcfi_js() {
    let data = golden();
    for case in data["ranges"].as_array().unwrap() {
        let (a, b, expected) = (case[0].as_str().unwrap(), case[1].as_str().unwrap(), case[2].as_str().unwrap());
        assert_eq!(cfi::build_range(&cfi::parse(a), &cfi::parse(b)).to_string(), expected, "buildRange({a:?}, {b:?})");
    }
}
