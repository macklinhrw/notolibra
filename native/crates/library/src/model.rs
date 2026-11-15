//! Library records (`src/library/model.ts`). A library is one Markdown note;
//! its files are ordinary vault files (usually in a folder beside the note)
//! referenced as `[[path]]`, so renames and moves rewrite them. Folders are
//! virtual and an item can be in several, as in Eagle. Times are milliseconds
//! since the epoch.
//!
//! Records are parsed from untrusted JSON exactly as `parseItem`/`parseData`
//! validate it, and written with the key order that parsing produces. The
//! Electron app writes some records in another key order right after an edit
//! (its controller rebuilds objects with spreads, which put patched keys
//! last) and returns to the parse order once it reads the note again; the
//! native app always writes the parse order, which the Electron app reads
//! back unchanged.

use crate::js;
use canvas_core::json::{self, Map, Value};
use std::sync::{Arc, OnceLock};

/// One file in the library.
#[derive(Debug)]
pub struct LibraryItem {
    pub id: String,
    /// `[[path]]` (or a bare path).
    pub src: String,
    pub name: String,
    pub ext: String,
    pub size: f64,
    pub w: Option<f64>,
    pub h: Option<f64>,
    pub duration: Option<f64>,
    pub added: f64,
    pub modified: f64,
    pub tags: Vec<String>,
    pub folders: Vec<String>,
    /// 1–5.
    pub rating: Option<u8>,
    pub url: Option<String>,
    pub note: Option<String>,
    /// Dominant colours, most first: `rrggbb` with the share of the image in percent.
    pub palette: Option<Vec<(String, f64)>>,
    /// In the trash since this time.
    pub deleted: Option<f64>,
    /// Folded search text and the written record, made once per record (the
    /// TypeScript's `WeakMap`s). A clone starts without them.
    pub(crate) haystack: OnceLock<crate::query::Haystack>,
    pub(crate) record: OnceLock<String>,
}

impl Clone for LibraryItem {
    fn clone(&self) -> Self {
        LibraryItem {
            id: self.id.clone(),
            src: self.src.clone(),
            name: self.name.clone(),
            ext: self.ext.clone(),
            size: self.size,
            w: self.w,
            h: self.h,
            duration: self.duration,
            added: self.added,
            modified: self.modified,
            tags: self.tags.clone(),
            folders: self.folders.clone(),
            rating: self.rating,
            url: self.url.clone(),
            note: self.note.clone(),
            palette: self.palette.clone(),
            deleted: self.deleted,
            haystack: OnceLock::new(),
            record: OnceLock::new(),
        }
    }
}

impl PartialEq for LibraryItem {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.src == other.src
            && self.name == other.name
            && self.ext == other.ext
            && self.size == other.size
            && self.w == other.w
            && self.h == other.h
            && self.duration == other.duration
            && self.added == other.added
            && self.modified == other.modified
            && self.tags == other.tags
            && self.folders == other.folders
            && self.rating == other.rating
            && self.url == other.url
            && self.note == other.note
            && self.palette == other.palette
            && self.deleted == other.deleted
    }
}

impl LibraryItem {
    /// An item with the required fields; the rest empty.
    pub fn new(
        id: impl Into<String>,
        src: impl Into<String>,
        name: impl Into<String>,
        ext: impl Into<String>,
        size: f64,
        added: f64,
    ) -> Self {
        LibraryItem {
            id: id.into(),
            src: src.into(),
            name: name.into(),
            ext: ext.into(),
            size,
            w: None,
            h: None,
            duration: None,
            added,
            modified: added,
            tags: Vec::new(),
            folders: Vec::new(),
            rating: None,
            url: None,
            note: None,
            palette: None,
            deleted: None,
            haystack: OnceLock::new(),
            record: OnceLock::new(),
        }
    }

    /// The vault path of the item's file.
    pub fn path(&self) -> String {
        item_path(&self.src)
    }

    pub fn kind(&self) -> FileKind {
        file_kind(&self.ext)
    }
}

pub const FOLDER_COLORS: [FolderColor; 8] = [
    FolderColor::Red,
    FolderColor::Orange,
    FolderColor::Yellow,
    FolderColor::Green,
    FolderColor::Aqua,
    FolderColor::Blue,
    FolderColor::Purple,
    FolderColor::Pink,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FolderColor {
    Red,
    Orange,
    Yellow,
    Green,
    Aqua,
    Blue,
    Purple,
    Pink,
}

impl FolderColor {
    pub fn as_str(self) -> &'static str {
        match self {
            FolderColor::Red => "red",
            FolderColor::Orange => "orange",
            FolderColor::Yellow => "yellow",
            FolderColor::Green => "green",
            FolderColor::Aqua => "aqua",
            FolderColor::Blue => "blue",
            FolderColor::Purple => "purple",
            FolderColor::Pink => "pink",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        FOLDER_COLORS.into_iter().find(|color| color.as_str() == value)
    }

    fn of(value: Option<&Value>) -> Option<Self> {
        value.and_then(Value::as_str).and_then(Self::parse)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LibraryFolder {
    pub id: String,
    pub name: String,
    pub parent: Option<String>,
    pub order: String,
    pub color: Option<FolderColor>,
    pub description: Option<String>,
    pub icon: Option<String>,
}

impl LibraryFolder {
    pub fn new(id: impl Into<String>, name: impl Into<String>, order: impl Into<String>) -> Self {
        LibraryFolder { id: id.into(), name: name.into(), parent: None, order: order.into(), color: None, description: None, icon: None }
    }
}

/// A smart-folder rule (after Eagle's): a field, an operator and a value.
/// Field and operator names are kept as written, so names this version
/// doesn't know survive a round trip (the TypeScript casts them unchecked);
/// see [`crate::query::matches_rule`] for the ones it evaluates.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub field: String,
    pub op: String,
    /// Any JSON: a string, a number, or a list of them.
    pub value: Option<Value>,
    /// `kb`, `mb`, `s`, `m` or `h` (any string is kept).
    pub unit: Option<String>,
}

impl Rule {
    pub fn new(field: &str, op: &str, value: Option<Value>) -> Self {
        Rule { field: field.into(), op: op.into(), value, unit: None }
    }
}

/// A folder's groups must all pass; each group matches all or any of its
/// rules and can be negated.
#[derive(Clone, Debug, PartialEq)]
pub struct RuleGroup {
    /// `match: 'all'` (else `'any'`).
    pub all: bool,
    pub not: bool,
    pub rules: Vec<RuleNode>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RuleNode {
    Rule(Rule),
    Group(RuleGroup),
}

#[derive(Clone, Debug, PartialEq)]
pub struct SmartFolder {
    pub id: String,
    pub name: String,
    pub parent: Option<String>,
    pub order: String,
    pub color: Option<FolderColor>,
    pub rules: RuleGroup,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TagGroup {
    pub id: String,
    pub name: String,
    pub color: Option<FolderColor>,
    pub tags: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShortcutKind {
    Folder,
    Smart,
    Tag,
}

impl ShortcutKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ShortcutKind::Folder => "folder",
            ShortcutKind::Smart => "smart",
            ShortcutKind::Tag => "tag",
        }
    }
}

/// A quick-access entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Shortcut {
    pub kind: ShortcutKind,
    pub id: String,
}

/// The whole library. Each list is shared between undo snapshots and only
/// replaced when an edit changes it; items are shared one by one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LibraryData {
    pub items: Arc<Vec<Arc<LibraryItem>>>,
    pub folders: Arc<Vec<LibraryFolder>>,
    pub smart_folders: Arc<Vec<SmartFolder>>,
    pub tag_groups: Arc<Vec<TagGroup>>,
    pub quick_access: Arc<Vec<Shortcut>>,
    pub starred_tags: Arc<Vec<String>>,
}

impl LibraryData {
    /// A library holding these items and nothing else.
    pub fn with_items(items: Vec<LibraryItem>) -> Self {
        LibraryData { items: Arc::new(items.into_iter().map(Arc::new).collect()), ..Default::default() }
    }

    pub fn item(&self, id: &str) -> Option<&Arc<LibraryItem>> {
        self.items.iter().find(|item| item.id == id)
    }

    pub fn folder(&self, id: &str) -> Option<&LibraryFolder> {
        self.folders.iter().find(|folder| folder.id == id)
    }

    /// Whether every list is the same shared list as in `other` (the
    /// TypeScript's identity check for "the edit changed nothing").
    pub(crate) fn same_lists(&self, other: &LibraryData) -> bool {
        Arc::ptr_eq(&self.items, &other.items)
            && Arc::ptr_eq(&self.folders, &other.folders)
            && Arc::ptr_eq(&self.smart_folders, &other.smart_folders)
            && Arc::ptr_eq(&self.tag_groups, &other.tag_groups)
            && Arc::ptr_eq(&self.quick_access, &other.quick_access)
            && Arc::ptr_eq(&self.starred_tags, &other.starred_tags)
    }
}

// ── Validation ───────────────────────────────────────────────────────────

/// `/^[A-Za-z0-9_-]{1,64}$/`.
pub fn valid_id(value: &str) -> bool {
    !value.is_empty() && value.len() <= 64 && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn id_of(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str).filter(|id| valid_id(id))
}

/// `text(value, limit)`: a string, cut to `limit` UTF-16 units.
fn text(value: Option<&Value>, limit: usize) -> Option<String> {
    value.and_then(Value::as_str).map(|s| js::slice(s, limit).to_owned())
}

/// `number(value)`: a finite number.
fn number(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64).filter(|n| n.is_finite())
}

/// `strings(value, limit)`: distinct trimmed non-empty strings of at most 200
/// units, at most `limit` of them.
fn strings(value: Option<&Value>, limit: usize) -> Vec<String> {
    let Some(list) = value.and_then(Value::as_array) else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    for entry in list {
        let Some(s) = entry.as_str() else { continue };
        if js::trim(s).is_empty() {
            continue;
        }
        let clean = js::slice(js::trim(s), 200).to_owned();
        if !out.contains(&clean) {
            out.push(clean);
        }
    }
    out.truncate(limit);
    out
}

/// `[[path]]` (as stored, so renames rewrite it) to the vault path; also
/// accepts a bare path.
pub fn item_path(src: &str) -> String {
    let inner = if src.starts_with("[[") && src.ends_with("]]") && src.len() >= 4 {
        src[2..src.len() - 2].split('|').next().unwrap_or("")
    } else {
        src
    };
    js::trim(inner.trim_start_matches('/')).to_owned()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileKind {
    Image,
    Video,
    Audio,
    Pdf,
    Text,
    Font,
    Model,
    Other,
}

impl FileKind {
    pub const ALL: [FileKind; 8] = [
        FileKind::Image,
        FileKind::Video,
        FileKind::Audio,
        FileKind::Pdf,
        FileKind::Text,
        FileKind::Font,
        FileKind::Model,
        FileKind::Other,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            FileKind::Image => "image",
            FileKind::Video => "video",
            FileKind::Audio => "audio",
            FileKind::Pdf => "pdf",
            FileKind::Text => "text",
            FileKind::Font => "font",
            FileKind::Model => "model",
            FileKind::Other => "other",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }

    /// The filter bar's label (`kindLabels`).
    pub fn label(self) -> &'static str {
        match self {
            FileKind::Image => "Images",
            FileKind::Video => "Video",
            FileKind::Audio => "Audio",
            FileKind::Pdf => "PDF",
            FileKind::Text => "Text",
            FileKind::Font => "Fonts",
            FileKind::Model => "3D",
            FileKind::Other => "Other",
        }
    }
}

fn ext_in(ext: &str, list: &[&str]) -> bool {
    let lower = ext.to_ascii_lowercase();
    list.contains(&lower.as_str())
}

/// `fileKind(ext)`.
pub fn file_kind(ext: &str) -> FileKind {
    if ext_in(ext, &["png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "svg", "ico", "heic", "heif", "tif", "tiff"]) {
        FileKind::Image
    } else if ext_in(ext, &["mp4", "m4v", "mov", "webm", "mkv", "avi"]) {
        FileKind::Video
    } else if ext_in(ext, &["mp3", "m4a", "wav", "ogg", "flac", "aac", "aif", "aiff"]) {
        FileKind::Audio
    } else if ext_in(ext, &["pdf"]) {
        FileKind::Pdf
    } else if ext_in(ext, &["txt", "md", "json", "csv", "htm", "html", "css", "js", "ts"]) {
        FileKind::Text
    } else if ext_in(ext, &["ttf", "otf", "woff", "woff2"]) {
        FileKind::Font
    } else if ext_in(ext, &["obj", "fbx", "glb", "gltf", "stl", "blend"]) {
        FileKind::Model
    } else {
        FileKind::Other
    }
}

/// `decodable(ext)`: images the Electron page decodes itself (others show
/// their system thumbnail).
pub fn decodable(ext: &str) -> bool {
    ext_in(ext, &["png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "svg"])
}

const ID_ALPHABET: &[u8; 64] = b"abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-_";

/// `newId(prefix)`: the prefix and ten random characters.
pub fn new_id(prefix: &str) -> String {
    let mut bytes = [0u8; 10];
    let _ = getrandom::fill(&mut bytes);
    id_from_bytes(prefix, &bytes)
}

/// `newId` from given random bytes.
pub fn id_from_bytes(prefix: &str, bytes: &[u8]) -> String {
    let mut out = prefix.to_owned();
    out.extend(bytes.iter().map(|byte| ID_ALPHABET[(byte & 63) as usize] as char));
    out
}

/// `Math.random()`: a uniform number in [0, 1).
pub fn random_unit() -> f64 {
    let mut bytes = [0u8; 8];
    let _ = getrandom::fill(&mut bytes);
    (u64::from_le_bytes(bytes) >> 11) as f64 / (1u64 << 53) as f64
}

// ── Parsing ──────────────────────────────────────────────────────────────

/// `parseItem(value)`: an item, or `None` for records this version can't use.
pub fn parse_item(value: &Value) -> Option<LibraryItem> {
    let r = value.as_object()?;
    let id = id_of(r.get("id"))?;
    let src = text(r.get("src"), 2048).filter(|s| !s.is_empty())?;
    let path = item_path(&src);
    if path.is_empty() {
        return None;
    }
    let name = text(r.get("name"), 500).unwrap_or_else(|| {
        let file = path.rsplit('/').next().unwrap_or("");
        match file.rfind('.') {
            Some(at) if at + 1 < file.len() => file[..at].to_owned(),
            _ => file.to_owned(),
        }
    });
    let ext = text(r.get("ext"), 16).unwrap_or_else(|| path.rsplit('.').next().unwrap_or("").to_owned()).to_lowercase();
    let added = number(r.get("added")).unwrap_or(0.);
    let mut item = LibraryItem::new(id, src, name, ext, number(r.get("size")).unwrap_or(0.).max(0.), added);
    item.modified = number(r.get("modified")).or(number(r.get("added"))).unwrap_or(0.);
    item.tags = strings(r.get("tags"), 500);
    item.folders = strings(r.get("folders"), 500).into_iter().filter(|id| valid_id(id)).collect();
    let positive = |key: &str| number(r.get(key)).filter(|v| *v > 0.);
    item.w = positive("w");
    item.h = positive("h");
    item.duration = positive("duration");
    if let Some(rating) = number(r.get("rating")).filter(|r| *r != 0. && (1. ..=5.).contains(r)) {
        item.rating = Some(js::round(rating) as u8);
    }
    item.url = text(r.get("url"), 4096).filter(|s| !s.is_empty());
    item.note = text(r.get("note"), 100_000).filter(|s| !s.is_empty());
    if let Some(list) = r.get("palette").and_then(Value::as_array) {
        let palette: Vec<(String, f64)> = list
            .iter()
            .filter_map(|entry| {
                let pair = entry.as_array()?;
                let hex = pair.first()?.as_str()?;
                let share = pair.get(1)?.as_f64()?;
                (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then(|| (hex.to_ascii_lowercase(), share.clamp(0., 100.)))
            })
            .take(16)
            .collect();
        item.palette = Some(palette);
    }
    item.deleted = number(r.get("deleted")).filter(|d| *d != 0.);
    Some(item)
}

/// `itemJson(item)`: one compact record; defaults are left out.
pub fn item_json(item: &LibraryItem) -> String {
    let mut out = Map::new();
    out.insert("id", Value::from(item.id.as_str()));
    out.insert("src", Value::from(item.src.as_str()));
    out.insert("name", Value::from(item.name.as_str()));
    out.insert("ext", Value::from(item.ext.as_str()));
    out.insert("size", Value::Number(item.size));
    if let Some(w) = item.w.filter(|w| *w != 0.) {
        out.insert("w", Value::Number(js::round(w)));
    }
    if let Some(h) = item.h.filter(|h| *h != 0.) {
        out.insert("h", Value::Number(js::round(h)));
    }
    if let Some(duration) = item.duration.filter(|d| *d != 0.) {
        out.insert("duration", Value::Number(js::round(duration * 100.) / 100.));
    }
    out.insert("added", Value::Number(item.added));
    out.insert("modified", Value::Number(item.modified));
    if !item.tags.is_empty() {
        out.insert("tags", Value::from(item.tags.clone()));
    }
    if !item.folders.is_empty() {
        out.insert("folders", Value::from(item.folders.clone()));
    }
    if let Some(rating) = item.rating.filter(|r| *r != 0) {
        out.insert("rating", Value::Number(f64::from(rating)));
    }
    if let Some(url) = item.url.as_deref().filter(|u| !u.is_empty()) {
        out.insert("url", Value::from(url));
    }
    if let Some(note) = item.note.as_deref().filter(|n| !n.is_empty()) {
        out.insert("note", Value::from(note));
    }
    if let Some(palette) = item.palette.as_ref().filter(|p| !p.is_empty()) {
        let list = palette
            .iter()
            .map(|(hex, share)| Value::Array(vec![Value::from(hex.as_str()), Value::Number(js::round(share * 10.) / 10.)]))
            .collect();
        out.insert("palette", Value::Array(list));
    }
    if let Some(deleted) = item.deleted.filter(|d| *d != 0.) {
        out.insert("deleted", Value::Number(deleted));
    }
    json::stringify(&Value::Object(out))
}

/// `parseRule(value, depth)`.
pub fn parse_rule(value: &Value, depth: usize) -> Option<RuleNode> {
    let r = value.as_object()?;
    if depth > 8 {
        return None;
    }
    match r.get("match").and_then(Value::as_str) {
        Some(m @ ("all" | "any")) => {
            let rules = r
                .get("rules")
                .and_then(Value::as_array)
                .map(|list| list.iter().take(100).filter_map(|rule| parse_rule(rule, depth + 1)).collect())
                .unwrap_or_default();
            Some(RuleNode::Group(RuleGroup { all: m == "all", not: r.get("not") == Some(&Value::Bool(true)), rules }))
        }
        _ => {
            let field = r.get("field")?.as_str()?;
            let op = r.get("op")?.as_str()?;
            Some(RuleNode::Rule(Rule {
                field: field.into(),
                op: op.into(),
                value: r.get("value").cloned(),
                unit: r.get("unit").and_then(Value::as_str).map(str::to_owned),
            }))
        }
    }
}

pub fn rule_value(node: &RuleNode) -> Value {
    match node {
        RuleNode::Group(group) => group_value(group),
        RuleNode::Rule(rule) => {
            let mut out = Map::new();
            out.insert("field", Value::from(rule.field.as_str()));
            out.insert("op", Value::from(rule.op.as_str()));
            if let Some(value) = &rule.value {
                out.insert("value", value.clone());
            }
            if let Some(unit) = &rule.unit {
                out.insert("unit", Value::from(unit.as_str()));
            }
            Value::Object(out)
        }
    }
}

pub fn group_value(group: &RuleGroup) -> Value {
    let mut out = Map::new();
    out.insert("match", Value::from(if group.all { "all" } else { "any" }));
    if group.not {
        out.insert("not", Value::Bool(true));
    }
    out.insert("rules", Value::Array(group.rules.iter().map(rule_value).collect()));
    Value::Object(out)
}

pub fn folder_value(folder: &LibraryFolder) -> Value {
    let mut out = Map::new();
    out.insert("id", Value::from(folder.id.as_str()));
    out.insert("name", Value::from(folder.name.as_str()));
    out.insert("order", Value::from(folder.order.as_str()));
    if let Some(parent) = &folder.parent {
        out.insert("parent", Value::from(parent.as_str()));
    }
    if let Some(color) = folder.color {
        out.insert("color", Value::from(color.as_str()));
    }
    if let Some(description) = folder.description.as_deref().filter(|d| !d.is_empty()) {
        out.insert("description", Value::from(description));
    }
    if let Some(icon) = folder.icon.as_deref().filter(|i| !i.is_empty()) {
        out.insert("icon", Value::from(icon));
    }
    Value::Object(out)
}

pub fn smart_folder_value(folder: &SmartFolder) -> Value {
    let mut out = Map::new();
    out.insert("id", Value::from(folder.id.as_str()));
    out.insert("name", Value::from(folder.name.as_str()));
    out.insert("order", Value::from(folder.order.as_str()));
    out.insert("rules", group_value(&folder.rules));
    if let Some(parent) = &folder.parent {
        out.insert("parent", Value::from(parent.as_str()));
    }
    if let Some(color) = folder.color {
        out.insert("color", Value::from(color.as_str()));
    }
    Value::Object(out)
}

pub fn tag_group_value(group: &TagGroup) -> Value {
    let mut out = Map::new();
    out.insert("id", Value::from(group.id.as_str()));
    out.insert("name", Value::from(group.name.as_str()));
    out.insert("tags", Value::from(group.tags.clone()));
    if let Some(color) = group.color {
        out.insert("color", Value::from(color.as_str()));
    }
    Value::Object(out)
}

pub fn shortcut_value(entry: &Shortcut) -> Value {
    let mut out = Map::new();
    out.insert("type", Value::from(entry.kind.as_str()));
    out.insert("id", Value::from(entry.id.as_str()));
    Value::Object(out)
}

/// `parseData(record)`: the library and the item records this version can't
/// read (kept as they are).
pub fn parse_data(record: &Map) -> (LibraryData, Vec<Value>) {
    let mut items = Vec::new();
    let mut unknown = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for value in record.get("items").and_then(Value::as_array).unwrap_or(&[]) {
        match parse_item(value) {
            Some(item) if seen.insert(item.id.clone()) => items.push(Arc::new(item)),
            _ => unknown.push(value.clone()),
        }
    }
    let objects =
        |key: &str| record.get(key).and_then(Value::as_array).unwrap_or(&[]).iter().filter_map(Value::as_object).collect::<Vec<&Map>>();
    let mut folders = Vec::new();
    for r in objects("folders") {
        let (Some(id), Some(name)) = (id_of(r.get("id")), r.get("name").and_then(Value::as_str)) else { continue };
        let name = js::slice(name, 200);
        folders.push(LibraryFolder {
            id: id.into(),
            name: if name.is_empty() { "Folder".into() } else { name.into() },
            order: r.get("order").and_then(Value::as_str).unwrap_or("a0").into(),
            parent: id_of(r.get("parent")).map(str::to_owned),
            color: FolderColor::of(r.get("color")),
            description: text(r.get("description"), 2000).filter(|d| !d.is_empty()),
            icon: text(r.get("icon"), 8).filter(|i| !i.is_empty()),
        });
    }
    let mut smart_folders = Vec::new();
    for r in objects("smartFolders") {
        let rules = r.get("rules").and_then(|rules| parse_rule(rules, 0));
        let (Some(id), Some(name), Some(RuleNode::Group(rules))) = (id_of(r.get("id")), r.get("name").and_then(Value::as_str), rules)
        else {
            continue;
        };
        smart_folders.push(SmartFolder {
            id: id.into(),
            name: js::slice(name, 200).into(),
            order: r.get("order").and_then(Value::as_str).unwrap_or("a0").into(),
            rules,
            parent: id_of(r.get("parent")).map(str::to_owned),
            color: FolderColor::of(r.get("color")),
        });
    }
    let mut tag_groups = Vec::new();
    for r in objects("tagGroups") {
        let (Some(id), Some(name)) = (id_of(r.get("id")), r.get("name").and_then(Value::as_str)) else { continue };
        tag_groups.push(TagGroup {
            id: id.into(),
            name: js::slice(name, 200).into(),
            tags: strings(r.get("tags"), 2000),
            color: FolderColor::of(r.get("color")),
        });
    }
    let mut quick_access = Vec::new();
    for r in objects("quickAccess") {
        let kind = match r.get("type").and_then(Value::as_str) {
            Some("folder") => ShortcutKind::Folder,
            Some("smart") => ShortcutKind::Smart,
            Some("tag") => ShortcutKind::Tag,
            _ => continue,
        };
        if let Some(id) = r.get("id").and_then(Value::as_str) {
            quick_access.push(Shortcut { kind, id: id.into() });
        }
    }
    let starred_tags = strings(record.get("starredTags"), 500);
    // Folder parents must exist and must not form a cycle; folders are
    // checked in order, each seeing the parents already removed.
    for index in 0..folders.len() {
        let mut parent = folders[index].parent.clone();
        let mut steps = 0;
        while let Some(at) = parent.take() {
            if steps >= 64 {
                break;
            }
            steps += 1;
            // `new Map(folders)`: a repeated id finds the last folder with it.
            match folders.iter().rev().find(|f| f.id == at) {
                Some(found) if at != folders[index].id => parent = found.parent.clone(),
                _ => {
                    folders[index].parent = None;
                    break;
                }
            }
        }
    }
    let data = LibraryData {
        items: Arc::new(items),
        folders: Arc::new(folders),
        smart_folders: Arc::new(smart_folders),
        tag_groups: Arc::new(tag_groups),
        quick_access: Arc::new(quick_access),
        starred_tags: Arc::new(starred_tags),
    };
    (data, unknown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_parse_as_the_typescript_validates() {
        let parse = |text: &str| parse_item(&json::parse(text).unwrap());
        assert!(parse(r#"{"id":"x","src":""}"#).is_none());
        assert_eq!(item_path("[[/A/b.png]]"), "A/b.png");
        assert_eq!(item_path("[[A/b.png|alias]]"), "A/b.png");
        let item = parse(r#"{"id":"x","src":"[[Lib/Pic.JPG]]","tags":[" a ","a","",3],"rating":4.6,"w":0,"palette":[["AABBCC",120],["zz",3]],"deleted":0}"#).unwrap();
        assert_eq!((item.name.as_str(), item.ext.as_str()), ("Pic", "jpg"));
        assert_eq!(item.tags, ["a"]);
        assert_eq!(item.rating, Some(5));
        assert_eq!(item.w, None);
        assert_eq!(item.palette, Some(vec![("aabbcc".into(), 100.)]));
        assert_eq!(item.deleted, None);
        assert_eq!(
            item_json(&item),
            r#"{"id":"x","src":"[[Lib/Pic.JPG]]","name":"Pic","ext":"jpg","size":0,"added":0,"modified":0,"tags":["a"],"rating":5,"palette":[["aabbcc",100]]}"#
        );
        assert_eq!(file_kind("PNG"), FileKind::Image);
        assert_eq!(file_kind("aif"), FileKind::Audio);
        assert!(!decodable("heic"));
        assert_eq!(id_from_bytes("i", &[0, 63, 64, 26]), "ia_a0");
    }
}
