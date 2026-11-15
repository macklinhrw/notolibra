//! Reading an explainer as a book (docs/learn-dashboard.md): the reading
//! settings and their popover, the outline beside the page, the progress
//! bar at its foot, and where the reader left off, kept across runs.
//!
//! - **Settings** are the app's, per vault (`learn-reading.json` in the
//!   support folder, with the lesson used last), with the ebook reader's
//!   controls: text size, line spacing, width and font.
//! - **The outline** (`learn::explainer::reading::outline`) lists sections
//!   and their subheads; where each is drawn is recorded as the page paints
//!   (`Draw::marked`), so the current one follows the scroll.
//! - **Progress** is by scroll at the reading line (`reading_line`); the
//!   minutes left come from each part's reading time.
//! - **Kept** in `learn-explainers.json` under `reading`
//!   (`learn::explainer::reading::Progress`): where it was left, the
//!   furthest point, the time on the page, read or not.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use learn::explainer::doc::{Block, Doc};
use learn::explainer::reading::{self as model, Outline, Placed, Progress};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use ui::StyledExt as _;
use ui::press::PressOutside as _;

use super::view::Draw;
use crate::learn::pane::LearnPane;

pub const FILE: &str = "learn-reading.json";
/// The key progress is kept under, in `learn-explainers.json`.
pub const KEY: &str = "reading";
/// Prose sizes the stepper goes between.
pub const MIN_SIZE: f32 = 14.;
pub const MAX_SIZE: f32 = 24.;
pub const DEFAULT_SIZE: f32 = 17.;
/// Time on the page: a gap longer than this between scrolls, moves and clicks isn't counted.
const IDLE: Duration = Duration::from_secs(180);
/// Panes this wide or wider show the outline beside the page; narrower, over it.
pub const OUTLINE_DOCK: f32 = 980.;
pub const OUTLINE_WIDTH: f32 = 248.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LineSpacing {
    Tight,
    #[default]
    Normal,
    Loose,
}

impl LineSpacing {
    pub const ALL: [LineSpacing; 3] = [LineSpacing::Tight, LineSpacing::Normal, LineSpacing::Loose];
    /// Lines as a multiple of the prose size (Normal is the house style's 1.7).
    pub fn ratio(self) -> f32 {
        match self {
            LineSpacing::Tight => 1.5,
            LineSpacing::Normal => 1.7,
            LineSpacing::Loose => 1.9,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Width {
    Narrow,
    #[default]
    Medium,
    Wide,
}

impl Width {
    pub const ALL: [Width; 3] = [Width::Narrow, Width::Medium, Width::Wide];
    /// The prose column (Medium is the house style's 720).
    pub fn prose(self) -> f32 {
        match self {
            Width::Narrow => 600.,
            Width::Medium => 720.,
            Width::Wide => 840.,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Font {
    /// The vault's note font.
    #[default]
    Note,
    Charter,
    Iowan,
    Sans,
}

impl Font {
    pub const ALL: [(Font, &'static str); 4] =
        [(Font::Note, "Note"), (Font::Charter, "Charter"), (Font::Iowan, "Iowan"), (Font::Sans, "Sans")];
    pub fn family(self, note: &SharedString) -> SharedString {
        match self {
            Font::Note => note.clone(),
            Font::Charter => "Charter".into(),
            Font::Iowan => "Iowan Old Style".into(),
            Font::Sans => ui::FONT.into(),
        }
    }
}

/// How explainers are set, for the whole app (per vault).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReadingSettings {
    /// The prose's size; the rest of the page scales with it.
    pub size: f32,
    pub line: LineSpacing,
    pub width: Width,
    pub font: Font,
}

impl Default for ReadingSettings {
    fn default() -> Self {
        ReadingSettings { size: DEFAULT_SIZE, line: LineSpacing::Normal, width: Width::Medium, font: Font::Note }
    }
}

impl ReadingSettings {
    /// The page's text scale.
    pub fn scale(&self) -> f32 {
        self.size / DEFAULT_SIZE
    }

    fn clamped(mut self) -> Self {
        self.size = self.size.clamp(MIN_SIZE, MAX_SIZE).round();
        self
    }
}

// ---------- kept across runs ----------

fn file() -> Option<PathBuf> {
    crate::vaults::support_dir().map(|dir| dir.join(FILE))
}

fn read_vault(vault: &Path) -> Map<String, Value> {
    let all: Value =
        file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    match all.get(vault.to_string_lossy().as_ref()) {
        Some(Value::Object(map)) => map.clone(),
        _ => Map::new(),
    }
}

fn write_vault(vault: &Path, key: &str, value: Value) {
    let Some(file) = file() else { return };
    let mut all: Map<String, Value> = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let entry = all.entry(vault.to_string_lossy().into_owned()).or_insert_with(|| Value::Object(Map::new()));
    if let Value::Object(map) = entry {
        map.insert(key.to_owned(), value);
    }
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let temp = file.with_extension("json.tmp");
    if std::fs::write(&temp, serde_json::to_string_pretty(&Value::Object(all)).unwrap_or_default()).is_ok() {
        let _ = std::fs::rename(&temp, &file);
    }
}

pub fn load_settings(vault: &Path) -> ReadingSettings {
    read_vault(vault).get("settings").and_then(|v| serde_json::from_value::<ReadingSettings>(v.clone()).ok()).unwrap_or_default().clamped()
}

pub fn save_settings(vault: &Path, settings: &ReadingSettings) {
    write_vault(vault, "settings", serde_json::to_value(settings).unwrap_or(Value::Null));
}

/// The lesson used last, which Learn opens on.
pub fn load_last_lesson(vault: &Path) -> Option<String> {
    read_vault(vault).get("lastLesson").and_then(Value::as_str).map(str::to_owned)
}

pub fn save_last_lesson(vault: &Path, lesson: &str) {
    if load_last_lesson(vault).as_deref() != Some(lesson) {
        write_vault(vault, "lastLesson", Value::String(lesson.to_owned()));
    }
}

/// Whether tutor mode was on (docs/learn.md → Tutor mode).
pub fn load_tutor_mode(vault: &Path) -> bool {
    read_vault(vault).get("tutorMode").and_then(Value::as_bool).unwrap_or(false)
}

pub fn save_tutor_mode(vault: &Path, on: bool) {
    if load_tutor_mode(vault) != on {
        write_vault(vault, "tutorMode", Value::Bool(on));
    }
}

/// The vault's lessons, knowing which explainers the learner has started
/// (a new memory waits for its skill's: `LessonData::memory_ready`).
/// Off the UI thread.
pub fn scan_library(vault: &Path) -> learn::library::Library {
    let mut library = learn::library::Library::scan(vault, chrono::Local::now().date_naive());
    let records = load_records(vault);
    library.set_reading(|page| records.get(page).is_some_and(started));
    // Cards taught in an explainer's section are taught once it is read past.
    library.set_explainer_progress(
        |page| records.get(page).map(|r| (r.furthest, r.read)),
        |page| std::fs::read_to_string(vault.join(page)).ok(),
    );
    library
}

/// An explainer begun: opened, or read some way.
pub fn started(progress: &Progress) -> bool {
    progress.status() != learn::explainer::reading::Status::NotStarted
}

/// Every explainer's kept progress in the vault, by its vault path.
pub fn load_records(vault: &Path) -> HashMap<String, Progress> {
    super::store::load_vault(vault)
        .into_iter()
        .filter_map(|(page, entry)| entry.get(KEY).and_then(|v| serde_json::from_value::<Progress>(v.clone()).ok()).map(|p| (page, p)))
        .collect()
}

/// Explainers' reading times (seconds), by path, kept for the process
/// while their files are unchanged (the scan asks again on every change).
static ESTIMATES: std::sync::Mutex<Option<HashMap<PathBuf, (std::time::SystemTime, u64, f32)>>> = std::sync::Mutex::new(None);

/// An explainer's reading time in seconds, read from its file. Off the UI thread.
pub fn estimate(file: &Path) -> Option<f32> {
    let meta = std::fs::metadata(file).ok()?;
    let stamp = (meta.modified().ok()?, meta.len());
    if let Some((when, len, seconds)) = ESTIMATES.lock().ok()?.get_or_insert_with(HashMap::new).get(file)
        && (*when, *len) == stamp
    {
        return Some(*seconds);
    }
    let html = std::fs::read_to_string(file).ok()?;
    let seconds = model::outline(&learn::explainer::doc::parse(&html)).total_seconds();
    ESTIMATES.lock().ok()?.get_or_insert_with(HashMap::new).insert(file.to_owned(), (stamp.0, stamp.1, seconds));
    Some(seconds)
}

// ---------- the open page ----------

/// An open explainer's outline, and where its entries were last drawn.
pub struct OutlineState {
    pub outline: Outline,
    /// The block that starts each entry (its address), to its entry.
    pub keys: Rc<HashMap<usize, usize>>,
    /// Each entry's top as last painted (window y).
    pub marks: Rc<RefCell<Vec<Option<Pixels>>>>,
}

impl OutlineState {
    pub fn of(doc: &Doc) -> OutlineState {
        let (outline, blocks) = model::outline_with_blocks(doc);
        let keys = blocks.iter().enumerate().map(|(i, b)| (*b as *const Block as usize, i)).collect();
        let n = outline.entries.len();
        OutlineState { outline, keys: Rc::new(keys), marks: Rc::new(RefCell::new(vec![None; n])) }
    }
}

/// What the reader is doing on the open page.
#[derive(Default)]
pub struct Reader {
    pub outline: Option<OutlineState>,
    /// Kept progress, updated as the page is read.
    pub progress: RefCell<Progress>,
    /// Where to scroll once the page is laid out (reopened).
    pub restore: Cell<Option<(f32, f32)>>,
    /// The text kept in place while the page lays out again after a reading
    /// setting changed (`Anchor`).
    pub anchor: Rc<Cell<Option<Anchor>>>,
    /// The last scroll, pointer move or click, for the time on the page.
    pub touched: Cell<Option<Instant>>,
    /// Saving, a second after scrolling stops.
    pub save: RefCell<Option<Task<()>>>,
    /// The track at the foot (for clicks and drags on it), and a drag on it.
    pub track: Rc<Cell<Bounds<Pixels>>>,
    pub scrubbing: Cell<bool>,
    /// The outline and settings buttons as last drawn (verification runs click them).
    pub outline_button_at: Rc<Cell<Bounds<Pixels>>>,
    pub settings_button_at: Rc<Cell<Bounds<Pixels>>>,
    /// The outline's rows as last drawn (verification runs click them).
    pub rows: Rc<RefCell<HashMap<usize, Bounds<Pixels>>>>,
}

/// The block at the view's top held where it was while the page lays out
/// again after a reading setting changed, as browsers anchor scrolling: the
/// page's block (a paragraph, a heading, a figure) at the view's top and
/// how far into it, kept until `until` (math, figures and the rest can lay
/// out a frame or more later) or until the reader scrolls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub block: usize,
    /// How far into the block the view's top was, of its height.
    pub into: f32,
    pub until: Instant,
    /// The scroll as the hold last left it: any other scroll (the wheel,
    /// Find, the outline, a link, keys) lets go of the block.
    pub last: Option<Pixels>,
}

/// How long a reopened page's place is held while its figures and math
/// finish laying out.
pub const OPEN_HOLD: Duration = Duration::from_secs(4);

/// How long the block is held after the last change.
const ANCHOR_HOLD: Duration = Duration::from_millis(1500);

/// The page's top-level blocks as laid out: each one's layout (this frame)
/// and where it was last placed (window coordinates).
#[derive(Default)]
pub struct Probes {
    ids: Vec<Option<LayoutId>>,
    pub placed: Vec<Option<Bounds<Pixels>>>,
}

impl Probes {
    /// The block reaching below `top`, and how far into it `top` is.
    pub fn at(&self, top: Pixels) -> Option<(usize, f32)> {
        self.placed.iter().enumerate().find_map(|(i, b)| {
            let b = (*b)?;
            (b.bottom() > top + px(1.) && b.size.height > px(0.)).then(|| (i, ((top - b.top()) / b.size.height).clamp(0., 1.)))
        })
    }
}

/// A top-level block of the page, its layout and place recorded (`Probes`).
pub struct Probe {
    pub child: AnyElement,
    pub index: usize,
    pub probes: Rc<RefCell<Probes>>,
}

impl IntoElement for Probe {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for Probe {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let id = self.child.request_layout(window, cx);
        let mut probes = self.probes.borrow_mut();
        if probes.ids.len() <= self.index {
            probes.ids.resize(self.index + 1, None);
        }
        probes.ids[self.index] = Some(id);
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        {
            let mut probes = self.probes.borrow_mut();
            if probes.placed.len() <= self.index {
                probes.placed.resize(self.index + 1, None);
            }
            probes.placed[self.index] = Some(bounds);
        }
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

/// The page's content, holding the anchored block in place in the same
/// frame the page is laid out again: after layout and before anything is
/// placed, it finds how far the block moved, shifts the page back by that
/// much for this frame, and moves the scroll there for the frames after.
/// Nothing is ever drawn at the wrong place.
pub struct Hold {
    pub child: AnyElement,
    pub probes: Rc<RefCell<Probes>>,
    pub anchor: Rc<Cell<Option<Anchor>>>,
    pub scroll: ScrollHandle,
}

impl IntoElement for Hold {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for Hold {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        self.probes.borrow_mut().ids.clear();
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut shift = px(0.);
        if let Some(a) = self.anchor.get() {
            let offset = self.scroll.offset();
            let moved = a.last.is_some_and(|last| (offset.y - last).abs() > px(0.5));
            if Instant::now() > a.until || moved {
                self.anchor.set(None);
            } else if let Some(id) = self.probes.borrow().ids.get(a.block).copied().flatten() {
                let block = window.layout_bounds(id);
                let view = self.scroll.bounds();
                let delta = block.top() + block.size.height * a.into - view.top();
                let mut y = offset.y;
                if delta.abs() > px(0.5) {
                    let max = self.scroll.max_offset().y;
                    y = (offset.y - delta).clamp(-max, px(0.));
                    shift = y - offset.y;
                    self.scroll.set_offset(point(offset.x, y));
                }
                self.anchor.set(Some(Anchor { last: Some(y), ..a }));
            }
        }
        if shift == px(0.) {
            self.child.prepaint(window, cx);
        } else {
            window.with_element_offset(point(px(0.), shift), |window| self.child.prepaint(window, cx));
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

/// Where the page is now, as the foot shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Position {
    /// 0 to 1: scrolled, of how far it scrolls.
    pub fraction: f32,
    pub seconds_left: f32,
    /// The outline entry the reading line is in.
    pub current: Option<usize>,
}

impl Draw<'_> {
    /// A block that starts an outline entry records where it's drawn.
    pub fn marked(&self, block: &Block, element: AnyElement) -> AnyElement {
        let Some(state) = self.page.reader.outline.as_ref() else { return element };
        let Some(&index) = state.keys.get(&(block as *const Block as usize)) else { return element };
        let marks = state.marks.clone();
        div()
            .relative()
            .w_full()
            .child(element)
            .child(
                canvas(
                    move |bounds, _, _| {
                        if let Some(slot) = marks.borrow_mut().get_mut(index) {
                            *slot = Some(bounds.origin.y);
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size(px(1.)),
            )
            .into_any_element()
    }
}

impl LearnPane {
    /// Where the open explainer is (None until it's laid out).
    pub fn explainer_position(&self) -> Option<Position> {
        let state = self.explainer.as_ref()?;
        let outline = state.reader.outline.as_ref()?;
        let view = f32::from(state.scroll.bounds().size.height);
        if view <= 0. {
            return None;
        }
        let max = f32::from(state.scroll.max_offset().y).max(0.);
        let scrolled = f32::from(-state.scroll.offset().y).clamp(0., max);
        let top = state.top.get();
        let placed = Placed { tops: outline.marks.borrow().iter().map(|m| m.map(|y| f32::from(y - top))).collect(), height: max + view };
        let line = model::reading_line(scrolled, max, view);
        Some(Position {
            fraction: if max <= 0.5 { 1. } else { scrolled / max },
            seconds_left: outline.outline.seconds_left(&placed, line),
            current: outline.outline.current(&placed, line),
        })
    }

    /// A scroll, pointer move or click on the page: time on it, and the furthest point.
    pub fn explainer_touched(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_ref() else { return };
        if state.loaded.is_none() || state.reader.restore.get().is_some() {
            return;
        }
        let now = Instant::now();
        let seconds = state.reader.touched.replace(Some(now)).map(|t| now - t).filter(|d| *d < IDLE).map_or(0., |d| d.as_secs_f32());
        let fraction = self.explainer_position().map(|p| p.fraction);
        if let Some(state) = self.explainer.as_ref() {
            let mut progress = state.reader.progress.borrow_mut();
            let was = (progress.read, (progress.furthest * 100.).round());
            progress.advance(fraction.unwrap_or(0.), seconds);
            let changed = was != (progress.read, (progress.furthest * 100.).round());
            drop(progress);
            if changed {
                cx.notify();
            }
        }
        self.save_reading_later(cx);
    }

    /// A pointer move over the page: time on it (saved with the next scroll or on leaving).
    pub fn explainer_moved(&mut self) {
        let Some(state) = self.explainer.as_ref() else { return };
        if state.loaded.is_none() || state.reader.restore.get().is_some() {
            return;
        }
        let now = Instant::now();
        let last = state.reader.touched.replace(Some(now));
        // Only once a second: moves come at the display's rate.
        if let Some(last) = last
            && now - last < Duration::from_secs(1)
        {
            state.reader.touched.set(Some(last));
            return;
        }
        let seconds = last.map(|t| now - t).filter(|d| *d < IDLE).map_or(0., |d| d.as_secs_f32());
        state.reader.progress.borrow_mut().seconds += seconds;
    }

    /// Saves the reading progress a second after the last scroll.
    fn save_reading_later(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_ref() else { return };
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let _ = this.update(cx, |this, _| this.save_reading());
        });
        *state.reader.save.borrow_mut() = Some(task);
    }

    /// Keeps where the open explainer is, and how far it has been read.
    pub fn save_reading(&mut self) {
        if self.agent_view {
            return;
        }
        let (Some(vault), Some(state)) = (self.vault.clone(), self.explainer.as_ref()) else { return };
        if state.loaded.is_none() {
            return;
        }
        // What's in sight counts as reached (a page shorter than the window is all of it).
        if state.reader.restore.get().is_none()
            && let Some(position) = self.explainer_position()
        {
            state.reader.progress.borrow_mut().advance(position.fraction, 0.);
        }
        let mut progress = state.reader.progress.borrow().clone();
        // Not laid out yet, or still going back to where it was: keep the old place.
        if state.reader.restore.get().is_none() && state.scroll.bounds().size.height > px(0.) {
            progress.y = f32::from(-state.scroll.offset().y).max(0.);
            progress.max = f32::from(state.scroll.max_offset().y).max(0.);
            // The place by content: the block held, or the one at the view's top.
            let at = match state.reader.anchor.get() {
                Some(a) => Some((a.block, a.into)),
                None => state.probes.borrow().at(state.scroll.bounds().top()),
            };
            if let Some((block, into)) = at {
                progress.block = Some(block);
                progress.into = into;
            }
        }
        if let Some(outline) = &state.reader.outline {
            progress.estimate = outline.outline.total_seconds();
        }
        let now = super::store::epoch_ms();
        progress.first.get_or_insert(now);
        progress.last = Some(now);
        *state.reader.progress.borrow_mut() = progress.clone();
        super::store::save(&vault, &state.path, KEY, serde_json::to_value(&progress).unwrap_or(Value::Null));
        // Begun: its skill's memories join the reviews.
        if started(&progress) {
            for data in &mut self.library.lessons {
                if !data.reading.contains(&state.path)
                    && (0..data.atoms.len()).any(|i| data.explainer_of(i).as_deref() == Some(state.path.as_str()))
                {
                    data.reading.insert(state.path.clone());
                }
            }
        }
        self.reading_records.insert(state.path.clone(), progress);
        // A card taught in a section just read past joins the reviews.
        self.refresh_card_places();
    }

    /// Scrolls back to where the page was left, once it is laid out.
    pub fn restore_explainer_scroll(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_ref() else { return };
        let Some((y, old_max)) = state.reader.restore.get() else { return };
        let max = f32::from(state.scroll.max_offset().y);
        if state.loaded.is_none() || state.scroll.bounds().size.height <= px(0.) {
            return;
        }
        let to = Progress { y, max: old_max, ..Progress::default() }.restore_to(max.max(0.));
        state.scroll.set_offset(point(px(0.), px(-to)));
        state.reader.restore.set(None);
        state.reader.touched.set(Some(Instant::now()));
        cx.notify();
    }

    pub fn toggle_explainer_outline(&mut self, cx: &mut Context<Self>) {
        self.outline_open = !self.outline_open;
        if self.outline_open {
            self.reading_settings_open = false;
        }
        cx.notify();
    }

    pub fn toggle_reading_settings(&mut self, cx: &mut Context<Self>) {
        self.reading_settings_open = !self.reading_settings_open;
        cx.notify();
    }

    /// A reading setting changed: kept, and the page laid out again at the same place.
    pub fn change_reading_settings(&mut self, change: impl FnOnce(&mut ReadingSettings), cx: &mut Context<Self>) {
        let mut settings = self.reading_settings;
        change(&mut settings);
        let settings = settings.clamped();
        if settings == self.reading_settings {
            return;
        }
        self.reading_settings = settings;
        if let Some(vault) = self.vault.as_ref().filter(|_| !self.agent_view) {
            save_settings(vault, &settings);
        }
        if let Some(state) = self.explainer.as_ref() {
            let until = Instant::now() + ANCHOR_HOLD;
            match state.reader.anchor.get() {
                // Still holding from a change a moment ago: the same text, held longer.
                Some(a) => state.reader.anchor.set(Some(Anchor { until, ..a })),
                None => {
                    // The block at the view's top, as last placed.
                    let at = state.probes.borrow().at(state.scroll.bounds().top());
                    match at {
                        Some((block, into)) => state.reader.anchor.set(Some(Anchor { block, into, until, last: None })),
                        None => {
                            // Nothing placed yet: the same share of the page.
                            let max = f32::from(state.scroll.max_offset().y);
                            if max > 0. {
                                state.reader.restore.set(Some((f32::from(-state.scroll.offset().y), max)));
                            }
                        }
                    }
                }
            }
        }
        cx.notify();
    }

    /// An outline entry clicked: its heading 16 pt below the top.
    pub fn scroll_explainer_to_entry(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(state) = self.explainer.as_ref() {
            state.reader.anchor.set(None);
        }
        let Some(state) = self.explainer.as_ref() else { return };
        let Some(outline) = state.reader.outline.as_ref() else { return };
        let Some(y) = outline.marks.borrow().get(index).copied().flatten() else { return };
        let max = state.scroll.max_offset().y;
        let offset = (y - state.top.get() - px(16.)).max(px(0.)).min(max);
        state.scroll.set_offset(point(px(0.), -offset));
        if self.width.get() < OUTLINE_DOCK {
            self.outline_open = false;
        }
        self.explainer_touched(cx);
        cx.notify();
    }

    /// A click or drag on the foot's track: the page scrolled there.
    pub fn scrub_explainer(&mut self, x: Pixels, cx: &mut Context<Self>) {
        if let Some(state) = self.explainer.as_ref() {
            state.reader.anchor.set(None);
        }
        let Some(state) = self.explainer.as_ref() else { return };
        let fraction = crate::reading::track_fraction(state.reader.track.get(), x);
        let max = state.scroll.max_offset().y;
        state.scroll.set_offset(point(px(0.), -(max * fraction)));
        self.explainer_touched(cx);
        cx.notify();
    }

    // ---------- drawing ----------

    /// The bar's reading buttons: the outline and the settings.
    /// The bar's outline button (on its left, beside Back).
    pub(in crate::learn) fn outline_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let at = self.explainer.as_ref().map(|s| s.reader.outline_button_at.clone()).unwrap_or_default();
        div().relative().child(ui::measure(at)).child(self.outline_toggle(cx))
    }

    fn outline_toggle(&self, cx: &mut Context<Self>) -> impl IntoElement {
        ui::Button::new("learn-explainer-outline")
            .icon("list-tree")
            .ghost()
            .selected(self.outline_open)
            .tooltip(if self.outline_open { "Hide the outline" } else { "Show the outline" })
            .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                // The press that just closed the floating outline leaves it closed.
                if !ui::press::reopens_click("learn-explainer-outline", event) {
                    this.toggle_explainer_outline(cx);
                }
            }))
    }

    /// The bar's reading settings button (on its right).
    pub(in crate::learn) fn settings_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let at = self.explainer.as_ref().map(|s| s.reader.settings_button_at.clone()).unwrap_or_default();
        div().relative().child(ui::measure(at)).child(self.settings_toggle(cx))
    }

    fn settings_toggle(&self, cx: &mut Context<Self>) -> impl IntoElement {
        ui::Button::new("learn-explainer-settings")
            .icon("a-large-small")
            .ghost()
            .selected(self.reading_settings_open)
            .tooltip("Reading settings")
            .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                // The press that just closed the settings leaves them closed.
                if !ui::press::reopens_click("learn-explainer-settings", event) {
                    this.toggle_reading_settings(cx);
                }
            }))
    }

    /// The outline: the page's title, then its sections and subheads, the
    /// current one marked. Docked beside the page, or floating over it.
    pub(in crate::learn) fn render_outline(
        &self,
        c: ui::Colors,
        docked: bool,
        position: Option<&Position>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.explainer.as_ref()?;
        let outline = state.reader.outline.as_ref()?;
        let current = position.and_then(|p| p.current);
        let title = state.loaded.as_ref().map(|l| l.doc.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| state.default_skill());
        let mut list = div().id("learn-outline-list").flex_1().min_h_0().overflow_y_scroll().px_2().pb_3().flex().flex_col().gap_px();
        if outline.outline.entries.is_empty() {
            list = list
                .child(div().px_2().py_1().text_style(ui::Type::Small).text_color(c.muted_foreground).child("This page has no sections."));
        }
        for (i, entry) in outline.outline.entries.iter().enumerate() {
            let here = current == Some(i);
            let ahead = current.is_none_or(|k| i > k);
            let mut row = ui::ListItem::new(("learn-outline-entry", i), entry.title.clone())
                .indent((entry.level as usize).saturating_sub(1))
                .selected(here);
            row = match entry.number {
                Some(n) => row.prefix(
                    div()
                        .w(px(14.))
                        .text_style(ui::Type::Small)
                        .tabular_nums()
                        .text_color(if here { c.foreground } else { c.muted_foreground })
                        .child(n.to_string()),
                ),
                None => row,
            };
            // Ahead of the reader, and the smallest heads: quieter.
            let quiet = (ahead && !here) || entry.level >= 3;
            let rows = state.reader.rows.clone();
            list = list.child(
                div()
                    .relative()
                    .when(quiet && !here, |d| d.opacity(0.72))
                    .child(row.on_click(cx.listener(move |this, _, _, cx| this.scroll_explainer_to_entry(i, cx))))
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                rows.borrow_mut().insert(i, bounds);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    ),
            );
        }
        let panel = div()
            .id("learn-outline")
            .w(px(OUTLINE_WIDTH))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .pt_4()
                    .pb_2()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child("Contents"))
                    .child(div().text_style(ui::Type::BodyStrong).line_clamp(3).child(title)),
            )
            .child(list);
        Some(if docked {
            panel.bg(c.surface).border_r_1().border_color(c.border).into_any_element()
        } else {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .child(ui::themed(
                    c.floating_scope(),
                    ui::floating_surface(&c).h_full().rounded_none().border_0().border_r_1().shadow_lg().child(panel),
                ))
                .close_on_press_outside(
                    "learn-explainer-outline",
                    cx.listener(|this, _, _, cx| {
                        this.outline_open = false;
                        cx.notify();
                    }),
                )
                .into_any_element()
        })
    }

    /// The foot: a thin track of how far the page is read, the section, and
    /// the percent and minutes left, as the ebook reader's footer.
    pub(in crate::learn) fn render_reading_foot(
        &self,
        c: ui::Colors,
        position: Option<&Position>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.explainer.as_ref()?;
        let outline = state.reader.outline.as_ref()?;
        let fraction = position.map_or(0., |p| p.fraction);
        let section = position
            .and_then(|p| p.current)
            .and_then(|i| outline.outline.entries.iter().take(i + 1).rev().find(|e| e.level == 1))
            .map(|e| match e.number {
                Some(n) => format!("{n} · {}", e.title),
                None => e.title.clone(),
            });
        let left = section.unwrap_or_else(|| {
            state.loaded.as_ref().map(|l| l.doc.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| state.default_skill())
        });
        let right = position.map(|p| {
            let percent = (p.fraction * 100.).round() as i32;
            if p.seconds_left < 1. && p.fraction >= 0.995 {
                format!("{percent}% · Done")
            } else {
                format!("{percent}% · {} left", crate::reading::duration(p.seconds_left as f64 / 60.))
            }
        });
        let track = state.reader.track.clone();
        let (line, done) = (c.border, c.muted_foreground);
        let scrubbing = state.reader.scrubbing.get();
        Some(
            div()
                .id("learn-explainer-foot")
                // The track shows while the foot is hovered (or dragged); the place and time always do.
                .group("learn-explainer-foot")
                .flex_none()
                .px_6()
                .pt_1()
                .pb(px(10.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .bg(c.background)
                .child(
                    div()
                        .id("learn-explainer-track")
                        .h(px(14.))
                        .w_full()
                        .cursor_pointer()
                        .when(!scrubbing, |d| d.opacity(0.).group_hover("learn-explainer-foot", |s| s.opacity(1.)))
                        .child(
                            canvas(
                                move |bounds, _, _| track.set(bounds),
                                move |bounds, _, window, _| crate::reading::paint_track(bounds, fraction, line, done, window),
                            )
                            .size_full(),
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                if let Some(state) = this.explainer.as_ref() {
                                    state.reader.scrubbing.set(true);
                                }
                                this.scrub_explainer(event.position.x, cx);
                            }),
                        )
                        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                            if this.explainer.as_ref().is_some_and(|s| s.reader.scrubbing.get())
                                && event.pressed_button == Some(MouseButton::Left)
                            {
                                this.scrub_explainer(event.position.x, cx);
                            }
                        }))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _, _, _| {
                                if let Some(state) = this.explainer.as_ref() {
                                    state.reader.scrubbing.set(false);
                                }
                            }),
                        )
                        .on_mouse_up_out(
                            MouseButton::Left,
                            cx.listener(|this, _, _, _| {
                                if let Some(state) = this.explainer.as_ref() {
                                    state.reader.scrubbing.set(false);
                                }
                            }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap_4()
                        .text_style(ui::Type::Small)
                        .text_color(c.muted_foreground)
                        .child(div().id("learn-explainer-foot-section").flex_1().min_w_0().truncate().child(left))
                        .children(right.map(|r| div().id("learn-explainer-foot-left").flex_none().tabular_nums().child(r))),
                )
                .into_any_element(),
        )
    }

    /// The settings popover, under the bar's button: text size, line
    /// spacing, width and font, with Reset. It takes all input while open.
    pub(in crate::learn) fn render_reading_settings(&self, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let s = self.reading_settings;
        let row = |label: &'static str, control: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(label))
                .child(control)
        };
        let size = ui::Stepper::new("learn-reading-size", format!("{}px", s.size as i32))
            .ends(div().font_family("Charter").text_size(px(13.)).child("A"), div().font_family("Charter").text_size(px(19.)).child("A"))
            .when(s.size > MIN_SIZE, |st| st.on_decrement(cx.listener(|this, _, _, cx| this.change_reading_settings(|s| s.size -= 1., cx))))
            .when(s.size < MAX_SIZE, |st| {
                st.on_increment(cx.listener(|this, _, _, cx| this.change_reading_settings(|s| s.size += 1., cx)))
            });
        let spacing = ui::Segmented::new("learn-reading-line")
            .segments(["Tight", "Normal", "Loose"])
            .selected(LineSpacing::ALL.iter().position(|l| *l == s.line).unwrap_or(1))
            .full_width()
            .on_change(cx.listener(|this, i: &usize, _, cx| {
                let line = LineSpacing::ALL[*i];
                this.change_reading_settings(|s| s.line = line, cx)
            }));
        let width = ui::Segmented::new("learn-reading-width")
            .segments(["Narrow", "Medium", "Wide"])
            .selected(Width::ALL.iter().position(|w| *w == s.width).unwrap_or(1))
            .full_width()
            .on_change(cx.listener(|this, i: &usize, _, cx| {
                let width = Width::ALL[*i];
                this.change_reading_settings(|s| s.width = width, cx)
            }));
        let note = crate::editor::theme::Theme::current(cx).body_family.clone();
        let fonts = div().flex().gap(px(6.)).children(Font::ALL.iter().map(|&(font, label)| {
            let sample =
                div().text_size(px(22.)).line_height(relative(1.2)).text_color(c.foreground).font_family(font.family(&note)).child("Aa");
            ui::ChoiceTile::new(SharedString::from(format!("learn-reading-font-{label}")), label)
                .preview(sample)
                .selected(s.font == font)
                .on_click(cx.listener(move |this, _, _, cx| this.change_reading_settings(|s| s.font = font, cx)))
        }));
        let changed = s != ReadingSettings::default();
        div()
            .id("learn-reading-settings")
            .absolute()
            .top(px(46.))
            .right(px(12.))
            .w(px(324.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .pt(px(14.))
            .px(px(14.))
            .pb(px(16.))
            .border_1()
            .border_color(c.border)
            .rounded(ui::radius::XL)
            .bg(c.surface)
            .elevation(ui::Elevation::Lg)
            .text_style(ui::Type::Body)
            .text_color(c.foreground)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .close_on_press_outside(
                "learn-explainer-settings",
                cx.listener(|this, _, _, cx| {
                    if this.reading_settings_open {
                        this.reading_settings_open = false;
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_style(ui::Type::Large).font_weight(FontWeight::SEMIBOLD).child("Reading settings"))
                    .child(
                        ui::Button::new("learn-reading-reset")
                            .label("Reset")
                            .icon("rotate-ccw")
                            .ghost()
                            .small()
                            .disabled(!changed)
                            .on_click(cx.listener(|this, _, _, cx| this.change_reading_settings(|s| *s = ReadingSettings::default(), cx))),
                    ),
            )
            .child(row("Text size", size.into_any_element()))
            .child(row("Line spacing", spacing.into_any_element()))
            .child(row("Width", width.into_any_element()))
            .child(row("Font", fonts.into_any_element()))
            .child(
                div()
                    .text_style(ui::Type::Caption)
                    .text_color(c.muted_foreground)
                    .child("For every explainer. Figures keep their own scale."),
            )
            .into_any_element()
    }

    /// Verification runs: the outline (level, number, title) and where the
    /// page is, once laid out.
    pub fn explainer_outline_for_test(&self) -> Option<(Vec<(u8, Option<usize>, String)>, Option<Position>)> {
        let state = self.explainer.as_ref()?;
        let outline = state.reader.outline.as_ref()?;
        Some((outline.outline.entries.iter().map(|e| (e.level, e.number, e.title.clone())).collect(), self.explainer_position()))
    }

    /// Verification runs: the outline's entries' tops as last drawn (content y).
    pub fn explainer_marks_for_test(&self) -> Vec<Option<f32>> {
        let Some(state) = self.explainer.as_ref() else { return Vec::new() };
        let top = state.top.get();
        state.reader.outline.as_ref().map(|o| o.marks.borrow().iter().map(|m| m.map(|y| f32::from(y - top))).collect()).unwrap_or_default()
    }

    /// Verification runs: the reader's chrome (outline open, settings open) and the settings.
    pub fn reading_chrome_for_test(&self) -> (bool, bool, ReadingSettings) {
        (self.outline_open, self.reading_settings_open, self.reading_settings)
    }

    /// Verification runs: an outline row's bounds as last drawn, and the foot's track.
    pub fn outline_row_for_test(&self, index: usize) -> Option<Bounds<Pixels>> {
        self.explainer.as_ref()?.reader.rows.borrow().get(&index).copied()
    }

    pub fn reading_track_for_test(&self) -> Option<Bounds<Pixels>> {
        self.explainer.as_ref().map(|s| s.reader.track.get())
    }

    pub fn set_reading_settings_for_test(&mut self, settings: ReadingSettings, cx: &mut Context<Self>) {
        self.change_reading_settings(|s| *s = settings, cx);
    }

    pub fn explainer_progress_for_test(&self) -> Option<Progress> {
        self.explainer.as_ref().map(|s| s.reader.progress.borrow().clone())
    }

    /// Verification runs: the explainers' kept progress, as the dashboard has it.
    pub fn reading_records_for_test(&self) -> HashMap<String, Progress> {
        self.reading_records.clone()
    }
}
