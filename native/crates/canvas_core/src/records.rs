//! JSON records as the text CRDT's record merge sees them
//! (`text_crdt::records`, docs/note-merging.md → Structured notes).
//!
//! A record's fields are its JSON flattened to paths (JSON Pointer
//! spelling, `/start/x`), so edits to different keys of a nested object
//! merge separately; arrays are one field each (a point list, a box), except
//! arrays named as sets (tags, folders), whose members are one field each,
//! so tags added on both sides are all kept. Values are JSON text.

use crate::json::{self, Map, Value};
use text_crdt::Record;

/// A field holding an object: its members follow as their own fields.
const OBJECT: &str = "{}";
/// A field holding a set: its members follow as `<path>/~2<member JSON>`.
const SET: &str = "[]";

/// The records of a list of JSON values: keyed by their string `id_key`
/// field where it is unique, else by their content (records this version
/// can't read have no reliable id).
pub fn records(values: &[Value], id_key: &str, sets: &[&str]) -> Vec<Record> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(values.len());
    for value in values {
        let id = value.get(id_key).and_then(Value::as_str).map(|id| format!("id:{id}"));
        let id = match id.filter(|id| !seen.contains(id)) {
            Some(id) => id,
            None => {
                let content = format!("json:{}", json::stringify(value));
                let mut id = content.clone();
                let mut n = 1;
                while seen.contains(&id) {
                    n += 1;
                    id = format!("{content}#{n}");
                }
                id
            }
        };
        seen.insert(id.clone());
        out.push(record(id, value, sets));
    }
    out
}

/// One value as a record named `id`.
pub fn record(id: String, value: &Value, sets: &[&str]) -> Record {
    let mut fields = Vec::new();
    flatten(String::new(), value, sets, &mut fields);
    Record { id, fields }
}

fn escape(segment: &str) -> String {
    segment.replace('~', "~0").replace('/', "~1")
}

fn unescape(segment: &str) -> String {
    segment.replace("~1", "/").replace("~0", "~")
}

fn flatten(path: String, value: &Value, sets: &[&str], out: &mut Vec<(String, String)>) {
    match value {
        Value::Object(map) => {
            if !path.is_empty() {
                out.push((path.clone(), OBJECT.into()));
            }
            for (key, member) in map.iter() {
                flatten(format!("{path}/{}", escape(key)), member, sets, out);
            }
        }
        Value::Array(items) if sets.contains(&path.as_str()) => {
            out.push((path.clone(), SET.into()));
            for item in items {
                let field = format!("{path}/~2{}", escape(&json::stringify(item)));
                if !out.iter().any(|(name, _)| *name == field) {
                    out.push((field, "1".into()));
                }
            }
        }
        _ => out.push((path, json::stringify(value))),
    }
}

/// A record's JSON again. Where merged fields disagree about shape (a value
/// at a path that another field treats as an object), the value wins.
pub fn value(record: &Record) -> Value {
    let mut root = Node::Object(Vec::new());
    for (path, text) in &record.fields {
        if path.is_empty() {
            if let Ok(value) = json::parse(text) {
                return value;
            }
            continue;
        }
        let segments: Vec<&str> = path.split('/').skip(1).collect();
        root.put(&segments, text);
    }
    root.into_value()
}

enum Node {
    Leaf(Value),
    Object(Vec<(String, Node)>),
    Set(Vec<Value>),
}

impl Node {
    fn put(&mut self, segments: &[&str], text: &str) {
        let Some((first, rest)) = segments.split_first() else { return };
        match self {
            Node::Set(members) => {
                if rest.is_empty()
                    && let Some(member) = first.strip_prefix("~2")
                    && let Ok(value) = json::parse(&unescape(member))
                {
                    members.push(value);
                }
            }
            Node::Object(members) => {
                let key = unescape(first);
                let at = match members.iter().position(|(k, _)| *k == key) {
                    Some(at) => at,
                    None => {
                        // A missing parent: a set when its members name one.
                        let node = if rest.is_empty() {
                            match text {
                                OBJECT => Node::Object(Vec::new()),
                                SET => Node::Set(Vec::new()),
                                _ => match json::parse(text) {
                                    Ok(value) => Node::Leaf(value),
                                    Err(_) => return,
                                },
                            }
                        } else if rest[0].starts_with("~2") {
                            Node::Set(Vec::new())
                        } else {
                            Node::Object(Vec::new())
                        };
                        members.push((key, node));
                        if rest.is_empty() {
                            return;
                        }
                        members.len() - 1
                    }
                };
                let node = &mut members[at].1;
                if rest.is_empty() {
                    // A plain value wins over members other fields gave this path.
                    if text != OBJECT
                        && text != SET
                        && let Ok(value) = json::parse(text)
                    {
                        *node = Node::Leaf(value);
                    }
                    return;
                }
                node.put(rest, text);
            }
            Node::Leaf(_) => {}
        }
    }

    fn into_value(self) -> Value {
        match self {
            Node::Leaf(value) => value,
            Node::Set(members) => Value::Array(members),
            Node::Object(members) => {
                let mut map = Map::new();
                for (key, node) in members {
                    map.insert(key, node.into_value());
                }
                Value::Object(map)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_round_trip_and_nested_keys_merge_separately() {
        let text = r#"{"id":"a","x":1,"start":{"id":"b","x":0.5},"points":[1,2,3],"tags":["p","q"],"empty":{},"none":[]}"#;
        let value = json::parse(text).unwrap();
        let record = record("a".into(), &value, &["/tags"]);
        assert_eq!(json::stringify(&super::value(&record)), text);
        // Different nested keys and set members changed on each side all merge.
        let base = records(&[value.clone()], "id", &["/tags"]);
        let ours = records(
            &[json::parse(r#"{"id":"a","x":1,"start":{"id":"b","x":0.9},"points":[1,2,3],"tags":["p","q","r"],"empty":{},"none":[]}"#)
                .unwrap()],
            "id",
            &["/tags"],
        );
        let theirs = records(
            &[json::parse(r#"{"id":"a","x":1,"start":{"id":"c","x":0.5},"points":[1,2,3],"tags":["q","s"],"empty":{},"none":[]}"#)
                .unwrap()],
            "id",
            &["/tags"],
        );
        let merged = text_crdt::merge_records(&base, &ours, &theirs);
        assert_eq!(
            json::stringify(&super::value(&merged[0])),
            r#"{"id":"a","x":1,"start":{"id":"c","x":0.9},"points":[1,2,3],"tags":["q","r","s"],"empty":{},"none":[]}"#
        );
    }

    #[test]
    fn records_without_a_unique_id_are_keyed_by_content() {
        let values: Vec<Value> =
            ["{\"id\":\"a\"}", "{\"id\":\"a\",\"x\":1}", "[1]", "[1]"].iter().map(|t| json::parse(t).unwrap()).collect();
        let ids: Vec<String> = records(&values, "id", &[]).into_iter().map(|r| r.id).collect();
        assert_eq!(ids, ["id:a", "json:{\"id\":\"a\",\"x\":1}", "json:[1]", "json:[1]#2"]);
        assert_eq!(json::stringify(&value(&records(&values, "id", &[])[2])), "[1]");
    }
}
