//! Block parsing. Ports `Line`, `CompositeBlock`, `BlockContext`,
//! `DefaultSkipMarkup`, `DefaultBlockParsers`, `LinkReferenceParser`,
//! `SetextHeadingParser`, `DefaultLeafBlocks` and `DefaultEndLeaf` from
//! `@lezer/markdown/src/markdown.ts`, the GFM `Table` and `TaskList` block
//! extensions from `src/extension.ts`, and the editor's `MathBlock` parser
//! from `src/math/syntax.ts`. Input gaps (multiple ranges) are not ported.
//! Incremental parsing is our own rather than Lezer's fragment reuse: see
//! [`SyncPoint`] and `crate::parse_incremental`.
//!
//! The configuration is fixed. Block parsers run in this order (the
//! `before`/`after` placements resolved): IndentedCode, MathBlock (before
//! FencedCode), FencedCode, Blockquote, HorizontalRule, BulletList,
//! OrderedList, ATXHeading, HTMLBlock. Leaf parsers (LinkReference, Table
//! (before SetextHeading), SetextHeading, TaskList (after SetextHeading))
//! observe paragraph-like blocks; the end-leaf checks are the defaults then
//! Table's then MathBlock's.
//!
//! Positions are byte offsets. Columns (`countIndent`, `findColumn`) count
//! UTF-16 code units like the JS, though in practice they only ever cross
//! ASCII markup and whitespace.

use crate::chars::{is_continuation, js_trim, js_ws_len_at, skip_js_ws, space};
use crate::element::{Element, elt, elt_with, inject_marks};
use crate::html::{HTML_BLOCK_ENDS, HtmlEnd, html_block_start};
use crate::inline::{Parsed, parse_inline_with, parse_link_label, parse_link_title, parse_url};
use crate::tree::NodeKind;

/// `Line`: the current line during block parsing.
pub(crate) struct Line<'a> {
    /// The line's full text.
    pub text: &'a [u8],
    /// The base indent provided by the composite contexts handled so far.
    pub base_indent: usize,
    /// The position corresponding to the base indent.
    pub base_pos: usize,
    /// The number of contexts handled.
    pub depth: usize,
    /// Markers (such as blockquote `>`) parsed for the contexts.
    pub markers: Vec<Element>,
    /// The position of the next non-whitespace character beyond any markers.
    pub pos: usize,
    /// The column of that character.
    pub indent: usize,
    /// The character at `pos`, or -1 at the end of the line.
    pub next: i32,
}

#[inline]
fn unit_width(b: u8) -> usize {
    if is_continuation(b) {
        0
    } else if b >= 0xf0 {
        2
    } else {
        1
    }
}

impl<'a> Line<'a> {
    fn new() -> Self {
        Line {
            text: b"",
            base_indent: 0,
            base_pos: 0,
            depth: 0,
            markers: Vec::new(),
            pos: 0,
            indent: 0,
            next: -1,
        }
    }

    #[inline]
    fn ch(&self, i: usize) -> i32 {
        self.text.get(i).map_or(-1, |&b| b as i32)
    }

    #[inline]
    fn len(&self) -> usize {
        self.text.len()
    }

    fn forward(&mut self) {
        if self.base_pos > self.pos {
            self.forward_inner();
        }
    }

    fn forward_inner(&mut self) {
        let new_pos = self.skip_space(self.base_pos);
        self.indent = self.count_indent(new_pos, self.pos, self.indent);
        self.pos = new_pos;
        self.next = if new_pos == self.len() {
            -1
        } else {
            self.ch(new_pos)
        };
    }

    /// `skipSpace`: the next non-space position at or after `from`.
    fn skip_space(&self, from: usize) -> usize {
        skip_space(self.text, from)
    }

    fn reset(&mut self, text: &'a [u8]) {
        self.text = text;
        self.base_indent = 0;
        self.base_pos = 0;
        self.pos = 0;
        self.indent = 0;
        self.forward_inner();
        self.depth = 1;
        self.markers.clear();
    }

    fn move_base(&mut self, to: usize) {
        self.base_pos = to;
        self.base_indent = self.count_indent(to, self.pos, self.indent);
    }

    fn move_base_column(&mut self, indent: usize) {
        self.base_indent = indent;
        self.base_pos = self.find_column(indent);
    }

    /// `countIndent`: the column at `to`, starting from `from` at column `indent`.
    fn count_indent(&self, to: usize, from: usize, mut indent: usize) -> usize {
        for i in from..to {
            indent += match self.text.get(i) {
                Some(9) => 4 - indent % 4,
                Some(&b) => unit_width(b),
                None => 1,
            };
        }
        indent
    }

    /// `findColumn`: the position of column `goal`.
    fn find_column(&self, goal: usize) -> usize {
        let mut i = 0;
        let mut indent = 0;
        while i < self.len() && indent < goal {
            indent += if self.text[i] == 9 {
                4 - indent % 4
            } else {
                unit_width(self.text[i])
            };
            i += 1;
        }
        while i < self.len() && is_continuation(self.text[i]) {
            i += 1;
        }
        i
    }

    /// `scrub`: the text with everything before the base position replaced
    /// by spaces, appended to `out`.
    fn scrub_into(&self, out: &mut Vec<u8>) {
        if self.base_indent == 0 {
            out.extend_from_slice(self.text);
        } else {
            let base = self.base_pos.min(self.len());
            out.resize(out.len() + base, b' ');
            out.extend_from_slice(&self.text[base..]);
        }
    }
}

fn skip_space(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && space(s[i] as i32) {
        i += 1;
    }
    i
}

fn skip_space_back(s: &[u8], mut i: usize, to: usize) -> usize {
    while i > to && space(s[i - 1] as i32) {
        i -= 1;
    }
    i
}

/// `CompositeBlock` (blockquotes, lists, list items and the document).
struct CompositeBlock {
    kind: NodeKind,
    /// The indentation for list items, the marker character for lists.
    value: usize,
    from: usize,
    end: usize,
    children: Vec<Element>,
}

impl CompositeBlock {
    /// `toTree`.
    fn into_element(self, end: usize) -> Element {
        let end = self.children.last().map_or(end, |c| end.max(c.to));
        elt_with(self.kind, self.from, end, self.children)
    }
}

/// `LeafBlock`: a paragraph-like block's accumulated content.
pub(crate) struct LeafBlock {
    start: usize,
    content: Vec<u8>,
    marks: Vec<Element>,
}

enum BlockResult {
    /// `false`: the parser doesn't apply.
    No,
    /// `true`: a leaf block was parsed and the line advanced past it.
    Leaf,
    /// `null`: a composite block was opened; continue on this line.
    Composite,
}

#[derive(Clone, Copy)]
enum BlockParser {
    IndentedCode,
    MathBlock,
    FencedCode,
    Blockquote,
    HorizontalRule,
    BulletList,
    OrderedList,
    AtxHeading,
    HtmlBlock,
}

const BLOCK_PARSERS: [BlockParser; 9] = [
    BlockParser::IndentedCode,
    BlockParser::MathBlock,
    BlockParser::FencedCode,
    BlockParser::Blockquote,
    BlockParser::HorizontalRule,
    BlockParser::BulletList,
    BlockParser::OrderedList,
    BlockParser::AtxHeading,
    BlockParser::HtmlBlock,
];

/// A line start where the block parser's whole state is known: only the
/// document is open (no list, quote or leaf in progress) and the line was
/// read afresh, so what follows depends on nothing but the text from `pos`
/// on. Recorded at the start of each `advance` in that state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SyncPoint {
    pub pos: u32,
    /// One past the furthest byte the parser had read when it got here (it
    /// reads ahead: the current line, a table's delimiter row, the line
    /// that ends a paragraph). The state here holds for a new text only if
    /// nothing before `horizon` changed. Never decreases along a parse.
    pub horizon: u32,
    /// How many top-level blocks precede `pos`.
    pub child: u32,
}

/// What [`parse_blocks`] parsed: the top-level blocks from its start, and
/// either the document's end or where it stopped.
pub(crate) struct Blocks {
    pub children: Vec<Element>,
    pub sync: Vec<SyncPoint>,
    /// The `stop` answer that ended the parse early.
    pub stopped: Option<usize>,
    /// Where the last line starts, when the parse reached the end
    /// (`finish`'s `lineStart`).
    pub end: usize,
    /// One past the furthest byte read ([`SyncPoint::horizon`]).
    pub horizon: usize,
}

/// `BlockContext`.
pub(crate) struct BlockContext<'a> {
    doc: &'a [u8],
    /// One past the furthest byte read so far ([`SyncPoint::horizon`]).
    horizon: std::cell::Cell<usize>,
    stack: Vec<CompositeBlock>,
    line: Line<'a>,
    at_end: bool,
    /// The start of the current line.
    line_start: usize,
    /// The end of the current line (`absoluteLineEnd`).
    line_end: usize,
    /// `crate::parse_micromark`'s departures.
    mode: crate::Mode<'a>,
}

/// Parses a document into its `Document` element.
pub(crate) fn parse_document<'a>(text: &'a str, mode: crate::Mode<'a>) -> Element {
    let mut cx = BlockContext::new(text.as_bytes(), 0, 0);
    cx.mode = mode;
    loop {
        if let Some(doc) = cx.advance() {
            return doc;
        }
    }
}

/// Parses the editor's Markdown from the line starting at `start`, where
/// the parser's state is a [`SyncPoint`]'s (`horizon` and `child` its
/// fields): the top-level blocks from there, recording sync points. At each
/// sync point after the first, `stop(pos)` may end the parse (returning
/// what it answered); else it runs to the end of the text.
pub(crate) fn parse_blocks(text: &str, start: usize, horizon: usize, child: u32, stop: &dyn Fn(usize) -> Option<usize>) -> Blocks {
    let mut cx = BlockContext::new(text.as_bytes(), start, horizon);
    let mut sync = Vec::new();
    loop {
        if cx.at_sync_point() {
            let pos = cx.line_start;
            let children = cx.stack[0].children.len() as u32;
            if !sync.is_empty()
                && let Some(answer) = stop(pos)
            {
                let horizon = cx.horizon.get();
                return Blocks { children: std::mem::take(&mut cx.stack[0].children), sync, stopped: Some(answer), end: pos, horizon };
            }
            sync.push(SyncPoint { pos: pos as u32, horizon: cx.horizon.get() as u32, child: child + children });
        }
        if let Some(doc) = cx.advance() {
            return Blocks { children: doc.children, sync, stopped: None, end: cx.line_start, horizon: cx.horizon.get() };
        }
    }
}

impl<'a> BlockContext<'a> {
    /// A context reading `doc` from the line at `start` (a line start where
    /// only the document is open), having read up to `horizon` before.
    fn new(doc: &'a [u8], start: usize, horizon: usize) -> Self {
        let mut cx = BlockContext {
            doc,
            horizon: std::cell::Cell::new(horizon),
            stack: vec![CompositeBlock {
                kind: NodeKind::Document,
                value: 0,
                from: 0,
                end: 0,
                children: Vec::new(),
            }],
            line: Line::new(),
            at_end: false,
            line_start: start,
            line_end: 0,
            mode: crate::Mode::default(),
        };
        cx.read_line();
        cx
    }

    /// Whether the parser is at a [`SyncPoint`]: only the document open and
    /// the current line read with nothing but the document around it.
    fn at_sync_point(&self) -> bool {
        let line = &self.line;
        self.stack.len() == 1
            && line.depth == 1
            && line.markers.is_empty()
            && line.base_indent == 0
            && line.base_pos == 0
    }

    fn top(&self) -> &CompositeBlock {
        self.stack.last().unwrap()
    }

    /// `advance`: parses one block (or finishes the document).
    fn advance(&mut self) -> Option<Element> {
        loop {
            let mut mark_i = 0;
            loop {
                let next_end = (self.line.depth < self.stack.len()).then(|| self.top().end);
                while mark_i < self.line.markers.len()
                    && next_end.is_none_or(|end| self.line.markers[mark_i].from < end)
                {
                    let mark = &self.line.markers[mark_i];
                    let node = elt(mark.kind, mark.from, mark.to);
                    mark_i += 1;
                    self.add_node(node);
                }
                if next_end.is_none() {
                    break;
                }
                self.finish_context();
            }
            if self.line.pos < self.line.len() {
                break;
            }
            // Empty line
            if !self.next_line() {
                return Some(self.finish());
            }
        }

        'start: loop {
            for parser in BLOCK_PARSERS {
                if (self.mode.plain || self.mode.remark) && matches!(parser, BlockParser::MathBlock) {
                    continue;
                }
                match self.run_block_parser(parser) {
                    BlockResult::No => {}
                    BlockResult::Leaf => return None,
                    BlockResult::Composite => {
                        self.line.forward();
                        continue 'start;
                    }
                }
            }
            break;
        }
        if self.line.pos == self.line.len() {
            return if self.next_line() {
                None
            } else {
                Some(self.finish())
            };
        }

        let line = &self.line;
        let mut leaf = LeafBlock {
            start: self.line_start + line.pos,
            content: line.text[line.pos..].to_vec(),
            marks: Vec::new(),
        };
        // DefaultLeafBlocks plus Table and TaskList, in blockNames order.
        let mut parsers = Vec::with_capacity(4);
        if leaf.content[0] == b'[' {
            parsers.push(LeafParser::LinkReference(LinkReferenceParser::new(&leaf)));
        }
        if has_pipe(&leaf.content, 0) && !self.mode.plain {
            parsers.push(LeafParser::Table(TableRows::Unknown));
        }
        parsers.push(LeafParser::SetextHeading);
        if is_task_start(&leaf.content) && self.top().kind == NodeKind::ListItem && !self.mode.plain {
            parsers.push(LeafParser::Task);
        }
        while self.next_line() {
            if self.line.pos == self.line.len() {
                break;
            }
            if self.line.indent < self.line.base_indent + 4 && self.end_leaf(&parsers) {
                break;
            }
            for parser in parsers.iter_mut() {
                if parser.next_line(self, &mut leaf) {
                    return None;
                }
            }
            leaf.content.push(b'\n');
            self.line.scrub_into(&mut leaf.content);
            leaf.marks.extend(self.line.markers.iter().cloned());
        }
        self.finish_leaf(leaf, parsers);
        None
    }

    fn run_block_parser(&mut self, parser: BlockParser) -> BlockResult {
        match parser {
            BlockParser::IndentedCode => self.indented_code(),
            BlockParser::MathBlock => self.math_block(),
            BlockParser::FencedCode => self.fenced_code(),
            BlockParser::Blockquote => self.blockquote(),
            BlockParser::HorizontalRule => self.horizontal_rule(),
            BlockParser::BulletList => self.bullet_list(),
            BlockParser::OrderedList => self.ordered_list(),
            BlockParser::AtxHeading => self.atx_heading(),
            BlockParser::HtmlBlock => self.html_block(),
        }
    }

    /// `nextLine`: moves to the next input line.
    fn next_line(&mut self) -> bool {
        self.line_start += self.line.len();
        if self.line_end >= self.doc.len() {
            self.at_end = true;
            self.read_line();
            false
        } else {
            self.line_start += 1;
            self.read_line();
            true
        }
    }

    /// `scanLine`: the text of the line starting at `start`, and its end.
    /// Every read of the text goes through here, so it keeps the horizon:
    /// the line, and the newline (or the end of the text) after it.
    fn scan_line(&self, start: usize) -> (&'a [u8], usize) {
        if start >= self.doc.len() {
            self.horizon.set(self.horizon.get().max(start + 1));
            return (b"", start);
        }
        let rest = &self.doc[start..];
        let len = memchr_newline(rest);
        self.horizon.set(self.horizon.get().max(start + len + 1));
        (&rest[..len], start + len)
    }

    /// `peekLine`.
    fn peek_line(&self) -> &'a [u8] {
        self.scan_line(self.line_end + 1).0
    }

    /// `readLine`: loads the next line and skips the markup of the
    /// composite blocks that continue on it.
    fn read_line(&mut self) {
        let (text, end) = self.scan_line(self.line_start);
        self.line_end = end;
        self.line.reset(text);
        while self.line.depth < self.stack.len() {
            let depth = self.line.depth;
            let marks = self.line.markers.len();
            if !self.skip_markup(depth) {
                if self.line.markers.len() > marks {
                    self.stack[depth].end = self.line.markers.last().unwrap().to;
                }
                self.line.forward();
                break;
            }
            self.line.forward();
            self.line.depth += 1;
        }
    }

    /// `DefaultSkipMarkup[type]` for the block at stack index `index`.
    fn skip_markup(&mut self, index: usize) -> bool {
        let line_start = self.line_start;
        let block = &self.stack[index];
        match block.kind {
            NodeKind::Blockquote => {
                let line = &mut self.line;
                if line.next != b'>' as i32 {
                    return false;
                }
                line.markers.push(elt(
                    NodeKind::QuoteMark,
                    line_start + line.pos,
                    line_start + line.pos + 1,
                ));
                let size = if space(line.ch(line.pos + 1)) { 2 } else { 1 };
                line.move_base(line.pos + size);
                self.stack[index].end = line_start + line.len();
                true
            }
            NodeKind::ListItem => {
                let value = block.value;
                let line = &mut self.line;
                if line.indent < line.base_indent + value && line.next > -1 {
                    return false;
                }
                line.move_base_column(line.base_indent + value);
                true
            }
            NodeKind::OrderedList | NodeKind::BulletList => self.skip_for_list(index),
            _ => true,
        }
    }

    /// `skipForList`.
    fn skip_for_list(&self, index: usize) -> bool {
        let line = &self.line;
        let block = &self.stack[index];
        if line.pos == line.len()
            || (index != self.stack.len() - 1
                && line.indent >= self.stack[line.depth + 1].value + line.base_indent)
        {
            return true;
        }
        if line.indent >= line.base_indent + 4 {
            return false;
        }
        let size = if block.kind == NodeKind::OrderedList {
            is_ordered_list(line, &self.stack, false)
        } else {
            is_bullet_list(line, &self.stack, false)
        };
        size > 0
            && (block.kind != NodeKind::BulletList
                || is_horizontal_rule(line, self.stack.len(), false) < 0)
            && line.ch(line.pos + size as usize - 1) == block.value as i32
    }

    /// `prevLineEnd`.
    fn prev_line_end(&self) -> usize {
        if self.at_end {
            self.line_start
        } else {
            self.line_start - 1
        }
    }

    /// `startContext`.
    fn start_context(&mut self, kind: NodeKind, start: usize, value: usize) {
        let block = CompositeBlock {
            kind,
            value,
            from: self.line_start + start,
            end: self.line_start + self.line.len(),
            children: Vec::new(),
        };
        self.stack.push(block);
    }

    /// `addNode` / `addElement`.
    fn add_node(&mut self, e: Element) {
        self.stack.last_mut().unwrap().children.push(e);
    }

    /// `addLeafElement`.
    fn add_leaf_element(&mut self, leaf: &LeafBlock, e: Element) {
        let children = inject_marks(e.children, &leaf.marks);
        self.add_node(elt_with(e.kind, e.from, e.to, children));
    }

    /// `finishContext`.
    fn finish_context(&mut self) {
        let block = self.stack.pop().unwrap();
        let end = block.end;
        let e = block.into_element(end);
        self.add_node(e);
    }

    fn finish(&mut self) -> Element {
        while self.stack.len() > 1 {
            self.finish_context();
        }
        let doc = self.stack.pop().unwrap();
        doc.into_element(self.line_start)
    }

    /// `finishLeaf`.
    fn finish_leaf(&mut self, leaf: LeafBlock, mut parsers: Vec<LeafParser>) {
        for parser in parsers.iter_mut() {
            if parser.finish(self, &leaf) {
                return;
            }
        }
        let inline = inject_marks(parse_inline_with(&leaf.content, leaf.start, self.mode), &leaf.marks);
        self.add_node(elt_with(
            NodeKind::Paragraph,
            leaf.start,
            leaf.start + leaf.content.len(),
            inline,
        ));
    }

    /// `DefaultEndLeaf`, then Table's and MathBlock's `endLeaf`.
    fn end_leaf(&self, parsers: &[LeafParser]) -> bool {
        let line = &self.line;
        // micromark (`crate::parse_micromark`): a list or HTML block can't
        // interrupt a paragraph whose containers all continue on this line,
        // whatever list it is in, but starts freely on a lazy line (cmark's
        // `interrupts_paragraph`). Lezer judges both by the paragraph.
        let (stack, breaking): (&[CompositeBlock], bool) =
            if self.mode.defined.is_some() { (&[], line.depth >= self.stack.len()) } else { (&self.stack, true) };
        is_atx_heading(line) >= 0
            || is_fenced_code(line) >= 0
            || is_blockquote(line) >= 0
            || is_bullet_list(line, stack, breaking) >= 0
            || is_ordered_list(line, stack, breaking) >= 0
            || is_horizontal_rule(line, self.stack.len(), true) >= 0
            || is_html_block(line, breaking) >= 0
            || (!self.mode.plain && self.table_end_leaf(parsers))
            || (!self.mode.plain && !self.mode.remark && js_trim(&line.text[line.pos..]) == b"$$")
    }

    /// Table's `endLeaf` (extension.ts).
    fn table_end_leaf(&self, parsers: &[LeafParser]) -> bool {
        let line = &self.line;
        if parsers.iter().any(|p| matches!(p, LeafParser::Table(_)))
            || !has_pipe(line.text, line.base_pos)
        {
            return false;
        }
        let next = self.peek_line();
        delimiter_line(next)
            && parse_row(line.text, line.base_pos, None, 0, self.mode)
                == parse_row(next, line.base_pos, None, 0, self.mode)
    }

    // --- DefaultBlockParsers ---------------------------------------------

    /// `IndentedCode`.
    fn indented_code(&mut self) -> BlockResult {
        let base = self.line.base_indent + 4;
        if self.line.indent < base {
            return BlockResult::No;
        }
        let start = self.line.find_column(base);
        let from = self.line_start + start;
        let mut to = self.line_start + self.line.len();
        let mut marks = Vec::new();
        let mut pending: Vec<Element> = Vec::new();
        add_code_text(&mut marks, from, to);
        while self.next_line() && self.line.depth >= self.stack.len() {
            if self.line.pos == self.line.len() {
                // Empty
                add_code_text(&mut pending, self.line_start - 1, self.line_start);
                pending.extend(self.line.markers.iter().cloned());
            } else if self.line.indent < base {
                break;
            } else {
                for m in pending.drain(..) {
                    if m.kind == NodeKind::CodeText {
                        add_code_text(&mut marks, m.from, m.to);
                    } else {
                        marks.push(m);
                    }
                }
                add_code_text(&mut marks, self.line_start - 1, self.line_start);
                marks.extend(self.line.markers.iter().cloned());
                to = self.line_start + self.line.len();
                let code_start = self.line_start + self.line.find_column(self.line.base_indent + 4);
                if code_start < to {
                    add_code_text(&mut marks, code_start, to);
                }
            }
        }
        if !pending.is_empty() {
            pending.retain(|m| m.kind != NodeKind::CodeText);
            if !pending.is_empty() {
                pending.append(&mut self.line.markers);
                self.line.markers = pending;
            }
        }
        self.add_node(elt_with(NodeKind::CodeBlock, from, to, marks));
        BlockResult::Leaf
    }

    /// `MathBlock` (src/math/syntax.ts).
    fn math_block(&mut self) -> BlockResult {
        if js_trim(&self.line.text[self.line.pos..]) != b"$$" {
            return BlockResult::No;
        }
        let from = self.line_start + self.line.pos;
        let base = self.line.base_indent;
        let mut to = self.line_start + self.line.len();
        while self.next_line() && self.line.base_indent >= base {
            to = self.line_start + self.line.len();
            if js_trim(&self.line.text[self.line.pos..]) == b"$$" {
                self.next_line();
                break;
            }
        }
        self.add_node(elt(NodeKind::MathBlock, from, to));
        BlockResult::Leaf
    }

    /// `FencedCode`.
    fn fenced_code(&mut self) -> BlockResult {
        let fence_end = is_fenced_code(&self.line);
        if fence_end < 0 {
            return BlockResult::No;
        }
        let fence_end = fence_end as usize;
        let line = &self.line;
        let from = self.line_start + line.pos;
        let ch = line.next;
        let len = fence_end - line.pos;
        let info_from = line.skip_space(fence_end);
        let info_to = skip_space_back(line.text, line.len(), info_from);
        let mut marks = vec![elt(NodeKind::CodeMark, from, from + len)];
        if info_from < info_to {
            marks.push(elt(
                NodeKind::CodeInfo,
                self.line_start + info_from,
                self.line_start + info_to,
            ));
        }
        let mut first = true;
        let mut empty = true;
        let mut has_line = false;
        while self.next_line() && self.line.depth >= self.stack.len() {
            let line = &self.line;
            let mut i = line.pos;
            if (line.indent as isize - line.base_indent as isize) < 4 {
                while i < line.len() && line.ch(i) == ch {
                    i += 1;
                }
            }
            if i - line.pos >= len && line.skip_space(i) == line.len() {
                marks.extend(line.markers.iter().cloned());
                if empty && has_line {
                    add_code_text(&mut marks, self.line_start - 1, self.line_start);
                }
                marks.push(elt(
                    NodeKind::CodeMark,
                    self.line_start + line.pos,
                    self.line_start + i,
                ));
                self.next_line();
                break;
            } else {
                has_line = true;
                if !first {
                    add_code_text(&mut marks, self.line_start - 1, self.line_start);
                    empty = false;
                }
                marks.extend(line.markers.iter().cloned());
                let text_start = self.line_start + line.base_pos;
                let text_end = self.line_start + line.len();
                if text_start < text_end {
                    add_code_text(&mut marks, text_start, text_end);
                    empty = false;
                }
            }
            first = false;
        }
        let to = self.prev_line_end();
        self.add_node(elt_with(NodeKind::FencedCode, from, to, marks));
        BlockResult::Leaf
    }

    /// `Blockquote`.
    fn blockquote(&mut self) -> BlockResult {
        let size = is_blockquote(&self.line);
        if size < 0 {
            return BlockResult::No;
        }
        let pos = self.line.pos;
        self.start_context(NodeKind::Blockquote, pos, 0);
        self.add_node(elt(
            NodeKind::QuoteMark,
            self.line_start + pos,
            self.line_start + pos + 1,
        ));
        self.line.move_base(pos + size as usize);
        BlockResult::Composite
    }

    /// `HorizontalRule`.
    fn horizontal_rule(&mut self) -> BlockResult {
        if is_horizontal_rule(&self.line, self.stack.len(), false) < 0 {
            return BlockResult::No;
        }
        let from = self.line_start + self.line.pos;
        self.next_line();
        let to = self.prev_line_end();
        self.add_node(elt(NodeKind::HorizontalRule, from, to));
        BlockResult::Leaf
    }

    /// `BulletList`.
    fn bullet_list(&mut self) -> BlockResult {
        let size = is_bullet_list(&self.line, &self.stack, false);
        if size < 0 {
            return BlockResult::No;
        }
        if self.top().kind != NodeKind::BulletList {
            self.start_context(
                NodeKind::BulletList,
                self.line.base_pos,
                self.line.next as usize,
            );
        }
        let new_base = get_list_indent(&self.line, self.line.pos + 1);
        self.start_context(
            NodeKind::ListItem,
            self.line.base_pos,
            new_base - self.line.base_indent,
        );
        let pos = self.line.pos;
        self.add_node(elt(
            NodeKind::ListMark,
            self.line_start + pos,
            self.line_start + pos + size as usize,
        ));
        self.line.move_base_column(new_base);
        BlockResult::Composite
    }

    /// `OrderedList`.
    fn ordered_list(&mut self) -> BlockResult {
        let size = is_ordered_list(&self.line, &self.stack, false);
        if size < 0 {
            return BlockResult::No;
        }
        let size = size as usize;
        if self.top().kind != NodeKind::OrderedList {
            let marker = self.line.ch(self.line.pos + size - 1) as usize;
            self.start_context(NodeKind::OrderedList, self.line.base_pos, marker);
        }
        let new_base = get_list_indent(&self.line, self.line.pos + size);
        self.start_context(
            NodeKind::ListItem,
            self.line.base_pos,
            new_base - self.line.base_indent,
        );
        let pos = self.line.pos;
        self.add_node(elt(
            NodeKind::ListMark,
            self.line_start + pos,
            self.line_start + pos + size,
        ));
        self.line.move_base_column(new_base);
        BlockResult::Composite
    }

    /// `ATXHeading`.
    fn atx_heading(&mut self) -> BlockResult {
        let size = is_atx_heading(&self.line);
        if size < 0 {
            return BlockResult::No;
        }
        let size = size as usize;
        let line = &self.line;
        let text = line.text;
        let off = line.pos;
        let from = self.line_start + off;
        let end_of_space = skip_space_back(text, text.len(), off);
        let mut after = end_of_space;
        while after > off && text[after - 1] as i32 == line.next {
            after -= 1;
        }
        if after == end_of_space || after == off || !space(text[after - 1] as i32) {
            after = text.len();
        }
        let mut children = vec![elt(NodeKind::HeaderMark, from, from + size)];
        let inline_start = off + size + 1;
        if inline_start < after {
            children.extend(parse_inline_with(&text[inline_start..after], from + size + 1, self.mode));
        }
        if after < text.len() {
            children.push(elt(
                NodeKind::HeaderMark,
                self.line_start + after,
                self.line_start + end_of_space,
            ));
        }
        let kind = [
            NodeKind::ATXHeading1,
            NodeKind::ATXHeading2,
            NodeKind::ATXHeading3,
            NodeKind::ATXHeading4,
            NodeKind::ATXHeading5,
            NodeKind::ATXHeading6,
        ][size - 1];
        let node = elt_with(kind, from, self.line_start + text.len(), children);
        self.next_line();
        self.add_node(node);
        BlockResult::Leaf
    }

    /// `HTMLBlock`.
    fn html_block(&mut self) -> BlockResult {
        let ty = is_html_block(&self.line, false);
        if ty < 0 {
            return BlockResult::No;
        }
        let from = self.line_start + self.line.pos;
        let end = HTML_BLOCK_ENDS[ty as usize];
        let mut marks = Vec::new();
        let mut trailing = end != HtmlEnd::EmptyLine;
        while !end.test(self.line.text) && self.next_line() {
            if self.line.depth < self.stack.len() {
                trailing = false;
                break;
            }
            marks.extend(self.line.markers.iter().cloned());
        }
        if trailing {
            self.next_line();
        }
        let kind = match end {
            HtmlEnd::Comment => NodeKind::CommentBlock,
            HtmlEnd::Processing => NodeKind::ProcessingInstructionBlock,
            _ => NodeKind::HTMLBlock,
        };
        let to = self.prev_line_end();
        self.add_node(elt_with(kind, from, to, marks));
        BlockResult::Leaf
    }
}

fn memchr_newline(s: &[u8]) -> usize {
    s.iter().position(|&b| b == b'\n').unwrap_or(s.len())
}

/// `addCodeText`: extends the last CodeText mark or adds one.
fn add_code_text(marks: &mut Vec<Element>, from: usize, to: usize) {
    if let Some(last) = marks.last_mut()
        && last.to == from
        && last.kind == NodeKind::CodeText
    {
        last.to = to;
        return;
    }
    marks.push(elt(NodeKind::CodeText, from, to));
}

// --- Line classification (markdown.ts) --------------------------------------

fn is_fenced_code(line: &Line) -> isize {
    if line.next != b'`' as i32 && line.next != b'~' as i32 {
        return -1;
    }
    let mut pos = line.pos + 1;
    while pos < line.len() && line.ch(pos) == line.next {
        pos += 1;
    }
    if pos < line.pos + 3 {
        return -1;
    }
    if line.next == b'`' as i32 && line.text[pos..].contains(&b'`') {
        return -1;
    }
    pos as isize
}

fn is_blockquote(line: &Line) -> isize {
    if line.next != b'>' as i32 {
        -1
    } else if line.ch(line.pos + 1) == 32 {
        2
    } else {
        1
    }
}

fn is_horizontal_rule(line: &Line, stack_len: usize, breaking: bool) -> isize {
    if line.next != b'*' as i32 && line.next != b'-' as i32 && line.next != b'_' as i32 {
        return -1;
    }
    let mut count = 1;
    for pos in line.pos + 1..line.len() {
        let ch = line.ch(pos);
        if ch == line.next {
            count += 1;
        } else if !space(ch) {
            return -1;
        }
    }
    // Setext headers take precedence.
    if breaking
        && line.next == b'-' as i32
        && is_setext_underline(line) > -1
        && line.depth == stack_len
    {
        return -1;
    }
    if count < 3 { -1 } else { 1 }
}

fn in_list(stack: &[CompositeBlock], kind: NodeKind) -> bool {
    stack.iter().rev().any(|b| b.kind == kind)
}

fn is_bullet_list(line: &Line, stack: &[CompositeBlock], breaking: bool) -> isize {
    if (line.next == b'-' as i32 || line.next == b'+' as i32 || line.next == b'*' as i32)
        && (line.pos == line.len() - 1 || space(line.ch(line.pos + 1)))
        && (!breaking
            || in_list(stack, NodeKind::BulletList)
            || line.skip_space(line.pos + 2) < line.len())
    {
        1
    } else {
        -1
    }
}

fn is_ordered_list(line: &Line, stack: &[CompositeBlock], breaking: bool) -> isize {
    let mut pos = line.pos;
    let mut next = line.next;
    loop {
        if (b'0' as i32..=b'9' as i32).contains(&next) {
            pos += 1;
        } else {
            break;
        }
        if pos == line.len() {
            return -1;
        }
        next = line.ch(pos);
    }
    if pos == line.pos
        || pos > line.pos + 9
        || (next != b'.' as i32 && next != b')' as i32)
        || (pos + 1 < line.len() && !space(line.ch(pos + 1)))
        || (breaking
            && !in_list(stack, NodeKind::OrderedList)
            && (line.skip_space(pos + 1) == line.len()
                || pos > line.pos + 1
                || line.next != b'1' as i32))
    {
        return -1;
    }
    (pos + 1 - line.pos) as isize
}

fn is_atx_heading(line: &Line) -> isize {
    if line.next != b'#' as i32 {
        return -1;
    }
    let mut pos = line.pos + 1;
    while pos < line.len() && line.ch(pos) == b'#' as i32 {
        pos += 1;
    }
    if pos < line.len() && line.ch(pos) != 32 {
        return -1;
    }
    let size = pos - line.pos;
    if size > 6 { -1 } else { size as isize }
}

fn is_setext_underline(line: &Line) -> isize {
    if (line.next != b'-' as i32 && line.next != b'=' as i32) || line.indent >= line.base_indent + 4
    {
        return -1;
    }
    let mut pos = line.pos + 1;
    while pos < line.len() && line.ch(pos) == line.next {
        pos += 1;
    }
    let end = pos;
    while pos < line.len() && space(line.ch(pos)) {
        pos += 1;
    }
    if pos == line.len() { end as isize } else { -1 }
}

fn is_html_block(line: &Line, breaking: bool) -> isize {
    if line.next != b'<' as i32 {
        return -1;
    }
    let count = HTML_BLOCK_ENDS.len() - usize::from(breaking);
    html_block_start(&line.text[line.pos..], count).map_or(-1, |i| i as isize)
}

/// `getListIndent`.
fn get_list_indent(line: &Line, pos: usize) -> usize {
    let indent_after = line.count_indent(pos, line.pos, line.indent);
    let skipped = line.skip_space(pos);
    let indented = line.count_indent(skipped, pos, indent_after);
    if indented >= indent_after + 5 || skipped == line.len() {
        indent_after + 1
    } else {
        indented
    }
}

// --- Leaf block parsers ---------------------------------------------------------

/// The leaf parsers observing a paragraph-like block, in configuration order.
enum LeafParser {
    LinkReference(LinkReferenceParser),
    Table(TableRows),
    SetextHeading,
    Task,
}

impl LeafParser {
    /// `LeafBlockParser.nextLine`.
    fn next_line(&mut self, cx: &mut BlockContext, leaf: &mut LeafBlock) -> bool {
        match self {
            LeafParser::LinkReference(p) => p.next_line(cx, leaf),
            LeafParser::Table(rows) => {
                table_next_line(rows, cx, leaf);
                false
            }
            LeafParser::SetextHeading => setext_next_line(cx, leaf),
            LeafParser::Task => false,
        }
    }

    /// `LeafBlockParser.finish`.
    fn finish(&mut self, cx: &mut BlockContext, leaf: &LeafBlock) -> bool {
        match self {
            LeafParser::LinkReference(p) => p.finish(cx, leaf),
            LeafParser::Table(rows) => {
                let TableRows::Rows(rows) = std::mem::replace(rows, TableRows::NotTable) else {
                    return false;
                };
                let table = elt_with(
                    NodeKind::Table,
                    leaf.start,
                    leaf.start + leaf.content.len(),
                    rows,
                );
                cx.add_leaf_element(leaf, table);
                true
            }
            LeafParser::SetextHeading => false,
            LeafParser::Task => {
                // TaskParser.finish (extension.ts)
                let mut children = vec![elt(NodeKind::TaskMarker, leaf.start, leaf.start + 3)];
                children.extend(parse_inline_with(&leaf.content[3..], leaf.start + 3, cx.mode));
                let task = elt_with(
                    NodeKind::Task,
                    leaf.start,
                    leaf.start + leaf.content.len(),
                    children,
                );
                cx.add_leaf_element(leaf, task);
                true
            }
        }
    }
}

/// `SetextHeadingParser.nextLine`.
fn setext_next_line(cx: &mut BlockContext, leaf: &LeafBlock) -> bool {
    let underline = if cx.line.depth < cx.stack.len() {
        -1
    } else {
        is_setext_underline(&cx.line)
    };
    let next = cx.line.next;
    if underline < 0 {
        return false;
    }
    let mark = elt(
        NodeKind::HeaderMark,
        cx.line_start + cx.line.pos,
        cx.line_start + underline as usize,
    );
    cx.next_line();
    let mut children = parse_inline_with(&leaf.content, leaf.start, cx.mode);
    children.push(mark);
    let kind = if next == b'=' as i32 {
        NodeKind::SetextHeading1
    } else {
        NodeKind::SetextHeading2
    };
    let heading = elt_with(kind, leaf.start, cx.prev_line_end(), children);
    cx.add_leaf_element(leaf, heading);
    true
}

/// `RefStage`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RefStage {
    Failed,
    Start,
    Label,
    Link,
    Title,
}

/// `LinkReferenceParser`: an incremental state machine over the leaf's
/// content that finishes a link reference definition when the next line
/// can't continue it.
struct LinkReferenceParser {
    stage: RefStage,
    elts: Vec<Element>,
    pos: usize,
    start: usize,
}

impl LinkReferenceParser {
    fn new(leaf: &LeafBlock) -> Self {
        let mut parser = LinkReferenceParser {
            stage: RefStage::Start,
            elts: Vec::new(),
            pos: 0,
            start: leaf.start,
        };
        parser.advance(&leaf.content);
        parser
    }

    fn next_line(&mut self, cx: &mut BlockContext, leaf: &LeafBlock) -> bool {
        if self.stage == RefStage::Failed {
            return false;
        }
        let mut content = Vec::with_capacity(leaf.content.len() + 1 + cx.line.len());
        content.extend_from_slice(&leaf.content);
        content.push(b'\n');
        cx.line.scrub_into(&mut content);
        let finish = self.advance(&content);
        if finish > -1 && (finish as usize) < content.len() {
            return self.complete(cx, leaf, finish as usize);
        }
        false
    }

    fn finish(&mut self, cx: &mut BlockContext, leaf: &LeafBlock) -> bool {
        if (self.stage == RefStage::Link || self.stage == RefStage::Title)
            && skip_space(&leaf.content, self.pos) == leaf.content.len()
        {
            return self.complete(cx, leaf, leaf.content.len());
        }
        false
    }

    fn complete(&mut self, cx: &mut BlockContext, leaf: &LeafBlock, len: usize) -> bool {
        let elts = std::mem::take(&mut self.elts);
        cx.add_leaf_element(
            leaf,
            elt_with(NodeKind::LinkReference, self.start, self.start + len, elts),
        );
        true
    }

    fn next_stage(&mut self, parsed: Parsed) -> bool {
        match parsed {
            Parsed::Elt(e) => {
                self.pos = e.to - self.start;
                self.elts.push(e);
                self.stage = match self.stage {
                    RefStage::Start => RefStage::Label,
                    RefStage::Label => RefStage::Link,
                    RefStage::Link => RefStage::Title,
                    s => s,
                };
                true
            }
            Parsed::Fail => {
                self.stage = RefStage::Failed;
                false
            }
            Parsed::Null => false,
        }
    }

    fn advance(&mut self, content: &[u8]) -> isize {
        loop {
            match self.stage {
                RefStage::Failed => return -1,
                RefStage::Start => {
                    if !self.next_stage(parse_link_label(content, self.pos, self.start, true)) {
                        return -1;
                    }
                    if content.get(self.pos) != Some(&b':') {
                        self.stage = RefStage::Failed;
                        return -1;
                    }
                    self.elts.push(elt(
                        NodeKind::LinkMark,
                        self.pos + self.start,
                        self.pos + self.start + 1,
                    ));
                    self.pos += 1;
                }
                RefStage::Label => {
                    if !self.next_stage(parse_url(
                        content,
                        skip_space(content, self.pos),
                        self.start,
                    )) {
                        return -1;
                    }
                }
                RefStage::Link => {
                    let skip = skip_space(content, self.pos);
                    let mut end = 0;
                    if skip > self.pos
                        && let Parsed::Elt(title) = parse_link_title(content, skip, self.start)
                    {
                        let title_end = line_end(content, title.to - self.start);
                        if title_end > 0 {
                            self.next_stage(Parsed::Elt(title));
                            end = title_end;
                        }
                    }
                    if end == 0 {
                        end = line_end(content, self.pos);
                    }
                    return if end > 0 && (end as usize) < content.len() {
                        end
                    } else {
                        -1
                    };
                }
                RefStage::Title => return line_end(content, self.pos),
            }
        }
    }
}

/// `lineEnd`: the position of the line end if only whitespace precedes it.
fn line_end(text: &[u8], mut pos: usize) -> isize {
    while pos < text.len() {
        let next = text[pos];
        if next == b'\n' {
            break;
        }
        if !space(next as i32) {
            return -1;
        }
        pos += 1;
    }
    pos as isize
}

// --- GFM tables and task lists (extension.ts) --------------------------------------

/// `TableParser.rows`: null (second line not seen yet), false (not a
/// table), or the rows parsed so far.
enum TableRows {
    Unknown,
    NotTable,
    Rows(Vec<Element>),
}

/// `TableParser.nextLine`.
fn table_next_line(rows: &mut TableRows, cx: &BlockContext, leaf: &LeafBlock) {
    let line = &cx.line;
    match rows {
        TableRows::Unknown => {
            *rows = TableRows::NotTable;
            let next = line.next;
            let line_text = &line.text[line.pos..];
            if (next == b'-' as i32 || next == b':' as i32 || next == b'|' as i32)
                && delimiter_line(line_text)
            {
                let mut first_row = Vec::new();
                let first_count = parse_row(&leaf.content, 0, Some(&mut first_row), leaf.start, cx.mode);
                if first_count == parse_row(line_text, 0, None, 0, cx.mode) {
                    *rows = TableRows::Rows(vec![
                        elt_with(
                            NodeKind::TableHeader,
                            leaf.start,
                            leaf.start + leaf.content.len(),
                            first_row,
                        ),
                        elt(
                            NodeKind::TableDelimiter,
                            cx.line_start + line.pos,
                            cx.line_start + line.len(),
                        ),
                    ]);
                }
            }
        }
        TableRows::Rows(rows) => {
            let mut content = Vec::new();
            parse_row(line.text, line.pos, Some(&mut content), cx.line_start, cx.mode);
            rows.push(elt_with(
                NodeKind::TableRow,
                cx.line_start + line.pos,
                cx.line_start + line.len(),
                content,
            ));
        }
        TableRows::NotTable => {}
    }
}

/// `parseRow`: counts a table row's cells, optionally emitting TableCell
/// and TableDelimiter elements (positions offset by `offset`).
fn parse_row(
    line: &[u8],
    start: usize,
    mut elts: Option<&mut Vec<Element>>,
    offset: usize,
    mode: crate::Mode<'_>,
) -> usize {
    let mut count = 0;
    let mut first = true;
    let mut cell_start: Option<usize> = None;
    let mut cell_end = 0;
    let mut esc = false;
    let parse_cell = |elts: &mut Vec<Element>, cell_start: usize, cell_end: usize| {
        let inline = parse_inline_with(&line[cell_start..cell_end], offset + cell_start, mode);
        elts.push(elt_with(
            NodeKind::TableCell,
            offset + cell_start,
            offset + cell_end,
            inline,
        ));
    };
    for i in start..line.len() {
        let next = line[i];
        if next == b'|' && !esc {
            if !first || cell_start.is_some() {
                count += 1;
            }
            first = false;
            if let Some(elts) = elts.as_deref_mut() {
                if let Some(cs) = cell_start {
                    parse_cell(elts, cs, cell_end);
                }
                elts.push(elt(NodeKind::TableDelimiter, i + offset, i + offset + 1));
            }
            cell_start = None;
        } else if esc || (next != b' ' && next != b'\t') {
            if cell_start.is_none() {
                cell_start = Some(i);
            }
            cell_end = i + 1;
        }
        esc = !esc && next == b'\\';
    }
    if let Some(cs) = cell_start {
        count += 1;
        if let Some(elts) = elts {
            parse_cell(elts, cs, cell_end);
        }
    }
    count
}

/// `hasPipe`.
fn has_pipe(s: &[u8], start: usize) -> bool {
    let mut i = start;
    while i < s.len() {
        match s[i] {
            b'|' => return true,
            b'\\' => i += 1,
            _ => {}
        }
        i += 1;
    }
    false
}

/// `delimiterLine`, `/^[>\s]*\|?(\s*:?-+:?\s*\|)+(\s*:?-+:?\s*)?$/`.
fn delimiter_line(s: &[u8]) -> bool {
    let mut i = 0;
    loop {
        if s.get(i) == Some(&b'>') {
            i += 1;
        } else {
            let n = js_ws_len_at(s, i);
            if n == 0 {
                break;
            }
            i += n;
        }
    }
    if s.get(i) == Some(&b'|') {
        i += 1;
    }
    let mut groups = 0;
    loop {
        // \s*:?-+:?\s*
        let mut j = skip_js_ws(s, i);
        if s.get(j) == Some(&b':') {
            j += 1;
        }
        let dashes = j;
        while s.get(j) == Some(&b'-') {
            j += 1;
        }
        if j == dashes {
            return groups > 0 && i == s.len();
        }
        if s.get(j) == Some(&b':') {
            j += 1;
        }
        j = skip_js_ws(s, j);
        if s.get(j) == Some(&b'|') {
            groups += 1;
            i = j + 1;
        } else {
            return groups > 0 && j == s.len();
        }
    }
}

/// TaskList's `leaf` test, `/^\[[ xX]\][ \t]/`.
fn is_task_start(s: &[u8]) -> bool {
    s.len() >= 4
        && s[0] == b'['
        && matches!(s[1], b' ' | b'x' | b'X')
        && s[2] == b']'
        && matches!(s[3], b' ' | b'\t')
}
