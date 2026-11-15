//! The Vault graph applet (`graph` pane kind; `src/graph/GraphPane.tsx`,
//! `graph.css`; docs/vault-graph.md): notes and their resolved links, tags
//! without a note, unlinked notes, a text filter, local neighbourhoods of
//! one to three connections, a canvas to explore and a paginated note list.
//!
//! | Module | Electron source |
//! | --- | --- |
//! | `note_model::graph` | `model.ts`, `projection.ts`, the camera of `canvas.ts` |
//! | `note_model::graph_layout` | `graph.worker.ts`'s flat d3-force layout |
//! | [`layout`] | the worker: the layout on its own thread |
//! | [`stage`] | `canvas.ts` (`GraphCanvas`) |
//! | this module | `GraphPane.tsx`, `graph.css` |
//!
//! - **Data:** the catalog is the shared tool index's (`tools::index`: each
//!   note's aliases, tags and reference targets, as indexed), with unsaved
//!   drafts' projections in place of their files. Nothing is read from disk
//!   for the graph. A catalog whose key (`GraphCatalog::key`) hasn't changed
//!   builds nothing, so prose edits never restart the layout.
//! - **Hidden panes** do no catalog work: changes wait until the stage
//!   paints again, and the layout thread parks.
//! - **State:** `query`, `focus`, `focusTitle`, `tags`, `orphans`, `depth`
//!   and `camera`, Electron's keys, saved with the pane. The note list's
//!   visibility and page are for the session.

pub mod layout;
pub mod raster;
pub mod stage;

use crate::host::LinkOptions;
use crate::icons;
use crate::index::IndexService;
use crate::tool_panes::Drafts;
use crate::tool_panes::{ToolEvent, count, patch, ring};
use ::ui::menu::{DropdownMenu as _, PopupMenuItem};
use futures::StreamExt as _;
use gpui_kit::component::input::{IndentInline, OutdentInline};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use layout::Layout;
use note_model::graph::{Camera, GraphCatalog, GraphData, GraphFilter, GraphNote, build_graph, filter_graph};
use serde_json::{Map, Value};
use stage::{GraphStage, StageEvent};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// `slice(page * 40, page * 40 + 40)`.
pub const PAGE_SIZE: usize = 40;

actions!(graph, [NextControl, PreviousControl, ListUp, ListDown, ListOpen, ListExplore, ListHome, ListEnd, ListPageUp, ListPageDown]);

const CONTEXT: &str = "GraphPane";

impl EventEmitter<ToolEvent> for GraphPane {}

/// A control Tab reaches, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Field,
    Tags,
    Orphans,
    Stage,
    List,
}

/// Measurements for verification runs.
#[derive(Clone, Debug, Default)]
pub struct Timings {
    /// Catalog read, graph built and filtered, off the main thread.
    pub pipeline_ms: Vec<f64>,
    /// Pipelines that found nothing graph-relevant changed.
    pub unchanged: usize,
    /// Graphs sent to the layout.
    pub builds: usize,
}

pub struct GraphPane {
    service: Entity<IndexService>,
    generation: u64,
    filter: GraphFilter,
    focus_title: String,
    drafts: Option<Drafts>,
    /// Whether the workspace shows the pane (its group visible, it the
    /// active tab); without it, a paint of the stage is the sign.
    shown: Option<Rc<dyn Fn(&App) -> bool>>,
    /// A hash of the unsaved drafts' text, and their projections.
    draft_hash: u64,
    draft_notes: Arc<Vec<GraphNote>>,
    /// What the shown graph was built from: the catalog's key and graph.
    built: Option<(u64, Arc<GraphData>)>,
    applied: Option<GraphFilter>,
    graph: Arc<GraphData>,
    /// The list's order (`sorted`).
    order: Vec<u32>,
    version: u64,
    ready: bool,
    /// Changes wait for the stage to be seen.
    stale: bool,
    running: bool,
    serial: u64,
    list: bool,
    page: usize,
    selected: usize,
    pub keyboard: bool,
    pub stage: Entity<GraphStage>,
    field: Entity<ui::TextInput>,
    pub focus: [FocusHandle; 3],
    width: Rc<Cell<f32>>,
    pub timings: Timings,
    _tasks: Vec<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl GraphPane {
    pub fn new(root: PathBuf, state: &Map<String, Value>, window: &mut Window, cx: &mut Context<Self>) -> GraphPane {
        let filter = GraphFilter::from_state(state);
        let focus_title = state.get("focusTitle").and_then(Value::as_str).unwrap_or("").to_owned();
        let service = IndexService::of(&root, cx);
        let (wake, mut woken) = futures::channel::mpsc::unbounded::<()>();
        let layout = Layout::start(move || {
            let _ = wake.unbounded_send(());
        });
        let camera = Camera::read(state.get("camera"));
        let stage = cx.new(|cx| GraphStage::new(camera, layout, cx));
        let weak = cx.entity().downgrade();
        let typed = weak.clone();
        let field = cx.new(|cx| {
            let mut field = ui::TextInput::sized("Filter notes and tags…", &filter.query, 13., window, cx, move |text, _, cx| {
                let _ = typed.update(cx, |this, cx| this.set_query(text, cx));
            });
            field.on_key(move |key, window, cx| {
                weak.update(cx, |this, cx| match key {
                    ui::InputKey::Escape if !this.filter.query.is_empty() => {
                        this.type_query("", window, cx);
                        true
                    }
                    _ => false,
                })
                .unwrap_or(false)
            });
            field
        });
        let wake_stage = stage.downgrade();
        let woken = cx.spawn(async move |_, cx| {
            while woken.next().await.is_some() {
                if wake_stage.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        // Unsaved drafts, when one changes (until October 18, 2026, once a
        // second): only a change to what the graph depends on asks for a
        // pipeline.
        let drafts = crate::index::DraftsChanged::entity(cx);
        let poll = cx.observe(&drafts, |this: &mut Self, _, cx| this.poll_drafts(cx));
        let subscriptions = vec![
            cx.observe(&service, |this: &mut Self, service, cx| {
                let generation = service.read(cx).generation;
                if generation != this.generation {
                    this.generation = generation;
                    this.schedule(Duration::ZERO, cx);
                }
            }),
            cx.subscribe(&stage, |this: &mut Self, _, event: &StageEvent, cx| this.stage_event(event, cx)),
            cx.observe_global::<crate::appearance::Appearance>(|_, cx| cx.notify()),
            poll,
        ];
        let generation = service.read(cx).generation;
        let mut this = GraphPane {
            service,
            generation,
            filter,
            focus_title,
            drafts: None,
            shown: None,
            draft_hash: 0,
            draft_notes: Arc::new(Vec::new()),
            built: None,
            applied: None,
            graph: Arc::new(GraphData::default()),
            order: Vec::new(),
            version: 0,
            ready: false,
            stale: false,
            running: false,
            serial: 0,
            list: false,
            page: 0,
            selected: 0,
            keyboard: false,
            stage,
            field,
            focus: [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()],
            width: Rc::new(Cell::new(800.)),
            timings: Timings::default(),
            _tasks: vec![woken],
            _subscriptions: subscriptions,
        };
        if generation > 0 {
            this.schedule(Duration::ZERO, cx);
        }
        this
    }

    /// Unsaved drafts, read in place of their files.
    pub fn set_drafts(&mut self, drafts: Drafts) {
        self.drafts = Some(drafts);
    }

    pub fn set_shown(&mut self, shown: Rc<dyn Fn(&App) -> bool>) {
        self.shown = Some(shown);
    }

    /// Runs the pipeline after `delay` (coalescing typing), once the stage
    /// is drawn: a hidden pane's stage isn't, so it does nothing until shown.
    fn schedule(&mut self, delay: Duration, cx: &mut Context<Self>) {
        self.serial += 1;
        let serial = self.serial;
        self.stale = true;
        cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let _ = this.update(cx, |this, cx| {
                if this.serial != serial {
                    return;
                }
                // On screen: now. Hidden (or unknown): when the stage next paints,
                // which a hidden pane's doesn't.
                if this.shown.as_ref().is_some_and(|shown| shown(cx)) {
                    if !this.running {
                        this.run(cx);
                    }
                    return;
                }
                let pane = cx.entity().downgrade();
                let on_seen: Rc<dyn Fn(&mut App)> = Rc::new(move |cx: &mut App| {
                    let _ = pane.update(cx, |this, cx| {
                        if this.stale && !this.running {
                            this.run(cx);
                        }
                    });
                });
                this.stage.update(cx, |stage, cx| stage.when_seen(on_seen, cx));
            });
        })
        .detach();
    }

    /// Reads the catalog, builds the graph if what it depends on changed,
    /// filters it, and hands a changed result to the stage and the layout.
    fn run(&mut self, cx: &mut Context<Self>) {
        if !self.service.read(cx).ready() {
            return;
        }
        self.stale = false;
        self.running = true;
        let index = self.service.read(cx).index.clone();
        let drafts = self.draft_notes.clone();
        let filter = self.filter.clone();
        let built = self.built.clone();
        cx.spawn(async move |this, cx| {
            let started = Instant::now();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let catalog: GraphCatalog = index.graph_catalog().with_drafts(&drafts);
                    let key = catalog.key();
                    let graph = match built {
                        Some((old, graph)) if old == key => graph,
                        _ => Arc::new(build_graph(&catalog)),
                    };
                    let filtered = filter_graph(&graph, &filter);
                    (key, graph, filter, filtered)
                })
                .await;
            let elapsed = started.elapsed().as_secs_f64() * 1000.;
            let _ = this.update(cx, |this, cx| {
                this.running = false;
                this.timings.pipeline_ms.push(elapsed);
                let (key, graph, filter, filtered) = result;
                let same_catalog = this.built.as_ref().is_some_and(|(old, _)| *old == key);
                let same_filter = this.applied.as_ref() == Some(&filter);
                if same_catalog && same_filter {
                    this.timings.unchanged += 1;
                } else {
                    // A changed filter frames the result (`fit.current`).
                    let fit = this.applied.as_ref().is_some_and(|applied| *applied != filter);
                    this.built = Some((key, graph));
                    this.applied = Some(filter.clone());
                    this.show(Arc::new(filtered), fit, cx);
                }
                // A change while this ran runs again.
                if this.filter != filter {
                    this.schedule(Duration::ZERO, cx);
                }
            });
        })
        .detach();
    }

    fn show(&mut self, graph: Arc<GraphData>, fit: bool, cx: &mut Context<Self>) {
        self.version += 1;
        self.timings.builds += 1;
        self.order = graph.list_order();
        self.graph = graph.clone();
        self.ready = true;
        self.page = 0;
        self.selected = 0;
        let version = self.version;
        let ids = Arc::new(graph.nodes.iter().map(|n| n.id.clone()).collect::<Vec<_>>());
        let degrees = graph.nodes.iter().map(|n| n.degree).collect();
        let links = graph.edges.iter().map(|e| (e.source, e.target)).collect();
        self.stage.update(cx, |stage, cx| {
            stage.layout.set(version, ids, degrees, links);
            stage.set_graph(graph, version, fit, cx);
        });
        log::info!("graph: {} nodes, {} connections (version {version})", self.graph.nodes.len(), self.graph.edges.len());
        cx.notify();
    }

    /// Unsaved drafts: projected off the main thread; only a change to what
    /// the graph depends on runs the pipeline.
    fn poll_drafts(&mut self, cx: &mut Context<Self>) {
        let Some(drafts) = self.drafts.clone() else { return };
        let texts = drafts(cx);
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        texts.hash(&mut hasher);
        let hash = hasher.finish();
        if hash == self.draft_hash {
            return;
        }
        self.draft_hash = hash;
        cx.spawn(async move |this, cx| {
            let notes = cx
                .background_executor()
                .spawn(async move {
                    texts
                        .iter()
                        .map(|(path, text)| GraphNote::from_text(path, &crate::reference_index::title_of(path), text))
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if *this.draft_notes != notes {
                    this.draft_notes = Arc::new(notes);
                    this.schedule(Duration::ZERO, cx);
                }
            });
        })
        .detach();
    }

    fn emit_state(&self, state: Map<String, Value>, cx: &mut Context<Self>) {
        cx.emit(ToolEvent::State(state));
    }

    fn set_query(&mut self, text: String, cx: &mut Context<Self>) {
        if text == self.filter.query {
            return;
        }
        self.filter.query = text.clone();
        self.emit_state(patch("query", Value::String(text)), cx);
        self.schedule(Duration::from_millis(120), cx);
        cx.notify();
    }

    pub fn type_query(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| field.set_text(text, window, cx));
        self.set_query(text.to_owned(), cx);
    }

    pub fn set_flag(&mut self, key: &str, value: bool, cx: &mut Context<Self>) {
        match key {
            "tags" => self.filter.tags = value,
            _ => self.filter.orphans = value,
        }
        self.emit_state(patch(key, Value::Bool(value)), cx);
        self.schedule(Duration::from_millis(120), cx);
        cx.notify();
    }

    pub fn set_depth(&mut self, depth: u8, cx: &mut Context<Self>) {
        self.filter.depth = depth.clamp(1, 3);
        self.emit_state(patch("depth", Value::from(self.filter.depth)), cx);
        self.schedule(Duration::from_millis(120), cx);
        cx.notify();
    }

    /// `focusNode(node)`: its neighbourhood, the filter cleared, the camera
    /// fitted again.
    pub fn focus_node(&mut self, index: usize, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let Some(node) = self.graph.nodes.get(index).cloned() else { return };
        self.filter.focus = node.id.clone();
        self.filter.query.clear();
        self.focus_title = node.title.clone();
        let mut state = Map::new();
        state.insert("focus".into(), Value::String(node.id));
        state.insert("focusTitle".into(), Value::String(node.title));
        state.insert("query".into(), Value::String(String::new()));
        state.insert("camera".into(), Value::Null);
        state.insert("camera3d".into(), Value::Null);
        self.emit_state(state, cx);
        if let Some(window) = window {
            self.field.update(cx, |field, cx| field.set_text("", window, cx));
        } else {
            self.clear_field_later(cx);
        }
        self.page = 0;
        self.schedule(Duration::from_millis(120), cx);
        cx.notify();
    }

    /// The field's text follows the filter at the next frame (an event
    /// without a window).
    fn clear_field_later(&mut self, cx: &mut Context<Self>) {
        let field = self.field.clone();
        cx.defer(move |cx| {
            if let Some(window) = cx.active_window().or_else(|| cx.windows().first().copied()) {
                let _ = window.update(cx, |_, window, cx| field.update(cx, |field, cx| field.set_text("", window, cx)));
            }
        });
    }

    /// `Whole vault`.
    pub fn whole_vault(&mut self, cx: &mut Context<Self>) {
        self.filter.focus.clear();
        self.filter.query.clear();
        self.focus_title.clear();
        let mut state = Map::new();
        state.insert("focus".into(), Value::String(String::new()));
        state.insert("focusTitle".into(), Value::String(String::new()));
        state.insert("query".into(), Value::String(String::new()));
        self.emit_state(state, cx);
        self.clear_field_later(cx);
        self.schedule(Duration::from_millis(120), cx);
        cx.notify();
    }

    /// `reset()`: every filter back to its default and the camera fitted.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.filter = GraphFilter::default();
        self.focus_title.clear();
        let mut state = Map::new();
        for (key, value) in [
            ("query", Value::from("")),
            ("focus", Value::from("")),
            ("focusTitle", Value::from("")),
            ("tags", Value::Bool(false)),
            ("orphans", Value::Bool(true)),
            ("camera", Value::Null),
            ("camera3d", Value::Null),
        ] {
            state.insert(key.into(), value);
        }
        self.emit_state(state, cx);
        self.clear_field_later(cx);
        self.schedule(Duration::from_millis(120), cx);
        cx.notify();
    }

    /// `open(node, background)`: a note opens kept; a tag explores.
    pub fn open(&mut self, index: usize, background: bool, cx: &mut Context<Self>) {
        let Some(node) = self.graph.nodes.get(index) else { return };
        match &node.path {
            Some(path) => cx.emit(ToolEvent::OpenNote { path: path.clone(), options: LinkOptions { keep: true, background, side: false } }),
            None => self.focus_node(index, None, cx),
        }
    }

    fn stage_event(&mut self, event: &StageEvent, cx: &mut Context<Self>) {
        match event {
            StageEvent::Open { node, background } => self.open(*node, *background, cx),
            StageEvent::Focus(node) => self.focus_node(*node, None, cx),
            StageEvent::Camera(camera) => self.emit_state(patch("camera", camera.to_value()), cx),
        }
    }

    pub fn toggle_list(&mut self, cx: &mut Context<Self>) {
        self.list = !self.list;
        cx.notify();
    }

    fn pages(&self) -> usize {
        self.order.len().div_ceil(PAGE_SIZE).max(1)
    }

    fn set_page(&mut self, page: usize, cx: &mut Context<Self>) {
        self.page = page.min(self.pages() - 1);
        self.selected = 0;
        cx.notify();
    }

    /// The rows of the list's page, as node indices.
    pub fn page_rows(&self) -> &[u32] {
        let from = (self.page * PAGE_SIZE).min(self.order.len());
        &self.order[from..(from + PAGE_SIZE).min(self.order.len())]
    }

    fn controls(&self) -> Vec<Control> {
        let mut controls = vec![Control::Field, Control::Tags, Control::Orphans];
        if !(self.list && self.width.get() <= 400.) {
            controls.push(Control::Stage);
        }
        if self.list {
            controls.push(Control::List);
        }
        controls
    }

    fn focused(&self, window: &Window, cx: &App) -> Option<Control> {
        if self.field.read(cx).is_focused(window, cx) {
            Some(Control::Field)
        } else if self.focus[0].is_focused(window) {
            Some(Control::Tags)
        } else if self.focus[1].is_focused(window) {
            Some(Control::Orphans)
        } else if self.stage.read(cx).focus_handle.is_focused(window) {
            Some(Control::Stage)
        } else if self.focus[2].is_focused(window) {
            Some(Control::List)
        } else {
            None
        }
    }

    fn focus_control(&mut self, control: Control, window: &mut Window, cx: &mut Context<Self>) {
        self.keyboard = true;
        match control {
            Control::Field => ui::focus_input(&self.field, window, cx),
            Control::Tags => window.focus(&self.focus[0], cx),
            Control::Orphans => window.focus(&self.focus[1], cx),
            Control::Stage => {
                let handle = self.stage.read(cx).focus_handle.clone();
                window.focus(&handle, cx);
            }
            Control::List => window.focus(&self.focus[2], cx),
        }
        cx.notify();
    }

    fn tab(&mut self, backward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let controls = self.controls();
        let at = self.focused(window, cx).and_then(|c| controls.iter().position(|x| *x == c));
        let next = match (at, backward) {
            (Some(i), false) => (i + 1) % controls.len(),
            (Some(i), true) => (i + controls.len() - 1) % controls.len(),
            (None, false) => 0,
            (None, true) => controls.len() - 1,
        };
        self.focus_control(controls[next], window, cx);
    }

    /// Focuses the canvas (the pane's focus, without a ring, as Electron's
    /// focused graph shows none): +, −, 0 and the arrows work at once.
    pub fn focus_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.stage.read(cx).focus_handle.clone();
        window.focus(&handle, cx);
    }

    /// Focuses the filter field.
    pub fn focus_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        ui::focus_input(&self.field, window, cx);
    }

    pub fn show_list_for_test(&mut self, show: bool, cx: &mut Context<Self>) {
        self.list = show;
        cx.notify();
    }

    pub fn filter(&self) -> &GraphFilter {
        &self.filter
    }

    pub fn graph(&self) -> &Arc<GraphData> {
        &self.graph
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn is_ready(&self) -> bool {
        self.ready && !self.stale && !self.running
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    fn list_move(&mut self, by: isize, cx: &mut Context<Self>) {
        let rows = self.page_rows().len();
        if rows == 0 {
            return;
        }
        self.keyboard = true;
        self.selected = (self.selected as isize + by).clamp(0, rows as isize - 1) as usize;
        cx.notify();
    }

    fn list_row(&self) -> Option<usize> {
        self.page_rows().get(self.selected).map(|&i| i as usize)
    }

    fn render_check(
        &self,
        which: usize,
        label: &'static str,
        checked: bool,
        tooltip: Option<&'static str>,
        focused: bool,
        pal: &ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = if which == 0 { "tags" } else { "orphans" };
        let toggle = move |this: &mut GraphPane, cx: &mut Context<GraphPane>| this.set_flag(key, !checked, cx);
        // Chromium's checkbox with `accent-color: var(--accent)`.
        let box_ = div()
            .relative()
            .size(px(13.))
            .flex_none()
            .rounded(px(3.))
            .border_1()
            .flex()
            .items_center()
            .justify_center()
            .when(checked, |d| {
                d.bg(pal.accent)
                    .border_color(pal.accent)
                    .child(svg().path(icons::chromium_path("check")).size(px(10.)).text_color(pal.document))
            })
            .when(!checked, |d| d.border_color(pal.muted_foreground))
            .when(focused && self.keyboard, |d| d.child(ring(pal.accent, 1., 3.)));
        div()
            .id(SharedString::from(format!("graph-check-{key}")))
            .track_focus(&self.focus[which])
            .flex()
            .items_center()
            .gap(px(6.))
            .whitespace_nowrap()
            .cursor_pointer()
            .child(box_)
            .child(label)
            .when_some(tooltip, |d, tip| d.tooltip(move |window, cx| ::ui::Tip::new(tip).build(window, cx)))
            .on_click(cx.listener(move |this, _, _, cx| toggle(this, cx)))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "space" {
                    toggle(this, cx);
                    cx.stop_propagation();
                }
            }))
            .into_any_element()
    }

    fn icon_button(&self, id: &'static str, icon: &'static str, label: &'static str, pressed: bool, pal: &ui::Colors) -> Stateful<Div> {
        // `.graph-icon, .graph-navigation button`: 32 × 30, background-only hover.
        let (hover, hover_text) = (pal.list_hover, pal.list_hover_foreground);
        div()
            .id(id)
            .w(px(32.))
            .h(px(30.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .cursor_pointer()
            .text_color(if pressed { hover_text } else { pal.foreground })
            .when(pressed, |d| d.bg(hover))
            .hover(move |s| s.bg(hover).text_color(hover_text))
            .child(svg().path(icons::path(icon)).size(px(16.)).flex_none().text_color(if pressed { hover_text } else { pal.foreground }))
            .tooltip(move |window, cx| ::ui::Tip::new(label).build(window, cx))
    }

    fn render_list(&self, narrow: bool, tiny: bool, focused: bool, pal: &ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let (hover, hover_text) = (pal.list_hover, pal.list_hover_foreground);
        let rows: Vec<AnyElement> = self
            .page_rows()
            .iter()
            .enumerate()
            .map(|(row, &index)| {
                let index = index as usize;
                let node = &self.graph.nodes[index];
                let group: SharedString = format!("graph-row-{row}").into();
                let detail = format!(
                    "{} {}{}",
                    count(node.degree as usize),
                    if node.degree == 1 { "connection" } else { "connections" },
                    if node.tag { " · Tag" } else { "" }
                );
                let selected = focused && self.keyboard && row == self.selected;
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .group(group.clone())
                    .hover(move |s| s.bg(hover))
                    .child(
                        div()
                            .id(("graph-open", row))
                            .flex_1()
                            .min_w_0()
                            .p(px(8.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .group_hover(group.clone(), move |s| s.text_color(hover_text))
                            .child(div().whitespace_nowrap().overflow_hidden().text_ellipsis().child(node.title.clone()))
                            .child(
                                div()
                                    .mt(px(3.))
                                    .text_size(px(11.))
                                    .line_height(px(16.5))
                                    .text_color(pal.muted_foreground)
                                    .group_hover(group.clone(), move |s| s.text_color(hover_text))
                                    .child(detail),
                            )
                            .tooltip({
                                let tip: SharedString = node.path.clone().unwrap_or_else(|| node.title.clone()).into();
                                move |window, cx| ::ui::Tip::new(tip.clone()).build(window, cx)
                            })
                            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                                let background = event.modifiers().platform || event.modifiers().control;
                                this.selected = row;
                                this.open(index, background, cx);
                            })),
                    )
                    .child(
                        div()
                            .id(("graph-explore", row))
                            .w(px(30.))
                            .h(px(30.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover).text_color(hover_text))
                            .child(svg().path(icons::path("arrow-up-right")).size(px(16.)).flex_none().text_color(pal.foreground))
                            .tooltip(|window, cx| ::ui::Tip::new("Explore connections").build(window, cx))
                            .on_click(cx.listener(move |this, _, window, cx| this.focus_node(index, Some(window), cx))),
                    )
                    .when(selected, |d| d.child(ring(pal.accent, -2., 6.)))
                    .into_any_element()
            })
            .collect();
        let pages = self.pages();
        let nav = (self.order.len() > PAGE_SIZE).then(|| {
            let page = self.page;
            let button = |id: &'static str, label: &'static str, enabled: bool, target: usize, cx: &mut Context<Self>| {
                div()
                    .id(id)
                    .h(px(30.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .child(label)
                    .when(!enabled, |d| d.opacity(0.5))
                    .when(enabled, |d| {
                        d.cursor_pointer()
                            .hover(move |s| s.bg(hover).text_color(hover_text))
                            .on_click(cx.listener(move |this, _, _, cx| this.set_page(target, cx)))
                    })
            };
            div()
                .flex()
                .flex_wrap()
                .gap(px(4.))
                .items_center()
                .justify_between()
                .text_size(px(11.))
                .child(button("graph-previous", "Previous", page > 0, page.saturating_sub(1), cx))
                .child(format!("{} / {}", page + 1, pages))
                .child(button("graph-next", "Next", page + 1 < pages, page + 1, cx))
        });
        let width: Option<f32> = if tiny {
            None
        } else if narrow {
            Some(200.)
        } else {
            Some(240.)
        };
        let max = if narrow { 0.55 } else { 0.45 };
        let total = self.width.get();
        div()
            .id("graph-list")
            .key_context("GraphList")
            .track_focus(&self.focus[2])
            .flex_none()
            .h_full()
            .when_some(width, |d, w| d.w(px(w.min(total * max))).border_l_1().border_color(pal.border))
            .when(tiny, |d| d.flex_1())
            .overflow_y_scroll()
            .p(px(8.))
            .on_action(cx.listener(|this, _: &ListUp, _, cx| this.list_move(-1, cx)))
            .on_action(cx.listener(|this, _: &ListDown, _, cx| this.list_move(1, cx)))
            .on_action(cx.listener(|this, _: &ListHome, _, cx| this.list_move(isize::MIN / 2, cx)))
            .on_action(cx.listener(|this, _: &ListEnd, _, cx| this.list_move(isize::MAX / 2, cx)))
            .on_action(cx.listener(|this, _: &ListPageUp, _, cx| {
                let page = this.page.saturating_sub(1);
                this.set_page(page, cx);
            }))
            .on_action(cx.listener(|this, _: &ListPageDown, _, cx| {
                let page = this.page + 1;
                this.set_page(page, cx);
            }))
            .on_action(cx.listener(|this, _: &ListOpen, _, cx| {
                if let Some(index) = this.list_row() {
                    this.open(index, false, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ListExplore, window, cx| {
                if let Some(index) = this.list_row() {
                    this.focus_node(index, Some(window), cx);
                }
            }))
            .child(div().p(px(8.)).text_size(px(12.)).line_height(px(18.)).text_color(pal.muted_foreground).child("Notes & connections"))
            .children(rows)
            .children(nav)
            .into_any_element()
    }
}

impl Render for GraphPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = *ui::colors(cx);
        let width = self.width.get();
        let narrow = width <= 650.;
        let tiny = width <= 400.;
        let focused = self.focused(window, cx);
        self.field.update(cx, |field, _| field.set_color(pal.foreground));
        let (hover, hover_text) = (pal.list_hover, pal.list_hover_foreground);
        let heading = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .mb(px(16.))
            .child(svg().path(icons::path("waypoints")).size(px(16.)).flex_none().text_color(pal.accent))
            .child(div().text_size(px(24.)).line_height(px(36.)).font_weight(FontWeight::SEMIBOLD).child("Vault graph"))
            .child(
                self.icon_button("graph-list-toggle", "list", if self.list { "Hide note list" } else { "Show note list" }, self.list, &pal)
                    .ml_auto()
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_list(cx))),
            );
        let clear = (!self.filter.query.is_empty()).then(|| {
            div()
                .id("graph-clear")
                .flex()
                .items_center()
                .justify_center()
                .min_h(px(30.))
                .px(px(6.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(move |s| s.bg(hover).text_color(hover_text))
                .child(svg().path(icons::path("x")).size(px(16.)).flex_none().text_color(pal.foreground))
                .tooltip(|window, cx| ::ui::Tip::new("Clear graph filter").build(window, cx))
                .on_click(cx.listener(|this, _, window, cx| this.type_query("", window, cx)))
        });
        let search = div()
            .relative()
            .flex()
            .items_center()
            .gap(px(8.))
            .flex_grow(1.)
            .flex_basis(px(200.))
            .min_w(px(120.))
            .px(px(10.))
            .bg(pal.document)
            .border_1()
            .border_color(pal.border)
            .rounded(px(6.))
            .text_color(pal.muted_foreground)
            .child(svg().path(icons::path("search")).size(px(16.)).flex_none().text_color(pal.muted_foreground))
            .child(div().flex_1().min_w_0().py(px(8.)).child(self.field.clone()))
            .children(clear)
            .when(focused == Some(Control::Field), |d| d.child(ring(pal.accent, 1., 6.)))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                cx.stop_propagation();
                this.tab(false, window, cx);
            }))
            .capture_action(cx.listener(|this, _: &OutdentInline, window, cx| {
                cx.stop_propagation();
                this.tab(true, window, cx);
            }));
        let toolbar = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(if tiny { 10. } else { 14. }))
            .child(search)
            .child(self.render_check(
                0,
                "Tags",
                self.filter.tags,
                Some("Include tags without a note. Tags with notes already appear as note connections."),
                focused == Some(Control::Tags),
                &pal,
                cx,
            ))
            .child(self.render_check(1, "Unlinked notes", self.filter.orphans, None, focused == Some(Control::Orphans), &pal, cx));
        let scope = (!self.filter.focus.is_empty()).then(|| {
            let title = if self.focus_title.is_empty() { self.filter.focus.clone() } else { self.focus_title.clone() };
            let depth = self.filter.depth;
            let entity = cx.entity().downgrade();
            let label = |d: u8| match d {
                1 => "1 connection away",
                2 => "2 connections away",
                _ => "3 connections away",
            };
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(8.))
                .mt(px(12.))
                .child(
                    div()
                        .flex_grow(1.)
                        .flex_basis(px(120.))
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(pal.accent)
                        .child(format!("Around {title}")),
                )
                .child(::ui::Button::new("graph-depth").label(label(depth)).trailing_icon("chevron-down").outline().small().dropdown_menu(
                    move |menu, _, _| {
                        let item = |d: u8| {
                            let entity = entity.clone();
                            PopupMenuItem::new(label(d)).checked(d == depth).on_click(move |_, _, cx| {
                                let _ = entity.update(cx, |this, cx| this.set_depth(d, cx));
                            })
                        };
                        menu.item(item(1)).item(item(2)).item(item(3))
                    },
                ))
                .child(
                    div()
                        .id("graph-whole-vault")
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .min_h(px(30.))
                        .px(px(6.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover).text_color(hover_text))
                        .child("Whole vault")
                        .child(svg().path(icons::path("x")).size(px(16.)).flex_none().text_color(pal.foreground))
                        .on_click(cx.listener(|this, _, _, cx| this.whole_vault(cx))),
                )
        });
        let header = div()
            .flex_none()
            .when(!narrow, |d| d.pt(px(20.)).px(px(24.)).pb(px(14.)))
            .when(narrow, |d| d.p(px(16.)))
            .border_b_1()
            .border_color(pal.border)
            .child(heading)
            .child(toolbar)
            .children(scope);
        // The stage's overlays: a message, and the zoom and reset controls.
        let message: Option<AnyElement> = if !self.ready {
            Some(div().child("Mapping connections…").into_any_element())
        } else if self.graph.nodes.is_empty() {
            let any = self.built.as_ref().is_some_and(|(_, g)| !g.nodes.is_empty());
            Some(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(div().text_color(pal.foreground).font_weight(FontWeight::MEDIUM).child(if any {
                        "No matching connections"
                    } else {
                        "Your graph starts with a note"
                    }))
                    .child(div().mt(px(6.)).mb(px(12.)).child(if any {
                        "Try a broader filter or include unlinked notes."
                    } else {
                        "Link notes together to see their connections here."
                    }))
                    .when(any, |d| {
                        d.child(
                            div()
                                .id("graph-reset-message")
                                .px(px(12.))
                                .py(px(5.))
                                .min_h(px(30.))
                                .flex()
                                .items_center()
                                .rounded(px(6.))
                                .bg(pal.surface)
                                .text_color(pal.foreground)
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover).text_color(hover_text))
                                .child("Reset filters")
                                .on_click(cx.listener(|this, _, _, cx| this.reset(cx))),
                        )
                    })
                    .into_any_element(),
            )
        } else {
            None
        };
        let stage = self.stage.clone();
        let navigation = div()
            .absolute()
            .bottom(px(16.))
            .left(px(16.))
            .flex()
            .gap(px(3.))
            .p(px(4.))
            .bg(pal.surface)
            .rounded(px(7.))
            .child(self.icon_button("graph-zoom-in", "plus", "Zoom in (+)", false, &pal).on_click({
                let stage = stage.clone();
                move |_, _, cx| stage.update(cx, |s, cx| s.zoom(1.25, None, cx))
            }))
            .child(self.icon_button("graph-zoom-out", "minus", "Zoom out (−)", false, &pal).on_click({
                let stage = stage.clone();
                move |_, _, cx| stage.update(cx, |s, cx| s.zoom(0.8, None, cx))
            }))
            .child(self.icon_button("graph-fit", "focus", "Fit graph (0)", false, &pal).on_click({
                let stage = stage.clone();
                move |_, _, cx| stage.update(cx, |s, cx| s.fit(true, cx))
            }))
            .child(
                self.icon_button("graph-reset", "rotate-ccw", "Reset filters", false, &pal)
                    .on_click(cx.listener(|this, _, _, cx| this.reset(cx))),
            );
        let show_stage = !(self.list && tiny);
        let stage_area = show_stage.then(|| {
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .min_h(px(100.))
                .overflow_hidden()
                .child(self.stage.clone())
                .children(message.map(|m| {
                    div()
                        .absolute()
                        .top(relative(0.4))
                        .left(px(16.))
                        .right(px(16.))
                        .flex()
                        .justify_center()
                        .text_center()
                        .line_height(relative(1.6))
                        .text_color(pal.muted_foreground)
                        .child(m)
                }))
                .child(navigation)
        });
        let body = div()
            .relative()
            .flex()
            .flex_1()
            .min_h_0()
            .children(stage_area)
            .when(self.list, |d| d.child(self.render_list(narrow, tiny, focused == Some(Control::List), &pal, cx)));
        let status = if self.ready {
            let (n, e) = (self.graph.nodes.len(), self.graph.edges.len());
            format!(
                "{} {} · {} {}",
                count(n),
                if n == 1 { "node" } else { "nodes" },
                count(e),
                if e == 1 { "connection" } else { "connections" }
            )
        } else {
            "Building graph".to_owned()
        };
        let footer = div()
            .flex_none()
            .flex()
            .flex_wrap()
            .justify_between()
            .gap(px(8.))
            .py(px(10.))
            .px(px(20.))
            .border_t_1()
            .border_color(pal.border)
            .text_size(px(11.))
            .line_height(px(16.5))
            .text_color(pal.muted_foreground)
            .child(status)
            .when(!narrow, |d| d.child("Drag to move · Scroll to zoom · Shift-click to explore"));
        let width_cell = self.width.clone();
        let entity = cx.entity().downgrade();
        let bucket = |w: f32| (w <= 650.) as u8 + (w <= 400.) as u8;
        div()
            .id("graph-pane")
            .key_context(CONTEXT)
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(pal.document)
            .text_color(pal.foreground)
            .font_family(::ui::FONT)
            .text_size(px(13.))
            .line_height(relative(1.5))
            .on_action(cx.listener(|this, _: &NextControl, window, cx| this.tab(false, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousControl, window, cx| this.tab(true, window, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, _| this.keyboard = false))
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let width = f32::from(bounds.size.width);
                        // The container queries (650 and 400 px) lay out again
                        // when the pane crosses them.
                        if bucket(width) != bucket(width_cell.get()) {
                            let entity = entity.clone();
                            cx.defer(move |cx| {
                                let _ = entity.update(cx, |_, cx| cx.notify());
                            });
                        }
                        width_cell.set(width);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(header)
            .child(body)
            .child(footer)
    }
}

impl Focusable for GraphPane {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.read(cx).state.read(cx).focus_handle(cx)
    }
}
