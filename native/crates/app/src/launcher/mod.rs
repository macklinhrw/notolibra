//! The Applets launcher: what a new tab shows (⌘T, a pane header's +, and
//! Workspace views → New tab), as the Electron app's `LauncherPane.tsx` and
//! `panes.css` draw it (docs/product-design.md, "New-tab launcher" 0.2.88,
//! "Applications launcher" 0.2.158 and "Applet terminology").
//!
//! - **Look:** an "Applets" heading with a search field, wrapping category
//!   buttons between two rules, and a grid of 72px rounded icon tiles tinted
//!   from the theme (`--accent`, `--green`, `--warning` at 16% over
//!   `--pane`, 42% over `--border` for the edge) with labels below and the
//!   description as a tooltip. At 580px or narrower (`@container`) the
//!   paddings, the 58px tiles and the 98px columns of the narrow rule apply.
//! - **Search** filters names, descriptions and categories in memory
//!   ([`applets::find`]); nothing reads the vault, so the pane draws in its
//!   first frame.
//! - **Keys:** Down enters the grid from the search field and Enter launches
//!   the first enabled result; in the grid the arrows follow the laid-out rows
//!   and columns (Up from the first row returns to the search field), Home
//!   and End go to the ends, Enter and Space launch. Escape clears the
//!   search. Tab and Shift-Tab move through the field, the categories and
//!   the tiles, with a focus ring drawn only for keyboard focus.
//! - **Choosing** emits [`LauncherEvent::Launch`]; the workspace replaces the
//!   launcher with the tool or note in the same tab (`workspace/launcher_host.rs`).
//!   Daily note is disabled while daily notes are disabled, and every tile
//!   while a note is being created.
//!
//! [`CreationState`] keeps the creation settings (with Obsidian's inherited
//! values) read on a background thread whenever the vault's settings change,
//! so neither the launcher nor ⌘N reads files on the UI thread.

pub mod applets;
pub mod creation_dialog;
pub mod creation_settings;
pub mod path_picker;

use crate::{appearance, icons};
use applets::{Action, Applet, Category, Tone};
use gpui_kit::component::input::{Enter as InputEnter, Escape as InputEscape, IndentInline, Input, InputEvent, InputState, MoveDown, OutdentInline};
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::palette::{Var, mix};
use note_model::settings::Settings;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

actions!(launcher, [GridLeft, GridRight, GridUp, GridDown, GridHome, GridEnd, Activate, NextControl, PreviousControl]);

const UI_FONT: &str = ".SystemUIFont";
/// `@container (max-width: 580px)`.
const NARROW: f32 = 580.;

/// The note-creation settings and whether a creation is under way, for the
/// launcher, ⌘N and the creation dialog.
#[derive(Default)]
pub struct CreationState {
    /// `readWorkspaceSettings` for the open vault, once read.
    pub settings: Option<Settings>,
    /// Why they couldn't be read (an invalid settings file).
    pub error: Option<String>,
    /// A note is being created (`workspace.busy`).
    pub busy: bool,
    /// A Files operation is running (also `workspace.busy`).
    pub files_busy: bool,
    vault: Option<PathBuf>,
    generation: u64,
}

impl Global for CreationState {}

/// The creation settings: the background read's, else the settings note's
/// alone (`appearance`), which differ only in Obsidian's inherited values.
pub fn creation_settings(cx: &App) -> Settings {
    cx.try_global::<CreationState>().and_then(|state| state.settings.clone()).unwrap_or_else(|| appearance::settings(cx).clone())
}

/// `workspace.busy`: a note being created or a Files operation running.
pub fn busy(cx: &App) -> bool {
    cx.try_global::<CreationState>().is_some_and(|state| state.busy || state.files_busy)
}

/// Whether a note is being created (not counting Files operations).
pub fn creating(cx: &App) -> bool {
    cx.try_global::<CreationState>().is_some_and(|state| state.busy)
}

pub fn set_files_busy(busy: bool, cx: &mut App) {
    if cx.try_global::<CreationState>().is_some_and(|state| state.files_busy != busy) {
        cx.global_mut::<CreationState>().files_busy = busy;
    }
}

pub fn set_busy(busy: bool, cx: &mut App) {
    if cx.global::<CreationState>().busy != busy {
        cx.global_mut::<CreationState>().busy = busy;
    }
}

/// Reads the open vault's creation settings on a background thread.
pub fn refresh_settings(cx: &mut App) {
    let Some(vault) = appearance::vault(cx).map(|vault| vault.to_owned()) else { return };
    let generation = {
        let state = cx.global_mut::<CreationState>();
        state.generation += 1;
        if state.vault.as_ref() != Some(&vault) {
            state.vault = Some(vault.clone());
            state.settings = None;
        }
        state.generation
    };
    let read = cx.background_executor().spawn({
        let vault = vault.clone();
        async move {
            let started = Instant::now();
            let settings = vault_ops::creation::workspace_settings(&vault);
            (settings, started.elapsed())
        }
    });
    cx.spawn(async move |cx| {
        let (settings, took) = read.await;
        let _ = cx.update(|cx| {
            let state = cx.global_mut::<CreationState>();
            if state.generation != generation {
                return;
            }
            log::debug!("launcher: creation settings read in {:.1} ms", took.as_secs_f64() * 1000.);
            match settings {
                Ok(settings) => {
                    state.settings = Some(settings);
                    state.error = None;
                }
                Err(error) => {
                    log::warn!("launcher: {error}");
                    state.error = Some(error);
                }
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

/// Keys, the shared state, and its refresh whenever the vault's settings
/// change (call once at startup, after `appearance::init`).
pub fn init(cx: &mut App) {
    cx.set_global(CreationState::default());
    cx.bind_keys([
        KeyBinding::new("left", GridLeft, Some("LauncherGrid")),
        KeyBinding::new("right", GridRight, Some("LauncherGrid")),
        KeyBinding::new("up", GridUp, Some("LauncherGrid")),
        KeyBinding::new("down", GridDown, Some("LauncherGrid")),
        KeyBinding::new("home", GridHome, Some("LauncherGrid")),
        KeyBinding::new("end", GridEnd, Some("LauncherGrid")),
        KeyBinding::new("enter", Activate, Some("LauncherButton")),
        KeyBinding::new("space", Activate, Some("LauncherButton")),
        KeyBinding::new("tab", NextControl, Some("Launcher")),
        KeyBinding::new("shift-tab", PreviousControl, Some("Launcher")),
    ]);
    cx.observe_global::<appearance::Appearance>(refresh_settings).detach();
    creation_dialog::init(cx);
    refresh_settings(cx);
}

/// What the launcher asks of its workspace.
pub enum LauncherEvent {
    Launch(Action),
}

impl EventEmitter<LauncherEvent> for LauncherPane {}

/// A control the keyboard can reach, in Tab order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Search,
    Clear,
    Category(usize),
    Tile(&'static str),
    ShowAll,
}

/// Where each shown tile sits in the laid-out grid.
#[derive(Clone, Copy, Debug)]
struct Placed {
    id: &'static str,
    row: usize,
    column: usize,
    enabled: bool,
}

pub struct LauncherPane {
    query: Entity<InputState>,
    category: Category,
    focus_handle: FocusHandle,
    handles: HashMap<String, FocusHandle>,
    /// The pane's width as last laid out, and as measured at the last paint.
    width: f32,
    measured: Rc<Cell<f32>>,
    /// Each tile's bounds at the last paint, to keep keyboard focus in view.
    bounds: Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>,
    viewport: Rc<Cell<Bounds<Pixels>>>,
    scroll: ScrollHandle,
    grid: Vec<Placed>,
    /// Focus moved by the keyboard: draw the focus ring (`:focus-visible`).
    keyboard: bool,
    _subscriptions: Vec<Subscription>,
}

impl LauncherPane {
    /// `width` is the pane's width when it is created, so the first frame
    /// lays the grid out at its final column count.
    pub fn new(width: f32, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search applets…"));
        let subscriptions = vec![
            cx.subscribe(&query, |this: &mut Self, _, event: &InputEvent, cx| {
                if let InputEvent::Change = event {
                    this.scroll.set_offset(point(px(0.), px(0.)));
                    cx.notify();
                }
            }),
            cx.observe_global::<CreationState>(|_, cx| cx.notify()),
            cx.observe_global::<appearance::Appearance>(|_, cx| cx.notify()),
        ];
        LauncherPane {
            query,
            category: Category::All,
            focus_handle: cx.focus_handle(),
            handles: HashMap::new(),
            width,
            measured: Rc::new(Cell::new(width)),
            bounds: Rc::new(RefCell::new(HashMap::new())),
            viewport: Rc::new(Cell::new(Bounds::default())),
            scroll: ScrollHandle::new(),
            grid: Vec::new(),
            keyboard: false,
            _subscriptions: subscriptions,
        }
    }

    pub fn query_text(&self, cx: &App) -> String {
        self.query.read(cx).value().to_string()
    }

    pub fn category(&self) -> Category {
        self.category
    }

    /// The applets shown, in order, for verification runs.
    pub fn shown(&self, cx: &App) -> Vec<&'static str> {
        applets::find(&self.query_text(cx), self.category).iter().map(|applet| applet.name).collect()
    }

    /// The focused tile's name, or `search`, for verification runs.
    pub fn focused(&self, window: &Window, cx: &App) -> Option<String> {
        if self.query.read(cx).focus_handle(cx).is_focused(window) {
            return Some("search".into());
        }
        self.grid.iter().find(|placed| self.handles.get(&Self::control_key(Control::Tile(placed.id))).is_some_and(|h| h.is_focused(window))).and_then(|placed| {
            applets::APPLETS.iter().find(|applet| applet.id == placed.id).map(|applet| applet.name.to_owned())
        })
    }

    /// The grid's rows and columns as last laid out, for verification runs.
    pub fn columns(&self) -> usize {
        self.grid.iter().map(|placed| placed.column + 1).max().unwrap_or(0)
    }

    pub fn set_category(&mut self, category: Category, cx: &mut Context<Self>) {
        self.category = category;
        cx.notify();
    }

    pub fn set_query(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.query.update(cx, |state, cx| state.set_value(text.to_owned(), window, cx));
        cx.notify();
    }

    /// Focuses the search field (the pane becoming active, as Electron does
    /// on the next animation frame).
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keyboard = false;
        self.query.update(cx, |state, cx| state.focus(window, cx));
    }

    fn handle(&mut self, key: &str, cx: &mut Context<Self>) -> FocusHandle {
        self.handles.entry(key.to_owned()).or_insert_with(|| cx.focus_handle()).clone()
    }

    fn control_key(control: Control) -> String {
        match control {
            Control::Search => "search".into(),
            Control::Clear => "clear".into(),
            Control::Category(index) => format!("category-{index}"),
            Control::Tile(id) => format!("tile-{id}"),
            Control::ShowAll => "show-all".into(),
        }
    }

    fn enabled(applet: &Applet, cx: &App) -> bool {
        !busy(cx) && !(applet.action == Action::DailyNote && !creation_settings(cx).periodic_notes.daily().enabled)
    }

    /// The controls Tab reaches, in order.
    fn controls(&self, cx: &App) -> Vec<Control> {
        let mut controls = vec![Control::Search];
        if !self.query_text(cx).is_empty() {
            controls.push(Control::Clear);
        }
        controls.extend((0..Category::ALL.len()).map(Control::Category));
        controls.extend(self.grid.iter().filter(|placed| placed.enabled).map(|placed| Control::Tile(placed.id)));
        if self.grid.is_empty() {
            controls.push(Control::ShowAll);
        }
        controls
    }

    fn focused_control(&self, window: &Window, cx: &App) -> Option<Control> {
        self.controls(cx).into_iter().find(|control| match control {
            Control::Search => self.query.read(cx).focus_handle(cx).is_focused(window),
            other => self.handles.get(&Self::control_key(*other)).is_some_and(|handle| handle.is_focused(window)),
        })
    }

    fn focus(&mut self, control: Control, window: &mut Window, cx: &mut Context<Self>) {
        self.keyboard = true;
        match control {
            Control::Search => self.query.update(cx, |state, cx| state.focus(window, cx)),
            other => {
                let handle = self.handle(&Self::control_key(other), cx);
                window.focus(&handle, cx);
            }
        }
        if let Control::Tile(id) = control {
            self.reveal(id);
        }
        cx.notify();
    }

    /// Scrolls a tile into view, as `focus()` does in the browser.
    fn reveal(&mut self, id: &'static str) {
        let (Some(tile), viewport) = (self.bounds.borrow().get(id).copied(), self.viewport.get()) else { return };
        let offset = self.scroll.offset();
        if tile.top() < viewport.top() {
            self.scroll.set_offset(point(offset.x, offset.y + (viewport.top() - tile.top())));
        } else if tile.bottom() > viewport.bottom() {
            self.scroll.set_offset(point(offset.x, offset.y - (tile.bottom() - viewport.bottom())));
        }
    }

    fn tab(&mut self, backward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let controls = self.controls(cx);
        let current = self.focused_control(window, cx).and_then(|c| controls.iter().position(|x| *x == c));
        let next = match current {
            Some(index) if backward => (index + controls.len() - 1) % controls.len(),
            Some(index) => (index + 1) % controls.len(),
            None => 0,
        };
        self.focus(controls[next], window, cx);
    }

    fn enabled_tiles(&self) -> Vec<Placed> {
        self.grid.iter().filter(|placed| placed.enabled).copied().collect()
    }

    fn focused_tile(&self, window: &Window) -> Option<Placed> {
        self.grid.iter().find(|placed| self.handles.get(&Self::control_key(Control::Tile(placed.id))).is_some_and(|h| h.is_focused(window))).copied()
    }

    /// The grid's arrow keys over the enabled tiles (`buttons()`), by the
    /// rows and columns they were laid out in.
    fn arrow(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let tiles = self.enabled_tiles();
        let Some(current) = self.focused_tile(window) else { return };
        let Some(index) = tiles.iter().position(|placed| placed.id == current.id) else { return };
        let next = match key {
            "left" => Some(tiles[index.saturating_sub(1)]),
            "right" => Some(tiles[(index + 1).min(tiles.len() - 1)]),
            "home" => tiles.first().copied(),
            "end" => tiles.last().copied(),
            "up" | "down" => {
                let down = key == "down";
                let candidate = tiles
                    .iter()
                    .filter(|placed| if down { placed.row > current.row } else { placed.row < current.row })
                    .min_by_key(|placed| (placed.row.abs_diff(current.row), placed.column.abs_diff(current.column)))
                    .copied();
                if candidate.is_none() && !down {
                    self.focus(Control::Search, window, cx);
                    return;
                }
                candidate
            }
            _ => None,
        };
        if let Some(next) = next {
            self.focus(Control::Tile(next.id), window, cx);
        }
    }

    fn launch(&mut self, applet: &'static Applet, cx: &mut Context<Self>) {
        if Self::enabled(applet, cx) {
            log::info!("launcher: {}", applet.name);
            cx.emit(LauncherEvent::Launch(applet.action));
        }
    }

    /// Launches by name, for verification runs.
    pub fn launch_named(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Some(applet) = applets::APPLETS.iter().find(|applet| applet.name == name) {
            self.launch(applet, cx);
        }
    }

    fn show_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.category = Category::All;
        self.query.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.focused_control(window, cx) {
            Some(Control::Tile(id)) => {
                if let Some(applet) = applets::APPLETS.iter().find(|applet| applet.id == id) {
                    self.launch(applet, cx);
                }
            }
            Some(Control::Category(index)) => self.set_category(Category::ALL[index], cx),
            Some(Control::Clear) => {
                self.query.update(cx, |state, cx| {
                    state.set_value("", window, cx);
                    state.focus(window, cx);
                });
            }
            Some(Control::ShowAll) => self.show_all(window, cx),
            _ => {}
        }
    }
}

impl Focusable for LauncherPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// The theme roles the launcher draws with (`panes.css`).
struct Pal {
    sidebar: Hsla,
    window: Hsla,
    border: Hsla,
    control_border: Hsla,
    text: Hsla,
    muted: Hsla,
    hover: Hsla,
    hover_text: Hsla,
    tool_hover: Hsla,
    tool_hover_text: Hsla,
    tab_active: Hsla,
    tab_active_text: Hsla,
    focus_ring: Hsla,
    /// Each tone's tile fill and edge.
    tiles: [(Hsla, Hsla); 3],
}

impl Pal {
    fn new(cx: &App) -> Pal {
        let c = appearance::colors(cx);
        let p = c.palette();
        let color = |var| p.get(var).unwrap_or(note_model::palette::Color::TRANSPARENT);
        let tile = |tint| (appearance::hsla(mix(color(tint), 0.16, color(Var::Pane))), appearance::hsla(mix(color(tint), 0.42, color(Var::Border))));
        Pal {
            sidebar: c[Var::Sidebar],
            window: c[Var::Window],
            border: c[Var::Border],
            control_border: c[Var::ControlBorder],
            text: c[Var::Text],
            muted: c[Var::Muted],
            hover: c[Var::Hover],
            hover_text: c[Var::HoverText],
            tool_hover: c[Var::ToolHover],
            tool_hover_text: c[Var::ToolHoverText],
            tab_active: c[Var::TabActiveSurface],
            tab_active_text: c[Var::TabActiveText],
            focus_ring: c[Var::TabFocusRing],
            tiles: [tile(Var::Accent), tile(Var::Green), tile(Var::Warning)],
        }
    }

    fn tile(&self, tone: Tone) -> (Hsla, Hsla) {
        self.tiles[match tone {
            Tone::Accent => 0,
            Tone::Green => 1,
            Tone::Warm => 2,
        }]
    }
}

/// `outline: 2px solid var(--tab-focus-ring); outline-offset: 2px` around a
/// box with corners of `radius`.
fn ring(color: Hsla, radius: f32) -> Div {
    div().absolute().top(px(-4.)).bottom(px(-4.)).left(px(-4.)).right(px(-4.)).border_2().border_color(color).rounded(px(radius + 4.))
}

impl Render for LauncherPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let started = Instant::now();
        // A width measured at the last paint wins over the creation hint.
        let measured = self.measured.get();
        if measured > 0. {
            self.width = measured;
        }
        let width = self.width;
        let narrow = width <= NARROW;
        let pal = Pal::new(cx);
        let query = self.query_text(cx);
        let found = applets::find(&query, self.category);
        let (pad_x, pad_y) = if narrow { (16., 24.) } else { (28., 36.) };
        let available = (width.min(1120.) - 2. * pad_x).max(0.);
        let (min_column, column_gap, row_gap) = if narrow { (98., 8., 12.) } else { (126., 14., 24.) };
        let columns = (((available + column_gap) / (min_column + column_gap)).floor() as usize).max(1);
        let column_width = ((available - column_gap * (columns - 1) as f32) / columns as f32).max(0.);
        self.grid = found
            .iter()
            .enumerate()
            .map(|(index, applet)| Placed { id: applet.id, row: index / columns, column: index % columns, enabled: Self::enabled(applet, cx) })
            .collect();
        let search_focused = self.query.read(cx).focus_handle(cx).is_focused(window);
        let keyboard = self.keyboard;
        let daily_enabled = creation_settings(cx).periodic_notes.daily().enabled;

        // The heading and the search field.
        let clear = (!query.is_empty()).then(|| {
            let handle = self.handle(&Self::control_key(Control::Clear), cx);
            let focused = keyboard && handle.is_focused(window);
            div()
                .id("launcher-clear")
                .track_focus(&handle)
                .key_context("LauncherButton")
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(24.))
                .rounded(px(6.))
                .hover(|s| s.bg(pal.hover).text_color(pal.hover_text))
                .child(icons::icon("x", icons::DEFAULT, pal.muted))
                .when(focused, |this| this.child(ring(pal.focus_ring, 6.)))
                .tooltip(|window, cx| gpui_kit::component::tooltip::Tooltip::new("Clear applet search").build(window, cx))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.query.update(cx, |state, cx| {
                        state.set_value("", window, cx);
                        state.focus(window, cx);
                    });
                }))
        });
        let search = div()
            .id("launcher-search")
            .relative()
            .flex()
            .items_center()
            .gap(px(8.))
            .when(narrow, |this| this.w_full())
            .when(!narrow, |this| this.ml_auto().w(px(280f32.min(available))))
            .min_w_0()
            // `padding: 10px 0` around a 14px input's normal line, and the border.
            .h(px(43.))
            .px(px(10.))
            .border_1()
            .border_color(pal.control_border)
            .rounded(px(8.))
            .bg(pal.window)
            .text_color(pal.muted)
            .child(icons::icon("search", 17., pal.muted))
            .child(div().flex_1().min_w_0().child(Input::new(&self.query).appearance(false).px_0().text_size(px(14.)).text_color(pal.text)))
            .children(clear)
            .when(search_focused, |this| this.child(ring(pal.focus_ring, 8.)))
            // Down enters the grid, Enter launches the first result, Escape
            // clears; Tab leaves the field rather than indenting.
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                cx.stop_propagation();
                if let Some(first) = this.enabled_tiles().first() {
                    this.focus(Control::Tile(first.id), window, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &InputEnter, _, cx| {
                cx.stop_propagation();
                let first = this.enabled_tiles().first().and_then(|placed| applets::APPLETS.iter().find(|applet| applet.id == placed.id));
                if let Some(applet) = first {
                    this.launch(applet, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &InputEscape, window, cx| {
                cx.stop_propagation();
                this.query.update(cx, |state, cx| state.set_value("", window, cx));
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                cx.stop_propagation();
                this.tab(false, window, cx);
            }))
            .capture_action(cx.listener(|this, _: &OutdentInline, window, cx| {
                cx.stop_propagation();
                this.tab(true, window, cx);
            }));
        let heading = div()
            .flex()
            .items_center()
            .gap(px(14.))
            .child(icons::icon("layout-grid", 28., pal.muted))
            .child(div().text_size(px(if narrow { 24. } else { 28. })).font_weight(FontWeight::MEDIUM).text_color(pal.text).child("Applets"));
        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(if narrow { 18. } else { 20. }))
            .pb(px(if narrow { 20. } else { 24. }))
            .child(heading)
            .child(search);

        // The category buttons.
        let mut categories = div().flex().flex_wrap().gap(px(8.)).border_t_1().border_b_1().border_color(pal.border).py(px(14.));
        for (index, category) in Category::ALL.iter().copied().enumerate() {
            let handle = self.handle(&Self::control_key(Control::Category(index)), cx);
            let pressed = self.category == category;
            let focused = keyboard && handle.is_focused(window);
            categories = categories.child(
                div()
                    .id(SharedString::from(format!("launcher-category-{index}")))
                    .track_focus(&handle)
                    .key_context("LauncherButton")
                    .relative()
                    .px(px(12.))
                    .py(px(7.))
                    .rounded(px(7.))
                    .text_size(px(13.))
                    .line_height(px(19.5))
                    .cursor_pointer()
                    .when(pressed, |this| this.bg(pal.tab_active).text_color(pal.tab_active_text).font_weight(FontWeight::SEMIBOLD))
                    .when(!pressed, |this| this.text_color(pal.text))
                    .hover(|s| s.bg(pal.tool_hover).text_color(pal.tool_hover_text))
                    .when(focused, |this| this.child(ring(pal.focus_ring, 7.)))
                    .child(category.label())
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, _| this.keyboard = false))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_category(category, cx))),
            );
        }

        // The grid, row by row at the computed columns, as
        // `repeat(auto-fill, minmax(126px, 1fr))` places it.
        let (tile_size, tile_radius, glyph, label_size) = if narrow { (58., 15., 28., 13.) } else { (72., 18., 34., 14.) };
        let mut rows = div().flex().flex_col().gap(px(row_gap)).pt(px(if narrow { 18. } else { 28. }));
        for chunk in found.chunks(columns) {
            let mut row = div().flex().gap(px(column_gap)).items_start();
            for applet in chunk {
                let applet: &'static Applet = applet;
                let handle = self.handle(&Self::control_key(Control::Tile(applet.id)), cx);
                let enabled = Self::enabled(applet, cx);
                let focused = keyboard && handle.is_focused(window);
                let (fill, edge) = pal.tile(applet.tone);
                let description: SharedString = if applet.action == Action::DailyNote && !daily_enabled { "Enable daily notes in Settings".into() } else { applet.description.into() };
                let bounds = self.bounds.clone();
                row = row.child(
                    div()
                        .id(SharedString::from(format!("launcher-applet-{}", applet.id)))
                        .track_focus(&handle)
                        .key_context("LauncherButton")
                        .relative()
                        .w(px(column_width))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(12.))
                        .pt(px(14.))
                        .pb(px(14.))
                        .px(px(6.))
                        .rounded(px(10.))
                        .text_color(pal.text)
                        .when(enabled, |this| this.cursor_pointer().hover(|s| s.bg(pal.tool_hover).text_color(pal.tool_hover_text)))
                        .when(!enabled, |this| this.opacity(0.5))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(tile_size))
                                .flex_none()
                                .rounded(px(tile_radius))
                                .bg(fill)
                                .border_1()
                                .border_color(edge)
                                .child(icons::icon(applet.icon, glyph, pal.tool_hover_text)),
                        )
                        .child(
                            div()
                                .w_full()
                                .text_center()
                                .text_size(px(label_size))
                                .line_height(px(label_size * 1.35))
                                .font_weight(FontWeight::MEDIUM)
                                .child(applet.name),
                        )
                        .when(focused, |this| this.child(ring(pal.focus_ring, 10.)))
                        .child(canvas(move |b, _, _| { bounds.borrow_mut().insert(applet.id, b); }, |_, _, _, _| {}).absolute().top_0().left_0().size_full())
                        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(description.clone()).build(window, cx))
                        .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, _| this.keyboard = false))
                        .on_click(cx.listener(move |this, _, _, cx| this.launch(applet, cx))),
                );
            }
            rows = rows.child(row);
        }
        let grid = div()
            .key_context("LauncherGrid")
            .on_action(cx.listener(|this, _: &GridLeft, window, cx| this.arrow("left", window, cx)))
            .on_action(cx.listener(|this, _: &GridRight, window, cx| this.arrow("right", window, cx)))
            .on_action(cx.listener(|this, _: &GridUp, window, cx| this.arrow("up", window, cx)))
            .on_action(cx.listener(|this, _: &GridDown, window, cx| this.arrow("down", window, cx)))
            .on_action(cx.listener(|this, _: &GridHome, window, cx| this.arrow("home", window, cx)))
            .on_action(cx.listener(|this, _: &GridEnd, window, cx| this.arrow("end", window, cx)))
            .child(rows);

        let empty = found.is_empty().then(|| {
            let handle = self.handle(&Self::control_key(Control::ShowAll), cx);
            let focused = keyboard && handle.is_focused(window);
            let trimmed = query.trim().to_owned();
            div()
                .py(px(32.))
                .flex()
                .flex_col()
                .items_center()
                .text_color(pal.text)
                .text_size(px(13.))
                .line_height(px(19.5))
                .child(div().my(px(13.)).text_center().child(if trimmed.is_empty() { "No applets found.".to_owned() } else { format!("No applets found for “{trimmed}”.") }))
                .child(
                    div()
                        .id("launcher-show-all")
                        .track_focus(&handle)
                        .key_context("LauncherButton")
                        .relative()
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(|s| s.bg(pal.hover).text_color(pal.hover_text))
                        .when(focused, |this| this.child(ring(pal.focus_ring, 6.)))
                        .child("Show all applets")
                        .on_click(cx.listener(|this, _, window, cx| this.show_all(window, cx))),
                )
        });

        let measured = self.measured.clone();
        let viewport = self.viewport.clone();
        let entity = cx.entity().downgrade();
        let laid_out = width;
        let content = div()
            .w_full()
            .max_w(px(1120.))
            .mx_auto()
            .px(px(pad_x))
            .py(px(pad_y))
            .child(header)
            .child(categories)
            .when(!found.is_empty(), |this| this.child(grid))
            .children(empty);
        let element = div()
            .key_context("Launcher")
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .bg(pal.sidebar)
            .font_family(UI_FONT)
            .on_action(cx.listener(|this, _: &Activate, window, cx| this.activate(window, cx)))
            .on_action(cx.listener(|this, _: &NextControl, window, cx| this.tab(false, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousControl, window, cx| this.tab(true, window, cx)))
            .child(div().id("launcher").size_full().overflow_y_scroll().track_scroll(&self.scroll).child(content))
            .child(
                // The pane's width at this paint: when it differs from the one
                // laid out (a resize), lay out again on the next frame.
                canvas(
                    move |bounds, window, _| {
                        let width = f32::from(bounds.size.width);
                        measured.set(width);
                        viewport.set(bounds);
                        if (width - laid_out).abs() >= 0.5
                            && let Some(entity) = entity.upgrade()
                        {
                            window.on_next_frame(move |_, cx| entity.update(cx, |_, cx| cx.notify()));
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            );
        log::trace!("launcher: render {:.2} ms", started.elapsed().as_secs_f64() * 1000.);
        perf::record(started);
        element
    }
}

/// Render timings for the off-screen check.
pub mod perf {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    pub static ENABLED: AtomicBool = AtomicBool::new(false);
    pub static RENDERS: Mutex<Vec<Duration>> = Mutex::new(Vec::new());

    pub fn record(started: Instant) {
        if ENABLED.load(Ordering::Relaxed) {
            RENDERS.lock().unwrap().push(started.elapsed());
        }
    }
}
