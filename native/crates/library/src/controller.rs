//! The open library (`src/library/controller.ts`): its data, the view
//! (scope, search, filters, sort, layout, selection), and every edit as a new
//! snapshot with undo. The host writes the data to Markdown when edits
//! settle; [`LibraryController::edits`] counts the changes to write.

use crate::fractional;
use crate::layout::Layout;
use crate::model::{
    FileKind, FolderColor, LibraryData, LibraryFolder, LibraryItem, RuleGroup, RuleNode, Shortcut, ShortcutKind, SmartFolder, TagGroup,
    item_path, new_id,
};
use crate::query::{self, Counts, Filters, QueryInput, Scope, Sort, SortKey};
use canvas_core::json::Value;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Arc;

/// What the grid shows and how.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewState {
    pub scope: Scope,
    pub search: String,
    pub filters: Filters,
    pub sort: Sort,
    pub layout: Layout,
    /// The thumbnail size slider, 75–600.
    pub size: f64,
    pub with_subfolders: bool,
    pub seed: f64,
    pub selection: Vec<String>,
    pub anchor: Option<String>,
    /// The item open in the viewer.
    pub viewer: Option<String>,
    pub show_filters: bool,
    pub show_inspector: bool,
    pub show_sidebar: bool,
}

impl Default for ViewState {
    fn default() -> Self {
        ViewState {
            scope: Scope::All,
            search: String::new(),
            filters: Filters::default(),
            sort: Sort { key: SortKey::Added, descending: true },
            layout: Layout::Justified,
            size: 220.,
            with_subfolders: false,
            seed: 1.,
            selection: Vec::new(),
            anchor: None,
            viewer: None,
            show_filters: false,
            show_inspector: true,
            show_sidebar: true,
        }
    }
}

/// The part of the view kept per device, with the Electron app's
/// `localStorage['notolibra-library-view']` keys.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SavedView {
    pub sort: Sort,
    pub layout: Layout,
    pub size: f64,
    pub with_subfolders: bool,
    pub show_inspector: bool,
    pub show_sidebar: bool,
}

impl Default for SavedView {
    fn default() -> Self {
        let view = ViewState::default();
        SavedView {
            sort: view.sort,
            layout: view.layout,
            size: view.size,
            with_subfolders: view.with_subfolders,
            show_inspector: view.show_inspector,
            show_sidebar: view.show_sidebar,
        }
    }
}

/// A change to the view (`setView(patch)`); `None` leaves a field as it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewPatch {
    pub scope: Option<Scope>,
    pub search: Option<String>,
    pub filters: Option<Filters>,
    pub sort: Option<Sort>,
    pub layout: Option<Layout>,
    pub size: Option<f64>,
    pub with_subfolders: Option<bool>,
    pub seed: Option<f64>,
    pub selection: Option<Vec<String>>,
    pub anchor: Option<Option<String>>,
    pub viewer: Option<Option<String>>,
    pub show_filters: Option<bool>,
    pub show_inspector: Option<bool>,
    pub show_sidebar: Option<bool>,
}

pub const UNDO_LIMIT: usize = 100;

/// Details filled in after an item is added (`annotate`): no undo step and
/// no new modified time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Annotation {
    pub palette: Option<Vec<(String, f64)>>,
    pub w: Option<f64>,
    pub h: Option<f64>,
    pub duration: Option<f64>,
}

/// A change to items (`updateItems(ids, patch)`): `Some(None)` (or an empty
/// string or palette) removes an optional field.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemPatch {
    pub name: Option<String>,
    pub rating: Option<Option<u8>>,
    pub url: Option<Option<String>>,
    pub note: Option<Option<String>>,
    pub tags: Option<Vec<String>>,
    pub folders: Option<Vec<String>>,
    pub palette: Option<Option<Vec<(String, f64)>>>,
}

/// A change to a folder (`updateFolder`): `Some(None)` removes a field.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FolderPatch {
    pub name: Option<String>,
    pub color: Option<Option<FolderColor>>,
    pub description: Option<Option<String>>,
    pub icon: Option<Option<String>>,
}

/// A smart folder as its editor saves it (`saveSmartFolder`).
#[derive(Clone, Debug, PartialEq)]
pub struct SmartFolderDraft {
    pub id: Option<String>,
    pub name: String,
    pub parent: Option<String>,
    pub color: Option<FolderColor>,
    pub rules: RuleGroup,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectMode {
    Replace,
    /// ⌘-click.
    Toggle,
    /// ⇧-click: from the anchor through the visible order.
    Extend,
}

struct Step {
    data: LibraryData,
    label: &'static str,
}

/// The key the visible list is cached under.
#[derive(Clone, PartialEq)]
struct VisibleKey {
    scope: Scope,
    search: String,
    filters: Filters,
    sort: Sort,
    seed: f64,
    with_subfolders: bool,
}

type Clock = Box<dyn Fn() -> f64 + Send>;
/// The grid's items, shared until the data or the view changes.
pub type Visible = Arc<Vec<Arc<LibraryItem>>>;
type Random = Box<dyn FnMut() -> f64 + Send>;

pub struct LibraryController {
    pub data: LibraryData,
    pub view: ViewState,
    /// Changes with each edit, undo and annotation.
    pub version: u64,
    /// Changes with each view change.
    pub view_version: u64,
    pub readonly: bool,
    /// Data changes the host hasn't written yet (`onEdit` listeners).
    edits: u64,
    undo_stack: Vec<Step>,
    redo_stack: Vec<Step>,
    visible: Option<(u64, VisibleKey, Visible)>,
    counts: Option<(u64, Arc<Counts>)>,
    clock: Clock,
    random: Random,
}

fn system_now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0., |d| d.as_millis() as f64)
}

impl Default for LibraryController {
    fn default() -> Self {
        Self::new(SavedView::default())
    }
}

impl LibraryController {
    /// A controller with the device's saved view (`loadView`).
    pub fn new(saved: SavedView) -> Self {
        let view = ViewState {
            sort: saved.sort,
            layout: saved.layout,
            size: saved.size,
            with_subfolders: saved.with_subfolders,
            show_inspector: saved.show_inspector,
            show_sidebar: saved.show_sidebar,
            ..ViewState::default()
        };
        LibraryController {
            data: LibraryData::default(),
            view,
            version: 0,
            view_version: 0,
            readonly: false,
            edits: 0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            visible: None,
            counts: None,
            clock: Box::new(system_now),
            random: Box::new(crate::model::random_unit),
        }
    }

    /// Times for edits and queries (milliseconds since the epoch).
    pub fn set_clock(&mut self, clock: impl Fn() -> f64 + Send + 'static) {
        self.clock = Box::new(clock);
    }

    /// `Math.random()` for the random scope's seed.
    pub fn set_random(&mut self, random: impl FnMut() -> f64 + Send + 'static) {
        self.random = Box::new(random);
    }

    pub fn now(&self) -> f64 {
        (self.clock)()
    }

    /// The view's part kept per device.
    pub fn saved_view(&self) -> SavedView {
        let v = &self.view;
        SavedView {
            sort: v.sort,
            layout: v.layout,
            size: v.size,
            with_subfolders: v.with_subfolders,
            show_inspector: v.show_inspector,
            show_sidebar: v.show_sidebar,
        }
    }

    /// Data changes since the host last took them.
    pub fn take_edits(&mut self) -> bool {
        std::mem::take(&mut self.edits) > 0
    }

    pub fn has_edits(&self) -> bool {
        self.edits > 0
    }

    fn edited(&mut self) {
        self.edits += 1;
    }

    /// Replaces the data from the note (not an edit): history is cleared.
    pub fn load(&mut self, data: LibraryData) {
        self.data = data;
        self.version += 1;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.prune_selection();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// The label of the step undo would take back.
    pub fn undo_label(&self) -> Option<&'static str> {
        self.undo_stack.last().map(|step| step.label)
    }

    /// Applies an edit as one undo step; false when it changed nothing or the
    /// library is read-only. The edit gets a copy sharing every list; lists
    /// it replaces count as changed.
    pub fn edit(&mut self, label: &'static str, change: impl FnOnce(&mut LibraryData)) -> bool {
        if self.readonly {
            return false;
        }
        let mut draft = self.data.clone();
        change(&mut draft);
        if draft.same_lists(&self.data) {
            return false;
        }
        let previous = std::mem::replace(&mut self.data, draft);
        self.undo_stack.push(Step { data: previous, label });
        if self.undo_stack.len() > UNDO_LIMIT {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.version += 1;
        self.prune_selection();
        self.edited();
        true
    }

    /// Fills in derived details (palette, dimensions, duration) without an
    /// undo step or a new modified time; the history's copies get them too.
    pub fn annotate(&mut self, id: &str, patch: &Annotation) {
        let apply = |data: &mut LibraryData| {
            let Some(at) = data.items.iter().position(|item| item.id == id) else { return false };
            let mut item = (*data.items[at]).clone();
            if let Some(palette) = &patch.palette {
                item.palette = Some(palette.clone());
            }
            if patch.w.is_some() {
                item.w = patch.w;
            }
            if patch.h.is_some() {
                item.h = patch.h;
            }
            if patch.duration.is_some() {
                item.duration = patch.duration;
            }
            let mut items = (*data.items).clone();
            items[at] = Arc::new(item);
            data.items = Arc::new(items);
            true
        };
        if !apply(&mut self.data) {
            return;
        }
        self.version += 1;
        for step in self.undo_stack.iter_mut().chain(self.redo_stack.iter_mut()) {
            apply(&mut step.data);
        }
        self.edited();
    }

    pub fn undo(&mut self) {
        let Some(step) = self.undo_stack.pop() else { return };
        let current = std::mem::replace(&mut self.data, step.data);
        self.redo_stack.push(Step { data: current, label: step.label });
        self.version += 1;
        self.prune_selection();
        self.edited();
    }

    pub fn redo(&mut self) {
        let Some(step) = self.redo_stack.pop() else { return };
        let current = std::mem::replace(&mut self.data, step.data);
        self.undo_stack.push(Step { data: current, label: step.label });
        self.version += 1;
        self.prune_selection();
        self.edited();
    }

    // ── View ─────────────────────────────────────────────────────────────

    /// `setView(patch)`. A new scope clears the selection (unless the patch
    /// sets one) and the anchor; the random scope draws a new seed.
    pub fn set_view(&mut self, patch: ViewPatch) {
        let scope_changed = patch.scope.as_ref().is_some_and(|scope| *scope != self.view.scope);
        let seed = self.view.seed;
        let v = &mut self.view;
        if let Some(scope) = patch.scope.clone() {
            v.scope = scope;
        }
        if let Some(search) = patch.search {
            v.search = search;
        }
        if let Some(filters) = patch.filters {
            v.filters = filters;
        }
        if let Some(sort) = patch.sort {
            v.sort = sort;
        }
        if let Some(layout) = patch.layout {
            v.layout = layout;
        }
        if let Some(size) = patch.size {
            v.size = size;
        }
        if let Some(with) = patch.with_subfolders {
            v.with_subfolders = with;
        }
        if let Some(seed) = patch.seed {
            v.seed = seed;
        }
        if let Some(selection) = patch.selection.clone() {
            v.selection = selection;
        }
        if let Some(anchor) = patch.anchor {
            v.anchor = anchor;
        }
        if let Some(viewer) = patch.viewer {
            v.viewer = viewer;
        }
        if let Some(show) = patch.show_filters {
            v.show_filters = show;
        }
        if let Some(show) = patch.show_inspector {
            v.show_inspector = show;
        }
        if let Some(show) = patch.show_sidebar {
            v.show_sidebar = show;
        }
        if scope_changed {
            self.view.selection = patch.selection.unwrap_or_default();
            self.view.anchor = None;
            self.view.seed = if self.view.scope == Scope::Random { ((self.random)() * 1e9).floor() } else { seed };
        }
        self.view_version += 1;
    }

    /// The items the grid shows now, cached per data version and view.
    pub fn visible(&mut self) -> Visible {
        let v = &self.view;
        let key = VisibleKey {
            scope: v.scope.clone(),
            search: v.search.clone(),
            filters: v.filters.clone(),
            sort: v.sort,
            seed: v.seed,
            with_subfolders: v.with_subfolders,
        };
        if let Some((version, cached, items)) = &self.visible
            && *version == self.version
            && *cached == key
        {
            return items.clone();
        }
        let input = QueryInput {
            scope: key.scope.clone(),
            search: key.search.clone(),
            filters: key.filters.clone(),
            sort: key.sort,
            seed: key.seed,
            with_subfolders: key.with_subfolders,
            now: self.now(),
        };
        let items = Arc::new(query::query_items(&self.data, &input));
        self.visible = Some((self.version, key, items.clone()));
        items
    }

    pub fn counts(&mut self) -> Arc<Counts> {
        if let Some((version, counts)) = &self.counts
            && *version == self.version
        {
            return counts.clone();
        }
        let counts = Arc::new(query::library_counts(&self.data));
        self.counts = Some((self.version, counts.clone()));
        counts
    }

    pub fn item(&self, id: &str) -> Option<&Arc<LibraryItem>> {
        self.data.item(id)
    }

    /// The selected items, in library order.
    pub fn selected(&self) -> Vec<Arc<LibraryItem>> {
        let ids: HashSet<&str> = self.view.selection.iter().map(String::as_str).collect();
        self.data.items.iter().filter(|item| ids.contains(item.id.as_str())).cloned().collect()
    }

    fn prune_selection(&mut self) {
        let ids: HashSet<&str> = self.data.items.iter().map(|item| item.id.as_str()).collect();
        let kept: Vec<String> = self.view.selection.iter().filter(|id| ids.contains(id.as_str())).cloned().collect();
        if kept.len() != self.view.selection.len() {
            self.view.selection = kept;
        }
        if self.view.viewer.as_deref().is_some_and(|viewer| !ids.contains(viewer)) {
            self.view.viewer = None;
        }
        let gone = match &self.view.scope {
            Scope::Folder { id } => !self.data.folders.iter().any(|folder| folder.id == *id),
            Scope::Smart { id } => !self.data.smart_folders.iter().any(|folder| folder.id == *id),
            _ => false,
        };
        if gone {
            self.view.scope = Scope::All;
        }
    }

    /// Click selection: plain replaces, ⌘ toggles, ⇧ extends from the anchor
    /// through the visible order.
    pub fn select(&mut self, id: &str, mode: SelectMode) {
        let selection = match mode {
            SelectMode::Toggle if self.view.selection.iter().any(|own| own == id) => {
                self.view.selection.iter().filter(|own| *own != id).cloned().collect()
            }
            SelectMode::Toggle => {
                let mut list = self.view.selection.clone();
                list.push(id.to_owned());
                list
            }
            SelectMode::Extend if self.view.anchor.is_some() => {
                let anchor = self.view.anchor.clone().unwrap_or_default();
                let order: Vec<String> = self.visible().iter().map(|item| item.id.clone()).collect();
                match (order.iter().position(|own| *own == anchor), order.iter().position(|own| own == id)) {
                    (Some(a), Some(b)) => order[a.min(b)..=a.max(b)].to_vec(),
                    _ => vec![id.to_owned()],
                }
            }
            _ => vec![id.to_owned()],
        };
        if mode != SelectMode::Extend {
            self.view.anchor = Some(id.to_owned());
        }
        self.view.selection = selection;
        self.view_version += 1;
    }

    pub fn set_selection(&mut self, ids: Vec<String>) {
        self.view.anchor = ids.first().cloned();
        self.view.selection = ids;
        self.view_version += 1;
    }

    // ── Items ────────────────────────────────────────────────────────────

    /// Every item, those in `ids` changed (`mapItems`). The list is always
    /// new, as `data.items.map` is.
    fn map_items(data: &mut LibraryData, ids: &[String], mut change: impl FnMut(&Arc<LibraryItem>) -> Option<LibraryItem>) {
        let set: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let items = data
            .items
            .iter()
            .map(|item| if set.contains(item.id.as_str()) { change(item).map_or_else(|| item.clone(), Arc::new) } else { item.clone() })
            .collect();
        data.items = Arc::new(items);
    }

    /// `updateItems(ids, patch, label)`: each item patched, its modified time now.
    pub fn update_items(&mut self, ids: &[String], patch: &ItemPatch, label: &'static str) -> bool {
        let now = self.now();
        self.edit(label, |data| {
            Self::map_items(data, ids, |item| {
                let mut next = (**item).clone();
                if let Some(name) = &patch.name {
                    next.name = name.clone();
                }
                if let Some(rating) = patch.rating {
                    next.rating = rating.filter(|r| *r != 0);
                }
                if let Some(url) = &patch.url {
                    next.url = url.clone().filter(|u| !u.is_empty());
                }
                if let Some(note) = &patch.note {
                    next.note = note.clone().filter(|n| !n.is_empty());
                }
                if let Some(tags) = &patch.tags {
                    next.tags = tags.clone();
                }
                if let Some(folders) = &patch.folders {
                    next.folders = folders.clone();
                }
                if let Some(palette) = &patch.palette {
                    next.palette = palette.clone().filter(|p| !p.is_empty());
                }
                next.modified = now;
                Some(next)
            })
        })
    }

    /// Adds tags to each item (keeping its own), or removes them; names
    /// compare without case and the first spelling wins.
    pub fn tag(&mut self, ids: &[String], tags: &[String], remove: bool) -> bool {
        let mut wanted: Vec<String> = Vec::new();
        for tag in tags {
            let tag = crate::js::trim(tag);
            if !tag.is_empty() && !wanted.iter().any(|own| own.to_lowercase() == tag.to_lowercase()) {
                wanted.push(tag.to_owned());
            }
        }
        if wanted.is_empty() {
            return false;
        }
        let lower: HashSet<String> = wanted.iter().map(|t| t.to_lowercase()).collect();
        let now = self.now();
        self.edit(if remove { "Remove tags" } else { "Add tags" }, |data| {
            Self::map_items(data, ids, |item| {
                let tags: Vec<String> = if remove {
                    item.tags.iter().filter(|tag| !lower.contains(&tag.to_lowercase())).cloned().collect()
                } else {
                    let mut tags = item.tags.clone();
                    tags.extend(wanted.iter().filter(|tag| !item.tags.iter().any(|own| own.to_lowercase() == tag.to_lowercase())).cloned());
                    tags
                };
                (tags != item.tags).then(|| {
                    let mut next = (**item).clone();
                    next.tags = tags;
                    next.modified = now;
                    next
                })
            })
        })
    }

    /// Adds items to a folder; `move_out` also takes them out of `from` (or,
    /// without one, every other folder).
    pub fn file(&mut self, ids: &[String], folder: &str, move_out: bool, from: Option<&str>) -> bool {
        let now = self.now();
        self.edit(if move_out { "Move to folder" } else { "Add to folder" }, |data| {
            Self::map_items(data, ids, |item| {
                let mut folders: Vec<String> = if move_out {
                    item.folders.iter().filter(|id| from.is_some_and(|from| *id != from)).cloned().collect()
                } else {
                    item.folders.clone()
                };
                if !folders.iter().any(|id| id == folder) {
                    folders.push(folder.to_owned());
                }
                (folders != item.folders).then(|| {
                    let mut next = (**item).clone();
                    next.folders = folders;
                    next.modified = now;
                    next
                })
            })
        })
    }

    pub fn unfile(&mut self, ids: &[String], folder: &str) -> bool {
        let now = self.now();
        self.edit("Remove from folder", |data| {
            Self::map_items(data, ids, |item| {
                item.folders.iter().any(|id| id == folder).then(|| {
                    let mut next = (**item).clone();
                    next.folders.retain(|id| id != folder);
                    next.modified = now;
                    next
                })
            })
        })
    }

    /// Rates 1–5; 0 clears the rating.
    pub fn rate(&mut self, ids: &[String], rating: u8) -> bool {
        self.update_items(ids, &ItemPatch { rating: Some(Some(rating).filter(|r| *r != 0)), ..Default::default() }, "Rate")
    }

    pub fn trash(&mut self, ids: &[String]) -> bool {
        let now = self.now();
        self.edit("Move to trash", |data| {
            Self::map_items(data, ids, |item| {
                item.deleted.filter(|d| *d != 0.).is_none().then(|| {
                    let mut next = (**item).clone();
                    next.deleted = Some(now);
                    next
                })
            })
        })
    }

    /// Back from the trash, keeping folders and tags.
    pub fn restore(&mut self, ids: &[String]) -> bool {
        self.edit("Restore", |data| {
            Self::map_items(data, ids, |item| {
                item.deleted.is_some().then(|| {
                    let mut next = (**item).clone();
                    next.deleted = None;
                    next
                })
            })
        })
    }

    /// Removes trashed items (those in `ids`, or all) from the library;
    /// returns their files that no other item uses, for the host to trash.
    pub fn empty_trash(&mut self, ids: Option<&[String]>) -> Vec<String> {
        let only: Option<HashSet<&str>> = ids.map(|ids| ids.iter().map(String::as_str).collect());
        let removed: Vec<Arc<LibraryItem>> = self
            .data
            .items
            .iter()
            .filter(|item| item.deleted.is_some_and(|d| d != 0.) && only.as_ref().is_none_or(|only| only.contains(item.id.as_str())))
            .cloned()
            .collect();
        if removed.is_empty() {
            return Vec::new();
        }
        let gone: HashSet<String> = removed.iter().map(|item| item.id.clone()).collect();
        let kept: HashSet<String> =
            self.data.items.iter().filter(|item| !gone.contains(&item.id)).map(|item| item_path(&item.src)).collect();
        // The TypeScript returns the files even when the edit is refused (read-only); nothing is returned then.
        if !self.edit("Delete permanently", |data| {
            data.items = Arc::new(data.items.iter().filter(|item| !gone.contains(&item.id)).cloned().collect())
        }) {
            return Vec::new();
        }
        removed.iter().map(|item| item_path(&item.src)).filter(|path| !kept.contains(path)).collect()
    }

    /// Adds items whose files aren't in the library yet.
    pub fn add_items(&mut self, items: Vec<LibraryItem>) -> bool {
        if items.is_empty() {
            return false;
        }
        let known: HashSet<String> = self.data.items.iter().map(|item| item_path(&item.src)).collect();
        let fresh: Vec<Arc<LibraryItem>> = items.into_iter().filter(|item| !known.contains(&item_path(&item.src))).map(Arc::new).collect();
        self.edit("Add", |data| {
            let mut items = (*data.items).clone();
            items.extend(fresh);
            data.items = Arc::new(items);
        })
    }

    // ── Folders ──────────────────────────────────────────────────────────

    /// A key after the last sibling's (`orderAfter`); "a0" when sibling keys
    /// aren't valid fractional keys (the TypeScript would throw).
    fn order_after<'a>(parent: Option<&str>, orders: impl Iterator<Item = (Option<&'a str>, &'a str)>) -> String {
        let mut siblings: Vec<&str> = orders.filter(|(p, _)| *p == parent).map(|(_, order)| order).collect();
        siblings.sort_by(|a, b| crate::js::compare_utf16(a, b));
        fractional::key_between(siblings.last().copied(), None).unwrap_or_else(|_| "a0".into())
    }

    pub fn create_folder(&mut self, name: &str, parent: Option<&str>) -> LibraryFolder {
        let name = crate::js::trim(name);
        let order = Self::order_after(parent, self.data.folders.iter().map(|f| (f.parent.as_deref(), f.order.as_str())));
        let folder = LibraryFolder {
            id: new_id("f"),
            name: if name.is_empty() { "New folder".into() } else { name.into() },
            order,
            parent: parent.map(str::to_owned),
            color: None,
            description: None,
            icon: None,
        };
        let added = folder.clone();
        self.edit("New folder", |data| {
            let mut folders = (*data.folders).clone();
            folders.push(added);
            data.folders = Arc::new(folders);
        });
        folder
    }

    pub fn update_folder(&mut self, id: &str, patch: &FolderPatch) -> bool {
        self.edit("Edit folder", |data| {
            let folders = data
                .folders
                .iter()
                .map(|folder| {
                    if folder.id != id {
                        return folder.clone();
                    }
                    let mut next = folder.clone();
                    if let Some(name) = patch.name.as_ref().filter(|n| !n.is_empty()) {
                        next.name = name.clone();
                    }
                    if let Some(color) = patch.color {
                        next.color = color;
                    }
                    if let Some(description) = &patch.description {
                        next.description = description.clone().filter(|d| !d.is_empty());
                    }
                    if let Some(icon) = &patch.icon {
                        next.icon = icon.clone().filter(|i| !i.is_empty());
                    }
                    next
                })
                .collect();
            data.folders = Arc::new(folders);
        })
    }

    /// Moves a folder under another (or to the top), before `before` when
    /// given. Refuses to nest a folder in itself or its own subfolders.
    pub fn move_folder(&mut self, id: &str, parent: Option<&str>, before: Option<&str>) -> bool {
        let mut at = parent.map(str::to_owned);
        let mut steps = 0;
        while let Some(current) = at {
            if current == id {
                return false;
            }
            steps += 1;
            if steps > 10_000 {
                break;
            }
            at = self.data.folder(&current).and_then(|folder| folder.parent.clone());
        }
        let mut siblings: Vec<&LibraryFolder> = self.data.folders.iter().filter(|f| f.parent.as_deref() == parent && f.id != id).collect();
        siblings.sort_by(|a, b| crate::js::compare_utf16(&a.order, &b.order));
        let index = before.and_then(|before| siblings.iter().position(|f| f.id == before));
        let order = match index {
            Some(index) => fractional::key_between(index.checked_sub(1).map(|i| siblings[i].order.as_str()), Some(&siblings[index].order)),
            None => fractional::key_between(siblings.last().map(|f| f.order.as_str()), None),
        }
        .unwrap_or_else(|_| "a0".into());
        self.edit("Move folder", |data| {
            let folders = data
                .folders
                .iter()
                .map(|folder| {
                    if folder.id != id {
                        return folder.clone();
                    }
                    let mut next = folder.clone();
                    next.order = order.clone();
                    next.parent = parent.map(str::to_owned);
                    next
                })
                .collect();
            data.folders = Arc::new(folders);
        })
    }

    /// Folder ids under `id`, itself included.
    fn folder_and_children(data: &LibraryData, id: &str) -> HashSet<String> {
        query::folder_tree(data, id)
    }

    /// Deletes folders and their subfolders; items stay in the library (only
    /// their membership goes).
    pub fn delete_folder(&mut self, id: &str) -> bool {
        let ids = Self::folder_and_children(&self.data, id);
        self.edit("Delete folder", |data| {
            data.folders = Arc::new(data.folders.iter().filter(|f| !ids.contains(&f.id)).cloned().collect());
            data.items = Arc::new(
                data.items
                    .iter()
                    .map(|item| {
                        if item.folders.iter().any(|f| ids.contains(f)) {
                            let mut next = (**item).clone();
                            next.folders.retain(|f| !ids.contains(f));
                            Arc::new(next)
                        } else {
                            item.clone()
                        }
                    })
                    .collect(),
            );
            data.quick_access = Arc::new(
                data.quick_access
                    .iter()
                    .filter(|entry| !(entry.kind == ShortcutKind::Folder && ids.contains(&entry.id)))
                    .cloned()
                    .collect(),
            );
        })
    }

    // ── Smart folders, tags, quick access ────────────────────────────────

    /// Saves a new or edited smart folder; returns its id.
    pub fn save_smart_folder(&mut self, folder: SmartFolderDraft) -> String {
        let id = folder.id.clone().unwrap_or_else(|| new_id("s"));
        let label = if folder.id.is_some() { "Edit smart folder" } else { "New smart folder" };
        let saved = id.clone();
        self.edit(label, |data| {
            let existing = data.smart_folders.iter().find(|entry| entry.id == saved).map(|entry| entry.order.clone());
            let order = existing.clone().unwrap_or_else(|| {
                Self::order_after(folder.parent.as_deref(), data.smart_folders.iter().map(|f| (f.parent.as_deref(), f.order.as_str())))
            });
            let next = SmartFolder {
                id: saved.clone(),
                name: folder.name,
                parent: folder.parent,
                order,
                color: folder.color,
                rules: folder.rules,
            };
            let mut list = (*data.smart_folders).clone();
            match list.iter_mut().find(|entry| entry.id == saved) {
                Some(entry) if existing.is_some() => *entry = next,
                _ => list.push(next),
            }
            data.smart_folders = Arc::new(list);
        });
        id
    }

    pub fn delete_smart_folder(&mut self, id: &str) -> bool {
        self.edit("Delete smart folder", |data| {
            let mut ids = HashSet::from([id.to_owned()]);
            let mut grew = true;
            while grew {
                grew = false;
                for folder in data.smart_folders.iter() {
                    if folder.parent.as_ref().is_some_and(|p| ids.contains(p)) && !ids.contains(&folder.id) {
                        ids.insert(folder.id.clone());
                        grew = true;
                    }
                }
            }
            data.smart_folders = Arc::new(data.smart_folders.iter().filter(|f| !ids.contains(&f.id)).cloned().collect());
            data.quick_access = Arc::new(
                data.quick_access.iter().filter(|entry| !(entry.kind == ShortcutKind::Smart && ids.contains(&entry.id))).cloned().collect(),
            );
        })
    }

    /// Renames a tag everywhere, merging into an existing tag of that name;
    /// tag groups, starred tags and smart-folder rules follow.
    pub fn rename_tag(&mut self, from: &str, to: &str) -> bool {
        let target = crate::js::trim(to).to_owned();
        let lower = from.to_lowercase();
        if target.is_empty() || target == from {
            return false;
        }
        let swap = |tags: &[String]| -> Vec<String> {
            let mut out: Vec<String> = Vec::new();
            for tag in tags {
                let next = if tag.to_lowercase() == lower { target.clone() } else { tag.clone() };
                if !out.iter().any(|own| own.to_lowercase() == next.to_lowercase()) {
                    out.push(next);
                }
            }
            out
        };
        let has = |tags: &[String]| tags.iter().any(|tag| tag.to_lowercase() == lower);
        self.edit("Rename tag", |data| {
            data.items = Arc::new(
                data.items
                    .iter()
                    .map(|item| {
                        if has(&item.tags) {
                            let mut next = (**item).clone();
                            next.tags = swap(&item.tags);
                            Arc::new(next)
                        } else {
                            item.clone()
                        }
                    })
                    .collect(),
            );
            data.tag_groups = Arc::new(
                data.tag_groups
                    .iter()
                    .map(|group| if has(&group.tags) { TagGroup { tags: swap(&group.tags), ..group.clone() } } else { group.clone() })
                    .collect(),
            );
            data.starred_tags = Arc::new(swap(&data.starred_tags));
            data.smart_folders = Arc::new(
                data.smart_folders
                    .iter()
                    .map(|folder| SmartFolder { rules: rename_in_rules(&folder.rules, &lower, &target), ..folder.clone() })
                    .collect(),
            );
        })
    }

    /// Removes a tag from every item, tag group and the starred list.
    pub fn delete_tag(&mut self, tag: &str) -> bool {
        let lower = tag.to_lowercase();
        self.edit("Delete tag", |data| {
            data.items = Arc::new(
                data.items
                    .iter()
                    .map(|item| {
                        if item.tags.iter().any(|own| own.to_lowercase() == lower) {
                            let mut next = (**item).clone();
                            next.tags.retain(|own| own.to_lowercase() != lower);
                            Arc::new(next)
                        } else {
                            item.clone()
                        }
                    })
                    .collect(),
            );
            data.tag_groups = Arc::new(
                data.tag_groups
                    .iter()
                    .map(|group| TagGroup {
                        tags: group.tags.iter().filter(|own| own.to_lowercase() != lower).cloned().collect(),
                        ..group.clone()
                    })
                    .collect(),
            );
            data.starred_tags = Arc::new(data.starred_tags.iter().filter(|own| own.to_lowercase() != lower).cloned().collect());
        })
    }

    pub fn toggle_star(&mut self, tag: &str) -> bool {
        self.edit("Star tag", |data| {
            let mut list = (*data.starred_tags).clone();
            if list.iter().any(|own| own == tag) {
                list.retain(|own| own != tag);
            } else {
                list.push(tag.to_owned());
            }
            data.starred_tags = Arc::new(list);
        })
    }

    /// Saves a new or edited tag group; returns its id.
    pub fn save_tag_group(&mut self, id: Option<&str>, name: &str, color: Option<FolderColor>, tags: Vec<String>) -> String {
        let id = id.map(str::to_owned).unwrap_or_else(|| new_id("t"));
        let group = TagGroup { id: id.clone(), name: name.into(), color, tags };
        self.edit("Tag group", |data| {
            let mut list = (*data.tag_groups).clone();
            match list.iter_mut().find(|entry| entry.id == group.id) {
                Some(entry) => *entry = group,
                None => list.push(group),
            }
            data.tag_groups = Arc::new(list);
        });
        id
    }

    pub fn delete_tag_group(&mut self, id: &str) -> bool {
        self.edit("Delete tag group", |data| {
            data.tag_groups = Arc::new(data.tag_groups.iter().filter(|group| group.id != id).cloned().collect())
        })
    }

    pub fn toggle_quick_access(&mut self, kind: ShortcutKind, id: &str) -> bool {
        self.edit("Quick access", |data| {
            let mut list = (*data.quick_access).clone();
            if list.iter().any(|entry| entry.kind == kind && entry.id == id) {
                list.retain(|entry| !(entry.kind == kind && entry.id == id));
            } else {
                list.push(Shortcut { kind, id: id.into() });
            }
            data.quick_access = Arc::new(list);
        })
    }

    /// Every tag with its count: starred first, then by count, then by name.
    pub fn tags(&mut self) -> Vec<(String, usize)> {
        let counts = self.counts();
        let starred: HashSet<&String> = self.data.starred_tags.iter().collect();
        let mut tags: Vec<(String, usize)> = counts.tags.iter().map(|(tag, count)| (tag.clone(), *count)).collect();
        tags.sort_by(|a, b| {
            starred
                .contains(&b.0)
                .cmp(&starred.contains(&a.0))
                .then(b.1.cmp(&a.1))
                .then_with(|| crate::js::locale_compare(&a.0, &b.0))
                .then_with(|| a.0.cmp(&b.0))
        });
        tags
    }

    /// File kinds in the library with counts, in the order they first appear.
    pub fn kinds(&self) -> Vec<(FileKind, usize)> {
        query::kinds(&self.data)
    }
}

/// `renameInRules`: tag rules naming the old tag name the new one.
pub fn rename_in_rules(group: &RuleGroup, lower: &str, target: &str) -> RuleGroup {
    RuleGroup {
        rules: group
            .rules
            .iter()
            .map(|node| match node {
                RuleNode::Group(inner) => RuleNode::Group(rename_in_rules(inner, lower, target)),
                RuleNode::Rule(rule) if rule.field == "tags" => match &rule.value {
                    Some(Value::Array(values)) => {
                        let mut next = rule.clone();
                        next.value = Some(Value::Array(
                            values
                                .iter()
                                .map(|value| match value.as_str() {
                                    Some(tag) if tag.to_lowercase() == lower => Value::from(target),
                                    _ => value.clone(),
                                })
                                .collect(),
                        ));
                        RuleNode::Rule(next)
                    }
                    _ => node.clone(),
                },
                RuleNode::Rule(_) => node.clone(),
            })
            .collect(),
        ..group.clone()
    }
}
