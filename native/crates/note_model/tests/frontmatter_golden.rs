//! Compares `inspect_frontmatter`, `update_property` and `add_property` with
//! the Electron app's own functions on every case in
//! `tests/golden/frontmatter.json.zst` (written by
//! archive/electron/scripts/native-editor/frontmatter.golden.test.ts).
//!
//! Set `FRONTMATTER_GOLDEN` to another file written the same way (say, from
//! a vault outside the repository) to check that instead.

use note_model::frontmatter::{Frontmatter, PropertyValue, add_property, inspect_frontmatter, update_property};
use serde_json::Value;

fn value(json: &Value) -> PropertyValue {
    match json {
        Value::String(text) => PropertyValue::Text(text.clone()),
        Value::Number(number) => PropertyValue::Number(number.as_f64().unwrap()),
        Value::Bool(value) => PropertyValue::Bool(*value),
        Value::Null => PropertyValue::Null,
        Value::Array(items) => PropertyValue::List(items.iter().map(|item| item.as_str().unwrap().to_owned()).collect()),
        Value::Object(_) => panic!("object value"),
    }
}

fn outcome(result: Result<String, &'static str>) -> Value {
    match result {
        Ok(text) => serde_json::json!({ "ok": text }),
        Err(message) => serde_json::json!({ "error": message }),
    }
}

fn expected_outcome(case: &Value) -> Value {
    match (case.get("ok"), case.get("error")) {
        (Some(ok), _) => serde_json::json!({ "ok": ok }),
        (_, Some(error)) => serde_json::json!({ "error": error }),
        _ => panic!("no outcome"),
    }
}

/// The native result in the golden's shape.
fn actual(content: &str) -> Value {
    let mut out = serde_json::Map::new();
    match inspect_frontmatter(content) {
        Frontmatter::None => {
            out.insert("status".into(), "none".into());
        }
        Frontmatter::Invalid { message } => {
            out.insert("status".into(), "invalid".into());
            out.insert("message".into(), message.into());
        }
        Frontmatter::Valid { properties, yaml_start, yaml_end, body_start, eol, can_add } => {
            out.insert("status".into(), "valid".into());
            out.insert("bodyStart".into(), body_start.into());
            out.insert("yamlStart".into(), yaml_start.into());
            out.insert("yamlEnd".into(), yaml_end.into());
            out.insert("eol".into(), eol.into());
            out.insert("canAdd".into(), can_add.into());
            let list = properties
                .iter()
                .map(|p| {
                    let value = match &p.value {
                        PropertyValue::Text(text) => Value::from(text.clone()),
                        PropertyValue::Number(n) => serde_json::Number::from_f64(*n).map_or(Value::Null, Value::Number),
                        PropertyValue::Bool(b) => Value::from(*b),
                        PropertyValue::Null => Value::Null,
                        PropertyValue::List(items) => Value::from(items.clone()),
                    };
                    serde_json::json!({ "name": p.name, "kind": p.kind.name(), "value": value, "from": p.from, "to": p.to, "raw": p.raw })
                })
                .collect::<Vec<_>>();
            out.insert("properties".into(), list.into());
        }
    }
    Value::Object(out)
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w))),
        _ => a == b,
    }
}

#[test]
fn frontmatter_matches_the_typescript() {
    let path = std::env::var("FRONTMATTER_GOLDEN")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/frontmatter.json.zst").to_owned());
    let file = std::fs::File::open(&path).expect("golden frontmatter (run the generator)");
    let decoder = ruzstd::decoding::StreamingDecoder::new(file).expect("zstd golden");
    let cases: Vec<Value> = serde_json::from_reader(std::io::BufReader::new(decoder)).expect("golden JSON");
    let mut failures = Vec::new();
    let mut checks = 0;
    for case in &cases {
        let content = case["content"].as_str().unwrap();
        let mut expected = serde_json::Map::new();
        for key in ["status", "message", "bodyStart", "yamlStart", "yamlEnd", "eol", "canAdd", "properties"] {
            if let Some(v) = case.get(key) {
                expected.insert(key.into(), v.clone());
            }
        }
        let expected = Value::Object(expected);
        let got = actual(content);
        checks += 1;
        if !same(&expected, &got) {
            failures.push(format!("inspect {content:?}\n  expected {expected}\n  got      {got}"));
            continue;
        }
        for update in case.get("updates").and_then(Value::as_array).into_iter().flatten() {
            checks += 1;
            let name = update["name"].as_str().unwrap();
            let got = outcome(update_property(content, name, &value(&update["value"])));
            let expected = expected_outcome(update);
            if got != expected {
                failures.push(format!("update {content:?} {name} = {}\n  expected {expected}\n  got      {got}", update["value"]));
            }
        }
        for add in case.get("adds").and_then(Value::as_array).into_iter().flatten() {
            checks += 1;
            let name = add["name"].as_str().unwrap();
            let got = outcome(add_property(content, name, &value(&add["value"])));
            let expected = expected_outcome(add);
            if got != expected {
                failures.push(format!("add {content:?} {name:?}\n  expected {expected}\n  got      {got}"));
            }
        }
    }
    if !failures.is_empty() {
        let shown = failures.iter().take(25).cloned().collect::<Vec<_>>().join("\n");
        panic!("{} of {checks} checks differ from the TypeScript:\n{shown}", failures.len());
    }
    eprintln!("{checks} frontmatter checks match ({} documents)", cases.len());
}
