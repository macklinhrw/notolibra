//! Drawing text is Markdown, shown the way the note editor's live preview shows
//! a passage without the caret in it: syntax marks are hidden, every source
//! line stays a line (a formula spanning lines joins them), and headings,
//! lists, tasks, quotes, code, rules, links, tags, highlights and math are
//! styled. A port of `src/drawings/markdown.ts`'s `markdownLines`, rule for
//! rule, over the `markdown` crate's tree (the same node names and boundaries
//! as @lezer/markdown). Unlike the note editor, escaping backslashes are hidden too.
//!
//! Offsets are UTF-8 bytes (the TypeScript counts UTF-16 units); they never
//! leave the process, so nothing depends on the difference.

use markdown::{NodeKind, Tree};
use note_model::rename::{encode_uri_component, page_link};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

pub const BOLD: u16 = 1;
pub const ITALIC: u16 = 2;
pub const STRIKE: u16 = 4;
pub const CODE: u16 = 8;
pub const HIGHLIGHT: u16 = 16;
pub const LINK: u16 = 32;
pub const TAG: u16 = 64;
pub const MUTED: u16 = 128;
/// Set by layout on a formula it couldn't typeset, which shows its source.
pub const MATH_ERROR: u16 = 256;

/// A formula: its TeX and whether it's display math.
#[derive(Clone, Debug, PartialEq)]
pub struct MathSpan {
    pub source: String,
    pub display: bool,
}

/// A styled stretch of one line; `target` is where a link or tag opens, `from` its source offset.
/// A formula carries its TeX in `math`; its `text` is the source, shown if it can't typeset.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub flags: u16,
    pub target: Option<String>,
    pub from: usize,
    pub math: Option<MathSpan>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Marker {
    Bullet,
    Number(String),
    /// `at` is the offset of the task's `[`.
    Task {
        checked: bool,
        at: usize,
    },
}

/// List items and their continuation lines, in the note editor's pixels at 16px (scaled by the font size).
#[derive(Clone, Debug, PartialEq)]
pub struct ListLine {
    pub indent: f64,
    pub width: f64,
    pub marker: Option<Marker>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub from: usize,
    pub spans: Vec<Span>,
    pub heading: Option<u8>,
    pub list: Option<ListLine>,
    pub quote: bool,
    /// Code, table, HTML and metadata lines show their source in the code font.
    pub code: bool,
    /// Joined into an earlier line by a formula that spans lines.
    pub hidden: bool,
    /// A code fence, hidden to a thin edge.
    pub edge: bool,
    pub rule: bool,
}

#[derive(Clone, Debug)]
enum Widget {
    Span { text: String, flags: u16, target: Option<String> },
    Marker(Marker),
    Rule,
    Math { source: String, display: bool, raw: String },
}

struct Replacement {
    to: usize,
    widget: Option<Widget>,
}

thread_local! {
    static CACHE: RefCell<HashMap<(String, Option<(usize, usize)>), Arc<Vec<Line>>>> = RefCell::new(HashMap::new());
    static REVEAL: std::cell::Cell<Option<(usize, usize)>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with the source of the lines a selection (`from`, `to`) touches shown as written,
/// as the live preview shows syntax around the caret: the text field lays out its text this way.
pub fn with_reveal<R>(selection: Option<(usize, usize)>, f: impl FnOnce() -> R) -> R {
    let previous = REVEAL.replace(selection);
    let result = f();
    REVEAL.set(previous);
    result
}

/// The selection whose lines show their source on this thread (see [`with_reveal`]).
pub fn reveal() -> Option<(usize, usize)> {
    REVEAL.get()
}

/// The display lines of `text`, cached by text.
pub fn markdown_lines(text: &str) -> Arc<Vec<Line>> {
    let key = (text.to_owned(), reveal());
    if let Some(hit) = CACHE.with_borrow(|cache| cache.get(&key).cloned()) {
        return hit;
    }
    let lines = Arc::new(build(text, key.1));
    CACHE.with_borrow_mut(|cache| {
        if cache.len() > 2000 {
            cache.clear();
        }
        cache.insert(key, lines.clone());
    });
    lines
}

/// `^---\r?\n[\s\S]*?\r?\n---(?:\r?\n|$)` over the first 100,000 characters: the frontmatter's length.
fn frontmatter_length(text: &str) -> usize {
    let head = &text[..floor_char(text, 100_000)];
    let Some(rest) = head.strip_prefix("---\n").map(|r| (4, r)).or_else(|| head.strip_prefix("---\r\n").map(|r| (5, r))) else { return 0 };
    let (open, body) = rest;
    // The lazy body ends at the first `\r?\n---` followed by a line break or the end.
    let mut search = 0;
    while let Some(found) = body[search..].find("\n---") {
        let at = search + found;
        let after = &body[at + 4..];
        if after.is_empty() || after.starts_with('\n') || after.starts_with("\r\n") {
            let close = if after.starts_with('\n') {
                1
            } else if after.starts_with("\r\n") {
                2
            } else {
                0
            };
            return open + at + 4 + close;
        }
        search = at + 1;
    }
    0
}

fn floor_char(text: &str, limit: usize) -> usize {
    let mut at = limit.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn is_js_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

/// Whether the `[[` at `from` is escaped by an odd run of backslashes.
pub fn escaped(text: &str, from: usize) -> bool {
    text.as_bytes()[..from].iter().rev().take_while(|b| **b == b'\\').count() % 2 == 1
}

/// `/(?<![!#])\[\[([^\]\n]+)\]\]/g`: (from, to, inner).
fn wiki_matches(text: &str, reject_before: &[u8]) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'[' && bytes[i + 1] == b'[' && !(i > 0 && reject_before.contains(&bytes[i - 1])) {
            let mut end = i + 2;
            while end < bytes.len() && bytes[end] != b']' && bytes[end] != b'\n' {
                end += 1;
            }
            if end > i + 2 && bytes[end..].starts_with(b"]]") {
                out.push((i, end + 2));
                i = end + 2;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Port of `highlightRanges` (src/notes/highlight-ranges.ts), as `live_preview` has it.
fn highlight_ranges(text: &str, tree: &Tree) -> Vec<(usize, usize)> {
    use NodeKind::*;
    let mut ranges = Vec::new();
    if !text.contains("==") {
        return ranges;
    }
    let bytes = text.as_bytes();
    let raw = tree.raw();
    let mut index = 0usize;
    while index < raw.len() {
        let node = tree.node(index as u32);
        let kind = node.kind();
        if matches!(kind, FencedCode | CodeBlock | HTMLBlock | MathBlock) {
            index = raw[index].end as usize;
            continue;
        }
        if !(matches!(kind, Paragraph | Task | TableCell) || heading_level(kind).is_some()) {
            index += 1;
            continue;
        }
        let mut excluded: Vec<(usize, usize)> = Vec::new();
        let end = raw[index].end as usize;
        let mut child = index;
        while child < end {
            let n = tree.node(child as u32);
            if matches!(n.kind(), InlineCode | Image | URL | Autolink | LinkReference | LinkLabel | MathBlock) {
                excluded.push((n.from() as usize, n.to() as usize));
                child = raw[child].end as usize;
            } else {
                child += 1;
            }
        }
        let (from, to) = (node.from() as usize, node.to() as usize);
        let mut opening: Option<usize> = None;
        let mut skip = 0;
        let mut search = from;
        while let Some(found) = text[search..to].find("==") {
            let at = search + found;
            search = at + 1;
            while skip < excluded.len() && excluded[skip].1 <= at {
                skip += 1;
            }
            if excluded.get(skip).is_some_and(|e| e.0 <= at) || (at > 0 && bytes[at - 1] == b'=') || bytes.get(at + 2) == Some(&b'=') {
                continue;
            }
            search = at + 2;
            let backslashes = bytes[from..at].iter().rev().take_while(|b| **b == b'\\').count();
            if backslashes % 2 == 1 {
                continue;
            }
            let can_close = at > from && !text[..at].chars().next_back().is_some_and(is_js_space);
            if let (Some(open), true) = (opening, can_close) {
                ranges.push((open, at + 2));
                opening = None;
            } else if at + 2 < to && !text[at + 2..].chars().next().is_some_and(is_js_space) {
                opening = Some(at);
            }
        }
        index = end;
    }
    ranges
}

fn heading_level(kind: NodeKind) -> Option<u8> {
    use NodeKind::*;
    Some(match kind {
        ATXHeading1 | SetextHeading1 => 1,
        ATXHeading2 | SetextHeading2 => 2,
        ATXHeading3 => 3,
        ATXHeading4 => 4,
        ATXHeading5 => 5,
        ATXHeading6 => 6,
        _ => return None,
    })
}

fn normalize_label(label: &str) -> String {
    label.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn build(text: &str, reveal: Option<(usize, usize)>) -> Vec<Line> {
    use NodeKind::*;
    let tree = markdown::parse(text);
    let length = text.len();
    let bytes = text.as_bytes();
    let mut starts = vec![0usize];
    starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
    let line_of = |pos: usize| starts.partition_point(|start| *start <= pos).saturating_sub(1);
    let line_end = |index: usize| if index + 1 < starts.len() { starts[index + 1] - 1 } else { length };
    let mut lines: Vec<Line> = starts.iter().map(|from| Line { from: *from, ..Line::default() }).collect();
    let mut flags = vec![0u16; length];
    let mut target_index = vec![0u32; length];
    let mut targets: Vec<String> = Vec::new();
    let mut replacements: HashMap<usize, Replacement> = HashMap::new();
    let mut protected: Vec<(usize, usize)> = Vec::new();

    fn replace(replacements: &mut HashMap<usize, Replacement>, from: usize, to: usize, widget: Option<Widget>) {
        if from >= to {
            return;
        }
        if replacements.get(&from).is_none_or(|existing| existing.to < to) {
            replacements.insert(from, Replacement { to, widget });
        }
    }
    let mut mark = |flags: &mut Vec<u16>, target_index: &mut Vec<u32>, from: usize, to: usize, flag: u16, target: Option<String>| {
        let index = target.map(|t| {
            targets.push(t);
            targets.len() as u32
        });
        for i in from.min(length)..to.min(length) {
            flags[i] |= flag;
            if let Some(index) = index {
                target_index[i] = index;
            }
        }
    };
    let space = |pos: usize| usize::from(bytes.get(pos) == Some(&b' '));

    // A leading YAML block reads as metadata, as in notes.
    let frontmatter = frontmatter_length(text);
    if frontmatter > 0 {
        for line in &mut lines[..=line_of(frontmatter - 1)] {
            line.code = true;
        }
    }

    let raw = tree.raw();
    let mut references: HashMap<String, String> = HashMap::new();
    for node in tree.iter() {
        if node.kind() == LinkReference
            && let (Some(label), Some(url)) = (node.child(LinkLabel), node.child(URL))
        {
            let (lf, lt) = (label.from() as usize, label.to() as usize);
            references.insert(normalize_label(text[lf + 1..lt - 1].trim()), text[url.from() as usize..url.to() as usize].to_owned());
        }
    }

    let mut index = 0usize;
    while index < raw.len() {
        let node = tree.node(index as u32);
        let (kind, from, to) = (node.kind(), node.from() as usize, node.to() as usize);
        let skip_children = raw[index].end as usize;
        let mut descend = true;
        if kind != Document && to <= frontmatter {
            descend = false;
        } else {
            match kind {
                InlineMath | MathBlock => {
                    protected.push((from, to));
                    descend = false;
                    let raw_text = &text[from..to];
                    let delimiter = if raw_text.starts_with("$$") { 2 } else { 1 };
                    if raw_text.ends_with(&"$".repeat(delimiter)) && raw_text.len() > delimiter * 2 {
                        let block = kind == MathBlock;
                        let source = if block {
                            let parts: Vec<&str> = raw_text.split('\n').collect();
                            let inner = if parts.len() >= 2 { &parts[1..parts.len() - 1] } else { &[][..] };
                            inner.iter().map(|line| strip_quote_marks(line)).collect::<Vec<_>>().join("\n").trim().to_owned()
                        } else {
                            raw_text[delimiter..raw_text.len() - delimiter].replace('\n', " ").trim().to_owned()
                        };
                        let parent = node.parent();
                        let display = block
                            || (delimiter == 2
                                && parent.is_some_and(|p| p.kind() == Paragraph && p.from() as usize == from && p.to() as usize == to));
                        replace(&mut replacements, from, to, Some(Widget::Math { source, display, raw: raw_text.to_owned() }));
                    }
                }
                FencedCode | CodeBlock | HTMLBlock | Table => {
                    protected.push((from, to));
                    descend = false;
                    // The parser can classify extra spaces on an empty list item as empty code.
                    if !(kind == CodeBlock && text[from..to].trim().is_empty()) {
                        for line in &mut lines[line_of(from)..=line_of(to).min(starts.len() - 1)] {
                            line.code = true;
                        }
                        if kind == FencedCode {
                            let (first, last) = (line_of(from), line_of(to));
                            replace(&mut replacements, starts[first], line_end(first), None);
                            lines[first].edge = true;
                            if last != first && is_fence_line(&text[starts[last]..line_end(last)]) {
                                replace(&mut replacements, starts[last], line_end(last), None);
                                lines[last].edge = true;
                            }
                        }
                    }
                }
                InlineCode => {
                    mark(&mut flags, &mut target_index, from, to, CODE, None);
                    protected.push((from, to));
                }
                HeaderMark => replace(&mut replacements, from, line_end(line_of(from)).min(to + space(to)), None),
                StrongEmphasis => mark(&mut flags, &mut target_index, from, to, BOLD, None),
                Emphasis => mark(&mut flags, &mut target_index, from, to, ITALIC, None),
                Strikethrough => mark(&mut flags, &mut target_index, from, to, STRIKE | MUTED, None),
                EmphasisMark | StrikethroughMark | CodeMark => replace(&mut replacements, from, to, None),
                Escape => replace(&mut replacements, from, from + 1, None),
                Blockquote => {
                    for line in &mut lines[line_of(from)..=line_of(to).min(starts.len() - 1)] {
                        line.quote = true;
                    }
                }
                QuoteMark => replace(&mut replacements, from, to + space(to), None),
                ListItem => {
                    if let Some(marker) = node.child(ListMark) {
                        let (mf, mt) = (marker.from() as usize, marker.to() as usize);
                        let first = line_of(mf);
                        if text[starts[first]..mf].chars().all(is_js_space) {
                            let depth = node.ancestors().filter(|a| a.kind() == ListItem).count();
                            let task = is_task_start(&text[mt..line_end(first)]);
                            let list = ListLine {
                                indent: depth as f64 * 30.0,
                                width: if task { 24.0 } else { (20.0f64).max((mt - mf) as f64 * 9.6 + 4.0) },
                                marker: None,
                            };
                            lines[first].list = Some(list.clone());
                            replace(&mut replacements, starts[first], mf, None);
                            let paragraphs: Vec<(usize, usize)> = node
                                .children_of(Paragraph)
                                .chain(node.children_of(Task))
                                .map(|p| (p.from() as usize, p.to() as usize))
                                .collect();
                            for (pf, pt) in paragraphs {
                                for line_index in line_of(pf)..=line_of(pt).min(starts.len() - 1) {
                                    if line_index == first {
                                        continue;
                                    }
                                    lines[line_index].list = Some(list.clone());
                                    let lf = lines[line_index].from;
                                    let indent = text[lf..line_end(line_index)].bytes().take_while(|b| *b == b' ' || *b == b'\t').count();
                                    replace(&mut replacements, lf, lf + indent, None);
                                }
                            }
                        }
                    }
                }
                ListMark => {
                    let rest = &text[to..line_end(line_of(to))];
                    let gap = rest.bytes().take_while(|b| *b == b' ' || *b == b'\t').count();
                    if is_task_start(rest) {
                        replace(&mut replacements, from, to + gap, None);
                    } else {
                        // Only the required separator belongs to the marker; extra spaces are text.
                        let marker = if bytes[from].is_ascii_digit() { Marker::Number(text[from..to].to_owned()) } else { Marker::Bullet };
                        replace(&mut replacements, from, to + gap.min(1), Some(Widget::Marker(marker)));
                    }
                }
                TaskMarker => {
                    let checked = text[from..to].contains(['x', 'X']);
                    let gap = usize::from(matches!(bytes.get(to), Some(b' ' | b'\t')));
                    replace(&mut replacements, from, to + gap, Some(Widget::Marker(Marker::Task { checked, at: from })));
                    if checked {
                        mark(&mut flags, &mut target_index, to + gap, line_end(line_of(to)), STRIKE | MUTED, None);
                    }
                }
                HorizontalRule => replace(&mut replacements, from, to, Some(Widget::Rule)),
                Link | Autolink => 'link: {
                    let url = node.child(URL);
                    // `[[wiki links]]` parse as a bracketed link; the wiki pass below handles them.
                    if url.is_none() && from > 0 && bytes[from - 1] == b'[' && bytes.get(to) == Some(&b']') {
                        descend = false;
                        break 'link;
                    }
                    if line_of(from) != line_of(to) {
                        break 'link;
                    }
                    let marks: Vec<_> = node.children_of(LinkMark).collect();
                    let reference = node.child(LinkLabel);
                    let label = if kind == Autolink {
                        &text[from + 1..to - 1]
                    } else {
                        &text[from + 1..marks.get(1).map_or(to - 1, |m| m.from() as usize)]
                    };
                    let reference_name = match reference {
                        Some(r) => {
                            let inner = &text[r.from() as usize + 1..r.to() as usize - 1];
                            if inner.is_empty() { label } else { inner }
                        }
                        None => label,
                    };
                    let target = match url {
                        Some(u) => Some(text[u.from() as usize..u.to() as usize].to_owned()),
                        None => references.get(&normalize_label(reference_name.trim())).cloned(),
                    };
                    let Some(target) = target.filter(|t| !t.is_empty()) else { break 'link };
                    let bare = target.strip_prefix('<').unwrap_or(&target);
                    let mut target = unescape_target(bare.strip_suffix('>').unwrap_or(bare));
                    if kind == Autolink && !has_scheme(&target) {
                        target = format!("mailto:{target}");
                    }
                    replace(&mut replacements, from, to, Some(Widget::Span { text: label.to_owned(), flags: LINK, target: Some(target) }));
                    protected.push((from, to));
                    descend = false;
                }
                URL if !node.parent().is_some_and(|p| matches!(p.kind(), Link | Autolink | Image | LinkReference)) => {
                    let target = &text[from..to];
                    if target.len() >= 7
                        && (target[..7].eq_ignore_ascii_case("http://")
                            || target.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("https://")))
                    {
                        replace(
                            &mut replacements,
                            from,
                            to,
                            Some(Widget::Span { text: target.to_owned(), flags: LINK, target: Some(target.to_owned()) }),
                        );
                    }
                    protected.push((from, to));
                    descend = false;
                }
                // Drawings have no embeds: images keep their source.
                Image | HTMLTag => {
                    protected.push((from, to));
                    descend = false;
                }
                _ => {}
            }
            if let Some(level) = heading_level(kind) {
                lines[line_of(from)].heading = Some(level);
            }
        }
        index = if descend { index + 1 } else { skip_children };
    }

    let guarded = |protected: &[(usize, usize)], from: usize, to: usize| protected.iter().any(|(f, t)| from < *t && to > *f);
    // Wiki syntax is not CommonMark; restrict it to ordinary text, as the live preview does.
    for (from, to) in wiki_matches(text, b"!#") {
        if from < frontmatter || guarded(&protected, from, to) || escaped(text, from) {
            continue;
        }
        let inner = &text[from + 2..to - 2];
        let mut parts = inner.split('|');
        let target = parts.next().unwrap_or("");
        let label = parts.next().filter(|l| !l.is_empty()).unwrap_or(target);
        replace(
            &mut replacements,
            from,
            to,
            Some(Widget::Span {
                text: label.to_owned(),
                flags: LINK,
                target: Some(format!("brain-note:{}", encode_uri_component(target))),
            }),
        );
    }
    for tag in note_model::tags::inline_tags(text, &tree) {
        if guarded(&protected, tag.from, tag.to) {
            continue;
        }
        if text[tag.from..].starts_with("#[[") {
            replace(
                &mut replacements,
                tag.from,
                tag.to,
                Some(Widget::Span { text: format!("#{}", tag.name), flags: TAG, target: Some(page_link(&tag.name)) }),
            );
        } else {
            mark(&mut flags, &mut target_index, tag.from, tag.to, TAG, Some(page_link(&tag.name)));
        }
    }
    for (from, to) in highlight_ranges(text, &tree) {
        mark(&mut flags, &mut target_index, from + 2, to - 2, HIGHLIGHT, None);
        replace(&mut replacements, from, from + 2, None);
        replace(&mut replacements, to - 2, to, None);
    }
    for block in note_model::embeds::identified_blocks(text, &tree) {
        replace(&mut replacements, block.marker_from, block.marker_to, None);
    }

    let count = lines.len();
    // Lines the selection touches show their source, keeping only heading and code styles.
    let revealed = reveal.map(|(from, to)| line_of(from.min(length))..=line_of(to.min(length)));
    for index in 0..count {
        let raw = revealed.as_ref().is_some_and(|lines| lines.contains(&index));
        if raw {
            let line = &mut lines[index];
            (line.hidden, line.list, line.quote, line.rule, line.edge) = (false, None, false, false, false);
        }
        if lines[index].hidden {
            continue;
        }
        let mut end = line_end(index);
        let mut open: Option<usize> = None;
        let mut pos = lines[index].from;
        while pos < end {
            if let Some(replacement) = replacements.get(&pos).filter(|_| !raw) {
                open = None;
                match &replacement.widget {
                    Some(Widget::Span { text: label, flags: widget_flags, target }) => lines[index].spans.push(Span {
                        text: label.clone(),
                        flags: widget_flags | (flags[pos] & !(LINK | TAG | CODE)),
                        target: target.clone(),
                        from: pos,
                        math: None,
                    }),
                    // A marker that doesn't start its line (a list in a quote) takes the default list metrics.
                    Some(Widget::Marker(marker)) => {
                        let task = matches!(marker, Marker::Task { .. });
                        lines[index]
                            .list
                            .get_or_insert(ListLine { indent: 0.0, width: if task { 24.0 } else { 20.0 }, marker: None })
                            .marker = Some(marker.clone());
                    }
                    Some(Widget::Rule) => lines[index].rule = true,
                    Some(Widget::Math { source, display, raw }) => {
                        lines[index].spans.push(Span {
                            text: raw.clone(),
                            flags: flags[pos] & !(LINK | TAG | CODE),
                            target: None,
                            from: pos,
                            math: Some(MathSpan { source: source.clone(), display: *display }),
                        });
                        // A formula spanning lines joins them, as the live preview's replacement does.
                        if replacement.to > end {
                            let last = line_of(replacement.to);
                            for line in &mut lines[index + 1..=last.min(count - 1)] {
                                line.hidden = true;
                            }
                            end = line_end(last);
                        }
                    }
                    None => {}
                }
                pos = (pos + 1).max(replacement.to.min(end));
                while pos < length && !text.is_char_boundary(pos) {
                    pos += 1;
                }
                continue;
            }
            let character = text[pos..].chars().next().expect("char");
            let next = pos + character.len_utf8();
            let target = (target_index[pos] > 0).then(|| targets[target_index[pos] as usize - 1].clone());
            let flag = flags[pos];
            let spans = &mut lines[index].spans;
            match open.and_then(|i| spans.get_mut(i)) {
                Some(span) if span.flags == flag && span.target == target && span.math.is_none() => span.text.push(character),
                _ => {
                    spans.push(Span { text: character.to_string(), flags: flag, target, from: pos, math: None });
                    open = Some(spans.len() - 1);
                }
            }
            pos = next;
        }
    }
    lines
}

/// `line.replace(/^\s*(?:>\s*)+/, '')`
fn strip_quote_marks(line: &str) -> &str {
    let mut rest = line.trim_start_matches(is_js_space);
    if !rest.starts_with('>') {
        return line;
    }
    while let Some(after) = rest.strip_prefix('>') {
        rest = after.trim_start_matches(is_js_space);
    }
    rest
}

/// `/^\s*(`{3,}|~{3,})\s*$/`
fn is_fence_line(line: &str) -> bool {
    let trimmed = line.trim_matches(is_js_space);
    trimmed.len() >= 3 && (trimmed.bytes().all(|b| b == b'`') || trimmed.bytes().all(|b| b == b'~'))
}

/// `/^\s+\[[ xX]\]/`
fn is_task_start(rest: &str) -> bool {
    let trimmed = rest.trim_start_matches(is_js_space);
    trimmed.len() < rest.len()
        && trimmed.len() >= 3
        && trimmed.as_bytes()[0] == b'['
        && matches!(trimmed.as_bytes()[1], b' ' | b'x' | b'X')
        && trimmed.as_bytes()[2] == b']'
}

/// `/^[a-z][a-z\d+.-]*:/i`
fn has_scheme(target: &str) -> bool {
    let bytes = target.as_bytes();
    if !bytes.first().is_some_and(u8::is_ascii_alphabetic) {
        return false;
    }
    for b in &bytes[1..] {
        match b {
            b':' => return true,
            b if b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-') => {}
            _ => return false,
        }
    }
    false
}

/// `.replace(/\\([\\()[\] ])/g, '$1')`
fn unescape_target(target: &str) -> String {
    let mut out = String::with_capacity(target.len());
    let mut chars = target.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek().is_some_and(|n| matches!(n, '\\' | '(' | ')' | '[' | ']' | ' ')) {
            out.push(chars.next().expect("peeked"));
        } else {
            out.push(c);
        }
    }
    out
}

/// Flips the task checkbox whose `[` is at `at`.
pub fn toggle_task(text: &str, at: usize) -> String {
    let mark = text.get(at..at + 3).unwrap_or("");
    let bytes = mark.as_bytes();
    if !(bytes.len() == 3 && bytes[0] == b'[' && matches!(bytes[1], b' ' | b'x' | b'X') && bytes[2] == b']') {
        return text.to_owned();
    }
    format!("{}{}{}", &text[..at + 1], if bytes[1] == b' ' { 'x' } else { ' ' }, &text[at + 2..])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(line: &Line) -> Vec<(&str, u16)> {
        line.spans.iter().map(|s| (s.text.as_str(), s.flags)).collect()
    }

    // The cases of tests/drawings.test.ts "reads text as the live preview shows it".
    #[test]
    fn reads_text_as_the_live_preview_shows_it() {
        let lines = markdown_lines(
            "# Title\n**bold** and *it* ~~gone~~ `code` ==mark==\n- item\n  more\n1. one\n- [x] done\n> quote\n---\n[[Note|Alias]] [site](https://a.b) #tag https://c.d \\*x\\*",
        );
        assert_eq!(lines[0].heading, Some(1));
        assert_eq!(spans(&lines[0]), [("Title", 0)]);
        assert_eq!(
            spans(&lines[1]),
            [
                ("bold", BOLD),
                (" and ", 0),
                ("it", ITALIC),
                (" ", 0),
                ("gone", STRIKE | MUTED),
                (" ", 0),
                ("code", CODE),
                (" ", 0),
                ("mark", HIGHLIGHT)
            ]
        );
        assert_eq!(lines[2].list.as_ref().unwrap().marker, Some(Marker::Bullet));
        assert_eq!(spans(&lines[2]), [("item", 0)]);
        assert!(lines[3].list.is_some() && lines[3].list.as_ref().unwrap().marker.is_none());
        assert_eq!(spans(&lines[3]), [("more", 0)]);
        assert_eq!(lines[4].list.as_ref().unwrap().marker, Some(Marker::Number("1.".into())));
        let task = &lines[5];
        assert!(matches!(task.list.as_ref().unwrap().marker, Some(Marker::Task { checked: true, at: 40.. })));
        assert_eq!(spans(task), [("done", STRIKE | MUTED)]);
        assert!(lines[6].quote);
        assert_eq!(spans(&lines[6]), [("quote", 0)]);
        assert!(lines[7].rule);
        let last = &lines[8];
        assert_eq!(last.spans[0].text, "Alias");
        assert_eq!(last.spans[0].target.as_deref(), Some("brain-note:Note"));
        assert_eq!(last.spans[2].text, "site");
        assert_eq!(last.spans[2].target.as_deref(), Some("https://a.b"));
        assert!(last.spans.iter().any(|s| s.text == "#tag" && s.flags & TAG != 0 && s.target.as_deref() == Some("brain-note:tag")));
        assert!(last.spans.iter().any(|s| s.text == "https://c.d" && s.flags == LINK));
        // Escapes are hidden; as in the TypeScript, each hidden mark starts a new span.
        assert!(last.spans.iter().map(|s| s.text.as_str()).collect::<String>().ends_with(" *x*"));
    }

    #[test]
    fn code_fences_math_and_frontmatter() {
        let lines = markdown_lines("```js\nlet x = 1\n```\n$a+b$ and $$c$$\n$$\nx^2\n$$");
        assert!(lines[0].edge && lines[2].edge && lines[1].code);
        assert_eq!(spans(&lines[1]), [("let x = 1", 0)]);
        let math: Vec<_> = lines[3].spans.iter().filter_map(|s| s.math.as_ref()).collect();
        assert_eq!(math, [&MathSpan { source: "a+b".into(), display: false }, &MathSpan { source: "c".into(), display: false }]);
        assert_eq!(lines[4].spans[0].math, Some(MathSpan { source: "x^2".into(), display: true }));
        assert!(lines[5].hidden && lines[6].hidden);
        let front = markdown_lines("---\na: 1\n---\ntext");
        assert!(front[0].code && front[2].code && !front[3].code);
    }

    #[test]
    fn toggles_tasks() {
        assert_eq!(toggle_task("- [ ] a", 2), "- [x] a");
        assert_eq!(toggle_task("- [X] a", 2), "- [ ] a");
        assert_eq!(toggle_task("- a", 2), "- a");
    }
}
