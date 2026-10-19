//! Messages drawn by the note editor's own Markdown pipeline, read-only
//! (docs/native-chat.md, D8): `markdown::parse`, Reading view's
//! decorations (`live_preview`) and rhythm (`editor::reading`), and the
//! editor's line layout and painting (`editor::layout`). A reply and its
//! conversation note mean the same Markdown.
//!
//! **Streaming.** A growing reply is reparsed from the start of the
//! top-level block before its last only (blocks before those are closed
//! and can't change; the one before the last gives the spacing context),
//! and only lines whose text or decorations changed are shaped again. A
//! full parse runs when the text changes other than by an append, and once
//! when the reply finishes. Code blocks are coloured once they close.
//!
//! **Layout.** A reply is several list rows of [`CHUNK`] source lines each
//! (`pane`), so the list virtualizes inside long replies, and rows whose
//! lines didn't change keep their layout and paint (GPUI Fast's retained
//! scroll layers) while the last one grows. Lines are laid out at the
//! column's width, cached, and only when their row is measured.

use crate::editor::layout::{self, LineDecorations, LineLayout, Metrics};
use crate::editor::theme::Theme;
use gpui_kit::gpui;
use gpui::{App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement, LayoutId, Pixels, Style, Window, point, px, size};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

/// Source lines per list row of a reply.
pub const CHUNK: usize = 12;

/// How many rows a reply of this text takes (counted without parsing).
pub fn chunks(text: &str) -> usize {
    (text.bytes().filter(|b| *b == b'\n').count() + 1).div_ceil(CHUNK).max(1)
}

/// Chat typography: `.chat-timeline { font: 14px/1.6 }`, code at 12.5px.
pub fn chat_metrics() -> Metrics {
    Metrics { font_size: px(14.), line_height: px(22.4), code_font_size: px(12.5), code_line_height: px(20.), reading: true, source: false }
}

#[derive(Default)]
struct Line {
    range: Range<u32>,
    decorations: LineDecorations,
    layout: Option<Rc<LineLayout>>,
}

/// One message's Markdown, parsed and laid out.
pub struct MessageDoc {
    text: String,
    lines: Vec<Line>,
    /// Where the top-level block before the last starts: text before it is final.
    tail_start: u32,
    width: Pixels,
    streaming: bool,
    /// Code colours by (language, code hash).
    tokens: HashMap<(code_highlight::Language, u64), Rc<Vec<(Range<usize>, code_highlight::TokenClass)>>>,
    /// Lines shaped by the last layout (for the performance checks).
    pub shaped: usize,
}

impl MessageDoc {
    pub fn new(text: &str, streaming: bool) -> MessageDoc {
        let mut doc = MessageDoc { text: String::new(), lines: Vec::new(), tail_start: 0, width: px(0.), streaming, tokens: HashMap::new(), shaped: 0 };
        doc.text = text.to_owned();
        doc.reparse_from(0, false);
        doc
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Takes the message's text now. An append while streaming reparses the
    /// tail only; anything else, or the end of the stream, parses it whole.
    pub fn update(&mut self, text: &str, streaming: bool) {
        let finished = self.streaming && !streaming;
        self.streaming = streaming;
        if text == self.text && !finished {
            return;
        }
        if streaming && text.len() > self.text.len() && text.starts_with(self.text.as_str()) {
            self.text.push_str(&text[self.text.len()..]);
            let start = self.tail_start;
            self.reparse_from(start, true);
        } else {
            // The stream ended with the text it streamed: lines that didn't change keep their layouts.
            let same = text == self.text;
            self.text = text.to_owned();
            self.reparse_from(0, same);
        }
    }

    /// Parses `text[start..]` (a top-level block boundary) and replaces the
    /// lines from there, keeping the layouts of lines that didn't change.
    /// `appended`: the old text is a prefix of the new, so a line with the
    /// same range has the same text.
    fn reparse_from(&mut self, start: u32, appended: bool) {
        let text = std::mem::take(&mut self.text);
        let chunk = &text[start as usize..];
        let tree = markdown::parse(chunk);
        let decorations = live_preview::preview_decorations(chunk, &tree, &live_preview::PreviewInput { reading: true, ..Default::default() });
        let ranges = crate::editor::view::split_lines(chunk);
        let mut split = layout::split_decorations(&decorations, &ranges);
        for (line, rhythm) in split.iter_mut().zip(crate::editor::reading::rhythm(chunk, &tree, &ranges)) {
            // Guides name their list item by its document offset.
            for guide in &mut line.style.guides {
                guide.anchor += start;
            }
            line.hidden |= !rhythm.shown;
            line.gap = rhythm.gap;
            line.gap_outside = rhythm.outside;
        }
        self.colour_code(chunk, &tree, &ranges, &mut split);
        // The next parse starts at the block before the last, so the last
        // block's first line is always spaced against its neighbour, and the
        // one before it (closed now) keeps the spacing it got that way.
        let blocks: Vec<u32> = tree.root().children().filter(|n| n.to() > n.from()).map(|n| n.from()).collect();
        let tail = (blocks.len() >= 2).then(|| blocks[blocks.len() - 2]);
        drop(tree);
        self.text = text;
        // The first block in the chunk follows the block before it: keep the
        // gap its full parse gave it (the chunk alone drops a first child's margin).
        let first = self.lines.partition_point(|l| l.range.start < start);
        if start > 0
            && let (Some(previous), Some(line)) = (self.lines.get(first), split.first_mut())
            && previous.range.start == start
        {
            line.gap = previous.decorations.gap;
            line.gap_outside = previous.decorations.gap_outside;
        }
        let old: Vec<Line> = self.lines.drain(first..).collect();
        for (index, (range, decorations)) in ranges.into_iter().zip(split).enumerate() {
            let range = range.start + start..range.end + start;
            let layout = old
                .get(index)
                .filter(|_| appended)
                .filter(|o| o.range == range && self.text[o.range.start as usize..o.range.end as usize] == self.text[range.start as usize..range.end as usize] && o.decorations == decorations)
                .and_then(|o| o.layout.clone());
            self.lines.push(Line { range, decorations, layout });
        }
        // The new tail: the last top-level block of what was parsed.
        if let Some(last) = tail {
            let at = start + last;
            // Back to its line's start, which a block always is.
            self.tail_start = self.text[..at as usize].rfind('\n').map(|i| i as u32 + 1).unwrap_or(0).max(start);
        }
    }

    /// Colours closed fenced code blocks (`tok-*`), cached by content; a
    /// block still growing shows plain until it closes.
    fn colour_code(&mut self, text: &str, tree: &markdown::Tree, lines: &[Range<u32>], split: &mut [LineDecorations]) {
        for node in tree.iter() {
            if !node.is(markdown::NodeKind::FencedCode) || node.ancestors().any(|a| a.is(markdown::NodeKind::Blockquote)) {
                continue;
            }
            let closed = node.children().filter(|c| c.is(markdown::NodeKind::CodeMark)).count() > 1;
            if !closed {
                continue;
            }
            let Some(info) = node.child(markdown::NodeKind::CodeInfo) else { continue };
            let Some(language) = code_highlight::language_for_info(&text[info.from() as usize..info.to() as usize]) else { continue };
            if !language.is_loaded() {
                // Loaded once, off this thread; the next update colours it.
                std::thread::spawn(move || language.preload());
                continue;
            }
            let (from, to) = (node.from() as usize, node.to() as usize);
            let body_start = text[from..to].find('\n').map(|i| from + i + 1).unwrap_or(to);
            let body_end = text[..to].rfind('\n').unwrap_or(from).max(body_start);
            if body_end <= body_start {
                continue;
            }
            let code = &text[body_start..body_end];
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            code.hash(&mut hasher);
            let key = (language, hasher.finish());
            let tokens = self.tokens.entry(key).or_insert_with(|| Rc::new(code_highlight::highlight(&language, code))).clone();
            for (range, class) in tokens.iter() {
                let (start, end) = ((body_start + range.start) as u32, (body_start + range.end) as u32);
                let mut index = lines.partition_point(|line| line.end < start);
                while index < lines.len() && lines[index].start < end {
                    let line = &lines[index];
                    let (a, b) = (start.max(line.start), end.min(line.end));
                    if a < b {
                        split[index].tokens.push((a - line.start, b - line.start, *class));
                    }
                    index += 1;
                }
            }
        }
    }

    /// Lays out every line not yet laid out at `width`; returns the height.
    pub fn layout(&mut self, width: Pixels, theme: &Theme, metrics: Metrics, window: &mut Window) -> Pixels {
        let all = 0..self.lines.len();
        self.layout_lines(width, all, theme, metrics, window)
    }

    /// Lays out `lines` (clamped to the text's) at `width`; returns their height.
    pub fn layout_lines(&mut self, width: Pixels, lines: Range<usize>, theme: &Theme, metrics: Metrics, window: &mut Window) -> Pixels {
        if width != self.width {
            self.width = width;
            for line in &mut self.lines {
                line.layout = None;
            }
        }
        let mut shaped = 0;
        let mut total = px(0.);
        let lines = lines.start.min(self.lines.len())..lines.end.min(self.lines.len());
        for line in &mut self.lines[lines] {
            if line.layout.is_none() {
                let text = &self.text[line.range.start as usize..line.range.end as usize];
                line.layout = Some(Rc::new(layout::layout_line(text, &line.decorations, width, theme, metrics, window)));
                shaped += 1;
            }
            total += line.layout.as_ref().map(|l| l.height).unwrap_or_default();
        }
        self.shaped = shaped;
        super::perf::shaped(shaped);
        total
    }

    /// Paints `lines` (all when `None`) from `origin`, those inside `visible`.
    pub fn paint(&self, origin: gpui::Point<Pixels>, lines: Option<Range<usize>>, visible: Bounds<Pixels>, theme: &Theme, window: &mut Window, cx: &mut App) {
        let mut y = origin.y;
        let range = lines.unwrap_or(0..self.lines.len());
        let range = range.start.min(self.lines.len())..range.end.min(self.lines.len());
        for line in &self.lines[range] {
            let Some(layout) = &line.layout else { continue };
            let bottom = y + layout.height;
            if bottom >= visible.top() && y <= visible.bottom() {
                crate::editor::view::paint_line_chrome(point(origin.x, y), layout, self.width, None, theme, window);
                crate::editor::view::paint_line_content(point(origin.x, y), layout, theme, window, cx);
            }
            if y > visible.bottom() {
                break;
            }
            y = bottom;
        }
    }

    /// Lines before the tail: final until the text is replaced.
    pub fn frozen_lines(&self) -> usize {
        self.lines.partition_point(|l| l.range.start < self.tail_start)
    }

    /// The height of `lines`, when they are laid out at `width`.
    pub fn height_of(&self, lines: Range<usize>, width: Pixels) -> Option<Pixels> {
        if self.width != width {
            return None;
        }
        let mut total = px(0.);
        for line in self.lines.get(lines)? {
            total += line.layout.as_ref()?.height;
        }
        Some(total)
    }

    /// The widest laid-out row, for a box that hugs its text.
    pub fn content_width(&self) -> Pixels {
        let mut widest = px(0.);
        for line in &self.lines {
            let Some(layout) = &line.layout else { continue };
            for row in &layout.rows {
                if let Some(last) = row.fragments.last() {
                    widest = widest.max(last.x + last.width);
                }
            }
        }
        (widest + px(1.)).ceil()
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }
}

/// A message's Markdown as an element that sizes to its content at the
/// width it is given.
pub struct MarkdownElement {
    doc: Rc<RefCell<MessageDoc>>,
    theme: Rc<Theme>,
    metrics: Metrics,
    /// The width lines are laid out at.
    width: Pixels,
    /// As wide as its widest line, up to `width` (a bubble).
    hug: Option<()>,
    /// Only these lines (a streaming reply's tail, or its finished part).
    lines: Option<Range<usize>>,
}

impl MarkdownElement {
    pub fn new(doc: Rc<RefCell<MessageDoc>>, theme: Rc<Theme>, metrics: Metrics, width: Pixels) -> Self {
        MarkdownElement { doc, theme, metrics, width, hug: None, lines: None }
    }

    pub fn lines(mut self, lines: Range<usize>) -> Self {
        self.lines = Some(lines);
        self
    }

    pub fn hug(mut self) -> Self {
        self.hug = Some(());
        self
    }
}

impl IntoElement for MarkdownElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for MarkdownElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, _cx: &mut App) -> (LayoutId, ()) {
        // Laid out at the width it is given, never at the widths flex
        // layout probes with, so measuring never reshapes lines.
        let mut style = Style::default();
        if self.hug.is_none() {
            style.size.width = self.width.into();
        }
        let (doc, theme, metrics, hug, width, lines) = (self.doc.clone(), self.theme.clone(), self.metrics, self.hug, self.width, self.lines.clone());
        let id = window.request_measured_layout(style, move |_, _, window, _| {
            super::perf::time(|| {
                super::perf::timed("layout", || {
                    let mut doc = doc.borrow_mut();
                    let height = match &lines {
                        Some(lines) => doc.layout_lines(width, lines.clone(), &theme, metrics, window),
                        None => doc.layout(width, &theme, metrics, window),
                    };
                    if hug.is_some() { size(doc.content_width().min(width), height) } else { size(width, height) }
                })
            })
        });
        (id, ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut Window, _: &mut App) {}

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        let visible = window.content_mask().bounds.intersect(&bounds);
        super::perf::time(|| super::perf::timed("paint", || self.doc.borrow().paint(bounds.origin, self.lines.clone(), visible, &self.theme, window, cx)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn starts(doc: &MessageDoc) -> Vec<(u32, bool, f32)> {
        doc.lines.iter().map(|l| (l.range.start, l.decorations.hidden, l.decorations.gap)).collect()
    }

    /// Appending in small pieces gives the same lines and decorations as one full parse.
    #[test]
    fn tail_reparse_matches_a_full_parse() {
        let text = "# Title\n\nA paragraph with **bold** and `code`.\nStill it.\n\n- one\n- two\n  - nested\n\n```rust\nfn a() {}\n```\n\n> quoted\n> more\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\nSetext\n---\n\nLast words [[Link|label]] ==mark==.";
        let mut streamed = MessageDoc::new("", true);
        let mut at = 0;
        while at < text.len() {
            let mut next = (at + 3).min(text.len());
            while !text.is_char_boundary(next) {
                next += 1;
            }
            streamed.update(&text[..next], true);
            at = next;
        }
        let full = MessageDoc::new(text, false);
        // While streaming, decorations match except the code block's colours (added at the end).
        let plain = |doc: &MessageDoc| doc.lines.iter().map(|l| (l.range.clone(), l.decorations.style.clone(), l.decorations.marks.clone(), l.decorations.hidden)).collect::<Vec<_>>();
        assert_eq!(plain(&streamed), plain(&full));
        assert_eq!(starts(&streamed), starts(&full));
        streamed.update(text, false);
        assert!(streamed.lines.iter().zip(&full.lines).all(|(a, b)| a.decorations == b.decorations));
    }
}

