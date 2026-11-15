//! Board items by id with undo history (`src/artboard/store.ts`).
//!
//! Changes between `begin` and `end` form one step, so a whole drag undoes
//! together; a step whose items end as they started is dropped. Loading from
//! disk replaces everything and clears history instead of becoming an edit.
//! Items are shared (`Arc`), so a drag's per-move puts copy only the items
//! that move.

use crate::geometry::Lookup;
use crate::model::{Item, by_z, same_item};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

type Entry = Option<Arc<Item>>;
type Diff = HashMap<String, (Entry, Entry)>;

/// PureRef keeps 200 undo steps by default (`historyLimit`).
pub const HISTORY_LIMIT: usize = 200;

/// Where a change came from (`ChangeSource`): an edit, or a load (or a refit
/// after fonts load), which isn't saved by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    User,
    Load,
}

#[derive(Default)]
pub struct BoardStore {
    items: HashMap<String, Arc<Item>>,
    sorted: RefCell<Option<Arc<[Arc<Item>]>>>,
    members: RefCell<Option<HashMap<String, Vec<Arc<Item>>>>>,
    undo_stack: Vec<Diff>,
    redo_stack: Vec<Diff>,
    open: Option<Diff>,
    depth: usize,
    version: u64,
    user_version: u64,
    last: Option<(Source, HashSet<String>)>,
}

impl BoardStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// A store holding `items`, as loaded from a file.
    pub fn with(items: Vec<Item>) -> Self {
        let mut store = Self::new();
        store.load(items);
        store
    }

    pub fn get(&self, id: &str) -> Option<Arc<Item>> {
        self.items.get(id).cloned()
    }
    pub fn item(&self, id: &str) -> Option<&Arc<Item>> {
        self.items.get(id)
    }
    pub fn has(&self, id: &str) -> bool {
        self.items.contains_key(id)
    }
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    /// Bumped by every change.
    pub fn version(&self) -> u64 {
        self.version
    }
    /// Bumped by every user change (what the host saves).
    pub fn user_version(&self) -> u64 {
        self.user_version
    }
    /// The last change's source and ids.
    pub fn last_change(&self) -> Option<&(Source, HashSet<String>)> {
        self.last.as_ref()
    }

    /// All items in painting order; stable until the next change.
    pub fn all(&self) -> Arc<[Arc<Item>]> {
        if let Some(sorted) = &*self.sorted.borrow() {
            return sorted.clone();
        }
        let mut list: Vec<Arc<Item>> = self.items.values().cloned().collect();
        list.sort_by(|a, b| by_z(a, b));
        let sorted: Arc<[Arc<Item>]> = list.into();
        *self.sorted.borrow_mut() = Some(sorted.clone());
        sorted
    }

    /// Direct members of a group (or top-level items for `""`), in painting order.
    pub fn children(&self, id: &str) -> Vec<Arc<Item>> {
        if self.members.borrow().is_none() {
            let mut members: HashMap<String, Vec<Arc<Item>>> = HashMap::new();
            for item in self.all().iter() {
                let parent = item.parent.as_deref().filter(|p| self.items.get(*p).is_some_and(|g| g.is_group())).unwrap_or("");
                members.entry(parent.to_owned()).or_default().push(item.clone());
            }
            *self.members.borrow_mut() = Some(members);
        }
        self.members.borrow().as_ref().and_then(|m| m.get(id).cloned()).unwrap_or_default()
    }

    /// The item's group, if it is in one that still exists.
    pub fn parent_of(&self, item: &Item) -> Option<Arc<Item>> {
        item.parent.as_deref().and_then(|p| self.items.get(p)).filter(|g| g.is_group()).cloned()
    }

    /// Every member at any depth.
    pub fn descendants(&self, id: &str) -> Vec<Arc<Item>> {
        let mut out = Vec::new();
        self.collect_descendants(id, &mut out, 0);
        out
    }
    fn collect_descendants(&self, id: &str, out: &mut Vec<Arc<Item>>, depth: usize) {
        if depth > 32 {
            return;
        }
        for child in self.children(id) {
            let group = child.is_group().then(|| child.id.clone());
            out.push(child);
            if let Some(group) = group {
                self.collect_descendants(&group, out, depth + 1);
            }
        }
    }

    pub fn begin(&mut self) {
        if self.depth == 0 {
            self.open = Some(Diff::new());
        }
        self.depth += 1;
    }
    pub fn end(&mut self) {
        if self.depth == 0 {
            return;
        }
        self.depth -= 1;
        if self.depth > 0 {
            return;
        }
        let Some(mut diff) = self.open.take() else { return };
        diff.retain(|_, (before, after)| !same_item(before.as_deref(), after.as_deref()));
        if !diff.is_empty() {
            self.record(diff);
        }
    }
    /// Discards the open step's changes, e.g. when a gesture is cancelled.
    pub fn cancel(&mut self) {
        let Some(diff) = self.open.take() else { return };
        self.depth = 0;
        self.write(diff.into_iter().map(|(id, (before, _))| (id, before)).collect(), Source::User, false);
    }
    pub fn batch<T>(&mut self, action: impl FnOnce(&mut Self) -> T) -> T {
        self.begin();
        let result = action(self);
        self.end();
        result
    }
    pub fn batching(&self) -> bool {
        self.open.is_some()
    }

    pub fn put(&mut self, items: Vec<Item>) {
        self.write(items.into_iter().map(|item| (item.id.clone(), Some(Arc::new(item)))).collect(), Source::User, true);
    }
    /// Replaces notes laid out again for loaded fonts: not an edit, so not
    /// undoable and not saved by itself.
    pub fn refit(&mut self, items: Vec<Item>) {
        self.write(items.into_iter().map(|item| (item.id.clone(), Some(Arc::new(item)))).collect(), Source::Load, false);
    }
    pub fn remove<S: AsRef<str>>(&mut self, ids: impl IntoIterator<Item = S>) {
        self.write(ids.into_iter().map(|id| (id.as_ref().to_owned(), None)).collect(), Source::User, true);
    }
    pub fn load(&mut self, items: Vec<Item>) {
        let mut ids: HashSet<String> = self.items.keys().cloned().collect();
        ids.extend(items.iter().map(|item| item.id.clone()));
        self.items = items.into_iter().map(|item| (item.id.clone(), Arc::new(item))).collect();
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.open = None;
        self.depth = 0;
        self.changed(ids, Source::Load);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }
    pub fn undo(&mut self) -> HashSet<String> {
        self.step(true)
    }
    pub fn redo(&mut self) -> HashSet<String> {
        self.step(false)
    }
    fn step(&mut self, undo: bool) -> HashSet<String> {
        if self.open.is_some() {
            self.end();
        }
        let diff = if undo { self.undo_stack.pop() } else { self.redo_stack.pop() };
        let Some(diff) = diff else { return HashSet::new() };
        let ids: HashSet<String> = diff.keys().cloned().collect();
        let entries = diff.iter().map(|(id, (before, after))| (id.clone(), if undo { before.clone() } else { after.clone() })).collect();
        if undo {
            self.redo_stack.push(diff)
        } else {
            self.undo_stack.push(diff)
        }
        self.write(entries, Source::User, false);
        ids
    }
    fn record(&mut self, diff: Diff) {
        self.undo_stack.push(diff);
        if self.undo_stack.len() > HISTORY_LIMIT {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    fn write(&mut self, entries: Vec<(String, Entry)>, source: Source, record: bool) {
        let mut ids = HashSet::new();
        let mut standalone = (record && self.open.is_none()).then(Diff::new);
        for (id, next) in entries {
            let previous = self.items.get(&id).cloned();
            let unchanged = match (&previous, &next) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
            if unchanged {
                continue;
            }
            match &next {
                Some(item) => self.items.insert(id.clone(), item.clone()),
                None => self.items.remove(&id),
            };
            if record {
                let diff = match standalone.as_mut() {
                    Some(diff) => diff,
                    None => self.open.as_mut().expect("open step"),
                };
                let before = diff.get(&id).map_or(previous, |(before, _)| before.clone());
                diff.insert(id.clone(), (before, next));
            }
            ids.insert(id);
        }
        if ids.is_empty() {
            return;
        }
        if let Some(mut diff) = standalone {
            diff.retain(|_, (before, after)| !same_item(before.as_deref(), after.as_deref()));
            if !diff.is_empty() {
                self.record(diff);
            }
        }
        self.changed(ids, source);
    }
    fn changed(&mut self, ids: HashSet<String>, source: Source) {
        *self.sorted.borrow_mut() = None;
        *self.members.borrow_mut() = None;
        self.version += 1;
        if source == Source::User {
            self.user_version += 1;
        }
        self.last = Some((source, ids));
    }
}

impl Lookup for BoardStore {
    fn get(&self, id: &str) -> Option<Arc<Item>> {
        BoardStore::get(self, id)
    }
    fn children(&self, id: &str) -> Vec<Arc<Item>> {
        BoardStore::children(self, id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{group, image};

    fn moved(store: &BoardStore, id: &str, x: f64) -> Item {
        let mut item = (*store.get(id).unwrap()).clone();
        item.x = x;
        item
    }

    #[test]
    fn groups_a_drag_and_drops_steps_that_change_nothing() {
        let mut store = BoardStore::with(vec![image("a", "a0", 0., 0., 100., 50.)]);
        store.begin();
        let next = moved(&store, "a", 50.);
        store.put(vec![next]);
        let next = moved(&store, "a", 80.);
        store.put(vec![next]);
        store.end();
        assert!(store.can_undo());
        store.undo();
        assert_eq!(store.get("a").unwrap().x, 0.);
        store.redo();
        assert_eq!(store.get("a").unwrap().x, 80.);
        let before = (*store.get("a").unwrap()).clone();
        store.begin();
        store.put(vec![Item { x: 99., ..before.clone() }]);
        store.put(vec![before]);
        store.end();
        store.undo();
        assert_eq!(store.get("a").unwrap().x, 0.);
    }

    #[test]
    fn cancels_and_caps_history() {
        let mut store = BoardStore::with(vec![image("a", "a0", 0., 0., 100., 50.)]);
        store.begin();
        let next = moved(&store, "a", 5.);
        store.put(vec![next]);
        store.cancel();
        assert_eq!(store.get("a").unwrap().x, 0.);
        for i in 1..=HISTORY_LIMIT + 20 {
            let next = moved(&store, "a", i as f64);
            store.put(vec![next]);
        }
        let mut steps = 0;
        while store.can_undo() {
            store.undo();
            steps += 1;
        }
        assert_eq!(steps, HISTORY_LIMIT);
    }

    #[test]
    fn tracks_group_members() {
        let mut a = image("a", "a1", 0., 0., 10., 10.);
        a.parent = Some("g".into());
        let store = BoardStore::with(vec![group("g", "a0"), a, image("b", "a2", 0., 0., 100., 50.)]);
        assert_eq!(store.children("g").iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["a"]);
        assert_eq!(store.children("").iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["g", "b"]);
    }
}
