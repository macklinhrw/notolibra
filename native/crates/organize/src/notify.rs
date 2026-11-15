//! Notifications from due tasks and note reminders
//! (`src/notifications/model.ts`, `state.ts`, `sound.ts`'s gain curve).
//! Each source lists what falls due and when; [`project`] decides what has
//! arrived from the per-vault state of what was read, dismissed or snoozed.
//! Nothing here changes a note.

use crate::document::{TaskEntry, TaskRef};
use crate::format::add_days;
use crate::ledger::Ledger;
use crate::occurrences::{current_occurrence, open_date};
use crate::task::display_title;
use note_model::js_date::Zone;
use note_model::recurrence::{occurrences, parse_recurrence};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Task,
    Reminder,
}

/// A reminder written in a note, with the note it's in (`ReminderEntry`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReminderEntry {
    pub path: String,
    /// The note's title.
    pub note: String,
    /// Offset of `@reminder` and the end of its text.
    pub from: usize,
    pub to: usize,
    pub date: String,
    pub time: String,
    pub text: String,
    pub recurrence: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NotificationItem {
    /// Stable for one occurrence: a rescheduled or edited item is new.
    pub id: String,
    pub source: Source,
    pub title: String,
    /// A project or note name.
    pub detail: String,
    pub due: i64,
    pub path: String,
    pub offset: usize,
    pub task: Option<TaskRef>,
    pub reminder: Option<ReminderEntry>,
    /// The occurrence's day (what completing it records).
    pub day: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NotificationState {
    /// Items due before the center first ran for this vault never arrive.
    pub baseline: i64,
    pub read: HashMap<String, i64>,
    pub dismissed: HashMap<String, i64>,
    pub snoozed: HashMap<String, i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Arrived {
    pub item: NotificationItem,
    pub at: i64,
    pub unread: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NotificationView {
    pub arrived: Vec<Arrived>,
    pub upcoming: Vec<(NotificationItem, i64)>,
    pub next: Option<i64>,
}

/// Items due just before the center first ran still arrive.
pub const BASELINE_SLACK: i64 = 5 * 60_000;
/// Items due this long ago still get a system notification when first seen.
pub const ANNOUNCE_WINDOW: i64 = 10 * 60_000;

/// The occurrence a task is due: the rule's `day`, and where it falls now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DueOccurrence {
    pub day: String,
    pub date: String,
    pub time: Option<String>,
}

/// `dueOccurrence`: a routine's next open occurrence, with that day's change.
pub fn due_occurrence(task: &Arc<TaskEntry>, ledger: &dyn Ledger, today: &str) -> Option<DueOccurrence> {
    open_date(task, ledger, today)?;
    let current = current_occurrence(task, ledger, today);
    Some(DueOccurrence { day: current.day, date: current.date, time: current.time })
}

/// `taskItems`: open dated tasks, timed ones at their time, all-day ones at
/// the configured time of day.
pub fn task_items(
    tasks: &[Arc<TaskEntry>],
    projects: &HashMap<String, String>,
    all_day_time: &str,
    ledger: &dyn Ledger,
    today: &str,
    zone: Zone,
) -> Vec<NotificationItem> {
    tasks
        .iter()
        .filter(|t| !t.completed)
        .filter_map(|task| {
            let due = due_occurrence(task, ledger, today)?;
            let at = crate::time::local_time(&due.date, due.time.as_deref().unwrap_or(all_day_time), zone)?;
            let detail = [projects.get(&task.path).cloned(), task.section.clone()]
                .into_iter()
                .flatten()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" / ");
            Some(NotificationItem {
                id: format!("task:{}:{}:{}T{}", task.path, task.title, due.date, due.time.as_deref().unwrap_or("day")),
                source: Source::Task,
                title: display_title(&task.title),
                detail,
                due: at,
                path: task.path.clone(),
                offset: task.offset,
                task: Some(task.reference()),
                reminder: None,
                day: Some(due.day),
            })
        })
        .collect()
}

/// `reminderId`.
pub fn reminder_id(reminder: &ReminderEntry, day: &str) -> String {
    format!("reminder:{}:{}:{day}T{}", reminder.path, reminder.text, reminder.time)
}

/// `reminderItems`: a recurring one's occurrences from two days ago to two ahead.
pub fn reminder_items(reminders: &[ReminderEntry], today: &str, zone: Zone) -> Vec<NotificationItem> {
    let mut items = Vec::new();
    for reminder in reminders {
        let rule = reminder.recurrence.as_deref().and_then(parse_recurrence);
        let days = match &rule {
            Some(rule) => occurrences(rule, &reminder.date, &add_days(today, -2), &add_days(today, 2), 400),
            None => vec![reminder.date.clone()],
        };
        for day in days {
            let Some(due) = crate::time::local_time(&day, &reminder.time, zone) else { continue };
            items.push(NotificationItem {
                id: reminder_id(reminder, &day),
                source: Source::Reminder,
                title: if reminder.text.is_empty() { "Reminder".into() } else { reminder.text.clone() },
                detail: reminder.note.clone(),
                due,
                path: reminder.path.clone(),
                offset: reminder.from,
                task: None,
                reminder: Some(reminder.clone()),
                day: Some(day),
            });
        }
    }
    items
}

/// `project`: what has arrived and what is to come.
pub fn project(items: &[NotificationItem], state: &NotificationState, now: i64) -> NotificationView {
    let mut view = NotificationView::default();
    for item in items {
        if state.dismissed.contains_key(&item.id) {
            continue;
        }
        let at = state.snoozed.get(&item.id).copied().unwrap_or(item.due);
        if at <= now {
            if at >= state.baseline - BASELINE_SLACK {
                let unread = state.read.get(&item.id).is_none_or(|read| *read < at);
                view.arrived.push(Arrived { item: item.clone(), at, unread });
            }
        } else {
            view.next = Some(view.next.map_or(at, |next| next.min(at)));
            view.upcoming.push((item.clone(), at));
        }
    }
    view.arrived.sort_by(|a, b| b.at.cmp(&a.at));
    view.upcoming.sort_by(|a, b| a.1.cmp(&b.1));
    view
}

/// `pruned`: drops state for notifications that ended long ago.
pub fn pruned(state: &NotificationState, now: i64) -> NotificationState {
    let keep = 45 * 86_400_000;
    let recent = |record: &HashMap<String, i64>| record.iter().filter(|(_, t)| **t > now - keep).map(|(k, t)| (k.clone(), *t)).collect();
    NotificationState {
        baseline: state.baseline,
        read: recent(&state.read),
        dismissed: recent(&state.dismissed),
        snoozed: recent(&state.snoozed),
    }
}

impl NotificationState {
    pub fn new(now: i64) -> NotificationState {
        NotificationState { baseline: now, ..NotificationState::default() }
    }

    pub fn to_json(&self) -> Value {
        let record = |map: &HashMap<String, i64>| {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            Value::Object(keys.into_iter().map(|k| (k.clone(), json!(map[k]))).collect::<Map<String, Value>>())
        };
        json!({ "baseline": self.baseline, "read": record(&self.read), "dismissed": record(&self.dismissed), "snoozed": record(&self.snoozed) })
    }

    /// The saved state, with a fresh baseline when there is none.
    pub fn restore(value: Option<&Value>, now: i64) -> NotificationState {
        let Some(saved) = value.and_then(Value::as_object) else { return NotificationState::new(now) };
        let record = |key: &str| -> HashMap<String, i64> {
            saved
                .get(key)
                .and_then(Value::as_object)
                .map(|m| m.iter().filter_map(|(k, v)| v.as_f64().filter(|f| f.is_finite()).map(|f| (k.clone(), f as i64))).collect())
                .unwrap_or_default()
        };
        NotificationState {
            baseline: saved.get("baseline").and_then(Value::as_f64).map_or(now, |b| b as i64),
            read: record("read"),
            dismissed: record("dismissed"),
            snoozed: record("snoozed"),
        }
    }
}

/// `chimeGain`: loudness is heard roughly logarithmically, so the setting
/// maps to gain on a curve; 60% is the original soft level.
pub fn chime_gain(level: f64) -> f64 {
    0.25 * (level.clamp(0., 100.) / 100.).powi(2)
}

/// The bell's "when": `Now`, `in 5 min`, `5 min ago`, else the day and time.
pub fn when_label(at: i64, now: i64, zone: Zone) -> String {
    let minutes = ((at - now) as f64 / 60_000.).round() as i64;
    if minutes.abs() < 1 {
        return "Now".into();
    }
    if minutes.abs() < 60 {
        return if minutes > 0 { format!("in {minutes} min.") } else { format!("{} min. ago", -minutes) };
    }
    let day = crate::time::local_day(at, zone);
    format!(
        "{} {}",
        crate::format::day_label(&day, &crate::time::local_day(now, zone)),
        crate::format::time_label(&crate::time::local_hm(at, zone))
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::parse_task_note;
    use crate::ledger::{LedgerIndex, TaskData};

    const ZONE: Zone = Zone::UsRules(-480);

    fn reminder(date: &str, time: &str, text: &str, recurrence: Option<&str>) -> ReminderEntry {
        ReminderEntry {
            path: "Notes/A.md".into(),
            note: "A".into(),
            from: 3,
            to: 30,
            date: date.into(),
            time: time.into(),
            text: text.into(),
            recurrence: recurrence.map(str::to_owned),
        }
    }

    #[test]
    fn projects_arrived_and_upcoming_items() {
        let at = |day: &str, time: &str| crate::time::local_time(day, time, ZONE).unwrap();
        let tasks = parse_task_note("Tasks/Inbox.md", "- [ ] Call bank ⏰ 09:30 📅 2026-10-05 🆔 bank\n- [ ] Pay rent 📅 2026-10-05\n- [ ] Done ✅ 2026-10-01 📅 2026-10-05\n- [x] Old 📅 2026-10-05\n").tasks;
        let ledger = LedgerIndex::new(&TaskData::default());
        let projects: HashMap<String, String> = [("Tasks/Inbox.md".to_owned(), "Inbox".to_owned())].into();
        let mut items = task_items(&tasks, &projects, "09:00", &ledger, "2026-10-05", ZONE);
        assert_eq!(
            items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            [
                "task:Tasks/Inbox.md:Call bank:2026-10-05T09:30",
                "task:Tasks/Inbox.md:Pay rent:2026-10-05Tday",
                "task:Tasks/Inbox.md:Done:2026-10-05Tday"
            ]
        );
        assert_eq!((items[0].due, items[1].due, items[0].detail.as_str()), (at("2026-10-05", "09:30"), at("2026-10-05", "09:00"), "Inbox"));
        items.extend(reminder_items(
            &[reminder("2026-10-04", "20:00", "Oven", Some("every day")), reminder("2026-10-05", "12:00", "", None)],
            "2026-10-05",
            ZONE,
        ));
        assert_eq!(items.iter().filter(|i| i.source == Source::Reminder).count(), 5);
        let mut state = NotificationState::new(at("2026-10-05", "08:00"));
        let view = project(&items, &state, at("2026-10-05", "09:45"));
        assert_eq!(view.arrived.iter().map(|a| a.item.title.as_str()).collect::<Vec<_>>(), ["Call bank", "Pay rent", "Done"]);
        assert!(view.arrived.iter().all(|a| a.unread));
        assert_eq!(view.next, Some(at("2026-10-05", "12:00")));
        assert_eq!(view.upcoming[0].0.title, "Reminder");
        // Read, dismissed and snoozed.
        state.read.insert(view.arrived[0].item.id.clone(), view.arrived[0].at);
        state.dismissed.insert(view.arrived[1].item.id.clone(), 0);
        state.snoozed.insert(view.arrived[2].item.id.clone(), at("2026-10-05", "10:00"));
        let later = project(&items, &state, at("2026-10-05", "09:50"));
        assert_eq!(later.arrived.iter().map(|a| (a.item.title.as_str(), a.unread)).collect::<Vec<_>>(), [("Call bank", false)]);
        assert_eq!(later.next, Some(at("2026-10-05", "10:00")));
        // Before the baseline (less the slack) never arrives.
        let fresh = NotificationState::new(at("2026-10-05", "11:00"));
        assert!(project(&items, &fresh, at("2026-10-05", "11:00")).arrived.is_empty());
        let restored = NotificationState::restore(Some(&state.to_json()), 0);
        assert_eq!(restored, state);
        assert_eq!(pruned(&NotificationState { read: [("x".into(), 1)].into(), ..state.clone() }, 100 * 86_400_000).read.len(), 0);
        assert!((chime_gain(60.) - 0.09).abs() < 1e-9);
    }
}
