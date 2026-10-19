//! Renaming a note, as the Electron app does it.
//!
//! - [`rename_links`]: `renameLinks` in `electron/rename-links.ts`. It edits
//!   only link destinations (wiki links, Markdown links and autolinks,
//!   reference definitions, tags, frontmatter values and drawing data), so
//!   labels, fragments, code and the rest of the note survive.
//! - [`PageResolver`]: `pageResolver` (`src/notes/pages.ts`) with the path
//!   rules of `src/shared/link-paths.ts`, which decides which links point at
//!   the renamed note.
//! - [`rename_title`]: `renameNote`'s file-name rule (`electron/vault-rename.ts`).
//!
//! The file system part (`moveFile`) lives with the note pane.
//!
//! Not modelled: the TypeScript parses with `markdownLanguage`, without the
//! editor's math and highlight syntax; here the editor's parser is used, so
//! a Markdown link written inside `$…$` math isn't treated as a link.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use markdown::NodeKind;
use regex::Regex;

use crate::frontmatter::{Frontmatter, PropertyValue, inspect_frontmatter, json_string, update_property};
use crate::tags::{inline_tags, page_name, tag_text};
use crate::text::js_trim;

/// `VaultError({ code: 'TITLE' })`'s message.
pub const TITLE_ERROR: &str = "Use a nonempty filename without slashes, #, brackets, or filename punctuation.";

/// `renameNote`'s name rule: the trimmed title without `.md`, or the error.
pub fn rename_title(title: &str) -> Result<String, &'static str> {
    let name = js_trim(title);
    let name = match name.len().checked_sub(3) {
        Some(at) if name.is_char_boundary(at) && name[at..].eq_ignore_ascii_case(".md") => &name[..at],
        _ => name,
    };
    let bad = |c: char| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '#' | '[' | ']' | '\u{00}'..='\u{1F}' | '\u{7F}');
    if name.is_empty() || name.len() + 3 > 255 || name.chars().any(bad) || name.starts_with('.') || name.ends_with(['.', ' ']) {
        return Err(TITLE_ERROR);
    }
    Ok(name.to_owned())
}

// ---------------------------------------------------------------------------
// URI components.

/// `encodeURIComponent`.
pub fn encode_uri_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// `decodeURIComponent`, or `None` where it throws.
pub fn decode_uri_component(text: &str) -> Option<String> {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            if !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// `pageLink(name)`: a `brain-note:` address.
pub fn page_link(name: &str) -> String {
    format!("brain-note:{}", encode_uri_component(&name.replace('%', "%25")))
}

/// A file URL's path, percent-encoded as `pathToFileURL(...).pathname` is.
fn file_url_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        let encode = byte <= 0x20
            || byte >= 0x7F
            || matches!(byte, b'"' | b'#' | b'<' | b'>' | b'?' | b'^' | b'`' | b'{' | b'}' | b'%' | b'\\');
        if encode {
            out.push_str(&format!("%{byte:02X}"));
        } else {
            out.push(byte as char);
        }
    }
    out
}

/// The parts of a `file:` URL that matter here: host, path and query.
struct FileUrl<'a> {
    host: String,
    path: &'a str,
    search: &'a str,
}

fn parse_file_url(text: &str) -> Option<FileUrl<'_>> {
    let rest = text.get(..5).filter(|scheme| scheme.eq_ignore_ascii_case("file:")).map(|_| &text[5..])?;
    let rest = &rest[..rest.find('#').unwrap_or(rest.len())];
    let (host, rest) = match rest.strip_prefix("//") {
        Some(after) => {
            let end = after.find(['/', '?']).unwrap_or(after.len());
            (after[..end].to_lowercase(), &after[end..])
        }
        None => (String::new(), rest),
    };
    if host.contains(':') || host.contains('@') {
        return None;
    }
    let host = if host == "localhost" { String::new() } else { host };
    let query = rest.find('?').unwrap_or(rest.len());
    Some(FileUrl { host, path: &rest[..query], search: &rest[query..] })
}

// ---------------------------------------------------------------------------
// Link paths (`src/shared/link-paths.ts`).

/// `normalizeLinkPath(value)`.
pub fn normalize_link_path(value: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in value.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." && parts.last().is_some_and(|last| *last != "..") {
            parts.pop();
        } else {
            parts.push(part);
        }
    }
    parts.join("/")
}

/// `visibleLinkPath(value)`.
pub fn visible_link_path(value: &str) -> bool {
    !value.is_empty() && !value.split('/').any(|part| part.starts_with('.') || part == "node_modules")
}

fn starts_relative(target: &str) -> bool {
    // `/^\.\.?(?:\/|$)/`
    let rest = target.strip_prefix("..").or_else(|| target.strip_prefix('.'));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// `linkPathCandidates(from, target, wiki)`: `(candidates, rooted, explicit)`.
pub fn link_path_candidates(from: &str, target: &str, wiki: bool) -> (Vec<String>, String, bool) {
    let mut directory: Vec<&str> = from.split('/').collect();
    directory.pop();
    let relative = normalize_link_path(&directory.iter().copied().chain([target]).collect::<Vec<_>>().join("/"));
    let rooted = normalize_link_path(target);
    let explicit = starts_relative(target) || target.starts_with('/');
    let candidates: Vec<String> = if starts_relative(target) {
        vec![relative]
    } else if target.starts_with('/') {
        vec![rooted.clone()]
    } else if !target.contains('/') {
        (0..=directory.len())
            .rev()
            .map(|depth| directory[..depth].iter().copied().chain([target]).collect::<Vec<_>>().join("/"))
            .collect()
    } else if wiki {
        vec![rooted.clone(), relative]
    } else {
        vec![relative, rooted.clone()]
    };
    let mut seen = HashSet::new();
    let candidates = candidates.into_iter().filter(|c| visible_link_path(c)).filter(|c| seen.insert(c.clone())).collect();
    (candidates, rooted, explicit)
}

// ---------------------------------------------------------------------------
// The page resolver (`src/notes/pages.ts`).

/// `pageResolver(vault)`: resolves a link written in one note to a vault
/// path, against a catalog (no disk reads).
///
/// It can follow a catalog's changes page by page ([`PageResolver::insert_page`],
/// [`PageResolver::remove_page`], [`PageResolver::insert_entry`],
/// [`PageResolver::remove_entry`]), giving what [`PageResolver::new`] gives
/// for the changed catalog: each name more than one page claims keeps its
/// claimants, so removing one restores the name to the other.
#[derive(Clone, Default)]
pub struct PageResolver {
    root: String,
    notes: HashSet<String>,
    paths: HashMap<String, Option<String>>,
    folders: HashSet<String>,
    occupied: HashSet<String>,
    aliases: HashMap<String, Option<String>>,
    folded: HashMap<String, Option<String>>,
    suffixes: HashMap<String, Option<String>>,
    /// Names more than one page claims, by map (`PATHS`…), with every page
    /// claiming them.
    contested: HashMap<(u8, String), Vec<String>>,
}

const PATHS: u8 = 0;
const ALIASES: u8 = 1;
const FOLDED: u8 = 2;
const SUFFIXES: u8 = 3;

/// `add(map, key, file)`: the key names `file`, or nothing (ambiguous) when
/// pages disagree.
fn claim(map: &mut HashMap<String, Option<String>>, contested: &mut HashMap<(u8, String), Vec<String>>, id: u8, key: String, file: &str) {
    match map.get(&key) {
        None => {
            map.insert(key, Some(file.to_owned()));
        }
        Some(Some(old)) if old == file => {}
        Some(Some(old)) => {
            let old = old.clone();
            contested.insert((id, key.clone()), vec![old, file.to_owned()]);
            map.insert(key, None);
        }
        Some(None) => {
            let list = contested.entry((id, key)).or_default();
            if !list.iter().any(|f| f == file) {
                list.push(file.to_owned());
            }
        }
    }
}

/// Undoes [`claim`]: a name one page is left claiming names it again.
fn release(map: &mut HashMap<String, Option<String>>, contested: &mut HashMap<(u8, String), Vec<String>>, id: u8, key: String, file: &str) {
    match map.get(&key) {
        Some(Some(old)) if old == file => {
            map.remove(&key);
        }
        Some(None) => {
            let slot = (id, key);
            if let Some(list) = contested.get_mut(&slot) {
                list.retain(|f| f != file);
                if list.len() <= 1 {
                    let left = list.pop();
                    contested.remove(&slot);
                    match left {
                        Some(only) => map.insert(slot.1, Some(only)),
                        None => map.remove(&slot.1),
                    };
                }
            }
        }
        _ => {}
    }
}

fn strip_md(text: &str) -> &str {
    match text.len().checked_sub(3) {
        Some(at) if text.is_char_boundary(at) && text[at..].eq_ignore_ascii_case(".md") => &text[..at],
        _ => text,
    }
}

/// The names a page claims, by map, each once.
fn page_keys(file: &str, aliases: &[String]) -> [Vec<String>; 4] {
    let mut keys: [Vec<String>; 4] = Default::default();
    keys[PATHS as usize].push(file.to_lowercase());
    for alias in aliases {
        keys[ALIASES as usize].push(alias.to_lowercase());
    }
    let parts: Vec<&str> = file.split('/').collect();
    for i in 0..parts.len() {
        let key = parts[i..].join("/");
        let stripped = strip_md(&key).to_owned();
        for suffix in [key.clone(), stripped] {
            keys[FOLDED as usize].push(suffix.to_lowercase());
            keys[SUFFIXES as usize].push(suffix);
        }
    }
    for list in &mut keys {
        list.sort_unstable();
        list.dedup();
    }
    keys
}

impl PageResolver {
    /// `notes`: vault-relative paths with their aliases (attachments too,
    /// with none); `folders` and `link_paths` (every file) mark occupied
    /// names.
    pub fn new(root: &str, notes: &[(String, Vec<String>)], folders: &[String], link_paths: &[String]) -> PageResolver {
        let mut resolver = PageResolver {
            root: root.trim_end_matches('/').to_owned(),
            folders: folders.iter().cloned().collect(),
            occupied: link_paths.iter().chain(folders).cloned().collect(),
            ..Default::default()
        };
        for (path, aliases) in notes {
            resolver.insert_page(path, aliases);
        }
        resolver
    }

    /// A page (a note with its aliases, or an attachment) joins.
    pub fn insert_page(&mut self, path: &str, aliases: &[String]) {
        if !self.notes.insert(path.to_owned()) {
            return;
        }
        let [paths, aliases, folded, suffixes] = page_keys(path, aliases);
        let PageResolver { paths: p, aliases: a, folded: f, suffixes: s, contested, .. } = self;
        for (map, id, keys) in [(p, PATHS, paths), (a, ALIASES, aliases), (f, FOLDED, folded), (s, SUFFIXES, suffixes)] {
            for key in keys {
                claim(map, contested, id, key, path);
            }
        }
    }

    /// A page leaves (`aliases`: those it was inserted with).
    pub fn remove_page(&mut self, path: &str, aliases: &[String]) {
        if !self.notes.remove(path) {
            return;
        }
        let [paths, aliases, folded, suffixes] = page_keys(path, aliases);
        let PageResolver { paths: p, aliases: a, folded: f, suffixes: s, contested, .. } = self;
        for (map, id, keys) in [(p, PATHS, paths), (a, ALIASES, aliases), (f, FOLDED, folded), (s, SUFFIXES, suffixes)] {
            for key in keys {
                release(map, contested, id, key, path);
            }
        }
    }

    /// A file or folder of the catalog appears (it occupies its name).
    pub fn insert_entry(&mut self, path: &str, folder: bool) {
        self.occupied.insert(path.to_owned());
        if folder {
            self.folders.insert(path.to_owned());
        } else {
            self.folders.remove(path);
        }
    }

    /// A file or folder of the catalog goes.
    pub fn remove_entry(&mut self, path: &str) {
        self.occupied.remove(path);
        self.folders.remove(path);
    }

    /// The path `raw` (a `brain-note:` address or a Markdown destination)
    /// names, written in the note `from`.
    pub fn resolve(&self, from: &str, raw: &str) -> Option<String> {
        self.resolve_state(from, raw).flatten()
    }

    /// [`PageResolver::resolve`], telling an ambiguous name (`Some(None)`,
    /// the TypeScript's `null`) from no page at all (`None`, `undefined`).
    pub fn resolve_state(&self, from: &str, raw: &str) -> Option<Option<String>> {
        if raw.is_empty() || raw.chars().any(|c| c < '\u{20}') {
            return None;
        }
        let wiki = raw.starts_with("brain-note:");
        let mut target = if wiki {
            decode_uri_component(&raw[11..])?
        } else {
            let mut t = raw.strip_prefix('<').unwrap_or(raw);
            t = t.strip_suffix('>').unwrap_or(t);
            unescape_destination(t)
        };
        if target.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("file:")) {
            let url = parse_file_url(&target)?;
            if !url.host.is_empty() {
                return None;
            }
            let absolute = decode_uri_component(url.path)?;
            let prefix = format!("{}/", self.root);
            let relative = normalize_link_path(absolute.strip_prefix(&prefix)?);
            return self.notes.contains(&relative).then_some(Some(relative));
        }
        if !wiki && has_scheme(&target) {
            return None;
        }
        if let Some(hash) = target.find('#') {
            if !wiki {
                decode_uri_component(&target[hash + 1..])?;
            }
            target.truncate(hash);
        }
        match decode_uri_component(&target) {
            Some(decoded) => target = decoded,
            None if !wiki => return None,
            None => {}
        }
        if target.is_empty() {
            return Some(Some(from.to_owned()));
        }
        if target.contains('\\') {
            return None;
        }
        let (candidates, rooted, explicit) = link_path_candidates(from, &target, wiki);
        for candidate in &candidates {
            if self.notes.contains(candidate) {
                return Some(Some(candidate.clone()));
            }
            let md = format!("{candidate}.md");
            if self.notes.contains(&md) {
                return Some(Some(md));
            }
            if wiki {
                for key in [candidate, &md] {
                    if let Some(found) = self.paths.get(&key.to_lowercase()) {
                        return Some(found.clone());
                    }
                }
            }
            if self.occupied.contains(candidate) && !(wiki && !explicit && self.folders.contains(candidate)) {
                return None;
            }
        }
        if !explicit && visible_link_path(&rooted) {
            if let Some(found) = self.suffixes.get(&rooted) {
                return Some(found.clone());
            }
            if wiki {
                let key = rooted.to_lowercase();
                return match self.folded.get(&key) {
                    Some(found) => Some(found.clone()),
                    None => self.aliases.get(&key).cloned(),
                };
            }
        }
        None
    }
}

/// `/^[a-z][a-z\d+.-]*:/i`.
fn has_scheme(text: &str) -> bool {
    let b = text.as_bytes();
    if !b.first().is_some_and(u8::is_ascii_alphabetic) {
        return false;
    }
    for &c in &b[1..] {
        if c == b':' {
            return true;
        }
        if !(c.is_ascii_alphanumeric() || matches!(c, b'+' | b'.' | b'-')) {
            return false;
        }
    }
    false
}

/// `.replace(/\\([\\()[\] ])/g, '$1')`.
fn unescape_destination(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(&next) = chars.peek()
            && matches!(next, '\\' | '(' | ')' | '[' | ']' | ' ')
        {
            out.push(next);
            chars.next();
            continue;
        }
        out.push(c);
    }
    out
}

/// `pageAliases(content)`: the note's `aliases` as page names.
pub fn page_aliases(content: &str) -> Vec<String> {
    let header = inspect_frontmatter(content);
    let Some(property) = header.properties().iter().find(|p| p.name == "aliases") else { return Vec::new() };
    let values = match &property.value {
        PropertyValue::List(items) => items.clone(),
        PropertyValue::Text(text) => vec![text.clone()],
        _ => Vec::new(),
    };
    values.iter().filter_map(|value| page_name(value)).collect()
}

// ---------------------------------------------------------------------------
// Rewriting links (`electron/rename-links.ts`).

static WIKI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\[([^\]\n|]+)(?:\|[^\]\n]*)?\]\]").expect("wiki pattern"));

/// Whether the note is a drawing, artboard or library applet note
/// (`isDrawing`, `isArtboard`, `isLibrary`): which kind.
pub fn applet_kind(content: &str) -> Option<&'static str> {
    canvas_kind(content)
}

/// `frontmatterPattern` and a `<kind>: v1` marker line, in the first 8192
/// characters (`isDrawing`, `isArtboard`, `isLibrary`).
fn canvas_kind(content: &str) -> Option<&'static str> {
    static FRONT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^---\r?\n((?s:.)*?)\r?\n---(?:\r?\n|$)").expect("front pattern"));
    if !content.starts_with("---") {
        return None;
    }
    let mut end = content.len().min(8192 * 3);
    while !content.is_char_boundary(end) {
        end -= 1;
    }
    let head: String = content[..end].chars().scan(0usize, |units, c| {
        *units += c.len_utf16();
        (*units <= 8192).then_some(c)
    }).collect();
    let front = FRONT.captures(&head)?.get(1)?.as_str();
    ["drawing", "artboard", "library"].into_iter().find(|kind| {
        front.split('\n').any(|line| {
            let line = line.strip_suffix('\r').unwrap_or(line);
            line.strip_prefix(kind)
                .and_then(|rest| rest.strip_prefix(':'))
                .is_some_and(|rest| rest.trim_matches([' ', '\t']) == "v1")
        })
    })
}

/// `canvasData(content, body)`: the fenced JSON block, its offset in the
/// body, the key holding links and the pattern of Markdown text values.
struct Canvas<'a> {
    text: &'a str,
    index: usize,
    links: &'static str,
    texts: &'static Regex,
}

fn canvas_data<'a>(content: &str, body: &'a str) -> Option<Canvas<'a>> {
    static DATA: LazyLock<HashMap<&'static str, Regex>> = LazyLock::new(|| {
        ["drawing", "artboard", "library"]
            .into_iter()
            .map(|kind| (kind, Regex::new(&format!(r"(?:^|\n)```{kind}[ \t]*\n(?s:.)*?\n```")).expect("data pattern")))
            .collect()
    });
    static DRAWING_TEXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""(?:text|label)":"((?:[^"\\]|\\.)*)""#).expect("text pattern"));
    static LIBRARY_TEXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""note":"((?:[^"\\]|\\.)*)""#).expect("note pattern"));
    static ARTBOARD_TEXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""text":"((?:[^"\\]|\\.)*)""#).expect("text pattern"));
    let kind = canvas_kind(content)?;
    let found = DATA[kind].find(body)?;
    Some(Canvas {
        text: found.as_str(),
        index: found.start(),
        links: if kind == "drawing" { "link" } else { "src" },
        texts: match kind {
            "drawing" => &DRAWING_TEXT,
            "library" => &LIBRARY_TEXT,
            _ => &ARTBOARD_TEXT,
        },
    })
}

/// `JSON.parse('"' + text + '"')`.
fn json_unescape(text: &str) -> Option<String> {
    serde_json::from_str::<String>(&format!("\"{text}\"")).ok()
}

/// `inert(json)`: backticks and `%` as JSON escapes.
fn inert(json: &str) -> String {
    json.replace('`', "\\u0060").replace('%', "\\u0025")
}

#[derive(Debug)]
struct Span {
    from: usize,
    to: usize,
    raw: String,
    wiki: bool,
    tag: bool,
    json: bool,
}

struct LinkSpans {
    header: Frontmatter,
    start: usize,
    tags: Vec<crate::tags::InlineTag>,
    spans: Vec<Span>,
}

/// `linkSpans(content)`: link destinations (body-relative) and inline tags.
fn link_spans(content: &str) -> LinkSpans {
    let header = inspect_frontmatter(content);
    let start = header.body_start().unwrap_or(0);
    if matches!(header, Frontmatter::Invalid { .. }) {
        return LinkSpans { header, start, tags: Vec::new(), spans: Vec::new() };
    }
    let tags = if content.contains('#') { inline_tags(content, &markdown::parse(content)) } else { Vec::new() };
    let body = &content[start..];
    let tree = markdown::parse(body);
    let excluded = |kind: NodeKind| {
        matches!(kind, NodeKind::InlineCode | NodeKind::FencedCode | NodeKind::CodeBlock | NodeKind::HTMLBlock | NodeKind::HTMLTag)
    };
    let mut spans = Vec::new();
    for node in tree.iter() {
        if node.kind() == NodeKind::URL && !node.ancestors().any(|a| excluded(a.kind())) {
            let (from, to) = (node.from() as usize, node.to() as usize);
            spans.push(Span { from, to, raw: body[from..to].to_owned(), wiki: false, tag: false, json: false });
        }
    }
    for found in WIKI.captures_iter(body) {
        let whole = found.get(0).unwrap();
        let target = found.get(1).unwrap();
        let index = whole.start();
        let hashed = index > 0 && body.as_bytes()[index - 1] == b'#';
        if hashed && !tags.iter().any(|tag| tag.from == start + index - 1) {
            continue;
        }
        let at = tree.resolve_inner(index as u32, 1);
        let blocked = excluded(at.kind()) || at.ancestors().any(|a| excluded(a.kind()));
        let escapes = body[..index].len() - body[..index].trim_end_matches('\\').len();
        if !blocked && escapes % 2 == 0 {
            spans.push(Span {
                from: index + 2,
                to: index + 2 + target.len(),
                raw: target.as_str().to_owned(),
                wiki: true,
                tag: hashed,
                json: false,
            });
        }
    }
    // Drawing shapes keep `"link":"[[target]]"` and artboard images
    // `"src":"[[path]]"` in their fenced data; they rename like wiki links.
    if let Some(data) = canvas_data(content, body) {
        let pattern = Regex::new(&format!(r#""{}":"\[\[((?:[^\]"\\|]|\\.)+)(?:\|(?:[^\]"\\]|\\.)*)?\]\]""#, data.links)).expect("link pattern");
        for found in pattern.captures_iter(data.text) {
            let inner = found.get(1).unwrap();
            let Some(raw) = json_unescape(inner.as_str()) else { continue };
            let from = data.index + found.get(0).unwrap().start() + data.links.len() + 6;
            spans.push(Span { from, to: from + inner.len(), raw, wiki: true, tag: false, json: true });
        }
    }
    LinkSpans { header, start, tags, spans }
}

/// `drawingTexts(content)`: Markdown inside the fenced data's JSON strings;
/// `from`/`to` bound the escaped string in the note.
fn drawing_texts(content: &str) -> Vec<(usize, usize, String)> {
    let header = inspect_frontmatter(content);
    let start = header.body_start().unwrap_or(0);
    let Some(data) = canvas_data(content, &content[start..]) else { return Vec::new() };
    let mut texts = Vec::new();
    for found in data.texts.captures_iter(data.text) {
        let inner = found.get(1).unwrap();
        let escaped = inner.as_str();
        if !escaped.contains(['[', '#', ':']) {
            continue;
        }
        let Some(value) = json_unescape(escaped) else { continue };
        let whole = found.get(0).unwrap();
        let from = start + data.index + whole.end() - escaped.len() - 1;
        texts.push((from, from + escaped.len(), value));
    }
    texts
}

/// `renameLinkTargets(content)` (`electron/rename-links.ts`): every link
/// address the note writes (wiki links as `brain-note:` addresses, tags as
/// page links, Markdown destinations, links in drawing text and in
/// frontmatter values), each once. The vault index keeps them per note, so
/// a rename reads only the notes whose targets resolve to a moved file.
pub fn rename_link_targets(content: &str) -> Vec<String> {
    let LinkSpans { header, tags, spans, .. } = link_spans(content);
    let mut targets: Vec<String> = spans
        .iter()
        .map(|span| {
            let raw = span.raw.strip_prefix('<').unwrap_or(&span.raw);
            let raw = raw.strip_suffix('>').unwrap_or(raw);
            if span.tag {
                page_link(raw)
            } else if span.wiki {
                format!("brain-note:{}", encode_uri_component(raw))
            } else {
                raw.to_owned()
            }
        })
        .collect();
    targets.extend(tags.iter().map(|tag| page_link(&tag.name)));
    for (_, _, text) in drawing_texts(content) {
        targets.extend(rename_link_targets(&text));
    }
    if let Frontmatter::Valid { properties, .. } = &header {
        if let Some(PropertyValue::List(items)) = properties.iter().find(|p| p.name == "tags").map(|p| &p.value) {
            targets.extend(items.iter().filter_map(|value| page_name(value)).map(|name| page_link(&name)));
        }
        for property in properties {
            if property.name == "tags" || property.name == "aliases" {
                continue;
            }
            let values: Vec<&str> = match &property.value {
                PropertyValue::List(items) => items.iter().map(String::as_str).collect(),
                PropertyValue::Text(text) => vec![text.as_str()],
                _ => Vec::new(),
            };
            for value in values {
                for found in WIKI.captures_iter(value) {
                    targets.push(format!("brain-note:{}", encode_uri_component(&found[1])));
                }
            }
        }
    }
    let mut seen = HashSet::new();
    targets.retain(|target| seen.insert(target.clone()));
    targets
}

/// The options of `renameLinks`.
#[derive(Clone, Copy, Debug, Default)]
pub struct RenameOptions<'a> {
    /// Rewrite every resolved link to an absolute one (the note moved
    /// folders).
    pub rebase: bool,
    /// The vault folder, for `file:` URLs.
    pub root: Option<&'a str>,
    /// Several moves at once (`old path -> new path`).
    pub paths: Option<&'a HashMap<String, String>>,
}

/// `renameLinks(content, oldPath, newPath, resolve, options)`: `resolve`
/// maps a link (a `brain-note:` address or a destination) to the vault
/// path it names in this note. Errors are `updateProperty`'s.
pub fn rename_links(
    content: &str,
    old_path: &str,
    new_path: &str,
    resolve: &dyn Fn(&str) -> Option<String>,
    options: RenameOptions,
) -> Result<String, &'static str> {
    let mapped = |file: &str| -> Option<String> {
        options
            .paths
            .and_then(|paths| paths.get(file).cloned())
            .or_else(|| (file == old_path).then(|| new_path.to_owned()))
    };
    let LinkSpans { header, start, tags, spans } = link_spans(content);
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for span in &spans {
        let raw = span.raw.strip_prefix('<').unwrap_or(&span.raw);
        let raw = raw.strip_suffix('>').unwrap_or(raw);
        if raw.starts_with('#') {
            continue;
        }
        let address = if span.tag {
            page_link(raw)
        } else if span.wiki {
            format!("brain-note:{}", encode_uri_component(raw))
        } else {
            raw.to_owned()
        };
        let Some(destination) = resolve(&address) else { continue };
        let renamed = mapped(&destination);
        if renamed.is_none() && !options.rebase {
            continue;
        }
        let resolved = renamed.unwrap_or(destination);
        let fragment = raw.find('#').map_or("", |hash| &raw[hash..]);
        let mut target = if span.wiki {
            format!("/{}", strip_md(&resolved))
        } else {
            format!("/{}", resolved.split('/').map(encode_uri_component).collect::<Vec<_>>().join("/"))
        };
        // File URL autolinks stay absolute URLs, so they stay autolinks.
        if raw.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("file:")) {
            let Some(url) = parse_file_url(raw) else { continue };
            let path = match options.root {
                Some(root) => file_url_path(&format!("{}/{}", root.trim_end_matches('/'), resolved)),
                None => {
                    let dir = &url.path[..url.path.rfind('/').map_or(0, |i| i + 1)];
                    format!("{dir}{}", encode_uri_component(resolved.rsplit('/').next().unwrap_or(&resolved)))
                }
            };
            let host = if url.host.is_empty() { String::new() } else { url.host.clone() };
            target = format!("file://{host}{path}{}", url.search);
        }
        let text = format!(
            "{}{target}{fragment}{}",
            if span.raw.starts_with('<') { "<" } else { "" },
            if span.raw.ends_with('>') { ">" } else { "" }
        );
        let text = if span.json { inert(&json_string(&text)[1..json_string(&text).len() - 1]) } else { text };
        edits.push((span.from + start, span.to + start, text));
    }
    for tag in &tags {
        if content[tag.from..tag.to].starts_with("#[[") {
            // A wiki destination, handled above.
            continue;
        }
        if let Some(destination) = resolve(&page_link(&tag.name))
            && let Some(file) = mapped(&destination).or_else(|| options.rebase.then(|| destination.clone()))
        {
            edits.push((tag.from, tag.to, tag_text(&format!("/{}", strip_md(&file)))));
        }
    }
    // Links in drawing text are rewritten inside the shape data too.
    for (from, to, value) in drawing_texts(content) {
        let next = rename_links(&value, old_path, new_path, resolve, options)?;
        if next != value {
            let json = json_string(&next);
            edits.push((from, to, inert(&json[1..json.len() - 1])));
        }
    }
    edits.sort_by(|a, b| b.0.cmp(&a.0));
    let mut result = content.to_owned();
    for (from, to, text) in edits {
        result.replace_range(from..to, &text);
    }
    if let Frontmatter::Valid { properties, .. } = &header {
        let rewrite = |value: &str| -> String {
            let mut next = value.to_owned();
            let found: Vec<_> = WIKI.captures_iter(value).map(|c| c.get(1).unwrap()).collect();
            for target in found.into_iter().rev() {
                let name = target.as_str();
                let Some(destination) = resolve(&format!("brain-note:{}", encode_uri_component(name))) else { continue };
                let renamed = mapped(&destination);
                if (renamed.is_none() && !options.rebase) || name.starts_with('#') {
                    continue;
                }
                let file = renamed.unwrap_or(destination);
                let fragment = name.find('#').map_or("", |hash| &name[hash..]);
                next.replace_range(target.start()..target.end(), &format!("/{}{fragment}", strip_md(&file)));
            }
            next
        };
        for property in properties {
            if property.name == "tags" || property.name == "aliases" {
                continue;
            }
            let value = match &property.value {
                PropertyValue::List(items) => PropertyValue::List(items.iter().map(|item| rewrite(item)).collect()),
                PropertyValue::Text(text) => PropertyValue::Text(rewrite(text)),
                other => other.clone(),
            };
            if value != property.value {
                result = update_property(&result, &property.name, &value)?;
            }
        }
        if let Some(property) = properties.iter().find(|p| p.name == "tags")
            && let PropertyValue::List(items) = &property.value
        {
            let mut changed = false;
            let values: Vec<String> = items
                .iter()
                .map(|value| {
                    let destination = page_name(value).and_then(|name| resolve(&page_link(&name)));
                    match destination.and_then(|d| mapped(&d).or_else(|| options.rebase.then_some(d))) {
                        Some(file) => {
                            changed = true;
                            format!("/{}", strip_md(&file))
                        }
                        None => value.clone(),
                    }
                })
                .collect();
            if changed {
                result = update_property(&result, "tags", &PropertyValue::List(values))?;
            }
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolver(notes: &[&str]) -> PageResolver {
        let list: Vec<(String, Vec<String>)> = notes.iter().map(|n| (n.to_string(), Vec::new())).collect();
        let mut folders: Vec<String> = Vec::new();
        for note in notes {
            let parts: Vec<&str> = note.split('/').collect();
            for i in 1..parts.len() {
                let folder = parts[..i].join("/");
                if !folders.contains(&folder) {
                    folders.push(folder);
                }
            }
        }
        let paths: Vec<String> = notes.iter().map(|n| n.to_string()).collect();
        PageResolver::new("/vault", &list, &folders, &paths)
    }

    fn rename(content: &str, from_note: &str, pages: &PageResolver, old: &str, new: &str) -> String {
        let resolve = |raw: &str| pages.resolve(from_note, raw);
        rename_links(content, old, new, &resolve, RenameOptions { root: Some("/vault"), ..Default::default() }).unwrap()
    }

    #[test]
    fn titles_follow_rename_notes_rule() {
        assert_eq!(rename_title(" 日本語 lesson.md "), Ok("日本語 lesson".to_owned()));
        for title in ["", "../escape", ".hidden", "broken/name", "hash#name", "trailing.", "dot. ", "a:b", "x[y]"] {
            assert_eq!(rename_title(title), Err(TITLE_ERROR), "{title:?}");
        }
        assert!(rename_title(&"a".repeat(253)).is_err());
        assert!(rename_title(&"a".repeat(252)).is_ok());
    }

    // tests/rename.test.ts: 'updates resolved wiki, embeds, inline and
    // reference links without changing labels, fragments or code'.
    #[test]
    fn updates_links_without_changing_labels_fragments_or_code() {
        let pages = resolver(&["Course/Original.md", "Other/Original.md", "Course/Links.md", "Other/Links.md"]);
        let content = "[[Original#Part|Keep label]] ![[Original]]\n[caption](./Original.md#Part)\n[reference][ref]\n\n[ref]: <Original.md> \"title\"\n\n`[[Original]]`\n\n```md\n[[Original]]\n```\n\\[[Original]]\n";
        let linked = rename(content, "Course/Links.md", &pages, "Course/Original.md", "Course/Renamed.md");
        assert!(linked.contains("[[/Course/Renamed#Part|Keep label]] ![[/Course/Renamed]]"), "{linked}");
        assert!(linked.contains("[caption](/Course/Renamed.md#Part)"));
        assert!(linked.contains("[ref]: </Course/Renamed.md> \"title\""));
        assert!(linked.contains("`[[Original]]`"));
        assert!(linked.contains("```md\n[[Original]]\n```"));
        assert!(linked.contains("\\[[Original]]"));
        assert_eq!(rename("[[Original]]", "Other/Links.md", &pages, "Course/Original.md", "Course/Renamed.md"), "[[Original]]");
    }

    // 'keeps file URLs valid, including Markdown autolinks'.
    #[test]
    fn keeps_file_urls_valid() {
        let pages = resolver(&["Course/Original.md", "Course/URLs.md"]);
        let url = "file:///vault/Course/Original.md#Part";
        let content = format!("[Native]({url})\n\n<{url}>\n");
        let updated = rename(&content, "Course/URLs.md", &pages, "Course/Original.md", "Course/New name.md");
        let expected = url.replace("Original.md", "New%20name.md");
        assert_eq!(updated, format!("[Native]({expected})\n\n<{expected}>\n"));
    }

    // 'reconciles cached candidates before rename, including … new aliases
    // and unused definitions'.
    #[test]
    fn aliases_and_unused_definitions() {
        let original = "---\naliases: [New alias]\n---\nOriginal";
        let notes = vec![
            ("Course/Original.md".to_owned(), page_aliases(original)),
            ("Course/Links.md".to_owned(), Vec::new()),
            ("Added.md".to_owned(), Vec::new()),
        ];
        let folders = vec!["Course".to_owned()];
        let paths: Vec<String> = notes.iter().map(|n| n.0.clone()).collect();
        let pages = PageResolver::new("/vault", &notes, &folders, &paths);
        assert_eq!(
            rename("[[New alias]]\n\n[unused]: ./Original.md", "Course/Links.md", &pages, "Course/Original.md", "Course/New.md"),
            "[[/Course/New]]\n\n[unused]: /Course/New.md"
        );
        assert_eq!(rename("[[Course/Original]]", "Added.md", &pages, "Course/Original.md", "Course/New.md"), "[[/Course/New]]");
    }

    #[test]
    fn tags_frontmatter_and_drawing_data() {
        let pages = resolver(&["Topic.md", "Notes/A.md"]);
        let content = "---\nrelated: [\"[[Topic#H]]\", \"x\"]\nsource: \"[[Topic]]\"\ntags: [Topic, other]\n---\nSee #Topic and #[[Topic]].\n";
        let updated = rename(content, "Notes/A.md", &pages, "Topic.md", "Subject.md");
        assert_eq!(
            updated,
            "---\nrelated: [\"[[/Subject#H]]\",\"x\"]\nsource: \"[[/Subject]]\"\ntags: [\"/Subject\",\"other\"]\n---\nSee #/Subject and #[[/Subject]].\n"
        );
        let drawing = "---\ndrawing: v1\n---\n```drawing\n{\"shapes\":[{\"link\":\"[[Topic]]\",\"text\":\"see [[Topic]]\"}]}\n```\n";
        let updated = rename(drawing, "Notes/A.md", &pages, "Topic.md", "Subject.md");
        assert!(updated.contains("\"link\":\"[[/Subject]]\""), "{updated}");
        assert!(updated.contains("\"text\":\"see [[/Subject]]\""), "{updated}");
    }

    #[test]
    fn resolver_matches_page_resolution() {
        let pages = resolver(&["Course/Original.md", "Other/Original.md", "Top.md", "Course/Sub/Deep.md"]);
        assert_eq!(pages.resolve("Course/Links.md", "brain-note:Original").as_deref(), Some("Course/Original.md"));
        assert_eq!(pages.resolve("Links.md", "brain-note:Original"), None, "ambiguous suffix");
        assert_eq!(pages.resolve("Course/Links.md", "brain-note:top").as_deref(), Some("Top.md"));
        assert_eq!(pages.resolve("Course/Links.md", "./Original.md").as_deref(), Some("Course/Original.md"));
        assert_eq!(pages.resolve("Course/Links.md", "Sub/Deep.md").as_deref(), Some("Course/Sub/Deep.md"));
        assert_eq!(pages.resolve("Course/Links.md", "https://x.org/Original.md"), None);
        assert_eq!(pages.resolve("Course/Links.md", "#Part").as_deref(), Some("Course/Links.md"));
        assert_eq!(pages.resolve("x.md", "brain-note:Deep").as_deref(), Some("Course/Sub/Deep.md"));
    }

    #[test]
    fn link_targets_cover_every_link_kind() {
        let content = "---\nrelated: [\"[[Topic#H]]\"]\nsource: \"[[Other|label]]\"\naliases: [\"[[Not a link]]\"]\ntags: [Project, \"#Area\"]\n---\nSee [[Topic]], [x](../Notes/A.md), <file:///v/B.md>, #tag and #[[Big page]] and `[[code]]`.\n";
        assert_eq!(
            rename_link_targets(content),
            [
                "../Notes/A.md",
                "file:///v/B.md",
                "brain-note:Topic",
                "brain-note:Big%20page",
                "brain-note:tag",
                "brain-note:Project",
                "brain-note:Area",
                "brain-note:Topic%23H",
                "brain-note:Other",
            ]
        );
        let drawing = "---\ndrawing: v1\n---\n```drawing\n{\"shapes\":[{\"link\":\"[[Shape]]\",\"text\":\"see [[Inside]]\"}]}\n```\n";
        let targets = rename_link_targets(drawing);
        assert!(targets.contains(&"brain-note:Shape".to_owned()) && targets.contains(&"brain-note:Inside".to_owned()), "{targets:?}");
    }

    /// Following changes page by page gives what a fresh build gives.
    #[test]
    fn incremental_changes_match_a_fresh_build() {
        let page = |path: &str, aliases: &[&str]| (path.to_owned(), aliases.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        let start = vec![
            page("Course/Lesson one.md", &["L1"]),
            page("Archive/Lesson one.md", &[]),
            page("Lesson one.md", &["l1"]),
            page("notes/Learning.md", &["notes/learning"]),
            page("Topic.MD", &[]),
            page("Assets/Guide.pdf", &[]),
        ];
        let end = vec![
            page("Archive/Lesson one.md", &[]),
            page("Lesson one.md", &["L1", "First"]),
            page("notes/Learning.md", &["notes/learning"]),
            page("topic.md", &[]),
            page("Assets/Guide.pdf", &[]),
            page("Course/sub/New.md", &["l1"]),
        ];
        let folders = |list: &[&str]| list.iter().map(|f| f.to_string()).collect::<Vec<_>>();
        let (f0, f1) = (folders(&["Course", "Archive", "notes", "Assets"]), folders(&["Archive", "notes", "Assets", "Course", "Course/sub"]));
        let files = |pages: &[(String, Vec<String>)], extra: &[String]| pages.iter().map(|(p, _)| p.clone()).chain(extra.iter().cloned()).collect::<Vec<_>>();
        let mut resolver = PageResolver::new("/v", &start, &f0, &files(&start, &f0));
        for (path, aliases) in &start {
            if !end.iter().any(|(p, a)| p == path && a == aliases) {
                resolver.remove_page(path, aliases);
                resolver.remove_entry(path);
            }
        }
        for (path, aliases) in &end {
            if !start.iter().any(|(p, a)| p == path && a == aliases) {
                resolver.insert_page(path, aliases);
                resolver.insert_entry(path, false);
            }
        }
        resolver.insert_entry("Course/sub", true);
        let fresh = PageResolver::new("/v", &end, &f1, &files(&end, &f1));
        let sorted = |map: &HashMap<String, Option<String>>| {
            let mut v: Vec<_> = map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            v.sort();
            v
        };
        assert_eq!(sorted(&resolver.paths), sorted(&fresh.paths));
        assert_eq!(sorted(&resolver.aliases), sorted(&fresh.aliases));
        assert_eq!(sorted(&resolver.folded), sorted(&fresh.folded));
        assert_eq!(sorted(&resolver.suffixes), sorted(&fresh.suffixes));
        assert_eq!(resolver.notes, fresh.notes);
        assert_eq!(resolver.folders, fresh.folders);
        assert_eq!(resolver.occupied, fresh.occupied);
        for target in ["L1", "l1", "First", "Lesson one", "notes/learning", "Topic", "topic", "Guide.pdf", "New"] {
            for from in ["Course/x.md", "x.md", "Course/sub/y.md"] {
                let link = format!("brain-note:{}", encode_uri_component(target));
                assert_eq!(resolver.resolve_state(from, &link), fresh.resolve_state(from, &link), "{from} {target}");
            }
        }
    }
}
