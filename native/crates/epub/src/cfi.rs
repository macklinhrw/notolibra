//! EPUB CFIs (canonical fragment identifiers): `src/epub/vendor/epubcfi.js`.
//!
//! Ported from foliate-js, revision 78914aef4466eb960965702401634c2cb348e9b1
//! (MIT, Copyright (c) 2022 John Factotum; src/epub/vendor/LICENSE), with the
//! app's local change: elements named [`INJECTED_TAG`] (the bionic-reading
//! wrappers) are always skipped, as upstream's optional `filter` would skip
//! them, and a range boundary on one maps into its text, so CFIs don't
//! depend on whether word-beginning emphasis is on (vendor/README.md).
//!
//! The DOM-dependent functions are generic over [`Dom`], which the caller
//! implements for its document (Blitz's DOM in the app; [`XmlDom`] for
//! roxmltree and [`OwnedDom`] for an owned copy are provided here).
//!
//! Where the JavaScript throws (a malformed path, a missing node), the
//! DOM functions return `None`. Parsing never fails: tokens that would
//! throw for want of a preceding step (`:3` with no `/`) are ignored, a
//! range with one comma gets an empty end, an index that parses to NaN
//! reads as 0 and an offset that does is dropped (JavaScript would print
//! `NaN`), and indices past `u32::MAX` saturate.
//!
//! [`Dom::filter`] stands for upstream's optional `filter` argument (the
//! reader passes none); when implemented it applies to every function,
//! where upstream passes it only to `fromRange` and `toRange`.
//!
//! `tests/cfi_golden.rs` checks parsing, printing, `compare` and
//! `buildRange` against the vendored JavaScript itself.

use crate::js;
use std::cmp::Ordering;
use std::fmt;

/// The bionic-reading wrapper element (`injectedTag`).
pub const INJECTED_TAG: &str = "sb-bionic";

/// One step of a CFI: `/index[id;s=side]:offset~temporal@x:y[text]`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub index: u32,
    pub id: Option<String>,
    pub offset: Option<u32>,
    pub temporal: Option<f64>,
    pub spatial: Vec<f64>,
    pub text: Vec<String>,
    pub side: Option<String>,
}

/// Steps split at `!` indirections.
pub type Path = Vec<Vec<Part>>;

/// A parsed CFI: a point, or a range of a common parent and two local paths.
#[derive(Clone, Debug, PartialEq)]
pub enum Cfi {
    Point(Path),
    Range { parent: Path, start: Path, end: Path },
}

/// `isCFI.test(s)`: `/^epubcfi\((.*)\)$/` (`.` excludes line terminators).
pub fn is_cfi(s: &str) -> bool {
    s.len() >= 9 && s.starts_with("epubcfi(") && s.ends_with(')') && !s[8..s.len() - 1].contains(js::is_line_terminator)
}

/// `unwrap`: the inside of `epubcfi(…)`, or the string itself.
fn unwrap(s: &str) -> &str {
    if is_cfi(s) { &s[8..s.len() - 1] } else { s }
}

/// `escapeCFI`: `^` before each of `^[](),;=`.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '^' | '[' | ']' | '(' | ')' | ',' | ';' | '=') {
            out.push('^');
        }
        out.push(c);
    }
    out
}

/// `joinIndir(...parts)`: `epubcfi(a!b…)` from wrapped or bare CFIs.
pub fn join_indir(parts: &[&str]) -> String {
    format!("epubcfi({})", parts.iter().map(|part| unwrap(part)).collect::<Vec<_>>().join("!"))
}

#[derive(Clone, Debug)]
struct Token {
    kind: String,
    number: f64,
    text: String,
}

impl Token {
    fn mark(kind: &str) -> Token {
        Token { kind: kind.into(), number: f64::NAN, text: String::new() }
    }
    fn number(kind: &str, number: f64) -> Token {
        Token { kind: kind.into(), number, text: String::new() }
    }
    fn text(kind: &str, text: &str) -> Token {
        Token { kind: kind.into(), number: f64::NAN, text: text.into() }
    }
}

/// `tokenizer`.
// `push!` clears the state as JavaScript's `push` does, even where the
// caller sets it next.
#[allow(unused_assignments)]
fn tokenize(s: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut state: Option<String> = None;
    let mut escape = false;
    let mut value = String::new();
    let chars: Vec<Option<char>> = js::trim(s).chars().map(Some).chain(std::iter::once(None)).collect();
    // `push` also clears the state and the value; `cat` clears the escape.
    macro_rules! push {
        ($token:expr) => {{
            tokens.push($token);
            state = None;
            value.clear();
        }};
    }
    macro_rules! cat {
        ($c:expr) => {{
            if let Some(c) = $c {
                value.push(c);
            }
            escape = false;
        }};
    }
    for c in chars {
        if c == Some('^') && !escape {
            escape = true;
            continue;
        }
        let digit = c.is_some_and(|c| c.is_ascii_digit());
        match state.as_deref() {
            Some("!") => push!(Token::mark("!")),
            Some(",") => push!(Token::mark(",")),
            Some(kind @ ("/" | ":")) => {
                if digit {
                    cat!(c);
                    continue;
                }
                let kind = kind.to_owned();
                push!(Token::number(&kind, js::parse_digits(&value)));
            }
            Some("~") => {
                if digit || c == Some('.') {
                    cat!(c);
                    continue;
                }
                push!(Token::number("~", js::parse_float(&value)));
            }
            Some("@") => {
                if c == Some(':') {
                    push!(Token::number("@", js::parse_float(&value)));
                    state = Some("@".into());
                    continue;
                }
                if digit || c == Some('.') {
                    cat!(c);
                    continue;
                }
                push!(Token::number("@", js::parse_float(&value)));
            }
            Some("[") => {
                if c == Some(';') && !escape {
                    push!(Token::text("[", &value));
                    state = Some(";".into());
                } else if c == Some(',') && !escape {
                    push!(Token::text("[", &value));
                    state = Some("[".into());
                } else if c == Some(']') && !escape {
                    push!(Token::text("[", &value));
                } else {
                    cat!(c);
                }
                continue;
            }
            Some(kind) if kind.starts_with(';') => {
                if c == Some('=') && !escape {
                    state = Some(format!(";{value}"));
                    value.clear();
                } else if c == Some(';') && !escape {
                    let kind = kind.to_owned();
                    push!(Token::text(&kind, &value));
                    state = Some(";".into());
                } else if c == Some(']') && !escape {
                    let kind = kind.to_owned();
                    push!(Token::text(&kind, &value));
                } else {
                    cat!(c);
                }
                continue;
            }
            _ => {}
        }
        if let Some(c @ ('/' | ':' | '~' | '@' | '[' | '!' | ',')) = c {
            state = Some(c.to_string());
        }
    }
    tokens
}

/// `parser`: one indirection level's steps.
fn parse_parts(tokens: &[Token]) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let mut state: Option<&str> = None;
    for token in tokens {
        if token.kind == "/" {
            parts.push(Part { index: js::to_u32(token.number), ..Part::default() });
        } else if let Some(last) = parts.last_mut() {
            match token.kind.as_str() {
                ":" => last.offset = (!token.number.is_nan()).then(|| js::to_u32(token.number)),
                "~" => last.temporal = Some(token.number),
                "@" => last.spatial.push(token.number),
                ";s" => last.side = Some(token.text.clone()),
                "[" => {
                    if state == Some("/") && !token.text.is_empty() {
                        last.id = Some(token.text.clone());
                    } else {
                        last.text.push(token.text.clone());
                        continue;
                    }
                }
                _ => {}
            }
        }
        state = Some(&token.kind);
    }
    parts
}

/// `splitAt(tokens, indices of kind)`: the runs between separators.
fn split_tokens<'a>(tokens: &'a [Token], kind: &str) -> Vec<&'a [Token]> {
    tokens.split(|token| token.kind == kind).collect()
}

/// `parserIndir`.
fn parse_path(tokens: &[Token]) -> Path {
    split_tokens(tokens, "!").into_iter().map(parse_parts).collect()
}

/// `parse(cfi)`, wrapped or bare.
pub fn parse(s: &str) -> Cfi {
    let tokens = tokenize(unwrap(s));
    if !tokens.iter().any(|token| token.kind == ",") {
        return Cfi::Point(parse_path(&tokens));
    }
    let mut pieces = split_tokens(&tokens, ",").into_iter().map(parse_path);
    let parent = pieces.next().unwrap_or_default();
    let start = pieces.next().unwrap_or_default();
    let end = pieces.next().unwrap_or_default();
    Cfi::Range { parent, start, end }
}

/// A JavaScript truthiness test for optional strings.
fn present(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|value| !value.is_empty())
}

/// `partToString`.
fn part_to_string(part: &Part) -> String {
    let param = present(&part.side).map(|side| format!(";s={side}")).unwrap_or_default();
    let mut out = format!("/{}", part.index);
    let id = present(&part.id);
    if let Some(id) = id {
        out.push_str(&format!("[{}{param}]", escape(id)));
    }
    // "CFI expressions [..] SHOULD include an explicit character offset"
    if let Some(offset) = part.offset
        && part.index % 2 == 1
    {
        out.push_str(&format!(":{offset}"));
    }
    if let Some(temporal) = part.temporal
        && temporal != 0.0
        && !temporal.is_nan()
    {
        out.push_str(&format!("~{}", js::number(temporal)));
    }
    if !part.spatial.is_empty() {
        out.push_str(&format!("@{}", part.spatial.iter().map(|x| js::number(*x)).collect::<Vec<_>>().join(":")));
    }
    if !part.text.is_empty() || (id.is_none() && !param.is_empty()) {
        out.push_str(&format!("[{}{param}]", part.text.iter().map(|text| escape(text)).collect::<Vec<_>>().join(",")));
    }
    out
}

fn path_to_string(path: &Path) -> String {
    path.iter().map(|parts| parts.iter().map(part_to_string).collect::<String>()).collect::<Vec<_>>().join("!")
}

impl fmt::Display for Cfi {
    /// `toString`: the CFI wrapped in `epubcfi(…)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let inner = match self {
            Cfi::Point(path) => path_to_string(path),
            Cfi::Range { parent, start, end } => [parent, start, end].map(path_to_string).join(","),
        };
        write!(f, "epubcfi({inner})")
    }
}

/// `concatArrays(a, b)`: `b`'s first level appended to `a`'s last.
fn concat_paths(a: &Path, b: &Path) -> Path {
    let Some((last, init)) = a.split_last() else { return b.clone() };
    let Some((first, rest)) = b.split_first() else { return a.clone() };
    let mut joined = init.to_vec();
    joined.push(last.iter().chain(first).cloned().collect());
    joined.extend(rest.iter().cloned());
    joined
}

/// `collapse(cfi, toEnd)`: a range's start (or end) as a point's path.
pub fn collapse(cfi: &Cfi, to_end: bool) -> Path {
    match cfi {
        Cfi::Point(path) => path.clone(),
        Cfi::Range { parent, start, end } => concat_paths(parent, if to_end { end } else { start }),
    }
}

/// `collapse(string, toEnd)`.
pub fn collapse_str(s: &str, to_end: bool) -> String {
    Cfi::Point(collapse(&parse(s), to_end)).to_string()
}

/// `buildRange(from, to)`: a range CFI from `from`'s start to `to`'s end.
/// Ranges across documents aren't allowed: only the last indirection level
/// is compared, and the earlier levels come from `from`.
pub fn build_range(from: &Cfi, to: &Cfi) -> Cfi {
    let from = collapse(from, false);
    let to = collapse(to, true);
    let empty = Vec::new();
    let local_from = from.last().unwrap_or(&empty);
    let local_to = to.last().unwrap_or(&empty);
    let (mut local_parent, mut local_start, mut local_end) = (Vec::new(), Vec::new(), Vec::new());
    let mut push_to_parent = true;
    for i in 0..local_from.len().max(local_to.len()) {
        let (a, b) = (local_from.get(i), local_to.get(i));
        let truthy = |part: Option<&Part>| part.and_then(|p| p.offset).is_some_and(|offset| offset != 0);
        push_to_parent &= matches!((a, b), (Some(a), Some(b)) if a.index == b.index) && !truthy(a) && !truthy(b);
        if push_to_parent {
            local_parent.extend(a.cloned());
        } else {
            local_start.extend(a.cloned());
            local_end.extend(b.cloned());
        }
    }
    let mut parent: Path = from[..from.len().saturating_sub(1)].to_vec();
    parent.push(local_parent);
    Cfi::Range { parent, start: vec![local_start], end: vec![local_end] }
}

fn compare_paths(a: &Path, b: &Path) -> Ordering {
    let empty = Vec::new();
    for i in 0..a.len().max(b.len()) {
        let (p, q) = (a.get(i).unwrap_or(&empty), b.get(i).unwrap_or(&empty));
        let max_index = p.len().max(q.len());
        for j in 0..max_index {
            let (Some(x), Some(y)) = (p.get(j), q.get(j)) else {
                return if p.get(j).is_none() { Ordering::Less } else { Ordering::Greater };
            };
            match x.index.cmp(&y.index) {
                Ordering::Equal => {}
                other => return other,
            }
            // TODO upstream: compare temporal & spatial offsets.
            if j + 1 == max_index
                && let (Some(x), Some(y)) = (x.offset, y.offset)
                && x != y
            {
                return x.cmp(&y);
            }
        }
    }
    Ordering::Equal
}

/// `compare(a, b)`: book order; ranges by start, then end.
pub fn compare(a: &Cfi, b: &Cfi) -> Ordering {
    if matches!(a, Cfi::Range { .. }) || matches!(b, Cfi::Range { .. }) {
        return compare_paths(&collapse(a, false), &collapse(b, false)).then_with(|| compare_paths(&collapse(a, true), &collapse(b, true)));
    }
    compare_paths(&collapse(a, false), &collapse(b, false))
}

/// `compare(a, b)` on strings.
pub fn compare_str(a: &str, b: &str) -> Ordering {
    compare(&parse(a), &parse(b))
}

/// Standard CFIs for spine indices when there is no package document.
pub mod fake {
    use super::Part;

    /// `fake.fromIndex`: `epubcfi(/6/{(index + 1) * 2})`.
    pub fn from_index(index: usize) -> String {
        format!("epubcfi(/6/{})", (index + 1) * 2)
    }

    /// `fake.toIndex`: the last step's `index / 2 - 1` (fractional for an
    /// odd index, as in JavaScript); `None` for no steps.
    pub fn to_index(parts: &[Part]) -> Option<f64> {
        parts.last().map(|part| part.index as f64 / 2.0 - 1.0)
    }
}

// ---------------------------------------------------------------------------
// DOM.

/// The node kinds a CFI distinguishes: elements, character data, and the
/// rest (comments, processing instructions, documents), which it ignores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeType {
    Element,
    Text,
    CData,
    Other,
}

/// `NodeFilter.FILTER_*`: what foliate-js's optional `filter` returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Accept,
    /// The node is transparent: its children take its place.
    Skip,
    /// The node and its subtree are ignored.
    Reject,
}

/// The DOM a CFI resolves against.
pub trait Dom {
    type Node: Copy + Eq + std::fmt::Debug;
    fn document_element(&self) -> Self::Node;
    fn parent(&self, node: Self::Node) -> Option<Self::Node>;
    /// Every child, in order.
    fn child_nodes(&self, node: Self::Node) -> Vec<Self::Node>;
    fn node_type(&self, node: Self::Node) -> NodeType;
    /// Elements only.
    fn local_name(&self, node: Self::Node) -> Option<String>;
    /// The id attribute.
    fn id(&self, node: Self::Node) -> Option<String>;
    /// UTF-16 code units of a text/CDATA node.
    fn text_len(&self, node: Self::Node) -> usize;
    fn element_by_id(&self, id: &str) -> Option<Self::Node>;
    /// foliate-js's optional `filter` argument; the reader passes none, so
    /// everything is accepted. ([`INJECTED_TAG`] elements are skipped
    /// regardless.)
    fn filter(&self, _node: Self::Node) -> Filter {
        Filter::Accept
    }
}

/// A range boundary as the DOM Range API has it: in a text node, a UTF-16
/// offset; in an element, a child index (`setStartBefore`/`After` become
/// the parent and the node's index).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Boundary<N> {
    pub node: N,
    pub offset: usize,
}

fn is_text<D: Dom>(dom: &D, node: D::Node) -> bool {
    matches!(dom.node_type(node), NodeType::Text | NodeType::CData)
}

fn is_element<D: Dom>(dom: &D, node: D::Node) -> bool {
    dom.node_type(node) == NodeType::Element
}

fn is_injected<D: Dom>(dom: &D, node: D::Node) -> bool {
    is_element(dom, node) && dom.local_name(node).as_deref() == Some(INJECTED_TAG)
}

/// `skipInjected(filter)`.
fn filter<D: Dom>(dom: &D, node: D::Node) -> Filter {
    if is_injected(dom, node) { Filter::Skip } else { dom.filter(node) }
}

/// `getChildNodes`: element and character-data children, with skipped
/// nodes replaced by their own children and rejected ones dropped.
fn get_child_nodes<D: Dom>(dom: &D, node: D::Node) -> Vec<D::Node> {
    let mut nodes = Vec::new();
    for child in dom.child_nodes(node) {
        // "content other than element and character data is ignored"
        if !is_text(dom, child) && !is_element(dom, child) {
            continue;
        }
        match filter(dom, child) {
            Filter::Reject => {}
            Filter::Skip => nodes.extend(get_child_nodes(dom, child)),
            Filter::Accept => nodes.push(child),
        }
    }
    nodes
}

/// An entry of `indexChildNodes`.
#[derive(Clone, Debug, PartialEq)]
enum Entry<N> {
    Before,
    After,
    First,
    Last,
    /// The empty chunk between two adjacent elements (`null`).
    Missing,
    Node(N),
    /// Two or more text nodes counted as one chunk.
    Chunk(Vec<N>),
}

/// `indexChildNodes`: `[before, (first), element, text, …, element, (last),
/// after]`, so a child's position is its CFI index. `None` for no children,
/// where the JavaScript throws.
fn index_child_nodes<D: Dom>(dom: &D, node: D::Node) -> Option<Vec<Entry<D::Node>>> {
    let mut entries: Vec<Entry<D::Node>> = Vec::new();
    for child in get_child_nodes(dom, node) {
        let text = is_text(dom, child);
        match entries.last_mut() {
            None => entries.push(Entry::Node(child)),
            // "there is one chunk between each pair of child elements"
            Some(last) if text => match last {
                Entry::Chunk(chunk) => chunk.push(child),
                Entry::Node(previous) if is_text(dom, *previous) => *last = Entry::Chunk(vec![*previous, child]),
                _ => entries.push(Entry::Node(child)),
            },
            Some(Entry::Node(previous)) if is_element(dom, *previous) => {
                entries.push(Entry::Missing);
                entries.push(Entry::Node(child));
            }
            Some(_) => entries.push(Entry::Node(child)),
        }
    }
    let element = |entry: Option<&Entry<D::Node>>| matches!(entry, Some(Entry::Node(n)) if is_element(dom, *n));
    if entries.is_empty() {
        return None;
    }
    // "the first chunk is located before the first child element"
    if element(entries.first()) {
        entries.insert(0, Entry::First);
    }
    // "the last chunk is located after the last child element"
    if element(entries.last()) {
        entries.push(Entry::Last);
    }
    // "'virtual' elements": "0 is a valid index", "n+2 is a valid index"
    entries.insert(0, Entry::Before);
    entries.push(Entry::After);
    Some(entries)
}

/// Where `partsToNode` lands.
enum Resolved<N> {
    At(N, Option<u32>),
    Before(N),
    After(N),
}

/// `partsToNode(node, parts)`.
fn parts_to_node<D: Dom>(dom: &D, root: D::Node, parts: &[Part]) -> Option<Resolved<D::Node>> {
    let last = parts.last()?;
    if let Some(id) = present(&last.id)
        && let Some(element) = dom.element_by_id(id)
    {
        return Some(Resolved::At(element, Some(0)));
    }
    enum Current<N> {
        Node(N),
        Chunk(Vec<N>),
    }
    let mut current = Some(Current::Node(root));
    for part in parts {
        let next = match &current {
            None => None,
            Some(Current::Node(node)) => index_child_nodes(dom, *node)?.get(part.index as usize).cloned(),
            Some(Current::Chunk(_)) => return None,
        };
        let container = match &current {
            Some(Current::Node(node)) => Some(*node),
            _ => None,
        };
        // Non-existent nodes.
        match next {
            Some(Entry::First) => {
                let node = container?;
                return Some(Resolved::At(dom.child_nodes(node).first().copied().unwrap_or(node), None));
            }
            Some(Entry::Last) => {
                let node = container?;
                return Some(Resolved::At(dom.child_nodes(node).last().copied().unwrap_or(node), None));
            }
            Some(Entry::Before) => return Some(Resolved::Before(container?)),
            Some(Entry::After) => return Some(Resolved::After(container?)),
            Some(Entry::Node(node)) => current = Some(Current::Node(node)),
            Some(Entry::Chunk(chunk)) => current = Some(Current::Chunk(chunk)),
            Some(Entry::Missing) | None => current = None,
        }
    }
    match current? {
        Current::Node(node) => Some(Resolved::At(node, last.offset)),
        // The underlying text node and offset in the chunk.
        Current::Chunk(chunk) => {
            let offset = last.offset? as usize;
            let mut sum = 0;
            for node in chunk {
                let length = dom.text_len(node);
                if sum + length >= offset {
                    return Some(Resolved::At(node, Some((offset - sum) as u32)));
                }
                sum += length;
            }
            None
        }
    }
}

/// `nodeToParts(node, offset)`.
fn node_to_parts<D: Dom>(dom: &D, node: D::Node, offset: Option<usize>) -> Vec<Part> {
    let (mut node, mut offset) = (node, offset);
    // A boundary on an injected wrapper is a boundary in its text.
    if is_injected(dom, node)
        && let Some(first) = dom.child_nodes(node).first().copied()
    {
        offset = Some(if offset.unwrap_or(0) != 0 { dom.text_len(first) } else { 0 });
        node = first;
    }
    let id = if is_element(dom, node) { dom.id(node).filter(|id| !id.is_empty()) } else { None };
    let root = dom.document_element();
    let mut parent = dom.parent(node);
    while let Some(p) = parent
        && p != root
        && filter(dom, p) == Filter::Skip
    {
        parent = dom.parent(p);
    }
    let Some(parent) = parent else { return Vec::new() };
    let indexed = index_child_nodes(dom, parent).unwrap_or_default();
    let found = indexed.iter().position(|entry| match entry {
        Entry::Node(n) => *n == node,
        Entry::Chunk(chunk) => chunk.contains(&node),
        _ => false,
    });
    let mut parts = if parent != root { node_to_parts(dom, parent, None) } else { Vec::new() };
    // Ignored nodes have no part.
    if let Some(index) = found {
        // Adjust the offset as if merging the text nodes in the chunk.
        if let Entry::Chunk(chunk) = &indexed[index] {
            let mut sum = 0;
            for &x in chunk {
                if x == node {
                    sum += offset.unwrap_or(0);
                    break;
                }
                sum += dom.text_len(x);
            }
            offset = Some(sum);
        }
        parts.push(Part { id, index: index as u32, offset: offset.map(|o| o.min(u32::MAX as usize) as u32), ..Part::default() });
    }
    parts
}

/// `fromRange(range)`: the local CFI (wrapped) of a range in a section
/// document; collapsed when `start == end`.
pub fn from_range<D: Dom>(dom: &D, start: Boundary<D::Node>, end: Boundary<D::Node>) -> String {
    let start_parts = node_to_parts(dom, start.node, Some(start.offset));
    if start == end {
        return Cfi::Point(vec![start_parts]).to_string();
    }
    let end_parts = node_to_parts(dom, end.node, Some(end.offset));
    build_range(&Cfi::Point(vec![start_parts]), &Cfi::Point(vec![end_parts])).to_string()
}

/// A resolved position as a Range boundary; `None` where `setStart` throws.
fn boundary<D: Dom>(dom: &D, resolved: Resolved<D::Node>) -> Option<Boundary<D::Node>> {
    let index_in_parent = |node: D::Node| {
        let parent = dom.parent(node)?;
        let index = dom.child_nodes(parent).iter().position(|child| *child == node)?;
        Some((parent, index))
    };
    match resolved {
        Resolved::At(node, offset) => {
            let offset = offset.unwrap_or(0) as usize;
            let length = match dom.node_type(node) {
                NodeType::Text | NodeType::CData => dom.text_len(node),
                NodeType::Element => dom.child_nodes(node).len(),
                NodeType::Other => 0,
            };
            (offset <= length).then_some(Boundary { node, offset })
        }
        Resolved::Before(node) => index_in_parent(node).map(|(node, offset)| Boundary { node, offset }),
        Resolved::After(node) => index_in_parent(node).map(|(node, index)| Boundary { node, offset: index + 1 }),
    }
}

/// `toRange(doc, parts)`: the range a local CFI (the spine step already
/// removed, as `resolveCFI` does) names. The boundaries are returned as
/// found; a DOM Range would collapse an inverted pair.
pub fn to_range<D: Dom>(dom: &D, local: &Cfi) -> Option<(Boundary<D::Node>, Boundary<D::Node>)> {
    let root = dom.document_element();
    let start = parts_to_node(dom, root, collapse(local, false).first()?)?;
    let end = parts_to_node(dom, root, collapse(local, true).first()?)?;
    Some((boundary(dom, start)?, boundary(dom, end)?))
}

/// `toElement(doc, parts)`: the node a local CFI's start names.
pub fn to_element<D: Dom>(dom: &D, local: &Cfi) -> Option<D::Node> {
    to_element_parts(dom, collapse(local, false).first()?)
}

/// `toElement(doc, steps)` for one indirection level's steps, as
/// `resolveCFI` calls it with the spine step.
pub fn to_element_parts<D: Dom>(dom: &D, parts: &[Part]) -> Option<D::Node> {
    match parts_to_node(dom, dom.document_element(), parts)? {
        Resolved::At(node, _) | Resolved::Before(node) | Resolved::After(node) => Some(node),
    }
}

/// `fromElements(elements)`: CFIs (wrapped) for sorted elements sharing one
/// parent, as the package's `<itemref>`s.
pub fn from_elements<D: Dom>(dom: &D, elements: &[D::Node]) -> Vec<String> {
    let mut results = Vec::new();
    let Some(&first) = elements.first() else { return results };
    let Some(parent) = dom.parent(first) else { return results };
    let parts = node_to_parts(dom, parent, None);
    for (index, entry) in index_child_nodes(dom, parent).unwrap_or_default().into_iter().enumerate() {
        let Some(&element) = elements.get(results.len()) else { break };
        if entry == Entry::Node(element) {
            let mut path = parts.clone();
            path.push(Part { id: dom.id(element).filter(|id| !id.is_empty()), index: index as u32, ..Part::default() });
            results.push(Cfi::Point(vec![path]).to_string());
        }
    }
    results
}

// ---------------------------------------------------------------------------
// XML documents.

/// [`Dom`] over a roxmltree document. roxmltree merges CDATA sections into
/// their text and drops empty ones, which leaves CFI chunks unchanged.
#[derive(Clone, Copy, Debug)]
pub struct XmlDom<'a, 'input>(pub &'a roxmltree::Document<'input>);

impl<'a, 'input> Dom for XmlDom<'a, 'input> {
    type Node = roxmltree::Node<'a, 'input>;
    fn document_element(&self) -> Self::Node {
        self.0.root_element()
    }
    fn parent(&self, node: Self::Node) -> Option<Self::Node> {
        node.parent()
    }
    fn child_nodes(&self, node: Self::Node) -> Vec<Self::Node> {
        node.children().collect()
    }
    fn node_type(&self, node: Self::Node) -> NodeType {
        if node.is_element() {
            NodeType::Element
        } else if node.is_text() {
            NodeType::Text
        } else {
            NodeType::Other
        }
    }
    fn local_name(&self, node: Self::Node) -> Option<String> {
        node.is_element().then(|| node.tag_name().name().to_owned())
    }
    fn id(&self, node: Self::Node) -> Option<String> {
        node.attribute("id").map(str::to_owned)
    }
    fn text_len(&self, node: Self::Node) -> usize {
        node.text().map(js::utf16_len).unwrap_or(0)
    }
    fn element_by_id(&self, id: &str) -> Option<Self::Node> {
        self.0.descendants().find(|node| node.is_element() && node.attribute("id") == Some(id))
    }
}

/// An owned copy of an XML document's structure (names, unprefixed
/// attributes, text lengths), so a parsed package can be kept and searched.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OwnedDom {
    nodes: Vec<OwnedNode>,
    root: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct OwnedNode {
    parent: Option<usize>,
    children: Vec<usize>,
    kind: Option<NodeType>,
    name: Option<String>,
    attributes: Vec<(String, String)>,
    text_len: usize,
}

impl OwnedDom {
    /// Copies `document`.
    pub fn new(document: &roxmltree::Document) -> OwnedDom {
        let mut dom = OwnedDom::default();
        let root = document.root();
        dom.copy(root, None);
        dom.root = dom.nodes.iter().position(|node| node.kind == Some(NodeType::Element)).unwrap_or(0);
        dom
    }

    fn copy(&mut self, node: roxmltree::Node, parent: Option<usize>) -> usize {
        let index = self.nodes.len();
        let kind = XmlDom(node.document()).node_type(node);
        self.nodes.push(OwnedNode {
            parent,
            children: Vec::new(),
            kind: Some(kind),
            name: node.is_element().then(|| node.tag_name().name().to_owned()),
            attributes: node
                .attributes()
                .filter(|a| a.namespace().is_none())
                .map(|a| (a.name().to_owned(), a.value().to_owned()))
                .collect(),
            text_len: node.text().filter(|_| node.is_text()).map(js::utf16_len).unwrap_or(0),
        });
        for child in node.children() {
            let child = self.copy(child, Some(index));
            self.nodes[index].children.push(child);
        }
        index
    }

    /// An unprefixed attribute's value.
    pub fn attribute(&self, node: usize, name: &str) -> Option<&str> {
        self.nodes.get(node)?.attributes.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }
}

impl Dom for OwnedDom {
    type Node = usize;
    fn document_element(&self) -> usize {
        self.root
    }
    fn parent(&self, node: usize) -> Option<usize> {
        self.nodes.get(node)?.parent
    }
    fn child_nodes(&self, node: usize) -> Vec<usize> {
        self.nodes.get(node).map(|n| n.children.clone()).unwrap_or_default()
    }
    fn node_type(&self, node: usize) -> NodeType {
        self.nodes.get(node).and_then(|n| n.kind).unwrap_or(NodeType::Other)
    }
    fn local_name(&self, node: usize) -> Option<String> {
        self.nodes.get(node)?.name.clone()
    }
    fn id(&self, node: usize) -> Option<String> {
        self.attribute(node, "id").map(str::to_owned)
    }
    fn text_len(&self, node: usize) -> usize {
        self.nodes.get(node).map_or(0, |n| n.text_len)
    }
    fn element_by_id(&self, id: &str) -> Option<usize> {
        (0..self.nodes.len()).find(|&node| self.node_type(node) == NodeType::Element && self.attribute(node, "id") == Some(id))
    }
}
