//! The Tasks applet's actions (`taskActions` and `undoTaskChange` in
//! `src/tasks/store.ts`), over a [`Notes`] store: the app's goes through
//! open notes' drafts (so autosave, merging and open editors behave as
//! for typing) and the files; tests use one in memory. Each action is one
//! step of undo history, named for the task it changed, and records its
//! occurrences in the completion ledger ([`TaskStore::data`]).

use crate::document::{
    LineChange, Placement, TaskRef, ToggleResult, add_section, after_skip, changed_lines, delete_task, insert_block, insert_task,
    move_task, parse_task_note, revert_lines, split_series, task_block, toggle_task, update_task, with_id,
};
use crate::history::{Direction, History, restore_rows};
use crate::index::project_name;
use crate::ledger::{Change, LedgerIndex, TaskData, with_completion, with_exception, without_completion, without_exceptions_on};
use crate::rows::{is_live, str_field};
use crate::task::{BlockSlot, NewTask, TaskPatch, display_title, parse_task_line};
use note_model::js_date::Zone;
use serde_json::Value;
use std::sync::Arc;

/// A note the applet creates on first use (`createConfigured`'s kinds).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Create {
    /// A project or the inbox, in the tasks folder; `title` may hold
    /// subfolders (`Work/Website`).
    Tasks { title: String, content: String },
    /// A day's completion log, in the tasks folder's Log folder.
    TasksLog { day: String, content: String },
    /// A day's Pomodoro sessions, in the Pomodoro folder.
    Pomodoro { day: String, content: String },
}

/// Where the applet's notes are read and written.
pub trait Notes {
    /// A note's text (an open draft, else the file); `None` when it doesn't exist.
    fn read(&mut self, path: &str) -> Result<Option<String>, String>;
    /// Replaces a note's text.
    fn write(&mut self, path: &str, text: &str) -> Result<(), String>;
    /// Creates a note with the new-note properties; the path, and whether it
    /// was created (`false`: it already existed).
    fn create(&mut self, request: &Create) -> Result<(String, bool), String>;
}

/// One vault's task state: the ledger and the undo history.
pub struct TaskStore {
    pub data: TaskData,
    pub history: History,
    pub folder: String,
    pub zone: Zone,
    /// Milliseconds since the epoch (a fake clock in tests).
    pub clock: Arc<dyn Fn() -> i64 + Send + Sync>,
    revision: u64,
    ledger: Option<(u64, Arc<LedgerIndex>)>,
}

impl TaskStore {
    pub fn new(folder: &str, data: TaskData, zone: Zone, clock: Arc<dyn Fn() -> i64 + Send + Sync>) -> TaskStore {
        TaskStore { data, history: History::default(), folder: folder.to_owned(), zone, clock, revision: 1, ledger: None }
    }

    pub fn now_iso(&self) -> String {
        crate::time::iso((self.clock)())
    }

    /// Increases with every change to the data.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Replaces the data (`store.update`); nothing when unchanged.
    pub fn set_data(&mut self, data: TaskData) -> bool {
        if data == self.data {
            return false;
        }
        self.data = data;
        self.revision += 1;
        true
    }

    pub fn update(&mut self, change: impl FnOnce(&TaskData) -> TaskData) -> bool {
        let next = change(&self.data);
        self.set_data(next)
    }

    /// The ledger view of the current data, built once per revision.
    pub fn ledger(&mut self) -> Arc<LedgerIndex> {
        if let Some((revision, ledger)) = &self.ledger
            && *revision == self.revision
        {
            return ledger.clone();
        }
        let ledger = Arc::new(LedgerIndex::new(&self.data));
        self.ledger = Some((self.revision, ledger.clone()));
        ledger
    }
}

/// `change`: edits a note, creating it on first use (a project or the
/// inbox named in quick add or synced); records the edit in an open step.
pub fn change(
    store: &mut TaskStore,
    notes: &mut dyn Notes,
    path: &str,
    edit: &mut dyn FnMut(&str) -> Result<String, String>,
    create: Option<&dyn Fn(String) -> Create>,
) -> Result<(), String> {
    if let Some(content) = notes.read(path)? {
        let next = edit(&content)?;
        if next != content {
            store.history.record_note(path, &content, &next);
            notes.write(path, &next)?;
        }
        return Ok(());
    }
    let content = edit("")?;
    let request = match create {
        Some(create) => create(content),
        None => {
            let prefix = format!("{}/", store.folder);
            let title =
                path.strip_prefix(&prefix).map_or_else(|| project_name(path), |rest| rest.strip_suffix(".md").unwrap_or(rest).to_owned());
            Create::Tasks { title, content }
        }
    };
    let (created, fresh) = notes.create(&request)?;
    if !fresh {
        // Already on disk but not yet listed: change it as it is.
        return change(store, notes, &created, edit, None);
    }
    Ok(())
}

/// `editNote`: edits a note that exists (a reminder's, a log), outside
/// undo history.
pub fn edit_note(notes: &mut dyn Notes, path: &str, edit: impl FnOnce(&str) -> Result<String, String>) -> Result<(), String> {
    let Some(content) = notes.read(path)? else { return Err(format!("{} could not be opened.", project_name(path))) };
    let next = edit(&content)?;
    if next != content {
        notes.write(path, &next)?;
    }
    Ok(())
}

/// How a completion is undone from its notice (`undo` in `toggle`'s result).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletionUndo {
    pub path: String,
    pub changes: Vec<LineChange>,
    pub result: ToggleResult,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toggled {
    pub next: Option<String>,
    pub completed: bool,
    pub undo: CompletionUndo,
}

fn apply_toggle(data: &TaskData, done: &ToggleResult, completed: bool, at: &str) -> TaskData {
    let mut next = data.clone();
    let mut occurrences = vec![(done.id.clone(), done.day.clone())];
    occurrences.extend(done.also.iter().cloned());
    for (id, day) in &occurrences {
        next = if completed { with_completion(&next, id, day, at) } else { without_completion(&next, id, day, at) };
    }
    // A one-off task reopened withdraws whatever completion it had.
    if !completed && !done.occurrence {
        let days: Vec<String> = next
            .completions
            .values()
            .filter_map(Value::as_object)
            .filter(|row| str_field(row, "task_id") == Some(done.id.as_str()) && is_live(Some(row)))
            .filter_map(|row| str_field(row, "occurrence_date").map(str::to_owned))
            .collect();
        for day in days {
            next = without_completion(&next, &done.id, &day, at);
        }
    }
    next
}

/// The task's name in a step's label (`name`).
pub fn step_name(task: &TaskRef) -> String {
    match parse_task_line(&task.raw) {
        Some(line) if !line.title.is_empty() => format!("“{}”", display_title(&line.title)),
        _ => "a task".into(),
    }
}

/// Runs `work` as one step of history (unless `history` is off).
fn step<T>(
    store: &mut TaskStore,
    history: bool,
    label: String,
    work: impl FnOnce(&mut TaskStore) -> Result<T, String>,
) -> Result<T, String> {
    if !history {
        return work(store);
    }
    let data = store.data.clone();
    store.history.begin(&label, &data);
    match work(store) {
        Ok(value) => {
            let data = store.data.clone();
            store.history.end(&data);
            Ok(value)
        }
        Err(error) => {
            store.history.abandon();
            Err(error)
        }
    }
}

/// The actions, over one store and note store. `history: false` for
/// changes that aren't the user's to undo here (synced from the phone).
pub struct Actions<'a> {
    pub store: &'a mut TaskStore,
    pub notes: &'a mut dyn Notes,
    pub today: String,
    pub history: bool,
}

impl Actions<'_> {
    fn at(&self) -> String {
        self.store.now_iso()
    }

    /// Completes or reopens a task, or one occurrence (`day`) of a repeating one.
    pub fn toggle(&mut self, task: &TaskRef, day: Option<&str>) -> Result<Toggled, String> {
        let label = format!("completion of {}{}", step_name(task), day.map_or(String::new(), |d| format!(" on {d}")));
        let today = self.today.clone();
        let notes = &mut *self.notes;
        step(self.store, self.history, label, |store| {
            let ledger = store.ledger();
            let mut result: Option<ToggleResult> = None;
            let mut changes = Vec::new();
            change(
                store,
                notes,
                &task.path,
                &mut |content| {
                    let toggled = toggle_task(&task.path, content, task, &today, day, ledger.as_ref())?;
                    changes = changed_lines(content, &toggled.content);
                    let text = toggled.content.clone();
                    result = Some(toggled);
                    Ok(text)
                },
                None,
            )?;
            let done = result.ok_or("The task could not be changed.")?;
            let at = store.now_iso();
            store.update(|data| apply_toggle(data, &done, done.completed, &at));
            Ok(Toggled {
                next: done.next.clone(),
                completed: done.completed,
                undo: CompletionUndo { path: task.path.clone(), changes, result: done },
            })
        })
    }

    /// Undoes a completion from its notice: the lines still exactly as it
    /// left them, and its ledger rows.
    pub fn undo_completion(&mut self, undo: &CompletionUndo) -> Result<(), String> {
        if !undo.changes.is_empty() {
            let changes = undo.changes.clone();
            change(self.store, self.notes, &undo.path, &mut |content| revert_lines(content, &changes), None)?;
        }
        let at = self.at();
        self.store.update(|data| apply_toggle(data, &undo.result, !undo.result.completed, &at));
        Ok(())
    }

    pub fn update(&mut self, task: &TaskRef, patch: &TaskPatch, description: Option<&str>) -> Result<(), String> {
        let label = format!("change to {}", step_name(task));
        let notes = &mut *self.notes;
        step(self.store, self.history, label, |store| {
            change(store, notes, &task.path, &mut |c| update_task(&task.path, c, task, patch, description), None)
        })
    }

    pub fn remove(&mut self, task: &TaskRef) -> Result<(), String> {
        let label = format!("deleting {}", step_name(task));
        let notes = &mut *self.notes;
        step(self.store, self.history, label, |store| change(store, notes, &task.path, &mut |c| delete_task(&task.path, c, task), None))
    }

    pub fn add(&mut self, project: &str, at: &Placement, task: &NewTask, description: &str) -> Result<(), String> {
        let label = format!("adding “{}”", display_title(&task.title));
        let notes = &mut *self.notes;
        step(self.store, self.history, label, |store| {
            change(store, notes, project, &mut |c| insert_task(project, c, at, task, description), None)
        })
    }

    /// Moves a task and its subtree into another section, parent or project.
    pub fn move_to(&mut self, task: &TaskRef, project: &str, at: &Placement) -> Result<(), String> {
        let label = format!("moving {}", step_name(task));
        let notes = &mut *self.notes;
        step(self.store, self.history, label, |store| {
            if project == task.path {
                return change(store, notes, project, &mut |c| move_task(project, c, task, at), None);
            }
            // Copy first: a failure leaves the task where it was.
            let source = notes.read(&task.path)?.ok_or("This task’s note is not loaded.")?;
            let block = task_block(&task.path, &source, task)?;
            change(store, notes, project, &mut |c| insert_block(project, c, at, &block), None)?;
            change(store, notes, &task.path, &mut |c| delete_task(&task.path, c, task), None)
        })
    }

    pub fn add_section(&mut self, project: &str, title: &str) -> Result<(), String> {
        let label = format!("adding section “{title}”");
        let notes = &mut *self.notes;
        step(self.store, self.history, label, |store| change(store, notes, project, &mut |c| Ok(add_section(c, title)), None))
    }

    /// Creates a project note; creating a note isn't a step to undo.
    pub fn create_project(&mut self, name: &str) -> Result<String, String> {
        let (path, _) = self.notes.create(&Create::Tasks { title: name.trim().to_owned(), content: String::new() })?;
        Ok(path)
    }

    /// Skips one occurrence of a repeating task, or restores it.
    pub fn skip(&mut self, task: &TaskRef, day: &str, skipped: bool) -> Result<(), String> {
        let label = format!("{} {} on {day}", if skipped { "skipping" } else { "restoring" }, step_name(task));
        let today = self.today.clone();
        let notes = &mut *self.notes;
        step(self.store, self.history, label, |store| {
            let ledger = store.ledger();
            let mut id = task.id.clone();
            change(
                store,
                notes,
                &task.path,
                &mut |c| {
                    let (content, found) = after_skip(&task.path, c, task, day, skipped, &today, ledger.as_ref())?;
                    id = Some(found);
                    Ok(content)
                },
                None,
            )?;
            let id = id.ok_or("The task could not be changed.")?;
            let at = store.now_iso();
            store.update(|data| with_exception(data, &id, day, skipped.then_some(Change::Skip), &at));
            Ok(())
        })
    }

    /// Moves or retimes one occurrence only; `None` restores it to the rule.
    pub fn reschedule(
        &mut self,
        task: &TaskRef,
        day: &str,
        moved: Option<(Option<String>, Option<String>, Option<u32>)>,
    ) -> Result<(), String> {
        let label = format!("moving {} on {day}", step_name(task));
        let notes = &mut *self.notes;
        step(self.store, self.history, label, |store| {
            let mut id = task.id.clone();
            // The task needs an id for its exception to refer to.
            if id.is_none() {
                change(
                    store,
                    notes,
                    &task.path,
                    &mut |c| {
                        let (content, found) = with_id(&task.path, c, task)?;
                        id = Some(found);
                        Ok(content)
                    },
                    None,
                )?;
            }
            let id = id.ok_or("The task could not be changed.")?;
            let at = store.now_iso();
            let change = moved.clone().map(|(date, time, duration)| Change::Move { date, time, duration });
            store.update(|data| with_exception(data, &id, day, change, &at));
            Ok(())
        })
    }

    /// "This and following": changes a repeating task from `day` on.
    /// `placed` are the tasks placed in its blocks from `day` on
    /// ([`crate::blocks::placed_from`]): they move to the new series.
    pub fn split(&mut self, task: &TaskRef, day: &str, patch: &TaskPatch, placed: &[TaskRef]) -> Result<(), String> {
        let label = format!("changing {} from {day} on", step_name(task));
        let notes = &mut *self.notes;
        step(self.store, self.history, label, |store| {
            let mut new_id = None;
            change(
                store,
                notes,
                &task.path,
                &mut |c| {
                    split_series(&task.path, c, task, day, patch).map(|(content, id)| {
                        new_id = Some(id);
                        content
                    })
                },
                None,
            )?;
            let Some(new_id) = new_id.filter(|id| Some(id) != task.id.as_ref()) else { return Ok(()) };
            for placed in placed {
                change(
                    store,
                    notes,
                    &placed.path,
                    &mut |c| {
                        let note = parse_task_note(&placed.path, c);
                        let Some(entry) = note
                            .tasks
                            .iter()
                            .find(|t| placed.id.is_some() && t.id == placed.id)
                            .or_else(|| note.tasks.iter().find(|t| t.line == placed.line))
                        else {
                            return Ok(c.to_owned());
                        };
                        let Some(block) = entry.block.clone() else { return Ok(c.to_owned()) };
                        update_task(
                            &placed.path,
                            c,
                            &entry.reference(),
                            &TaskPatch { block: Some(Some(BlockSlot { routine: new_id.clone(), ..block })), ..TaskPatch::default() },
                            None,
                        )
                    },
                    None,
                )?;
            }
            Ok(())
        })
    }

    /// Reset day to routine: withdraws the day's skips, moves and retimes.
    pub fn reset_day(&mut self, day: &str) -> Result<(), String> {
        let label = format!("resetting {day} to its routines");
        step(self.store, self.history, label, |store| {
            let at = store.now_iso();
            store.update(|data| without_exceptions_on(data, day, &at));
            Ok(())
        })
    }

    /// Runs several actions as one step of history, named `label`. When one
    /// fails, what the others changed is undone and the error returned.
    pub fn group<T>(&mut self, label: &str, work: impl FnOnce(&mut Actions) -> Result<T, String>) -> Result<T, String> {
        if !self.history {
            let mut inner = Actions { store: &mut *self.store, notes: &mut *self.notes, today: self.today.clone(), history: false };
            return work(&mut inner);
        }
        let data = self.store.data.clone();
        let steps = self.store.history.kept();
        self.store.history.begin(label, &data);
        let result = {
            let mut inner = Actions { store: &mut *self.store, notes: &mut *self.notes, today: self.today.clone(), history: false };
            work(&mut inner)
        };
        let data = self.store.data.clone();
        self.store.history.end(&data);
        if result.is_err() && self.store.history.kept() > steps {
            let _ = self.undo(Direction::Undo);
            self.store.history.clear_redo();
        }
        result
    }

    /// Places a task in a block (one day's occurrence of a routine), or takes
    /// it out (`None`). A one-off task placed on a day is dated that day and
    /// loses its own time: the block gives it one.
    pub fn place(&mut self, task: &TaskRef, slot: Option<&BlockSlot>, recurring: bool) -> Result<(), String> {
        let label = match slot {
            Some(slot) => format!("placing {} on {}", step_name(task), slot.day),
            None => format!("taking {} out of its block", step_name(task)),
        };
        let mut patch = TaskPatch { block: Some(slot.cloned()), ..TaskPatch::default() };
        if let Some(slot) = slot
            && !recurring
        {
            patch.date = Some(Some(slot.day.clone()));
            patch.time = Some(None);
        }
        let notes = &mut *self.notes;
        step(self.store, self.history, label, |store| {
            change(store, notes, &task.path, &mut |c| update_task(&task.path, c, task, &patch, None), None)
        })
    }

    /// `undoTaskChange`: undoes or redoes the vault's last task change; the
    /// message names it, or says why it can't.
    pub fn undo(&mut self, direction: Direction) -> String {
        let Some(step) = self.store.history.take(direction) else {
            return if direction == Direction::Undo { "Nothing to undo in Tasks.".into() } else { "Nothing to redo in Tasks.".into() };
        };
        let undoing = direction == Direction::Undo;
        for note in &step.notes {
            let expected = if undoing { &note.after } else { &note.before };
            let current = self.notes.read(&note.path).ok().flatten();
            if current.as_ref() != Some(expected) {
                let label = step.label.clone();
                let path = note.path.clone();
                self.store.history.put(direction, step);
                return format!(
                    "{} has changed since, so the {label} can’t be {}.",
                    project_name(&path),
                    if undoing { "undone" } else { "redone" }
                );
            }
        }
        for note in &step.notes {
            let text = if undoing { &note.before } else { &note.after };
            if let Err(error) = self.notes.write(&note.path, text) {
                self.store.history.put(direction, step);
                return error;
            }
        }
        let at = self.at();
        self.store.update(|data| restore_rows(data, &step, undoing, &at));
        let message = format!("{} the {}.", if undoing { "Undid" } else { "Redid" }, step.label);
        self.store.history.put(if undoing { Direction::Redo } else { Direction::Undo }, step);
        message
    }
}

#[cfg(test)]
pub mod memory {
    //! An in-memory note store for tests.
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    pub struct MemoryNotes {
        pub files: BTreeMap<String, String>,
        pub folder: String,
    }

    impl Notes for MemoryNotes {
        fn read(&mut self, path: &str) -> Result<Option<String>, String> {
            Ok(self.files.get(path).cloned())
        }
        fn write(&mut self, path: &str, text: &str) -> Result<(), String> {
            self.files.insert(path.to_owned(), text.to_owned());
            Ok(())
        }
        fn create(&mut self, request: &Create) -> Result<(String, bool), String> {
            let (path, content) = match request {
                Create::Tasks { title, content } => (format!("{}/{title}.md", self.folder), content.clone()),
                Create::TasksLog { day, content } => (format!("{}/Log/{day}.md", self.folder), content.clone()),
                Create::Pomodoro { day, content } => (format!("Pomodoro/{day} Pomodoro.md"), content.clone()),
            };
            if self.files.contains_key(&path) {
                return Ok((path, false));
            }
            self.files.insert(path.clone(), content);
            Ok((path, true))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::memory::MemoryNotes;
    use super::*;
    use crate::document::parse_task_note;
    use crate::ledger::Ledger;

    fn store() -> TaskStore {
        TaskStore::new("Tasks", TaskData::default(), Zone::UsRules(-480), Arc::new(|| 1_791_186_300_000))
    }

    #[test]
    fn actions_record_history_and_undo() {
        let mut store = store();
        let mut notes = MemoryNotes { folder: "Tasks".into(), ..MemoryNotes::default() };
        let path = "Tasks/Inbox.md";
        {
            let mut actions = Actions { store: &mut store, notes: &mut notes, today: "2026-10-05".into(), history: true };
            actions.add(path, &Placement::default(), &NewTask::titled("Call bank"), "").unwrap();
        }
        assert_eq!(notes.files[path], "- [ ] Call bank\n");
        let task = parse_task_note(path, &notes.files[path]).tasks[0].reference();
        let mut actions = Actions { store: &mut store, notes: &mut notes, today: "2026-10-05".into(), history: true };
        let done = actions.toggle(&task, None).unwrap();
        assert!(done.completed);
        let id = done.undo.result.id.clone();
        assert!(actions.store.ledger().is_done(&id, "2026-10-05"));
        assert_eq!(actions.undo(Direction::Undo), "Undid the completion of “Call bank”.");
        assert!(!actions.store.ledger().is_done(&id, "2026-10-05"));
        assert!(actions.notes.read(path).unwrap().unwrap().starts_with("- [ ] Call bank"));
        assert_eq!(actions.undo(Direction::Redo), "Redid the completion of “Call bank”.");
        assert!(actions.notes.read(path).unwrap().unwrap().starts_with("- [x] Call bank"));
        // A note edited since refuses the step and keeps it.
        let text = actions.notes.read(path).unwrap().unwrap();
        actions.notes.write(path, &format!("{text}- [ ] Later\n")).unwrap();
        assert_eq!(actions.undo(Direction::Undo), "Inbox has changed since, so the completion of “Call bank” can’t be undone.");
        // Creating a project on first use, nested in a folder.
        actions.add("Tasks/Work/Site.md", &Placement::section(Some("Build")), &NewTask::titled("Deploy"), "").unwrap();
        assert_eq!(actions.notes.read("Tasks/Work/Site.md").unwrap().unwrap(), "## Build\n- [ ] Deploy\n");
    }
}
