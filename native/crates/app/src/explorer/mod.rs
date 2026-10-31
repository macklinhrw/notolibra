//! The Files explorer: the vault's folder tree, as the Electron app's
//! `FileExplorer` and `NoteTree` (`src/components/`, over `@pierre/trees`)
//! present it, with their file operations (`vault_ops`).
//!
//! - **Tree.** Folders first, natural name order, the six sort orders;
//!   Markdown notes by basename without `.md` and without an icon (unless
//!   `showMarkdownExtensions` / `showMarkdownIcons`); other files with their
//!   extension and a file icon; folders with chevrons. Expansion and sort
//!   are remembered per vault. Indent guides show while the pointer is over
//!   the tree. Only the visible rows are built (a `uniform_list`), and the
//!   explorer is a view of its own, so redrawing the workspace reuses it.
//! - **Selection.** Click, ⌘-click (toggle), ⇧-click and ⇧-arrows (range),
//!   ⌘A (visible rows), arrows, ←/→ to collapse or expand, Home/End, Enter
//!   or Space to open.
//! - **Operations** (`FileOperations`): New note here, New folder, Rename…,
//!   Move to…, Duplicate, Cut/Copy/Paste through a vault-scoped internal
//!   clipboard, Move to Trash after a confirmation, and dragging rows onto a
//!   folder (⌥ copies). Each operation, however many items, is one entry of
//!   a 50-step Undo/Redo (⌘Z, ⇧⌘Z, Ctrl-Y while the tree has focus). Links
//!   to moved files are rewritten. Operations run on a background thread.
//! - **Reveal.** The toolbar's Reveal current file expands the active
//!   file's folders, selects it and centres it; `autoRevealFiles` (off by
//!   default) does that whenever the active file changes. The active file
//!   is the workspace's open file viewed last, of any kind (a note, PDF,
//!   book or code file; `PaneWorkspace::active_file_path`).
//! - **Live updates.** The tree is the vault index's catalog
//!   (`crate::index`): a change the index reports (Finder, the Electron
//!   app, another view) is applied keeping expansion, selection and scroll.
//!   Until October 18, 2026 the vault was listed every 1.5 s.
//!
//! The explorer knows the vault root and nothing of its host: it emits
//! [`ExplorerEvent`]s (open a file, files changed) and asks the host, through
//! [`Explorer::set_flush`], to save pending edits before an operation. The
//! host tells it the active file with [`Explorer::set_active`].

mod view;

pub use view::trash_dialog;

#[cfg(target_os = "macos")]
pub mod test;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use vault_ops::listing::{scan, signature};
use vault_ops::paths::{ancestors, base_name, is_markdown, parent_of, remap_path, selection_roots, within};
use vault_ops::{FileOperations, Kind, Outcome, Request, SortOrder, Tree};

actions!(
    explorer,
    [
        SelectPrevious,
        SelectNext,
        ExtendPrevious,
        ExtendNext,
        SelectFirst,
        SelectLast,
        CollapseOrParent,
        ExpandOrChild,
        OpenSelected,
        SelectAllVisible,
        RenameSelected,
        TrashSelected,
        CutFiles,
        CopyFiles,
        PasteFiles,
        UndoFiles,
        RedoFiles,
        NewNote,
        ClearSelection,
    ]
);

const CONTEXT: &str = "Explorer";

pub fn init(cx: &mut App) {
    let c = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", SelectPrevious, c),
        KeyBinding::new("down", SelectNext, c),
        KeyBinding::new("shift-up", ExtendPrevious, c),
        KeyBinding::new("shift-down", ExtendNext, c),
        KeyBinding::new("home", SelectFirst, c),
        KeyBinding::new("end", SelectLast, c),
        KeyBinding::new("left", CollapseOrParent, c),
        KeyBinding::new("right", ExpandOrChild, c),
        KeyBinding::new("enter", OpenSelected, c),
        KeyBinding::new("space", OpenSelected, c),
        KeyBinding::new("cmd-a", SelectAllVisible, c),
        KeyBinding::new("f2", RenameSelected, c),
        KeyBinding::new("delete", TrashSelected, c),
        KeyBinding::new("backspace", TrashSelected, c),
        KeyBinding::new("cmd-backspace", TrashSelected, c),
        KeyBinding::new("cmd-x", CutFiles, c),
        KeyBinding::new("cmd-c", CopyFiles, c),
        KeyBinding::new("cmd-v", PasteFiles, c),
        KeyBinding::new("cmd-z", UndoFiles, c),
        KeyBinding::new("cmd-shift-z", RedoFiles, c),
        KeyBinding::new("ctrl-y", RedoFiles, c),
        KeyBinding::new("cmd-n", NewNote, c),
        KeyBinding::new("escape", ClearSelection, c),
    ]);
}

/// What the explorer asks its host to do.
pub enum ExplorerEvent {
    /// Open this file (absolute path), through the host's tab routing:
    /// `keep` (double-click, Enter, Open selected files) keeps the tab
    /// rather than reusing the preview tab; `background` (Open selected
    /// files) leaves the current tab in front.
    Open { path: PathBuf, keep: bool, background: bool },
    /// Files moved or were removed, by an explorer operation or outside the
    /// app; open documents follow.
    FilesChanged(FilesChange),
    /// Search in folder: the Search tool scoped to a folder (`""`: the vault).
    SearchFolder(String),
}

impl EventEmitter<ExplorerEvent> for Explorer {}

/// Vault-relative paths an operation or an external change moved (old to
/// new, roots only) and removed.
#[derive(Clone, Debug, Default)]
pub struct FilesChange {
    pub moved: Vec<(String, String)>,
    pub removed: Vec<String>,
    /// Seen on disk (another app), not done by a file operation: the
    /// Electron app closes tabs of files its own operations remove, and
    /// keeps a tab whose file vanished from outside, with its text.
    pub external: bool,
}

/// An inline form above the tree (`.folder-create` / `.file-action`).
#[derive(Clone, Debug, PartialEq)]
pub enum Form {
    /// Rename… one item.
    Rename { path: String },
    /// Move to… the items, into the folder typed or picked.
    Move { paths: Vec<String> },
    /// New note here, in `folder`.
    NewNote { folder: String },
    /// New folder in `parent`.
    NewFolder { parent: String },
}

/// A drag of explorer rows.
#[derive(Clone, Debug)]
pub struct DraggedFiles {
    pub paths: Vec<String>,
}

/// Where the clipboard and Finder effects go: the system, or a test's log
/// (so tests never write the clipboard or open Finder).
#[derive(Clone, Default)]
pub enum Effects {
    #[default]
    System,
    Log(Rc<std::cell::RefCell<Vec<String>>>),
}

/// Rows dragged near the tree's top or bottom edge scroll it (`file-drag.ts`).
const EDGE: f32 = 26.;
const EDGE_STEP: f32 = 9.;
/// A folder under a drag opens after this long.
const SPRING_DELAY: Duration = Duration::from_millis(650);

#[derive(Default)]
struct DragState {
    /// The destination folder (`""` is the vault root), when the drop is valid.
    target: Option<String>,
    copy: bool,
    count: usize,
    /// The folder the spring timer will open.
    spring: Option<(String, Task<()>)>,
    /// Edge scrolling, points per frame.
    velocity: f32,
    scroller: Option<Task<()>>,
    last: Option<(Point<Pixels>, Bounds<Pixels>)>,
}

pub struct Explorer {
    root: PathBuf,
    focus: FocusHandle,
    tree: Tree,
    signature: u64,
    /// Bumped by each own listing, so a background one started earlier is dropped.
    generation: u64,
    /// Visible rows: indices into `tree.entries`.
    rows: Vec<usize>,
    expanded: HashSet<String>,
    sort: SortOrder,
    selection: Vec<String>,
    anchor: Option<String>,
    /// The keyboard cursor (the focused row).
    cursor: Option<String>,
    /// The note pane's file, vault-relative.
    active: Option<String>,
    /// The display settings, from the vault's settings (`note_model::settings`
    /// through `crate::appearance`).
    settings: Switches,
    clipboard: Option<(Vec<String>, bool)>,
    filter_field: Entity<view::FilterField>,
    filter_text: String,
    form: Option<(Form, Entity<InputState>)>,
    form_error: Option<SharedString>,
    notice: Option<(SharedString, Task<()>)>,
    ops: Arc<Mutex<FileOperations>>,
    history: (Option<String>, Option<String>),
    busy: bool,
    scroll: UniformListScrollHandle,
    drag: DragState,
    tree_hovered: bool,
    flush: Option<Rc<dyn Fn(&mut Window, &mut App) -> Result<(), String>>>,
    effects: Effects,
    state_file: Option<PathBuf>,
    /// The last reveal request, for tests.
    revealed: Option<String>,
    /// The row a right-click named (`None`: empty space, the vault root).
    menu_target: Option<String>,
    /// The row whose context menu is open.
    menu_open: Option<String>,
    /// The tree's bounds as last drawn, for tests.
    tree_bounds: Rc<std::cell::Cell<Bounds<Pixels>>>,
    form_subscription: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
    _watch: Task<()>,
}

/// Where per-vault explorer state (expansion, sort) and the operation
/// journal live. Verification runs keep both in their own temporary folder.
fn state_dirs(root: &Path) -> (Option<PathBuf>, PathBuf) {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    // The canonical path, as the layouts are keyed: a vault opened by
    // another spelling of its path (`/tmp`, `/private/tmp`) keeps its state.
    root.canonicalize().unwrap_or_else(|_| root.to_owned()).hash(&mut hasher);
    let key = format!("{:016x}", hasher.finish());
    let journal = std::env::temp_dir().join(format!("notolibra-file-history-{}", std::process::id())).join(&key);
    if std::env::var_os("NOTOLIBRA_CAPTURE").is_some() {
        let dir = std::env::temp_dir().join(format!("notolibra-explorer-test-{}", std::process::id()));
        return (Some(dir.join(format!("{key}.json"))), journal);
    }
    let state = std::env::var_os("HOME").map(|home| {
        PathBuf::from(home).join("Library/Application Support/Notolibra Native Prototype/explorer").join(format!("{key}.json"))
    });
    (state, journal)
}

/// The vault's file operations and their undo history, shared by the
/// explorer and anything else that moves or trashes notes (the browser's
/// bookmark notes, `crate::browsing`), so one ⌘Z in Files undoes either.
pub fn operations(root: &Path) -> Arc<Mutex<FileOperations>> {
    static SHARED: Mutex<Vec<(PathBuf, std::sync::Weak<Mutex<FileOperations>>)>> = Mutex::new(Vec::new());
    let mut shared = SHARED.lock().unwrap();
    shared.retain(|(_, ops)| ops.strong_count() > 0);
    if let Some(ops) = shared.iter().find(|(path, _)| path == root).and_then(|(_, ops)| ops.upgrade()) {
        return ops;
    }
    let (_, journal) = state_dirs(root);
    let trash: vault_ops::ops::Trash = match test_trash() {
        // The checks never fill the real Trash.
        Some(dir) => Box::new(move |path: &Path| {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let name = format!("{}-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()), base_name(&path.to_string_lossy()));
            std::fs::rename(path, dir.join(name)).map_err(|e| e.to_string())
        }),
        None => Box::new(|path: &Path| crate::note_pane::trash(path)),
    };
    let mut operations = FileOperations::new(root.to_owned(), journal, trash);
    // Moves read only the notes whose indexed link targets name a moved
    // file. The index compares the vault with the disk first (stats only),
    // so a note saved or changed a moment ago is planned as it is now.
    let index = crate::index::of(root);
    operations.set_link_source(Arc::new(move |paths| {
        index.rescan();
        index.flush();
        let candidates = index.rename_candidates(paths)?;
        Some(vault_ops::links::LinkSource { resolver: index.rename_resolver(), candidates })
    }));
    // A link rewrite into a drawing, artboard or library that changed
    // meanwhile merges by record (docs/note-merging.md → Structured notes).
    operations.set_merge(Arc::new(crate::note_applet::merge3));
    let ops = Arc::new(Mutex::new(operations));
    shared.push((root.to_owned(), Arc::downgrade(&ops)));
    ops
}

/// The tree's entries: the vault index's catalog once it has scanned,
/// else a walk of the vault.
fn listing(root: &Path) -> Vec<vault_ops::Entry> {
    let index = crate::index::of(root);
    // Never waits on the index (the UI thread lists too): while a change
    // applies, or before the first scan, the disk is walked instead.
    let catalog = match index.catalog_now() {
        Some(catalog) if index.ready() => catalog,
        _ => return scan(root),
    };
    catalog
        .entries()
        .map(|e| {
            let name = if !e.folder && is_markdown(&e.path) { e.name()[..e.name().len() - 3].to_owned() } else { e.name().to_owned() };
            vault_ops::Entry { path: e.path.clone(), name, folder: e.folder, modified: e.stamp.modified_ms(), created: e.stamp.created_ms() }
        })
        .collect()
}

impl Explorer {
    pub fn new(root: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (state_file, _) = state_dirs(&root);
        let (expanded, sort) = load_state(state_file.as_deref());
        let ops = operations(&root);
        // The journal goes at a normal shutdown.
        let quit = cx.on_app_quit(|this: &mut Self, _| {
            if let Ok(ops) = this.ops.lock() {
                ops.dispose();
            }
            // The per-process journal folder, once its vaults' journals are gone.
            let _ = std::fs::remove_dir(std::env::temp_dir().join(format!("notolibra-file-history-{}", std::process::id())));
            async {}
        });
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter files…"));
        let filter_events = cx.subscribe_in(&filter, window, |this, state, event: &InputEvent, _, cx| {
            if let InputEvent::Change = event {
                this.filter_text = state.read(cx).value().trim().to_owned();
                this.refresh_rows();
                cx.notify();
            }
        });
        let filter_field = cx.new(|_| view::FilterField { state: filter.clone() });
        // Theme changes recolour the tree.
        // Theme and settings changes (the Settings dialog, another app)
        // recolour the tree or change what it shows.
        let theme = cx.observe_global::<crate::appearance::Appearance>(|this: &mut Self, cx| {
            let settings = Switches::of(cx);
            let reveal = settings.auto_reveal_files && !this.settings.auto_reveal_files;
            this.settings = settings;
            if reveal {
                this.reveal_active(cx);
            }
            cx.notify();
        });
        let entries = listing(&root);
        let mut this = Explorer {
            signature: signature(&entries, sort.uses_times()),
            generation: 0,
            tree: Tree::new(entries, sort),
            settings: Switches::of(cx),
            root,
            focus: cx.focus_handle(),
            rows: Vec::new(),
            expanded,
            sort,
            selection: Vec::new(),
            anchor: None,
            cursor: None,
            active: None,
            clipboard: None,
            filter_field,
            filter_text: String::new(),
            form: None,
            form_error: None,
            notice: None,
            ops,
            history: (None, None),
            busy: false,
            scroll: UniformListScrollHandle::new(),
            drag: DragState::default(),
            tree_hovered: false,
            flush: None,
            effects: Effects::System,
            state_file,
            revealed: None,
            menu_target: None,
            menu_open: None,
            tree_bounds: Rc::default(),
            form_subscription: None,
            _subscriptions: vec![filter_events, theme, quit],
            _watch: Task::ready(()),
        };
        this.refresh_rows();
        this._watch = Task::ready(());
        this.follow_index(cx);
        this
    }

    /// Saves the host's pending edits before each operation (the Electron
    /// app flushes drafts first); an error stops the operation.
    pub fn set_flush(&mut self, flush: impl Fn(&mut Window, &mut App) -> Result<(), String> + 'static) {
        self.flush = Some(Rc::new(flush));
    }

    /// Sends clipboard and Finder effects to a log instead of the system.
    pub fn set_effects(&mut self, effects: Effects) {
        self.effects = effects;
    }

    /// The host's active document. With `autoRevealFiles`, the explorer
    /// reveals it; otherwise nothing expands or scrolls (0.2.76).
    pub fn set_active(&mut self, path: Option<&Path>, cx: &mut Context<Self>) {
        let relative = path.and_then(|p| p.strip_prefix(&self.root).ok()).map(|p| p.to_string_lossy().replace('\\', "/"));
        if relative == self.active {
            return;
        }
        self.active = relative;
        if self.settings.auto_reveal_files
            && let Some(active) = self.active.clone()
        {
            self.reveal(&active, cx);
        }
        cx.notify();
    }

    /// The centre of the row for `path` (vault-relative), in window points,
    /// as last drawn; for verification runs outside this module.
    pub fn row_center_for_test(&self, path: &str) -> Option<Point<Pixels>> {
        let bounds = self.tree_bounds.get();
        let offset = self.scroll.0.borrow().base_handle.offset().y;
        let index = self.rows.iter().position(|&i| self.tree.entries[i].path == path)?;
        Some(point(bounds.left() + bounds.size.width / 2., bounds.top() + offset + px(view::ROW_HEIGHT * index as f32 + view::ROW_HEIGHT / 2.)))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Whether a file operation is running (a vault switch waits for it).
    pub fn busy(&self) -> bool {
        self.busy
    }

    /// The Workspace views menu's New folder at vault root: the New folder
    /// form, in the root.
    pub fn new_folder_at_root(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_form(Form::NewFolder { parent: String::new() }, window, cx);
    }

    fn entry(&self, path: &str) -> Option<&vault_ops::Entry> {
        self.tree.get(path)
    }

    fn visible_paths(&self) -> Vec<String> {
        self.rows.iter().map(|&i| self.tree.entries[i].path.clone()).collect()
    }

    fn refresh_rows(&mut self) {
        let filter = (!self.filter_text.is_empty()).then_some(self.filter_text.as_str());
        self.rows = self.tree.visible(&self.expanded, filter);
    }

    fn save_state(&self) {
        let Some(file) = &self.state_file else { return };
        let mut expanded: Vec<&String> = self.expanded.iter().collect();
        expanded.sort();
        let json = serde_json::json!({ "expanded": expanded, "sort": self.sort.key() });
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(file, json.to_string());
    }

    /// Follows the vault index: each change it reports that the tree shows
    /// (files added, removed or renamed; with a time sort, any file's
    /// times) builds the tree again off the main thread (12 ms for 10,000
    /// files in a development build) and applies it.
    fn follow_index(&mut self, cx: &mut Context<Self>) {
        let service = crate::index::IndexService::of(&self.root, cx);
        let vault_generation = crate::vaults::generation();
        let subscription = cx.subscribe(&service, move |this, _, change: &Arc<vault_index::Change>, cx| {
            // Another vault is open (`crate::vaults`): this one isn't followed.
            if crate::vaults::generation() != vault_generation {
                return;
            }
            // Operations run elsewhere on the shared history (`operations`).
            if !this.busy
                && let Ok(ops) = this.ops.try_lock()
            {
                let history = ops.history();
                if history != this.history {
                    this.history = history;
                    cx.notify();
                }
            }
            let shown = change.initial || change.structure || (change.files && this.sort.uses_times());
            if !shown {
                return;
            }
            let (root, sort, last, generation) = (this.root.clone(), this.sort, this.signature, this.generation);
            let task = cx.background_executor().spawn(async move {
                let entries = listing(&root);
                let next = signature(&entries, sort.uses_times());
                (next != last).then(|| (Tree::new(entries, sort), next, sort))
            });
            cx.spawn(async move |this, cx| {
                let listed = task.await;
                let _ = this.update(cx, |this, cx| match listed {
                    // An operation in flight changes files step by step;
                    // its own result follows.
                    _ if this.busy => {}
                    // An operation finished meanwhile: this listing may predate it.
                    _ if this.generation != generation => {}
                    // The order changed meanwhile: that tree is stale.
                    Some((tree, next, sort)) if sort == this.sort => this.apply_tree(tree, next, true, cx),
                    _ => {}
                });
            })
            .detach();
        });
        self._subscriptions.push(subscription);
    }

    /// Takes a fresh listing, keeping expansion, selection and the cursor
    /// where their paths still exist.
    fn apply_listing(&mut self, entries: Vec<vault_ops::Entry>, external: bool, cx: &mut Context<Self>) {
        let next = signature(&entries, self.sort.uses_times());
        if next == self.signature {
            return;
        }
        let tree = Tree::new(entries, self.sort);
        self.apply_tree(tree, next, external, cx);
    }

    fn apply_tree(&mut self, tree: Tree, next: u64, external: bool, cx: &mut Context<Self>) {
        self.signature = next;
        let old: HashSet<String> = self.tree.entries.iter().map(|e| e.path.clone()).collect();
        let listing_changed = old.len() != tree.entries.len() || tree.entries.iter().any(|e| !old.contains(&e.path));
        self.tree = tree;
        self.selection.retain(|p| self.tree.get(p).is_some());
        if self.cursor.as_ref().is_some_and(|c| self.tree.get(c).is_none()) {
            self.cursor = self.selection.last().cloned();
        }
        if let Some((paths, _)) = &mut self.clipboard {
            paths.retain(|p| self.tree.get(p).is_some());
        }
        self.refresh_rows();
        if external && listing_changed {
            let removed: Vec<String> = selection_roots(&old.into_iter().filter(|p| self.tree.get(p).is_none()).collect::<Vec<_>>());
            cx.emit(ExplorerEvent::FilesChanged(FilesChange { moved: Vec::new(), removed, external: true }));
        }
        cx.notify();
    }

    /// After an own operation: the disk as it is now, at once (the vault
    /// index hears of the operation too, and its event then changes nothing).
    fn rescan(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let entries = scan(&self.root);
        self.apply_listing(entries, false, cx);
    }

    // ---------------------------------------------------------------
    // Selection and navigation.

    /// A click on a row (`activate`): ⌘ toggles, ⇧ extends from the anchor,
    /// a plain click selects; on a file it opens it, on a folder it toggles
    /// the folder (⌥ recursively).
    fn click_row(&mut self, path: &str, modifiers: Modifiers, clicks: usize, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if modifiers.shift || modifiers.platform {
            self.select(path, modifiers.shift, modifiers.platform, cx);
            return;
        }
        self.select(path, false, false, cx);
        let Some(entry) = self.entry(path) else { return };
        if entry.folder {
            // Every click toggles, however fast they come: a quick second
            // click reaches here with a click count of 2.
            if modifiers.alt {
                self.toggle_recursive(path, cx);
            } else {
                self.toggle(path, cx);
            }
        } else {
            self.open(path, clicks >= 2, cx);
        }
    }

    fn select(&mut self, path: &str, extend: bool, toggle: bool, cx: &mut Context<Self>) {
        if extend && let Some(anchor) = self.anchor.clone() {
            let visible = self.visible_paths();
            if let (Some(a), Some(b)) = (visible.iter().position(|p| *p == anchor), visible.iter().position(|p| p == path)) {
                self.selection = visible[a.min(b)..=a.max(b)].to_vec();
            } else {
                self.selection = vec![path.to_owned()];
            }
        } else if toggle {
            if let Some(at) = self.selection.iter().position(|p| p == path) {
                self.selection.remove(at);
            } else {
                self.selection.push(path.to_owned());
            }
            self.anchor = Some(path.to_owned());
        } else {
            self.selection = vec![path.to_owned()];
            self.anchor = Some(path.to_owned());
        }
        self.cursor = Some(path.to_owned());
        cx.notify();
    }

    fn move_cursor(&mut self, delta: isize, extend: bool, cx: &mut Context<Self>) {
        let visible = self.visible_paths();
        if visible.is_empty() {
            return;
        }
        let current = self.cursor.as_ref().and_then(|c| visible.iter().position(|p| p == c));
        let index = match current {
            None => if delta > 0 { 0 } else { visible.len() - 1 },
            Some(i) => (i as isize + delta).clamp(0, visible.len() as isize - 1) as usize,
        };
        let path = visible[index].clone();
        if extend {
            if self.anchor.is_none() {
                self.anchor = self.cursor.clone().or(Some(path.clone()));
            }
            self.select(&path, true, false, cx);
        } else {
            self.select(&path, false, false, cx);
        }
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
    }

    fn toggle(&mut self, path: &str, cx: &mut Context<Self>) {
        if !self.expanded.remove(path) {
            self.expanded.insert(path.to_owned());
        }
        self.expansion_changed(cx);
    }

    /// ⌥-click: the folder and every folder inside it open or close together.
    fn toggle_recursive(&mut self, path: &str, cx: &mut Context<Self>) {
        let opening = !self.expanded.contains(path);
        let folders: Vec<String> = self.tree.folders().filter(|f| within(&f.path, path)).map(|f| f.path.clone()).collect();
        for folder in folders {
            if opening {
                self.expanded.insert(folder);
            } else {
                self.expanded.remove(&folder);
            }
        }
        self.expansion_changed(cx);
    }

    fn expansion_changed(&mut self, cx: &mut Context<Self>) {
        self.refresh_rows();
        self.save_state();
        cx.notify();
    }

    fn open(&mut self, path: &str, keep: bool, cx: &mut Context<Self>) {
        cx.emit(ExplorerEvent::Open { path: self.root.join(path), keep, background: false });
    }

    /// Open selected files: each selected file in a kept tab in the
    /// background (`choose(file, { keep: true, background: true })`).
    fn open_selected(&mut self, cx: &mut Context<Self>) {
        let files: Vec<String> = self.visible_paths().into_iter().filter(|p| self.selection.contains(p) && !self.tree.is_folder(p)).collect();
        for file in files {
            cx.emit(ExplorerEvent::Open { path: self.root.join(&file), keep: true, background: true });
        }
    }

    /// Expands the path's folders, selects it and centres it in the tree
    /// (0.2.43), whether or not the tree has focus.
    pub fn reveal(&mut self, path: &str, cx: &mut Context<Self>) {
        let path = path.trim_end_matches('/').to_owned();
        for folder in ancestors(&path) {
            self.expanded.insert(folder);
        }
        self.selection = vec![path.clone()];
        self.anchor = Some(path.clone());
        self.cursor = Some(path.clone());
        self.expansion_changed(cx);
        if let Some(index) = self.rows.iter().position(|&i| self.tree.entries[i].path == path) {
            self.scroll.scroll_to_item_strict(index, ScrollStrategy::Center);
        }
        self.revealed = Some(path);
        cx.notify();
    }

    /// The selected paths, for verification runs.
    pub fn selection_for_test(&self) -> Vec<String> {
        self.selection.clone()
    }

    fn reveal_active(&mut self, cx: &mut Context<Self>) {
        if let Some(active) = self.active.clone() {
            self.reveal(&active, cx);
        }
    }

    /// Collapse all; ⌥-click expands every folder.
    fn collapse_all(&mut self, expand: bool, cx: &mut Context<Self>) {
        self.expanded = if expand { self.tree.folders().map(|f| f.path.clone()).collect() } else { HashSet::new() };
        self.expansion_changed(cx);
    }

    fn set_sort(&mut self, sort: SortOrder, cx: &mut Context<Self>) {
        self.sort = sort;
        // Name sorts don't follow saves; take fresh times for a time sort.
        let entries = listing(&self.root);
        self.signature = signature(&entries, sort.uses_times());
        self.tree = Tree::new(entries, sort);
        self.refresh_rows();
        self.save_state();
        cx.notify();
    }

    /// The context-menu toggle and Settings share `autoRevealFiles`.
    fn toggle_auto_reveal(&mut self, cx: &mut Context<Self>) {
        let value = !self.settings.auto_reveal_files;
        // Saved and applied through the app's settings; the global's
        // observer reveals the active file when it turns on.
        if let Err(error) = crate::appearance::save("autoRevealFiles", note_model::settings::SettingValue::Bool(value), cx) {
            self.show_notice(format!("Could not save the setting: {error}"), cx);
        }
        cx.notify();
    }

    /// The folder new notes and pastes go to: the selected folder, or the
    /// selected file's folder (`folderSelection`).
    fn current_folder(&self) -> String {
        match self.selection.last().and_then(|p| self.entry(p)) {
            Some(entry) if entry.folder => entry.path.clone(),
            Some(entry) => entry.parent().to_owned(),
            None => String::new(),
        }
    }

    // ---------------------------------------------------------------
    // Operations.

    fn show_notice(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1800)).await;
            let _ = this.update(cx, |this, cx| {
                this.notice = None;
                cx.notify();
            });
        });
        self.notice = Some((text.into(), task));
        cx.notify();
    }

    /// Runs `request` (or undo/redo) on a background thread, after the host
    /// saves pending edits; applies the outcome when it finishes. `done`
    /// gets the result (forms show their errors inline).
    fn perform(
        &mut self,
        request: Option<Request>,
        undo: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, &Result<Outcome, String>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.busy {
            return;
        }
        if let Some(flush) = self.flush.clone()
            && let Err(error) = flush(window, cx)
        {
            done(self, &Err(error.clone()), window, cx);
            self.show_notice(error, cx);
            return;
        }
        self.busy = true;
        cx.notify();
        let ops = self.ops.clone();
        let kind = request.as_ref().map(|r| r.kind);
        let work = cx.background_executor().spawn(async move {
            let mut ops = ops.lock().map_err(|_| "The file history is unavailable.".to_owned())?;
            match (request, undo) {
                (Some(request), _) => ops.run(&request),
                (None, Some(true)) => ops.undo(),
                (None, _) => ops.redo(),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                this.finish(&result, kind, undo, cx);
                done(this, &result, window, cx);
            });
        })
        .detach();
    }

    fn finish(&mut self, result: &Result<Outcome, String>, kind: Option<Kind>, undo: Option<bool>, cx: &mut Context<Self>) {
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(error) => {
                self.show_notice(error.clone(), cx);
                return;
            }
        };
        self.history = (outcome.undo.clone(), outcome.redo.clone());
        // The index takes the operation now: moved notes keep their history.
        let index = crate::index::of(&self.root);
        index.moved(&outcome.moved);
        index.touched(outcome.written.iter().cloned());
        // Expansion follows moved folders.
        if !outcome.moved.is_empty() {
            self.expanded = self.expanded.iter().map(|p| remap_path(p, &outcome.moved)).collect();
        }
        self.rescan(cx);
        self.selection = outcome.selected.clone();
        self.anchor = self.selection.first().cloned();
        self.cursor = self.selection.last().cloned();
        if let Some(first) = outcome.selected.first().cloned() {
            for folder in outcome.selected.iter().flat_map(|p| ancestors(p)) {
                self.expanded.insert(folder);
            }
            self.refresh_rows();
            self.save_state();
            if let Some(index) = self.rows.iter().position(|&i| self.tree.entries[i].path == first) {
                self.scroll.scroll_to_item(index, ScrollStrategy::Center);
            }
        }
        cx.emit(ExplorerEvent::FilesChanged(FilesChange { moved: outcome.moved.clone(), removed: outcome.removed.clone(), external: false }));
        let notice = match (undo, kind) {
            (Some(true), _) => "File operation undone",
            (Some(false), _) => "File operation redone",
            _ => "Files updated",
        };
        self.show_notice(notice, cx);
        cx.notify();
    }

    fn run(&mut self, request: Request, window: &mut Window, cx: &mut Context<Self>) {
        self.perform(Some(request), None, window, cx, |_, _, _, _| {});
    }

    pub fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.history.0.is_some() {
            self.perform(None, Some(true), window, cx, |_, _, _, _| {});
        }
    }

    pub fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.history.1.is_some() {
            self.perform(None, Some(false), window, cx, |_, _, _, _| {});
        }
    }

    /// The items an action on `path` covers: the selection when `path` is
    /// in it (right-clicking a selected row keeps the selection).
    fn targets(&self, path: &str) -> Vec<String> {
        if !path.is_empty() && self.selection.iter().any(|p| p == path) { self.selection.clone() } else if path.is_empty() { Vec::new() } else { vec![path.to_owned()] }
    }

    fn copy_files(&mut self, cut: bool, cx: &mut Context<Self>) {
        if self.selection.is_empty() {
            return;
        }
        let count = self.selection.len();
        self.clipboard = Some((self.selection.clone(), cut));
        self.show_notice(format!("{count} item{} {}", if count == 1 { "" } else { "s" }, if cut { "cut" } else { "copied" }), cx);
    }

    fn paste_into(&mut self, folder: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some((paths, cut)) = self.clipboard.clone() else { return };
        let request = Request::new(if cut { Kind::Move } else { Kind::Copy }, paths, folder, None);
        self.perform(Some(request), None, window, cx, move |this, result, _, cx| {
            if cut && result.is_ok() {
                this.clipboard = None;
                cx.notify();
            }
        });
    }

    fn duplicate(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let targets = self.targets(path);
        if targets.is_empty() {
            return;
        }
        self.run(Request::new(Kind::Copy, targets, parent_of(path), None), window, cx);
    }

    /// Drops dragged rows on `folder` (⌥ copies).
    fn drop_files(&mut self, paths: Vec<String>, folder: String, copy: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.run(Request::new(if copy { Kind::Copy } else { Kind::Move }, paths, folder, None), window, cx);
    }

    /// Move to Trash: a window-modal confirmation naming the file and its
    /// vault path (0.2.87), then the operation.
    fn confirm_trash(&mut self, paths: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let paths = selection_roots(&paths);
        if paths.is_empty() || self.busy {
            return;
        }
        let (title, detail) = if paths.len() == 1 {
            // The folder only when there is one: the title names the file.
            let place = paths[0].rsplit_once('/').map(|(folder, _)| format!("In {folder}\n\n")).unwrap_or_default();
            (format!("Move “{}” to Trash?", base_name(&paths[0])), format!("{place}You can restore this file from the system Trash."))
        } else {
            // A long selection lists the first few, not a wall of paths.
            const SHOWN: usize = 6;
            let mut list = paths.iter().take(SHOWN).cloned().collect::<Vec<_>>().join("\n");
            if paths.len() > SHOWN {
                list.push_str(&format!("\nand {} more", paths.len() - SHOWN));
            }
            (format!("Move {} items to Trash?", paths.len()), format!("{list}\n\nYou can restore these items from the system Trash."))
        };
        let explorer = cx.entity().downgrade();
        view::trash_dialog(window, cx, title, detail, move |window, cx| {
            let _ = explorer.update(cx, |explorer, cx| explorer.trash_now(paths.clone(), window, cx));
        });
    }

    /// Moves `paths` to the Trash without asking (after the confirmation).
    pub fn trash_now(&mut self, paths: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.run(Request::new(Kind::Delete, paths, "", None), window, cx);
    }

    // ---------------------------------------------------------------
    // Inline forms.

    fn start_form(&mut self, form: Form, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let (value, select_to) = match &form {
            Form::Rename { path } => {
                let name = base_name(path).to_owned();
                let stem = name.rfind('.').filter(|&at| at > 0 && !self.tree.is_folder(path)).unwrap_or(name.len());
                (name, stem)
            }
            Form::Move { paths } => {
                let folder = parent_of(&paths[0]).to_owned();
                let len = folder.len();
                (folder, len)
            }
            Form::NewNote { .. } => ("Untitled.md".to_owned(), "Untitled".len()),
            Form::NewFolder { .. } => (String::new(), 0),
        };
        let placeholder = match &form {
            Form::Move { .. } => "Vault root",
            Form::NewFolder { .. } => "Folder name",
            _ => "File name",
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(value));
        let submit = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.submit_form(window, cx);
            }
        });
        input.update(cx, |state, cx| state.focus(window, cx));
        // Select the name without its extension once the field has drawn
        // (focusing places the caret).
        let select = input.clone();
        cx.on_next_frame(window, move |_, _, cx| select.update(cx, |state, cx| state.set_selected_range(0..select_to, cx)));
        self.form_subscription = Some(submit);
        self.form = Some((form, input));
        self.form_error = None;
        cx.notify();
    }

    fn cancel_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form = None;
        self.form_error = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Sets the Move to… destination from the folder menu.
    fn choose_destination(&mut self, folder: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, input)) = &self.form {
            input.update(cx, |state, cx| state.set_value(folder.to_owned(), window, cx));
        }
    }

    pub fn submit_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((form, input)) = self.form.clone() else { return };
        let value = input.read(cx).value().trim().to_owned();
        let request = match &form {
            Form::Rename { path } => Request::new(Kind::Move, vec![path.clone()], parent_of(path), Some(value)),
            Form::Move { paths } => Request::new(Kind::Move, paths.clone(), value.trim_matches('/'), None),
            Form::NewNote { folder } => {
                let name = if is_markdown(&value) { value } else { format!("{value}.md") };
                Request::new(Kind::Create, Vec::new(), folder.clone(), Some(name))
            }
            Form::NewFolder { parent } => Request::new(Kind::Mkdir, Vec::new(), parent.clone(), Some(value)),
        };
        let creating = matches!(form, Form::NewNote { .. });
        self.perform(Some(request), None, window, cx, move |this, result, window, cx| match result {
            Ok(outcome) => {
                this.form = None;
                this.form_error = None;
                this.focus.focus(window, cx);
                if creating && let Some(created) = outcome.selected.first() {
                    this.open(&created.clone(), true, cx);
                }
                cx.notify();
            }
            Err(error) => {
                this.form_error = Some(error.clone().into());
                this.notice = None;
                cx.notify();
            }
        });
    }

    // ---------------------------------------------------------------
    // Drag and drop.

    /// A drag moved: finds the destination under the pointer, highlights
    /// only that folder row, opens it after a dwell, and scrolls near the
    /// edges.
    fn drag_moved(&mut self, position: Point<Pixels>, bounds: Bounds<Pixels>, paths: &[String], copy: bool, cx: &mut Context<Self>) {
        if !bounds.contains(&position) {
            self.clear_drag(cx);
            return;
        }
        self.drag.last = Some((position, bounds));
        let destination = self.destination_at(position, bounds);
        let valid = paths.iter().all(|file| !within(&destination, file))
            && (copy || paths.iter().any(|file| parent_of(file) != destination));
        let target = valid.then(|| destination.clone());
        if target != self.drag.target || copy != self.drag.copy {
            if self.drag.spring.as_ref().is_none_or(|(folder, _)| Some(folder) != target.as_ref()) {
                self.drag.spring = None;
                if let Some(folder) = target.clone().filter(|f| !f.is_empty() && !self.expanded.contains(f)) {
                    let spring_folder = folder.clone();
                    let task = cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(SPRING_DELAY).await;
                        let _ = this.update(cx, |this, cx| {
                            if this.drag.target.as_deref() == Some(spring_folder.as_str()) {
                                this.expanded.insert(spring_folder.clone());
                                this.expansion_changed(cx);
                            }
                        });
                    });
                    self.drag.spring = Some((folder, task));
                }
            }
            self.drag.target = target;
            self.drag.copy = copy;
            self.drag.count = paths.len();
            cx.notify();
        }
        let top = position.y - bounds.top();
        let bottom = bounds.bottom() - position.y;
        let velocity = if top < px(EDGE) { -EDGE_STEP } else if bottom < px(EDGE) { EDGE_STEP } else { 0. };
        self.drag.velocity = velocity;
        if velocity != 0. && self.drag.scroller.is_none() {
            self.drag.scroller = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_millis(16)).await;
                    let more = this
                        .update(cx, |this, cx| {
                            if this.drag.velocity == 0. || !cx.has_active_drag() {
                                this.drag.scroller = None;
                                return false;
                            }
                            this.edge_scroll(cx);
                            true
                        })
                        .unwrap_or(false);
                    if !more {
                        break;
                    }
                }
            }));
        }
    }

    fn edge_scroll(&mut self, cx: &mut Context<Self>) {
        let handle = self.scroll.0.borrow().base_handle.clone();
        let offset = handle.offset();
        let max = handle.max_offset().y;
        let y = (offset.y - px(self.drag.velocity)).clamp(-max, px(0.));
        if y != offset.y {
            handle.set_offset(point(offset.x, y));
            cx.notify();
        }
    }

    /// `destination(event)`: the left gutter, the top edge and empty space
    /// are the vault root; a folder row is itself, a file row its folder.
    fn destination_at(&self, position: Point<Pixels>, bounds: Bounds<Pixels>) -> String {
        if position.x < bounds.left() + px(18.) || position.y <= bounds.top() + px(5.) {
            return String::new();
        }
        let offset = self.scroll.0.borrow().base_handle.offset().y;
        let row = ((position.y - bounds.top() - offset) / px(view::ROW_HEIGHT)).floor();
        if row < 0. {
            return String::new();
        }
        match self.rows.get(row as usize).map(|&i| &self.tree.entries[i]) {
            Some(entry) if entry.folder => entry.path.clone(),
            Some(entry) => entry.parent().to_owned(),
            None => String::new(),
        }
    }

    fn clear_drag(&mut self, cx: &mut Context<Self>) {
        if self.drag.target.is_some() || self.drag.spring.is_some() || self.drag.scroller.is_some() {
            self.drag = DragState::default();
            cx.notify();
        }
    }

    fn dropped(&mut self, dragged: &DraggedFiles, window: &mut Window, cx: &mut Context<Self>) {
        let copy = window.modifiers().alt;
        let target = match self.drag.last {
            Some((position, bounds)) => {
                self.drag_moved(position, bounds, &dragged.paths, copy, cx);
                self.drag.target.clone()
            }
            None => None,
        };
        self.drag = DragState::default();
        cx.notify();
        if let Some(folder) = target {
            self.drop_files(dragged.paths.clone(), folder, copy, window, cx);
        }
    }

    /// What a row drag carries: the selection roots when the row is
    /// selected, else the row alone.
    fn drag_payload(&self, path: &str) -> DraggedFiles {
        let paths = if self.selection.iter().any(|p| p == path) { selection_roots(&self.selection) } else { vec![path.to_owned()] };
        DraggedFiles { paths }
    }

    // ---------------------------------------------------------------
    // Clipboard and Finder.

    fn copy_paths(&mut self, path: &str, absolute: bool, cx: &mut Context<Self>) {
        let targets = if self.targets(path).is_empty() { vec![path.to_owned()] } else { self.targets(path) };
        let text = targets
            .iter()
            .map(|p| if absolute { self.root.join(p).to_string_lossy().into_owned() } else { p.clone() })
            .collect::<Vec<_>>()
            .join("\n");
        match &self.effects {
            Effects::System => cx.write_to_clipboard(ClipboardItem::new_string(text)),
            Effects::Log(log) => log.borrow_mut().push(format!("clipboard:{text}")),
        }
        self.show_notice("Path copied", cx);
    }

    fn reveal_in_finder(&mut self, path: &str, cx: &mut Context<Self>) {
        let target = if path.is_empty() { self.root.clone() } else { self.root.join(path) };
        match &self.effects {
            Effects::System => {
                if let Err(error) = std::process::Command::new("open").arg("-R").arg(&target).spawn() {
                    self.show_notice(format!("Could not reveal in Finder: {error}"), cx);
                }
            }
            Effects::Log(log) => log.borrow_mut().push(format!("finder:{}", target.display())),
        }
    }
}

/// The explorer check's Trash: a folder beside its scratch vault.
fn test_trash() -> Option<PathBuf> {
    // The explorer's and the browsing check's scratch Trash.
    std::env::var_os("NOTOLIBRA_EXPLORER_TEST")
        .or_else(|| std::env::var_os("NOTOLIBRA_BROWSING_TEST"))
        .map(|_| std::env::temp_dir().join(format!("notolibra-explorer-test-{}", std::process::id())).join("trash"))
}

/// The settings the tree follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Switches {
    show_markdown_extensions: bool,
    show_markdown_icons: bool,
    auto_reveal_files: bool,
}

impl Switches {
    fn of(cx: &App) -> Switches {
        let settings = crate::appearance::settings(cx);
        Switches {
            show_markdown_extensions: settings.show_markdown_extensions,
            show_markdown_icons: settings.show_markdown_icons,
            auto_reveal_files: settings.auto_reveal_files,
        }
    }
}

fn load_state(file: Option<&Path>) -> (HashSet<String>, SortOrder) {
    let Some(text) = file.and_then(|f| std::fs::read_to_string(f).ok()) else { return (HashSet::new(), SortOrder::default()) };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else { return (HashSet::new(), SortOrder::default()) };
    let expanded = value["expanded"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default();
    let sort = value["sort"].as_str().and_then(SortOrder::from_key).unwrap_or_default();
    (expanded, sort)
}

impl Focusable for Explorer {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
