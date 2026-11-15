//! Drawing records (`src/drawings/model.ts`). Shapes are immutable values keyed by id; `index` is
//! a fractional z-order key, so inserting or reordering never renumbers others. Relations are flat,
//! as in Excalidraw: `groups` lists enclosing groups (innermost first) and `frame` names the frame
//! that clips the shape.
//!
//! Validation ([`parse_shape`]) and canonical JSON ([`shape_json`]) are byte-compatible with the
//! Electron app, so both apps open and save the same files. JavaScript strings are UTF-16: limits
//! (`slice(0, 100_000)`, `length <= 1024`) count UTF-16 code units here too.

use canvas_core::json::{self, Map, Value};
use std::cmp::Ordering;

macro_rules! style_enum {
    ($(#[$doc:meta])* $name:ident { $($variant:ident = $text:literal),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($variant),* }
        impl $name {
            /// Every value, in the TypeScript list's order.
            pub const ALL: &'static [$name] = &[$($name::$variant),*];
            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $text),* }
            }
            pub fn parse(value: &str) -> Option<Self> {
                match value { $($text => Some($name::$variant),)* _ => None }
            }
            /// `pick(values, value, fallback)`: the value when it is one of these strings.
            #[allow(dead_code)]
            fn pick(value: Option<&Value>, fallback: Self) -> Self {
                value.and_then(Value::as_str).and_then(Self::parse).unwrap_or(fallback)
            }
        }
    };
}

style_enum!(DrawColor {
    Black = "black", Grey = "grey", LightViolet = "light-violet", Violet = "violet", Blue = "blue", LightBlue = "light-blue",
    Yellow = "yellow", Orange = "orange", Green = "green", LightGreen = "light-green", LightRed = "light-red", Red = "red",
});
style_enum!(DrawSize { S = "s", M = "m", L = "l", Xl = "xl" });
style_enum!(DrawFill { None = "none", Semi = "semi", Solid = "solid", Pattern = "pattern" });
style_enum!(
    /// `draw` is the one solid stroke (clean, with a faint hand-drawn wobble); files from before
    /// 0.2.193 may say `solid`, which reads as `draw`.
    DrawDash { Draw = "draw", Dashed = "dashed", Dotted = "dotted" }
);
style_enum!(DrawFont { Draw = "draw", Sans = "sans", Serif = "serif", Mono = "mono" });
style_enum!(TextAlign { Start = "start", Middle = "middle", End = "end" });
style_enum!(GeoKind {
    Rectangle = "rectangle", Ellipse = "ellipse", Triangle = "triangle", Diamond = "diamond", Pentagon = "pentagon",
    Hexagon = "hexagon", Octagon = "octagon", Star = "star", Rhombus = "rhombus", Trapezoid = "trapezoid", Oval = "oval",
    Cloud = "cloud", Heart = "heart", XBox = "x-box", CheckBox = "check-box", ArrowRight = "arrow-right",
    ArrowLeft = "arrow-left", ArrowUp = "arrow-up", ArrowDown = "arrow-down",
});
style_enum!(Arrowhead { None = "none", Arrow = "arrow", Triangle = "triangle", Square = "square", Dot = "dot", Diamond = "diamond", Bar = "bar" });
style_enum!(
    /// A line's path: straight segments or a smooth curve through its points.
    Spline { Line = "line", Cubic = "cubic" }
);

/// Styles shared by the tools and the style panel; each shape keeps the ones it uses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeStyle {
    pub color: DrawColor,
    pub size: DrawSize,
    pub fill: DrawFill,
    pub dash: DrawDash,
    pub font: DrawFont,
    pub align: TextAlign,
    pub vertical_align: TextAlign,
    pub opacity: f64,
    pub geo: GeoKind,
    pub start_head: Arrowhead,
    pub end_head: Arrowhead,
    pub spline: Spline,
}

pub const DEFAULT_STYLE: ShapeStyle = ShapeStyle {
    color: DrawColor::Black,
    size: DrawSize::M,
    fill: DrawFill::None,
    dash: DrawDash::Draw,
    font: DrawFont::Draw,
    align: TextAlign::Middle,
    vertical_align: TextAlign::Middle,
    opacity: 1.,
    geo: GeoKind::Rectangle,
    start_head: Arrowhead::None,
    end_head: Arrowhead::Arrow,
    spline: Spline::Line,
};

/// `strokeWidths[size]`.
pub fn stroke_width(size: DrawSize) -> f64 {
    match size {
        DrawSize::S => 2.,
        DrawSize::M => 3.5,
        DrawSize::L => 5.5,
        DrawSize::Xl => 10.,
    }
}
/// `fontSizes[size]`.
pub fn font_size(size: DrawSize) -> f64 {
    match size {
        DrawSize::S => 18.,
        DrawSize::M => 24.,
        DrawSize::L => 36.,
        DrawSize::Xl => 48.,
    }
}
/// A new sticky note's side.
pub const NOTE_SIZE: f64 = 200.;

/// A binding keeps an arrow end attached to a shape at a normalized anchor.
#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    pub id: String,
    pub nx: f64,
    pub ny: f64,
    pub precise: bool,
}

/// The fields every shape has. TypeScript keeps `fill` and `dash` on every shape even where the
/// type ignores them (`shape_json` then leaves them out), so they are kept here too and switching
/// a shape's type back keeps its style.
/// `link` is a `[[wiki link]]` (kept in that form so renames rewrite it) or a URL.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub id: String,
    pub index: String,
    pub x: f64,
    pub y: f64,
    pub rotation: f64,
    pub opacity: f64,
    pub color: DrawColor,
    pub size: DrawSize,
    pub fill: DrawFill,
    pub dash: DrawDash,
    pub locked: bool,
    /// Enclosing groups, innermost first; empty when ungrouped.
    pub groups: Vec<String>,
    pub frame: Option<String>,
    pub page: Option<String>,
    pub link: Option<String>,
    pub kind: ShapeKind,
}

/// Per-type data.
#[derive(Clone, Debug, PartialEq)]
pub enum ShapeKind {
    /// Freehand ink: x, y, pressure triples relative to x/y.
    Draw {
        points: Vec<f64>,
        pen: bool,
        closed: bool,
    },
    Highlight {
        points: Vec<f64>,
        pen: bool,
    },
    Geo {
        geo: GeoKind,
        w: f64,
        h: f64,
        label: String,
        font: DrawFont,
        align: TextAlign,
        vertical_align: TextAlign,
    },
    /// Straight or arced connector from x/y to x+dx/y+dy; `bend` offsets the middle.
    Arrow {
        dx: f64,
        dy: f64,
        bend: f64,
        start_head: Arrowhead,
        end_head: Arrowhead,
        label: String,
        font: DrawFont,
        start: Option<Binding>,
        end: Option<Binding>,
    },
    /// Polyline (x, y pairs relative to x/y), optionally drawn as a smooth curve.
    Line {
        points: Vec<f64>,
        spline: Spline,
    },
    /// w/h are the laid-out extent; fixed-width text (`auto_size` false) wraps.
    Text {
        text: String,
        w: f64,
        h: f64,
        font: DrawFont,
        align: TextAlign,
        auto_size: bool,
        scale: f64,
    },
    Note {
        text: String,
        w: f64,
        h: f64,
        font: DrawFont,
        align: TextAlign,
        vertical_align: TextAlign,
        scale: f64,
    },
    Frame {
        w: f64,
        h: f64,
        name: String,
    },
    /// `src` is a vault-relative attachment path.
    Image {
        w: f64,
        h: f64,
        src: String,
    },
}

impl ShapeKind {
    /// The record's `type`.
    pub fn type_name(&self) -> &'static str {
        match self {
            ShapeKind::Draw { .. } => "draw",
            ShapeKind::Highlight { .. } => "highlight",
            ShapeKind::Geo { .. } => "geo",
            ShapeKind::Arrow { .. } => "arrow",
            ShapeKind::Line { .. } => "line",
            ShapeKind::Text { .. } => "text",
            ShapeKind::Note { .. } => "note",
            ShapeKind::Frame { .. } => "frame",
            ShapeKind::Image { .. } => "image",
        }
    }
}

impl Shape {
    pub fn type_name(&self) -> &'static str {
        self.kind.type_name()
    }
}

/// Lets serialization take `&[Shape]`, `&[&Shape]` and `&[Arc<Shape>]` alike.
impl AsRef<Shape> for Shape {
    fn as_ref(&self) -> &Shape {
        self
    }
}

/// Pages share the store with shapes so adding, renaming and deleting them undoes like any edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageRecord {
    pub id: String,
    pub index: String,
    pub name: String,
}

impl PageRecord {
    /// `defaultPage`.
    pub fn default_page() -> PageRecord {
        PageRecord { id: DEFAULT_PAGE.0.into(), index: DEFAULT_PAGE.1.into(), name: DEFAULT_PAGE.2.into() }
    }
    pub fn is_default(&self) -> bool {
        (self.id.as_str(), self.index.as_str(), self.name.as_str()) == DEFAULT_PAGE
    }
}

/// `defaultPage`'s id, index and name.
pub const DEFAULT_PAGE: (&str, &str, &str) = ("page", "a0", "Page 1");

// ── Palette ──────────────────────────────────────────────────────────

/// Colors are stored by name and resolved per theme, like tldraw's named styles. The color
/// tables are indexed in [`DrawColor::ALL`] order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub ink: [&'static str; 12],
    pub note: [&'static str; 12],
    pub highlight: [&'static str; 12],
    pub note_text: &'static str,
    pub semi: f64,
    pub frame: &'static str,
    pub frame_fill: &'static str,
    pub selection: &'static str,
    pub background: &'static str,
}

impl Palette {
    pub fn ink(&self, color: DrawColor) -> &'static str {
        self.ink[color as usize]
    }
    pub fn note(&self, color: DrawColor) -> &'static str {
        self.note[color as usize]
    }
    pub fn highlight(&self, color: DrawColor) -> &'static str {
        self.highlight[color as usize]
    }
}

/// `darkPalette`. Highlighter inks are brighter so translucent strokes stay vivid on dark surfaces.
pub const DARK_PALETTE: Palette = Palette {
    ink: [
        "#f1f1f4", "#9aa0b4", "#c8a2f5", "#a371e6", "#5f8ff2", "#6cc2ff", "#f5c451", "#f08a3c", "#3fbf8a", "#7fd67a", "#ff8f8f", "#f0524f",
    ],
    note: [
        "#3a3a44", "#4a4e5c", "#5b4a78", "#4f3a78", "#2f4c86", "#2c5c7c", "#7a6224", "#7a4524", "#255f48", "#3f6a36", "#7a3a3a", "#7a2a2a",
    ],
    highlight: [
        "#ffffff", "#c4cad8", "#e6b8ff", "#c98bff", "#72a7ff", "#72e2ff", "#fff04d", "#ffb04a", "#48f0a0", "#b4ff6a", "#ffa3a3", "#ff6161",
    ],
    note_text: "#f4f4f6",
    semi: 0.24,
    frame: "#8c8fa0",
    frame_fill: "rgba(255,255,255,0.025)",
    selection: "#8b7cf6",
    background: "#0a0b11",
};

// ── JavaScript semantics ─────────────────────────────────────────────

/// `Math.round`: halves round toward +∞ (`Math.round(-2.5)` is -2). `x - floor(x)` is exact.
pub fn js_round(x: f64) -> f64 {
    let r = x.floor();
    if x - r >= 0.5 { r + 1. } else { r }
}

/// Round stored numbers; sub-hundredth precision is invisible and bloats Markdown.
pub fn round(value: f64) -> f64 {
    js_round(value * 100.) / 100.
}
pub fn round_angle(value: f64) -> f64 {
    js_round(value * 10000.) / 10000.
}

/// The UTF-16 length of `s` (JavaScript's `length`).
pub fn utf16_len(s: &str) -> usize {
    if s.is_ascii() { s.len() } else { s.chars().map(char::len_utf16).sum() }
}

/// `s.slice(0, limit)` counted in UTF-16 code units. JavaScript can cut a surrogate pair in
/// half and keep the lone high surrogate, which Rust strings can't hold; that half becomes
/// U+FFFD (one code unit, as `canvas_core::json` also reads a lone surrogate), so the length
/// still matches and a later Rust parse of the Electron-written `"\ud83d"` agrees with it.
pub fn utf16_slice(s: &str, limit: usize) -> std::borrow::Cow<'_, str> {
    if s.len() <= limit {
        return s.into();
    }
    let mut units = 0;
    for (at, c) in s.char_indices() {
        let next = units + c.len_utf16();
        if next > limit {
            return if units < limit { format!("{}\u{fffd}", &s[..at]).into() } else { s[..at].into() };
        }
        units = next;
    }
    s.into()
}

/// JavaScript's `WhiteSpace` and `LineTerminator` characters, which `trim`, `trimStart` and
/// `\s` use (not Rust's `char::is_whitespace`: JavaScript adds U+FEFF and leaves out U+0085).
pub fn js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'
    )
}
pub fn js_trim(s: &str) -> &str {
    s.trim_matches(js_space)
}
pub fn js_trim_start(s: &str) -> &str {
    s.trim_start_matches(js_space)
}

/// Whether `s` starts with `prefix` ignoring ASCII case (a `/^…/i` test without the `u` flag,
/// under which non-ASCII letters never match ASCII ones).
fn starts_with_ignore_case(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

// ── Validation ───────────────────────────────────────────────────────

/// `/^[A-Za-z0-9_-]{1,64}$/`.
pub fn valid_id(value: &str) -> bool {
    (1..=64).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
/// `/^[a-zA-Z][0-9A-Za-z]{0,63}$/`.
pub fn valid_index(value: &str) -> bool {
    (1..=64).contains(&value.len()) && value.as_bytes()[0].is_ascii_alphabetic() && value.bytes().all(|b| b.is_ascii_alphanumeric())
}
fn id_value(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str).filter(|id| valid_id(id))
}

/// `/^(https?|mailto|obsidian|zotero):/i`.
fn url_link(value: &str) -> bool {
    ["http:", "https:", "mailto:", "obsidian:", "zotero:"].iter().any(|scheme| starts_with_ignore_case(value, scheme))
}
/// `/^\[\[[^\[\]\n|]+(?:\|[^\[\]\n]*)?\]\]$/`.
fn wiki_link(value: &str) -> bool {
    let Some(inner) = value.strip_prefix("[[").and_then(|rest| rest.strip_suffix("]]")) else { return false };
    let (target, label) = match inner.split_once('|') {
        Some((target, label)) => (target, Some(label)),
        None => (inner, None),
    };
    !target.is_empty() && !target.contains(['[', ']', '\n']) && label.is_none_or(|label| !label.contains(['[', ']', '\n']))
}
/// `validLink`: a `[[wiki link]]` or a URL with a known scheme, at most 2048 UTF-16 units.
pub fn valid_link(value: &str) -> bool {
    utf16_len(value) <= 2048 && (wiki_link(value) || url_link(value))
}

/// `linkFromInput`: normalizes typed input; URLs stay as they are, anything else becomes a
/// `[[wiki link]]`.
pub fn link_from_input(input: &str) -> Option<String> {
    let value = js_trim(input);
    if value.is_empty() {
        return None;
    }
    if url_link(value) {
        return Some(utf16_slice(value, 2048).into_owned());
    }
    let inner = value.strip_prefix("[[").unwrap_or(value);
    let inner = inner.strip_suffix("]]").unwrap_or(inner);
    let inner: String = inner.chars().filter(|c| !matches!(c, '[' | ']' | '\n')).collect();
    let inner = js_trim(&inner);
    (!inner.is_empty()).then(|| format!("[[{inner}]]"))
}

/// `encodeURIComponent`: UTF-8 percent-encoding of everything but `A–Z a–z 0–9 - _ . ! ~ * ' ( )`.
pub fn encode_uri_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// `linkTarget`: the address a link opens, `brain-note:` for wiki links, else the URL itself.
pub fn link_target(link: &str) -> String {
    if link.starts_with("[[") {
        // `link.slice(2, -2)`; a link this short has nothing between the brackets.
        let inner = link.get(2..link.len().saturating_sub(2).max(2)).unwrap_or("");
        format!("brain-note:{}", encode_uri_component(inner.split('|').next().unwrap_or("")))
    } else {
        link.to_owned()
    }
}

/// `byIndex`: z-order by index, then id. JavaScript compares UTF-16 code units; ids and indices
/// are ASCII, where byte order is the same.
pub fn by_index(a: &Shape, b: &Shape) -> Ordering {
    a.index.cmp(&b.index).then_with(|| a.id.cmp(&b.id))
}

/// `newShapeId(prefix)`: the prefix and nine random characters of the id alphabet. Ids only need
/// to be unique, so a per-process random hasher over a counter and the clock stands in for
/// `crypto.getRandomValues`.
pub fn new_shape_id(prefix: &str) -> String {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::LazyLock;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    static STATE: LazyLock<std::collections::hash_map::RandomState> = LazyLock::new(Default::default);
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    const ALPHABET: &[u8; 64] = b"abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-_";
    let mut hasher = STATE.build_hasher();
    hasher.write_u64(COUNTER.fetch_add(1, Relaxed));
    hasher.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
    let mut bits = hasher.finish();
    let mut id = String::with_capacity(prefix.len() + 9);
    id.push_str(prefix);
    for _ in 0..9 {
        id.push(ALPHABET[(bits & 63) as usize] as char);
        bits >>= 6;
    }
    id
}

/// `textField`: the field holding a shape's editable text.
pub fn text_field(shape: &Shape) -> Option<&'static str> {
    match shape.kind {
        ShapeKind::Text { .. } | ShapeKind::Note { .. } => Some("text"),
        ShapeKind::Geo { .. } | ShapeKind::Arrow { .. } => Some("label"),
        ShapeKind::Frame { .. } => Some("name"),
        _ => None,
    }
}
/// `shapeText`: the shape's editable text, or `""`.
pub fn shape_text(shape: &Shape) -> &str {
    match &shape.kind {
        ShapeKind::Text { text, .. } | ShapeKind::Note { text, .. } => text,
        ShapeKind::Geo { label, .. } | ShapeKind::Arrow { label, .. } => label,
        ShapeKind::Frame { name, .. } => name,
        _ => "",
    }
}

// ── Compact ink ──────────────────────────────────────────────────────

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `ToInt16` for the integral (or NaN) deltas `setInt16` receives.
fn to_int16(value: f64) -> i16 {
    if value.is_finite() { (value as i64) as i16 } else { 0 }
}

/// `encodePoints`: freehand points packed into base64 like tldraw's. Per point, x and y as
/// little-endian Int16 deltas in tenths of a unit, then pressure as a byte (5 bytes against ~18
/// characters of JSON). `None` when a step exceeds the Int16 range; those strokes stay plain
/// arrays. A trailing partial triple is ignored (TypeScript would throw; parsed shapes never
/// have one).
pub fn encode_points(points: &[f64]) -> Option<String> {
    let count = points.len() / 3;
    let mut bytes = Vec::with_capacity(count * 5);
    let (mut x, mut y) = (0., 0.);
    for point in points.chunks_exact(3) {
        let (nx, ny) = (js_round(point[0] * 10.), js_round(point[1] * 10.));
        let (dx, dy): (f64, f64) = (nx - x, ny - y);
        if dx < -32768. || dx > 32767. || dy < -32768. || dy > 32767. {
            return None;
        }
        bytes.extend_from_slice(&to_int16(dx).to_le_bytes());
        bytes.extend_from_slice(&to_int16(dy).to_le_bytes());
        // `Math.max(0, Math.min(255, Math.round(p * 255)))`, stored by a Uint8Array (NaN → 0).
        let pressure = js_round(point[2] * 255.).clamp(0., 255.);
        bytes.push(if pressure.is_nan() { 0 } else { pressure as u8 });
        x = nx;
        y = ny;
    }
    let mut out = String::with_capacity(4 + bytes.len().div_ceil(3) * 4);
    out.push_str("b64:");
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= chunk.len() { BASE64[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    Some(out)
}

/// `atob`: the forgiving-base64 decode of the HTML standard. ASCII whitespace is skipped, one or
/// two trailing `=` are allowed when the length is a multiple of four, padding may be missing,
/// and leftover bits are dropped; anything else throws (here: `None`).
fn atob(value: &str) -> Option<Vec<u8>> {
    let mut data: Vec<u8> = value.bytes().filter(|b| !matches!(b, b'\t' | b'\n' | b'\x0c' | b'\r' | b' ')).collect();
    if data.len() % 4 == 0 {
        if data.last() == Some(&b'=') {
            data.pop();
            if data.last() == Some(&b'=') {
                data.pop();
            }
        }
    }
    if data.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(data.len() * 3 / 4);
    let (mut buffer, mut bits) = (0u32, 0);
    for byte in data {
        let digit = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        buffer = (buffer << 6 | digit as u32) & 0xffffff;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Some(out)
}

/// `decodePoints`: reads `b64:` ink back. `None` for anything else, malformed base64, or a byte
/// count that isn't a whole number of points.
pub fn decode_points(value: &str) -> Option<Vec<f64>> {
    let data = value.strip_prefix("b64:")?;
    if utf16_len(value) > 4_000_000 {
        return None;
    }
    let bytes = atob(data)?;
    if bytes.is_empty() || bytes.len() % 5 != 0 {
        return None;
    }
    let mut points = Vec::with_capacity(bytes.len() / 5 * 3);
    let (mut x, mut y) = (0i64, 0i64);
    for point in bytes.chunks_exact(5) {
        x += i16::from_le_bytes([point[0], point[1]]) as i64;
        y += i16::from_le_bytes([point[2], point[3]]) as i64;
        points.extend([x as f64 / 10., y as f64 / 10., js_round(point[4] as f64 / 255. * 100.) / 100.]);
    }
    Some(points)
}

// ── Parsing ──────────────────────────────────────────────────────────

/// A finite number within ±10⁷.
fn coordinate(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64).filter(|v| v.is_finite() && v.abs() <= 1e7)
}
fn extent(value: Option<&Value>) -> Option<f64> {
    coordinate(value).filter(|v| *v >= 0.)
}
/// `text(value, limit)`: a string cut to `limit` UTF-16 units, else `""`.
fn text(value: Option<&Value>, limit: usize) -> String {
    value.and_then(Value::as_str).map(|s| utf16_slice(s, limit).into_owned()).unwrap_or_default()
}
/// `points(value, stride, minimum)`: a coordinate list of whole strides.
fn points(value: Option<&Value>, stride: usize, minimum: usize) -> Option<Vec<f64>> {
    let items = value?.as_array()?;
    if items.len() < minimum || items.len() % stride != 0 || items.len() > 600_000 {
        return None;
    }
    items.iter().map(|item| coordinate(Some(item))).collect()
}
fn binding(value: Option<&Value>) -> Option<Binding> {
    let record = value?.as_object()?;
    let id = id_value(record.get("id"))?;
    let nx = record.get("nx").and_then(Value::as_f64).filter(|v| v.is_finite())?;
    let ny = record.get("ny").and_then(Value::as_f64).filter(|v| v.is_finite())?;
    Some(Binding {
        id: id.to_owned(),
        nx: nx.clamp(0., 1.),
        ny: ny.clamp(0., 1.),
        precise: record.get("precise") == Some(&Value::Bool(true)),
    })
}
/// `/^[a-z][a-z\d+.-]*:|^\/|(^|\/)\.\.?(\/|$)/i`: a URL, an absolute path or a `.`/`..` segment.
fn unsafe_src(src: &str) -> bool {
    let bytes = src.as_bytes();
    let scheme = bytes.first().is_some_and(u8::is_ascii_alphabetic)
        && bytes.iter().position(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))).is_some_and(|at| bytes[at] == b':');
    scheme || src.starts_with('/') || src.split('/').any(|segment| segment == "." || segment == "..")
}

/// `parseShape`: validates untrusted file data. `None` for records this version cannot draw.
/// Records from the first increment (`rect`, `ellipse`, two-point `line`) are upgraded.
pub fn parse_shape(value: &Value) -> Option<Shape> {
    let record = value.as_object()?;
    let get = |key: &str| record.get(key);
    let id = id_value(get("id"))?;
    let index = get("index").and_then(Value::as_str).filter(|index| valid_index(index))?;
    let (x, y) = (coordinate(get("x"))?, coordinate(get("y"))?);
    let color = get("color").and_then(Value::as_str).and_then(DrawColor::parse)?;
    let size = get("size").and_then(Value::as_str).and_then(DrawSize::parse)?;
    let groups = get("groups")
        .and_then(Value::as_array)
        .filter(|groups| groups.len() <= 32)
        .and_then(|groups| groups.iter().map(|group| id_value(Some(group)).map(str::to_owned)).collect::<Option<Vec<_>>>())
        .unwrap_or_default();
    let font = DrawFont::pick(get("font"), DrawFont::Draw);
    let align = TextAlign::pick(get("align"), TextAlign::Middle);
    let vertical_align = TextAlign::pick(get("verticalAlign"), TextAlign::Middle);
    let scale = get("scale").and_then(Value::as_f64).filter(|s| *s > 0.05 && *s < 50.).unwrap_or(1.);
    // `points(ink, 3, 3)`, where packed ink is decoded first (always whole, finite triples).
    let ink = || match get("points") {
        Some(Value::String(packed)) => decode_points(packed).filter(|p| p.len() <= 600_000 && p.iter().all(|v| v.abs() <= 1e7)),
        other => points(other, 3, 3),
    };
    let mut rotation = coordinate(get("rotation")).map_or(0., |r| r % (std::f64::consts::PI * 2.));
    let kind = match get("type").and_then(Value::as_str)? {
        kind @ ("draw" | "highlight") => {
            let ink = ink()?;
            let pen = get("pen") == Some(&Value::Bool(true));
            if kind == "draw" {
                ShapeKind::Draw { points: ink, pen, closed: get("closed") == Some(&Value::Bool(true)) }
            } else {
                ShapeKind::Highlight { points: ink, pen }
            }
        }
        kind @ ("rect" | "ellipse" | "geo") => {
            let (w, h) = (extent(get("w"))?, extent(get("h"))?);
            let geo = match kind {
                "geo" => GeoKind::pick(get("geo"), GeoKind::Rectangle),
                "rect" => GeoKind::Rectangle,
                _ => GeoKind::Ellipse,
            };
            ShapeKind::Geo { geo, w, h, label: text(get("label"), 100_000), font, align, vertical_align }
        }
        "arrow" => {
            let (dx, dy) = (coordinate(get("dx"))?, coordinate(get("dy"))?);
            rotation = 0.;
            ShapeKind::Arrow {
                dx,
                dy,
                bend: coordinate(get("bend")).unwrap_or(0.),
                start_head: Arrowhead::pick(get("startHead"), Arrowhead::None),
                end_head: Arrowhead::pick(get("endHead"), Arrowhead::Arrow),
                label: text(get("label"), 100_000),
                font,
                start: binding(get("start")),
                end: binding(get("end")),
            }
        }
        "line" => {
            let line = points(get("points"), 2, 4).or_else(|| Some(vec![0., 0., coordinate(get("dx"))?, coordinate(get("dy"))?]))?;
            ShapeKind::Line {
                points: line,
                spline: if get("spline").and_then(Value::as_str) == Some("cubic") { Spline::Cubic } else { Spline::Line },
            }
        }
        "text" => {
            let text = get("text").and_then(Value::as_str)?;
            let (w, h) = (extent(get("w"))?, extent(get("h"))?);
            ShapeKind::Text {
                text: utf16_slice(text, 100_000).into_owned(),
                w,
                h,
                font,
                align: TextAlign::pick(get("align"), TextAlign::Start),
                auto_size: get("autoSize") != Some(&Value::Bool(false)),
                scale,
            }
        }
        "note" => {
            let (w, h) = (extent(get("w"))?, extent(get("h"))?);
            ShapeKind::Note { text: text(get("text"), 100_000), w, h, font, align, vertical_align, scale }
        }
        "frame" => ShapeKind::Frame { w: extent(get("w"))?, h: extent(get("h"))?, name: text(get("name"), 200) },
        "image" => {
            let (w, h) = (extent(get("w"))?, extent(get("h"))?);
            let src = get("src").and_then(Value::as_str).filter(|src| utf16_len(src) <= 1024 && !unsafe_src(src))?;
            ShapeKind::Image { w, h, src: src.to_owned() }
        }
        _ => return None,
    };
    let dash = match get("dash").and_then(Value::as_str) {
        Some("solid") => DrawDash::Draw,
        _ => DrawDash::pick(get("dash"), DrawDash::Draw),
    };
    Some(Shape {
        id: id.to_owned(),
        index: index.to_owned(),
        x,
        y,
        rotation,
        opacity: get("opacity").and_then(Value::as_f64).filter(|o| (0.1..=1.).contains(o)).unwrap_or(1.),
        color,
        size,
        fill: DrawFill::pick(get("fill"), DrawFill::None),
        dash,
        locked: get("locked") == Some(&Value::Bool(true)),
        groups,
        frame: id_value(get("frame")).map(str::to_owned),
        page: id_value(get("page")).map(str::to_owned),
        link: get("link").and_then(Value::as_str).filter(|link| valid_link(link)).map(str::to_owned),
        kind,
    })
}

// ── Canonical JSON ───────────────────────────────────────────────────

fn numbers(points: &[f64]) -> Value {
    Value::Array(points.iter().map(|p| Value::Number(*p)).collect())
}
fn ink_value(points: &[f64]) -> Value {
    encode_points(points).map_or_else(|| numbers(points), Value::String)
}
fn binding_value(binding: &Binding) -> Value {
    let mut map = Map::new();
    map.insert("id", binding.id.as_str().into());
    map.insert("nx", binding.nx.into());
    map.insert("ny", binding.ny.into());
    map.insert("precise", binding.precise.into());
    map.into()
}

/// `shapeJson`: canonical JSON for a shape. Fixed key order, with defaults and styles the type
/// ignores omitted, so identical drawings always serialize to identical bytes.
pub fn shape_json(shape: &Shape) -> String {
    let mut out = Map::new();
    let mut put = |key: &str, value: Value| out.insert(key, value);
    put("id", shape.id.as_str().into());
    put("type", shape.type_name().into());
    put("index", shape.index.as_str().into());
    put("x", shape.x.into());
    put("y", shape.y.into());
    // `if (shape.rotation)`: NaN and ±0 are falsy.
    if shape.rotation != 0. && !shape.rotation.is_nan() {
        put("rotation", shape.rotation.into());
    }
    if shape.opacity != 1. {
        put("opacity", shape.opacity.into());
    }
    put("color", shape.color.as_str().into());
    put("size", shape.size.as_str().into());
    let kind = &shape.kind;
    if matches!(kind, ShapeKind::Draw { .. } | ShapeKind::Geo { .. }) {
        put("fill", shape.fill.as_str().into());
    }
    if matches!(kind, ShapeKind::Draw { .. } | ShapeKind::Geo { .. } | ShapeKind::Arrow { .. } | ShapeKind::Line { .. }) {
        put("dash", shape.dash.as_str().into());
    }
    match kind {
        ShapeKind::Draw { points, pen, closed } => {
            put("pen", (*pen).into());
            if *closed {
                put("closed", true.into());
            }
            put("points", ink_value(points));
        }
        ShapeKind::Highlight { points, pen } => {
            put("pen", (*pen).into());
            put("points", ink_value(points));
        }
        ShapeKind::Geo { geo, w, h, label, font, align, vertical_align } => {
            put("geo", geo.as_str().into());
            put("w", (*w).into());
            put("h", (*h).into());
            put("font", font.as_str().into());
            put("align", align.as_str().into());
            put("verticalAlign", vertical_align.as_str().into());
            put("label", label.as_str().into());
        }
        ShapeKind::Arrow { dx, dy, bend, start_head, end_head, label, font, start, end } => {
            put("dx", (*dx).into());
            put("dy", (*dy).into());
            put("bend", (*bend).into());
            put("startHead", start_head.as_str().into());
            put("endHead", end_head.as_str().into());
            put("font", font.as_str().into());
            put("label", label.as_str().into());
            if let Some(start) = start {
                put("start", binding_value(start));
            }
            if let Some(end) = end {
                put("end", binding_value(end));
            }
        }
        ShapeKind::Line { points, spline } => {
            put("spline", spline.as_str().into());
            put("points", numbers(points));
        }
        ShapeKind::Text { text, w, h, font, align, auto_size, scale } => {
            put("w", (*w).into());
            put("h", (*h).into());
            put("font", font.as_str().into());
            put("align", align.as_str().into());
            put("autoSize", (*auto_size).into());
            put("scale", (*scale).into());
            put("text", text.as_str().into());
        }
        ShapeKind::Note { text, w, h, font, align, vertical_align, scale } => {
            put("w", (*w).into());
            put("h", (*h).into());
            put("font", font.as_str().into());
            put("align", align.as_str().into());
            put("verticalAlign", vertical_align.as_str().into());
            put("scale", (*scale).into());
            put("text", text.as_str().into());
        }
        ShapeKind::Frame { w, h, name } => {
            put("w", (*w).into());
            put("h", (*h).into());
            put("name", name.as_str().into());
        }
        ShapeKind::Image { w, h, src } => {
            put("w", (*w).into());
            put("h", (*h).into());
            put("src", src.as_str().into());
        }
    }
    if shape.locked {
        put("locked", true.into());
    }
    if !shape.groups.is_empty() {
        put("groups", Value::Array(shape.groups.iter().map(|g| g.as_str().into()).collect()));
    }
    // `if (shape.frame)`: an empty string is falsy.
    for (key, value) in [("frame", &shape.frame), ("page", &shape.page), ("link", &shape.link)] {
        if let Some(value) = value.as_deref().filter(|v| !v.is_empty()) {
            put(key, value.into());
        }
    }
    json::stringify(&Value::Object(out))
}
