//! The artboard editor (`ArtboardEditor` in `src/artboard/editor.ts`): an item
//! store with grouped undo, a camera, and one live gesture session at a time.
//! A session keeps every item's starting state and applies the total change
//! since the press, so a drag that returns to its start restores it exactly
//! and the whole drag undoes in one step.
//!
//! The editor knows nothing of windows, files or the clipboard. Its host
//! feeds it input in screen points (the pane's own coordinates), draws what
//! [`ArtboardEditor::scene`] describes, and drains [`Request`]s (copy text, a
//! toast, reveal a file, a dialog) after each call. Changes are counters the
//! host compares: [`ArtboardEditor::paint_version`] (redraw the canvas),
//! [`ArtboardEditor::camera_version`] (the zoom label, a note's text field)
//! and [`ArtboardEditor::ui_version`] (toolbars, the inspector, menus). Time
//! comes from an injected clock; [`ArtboardEditor::tick`] advances camera
//! animations and the slideshow.

use crate::actions::{self, Action, ActionState, Grid, KeyInput, Mode};
use crate::crop::{Handle, crop_to_box, drag_crop_handle, frame_handles, image_pixel, pan_crop, zoom_crop};
use crate::fractional::{key_between, keys_between};
use crate::geometry::{
    Lookup, Point, Rect, box_corners, box_from_points, center, corners, expand, flip_item, hit_item, in_box, item_touches_box, local_box,
    move_item, normalize_angle, point, rotate_item, scale_item, segment_distance, snap_angle, union, world_box,
};
use crate::layout::{self, Entry, Moves, NormalizeRule, Side, SortKind};
use crate::model::{
    DrawColor, DrawDash, DrawSize, Group, Image, Item, Kind, NOTE_MARGIN_COMFORTABLE, NOTE_MARGIN_COMPACT, NOTE_WRAP, Note, Stroke,
    crop_of, image_name, image_path, new_item_id, parse_item,
};
use crate::snapping::{
    self, AXIS_LOCK_DISTANCE, FLIP_DISTANCE, Guide, HANDLE_SIZE, NEIGHBOUR_DISTANCE, ROTATE_REACH, grid_step, lock_axis,
    snap_to_neighbours, to_grid,
};
use crate::store::BoardStore;
use canvas_core::json::{self, Value};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Arc;

/// Reads an image's pixel: vault path and image pixel coordinates.
pub type Sampler = Box<dyn Fn(&str, f64, f64) -> Option<[u8; 4]>>;

const MIN_ZOOM: f64 = 0.005;
const MAX_ZOOM: f64 = 100.;
const FOCUS_MARGIN: f64 = 0.04;
const ANIMATION_MS: f64 = 180.;
const DRAG_SLOP: f64 = 3.;
const HOLD_KEYS: [&str; 5] = ["KeyZ", "KeyC", "KeyV", "KeyS", "KeyD"];
/// The marker of copied board items (`clipboardMarker`).
pub const CLIPBOARD_MARKER: &str = "notolibra-artboard-items";

/// Whether a file name is an image a board takes (`imageNames`).
pub fn is_board_image(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp"].iter().any(|ext| lower.ends_with(ext))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Select,
    Hand,
    Draw,
    Eraser,
}

/// The board's camera: the world point at the view's top-left and the zoom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Camera { x: 0., y: 0., z: 1. }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GridStyle {
    None,
    Lines,
    Dots,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SlideOrder {
    Ordered,
    Shuffle,
    Random,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pen {
    #[serde(with = "color_serde")]
    pub color: DrawColor,
    #[serde(with = "size_serde")]
    pub size: DrawSize,
    #[serde(with = "dash_serde")]
    pub dash: DrawDash,
}

/// Per-device preferences (`Preferences`), saved by the host (Electron keeps
/// them in `localStorage['notolibra-artboard-preferences']`, same keys).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preferences {
    pub grid: GridStyle,
    pub last_grid: GridStyle,
    pub grid_snap: bool,
    pub item_snap: bool,
    pub padding: f64,
    pub canvas_gray: bool,
    pub slideshow_seconds: f64,
    pub slideshow_order: SlideOrder,
    pub pen: Pen,
    #[serde(with = "note_color_serde")]
    pub note_color: Option<DrawColor>,
}

impl Default for Preferences {
    fn default() -> Self {
        Preferences {
            grid: GridStyle::None,
            last_grid: GridStyle::Lines,
            grid_snap: false,
            item_snap: false,
            padding: layout::DEFAULT_PADDING,
            canvas_gray: false,
            slideshow_seconds: 10.,
            slideshow_order: SlideOrder::Ordered,
            pen: Pen { color: DrawColor::Red, size: DrawSize::M, dash: DrawDash::Draw },
            note_color: None,
        }
    }
}

impl Preferences {
    /// `loadPreferences`'s clamps: padding 0–999, slideshow 1–3600 s (10 when unset).
    pub fn sanitized(mut self) -> Self {
        self.padding = if self.padding.is_finite() { self.padding.clamp(0., 999.) } else { 0. };
        self.slideshow_seconds =
            if self.slideshow_seconds.is_finite() && self.slideshow_seconds != 0. { self.slideshow_seconds.clamp(1., 3600.) } else { 10. };
        if self.last_grid == GridStyle::None {
            self.last_grid = GridStyle::Lines;
        }
        self
    }
}

macro_rules! name_serde {
    ($module:ident, $ty:ty) => {
        mod $module {
            use serde::{Deserialize, Deserializer, Serializer};
            pub fn serialize<S: Serializer>(value: &$ty, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(value.as_str())
            }
            pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<$ty, D::Error> {
                let name = String::deserialize(d)?;
                <$ty>::parse(&name).ok_or_else(|| serde::de::Error::custom("unknown value"))
            }
        }
    };
}
name_serde!(color_serde, crate::model::DrawColor);
name_serde!(size_serde, crate::model::DrawSize);
name_serde!(dash_serde, crate::model::DrawDash);

mod note_color_serde {
    use crate::model::DrawColor;
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(value: &Option<DrawColor>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(value.map_or("none", DrawColor::as_str))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<DrawColor>, D::Error> {
        let name = String::deserialize(d)?;
        Ok(DrawColor::parse(&name))
    }
}

/// Lays out a note's Markdown text in note units (`measureTextShape` with the
/// drawings' sans at size `s`): the inner text box, wrapped at `wrap` when given.
pub trait NoteMeasure {
    fn measure(&self, text: &str, wrap: Option<f64>) -> (f64, f64);
}

/// A rough measure for hosts without text layout and for tests: 0.55 em per
/// character, 1.35 em lines, words wrapped greedily.
pub struct ApproximateMeasure;

impl NoteMeasure for ApproximateMeasure {
    fn measure(&self, text: &str, wrap: Option<f64>) -> (f64, f64) {
        let em = crate::model::NOTE_FONT_SIZE;
        let advance = em * 0.55;
        let (mut width, mut lines) = (0f64, 0usize);
        for line in text.split('\n') {
            let natural = line.chars().count() as f64 * advance;
            match wrap {
                Some(wrap) if natural > wrap => {
                    let mut current = 0f64;
                    lines += 1;
                    for word in line.split(' ') {
                        let w = (word.chars().count() + 1) as f64 * advance;
                        if current > 0. && current + w > wrap {
                            lines += 1;
                            width = width.max(current);
                            current = 0.;
                        }
                        current += w;
                    }
                    width = width.max(current.min(wrap));
                }
                _ => {
                    lines += 1;
                    width = width.max(natural);
                }
            }
        }
        (width.max(advance), lines.max(1) as f64 * em * 1.35)
    }
}

/// `noteLayout`: a note's laid-out size, its text wrapped at the fixed width,
/// or at 800 when auto-sized.
pub fn note_layout(measure: &dyn NoteMeasure, text: &str, compact: bool, fixed_width: Option<f64>) -> (f64, f64) {
    let margin = if compact { NOTE_MARGIN_COMPACT } else { NOTE_MARGIN_COMFORTABLE };
    let mut inner = measure.measure(text, fixed_width.map(|w| (w - margin * 2.).max(20.)));
    if fixed_width.is_none() && inner.0 > NOTE_WRAP - margin * 2. {
        inner = measure.measure(text, Some(NOTE_WRAP - margin * 2.));
    }
    ((inner.0 + margin * 2.).max(48.), inner.1 + margin * 2.)
}

/// What the editor asks of its host (`EditorHost`'s calls), drained with
/// [`ArtboardEditor::take_requests`].
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    CopyText(String),
    Toast(String),
    Reveal(String),
    InsertImages,
    OpenPalette,
    OpenShortcuts,
    ExportPng { copy: bool },
    AlwaysOnTop,
    WindowOpacity(f64),
}

/// A pointer event in screen points (`PointerInput`). `button` is 0 (left),
/// 1 (middle) or 2 (right); `mod_` is ⌘ on macOS (Ctrl elsewhere).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PointerInput {
    pub x: f64,
    pub y: f64,
    pub id: u64,
    pub button: u8,
    pub shift: bool,
    pub alt: bool,
    pub mod_: bool,
}

/// A wheel event: `dx`/`dy` in pixels, or in lines for a notched mouse wheel
/// (`lines`, Chrome's `deltaMode` 1 and `wheelDelta` notches).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WheelInput {
    pub x: f64,
    pub y: f64,
    pub dx: f64,
    pub dy: f64,
    pub lines: bool,
    pub ctrl: bool,
    pub meta: bool,
    pub shift: bool,
}

/// Hold S (colour) or D (pixel coordinates) readouts (`Readout`).
#[derive(Clone, Debug, PartialEq)]
pub enum Readout {
    Color { x: f64, y: f64, rgba: Option<[u8; 4]>, name: Option<String> },
    Coords { x: f64, y: f64, pixel: Option<Point>, name: Option<String>, size: Option<(f64, f64)> },
}

/// The cursor the canvas wants now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Default,
    Grab,
    Grabbing,
    ZoomIn,
    Crosshair,
    /// Rotating from just outside a corner (Electron's `alias`).
    Rotate,
    ResizeNs,
    ResizeEw,
    ResizeNwse,
    ResizeNesw,
}

/// A hit on the transform box (`Handle`): a scale handle, or the rotate zone
/// outside a corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxHandle {
    Scale(Handle),
    Rotate(Handle),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MoveMode {
    Free,
    Axis,
    Snap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DrawAxis {
    Undecided,
    X,
    Y,
}

/// Starting states of a gesture's items, in target order.
#[derive(Clone, Default)]
struct Starts {
    items: Vec<Arc<Item>>,
    ids: HashSet<String>,
}

impl Starts {
    fn new(items: Vec<Arc<Item>>) -> Self {
        let ids = items.iter().map(|i| i.id.clone()).collect();
        Starts { items, ids }
    }
    fn len(&self) -> usize {
        self.items.len()
    }
}

enum Session {
    Pan { pointer: u64, last: Point },
    Zoom { pointer: u64, last: Point, anchor: Point },
    Press { pointer: u64, origin: Point, screen: Point, hit: Option<String>, was_selected: bool, shift: bool },
    Band { pointer: u64, origin: Point, base: Vec<String> },
    Move { pointer: u64, mode: MoveMode, starts: Starts, r#box: Rect, anchor: Point, base: Point, delta: Point, screen_anchor: Point },
    Rotate { pointer: u64, pivot: Point, start: f64, starts: Starts, snapped: bool, individual: bool, single: Option<Arc<Item>> },
    Scale { pointer: u64, pivot: Point, reference: Point, starts: Starts, individual: bool },
    Flip { pointer: u64, screen: Point, done: bool, pivot: Point, starts: Starts },
    Opacity { pointer: u64, last: f64 },
    CropRect { pointer: u64, origin: Point },
    CropPan { pointer: u64, last: Point },
    CropZoom { pointer: u64, last: f64, width: f64 },
    CropHandle { pointer: u64, handle: Handle, start: Arc<Item>, keep_aspect: bool },
    Draw { pointer: u64, points: Vec<f64>, origin: Point, axis: Option<DrawAxis> },
    Erase { pointer: u64, last: Point },
    Measure { pointer: u64, origin: Point },
}

impl Session {
    fn pointer(&self) -> u64 {
        match self {
            Session::Pan { pointer, .. }
            | Session::Zoom { pointer, .. }
            | Session::Press { pointer, .. }
            | Session::Band { pointer, .. }
            | Session::Move { pointer, .. }
            | Session::Rotate { pointer, .. }
            | Session::Scale { pointer, .. }
            | Session::Flip { pointer, .. }
            | Session::Opacity { pointer, .. }
            | Session::CropRect { pointer, .. }
            | Session::CropPan { pointer, .. }
            | Session::CropZoom { pointer, .. }
            | Session::CropHandle { pointer, .. }
            | Session::Draw { pointer, .. }
            | Session::Erase { pointer, .. }
            | Session::Measure { pointer, .. } => *pointer,
        }
    }
}

struct Animation {
    from: Camera,
    target: Camera,
    start: f64,
}

/// The running slideshow (`slideshowState`); times in clock milliseconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Slideshow {
    pub ids: Vec<String>,
    pub index: usize,
    pub playing: bool,
    pub started: f64,
    pub remaining: f64,
    pool: Vec<usize>,
}

struct FocusHistory {
    before: Camera,
    after: Camera,
    r#box: Rect,
}

struct LastSort {
    kind: SortKind,
    descending: bool,
    selection: String,
}

/// The transform box drawn around the selection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub corners: [Point; 4],
    pub handles: bool,
}

/// What one frame shows (`Scene`); the renderer draws it.
pub struct Scene<'a> {
    pub store: &'a BoardStore,
    pub camera: Camera,
    pub width: f64,
    pub height: f64,
    pub dpr: f64,
    pub grid: GridStyle,
    pub canvas_gray: bool,
    pub selection: &'a [String],
    pub highlighted: HashSet<String>,
    pub hover: Option<&'a str>,
    pub editing: Option<&'a str>,
    pub frame: Option<Frame>,
    pub band: Option<Rect>,
    pub guides: &'a [Guide],
    pub drop_target: Option<&'a str>,
    pub cropping: Option<&'a str>,
    pub measure: Option<Rect>,
    pub live: Option<&'a Item>,
    pub eraser: Option<(Point, f64)>,
}

/// Where a note's text field goes while it edits (`editingLayout`).
#[derive(Clone, Debug, PartialEq)]
pub struct NoteEditing {
    pub origin: Point,
    pub zoom: f64,
    pub rotation: f64,
    pub flip_x: bool,
    pub flip_y: bool,
    pub local: Rect,
    pub margin: f64,
    pub item: Arc<Item>,
}

/// What pasted text needs from the host.
#[derive(Clone, Debug, PartialEq)]
pub enum PasteOutcome {
    /// Items, a note or nothing: done.
    Handled,
    /// Web addresses to download, then [`ArtboardEditor::place`] at `at`.
    Download { urls: Vec<String>, at: Point },
}

/// What an export renders (`exportPng`'s setup): the padded box, the scale,
/// the pixel size and the items included.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportPlan {
    pub area: Rect,
    pub scale: f64,
    pub width: u32,
    pub height: u32,
    pub include: HashSet<String>,
}

pub struct ArtboardEditor {
    pub store: BoardStore,
    pub camera: Camera,
    selection: Vec<String>,
    selected: HashSet<String>,
    tool: Tool,
    preferences: Preferences,
    requests: Vec<Request>,
    measure: Box<dyn NoteMeasure>,
    sampler: Option<Sampler>,
    clock: Box<dyn Fn() -> f64>,
    random: Box<dyn FnMut() -> f64>,
    /// ⌘ is the command modifier (macOS); Ctrl elsewhere.
    pub mac: bool,
    /// The host's reduced-motion setting: camera moves jump.
    pub reduce_motion: bool,
    on_top: bool,
    session: Option<Session>,
    editing: Option<String>,
    creating: bool,
    cropping: Option<String>,
    readonly: bool,
    hover: Option<String>,
    guides: Vec<Guide>,
    band: Option<Rect>,
    measure_box: Option<Rect>,
    measure_origin: Option<Point>,
    drop_target: Option<String>,
    live: Option<Item>,
    eraser_at: Option<Point>,
    held: HashSet<String>,
    space_tap: bool,
    shift_down: bool,
    alt_down: bool,
    mod_down: bool,
    pointer: Option<Point>,
    readout: Option<Readout>,
    menu: Option<Point>,
    last_sort: Option<LastSort>,
    focus_history: Option<FocusHistory>,
    focused_image: Option<String>,
    slideshow: Option<Slideshow>,
    animation: Option<Animation>,
    width: f64,
    height: f64,
    dpr: f64,
    fitted: bool,
    next_added: f64,
    seen_version: u64,
    paint_version: u64,
    camera_version: u64,
    ui_version: u64,
}

fn system_clock() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0., |d| d.as_secs_f64() * 1000.)
}

fn xorshift() -> Box<dyn FnMut() -> f64> {
    let mut state = crate::model::random_u64() | 1;
    Box::new(move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    })
}

fn inside_polygon(p: Point, polygon: &[Point; 4]) -> bool {
    let mut inside = false;
    let mut j = polygon.len() - 1;
    for i in 0..polygon.len() {
        let (a, b) = (polygon[i], polygon[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

impl Default for ArtboardEditor {
    fn default() -> Self {
        Self::new(Box::new(ApproximateMeasure))
    }
}

impl ArtboardEditor {
    pub fn new(measure: Box<dyn NoteMeasure>) -> Self {
        ArtboardEditor {
            store: BoardStore::new(),
            camera: Camera::default(),
            selection: Vec::new(),
            selected: HashSet::new(),
            tool: Tool::Select,
            preferences: Preferences::default(),
            requests: Vec::new(),
            measure,
            sampler: None,
            clock: Box::new(system_clock),
            random: xorshift(),
            mac: cfg!(target_os = "macos"),
            reduce_motion: false,
            on_top: false,
            session: None,
            editing: None,
            creating: false,
            cropping: None,
            readonly: false,
            hover: None,
            guides: Vec::new(),
            band: None,
            measure_box: None,
            measure_origin: None,
            drop_target: None,
            live: None,
            eraser_at: None,
            held: HashSet::new(),
            space_tap: false,
            shift_down: false,
            alt_down: false,
            mod_down: false,
            pointer: None,
            readout: None,
            menu: None,
            last_sort: None,
            focus_history: None,
            focused_image: None,
            slideshow: None,
            animation: None,
            width: 0.,
            height: 0.,
            dpr: 1.,
            fitted: false,
            next_added: 1.,
            seen_version: 0,
            paint_version: 0,
            camera_version: 0,
            ui_version: 0,
        }
    }

    // ── Host plumbing ──────────────────────────────────────────────────

    /// The clock, in milliseconds (for tests; the default is the system's).
    pub fn set_clock(&mut self, clock: Box<dyn Fn() -> f64>) {
        self.clock = clock;
    }
    /// The random source for shuffles (0 ≤ r < 1).
    pub fn set_random(&mut self, random: Box<dyn FnMut() -> f64>) {
        self.random = random;
    }
    /// Reads an image's pixel for the S readout: vault path and image pixel.
    pub fn set_sampler(&mut self, sampler: Sampler) {
        self.sampler = Some(sampler);
    }
    pub fn set_measure(&mut self, measure: Box<dyn NoteMeasure>) {
        self.measure = measure;
    }
    /// Whether the window is kept on top (`host.onTop()`).
    pub fn set_on_top(&mut self, on_top: bool) {
        if self.on_top != on_top {
            self.on_top = on_top;
            self.publish();
        }
    }
    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
    pub fn request(&mut self, request: Request) {
        self.requests.push(request);
    }
    pub fn paint_version(&self) -> u64 {
        self.paint_version
    }
    pub fn camera_version(&self) -> u64 {
        self.camera_version
    }
    pub fn ui_version(&self) -> u64 {
        self.ui_version
    }
    fn repaint(&mut self) {
        self.paint_version += 1;
    }
    fn publish(&mut self) {
        self.sync_store();
        self.ui_version += 1;
    }
    fn camera_changed(&mut self) {
        self.camera_version += 1;
        self.repaint();
    }
    /// What the store's subscription does: after a load, the insertion
    /// counter and the selection follow; any change repaints.
    fn sync_store(&mut self) {
        let version = self.store.version();
        if version == self.seen_version {
            return;
        }
        self.seen_version = version;
        if self.store.last_change().is_some_and(|(source, _)| *source == crate::store::Source::Load) {
            self.next_added = self.store.all().iter().map(|i| i.added + 1.).fold(1., f64::max);
            self.prune_selection();
        }
        self.paint_version += 1;
        self.ui_version += 1;
    }
    /// Notes the store changed outside the editor's methods (a host's direct
    /// `store` edit): counters move and the selection follows.
    pub fn store_changed(&mut self) {
        self.sync_store();
    }

    /// Replaces the board with `items` from a file, clearing history.
    pub fn load(&mut self, items: Vec<Item>) {
        self.store.load(items);
        self.sync_store();
    }

    pub fn tool(&self) -> Tool {
        self.tool
    }
    pub fn preferences(&self) -> &Preferences {
        &self.preferences
    }
    pub fn selection(&self) -> &[String] {
        &self.selection
    }
    pub fn is_selected(&self, id: &str) -> bool {
        self.selected.contains(id)
    }
    pub fn editing(&self) -> Option<&str> {
        self.editing.as_deref()
    }
    pub fn cropping(&self) -> Option<&str> {
        self.cropping.as_deref()
    }
    pub fn readonly(&self) -> bool {
        self.readonly
    }
    pub fn readout(&self) -> Option<&Readout> {
        self.readout.as_ref()
    }
    /// The context menu's position, while one is asked for (`ui.menu`).
    pub fn menu(&self) -> Option<Point> {
        self.menu
    }
    pub fn slideshow(&self) -> Option<&Slideshow> {
        self.slideshow.as_ref()
    }
    /// The hold key whose hint shows (`ui.hold`): Z, C, V, S or D.
    pub fn hold(&self) -> Option<&'static str> {
        HOLD_KEYS.into_iter().find(|k| self.held.contains(*k))
    }
    /// The selection's average opacity (`ui.opacity`).
    pub fn selection_opacity(&self) -> Option<f64> {
        let placed = self.targets(None);
        (!placed.is_empty()).then(|| placed.iter().map(|i| i.opacity).sum::<f64>() / placed.len() as f64)
    }
    pub fn viewport(&self) -> (f64, f64, f64) {
        (self.width, self.height, self.dpr)
    }

    /// `mode`: slideshow, crop, draw or board.
    pub fn mode(&self) -> Mode {
        if self.slideshow.is_some() {
            Mode::Slideshow
        } else if self.cropping.is_some() {
            Mode::Crop
        } else if matches!(self.tool, Tool::Draw | Tool::Eraser) {
            Mode::Draw
        } else {
            Mode::Board
        }
    }
    /// A gesture or a note edit is under way: the host doesn't save then.
    pub fn interacting(&self) -> bool {
        self.session.is_some() || self.editing.is_some()
    }

    /// `actionState`.
    pub fn action_state(&self) -> ActionState {
        let placed = self.targets(None);
        let selected = self.selected_items();
        ActionState {
            selection: self.selection.len(),
            images: placed.iter().filter(|i| i.image().is_some()).count(),
            notes: selected.iter().filter(|i| i.note().is_some()).count(),
            groups: selected.iter().filter(|i| i.is_group()).count(),
            locked: selected.iter().filter(|i| i.locked).count(),
            cropped: placed.iter().filter(|i| i.image().is_some_and(|img| img.crop.is_some())).count(),
            empty: self.store.is_empty(),
            readonly: self.readonly,
            can_undo: self.store.can_undo(),
            can_redo: self.store.can_redo(),
            mode: self.mode(),
            grid: match self.preferences.grid {
                GridStyle::None => Grid::None,
                GridStyle::Lines => Grid::Lines,
                GridStyle::Dots => Grid::Dots,
            },
            grid_snap: self.preferences.grid_snap,
            item_snap: self.preferences.item_snap,
            canvas_gray: self.preferences.canvas_gray,
            on_top: self.on_top,
        }
    }
    /// Whether an action applies now (menus grey the others).
    pub fn enabled(&self, action: &Action) -> bool {
        !(action.edits && self.readonly) && action.enabled.is_none_or(|f| f(&self.action_state()))
    }
    pub fn checked(&self, action: &Action) -> Option<bool> {
        action.checked.map(|f| f(&self.action_state()))
    }
    /// `run`: runs a registry action if it applies now; returns whether it ran.
    pub fn run(&mut self, action: &Action) -> bool {
        if !self.enabled(action) {
            return false;
        }
        (action.run)(self);
        self.publish();
        true
    }
    pub fn run_by_id(&mut self, id: &str) -> bool {
        actions::action(id).is_some_and(|a| self.run(a))
    }
    pub fn set_readonly(&mut self, readonly: bool) {
        if readonly == self.readonly {
            return;
        }
        self.readonly = readonly;
        if readonly {
            self.finish_editing();
            self.cancel_session();
            self.cropping = None;
            if matches!(self.tool, Tool::Draw | Tool::Eraser) {
                self.tool = Tool::Select;
            }
        }
        self.publish();
        self.repaint();
    }
    pub fn set_preferences(&mut self, preferences: Preferences) {
        self.preferences = preferences.sanitized();
        self.publish();
        self.repaint();
    }
    /// `toggleGrid`: the last style with snapping on, or no grid and no snapping.
    pub fn toggle_grid(&mut self) {
        let mut p = self.preferences.clone();
        if p.grid == GridStyle::None {
            p.grid = p.last_grid;
            p.grid_snap = true;
        } else {
            p.grid = GridStyle::None;
            p.grid_snap = false;
        }
        self.set_preferences(p);
    }
    pub fn set_grid_style(&mut self, grid: GridStyle) {
        let mut p = self.preferences.clone();
        if grid == GridStyle::None {
            p.grid = grid;
        } else {
            if p.grid == GridStyle::None {
                p.grid_snap = true;
            }
            p.grid = grid;
            p.last_grid = grid;
        }
        self.set_preferences(p);
    }
    pub fn close_menu(&mut self) {
        if self.menu.take().is_some() {
            self.publish();
        }
    }
    pub fn set_tool(&mut self, tool: Tool) {
        if self.readonly && !matches!(tool, Tool::Select | Tool::Hand) {
            return;
        }
        self.finish_editing();
        self.toggle_crop_mode(Some(false));
        self.tool = tool;
        self.publish();
        self.repaint();
    }

    // ── Camera ───────────────────────────────────────────────────────

    /// Sizes the viewport; the first size fits the board, later ones keep the centre.
    pub fn set_viewport(&mut self, width: f64, height: f64, dpr: f64) {
        let previous = (self.width, self.height);
        self.width = width;
        self.height = height;
        self.dpr = dpr;
        if !self.fitted {
            self.fitted = true;
            self.fit_all(false);
        } else if previous.0 != 0. {
            self.camera.x += (previous.0 - width) / 2. / self.camera.z;
            self.camera.y += (previous.1 - height) / 2. / self.camera.z;
            self.camera_changed();
        }
    }
    pub fn to_world(&self, p: Point) -> Point {
        point(p.x / self.camera.z + self.camera.x, p.y / self.camera.z + self.camera.y)
    }
    pub fn to_screen(&self, p: Point) -> Point {
        point((p.x - self.camera.x) * self.camera.z, (p.y - self.camera.y) * self.camera.z)
    }
    /// The world box on screen.
    pub fn view(&self) -> Rect {
        Rect { x: self.camera.x, y: self.camera.y, w: self.width / self.camera.z, h: self.height / self.camera.z }
    }
    fn set_camera(&mut self, camera: Camera, animated: bool) {
        self.animation = None;
        let target = Camera { z: camera.z.clamp(MIN_ZOOM, MAX_ZOOM), ..camera };
        if !animated || self.width == 0. || self.reduce_motion {
            self.camera = target;
            self.camera_changed();
            return;
        }
        self.animation = Some(Animation { from: self.camera, target, start: (self.clock)() });
        self.repaint();
    }
    /// Whether a camera animation is running (the host keeps drawing frames).
    pub fn animating(&self) -> bool {
        self.animation.is_some()
    }
    /// When the slideshow next advances (clock milliseconds), for the host's timer.
    pub fn next_deadline(&self) -> Option<f64> {
        self.slideshow.as_ref().filter(|s| s.playing).map(|s| s.started + s.remaining)
    }
    /// Advances the camera animation (eased in screen terms: the view centre
    /// and the log of the zoom) and the slideshow. Returns whether another
    /// frame is wanted.
    pub fn tick(&mut self) -> bool {
        let now = (self.clock)();
        if let Some(animation) = &self.animation {
            let t = ((now - animation.start) / ANIMATION_MS).clamp(0., 1.);
            let e = 1. - (1. - t).powi(3);
            let (from, target) = (animation.from, animation.target);
            if t < 1. {
                let (w, h) = (self.width, self.height);
                let (cx0, cy0) = (from.x + w / 2. / from.z, from.y + h / 2. / from.z);
                let (cx1, cy1) = (target.x + w / 2. / target.z, target.y + h / 2. / target.z);
                let z = (from.z.ln() + (target.z.ln() - from.z.ln()) * e).exp();
                let (cx, cy) = (cx0 + (cx1 - cx0) * e, cy0 + (cy1 - cy0) * e);
                self.camera = Camera { x: cx - w / 2. / z, y: cy - h / 2. / z, z };
            } else {
                self.camera = target;
                self.animation = None;
            }
            self.camera_changed();
        }
        if let Some(deadline) = self.next_deadline()
            && now >= deadline
        {
            self.slideshow_step(1);
        }
        self.animation.is_some()
    }
    pub fn zoom_at(&mut self, z: f64, screen: Option<Point>) {
        let screen = screen.unwrap_or(point(self.width / 2., self.height / 2.));
        let next = z.clamp(MIN_ZOOM, MAX_ZOOM);
        let world = self.to_world(screen);
        self.set_camera(Camera { x: world.x - screen.x / next, y: world.y - screen.y / next, z: next }, false);
    }
    pub fn zoom_by(&mut self, factor: f64) {
        self.zoom_at(self.camera.z * factor, None);
    }
    pub fn reset_zoom(&mut self) {
        self.zoom_at(1., None);
    }
    pub fn pan_by(&mut self, dx: f64, dy: f64) {
        let c = self.camera;
        self.set_camera(Camera { x: c.x + dx / c.z, y: c.y + dy / c.z, z: c.z }, false);
    }
    /// The canvas's wheel listener: a notched mouse wheel zooms (PureRef's
    /// default); trackpad scrolling pans; pinch (Ctrl) and ⌘-scroll zoom.
    pub fn wheel(&mut self, input: WheelInput) {
        let at = point(input.x, input.y);
        if input.ctrl && !input.meta {
            let dy = if input.lines { input.dy * 16. } else { input.dy };
            self.zoom_at(self.camera.z * (-dy.clamp(-40., 40.) * 0.01).exp(), Some(at));
        } else if input.lines || input.meta {
            // A notch is Chrome's 120 `wheelDelta` units; pixel deltas count 1.2 each.
            let notches = if input.lines { -input.dy * 120. } else { -input.dy * 1.2 };
            let d = notches.abs() * 0.002;
            self.zoom_at(self.camera.z * if notches > 0. { 1. + d } else { 1. / (1. + d) }, Some(at));
        } else {
            let scale = if input.lines { 16. } else { 1. };
            let horizontal = input.shift && input.dx == 0.;
            self.pan_by(if horizontal { input.dy } else { input.dx } * scale, if horizontal { 0. } else { input.dy } * scale);
        }
    }
    /// A trackpad pinch (gpui's `PinchEvent`): `delta` 0.1 zooms in 10%.
    pub fn pinch(&mut self, delta: f64, at: Point) {
        self.zoom_at(self.camera.z * (1. + delta), Some(at));
    }
    fn camera_for(&self, b: &Rect) -> Camera {
        let margin = self.width.min(self.height) * FOCUS_MARGIN;
        let z = ((self.width - margin * 2.) / b.w.max(1e-3)).min((self.height - margin * 2.) / b.h.max(1e-3)).clamp(MIN_ZOOM, MAX_ZOOM);
        Camera { x: b.x + b.w / 2. - self.width / 2. / z, y: b.y + b.h / 2. - self.height / 2. / z, z }
    }
    fn same_camera(a: &Camera, b: &Camera) -> bool {
        (a.z - b.z).abs() < 1e-6 * a.z && (a.x - b.x).abs() * a.z < 0.5 && (a.y - b.y).abs() * a.z < 0.5
    }
    /// The camera an animation is heading for, or the camera.
    fn settled_camera(&self) -> Camera {
        self.animation.as_ref().map_or(self.camera, |a| a.target)
    }
    /// `focusBox`: fits a box; fitting the same box again from the fitted view
    /// goes back to the view before.
    fn focus_box(&mut self, b: Rect, toggle: bool) {
        if self.width == 0. {
            return;
        }
        let current = self.settled_camera();
        let unchanged = self.focus_history.as_ref().is_some_and(|h| Self::same_camera(&current, &h.after));
        if toggle
            && unchanged
            && let Some(history) = &self.focus_history
            && (history.r#box.x - b.x).abs() < 1e-6
            && (history.r#box.y - b.y).abs() < 1e-6
            && (history.r#box.w - b.w).abs() < 1e-6
        {
            let before = history.before;
            self.focus_history = None;
            self.set_camera(before, true);
            return;
        }
        let target = self.camera_for(&b);
        let before = if unchanged { self.focus_history.as_ref().map_or(current, |h| h.before) } else { current };
        self.focus_history = Some(FocusHistory { before, after: target, r#box: b });
        self.set_camera(target, true);
    }
    pub fn focus_selection(&mut self) {
        let items: Vec<Arc<Item>> = if self.selection.is_empty() { self.store.children("") } else { self.selected_items() };
        let boxes: Vec<Rect> = items.iter().map(|i| self.r#box(i)).collect();
        if let Some(b) = union(&boxes) {
            self.focus_box(b, true);
        }
    }
    /// `fitAll`: the whole board; without animation (opening) never zoomed past 100%.
    pub fn fit_all(&mut self, animated: bool) {
        let boxes: Vec<Rect> = self.store.children("").iter().map(|i| self.r#box(i)).collect();
        let Some(b) = union(&boxes) else {
            self.set_camera(Camera { x: -self.width / 2., y: -self.height / 2., z: 1. }, false);
            return;
        };
        let mut target = self.camera_for(&b);
        if !animated {
            target.z = target.z.min(1.);
            target.x = b.x + b.w / 2. - self.width / 2. / target.z;
            target.y = b.y + b.h / 2. - self.height / 2. / target.z;
        }
        self.focus_history = None;
        self.set_camera(target, animated);
    }
    /// `stepImage`: images in stacking order (or the slideshow's).
    pub fn step_image(&mut self, direction: i32) {
        if self.slideshow.is_some() {
            self.slideshow_step(direction);
            return;
        }
        let images: Vec<Arc<Item>> = self.store.all().iter().filter(|i| i.image().is_some()).cloned().collect();
        if images.is_empty() {
            return;
        }
        let current = if self.selection.len() == 1 { Some(self.selection[0].clone()) } else { self.focused_image.clone() };
        let at = images.iter().position(|i| Some(&i.id) == current.as_ref());
        let n = images.len() as i64;
        let index = match at {
            None => {
                if direction > 0 {
                    0
                } else {
                    n - 1
                }
            }
            Some(at) => ((at as i64 + direction as i64) % n + n) % n,
        };
        let id = images[index as usize].id.clone();
        self.focus_image(&id, false);
    }
    fn focus_image(&mut self, id: &str, toggle: bool) {
        let Some(item) = self.store.get(id) else { return };
        self.focused_image = Some(id.to_owned());
        if self.slideshow.is_none() {
            self.select([id.to_owned()]);
        }
        let b = self.r#box(&item);
        self.focus_box(b, toggle);
    }

    // ── Items and selection ──────────────────────────────────────────

    /// `box`: an item's world bounds.
    pub fn r#box(&self, item: &Item) -> Rect {
        world_box(item, &self.store)
    }
    /// `targets`: the items, groups expanded to their members, without items
    /// whose group is also included. `None` means the selection.
    pub fn targets(&self, ids: Option<&[String]>) -> Vec<Arc<Item>> {
        let ids = ids.unwrap_or(&self.selection);
        let mut out: Vec<Arc<Item>> = Vec::new();
        let mut seen = HashSet::new();
        fn add(store: &BoardStore, item: Option<Arc<Item>>, out: &mut Vec<Arc<Item>>, seen: &mut HashSet<String>, depth: usize) {
            let Some(item) = item else { return };
            if depth > 32 {
                return;
            }
            if item.is_group() {
                for child in store.children(&item.id) {
                    add(store, Some(child), out, seen, depth + 1);
                }
            } else if seen.insert(item.id.clone()) {
                out.push(item);
            } else if let Some(at) = out.iter().position(|o| o.id == item.id) {
                // A Map's `set` keeps the first position and takes the new value.
                out[at] = item;
            }
        }
        for id in ids {
            add(&self.store, self.store.get(id), &mut out, &mut seen, 0);
        }
        out
    }
    fn selected_items(&self) -> Vec<Arc<Item>> {
        self.selection.iter().filter_map(|id| self.store.get(id)).collect()
    }
    /// `select`: only items on the board; leaving the cropped image ends cropping.
    pub fn select(&mut self, ids: impl IntoIterator<Item = String>) {
        let mut next: Vec<String> = Vec::new();
        let mut set = HashSet::new();
        for id in ids {
            if self.store.has(&id) && set.insert(id.clone()) {
                next.push(id);
            }
        }
        if next.len() == self.selection.len() && next.iter().all(|id| self.selected.contains(id)) {
            return;
        }
        self.selection = next;
        self.selected = set;
        if self.cropping.as_ref().is_some_and(|c| !self.selected.contains(c)) {
            self.cropping = None;
        }
        self.repaint();
        self.publish();
    }
    /// `selectAll`: inside a group its members, otherwise everything that can be picked.
    pub fn select_all(&mut self) {
        let parent = self.selected_items().first().and_then(|first| self.store.parent_of(first));
        let pool = match parent {
            Some(parent) => self.store.children(&parent.id),
            None => self.store.children(""),
        };
        self.select(pool.iter().filter(|i| !i.locked).map(|i| i.id.clone()).collect::<Vec<_>>());
    }
    pub fn clear_selection(&mut self) {
        self.select(Vec::<String>::new());
    }
    fn prune_selection(&mut self) {
        if self.selection.iter().any(|id| !self.store.has(id)) {
            let kept: Vec<String> = self.selection.iter().filter(|id| self.store.has(id)).cloned().collect();
            self.selected = kept.iter().cloned().collect();
            self.selection = kept;
        }
        if self.editing.as_ref().is_some_and(|id| !self.store.has(id)) {
            self.editing = None;
        }
        if self.cropping.as_ref().is_some_and(|id| !self.store.has(id)) {
            self.cropping = None;
        }
    }
    /// `pick`: the topmost hit, lifted to its outermost closed group unless
    /// something inside is already selected.
    pub fn pick(&self, p: Point) -> Option<Arc<Item>> {
        let tolerance = 3. / self.camera.z;
        let all = self.store.all();
        let pickable = |i: &Item| !i.locked || self.selected.contains(&i.id);
        let hit = all
            .iter()
            .rev()
            .find(|i| !i.is_group() && pickable(i) && hit_item(i, p, &self.store, tolerance))
            .or_else(|| all.iter().rev().find(|i| i.is_group() && pickable(i) && hit_item(i, p, &self.store, 0.)));
        hit.map(|h| self.lift(h.clone()))
    }
    fn lift(&self, item: Arc<Item>) -> Arc<Item> {
        let mut candidate = item.clone();
        let mut parent = self.store.parent_of(&item);
        let mut depth = 0;
        while let Some(p) = parent {
            if depth >= 32 || self.store.children(&p.id).iter().any(|c| self.selected.contains(&c.id)) {
                break;
            }
            if !p.group().is_some_and(|g| g.open) {
                candidate = p.clone();
            }
            parent = self.store.parent_of(&p);
            depth += 1;
        }
        candidate
    }
    fn max_z(&self) -> Option<String> {
        self.store.all().last().map(|i| i.z.clone())
    }
    /// `newKeys`: keys above everything; past an invalid top key (a
    /// hand-written file), keys above "a0".
    fn new_keys(&self, count: usize) -> Vec<String> {
        let top = self.max_z();
        keys_between(top.as_deref(), None, count).or_else(|_| keys_between(Some("a0"), None, count)).unwrap_or_default()
    }

    // ── Pointer input ─────────────────────────────────────────────────

    /// `pointerdown` on the canvas: the right button opens the context menu.
    pub fn pointer_down(&mut self, input: PointerInput) {
        if input.button > 2 {
            return;
        }
        if input.button == 2 {
            self.open_menu(input);
            return;
        }
        self.finish_editing();
        self.menu = None;
        let screen = point(input.x, input.y);
        let p = self.to_world(screen);
        self.pointer = Some(screen);
        self.shift_down = input.shift;
        self.alt_down = input.alt;
        self.mod_down = input.mod_;
        if self.held.contains("Space") {
            self.space_tap = false;
        }
        let pan = input.button == 1
            || self.tool == Tool::Hand
            || (self.held.contains("Space") && !input.shift)
            || (input.alt && !input.shift && !input.mod_ && self.mode() != Mode::Draw);
        if pan {
            self.start_session(Session::Pan { pointer: input.id, last: screen });
            return;
        }
        if input.button != 0 {
            return;
        }
        if self.held.contains("KeyZ") {
            self.start_session(Session::Zoom { pointer: input.id, last: screen, anchor: p });
            return;
        }
        if self.held.contains("KeyS") {
            self.copy_color();
            return;
        }
        if self.held.contains("KeyD") {
            self.measure_origin = Some(p);
            self.start_session(Session::Measure { pointer: input.id, origin: p });
            return;
        }
        if self.slideshow.is_some() {
            return;
        }
        if self.readonly {
            let hit = self.pick(p).map(|h| h.id.clone());
            self.select(hit);
            return;
        }
        if self.mode() == Mode::Draw {
            self.store.begin();
            if self.tool == Tool::Eraser || input.mod_ {
                self.start_session(Session::Erase { pointer: input.id, last: p });
                self.erase(p, p);
            } else {
                self.start_session(Session::Draw {
                    pointer: input.id,
                    points: vec![p.x, p.y],
                    origin: p,
                    axis: input.shift.then_some(DrawAxis::Undecided),
                });
            }
            return;
        }
        if let Some(cropping) = self.cropping.clone() {
            if let Some(item) = self.store.get(&cropping).filter(|i| i.image().is_some()) {
                let frame = corners(&item).map(|c| self.to_screen(c));
                if let Some(BoxHandle::Scale(handle)) = self.handle_at(screen, &frame) {
                    self.store.begin();
                    self.start_session(Session::CropHandle { pointer: input.id, handle, start: item, keep_aspect: input.shift });
                    return;
                }
                if hit_item(&item, p, &self.store, 0.) {
                    self.store.begin();
                    self.start_session(Session::CropPan { pointer: input.id, last: p });
                    return;
                }
            }
            self.toggle_crop_mode(Some(false));
        }
        if self.held.contains("KeyC") || self.held.contains("KeyV") {
            if !self.targets(None).iter().any(|i| i.image().is_some())
                && let Some(hit) = self.pick(p)
            {
                self.select([hit.id.clone()]);
            }
            if !self.targets(None).iter().any(|i| i.image().is_some()) {
                return;
            }
            self.store.begin();
            if self.held.contains("KeyC") {
                self.start_session(Session::CropRect { pointer: input.id, origin: p });
            } else if input.shift {
                let boxes: Vec<Rect> = self.targets(None).iter().map(|i| self.r#box(i)).collect();
                let width = union(&boxes).map_or(1., |b| b.w) * self.camera.z;
                self.start_session(Session::CropZoom { pointer: input.id, last: screen.x, width });
            } else {
                self.start_session(Session::CropPan { pointer: input.id, last: p });
            }
            return;
        }
        let frame = self.frame_corners();
        if let Some(frame) = frame
            && self.targets(None).iter().any(|i| !i.locked)
        {
            let screen_frame = frame.map(|c| self.to_screen(c));
            if let Some(handle) = self.handle_at(screen, &screen_frame) {
                self.start_handle(input, handle, frame);
                return;
            }
        }
        let hit = self.pick(p);
        let gesture = input.mod_ || (input.shift && input.alt) || (input.shift && self.held.contains("Space"));
        if gesture && let Some(hit) = &hit {
            if !self.selected.contains(&hit.id) {
                self.select([hit.id.clone()]);
            }
            self.start_gesture(input, p, screen);
            return;
        }
        if let Some(hit) = hit {
            let was_selected = self.selected.contains(&hit.id);
            if !was_selected {
                if input.shift {
                    let mut next = self.selection.clone();
                    next.push(hit.id.clone());
                    self.select(next);
                } else {
                    self.select([hit.id.clone()]);
                }
            }
            self.start_session(Session::Press {
                pointer: input.id,
                origin: p,
                screen,
                hit: Some(hit.id.clone()),
                was_selected,
                shift: input.shift,
            });
            return;
        }
        if !input.shift {
            self.clear_selection();
        }
        self.start_session(Session::Band { pointer: input.id, origin: p, base: self.selection.clone() });
    }
    /// Modifier drags on the selection: rotate, scale, flip, opacity or snapped move.
    fn start_gesture(&mut self, input: PointerInput, p: Point, _screen: Point) {
        let starts = self.start_states();
        let boxes: Vec<Rect> = self.targets(None).iter().map(|i| self.r#box(i)).collect();
        let Some(b) = union(&boxes) else { return };
        if starts.len() == 0 {
            return;
        }
        let pivot = center(&b);
        self.store.begin();
        if input.mod_ && input.alt && input.shift {
            self.start_session(Session::Opacity { pointer: input.id, last: input.x });
        } else if input.mod_ && input.alt {
            self.start_session(Session::Scale { pointer: input.id, pivot, reference: p, starts, individual: false });
        } else if input.shift && input.alt {
            self.start_session(Session::Flip { pointer: input.id, screen: point(input.x, input.y), done: false, pivot, starts });
        } else if input.mod_ {
            let single = (starts.len() == 1).then(|| starts.items[0].clone());
            let origin = single.as_ref().map_or(pivot, |s| point(s.x, s.y));
            let start = (p.y - origin.y).atan2(p.x - origin.x);
            self.start_session(Session::Rotate {
                pointer: input.id,
                pivot: origin,
                start,
                starts,
                snapped: input.shift,
                individual: false,
                single,
            });
        } else {
            self.start_move(input.id, p, MoveMode::Snap);
        }
    }
    fn start_handle(&mut self, input: PointerInput, handle: BoxHandle, frame: [Point; 4]) {
        let starts = self.start_states();
        if starts.len() == 0 {
            return;
        }
        self.store.begin();
        let boxes: Vec<Rect> = self.targets(None).iter().map(|i| self.r#box(i)).collect();
        let middle = center(&union(&boxes).unwrap_or_default());
        let points = frame_handles(&frame);
        let individual = input.shift && input.alt;
        match handle {
            BoxHandle::Rotate(corner) => {
                let single = (starts.len() == 1).then(|| starts.items[0].clone());
                let pivot = single.as_ref().map_or(middle, |s| point(s.x, s.y));
                let at = points[corner.index()];
                let start = (at.y - pivot.y).atan2(at.x - pivot.x);
                self.start_session(Session::Rotate { pointer: input.id, pivot, start, starts, snapped: input.shift, individual, single });
            }
            BoxHandle::Scale(handle) => {
                let pivot = if input.alt && !input.shift {
                    let frame_boxes: Vec<Rect> = frame.iter().map(|p| Rect { x: p.x, y: p.y, w: 0., h: 0. }).collect();
                    center(&union(&frame_boxes).unwrap_or_default())
                } else if individual {
                    middle
                } else {
                    points[handle.opposite()]
                };
                self.start_session(Session::Scale { pointer: input.id, pivot, reference: points[handle.index()], starts, individual });
            }
        }
    }
    fn start_move(&mut self, pointer: u64, p: Point, mode: MoveMode) {
        let starts = self.start_states();
        let boxes: Vec<Rect> = self.targets(None).iter().map(|i| self.r#box(i)).collect();
        let Some(b) = union(&boxes) else { return };
        if starts.len() == 0 {
            return;
        }
        if !self.store.batching() {
            self.store.begin();
        }
        let screen_anchor = self.to_screen(p);
        self.start_session(Session::Move {
            pointer,
            mode,
            starts,
            r#box: b,
            anchor: p,
            base: point(0., 0.),
            delta: point(0., 0.),
            screen_anchor,
        });
    }
    fn start_states(&self) -> Starts {
        Starts::new(self.targets(None).into_iter().filter(|i| !i.locked || self.selected.contains(&i.id)).collect())
    }
    fn start_session(&mut self, session: Session) {
        self.session = Some(session);
        self.hover = None;
        self.repaint();
    }

    pub fn pointer_move(&mut self, input: PointerInput) {
        let screen = point(input.x, input.y);
        let p = self.to_world(screen);
        self.pointer = Some(screen);
        if self.held.contains("Space") {
            self.space_tap = false;
        }
        let Some(mut session) = self.session.take() else {
            self.idle_move(p);
            return;
        };
        if session.pointer() != input.id {
            self.session = Some(session);
            return;
        }
        match &mut session {
            Session::Pan { last, .. } => {
                let (dx, dy) = (last.x - screen.x, last.y - screen.y);
                *last = screen;
                self.session = Some(session);
                self.pan_by(dx, dy);
                return;
            }
            Session::Zoom { last, anchor, .. } => {
                let dx = (screen.x - last.x) / 100.;
                *last = screen;
                let factor = if dx >= 0. { 1. + dx } else { 1. / (1. - dx) };
                let anchor = self.to_screen(*anchor);
                self.session = Some(session);
                self.zoom_at(self.camera.z * factor, Some(anchor));
                return;
            }
            Session::Press { pointer, origin, screen: start, .. } => {
                if (screen.x - start.x).hypot(screen.y - start.y) < DRAG_SLOP {
                    self.session = Some(session);
                    return;
                }
                let (pointer, origin) = (*pointer, *origin);
                let mode =
                    if input.shift { if self.held.contains("Space") { MoveMode::Snap } else { MoveMode::Axis } } else { MoveMode::Free };
                self.start_move(pointer, origin, mode);
                if self.session.is_some() {
                    self.pointer_move(input);
                }
                return;
            }
            Session::Band { origin, base, .. } => {
                let band = box_from_points(*origin, p);
                self.band = Some(band);
                let mut pool = self.store.children("");
                pool.extend(self.open_group_members());
                let touched: Vec<String> = pool
                    .iter()
                    .filter(|i| !i.locked && item_touches_box(i, &band, &self.store))
                    .map(|i| self.lift(i.clone()).id.clone())
                    .collect();
                let mut next = base.clone();
                next.extend(touched);
                self.session = Some(session);
                self.select(next);
                self.repaint();
                return;
            }
            Session::Move { .. } => {
                self.update_move(&mut session, p, input);
            }
            Session::Rotate { pivot, start, starts, snapped, individual, single, .. } => {
                let mut angle = normalize_angle((p.y - pivot.y).atan2(p.x - pivot.x) - *start);
                if *snapped {
                    let step = std::f64::consts::PI / 4.;
                    angle = match single {
                        Some(single) => snap_angle(single.rotation + angle, step) - single.rotation,
                        None => snap_angle(angle, step),
                    };
                }
                let next: Vec<Item> = starts
                    .items
                    .iter()
                    .map(|item| rotate_item(item, if *individual { point(item.x, item.y) } else { *pivot }, angle))
                    .collect();
                self.store.put(next);
            }
            Session::Scale { pivot, reference, starts, individual, .. } => {
                let (rx, ry) = (reference.x - pivot.x, reference.y - pivot.y);
                let length = rx * rx + ry * ry;
                if length >= 1e-9 {
                    let factor = ((p.x - pivot.x) * rx + (p.y - pivot.y) * ry) / length;
                    // Past the pivot would scale through zero into a flip; PureRef ignores it.
                    if factor > 0.01 {
                        let next: Vec<Item> = starts
                            .items
                            .iter()
                            .map(|item| scale_item(item, if *individual { point(item.x, item.y) } else { *pivot }, factor))
                            .collect();
                        self.store.put(next);
                    }
                }
            }
            Session::Flip { screen: start, done, pivot, starts, .. } => {
                if !*done {
                    let (dx, dy) = (screen.x - start.x, screen.y - start.y);
                    if dx.abs().max(dy.abs()) > FLIP_DISTANCE {
                        *done = true;
                        let next: Vec<Item> = starts.items.iter().map(|item| flip_item(item, *pivot, dx.abs() >= dy.abs())).collect();
                        self.store.put(next);
                    }
                }
            }
            Session::Opacity { last, .. } => {
                let delta = (screen.x - *last) * 0.005;
                *last = screen.x;
                let next: Vec<Item> = self
                    .targets(None)
                    .iter()
                    .map(|item| Item { opacity: (item.opacity + delta).clamp(0., 1.), ..(**item).clone() })
                    .collect();
                self.store.put(next);
            }
            Session::CropRect { origin, .. } => {
                self.band = Some(box_from_points(*origin, p));
                self.repaint();
            }
            Session::CropPan { last, .. } => {
                let (dx, dy) = (p.x - last.x, p.y - last.y);
                *last = p;
                let next: Vec<Item> = self.crop_images().iter().map(|item| pan_crop(item, dx, dy)).collect();
                self.store.put(next);
            }
            Session::CropZoom { last, width, .. } => {
                let half = (*width / 2.).max(1.);
                let factor = (screen.x - *last + half) / half;
                *last = screen.x;
                if factor > 0. {
                    let next: Vec<Item> = self.crop_images().iter().map(|item| zoom_crop(item, factor)).collect();
                    self.store.put(next);
                }
            }
            Session::CropHandle { handle, start, keep_aspect, .. } => {
                let next = drag_crop_handle(start, *handle, image_pixel(start, p), *keep_aspect || input.shift);
                self.store.put(vec![next]);
            }
            Session::Draw { .. } => self.add_draw_point(&mut session, p, screen),
            Session::Erase { last, .. } => {
                let from = *last;
                *last = p;
                self.erase(from, p);
                self.eraser_at = Some(p);
                self.repaint();
            }
            Session::Measure { origin, .. } => {
                self.measure_box = Some(box_from_points(*origin, p));
                self.session = Some(session);
                self.update_readout();
                self.repaint();
                return;
            }
        }
        if self.session.is_none() {
            self.session = Some(session);
        }
        self.sync_store();
    }
    fn open_group_members(&self) -> Vec<Arc<Item>> {
        self.store
            .all()
            .iter()
            .filter(|i| {
                self.store.parent_of(i).is_some_and(|p| {
                    p.group().is_some_and(|g| g.open) || self.store.children(&p.id).iter().any(|c| self.selected.contains(&c.id))
                })
            })
            .cloned()
            .collect()
    }
    fn update_move(&mut self, session: &mut Session, p: Point, input: PointerInput) {
        let Session::Move { mode, starts, r#box, anchor, base, delta, screen_anchor, .. } = session else { return };
        let wanted = if input.shift {
            if self.held.contains("Space") { MoveMode::Snap } else { MoveMode::Axis }
        } else if self.preferences.item_snap {
            MoveMode::Snap
        } else {
            MoveMode::Free
        };
        if wanted != *mode {
            // Rebase so switching modes mid-drag never jumps.
            *base = *delta;
            *anchor = p;
            *screen_anchor = self.to_screen(p);
            *mode = wanted;
        }
        let raw = point(base.x + p.x - anchor.x, base.y + p.y - anchor.y);
        let mut next = raw;
        self.guides.clear();
        let step = grid_step(self.camera.z);
        if *mode == MoveMode::Axis {
            let since_mode = (raw.x - base.x, raw.y - base.y);
            let screen = self.to_screen(p);
            let horizontal =
                lock_axis(since_mode, (screen.x - screen_anchor.x, screen.y - screen_anchor.y), AXIS_LOCK_DISTANCE / self.camera.z);
            next = if horizontal { point(raw.x, base.y) } else { point(base.x, raw.y) };
            if self.preferences.grid_snap {
                next = if horizontal {
                    point(to_grid(r#box.x + next.x, step) - r#box.x, next.y)
                } else {
                    point(next.x, to_grid(r#box.y + next.y, step) - r#box.y)
                };
            }
        } else {
            if self.preferences.grid_snap {
                next = point(to_grid(r#box.x + raw.x, step) - r#box.x, to_grid(r#box.y + raw.y, step) - r#box.y);
            }
            if *mode == MoveMode::Snap {
                let moving = Rect { x: r#box.x + next.x, y: r#box.y + next.y, ..*r#box };
                let area = expand(&moving, NEIGHBOUR_DISTANCE * 3. / self.camera.z);
                let excluded: HashSet<&str> =
                    starts.ids.iter().map(String::as_str).chain(self.selection.iter().map(String::as_str)).collect();
                let others: Vec<Rect> = self
                    .store
                    .all()
                    .iter()
                    .filter(|i| {
                        !excluded.contains(i.id.as_str())
                            && !(i.is_group() && self.targets(Some(std::slice::from_ref(&i.id))).iter().any(|m| starts.ids.contains(&m.id)))
                    })
                    .map(|i| self.r#box(i))
                    .filter(|b| b.x < area.x + area.w && area.x < b.x + b.w && b.y < area.y + area.h && area.y < b.y + b.h)
                    .collect();
                let snapped = snap_to_neighbours(&moving, &others, NEIGHBOUR_DISTANCE / self.camera.z, self.preferences.padding);
                next = point(next.x + snapped.dx, next.y + snapped.dy);
                self.guides = snapped.guides;
            }
        }
        *delta = next;
        let moved: Vec<Item> = starts.items.iter().map(|i| move_item(i, next.x, next.y)).collect();
        self.store.put(moved);
        // Dropping onto a group puts the selection in it.
        self.drop_target = self.group_under(p).map(|g| g.id.clone());
    }
    fn group_under(&self, p: Point) -> Option<Arc<Item>> {
        let moving: HashSet<String> = self.targets(None).iter().map(|i| i.id.clone()).collect();
        self.store
            .all()
            .iter()
            .rev()
            .find(|i| {
                i.is_group()
                    && !self.selected.contains(&i.id)
                    && !self.targets(Some(std::slice::from_ref(&i.id))).iter().any(|m| moving.contains(&m.id))
                    && in_box(p, &self.r#box(i))
            })
            .cloned()
    }
    pub fn pointer_up(&mut self, input: PointerInput) {
        let Some(session) = self.session.take() else { return };
        if session.pointer() != input.id {
            self.session = Some(session);
            return;
        }
        let p = self.to_world(point(input.x, input.y));
        match session {
            Session::Press { hit: Some(hit), was_selected: true, shift, .. } => {
                // A click without a drag narrows the selection to the clicked item (or toggles it with ⇧).
                if shift {
                    let next: Vec<String> = self.selection.iter().filter(|id| **id != hit).cloned().collect();
                    self.select(next);
                } else {
                    self.select([hit]);
                }
            }
            Session::Press { .. } | Session::Pan { .. } | Session::Zoom { .. } => {}
            Session::Band { .. } => self.band = None,
            Session::Move { .. } => {
                if let Some(group) = self.drop_target.clone() {
                    let next: Vec<Item> = self
                        .selected_items()
                        .iter()
                        .filter(|i| i.id != group && i.parent.as_deref() != Some(group.as_str()))
                        .map(|i| Item { parent: Some(group.clone()), ..(**i).clone() })
                        .collect();
                    self.store.put(next);
                }
                self.store.end();
            }
            Session::CropRect { .. } => {
                let band = self.band.take();
                if let Some(band) = band
                    && band.w * self.camera.z > 2.
                    && band.h * self.camera.z > 2.
                {
                    let next: Vec<Item> = self.crop_images().iter().filter_map(|i| crop_to_box(i, &band)).collect();
                    self.store.put(next);
                }
                self.store.end();
            }
            Session::Draw { points, axis, .. } => {
                self.finish_stroke(points, axis.is_some(), p);
                self.store.end();
            }
            Session::Erase { .. } => {
                self.eraser_at = None;
                self.remove_empty_groups();
                self.store.end();
            }
            Session::Measure { .. } => {
                self.measure_box = None;
                self.measure_origin = None;
                self.update_readout();
            }
            _ => self.store.end(),
        }
        self.guides.clear();
        self.drop_target = None;
        self.repaint();
        self.publish();
    }
    pub fn cancel_session(&mut self) {
        let Some(session) = self.session.take() else { return };
        self.band = None;
        self.guides.clear();
        self.drop_target = None;
        self.live = None;
        self.measure_box = None;
        self.measure_origin = None;
        self.eraser_at = None;
        if !matches!(
            session,
            Session::Pan { .. } | Session::Zoom { .. } | Session::Press { .. } | Session::Band { .. } | Session::Measure { .. }
        ) {
            self.store.cancel();
        }
        self.repaint();
        self.publish();
    }
    /// The pointer left the canvas (`pointerleave`).
    pub fn pointer_left(&mut self) {
        self.pointer = None;
        if self.session.is_none() && self.hover.take().is_some() {
            self.repaint();
        }
        if self.readout.take().is_some() {
            self.publish();
        }
    }
    fn idle_move(&mut self, p: Point) {
        if self.held.contains("KeyS") || self.held.contains("KeyD") {
            self.update_readout();
            return;
        }
        if self.mode() == Mode::Draw {
            self.eraser_at = (self.tool == Tool::Eraser).then_some(p);
            if self.tool == Tool::Eraser {
                self.repaint();
            }
            return;
        }
        let hit = self.pick(p).map(|h| h.id.clone());
        if hit != self.hover {
            self.hover = hit;
            self.repaint();
        }
    }
    pub fn double_click(&mut self, screen: Point) {
        let p = self.to_world(screen);
        let Some(hit) = self.pick(p) else {
            if self.store.is_empty() && !self.readonly {
                self.request(Request::InsertImages);
            }
            return;
        };
        if let Kind::Group(group) = &hit.kind
            && !group.open
        {
            // Reach inside a closed group: select the member under the pointer.
            let tolerance = 3. / self.camera.z;
            let inner = self.store.descendants(&hit.id).into_iter().rev().find(|i| !i.is_group() && hit_item(i, p, &self.store, tolerance));
            if let Some(inner) = inner {
                let parent = self.store.parent_of(&inner);
                let id = match parent {
                    Some(parent) if parent.id != hit.id && !parent.group().is_some_and(|g| g.open) => parent.id.clone(),
                    _ => inner.id.clone(),
                };
                self.select([id]);
            }
            return;
        }
        if hit.note().is_some() && !self.readonly {
            self.select([hit.id.clone()]);
            self.start_editing(&hit.id);
            return;
        }
        if hit.image().is_some() {
            self.focus_image(&hit.id, true);
        }
    }
    /// The context menu (`openMenu`): the item under the pointer is selected first.
    pub fn open_menu(&mut self, input: PointerInput) {
        if self.session.is_some() {
            return;
        }
        if let Some(hit) = self.pick(self.to_world(point(input.x, input.y)))
            && !self.selected.contains(&hit.id)
        {
            self.select([hit.id.clone()]);
        }
        self.menu = Some(point(input.x, input.y));
        self.publish();
    }

    // ── Transform box and handles ────────────────────────────────────

    /// `frameCorners`: a single item's rotated box, or the axis-aligned bounds.
    pub fn frame_corners(&self) -> Option<[Point; 4]> {
        if self.selection.is_empty() || self.cropping.is_some() {
            return None;
        }
        let selected = self.selected_items();
        if selected.len() == 1 && !selected[0].is_group() {
            return Some(corners(&selected[0]));
        }
        let boxes: Vec<Rect> = selected.iter().map(|i| self.r#box(i)).collect();
        union(&boxes).map(|b| box_corners(&b))
    }
    /// `handleAt` (screen points): handle discs scale, the zone just outside a
    /// corner rotates, then whole edges scale.
    pub fn handle_at(&self, screen: Point, frame: &[Point; 4]) -> Option<BoxHandle> {
        let points = frame_handles(frame);
        let mut best: Option<(usize, f64)> = None;
        for (index, p) in points.iter().enumerate() {
            let distance = (p.x - screen.x).hypot(p.y - screen.y);
            if distance <= HANDLE_SIZE / 2. + 2. && best.is_none_or(|(_, d)| distance < d) {
                best = Some((index, distance));
            }
        }
        if let Some((index, _)) = best {
            return Some(BoxHandle::Scale(Handle::ORDER[index]));
        }
        if !inside_polygon(screen, frame) {
            for (i, p) in points.iter().enumerate().take(4) {
                if (p.x - screen.x).hypot(p.y - screen.y) <= ROTATE_REACH {
                    return Some(BoxHandle::Rotate(Handle::ORDER[i]));
                }
            }
        }
        for i in 0..4 {
            let (a, b) = (frame[i], frame[(i + 1) % 4]);
            if segment_distance(screen, a.x, a.y, b.x, b.y) <= HANDLE_SIZE / 2. {
                return Some(BoxHandle::Scale(Handle::ORDER[4 + i]));
            }
        }
        None
    }
    /// `updateCursor`.
    pub fn cursor(&self) -> Cursor {
        let session = self.session.as_ref();
        if matches!(session, Some(Session::Pan { .. })) {
            return Cursor::Grabbing;
        }
        if self.held.contains("KeyZ") || matches!(session, Some(Session::Zoom { .. })) {
            return Cursor::ZoomIn;
        }
        if self.held.contains("KeyS") || self.held.contains("KeyD") || self.held.contains("KeyC") || self.mode() == Mode::Draw {
            return Cursor::Crosshair;
        }
        if self.tool == Tool::Hand || self.held.contains("Space") {
            return Cursor::Grab;
        }
        if let (Some(screen), None) = (self.pointer, session) {
            let frame = match &self.cropping {
                Some(id) => self.store.get(id).filter(|i| i.image().is_some()).map(|i| corners(&i)),
                None => self.frame_corners(),
            };
            if let Some(frame) = frame {
                match self.handle_at(screen, &frame.map(|c| self.to_screen(c))) {
                    Some(BoxHandle::Rotate(_)) => return Cursor::Rotate,
                    Some(BoxHandle::Scale(Handle::N | Handle::S)) => return Cursor::ResizeNs,
                    Some(BoxHandle::Scale(Handle::E | Handle::W)) => return Cursor::ResizeEw,
                    Some(BoxHandle::Scale(Handle::Nw | Handle::Se)) => return Cursor::ResizeNwse,
                    Some(BoxHandle::Scale(_)) => return Cursor::ResizeNesw,
                    None => {}
                }
            }
        }
        Cursor::Default
    }

    // ── Keyboard ─────────────────────────────────────────────────────

    /// `keyDown`: returns whether the key was handled (the host stops it).
    pub fn key_down(&mut self, event: &KeyInput) -> bool {
        self.shift_down = event.shift;
        self.alt_down = event.alt;
        self.mod_down = event.meta || event.ctrl;
        if self.editing.is_some() {
            return false;
        }
        let plain = !event.meta && !event.ctrl && !event.alt;
        if event.code == "Space" && plain {
            // Space: tap to focus (or pause the slideshow); hold to pan, or ⇧Space-drag to snap to neighbours.
            if !event.repeat {
                self.held.insert("Space".into());
                self.space_tap = self.session.is_none() && !event.shift;
            }
            self.modifiers_changed();
            return true;
        }
        if HOLD_KEYS.contains(&event.code.as_str()) && plain {
            if !event.repeat {
                self.held.insert(event.code.clone());
                self.update_readout();
                self.publish();
            }
            return true;
        }
        if self.session.is_some() {
            self.modifiers_changed();
            if event.code == "Escape" {
                self.cancel_session();
                return true;
            }
            return event.is_modifier() && !event.code.starts_with("Control");
        }
        if event.is_modifier() {
            return false;
        }
        let Some(action) = actions::action_for_key(event, self.mode(), self.mac) else { return false };
        self.run(action);
        true
    }
    /// Space is down and so far a tap (no drag since it went down).
    pub fn space_tapped(&self) -> bool {
        self.space_tap && self.held.contains("Space")
    }

    /// The tap went to the host (Vim mode's leader): its release runs
    /// nothing here.
    pub fn cancel_space_tap(&mut self) {
        self.space_tap = false;
    }

    pub fn key_up(&mut self, event: &KeyInput) -> bool {
        self.shift_down = event.shift;
        self.alt_down = event.alt;
        self.mod_down = event.meta || event.ctrl;
        if event.code == "Space" {
            let tap = self.space_tap && self.held.contains("Space");
            self.held.remove("Space");
            self.space_tap = false;
            if tap && self.session.is_none() && self.editing.is_none() {
                let mode = self.mode();
                if let Some(action) = actions::ACTIONS.iter().find(|a| a.modes.contains(&mode) && a.keys.contains(&"Space")) {
                    self.run(action);
                }
            }
            self.modifiers_changed();
            return tap;
        }
        if self.held.remove(&event.code) {
            self.readout = None;
            self.publish();
            return true;
        }
        self.modifiers_changed();
        false
    }
    /// gpui's modifier changes between key events: ⇧ or Space mid-drag
    /// rebases the move.
    pub fn set_modifiers(&mut self, shift: bool, alt: bool, mod_: bool) {
        if (self.shift_down, self.alt_down, self.mod_down) == (shift, alt, mod_) {
            return;
        }
        self.shift_down = shift;
        self.alt_down = alt;
        self.mod_down = mod_;
        self.modifiers_changed();
    }
    /// The window lost focus (`blur`): held keys and readouts let go.
    pub fn blur(&mut self) {
        self.held.clear();
        self.space_tap = false;
        self.readout = None;
        self.publish();
    }
    /// Holding or releasing ⇧ (or Space) mid-drag switches move and rotate modes in place.
    fn modifiers_changed(&mut self) {
        let shift = self.shift_down;
        if let Some(Session::Rotate { snapped, .. }) = &mut self.session {
            *snapped = shift;
        }
        let pointer = match &self.session {
            Some(session @ (Session::Move { .. } | Session::Rotate { .. })) => Some(session.pointer()),
            _ => None,
        };
        if let (Some(id), Some(at)) = (pointer, self.pointer) {
            self.pointer_move(PointerInput {
                x: at.x,
                y: at.y,
                id,
                button: 0,
                shift: self.shift_down,
                alt: self.alt_down,
                mod_: self.mod_down,
            });
        }
    }

    // ── Readouts: colour (S) and pixel coordinates (D) ─────────────────

    fn image_at(&self, p: Point) -> Option<Arc<Item>> {
        self.store.all().iter().rev().find(|i| i.image().is_some() && hit_item(i, p, &self.store, 0.)).cloned()
    }
    fn update_readout(&mut self) {
        let screen = self.pointer;
        let color = self.held.contains("KeyS");
        let coords = !color && self.held.contains("KeyD");
        let Some(screen) = screen.filter(|_| color || coords) else {
            if self.readout.take().is_some() {
                self.publish();
            }
            return;
        };
        let p = self.to_world(screen);
        let image = self.image_at(p);
        let name = image.as_ref().and_then(|i| i.image()).map(|i| image_name(&i.src));
        let pixel = image.as_ref().map(|i| image_pixel(i, p));
        self.readout = Some(if color {
            let rgba = match (&image, pixel, &self.sampler) {
                (Some(item), Some(pixel), Some(sampler)) => {
                    let image = item.image().expect("image");
                    (pixel.x >= 0. && pixel.y >= 0. && pixel.x < image.w && pixel.y < image.h)
                        .then(|| sampler(&image_path(&image.src), pixel.x, pixel.y))
                        .flatten()
                }
                _ => None,
            };
            Readout::Color { x: screen.x, y: screen.y, rgba, name }
        } else {
            let size = match (&image, self.measure_origin, pixel) {
                (Some(item), Some(origin), Some(pixel)) => {
                    let a = image_pixel(item, origin);
                    Some((crate::js::round((pixel.x - a.x).abs()), crate::js::round((pixel.y - a.y).abs())))
                }
                _ => None,
            };
            Readout::Coords { x: screen.x, y: screen.y, pixel: pixel.map(|p| point(p.x.floor(), p.y.floor())), name, size }
        });
        self.publish();
    }
    fn copy_color(&mut self) {
        self.update_readout();
        let Some(Readout::Color { rgba: Some(rgba), .. }) = &self.readout else { return };
        let hex = format!("#{:02x}{:02x}{:02x}", rgba[0], rgba[1], rgba[2]);
        self.request(Request::CopyText(hex.clone()));
        self.request(Request::Toast(format!("Copied {hex}")));
    }

    // ── Drawing ──────────────────────────────────────────────────────

    fn add_draw_point(&mut self, session: &mut Session, p: Point, screen: Point) {
        let Session::Draw { points, origin, axis, .. } = session else { return };
        let (lx, ly) = (points[points.len() - 2], points[points.len() - 1]);
        let mut target = p;
        if let Some(lock) = axis {
            // ⇧: after 10 px the stroke locks to horizontal or vertical.
            let start = self.to_screen(*origin);
            if *lock == DrawAxis::Undecided {
                if (screen.x - start.x).abs() + (screen.y - start.y).abs() <= 10. {
                    return;
                }
                *lock = if (screen.x - start.x).abs() > (screen.y - start.y).abs() { DrawAxis::X } else { DrawAxis::Y };
            }
            target = if *lock == DrawAxis::X { point(p.x, origin.y) } else { point(origin.x, p.y) };
            points.truncate(2);
            points.extend([target.x, target.y]);
        } else {
            if (p.x - lx).abs() < 1e-9 && (p.y - ly).abs() < 1e-9 {
                return;
            }
            // Low-pass toward the pointer (PureRef pulls each sample 20% of the way); the tail is drawn to the pointer itself.
            points.extend([lx * 0.8 + p.x * 0.2, ly * 0.8 + p.y * 0.2]);
        }
        let mut world = points.clone();
        world.extend([target.x, target.y]);
        self.live = Some(self.stroke_from(&world, "live"));
        self.repaint();
    }
    /// `strokeFrom`: world points to a stroke around their centre, keeping the
    /// on-screen width the pen shows at the zoom it was drawn at.
    fn stroke_from(&self, world: &[f64], id: &str) -> Item {
        let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for p in world.chunks(2) {
            x0 = x0.min(p[0]);
            y0 = y0.min(p[1]);
            x1 = x1.max(p[0]);
            y1 = y1.max(p[1]);
        }
        let (cx, cy, z) = ((x0 + x1) / 2., (y0 + y1) / 2., self.camera.z);
        let mut points = Vec::with_capacity(world.len() / 2 * 3);
        for p in world.chunks(2) {
            points.extend([crate::js::round((p[0] - cx) * z * 100.) / 100., crate::js::round((p[1] - cy) * z * 100.) / 100., 0.5]);
        }
        let pen = self.preferences.pen;
        let mut item = Item::new(id, "a0", Kind::Stroke(Stroke::new(points, pen.color, pen.size, pen.dash)));
        item.x = cx;
        item.y = cy;
        item.scale = 1. / z;
        item
    }
    fn finish_stroke(&mut self, mut points: Vec<f64>, axis: bool, p: Point) {
        self.live = None;
        if !axis {
            points.extend([p.x, p.y]);
        }
        let mut stroke = self.stroke_from(&points, &new_item_id("s"));
        stroke.z = self.new_keys(1).into_iter().next().unwrap_or_else(|| "a0".into());
        stroke.added = self.next_added;
        self.next_added += 1.;
        self.store.put(vec![stroke]);
    }
    fn erase(&mut self, from: Point, to: Point) {
        let reach = 8. / self.camera.z;
        let steps = ((to.x - from.x).hypot(to.y - from.y) / reach).ceil().max(1.) as usize;
        let hits: Vec<String> = self
            .store
            .all()
            .iter()
            .filter(|i| i.stroke().is_some() && !i.locked)
            .filter(|i| {
                (0..=steps).any(|s| {
                    let t = s as f64 / steps as f64;
                    hit_item(i, point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t), &self.store, reach)
                })
            })
            .map(|i| i.id.clone())
            .collect();
        if !hits.is_empty() {
            self.store.remove(hits);
        }
    }

    // ── Notes ────────────────────────────────────────────────────────

    /// `addNote`: a note at the point (the pointer or the view's centre) that
    /// keeps its on-screen size at this zoom, edited at once.
    pub fn add_note(&mut self, at: Option<Point>) {
        if self.readonly {
            return;
        }
        if self.mode() != Mode::Board {
            self.set_tool(Tool::Select);
        }
        let anchor = at.unwrap_or_else(|| self.paste_anchor());
        let step = grid_step(self.camera.z);
        let position = if self.preferences.grid_snap { point(to_grid(anchor.x, step), to_grid(anchor.y, step)) } else { anchor };
        let (w, h) = note_layout(&*self.measure, "", false, None);
        let mut note = Item::new(
            new_item_id("n"),
            self.new_keys(1).into_iter().next().unwrap_or_else(|| "a0".into()),
            Kind::Note(Note { text: String::new(), w, h, fixed: false, compact: false, color: self.preferences.note_color }),
        );
        note.x = position.x;
        note.y = position.y;
        note.scale = 1. / self.camera.z;
        note.added = self.next_added;
        self.next_added += 1.;
        let id = note.id.clone();
        self.store.begin();
        self.store.put(vec![note]);
        self.creating = true;
        self.select([id.clone()]);
        self.editing = Some(id);
        self.publish();
        self.repaint();
    }
    pub fn edit_selected_note(&mut self) {
        if let Some(item) = self.selected_items().first().filter(|i| i.note().is_some()) {
            let id = item.id.clone();
            self.start_editing(&id);
        }
    }
    fn start_editing(&mut self, id: &str) {
        if self.readonly || self.editing.as_deref() == Some(id) {
            return;
        }
        self.finish_editing();
        self.store.begin();
        self.creating = false;
        self.editing = Some(id.to_owned());
        self.publish();
        self.repaint();
    }
    /// The text field's change: the note is laid out again.
    pub fn update_note_text(&mut self, id: &str, text: &str) {
        let Some(item) = self.store.get(id) else { return };
        let Some(note) = item.note() else { return };
        let (w, h) = note_layout(&*self.measure, text, note.compact, note.fixed.then_some(note.w));
        let mut next = (*item).clone();
        if let Some(note) = next.note_mut() {
            note.text = text.to_owned();
            note.w = w;
            note.h = h;
        }
        self.store.put(vec![next]);
        self.sync_store();
    }
    /// `finishEditing`: a new note left empty disappears without an undo step.
    pub fn finish_editing(&mut self) {
        let Some(id) = self.editing.take() else { return };
        let empty_new =
            self.creating && self.store.get(&id).and_then(|i| i.note().map(|n| crate::js::trim(&n.text).is_empty())).unwrap_or(false);
        if empty_new {
            self.store.cancel();
        } else {
            self.store.end();
        }
        self.creating = false;
        self.prune_selection();
        self.publish();
        self.repaint();
    }
    /// `editingLayout`: where a note's text field goes, in screen space.
    pub fn editing_layout(&self, id: &str) -> Option<NoteEditing> {
        let item = self.store.get(id)?;
        let note = item.note()?;
        Some(NoteEditing {
            origin: self.to_screen(point(item.x, item.y)),
            zoom: self.camera.z * item.scale,
            rotation: item.rotation,
            flip_x: item.flip_x,
            flip_y: item.flip_y,
            local: local_box(&item),
            margin: if note.compact { NOTE_MARGIN_COMPACT } else { NOTE_MARGIN_COMFORTABLE },
            item: item.clone(),
        })
    }
    /// `setNoteStyle`: colour (remembered for new notes), compact, fixed width.
    pub fn set_note_style(&mut self, color: Option<Option<DrawColor>>, compact: Option<bool>, fixed: Option<bool>) {
        let notes: Vec<Arc<Item>> = self.targets(None).into_iter().filter(|i| i.note().is_some()).collect();
        if notes.is_empty() {
            return;
        }
        if let Some(color) = color {
            let mut p = self.preferences.clone();
            p.note_color = color;
            self.set_preferences(p);
        }
        let next: Vec<Item> = notes
            .iter()
            .map(|item| {
                let mut next = (**item).clone();
                let old_w = item.note().map_or(0., |n| n.w);
                if let Some(note) = next.note_mut() {
                    if let Some(color) = color {
                        note.color = color;
                    }
                    if let Some(compact) = compact {
                        note.compact = compact;
                    }
                    if let Some(fixed) = fixed {
                        note.fixed = fixed;
                    }
                }
                let note = next.note().expect("note").clone();
                let (w, h) = note_layout(&*self.measure, &note.text, note.compact, note.fixed.then_some(old_w));
                let n = next.note_mut().expect("note");
                n.w = w;
                n.h = h;
                next
            })
            .collect();
        self.store.batch(|s| s.put(next));
        self.sync_store();
    }
    /// `fontsLoaded`: notes laid out again with the real text measure (not an edit).
    pub fn refit_notes(&mut self) {
        let changed: Vec<Item> = self
            .store
            .all()
            .iter()
            .filter_map(|item| {
                let note = item.note()?;
                let (w, h) = note_layout(&*self.measure, &note.text, note.compact, note.fixed.then_some(note.w));
                ((w - note.w).abs() > 0.5 || (h - note.h).abs() > 0.5).then(|| {
                    let mut next = (**item).clone();
                    let n = next.note_mut().expect("note");
                    n.w = w;
                    n.h = h;
                    next
                })
            })
            .collect();
        if !changed.is_empty() {
            self.store.refit(changed);
        }
        self.sync_store();
        self.repaint();
    }

    // ── Editing commands ─────────────────────────────────────────────

    pub fn undo(&mut self) {
        self.finish_editing();
        self.store.undo();
        self.prune_selection();
        self.sync_store();
    }
    pub fn redo(&mut self) {
        self.finish_editing();
        self.store.redo();
        self.prune_selection();
        self.sync_store();
    }
    pub fn delete_selection(&mut self) {
        let mut ids: Vec<String> = Vec::new();
        for item in self.selected_items() {
            ids.push(item.id.clone());
            ids.extend(self.store.descendants(&item.id).iter().map(|c| c.id.clone()));
        }
        if ids.is_empty() {
            return;
        }
        self.store.begin();
        self.store.remove(ids);
        self.remove_empty_groups();
        self.store.end();
        self.clear_selection();
        self.sync_store();
    }
    fn remove_empty_groups(&mut self) {
        for _ in 0..32 {
            let empty: Vec<String> =
                self.store.all().iter().filter(|i| i.is_group() && self.store.children(&i.id).is_empty()).map(|i| i.id.clone()).collect();
            if empty.is_empty() {
                return;
            }
            self.store.remove(empty);
        }
    }
    /// `group`: below its lowest member, in the members' shared group.
    pub fn group(&mut self) {
        let items = self.selected_items();
        if items.len() < 2 {
            return;
        }
        let parent = items[0].parent.clone().filter(|p| items.iter().all(|i| i.parent.as_deref() == Some(p.as_str())));
        let mut all: Vec<Arc<Item>> = items.clone();
        for item in &items {
            all.extend(self.store.descendants(&item.id));
        }
        all.sort_by(|a, b| a.z.cmp(&b.z));
        let lowest = all[0].z.clone();
        let below = self.store.all().iter().rfind(|i| i.z < lowest).map(|i| i.z.clone());
        let z =
            key_between(below.as_deref(), Some(&lowest)).or_else(|_| key_between(None, Some(&lowest))).unwrap_or_else(|_| lowest.clone());
        let mut group = Item::new(new_item_id("g"), z, Kind::Group(Group::default()));
        group.added = self.next_added;
        self.next_added += 1.;
        group.parent = parent;
        let id = group.id.clone();
        let mut next = vec![group];
        next.extend(items.iter().map(|i| Item { parent: Some(id.clone()), ..(**i).clone() }));
        self.store.batch(|s| s.put(next));
        self.select([id]);
        self.sync_store();
    }
    pub fn ungroup(&mut self) {
        let groups: Vec<Arc<Item>> = self.selected_items().into_iter().filter(|i| i.is_group()).collect();
        if groups.is_empty() {
            return;
        }
        let mut freed = Vec::new();
        self.store.begin();
        for group in &groups {
            let members = self.store.children(&group.id);
            freed.extend(members.iter().map(|m| m.id.clone()));
            let next: Vec<Item> = members.iter().map(|m| Item { parent: group.parent.clone(), ..(**m).clone() }).collect();
            self.store.put(next);
            self.store.remove([group.id.clone()]);
        }
        self.store.end();
        let mut keep: Vec<String> = self.selected_items().iter().filter(|i| !i.is_group()).map(|i| i.id.clone()).collect();
        keep.extend(freed);
        self.select(keep);
        self.sync_store();
    }
    /// `toggleLock`: locking lets the selection go, since locked items can't be picked.
    pub fn toggle_lock(&mut self) {
        let items = self.selected_items();
        let lock = items.iter().any(|i| !i.locked);
        let next: Vec<Item> = items.iter().map(|i| Item { locked: lock, ..(**i).clone() }).collect();
        self.store.batch(|s| s.put(next));
        if lock {
            self.clear_selection();
        }
        self.sync_store();
    }
    pub fn unlock_all(&mut self) {
        let locked: Vec<Item> = self.store.all().iter().filter(|i| i.locked).map(|i| Item { locked: false, ..(**i).clone() }).collect();
        if !locked.is_empty() {
            self.store.batch(|s| s.put(locked));
        }
        self.sync_store();
    }
    /// `reorder`: to the front (`true`) or the back, members with their groups.
    pub fn reorder(&mut self, front: bool) {
        let mut moving: Vec<Arc<Item>> = Vec::new();
        let mut ids = HashSet::new();
        for item in self.selected_items() {
            let descendants = self.store.descendants(&item.id);
            for i in std::iter::once(item).chain(descendants) {
                if ids.insert(i.id.clone()) {
                    moving.push(i);
                }
            }
        }
        if moving.is_empty() {
            return;
        }
        moving.sort_by(|a, b| a.z.cmp(&b.z));
        let rest: Vec<Arc<Item>> = self.store.all().iter().filter(|i| !ids.contains(&i.id)).cloned().collect();
        let keys = if front {
            keys_between(rest.last().map(|i| i.z.as_str()), None, moving.len())
        } else {
            keys_between(None, rest.first().map(|i| i.z.as_str()), moving.len())
        };
        let Ok(keys) = keys else { return };
        let next: Vec<Item> = moving.iter().zip(keys).map(|(i, z)| Item { z, ..(**i).clone() }).collect();
        self.store.batch(|s| s.put(next));
        self.sync_store();
    }
    /// `flip`: horizontally (`true`) or vertically, about the selection's centre.
    pub fn flip(&mut self, horizontal: bool) {
        let items = self.targets(None);
        let boxes: Vec<Rect> = items.iter().map(|i| self.r#box(i)).collect();
        let Some(b) = union(&boxes) else { return };
        let next: Vec<Item> = items.iter().map(|i| flip_item(i, center(&b), horizontal)).collect();
        self.store.batch(|s| s.put(next));
        self.sync_store();
    }
    /// `setOpacity`: the inspector's slider; `commit` false keeps the step open while it drags.
    pub fn set_opacity(&mut self, opacity: f64, commit: bool) {
        let items = self.targets(None);
        if items.is_empty() {
            return;
        }
        if !self.store.batching() {
            self.store.begin();
        }
        let next: Vec<Item> = items.iter().map(|i| Item { opacity: opacity.clamp(0., 1.), ..(**i).clone() }).collect();
        self.store.put(next);
        if commit {
            self.store.end();
        }
        self.sync_store();
    }
    /// Ends the slider's open step (`onPointerUp`).
    pub fn commit_opacity(&mut self) {
        self.store.end();
        self.sync_store();
    }
    /// `toggleImageFlag`: grayscale (`false`) or pixelated sampling (`true`).
    pub fn toggle_image_flag(&mut self, pixel: bool) {
        let images: Vec<Arc<Item>> = self.targets(None).into_iter().filter(|i| i.image().is_some()).collect();
        let flag = |i: &Image| if pixel { i.pixel } else { i.gray };
        let on = images.iter().any(|i| !flag(i.image().expect("image")));
        let next: Vec<Item> = images
            .iter()
            .map(|i| {
                let mut next = (**i).clone();
                let image = next.image_mut().expect("image");
                if pixel {
                    image.pixel = on;
                } else {
                    image.gray = on;
                }
                next
            })
            .collect();
        self.store.batch(|s| s.put(next));
        self.sync_store();
    }
    /// `resetTransform`: natural size, upright and unmirrored, in place.
    pub fn reset_transform(&mut self) {
        let items = if self.selection.is_empty() {
            let top: Vec<String> = self.store.children("").iter().map(|i| i.id.clone()).collect();
            self.targets(Some(&top))
        } else {
            self.targets(None)
        };
        let next: Vec<Item> =
            items.iter().map(|i| Item { scale: 1., rotation: 0., flip_x: false, flip_y: false, ..(**i).clone() }).collect();
        self.store.batch(|s| s.put(next));
        self.sync_store();
    }
    /// `toggleCropMode`: `None` toggles.
    pub fn toggle_crop_mode(&mut self, on: Option<bool>) {
        let on = on.unwrap_or(self.cropping.is_none());
        if !on {
            if self.cropping.take().is_some() {
                self.publish();
                self.repaint();
            }
            return;
        }
        let Some(image) = self.targets(None).into_iter().find(|i| i.image().is_some()) else { return };
        if self.readonly {
            return;
        }
        self.cropping = Some(image.id.clone());
        self.select([image.id.clone()]);
        self.publish();
        self.repaint();
    }
    pub fn reset_crop(&mut self) {
        let next: Vec<Item> = self
            .targets(None)
            .iter()
            .filter(|i| i.image().is_some_and(|img| img.crop.is_some()))
            .map(|i| {
                let image = i.image().expect("image");
                crate::crop::recrop(i, [0., 0., image.w, image.h])
            })
            .collect();
        self.store.batch(|s| s.put(next));
        self.sync_store();
    }
    fn crop_images(&self) -> Vec<Arc<Item>> {
        match &self.cropping {
            Some(id) => self.store.get(id).filter(|i| i.image().is_some()).into_iter().collect(),
            None => self.targets(None).into_iter().filter(|i| i.image().is_some()).collect(),
        }
    }
    pub fn reveal_image(&mut self) {
        if let Some(image) = self.targets(None).iter().find_map(|i| i.image().map(|img| image_path(&img.src))) {
            self.request(Request::Reveal(image));
        }
    }

    // ── Layout ───────────────────────────────────────────────────────

    /// `layoutEntries`: the selection, or every top-level item; a lone group
    /// means its members. Locked items stay put unless selected.
    fn layout_entries(&self) -> Vec<Entry> {
        let mut items = if self.selection.is_empty() { self.store.children("") } else { self.selected_items() };
        if items.len() == 1 && items[0].is_group() {
            items = self.store.children(&items[0].id);
        }
        items
            .into_iter()
            .filter(|i| !i.locked || self.selected.contains(&i.id))
            .map(|i| Entry {
                id: i.id.clone(),
                r#box: self.r#box(&i),
                scale: if i.is_group() { 1. } else { i.scale },
                name: match &i.kind {
                    Kind::Image(img) => image_name(&img.src),
                    Kind::Note(n) => crate::js::trim(&n.text).split('\n').next().unwrap_or("").to_owned(),
                    Kind::Group(g) => g.name.clone().unwrap_or_default(),
                    Kind::Stroke(_) => String::new(),
                },
                z: i.z.clone(),
                added: i.added,
            })
            .collect()
    }
    fn apply_moves(&mut self, moves: &Moves) {
        if moves.is_empty() {
            return;
        }
        let mut updates = Vec::new();
        for (id, (dx, dy)) in moves {
            for item in self.targets(Some(std::slice::from_ref(id))) {
                updates.push(move_item(&item, *dx, *dy));
            }
        }
        self.store.batch(|s| s.put(updates));
        self.sync_store();
    }
    fn aspect(&self) -> f64 {
        if self.width != 0. && self.height != 0. { (self.width + 1.) / (self.height + 1.) } else { 1.5 }
    }
    pub fn arrange_optimal(&mut self) {
        self.last_sort = None;
        let moves = layout::pack_optimal(&self.layout_entries(), self.aspect(), self.preferences.padding);
        self.apply_moves(&moves);
    }
    /// `arrangeSorted`: repeating on the same selection reverses the order.
    pub fn arrange_sorted(&mut self, kind: SortKind) {
        let mut ids = self.selection.clone();
        ids.sort();
        let selection = ids.join(",");
        let descending = self.last_sort.as_ref().is_some_and(|l| l.kind == kind && l.selection == selection && !l.descending)
            && kind != SortKind::Random;
        let entries = self.layout_entries();
        let (aspect, padding) = (self.aspect(), self.preferences.padding);
        let moves = layout::arrange(&entries, kind, aspect, descending, padding, &mut *self.random);
        self.apply_moves(&moves);
        self.last_sort = Some(LastSort { kind, descending, selection });
    }
    pub fn pack_and_fit(&mut self) {
        self.arrange_optimal();
        self.fit_all(true);
    }
    pub fn align(&mut self, side: Side) {
        let moves = layout::align_push(&self.layout_entries(), side, self.preferences.padding);
        self.apply_moves(&moves);
    }
    /// Row (`true`) or column.
    pub fn distribute(&mut self, horizontal: bool) {
        let moves = layout::distribute(&self.layout_entries(), horizontal, self.preferences.padding);
        self.apply_moves(&moves);
    }
    pub fn stack(&mut self) {
        let moves = layout::stack(&self.layout_entries());
        self.apply_moves(&moves);
    }
    pub fn normalize(&mut self, rule: NormalizeRule) {
        let entries = self.layout_entries();
        let factors = layout::normalize(&entries, rule, false);
        let mut updates = Vec::new();
        for entry in &entries {
            let Some(factor) = factors.get(&entry.id).filter(|f| (**f - 1.).abs() >= 1e-9) else { continue };
            for item in self.targets(Some(std::slice::from_ref(&entry.id))) {
                updates.push(scale_item(&item, center(&entry.r#box), *factor));
            }
        }
        if !updates.is_empty() {
            self.store.batch(|s| s.put(updates));
        }
        self.sync_store();
    }

    // ── Clipboard and import ─────────────────────────────────────────

    /// `copyText`: the selection with its members, marked as board items.
    pub fn copy_text(&self) -> String {
        let mut items: Vec<Arc<Item>> = Vec::new();
        let mut ids = HashSet::new();
        for item in self.selected_items() {
            let descendants = self.store.descendants(&item.id);
            for i in std::iter::once(item).chain(descendants) {
                if ids.insert(i.id.clone()) {
                    items.push(i);
                }
            }
        }
        items.sort_by(|a, b| a.z.cmp(&b.z));
        let lines: Vec<String> = items.iter().map(|i| crate::model::item_json(i)).collect();
        format!("{{\"{CLIPBOARD_MARKER}\":1,\"items\":[{}]}}", lines.join(","))
    }
    pub fn copy(&mut self) {
        if !self.selection.is_empty() {
            let text = self.copy_text();
            self.request(Request::CopyText(text));
        }
    }
    pub fn cut(&mut self) {
        self.copy();
        self.delete_selection();
    }
    pub fn duplicate(&mut self) {
        let text = self.copy_text();
        let at = self.paste_anchor();
        self.paste_items(&text, at);
    }
    /// `pasteAnchor`: the pointer when it's over the board, else the view's centre.
    pub fn paste_anchor(&self) -> Point {
        match self.pointer {
            Some(p) if p.x >= 0. && p.y >= 0. && p.x <= self.width && p.y <= self.height => self.to_world(p),
            _ => center(&self.view()),
        }
    }
    /// `pasteText`: board items paste as items, web addresses are for the host
    /// to download, other text becomes a note. `uris` is the clipboard's
    /// `text/uri-list`.
    pub fn paste_text(&mut self, text: &str, uris: &str) -> PasteOutcome {
        if self.readonly {
            return PasteOutcome::Handled;
        }
        let trimmed = crate::js::trim(text);
        let anchor = self.paste_anchor();
        if self.paste_items(trimmed, anchor) {
            return PasteOutcome::Handled;
        }
        let is_url = |line: &&str| {
            let lower = line.to_ascii_lowercase();
            (lower.starts_with("http://") && line.len() > 7) || (lower.starts_with("https://") && line.len() > 8)
        };
        let source = if uris.is_empty() { trimmed } else { uris };
        let urls: Vec<String> = source.split_whitespace().filter(is_url).map(str::to_owned).collect();
        let words = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
        if !urls.is_empty() && (!uris.is_empty() || urls.join(" ") == words) {
            return PasteOutcome::Download { urls, at: anchor };
        }
        if !trimmed.is_empty() {
            let text = crate::js::slice_units(trimmed, 100_000).to_owned();
            let (w, h) = note_layout(&*self.measure, trimmed, false, None);
            let mut note = Item::new(
                new_item_id("n"),
                self.new_keys(1).into_iter().next().unwrap_or_else(|| "a0".into()),
                Kind::Note(Note { text, w, h, fixed: false, compact: false, color: self.preferences.note_color }),
            );
            note.x = anchor.x;
            note.y = anchor.y;
            note.scale = 1. / self.camera.z;
            note.added = self.next_added;
            self.next_added += 1.;
            let id = note.id.clone();
            self.store.batch(|s| s.put(vec![note]));
            self.select([id]);
        }
        self.sync_store();
        PasteOutcome::Handled
    }
    /// `pasteItems`: copied board items, with fresh ids and keys, centred on `at`.
    pub fn paste_items(&mut self, text: &str, at: Point) -> bool {
        let Ok(data) = json::parse(text) else { return false };
        let Some(record) = data.as_object() else { return false };
        if !record.contains_key(CLIPBOARD_MARKER) {
            return false;
        }
        let Some(values) = record.get("items").and_then(Value::as_array) else { return false };
        let parsed: Vec<Item> = values.iter().filter_map(parse_item).collect();
        if parsed.is_empty() {
            return true;
        }
        let ids: std::collections::HashMap<String, String> =
            parsed.iter().map(|i| (i.id.clone(), new_item_id(if i.is_group() { "g" } else { "i" }))).collect();
        let keys = self.new_keys(parsed.len());
        struct Parsed<'a>(&'a [Item]);
        impl Lookup for Parsed<'_> {
            fn get(&self, id: &str) -> Option<Arc<Item>> {
                self.0.iter().find(|i| i.id == id).cloned().map(Arc::new)
            }
            fn children(&self, id: &str) -> Vec<Arc<Item>> {
                self.0.iter().filter(|i| i.parent.as_deref() == Some(id)).cloned().map(Arc::new).collect()
            }
        }
        let lookup = Parsed(&parsed);
        let boxes: Vec<Rect> =
            parsed.iter().filter(|i| i.parent.as_ref().is_none_or(|p| !ids.contains_key(p))).map(|i| world_box(i, &lookup)).collect();
        let (dx, dy) = union(&boxes).map_or((0., 0.), |b| (at.x - (b.x + b.w / 2.), at.y - (b.y + b.h / 2.)));
        let mut items = Vec::new();
        for (i, item) in parsed.iter().enumerate() {
            let mut next = move_item(item, dx, dy);
            next.id = ids[&item.id].clone();
            next.z = keys.get(i).cloned().unwrap_or_else(|| "a0".into());
            next.added = self.next_added;
            self.next_added += 1.;
            next.parent = item.parent.as_ref().and_then(|p| ids.get(p).cloned());
            items.push(next);
        }
        let new_ids: HashSet<String> = items.iter().map(|i| i.id.clone()).collect();
        let top: Vec<String> =
            items.iter().filter(|i| i.parent.as_ref().is_none_or(|p| !new_ids.contains(p))).map(|i| i.id.clone()).collect();
        self.store.batch(|s| s.put(items));
        self.select(top);
        self.sync_store();
        true
    }
    /// `place`: new images (vault path and natural size) land centred on the
    /// anchor, large ones scaled to fit the view; they are selected, and two
    /// or more are packed. Adding and packing are one undo step.
    pub fn place(&mut self, images: &[(String, f64, f64)], at: Option<Point>) {
        if images.is_empty() || self.readonly {
            return;
        }
        let anchor = at.unwrap_or_else(|| self.paste_anchor());
        let view = self.view();
        let keys = self.new_keys(images.len());
        let mut items: Vec<Item> = Vec::new();
        for (i, (path, w, h)) in images.iter().enumerate() {
            let fit = ((view.w.min(view.h) * 0.8) / w.max(*h)).min(1.);
            let mut item = Item::new(
                new_item_id("i"),
                keys.get(i).cloned().unwrap_or_else(|| "a0".into()),
                Kind::Image(Image { src: format!("[[{path}]]"), w: *w, h: *h, crop: None, gray: false, pixel: false }),
            );
            item.x = anchor.x;
            item.y = anchor.y;
            item.scale = fit;
            item.added = self.next_added;
            self.next_added += 1.;
            items.push(item);
        }
        let ids: Vec<String> = items.iter().map(|i| i.id.clone()).collect();
        self.store.begin();
        self.store.put(items.clone());
        if items.len() > 1 {
            let entries: Vec<Entry> = items
                .iter()
                .map(|i| Entry {
                    id: i.id.clone(),
                    r#box: self.r#box(i),
                    scale: i.scale,
                    name: image_name(&i.image().expect("image").src),
                    z: i.z.clone(),
                    added: i.added,
                })
                .collect();
            let moves = layout::pack_optimal(&entries, self.aspect(), self.preferences.padding);
            let packed: Vec<Item> =
                items.iter().map(|i| moves.get(&i.id).map_or_else(|| i.clone(), |(dx, dy)| move_item(i, *dx, *dy))).collect();
            let boxes: Vec<Rect> = packed.iter().map(|i| self.r#box(i)).collect();
            let b = union(&boxes).expect("boxes");
            let centred: Vec<Item> =
                packed.iter().map(|i| move_item(i, anchor.x - (b.x + b.w / 2.), anchor.y - (b.y + b.h / 2.))).collect();
            self.store.put(centred);
        }
        self.store.end();
        self.set_tool(Tool::Select);
        self.select(ids.clone());
        let boxes: Vec<Rect> = ids.iter().filter_map(|id| self.store.get(id)).map(|i| self.r#box(&i)).collect();
        if let Some(b) = union(&boxes)
            && !(b.x >= view.x && b.y >= view.y && b.x + b.w <= view.x + view.w && b.y + b.h <= view.y + view.h)
        {
            self.focus_box(b, false);
        }
        self.sync_store();
    }

    // ── Slideshow ────────────────────────────────────────────────────

    /// `toggleSlideshow`: the selected images, or all of them (at least two).
    pub fn toggle_slideshow(&mut self, on: Option<bool>) {
        let on = on.unwrap_or(self.slideshow.is_none());
        if !on {
            self.slideshow = None;
            self.publish();
            return;
        }
        let mut images: Vec<Arc<Item>> = self.targets(None).into_iter().filter(|i| i.image().is_some()).collect();
        if images.len() < 2 {
            images = self.store.all().iter().filter(|i| i.image().is_some()).cloned().collect();
        }
        if images.len() < 2 {
            self.request(Request::Toast("A slideshow needs at least two images.".into()));
            return;
        }
        self.finish_editing();
        self.toggle_crop_mode(Some(false));
        self.tool = Tool::Select;
        images.sort_by(|a, b| a.z.cmp(&b.z));
        let now = (self.clock)();
        self.slideshow = Some(Slideshow {
            ids: images.iter().map(|i| i.id.clone()).collect(),
            index: 0,
            playing: true,
            started: now,
            remaining: self.preferences.slideshow_seconds * 1000.,
            pool: Vec::new(),
        });
        self.clear_selection();
        if self.preferences.slideshow_order != SlideOrder::Ordered {
            let index = self.next_slide_index(1);
            if let Some(s) = &mut self.slideshow {
                s.index = index;
            }
        }
        self.show_slide();
    }
    pub fn pause_slideshow(&mut self) {
        let now = (self.clock)();
        let Some(slide) = &mut self.slideshow else { return };
        if slide.playing {
            slide.remaining = (slide.remaining - (now - slide.started)).max(0.);
            slide.playing = false;
        } else {
            slide.playing = true;
            slide.started = now;
        }
        self.publish();
    }
    /// `setSlideshow`: seconds per image and the order (remembered).
    pub fn set_slideshow(&mut self, seconds: Option<f64>, order: Option<SlideOrder>) {
        let mut p = self.preferences.clone();
        if let Some(seconds) = seconds.filter(|s| *s != 0.) {
            p.slideshow_seconds = seconds;
        }
        if let Some(order) = order {
            p.slideshow_order = order;
        }
        self.set_preferences(p);
        let (now, remaining) = ((self.clock)(), self.preferences.slideshow_seconds * 1000.);
        if let Some(slide) = self.slideshow.as_mut().filter(|s| s.playing) {
            slide.started = now;
            slide.remaining = remaining;
            self.publish();
        }
    }
    pub fn slideshow_step(&mut self, direction: i32) {
        let Some(slide) = &self.slideshow else { return };
        let count = slide.ids.len();
        let index = if direction > 0 { self.next_slide_index(1) } else { (slide.index + count - 1) % count };
        if let Some(s) = &mut self.slideshow {
            s.index = index;
        }
        self.show_slide();
    }
    fn next_slide_index(&mut self, direction: i32) -> usize {
        let order = self.preferences.slideshow_order;
        let Some(slide) = self.slideshow.as_ref() else { return 0 };
        let (count, index) = (slide.ids.len(), slide.index);
        match order {
            SlideOrder::Random => {
                let pick = (((self.random)() * count as f64).floor() as usize).min(count - 1);
                if pick == index { (pick + 1) % count } else { pick }
            }
            SlideOrder::Shuffle => {
                // Every image once before any repeats.
                if self.slideshow.as_ref().is_some_and(|s| s.pool.is_empty()) {
                    let mut pool: Vec<usize> = (0..count).filter(|i| *i != index).collect();
                    for i in (1..pool.len()).rev() {
                        let j = (((self.random)() * (i + 1) as f64).floor() as usize).min(i);
                        pool.swap(i, j);
                    }
                    self.slideshow.as_mut().expect("slideshow").pool = pool;
                }
                self.slideshow.as_mut().expect("slideshow").pool.pop().unwrap_or(0)
            }
            SlideOrder::Ordered => ((index as i64 + direction as i64).rem_euclid(count as i64)) as usize,
        }
    }
    fn show_slide(&mut self) {
        let Some(slide) = &self.slideshow else { return };
        let id = slide.ids[slide.index].clone();
        if let Some(item) = self.store.get(&id) {
            self.focused_image = Some(id);
            self.focus_history = None;
            let target = self.camera_for(&self.r#box(&item));
            self.set_camera(target, true);
        }
        let (now, remaining) = ((self.clock)(), self.preferences.slideshow_seconds * 1000.);
        if let Some(slide) = &mut self.slideshow {
            slide.started = now;
            slide.remaining = remaining;
        }
        self.publish();
    }

    // ── Rendering ────────────────────────────────────────────────────

    /// What the canvas draws now (`draw`'s scene).
    pub fn scene(&self) -> Scene<'_> {
        let hide_frame =
            self.session.as_ref().is_some_and(|s| !matches!(s, Session::Pan { .. } | Session::Zoom { .. } | Session::Press { .. }));
        let mut highlighted = HashSet::new();
        for item in self.selected_items() {
            if item.is_group() {
                highlighted.extend(self.store.descendants(&item.id).iter().map(|c| c.id.clone()));
            }
        }
        let showing = self.slideshow.is_some();
        let frame = self
            .frame_corners()
            .filter(|_| !hide_frame && !showing)
            .map(|corners| Frame { corners, handles: !self.readonly && !self.targets(None).iter().all(|i| i.locked) });
        Scene {
            store: &self.store,
            camera: self.camera,
            width: self.width,
            height: self.height,
            dpr: self.dpr,
            grid: self.preferences.grid,
            canvas_gray: self.preferences.canvas_gray,
            selection: if showing { &[] } else { &self.selection },
            highlighted,
            hover: if showing || self.mode() == Mode::Draw { None } else { self.hover.as_deref() },
            editing: self.editing.as_deref(),
            frame,
            band: self.band,
            guides: &self.guides,
            drop_target: self.drop_target.as_deref(),
            cropping: self.cropping.as_deref(),
            measure: self.measure_box,
            live: self.live.as_ref(),
            eraser: self.eraser_at.filter(|_| self.tool == Tool::Eraser).map(|p| (p, 8.)),
        }
    }
    /// `exportPng`'s setup: the selection (or the whole board), padded 16, at
    /// up to 8,192 pixels a side and 4× at most.
    pub fn export_plan(&self, selection_only: bool) -> Option<ExportPlan> {
        let items = if selection_only && !self.selection.is_empty() { self.selected_items() } else { self.store.children("") };
        let boxes: Vec<Rect> = items.iter().map(|i| self.r#box(i)).collect();
        let area = expand(&union(&boxes)?, 16.);
        let scale = (8192. / area.w.max(area.h)).min(4.);
        let mut include = HashSet::new();
        for item in &items {
            include.insert(item.id.clone());
            include.extend(self.store.descendants(&item.id).iter().map(|c| c.id.clone()));
        }
        Some(ExportPlan {
            area,
            scale,
            width: crate::js::round(area.w * scale).max(1.) as u32,
            height: crate::js::round(area.h * scale).max(1.) as u32,
            include,
        })
    }
}

/// The grid's line levels for drawing (`gridLevels` with the renderer's
/// cells): dots every 20 px rising by 2, lines every 50 px rising by 4.
pub fn grid_levels(zoom: f64, dots: bool) -> (f64, f64, f64) {
    if dots { snapping::grid_levels(zoom, 20., 2.) } else { snapping::grid_levels(zoom, 50., 4.) }
}

/// `crop_of` for renderers: an image item's visible region.
pub fn visible_crop(item: &Item) -> Option<[f64; 4]> {
    item.image().map(crop_of)
}
