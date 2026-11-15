//! Undo and redo for task changes (`src/tasks/history.ts`; ⌘Z and ⇧⌘Z in
//! the Tasks applet). Each action's step keeps the notes it changed (their
//! text before and after) and the ledger rows it changed. Undoing restores
//! both; a note edited since is left alone and the step refused.

use crate::ledger::TaskData;
use crate::rows::{Row, Table, is_live, stamp_row};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteChange {
    pub path: String,
    pub before: String,
    pub after: String,
}

/// Rows a step changed, as they were before and after it (`None`: absent).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowChanges {
    pub before: Vec<(String, Option<Row>)>,
    pub after: Vec<(String, Option<Row>)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub label: String,
    pub notes: Vec<NoteChange>,
    pub completions: RowChanges,
    pub exceptions: RowChanges,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Undo,
    Redo,
}

struct Open {
    label: String,
    notes: Vec<NoteChange>,
    data: TaskData,
}

const LIMIT: usize = 50;

/// One vault's history while the app runs.
#[derive(Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    open: Option<Open>,
    kept: u64,
}

fn changed_rows(before: &Table, after: &Table) -> RowChanges {
    let mut ids: Vec<&String> = before.keys().collect();
    for id in after.keys() {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    let mut changes = RowChanges::default();
    for id in ids {
        if before.get(id) != after.get(id) {
            changes.before.push((id.clone(), before.get(id).and_then(Value::as_object).cloned()));
            changes.after.push((id.clone(), after.get(id).and_then(Value::as_object).cloned()));
        }
    }
    changes
}

impl History {
    /// `beginStep`.
    pub fn begin(&mut self, label: &str, data: &TaskData) {
        self.open = Some(Open { label: label.to_owned(), notes: Vec::new(), data: data.clone() });
    }

    pub fn recording(&self) -> bool {
        self.open.is_some()
    }

    /// `recordNote`: the first text a step saw of a note, and the last it wrote.
    pub fn record_note(&mut self, path: &str, before: &str, after: &str) {
        let Some(open) = &mut self.open else { return };
        if before == after {
            return;
        }
        match open.notes.iter_mut().find(|n| n.path == path) {
            Some(known) => known.after = after.to_owned(),
            None => open.notes.push(NoteChange { path: path.to_owned(), before: before.to_owned(), after: after.to_owned() }),
        }
    }

    /// `endStep`: keeps the step when it changed anything.
    pub fn end(&mut self, data: &TaskData) {
        let Some(step) = self.open.take() else { return };
        let completions = changed_rows(&step.data.completions, &data.completions);
        let exceptions = changed_rows(&step.data.exceptions, &data.exceptions);
        if step.notes.is_empty() && completions.before.is_empty() && exceptions.before.is_empty() {
            return;
        }
        self.undo.push(Step { label: step.label, notes: step.notes, completions, exceptions });
        self.kept += 1;
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn abandon(&mut self) {
        self.open = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The label of the step ⌘Z would undo.
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|s| s.label.as_str())
    }

    /// How many steps have been kept so far (rises with each kept step,
    /// even once the oldest are dropped).
    pub fn kept(&self) -> u64 {
        self.kept
    }

    pub fn clear_redo(&mut self) {
        self.redo.clear();
    }

    pub fn take(&mut self, direction: Direction) -> Option<Step> {
        match direction {
            Direction::Undo => self.undo.pop(),
            Direction::Redo => self.redo.pop(),
        }
    }

    pub fn put(&mut self, direction: Direction, step: Step) {
        match direction {
            Direction::Undo => self.undo.push(step),
            Direction::Redo => self.redo.push(step),
        }
    }
}

/// `restoreRows`: the ledger with a step's rows set back to `before` (or
/// `after`): a row the step created is withdrawn, one it changed or
/// withdrew comes back, each with fresh stamps so the undo syncs.
pub fn restore_rows(data: &TaskData, step: &Step, before: bool, at: &str) -> TaskData {
    fn apply(table: &mut Table, rows: &[(String, Option<Row>)], at: &str) {
        for (id, wanted) in rows {
            let current = table.get(id).and_then(Value::as_object).cloned();
            match wanted {
                Some(wanted) if is_live(Some(wanted)) => {
                    let mut next = wanted.clone();
                    next.shift_remove("updated_at");
                    next.shift_remove("field_updated_at");
                    table.insert(id.clone(), Value::Object(stamp_row(current.as_ref(), next, at)));
                }
                _ => {
                    if let Some(current) = current.filter(|c| is_live(Some(c))) {
                        let mut next = current.clone();
                        next.insert("deleted_at".into(), Value::String(at.to_owned()));
                        next.shift_remove("updated_at");
                        next.shift_remove("field_updated_at");
                        table.insert(id.clone(), Value::Object(stamp_row(Some(&current), next, at)));
                    }
                }
            }
        }
    }
    let mut out = data.clone();
    let (completions, exceptions) =
        if before { (&step.completions.before, &step.exceptions.before) } else { (&step.completions.after, &step.exceptions.after) };
    apply(&mut out.completions, completions, at);
    apply(&mut out.exceptions, exceptions, at);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{Change, Ledger, LedgerIndex, with_completion, with_exception, without_completion};

    // tests/task-occurrences.test.ts › undo history
    #[test]
    fn records_and_restores_both_ways() {
        let mut history = History::default();
        let before = with_completion(&TaskData::default(), "a", "2026-10-05", "2026-10-05T08:00:00.000Z");
        history.begin("moving “Shower” on 2026-10-06", &before);
        history.record_note("Tasks/Routine.md", "old", "middle");
        history.record_note("Tasks/Routine.md", "middle", "new");
        let after = with_exception(
            &without_completion(&before, "a", "2026-10-05", "2026-10-05T09:00:00.000Z"),
            "a",
            "2026-10-06",
            Some(Change::Skip),
            "2026-10-05T09:00:00.000Z",
        );
        history.end(&after);
        assert!(history.can_undo());
        let step = history.take(Direction::Undo).unwrap();
        assert_eq!(step.notes, [NoteChange { path: "Tasks/Routine.md".into(), before: "old".into(), after: "new".into() }]);
        let undone = LedgerIndex::new(&restore_rows(&after, &step, true, "2026-10-05T10:00:00.000Z"));
        assert!(undone.is_done("a", "2026-10-05") && undone.exception("a", "2026-10-06").is_none());
        let redone = LedgerIndex::new(&restore_rows(
            &restore_rows(&after, &step, true, "2026-10-05T10:00:00.000Z"),
            &step,
            false,
            "2026-10-05T11:00:00.000Z",
        ));
        assert!(!redone.is_done("a", "2026-10-05"));
        assert_eq!(redone.exception("a", "2026-10-06").map(|e| e.kind), Some(crate::ledger::ExceptionKind::Skip));
        history.begin("nothing", &after);
        history.end(&after);
        assert!(!history.can_undo());
    }
}
