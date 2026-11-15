//! Shapes and pages by id with undo history: a port of `DrawingStore` (`src/drawings/store.ts`)
//! over the generic [`canvas_core::history::Store`]. Changes between [`DrawingStore::begin`] and
//! [`DrawingStore::end`] form one undo step, so a whole drag or stroke undoes together; loads
//! replace the document and clear history instead of becoming edits.
//!
//! Pages share the store with shapes (ids are unique across both), so adding, renaming and
//! deleting a page undoes like any edit. Shapes are held as `Arc<Shape>` so renderers and the
//! file writer can cache by allocation; a record is replaced, never mutated.
//!
//! The z-ordered shape list ([`DrawingStore::shapes`]) is kept sorted incrementally: the editor
//! reads it on nearly every operation, and re-sorting thousands of shapes on each pointer move of
//! a stroke (as the TypeScript's lazily rebuilt `all()` does) would be the hot spot.

use crate::model::{PageRecord, Shape, by_index};
pub use canvas_core::history::{Change, Source};
use canvas_core::history::{Record, Store};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// A store record: a shape or a page.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Shape(Arc<Shape>),
    Page(PageRecord),
}

impl Record for Entry {
    fn id(&self) -> &str {
        match self {
            Entry::Shape(shape) => &shape.id,
            Entry::Page(page) => &page.id,
        }
    }
}

/// The entry's shape, if it is one.
pub fn shape_of(entry: &Entry) -> Option<&Shape> {
    match entry {
        Entry::Shape(shape) => Some(shape),
        Entry::Page(_) => None,
    }
}

fn arc_of(entry: &Entry) -> Option<&Arc<Shape>> {
    match entry {
        Entry::Shape(shape) => Some(shape),
        Entry::Page(_) => None,
    }
}

fn wrap(shape: Shape) -> Arc<Entry> {
    let shape = Arc::new(shape);
    crate::geometry::track(&shape);
    Arc::new(Entry::Shape(shape))
}

#[derive(Default)]
pub struct DrawingStore {
    inner: Store<Entry>,
    /// Every shape in z-order (`byIndex`), across pages.
    sorted: Vec<Arc<Shape>>,
    /// The index each sorted shape was filed under, to find it again when it changes.
    filed: HashMap<String, String>,
    pages: Vec<PageRecord>,
    changes: Vec<Change>,
}

impl DrawingStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, id: &str) -> Option<&Shape> {
        self.inner.get(id).and_then(|entry| shape_of(entry))
    }
    pub fn get_arc(&self, id: &str) -> Option<&Arc<Shape>> {
        self.inner.get(id).and_then(|entry| arc_of(entry))
    }
    pub fn page(&self, id: &str) -> Option<&PageRecord> {
        match self.inner.get(id).map(|entry| &**entry) {
            Some(Entry::Page(page)) => Some(page),
            _ => None,
        }
    }
    pub fn has(&self, id: &str) -> bool {
        self.inner.has(id)
    }
    /// The number of shapes (`size`).
    pub fn len(&self) -> usize {
        self.sorted.len()
    }
    pub fn is_empty(&self) -> bool {
        self.sorted.is_empty()
    }
    /// Shapes in z-order across all pages (`all()`); stable until the next change.
    pub fn shapes(&self) -> &[Arc<Shape>] {
        &self.sorted
    }
    /// [`Self::shapes`] as plain references.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Shape> + ExactSizeIterator {
        self.sorted.iter().map(|shape| &**shape)
    }
    /// Pages in index order.
    pub fn pages(&self) -> &[PageRecord] {
        &self.pages
    }
    /// Bumped on every change.
    pub fn version(&self) -> u64 {
        self.inner.version()
    }

    pub fn begin(&mut self) {
        self.inner.begin();
    }
    pub fn end(&mut self) {
        self.inner.end();
    }
    /// Discards the open step's changes, e.g. when a gesture is cancelled.
    pub fn cancel(&mut self) {
        self.inner.cancel();
        self.sync();
    }
    /// Runs `f` as one step.
    pub fn batch<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        self.begin();
        let result = f(self);
        self.end();
        result
    }
    pub fn batching(&self) -> bool {
        self.inner.batching()
    }

    /// Adds or replaces shapes; outside a batch, this is a step of its own.
    pub fn put(&mut self, shapes: impl IntoIterator<Item = Shape>) {
        self.inner.put(shapes.into_iter().map(wrap));
        self.sync();
    }
    /// Writes back shapes that already live behind `Arc`s (writing a shape's current `Arc`
    /// is no change, as in the TypeScript's identity checks).
    pub fn put_arcs(&mut self, shapes: impl IntoIterator<Item = Arc<Shape>>) {
        self.inner.put(shapes.into_iter().map(|shape| {
            crate::geometry::track(&shape);
            Arc::new(Entry::Shape(shape))
        }));
        self.sync();
    }
    pub fn put_pages(&mut self, pages: impl IntoIterator<Item = PageRecord>) {
        self.inner.put(pages.into_iter().map(|page| Arc::new(Entry::Page(page))));
        self.sync();
    }
    /// Replaces shapes re-laid out for the loaded fonts. Not an edit: it isn't undoable and
    /// reports [`Source::Load`], so it doesn't mark the drawing changed.
    pub fn refit(&mut self, shapes: impl IntoIterator<Item = Shape>) {
        self.inner.refit(shapes.into_iter().map(wrap));
        self.sync();
    }
    /// Removes shapes or pages by id.
    pub fn remove<S: AsRef<str>>(&mut self, ids: impl IntoIterator<Item = S>) {
        self.inner.remove(ids);
        self.sync();
    }
    /// Replaces everything and clears history (a later record with the same id wins).
    pub fn load(&mut self, shapes: impl IntoIterator<Item = Shape>, pages: impl IntoIterator<Item = PageRecord>) {
        let pages = pages.into_iter().map(|page| Arc::new(Entry::Page(page)));
        self.inner.load(pages.chain(shapes.into_iter().map(wrap)).collect::<Vec<_>>());
        self.sync();
    }

    pub fn can_undo(&self) -> bool {
        self.inner.can_undo()
    }
    pub fn can_redo(&self) -> bool {
        self.inner.can_redo()
    }
    /// Reverts the last step, returning the ids it touched.
    pub fn undo(&mut self) -> HashSet<String> {
        let ids = self.inner.undo();
        self.sync();
        ids
    }
    pub fn redo(&mut self) -> HashSet<String> {
        let ids = self.inner.redo();
        self.sync();
        ids
    }
    /// Drains the changes made since the last call, oldest first (the TypeScript's listeners).
    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.changes)
    }

    /// Brings the sorted views up to date with the inner store's changes, then queues them.
    fn sync(&mut self) {
        let changes = self.inner.take_changes();
        if changes.is_empty() {
            return;
        }
        let touched: usize = changes.iter().map(|change| change.ids.len()).sum();
        let mut pages = false;
        if touched > 64 && touched * 8 > self.sorted.len() {
            self.rebuild();
            pages = true;
        } else {
            for id in changes.iter().flat_map(|change| change.ids.iter()) {
                pages |= self.refile(id);
            }
        }
        if pages {
            self.pages =
                self.inner.iter().filter_map(|entry| if let Entry::Page(page) = &**entry { Some(page.clone()) } else { None }).collect();
            self.pages.sort_by(|a, b| a.index.cmp(&b.index));
        }
        self.changes.extend(changes);
    }

    fn rebuild(&mut self) {
        self.sorted = self.inner.iter().filter_map(|entry| arc_of(entry).cloned()).collect();
        self.sorted.sort_by(|a, b| by_index(a, b));
        self.filed = self.sorted.iter().map(|shape| (shape.id.clone(), shape.index.clone())).collect();
    }

    /// Moves one id to its current place in the sorted list; returns whether a page was involved.
    fn refile(&mut self, id: &str) -> bool {
        let mut page = true;
        if let Some(index) = self.filed.remove(id) {
            page = false;
            if let Ok(at) = self.sorted.binary_search_by(|shape| key_cmp(shape, &index, id)) {
                self.sorted.remove(at);
            }
        }
        match self.inner.get(id).map(|entry| &**entry) {
            Some(Entry::Shape(shape)) => {
                let at = self.sorted.binary_search_by(|other| key_cmp(other, &shape.index, &shape.id)).unwrap_or_else(|at| at);
                self.sorted.insert(at, shape.clone());
                self.filed.insert(shape.id.clone(), shape.index.clone());
                page = false;
            }
            Some(Entry::Page(_)) => page = true,
            None => {}
        }
        page
    }
}

fn key_cmp(shape: &Shape, index: &str, id: &str) -> Ordering {
    shape.index.as_str().cmp(index).then_with(|| shape.id.as_str().cmp(id))
}
