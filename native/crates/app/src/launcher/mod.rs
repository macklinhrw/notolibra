//! The Applets launcher: what a new tab shows (⌘T, a pane header's +, and
//! Workspace views → New tab), as the Electron app's `LauncherPane.tsx` and
//! `panes.css` draw it (docs/product-design.md, "New-tab launcher" 0.2.88,
//! "Applications launcher" 0.2.158 and "Applet terminology").
//!
//! - **Look** (Launchpad's, chosen October 21, 2026 from mockups of rofi
//!   layouts; newmanls' `launchpad.rasi`, behaviour only): a backdrop washed
//!   with the accent at the top and the warning colour at the foot, a 260px
//!   search pill centred at the top, the categories as chips under it, and
//!   a grid of at most six columns of 56px rounded icons tinted from the
//!   theme (`--accent`, `--green`, `--warning` at 16% over `--pane`, 42%
//!   over `--border` for the edge, the glyph in the tone) with soft shadows,
//!   names below and the description as a tooltip. At 580px or narrower
//!   the 48px icons and 86px columns apply. Until then it had an "Applets"
//!   heading, categories between two rules and 72px tiles.
//! - **Order:** the most recently launched applets first, then the rest in
//!   list order ([`recent`]); a search puts exact names, then names starting
//!   with it, first.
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
mod popup_view;
pub use popup_view::POPUP_CORNER;
pub mod recent;

use crate::appearance;
use applets::{Action, Applet, Category, Tone};
use gpui_kit::component::input::{
    Enter as InputEnter, Escape as InputEscape, IndentInline, InputEvent, InputState, MoveDown, OutdentInline,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::settings::Settings;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;
use ui::StyledExt as _;

actions!(launcher, [GridLeft, GridRight, GridUp, GridDown, GridHome, GridEnd, Activate, NextControl, PreviousControl, FocusSearch]);

/// `@container (max-width: 580px)`.
const NARROW: f32 = 580.;
/// The grid's widest: six of Launchpad's columns.
const MAX_WIDTH: f32 = 780.;
const SEARCH_WIDTH: f32 = 260.;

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
    cx.observe_global::<appearance::Appearance>(refresh_settings).detach();
    recent::init(cx);
    refresh_settings(cx);
}

/// What the launcher asks of its workspace.
pub enum LauncherEvent {
    Launch(Action),
    /// Escape with nothing typed, in the popup: close it.
    Dismiss,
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
    /// Shown as the new-tab popup (`workspace::launcher_popup`) rather
    /// than in a tab: macOS's Applications panel (`popup_view`), and Escape
    /// with nothing typed closes it.
    popup: bool,
    /// The popup's chosen tile, an index into [`popup_view::Shown`]'s items.
    selected: usize,
    /// Each popup tile's bounds and the scroll area's, at the last paint.
    popup_bounds: Rc<RefCell<HashMap<usize, Bounds<Pixels>>>>,
    popup_viewport: Rc<Cell<Bounds<Pixels>>>,
    _subscriptions: Vec<Subscription>,
}

impl LauncherPane {
    /// `width` is the pane's width when it is created, so the first frame
    /// lays the grid out at its final column count.
    pub fn new(width: f32, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(width, false, window, cx)
    }

    /// The new-tab popup's launcher (`workspace::launcher_popup`).
    pub fn popup(width: f32, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(width, true, window, cx)
    }

    fn build(width: f32, popup: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = if popup { "Applets" } else { "Search applets…" };
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let subscriptions = vec![
            cx.subscribe(&query, |this: &mut Self, _, event: &InputEvent, cx| {
                if let InputEvent::Change = event {
                    this.scroll.set_offset(point(px(0.), px(0.)));
                    this.selected = 0;
                    cx.notify();
                }
            }),
            cx.observe_global::<CreationState>(|_, cx| cx.notify()),
            cx.observe_global::<recent::RecentApplets>(|_, cx| cx.notify()),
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
            popup,
            selected: 0,
            popup_bounds: Rc::new(RefCell::new(HashMap::new())),
            popup_viewport: Rc::new(Cell::new(Bounds::default())),
            _subscriptions: subscriptions,
        }
    }

    pub fn query_text(&self, cx: &App) -> String {
        self.query.read(cx).value().to_string()
    }

    pub fn category(&self) -> Category {
        self.category
    }

    /// The applets shown, in order, for verification runs (in the popup,
    /// its grid without the recents row).
    pub fn shown(&self, cx: &App) -> Vec<&'static str> {
        if self.popup {
            let shown = self.popup_items(cx);
            return shown.items[shown.recents..].iter().map(|applet| applet.name).collect();
        }
        applets::find(&self.query_text(cx), self.category, recent::ids(cx)).iter().map(|applet| applet.name).collect()
    }

    /// The focused tile's name, or `search`, for verification runs.
    pub fn focused(&self, window: &Window, cx: &App) -> Option<String> {
        if self.query.read(cx).focus_handle(cx).is_focused(window) {
            return Some("search".into());
        }
        self.grid
            .iter()
            .find(|placed| self.handles.get(&Self::control_key(Control::Tile(placed.id))).is_some_and(|h| h.is_focused(window)))
            .and_then(|placed| applets::APPLETS.iter().find(|applet| applet.id == placed.id).map(|applet| applet.name.to_owned()))
    }

    /// The grid's rows and columns as last laid out, for verification runs.
    pub fn columns(&self) -> usize {
        self.grid.iter().map(|placed| placed.column + 1).max().unwrap_or(0)
    }

    pub fn set_category(&mut self, category: Category, cx: &mut Context<Self>) {
        self.category = category;
        self.selected = 0;
        self.scroll.set_offset(point(px(0.), px(0.)));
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
        self.grid
            .iter()
            .find(|placed| self.handles.get(&Self::control_key(Control::Tile(placed.id))).is_some_and(|h| h.is_focused(window)))
            .copied()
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
            recent::used(applet.id, cx);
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

/// The launcher's Launchpad look: washes of the text colour over the
/// sidebar, and a tinted gradient behind everything.
struct Look {
    /// The backdrop's gradient: the accent's tint at the top, the
    /// warning's at the foot, over the sidebar.
    backdrop: (Hsla, Hsla, Hsla),
    /// The search pill.
    wash: Hsla,
    wash_edge: Hsla,
    /// A tile under the pointer or the keys.
    tile_hover: Hsla,
    /// The popup's panel, its chosen tile and its chosen category.
    panel: Hsla,
    tile_on: Hsla,
    chip_on: Hsla,
}

impl Look {
    fn new(c: &ui::Colors) -> Look {
        let washed = |amount| ui::theme::mix(c.surface_sunken, c.foreground, amount);
        Look {
            backdrop: (
                ui::theme::mix(c.surface_sunken, c.accent, 0.08),
                c.surface_sunken,
                ui::theme::mix(c.surface_sunken, c.warning, 0.06),
            ),
            wash: washed(0.065),
            wash_edge: washed(0.11),
            // The floating material's (`ui::Colors::floating_*`), in the
            // popup and the tab alike.
            tile_hover: c.floating_hover(),
            panel: c.floating(),
            tile_on: c.floating_selected(),
            chip_on: c.floating_selected(),
        }
    }
}

/// An applet's icon: Launchpad's large tinted tile with a soft shadow.
fn applet_icon(applet: &Applet, size: f32, corner: f32, glyph: f32, c: &ui::Colors) -> ui::IconTile {
    let tint = tone(applet.tone).solid(c).0;
    ui::IconTile::new(applet.icon)
        .color(tint)
        .box_size(px(size))
        .glyph(px(glyph))
        .rounded(px(corner))
        .bg(ui::theme::mix(c.surface, tint, 0.16))
        .border_1()
        .border_color(ui::theme::mix(c.border, tint, 0.42))
        .shadow(vec![BoxShadow {
            color: hsla(0., 0., 0., 0.32),
            offset: point(px(0.), px(6.)),
            blur_radius: px(16.),
            spread_radius: px(0.),
            inset: false,
        }])
}

/// An applet's tile tone as `ui`'s.
fn tone(tone: Tone) -> ui::Tone {
    match tone {
        Tone::Accent => ui::Tone::Accent,
        Tone::Green => ui::Tone::Success,
        Tone::Warm => ui::Tone::Warning,
    }
}

impl Render for LauncherPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let started = Instant::now();
        if self.popup {
            let element = self.render_popup(window, cx);
            perf::record(started);
            return element;
        }
        // A width measured at the last paint wins over the creation hint.
        let measured = self.measured.get();
        if measured > 0. {
            self.width = measured;
        }
        let width = self.width;
        let narrow = width <= NARROW;
        let c = *ui::colors(cx);
        let look = Look::new(&c);
        let query = self.query_text(cx);
        let found = applets::find(&query, self.category, recent::ids(cx));
        let (pad_x, pad_y) = if narrow { (14., 18.) } else { (26., 26.) };
        let available = (width.min(MAX_WIDTH) - 2. * pad_x).max(0.);
        let (min_column, column_gap, row_gap) = if narrow { (86., 6., 10.) } else { (104., 8., 14.) };
        let columns = (((available + column_gap) / (min_column + column_gap)).floor() as usize).max(1);
        let column_width = ((available - column_gap * (columns - 1) as f32) / columns as f32).max(0.);
        self.grid = found
            .iter()
            .enumerate()
            .map(|(index, applet)| Placed {
                id: applet.id,
                row: index / columns,
                column: index % columns,
                enabled: Self::enabled(applet, cx),
            })
            .collect();
        let search_focused = self.query.read(cx).focus_handle(cx).is_focused(window);
        let keyboard = self.keyboard;
        let daily_enabled = creation_settings(cx).periodic_notes.daily().enabled;

        // The heading and the search field.
        let clear = (!query.is_empty()).then(|| {
            let handle = self.handle(&Self::control_key(Control::Clear), cx);
            let focused = keyboard && handle.is_focused(window);
            ui::Button::new("launcher-clear")
                .icon("x")
                .quiet()
                .small()
                .track_focus(&handle)
                .force_state(focused.then_some(ui::Interaction::FocusVisible))
                .tooltip("Clear applet search")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.query.update(cx, |state, cx| {
                        state.set_value("", window, cx);
                        state.focus(window, cx);
                    });
                }))
        });
        // The search pill: a field washed into the backdrop.
        let field = ui::TextField::new(&self.query)
            .with_size(ui::Size::Lg)
            .leading_icon("search")
            .w_full()
            .rounded(px(9.))
            .bg(look.wash)
            .border_color(look.wash_edge)
            .when_some(clear, |field, clear| field.trailing(clear));
        let _ = search_focused;
        let search = div()
            .id("launcher-search")
            .relative()
            .w(px(SEARCH_WIDTH.min(available)))
            .min_w_0()
            .child(field)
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
                if this.popup && this.query_text(cx).is_empty() {
                    cx.emit(LauncherEvent::Dismiss);
                } else {
                    this.query.update(cx, |state, cx| state.set_value("", window, cx));
                }
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                cx.stop_propagation();
                this.tab(false, window, cx);
            }))
            .capture_action(cx.listener(|this, _: &OutdentInline, window, cx| {
                cx.stop_propagation();
                this.tab(true, window, cx);
            }));
        let header = div().flex().justify_center().child(search);

        // The categories, as chips under the search.
        let mut categories = div().flex().flex_wrap().justify_center().gap(px(6.)).pt(px(12.)).pb(px(4.));
        for (index, category) in Category::ALL.iter().copied().enumerate() {
            let handle = self.handle(&Self::control_key(Control::Category(index)), cx);
            let pressed = self.category == category;
            let focused = keyboard && handle.is_focused(window);
            categories = categories.child(
                ui::Button::new(SharedString::from(format!("launcher-category-{index}")))
                    .label(category.label())
                    .quiet()
                    .small()
                    .selected(pressed)
                    .rounded_full()
                    .track_focus(&handle)
                    .force_state(focused.then_some(ui::Interaction::FocusVisible))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.keyboard = false;
                        this.set_category(category, cx)
                    })),
            );
        }

        // The grid, row by row at the computed columns: Launchpad's large
        // icons with soft shadows and their names below.
        let (tile_size, tile_radius, glyph) = if narrow { (48., 13., 22.) } else { (56., 15., 26.) };
        let mut rows = div().flex().flex_col().gap(px(row_gap)).pt(px(if narrow { 12. } else { 18. }));
        for chunk in found.chunks(columns) {
            let mut row = div().flex().gap(px(column_gap)).items_start();
            for applet in chunk {
                let applet: &'static Applet = applet;
                let handle = self.handle(&Self::control_key(Control::Tile(applet.id)), cx);
                let enabled = Self::enabled(applet, cx);
                let focused = keyboard && handle.is_focused(window);
                let description: SharedString = if applet.action == Action::DailyNote && !daily_enabled {
                    "Enable daily notes in Settings".into()
                } else {
                    applet.description.into()
                };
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
                        .gap(px(7.))
                        .py(px(8.))
                        .px(px(4.))
                        .rounded(px(14.))
                        .text_color(c.foreground)
                        .when(enabled, |this| this.cursor_pointer().hover(move |s| s.bg(look.tile_hover)))
                        .when(focused, |this| this.bg(look.tile_hover))
                        .when(!enabled, |this| this.opacity(0.5))
                        .child(applet_icon(applet, tile_size, tile_radius, glyph, &c))
                        .child(
                            div()
                                .w_full()
                                .text_center()
                                .text_style(if narrow { ui::Type::Caption } else { ui::Type::Small })
                                .child(applet.name),
                        )
                        .when(focused, |this| this.child(ui::focus::ring(px(14.), c.ring)))
                        .child(
                            canvas(
                                move |b, _, _| {
                                    bounds.borrow_mut().insert(applet.id, b);
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full(),
                        )
                        .tooltip(move |window, cx| ::ui::Tip::new(description.clone()).build(window, cx))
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
            ui::EmptyState::new(if trimmed.is_empty() {
                "No applets found".to_owned()
            } else {
                format!("No applets found for “{trimmed}”")
            })
            .icon("search")
            .action(
                ui::Button::new("launcher-show-all")
                    .label("Show all applets")
                    .outline()
                    .small()
                    .track_focus(&handle)
                    .force_state(focused.then_some(ui::Interaction::FocusVisible))
                    .on_click(cx.listener(|this, _, window, cx| this.show_all(window, cx))),
            )
            .py(px(32.))
        });

        let measured = self.measured.clone();
        let viewport = self.viewport.clone();
        let entity = cx.entity().downgrade();
        let laid_out = width;
        let content = div()
            .w_full()
            .max_w(px(MAX_WIDTH))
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
            .bg(linear_gradient(160., linear_color_stop(look.backdrop.0, 0.), linear_color_stop(look.backdrop.1, 0.55)))
            .font_family(::ui::FONT)
            // The warm wash at the foot, under the content.
            .child(div().absolute().inset_0().bg(linear_gradient(
                160.,
                linear_color_stop(transparent_black(), 0.5),
                linear_color_stop(look.backdrop.2, 1.),
            )))
            .on_action(cx.listener(|this, _: &Activate, window, cx| this.activate(window, cx)))
            // Vim mode's `/` (docs/keymaps.md → Lists and trees).
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| this.focus_search(window, cx)))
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
        element.into_any_element()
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

#[cfg(test)]
mod icon_names {
    use gpui_kit::AssetSource as _;

    /// A name missing from the Lucide set draws nothing, silently (Lucide
    /// renames icons: `history` is now `rotate-ccw-clock`, `trash-2` is
    /// `trash`), so the launcher's and the tool tabs' names are checked.
    #[test]
    fn applet_and_tool_icons_exist() {
        let names = super::applets::APPLETS.iter().map(|applet| applet.icon).chain(crate::tools::KINDS.iter().map(|(_, icon)| *icon));
        for name in names {
            assert!(crate::icons::Assets.load(&crate::icons::path(name)).unwrap().is_some(), "no Lucide icon named {name:?}");
        }
    }
}
