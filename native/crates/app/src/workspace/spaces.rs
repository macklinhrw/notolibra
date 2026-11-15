//! Workspaces, after Zen Browser's and the Electron app's
//! (`src/workspace/workspaces.ts`, `WorkspaceSwitcher.tsx`; docs/workspaces.md):
//! separate sets of tabs and panes in one vault, each with a name and an
//! emoji, switched from the ribbon's Workspaces button or with ⌃⌥Q / ⌃⌥E.
//! Default is the layout from before workspaces and can't be deleted. The
//! list is `pane_layout::workspaces`; where it and each layout are saved,
//! `store`.
//!
//! **Switching is a swap.** The workspace keeps one active set of pane
//! state (layout, sizes, views, titles, history, toggles, motion) in its own
//! fields, so every other module works on the shown workspace unchanged.
//! Every other visited workspace is a [`Space`]: the same fields, moved out
//! whole. A switch exchanges the two sets (field swaps: no layout is
//! rebuilt, no view made, no file read) and draws the other workspace on
//! the next frame. Views stay alive while hidden, as hidden tabs do, so a
//! note keeps its scroll, selection and undo, a page stays loaded and a
//! terminal keeps running. A workspace not visited since launch has only its
//! layout read (while the app is idle after launch); its visible tabs show
//! their pane surface in the switch frame and are built at the start of the
//! next one (`lifecycle::defer_shown`).
//!
//! **Memory:** a hidden workspace's tabs are hidden tabs: they unload after
//! "Unload tabs not viewed for" like any other, counted from when they were
//! last on screen, and early under memory pressure, hidden workspaces'
//! pages first (`lifecycle`). As in the Electron app, up to six workspaces
//! keep their views; switching to a seventh unloads the least recently used
//! one's tabs at once, keeping their places.
//!
//! **Bookkeeping in a hidden workspace** (moving a tab there, unloading,
//! following renames, importing) swaps it in for the duration of the call
//! with `spaces.hidden` set ([`PaneWorkspace::with_hidden`]): nothing is shown
//! or built, and nothing in it counts as seen.

use super::{PaneContent, PaneWorkspace, TabTitle, WorkspaceEvent, notes, render, store, toggles};
use gpui_kit::*;
use pane_layout::layout::{GridNode, Group, Layout, NodeData, PaneDescriptor};
use pane_layout::navigation::PaneNavigation;
use pane_layout::recency::TabRecency;
use pane_layout::sizing::{initial_sizing, project_sizing};
use pane_layout::workspaces::{DEFAULT_ID, WorkspaceEntry, Workspaces};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

actions!(
    pane_workspace,
    [
        NextWorkspace,
        PreviousWorkspace,
        ShowWorkspace1,
        ShowWorkspace2,
        ShowWorkspace3,
        ShowWorkspace4,
        ShowWorkspace5,
        ShowWorkspace6,
        ShowWorkspace7,
        ShowWorkspace8,
        ShowLastWorkspace
    ]
);

/// Workspaces that keep their views (`App.tsx`'s six mounted hosts).
const KEEP_LOADED: usize = 6;
/// After launch, other workspaces' layouts are read this long after the
/// window settles, one per turn.
const PREPARE_AFTER: Duration = Duration::from_secs(2);

/// App-level handlers for the keys above, for when the window's dispatch
/// doesn't reach the workspace (as for Zen mode in `main.rs`).
pub fn install_fallback(workspace: WeakEntity<PaneWorkspace>, window: AnyWindowHandle, cx: &mut App) {
    fn on<A: Action>(
        cx: &mut App,
        workspace: &WeakEntity<PaneWorkspace>,
        window: AnyWindowHandle,
        run: fn(&mut PaneWorkspace, &mut Window, &mut Context<PaneWorkspace>),
    ) {
        let workspace = workspace.clone();
        cx.on_action(move |_: &A, cx| {
            let workspace = workspace.clone();
            // Deferred: the action can arrive while the window is being updated.
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| workspace.update(cx, |ws, cx| run(ws, window, cx)));
            });
        });
    }
    on::<NextWorkspace>(cx, &workspace, window, |ws, window, cx| ws.cycle_workspace(1, window, cx));
    on::<PreviousWorkspace>(cx, &workspace, window, |ws, window, cx| ws.cycle_workspace(-1, window, cx));
    on::<ShowWorkspace1>(cx, &workspace, window, |ws, window, cx| ws.show_workspace_at(Some(0), window, cx));
    on::<ShowWorkspace2>(cx, &workspace, window, |ws, window, cx| ws.show_workspace_at(Some(1), window, cx));
    on::<ShowWorkspace3>(cx, &workspace, window, |ws, window, cx| ws.show_workspace_at(Some(2), window, cx));
    on::<ShowWorkspace4>(cx, &workspace, window, |ws, window, cx| ws.show_workspace_at(Some(3), window, cx));
    on::<ShowWorkspace5>(cx, &workspace, window, |ws, window, cx| ws.show_workspace_at(Some(4), window, cx));
    on::<ShowWorkspace6>(cx, &workspace, window, |ws, window, cx| ws.show_workspace_at(Some(5), window, cx));
    on::<ShowWorkspace7>(cx, &workspace, window, |ws, window, cx| ws.show_workspace_at(Some(6), window, cx));
    on::<ShowWorkspace8>(cx, &workspace, window, |ws, window, cx| ws.show_workspace_at(Some(7), window, cx));
    on::<ShowLastWorkspace>(cx, &workspace, window, |ws, window, cx| ws.show_workspace_at(None, window, cx));
}

/// The workspace root's listeners for the actions above.
pub(super) fn listeners(root: Stateful<Div>, cx: &mut Context<PaneWorkspace>) -> Stateful<Div> {
    let at = |index: Option<usize>| {
        move |this: &mut PaneWorkspace, window: &mut Window, cx: &mut Context<PaneWorkspace>| this.show_workspace_at(index, window, cx)
    };
    root.on_action(cx.listener(|this, _: &NextWorkspace, window, cx| this.cycle_workspace(1, window, cx)))
        .on_action(cx.listener(|this, _: &PreviousWorkspace, window, cx| this.cycle_workspace(-1, window, cx)))
        .on_action(cx.listener({
            let f = at(Some(0));
            move |this, _: &ShowWorkspace1, window, cx| f(this, window, cx)
        }))
        .on_action(cx.listener({
            let f = at(Some(1));
            move |this, _: &ShowWorkspace2, window, cx| f(this, window, cx)
        }))
        .on_action(cx.listener({
            let f = at(Some(2));
            move |this, _: &ShowWorkspace3, window, cx| f(this, window, cx)
        }))
        .on_action(cx.listener({
            let f = at(Some(3));
            move |this, _: &ShowWorkspace4, window, cx| f(this, window, cx)
        }))
        .on_action(cx.listener({
            let f = at(Some(4));
            move |this, _: &ShowWorkspace5, window, cx| f(this, window, cx)
        }))
        .on_action(cx.listener({
            let f = at(Some(5));
            move |this, _: &ShowWorkspace6, window, cx| f(this, window, cx)
        }))
        .on_action(cx.listener({
            let f = at(Some(6));
            move |this, _: &ShowWorkspace7, window, cx| f(this, window, cx)
        }))
        .on_action(cx.listener({
            let f = at(Some(7));
            move |this, _: &ShowWorkspace8, window, cx| f(this, window, cx)
        }))
        .on_action(cx.listener({
            let f = at(None);
            move |this, _: &ShowLastWorkspace, window, cx| f(this, window, cx)
        }))
}

/// A workspace's pane state while another shows: the per-workspace fields
/// of [`PaneWorkspace`], moved out whole ([`PaneWorkspace::exchange`]).
pub(super) struct Space {
    store: store::LayoutStore,
    layout: Layout,
    intent: Option<Layout>,
    measured: Option<Layout>,
    contents: HashMap<String, PaneContent>,
    subscriptions: HashMap<String, Vec<Subscription>>,
    titles: HashMap<String, TabTitle>,
    recency: TabRecency,
    maximized: Option<String>,
    split_origins: HashMap<String, String>,
    last_note_group: Option<String>,
    focused_note: Option<String>,
    navigation: PaneNavigation,
    drafts: HashMap<String, notes::SharedDraft>,
    shared: HashMap<String, Rc<std::cell::Cell<bool>>>,
    pending_offsets: HashMap<String, usize>,
    note_locations: notes::NoteLocations,
    toggles: toggles::ToggleTargets,
    frozen_browsers: HashSet<String>,
    motion: render::Motion,
}

/// The vault's workspaces: the list, and the hidden ones' pane state.
pub(super) struct Spaces {
    pub model: Workspaces,
    list: store::WorkspaceListStore,
    /// Visited (or prepared) workspaces other than the active one.
    stashed: HashMap<String, Space>,
    /// When each workspace was last shown, for keeping the six most recent.
    shown_at: HashMap<String, Instant>,
    /// A hidden workspace is swapped in for bookkeeping ([`PaneWorkspace::with_hidden`]).
    pub hidden: bool,
    _prepare: Option<Task<()>>,
}

impl Spaces {
    pub fn new(model: Workspaces, list: store::WorkspaceListStore) -> Self {
        Spaces { model, list, stashed: HashMap::new(), shown_at: HashMap::new(), hidden: false, _prepare: None }
    }

    fn save(&mut self) {
        self.list.save(&self.model);
    }
}

/// A new workspace (`WorkspaceSwitcher`'s Create): Files (240px) and a new
/// tab, as the Electron app starts one.
pub(super) fn new_workspace_layout(width: f64, height: f64) -> Layout {
    let mut layout = Layout::empty(width, height);
    let mut children = Vec::new();
    for (pane, size) in [(PaneDescriptor::new("files"), 240.), (PaneDescriptor::new("launcher"), (width - 240.).max(360.))] {
        let (id, group) = (super::uuid(), super::uuid());
        layout.panels.insert(id.clone(), pane);
        children.push(GridNode::leaf(Group { id: group, views: vec![id.clone()], active_view: Some(id) }, size));
    }
    layout.active_group = children.get(1).and_then(|node| match &node.data {
        NodeData::Leaf(group) => Some(group.id.clone()),
        NodeData::Branch(_) => None,
    });
    layout.grid.root = GridNode::branch(height, children);
    layout
}

/// An emoji Zen keeps for a space, or nothing for an icon name
/// (`chrome://…`, an SVG's name) the ribbon couldn't draw.
fn zen_icon(icon: Option<&str>) -> String {
    let icon = icon.unwrap_or_default().trim();
    let plain =
        !icon.is_empty() && icon.chars().count() <= 4 && !icon.chars().any(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '/' | '.'));
    if plain { pane_layout::workspaces::clean_icon(icon) } else { String::new() }
}

/// The same page, for not opening a tab twice: addresses compared without
/// a trailing slash or fragment.
fn same_page(a: &str, b: &str) -> bool {
    let key = |url: &str| url.split('#').next().unwrap_or(url).trim_end_matches('/').to_owned();
    key(a) == key(b)
}

/// One tab of a workspace, as the palette's Open tabs lists it.
pub(super) struct SpaceTab {
    pub pane: String,
    pub title: String,
    pub kind: String,
    /// A file's vault path or a page's address.
    pub resource: Option<String>,
    /// 1-based group number in tree order.
    pub group: usize,
    pub hidden: bool,
    pub active: bool,
    /// Its view is built (else never shown since launch, or unloaded).
    pub built: bool,
    pub viewed: u64,
    /// Unsaved edits (the tab's dot).
    pub dirty: bool,
    /// A page's favicon, as its tab shows it.
    pub favicon: Option<std::sync::Arc<gpui_kit::Image>>,
}

/// A workspace's tabs from its pane state, in tree and tab order.
fn tabs_in(
    layout: &Layout,
    titles: &HashMap<String, TabTitle>,
    contents: &HashMap<String, PaneContent>,
    recency: &TabRecency,
    active: Option<&str>,
) -> Vec<SpaceTab> {
    let visible: HashSet<String> = layout.visible_groups().iter().map(|g| g.id.clone()).collect();
    layout
        .groups()
        .iter()
        .enumerate()
        .flat_map(|(index, group)| {
            let hidden = !visible.contains(&group.id);
            group.views.iter().filter_map(move |pane| {
                let descriptor = layout.panels.get(pane)?;
                Some(SpaceTab {
                    pane: pane.clone(),
                    title: titles.get(pane).map(|t| t.title.to_string()).unwrap_or_else(|| super::descriptor_title(descriptor)),
                    kind: descriptor.kind.clone(),
                    resource: (descriptor.is_file() || descriptor.kind == "browser")
                        .then(|| descriptor.resource.clone())
                        .flatten()
                        .filter(|r| !r.is_empty()),
                    group: index + 1,
                    hidden,
                    active: active == Some(pane.as_str()),
                    built: contents.contains_key(pane),
                    viewed: recency.rank(pane),
                    dirty: titles.get(pane).is_some_and(|t| t.dirty),
                    favicon: titles.get(pane).and_then(|t| t.favicon.clone()),
                })
            })
        })
        .collect()
}

/// What an import of Zen's spaces did (`import_zen_spaces`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpacesImported {
    /// Workspaces made: mark, name, tabs.
    pub created: Vec<(String, String, usize)>,
    /// Workspaces imported before that got new tabs: mark, name, tabs added.
    pub updated: Vec<(String, String, usize)>,
    /// Tabs already open in their workspace, not added again.
    pub skipped: usize,
}

impl PaneWorkspace {
    /// The pane that shows `owner` (a pane's view, a note's editor, the
    /// Feeds reader's header), and the hidden workspace holding it, if not
    /// the shown one: what the ribbon's Audio panel shows for a source.
    pub fn pane_of_entity(&self, owner: EntityId, cx: &App) -> Option<(Option<String>, String)> {
        let holds = |content: &PaneContent| {
            content.entity_id() == Some(owner)
                || match content {
                    PaneContent::Note(note) => {
                        let note = note.read(cx);
                        note.editor().entity_id() == owner || note.applet_view().is_some_and(|view| view.entity_id() == owner)
                    }
                    PaneContent::Feeds(feeds) => feeds.read(cx).header_id() == owner,
                    _ => false,
                }
        };
        let find = |contents: &HashMap<String, PaneContent>| contents.iter().find(|(_, c)| holds(c)).map(|(id, _)| id.clone());
        if let Some(pane) = find(&self.contents) {
            return Some((None, pane));
        }
        self.spaces.stashed.iter().find_map(|(space, stashed)| find(&stashed.contents).map(|pane| (Some(space.clone()), pane)))
    }

    /// A pane's descriptor in the shown workspace or a hidden one (with that
    /// workspace's id), and its tab title: the audio model's pane levels
    /// (`audio_host`).
    pub(super) fn panel_anywhere(&self, pane: &str) -> Option<(Option<&str>, &PaneDescriptor, String)> {
        if let Some(descriptor) = self.layout.panels.get(pane) {
            return Some((None, descriptor, self.title(pane).title.to_string()));
        }
        self.spaces.stashed.iter().find_map(|(id, space)| {
            let descriptor = space.layout.panels.get(pane)?;
            let title = space.titles.get(pane).map(|t| t.title.to_string()).unwrap_or_else(|| super::descriptor_title(descriptor));
            Some((Some(id.as_str()), descriptor, title))
        })
    }

    /// Shows and focuses the pane that shows `owner` (`pane_of_entity`),
    /// switching workspace first when it's in another. Returns whether one did.
    pub fn reveal_entity(&mut self, owner: EntityId, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((space, pane)) = self.pane_of_entity(owner, cx) else { return false };
        if let Some(space) = space
            && !self.switch_workspace(&space, window, cx)
        {
            return false;
        }
        self.activate(&pane, true, window, cx);
        true
    }

    // Reading.

    /// The vault's workspaces, in order, and the active one's id.
    pub fn workspaces(&self) -> &Workspaces {
        &self.spaces.model
    }

    pub fn active_workspace(&self) -> &WorkspaceEntry {
        self.spaces.model.active_entry()
    }

    /// Whether a workspace's views are kept (visited or prepared), for checks.
    pub fn workspace_loaded(&self, id: &str) -> bool {
        id == self.spaces.model.active || self.spaces.stashed.contains_key(id)
    }

    /// A hidden workspace's panes in tree and tab order: (id, kind, title,
    /// kept, built), for checks.
    pub fn hidden_tabs_for_check(&self, id: &str) -> Vec<(String, String, String, bool, bool)> {
        let Some(space) = self.spaces.stashed.get(id) else { return Vec::new() };
        space
            .layout
            .groups()
            .iter()
            .flat_map(|g| g.views.iter())
            .filter_map(|pane| {
                let descriptor = space.layout.panels.get(pane)?;
                let title = space.titles.get(pane).map(|t| t.title.to_string()).unwrap_or_else(|| super::descriptor_title(descriptor));
                let kept = descriptor.state.get("kept") == Some(&serde_json::Value::Bool(true));
                Some((pane.clone(), descriptor.kind.clone(), title, kept, space.contents.contains_key(pane)))
            })
            .collect()
    }

    /// The title of a hidden workspace's active tab, for checks.
    pub fn hidden_active_tab_for_check(&self, id: &str) -> Option<String> {
        let space = self.spaces.stashed.get(id)?;
        let group = space.layout.group(space.layout.active_group.as_deref()?)?;
        Some(super::descriptor_title(space.layout.panels.get(group.active_view.as_deref()?)?))
    }

    /// The file holding the list, for checks.
    pub fn spaces_list_file_for_check(&self) -> std::path::PathBuf {
        self.spaces.list.file().to_owned()
    }

    /// How many views every workspace holds, for checks: (id, built views).
    pub fn built_views(&self) -> Vec<(String, usize)> {
        let mut out = vec![(self.spaces.model.active.clone(), self.contents.len())];
        out.extend(self.spaces.stashed.iter().map(|(id, space)| (id.clone(), space.contents.len())));
        out
    }

    /// Every workspace with the tabs known without reading a file (the ⌘K
    /// palette's Open tabs): the shown one's and every visited or prepared
    /// one's; `None` for a workspace whose layout hasn't been read yet.
    pub(super) fn every_workspace_tabs(&self) -> Vec<(WorkspaceEntry, Option<Vec<SpaceTab>>)> {
        self.spaces
            .model
            .list
            .iter()
            .map(|entry| {
                let tabs = if entry.id == self.spaces.model.active {
                    let active = self.active_pane();
                    Some(tabs_in(&self.layout, &self.titles, &self.contents, &self.recency, active.as_deref()))
                } else {
                    self.spaces
                        .stashed
                        .get(&entry.id)
                        .map(|space| tabs_in(&space.layout, &space.titles, &space.contents, &space.recency, None))
                };
                (entry.clone(), tabs)
            })
            .collect()
    }

    // Exchanging the shown workspace's state.

    /// Swaps the shown workspace's pane state with `space`'s.
    fn exchange(&mut self, space: &mut Space) {
        use std::mem::swap;
        swap(&mut self.store, &mut space.store);
        swap(&mut self.layout, &mut space.layout);
        swap(&mut self.intent, &mut space.intent);
        swap(&mut self.measured, &mut space.measured);
        swap(&mut self.contents, &mut space.contents);
        swap(&mut self.subscriptions, &mut space.subscriptions);
        swap(&mut self.titles, &mut space.titles);
        swap(&mut self.recency, &mut space.recency);
        swap(&mut self.maximized, &mut space.maximized);
        swap(&mut self.split_origins, &mut space.split_origins);
        swap(&mut self.last_note_group, &mut space.last_note_group);
        swap(&mut self.focused_note, &mut space.focused_note);
        swap(&mut self.navigation, &mut space.navigation);
        swap(&mut self.drafts, &mut space.drafts);
        swap(&mut self.shared, &mut space.shared);
        swap(&mut self.pending_offsets, &mut space.pending_offsets);
        swap(&mut self.note_locations, &mut space.note_locations);
        swap(&mut self.toggles, &mut space.toggles);
        swap(&mut self.frozen_browsers, &mut space.frozen_browsers);
        swap(&mut self.motion, &mut space.motion);
    }

    /// Runs `f` with hidden workspace `id` swapped in (`spaces.hidden` set:
    /// nothing is built or counted as seen), loading its layout first if it
    /// hasn't been. For the shown workspace, runs `f` on it directly.
    pub(super) fn in_workspace<R>(&mut self, id: &str, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        if id == self.spaces.model.active {
            return Some(f(self));
        }
        self.spaces.model.get(id)?;
        self.ensure_stashed(id);
        self.with_hidden(id, f)
    }

    fn with_hidden<R>(&mut self, id: &str, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        let mut space = self.spaces.stashed.remove(id)?;
        self.exchange(&mut space);
        let was = std::mem::replace(&mut self.spaces.hidden, true);
        let result = f(self);
        self.spaces.hidden = was;
        self.exchange(&mut space);
        self.spaces.stashed.insert(id.to_owned(), space);
        Some(result)
    }

    /// The ids of the hidden workspaces holding pane state.
    fn stashed_ids(&self) -> Vec<String> {
        self.spaces.stashed.keys().cloned().collect()
    }

    /// Reads a workspace's saved layout into a hidden [`Space`] (no views
    /// are made), unless it's there already.
    fn ensure_stashed(&mut self, id: &str) {
        if id == self.spaces.model.active || self.spaces.stashed.contains_key(id) {
            return;
        }
        let started = Instant::now();
        let mut store = store::LayoutStore::for_workspace(&self.layout_dir, &self.vault, id);
        let saved = store.load();
        let (width, height) = (self.layout.grid.width, self.layout.grid.height);
        let layout = match saved.layout.clone() {
            Some(layout) if !layout.panels.is_empty() => layout,
            _ => {
                if saved.unreadable {
                    log::warn!("workspace: the saved layout of workspace {id} could not be read; it starts again");
                }
                if id == DEFAULT_ID {
                    super::default_layout(&self.vault, &self.home_url(), width, height)
                } else {
                    new_workspace_layout(width, height)
                }
            }
        };
        let mut intent = saved.intent.filter(|_| saved.layout.is_some()).unwrap_or_else(|| initial_sizing(&layout));
        intent.panels = layout.panels.clone();
        intent.floating = layout.floating.clone();
        intent.opacity = layout.opacity.clone();
        intent.minimized = layout.minimized.clone();
        intent.blur = layout.blur.clone();
        let projected = project_sizing(&intent, width, height);
        let mut recency = TabRecency::default();
        for group in projected.groups() {
            if let Some(active) = &group.active_view {
                recency.viewed(active);
            }
        }
        let space = Space {
            store,
            layout: projected.clone(),
            intent: Some(intent),
            measured: Some(projected),
            contents: HashMap::new(),
            subscriptions: HashMap::new(),
            titles: HashMap::new(),
            recency,
            maximized: None,
            split_origins: saved.split_origins,
            last_note_group: None,
            focused_note: saved.focused_note,
            navigation: Default::default(),
            drafts: HashMap::new(),
            shared: HashMap::new(),
            pending_offsets: HashMap::new(),
            note_locations: Default::default(),
            toggles: saved.toggles,
            frozen_browsers: HashSet::new(),
            motion: Default::default(),
        };
        self.spaces.stashed.insert(id.to_owned(), space);
        let restoring = std::mem::replace(&mut self.restoring, true);
        self.with_hidden(id, |this| {
            this.last_note_group = this.document_group(None);
            this.record_active_visits();
        });
        self.restoring = restoring;
        log::debug!("workspace: read workspace {id}'s layout in {:.2} ms", started.elapsed().as_secs_f64() * 1000.);
    }

    /// After launch, once the app is idle: reads the other workspaces'
    /// layouts, one per turn, so a first switch reads no file.
    pub(super) fn prepare_workspaces(&mut self, cx: &mut Context<Self>) {
        if self.spaces.model.list.len() < 2 {
            return;
        }
        self.spaces._prepare = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PREPARE_AFTER).await;
            loop {
                let more = this
                    .update(cx, |this, _| {
                        let waiting = this.spaces.model.list.iter().map(|e| e.id.clone()).find(|id| !this.workspace_loaded(id));
                        match waiting {
                            Some(id) => {
                                this.ensure_stashed(&id);
                                true
                            }
                            None => false,
                        }
                    })
                    .unwrap_or(false);
                if !more {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(50)).await;
            }
        }));
    }

    // Switching.

    /// ⌃⌥E and ⌃⌥Q: the next or previous workspace, wrapping around.
    pub fn cycle_workspace(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.spaces.model.cycled(step).id.clone();
        self.switch_workspace(&id, window, cx);
    }

    /// ⌃1–⌃8 and ⌃9: a workspace by its place, or the last.
    fn show_workspace_at(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let list = &self.spaces.model.list;
        let Some(entry) = index.and_then(|i| list.get(i)).or(if index.is_none() { list.last() } else { None }) else { return };
        let id = entry.id.clone();
        self.switch_workspace(&id, window, cx);
    }

    /// Shows workspace `id` (module docs: a swap, drawn on the next frame).
    /// Returns whether it switched.
    pub fn switch_workspace(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if id == self.spaces.model.active || self.spaces.model.get(id).is_none() || self.spaces.hidden {
            return false;
        }
        let started = Instant::now();
        let warm = self.spaces.stashed.contains_key(id);
        self.leave_workspace(window, cx);
        self.ensure_stashed(id);
        let Some(mut incoming) = self.spaces.stashed.remove(id) else { return false };
        self.exchange(&mut incoming);
        let previous = std::mem::replace(&mut self.spaces.model.active, id.to_owned());
        self.spaces.stashed.insert(previous.clone(), incoming);
        let now = Instant::now();
        self.spaces.shown_at.insert(previous.clone(), now);
        self.spaces.shown_at.insert(id.to_owned(), now);
        self.spaces.save();
        self.enter_workspace(&previous, window, cx);
        self.keep_recent_workspaces(cx);
        let handled = started.elapsed();
        log::info!(
            "workspace: switched to {} ({}) in {:.2} ms",
            self.active_workspace().name,
            if warm { "warm" } else { "first visit" },
            handled.as_secs_f64() * 1000.
        );
        true
    }

    /// Before the shown workspace is swapped out: a drag ends, its pages
    /// hide their surfaces, Zen mode lets go of its page, and its layout and
    /// tabs' last-seen times are saved.
    fn leave_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_layout_editor(window, cx);
        if self.drag.active() {
            self.cancel_drag(window, cx);
        }
        for id in std::mem::take(&mut self.shown_browsers) {
            if let Some(PaneContent::Browser(browser)) = self.contents.get(&id) {
                browser.update(cx, |browser, _| browser.hide_page());
            }
        }
        self.zen_release_page(window, cx);
        self.mark_seen();
        self.persist();
    }

    /// After the swap: the new workspace draws at once at this size, its
    /// unbuilt visible tabs build a frame later, tab titles and shared
    /// drafts catch up with what changed while it was hidden.
    fn enter_workspace(&mut self, previous: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.motion.snap_next();
        let active = self.active_pane();
        // Drawn this frame, built the next (a cold workspace's visible tabs).
        self.defer_shown(active.as_deref());
        let mounted: Vec<String> = self.contents.keys().cloned().collect();
        for id in &mounted {
            self.refresh_title(id, cx);
        }
        self.adopt_drafts_from(previous, cx);
        self.update_shared();
        self.sync_explorers(cx);
        self.sync_history(cx);
        match active.as_deref() {
            Some(id) if self.contents.contains_key(id) => self.focus_pane(id, window, cx),
            _ => window.focus(&self.focus_handle, cx),
        }
        cx.emit(WorkspaceEvent::ActiveChanged);
        cx.notify();
    }

    /// A note open in both workspaces: the shown view takes the draft the
    /// other last had, unsaved edits included (as two views of one note
    /// share one draft).
    fn adopt_drafts_from(&mut self, other: &str, cx: &mut Context<Self>) {
        let Some(space) = self.spaces.stashed.get(other) else { return };
        let theirs: HashMap<String, Entity<crate::note_pane::NotePane>> = space
            .contents
            .iter()
            .filter_map(|(id, content)| match content {
                PaneContent::Note(note) => Some((space.layout.panels.get(id)?.resource.clone()?, note.clone())),
                _ => None,
            })
            .collect();
        if theirs.is_empty() {
            return;
        }
        let ours: Vec<(String, Entity<crate::note_pane::NotePane>)> = self
            .contents
            .iter()
            .filter_map(|(id, content)| match content {
                PaneContent::Note(note) => Some((self.layout.panels.get(id)?.resource.clone()?, note.clone())),
                _ => None,
            })
            .collect();
        for (resource, note) in ours {
            let Some(source) = theirs.get(&resource) else { continue };
            let draft = source.read(cx).draft_state(cx);
            if note.read(cx).draft_state(cx) != draft {
                note.update(cx, |note, cx| note.adopt_draft(&draft, cx));
            }
        }
    }

    /// Beyond the six most recently shown workspaces, a hidden one's tabs
    /// unload at once (`App.tsx` keeps six hosts mounted).
    fn keep_recent_workspaces(&mut self, cx: &mut Context<Self>) {
        let mut loaded: Vec<(Instant, String)> = self
            .spaces
            .stashed
            .iter()
            .filter(|(_, space)| {
                space.contents.keys().any(|id| space.layout.panels.get(id).is_some_and(|p| super::lifecycle::unloadable_kind(&p.kind)))
            })
            .map(|(id, _)| (self.spaces.shown_at.get(id).copied().unwrap_or_else(Instant::now), id.clone()))
            .collect();
        if loaded.len() < KEEP_LOADED {
            return;
        }
        loaded.sort();
        let excess = loaded.len() + 1 - KEEP_LOADED;
        for (_, id) in loaded.into_iter().take(excess) {
            let count = self.with_hidden(&id, |this| this.unload_idle(Duration::ZERO, None, cx)).unwrap_or(0);
            log::info!("workspace: workspace {id} not shown recently: unloaded {count} tabs");
        }
    }

    // The list's edits (the switcher's rows and form).

    /// Create: a new workspace, shown at once, with Files and a new tab.
    pub fn create_workspace(&mut self, name: &str, icon: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let active = self.spaces.model.active.clone();
        let id = super::uuid()[..8].to_owned();
        let created = self.spaces.model.create(&id, name, icon, None)?;
        // Made active by the switch, not by the list.
        self.spaces.model.active = active;
        self.spaces.save();
        self.switch_workspace(&created, window, cx);
        // Saved now, so the file exists before the first change.
        self.persist();
        Some(created)
    }

    /// Save: a new name or emoji.
    pub fn update_workspace(&mut self, id: &str, name: Option<&str>, icon: Option<&str>, cx: &mut Context<Self>) {
        if self.spaces.model.update(id, name, icon) {
            self.spaces.save();
            cx.notify();
        }
    }

    /// Move up and Move down.
    pub fn move_workspace(&mut self, id: &str, step: isize, cx: &mut Context<Self>) {
        if self.spaces.model.shift(id, step) {
            self.spaces.save();
            cx.notify();
        }
    }

    /// Delete: closes the workspace's tabs (its terminals end, its pages
    /// close) and forgets its layout; when it's shown, the one before it
    /// shows first. Unsaved edits that can't be saved stop the deletion.
    pub fn delete_workspace(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if id == DEFAULT_ID || self.spaces.model.get(id).is_none() {
            return false;
        }
        let name = self.spaces.model.get(id).map(|e| e.name.clone()).unwrap_or_default();
        if let Some(Err(error)) = self.in_workspace(id, |this| this.flush_notes(cx)) {
            log::warn!("workspace: deleting {name}: {error}");
            self.show_status(format!("Some edits in “{name}” could not be saved. Resolve the save error before deleting it."), cx);
            return false;
        }
        if self.spaces.model.active == id {
            let index = self.spaces.model.index(id).unwrap_or(0);
            let before = self.spaces.model.list[index.saturating_sub(1)].id.clone();
            self.switch_workspace(&before, window, cx);
        }
        // Its terminals' saved histories, built or not.
        let layout = match self.spaces.stashed.get(id) {
            Some(space) => Some(space.layout.clone()),
            None => store::LayoutStore::for_workspace(&self.layout_dir, &self.vault, id).load().layout,
        };
        for pane in layout.iter().flat_map(|layout| layout.panels.values()).filter(|p| p.kind == "terminal") {
            if let Some(terminal) = pane.state.get("terminalId").and_then(serde_json::Value::as_str) {
                crate::terminal::saved::forget(terminal);
            }
        }
        if let Some(mut space) = self.spaces.stashed.remove(id) {
            for (pane, content) in space.contents.drain() {
                self.forget_lifecycle(&pane);
                match content {
                    PaneContent::Browser(browser) => browser.update(cx, |browser, _| browser.close_page()),
                    // A terminal's shell ends with its tab.
                    PaneContent::Terminal(terminal) => terminal.update(cx, |terminal, _| terminal.shutdown()),
                    _ => {}
                }
            }
            space.store.remove();
        } else {
            store::LayoutStore::for_workspace(&self.layout_dir, &self.vault, id).remove();
        }
        self.spaces.shown_at.remove(id);
        self.spaces.model.remove(id);
        self.spaces.save();
        log::info!("workspace: deleted workspace {name}");
        cx.notify();
        true
    }

    // Moving tabs between workspaces.

    /// Move ▸ To workspace: the tab leaves this workspace and joins the main
    /// pane of `target`, behind its current tab; this workspace stays shown.
    /// Its view moves with it (a page stays loaded, a terminal keeps
    /// running); a note is saved first, as when closing it.
    pub fn move_to_workspace(&mut self, id: &str, target: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if target == self.spaces.model.active
            || self.spaces.model.get(target).is_none()
            || !self.layout.panels.contains_key(id)
            || self.spaces.hidden
        {
            return false;
        }
        let kept_elsewhere = self.draft_kept_elsewhere(id);
        let flushed = match self.contents.get(id) {
            Some(PaneContent::Note(note)) => note.clone().update(cx, |note, cx| note.flush_for_explorer(cx)),
            // A code file's unsaved edits move with its tab (saving is manual).
            _ => Ok(()),
        };
        if let Err(message) = flushed
            && !kept_elsewhere
        {
            let title = self.title(id).title;
            self.show_status(format!("“{title}” could not be saved, so it stays here. {message}"), cx);
            return false;
        }
        let mut pane = self.layout.panels[id].clone();
        pane.keep();
        if self.shown_browsers.remove(id)
            && let Some(PaneContent::Browser(browser)) = self.contents.get(id)
        {
            browser.update(cx, |browser, _| browser.hide_page());
        }
        if self.frozen_browsers.remove(id)
            && let Some(PaneContent::Browser(browser)) = self.contents.get(id)
        {
            browser.update(cx, |browser, cx| browser.freeze(false, cx));
        }
        if self.zen_draws(id) {
            self.zen_release_page(window, cx);
        }
        let content = self.contents.remove(id);
        let subscriptions = self.subscriptions.remove(id);
        let title = self.titles.remove(id);
        let shared = self.shared.remove(id);
        let lifecycle = self.take_lifecycle(id);
        self.remove(id, window, cx);
        let moved = id.to_owned();
        self.in_workspace(target, |this| {
            let group = this.document_group(None).or_else(|| this.active_group());
            this.add_pane(moved.clone(), pane, group.as_deref(), None, true, window, cx);
            if let Some(content) = content {
                this.contents.insert(moved.clone(), content);
            }
            if let Some(subscriptions) = subscriptions {
                this.subscriptions.insert(moved.clone(), subscriptions);
            }
            if let Some(title) = title {
                this.titles.insert(moved.clone(), title);
            }
            if let Some(shared) = shared {
                this.shared.insert(moved.clone(), shared);
            }
            this.put_lifecycle(&moved, lifecycle);
            this.update_shared();
            this.persist();
        });
        log::info!("workspace: moved a tab to workspace {target}");
        cx.notify();
        true
    }

    // Following the vault in hidden workspaces.

    /// Saves hidden workspaces' unsaved notes (before a file operation, or
    /// leaving the vault). The first error stops it.
    pub(super) fn flush_hidden_notes(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        for id in self.stashed_ids() {
            self.with_hidden(&id, |this| this.flush_notes(cx)).unwrap_or(Ok(()))?;
        }
        Ok(())
    }

    /// Files moved or removed: hidden workspaces' notes and tabs follow, as
    /// the shown one's do (`files_changed`).
    pub(super) fn hidden_files_changed(&mut self, change: &crate::explorer::FilesChange, window: &mut Window, cx: &mut Context<Self>) {
        for id in self.stashed_ids() {
            self.with_hidden(&id, |this| {
                let notes: Vec<(String, Entity<crate::note_pane::NotePane>)> = this
                    .contents
                    .iter()
                    .filter_map(|(id, content)| match content {
                        PaneContent::Note(note) => Some((id.clone(), note.clone())),
                        _ => None,
                    })
                    .collect();
                for (id, note) in &notes {
                    note.update(cx, |note, cx| note.files_changed(change, window, cx));
                    this.refresh_title(id, cx);
                }
                for (from, to) in &change.moved {
                    this.navigation.rename(from, to);
                }
                for gone in &change.removed {
                    this.navigation.remove(gone);
                }
                for pane in this.layout.panels.values_mut() {
                    if pane.kind == "note"
                        && let Some(resource) = &pane.resource
                    {
                        let moved = vault_ops::paths::remap_path(resource, &change.moved);
                        if &moved != resource {
                            pane.resource = Some(moved);
                            pane.keep();
                        }
                    }
                }
                this.persist();
            });
        }
    }

    /// The minute check in every workspace: the shown one's hidden tabs and
    /// every tab of the hidden ones.
    pub(super) fn check_unloading_everywhere(&mut self, cx: &mut Context<Self>) -> usize {
        let mut count = self.check_unloading(cx);
        for id in self.stashed_ids() {
            count += self.with_hidden(&id, |this| this.check_unloading(cx)).unwrap_or(0);
        }
        count
    }

    /// Memory pressure: hidden workspaces' pages go first, least recently
    /// shown workspace first, then their other tabs, then the shown
    /// workspace's hidden tabs (`relieve_pressure`).
    pub(super) fn relieve_pressure_everywhere(&mut self, level: super::lifecycle::Pressure, cx: &mut Context<Self>) -> usize {
        let floor = super::lifecycle::pressure_floor(level);
        let mut order: Vec<(Instant, String)> =
            self.stashed_ids().into_iter().map(|id| (self.spaces.shown_at.get(&id).copied().unwrap_or_else(Instant::now), id)).collect();
        order.sort();
        let mut count = 0;
        for (_, id) in &order {
            count += self.with_hidden(id, |this| this.unload_idle(floor, Some(&["browser"]), cx)).unwrap_or(0);
        }
        for (_, id) in &order {
            count += self.with_hidden(id, |this| this.unload_idle(floor, None, cx)).unwrap_or(0);
        }
        count + self.relieve_pressure(level, cx)
    }

    /// Lets go of every hidden workspace's views (another vault opens).
    pub(super) fn release_hidden(&mut self, cx: &mut App) {
        for (_, mut space) in self.spaces.stashed.drain() {
            for (_, content) in space.contents.drain() {
                match content {
                    PaneContent::Browser(browser) => browser.update(cx, |browser, _| browser.close_page()),
                    // Saved, to come back with the vault.
                    PaneContent::Terminal(terminal) => terminal.update(cx, |terminal, _| terminal.suspend()),
                    _ => {}
                }
            }
        }
    }

    // Importing another browser's spaces.

    /// Each chosen space of an imported session becomes a workspace with its
    /// name and emoji (docs/browser-data.md): its pinned tabs first, kept,
    /// then the rest, the tab that was selected active, beside Files.
    /// Essentials (shared by every Zen space; the Electron app has no
    /// equivalent) join the space that was showing in Zen, else the first
    /// chosen, as kept tabs. Tabs load only when first shown. A space
    /// imported before (by its source and id) gets only the tabs it doesn't
    /// have open yet, so importing again makes no duplicates. The shown
    /// workspace stays shown.
    pub fn import_zen_spaces(
        &mut self,
        session: &browser_data::session::ImportedSession,
        chosen: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SpacesImported {
        use browser_data::session::SessionTab;
        let mut report = SpacesImported::default();
        let spaces: Vec<&browser_data::session::SessionSpace> = session.spaces.iter().filter(|s| chosen.contains(&s.id)).collect();
        let essentials_with =
            session.active_space.clone().filter(|id| chosen.contains(id)).or_else(|| spaces.first().map(|s| s.id.clone()));
        for space in spaces {
            let mut tabs: Vec<(&SessionTab, bool)> = Vec::new();
            if essentials_with.as_deref() == Some(space.id.as_str()) {
                tabs.extend(session.essentials.iter().map(|t| (t, true)));
            }
            tabs.extend(space.tabs.iter().map(|t| (t, t.pinned)));
            if tabs.is_empty() {
                continue;
            }
            let source = format!("{}#{}", session.source, space.id);
            let descriptor = |tab: &SessionTab, kept: bool| {
                let mut pane = PaneDescriptor::browser(&tab.url);
                let title = match &tab.folder {
                    Some(folder) => format!("{folder} › {}", if tab.title.is_empty() { &tab.url } else { &tab.title }),
                    None => tab.title.clone(),
                };
                pane.state.insert("title".into(), serde_json::Value::String(title));
                if kept {
                    pane.state.insert("kept".into(), serde_json::Value::Bool(true));
                }
                pane
            };
            match self.spaces.model.by_source(&source).map(|e| (e.id.clone(), e.mark(), e.name.clone())) {
                Some((id, mark, name)) => {
                    let mut added = 0;
                    let mut skipped = 0;
                    self.in_workspace(&id, |this| {
                        let open: Vec<String> =
                            this.layout.panels.values().filter(|p| p.kind == "browser").filter_map(|p| p.resource.clone()).collect();
                        let group = this.document_group(None).or_else(|| this.active_group());
                        for (tab, kept) in &tabs {
                            if open.iter().any(|url| same_page(url, &tab.url)) {
                                skipped += 1;
                                continue;
                            }
                            this.add_pane(super::uuid(), descriptor(tab, *kept), group.as_deref(), None, true, window, cx);
                            added += 1;
                        }
                        this.persist();
                    });
                    report.skipped += skipped;
                    if added > 0 {
                        report.updated.push((mark, name, added));
                    }
                }
                None => {
                    let id = super::uuid()[..8].to_owned();
                    let active = self.spaces.model.active.clone();
                    if self.spaces.model.create(&id, &space.name, &zen_icon(space.icon.as_deref()), Some(source)).is_none() {
                        log::warn!("workspace: no room for another workspace; {} not imported", space.name);
                        continue;
                    }
                    self.spaces.model.active = active;
                    // A new workspace (Files and a new tab) whose new tab
                    // gives way to the space's tabs.
                    self.ensure_stashed(&id);
                    let selected = tabs.iter().position(|(t, _)| t.selected).unwrap_or(0);
                    self.with_hidden(&id, |this| {
                        let launcher = this.ordered_panes().into_iter().find(|p| this.layout.panels[p].kind == "launcher");
                        let group = launcher.as_ref().and_then(|p| this.layout.group_of(p)).map(|g| g.id.clone());
                        let mut ids = Vec::new();
                        for (tab, kept) in &tabs {
                            ids.push(this.add_pane(super::uuid(), descriptor(tab, *kept), group.as_deref(), None, true, window, cx));
                        }
                        if let Some(launcher) = launcher {
                            this.remove(&launcher, window, cx);
                        }
                        if let Some(selected) = ids.get(selected)
                            && let Some(group) = this.layout.group_of(selected).map(|g| g.id.clone())
                        {
                            if let Some(g) = this.layout.group_mut(&group) {
                                g.active_view = Some(selected.clone());
                            }
                            this.layout.active_group = Some(group);
                            this.recency.viewed(selected);
                        }
                        this.persist();
                    });
                    let entry = self.spaces.model.get(&id).cloned();
                    if let Some(entry) = entry {
                        report.created.push((entry.mark(), entry.name, tabs.len()));
                    }
                }
            }
        }
        self.spaces.save();
        log::info!(
            "workspace: imported spaces: {} created, {} updated, {} tabs already open",
            report.created.len(),
            report.updated.len(),
            report.skipped
        );
        cx.notify();
        report
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would shadow the standard one.
    use super::{new_workspace_layout, same_page, store, zen_icon};
    use pane_layout::workspaces::Workspaces;
    use std::collections::HashMap;

    #[test]
    fn zen_icons_keep_emoji_only() {
        assert_eq!(zen_icon(Some("💼")), "💼");
        assert_eq!(zen_icon(Some(" 🗄️ ")), "🗄️");
        assert_eq!(zen_icon(Some("chrome://browser/skin/zen-icons/selectable/star.svg")), "");
        assert_eq!(zen_icon(Some("star")), "");
        assert_eq!(zen_icon(None), "");
    }

    #[test]
    fn the_same_page_ignores_a_trailing_slash_and_fragment() {
        assert!(same_page("https://a.com/", "https://a.com"));
        assert!(same_page("https://a.com/x#top", "https://a.com/x"));
        assert!(!same_page("https://a.com/x", "https://a.com/y"));
    }

    #[test]
    fn an_unloaded_page_is_titled_by_its_saved_title_then_history_then_address() {
        use browser_data::history::{Transition, Visit};
        use pane_layout::layout::PaneDescriptor;
        let visited = "https://titles.example/visited";
        let visit = Visit { url: visited.into(), title: Some("Visited page".into()), time: 1, transition: Transition::Typed };
        crate::browsing::store().record_visit(&visit).unwrap();
        assert_eq!(super::super::descriptor_title(&PaneDescriptor::browser(visited)), "Visited page");
        let mut saved = PaneDescriptor::browser(visited);
        saved.state.insert("title".into(), "Saved title".into());
        assert_eq!(super::super::descriptor_title(&saved), "Saved title");
        let unknown = "https://titles.example/never";
        assert_eq!(super::super::descriptor_title(&PaneDescriptor::browser(unknown)), unknown);
    }

    #[test]
    fn a_new_workspace_has_files_and_a_new_tab() {
        let layout = new_workspace_layout(1200., 800.);
        let kinds: Vec<Vec<String>> =
            layout.groups().iter().map(|g| g.views.iter().map(|v| layout.panels[v].kind.clone()).collect()).collect();
        assert_eq!(kinds, [vec!["files".to_owned()], vec!["launcher".to_owned()]]);
        let active = layout.active_group.clone().unwrap();
        assert_eq!(layout.group(&active).and_then(|g| g.active_view.as_ref()).map(|v| layout.panels[v].kind.as_str()), Some("launcher"));
    }

    /// A scratch folder, removed when the test ends.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_layout_from_before_workspaces_is_the_default_workspace() {
        // A version 1 layout file, as a build without workspaces wrote it.
        let root = std::env::temp_dir().join(format!("notolibra-spaces-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = Scratch(root);
        let vault = dir.path().join("Notes");
        std::fs::create_dir_all(&vault).unwrap();
        let mut layout = new_workspace_layout(1000., 700.);
        for pane in layout.panels.values_mut() {
            pane.state.insert("marker".into(), serde_json::json!(1));
        }
        let mut old = store::LayoutStore::new(dir.path(), &vault);
        old.save(&layout, None, &HashMap::new(), None, None);
        store::flush();
        let before = std::fs::read(old.file()).unwrap();
        // The new build: no list yet, so Default alone, active, reading that file.
        let mut list = store::WorkspaceListStore::new(dir.path(), &vault);
        let model = list.load();
        assert_eq!(model, Workspaces::default());
        let mut default = store::LayoutStore::for_workspace(dir.path(), &vault, &model.active);
        assert_eq!(default.file(), old.file(), "Default keeps the vault's own layout file");
        let saved = default.load();
        assert_eq!(saved.layout.as_ref().map(|l| l.panels.len()), Some(2));
        assert!(
            saved.layout.unwrap().panels.values().all(|p| p.state.get("marker") == Some(&serde_json::json!(1))),
            "nothing in it is lost"
        );
        // Another workspace and the list go to files of their own.
        let mut model = model;
        model.create("abc12345", "Research", "📚", None);
        list.save(&model);
        let mut research = store::LayoutStore::for_workspace(dir.path(), &vault, "abc12345");
        research.save(&new_workspace_layout(1000., 700.), None, &HashMap::new(), None, None);
        store::flush();
        assert_ne!(research.file(), old.file());
        assert_eq!(std::fs::read(old.file()).unwrap(), before, "Default's file is untouched");
        let mut reread = store::WorkspaceListStore::new(dir.path(), &vault);
        assert_eq!(reread.load(), model, "the list round-trips");
        // Deleting a workspace removes its file only.
        research.remove();
        store::flush();
        assert!(!research.file().exists());
        assert!(old.file().exists());
    }
}
