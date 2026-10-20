//! Drawing the workspace, and its motion.
//!
//! Each group is an absolutely placed frame (`panes.css`, Dockview's grid):
//! a 40px header in `--sidebar` with its tabs, New tab, and the List tabs,
//! Maximize and Pane actions controls, above the active tab's view. Groups
//! after the first in a split draw a 1px `--border` line on their leading
//! edge, as Dockview's `.dv-view::before` does; dividers are 4px hit areas
//! over those lines that turn `--accent` after hovering 150 ms (a 180 ms
//! fade) and at once when pressed.
//!
//! Motion (deliberately beyond the Electron app, which changes instantly):
//! - **Groups** glide to new rectangles when splits open and close, tabs
//!   merge, panes swap or step, and the arrangement resets. A new group
//!   grows from where it came from (the drop preview, or the edge it split
//!   from); a closed group fades under the neighbours growing over it.
//! - **Maximize and restore** grow the group from its slot to the whole
//!   workspace and back, drawn above the others.
//! - **Tabs** slide: closing one lets its neighbours slide in; a dragged tab
//!   opens a gap where it would land, in its own strip or another.
//! - **The drop preview** glides between targets and fades in and out.
//!
//! Dividers and drags follow the pointer exactly, without springs. While a
//! group's rectangle animates, its view is laid out at the larger of its
//! animated and final sizes and clipped, so a growing pane is laid out once
//! at its final size and slides into view. Browser pages never animate:
//! their native surface would be resized every frame, so a browser group
//! takes its final rectangle at once, and a page under another group's
//! moving rectangle (a maximize, say) is hidden until the motion ends.

use super::drag::{self, StripSlot};
use super::motion::{self, Clock, Fade, RectSpring, Spring, reduce_motion};
use super::{PaneContent, PaneWorkspace, menus};
use crate::{appearance, icons};
use gpui_kit::component::{
    Sizable as _,
    button::Button,
    menu::DropdownMenu as _,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::palette::Var;
use pane_layout::geometry::{self, Bounds as LayoutBounds, Divider, Edge};
use pane_layout::layout::Group;
use pane_layout::tab_strip::{self, TabMode, TabPlan};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

pub const HEADER_HEIGHT: f32 = 40.;
const TAB_HEIGHT: f32 = 39.;
/// Header controls (`--pane-control-size`) and their group's padding and gap.
const CONTROL: f32 = icons::boxes::PANE_CONTROL;
const ACTIONS_PADDING: f32 = 4.;
const ACTIONS_GAP: f32 = 2.;
const UI_FONT: &str = ".SystemUIFont";
/// The divider's hit area (Dockview's sash).
const SASH: f32 = 4.;
/// The ribbon down the window's left side (`.app-shell`'s first column).
pub const RIBBON: f32 = 44.;
/// The macOS window controls share the first tab row (`trafficLightPosition`
/// 12, 13): the top-left header steps 44px aside, the top-right one 38px
/// for the right pane toggle (`.window-controls-inset`, `.window-sidebar-inset`).
const CONTROLS_INSET: f32 = 44.;
/// Where the window controls sit (`trafficLightPosition`), for the window
/// (main.rs) and Zen mode, which puts them back there (`zen`).
pub const TRAFFIC_LIGHTS: (f32, f32) = (12., 13.);
const TOGGLE_INSET: f32 = 38.;

/// The theme colours the workspace draws with (`panes.css`).
#[derive(Clone, Copy)]
pub(super) struct Pal {
    pub sidebar: Hsla,
    pub border: Hsla,
    pub surface: Hsla,
    pub tab_active: Hsla,
    pub tab_active_text: Hsla,
    pub tab_hover: Hsla,
    pub tab_hover_text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub accent_ink: Hsla,
    pub drop_fill: Hsla,
    pub hover: Hsla,
    pub hover_text: Hsla,
    pub text: Hsla,
}

impl Pal {
    pub fn new(cx: &App) -> Self {
        let k = appearance::colors(cx);
        Pal {
            sidebar: k[Var::Sidebar],
            border: k[Var::Border],
            surface: k[Var::NoteSurface],
            tab_active: k[Var::TabActiveSurface],
            tab_active_text: k[Var::TabActiveText],
            tab_hover: k[Var::TabHoverSurface],
            tab_hover_text: k[Var::TabHoverText],
            muted: k[Var::Muted],
            accent: k[Var::Accent],
            accent_ink: k[Var::AccentInk],
            drop_fill: k[Var::DropFill],
            hover: k[Var::Hover],
            hover_text: k[Var::HoverText],
            text: k[Var::Text],
        }
    }
}

pub fn to_pixels(rect: LayoutBounds) -> Bounds<Pixels> {
    Bounds::new(point(px(rect.x as f32), px(rect.y as f32)), size(px(rect.width as f32), px(rect.height as f32)))
}

/// A rectangle collapsed onto one of its edges: where a split's new group
/// grows from.
pub fn collapsed(rect: LayoutBounds, edge: Edge) -> Bounds<Pixels> {
    let mut rect = rect;
    match edge {
        Edge::Left => rect.width = 0.,
        Edge::Right => {
            rect.x += rect.width;
            rect.width = 0.
        }
        Edge::Top => rect.height = 0.,
        Edge::Bottom => {
            rect.y += rect.height;
            rect.height = 0.
        }
    }
    to_pixels(rect)
}

/// Snaps a rectangle's edges to whole points, so separators stay crisp.
fn snapped(rect: Bounds<Pixels>) -> Bounds<Pixels> {
    let (l, t) = (f32::from(rect.origin.x).round(), f32::from(rect.origin.y).round());
    let (r, b) = (f32::from(rect.right()).round(), f32::from(rect.bottom()).round());
    Bounds::new(point(px(l), px(t)), size(px((r - l).max(0.)), px((b - t).max(0.))))
}

struct TabMotion {
    group: String,
    /// The lane's position in the workspace when last drawn, to carry a tab
    /// that changes group across.
    lane_x: f32,
    x: Spring,
    width: Spring,
}

struct Ghost {
    rect: Bounds<Pixels>,
    opacity: Spring,
}

pub(super) struct PreviewMotion {
    pub rect: RectSpring,
    pub opacity: Spring,
    pub label: SharedString,
}

/// Every animated value of the workspace, stepped once per frame.
#[derive(Default)]
pub struct Motion {
    clock: Clock,
    groups: HashMap<String, RectSpring>,
    /// Where groups about to appear start from.
    appear: HashMap<String, Bounds<Pixels>>,
    /// Hidden groups folding away, keeping their view until they settle.
    leaving: HashMap<String, Bounds<Pixels>>,
    ghosts: Vec<Ghost>,
    tabs: HashMap<String, TabMotion>,
    /// A tab dropped from a drag starts at the ghost: pane, workspace x, width.
    landing: Option<(String, f32, f32)>,
    pub(super) preview: Option<PreviewMotion>,
    /// The group drawn above the others (maximized, or restoring).
    raised: Option<String>,
    /// The next change applies without motion (a divider drag, a resize).
    snap: bool,
    reduce: bool,
    divider_fades: HashMap<String, Fade>,
    /// A strip scrolled by hand: its offset, and the tab active then.
    strip_scrolled: HashMap<String, (f32, Option<String>)>,
    /// Each strip's furthest scroll and active tab, from its last layout.
    strip_extent: HashMap<String, (f32, Option<String>)>,
    strip_springs: HashMap<String, Spring>,
    /// Label widths, measured once per title and weight.
    widths: HashMap<(SharedString, bool, bool), f32>,
    frames: u64,
}

impl Motion {
    /// The next appearance of `group` grows from `rect`.
    pub fn appear_from(&mut self, group: &str, rect: Bounds<Pixels>) {
        self.appear.insert(group.to_owned(), rect);
    }

    /// A group about to hide folds into `rect` before it goes.
    pub fn leave_to(&mut self, group: &str, rect: Bounds<Pixels>) {
        self.leaving.insert(group.to_owned(), rect);
    }

    /// The next layout change applies at once.
    pub fn snap_next(&mut self) {
        self.snap = true;
    }

    pub fn land_tab(&mut self, pane: &str, x: f32, width: f32) {
        self.landing = Some((pane.to_owned(), x, width));
    }

    fn animating(&self) -> bool {
        !self.leaving.is_empty()
            || self.groups.values().any(|s| !s.settled())
            || !self.ghosts.is_empty()
            || self.tabs.values().any(|t| !t.x.settled() || !t.width.settled())
            || self.preview.as_ref().is_some_and(|p| !p.rect.settled() || !p.opacity.settled())
            || self.divider_fades.values().any(|f| !f.settled())
            || self.strip_springs.values().any(|s| !s.settled())
    }

    /// Brings group springs to the frame's targets. `fixed` groups (browser
    /// pages) never animate.
    fn sync_groups(&mut self, targets: &[(String, Bounds<Pixels>)], fixed: &HashSet<String>) {
        let instant = self.snap || self.reduce;
        let present: HashSet<&String> = targets.iter().map(|(id, _)| id).collect();
        // Groups that left fade under their neighbours.
        let gone: Vec<String> = self.groups.keys().filter(|id| !present.contains(id)).cloned().collect();
        for id in gone {
            // A hiding group folds toward its edge instead.
            if let Some(rect) = self.leaving.get(&id).copied() {
                if instant || fixed.contains(&id) {
                    self.leaving.remove(&id);
                    self.groups.remove(&id);
                } else if let Some(spring) = self.groups.get_mut(&id) {
                    spring.retarget(rect);
                }
                continue;
            }
            if let Some(spring) = self.groups.remove(&id)
                && !instant
            {
                self.ghosts.push(Ghost { rect: spring.current(), opacity: Spring { position: 1., velocity: 0., target: 0. } });
            }
        }
        for (id, target) in targets {
            self.leaving.remove(id);
            let spring = self
                .groups
                .entry(id.clone())
                .or_insert_with(|| RectSpring::at(self.appear.remove(id).unwrap_or(*target)));
            spring.retarget(*target);
            if instant || fixed.contains(id) {
                spring.snap();
            }
        }
        self.appear.clear();
        if instant {
            self.ghosts.clear();
        }
    }

    fn step(&mut self, dt: f32) {
        for spring in self.groups.values_mut() {
            spring.step(dt);
        }
        // Folded groups are gone once they settle.
        let settled: Vec<String> = self.leaving.keys().filter(|id| self.groups.get(*id).is_none_or(RectSpring::settled)).cloned().collect();
        for id in settled {
            self.leaving.remove(&id);
            self.groups.remove(&id);
        }
        for ghost in &mut self.ghosts {
            ghost.opacity.step(dt, motion::OMEGA * 1.2);
        }
        self.ghosts.retain(|g| !g.opacity.settled());
        for tab in self.tabs.values_mut() {
            tab.x.step(dt, motion::OMEGA);
            tab.width.step(dt, motion::OMEGA);
        }
        if let Some(preview) = &mut self.preview {
            preview.rect.step(dt);
            preview.opacity.step(dt, motion::OMEGA * 1.4);
            if preview.opacity.target == 0. && preview.opacity.settled() {
                self.preview = None;
            }
        }
        for fade in self.divider_fades.values_mut() {
            fade.step(dt);
        }
        for spring in self.strip_springs.values_mut() {
            spring.step(dt, motion::OMEGA);
        }
    }

    fn group(&self, id: &str) -> Option<Bounds<Pixels>> {
        self.groups.get(id).map(RectSpring::current)
    }

    fn settled(&self, id: &str) -> bool {
        self.groups.get(id).is_none_or(RectSpring::settled)
    }

    /// A tab's drawn position and width in its lane, after retargeting.
    fn tab(&mut self, pane: &str, group: &str, lane_x: f32, x: f32, width: f32) -> (f32, f32) {
        let instant = self.snap || self.reduce;
        let landing = self.landing.take_if(|(id, _, _)| id == pane);
        let tab = self.tabs.entry(pane.to_owned()).or_insert_with(|| {
            // A new tab grows into its place.
            TabMotion { group: group.to_owned(), lane_x, x: Spring::at(x), width: Spring::at(0.) }
        });
        if let Some((_, at, from_width)) = landing {
            tab.x = Spring::at(at - lane_x);
            tab.width = Spring::at(from_width);
        } else if tab.group != group {
            // Carried across: from where it was, in the new lane's terms.
            tab.x.position += tab.lane_x - lane_x;
        }
        tab.group = group.to_owned();
        tab.lane_x = lane_x;
        tab.x.target = x;
        tab.width.target = width;
        if instant {
            tab.x.snap();
            tab.width.snap();
        }
        (tab.x.position, tab.width.position)
    }

    pub(super) fn animating_for_check(&self) -> bool {
        self.animating()
    }

    pub(super) fn tab_rect(&self, pane: &str) -> Option<(f32, f32)> {
        self.tabs.get(pane).map(|tab| (tab.lane_x + tab.x.position, tab.width.position))
    }

    fn forget_tabs(&mut self, live: &HashSet<String>) {
        self.tabs.retain(|id, _| live.contains(id));
    }

    pub(super) fn show_preview(&mut self, rect: Bounds<Pixels>, label: SharedString) {
        let instant = self.reduce;
        match &mut self.preview {
            Some(preview) if preview.opacity.target > 0. || !preview.opacity.settled() => {
                preview.rect.retarget(rect);
                preview.opacity.target = 1.;
                preview.label = label;
                if instant {
                    preview.rect.snap();
                    preview.opacity.snap();
                }
            }
            _ => {
                let mut opacity = Spring { position: 0., velocity: 0., target: 1. };
                if instant {
                    opacity.snap();
                }
                self.preview = Some(PreviewMotion { rect: RectSpring::at(rect), opacity, label });
            }
        }
    }

    pub(super) fn hide_preview(&mut self) {
        if let Some(preview) = &mut self.preview {
            preview.opacity.target = 0.;
            if self.reduce {
                self.preview = None;
            }
        }
    }

    /// The preview becomes the dropped pane: it leaves without fading.
    pub(super) fn take_preview(&mut self) -> Option<Bounds<Pixels>> {
        self.preview.take().filter(|p| p.opacity.target > 0.).map(|p| p.rect.current())
    }

    /// A strip's drawn scroll offset, for checks.
    pub(super) fn strip_offset(&self, group: &str) -> f32 {
        self.strip_springs.get(group).map_or(0., |s| s.position)
    }

    /// A strip's drawn scroll offset, gliding to `target`.
    fn strip_scroll(&mut self, group: &str, target: f32) -> f32 {
        let instant = self.snap || self.reduce;
        let spring = self.strip_springs.entry(group.to_owned()).or_insert_with(|| Spring::at(target));
        spring.target = target;
        if instant {
            spring.snap();
        }
        spring.position
    }

    pub(super) fn divider_fade(&mut self, key: &str) -> &mut Fade {
        self.divider_fades.entry(key.to_owned()).or_insert_with(|| Fade::new(Duration::from_millis(180)))
    }

    fn label_width(&mut self, title: &SharedString, active: bool, preview: bool, window: &Window) -> f32 {
        let key = (title.clone(), active, preview);
        if let Some(width) = self.widths.get(&key) {
            return *width;
        }
        let mut font = font(UI_FONT);
        if active {
            font.weight = FontWeight::SEMIBOLD;
        }
        if preview {
            font.style = FontStyle::Italic;
        }
        let run = TextRun { len: title.len(), font, color: black(), background_color: None, underline: None, strikethrough: None };
        let width = f32::from(window.text_system().shape_line(title.clone(), px(12.), &[run], None).width);
        if self.widths.len() > 2000 {
            self.widths.clear();
        }
        self.widths.insert(key, width);
        width
    }
}

/// One tab as a strip lays it out.
#[derive(Clone)]
pub(super) struct TabSlot {
    pub pane: String,
    pub x: f32,
    pub width: f32,
    pub icon: bool,
}

/// A group header's arrangement: the tabs' targets, the lane and the
/// controls the plan shows.
#[derive(Clone)]
pub(super) struct Strip {
    pub plan: TabPlan,
    pub tabs: Vec<TabSlot>,
    /// The lane's width (tabs scroll inside it in overflow mode).
    pub lane: f32,
    pub scroll: f32,
}

impl PaneWorkspace {
    /// Plans a header `width` wide showing `views` (`planTabStrip`, then the
    /// CSS flex sizing of each mode).
    pub(super) fn strip(&mut self, group: &str, views: &[String], active: Option<&str>, width: f32, gap: Option<(usize, f32)>, window: &Window) -> Strip {
        let maximized = self.is_maximized(group);
        let active_index = active.and_then(|a| views.iter().position(|v| v == a));
        let mut naturals = Vec::new();
        for id in views {
            let title = self.title(id);
            let preview = self.pane(id).is_some_and(|p| p.is_preview());
            let is_active = Some(id.as_str()) == active;
            let label = self.motion.label_width(&title.title, is_active, preview, window);
            naturals.push(label.ceil() + tab_strip::TAB_CHROME as f32 + if title.dirty { tab_strip::DOT_WIDTH as f32 } else { 0. });
        }
        // New tab, and Pane actions with its group's padding, always show.
        let always = (CONTROL + 2. * ACTIONS_PADDING) * 2.;
        let control = CONTROL + ACTIONS_GAP;
        let space = (width - always).max(0.);
        let naturals64: Vec<f64> = naturals.iter().map(|w| *w as f64).collect();
        let plan = tab_strip::plan_tab_strip(space as f64, control as f64, &naturals64, active_index, maximized);
        let controls = (plan.maximize as u8 + plan.list as u8) as f32 * control;
        let available = (space - controls).max(0.);
        let widths: Vec<f32> = match plan.mode {
            TabMode::Full => naturals.iter().map(|w| w.min(tab_strip::MAX as f32)).collect(),
            TabMode::Shrink => shrink(&naturals, active_index, available),
            TabMode::Active => {
                let icons = (views.len().saturating_sub(1)) as f32 * tab_strip::ICON as f32;
                views
                    .iter()
                    .enumerate()
                    .map(|(i, _)| {
                        if Some(i) == active_index {
                            naturals[i].min(tab_strip::MAX as f32).min((available - icons).max(tab_strip::ACTIVE_MIN as f32))
                        } else {
                            tab_strip::ICON as f32
                        }
                    })
                    .collect()
            }
            TabMode::Icons | TabMode::Overflow => vec![tab_strip::ICON as f32; views.len()],
        };
        let mut tabs = Vec::new();
        let mut x = 0.;
        for (i, id) in views.iter().enumerate() {
            if let Some((slot, gap_width)) = gap
                && slot == i
            {
                x += gap_width;
            }
            tabs.push(TabSlot { pane: id.clone(), x, width: widths[i], icon: tab_strip::icon_tab(plan.mode, i, active_index) });
            x += widths[i];
        }
        if let Some((slot, gap_width)) = gap
            && slot >= views.len()
        {
            x += gap_width;
        }
        let lane = if plan.mode == TabMode::Overflow { available } else { x.min(available.max(x)) };
        // Overflow keeps the active tab in view, unless the strip was
        // scrolled since that tab became active.
        let max_scroll = (x - lane).max(0.);
        let scroll = match (plan.mode, active_index) {
            (TabMode::Overflow, Some(i)) => match self.motion.strip_scrolled.get(group) {
                Some((offset, pane)) if pane.as_deref() == active => offset.clamp(0., max_scroll),
                _ => {
                    let tab = &tabs[i];
                    (tab.x + tab.width - lane).max(0.).min(tab.x)
                }
            },
            (TabMode::Overflow, None) => self.motion.strip_scrolled.get(group).map_or(0., |(o, _)| o.clamp(0., max_scroll)),
            _ => 0.,
        };
        if plan.mode != TabMode::Overflow {
            self.motion.strip_scrolled.remove(group);
        }
        self.motion.strip_extent.insert(group.to_owned(), (max_scroll, active.map(str::to_owned)));
        Strip { plan, tabs, lane, scroll }
    }

    /// The window controls and the right pane toggle share the top row: a
    /// header there steps aside for them.
    pub(super) fn header_insets(&self, target: Bounds<Pixels>) -> (f32, f32) {
        let top = f32::from(target.origin.y) < 0.5;
        (
            if top && f32::from(target.origin.x) < 0.5 { CONTROLS_INSET } else { 0. },
            if top && f32::from(target.right()) >= self.layout.grid.width as f32 - 0.5 { TOGGLE_INSET } else { 0. },
        )
    }

    /// The rectangle each visible group takes this frame, in workspace
    /// points: the layout's, or the whole area for a maximized group.
    pub(super) fn group_targets(&self) -> Vec<(String, Bounds<Pixels>)> {
        let rects = geometry::group_rects(&self.layout);
        let visible: HashSet<String> = self.layout.visible_groups().iter().map(|g| g.id.clone()).collect();
        rects
            .into_iter()
            .filter(|(id, rect)| visible.contains(id) && rect.width > 0. && rect.height > 0.)
            .map(|(id, rect)| {
                let rect = if self.is_maximized(&id) { self.area() } else { rect };
                (id, snapped(to_pixels(rect)))
            })
            .collect()
    }

    fn is_browser(&self, id: &str) -> bool {
        self.pane(id).is_some_and(|p| p.kind == "browser")
    }
}

/// CSS flex shrinking for the shrink mode: tabs give up width in proportion
/// to their basis and factor (4 for inactive tabs, 1 for the active one),
/// down to their minimums (`panes.css`).
fn shrink(naturals: &[f32], active: Option<usize>, available: f32) -> Vec<f32> {
    let basis: Vec<f32> = naturals.iter().map(|w| w.min(tab_strip::MAX as f32)).collect();
    let minimum = |i: usize| if Some(i) == active { tab_strip::ACTIVE_MIN as f32 } else { tab_strip::LABEL_MIN as f32 };
    let factor = |i: usize| if Some(i) == active { 1. } else { 4. };
    let mut sizes = basis.clone();
    let mut frozen = vec![false; sizes.len()];
    for _ in 0..sizes.len() + 1 {
        let excess: f32 = sizes.iter().sum::<f32>() - available;
        if excess <= 0.01 {
            break;
        }
        let weight: f32 = (0..sizes.len()).filter(|&i| !frozen[i]).map(|i| basis[i] * factor(i)).sum();
        if weight <= 0. {
            break;
        }
        for i in 0..sizes.len() {
            if frozen[i] {
                continue;
            }
            let next = sizes[i] - excess * basis[i] * factor(i) / weight;
            if next <= minimum(i) {
                sizes[i] = minimum(i).min(basis[i]);
                frozen[i] = true;
            } else {
                sizes[i] = next;
            }
        }
    }
    sizes
}

/// A pane kind's tab icon (`paneDefinition`'s icons).
pub(super) fn icon_name(kind: &str) -> &'static str {
    if let Some(icon) = crate::tools::icon(kind).or_else(|| crate::organize::icon(kind)) {
        return icon;
    }
    match kind {
        "note" | "pdf" => "file-text",
        "files" => "files",
        "search" => "search",
        "browser" => "globe",
        "outline" => "list-tree",
        "calendar" => "calendar-days",
        "launcher" => "layout-grid",
        "epub" => "book-open",
        "ebooks" => "library",
        "code" => "code-xml",
        "terminal" => "square-terminal",
        "feeds" => "rss",
        "chat" => "messages-square",
        "piano" => "piano",
        _ => "panel-top",
    }
}

impl Render for PaneWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let started = std::time::Instant::now();
        log::trace!("workspace render");
        let viewport = window.viewport_size();
        let (width, height) = (f64::from(f32::from(viewport.width) - RIBBON).max(0.), f64::from(f32::from(viewport.height)));
        if (self.layout.grid.width - width).abs() >= 0.5 || (self.layout.grid.height - height).abs() >= 0.5 {
            self.fit(width, height);
            self.motion.snap_next();
            self.editor_resized();
        }
        self.prepare_contents(window, cx);
        self.schedule_waiting(window, cx);
        self.organize_frame(window, cx);
        let pal = Pal::new(cx);
        self.motion.reduce = reduce_motion();

        // Motion: targets, then one step.
        let targets = self.group_targets();
        // Every group moves; a moving browser page is frozen (`freeze`).
        let fixed: HashSet<String> = HashSet::new();
        self.motion.sync_groups(&targets, &fixed);
        if let Some(raised) = &self.maximized {
            self.motion.raised = Some(raised.clone());
        } else if let Some(raised) = self.motion.raised.clone()
            && self.motion.settled(&raised)
        {
            self.motion.raised = None;
        }
        let dt = self.motion.clock.tick();
        self.motion.step(dt);
        self.motion.snap = false;
        // Zen mode: the active pane over the whole window (`zen`). Once it
        // covers the window, nothing else is drawn.
        let zen = self.zen_frame(dt, viewport, window, cx);
        let zen_full = zen.as_ref().is_some_and(|zen| zen.full);
        // Edit layout draws tiles in the panes' place (`layout_editor`).
        let editing = self.layout_editor.is_some();

        let entity = cx.entity();
        // The panes' area, beside the ribbon; every position below is in it.
        let mut root = div().id("pane-area").relative().flex_1().h_full().overflow_hidden().bg(pal.surface).font_family(UI_FONT);

        if self.layout.groups().is_empty() {
            root = root.child(self.render_empty(pal, cx));
        }

        // Ghosts of closed groups, under everything.
        for ghost in &self.motion.ghosts {
            let rect = snapped(ghost.rect);
            root = root.child(
                div()
                    .absolute()
                    .left(rect.origin.x)
                    .top(rect.origin.y)
                    .w(rect.size.width)
                    .h(rect.size.height)
                    .opacity(ghost.opacity.position.clamp(0., 1.))
                    .bg(pal.surface)
                    .child(div().h(px(HEADER_HEIGHT)).w_full().bg(pal.sidebar).border_b_1().border_color(pal.border)),
            );
        }

        // Groups, the raised one last. Browser pages under a moving group
        // hide until it settles.
        let moving: Vec<Bounds<Pixels>> = self
            .motion
            .groups
            .iter()
            .filter(|(_, s)| !s.settled())
            .map(|(_, s)| s.current())
            .chain(self.motion.ghosts.iter().map(|g| g.rect))
            .chain(zen.as_ref().filter(|zen| zen.moving).map(|zen| zen.area_rect))
            .collect();
        let mut order: Vec<(String, Bounds<Pixels>)> = if zen_full || editing { Vec::new() } else { targets.clone() };
        if let Some(raised) = &self.motion.raised {
            order.sort_by_key(|(id, _)| id == raised);
        }
        let mut drawn_browsers = HashSet::new();
        let mut live_tabs = HashSet::new();
        // Hidden groups still folding away, under the others.
        let leaving: Vec<(String, Bounds<Pixels>)> = if zen_full || editing { Vec::new() } else { self.motion.leaving.iter().map(|(id, rect)| (id.clone(), *rect)).collect() };
        for (id, target) in &leaving {
            let Some(group) = self.layout.group(id).cloned() else { continue };
            let Some(rect) = self.motion.group(id) else { continue };
            let element = self.render_group(&group, snapped(rect), snapped(rect), true, pal, &mut drawn_browsers, &mut live_tabs, window, cx);
            let _ = target;
            root = root.child(element);
        }
        for (id, target) in &order {
            if self.maximized.as_ref().is_some_and(|m| m != id) && self.motion.raised.as_ref().is_some_and(|r| self.motion.settled(r)) {
                continue;
            }
            let Some(group) = self.layout.group(id).cloned() else { continue };
            let rect = snapped(self.motion.group(id).unwrap_or(*target));
            let covered = moving.iter().any(|m| *m != rect && m.intersects(&rect))
                || self.maximized.as_ref().is_some_and(|m| m != id);
            let element = self.render_group(&group, rect, *target, covered, pal, &mut drawn_browsers, &mut live_tabs, window, cx);
            root = root.child(element);
        }
        // Tabs keep their places under Zen mode, so none grows in after it.
        if !zen_full && !editing {
            self.motion.forget_tabs(&live_tabs);
        }
        let zen_layer = zen.as_ref().map(|zen| self.render_zen(zen, pal, &mut drawn_browsers, cx));
        // Pages no longer drawn hide their native surfaces.
        let stale: Vec<String> = self.shown_browsers.difference(&drawn_browsers).cloned().collect();
        for id in stale {
            if let Some(PaneContent::Browser(browser)) = self.contents.get(&id) {
                browser.update(cx, |browser, _| browser.hide_page());
            }
        }
        self.shown_browsers = drawn_browsers;

        // Dividers.
        if self.maximized.is_none() && !zen_full && !editing {
            for divider in geometry::dividers(&self.layout) {
                root = root.child(self.render_divider(&divider, pal, cx));
            }
        }
        if editing {
            root = root.child(self.render_layout_editor(cx));
        }

        // The drop preview, the dragged tab and the status line draw over
        // pages (deferred draws go above native surfaces).
        root = root.child(deferred(self.render_overlay(pal, window, cx)).with_priority(1));
        if let Some((message, _)) = &self.status {
            root = root.child(
                deferred(
                    div().absolute().bottom(px(16.)).left_0().right_0().flex().justify_center().child(
                        div()
                            .px(px(12.))
                            .py(px(6.))
                            .rounded(px(8.))
                            .bg(pal.hover)
                            .border_1()
                            .border_color(pal.border)
                            .text_size(px(12.5))
                            .text_color(pal.text)
                            .child(message.clone()),
                    ),
                )
                .with_priority(1),
            );
        }
        // While a drag is pending or under way, the pointer is followed
        // anywhere in the window.
        if self.drag.active() {
            let listener = entity.clone();
            root = root.child(
                canvas(|_, _, _| (), move |_, _, window, _| drag::listen(listener.clone(), window))
                    .absolute()
                    .size_0(),
            );
        }
        // The area's origin in the window, for pointer positions. A cell,
        // not the entity: writing the view's own state while it paints
        // would mark it changed and build it again every frame.
        let origin = self.drag.origin_cell();
        root = root.child(
            canvas(move |bounds, _, _| origin.set(bounds.origin), |_, _, _, _| {})
                .absolute()
                .size_full(),
        );

        if self.motion.animating() || self.zen.animating() {
            // Off-screen checks draw each frame themselves (`check`).
            if !super::perf::DRIVEN.load(std::sync::atomic::Ordering::Relaxed) {
                window.request_animation_frame();
            }
        } else {
            self.motion.clock.idle();
        }
        self.motion.frames = self.motion.frames.wrapping_add(1);
        // The right pane toggle, at the window's top right (`.window-sidebar-toggle`).
        if editing {
            // Disabled while editing the layout.
            root = root.child(
                div()
                    .absolute()
                    .top(px(5.))
                    .right(px(4.))
                    .size(px(icons::boxes::ICON_BUTTON))
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(0.5)
                    .child(icons::icon("panel-right", icons::DEFAULT, pal.muted)),
            );
        } else if !zen_full {
            root = root.child(div().absolute().top(px(5.)).right(px(4.)).child(self.render_toggle(super::toggles::Slot::Right, pal, cx)));
        }
        let ribbon = (!zen_full).then(|| self.render_ribbon(pal, cx));
        super::perf::record_render(started);
        let root_view = super::switching::listeners(div().id("pane-workspace"), cx);
        // ⌃⌥Q, ⌃⌥E and ⌃1–⌃9 (`spaces`).
        let root_view = super::spaces::listeners(root_view, cx);
        // ⇧⌘H, ⇧⌘O, ⌘D and the History and Bookmarks menus (`browsing_host`).
        let vault = self.vault.clone();
        let root_view = Self::browsing_actions(root_view, &vault, cx);
        root_view
            .key_context(super::CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::on_split_right))
            .on_action(cx.listener(Self::on_add_to_chat))
            .on_action(cx.listener(Self::on_split_down))
            .on_action(cx.listener(Self::on_toggle_maximize))
            .on_action(cx.listener(Self::on_focus_next))
            .on_action(cx.listener(Self::on_focus_previous))
            .on_action(cx.listener(Self::on_close))
            .on_action(cx.listener(Self::on_keep))
            .on_action(cx.listener(Self::on_new_tab))
            .on_action(cx.listener(Self::on_search_notes))
            .on_action(cx.listener(Self::on_search_tabs))
            .on_action(cx.listener(Self::on_new_note))
            .on_action(cx.listener(Self::on_new_note_options))
            .on_action(cx.listener(Self::on_daily_note))
            .on_action(cx.listener(Self::on_insert_template))
            .on_action(cx.listener(Self::on_toggle_zen))
            .size_full()
            .relative()
            .flex()
            .bg(pal.sidebar)
            .font_family(UI_FONT)
            .children(ribbon)
            .when(!zen_full, |this| this.child(root))
            .children(zen_layer)
    }
}

impl PaneWorkspace {
    #[allow(clippy::too_many_arguments)]
    fn render_group(
        &mut self,
        group: &Group,
        rect: Bounds<Pixels>,
        target: Bounds<Pixels>,
        covered: bool,
        pal: Pal,
        drawn_browsers: &mut HashSet<String>,
        live_tabs: &mut HashSet<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Laid out at the size drawn this frame, so the note's centred column
        // moves with the pane and never jumps; a pane growing from nothing
        // is laid out at a usable size meanwhile, clipped.
        let inner = size(
            rect.size.width.max(target.size.width.min(px(240.))),
            rect.size.height.max(target.size.height.min(px(160.))),
        );
        let covered = covered || rect != target;
        let insets = self.header_insets(target);
        let header = self.render_header(group, rect, f32::from(inner.width), insets, pal, live_tabs, window, cx);
        let content_size = size(inner.width, (inner.height - px(HEADER_HEIGHT)).max(px(0.)));
        let content = self.render_content(group, content_size, covered, pal, drawn_browsers, cx);
        let group_id = group.id.clone();
        let active = group.active_view.clone();
        let lead_x = f32::from(target.origin.x) > 0.5;
        let lead_y = f32::from(target.origin.y) > 0.5;
        div()
            .id(SharedString::from(format!("group-{}", group.id)))
            .absolute()
            .left(rect.origin.x)
            .top(rect.origin.y)
            .w(rect.size.width)
            .h(rect.size.height)
            .overflow_hidden()
            .bg(pal.surface)
            // A press anywhere in a group makes it active (`onPointerDownCapture`).
            .capture_any_mouse_down(cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                if let Some(active) = &active
                    && this.active_pane().as_deref() != Some(active.as_str())
                {
                    this.activate(active, false, window, cx);
                }
                let _ = &group_id;
            }))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(inner.width)
                    .h(inner.height)
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(content),
            )
            // Dockview's separator: a 1px line on the leading edge of every
            // group after the first in a split.
            .when(lead_x, |this| this.child(div().absolute().top_0().left_0().w(px(1.)).h_full().bg(pal.border)))
            .when(lead_y, |this| this.child(div().absolute().top_0().left_0().h(px(1.)).w_full().bg(pal.border)))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_header(
        &mut self,
        group: &Group,
        rect: Bounds<Pixels>,
        width: f32,
        insets: (f32, f32),
        pal: Pal,
        live_tabs: &mut HashSet<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = (width - insets.0 - insets.1).max(0.);
        let dragged = self.drag.dragged_pane();
        let slot: Option<StripSlot> = self.drag.slot_for(&group.id);
        // The dragged tab leaves its strip; a strip it hovers opens a gap.
        let views: Vec<String> = group.views.iter().filter(|v| Some(v.as_str()) != dragged.as_deref()).cloned().collect();
        let gap = match &slot {
            Some(slot) => Some((slot.index, slot.width)),
            None => self.drag.source_gap(&group.id, &group.views),
        };
        let active = group.active_view.as_deref().filter(|a| Some(*a) != dragged.as_deref()).map(str::to_owned);
        let strip = self.strip(&group.id, &views, active.as_deref(), width, gap, window);
        let maximized = self.is_maximized(&group.id);
        let lane_x = f32::from(rect.origin.x) + insets.0;
        // Wheel and trackpad scroll an overflowing strip; a notched wheel's
        // steps glide.
        let scroll = self.motion.strip_scroll(&group.id, strip.scroll);
        let strip = Strip { scroll, ..strip };
        let scroll_group = group.id.clone();
        let mut lane = div()
            .id(SharedString::from(format!("lane-{}", group.id)))
            .relative()
            .h(px(TAB_HEIGHT))
            .w(px(strip.lane))
            .flex_none()
            .overflow_hidden()
            .on_scroll_wheel(cx.listener(move |this, event: &ScrollWheelEvent, _, cx| this.scroll_strip(&scroll_group, event, cx)));
        for tab in &strip.tabs {
            live_tabs.insert(tab.pane.clone());
            let (x, w) = self.motion.tab(&tab.pane, &group.id, lane_x, tab.x - strip.scroll, tab.width);
            let is_active = active.as_deref() == Some(tab.pane.as_str());
            // A tab growing from an icon shows its label once there's room
            // for a few characters, never a lone ellipsis.
            let icon_only = tab.icon || w < 60. || w < tab.width * 0.75;
            lane = lane.child(self.render_tab(&group.id, &tab.pane, x, w, icon_only, is_active, pal, cx));
        }
        if let Some(slot) = &slot {
            // Where the tab will land: a 2px accent bar in the opened gap.
            let x = strip.tabs.get(slot.index).map_or_else(
                || strip.tabs.last().map_or(0., |t| t.x + t.width),
                |t| t.x - slot.width,
            ) - strip.scroll;
            lane = lane.child(
                div()
                    .absolute()
                    .top(px(4.))
                    .left(px(x + 2.))
                    .w(px((slot.width - 4.).max(0.)))
                    .h(px(TAB_HEIGHT - 8.))
                    .rounded(px(5.))
                    .bg(pal.drop_fill)
                    .child(div().absolute().left(px(-3.)).top_0().bottom_0().w(px(2.)).rounded(px(1.)).bg(pal.accent)),
            );
        }
        let group_id = group.id.clone();
        let workspace = cx.entity().downgrade();
        let new_tab = {
            use gpui_kit::component::menu::ContextMenuExt as _;
            let tip = if crate::browsing::settings::new_tab_opens_page() { "New tab: address bar" } else { "New tab" };
            self.header_button(
                SharedString::from(format!("new-tab-{}", group.id)),
                "plus",
                pal,
                cx.listener({
                    let group = group_id.clone();
                    move |this, _: &ClickEvent, window, cx| this.new_tab(Some(&group), window, cx)
                }),
            )
            .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx))
            // Right-click: what new tabs open (Settings → Web pages → New tabs open).
            .context_menu(menus::new_tab_choice)
        };
        let mut actions = div().flex().flex_none().items_center().h_full().gap(px(ACTIONS_GAP)).px(px(ACTIONS_PADDING));
        if strip.plan.list {
            actions = actions.child(
                icons::button(SharedString::from(format!("list-tabs-{}", group.id)), "chevron-down", icons::PANE, CONTROL, pal.muted)
                    .tooltip("List tabs")
                    .dropdown_menu_with_anchor(Anchor::TopRight, menus::tab_list(workspace.clone(), group_id.clone())),
            );
        }
        if strip.plan.maximize {
            let (path, label) = if maximized { ("minimize-2", "Restore panes") } else { ("maximize-2", "Maximize pane (⌘⇧M)") };
            let group = group_id.clone();
            actions = actions.child(
                self.header_button(SharedString::from(format!("maximize-{}", group_id)), path, pal, cx.listener(move |this, _: &ClickEvent, window, cx| this.toggle_maximize(&group, window, cx)))
                    .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(label).build(window, cx)),
            );
        }
        let active_pane = group.active_view.clone().unwrap_or_default();
        actions = actions.child(
            icons::button(SharedString::from(format!("pane-actions-{}", group.id)), "ellipsis", icons::PANE, CONTROL, pal.muted)
                .tooltip("Pane actions")
                .dropdown_menu_with_anchor(Anchor::TopRight, menus::pane_actions(workspace.clone(), active_pane)),
        );
        // The top row shares the titlebar: its empty space moves the window.
        let top_row = f32::from(rect.origin.y) < 0.5;
        div()
            .h(px(HEADER_HEIGHT))
            .w_full()
            .flex_none()
            .flex()
            .items_start()
            .pl(px(insets.0))
            .pr(px(insets.1))
            .bg(pal.sidebar)
            .border_b_1()
            .border_color(pal.border)
            .child(lane)
            .child(div().flex().flex_none().items_center().h(px(TAB_HEIGHT)).px(px(ACTIONS_PADDING)).child(new_tab))
            .child(div().flex_1().h(px(TAB_HEIGHT)).when(top_row, |this| this.on_mouse_down(MouseButton::Left, titlebar_press)))
            .child(div().h(px(TAB_HEIGHT)).flex().items_center().child(actions))
            .into_any_element()
    }

    fn header_button(&self, id: SharedString, name: &str, pal: Pal, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(CONTROL))
            .rounded(px(5.))
            .cursor_pointer()
            .text_color(pal.muted)
            .hover(|s| s.bg(pal.hover).text_color(pal.hover_text))
            .child(icons::icon(name, icons::PANE, pal.muted))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            // Right-clicks are for context menus, not the button.
            .on_click(move |event, window, cx| {
                if event.standard_click() {
                    on_click(event, window, cx)
                }
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn render_tab(&self, group: &str, pane: &str, x: f32, width: f32, icon_only: bool, active: bool, pal: Pal, cx: &mut Context<Self>) -> AnyElement {
        let title = self.title(pane);
        let descriptor = self.pane(pane).cloned();
        let preview = descriptor.as_ref().is_some_and(|p| p.is_preview());
        let kind = descriptor.as_ref().map_or("", |p| p.kind.as_str()).to_owned();
        let hover_group = SharedString::from(format!("tab-hover-{pane}"));
        let (text, icon_color) = if active { (pal.tab_active_text, pal.tab_active_text) } else { (pal.muted, pal.muted) };
        // `.is-unloaded`: an unloaded tab's icon and title at half opacity.
        let unloaded = self.lifecycle.unloaded.contains(pane);
        let id = pane.to_owned();
        let close = {
            let id = id.clone();
            div()
                .id(SharedString::from(format!("tab-close-{pane}")))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .when(!icon_only, |this| this.w(px(22.)).h(px(24.)))
                .when(icon_only, |this| {
                    this.absolute().top(px(2.)).right_0().size(px(15.)).rounded_full().bg(pal.tab_hover).border_1().border_color(pal.border)
                })
                .when(!active || icon_only, |this| this.opacity(0.).group_hover(hover_group.clone(), |s| s.opacity(1.)))
                .hover(|s| s.bg(pal.hover))
                .child(icons::icon("x", if icon_only { icons::BADGE } else { icons::CLOSE }, if active { pal.tab_active_text } else { pal.muted }))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    if event.standard_click() {
                        this.close(&id, window, cx)
                    }
                }))
        };
        let label = div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_size(px(12.))
            .line_height(px(18.))
            .text_color(text)
            .when(active, |this| this.font_weight(FontWeight::SEMIBOLD))
            .when(preview, |this| this.italic())
            .when(unloaded, |this| this.opacity(0.5))
            .child(title.title.clone());
        let dot = div().flex_none().size(px(6.)).rounded_full().bg(pal.muted);
        // A web page's favicon: the page's own, else (unloaded, or before it
        // loads) the one history keeps for its address; the globe otherwise.
        let favicon = (kind == "browser")
            .then(|| title.favicon.clone().or_else(|| descriptor.as_ref().and_then(|p| p.resource.as_deref()).and_then(crate::browsing::stored_page_icon)))
            .flatten();
        // `PaneTab`'s tooltip: the title, then the path or address when it
        // isn't the title, and the preview hint; only when the tab hides or
        // truncates its title, or has a path or preview to add.
        let path = descriptor.as_ref().and_then(|p| p.resource.clone()).filter(|resource| resource.as_str() != title.title.as_ref());
        let truncated = || {
            // The label's room: the padding, icon, gaps, unsaved dot and close button.
            let room = width - 12. - 8. - icons::PANE - 7. - 7. - 22. - if title.dirty { 6. + 7. } else { 0. };
            label_width(&title.title, active, cx) > room
        };
        let tip = (icon_only || path.is_some() || preview || truncated()).then(|| {
            let (heading, muted) = (title.title.clone(), pal.muted);
            move |window: &mut Window, cx: &mut App| {
                let (heading, path) = (heading.clone(), path.clone());
                gpui_kit::component::tooltip::Tooltip::element(move |_, _| {
                    let line = |text: String| div().max_w(px(360.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(13.)).text_color(muted).child(text);
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .py(px(2.))
                        .child(div().max_w(px(360.)).child(heading.clone()))
                        .when_some(path.clone(), |this, path| this.child(line(path)))
                        .when(preview, |this| this.child(line("Preview — double-click to keep open".into())))
                })
                .build(window, cx)
            }
        });
        let workspace = cx.entity().downgrade();
        let (group_id, pane_id) = (group.to_owned(), pane.to_owned());
        let tab = div()
            .id(SharedString::from(format!("tab-{pane}")))
            .group(hover_group.clone())
            .relative()
            .size_full()
            .flex()
            .items_center()
            .when(!icon_only, |this| this.gap(px(7.)).pl(px(12.)).pr(px(8.)))
            .when(icon_only, |this| this.justify_center())
            .when(active, |this| this.bg(pal.tab_active))
            .when(!active, |this| this.hover(|s| s.bg(pal.tab_hover).text_color(pal.tab_hover_text)))
            .child(div().flex().flex_none().when(unloaded, |this| this.opacity(0.5)).child(match favicon {
                Some(favicon) => img(favicon).size(px(icons::PANE)).flex_none().into_any_element(),
                None => icons::icon(icon_name(&kind), icons::PANE, icon_color).into_any_element(),
            }))
            .when(!icon_only, |this| this.child(label))
            .when(title.dirty && !icon_only, |this| this.child(dot))
            .child(close)
            .on_mouse_down(MouseButton::Left, cx.listener({
                let (group, pane) = (group_id.clone(), pane_id.clone());
                move |this, event: &MouseDownEvent, window, cx| this.tab_pressed(&group, &pane, event, window, cx)
            }))
            .on_mouse_down(MouseButton::Middle, cx.listener({
                let pane = pane_id.clone();
                move |this, _: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.close(&pane, window, cx);
                }
            }))
            .when_some(tip, |this, tip| this.tooltip(tip));
        use gpui_kit::component::menu::ContextMenuExt as _;
        div()
            .absolute()
            .top_0()
            .left(px(x))
            .w(px(width.max(0.)))
            .h(px(TAB_HEIGHT))
            .overflow_hidden()
            .child(tab.context_menu(move |menu, window, cx| menus::build_pane_actions(workspace.clone(), &pane_id, menu, window, cx)))
            .into_any_element()
    }

    fn render_content(
        &mut self,
        group: &Group,
        content_size: Size<Pixels>,
        covered: bool,
        pal: Pal,
        drawn_browsers: &mut HashSet<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let container = div().flex_1().min_h_0().w_full().relative().overflow_hidden();
        let Some(id) = group.active_view.clone() else { return container.into_any_element() };
        // Zen mode draws it over the window instead.
        if self.zen_draws(&id) {
            return container.bg(pal.surface).into_any_element();
        }
        // Each view is drawn cached at its pane's size: its own changes (a
        // keystroke, a scroll, a page frame) lay out and paint it alone and
        // never build the workspace again (README, "Scrolling hitches").
        let style = || {
            let mut style = StyleRefinement::default();
            style.size.width = Some(content_size.width.into());
            style.size.height = Some(content_size.height.into());
            style
        };
        match self.contents.get(&id) {
            Some(PaneContent::Note(note)) => container.child(note.clone().cached(style())).into_any_element(),
            // While its pane moves, or something moves over it, the page is
            // frozen: its last frame is painted, pinned top-left, and the
            // page itself resizes once, when the motion ends.
            Some(PaneContent::Browser(browser)) => {
                let browser = browser.clone();
                // Only on a change, kept here: reading or updating the page's
                // view in this render would tie the workspace to its frames.
                if self.frozen_browsers.contains(&id) != covered {
                    browser.update(cx, |browser, cx| browser.freeze(covered, cx));
                    if covered {
                        self.frozen_browsers.insert(id.clone());
                    } else {
                        self.frozen_browsers.remove(&id);
                    }
                }
                if !covered {
                    drawn_browsers.insert(id.clone());
                }
                let _ = pal;
                container.child(browser.cached(style())).into_any_element()
            }
            Some(PaneContent::Files(explorer)) => container.child(explorer.clone().cached(style())).into_any_element(),
            Some(PaneContent::Launcher(launcher)) => container.child(launcher.clone().cached(style())).into_any_element(),
            Some(PaneContent::Epub(reader)) => container.child(reader.clone().cached(style())).into_any_element(),
            Some(PaneContent::Books(books)) => container.child(books.clone().cached(style())).into_any_element(),
            Some(PaneContent::Pdf(pdf)) => container.child(pdf.clone().cached(style())).into_any_element(),
            Some(PaneContent::Code(code)) => container.child(code.clone().cached(style())).into_any_element(),
            Some(PaneContent::Terminal(terminal)) => container.child(terminal.clone().cached(style())).into_any_element(),
            Some(PaneContent::Tool(tool)) => container.child(tool.view().cached(style())).into_any_element(),
            Some(PaneContent::Organize(view)) => container.child(view.view().cached(style())).into_any_element(),
            Some(PaneContent::Feeds(view)) => container.child(view.clone().cached(style())).into_any_element(),
            Some(PaneContent::Chat(view)) => container.child(view.clone().cached(style())).into_any_element(),
            Some(PaneContent::Piano(view)) => container.child(view.clone().cached(style())).into_any_element(),
            Some(PaneContent::Missing) => {
                let path = self.pane(&id).and_then(|p| p.resource.clone()).unwrap_or_default();
                let retry = id.clone();
                container
                    .child(empty_state(
                        "file-x",
                        "This note is missing.".into(),
                        format!("{path} isn't in the vault. Its pane stays here; retry once the file is back.").into(),
                        pal,
                    ))
                    .child(
                        div().absolute().bottom(px(48.)).left_0().right_0().flex().justify_center().child(
                            Button::new(SharedString::from(format!("retry-{id}")))
                                .label("Retry")
                                .small()
                                .on_click(cx.listener(move |this, _, window, cx| this.retry(&retry, window, cx))),
                        ),
                    )
                    .into_any_element()
            }
            // Shown before its view is built (a tab switched to, never shown
            // or unloaded): the note surface, then the view a frame later.
            None => container.bg(pal.surface).into_any_element(),
            Some(PaneContent::Unavailable) => {
                let kind = self.pane(&id).map(|p| p.kind.clone()).unwrap_or_default();
                container
                    .child(empty_state(
                        "panel-top",
                        format!("{kind} is not available in this version.").into(),
                        "This pane’s identity and settings are retained in your layout.".into(),
                        pal,
                    ))
                    .into_any_element()
            }
        }
    }

    fn render_empty(&self, pal: Pal, cx: &mut Context<Self>) -> AnyElement {
        div()
            .absolute()
            .size_full()
            .child(empty_state("panel-top", "Your workspace is clear.".into(), "Open a view or create a note to get started.".into(), pal))
            .child(
                div().absolute().bottom(px(40.)).left_0().right_0().flex().justify_center().gap(px(8.)).child(
                    Button::new("empty-files").label("Open Files").small().on_click(cx.listener(|this, _, window, cx| this.open_files(window, cx))),
                ).child(
                    Button::new("empty-note").label("New note").small().on_click(cx.listener(|this, _, window, cx| this.new_note(None, window, cx))),
                ),
            )
            .into_any_element()
    }

    fn render_divider(&mut self, divider: &Divider, pal: Pal, cx: &mut Context<Self>) -> AnyElement {
        let key = format!("{}:{:?}", divider.group, divider.edge);
        let pressed = self.drag.divider_key().as_deref() == Some(key.as_str());
        let fade = self.motion.divider_fade(&key);
        if pressed {
            fade.set(1., Duration::ZERO, true);
        }
        let opacity = fade.value();
        let (at, from, to) = (divider.at as f32, divider.from as f32, divider.to as f32);
        let hit = div().id(SharedString::from(format!("divider-{key}"))).absolute();
        let hit = if divider.vertical {
            hit.left(px(at - SASH / 2.)).top(px(from)).w(px(SASH)).h(px(to - from)).cursor_col_resize()
        } else {
            hit.top(px(at - SASH / 2.)).left(px(from)).h(px(SASH)).w(px(to - from)).cursor_row_resize()
        };
        let (group, edge) = (divider.group.clone(), divider.edge);
        let hover_key = key.clone();
        hit.when(opacity > 0.01, |this| this.child(div().size_full().bg(pal.accent).opacity(opacity)))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                let pressed = this.drag.divider_key().as_deref() == Some(hover_key.as_str());
                let reduce = this.motion.reduce;
                let fade = this.motion.divider_fade(&hover_key);
                if *hovered {
                    fade.set(1., Duration::from_millis(150), reduce);
                } else if !pressed {
                    fade.set(0., Duration::ZERO, reduce);
                }
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.divider_pressed(&group, edge, &key, event, window, cx);
            }))
            .into_any_element()
    }

    fn render_overlay(&mut self, pal: Pal, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut overlay = div().absolute().top_0().left_0().size_full();
        if let Some(preview) = &self.motion.preview {
            let rect = preview.rect.current();
            let opacity = preview.opacity.position.clamp(0., 1.);
            overlay = overlay.child(
                div()
                    .absolute()
                    .left(rect.origin.x)
                    .top(rect.origin.y)
                    .w(rect.size.width)
                    .h(rect.size.height)
                    .opacity(opacity)
                    .bg(pal.drop_fill)
                    .border_1()
                    .border_color(pal.accent)
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .when(!preview.label.is_empty(), |this| {
                        this.child(
                            div()
                                .max_w(rect.size.width - px(16.))
                                .px(px(10.))
                                .py(px(5.))
                                .rounded_full()
                                .bg(pal.accent)
                                .text_color(pal.accent_ink)
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(preview.label.clone()),
                        )
                    }),
            );
        }
        if let Some((pane, at, width)) = self.drag.ghost() {
            let title = self.title(&pane);
            let kind = self.pane(&pane).map(|p| p.kind.clone()).unwrap_or_default();
            let _ = window;
            overlay = overlay.child(
                div()
                    .absolute()
                    .left(at.x)
                    .top(at.y)
                    .w(px(width))
                    .h(px(TAB_HEIGHT))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .pl(px(12.))
                    .pr(px(8.))
                    .rounded(px(6.))
                    .bg(pal.tab_active)
                    .border_1()
                    .border_color(pal.border)
                    .shadow_lg()
                    .opacity(0.94)
                    .child(icons::icon(icon_name(&kind), icons::PANE, pal.tab_active_text))
                    .when(width > 40., |this| {
                        this.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.tab_active_text)
                                .child(title.title),
                        )
                    }),
            );
        }
        let _ = cx;
        overlay.into_any_element()
    }
}

fn empty_state(name: &str, title: SharedString, detail: SharedString, pal: Pal) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.))
        .p(px(24.))
        .text_color(pal.muted)
        .child(icons::icon(name, icons::DEFAULT, pal.muted))
        .child(div().text_size(px(14.)).child(title))
        .child(div().max_w(px(320.)).text_size(px(12.)).text_center().child(detail))
}

/// A press on the titlebar's empty space moves the window; a double-click
/// zooms it, as the system titlebar does.
pub(super) fn titlebar_press(event: &MouseDownEvent, window: &mut Window, cx: &mut App) {
    cx.stop_propagation();
    use std::sync::atomic::Ordering;
    // Off-screen checks count the requests instead: a zoom would bring the
    // hidden window on screen.
    let checking = super::perf::DRIVEN.load(Ordering::Relaxed);
    if event.click_count >= 2 {
        super::perf::ZOOMS.fetch_add(1, Ordering::Relaxed);
        if !checking {
            window.titlebar_double_click();
        }
    } else {
        super::perf::WINDOW_MOVES.fetch_add(1, Ordering::Relaxed);
        if !checking {
            window.start_window_move();
        }
    }
}

impl PaneWorkspace {
    /// Scrolls an overflowing tab strip: either wheel axis moves it
    /// sideways. Trackpad deltas apply at once; a wheel's line steps glide.
    fn scroll_strip(&mut self, group: &str, event: &ScrollWheelEvent, cx: &mut Context<Self>) {
        let Some((max, active)) = self.motion.strip_extent.get(group).cloned() else { return };
        if max <= 0. {
            return;
        }
        let (delta, precise) = match event.delta {
            ScrollDelta::Pixels(delta) => (point(f32::from(delta.x), f32::from(delta.y)), true),
            ScrollDelta::Lines(delta) => (point(delta.x * 40., delta.y * 40.), false),
        };
        let amount = if delta.x.abs() > delta.y.abs() { delta.x } else { delta.y };
        let current = self.motion.strip_scrolled.get(group).map(|(o, _)| *o).or_else(|| self.motion.strip_springs.get(group).map(|s| s.target)).unwrap_or(0.);
        let next = (current - amount).clamp(0., max);
        self.motion.strip_scrolled.insert(group.to_owned(), (next, active));
        if precise && let Some(spring) = self.motion.strip_springs.get_mut(group) {
            spring.target = next;
            spring.snap();
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// The ribbon (`Ribbon.tsx`, `.workspace-ribbon`): its own view,
    /// drawn from the vault's ribbon layout (`super::ribbon`).
    fn render_ribbon(&mut self, _pal: Pal, cx: &mut Context<Self>) -> AnyElement {
        self.ribbon_entity(cx).into_any_element()
    }

    /// A pane toggle (`PaneToggle.tsx`): a click shows or hides its target;
    /// a right-click, or a click without a target, chooses the target.
    fn render_toggle(&mut self, slot: super::toggles::Slot, pal: Pal, cx: &mut Context<Self>) -> AnyElement {
        use super::toggles::Slot;
        let target = self.toggle_target(slot);
        let shown = target.as_ref().is_some_and(|t| self.target_visible(t));
        let name = if slot == Slot::Left { "panel-left" } else { "panel-right" };
        let label: SharedString = match &target {
            Some(target) => {
                let names: Vec<String> = target.groups().iter().map(|g| self.group_title(g)).collect();
                let column = matches!(target, pane_layout::toggle::ToggleTarget::Column(_));
                format!("{} {}{}", if shown { "Hide" } else { "Show" }, if column { "column: " } else { "" }, names.join(" + ")).into()
            }
            None => "Choose pane or column".into(),
        };
        let workspace = cx.entity().downgrade();
        let id = if slot == Slot::Left { "toggle-left" } else { "toggle-right" };
        use gpui_kit::component::menu::ContextMenuExt as _;
        let has_target = target.is_some();
        let button = div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            // The ribbon's 34 × 32 item, or `.window-sidebar-toggle`'s 30px `.icon-button`.
            .when(slot == Slot::Left, |this| this.w(px(icons::boxes::RIBBON[0])).h(px(icons::boxes::RIBBON[1])))
            .when(slot == Slot::Right, |this| this.size(px(icons::boxes::ICON_BUTTON)))
            .rounded(px(5.))
            .hover(|s| s.bg(pal.hover))
            // `--muted` whether or not the target shows, as `.icon-button` draws it.
            .child(icons::icon(name, icons::DEFAULT, pal.muted))
            .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(window, cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if has_target && event.standard_click() {
                    this.toggle_pane(slot, window, cx);
                }
            }));
        div().child(button.context_menu(move |menu, window, cx| menus::toggle_targets(workspace.clone(), slot, menu, window, cx))).into_any_element()
    }
}

/// A tab label's width at 12 px, to tell whether the tab truncates it. The
/// advances' sum, without kerning: close enough to decide on a tooltip.
fn label_width(text: &str, semibold: bool, cx: &App) -> f32 {
    use gpui_kit::component::ActiveTheme as _;
    let mut label = font(cx.theme().font_family.clone());
    if semibold {
        label.weight = FontWeight::SEMIBOLD;
    }
    let system = cx.text_system();
    let id = system.resolve_font(&label);
    text.chars().map(|c| system.advance(id, px(12.), c).map_or(0., |size| f32::from(size.width))).sum()
}
