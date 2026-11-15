//! The drawing file format (`src/drawings/format.ts`), byte-compatible with the Electron app: a
//! parse → serialize round trip of a file it wrote reproduces the file exactly.
//!
//! A drawing is an ordinary Markdown note:
//!
//! ````text
//! ---
//! drawing: v1          ← identifies the file; other properties are kept
//! ---
//! Notes written here are kept.
//! %%
//! ## Drawing text      ← generated, searchable copy of the canvas text
//! …
//! ```drawing
//! {"version":1,"bounds":[x,y,w,h],"pages":[…],"frames":{…},"shapes":[
//! {…one shape per line…}
//! ]}
//! ```
//! %%
//! ````
//!
//! `%%` hides the generated part in Obsidian's reading view. One record per line keeps diffs, sync
//! merges and the source view manageable. The header line carries what embeds need (first-page
//! bounds, frame sizes) so a vault scan never parses shapes.
//!
//! The patterns are TypeScript's. Where JavaScript semantics differ from the `regex` crate's they
//! are matched by hand: the `m`-flag marker (JavaScript ends lines at `\r`, U+2028 and U+2029 too)
//! and `\s`/`trim` (JavaScript's whitespace set, see [`js_space`]).

use crate::model::{
    PageRecord, Shape, ShapeKind, by_index, js_space, js_trim, js_trim_start, parse_shape, round, shape_json, shape_text, utf16_len,
    utf16_slice, valid_id, valid_index,
};
use crate::references::reference_ranges;
use canvas_core::json::{self, Map, Value};
use regex::Regex;
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, LazyLock, Weak};

pub use note_model::embeds::DrawingSummary;

pub const DRAWING_VERSION: f64 = 1.;
/// `[x, y, w, h]`.
pub type Bounds = [f64; 4];

static FRONTMATTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)").expect("frontmatter pattern"));
static BLOCK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|\n)%%[ \t]*\n(?:## Drawing text\n[\s\S]*?)?```drawing[ \t]*\n([\s\S]*?)\n```[ \t]*\n%%[ \t]*(?:\n|$)")
        .expect("block pattern")
});
static FENCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|\n)```drawing[ \t]*\n([\s\S]*?)\n```[ \t]*(?:\n|$)").expect("fence pattern"));

/// `/^drawing:[ \t]*v1[ \t]*$/m`. With the `m` flag JavaScript's `^` and `$` also meet `\r`,
/// U+2028 and U+2029, so `drawing: v1\r\n` is marked.
fn has_marker(text: &str) -> bool {
    text.split(['\n', '\r', '\u{2028}', '\u{2029}'])
        .any(|line| line.strip_prefix("drawing:").is_some_and(|rest| rest.trim_matches([' ', '\t']) == "v1"))
}

/// A parsed file: the kept Markdown around the data, and the records.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedDrawing {
    /// The frontmatter block as written, closing line break included; `""` when there is none.
    pub frontmatter: String,
    /// Markdown outside the generated block, ending in one line break; `""` when blank.
    pub notes: String,
    /// Sorted by [`by_index`].
    pub shapes: Vec<Shape>,
    pub pages: Vec<PageRecord>,
    pub bounds: Option<Bounds>,
    /// Records this version can't draw, carried through unchanged.
    pub unknown: Vec<Value>,
}

impl ParsedDrawing {
    /// What a save keeps from the file (`Pick<ParsedDrawing, 'frontmatter' | 'notes' | 'unknown'>`).
    pub fn kept(&self) -> Kept<'_> {
        Kept { frontmatter: &self.frontmatter, notes: &self.notes, unknown: &self.unknown }
    }
}

/// The parts of the previous file a save writes back around the shapes.
#[derive(Clone, Copy, Debug, Default)]
pub struct Kept<'a> {
    pub frontmatter: &'a str,
    pub notes: &'a str,
    pub unknown: &'a [Value],
}

/// `DrawingFormatError`: why a drawing can't open. The messages are the Electron app's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatError {
    InvalidJson,
    NoShapeList,
    NewerVersion,
}

impl FormatError {
    pub fn message(self) -> &'static str {
        match self {
            FormatError::InvalidJson => "The drawing data is not valid JSON. Open the source view to repair it.",
            FormatError::NoShapeList => "The drawing data has no shape list.",
            FormatError::NewerVersion => "This drawing was saved by a newer version of Second Brain.",
        }
    }
}
impl std::fmt::Display for FormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}
impl std::error::Error for FormatError {}

/// `isDrawing`: cheap enough for every note in a vault scan, it looks only at the frontmatter in
/// the first 8192 UTF-16 units.
pub fn is_drawing(content: &str) -> bool {
    if !content.starts_with("---") {
        return false;
    }
    let head = utf16_slice(content, 8192);
    FRONTMATTER.captures(&head).is_some_and(|found| has_marker(&found[1]))
}

/// `locate(content)`: the frontmatter, the body after it, and the data block in the body (the
/// whole match and the JSON inside).
struct Located<'a> {
    frontmatter: &'a str,
    body: &'a str,
    found: Option<(Range<usize>, Range<usize>)>,
}

fn locate(content: &str) -> Located<'_> {
    let frontmatter = FRONTMATTER.find(content).map_or("", |m| m.as_str());
    let body = &content[frontmatter.len()..];
    let group = |pattern: &Regex, span: Range<usize>, comment: bool| {
        data_group(body, span.clone(), comment).unwrap_or_else(|| {
            pattern
                .captures(&body[span.start..])
                .and_then(|c| c.get(1))
                .map(|m| span.start + m.start()..span.start + m.end())
                .expect("data group")
        })
    };
    let found = BLOCK
        .find(body)
        .map(|m| (m.range(), group(&BLOCK, m.range(), true)))
        .or_else(|| FENCE.find(body).map(|m| (m.range(), group(&FENCE, m.range(), false))));
    Located { frontmatter, body, found }
}

// The capture engine walks a match at a fraction of the DFA's speed, which on a 5 MB drawing
// costs a tenth of a second per lookup. The data group is instead read off the match span: it
// starts after the first data header line the pattern allows, and ends at the closing fence,
// whose suffix the span's end fixes. Anything unexpected falls back to the captures;
// `locates_like_the_patterns` checks the two agree.

/// The end of a `"```drawing" [ \t]* "\n"` header line at `at`, if one is there.
fn data_header(text: &str, at: usize) -> Option<usize> {
    let rest = text.get(at..)?.strip_prefix("```drawing")?;
    let after = rest.trim_start_matches([' ', '\t']);
    after.starts_with('\n').then(|| text.len() - after.len() + 1)
}

/// The data group of a `block` (`comment`) or `fence` match spanning `body[span]`.
fn data_group(body: &str, span: Range<usize>, comment: bool) -> Option<Range<usize>> {
    let text = &body[..span.end];
    let mut at = span.start + usize::from(text.as_bytes()[span.start] == b'\n');
    if comment {
        // `%%[ \t]*\n`, then the optional text section, which lazily ends at the first data header.
        at = text[at..].strip_prefix("%%")?.trim_start_matches([' ', '\t']).strip_prefix('\n').map(|rest| text.len() - rest.len())?;
        if text[at..].starts_with("## Drawing text\n") {
            let mut from = at + 16;
            at = loop {
                let found = from + text[from..].find("```drawing")?;
                if data_header(text, found).is_some() {
                    break found;
                }
                from = found + 1;
            };
        }
    }
    let start = data_header(text, at)?;
    // The closing `\n```[ \t]*` (then `\n%%[ \t]*` in a block) and an optional line break.
    let mut close = text.strip_suffix('\n').unwrap_or(text);
    if comment {
        close = close.trim_end_matches([' ', '\t']).strip_suffix("%%")?.strip_suffix('\n')?;
    }
    let end = close.trim_end_matches([' ', '\t']).strip_suffix("\n```")?.len();
    (start <= end).then_some(start..end)
}

/// `boundsValue`: four finite numbers with a non-negative size.
fn bounds_value(value: Option<&Value>) -> Option<Bounds> {
    let items = value?.as_array()?;
    if items.len() != 4 {
        return None;
    }
    let mut out = [0.; 4];
    for (slot, item) in out.iter_mut().zip(items) {
        *slot = item.as_f64().filter(|v| v.is_finite())?;
    }
    (out[2] >= 0. && out[3] >= 0.).then_some(out)
}

/// `pagesValue`: up to 200 valid pages with unique ids, else the default page.
fn pages_value(value: Option<&Value>) -> Vec<PageRecord> {
    let mut pages: Vec<PageRecord> = Vec::new();
    for item in value.and_then(Value::as_array).unwrap_or_default().iter().take(200) {
        let (Some(id), Some(index), Some(name)) =
            (item.get("id").and_then(Value::as_str), item.get("index").and_then(Value::as_str), item.get("name").and_then(Value::as_str))
        else {
            continue;
        };
        if valid_id(id) && valid_index(index) && !pages.iter().any(|page| page.id == id) {
            let name = utf16_slice(name, 200);
            pages.push(PageRecord {
                id: id.into(),
                index: index.into(),
                name: if name.is_empty() { "Page".into() } else { name.into_owned() },
            });
        }
    }
    if pages.is_empty() { vec![PageRecord::default_page()] } else { pages }
}

/// `parseDrawing`. A new or hand-written drawing without data yet is simply empty. Records this
/// version can't draw, or whose id repeats a page's or an earlier shape's, are kept in
/// `unknown` instead of being silently deleted; a page the file doesn't list is cleared.
pub fn parse_drawing(content: &str) -> Result<ParsedDrawing, FormatError> {
    let Located { frontmatter, body, found } = locate(content);
    let Some((whole, data)) = found else {
        return Ok(ParsedDrawing {
            frontmatter: frontmatter.into(),
            notes: body.into(),
            shapes: Vec::new(),
            pages: vec![PageRecord::default_page()],
            bounds: None,
            unknown: Vec::new(),
        });
    };
    let data = json::parse(&body[data]).map_err(|_| FormatError::InvalidJson)?;
    let Some(record) = data.as_object() else { return Err(FormatError::NoShapeList) };
    let Some(records) = record.get("shapes").and_then(Value::as_array) else { return Err(FormatError::NoShapeList) };
    if record.get("version").and_then(Value::as_f64).is_some_and(|version| version > DRAWING_VERSION) {
        return Err(FormatError::NewerVersion);
    }
    let pages = pages_value(record.get("pages"));
    let mut ids: std::collections::HashSet<String> = pages.iter().map(|page| page.id.clone()).collect();
    let (mut shapes, mut unknown) = (Vec::new(), Vec::new());
    for value in records {
        match parse_shape(value) {
            Some(mut shape) if !ids.contains(&shape.id) => {
                ids.insert(shape.id.clone());
                if shape.page.as_ref().is_some_and(|page| !pages.iter().any(|p| &p.id == page)) {
                    shape.page = None;
                }
                shapes.push(shape);
            }
            _ => unknown.push(value.clone()),
        }
    }
    let mut notes = format!("{}{}", &body[..whole.start], &body[whole.end..]);
    // `.replace(/\n+$/, '\n')`.
    let trimmed = notes.trim_end_matches('\n').len();
    if trimmed < notes.len() {
        notes.truncate(trimmed + 1);
    }
    shapes.sort_by(by_index);
    Ok(ParsedDrawing {
        frontmatter: frontmatter.into(),
        notes: if js_trim(&notes).is_empty() { String::new() } else { notes },
        shapes,
        pages,
        bounds: bounds_value(record.get("bounds")),
        unknown,
    })
}

/// `inert(json)`: backticks and percent signs only occur inside JSON strings, where unicode
/// escapes are equivalent; escaping them keeps the fence and `%%` comment intact.
pub fn inert(json: &str) -> Cow<'_, str> {
    if !json.contains(['`', '%']) {
        return json.into();
    }
    json.replace('`', "\\u0060").replace('%', "\\u0025").into()
}

/// `escapeCharacters`: canvas text is searchable, but its Markdown must not become structure in
/// the note, so `\ ` * _ [ ] # < > | ~ $ %` are escaped.
fn escape_characters(out: &mut String, text: &str) {
    for c in text.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '#' | '<' | '>' | '|' | '~' | '$' | '%') {
            out.push('\\');
        }
        out.push(c);
    }
}

/// `searchableLines(text, markdown)`: the text's non-blank lines, escaped except for its live
/// references (wiki links, tags and links, when `markdown`), so linked mentions and tags see them
/// and renames rewrite them here and in the shape data alike. A line that doesn't start with a
/// reference has a leading `-`, `+`, `=` or `1.` escaped, so it never forms a list or heading.
pub fn searchable_lines(text: &str, markdown: bool) -> Vec<String> {
    let references = if markdown { reference_ranges(text) } else { Vec::new() };
    let mut lines = Vec::new();
    let (mut offset, mut next) = (0, 0);
    for line in text.split('\n') {
        let end = offset + line.len();
        let start = end - js_trim_start(line).len();
        let (mut out, mut cursor, mut live) = (String::new(), offset, false);
        while next < references.len() && references[next].end <= end {
            let range = references[next].clone();
            next += 1;
            if range.start < cursor {
                continue;
            }
            live |= range.start == start;
            escape_characters(&mut out, &text[cursor..range.start]);
            out.push_str(&text[range.clone()]);
            cursor = range.end;
        }
        escape_characters(&mut out, &text[cursor..end]);
        let mut out = js_trim(&out).to_owned();
        if !live {
            if out.starts_with(['-', '+', '=']) {
                out.insert(0, '\\');
            }
            // `/^(\d+)([.)])/` → `$1\$2` (`\d` is ASCII without the `u` flag).
            let digits = out.bytes().take_while(u8::is_ascii_digit).count();
            if digits > 0 && matches!(out.as_bytes().get(digits), Some(b'.' | b')')) {
                out.insert(digits, '\\');
            }
        }
        if !out.is_empty() {
            lines.push(out);
        }
        offset = end + 1;
    }
    lines
}

/// One shape's share of a save: its inert record line and its searchable lines.
#[derive(Debug)]
pub struct ShapeRecord {
    pub json: String,
    pub lines: Vec<String>,
}

impl ShapeRecord {
    pub fn new(shape: &Shape) -> ShapeRecord {
        let mut lines = searchable_lines(shape_text(shape), !matches!(shape.kind, ShapeKind::Frame { .. }));
        if let Some(link) = shape.link.as_deref().filter(|link| !link.is_empty()) {
            lines.push(format!("Link: {link}"));
        }
        ShapeRecord { json: inert(&shape_json(shape)).into_owned(), lines }
    }
}

/// The TypeScript `WeakMap`s of `format.ts`: shapes are immutable `Arc`s in the store, so a save
/// re-serializes only the records (and text) that changed. Entries are keyed by the `Arc`'s
/// address and hold a `Weak` to it; a `Weak` keeps the allocation, so no other shape can take
/// that address while the entry exists. Each save keeps only the shapes it wrote.
#[derive(Debug, Default)]
pub struct RecordCache {
    records: HashMap<usize, (Weak<Shape>, Arc<ShapeRecord>)>,
}

impl RecordCache {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn len(&self) -> usize {
        self.records.len()
    }
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

/// What a save adds to the header line: the first page's bounds and each frame's box, in the
/// order a JavaScript object would list them (`json::Map` puts array-index-like names first).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SerializeExtras {
    pub bounds: Option<Bounds>,
    pub frames: Vec<(String, Bounds)>,
}

/// `serializeDrawing`: the whole file for these shapes and pages, keeping the previous file's
/// frontmatter (marked as a drawing), notes and unknown records.
pub fn serialize_drawing<S: AsRef<Shape>>(previous: Kept<'_>, shapes: &[S], pages: &[PageRecord], extras: &SerializeExtras) -> String {
    let mut sorted: Vec<&Shape> = shapes.iter().map(AsRef::as_ref).collect();
    sorted.sort_by(|a, b| by_index(a, b));
    let records: Vec<ShapeRecord> = sorted.iter().map(|shape| ShapeRecord::new(shape)).collect();
    write_drawing(previous, &records.iter().collect::<Vec<_>>(), pages, extras)
}

/// [`serialize_drawing`] reusing `cache`'s records for shapes that haven't changed since the
/// last save.
pub fn serialize_drawing_cached(
    previous: Kept<'_>,
    shapes: &[Arc<Shape>],
    pages: &[PageRecord],
    extras: &SerializeExtras,
    cache: &mut RecordCache,
) -> String {
    let mut sorted: Vec<&Arc<Shape>> = shapes.iter().collect();
    sorted.sort_by(|a, b| by_index(a, b));
    let mut next = HashMap::with_capacity(sorted.len());
    let records: Vec<Arc<ShapeRecord>> = sorted
        .iter()
        .map(|shape| {
            let key = Arc::as_ptr(shape) as usize;
            let record = match cache.records.remove(&key).or_else(|| next.remove(&key)) {
                Some((_, record)) => record,
                None => Arc::new(ShapeRecord::new(shape)),
            };
            next.insert(key, (Arc::downgrade(shape), record.clone()));
            record
        })
        .collect();
    cache.records = next;
    write_drawing(previous, &records.iter().map(|r| &**r).collect::<Vec<_>>(), pages, extras)
}

fn bounds_json(bounds: &Bounds) -> Value {
    Value::Array(bounds.iter().map(|v| Value::Number(round(*v))).collect())
}

fn write_drawing(previous: Kept<'_>, records: &[&ShapeRecord], pages: &[PageRecord], extras: &SerializeExtras) -> String {
    static CLOSE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\r?\n---(\r?\n|$)").expect("close pattern"));
    let frontmatter: Cow<str> = if previous.frontmatter.is_empty() {
        "---\ndrawing: v1\n---\n".into()
    } else if !has_marker(previous.frontmatter) {
        // `.replace(/\r?\n---(\r?\n|$)/, '\ndrawing: v1\n---$1')`.
        match CLOSE.captures(previous.frontmatter) {
            Some(found) => {
                let whole = found.get(0).unwrap();
                format!("{}\ndrawing: v1\n---{}{}", &previous.frontmatter[..whole.start()], &found[1], &previous.frontmatter[whole.end()..])
                    .into()
            }
            None => previous.frontmatter.into(),
        }
    } else {
        previous.frontmatter.into()
    };
    let mut header = Map::new();
    header.insert("version", DRAWING_VERSION.into());
    if let Some(bounds) = &extras.bounds {
        header.insert("bounds", bounds_json(bounds));
    }
    if !(pages.len() == 1 && pages[0].is_default()) {
        let list = pages
            .iter()
            .map(|page| {
                let mut map = Map::new();
                map.insert("id", page.id.as_str().into());
                map.insert("index", page.index.as_str().into());
                map.insert("name", page.name.as_str().into());
                Value::Object(map)
            })
            .collect();
        header.insert("pages", Value::Array(list));
    }
    if !extras.frames.is_empty() {
        header.insert("frames", Value::Object(extras.frames.iter().map(|(name, frame)| (name.clone(), bounds_json(frame))).collect()));
    }
    let header = json::stringify(&Value::Object(header));
    let unknown: Vec<String> = previous.unknown.iter().map(|value| inert(&json::stringify(value)).into_owned()).collect();
    let lines: usize = records.iter().map(|r| r.lines.iter().map(|l| l.len() + 1).sum::<usize>()).sum();
    let data: usize = records.iter().map(|r| r.json.len() + 2).sum::<usize>() + unknown.iter().map(|u| u.len() + 2).sum::<usize>();
    let mut out = String::with_capacity(frontmatter.len() + previous.notes.len() + header.len() + lines + data + 64);
    out.push_str(&frontmatter);
    if !js_trim(previous.notes).is_empty() {
        // `.replace(/\n*$/, '\n\n')`.
        out.push_str(previous.notes.trim_end_matches('\n'));
        out.push_str("\n\n");
    }
    out.push_str("%%\n");
    if lines > 0 {
        out.push_str("## Drawing text\n");
        for line in records.iter().flat_map(|r| &r.lines) {
            out.push_str(line);
            out.push('\n');
        }
        out.push('\n');
    }
    out.push_str("```drawing\n");
    let header = inert(&header);
    out.push_str(&header[..header.len() - 1]);
    out.push_str(",\"shapes\":[");
    let mut first = true;
    for record in records.iter().map(|r| r.json.as_str()).chain(unknown.iter().map(String::as_str)) {
        out.push_str(if first { "\n" } else { ",\n" });
        out.push_str(record);
        first = false;
    }
    if !first {
        out.push('\n');
    }
    out.push_str("]}\n```\n%%\n");
    out
}

/// `emptyDrawing()`: a new drawing's file.
pub fn empty_drawing() -> String {
    serialize_drawing::<Shape>(Kept::default(), &[], &[PageRecord::default_page()], &SerializeExtras::default())
}

/// The geometry `drawingSummary` needs for files without a header (written elsewhere): a shape's
/// visual bounds (ink width included) and its geometry bounds, both `[x, y, w, h]` in page
/// units. The geometry module supplies these (`visualBounds`, `geometryBounds`).
pub struct Measure<'a> {
    pub visual_bounds: &'a dyn Fn(&Shape) -> Bounds,
    pub geometry_bounds: &'a dyn Fn(&Shape) -> Bounds,
}

/// Whether `text` starts with `"shapes":[`, JavaScript whitespace, then `{`, within its first 64
/// UTF-16 units (`/"shapes":\[\s*\{/.test(slice(end, end + 64))`).
fn shapes_follow(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("\"shapes\":[") else { return false };
    let mut units = 10;
    for c in rest.chars() {
        units += c.len_utf16();
        if units > 64 {
            return false;
        }
        if c == '{' {
            return true;
        }
        if !js_space(c) {
            return false;
        }
    }
    false
}

/// `drawingSummary`: size and frame metadata from the header line alone, in page units (0×0 when
/// empty). `None` for notes that aren't drawings (artboard summaries come with the Artboard
/// port). A file without a header is measured from its shapes with `measure`; without it, such a
/// file sizes as empty, as `note_model::embeds::drawing_summary` does.
pub fn drawing_summary(content: &str, measure: Option<&Measure<'_>>) -> Option<DrawingSummary> {
    if !is_drawing(content) {
        return None;
    }
    let Located { body, found, .. } = locate(content);
    let Some((_, data)) = found else { return Some(DrawingSummary::default()) };
    let data = &body[data];
    let end = data.find("\"shapes\":[");
    let mut header = Value::Object(Map::new());
    if let Some(end) = end.filter(|end| *end > 0 && (*end < 64_000 || utf16_len(&data[..*end]) < 64_000)) {
        // Unreadable headers size as empty.
        if let Ok(value) = json::parse(&format!("{}\"shapes\":[]}}", &data[..end])) {
            header = value;
        }
    }
    let mut bounds = bounds_value(header.get("bounds"));
    let mut frames = Map::new();
    let header_frames = header.get("frames");
    let entries: Vec<(String, &Value)> = match header_frames {
        Some(Value::Object(map)) => map.iter().map(|(k, v)| (k.to_owned(), v)).collect(),
        Some(Value::Array(items)) => items.iter().enumerate().map(|(i, v)| (i.to_string(), v)).collect(),
        _ => Vec::new(),
    };
    for (name, frame) in entries.into_iter().take(200) {
        if let Some(value) = bounds_value(Some(frame)) {
            frames.insert(name, Value::Array(vec![value[2].into(), value[3].into()]));
        }
    }
    // Files written elsewhere may lack the header; measure their shapes instead (rare, so parsing is fine).
    if let (None, Some(measure), Some(end)) = (bounds, measure, end) {
        if shapes_follow(&data[end..]) {
            // Unreadable data sizes as empty; opening it reports the error.
            if let Ok(parsed) = parse_drawing(content) {
                let first = parsed.pages.first().map(|page| page.id.as_str());
                let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
                for shape in parsed.shapes.iter().filter(|shape| shape.page.as_deref().or(first) == first) {
                    let [x, y, w, h] = (measure.visual_bounds)(shape);
                    // `Math.min`/`Math.max`, which NaN poisons.
                    (min_x, min_y, max_x, max_y) = (js_min(min_x, x), js_min(min_y, y), js_max(max_x, x + w), js_max(max_y, y + h));
                }
                if min_x != f64::INFINITY {
                    bounds = Some([min_x, min_y, max_x - min_x, max_y - min_y]);
                }
                if !truthy(header_frames) {
                    for shape in parsed.shapes.iter().rev() {
                        if let ShapeKind::Frame { name, .. } = &shape.kind {
                            let [_, _, w, h] = (measure.geometry_bounds)(shape);
                            frames
                                .insert(if name.is_empty() { "Frame" } else { name }, Value::Array(vec![round(w).into(), round(h).into()]));
                        }
                    }
                }
            }
        }
    }
    let frames = frames
        .iter()
        .map(|(name, size)| {
            let size = size.as_array().unwrap();
            (name.to_owned(), size[0].as_f64().unwrap(), size[1].as_f64().unwrap())
        })
        .collect();
    Some(DrawingSummary { width: round(bounds.map_or(0., |b| b[2])), height: round(bounds.map_or(0., |b| b[3])), frames })
}

fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.min(b) }
}
fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.max(b) }
}
/// JavaScript truthiness of an optional JSON value.
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null | Value::Bool(false)) => false,
        Some(Value::Number(n)) => *n != 0. && !n.is_nan(),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// `knowledgeText`: what search, mentions and previews index, the Markdown with the drawing's
/// data replaced by its searchable text. Artboards and libraries go to `note_model`'s port
/// (`artboardKnowledgeText`, `libraryKnowledgeText`); other notes are returned unchanged. (Only
/// those two kinds are delegated: `note_model` cuts the 8192-unit head before a split surrogate
/// pair instead of at it, so its marker test can disagree with [`is_drawing`] there.)
pub fn knowledge_text(content: &str) -> Cow<'_, str> {
    if !is_drawing(content) {
        return match note_model::rename::applet_kind(content) {
            Some("artboard" | "library") => note_model::references::knowledge_text(content),
            _ => content.into(),
        };
    }
    let Located { frontmatter, body, found } = locate(content);
    let Some((whole, _)) = found else { return content.into() };
    // `/## Drawing text\n([\s\S]*?)```drawing/`: from the first heading to the next data fence.
    let block = &body[whole.clone()];
    let text = block
        .find("## Drawing text\n")
        .and_then(|at| block[at + 16..].find("```drawing").map(|end| &block[at + 16..at + 16 + end]))
        .unwrap_or("");
    format!("{frontmatter}{}\n{text}{}", &body[..whole.start], &body[whole.end..]).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The data group read off the match span is the one the patterns capture.
    #[test]
    fn locates_like_the_patterns() {
        let data = "{\"shapes\":[]}";
        let mut bodies = Vec::new();
        for lead in ["", "\n", "notes\n", "\n\n"] {
            for comment in ["%%\n", "%% \t\n"] {
                for text in ["", "## Drawing text\n", "## Drawing text\nline\n```drawing x\n``\n", "## Drawing text\n```drawingx\n"] {
                    for header in ["```drawing\n", "```drawing \t\n"] {
                        for inner in [data, "", "a\n```\nb", "x\n```\n%%"] {
                            for close in [
                                "\n```\n%%",
                                "\n``` \n%%\t",
                                "\n```\n%%\n",
                                "\n```\t\n%% \nafter",
                                "\n```\n%%\n%%\n```drawing\n{}\n```\n%%\n",
                            ] {
                                bodies.push(format!("{lead}{comment}{text}{header}{inner}{close}"));
                            }
                            bodies.push(format!("{lead}{header}{inner}\n```"));
                            bodies.push(format!("{lead}{header}{inner}\n``` \nafter\n```\n"));
                        }
                    }
                }
            }
        }
        let mut matched = 0;
        for body in &bodies {
            let expected =
                BLOCK.captures(body).or_else(|| FENCE.captures(body)).map(|c| (c.get(0).unwrap().range(), c.get(1).unwrap().range()));
            let content = format!("---\ndrawing: v1\n---\n{body}");
            assert_eq!(locate(&content).found, expected, "{body:?}");
            // Read off the span, not by the fallback.
            if let Some((whole, data)) = expected.clone() {
                assert_eq!(data_group(body, whole, BLOCK.is_match(body)), Some(data), "{body:?}");
            }
            matched += usize::from(expected.is_some());
        }
        assert!(matched > bodies.len() / 2);
    }
}
