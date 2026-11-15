//! The pane workspace: tabs, groups, nested splits, docking, resizing,
//! maximize and restoration, as the Electron app's `PaneWorkspace`
//! (`src/workspace/docking.ts`) and `PaneHost.tsx` provide them
//! (docs/pane-system.md).
//!
//! The model is `pane_layout`, gpui-free: a [`Layout`] of pane descriptors
//! (kind, resource, view state, stable id), groups with tabs, and a nested
//! split tree with sizes. Every change is planned there (split, move, merge,
//! close, swap, step, edge, resize) and applied here by replacing the layout;
//! the same plan drives a drag's preview and its drop.
//!
//! Pane contents are opaque entities kept in [`PaneContent`], keyed by pane
//! id: moving or rearranging a pane moves its entity, never recreates it, so
//! an editor keeps its selection, history and scroll and a page stays loaded.
//! A pane's content is created the first time its tab shows. The workspace
//! hears from contents only what its tabs show (title, unsaved state, the
//! open file) and never re-renders on their content changes; each content is
//! its own view (see README, "Scrolling hitches").
//!
//! Rendering, motion and input are in [`render`], [`motion`], [`drag`] and
//! [`menus`]; persistence in [`store`].

// The Artboard and Library applets from the launcher.
pub mod address_bar;
mod applet_host;
pub mod audio_host;
mod browsing_host;
mod chat_context;
mod chat_host;
mod closed_tabs;
mod code_host;
mod design_host;
mod drag;
mod epub_host;
mod feeds_host;
pub mod floats;
mod launcher_host;
pub mod launcher_popup;
pub mod layout_editor;
mod lifecycle;
mod look_panel;
mod menus;
pub mod pane_layers;
pub use app_core::motion;
mod notes;
mod organize_host;
mod pane_keys;
mod pdf_host;
mod render;
pub mod ribbon;
pub mod score_host;
mod spaces;
mod store;
mod switching;
mod terminal_host;
mod toggles;
mod tool_access;
mod tools_host;
mod tutor_host;
mod vault;
mod vim_host;
pub mod zen;

pub use chat_context::{CurrentTab, apply_tutor_mode};
pub use launcher_host::Done as CreationDone;
#[cfg(target_os = "macos")]
pub use launcher_host::check as launcher_check;
pub use lifecycle::AGENT_PAGE_EXPIRY;
pub use notes::LinkOptions;
pub use render::{HEADER_HEIGHT, RIBBON, TRAFFIC_LIGHTS};
pub use spaces::{SpacesImported, install_fallback as install_workspace_keys};
pub use tool_access::{TabContents, TabInfo, TerminalTab, WebTab};
pub use zen::ToggleZenMode;

pub use crate::host::KeepOpen;
pub use crate::host::perf;

/// The workspace as applets reach it (`crate::host`): registered per window
/// by the workspace's render.
pub struct WorkspaceHandle(pub WeakEntity<PaneWorkspace>);

impl crate::host::WorkspaceHost for WorkspaceHandle {
    fn entity(&self) -> AnyWeakEntity {
        self.0.clone().into()
    }
    fn vault(&self, cx: &App) -> PathBuf {
        self.0.upgrade().map(|w| w.read(cx).vault().to_path_buf()).unwrap_or_default()
    }
    fn active_pane(&self, cx: &App) -> Option<String> {
        self.0.upgrade()?.read(cx).active_pane()
    }
    fn focus_active_pane(&self, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |w, cx| w.focus_active_pane(window, cx));
    }
    fn open_note(
        &self,
        path: &Path,
        from: Option<&str>,
        options: LinkOptions,
        offset: Option<usize>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<String> {
        self.0.update(cx, |w, cx| w.open_note(path, from, options, offset, false, window, cx)).ok().flatten()
    }
    fn reveal_code(&self, pane: &str, line: usize, character: usize, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |w, cx| w.reveal_code(pane, line, character, window, cx));
    }
    fn shows_chat(&self, chat: &str, cx: &App) -> bool {
        self.0.upgrade().is_some_and(|w| w.read(cx).shows_chat(chat, cx))
    }
}

impl crate::chat::workspace_api::ChatWorkspace for WorkspaceHandle {
    fn host(&self) -> crate::host::Host {
        crate::host::Host::new(WorkspaceHandle(self.0.clone()))
    }
    fn mention_sources(&self, cx: &App) -> crate::chat::workspace_api::MentionSources {
        self.0.upgrade().map(|w| w.read(cx).chat_mention_sources(cx)).unwrap_or_default()
    }
    fn book_place(&self, path: &str, cx: &App) -> Option<(String, epub_engine::book::SpreadInfo)> {
        self.0.upgrade()?.read(cx).book_place(path, cx)
    }
    fn read_web_page(&self, tab: &str, url: &str, cx: &App) -> Task<Result<crate::web_views::PageText, String>> {
        match self.0.upgrade() {
            Some(w) => w.read(cx).read_web_page(tab, url, cx),
            None => Task::ready(Err("The window closed.".into())),
        }
    }
    fn capture_chat_records(&self, records: Vec<chat_model::ContextRecord>, cx: &App) -> Vec<chat_model::ContextRecord> {
        match self.0.upgrade() {
            Some(w) => w.read(cx).capture_chat_records(records, cx),
            None => records,
        }
    }
    fn chat_workspace_state(&self, cx: &App) -> String {
        self.0.upgrade().map(|w| w.read(cx).chat_workspace_state(cx)).unwrap_or_default()
    }
}

/// The workspace as chat panes see it (`crate::chat::workspace_api`).
pub fn chat_workspace(workspace: WeakEntity<PaneWorkspace>) -> crate::chat::workspace_api::Workspace {
    std::rc::Rc::new(WorkspaceHandle(workspace))
}

/// The app's own `PaneWorkspace` behind a registered host.
pub fn of(host: &crate::host::Host) -> Option<Entity<PaneWorkspace>> {
    host.entity().upgrade()?.downcast::<PaneWorkspace>().ok()
}

/// The workspace (and its window) showing `chat`, else the active window's,
/// else the first (`crate::host::for_chat`): where the app tools read tabs
/// and open things.
pub fn for_chat(chat: Option<&str>, cx: &App) -> Option<(Entity<PaneWorkspace>, AnyWindowHandle)> {
    let (host, window) = crate::host::for_chat(chat, cx)?;
    Some((of(&host)?, window))
}

/// The workspace that rendered last (`crate::host::current`).
pub fn current() -> Option<Entity<PaneWorkspace>> {
    of(&crate::host::current()?)
}

pub mod audio_check;
#[cfg(target_os = "macos")]
pub mod check;
#[cfg(target_os = "macos")]
pub mod vault_check;

use crate::browser_pane::{BrowserPane, BrowserPaneEvent};
use crate::explorer::{Explorer, ExplorerEvent};
use crate::note_pane::{NotePane, NotePaneEvent};
use gpui_kit::*;
use pane_layout::geometry::{self, Bounds as LayoutBounds, Edge, Position};
use pane_layout::layout::{Grid, GridNode, Group, Layout, NodeData, Orientation, PaneDescriptor};
use pane_layout::recency::TabRecency;
use pane_layout::sizing::{align_sizing, initial_sizing, project, project_sizing, reconcile_sizing};
use pane_layout::{DockPlan, Drag, Placement};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

actions!(
    pane_workspace,
    [SplitRight, SplitDown, ToggleMaximize, ToggleFloat, FocusNextGroup, FocusPreviousGroup, CloseTab, NewTab, ReopenClosedTab]
);

const CONTEXT: &str = "PaneWorkspace";

/// A pane's mounted view.
pub enum PaneContent {
    Note(Entity<NotePane>),
    Browser(Entity<BrowserPane>),
    Files(Entity<Explorer>),
    /// A new tab's Applets launcher (`crate::launcher`, `launcher_host`).
    Launcher(Entity<crate::launcher::LauncherPane>),
    /// A book (`crate::epub`, `epub_host`).
    Epub(Entity<crate::epub::EpubPane>),
    /// The Books library.
    Books(Entity<crate::epub::BooksPane>),
    /// A PDF (`crate::pdf`, `pdf_host`).
    Pdf(Entity<crate::pdf::PdfPane>),
    /// A code file or the Code start page (`crate::code`, `code_host`).
    Code(Entity<crate::code::CodePane>),
    /// A terminal (`crate::terminal`, `terminal_host`).
    Terminal(Entity<crate::terminal::TerminalPane>),
    /// A navigation tool: Search, Bookmarks, Recent files, Recent notes,
    /// References, Outline or Calendar (`crate::tools`, `tools_host`).
    Tool(crate::tools::ToolView),
    /// Tasks, Schedule, Pomodoro or Timer (`crate::organize`, `organize_host`).
    Organize(crate::organize::OrganizeView),
    /// The Feeds applet (`crate::feeds`, `feeds_host`).
    Feeds(Entity<crate::feeds::FeedsPane>),
    /// The Piano applet (`crate::piano`, `feeds_host`).
    Piano(Entity<crate::piano::PianoPane>),
    /// A score or the Score start page (`applet_score`, `score_host`).
    Score(Entity<applet_score::ScorePane>),
    /// The Learn applet (`crate::learn`).
    Learn(Entity<crate::learn::LearnPane>),
    /// The Design system applet: the component gallery (`ui::gallery`, `design_host`).
    Design(Entity<ui::gallery::Gallery>),
    /// The Agent tools applet: the app tools' developer screen (`crate::app_tools::screen`, `design_host`).
    AgentTools(Entity<crate::app_tools::screen::AgentToolsPane>),
    /// The Chat applet (`crate::chat`, `chat_host`).
    Chat(Entity<crate::chat::ChatPane>),
    /// The Tutor applet: a lesson's chats (`crate::learn::tutor_pane`, `tutor_host`).
    Tutor(Entity<crate::learn::TutorPane>),
    /// A note whose file is missing; it keeps its pane and can be retried.
    Missing,
    /// A kind this version can't show; its descriptor is kept as it was.
    Unavailable,
}

impl PaneContent {
    /// The view's entity, for a content that has one.
    pub fn entity_id(&self) -> Option<EntityId> {
        Some(match self {
            PaneContent::Note(v) => v.entity_id(),
            PaneContent::Browser(v) => v.entity_id(),
            PaneContent::Files(v) => v.entity_id(),
            PaneContent::Launcher(v) => v.entity_id(),
            PaneContent::Epub(v) => v.entity_id(),
            PaneContent::Books(v) => v.entity_id(),
            PaneContent::Pdf(v) => v.entity_id(),
            PaneContent::Code(v) => v.entity_id(),
            PaneContent::Terminal(v) => v.entity_id(),
            PaneContent::Tool(v) => v.view().entity_id(),
            PaneContent::Organize(v) => v.view().entity_id(),
            PaneContent::Feeds(v) => v.entity_id(),
            PaneContent::Piano(v) => v.entity_id(),
            PaneContent::Score(v) => v.entity_id(),
            PaneContent::Learn(v) => v.entity_id(),
            PaneContent::Design(v) => v.entity_id(),
            PaneContent::AgentTools(v) => v.entity_id(),
            PaneContent::Chat(v) => v.entity_id(),
            PaneContent::Tutor(v) => v.entity_id(),
            PaneContent::Missing | PaneContent::Unavailable => return None,
        })
    }
}

/// What a tab shows of its pane.
#[derive(Clone, Default, PartialEq)]
pub struct TabTitle {
    pub title: SharedString,
    pub dirty: bool,
    /// A web page's favicon, drawn in place of the globe.
    pub favicon: Option<std::sync::Arc<gpui_kit::Image>>,
}

/// A tab's title before its view gives one (`PaneDescriptor::title`): a page
/// that never saved its title takes the one history keeps, so an unloaded tab
/// isn't named by its address.
fn descriptor_title(pane: &PaneDescriptor) -> String {
    let saved = pane.state.get("title").and_then(serde_json::Value::as_str).is_some_and(|t| !t.is_empty());
    if pane.kind == "browser"
        && !saved
        && let Some(title) = pane.resource.as_deref().filter(|r| !r.is_empty()).and_then(crate::browsing::stored_page_title)
    {
        return title;
    }
    pane.title()
}

/// What the workspace tells its host.
pub enum WorkspaceEvent {
    /// The active document changed (for the window title).
    ActiveChanged,
}

impl EventEmitter<WorkspaceEvent> for PaneWorkspace {}

pub struct PaneWorkspace {
    vault: PathBuf,
    /// Where each vault's layout is saved, for the next vault opened.
    layout_dir: PathBuf,
    /// The folder a check chose in place of the Open vault panel.
    vault_choice: Option<PathBuf>,
    store: store::LayoutStore,
    /// The displayed layout, in pixels at the workspace's size.
    layout: Layout,
    /// Durable sizes (`pane_layout::sizing`), and the layout they last
    /// matched.
    intent: Option<Layout>,
    measured: Option<Layout>,
    contents: HashMap<String, PaneContent>,
    subscriptions: HashMap<String, Vec<Subscription>>,
    /// The window's dialogs opening and closing.
    pub(super) dialogs: Option<Subscription>,
    titles: HashMap<String, TabTitle>,
    recency: TabRecency,
    /// Tabs closed this session, newest last (`closed_tabs`).
    closed_tabs: Vec<closed_tabs::ClosedTab>,
    /// The group shown over the whole workspace. Temporary: not saved.
    maximized: Option<String>,
    /// The group whose header drawer (`floats`) is open, and whether it
    /// lists Show or hide pane's targets (a right-click on that button).
    drawer_open: Option<String>,
    drawer_choosing: bool,
    /// The tiled group last active: where a floating pane docks when
    /// nothing it remembers is left.
    last_tiled_group: Option<String>,
    /// Where each floating pane or floated tab was last, so floating it
    /// again puts it there. This session only.
    float_memory: HashMap<String, LayoutBounds>,
    /// The layer each group's view was drawn on last frame (`pane_layers`):
    /// a view moved to another is drawn afresh there, as a cached view
    /// replays its last drawing where it was.
    layer_keys: HashMap<String, String>,
    /// Browser panes told their pane is translucent (`BrowserPane::set_translucent`).
    translucent_browsers: HashSet<String>,
    /// Pane settings, while open (`look_panel`). Temporary: not saved.
    look_panel: Option<look_panel::LookPanel>,
    /// The panes' composition surfaces (`pane_layers`).
    pane_layers: pane_layers::PaneLayers,
    /// New group → the group whose space it was split from, so closing it
    /// returns the space there.
    split_origins: HashMap<String, String>,
    /// The most recently active group holding documents.
    last_note_group: Option<String>,
    focused_note: Option<String>,
    /// The web tab the developer screen's browser tools opened last
    /// (`open_web_for_chat` without a chat): their default tab.
    tools_tab: Option<String>,
    default_url: String,
    focus_handle: FocusHandle,
    motion: render::Motion,
    drag: drag::DragState,
    /// A message shown at the workspace's foot for a few seconds.
    status: Option<(SharedString, Instant)>,
    /// Browser panes drawn last frame, so one no longer drawn hides its page.
    shown_browsers: HashSet<String>,
    /// Browser panes frozen while their panes move (`BrowserPane::freeze`).
    frozen_browsers: HashSet<String>,
    /// The tab under the pointer: its close button shows and its title
    /// retreats from it (`render_tab`).
    hovered_tab: Option<String>,
    restoring: bool,
    /// Back and forward per group (`navigation.ts`); `navigating` while a
    /// change shouldn't count as a visit.
    navigation: pane_layout::navigation::PaneNavigation,
    navigating: bool,
    /// The draft last shared between a note's views, by resource.
    drafts: HashMap<String, notes::SharedDraft>,
    /// Per note pane: whether another mounted view shares its draft.
    shared: HashMap<String, std::rc::Rc<std::cell::Cell<bool>>>,
    /// Every note tab's path, for ranking suggestions (`completionRanking`).
    open_notes: crate::note_pane::OpenNotes,
    /// Mention offsets to show once a pane has its view.
    pending_offsets: HashMap<String, usize>,
    /// Link fragments and viewports to show, and each note pane's fragment.
    note_locations: notes::NoteLocations,
    toggles: toggles::ToggleTargets,
    /// The ribbon's view (`ribbon`), made when first drawn.
    ribbon: Option<Entity<ribbon::Ribbon>>,
    /// When tabs' views are built and let go (`lifecycle`).
    lifecycle: lifecycle::Lifecycle,
    /// The active pane over the whole window (`zen`). Temporary: not saved.
    zen: zen::Zen,
    /// The vault's workspaces: the list, and the hidden ones' panes
    /// (`spaces`; the fields above are the shown workspace's).
    spaces: spaces::Spaces,
    /// Edit layout's tiles (`layout_editor`), while open. Temporary: not saved.
    layout_editor: Option<layout_editor::LayoutEditor>,
    _intercept: Subscription,
}

impl PaneWorkspace {
    /// `layout_dir` holds the saved layouts (see [`store`]).
    pub fn new(vault: PathBuf, layout_dir: &Path, default_url: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        floats::load_drawer(cx);
        // A translucent modal dialog is blurred beneath as a floating pane
        // is (`render`): its panel reports where it is, and the dialogs
        // opening or closing forget what they reported (`observe_dialogs`,
        // once the window's root exists, on the first render).
        let this = cx.entity().downgrade();
        ::ui::on_dialog_frames(window, move |_, cx| {
            let _ = this.update(cx, |_, cx| cx.notify());
        });
        // The app tools find the window's workspace there (`chat::notify::workspace_for`).
        crate::host::register(crate::host::Host::new(WorkspaceHandle(cx.entity().downgrade())), window.window_handle());
        // Tutor mode, as the vault left it (`chat_context`).
        cx.set_global(crate::host::TutorMode(crate::learn::explainer::reading::load_tutor_mode(&vault)));
        // The audio model reads and saves pane volumes here (`audio_host`).
        crate::audio::add_host(&cx.entity(), cx);
        // A chat set to resume when a usage limit resets starts its vault's chats now.
        crate::chat::limits::wake_scheduled(&vault, cx);
        // A lesson's agents cut off by the app closing resume now.
        crate::learn::agents::wake_closed(&vault, cx);
        // The active workspace's layout (`spaces`; Default's is the vault's
        // layout from before workspaces).
        let mut list = store::WorkspaceListStore::new(layout_dir, &vault);
        let workspaces = list.load();
        let mut store = store::LayoutStore::for_workspace(layout_dir, &vault, &workspaces.active);
        let saved = store.load();
        let size = window.viewport_size();
        let (width, height) = (f64::from(f32::from(size.width)), f64::from(f32::from(size.height)));
        let mut status = None;
        let layout = match saved.layout.clone() {
            Some(layout) if !layout.panels.is_empty() => layout,
            _ => {
                if saved.unreadable {
                    status = Some(("The saved layout could not be restored. The default layout has been opened.".into(), Instant::now()));
                }
                if workspaces.active == pane_layout::workspaces::DEFAULT_ID {
                    default_layout(&vault, &home_url(default_url), width, height)
                } else {
                    spaces::new_workspace_layout(width, height)
                }
            }
        };
        log::info!("workspace: layout {} ({} panes)", store.file().display(), layout.panels.len());
        let intent = saved.intent.filter(|_| saved.layout.is_some()).unwrap_or_else(|| initial_sizing(&layout));
        let mut this = PaneWorkspace {
            vault,
            layout_dir: layout_dir.to_owned(),
            vault_choice: None,
            store,
            layout: layout.clone(),
            intent: None,
            measured: None,
            contents: HashMap::new(),
            subscriptions: HashMap::new(),
            dialogs: None,
            titles: HashMap::new(),
            recency: TabRecency::default(),
            closed_tabs: Vec::new(),
            maximized: None,
            drawer_open: None,
            drawer_choosing: false,
            last_tiled_group: None,
            float_memory: HashMap::new(),
            pane_layers: Default::default(),
            look_panel: None,
            layer_keys: HashMap::new(),
            translucent_browsers: HashSet::new(),
            split_origins: saved.split_origins,
            last_note_group: None,
            focused_note: saved.focused_note,
            tools_tab: None,
            default_url: default_url.to_owned(),
            focus_handle: cx.focus_handle(),
            motion: render::Motion::default(),
            drag: drag::DragState::default(),
            status,
            shown_browsers: HashSet::new(),
            frozen_browsers: HashSet::new(),
            hovered_tab: None,
            restoring: true,
            navigation: Default::default(),
            navigating: false,
            drafts: HashMap::new(),
            shared: HashMap::new(),
            open_notes: Default::default(),
            pending_offsets: HashMap::new(),
            note_locations: Default::default(),
            toggles: saved.toggles,
            ribbon: None,
            lifecycle: Default::default(),
            zen: Default::default(),
            spaces: spaces::Spaces::new(workspaces, list),
            layout_editor: None,
            // Before the focused view's own bindings can take them (an
            // editor indents with ⌘[ and ⌘], and binds Escape): Escape
            // cancels a drag; ⌘[ and ⌘] go back and forward in a note's
            // group, as the Electron app's capturing handler does.
            _intercept: {
                let workspace = cx.entity().downgrade();
                cx.intercept_keystrokes(move |event, window, cx| {
                    let keystroke = &event.keystroke;
                    // Edit layout takes every key but ⌘Q while it is open.
                    let editing = workspace.upgrade().is_some_and(|ws| ws.read(cx).layout_editor.is_some());
                    if editing {
                        if !(keystroke.modifiers.platform && keystroke.key == "q") {
                            let _ = workspace.update(cx, |this, cx| this.editor_key(keystroke, window, cx));
                            cx.stop_propagation();
                        }
                        return;
                    }
                    if keystroke.key == "escape" {
                        let _ = workspace.update(cx, |this, cx| {
                            if this.look_panel.is_some() {
                                this.close_pane_settings(cx);
                                cx.stop_propagation();
                            } else if this.drag.active() {
                                this.cancel_drag(window, cx);
                                cx.stop_propagation();
                            }
                        });
                    } else if (keystroke.key == "[" || keystroke.key == "]")
                        && keystroke.modifiers.platform
                        && !keystroke.modifiers.shift
                        && !keystroke.modifiers.alt
                        && !keystroke.modifiers.control
                    {
                        let _ = workspace.update(cx, |this, cx| {
                            if let Some(id) = this.active_pane()
                                && this.pane(&id).is_some_and(|p| p.kind == "note" || p.kind == "pdf")
                            {
                                cx.stop_propagation();
                                this.navigate(&id, if keystroke.key == "[" { -1 } else { 1 }, window, cx);
                            }
                        });
                    }
                })
            },
        };
        // Display the durable sizes at this window's size.
        let mut intent = intent;
        intent.panels = layout.panels.clone();
        intent.floating = layout.floating.clone();
        intent.opacity = layout.opacity.clone();
        intent.minimized = layout.minimized.clone();
        intent.blur = layout.blur.clone();
        this.layout = project_sizing(&intent, width, height);
        this.clamp_floats();
        this.intent = Some(intent);
        this.measured = Some(this.layout.clone());
        for group in this.layout.groups() {
            if let Some(active) = &group.active_view {
                this.recency.viewed(active);
            }
        }
        this.last_note_group = this.document_group(None);
        this.record_active_visits();
        this.restoring = false;
        // The vault's index, for every view of the vault (`crate::index`).
        crate::index::open(this.vault.clone(), cx);
        this.prepare_contents(window, cx);
        this.start_lifecycle(window, cx);
        this.persist();
        this.prepare_workspaces(cx);
        this
    }

    // Reading the arrangement.

    /// The group a pane is in.
    pub fn group_of_pane(&self, id: &str) -> Option<String> {
        self.layout.group_of(id).map(|g| g.id.clone())
    }

    pub fn pane(&self, id: &str) -> Option<&PaneDescriptor> {
        self.layout.panels.get(id)
    }

    /// The active group: the layout's, else the first visible.
    pub fn active_group(&self) -> Option<String> {
        let groups = self.layout.visible_groups();
        self.layout.active_group.clone().filter(|id| groups.iter().any(|g| &g.id == id)).or_else(|| groups.first().map(|g| g.id.clone()))
    }

    /// Vim mode's focus follows mouse: the pointer went into the pane
    /// showing `view` (a group's hover, or a page's, whose native surface
    /// the group's hover never sees). Not while dragging or while the Vim
    /// layer holds keys (which-key, a prompt).
    pub(super) fn focus_on_hover(&mut self, view: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !crate::vim_mode::enabled(cx)
            || self.drag.active()
            || crate::vim_layer::holds_keys(window, cx)
            || crate::vim_mode::modal_open(window, cx)
        {
            return;
        }
        if self.active_pane().as_deref() != Some(view) {
            self.activate(view, true, window, cx);
        }
    }

    /// Keyboard focus back into the active pane (a key in Vim mode found
    /// nothing focused: a closed dialog left focus on its own field).
    pub fn focus_active_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.active_pane() {
            self.focus_pane(&id, window, cx);
        }
    }

    /// How many groups show, for checks.
    pub fn visible_group_count(&self) -> usize {
        self.layout.visible_groups().len()
    }

    /// The active tab of the active group.
    pub fn active_pane(&self) -> Option<String> {
        self.layout.group(&self.active_group()?)?.active_view.clone()
    }

    /// The first note pane's view, for verification runs.
    pub fn first_note(&self) -> Option<Entity<NotePane>> {
        self.ordered_panes().into_iter().find_map(|id| match self.contents.get(&id) {
            Some(PaneContent::Note(note)) => Some(note.clone()),
            _ => None,
        })
    }

    /// The first browser pane's view, for verification runs.
    pub fn first_browser(&self) -> Option<Entity<BrowserPane>> {
        self.ordered_panes().into_iter().find_map(|id| match self.contents.get(&id) {
            Some(PaneContent::Browser(browser)) => Some(browser.clone()),
            _ => None,
        })
    }

    /// The first Files pane's view, for verification runs.
    pub fn first_files(&self) -> Option<Entity<Explorer>> {
        self.ordered_panes().into_iter().find_map(|id| match self.contents.get(&id) {
            Some(PaneContent::Files(explorer)) => Some(explorer.clone()),
            _ => None,
        })
    }

    /// Every pane id in tree and tab order.
    pub fn ordered_panes(&self) -> Vec<String> {
        self.layout.groups().iter().flat_map(|g| g.views.iter().cloned()).collect()
    }

    /// [`Self::ordered_panes`], then the minimized tabs (oldest first): every
    /// tab the app tools can name.
    pub fn all_panes(&self) -> Vec<String> {
        let mut panes = self.ordered_panes();
        panes.extend(self.layout.minimized.iter().flat_map(|m| m.group.views.iter().cloned()));
        panes
    }

    pub fn title(&self, id: &str) -> TabTitle {
        self.titles.get(id).cloned().unwrap_or_else(|| TabTitle {
            title: self.pane(id).map(descriptor_title).unwrap_or_default().into(),
            dirty: false,
            favicon: None,
        })
    }

    /// The title a group shows: its active tab's.
    pub fn group_title(&self, group: &str) -> String {
        self.layout
            .group(group)
            .and_then(|g| g.active_view.as_deref())
            .map(|id| self.title(id).title.to_string())
            .unwrap_or_else(|| "pane".into())
    }

    /// A tab's drawn left edge in the workspace and its width.
    fn motion_tab(&self, pane: &str) -> Option<(f32, f32)> {
        self.motion.tab_rect(pane)
    }

    fn area(&self) -> LayoutBounds {
        LayoutBounds::new(0., 0., self.layout.grid.width, self.layout.grid.height)
    }

    // Contents.

    /// Creates the views of tabs about to show: each visible group's active
    /// tab.
    fn prepare_contents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A hidden workspace swapped in for bookkeeping shows nothing (`spaces`).
        if self.spaces.hidden {
            return;
        }
        let wanted: Vec<String> = self.layout.visible_groups().iter().filter_map(|g| g.active_view.clone()).collect();
        self.mark_seen();
        for id in wanted {
            // A tab switched to waits a frame (`lifecycle`).
            if !self.contents.contains_key(&id) && !self.waits_to_mount(&id) {
                self.mount(&id, window, cx);
            }
        }
    }

    fn mount(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.layout.panels.get(id).cloned() else { return };
        let started = Instant::now();
        let mut subscriptions = Vec::new();
        let content = match pane.kind.as_str() {
            "note" => {
                let path = self.vault.join(pane.resource.as_deref().unwrap_or_default());
                if !path.is_file() {
                    PaneContent::Missing
                } else {
                    let vault = self.vault.clone();
                    let note = cx.new(|cx| NotePane::new_at(vault, Some(path), window, cx));
                    let open_notes = self.open_notes.clone();
                    note.update(cx, |note, cx| note.set_open_notes(open_notes, cx));
                    let pane_id = id.to_owned();
                    subscriptions.push(cx.subscribe_in(&note, window, move |this, _, event: &NotePaneEvent, window, cx| match event {
                        NotePaneEvent::OpenUrl(url) => this.open_url(url, Some(&pane_id), window, cx),
                        NotePaneEvent::OpenNote { path, offset, fragment, options } => {
                            let target = match (offset, fragment) {
                                (Some(offset), _) => Some(notes::NoteTarget::Offset(*offset)),
                                (None, Some(fragment)) => Some(notes::NoteTarget::Fragment(fragment.clone())),
                                (None, None) => None,
                            };
                            this.open_note_at(path, Some(&pane_id), *options, target, false, window, cx);
                        }
                        NotePaneEvent::Navigate(direction) => this.navigate(&pane_id, *direction, window, cx),
                        NotePaneEvent::Follow { destination, options } => {
                            this.follow_destination(destination.clone(), Some(&pane_id), *options, window, cx);
                        }
                        NotePaneEvent::Reveal(path) => this.reveal_in_files(path, window, cx),
                        NotePaneEvent::LinkAction { from, target, action } => {
                            this.link_action(from, target, *action, Some(&pane_id), window, cx)
                        }
                        NotePaneEvent::Trashed(path) => {
                            let change = crate::explorer::FilesChange { moved: Vec::new(), removed: vec![path.clone()], external: false };
                            this.files_changed(&change, window, cx);
                        }
                        NotePaneEvent::Renamed { from, to } => {
                            let change = crate::explorer::FilesChange {
                                moved: vec![(from.clone(), to.clone())],
                                removed: Vec::new(),
                                external: false,
                            };
                            this.files_changed(&change, window, cx);
                        }
                    }));
                    // Only what the tab shows: the title, the unsaved dot and
                    // the open file. Notes notify on every edit; this checks
                    // cheaply and redraws only on a change.
                    let pane_id = id.to_owned();
                    // Observed from the app, not the workspace: updating the
                    // workspace on every notify would count as a change to it
                    // and build it again with each keystroke and scroll.
                    let shared = std::rc::Rc::new(std::cell::Cell::new(false));
                    self.shared.insert(id.to_owned(), shared.clone());
                    let last: std::rc::Rc<std::cell::RefCell<Option<(SharedString, Option<PathBuf>)>>> = Default::default();
                    let workspace = cx.entity().downgrade();
                    subscriptions.push(App::observe(cx, &note, move |note, cx| {
                        let shown = {
                            let note = note.read(cx);
                            (note.title(cx), note.open_path())
                        };
                        let changed = last.borrow().as_ref() != Some(&shown);
                        if changed {
                            *last.borrow_mut() = Some(shown);
                        }
                        if changed || shared.get() {
                            let _ = workspace.update(cx, |this, cx| {
                                if changed {
                                    this.refresh_title(&pane_id, cx);
                                }
                                if shared.get() {
                                    this.sync_drafts(&pane_id, cx);
                                }
                            });
                        }
                    }));
                    PaneContent::Note(note)
                }
            }
            "browser" => {
                let url = pane.resource.clone().unwrap_or_else(|| self.home_url());
                let browser = cx.new(|cx| BrowserPane::new(&url, window, cx));
                // Which chat may act in it (`app_tools::tab_control`).
                subscriptions.push(self.watch_tab_control(&browser, &pane.state, cx));
                let pane_id = id.to_owned();
                subscriptions.push(cx.subscribe_in(
                    &browser,
                    window,
                    move |this, browser, event: &BrowserPaneEvent, window, cx| match event {
                        BrowserPaneEvent::TitleChanged => this.refresh_title(&pane_id, cx),
                        BrowserPaneEvent::OpenTab(opened) => this.open_opened_tab(&pane_id, opened, window, cx),
                        // A press on the page makes its group active, as a press
                        // anywhere else in a group does (`render_group`).
                        BrowserPaneEvent::Pressed => {
                            if this.active_pane().as_deref() != Some(pane_id.as_str()) {
                                this.activate(&pane_id, false, window, cx);
                            }
                        }
                        BrowserPaneEvent::PointerEntered => this.focus_on_hover(&pane_id, window, cx),
                        // A web PDF's Save to vault: a copy in the attachment folder.
                        BrowserPaneEvent::SaveToVault { file, name } => {
                            let message = match crate::browser_pane::save_to_vault(&this.vault, file, name) {
                                Ok(relative) => format!("Saved to the vault as {relative}"),
                                Err(error) => format!("Couldn’t save it to the vault: {error}"),
                            };
                            browser.update(cx, |browser, cx| browser.pdf_feedback(&message, cx));
                        }
                        BrowserPaneEvent::PageSaved(path) => {
                            let shown = path.trim_end_matches(".md");
                            this.show_status(format!("Saved to {shown}"), cx);
                        }
                        // A saved page's note, in a tab beside the page.
                        BrowserPaneEvent::OpenNote(path) => {
                            let path = this.vault.join(path);
                            this.open_note(
                                &path,
                                Some(&pane_id),
                                LinkOptions { keep: true, ..LinkOptions::default() },
                                None,
                                false,
                                window,
                                cx,
                            );
                        }
                        BrowserPaneEvent::Status(message) => this.show_status(message.clone(), cx),
                        BrowserPaneEvent::Explainer(request) => this.explainer_request(&pane_id, request, window, cx),
                        BrowserPaneEvent::MarkedArea(area) => this.add_marked_area_to_chat(&pane_id, area.clone(), window, cx),
                        // The header's Vim badge follows the page's mode.
                        BrowserPaneEvent::VimMode => cx.notify(),
                    },
                ));
                PaneContent::Browser(browser)
            }
            "files" => {
                let vault = self.vault.clone();
                let explorer = cx.new(|cx| Explorer::new(vault, window, cx));
                let workspace = cx.entity().downgrade();
                explorer.update(cx, |explorer, _| {
                    // Pending edits are saved before every file operation.
                    explorer.set_flush(move |_, cx| workspace.update(cx, |this, cx| this.flush_notes(cx)).unwrap_or(Ok(())));
                });
                subscriptions.push(cx.subscribe_in(&explorer, window, |this, _, event: &ExplorerEvent, window, cx| match event {
                    ExplorerEvent::Open { path, keep, background } => {
                        let options = LinkOptions { keep: *keep, background: *background, ..LinkOptions::default() };
                        this.open_note(path, None, options, None, false, window, cx);
                    }
                    // `v` and `o`: a kept tab, opened behind, then moved to
                    // a new split beside its group (or below it).
                    // Already alone in its group (shown there before): a
                    // second view of it in the split, as Vim's `:split`.
                    ExplorerEvent::OpenSplit { path, down } => {
                        let options = LinkOptions { keep: true, background: true, ..LinkOptions::default() };
                        let groups = this.layout.visible_groups().len();
                        if let Some(id) = this.open_note(path, None, options, None, false, window, cx) {
                            let edge = if *down { Edge::Bottom } else { Edge::Right };
                            if this.layout.visible_groups().len() > groups {
                                // It opened in a new group beside the tools already.
                                this.focus_pane(&id, window, cx);
                            } else {
                                let alone = this.layout.group_of(&id).is_none_or(|g| g.views.len() <= 1);
                                this.split(&id, edge, alone, window, cx);
                            }
                        }
                    }
                    ExplorerEvent::FilesChanged(change) => this.files_changed(change, window, cx),
                    // Search in folder (`onViewChange('search', { scope, query: '' })`).
                    ExplorerEvent::SearchFolder(scope) => {
                        let mut state = serde_json::Map::new();
                        state.insert("scope".into(), serde_json::Value::String(scope.clone()));
                        state.insert("query".into(), serde_json::Value::String(String::new()));
                        this.open_tool("search", state, None, window, cx);
                    }
                }));
                let active = self.active_file_path(cx);
                explorer.update(cx, |explorer, cx| explorer.set_active(active.as_deref(), cx));
                subscriptions.push(launcher_host::watch_busy(&explorer, cx));
                PaneContent::Files(explorer)
            }
            "launcher" => {
                let (content, launcher) = self.mount_launcher(id, window, cx);
                subscriptions.extend(launcher);
                content
            }
            "epub" => {
                let (content, reader) = self.mount_epub(id, window, cx);
                subscriptions.extend(reader);
                content
            }
            "ebooks" => {
                let (content, books) = self.mount_books(id, window, cx);
                subscriptions.extend(books);
                content
            }
            "pdf" => {
                let (content, pdf) = self.mount_pdf(id, window, cx);
                subscriptions.extend(pdf);
                content
            }
            "code" => {
                let (content, code) = self.mount_code(id, window, cx);
                subscriptions.extend(code);
                content
            }
            "score" => {
                let (content, score) = self.mount_score(id, window, cx);
                subscriptions.extend(score);
                content
            }
            "terminal" => {
                let (content, terminal) = self.mount_terminal(id, window, cx);
                subscriptions.extend(terminal);
                content
            }
            kind if crate::organize::is_kind(kind) => {
                let (content, organize) = self.mount_organize(id, window, cx);
                subscriptions.extend(organize);
                content
            }
            "feeds" => {
                let (content, feeds) = self.mount_feeds(id, window, cx);
                subscriptions.extend(feeds);
                content
            }
            "piano" => {
                let (content, piano) = self.mount_piano(id, window, cx);
                subscriptions.extend(piano);
                content
            }
            "learn" => {
                let (content, learn) = self.mount_learn(id, window, cx);
                subscriptions.extend(learn);
                content
            }
            "design-system" => self.mount_design(window, cx),
            "agent-tools" => PaneContent::AgentTools(cx.new(|cx| crate::app_tools::screen::AgentToolsPane::new(window, cx))),
            "chat" => {
                let (content, chat) = self.mount_chat(id, window, cx);
                subscriptions.extend(chat);
                content
            }
            "tutor" => {
                let (content, tutor) = self.mount_tutor(id, window, cx);
                subscriptions.extend(tutor);
                content
            }
            kind if crate::tools::is_tool(kind) => {
                let (content, tool) = self.mount_tool(id, window, cx);
                subscriptions.extend(tool);
                content
            }
            _ => PaneContent::Unavailable,
        };
        let note = matches!(content, PaneContent::Note(_));
        self.contents.insert(id.to_owned(), content);
        self.subscriptions.insert(id.to_owned(), subscriptions);
        if note {
            self.adopt_sibling_draft(id, cx);
            self.apply_offset(id, window, cx);
            self.update_shared();
        }
        self.refresh_title(id, cx);
        // A tab switched to mounts a frame later (`lifecycle`), after the
        // switch told Files which note is current: tell it again now that
        // the view holds its note. (Files only: the tools' sync records a
        // visit, which a mount isn't.)
        if note {
            self.sync_files_views(cx);
        }
        self.restore_after_mount(id, cx);
        log::debug!(
            "workspace: mounted {} {} in {:.1} ms",
            pane.kind,
            pane.resource.as_deref().unwrap_or(""),
            started.elapsed().as_secs_f64() * 1000.
        );
    }

    /// Takes a pane's title, unsaved state and open file from its view.
    fn refresh_title(&mut self, id: &str, cx: &mut Context<Self>) {
        log::trace!("workspace: refresh title {id}");
        let Some(pane) = self.layout.panels.get(id) else { return };
        let mut title = TabTitle { title: descriptor_title(pane).into(), dirty: false, favicon: None };
        let mut resource = None;
        // A page's own title, saved with its tab for when it's unloaded.
        let mut page_title = None;
        match self.contents.get(id) {
            Some(PaneContent::Note(note)) => {
                let note = note.read(cx);
                let text = note.title(cx);
                // `NotePane::title` marks unsaved edits with a trailing dot.
                match text.strip_suffix(" •") {
                    Some(name) => title = TabTitle { title: name.to_owned().into(), dirty: true, favicon: None },
                    None => title.title = text,
                }
                // A link followed inside the pane opens there: the pane's
                // resource follows it.
                resource =
                    note.open_path().and_then(|path| path.strip_prefix(&self.vault).ok().map(|p| p.to_string_lossy().replace('\\', "/")));
            }
            Some(PaneContent::Browser(browser)) => {
                let browser = browser.read(cx);
                let (url, icon_url, icon) = {
                    let state = browser.page_state();
                    let state = state.lock().unwrap();
                    (state.url.clone(), state.favicon_url.clone(), state.favicon.clone())
                };
                // Until the page names itself the view shows "New tab" or
                // its address: the saved or history title stands in.
                let live = browser.title.clone();
                let named = !live.is_empty() && *live != *url && &*live != "New tab";
                if named {
                    title.title = live.clone();
                    page_title = Some(live.to_string());
                } else if !url.is_empty() && pane.resource.as_deref() != Some(url.as_str()) {
                    title.title = crate::browsing::stored_page_title(&url).unwrap_or_else(|| url.clone()).into();
                } else if pane.resource.is_none() {
                    title.title = live;
                }
                title.favicon = icon.map(|png| crate::browsing::page_icon(&icon_url, &png));
                if !url.is_empty() {
                    resource = Some(url);
                }
            }
            Some(PaneContent::Epub(_) | PaneContent::Books(_)) => {
                if let Some(name) = self.epub_title(id, cx) {
                    title.title = name;
                }
            }
            Some(PaneContent::Code(code)) => title.dirty = code.read(cx).dirty(cx),
            Some(PaneContent::Score(view)) => title.dirty = view.read(cx).dirty(),
            _ => {}
        }
        let mut changed = self.titles.get(id) != Some(&title);
        if let Some(resource) = resource
            && let Some(pane) = self.layout.panels.get_mut(id)
            && pane.resource.as_deref() != Some(resource.as_str())
        {
            let note = pane.kind == "note";
            pane.resource = Some(resource);
            // The saved title was the previous address's.
            if pane.kind == "browser" && page_title.is_none() {
                pane.state.remove("title");
            }
            changed = true;
            if note {
                self.sync_explorers(cx);
            }
            self.persist();
        }
        if let Some(live) = page_title
            && let Some(pane) = self.layout.panels.get_mut(id)
        {
            let saved = pane.state.get("title").and_then(serde_json::Value::as_str).unwrap_or("");
            // An imported tab's "folder › title" keeps its folder.
            if saved != live && !saved.ends_with(&format!(" › {live}")) {
                pane.state.insert("title".into(), serde_json::Value::String(live));
                self.persist();
            }
        }
        if changed {
            self.titles.insert(id.to_owned(), title);
            cx.notify();
        }
    }

    /// The file Files reveals and marks current: of the open files (notes,
    /// drawings and artboards, PDFs, books, code; `PaneDescriptor::is_file`),
    /// the one viewed last, preferring one its group shows (Macklin, October
    /// 21, 2026: "it should let me reveal any file i have open, like pdfs,
    /// epubs, regular notes, etc -- and should be last focused/eligable
    /// window"; it was the note in the last note group, and nothing else).
    fn active_file_path(&self, cx: &App) -> Option<PathBuf> {
        let shown = |id: &str| self.layout.group_of(id).is_some_and(|g| g.active_view.as_deref() == Some(id));
        let id = self.layout.panels.iter().filter(|(_, pane)| pane.is_file()).max_by_key(|(id, _)| (self.recency.rank(id), shown(id)))?.0;
        match self.contents.get(id) {
            Some(PaneContent::Note(note)) => note.read(cx).open_path(),
            _ => self.layout.panels.get(id).and_then(|pane| pane.resource.as_deref()).map(|relative| self.vault.join(relative)),
        }
    }

    /// Tells each Files view which note is current.
    fn sync_explorers(&mut self, cx: &mut Context<Self>) {
        self.sync_files_views(cx);
        self.sync_tools(cx);
    }

    /// Tells each Files view which note is current (cheap when it's the
    /// same: `set_active` returns at once).
    fn sync_files_views(&mut self, cx: &mut Context<Self>) {
        let active = self.active_file_path(cx);
        for content in self.contents.values() {
            if let PaneContent::Files(explorer) = content {
                explorer.update(cx, |explorer, cx| explorer.set_active(active.as_deref(), cx));
            }
        }
    }

    /// Saves every note (and code file) with unsaved edits, before a file
    /// operation.
    fn flush_notes(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        // Hidden workspaces' notes too (`spaces`).
        if !self.spaces.hidden {
            self.flush_hidden_notes(cx)?;
        }
        self.flush_code(cx)?;
        self.flush_scores(cx);
        let notes: Vec<(String, Entity<NotePane>)> = self
            .contents
            .iter()
            .filter_map(|(id, content)| match content {
                PaneContent::Note(note) => Some((id.clone(), note.clone())),
                _ => None,
            })
            .collect();
        for (id, note) in notes {
            note.update(cx, |note, cx| note.flush_for_explorer(cx))?;
            // Other views of the note take the saved state now, not after
            // this update: otherwise the next one would find the file changed
            // under its draft and merge it again for nothing.
            if self.shared.get(&id).is_some_and(|shared| shared.get()) {
                self.sync_drafts(&id, cx);
            }
        }
        Ok(())
    }

    /// Follows files an explorer operation (or another app) moved or removed.
    fn files_changed(&mut self, change: &crate::explorer::FilesChange, window: &mut Window, cx: &mut Context<Self>) {
        self.close_removed_files(change, window, cx);
        let notes: Vec<(String, Entity<NotePane>)> = self
            .contents
            .iter()
            .filter_map(|(id, content)| match content {
                PaneContent::Note(note) => Some((id.clone(), note.clone())),
                _ => None,
            })
            .collect();
        for (id, note) in &notes {
            note.update(cx, |note, cx| note.files_changed(change, window, cx));
            self.refresh_title(id, cx);
        }
        // Bookmark notes moved or trashed in Files (`crate::browsing`).
        crate::browsing::notes::files_changed(&change.moved, &change.removed);
        for (from, to) in &change.moved {
            self.navigation.rename(from, to);
        }
        for gone in &change.removed {
            self.navigation.remove(gone);
        }
        self.tools_files_changed(change, cx);
        // Tabs in hidden workspaces follow too (`spaces`).
        self.hidden_files_changed(change, window, cx);
        // Panes not yet mounted follow too.
        for pane in self.layout.panels.values_mut() {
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
        self.persist();
        cx.notify();
    }

    /// Tabs of files a file operation removed close, as the Electron app's
    /// `fileOperation` closes them; a group left without tabs gets a new
    /// tab's launcher, keeping its place for the next file. (A file removed
    /// by another app keeps its tab and its text: `NotePane::files_changed`.)
    /// Until October 19, 2026 a removed note's view opened the vault's first
    /// note instead, and the tab, and the saved layout, followed it.
    fn close_removed_files(&mut self, change: &crate::explorer::FilesChange, window: &mut Window, cx: &mut Context<Self>) {
        if change.external || change.removed.is_empty() {
            return;
        }
        let closing: Vec<String> = self
            .layout
            .panels
            .iter()
            .filter(|(_, pane)| matches!(pane.kind.as_str(), "note" | "pdf" | "epub" | "code"))
            .filter(|(_, pane)| {
                pane.resource.as_deref().is_some_and(|resource| {
                    let resource = vault_ops::paths::remap_path(resource, &change.moved);
                    change.removed.iter().any(|gone| vault_ops::paths::within(&resource, gone))
                })
            })
            .map(|(id, _)| id.clone())
            .collect();
        if closing.is_empty() {
            return;
        }
        let emptied: Vec<String> = self
            .layout
            .groups()
            .iter()
            .filter(|group| !group.views.is_empty() && group.views.iter().all(|view| closing.contains(view)))
            .map(|group| group.id.clone())
            .collect();
        for group in emptied {
            self.open_launcher_tab(Some(&group), window, cx);
        }
        // The operation saved their drafts first (`flush_for_explorer`).
        for id in closing {
            self.remove(&id, window, cx);
        }
    }

    // Sizing and applying geometry.

    /// `syncSizing`: the durable sizes, carried forward from the layout last
    /// displayed to `layout`.
    fn sync_sizing(&mut self, layout: &Layout) -> Layout {
        let intent = match (&self.intent, &self.measured) {
            (Some(intent), Some(measured)) => reconcile_sizing(intent, measured, layout),
            _ => initial_sizing(layout),
        };
        self.intent = Some(intent.clone());
        self.measured = Some(layout.clone());
        intent
    }

    /// Displays a layout as is (already projected).
    fn render_geometry(&mut self, layout: Layout) {
        let panels = self.layout.panels.clone();
        self.layout = layout;
        // Descriptors are the workspace's own; geometry only moves them.
        for (id, pane) in panels {
            if let Some(existing) = self.layout.panels.get_mut(&id) {
                *existing = pane;
            }
        }
        if let Some(group) = &self.maximized
            && self.layout.group(group).is_none()
        {
            self.maximized = None;
        }
        self.measured = Some(self.layout.clone());
    }

    /// `applyGeometry`: a planned arrangement. Departed active tabs are
    /// replaced by their group's most recently viewed survivor before the
    /// new arrangement shows; the durable sizes take the edit; previews are
    /// normalized and the layout saved.
    /// The layout as it is, for a check to put back after opening and
    /// closing panes ([`Self::restore_layout_for_test`]).
    pub fn layout_for_test(&self) -> Layout {
        self.layout.clone()
    }

    /// Puts back a layout from [`Self::layout_for_test`] (the same panes):
    /// closing a pane gives its room to a neighbour, not back to the group
    /// it was split from.
    pub fn restore_layout_for_test(&mut self, layout: Layout, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_geometry(layout, window, cx);
        cx.notify();
    }

    fn apply_geometry(&mut self, mut next: Layout, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.layout.clone();
        let selected = if self.restoring { Vec::new() } else { self.recency.select_departures(&before, &mut next) };
        let intent = self.sync_sizing(&before);
        let mut intent = reconcile_sizing(&intent, &before, &next);
        intent.panels = next.panels.clone();
        self.intent = Some(intent.clone());
        let panels = next.panels.clone();
        self.render_geometry(project(&intent));
        // `next`'s descriptors win: geometry may have added or removed panes.
        self.layout.panels = panels;
        for id in selected {
            self.recency.viewed(&id);
        }
        self.after_change(window, cx);
    }

    /// Bookkeeping after any change: previews, contents, active document,
    /// persistence.
    fn after_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.normalize_previews();
        self.forget_stale();
        if let Some(group) = self.active_group()
            && self.layout.group(&group).is_some_and(|g| g.views.iter().any(|v| self.is_document(v)))
        {
            self.last_note_group = Some(group);
        }
        self.prepare_contents(window, cx);
        self.update_shared();
        self.sync_explorers(cx);
        self.sync_history(cx);
        self.persist();
        cx.emit(WorkspaceEvent::ActiveChanged);
        cx.notify();
    }

    /// Drops split origins and remembered things of groups that are gone.
    fn forget_stale(&mut self) {
        let groups: HashSet<String> = self.layout.groups().iter().map(|g| g.id.clone()).collect();
        let minimized: HashSet<String> = self.layout.minimized.iter().map(|m| m.group.id.clone()).collect();
        self.layout.opacity.retain(|id, _| groups.contains(id) || minimized.contains(id));
        self.layout.blur.retain(|id, _| groups.contains(id) || minimized.contains(id));
        self.split_origins.retain(|id, origin| groups.contains(id) && groups.contains(origin));
        if self.last_note_group.as_ref().is_some_and(|g| !groups.contains(g)) {
            self.last_note_group = None;
        }
    }

    fn record_split(&mut self, group: Option<String>, origin: Option<&str>) {
        if let (Some(group), Some(origin)) = (group, origin)
            && group != origin
        {
            self.split_origins.insert(group, origin.to_owned());
        }
    }

    /// Each group has at most one preview: older previews are kept.
    fn normalize_previews(&mut self) {
        let keep: Vec<String> = self
            .layout
            .groups()
            .iter()
            .flat_map(|group| {
                let previews: Vec<&String> =
                    group.views.iter().filter(|v| self.layout.panels.get(*v).is_some_and(PaneDescriptor::is_preview)).collect();
                previews.iter().take(previews.len().saturating_sub(1)).map(|v| (*v).clone()).collect::<Vec<_>>()
            })
            .collect();
        for id in keep {
            if let Some(pane) = self.layout.panels.get_mut(&id) {
                pane.keep();
            }
        }
    }

    fn persist(&mut self) {
        // Every layout change persists: the open notes follow it here.
        let open = self.layout.panels.values().filter(|pane| pane.kind == "note").filter_map(|pane| pane.resource.clone());
        *self.open_notes.borrow_mut() = open.collect();
        if self.restoring {
            return;
        }
        // Navigation requests are one-shot events, not preferences.
        let mut layout = self.layout.clone();
        for pane in layout.panels.values_mut() {
            pane.state.remove("location");
            pane.state.remove("outlineLocation");
        }
        let toggles = self.toggles.configured.then(|| (self.toggle_target(toggles::Slot::Left), self.toggle_target(toggles::Slot::Right)));
        self.store.save(&layout, self.intent.as_ref(), &self.split_origins, self.focused_note.as_deref(), toggles);
    }

    /// Fits the layout to a new workspace size: the durable sizes projected
    /// there. A window resize is not an edit to them.
    fn fit(&mut self, width: f64, height: f64) {
        if (self.layout.grid.width - width).abs() < 0.5 && (self.layout.grid.height - height).abs() < 0.5 {
            return;
        }
        let intent = self.sync_sizing(&self.layout.clone());
        let panels = self.layout.panels.clone();
        let mut next = project_sizing(&intent, width, height);
        next.panels = panels;
        self.layout = next;
        self.clamp_floats();
        self.measured = Some(self.layout.clone());
    }

    fn is_document(&self, id: &str) -> bool {
        self.layout.panels.get(id).is_some_and(PaneDescriptor::is_document)
    }

    /// `targetGroup`: where documents open. The origin's group when it holds
    /// a document, else the most recently active document group, else any.
    fn document_group(&self, from: Option<&str>) -> Option<String> {
        let origin = from.map(str::to_owned).or_else(|| self.active_pane());
        if let Some(origin) = origin
            && self.is_document(&origin)
        {
            return self.layout.group_of(&origin).map(|g| g.id.clone());
        }
        let holds_documents = |group: &Group| group.views.iter().any(|v| self.is_document(v));
        let groups = self.layout.visible_groups();
        groups
            .iter()
            .find(|g| Some(&g.id) == self.last_note_group.as_ref() && holds_documents(g))
            .or_else(|| groups.iter().find(|g| holds_documents(g)))
            .map(|g| g.id.clone())
    }

    // Operations.

    pub fn activate(&mut self, id: &str, focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.layout.group_of(id).map(|g| g.id.clone()) else { return };
        if self.hidden_by_maximize(&group) {
            self.maximized = None;
        }
        let changed = self.layout.active_group.as_deref() != Some(&group)
            || self.layout.group(&group).and_then(|g| g.active_view.as_deref()) != Some(id);
        if let Some(g) = self.layout.group_mut(&group) {
            g.active_view = Some(id.to_owned());
        }
        self.layout.active_group = Some(group.clone());
        // A floating pane activated comes to the top (`floats`).
        let changed = self.raise_float(&group) || changed;
        if !self.layout.is_floating(&group) {
            self.last_tiled_group = Some(group.clone());
        }
        if changed {
            self.recency.viewed(id);
            if !self.navigating && !self.restoring {
                self.visit(id);
            }
        }
        if self.is_document(id) {
            self.last_note_group = Some(group);
            if self.layout.panels.get(id).is_some_and(|p| p.kind == "note") {
                self.focused_note = Some(id.to_owned());
            }
        }
        self.prepare_contents(window, cx);
        if focus {
            self.focus_pane(id, window, cx);
        }
        if changed {
            self.sync_explorers(cx);
            self.persist();
            cx.emit(WorkspaceEvent::ActiveChanged);
            cx.notify();
        }
    }

    /// Moves keyboard focus into a pane's view.
    fn focus_pane(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        match self.contents.get(id) {
            Some(PaneContent::Note(note)) => {
                // The editor's, or an artboard's or library's (`note_applet`).
                let handle = note.read(cx).content_focus(cx);
                window.focus(&handle, cx);
            }
            // The page itself, as a click on it does: its keys (Vim mode's
            // page keys, Space to a player) are the page's only while it has
            // focus; the pane's own handle sent Space to the leader on
            // YouTube (Macklin, November 3, 2026). A PDF it shows takes them
            // instead.
            Some(PaneContent::Browser(browser)) => {
                let handle = browser.read(cx).content_focus(cx);
                window.focus(&handle, cx);
            }
            Some(PaneContent::Files(explorer)) => {
                let handle = explorer.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
            }
            Some(PaneContent::Launcher(launcher)) => launcher.update(cx, |launcher, cx| launcher.focus_search(window, cx)),
            Some(PaneContent::Epub(_) | PaneContent::Books(_)) => {
                if let Some(handle) = self.epub_focus(id, cx) {
                    window.focus(&handle, cx);
                }
            }
            Some(PaneContent::Pdf(_)) => {
                if let Some(handle) = self.pdf_focus(id, cx) {
                    window.focus(&handle, cx);
                }
            }
            Some(PaneContent::Code(_)) => {
                if let Some(handle) = self.code_focus(id, cx) {
                    window.focus(&handle, cx);
                }
            }
            Some(PaneContent::Terminal(terminal)) => {
                let handle = terminal.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
            }
            Some(PaneContent::Tool(tool)) => tool.clone().focus(window, cx),
            Some(PaneContent::Organize(view)) => view.focus(window, cx),
            Some(PaneContent::Feeds(view)) => view.update(cx, |view, cx| view.focus(window, cx)),
            Some(PaneContent::Chat(view)) => view.update(cx, |view, cx| view.focus(window, cx)),
            Some(PaneContent::Piano(view)) => view.update(cx, |view, cx| view.focus(window, cx)),
            Some(PaneContent::Score(view)) => view.update(cx, |view, cx| view.focus(window, cx)),
            Some(PaneContent::Learn(view)) => view.update(cx, |view, cx| view.focus(window, cx)),
            Some(PaneContent::Tutor(view)) => view.update(cx, |view, cx| view.focus(window, cx)),
            Some(PaneContent::Design(view)) => window.focus(&view.focus_handle(cx), cx),
            Some(PaneContent::AgentTools(view)) => window.focus(&view.focus_handle(cx), cx),
            _ => window.focus(&self.focus_handle, cx),
        }
    }

    /// Adds a pane as a tab of `group` (appended, as Dockview does), or of a
    /// new group when the workspace is empty, then moves it to a split on
    /// `edge` of that group. Returns its id.
    fn add(
        &mut self,
        pane: PaneDescriptor,
        group: Option<&str>,
        edge: Option<Edge>,
        inactive: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> String {
        self.add_pane(uuid(), pane, group, edge, inactive, window, cx)
    }

    /// [`add`](Self::add) with the pane's id given: a tab moved from another
    /// workspace keeps its id, which its view's subscriptions name.
    #[allow(clippy::too_many_arguments)]
    fn add_pane(
        &mut self,
        id: String,
        pane: PaneDescriptor,
        group: Option<&str>,
        edge: Option<Edge>,
        inactive: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> String {
        let mut next = self.layout.clone();
        next.panels.insert(id.clone(), pane);
        let target = group.map(str::to_owned).filter(|g| next.group(g).is_some()).or_else(|| self.active_group());
        // The tab the target group shows: a pane split off it passes through
        // the group, which would otherwise fall back to its first tab.
        let shown = target.as_deref().and_then(|g| next.group(g)).and_then(|g| g.active_view.clone());
        match target.as_deref().and_then(|g| next.group_mut(g)) {
            Some(group) => {
                group.views.push(id.clone());
                if !inactive || group.active_view.is_none() {
                    group.active_view = Some(id.clone());
                }
            }
            None => {
                let group_id = uuid();
                let leaf =
                    GridNode::leaf(Group { id: group_id.clone(), views: vec![id.clone()], active_view: Some(id.clone()) }, next.grid.width);
                next.grid.root = GridNode::branch(next.grid.height, vec![leaf]);
                next.grid.orientation = Orientation::Horizontal;
                next.active_group = Some(group_id);
            }
        }
        let added_to = next.group_of(&id).map(|g| g.id.clone());
        if !inactive && let Some(group) = &added_to {
            next.active_group = Some(group.clone());
        }
        if let (Some(reference), Some(edge)) = (target.as_deref(), edge)
            && let Some(source) = &added_to
            && let Some(plan) = geometry::plan_dock(&next, source, Some(&id), Some(reference), Position::Edge(edge), None)
        {
            let new_group = plan.group.clone();
            let mut layout = plan.layout;
            if let Some(shown) = shown
                && let Some(group) = layout.group_mut(reference)
                && group.views.contains(&shown)
            {
                group.active_view = Some(shown);
            }
            self.motion.appear_from(&new_group, render::collapsed(plan.bounds, edge));
            self.apply_geometry(layout, window, cx);
        } else {
            self.apply_geometry(next, window, cx);
        }
        if !inactive {
            self.recency.viewed(&id);
            // Files' current file is the file viewed last.
            self.sync_files_views(cx);
        }
        id
    }

    /// Opens a vault file from Files: in the document group (`openNote`).
    /// `keep` (a double-click or Enter) keeps it.
    pub fn open_file(&mut self, path: &Path, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open_note(path, None, LinkOptions { keep, ..LinkOptions::default() }, None, false, window, cx);
    }

    /// The page a new web page opens: the home page (Settings → Web pages),
    /// unless `NOTOLIBRA_URL` or a check named one.
    pub fn home_url(&self) -> String {
        home_url(&self.default_url)
    }

    /// The most recently viewed browser pane.
    fn recent_browser_pane(&self) -> Option<String> {
        self.ordered_panes().into_iter().filter(|id| self.layout.panels[id].kind == "browser").max_by_key(|id| self.recency.rank(id))
    }

    /// Opens a web address from a link (notes, PDFs, books, feeds, chat): a
    /// new tab in the most recently viewed browser pane's group, or a new
    /// browser pane beside the origin's group. It never replaces an open
    /// page (it did until October 20, 2026).
    pub fn open_url(&mut self, url: &str, from: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        // A chat or message link (`brain-chat:`, `brain-chat-message:`) opens the chat.
        if self.open_chat_link(url, window, cx) {
            return;
        }
        self.open_page(url, from, window, cx);
    }

    /// [`Self::open_url`], returning the new browser pane.
    pub(super) fn open_page(&mut self, url: &str, from: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> String {
        if let Some(group) = self.recent_browser_pane().and_then(|id| self.layout.group_of(&id).map(|g| g.id.clone())) {
            self.show_group(&group, cx);
            let id = self.add(PaneDescriptor::browser(url), Some(&group), None, false, window, cx);
            self.persist();
            return id;
        }
        let origin = from.and_then(|id| self.layout.group_of(id)).map(|g| g.id.clone()).or_else(|| self.active_group());
        let id = self.add(PaneDescriptor::browser(url), origin.as_deref(), origin.as_ref().map(|_| Edge::Right), false, window, cx);
        let group = self.layout.group_of(&id).map(|g| g.id.clone());
        self.record_split(group, origin.as_deref());
        self.persist();
        id
    }

    /// A chat's page (`open_web_for_chat`), opened out of sight: a
    /// minimized tab of its own, listed (marked as an agent's) in the
    /// ribbon's Minimized tabs, its page started off screen so it loads
    /// and the browser tools work in it as in a shown tab. No tab strip,
    /// active group, shown tab or keyboard focus changes. Restoring it puts
    /// it where a new tab opens.
    pub(super) fn open_page_behind(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) -> String {
        let id = uuid();
        let mut next = self.layout.clone();
        let mut pane = PaneDescriptor::browser(url);
        pane.keep();
        // Closes on its own once its chat is done with it (`lifecycle`).
        pane.state.insert(lifecycle::BEHIND_KEY.into(), serde_json::Value::Bool(true));
        next.panels.insert(id.clone(), pane);
        next.minimized.push(pane_layout::layout::MinimizedGroup {
            group: Group { id: uuid(), views: vec![id.clone()], active_view: Some(id.clone()) },
            bounds: None,
            anchor: None,
        });
        self.apply_geometry(next, window, cx);
        self.start_page_off_screen(&id, window, cx);
        self.touch(&id);
        self.persist();
        id
    }

    /// Builds web tab `id`'s view if it isn't built and starts its page off
    /// screen, sized as the browser pane viewed last (else the active
    /// group) would show it.
    pub(super) fn start_page_off_screen(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.pane(id).is_none_or(|p| p.kind != "browser") {
            return;
        }
        if !self.contents.contains_key(id) {
            self.mount(id, window, cx);
        }
        let bounds = geometry::group_bounds(&self.layout);
        let space = self
            .recent_browser_pane()
            .and_then(|pane| self.layout.group_of(&pane).map(|g| g.id.clone()))
            .or_else(|| self.active_group())
            .and_then(|group| bounds.get(&group).copied())
            .map_or(size(px(1024.), px(768.)), |b| size(px(b.width as f32), px(b.height as f32)));
        if let Some(PaneContent::Browser(browser)) = self.contents.get(id) {
            browser.update(cx, |browser, _| browser.start_hidden(space, window));
        }
    }

    /// A new tab in a group (the header's +, ⌘T, Workspace views): the
    /// Applets launcher (`launcher_host`), or the address bar (`address_bar`).
    pub fn new_tab(&mut self, group: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_new_tab(group, window, cx);
    }

    /// `openTool('files')`: shows the Files tool, adding it at the left when
    /// there is none.
    pub fn open_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(existing) = self.ordered_panes().into_iter().find(|id| self.layout.panels[id].kind == "files") {
            self.activate(&existing, true, window, cx);
            return;
        }
        let active = self.active_group();
        self.maximized = None;
        let id = self.add(PaneDescriptor::new("files"), active.as_deref(), active.as_ref().map(|_| Edge::Left), false, window, cx);
        // Tools open at their usual width.
        if let Some(group) = self.layout.group_of(&id).map(|g| g.id.clone()) {
            let width = geometry::group_bounds(&self.layout).get(&group).map_or(240., |b| b.width);
            if width > 240. {
                self.resize_edge(&group, Edge::Right, 240. - width, window, cx);
            }
        }
    }

    pub fn keep(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(pane) = self.layout.panels.get_mut(id)
            && pane.is_preview()
        {
            pane.keep();
            self.persist();
            cx.notify();
        }
    }

    /// Closes a tab. The final view of a note saves first; if that fails, it
    /// asks before discarding (`canClose`).
    pub fn close(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.layout.panels.contains_key(id) {
            return;
        }
        // Closing a duplicate keeps the draft in the other view; it still
        // saves, so no pending autosave is lost with this view.
        let kept_elsewhere = self.draft_kept_elsewhere(id);
        // A code file doesn't save itself (saving is manual, as in VS Code):
        // the last tab on unsaved edits asks Save, Don't Save or Cancel (and
        // Escape) to keep it.
        if let Some(PaneContent::Code(code)) = self.contents.get(id)
            && !kept_elsewhere
            && code.read(cx).dirty(cx)
        {
            let code = code.clone();
            let workspace = cx.entity().downgrade();
            let id = id.to_owned();
            let title = self.title(&id).title;
            let question = ui::Confirm::new("save-code", format!("Save changes to “{title}”?"))
                .description("Your changes are lost if you don't save them.")
                .confirm("Save")
                .cancel("Don't Save")
                .keep("Cancel");
            let (discard_workspace, discard_id, discard_code) = (workspace.clone(), id.clone(), code.clone());
            let question = question.on_cancel(move |window, cx| {
                discard_code.update(cx, |code, cx| code.revert(cx));
                let _ = discard_workspace.update(cx, |this, cx| {
                    this.remember_closed(&discard_id);
                    this.remove(&discard_id, window, cx)
                });
            });
            ui::confirm(window, cx, question, move |window, cx| {
                let _ = workspace.update(cx, |this, cx| match code.update(cx, |code, cx| code.flush(cx)) {
                    Ok(()) => {
                        this.remember_closed(&id);
                        this.remove(&id, window, cx)
                    }
                    Err(message) => this.show_status(format!("“{}” could not be saved. {message}", this.title(&id).title), cx),
                });
            });
            return;
        }
        let flushed = match self.contents.get(id) {
            Some(PaneContent::Note(note)) => note.clone().update(cx, |note, cx| note.flush_for_explorer(cx)),
            _ => Ok(()),
        };
        if let Err(message) = flushed
            && !kept_elsewhere
        {
            // As the Electron prompt does, the default keeps editing:
            // Enter and Escape keep the tab (the explorer's `trash_dialog`).
            let workspace = cx.entity().downgrade();
            let id = id.to_owned();
            let title = self.title(&id).title;
            let question = ui::Confirm::new("discard", format!("Discard unsaved changes to “{title}”?"))
                .description(message)
                .confirm("Discard")
                .cancel("Keep editing")
                .danger()
                .default_cancel();
            ui::confirm(window, cx, question, move |window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.remember_closed(&id);
                    this.remove(&id, window, cx)
                });
            });
            return;
        }
        self.remember_closed(id);
        self.forget_terminal(id);
        self.remove(id, window, cx);
    }

    /// Removes a pane: an emptied group disappears and its space goes back
    /// where it came from (`remove`).
    pub fn remove(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.layout.group_of(id).cloned() else {
            self.remove_minimized(id, window, cx);
            return;
        };
        let closing_group = group.views.len() == 1;
        let origin = if closing_group { self.split_origins.get(&group.id).cloned() } else { None };
        let layout = geometry::close_geometry(&self.layout, id, None, origin.as_deref());
        if closing_group {
            self.navigation.forget(&group.id);
            // Splits made from the closed group now belong to where its space went.
            self.split_origins.remove(&group.id);
            for parent in self.split_origins.values_mut() {
                if *parent == group.id {
                    *parent = origin.clone().unwrap_or_default();
                }
            }
            self.split_origins.retain(|_, parent| !parent.is_empty());
        }
        self.recency.remove(id);
        if self.focused_note.as_deref() == Some(id) {
            self.focused_note = None;
        }
        self.forget_lifecycle(id);
        // The tab taking over is shown first and built a frame later.
        if let Some(next) = layout.group(&group.id).and_then(|g| g.active_view.clone())
            && group.active_view.as_deref() == Some(id)
        {
            self.defer_mount(&next, true);
        }
        self.apply_geometry(layout, window, cx);
        self.unmount(id, cx);
        // A hidden workspace's bookkeeping leaves focus where it is (`spaces`).
        if self.spaces.hidden {
            return;
        }
        if self.layout.panels.is_empty() {
            window.focus(&self.focus_handle, cx);
        } else if let Some(active) = self.active_pane() {
            self.focus_pane(&active, window, cx);
        }
    }

    /// Removes a minimized tab (closed from Minimized tabs): its minimized
    /// group goes with its last tab. Nothing on screen changes.
    fn remove_minimized(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.layout.minimized.iter().position(|m| m.group.views.iter().any(|v| v == id)) else { return };
        let mut next = self.layout.clone();
        next.panels.remove(id);
        let group = &mut next.minimized[index].group;
        group.views.retain(|v| v != id);
        if group.active_view.as_deref() == Some(id) {
            group.active_view = group.views.first().cloned();
        }
        if group.views.is_empty() {
            next.minimized.remove(index);
        }
        self.recency.remove(id);
        self.forget_lifecycle(id);
        self.apply_geometry(next, window, cx);
        self.unmount(id, cx);
    }

    fn unmount(&mut self, id: &str, cx: &mut Context<Self>) {
        self.subscriptions.remove(id);
        self.shared.remove(id);
        self.titles.remove(id);
        self.shown_browsers.remove(id);
        self.frozen_browsers.remove(id);
        match self.contents.remove(id) {
            Some(PaneContent::Browser(browser)) => browser.update(cx, |browser, _| browser.close_page()),
            // A terminal's shell ends with its tab (`crate::terminal`).
            Some(PaneContent::Terminal(terminal)) => terminal.update(cx, |terminal, _| terminal.shutdown()),
            _ => {}
        }
    }

    /// Closes the other tabs in `id`'s group, or those to its right, one at
    /// a time so unsaved notes can ask.
    pub fn close_tabs(&mut self, id: &str, right_only: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.layout.group_of(id).cloned() else { return };
        let index = group.views.iter().position(|v| v == id).unwrap_or(0);
        for (at, tab) in group.views.iter().enumerate() {
            if if right_only { at > index } else { at != index } {
                self.close(tab, window, cx);
            }
        }
    }

    /// Split right or down. `duplicate` opens a second view of the pane
    /// beside it (Split right/down); otherwise the tab moves there (Move to
    /// a new split).
    pub fn split(&mut self, id: &str, edge: Edge, duplicate: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.layout.group_of(id).map(|g| g.id.clone()) else { return };
        self.maximized = None;
        let bounds = geometry::group_bounds(&self.layout).get(&group).copied().unwrap_or_default();
        if if edge.horizontal() { bounds.width < 360. } else { bounds.height < 280. } {
            self.show_status("There is not enough room for that split. Enlarge the pane or split in the other direction.", cx);
            return;
        }
        if let Some(pane) = self.layout.panels.get_mut(id) {
            pane.keep();
        }
        if duplicate {
            let mut pane = self.layout.panels[id].clone();
            pane.keep();
            let new = self.add(pane, Some(&group), Some(edge), true, window, cx);
            let new_group = self.layout.group_of(&new).map(|g| g.id.clone());
            self.record_split(new_group, Some(&group));
            self.persist();
            self.focus_pane(&new, window, cx);
        } else if let Some(plan) = geometry::plan_dock(&self.layout, &group, Some(id), Some(&group), Position::Edge(edge), None) {
            self.motion.appear_from(&plan.group, render::collapsed(plan.bounds, edge));
            let new_group = plan.group.clone();
            self.apply_geometry(plan.layout, window, cx);
            self.record_split(Some(new_group), Some(&group));
            self.persist();
            self.focus_pane(id, window, cx);
        }
    }

    /// Moves a tab into another group.
    pub fn move_to_group(&mut self, id: &str, target: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.layout.group_of(id).map(|g| g.id.clone()) else { return };
        if let Some(pane) = self.layout.panels.get_mut(id) {
            pane.keep();
        }
        if let Some(plan) = geometry::plan_dock(&self.layout, &group, Some(id), Some(target), Position::Center, None) {
            self.apply_geometry(plan.layout, window, cx);
        }
    }

    /// Moves a tab one place left or right within its group.
    pub fn reorder(&mut self, id: &str, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.layout.group_of(id).cloned() else { return };
        let from = group.views.iter().position(|v| v == id).unwrap_or(0) as isize;
        let to = (from + delta).clamp(0, group.views.len() as isize - 1);
        if let Some(pane) = self.layout.panels.get_mut(id) {
            pane.keep();
        }
        // `planReorder` indices count the tab itself.
        let index = if to > from { to + 1 } else { to } as usize;
        if let Some(plan) = geometry::plan_reorder(&self.layout, &group.id, id, index) {
            self.apply_geometry(plan.layout, window, cx);
        }
    }

    fn commit_plan(
        &mut self,
        plan: DockPlan,
        drag: &Drag,
        placement: &Placement,
        from_rect: Option<LayoutBounds>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A deliberate placement is durable, including a dragged preview.
        let mut layout = plan.layout;
        for id in &plan.panel_ids {
            if let Some(pane) = layout.panels.get_mut(id) {
                pane.keep();
            }
            if let Some(pane) = self.layout.panels.get_mut(id) {
                pane.keep();
            }
        }
        if let Some(rect) = from_rect.or(Some(plan.bounds))
            && self.layout.group(&plan.group).is_none()
        {
            self.motion.appear_from(&plan.group, render::to_pixels(rect));
        }
        let origin = match placement {
            Placement::Beside { group, .. } => Some(group.clone()),
            _ => None,
        };
        self.apply_geometry(layout, window, cx);
        let moved = match &drag.panel {
            Some(panel) => self.layout.group_of(panel).map(|g| g.id.clone()),
            None => Some(drag.group.clone()),
        };
        self.record_split(moved, origin.as_deref());
        if let Some(panel) = plan.panel_ids.first() {
            self.recency.viewed(panel);
            self.sync_files_views(cx);
            // Edit layout keeps the keys (and pages stay hidden).
            if self.layout_editor.is_none() {
                self.focus_pane(panel, window, cx);
            }
        }
        self.persist();
    }

    /// Hyprland's `swap`: exchanges a group with its neighbour on one side.
    pub fn swap_pane(&mut self, group: &str, side: Edge, window: &mut Window, cx: &mut Context<Self>) {
        let neighbor = geometry::neighbor_group(&self.layout, group, side);
        if let Some(plan) = neighbor.and_then(|n| geometry::plan_swap(&self.layout, group, &n)) {
            self.commit_plan(
                plan,
                &Drag { group: group.to_owned(), panel: None },
                &Placement::Swap { group: group.to_owned() },
                None,
                window,
                cx,
            );
        }
    }

    /// Steps past a sibling in the same row or column (sizes kept);
    /// otherwise goes beyond the neighbouring pane; with no neighbour, spans
    /// that workspace edge.
    fn move_plan(&self, group: &str, side: Edge) -> Option<(DockPlan, Option<String>)> {
        if let Some(step) = geometry::plan_step(&self.layout, group, side) {
            return Some((step, None));
        }
        let neighbor = geometry::neighbor_group(&self.layout, group, side);
        let plan = match &neighbor {
            Some(n) => geometry::plan_dock(&self.layout, group, None, Some(n), Position::Edge(side), None),
            None => geometry::plan_edge(&self.layout, group, None, side),
        }?;
        Some((plan, neighbor))
    }

    pub fn can_move_pane(&self, group: &str, side: Edge) -> bool {
        self.maximized.is_none() && self.move_plan(group, side).is_some()
    }

    pub fn can_swap_pane(&self, group: &str, side: Edge) -> bool {
        self.maximized.is_none() && geometry::neighbor_group(&self.layout, group, side).is_some()
    }

    pub fn move_pane(&mut self, group: &str, side: Edge, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((plan, origin)) = self.move_plan(group, side) {
            let placement = match origin {
                Some(group) => Placement::Beside { group, side },
                None => Placement::Edge { side },
            };
            self.commit_plan(plan, &Drag { group: group.to_owned(), panel: None }, &placement, None, window, cx);
        }
    }

    /// Moves a group's edge by `delta` (the shared boundary policy).
    pub fn resize_edge(&mut self, group: &str, edge: Edge, delta: f64, window: &mut Window, cx: &mut Context<Self>) {
        let layout = self.layout.clone();
        self.sync_sizing(&layout);
        if let Some(next) = self.plan_resize(&layout, group, edge, delta) {
            self.intent = Some(reconcile_sizing(&self.aligned_intent(&layout), &layout, &next));
            self.render_geometry(next);
            self.after_change(window, cx);
        }
    }

    fn aligned_intent(&self, layout: &Layout) -> Layout {
        let intent = self.intent.clone().unwrap_or_else(|| initial_sizing(layout));
        align_sizing(&intent, layout)
    }

    /// The displayed layout after moving a boundary, through the durable
    /// sizes (`planResize`).
    fn plan_resize(&self, layout: &Layout, group: &str, edge: Edge, delta: f64) -> Option<Layout> {
        let resized = geometry::resize_group_edge(layout, group, edge, delta)?;
        let mut next = project(&reconcile_sizing(&self.aligned_intent(layout), layout, &resized));
        next.panels = layout.panels.clone();
        Some(next)
    }

    /// Equalize (⌃⌘=, ⌃W =): every split of the workspace shares its room
    /// equally (`geometry::equalize`), through the durable sizes as a
    /// resize goes.
    pub fn equalize(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let layout = self.layout.clone();
        self.sync_sizing(&layout);
        let equal = geometry::equalize(&layout);
        if equal == layout {
            return;
        }
        let intent = reconcile_sizing(&self.aligned_intent(&layout), &layout, &equal);
        let mut next = project(&intent);
        next.panels = layout.panels.clone();
        self.intent = Some(intent);
        self.render_geometry(next);
        self.after_change(window, cx);
    }

    /// Wider, Narrower, Taller, Shorter: the right or bottom edge, else the
    /// opposite one.
    pub fn resize_pane(&mut self, group: &str, horizontal: bool, amount: f64, window: &mut Window, cx: &mut Context<Self>) {
        let (edge, opposite) = if horizontal { (Edge::Right, Edge::Left) } else { (Edge::Bottom, Edge::Top) };
        if geometry::resize_group_edge(&self.layout, group, edge, 0.).is_some() {
            self.resize_edge(group, edge, amount, window, cx);
        } else {
            self.resize_edge(group, opposite, -amount, window, cx);
        }
    }

    pub fn toggle_maximize(&mut self, group: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.maximized.as_deref() == Some(group) {
            self.maximized = None;
        } else if self.layout.group(group).is_some() {
            self.maximized = Some(group.to_owned());
            if let Some(active) = self.layout.group(group).and_then(|g| g.active_view.clone()) {
                self.activate(&active, false, window, cx);
            }
        }
        cx.notify();
    }

    pub fn is_maximized(&self, group: &str) -> bool {
        self.maximized.as_deref() == Some(group)
    }

    /// F6 and Shift-F6: the next or previous visible group.
    pub fn focus_next(&mut self, backward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let groups: Vec<Group> = self.layout.visible_groups().into_iter().cloned().collect();
        if groups.is_empty() {
            return;
        }
        let index = self.active_group().and_then(|a| groups.iter().position(|g| g.id == a)).unwrap_or(0) as isize;
        let next = &groups[(index + if backward { -1 } else { 1 }).rem_euclid(groups.len() as isize) as usize];
        if let Some(id) = &next.active_view {
            self.activate(id, true, window, cx);
        }
    }

    /// Reset pane arrangement: existing views reflowed in place, nothing
    /// closed, no draft discarded. Tools at the left (240px), documents in
    /// one group, Outline and Calendar at the right (300px).
    pub fn reset_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.maximized = None;
        let order = self.ordered_panes();
        let kind = |id: &String| self.layout.panels[id].kind.clone();
        let documents: Vec<String> = order.iter().filter(|id| self.is_document(id)).cloned().collect();
        let sides: Vec<String> = order.iter().filter(|id| matches!(kind(id).as_str(), "outline" | "calendar")).cloned().collect();
        let tools: Vec<String> = order.iter().filter(|id| !documents.contains(id) && !sides.contains(id)).cloned().collect();
        if order.is_empty() {
            self.open_files(window, cx);
            return;
        }
        let group_for = |ids: &[String], fallback: &str| -> Group {
            let id = ids.first().and_then(|first| self.layout.group_of(first)).map(|g| g.id.clone()).unwrap_or_else(|| fallback.to_owned());
            let current = self.layout.group(&id).and_then(|g| g.active_view.clone()).filter(|a| ids.contains(a));
            Group { id, views: ids.to_vec(), active_view: current.or_else(|| ids.first().cloned()) }
        };
        let (width, height) = (self.layout.grid.width, self.layout.grid.height);
        let mut children = Vec::new();
        let mut used = HashSet::new();
        let mut push = |ids: &[String], size: f64, fallback: String, children: &mut Vec<GridNode>| {
            if ids.is_empty() {
                return;
            }
            let mut group = group_for(ids, &fallback);
            if !used.insert(group.id.clone()) {
                group.id = fallback;
            }
            children.push(GridNode::leaf(group, size));
        };
        let tool_width = if tools.is_empty() { 0. } else { 240. };
        let side_width = if sides.is_empty() { 0. } else { 300. };
        push(&tools, tool_width, uuid(), &mut children);
        push(&documents, (width - tool_width - side_width).max(180.), uuid(), &mut children);
        push(&sides, side_width, uuid(), &mut children);
        let mut next = Layout {
            panels: self.layout.panels.clone(),
            grid: Grid { root: GridNode::branch(height, children), width, height, orientation: Orientation::Horizontal },
            active_group: None,
            // Floating panes are reflowed with the rest; groups keep their opacity.
            floating: Vec::new(),
            opacity: self.layout.opacity.clone(),
            blur: self.layout.blur.clone(),
            // Minimized tabs stay minimized.
            minimized: self.layout.minimized.clone(),
        };
        next.active_group = documents.first().or(order.first()).and_then(|id| next.group_of(id)).map(|g| g.id.clone());
        // A reset is deliberate: the durable sizes start again from it.
        self.intent = Some(initial_sizing(&next));
        self.measured = Some(self.layout.clone());
        self.render_geometry(next);
        self.after_change(window, cx);
    }

    pub fn show_status(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        let message = message.into();
        log::info!("workspace: {message}");
        self.status = Some((message, Instant::now()));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(6)).await;
            let _ = this.update(cx, |this, cx| {
                if this.status.as_ref().is_some_and(|(_, at)| at.elapsed() >= Duration::from_secs(6)) {
                    this.status = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Retries a missing note: mounts it if its file is back.
    pub fn retry(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.contents.get(id), Some(PaneContent::Missing)) {
            self.contents.remove(id);
            self.mount(id, window, cx);
            cx.notify();
        }
    }

    // Actions.

    fn on_split_right(&mut self, _: &SplitRight, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.active_pane() {
            self.split(&id, Edge::Right, true, window, cx);
        }
    }

    fn on_split_down(&mut self, _: &SplitDown, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.active_pane() {
            self.split(&id, Edge::Bottom, true, window, cx);
        }
    }

    fn on_toggle_maximize(&mut self, _: &ToggleMaximize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(group) = self.active_group() {
            self.toggle_maximize(&group, window, cx);
        }
    }

    fn on_focus_next(&mut self, _: &FocusNextGroup, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_next(false, window, cx);
    }

    fn on_focus_previous(&mut self, _: &FocusPreviousGroup, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_next(true, window, cx);
    }

    fn on_close(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.active_pane() {
            self.close(&id, window, cx);
        }
    }

    fn on_keep(&mut self, _: &KeepOpen, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.active_pane() {
            self.keep(&id, cx);
        }
    }

    fn on_new_tab(&mut self, _: &NewTab, window: &mut Window, cx: &mut Context<Self>) {
        let group = self.active_group();
        self.new_tab(group.as_deref(), window, cx);
    }
}

impl Focusable for PaneWorkspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// A random (v4) UUID, as `crypto.randomUUID()` makes pane ids.
fn home_url(named: &str) -> String {
    if named.is_empty() { crate::browsing::settings::home_page() } else { named.to_owned() }
}

pub fn uuid() -> String {
    let mut bytes = [0u8; 16];
    let _ = getrandom::fill(&mut bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// The first note a fresh workspace opens: `Welcome.md`, else the first
/// Markdown file in path order.
fn first_note(vault: &Path) -> Option<String> {
    if vault.join("Welcome.md").is_file() {
        return Some("Welcome.md".into());
    }
    fn walk(dir: &Path, root: &Path, depth: usize) -> Option<String> {
        let mut entries: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).collect();
        entries.sort();
        for path in &entries {
            if path.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md")) {
                return Some(path.strip_prefix(root).ok()?.to_string_lossy().replace('\\', "/"));
            }
        }
        if depth < 4 {
            for path in entries {
                let hidden = path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
                if path.is_dir()
                    && !hidden
                    && let Some(found) = walk(&path, root, depth + 1)
                {
                    return Some(found);
                }
            }
        }
        None
    }
    walk(vault, vault, 0)
}

/// A fresh workspace: Files (240px) beside the first note, and a browser
/// page at the right, as the prototype showed before tabs.
fn default_layout(vault: &Path, url: &str, width: f64, height: f64) -> Layout {
    let mut layout = Layout::empty(width, height);
    let mut children = Vec::new();
    let mut add = |pane: PaneDescriptor, size: f64, layout: &mut Layout| {
        let (id, group) = (uuid(), uuid());
        layout.panels.insert(id.clone(), pane);
        children.push(GridNode::leaf(Group { id: group, views: vec![id.clone()], active_view: Some(id) }, size));
    };
    let rest = (width - 240.).max(360.);
    add(PaneDescriptor::new("files"), 240., &mut layout);
    if let Some(note) = first_note(vault) {
        add(PaneDescriptor::note(&note, false), rest / 2., &mut layout);
        add(PaneDescriptor::browser(url), rest / 2., &mut layout);
    } else {
        add(PaneDescriptor::browser(url), rest, &mut layout);
    }
    layout.active_group = children.get(1).and_then(|node| match &node.data {
        NodeData::Leaf(group) => Some(group.id.clone()),
        NodeData::Branch(_) => None,
    });
    layout.grid.root = GridNode::branch(height, children);
    layout
}
