//! What Learn keeps outside the notes for lessons shaped like courses
//! (`learn-course.json` in the support folder, per vault):
//!
//! - **When each lesson was last opened**, so opening one after 14 days or
//!   more away tells its tutor once (`returned`).
//! - **Disputes of an assignment's grades** (a test's dispute is kept in its
//!   note, `#### Disputed`): the learner's reason and the grade disputed, so
//!   the page says so until the tutor grades it again.

use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

pub const FILE: &str = "learn-course.json";

fn file() -> Option<PathBuf> {
    crate::vaults::support_dir().map(|dir| dir.join(FILE))
}

fn read_all() -> Map<String, Value> {
    file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn read_vault(vault: &Path) -> Map<String, Value> {
    match read_all().get(vault.to_string_lossy().as_ref()) {
        Some(Value::Object(map)) => map.clone(),
        _ => Map::new(),
    }
}

/// Changes the vault's entry under `key` with `change`.
fn update(vault: &Path, key: &str, change: impl FnOnce(&mut Map<String, Value>)) {
    let Some(file) = file() else { return };
    let mut all = read_all();
    let entry = all.entry(vault.to_string_lossy().into_owned()).or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(map) = entry else { return };
    let inner = map.entry(key.to_owned()).or_insert_with(|| Value::Object(Map::new()));
    if !inner.is_object() {
        *inner = Value::Object(Map::new());
    }
    if let Value::Object(inner) = inner {
        change(inner);
    }
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let temp = file.with_extension("json.tmp");
    if std::fs::write(&temp, serde_json::to_string_pretty(&Value::Object(all)).unwrap_or_default()).is_ok() {
        let _ = std::fs::rename(&temp, &file);
    }
}

/// When the lesson (its note's path) was last opened.
pub fn opened(vault: &Path, lesson: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    let millis = read_vault(vault).get("opened")?.get(lesson)?.as_i64()?;
    chrono::DateTime::from_timestamp_millis(millis)
}

pub fn set_opened(vault: &Path, lesson: &str, at: chrono::DateTime<chrono::Utc>) {
    update(vault, "opened", |map| {
        map.insert(lesson.to_owned(), Value::from(at.timestamp_millis()));
    });
}

/// A dispute of an assignment criterion's grade.
#[derive(Clone, Debug, PartialEq)]
pub struct Dispute {
    pub reason: String,
    /// The grade disputed, so a re-grade can be told apart.
    pub grade: f32,
    pub at: chrono::DateTime<chrono::Utc>,
}

/// The key a dispute is kept under: the note, its attempt and criterion.
pub fn dispute_key(note: &str, attempt: usize, criterion: usize) -> String {
    format!("{note}#attempt-{attempt}#criterion-{criterion}")
}

pub fn disputes(vault: &Path) -> std::collections::HashMap<String, Dispute> {
    let Some(Value::Object(map)) = read_vault(vault).get("disputes").cloned() else { return Default::default() };
    map.into_iter()
        .filter_map(|(key, value)| {
            let reason = value.get("reason")?.as_str()?.to_owned();
            let grade = value.get("grade")?.as_f64()? as f32;
            let at = chrono::DateTime::from_timestamp_millis(value.get("at")?.as_i64()?)?;
            Some((key, Dispute { reason, grade, at }))
        })
        .collect()
}

pub fn add_dispute(vault: &Path, key: &str, dispute: &Dispute) {
    update(vault, "disputes", |map| {
        map.insert(
            key.to_owned(),
            serde_json::json!({ "reason": dispute.reason, "grade": dispute.grade, "at": dispute.at.timestamp_millis() }),
        );
    });
}
