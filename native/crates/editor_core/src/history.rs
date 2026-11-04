//! Undo history: a port of `@codemirror/commands`' `history` (MIT, Marijn
//! Haverbeke), so typing groups, isolation and selection restoring behave as
//! in the Electron editor:
//!
//! - consecutive changes join one event when they are adjacent, their user
//!   events are `input.type…` or `delete…`, and they come within
//!   `new_group_delay` of each other (IME `input.type.compose` always joins);
//! - `Isolate` annotations force boundaries;
//! - undo restores the selection from before the event, redo the one after;
//! - transactions with `add_to_history(false)` are mapped over, not stored;
//! - selection-only transactions are remembered for `undo_selection`.
//!
//! Each recorded change gets a number, unique in the process, and an event
//! keeps the numbers of the changes it holds. An applied transaction says
//! where it stands ([`HistoryStep`]): recorded under its number, or undoing
//! or redoing the numbers of the event it popped. A text CRDT holding the
//! document uses them to undo by flipping the ops those changes made
//! (docs/note-merging.md, Native app → Undo and naming), as Tessera does.

use crate::change::{ChangeDesc, ChangeSet};
use crate::selection::EditorSelection;
use crate::state::{EditorState, Effect, Isolate, Transaction, map_effects};

/// `historyConfig`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryConfig {
    /// Events kept at least (older ones are dropped in batches of 20).
    pub min_depth: usize,
    /// Milliseconds within which adjacent edits join one undo step.
    pub new_group_delay: u64,
}

impl Default for HistoryConfig {
    fn default() -> Self {
        HistoryConfig {
            min_depth: 100,
            new_group_delay: 500,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Done,
    Undone,
}

/// The `fromHistory` annotation on undo and redo transactions.
#[derive(Clone, Debug)]
pub(crate) struct FromHistory {
    pub(crate) side: Side,
    rest: Vec<HistEvent>,
    selection: EditorSelection,
    /// The popped event's change numbers.
    pub(crate) steps: Vec<u64>,
}

/// Where an applied transaction stands in the undo history.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum HistoryStep {
    /// Not a recorded change (a selection, or kept out of the history).
    #[default]
    None,
    /// A change the history recorded, under this number.
    Recorded(u64),
    /// An undo of the changes with these numbers.
    Undo(Vec<u64>),
    /// A redo of the changes with these numbers.
    Redo(Vec<u64>),
}

/// The next change number (unique in the process, never 0).
pub(crate) fn next_serial() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// `HistEvent`: changes (inverted) and effects undone together. An event
/// without changes only stores selections.
#[derive(Clone, Debug)]
pub(crate) struct HistEvent {
    changes: Option<ChangeSet>,
    effects: Vec<Effect>,
    /// Mapping from non-history changes, to apply to the events below.
    mapped: Option<ChangeDesc>,
    start_selection: Option<EditorSelection>,
    selections_after: Vec<EditorSelection>,
    /// The numbers of the changes this event holds ([`HistoryStep`]).
    steps: Vec<u64>,
}

impl HistEvent {
    fn set_sel_after(&self, after: Vec<EditorSelection>) -> HistEvent {
        HistEvent {
            selections_after: after,
            ..self.clone()
        }
    }

    fn from_transaction(
        state: &EditorState,
        tr: &Transaction,
        selection: Option<EditorSelection>,
    ) -> Option<HistEvent> {
        let effects = state.inverted_effects(tr);
        if effects.is_empty() && tr.changes.is_empty() {
            return None;
        }
        let steps = match &tr.from_history {
            Some(from) => from.steps.clone(),
            None if tr.serial != 0 => vec![tr.serial],
            None => vec![],
        };
        Some(HistEvent {
            changes: Some(tr.changes.invert(state.doc())),
            effects,
            mapped: None,
            start_selection: Some(selection.unwrap_or_else(|| state.selection().clone())),
            selections_after: vec![],
            steps,
        })
    }

    fn selection(selections: Vec<EditorSelection>) -> HistEvent {
        HistEvent {
            changes: None,
            effects: vec![],
            mapped: None,
            start_selection: None,
            selections_after: selections,
            steps: vec![],
        }
    }
}

const MAX_SELECTIONS_PER_EVENT: usize = 200;

/// The history state (`HistoryState`).
#[derive(Clone, Debug, Default)]
pub struct History {
    done: Vec<HistEvent>,
    undone: Vec<HistEvent>,
    /// `prevTime`, with `None` for CodeMirror's 0 (isolated).
    prev_time: Option<u64>,
    prev_user_event: Option<&'static str>,
}

fn update_branch(
    branch: &[HistEvent],
    to: usize,
    max_len: usize,
    new_event: HistEvent,
) -> Vec<HistEvent> {
    let start = if to + 1 > max_len + 20 {
        to - max_len - 1
    } else {
        0
    };
    let mut result = branch[start..to].to_vec();
    result.push(new_event);
    result
}

fn is_adjacent(a: &ChangeDesc, b: &ChangeDesc) -> bool {
    let mut ranges = vec![];
    a.iter_changed_ranges(|from, to, _, _| ranges.push((from, to)), false);
    let mut adjacent = false;
    b.iter_changed_ranges(
        |_, _, from, to| {
            if ranges.iter().any(|&(f, t)| to >= f && from <= t) {
                adjacent = true;
            }
        },
        false,
    );
    adjacent
}

fn eq_selection_shape(a: &EditorSelection, b: &EditorSelection) -> bool {
    a.ranges().len() == b.ranges().len()
        && a.ranges()
            .iter()
            .zip(b.ranges())
            .all(|(x, y)| x.is_empty() == y.is_empty())
}

fn add_selection(branch: &[HistEvent], selection: &EditorSelection) -> Vec<HistEvent> {
    let Some(last) = branch.last() else {
        return vec![HistEvent::selection(vec![selection.clone()])];
    };
    let skip = last
        .selections_after
        .len()
        .saturating_sub(MAX_SELECTIONS_PER_EVENT);
    let mut sels = last.selections_after[skip..].to_vec();
    if sels.last().is_some_and(|s| s.eq(selection, false)) {
        return branch.to_vec();
    }
    sels.push(selection.clone());
    update_branch(
        branch,
        branch.len() - 1,
        usize::MAX / 2,
        last.set_sel_after(sels),
    )
}

fn pop_selection(branch: &[HistEvent]) -> Vec<HistEvent> {
    let mut result = branch.to_vec();
    let last = result.last_mut().expect("pop_selection on an empty branch");
    last.selections_after.pop();
    result
}

/// Adds a mapping to the top event; events mapped away entirely are
/// dropped and the mapping moves to the next one.
fn add_mapping_to_branch(branch: &[HistEvent], mapping: &ChangeDesc) -> Vec<HistEvent> {
    if branch.is_empty() {
        return vec![];
    }
    let mut length = branch.len();
    let mut selections: Vec<EditorSelection> = vec![];
    let mut mapping = mapping.clone();
    while length > 0 {
        let event = map_event(&branch[length - 1], &mapping, &selections);
        if event.changes.as_ref().is_some_and(|c| !c.is_empty()) || !event.effects.is_empty() {
            let mut result = branch[..length].to_vec();
            result[length - 1] = event;
            return result;
        }
        mapping = event.mapped.unwrap_or_default();
        length -= 1;
        selections = event.selections_after;
    }
    if selections.is_empty() {
        vec![]
    } else {
        vec![HistEvent::selection(selections)]
    }
}

fn map_event(
    event: &HistEvent,
    mapping: &ChangeDesc,
    extra_selections: &[EditorSelection],
) -> HistEvent {
    let mut selections: Vec<EditorSelection> = event
        .selections_after
        .iter()
        .map(|s| s.map(mapping, -1))
        .collect();
    selections.extend_from_slice(extra_selections);
    let Some(changes) = &event.changes else {
        return HistEvent::selection(selections);
    };
    let mapped_changes = changes.map(mapping, false);
    let before = mapping.map_desc(changes, true);
    let full_mapping = match &event.mapped {
        Some(mapped) => mapped.compose_desc(&before),
        None => before.clone(),
    };
    HistEvent {
        changes: Some(mapped_changes),
        effects: map_effects(&event.effects, mapping),
        mapped: Some(full_mapping),
        start_selection: event.start_selection.as_ref().map(|s| s.map(&before, -1)),
        selections_after: selections,
        steps: event.steps.clone(),
    }
}

fn joinable_user_event(event: &str) -> bool {
    ["input.type", "delete"].iter().any(|prefix| {
        event == *prefix || event.starts_with(prefix) && event.as_bytes()[prefix.len()] == b'.'
    })
}

fn select_user_event(event: &str) -> bool {
    event == "select" || event.starts_with("select.")
}

impl History {
    fn isolate(mut self) -> History {
        if self.prev_time.is_some() {
            self.prev_time = None;
            self.prev_user_event = None;
        }
        self
    }

    fn within_delay(&self, time: u64, delay: u64) -> bool {
        self.prev_time
            .is_some_and(|prev| time.saturating_sub(prev) < delay)
    }

    fn add_changes(
        self,
        event: HistEvent,
        time: u64,
        user_event: Option<&'static str>,
        config: &crate::HistoryConfig,
        force_join: bool,
    ) -> History {
        let mut done = self.done;
        let joins = match (done.last(), &event.changes) {
            (Some(last), Some(_)) if force_join => last.changes.as_ref().is_some_and(|c| !c.is_empty()),
            (Some(last), Some(changes)) => {
                last.changes.as_ref().is_some_and(|c| !c.is_empty())
                    && user_event.is_none_or(joinable_user_event)
                    && (last.selections_after.is_empty()
                        && self
                            .prev_time
                            .is_some_and(|prev| time.saturating_sub(prev) < config.new_group_delay)
                        && is_adjacent(last.changes.as_ref().expect("checked"), changes)
                        || user_event == Some("input.type.compose"))
            }
            _ => false,
        };
        if joins {
            let last = done.last().expect("joins implies a last event").clone();
            let last_changes = last.changes.as_ref().expect("checked");
            let mut effects = map_effects(&event.effects, last_changes);
            effects.extend(last.effects.iter().cloned());
            let merged = HistEvent {
                changes: Some(
                    event
                        .changes
                        .as_ref()
                        .expect("checked")
                        .compose(last_changes),
                ),
                effects,
                mapped: last.mapped.clone(),
                start_selection: last.start_selection.clone(),
                selections_after: vec![],
                steps: last.steps.iter().chain(&event.steps).copied().collect(),
            };
            done = update_branch(&done, done.len() - 1, config.min_depth, merged);
        } else {
            let len = done.len();
            done = update_branch(&done, len, config.min_depth, event);
        }
        History {
            done,
            undone: vec![],
            prev_time: Some(time),
            prev_user_event: user_event,
        }
    }

    fn add_selection_event(
        self,
        selection: &EditorSelection,
        time: u64,
        user_event: Option<&'static str>,
        delay: u64,
    ) -> History {
        let last = self
            .done
            .last()
            .map(|e| e.selections_after.as_slice())
            .unwrap_or(&[]);
        if let Some(last_sel) = last.last()
            && self.within_delay(time, delay)
            && user_event == self.prev_user_event
            && user_event.is_some_and(select_user_event)
            && eq_selection_shape(last_sel, selection)
        {
            return self;
        }
        History {
            done: add_selection(&self.done, selection),
            undone: self.undone,
            prev_time: Some(time),
            prev_user_event: user_event,
        }
    }

    fn add_mapping(&self, mapping: &ChangeDesc) -> History {
        History {
            done: add_mapping_to_branch(&self.done, mapping),
            undone: add_mapping_to_branch(&self.undone, mapping),
            prev_time: self.prev_time,
            prev_user_event: self.prev_user_event,
        }
    }

    /// `historyField.update`: the history after `tr` applies to `state`.
    pub(crate) fn update(&self, state: &EditorState, tr: &Transaction) -> History {
        let config = &state.config().history_config;
        let time = tr.time.unwrap_or(0);
        if let Some(from_hist) = &tr.from_history {
            let item = HistEvent::from_transaction(state, tr, Some(from_hist.selection.clone()));
            let other = if from_hist.side == Side::Done {
                &self.undone
            } else {
                &self.done
            };
            let other = match item {
                Some(item) => update_branch(other, other.len(), config.min_depth, item),
                None => add_selection(other, state.selection()),
            };
            return if from_hist.side == Side::Done {
                History {
                    done: from_hist.rest.clone(),
                    undone: other,
                    prev_time: None,
                    prev_user_event: None,
                }
            } else {
                History {
                    done: other,
                    undone: from_hist.rest.clone(),
                    prev_time: None,
                    prev_user_event: None,
                }
            };
        }
        let mut history = self.clone();
        if matches!(tr.isolate, Some(Isolate::Full | Isolate::Before)) {
            history = history.isolate();
        }
        if tr.add_to_history == Some(false) {
            return if tr.changes.is_empty() {
                history
            } else {
                history.add_mapping(tr.changes.desc())
            };
        }
        if let Some(event) = HistEvent::from_transaction(state, tr, None) {
            history = history.add_changes(event, time, tr.user_event, config, tr.join_history);
        } else if tr.selection.is_some() {
            history = history.add_selection_event(
                state.selection(),
                time,
                tr.user_event,
                config.new_group_delay,
            );
        }
        if matches!(tr.isolate, Some(Isolate::Full | Isolate::After)) {
            history = history.isolate();
        }
        history
    }

    /// `HistoryState.pop`.
    fn pop(&self, side: Side, state: &EditorState, only_selection: bool) -> Option<Transaction> {
        let branch = if side == Side::Done {
            &self.done
        } else {
            &self.undone
        };
        let event = branch.last()?;
        let selection = event.selections_after.first().cloned().unwrap_or_else(|| {
            match (&event.start_selection, &event.changes) {
                (Some(start), Some(changes)) => start.map(&changes.inverted_desc(), 1),
                _ => state.selection().clone(),
            }
        });
        if only_selection && !event.selections_after.is_empty() {
            let mut tr = state.select(event.selections_after.last().expect("non-empty").clone());
            tr.from_history = Some(Box::new(FromHistory {
                side,
                rest: pop_selection(branch),
                selection,
                steps: vec![],
            }));
            return Some(
                tr.user_event(if side == Side::Done {
                    "select.undo"
                } else {
                    "select.redo"
                })
                .scroll(),
            );
        }
        let changes = event.changes.clone()?;
        let mut rest = branch[..branch.len() - 1].to_vec();
        if let Some(mapped) = &event.mapped {
            rest = add_mapping_to_branch(&rest, mapped);
        }
        let mut tr = Transaction::new(changes).with_effects(event.effects.iter().cloned());
        tr.selection = event.start_selection.clone();
        tr.from_history = Some(Box::new(FromHistory {
            side,
            rest,
            selection,
            steps: event.steps.clone(),
        }));
        Some(
            tr.unfiltered()
                .user_event(if side == Side::Done { "undo" } else { "redo" })
                .scroll(),
        )
    }

    /// Undoable change events (`undoDepth`).
    pub fn undo_depth(&self) -> usize {
        self.done.len() - usize::from(self.done.first().is_some_and(|e| e.changes.is_none()))
    }

    /// The first change number of the newest undoable event: it changes
    /// when an edit starts a new event (not when one joins the last), and
    /// on undo and redo.
    pub fn last_event(&self) -> Option<u64> {
        self.done.iter().rev().find(|e| e.changes.is_some()).and_then(|e| e.steps.first().copied())
    }

    /// Redoable change events (`redoDepth`).
    pub fn redo_depth(&self) -> usize {
        self.undone.len() - usize::from(self.undone.first().is_some_and(|e| e.changes.is_none()))
    }
}

fn history_command(state: &EditorState, side: Side, only_selection: bool) -> Option<Transaction> {
    if !only_selection && state.read_only() || !state.config().history {
        return None;
    }
    state.history().pop(side, state, only_selection)
}

/// Undo one group of changes (`undo`).
pub fn undo(state: &EditorState) -> Option<Transaction> {
    history_command(state, Side::Done, false)
}

/// Redo one group of changes (`redo`).
pub fn redo(state: &EditorState) -> Option<Transaction> {
    history_command(state, Side::Undone, false)
}

/// Undo a change or a selection change (`undoSelection`, Cmd-U).
pub fn undo_selection(state: &EditorState) -> Option<Transaction> {
    history_command(state, Side::Done, true)
}

/// Redo a change or a selection change (`redoSelection`, Cmd-Shift-U).
pub fn redo_selection(state: &EditorState) -> Option<Transaction> {
    history_command(state, Side::Undone, true)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use crate::{ChangeSpec, Config};

    struct Clocked {
        state: EditorState,
        time: Arc<AtomicU64>,
    }

    impl Clocked {
        fn new(doc: &str) -> Clocked {
            let time = Arc::new(AtomicU64::new(1_000_000));
            let clock = time.clone();
            let config = Config {
                history: true,
                ..Config::bare()
            };
            let state = EditorState::new(doc, config)
                .with_clock(Arc::new(move || clock.load(Ordering::SeqCst)));
            Clocked { state, time }
        }

        fn tick(&self, ms: u64) {
            self.time.fetch_add(ms, Ordering::SeqCst);
        }

        fn type_at_cursor(&mut self, text: &str) {
            let tr = self.state.replace_selection(text).user_event("input.type");
            self.state.apply(tr);
        }

        fn text(&self) -> &str {
            self.state.text()
        }
    }

    #[test]
    fn groups_adjacent_typing_within_the_delay() {
        let mut e = Clocked::new("");
        for c in ["a", "b", "c"] {
            e.type_at_cursor(c);
            e.tick(100);
        }
        e.tick(600);
        e.type_at_cursor("d");
        assert_eq!(e.text(), "abcd");
        assert!(e.state.run(undo));
        assert_eq!(e.text(), "abc");
        assert!(e.state.run(undo));
        assert_eq!(e.text(), "");
        assert!(!e.state.run(undo));
        assert!(e.state.run(redo));
        assert_eq!(e.text(), "abc");
        assert_eq!(e.state.selection().main().head(), 3);
    }

    #[test]
    fn isolation_and_user_events_split_groups() {
        let mut e = Clocked::new("");
        e.type_at_cursor("a");
        let tr = e
            .state
            .replace_selection("b")
            .user_event("input.type")
            .isolate(Isolate::Before);
        e.state.apply(tr);
        e.type_at_cursor("c");
        // A non-joinable event ("input") never joins the previous group.
        let tr = e.state.replace_selection("\n").user_event("input");
        e.state.apply(tr);
        assert_eq!(e.text(), "abc\n");
        e.state.run(undo);
        assert_eq!(e.text(), "abc");
        e.state.run(undo);
        assert_eq!(e.text(), "a");
        e.state.run(undo);
        assert_eq!(e.text(), "");
    }

    #[test]
    fn non_adjacent_changes_split_groups() {
        let mut e = Clocked::new("0123456789");
        let tr = e
            .state
            .update([ChangeSpec::insert(0, "a")])
            .user_event("input.type");
        e.state.apply(tr);
        let tr = e
            .state
            .update([ChangeSpec::insert(8, "b")])
            .user_event("input.type");
        e.state.apply(tr);
        e.state.run(undo);
        assert_eq!(e.text(), "a0123456789");
    }

    #[test]
    fn restores_selection_on_undo() {
        let mut e = Clocked::new("hello world");
        e.state = e
            .state
            .clone()
            .with_selection(EditorSelection::single(6, 11));
        e.type_at_cursor("there");
        assert_eq!(e.text(), "hello there");
        e.state.run(undo);
        assert_eq!(e.text(), "hello world");
        let main = e.state.selection().main();
        assert_eq!((main.anchor(), main.head()), (6, 11));
        e.state.run(redo);
        assert_eq!(e.state.selection().main().head(), 11);
    }

    #[test]
    fn composition_always_joins() {
        let mut e = Clocked::new("");
        let tr = e
            .state
            .replace_selection("k")
            .user_event("input.type.compose.start");
        e.state.apply(tr);
        e.tick(5_000);
        let sel = e.state.selection().main().head();
        let tr = e
            .state
            .update([ChangeSpec::replace(sel - 1, sel, "か")])
            .with_cursor(sel - 1 + "か".len())
            .user_event("input.type.compose");
        e.state.apply(tr);
        assert_eq!(e.text(), "か");
        e.state.run(undo);
        assert_eq!(e.text(), "");
    }

    #[test]
    fn non_history_changes_are_mapped() {
        let mut e = Clocked::new("abc");
        e.state = e
            .state
            .clone()
            .with_selection(EditorSelection::single_cursor(3));
        e.type_at_cursor("d");
        let tr = e
            .state
            .update([ChangeSpec::insert(0, "X")])
            .add_to_history(false);
        e.state.apply(tr);
        assert_eq!(e.text(), "Xabcd");
        e.state.run(undo);
        assert_eq!(e.text(), "Xabc");
        assert_eq!(e.state.selection().main().head(), 4);
    }

    #[test]
    fn undo_selection_steps_through_selections() {
        let mut e = Clocked::new("abcdef");
        e.type_at_cursor("x");
        let tr = e
            .state
            .select(EditorSelection::single_cursor(4))
            .user_event("select");
        e.state.apply(tr);
        assert!(e.state.run(undo_selection));
        assert_eq!(e.state.selection().main().head(), 1);
        assert_eq!(e.text(), "xabcdef");
    }
}
