//! Lays out one source line of a note in live preview: the line's text with
//! its hidden ranges removed and widgets inserted, styled by its marks,
//! shaped and wrapped into rows. Every fragment remembers where it came from
//! in the source, so the caret, hit-testing, selection and IME all work in
//! source offsets.
//!
//! The geometry follows the Electron editor's CSS (`src/styles.css`, the
//! `.live-editor` rules): 1.5 line height, headings 1em weight 600 with 4px
//! above and 8px below, list lines 2px above and below with a hanging indent,
//! 16px monospace code lines on the code background, 12px fence edges, inline
//! code at 0.85em with 5px of padding on each side, and tags with 2px.

use gpui_kit::gpui;
use super::theme::Theme;
use gpui::{
    Font, FontStyle, FontWeight, Hsla, Pixels, SharedString, ShapedLine, StrikethroughStyle,
    TextRun, Window, px,
};
use live_preview::{CodeLine, Decorations, LineStyle, MarkStyle, Widget};
use std::{ops::Range, rc::Rc};

/// The object replacement character stands in for a widget in display text.
const OBJECT: &str = "\u{FFFC}";

/// Where a fragment's display bytes come from in the source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceMap {
    /// Display byte `i` of the fragment is source byte `start + i`.
    Direct { start: u32 },
    /// The fragment stands for the whole source range: a widget or rendered
    /// link. The caret can sit only at its edges.
    Atomic { from: u32, to: u32 },
}

#[derive(Clone, Debug)]
pub enum FragmentKind {
    Text(ShapedLine),
    Bullet,
    /// An ordered list's number, shaped, drawn at the marker slot's left.
    Number(ShapedLine),
    Checkbox { checked: bool },
    Rule,
    /// A media embed's box (`super::media`).
    Embed(Rc<super::media::EmbedLayout>),
    /// A reminder chip (`ReminderChip`).
    Reminder(Rc<ReminderChip>),
    /// A formula (`super::math`); display math fills the line, centred.
    Math(std::sync::Arc<super::math::MathLayout>),
    /// A chat context chip (`ContextChip`).
    Chip(Rc<ContextChip>),
}

/// A context chip's shaped pieces: `.chat-chip` in src/chat/chat.css
/// (`inline-flex`, baseline-aligned, 500 .86em/1.1, padding .22em .5em, gap
/// .35em, 1px margins and border, radius 6px; the badge .8em semibold in the
/// link colour, the title at most 24ch, the scope muted).
#[derive(Debug)]
pub struct ContextChip {
    pub badge: ShapedLine,
    pub title: ShapedLine,
    pub scope: Option<ShapedLine>,
    pub live: bool,
    pub missing: bool,
    /// The chip's font size, and its text's ascent and descent.
    pub font_size: Pixels,
    pub ascent: Pixels,
    pub descent: Pixels,
}

impl ContextChip {
    pub const MARGIN: f32 = 1.;

    pub fn pad_x(&self) -> Pixels {
        self.font_size * 0.5
    }

    pub fn pad_y(&self) -> Pixels {
        self.font_size * 0.22
    }

    pub fn gap(&self) -> Pixels {
        self.font_size * 0.35
    }

    /// The box's width, border included, without the margins.
    pub fn box_width(&self) -> Pixels {
        let scope = self.scope.as_ref().map_or(px(0.), |s| self.gap() + s.width());
        px(2.) + self.pad_x() * 2. + self.badge.width() + self.gap() + self.title.width() + scope
    }

    /// The box's height: the line-height of 1.1 around the text, padding and border.
    pub fn box_height(&self) -> Pixels {
        self.font_size * 1.1 + self.pad_y() * 2. + px(2.)
    }
}

/// At most `chars` characters, with an ellipsis (`max-width: 24ch` with `text-overflow: ellipsis`).
fn ellipsized(text: &str, chars: usize) -> String {
    if text.chars().count() <= chars {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Shapes a context chip in the line's font.
fn context_chip(widget: &live_preview::ChipWidget, body: &Font, metrics: Metrics, theme: &Theme, window: &mut Window) -> ContextChip {
    let text_system = window.text_system().clone();
    let font_size = metrics.font_size * 0.86;
    let mut font = body.clone();
    font.weight = FontWeight::MEDIUM;
    font.style = FontStyle::Normal;
    let shape = |text: String, size: Pixels, weight: FontWeight, color: Hsla| {
        let mut font = font.clone();
        font.weight = weight;
        text_system.shape_line(SharedString::from(text.clone()), size, &[TextRun { len: text.len(), font, color, background_color: None, underline: None, strikethrough: None }], None)
    };
    let tint = if widget.live { theme.accent } else { theme.link };
    let id = text_system.resolve_font(&font);
    ContextChip {
        badge: shape(widget.badge.clone(), font_size * 0.8, FontWeight::SEMIBOLD, tint),
        title: shape(ellipsized(&widget.title, 24), font_size, FontWeight::MEDIUM, theme.text),
        scope: widget.scope.as_ref().map(|scope| shape(ellipsized(scope, 20), font_size, FontWeight::NORMAL, theme.muted)),
        live: widget.live,
        missing: widget.missing,
        font_size,
        ascent: text_system.ascent(id, font_size),
        descent: text_system.descent(id, font_size).abs(),
    }
}

/// A reminder chip's shaped pieces: `.note-reminder` in
/// src/notifications/notifications.css (`inline-flex`, 0.9em weight 500,
/// line-height 1.45, padding `0 6px 0 4px`, gap 3px, radius 5px, a 1px right
/// margin) with Lucide's bell at 0.95em and `.note-reminder-repeat` at 0.85em.
#[derive(Debug)]
pub struct ReminderChip {
    pub label: ShapedLine,
    pub repeat: Option<ShapedLine>,
    /// `.due`: the danger tint instead of the accent's.
    pub due: bool,
    /// The text and bell colour: the line's, since `.live-editor .cm-line
    /// span { color: inherit }` overrides the chip's accent colour.
    pub color: Hsla,
    /// The chip's font size, ascent and descent (its text sits on the line's baseline).
    pub font_size: Pixels,
    pub ascent: Pixels,
    pub descent: Pixels,
}

impl ReminderChip {
    pub const PAD_LEFT: f32 = 4.;
    pub const PAD_RIGHT: f32 = 6.;
    pub const GAP: f32 = 3.;
    pub const MARGIN_RIGHT: f32 = 1.;

    pub fn icon_size(&self) -> Pixels {
        self.font_size * 0.95
    }

    /// The box's width, without the right margin.
    pub fn box_width(&self) -> Pixels {
        let repeat = self.repeat.as_ref().map_or(px(0.), |r| r.width() + px(Self::GAP));
        px(Self::PAD_LEFT) + self.icon_size() + px(Self::GAP) + self.label.width() + repeat + px(Self::PAD_RIGHT)
    }
}

/// Painted behind text: inline code, highlights and tags.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Backdrop {
    Code,
    Highlight,
    Tag,
    /// A fold's "…" button: drawn 5px in from the fragment's left edge.
    Placeholder,
}

#[derive(Clone, Debug)]
pub struct Fragment {
    /// Left edge, relative to the line's left edge.
    pub x: Pixels,
    pub width: Pixels,
    /// Width of the text alone, without padding (`x + pad_left` is where the
    /// glyphs start).
    pub pad_left: Pixels,
    pub kind: FragmentKind,
    pub source: SourceMap,
    /// Display length in bytes (for `Direct`, also the source length).
    pub len: u32,
    pub backdrop: Option<Backdrop>,
    /// Link underline (rendered links).
    pub underline: Option<Hsla>,
    /// Font metrics of the text, for baseline placement.
    pub ascent: Pixels,
    pub descent: Pixels,
    /// For text: how it was shaped and where it starts in that shaping, so
    /// selected text can be drawn again in the selection's colour with the
    /// same glyph positions.
    pub shaping: Option<(Rc<Shaping>, u32)>,
}

/// A run of text shaped together: its text, size and runs.
#[derive(Debug)]
pub struct Shaping {
    pub text: SharedString,
    pub size: Pixels,
    pub runs: Vec<TextRun>,
}

impl Shaping {
    /// `len` bytes from `offset`, shaped again with every run in `color`.
    pub fn recolored(&self, offset: u32, len: u32, color: Hsla, window: &mut Window) -> ShapedLine {
        let runs: Vec<TextRun> = self
            .runs
            .iter()
            .map(|run| TextRun {
                color,
                strikethrough: run.strikethrough.map(|strike| StrikethroughStyle { color: Some(color), ..strike }),
                ..run.clone()
            })
            .collect();
        let shaped = window.text_system().shape_line(self.text.clone(), self.size, &runs, None);
        let (_, tail) = shaped.split_at(offset as usize);
        if (len as usize) < tail.len() { tail.split_at(len as usize).0 } else { tail }
    }
}

impl Fragment {
    /// The source range this fragment covers.
    pub fn source_range(&self) -> Range<u32> {
        match self.source {
            SourceMap::Direct { start } => start..start + self.len,
            SourceMap::Atomic { from, to } => from..to,
        }
    }

    /// The x of a source offset inside this fragment, relative to the line.
    fn x_for_source(&self, pos: u32) -> Option<Pixels> {
        match self.source {
            SourceMap::Direct { start } => {
                if pos < start || pos > start + self.len {
                    return None;
                }
                let local = (pos - start) as usize;
                let x = match &self.kind {
                    FragmentKind::Text(line) => line.x_for_index(local),
                    _ => px(0.),
                };
                Some(self.x + self.pad_left + x)
            }
            SourceMap::Atomic { from, to } => {
                if pos == from {
                    Some(self.x)
                } else if pos == to {
                    Some(self.x + self.width)
                } else {
                    None
                }
            }
        }
    }

    /// The source offset nearest to `x` (relative to the line).
    fn source_for_x(&self, x: Pixels) -> u32 {
        match self.source {
            SourceMap::Direct { start } => match &self.kind {
                FragmentKind::Text(line) => {
                    start + line.closest_index_for_x(x - self.x - self.pad_left) as u32
                }
                _ => start,
            },
            SourceMap::Atomic { from, to } => {
                if x < self.x + self.width / 2. {
                    from
                } else {
                    to
                }
            }
        }
    }
}

/// One visual row of a line.
#[derive(Clone, Debug)]
pub struct Row {
    /// Top, relative to the line's top.
    pub y: Pixels,
    pub height: Pixels,
    /// Baseline, relative to the line's top.
    pub baseline: Pixels,
    /// Where an empty row's caret goes (the row's content start).
    pub start_x: Pixels,
    pub fragments: Vec<Fragment>,
    /// Source range of the row's content.
    pub source: Range<u32>,
}

/// A laid-out source line.
#[derive(Clone, Debug)]
pub struct LineLayout {
    /// Source range of the line's text, without its newline.
    pub source: Range<u32>,
    pub height: Pixels,
    pub rows: Vec<Row>,
    pub style: LineStyle,
    /// Left edge of the text column (code lines and quotes pad it).
    pub content_left: Pixels,
    /// A block widget's layout, painted instead of rows.
    pub block: Option<Rc<super::blocks::BlockLayout>>,
    /// Reading view: where the line's box (code background, quote bar)
    /// starts, below the margins outside it.
    pub chrome_top: Pixels,
    /// The decorations' signature it was laid out for, where the editor
    /// recorded it (`LineDecorations::signature`; 0 otherwise).
    pub signature: u64,
}

/// Style for a stretch of display text.
#[derive(Clone, Debug, PartialEq)]
struct TextStyle {
    mono: bool,
    /// Font size as a fraction of the base (inline code is 0.85).
    scale: f32,
    weight: FontWeight,
    italic: bool,
    color: Hsla,
    strike: bool,
    backdrop: Option<Backdrop>,
    underline: bool,
}

/// A stretch of display content before shaping.
#[derive(Clone, Debug)]
enum Piece {
    Text {
        text: String,
        style: TextStyle,
        source: SourceMap,
    },
    Widget {
        widget: Widget,
        from: u32,
        to: u32,
    },
}

/// A chat code block's side insets.
pub const CHAT_CODE_INSET: f32 = 14.;
/// A chat code block's header strip: 6 px, a 24 px row, 6 px.
pub const CHAT_CODE_HEADER: f32 = 36.;
/// A chat code block's padding under its last line.
pub const CHAT_CODE_BOTTOM: f32 = 12.;
/// A chat code block's corners (`rounded-lg`).
pub const CHAT_CODE_RADIUS: f32 = 8.;

/// The fixed metrics of the note typography.
#[derive(Clone, Copy, Debug)]
pub struct Metrics {
    pub font_size: Pixels,
    pub line_height: Pixels,
    pub code_font_size: Pixels,
    /// Code, metadata and table-source lines (`.lp-code-line { font:
    /// 16px/1.5 }`, whatever the note's size).
    pub code_line_height: Pixels,
    /// Reading view: headings scaled as `.markdown h1`… (2em, 1.5em,
    /// 1.2em, 1em, .83em, .75em), blank lines as a paragraph's 1em margin.
    pub reading: bool,
    /// Markdown source view: everything in the monospace font (`.cm-editor
    /// { font: 14px/1.95 'SF Mono' }`).
    pub source: bool,
    /// A chat reply (with `reading`): T3 Code's `.chat-markdown` headings
    /// (20 / 18 / 16 / 14 px at line height 1.3) and code blocks (14 px
    /// insets, a header strip above the code; `message_markdown`).
    pub chat: bool,
}

impl Default for Metrics {
    fn default() -> Self {
        Metrics {
            font_size: px(16.),
            line_height: px(24.),
            code_font_size: px(16.),
            code_line_height: px(24.),
            reading: false,
            source: false,
            chat: false,
        }
    }
}

/// One line's decorations with offsets relative to the line's start, so a
/// line's layout can be reused when text above it changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineDecorations {
    pub style: LineStyle,
    pub marks: Vec<live_preview::Mark>,
    pub replacements: Vec<live_preview::Replacement>,
    /// Code-block syntax colours (`tok-*`), line-relative.
    pub tokens: Vec<(u32, u32, code_highlight::TokenClass)>,
    /// Inside a collapsed fold or a block widget: no height.
    pub hidden: bool,
    /// Semibold base text (table header cells, callout titles).
    pub strong: bool,
    /// A base text colour other than the note's (callout titles).
    pub color: Option<Hsla>,
    /// A block widget (table, callout) drawn in this line's place.
    pub block: Option<Rc<super::blocks::BlockSpec>>,
    /// What the line's embed widgets show (`super::media`).
    pub embeds: Vec<Rc<super::media::EmbedView>>,
    /// Source view colours and faces (`super::source_highlight`), line-relative.
    pub styled: Vec<(u32, u32, super::source_highlight::SpanStyle)>,
    /// The line's formulas, by their replacement's line-relative start.
    pub math: Vec<(u32, std::sync::Arc<super::math::MathLayout>)>,
    /// Reading view: the collapsed CSS margins above the line, and how
    /// much of that lies outside its box (`super::reading`).
    pub gap: f32,
    pub gap_outside: f32,
    /// A fenced code block's opening fence line (its other hidden fence
    /// line closes it): in chat, the block's header strip.
    pub fence_open: bool,
}

/// Formulas from the same source, size and colour are the same drawing
/// (`MathLayout::key`), even when the cache made the second one again.
impl PartialEq for super::math::MathLayout {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl PartialEq for super::blocks::BlockSpec {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && self.from == other.from && self.to == other.to
    }
}

impl LineDecorations {
    /// Equal for layout purposes: everything but guide anchors.
    pub fn same_layout(&self, other: &LineDecorations) -> bool {
        let (a, b) = (&self.style, &other.style);
        a.heading == b.heading
            && a.quote == b.quote
            && a.list == b.list
            && a.code == b.code
            && a.code_edge == b.code_edge
            && a.guides.len() == b.guides.len()
            && a.guides
                .iter()
                .zip(&b.guides)
                .all(|(x, y)| x.x == y.x && x.first == y.first && x.last == y.last)
            && self.marks == other.marks
            && self.replacements == other.replacements
            && self.tokens == other.tokens
            && self.styled == other.styled
            && self.hidden == other.hidden
            && self.strong == other.strong
            && self.color == other.color
            && self.block.as_ref().map(|b| b.key) == other.block.as_ref().map(|b| b.key)
            && self.embeds.iter().map(|e| e.key).eq(other.embeds.iter().map(|e| e.key))
            && self.math.iter().map(|m| (m.0, m.1.key)).eq(other.math.iter().map(|m| (m.0, m.1.key)))
            && self.gap == other.gap
            && self.gap_outside == other.gap_outside
    }

    /// A hash of everything that affects layout, with the line's text.
    pub fn signature(&self, text: &str, width: Pixels) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        text.hash(&mut h);
        f32::from(width).to_bits().hash(&mut h);
        let style = &self.style;
        style.heading.hash(&mut h);
        style.quote.hash(&mut h);
        if let Some(list) = style.list {
            (list.indent.to_bits(), list.marker_width.to_bits(), list.continuation).hash(&mut h);
        }
        style.code.map(|c| c as u8).hash(&mut h);
        style.code_edge.hash(&mut h);
        // Guide anchors (fold region names) are absolute offsets and don't
        // affect layout; leaving them out keeps lines below an edit cached.
        for guide in &style.guides {
            (guide.x.to_bits(), guide.first, guide.last).hash(&mut h);
        }
        for mark in &self.marks {
            (mark.from, mark.to).hash(&mut h);
            match &mark.style {
                MarkStyle::Tag { name } => name.hash(&mut h),
                other => std::mem::discriminant(other).hash(&mut h),
            }
        }
        for token in &self.tokens {
            token.hash(&mut h);
        }
        for (from, to, style) in &self.styled {
            (from, to, style.color, style.bold, style.italic, style.underline, style.strike).hash(&mut h);
        }
        self.hidden.hash(&mut h);
        (self.gap.to_bits(), self.gap_outside.to_bits()).hash(&mut h);
        self.strong.hash(&mut h);
        self.color.map(|c| (c.h.to_bits(), c.s.to_bits(), c.l.to_bits(), c.a.to_bits())).hash(&mut h);
        self.block.as_ref().map(|b| b.key).hash(&mut h);
        for embed in &self.embeds {
            embed.key.hash(&mut h);
        }
        for (from, math) in &self.math {
            (from, math.key).hash(&mut h);
        }
        for replacement in &self.replacements {
            (replacement.from, replacement.to).hash(&mut h);
            match &replacement.widget {
                None => 0u8.hash(&mut h),
                Some(Widget::Bullet { position, number }) => (1u8, position, number).hash(&mut h),
                Some(Widget::Checkbox { from, checked }) => (2u8, from, checked).hash(&mut h),
                Some(Widget::Link { from, label, target, tag }) => (3u8, from, label, target, tag).hash(&mut h),
                Some(Widget::Rule) => 4u8.hash(&mut h),
                // Its anchor names the fold, as a guide's does: absolute, and
                // not drawn (clicks read it from the decorations).
                Some(Widget::FoldPlaceholder { .. }) => 5u8.hash(&mut h),
                Some(Widget::Embed { target, label, wiki }) => (6u8, target, label, wiki).hash(&mut h),
                Some(Widget::Reminder { date, time, recurrence }) => (7u8, date, time, recurrence).hash(&mut h),
                Some(Widget::Math { source, display }) => (8u8, source, display).hash(&mut h),
                Some(Widget::Chip(chip)) => (9u8, chip).hash(&mut h),
            }
        }
        h.finish()
    }
}

/// Puts `widget` over the document range `range` (within one line), in place
/// of whatever decorated it: an atomic chip that never reveals its source.
pub fn replace_inline(lines: &[Range<u32>], split: &mut [LineDecorations], range: Range<u32>, widget: Widget) {
    let index = lines.partition_point(|line| line.end < range.start);
    let (Some(line), Some(decorations)) = (lines.get(index), split.get_mut(index)) else { return };
    if range.end > line.end {
        return;
    }
    let (from, to) = (range.start - line.start, range.end - line.start);
    decorations.replacements.retain(|r| r.to <= from || r.from >= to);
    decorations.marks.retain(|m| m.to <= from || m.from >= to);
    let at = decorations.replacements.partition_point(|r| r.from < from);
    decorations.replacements.insert(at, live_preview::Replacement { from, to, widget: Some(widget) });
}

/// Splits document decorations into per-line, line-relative decorations.
/// `lines` are the lines' source ranges (without newlines), in order.
pub fn split_decorations(decorations: &Decorations, lines: &[Range<u32>]) -> Vec<LineDecorations> {
    let mut result: Vec<LineDecorations> = lines
        .iter()
        .map(|line| LineDecorations {
            style: decorations.lines.get(&line.start).cloned().unwrap_or_default(),
            ..Default::default()
        })
        .collect();
    let line_of = |pos: u32| lines.partition_point(|line| line.end < pos).min(lines.len().saturating_sub(1));
    let relative_widget = |widget: &Widget, base: u32| match widget {
        Widget::Bullet { position, number } => Widget::Bullet {
            position: position.saturating_sub(base),
            number: number.clone(),
        },
        Widget::Checkbox { from, checked } => Widget::Checkbox {
            from: from.saturating_sub(base),
            checked: *checked,
        },
        Widget::Link { from, label, target, tag } => Widget::Link {
            from: from.saturating_sub(base),
            label: label.clone(),
            target: target.clone(),
            tag: tag.clone(),
        },
        Widget::Rule => Widget::Rule,
        Widget::FoldPlaceholder { anchor } => Widget::FoldPlaceholder { anchor: *anchor },
        Widget::Embed { .. } | Widget::Reminder { .. } | Widget::Math { .. } | Widget::Chip(_) => widget.clone(),
    };
    for mark in &decorations.marks {
        let (first, last) = (line_of(mark.from), line_of(mark.to.saturating_sub(1).max(mark.from)));
        for index in first..=last {
            let line = &lines[index];
            let (from, to) = (mark.from.max(line.start), mark.to.min(line.end));
            if from < to {
                result[index].marks.push(live_preview::Mark {
                    from: from - line.start,
                    to: to - line.start,
                    style: mark.style.clone(),
                });
            }
        }
    }
    for replacement in &decorations.replacements {
        let (first, last) = (
            line_of(replacement.from),
            line_of(replacement.to.saturating_sub(1).max(replacement.from)),
        );
        for index in first..=last {
            let line = &lines[index];
            let (from, to) = (replacement.from.max(line.start), replacement.to.min(line.end));
            if from <= to && (from < to || replacement.from == replacement.to) {
                result[index].replacements.push(live_preview::Replacement {
                    from: from - line.start,
                    to: to - line.start,
                    // The widget belongs to the line where it starts.
                    widget: (index == first)
                        .then(|| replacement.widget.as_ref().map(|w| relative_widget(w, line.start)))
                        .flatten(),
                });
            }
        }
    }
    result
}

/// Lays out one line (without its newline). Offsets in the result are
/// relative to the line's start.
pub fn layout_line(
    line_text: &str,
    line: &LineDecorations,
    width: Pixels,
    theme: &Theme,
    metrics: Metrics,
    window: &mut Window,
) -> LineLayout {
    let style = line.style.clone();
    let source = 0..line_text.len() as u32;
    let text = line_text;
    let decorations = line;
    if line.hidden {
        return LineLayout {
            signature: 0,
            source: source.clone(),
            height: px(0.),
            rows: vec![Row {
                y: px(0.),
                height: px(0.),
                baseline: px(0.),
                start_x: px(0.),
                fragments: Vec::new(),
                source: source.end..source.end,
            }],
            style,
            content_left: px(0.),
            block: None,
            chrome_top: px(0.),
        };
    }
    if let Some(spec) = &line.block {
        let block = super::blocks::layout_block(spec, width, theme, metrics, window);
        return LineLayout {
            signature: 0,
            source: source.clone(),
            height: block.height,
            rows: vec![Row {
                y: px(0.),
                height: block.height,
                baseline: px(0.),
                start_x: px(0.),
                fragments: Vec::new(),
                source: source.end..source.end,
            }],
            style,
            content_left: px(0.),
            block: Some(Rc::new(block)),
            chrome_top: px(0.),
        };
    }
    let mut metrics = metrics;
    if metrics.reading && metrics.chat {
        if let Some(level) = style.heading {
            // `.chat-markdown h1…h6`: 1.25rem, 1.125rem, 1rem, then 0.875rem.
            let size = match level {
                1 => 20.,
                2 => 18.,
                3 => 16.,
                _ => 14.,
            };
            metrics.font_size = px(size);
            metrics.line_height = px(size * 1.3);
        }
    } else if metrics.reading {
        if let Some(level) = style.heading {
            let (scale, line_height) = match level {
                1 => (2., 1.38),
                2 => (1.5, 1.38),
                3 => (1.2, 1.25),
                4 => (1., 1.5),
                5 => (0.83, 1.5),
                _ => (0.75, 1.5),
            };
            metrics.font_size = metrics.font_size * scale;
            metrics.line_height = metrics.font_size * line_height;
        }
    }

    // Line box: paddings and the text column, as the CSS sets them.
    // Reading view spaces blocks by their margins instead (`line.gap`).
    let (pad_top, pad_bottom) = if metrics.reading {
        (px(line.gap), px(0.))
    } else if style.heading.is_some() {
        (px(4.), px(8.))
    } else if style.list.is_some_and(|list| !list.continuation) {
        (px(2.), px(2.))
    } else {
        (px(0.), px(0.))
    };
    let code = style.code.is_some();
    let mut content_left = px(0.);
    let mut content_right = px(0.);
    if code {
        // `.chat-markdown pre { padding: 0.8rem 0.9rem }`.
        let inset = if metrics.chat { px(CHAT_CODE_INSET) } else { px(16.) };
        content_left = inset;
        content_right = inset;
    } else if style.quote && style.list.is_none() {
        content_left = px(2.) + metrics.font_size;
    }
    // Reading view's `ol { padding-left: 20px }` puts numbered items' text
    // at 20px, whatever the number's width (it hangs outside, `::marker`).
    let marker_width = |list: live_preview::ListLine| {
        let numbered = line
            .replacements
            .iter()
            .any(|r| matches!(r.widget, Some(Widget::Bullet { number: Some(_), .. })));
        if metrics.reading && (numbered || list.continuation) && list.marker_width > 20. && list.marker_width != 24. {
            20.
        } else {
            list.marker_width
        }
    };
    let (first_indent, rest_indent) = match style.list {
        Some(list) if list.continuation => {
            let at = px(list.indent + marker_width(list));
            (at, at)
        }
        Some(list) => (px(list.indent), px(list.indent + marker_width(list))),
        None => (px(0.), px(0.)),
    };
    let row_height = if code { metrics.code_line_height } else { metrics.line_height };

    // A hidden fence line is a 12px strip.
    let fully_hidden = style.code_edge
        && decorations
            .replacements
            .iter()
            .any(|r| r.from <= source.start && r.to >= source.end && r.widget.is_none());
    if fully_hidden {
        // Reading view: `.markdown pre { padding: 16px }`, below its margin.
        // Chat: the opening fence is the block's header (language, Wrap,
        // Copy), the closing one its bottom padding.
        let (top, strip) = if metrics.chat {
            (px(line.gap), px(if line.fence_open { CHAT_CODE_HEADER } else { CHAT_CODE_BOTTOM }))
        } else if metrics.reading {
            (px(line.gap), px(16.))
        } else {
            (px(0.), px(12.))
        };
        return LineLayout {
            signature: 0,
            source: source.clone(),
            height: top + strip,
            rows: vec![Row {
                y: top,
                height: strip,
                baseline: top + strip * 0.75,
                start_x: content_left,
                fragments: Vec::new(),
                source: source.end..source.end,
            }],
            style,
            content_left,
            block: None,
            chrome_top: if metrics.reading { px(line.gap_outside) } else { px(0.) },
        };
    }

    let mut base = base_style(&style, theme, metrics);
    if metrics.source {
        base.mono = true;
    }
    if line.strong {
        base.weight = FontWeight::SEMIBOLD;
    }
    if let Some(color) = line.color {
        base.color = color;
    }
    let pieces = build_pieces(text, source.clone(), line, &base, theme, metrics.reading);
    let available = (width - content_left - content_right).max(px(40.));
    // Embeds get `max-width: 100%` of the line's content box.
    let embeds = (&line.embeds[..], available - rest_indent);
    let fragments = shape_pieces(&pieces, &base, metrics, theme, embeds, &line.math, window);

    // Wrap.
    let mut rows_fragments = wrap(fragments, available, first_indent, rest_indent, line_text.len());
    if metrics.reading {
        // `li::marker` sits right-aligned against the text, its trailing
        // space between.
        for fragment in rows_fragments.iter_mut().flatten() {
            if let FragmentKind::Number(number) = &fragment.kind {
                let space = metrics.font_size * 0.28;
                fragment.pad_left = (fragment.width - number.width() - space).max(px(0.));
            }
        }
    }

    // Rows, top to bottom, with a shared baseline per row from the body font.
    let body = body_font(&base, theme);
    let text_system = window.text_system().clone();
    let body_id = text_system.resolve_font(&body);
    let body_size = if code { metrics.code_font_size } else { metrics.font_size };
    let ascent = text_system.ascent(body_id, body_size);
    // Font metrics give descent as a negative number (font units); shaped
    // lines give it positive.
    let descent = text_system.descent(body_id, body_size).abs();
    let mut rows = Vec::with_capacity(rows_fragments.len().max(1));
    let mut y = pad_top;
    for (index, mut fragments) in rows_fragments.into_iter().enumerate() {
        for fragment in &mut fragments {
            fragment.x += content_left;
        }
        let start_x = content_left + if index == 0 { first_indent } else { rest_indent };
        let source = row_source(&fragments, source.clone(), index == 0);
        // Embeds are `vertical-align: top`: a taller one deepens the row
        // below the text, which keeps its place at the top.
        let height = fragments
            .iter()
            .filter_map(|f| match &f.kind {
                FragmentKind::Embed(embed) => Some(embed.height),
                FragmentKind::Math(math) if math.display => Some(f.descent),
                _ => None,
            })
            .fold(row_height, |a, b| a.max(b));
        // Inline formulas are inline-blocks on the baseline: a tall one
        // grows the line box above and below the text's strut.
        let strut_top = (row_height - (ascent + descent)) / 2. + ascent;
        let (above, below) = fragments
            .iter()
            .filter_map(|f| match &f.kind {
                FragmentKind::Math(math) if !math.display => Some((math.ascent, math.descent)),
                _ => None,
            })
            .fold((strut_top, height - strut_top), |(a, b), (up, down)| (a.max(up), b.max(down)));
        let height = height.max(above + below);
        rows.push(Row {
            y,
            height,
            baseline: y + above,
            start_x,
            fragments,
            source,
        });
        y += height;
    }
    if rows.is_empty() {
        rows.push(Row {
            y,
            height: row_height,
            baseline: y + (row_height - (ascent + descent)) / 2. + ascent,
            start_x: content_left + first_indent,
            fragments: Vec::new(),
            source: source.end..source.end,
        });
        y += row_height;
    }
    // The last row runs to the line's end, past any trailing hidden syntax.
    if let Some(last) = rows.last_mut() {
        last.source.end = source.end;
    }
    if let Some(first) = rows.first_mut() {
        first.source.start = source.start;
    }

    LineLayout {
        signature: 0,
        source,
        height: y + pad_bottom,
        rows,
        style,
        content_left,
        block: None,
        chrome_top: if metrics.reading { px(line.gap_outside) } else { px(0.) },
    }
}

/// A row's source range from its fragments.
fn row_source(fragments: &[Fragment], line: Range<u32>, first: bool) -> Range<u32> {
    let start = fragments
        .first()
        .map(|f| f.source_range().start)
        .unwrap_or(line.start);
    let end = fragments.last().map(|f| f.source_range().end).unwrap_or(start);
    (if first { line.start } else { start })..end
}

fn base_style(style: &LineStyle, theme: &Theme, metrics: Metrics) -> TextStyle {
    TextStyle {
        mono: style.code.is_some(),
        scale: 1.,
        weight: if style.heading.is_some() {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        },
        italic: false,
        color: match (style.code, style.heading) {
            // `.cm-content { color: var(--editor-text, var(--note-text)) }`.
            _ if metrics.source => theme.source_text,
            // `.markdown pre code` takes `.markdown code`'s colour; Live
            // preview's code lines keep the note's.
            (Some(CodeLine::Code), _) if metrics.reading => theme.code_text,
            (Some(_), _) => theme.text,
            // `.live-editor .cm-line.lp-h1`, `.markdown h1`…
            // `.chat-markdown h6` is muted.
            (None, Some(6)) if metrics.chat => theme.muted,
            (None, Some(level)) => theme.heading(level),
            (None, None) => theme.text,
        },
        strike: false,
        backdrop: None,
        underline: false,
    }
}

fn body_font(base: &TextStyle, theme: &Theme) -> Font {
    let mut font = gpui::font(if base.mono {
        theme.mono_family.clone()
    } else {
        theme.body_family.clone()
    });
    font.weight = FontWeight::NORMAL;
    font
}

/// Splits the line into visible text pieces (styled by the marks over them)
/// and widgets, skipping hidden ranges.
fn build_pieces(
    text: &str,
    line: Range<u32>,
    decorations: &LineDecorations,
    base: &TextStyle,
    theme: &Theme,
    reading: bool,
) -> Vec<Piece> {
    // Replacements touching this line, in order.
    let replacements: Vec<_> = decorations
        .replacements
        .iter()
        .filter(|r| r.to > line.start && r.from < line.end || (r.from == r.to && r.from >= line.start && r.from <= line.end))
        .collect();
    // Marks over this line.
    let marks: Vec<_> = decorations
        .marks
        .iter()
        .filter(|m| m.to > line.start && m.from < line.end)
        .collect();

    // Boundaries where the style can change.
    let mut cuts: Vec<u32> = vec![line.start, line.end];
    for mark in &marks {
        cuts.push(mark.from.clamp(line.start, line.end));
        cuts.push(mark.to.clamp(line.start, line.end));
    }
    for replacement in &replacements {
        cuts.push(replacement.from.clamp(line.start, line.end));
        cuts.push(replacement.to.clamp(line.start, line.end));
    }
    for (from, to, _) in &decorations.tokens {
        cuts.push((*from).clamp(line.start, line.end));
        cuts.push((*to).clamp(line.start, line.end));
    }
    for (from, to, _) in &decorations.styled {
        cuts.push((*from).clamp(line.start, line.end));
        cuts.push((*to).clamp(line.start, line.end));
    }
    cuts.sort_unstable();
    cuts.dedup();

    let mut pieces: Vec<Piece> = Vec::new();
    let mut emitted_widgets: Vec<u32> = Vec::new();
    for window in cuts.windows(2) {
        let (from, to) = (window[0], window[1]);
        // A widget whose replacement starts here is emitted once.
        for replacement in replacements.iter().filter(|r| r.from == from) {
            if let Some(widget) = &replacement.widget
                && !emitted_widgets.contains(&replacement.from)
            {
                emitted_widgets.push(replacement.from);
                pieces.push(Piece::Widget {
                    widget: widget.clone(),
                    from: replacement.from,
                    to: replacement.to,
                });
            }
        }
        if from == to {
            continue;
        }
        if replacements.iter().any(|r| r.from <= from && r.to >= to) {
            continue;
        }
        let mut style = base.clone();
        for mark in marks.iter().filter(|m| m.from <= from && m.to >= to) {
            apply_mark(&mut style, &mark.style, theme, reading);
        }
        if let Some((_, _, class)) = decorations
            .tokens
            .iter()
            .find(|(f, t, _)| *f <= from && *t >= to)
        {
            style.color = theme.syntax(*class);
        }
        if let Some((_, _, span)) = decorations.styled.iter().find(|(f, t, _)| *f <= from && *t >= to) {
            if let Some(class) = span.color {
                style.color = theme.syntax(class);
            }
            if span.bold {
                style.weight = FontWeight::BOLD;
            }
            style.italic |= span.italic;
            style.underline |= span.underline;
            style.strike |= span.strike;
        }
        let slice = &text[from as usize..to as usize];
        // Merge with the previous piece when the style and source continue.
        if let Some(Piece::Text {
            text: previous,
            style: previous_style,
            source: SourceMap::Direct { start },
        }) = pieces.last_mut()
            && *previous_style == style
            && *start + previous.len() as u32 == from
        {
            previous.push_str(slice);
            continue;
        }
        pieces.push(Piece::Text {
            text: slice.to_owned(),
            style,
            source: SourceMap::Direct { start: from },
        });
    }
    // A widget whose replacement starts at the very end (empty range).
    for replacement in replacements.iter().filter(|r| r.from == line.end) {
        if let Some(widget) = &replacement.widget
            && !emitted_widgets.contains(&replacement.from)
        {
            pieces.push(Piece::Widget {
                widget: widget.clone(),
                from: replacement.from,
                to: replacement.to,
            });
        }
    }
    pieces
}

fn apply_mark(style: &mut TextStyle, mark: &MarkStyle, theme: &Theme, reading: bool) {
    match mark {
        // `.lp-strong`, `.markdown strong`: `color: var(--note-emphasis, inherit)`.
        MarkStyle::Strong => {
            style.weight = FontWeight::SEMIBOLD;
            if let Some(color) = theme.strong {
                style.color = color;
            }
        }
        // `var(--note-italic, var(--note-emphasis, inherit))`.
        MarkStyle::Emphasis => {
            style.italic = true;
            if let Some(color) = theme.italic {
                style.color = color;
            }
        }
        // Reading view renders a done task's text plainly, and `del` in the
        // text's colour (only `.live-editor .lp-strike` is muted).
        MarkStyle::TaskDone if reading => {}
        MarkStyle::Strike if reading => style.strike = true,
        MarkStyle::Strike | MarkStyle::TaskDone => {
            style.strike = true;
            style.color = theme.muted;
        }
        // `color: var(--note-code-text, var(--note-text)) !important`.
        // Reading view's `.markdown code { font: .85em/1.5 … }` resets the
        // weight (a heading's code isn't bold); in Live preview the
        // heading's highlight span inside the code keeps it bold.
        MarkStyle::InlineCode => {
            style.mono = true;
            style.scale = 0.85;
            style.backdrop = Some(Backdrop::Code);
            style.color = theme.code_text;
            if reading {
                style.weight = FontWeight::NORMAL;
                style.italic = false;
            }
        }
        MarkStyle::Highlight => {
            if style.backdrop.is_none() {
                style.backdrop = Some(Backdrop::Highlight);
            }
        }
        // `.live-editor .cm-line span { color: inherit }` outranks
        // `.note-tag`'s colour: tag text keeps the text colour, except in
        // Reading view, where `.note-tag` applies.
        MarkStyle::Tag { .. } => {
            style.backdrop = Some(Backdrop::Tag);
            if reading {
                style.color = theme.link;
            }
        }
        MarkStyle::Mono => {}
    }
}

fn font_for(style: &TextStyle, theme: &Theme) -> Font {
    let mut font = gpui::font(if style.mono {
        theme.mono_family.clone()
    } else {
        theme.body_family.clone()
    });
    font.weight = style.weight;
    font.style = if style.italic {
        FontStyle::Italic
    } else {
        FontStyle::Normal
    };
    font
}

/// Shapes text pieces and sizes widgets. Consecutive text pieces with the
/// same font size and no padding are shaped together, so kerning and
/// ligatures carry across style changes within a word, as in a browser.
fn shape_pieces(
    pieces: &[Piece],
    base: &TextStyle,
    metrics: Metrics,
    theme: &Theme,
    embeds: (&[Rc<super::media::EmbedView>], Pixels),
    math: &[(u32, std::sync::Arc<super::math::MathLayout>)],
    window: &mut Window,
) -> Vec<Fragment> {
    let text_system = window.text_system().clone();
    let mut fragments = Vec::new();
    let mut index = 0;
    while index < pieces.len() {
        match &pieces[index] {
            Piece::Widget { widget, from, to } => {
                fragments.push(widget_fragment(widget, *from, *to, base, metrics, theme, embeds, math, window));
                index += 1;
            }
            Piece::Text { style, .. } => {
                // A padded style (inline code, tag) is a group of its own;
                // others group while the font size stays the same.
                let padded = matches!(style.backdrop, Some(Backdrop::Code) | Some(Backdrop::Tag));
                let mut end = index + 1;
                while end < pieces.len() {
                    match &pieces[end] {
                        Piece::Text { style: next, .. }
                            if !padded
                                && next.scale == style.scale
                                && next.mono == style.mono
                                && !matches!(next.backdrop, Some(Backdrop::Code) | Some(Backdrop::Tag))
                                && same_source_kind(&pieces[index], &pieces[end]) =>
                        {
                            end += 1
                        }
                        _ => break,
                    }
                }
                // Shape the group as one line, then cut it back into fragments
                // per piece (each keeps its own source map and backdrop).
                let mut group_text = String::new();
                let mut runs = Vec::new();
                for piece in &pieces[index..end] {
                    if let Piece::Text { text, style, .. } = piece {
                        group_text.push_str(text);
                        runs.push(TextRun {
                            len: text.len(),
                            font: font_for(style, theme),
                            color: style.color,
                            background_color: None,
                            underline: None,
                            strikethrough: style.strike.then_some(StrikethroughStyle {
                                thickness: px(1.),
                                color: Some(style.color),
                            }),
                        });
                    }
                }
                let size = if style.mono && style.scale == 1. {
                    metrics.code_font_size
                } else {
                    metrics.font_size * style.scale
                };
                let shaping = Rc::new(Shaping { text: SharedString::from(group_text), size, runs });
                let shaped = text_system.shape_line(shaping.text.clone(), size, &shaping.runs, None);
                // The metrics `ShapedLine::paint` centres with.
                let (ascent, descent) = (shaped.ascent, shaped.descent);
                let pad = match style.backdrop {
                    Some(Backdrop::Code) => px(5.),
                    Some(Backdrop::Tag) => px(2.),
                    _ => px(0.),
                };
                let mut rest = shaped;
                let mut consumed = 0usize;
                for piece in &pieces[index..end] {
                    let Piece::Text {
                        text,
                        style,
                        source,
                    } = piece
                    else {
                        continue;
                    };
                    let local = text.len();
                    let (head, tail) = if consumed + local < rest.len() + consumed {
                        rest.split_at(local)
                    } else {
                        (rest.clone(), ShapedLine::default())
                    };
                    consumed += local;
                    rest = tail;
                    let width = head.width() + pad * 2.;
                    let start = consumed as u32 - local as u32;
                    fragments.push(Fragment {
                        x: px(0.),
                        width,
                        pad_left: pad,
                        kind: FragmentKind::Text(head),
                        source: *source,
                        len: local as u32,
                        backdrop: style.backdrop,
                        underline: style.underline.then_some(style.color),
                        ascent,
                        descent,
                        shaping: Some((shaping.clone(), start)),
                    });
                }
                index = end;
            }
        }
    }
    fragments
}

fn same_source_kind(a: &Piece, b: &Piece) -> bool {
    matches!(
        (a, b),
        (
            Piece::Text { source: SourceMap::Direct { .. }, .. },
            Piece::Text { source: SourceMap::Direct { .. }, .. }
        )
    )
}

/// Shapes a reminder chip (`reminderChip` in src/reminders/render.ts): its
/// label is `reminderLabel` for now, so it reads "Today 9:00 PM" and turns to
/// the danger colour once due.
fn reminder_chip(date: &str, time: &str, recurrence: Option<&str>, base: &TextStyle, body: &Font, metrics: Metrics, theme: &Theme, window: &mut Window) -> ReminderChip {
    let now = note_model::js_date::JsDate::new(
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64),
        note_model::js_date::Zone::Local,
    );
    let label = note_model::reminders::reminder_label(date, time, now);
    // Reading view (`renderReminders`) keeps the chip's own colours.
    let color = if !metrics.reading { base.color } else if label.due { theme.danger } else { theme.accent };
    let repeat_color = if metrics.reading { theme.ui_muted } else { color };
    let text_system = window.text_system().clone();
    let mut font = body.clone();
    font.weight = FontWeight::MEDIUM;
    let font_size = metrics.font_size * 0.9;
    let id = text_system.resolve_font(&font);
    let shape = |text: String, size: Pixels, color: Hsla| {
        text_system.shape_line(
            SharedString::from(text.clone()),
            size,
            &[TextRun { len: text.len(), font: font.clone(), color, background_color: None, underline: None, strikethrough: None }],
            None,
        )
    };
    ReminderChip {
        label: shape(label.text, font_size, color),
        repeat: recurrence.map(|rule| shape(format!("↻ {rule}"), font_size * 0.85, repeat_color)),
        due: label.due,
        color,
        font_size,
        ascent: text_system.ascent(id, font_size),
        descent: text_system.descent(id, font_size).abs(),
    }
}

#[allow(clippy::too_many_arguments)]
fn widget_fragment(
    widget: &Widget,
    from: u32,
    to: u32,
    base: &TextStyle,
    metrics: Metrics,
    theme: &Theme,
    (embeds, embed_width): (&[Rc<super::media::EmbedView>], Pixels),
    math: &[(u32, std::sync::Arc<super::math::MathLayout>)],
    window: &mut Window,
) -> Fragment {
    let text_system = window.text_system().clone();
    let body = font_for(base, theme);
    let body_id = text_system.resolve_font(&body);
    let ascent = text_system.ascent(body_id, metrics.font_size);
    let descent = text_system.descent(body_id, metrics.font_size).abs();
    let atomic = SourceMap::Atomic { from, to };
    let blank = |kind, width| Fragment {
        x: px(0.),
        width,
        pad_left: px(0.),
        kind,
        source: atomic,
        len: OBJECT.len() as u32,
        backdrop: None,
        underline: None,
        ascent,
        descent,
        shaping: None,
    };
    match widget {
        // The marker slot's width is the line's list marker width; the
        // wrapper fixes it up (`marker_slot`), as the slot is set by CSS.
        Widget::Bullet { number: None, .. } => blank(FragmentKind::Bullet, px(0.)),
        Widget::Bullet {
            number: Some(number),
            ..
        } => {
            let mut font = body.clone();
            font.features = gpui::FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]));
            let shaped = text_system.shape_line(
                SharedString::from(number.clone()),
                metrics.font_size,
                &[TextRun {
                    len: number.len(),
                    font,
                    // `color: inherit` wins over `.lp-list-number`'s muted.
                    color: base.color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
                None,
            );
            blank(FragmentKind::Number(shaped), px(0.))
        }
        Widget::Checkbox { checked, .. } => blank(FragmentKind::Checkbox { checked: *checked }, px(24.)),
        Widget::Rule => blank(FragmentKind::Rule, px(0.)),
        Widget::Reminder { date, time, recurrence } => {
            let chip = reminder_chip(date, time, recurrence.as_deref(), base, &body, metrics, theme, window);
            let width = chip.box_width() + px(ReminderChip::MARGIN_RIGHT);
            blank(FragmentKind::Reminder(Rc::new(chip)), width)
        }
        Widget::Math { display, .. } => match math.iter().find(|m| m.0 == from) {
            Some((_, layout)) => {
                if *display {
                    // `.math-display`: a block across the line.
                    let mut fragment = blank(FragmentKind::Math(layout.clone()), embed_width.max(layout.width));
                    fragment.ascent = px(0.);
                    fragment.descent = layout.block_height(metrics.font_size);
                    fragment
                } else {
                    let mut fragment = blank(FragmentKind::Math(layout.clone()), layout.width);
                    fragment.ascent = layout.ascent;
                    fragment.descent = layout.descent;
                    fragment
                }
            }
            None => blank(FragmentKind::Text(ShapedLine::default()), px(0.)),
        },
        Widget::Embed { .. } => match embeds.iter().find(|e| e.from == from) {
            Some(view) => {
                let embed = super::media::layout_embed(view, embed_width, theme, metrics, window);
                let width = embed.width;
                blank(FragmentKind::Embed(Rc::new(embed)), width)
            }
            // Without a media source: an empty atom.
            None => blank(FragmentKind::Text(ShapedLine::default()), px(0.)),
        },
        Widget::Chip(widget) => {
            let chip = context_chip(widget, &body, metrics, theme, window);
            let width = chip.box_width() + px(ContextChip::MARGIN * 2.);
            blank(FragmentKind::Chip(Rc::new(chip)), width)
        }
        Widget::FoldPlaceholder { .. } => {
            let shaped = text_system.shape_line(
                SharedString::from("…"),
                metrics.font_size,
                &[TextRun {
                    len: "…".len(),
                    font: body.clone(),
                    color: theme.link,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
                None,
            );
            // `margin-left: 5px; padding: 0 5px`: the margin is space before
            // the tinted box (`pad_left` covers margin and padding).
            Fragment {
                x: px(0.),
                width: shaped.width() + px(15.),
                pad_left: px(10.),
                len: "…".len() as u32,
                kind: FragmentKind::Text(shaped),
                source: atomic,
                backdrop: Some(Backdrop::Placeholder),
                underline: None,
                ascent,
                descent,
                shaping: None,
            }
        }
        Widget::Link { label, tag, .. } => {
            let mut font = body.clone();
            font.weight = base.weight;
            let shaping = Shaping {
                text: SharedString::from(label.clone()),
                size: metrics.font_size,
                runs: vec![TextRun {
                    len: label.len(),
                    font,
                    color: theme.link,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
            };
            let shaped = text_system.shape_line(shaping.text.clone(), shaping.size, &shaping.runs, None);
            let pad = if tag.is_some() { px(2.) } else { px(0.) };
            Fragment {
                x: px(0.),
                width: shaped.width() + pad * 2.,
                pad_left: pad,
                len: label.len() as u32,
                kind: FragmentKind::Text(shaped),
                source: atomic,
                backdrop: tag.is_some().then_some(Backdrop::Tag),
                underline: tag.is_none().then_some(theme.link),
                ascent,
                descent,
                shaping: Some((Rc::new(shaping), 0)),
            }
        }
    }
}

/// Greedy wrapping at Unicode line-break opportunities (UAX #14), breaking
/// inside a word only when it can't fit (`overflow-wrap: anywhere`). The
/// first row starts at `first_indent`, later rows at `rest_indent` (the
/// list's hanging indent). Trailing spaces may hang past the edge, as in CSS.
fn wrap(
    mut fragments: Vec<Fragment>,
    width: Pixels,
    first_indent: Pixels,
    rest_indent: Pixels,
    _line_len: usize,
) -> Vec<Vec<Fragment>> {
    // Marker widgets take the slot between the indent and the text column.
    let slot = rest_indent - first_indent;
    for fragment in &mut fragments {
        if matches!(fragment.kind, FragmentKind::Bullet | FragmentKind::Number(_))
            && fragment.width == px(0.)
        {
            fragment.width = slot.max(px(20.));
        }
        if matches!(fragment.kind, FragmentKind::Rule) {
            fragment.width = (width - first_indent).max(px(1.));
        }
    }

    let mut rows: Vec<Vec<Fragment>> = Vec::new();
    let mut row: Vec<Fragment> = Vec::new();
    let mut x = first_indent;
    let mut limit = width;
    let mut queue: std::collections::VecDeque<Fragment> = fragments.into();

    while let Some(mut fragment) = queue.pop_front() {
        let room = limit - x;
        if fragment.width <= room || !splittable(&fragment) && row.is_empty() {
            fragment.x = x;
            x += fragment.width;
            row.push(fragment);
            continue;
        }
        if !splittable(&fragment) {
            rows.push(std::mem::take(&mut row));
            x = rest_indent;
            limit = width;
            queue.push_front(fragment);
            continue;
        }
        // Find the last break opportunity that fits in this fragment.
        let FragmentKind::Text(line) = &fragment.kind else {
            unreachable!()
        };
        let text = line.text.clone();
        let available = room - fragment.pad_left;
        let mut split = None;
        for (index, _) in unicode_linebreak::linebreaks(&text) {
            if index >= text.len() {
                break;
            }
            // Measure without the spaces before the break, which may hang.
            let trimmed = text[..index].trim_end_matches([' ', '\t']).len();
            if line.x_for_index(trimmed) <= available {
                split = Some(index);
            } else {
                break;
            }
        }
        if split.is_none() && row.iter().all(|f| matches!(f.kind, FragmentKind::Bullet | FragmentKind::Number(_) | FragmentKind::Checkbox { .. })) {
            // Nothing fits and the row has no text yet: break inside the
            // word at the last character that fits, keeping at least one.
            let mut index = line.closest_index_for_x(available).min(text.len());
            while index > 0 && !text.is_char_boundary(index) {
                index -= 1;
            }
            if line.x_for_index(index) > available {
                index = text[..index].char_indices().last().map(|(i, _)| i).unwrap_or(0);
            }
            if index == 0 {
                index = text.chars().next().map(char::len_utf8).unwrap_or(text.len());
            }
            split = Some(index);
        }
        match split {
            Some(index) if index > 0 && index < text.len() => {
                let (head, tail) = split_fragment(&fragment, index);
                let mut head = head;
                head.x = x;
                row.push(head);
                rows.push(std::mem::take(&mut row));
                x = rest_indent;
                limit = width;
                queue.push_front(tail);
            }
            _ => {
                // Doesn't fit at all here: move the fragment to the next row,
                // breaking where the text allows it. Between styled pieces
                // there may be no break opportunity (`, \`code`), so back
                // up to the last one in the row, as a browser would.
                if row.is_empty() {
                    fragment.x = x;
                    x += fragment.width;
                    row.push(fragment);
                } else {
                    let carried = carry_to_break(&mut row, &fragment);
                    rows.push(std::mem::take(&mut row));
                    x = rest_indent;
                    limit = width;
                    queue.push_front(fragment);
                    for piece in carried.into_iter().rev() {
                        queue.push_front(piece);
                    }
                }
            }
        }
    }
    if !row.is_empty() || rows.is_empty() {
        rows.push(row);
    }
    rows
}

/// A fragment's text for line breaking: shaped text, or an object
/// replacement character for widgets (breakable around, as inline-blocks).
fn break_text(fragment: &Fragment) -> &str {
    match &fragment.kind {
        FragmentKind::Text(line) => &line.text,
        _ => OBJECT,
    }
}

/// Whether the line may break between `before` and `after` (UAX #14 on a
/// window around the boundary).
fn break_between(before: &str, after: &str) -> bool {
    let start = before.char_indices().rev().nth(7).map_or(0, |(i, _)| i);
    let end = after.char_indices().nth(8).map_or(after.len(), |(i, _)| i);
    let joined = format!("{}{}", &before[start..], &after[..end]);
    let at = before.len() - start;
    unicode_linebreak::linebreaks(&joined).any(|(index, _)| index == at)
}

/// When `next` can't start a row after `row`'s last fragment, takes off the
/// row's tail back to the last break opportunity and returns it (in order)
/// for the next row. Markers at the row's start stay; with no opportunity
/// at all, nothing is taken (the row breaks at the boundary anyway).
fn carry_to_break(row: &mut Vec<Fragment>, next: &Fragment) -> Vec<Fragment> {
    let Some(last) = row.last() else { return Vec::new() };
    if break_between(break_text(last), break_text(next)) {
        return Vec::new();
    }
    let is_marker = |f: &Fragment| matches!(f.kind, FragmentKind::Bullet | FragmentKind::Number(_) | FragmentKind::Checkbox { .. });
    for j in (0..row.len()).rev() {
        if is_marker(&row[j]) {
            break;
        }
        // An opportunity inside fragment `j`.
        if let FragmentKind::Text(line) = &row[j].kind {
            let text = line.text.to_string();
            let inside = unicode_linebreak::linebreaks(&text)
                .map(|(index, _)| index)
                .filter(|&index| index > 0 && index < text.len())
                .last();
            if let Some(index) = inside {
                let mut tail = row.split_off(j);
                let fragment = tail.remove(0);
                let (head, rest) = split_fragment(&fragment, index);
                row.push(head);
                let mut carried = vec![rest];
                carried.extend(tail);
                return carried;
            }
        }
        // Or at the boundary before it.
        if j > 0 && !is_marker(&row[j - 1]) && break_between(break_text(&row[j - 1]), break_text(&row[j])) {
            return row.split_off(j);
        }
    }
    Vec::new()
}

fn splittable(fragment: &Fragment) -> bool {
    matches!(&fragment.kind, FragmentKind::Text(line) if line.text.len() > 1)
}

/// Splits a text fragment at display byte `index`.
fn split_fragment(fragment: &Fragment, index: usize) -> (Fragment, Fragment) {
    let FragmentKind::Text(line) = &fragment.kind else {
        unreachable!()
    };
    let (left, right) = line.split_at(index);
    let pad = fragment.pad_left;
    let head = Fragment {
        width: left.width() + pad,
        kind: FragmentKind::Text(left),
        len: index as u32,
        source: match fragment.source {
            SourceMap::Direct { start } => SourceMap::Direct { start },
            atomic => atomic,
        },
        ..fragment.clone()
    };
    let tail = Fragment {
        x: px(0.),
        width: right.width() + pad,
        pad_left: px(0.),
        len: fragment.len - index as u32,
        kind: FragmentKind::Text(right),
        source: match fragment.source {
            SourceMap::Direct { start } => SourceMap::Direct {
                start: start + index as u32,
            },
            atomic => atomic,
        },
        shaping: fragment.shaping.clone().map(|(shaping, start)| (shaping, start + index as u32)),
        ..fragment.clone()
    };
    (head, tail)
}

impl LineLayout {
    /// The row showing source offset `pos`, preferring the later row at a
    /// soft wrap (where the caret sits at the start of the next row).
    pub fn row_for_source(&self, pos: u32) -> usize {
        let mut found = 0;
        for (index, row) in self.rows.iter().enumerate() {
            if pos >= row.source.start {
                found = index;
            }
        }
        found
    }

    /// The caret position for `pos`: its row and x, relative to the line.
    pub fn caret(&self, pos: u32) -> (usize, Pixels) {
        let index = self.row_for_source(pos);
        let row = &self.rows[index];
        for fragment in &row.fragments {
            if let Some(x) = fragment.x_for_source(pos) {
                return (index, x);
            }
        }
        // Inside hidden syntax or past the content: the nearest edge.
        let x = row
            .fragments
            .iter()
            .filter(|f| f.source_range().end <= pos)
            .map(|f| f.x + f.width)
            .last()
            .unwrap_or(row.start_x);
        (index, x)
    }

    /// The source offset at a point relative to the line's top-left.
    pub fn source_at(&self, x: Pixels, y: Pixels) -> u32 {
        let row = self
            .rows
            .iter()
            .find(|row| y < row.y + row.height)
            .unwrap_or_else(|| self.rows.last().expect("a line has a row"));
        let Some(first) = row.fragments.first() else {
            return row.source.end;
        };
        if x <= first.x {
            // Left of the text: the first position after a marker widget.
            return match first.kind {
                FragmentKind::Bullet | FragmentKind::Number(_) | FragmentKind::Checkbox { .. } => {
                    first.source_range().end
                }
                _ => first.source_for_x(x),
            };
        }
        for fragment in &row.fragments {
            if x < fragment.x + fragment.width {
                return fragment.source_for_x(x);
            }
        }
        let last = row.fragments.last().expect("checked above");
        if std::ptr::eq(row, self.rows.last().expect("a line has a row")) {
            row.source.end
        } else {
            last.source_range().end
        }
    }

    /// Selection rectangles (relative to the line) for the source range
    /// `from..to`; `through_end` extends the last row to `line_right` when
    /// the selection continues onto the next line.
    pub fn selection_rects(
        &self,
        from: u32,
        to: u32,
        line_right: Pixels,
    ) -> Vec<(Pixels, Pixels, Pixels, Pixels)> {
        let through_end = to > self.source.end;
        let mut rects = Vec::new();
        for (index, row) in self.rows.iter().enumerate() {
            let last_row = index + 1 == self.rows.len();
            let row_end = if last_row { self.source.end } else { row.source.end };
            if to < row.source.start || from > row_end || (from == to) {
                continue;
            }
            // A range starting at a wrapped row's end starts on the next
            // row. (A rendered link split over rows maps each part to its
            // whole source, so the `)` after one starts where the first
            // part's row ends: its bracket tint ran from there to the
            // margin, November 14, 2026.)
            if !last_row && from >= row_end && from > row.source.start {
                continue;
            }
            let start = from.max(row.source.start);
            let end = to.min(row_end);
            let (_, x0) = self.caret_in_row(index, start);
            let (_, mut x1) = self.caret_in_row(index, end);
            if last_row && through_end {
                // The line break's sliver, inside the text column.
                x1 = (x1.max(x0) + px(6.)).min(line_right.max(x1.max(x0)));
            } else if !last_row && to > row_end {
                x1 = line_right.max(x1);
            }
            if x1 > x0 {
                rects.push((x0, row.y, x1 - x0, row.height));
            }
        }
        rects
    }

    fn caret_in_row(&self, index: usize, pos: u32) -> (usize, Pixels) {
        let row = &self.rows[index];
        for fragment in &row.fragments {
            if let Some(x) = fragment.x_for_source(pos) {
                return (index, x);
            }
        }
        let x = row
            .fragments
            .iter()
            .filter(|f| f.source_range().end <= pos)
            .map(|f| f.x + f.width)
            .last()
            .unwrap_or(row.start_x);
        (index, x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fragment(source: SourceMap, x: f32, width: f32, len: u32) -> Fragment {
        Fragment { x: px(x), width: px(width), pad_left: px(0.), kind: FragmentKind::Bullet, source, len, backdrop: None, underline: None, ascent: px(0.), descent: px(0.), shaping: None }
    }

    fn row(y: f32, source: Range<u32>, fragments: Vec<Fragment>) -> Row {
        Row { y: px(y), height: px(24.), baseline: px(y + 18.), start_x: px(20.), fragments, source }
    }

    #[test]
    fn a_range_after_a_link_split_over_rows_stays_on_its_row() {
        // `(` at 0, a rendered link over 1..10 wrapped onto two rows, `)` at
        // 10: each part of the link stands for its whole source (as Meditations'
        // book note laid it out, November 14, 2026).
        let link = |x, width| fragment(SourceMap::Atomic { from: 1, to: 10 }, x, width, 9);
        let layout = LineLayout {
            source: 0..11,
            height: px(48.),
            rows: vec![
                row(0., 0..10, vec![fragment(SourceMap::Atomic { from: 0, to: 1 }, 400., 6., 1), link(406., 40.)]),
                row(24., 1..11, vec![link(20., 100.), fragment(SourceMap::Atomic { from: 10, to: 11 }, 120., 6., 1)]),
            ],
            style: LineStyle::default(),
            content_left: px(0.),
            block: None,
            chrome_top: px(0.),
            signature: 0,
        };
        // The `)`'s tint: on the second row only, not from the first row's end to the margin.
        assert_eq!(layout.selection_rects(10, 11, px(494.)), vec![(px(120.), px(24.), px(6.), px(24.))]);
        // The `(`'s, and the link's own range over both rows.
        assert_eq!(layout.selection_rects(0, 1, px(494.)), vec![(px(400.), px(0.), px(6.), px(24.))]);
        assert_eq!(layout.selection_rects(1, 10, px(494.)), vec![(px(406.), px(0.), px(40.), px(24.)), (px(20.), px(24.), px(100.), px(24.))]);
        // A selection on through the line break ends inside the text column.
        assert_eq!(layout.selection_rects(10, 12, px(130.)), vec![(px(120.), px(24.), px(10.), px(24.))]);
    }
}
