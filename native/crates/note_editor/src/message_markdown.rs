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
use crate::markdown_blocks::{Formula, Snippets};
use gpui::{
    App, Bounds, CursorStyle, Element, ElementId, GlobalElementId, HitboxBehavior, InspectorElementId, IntoElement, LayoutId, Pixels,
    Style, Window, point, px, size,
};
use gpui_kit::gpui;
#[path = "markdown_actions.rs"]
mod actions;
pub use actions::{ActionBlock, ActionKind, BlockActions, ToolbarState};
#[path = "message_details.rs"]
mod details;
pub use details::{DiagramRequest, diagram_ready, set_diagram_palette};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

/// The note theme's class for a Code applet colour (plain text and
/// punctuation stay the text's colour).
fn syntax_class(color: code_syntax::Color) -> Option<code_highlight::TokenClass> {
    use code_highlight::TokenClass;
    use code_syntax::Color;
    Some(match color {
        Color::Keyword => TokenClass::Keyword,
        Color::Name => TokenClass::Name,
        Color::Function => TokenClass::Function,
        Color::Number => TokenClass::Number,
        Color::Operator => TokenClass::Operator,
        Color::Comment => TokenClass::Comment,
        Color::String => TokenClass::String,
        Color::Danger => TokenClass::Invalid,
        Color::Text | Color::Punctuation => return None,
    })
}

/// How long a streamed line takes to fade in.
const FADE_SECONDS: f32 = 0.6;

/// A chat reply's colours (T3 Code's `.chat-markdown`, upstream
/// 67eebaca2): prose at 90 % of the text colour; inline code on the text at
/// 10 %, so it reads on any theme's page; rules and quote bars in the text
/// at 35 %, readable where the theme's border melts into the page.
pub fn reply_theme(theme: &Theme) -> Theme {
    let mut reply = theme.clone();
    reply.text = theme.text.opacity(0.9);
    reply.code_background = theme.text.opacity(0.10);
    reply.border = theme.text.opacity(0.35);
    reply
}

/// A chat code block's fill: the text's colour at 6 %.
pub fn code_fill(theme: &Theme) -> gpui::Hsla {
    theme.text.opacity(0.06)
}

/// Source lines per list row of a reply.
pub const CHUNK: usize = 12;

/// How many rows a reply of this text takes (counted without parsing).
pub fn chunks(text: &str) -> usize {
    (text.bytes().filter(|b| *b == b'\n').count() + 1).div_ceil(CHUNK).max(1)
}

/// A live-preview note at the palette's size: 14 px text, code at 12.5 px.
pub fn live_metrics() -> Metrics {
    Metrics {
        font_size: px(14.),
        line_height: px(22.),
        code_font_size: px(12.5),
        code_line_height: px(20.),
        reading: false,
        source: false,
        chat: false,
    }
}

/// Chat typography (T3 Code's `.chat-markdown`, upstream 67eebaca2): 14 px
/// prose at 1.6, code at 13 px `leading-snug` (18 px), chat headings and
/// code blocks (`Metrics::chat`). Lay out a [`MessageDoc::chat`] with it.
pub fn chat_metrics() -> Metrics {
    Metrics {
        font_size: px(14.),
        line_height: px(22.4),
        code_font_size: px(13.),
        code_line_height: px(18.),
        reading: true,
        source: false,
        chat: true,
    }
}

#[derive(Default)]
struct Line {
    range: Range<u32>,
    decorations: LineDecorations,
    /// Formulas, typeset with the window when the line is laid out.
    formulas: Vec<Formula>,
    layout: Option<Rc<LineLayout>>,
    /// Where the line was last painted (window coordinates), for the mouse.
    origin: Cell<Option<gpui::Point<Pixels>>>,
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
    tokens: HashMap<(Option<code_highlight::Language>, u64), Rc<Vec<(Range<usize>, code_highlight::TokenClass)>>>,
    /// Table cells and callout parts, parsed once.
    snippets: Snippets,
    /// The selection as source offsets: (anchor, head).
    selection: Option<(u32, u32)>,
    /// Context chips over the message's chip links (a sent message's).
    chips: Option<crate::chips::Chips>,
    /// Lines shaped by the last layout (for the performance checks).
    pub shaped: usize,
    /// Live preview, unfocused, rather than Reading view: the ⌘K palette's
    /// note previews (blank lines kept, live preview's heading sizes).
    live: bool,
    /// Find in chat's matches here (`pane::find`).
    pub find: FindMarks,
    /// Code blocks and tables, and their actions' state (`actions`).
    actions: actions::Actions,
    /// A chat message: chat's block rhythm (`reading::rhythm`) and its
    /// rounded code blocks.
    chat: bool,
    /// When each line first showed (by its start), while the reply streams:
    /// new blocks fade in (`fade`).
    shown_at: RefCell<HashMap<u32, std::time::Instant>>,
    /// `<details>` blocks and Mermaid diagrams (`details`).
    extras: details::Extras,
}

/// Find in chat's matches in a message, as source ranges in order (the
/// current one `true`), painted under the text as flat fills.
#[derive(Default)]
pub struct FindMarks {
    pub ranges: Vec<(Range<u32>, bool)>,
    pub fill: gpui::Hsla,
    pub current_fill: gpui::Hsla,
    /// Where the current match was painted (window coordinates).
    pub current_at: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl MessageDoc {
    pub fn new(text: &str, streaming: bool) -> MessageDoc {
        let mut doc = MessageDoc::empty(streaming);
        doc.text = text.to_owned();
        doc.reparse_from(0, false);
        doc
    }

    fn empty(streaming: bool) -> MessageDoc {
        MessageDoc {
            text: String::new(),
            lines: Vec::new(),
            tail_start: 0,
            width: px(0.),
            streaming,
            tokens: HashMap::new(),
            snippets: Snippets::default(),
            selection: None,
            chips: None,
            shaped: 0,
            live: false,
            find: FindMarks::default(),
            actions: Default::default(),
            chat: false,
            shown_at: RefCell::new(HashMap::new()),
            extras: Default::default(),
        }
    }

    /// A chat message (lay it out with [`chat_metrics`]): chat's denser
    /// rhythm and rounded code blocks with a header.
    pub fn chat(text: &str, streaming: bool) -> MessageDoc {
        let mut doc = MessageDoc::empty(streaming);
        doc.chat = true;
        doc.text = text.to_owned();
        doc.reparse_from(0, false);
        doc
    }

    /// A note as live preview draws it with nothing focused, read-only
    /// (lay it out with [`live_metrics`]).
    pub fn live_preview(text: &str) -> MessageDoc {
        let mut doc = MessageDoc::empty(false);
        doc.live = true;
        doc.text = text.to_owned();
        doc.reparse_from(0, false);
        doc
    }

    /// A chat message whose chip links draw as context chips.
    pub fn with_chips(text: &str, chips: crate::chips::Chips) -> MessageDoc {
        let mut doc = MessageDoc::empty(false);
        doc.chat = true;
        doc.chips = Some(chips);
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
        if finished {
            self.shown_at.borrow_mut().clear();
        }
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
        let decorations =
            live_preview::preview_decorations(chunk, &tree, &live_preview::PreviewInput { reading: !self.live, ..Default::default() });
        let ranges = crate::editor::view::split_lines(chunk);
        let mut split = layout::split_decorations(&decorations, &ranges);
        let rhythm = if self.live { Vec::new() } else { crate::editor::reading::rhythm(chunk, &tree, &ranges, self.chat) };
        for (line, rhythm) in split.iter_mut().zip(rhythm) {
            // Guides name their list item by its document offset.
            for guide in &mut line.style.guides {
                guide.anchor += start;
            }
            line.hidden |= !rhythm.shown;
            line.gap = rhythm.gap;
            line.gap_outside = rhythm.outside;
        }
        // Opening fences: a chat code block's header strip (`layout`).
        for node in tree.iter() {
            if node.is(markdown::NodeKind::FencedCode)
                && let Some(first) = split.get_mut(ranges.partition_point(|r| r.end < node.from()))
            {
                first.fence_open = true;
            }
        }
        self.colour_code(chunk, &tree, &ranges, &mut split);
        let owners = crate::markdown_blocks::apply_blocks(chunk, &tree, &ranges, &mut split, start, &mut self.snippets);
        self.apply_diagrams(chunk, &tree, &ranges, &mut split, start);
        let formulas = crate::markdown_blocks::formulas(chunk, &tree, &ranges, &mut split, start, &owners);
        self.collect_action_blocks(chunk, &tree, start, &split);
        if let Some(chips) = &self.chips {
            for (range, widget) in chips(chunk) {
                layout::replace_inline(&ranges, &mut split, range, widget);
            }
        }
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
        for (index, ((range, decorations), formulas)) in ranges.into_iter().zip(split).zip(formulas).enumerate() {
            let range = range.start + start..range.end + start;
            let layout = old
                .get(index)
                .filter(|_| appended)
                .filter(|o| {
                    o.range == range
                        && self.text[o.range.start as usize..o.range.end as usize] == self.text[range.start as usize..range.end as usize]
                        && o.decorations == decorations
                        && o.formulas == formulas
                })
                .and_then(|o| o.layout.clone());
            self.lines.push(Line { range, decorations, formulas, layout, origin: Cell::new(None) });
        }
        if let Some((anchor, head)) = self.selection {
            let end = self.text.len() as u32;
            self.selection = Some((anchor.min(end), head.min(end)));
        }
        // The new tail: the last top-level block of what was parsed.
        if let Some(last) = tail {
            let at = start + last;
            // Back to its line's start, which a block always is.
            self.tail_start = self.text[..at as usize].rfind('\n').map(|i| i as u32 + 1).unwrap_or(0).max(start);
        }
        self.apply_details();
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
            let info = &text[info.from() as usize..info.to() as usize];
            // The Code applet's colours (its tree-sitter grammars) for the
            // languages it knows, so code looks the same in chat and in Code
            // (October 31, 2026); the note highlighter for the rest.
            let syntax = code_syntax::language_for_fence(info);
            let language = match syntax {
                Some(_) => None,
                None => match code_highlight::language_for_info(info) {
                    Some(language) => Some(language),
                    None => continue,
                },
            };
            if let Some(id) = syntax
                && !code_syntax::grammar_ready(id)
            {
                // Compiled once, off this thread; the next update colours it.
                std::thread::spawn(move || {
                    code_syntax::grammar(id);
                });
                continue;
            }
            if let Some(language) = language
                && !language.is_loaded()
            {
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
            syntax.unwrap_or("").hash(&mut hasher);
            let key = (language, hasher.finish());
            let tokens = self
                .tokens
                .entry(key)
                .or_insert_with(|| {
                    Rc::new(match (syntax, language) {
                        (Some(id), _) => code_syntax::highlight_snippet(id, code)
                            .into_iter()
                            .filter_map(|t| syntax_class(t.style.color).map(|class| (t.start..t.end, class)))
                            .collect(),
                        (None, Some(language)) => code_highlight::highlight(&language, code),
                        (None, None) => Vec::new(),
                    })
                })
                .clone();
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
        // Unwrapped code lines run on (`actions`).
        let widths: Vec<Pixels> = self.lines[lines.clone()].iter().map(|line| self.layout_width(line, width)).collect();
        for (line, width) in self.lines[lines].iter_mut().zip(widths) {
            if line.layout.is_none() {
                let text = &self.text[line.range.start as usize..line.range.end as usize];
                let layout = if line.formulas.is_empty() {
                    layout::layout_line(text, &line.decorations, width, theme, metrics, window)
                } else {
                    let decorations =
                        crate::markdown_blocks::with_formulas(&line.decorations, &line.formulas, width, theme, metrics, window);
                    layout::layout_line(text, &decorations, width, theme, metrics, window)
                };
                line.layout = Some(Rc::new(layout));
                shaped += 1;
            }
            total += line.layout.as_ref().map(|l| l.height).unwrap_or_default();
        }
        self.shaped = shaped;
        crate::message_perf::shaped(shaped);
        total
    }

    /// Paints `lines` (all when `None`) from `origin`, those inside `visible`.
    pub fn paint(
        &self,
        origin: gpui::Point<Pixels>,
        lines: Option<Range<usize>>,
        visible: Bounds<Pixels>,
        theme: &Theme,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut y = origin.y;
        let range = lines.unwrap_or(0..self.lines.len());
        let range = range.start.min(self.lines.len())..range.end.min(self.lines.len());
        let selected = self.selected_range().filter(|r| !r.is_empty());
        let first = range.start;
        for (index, line) in self.lines[range].iter().enumerate() {
            let Some(layout) = &line.layout else { continue };
            line.origin.set(Some(point(origin.x, y)));
            let bottom = y + layout.height;
            if bottom >= visible.top() && y <= visible.bottom() {
                let fade = self.fade(line, window, cx);
                window.with_element_opacity(fade, |window| {
                    if self.chat {
                        self.paint_code_fill(point(origin.x, y), line, layout, theme, window);
                        crate::editor::view::paint_line_marks(point(origin.x, y), layout, None, theme, window);
                    } else {
                        crate::editor::view::paint_line_chrome(point(origin.x, y), layout, self.width, None, theme, window);
                    }
                    // An unwrapped code line scrolls sideways inside its box (`actions`).
                    let (at, clip) = self.line_paint_origin(line, point(origin.x, y), layout.height);
                    window.with_content_mask(clip, |window| {
                        if !self.find.ranges.is_empty() {
                            self.paint_find(first + index, layout, at, window);
                        }
                        if let Some(selected) = &selected {
                            self.paint_selection(line, layout, at, selected, theme, window);
                        }
                        crate::editor::view::paint_line_content(at, layout, theme, window, cx);
                    });
                });
            }
            y = bottom;
        }
    }

    /// A chat code block's background: one rounded box (T3 Code's
    /// `chat-markdown-codeblock`, `rounded-lg`), drawn a line at a time so
    /// a block split across list rows still joins; its fences round the
    /// top and bottom corners. The text's colour at 6 %, so it reads on
    /// every theme's page.
    fn paint_code_fill(&self, origin: gpui::Point<Pixels>, line: &Line, layout: &LineLayout, theme: &Theme, window: &mut Window) {
        let style = &layout.style;
        if layout.block.is_some() || style.code.is_none() {
            return;
        }
        let top = origin.y + layout.chrome_top;
        let height = layout.height - layout.chrome_top;
        let radius = px(layout::CHAT_CODE_RADIUS);
        let open = line.decorations.fence_open;
        let (round_top, round_bottom) = (style.code_edge && open, style.code_edge && !open);
        let corners = gpui::Corners {
            top_left: if round_top { radius } else { px(0.) },
            top_right: if round_top { radius } else { px(0.) },
            bottom_left: if round_bottom { radius } else { px(0.) },
            bottom_right: if round_bottom { radius } else { px(0.) },
        };
        window.paint_quad(gpui::quad(
            Bounds::new(point(origin.x, top), size(self.width, height)),
            corners,
            code_fill(theme),
            px(0.),
            gpui::transparent_black(),
            Default::default(),
        ));
    }

    /// While a chat reply streams, a line fades in over 600 ms from when it
    /// first shows (T3 Code's `chat-markdown-stream-block`, 600 ms ease
    /// out): the opacity to paint it at, asking for the next frame meanwhile.
    fn fade(&self, line: &Line, window: &mut Window, cx: &App) -> Option<f32> {
        if !self.chat || !self.streaming || cx.reduce_motion() {
            return None;
        }
        let now = std::time::Instant::now();
        let since = *self.shown_at.borrow_mut().entry(line.range.start).or_insert(now);
        let t = now.duration_since(since).as_secs_f32() / FADE_SECONDS;
        if t >= 1. {
            return None;
        }
        window.request_animation_frame();
        Some(1. - (1. - t).powi(3))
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
            if layout.block.is_some() {
                return self.width;
            }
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

    /// Line `index`'s source text (without its newline).
    pub fn line_text(&self, index: usize) -> Option<&str> {
        let line = self.lines.get(index)?;
        self.text.get(line.range.start as usize..line.range.end as usize)
    }

    // ---- selection (within this message, as source offsets; D8) ----

    pub fn selection(&self) -> Option<(u32, u32)> {
        self.selection
    }

    pub fn set_selection(&mut self, selection: Option<(u32, u32)>) {
        self.selection = selection;
    }

    pub fn selected_range(&self) -> Option<Range<u32>> {
        self.selection.map(|(anchor, head)| anchor.min(head)..anchor.max(head))
    }

    /// The selected Markdown, when something is selected.
    pub fn selected_text(&self) -> Option<&str> {
        let range = self.selected_range().filter(|r| !r.is_empty())?;
        self.text.get(range.start as usize..range.end as usize)
    }

    /// Where source `offset` was last painted: the middle of its row, in
    /// window coordinates (for the checks' mouse events).
    pub fn point_for(&self, offset: u32) -> Option<gpui::Point<Pixels>> {
        let line = self.lines.iter().find(|l| {
            let Some(layout) = l.layout.as_ref().filter(|l| l.height > px(0.)) else { return false };
            (l.range.start <= offset && offset <= l.range.end)
                || self.table_cells(l, layout).iter().any(|(_, _, r)| r.start <= offset && offset <= r.end)
        })?;
        let (origin, layout) = (line.origin.get()?, line.layout.as_ref()?);
        if layout.block.is_some() {
            // In a table cell: on that character.
            if offset > line.range.start
                && let Some((cell, shown, range)) =
                    self.table_cells(line, layout).into_iter().find(|(_, _, r)| r.start <= offset && offset <= r.end)
            {
                let raw = self.text.get(range.start as usize..).unwrap_or("");
                let (row, x) =
                    cell.layout.caret(crate::editor::blocks::cell_shown_offset(shown, raw, (offset - range.start) as usize) as u32);
                let row = &cell.layout.rows[row];
                return Some(origin + cell.text_origin + point(x, row.y + row.height / 2.));
            }
            // A block's top selects from its start.
            return Some(point(origin.x + px(4.), origin.y + px(1.)));
        }
        let (row, x) = layout.caret(offset - line.range.start);
        let row = &layout.rows[row];
        Some(point(origin.x + x - self.line_shift(line), origin.y + row.y + row.height / 2.))
    }

    /// [`Self::point_for`] from the top left of the text as last painted
    /// (a toolbar laid inside the element, so it scrolls with it).
    pub fn local_point_for(&self, offset: u32) -> Option<gpui::Point<Pixels>> {
        let top = self.lines.first()?.origin.get()?;
        let at = self.point_for(offset)?;
        Some(point(at.x - top.x, at.y - top.y))
    }

    /// What draws in place of source: `table`, `callout`, `math` (a `$$`
    /// block) and `inline-math`, for laid-out lines (for the checks).
    pub fn rendered_kinds(&self) -> Vec<&'static str> {
        use crate::editor::blocks::BlockKind;
        let mut kinds = Vec::new();
        for line in &self.lines {
            let Some(layout) = &line.layout else { continue };
            match line.decorations.block.as_ref().map(|b| &b.kind) {
                Some(BlockKind::Table(_)) => kinds.push("table"),
                Some(BlockKind::Callout(_)) => kinds.push("callout"),
                Some(BlockKind::Diagram { .. }) => kinds.push("diagram"),
                _ => {}
            }
            if !line.formulas.is_empty() {
                kinds.push(if layout.block.is_some() { "math" } else { "inline-math" });
            }
            if line.decorations.replacements.iter().any(|r| matches!(r.widget, Some(live_preview::Widget::Chip(_)))) {
                kinds.push("chip");
            }
        }
        kinds
    }

    /// Each laid-out chip's label sits on its row's baseline beside text,
    /// and its box stays within the row: (chips, chips on the baseline).
    pub fn chips_on_baseline(&self) -> (usize, usize) {
        let (mut chips, mut aligned) = (0, 0);
        for line in &self.lines {
            let Some(layout) = &line.layout else { continue };
            for row in &layout.rows {
                let text = row.fragments.iter().find(|f| matches!(f.kind, layout::FragmentKind::Text(_)));
                for fragment in &row.fragments {
                    let layout::FragmentKind::Chip(chip) = &fragment.kind else { continue };
                    chips += 1;
                    let leading = (chip.font_size * 1.1 - chip.ascent - chip.descent) / 2.;
                    let top = row.baseline - chip.ascent - leading - chip.pad_y() - px(1.);
                    let bottom = top + chip.box_height();
                    let same_baseline = text.is_none_or(|t| (t.ascent - fragment.ascent).abs() < px(0.5));
                    if same_baseline && top >= row.y - px(1.) && bottom <= row.y + row.height + px(1.) {
                        aligned += 1;
                    }
                }
            }
        }
        (chips, aligned)
    }

    /// The source offset under a window point, from where the lines were
    /// last painted: above them the message's start, below them its end.
    pub fn offset_at(&self, position: gpui::Point<Pixels>) -> u32 {
        let mut found: Option<(&Line, gpui::Point<Pixels>, &LineLayout)> = None;
        let mut last_painted = None;
        for (index, line) in self.lines.iter().enumerate() {
            let (Some(origin), Some(layout)) = (line.origin.get(), &line.layout) else { continue };
            if layout.height <= px(0.) {
                continue;
            }
            if origin.y > position.y {
                break;
            }
            found = Some((line, origin, layout));
            last_painted = Some(index);
        }
        let Some((line, origin, layout)) = found else { return 0 };
        let below = position.y >= origin.y + layout.height;
        if below && last_painted == Some(self.lines.len() - 1) {
            return self.text.len() as u32;
        }
        if !below && let Some(offset) = self.table_offset_at(line, layout, position - origin) {
            return offset;
        }
        if layout.block.is_some() {
            return if !below && position.y < origin.y + layout.height / 2. { line.range.start } else { line.range.end };
        }
        if below {
            return line.range.end;
        }
        (line.range.start + layout.source_at(position.x - origin.x + self.line_shift(line), position.y - origin.y)).min(line.range.end)
    }

    /// A table's cells: each drawn cell, its shown text, and its source
    /// range in the message.
    fn table_cells<'a>(
        &'a self,
        line: &'a Line,
        layout: &'a LineLayout,
    ) -> Vec<(&'a crate::editor::blocks::CellText, &'a str, Range<u32>)> {
        let (Some(block), Some(crate::editor::blocks::BlockKind::Table(table))) =
            (&layout.block, line.decorations.block.as_ref().map(|b| &b.kind))
        else {
            return Vec::new();
        };
        block
            .cells
            .iter()
            .filter_map(|cell| {
                let shown = table.rows.get(cell.row)?.get(cell.column)?.0.as_str();
                let from = *table.cell_sources.get(cell.row)?.get(cell.column)?;
                let raw = self.text.get(from as usize..)?;
                let len = crate::editor::blocks::cell_source_offset(shown, raw, shown.len()) as u32;
                Some((cell, shown, from..from + len))
            })
            .collect()
    }

    /// The source offset under `local` (line-relative) in a table drawn on
    /// `line`: in the nearest cell's text.
    fn table_offset_at(&self, line: &Line, layout: &LineLayout, local: gpui::Point<Pixels>) -> Option<u32> {
        let block = layout.block.as_ref()?;
        // Above the first row (the table's margin) is the table's start.
        let top = block.cells.iter().map(|c| c.cell.top()).fold(None, |a: Option<Pixels>, t| Some(a.map_or(t, |a| a.min(t))))?;
        if local.y < top {
            return None;
        }
        let near = block.cell_near(local)?;
        let (cell, shown, range) =
            self.table_cells(line, layout).into_iter().find(|(c, _, _)| c.row == near.row && c.column == near.column)?;
        let raw = self.text.get(range.start as usize..)?;
        Some(range.start + crate::editor::blocks::cell_source_offset(shown, raw, cell.offset_at(local) as usize) as u32)
    }

    /// The target of the rendered link under a window point, from where the
    /// lines were last painted: inline links, and links in tables and
    /// callouts (the editor's `widget_at` and `block_link_at`).
    pub fn link_at(&self, position: gpui::Point<Pixels>) -> Option<String> {
        let line = self.lines.iter().find(|l| {
            let (Some(origin), Some(layout)) = (l.origin.get(), &l.layout) else { return false };
            position.y >= origin.y && position.y < origin.y + layout.height
        })?;
        let (origin, layout) = (line.origin.get()?, line.layout.as_ref()?);
        let local = point(position.x - origin.x, position.y - origin.y);
        if let Some(block) = &layout.block {
            return block.link_at(local).map(str::to_owned);
        }
        let row = layout.rows.iter().find(|r| local.y >= r.y && local.y < r.y + r.height)?;
        let fragment = row.fragments.iter().find(|f| local.x >= f.x && local.x < f.x + f.width)?;
        let layout::SourceMap::Atomic { from, .. } = fragment.source else { return None };
        line.decorations.replacements.iter().find(|r| r.from == from).and_then(|r| match &r.widget {
            Some(live_preview::Widget::Link { target, .. }) => Some(target.clone()),
            _ => None,
        })
    }

    /// Where in the source the chip under a window point starts (a context
    /// chip in a sent message: a chat or a citation opens from it).
    pub fn chip_at(&self, position: gpui::Point<Pixels>) -> Option<usize> {
        let line = self.lines.iter().find(|l| {
            let (Some(origin), Some(layout)) = (l.origin.get(), &l.layout) else { return false };
            position.y >= origin.y && position.y < origin.y + layout.height
        })?;
        let (origin, layout) = (line.origin.get()?, line.layout.as_ref()?);
        let local = point(position.x - origin.x, position.y - origin.y);
        let row = layout.rows.iter().find(|r| local.y >= r.y && local.y < r.y + r.height)?;
        let fragment = row.fragments.iter().find(|f| local.x >= f.x && local.x < f.x + f.width)?;
        let layout::SourceMap::Atomic { from, .. } = fragment.source else { return None };
        let chip = line.decorations.replacements.iter().any(|r| r.from == from && matches!(r.widget, Some(live_preview::Widget::Chip(_))));
        chip.then(|| (line.range.start + from) as usize)
    }

    /// Where every link was last painted (for the checks).
    pub fn link_rects_for_test(&self) -> Vec<Bounds<Pixels>> {
        self.link_rects(None)
    }

    /// Where every link was last painted (window points): Learn's hints
    /// press there, as a click does.
    pub fn painted_links(&self) -> Vec<Bounds<Pixels>> {
        self.link_rects(None)
    }

    /// The box the text was last painted in (window points), from its first
    /// painted line to its last.
    pub fn painted_bounds(&self) -> Option<Bounds<Pixels>> {
        let mut painted = self.lines.iter().filter_map(|l| Some((l.origin.get()?, l.layout.as_ref()?.height)));
        let (top, first) = painted.next()?;
        let bottom = painted.last().map_or(top.y + first, |(o, h)| o.y + h);
        Some(Bounds::new(top, size(self.width, bottom - top.y)))
    }

    /// Where each link of `lines` was last painted (window points), for the
    /// pointing hand over them.
    fn link_rects(&self, lines: Option<Range<usize>>) -> Vec<Bounds<Pixels>> {
        let range = lines.unwrap_or(0..self.lines.len());
        let mut rects = Vec::new();
        for line in self.lines.get(range).unwrap_or_default() {
            let (Some(origin), Some(layout)) = (line.origin.get(), &line.layout) else { continue };
            if let Some(block) = &layout.block {
                rects.extend(block.links.iter().map(|(rect, _)| Bounds::new(origin + rect.origin, rect.size)));
                continue;
            }
            let links: Vec<u32> = line
                .decorations
                .replacements
                .iter()
                .filter(|r| matches!(r.widget, Some(live_preview::Widget::Link { .. })))
                .map(|r| r.from)
                .collect();
            if links.is_empty() {
                continue;
            }
            for row in &layout.rows {
                for fragment in &row.fragments {
                    if let layout::SourceMap::Atomic { from, .. } = fragment.source
                        && links.contains(&from)
                    {
                        rects.push(Bounds::new(point(origin.x + fragment.x, origin.y + row.y), size(fragment.width, row.height)));
                    }
                }
            }
        }
        rects
    }

    /// The word (or the single other character) at `offset`, for a double
    /// click; inside an inline code span, the whole span (T3 `725573f35`).
    pub fn word_at(&self, offset: u32) -> Range<u32> {
        let text = self.text.as_str();
        let offset = (offset as usize).min(text.len());
        if let Some(span) = inline_code_at(text, offset) {
            return span.start as u32..span.end as u32;
        }
        let word = |c: char| c.is_alphanumeric() || c == '_' || c == '\'';
        let start = text[..offset].char_indices().rev().take_while(|(_, c)| word(*c)).last().map(|(i, _)| i).unwrap_or(offset);
        let end = text[offset..].char_indices().find(|(_, c)| !word(*c)).map(|(i, _)| offset + i).unwrap_or(text.len());
        match text[offset..].chars().next() {
            // Punctuation selects itself; a word's end (before a space) selects the word.
            Some(c) if !word(c) && !c.is_whitespace() => offset as u32..(offset + c.len_utf8()) as u32,
            Some(c) if start == end => offset as u32..(offset + c.len_utf8()) as u32,
            _ => start as u32..end as u32,
        }
    }

    /// The source line at `offset`, for a triple click.
    pub fn line_at(&self, offset: u32) -> Range<u32> {
        let index = self.lines.partition_point(|l| l.range.end < offset).min(self.lines.len().saturating_sub(1));
        self.lines.get(index).map(|l| l.range.clone()).unwrap_or(0..0)
    }

    /// Find's matches on line `index`; a table or callout, drawn whole in
    /// its first line's place, is filled whole when it holds one.
    fn paint_find(&self, index: usize, layout: &LineLayout, origin: gpui::Point<Pixels>, window: &mut Window) {
        let line = &self.lines[index];
        let marks = &self.find;
        if line.decorations.hidden && layout.block.is_none() {
            return;
        }
        let start = line.range.start;
        let end = match layout.block {
            Some(_) => self.lines[index + 1..].iter().take_while(|l| l.decorations.hidden).last().map_or(line.range.end, |l| l.range.end),
            None => line.range.end,
        };
        let first = marks.ranges.partition_point(|(r, _)| r.end <= start);
        let here = marks.ranges[first..].iter().take_while(|(r, _)| r.start <= end).filter(|(r, _)| r.start < end || r.start == start);
        if layout.block.is_some() {
            let (mut any, mut current) = (false, false);
            for (_, is_current) in here {
                any = true;
                current |= *is_current;
            }
            if any {
                let bounds = Bounds::new(origin, size(self.width, layout.height));
                let fill = if current { marks.current_fill } else { marks.fill };
                window.paint_quad(gpui::fill(bounds, gpui::Hsla { a: fill.a * 0.5, ..fill }));
                if current {
                    marks.current_at.set(Some(bounds));
                }
            }
            return;
        }
        for (range, current) in here {
            let (from, to) = (range.start.max(start) - start, range.end.min(end) - start);
            if from >= to {
                continue;
            }
            for (x, y, w, h) in layout.selection_rects(from, to, self.width) {
                let bounds = Bounds::new(point(origin.x + x, origin.y + y), size(w, h));
                window.paint_quad(gpui::fill(bounds, if *current { marks.current_fill } else { marks.fill }));
                if *current {
                    marks.current_at.set(Some(bounds));
                }
            }
        }
    }

    fn paint_selection(
        &self,
        line: &Line,
        layout: &LineLayout,
        origin: gpui::Point<Pixels>,
        selected: &Range<u32>,
        theme: &Theme,
        window: &mut Window,
    ) {
        let (start, end) = (line.range.start, line.range.end);
        if layout.block.is_some() {
            let cells = self.table_cells(line, layout);
            // A table selected in part: the selected text of each cell.
            let whole = cells.iter().all(|(_, _, range)| selected.start <= range.start && selected.end >= range.end);
            if !cells.is_empty() && !whole {
                for (cell, shown, range) in cells {
                    if selected.end <= range.start || selected.start >= range.end {
                        continue;
                    }
                    let raw = self.text.get(range.start as usize..).unwrap_or("");
                    let from =
                        crate::editor::blocks::cell_shown_offset(shown, raw, (selected.start.max(range.start) - range.start) as usize)
                            as u32;
                    let to =
                        crate::editor::blocks::cell_shown_offset(shown, raw, (selected.end.min(range.end) - range.start) as usize) as u32;
                    let at = origin + cell.text_origin;
                    for (x, y, w, h) in cell.layout.selection_rects(from, to, cell.cell.size.width - px(24.)) {
                        window.paint_quad(gpui::fill(Bounds::new(point(at.x + x, at.y + y), size(w, h)), theme.selection));
                    }
                }
                return;
            }
            if selected.start <= start && selected.end >= end && selected.end > start {
                window.paint_quad(gpui::fill(Bounds::new(origin, size(self.width, layout.height)), theme.selection));
            }
            return;
        }
        if selected.end <= start && !(selected.end == start && selected.start == start) || selected.start > end {
            return;
        }
        let from = selected.start.max(start) - start;
        // Past the line's end: the newline is selected too.
        let to = selected.end.min(end + 1) - start;
        if from >= to {
            return;
        }
        for (x, y, w, h) in layout.selection_rects(from, to, self.width) {
            window.paint_quad(gpui::fill(Bounds::new(point(origin.x + x, origin.y + y), size(w, h)), theme.selection));
        }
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
    /// Code-block and table actions (a reply's; `actions`).
    actions: Option<Rc<BlockActions>>,
}

impl MarkdownElement {
    pub fn new(doc: Rc<RefCell<MessageDoc>>, theme: Rc<Theme>, metrics: Metrics, width: Pixels) -> Self {
        MarkdownElement { doc, theme, metrics, width, hug: None, lines: None, actions: None }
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
    type PrepaintState = actions::ActionsPrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, ()) {
        // Laid out at the width it is given, never at the widths flex
        // layout probes with, so measuring never reshapes lines.
        let mut style = Style::default();
        if self.hug.is_none() {
            style.size.width = self.width.into();
        }
        let (doc, theme, metrics, hug, width, lines) =
            (self.doc.clone(), self.theme.clone(), self.metrics, self.hug, self.width, self.lines.clone());
        let id = window.request_measured_layout(style, move |_, _, window, _| {
            crate::message_perf::time(|| {
                crate::message_perf::timed("layout", || {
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

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> actions::ActionsPrepaint {
        self.prepaint_actions(bounds, window, cx)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint: &mut actions::ActionsPrepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let visible = window.content_mask().bounds.intersect(&bounds);
        crate::message_perf::time(|| {
            crate::message_perf::timed("paint", || {
                self.doc.borrow().paint(bounds.origin, self.lines.clone(), visible, &self.theme, window, cx)
            })
        });
        // Links show the pointing hand, as everywhere else in the app.
        for rect in self.doc.borrow().link_rects(self.lines.clone()) {
            if rect.intersects(&visible) {
                let hitbox = window.insert_hitbox(rect.intersect(&visible), HitboxBehavior::Normal);
                window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
            }
        }
        let theme = self.theme.clone();
        self.paint_actions(prepaint, &theme, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn starts(doc: &MessageDoc) -> Vec<(u32, bool, f32)> {
        doc.lines.iter().map(|l| (l.range.start, l.decorations.hidden, l.decorations.gap)).collect()
    }

    /// Tables and callouts are blocks on their first line with the rest
    /// hidden; formulas wait for layout; streaming them in gives the same.
    #[test]
    fn tables_callouts_and_formulas() {
        use crate::editor::blocks::BlockKind;
        let text =
            "| a | $b^2$ |\n| - | - |\n| 1 | 2 |\n\n> [!note] Title $t$\n> body $\\beta$\n\nInline $x^2$ here.\n\n$$\ny = 1\n$$\n\nEnd.";
        let doc = MessageDoc::new(text, false);
        let kind = |i: usize| match doc.lines[i].decorations.block.as_ref().map(|b| &b.kind) {
            Some(BlockKind::Table(t)) => format!("table {} read-only {}", t.rows.len(), t.read_only),
            Some(BlockKind::Callout(c)) => format!("callout {}", c.title),
            _ => String::new(),
        };
        assert_eq!(kind(0), "table 2 read-only true");
        assert!(doc.lines[1].decorations.hidden && doc.lines[2].decorations.hidden);
        assert_eq!(kind(4), "callout Title $t$");
        // Formulas in cells and callouts typeset with the block, as in notes.
        let formula = |d: &LineDecorations| {
            d.replacements.iter().any(|r| matches!(&r.widget, Some(live_preview::Widget::Math { source, .. }) if !source.is_empty()))
        };
        match doc.lines[0].decorations.block.as_ref().map(|b| &b.kind) {
            Some(BlockKind::Table(t)) => assert!(formula(&t.rows[0][1].1) && !formula(&t.rows[0][0].1)),
            _ => unreachable!(),
        }
        match doc.lines[4].decorations.block.as_ref().map(|b| &b.kind) {
            Some(BlockKind::Callout(c)) => assert!(formula(&c.title_decorations) && formula(&c.body[0].1)),
            _ => unreachable!(),
        }
        assert!(doc.lines[5].decorations.hidden);
        assert_eq!(doc.lines[7].formulas.len(), 1);
        assert_eq!(doc.lines[9].formulas.len(), 1);
        assert!(doc.lines[10].decorations.hidden && doc.lines[11].decorations.hidden);
        let mut streamed = MessageDoc::new("", true);
        for end in (1..=text.len()).filter(|e| text.is_char_boundary(*e)) {
            streamed.update(&text[..end], true);
        }
        streamed.update(text, false);
        assert!(streamed.lines.iter().zip(&doc.lines).all(|(a, b)| a.decorations == b.decorations && a.formulas == b.formulas));
    }

    #[test]
    fn words_and_selected_markdown() {
        let mut doc = MessageDoc::new("Some **bold** words_here, ok", false);
        assert_eq!(doc.word_at(7), 7..11);
        assert_eq!(doc.word_at(16), 14..24);
        assert_eq!(doc.word_at(24), 24..25);
        doc.set_selection(Some((13, 5)));
        assert_eq!(doc.selected_text(), Some("**bold**"));
        doc.update("Some", false);
        assert_eq!(doc.selection(), Some((4, 4)));
        assert_eq!(doc.selected_text(), None);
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
        let plain = |doc: &MessageDoc| {
            doc.lines
                .iter()
                .map(|l| (l.range.clone(), l.decorations.style.clone(), l.decorations.marks.clone(), l.decorations.hidden))
                .collect::<Vec<_>>()
        };
        assert_eq!(plain(&streamed), plain(&full));
        assert_eq!(starts(&streamed), starts(&full));
        streamed.update(text, false);
        assert!(streamed.lines.iter().zip(&full.lines).all(|(a, b)| a.decorations == b.decorations));
    }
}

/// The content of the inline code span (`` `…` ``, any run of backticks)
/// around `offset` on its line, outside fenced blocks' fences.
pub fn inline_code_at(text: &str, offset: usize) -> Option<std::ops::Range<usize>> {
    let start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let end = text[offset..].find('\n').map_or(text.len(), |i| offset + i);
    let line = &text[start..end];
    if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
        return None;
    }
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'`' {
            i += 1;
            continue;
        }
        let run = bytes[i..].iter().take_while(|b| **b == b'`').count();
        let open = i + run;
        // Its closing run: the same number of backticks.
        let mut j = open;
        let close = loop {
            let Some(k) = line[j..].find('`').map(|k| j + k) else { break None };
            let n = bytes[k..].iter().take_while(|b| **b == b'`').count();
            if n == run {
                break Some(k);
            }
            j = k + n;
        };
        let Some(close) = close else { return None };
        if start + open <= offset && offset <= start + close && close > open {
            return Some(start + open..start + close);
        }
        i = close + run;
    }
    None
}

#[cfg(test)]
mod inline_code_tests {
    use super::inline_code_at;

    #[test]
    fn finds_the_span_around_a_place() {
        let text = "Run `cargo build -p app` then `x`.";
        let at = text.find("build").unwrap();
        assert_eq!(inline_code_at(text, at).map(|r| &text[r]), Some("cargo build -p app"));
        assert_eq!(inline_code_at(text, 1), None);
        assert_eq!(inline_code_at("a ``b ` c`` d", 4).map(|r| &"a ``b ` c`` d"[r]), Some("b ` c"));
        assert_eq!(inline_code_at("```rust\nfn a()", 2), None);
    }
}
