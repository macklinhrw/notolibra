//! A recurring task is one definition with many dated occurrences
//! (`src/tasks/occurrences.ts`, docs/tasks-sync-contract.md → Occurrences).
//! An occurrence is done only when the completion ledger has it, and an
//! exception can skip, move or retime it alone. The task's 📅 is its next
//! open occurrence; days before it show only what the ledger recorded.

use crate::document::TaskEntry;
use crate::ledger::{ExceptionKind, Ledger};
use note_model::calendar;
use note_model::recurrence::{Recurrence, falls_on, occurrence_after};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct Occurrence {
    pub key: String,
    pub task: Arc<TaskEntry>,
    /// The date the rule gives this occurrence; the ledger keys it.
    pub day: String,
    /// Where it falls now: the rule's date, or where an exception moved it.
    pub date: String,
    pub time: Option<String>,
    pub duration: Option<u32>,
    pub done: bool,
    pub skipped: bool,
    /// Moved or retimed by an exception.
    pub changed: bool,
    pub recurring: bool,
}

fn task_key(task: &TaskEntry) -> String {
    task.id.clone().unwrap_or_else(|| format!("{}:{}", task.path, task.line))
}

fn occurrence(task: &Arc<TaskEntry>, day: &str, ledger: &dyn Ledger, recurring: bool) -> Occurrence {
    let exception = if recurring { task.id.as_deref().and_then(|id| ledger.exception(id, day)) } else { None };
    let done = if recurring { task.id.as_deref().is_some_and(|id| ledger.is_done(id, day)) } else { task.completed };
    let moved = exception.as_ref().filter(|e| e.kind == ExceptionKind::Change);
    Occurrence {
        key: format!("{}@{day}", task_key(task)),
        task: task.clone(),
        day: day.to_owned(),
        date: moved.and_then(|m| m.date.clone()).unwrap_or_else(|| day.to_owned()),
        time: moved.and_then(|m| m.time.clone()).or_else(|| task.time.clone()),
        duration: moved.and_then(|m| m.duration).or(task.duration),
        done,
        skipped: exception.as_ref().is_some_and(|e| e.kind == ExceptionKind::Skip),
        changed: moved.is_some(),
        recurring,
    }
}

fn next_day(day: &str) -> String {
    calendar::add_days(day, 1).unwrap_or_else(|| "9999-12-31".into())
}

/// `occurrencesIn`: every occurrence falling within `from..=to`.
pub fn occurrences_in(tasks: &[Arc<TaskEntry>], ledger: &dyn Ledger, from: &str, to: &str) -> Vec<Occurrence> {
    let mut found = Vec::new();
    for task in tasks {
        let (Some(rule), Some(date)) = (&task.rule, &task.date) else {
            if let Some(date) = &task.date
                && date.as_str() >= from
                && date.as_str() <= to
            {
                found.push(occurrence(task, date, ledger, false));
            }
            continue;
        };
        let mut days: Vec<String> = Vec::new();
        let add = |day: String, days: &mut Vec<String>| {
            if !days.contains(&day) {
                days.push(day);
            }
        };
        // A completed series (its last occurrence done) shows only what was recorded.
        if !task.completed {
            if rule.from_completion {
                add(date.clone(), &mut days);
            } else {
                // From its next open date on: a routine starting tomorrow isn't on today.
                let mut day = if from < date.as_str() { date.clone() } else { from.to_owned() };
                while day.as_str() <= to {
                    if falls_on(rule, date, &day) {
                        add(day.clone(), &mut days);
                    }
                    day = next_day(&day);
                }
            }
        }
        if let Some(id) = &task.id {
            let recorded = ledger.recorded(id);
            for day in recorded.completions.into_iter().chain(recorded.exceptions) {
                add(day, &mut days);
            }
        }
        for day in days {
            let item = occurrence(task, &day, ledger, true);
            if item.date.as_str() >= from && item.date.as_str() <= to {
                found.push(item);
            }
        }
    }
    found
}

/// `currentOccurrence`: the occurrence lists show for a task.
pub fn current_occurrence(task: &Arc<TaskEntry>, ledger: &dyn Ledger, today: &str) -> Occurrence {
    match open_date(task, ledger, today) {
        None => Occurrence {
            key: task_key(task),
            task: task.clone(),
            day: today.to_owned(),
            date: today.to_owned(),
            time: task.time.clone(),
            duration: task.duration,
            done: task.completed,
            skipped: false,
            changed: false,
            recurring: false,
        },
        Some(day) => occurrence(task, &day, ledger, task.rule.is_some() && !task.completed),
    }
}

/// Whether the occurrence on `day` is still to do.
fn open(task: &TaskEntry, ledger: &dyn Ledger, day: &str) -> bool {
    match &task.id {
        None => true,
        Some(id) => !ledger.is_done(id, day) && ledger.exception(id, day).is_none_or(|e| e.kind != ExceptionKind::Skip),
    }
}

/// `openDate`: the date lists show a task under. A missed routine isn't
/// carried forward: it shows on its next open occurrence from today.
pub fn open_date(task: &TaskEntry, ledger: &dyn Ledger, today: &str) -> Option<String> {
    let date = task.date.as_ref()?;
    if task.completed || !task.is_routine() {
        return Some(date.clone());
    }
    let rule = task.rule.as_ref()?;
    if rule.from_completion {
        return Some(date.clone());
    }
    let mut day = if date.as_str() > today { date.clone() } else { today.to_owned() };
    for _ in 0..800 {
        if rule.until.as_deref().is_some_and(|until| day.as_str() > until) {
            return Some(date.clone());
        }
        if falls_on(rule, date, &day) && open(task, ledger, &day) {
            return Some(day);
        }
        day = next_day(&day);
    }
    Some(date.clone())
}

/// `dateAfter`: the next open date after the occurrence on `day` is done or
/// skipped; `None` when the series has ended.
pub fn date_after(task: &TaskEntry, rule: &Recurrence, ledger: &dyn Ledger, day: &str, today: &str) -> Option<String> {
    if rule.from_completion {
        return occurrence_after(rule, today);
    }
    let mut next = occurrence_after(rule, day);
    for _ in 0..5000 {
        let Some(candidate) = next.clone() else { break };
        if (task.is_routine() || candidate.as_str() > today) && open(task, ledger, &candidate) {
            return Some(candidate);
        }
        next = occurrence_after(rule, &candidate);
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::parse_task_note;
    use crate::ledger::{Change, LedgerIndex, TaskData, with_completion, with_exception};

    const PATH: &str = "Tasks/Routine.md";
    const ROUTINE: &str = "# Routine\n\n- [ ] Shower #care ⏰ 07:30 ⏱ 20m 🔁 every weekday 📅 2026-10-05 🆔 shower\n- [ ] Pay rent 🔁 every month on the 1st 📅 2026-10-01 🆔 rent\n- [ ] Call bank 📅 2026-10-06 🆔 bank\n";
    const AT: &str = "2026-10-05T00:00:00.000Z";

    fn tasks() -> Vec<Arc<TaskEntry>> {
        parse_task_note(PATH, ROUTINE).tasks
    }

    #[test]
    fn shows_a_routine_with_completions_skips_and_moves() {
        let data = with_completion(&TaskData::default(), "shower", "2026-10-05", "2026-10-05T07:45:00.000Z");
        let data = with_exception(&data, "shower", "2026-10-06", Some(Change::Skip), AT);
        let data = with_exception(
            &data,
            "shower",
            "2026-10-07",
            Some(Change::Move { date: Some("2026-10-10".into()), time: Some("09:00".into()), duration: None }),
            AT,
        );
        let found: Vec<_> = occurrences_in(&tasks(), &LedgerIndex::new(&data), "2026-10-05", "2026-10-11")
            .into_iter()
            .filter(|o| o.task.id.as_deref() == Some("shower"))
            .collect();
        let rows: Vec<(String, String, Option<String>, bool, bool, bool)> =
            found.iter().map(|o| (o.day.clone(), o.date.clone(), o.time.clone(), o.done, o.skipped, o.changed)).collect();
        let r = |d: &str, date: &str, t: &str, done, skipped, changed| {
            (d.to_owned(), date.to_owned(), Some(t.to_owned()), done, skipped, changed)
        };
        assert_eq!(
            rows,
            vec![
                r("2026-10-05", "2026-10-05", "07:30", true, false, false),
                r("2026-10-06", "2026-10-06", "07:30", false, true, false),
                r("2026-10-07", "2026-10-10", "09:00", false, false, true),
                r("2026-10-08", "2026-10-08", "07:30", false, false, false),
                r("2026-10-09", "2026-10-09", "07:30", false, false, false),
            ]
        );
    }

    #[test]
    fn shows_days_before_the_next_open_date_only_as_recorded() {
        let task = parse_task_note(PATH, "- [ ] Shower ⏰ 07:30 🔁 every day 📅 2026-10-08 🆔 shower").tasks;
        let data = with_completion(&TaskData::default(), "shower", "2026-10-01", AT);
        let days: Vec<String> =
            occurrences_in(&task, &LedgerIndex::new(&data), "2026-09-28", "2026-10-09").into_iter().map(|o| o.day).collect();
        assert_eq!(days, ["2026-10-08", "2026-10-09", "2026-10-01"]);
    }

    #[test]
    fn carries_a_missed_to_do_but_not_a_missed_routine() {
        let all = tasks();
        let (shower, rent) = (&all[0], &all[1]);
        let empty = LedgerIndex::new(&TaskData::default());
        assert_eq!(open_date(shower, &empty, "2026-10-07").as_deref(), Some("2026-10-07"));
        let skipped = LedgerIndex::new(&with_exception(&TaskData::default(), "shower", "2026-10-07", Some(Change::Skip), AT));
        assert_eq!(open_date(shower, &skipped, "2026-10-07").as_deref(), Some("2026-10-08"));
        assert_eq!(open_date(rent, &empty, "2026-10-07").as_deref(), Some("2026-10-01"));
        assert_eq!(date_after(rent, rent.rule.as_ref().unwrap(), &empty, "2026-10-01", "2026-11-03").as_deref(), Some("2026-12-01"));
    }
}
