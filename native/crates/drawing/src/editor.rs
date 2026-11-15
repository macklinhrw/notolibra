//! The Drawing editor without UI: a port of `DrawingEditor` (`src/drawings/editor.ts`) minus
//! the DOM and canvas drawing. The app feeds it pointer, key, wheel and clipboard input and
//! draws from its state: the store's shapes ([`Editor::page_shapes`]), the overlay
//! ([`Editor::active`], [`Editor::handles`], [`Editor::brush`], [`Editor::guides`], …) and the
//! panel state ([`Editor::ui`]). Tests drive it the same way, headless, as the TypeScript tests
//! drive `DrawingEditor` through `PointerInput`.
//!
//! Differences from the TypeScript, all forced by the missing DOM or by Rust:
//! - Time comes from inputs (`PointerInput::time`, `laser(now)`), never a clock, so tests are
//!   deterministic.
//! - Instead of callbacks and listeners, the editor queues [`Request`]s ([`Editor::take_requests`])
//!   and bumps [`Editor::ui_version`] when [`Editor::ui`] changes (`publish`); store changes are
//!   drained with [`Editor::take_changes`].
//! - Edge auto-pan runs from the app's frame loop ([`Editor::edge_scroll_step`]) rather than
//!   `requestAnimationFrame`.
//! - The cursor is state ([`Editor::cursor`]), not a style written to a container.
//! - A right-button `pointer_down` opens the context menu, as the TypeScript's DOM handler does
//!   before `pointerDown`.

use crate::arrows::{bindable, binding_at, resolve_arrow};
use crate::geometry::{
    arrow_curve, brush_hits, eraser_hits, fit_shape, geometry_bounds, hit_shape, inside_shape, label_box, local_bounds, move_shape,
    normalize_angle, resize_shape, rotate_shape, scale_local, to_local, to_page, visual_bounds,
};
use crate::layout::{family, font_pixels, measure_text_shape};
use crate::markdown::toggle_task;
use crate::model::{
    Arrowhead, Binding, DARK_PALETTE, DEFAULT_PAGE, DEFAULT_STYLE, DrawColor, DrawDash, DrawFill, DrawFont, DrawSize, GeoKind, NOTE_SIZE,
    PageRecord, Shape, ShapeKind, ShapeStyle, Spline, TextAlign, by_index, js_round, js_trim, link_from_input, link_target, new_shape_id,
    parse_shape, round, round_angle, shape_json, shape_text, text_field, utf16_slice,
};
use crate::paint::{PaintOp, TextSpot};
use crate::render::PaintCache;
use crate::snapping::{Guide, snap_box, snap_point, to_grid};
use crate::store::{Change, DrawingStore};
pub use canvas_core::camera::Camera;
use canvas_core::camera::touch_span;
use canvas_core::fractional::{generate_key_between, generate_n_keys_between};
use canvas_core::geom::{Point, Rect, box_from_points, center, contains, expand, js_hypot, js_max, js_min, overlaps, union};
use canvas_core::json::{self, Value};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::f64::consts::PI;
use std::sync::Arc;

const CLIPBOARD_KEY: &str = "second-brain-drawing";

// ── Public types ─────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    Select,
    Hand,
    Draw,
    Highlight,
    Eraser,
    Laser,
    Geo,
    Arrow,
    Line,
    Text,
    Note,
    Frame,
}

/// tldraw's tool letters (`toolKeys`): the key, its tool, and what the
/// app's keymap lists for it (docs/keymaps.md shows these in Hotkeys,
/// which-key and `?` from this table, so the lists can't drift).
pub const TOOL_KEYS: &[(&str, Tool, &str)] = &[
    ("v", Tool::Select, "Select tool"),
    ("h", Tool::Hand, "Hand tool"),
    ("d", Tool::Draw, "Draw tool"),
    ("p", Tool::Draw, "Draw tool"),
    ("b", Tool::Draw, "Draw tool"),
    ("e", Tool::Eraser, "Eraser tool"),
    ("k", Tool::Laser, "Laser pointer"),
    ("a", Tool::Arrow, "Arrow tool"),
    ("l", Tool::Line, "Line tool"),
    ("t", Tool::Text, "Text tool"),
    ("n", Tool::Note, "Note tool"),
    ("f", Tool::Frame, "Frame tool"),
    ("r", Tool::Geo, "Rectangle"),
    ("o", Tool::Geo, "Ellipse"),
    ("g", Tool::Geo, "Shape (the last one)"),
];

impl Tool {
    pub fn as_str(self) -> &'static str {
        match self {
            Tool::Select => "select",
            Tool::Hand => "hand",
            Tool::Draw => "draw",
            Tool::Highlight => "highlight",
            Tool::Eraser => "eraser",
            Tool::Laser => "laser",
            Tool::Geo => "geo",
            Tool::Arrow => "arrow",
            Tool::Line => "line",
            Tool::Text => "text",
            Tool::Note => "note",
            Tool::Frame => "frame",
        }
    }
    /// `toolKeys`: the tldraw key for a tool ([`TOOL_KEYS`]).
    fn for_key(key: &str) -> Option<Tool> {
        TOOL_KEYS.iter().find(|(k, _, _)| *k == key).map(|(_, tool, _)| *tool)
    }
    /// `toolStyles`: the shape type whose styles the panel shows for the tool.
    fn shape_type(self) -> Option<&'static str> {
        Some(match self {
            Tool::Draw => "draw",
            Tool::Highlight => "highlight",
            Tool::Geo => "geo",
            Tool::Arrow => "arrow",
            Tool::Line => "line",
            Tool::Text => "text",
            Tool::Note => "note",
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PointerKind {
    Mouse,
    Pen,
    Touch,
}

/// A normalized pointer event in viewport coordinates (`PointerInput`). `modifier` is ⌘ or
/// Ctrl; `button` is 0 (left), 1 (middle) or 2 (right); `time` is a monotonic clock in ms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerInput {
    pub x: f64,
    pub y: f64,
    pub id: u64,
    pub kind: PointerKind,
    pub button: u8,
    pub pressure: f64,
    pub shift: bool,
    pub alt: bool,
    pub modifier: bool,
    pub time: f64,
}

impl PointerInput {
    /// A left mouse press or move at `x`, `y` at time 0 (tests set the rest with struct update).
    pub fn mouse(x: f64, y: f64) -> Self {
        Self { x, y, id: 1, kind: PointerKind::Mouse, button: 0, pressure: 0.5, shift: false, alt: false, modifier: false, time: 0.0 }
    }
    pub fn point(&self) -> Point {
        Point::new(self.x, self.y)
    }
}

/// A key press. `key` is lowercase like the DOM's `event.key.toLowerCase()` (`"a"`, `"escape"`,
/// `"arrowleft"`, `" "`, `"]"`); `code` is the physical key (`"KeyA"`, `"Digit1"`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeyInput {
    pub key: String,
    pub code: String,
    pub modifier: bool,
    pub shift: bool,
    pub alt: bool,
}

impl KeyInput {
    /// A key with its `Key…` code (`"g"` → `"KeyG"`).
    pub fn new(key: &str) -> Self {
        Self { key: key.into(), code: format!("Key{}", key.to_uppercase()), ..Self::default() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Corner {
    Nw,
    N,
    Ne,
    E,
    Se,
    S,
    Sw,
    W,
}

impl Corner {
    const ALL: [Corner; 8] = [Corner::Nw, Corner::N, Corner::Ne, Corner::E, Corner::Se, Corner::S, Corner::Sw, Corner::W];
    fn opposite(self) -> Corner {
        match self {
            Corner::Nw => Corner::Se,
            Corner::N => Corner::S,
            Corner::Ne => Corner::Sw,
            Corner::E => Corner::W,
            Corner::Se => Corner::Nw,
            Corner::S => Corner::N,
            Corner::Sw => Corner::Ne,
            Corner::W => Corner::E,
        }
    }
    fn west(self) -> bool {
        matches!(self, Corner::Nw | Corner::W | Corner::Sw)
    }
    fn east(self) -> bool {
        matches!(self, Corner::Ne | Corner::E | Corner::Se)
    }
    fn north(self) -> bool {
        matches!(self, Corner::Nw | Corner::N | Corner::Ne)
    }
    fn south(self) -> bool {
        matches!(self, Corner::Sw | Corner::S | Corner::Se)
    }
    /// An edge (one letter) rather than a corner.
    fn edge(self) -> bool {
        matches!(self, Corner::N | Corner::E | Corner::S | Corner::W)
    }
}

/// A selection handle: resize corners and edges, rotation, an arrow's ends and bend, a line's
/// vertices and the midpoints that insert one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Handle {
    Corner(Corner),
    Rotate,
    Start,
    End,
    Bend,
    Point(usize),
    Insert(usize),
}

/// The style keys of [`ShapeStyle`], for the style panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StyleKey {
    Color,
    Size,
    Fill,
    Dash,
    Font,
    Align,
    VerticalAlign,
    Opacity,
    Geo,
    StartHead,
    EndHead,
    Spline,
}

/// `styleKeys`: the styles each shape type uses.
pub fn style_keys(shape_type: &str) -> &'static [StyleKey] {
    use StyleKey::*;
    match shape_type {
        "draw" => &[Color, Size, Fill, Dash, Opacity],
        "highlight" => &[Color, Size, Opacity],
        "geo" => &[Color, Size, Fill, Dash, Font, Align, VerticalAlign, Geo, Opacity],
        "arrow" => &[Color, Size, Dash, Font, StartHead, EndHead, Opacity],
        "line" => &[Color, Size, Dash, Spline, Opacity],
        "text" => &[Color, Size, Font, Align, Opacity],
        "note" => &[Color, Size, Font, Align, VerticalAlign, Opacity],
        _ => &[Opacity],
    }
}

/// A `Partial<ShapeStyle>`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StylePatch {
    pub color: Option<DrawColor>,
    pub size: Option<DrawSize>,
    pub fill: Option<DrawFill>,
    pub dash: Option<DrawDash>,
    pub font: Option<DrawFont>,
    pub align: Option<TextAlign>,
    pub vertical_align: Option<TextAlign>,
    pub opacity: Option<f64>,
    pub geo: Option<GeoKind>,
    pub start_head: Option<Arrowhead>,
    pub end_head: Option<Arrowhead>,
    pub spline: Option<Spline>,
}

impl StylePatch {
    fn apply(&self, style: &mut ShapeStyle) {
        macro_rules! set { ($($f:ident),*) => { $(if let Some(v) = self.$f { style.$f = v; })* } }
        set!(color, size, fill, dash, font, align, vertical_align, opacity, geo, start_head, end_head, spline);
    }
    fn keys(&self) -> Vec<StyleKey> {
        let mut keys = Vec::new();
        let mut add = |present: bool, key| {
            if present {
                keys.push(key)
            }
        };
        add(self.color.is_some(), StyleKey::Color);
        add(self.size.is_some(), StyleKey::Size);
        add(self.fill.is_some(), StyleKey::Fill);
        add(self.dash.is_some(), StyleKey::Dash);
        add(self.font.is_some(), StyleKey::Font);
        add(self.align.is_some(), StyleKey::Align);
        add(self.vertical_align.is_some(), StyleKey::VerticalAlign);
        add(self.opacity.is_some(), StyleKey::Opacity);
        add(self.geo.is_some(), StyleKey::Geo);
        add(self.start_head.is_some(), StyleKey::StartHead);
        add(self.end_head.is_some(), StyleKey::EndHead);
        add(self.spline.is_some(), StyleKey::Spline);
        keys
    }
}

/// Writes one style into a shape (`record[key] = value`); the caller checks the type uses it.
fn set_style(shape: &mut Shape, key: StyleKey, style: &ShapeStyle) {
    match key {
        StyleKey::Color => shape.color = style.color,
        StyleKey::Size => shape.size = style.size,
        StyleKey::Fill => shape.fill = style.fill,
        StyleKey::Dash => shape.dash = style.dash,
        StyleKey::Opacity => shape.opacity = style.opacity,
        _ => match (&mut shape.kind, key) {
            (
                ShapeKind::Geo { font, .. } | ShapeKind::Arrow { font, .. } | ShapeKind::Text { font, .. } | ShapeKind::Note { font, .. },
                StyleKey::Font,
            ) => *font = style.font,
            (ShapeKind::Geo { align, .. } | ShapeKind::Text { align, .. } | ShapeKind::Note { align, .. }, StyleKey::Align) => {
                *align = style.align
            }
            (ShapeKind::Geo { vertical_align, .. } | ShapeKind::Note { vertical_align, .. }, StyleKey::VerticalAlign) => {
                *vertical_align = style.vertical_align
            }
            (ShapeKind::Geo { geo, .. }, StyleKey::Geo) => *geo = style.geo,
            (ShapeKind::Arrow { start_head, .. }, StyleKey::StartHead) => *start_head = style.start_head,
            (ShapeKind::Arrow { end_head, .. }, StyleKey::EndHead) => *end_head = style.end_head,
            (ShapeKind::Line { spline, .. }, StyleKey::Spline) => *spline = style.spline,
            _ => {}
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    ToolLock,
    Grid,
    Snap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reorder {
    Forward,
    Backward,
    Front,
    Back,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    CenterX,
    Right,
    Top,
    CenterY,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
}

/// The CSS cursor the TypeScript would set on the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cursor {
    Default,
    Pointer,
    Grab,
    Grabbing,
    Move,
    Crosshair,
    Text,
    Alias,
    ResizeEw,
    ResizeNs,
    ResizeNwse,
    ResizeNesw,
}

/// What the UI must act on, drained with [`Editor::take_requests`].
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Open a link (`onFollow`): a `brain-note:` address or URL. `keep` opens it in another tab,
    /// `background` without switching to it, `side` in a split.
    Follow {
        target: String,
        keep: bool,
        background: bool,
        side: bool,
    },
    /// Show the text field for this shape ([`Editor::editing_layout`]).
    EditingStarted(String),
    /// Hide the text field and give the canvas focus back.
    EditingFinished,
    /// Show the context menu at this viewport point.
    MenuOpened(Point),
    MenuClosed,
}

/// `EditorUi`: what the panels and menus show. Compared on every change (`publish`);
/// [`Editor::ui_version`] bumps when it differs.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorUi {
    pub tool: Tool,
    pub style: ShapeStyle,
    pub selection: Vec<String>,
    pub zoom: f64,
    pub can_undo: bool,
    pub can_redo: bool,
    pub editing: Option<String>,
    pub readonly: bool,
    pub empty: bool,
    pub page: String,
    pub pages: Vec<PageRecord>,
    pub tool_lock: bool,
    pub grid: bool,
    pub snap: bool,
    pub focused_group: Option<String>,
    pub menu: Option<Point>,
    /// Style keys relevant to the active tool or selection, for the style panel.
    pub styles: BTreeSet<StyleKey>,
    pub selection_types: BTreeSet<&'static str>,
    pub locked: bool,
    pub grouped: bool,
}

/// Where the text field sits: `text_box` (the TypeScript's `box`, a Rust keyword) is in the
/// shape's rotated frame, `origin` is the shape's origin on screen.
#[derive(Clone, Debug)]
pub struct EditingLayout {
    pub shape: Arc<Shape>,
    pub text_box: Rect,
    pub pixels: f64,
    pub origin: Point,
    pub rotation: f64,
    pub zoom: f64,
}

/// The frame selection handles live in: the shape's own for a single rotated shape (`origin`),
/// else the page-space selection box.
#[derive(Clone, Debug)]
pub struct SelectionFrame {
    pub rect: Rect,
    pub rotation: f64,
    pub origin: Option<Arc<Shape>>,
}

// ── Interactions ─────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CreateTool {
    Geo,
    Frame,
    Text,
}

#[derive(Clone, Debug)]
enum Interaction {
    Pan {
        pointer: u64,
        start: Point,
        camera: Camera,
    },
    Pinch {
        distance: f64,
        middle: Point,
        camera: Camera,
    },
    Draw {
        pointer: u64,
        id: String,
        points: Vec<f64>,
        pen: bool,
    },
    Erase {
        pointer: u64,
        last: Point,
    },
    Laser {
        pointer: u64,
    },
    Create {
        pointer: u64,
        id: String,
        tool: CreateTool,
        origin: Point,
        moved: bool,
    },
    Arrow {
        pointer: u64,
        id: String,
        origin: Point,
        moved: bool,
        start: Option<Binding>,
    },
    Line {
        pointer: u64,
        id: String,
        origin: Point,
        moved: bool,
    },
    /// `spot` is a link or task checkbox in the pressed shape's text, acted on if the press
    /// ends without a drag.
    Press {
        pointer: u64,
        origin: Point,
        screen: Point,
        target: Option<String>,
        toggle: Option<Vec<String>>,
        duplicate: bool,
        spot: Option<(String, TextSpot)>,
    },
    Translate {
        pointer: u64,
        origin: Point,
        initial: Vec<Arc<Shape>>,
        bounds: Rect,
        targets: Vec<Rect>,
    },
    Resize {
        pointer: u64,
        handle: Corner,
        initial: Vec<Arc<Shape>>,
        from: Rect,
        single: Option<Arc<Shape>>,
    },
    Rotate {
        pointer: u64,
        pivot: Point,
        start: f64,
        initial: Vec<Arc<Shape>>,
    },
    Handle {
        pointer: u64,
        handle: Handle,
        initial: Arc<Shape>,
    },
    Brush {
        pointer: u64,
        origin: Point,
        base: Vec<String>,
    },
}

impl Interaction {
    fn pointer(&self) -> Option<u64> {
        match self {
            Interaction::Pinch { .. } => None,
            Interaction::Pan { pointer, .. }
            | Interaction::Draw { pointer, .. }
            | Interaction::Erase { pointer, .. }
            | Interaction::Laser { pointer }
            | Interaction::Create { pointer, .. }
            | Interaction::Arrow { pointer, .. }
            | Interaction::Line { pointer, .. }
            | Interaction::Press { pointer, .. }
            | Interaction::Translate { pointer, .. }
            | Interaction::Resize { pointer, .. }
            | Interaction::Rotate { pointer, .. }
            | Interaction::Handle { pointer, .. }
            | Interaction::Brush { pointer, .. } => Some(*pointer),
        }
    }
}

// ── Helpers ──────────────────────────────────────────────────────────

fn corner_point(b: Rect, corner: Corner) -> Point {
    Point::new(
        b.x + if corner.west() {
            0.0
        } else if corner.east() {
            b.w
        } else {
            b.w / 2.0
        },
        b.y + if corner.north() {
            0.0
        } else if corner.south() {
            b.h
        } else {
            b.h / 2.0
        },
    )
}

/// `uniformOnly`: shapes that only scale uniformly.
fn uniform_only(shape: &Shape) -> bool {
    matches!(shape.kind, ShapeKind::Image { .. } | ShapeKind::Note { .. } | ShapeKind::Text { .. })
}

/// `roundShape`: positions, sizes and points rounded to hundredths.
fn round_shape(mut shape: Shape) -> Shape {
    (shape.x, shape.y) = (round(shape.x), round(shape.y));
    match &mut shape.kind {
        ShapeKind::Draw { points, .. } | ShapeKind::Highlight { points, .. } | ShapeKind::Line { points, .. } => {
            points.iter_mut().for_each(|p| *p = round(*p))
        }
        ShapeKind::Geo { w, h, .. } | ShapeKind::Frame { w, h, .. } | ShapeKind::Image { w, h, .. } => (*w, *h) = (round(*w), round(*h)),
        ShapeKind::Text { w, h, scale, .. } | ShapeKind::Note { w, h, scale, .. } => {
            (*w, *h, *scale) = (round(*w), round(*h), round(*scale))
        }
        ShapeKind::Arrow { dx, dy, bend, .. } => (*dx, *dy, *bend) = (round(*dx), round(*dy), round(*bend)),
    }
    shape
}

/// `rotatedCursor`: the resize cursor for a corner of a frame rotated by `rotation`.
fn rotated_cursor(corner: Corner, rotation: f64) -> Cursor {
    let base = match corner {
        Corner::E => 0.0,
        Corner::Se => 45.0,
        Corner::S => 90.0,
        Corner::Sw => 135.0,
        Corner::W => 180.0,
        Corner::Nw => 225.0,
        Corner::N => 270.0,
        Corner::Ne => 315.0,
    };
    let angle = ((base + rotation * 180.0 / PI) % 180.0 + 180.0) % 180.0;
    if !(22.5..157.5).contains(&angle) {
        Cursor::ResizeEw
    } else if angle < 67.5 {
        Cursor::ResizeNwse
    } else if angle < 112.5 {
        Cursor::ResizeNs
    } else {
        Cursor::ResizeNesw
    }
}

/// `normalize`: re-lays out text-bearing shapes after text, font, size or width changes.
fn normalize(shape: Shape) -> Shape {
    fit_shape(&shape).unwrap_or(shape)
}

/// Whether an arrow has an end bound to a shape `bound` accepts.
fn binds_to(shape: &Shape, bound: impl Fn(&str) -> bool) -> bool {
    match &shape.kind {
        ShapeKind::Arrow { start, end, .. } => start.as_ref().is_some_and(|b| bound(&b.id)) || end.as_ref().is_some_and(|b| bound(&b.id)),
        _ => false,
    }
}

/// Sets a shape's editable text field (`{ ...shape, [field]: value }`).
fn with_text(shape: &Shape, value: &str) -> Shape {
    let mut next = shape.clone();
    match &mut next.kind {
        ShapeKind::Text { text, .. } | ShapeKind::Note { text, .. } => *text = value.into(),
        ShapeKind::Geo { label, .. } | ShapeKind::Arrow { label, .. } => *label = value.into(),
        ShapeKind::Frame { name, .. } => *name = value.into(),
        _ => {}
    }
    next
}

// ── The editor ───────────────────────────────────────────────────────

pub struct Editor {
    store: DrawingStore,
    camera: Camera,
    /// The selection in the order it was made (a JavaScript `Set`), and as a set.
    selection: Vec<String>,
    selected: HashSet<String>,
    page: String,
    tool: Tool,
    style: ShapeStyle,
    readonly: bool,
    editing: Option<String>,
    focused_group: Option<String>,
    tool_lock: bool,
    grid: bool,
    always_snap: bool,
    pen_mode: bool,
    interaction: Option<Interaction>,
    /// Pointers down, in the order they went down.
    pointers: Vec<(u64, Point)>,
    edge_input: Option<PointerInput>,
    hover: Option<String>,
    hint: Option<String>,
    /// Where a double-click started editing, in viewport coordinates, for the text field's caret.
    editing_point: Option<Point>,
    /// The last select press (time, x, y), so the second press of a double-click never opens a link.
    last_press: Option<(f64, f64, f64)>,
    brush: Option<Rect>,
    guides: Vec<Guide>,
    erasing: HashSet<String>,
    laser: Vec<(Point, f64)>,
    active: HashSet<String>,
    space_down: bool,
    /// The offset the current translate applies to its shapes.
    translated: (f64, f64),
    width: f64,
    height: f64,
    ui: EditorUi,
    ui_version: u64,
    fitted: bool,
    clipboard: String,
    menu: Option<Point>,
    cursor: Cursor,
    requests: Vec<Request>,
    paints: PaintCache,
    /// `page_shapes` and their visual bounds, for the store version and page they were built for.
    page_cache: RefCell<Option<PageCache>>,
}

/// Page shapes in paint order and their visual bounds.
type PageView = (Arc<Vec<Arc<Shape>>>, Arc<Vec<Rect>>);

struct PageCache {
    version: u64,
    page: String,
    shapes: Arc<Vec<Arc<Shape>>>,
    bounds: Arc<Vec<Rect>>,
}

impl Default for Editor {
    fn default() -> Self {
        Self::new()
    }
}

impl Editor {
    pub fn new() -> Self {
        let mut store = DrawingStore::new();
        store.load([], [PageRecord::default_page()]);
        store.take_changes();
        let mut editor = Self {
            store,
            camera: Camera::default(),
            selection: Vec::new(),
            selected: HashSet::new(),
            page: DEFAULT_PAGE.0.into(),
            tool: Tool::Select,
            style: DEFAULT_STYLE,
            readonly: false,
            editing: None,
            focused_group: None,
            tool_lock: false,
            grid: false,
            always_snap: false,
            pen_mode: false,
            interaction: None,
            pointers: Vec::new(),
            edge_input: None,
            hover: None,
            hint: None,
            editing_point: None,
            last_press: None,
            brush: None,
            guides: Vec::new(),
            erasing: HashSet::new(),
            laser: Vec::new(),
            active: HashSet::new(),
            space_down: false,
            translated: (0.0, 0.0),
            width: 0.0,
            height: 0.0,
            ui: EditorUi {
                tool: Tool::Select,
                style: DEFAULT_STYLE,
                selection: Vec::new(),
                zoom: 1.0,
                can_undo: false,
                can_redo: false,
                editing: None,
                readonly: false,
                empty: true,
                page: DEFAULT_PAGE.0.into(),
                pages: Vec::new(),
                tool_lock: false,
                grid: false,
                snap: false,
                focused_group: None,
                menu: None,
                styles: BTreeSet::new(),
                selection_types: BTreeSet::new(),
                locked: false,
                grouped: false,
            },
            ui_version: 0,
            fitted: false,
            clipboard: String::new(),
            menu: None,
            cursor: Cursor::Default,
            requests: Vec::new(),
            paints: PaintCache::new(),
            page_cache: RefCell::new(None),
        };
        editor.ui = editor.snapshot();
        editor
    }

    /// Replaces the document (not undoable): the page and selection are clamped to what exists,
    /// and text is laid out again for the fonts here (`store.load` plus the load listener).
    /// Load before the first [`Self::set_viewport`], which fits the drawing in view. Unlike the
    /// TypeScript, an interaction in progress is cancelled and the refit runs at once.
    pub fn load(&mut self, shapes: Vec<Shape>, pages: Vec<PageRecord>) {
        self.cancel_interaction();
        self.store.load(shapes, pages);
        if self.store.page(&self.page).is_none() {
            self.page = self.first_page();
        }
        let selection: Vec<String> = self.selection.iter().filter(|id| self.store.get(id).is_some()).cloned().collect();
        self.set_selection(selection);
        if self.editing.as_ref().is_some_and(|id| self.store.get(id).is_none()) {
            self.editing = None;
            self.requests.push(Request::EditingFinished);
        }
        self.refit();
        self.publish();
    }

    // ── Accessors ────────────────────────────────────────────────────

    pub fn store(&self) -> &DrawingStore {
        &self.store
    }
    /// Store changes since the last call (ids and whether they were edits or loads).
    pub fn take_changes(&mut self) -> Vec<Change> {
        self.store.take_changes()
    }
    /// Bumps on any store change. Page switches show in [`EditorUi::page`].
    pub fn version(&self) -> u64 {
        self.store.version()
    }
    pub fn ui(&self) -> &EditorUi {
        &self.ui
    }
    pub fn ui_version(&self) -> u64 {
        self.ui_version
    }
    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
    pub fn tool(&self) -> Tool {
        self.tool
    }
    pub fn readonly(&self) -> bool {
        self.readonly
    }
    pub fn style(&self) -> ShapeStyle {
        self.style
    }
    pub fn selection(&self) -> &[String] {
        &self.selection
    }
    pub fn editing(&self) -> Option<&str> {
        self.editing.as_deref()
    }
    pub fn page(&self) -> &str {
        &self.page
    }
    pub fn pages(&self) -> &[PageRecord] {
        self.store.pages()
    }
    pub fn menu(&self) -> Option<Point> {
        self.menu
    }
    pub fn cursor(&self) -> Cursor {
        self.cursor
    }
    /// Whether a gesture is in progress (`interacting`).
    pub fn interacting(&self) -> bool {
        self.interaction.is_some()
    }

    // ── Panel state (`snapshot`, `publish`) ──────────────────────────

    fn snapshot(&self) -> EditorUi {
        let selected = self.selected_shapes();
        let selection_types: BTreeSet<&'static str> = selected.iter().map(|shape| shape.type_name()).collect();
        let mut styles = BTreeSet::new();
        if !selected.is_empty() {
            for kind in &selection_types {
                styles.extend(style_keys(kind).iter().copied());
            }
            // Type-specific controls appear only when every selected shape uses them.
            for key in [StyleKey::Geo, StyleKey::StartHead, StyleKey::EndHead, StyleKey::Spline, StyleKey::VerticalAlign] {
                if !selected.iter().all(|shape| style_keys(shape.type_name()).contains(&key)) {
                    styles.remove(&key);
                }
            }
        } else if let Some(kind) = self.tool.shape_type() {
            styles.extend(style_keys(kind).iter().copied());
        }
        let first = self.first_page();
        EditorUi {
            tool: self.tool,
            style: self.selection_style(&selected),
            selection: self.selection.clone(),
            zoom: self.camera.z,
            can_undo: self.store.can_undo(),
            can_redo: self.store.can_redo(),
            editing: self.editing.clone(),
            readonly: self.readonly,
            // Not `page_shapes()`: that rebuilds after every change, and this runs on every pointer move.
            empty: !self.store.iter().any(|shape| self.on_page(shape, &self.page, &first)),
            page: self.page.clone(),
            pages: self.store.pages().to_vec(),
            tool_lock: self.tool_lock,
            grid: self.grid,
            snap: self.always_snap,
            focused_group: self.focused_group.clone(),
            menu: self.menu,
            styles,
            selection_types,
            locked: selected.iter().any(|shape| shape.locked),
            grouped: selected.iter().any(|shape| !shape.groups.is_empty()),
        }
    }
    fn publish(&mut self) {
        let next = self.snapshot();
        if next != self.ui {
            self.ui = next;
            self.ui_version += 1;
        }
    }
    /// `selectionStyle`: the current style with the first selected shape's values.
    fn selection_style(&self, selected: &[Arc<Shape>]) -> ShapeStyle {
        let Some(first) = selected.first() else { return self.style };
        let mut style =
            ShapeStyle { color: first.color, size: first.size, fill: first.fill, dash: first.dash, opacity: first.opacity, ..self.style };
        match &first.kind {
            ShapeKind::Geo { geo, font, align, vertical_align, .. } => {
                (style.geo, style.font, style.align, style.vertical_align) = (*geo, *font, *align, *vertical_align)
            }
            ShapeKind::Arrow { font, start_head, end_head, .. } => {
                (style.font, style.start_head, style.end_head) = (*font, *start_head, *end_head)
            }
            ShapeKind::Line { spline, .. } => style.spline = *spline,
            ShapeKind::Text { font, align, .. } => (style.font, style.align) = (*font, *align),
            ShapeKind::Note { font, align, vertical_align, .. } => {
                (style.font, style.align, style.vertical_align) = (*font, *align, *vertical_align)
            }
            _ => {}
        }
        style
    }

    // ── Document queries ─────────────────────────────────────────────

    fn first_page(&self) -> String {
        self.store.pages().first().map_or_else(|| DEFAULT_PAGE.0.to_owned(), |page| page.id.clone())
    }
    fn on_page(&self, shape: &Shape, page: &str, first: &str) -> bool {
        shape.page.as_deref().unwrap_or(first) == page
    }
    /// `pageOf`.
    pub fn page_of(&self, shape: &Shape) -> String {
        shape.page.clone().unwrap_or_else(|| self.first_page())
    }
    /// Shapes on the current page in paint order: a frame's children follow it. Cached until
    /// the next change.
    pub fn page_shapes(&self) -> Arc<Vec<Arc<Shape>>> {
        self.page_cache().0
    }
    /// [`Self::page_shapes`] with their visual bounds, so hit tests over every shape on the page
    /// scan a flat list of boxes before testing outlines.
    fn page_cache(&self) -> PageView {
        let version = self.store.version();
        if let Some(cache) = &*self.page_cache.borrow()
            && cache.version == version
            && cache.page == self.page
        {
            return (cache.shapes.clone(), cache.bounds.clone());
        }
        let first = self.first_page();
        let all: Vec<Arc<Shape>> = self.store.shapes().iter().filter(|shape| self.on_page(shape, &self.page, &first)).cloned().collect();
        let frames: HashSet<&str> =
            all.iter().filter(|shape| matches!(shape.kind, ShapeKind::Frame { .. })).map(|shape| shape.id.as_str()).collect();
        let shapes = if frames.is_empty() {
            all
        } else {
            let mut children: HashMap<&str, Vec<&Arc<Shape>>> = HashMap::new();
            for shape in &all {
                if let Some(frame) = shape.frame.as_deref().filter(|frame| frames.contains(frame)) {
                    children.entry(frame).or_default().push(shape);
                }
            }
            let mut out = Vec::with_capacity(all.len());
            for shape in &all {
                if shape.frame.as_deref().is_some_and(|frame| frames.contains(frame)) {
                    continue;
                }
                out.push(shape.clone());
                if let Some(inside) = children.get(shape.id.as_str()) {
                    out.extend(inside.iter().map(|child| (*child).clone()));
                }
            }
            out
        };
        let bounds = Arc::new(shapes.iter().map(|shape| visual_bounds(shape)).collect::<Vec<_>>());
        let shapes = Arc::new(shapes);
        *self.page_cache.borrow_mut() =
            Some(PageCache { version, page: self.page.clone(), shapes: shapes.clone(), bounds: bounds.clone() });
        (shapes, bounds)
    }
    /// Page shapes whose visual bounds, grown by `pad`, contain `point`, topmost first.
    fn near(&self, point: Point, pad: f64) -> Vec<Arc<Shape>> {
        let (shapes, bounds) = self.page_cache();
        shapes
            .iter()
            .zip(bounds.iter())
            .rev()
            .filter(|(_, b)| expand(**b, pad).contains_point(point))
            .map(|(shape, _)| shape.clone())
            .collect()
    }
    /// The selected shapes in z-order.
    fn selected_shapes(&self) -> Vec<Arc<Shape>> {
        let mut out: Vec<Arc<Shape>> = self.selection.iter().filter_map(|id| self.store.get_arc(id).cloned()).collect();
        out.sort_by(|a, b| by_index(a, b));
        out
    }
    /// `selectableId`: the group (or shape) a click selects, honoring the group the user has entered.
    fn selectable_id(&self, shape: &Shape) -> String {
        let groups = &shape.groups;
        if groups.is_empty() {
            return shape.id.clone();
        }
        let inside = self.focused_group.as_ref().and_then(|focused| groups.iter().position(|g| g == focused));
        match inside {
            Some(0) => shape.id.clone(),
            Some(at) => groups[at - 1].clone(),
            None => groups[groups.len() - 1].clone(),
        }
    }
    /// The shape itself, or a group's members.
    fn members(&self, id: &str) -> Vec<String> {
        if self.store.get(id).is_some() {
            return vec![id.to_owned()];
        }
        self.store.iter().filter(|shape| shape.groups.iter().any(|g| g == id)).map(|shape| shape.id.clone()).collect()
    }
    fn all_selected(&self, ids: &[String]) -> bool {
        ids.iter().all(|id| self.selected.contains(id))
    }
    fn hit_at(&self, point: Point, tolerance: f64) -> Option<Arc<Shape>> {
        let near = self.near(point, tolerance);
        if let Some(hit) = near.iter().find(|shape| !shape.locked && hit_shape(shape, point, tolerance)) {
            return Some(hit.clone());
        }
        // Hollow shapes are grabbable from inside once selected, as in tldraw.
        near.into_iter().find(|shape| self.selected.contains(&shape.id) && inside_shape(shape, point))
    }

    // ── Viewport and camera ──────────────────────────────────────────

    /// Sizes the viewport; the first size fits the drawing (without zooming in), later ones
    /// keep the center.
    /// The viewport's size, as last set.
    pub fn view_size(&self) -> (f64, f64) {
        (self.width, self.height)
    }

    pub fn set_viewport(&mut self, width: f64, height: f64) {
        let (previous_width, previous_height) = (self.width, self.height);
        (self.width, self.height) = (width, height);
        if !self.fitted {
            self.fitted = true;
            self.zoom_to_fit(false);
        } else if previous_width != 0.0 {
            self.camera = self.camera.resized(previous_width, previous_height, width, height);
        }
        self.publish();
    }
    /// Fonts changed metrics: lay text out again (not an edit).
    pub fn fonts_loaded(&mut self) {
        self.refit();
        self.paints.clear();
        self.publish();
    }
    /// Sizes text to its current layout. Not an edit, so it neither undoes nor saves by itself.
    fn refit(&mut self) {
        let changed: Vec<Shape> = self.store.iter().filter_map(fit_shape).collect();
        if changed.is_empty() {
            return;
        }
        let ids: HashSet<String> = changed.iter().map(|shape| shape.id.clone()).collect();
        self.store.refit(changed);
        let arrows = self.bound_arrows(&ids);
        self.store.refit(arrows);
    }
    pub fn camera(&self) -> Camera {
        self.camera
    }
    pub fn set_camera(&mut self, camera: Camera) {
        self.camera = camera.clamped();
        self.publish();
    }
    pub fn screen_to_page(&self, point: Point) -> Point {
        self.camera.screen_to_page(point)
    }
    pub fn page_to_screen(&self, point: Point) -> Point {
        self.camera.page_to_screen(point)
    }
    /// The page area the viewport shows.
    pub fn view(&self) -> Rect {
        self.camera.view(self.width, self.height)
    }
    fn middle(&self) -> Point {
        Point::new(self.width / 2.0, self.height / 2.0)
    }
    /// Zooms to `z` keeping the page point under `screen` (default: the viewport's center) in place.
    pub fn zoom_at(&mut self, z: f64, screen: Option<Point>) {
        let camera = self.camera.zoom_at(z, screen.unwrap_or_else(|| self.middle()));
        self.set_camera(camera);
    }
    pub fn zoom_by(&mut self, factor: f64) {
        self.zoom_at(self.camera.z * factor, None);
    }
    fn fit(&mut self, bounds: Option<Rect>, max_z: f64) {
        if self.width == 0.0 || self.width.is_nan() {
            return;
        }
        let camera = self.camera.fit(bounds, self.width, self.height, max_z);
        self.set_camera(camera);
    }
    pub fn zoom_to_fit(&mut self, allow_zoom_in: bool) {
        let bounds = union(self.page_shapes().iter().map(|shape| visual_bounds(shape)));
        self.fit(bounds, if allow_zoom_in { 2.0 } else { 1.0 });
    }
    pub fn zoom_to_selection(&mut self) {
        match union(self.selected_shapes().iter().map(|shape| visual_bounds(shape))) {
            Some(bounds) => self.fit(Some(bounds), 2.0),
            None => self.zoom_to_fit(true),
        }
    }
    pub fn reset_zoom(&mut self) {
        self.zoom_at(1.0, None);
    }
    /// A wheel or trackpad scroll (see [`Camera::wheel`]); `zoom` for ⌘/Ctrl or a pinch.
    pub fn wheel(&mut self, dx: f64, dy: f64, at: Point, zoom: bool, shift: bool) {
        let camera = self.camera.wheel(dx, dy, at, zoom, shift);
        self.set_camera(camera);
    }

    // ── Writes: every shape change funnels through here ──────────────

    /// `commit`: writes shapes, then re-resolves arrows bound to anything that changed.
    fn commit(&mut self, shapes: Vec<Shape>) {
        if shapes.is_empty() {
            return;
        }
        let ids: HashSet<String> = shapes.iter().map(|shape| shape.id.clone()).collect();
        self.store.put(shapes);
        let resolved = self.bound_arrows(&ids);
        if !resolved.is_empty() {
            self.store.put(resolved);
        }
    }
    /// Arrows bound to changed shapes, re-resolved (only those that moved).
    fn bound_arrows(&self, changed: &HashSet<String>) -> Vec<Shape> {
        self.store
            .iter()
            .filter(|shape| !changed.contains(&shape.id) && binds_to(shape, |id| changed.contains(id)))
            .filter_map(|arrow| resolve_arrow(arrow, |id| self.store.get(id)))
            .collect()
    }
    /// `remove`: frames take their contents with them; arrows let go of deleted shapes.
    fn remove(&mut self, ids: impl IntoIterator<Item = String>) {
        let mut removed: HashSet<String> = ids.into_iter().collect();
        for shape in self.store.iter() {
            if shape.frame.as_ref().is_some_and(|frame| removed.contains(frame)) {
                removed.insert(shape.id.clone());
            }
        }
        self.store.remove(removed.iter());
        let released: Vec<Shape> = self
            .store
            .iter()
            .filter(|shape| binds_to(shape, |id| removed.contains(id)))
            .map(|arrow| {
                let mut next = arrow.clone();
                if let ShapeKind::Arrow { start, end, .. } = &mut next.kind {
                    if start.as_ref().is_some_and(|b| removed.contains(&b.id)) {
                        *start = None;
                    }
                    if end.as_ref().is_some_and(|b| removed.contains(&b.id)) {
                        *end = None;
                    }
                }
                next
            })
            .collect();
        self.store.put(released);
    }
    fn top_index(&self) -> String {
        generate_key_between(self.store.shapes().last().map(|shape| shape.index.as_str()), None).unwrap_or_else(|_| "a0".into())
    }
    /// `base`: a new shape at `page` with the current style, on the current page.
    fn base(&self, page: Point, kind: ShapeKind) -> Shape {
        let ShapeStyle { color, size, fill, dash, opacity, .. } = self.style;
        Shape {
            id: new_shape_id("s"),
            index: self.top_index(),
            x: round(page.x),
            y: round(page.y),
            rotation: 0.0,
            opacity,
            color,
            size,
            fill,
            dash,
            locked: false,
            groups: Vec::new(),
            frame: None,
            page: (self.page != self.first_page()).then(|| self.page.clone()),
            link: None,
            kind,
        }
    }

    // ── Tools, styles and commands ───────────────────────────────────

    pub fn set_tool(&mut self, tool: Tool, geo: Option<GeoKind>) {
        if self.readonly && !matches!(tool, Tool::Select | Tool::Hand | Tool::Laser) {
            return;
        }
        self.cancel_interaction();
        self.finish_editing();
        self.tool = tool;
        if let Some(geo) = geo {
            self.style.geo = geo;
        }
        if tool != Tool::Select {
            self.select(Vec::<String>::new());
        }
        self.hover = None;
        self.update_cursor();
        self.publish();
    }
    /// View only keeps the chosen tool for when editing resumes; pointers only pan.
    pub fn set_readonly(&mut self, readonly: bool) {
        if readonly == self.readonly {
            return;
        }
        self.readonly = readonly;
        if readonly {
            self.cancel_interaction();
            self.finish_editing();
            self.hover = None;
            if self.menu.take().is_some() {
                self.requests.push(Request::MenuClosed);
            }
        }
        self.update_cursor();
        self.publish();
    }
    /// Sets styles for new shapes and applies them to the selection as one undo step.
    pub fn set_style(&mut self, patch: StylePatch) {
        patch.apply(&mut self.style);
        let selected = self.selected_shapes();
        if !selected.is_empty() && !self.readonly {
            let keys = patch.keys();
            let style = self.style;
            let next = selected
                .iter()
                .map(|shape| {
                    let mut next = (**shape).clone();
                    for &key in &keys {
                        if style_keys(shape.type_name()).contains(&key) {
                            set_style(&mut next, key, &style);
                        }
                    }
                    normalize(next)
                })
                .collect();
            self.store.begin();
            self.commit(next);
            self.store.end();
        }
        self.publish();
    }
    pub fn toggle(&mut self, option: Toggle) {
        match option {
            Toggle::ToolLock => self.tool_lock = !self.tool_lock,
            Toggle::Grid => self.grid = !self.grid,
            Toggle::Snap => self.always_snap = !self.always_snap,
        }
        self.publish();
    }
    fn set_selection(&mut self, ids: Vec<String>) {
        self.selected = ids.iter().cloned().collect();
        self.selection = ids;
    }
    /// Selects existing shapes (unknown ids are dropped).
    pub fn select<S: AsRef<str>>(&mut self, ids: impl IntoIterator<Item = S>) {
        let mut seen = HashSet::new();
        let next: Vec<String> = ids
            .into_iter()
            .filter(|id| self.store.get(id.as_ref()).is_some())
            .map(|id| id.as_ref().to_owned())
            .filter(|id| seen.insert(id.clone()))
            .collect();
        if next.len() == self.selected.len() && next.iter().all(|id| self.selected.contains(id)) {
            return;
        }
        self.set_selection(next);
        self.publish();
    }
    pub fn select_all(&mut self) {
        if self.tool != Tool::Select {
            self.set_tool(Tool::Select, None);
        }
        let ids: Vec<String> = self.page_shapes().iter().filter(|shape| !shape.locked).map(|shape| shape.id.clone()).collect();
        self.select(ids);
    }
    pub fn delete_selection(&mut self) {
        if self.readonly || self.selection.is_empty() {
            return;
        }
        let ids: Vec<String> = self.selected_shapes().iter().filter(|shape| !shape.locked).map(|shape| shape.id.clone()).collect();
        self.store.begin();
        self.remove(ids);
        self.store.end();
        self.select(Vec::<String>::new());
        self.publish();
    }
    pub fn undo(&mut self) {
        self.step(false);
    }
    pub fn redo(&mut self) {
        self.step(true);
    }
    fn step(&mut self, forward: bool) {
        if self.readonly {
            return;
        }
        self.cancel_interaction();
        self.finish_editing();
        if forward {
            self.store.redo();
        } else {
            self.store.undo();
        }
        let selection = self.selection.clone();
        self.set_selection(Vec::new());
        self.select(selection);
        self.publish();
    }
    /// Adds copies with fresh identities above everything else, remapping groups, frames and
    /// bindings within the copied set; returns the copies.
    pub fn insert_shapes(&mut self, shapes: &[Shape], offset: Point, select: bool) -> Vec<Shape> {
        if self.readonly || shapes.is_empty() {
            return Vec::new();
        }
        let Ok(keys) = generate_n_keys_between(self.store.shapes().last().map(|shape| shape.index.as_str()), None, shapes.len()) else {
            return Vec::new();
        };
        let ids: HashMap<&str, String> = shapes.iter().map(|shape| (shape.id.as_str(), new_shape_id("s"))).collect();
        let mut groups: HashMap<String, String> = HashMap::new();
        let page = (self.page != self.first_page()).then(|| self.page.clone());
        let copies: Vec<Shape> = shapes
            .iter()
            .zip(keys)
            .map(|(shape, index)| {
                let mut copy =
                    Shape { id: ids[shape.id.as_str()].clone(), index, page: page.clone(), ..move_shape(shape, offset.x, offset.y) };
                copy.groups =
                    copy.groups.iter().map(|group| groups.entry(group.clone()).or_insert_with(|| new_shape_id("g")).clone()).collect();
                copy.frame = copy.frame.as_deref().and_then(|frame| ids.get(frame).cloned());
                if let ShapeKind::Arrow { start, end, .. } = &mut copy.kind {
                    for binding in [start, end] {
                        *binding = binding.take().and_then(|b| ids.get(b.id.as_str()).map(|id| Binding { id: id.clone(), ..b }));
                    }
                }
                copy
            })
            .collect();
        self.store.begin();
        self.commit(copies.clone());
        self.store.end();
        if select {
            if self.tool != Tool::Select {
                self.set_tool(Tool::Select, None);
            }
            self.select(copies.iter().map(|shape| shape.id.clone()).collect::<Vec<_>>());
        }
        self.publish();
        copies
    }
    /// `withContents`: the shapes plus the contents of frames among them, in z-order.
    fn with_contents(&self, shapes: &[Arc<Shape>]) -> Vec<Arc<Shape>> {
        let ids: HashSet<&str> = shapes.iter().map(|shape| shape.id.as_str()).collect();
        self.store
            .shapes()
            .iter()
            .filter(|shape| ids.contains(shape.id.as_str()) || shape.frame.as_deref().is_some_and(|frame| ids.contains(frame)))
            .cloned()
            .collect()
    }
    pub fn duplicate_selection(&mut self) {
        let shapes: Vec<Shape> = self.with_contents(&self.selected_shapes()).iter().map(|shape| (**shape).clone()).collect();
        self.insert_shapes(&shapes, Point::new(16.0, 16.0), true);
    }
    /// Reorders the selection one step (past the next overlapping shape) or to the front/back.
    pub fn reorder_selection(&mut self, direction: Reorder) {
        let selected = self.selected_shapes();
        if self.readonly || selected.is_empty() {
            return;
        }
        let others: Vec<Arc<Shape>> = self.store.shapes().iter().filter(|shape| !self.selected.contains(&shape.id)).cloned().collect();
        let index = |shape: Option<&Arc<Shape>>| shape.map(|shape| shape.index.clone());
        let keys = match direction {
            Reorder::Front => generate_n_keys_between(others.last().map(|s| s.index.as_str()), None, selected.len()),
            Reorder::Back => generate_n_keys_between(None, others.first().map(|s| s.index.as_str()), selected.len()),
            Reorder::Forward | Reorder::Backward => {
                let b = union(selected.iter().map(|shape| visual_bounds(shape))).expect("a selection");
                let first = self.first_page();
                let overlapping: Vec<&Arc<Shape>> =
                    others.iter().filter(|shape| self.on_page(shape, &self.page, &first) && overlaps(visual_bounds(shape), b)).collect();
                if direction == Reorder::Forward {
                    let top = &selected[selected.len() - 1].index;
                    let Some(next) = overlapping.iter().find(|shape| shape.index > *top) else { return };
                    let after = index(others.iter().find(|shape| shape.index > next.index));
                    generate_n_keys_between(Some(&next.index), after.as_deref(), selected.len())
                } else {
                    let bottom = &selected[0].index;
                    let Some(previous) = overlapping.iter().rev().find(|shape| shape.index < *bottom) else { return };
                    let before = index(others.iter().rev().find(|shape| shape.index < previous.index));
                    generate_n_keys_between(before.as_deref(), Some(&previous.index), selected.len())
                }
            }
        };
        let Ok(keys) = keys else { return };
        self.store.begin();
        self.store.put(selected.iter().zip(keys).map(|(shape, index)| Shape { index, ..(**shape).clone() }));
        self.store.end();
        self.publish();
    }
    pub fn nudge(&mut self, dx: f64, dy: f64) {
        if self.readonly || self.selection.is_empty() {
            return;
        }
        let moved = self
            .with_contents(&self.selected_shapes())
            .iter()
            .filter(|shape| !shape.locked)
            .map(|shape| move_shape(shape, dx, dy))
            .collect();
        self.store.begin();
        self.commit(moved);
        self.store.end();
        self.publish();
    }
    pub fn group(&mut self) {
        let selected = self.selected_shapes();
        if self.readonly || selected.len() < 2 {
            return;
        }
        let id = new_shape_id("g");
        self.store.begin();
        self.store.put(selected.iter().map(|shape| {
            let mut next = (**shape).clone();
            next.groups.push(id.clone());
            next
        }));
        self.store.end();
        self.publish();
    }
    pub fn ungroup(&mut self) {
        let selected = self.selected_shapes();
        if self.readonly || selected.is_empty() {
            return;
        }
        self.store.begin();
        self.store.put(selected.iter().filter(|shape| !shape.groups.is_empty()).map(|shape| {
            let mut next = (**shape).clone();
            next.groups.pop();
            next
        }));
        self.store.end();
        self.focused_group = None;
        self.publish();
    }
    pub fn toggle_lock(&mut self) {
        let selected = self.selected_shapes();
        if self.readonly || selected.is_empty() {
            return;
        }
        let lock = !selected.iter().all(|shape| shape.locked);
        self.store.begin();
        self.store.put(selected.iter().map(|shape| Shape { locked: lock, ..(**shape).clone() }));
        self.store.end();
        if lock {
            self.select(Vec::<String>::new());
        }
        self.publish();
    }
    /// Sets or clears the selection's link from typed input (`Note`, `[[Note]]` or a URL).
    pub fn set_link(&mut self, input: Option<&str>) {
        let selected = self.selected_shapes();
        let link = input.and_then(link_from_input);
        if self.readonly || selected.is_empty() {
            return;
        }
        self.store.begin();
        self.store.put(selected.iter().map(|shape| Shape { link: link.clone(), ..(**shape).clone() }));
        self.store.end();
        self.publish();
    }
    /// The link badge under a screen point, drawn just outside a linked shape's top-right corner.
    fn link_at(&self, screen: Point) -> Option<Arc<Shape>> {
        self.page_shapes()
            .iter()
            .rev()
            .find(|shape| {
                shape.link.is_some() && {
                    let badge = self.link_badge(shape);
                    (screen.x - badge.x).abs() <= 11.0 && (screen.y - badge.y).abs() <= 11.0
                }
            })
            .cloned()
    }
    fn link_badge(&self, shape: &Shape) -> Point {
        let b = geometry_bounds(shape);
        let corner = self.page_to_screen(Point::new(b.x + b.w, b.y));
        Point::new(corner.x + 14.0, corner.y + 2.0)
    }
    fn follow(&mut self, shape: &Shape, input: &PointerInput) {
        if let Some(link) = &shape.link {
            self.follow_target(link_target(link), input);
        }
    }
    fn follow_target(&mut self, target: String, input: &PointerInput) {
        let separate = input.modifier || input.button == 1;
        self.requests.push(Request::Follow {
            target,
            keep: separate,
            background: separate && !input.shift,
            side: input.shift && !separate,
        });
    }
    /// The link, tag or task checkbox under a page point in a shape's rendered text.
    fn spot_in(&self, shape: &Arc<Shape>, page: Point) -> Option<TextSpot> {
        if text_field(shape).is_none() || matches!(shape.kind, ShapeKind::Frame { .. }) {
            return None;
        }
        let local = to_local(shape, page);
        let paint = self.paints.get(shape, &DARK_PALETTE);
        paint.ops.iter().find_map(|op| match op {
            PaintOp::Text { spots, .. } => {
                spots.iter().find(|s| local.x >= s.x && local.x <= s.x + s.w && local.y >= s.y && local.y <= s.y + s.h).cloned()
            }
            _ => None,
        })
    }
    /// `spotAt`: the link, tag or task checkbox at a page point in a shape's text.
    pub fn spot_at(&self, id: &str, page: Point) -> Option<TextSpot> {
        self.store.get_arc(id).and_then(|shape| self.spot_in(shape, page))
    }
    /// Every link, tag and checkbox spot in a shape's text, in its local frame.
    pub fn text_spots(&self, id: &str) -> Vec<TextSpot> {
        let Some(shape) = self.store.get_arc(id) else { return Vec::new() };
        self.paints
            .get(shape, &DARK_PALETTE)
            .ops
            .iter()
            .flat_map(|op| if let PaintOp::Text { spots, .. } = op { spots.clone() } else { Vec::new() })
            .collect()
    }
    /// Ticks or clears the task checkbox whose `[` is at byte `at` of a shape's text, as one undo step.
    pub fn toggle_task(&mut self, id: &str, at: usize) {
        let Some(shape) = self.store.get(id) else { return };
        let field = text_field(shape);
        if field.is_none() || field == Some("name") || self.readonly || shape.locked {
            return;
        }
        let value = shape_text(shape);
        let next = toggle_task(value, at);
        if next != value {
            let shape = normalize(with_text(shape, &next));
            self.store.begin();
            self.commit(vec![shape]);
            self.store.end();
        }
        self.publish();
    }
    pub fn unlock_all(&mut self) {
        let locked: Vec<Shape> =
            self.page_shapes().iter().filter(|shape| shape.locked).map(|shape| Shape { locked: false, ..(**shape).clone() }).collect();
        if !locked.is_empty() {
            self.store.begin();
            self.store.put(locked);
            self.store.end();
        }
        self.publish();
    }
    pub fn align(&mut self, edge: Align) {
        let selected: Vec<Arc<Shape>> = self.selected_shapes().into_iter().filter(|shape| !shape.locked).collect();
        if self.readonly || selected.len() < 2 {
            return;
        }
        let b = union(selected.iter().map(|shape| geometry_bounds(shape))).expect("a selection");
        let moves = selected
            .iter()
            .map(|shape| {
                let own = geometry_bounds(shape);
                let x = match edge {
                    Align::Left => b.x - own.x,
                    Align::Right => b.x + b.w - own.x - own.w,
                    Align::CenterX => b.x + b.w / 2.0 - own.x - own.w / 2.0,
                    _ => 0.0,
                };
                let y = match edge {
                    Align::Top => b.y - own.y,
                    Align::Bottom => b.y + b.h - own.y - own.h,
                    Align::CenterY => b.y + b.h / 2.0 - own.y - own.h / 2.0,
                    _ => 0.0,
                };
                (shape.id.clone(), Point::new(x, y))
            })
            .collect();
        self.move_by(&selected, moves);
    }
    pub fn distribute(&mut self, axis: Axis) {
        let mut sorted: Vec<Arc<Shape>> = self.selected_shapes().into_iter().filter(|shape| !shape.locked).collect();
        if self.readonly || sorted.len() < 3 {
            return;
        }
        let x = axis == Axis::X;
        let start = |b: Rect| if x { b.x } else { b.y };
        let size = |b: Rect| if x { b.w } else { b.h };
        sorted.sort_by(|a, b| start(geometry_bounds(a)).total_cmp(&start(geometry_bounds(b))));
        let (first, last) = (geometry_bounds(&sorted[0]), geometry_bounds(&sorted[sorted.len() - 1]));
        let span = start(last) + size(last) - start(first);
        let total: f64 = sorted.iter().map(|shape| size(geometry_bounds(shape))).sum();
        let gap = (span - total) / (sorted.len() - 1) as f64;
        let mut cursor = start(first);
        let mut moves = HashMap::new();
        for shape in &sorted {
            let b = geometry_bounds(shape);
            let delta = cursor - start(b);
            moves.insert(shape.id.clone(), if x { Point::new(delta, 0.0) } else { Point::new(0.0, delta) });
            cursor += size(b) + gap;
        }
        self.move_by(&sorted, moves);
    }
    /// Moves shapes (and their frame contents) by per-shape offsets as one step.
    fn move_by(&mut self, shapes: &[Arc<Shape>], moves: HashMap<String, Point>) {
        let moved = self
            .with_contents(shapes)
            .iter()
            .map(|shape| {
                let delta = moves.get(&shape.id).or_else(|| moves.get(shape.frame.as_deref().unwrap_or(""))).copied().unwrap_or_default();
                move_shape(shape, round(delta.x), round(delta.y))
            })
            .collect();
        self.store.begin();
        self.commit(moved);
        self.store.end();
        self.publish();
    }
    pub fn flip(&mut self, axis: Axis) {
        let selected: Vec<Arc<Shape>> = self.with_contents(&self.selected_shapes()).into_iter().filter(|shape| !shape.locked).collect();
        if self.readonly || selected.is_empty() {
            return;
        }
        let b = union(selected.iter().map(|shape| geometry_bounds(shape))).expect("a selection");
        let mirrored = if axis == Axis::X { Rect { x: b.x + b.w, w: -b.w, ..b } } else { Rect { y: b.y + b.h, h: -b.h, ..b } };
        let flipped = selected
            .iter()
            .map(|shape| {
                if shape.rotation == 0.0 || shape.rotation.is_nan() {
                    return normalize(round_shape(resize_shape(shape, b, mirrored, Some(1.0))));
                }
                // Rotated shapes mirror their angle as well as their position.
                let flipped = resize_shape(&Shape { rotation: 0.0, ..(**shape).clone() }, b, mirrored, Some(1.0));
                round_shape(Shape { rotation: round_angle(normalize_angle(-shape.rotation)), ..flipped })
            })
            .collect();
        self.store.begin();
        self.commit(flipped);
        self.store.end();
        self.publish();
    }
    /// Moves the selection (with frame contents) to another page.
    pub fn move_selection_to_page(&mut self, page: &str) {
        let selected = self.with_contents(&self.selected_shapes());
        if self.readonly || selected.is_empty() || self.store.page(page).is_none() {
            return;
        }
        let first = page == self.first_page();
        self.store.begin();
        self.store.put(selected.iter().map(|shape| Shape { page: (!first).then(|| page.to_owned()), ..(**shape).clone() }));
        self.store.end();
        self.select(Vec::<String>::new());
        self.publish();
    }

    // ── Pages ────────────────────────────────────────────────────────

    pub fn set_page(&mut self, id: &str) {
        if self.store.page(id).is_none() || id == self.page {
            return;
        }
        self.cancel_interaction();
        self.finish_editing();
        self.page = id.to_owned();
        self.select(Vec::<String>::new());
        self.focused_group = None;
        self.zoom_to_fit(false);
        self.publish();
    }
    pub fn add_page(&mut self) {
        if self.readonly {
            return;
        }
        let pages = self.store.pages();
        let names: HashSet<&str> = pages.iter().map(|page| page.name.as_str()).collect();
        let mut number = pages.len() + 1;
        while names.contains(format!("Page {number}").as_str()) {
            number += 1;
        }
        let Ok(index) = generate_key_between(pages.last().map(|page| page.index.as_str()), None) else { return };
        let page = PageRecord { id: new_shape_id("p"), index, name: format!("Page {number}") };
        let id = page.id.clone();
        self.store.begin();
        self.store.put_pages([page]);
        self.store.end();
        self.set_page(&id);
        self.publish();
    }
    pub fn rename_page(&mut self, id: &str, name: &str) {
        let trimmed = utf16_slice(js_trim(name), 200).into_owned();
        let Some(page) = self.store.page(id) else { return };
        if self.readonly || trimmed.is_empty() || trimmed == page.name {
            return;
        }
        let page = PageRecord { name: trimmed, ..page.clone() };
        self.store.begin();
        self.store.put_pages([page]);
        self.store.end();
        self.publish();
    }
    pub fn delete_page(&mut self, id: &str) {
        let pages = self.store.pages().to_vec();
        if self.readonly || pages.len() < 2 || self.store.page(id).is_none() {
            return;
        }
        let first = self.first_page();
        self.store.begin();
        let doomed: Vec<String> = self.store.iter().filter(|shape| self.on_page(shape, id, &first)).map(|shape| shape.id.clone()).collect();
        self.remove(doomed);
        // Shapes without a page belong to the first page; keep them there when it changes.
        if id == first {
            let next = pages.iter().find(|page| page.id != id).expect("two pages").id.clone();
            let moved: Vec<Shape> = self
                .store
                .iter()
                .filter(|shape| shape.page.as_deref() == Some(next.as_str()))
                .map(|shape| Shape { page: None, ..shape.clone() })
                .collect();
            self.store.put(moved);
        }
        self.store.remove([id]);
        self.store.end();
        if self.page == id {
            self.page = self.first_page();
            self.select(Vec::<String>::new());
            self.zoom_to_fit(false);
        }
        self.publish();
    }

    // ── Text editing (the app renders the field) ─────────────────────

    /// Editing is one undo step; `begun` continues the step that created the shape. `at` is a
    /// double-click's viewport point, for the caret.
    pub fn start_editing(&mut self, id: &str, begun: bool, at: Option<Point>) {
        let editable = self.store.get(id).is_some_and(|shape| text_field(shape).is_some() && !shape.locked);
        if !editable || self.readonly {
            if begun {
                self.store.end();
            }
            return;
        }
        self.cancel_interaction();
        if !begun {
            self.store.begin();
        }
        self.editing = Some(id.to_owned());
        self.editing_point = at;
        self.select([id]);
        self.requests.push(Request::EditingStarted(id.to_owned()));
        self.publish();
    }
    /// The double-click point that started the current edit, once.
    pub fn take_editing_point(&mut self) -> Option<Point> {
        self.editing_point.take()
    }
    pub fn update_text(&mut self, id: &str, value: &str) {
        if self.editing.as_deref() != Some(id) {
            return;
        }
        let Some(shape) = self.store.get(id).filter(|shape| text_field(shape).is_some()) else { return };
        let next = normalize(with_text(shape, value));
        self.commit(vec![next]);
        self.publish();
    }
    pub fn finish_editing(&mut self) {
        let Some(id) = self.editing.take() else { return };
        // Empty free text vanishes, as in tldraw; empty labels simply clear.
        if let Some(ShapeKind::Text { text, .. }) = self.store.get(&id).map(|shape| &shape.kind)
            && js_trim(text).is_empty()
        {
            self.remove([id]);
            self.select(Vec::<String>::new());
        }
        self.store.end();
        self.requests.push(Request::EditingFinished);
        self.publish();
    }
    /// Where the text field sits: the label box in the shape's rotated frame, in screen terms.
    pub fn editing_layout(&self, id: &str) -> Option<EditingLayout> {
        let shape = self.store.get_arc(id)?.clone();
        let text_box = match &shape.kind {
            ShapeKind::Arrow { label, .. } if label.is_empty() => label_box(&with_text(&shape, " ")).expect("a label"),
            _ => label_box(&shape).unwrap_or_else(|| local_bounds(&shape)),
        };
        let pixels = match &shape.kind {
            ShapeKind::Frame { .. } => 14.0,
            ShapeKind::Text { scale, .. } | ShapeKind::Note { scale, .. } => font_pixels(shape.size, *scale),
            _ => font_pixels(shape.size, 1.0),
        };
        let origin = self.page_to_screen(Point::new(shape.x, shape.y));
        Some(EditingLayout { rotation: shape.rotation, shape, text_box, pixels, origin, zoom: self.camera.z })
    }

    // ── Pointer handling ─────────────────────────────────────────────

    fn set_pointer(&mut self, input: &PointerInput) {
        match self.pointers.iter_mut().find(|(id, _)| *id == input.id) {
            Some((_, point)) => *point = input.point(),
            None => self.pointers.push((input.id, input.point())),
        }
    }

    pub fn pointer_down(&mut self, input: PointerInput) {
        if input.button > 2 {
            return;
        }
        if input.button == 2 {
            self.open_menu(input);
            return;
        }
        self.set_pointer(&input);
        if input.kind == PointerKind::Pen {
            self.pen_mode = true;
        }
        if self.pointers.len() == 2 && input.kind == PointerKind::Touch {
            self.start_pinch();
            return;
        }
        // With a pen in use, resting fingers don't draw (palm rejection).
        if self.pen_mode && input.kind == PointerKind::Touch && !matches!(self.tool, Tool::Hand | Tool::Select) {
            return;
        }
        if self.interaction.is_some() {
            return;
        }
        if self.menu.take().is_some() {
            self.requests.push(Request::MenuClosed);
            self.publish();
        }
        self.pointer_press(input);
        self.publish();
    }

    fn pointer_press(&mut self, input: PointerInput) {
        let page = self.screen_to_page(input.point());
        let pointer = input.id;
        let z = self.camera.z;
        if self.editing.is_some() {
            self.finish_editing();
            if self.tool == Tool::Select {
                return;
            }
        }
        if (self.tool == Tool::Select || self.readonly)
            && input.button == 0
            && let Some(linked) = self.link_at(input.point())
        {
            self.follow(&linked, &input);
            return;
        }
        // View-only drawings open a link in the text, or a linked shape, when it's clicked anywhere.
        if self.readonly && input.button == 0 && !self.space_down {
            let hit = self.hit_at(page, 5.0 / z);
            if let Some(target) = hit.as_ref().and_then(|hit| self.spot_in(hit, page)).and_then(|spot| spot.target) {
                self.follow_target(target, &input);
                return;
            }
            if let Some(hit) = hit.filter(|hit| hit.link.is_some()) {
                self.follow(&hit, &input);
                return;
            }
        }
        if input.button == 1 || self.space_down || self.tool == Tool::Hand || (self.readonly && self.tool != Tool::Laser) {
            self.interaction = Some(Interaction::Pan { pointer, start: input.point(), camera: self.camera });
            self.update_cursor();
            return;
        }
        match self.tool {
            Tool::Draw | Tool::Highlight => {
                let pen = input.kind == PointerKind::Pen;
                let pressure = if input.pressure == 0.0 || input.pressure.is_nan() { 0.5 } else { input.pressure };
                let points = vec![0.0, 0.0, if pen { round(pressure) } else { 0.5 }];
                let origin = self.snapped(page, &input);
                let kind = if self.tool == Tool::Draw {
                    ShapeKind::Draw { points: points.clone(), pen, closed: false }
                } else {
                    ShapeKind::Highlight { points: points.clone(), pen }
                };
                let shape = self.base(origin, kind);
                let id = shape.id.clone();
                self.active = HashSet::from([id.clone()]);
                self.store.begin();
                self.store.put([shape]);
                self.interaction = Some(Interaction::Draw { pointer, id, points, pen });
            }
            Tool::Eraser => {
                self.erasing = self
                    .page_shapes()
                    .iter()
                    .filter(|shape| !shape.locked && eraser_hits(shape, page, page, 4.0 / z))
                    .map(|shape| shape.id.clone())
                    .collect();
                self.interaction = Some(Interaction::Erase { pointer, last: page });
            }
            Tool::Laser => {
                self.laser.push((page, input.time));
                self.interaction = Some(Interaction::Laser { pointer });
            }
            Tool::Geo | Tool::Frame | Tool::Text => {
                let tool = match self.tool {
                    Tool::Geo => CreateTool::Geo,
                    Tool::Frame => CreateTool::Frame,
                    _ => CreateTool::Text,
                };
                let origin = self.snapped(page, &input);
                self.interaction = Some(Interaction::Create { pointer, id: new_shape_id("s"), tool, origin, moved: false });
            }
            Tool::Note => {
                let origin = self.snapped(page, &input);
                self.create_note(origin);
            }
            Tool::Arrow => {
                let target = self.bind_target(page, None);
                let origin = if target.is_some() { page } else { self.snapped(page, &input) };
                let start = target.map(|target| binding_at(&target, page, input.alt));
                self.interaction = Some(Interaction::Arrow { pointer, id: new_shape_id("s"), origin, moved: false, start });
            }
            Tool::Line => {
                let origin = self.snapped(page, &input);
                self.interaction = Some(Interaction::Line { pointer, id: new_shape_id("s"), origin, moved: false });
            }
            Tool::Select => self.select_press(input, page),
            Tool::Hand => {}
        }
    }

    fn select_press(&mut self, input: PointerInput, page: Point) {
        let (pointer, z) = (input.id, self.camera.z);
        let double = self.last_press.is_some_and(|(time, x, y)| input.time - time < 500.0 && js_hypot(input.x - x, input.y - y) < 6.0);
        self.last_press = Some((input.time, input.x, input.y));
        if let Some(handle) = self.handle_at(input.point()) {
            self.begin_handle(pointer, handle, page);
            return;
        }
        let hit = self.hit_at(page, if input.kind == PointerKind::Mouse { 5.0 } else { 10.0 } / z);
        let bounds = self.selection_bounds();
        if hit.is_none() && self.selection.len() > 1 && bounds.is_some_and(|b| expand(b, 4.0 / z).contains_point(page)) && !input.shift {
            let target = self.selection.first().cloned();
            self.interaction = Some(Interaction::Press {
                pointer,
                origin: page,
                screen: input.point(),
                target,
                toggle: None,
                duplicate: input.alt,
                spot: None,
            });
            return;
        }
        let Some(hit) = hit else {
            if !input.shift {
                self.select(Vec::<String>::new());
                if self.focused_group.take().is_some() {
                    self.publish();
                }
            }
            self.interaction = Some(Interaction::Press {
                pointer,
                origin: page,
                screen: input.point(),
                target: None,
                toggle: None,
                duplicate: false,
                spot: None,
            });
            return;
        };
        let members = self.members(&self.selectable_id(&hit));
        // Checkboxes tick on any click. Links and tags open once their shape is selected, so
        // selecting a shape, or double-clicking it to edit, never navigates away.
        let spot = if !input.shift && !input.alt && !double { self.spot_in(&hit, page) } else { None };
        let armed = spot
            .filter(|spot| if spot.task.is_some() { !hit.locked } else { self.all_selected(&members) })
            .map(|spot| (hit.id.clone(), spot));
        let mut toggle = None;
        if input.shift {
            if self.all_selected(&members) {
                toggle = Some(members);
            } else {
                let mut next = self.selection.clone();
                next.extend(members);
                self.select(next);
            }
        } else if !self.all_selected(&members) {
            self.select(members);
        }
        self.interaction = Some(Interaction::Press {
            pointer,
            origin: page,
            screen: input.point(),
            target: Some(hit.id.clone()),
            toggle,
            duplicate: input.alt,
            spot: armed,
        });
    }

    pub fn pointer_move(&mut self, input: PointerInput) {
        self.move_pointer(input);
        self.publish();
    }

    fn move_pointer(&mut self, input: PointerInput) {
        if self.pointers.iter().any(|(id, _)| *id == input.id) {
            self.set_pointer(&input);
        }
        self.edge_scroll(&input);
        let page = self.screen_to_page(input.point());
        let z = self.camera.z;
        let Some(interaction) = self.interaction.take() else {
            self.update_hover(&input, page);
            return;
        };
        if let Interaction::Pinch { .. } = interaction {
            self.interaction = Some(interaction);
            self.update_pinch();
            return;
        }
        if interaction.pointer() != Some(input.id) {
            self.interaction = Some(interaction);
            return;
        }
        match interaction {
            Interaction::Pan { start, camera, .. } => {
                self.interaction = Some(interaction.clone());
                self.set_camera(Camera { x: camera.x - (input.x - start.x) / z, y: camera.y - (input.y - start.y) / z, ..camera });
            }
            Interaction::Draw { pointer, id, mut points, pen } => {
                if let Some(shape) =
                    self.store.get(&id).filter(|shape| matches!(shape.kind, ShapeKind::Draw { .. } | ShapeKind::Highlight { .. }))
                {
                    let (x, y) = (round(page.x - shape.x), round(page.y - shape.y));
                    let n = points.len();
                    if js_hypot(x - points[n - 3], y - points[n - 2]) >= 0.6 / z {
                        let pressure = if input.pressure == 0.0 || input.pressure.is_nan() { 0.5 } else { input.pressure };
                        points.extend([x, y, if pen { round(pressure) } else { 0.5 }]);
                        let mut next = shape.clone();
                        if let ShapeKind::Draw { points: p, .. } | ShapeKind::Highlight { points: p, .. } = &mut next.kind {
                            p.clone_from(&points);
                        }
                        self.store.put([next]);
                    }
                }
                self.interaction = Some(Interaction::Draw { pointer, id, points, pen });
            }
            Interaction::Erase { pointer, last } => {
                let radius = 4.0 / z;
                let (shapes, bounds) = self.page_cache();
                let sweep = expand(box_from_points(last, page), radius * 2.0);
                let hits: Vec<String> = shapes
                    .iter()
                    .zip(bounds.iter())
                    .filter(|(shape, b)| {
                        overlaps(**b, sweep) && !shape.locked && !self.erasing.contains(&shape.id) && eraser_hits(shape, last, page, radius)
                    })
                    .map(|(shape, _)| shape.id.clone())
                    .collect();
                self.erasing.extend(hits);
                self.interaction = Some(Interaction::Erase { pointer, last: page });
            }
            Interaction::Laser { .. } => {
                self.laser.push((page, input.time));
                self.interaction = Some(interaction);
            }
            Interaction::Create { pointer, id, tool, origin, moved } => {
                let page = self.snapped(page, &input);
                let moved = self.update_create(&id, tool, origin, moved, page, &input);
                self.interaction = Some(Interaction::Create { pointer, id, tool, origin, moved });
            }
            Interaction::Arrow { pointer, id, origin, moved, start } => {
                let moved = self.update_arrow(&id, origin, moved, start.as_ref(), page, &input);
                self.interaction = Some(Interaction::Arrow { pointer, id, origin, moved, start });
            }
            Interaction::Line { pointer, id, origin, moved } => {
                let page = self.snapped(page, &input);
                let moved = self.update_line(&id, origin, moved, page, &input);
                self.interaction = Some(Interaction::Line { pointer, id, origin, moved });
            }
            Interaction::Press { pointer, origin, screen, ref target, duplicate, .. } => {
                if js_hypot(input.x - screen.x, input.y - screen.y) < if input.kind == PointerKind::Mouse { 3.0 } else { 6.0 } {
                    self.interaction = Some(interaction);
                    return;
                }
                let movable: Vec<Arc<Shape>> = self.selected_shapes().into_iter().filter(|shape| !shape.locked).collect();
                if target.is_some() && !movable.is_empty() && !self.readonly {
                    self.store.begin();
                    let mut initial = self.with_contents(&movable);
                    // Alt-drag leaves the originals in place and drags copies.
                    if duplicate {
                        let copies =
                            self.insert_shapes(&initial.iter().map(|shape| (**shape).clone()).collect::<Vec<_>>(), Point::default(), true);
                        initial = copies.iter().filter_map(|shape| self.store.get_arc(&shape.id).cloned()).collect();
                    }
                    let moving: HashSet<&str> = initial.iter().map(|shape| shape.id.as_str()).collect();
                    let view = self.view();
                    let targets = self
                        .page_shapes()
                        .iter()
                        .filter(|shape| !moving.contains(shape.id.as_str()) && overlaps(visual_bounds(shape), view))
                        .take(300)
                        .map(|shape| geometry_bounds(shape))
                        .collect();
                    let bounds = union(initial.iter().map(|shape| geometry_bounds(shape))).expect("shapes to move");
                    self.translated = (0.0, 0.0);
                    self.interaction = Some(Interaction::Translate { pointer, origin, initial, bounds, targets });
                } else {
                    let base = if input.shift { self.selection.clone() } else { Vec::new() };
                    self.interaction = Some(Interaction::Brush { pointer, origin, base });
                }
                self.move_pointer(input);
            }
            Interaction::Translate { ref origin, ref initial, ref bounds, ref targets, .. } => {
                let (mut dx, mut dy) = (page.x - origin.x, page.y - origin.y);
                if input.shift {
                    if dx.abs() > dy.abs() {
                        dy = 0.0;
                    } else {
                        dx = 0.0;
                    }
                }
                self.guides.clear();
                if self.grid {
                    dx = to_grid(bounds.x + dx) - bounds.x;
                    dy = to_grid(bounds.y + dy) - bounds.y;
                } else if self.always_snap != input.modifier {
                    let snap = snap_box(Rect { x: bounds.x + dx, y: bounds.y + dy, ..*bounds }, targets, 8.0 / z);
                    dx += snap.dx;
                    dy += snap.dy;
                    self.guides = snap.guides;
                }
                let moved = initial.iter().map(|shape| move_shape(shape, round(dx), round(dy))).collect();
                self.commit(moved);
                self.translated = (round(dx), round(dy));
                self.cursor = Cursor::Move;
                self.interaction = Some(interaction);
            }
            Interaction::Resize { handle, ref initial, from, ref single, .. } => {
                self.update_resize(handle, initial, from, single.as_ref(), page, &input);
                self.interaction = Some(interaction);
            }
            Interaction::Rotate { pivot, start, ref initial, .. } => {
                let mut delta = (page.y - pivot.y).atan2(page.x - pivot.x) - start;
                if input.shift {
                    delta = js_round(delta / (PI / 12.0)) * PI / 12.0;
                }
                let rotated = initial
                    .iter()
                    .map(|shape| {
                        let next = rotate_shape(shape, pivot, delta);
                        Shape { rotation: round_angle(next.rotation), x: round(next.x), y: round(next.y), ..next }
                    })
                    .collect();
                self.commit(rotated);
                self.interaction = Some(interaction);
            }
            Interaction::Handle { handle, ref initial, .. } => {
                self.update_handle(handle, initial, page, &input);
                self.interaction = Some(interaction);
            }
            Interaction::Brush { pointer, origin, base } => {
                let brush = box_from_points(origin, page);
                self.brush = Some(brush);
                let mut picked = base.clone();
                let mut seen: HashSet<String> = base.iter().cloned().collect();
                for shape in self.page_shapes().iter() {
                    if !shape.locked && brush_hits(shape, brush) {
                        for id in self.members(&self.selectable_id(shape)) {
                            if seen.insert(id.clone()) {
                                picked.push(id);
                            }
                        }
                    }
                }
                self.select(picked);
                self.interaction = Some(Interaction::Brush { pointer, origin, base });
            }
            Interaction::Pinch { .. } => unreachable!("handled above"),
        }
    }

    pub fn pointer_up(&mut self, input: PointerInput) {
        self.pointers.retain(|(id, _)| *id != input.id);
        if let Some(Interaction::Pinch { .. }) = self.interaction {
            if self.pointers.len() < 2 {
                self.interaction = None;
            }
            return;
        }
        if self.interaction.as_ref().and_then(Interaction::pointer) != Some(input.id) {
            return;
        }
        let interaction = self.interaction.take().expect("checked");
        self.guides.clear();
        match interaction {
            Interaction::Draw { id, points, .. } => {
                if let Some(shape) =
                    self.store.get(&id).filter(|shape| matches!(shape.kind, ShapeKind::Draw { .. } | ShapeKind::Highlight { .. }))
                {
                    let mut next = shape.clone();
                    let n = points.len();
                    match &mut next.kind {
                        ShapeKind::Draw { points: p, closed, .. } => {
                            // A stroke that ends near its start closes, so fills apply (tldraw's closed ink).
                            if n / 3 > 6 && js_hypot(points[0] - points[n - 3], points[1] - points[n - 2]) < 12.0 {
                                *closed = true;
                            }
                            *p = points;
                        }
                        ShapeKind::Highlight { points: p, .. } => *p = points,
                        _ => {}
                    }
                    self.store.put([next]);
                }
                self.store.end();
                self.active.clear();
            }
            Interaction::Erase { .. } => {
                if !self.erasing.is_empty() {
                    let erasing: Vec<String> = self.erasing.drain().collect();
                    self.store.begin();
                    self.remove(erasing);
                    self.store.end();
                }
                self.erasing.clear();
            }
            Interaction::Create { id, tool, origin, moved, .. } => self.finish_create(&id, tool, origin, moved),
            Interaction::Arrow { id, moved, .. } => self.finish_connector(&id, moved),
            Interaction::Line { id, moved, .. } => self.finish_connector(&id, moved),
            Interaction::Press { origin, target, toggle, spot, .. } => {
                if let Some((id, spot)) = spot {
                    if let Some(target) = spot.target {
                        self.follow_target(target, &input);
                    } else if let Some(at) = spot.task {
                        self.toggle_task(&id, at);
                    }
                } else if let Some(toggle) = toggle {
                    let next: Vec<String> = self.selection.iter().filter(|id| !toggle.contains(id)).cloned().collect();
                    self.select(next);
                } else if target.is_some() && !input.shift && self.selection.len() > 1 {
                    // A click (not a drag) inside a multi-selection narrows it to what's under the pointer.
                    match self.hit_at(origin, 5.0 / self.camera.z) {
                        None => self.select(Vec::<String>::new()),
                        Some(hit) => {
                            let members = self.members(&self.selectable_id(&hit));
                            if members.len() < self.selection.len() {
                                self.select(members);
                            }
                        }
                    }
                }
            }
            Interaction::Translate { initial, .. } => {
                let ids: Vec<String> = initial.iter().map(|shape| shape.id.clone()).collect();
                self.adopt_into_frames(&ids);
                self.store.end();
            }
            Interaction::Resize { .. } | Interaction::Rotate { .. } => self.store.end(),
            Interaction::Handle { .. } => {
                self.hint = None;
                self.store.end();
            }
            Interaction::Brush { .. } => self.brush = None,
            Interaction::Laser { .. } | Interaction::Pan { .. } | Interaction::Pinch { .. } => {}
        }
        self.update_cursor();
        self.publish();
    }

    /// Whether a drag is against the viewport edge, so the app should call
    /// [`Self::edge_scroll_step`] every frame.
    /// While a translate moves shapes: the shapes as they were when it started and the offset now
    /// applied to them. Every one moves by the same offset, so a view can draw them once and move the picture.
    pub fn translation(&self) -> Option<(&[Arc<Shape>], (f64, f64))> {
        match &self.interaction {
            Some(Interaction::Translate { initial, .. }) => Some((initial, self.translated)),
            _ => None,
        }
    }

    pub fn wants_edge_scroll(&self) -> bool {
        self.edge_input.is_some() && self.interaction.is_some()
    }
    /// One frame of edge auto-pan (tldraw's): pans toward the edge the pointer is near and
    /// replays the pointer, so the gesture follows. Returns whether the camera moved.
    pub fn edge_scroll_step(&mut self) -> bool {
        let Some(last) = self.edge_input.filter(|_| self.interaction.is_some()) else { return false };
        let margin = 24.0;
        let speed = |distance: f64| if distance < margin { (margin - js_max(0.0, distance)) / margin * 14.0 } else { 0.0 };
        let dx = if speed(last.x) > 0.0 { -speed(last.x) } else { speed(self.width - last.x) };
        let dy = if speed(last.y) > 0.0 { -speed(last.y) } else { speed(self.height - last.y) };
        if dx == 0.0 && dy == 0.0 {
            return false;
        }
        let z = self.camera.z;
        self.set_camera(Camera { x: self.camera.x + dx / z, y: self.camera.y + dy / z, z });
        self.pointer_move(last);
        true
    }
    /// `edgeScroll`: notes whether the pointer is near an edge during an eligible drag.
    fn edge_scroll(&mut self, input: &PointerInput) {
        let eligible = matches!(
            self.interaction,
            Some(
                Interaction::Translate { .. }
                    | Interaction::Brush { .. }
                    | Interaction::Resize { .. }
                    | Interaction::Create { .. }
                    | Interaction::Arrow { .. }
                    | Interaction::Line { .. }
                    | Interaction::Handle { .. }
                    | Interaction::Draw { .. }
            )
        );
        let margin = 24.0;
        let near = eligible
            && self.width > margin * 4.0
            && (input.x < margin || input.y < margin || input.x > self.width - margin || input.y > self.height - margin);
        self.edge_input = near.then_some(*input);
    }

    pub fn cancel_interaction(&mut self) {
        if self.interaction.take().is_none() {
            return;
        }
        self.guides.clear();
        self.hint = None;
        if self.store.batching() {
            self.store.cancel();
        }
        self.erasing.clear();
        self.brush = None;
        self.active.clear();
        self.update_cursor();
        self.publish();
    }

    // ── Touch pinch ──────────────────────────────────────────────────

    fn start_pinch(&mut self) {
        if self.interaction.is_some() && self.store.batching() {
            self.store.cancel();
        }
        self.active.clear();
        self.brush = None;
        let (distance, middle) = touch_span(self.pointers[0].1, self.pointers[1].1);
        self.interaction = Some(Interaction::Pinch { distance, middle, camera: self.camera });
        self.publish();
    }
    fn update_pinch(&mut self) {
        let Some(Interaction::Pinch { distance, middle, camera }) = self.interaction else { return };
        if self.pointers.len() < 2 {
            return;
        }
        let (now, at) = touch_span(self.pointers[0].1, self.pointers[1].1);
        self.set_camera(Camera::pinch(camera, distance, middle, now, at));
    }

    // ── Creation ─────────────────────────────────────────────────────

    /// Snaps a creation point to the grid or to nearby shapes when snapping is active.
    fn snapped(&mut self, page: Point, input: &PointerInput) -> Point {
        self.guides.clear();
        if self.grid {
            return Point::new(to_grid(page.x), to_grid(page.y));
        }
        if self.always_snap == input.modifier {
            return page;
        }
        let view = self.view();
        let targets: Vec<Rect> = self
            .page_shapes()
            .iter()
            .filter(|shape| !self.active.contains(&shape.id) && overlaps(visual_bounds(shape), view))
            .take(300)
            .map(|shape| geometry_bounds(shape))
            .collect();
        let snap = snap_point(page, &targets, 8.0 / self.camera.z);
        self.guides = snap.guides;
        Point::new(page.x + snap.dx, page.y + snap.dy)
    }
    /// Starts the creation step once the pointer has moved 3px; returns whether it has.
    fn creation_moved(&mut self, id: &str, origin: Point, moved: bool, page: Point) -> bool {
        if moved {
            return true;
        }
        if js_hypot(page.x - origin.x, page.y - origin.y) * self.camera.z < 3.0 {
            return false;
        }
        self.active = HashSet::from([id.to_owned()]);
        self.store.begin();
        true
    }
    fn update_create(&mut self, id: &str, tool: CreateTool, origin: Point, moved: bool, page: Point, input: &PointerInput) -> bool {
        if !self.creation_moved(id, origin, moved, page) {
            return false;
        }
        let (mut w, mut h) = (page.x - origin.x, page.y - origin.y);
        let sign = |v: f64| if v < 0.0 { -1.0 } else { 1.0 };
        if input.shift {
            let side = js_max(w.abs(), h.abs());
            (w, h) = (sign(w) * side, sign(h) * side);
        }
        let (mut x, mut y) = (js_min(origin.x, origin.x + w), js_min(origin.y, origin.y + h));
        if input.alt {
            (x, y) = (origin.x - w.abs(), origin.y - h.abs());
            (w, h) = (w * 2.0, h * 2.0);
        }
        let style = self.style;
        let existing = self.store.get(id);
        let index = existing.map(|shape| shape.index.clone());
        let name = match existing.map(|shape| &shape.kind) {
            Some(ShapeKind::Frame { name, .. }) => name.clone(),
            _ if tool == CreateTool::Frame => self.next_frame_name(),
            _ => String::new(),
        };
        let kind = match tool {
            CreateTool::Geo => ShapeKind::Geo {
                geo: style.geo,
                w: round(w.abs()),
                h: round(h.abs()),
                label: String::new(),
                font: style.font,
                align: style.align,
                vertical_align: style.vertical_align,
            },
            CreateTool::Frame => ShapeKind::Frame { w: round(w.abs()), h: round(h.abs()), name },
            CreateTool::Text => ShapeKind::Text {
                text: String::new(),
                w: round(js_max(40.0, w.abs())),
                h: round(font_pixels(style.size, 1.0) * 1.35),
                font: style.font,
                align: if style.align == TextAlign::Middle { TextAlign::Start } else { style.align },
                auto_size: false,
                scale: 1.0,
            },
        };
        let mut shape = self.base(Point::new(x, y), kind);
        shape.id = id.to_owned();
        if let Some(index) = index {
            shape.index = index;
        }
        if tool == CreateTool::Frame {
            (shape.color, shape.size) = (DrawColor::Black, DrawSize::M);
        }
        self.store.put([shape]);
        true
    }
    fn next_frame_name(&self) -> String {
        let names: HashSet<&str> = self
            .store
            .iter()
            .filter_map(|shape| if let ShapeKind::Frame { name, .. } = &shape.kind { Some(name.as_str()) } else { None })
            .collect();
        let mut number = names.len() + 1;
        while names.contains(format!("Frame {number}").as_str()) {
            number += 1;
        }
        format!("Frame {number}")
    }
    fn after_creation(&mut self, id: &str) {
        self.store.end();
        self.active.clear();
        if !self.tool_lock {
            self.tool = Tool::Select;
        }
        self.select([id]);
    }
    fn finish_create(&mut self, id: &str, tool: CreateTool, origin: Point, moved: bool) {
        if tool == CreateTool::Text {
            if !moved {
                self.create_text(origin);
                return;
            }
            self.active.clear();
            if !self.tool_lock {
                self.tool = Tool::Select;
            }
            self.start_editing(id, true, None);
            return;
        }
        if !moved {
            // A click places a default-sized shape centered on the pointer.
            let (w, h) = if tool == CreateTool::Frame { (320.0, 200.0) } else { (100.0, 100.0) };
            self.store.begin();
            let style = self.style;
            let kind = if tool == CreateTool::Geo {
                ShapeKind::Geo {
                    geo: style.geo,
                    w,
                    h,
                    label: String::new(),
                    font: style.font,
                    align: style.align,
                    vertical_align: style.vertical_align,
                }
            } else {
                ShapeKind::Frame { w, h, name: self.next_frame_name() }
            };
            let mut shape = self.base(Point::new(origin.x - w / 2.0, origin.y - h / 2.0), kind);
            shape.id = id.to_owned();
            if tool == CreateTool::Frame {
                (shape.color, shape.size) = (DrawColor::Black, DrawSize::M);
            }
            self.store.put([shape]);
        } else {
            let tiny = match self.store.get(id).map(|shape| &shape.kind) {
                Some(ShapeKind::Geo { w, h, .. } | ShapeKind::Frame { w, h, .. }) => *w < 2.0 || *h < 2.0,
                Some(_) => false,
                None => true,
            };
            if tiny {
                self.store.cancel();
                self.active.clear();
                return;
            }
        }
        if tool == CreateTool::Frame {
            self.adopt_into_frame(id);
        }
        self.after_creation(id);
    }
    fn create_text(&mut self, page: Point) {
        let (w, h) = measure_text_shape("", family(self.style.font), font_pixels(self.style.size, 1.0), None);
        let style = self.style;
        let kind = ShapeKind::Text {
            text: String::new(),
            w,
            h,
            font: style.font,
            align: if style.align == TextAlign::Middle { TextAlign::Start } else { style.align },
            auto_size: true,
            scale: 1.0,
        };
        let shape = self.base(Point::new(page.x, page.y - h / 2.0), kind);
        let id = shape.id.clone();
        self.store.begin();
        self.store.put([shape]);
        if !self.tool_lock {
            self.tool = Tool::Select;
        }
        self.start_editing(&id, true, None);
        self.update_cursor();
    }
    fn create_note(&mut self, page: Point) {
        let style = self.style;
        let kind = ShapeKind::Note {
            text: String::new(),
            w: NOTE_SIZE,
            h: NOTE_SIZE,
            font: style.font,
            align: style.align,
            vertical_align: style.vertical_align,
            scale: 1.0,
        };
        let shape = self.base(Point::new(page.x - NOTE_SIZE / 2.0, page.y - NOTE_SIZE / 2.0), kind);
        let id = shape.id.clone();
        self.store.begin();
        self.store.put([shape]);
        if !self.tool_lock {
            self.tool = Tool::Select;
        }
        self.start_editing(&id, true, None);
        self.update_cursor();
    }
    /// The topmost shape an arrow end over `page` binds to.
    fn bind_target(&self, page: Point, skip: Option<&str>) -> Option<Arc<Shape>> {
        let tolerance = 4.0 / self.camera.z;
        self.near(page, tolerance).into_iter().find(|shape| {
            Some(shape.id.as_str()) != skip
                && bindable(shape)
                && !shape.locked
                && !self.active.contains(&shape.id)
                && (hit_shape(shape, page, tolerance) || inside_shape(shape, page))
        })
    }
    fn update_arrow(&mut self, id: &str, origin: Point, moved: bool, start: Option<&Binding>, page: Point, input: &PointerInput) -> bool {
        if !self.creation_moved(id, origin, moved, page) {
            return false;
        }
        let mut end = page;
        let target = self.bind_target(page, start.map(|b| b.id.as_str()));
        self.hint = target.as_ref().map(|target| target.id.clone());
        if target.is_none() {
            end = self.snapped(page, input);
            if input.shift {
                end = snap_angle(origin, end);
            }
        }
        let style = self.style;
        let index = self.store.get(id).map_or_else(|| self.top_index(), |shape| shape.index.clone());
        let arrow = Shape {
            id: id.to_owned(),
            index,
            x: round(origin.x),
            y: round(origin.y),
            rotation: 0.0,
            opacity: style.opacity,
            color: style.color,
            size: style.size,
            fill: DrawFill::None,
            dash: style.dash,
            locked: false,
            groups: Vec::new(),
            frame: None,
            page: (self.page != self.first_page()).then(|| self.page.clone()),
            link: None,
            kind: ShapeKind::Arrow {
                dx: round(end.x - origin.x),
                dy: round(end.y - origin.y),
                bend: 0.0,
                start_head: style.start_head,
                end_head: style.end_head,
                label: String::new(),
                font: style.font,
                start: start.cloned(),
                end: target.map(|target| binding_at(&target, page, input.alt)),
            },
        };
        let resolved = resolve_arrow(&arrow, |id| self.store.get(id)).unwrap_or(arrow);
        self.store.put([resolved]);
        true
    }
    /// `finishArrow` and `finishLine`: keeps a connector at least 2 long.
    fn finish_connector(&mut self, id: &str, moved: bool) {
        self.hint = None;
        if !moved {
            return;
        }
        let length = match self.store.get(id).map(|shape| &shape.kind) {
            Some(ShapeKind::Arrow { dx, dy, .. }) => js_hypot(*dx, *dy),
            Some(ShapeKind::Line { points, .. }) if points.len() >= 4 => js_hypot(points[2], points[3]),
            _ => 0.0,
        };
        if length < 2.0 {
            self.store.cancel();
            self.active.clear();
            return;
        }
        self.after_creation(id);
    }
    fn update_line(&mut self, id: &str, origin: Point, moved: bool, page: Point, input: &PointerInput) -> bool {
        if !self.creation_moved(id, origin, moved, page) {
            return false;
        }
        let mut end = page;
        if input.shift {
            end = snap_angle(origin, end);
        }
        let mut line = self.base(
            origin,
            ShapeKind::Line { points: vec![0.0, 0.0, round(end.x - origin.x), round(end.y - origin.y)], spline: self.style.spline },
        );
        line.id = id.to_owned();
        if let Some(existing) = self.store.get(id) {
            line.index = existing.index.clone();
        }
        self.store.put([line]);
        true
    }
    /// Places shapes fully inside a new frame into it.
    fn adopt_into_frame(&mut self, frame_id: &str) {
        let Some(frame) = self.store.get(frame_id).filter(|shape| matches!(shape.kind, ShapeKind::Frame { .. })) else { return };
        let b = geometry_bounds(frame);
        let adopted: Vec<Shape> = self
            .page_shapes()
            .iter()
            .filter(|shape| {
                shape.id != frame_id
                    && !matches!(shape.kind, ShapeKind::Frame { .. })
                    && shape.frame.is_none()
                    && contains(b, geometry_bounds(shape))
            })
            .map(|shape| Shape { frame: Some(frame_id.to_owned()), ..(**shape).clone() })
            .collect();
        self.store.put(adopted);
    }
    /// After a drag, shapes join the frame under their center, or leave the one they left.
    fn adopt_into_frames(&mut self, ids: &[String]) {
        let moved: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let shapes = self.page_shapes();
        let frames: Vec<&Arc<Shape>> = shapes
            .iter()
            .filter(|shape| matches!(shape.kind, ShapeKind::Frame { .. }) && !moved.contains(shape.id.as_str()))
            .rev()
            .collect();
        let mut updates = Vec::new();
        for id in ids {
            let Some(shape) = self.store.get(id) else { continue };
            if matches!(shape.kind, ShapeKind::Frame { .. }) || shape.frame.as_deref().is_some_and(|frame| moved.contains(frame)) {
                continue;
            }
            let middle = center(geometry_bounds(shape));
            let frame = frames.iter().find(|frame| inside_shape(frame, middle)).map(|frame| frame.id.clone());
            if frame == shape.frame {
                continue;
            }
            updates.push(Shape { frame, ..shape.clone() });
        }
        if !updates.is_empty() {
            self.store.put(updates);
        }
    }

    // ── Selection handles: resize, rotate, connector points ──────────

    fn selection_bounds(&self) -> Option<Rect> {
        union(self.selected_shapes().iter().map(|shape| geometry_bounds(shape)))
    }
    /// `selectionFrame`: where the handles live.
    fn frame_of_selection(&self) -> Option<SelectionFrame> {
        let selected = self.selected_shapes();
        let first = selected.first()?;
        if selected.len() == 1 && first.rotation != 0.0 && !first.rotation.is_nan() && !matches!(first.kind, ShapeKind::Arrow { .. }) {
            return Some(SelectionFrame { rect: local_bounds(first), rotation: first.rotation, origin: Some(first.clone()) });
        }
        Some(SelectionFrame { rect: self.selection_bounds().expect("a selection"), rotation: 0.0, origin: None })
    }
    fn frame_to_screen(&self, frame: &SelectionFrame, point: Point) -> Point {
        self.page_to_screen(match &frame.origin {
            Some(origin) => to_page(origin, point.x, point.y),
            None => point,
        })
    }
    /// A lone arrow or line, which shows its points instead of a box.
    fn lone_connector(&self) -> bool {
        self.selection.len() == 1
            && self.selected_shapes().iter().any(|shape| matches!(shape.kind, ShapeKind::Arrow { .. } | ShapeKind::Line { .. }))
    }
    /// Handle positions in screen coordinates (empty while editing, in View only or with locked
    /// shapes selected). Connectors expose their points instead of a box.
    pub fn handles(&self) -> Vec<(Handle, Point)> {
        let selected = self.selected_shapes();
        if selected.is_empty() || self.editing.is_some() || self.readonly || selected.iter().any(|shape| shape.locked) {
            return Vec::new();
        }
        let shape = &selected[0];
        if selected.len() == 1 {
            match &shape.kind {
                ShapeKind::Arrow { dx, dy, bend, .. } => {
                    let (_, mid) = arrow_curve(*dx, *dy, *bend);
                    return vec![
                        (Handle::Start, self.page_to_screen(Point::new(shape.x, shape.y))),
                        (Handle::End, self.page_to_screen(Point::new(shape.x + dx, shape.y + dy))),
                        (Handle::Bend, self.page_to_screen(Point::new(shape.x + mid.x, shape.y + mid.y))),
                    ];
                }
                ShapeKind::Line { points, .. } => {
                    let mut out: Vec<(Handle, Point)> = points
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .enumerate()
                        .map(|(i, p)| (Handle::Point(i), self.page_to_screen(to_page(shape, p[0], p[1]))))
                        .collect();
                    for i in 0..points.len().saturating_sub(2) / 2 {
                        let (a, b) = (i * 2, i * 2 + 2);
                        out.push((
                            Handle::Insert(i),
                            self.page_to_screen(to_page(shape, (points[a] + points[b]) / 2.0, (points[a + 1] + points[b + 1]) / 2.0)),
                        ));
                    }
                    return out;
                }
                _ => {}
            }
        }
        let frame = self.frame_of_selection().expect("a selection");
        let top_left = self.frame_to_screen(&frame, Point::new(frame.rect.x, frame.rect.y));
        let bottom_right = self.frame_to_screen(&frame, Point::new(frame.rect.x + frame.rect.w, frame.rect.y + frame.rect.h));
        let size = js_hypot(bottom_right.x - top_left.x, bottom_right.y - top_left.y);
        let text_only = selected.iter().all(|shape| matches!(shape.kind, ShapeKind::Text { .. }));
        let mut out = Vec::new();
        for corner in Corner::ALL {
            if corner.edge() && (size < 60.0 || (text_only && matches!(corner, Corner::N | Corner::S))) {
                continue;
            }
            out.push((Handle::Corner(corner), self.frame_to_screen(&frame, corner_point(frame.rect, corner))));
        }
        let top = self.frame_to_screen(&frame, corner_point(frame.rect, Corner::N));
        let middle = self.frame_to_screen(&frame, center(frame.rect));
        let away = js_hypot(top.x - middle.x, top.y - middle.y);
        let away = if away == 0.0 || away.is_nan() { 1.0 } else { away };
        out.push((Handle::Rotate, Point::new(top.x + (top.x - middle.x) / away * 22.0, top.y + (top.y - middle.y) / away * 22.0)));
        out
    }
    /// Whether the overlay draws the handles now (not while dragging, except resize, rotate and
    /// handle drags).
    pub fn handles_visible(&self) -> bool {
        matches!(self.interaction, None | Some(Interaction::Resize { .. } | Interaction::Handle { .. } | Interaction::Rotate { .. }))
    }
    fn handle_at(&self, screen: Point) -> Option<Handle> {
        let handles = self.handles();
        for (handle, point) in &handles {
            if js_hypot(point.x - screen.x, point.y - screen.y) <= if matches!(handle, Handle::Insert(_)) { 6.0 } else { 9.0 } {
                return Some(*handle);
            }
        }
        // Just outside a corner rotates, as in tldraw.
        let frame = self.frame_of_selection()?;
        if self.lone_connector() || handles.is_empty() {
            return None;
        }
        let page = self.screen_to_page(screen);
        let inside = match &frame.origin {
            Some(origin) => frame.rect.contains_point(to_local(origin, page)),
            None => frame.rect.contains_point(page),
        };
        for corner in [Corner::Nw, Corner::Ne, Corner::Se, Corner::Sw] {
            let point = self.frame_to_screen(&frame, corner_point(frame.rect, corner));
            let distance = js_hypot(point.x - screen.x, point.y - screen.y);
            if distance > 9.0 && distance < 22.0 && !inside {
                return Some(Handle::Rotate);
            }
        }
        None
    }
    fn begin_handle(&mut self, pointer: u64, handle: Handle, page: Point) {
        let selected = self.selected_shapes();
        if self.readonly || selected.is_empty() {
            return;
        }
        self.store.begin();
        match handle {
            Handle::Rotate => {
                let frame = self.frame_of_selection().expect("a selection");
                let pivot = match &frame.origin {
                    Some(origin) => to_page(origin, frame.rect.x + frame.rect.w / 2.0, frame.rect.y + frame.rect.h / 2.0),
                    None => center(frame.rect),
                };
                let start = (page.y - pivot.y).atan2(page.x - pivot.x);
                self.interaction = Some(Interaction::Rotate { pointer, pivot, start, initial: self.with_contents(&selected) });
            }
            Handle::Insert(n) => {
                let shape = &selected[0];
                if let ShapeKind::Line { points, .. } = &shape.kind {
                    // Dragging a midpoint inserts a vertex there.
                    let index = n * 2;
                    let mut points = points.clone();
                    let (x, y) = ((points[index] + points[index + 2]) / 2.0, (points[index + 1] + points[index + 3]) / 2.0);
                    points.splice(index + 2..index + 2, [x, y]);
                    let mut next = (**shape).clone();
                    if let ShapeKind::Line { points: p, .. } = &mut next.kind {
                        *p = points;
                    }
                    self.store.put([next]);
                    let initial = self.store.get_arc(&shape.id).expect("just put").clone();
                    self.interaction = Some(Interaction::Handle { pointer, handle: Handle::Point(n + 1), initial });
                } else {
                    self.interaction = Some(Interaction::Handle { pointer, handle, initial: shape.clone() });
                }
            }
            Handle::Start | Handle::End | Handle::Bend | Handle::Point(_) => {
                self.interaction = Some(Interaction::Handle { pointer, handle, initial: selected[0].clone() })
            }
            Handle::Corner(corner) => {
                let frame = self.frame_of_selection().expect("a selection");
                self.interaction = Some(Interaction::Resize {
                    pointer,
                    handle: corner,
                    initial: self.with_contents(&selected),
                    from: frame.rect,
                    single: frame.origin,
                });
            }
        }
    }
    fn update_resize(
        &mut self,
        handle: Corner,
        initial: &[Arc<Shape>],
        from: Rect,
        single: Option<&Arc<Shape>>,
        page: Point,
        input: &PointerInput,
    ) {
        let mut pointer = page;
        self.guides.clear();
        if let Some(single) = single {
            pointer = to_local(single, page);
        } else if self.grid {
            pointer = Point::new(to_grid(page.x), to_grid(page.y));
        } else if self.always_snap != input.modifier {
            let moving: HashSet<&str> = initial.iter().map(|shape| shape.id.as_str()).collect();
            let targets: Vec<Rect> = self
                .page_shapes()
                .iter()
                .filter(|shape| !moving.contains(shape.id.as_str()))
                .take(300)
                .map(|shape| geometry_bounds(shape))
                .collect();
            let snap = snap_point(page, &targets, 8.0 / self.camera.z);
            self.guides = snap.guides;
            pointer = Point::new(page.x + snap.dx, page.y + snap.dy);
        }
        let (anchor, grab) = (corner_point(from, handle.opposite()), corner_point(from, handle));
        let or_one = |v: f64| if v == 0.0 || v.is_nan() { 1.0 } else { v };
        let mut sx = if matches!(handle, Corner::N | Corner::S) { 1.0 } else { (pointer.x - anchor.x) / or_one(grab.x - anchor.x) };
        let mut sy = if matches!(handle, Corner::E | Corner::W) { 1.0 } else { (pointer.y - anchor.y) / or_one(grab.y - anchor.y) };
        let text_width = initial.len() == 1 && matches!(initial[0].kind, ShapeKind::Text { .. }) && matches!(handle, Corner::E | Corner::W);
        if !text_width && (input.shift || initial.iter().all(|shape| uniform_only(shape))) {
            let s = match handle {
                Corner::N | Corner::S => sy.abs(),
                Corner::E | Corner::W => sx.abs(),
                _ => js_max(sx.abs(), sy.abs()),
            };
            let sign = |v: f64| if v < 0.0 { -1.0 } else { 1.0 };
            (sx, sy) = (sign(sx) * s, sign(sy) * s);
        }
        if text_width {
            // A text box's side handles set its wrap width instead of scaling it.
            let shape = &initial[0];
            let ShapeKind::Text { w, scale, .. } = &shape.kind else { unreachable!() };
            let width = js_max(font_pixels(shape.size, *scale), (w * sx).abs());
            let origin = if single.is_some() {
                to_page(shape, if handle == Corner::W { w - width } else { 0.0 }, 0.0)
            } else {
                Point::new(if handle == Corner::W { shape.x + w - width } else { shape.x }, shape.y)
            };
            let mut next = Shape { x: round(origin.x), y: round(origin.y), ..(**shape).clone() };
            if let ShapeKind::Text { w, auto_size, .. } = &mut next.kind {
                (*w, *auto_size) = (round(width), false);
            }
            self.commit(vec![normalize(next)]);
            return;
        }
        let uniform = (sx * sy).abs().sqrt();
        if let Some(single) = single {
            self.commit(vec![normalize(round_shape(scale_local(single, sx, sy, anchor, Some(uniform))))]);
            return;
        }
        let to = Rect { x: anchor.x + (from.x - anchor.x) * sx, y: anchor.y + (from.y - anchor.y) * sy, w: from.w * sx, h: from.h * sy };
        // Resizing a frame alone clips its contents rather than scaling them.
        let frame_only = self.selected_shapes().iter().all(|shape| matches!(shape.kind, ShapeKind::Frame { .. }));
        let resized = initial
            .iter()
            .filter(|shape| !frame_only || matches!(shape.kind, ShapeKind::Frame { .. }))
            .map(|shape| normalize(round_shape(resize_shape(shape, from, to, Some(uniform)))))
            .collect();
        self.commit(resized);
    }
    fn update_handle(&mut self, handle: Handle, shape: &Arc<Shape>, page: Point, input: &PointerInput) {
        match (&shape.kind, handle) {
            (ShapeKind::Arrow { dx, dy, .. }, Handle::Bend) => {
                let length = js_hypot(*dx, *dy);
                let length = if length == 0.0 || length.is_nan() { 1.0 } else { length };
                let mid = Point::new(shape.x + dx / 2.0, shape.y + dy / 2.0);
                let mut bend = ((page.x - mid.x) * -dy + (page.y - mid.y) * dx) / length;
                if bend.abs() < 6.0 / self.camera.z {
                    bend = 0.0;
                }
                let mut next = (**shape).clone();
                if let ShapeKind::Arrow { bend: b, .. } = &mut next.kind {
                    *b = round(bend);
                }
                let next = resolve_arrow(&next, |id| self.store.get(id)).unwrap_or(next);
                self.commit(vec![next]);
            }
            (ShapeKind::Arrow { dx, dy, start, end, .. }, Handle::Start | Handle::End) => {
                let is_end = handle == Handle::End;
                let other = if is_end { Point::new(shape.x, shape.y) } else { Point::new(shape.x + dx, shape.y + dy) };
                let skip = if is_end { start.as_ref() } else { end.as_ref() }.map(|b| b.id.clone());
                let target = self.bind_target(page, skip.as_deref());
                self.hint = target.as_ref().map(|target| target.id.clone());
                let point = if target.is_some() { page } else { self.snapped(page, input) };
                let binding = target.map(|target| binding_at(&target, page, input.alt));
                let mut next = (**shape).clone();
                if !is_end {
                    (next.x, next.y) = (round(point.x), round(point.y));
                }
                if let ShapeKind::Arrow { dx, dy, start, end, .. } = &mut next.kind {
                    if is_end {
                        (*dx, *dy) = (round(point.x - shape.x), round(point.y - shape.y));
                        *end = binding;
                    } else {
                        (*dx, *dy) = (round(other.x - point.x), round(other.y - point.y));
                        *start = binding;
                    }
                }
                let next = resolve_arrow(&next, |id| self.store.get(id)).unwrap_or(next);
                self.commit(vec![next]);
            }
            (ShapeKind::Line { points, .. }, Handle::Point(n)) => {
                let index = n * 2;
                let local = to_local(shape, self.snapped(page, input));
                let mut points = points.clone();
                (points[index], points[index + 1]) = (round(local.x), round(local.y));
                let mut next = (**shape).clone();
                // Keep the first vertex at the shape's origin.
                if index == 0 {
                    let origin = to_page(shape, local.x, local.y);
                    for p in points.as_chunks_mut::<2>().0.iter_mut().skip(1) {
                        (p[0], p[1]) = (round(p[0] - local.x), round(p[1] - local.y));
                    }
                    (points[0], points[1]) = (0.0, 0.0);
                    (next.x, next.y) = (round(origin.x), round(origin.y));
                }
                if let ShapeKind::Line { points: p, .. } = &mut next.kind {
                    *p = points;
                }
                self.commit(vec![next]);
            }
            _ => {}
        }
    }
    fn update_hover(&mut self, input: &PointerInput, page: Point) {
        let z = self.camera.z;
        if self.link_at(input.point()).is_some() {
            self.cursor = Cursor::Pointer;
            return;
        }
        if self.readonly
            && let Some(hit) = self.hit_at(page, 5.0 / z)
            && (hit.link.is_some() || self.spot_in(&hit, page).is_some_and(|spot| spot.target.is_some()))
        {
            self.cursor = Cursor::Pointer;
            return;
        }
        if self.tool != Tool::Select || self.readonly {
            self.hover = None;
            self.update_cursor();
            return;
        }
        let handle = self.handle_at(input.point());
        let hit = if handle.is_some() { None } else { self.hit_at(page, 5.0 / z) };
        self.hover = hit.as_ref().map(|hit| self.selectable_id(hit));
        // A pointer shows over what a click would act on: checkboxes, and links in a selected shape.
        if let Some(hit) = &hit
            && let Some(spot) = self.spot_in(hit, page)
            && (if spot.task.is_some() { !hit.locked } else { self.all_selected(&self.members(&self.selectable_id(hit))) })
        {
            self.cursor = Cursor::Pointer;
            return;
        }
        self.cursor = match handle {
            Some(Handle::Rotate) => Cursor::Alias,
            Some(Handle::Corner(corner)) => rotated_cursor(corner, self.frame_of_selection().map_or(0.0, |frame| frame.rotation)),
            Some(_) => Cursor::Grab,
            None => Cursor::Default,
        };
    }
    fn update_cursor(&mut self) {
        let panning = matches!(self.interaction, Some(Interaction::Pan { .. }));
        self.cursor = if panning {
            Cursor::Grabbing
        } else if self.space_down || self.tool == Tool::Hand || (self.readonly && self.tool != Tool::Laser) {
            Cursor::Grab
        } else if self.tool == Tool::Text {
            Cursor::Text
        } else if self.tool == Tool::Select {
            Cursor::Default
        } else {
            Cursor::Crosshair
        };
    }
    /// A pointer left the canvas: drops the hover outline.
    pub fn pointer_leave(&mut self) {
        if self.interaction.is_none() {
            self.hover = None;
        }
    }
    pub fn double_click(&mut self, screen: Point) {
        if self.readonly || self.tool != Tool::Select {
            return;
        }
        let page = self.screen_to_page(screen);
        let z = self.camera.z;
        // Double-clicking inside a hollow shape edits its label, as in tldraw and Excalidraw.
        let hit = self.hit_at(page, 5.0 / z).or_else(|| {
            self.page_shapes()
                .iter()
                .rev()
                .find(|shape| {
                    !shape.locked && matches!(shape.kind, ShapeKind::Geo { .. } | ShapeKind::Note { .. }) && inside_shape(shape, page)
                })
                .cloned()
        });
        if let Some(hit) = &hit
            && !hit.groups.is_empty()
            && self.selectable_id(hit) != hit.id
        {
            // Double-click enters a group, selecting what's inside it.
            let group = self.selectable_id(hit);
            self.focused_group = Some(group.clone());
            self.select(self.members(&group));
            self.publish();
            return;
        }
        if let Some(hit) = &hit
            && let ShapeKind::Line { points, .. } = &hit.kind
        {
            let local = to_local(hit, page);
            // Double-clicking a vertex removes it (keeping at least two).
            for i in (0..points.len()).step_by(2) {
                if points.len() > 4 && js_hypot(points[i] - local.x, points[i + 1] - local.y) < 8.0 / z {
                    let mut next = (**hit).clone();
                    if let ShapeKind::Line { points: p, .. } = &mut next.kind {
                        p.drain(i..i + 2);
                    }
                    self.store.begin();
                    self.commit(vec![next]);
                    self.store.end();
                    self.publish();
                    return;
                }
            }
            return;
        }
        match hit {
            Some(hit) if text_field(&hit).is_some() => self.start_editing(&hit.id, false, Some(screen)),
            Some(_) => {}
            None => self.create_text(page),
        }
        self.publish();
    }

    // ── Keyboard, clipboard, images ──────────────────────────────────

    /// Returns true when the key was handled (the app then stops it).
    pub fn key_down(&mut self, event: KeyInput) -> bool {
        let handled = self.key(&event);
        self.publish();
        handled
    }
    fn key(&mut self, event: &KeyInput) -> bool {
        let (key, code, modifier, shift, alt) = (event.key.to_lowercase(), event.code.as_str(), event.modifier, event.shift, event.alt);
        let key = key.as_str();
        if key == " " && !modifier {
            if !self.space_down {
                self.space_down = true;
                self.update_cursor();
            }
            return true;
        }
        if modifier {
            match key {
                "z" if shift => self.redo(),
                "z" => self.undo(),
                "y" => self.redo(),
                "a" => self.select_all(),
                "d" => self.duplicate_selection(),
                "g" if shift => self.ungroup(),
                "g" => self.group(),
                "=" | "+" => self.zoom_by(1.25),
                "-" => self.zoom_by(0.8),
                "0" => self.reset_zoom(),
                "'" => self.toggle(Toggle::Grid),
                _ => return false,
            }
            return true;
        }
        if alt && !shift {
            let edge = match code {
                "KeyA" => Some(Align::Left),
                "KeyD" => Some(Align::Right),
                "KeyW" => Some(Align::Top),
                "KeyS" => Some(Align::Bottom),
                "KeyH" => Some(Align::CenterX),
                "KeyV" => Some(Align::CenterY),
                _ => None,
            };
            if let Some(edge) = edge {
                self.align(edge);
                return true;
            }
        }
        if shift {
            match () {
                _ if code == "Digit1" || key == "!" => self.zoom_to_fit(true),
                _ if code == "Digit2" || key == "@" => self.zoom_to_selection(),
                _ if code == "Digit0" || key == ")" => self.reset_zoom(),
                _ if key == "h" => self.flip(Axis::X),
                _ if key == "v" => self.flip(Axis::Y),
                _ if key == "l" => self.toggle_lock(),
                _ if key == "d" => self.set_tool(Tool::Highlight, None),
                _ => return self.plain_key(key, shift, alt),
            }
            return true;
        }
        self.plain_key(key, shift, alt)
    }
    fn plain_key(&mut self, key: &str, shift: bool, alt: bool) -> bool {
        match key {
            "escape" => {
                if self.interaction.is_some() {
                    self.cancel_interaction();
                } else if self.menu.is_some() {
                    self.close_menu();
                } else if let Some(group) = self.focused_group.take() {
                    self.select(self.members(&group));
                } else if !self.selection.is_empty() {
                    self.select(Vec::<String>::new());
                } else {
                    self.set_tool(Tool::Select, None);
                }
                true
            }
            "delete" | "backspace" => {
                self.delete_selection();
                true
            }
            "enter" if self.selection.len() == 1 && self.store.get(&self.selection[0]).is_some_and(|shape| text_field(shape).is_some()) => {
                let id = self.selection[0].clone();
                self.start_editing(&id, false, None);
                true
            }
            "]" | "}" => {
                self.reorder_selection(if shift { Reorder::Front } else { Reorder::Forward });
                true
            }
            "[" | "{" => {
                self.reorder_selection(if shift { Reorder::Back } else { Reorder::Backward });
                true
            }
            "q" if !shift && !alt => {
                self.toggle(Toggle::ToolLock);
                true
            }
            _ if key.starts_with("arrow") && !self.selection.is_empty() => {
                let step = if shift { 10.0 } else { 1.0 };
                let dx = match key {
                    "arrowleft" => -step,
                    "arrowright" => step,
                    _ => 0.0,
                };
                let dy = match key {
                    "arrowup" => -step,
                    "arrowdown" => step,
                    _ => 0.0,
                };
                self.nudge(dx, dy);
                true
            }
            _ if !alt && !shift => match Tool::for_key(key) {
                Some(tool) => {
                    self.set_tool(
                        tool,
                        match key {
                            "r" => Some(GeoKind::Rectangle),
                            "o" => Some(GeoKind::Ellipse),
                            _ => None,
                        },
                    );
                    true
                }
                None => false,
            },
            _ => false,
        }
    }
    pub fn key_up(&mut self, key: &str) {
        if key == " " {
            self.space_down = false;
            self.update_cursor();
        }
    }
    /// The selection (with frame contents) as clipboard JSON, readable by both apps.
    pub fn copy(&mut self) -> String {
        let shapes = self.with_contents(&self.selected_shapes());
        let mut out = format!("{{\"{CLIPBOARD_KEY}\":1,\"shapes\":[");
        for (i, shape) in shapes.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&shape_json(shape));
        }
        out.push_str("]}");
        self.clipboard = out.clone();
        out
    }
    /// The last [`Self::copy`] (what the TypeScript pastes when the system clipboard has no text).
    pub fn clipboard(&self) -> &str {
        &self.clipboard
    }
    /// Pastes copied shapes beside their source, or plain text as a text shape (a URL becomes
    /// linked text).
    pub fn paste(&mut self, text: &str) {
        let shapes: Option<Vec<Shape>> = json::parse(text).ok().and_then(|data| {
            let record = data.as_object()?;
            if record.get(CLIPBOARD_KEY).and_then(Value::as_f64) != Some(1.0) {
                return None;
            }
            Some(record.get("shapes")?.as_array()?.iter().filter_map(parse_shape).collect())
        });
        if let Some(shapes) = &shapes
            && !shapes.is_empty()
        {
            self.insert_shapes(shapes, Point::new(16.0, 16.0), true);
            return;
        }
        if shapes.is_some() || js_trim(text).is_empty() || self.readonly {
            return;
        }
        let middle = self.screen_to_page(self.middle());
        let value = utf16_slice(js_trim(text), 20_000).into_owned();
        let (w, h) = measure_text_shape(&value, family(self.style.font), font_pixels(self.style.size, 1.0), None);
        // A pasted URL becomes linked text, like tldraw's bookmarks.
        let prefixed =
            |prefix: &str| value.len() > prefix.len() && value.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes());
        let url = (prefixed("http://") || prefixed("https://")) && !value.chars().any(crate::model::js_space);
        let link = url.then(|| value.clone());
        let kind = ShapeKind::Text { text: value, w, h, font: self.style.font, align: TextAlign::Start, auto_size: true, scale: 1.0 };
        let shape = Shape { link, ..self.base(Point::new(middle.x - w / 2.0, middle.y - h / 2.0), kind) };
        self.insert_shapes(&[shape], Point::default(), true);
    }
    /// Places saved images (`src`, natural width and height), fit within 640 page units and
    /// cascading by 24, at `at` (page) or the viewport's center; returns the inserted shapes.
    pub fn insert_images(&mut self, placed: Vec<(String, f64, f64)>, at: Option<Point>) -> Vec<Shape> {
        if self.readonly || placed.is_empty() {
            return Vec::new();
        }
        let mut cursor = at.unwrap_or_else(|| self.screen_to_page(self.middle()));
        let mut shapes = Vec::new();
        for (src, width, height) in placed {
            let scale = js_min(1.0, 640.0 / js_max(width, height));
            let (w, h) = (round(width * scale), round(height * scale));
            shapes.push(self.base(Point::new(cursor.x - w / 2.0, cursor.y - h / 2.0), ShapeKind::Image { w, h, src }));
            cursor = Point::new(cursor.x + 24.0, cursor.y + 24.0);
        }
        self.insert_shapes(&shapes, Point::default(), true)
    }

    // ── Context menu and export ──────────────────────────────────────

    /// Opens the context menu at a right-click, selecting what's under it.
    pub fn open_menu(&mut self, input: PointerInput) {
        if self.readonly {
            return;
        }
        self.cancel_interaction();
        match self.hit_at(self.screen_to_page(input.point()), 5.0 / self.camera.z) {
            Some(hit) => {
                let members = self.members(&self.selectable_id(&hit));
                if !self.all_selected(&members) {
                    self.select(members);
                }
            }
            None => self.select(Vec::<String>::new()),
        }
        self.menu = Some(input.point());
        self.requests.push(Request::MenuOpened(input.point()));
        self.publish();
    }
    pub fn close_menu(&mut self) {
        if self.menu.take().is_some() {
            self.requests.push(Request::MenuClosed);
            self.publish();
        }
    }
    /// Shapes to export: the selection (with frame contents) or the whole page, in paint order.
    pub fn export_shapes(&self) -> Vec<Arc<Shape>> {
        let selected = self.selected_shapes();
        if selected.is_empty() { self.page_shapes().to_vec() } else { self.with_contents(&selected) }
    }

    // ── Overlay state ────────────────────────────────────────────────

    /// Shapes being created, which the app draws on its overlay rather than in cached tiles.
    pub fn active(&self) -> Vec<Arc<Shape>> {
        self.active.iter().filter_map(|id| self.store.get_arc(id).cloned()).collect()
    }
    /// Ids whose geometry the current gesture is changing: the shapes being created, translated,
    /// resized, rotated or handle-dragged, and arrows bound to them.
    pub fn live(&self) -> HashSet<String> {
        let mut ids: HashSet<String> = self.active.clone();
        match &self.interaction {
            Some(Interaction::Translate { initial, .. } | Interaction::Resize { initial, .. } | Interaction::Rotate { initial, .. }) => {
                ids.extend(initial.iter().map(|shape| shape.id.clone()))
            }
            Some(Interaction::Handle { initial, .. }) => {
                ids.insert(initial.id.clone());
            }
            _ => {}
        }
        if ids.len() > self.active.len() {
            let bound: Vec<String> =
                self.store.iter().filter(|shape| binds_to(shape, |id| ids.contains(id))).map(|shape| shape.id.clone()).collect();
            ids.extend(bound);
        }
        ids
    }
    /// Shapes the eraser will remove, drawn dimmed.
    pub fn erasing(&self) -> &HashSet<String> {
        &self.erasing
    }
    /// The marquee, in page coordinates.
    pub fn brush(&self) -> Option<Rect> {
        self.brush
    }
    /// Snapping guides, in page coordinates.
    pub fn guides(&self) -> &[Guide] {
        &self.guides
    }
    /// The hovered shape or group (outlined at 55% only while no gesture is in progress).
    pub fn hover(&self) -> Option<&str> {
        self.hover.as_deref().filter(|_| self.interaction.is_none())
    }
    /// The shape an arrow end being dragged would bind to.
    pub fn hint(&self) -> Option<&str> {
        self.hint.as_deref()
    }
    /// The laser trail at `now` (ms, the inputs' clock): points with their life (1 fresh, 0 gone).
    pub fn laser(&mut self, now: f64) -> Vec<(Point, f64)> {
        self.laser.retain(|(_, t)| now - t < 900.0);
        self.laser.iter().map(|(point, t)| (*point, 1.0 - (now - t) / 900.0)).collect()
    }
    /// Outline indicators the overlay draws (`drawSelection`): each id with its opacity (1 for
    /// the selection and the arrow hint, 0.55 for hover). Active shapes and the edited shape are left out.
    pub fn indicators(&self) -> Vec<(String, f64)> {
        let mut out: Vec<(String, f64)> = Vec::new();
        let mut seen = HashSet::new();
        let hovered = self.hover().map(|id| self.members(id)).unwrap_or_default();
        let ids =
            self.selection.iter().filter(|id| Some(id.as_str()) != self.editing.as_deref()).chain(hovered.iter()).chain(self.hint.iter());
        for id in ids {
            if !seen.insert(id.clone()) || self.store.get(id).is_none() || self.active.contains(id) {
                continue;
            }
            out.push((id.clone(), if self.selected.contains(id) || self.hint.as_ref() == Some(id) { 1.0 } else { 0.55 }));
        }
        out
    }
    /// The selection box the overlay outlines (for several shapes or one rotated shape, not
    /// while editing, and not for a lone connector).
    pub fn selection_frame(&self) -> Option<SelectionFrame> {
        if self.selection.is_empty() || self.editing.is_some() || self.lone_connector() {
            return None;
        }
        self.frame_of_selection().filter(|frame| self.selection.len() > 1 || frame.origin.is_some())
    }
    /// Dashed boxes around selected groups, in page space (padding included).
    pub fn group_boxes(&self) -> Vec<Rect> {
        let mut groups: Vec<String> = Vec::new();
        for shape in self.selected_shapes() {
            let id = self.selectable_id(&shape);
            if self.store.get(&id).is_none() && !groups.contains(&id) {
                groups.push(id);
            }
        }
        let pad = 6.0 / self.camera.z;
        groups
            .iter()
            .filter_map(|group| union(self.members(group).iter().filter_map(|id| self.store.get(id)).map(geometry_bounds)))
            .map(|b| expand(b, pad))
            .collect()
    }
    /// Link badges (screen centers) for visible linked shapes.
    pub fn link_badges(&self) -> Vec<(String, Point)> {
        let view = self.view();
        self.page_shapes()
            .iter()
            .filter(|shape| shape.link.is_some() && overlaps(visual_bounds(shape), view))
            .map(|shape| (shape.id.clone(), self.link_badge(shape)))
            .collect()
    }
}

/// Shift-drawn connector ends snap to 15° steps.
fn snap_angle(origin: Point, end: Point) -> Point {
    let angle = js_round((end.y - origin.y).atan2(end.x - origin.x) / (PI / 12.0)) * PI / 12.0;
    let length = js_hypot(end.x - origin.x, end.y - origin.y);
    Point::new(origin.x + angle.cos() * length, origin.y + angle.sin() * length)
}
