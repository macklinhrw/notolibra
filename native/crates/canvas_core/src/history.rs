//! Records by id with undo history: a generic port of the Drawing applet's
//! `DrawingStore` (`store.ts`). Changes between [`Store::begin`] and
//! [`Store::end`] form one undo step, so a whole drag or stroke undoes together;
//! loads replace the document and clear history instead of becoming edits.
//!
//! Records are immutable values behind `Arc`s, and "unchanged" means the same
//! `Arc` (the TypeScript compares object identity): writing back the record a
//! step started with cancels that record out of the step.
//!
//! Instead of listeners, every change queues a [`Change`]; the owner drains them
//! with [`Store::take_changes`] after each operation.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

/// Undo steps kept; the oldest is dropped beyond this.
pub const UNDO_LIMIT: usize = 500;

pub trait Record {
    fn id(&self) -> &str;
}

/// Where a change came from: edits and undo/redo are `User`; loads and refits are `Load`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    User,
    Load,
}

/// The ids one operation changed (added, replaced or removed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub source: Source,
    pub ids: HashSet<String>,
}

/// Each changed id's record before and after the step (`None`: absent).
type Diff<R> = HashMap<String, (Option<Arc<R>>, Option<Arc<R>>)>;

fn same<R>(a: Option<&Arc<R>>, b: Option<&Arc<R>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

pub struct Store<R> {
    records: HashMap<String, Arc<R>>,
    undo: VecDeque<Diff<R>>,
    redo: Vec<Diff<R>>,
    /// The step being built while a batch is open.
    open: Option<Diff<R>>,
    depth: usize,
    version: u64,
    changes: Vec<Change>,
}

impl<R> Default for Store<R> {
    fn default() -> Self {
        Self { records: HashMap::new(), undo: VecDeque::new(), redo: Vec::new(), open: None, depth: 0, version: 0, changes: Vec::new() }
    }
}

impl<R: Record> Store<R> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, id: &str) -> Option<&Arc<R>> {
        self.records.get(id)
    }
    pub fn has(&self, id: &str) -> bool {
        self.records.contains_key(id)
    }
    pub fn len(&self) -> usize {
        self.records.len()
    }
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
    /// Every record, in no particular order.
    pub fn iter(&self) -> impl Iterator<Item = &Arc<R>> {
        self.records.values()
    }
    /// Bumped on every change, so caches can tell when to rebuild.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Opens a step (or nests within the open one; only the outermost `end` closes it).
    pub fn begin(&mut self) {
        if self.depth == 0 {
            self.open = Some(Diff::new());
        }
        self.depth += 1;
    }
    /// Closes a level; at the outermost, records the step unless nothing really changed.
    pub fn end(&mut self) {
        if self.depth == 0 {
            return;
        }
        self.depth -= 1;
        if self.depth > 0 {
            return;
        }
        let Some(mut diff) = self.open.take() else { return };
        diff.retain(|_, (before, after)| !same(before.as_ref(), after.as_ref()));
        if !diff.is_empty() {
            self.record(diff);
        }
    }
    /// Discards the open step's changes and closes every level, e.g. when a gesture is cancelled.
    pub fn cancel(&mut self) {
        let Some(diff) = self.open.take() else { return };
        self.depth = 0;
        self.write(diff.into_iter().map(|(id, (before, _))| (id, before)).collect(), Source::User, false);
    }
    /// Runs `f` as one step. (A panic inside leaves the step open.)
    pub fn batch<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        self.begin();
        let result = f(self);
        self.end();
        result
    }
    pub fn batching(&self) -> bool {
        self.open.is_some()
    }

    /// Adds or replaces records; outside a batch, this is a step of its own.
    pub fn put(&mut self, entries: impl IntoIterator<Item = Arc<R>>) {
        let entries = entries.into_iter().map(|r| (r.id().to_owned(), Some(r))).collect();
        self.write(entries, Source::User, true);
    }
    /// Replaces records re-derived from what's loaded (e.g. text re-laid out for new
    /// fonts). Not an edit: not undoable, and reported as [`Source::Load`].
    pub fn refit(&mut self, entries: impl IntoIterator<Item = Arc<R>>) {
        let entries = entries.into_iter().map(|r| (r.id().to_owned(), Some(r))).collect();
        self.write(entries, Source::Load, false);
    }
    pub fn remove<S: AsRef<str>>(&mut self, ids: impl IntoIterator<Item = S>) {
        let entries = ids.into_iter().map(|id| (id.as_ref().to_owned(), None)).collect();
        self.write(entries, Source::User, true);
    }
    /// Replaces everything and clears history; reports every old and new id as a load.
    /// A later entry with the same id wins.
    pub fn load(&mut self, entries: impl IntoIterator<Item = Arc<R>>) {
        let mut ids: HashSet<String> = self.records.keys().cloned().collect();
        self.records = entries.into_iter().map(|r| (r.id().to_owned(), r)).collect();
        ids.extend(self.records.keys().cloned());
        self.undo.clear();
        self.redo.clear();
        self.open = None;
        self.depth = 0;
        self.changed(ids, Source::Load);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    /// Reverts the last step, returning the ids it touched (empty when there's none).
    /// An open batch is ended first, as in the TypeScript, which closes only one
    /// level: inside nested batches the step stays open.
    pub fn undo(&mut self) -> HashSet<String> {
        self.step(false)
    }
    /// Reapplies the last undone step.
    pub fn redo(&mut self) -> HashSet<String> {
        self.step(true)
    }

    /// Drains the changes made since the last call, oldest first.
    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.changes)
    }

    fn step(&mut self, forward: bool) -> HashSet<String> {
        if self.open.is_some() {
            self.end();
        }
        let diff = if forward { self.redo.pop() } else { self.undo.pop_back() };
        let Some(diff) = diff else { return HashSet::new() };
        let entries = diff.iter().map(|(id, (before, after))| (id.clone(), if forward { after.clone() } else { before.clone() })).collect();
        let ids = diff.keys().cloned().collect();
        if forward {
            self.undo.push_back(diff)
        } else {
            self.redo.push(diff)
        }
        self.write(entries, Source::User, false);
        ids
    }

    fn record(&mut self, diff: Diff<R>) {
        self.undo.push_back(diff);
        if self.undo.len() > UNDO_LIMIT {
            self.undo.pop_front();
        }
        self.redo.clear();
    }

    /// Applies entries (`None` removes). `record` adds them to the open step, or
    /// records them as a step of their own when no batch is open.
    fn write(&mut self, entries: Vec<(String, Option<Arc<R>>)>, source: Source, record: bool) {
        let mut ids = HashSet::new();
        let mut own = Diff::new();
        let mut diff = match (record, &mut self.open) {
            (false, _) => None,
            (true, Some(open)) => Some(open),
            (true, None) => Some(&mut own),
        };
        for (id, next) in entries {
            let previous = self.records.get(&id).cloned();
            if same(previous.as_ref(), next.as_ref()) {
                continue;
            }
            match &next {
                Some(record) => self.records.insert(id.clone(), record.clone()),
                None => self.records.remove(&id),
            };
            if let Some(diff) = diff.as_deref_mut() {
                let before = match diff.remove(&id) {
                    Some((before, _)) => before,
                    None => previous,
                };
                diff.insert(id.clone(), (before, next));
            }
            ids.insert(id);
        }
        if ids.is_empty() {
            return;
        }
        if record && self.open.is_none() {
            self.record(own);
        }
        self.changed(ids, source);
    }

    fn changed(&mut self, ids: HashSet<String>, source: Source) {
        self.version += 1;
        self.changes.push(Change { source, ids });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct Shape {
        id: String,
        x: f64,
    }
    impl Record for Shape {
        fn id(&self) -> &str {
            &self.id
        }
    }
    fn shape(id: &str, x: f64) -> Arc<Shape> {
        Arc::new(Shape { id: id.into(), x })
    }
    fn ids(list: &[&str]) -> HashSet<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// tests/drawings.test.ts, "drawing history".
    #[test]
    fn undoes_a_gesture_as_one_step_and_discards_cancelled_gestures() {
        let mut store = Store::new();
        store.begin();
        store.put([shape("a", 0.0)]);
        store.put([shape("a", 5.0)]);
        store.put([shape("a", 9.0)]);
        store.end();
        store.put([shape("b", 0.0)]);
        assert!(store.has("a") && store.has("b"));
        assert_eq!(store.undo(), ids(&["b"]));
        assert!(!store.has("b"));
        store.undo();
        assert!(!store.has("a"));
        store.redo();
        assert_eq!(store.get("a").unwrap().x, 9.0);
        store.begin();
        store.put([shape("a", 50.0)]);
        store.cancel();
        assert_eq!(store.get("a").unwrap().x, 9.0);
        store.load([shape("c", 0.0)]);
        assert!(!store.can_undo() && !store.can_redo());
        assert!(store.has("c") && !store.has("a") && store.len() == 1);
    }

    #[test]
    fn nested_batches_close_at_the_outermost_end() {
        let mut store = Store::new();
        store.begin();
        store.begin();
        store.put([shape("a", 1.0)]);
        store.end();
        assert!(store.batching() && !store.can_undo());
        store.put([shape("b", 1.0)]);
        store.end();
        assert!(!store.batching());
        assert_eq!(store.undo(), ids(&["a", "b"]));
        assert!(store.is_empty());
        store.end(); // Unbalanced ends are ignored.
        assert!(!store.batching());
        let value = store.batch(|s| {
            s.put([shape("c", 1.0)]);
            s.remove(["c"]);
            7
        });
        assert_eq!(value, 7);
        assert!(!store.can_undo(), "added then removed: an empty step isn't recorded");
        assert!(store.can_redo(), "…so redo history survives");
    }

    #[test]
    fn identity_decides_what_changed() {
        let mut store = Store::new();
        let a = shape("a", 1.0);
        store.put([a.clone()]);
        let version = store.version();
        store.take_changes();
        store.put([a.clone()]);
        assert_eq!(store.version(), version, "the same Arc is no change");
        assert!(store.take_changes().is_empty());
        // Moving away and back within a step cancels out.
        store.batch(|s| {
            s.put([shape("a", 2.0)]);
            s.put([a.clone()]);
        });
        assert_eq!(store.undo(), ids(&["a"]), "only the original put is left to undo");
        assert!(!store.can_undo());
        // An equal but distinct value is a change.
        store.redo();
        store.put([shape("a", 1.0)]);
        assert!(!Arc::ptr_eq(store.get("a").unwrap(), &a));
        assert!(!store.can_redo());
    }

    #[test]
    fn cancel_restores_and_closes_every_level() {
        let mut store = Store::new();
        store.put([shape("a", 1.0)]);
        store.begin();
        store.begin();
        store.put([shape("a", 2.0), shape("b", 0.0)]);
        store.remove(["a"]);
        store.take_changes();
        store.cancel();
        assert!(!store.batching());
        assert_eq!(store.get("a").unwrap().x, 1.0);
        assert!(!store.has("b"));
        assert_eq!(store.take_changes(), vec![Change { source: Source::User, ids: ids(&["a", "b"]) }]);
        store.end();
        assert_eq!(store.undo(), ids(&["a"]), "the cancelled step left no history");
        assert!(!store.can_undo());
        store.cancel(); // No batch: nothing happens.
    }

    #[test]
    fn edits_outside_batches_are_steps_and_clear_redo() {
        let mut store = Store::new();
        store.put([shape("a", 1.0)]);
        store.put([shape("b", 1.0)]);
        store.remove(["a", "missing"]);
        assert!(!store.has("a"));
        assert_eq!(store.undo(), ids(&["a"]));
        assert!(store.has("a") && store.can_redo());
        store.put([shape("c", 1.0)]);
        assert!(!store.can_redo());
        assert_eq!(store.undo(), ids(&["c"]));
        assert_eq!(store.undo(), ids(&["b"]));
        assert_eq!(store.undo(), ids(&["a"]));
        assert!(store.undo().is_empty() && store.is_empty());
    }

    #[test]
    fn undo_ends_an_open_batch_first() {
        let mut store = Store::new();
        store.begin();
        store.put([shape("a", 1.0)]);
        assert_eq!(store.undo(), ids(&["a"]));
        assert!(!store.batching() && !store.has("a") && store.can_redo());
    }

    #[test]
    fn history_is_capped() {
        let mut store = Store::new();
        for i in 0..UNDO_LIMIT + 100 {
            store.put([shape("a", i as f64)]);
        }
        let mut steps = 0;
        while store.can_undo() {
            store.undo();
            steps += 1;
        }
        assert_eq!(steps, UNDO_LIMIT);
        assert_eq!(store.get("a").unwrap().x, 99.0);
    }

    #[test]
    fn refits_and_loads_are_not_edits() {
        let mut store = Store::new();
        store.refit([shape("a", 1.0)]);
        assert!(store.has("a") && !store.can_undo());
        store.put([shape("b", 1.0)]);
        store.begin();
        store.refit([shape("b", 2.0)]);
        store.end();
        assert_eq!(store.undo(), ids(&["b"]), "the refit didn't join the open step");
        assert!(!store.has("b") && store.has("a"));
        let changes = store.take_changes();
        assert_eq!(changes.iter().map(|c| c.source).collect::<Vec<_>>(), vec![Source::Load, Source::User, Source::Load, Source::User]);
        let version = store.version();
        store.load([shape("x", 0.0), shape("y", 0.0)]);
        assert_eq!(store.version(), version + 1);
        assert_eq!(store.take_changes(), vec![Change { source: Source::Load, ids: ids(&["a", "x", "y"]) }]);
        assert_eq!(store.iter().count(), 2);
    }
}
