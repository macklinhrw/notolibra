//! Blocks hold the work (docs/tasks.md → Redesign, November 5, 2026): a
//! **block** is one day's occurrence of a timed routine, and a task can be
//! placed in it (`🧱 <routine id> <day>` on the task's line, [`BlockSlot`]).
//! Today's timeline draws each block with its placed tasks, fills an empty
//! one from its project, and totals each label's time.
//!
//! A placement names the occurrence's own date (the ledger's key for it),
//! not where it falls, so moving or retiming that day's occurrence keeps
//! its tasks.

use crate::document::TaskEntry;
use crate::index::TaskIndex;
use crate::layout::minutes_of;
use crate::ledger::Ledger;
use crate::occurrences::{Occurrence, open_date};
use crate::task::BlockSlot;
use std::sync::Arc;

/// How long a block with no ⏱ lasts, as the calendar draws it.
pub const FALLBACK_LENGTH: u32 = 30;

/// A block: one day's occurrence of a timed routine with an id.
pub fn is_block(occurrence: &Occurrence) -> bool {
    occurrence.recurring && occurrence.time.is_some() && occurrence.task.id.is_some()
}

/// The slot a task placed in this occurrence names.
pub fn slot_of(occurrence: &Occurrence) -> Option<BlockSlot> {
    is_block(occurrence).then(|| BlockSlot::new(occurrence.task.id.as_deref().unwrap_or_default(), &occurrence.day))
}

/// Start and end, in minutes from midnight.
pub fn span(occurrence: &Occurrence) -> Option<(i64, i64)> {
    let start = minutes_of(occurrence.time.as_deref()?);
    Some((start, start + i64::from(occurrence.duration.unwrap_or(FALLBACK_LENGTH))))
}

/// The tasks placed in `slot`, in note order (done ones too).
pub fn placed_in(tasks: &[Arc<TaskEntry>], slot: &BlockSlot) -> Vec<Arc<TaskEntry>> {
    tasks.iter().filter(|t| t.block.as_ref() == Some(slot)).cloned().collect()
}

/// Tasks placed in `routine`'s blocks from `day` on: what follows a
/// routine when "this and following" gives it a new id.
pub fn placed_from(tasks: &[Arc<TaskEntry>], routine: &str, day: &str) -> Vec<crate::document::TaskRef> {
    tasks
        .iter()
        .filter(|t| t.block.as_ref().is_some_and(|b| b.routine == routine && b.day.as_str() >= day))
        .map(|t| t.reference())
        .collect()
}

/// The planned minutes of `tasks` (their ⏱), and how many have none.
pub fn planned(tasks: &[Arc<TaskEntry>]) -> (u32, usize) {
    tasks.iter().fold((0, 0), |(sum, none), t| match t.duration {
        Some(d) => (sum + d, none),
        None => (sum, none + 1),
    })
}

/// Minutes the open tasks' estimates run past the block's end, if they do.
pub fn over_by(length: u32, tasks: &[Arc<TaskEntry>]) -> Option<u32> {
    let open: Vec<Arc<TaskEntry>> = tasks.iter().filter(|t| !t.completed).cloned().collect();
    let (minutes, _) = planned(&open);
    (minutes > length).then(|| minutes - length)
}

/// Where a block stands against the clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Past,
    Now,
    Next,
}

/// `now`: minutes from midnight on `today`.
pub fn phase(occurrence: &Occurrence, today: &str, now: i64) -> Phase {
    let Some((start, end)) = span(occurrence) else { return Phase::Next };
    match occurrence.date.as_str().cmp(today) {
        std::cmp::Ordering::Less => Phase::Past,
        std::cmp::Ordering::Greater => Phase::Next,
        _ if end <= now => Phase::Past,
        _ if start <= now => Phase::Now,
        _ => Phase::Next,
    }
}

/// A finished block's one line: what got done.
pub fn summary(occurrence: &Occurrence, placed: &[Arc<TaskEntry>]) -> String {
    if !placed.is_empty() {
        let done = placed.iter().filter(|t| t.completed).count();
        return format!("{done} of {} task{} done", placed.len(), if placed.len() == 1 { "" } else { "s" });
    }
    if occurrence.done { "Done".into() } else { "Not checked off".into() }
}

pub(crate) fn normal(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A routine's title without a trailing number ("Interview prep 3" → "Interview prep").
pub fn stem(title: &str) -> &str {
    let trimmed = title.trim_end_matches(|c: char| c.is_ascii_digit() || c == '–' || c == '-' || c.is_whitespace());
    if trimmed.is_empty() { title } else { trimmed }
}

/// Where an empty block's work comes from ("Fill from <name>").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FillSource {
    /// What the button names.
    pub name: String,
    /// The project note whose open tasks fill it.
    pub path: Option<String>,
    /// Tasks with this label fill it too.
    pub label: Option<String>,
}

/// `routine`'s source of work: the project named like its first label or
/// its title (without a trailing number), and the tasks with its first
/// label. `None` when neither names anything.
pub fn fill_source(routine: &TaskEntry, index: &TaskIndex) -> Option<FillSource> {
    let label = routine.labels.first().cloned();
    let title = crate::task::display_title(&routine.title);
    let names = label.iter().map(String::as_str).chain([stem(&title)]).map(normal).filter(|n| !n.is_empty()).collect::<Vec<_>>();
    let project = index.projects.iter().filter(|p| p.exists && !p.inbox && p.path != routine.path).find(|p| {
        let leaf = p.name.rsplit('/').next().unwrap_or(&p.name);
        names.contains(&normal(leaf))
    });
    match (project, label) {
        (Some(project), label) => Some(FillSource {
            name: project.name.rsplit('/').next().unwrap_or(&project.name).to_owned(),
            path: Some(project.path.clone()),
            label,
        }),
        (None, Some(label)) => Some(FillSource { name: format!("#{label}"), path: None, label: Some(label) }),
        (None, None) => None,
    }
}

/// Open to-dos that can go in a block on `day`: not repeating, not timed,
/// dated on or before `day` or undated, and not placed in a block of
/// `day` or later. Sub-tasks go with their parent.
fn placeable(task: &TaskEntry, ledger: &dyn Ledger, day: &str, today: &str) -> bool {
    if task.completed || task.recurrence.is_some() || task.time.is_some() || task.parent.is_some() {
        return false;
    }
    if task.block.as_ref().is_some_and(|b| b.day.as_str() >= day.min(today)) {
        return false;
    }
    open_date(task, ledger, today).is_none_or(|date| date.as_str() <= day)
}

/// `source`'s open tasks for a block on `day`: by priority, then date
/// (undated last), then where they are in their notes.
pub fn fill_candidates(index: &TaskIndex, ledger: &dyn Ledger, source: &FillSource, day: &str, today: &str) -> Vec<Arc<TaskEntry>> {
    let label = source.label.as_deref().map(str::to_lowercase);
    let mut found: Vec<Arc<TaskEntry>> = index
        .tasks
        .iter()
        .filter(|t| {
            source.path.as_deref() == Some(t.path.as_str())
                || label.as_ref().is_some_and(|l| t.labels.iter().any(|x| x.to_lowercase() == *l))
        })
        .filter(|t| placeable(t, ledger, day, today))
        .cloned()
        .collect();
    found.sort_by(|a, b| {
        a.priority.cmp(&b.priority).then_with(|| a.date.as_deref().unwrap_or("9999").cmp(b.date.as_deref().unwrap_or("9999")))
    });
    found
}

/// **Fill from <project>**: candidates in order while their estimates fit
/// the room left (a task without ⏱ counts as [`FALLBACK_LENGTH`]); a
/// candidate that doesn't fit is passed over for a smaller one. With
/// nothing that fits, the first alone.
pub fn fill(candidates: &[Arc<TaskEntry>], room: u32) -> Vec<Arc<TaskEntry>> {
    let mut chosen = Vec::new();
    let mut used = 0;
    for task in candidates {
        let length = task.duration.unwrap_or(FALLBACK_LENGTH);
        if used + length <= room {
            used += length;
            chosen.push(task.clone());
        }
        if used >= room {
            break;
        }
    }
    if chosen.is_empty()
        && let Some(first) = candidates.first()
    {
        chosen.push(first.clone());
    }
    chosen
}

/// Today's open to-dos and overdue ones not yet placed in a block from
/// today on ("Not yet placed").
pub fn unplaced(index: &TaskIndex, ledger: &dyn Ledger, today: &str) -> Vec<Arc<TaskEntry>> {
    let mut found: Vec<Arc<TaskEntry>> =
        index.tasks.iter().filter(|t| placeable(t, ledger, today, today) && open_date(t, ledger, today).is_some()).cloned().collect();
    found.sort_by(|a, b| a.date.cmp(&b.date).then_with(|| a.priority.cmp(&b.priority)));
    found
}

/// One label's time today: minutes done of minutes planned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelTime {
    pub label: String,
    pub done: u32,
    pub planned: u32,
}

/// The group for tasks with no label ("Time left today" lists it last).
pub const NO_LABEL: &str = "No label";

/// What a block counts under: its first label, else [`NO_LABEL`]. Never
/// its project, so the rail lists labels only.
pub fn label_of(task: &TaskEntry, _index: &TaskIndex) -> String {
    task.labels.first().cloned().unwrap_or_else(|| NO_LABEL.into())
}

/// Each label's planned minutes over the day's timed occurrences (skipped
/// ones aside), and how many are done: a done occurrence's whole length,
/// and the time elapsed of the one under way (`now`, minutes on `today`).
/// Most planned first.
pub fn label_times(occurrences: &[Occurrence], index: &TaskIndex, today: &str, now: i64) -> Vec<LabelTime> {
    let mut times: Vec<LabelTime> = Vec::new();
    for occurrence in occurrences.iter().filter(|o| !o.skipped && o.time.is_some()) {
        let Some((start, end)) = span(occurrence) else { continue };
        let length = (end - start).max(0) as u32;
        let done = if occurrence.done {
            length
        } else if phase(occurrence, today, now) == Phase::Now {
            (now - start).clamp(0, length as i64) as u32
        } else {
            0
        };
        let label = label_of(&occurrence.task, index);
        match times.iter_mut().find(|t| t.label.to_lowercase() == label.to_lowercase()) {
            Some(time) => {
                time.planned += length;
                time.done += done;
            }
            None => times.push(LabelTime { label, done, planned: length }),
        }
    }
    times.sort_by(|a, b| {
        (a.label == NO_LABEL).cmp(&(b.label == NO_LABEL)).then_with(|| b.planned.cmp(&a.planned)).then_with(|| a.label.cmp(&b.label))
    });
    times
}

/// How many theme roles labels are coloured with (accent, note link,
/// warning, success, muted; docs/design-system.md).
pub const LABEL_ROLES: usize = 5;

/// A label's role, the same every time for the same label (ignoring case).
pub fn label_slot(label: &str) -> usize {
    // FNV-1a: stable across runs and builds, unlike std's hasher.
    let hash = label.to_lowercase().bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3));
    (hash % LABEL_ROLES as u64) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{LedgerIndex, TaskData, with_completion};
    use crate::occurrences::occurrences_in;

    const DAY: &str = "2026-11-05";
    const ROUTINES: &str = "- [ ] Interview prep 2 #interview ⏰ 15:20 ⏱ 1h 🔁 every day 📅 2026-11-05 🆔 iv2\n\
- [ ] Interview prep 3 #interview ⏰ 16:20 ⏱ 1h 🔁 every day 📅 2026-11-05 🆔 iv3\n\
- [ ] Work block 3 #work ⏰ 18:15 ⏱ 1h 🔁 every day 📅 2026-11-05 🆔 wk3\n\
- [ ] Dinner ⏰ 19:20 ⏱ 35m 🔁 every day 📅 2026-11-05 🆔 din\n";
    const PREP: &str = "- [ ] Course Schedule II ⏱ 25m 🧱 iv2 2026-11-05 📅 2026-11-05 🆔 cs2\n\
- [ ] Network Delay Time ⏱ 30m 🧱 iv2 2026-11-05 ⏫ 🆔 net\n\
- [ ] Rate limiter mock ⏱ 1h 🔼 🆔 mock\n\
- [ ] Review missed practice ⏱ 10m 🔺 📅 2026-11-04 🆔 rev\n\
- [ ] Graph notes ⏱ 20m 🆔 gn\n\
- [ ] Later thing ⏱ 10m 📅 2026-11-09 🆔 lat\n";
    const WORK: &str = "- [ ] Redesign mockups #work ⏱ 45m 🧱 wk3 2026-11-05 ⏫ 🆔 mk\n- [ ] Budget bar #work ⏱ 30m 🧱 wk3 2026-11-05 🆔 bb\n- [ ] Hover lag #work 📅 2026-11-04 🆔 hv\n";

    fn index() -> TaskIndex {
        TaskIndex::from_contents(
            "Tasks",
            &[
                ("Tasks/Weekdays.md".into(), ROUTINES.into()),
                ("Tasks/Interview prep.md".into(), PREP.into()),
                ("Tasks/Notolibra.md".into(), WORK.into()),
            ],
        )
    }

    fn day_of(index: &TaskIndex, data: &TaskData) -> Vec<Occurrence> {
        occurrences_in(&index.tasks, &LedgerIndex::new(data), DAY, DAY)
    }

    #[test]
    fn blocks_hold_their_placed_tasks() {
        let index = index();
        let day = day_of(&index, &TaskData::default());
        let iv2 = day.iter().find(|o| o.task.id.as_deref() == Some("iv2")).unwrap();
        assert!(is_block(iv2));
        let slot = slot_of(iv2).unwrap();
        let placed = placed_in(&index.tasks, &slot);
        assert_eq!(placed.iter().map(|t| t.id.as_deref().unwrap()).collect::<Vec<_>>(), ["cs2", "net"]);
        assert_eq!(planned(&placed), (55, 0));
        assert_eq!(over_by(60, &placed), None);
        let wk3 = day.iter().find(|o| o.task.id.as_deref() == Some("wk3")).unwrap();
        assert_eq!(over_by(60, &placed_in(&index.tasks, &slot_of(wk3).unwrap())), Some(15));
        assert_eq!(phase(iv2, DAY, 16 * 60 + 12), Phase::Now);
        assert_eq!(phase(iv2, DAY, 17 * 60), Phase::Past);
        assert_eq!(phase(wk3, DAY, 16 * 60), Phase::Next);
        assert_eq!(summary(iv2, &placed), "0 of 2 tasks done");
        // A moved occurrence keeps its day, so it keeps its tasks.
        let data = crate::ledger::with_exception(
            &TaskData::default(),
            "iv2",
            DAY,
            Some(crate::ledger::Change::Move { date: None, time: Some("15:40".into()), duration: Some(90) }),
            "2026-11-05T20:00:00.000Z",
        );
        let moved = day_of(&index, &data).into_iter().find(|o| o.task.id.as_deref() == Some("iv2")).unwrap();
        assert_eq!((moved.time.as_deref(), slot_of(&moved)), (Some("15:40"), Some(slot)));
    }

    #[test]
    fn fills_an_empty_block_from_its_project() {
        let index = index();
        let ledger = LedgerIndex::new(&TaskData::default());
        let iv3 = index.by_id["iv3"].clone();
        let source = fill_source(&iv3, &index).unwrap();
        assert_eq!(
            (source.name.as_str(), source.path.as_deref(), source.label.as_deref()),
            ("Interview prep", Some("Tasks/Interview prep.md"), Some("interview"))
        );
        // Priority first, then date; placed, later-dated and finished ones out.
        let candidates = fill_candidates(&index, &ledger, &source, DAY, DAY);
        assert_eq!(candidates.iter().map(|t| t.id.as_deref().unwrap()).collect::<Vec<_>>(), ["rev", "mock", "gn"]);
        assert_eq!(fill(&candidates, 60).iter().map(|t| t.id.as_deref().unwrap()).collect::<Vec<_>>(), ["rev", "gn"]);
        assert_eq!(fill(&candidates, 90).iter().map(|t| t.id.as_deref().unwrap()).collect::<Vec<_>>(), ["rev", "mock", "gn"]);
        assert_eq!(fill(&candidates[1..2], 30).len(), 1, "nothing fits: the first alone");
        // A label with no project of its name fills from the label.
        let wk3 = index.by_id["wk3"].clone();
        let work = fill_source(&wk3, &index).unwrap();
        assert_eq!((work.name.as_str(), work.path.as_deref(), work.label.as_deref()), ("#work", None, Some("work")));
        assert_eq!(fill_candidates(&index, &ledger, &work, DAY, DAY).iter().map(|t| t.id.as_deref().unwrap()).collect::<Vec<_>>(), ["hv"]);
        assert_eq!(fill_source(&index.by_id["din"], &index), None);
        // Not yet placed: today's and overdue to-dos without a block.
        assert_eq!(unplaced(&index, &ledger, DAY).iter().map(|t| t.id.as_deref().unwrap()).collect::<Vec<_>>(), ["rev", "hv"]);
    }

    #[test]
    fn totals_each_labels_time() {
        let index = index();
        let data = with_completion(&TaskData::default(), "iv2", DAY, "2026-11-05T23:20:00.000Z");
        let day = day_of(&index, &data);
        let times = label_times(&day, &index, DAY, 16 * 60 + 50);
        assert_eq!(times[0], LabelTime { label: "interview".into(), done: 60 + 30, planned: 120 });
        assert!(times.contains(&LabelTime { label: "work".into(), done: 0, planned: 60 }));
        // Unlabelled blocks count under "No label", listed last, never under their project.
        assert_eq!(times.last(), Some(&LabelTime { label: NO_LABEL.into(), done: 0, planned: 35 }), "{times:?}");
        assert!(!times.iter().any(|t| t.label == "Weekdays"), "{times:?}");
        // Skipped occurrences don't count.
        let skipped = crate::ledger::with_exception(&data, "wk3", DAY, Some(crate::ledger::Change::Skip), "2026-11-05T23:21:00.000Z");
        assert!(!label_times(&day_of(&index, &skipped), &index, DAY, 0).iter().any(|t| t.label == "work"));
    }

    #[test]
    fn label_colours_are_stable() {
        assert_eq!(label_slot("work"), label_slot("Work"));
        assert!(label_slot("interview") < LABEL_ROLES);
        let slots: std::collections::HashSet<usize> =
            ["work", "interview", "japanese", "health", "care", "meal", "home"].iter().map(|l| label_slot(l)).collect();
        assert!(slots.len() >= 3, "labels spread over the roles: {slots:?}");
    }
}
