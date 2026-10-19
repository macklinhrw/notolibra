//! `fractional-indexing` 4.0.0's own outputs. Regenerate from the repository root with
//! `node native/crates/canvas_core/tests/fixtures/fractional.mjs "$PWD" > native/crates/canvas_core/tests/fixtures/fractional.json`.

use canvas_core::fractional::{generate_key_between, generate_n_keys_between};
use canvas_core::json::{self, Value};

fn fixture() -> Value {
    json::parse(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fractional.json")).unwrap()).unwrap()
}

fn bound(value: &Value) -> Option<&str> {
    value.as_str()
}

/// JavaScript's result: keys, or its error message (`None` for a `TypeError`,
/// whose message comes from the engine rather than the library).
fn check<T: PartialEq + std::fmt::Debug>(case: &str, actual: Result<T, String>, expected: &Value, value: impl Fn(&Value) -> T) {
    match expected.get("error") {
        Some(message) => {
            let error = actual.expect_err(case);
            if expected.get("type").and_then(Value::as_str) == Some("Error") {
                assert_eq!(error, message.as_str().unwrap(), "{case}");
            }
        }
        None => assert_eq!(actual.as_ref().map_err(String::as_str), Ok(&value(expected)), "{case}"),
    }
}

#[test]
fn key_between_matches_the_library() {
    let fixture = fixture();
    let cases = fixture.get("between").unwrap().as_array().unwrap();
    assert!(cases.len() > 1500);
    for case in cases {
        let [a, b, expected] = case.as_array().unwrap() else { panic!() };
        let label = format!("{a:?} {b:?}");
        check(&label, generate_key_between(bound(a), bound(b)), expected, |v| v.as_str().unwrap().to_string());
    }
}

#[test]
fn n_keys_between_match_the_library() {
    let fixture = fixture();
    let cases = fixture.get("nkeys").unwrap().as_array().unwrap();
    for case in cases {
        let [a, b, n, expected] = case.as_array().unwrap() else { panic!() };
        let n = n.as_f64().unwrap() as usize;
        let label = format!("{a:?} {b:?} {n}");
        let keys = |v: &Value| v.as_array().unwrap().iter().map(|k| k.as_str().unwrap().to_string()).collect::<Vec<_>>();
        let actual = generate_n_keys_between(bound(a), bound(b), n);
        // With reversed bounds the library bisects without swapping, so only ordered bounds sort.
        let reversed = matches!((bound(a), bound(b)), (Some(a), Some(b)) if a > b);
        if let (Ok(list), false) = (&actual, reversed) {
            assert!(list.windows(2).all(|w| w[0] < w[1]), "{label}: sorted and distinct");
        }
        check(&label, actual, expected, keys);
    }
}
