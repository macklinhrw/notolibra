//! What was completed each day, as Markdown (`src/tasks/log.ts`): one note
//! per day in the tasks folder's Log folder (`Tasks/Log/2026-10-03.md`),
//! drawn from the completion ledger, so unchecking a task takes its line out.
//!
//! ```text
//! - ✅ 07:31 Shower · Weekdays
//! - ✅ 09:02 Call the bank · Inbox
//! ```

use crate::index::TaskIndex;
use crate::ledger::TaskData;
use crate::rows::{Row, is_live, str_field};
use crate::task::{collapse, display_title};
use note_model::js_date::Zone;
use serde_json::Value;
use std::collections::BTreeMap;

pub fn task_log_path(folder: &str, day: &str) -> String {
    format!("{folder}/Log/{day}.md")
}

/// `taskLogTitle`: `# Tasks · Saturday, October 3, 2026`.
pub fn task_log_title(day: &str) -> String {
    format!("# Tasks · {}", crate::time::long_date(day))
}

/// `completedAt`: the local day and time a completion was made.
pub fn completed_at(row: &Row, zone: Zone) -> (String, String) {
    let occurrence = str_field(row, "occurrence_date").unwrap_or_default().to_owned();
    match str_field(row, "completed_at").and_then(crate::time::parse_iso) {
        Some(ms) => (crate::time::local_day(ms, zone), crate::time::local_hm(ms, zone)),
        None => (occurrence, String::new()),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogEntry {
    pub time: String,
    pub title: String,
    pub project: Option<String>,
    pub occurrence: Option<String>,
}

pub fn format_log_entry(entry: &LogEntry) -> String {
    let mut title = collapse(&display_title(&entry.title));
    if title.is_empty() {
        title = "Untitled task".into();
    }
    let time = if entry.time.is_empty() { String::new() } else { format!("{} ", entry.time) };
    let place = entry.project.as_ref().map_or(String::new(), |p| format!(" · {p}"));
    let occurrence = entry.occurrence.as_ref().map_or(String::new(), |o| format!(" · for {o}"));
    format!("- ✅ {time}{title}{place}{occurrence}")
}

fn is_entry(line: &str) -> bool {
    let rest = line.trim_start();
    let mut chars = rest.chars();
    matches!(chars.next(), Some('-' | '*' | '+')) && chars.as_str().starts_with(" ✅ ")
}

/// `replaceLogEntries`: the note with its completion lines replaced by
/// `lines`, where the first of them was (else after the rest). Other text stays.
pub fn replace_log_entries(content: &str, lines: &[String]) -> String {
    let eol = crate::document::eol_of(content);
    let existing: Vec<&str> = content.split(eol).collect();
    let first = existing.iter().position(|l| is_entry(l));
    let mut kept: Vec<String> = existing.iter().filter(|l| !is_entry(l)).map(|l| (*l).to_owned()).collect();
    let Some(first) = first else {
        if lines.is_empty() {
            return content.to_owned();
        }
        while kept.last().is_some_and(|l| l.trim().is_empty()) {
            kept.pop();
        }
        if !kept.is_empty() {
            kept.push(String::new());
        }
        kept.extend(lines.iter().cloned());
        kept.push(String::new());
        return kept.join(eol);
    };
    let at = existing[..first].iter().filter(|l| !is_entry(l)).count();
    kept.splice(at..at, lines.iter().cloned());
    kept.join(eol)
}

/// `logLines`: a day's lines, in the order the completions were made.
pub fn log_lines(rows: &[&Row], zone: Zone, describe: impl Fn(&Row) -> Option<LogEntry>) -> Vec<String> {
    let mut sorted: Vec<&Row> = rows.to_vec();
    sorted.sort_by(|a, b| {
        str_field(a, "completed_at")
            .unwrap_or_default()
            .cmp(str_field(b, "completed_at").unwrap_or_default())
            .then_with(|| str_field(a, "id").unwrap_or_default().cmp(str_field(b, "id").unwrap_or_default()))
    });
    sorted
        .into_iter()
        .filter_map(|row| {
            let mut entry = describe(row)?;
            entry.time = completed_at(row, zone).1;
            Some(format_log_entry(&entry))
        })
        .collect()
}

/// What changes a day's log: its completions and when they were made.
pub fn signatures(data: &TaskData, zone: Zone) -> BTreeMap<String, String> {
    let mut days: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for row in data.completions.values().filter_map(Value::as_object) {
        if !is_live(Some(row)) {
            continue;
        }
        let (day, _) = completed_at(row, zone);
        days.entry(day).or_default().push(format!(
            "{}@{}",
            str_field(row, "id").unwrap_or_default(),
            str_field(row, "completed_at").unwrap_or_default()
        ));
    }
    days.into_iter()
        .map(|(day, mut list)| {
            list.sort();
            (day, list.join("\n"))
        })
        .collect()
}

/// The day's log lines from the ledger and the notes (`writeLog`'s
/// `describe`): a task's title and project from its note, else the hub's
/// row; a repeating task's line names its occurrence when another day's.
pub fn day_lines(data: &TaskData, index: &TaskIndex, day: &str, zone: Zone) -> Vec<String> {
    let rows: Vec<&Row> = data
        .completions
        .values()
        .filter_map(Value::as_object)
        .filter(|row| is_live(Some(row)) && completed_at(row, zone).0 == day)
        .collect();
    log_lines(&rows, zone, |row| {
        let id = str_field(row, "task_id")?;
        let task = index.by_id.get(id);
        let stored = data.tasks.get(id).or_else(|| data.sync.base.task.get(id)).and_then(Value::as_object);
        let title = task.map(|t| t.title.clone()).or_else(|| stored.and_then(|s| str_field(s, "title")).map(str::to_owned))?;
        let project = match task {
            Some(task) => Some(if task.path == index.inbox { "Inbox".to_owned() } else { crate::index::project_name(&task.path) }),
            None => Some(stored.and_then(|s| str_field(s, "project")).unwrap_or("Inbox").to_owned()),
        };
        let repeats = match task {
            Some(task) => task.recurrence.is_some(),
            None => stored.is_some_and(|s| s.get("recurrence").is_some_and(|r| !r.is_null())),
        };
        let occurrence = str_field(row, "occurrence_date").filter(|o| repeats && *o != day).map(str::to_owned);
        Some(LogEntry { time: String::new(), title, project, occurrence })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::with_completion;

    // tests/task-sync.test.ts › completion log
    #[test]
    fn lists_completions_in_order_and_replaces_only_its_lines() {
        let zone = Zone::UsRules(-480);
        let iso = |h: i64, m: i64| crate::time::iso(crate::time::local_time("2026-10-05", &format!("{h:02}:{m:02}"), zone).unwrap());
        let data = with_completion(&with_completion(&TaskData::default(), "b", "2026-10-05", &iso(9, 2)), "a", "2026-10-04", &iso(7, 31));
        let rows: Vec<&Row> = data.completions.values().filter_map(Value::as_object).collect();
        let lines = log_lines(&rows, zone, |row| {
            Some(if str_field(row, "task_id") == Some("a") {
                LogEntry {
                    title: "Shower #care".into(),
                    project: Some("Weekdays".into()),
                    occurrence: str_field(row, "occurrence_date").map(str::to_owned),
                    ..LogEntry::default()
                }
            } else {
                LogEntry { title: "Call bank".into(), project: Some("Inbox".into()), ..LogEntry::default() }
            })
        });
        assert_eq!(lines, ["- ✅ 07:31 Shower · Weekdays · for 2026-10-04", "- ✅ 09:02 Call bank · Inbox"]);
        let note = "---\ndate: x\n---\n# Tasks · Monday\n\n- ✅ 06:00 Old\n\nThoughts.\n";
        assert_eq!(
            replace_log_entries(note, &lines),
            "---\ndate: x\n---\n# Tasks · Monday\n\n- ✅ 07:31 Shower · Weekdays · for 2026-10-04\n- ✅ 09:02 Call bank · Inbox\n\nThoughts.\n"
        );
        assert_eq!(
            replace_log_entries(
                "# Tasks\n",
                &[format_log_entry(&LogEntry { time: "10:00".into(), title: "One".into(), ..LogEntry::default() })]
            ),
            "# Tasks\n\n- ✅ 10:00 One\n"
        );
        assert_eq!(replace_log_entries(note, &[]), "---\ndate: x\n---\n# Tasks · Monday\n\n\nThoughts.\n");
        assert_eq!(task_log_title("2026-10-03"), "# Tasks · Saturday, October 3, 2026");
    }
}
