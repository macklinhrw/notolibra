//! Re-planning with chat is a diff you review (docs/tasks.md → Redesign,
//! November 5, 2026). The chat's Tasks tools that change *when* something
//! happens, or what a block holds, don't change anything: they add rows to
//! a **proposal**. The user sees each row in the schedule (its old place
//! dashed, its new one numbered) and in the chat's card, leaves rows out,
//! and applies the rest as one step of undo history, or discards it.
//!
//! **One pending proposal, stacked.** There is one pending proposal per
//! vault. The chat that made it adds to it, in this turn or a later one
//! (a newer change to the same occurrence or task replaces its row and
//! keeps its number); another chat's changes are refused until the user
//! applies or discards it. Applying or discarding leaves an [`Outcome`],
//! which the chat that made it reads at its next message.
//!
//! Proposals live in memory: quitting the app discards a pending one.

use crate::actions::Actions;
use crate::document::{Placement, TaskRef};
use crate::task::{BlockSlot, NewTask, TaskPatch};

/// What applying a row does, through the applet's own actions.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Action {
    /// One day of a routine moved or retimed (`date`, `time`, `duration`),
    /// or put back on its routine (`None`).
    Occurrence { task: TaskRef, day: String, to: Option<(Option<String>, Option<String>, Option<u32>)> },
    /// One day of a routine skipped, or restored.
    Skip { task: TaskRef, day: String, skipped: bool },
    /// The task itself (every day, for a routine).
    Update { task: TaskRef, patch: TaskPatch, notes: Option<String> },
    /// A routine from `day` on.
    Following {
        task: TaskRef,
        day: String,
        patch: TaskPatch,
        /// Tasks placed in its blocks from `day` on, moved to the new series.
        #[serde(default)]
        placed: Vec<TaskRef>,
    },
    /// A day back to its routines: these skips restored, every move undone.
    ResetDay { day: String, restore: Vec<(TaskRef, String)> },
    /// A new dated or timed task, or routine; `create` names a project to
    /// create first.
    Add { path: String, create: Option<String>, section: Option<String>, task: NewTask, notes: String },
    /// A task placed in a block, or taken out.
    Place { task: TaskRef, slot: Option<BlockSlot>, recurring: bool },
}

impl Action {
    fn run(&self, actions: &mut Actions) -> Result<(), String> {
        match self {
            Action::Occurrence { task, day, to } => actions.reschedule(task, day, to.clone()),
            Action::Skip { task, day, skipped } => actions.skip(task, day, *skipped),
            Action::Update { task, patch, notes } => actions.update(task, patch, notes.as_deref()),
            Action::Following { task, day, patch, placed } => actions.split(task, day, patch, placed),
            Action::ResetDay { day, restore } => {
                for (task, on) in restore {
                    actions.skip(task, on, false)?;
                }
                actions.reset_day(day)
            }
            Action::Add { path, create, section, task, notes } => {
                let path = match create {
                    Some(name) => actions.create_project(name)?,
                    None => path.clone(),
                };
                actions.add(&path, &Placement::section(section.as_deref()), task, notes)
            }
            Action::Place { task, slot, recurring } => actions.place(task, slot.as_ref(), *recurring),
        }
    }
}

/// A block's place on a day: its date, start (minutes from midnight) and
/// length; no start for an all-day task.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Span {
    pub date: String,
    pub start: Option<i64>,
    pub length: u32,
}

impl Span {
    pub fn timed(date: &str, time: Option<&str>, length: Option<u32>) -> Span {
        Span { date: date.to_owned(), start: time.map(crate::layout::minutes_of), length: length.unwrap_or(crate::blocks::FALLBACK_LENGTH) }
    }

    pub fn end(&self) -> Option<i64> {
        self.start.map(|s| s + i64::from(self.length))
    }

    /// "3:20–4:20" (the schedule's), or "all day".
    pub fn short(&self) -> String {
        let clock = |m: i64| {
            let (h, m) = (m.rem_euclid(24 * 60) / 60, m.rem_euclid(60));
            format!("{}:{m:02}", if h % 12 == 0 { 12 } else { h % 12 })
        };
        match (self.start, self.end()) {
            (Some(start), Some(end)) => format!("{}–{}", clock(start), clock(end)),
            _ => "all day".into(),
        }
    }

    /// "15:20–16:20 on 2026-11-05" (the chat's).
    pub fn wire(&self) -> String {
        let clock = |m: i64| crate::layout::time_of(m.min(24 * 60 - 1));
        match (self.start, self.end()) {
            (Some(start), Some(end)) => format!("{}–{} on {}", clock(start), clock(end), self.date),
            _ => format!("all day on {}", self.date),
        }
    }
}

/// One numbered row.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Change {
    pub number: usize,
    /// What the row changes: a later row for the same key replaces it.
    pub key: String,
    pub title: String,
    /// Where it was and where it goes (`None`: not on the schedule).
    pub was: Option<Span>,
    pub now: Option<Span>,
    /// The rest of the row's line ("this day only", "new", "skipped").
    pub note: String,
    /// The occurrence key (`Occurrence::key`) whose block the schedule
    /// draws dashed as its old place.
    pub occurrence: Option<String>,
    /// Checked rows are applied.
    pub included: bool,
    pub action: Action,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Proposal {
    pub id: String,
    /// The chat that made it (`None`: the developer screen or a check).
    pub chat: Option<String>,
    /// The Planning rules entry the agent followed, as it named it.
    pub rule: Option<String>,
    pub changes: Vec<Change>,
}

/// What became of a proposal.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Outcome {
    Applied {
        count: usize,
    },
    /// Some rows were left out: their numbers and titles.
    Partly {
        applied: usize,
        left_out: Vec<(usize, String)>,
    },
    Discarded,
    Failed(String),
}

impl Outcome {
    /// What the chat reads at its next message.
    pub fn describe(&self, id: &str) -> String {
        match self {
            Outcome::Applied { count } => {
                format!("The user applied all {count} of your proposed task change{} ({id}).", if *count == 1 { "" } else { "s" })
            }
            Outcome::Partly { applied, left_out } => format!(
                "The user applied {applied} of your proposed task changes ({id}) and left out {}.",
                left_out.iter().map(|(n, t)| format!("#{n} {t}")).collect::<Vec<_>>().join(", ")
            ),
            Outcome::Discarded => format!("The user discarded your proposed task changes ({id}); nothing changed."),
            Outcome::Failed(error) => format!("Applying your proposed task changes ({id}) failed, so nothing changed: {error}"),
        }
    }

    /// The card's last line once it's settled.
    pub fn label(&self) -> String {
        match self {
            Outcome::Applied { count } => format!("Applied {count}"),
            Outcome::Partly { applied, left_out } => format!("Applied {applied}, left out {}", left_out.len()),
            Outcome::Discarded => "Discarded · nothing changed".into(),
            Outcome::Failed(error) => format!("Not applied: {error}"),
        }
    }
}

/// A row to add (its number comes from the proposal).
pub struct New {
    pub key: String,
    pub title: String,
    pub was: Option<Span>,
    pub now: Option<Span>,
    pub note: String,
    pub occurrence: Option<String>,
    pub action: Action,
}

impl Proposal {
    pub fn new(id: &str, chat: Option<&str>) -> Proposal {
        Proposal { id: id.to_owned(), chat: chat.map(str::to_owned), rule: None, changes: Vec::new() }
    }

    /// Adds a row, or replaces the row with the same key (keeping its
    /// number and its old place); its number.
    pub fn add(&mut self, row: New) -> usize {
        if let Some(known) = self.changes.iter_mut().find(|c| c.key == row.key) {
            known.title = row.title;
            known.now = row.now;
            known.note = row.note;
            known.action = row.action;
            known.included = true;
            if known.was.is_none() {
                known.was = row.was;
            }
            if known.occurrence.is_none() {
                known.occurrence = row.occurrence;
            }
            return known.number;
        }
        let number = self.changes.iter().map(|c| c.number).max().unwrap_or(0) + 1;
        self.changes.push(Change {
            number,
            key: row.key,
            title: row.title,
            was: row.was,
            now: row.now,
            note: row.note,
            occurrence: row.occurrence,
            included: true,
            action: row.action,
        });
        number
    }

    pub fn included(&self) -> usize {
        self.changes.iter().filter(|c| c.included).count()
    }

    /// Leaves a row out, or takes it back in.
    pub fn set_included(&mut self, number: usize, included: bool) -> bool {
        match self.changes.iter_mut().find(|c| c.number == number) {
            Some(change) if change.included != included => {
                change.included = included;
                true
            }
            _ => false,
        }
    }

    pub fn change_for(&self, occurrence: &str) -> Option<&Change> {
        self.changes.iter().find(|c| c.occurrence.as_deref() == Some(occurrence))
    }

    /// The step's label in undo history.
    pub fn label(&self) -> String {
        let count = self.included();
        format!("chat’s {count} proposed change{}", if count == 1 { "" } else { "s" })
    }
}

/// Applies the checked rows, in number order, as one step of undo history
/// (all or none: a row that fails undoes the others). The outcome.
pub fn apply(actions: &mut Actions, proposal: &Proposal) -> Outcome {
    let mut rows: Vec<&Change> = proposal.changes.iter().filter(|c| c.included).collect();
    rows.sort_by_key(|c| c.number);
    if rows.is_empty() {
        return Outcome::Discarded;
    }
    let result = actions.group(&proposal.label(), |inner| {
        for row in &rows {
            row.action.run(inner).map_err(|error| format!("#{} {}: {error}", row.number, row.title))?;
        }
        Ok(())
    });
    match result {
        Err(error) => Outcome::Failed(error),
        Ok(()) if rows.len() == proposal.changes.len() => Outcome::Applied { count: rows.len() },
        Ok(()) => Outcome::Partly {
            applied: rows.len(),
            left_out: proposal.changes.iter().filter(|c| !c.included).map(|c| (c.number, c.title.clone())).collect(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::TaskStore;
    use crate::actions::memory::MemoryNotes;
    use crate::document::parse_task_note;
    use crate::history::Direction;
    use crate::ledger::{Ledger, TaskData};
    use note_model::js_date::Zone;
    use std::sync::Arc;

    const PATH: &str = "Tasks/Weekdays.md";
    const NOTE: &str = "- [ ] Interview prep 2 ⏰ 15:20 ⏱ 1h 🔁 every day 📅 2026-11-05 🆔 iv2\n- [ ] Interview prep 3 ⏰ 16:20 ⏱ 1h 🔁 every day 📅 2026-11-05 🆔 iv3\n- [ ] Write up ⏱ 10m 🆔 wr\n";
    const DAY: &str = "2026-11-05";

    fn setup() -> (TaskStore, MemoryNotes) {
        let mut notes = MemoryNotes { folder: "Tasks".into(), ..MemoryNotes::default() };
        notes.files.insert(PATH.into(), NOTE.into());
        (TaskStore::new("Tasks", TaskData::default(), Zone::UsRules(-480), Arc::new(|| 1_793_920_000_000)), notes)
    }

    fn task(id: &str) -> TaskRef {
        let note = parse_task_note(PATH, NOTE);
        note.tasks.iter().find(|t| t.id.as_deref() == Some(id)).unwrap().reference()
    }

    fn retime(id: &str, time: &str, length: u32) -> New {
        New {
            key: format!("{id}@{DAY}"),
            title: id.into(),
            was: None,
            now: Some(Span::timed(DAY, Some(time), Some(length))),
            note: "this day only".into(),
            occurrence: Some(format!("{id}@{DAY}")),
            action: Action::Occurrence { task: task(id), day: DAY.into(), to: Some((None, Some(time.into()), Some(length))) },
        }
    }

    #[test]
    fn this_and_following_takes_placed_tasks_along() {
        let (mut store, mut notes) = setup();
        let note = "- [ ] Interview prep 3 ⏰ 16:20 ⏱ 1h 🔁 every day 📅 2026-11-05 🆔 iv3\n- [ ] Today's ⏱ 10m 🧱 iv3 2026-11-05 🆔 a1\n- [ ] Tomorrow's ⏱ 10m 🧱 iv3 2026-11-06 🆔 a2\n";
        notes.files.insert(PATH.into(), note.into());
        let parsed = parse_task_note(PATH, note);
        let placed = crate::blocks::placed_from(&parsed.tasks, "iv3", "2026-11-06");
        assert_eq!(placed.iter().map(|t| t.id.clone().unwrap()).collect::<Vec<_>>(), ["a2"]);
        let routine = parsed.tasks[0].reference();
        let mut actions = Actions { store: &mut store, notes: &mut notes, today: DAY.into(), history: true };
        actions.split(&routine, "2026-11-06", &TaskPatch { time: Some(Some("17:00".into())), ..TaskPatch::default() }, &placed).unwrap();
        let after = parse_task_note(PATH, &notes.files[PATH]);
        let copy =
            after.tasks.iter().find(|t| t.title.starts_with("Interview prep 3") && t.id.as_deref() != Some("iv3")).expect("the new series");
        let block = |id: &str| after.tasks.iter().find(|t| t.id.as_deref() == Some(id)).unwrap().block.clone().unwrap();
        assert_eq!(block("a1").routine, "iv3", "today stays with the old series");
        assert_eq!(block("a2").routine, copy.id.clone().unwrap(), "tomorrow follows the new one");
        // One undo step takes both back.
        let mut actions = Actions { store: &mut store, notes: &mut notes, today: DAY.into(), history: true };
        actions.undo(Direction::Undo);
        assert_eq!(notes.files[PATH], note);
    }

    #[test]
    fn a_proposal_survives_saving() {
        let mut saved = proposal();
        // A patch that clears a field (`Some(None)`) stays apart from one that leaves it alone.
        saved.add(New {
            key: "upd:wr".into(),
            title: "Write up".into(),
            was: None,
            now: None,
            note: String::new(),
            occurrence: None,
            action: Action::Update {
                task: task("wr"),
                patch: TaskPatch { time: Some(None), duration: Some(Some(20)), ..TaskPatch::default() },
                notes: None,
            },
        });
        saved.set_included(2, false);
        let text = serde_json::to_string(&saved).unwrap();
        let back: Proposal = serde_json::from_str(&text).unwrap();
        assert_eq!(back, saved);
        let Action::Update { patch, .. } = &back.changes.last().unwrap().action else { panic!() };
        assert_eq!((patch.time.clone(), patch.date.clone(), patch.duration), (Some(None), None, Some(Some(20))));
        let outcome: Outcome =
            serde_json::from_str(&serde_json::to_string(&Outcome::Partly { applied: 2, left_out: vec![(2, "iv3".into())] }).unwrap())
                .unwrap();
        assert_eq!(outcome, Outcome::Partly { applied: 2, left_out: vec![(2, "iv3".into())] });
    }

    fn proposal() -> Proposal {
        let mut proposal = Proposal::new("p1", Some("chat-a"));
        assert_eq!(proposal.add(retime("iv2", "15:20", 90)), 1);
        assert_eq!(proposal.add(retime("iv3", "16:50", 30)), 2);
        let slot = BlockSlot::new("iv3", DAY);
        assert_eq!(
            proposal.add(New {
                key: "place:wr".into(),
                title: "Write up".into(),
                was: None,
                now: None,
                note: "into Interview prep 3".into(),
                occurrence: None,
                action: Action::Place { task: task("wr"), slot: Some(slot), recurring: false }
            }),
            3
        );
        // The same occurrence again replaces its row, keeping its number.
        assert_eq!(proposal.add(retime("iv3", "16:50", 25)), 2);
        assert_eq!(proposal.changes.len(), 3);
        proposal
    }

    #[test]
    fn groups_rows_and_applies_them_as_one_step() {
        let (mut store, mut notes) = setup();
        let proposal = proposal();
        let mut actions = Actions { store: &mut store, notes: &mut notes, today: DAY.into(), history: true };
        assert_eq!(apply(&mut actions, &proposal), Outcome::Applied { count: 3 });
        let ledger = actions.store.ledger();
        assert_eq!(ledger.exception("iv3", DAY).and_then(|e| e.duration), Some(25));
        assert_eq!(ledger.exception("iv2", DAY).and_then(|e| e.duration), Some(90));
        assert!(actions.notes.read(PATH).unwrap().unwrap().contains("- [ ] Write up ⏱ 10m 🧱 iv3 2026-11-05 📅 2026-11-05 🆔 wr"));
        // One undo step takes all of it back.
        assert_eq!(actions.undo(Direction::Undo), "Undid the chat’s 3 proposed changes.");
        let ledger = actions.store.ledger();
        assert!(ledger.exception("iv2", DAY).is_none() && ledger.exception("iv3", DAY).is_none());
        assert_eq!(actions.notes.read(PATH).unwrap().unwrap(), NOTE);
        assert_eq!(actions.undo(Direction::Undo), "Nothing to undo in Tasks.");
    }

    #[test]
    fn applies_only_the_checked_rows() {
        let (mut store, mut notes) = setup();
        let mut proposal = proposal();
        assert!(proposal.set_included(1, false));
        assert!(!proposal.set_included(1, false));
        assert_eq!(proposal.included(), 2);
        let mut actions = Actions { store: &mut store, notes: &mut notes, today: DAY.into(), history: true };
        let outcome = apply(&mut actions, &proposal);
        assert_eq!(outcome, Outcome::Partly { applied: 2, left_out: vec![(1, "iv2".into())] });
        assert_eq!(outcome.describe("p1"), "The user applied 2 of your proposed task changes (p1) and left out #1 iv2.");
        assert!(actions.store.ledger().exception("iv2", DAY).is_none());
        assert_eq!(actions.store.ledger().exception("iv3", DAY).and_then(|e| e.time), Some("16:50".into()));
    }

    #[test]
    fn a_failing_row_undoes_the_rest() {
        let (mut store, mut notes) = setup();
        let mut proposal = proposal();
        let gone = TaskRef { path: PATH.into(), line: 9, raw: "- [ ] Not there".into(), id: None };
        proposal.add(New {
            key: "update:gone".into(),
            title: "Gone".into(),
            was: None,
            now: None,
            note: String::new(),
            occurrence: None,
            action: Action::Update { task: gone, patch: TaskPatch { duration: Some(Some(5)), ..TaskPatch::default() }, notes: None },
        });
        let mut actions = Actions { store: &mut store, notes: &mut notes, today: DAY.into(), history: true };
        let outcome = apply(&mut actions, &proposal);
        assert!(matches!(&outcome, Outcome::Failed(e) if e.starts_with("#4 Gone")), "{outcome:?}");
        assert!(actions.store.ledger().exception("iv2", DAY).is_none());
        assert_eq!(actions.notes.read(PATH).unwrap().unwrap(), NOTE);
        assert!(!actions.store.history.can_undo() && !actions.store.history.can_redo());
    }

    #[test]
    fn spans_read_as_the_schedule_does() {
        let span = Span::timed(DAY, Some("15:20"), Some(60));
        assert_eq!((span.short(), span.wire()), ("3:20–4:20".to_owned(), "15:20–16:20 on 2026-11-05".to_owned()));
        assert_eq!(Span::timed(DAY, None, None).short(), "all day");
    }

    #[test]
    fn discarding_changes_nothing() {
        let (mut store, mut notes) = setup();
        let mut proposal = proposal();
        for n in 1..=3 {
            proposal.set_included(n, false);
        }
        let mut actions = Actions { store: &mut store, notes: &mut notes, today: DAY.into(), history: true };
        assert_eq!(apply(&mut actions, &proposal), Outcome::Discarded);
        assert_eq!(Outcome::Discarded.describe("p1"), "The user discarded your proposed task changes (p1); nothing changed.");
        assert_eq!(actions.notes.read(PATH).unwrap().unwrap(), NOTE);
        assert!(!actions.store.history.can_undo());
    }
}

/// `Option<Option<T>>` fields kept apart in JSON: a missing key is `None`
/// (leave the field alone), `null` is `Some(None)` (clear it).
pub mod double_option {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<T: Serialize, S: Serializer>(value: &Option<Option<T>>, serializer: S) -> Result<S::Ok, S::Error> {
        match value {
            Some(inner) => inner.serialize(serializer),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Option<T>>, D::Error> {
        Option::<T>::deserialize(deserializer).map(Some)
    }
}
