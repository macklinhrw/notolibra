//! A note's outgoing references, for Linked mentions:
//!
//! - `noteReferences` (`src/notes/references.ts`): occurrences of Markdown
//!   links and images, reference links, autolinks, wiki links, embeds and
//!   inline tags, with the frontmatter's property links and tags;
//! - `mentionPreview` and `mergeMentionPreviews` (`src/notes/mention-preview.ts`);
//! - `headingText` (`src/notes/outline.ts`), micromark's `decodeString`,
//!   and `knowledgeText` (`src/drawings/format.ts`, `src/artboard/format.ts`,
//!   `src/library/format.ts`), which the vault index reads instead of a
//!   canvas note's content (`electron/vault-files.ts`).
//!
//! The TypeScript walks `mdast-util-from-markdown`'s tree (plain CommonMark:
//! no GFM). This walks the Lezer port's CommonMark tree
//! ([`markdown::parse_commonmark`], where a reference link needs a defined
//! label, as in micromark) as mdast's would be: block boundaries agree, and
//! a text node is a run of source between the inline nodes mdast keeps as
//! nodes. Inline tags still come from the editor's tree, as `inlineTags`
//! parses with it. `archive/electron/scripts/native-editor/mentions.golden.test.ts` measures the
//! agreement (`tests/mentions_golden.rs`).

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::LazyLock;

use markdown::{NodeKind, RawNode, Tree};
use regex::Regex;

use crate::entities::named_entity;
use crate::frontmatter::{Frontmatter, PropertyKind, PropertyValue, inspect_frontmatter};
use crate::rename::{encode_uri_component, page_link};
use crate::tags::{InlineTag, inline_tags, page_name};
use crate::text::{is_js_space, js_trim, js_trim_start};

/// `MentionRange`: a highlighted range, in preview coordinates (bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MentionRange {
    pub from: usize,
    pub to: usize,
}

/// `MentionExcerpt`: one mention's source location and preview.
///
/// Offsets are UTF-8 bytes into the note (the TypeScript's are UTF-16).
/// The TypeScript's `previewOffset` (the source offset of preview position
/// 0) is `preview_start - preview_lead`: `preview_start` is where the
/// preview's own text begins in the source, after `preview_lead` bytes of
/// added ellipsis. Property mentions count it within the property value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionExcerpt {
    pub from: usize,
    pub to: usize,
    pub snippet: String,
    pub preview: String,
    pub block_from: usize,
    pub context: Vec<String>,
    pub highlights: Vec<MentionRange>,
    pub preview_start: usize,
    pub preview_lead: usize,
    /// Bytes of the ellipsis ending a cut preview (0 or 3).
    pub preview_tail: usize,
    pub preview_scope: Option<String>,
}

/// `NoteReference`: an excerpt and the raw target (`brain-note:` address or
/// Markdown destination) it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteReference {
    pub target: String,
    pub excerpt: MentionExcerpt,
}

// ---------------------------------------------------------------------------
// Text helpers.

/// The byte offset `units` UTF-16 code units before `pos` (or 0).
pub(crate) fn utf16_back(text: &str, pos: usize, units: usize) -> usize {
    let mut left = units;
    let mut at = pos;
    for (index, c) in text[..pos].char_indices().rev() {
        let width = c.len_utf16();
        if width > left {
            break;
        }
        left -= width;
        at = index;
        if left == 0 {
            break;
        }
    }
    at
}

/// The byte offset `units` UTF-16 code units after `pos` (or the end).
pub(crate) fn utf16_forward(text: &str, pos: usize, units: usize) -> usize {
    let mut left = units;
    let mut at = pos;
    for c in text[pos..].chars() {
        let width = c.len_utf16();
        if width > left {
            break;
        }
        left -= width;
        at += c.len_utf8();
        if left == 0 {
            break;
        }
    }
    at
}

/// `text.slice(0, units)` in UTF-16 code units, at a character boundary.
fn utf16_prefix(text: &str, units: usize) -> &str {
    &text[..utf16_forward(text, 0, units)]
}

/// micromark's `decodeNumericCharacterReference`.
fn numeric_reference(code: u32) -> char {
    let invalid = code < 9
        || code == 11
        || (code > 13 && code < 32)
        || (code > 126 && code < 160)
        || (code > 55_295 && code < 57_344)
        || (code > 64_975 && code < 65_008)
        || (code & 65_535) == 65_535
        || (code & 65_535) == 65_534
        || code > 1_114_111;
    if invalid { '\u{FFFD}' } else { char::from_u32(code).unwrap_or('\u{FFFD}') }
}

/// A character reference at the start of `text` (after `&`):
/// `/^(#(?:\d{1,7}|x[\da-f]{1,6})|[\da-z]{1,31});/i`, with its length
/// (without `&`) and value.
fn character_reference(text: &str) -> Option<(usize, Cow<'static, str>)> {
    let b = text.as_bytes();
    if b.first() == Some(&b'#') {
        let hex = matches!(b.get(1), Some(b'x' | b'X'));
        let start = if hex { 2 } else { 1 };
        let digits = b[start..].iter().take_while(|c| if hex { c.is_ascii_hexdigit() } else { c.is_ascii_digit() }).count();
        let max = if hex { 6 } else { 7 };
        if digits == 0 || digits > max || b.get(start + digits) != Some(&b';') {
            return None;
        }
        let code = u32::from_str_radix(&text[start..start + digits], if hex { 16 } else { 10 }).ok()?;
        return Some((start + digits + 1, Cow::Owned(numeric_reference(code).to_string())));
    }
    let name = b.iter().take_while(|c| c.is_ascii_alphanumeric()).count();
    if name == 0 || name > 31 || b.get(name) != Some(&b';') {
        return None;
    }
    let value = named_entity(&text[..name]).map_or_else(|| Cow::Owned(format!("&{};", &text[..name])), Cow::Borrowed);
    Some((name + 1, value))
}

/// micromark's `decodeString`: character escapes and references.
pub fn decode_string(value: &str) -> Cow<'_, str> {
    if !value.contains(['\\', '&']) {
        return Cow::Borrowed(value);
    }
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find(['\\', '&']) {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 1..];
        if rest.as_bytes()[at] == b'\\' {
            if let Some(&next) = tail.as_bytes().first()
                && next.is_ascii_punctuation()
            {
                out.push(next as char);
                rest = &tail[1..];
                continue;
            }
        } else if let Some((len, decoded)) = character_reference(tail) {
            out.push_str(&decoded);
            rest = &tail[len..];
            continue;
        }
        out.push(rest.as_bytes()[at] as char);
        rest = tail;
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// `headingText(title)`: wiki and Markdown links as their labels, without
/// `*_\`~` and with `\\ \* \_ \[ \] \#` unescaped.
pub fn heading_text(title: &str) -> String {
    static WIKI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!?\[\[([^\]|]+)(?:\|([^\]]+))?\]\]").expect("wiki"));
    static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!?\[([^\]]+)\]\([^)]*\)").expect("link"));
    static MARKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[*_`~]").expect("marks"));
    static ESCAPES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\([\\*_\[\]#])").expect("escapes"));
    let text = WIKI.replace_all(title, |c: &regex::Captures| c.get(2).unwrap_or_else(|| c.get(1).unwrap()).as_str().to_owned());
    let text = LINK.replace_all(&text, "$1");
    let text = MARKS.replace_all(&text, "");
    ESCAPES.replace_all(&text, "$1").into_owned()
}

/// `knowledgeText(content)`: a drawing's, artboard's or library's Markdown
/// with its fenced data replaced by the generated text section; other
/// notes unchanged.
pub fn knowledge_text(content: &str) -> Cow<'_, str> {
    static FRONT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^---\r?\n((?s:.)*?)\r?\n---(?:\r?\n|$)").expect("front"));
    struct Kind {
        marker: Regex,
        block: Regex,
        fence: Regex,
        text: Regex,
    }
    static KINDS: LazyLock<Vec<Kind>> = LazyLock::new(|| {
        [("drawing", "Drawing"), ("artboard", "Artboard"), ("library", "Library")]
            .into_iter()
            .map(|(kind, title)| Kind {
                marker: Regex::new(&format!(r"(?m)^{kind}:[ \t]*v1[ \t]*\r?$")).expect("marker"),
                block: Regex::new(&format!(
                    r"(?:^|\n)%%[ \t]*\n(?:## {title} text\n(?s:.)*?)?```{kind}[ \t]*\n((?s:.)*?)\n```[ \t]*\n%%[ \t]*(?:\n|$)"
                ))
                .expect("block"),
                fence: Regex::new(&format!(r"(?:^|\n)```{kind}[ \t]*\n((?s:.)*?)\n```[ \t]*(?:\n|$)")).expect("fence"),
                text: Regex::new(&format!(r"## {title} text\n((?s:.)*?)```{kind}")).expect("text"),
            })
            .collect()
    });
    if !content.starts_with("---") {
        return Cow::Borrowed(content);
    }
    // `isDrawing`/`isArtboard`/`isLibrary` read the first 8192 UTF-16 units.
    let head = utf16_prefix(content, 8192);
    let Some(front) = FRONT.captures(head) else { return Cow::Borrowed(content) };
    let yaml = front.get(1).map_or("", |m| m.as_str());
    let Some(kind) = KINDS.iter().find(|kind| kind.marker.is_match(yaml)) else { return Cow::Borrowed(content) };
    let frontmatter = FRONT.find(content).map_or("", |m| m.as_str());
    let body = &content[frontmatter.len()..];
    let Some(found) = kind.block.find(body).or_else(|| kind.fence.find(body)) else { return Cow::Borrowed(content) };
    let text = kind.text.captures(found.as_str()).and_then(|c| c.get(1)).map_or("", |m| m.as_str());
    Cow::Owned(format!("{frontmatter}{}\n{text}{}", &body[..found.start()], &body[found.end()..]))
}

// ---------------------------------------------------------------------------
// Previews.

/// `mentionPreview(text, start, end, ranges)`: the excerpt `start..end` of a
/// block's `text` without a leading quote or heading marker, trimmed, with
/// ellipses where it was cut, and `ranges` (relative to `text`) in preview
/// coordinates. Returns the preview, where its own text starts in `text`,
/// the leading ellipsis's length and the visible highlights.
pub fn mention_preview(text: &str, start: usize, end: usize, ranges: &[MentionRange]) -> (String, usize, usize, Vec<MentionRange>) {
    let raw = &text[start..end];
    let prefix = marker_prefix(raw);
    let rest = &raw[prefix..];
    let left = prefix + (rest.len() - js_trim_start(rest).len());
    let value = js_trim(rest);
    let lead = if start > 0 { "…" } else { "" };
    let preview_start = start + left;
    let highlights = ranges
        .iter()
        .filter_map(|range| {
            let from = (range.from + lead.len()).checked_sub(preview_start)?;
            let to = (range.to + lead.len()).checked_sub(preview_start)?;
            (from >= lead.len() && to <= lead.len() + value.len()).then_some(MentionRange { from, to })
        })
        .collect();
    let tail = if end < text.len() { "…" } else { "" };
    (format!("{lead}{value}{tail}"), preview_start, lead.len(), highlights)
}

/// `/^\s*(?:>\s*|#{1,6}\s+)/`'s length, or 0.
fn marker_prefix(raw: &str) -> usize {
    let at = raw.len() - js_trim_start(raw).len();
    let rest = &raw[at..];
    if let Some(after) = rest.strip_prefix('>') {
        return at + 1 + (after.len() - js_trim_start(after).len());
    }
    let hashes = rest.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let after = &rest[hashes..];
        let space = after.len() - js_trim_start(after).len();
        if space > 0 {
            return at + hashes + space;
        }
    }
    0
}

/// `mergeMentionPreviews(mentions)`: one row per displayed block, keeping
/// every visible match of the block's later mentions.
pub fn merge_mention_previews(mentions: &[MentionExcerpt]) -> Vec<MentionExcerpt> {
    let mut blocks: Vec<MentionExcerpt> = Vec::new();
    let mut index: HashMap<usize, usize> = HashMap::new();
    for mention in mentions {
        let Some(&at) = index.get(&mention.block_from) else {
            index.insert(mention.block_from, blocks.len());
            blocks.push(mention.clone());
            continue;
        };
        let first = &mut blocks[at];
        if first.preview_scope != mention.preview_scope {
            continue;
        }
        // Preview position p of `mention` is source `start + p - lead`. The
        // TypeScript keeps ranges within 0..preview.length in UTF-16 units:
        // in source terms, from one character before the text (under the
        // leading ellipsis) to one after it (under the trailing one).
        let shift =
            (mention.preview_start as isize - mention.preview_lead as isize) - (first.preview_start as isize - first.preview_lead as isize);
        let lead = first.preview_lead as isize;
        let value_end = (first.preview.len() - first.preview_tail) as isize;
        let lowest = if lead > 0 { lead - 1 } else { 0 };
        let highest = value_end + if first.preview_tail > 0 { 1 } else { 0 };
        for range in &mention.highlights {
            let (from, to) = (range.from as isize + shift, range.to as isize + shift);
            if from >= lowest && to <= highest {
                let range = MentionRange { from: from as usize, to: to as usize };
                if !first.highlights.contains(&range) {
                    first.highlights.push(range);
                }
            }
        }
    }
    blocks
}

// ---------------------------------------------------------------------------
// The mdast view of a Lezer tree.

/// A piece of a block's inline content as mdast sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Piece {
    /// Source that belongs to mdast `text` nodes.
    Text(usize, usize),
    /// Syntax between text nodes that isn't a node itself: emphasis and
    /// heading markers. A prose run continues across it.
    Mark(usize, usize),
    /// An inline node other than text, emphasis and strong (code, HTML,
    /// a hard break, a link or an image): it ends a prose run. Links and
    /// images that mdast keeps carry their node index.
    Node(usize, usize, Option<u32>),
}

/// Definitions (`[label]: url`), by `labelKey(identifier)`; the first wins.
pub(crate) struct Definitions(HashMap<String, String>);

/// `labelKey(normalizeIdentifier(label))`.
fn label_key(label: &str) -> String {
    let collapsed: String = {
        let mut out = String::with_capacity(label.len());
        let mut space = false;
        for c in label.chars() {
            if matches!(c, '\t' | '\n' | '\r' | ' ') {
                space = true;
                continue;
            }
            if space && !out.is_empty() {
                out.push(' ');
            }
            space = false;
            out.push(c);
        }
        out
    };
    let identifier = collapsed.to_lowercase().to_uppercase().to_lowercase();
    let mut out = String::with_capacity(identifier.len());
    let mut space = false;
    for c in js_trim(&identifier).chars() {
        if is_js_space(c) {
            space = true;
            continue;
        }
        if space {
            out.push(' ');
        }
        space = false;
        out.push(c);
    }
    out.to_lowercase()
}

/// A Markdown destination as mdast's `url`: without `<>`, decoded.
fn destination(raw: &str) -> String {
    let inner = raw.strip_prefix('<').and_then(|r| r.strip_suffix('>')).unwrap_or(raw);
    decode_string(inner).into_owned()
}

/// The CommonMark tree mdast's parser would build, with its definitions:
/// a first parse finds the definitions, and a second, when there are any,
/// lets defined reference links be links.
pub(crate) fn commonmark_tree(text: &str) -> (Tree, Definitions) {
    micromark_tree(text, false)
}

/// [`commonmark_tree`], or with the editor's extensions (GFM), as
/// remark-gfm reads a preview.
pub(crate) fn micromark_tree(text: &str, extensions: bool) -> (Tree, Definitions) {
    let first = parse_lines(text, |text| markdown::parse_micromark(text, &|_| false, extensions));
    let definitions = Definitions::gather(&first, text);
    if definitions.0.is_empty() {
        return (first, definitions);
    }
    let tree = parse_lines(text, |text| markdown::parse_micromark(text, &|label| definitions.get(label).is_some(), extensions));
    (tree, definitions)
}

/// Parses `text` with its CRLF line endings read as LF, as micromark reads
/// them (Lezer splits lines at `\n` alone, so a `\r` line isn't blank),
/// with positions in `text`.
pub(crate) fn parse_lines(text: &str, parse: impl Fn(&str) -> Tree) -> Tree {
    if !text.contains("\r\n") {
        return parse(text);
    }
    let normalized = text.replace("\r\n", "\n");
    let tree = parse(&normalized);
    // The normalized offsets of the `\n`s that lost a `\r`.
    let mut removed = Vec::new();
    let bytes = text.as_bytes();
    let (mut at, mut i) = (0usize, 0usize);
    while i < bytes.len() {
        if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
            removed.push(at);
            i += 1;
            continue;
        }
        at += 1;
        i += 1;
    }
    let map = |pos: u32| pos + removed.partition_point(|&r| r < pos as usize) as u32;
    Tree::from_raw(tree.raw().iter().map(|n| RawNode { from: map(n.from), to: map(n.to), ..*n }).collect())
}

impl Definitions {
    pub(crate) fn gather(tree: &Tree, text: &str) -> Definitions {
        let mut map = HashMap::new();
        let raw = tree.raw();
        for (index, node) in raw.iter().enumerate() {
            if node.kind != NodeKind::LinkReference {
                continue;
            }
            let children = &raw[index + 1..node.end as usize];
            let Some(label) = children.iter().find(|n| n.kind == NodeKind::LinkLabel) else { continue };
            let url = children
                .iter()
                .find(|n| n.kind == NodeKind::URL)
                .map_or(String::new(), |n| destination(&text[n.from as usize..n.to as usize]));
            let label = &text[label.from as usize + 1..(label.to as usize).saturating_sub(1).max(label.from as usize + 1)];
            map.entry(label_key(label)).or_insert(url);
        }
        Definitions(map)
    }

    fn get(&self, label: &str) -> Option<&String> {
        if self.0.is_empty() {
            return None;
        }
        self.0.get(&label_key(label))
    }
}

/// The URL mdast gives the link or image at `index`, if mdast keeps it as
/// a link (an inline link, a defined reference, or an autolink).
pub(crate) fn link_url(tree: &Tree, index: u32, text: &str, definitions: &Definitions) -> Option<String> {
    let raw = tree.raw();
    let node = raw[index as usize];
    let children = &raw[index as usize + 1..node.end as usize];
    let slice = |n: &RawNode| &text[n.from as usize..n.to as usize];
    if node.kind == NodeKind::Autolink {
        let url = children.iter().find(|n| n.kind == NodeKind::URL).map_or("", slice);
        static SCHEME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-zA-Z][a-zA-Z0-9+.\-]{1,31}:").expect("scheme"));
        return Some(if SCHEME.is_match(url) { url.to_owned() } else { format!("mailto:{url}") });
    }
    // Direct children only (marks, the destination, the label).
    let mut direct = Vec::new();
    let mut at = index as usize + 1;
    while at < node.end as usize {
        direct.push(raw[at]);
        at = raw[at].end as usize;
    }
    if direct.iter().any(|n| n.kind == NodeKind::LinkMark && slice(n) == "(") {
        return Some(direct.iter().find(|n| n.kind == NodeKind::URL).map_or(String::new(), |n| destination(slice(n))));
    }
    let open = if node.kind == NodeKind::Image { 2 } else { 1 };
    let close = direct.iter().filter(|n| n.kind == NodeKind::LinkMark && slice(n) == "]").map(|n| n.from as usize).next()?;
    let content = &text[node.from as usize + open..close.max(node.from as usize + open)];
    let label = match direct.iter().find(|n| n.kind == NodeKind::LinkLabel) {
        Some(label) if label.to - label.from > 2 => &text[label.from as usize + 1..label.to as usize - 1],
        _ => content,
    };
    definitions.get(label).cloned()
}

/// A block's range as mdast positions it: without a CRLF's `\r` (Lezer
/// splits lines at `\n` only), and a setext heading from the definitions
/// written directly above it (micromark starts the heading there).
pub(crate) fn block_range(tree: &Tree, index: u32, text: &str) -> (usize, usize) {
    let raw = tree.raw();
    let node = raw[index as usize];
    let mut from = node.from as usize;
    let to = node.to as usize - usize::from(text[..node.to as usize].ends_with('\r'));
    if matches!(node.kind, NodeKind::SetextHeading1 | NodeKind::SetextHeading2) {
        let parent = raw[node.parent as usize];
        let mut previous = None;
        let mut at = node.parent as usize + 1;
        let mut siblings = Vec::new();
        while at < parent.end as usize && at != index as usize {
            siblings.push(at);
            at = raw[at].end as usize;
        }
        while let Some(sibling) = siblings.pop() {
            let before = raw[sibling];
            let gap = &text[before.to as usize..from];
            if before.kind != NodeKind::LinkReference || gap.matches('\n').count() != 1 || !gap.chars().all(is_js_space) {
                break;
            }
            previous = Some(before.from as usize);
            from = before.from as usize;
        }
        let _ = previous;
    }
    (from, to.max(from))
}

/// Whether Lezer's `HTMLTag` source is an HTML tag for CommonMark: `<` or
/// `</`, then an ASCII letter and letters, digits or `-`, then whitespace,
/// `/` or `>`. (Lezer also takes `<a_b>` or `<< x >`, which micromark reads
/// as text.)
pub(crate) fn is_html_tag(raw: &str) -> bool {
    let rest = raw.strip_prefix('<').unwrap_or(raw);
    let rest = rest.strip_prefix('/').unwrap_or(rest);
    let name = rest.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'-').count();
    rest.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && matches!(rest.as_bytes().get(name), Some(b' ' | b'\t' | b'\n' | b'\r' | b'/' | b'>'))
}

/// Whether a block is a paragraph for mdast (GFM tables, task items and
/// `$$` blocks are).
pub(crate) fn is_paragraph(kind: NodeKind) -> bool {
    matches!(kind, NodeKind::Paragraph | NodeKind::Task | NodeKind::Table | NodeKind::MathBlock)
}

pub(crate) fn is_heading(kind: NodeKind) -> bool {
    crate::text::heading_level(kind) > 0
}

/// The inline pieces of the paragraph or heading at `index`, in order, with
/// the whitespace mdast leaves out of text nodes at the content's ends.
pub(crate) fn inline_pieces(tree: &Tree, index: u32, text: &str, definitions: &Definitions) -> Vec<Piece> {
    let raw = tree.raw();
    let block = raw[index as usize];
    let mut pieces = Vec::new();
    let mut cursor = block.from as usize;
    let push_gap = |pieces: &mut Vec<Piece>, from: usize, to: usize| {
        if from < to {
            pieces.push(Piece::Text(from, to));
        }
    };
    if block.kind != NodeKind::MathBlock {
        let mut at = index as usize + 1;
        while at < block.end as usize {
            let node = raw[at];
            let (from, to) = (node.from as usize, node.to as usize);
            let piece = match node.kind {
                NodeKind::EmphasisMark | NodeKind::HeaderMark => Some(Piece::Mark(from, to)),
                NodeKind::HTMLTag if !is_html_tag(&text[from..to]) => None,
                NodeKind::InlineCode | NodeKind::HTMLTag | NodeKind::Comment | NodeKind::ProcessingInstruction | NodeKind::HardBreak => {
                    Some(Piece::Node(from, to, None))
                }
                NodeKind::Autolink => Some(Piece::Node(from, to, Some(at as u32))),
                NodeKind::Link | NodeKind::Image if link_url(tree, at as u32, text, definitions).is_some() => {
                    Some(Piece::Node(from, to, Some(at as u32)))
                }
                _ => None,
            };
            match piece {
                Some(piece) => {
                    push_gap(&mut pieces, cursor, from);
                    pieces.push(piece);
                    cursor = cursor.max(to);
                    at = if matches!(piece, Piece::Mark(..)) { at + 1 } else { node.end as usize };
                }
                None => at += 1,
            }
        }
    }
    push_gap(&mut pieces, cursor, block.to as usize);
    trim_text_ends(&mut pieces, text);
    pieces
}

/// Drops whitespace before the first text and after the last (mdast's text
/// nodes start after a heading's `# ` and end before trailing spaces).
fn trim_text_ends(pieces: &mut Vec<Piece>, text: &str) {
    let first = pieces.iter().position(|p| !matches!(p, Piece::Mark(..)));
    if let Some(Piece::Text(from, to)) = first.map(|i| &mut pieces[i]) {
        *from = *to - js_trim_start(&text[*from..*to]).len();
    }
    let last = pieces.iter().rposition(|p| !matches!(p, Piece::Mark(..)));
    if let Some(Piece::Text(from, to)) = last.map(|i| &mut pieces[i]) {
        *to = *from + text[*from..*to].trim_end_matches(is_js_space).len();
    }
    pieces.retain(|p| !matches!(p, Piece::Text(from, to) if from >= to));
}

/// mdast text nodes: maximal text runs between other pieces.
pub(crate) fn text_nodes(pieces: &[Piece]) -> Vec<(usize, usize)> {
    let mut nodes: Vec<(usize, usize)> = Vec::new();
    let mut joined = false;
    for piece in pieces {
        match *piece {
            Piece::Text(from, to) => {
                match nodes.last_mut() {
                    Some(last) if joined && last.1 == from => last.1 = to,
                    _ => nodes.push((from, to)),
                }
                joined = true;
            }
            _ => joined = false,
        }
    }
    nodes
}

// ---------------------------------------------------------------------------
// References.

#[derive(Clone)]
struct Context {
    from: usize,
    title: String,
}

/// `noteReferences(content)`: the note's references in source order.
pub fn note_references(content: &str) -> Vec<NoteReference> {
    if !content.contains(['#', '<', '[']) && !content.starts_with("---") {
        return Vec::new();
    }
    let header = inspect_frontmatter(content);
    let offset = match &header {
        Frontmatter::Invalid { .. } => return Vec::new(),
        Frontmatter::Valid { body_start, .. } => *body_start,
        Frontmatter::None => 0,
    };
    let mut references = body_references(&content[offset..], offset);
    let Frontmatter::Valid { properties, .. } = &header else { return references };
    for property in properties {
        // Aliases name this page; they are not outgoing links. Tags already have page semantics.
        if property.name == "aliases" || property.kind == PropertyKind::Unsupported {
            continue;
        }
        let values: Vec<&str> = match &property.value {
            PropertyValue::List(items) => items.iter().map(String::as_str).collect(),
            PropertyValue::Text(text) => vec![text.as_str()],
            _ => Vec::new(),
        };
        if property.name == "tags" {
            let preview = format!("Tags: {}", values.join(", "));
            let mut at = 6;
            for value in &values {
                if let Some(name) = page_name(value) {
                    references.push(NoteReference {
                        target: page_link(&name),
                        excerpt: MentionExcerpt {
                            from: property.from,
                            to: property.to,
                            snippet: preview.clone(),
                            preview: preview.clone(),
                            block_from: property.from,
                            context: vec!["Properties".to_owned()],
                            highlights: vec![MentionRange { from: at, to: at + value.len() }],
                            preview_start: 0,
                            preview_lead: 0,
                            preview_tail: 0,
                            preview_scope: None,
                        },
                    });
                }
                at += value.len() + 2;
            }
        } else {
            for (index, value) in values.iter().enumerate() {
                for mut reference in body_references(value, 0) {
                    // YAML quoting/escaping changes offsets. Navigate to the property's original
                    // value range, never treat decoded Markdown offsets as raw YAML positions.
                    let excerpt = &mut reference.excerpt;
                    excerpt.from = property.from;
                    excerpt.to = property.to;
                    excerpt.block_from = property.from;
                    excerpt.preview_scope = Some(format!("{}:{index}", property.name));
                    excerpt.context = vec!["Properties".to_owned(), property.name.clone()];
                    references.push(reference);
                }
            }
        }
    }
    references.sort_by_key(|reference| reference.excerpt.from);
    references
}

/// `/(?<!#)!?\[\[([^\]\n|]+)(?:\|[^\]\n]*)?\]\]/g` over `raw`: each match's
/// range and target.
pub(crate) fn wiki_matches(raw: &str) -> Vec<(usize, usize, &str)> {
    static WIKI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!?\[\[([^\]\n|]+)(?:\|[^\]\n]*)?\]\]").expect("wiki"));
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(found) = WIKI.captures_at(raw, pos) {
        let whole = found.get(0).unwrap();
        if raw[..whole.start()].ends_with('#') {
            // The lookbehind fails here; the search resumes one character on.
            pos = whole.start() + raw[whole.start()..].chars().next().map_or(1, char::len_utf8);
            continue;
        }
        out.push((whole.start(), whole.end(), found.get(1).unwrap().as_str()));
        pos = whole.end();
    }
    out
}

fn body_references(body: &str, offset: usize) -> Vec<NoteReference> {
    if !body.contains(['#', '<', '[']) {
        return Vec::new();
    }
    // Tags come from the editor's tree, as `inlineTags` parses with it.
    let tags: Vec<InlineTag> = if body.contains('#') { inline_tags(body, &markdown::parse(body)) } else { Vec::new() };
    let (tree, definitions) = commonmark_tree(body);
    let raw = tree.raw();
    let mut references = Vec::new();
    let mut headings: Vec<(u8, Context)> = Vec::new();
    // List-item parents, with the node index each one's scope ends at.
    let mut parents: Vec<(usize, Context)> = Vec::new();
    let mut index = 0usize;
    while index < raw.len() {
        let node = raw[index];
        parents.retain(|(end, _)| index < *end);
        let level = crate::text::heading_level(node.kind);
        if level > 0 {
            while headings.last().is_some_and(|(depth, _)| *depth >= level) {
                headings.pop();
            }
            let (from, to) = block_range(&tree, index as u32, body);
            let source = &body[from..to];
            let title = strip_heading_marker(source).split('\n').next().unwrap_or("");
            headings.push((level, Context { from, title: strip_closing_hashes(&heading_text(title)) }));
        }
        if node.kind == NodeKind::ListItem {
            let mut child = index + 1;
            while child < node.end as usize {
                if is_paragraph(raw[child].kind) {
                    let (from, to) = block_range(&tree, child as u32, body);
                    let title = heading_text(&body[from..to]);
                    parents.push((node.end as usize, Context { from, title: utf16_prefix(&title, 180).to_owned() }));
                    break;
                }
                child = raw[child].end as usize;
            }
        }
        if level > 0 || is_paragraph(node.kind) {
            let context: Vec<&Context> = headings.iter().map(|(_, c)| c).chain(parents.iter().map(|(_, c)| c)).collect();
            block_references(&tree, index as u32, body, offset, &tags, &definitions, &context, &mut references);
            index = node.end as usize;
            continue;
        }
        index += 1;
    }
    references
}

/// `.replace(/^#{1,6}\s+/, '')`.
fn strip_heading_marker(source: &str) -> &str {
    let hashes = source.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &source[hashes..];
        let trimmed = js_trim_start(rest);
        if trimmed.len() < rest.len() {
            return trimmed;
        }
    }
    source
}

/// `.replace(/\s+#+$/, '')`.
fn strip_closing_hashes(title: &str) -> String {
    let without = title.trim_end_matches('#');
    if without.len() < title.len() {
        let trimmed = without.trim_end_matches(is_js_space);
        if trimmed.len() < without.len() {
            return trimmed.to_owned();
        }
    }
    title.to_owned()
}

#[allow(clippy::too_many_arguments)]
fn block_references(
    tree: &Tree,
    index: u32,
    body: &str,
    offset: usize,
    tags: &[InlineTag],
    definitions: &Definitions,
    context: &[&Context],
    references: &mut Vec<NoteReference>,
) {
    let (block_from, block_to) = block_range(tree, index, body);
    let context: Vec<String> = context.iter().filter(|c| c.from < block_from).map(|c| c.title.clone()).collect();
    let mut add = |from: usize, to: usize, target: String| {
        let start = utf16_back(body, from, 180).max(block_from);
        let end = block_to.min(to.max(utf16_forward(body, from, 320)));
        let (preview, preview_start, lead, highlights) = mention_preview(
            &body[block_from..block_to],
            start - block_from,
            end - block_from,
            &[MentionRange { from: from - block_from, to: to - block_from }],
        );
        references.push(NoteReference {
            target,
            excerpt: MentionExcerpt {
                from: from + offset,
                to: to + offset,
                snippet: heading_text(&decode_string(&preview)),
                preview,
                block_from: block_from + offset,
                context: context.clone(),
                highlights,
                preview_start: preview_start + block_from + offset,
                preview_lead: lead,
                preview_tail: if end < block_to { "…".len() } else { 0 },
                preview_scope: None,
            },
        });
    };
    // mdast's document order; within a text node, its tags before its wiki links.
    let pieces = inline_pieces(tree, index, body, definitions);
    for item in inline_items(&pieces) {
        match item {
            Item::Link(from, to, link) => {
                if let Some(url) = link_url(tree, link, body, definitions)
                    && (!url.is_empty() || has_destination(tree, link, body))
                {
                    add(from, to, url);
                }
            }
            Item::Text(from, to) => {
                let raw = &body[from..to];
                for tag in tags {
                    if tag.from >= from && tag.to <= to {
                        add(tag.from, tag.to, page_link(&tag.name));
                    }
                }
                for (start, end, target) in wiki_matches(raw) {
                    let escapes = raw[..start].len() - raw[..start].trim_end_matches('\\').len();
                    let at = from + start;
                    if escapes % 2 == 0 && !tags.iter().any(|tag| at >= tag.from && at < tag.to) {
                        add(at, from + end, format!("brain-note:{}", encode_uri_component(&decode_string(target))));
                    }
                }
            }
        }
    }
}

/// An mdast text node, or a link, image or autolink with its node index.
pub(crate) enum Item {
    Text(usize, usize),
    Link(usize, usize, u32),
}

/// The block's text nodes and links in document order.
pub(crate) fn inline_items(pieces: &[Piece]) -> Vec<Item> {
    let mut items = Vec::new();
    let mut joined = false;
    for piece in pieces {
        match *piece {
            Piece::Text(from, to) => {
                match items.last_mut() {
                    Some(Item::Text(_, end)) if joined && *end == from => *end = to,
                    _ => items.push(Item::Text(from, to)),
                }
                joined = true;
            }
            Piece::Node(from, to, Some(link)) => {
                items.push(Item::Link(from, to, link));
                joined = false;
            }
            _ => joined = false,
        }
    }
    items
}

/// Whether the link at `index` has an inline destination (`(…)`): a
/// reference link's empty URL doesn't count (`if (url)`), an inline one's does.
fn has_destination(tree: &Tree, index: u32, text: &str) -> bool {
    let raw = tree.raw();
    let node = raw[index as usize];
    if node.kind == NodeKind::Autolink {
        return true;
    }
    let mut at = index as usize + 1;
    while at < node.end as usize {
        let child = raw[at];
        if child.kind == NodeKind::LinkMark && &text[child.from as usize..child.to as usize] == "(" {
            return true;
        }
        at = child.end as usize;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slices<'a>(text: &'a str, refs: &[NoteReference]) -> Vec<&'a str> {
        refs.iter().map(|r| &text[r.excerpt.from..r.excerpt.to]).collect()
    }

    /// `tests/mentions.test.ts`: 'extracts actual wiki, embed, Markdown, reference and file URL occurrences with original positions'.
    #[test]
    fn occurrences_with_positions() {
        let text = "---\naliases: [\"[[No]]\"]\n---\n# Heading\n\n- Parent\n  - See [[Target#Section|label]] and [other](Target.md).\n    Continued context.\n\n![[Target#^block]] [named][id] [id][] [id]\n\n[id]: Target.md\n\n<file:///vault/Target.md>\n\n`[[No]]` \\[[No]]\n\n```md\n[[No]]\n```\n\n    [[No]]\n\n<!-- [[No]] -->\n";
        let refs = note_references(text);
        assert_eq!(
            slices(text, &refs),
            [
                "[[Target#Section|label]]",
                "[other](Target.md)",
                "![[Target#^block]]",
                "[named][id]",
                "[id][]",
                "[id]",
                "<file:///vault/Target.md>"
            ]
        );
        assert_eq!(refs[0].excerpt.context, ["Heading", "Parent"]);
        assert!(refs[0].excerpt.snippet.contains("Continued context."));
        assert!(refs[0].excerpt.snippet.contains("label"));
        assert_eq!(refs[0].excerpt.block_from, refs[1].excerpt.block_from);
        assert!(note_references("---\nbad: [\n---\n[[Target]]").is_empty());
        let targets: Vec<String> = note_references("[Label [[literal]]](Actual.md)").into_iter().map(|r| r.target).collect();
        assert_eq!(targets, ["Actual.md"]);
    }

    /// 'indexes decoded property links without treating aliases, YAML comments or literal code as mentions'.
    #[test]
    fn property_links() {
        let content = "\u{feff}---\r\naliases: [\"[[Not outgoing]]\"]\r\nrelated: [\"[[Target|Daily]]\", \"[section](Other.md#Heading)\"]\r\nsummary: \"See [[Target]]\" # [[Comment]]\r\nexample: \"`[[Code]]`\"\r\nplain: \"No link\"\r\ntags: [Project]\r\n---\r\nBody [[Target]].";
        let refs = note_references(content);
        let targets: Vec<&str> = refs.iter().map(|r| r.target.as_str()).collect();
        assert_eq!(targets, ["brain-note:Target", "Other.md#Heading", "brain-note:Target", "brain-note:Project", "brain-note:Target"]);
        assert_eq!(&content[refs[0].excerpt.from..refs[0].excerpt.to], "[\"[[Target|Daily]]\", \"[section](Other.md#Heading)\"]");
        assert_eq!(refs[0].excerpt.context, ["Properties", "related"]);
        let last = refs.last().unwrap();
        assert_eq!(&content[last.excerpt.from..last.excerpt.to], "[[Target]]");
    }

    #[test]
    fn decodes_like_micromark() {
        assert_eq!(decode_string("a\\*b &amp; &#x41; &#65; &bogus; &#0; \\q"), "a*b & A A &bogus; \u{FFFD} \\q");
        assert_eq!(decode_string("&#12345678;"), "&#12345678;");
        assert_eq!(heading_text("See [[Target#S|label]] and [x](y) *em* \\#"), "See label and x em #");
    }

    #[test]
    fn previews_cut_and_merge() {
        let (preview, start, lead, highlights) = mention_preview("> quoted [[a]] text", 0, 19, &[MentionRange { from: 9, to: 14 }]);
        assert_eq!((preview.as_str(), start, lead), ("quoted [[a]] text", 2, 0));
        assert_eq!(highlights, [MentionRange { from: 7, to: 12 }]);
        let (preview, _, lead, highlights) = mention_preview("abc def", 4, 7, &[MentionRange { from: 4, to: 7 }]);
        assert_eq!((preview.as_str(), lead), ("…def", 3));
        assert_eq!(highlights, [MentionRange { from: 3, to: 6 }]);
        let refs = note_references("[[A]] and [[A]] here");
        let merged = merge_mention_previews(&refs.iter().map(|r| r.excerpt.clone()).collect::<Vec<_>>());
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].highlights, [MentionRange { from: 0, to: 5 }, MentionRange { from: 10, to: 15 }]);
    }

    #[test]
    fn knowledge_text_replaces_canvas_data() {
        let drawing = "---\ndrawing: v1\n---\nNotes\n%%\n## Drawing text\nsee [[A]]\n```drawing\n{\"shapes\":[]}\n```\n%%\n";
        assert_eq!(knowledge_text(drawing), "---\ndrawing: v1\n---\nNotes\nsee [[A]]\n");
        assert_eq!(knowledge_text("# plain"), "# plain");
    }
}
