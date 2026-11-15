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

use crate::workspace::{PaneWorkspace, SpacesImported};
use browser_data::import::{DataKind, Decline, ImportEvent, ImportReport, ImportRequest, KindReport, Probe, Registry, SourceProfile};
use browser_data::session::ImportedSession;
use futures::StreamExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use ui::StyledExt as _;

actions!(import_dialog, [CloseImport]);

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
    let view = dialog.clone();
    ui::open_dialog(window, cx, move |_, _| ui::Dialog::new("import").bare(px(24.)).width(px(520.)).keyboard(false).child(view.clone()));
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
        let registry = crate::browsing::import::registry();
        let profiles: Vec<SourceProfile> = browser_data::import::discover(&crate::browsing::import_home())
            .into_iter()
            .filter(|p| registry.supports(p.browser.family))
            .collect();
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
        self.preview
            .as_ref()
            .map(|s| s.spaces.iter().map(|space| (space.name.clone(), space.tabs.len(), self.spaces.contains(&space.id))).collect())
            .unwrap_or_default()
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
            let store = crate::browsing::store();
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
        ui::close_dialog(window, cx);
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

    fn render_choose(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let c = *ui::colors(cx);
        let mut out = Vec::new();
        let entity = cx.entity().downgrade();
        let labels: Vec<String> =
            self.profiles.iter().map(|p| if p.default { format!("{} (default)", p.label()) } else { p.label() }).collect();
        out.push(
            ui::Field::new("From")
                .control(ui::Select::new("import-profile").options(labels).selected(Some(self.selected)).w_full().on_change(
                    move |index, _, cx| {
                        let _ = entity.update(cx, |this, cx| this.select_profile(*index, cx));
                    },
                ))
                .into_any_element(),
        );
        let kinds: AnyElement = match &self.probes {
            None => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .py(px(8.))
                .text_color(c.muted_foreground)
                .child(ui::Spinner::new("import-probing").size(ui::IconSize::Sm))
                .child("Looking at the profile…")
                .into_any_element(),
            Some(probes) => div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(probes.iter().map(|(kind, probe)| {
                    let kind = *kind;
                    let (enabled, detail) = match probe {
                        Probe::Available { detail } => (true, detail.clone()),
                        Probe::Unavailable(reason) => (false, Some(reason.clone())),
                    };
                    ui::Checkbox::new(SharedString::from(format!("import-kind-{}", kind.id())))
                        .label(kind.label())
                        .when_some(detail, |check, detail| check.description(detail))
                        .checked(enabled && self.chosen.contains(&kind))
                        .disabled(!enabled)
                        .on_change(cx.listener(move |this, _: &bool, _, cx| this.toggle(kind, cx)))
                        .into_any_element()
                }))
                .into_any_element(),
        };
        out.push(ui::Field::new("What to import").control(kinds).into_any_element());
        // Zen's spaces, each to become a workspace.
        if let Some(session) = &self.preview
            && self.chosen.contains(&DataKind::OpenTabs)
            && !session.spaces.is_empty()
        {
            let mut list = div().flex().flex_col().gap(px(8.)).pl(px(24.));
            list = list.child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child("Each space becomes a workspace:"));
            let essentials_with = session
                .active_space
                .clone()
                .filter(|id| self.spaces.contains(id))
                .or_else(|| session.spaces.iter().find(|s| self.spaces.contains(&s.id)).map(|s| s.id.clone()));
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
                    ui::Checkbox::new(SharedString::from(format!("import-space-{id}")))
                        .label(label)
                        .description(detail)
                        .checked(self.spaces.contains(&id))
                        .on_change(cx.listener(move |this, _: &bool, _, cx| this.toggle_space(&id, cx))),
                );
            }
            if !session.essentials.is_empty() {
                let with = essentials_with.as_ref().and_then(|id| session.spaces.iter().find(|s| &s.id == id)).map(|s| s.name.clone());
                if let Some(with) = with {
                    list = list.child(
                        div()
                            .text_style(ui::Type::Small)
                            .text_color(c.muted_foreground)
                            .child(format!("Essentials ({}) join {with}, as kept tabs.", session.essentials.len())),
                    );
                }
            }
            out.push(list.into_any_element());
        }
        out.push(
            ui::Callout::new("The browser can stay open: Notolibra reads a copy of its files and never changes them. Importing again adds only what’s new.").tone(ui::Tone::Neutral).icon("shield-check").into_any_element(),
        );
        out
    }

    /// A kind's progress as a fraction, while it runs with a known total.
    fn progress_fraction(&self, kind: DataKind) -> Option<f32> {
        if self.finished.iter().any(|r| r.kind == kind) {
            return Some(1.);
        }
        match (self.running == Some(kind), self.progress.get(&kind)) {
            (true, Some((done, Some(total)))) if *total > 0 => Some(*done as f32 / *total as f32),
            _ => None,
        }
    }

    fn progress_line(&self, kind: DataKind) -> String {
        if let Some(report) = self.finished.iter().find(|r| r.kind == kind) {
            return match &report.result {
                Ok(outcome) => {
                    let mut text = format!("{} added", crate::tool_panes::count(outcome.added as usize));
                    if outcome.updated > 0 {
                        text.push_str(&format!(", {} updated", crate::tool_panes::count(outcome.updated as usize)));
                    }
                    if outcome.skipped > 0 {
                        text.push_str(&format!(", {} already here or skipped", crate::tool_panes::count(outcome.skipped as usize)));
                    }
                    text
                }
                Err(message) => message.clone(),
            };
        }
        match (self.running == Some(kind), self.progress.get(&kind)) {
            (true, Some((done, Some(total)))) => {
                format!("{} of {}", crate::tool_panes::count(*done as usize), crate::tool_panes::count(*total as usize))
            }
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
        let c = *ui::colors(cx);
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .font_family(ui::FONT)
            .text_style(ui::Type::Body)
            .text_color(c.foreground)
            .child(div().text_style(ui::Type::Heading).child("Import from another browser"));
        let mut actions: Vec<AnyElement> = Vec::new();
        if self.profiles.is_empty() {
            body = body.child(
                ui::EmptyState::new("No other browsers found")
                    .icon("globe")
                    .description("Notolibra imports from Zen, Firefox, LibreWolf, Floorp and Waterfox profiles."),
            );
            actions.push(
                ui::Button::new("import-close")
                    .label("Close")
                    .primary()
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))
                    .into_any_element(),
            );
        } else {
            match &self.stage {
                Stage::Choose => {
                    body = body.children(self.render_choose(cx));
                    actions.push(
                        ui::Button::new("import-cancel")
                            .label("Cancel")
                            .ghost()
                            .on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx)))
                            .into_any_element(),
                    );
                    let ready = self.probes.is_some() && !self.chosen.is_empty();
                    actions.push(
                        ui::Button::new("import-start")
                            .label("Import")
                            .icon("download")
                            .primary()
                            .disabled(!ready)
                            .on_click(cx.listener(|this, _, _, cx| this.start(cx)))
                            .into_any_element(),
                    );
                }
                Stage::Running | Stage::Done(_) => {
                    let mut kinds: Vec<DataKind> = self.chosen.iter().copied().collect();
                    kinds.sort();
                    let profile = self.profiles.get(self.selected).map(|p| p.label()).unwrap_or_default();
                    body = body.child(div().text_color(c.muted_foreground).child(format!("From {profile}")));
                    let mut list = div().flex().flex_col();
                    for kind in kinds {
                        let line = self.progress_line(kind);
                        let failed = self.finished.iter().any(|r| r.kind == kind && r.result.is_err());
                        let done = self.finished.iter().any(|r| r.kind == kind && r.result.is_ok());
                        let fraction = self.progress_fraction(kind);
                        list = list.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .py(px(8.))
                                .border_b_1()
                                .border_color(c.border)
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(12.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.))
                                                .flex_none()
                                                .child(if failed {
                                                    ui::Icon::new("circle-alert").size(ui::IconSize::Sm).color(c.warning).into_any_element()
                                                } else if done {
                                                    ui::Icon::new("circle-check").size(ui::IconSize::Sm).color(c.success).into_any_element()
                                                } else {
                                                    ui::Spinner::new(SharedString::from(format!("import-run-{}", kind.id())))
                                                        .size(ui::IconSize::Sm)
                                                        .into_any_element()
                                                })
                                                .child(kind.label()),
                                        )
                                        .child(
                                            div()
                                                .min_w_0()
                                                .text_right()
                                                .text_style(ui::Type::Small)
                                                .text_color(if failed { c.warning } else { c.muted_foreground })
                                                .child(line),
                                        ),
                                )
                                .when_some(fraction.filter(|_| !done && !failed), |d, value| d.child(ui::Progress::new(value))),
                        );
                    }
                    body = body.child(list);
                    let notes: Vec<String> =
                        self.finished.iter().filter_map(|r| r.result.as_ref().ok()).flat_map(|o| o.notes.clone()).collect();
                    for note in notes {
                        body = body.child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(note));
                    }
                    if let Stage::Done(report) = &self.stage {
                        if report.cancelled {
                            body = body.child(ui::Callout::new("Cancelled. What was imported before then stays.").tone(ui::Tone::Neutral));
                        }
                        if let Some(made) = &self.workspaces {
                            let line = |text: String| div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(text);
                            let mut section = div().flex().flex_col().gap(px(4.)).child(ui::SectionHeader::new("Workspaces").overline());
                            for (mark, name, tabs) in &made.created {
                                section = section.child(line(format!("{mark} {name}: made, with {}", count_label(*tabs, "tab", "tabs"))));
                            }
                            for (mark, name, tabs) in &made.updated {
                                section =
                                    section.child(line(format!("{mark} {name}: {} added", count_label(*tabs, "new tab", "new tabs"))));
                            }
                            if made.skipped > 0 {
                                section = section.child(line(format!(
                                    "{} already open in their workspaces",
                                    count_label(made.skipped, "tab was", "tabs were")
                                )));
                            }
                            if made.created.is_empty() && made.updated.is_empty() && made.skipped == 0 {
                                section = section.child(line("No tabs to bring over.".into()));
                            }
                            body = body.child(section.child(line("Switch workspaces from the ribbon, or with ⌃⌥Q and ⌃⌥E.".into())));
                        }
                        actions.push(
                            ui::Button::new("import-done")
                                .label("Done")
                                .primary()
                                .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))
                                .into_any_element(),
                        );
                    } else {
                        let cancelling = self.cancel.load(Ordering::Relaxed);
                        actions.push(
                            ui::Button::new("import-cancel-run")
                                .label(if cancelling { "Cancelling…" } else { "Cancel" })
                                .outline()
                                .disabled(cancelling)
                                .on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx)))
                                .into_any_element(),
                        );
                    }
                }
            }
        }
        div()
            .key_context("ImportDialog")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &CloseImport, window, cx| this.cancel(window, cx)))
            .child(body.child(div().flex().justify_end().gap(px(8.)).mt(px(8.)).children(actions)))
    }
}

/// "1 tab", "12 tabs".
fn count_label(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{} {many}", crate::tool_panes::count(n)) }
}
