//! The launcher in the workspace, and note creation's entry points: what
//! the Electron app's `openNewTab`, `openTool(kind, state, from)`,
//! `openNote(path, options, from)` for a launcher origin, and App.tsx's
//! `create`, `startNew` and shortcuts do (src/workspace/docking.ts,
//! src/App.tsx).
//!
//! - A new tab is the launcher popup (`launcher_popup`); choosing an
//!   applet there opens it as a new tab in the group the popup came from,
//!   even when it is open elsewhere (`launch_into`). Neither creates files.
//! - A `launcher` pane is left where a group needs something to show (a
//!   group a file operation emptied, a new workspace, restored layouts);
//!   choosing a tool there replaces the launcher in its own tab and group
//!   (same pane id). Settings and Open vault leave it.
//! - New note (⌘N, the launcher) makes a unique note at once, or opens the
//!   creation dialog when `newNoteMode` is `named`; ⇧⌘N opens the dialog;
//!   Daily note (⇧⌘D, the launcher) opens or creates today's.
//! - Creation runs on a background thread (`vault_ops::creation`). The note
//!   then opens kept, in Write, with the caret at the template's first
//!   cursor or the end: in place of the launcher it came from, else as a new
//!   tab of the document group. An existing periodic note opens as it is.

use super::{PaneContent, PaneWorkspace};
use crate::launcher::applets::Action;
use crate::launcher::{self, LauncherEvent, LauncherPane};
use gpui_kit::*;
use pane_layout::geometry::{self, Edge};
use pane_layout::layout::PaneDescriptor;
use std::time::Instant;
use vault_ops::creation::{CreateKind, CreateRequest, Created};

#[cfg(target_os = "macos")]
pub mod check;

actions!(pane_workspace, [NewNote, NewNoteOptions, DailyNote, InsertTemplate]);

/// ⌘N, ⇧⌘N and ⇧⌘D, in the workspace's context (the Files explorer keeps
/// its own ⌘N, New note in the selected folder, as Electron's does).
pub fn init(cx: &mut App) {
    let c = Some(super::CONTEXT);
    cx.bind_keys([
        KeyBinding::new("cmd-n", NewNote, c),
        KeyBinding::new("cmd-shift-n", NewNoteOptions, c),
        KeyBinding::new("cmd-shift-d", DailyNote, c),
        KeyBinding::new("cmd-shift-t", InsertTemplate, c),
    ]);
}

/// File operations make the workspace busy too (`task` in
/// use-workspace.ts runs them): the launcher's tiles and ⌘N wait for them.
/// Observed from the app, so the workspace isn't updated on the explorer's
/// every change.
pub(super) fn watch_busy(explorer: &Entity<crate::explorer::Explorer>, cx: &mut App) -> Subscription {
    App::observe(cx, explorer, |explorer, cx| {
        let busy = explorer.read(cx).busy();
        launcher::set_files_busy(busy, cx);
    })
}

/// The outcome of a creation, for the dialog that asked.
pub type Done = Box<dyn FnOnce(Result<(), String>, &mut Window, &mut App)>;

/// When the last creation started and when its note showed, for the
/// off-screen check.
pub static LAST_CREATION: std::sync::Mutex<Option<(std::time::Duration, std::time::Duration)>> = std::sync::Mutex::new(None);

impl PaneWorkspace {
    /// A launcher pane's view: sized to its group, so its first frame lays
    /// out at its final columns.
    pub(super) fn mount_launcher(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> (PaneContent, Vec<Subscription>) {
        let width = self
            .layout
            .group_of(id)
            .and_then(|group| geometry::group_bounds(&self.layout).get(&group.id).copied())
            .map_or(800., |bounds| bounds.width as f32);
        let launcher = cx.new(|cx| LauncherPane::new(width, window, cx));
        let pane_id = id.to_owned();
        let subscription = cx.subscribe_in(&launcher, window, move |this, _, event: &LauncherEvent, window, cx| match event {
            LauncherEvent::Launch(action) => this.launch(&pane_id, *action, window, cx),
            LauncherEvent::Dismiss => {}
        });
        (PaneContent::Launcher(launcher), vec![subscription])
    }

    /// The launcher of a pane, if it is one.
    pub fn launcher(&self, id: &str) -> Option<Entity<LauncherPane>> {
        match self.contents.get(id) {
            Some(PaneContent::Launcher(launcher)) => Some(launcher.clone()),
            _ => None,
        }
    }

    /// `openNewTab` (the header's +, ⌘T, Workspace views → New tab): the
    /// launcher popup, or the address bar as chosen in Settings → Web pages
    /// or from the +'s menu. The tab opens once something is chosen.
    pub fn open_new_tab(&mut self, group: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let group = group.map(str::to_owned).or_else(|| self.active_group());
        let workspace = cx.entity().downgrade();
        if crate::browsing::settings::new_tab_opens_page() {
            super::address_bar::open(workspace, group, window, cx);
        } else {
            let started = Instant::now();
            super::launcher_popup::open(workspace, group, window, cx);
            log::info!("launcher: popup opened in {:.2} ms", started.elapsed().as_secs_f64() * 1000.);
        }
    }

    /// A launcher tab in a group, focused on its search field: what fills a
    /// group that needs something to show.
    pub fn open_launcher_tab(&mut self, group: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let started = Instant::now();
        let group = group.map(str::to_owned).or_else(|| self.active_group());
        let id = self.add(PaneDescriptor::new("launcher"), group.as_deref(), None, false, window, cx);
        self.focus_pane(&id, window, cx);
        log::info!("launcher: new tab in {:.2} ms", started.elapsed().as_secs_f64() * 1000.);
        Some(id)
    }

    /// An applet chosen in the launcher popup: a new tab in `group` (or the
    /// active group), as a launcher tab there would have become.
    pub(super) fn launch_into(&mut self, group: Option<&str>, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let group = group.filter(|g| self.layout.group(g).is_some()).map(str::to_owned).or_else(|| self.active_group());
        let new_tab = |this: &mut Self, pane: PaneDescriptor, window: &mut Window, cx: &mut Context<Self>| {
            if let Some(group) = &group {
                this.show_group(group, cx);
            }
            let id = this.add(pane, group.as_deref(), None, false, window, cx);
            this.focus_pane(&id, window, cx);
        };
        // What opens beside the active pane opens in the popup's group.
        if let Some(active) = group.as_ref().and_then(|g| self.layout.group(g)).and_then(|g| g.active_view.clone())
            && self.active_pane().as_deref() != Some(active.as_str())
        {
            self.activate(&active, true, window, cx);
        }
        match action {
            Action::Files => new_tab(self, PaneDescriptor::new("files"), window, cx),
            Action::Books => new_tab(self, PaneDescriptor::new("ebooks"), window, cx),
            Action::Tool { kind, mode } => {
                let mut pane = PaneDescriptor::new(kind);
                pane.state = mode.map(|mode| crate::tools::patch("mode", serde_json::Value::String(mode.into()))).unwrap_or_default();
                new_tab(self, pane, window, cx);
            }
            Action::WebPage => super::address_bar::open(cx.entity().downgrade(), group, window, cx),
            Action::NewNote => self.new_note(None, window, cx),
            Action::DailyNote => self.daily_note(None, window, cx),
            Action::Settings => crate::settings_dialog::open(cx),
            Action::ImportBrowserData => crate::browsing::import_dialog::open(cx.entity().downgrade(), window, cx),
            Action::OpenVault => self.choose_vault(window, cx),
            Action::Drawing => self.new_drawing(None, window, cx),
            Action::Artboard => self.new_artboard(None, window, cx),
            Action::Library => self.open_library(None, window, cx),
            Action::Code => {
                self.open_code_start(None, window, cx);
            }
            // Another terminal each time, as a tab in the group (Macklin,
            // October 21, 2026: it "just focuses the existing").
            Action::Terminal => {
                let mut pane = PaneDescriptor::new("terminal");
                pane.state = self.terminal_state();
                new_tab(self, pane, window, cx);
                self.persist();
            }
        }
    }

    fn launch(&mut self, from: &str, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::NewNote => self.new_note(Some(from), window, cx),
            Action::DailyNote => self.daily_note(Some(from), window, cx),
            Action::Files => self.replace_pane(from, PaneDescriptor::new("files"), window, cx),
            // The address bar; the page chosen takes the launcher's tab.
            Action::WebPage => super::address_bar::open_in_place(cx.entity().downgrade(), from.to_owned(), window, cx),
            // Deferred inside: the click is still updating this window.
            Action::Settings => crate::settings_dialog::open(cx),
            Action::ImportBrowserData => crate::browsing::import_dialog::open(cx.entity().downgrade(), window, cx),
            Action::OpenVault => self.choose_vault(window, cx),
            Action::Books => self.replace_pane(from, PaneDescriptor::new("ebooks"), window, cx),
            // A board or a library, opened as a note (`applet_host`).
            Action::Drawing => self.new_drawing(Some(from), window, cx),
            Action::Artboard => self.new_artboard(Some(from), window, cx),
            Action::Library => self.open_library(Some(from), window, cx),
            // The Code applet's start page and a terminal (`code_host`, `terminal_host`).
            Action::Code => {
                self.open_code_start(Some(from), window, cx);
            }
            Action::Terminal => {
                self.open_terminal(Some(from), window, cx);
            }
            Action::Tool { kind, mode } => {
                let state = mode.map(|mode| crate::tools::patch("mode", serde_json::Value::String(mode.into()))).unwrap_or_default();
                self.open_tool(kind, state, Some(from), window, cx);
            }
        }
    }

    /// Puts another pane in a pane's place: same id, tab and group, its old
    /// view released (a launcher turning into what it opened).
    pub(super) fn replace_pane(&mut self, id: &str, pane: PaneDescriptor, window: &mut Window, cx: &mut Context<Self>) {
        if !self.layout.panels.contains_key(id) {
            return;
        }
        self.unmount(id, cx);
        self.contents.remove(id);
        self.layout.panels.insert(id.to_owned(), pane);
        self.navigating = true;
        self.activate(id, false, window, cx);
        self.navigating = false;
        self.after_change(window, cx);
        self.visit(id);
        self.focus_pane(id, window, cx);
    }

    /// Whether `from` (or the active pane) is a launcher a plain open fills
    /// (`openNote`'s `replaceable` origin).
    pub(super) fn launcher_origin(&self, from: Option<&str>) -> Option<String> {
        let origin = from.map(str::to_owned).or_else(|| self.active_pane())?;
        (self.pane(&origin)?.kind == "launcher").then_some(origin)
    }

    /// ⌘N and New note: `startNew`.
    pub fn new_note(&mut self, from: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if launcher::busy(cx) {
            return;
        }
        let from = from.map(str::to_owned).or_else(|| self.active_pane());
        match launcher::creation_settings(cx).new_note_mode {
            note_model::creation::NewNoteMode::Unique => self.create_note(CreateRequest::new(CreateKind::Unique), from, None, window, cx),
            note_model::creation::NewNoteMode::Named => self.open_creation_dialog(from, window, cx),
        }
    }

    /// ⇧⌘D and Daily note: today's daily note, opened or created.
    pub fn daily_note(&mut self, from: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if launcher::busy(cx) {
            return;
        }
        let from = from.map(str::to_owned).or_else(|| self.active_pane());
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let request = CreateRequest { day: Some(today), ..CreateRequest::new(CreateKind::Period(note_model::creation::PeriodKind::Daily)) };
        self.create_note(request, from, None, window, cx);
    }

    /// ⇧⌘N: New note options.
    pub fn open_creation_dialog(&mut self, from: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let from = from.or_else(|| self.active_pane());
        let workspace = cx.entity().downgrade();
        let vault = self.vault.clone();
        crate::launcher::creation_dialog::open(vault, workspace, from, None, window, cx);
    }

    /// ⇧⌘T: Insert template into the active note (else the note last
    /// focused), which must be in Write or source mode.
    pub fn open_insert_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.active_pane().filter(|id| self.pane(id).is_some_and(|p| p.kind == "note")).or_else(|| self.focused_note.clone());
        let Some((pane, note)) = target.and_then(|id| match self.contents.get(&id) {
            Some(PaneContent::Note(note)) => Some((id, note.clone())),
            _ => None,
        }) else {
            return;
        };
        if !note.read(cx).can_insert_template() {
            self.show_status("Switch this note to Write mode to insert a template.", cx);
            return;
        }
        let title = note.read(cx).note_title();
        let workspace = cx.entity().downgrade();
        let insert = crate::launcher::creation_dialog::InsertTarget { pane, title };
        crate::launcher::creation_dialog::open(self.vault.clone(), workspace, None, Some(insert), window, cx);
    }

    /// Inserts a rendered template into a note pane (the dialog's Insert
    /// template).
    pub fn insert_template(&mut self, pane: &str, rendered: &note_model::creation::templater::RenderedTemplate, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let Some(PaneContent::Note(note)) = self.contents.get(pane).map(|content| match content {
            PaneContent::Note(note) => PaneContent::Note(note.clone()),
            _ => PaneContent::Missing,
        }) else {
            return Err("The note is no longer open.".into());
        };
        note.update(cx, |note, cx| note.insert_template(rendered, window, cx))
    }

    /// `create(request, from)`: writes the note on a background thread, then
    /// opens it. `done` hears the outcome (the dialog closes or shows the
    /// error); without it an error shows at the workspace's foot.
    pub fn create_note(&mut self, request: CreateRequest, from: Option<String>, done: Option<Done>, window: &mut Window, cx: &mut Context<Self>) {
        let started = Instant::now();
        launcher::set_busy(true, cx);
        let root = self.vault.clone();
        let now = chrono::Local::now().naive_local();
        let task = cx.background_executor().spawn(async move {
            let created = vault_ops::creation::create_configured_note(&root, &request, now);
            // The new note joins the vault index (links, completion) now.
            if let Ok(note) = &created {
                crate::index::of(&root).touched([note.path.clone()]);
            }
            created
        });
        let window_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let created = task.await;
            let written = started.elapsed();
            let _ = window_handle.update(cx, |_, window, cx| {
                launcher::set_busy(false, cx);
                let Some(this) = this.upgrade() else { return };
                match created {
                    Ok(created) => {
                        // The dialog closes first: closing gives focus back
                        // to where it was, and the new note takes it after.
                        if let Some(done) = done {
                            done(Ok(()), window, cx);
                        }
                        this.update(cx, |this, cx| this.open_created(created, from.as_deref(), window, cx));
                    }
                    Err(error) => match done {
                        Some(done) => done(Err(error), window, cx),
                        None => this.update(cx, |this, cx| this.show_status(error, cx)),
                    },
                }
                let shown = started.elapsed();
                *LAST_CREATION.lock().unwrap() = Some((written, shown));
                log::info!("creation: written in {:.1} ms, shown in {:.1} ms", written.as_secs_f64() * 1000., shown.as_secs_f64() * 1000.);
                cx.refresh_windows();
            });
        })
        .detach();
    }

    /// Opens a created (or existing periodic) note as `create` does:
    /// `openNote(path, { keep: true }, from)`, then Write and the caret.
    pub(super) fn open_created(&mut self, created: Created, from: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.vault.join(&created.path);
        let launcher = from.and_then(|from| self.launcher_origin(Some(from)));
        let id = if let Some(launcher) = launcher {
            self.replace_pane(&launcher, PaneDescriptor::note(&created.path, true), window, cx);
            Some(launcher)
        } else if !created.created {
            self.open_note(&path, from, super::LinkOptions { keep: true, ..Default::default() }, None, false, window, cx)
        } else {
            // A new kept tab among the documents (a kept open never reuses
            // the preview), or beside the tools when there are none.
            let group = self.document_group(from);
            let (target, edge) = match &group {
                Some(group) => (Some(group.clone()), None),
                None => (self.active_group(), self.active_group().map(|_| Edge::Right)),
            };
            if let Some(group) = &target {
                self.show_group(group, cx);
            }
            self.maximized = self.maximized.take().filter(|m| Some(m) == target.as_ref());
            self.navigating = true;
            let id = self.add(PaneDescriptor::note(&created.path, true), target.as_deref(), edge, false, window, cx);
            self.navigating = false;
            if edge.is_some() {
                let new_group = self.layout.group_of(&id).map(|g| g.id.clone());
                self.record_split(new_group, target.as_deref());
            }
            self.visit(&id);
            self.persist();
            Some(id)
        };
        let Some(id) = id else { return };
        if created.created {
            if let Some(PaneContent::Note(note)) = self.contents.get(&id) {
                let note = note.clone();
                // `patch(id, { mode: 'write' })`.
                if crate::appearance::settings(cx).default_mode != note_model::settings::DefaultMode::Write {
                    note.update(cx, |note, cx| note.set_view_for_test(crate::editor::ViewMode::Live, cx));
                }
            }
            self.pending_offsets.insert(id.clone(), created.cursor.unwrap_or(created.content.len()));
            self.apply_offset(&id, window, cx);
        }
        self.focus_pane(&id, window, cx);
        self.sync_history(cx);
        cx.notify();
    }

    pub(super) fn on_new_note(&mut self, _: &NewNote, window: &mut Window, cx: &mut Context<Self>) {
        self.new_note(None, window, cx);
    }

    pub(super) fn on_new_note_options(&mut self, _: &NewNoteOptions, window: &mut Window, cx: &mut Context<Self>) {
        self.open_creation_dialog(None, window, cx);
    }

    pub(super) fn on_daily_note(&mut self, _: &DailyNote, window: &mut Window, cx: &mut Context<Self>) {
        self.daily_note(None, window, cx);
    }

    pub(super) fn on_insert_template(&mut self, _: &InsertTemplate, window: &mut Window, cx: &mut Context<Self>) {
        self.open_insert_template(window, cx);
    }
}
