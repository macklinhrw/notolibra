//! The board note (`src/artboard/format.ts`). An artboard is an ordinary
//! Markdown note, laid out like a drawing:
//!
//! ~~~text
//! ---
//! artboard: v1         ← identifies the file; other properties are kept
//! ---
//! Notes written here are kept.
//! %%
//! ## Artboard text     ← generated, searchable copy of note text and image names
//! …
//! ```artboard
//! {"version":1,"bounds":[x,y,w,h],"items":[
//! {…one item per line…}
//! ]}
//! ```
//! %%
//! ~~~
//!
//! Image items keep their file as `"src":"[[path]]"`, so renaming or moving
//! the image rewrites the board like any wiki link. The header carries the
//! board's bounds so embeds size without parsing items. Everything written
//! here is byte for byte what Electron's `serializeArtboard` writes.

use crate::js;
use crate::model::{Item, Kind, by_z, image_name, item_json, parse_item, round};
use canvas_core::json::{self, Value};
use regex::Regex;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

pub const ARTBOARD_VERSION: f64 = 1.;

static FRONTMATTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^---\r?\n((?s:.)*?)\r?\n---(?:\r?\n|$)").expect("frontmatter"));
static MARKER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?mR)^artboard:[ \t]*v1[ \t]*$").expect("marker"));
static BLOCK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|\n)%%[ \t]*\n(?:## Artboard text\n(?s:.)*?)?```artboard[ \t]*\n((?s:.)*?)\n```[ \t]*\n%%[ \t]*(?:\n|$)")
        .expect("block")
});
static FENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|\n)```artboard[ \t]*\n((?s:.)*?)\n```[ \t]*(?:\n|$)").expect("fence"));
static CLOSING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\r?\n---(\r?\n|$)").expect("closing"));

/// The board's bounds `[x, y, w, h]`, as the header stores them.
pub type Bounds = [f64; 4];

/// A parsed board (`ParsedArtboard`): what serializing needs to keep besides
/// the items.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParsedArtboard {
    pub frontmatter: String,
    pub notes: String,
    pub items: Vec<Item>,
    /// Records this version can't read, kept as they are.
    pub unknown: Vec<Value>,
    pub bounds: Option<Bounds>,
}

/// `ArtboardFormatError`, with Electron's messages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormatError(pub String);

impl std::fmt::Display for FormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for FormatError {}

/// `isArtboard`: cheap enough for every note in a vault scan; looks only at
/// the frontmatter in the first 8192 UTF-16 units.
pub fn is_artboard(content: &str) -> bool {
    if !content.starts_with("---") {
        return false;
    }
    FRONTMATTER.captures(js::slice_units(content, 8192)).and_then(|c| c.get(1)).is_some_and(|front| MARKER.is_match(front.as_str()))
}

struct Located<'a> {
    frontmatter: &'a str,
    body: &'a str,
    /// The block's start and end in `body`, and its JSON.
    found: Option<(usize, usize, &'a str)>,
}

fn locate(content: &str) -> Located<'_> {
    let frontmatter = FRONTMATTER.find(content).map_or("", |m| m.as_str());
    let body = &content[frontmatter.len()..];
    let found = BLOCK.captures(body).or_else(|| FENCE.captures(body)).map(|c| {
        let whole = c.get(0).expect("match");
        (whole.start(), whole.end(), c.get(1).map_or("", |m| m.as_str()))
    });
    Located { frontmatter, body, found }
}

fn bounds_value(value: Option<&Value>) -> Option<Bounds> {
    let values = value?.as_array()?;
    if values.len() != 4 {
        return None;
    }
    let numbers: Vec<f64> = values.iter().map(|v| v.as_f64().filter(|n| n.is_finite())).collect::<Option<_>>()?;
    (numbers[2] >= 0. && numbers[3] >= 0.).then(|| [numbers[0], numbers[1], numbers[2], numbers[3]])
}

/// `.replace(/\n+$/, '\n')`.
fn one_trailing_newline(text: &str) -> String {
    let trimmed = text.trim_end_matches('\n');
    if trimmed.len() == text.len() { text.to_owned() } else { format!("{trimmed}\n") }
}

/// `parseArtboard`.
pub fn parse_artboard(content: &str) -> Result<ParsedArtboard, FormatError> {
    let Located { frontmatter, body, found } = locate(content);
    let Some((start, end, data)) = found else {
        return Ok(ParsedArtboard { frontmatter: frontmatter.to_owned(), notes: body.to_owned(), ..Default::default() });
    };
    let data =
        json::parse(data).map_err(|_| FormatError("The artboard data is not valid JSON. Open the source view to repair it.".into()))?;
    let Some(record) = data.as_object() else { return Err(FormatError("The artboard data has no item list.".into())) };
    let Some(values) = record.get("items").and_then(Value::as_array) else {
        return Err(FormatError("The artboard data has no item list.".into()));
    };
    if record.get("version").and_then(Value::as_f64).is_some_and(|v| v > ARTBOARD_VERSION) {
        return Err(FormatError("This artboard was saved by a newer version of Notolibra.".into()));
    }
    let mut items: Vec<Item> = Vec::new();
    let mut unknown = Vec::new();
    let mut ids = std::collections::HashSet::new();
    for value in values {
        match parse_item(value) {
            // Keep records this version can't use instead of silently deleting them.
            Some(item) if ids.insert(item.id.clone()) => items.push(item),
            _ => unknown.push(value.clone()),
        }
    }
    // Members of missing groups become top-level; parents must be groups.
    let groups: std::collections::HashSet<String> = items.iter().filter(|i| i.is_group()).map(|i| i.id.clone()).collect();
    for item in &mut items {
        if item.parent.as_ref().is_some_and(|p| !groups.contains(p)) {
            item.parent = None;
        }
    }
    items.sort_by(by_z);
    let notes = one_trailing_newline(&format!("{}{}", &body[..start], &body[end..]));
    Ok(ParsedArtboard {
        frontmatter: frontmatter.to_owned(),
        notes: if js::trim(&notes).is_empty() { String::new() } else { notes },
        items,
        unknown,
        bounds: bounds_value(record.get("bounds")),
    })
}

/// `inert`: backticks and percent signs only occur inside JSON strings, where
/// unicode escapes are equivalent; escaping them keeps the fence and the `%%`
/// comment intact.
pub fn inert(json: &str) -> String {
    json.replace('`', "\\u0060").replace('%', "\\u0025")
}

static ESCAPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\\`*_\[\]#<>|~$%]").expect("escape"));
static LEADING_SIGN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[-+=]").expect("sign"));
static LEADING_NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([0-9]+)([.)])").expect("number"));

/// `escapeLine`: note text is searchable but must not become structure in the
/// note, so Markdown is escaped.
pub fn escape_line(line: &str) -> String {
    let escaped = ESCAPE.replace_all(line, "\\$0");
    let escaped = LEADING_SIGN.replace(&escaped, "\\$0");
    let escaped = LEADING_NUMBER.replace(&escaped, "$1\\$2");
    js::trim(&escaped).to_owned()
}

fn searchable(item: &Item) -> Vec<String> {
    match &item.kind {
        Kind::Note(note) => note.text.split('\n').map(escape_line).filter(|l| !l.is_empty()).collect(),
        Kind::Image(image) => vec![escape_line(&format!("Image: {}", image_name(&image.src)))],
        Kind::Group(group) => {
            group.name.as_deref().filter(|n| !n.is_empty()).map(|n| vec![escape_line(&format!("Group: {n}"))]).unwrap_or_default()
        }
        Kind::Stroke(_) => Vec::new(),
    }
}

/// Each item's inert JSON line, kept while the item is unchanged (the
/// `records` WeakMap), so saving a large board formats only what changed.
#[derive(Default)]
pub struct RecordCache {
    lines: HashMap<String, (Arc<Item>, String)>,
}

impl RecordCache {
    fn line(&mut self, item: &Arc<Item>) -> String {
        if let Some((cached, line)) = self.lines.get(&item.id)
            && Arc::ptr_eq(cached, item)
        {
            return line.clone();
        }
        let line = inert(&item_json(item));
        self.lines.insert(item.id.clone(), (item.clone(), line.clone()));
        line
    }
    /// Drops entries of items no longer on the board.
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.lines.retain(|id, _| keep(id));
    }
}

/// `serializeArtboard`.
pub fn serialize_artboard(previous: &ParsedArtboard, items: &[Arc<Item>], bounds: Option<Bounds>, cache: &mut RecordCache) -> String {
    let frontmatter = if previous.frontmatter.is_empty() {
        "---\nartboard: v1\n---\n".to_owned()
    } else if !MARKER.is_match(&previous.frontmatter) {
        CLOSING.replace(&previous.frontmatter, "\nartboard: v1\n---$1").into_owned()
    } else {
        previous.frontmatter.clone()
    };
    let mut sorted: Vec<&Arc<Item>> = items.iter().collect();
    sorted.sort_by(|a, b| by_z(a, b));
    let text: Vec<String> = sorted.iter().flat_map(|item| searchable(item)).collect();
    let mut lines: Vec<String> = sorted.iter().map(|item| cache.line(item)).collect();
    lines.extend(previous.unknown.iter().map(|value| inert(&json::stringify(value))));
    let mut header = String::from("{\"version\":1");
    if let Some(bounds) = bounds {
        header.push_str(",\"bounds\":[");
        for (i, value) in bounds.iter().enumerate() {
            if i > 0 {
                header.push(',');
            }
            json::write_number(&mut header, round(*value));
        }
        header.push(']');
    }
    let data =
        format!("{},\"items\":[{}]}}", inert(&header), if lines.is_empty() { String::new() } else { format!("\n{}\n", lines.join(",\n")) });
    let notes = if js::trim(&previous.notes).is_empty() { String::new() } else { format!("{}\n\n", previous.notes.trim_end_matches('\n')) };
    let generated = if text.is_empty() { String::new() } else { format!("## Artboard text\n{}\n\n", text.join("\n")) };
    format!("{frontmatter}{notes}%%\n{generated}```artboard\n{data}\n```\n%%\n")
}

/// The extent saved in the header (`ArtboardView`'s commit): the union of the
/// top-level items' world boxes.
pub fn board_bounds(store: &crate::store::BoardStore) -> Option<Bounds> {
    let boxes: Vec<crate::geometry::Rect> = store.children("").iter().map(|item| crate::geometry::world_box(item, store)).collect();
    crate::geometry::union(&boxes).map(|b| [b.x, b.y, b.w, b.h])
}

/// `emptyArtboard`.
pub fn empty_artboard() -> String {
    serialize_artboard(&ParsedArtboard::default(), &[], None, &mut RecordCache::default())
}

/// `artboardSummary`: the board's size from the header line alone, for
/// embeds and the vault scan. `None` for notes that aren't boards.
pub fn artboard_summary(content: &str) -> Option<(f64, f64)> {
    if !is_artboard(content) {
        return None;
    }
    let Some((_, _, data)) = locate(content).found else { return Some((0., 0.)) };
    let mut bounds = None;
    if let Some(end) = data.find("\"items\":[")
        && end > 0
        && js::units(&data[..end]) < 64_000
        && let Ok(header) = json::parse(&format!("{}\"items\":[]}}", &data[..end]))
    {
        bounds = bounds_value(header.get("bounds"));
    }
    let size = |v: f64| js::round(v * 100.) / 100.;
    Some((size(bounds.map_or(0., |b| b[2])), size(bounds.map_or(0., |b| b[3]))))
}

static GENERATED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"## Artboard text\n((?s:.)*?)```artboard").expect("generated"));

/// `artboardKnowledgeText`: what search, mentions and previews index — the
/// Markdown without item data.
pub fn artboard_knowledge_text(content: &str) -> String {
    let Located { frontmatter, body, found } = locate(content);
    let Some((start, end, _)) = found else { return content.to_owned() };
    let block = &body[start..end];
    let text = GENERATED.captures(block).and_then(|c| c.get(1)).map_or("", |m| m.as_str());
    format!("{frontmatter}{}\n{text}{}", &body[..start], &body[end..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DrawColor, DrawDash, DrawSize, Group, Note, Stroke};
    use crate::test_support::{image, note};

    fn arcs(items: Vec<Item>) -> Vec<Arc<Item>> {
        items.into_iter().map(Arc::new).collect()
    }

    #[test]
    fn round_trips_items_notes_properties_and_unknown_records() {
        let mut a = image("a", "a0", 10., 20., 640., 480.);
        a.rotation = 0.5;
        a.scale = 0.5;
        a.opacity = 0.7;
        a.flip_x = true;
        a.parent = Some("g".into());
        if let Kind::Image(img) = &mut a.kind {
            img.crop = Some([10., 10., 200., 100.]);
            img.gray = true;
        }
        let mut n = note("n", "a2", "# Title\nSome *text* with [[Link]]");
        if let Kind::Note(n) = &mut n.kind {
            n.compact = true;
            n.color = Some(DrawColor::Blue);
        }
        let mut s = Item::new(
            "s",
            "a3",
            Kind::Stroke(Stroke::new(vec![0., 0., 0.5, 10., 4., 0.5, 20., 0., 0.5], DrawColor::Red, DrawSize::M, DrawDash::Draw)),
        );
        s.x = 5.;
        s.y = 5.;
        s.added = 1.;
        let mut g = Item::new("g", "Zz", Kind::Group(Group { name: Some("Faces".into()), color: Some(DrawColor::Green), open: false }));
        g.added = 1.;
        let previous = ParsedArtboard {
            frontmatter: "---\ntags: [refs]\n---\n".into(),
            notes: "My notes.\n".into(),
            unknown: vec![json::parse(r#"{"id":"future","type":"video"}"#).unwrap()],
            ..Default::default()
        };
        let text = serialize_artboard(&previous, &arcs(vec![a, n, s, g]), Some([0., 0., 100., 100.]), &mut RecordCache::default());
        assert!(is_artboard(&text));
        assert!(text.contains("tags: [refs]\nartboard: v1"));
        assert!(text.contains("My notes."));
        assert!(text.contains("## Artboard text"));
        let parsed = parse_artboard(&text).unwrap();
        assert_eq!(parsed.unknown, previous.unknown);
        assert_eq!(parsed.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["g", "a", "n", "s"]);
        let a = parsed.items.iter().find(|i| i.id == "a").unwrap();
        assert_eq!(a.image().unwrap().crop, Some([10., 10., 200., 100.]));
        assert!(
            a.image().unwrap().gray
                && a.flip_x
                && a.rotation == 0.5
                && a.scale == 0.5
                && a.opacity == 0.7
                && a.parent.as_deref() == Some("g")
        );
        assert_eq!(js::trim(&parsed.notes), "My notes.");
        assert_eq!(serialize_artboard(&parsed, &arcs(parsed.items.clone()), Some([0., 0., 100., 100.]), &mut RecordCache::default()), text);
        assert_eq!(artboard_summary(&text), Some((100., 100.)));
    }

    #[test]
    fn keeps_the_fence_and_indexes_note_text_without_structure() {
        let text = serialize_artboard(
            &ParsedArtboard::default(),
            &arcs(vec![note("n", "a0", "```\n%% sneaky\n# Heading [[Kafka]]")]),
            None,
            &mut RecordCache::default(),
        );
        assert_eq!(text.matches("```").count(), 2);
        assert_eq!(parse_artboard(&text).unwrap().items[0].note().unwrap().text, "```\n%% sneaky\n# Heading [[Kafka]]");
        let knowledge = artboard_knowledge_text(&text);
        assert!(knowledge.contains("\\# Heading \\[\\[Kafka\\]\\]"));
        assert!(!knowledge.contains("\"type\""));
    }

    #[test]
    fn reads_empty_and_hand_written_boards_and_rejects_bad_data() {
        assert!(parse_artboard(&empty_artboard()).unwrap().items.is_empty());
        assert!(parse_artboard("---\nartboard: v1\n---\n").unwrap().items.is_empty());
        assert!(parse_artboard("---\nartboard: v1\n---\n```artboard\n{nope\n```\n").is_err());
        let newer = parse_artboard("---\nartboard: v1\n---\n```artboard\n{\"version\":9,\"items\":[]}\n```\n").unwrap_err();
        assert!(newer.0.contains("newer version"));
        let mut orphan = image("a", "a0", 0., 0., 10., 10.);
        orphan.parent = Some("gone".into());
        let text = serialize_artboard(&ParsedArtboard::default(), &arcs(vec![orphan]), None, &mut RecordCache::default());
        assert_eq!(parse_artboard(&text).unwrap().items[0].parent, None);
    }

    #[test]
    fn empty_board_matches_electron() {
        assert_eq!(empty_artboard(), "---\nartboard: v1\n---\n%%\n```artboard\n{\"version\":1,\"items\":[]}\n```\n%%\n");
        let _ = Note { text: String::new(), w: 1., h: 1., fixed: false, compact: false, color: None };
    }
}
