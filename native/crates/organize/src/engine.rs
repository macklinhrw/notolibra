//! Syncing tasks with a hub (Macklin Life's server), ported from
//! `src/tasks/sync/engine.ts`. Notes stay the truth for every field they
//! show. Local edits are noticed as the notes change and stamped then
//! ([`observe_local`]); a sync merges them field by field with what the hub
//! sent since last time ([`plan_sync`]), writes the hub's winning fields
//! into the notes ([`line_patch`], [`new_task_of`]), and sends back what the
//! hub doesn't have yet.

use crate::document::TaskEntry;
use crate::index::{TaskIndex, project_name};
use crate::ledger::{Base, Outgoing, TaskData};
use crate::rows::{Row, Table, changed_fields, is_live, merge_row, same, stamp_row, str_field};
use crate::task::{NewTask, Priority, TaskPatch, labels_in};
use note_model::js_date::Zone;
use note_model::recurrence::{Recurrence, Unit, format_recurrence, parse_recurrence};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::OnceLock;

/// A change in the hub's log.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub sequence: i64,
    pub entity_type: String,
    pub entity_id: String,
    pub operation: String,
    pub payload: Map<String, Value>,
    pub created_at: String,
}

impl Change {
    pub fn from_json(value: &Value) -> Option<Change> {
        let object = value.as_object()?;
        Some(Change {
            sequence: object.get("sequence").and_then(Value::as_f64).unwrap_or(0.) as i64,
            entity_type: object.get("entityType")?.as_str()?.to_owned(),
            entity_id: object.get("entityId")?.as_str()?.to_owned(),
            operation: object.get("operation").and_then(Value::as_str).unwrap_or("upsert").to_owned(),
            payload: object.get("payload").and_then(Value::as_object).cloned().unwrap_or_default(),
            created_at: object.get("createdAt").and_then(Value::as_str).unwrap_or_default().to_owned(),
        })
    }
}

/// `wireChange`: a rule's missing weekdays are an empty list (rows from
/// before 2026-10-03 held null, which the hub rejects).
pub fn wire_change(change: &Outgoing) -> Value {
    let mut value = change.to_json();
    if let Some(rule) = value.get_mut("payload").and_then(|p| p.get_mut("recurrence")).and_then(Value::as_object_mut)
        && !rule.get("weekdays").is_some_and(Value::is_array)
    {
        rule.insert("weekdays".into(), json!([]));
    }
    value
}

const SYNCED: [&str; 3] = ["task", "task_completion", "task_exception"];

fn same_stamps(a: &Row, b: &Row) -> bool {
    let stamps = |row: &Row| row.get("field_updated_at").and_then(Value::as_object).cloned().unwrap_or_default();
    let (x, y) = (stamps(a), stamps(b));
    x.keys().chain(y.keys()).all(|key| x.get(key) == y.get(key))
}

/// `splitTitle`: a trailing run of tags is the task's labels.
pub fn split_title(title: &str) -> (String, Vec<String>) {
    static R: OnceLock<Regex> = OnceLock::new();
    let trailing = R.get_or_init(|| Regex::new(r"(?:\s+#[\p{L}\p{N}_\-/]*[\p{L}_\-/][\p{L}\p{N}_\-/]*)+\s*$").unwrap()).find(title);
    let head = trailing.map_or(title, |m| title[..m.start()].trim());
    (if head.is_empty() { title.to_owned() } else { head.to_owned() }, labels_in(title))
}

/// `joinTitle`: labels not already in the title become trailing tags.
pub fn join_title(title: &str, labels: &[String]) -> String {
    let present: Vec<String> = labels_in(title).iter().map(|l| l.to_lowercase()).collect();
    let mut out = vec![title.trim().to_owned()];
    for label in labels {
        if !present.contains(&label.to_lowercase()) {
            out.push(format!("#{}", label.split_whitespace().collect::<Vec<_>>().join("-")));
        }
    }
    out.join(" ")
}

fn same_labels(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && a.iter().all(|l| b.iter().any(|o| o.to_lowercase() == l.to_lowercase()))
}

fn unit_name(unit: Unit) -> &'static str {
    match unit {
        Unit::Day => "day",
        Unit::Week => "week",
        Unit::Month => "month",
        Unit::Year => "year",
    }
}

/// `ruleRow`: weekdays are always a list.
pub fn rule_row(rule: &Recurrence) -> Value {
    let weekdays: Vec<u8> = if rule.unit == Unit::Week { rule.weekdays.clone().unwrap_or_default() } else { Vec::new() };
    let month_day =
        if rule.unit == Unit::Month { rule.month_day.filter(|d| *d != 0).map_or(Value::Null, |d| json!(d)) } else { Value::Null };
    json!({ "interval": rule.interval, "unit": unit_name(rule.unit), "weekdays": weekdays, "month_day": month_day, "from_completion": rule.from_completion })
}

/// `ruleText`.
pub fn rule_text(row: &Value, ends_on: Option<&str>) -> Option<String> {
    let unit = match row.get("unit")?.as_str()? {
        "day" => Unit::Day,
        "week" => Unit::Week,
        "month" => Unit::Month,
        "year" => Unit::Year,
        _ => return None,
    };
    let weekdays: Vec<u8> = row
        .get("weekdays")
        .and_then(Value::as_array)
        .map(|w| w.iter().filter_map(Value::as_u64).map(|d| d as u8).collect())
        .unwrap_or_default();
    Some(format_recurrence(&Recurrence {
        interval: row.get("interval").and_then(Value::as_f64).unwrap_or(1.).max(1.) as u32,
        unit,
        weekdays: if weekdays.is_empty() { None } else { Some(weekdays) },
        month_day: row.get("month_day").and_then(Value::as_i64).map(|d| d as i32),
        from_completion: row.get("from_completion").and_then(Value::as_bool).unwrap_or(false),
        until: ends_on.map(str::to_owned),
    }))
}

/// `projectOf`: a note's path as a project name; `None` for the inbox.
pub fn project_of(index: &TaskIndex, path: &str) -> Option<String> {
    if path == index.inbox {
        return None;
    }
    let rest = path.strip_prefix(&format!("{}/", index.folder)).unwrap_or(path);
    Some(rest.strip_suffix(".md").or_else(|| rest.strip_suffix(".MD")).unwrap_or(rest).to_owned())
}

/// `pathOf`.
pub fn path_of(index: &TaskIndex, project: Option<&str>) -> String {
    match project {
        Some(project) if !project.is_empty() => format!("{}/{project}.md", index.folder),
        _ => index.inbox.clone(),
    }
}

fn noon_of(day: &str, zone: Zone) -> String {
    crate::time::local_time(day, "12:00", zone).map(crate::time::iso).unwrap_or_default()
}

fn local_day_of(iso: &str, zone: Zone) -> String {
    crate::time::parse_iso(iso).map(|ms| crate::time::local_day(ms, zone)).unwrap_or_default()
}

fn opt(value: Option<&str>) -> Value {
    value.map_or(Value::Null, |v| json!(v))
}

/// `taskFields`: a task line as a row's fields, keeping what notes don't
/// hold (start date, position, creation) from before.
pub fn task_fields(task: &TaskEntry, index: &TaskIndex, previous: Option<&Row>, now: &str, recorded_at: Option<&str>, zone: Zone) -> Row {
    let (title, labels) = split_title(&task.title);
    let parent = task.parent.and_then(|line| index.notes.get(&task.path)?.tasks.iter().find(|t| t.line == line)?.id.clone());
    let done = task.completed.then(|| task.done.clone().unwrap_or_else(|| now[..10.min(now.len())].to_owned()));
    let completed_at = match &done {
        None => Value::Null,
        Some(done) => {
            let earlier = previous.and_then(|p| str_field(p, "completed_at")).filter(|at| local_day_of(at, zone) == *done);
            json!(earlier.map(str::to_owned).or_else(|| recorded_at.map(str::to_owned)).unwrap_or_else(|| noon_of(done, zone)))
        }
    };
    let previous_labels: Option<Vec<String>> = previous
        .and_then(|p| p.get("labels"))
        .and_then(Value::as_array)
        .map(|l| l.iter().filter_map(Value::as_str).map(str::to_owned).collect());
    let labels = match previous_labels {
        Some(previous) if same_labels(&previous, &labels) => previous,
        _ => labels,
    };
    let recurrence = match (&task.recurrence, &task.rule) {
        (Some(_), Some(rule)) => rule_row(rule),
        // A rule notes can't read is left as the hub has it.
        (Some(_), None) => previous.and_then(|p| p.get("recurrence")).cloned().unwrap_or(Value::Null),
        _ => Value::Null,
    };
    let ends_on = match (&task.rule, &task.recurrence) {
        (Some(rule), _) => opt(rule.until.as_deref()),
        (None, Some(_)) => previous.and_then(|p| p.get("ends_on")).cloned().unwrap_or(Value::Null),
        _ => Value::Null,
    };
    let keep = |key: &str, fallback: Value| previous.and_then(|p| p.get(key)).cloned().filter(|v| !v.is_null()).unwrap_or(fallback);
    let title: String = title.chars().take(500).collect();
    crate::rows::row([
        ("id", json!(task.id.clone().unwrap_or_default())),
        ("title", json!(title)),
        ("notes", if task.description.trim().is_empty() { Value::Null } else { json!(task.description.trim()) }),
        ("project", opt(project_of(index, &task.path).as_deref())),
        ("section", opt(task.section.as_deref())),
        ("parent_id", opt(parent.as_deref())),
        ("labels", json!(labels)),
        ("priority", json!(task.priority)),
        ("date", opt(task.date.as_deref())),
        ("time", opt(task.time.as_deref())),
        ("duration", task.duration.map_or(Value::Null, |d| json!(d))),
        ("recurrence", recurrence),
        ("starts_on", previous.and_then(|p| p.get("starts_on")).cloned().unwrap_or(Value::Null)),
        ("ends_on", ends_on),
        ("completed_at", completed_at),
        ("position", keep("position", json!(task.line))),
        ("created_at", keep("created_at", json!(now))),
        ("deleted_at", Value::Null),
    ])
}

/// `observeLocal`: notices edits made in the notes since last time,
/// stamping just the fields that changed; a task whose line is gone is
/// deleted. Returns `None` when nothing changed.
pub fn observe_local(data: &TaskData, index: &TaskIndex, now: &str, zone: Zone) -> Option<TaskData> {
    if !index.ready {
        return None;
    }
    let mut tasks: Option<Table> = None;
    let mut seen = std::collections::HashSet::new();
    let mut recorded: HashMap<String, String> = HashMap::new();
    for row in data.completions.values().filter_map(Value::as_object) {
        if is_live(Some(row))
            && let (Some(task), Some(at)) = (str_field(row, "task_id"), str_field(row, "completed_at"))
        {
            recorded.insert(task.to_owned(), at.to_owned());
        }
    }
    for task in &index.tasks {
        let Some(id) = &task.id else { continue };
        if !seen.insert(id.clone()) {
            continue;
        }
        let previous = data.tasks.get(id).or_else(|| data.sync.base.task.get(id)).and_then(Value::as_object);
        let fields = task_fields(task, index, previous, now, recorded.get(id).map(String::as_str), zone);
        if let Some(previous) = previous
            && is_live(Some(previous))
            && changed_fields(Some(previous), &fields).is_empty()
        {
            continue;
        }
        let table = tasks.get_or_insert_with(|| data.tasks.clone());
        table.insert(id.clone(), Value::Object(stamp_row(previous, fields, now)));
    }
    for (id, row) in &data.tasks {
        let Some(row) = row.as_object() else { continue };
        if !seen.contains(id) && is_live(Some(row)) {
            let mut next = row.clone();
            next.insert("deleted_at".into(), json!(now));
            next.shift_remove("updated_at");
            next.shift_remove("field_updated_at");
            let table = tasks.get_or_insert_with(|| data.tasks.clone());
            table.insert(id.clone(), Value::Object(stamp_row(Some(row), next, now)));
        }
    }
    tasks.map(|tasks| TaskData { tasks, ..data.clone() })
}

pub struct SyncPlan {
    /// The data once the sync is done, the outbox holding what to send.
    pub data: TaskData,
    /// Rows whose notes must change to match.
    pub write: Vec<Row>,
}

/// `planSync`: merges what the hub sent with local rows, queueing local
/// rows that differ from the hub's version.
pub fn plan_sync(data: &TaskData, pulled: &[Change], cursor: &str, now: &str) -> SyncPlan {
    let mut theirs = Base::default();
    for change in pulled {
        if !SYNCED.contains(&change.entity_type.as_str()) {
            continue;
        }
        let mut payload = change.payload.clone();
        let deleted = if change.operation == "delete" {
            payload.get("deleted_at").filter(|v| !v.is_null()).cloned().unwrap_or_else(|| json!(change.created_at))
        } else {
            payload.get("deleted_at").cloned().unwrap_or(Value::Null)
        };
        payload.insert("deleted_at".into(), deleted);
        if !payload.get("field_updated_at").is_some_and(Value::is_object) {
            payload.insert("field_updated_at".into(), json!({}));
        }
        let stored = theirs
            .table(&change.entity_type)
            .get(&change.entity_id)
            .cloned()
            .or_else(|| data.sync.base.table(&change.entity_type).get(&change.entity_id).cloned());
        let merged = merge_row(stored.as_ref().and_then(Value::as_object), &payload);
        theirs.table_mut(&change.entity_type).insert(change.entity_id.clone(), Value::Object(merged));
    }
    let mut base = data.sync.base.clone();
    let mut tables = [data.tasks.clone(), data.completions.clone(), data.exceptions.clone()];
    let mut outbox = data.sync.outbox.clone();
    let mut write = Vec::new();
    let mut sequence = data.sync.sequence;
    for (slot, kind) in SYNCED.iter().enumerate() {
        let mine = &mut tables[slot];
        let mut ids: Vec<String> = mine.keys().cloned().collect();
        for id in theirs.table(kind).keys() {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        for id in ids {
            let local = mine.get(&id).and_then(Value::as_object).cloned();
            let remote = theirs.table(kind).get(&id).or_else(|| base.table(kind).get(&id)).and_then(Value::as_object).cloned();
            let merged = match (&remote, &local) {
                (Some(remote), Some(local)) => merge_row(Some(remote), local),
                (Some(remote), None) => remote.clone(),
                (None, Some(local)) => local.clone(),
                (None, None) => continue,
            };
            mine.insert(id.clone(), Value::Object(merged.clone()));
            // Send what the hub doesn't have: a new row, or fields this side won.
            if remote.as_ref().is_none_or(|remote| !changed_fields(Some(remote), &merged).is_empty() || !same_stamps(remote, &merged)) {
                sequence += 1;
                let operation = if merged.get("deleted_at").is_some_and(|v| !v.is_null()) { "delete" } else { "upsert" };
                outbox.push(Outgoing {
                    sequence,
                    entity_type: (*kind).to_owned(),
                    entity_id: id.clone(),
                    operation: operation.into(),
                    payload: Value::Object(merged.clone()),
                    created_at: now.to_owned(),
                });
            }
            base.table_mut(kind).insert(id.clone(), Value::Object(merged.clone()));
            if *kind == "task" && local.as_ref().is_none_or(|local| !changed_fields(Some(local), &merged).is_empty()) {
                write.push(merged);
            }
        }
    }
    let [tasks, completions, exceptions] = tables;
    let mut out = TaskData { tasks, completions, exceptions, sync: data.sync.clone() };
    out.sync.base = base;
    out.sync.outbox = outbox;
    out.sync.sequence = sequence;
    out.sync.cursor = Some(cursor.to_owned());
    SyncPlan { data: out, write }
}

/// `linePatch`: the edit that makes a task line match a synced row.
pub fn line_patch(task: &TaskEntry, row: &Row, zone: Zone) -> (TaskPatch, Option<String>) {
    let mut patch = TaskPatch::default();
    let (title, labels) = split_title(&task.title);
    let row_labels: Vec<String> = row
        .get("labels")
        .and_then(Value::as_array)
        .map(|l| l.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default();
    let row_title = str_field(row, "title").unwrap_or_default();
    if title != row_title || !same_labels(&labels, &row_labels) {
        patch.title = Some(join_title(row_title, &row_labels));
    }
    let text = |key: &str| str_field(row, key).map(str::to_owned);
    if task.date != text("date") {
        patch.date = Some(text("date"));
    }
    if task.time != text("time") {
        patch.time = Some(text("time"));
    }
    let duration = row.get("duration").and_then(Value::as_f64).map(|d| d as u32);
    if task.duration != duration {
        patch.duration = Some(duration);
    }
    let priority = row.get("priority").and_then(Value::as_f64).map_or(4, |p| p as Priority);
    if task.priority != priority {
        patch.priority = Some(priority);
    }
    let rule = row.get("recurrence").filter(|r| r.is_object()).and_then(|r| rule_text(r, str_field(row, "ends_on")));
    let current = task.recurrence.as_deref().and_then(parse_recurrence);
    // A rule the notes can't read stays as written.
    if !(task.recurrence.is_some() && current.is_none()) && current.as_ref().map(format_recurrence) != rule {
        patch.recurrence = Some(rule);
    }
    let completed_at = str_field(row, "completed_at");
    if task.completed != completed_at.is_some() {
        patch.completed = Some(completed_at.is_some());
        patch.done = Some(completed_at.map(|at| local_day_of(at, zone)));
    }
    let notes = str_field(row, "notes");
    let mine = (!task.description.trim().is_empty()).then(|| task.description.trim());
    let description = (mine != notes).then(|| notes.unwrap_or_default().to_owned());
    (patch, description)
}

/// `newTaskOf`: a synced row as a new task line.
pub fn new_task_of(row: &Row, zone: Zone) -> NewTask {
    let labels: Vec<String> = row
        .get("labels")
        .and_then(Value::as_array)
        .map(|l| l.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default();
    NewTask {
        title: str_field(row, "title").unwrap_or_default().to_owned(),
        labels,
        date: str_field(row, "date").map(str::to_owned),
        time: str_field(row, "time").map(str::to_owned),
        duration: row.get("duration").and_then(Value::as_f64).map(|d| d as u32),
        priority: row.get("priority").and_then(Value::as_f64).map_or(4, |p| p as Priority),
        recurrence: row.get("recurrence").filter(|r| r.is_object()).and_then(|r| rule_text(r, str_field(row, "ends_on"))),
        done: str_field(row, "completed_at").map(|at| local_day_of(at, zone)),
        id: str_field(row, "id").map(str::to_owned),
        block: None,
    }
}

/// `rebase`: rows changed during a sync (the user completed a task
/// meanwhile) win over the sync's copy of them.
pub fn rebase(current: &TaskData, snapshot: &TaskData, planned: &TaskData) -> TaskData {
    fn table(now: &Table, then: &Table, next: &Table) -> Table {
        let mut result = next.clone();
        for (id, row) in now {
            if then.get(id).is_none_or(|old| !same(Some(old), Some(row))) {
                let Some(row) = row.as_object() else { continue };
                let merged = match result.get(id).and_then(Value::as_object) {
                    Some(existing) => merge_row(Some(existing), row),
                    None => row.clone(),
                };
                result.insert(id.clone(), Value::Object(merged));
            }
        }
        result
    }
    let mut out = planned.clone();
    out.tasks = table(&current.tasks, &snapshot.tasks, &planned.tasks);
    out.completions = table(&current.completions, &snapshot.completions, &planned.completions);
    out.exceptions = table(&current.exceptions, &snapshot.exceptions, &planned.exceptions);
    out
}

/// A row's project note name for display (`projectName` of its path).
pub fn row_project_name(index: &TaskIndex, row: &Row) -> String {
    project_name(&path_of(index, str_field(row, "project")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::with_completion;

    fn index_of(notes: &[(&str, &str)]) -> TaskIndex {
        let contents: Vec<(String, String)> = notes.iter().map(|(p, c)| ((*p).to_owned(), (*c).to_owned())).collect();
        let mut index = TaskIndex::from_contents("Tasks", &contents);
        index.projects.clear();
        index
    }
    fn at(minutes: u32) -> String {
        format!("2026-10-05T10:{minutes:02}:00.000Z")
    }
    const ZONE: Zone = Zone::UsRules(-480);
    const INBOX: &str = "- [ ] Call bank #errands 📅 2026-10-06 🆔 bank\n";
    const WEEKDAYS: &str = "# Weekdays\n\n## Morning\n- [ ] Shower #care ⏰ 07:30 ⏱ 20m 🔁 every weekday 📅 2026-10-05 🆔 shower\n";

    fn notes() -> TaskIndex {
        index_of(&[("Tasks/Inbox.md", INBOX), ("Tasks/Weekdays.md", WEEKDAYS)])
    }
    fn row<'a>(data: &'a TaskData, id: &str) -> &'a Row {
        data.tasks[id].as_object().unwrap()
    }

    // tests/task-sync.test.ts › sync engine
    #[test]
    fn reads_lines_as_rows() {
        let data = observe_local(&TaskData::default(), &notes(), &at(0), ZONE).unwrap();
        let shower = row(&data, "shower");
        assert_eq!(shower["title"], "Shower");
        assert_eq!(shower["labels"], json!(["care"]));
        assert_eq!(
            (
                shower["project"].as_str(),
                shower["section"].as_str(),
                shower["time"].as_str(),
                shower["duration"].as_u64(),
                shower["date"].as_str()
            ),
            (Some("Weekdays"), Some("Morning"), Some("07:30"), Some(20), Some("2026-10-05"))
        );
        assert_eq!(
            shower["recurrence"],
            json!({ "interval": 1, "unit": "week", "weekdays": [1, 2, 3, 4, 5], "month_day": null, "from_completion": false })
        );
        assert_eq!(
            (shower["ends_on"].clone(), shower["completed_at"].clone(), shower["deleted_at"].clone()),
            (Value::Null, Value::Null, Value::Null)
        );
        let bank = row(&data, "bank");
        assert_eq!(
            (bank["project"].clone(), bank["title"].as_str(), bank["labels"].clone()),
            (Value::Null, Some("Call bank"), json!(["errands"]))
        );
        assert_eq!(shower["field_updated_at"]["title"].as_str(), Some(at(0).as_str()));
        assert!(observe_local(&data, &notes(), &at(1), ZONE).is_none());
        let edited = observe_local(
            &data,
            &index_of(&[("Tasks/Inbox.md", INBOX), ("Tasks/Weekdays.md", &WEEKDAYS.replace("07:30", "07:45"))]),
            &at(2),
            ZONE,
        )
        .unwrap();
        assert_eq!(row(&edited, "shower")["field_updated_at"]["time"].as_str(), Some(at(2).as_str()));
        assert_eq!(row(&edited, "shower")["field_updated_at"]["title"].as_str(), Some(at(0).as_str()));
        let removed = observe_local(&data, &index_of(&[("Tasks/Weekdays.md", WEEKDAYS)]), &at(3), ZONE).unwrap();
        assert_eq!(row(&removed, "bank")["deleted_at"].as_str(), Some(at(3).as_str()));
    }

    #[test]
    fn merges_hub_changes_and_queues_what_the_hub_lacks() {
        let data = observe_local(&TaskData::default(), &notes(), &at(0), ZONE).unwrap();
        let first = plan_sync(&data, &[], "5", &at(1));
        assert_eq!(
            first.data.sync.outbox.iter().map(|c| (c.entity_id.as_str(), c.operation.as_str())).collect::<Vec<_>>(),
            [("bank", "upsert"), ("shower", "upsert")]
        );
        assert!(first.write.is_empty());
        let mut data = first.data.clone();
        data.sync.outbox.clear();
        let renamed = WEEKDAYS.replace("Shower #care", "Cold shower #care");
        let data = observe_local(&data, &index_of(&[("Tasks/Inbox.md", INBOX), ("Tasks/Weekdays.md", &renamed)]), &at(3), ZONE).unwrap();
        let base = first.data.sync.base.task["shower"].as_object().unwrap().clone();
        let mut phone_fields = base.clone();
        phone_fields.insert("time".into(), json!("08:00"));
        phone_fields.shift_remove("updated_at");
        phone_fields.shift_remove("field_updated_at");
        let phone = stamp_row(Some(&base), phone_fields, &at(2));
        let pulled = [
            Change {
                sequence: 6,
                entity_type: "task".into(),
                entity_id: "shower".into(),
                operation: "upsert".into(),
                payload: phone,
                created_at: at(2),
            },
            Change {
                sequence: 7,
                entity_type: "workout_set".into(),
                entity_id: "w".into(),
                operation: "upsert".into(),
                payload: Map::new(),
                created_at: at(2),
            },
        ];
        let second = plan_sync(&data, &pulled, "7", &at(4));
        assert_eq!(
            (row(&second.data, "shower")["title"].as_str(), row(&second.data, "shower")["time"].as_str()),
            (Some("Cold shower"), Some("08:00"))
        );
        assert_eq!(second.write.iter().map(|r| r["id"].as_str().unwrap()).collect::<Vec<_>>(), ["shower"]);
        assert_eq!(second.data.sync.outbox.iter().map(|c| c.entity_id.as_str()).collect::<Vec<_>>(), ["shower"]);
        assert_eq!(second.data.sync.cursor.as_deref(), Some("7"));
        let shower = notes().by_id["shower"].clone();
        let (patch, _) = line_patch(&shower, row(&second.data, "shower"), ZONE);
        assert_eq!(patch, TaskPatch { title: Some("Cold shower #care".into()), time: Some(Some("08:00".into())), ..TaskPatch::default() });
    }

    #[test]
    fn syncs_ledger_rows_and_takes_new_tasks() {
        let data = with_completion(&TaskData::default(), "shower", "2026-10-05", &at(0));
        let fields = crate::rows::row([
            ("id", json!("walk")),
            ("title", json!("Walk")),
            ("notes", json!("Outside")),
            ("project", json!("Weekdays")),
            ("section", Value::Null),
            ("parent_id", Value::Null),
            ("labels", json!(["movement"])),
            ("priority", json!(4)),
            ("date", json!("2026-10-05")),
            ("time", json!("09:00")),
            ("duration", json!(30)),
            ("recurrence", json!({ "interval": 1, "unit": "day", "weekdays": [], "month_day": null, "from_completion": false })),
            ("starts_on", json!("2026-01-01")),
            ("ends_on", Value::Null),
            ("completed_at", Value::Null),
            ("position", json!(2)),
            ("created_at", json!(at(0))),
            ("deleted_at", Value::Null),
        ]);
        let remote = stamp_row(None, fields, &at(0));
        let plan = plan_sync(
            &data,
            &[Change {
                sequence: 1,
                entity_type: "task".into(),
                entity_id: "walk".into(),
                operation: "upsert".into(),
                payload: remote.clone(),
                created_at: at(0),
            }],
            "1",
            &at(1),
        );
        assert_eq!(plan.write.iter().map(|r| r["id"].as_str().unwrap()).collect::<Vec<_>>(), ["walk"]);
        assert_eq!(
            plan.data.sync.outbox.iter().map(|c| (c.entity_type.as_str(), c.entity_id.as_str())).collect::<Vec<_>>(),
            [("task_completion", "completion:shower:2026-10-05")]
        );
        let task = new_task_of(&remote, ZONE);
        assert_eq!(
            (task.title.as_str(), task.labels.clone(), task.recurrence.as_deref(), task.time.as_deref(), task.duration, task.id.as_deref()),
            ("Walk", vec!["movement".to_owned()], Some("every day"), Some("09:00"), Some(30), Some("walk"))
        );
        let written =
            index_of(&[("Tasks/Weekdays.md", "- [ ] Walk #movement ⏰ 09:00 ⏱ 30m 🔁 every day 📅 2026-10-05 🆔 walk\n  Outside\n")]);
        assert!(observe_local(&plan.data, &written, &at(2), ZONE).is_none());
    }

    #[test]
    fn takes_its_own_rows_back_without_sending_them_again() {
        let first = plan_sync(&observe_local(&TaskData::default(), &notes(), &at(0), ZONE).unwrap(), &[], "5", &at(1));
        let mut data = first.data.clone();
        data.sync.outbox.clear();
        fn reorder(value: &Value) -> Value {
            match value {
                Value::Object(map) => Value::Object(map.iter().rev().map(|(k, v)| (k.clone(), reorder(v))).collect()),
                Value::Array(items) => Value::Array(items.iter().map(reorder).collect()),
                other => other.clone(),
            }
        }
        let echoed: Vec<Change> = first
            .data
            .sync
            .outbox
            .iter()
            .enumerate()
            .map(|(i, c)| Change {
                sequence: 6 + i as i64,
                entity_type: c.entity_type.clone(),
                entity_id: c.entity_id.clone(),
                operation: c.operation.clone(),
                payload: reorder(&c.payload).as_object().unwrap().clone(),
                created_at: c.created_at.clone(),
            })
            .collect();
        let plan = plan_sync(&data, &echoed, "7", &at(2));
        assert!(plan.data.sync.outbox.is_empty());
        assert!(plan.write.is_empty());
    }

    // The placement (🧱) stays local: the hub's schema has no field for it
    // (docs/tasks-sync-contract.md → Placement).
    #[test]
    fn placements_stay_local() {
        let placed = "- [ ] Call bank #errands ⏱ 15m 🧱 shower 2026-10-05 📅 2026-10-06 🆔 bank\n";
        let plain = observe_local(&TaskData::default(), &notes(), &at(0), ZONE).unwrap();
        let with =
            observe_local(&TaskData::default(), &index_of(&[("Tasks/Inbox.md", placed), ("Tasks/Weekdays.md", WEEKDAYS)]), &at(0), ZONE)
                .unwrap();
        assert!(!row(&with, "bank").keys().any(|k| k.contains("block")), "no placement field is sent");
        // Placing a task changes no synced field (its date and time do, through their own fields).
        let mut synced = plain.clone();
        synced.sync.outbox.clear();
        assert!(
            observe_local(
                &synced,
                &index_of(&[("Tasks/Inbox.md", &placed.replace(" ⏱ 15m", "")), ("Tasks/Weekdays.md", WEEKDAYS)]),
                &at(1),
                ZONE
            )
            .is_none()
        );
        // A hub row written back into the line keeps the placement.
        let index = index_of(&[("Tasks/Inbox.md", placed)]);
        let bank = index.by_id["bank"].clone();
        let mut hub = row(&with, "bank").clone();
        hub.insert("title".into(), json!("Call the bank"));
        let (patch, _) = line_patch(&bank, &hub, ZONE);
        assert_eq!(patch.block, None);
        let line = crate::task::update_task_line(&bank.raw, &patch);
        assert_eq!(crate::task::parse_task_line(&line).unwrap().block, Some(crate::task::BlockSlot::new("shower", "2026-10-05")));
        assert!(new_task_of(&hub, ZONE).block.is_none());
    }

    #[test]
    fn writes_titles_and_labels_back_as_tags() {
        assert_eq!(join_title("Call [[Mom]]", &["family".into(), "calls".into()]), "Call [[Mom]] #family #calls");
        assert_eq!(join_title("Plan #family trip", &["family".into()]), "Plan #family trip");
    }

    #[test]
    fn wire_changes_carry_weekday_lists() {
        let change = Outgoing {
            sequence: 1,
            entity_type: "task".into(),
            entity_id: "a".into(),
            operation: "upsert".into(),
            payload: json!({ "recurrence": { "unit": "day", "weekdays": null } }),
            created_at: at(0),
        };
        assert_eq!(wire_change(&change)["payload"]["recurrence"]["weekdays"], json!([]));
    }
}
