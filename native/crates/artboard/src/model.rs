//! Board items (`src/artboard/model.ts`), with the pieces of the drawings'
//! model they share (`src/drawings/model.ts`: colours, sizes, dashes, ink
//! widths, ids, z keys, rounding and the packed point encoding).
//!
//! Every item but a group places a centred local box with `x`/`y` (centre), a
//! uniform `scale`, a `rotation` and optional mirroring: world =
//! translate(x, y) · rotate(rotation) · scale(scale × flip). Groups hold no
//! transform; their box is their members' bounds plus padding. `z` is a
//! fractional key for painting order; `added` counts insertions for "arrange
//! by time added".

use crate::geometry::Rect;
use crate::js;
use base64::Engine as _;
use canvas_core::json::{self, Value};
use std::sync::{Arc, OnceLock};

/// `drawColors`, in the drawings' order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DrawColor {
    Black,
    Grey,
    LightViolet,
    Violet,
    Blue,
    LightBlue,
    Yellow,
    Orange,
    Green,
    LightGreen,
    LightRed,
    Red,
}

impl DrawColor {
    pub const ALL: [DrawColor; 12] = [
        DrawColor::Black,
        DrawColor::Grey,
        DrawColor::LightViolet,
        DrawColor::Violet,
        DrawColor::Blue,
        DrawColor::LightBlue,
        DrawColor::Yellow,
        DrawColor::Orange,
        DrawColor::Green,
        DrawColor::LightGreen,
        DrawColor::LightRed,
        DrawColor::Red,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            DrawColor::Black => "black",
            DrawColor::Grey => "grey",
            DrawColor::LightViolet => "light-violet",
            DrawColor::Violet => "violet",
            DrawColor::Blue => "blue",
            DrawColor::LightBlue => "light-blue",
            DrawColor::Yellow => "yellow",
            DrawColor::Orange => "orange",
            DrawColor::Green => "green",
            DrawColor::LightGreen => "light-green",
            DrawColor::LightRed => "light-red",
            DrawColor::Red => "red",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == value)
    }
    /// The drawings' dark palette (`darkPalette.note`): note and group fills.
    pub fn note_fill(self) -> u32 {
        match self {
            DrawColor::Black => 0x3a3a44,
            DrawColor::Grey => 0x4a4e5c,
            DrawColor::LightViolet => 0x5b4a78,
            DrawColor::Violet => 0x4f3a78,
            DrawColor::Blue => 0x2f4c86,
            DrawColor::LightBlue => 0x2c5c7c,
            DrawColor::Yellow => 0x7a6224,
            DrawColor::Orange => 0x7a4524,
            DrawColor::Green => 0x255f48,
            DrawColor::LightGreen => 0x3f6a36,
            DrawColor::LightRed => 0x7a3a3a,
            DrawColor::Red => 0x7a2a2a,
        }
    }
    /// `darkPalette.ink`: stroke colours.
    pub fn ink(self) -> u32 {
        match self {
            DrawColor::Black => 0xf1f1f4,
            DrawColor::Grey => 0x9aa0b4,
            DrawColor::LightViolet => 0xc8a2f5,
            DrawColor::Violet => 0xa371e6,
            DrawColor::Blue => 0x5f8ff2,
            DrawColor::LightBlue => 0x6cc2ff,
            DrawColor::Yellow => 0xf5c451,
            DrawColor::Orange => 0xf08a3c,
            DrawColor::Green => 0x3fbf8a,
            DrawColor::LightGreen => 0x7fd67a,
            DrawColor::LightRed => 0xff8f8f,
            DrawColor::Red => 0xf0524f,
        }
    }
}

/// `drawSizes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DrawSize {
    S,
    M,
    L,
    Xl,
}

impl DrawSize {
    pub const ALL: [DrawSize; 4] = [DrawSize::S, DrawSize::M, DrawSize::L, DrawSize::Xl];
    pub fn as_str(self) -> &'static str {
        match self {
            DrawSize::S => "s",
            DrawSize::M => "m",
            DrawSize::L => "l",
            DrawSize::Xl => "xl",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == value)
    }
    /// `strokeWidths`.
    pub fn stroke_width(self) -> f64 {
        match self {
            DrawSize::S => 2.,
            DrawSize::M => 3.5,
            DrawSize::L => 5.5,
            DrawSize::Xl => 10.,
        }
    }
}

/// `drawDashes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DrawDash {
    Draw,
    Dashed,
    Dotted,
}

impl DrawDash {
    pub const ALL: [DrawDash; 3] = [DrawDash::Draw, DrawDash::Dashed, DrawDash::Dotted];
    pub fn as_str(self) -> &'static str {
        match self {
            DrawDash::Draw => "draw",
            DrawDash::Dashed => "dashed",
            DrawDash::Dotted => "dotted",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == value)
    }
}

/// A crop: the visible region in image pixels, `[x, y, w, h]`.
pub type Crop = [f64; 4];

/// `groupPadding`, `noteWrap`, `noteMargins`.
pub const GROUP_PADDING: f64 = 10.;
pub const NOTE_WRAP: f64 = 800.;
pub const NOTE_MARGIN_COMFORTABLE: f64 = 16.;
pub const NOTE_MARGIN_COMPACT: f64 = 4.;
/// The note font: the drawings' sans at size `s` (`fontSizes.s`), 18 units.
pub const NOTE_FONT_SIZE: f64 = 18.;

/// An image: `src` is `[[path]]` (so renames rewrite it), `w`/`h` the natural size.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub src: String,
    pub w: f64,
    pub h: f64,
    pub crop: Option<Crop>,
    pub gray: bool,
    pub pixel: bool,
}

/// Markdown text on a card; `w`/`h` are the laid-out size and `fixed` keeps
/// `w` as the wrap width. `color` `None` is the file's `"none"`.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub text: String,
    pub w: f64,
    pub h: f64,
    pub fixed: bool,
    pub compact: bool,
    pub color: Option<DrawColor>,
}

/// Freehand ink: x, y, pressure triples around the item's centre.
#[derive(Clone, Debug)]
pub struct Stroke {
    pub points: Arc<[f64]>,
    pub color: DrawColor,
    pub size: DrawSize,
    pub dash: DrawDash,
    /// `strokeBox`'s cache (the points never change after construction).
    pub(crate) extent: OnceLock<Rect>,
}

impl Stroke {
    pub fn new(points: impl Into<Arc<[f64]>>, color: DrawColor, size: DrawSize, dash: DrawDash) -> Self {
        Stroke { points: points.into(), color, size, dash, extent: OnceLock::new() }
    }
}

impl PartialEq for Stroke {
    fn eq(&self, other: &Self) -> bool {
        self.points == other.points && self.color == other.color && self.size == other.size && self.dash == other.dash
    }
}

/// A closed group selects as one unit; double-click reaches inside. An open
/// group lets members be picked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub name: Option<String>,
    pub color: Option<DrawColor>,
    pub open: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Image(Image),
    Note(Note),
    Stroke(Stroke),
    Group(Group),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemType {
    Image,
    Note,
    Stroke,
    Group,
}

impl ItemType {
    pub fn as_str(self) -> &'static str {
        match self {
            ItemType::Image => "image",
            ItemType::Note => "note",
            ItemType::Stroke => "stroke",
            ItemType::Group => "group",
        }
    }
}

/// A board item (`BoardItem`).
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    pub z: String,
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub rotation: f64,
    pub opacity: f64,
    pub flip_x: bool,
    pub flip_y: bool,
    pub locked: bool,
    pub parent: Option<String>,
    pub added: f64,
    pub kind: Kind,
}

impl Item {
    pub fn new(id: impl Into<String>, z: impl Into<String>, kind: Kind) -> Self {
        Item {
            id: id.into(),
            z: z.into(),
            x: 0.,
            y: 0.,
            scale: 1.,
            rotation: 0.,
            opacity: 1.,
            flip_x: false,
            flip_y: false,
            locked: false,
            parent: None,
            added: 0.,
            kind,
        }
    }
    pub fn item_type(&self) -> ItemType {
        match self.kind {
            Kind::Image(_) => ItemType::Image,
            Kind::Note(_) => ItemType::Note,
            Kind::Stroke(_) => ItemType::Stroke,
            Kind::Group(_) => ItemType::Group,
        }
    }
    pub fn is_group(&self) -> bool {
        matches!(self.kind, Kind::Group(_))
    }
    pub fn image(&self) -> Option<&Image> {
        match &self.kind {
            Kind::Image(image) => Some(image),
            _ => None,
        }
    }
    pub fn image_mut(&mut self) -> Option<&mut Image> {
        match &mut self.kind {
            Kind::Image(image) => Some(image),
            _ => None,
        }
    }
    pub fn note(&self) -> Option<&Note> {
        match &self.kind {
            Kind::Note(note) => Some(note),
            _ => None,
        }
    }
    pub fn note_mut(&mut self) -> Option<&mut Note> {
        match &mut self.kind {
            Kind::Note(note) => Some(note),
            _ => None,
        }
    }
    pub fn stroke(&self) -> Option<&Stroke> {
        match &self.kind {
            Kind::Stroke(stroke) => Some(stroke),
            _ => None,
        }
    }
    pub fn group(&self) -> Option<&Group> {
        match &self.kind {
            Kind::Group(group) => Some(group),
            _ => None,
        }
    }
    pub fn group_mut(&mut self) -> Option<&mut Group> {
        match &mut self.kind {
            Kind::Group(group) => Some(group),
            _ => None,
        }
    }
}

// ── Drawings' shared helpers ─────────────────────────────────────────────

/// `validId`: `^[A-Za-z0-9_-]{1,64}$`.
pub fn valid_id(value: &str) -> bool {
    (1..=64).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `validIndex`: `^[a-zA-Z][0-9A-Za-z]{0,63}$`.
pub fn valid_index(value: &str) -> bool {
    let bytes = value.as_bytes();
    (1..=64).contains(&bytes.len()) && bytes[0].is_ascii_alphabetic() && bytes.iter().all(u8::is_ascii_alphanumeric)
}

/// `round`: hundredths, as `Math.round(value * 100) / 100`.
pub fn round(value: f64) -> f64 {
    js::round(value * 100.) / 100.
}

/// `roundAngle`: ten-thousandths of a radian.
pub fn round_angle(value: f64) -> f64 {
    js::round(value * 10000.) / 10000.
}

/// `encodePoints`: per point, x and y as little-endian Int16 deltas in tenths
/// of a unit, then pressure as a byte, in base64 after `b64:`. `None` when a
/// step exceeds the Int16 range (the stroke stays a plain array).
pub fn encode_points(points: &[f64]) -> Option<String> {
    let count = points.len() / 3;
    let mut bytes = Vec::with_capacity(count * 5);
    let (mut x, mut y) = (0., 0.);
    for i in 0..count {
        let nx = js::round(points[i * 3] * 10.);
        let ny = js::round(points[i * 3 + 1] * 10.);
        let (dx, dy) = (nx - x, ny - y);
        if !(-32768. ..=32767.).contains(&dx) || !(-32768. ..=32767.).contains(&dy) {
            return None;
        }
        bytes.extend_from_slice(&(dx as i16).to_le_bytes());
        bytes.extend_from_slice(&(dy as i16).to_le_bytes());
        let pressure = points.get(i * 3 + 2).copied().unwrap_or(0.5);
        bytes.push(js::round(pressure * 255.).clamp(0., 255.) as u8);
        x = nx;
        y = ny;
    }
    Some(format!("b64:{}", base64::engine::general_purpose::STANDARD.encode(&bytes)))
}

/// `atob`'s forgiving decoding: ASCII white space ignored, padding optional,
/// stray trailing bits dropped.
fn forgiving_base64(text: &str) -> Option<Vec<u8>> {
    use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
    const ENGINE: GeneralPurpose = GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true).with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    let compact: String = text.chars().filter(|c| !matches!(c, ' ' | '\t' | '\n' | '\x0c' | '\r')).collect();
    if compact.len() % 4 == 1 {
        return None;
    }
    ENGINE.decode(compact.trim_end_matches('=')).ok()
}

/// `decodePoints`.
pub fn decode_points(value: &str) -> Option<Vec<f64>> {
    let packed = value.strip_prefix("b64:")?;
    if value.len() > 4_000_000 {
        return None;
    }
    let bytes = forgiving_base64(packed)?;
    if bytes.is_empty() || bytes.len() % 5 != 0 {
        return None;
    }
    let mut points = Vec::with_capacity(bytes.len() / 5 * 3);
    let (mut x, mut y) = (0i64, 0i64);
    for chunk in bytes.as_chunks::<5>().0 {
        x += i16::from_le_bytes([chunk[0], chunk[1]]) as i64;
        y += i16::from_le_bytes([chunk[2], chunk[3]]) as i64;
        points.extend([x as f64 / 10., y as f64 / 10., js::round(chunk[4] as f64 / 255. * 100.) / 100.]);
    }
    Some(points)
}

// ── Items ────────────────────────────────────────────────────────────────

fn coordinate(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64).filter(|v| v.is_finite() && v.abs() <= 1e7)
}
fn positive(value: Option<&Value>) -> Option<f64> {
    coordinate(value).filter(|v| *v > 0.)
}
fn flag(record: &json::Map, key: &str) -> bool {
    record.get(key).and_then(Value::as_bool) == Some(true)
}

/// `imagePath`: `[[path]]` (as stored) to the vault path; also accepts a bare path.
pub fn image_path(src: &str) -> String {
    let inner = match src.strip_prefix("[[").and_then(|s| s.strip_suffix("]]")) {
        Some(inner) if src.len() >= 4 => inner.split('|').next().unwrap_or(""),
        _ => src,
    };
    js::trim(inner.trim_start_matches('/')).to_owned()
}

/// `imageName`: the file name.
pub fn image_name(src: &str) -> String {
    let path = image_path(src);
    path.rsplit('/').next().unwrap_or(&path).to_owned()
}

/// `clampCrop`: keeps a crop inside the image and at least one pixel in size.
pub fn clamp_crop([x, y, w, h]: Crop, iw: f64, ih: f64) -> Crop {
    let w = w.max(iw.min(1.)).min(iw);
    let h = h.max(ih.min(1.)).min(ih);
    let x = x.max(0.).min(iw - w);
    let y = y.max(0.).min(ih - h);
    [x, y, w, h]
}

/// `cropOf`: the crop, or the whole image.
pub fn crop_of(image: &Image) -> Crop {
    image.crop.unwrap_or([0., 0., image.w, image.h])
}

/// `parseItem`: validates untrusted file data; `None` for records this
/// version can't use (the format keeps those as they are).
pub fn parse_item(value: &Value) -> Option<Item> {
    let record = value.as_object()?;
    let id = record.get("id")?.as_str().filter(|s| valid_id(s))?;
    let z = record.get("z")?.as_str().filter(|s| valid_index(s))?;
    let mut item = Item::new(id, z, Kind::Group(Group::default()));
    item.x = coordinate(record.get("x")).unwrap_or(0.);
    item.y = coordinate(record.get("y")).unwrap_or(0.);
    item.scale = positive(record.get("scale")).map_or(1., |s| s.clamp(1e-4, 1e5));
    item.rotation = coordinate(record.get("rotation")).unwrap_or(0.);
    item.opacity = record.get("opacity").and_then(Value::as_f64).filter(|o| o.is_finite()).map_or(1., |o| o.clamp(0., 1.));
    item.added = record.get("added").and_then(Value::as_f64).filter(|a| a.is_finite() && a.fract() == 0. && *a >= 0.).unwrap_or(0.);
    item.flip_x = flag(record, "flipX");
    item.flip_y = flag(record, "flipY");
    item.locked = flag(record, "locked");
    item.parent = record.get("parent").and_then(Value::as_str).filter(|p| valid_id(p) && *p != id).map(str::to_owned);
    item.kind = match record.get("type")?.as_str()? {
        "image" => {
            let src = record.get("src")?.as_str()?;
            if image_path(src).is_empty() {
                return None;
            }
            let (w, h) = (positive(record.get("w"))?, positive(record.get("h"))?);
            let crop = record.get("crop").and_then(Value::as_array).filter(|c| c.len() == 4).and_then(|c| {
                let values: Vec<f64> = c.iter().map(|v| coordinate(Some(v))).collect::<Option<_>>()?;
                (values[2] > 0. && values[3] > 0.).then(|| clamp_crop([values[0], values[1], values[2], values[3]], w, h))
            });
            Kind::Image(Image {
                src: js::slice_units(src, 2048).to_owned(),
                w,
                h,
                crop,
                gray: flag(record, "gray"),
                pixel: flag(record, "pixel"),
            })
        }
        "note" => Kind::Note(Note {
            text: record.get("text").and_then(Value::as_str).map_or(String::new(), |t| js::slice_units(t, 100_000).to_owned()),
            w: positive(record.get("w")).unwrap_or(200.),
            h: positive(record.get("h")).unwrap_or(40.),
            fixed: flag(record, "fixed"),
            compact: flag(record, "compact"),
            color: record.get("color").and_then(Value::as_str).and_then(DrawColor::parse),
        }),
        "stroke" => {
            let points = match record.get("points")? {
                Value::String(packed) => decode_points(packed),
                Value::Array(values) if values.len() % 3 == 0 => values.iter().map(|v| coordinate(Some(v))).collect::<Option<Vec<f64>>>(),
                _ => None,
            }?;
            if points.is_empty() || points.len() > 600_000 {
                return None;
            }
            let pick = |key: &str| record.get(key).and_then(Value::as_str);
            Kind::Stroke(Stroke::new(
                points,
                pick("color").and_then(DrawColor::parse).unwrap_or(DrawColor::Black),
                pick("size").and_then(DrawSize::parse).unwrap_or(DrawSize::M),
                pick("dash").and_then(DrawDash::parse).unwrap_or(DrawDash::Draw),
            ))
        }
        "group" => {
            item.x = 0.;
            item.y = 0.;
            item.scale = 1.;
            item.rotation = 0.;
            item.flip_x = false;
            item.flip_y = false;
            let name =
                record.get("name").and_then(Value::as_str).filter(|n| !js::trim(n).is_empty()).map(|n| js::slice_units(n, 200).to_owned());
            Kind::Group(Group {
                name,
                color: record.get("color").and_then(Value::as_str).and_then(DrawColor::parse),
                open: flag(record, "open"),
            })
        }
        _ => return None,
    };
    Some(item)
}

fn field(out: &mut String, key: &str) {
    out.push(',');
    json::write_string(out, key);
    out.push(':');
}
fn number_field(out: &mut String, key: &str, value: f64) {
    field(out, key);
    json::write_number(out, value);
}
fn string_field(out: &mut String, key: &str, value: &str) {
    field(out, key);
    json::write_string(out, value);
}
fn true_field(out: &mut String, key: &str) {
    field(out, key);
    out.push_str("true");
}

/// `itemJson`: one compact line per item, defaults left out, as
/// `JSON.stringify` writes the object Electron builds.
pub fn item_json(item: &Item) -> String {
    let mut out = String::from("{\"id\":");
    json::write_string(&mut out, &item.id);
    string_field(&mut out, "type", item.item_type().as_str());
    string_field(&mut out, "z", &item.z);
    if !item.is_group() {
        number_field(&mut out, "x", round(item.x));
        number_field(&mut out, "y", round(item.y));
        if item.scale != 1. {
            number_field(&mut out, "scale", js::round(item.scale * 1e6) / 1e6);
        }
        // `if (item.rotation)`: zero and NaN are left out.
        if item.rotation != 0. && !item.rotation.is_nan() {
            number_field(&mut out, "rotation", round_angle(item.rotation));
        }
        if item.flip_x {
            true_field(&mut out, "flipX");
        }
        if item.flip_y {
            true_field(&mut out, "flipY");
        }
    }
    if item.opacity != 1. {
        number_field(&mut out, "opacity", js::round(item.opacity * 1000.) / 1000.);
    }
    if item.locked {
        true_field(&mut out, "locked");
    }
    if let Some(parent) = &item.parent {
        string_field(&mut out, "parent", parent);
    }
    number_field(&mut out, "added", item.added);
    match &item.kind {
        Kind::Image(image) => {
            string_field(&mut out, "src", &image.src);
            number_field(&mut out, "w", image.w);
            number_field(&mut out, "h", image.h);
            if let Some(crop) = image.crop {
                field(&mut out, "crop");
                write_numbers(&mut out, crop.iter().map(|v| round(*v)));
            }
            if image.gray {
                true_field(&mut out, "gray");
            }
            if image.pixel {
                true_field(&mut out, "pixel");
            }
        }
        Kind::Note(note) => {
            string_field(&mut out, "text", &note.text);
            number_field(&mut out, "w", round(note.w));
            number_field(&mut out, "h", round(note.h));
            string_field(&mut out, "color", note.color.map_or("none", DrawColor::as_str));
            if note.fixed {
                true_field(&mut out, "fixed");
            }
            if note.compact {
                true_field(&mut out, "compact");
            }
        }
        Kind::Stroke(stroke) => {
            string_field(&mut out, "color", stroke.color.as_str());
            string_field(&mut out, "size", stroke.size.as_str());
            string_field(&mut out, "dash", stroke.dash.as_str());
            match encode_points(&stroke.points) {
                Some(packed) => string_field(&mut out, "points", &packed),
                None => {
                    field(&mut out, "points");
                    write_numbers(&mut out, stroke.points.iter().map(|v| round(*v)));
                }
            }
        }
        Kind::Group(group) => {
            if let Some(name) = group.name.as_deref().filter(|n| !n.is_empty()) {
                string_field(&mut out, "name", name);
            }
            if let Some(color) = group.color {
                string_field(&mut out, "color", color.as_str());
            }
            if group.open {
                true_field(&mut out, "open");
            }
        }
    }
    out.push('}');
    out
}

fn write_numbers(out: &mut String, values: impl Iterator<Item = f64>) {
    out.push('[');
    for (i, value) in values.enumerate() {
        if i > 0 {
            out.push(',');
        }
        json::write_number(out, value);
    }
    out.push(']');
}

/// `newItemId`: the prefix and 9 random characters of `[a-zA-Z0-9_-]`.
pub fn new_item_id(prefix: &str) -> String {
    const ALPHABET: &[u8; 64] = b"abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-_";
    let mut bits = random_u64();
    let mut id = String::from(prefix);
    for _ in 0..9 {
        id.push(ALPHABET[(bits & 63) as usize] as char);
        bits >>= 6;
    }
    id
}

/// 64 random bits from the standard library's per-process random hash keys.
pub(crate) fn random_u64() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
    hasher.finish()
}

/// `byZ`: painting order, then id.
pub fn by_z(a: &Item, b: &Item) -> std::cmp::Ordering {
    a.z.cmp(&b.z).then_with(|| a.id.cmp(&b.id))
}

/// `sameItem`: equal as saved, so a drag that returns to its start leaves no
/// undo step.
pub fn same_item(a: Option<&Item>, b: Option<&Item>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => std::ptr::eq(a, b) || item_json(a) == item_json(b),
        _ => false,
    }
}

/// `itemText`: a note's text, an image's file name, a group's name.
pub fn item_text(item: &Item) -> String {
    match &item.kind {
        Kind::Note(note) => note.text.clone(),
        Kind::Image(image) => image_name(&image.src),
        Kind::Group(group) => group.name.clone().unwrap_or_default(),
        Kind::Stroke(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_items_and_clamps_crops() {
        let parse = |text: &str| parse_item(&json::parse(text).unwrap());
        assert!(parse(r#"{"id":"x","type":"image","z":"a0","src":"","w":1,"h":1}"#).is_none());
        let item = parse(r#"{"id":"x","type":"image","z":"a0","src":"[[a.png]]","w":100,"h":100,"crop":[90,90,50,50]}"#).unwrap();
        assert_eq!(item.image().unwrap().crop, Some([50., 50., 50., 50.]));
        assert_eq!(image_path("[[/Refs/A b.png]]"), "Refs/A b.png");
        let note =
            Item::new("n", "a0", Kind::Note(Note { text: "Hello".into(), w: 120., h: 50., fixed: false, compact: false, color: None }));
        assert!(!item_json(&note).contains("scale"));
    }

    #[test]
    fn packs_points() {
        let points = [0., 0., 0.5, 10., 4., 0.5, 20., 0., 0.5];
        let packed = encode_points(&points).unwrap();
        assert_eq!(decode_points(&packed).unwrap(), points);
        assert!(encode_points(&[0., 0., 0.5, 5000., 0., 0.5]).is_none());
    }
}
