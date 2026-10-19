//! Import from another browser (Settings → Web pages, History → Import
//! from Another Browser…, Applets → Import from another browser).
//!
//! 1. **Choose:** every profile of a browser the app has importers for
//!    (`browser_data::import::discover`, the default first), and each kind
//!    of data with what the profile has of it (the importers' probes, run
//!    off the UI thread). Kinds with nothing to import can't be chosen.
//!    Under Open tabs and workspaces, Zen's spaces with their emoji and tab
//!    counts (`firefox::preview_session`, read from private copies), each
//!    chosen to become a workspace; one imported before says so.
//! 2. **Import:** the registry runs the chosen kinds on a thread of its own,
//!    with a progress line per kind and Cancel. The source browser can stay
//!    open: importers read private copies.
//! 3. **Report:** each kind's result. When open tabs came over, the chosen
//!    spaces become workspaces (`PaneWorkspace::import_zen_spaces`): new
//!    ones are made, ones imported before get only the tabs they lack, and
//!    the report lists both.
//!
//! Re-importing is safe; the report says what was already here.

use super::ui::{self, Pal};
use crate::workspace::{PaneWorkspace, SpacesImported};
use browser_data::import::{DataKind, Decline, ImportEvent, ImportReport, ImportRequest, KindReport, Probe, Registry, SourceProfile};
use browser_data::session::ImportedSession;
use futures::StreamExt as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

actions!(import_dialog, [CloseImport]);

pub fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", CloseImport, Some("ImportDialog"))]);
}

thread_local! {
    static CURRENT: std::cell::RefCell<Option<WeakEntity<ImportDialog>>> = const { std::cell::RefCell::new(None) };
}

/// The open dialog, for verification runs.
pub fn current() -> Option<Entity<ImportDialog>> {
    CURRENT.with(|current| current.borrow().as_ref().and_then(WeakEntity::upgrade))
}

/// Opens the dialog over `window`.
pub fn open(workspace: WeakEntity<PaneWorkspace>, window: &mut Window, cx: &mut App) {
    let handle = window.window_handle();
    let dialog = cx.new(|cx| ImportDialog::new(workspace, handle, cx));
    CURRENT.with(|current| *current.borrow_mut() = Some(dialog.downgrade()));
    let c = crate::appearance::colors(cx);
    let (pane, border, text) = (c[note_model::palette::Var::Pane], c[note_model::palette::Var::ControlBorder], c[note_model::palette::Var::Text]);
    let view = dialog.clone();
    window.open_dialog(cx, move |surface, _, _| surface.w(px(520.)).p(px(28.)).bg(pane).border_1().border_color(border).rounded(px(12.)).text_color(text).close_button(false).keyboard(false).child(view.clone()));
    let handle = dialog.read(cx).focus_handle.clone();
    window.focus(&handle, cx);
}

#[derive(Clone, Debug)]
pub enum Stage {
    Choose,
    Running,
    Done(ImportReport),
}

pub struct ImportDialog {
    workspace: WeakEntity<PaneWorkspace>,
    /// The window it's over, for making workspaces once the import is done.
    window: AnyWindowHandle,
    registry: Registry,
    profiles: Vec<SourceProfile>,
    selected: usize,
    /// What the chosen profile has, once probed.
    probes: Option<Vec<(DataKind, Probe)>>,
    chosen: HashSet<DataKind>,
    pub stage: Stage,
    progress: HashMap<DataKind, (u64, Option<u64>)>,
    finished: Vec<KindReport>,
    running: Option<DataKind>,
    cancel: Arc<AtomicBool>,
    /// The profile's open tabs as Choose lists them (read before importing),
    /// and the spaces chosen to become workspaces.
    preview: Option<ImportedSession>,
    spaces: HashSet<String>,
    /// The imported tabs, once imported, and the workspaces made from them.
    session: Option<ImportedSession>,
    pub workspaces: Option<SpacesImported>,
    serial: u64,
    pub focus_handle: FocusHandle,
}

impl ImportDialog {
    fn new(workspace: WeakEntity<PaneWorkspace>, window: AnyWindowHandle, cx: &mut Context<Self>) -> Self {
        let registry = super::import::registry();
        let profiles: Vec<SourceProfile> = browser_data::import::discover(&super::import_home()).into_iter().filter(|p| registry.supports(p.browser.family)).collect();
        let mut this = ImportDialog {
            workspace,
            window,
            registry,
            profiles,
            selected: 0,
            probes: None,
            chosen: HashSet::new(),
            stage: Stage::Choose,
            progress: HashMap::new(),
            finished: Vec::new(),
            running: None,
            cancel: Arc::new(AtomicBool::new(false)),
            preview: None,
            spaces: HashSet::new(),
            session: None,
            workspaces: None,
            serial: 0,
            focus_handle: cx.focus_handle(),
        };
        this.probe(cx);
        this
    }

    /// The profiles offered, for verification runs.
    pub fn profiles(&self) -> &[SourceProfile] {
        &self.profiles
    }

    /// The probes shown, for verification runs.
    pub fn probes(&self) -> Option<&[(DataKind, Probe)]> {
        self.probes.as_deref()
    }

    /// The spaces Choose lists (name, tabs, chosen), for verification runs.
    pub fn spaces_for_test(&self) -> Vec<(String, usize, bool)> {
        self.preview.as_ref().map(|s| s.spaces.iter().map(|space| (space.name.clone(), space.tabs.len(), self.spaces.contains(&space.id))).collect()).unwrap_or_default()
    }

    fn select_profile(&mut self, index: usize, cx: &mut Context<Self>) {
        if index != self.selected && index < self.profiles.len() {
            self.selected = index;
            self.probe(cx);
        }
    }

    fn probe(&mut self, cx: &mut Context<Self>) {
        self.probes = None;
        self.chosen.clear();
        self.preview = None;
        self.spaces.clear();
        let Some(profile) = self.profiles.get(self.selected).cloned() else { return };
        self.serial += 1;
        let serial = self.serial;
        let registry = self.registry.clone();
        let task = cx.background_executor().spawn(async move { registry.available(&profile) });
        cx.spawn(async move |this, cx| {
            let probes = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.serial != serial {
                    return;
                }
                this.chosen = probes.iter().filter(|(_, probe)| probe.available()).map(|(kind, _)| *kind).collect();
                let tabs = probes.iter().any(|(kind, probe)| *kind == DataKind::OpenTabs && probe.available());
                this.probes = Some(probes);
                if tabs {
                    this.preview_spaces(serial, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Reads the profile's open tabs (private copies, off the UI thread) to
    /// list its spaces; every one is chosen to start with.
    fn preview_spaces(&mut self, serial: u64, cx: &mut Context<Self>) {
        let Some(profile) = self.profiles.get(self.selected).cloned() else { return };
        let task = cx.background_executor().spawn(async move { browser_data::import::firefox::preview_session(&profile) });
        cx.spawn(async move |this, cx| {
            let preview = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.serial != serial {
                    return;
                }
                match preview {
                    Ok(Some(session)) => {
                        this.spaces = session.spaces.iter().map(|s| s.id.clone()).collect();
                        this.preview = Some(session);
                    }
                    Ok(None) => {}
                    Err(error) => log::warn!("import: can’t list the open tabs’ spaces: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_space(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.spaces.remove(id) {
            self.spaces.insert(id.to_owned());
        }
        cx.notify();
    }

    /// The workspace a space was imported as before, if any (its mark and name).
    fn imported_before(&self, session: &ImportedSession, space: &str, cx: &App) -> Option<(String, String)> {
        let source = format!("{}#{space}", session.source);
        let ws = self.workspace.upgrade()?;
        let entry = ws.read(cx).workspaces().by_source(&source)?;
        Some((entry.mark(), entry.name.clone()))
    }

    fn toggle(&mut self, kind: DataKind, cx: &mut Context<Self>) {
        if !self.chosen.remove(&kind) {
            self.chosen.insert(kind);
        }
        cx.notify();
    }

    /// Starts the import of the chosen kinds.
    pub fn start(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.stage, Stage::Choose) || self.chosen.is_empty() {
            return;
        }
        let Some(profile) = self.profiles.get(self.selected).cloned() else { return };
        let request = ImportRequest { profile, kinds: self.chosen.iter().copied().collect() };
        self.stage = Stage::Running;
        self.cancel = Arc::new(AtomicBool::new(false));
        let (sender, mut receiver) = futures::channel::mpsc::unbounded::<Result<ImportEvent, ImportReport>>();
        let (registry, cancel) = (self.registry.clone(), self.cancel.clone());
        std::thread::Builder::new()
            .name("browser-import".into())
            .spawn(move || {
                let events = sender.clone();
                let report = registry.run(&request, &move |event| drop(events.unbounded_send(Ok(event))), &cancel, &Decline);
                let _ = sender.unbounded_send(Err(report));
            })
            .expect("start the import");
        cx.spawn(async move |this, cx| {
            while let Some(message) = receiver.next().await {
                let finished = this.update(cx, |this, cx| {
                    let finished = match message {
                        Ok(ImportEvent::Started(kind)) => {
                            this.running = Some(kind);
                            false
                        }
                        Ok(ImportEvent::Progress { kind, done, total }) => {
                            this.progress.insert(kind, (done, total));
                            false
                        }
                        Ok(ImportEvent::Finished(report)) => {
                            this.finished.push(report);
                            false
                        }
                        Err(report) => {
                            this.finish(report, cx);
                            true
                        }
                    };
                    cx.notify();
                    finished
                });
                if finished.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn finish(&mut self, report: ImportReport, cx: &mut Context<Self>) {
        self.running = None;
        let tabs = report.kinds.iter().any(|k| k.kind == DataKind::OpenTabs && k.result.is_ok());
        let key = report.profile.key();
        self.stage = Stage::Done(report);
        if tabs {
            let store = super::store();
            let task = cx.background_executor().spawn(async move { store.session(&key).ok().flatten() });
            cx.spawn(async move |this, cx| {
                let session = task.await;
                let _ = this.update(cx, |this, cx| {
                    this.session = session;
                    this.make_workspaces(cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.stage {
            Stage::Running => {
                self.cancel.store(true, Ordering::Relaxed);
                cx.notify();
            }
            _ => self.close(window, cx),
        }
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.stage, Stage::Running) {
            return;
        }
        CURRENT.with(|current| *current.borrow_mut() = None);
        window.close_dialog(cx);
    }

    /// Chooses which kinds to import, for verification runs.
    pub fn choose_kinds_for_test(&mut self, kinds: &[DataKind]) {
        self.chosen = kinds.iter().copied().collect();
    }

    /// Chooses which spaces become workspaces, for verification runs.
    pub fn choose_spaces_for_test(&mut self, names: &[&str]) {
        if let Some(session) = &self.preview {
            self.spaces = session.spaces.iter().filter(|s| names.contains(&s.name.as_str())).map(|s| s.id.clone()).collect();
        }
    }

    /// Once the open tabs are imported: the chosen spaces become workspaces
    /// (after this update, as the workspace may be updating the dialog).
    fn make_workspaces(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else { return };
        let chosen: Vec<String> = session.spaces.iter().filter(|s| self.spaces.contains(&s.id)).map(|s| s.id.clone()).collect();
        if chosen.is_empty() {
            return;
        }
        let (workspace, handle, dialog) = (self.workspace.clone(), self.window, cx.entity().downgrade());
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let report = workspace.update(cx, |workspace, cx| workspace.import_zen_spaces(&session, &chosen, window, cx)).ok();
                let _ = dialog.update(cx, |dialog, cx| {
                    dialog.workspaces = report;
                    cx.notify();
                });
            });
        });
    }

    fn render_choose(&self, pal: &Pal, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let entity = cx.entity().downgrade();
        let labels: Vec<(String, bool)> = self
            .profiles
            .iter()
            .enumerate()
            .map(|(i, p)| (if p.default { format!("{} (default)", p.label()) } else { p.label() }, i == self.selected))
            .collect();
        let label = labels.get(self.selected).map(|(l, _)| l.clone()).unwrap_or_default();
        out.push(
            ui::labelled(
                "From",
                ui::select(
                    "import-profile",
                    label,
                    labels,
                    move |index, cx| {
                        let _ = entity.update(cx, |this, cx| this.select_profile(index, cx));
                    },
                    pal,
                ),
                pal,
            )
            .into_any_element(),
        );
        let kinds: AnyElement = match &self.probes {
            None => div().py(px(8.)).text_color(pal.muted).child("Looking at the profile…").into_any_element(),
            Some(probes) => div()
                .flex()
                .flex_col()
                .children(probes.iter().map(|(kind, probe)| {
                    let kind = *kind;
                    let (enabled, detail) = match probe {
                        Probe::Available { detail } => (true, detail.clone()),
                        Probe::Unavailable(reason) => (false, Some(reason.clone())),
                    };
                    ui::checkbox(SharedString::from(format!("import-kind-{}", kind.id())), kind.label(), detail, enabled && self.chosen.contains(&kind), enabled, pal)
                        .when(enabled, |d| d.on_click(cx.listener(move |this, _, _, cx| this.toggle(kind, cx))))
                        .into_any_element()
                }))
                .into_any_element(),
        };
        out.push(ui::labelled("What to import", kinds, pal).into_any_element());
        // Zen's spaces, each to become a workspace.
        if let Some(session) = &self.preview
            && self.chosen.contains(&DataKind::OpenTabs)
            && !session.spaces.is_empty()
        {
            let mut list = div().flex().flex_col().pl(px(24.)).mb(px(6.));
            list = list.child(div().mt(px(2.)).mb(px(2.)).text_size(px(12.)).text_color(pal.muted).child("Each space becomes a workspace:"));
            let essentials_with = session.active_space.clone().filter(|id| self.spaces.contains(id)).or_else(|| session.spaces.iter().find(|s| self.spaces.contains(&s.id)).map(|s| s.id.clone()));
            for space in &session.spaces {
                let id = space.id.clone();
                let label = match &space.icon {
                    Some(icon) if !icon.is_empty() && icon.chars().count() <= 4 => format!("{icon} {}", space.name),
                    _ => space.name.clone(),
                };
                let mut tabs = space.tabs.len();
                if essentials_with.as_deref() == Some(space.id.as_str()) {
                    tabs += session.essentials.len();
                }
                let mut detail = count_label(tabs, "tab", "tabs");
                if let Some((mark, name)) = self.imported_before(session, &space.id, cx) {
                    detail.push_str(&format!(" · imported before: new tabs join {mark} {name}"));
                }
                list = list.child(
                    ui::checkbox(SharedString::from(format!("import-space-{id}")), label, Some(detail), self.spaces.contains(&id), true, pal)
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_space(&id, cx))),
                );
            }
            if !session.essentials.is_empty() {
                let with = essentials_with.as_ref().and_then(|id| session.spaces.iter().find(|s| &s.id == id)).map(|s| s.name.clone());
                if let Some(with) = with {
                    list = list.child(div().mt(px(2.)).text_size(px(12.)).text_color(pal.muted).child(format!("Essentials ({}) join {with}, as kept tabs.", session.essentials.len())));
                }
            }
            out.push(list.into_any_element());
        }
        out.push(
            div()
                .mt(px(4.))
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(pal.muted)
                .child("The browser can stay open: Notolibra reads a copy of its files and never changes them. Importing again adds only what’s new.")
                .into_any_element(),
        );
        out
    }

    fn progress_line(&self, kind: DataKind) -> String {
        if let Some(report) = self.finished.iter().find(|r| r.kind == kind) {
            return match &report.result {
                Ok(outcome) => {
                    let mut text = format!("{} added", crate::tools::count(outcome.added as usize));
                    if outcome.updated > 0 {
                        text.push_str(&format!(", {} updated", crate::tools::count(outcome.updated as usize)));
                    }
                    if outcome.skipped > 0 {
                        text.push_str(&format!(", {} already here or skipped", crate::tools::count(outcome.skipped as usize)));
                    }
                    text
                }
                Err(message) => message.clone(),
            };
        }
        match (self.running == Some(kind), self.progress.get(&kind)) {
            (true, Some((done, Some(total)))) => format!("{} of {}", crate::tools::count(*done as usize), crate::tools::count(*total as usize)),
            (true, _) => "Reading…".into(),
            _ => "Waiting".into(),
        }
    }
}

impl Focusable for ImportDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ImportDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = Pal::new(cx);
        let mut body = div().flex().flex_col().font_family(crate::tools::UI_FONT).text_size(px(13.)).text_color(pal.text).child(ui::heading("Import from another browser"));
        let mut actions: Vec<AnyElement> = Vec::new();
        if self.profiles.is_empty() {
            body = body.child(div().my(px(10.)).text_color(pal.muted).line_height(px(19.5)).child("No other browsers found. Notolibra imports from Zen, Firefox, LibreWolf, Floorp and Waterfox profiles."));
            actions.push(ui::primary("import-close", "Close", true, cx).on_click(cx.listener(|this, _, window, cx| this.close(window, cx))).into_any_element());
        } else {
            match &self.stage {
                Stage::Choose => {
                    body = body.children(self.render_choose(&pal, cx));
                    actions.push(ui::button("import-cancel", "Cancel", true, cx).on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx))).into_any_element());
                    let ready = self.probes.is_some() && !self.chosen.is_empty();
                    actions.push(ui::primary("import-start", "Import", ready, cx).when(ready, |b| b.on_click(cx.listener(|this, _, _, cx| this.start(cx)))).into_any_element());
                }
                Stage::Running | Stage::Done(_) => {
                    let mut kinds: Vec<DataKind> = self.chosen.iter().copied().collect();
                    kinds.sort();
                    let profile = self.profiles.get(self.selected).map(|p| p.label()).unwrap_or_default();
                    body = body.child(div().mb(px(10.)).text_color(pal.muted).child(format!("From {profile}")));
                    for kind in kinds {
                        let line = self.progress_line(kind);
                        let failed = self.finished.iter().any(|r| r.kind == kind && r.result.is_err());
                        body = body.child(
                            div()
                                .flex()
                                .justify_between()
                                .gap(px(12.))
                                .py(px(6.))
                                .border_b_1()
                                .border_color(pal.border)
                                .child(div().flex_none().child(kind.label()))
                                .child(div().min_w_0().text_right().text_size(px(12.)).text_color(if failed { pal.warning } else { pal.muted }).child(line)),
                        );
                    }
                    let notes: Vec<String> = self.finished.iter().filter_map(|r| r.result.as_ref().ok()).flat_map(|o| o.notes.clone()).collect();
                    for note in notes {
                        body = body.child(div().mt(px(6.)).text_size(px(12.)).text_color(pal.muted).child(note));
                    }
                    if let Stage::Done(report) = &self.stage {
                        if report.cancelled {
                            body = body.child(div().mt(px(10.)).text_size(px(12.)).text_color(pal.muted).child("Cancelled. What was imported before then stays."));
                        }
                        if let Some(made) = &self.workspaces {
                            body = body.child(div().mt(px(16.)).mb(px(4.)).child("Workspaces"));
                            let line = |text: String| div().py(px(2.)).text_size(px(12.)).text_color(pal.muted).child(text);
                            for (mark, name, tabs) in &made.created {
                                body = body.child(line(format!("{mark} {name}: made, with {}", count_label(*tabs, "tab", "tabs"))));
                            }
                            for (mark, name, tabs) in &made.updated {
                                body = body.child(line(format!("{mark} {name}: {} added", count_label(*tabs, "new tab", "new tabs"))));
                            }
                            if made.skipped > 0 {
                                body = body.child(line(format!("{} already open in their workspaces", count_label(made.skipped, "tab was", "tabs were"))));
                            }
                            if made.created.is_empty() && made.updated.is_empty() && made.skipped == 0 {
                                body = body.child(line("No tabs to bring over.".into()));
                            }
                            body = body.child(line("Switch workspaces from the ribbon, or with ⌃⌥Q and ⌃⌥E.".into()));
                        }
                        actions.push(ui::primary("import-done", "Done", true, cx).on_click(cx.listener(|this, _, window, cx| this.close(window, cx))).into_any_element());
                    } else {
                        let cancelling = self.cancel.load(Ordering::Relaxed);
                        actions.push(ui::button("import-cancel-run", if cancelling { "Cancelling…" } else { "Cancel" }, !cancelling, cx).on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx))).into_any_element());
                    }
                }
            }
        }
        div()
            .key_context("ImportDialog")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &CloseImport, window, cx| this.cancel(window, cx)))
            .child(body.child(div().flex().justify_end().gap(px(8.)).mt(px(24.)).children(actions)))
    }
}

/// "1 tab", "12 tabs".
fn count_label(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{} {many}", crate::tools::count(n)) }
}
