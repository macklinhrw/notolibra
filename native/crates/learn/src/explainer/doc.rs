//! The page model of an explainer (docs/learn-explainer-native.md, "The page
//! model"): the file parsed into blocks and inlines, numbered and with its
//! references resolved, as the browser runtime's `build()` makes the page,
//! so the app can draw it natively. No gpui.
//!
//! What follows `explainer/explainer.js`: section and figure numbering and
//! the labels references read (`build`, `fillRefs`), wiki links (`wikiLinks`),
//! `\$` (`literalDollars`), math as KaTeX's auto-render splits it, download
//! and copy links, the quiz link's default text. Change both together.
//!
//! Parsing never fails: what's outside the format is skipped, keeping its
//! text where it has any. [`super::check`] reports it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use html5ever::tendril::TendrilSink as _;
use markup5ever_rcdom::{Handle, NodeData, RcDom};

/// A run of inline content.
pub type Inlines = Vec<Inline>;

/// The format's colour classes (the theme's colours).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Colour {
    Blue,
    Green,
    Red,
    Cyan,
    Pink,
    Violet,
    Orange,
    Yellow,
    Muted,
}

impl Colour {
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "blue" => Self::Blue,
            "green" => Self::Green,
            "red" => Self::Red,
            "cyan" => Self::Cyan,
            "pink" => Self::Pink,
            "violet" => Self::Violet,
            "orange" => Self::Orange,
            "yellow" => Self::Yellow,
            "muted" => Self::Muted,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Blue => "blue",
            Self::Green => "green",
            Self::Red => "red",
            Self::Cyan => "cyan",
            Self::Pink => "pink",
            Self::Violet => "violet",
            Self::Orange => "orange",
            Self::Yellow => "yellow",
            Self::Muted => "muted",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Inline {
    /// Whitespace already collapsed as HTML does (kept as written in code listings).
    Text(String),
    Bold(Inlines),
    Italic(Inlines),
    Code(Inlines),
    Colour(Colour, Inlines),
    Link {
        href: String,
        kind: LinkKind,
        inlines: Inlines,
    },
    /// Inline TeX (`$…$`), as written.
    Math(String),
    Sub(Inlines),
    Sup(Inlines),
    Break,
    Kbd(Inlines),
    Strike(Inlines),
    Underline(Inlines),
    /// `<term-link>`: a term of the lesson's `Terminology.md`.
    Term {
        term: String,
        inlines: Inlines,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkKind {
    /// An address with a scheme (`https:`, `obsidian:`, …): opens in the browser.
    Web,
    /// A relative link to a vault file.
    Vault,
    /// `#id` on the page. An empty one shows its label ("Section 2"), or `#id` if there's none.
    Ref { id: String },
    /// `[[target]]`, `[[target|shown]]`, `[[target#Heading]]`.
    Wiki { target: String },
    /// `<a download="file" href="#pre-id">`: saves the `pre`'s text.
    Download { file: String, target_id: String },
    /// `<a data-copy href="#pre-id">`: copies the `pre`'s text.
    Copy { target_id: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParagraphKind {
    Plain,
    Note,
    Legend,
    Kicker,
    Byline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AsideKind {
    Definition,
    Remark,
    Checkpoint,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// A `section`; numbered when it's on the page's top level and has an `h2` (its title).
    Section {
        id: Option<String>,
        number: Option<usize>,
        title: Inlines,
        blocks: Vec<Block>,
    },
    /// `h3` and `h4` (and, outside their places, `h1` and `h2`).
    Heading {
        level: u8,
        id: Option<String>,
        inlines: Inlines,
    },
    Paragraph {
        kind: ParagraphKind,
        inlines: Inlines,
    },
    /// `$$…$$` on its own, as written.
    DisplayMath(String),
    /// Each item's inline content is a paragraph; nested lists stay nested.
    List {
        ordered: bool,
        items: Vec<Vec<Block>>,
    },
    /// `ul.checklist`: each item and its `data-minutes`.
    Checklist {
        id: Option<String>,
        items: Vec<(Vec<Block>, Option<u32>)>,
    },
    /// The `h4` is the title (a checkpoint has none).
    Aside {
        kind: AsideKind,
        id: Option<String>,
        title: Option<Inlines>,
        blocks: Vec<Block>,
    },
    /// `div.columns`: one column per child (a card column is `[Block::Card]`).
    /// `widths` are relative (`data-widths`, else 1 each); with more columns
    /// than widths, the rest wrap to a new row, as a CSS grid does.
    Columns {
        id: Option<String>,
        widths: Vec<f32>,
        columns: Vec<Vec<Block>>,
    },
    /// `div.grid`: equal cells, one per child, `columns` to a row
    /// (`data-columns`; fewer on a narrow pane), `gap` apart (`data-gap`).
    Grid {
        id: Option<String>,
        columns: usize,
        gap: GridGap,
        cells: Vec<Vec<Block>>,
    },
    /// A `div.card` (alone, or as a column).
    Card {
        id: Option<String>,
        blocks: Vec<Block>,
    },
    Figure(Figure),
    Table(Table),
    Code(Code),
    /// `pre.mermaid`: a Mermaid definition, drawn as its diagram.
    Diagram {
        id: Option<String>,
        source: String,
    },
    Details {
        id: Option<String>,
        open: bool,
        summary: Inlines,
        blocks: Vec<Block>,
    },
    Rule,
    Image(Image),
    /// `<quiz-link>`; `skill` is `None` for the skill the file is named for.
    QuizLink {
        skill: Option<String>,
        inlines: Inlines,
    },
    StopWatch {
        id: Option<String>,
        laps: Vec<String>,
    },
}

/// How far apart a `div.grid`'s cells are (`data-gap`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GridGap {
    Tight,
    #[default]
    Normal,
    Loose,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Figure {
    pub id: Option<String>,
    /// Its place among the page's figures (all of them, in document order).
    pub index: usize,
    /// Numbered only when it has a caption.
    pub number: Option<usize>,
    pub small: bool,
    /// `figure.wide`: past the page's column, as wide as the pane lets it be.
    pub wide: bool,
    pub content: FigureContent,
    /// Without the "Figure N." the runtime puts before it.
    pub caption: Option<Inlines>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FigureContent {
    /// An index into [`Doc::figures`]: the figure's program.
    Program(usize),
    Table(Table),
    Code(Code),
    Image(Image),
    Blocks(Vec<Block>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub id: Option<String>,
    /// `table.numbers`: columns after the first right-aligned.
    pub numbers: bool,
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// In a `thead`.
    pub head: bool,
    /// `tr.current`: highlighted.
    pub current: bool,
    pub cells: Vec<Cell>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    /// A `th`.
    pub header: bool,
    pub colspan: u32,
    pub rowspan: u32,
    pub colour: Option<Colour>,
    pub inlines: Inlines,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Code {
    /// The `pre`'s id (download and copy links point at it).
    pub id: Option<String>,
    /// From `code.language-…`.
    pub language: Option<String>,
    /// `pre.output`: a program's output (no Copy button; wraps).
    pub output: bool,
    /// The text split into lines, as written, coloured spans kept.
    pub lines: Vec<Inlines>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub src: String,
    pub alt: String,
    pub width: Option<f32>,
}

/// A figure's program, in the order the page runs them.
#[derive(Debug, Clone, PartialEq)]
pub struct FigureScript {
    /// The figure's [`Figure::index`].
    pub figure: usize,
    pub id: Option<String>,
    pub number: Option<usize>,
    pub script: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Doc {
    /// The `<title>`.
    pub title: String,
    /// The header's `p.kicker`, `h1` and `p.byline`.
    pub kicker: Option<Inlines>,
    pub heading: Option<Inlines>,
    pub byline: Option<Inlines>,
    pub blocks: Vec<Block>,
    /// The page's own top-level script(s), joined.
    pub page_script: Option<String>,
    /// It loads its lesson's `components.js`.
    pub uses_components: bool,
    pub figures: Vec<FigureScript>,
    /// What an empty `<a href="#id">` (and `f.ref`) shows: "Section 2",
    /// "Figure 6", or an `h3`'s, `aside`'s or `details`' text (60 characters at most).
    pub labels: BTreeMap<String, String>,
}

impl Doc {
    /// Every block, depth first, in document order.
    pub fn visit<'a>(&'a self, f: &mut dyn FnMut(&'a Block)) {
        visit_blocks(&self.blocks, f);
    }
}

/// `blocks` and everything inside them, depth first, in document order.
pub fn visit_blocks<'a>(blocks: &'a [Block], f: &mut dyn FnMut(&'a Block)) {
    for block in blocks {
        f(block);
        for child in block.children() {
            visit_blocks(child, f);
        }
    }
}

impl Block {
    /// The block lists directly inside this block.
    pub fn children(&self) -> Vec<&[Block]> {
        match self {
            Block::Section { blocks, .. } | Block::Aside { blocks, .. } | Block::Card { blocks, .. } | Block::Details { blocks, .. } => {
                vec![blocks]
            }
            Block::List { items, .. } | Block::Columns { columns: items, .. } | Block::Grid { cells: items, .. } => {
                items.iter().map(Vec::as_slice).collect()
            }
            Block::Checklist { items, .. } => items.iter().map(|(blocks, _)| blocks.as_slice()).collect(),
            Block::Figure(Figure { content: FigureContent::Blocks(blocks), .. }) => vec![blocks],
            _ => Vec::new(),
        }
    }

    /// The inline runs this block holds itself (not its child blocks').
    pub fn inlines(&self) -> Vec<&Inlines> {
        fn table(t: &Table) -> Vec<&Inlines> {
            t.rows.iter().flat_map(|r| r.cells.iter().map(|c| &c.inlines)).collect()
        }
        match self {
            Block::Section { title, .. } => vec![title],
            Block::Heading { inlines, .. } | Block::Paragraph { inlines, .. } | Block::QuizLink { inlines, .. } => vec![inlines],
            Block::Aside { title, .. } => title.iter().collect(),
            Block::Details { summary, .. } => vec![summary],
            Block::Table(t) => table(t),
            Block::Code(c) => c.lines.iter().collect(),
            Block::Figure(fig) => {
                let mut out: Vec<&Inlines> = match &fig.content {
                    FigureContent::Table(t) => table(t),
                    FigureContent::Code(c) => c.lines.iter().collect(),
                    _ => Vec::new(),
                };
                out.extend(fig.caption.iter());
                out
            }
            _ => Vec::new(),
        }
    }
}

impl Inline {
    /// The inlines inside this one (bold, links, …); `None` for text, math and breaks.
    pub fn children(&self) -> Option<&Inlines> {
        match self {
            Inline::Bold(c)
            | Inline::Italic(c)
            | Inline::Code(c)
            | Inline::Colour(_, c)
            | Inline::Sub(c)
            | Inline::Sup(c)
            | Inline::Kbd(c)
            | Inline::Strike(c)
            | Inline::Underline(c) => Some(c),
            Inline::Link { inlines, .. } | Inline::Term { inlines, .. } => Some(inlines),
            Inline::Text(_) | Inline::Math(_) | Inline::Break => None,
        }
    }

    fn children_mut(&mut self) -> Option<&mut Inlines> {
        match self {
            Inline::Bold(c)
            | Inline::Italic(c)
            | Inline::Code(c)
            | Inline::Colour(_, c)
            | Inline::Sub(c)
            | Inline::Sup(c)
            | Inline::Kbd(c)
            | Inline::Strike(c)
            | Inline::Underline(c) => Some(c),
            Inline::Link { inlines, .. } | Inline::Term { inlines, .. } => Some(inlines),
            Inline::Text(_) | Inline::Math(_) | Inline::Break => None,
        }
    }
}

/// Every inline, depth first, in order.
pub fn visit_inlines<'a>(inlines: &'a [Inline], f: &mut dyn FnMut(&'a Inline)) {
    for inline in inlines {
        f(inline);
        if let Some(children) = inline.children() {
            visit_inlines(children, f);
        }
    }
}

/// The text of inlines as shown: math as its TeX, a break as a newline.
pub fn plain_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    fn go(inlines: &[Inline], out: &mut String) {
        for inline in inlines {
            match inline {
                Inline::Text(t) | Inline::Math(t) => out.push_str(t),
                Inline::Break => out.push('\n'),
                other => go(other.children().map(Vec::as_slice).unwrap_or_default(), out),
            }
        }
    }
    go(inlines, &mut out);
    out
}

/// Parses an explainer file into its page model.
pub fn parse(html: &str) -> Doc {
    let dom = html5ever::parse_document(RcDom::default(), Default::default()).one(html);
    let mut doc = Doc::default();
    if let Some(title) = find(&dom.document, "title") {
        doc.title = collapse(&text_of(&title)).trim().to_string();
    }
    let body = find(&dom.document, "body");
    let mut parser = Parser::default();
    let mut page_scripts = Vec::new();

    // As the runtime's build(): sections, then figures, then the other labels.
    if let Some(body) = &body {
        let mut n = 0;
        for section in element_children(body).filter(|c| tag(c) == Some("section")) {
            if element_children(&section).any(|c| tag(&c) == Some("h2")) {
                n += 1;
                parser.sections.insert(key(&section), n);
                if let Some(id) = attr(&section, "id") {
                    parser.labels.insert(id, format!("Section {n}"));
                }
            }
        }
    }
    let mut figures = Figures::default();
    parser.figures_and_scripts(&dom.document, None, &mut figures, &mut doc, &mut page_scripts);
    if let Some(body) = &body {
        parser.element_labels(body);
    }
    if !page_scripts.is_empty() {
        doc.page_script = Some(page_scripts.join("\n"));
    }

    if let Some(body) = &body {
        let mut pieces = Vec::new();
        for child in body.children.borrow().iter() {
            if tag(child) == Some("header") && doc.heading.is_none() && doc.kicker.is_none() {
                let extras = parser.header(child, &mut doc);
                pieces.extend(extras.into_iter().map(Piece::Block));
            } else {
                parser.piece(child, Mode::default(), &mut pieces);
            }
        }
        doc.blocks = flush(pieces, ParagraphKind::Plain);
    }
    doc.labels = parser.labels;
    doc
}

/// HTML of the format given by a figure (its readout, a panel, a button's
/// label), parsed as the browser runtime's `showHtml` shows it: wiki links,
/// math and `\$`, and empty references filled from the page's `labels`
/// ([`Doc::labels`]). Never fails.
pub fn parse_fragment(html: &str, labels: &BTreeMap<String, String>) -> Vec<Block> {
    use html5ever::{QualName, local_name, namespace_url, ns};
    let dom =
        html5ever::parse_fragment(RcDom::default(), Default::default(), QualName::new(None, ns!(html), local_name!("body")), Vec::new())
            .one(html);
    // The fragment's nodes are under the `html` element the parser makes.
    let root = find(&dom.document, "html").unwrap_or_else(|| dom.document.clone());
    let parser = Parser { labels: labels.clone(), ids: labels.keys().cloned().collect(), ..Parser::default() };
    let mut pieces = Vec::new();
    for child in root.children.borrow().iter() {
        parser.piece(child, Mode::default(), &mut pieces);
    }
    flush(pieces, ParagraphKind::Plain)
}

/// [`parse_fragment`] as one run of inlines (blocks in it on lines of their own).
pub fn parse_inline_fragment(html: &str, labels: &BTreeMap<String, String>) -> Inlines {
    let mut out = Vec::new();
    for block in parse_fragment(html, labels) {
        let inlines = match block {
            Block::Paragraph { inlines, .. } => inlines,
            other => block_inlines(&other),
        };
        if inlines.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(Inline::Break);
        }
        out.extend(inlines);
    }
    out
}

// ---------- the DOM ----------

fn key(node: &Handle) -> usize {
    Rc::as_ptr(node) as usize
}

fn tag(node: &Handle) -> Option<&str> {
    match &node.data {
        NodeData::Element { name, .. } => Some(name.local.as_ref()),
        _ => None,
    }
}

fn attr(node: &Handle, want: &str) -> Option<String> {
    match &node.data {
        NodeData::Element { attrs, .. } => attrs.borrow().iter().find(|a| a.name.local.as_ref() == want).map(|a| a.value.to_string()),
        _ => None,
    }
}

fn id(node: &Handle) -> Option<String> {
    attr(node, "id").filter(|id| !id.is_empty())
}

fn classes(node: &Handle) -> Vec<String> {
    attr(node, "class").map(|c| c.split_whitespace().map(str::to_string).collect()).unwrap_or_default()
}

fn has_class(node: &Handle, class: &str) -> bool {
    classes(node).iter().any(|c| c == class)
}

fn colour_of(node: &Handle) -> Option<Colour> {
    classes(node).iter().find_map(|c| Colour::from_name(c))
}

fn element_children(node: &Handle) -> impl Iterator<Item = Handle> {
    node.children.borrow().iter().filter(|c| matches!(c.data, NodeData::Element { .. })).cloned().collect::<Vec<_>>().into_iter()
}

fn first_child(node: &Handle, want: &str) -> Option<Handle> {
    element_children(node).find(|c| tag(c) == Some(want))
}

fn find(node: &Handle, want: &str) -> Option<Handle> {
    for child in node.children.borrow().iter() {
        if tag(child) == Some(want) {
            return Some(child.clone());
        }
        if let Some(found) = find(child, want) {
            return Some(found);
        }
    }
    None
}

fn text_of(node: &Handle) -> String {
    let mut out = String::new();
    fn collect(node: &Handle, out: &mut String) {
        for child in node.children.borrow().iter() {
            match &child.data {
                NodeData::Text { contents } => out.push_str(&contents.borrow()),
                _ => collect(child, out),
            }
        }
    }
    collect(node, &mut out);
    out
}

fn is_blank(node: &Handle) -> bool {
    match &node.data {
        NodeData::Text { contents } => contents.borrow().chars().all(is_space),
        NodeData::Element { .. } => false,
        _ => true,
    }
}

/// HTML's whitespace (not U+00A0).
fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}')
}

fn collapse(text: &str) -> String {
    text.split(is_space).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ")
}

/// `decodeURIComponent`, without its throwing on bad input.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(byte) = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// JavaScript's `s.slice(0, n)`: the first `n` UTF-16 units.
fn js_slice(text: &str, n: usize) -> &str {
    let mut units = 0;
    for (i, c) in text.char_indices() {
        units += c.len_utf16();
        if units > n {
            return &text[..i];
        }
    }
    text
}

// ---------- the text's own syntax: `\$`, wiki links, math ----------

enum WikiPart<'a> {
    Text(&'a str),
    Link { target: String, shown: String },
}

/// Splits `[[target]]`, `[[target|shown]]` out of text, as the runtime's
/// `WIKI` pattern matches them. Embeds (`![[…]]`) stay text.
fn wiki_split(text: &str) -> Vec<WikiPart<'_>> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let (mut last, mut i) = (0, 0);
    // `[^\[\]|]+` from `at`: where it ends.
    let run = |at: usize, stop: &[u8]| at + bytes[at..].iter().take_while(|b| !stop.contains(b)).count();
    while i < bytes.len() {
        let bang = bytes[i] == b'!';
        let open = i + bang as usize;
        if !bytes[open..].starts_with(b"[[") {
            i += 1;
            continue;
        }
        let target_end = run(open + 2, b"[]|");
        let mut matched = None;
        if target_end > open + 2 {
            if bytes[target_end..].starts_with(b"]]") {
                matched = Some((target_end + 2, None));
            } else if bytes.get(target_end) == Some(&b'|') {
                let shown_end = run(target_end + 1, b"[]");
                if shown_end > target_end + 1 && bytes[shown_end..].starts_with(b"]]") {
                    matched = Some((shown_end + 2, Some(&text[target_end + 1..shown_end])));
                }
            }
        }
        let Some((end, shown)) = matched else {
            i += 1;
            continue;
        };
        if !bang {
            let target = &text[open + 2..target_end];
            if i > last {
                out.push(WikiPart::Text(&text[last..i]));
            }
            let shown = match shown {
                Some(s) => s.to_string(),
                None => target.replacen("#^", " > ", 1).replacen('#', " > ", 1),
            };
            out.push(WikiPart::Link { target: target.trim().to_string(), shown: shown.trim().to_string() });
            last = end;
        }
        i = end;
    }
    if last < text.len() {
        out.push(WikiPart::Text(&text[last..]));
    }
    out
}

enum MathPart<'a> {
    Text(&'a str),
    Math { tex: &'a str, display: bool },
}

/// KaTeX auto-render's `splitAtDelimiters` with the runtime's delimiters
/// (`$$…$$` display, `$…$` inline): braces nest, a backslash skips the next
/// character, and an unclosed delimiter leaves the rest as text.
fn math_split(text: &str) -> Vec<MathPart<'_>> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(found) = text[at..].find('$') {
        let start = at + found;
        let display = bytes[start..].starts_with(b"$$");
        let delim: &[u8] = if display { b"$$" } else { b"$" };
        let mut i = start + delim.len();
        let mut braces = 0i32;
        let mut end = None;
        while i < bytes.len() {
            if braces <= 0 && bytes[i..].starts_with(delim) {
                end = Some(i);
                break;
            }
            match bytes[i] {
                b'\\' => i += 1,
                b'{' => braces += 1,
                b'}' => braces -= 1,
                _ => {}
            }
            i += 1;
        }
        let Some(end) = end else { break };
        if start > at {
            out.push(MathPart::Text(&text[at..start]));
        }
        out.push(MathPart::Math { tex: &text[start + delim.len()..end], display });
        at = end + delim.len();
    }
    if at < text.len() {
        out.push(MathPart::Text(&text[at..]));
    }
    out
}

/// Text with wiki links shown as their text and `\$` as `$`, as `textContent`
/// reads once the runtime has made them (for labels).
fn shown_text(node: &Handle, plain: bool, out: &mut String) {
    for child in node.children.borrow().iter() {
        match &child.data {
            NodeData::Text { contents } => {
                for (i, seg) in contents.borrow().split("\\$").enumerate() {
                    if i > 0 {
                        out.push('$');
                    }
                    if plain {
                        out.push_str(seg);
                        continue;
                    }
                    for part in wiki_split(seg) {
                        match part {
                            WikiPart::Text(t) => out.push_str(t),
                            WikiPart::Link { shown, .. } => out.push_str(&shown),
                        }
                    }
                }
            }
            NodeData::Element { .. } => {
                let no_wiki = matches!(tag(child), Some("pre" | "code" | "script" | "svg" | "a" | "button"));
                shown_text(child, plain || no_wiki, out);
            }
            _ => {}
        }
    }
}

// ---------- building ----------

/// What a node's content becomes before it's grouped into blocks.
enum Piece {
    Inline(Inline),
    Block(Block),
}

#[derive(Clone, Copy, Default)]
struct Mode {
    /// In `code` or `pre`: no math, no wiki links.
    code: bool,
    /// In `pre`: whitespace kept, `code` just a wrapper.
    pre: bool,
    /// In a link: no wiki links.
    link: bool,
}

#[derive(Default)]
struct Parser {
    labels: BTreeMap<String, String>,
    /// Every element id on the page (download and copy links need their target).
    ids: HashSet<String>,
    /// A numbered section's node → its number.
    sections: HashMap<usize, usize>,
    /// A figure's node → (index, number).
    figures: HashMap<usize, (usize, Option<usize>)>,
    /// A figure's index → its first program, in `Doc::figures`.
    programs: HashMap<usize, usize>,
}

#[derive(Default)]
struct Figures {
    count: usize,
    numbered: usize,
}

const SKIPPED: &[&str] = &[
    "script", "style", "template", "svg", "noscript", "iframe", "object", "embed", "video", "audio", "canvas", "head", "title", "meta",
    "link", "button", "input", "select", "textarea",
];

/// Elements that make blocks (anything else is inline or a wrapper).
fn is_block(tag: &str) -> bool {
    matches!(
        tag,
        "section" | "header" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "ul" | "ol" | "li" | "aside" | "div" | "figure" | "figcaption" | "table" | "pre" | "details" | "summary" | "hr" | "img" | "quiz-link" | "stop-watch"
            // Outside the format, but blocks in HTML: their content is kept as blocks.
            | "blockquote" | "main" | "article" | "nav" | "footer" | "dl" | "dt" | "dd" | "form" | "fieldset" | "address" | "center" | "body" | "html"
    )
}

/// Groups pieces into blocks: each run of inlines a paragraph of `kind`
/// (none if it's only whitespace).
fn flush(pieces: Vec<Piece>, kind: ParagraphKind) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut run = Vec::new();
    let end_run = |run: &mut Inlines, blocks: &mut Vec<Block>| {
        let mut inlines = std::mem::take(run);
        normalize(&mut inlines);
        if !inlines.is_empty() {
            blocks.push(Block::Paragraph { kind, inlines });
        }
    };
    for piece in pieces {
        match piece {
            Piece::Inline(inline) => run.push(inline),
            Piece::Block(block) => {
                end_run(&mut run, &mut blocks);
                blocks.push(block);
            }
        }
    }
    end_run(&mut run, &mut blocks);
    blocks
}

/// Pieces as one inline run: blocks inside inline content keep their text,
/// on lines of their own.
fn flatten(pieces: Vec<Piece>) -> Inlines {
    let mut out = Vec::new();
    let mut after_block = false;
    for piece in pieces {
        match piece {
            Piece::Inline(inline) => {
                let blank = matches!(&inline, Inline::Text(t) if t.chars().all(is_space));
                if after_block && !blank {
                    out.push(Inline::Break);
                    after_block = false;
                }
                out.push(inline);
            }
            Piece::Block(block) => {
                let inlines = block_inlines(&block);
                if inlines.is_empty() {
                    continue;
                }
                if !out.is_empty() {
                    out.push(Inline::Break);
                }
                out.extend(inlines);
                after_block = true;
            }
        }
    }
    out
}

/// A block's text as inlines, for a place that holds only inlines.
fn block_inlines(block: &Block) -> Inlines {
    fn join(parts: impl IntoIterator<Item = Inlines>) -> Inlines {
        let mut out = Vec::new();
        for part in parts.into_iter().filter(|p| !p.is_empty()) {
            if !out.is_empty() {
                out.push(Inline::Break);
            }
            out.extend(part);
        }
        out
    }
    let blocks = |blocks: &[Block]| join(blocks.iter().map(block_inlines));
    let table = |t: &Table| join(t.rows.iter().map(|r| join(r.cells.iter().map(|c| c.inlines.clone()))));
    let code = |c: &Code| vec![Inline::Code(join(c.lines.iter().cloned()))];
    match block {
        Block::Paragraph { inlines, .. } | Block::Heading { inlines, .. } | Block::QuizLink { inlines, .. } => inlines.clone(),
        Block::DisplayMath(tex) => vec![Inline::Math(tex.clone())],
        Block::Section { title, blocks: b, .. } => join([title.clone(), blocks(b)]),
        Block::Aside { title, blocks: b, .. } => join([title.clone().unwrap_or_default(), blocks(b)]),
        Block::Details { summary, blocks: b, .. } => join([summary.clone(), blocks(b)]),
        Block::Card { blocks: b, .. } => blocks(b),
        Block::List { items, .. } | Block::Columns { columns: items, .. } | Block::Grid { cells: items, .. } => {
            join(items.iter().map(|i| blocks(i)))
        }
        Block::Checklist { items, .. } => join(items.iter().map(|(i, _)| blocks(i))),
        Block::Table(t) => table(t),
        Block::Code(c) => code(c),
        Block::Image(image) => vec![Inline::Text(image.alt.clone())],
        Block::Figure(fig) => {
            let content = match &fig.content {
                FigureContent::Table(t) => table(t),
                FigureContent::Code(c) => code(c),
                FigureContent::Image(image) => vec![Inline::Text(image.alt.clone())],
                FigureContent::Blocks(b) => blocks(b),
                FigureContent::Program(_) => Vec::new(),
            };
            join([content, fig.caption.clone().unwrap_or_default()])
        }
        Block::Rule | Block::StopWatch { .. } | Block::Diagram { .. } => Vec::new(),
    }
}

/// Whitespace as a browser lays out `white-space: normal` text: adjacent
/// text merged, runs of whitespace one space, none at the run's start or
/// end or around a line break; then empty text and wrappers dropped.
fn normalize(inlines: &mut Inlines) {
    merge_texts(inlines);
    let mut space = true;
    collapse_spaces(inlines, &mut space);
    let mut trim = true;
    trim_ends(inlines, &mut trim);
    prune(inlines);
}

fn merge_texts(inlines: &mut Inlines) {
    let mut out: Inlines = Vec::with_capacity(inlines.len());
    for mut inline in inlines.drain(..) {
        if let Some(children) = inline.children_mut() {
            merge_texts(children);
        }
        match (out.last_mut(), inline) {
            (Some(Inline::Text(last)), Inline::Text(t)) => last.push_str(&t),
            (_, inline) => out.push(inline),
        }
    }
    *inlines = out;
}

fn collapse_spaces(inlines: &mut Inlines, space: &mut bool) {
    for inline in inlines.iter_mut() {
        match inline {
            Inline::Text(t) => {
                let mut out = String::with_capacity(t.len());
                for c in t.chars() {
                    if is_space(c) {
                        if !*space {
                            out.push(' ');
                            *space = true;
                        }
                    } else {
                        out.push(c);
                        *space = false;
                    }
                }
                *t = out;
            }
            Inline::Break => *space = true,
            Inline::Math(_) => *space = false,
            other => collapse_spaces(other.children_mut().expect("a wrapper"), space),
        }
    }
}

fn trim_ends(inlines: &mut Inlines, trim: &mut bool) {
    for inline in inlines.iter_mut().rev() {
        match inline {
            Inline::Text(t) => {
                if *trim {
                    t.truncate(t.trim_end_matches(' ').len());
                }
                if !t.is_empty() {
                    *trim = false;
                }
            }
            Inline::Break => *trim = true,
            Inline::Math(_) => *trim = false,
            other => trim_ends(other.children_mut().expect("a wrapper"), trim),
        }
    }
}

fn prune(inlines: &mut Inlines) {
    inlines.retain_mut(|inline| match inline {
        Inline::Text(t) => !t.is_empty(),
        Inline::Math(_) | Inline::Break => true,
        Inline::Link { inlines, .. } => {
            prune(inlines);
            true
        }
        other => {
            let children = other.children_mut().expect("a wrapper");
            prune(children);
            !children.is_empty()
        }
    });
}

/// A code listing's inlines split at its newlines (and `br`s), each line
/// keeping the wrappers it's inside.
fn split_lines(inlines: Inlines) -> Vec<Inlines> {
    let mut lines: Vec<Inlines> = vec![Vec::new()];
    for inline in inlines {
        match inline {
            Inline::Text(t) => {
                for (i, part) in t.split('\n').enumerate() {
                    if i > 0 {
                        lines.push(Vec::new());
                    }
                    if !part.is_empty() {
                        lines.last_mut().unwrap().push(Inline::Text(part.to_string()));
                    }
                }
            }
            Inline::Break => lines.push(Vec::new()),
            mut wrapper @ (Inline::Bold(_)
            | Inline::Italic(_)
            | Inline::Code(_)
            | Inline::Colour(..)
            | Inline::Sub(_)
            | Inline::Sup(_)
            | Inline::Kbd(_)
            | Inline::Strike(_)
            | Inline::Underline(_)
            | Inline::Link { .. }
            | Inline::Term { .. }) => {
                let children = std::mem::take(wrapper.children_mut().unwrap());
                for (i, segment) in split_lines(children).into_iter().enumerate() {
                    if i > 0 {
                        lines.push(Vec::new());
                    }
                    if !segment.is_empty() {
                        let mut part = wrapper.clone();
                        *part.children_mut().unwrap() = segment;
                        lines.last_mut().unwrap().push(part);
                    }
                }
            }
            other => lines.last_mut().unwrap().push(other),
        }
    }
    lines
}

impl Parser {
    /// Figures numbered and indexed in document order, their programs
    /// found, the page's scripts and every id collected.
    fn figures_and_scripts(
        &mut self,
        node: &Handle,
        figure: Option<(usize, Option<usize>, Option<String>)>,
        count: &mut Figures,
        doc: &mut Doc,
        page: &mut Vec<String>,
    ) {
        for child in node.children.borrow().iter() {
            let Some(t) = tag(child) else { continue };
            if let Some(id) = id(child) {
                self.ids.insert(id);
            }
            match t {
                "figure" => {
                    let index = count.count;
                    count.count += 1;
                    let number = first_child(child, "figcaption").map(|_| {
                        count.numbered += 1;
                        count.numbered
                    });
                    self.figures.insert(key(child), (index, number));
                    if let (Some(n), Some(id)) = (number, id(child)) {
                        self.labels.insert(id, format!("Figure {n}"));
                    }
                    self.figures_and_scripts(child, Some((index, number, id(child))), count, doc, page);
                }
                "script" => {
                    if let Some(src) = attr(child, "src") {
                        if src.trim().rsplit('/').next() == Some(super::COMPONENTS_FILE) {
                            doc.uses_components = true;
                        }
                        continue;
                    }
                    let script = text_of(child);
                    if script.trim().is_empty() {
                        continue;
                    }
                    match &figure {
                        Some((index, number, id)) => {
                            self.programs.entry(*index).or_insert(doc.figures.len());
                            doc.figures.push(FigureScript { figure: *index, id: id.clone(), number: *number, script });
                        }
                        None => page.push(script),
                    }
                }
                _ => self.figures_and_scripts(child, figure.clone(), count, doc, page),
            }
        }
    }

    /// `h3[id]`, `aside[id]`, `details[id]`: their `h4`'s or `summary`'s text, or their own.
    fn element_labels(&mut self, node: &Handle) {
        for child in element_children(node) {
            if matches!(tag(&child), Some("h3" | "aside" | "details"))
                && let Some(id) = id(&child)
            {
                let source = find_any(&child, &["h4", "summary"]).unwrap_or_else(|| child.clone());
                let mut text = String::new();
                shown_text(&source, matches!(tag(&source), Some("pre" | "code" | "script" | "svg" | "a" | "button")), &mut text);
                let label = js_slice(text.trim(), 60).to_string();
                if label.is_empty() {
                    self.labels.remove(&id);
                } else {
                    self.labels.insert(id, label);
                }
            }
            self.element_labels(&child);
        }
    }

    /// The header: its kicker, title and byline; anything else, as blocks.
    fn header(&self, node: &Handle, doc: &mut Doc) -> Vec<Block> {
        let mut extras = Vec::new();
        for child in node.children.borrow().iter() {
            match tag(child) {
                Some("p") if has_class(child, "kicker") && doc.kicker.is_none() => {
                    doc.kicker = Some(self.inline_content(child, Mode::default()))
                }
                Some("p") if has_class(child, "byline") && doc.byline.is_none() => {
                    doc.byline = Some(self.inline_content(child, Mode::default()))
                }
                Some("h1") if doc.heading.is_none() => doc.heading = Some(self.inline_content(child, Mode::default())),
                _ => self.piece(child, Mode::default(), &mut extras),
            }
        }
        flush(extras, ParagraphKind::Plain)
    }

    fn pieces(&self, node: &Handle, mode: Mode, skip: &dyn Fn(&Handle) -> bool) -> Vec<Piece> {
        let mut out = Vec::new();
        for child in node.children.borrow().iter() {
            if !skip(child) {
                self.piece(child, mode, &mut out);
            }
        }
        out
    }

    fn blocks_of(&self, node: &Handle, kind: ParagraphKind, mode: Mode, skip: &dyn Fn(&Handle) -> bool) -> Vec<Block> {
        flush(self.pieces(node, mode, skip), kind)
    }

    /// A node's content as inlines (blocks in it flattened), unnormalized.
    fn inlines(&self, node: &Handle, mode: Mode) -> Inlines {
        flatten(self.pieces(node, mode, &|_| false))
    }

    /// A node's content as one normalized inline run.
    fn inline_content(&self, node: &Handle, mode: Mode) -> Inlines {
        let mut inlines = self.inlines(node, mode);
        normalize(&mut inlines);
        inlines
    }

    fn piece(&self, node: &Handle, mode: Mode, out: &mut Vec<Piece>) {
        match &node.data {
            NodeData::Text { contents } => self.text(&contents.borrow(), mode, out),
            NodeData::Element { .. } => {
                let t = tag(node).unwrap_or_default();
                if SKIPPED.contains(&t) {
                } else if is_block(t) {
                    out.extend(self.block(node, t, mode).into_iter().map(Piece::Block));
                } else {
                    self.inline(node, t, mode, out);
                }
            }
            _ => {}
        }
    }

    fn text(&self, text: &str, mode: Mode, out: &mut Vec<Piece>) {
        for (i, segment) in text.split("\\$").enumerate() {
            if i > 0 {
                out.push(Piece::Inline(Inline::Text("$".into())));
            }
            if mode.code {
                out.push(Piece::Inline(Inline::Text(segment.to_string())));
                continue;
            }
            let parts = if mode.link { vec![WikiPart::Text(segment)] } else { wiki_split(segment) };
            for part in parts {
                match part {
                    WikiPart::Text(t) => {
                        for m in math_split(t) {
                            out.push(match m {
                                MathPart::Text(t) => Piece::Inline(Inline::Text(t.to_string())),
                                MathPart::Math { tex, display: true } => Piece::Block(Block::DisplayMath(tex.to_string())),
                                MathPart::Math { tex, display: false } => Piece::Inline(Inline::Math(tex.to_string())),
                            });
                        }
                    }
                    WikiPart::Link { target, shown } => out.push(Piece::Inline(Inline::Link {
                        href: target.clone(),
                        kind: LinkKind::Wiki { target },
                        inlines: vec![Inline::Text(shown)],
                    })),
                }
            }
        }
    }

    fn inline(&self, node: &Handle, t: &str, mode: Mode, out: &mut Vec<Piece>) {
        let wrap = |make: fn(Inlines) -> Inline, mode: Mode| {
            let inline = make(self.inlines(node, mode));
            match colour_of(node) {
                Some(colour) => Inline::Colour(colour, vec![inline]),
                None => inline,
            }
        };
        let inline = match t {
            "b" | "strong" => wrap(Inline::Bold, mode),
            "i" | "em" => wrap(Inline::Italic, mode),
            "code" if !mode.pre => wrap(Inline::Code, Mode { code: true, ..mode }),
            "sub" => Inline::Sub(self.inlines(node, mode)),
            "sup" => Inline::Sup(self.inlines(node, mode)),
            "kbd" => Inline::Kbd(self.inlines(node, mode)),
            "s" | "strike" | "del" => Inline::Strike(self.inlines(node, mode)),
            "u" => Inline::Underline(self.inlines(node, mode)),
            "br" => Inline::Break,
            "a" => return self.link(node, mode, out),
            "term-link" => {
                let term = attr(node, "term").filter(|t| !t.is_empty()).unwrap_or_else(|| collapse(&text_of(node)));
                Inline::Term { term, inlines: self.inlines(node, mode) }
            }
            // `span`, `code` in a `pre`, and anything else: a wrapper, coloured or not.
            _ => match colour_of(node).filter(|_| matches!(t, "span" | "code")) {
                Some(colour) => Inline::Colour(colour, self.inlines(node, mode)),
                None => {
                    for child in node.children.borrow().iter() {
                        self.piece(child, mode, out);
                    }
                    return;
                }
            },
        };
        out.push(Piece::Inline(inline));
    }

    fn link(&self, node: &Handle, mode: Mode, out: &mut Vec<Piece>) {
        let Some(href) = attr(node, "href") else {
            for child in node.children.borrow().iter() {
                self.piece(child, mode, out);
            }
            return;
        };
        let empty = text_of(node).trim().is_empty();
        let target_id = decode(href.char_indices().nth(1).map_or("", |(i, _)| &href[i..]));
        let fill = |text: String| (empty && self.ids.contains(&target_id)).then(|| vec![Inline::Text(text)]);
        let (kind, filled) = if let Some(file) = attr(node, "download") {
            let file = if file.is_empty() { "file.txt".to_string() } else { file };
            let filled = fill(format!("Download {file}"));
            (LinkKind::Download { file, target_id }, filled)
        } else if attr(node, "data-copy").is_some() {
            let filled = fill("Copy".into());
            (LinkKind::Copy { target_id }, filled)
        } else if let Some(id) = href.strip_prefix('#') {
            let id = decode(id);
            let filled = empty.then(|| match self.labels.get(&id) {
                Some(label) => {
                    let mut pieces = Vec::new();
                    self.text(label, Mode { link: true, ..mode }, &mut pieces);
                    flatten(pieces)
                }
                None => vec![Inline::Text(format!("#{id}"))],
            });
            (LinkKind::Ref { id }, filled)
        } else if has_scheme(&href) {
            (LinkKind::Web, None)
        } else {
            (LinkKind::Vault, None)
        };
        let inlines = filled.unwrap_or_else(|| self.inlines(node, Mode { link: true, ..mode }));
        out.push(Piece::Inline(Inline::Link { href, kind, inlines }));
    }

    fn block(&self, node: &Handle, t: &str, mode: Mode) -> Vec<Block> {
        let none = &|_: &Handle| false;
        let block = match t {
            "section" => {
                let h2 = first_child(node, "h2");
                let title = h2.as_ref().map(|h| self.inline_content(h, mode)).unwrap_or_default();
                let skip = |c: &Handle| h2.as_ref().is_some_and(|h| Rc::ptr_eq(h, c));
                Block::Section {
                    id: id(node),
                    number: self.sections.get(&key(node)).copied(),
                    title,
                    blocks: self.blocks_of(node, ParagraphKind::Plain, mode, &skip),
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level = t[1..].parse::<u8>().unwrap_or(4).min(4);
                Block::Heading { level, id: id(node), inlines: self.inline_content(node, mode) }
            }
            "p" => {
                let kind = classes(node)
                    .iter()
                    .find_map(|c| match c.as_str() {
                        "note" => Some(ParagraphKind::Note),
                        "legend" => Some(ParagraphKind::Legend),
                        "kicker" => Some(ParagraphKind::Kicker),
                        "byline" => Some(ParagraphKind::Byline),
                        _ => None,
                    })
                    .unwrap_or(ParagraphKind::Plain);
                return self.blocks_of(node, kind, mode, none);
            }
            "ul" if has_class(node, "checklist") => {
                let items = element_children(node)
                    .filter(|c| tag(c) == Some("li"))
                    .map(|li| {
                        (
                            self.blocks_of(&li, ParagraphKind::Plain, mode, none),
                            attr(&li, "data-minutes").and_then(|m| m.trim().parse().ok()),
                        )
                    })
                    .collect();
                Block::Checklist { id: id(node), items }
            }
            "ul" | "ol" => {
                let mut items = Vec::new();
                for child in node.children.borrow().iter().filter(|c| !is_blank(c)) {
                    let item = if tag(child) == Some("li") {
                        self.blocks_of(child, ParagraphKind::Plain, mode, none)
                    } else {
                        let mut pieces = Vec::new();
                        self.piece(child, mode, &mut pieces);
                        flush(pieces, ParagraphKind::Plain)
                    };
                    if tag(child) == Some("li") || !item.is_empty() {
                        items.push(item);
                    }
                }
                Block::List { ordered: t == "ol", items }
            }
            "aside" => {
                let kind = classes(node)
                    .iter()
                    .find_map(|c| match c.as_str() {
                        "definition" => Some(AsideKind::Definition),
                        "remark" => Some(AsideKind::Remark),
                        "checkpoint" => Some(AsideKind::Checkpoint),
                        _ => None,
                    })
                    .unwrap_or(AsideKind::Remark);
                let h4 = first_child(node, "h4");
                let title = h4.as_ref().map(|h| self.inline_content(h, mode));
                let skip = |c: &Handle| h4.as_ref().is_some_and(|h| Rc::ptr_eq(h, c));
                Block::Aside { kind, id: id(node), title, blocks: self.blocks_of(node, ParagraphKind::Plain, mode, &skip) }
            }
            "div" if has_class(node, "columns") => {
                let mut columns = Vec::new();
                for child in node.children.borrow().iter().filter(|c| !is_blank(c)) {
                    let mut pieces = Vec::new();
                    self.piece(child, mode, &mut pieces);
                    let column = flush(pieces, ParagraphKind::Plain);
                    if !column.is_empty() || matches!(child.data, NodeData::Element { .. }) {
                        columns.push(column);
                    }
                }
                let widths = attr(node, "data-widths")
                    .map(|w| w.split_whitespace().map(|w| w.parse::<f32>().ok().filter(|w| *w > 0.0).unwrap_or(1.0)).collect::<Vec<_>>())
                    .filter(|w| !w.is_empty())
                    .unwrap_or_else(|| vec![1.0; columns.len()]);
                Block::Columns { id: id(node), widths, columns }
            }
            "div" if has_class(node, "grid") => {
                let mut cells = Vec::new();
                for child in node.children.borrow().iter().filter(|c| !is_blank(c)) {
                    let mut pieces = Vec::new();
                    self.piece(child, mode, &mut pieces);
                    let cell = flush(pieces, ParagraphKind::Plain);
                    if !cell.is_empty() || matches!(child.data, NodeData::Element { .. }) {
                        cells.push(cell);
                    }
                }
                // As many to a row as it asks for; else two or three, by how many there are.
                let columns = attr(node, "data-columns")
                    .and_then(|c| c.trim().parse::<usize>().ok())
                    .filter(|c| *c > 0)
                    .unwrap_or(if cells.len() == 2 || cells.len() == 4 { 2 } else { 3 })
                    .min(12);
                let gap = match attr(node, "data-gap").as_deref().map(str::trim) {
                    Some("tight") => GridGap::Tight,
                    Some("loose") => GridGap::Loose,
                    _ => GridGap::Normal,
                };
                Block::Grid { id: id(node), columns, gap, cells }
            }
            "div" if has_class(node, "card") => {
                Block::Card { id: id(node), blocks: self.blocks_of(node, ParagraphKind::Plain, mode, none) }
            }
            "figure" => Block::Figure(self.figure(node, mode)),
            "table" => Block::Table(self.table(node, mode)),
            "pre" if has_class(node, "mermaid") => Block::Diagram { id: id(node), source: text_of(node).trim().to_owned() },
            "pre" => Block::Code(self.code(node)),
            "details" => {
                let summary = first_child(node, "summary");
                let text = summary
                    .as_ref()
                    .map(|s| self.inline_content(s, mode))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| vec![Inline::Text("Details".into())]);
                let skip = |c: &Handle| summary.as_ref().is_some_and(|s| Rc::ptr_eq(s, c));
                Block::Details {
                    id: id(node),
                    open: attr(node, "open").is_some(),
                    summary: text,
                    blocks: self.blocks_of(node, ParagraphKind::Plain, mode, &skip),
                }
            }
            "hr" => Block::Rule,
            "img" => Block::Image(image(node)),
            "quiz-link" => {
                let mut inlines = self.inline_content(node, mode);
                if inlines.is_empty() {
                    inlines = vec![Inline::Text("Take the quiz on this skill".into())];
                }
                Block::QuizLink { skill: attr(node, "skill").filter(|s| !s.is_empty()), inlines }
            }
            "stop-watch" => Block::StopWatch {
                id: id(node),
                laps: attr(node, "laps")
                    .unwrap_or_default()
                    .split(';')
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(str::to_string)
                    .collect(),
            },
            // A wrapper (a plain `div`, a `header` inside the page, `li` outside a list, …): its content.
            _ => return self.blocks_of(node, ParagraphKind::Plain, mode, none),
        };
        vec![block]
    }

    fn figure(&self, node: &Handle, mode: Mode) -> Figure {
        let (index, number) = self.figures.get(&key(node)).copied().unwrap_or_default();
        let caption = first_child(node, "figcaption").map(|c| self.inline_content(&c, mode));
        let is_part = |c: &Handle| !is_blank(c) && !matches!(tag(c), Some("figcaption" | "script"));
        let parts: Vec<Handle> = node.children.borrow().iter().filter(|c| is_part(c)).cloned().collect();
        let content = if let Some(&program) = self.programs.get(&index) {
            FigureContent::Program(program)
        } else {
            match (parts.as_slice(), parts.first().and_then(tag)) {
                ([only], Some("table")) => FigureContent::Table(self.table(only, mode)),
                ([only], Some("pre")) if has_class(only, "mermaid") => {
                    FigureContent::Blocks(vec![Block::Diagram { id: id(only), source: text_of(only).trim().to_owned() }])
                }
                ([only], Some("pre")) => FigureContent::Code(self.code(only)),
                ([only], Some("img")) => FigureContent::Image(image(only)),
                _ => FigureContent::Blocks(
                    self.blocks_of(node, ParagraphKind::Plain, mode, &|c| matches!(tag(c), Some("figcaption" | "script"))),
                ),
            }
        };
        Figure { id: id(node), index, number, small: has_class(node, "small"), wide: has_class(node, "wide"), content, caption }
    }

    fn table(&self, node: &Handle, mode: Mode) -> Table {
        let mut rows = Vec::new();
        let mut add_rows = |parent: &Handle, head: bool| {
            for tr in element_children(parent).filter(|c| tag(c) == Some("tr")) {
                let cells = element_children(&tr)
                    .filter(|c| matches!(tag(c), Some("th" | "td")))
                    .map(|cell| {
                        let span = |name: &str| attr(&cell, name).and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(1).max(1);
                        Cell {
                            header: tag(&cell) == Some("th"),
                            colspan: span("colspan"),
                            rowspan: span("rowspan"),
                            colour: colour_of(&cell),
                            inlines: self.inline_content(&cell, mode),
                        }
                    })
                    .collect();
                rows.push(Row { head, current: has_class(&tr, "current"), cells });
            }
        };
        add_rows(node, false);
        for part in element_children(node) {
            match tag(&part) {
                Some("thead") => add_rows(&part, true),
                Some("tbody" | "tfoot") => add_rows(&part, false),
                _ => {}
            }
        }
        Table { id: id(node), numbers: has_class(node, "numbers"), rows }
    }

    fn code(&self, pre: &Handle) -> Code {
        let language =
            find(pre, "code").and_then(|code| classes(&code).iter().find_map(|c| c.strip_prefix("language-").map(str::to_string)));
        let mut inlines = self.inlines(pre, Mode { code: true, pre: true, link: false });
        merge_texts(&mut inlines);
        let mut lines = split_lines(inlines);
        // A newline before `</pre>` ends the last line; it doesn't start another.
        if lines.len() > 1 && lines.last().is_some_and(Vec::is_empty) {
            lines.pop();
        }
        Code { id: id(pre), language, output: has_class(pre, "output"), lines }
    }
}

fn image(node: &Handle) -> Image {
    Image {
        src: attr(node, "src").unwrap_or_default(),
        alt: attr(node, "alt").unwrap_or_default(),
        width: attr(node, "width").and_then(|w| w.trim().trim_end_matches("px").parse().ok()),
    }
}

/// The first descendant, in document order, with one of these tags.
fn find_any(node: &Handle, tags: &[&str]) -> Option<Handle> {
    for child in node.children.borrow().iter() {
        if tag(child).is_some_and(|t| tags.contains(&t)) {
            return Some(child.clone());
        }
        if let Some(found) = find_any(child, tags) {
            return Some(found);
        }
    }
    None
}

/// `https:…`, `obsidian:…`, `//host`: a web address, not a vault path.
fn has_scheme(href: &str) -> bool {
    if href.starts_with("//") {
        return true;
    }
    let Some(colon) = href.find(':') else { return false };
    let scheme = &href[..colon];
    scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        && scheme.len() > 1
}

#[cfg(test)]
mod tests;
