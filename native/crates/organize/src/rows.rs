//! The shared task format (docs/tasks-sync-contract.md), ported from
//! `src/tasks/sync/rows.ts`: rows Second Brain and Macklin Life exchange,
//! and the per-field merge both apply. Every field carries the time it last
//! changed, so edits to different fields on different devices both survive,
//! and merging in any order converges.
//!
//! Rows stay JSON objects (insertion-ordered, as JavaScript objects are):
//! the merge works field by field over whatever fields a row carries, as the
//! TypeScript does over plain objects, so fields this app doesn't know
//! survive a round trip.

use serde_json::{Map, Value};

pub type Row = Map<String, Value>;
pub type Table = Map<String, Value>;

pub const ENTITY_TYPES: [&str; 3] = ["task", "task_completion", "task_exception"];

pub fn completion_id(task: &str, day: &str) -> String {
    format!("completion:{task}:{day}")
}

pub fn exception_id(task: &str, day: &str) -> String {
    format!("exception:{task}:{day}")
}

const UNSTAMPED: [&str; 3] = ["id", "updated_at", "field_updated_at"];

fn unstamped(field: &str) -> bool {
    UNSTAMPED.contains(&field)
}

/// Values compare without regard to key order or number representation
/// (`same`): the hub stores rows as Postgres jsonb, which reorders keys, and
/// a number may come back as `2.0`.
pub fn same(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => same_value(a, b),
        _ => false,
    }
}

fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same_value(a, b)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same_value(v, w))),
        _ => a == b,
    }
}

fn text<'a>(row: &'a Row, key: &str) -> Option<&'a str> {
    row.get(key).and_then(Value::as_str)
}

fn stamps(row: &Row) -> Map<String, Value> {
    row.get("field_updated_at").and_then(Value::as_object).cloned().unwrap_or_default()
}

/// `stampOf`: a field's stamp, else the row's `updated_at`.
fn stamp_of(row: &Row, field: &str) -> String {
    row.get("field_updated_at")
        .and_then(Value::as_object)
        .and_then(|s| s.get(field))
        .and_then(Value::as_str)
        .or_else(|| text(row, "updated_at"))
        .unwrap_or_default()
        .to_owned()
}

fn latest(stamps: &Map<String, Value>, fallback: &str) -> String {
    stamps
        .values()
        .filter_map(Value::as_str)
        .fold(fallback.to_owned(), |max, stamp| if stamp > max.as_str() { stamp.to_owned() } else { max })
}

/// `mergeRow`: per field, the value changed last wins; on a tie the
/// incoming one. A row seen for the first time is taken as it is.
pub fn merge_row(stored: Option<&Row>, incoming: &Row) -> Row {
    let Some(stored) = stored else {
        let mut row = incoming.clone();
        row.insert("field_updated_at".into(), Value::Object(stamps(incoming)));
        return row;
    };
    let mut result = stored.clone();
    let mut merged = stamps(stored);
    let mut fields: Vec<&String> = stored.keys().filter(|f| !unstamped(f)).collect();
    for field in incoming.keys() {
        if !unstamped(field) && !fields.contains(&field) {
            fields.push(field);
        }
    }
    for field in fields {
        let mine = stamp_of(stored, field);
        let theirs = stamp_of(incoming, field);
        if !incoming.contains_key(field.as_str()) {
            merged.insert(field.clone(), Value::String(mine));
            continue;
        }
        if !stored.contains_key(field.as_str()) || theirs >= mine {
            result.insert(field.clone(), incoming[field.as_str()].clone());
            merged.insert(field.clone(), Value::String(theirs));
        } else {
            merged.insert(field.clone(), Value::String(mine));
        }
    }
    let a = text(stored, "updated_at").unwrap_or_default();
    let b = text(incoming, "updated_at").unwrap_or_default();
    let updated = latest(&merged, if a > b { a } else { b });
    result.insert("field_updated_at".into(), Value::Object(merged));
    result.insert("updated_at".into(), Value::String(updated));
    result
}

/// `stampRow`: a local change. The changed fields take `now` as their stamp;
/// the rest keep theirs. `next` holds the row's fields without stamps.
pub fn stamp_row(current: Option<&Row>, next: Row, now: &str) -> Row {
    let mut stamped = current.map(stamps).unwrap_or_default();
    for (field, value) in &next {
        if unstamped(field) {
            continue;
        }
        match current {
            Some(current) if same(current.get(field.as_str()), Some(value)) => {
                if !stamped.contains_key(field.as_str()) {
                    stamped.insert(field.clone(), Value::String(text(current, "updated_at").unwrap_or_default().to_owned()));
                }
            }
            _ => {
                stamped.insert(field.clone(), Value::String(now.to_owned()));
            }
        }
    }
    let fallback = current.and_then(|c| text(c, "updated_at")).unwrap_or(now).to_owned();
    let updated = latest(&stamped, &fallback);
    let mut row = next;
    row.shift_remove("updated_at");
    row.shift_remove("field_updated_at");
    row.insert("field_updated_at".into(), Value::Object(stamped));
    row.insert("updated_at".into(), Value::String(updated));
    row
}

/// `changedFields`: fields whose values differ (stamps aside).
pub fn changed_fields(a: Option<&Row>, b: &Row) -> Vec<String> {
    let Some(a) = a else { return b.keys().filter(|f| !unstamped(f)).cloned().collect() };
    let mut fields: Vec<String> = a.keys().cloned().collect();
    for key in b.keys() {
        if !fields.contains(key) {
            fields.push(key.clone());
        }
    }
    fields.into_iter().filter(|f| !unstamped(f) && !same(a.get(f.as_str()), b.get(f.as_str()))).collect()
}

/// `isLive`: present and not a tombstone.
pub fn is_live(row: Option<&Row>) -> bool {
    row.is_some_and(|row| row.get("deleted_at").is_some_and(Value::is_null))
}

/// A row from a table value (`Value::Object`).
pub fn row_of(value: &Value) -> Option<&Row> {
    value.as_object()
}

pub fn str_field<'a>(row: &'a Row, key: &str) -> Option<&'a str> {
    text(row, key)
}

/// Builds a row from `(key, value)` pairs, in order.
pub fn row(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Row {
    fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn task(fields: Value) -> Row {
        fields.as_object().unwrap().clone()
    }

    // tests/task-occurrences.test.ts › merges per field, in any order
    #[test]
    fn merges_per_field_in_any_order() {
        let fields = task(
            json!({ "id": "t", "title": "Run", "notes": null, "project": null, "section": null, "parent_id": null, "labels": [], "priority": 4, "date": "2026-10-05", "time": null, "duration": null,
            "recurrence": null, "starts_on": null, "ends_on": null, "completed_at": null, "position": 0, "created_at": "2026-10-01T00:00:00.000Z", "deleted_at": null }),
        );
        let base = stamp_row(None, fields, "2026-10-01T00:00:00.000Z");
        let with = |row: &Row, key: &str, value: Value| {
            let mut next = row.clone();
            next.insert(key.into(), value);
            next
        };
        let phone = stamp_row(Some(&base), with(&base, "time", json!("07:00")), "2026-10-02T00:00:00.000Z");
        let desk = stamp_row(Some(&base), with(&with(&base, "title", json!("Run 5k")), "time", json!("06:00")), "2026-10-03T00:00:00.000Z");
        let one = merge_row(Some(&merge_row(Some(&base), &phone)), &desk);
        let two = merge_row(Some(&merge_row(Some(&base), &desk)), &phone);
        assert!(same_value(&Value::Object(one.clone()), &Value::Object(two)));
        assert_eq!(
            (one["title"].as_str(), one["time"].as_str(), one["date"].as_str(), one["updated_at"].as_str()),
            (Some("Run 5k"), Some("06:00"), Some("2026-10-05"), Some("2026-10-03T00:00:00.000Z"))
        );
        let titled = stamp_row(Some(&base), with(&base, "title", json!("Run far")), "2026-10-04T00:00:00.000Z");
        let merged = merge_row(Some(&phone), &titled);
        assert_eq!((merged["title"].as_str(), merged["time"].as_str()), (Some("Run far"), Some("07:00")));
        assert!(same_value(&Value::Object(merge_row(Some(&one), &one)), &Value::Object(one.clone())));
    }

    #[test]
    fn compares_like_json() {
        assert!(same(Some(&json!({ "a": 1, "b": [1, 2] })), Some(&json!({ "b": [1.0, 2], "a": 1.0 }))));
        assert!(!same(None, Some(&Value::Null)));
        assert!(is_live(Some(&task(json!({ "deleted_at": null })))));
        assert!(!is_live(Some(&task(json!({ "deleted_at": "x" })))));
        assert!(!is_live(None));
    }
}
