//! What the grid shows (`src/library/query.ts`): scopes, search, colour
//! matching, smart-folder rules after Eagle's operators, filters, sorting and
//! the sidebar's counts.

use crate::js;
use crate::model::{FileKind, LibraryData, LibraryItem, RuleGroup, RuleNode, file_kind};
use canvas_core::json::Value;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

/// Where the grid is looking.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Scope {
    All,
    Uncategorized,
    Untagged,
    Recent,
    Random,
    Trash,
    Folder { id: String },
    Smart { id: String },
    Tag { tag: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Shape {
    Landscape,
    Portrait,
    Square,
    PanoramicLandscape,
    PanoramicPortrait,
}

impl Shape {
    pub const ALL: [Shape; 5] = [Shape::Landscape, Shape::Portrait, Shape::Square, Shape::PanoramicLandscape, Shape::PanoramicPortrait];

    pub fn as_str(self) -> &'static str {
        match self {
            Shape::Landscape => "landscape",
            Shape::Portrait => "portrait",
            Shape::Square => "square",
            Shape::PanoramicLandscape => "panoramic-landscape",
            Shape::PanoramicPortrait => "panoramic-portrait",
        }
    }

    /// The filter bar's label (`shapeLabels`).
    pub fn label(self) -> &'static str {
        match self {
            Shape::Landscape => "Landscape",
            Shape::Portrait => "Portrait",
            Shape::Square => "Square",
            Shape::PanoramicLandscape => "Wide panorama",
            Shape::PanoramicPortrait => "Tall panorama",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColorFilter {
    pub hex: String,
    pub tolerance: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TagMode {
    Any,
    All,
    None,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TagFilter {
    pub values: Vec<String>,
    pub mode: TagMode,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RatingFilter {
    pub min: u8,
    #[serde(default)]
    pub exact: bool,
}

/// The filter bar (⇧⌘F). Empty lists and `None` filter nothing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Filters {
    pub colors: Vec<ColorFilter>,
    pub tags: Option<TagFilter>,
    pub folders: Vec<String>,
    pub rating: Option<RatingFilter>,
    pub kinds: Vec<String>,
    pub exts: Vec<String>,
    pub shapes: Vec<Shape>,
    pub size: Option<(f64, f64)>,
    pub width: Option<(f64, f64)>,
    pub height: Option<(f64, f64)>,
    pub added: Option<(f64, f64)>,
    pub has_url: Option<bool>,
    pub has_note: Option<bool>,
}

impl Filters {
    /// `activeFilters(filters)`: how many filters are set (the toolbar's badge).
    pub fn active(&self) -> usize {
        let lists =
            [!self.colors.is_empty(), !self.folders.is_empty(), !self.kinds.is_empty(), !self.exts.is_empty(), !self.shapes.is_empty()];
        let options = [
            self.tags.as_ref().is_some_and(|t| !t.values.is_empty()),
            self.rating.is_some(),
            self.size.is_some(),
            self.width.is_some(),
            self.height.is_some(),
            self.added.is_some(),
            self.has_url.is_some(),
            self.has_note.is_some(),
        ];
        lists.iter().chain(options.iter()).filter(|set| **set).count()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortKey {
    Added,
    Modified,
    Name,
    Ext,
    Size,
    Dimensions,
    Rating,
    Random,
}

impl SortKey {
    pub const ALL: [SortKey; 8] = [
        SortKey::Added,
        SortKey::Modified,
        SortKey::Name,
        SortKey::Ext,
        SortKey::Size,
        SortKey::Dimensions,
        SortKey::Rating,
        SortKey::Random,
    ];

    /// The sort menu's label (`sortLabels`).
    pub fn label(self) -> &'static str {
        match self {
            SortKey::Added => "Date added",
            SortKey::Modified => "Date modified",
            SortKey::Name => "Name",
            SortKey::Ext => "Type",
            SortKey::Size => "File size",
            SortKey::Dimensions => "Dimensions",
            SortKey::Rating => "Rating",
            SortKey::Random => "Random",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Sort {
    pub key: SortKey,
    pub descending: bool,
}

/// `shapeOf(item)`.
pub fn shape_of(w: Option<f64>, h: Option<f64>) -> Option<Shape> {
    let (w, h) = (w.filter(|w| *w != 0.)?, h.filter(|h| *h != 0.)?);
    let ratio = w / h;
    Some(if ratio >= 2.5 {
        Shape::PanoramicLandscape
    } else if ratio <= 0.4 {
        Shape::PanoramicPortrait
    } else if ratio > 1.01 {
        Shape::Landscape
    } else if ratio < 0.99 {
        Shape::Portrait
    } else {
        Shape::Square
    })
}

// ── Search ───────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Tag,
    Note,
    Url,
    Ext,
    Folder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchTerm {
    pub text: String,
    pub exclude: bool,
    pub field: Option<Field>,
}

static TERM: LazyLock<Regex> = LazyLock::new(|| {
    let space = js::SPACE_CLASS;
    Regex::new(&format!(r#"(?i)(-?)(?:(name|tag|note|url|ext|folder):)?(?:"([^"]*)"|([^{space}]+))"#)).unwrap()
});
static OR: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"[{0}]+OR[{0}]+", js::SPACE_CLASS)).unwrap());

/// `cat "red fox" -dog tag:study ext:png` → terms: quotes keep phrases, `-` excludes.
pub fn parse_search(query: &str) -> Vec<SearchTerm> {
    let mut terms = Vec::new();
    for captures in TERM.captures_iter(query) {
        let raw = captures.get(3).or(captures.get(4)).map_or("", |m| m.as_str());
        let text = js::fold(js::trim(raw));
        if text.is_empty() {
            continue;
        }
        let field = captures.get(2).map(|m| match m.as_str().to_ascii_lowercase().as_str() {
            "name" => Field::Name,
            "tag" => Field::Tag,
            "note" => Field::Note,
            "url" => Field::Url,
            "ext" => Field::Ext,
            _ => Field::Folder,
        });
        terms.push(SearchTerm { text, exclude: &captures[1] == "-", field });
    }
    terms
}

/// An item's folded search text, made once per record.
#[derive(Debug)]
pub struct Haystack {
    name: String,
    tag: String,
    note: String,
    url: String,
    ext: String,
}

fn haystack(item: &LibraryItem) -> &Haystack {
    item.haystack.get_or_init(|| Haystack {
        name: js::fold(&item.name),
        tag: js::fold(&item.tags.join("\n")),
        note: js::fold(item.note.as_deref().unwrap_or("")),
        url: js::fold(item.url.as_deref().unwrap_or("")),
        ext: item.ext.to_lowercase(),
    })
}

/// `matchesSearch(item, terms, folderNames)`. Folder names are looked up on
/// each `folder:` term (the TypeScript cached them with the item, so a
/// renamed folder kept matching its old name until the item changed).
pub fn matches_search(item: &LibraryItem, terms: &[SearchTerm], folder_names: &dyn Fn(&str) -> Option<String>) -> bool {
    if terms.is_empty() {
        return true;
    }
    let values = haystack(item);
    terms.iter().all(|term| {
        let hit = match term.field {
            Some(Field::Ext) => values.ext == term.text.strip_prefix('.').unwrap_or(&term.text),
            Some(Field::Name) => values.name.contains(&term.text),
            Some(Field::Tag) => values.tag.contains(&term.text),
            Some(Field::Note) => values.note.contains(&term.text),
            Some(Field::Url) => values.url.contains(&term.text),
            Some(Field::Folder) => {
                js::fold(&item.folders.iter().filter_map(|id| folder_names(id)).filter(|n| !n.is_empty()).collect::<Vec<_>>().join("\n"))
                    .contains(&term.text)
            }
            None => {
                values.name.contains(&term.text)
                    || values.tag.contains(&term.text)
                    || values.note.contains(&term.text)
                    || values.url.contains(&term.text)
                    || values.ext == term.text
            }
        };
        if term.exclude { !hit } else { hit }
    })
}

// ── Colour ───────────────────────────────────────────────────────────────

fn lab(hex: &str) -> [f64; 3] {
    let channel = |at: usize| {
        let v = js::parse_hex(hex.get(at..(at + 2).min(hex.len())).unwrap_or("")) / 255.;
        if v > 0.04045 { ((v + 0.055) / 1.055).powf(2.4) } else { v / 12.92 }
    };
    let (r, g, b) = (channel(0), channel(2), channel(4));
    let f = |t: f64| if t > 0.008856 { t.cbrt() } else { 7.787 * t + 16. / 116. };
    let x = f((r * 0.4124 + g * 0.3576 + b * 0.1805) / 0.95047);
    let y = f(r * 0.2126 + g * 0.7152 + b * 0.0722);
    let z = f((r * 0.0193 + g * 0.1192 + b * 0.9505) / 1.08883);
    [116. * y - 16., 500. * (x - y), 200. * (y - z)]
}

thread_local! {
    static LABS: RefCell<HashMap<String, [f64; 3]>> = RefCell::new(HashMap::new());
}

fn lab_cached(hex: &str) -> [f64; 3] {
    LABS.with(|labs| {
        let mut labs = labs.borrow_mut();
        if let Some(value) = labs.get(hex) {
            return *value;
        }
        if labs.len() > 100_000 {
            labs.clear();
        }
        let value = lab(hex);
        labs.insert(hex.to_owned(), value);
        value
    })
}

/// `colorDistance(a, b)`: ΔE (CIE76) between two `rrggbb` colours.
pub fn color_distance(a: &str, b: &str) -> f64 {
    let (p, q) = (lab_cached(a), lab_cached(b));
    ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt()
}

/// `matchesColor(item, hex, tolerance)`: one of the item's colours covering
/// at least 3% is within `tolerance` (ΔE, 0–100).
pub fn matches_color(item: &LibraryItem, hex: &str, tolerance: f64) -> bool {
    let target = hex.replacen('#', "", 1).to_lowercase();
    item.palette
        .as_ref()
        .is_some_and(|palette| palette.iter().any(|(colour, share)| *share >= 3. && color_distance(colour, &target) <= tolerance))
}

// ── Smart folder rules ───────────────────────────────────────────────────

pub const DAY: f64 = 86_400_000.;

fn type_group(name: &str, ext: &str) -> Option<bool> {
    let list: &[&str] = match name {
        "image" => &["png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "svg", "ico", "heic", "heif", "tif", "tiff"],
        "video" => &["mp4", "m4v", "mov", "webm", "mkv", "avi"],
        "audio" => &["mp3", "m4a", "wav", "ogg", "flac", "aac", "aif", "aiff"],
        "font" => &["ttf", "otf", "woff", "woff2"],
        "pdf" => &["pdf"],
        _ => return None,
    };
    Some(list.contains(&ext))
}

/// `startOfDay(time)`: local midnight of the day holding `time`.
pub fn start_of_day(time: f64) -> f64 {
    use chrono::{Local, TimeZone};
    if !time.is_finite() {
        return f64::NAN;
    }
    let Some(moment) = Local.timestamp_millis_opt(time.floor() as i64).single() else { return f64::NAN };
    let midnight = moment.date_naive().and_hms_opt(0, 0, 0).expect("midnight");
    match Local.from_local_datetime(&midnight).earliest() {
        Some(local) => local.timestamp_millis() as f64,
        None => f64::NAN,
    }
}

fn hex_channels(colour: &str) -> [f64; 3] {
    [0, 2, 4].map(|at| js::parse_hex(colour.get(at..at + 2).unwrap_or("")))
}

/// `matchesRule(item, rule, now, folderNames)`.
pub fn matches_rule(item: &LibraryItem, rule: &RuleNode, now: f64, folder_names: &dyn Fn(&str) -> Option<String>) -> bool {
    matches_node(item, rule, now, folder_names, 0)
}

/// [`matches_rule`] for a whole group.
pub fn matches_group(item: &LibraryItem, group: &RuleGroup, now: f64, folder_names: &dyn Fn(&str) -> Option<String>) -> bool {
    matches_group_at(item, group, now, folder_names, 0)
}

fn matches_group_at(item: &LibraryItem, group: &RuleGroup, now: f64, folder_names: &dyn Fn(&str) -> Option<String>, depth: usize) -> bool {
    if depth > 8 {
        return true;
    }
    let result = group.rules.is_empty()
        || if group.all {
            group.rules.iter().all(|child| matches_node(item, child, now, folder_names, depth + 1))
        } else {
            group.rules.iter().any(|child| matches_node(item, child, now, folder_names, depth + 1))
        };
    if group.not { !result } else { result }
}

fn matches_node(item: &LibraryItem, node: &RuleNode, now: f64, folder_names: &dyn Fn(&str) -> Option<String>, depth: usize) -> bool {
    let rule = match node {
        RuleNode::Group(group) => return matches_group_at(item, group, now, folder_names, depth),
        RuleNode::Rule(rule) => rule,
    };
    let list: Vec<String> = match &rule.value {
        Some(Value::Array(values)) => values.iter().map(js::string).collect(),
        None => Vec::new(),
        Some(value) => vec![js::string(value)],
    };
    let op = rule.op.as_str();
    match rule.field.as_str() {
        "tags" | "folders" => {
            let own: Vec<String> = if rule.field == "tags" { &item.tags } else { &item.folders }.iter().map(|v| v.to_lowercase()).collect();
            let targets: Vec<String> = list.iter().map(|v| v.to_lowercase()).collect();
            return match op {
                "all" => !targets.is_empty() && targets.iter().all(|t| own.contains(t)),
                "any" => targets.iter().any(|t| own.contains(t)),
                "exactly" => {
                    !targets.is_empty()
                        && targets.len() == own.iter().collect::<HashSet<_>>().len()
                        && targets.iter().all(|t| own.contains(t))
                }
                "none" => !targets.iter().any(|t| own.contains(t)),
                "empty" => own.is_empty(),
                "not-empty" => !own.is_empty(),
                _ => false,
            };
        }
        "rating" => {
            let own = item.rating.filter(|r| *r != 0).map_or_else(|| "none".to_owned(), |r| r.to_string());
            return match op {
                "is" => list.first() == Some(&own),
                "is-not" => list.first() != Some(&own),
                "in" => list.contains(&own),
                _ => false,
            };
        }
        "type" => {
            let target = list.first().map_or(String::new(), |t| t.to_lowercase());
            let hit = type_group(&target, &item.ext).unwrap_or(item.ext == target);
            return match op {
                "is" => hit,
                "is-not" => !hit,
                _ => false,
            };
        }
        "shape" => {
            let shape = shape_of(item.w, item.h).map_or("", Shape::as_str);
            return match op {
                "is" => list.first().map(String::as_str) == Some(shape),
                "is-not" => list.first().map(String::as_str) != Some(shape),
                _ => false,
            };
        }
        "color" => {
            if op == "grayscale" {
                return item.palette.as_ref().is_some_and(|palette| {
                    !palette.is_empty()
                        && palette.iter().all(|(colour, share)| {
                            // `Math.max(0, …)` and `Math.min(…)` of the channels: NaN for a bad digit.
                            let channels = hex_channels(colour);
                            let spread = if channels.iter().any(|c| c.is_nan()) {
                                f64::NAN
                            } else {
                                channels.iter().copied().fold(0f64, f64::max) - channels.iter().copied().fold(f64::INFINITY, f64::min)
                            };
                            *share < 2. || spread < 8.
                        })
                });
            }
            return list.first().is_some_and(|hex| !hex.is_empty() && matches_color(item, hex, if op == "accurate" { 10. } else { 20. }));
        }
        "added" | "modified" => {
            let time = if rule.field == "added" { item.added } else { item.modified };
            let values: Vec<f64> = list.iter().map(|v| js::number(v)).collect();
            let value = |i: usize| values.get(i).copied().unwrap_or(f64::NAN);
            return match op {
                "within" => now - time <= value(0) * DAY,
                "on" => start_of_day(time) == start_of_day(value(0)),
                "before" => time < start_of_day(value(0)),
                "after" => time >= start_of_day(value(0)) + DAY,
                "between" => time >= start_of_day(value(0)) && time < start_of_day(values.get(1).copied().unwrap_or(value(0))) + DAY,
                _ => false,
            };
        }
        "width" | "height" | "size" | "duration" => {
            let scale = match rule.unit.as_deref() {
                Some("kb") => 1024.,
                Some("mb") => 1024. * 1024.,
                Some("m") => 60.,
                Some("h") => 3600.,
                _ => 1.,
            };
            let own = match rule.field.as_str() {
                "width" => item.w.unwrap_or(0.),
                "height" => item.h.unwrap_or(0.),
                "size" => item.size,
                _ => item.duration.unwrap_or(0.),
            };
            let at = |i: usize| list.get(i).map_or(f64::NAN, |v| js::number(v) * scale);
            let (a, b) = (at(0), at(1));
            return match op {
                "eq" | "is" => own == a,
                "gt" => own > a,
                "gte" => own >= a,
                "lt" => own < a,
                "lte" => own <= a,
                "between" => own >= a.min(b) && own <= a.max(b) && !a.is_nan() && !b.is_nan(),
                _ => false,
            };
        }
        _ => {}
    }
    // Text: name, folder names, address and notes; case- and accent-insensitive.
    let own = js::fold(&match rule.field.as_str() {
        "name" => item.name.clone(),
        "url" => item.url.clone().unwrap_or_default(),
        "note" => item.note.clone().unwrap_or_default(),
        _ => item.folders.iter().filter_map(|id| folder_names(id)).filter(|n| !n.is_empty()).collect::<Vec<_>>().join("\n"),
    });
    let target = js::fold(list.first().map_or("", String::as_str));
    match op {
        "empty" => return own.is_empty(),
        "not-empty" => return !own.is_empty(),
        _ => {}
    }
    if target.is_empty() {
        return false;
    }
    match op {
        "is" => {
            if rule.field == "folderName" {
                own.split('\n').any(|name| name == target)
            } else {
                own == target
            }
        }
        "is-not" => own != target,
        "contains" => own.contains(&target),
        "not-contains" => !own.contains(&target),
        "starts" => own.starts_with(&target),
        "ends" => own.ends_with(&target),
        // JavaScript's pattern syntax mostly reads the same here; patterns
        // only JavaScript accepts match nothing.
        "regex" => Regex::new(&format!("(?i){}", list[0])).is_ok_and(|pattern| pattern.is_match(&own)),
        _ => false,
    }
}

// ── Scopes, filters and sorting ──────────────────────────────────────────

/// `folderTree(data, id)`: folder ids under `id`, itself included.
pub fn folder_tree(data: &LibraryData, id: &str) -> HashSet<String> {
    let mut out = HashSet::from([id.to_owned()]);
    let mut grew = true;
    while grew {
        grew = false;
        for folder in data.folders.iter() {
            if let Some(parent) = &folder.parent
                && out.contains(parent)
                && !out.contains(&folder.id)
            {
                out.insert(folder.id.clone());
                grew = true;
            }
        }
    }
    out
}

/// `inScope(item, scope, data, now, withSubfolders)`.
pub fn in_scope(item: &LibraryItem, scope: &Scope, data: &LibraryData, now: f64, with_subfolders: bool) -> bool {
    let deleted = item.deleted.is_some_and(|d| d != 0.);
    if *scope == Scope::Trash {
        return deleted;
    }
    if deleted {
        return false;
    }
    match scope {
        Scope::All | Scope::Random => true,
        Scope::Uncategorized => item.folders.is_empty(),
        Scope::Untagged => item.tags.is_empty(),
        Scope::Recent => now - item.added <= 7. * DAY,
        Scope::Tag { tag } => {
            let tag = tag.to_lowercase();
            item.tags.iter().any(|own| own.to_lowercase() == tag)
        }
        Scope::Folder { id } => {
            if with_subfolders {
                let ids = folder_tree(data, id);
                item.folders.iter().any(|folder| ids.contains(folder))
            } else {
                item.folders.iter().any(|folder| folder == id)
            }
        }
        Scope::Smart { id } => {
            // A nested smart folder narrows its parent.
            let names = |id: &str| data.folder(id).map(|f| f.name.clone());
            let mut smart = data.smart_folders.iter().find(|f| f.id == *id);
            let mut steps = 0;
            while let Some(folder) = smart {
                if steps >= 16 {
                    break;
                }
                if !matches_group(item, &folder.rules, now, &names) {
                    return false;
                }
                smart = folder.parent.as_ref().and_then(|parent| data.smart_folders.iter().find(|f| f.id == *parent));
                steps += 1;
            }
            data.smart_folders.iter().any(|f| f.id == *id)
        }
        Scope::Trash => unreachable!(),
    }
}

/// `matchesFilters(item, filters)`.
pub fn matches_filters(item: &LibraryItem, filters: &Filters) -> bool {
    if !filters.colors.is_empty() && !filters.colors.iter().all(|colour| matches_color(item, &colour.hex, colour.tolerance)) {
        return false;
    }
    if let Some(tags) = filters.tags.as_ref().filter(|t| !t.values.is_empty()) {
        let own: HashSet<String> = item.tags.iter().map(|t| t.to_lowercase()).collect();
        let wanted: Vec<String> = tags.values.iter().map(|t| t.to_lowercase()).collect();
        let ok = match tags.mode {
            TagMode::Any => wanted.iter().any(|t| own.contains(t)),
            TagMode::All => wanted.iter().all(|t| own.contains(t)),
            TagMode::None => !wanted.iter().any(|t| own.contains(t)),
        };
        if !ok {
            return false;
        }
    }
    if !filters.folders.is_empty() && !item.folders.iter().any(|folder| filters.folders.contains(folder)) {
        return false;
    }
    if let Some(rating) = &filters.rating {
        let own = item.rating.unwrap_or(0);
        if if rating.exact { own != rating.min } else { own < rating.min } {
            return false;
        }
    }
    if !filters.kinds.is_empty() && !filters.kinds.iter().any(|kind| kind == file_kind(&item.ext).as_str()) {
        return false;
    }
    if !filters.exts.is_empty() && !filters.exts.contains(&item.ext) {
        return false;
    }
    if !filters.shapes.is_empty() {
        match shape_of(item.w, item.h) {
            Some(shape) if filters.shapes.contains(&shape) => {}
            _ => return false,
        }
    }
    let in_range = |value: Option<f64>, range: Option<(f64, f64)>| range.is_none_or(|(lo, hi)| value.is_some_and(|v| v >= lo && v <= hi));
    if !in_range(Some(item.size), filters.size)
        || !in_range(item.w, filters.width)
        || !in_range(item.h, filters.height)
        || !in_range(Some(item.added), filters.added)
    {
        return false;
    }
    if filters.has_url.is_some_and(|wanted| item.url.is_some() != wanted) {
        return false;
    }
    if filters.has_note.is_some_and(|wanted| item.note.is_some() != wanted) {
        return false;
    }
    true
}

/// `shuffleKey(id, seed)`: a stable pseudo-random order for one seed.
pub fn shuffle_key(id: &str, seed: f64) -> u32 {
    let mut h = js::to_int32(seed) as u32;
    for unit in id.encode_utf16() {
        h = (h ^ u32::from(unit)).wrapping_mul(2654435761);
    }
    h ^ (h >> 15)
}

fn compare_numbers(a: f64, b: f64) -> Ordering {
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}

/// `sortItems(items, sort, seed)`: stable, ties broken by id.
pub fn sort_items(items: &mut [Arc<LibraryItem>], sort: Sort, seed: f64) {
    let random: HashMap<*const LibraryItem, u32> = if sort.key == SortKey::Random {
        items.iter().map(|item| (Arc::as_ptr(item), shuffle_key(&item.id, seed))).collect()
    } else {
        HashMap::new()
    };
    let compare = |a: &LibraryItem, b: &LibraryItem| -> Ordering {
        match sort.key {
            SortKey::Added => compare_numbers(a.added, b.added),
            SortKey::Modified => compare_numbers(a.modified, b.modified),
            SortKey::Name => js::collate_names(&a.name, &b.name),
            SortKey::Ext => js::locale_compare(&a.ext, &b.ext).then_with(|| js::collate_names(&a.name, &b.name)),
            SortKey::Size => compare_numbers(a.size, b.size),
            SortKey::Dimensions => compare_numbers(a.w.unwrap_or(0.) * a.h.unwrap_or(0.), b.w.unwrap_or(0.) * b.h.unwrap_or(0.)),
            SortKey::Rating => a.rating.unwrap_or(0).cmp(&b.rating.unwrap_or(0)),
            SortKey::Random => random[&(a as *const _)].cmp(&random[&(b as *const _)]),
        }
    };
    items.sort_by(|a, b| {
        let order = compare(a, b);
        let order = if sort.descending { order.reverse() } else { order };
        order.then_with(|| if js::compare_utf16(&a.id, &b.id) == Ordering::Less { Ordering::Less } else { Ordering::Greater })
    });
}

/// What the grid asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct QueryInput {
    pub scope: Scope,
    pub search: String,
    pub filters: Filters,
    pub sort: Sort,
    pub seed: f64,
    pub with_subfolders: bool,
    pub now: f64,
}

/// `parseQuery(query)`: `a OR b` matches either side; each side is its own
/// list of terms.
pub fn parse_query(query: &str) -> Vec<Vec<SearchTerm>> {
    let all: Vec<Vec<SearchTerm>> = OR.split(query).map(parse_search).collect();
    let count = all.len();
    all.into_iter().filter(|terms| !terms.is_empty() || count == 1).collect()
}

/// `queryItems(data, input)`: the grid's items, in order.
pub fn query_items(data: &LibraryData, input: &QueryInput) -> Vec<Arc<LibraryItem>> {
    let alternatives = parse_query(&input.search);
    let names: HashMap<&str, &str> = data.folders.iter().map(|folder| (folder.id.as_str(), folder.name.as_str())).collect();
    let folder_names = |id: &str| names.get(id).map(|name| (*name).to_owned());
    let mut items: Vec<Arc<LibraryItem>> = data
        .items
        .iter()
        .filter(|item| {
            in_scope(item, &input.scope, data, input.now, input.with_subfolders)
                && if alternatives.len() <= 1 {
                    matches_search(item, alternatives.first().map_or(&[][..], Vec::as_slice), &folder_names)
                } else {
                    alternatives.iter().any(|terms| matches_search(item, terms, &folder_names))
                }
                && matches_filters(item, &input.filters)
        })
        .cloned()
        .collect();
    let sort = match input.scope {
        Scope::Random => Sort { key: SortKey::Random, descending: false },
        Scope::Trash => Sort { key: SortKey::Added, descending: true },
        _ => input.sort,
    };
    sort_items(&mut items, sort, input.seed);
    items
}

/// The sidebar's counts, in one pass (`libraryCounts`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counts {
    pub all: usize,
    pub uncategorized: usize,
    pub untagged: usize,
    pub trash: usize,
    pub folders: HashMap<String, usize>,
    pub tags: HashMap<String, usize>,
}

pub fn library_counts(data: &LibraryData) -> Counts {
    let mut counts = Counts::default();
    for item in data.items.iter() {
        if item.deleted.is_some_and(|d| d != 0.) {
            counts.trash += 1;
            continue;
        }
        counts.all += 1;
        if item.folders.is_empty() {
            counts.uncategorized += 1;
        }
        if item.tags.is_empty() {
            counts.untagged += 1;
        }
        for folder in &item.folders {
            *counts.folders.entry(folder.clone()).or_default() += 1;
        }
        for tag in &item.tags {
            *counts.tags.entry(tag.clone()).or_default() += 1;
        }
    }
    counts
}

/// File kinds with counts, in the order they first appear (`kinds()`).
pub fn kinds(data: &LibraryData) -> Vec<(FileKind, usize)> {
    let mut out: Vec<(FileKind, usize)> = Vec::new();
    for item in data.items.iter().filter(|item| !item.deleted.is_some_and(|d| d != 0.)) {
        let kind = file_kind(&item.ext);
        match out.iter_mut().find(|(k, _)| *k == kind) {
            Some(entry) => entry.1 += 1,
            None => out.push((kind, 1)),
        }
    }
    out
}
