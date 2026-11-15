//! What happened to each occurrence of a task, kept beside the task notes
//! rather than in them (`src/tasks/ledger.ts`): the completion ledger, and
//! per-occurrence exceptions (skipped, moved or retimed). Rows use the shared
//! sync format ([`crate::rows`]), so they sync to Macklin Life as they are.
//! One file per vault in app data, with the sync journal.

use crate::rows::{Row, Table, completion_id, exception_id, is_live, stamp_row, str_field};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

/// A change sent but not yet acknowledged.
#[derive(Clone, Debug, PartialEq)]
pub struct Outgoing {
    pub sequence: i64,
    pub entity_type: String,
    pub entity_id: String,
    /// `upsert` or `delete`.
    pub operation: String,
    pub payload: Value,
    pub created_at: String,
}

impl Outgoing {
    pub fn to_json(&self) -> Value {
        json!({ "sequence": self.sequence, "entityType": self.entity_type, "entityId": self.entity_id, "operation": self.operation, "payload": self.payload, "createdAt": self.created_at })
    }

    pub fn from_json(value: &Value) -> Option<Outgoing> {
        let object = value.as_object()?;
        Some(Outgoing {
            sequence: object.get("sequence")?.as_f64()? as i64,
            entity_type: object.get("entityType")?.as_str()?.to_owned(),
            entity_id: object.get("entityId")?.as_str()?.to_owned(),
            operation: object.get("operation")?.as_str()?.to_owned(),
            payload: object.get("payload").cloned().unwrap_or(Value::Null),
            created_at: object.get("createdAt").and_then(Value::as_str).unwrap_or_default().to_owned(),
        })
    }
}

/// The base of the three-way merge: each row as both sides last agreed on it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Base {
    pub task: Table,
    pub task_completion: Table,
    pub task_exception: Table,
}

impl Base {
    pub fn table(&self, kind: &str) -> &Table {
        match kind {
            "task" => &self.task,
            "task_completion" => &self.task_completion,
            _ => &self.task_exception,
        }
    }

    pub fn table_mut(&mut self, kind: &str) -> &mut Table {
        match kind {
            "task" => &mut self.task,
            "task_completion" => &mut self.task_completion,
            _ => &mut self.task_exception,
        }
    }
}

/// `SyncJournal`.
#[derive(Clone, Debug, PartialEq)]
pub struct Journal {
    /// This device, to the hub.
    pub client_id: String,
    /// The last change sequence used; pushes count up from it.
    pub sequence: i64,
    /// The hub's change log position pulled so far.
    pub cursor: Option<String>,
    pub base: Base,
    pub outbox: Vec<Outgoing>,
    pub last_sync: Option<f64>,
    pub last_error: Option<String>,
}

impl Default for Journal {
    fn default() -> Self {
        Journal {
            client_id: uuid(),
            sequence: 0,
            cursor: None,
            base: Base::default(),
            outbox: Vec::new(),
            last_sync: None,
            last_error: None,
        }
    }
}

/// `crypto.randomUUID()`.
pub fn uuid() -> String {
    let mut b = [0u8; 16];
    let _ = getrandom::fill(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// `TaskData`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TaskData {
    pub completions: Table,
    pub exceptions: Table,
    /// Rows from the hub for tasks not (yet) in a note, and fields notes
    /// can't hold, by task id.
    pub tasks: Table,
    pub sync: Journal,
}

fn rows_of(input: Option<&Value>, valid: impl Fn(&Row) -> bool) -> Table {
    let mut result = Map::new();
    if let Some(Value::Object(input)) = input {
        for (key, row) in input {
            if let Value::Object(fields) = row
                && fields.get("id").is_some_and(Value::is_string)
                && valid(fields)
            {
                result.insert(key.clone(), row.clone());
            }
        }
    }
    result
}

fn occurrence_row(row: &Row) -> bool {
    row.get("task_id").is_some_and(Value::is_string) && row.get("occurrence_date").is_some_and(Value::is_string)
}

impl TaskData {
    /// `decodeTaskData`: stored data, dropping anything malformed.
    pub fn decode(value: &Value) -> TaskData {
        let mut data = TaskData::default();
        let Some(record) = value.as_object() else { return data };
        data.completions = rows_of(record.get("completions"), occurrence_row);
        data.exceptions =
            rows_of(record.get("exceptions"), |row| occurrence_row(row) && matches!(str_field(row, "kind"), Some("skip" | "change")));
        data.tasks = rows_of(record.get("tasks"), |row| row.get("title").is_some_and(Value::is_string));
        if let Some(sync) = record.get("sync").and_then(Value::as_object)
            && let Some(client) = sync.get("clientId").and_then(Value::as_str)
        {
            let base = sync.get("base").and_then(Value::as_object);
            data.sync = Journal {
                client_id: client.to_owned(),
                sequence: sync.get("sequence").and_then(Value::as_f64).unwrap_or(0.) as i64,
                cursor: sync.get("cursor").and_then(Value::as_str).map(str::to_owned),
                base: Base {
                    task: rows_of(base.and_then(|b| b.get("task")), |_| true),
                    task_completion: rows_of(base.and_then(|b| b.get("task_completion")), occurrence_row),
                    task_exception: rows_of(base.and_then(|b| b.get("task_exception")), occurrence_row),
                },
                outbox: sync
                    .get("outbox")
                    .and_then(Value::as_array)
                    .map(|items| items.iter().filter_map(Outgoing::from_json).collect())
                    .unwrap_or_default(),
                last_sync: sync.get("lastSync").and_then(Value::as_f64),
                last_error: sync.get("lastError").and_then(Value::as_str).map(str::to_owned),
            };
        }
        data
    }

    pub fn parse(text: &str) -> TaskData {
        serde_json::from_str::<Value>(text).map(|value| TaskData::decode(&value)).unwrap_or_default()
    }

    pub fn to_json(&self) -> Value {
        let mut sync = json!({
            "clientId": self.sync.client_id,
            "sequence": self.sync.sequence,
            "cursor": self.sync.cursor,
            "base": { "task": self.sync.base.task, "task_completion": self.sync.base.task_completion, "task_exception": self.sync.base.task_exception },
            "outbox": self.sync.outbox.iter().map(Outgoing::to_json).collect::<Vec<_>>(),
        });
        if let Some(last) = self.sync.last_sync {
            sync["lastSync"] = json!(last);
        }
        if let Some(error) = &self.sync.last_error {
            sync["lastError"] = json!(error);
        }
        json!({ "version": 1, "completions": self.completions, "exceptions": self.exceptions, "tasks": self.tasks, "sync": sync })
    }

    pub fn to_text(&self) -> String {
        serde_json::to_string(&self.to_json()).unwrap_or_default()
    }

    /// Rows of another copy of the ledger (the Electron app's, read only)
    /// merged into this one with the contract's rule, which converges in any
    /// order. The sync journal stays this app's own.
    pub fn absorb(&mut self, other: &TaskData) -> bool {
        let mut changed = false;
        for (mine, theirs) in
            [(&mut self.completions, &other.completions), (&mut self.exceptions, &other.exceptions), (&mut self.tasks, &other.tasks)]
        {
            for (id, row) in theirs {
                let Some(incoming) = row.as_object() else { continue };
                let merged = crate::rows::merge_row(mine.get(id).and_then(Value::as_object), incoming);
                if mine.get(id).and_then(Value::as_object) != Some(&merged) {
                    mine.insert(id.clone(), Value::Object(merged));
                    changed = true;
                }
            }
        }
        changed
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExceptionKind {
    Skip,
    Change,
}

/// A live exception, as lists and the calendar read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exception {
    pub kind: ExceptionKind,
    pub date: Option<String>,
    pub time: Option<String>,
    pub duration: Option<u32>,
}

/// One task's recorded occurrence days.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recorded {
    pub completions: Vec<String>,
    pub exceptions: Vec<String>,
}

/// `LedgerView`: looking up one task's occurrences quickly.
pub trait Ledger {
    fn is_done(&self, task: &str, day: &str) -> bool;
    fn exception(&self, task: &str, day: &str) -> Option<Exception>;
    /// The task's live completions' and exceptions' occurrence days.
    fn recorded(&self, task: &str) -> Recorded;
}

/// `ledgerView(data)`, built once per revision of the data.
#[derive(Clone, Debug, Default)]
pub struct LedgerIndex {
    done: HashMap<String, Vec<String>>,
    exceptions: HashMap<String, Vec<(String, Exception)>>,
}

fn exception_of(row: &Row) -> Option<Exception> {
    let kind = match str_field(row, "kind")? {
        "skip" => ExceptionKind::Skip,
        "change" => ExceptionKind::Change,
        _ => return None,
    };
    Some(Exception {
        kind,
        date: str_field(row, "date").map(str::to_owned),
        time: str_field(row, "time").map(str::to_owned),
        duration: row.get("duration").and_then(Value::as_f64).map(|d| d as u32),
    })
}

impl LedgerIndex {
    pub fn new(data: &TaskData) -> LedgerIndex {
        let mut index = LedgerIndex::default();
        for row in data.completions.values().filter_map(Value::as_object) {
            if is_live(Some(row))
                && let (Some(task), Some(day)) = (str_field(row, "task_id"), str_field(row, "occurrence_date"))
                && row.get("id").and_then(Value::as_str) == Some(completion_id(task, day).as_str())
            {
                index.done.entry(task.to_owned()).or_default().push(day.to_owned());
            }
        }
        for row in data.exceptions.values().filter_map(Value::as_object) {
            if is_live(Some(row))
                && let (Some(task), Some(day)) = (str_field(row, "task_id"), str_field(row, "occurrence_date"))
                && row.get("id").and_then(Value::as_str) == Some(exception_id(task, day).as_str())
                && let Some(exception) = exception_of(row)
            {
                index.exceptions.entry(task.to_owned()).or_default().push((day.to_owned(), exception));
            }
        }
        index
    }
}

impl Ledger for LedgerIndex {
    fn is_done(&self, task: &str, day: &str) -> bool {
        self.done.get(task).is_some_and(|days| days.iter().any(|d| d == day))
    }

    fn exception(&self, task: &str, day: &str) -> Option<Exception> {
        self.exceptions.get(task)?.iter().find(|(d, _)| d == day).map(|(_, e)| e.clone())
    }

    fn recorded(&self, task: &str) -> Recorded {
        Recorded {
            completions: self.done.get(task).cloned().unwrap_or_default(),
            exceptions: self.exceptions.get(task).map(|list| list.iter().map(|(d, _)| d.clone()).collect()).unwrap_or_default(),
        }
    }
}

/// The empty ledger.
pub struct NoLedger;

impl Ledger for NoLedger {
    fn is_done(&self, _: &str, _: &str) -> bool {
        false
    }
    fn exception(&self, _: &str, _: &str) -> Option<Exception> {
        None
    }
    fn recorded(&self, _: &str) -> Recorded {
        Recorded::default()
    }
}

fn get<'a>(table: &'a Table, id: &str) -> Option<&'a Row> {
    table.get(id).and_then(Value::as_object)
}

fn with_deleted(row: &Row, at: &str) -> Row {
    let mut next = row.clone();
    next.insert("deleted_at".into(), Value::String(at.to_owned()));
    next.shift_remove("updated_at");
    next.shift_remove("field_updated_at");
    next
}

/// `withCompletion`: records an occurrence as done (or revives a withdrawn record).
pub fn with_completion(data: &TaskData, task: &str, day: &str, at: &str) -> TaskData {
    let id = completion_id(task, day);
    let current = get(&data.completions, &id);
    if is_live(current) {
        return data.clone();
    }
    let next = crate::rows::row([
        ("id", json!(id)),
        ("task_id", json!(task)),
        ("occurrence_date", json!(day)),
        ("completed_at", json!(at)),
        ("deleted_at", Value::Null),
    ]);
    let row = stamp_row(current, next, at);
    let mut out = data.clone();
    out.completions.insert(id, Value::Object(row));
    out
}

/// `withoutCompletion`: withdraws an occurrence's completion; the row stays
/// as a tombstone, so the withdrawal syncs.
pub fn without_completion(data: &TaskData, task: &str, day: &str, at: &str) -> TaskData {
    let id = completion_id(task, day);
    let Some(current) = get(&data.completions, &id).filter(|r| is_live(Some(r))) else { return data.clone() };
    let row = stamp_row(Some(current), with_deleted(current, at), at);
    let mut out = data.clone();
    out.completions.insert(id, Value::Object(row));
    out
}

/// An occurrence change: skip it, or move or retime it (`OccurrenceChange`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Skip,
    Move { date: Option<String>, time: Option<String>, duration: Option<u32> },
}

/// `withException`: skips one occurrence, or moves or retimes it; `None`
/// restores it to the rule.
pub fn with_exception(data: &TaskData, task: &str, day: &str, change: Option<Change>, at: &str) -> TaskData {
    let id = exception_id(task, day);
    let current = get(&data.exceptions, &id);
    let mut out = data.clone();
    let Some(change) = change else {
        let Some(current) = current.filter(|r| is_live(Some(r))) else { return out };
        let row = stamp_row(Some(current), with_deleted(current, at), at);
        out.exceptions.insert(id, Value::Object(row));
        return out;
    };
    let (kind, date, time, duration) = match change {
        Change::Skip => ("skip", Value::Null, Value::Null, Value::Null),
        Change::Move { date, time, duration } => (
            "change",
            date.map_or(Value::Null, Value::String),
            time.map_or(Value::Null, Value::String),
            duration.map_or(Value::Null, |d| json!(d)),
        ),
    };
    let next = crate::rows::row([
        ("id", json!(id)),
        ("task_id", json!(task)),
        ("occurrence_date", json!(day)),
        ("kind", json!(kind)),
        ("date", date),
        ("time", time),
        ("duration", duration),
        ("deleted_at", Value::Null),
    ]);
    let live = current.filter(|r| is_live(Some(r)));
    out.exceptions.insert(id, Value::Object(stamp_row(live, next, at)));
    out
}

/// `withoutExceptionsOn` (Reset day to routine): withdraws every exception
/// falling on the day, its own occurrences and those moved onto it.
pub fn without_exceptions_on(data: &TaskData, day: &str, at: &str) -> TaskData {
    let mut next = data.clone();
    for row in data.exceptions.values().filter_map(Value::as_object) {
        if is_live(Some(row)) && (str_field(row, "occurrence_date") == Some(day) || str_field(row, "date") == Some(day)) {
            let (Some(task), Some(occurrence)) = (str_field(row, "task_id"), str_field(row, "occurrence_date")) else { continue };
            next = with_exception(&next, task, occurrence, None, at);
        }
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/task-occurrences.test.ts › ledger and sync rows
    #[test]
    fn records_withdraws_and_revives_completions() {
        let data = with_completion(&TaskData::default(), "a", "2026-10-05", "2026-10-05T08:00:00.000Z");
        let index = LedgerIndex::new(&data);
        assert!(index.is_done("a", "2026-10-05"));
        assert_eq!(data.completions["completion:a:2026-10-05"]["completed_at"], "2026-10-05T08:00:00.000Z");
        let data = without_completion(&data, "a", "2026-10-05", "2026-10-05T09:00:00.000Z");
        assert!(!LedgerIndex::new(&data).is_done("a", "2026-10-05"));
        let row = &data.completions["completion:a:2026-10-05"];
        assert_eq!(
            (row["deleted_at"].as_str(), row["field_updated_at"]["deleted_at"].as_str()),
            (Some("2026-10-05T09:00:00.000Z"), Some("2026-10-05T09:00:00.000Z"))
        );
        let data = with_completion(&data, "a", "2026-10-05", "2026-10-05T10:00:00.000Z");
        let row = &data.completions["completion:a:2026-10-05"];
        assert_eq!((row["deleted_at"].clone(), row["completed_at"].as_str()), (Value::Null, Some("2026-10-05T10:00:00.000Z")));
    }

    #[test]
    fn resets_a_day_to_routine() {
        let at = "2026-10-05T00:00:00.000Z";
        let data = with_exception(&TaskData::default(), "a", "2026-10-05", Some(Change::Skip), at);
        let data = with_exception(
            &data,
            "b",
            "2026-10-04",
            Some(Change::Move { date: Some("2026-10-05".into()), time: None, duration: None }),
            at,
        );
        let data = with_exception(&data, "c", "2026-10-06", Some(Change::Skip), at);
        let reset = LedgerIndex::new(&without_exceptions_on(&data, "2026-10-05", "2026-10-05T01:00:00.000Z"));
        assert_eq!(reset.exception("a", "2026-10-05"), None);
        assert_eq!(reset.exception("b", "2026-10-04"), None);
        assert_eq!(reset.exception("c", "2026-10-06").map(|e| e.kind), Some(ExceptionKind::Skip));
    }

    #[test]
    fn round_trips_the_stored_format() {
        let data = with_completion(&TaskData::default(), "a", "2026-10-05", "2026-10-05T08:00:00.000Z");
        let again = TaskData::parse(&data.to_text());
        assert_eq!(again, data);
        assert_eq!(TaskData::parse("not json").completions.len(), 0);
        let mut other = TaskData::default();
        assert!(other.absorb(&data));
        assert!(!other.absorb(&data));
        assert!(LedgerIndex::new(&other).is_done("a", "2026-10-05"));
    }
}
