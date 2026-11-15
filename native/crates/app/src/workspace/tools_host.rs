//! The navigation tool panes in the workspace (`crate::tools`): their pane
//! kinds (`search`, `bookmarks`, `recent`, `activity`, `references`,
//! `outline`, `calendar`), `openTool`'s placement (src/workspace/docking.ts),
//! the ⌘K palette, and what the views ask for.
//!
//! - **Placement** (`openTool`): an open pane of the kind is shown (its
//!   group made visible) and given the new state; Recent notes and
//!   References open as tabs among the documents; Outline and Calendar join
//!   the group holding either, else dock at the workspace's right edge
//!   (300 px); Search, Bookmarks and Recent files join the Files group,
//!   else open at the left (240 px). From a launcher, the tool takes its tab.
//! - **Following:** the Outline and Calendar follow the note view focused
//!   last (`focused_note`, else the document group's note), as Electron's
//!   `noteViews.source`; Recent files records each document shown.
//! - **State:** each view reports its keys (`query`, `searchFilters`,
//!   `scope`, `mode`, `filter`, `page`, `level`, `collapsed`, `month`), which
//!   go into the pane's descriptor and the saved layout.

use super::{LinkOptions, PaneContent, PaneWorkspace};
use crate::tools::calendar::CalendarPane;
use crate::tools::lens::LensSearch;
use crate::tools::outline::OutlinePane;
use crate::tools::palette::{self, Mode, OpenTab, OpenTabsView, Scope, SearchPalette, TabList, WorkspaceInfo};
use crate::tools::saved::{SavedEvent, SavedPane, Which};
use crate::tools::search::SearchView;
use crate::tools::{ToolEvent, ToolView, activity::ActivityPane, prefs};
use gpui_kit::*;
use pane_layout::geometry::{self, Edge};
use pane_layout::layout::PaneDescriptor;
use serde_json::{Map, Value};
use std::rc::Rc;
use vault_ops::creation::{CreateKind, CreateRequest};

/// The palette's tab scope, kept for the vault's session. (Its query, kind
/// and filters were kept too until October 22, 2026; the search now starts
/// empty each time.)
#[derive(Default)]
struct PaletteMemory {
    vault: std::path::PathBuf,
    state: Map<String, Value>,
}

impl Global for PaletteMemory {}

impl PaneWorkspace {
    /// A tool pane's view, from its descriptor.
    pub(super) fn mount_tool(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> (PaneContent, Vec<Subscription>) {
        let Some(descriptor) = self.layout.panels.get(id).cloned() else { return (PaneContent::Unavailable, Vec::new()) };
        let vault = self.vault.clone();
        let state = descriptor.state.clone();
        let pane_id = id.to_owned();
        let mut subscriptions = Vec::new();
        let handler = move |this: &mut PaneWorkspace, event: &ToolEvent, window: &mut Window, cx: &mut Context<PaneWorkspace>| {
            this.tool_event(&pane_id, event, window, cx)
        };
        let view = match descriptor.kind.as_str() {
            "search" => {
                let drafts = self.drafts_source(cx);
                let view = cx.new(|cx| SearchView::new(vault, &state, false, window, cx));
                view.update(cx, |view, _| view.set_drafts(drafts));
                subscriptions
                    .push(cx.subscribe_in(&view, window, move |this, _, event: &ToolEvent, window, cx| handler(this, event, window, cx)));
                ToolView::Search(view)
            }
            "bookmarks" | "recent" => {
                let which = if descriptor.kind == "bookmarks" { Which::Bookmarks } else { Which::Recent };
                let view = cx.new(|cx| SavedPane::new(vault, which, window, cx));
                subscriptions
                    .push(cx.subscribe_in(&view, window, move |this, _, event: &ToolEvent, window, cx| handler(this, event, window, cx)));
                subscriptions.push(cx.subscribe_in(&view, window, |this, _, event: &SavedEvent, window, cx| match event {
                    SavedEvent::RevealFolder(path) => this.reveal_in_files(path, window, cx),
                }));
                ToolView::Saved(view)
            }
            "activity" | "references" => {
                let view = cx.new(|cx| ActivityPane::new(vault, descriptor.kind == "references", &state, window, cx));
                subscriptions
                    .push(cx.subscribe_in(&view, window, move |this, _, event: &ToolEvent, window, cx| handler(this, event, window, cx)));
                ToolView::Activity(view)
            }
            "outline" => {
                let view = cx.new(|cx| OutlinePane::new(&state, window, cx));
                let source = self.followed_note();
                view.update(cx, |view, cx| view.set_source(source, cx));
                subscriptions
                    .push(cx.subscribe_in(&view, window, move |this, _, event: &ToolEvent, window, cx| handler(this, event, window, cx)));
                ToolView::Outline(view)
            }
            "calendar" => {
                let view = cx.new(|cx| CalendarPane::new(vault, &state, window, cx));
                let active = self.followed_path(cx);
                view.update(cx, |view, cx| view.set_active(active, cx));
                subscriptions
                    .push(cx.subscribe_in(&view, window, move |this, _, event: &ToolEvent, window, cx| handler(this, event, window, cx)));
                ToolView::Calendar(view)
            }
            "graph" => {
                let drafts = self.drafts_source(cx);
                let view = cx.new(|cx| crate::graph::GraphPane::new(vault, &state, window, cx));
                // Whether the pane is on screen: its group shown with it as the active tab.
                let (workspace, pane) = (cx.entity().downgrade(), id.to_owned());
                let shown: Rc<dyn Fn(&App) -> bool> = Rc::new(move |cx: &App| {
                    workspace.upgrade().is_some_and(|w| {
                        let w = w.read(cx);
                        w.layout
                            .group_of(&pane)
                            .is_some_and(|g| w.is_group_visible(&g.id) && g.active_view.as_deref() == Some(pane.as_str()))
                    })
                });
                view.update(cx, |view, _| {
                    view.set_drafts(drafts);
                    view.set_shown(shown);
                });
                subscriptions
                    .push(cx.subscribe_in(&view, window, move |this, _, event: &ToolEvent, window, cx| handler(this, event, window, cx)));
                ToolView::Graph(view)
            }
            // The browser's History and Web bookmarks (`crate::browsing`).
            "history" | "web-bookmarks" | "bookmarks-browser" => match self.mount_browsing(id, &descriptor.kind, &state, window, cx) {
                Some((view, mut more)) => {
                    subscriptions.append(&mut more);
                    view
                }
                None => return (PaneContent::Unavailable, Vec::new()),
            },
            _ => return (PaneContent::Unavailable, Vec::new()),
        };
        (PaneContent::Tool(view), subscriptions)
    }

    /// The tool view of a pane, if it is one.
    pub fn tool(&self, id: &str) -> Option<ToolView> {
        match self.contents.get(id) {
            Some(PaneContent::Tool(view)) => Some(view.clone()),
            _ => None,
        }
    }

    /// A note pane's view, for verification runs.
    pub fn note_view(&self, id: &str) -> Option<Entity<crate::note_pane::NotePane>> {
        match self.contents.get(id) {
            Some(PaneContent::Note(note)) => Some(note.clone()),
            _ => None,
        }
    }

    /// The saved layout's file, for verification runs.
    pub fn layout_file(&self) -> std::path::PathBuf {
        self.store.file().to_owned()
    }

    /// The group holding a pane and that group's tabs, for verification runs.
    pub fn group_tabs(&self, id: &str) -> Option<(String, Vec<String>)> {
        self.layout.group_of(id).map(|g| (g.id.clone(), g.views.clone()))
    }

    /// A group's bounds in the workspace, for verification runs.
    pub fn tool_group_rect(&self, group: &str) -> Option<(f64, f64, f64, f64)> {
        geometry::group_bounds(&self.layout).get(group).map(|b| (b.x, b.y, b.width, b.height))
    }

    /// The workspace's width, for verification runs.
    pub fn layout_width(&self) -> f64 {
        self.layout.grid.width
    }

    /// The visible tab of a kind (the active one of its group), else the
    /// first, for verification runs.
    pub fn active_of_kind(&self, kind: &str) -> Option<String> {
        self.layout
            .groups()
            .iter()
            .filter_map(|g| g.active_view.clone())
            .find(|id| self.layout.panels.get(id).is_some_and(|p| p.kind == kind))
            .or_else(|| self.first_of_kind(kind))
    }

    /// Every pane of a kind, in order, for verification runs.
    pub fn panes_of_kind(&self, kind: &str) -> Vec<String> {
        self.ordered_panes().into_iter().filter(|id| self.layout.panels.get(id).is_some_and(|p| p.kind == kind)).collect()
    }

    /// The first pane of a kind, for verification runs.
    pub fn first_of_kind(&self, kind: &str) -> Option<String> {
        self.ordered_panes().into_iter().find(|id| self.layout.panels.get(id).is_some_and(|p| p.kind == kind))
    }

    /// Unsaved drafts, for search to read instead of their files.
    fn drafts_source(&self, cx: &mut Context<Self>) -> crate::tools::search::Drafts {
        let workspace = cx.entity().downgrade();
        Rc::new(move |cx: &App| {
            let Some(workspace) = workspace.upgrade() else { return Vec::new() };
            let this = workspace.read(cx);
            let mut drafts = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for (id, content) in &this.contents {
                if let PaneContent::Note(note) = content
                    && this.titles.get(id).is_some_and(|t| t.dirty)
                    && let Some(path) = this.pane(id).and_then(|p| p.resource.clone())
                    && seen.insert(path.clone())
                {
                    drafts.push((path, note.read(cx).draft_text(cx)));
                }
            }
            drafts
        })
    }

    /// The note view the Outline and Calendar follow: the note focused last,
    /// else the document group's note.
    fn followed_id(&self) -> Option<String> {
        let mounted_note = |id: &String| matches!(self.contents.get(id), Some(PaneContent::Note(_)));
        if let Some(active) = self.active_pane()
            && mounted_note(&active)
        {
            return Some(active);
        }
        if let Some(focused) = self.focused_note.clone()
            && mounted_note(&focused)
            && self.layout.group_of(&focused).is_some()
        {
            return Some(focused);
        }
        let group = self.last_note_group.clone()?;
        self.layout.group(&group)?.active_view.clone().filter(mounted_note)
    }

    fn followed_note(&self) -> Option<(String, Entity<crate::note_pane::NotePane>)> {
        let id = self.followed_id()?;
        match self.contents.get(&id) {
            Some(PaneContent::Note(note)) => Some((id, note.clone())),
            _ => None,
        }
    }

    fn followed_path(&self, cx: &App) -> Option<String> {
        let (_, note) = self.followed_note()?;
        let path = note.read(cx).open_path()?;
        path.strip_prefix(&self.vault).ok().map(|p| p.to_string_lossy().replace('\\', "/"))
    }

    /// Tells the tools what changed: the followed note, and the document
    /// shown (Recent files). Called wherever the Files views are told.
    pub(super) fn sync_tools(&mut self, cx: &mut Context<Self>) {
        let source = self.followed_note();
        let path = self.followed_path(cx);
        for content in self.contents.values() {
            if let PaneContent::Tool(view) = content {
                match view {
                    ToolView::Outline(outline) => {
                        let source = source.clone();
                        outline.update(cx, |outline, cx| outline.set_source(source, cx));
                    }
                    ToolView::Calendar(calendar) => {
                        let path = path.clone();
                        calendar.update(cx, |calendar, cx| calendar.set_active(path, cx));
                    }
                    _ => {}
                }
            }
        }
        // `recent`: the document shown in the document group.
        let shown = self.last_note_group.clone().and_then(|group| self.layout.group(&group)?.active_view.clone()).and_then(|id| {
            let pane = self.layout.panels.get(&id)?;
            matches!(pane.kind.as_str(), "note" | "pdf" | "epub").then(|| pane.resource.clone()).flatten()
        });
        if let Some(path) = shown
            && self.vault.join(&path).exists()
        {
            let vault = self.vault.clone();
            prefs::visit(&vault, &path, cx);
        }
    }

    /// Files moved or deleted: bookmarks, recent files and the index's
    /// reference history follow.
    pub(super) fn tools_files_changed(&mut self, change: &crate::explorer::FilesChange, cx: &mut Context<Self>) {
        let vault = self.vault.clone();
        prefs::files_changed(&vault, &change.moved, &change.removed, cx);
        // Moved notes keep their reference history; the watcher (or the
        // explorer's own report) brings the rest.
        crate::index::of(&vault).moved(&change.moved);
    }

    /// `openTool(kind, state, from)`.
    pub fn open_tool(
        &mut self,
        kind: &str,
        state: Map<String, Value>,
        from: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        if let Some(from) = from
            && self.pane(from).is_some_and(|p| p.kind == "launcher")
        {
            let mut pane = PaneDescriptor::new(kind);
            pane.state = state;
            self.replace_pane(from, pane, window, cx);
            return Some(from.to_owned());
        }
        if let Some(existing) = self.first_of_kind(kind) {
            self.patch_tool(&existing, &state, window, cx);
            let group = self.layout.group_of(&existing).map(|g| g.id.clone());
            if let Some(group) = &group {
                if self.hidden_by_maximize(group) {
                    self.maximized = None;
                }
                if !self.show_group(group, cx) {
                    return None;
                }
            }
            self.activate(&existing, true, window, cx);
            return Some(existing);
        }
        let mut pane = PaneDescriptor::new(kind);
        pane.state = state;
        let id = match kind {
            // Full-size applets open among the documents.
            "activity" | "references" | "tasks" | "schedule" | "pomodoro" | "timer" | "history" | "web-bookmarks" | "bookmarks-browser"
            | "feeds" | "piano" | "learn" | "design-system" | "agent-tools" => {
                let group = self.document_group(None).or_else(|| self.active_group());
                if let Some(group) = &group {
                    self.show_group(group, cx);
                }
                self.add(pane, group.as_deref(), None, false, window, cx)
            }
            // A conversation sits beside the documents it discusses
            // (Electron's docking: right of the active group, 36% clamped to 360–520);
            // a lesson's tutor beside Learn or the explainer it discusses.
            "chat" | "tutor" => {
                self.maximized = None;
                // A Tutor pane opens beside the pane it came from (Learn, an explainer's browser tab).
                let beside = if kind == "tutor" { from.and_then(|f| self.layout.group_of(f)).map(|g| g.id.clone()) } else { None };
                let origin = beside.or_else(|| self.document_group(from)).or_else(|| self.active_group());
                let id = self.add(pane, origin.as_deref(), origin.as_ref().map(|_| Edge::Right), false, window, cx);
                if origin.is_some()
                    && let Some(group) = self.layout.group_of(&id).map(|g| g.id.clone())
                {
                    let target = (self.layout.grid.width * 0.36).clamp(360., 520.);
                    let width = geometry::group_bounds(&self.layout).get(&group).map_or(target, |b| b.width);
                    // Grown into the group to its right, so the documents keep their half.
                    if (width - target).abs() > 1. {
                        self.resize_edge(&group, Edge::Right, target - width, window, cx);
                    }
                }
                id
            }
            "outline" | "calendar" => {
                let right = self
                    .layout
                    .groups()
                    .iter()
                    .find(|g| {
                        g.views.iter().any(|v| self.layout.panels.get(v).is_some_and(|p| p.kind == "outline" || p.kind == "calendar"))
                    })
                    .map(|g| g.id.clone());
                if let Some(right) = right {
                    if !self.show_group(&right, cx) {
                        return None;
                    }
                    self.add(pane, Some(&right), None, false, window, cx)
                } else {
                    self.maximized = None;
                    let active = self.active_group();
                    let id = self.add(pane, active.as_deref(), None, false, window, cx);
                    let width = (self.layout.grid.width * 0.4).min(300.).max(180.);
                    if let Some(layout) = geometry::dock_right_tool(&self.layout, &id, width) {
                        self.apply_geometry(layout, window, cx);
                    }
                    id
                }
            }
            _ => {
                let tools = self
                    .layout
                    .groups()
                    .iter()
                    .find(|g| {
                        g.views.iter().any(|v| {
                            self.layout
                                .panels
                                .get(v)
                                .is_some_and(|p| matches!(p.kind.as_str(), "files" | "search" | "bookmarks" | "recent"))
                        })
                    })
                    .map(|g| g.id.clone());
                if let Some(tools) = &tools
                    && !self.show_group(tools, cx)
                {
                    return None;
                }
                match tools {
                    Some(tools) => self.add(pane, Some(&tools), None, false, window, cx),
                    None => {
                        let active = self.active_group();
                        self.maximized = None;
                        let id = self.add(pane, active.as_deref(), active.as_ref().map(|_| Edge::Left), false, window, cx);
                        if let Some(group) = self.layout.group_of(&id).map(|g| g.id.clone()) {
                            let width = geometry::group_bounds(&self.layout).get(&group).map_or(240., |b| b.width);
                            if width > 240. {
                                self.resize_edge(&group, Edge::Right, 240. - width, window, cx);
                            }
                        }
                        id
                    }
                }
            }
        };
        self.persist();
        self.focus_pane(&id, window, cx);
        Some(id)
    }

    /// `patch(id, state)` for a tool already open: the descriptor and its view.
    fn patch_tool(&mut self, id: &str, state: &Map<String, Value>, window: &mut Window, cx: &mut Context<Self>) {
        if state.is_empty() {
            return;
        }
        if let Some(pane) = self.layout.panels.get_mut(id) {
            for (key, value) in state {
                pane.state.insert(key.clone(), value.clone());
            }
        }
        if let Some(ToolView::Search(search)) = self.tool(id) {
            let state = state.clone();
            search.update(cx, |search, cx| search.apply_state(&state, window, cx));
        }
        self.patch_organize(id, state, cx);
        self.patch_feeds(id, state, cx);
        self.patch_tutor(id, state, window, cx);
        self.persist();
    }

    /// What a tool view asked for.
    pub(super) fn tool_event(&mut self, pane: &str, event: &ToolEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            ToolEvent::State(patch) => {
                if let Some(descriptor) = self.layout.panels.get_mut(pane) {
                    for (key, value) in patch {
                        descriptor.state.insert(key.clone(), value.clone());
                    }
                    self.persist();
                }
            }
            ToolEvent::OpenNote { path, options } => {
                let path = self.vault.join(path);
                self.open_note(&path, Some(pane), *options, None, false, window, cx);
            }
            ToolEvent::OpenAt { path, offset, options } => {
                let path = self.vault.join(path);
                self.open_note(&path, Some(pane), *options, Some(*offset), false, window, cx);
            }
            ToolEvent::OpenLink { from, target, options } => self.open_link(from, target, *options, Some(pane), window, cx),
            ToolEvent::Jump { pane: note, position, focus } => self.jump_to(note, *position, *focus, pane, window, cx),
            ToolEvent::OpenDaily { day, options, path } => match path {
                Some(path) => {
                    let path = self.vault.join(path);
                    self.open_note(&path, Some(pane), *options, None, false, window, cx);
                }
                None => {
                    let request = CreateRequest {
                        day: Some(day.clone()),
                        ..CreateRequest::new(CreateKind::Period(note_model::creation::PeriodKind::Daily))
                    };
                    self.create_note(request, Some(pane.to_owned()), None, window, cx);
                }
            },
            ToolEvent::Periodic { kind, day } => {
                let request = CreateRequest { day: Some(day.clone()), ..CreateRequest::new(CreateKind::Period(*kind)) };
                self.create_note(request, Some(pane.to_owned()), None, window, cx);
            }
            ToolEvent::CreatePage(title) => self.create_page(title, Some(pane), window, cx),
            ToolEvent::ActivateTab { workspace, pane } => {
                self.close_palette(window, cx);
                // A tab in another workspace: that workspace shows first.
                if *workspace != self.spaces.model.active && !self.switch_workspace(workspace, window, cx) {
                    return;
                }
                self.reveal_tab(pane, window, cx);
            }
            ToolEvent::OpenUrl(url) => {
                // The palette's chats open as links to them (`brain-chat:`).
                if !self.open_chat_link(url, window, cx) {
                    self.open_web(url, browser_data::Transition::Typed, Some(pane), window, cx);
                }
            }
            ToolEvent::Launch(id) => {
                if let Some(applet) = crate::launcher::applets::APPLETS.iter().find(|a| a.id == *id) {
                    crate::launcher::recent::used(applet.id, cx);
                    self.launch_into(None, applet.action, window, cx);
                }
            }
            ToolEvent::Close => self.close_palette(window, cx),
        }
    }

    /// `jumpToPosition(pane, position, focus)`: the heading at the top of its
    /// note view; with `focus` the note view takes focus and becomes active.
    fn jump_to(&mut self, note: &str, position: usize, focus: bool, from: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(PaneContent::Note(view)) = self.contents.get(note) else { return };
        let view = view.clone();
        let editor = view.read(cx).editor();
        let visible = self.layout.group_of(note).is_some_and(|g| self.is_group_visible(&g.id) && g.active_view.as_deref() == Some(note));
        editor.update(cx, |editor, cx| editor.navigate_to(position as u32, window, cx));
        if focus || !visible {
            if let Some(group) = self.layout.group_of(note).map(|g| g.id.clone()) {
                self.show_group(&group, cx);
            }
            self.activate(note, focus, window, cx);
        }
        if !focus && let Some(view) = self.tool(from) {
            view.focus(window, cx);
        }
    }

    /// Opens a page by a link target written in `from` (`openLink`, a tag
    /// with no note): the vault index resolves it as note links resolve;
    /// an unresolved page is created in the inbox (`createReferencedPage`).
    /// Before the index's first scan this waits for it off the UI thread,
    /// so a click never creates a page that exists.
    pub(super) fn open_link(
        &mut self,
        from: &str,
        target: &str,
        options: LinkOptions,
        origin: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = crate::index::of(&self.vault);
        let (from, raw, origin) = (from.to_owned(), target.to_owned(), origin.map(str::to_owned));
        let task = cx.background_executor().spawn(async move { (index.link(&from, &raw), raw) });
        cx.spawn_in(window, async move |this, cx| {
            let (result, raw) = task.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                // As a note's link opens (a heading or block fragment shown).
                Ok(destination) => {
                    this.follow_destination(destination, origin.as_deref(), options, window, cx);
                }
                Err(error) if error.code == "NOT_FOUND" => match crate::index::create_referenced_page(&this.vault, &raw) {
                    Ok(Some(path)) => {
                        let relative = path.strip_prefix(&this.vault).unwrap_or(&path).to_string_lossy().into_owned();
                        crate::index::of(&this.vault).touched([relative]);
                        if let Some(id) =
                            this.open_note(&path, origin.as_deref(), LinkOptions { keep: true, ..options }, None, false, window, cx)
                        {
                            this.focus_pane(&id, window, cx);
                        }
                    }
                    Ok(None) => this.show_status(error.message, cx),
                    Err(message) => this.show_status(message, cx),
                },
                Err(error) => this.show_status(error.message, cx),
            });
        })
        .detach();
    }

    /// A link menu's Open in new tab (`side`: Open beside). A lesson's note
    /// gets a Learn pane of its own on its page (Learn is otherwise one pane,
    /// reused, so a plain click or a ⌘-click stays in it); anything else
    /// opens as a kept tab or beside, as `open_link` does.
    pub(super) fn open_link_separately(
        &mut self,
        from: &str,
        target: &str,
        side: bool,
        origin: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options =
            if side { LinkOptions { side: true, ..Default::default() } } else { LinkOptions { keep: true, ..Default::default() } };
        let index = crate::index::of(&self.vault);
        let (from_owned, raw) = (from.to_owned(), target.to_owned());
        let task = cx.background_executor().spawn(async move { index.link(&from_owned, &raw).ok() });
        let (from, target, origin) = (from.to_owned(), target.to_owned(), origin.map(str::to_owned));
        cx.spawn_in(window, async move |this, cx| {
            let destination = task.await;
            let _ = this.update_in(cx, |this, window, cx| match destination {
                Some(vault_index::links::Destination::Note { path, .. }) if this.is_learn_note(&path) => {
                    this.open_learn_pane(&path, origin.as_deref(), side, window, cx);
                }
                _ => this.open_link(&from, &target, options, origin.as_deref(), window, cx),
            });
        })
        .detach();
    }

    /// A lesson's note (a lesson, atom, test or assignment) under `Learning/`, which opens in Learn.
    pub(super) fn is_learn_note(&self, path: &str) -> bool {
        path.starts_with(&format!("{}/", learn::FOLDER))
            && std::fs::read_to_string(self.vault.join(path)).is_ok_and(|text| learn::is_learn_note(&text))
    }

    /// `workspace.create(title)`: a page named `title` in the inbox, with the
    /// new-note properties, opened kept. An existing page just opens.
    pub fn create_page(&mut self, title: &str, from: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let root = self.vault.clone();
        let inbox = vault_ops::creation::workspace_settings(&root).map(|s| s.inbox).unwrap_or_else(|_| "01 Inbox".into());
        let relative = if inbox.is_empty() { format!("{title}.md") } else { format!("{inbox}/{title}.md") };
        let path = root.join(&relative);
        if !path.exists() {
            let text = vault_ops::settings::new_note_text(&root, chrono::Local::now().date_naive());
            let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| {
                use std::io::Write as _;
                std::fs::OpenOptions::new().write(true).create_new(true).open(&path).and_then(|mut f| f.write_all(text.as_bytes()))
            });
            if let Err(error) = written {
                self.show_status(format!("Could not create {relative}: {error}"), cx);
                return;
            }
            crate::index::of(&root).touched([relative.clone()]);
            log::info!("tools: created page {relative}");
        }
        if let Some(id) = self.open_note(&path, from, LinkOptions { keep: true, ..Default::default() }, None, false, window, cx) {
            self.focus_pane(&id, window, cx);
        }
    }

    /// Shows a folder in Files (a folder bookmark's click).
    pub(super) fn reveal_in_files(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_files(window, cx);
        if let Some(explorer) = self.first_files() {
            explorer.update(cx, |explorer, cx| explorer.reveal(path, cx));
        }
    }

    /// `activateTab(id)`: an open tab, its group shown and un-maximized.
    fn reveal_tab(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.layout.group_of(id).map(|g| g.id.clone()) else { return };
        if self.hidden_by_maximize(&group) {
            self.maximized = None;
        }
        self.show_group(&group, cx);
        self.activate(id, true, window, cx);
    }

    /// The tabs the palette's Open tabs lists: every workspace whose tabs
    /// are known (shown, visited or prepared), without reading a file.
    fn open_tabs(&self) -> TabList {
        let mut list = TabList::default();
        for (entry, tabs) in self.every_workspace_tabs() {
            let current = entry.id == self.spaces.model.active;
            list.workspaces.push(WorkspaceInfo {
                id: entry.id.clone(),
                name: entry.name.clone(),
                mark: entry.mark(),
                current,
                loaded: tabs.is_some(),
            });
            for tab in tabs.into_iter().flatten() {
                list.tabs.push(OpenTab {
                    id: tab.pane,
                    workspace: entry.id.clone(),
                    title: tab.title,
                    path: tab.resource,
                    kind: tab.kind,
                    pane: tab.group,
                    hidden: tab.hidden,
                    active: tab.active,
                    unloaded: !tab.built,
                    viewed: tab.viewed,
                    dirty: tab.dirty,
                    favicon: tab.favicon,
                });
            }
        }
        list
    }

    /// ⌘K and ⇧⌘K from the workspace: opens the palette in that scope.
    pub fn open_palette(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        log::debug!("tools: palette shortcut ({mode:?})");
        if let Some(open) = palette::current(window, cx) {
            open.update(cx, |palette, cx| palette.shortcut(mode, window, cx));
            return;
        }
        let Some(layer) = palette::layer(window, cx) else { return };
        // What the focused pane can run, read before the palette takes the
        // focus (the Commands scope's list).
        let available: std::collections::HashSet<&'static str> = window.available_actions(cx).iter().map(|a| a.name()).collect();
        let origin = window.focused(cx);
        let closed: Vec<crate::tools::commands::ClosedRow> = self
            .recently_closed()
            .map(|c| crate::tools::commands::ClosedRow { title: c.title.clone(), kind: c.pane.kind.clone() })
            .collect();
        let commands = cx.new(|cx| crate::tools::commands::CommandsView::new(available, origin, closed, window, cx));
        let vault = self.vault.clone();
        let remembered = cx.try_global::<PaletteMemory>().filter(|m| m.vault == vault).map(|m| m.state.clone()).unwrap_or_default();
        let drafts = self.drafts_source(cx);
        let search = cx.new(|cx| LensSearch::new(vault.clone(), &remembered, window, cx));
        search.update(cx, |search, cx| search.set_drafts(drafts, cx));
        let workspace = cx.entity().downgrade();
        let source: palette::TabSource = Rc::new(move |cx: &App| workspace.upgrade().map(|w| w.read(cx).open_tabs()).unwrap_or_default());
        let scope = Scope::from_id(remembered.get("tabScope").and_then(Value::as_str).unwrap_or(""));
        let list = self.open_tabs();
        let tabs = cx.new(|cx| OpenTabsView::new(vault.clone(), source, list, scope, window, cx));
        let entity = cx.new(|cx| SearchPalette::new(mode, search, tabs, commands, cx));
        let origin = self.active_pane().unwrap_or_default();
        let subscription =
            cx.subscribe_in(&entity, window, move |this, _, event: &ToolEvent, window, cx| this.tool_event(&origin, event, window, cx));
        // Held by the palette's layer through the subscription's lifetime.
        PALETTE_SUBSCRIPTION.with(|cell| *cell.borrow_mut() = Some(subscription));
        layer.update(cx, |layer, cx| {
            layer.palette = Some(entity.clone());
            cx.notify();
        });
        SearchPalette::focus_entity(&entity, window, cx);
        log::info!("tools: palette opened ({mode:?})");
    }

    /// Closes the palette, keeping only its tab scope for the session, and
    /// gives focus back to the active pane.
    pub fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(layer) = palette::layer(window, cx) else { return };
        let Some(open) = layer.update(cx, |layer, cx| {
            cx.notify();
            layer.palette.take()
        }) else {
            return;
        };
        // The search starts empty each time it opens (Macklin, October 22,
        // 2026: "closing then re-opening the search should clear its
        // query/state"); only the tab scope is kept.
        let mut state = Map::new();
        let scope = open.read(cx).tabs.read(cx).scope();
        state.insert("tabScope".into(), Value::String(scope.id().to_owned()));
        let vault = self.vault.clone();
        cx.set_global(PaletteMemory { vault, state });
        PALETTE_SUBSCRIPTION.with(|cell| *cell.borrow_mut() = None);
        // Its blur goes with it.
        ::ui::forget_modal_frame(palette::FRAME, window, cx);
        cx.notify();
        if let Some(active) = self.active_pane() {
            self.focus_pane(&active, window, cx);
        } else {
            window.focus(&self.focus_handle, cx);
        }
    }

    pub(super) fn on_search_notes(&mut self, _: &palette::SearchNotes, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette(Mode::All, window, cx);
    }

    pub(super) fn on_search_tabs(&mut self, _: &palette::SearchTabs, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette(Mode::Tabs, window, cx);
    }

    pub(super) fn on_open_commands(&mut self, _: &palette::OpenCommands, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette(Mode::Commands, window, cx);
    }

    /// The palette's Commands mode in `scope`: Recently closed (`Space d U`),
    /// or the Artboard's commands (its ⇧⌘P).
    pub fn open_commands_scope(&mut self, scope: crate::tools::commands::Scope, window: &mut Window, cx: &mut Context<Self>) {
        if palette::current(window, cx).is_none() {
            self.open_palette(Mode::Commands, window, cx);
        }
        if let Some(open) = palette::current(window, cx) {
            open.update(cx, |palette, cx| palette.show_commands(scope, window, cx));
        }
    }

    pub(super) fn on_recently_closed(&mut self, _: &palette::RecentlyClosed, window: &mut Window, cx: &mut Context<Self>) {
        self.open_commands_scope(crate::tools::commands::Scope::Closed, window, cx);
    }

    /// ⌘O: the palette's search, scoped to notes and files.
    pub(super) fn on_quick_open(&mut self, _: &palette::QuickOpen, window: &mut Window, cx: &mut Context<Self>) {
        if palette::current(window, cx).is_none() {
            self.open_palette(Mode::All, window, cx);
        }
        if let Some(open) = palette::current(window, cx) {
            open.update(cx, |palette, cx| palette.quick_open(window, cx));
        }
    }
}

thread_local! {
    /// The open palette's subscription to its events (one palette at a time).
    static PALETTE_SUBSCRIPTION: std::cell::RefCell<Option<Subscription>> = const { std::cell::RefCell::new(None) };
}
