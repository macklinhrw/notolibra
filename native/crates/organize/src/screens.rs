//! What the Schedule's screens summarise (docs/tasks.md → Every screen in
//! one design, November 5, 2026): a day's plan for headers and Month cells,
//! a day's routines folded to one line (Upcoming), routines' streaks
//! (Completed), the blocks with room for a new task (Quick add), and a
//! project's week (its right panel). Built on [`crate::blocks`].

use crate::blocks::{self, LabelTime, Phase};
use crate::document::TaskEntry;
use crate::format::add_days;
use crate::index::TaskIndex;
use crate::ledger::Ledger;
use crate::occurrences::{Occurrence, occurrences_in};
use crate::task::{BlockSlot, display_title};
use std::sync::Arc;

/// One day's plan: each label's planned and done minutes, the day's
/// one-off tasks, and how many routines it has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DayPlan {
    pub day: String,
    /// Each label's time, most planned first, [`blocks::NO_LABEL`] last.
    pub labels: Vec<LabelTime>,
    pub planned: u32,
    pub done: u32,
    /// One-off tasks falling on the day, timed first by time, then untimed.
    pub one_offs: Vec<Occurrence>,
    /// Routines' occurrences on the day, skipped ones aside.
    pub routines: usize,
    pub skipped: usize,
}

impl DayPlan {
    /// Done of planned, 0–1 (0 with nothing planned).
    pub fn share_done(&self) -> f32 {
        if self.planned == 0 { 0. } else { self.done as f32 / self.planned as f32 }
    }
}

/// `occurrences` may hold other days: only those falling on `day` count.
/// `now` is minutes from midnight on `today`.
pub fn day_plan(occurrences: &[Occurrence], index: &TaskIndex, day: &str, today: &str, now: i64) -> DayPlan {
    let on: Vec<Occurrence> = occurrences.iter().filter(|o| o.date == day).cloned().collect();
    let labels = blocks::label_times(&on, index, today, now);
    let mut one_offs: Vec<Occurrence> = on.iter().filter(|o| !o.recurring).cloned().collect();
    one_offs.sort_by(|a, b| {
        a.time
            .is_none()
            .cmp(&b.time.is_none())
            .then_with(|| a.time.cmp(&b.time))
            .then_with(|| a.task.priority.cmp(&b.task.priority))
            .then_with(|| a.key.cmp(&b.key))
    });
    DayPlan {
        day: day.to_owned(),
        planned: labels.iter().map(|l| l.planned).sum(),
        done: labels.iter().map(|l| l.done).sum(),
        labels,
        one_offs,
        routines: on.iter().filter(|o| o.recurring && !o.skipped).count(),
        skipped: on.iter().filter(|o| o.skipped).count(),
    }
}

/// Each day's plan from `from` for `days` days.
pub fn day_plans(
    tasks: &[Arc<TaskEntry>],
    index: &TaskIndex,
    ledger: &dyn Ledger,
    from: &str,
    days: usize,
    today: &str,
    now: i64,
) -> Vec<DayPlan> {
    let to = add_days(from, days.saturating_sub(1) as i64);
    let all = occurrences_in(tasks, ledger, from, &to);
    (0..days).map(|i| day_plan(&all, index, &add_days(from, i as i64), today, now)).collect()
}

/// A day's routines as one line: "11 blocks · 10 h 50 m · 3 with tasks".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoutineFold {
    /// Routines' occurrences on the day, skipped ones aside.
    pub blocks: usize,
    /// Their planned minutes (timed ones; no ⏱ counts as [`blocks::FALLBACK_LENGTH`]).
    pub minutes: u32,
    /// Blocks with at least one task placed in them.
    pub with_tasks: usize,
    pub done: usize,
}

/// `day`'s routines among `occurrences`, with the tasks placed in them.
pub fn fold_routines(occurrences: &[Occurrence], tasks: &[Arc<TaskEntry>], day: &str) -> RoutineFold {
    let mut fold = RoutineFold::default();
    for o in occurrences.iter().filter(|o| o.date == day && o.recurring && !o.skipped) {
        fold.blocks += 1;
        if let Some((start, end)) = blocks::span(o) {
            fold.minutes += (end - start).max(0) as u32;
        }
        if o.done {
            fold.done += 1;
        }
        if blocks::slot_of(o).is_some_and(|slot| tasks.iter().any(|t| t.block.as_ref() == Some(&slot))) {
            fold.with_tasks += 1;
        }
    }
    fold
}

/// How a routine went on one day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// Every occurrence that day done.
    Done,
    /// Some done (a half square).
    Some,
    /// None done.
    Missed,
    /// Nothing fell on that day.
    Off,
}

/// A routine's last days, oldest first. Routines with the same name but a
/// trailing number ("Work block 1" … "Work block 5") count as one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Streak {
    pub name: String,
    /// The first routine's first label, else [`blocks::NO_LABEL`].
    pub label: String,
    pub marks: Vec<Mark>,
}

impl Streak {
    /// Days with every occurrence done, and days with any.
    pub fn score(&self) -> (usize, usize) {
        (self.marks.iter().filter(|m| **m == Mark::Done).count(), self.marks.iter().filter(|m| **m != Mark::Off).count())
    }
}

/// Every routine's last `days` days up to `today`, in note order.
pub fn streaks(tasks: &[Arc<TaskEntry>], ledger: &dyn Ledger, today: &str, days: usize) -> Vec<Streak> {
    let from = add_days(today, 1 - days as i64);
    let all = occurrences_in(tasks, ledger, &from, today);
    let mut groups: Vec<(String, String, String)> = Vec::new(); // (key, name, label)
    for task in tasks.iter().filter(|t| t.rule.is_some()) {
        let title = display_title(&task.title);
        let name = blocks::stem(&title).trim().to_owned();
        let key = blocks::normal(&name);
        if key.is_empty() || groups.iter().any(|(k, _, _)| *k == key) {
            continue;
        }
        groups.push((key, name, task.labels.first().cloned().unwrap_or_else(|| blocks::NO_LABEL.into())));
    }
    groups
        .into_iter()
        .filter_map(|(key, name, label)| {
            let mine: Vec<&Occurrence> =
                all.iter().filter(|o| o.recurring && blocks::normal(blocks::stem(&display_title(&o.task.title))) == key).collect();
            let marks: Vec<Mark> = (0..days)
                .map(|i| {
                    let day = add_days(&from, i as i64);
                    let on: Vec<&&Occurrence> = mine.iter().filter(|o| o.date == day && !o.skipped).collect();
                    let done = on.iter().filter(|o| o.done).count();
                    match (on.len(), done) {
                        (0, _) => Mark::Off,
                        (n, d) if d == n => Mark::Done,
                        (_, 0) => Mark::Missed,
                        _ => Mark::Some,
                    }
                })
                .collect();
            marks.iter().any(|m| *m != Mark::Off).then_some(Streak { name, label, marks })
        })
        .collect()
}

/// Routines' occurrences on `day` that ended unchecked (before `now` on
/// `today`; a whole earlier day): "2 missed".
pub fn missed(occurrences: &[Occurrence], day: &str, today: &str, now: i64) -> Vec<Occurrence> {
    occurrences
        .iter()
        .filter(|o| {
            o.date == day
                && o.recurring
                && !o.done
                && !o.skipped
                && blocks::phase(o, today, now) == Phase::Past
                && (o.time.is_some() || day < today)
        })
        .cloned()
        .collect()
}

/// A block with room for a new task (Quick add's "Place it in a block").
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub occurrence: Occurrence,
    pub slot: BlockSlot,
    /// The block's minutes left after the open tasks placed in it (may be negative).
    pub free: i64,
    pub empty: bool,
    /// The task's length (or [`blocks::FALLBACK_LENGTH`]) fits in what's left.
    pub fits: bool,
}

/// What a new task is, for [`suggest_blocks`].
#[derive(Clone, Debug, Default)]
pub struct NewWork<'a> {
    /// Its day, when it has one: only that day's blocks; else today's and
    /// the next six days'.
    pub date: Option<&'a str>,
    pub length: Option<u32>,
    pub labels: &'a [String],
    /// Its project note.
    pub project: Option<&'a str>,
}

/// Blocks still to come whose routine matches the task: its label is one of
/// the task's or names its project, it fills from the task's project, or it
/// is written in that project's note. By day, those it fits
/// first, then by time; at most `limit`.
pub fn suggest_blocks(index: &TaskIndex, ledger: &dyn Ledger, work: &NewWork, today: &str, now: i64, limit: usize) -> Vec<Suggestion> {
    let (from, to) = match work.date {
        Some(day) => (day.to_owned(), day.to_owned()),
        None => (today.to_owned(), add_days(today, 6)),
    };
    if to.as_str() < today {
        return Vec::new();
    }
    let labels: Vec<String> = work.labels.iter().map(|l| l.to_lowercase()).collect();
    // The project's own name counts as a label ("#Japanese" in Quick add is
    // the project; its routines are labelled japanese).
    let project_name = work.project.and_then(|p| index.project(p)).map(|p| blocks::normal(p.name.rsplit('/').next().unwrap_or(&p.name)));
    let length = work.length.unwrap_or(blocks::FALLBACK_LENGTH) as i64;
    let mut found: Vec<Suggestion> = occurrences_in(&index.tasks, ledger, &from, &to)
        .into_iter()
        .filter(|o| blocks::is_block(o) && !o.skipped && !o.done && blocks::phase(o, today, now) != Phase::Past)
        .filter(|o| {
            let routine = &o.task;
            let by_label = routine
                .labels
                .iter()
                .any(|l| labels.contains(&l.to_lowercase()) || project_name.as_deref() == Some(blocks::normal(l).as_str()));
            let at_home = work.project == Some(routine.path.as_str()) && !index.project(&routine.path).is_some_and(|p| p.inbox);
            let by_project = work.project.is_some_and(|project| {
                blocks::fill_source(routine, index).is_some_and(|s| {
                    s.path.as_deref() == Some(project) || s.label.as_ref().is_some_and(|l| labels.contains(&l.to_lowercase()))
                })
            });
            by_label || by_project || at_home
        })
        .filter_map(|o| {
            let slot = blocks::slot_of(&o)?;
            let (start, end) = blocks::span(&o)?;
            let placed: Vec<Arc<TaskEntry>> = blocks::placed_in(&index.tasks, &slot).into_iter().filter(|t| !t.completed).collect();
            let free = (end - start) - i64::from(blocks::planned(&placed).0);
            Some(Suggestion { empty: placed.is_empty(), fits: free >= length, free, slot, occurrence: o })
        })
        .collect();
    found.sort_by(|a, b| {
        a.occurrence.date.cmp(&b.occurrence.date).then(b.fits.cmp(&a.fits)).then_with(|| a.occurrence.time.cmp(&b.occurrence.time))
    });
    found.truncate(limit);
    found
}

/// One label's blocks over some days, and how many have tasks placed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelBlocks {
    pub label: String,
    pub blocks: usize,
    pub with_tasks: usize,
}

/// Each label's blocks among `occurrences` with tasks placed in them, most
/// blocks first ([`blocks::NO_LABEL`] left out).
pub fn placed_by_label(occurrences: &[Occurrence], tasks: &[Arc<TaskEntry>], index: &TaskIndex) -> Vec<LabelBlocks> {
    let mut out: Vec<LabelBlocks> = Vec::new();
    for o in occurrences.iter().filter(|o| blocks::is_block(o) && !o.skipped) {
        let label = blocks::label_of(&o.task, index);
        if label == blocks::NO_LABEL {
            continue;
        }
        let placed = blocks::slot_of(o).is_some_and(|slot| tasks.iter().any(|t| t.block.as_ref() == Some(&slot)));
        match out.iter_mut().find(|l| l.label.eq_ignore_ascii_case(&label)) {
            Some(entry) => {
                entry.blocks += 1;
                entry.with_tasks += usize::from(placed);
            }
            None => out.push(LabelBlocks { label, blocks: 1, with_tasks: usize::from(placed) }),
        }
    }
    out.sort_by(|a, b| b.blocks.cmp(&a.blocks).then_with(|| a.label.cmp(&b.label)));
    out
}

/// A project's minutes on one day: its tasks placed in that day's blocks
/// (or dated that day), done and in all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectDay {
    pub day: String,
    pub done: u32,
    pub placed: u32,
}

/// The project note `path`'s week from `from` (7 days): each day's
/// estimates (no ⏱ counts as [`blocks::FALLBACK_LENGTH`]) of tasks placed
/// in a block of that day, or dated that day without one.
pub fn project_week(index: &TaskIndex, path: &str, from: &str) -> Vec<ProjectDay> {
    (0..7)
        .map(|i| {
            let day = add_days(from, i);
            let mine = index.tasks.iter().filter(|t| t.path == path && t.recurrence.is_none()).filter(|t| match &t.block {
                Some(slot) => slot.day == day,
                None => t.date.as_deref() == Some(day.as_str()) && t.duration.is_some(),
            });
            let (mut done, mut placed) = (0, 0);
            for task in mine {
                let length = task.duration.unwrap_or(blocks::FALLBACK_LENGTH);
                placed += length;
                if task.completed {
                    done += length;
                }
            }
            ProjectDay { day, done, placed }
        })
        .collect()
}

/// The routines that fill from the project note `path` ("Blocks that fill
/// from it"), in note order.
pub fn filling_from(index: &TaskIndex, path: &str) -> Vec<Arc<TaskEntry>> {
    index
        .tasks
        .iter()
        .filter(|t| t.is_routine() && blocks::fill_source(t, index).is_some_and(|s| s.path.as_deref() == Some(path)))
        .cloned()
        .collect()
}

/// Routine names joined as a reader would: "Work block 1–5" for a run of
/// numbered ones, else the names with commas.
pub fn routine_names(routines: &[Arc<TaskEntry>]) -> String {
    let titles: Vec<String> = routines.iter().map(|t| display_title(&t.title)).collect();
    let mut stems: Vec<(String, Vec<u32>)> = Vec::new();
    for title in &titles {
        let stem = blocks::stem(title).trim().to_owned();
        let number = title[stem.len()..].trim().parse::<u32>().ok();
        match stems.iter_mut().find(|(s, _)| *s == stem) {
            Some((_, numbers)) => numbers.extend(number),
            None => stems.push((stem, number.into_iter().collect())),
        }
    }
    stems
        .into_iter()
        .map(|(stem, mut numbers)| {
            numbers.sort_unstable();
            match numbers.as_slice() {
                [] => stem,
                [one] => format!("{stem} {one}"),
                [first, .., last] if (*last - *first) as usize + 1 == numbers.len() => format!("{stem} {first}–{last}"),
                all => format!("{stem} {}", all.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")),
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{Change, LedgerIndex, TaskData, with_completion, with_exception};

    const DAY: &str = "2026-11-05";
    const AT: &str = "2026-11-05T20:00:00.000Z";
    const ROUTINES: &str = "- [ ] Work block 1 #work ⏰ 10:15 ⏱ 1h 🔁 every day 📅 2026-11-01 🆔 wk1\n\
- [ ] Work block 2 #work ⏰ 11:15 ⏱ 1h 🔁 every day 📅 2026-11-01 🆔 wk2\n\
- [ ] Interview prep 1 #interview ⏰ 14:20 ⏱ 1h 🔁 every day 📅 2026-11-01 🆔 iv1\n\
- [ ] Interview prep 2 #interview ⏰ 15:20 ⏱ 1h 🔁 every day 📅 2026-11-01 🆔 iv2\n\
- [ ] Dinner ⏰ 19:20 ⏱ 35m 🔁 every day 📅 2026-11-01 🆔 din\n";
    const PREP: &str = "- [ ] Course Schedule II ⏱ 30m 🧱 iv2 2026-11-06 🆔 cs2\n- [ ] Mock interview ⏱ 1h 📅 2026-11-06 🆔 mock\n- [x] Old one ⏱ 20m 🧱 iv1 2026-11-04 ✅ 2026-11-04 🆔 old\n";
    const HOME: &str = "- [ ] Dentist 📅 2026-11-05 ⏰ 15:00 ⏱ 1h 🆔 den\n- [ ] Pay rent 📅 2026-11-05 🆔 rent\n";

    fn index() -> TaskIndex {
        TaskIndex::from_contents(
            "Tasks",
            &[
                ("Tasks/Weekdays.md".into(), ROUTINES.into()),
                ("Tasks/Interview prep.md".into(), PREP.into()),
                ("Tasks/Home.md".into(), HOME.into()),
            ],
        )
    }

    #[test]
    fn summarises_a_day_by_label() {
        let index = index();
        let data = with_completion(&TaskData::default(), "wk1", DAY, AT);
        let data = with_exception(&data, "din", DAY, Some(Change::Skip), AT);
        let ledger = LedgerIndex::new(&data);
        let plans = day_plans(&index.tasks, &index, &ledger, DAY, 2, DAY, 10 * 60);
        let today = &plans[0];
        assert_eq!(today.day, DAY);
        assert_eq!((today.routines, today.skipped), (4, 1));
        // Work: 2 h planned, block 1 done; the dentist (no label) counts too.
        assert_eq!(today.labels.iter().find(|l| l.label == "work").map(|l| (l.done, l.planned)), Some((60, 120)));
        assert_eq!(today.labels.last().map(|l| (l.label.as_str(), l.planned)), Some((blocks::NO_LABEL, 60)));
        assert_eq!(today.planned, 120 + 120 + 60);
        // One-offs: timed first, then untimed.
        assert_eq!(today.one_offs.iter().map(|o| o.task.id.as_deref().unwrap()).collect::<Vec<_>>(), ["den", "rent"]);
        assert!(today.share_done() > 0.19 && today.share_done() < 0.21, "{}", today.share_done());
        assert_eq!(plans[1].routines, 5);
    }

    #[test]
    fn folds_a_days_routines_and_finds_the_missed() {
        let index = index();
        let ledger = LedgerIndex::new(&with_completion(&TaskData::default(), "wk1", "2026-11-06", AT));
        let all = occurrences_in(&index.tasks, &ledger, "2026-11-06", "2026-11-06");
        let fold = fold_routines(&all, &index.tasks, "2026-11-06");
        assert_eq!(fold, RoutineFold { blocks: 5, minutes: 4 * 60 + 35, with_tasks: 1, done: 1 });
        // Today at 16:30: four blocks have ended, one was checked off.
        let ledger = LedgerIndex::new(&with_completion(&TaskData::default(), "wk1", DAY, AT));
        let today = occurrences_in(&index.tasks, &ledger, DAY, DAY);
        let gone: Vec<String> = missed(&today, DAY, DAY, 16 * 60 + 30).iter().map(|o| o.task.id.clone().unwrap()).collect();
        assert_eq!(gone, ["wk2", "iv1", "iv2"]);
    }

    #[test]
    fn counts_streaks_with_half_days() {
        let index = index();
        let mut data = TaskData::default();
        for day in ["2026-11-03", "2026-11-04", "2026-11-05"] {
            data = with_completion(&data, "wk1", day, AT);
            data = with_completion(&data, "wk2", day, AT);
        }
        data = with_completion(&data, "iv1", "2026-11-04", AT);
        data = with_exception(&data, "din", "2026-11-04", Some(Change::Skip), AT);
        let ledger = LedgerIndex::new(&data);
        let found = streaks(&index.tasks, &ledger, DAY, 5);
        let names: Vec<&str> = found.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Work block", "Interview prep", "Dinner"], "numbered routines count as one");
        let work = &found[0];
        assert_eq!(work.marks, [Mark::Missed, Mark::Missed, Mark::Done, Mark::Done, Mark::Done]);
        assert_eq!(work.score(), (3, 5));
        assert_eq!(work.label, "work");
        assert_eq!(found[1].marks[3], Mark::Some, "one of two interview blocks done is half a day");
        assert_eq!(found[2].marks[3], Mark::Off, "a skipped day doesn't count");
    }

    #[test]
    fn suggests_blocks_with_room() {
        let index = index();
        let ledger = LedgerIndex::new(&TaskData::default());
        let labels = vec!["interview".to_owned()];
        let work = NewWork { date: Some("2026-11-06"), length: Some(60), labels: &labels, project: None };
        let found = suggest_blocks(&index, &ledger, &work, DAY, 16 * 60, 4);
        let rows: Vec<(String, i64, bool, bool)> = found.iter().map(|s| (s.slot.routine.clone(), s.free, s.empty, s.fits)).collect();
        assert_eq!(rows, [("iv1".to_owned(), 60, true, true), ("iv2".to_owned(), 30, false, false)], "an empty block that fits first");
        // Without a date: the coming days' blocks (today's have ended by 16:30).
        let work = NewWork { date: None, length: Some(30), labels: &labels, project: None };
        let found = suggest_blocks(&index, &ledger, &work, DAY, 16 * 60 + 30, 3);
        assert_eq!(
            found.iter().map(|s| (s.slot.routine.as_str(), s.slot.day.as_str())).collect::<Vec<_>>(),
            [("iv1", "2026-11-06"), ("iv2", "2026-11-06"), ("iv1", "2026-11-07")]
        );
        // A project the routines fill from finds them without a label.
        let work = NewWork { date: Some("2026-11-06"), length: None, labels: &[], project: Some("Tasks/Interview prep.md") };
        assert_eq!(suggest_blocks(&index, &ledger, &work, DAY, 0, 4).len(), 2);
        // A routine labelled like the project ("#Interview prep" typed as the project).
        let work = NewWork { date: Some("2026-11-06"), length: None, labels: &[], project: Some("Tasks/Weekdays.md") };
        assert_eq!(suggest_blocks(&index, &ledger, &work, DAY, 0, 9).len(), 5, "routines in the project's own note");
        // Nothing matches: no suggestions; a past day: none.
        assert!(
            suggest_blocks(
                &index,
                &ledger,
                &NewWork { date: Some(DAY), length: None, labels: &[], project: Some("Tasks/Home.md") },
                DAY,
                0,
                4
            )
            .is_empty()
        );
        assert!(
            suggest_blocks(&index, &ledger, &NewWork { date: Some("2026-11-01"), length: None, labels: &labels, project: None }, DAY, 0, 4)
                .is_empty()
        );
    }

    #[test]
    fn totals_a_projects_week_and_its_blocks() {
        let index = index();
        let week = project_week(&index, "Tasks/Interview prep.md", "2026-11-01");
        let day = |d: &str| week.iter().find(|w| w.day == d).map(|w| (w.done, w.placed));
        assert_eq!(day("2026-11-04"), Some((20, 20)));
        assert_eq!(day("2026-11-06"), Some((0, 30 + 60)));
        assert_eq!(day("2026-11-05"), Some((0, 0)));
        let ledger = LedgerIndex::new(&TaskData::default());
        let all = occurrences_in(&index.tasks, &ledger, "2026-11-04", "2026-11-06");
        let placed = placed_by_label(&all, &index.tasks, &index);
        assert_eq!(
            placed.iter().find(|p| p.label == "interview"),
            Some(&LabelBlocks { label: "interview".into(), blocks: 6, with_tasks: 2 })
        );
        assert!(!placed.iter().any(|p| p.label == blocks::NO_LABEL));
        let fills = filling_from(&index, "Tasks/Interview prep.md");
        assert_eq!(fills.iter().map(|t| t.id.as_deref().unwrap()).collect::<Vec<_>>(), ["iv1", "iv2"]);
        assert_eq!(routine_names(&fills), "Interview prep 1–2");
        assert_eq!(routine_names(&[index.by_id["wk1"].clone()]), "Work block 1");
    }
}
