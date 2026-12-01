//! Drawing the code editor (`src/code/editor/view.ts`, `code.css`): only the
//! rows on screen, each one shaped run of token colours (tabs expanded),
//! line numbers in a 56 px gutter that scrolls only vertically, selections,
//! problems, find matches and the matching bracket under the text, carets
//! over it. Positions are monospace arithmetic (column × character width),
//! never asked of the text system, so a frame lists quads and glyphs and
//! does no layout work beyond the visible rows. Rows far wider than the
//! view are shaped only over their visible columns.

use super::editor::{CONTENT_LEFT, CodeEditor, Drag, EditorEvent, Metrics, Unit};
use super::popups::{HoverBlock, kind_letter};
use code_model::Selection;
use code_syntax::Color as Role;
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::palette::Var;
use std::ops::Range;

/// `--code-font`'s size and the rows' height.
const FONT_SIZE: f32 = 13.;
const LINE_HEIGHT: f32 = 20.;

/// `color-mix(in srgb, a <t>, b)`.
pub fn mix_srgb(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b) = (Rgba::from(a), Rgba::from(b));
    Hsla::from(Rgba { r: a.r * t + b.r * (1. - t), g: a.g * t + b.g * (1. - t), b: a.b * t + b.b * (1. - t), a: a.a * t + b.a * (1. - t) })
}

/// The theme's colours for code.
#[derive(Clone)]
pub struct Palette {
    pub surface: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub caret: Hsla,
    pub selection: Hsla,
    pub danger: Hsla,
    pub warning: Hsla,
    pub accent: Hsla,
    pub punctuation: Hsla,
    pub comment: Hsla,
    pub keyword: Hsla,
    pub string: Hsla,
    pub operator: Hsla,
    pub number: Hsla,
    pub function: Hsla,
    pub name: Hsla,
    pub scrollbar: Hsla,
    pub family: SharedString,
}

impl Palette {
    pub fn current(cx: &App) -> Palette {
        let c = crate::appearance::colors(cx);
        Palette {
            surface: c[Var::NoteSurface],
            text: c[Var::NoteText],
            muted: c[Var::NoteMuted],
            caret: c[Var::NoteCaret],
            selection: c[Var::Selection],
            danger: c[Var::Danger],
            warning: c[Var::Warning],
            accent: c[Var::Accent],
            punctuation: mix_srgb(c[Var::NoteText], c[Var::NoteSurface], 0.7),
            comment: c.syntax_comment(),
            keyword: c[Var::SyntaxKeyword],
            string: c[Var::SyntaxString],
            operator: c[Var::SyntaxOperator],
            number: c[Var::SyntaxNumber],
            function: c[Var::SyntaxFunction],
            name: c[Var::SyntaxName],
            scrollbar: c[Var::Scrollbar],
            family: SharedString::from(crate::code::MONO),
        }
    }

    pub fn role(&self, role: Role) -> Hsla {
        match role {
            Role::Text => self.text,
            Role::Comment => self.comment,
            Role::Keyword => self.keyword,
            Role::String => self.string,
            Role::Operator => self.operator,
            Role::Number => self.number,
            Role::Function => self.function,
            Role::Name => self.name,
            Role::Punctuation => self.punctuation,
            Role::Danger => self.danger,
        }
    }
}

pub struct CodeElement {
    pub editor: Entity<CodeEditor>,
}

/// A coloured span of a row's drawn text (bytes of the expanded line).
#[derive(Clone, Copy)]
struct Span {
    start: usize,
    end: usize,
    color: Hsla,
    italic: bool,
    strike: bool,
}

/// What a problem looks like under its text.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    /// A wavy underline.
    Wave,
    /// Three dots under the start (a hint).
    Dots,
}

pub struct Prepainted {
    hitbox: Hitbox,
    palette: Palette,
    metrics: Metrics,
    /// Visible rows: where each starts on screen and its shaped text.
    rows: Vec<(Point<Pixels>, ShapedLine)>,
    numbers: Vec<(Point<Pixels>, ShapedLine)>,
    /// Full-width bands behind the rows (the cursor's line), gutter included.
    bands: Vec<(Bounds<Pixels>, Hsla)>,
    /// Indent guides: 1 px lines.
    guides: Vec<(Bounds<Pixels>, Hsla)>,
    under: Vec<(Bounds<Pixels>, Hsla, Option<Hsla>)>,
    squiggles: Vec<(Bounds<Pixels>, Hsla, Mark)>,
    composition: Vec<Bounds<Pixels>>,
    carets: Vec<Bounds<Pixels>>,
    caret_color: Hsla,
    /// The gutter's fold arrows: where, and whether the region is folded.
    chevrons: Vec<(Bounds<Pixels>, bool, Hsla)>,
    /// The ⋯ after a folded line, and the line.
    fold_pills: Vec<(Bounds<Pixels>, usize)>,
    pill_text: Vec<(Point<Pixels>, ShapedLine)>,
    /// The scrollbar's track (when it scrolls) and its marks.
    track: Option<Bounds<Pixels>>,
    marks: Vec<(Bounds<Pixels>, Hsla)>,
    /// Thumbs and their colours; painted under the marks.
    thumbs: Vec<(Bounds<Pixels>, Hsla)>,
}

impl IntoElement for CodeElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

fn font(family: &SharedString, italic: bool) -> Font {
    let mut font = gpui_kit::font(family.clone());
    if italic {
        font.style = FontStyle::Italic;
    }
    font
}

/// A row's text as drawn: tabs expanded to the next tab stop, and the byte
/// offset in the drawn text of each byte of the line (for token runs).
fn expand(line: &str, tab: usize) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(line.len());
    let mut map = Vec::with_capacity(line.len() + 1);
    let mut column = 0;
    for ch in line.chars() {
        for _ in 0..ch.len_utf8() {
            map.push(out.len());
        }
        if ch == '\t' {
            let width = tab - column % tab;
            out.extend(std::iter::repeat_n(' ', width));
            column += width;
        } else {
            out.push(ch);
            column += 1;
        }
    }
    map.push(out.len());
    (out, map)
}

/// The scrollbar's width on the right: marks and the thumb.
pub const TRACK: f32 = 12.;
/// The margin above and below a grown editor's rows.
pub const GROW_PADDING: f32 = 8.;

/// A line's indentation in display columns; `None` when it's blank.
fn indent_of(rope: &ropey::Rope, line: usize, tab: usize) -> Option<usize> {
    let text = code_model::Text::line(rope, line);
    let trimmed = text.trim_start();
    (!trimmed.is_empty()).then(|| code_model::movement::display_column(&text, text.len() - trimmed.len(), tab))
}

/// The indentation guides a line shows: its own, or for a blank line the
/// smaller of its neighbours' (so guides run through blank lines in a block).
fn guide_indent(rope: &ropey::Rope, line: usize, tab: usize) -> usize {
    if let Some(indent) = indent_of(rope, line, tab) {
        return indent;
    }
    let lines = rope.len_lines();
    let above = (line.saturating_sub(200)..line).rev().find_map(|r| indent_of(rope, r, tab)).unwrap_or(0);
    let below = (line + 1..(line + 200).min(lines)).find_map(|r| indent_of(rope, r, tab)).unwrap_or(0);
    above.min(below)
}

/// Whether a line opens an indented block (a fold arrow shows).
fn opens_block(rope: &ropey::Rope, line: usize, tab: usize) -> bool {
    let Some(indent) = indent_of(rope, line, tab) else { return false };
    let lines = rope.len_lines();
    (line + 1..(line + 50).min(lines)).find_map(|r| indent_of(rope, r, tab)).is_some_and(|next| next > indent)
}

impl Element for CodeElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepainted;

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
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        // Grown (a cell, a block in a page): as tall as its rows.
        let editor = self.editor.read(cx);
        if editor.features.grow {
            let lh = editor.metrics.map_or(px(LINE_HEIGHT), |m| m.line_height);
            let rows = editor.display().row_count(editor.rope()).max(editor.features.min_rows).max(1);
            style.size.height = (lh * rows as f32 + px(GROW_PADDING * 2.)).into();
        }
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Prepainted {
        let palette = Palette::current(cx);
        let focused = self.editor.read(cx).focus_handle.is_focused(window);
        // The font's metrics, measured as the view measures them ('x' × 100).
        let metrics = match self.editor.read(cx).metrics {
            Some(metrics) => metrics,
            None => {
                let run = TextRun {
                    len: 100,
                    font: font(&palette.family, false),
                    color: palette.text,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let width = window.text_system().shape_line("x".repeat(100).into(), px(FONT_SIZE), &[run], None).width / 100.;
                Metrics { font_size: px(FONT_SIZE), line_height: px(LINE_HEIGHT), char_width: width }
            }
        };
        let wrap_setting = crate::appearance::settings(cx).code_word_wrap;
        let pair = self.editor.update(cx, |editor, cx| {
            editor.metrics = Some(metrics);
            editor.bounds = bounds;
            editor.wrap = editor.features.wrap.unwrap_or(wrap_setting);
            if editor.autoscroll {
                editor.autoscroll = false;
                editor.reveal_head(cx);
            }
            let max = editor.max_scroll();
            editor.scroll.y = editor.scroll.y.clamp(px(0.), max.y);
            editor.scroll.x = editor.scroll.x.clamp(px(0.), max.x.max(px(0.)));
            editor.schedule_find_refresh(cx);
            editor.bracket_pair(cx)
        });
        let (lh, cw) = (metrics.line_height, metrics.char_width);
        let (scroll, rope, tab, document, features, gutter, wrapping, indent_step) = {
            let editor = self.editor.read(cx);
            let indent = editor.indent(cx);
            (
                editor.scroll,
                editor.rope().clone(),
                editor.tab_size(cx),
                editor.document.clone(),
                editor.features,
                editor.gutter(),
                editor.wrap_columns().is_some(),
                indent.size.max(1),
            )
        };
        // Grown editors keep a margin above and below their rows.
        let pad = if features.grow { px(GROW_PADDING) } else { px(0.) };
        let height = bounds.size.height;
        // The rows on screen, with a margin.
        let (visible, row_count) = {
            let editor = self.editor.read(cx);
            let map = editor.display();
            let count = map.row_count(&rope);
            let first = ((f32::from(scroll.y) / f32::from(lh)).floor() as isize - 2).max(0) as usize;
            let last = (((f32::from(scroll.y + height) / f32::from(lh)).ceil() as usize) + 2).min(count);
            ((first..last).map(|r| (r, map.row(&rope, r))).collect::<Vec<_>>(), count)
        };
        let (start, end) = match (visible.first(), visible.last()) {
            (Some((_, a)), Some((_, b))) => (rope.line_to_byte(a.line), code_model::Text::line_end(&rope, b.line)),
            _ => (0, 0),
        };
        let tokens = if !features.colors { Vec::new() } else { document.update(cx, |document, cx| document.tokens(start, end, cx)) };
        let origin = point(bounds.left() + px(gutter + CONTENT_LEFT) - scroll.x, bounds.top() + pad - scroll.y);
        let row_top = |index: usize| origin.y + lh * index as f32;
        // Columns on screen, with a margin; wider rows are cut to these.
        let visible_from = (f32::from(scroll.x) / f32::from(cw)).floor().max(0.) as usize;
        let visible_to = visible_from + (f32::from(bounds.size.width) / f32::from(cw)).ceil() as usize + 8;
        let first_column = visible_from.saturating_sub(8);

        // Faded (unused) and struck-through (deprecated) code.
        let decorations: Vec<(usize, usize, bool)> = if !features.language {
            Vec::new()
        } else {
            document
                .read(cx)
                .problems
                .iter()
                .filter(|p| (p.unnecessary || p.deprecated) && p.end >= start && p.start <= end)
                .map(|p| (p.start, p.end, p.deprecated))
                .collect()
        };

        let mut rows = Vec::new();
        let mut widest = 0;
        let mut t = 0;
        let mut line_cache: Option<(usize, String, String, Vec<usize>)> = None;
        let mut fold_pills = Vec::new();
        let mut pill_text = Vec::new();
        let editor_folds: Vec<usize> = self.editor.read(cx).folds.iter().map(|f| f.start).collect();
        for &(index, row) in &visible {
            if line_cache.as_ref().is_none_or(|c| c.0 != row.line) {
                let text: String = code_model::Text::line(&rope, row.line).into_owned();
                let (display, map) = expand(&text, tab);
                line_cache = Some((row.line, text, display, map));
            }
            let (_, text, display, map) = line_cache.as_ref().expect("filled above");
            let line_start = rope.line_to_byte(row.line);
            let (seg_from, seg_to) = (map[row.start.min(text.len())], map[row.end.min(text.len())]);
            let base_column = display[..seg_from].chars().count();
            let columns = display.chars().count();
            widest = widest.max(columns);
            // Cut to the visible columns (only unwrapped rows get that wide).
            let (cut_from, cut_to) = if !wrapping && (columns > visible_to + 64 || first_column > 64) {
                let to_byte = |column: usize| display.char_indices().nth(column).map_or(display.len(), |(at, _)| at);
                (to_byte(first_column.min(columns)).max(seg_from), to_byte(visible_to.min(columns)).min(seg_to))
            } else {
                (seg_from, seg_to)
            };
            let x_column = row.indent + display[..cut_from].chars().count() - base_column;
            while t < tokens.len() && tokens[t].end <= line_start {
                t += 1;
            }
            let mut spans: Vec<Span> = Vec::new();
            let mut at = cut_from;
            let plain_span = |from: usize, to: usize| Span { start: from, end: to, color: palette.text, italic: false, strike: false };
            let mut k = t;
            while k < tokens.len() && tokens[k].start < line_start + text.len() {
                let token = &tokens[k];
                let from = map[token.start.saturating_sub(line_start).min(text.len())].clamp(cut_from, cut_to);
                let to = map[(token.end - line_start).min(text.len())].clamp(cut_from, cut_to);
                if from > at {
                    spans.push(plain_span(at, from));
                    at = from;
                }
                if to > at {
                    spans.push(Span {
                        start: at,
                        end: to,
                        color: palette.role(token.style.color),
                        italic: token.style.italic,
                        strike: false,
                    });
                    at = to;
                }
                k += 1;
            }
            if cut_to > at {
                spans.push(plain_span(at, cut_to));
            }
            for &(d_start, d_end, deprecated) in &decorations {
                if d_end <= line_start || d_start >= line_start + text.len().max(1) {
                    continue;
                }
                let from = map[d_start.saturating_sub(line_start).min(text.len())].clamp(cut_from, cut_to);
                let to = map[(d_end.saturating_sub(line_start)).min(text.len())].clamp(cut_from, cut_to);
                if to <= from {
                    continue;
                }
                let mut next = Vec::with_capacity(spans.len() + 2);
                for span in spans {
                    if span.end <= from || span.start >= to {
                        next.push(span);
                        continue;
                    }
                    if span.start < from {
                        next.push(Span { end: from, ..span });
                    }
                    let mid = Span { start: span.start.max(from), end: span.end.min(to), ..span };
                    next.push(if deprecated { Span { strike: true, ..mid } } else { Span { color: mid.color.opacity(0.5), ..mid } });
                    if span.end > to {
                        next.push(Span { start: to, ..span });
                    }
                }
                spans = next;
            }
            let runs: Vec<TextRun> = spans
                .iter()
                .filter(|s| s.end > s.start)
                .map(|s| TextRun {
                    len: s.end - s.start,
                    font: font(&palette.family, s.italic),
                    color: s.color,
                    background_color: None,
                    underline: None,
                    strikethrough: s.strike.then(|| StrikethroughStyle { thickness: px(1.), color: Some(s.color) }),
                })
                .collect();
            let x = origin.x + cw * x_column as f32;
            let y = row_top(index);
            let slice = &display[cut_from..cut_to];
            if !slice.is_empty() {
                let shaped = window.text_system().shape_line(SharedString::from(slice.to_owned()), metrics.font_size, &runs, None);
                rows.push((point(x, y), shaped));
            }
            // A folded line ends in a ⋯ that opens it.
            let last_of_line = row.end >= text.len();
            if last_of_line && editor_folds.contains(&(line_start + text.len())) {
                let after = origin.x + cw * (row.indent + display[seg_from..].chars().count() + 1) as f32;
                let label = "⋯";
                let run = TextRun {
                    len: label.len(),
                    font: font(&palette.family, false),
                    color: palette.muted,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = window.text_system().shape_line(label.into(), metrics.font_size, &[run], None);
                let pill = Bounds::new(point(after, y + px(3.)), size(cw * 3., lh - px(6.)));
                pill_text.push((point(after + (pill.size.width - shaped.width) / 2., y), shaped));
                fold_pills.push((pill, row.line));
            }
        }

        let (selections, primary) = {
            let editor = self.editor.read(cx);
            (editor.selections(), editor.primary())
        };
        let gutter_hover = self.editor.read(cx).gutter_hover;
        // Line numbers (first rows of lines): the rows with a cursor are bright.
        let active: std::collections::HashSet<usize> = selections.iter().map(|s| rope.byte_to_line(s.head.min(rope.len_bytes()))).collect();
        let mut numbers = Vec::new();
        let mut chevrons = Vec::new();
        for &(index, row) in visible.iter().filter(|_| features.gutter()) {
            if !row.first() {
                continue;
            }
            let label = (row.line + 1).to_string();
            let color = if active.contains(&row.line) { palette.text } else { palette.muted.opacity(0.75) };
            let run = TextRun {
                len: label.len(),
                font: font(&palette.family, false),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let shaped = window.text_system().shape_line(label.into(), metrics.font_size, &[run], None);
            // Right-aligned, 16 px before the gutter's edge (the fold arrows' room).
            let x = bounds.left() + px(gutter - 16.) - shaped.width;
            if features.line_numbers {
                numbers.push((point(x, row_top(index)), shaped));
            }
            let folded = editor_folds.contains(&code_model::Text::line_end(&rope, row.line));
            if features.folding && (folded || (gutter_hover && features.colors && opens_block(&rope, row.line, tab))) {
                let b = Bounds::new(point(bounds.left() + px(gutter - 13.), row_top(index) + (lh - px(10.)) / 2.), size(px(10.), px(10.)));
                chevrons.push((b, folded, if folded { palette.text.opacity(0.8) } else { palette.muted }));
            }
        }

        let editor = self.editor.read(cx);
        let map = editor.display();
        let x_of = |offset: usize| map.x_of(&rope, offset, tab);
        let first_row = visible.first().map_or(0, |v| v.0);
        let last_row = visible.last().map_or(0, |v| v.0);
        // The rectangles covering `from..to`, one per row on screen.
        let rect = |from: usize, to: usize, line_breaks: bool| -> Vec<Bounds<Pixels>> {
            let (from, to) = (from.min(rope.len_bytes()), to.min(rope.len_bytes()));
            let (a, b) = (map.row_of(&rope, from), map.row_of(&rope, to));
            // A range ending at the very start of a row doesn't reach into it.
            let b_row = map.row(&rope, b);
            let b = if b > a && rope.line_to_byte(b_row.line) + b_row.start == to { b - 1 } else { b };
            let mut rects = Vec::new();
            for index in a.max(first_row)..=b.min(last_row) {
                let row = map.row(&rope, index);
                let row_start = rope.line_to_byte(row.line) + row.start;
                let row_end = rope.line_to_byte(row.line) + row.end;
                // Nothing of a later row that the range only reaches the start of.
                if index > a && to <= row_start {
                    continue;
                }
                let left = if index == a { x_of(from) } else { row.indent };
                let row_end_x = x_of(row_end).max(row.indent);
                let ends_line = index + 1 >= map.row_count(&rope) || map.row(&rope, index + 1).line != row.line;
                // The range ends inside this row, or runs on past its end (a
                // whole line selected takes its line break too).
                let right = if to >= row_start && to <= row_end { x_of(to) } else { row_end_x + (line_breaks && ends_line) as usize };
                let width = (right as f32 - left as f32).max(0.5);
                rects.push(Bounds::new(point(origin.x + cw * left as f32, row_top(index)), size(cw * width, lh)));
            }
            rects
        };

        // The cursor's line: a faint band across the editor, gutter included.
        let mut bands = Vec::new();
        let band = mix_srgb(palette.text, palette.surface, 0.045);
        let mut banded = std::collections::HashSet::new();
        for s in selections.iter().filter(|s| s.is_empty() && features.current_line) {
            let index = map.row_of(&rope, s.head);
            if index >= first_row && index <= last_row && banded.insert(index) {
                bands.push((Bounds::new(point(bounds.left(), row_top(index)), size(bounds.size.width, lh)), band));
            }
        }

        // Indent guides, the block around the cursor's brighter.
        let mut guides = Vec::new();
        let guide = mix_srgb(palette.text, palette.surface, 0.1);
        let guide_active = mix_srgb(palette.text, palette.surface, 0.28);
        let cursor_line = rope.byte_to_line(primary.head.min(rope.len_bytes()));
        let active_guide = {
            let own = guide_indent(&rope, cursor_line, tab);
            let header = opens_block(&rope, cursor_line, tab) && indent_of(&rope, cursor_line, tab).is_some();
            let column = if header { Some(own) } else { own.checked_sub(indent_step).map(|c| c - c % indent_step) };
            column.map(|column| {
                // The rows around the cursor indented past the guide.
                let inside = |r: usize| indent_of(&rope, r, tab).is_none_or(|i| i > column);
                let mut top = if header { cursor_line + 1 } else { cursor_line };
                while top > 0 && cursor_line.saturating_sub(top) < 5000 && inside(top - 1) {
                    top -= 1;
                }
                let mut bottom = if header { cursor_line + 1 } else { cursor_line };
                let lines = rope.len_lines();
                while bottom + 1 < lines && bottom - cursor_line < 5000 && inside(bottom + 1) {
                    bottom += 1;
                }
                // Trailing blank lines aren't part of the block.
                while bottom > top && indent_of(&rope, bottom, tab).is_none() {
                    bottom -= 1;
                }
                (column, top, bottom)
            })
        };
        if features.indent_guides {
            let mut cached: Option<(usize, usize)> = None;
            for &(index, row) in &visible {
                let indent = match cached {
                    Some((line, indent)) if line == row.line => indent,
                    _ => {
                        let indent = guide_indent(&rope, row.line, tab);
                        cached = Some((row.line, indent));
                        indent
                    }
                };
                // One guide per level of indentation, at the level's column.
                let limit = if row.first() { indent } else { indent.min(row.indent) };
                let mut level = 0;
                while level < limit {
                    let is_active = active_guide.is_some_and(|(c, top, bottom)| c == level && row.line >= top && row.line <= bottom);
                    let x = origin.x + cw * level as f32;
                    guides.push((Bounds::new(point(x, row_top(index)), size(px(1.), lh)), if is_active { guide_active } else { guide }));
                    level += indent_step;
                }
            }
        }

        let mut under = Vec::new();
        let mut squiggles = Vec::new();
        let doc = document.read(cx);
        for problem in doc.problems.iter().filter(|_| features.language) {
            if problem.end < start || problem.start > end {
                continue;
            }
            let (color, mark) = match problem.severity {
                code_lsp::Severity::Error => (palette.danger, Some(Mark::Wave)),
                code_lsp::Severity::Warning => (palette.warning, Some(Mark::Wave)),
                code_lsp::Severity::Info => (palette.accent, Some(Mark::Wave)),
                // Unused code is faded instead; other hints get three dots.
                code_lsp::Severity::Hint if problem.unnecessary || problem.deprecated => (palette.muted, None),
                code_lsp::Severity::Hint => (palette.muted, Some(Mark::Dots)),
            };
            let Some(mark) = mark else { continue };
            // An empty range marks the character after it (or before, at a line's end).
            let (from, to) = if problem.end > problem.start {
                (problem.start, problem.end)
            } else {
                let next = code_model::movement::char_right(&rope, problem.start);
                if next > problem.start && rope.byte(problem.start) != b'\n' {
                    (problem.start, next)
                } else {
                    (code_model::movement::char_left(&rope, problem.start), problem.start)
                }
            };
            for r in rect(from, to, false) {
                squiggles.push((r, color, mark));
            }
        }
        // An editor showing these only while focused, unfocused: none of them.
        let quiet = features.focus_only && !focused;
        // Other places the word at the cursor (or the selected text) appears.
        let occurrences = if quiet {
            Vec::new()
        } else {
            let needle = if primary.is_empty() {
                let word = code_model::movement::word_at(&rope, primary.head);
                let text = rope.byte_slice(word.clone()).to_string();
                (!text.is_empty() && text.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$')).then_some((text, true))
            } else if selections.len() == 1
                && primary.end() - primary.start() <= 200
                && rope.byte_to_line(primary.start()) == rope.byte_to_line(primary.end())
            {
                let text = rope.byte_slice(primary.start()..primary.end()).to_string();
                (!text.trim().is_empty()).then_some((text, false))
            } else {
                None
            };
            let mut found = Vec::new();
            if let Some((needle, whole)) = needle.filter(|_| end > start && features.occurrences) {
                let window = rope.byte_slice(start..end).to_string();
                let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
                for (at, _) in window.match_indices(needle.as_str()).take(500) {
                    let (a, b) = (start + at, start + at + needle.len());
                    if whole
                        && (window[..at].chars().next_back().is_some_and(is_word)
                            || window[at + needle.len()..].chars().next().is_some_and(is_word))
                    {
                        continue;
                    }
                    if primary.is_empty() || a != primary.start() {
                        found.push((a, b));
                    }
                }
                // A word that appears only where the cursor is isn't marked.
                if primary.is_empty() && found.len() <= 1 {
                    found.clear();
                }
            }
            found
        };
        let occurrence = mix_srgb(palette.text, palette.surface, 0.12);
        for (a, b) in occurrences {
            for r in rect(a, b, false) {
                under.push((r, occurrence, None));
            }
        }
        let vim_matches = editor.vim_highlight_in(start, end).into_iter();
        for ((from, to), current) in editor.find_matches_in(start, end).into_iter().chain(vim_matches) {
            let tint = super::find::mix(palette.warning, if current { 0.5 } else { 0.28 });
            for r in rect(from, to, false) {
                under.push((r, tint, current.then_some(palette.warning)));
            }
        }
        if let Some((a, b)) = pair.filter(|_| !quiet) {
            for at in [a, b] {
                for r in rect(at, at + 1, false) {
                    under.push((r, super::find::mix(palette.accent, 0.24), Some(super::find::mix(palette.accent, 0.55))));
                }
            }
        }
        let selection_color = if focused { palette.selection } else { palette.selection.opacity(0.6) };
        for s in selections.iter().filter(|_| !quiet) {
            if !s.is_empty() {
                for r in rect(s.start(), s.end(), true) {
                    under.push((r, selection_color, None));
                }
            }
        }
        let composition = editor.marked.as_ref().map(|m| rect(m.start, m.end, false)).unwrap_or_default();
        // Carets: 2 px; blinking while focused, dim when not (`.cursor`).
        let mut carets = Vec::new();
        // Vim's block (a grapheme wide, see-through) or underline replaces
        // the carets in normal, visual and replace modes (`super::vim`).
        let vim_cursor = editor.vim_cursor();
        if let Some((pos, end, shape)) = vim_cursor.filter(|_| !quiet && (!focused || editor.cursor_visible)) {
            let index = map.row_of(&rope, pos);
            if index >= first_row && index <= last_row {
                let x = x_of(pos);
                let width = cw * (x_of(end).saturating_sub(x).max(1)) as f32;
                let rect = crate::vim_mode::cursor_rect(shape, point(origin.x + cw * x as f32, row_top(index)), width, lh, px(2.));
                carets.push(rect);
            }
        }
        if !quiet && (!focused || editor.cursor_visible) && vim_cursor.is_none() {
            for s in &selections {
                let index = map.row_of(&rope, s.head);
                if index < first_row || index > last_row {
                    continue;
                }
                let x = x_of(s.head);
                carets.push(Bounds::new(point(origin.x + cw * x as f32, row_top(index)), size(px(2.), lh)));
            }
        }
        let caret_color = if focused { palette.caret } else { palette.caret.opacity(0.35) };
        let caret_color = if vim_cursor.is_some_and(|(_, _, shape)| shape == editor_core::vim::CursorShape::Block) {
            caret_color.opacity(if focused { 0.45 } else { 0.2 })
        } else {
            caret_color
        };
        // The scrollbar: a track with the problems, find matches and cursors
        // marked along the whole file, over a faint thumb that never hides them.
        let mut thumbs = Vec::new();
        let mut marks = Vec::new();
        let max = editor.max_scroll();
        let track = (max.y > px(0.) && features.scrollbars)
            .then(|| Bounds::new(point(bounds.right() - px(TRACK), bounds.top()), size(px(TRACK), height)));
        if let Some(track) = track {
            // The thumb's scale: the whole scroll range is the track.
            let scale = f32::from(height) / f32::from(max.y + height);
            let y_of = |offset: usize| track.top() + lh * (map.row_of(&rope, offset) as f32 * scale);
            let mark_h = px(2.).max(lh * scale);
            let _ = row_count;
            for problem in doc
                .problems
                .iter()
                .filter(|p| features.language && matches!(p.severity, code_lsp::Severity::Error | code_lsp::Severity::Warning))
                .take(2000)
            {
                let color = if problem.severity == code_lsp::Severity::Error { palette.danger } else { palette.warning };
                marks.push((Bounds::new(point(track.right() - px(5.), y_of(problem.start)), size(px(4.), mark_h)), color));
            }
            for &(a, _) in editor.find.matches.iter().take(2000) {
                marks.push((Bounds::new(point(track.left() + px(2.), y_of(a)), size(px(4.), mark_h)), palette.warning.opacity(0.8)));
            }
            for s in &selections {
                marks.push((Bounds::new(point(track.left(), y_of(s.head)), size(track.size.width, px(2.))), palette.text.opacity(0.45)));
            }
            let total_h = max.y + height;
            let thumb = (height * (height / total_h)).max(px(24.));
            let top = bounds.top() + (height - thumb) * (scroll.y / max.y);
            thumbs.push((
                Bounds::new(point(track.left() + px(1.), top + px(2.)), size(px(TRACK - 2.), thumb - px(4.))),
                palette.scrollbar.opacity(0.6),
            ));
        }
        if max.x > px(0.) && features.scrollbars {
            let width = bounds.size.width - px(gutter) - px(TRACK);
            let total_w = max.x + width;
            let thumb = (width * (width / total_w)).max(px(24.));
            let left = bounds.left() + px(gutter) + (width - thumb) * (scroll.x / max.x);
            thumbs.push((Bounds::new(point(left, bounds.bottom() - px(10.)), size(thumb, px(8.))), palette.scrollbar));
        }
        drop(map);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let widest_now = widest;
        self.editor.update(cx, |editor, _| {
            editor.widest = editor.widest.max(widest_now);
            editor.fold_pills = fold_pills.clone();
        });
        Prepainted {
            hitbox,
            palette,
            metrics,
            rows,
            numbers,
            bands,
            guides,
            under,
            squiggles,
            composition,
            carets,
            caret_color,
            chevrons,
            fold_pills,
            pill_text,
            track,
            marks,
            thumbs,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepainted: &mut Prepainted,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.editor.read(cx).focus_handle.clone();
        window.handle_input(&focus_handle, ElementInputHandler::new(bounds, self.editor.clone()), cx);
        let (gutter_width, grow) = {
            let editor = self.editor.read(cx);
            (editor.gutter(), editor.features.grow)
        };
        let content = Bounds::new(
            point(bounds.left() + px(gutter_width), bounds.top()),
            size(bounds.size.width - px(gutter_width), bounds.size.height),
        );
        window.set_cursor_style(CursorStyle::IBeam, &prepainted.hitbox);
        let palette = prepainted.palette.clone();
        let lh = prepainted.metrics.line_height;
        window.paint_quad(fill(bounds, palette.surface));
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (rect, color) in &prepainted.bands {
                window.paint_quad(fill(*rect, *color));
            }
        });
        window.with_content_mask(Some(ContentMask { bounds: content }), |window| {
            for (rect, color) in &prepainted.guides {
                window.paint_quad(fill(*rect, *color));
            }
            for (rect, color, border) in &prepainted.under {
                match border {
                    Some(border) => window.paint_quad(quad(*rect, px(2.), *color, px(1.), *border, Default::default())),
                    None => window.paint_quad(quad(*rect, px(2.), *color, px(0.), transparent_black(), Default::default())),
                }
            }
            for (rect, color, mark) in &prepainted.squiggles {
                match mark {
                    Mark::Wave => paint_wave(*rect, *color, window),
                    Mark::Dots => {
                        for i in 0..3 {
                            let at = point(rect.left() + px(1. + 3. * i as f32), rect.bottom() - px(2.5));
                            window.paint_quad(quad(
                                Bounds::new(at, size(px(1.6), px(1.6))),
                                px(0.8),
                                *color,
                                px(0.),
                                transparent_black(),
                                Default::default(),
                            ));
                        }
                    }
                }
            }
            for (origin, line) in &prepainted.rows {
                let _ = line.paint(*origin, lh, TextAlign::Left, None, window, cx);
            }
            for (pill, _) in &prepainted.fold_pills {
                window.paint_quad(quad(
                    *pill,
                    px(4.),
                    mix_srgb(palette.text, palette.surface, 0.1),
                    px(0.),
                    transparent_black(),
                    Default::default(),
                ));
            }
            for (origin, line) in &prepainted.pill_text {
                let _ = line.paint(*origin, lh, TextAlign::Left, None, window, cx);
            }
            for rect in &prepainted.composition {
                window
                    .paint_quad(fill(Bounds::new(point(rect.left(), rect.bottom() - px(1.)), size(rect.size.width, px(1.))), palette.text));
            }
            for caret in &prepainted.carets {
                window.paint_quad(fill(*caret, prepainted.caret_color));
            }
        });
        let gutter = Bounds::new(bounds.origin, size(px(gutter_width), bounds.size.height));
        window.with_content_mask(Some(ContentMask { bounds: gutter }), |window| {
            for (origin, line) in &prepainted.numbers {
                let _ = line.paint(*origin, lh, TextAlign::Left, None, window, cx);
            }
            for (b, folded, color) in &prepainted.chevrons {
                paint_chevron(*b, *folded, *color, window);
            }
        });
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (thumb, color) in &prepainted.thumbs {
                window.paint_quad(quad(*thumb, px(3.), *color, px(0.), transparent_black(), Default::default()));
            }
            for (rect, color) in &prepainted.marks {
                window.paint_quad(fill(*rect, *color));
            }
        });

        // Pointer input.
        let editor = self.editor.clone();
        let hitbox = prepainted.hitbox.clone();
        let track = prepainted.track;
        window.on_mouse_event({
            let (editor, hitbox) = (editor.clone(), hitbox.clone());
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && event.button == MouseButton::Left && hitbox.is_hovered(window) {
                    editor.update(cx, |editor, cx| {
                        if let Some(axis) = editor.scrollbar_at(event.position, track) {
                            editor.start_scrollbar_drag(axis, event.position, cx);
                        } else {
                            editor.mouse_down(event, window, cx);
                        }
                    });
                    cx.stop_propagation();
                }
            }
        });
        window.on_mouse_event({
            let (editor, hitbox) = (editor.clone(), hitbox.clone());
            move |event: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && event.pressed_button == Some(MouseButton::Left) {
                    editor.update(cx, |editor, cx| {
                        if editor.scrollbar_drag.is_some() {
                            editor.scrollbar_dragged(event.position, cx);
                        } else {
                            editor.mouse_drag(event.position, event.modifiers, cx);
                        }
                    });
                }
                if phase == DispatchPhase::Bubble && event.pressed_button.is_none() {
                    let inside = hitbox.is_hovered(window);
                    editor.update(cx, |editor, cx| {
                        let in_gutter = inside && editor.features.gutter() && event.position.x < editor.bounds.left() + px(editor.gutter());
                        if in_gutter != editor.gutter_hover {
                            editor.gutter_hover = in_gutter;
                            cx.notify();
                        }
                        if editor.hover.contains(event.position) {
                            editor.hover.pointer = Some(event.position);
                            editor.hover.grace = None;
                            return;
                        }
                        let over_text = inside && !in_gutter && event.position.x < editor.bounds.right() - px(TRACK);
                        // Away from every editor with nothing showing or coming: nothing to do.
                        if !over_text && !editor.hover.visible() && editor.hover.task.is_none() {
                            return;
                        }
                        editor.pointer_moved(event.position, over_text, cx);
                    });
                }
            }
        });
        window.on_mouse_event({
            let editor = editor.clone();
            move |_: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    editor.update(cx, |editor, cx| {
                        let had = editor.drag.take().is_some() || editor.scrollbar_drag.take().is_some();
                        if had {
                            cx.notify();
                        }
                    });
                }
            }
        });
        window.on_mouse_event({
            let editor = editor.clone();
            move |event: &ScrollWheelEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                    let delta = event.delta.pixel_delta(lh);
                    // Grown editors don't scroll up and down: the page around them does.
                    if grow && (delta.y.abs() >= delta.x.abs() && !event.modifiers.shift) {
                        return;
                    }
                    editor.update(cx, |editor, cx| {
                        if editor.hover.contains(event.position) {
                            return;
                        }
                        // ⇧-scroll scrolls sideways, as a mouse wheel does on macOS.
                        let delta = if event.modifiers.shift && delta.x == px(0.) { point(delta.y, px(0.)) } else { delta };
                        editor.scroll_by(point(-delta.x, -delta.y), cx)
                    });
                    cx.stop_propagation();
                }
            }
        });
    }
}

/// A wavy underline along the bottom of `rect`: 5 px waves, 3 px tall,
/// drawn as alternating quadratic curves.
fn paint_wave(rect: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let mid = rect.bottom() - px(2.);
    let half = px(2.5);
    let lift = px(3.);
    let mut path = PathBuilder::stroke(px(1.));
    let mut x = rect.left();
    path.move_to(point(x, mid));
    let mut up = true;
    // At least one whole wave, even under a single narrow character.
    let right = rect.right().max(rect.left() + half * 2.);
    while x < right {
        let control = point(x + half / 2., if up { mid - lift } else { mid + lift });
        path.curve_to(point(x + half, mid), control);
        x += half;
        up = !up;
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// The gutter's fold arrow: pointing down (open) or right (folded).
fn paint_chevron(b: Bounds<Pixels>, folded: bool, color: Hsla, window: &mut Window) {
    let mut path = PathBuilder::stroke(px(1.3));
    let c = b.center();
    if folded {
        path.move_to(point(c.x - px(1.5), c.y - px(3.5)));
        path.line_to(point(c.x + px(2.), c.y));
        path.line_to(point(c.x - px(1.5), c.y + px(3.5)));
    } else {
        path.move_to(point(c.x - px(3.5), c.y - px(1.5)));
        path.line_to(point(c.x, c.y + px(2.)));
        path.line_to(point(c.x + px(3.5), c.y - px(1.5)));
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// Which scrollbar a press lands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Vertical,
    Horizontal,
}

impl CodeEditor {
    /// The scrollbar under a position, if any.
    fn scrollbar_at(&self, position: Point<Pixels>, track: Option<Bounds<Pixels>>) -> Option<Axis> {
        if track.is_some_and(|t| t.contains(&position)) {
            return Some(Axis::Vertical);
        }
        let max = self.max_scroll();
        (max.x > px(0.) && position.y >= self.bounds.bottom() - px(12.) && position.x >= self.bounds.left() + px(self.gutter()))
            .then_some(Axis::Horizontal)
    }

    /// A press on a scrollbar: on the thumb it grabs it; on the track it
    /// jumps there first.
    fn start_scrollbar_drag(&mut self, axis: Axis, position: Point<Pixels>, cx: &mut Context<Self>) {
        let (thumb_start, thumb_len, track_start, track_len, _) = self.thumb(axis);
        let along = if axis == Axis::Vertical { position.y } else { position.x };
        let grab = if along >= thumb_start && along <= thumb_start + thumb_len {
            along - thumb_start
        } else {
            let grab = thumb_len / 2.;
            self.scroll_thumb_to(axis, along - grab, track_start, track_len, thumb_len, cx);
            grab
        };
        self.scrollbar_drag = Some((axis, grab));
        self.hover.hide();
    }

    fn scrollbar_dragged(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((axis, grab)) = self.scrollbar_drag else { return };
        let (_, thumb_len, track_start, track_len, _) = self.thumb(axis);
        let along = if axis == Axis::Vertical { position.y } else { position.x };
        self.scroll_thumb_to(axis, along - grab, track_start, track_len, thumb_len, cx);
    }

    fn scroll_thumb_to(
        &mut self,
        axis: Axis,
        thumb_start: Pixels,
        track_start: Pixels,
        track_len: Pixels,
        thumb_len: Pixels,
        cx: &mut Context<Self>,
    ) {
        let max = self.max_scroll();
        let room = (track_len - thumb_len).max(px(1.));
        let fraction = ((thumb_start - track_start) / room).clamp(0., 1.);
        match axis {
            Axis::Vertical => self.scroll.y = max.y * fraction,
            Axis::Horizontal => self.scroll.x = max.x * fraction,
        }
        cx.notify();
    }

    /// A scrollbar's thumb: start, length, the track's start and length,
    /// and the scroll range.
    fn thumb(&self, axis: Axis) -> (Pixels, Pixels, Pixels, Pixels, Pixels) {
        let max = self.max_scroll();
        match axis {
            Axis::Vertical => {
                let height = self.bounds.size.height;
                let thumb = (height * (height / (max.y + height))).max(px(24.));
                let top = self.bounds.top() + (height - thumb) * if max.y > px(0.) { self.scroll.y / max.y } else { 0. };
                (top, thumb, self.bounds.top(), height, max.y)
            }
            Axis::Horizontal => {
                let width = self.bounds.size.width - px(self.gutter()) - px(TRACK);
                let thumb = (width * (width / (max.x + width))).max(px(24.));
                let left =
                    self.bounds.left() + px(self.gutter()) + (width - thumb) * if max.x > px(0.) { self.scroll.x / max.x } else { 0. };
                (left, thumb, self.bounds.left() + px(self.gutter()), width, max.x)
            }
        }
    }

    /// Clicks: ⌘-click goes to the definition; a double click selects a
    /// word, a triple click a line (dragging extends by that unit); ⌥-click
    /// adds a cursor, ⇧-click extends the selection, ⇧⌥-drag selects a
    /// column. In the gutter, an arrow folds or opens a block and elsewhere
    /// the click selects the line.
    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        cx.emit(EditorEvent::Used);
        if let Some(&(_, line)) = self.fold_pills.iter().find(|(b, _)| b.contains(&event.position)) {
            self.toggle_fold_at(line, cx);
            return;
        }
        let rope = self.rope().clone();
        if self.features.gutter() && event.position.x < self.bounds.left() + px(self.gutter()) {
            let index = self.row_at(event.position);
            let line = self.display().row(&rope, index).line;
            if self.features.folding
                && event.position.x >= self.bounds.left() + px(self.gutter() - 16.)
                && (self.folded_at(line) || super::element::opens_block_pub(&rope, line, self.tab_size(cx)))
            {
                self.toggle_fold_at(line, cx);
                return;
            }
            let first = span(&rope, Unit::Line, code_model::Text::line_start(&rope, line));
            let selection = if event.modifiers.shift {
                let tail = self.primary().tail;
                if first.start < tail { Selection::new(tail, first.start) } else { Selection::new(tail, first.end) }
            } else {
                Selection::new(first.start, first.end)
            };
            self.set_selections(vec![selection], false, cx);
            self.drag = Some(Drag { unit: Unit::Line, first, others: Vec::new(), tail: selection.tail, column: None });
            return;
        }
        let offset = self.offset_at(event.position, cx);
        if event.modifiers.platform || event.modifiers.control {
            self.go_to_definition(offset, cx);
            return;
        }
        self.hover.hide();
        if event.modifiers.alt && event.modifiers.shift {
            let column = self.column_at(event.position);
            self.drag = Some(Drag {
                unit: Unit::Char,
                first: offset..offset,
                others: Vec::new(),
                tail: offset,
                column: Some((self.row_at(event.position), column)),
            });
            self.mouse_drag(event.position, event.modifiers, cx);
            return;
        }
        let unit = match event.click_count {
            n if n >= 3 => Unit::Line,
            2 => Unit::Word,
            _ => Unit::Char,
        };
        if unit != Unit::Char {
            let first = span(&rope, unit, offset);
            self.set_selections(vec![Selection::new(first.start, first.end)], false, cx);
            self.drag = Some(Drag { unit, first, others: Vec::new(), tail: offset, column: None });
            return;
        }
        let others = if event.modifiers.alt { self.selections() } else { Vec::new() };
        let tail = if event.modifiers.shift { self.primary().tail } else { offset };
        let mut selections = others.clone();
        selections.push(Selection::new(tail, offset));
        self.set_selections(selections, false, cx);
        self.drag = Some(Drag { unit, first: offset..offset, others, tail, column: None });
    }

    /// The display column under a position (fractional).
    fn column_at(&self, position: Point<Pixels>) -> f32 {
        let Some(metrics) = self.metrics else { return 0. };
        (f32::from(position.x - self.content_origin().x) / f32::from(metrics.char_width)).max(0.)
    }

    fn mouse_drag(&mut self, position: Point<Pixels>, _modifiers: Modifiers, cx: &mut Context<Self>) {
        self.drag_select(position, cx);
        self.drag_autoscroll(position, cx);
    }

    /// The selection a drag to `position` makes.
    fn drag_select(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.as_ref() else { return };
        let offset = self.offset_at(position, cx);
        let rope = self.rope().clone();
        let selections = if let Some((row, column)) = drag.column {
            // A column: one selection per row between the press and here.
            let (to_row, to_column) = (self.row_at(position), self.column_at(position));
            let tab = self.tab_size(cx);
            let map = self.display();
            let (a, b) = (row.min(to_row), row.max(to_row));
            let mut selections = Vec::new();
            for index in a..=b {
                let tail = map.offset_in_row(&rope, index, column, tab);
                let head = map.offset_in_row(&rope, index, to_column, tab);
                // Rows too short for the column get no cursor, unless every one is.
                if map.x_of(&rope, tail, tab) as f32 + 0.5 < column.min(to_column) && a != b {
                    continue;
                }
                selections.push(Selection::new(tail, head));
            }
            drop(map);
            if selections.is_empty() {
                selections.push(Selection::cursor(offset));
            }
            if to_row < row {
                selections.reverse();
            }
            selections
        } else {
            match drag.unit {
                Unit::Char => {
                    let mut selections = drag.others.clone();
                    selections.push(Selection::new(drag.tail, offset));
                    selections
                }
                unit => {
                    let at = span(&rope, unit, offset);
                    let first = drag.first.clone();
                    vec![if at.start < first.start { Selection::new(first.end, at.start) } else { Selection::new(first.start, at.end) }]
                }
            }
        };
        self.set_selections(selections, true, cx);
    }

    /// Dragging past the top or bottom keeps scrolling (faster the further
    /// out), extending the selection, until the pointer comes back or lets go.
    fn drag_autoscroll(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.drag_position = position;
        let outside = position.y < self.bounds.top() || position.y > self.bounds.bottom();
        if !outside {
            self.drag_scroll = None;
            return;
        }
        if self.drag_scroll.is_some() {
            return;
        }
        self.drag_scroll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(16)).await;
                let going = this
                    .update(cx, |this, cx| {
                        if this.drag.is_none() {
                            return false;
                        }
                        let p = this.drag_position;
                        let distance = if p.y < this.bounds.top() {
                            p.y - this.bounds.top()
                        } else if p.y > this.bounds.bottom() {
                            p.y - this.bounds.bottom()
                        } else {
                            return false;
                        };
                        let step = (f32::from(distance) / 3.).clamp(-60., 60.);
                        this.scroll_by(point(px(0.), px(step)), cx);
                        let clamped = point(p.x, p.y.clamp(this.bounds.top() + px(1.), this.bounds.bottom() - px(1.)));
                        this.drag_select(clamped, cx);
                        true
                    })
                    .unwrap_or(false);
                if !going {
                    let _ = this.update(cx, |this, _| this.drag_scroll = None);
                    break;
                }
            }
        }));
    }
}

/// [`opens_block`] for the editor's gutter clicks.
pub(super) fn opens_block_pub(rope: &ropey::Rope, line: usize, tab: usize) -> bool {
    opens_block(rope, line, tab)
}

/// The word or line around an offset.
fn span(rope: &ropey::Rope, unit: Unit, at: usize) -> Range<usize> {
    match unit {
        Unit::Word => code_model::movement::word_at(rope, at),
        _ => {
            let row = rope.byte_to_line(at);
            code_model::Text::line_start(rope, row)..(code_model::Text::line_end(rope, row) + 1).min(rope.len_bytes())
        }
    }
}

// The platform's text input: typing, input methods, the accent menu.

fn utf16_to_byte(rope: &ropey::Rope, units: usize) -> usize {
    let units = units.min(rope.len_utf16_cu());
    rope.char_to_byte(rope.utf16_cu_to_char(units))
}

fn byte_to_utf16(rope: &ropey::Rope, byte: usize) -> usize {
    rope.char_to_utf16_cu(rope.byte_to_char(byte.min(rope.len_bytes())))
}

impl EntityInputHandler for CodeEditor {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let rope = self.rope();
        let (start, end) = (utf16_to_byte(rope, range.start), utf16_to_byte(rope, range.end));
        *adjusted = Some(byte_to_utf16(rope, start)..byte_to_utf16(rope, end));
        Some(rope.byte_slice(start..end.max(start)).to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let primary = self.primary();
        let rope = self.rope();
        Some(UTF16Selection {
            range: byte_to_utf16(rope, primary.start())..byte_to_utf16(rope, primary.end()),
            reversed: primary.head < primary.tail,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let rope = self.rope();
        self.marked.as_ref().map(|m| byte_to_utf16(rope, m.start)..byte_to_utf16(rope, m.end))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        // Vim's normal and visual modes take no text (a key the engine
        // passed to the app, such as Space, mustn't type).
        if self.marked.is_none() && !crate::vim_mode::takes_text(self.vim.as_deref().filter(|_| crate::vim_mode::enabled(cx))) {
            return;
        }
        let range = range.map(|r| utf16_to_byte(self.rope(), r.start)..utf16_to_byte(self.rope(), r.end));
        if let Some(marked) = self.marked.take() {
            // Committing a composition: the marked text becomes `text`.
            let (start, end) = (marked.start, marked.end);
            let after = start + text.len();
            self.commit(vec![code_model::Edit { start, end, text: text.to_owned() }], vec![Selection::cursor(after)], false, cx);
            return;
        }
        let primary = self.primary();
        match range {
            Some(range) if range.start != primary.start() || range.end != primary.end() => {
                // The platform revising text around the cursor: the same
                // change at every cursor.
                let (before, after) = (primary.head.saturating_sub(range.start), range.end.saturating_sub(primary.head));
                let text = text.to_owned();
                self.replace_each(
                    |_, s| {
                        Some(super::editor::Change {
                            start: s.head.saturating_sub(before),
                            end: s.head + after,
                            text: text.clone(),
                            cursor: None,
                            anchor: None,
                        })
                    },
                    cx,
                );
            }
            _ => {
                let mut chars = text.chars();
                match (chars.next(), chars.next()) {
                    (Some(ch), None) if ch != '\n' => self.type_char(ch, cx),
                    _ => self.type_text(text, cx),
                }
            }
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.marked.is_none() && !crate::vim_mode::takes_text(self.vim.as_deref().filter(|_| crate::vim_mode::enabled(cx))) {
            return;
        }
        let range = range
            .map(|r| utf16_to_byte(self.rope(), r.start)..utf16_to_byte(self.rope(), r.end))
            .or(self.marked.clone())
            .unwrap_or_else(|| self.primary().start()..self.primary().end());
        let start = range.start;
        let cursor = match selected {
            Some(r) => {
                let (a, b) = (byte_offset(text, r.start), byte_offset(text, r.end));
                Selection::new(start + a, start + b)
            }
            None => Selection::cursor(start + text.len()),
        };
        self.commit(vec![code_model::Edit { start: range.start, end: range.end, text: text.to_owned() }], vec![cursor], false, cx);
        self.marked = (!text.is_empty()).then(|| start..start + text.len());
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let metrics = self.metrics?;
        let offset = utf16_to_byte(self.rope(), range.start);
        let (x, y) = self.offset_position(offset, cx);
        let origin = self.content_origin();
        Some(Bounds::new(point(origin.x + x, origin.y + y), size(metrics.char_width, metrics.line_height)))
    }

    fn character_index_for_point(&mut self, point: Point<Pixels>, _: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        let offset = self.offset_at(point, cx);
        Some(byte_to_utf16(self.rope(), offset))
    }

    fn accepts_text_input(&self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        // In Vim's normal mode keys are commands, so input methods stay out.
        crate::vim_mode::takes_text(self.vim.as_deref().filter(|_| crate::vim_mode::enabled(cx)))
    }
}

/// A UTF-16 offset in `text` as bytes.
fn byte_offset(text: &str, units: usize) -> usize {
    let mut count = 0;
    for (at, ch) in text.char_indices() {
        if count >= units {
            return at;
        }
        count += ch.len_utf16();
    }
    text.len()
}

// The view: the element, popups and the find bar.

/// `.code-pane .editor :is(.completion, .signature-help, .find-bar, .hover)`.
/// The design system's floating surface, which takes the pointer: the
/// wheel over a popup scrolls the popup, not the code under it.
fn popup(c: &::ui::Colors) -> Div {
    ::ui::floating_surface(c).text_size(px(12.))
}

/// A popup (completion, signature help, hover) on the window's overlay at
/// `at`, its `anchor` corner there, kept inside the window, in the floating
/// material: drawn over everything, never cut by what holds the editor (a
/// notebook cell's card).
fn float_at(widget: impl IntoElement, at: Point<Pixels>, anchor: Anchor) -> AnyElement {
    deferred(anchored().anchor(anchor).position(at).snap_to_window_with_margin(px(8.)).child(::ui::floating(widget, ::ui::radius::LG)))
        .with_priority(1)
        .into_any_element()
}

impl Render for CodeEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use ::ui::menu::ContextMenuExt as _;
        let root = self.editor_root(window, cx);
        if !self.features.chat_menu {
            return root.into_any_element();
        }
        // A right-click uses the editor, as VS Code's does: it takes the keys
        // and a notebook makes its cell the active one (`Used`) before the
        // menu's Add to chat asks. Focus alone isn't enough: the menu takes
        // it in the same frame, so the cell's focus listener never runs.
        let root = root.on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, _, window, cx| {
                window.focus(&this.focus_handle, cx);
                cx.emit(EditorEvent::Used);
            }),
        );
        let editor = cx.entity();
        root.context_menu(move |menu, _, cx| CodeEditor::context_menu(&editor, menu, cx)).into_any_element()
    }
}

impl CodeEditor {
    /// The right-click menu ([`super::EditorFeatures::chat_menu`]): Add to
    /// chat (⌘L, which the workspace answers from the pane: the selection
    /// with its file and lines, a notebook's with its cell, else the file),
    /// then the clipboard.
    fn context_menu(editor: &Entity<CodeEditor>, menu: ::ui::menu::PopupMenu, cx: &App) -> ::ui::menu::PopupMenu {
        let this = editor.read(cx);
        let selected = this.selections().iter().any(|s| !s.is_empty());
        let label = format!("{} to {}", if selected { "Add selection" } else { "Add file" }, crate::host::chat_target(cx));
        let icon = |name: &str| ::ui::menu::icon(name);
        let mut menu = menu
            .action_context(this.focus_handle.clone())
            .menu_with_icon(label, icon("message-square-plus"), Box::new(crate::host::AddToChat))
            .separator();
        if !this.features.read_only {
            menu = menu.menu_with_icon_and_disabled("Cut", icon("scissors"), Box::new(super::editor::Cut), !selected);
        }
        menu = menu.menu_with_icon_and_disabled("Copy", icon("copy"), Box::new(super::editor::Copy), !selected);
        if !this.features.read_only {
            menu = menu.menu_with_icon("Paste", icon("clipboard-paste"), Box::new(super::editor::Paste));
        }
        menu
    }

    /// The editor itself: the text, its popups and bars.
    fn editor_root(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        if self.completion.stale {
            self.refilter(cx);
        }
        // Suggestions and the parameter hint belong to the focused editor: a
        // dialog or another pane taking focus closes them (the blur listener
        // alone can miss it).
        if !self.focus_handle.is_focused(window)
            && (self.completion.session.is_some() || self.signature.active || self.signature.help.is_some())
        {
            self.completion.close();
            self.signature.close();
        }
        let c = crate::appearance::colors(cx).clone();
        let family = SharedString::from(crate::code::MONO);
        let mut context = KeyContext::new_with_defaults();
        context.add(super::editor::CONTEXT);
        if let Some(extra) = self.features.context {
            context.add(extra);
        }
        // `vim_mode == normal` (or insert, visual, …), as the note editor's.
        if let Some(vim) = self.vim.as_deref() {
            context.set("vim_mode", crate::vim_mode::context_mode(vim.mode()));
        }
        let root = div().id("code-editor").key_context(context).track_focus(&self.focus_handle).relative().overflow_hidden();
        // Grown: as tall as the text (the element says how tall), else the frame's size.
        let root = if self.features.grow { root.w_full() } else { root.size_full() };
        self.sync_vim(cx);
        // The `/` `?` `:` prompt and Vim's messages, at the editor's foot.
        let vim_line = self.vim_line(cx).map(|line| div().absolute().left_0().right_0().bottom_0().child(line));
        let mut root = Self::actions(root, cx).child(CodeElement { editor: cx.entity() }).children(vim_line);
        let Some(metrics) = self.metrics else { return root };
        // Vim's insert-mode completion menu.
        if let Some(menu) = self.vim_completion_popup(cx) {
            root = root.child(menu);
        }
        let width = f32::from(self.bounds.size.width);
        let height = f32::from(self.bounds.size.height);
        let anchor = |this: &Self, offset: usize, cx: &App| {
            let (x, y) = this.offset_position(offset, cx);
            let origin = this.content_origin();
            (f32::from(origin.x + x - this.bounds.left()), f32::from(origin.y + y - this.bounds.top()))
        };
        // Completion, under the word (above when there's no room).
        if let Some(session) = self.completion.session.as_ref().filter(|s| !s.filtered.is_empty()) {
            let (x, y) = anchor(self, session.word_start, cx);
            if y + f32::from(metrics.line_height) >= 0. && y <= height {
                let selected_index = session.filtered[session.selected];
                let doc = session.doc.as_ref().filter(|(i, _)| *i == selected_index).and_then(|(_, d)| d.clone());
                // The docs beside the list when there's room (VS Code's
                // details pane), else under it.
                let left = x.min(width - 300.).max(0.);
                let side = doc.is_some() && width - left >= 240. + 330. + 8.;
                // Below the line, or above it when there's more room there:
                // measured in the window (a notebook cell is short, the
                // window isn't), and never over the line being typed.
                let (line_top, line_bottom) =
                    (f32::from(self.bounds.top()) + y, f32::from(self.bounds.top()) + y + f32::from(metrics.line_height));
                let viewport = f32::from(window.viewport_size().height);
                let (room_below, room_above) = (viewport - line_bottom - 12., line_top - 12.);
                let content = session.filtered.len() as f32 * 22. + 6.;
                let wanted = content.min(224.) + if doc.is_some() { if side { 0. } else { 204. } } else { 0. };
                let wanted = if side { wanted.max(300.) } else { wanted };
                let below = room_below >= wanted || room_below >= room_above;
                let room = if below { room_below } else { room_above };
                let list_cap = 224f32.min(room - if doc.is_some() && !side { 84. } else { 0. }).max(50.);
                let list_height = content.min(list_cap);
                let docs_height = if doc.is_some() && !side { (room - list_height - 4.).clamp(60., 200.) } else { 0. };
                let rows = session.filtered.iter().enumerate().map(|(row, &index)| {
                    let item = &session.items[index];
                    let selected = row == session.selected;
                    let kind_color = match item.kind.unwrap_or("text") {
                        "function" | "method" | "constructor" => c[Var::SyntaxFunction],
                        "variable" | "field" | "property" | "value" | "constant" | "enum-member" | "reference" => c[Var::SyntaxName],
                        "class" | "interface" | "struct" | "enum" | "module" | "type-parameter" | "unit" => c[Var::SyntaxNumber],
                        "keyword" | "operator" => c[Var::SyntaxKeyword],
                        "snippet" | "color" | "file" | "folder" | "event" => c[Var::SyntaxString],
                        _ => c[Var::NoteMuted],
                    };
                    let (item_index, version) = (index, session.version);
                    div()
                        .id(("code-completion", row))
                        .flex()
                        .gap(px(7.))
                        .items_center()
                        .h(px(22.))
                        .px(px(6.))
                        .rounded(px(4.))
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .when(selected, |d| d.bg(super::find::mix(c[Var::Accent], 0.24)))
                        .when(!selected, |d| d.hover(|s| s.bg(c[Var::ListHover])))
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(16.))
                                .rounded(px(3.))
                                .text_color(kind_color)
                                .bg(super::find::mix(kind_color, 0.16))
                                .text_size(px(10.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .font_family(family.clone())
                                .child(kind_letter(item.kind)),
                        )
                        // The name never shrinks (it's what's being chosen); the
                        // detail beside it gives way, cut short from its end.
                        .child(
                            div()
                                .flex_none()
                                .font_family(family.clone())
                                .text_size(px(12.))
                                .when(item.deprecated, |d| d.line_through().text_color(c[Var::Muted]))
                                .child(item.label.clone()),
                        )
                        .children(item.detail.clone().map(|detail| {
                            div().flex_1().min_w_0().pl(px(14.)).flex().justify_end().child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .text_color(c[Var::Muted])
                                    .text_size(px(11.))
                                    .child(detail),
                            )
                        }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                let Some(item) = this.completion.session.as_ref().and_then(|s| s.items.get(item_index)).cloned() else {
                                    return;
                                };
                                this.accept(item, version, cx);
                            }),
                        )
                });
                let drawn = self.completion.drawn.clone();
                let widget = popup(::ui::colors(cx))
                    .id("code-completion")
                    // Wheel and clicks over the list are the list's, not the code's.
                    .occlude()
                    .relative()
                    .child(canvas(move |b, _, _| drawn.set(Some(b)), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
                    .min_w(px(240.))
                    .max_w(px(if side { (width - left - 338.).min(540.) } else { (width * 0.94).min(540.) }))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child({
                        // The list, and a thumb while it overflows (Chromium's
                        // scrollbar over `.completion-list`).
                        let scroll = self.completion.scroll.clone();
                        let content = session.filtered.len() as f32 * 22. + 6.;
                        let offset = -f32::from(scroll.offset().y);
                        let overflows = content > list_height + 0.5;
                        let thumb = overflows.then(|| {
                            // Inside the list's 3 px padding, as Chromium's track is.
                            let track = list_height - 6.;
                            let h = (track * list_height / content).max(20.);
                            let y = offset / (content - list_height) * (track - h);
                            div()
                                .absolute()
                                .top(px(3. + y.clamp(0., track - h)))
                                .right(px(3.))
                                .w(px(6.))
                                .h(px(h))
                                .rounded(px(3.))
                                .bg(c[Var::Scrollbar])
                        });
                        div()
                            .relative()
                            .child(
                                div()
                                    .id("code-completion-list")
                                    .track_scroll(&scroll)
                                    .max_h(px(list_cap))
                                    .overflow_y_scroll()
                                    .p(px(3.))
                                    .when(overflows, |d| d.pr(px(12.)))
                                    .children(rows),
                            )
                            .children(thumb)
                    });
                let docs = doc.map(|doc| {
                    let look = super::docs_view::DocLook { compact: true, signature: true, bare: false, large: false };
                    let drawn = self.completion.docs_drawn.clone();
                    popup(::ui::colors(cx))
                        .id("code-completion-docs")
                        .occlude()
                        .overflow_hidden()
                        .relative()
                        .child(canvas(move |b, _, _| drawn.set(Some(b)), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
                        .w(px(if side { 330. } else { (width * 0.94).min(480.) }))
                        .child(
                            div()
                                .id("code-completion-docs-body")
                                .track_scroll(&self.completion.docs_scroll)
                                .max_h(px(if side { 300f32.min(room).max(80.) } else { docs_height - 4. }))
                                .overflow_y_scroll()
                                .child(super::docs_view::doc_element("code-completion-doc", &doc, look, self.doc_actions(cx), cx)),
                        )
                });
                // Held at the line's edge: above, the popup's bottom sits on the line's top.
                let (at, corner) = if below {
                    (point(self.bounds.left() + px(left), px(line_bottom + 2.)), Anchor::TopLeft)
                } else {
                    (point(self.bounds.left() + px(left), px(line_top - 2.)), Anchor::BottomLeft)
                };
                root = root.child(match docs {
                    None => float_at(widget, at, corner),
                    Some(docs) => {
                        // Above, the list stays next to the word and the docs go beyond it.
                        let pair = div()
                            .flex()
                            .gap(px(4.))
                            .when(side, |d| d.flex_row().when(below, |d| d.items_start()).when(!below, |d| d.items_end()))
                            .when(!side, |d| if below { d.flex_col() } else { d.flex_col_reverse() })
                            .child(::ui::floating(widget, ::ui::radius::LG))
                            .child(::ui::floating(docs, ::ui::radius::LG));
                        deferred(anchored().anchor(corner).position(at).snap_to_window_with_margin(px(8.)).child(pair))
                            .with_priority(1)
                            .into_any_element()
                    }
                });
            }
        }
        // Signature help, above the cursor.
        if let Some(help) = self.signature.help.as_ref().filter(|_| !self.completion.visible()) {
            let (x, y) = anchor(self, self.primary().head, cx);
            let label = &help.label;
            let (a, b) = help.parameters.get(help.active_parameter).copied().unwrap_or((0, 0));
            let (a, b) = (a.min(label.len()), b.min(label.len()).max(a.min(label.len())));
            let mut line = div().font_family(family.clone()).text_size(px(12.)).flex().flex_wrap();
            if let Some(overloads) = &help.overloads {
                line = line.child(div().text_color(c[Var::Muted]).child(format!("{overloads} ")));
            }
            line = line
                .child(label[..a].to_owned())
                .child(div().text_color(c[Var::Accent]).font_weight(FontWeight::BOLD).child(label[a..b].to_owned()))
                .child(label[b..].to_owned());
            let parameter = label[a..b].to_owned();
            // Above the line when there's room in the window, else below;
            // its docs scroll within what's left, so it never covers the line.
            let (line_top, line_bottom) =
                (f32::from(self.bounds.top()) + y, f32::from(self.bounds.top()) + y + f32::from(metrics.line_height));
            let viewport = f32::from(window.viewport_size().height);
            let (room_below, room_above) = (viewport - line_bottom - 12., line_top - 12.);
            let above = room_above >= 160. || room_above >= room_below;
            let docs_cap = ((if above { room_above } else { room_below }) - 40.).clamp(40., 220.);
            let left = self.bounds.left() + px(x.min(width - 200.).max(0.));
            let (at, corner) = if above {
                (point(left, px(line_top - 2.)), Anchor::BottomLeft)
            } else {
                (point(left, px(line_bottom + 2.)), Anchor::TopLeft)
            };
            let drawn = self.signature.drawn.clone();
            let mut widget = popup(::ui::colors(cx))
                .id("code-signature")
                .occlude()
                .overflow_hidden()
                .relative()
                .child(canvas(move |b, _, _| drawn.set(Some(b)), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
                .max_w(px((width * 0.94).min(560.)))
                .flex()
                .flex_col()
                .child(div().px(px(10.)).py(px(6.)).child(line));
            // The active parameter's docs, then the function's (summary,
            // sections), scrolling past a height.
            if self.signature.parameter_doc.is_some() || self.signature.doc.is_some() {
                let look = super::docs_view::DocLook { compact: true, signature: false, bare: false, large: false };
                let actions = self.doc_actions(cx);
                let ui_c = *::ui::colors(cx);
                let mut docs = div()
                    .id("code-signature-docs")
                    .max_h(px(docs_cap))
                    .overflow_y_scroll()
                    .border_t_1()
                    .border_color(ui_c.border)
                    .flex()
                    .flex_col();
                if let Some(doc) = &self.signature.parameter_doc {
                    docs = docs.child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .items_baseline()
                            .px(px(14.))
                            .pt(px(9.))
                            .when(self.signature.doc.is_none(), |d| d.pb(px(10.)))
                            .child(
                                div()
                                    .flex_none()
                                    .font_family(family.clone())
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(c[Var::Accent])
                                    .child(parameter.clone()),
                            )
                            .child(div().flex_1().min_w_0().child(super::docs_view::doc_element(
                                "code-signature-parameter",
                                doc,
                                super::docs_view::DocLook { bare: true, ..look },
                                actions.clone(),
                                cx,
                            ))),
                    );
                }
                if let Some(doc) = &self.signature.doc {
                    docs = docs.child(super::docs_view::doc_element("code-signature-doc", doc, look, actions, cx));
                }
                widget = widget.child(docs);
            }
            root = root.child(float_at(widget, at, corner));
        }
        // Hover: the problems at the pointer, then the server's text; above
        // the character when there's room, else below it.
        if let Some(offset) = self.hover.offset.filter(|_| self.hover.visible()) {
            let (x, y) = anchor(self, offset, cx);
            let ui_c = *::ui::colors(cx);
            let max_w = (width * 0.9).min(if self.hover.doc.is_some() { 560. } else { 520. }).max(200.);
            let room_above = y - 12.;
            let room_below = height - y - f32::from(metrics.line_height) - 12.;
            let above = room_above >= room_below.min(440.) && room_above > 120.;
            // The footer and the problems take their part of the room.
            let problems_h = self.hover.problems.len() as f32 * 44.;
            let footer_h = if self.hover.doc.is_some() { 36. } else { 0. };
            let max_h = (if self.hover.doc.is_some() { 560. } else { 300. } as f32)
                .min((if above { room_above } else { room_below }) - footer_h)
                .max(problems_h.min(160.) + 80.);
            let mut body =
                div().id("code-hover-body").track_scroll(&self.hover.scroll).max_h(px(max_h)).overflow_y_scroll().flex().flex_col();
            for (i, problem) in self.hover.problems.iter().enumerate() {
                let (icon, color) = match problem.severity {
                    code_lsp::Severity::Error => ("circle-alert", c[Var::Danger]),
                    code_lsp::Severity::Warning => ("triangle-alert", c[Var::Warning]),
                    code_lsp::Severity::Info => ("info", c[Var::Accent]),
                    code_lsp::Severity::Hint => ("info", c[Var::NoteMuted]),
                };
                let message = super::docs_view::message_element(
                    &format!("code-hover-problem-{i}"),
                    &problem.message,
                    ui_c.foreground,
                    self.doc_actions(cx),
                    cx,
                );
                body = body.child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .px(px(10.))
                        .py(px(7.))
                        .when(i > 0, |d| d.border_t_1().border_color(ui_c.border))
                        .child(div().flex_none().pt(px(2.)).child(::ui::Icon::new(icon).size_px(px(14.)).color(color)))
                        .child(div().flex_1().min_w_0().flex().flex_col().gap(px(3.)).child(message).children(
                            problem.source.clone().map(|source| div().text_size(px(11.)).text_color(ui_c.muted_foreground).child(source)),
                        )),
                );
            }
            if let Some(doc) = &self.hover.doc {
                body = body.child(
                    div()
                        .when(!self.hover.problems.is_empty(), |d| d.border_t_1().border_color(ui_c.border))
                        .child(super::docs_view::doc_element("code-hover-doc", doc, Default::default(), self.doc_actions(cx), cx)),
                );
            } else if !self.hover.blocks.is_empty() {
                let mut info = div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .px(px(10.))
                    .py(px(8.))
                    .when(!self.hover.problems.is_empty(), |d| d.border_t_1().border_color(ui_c.border));
                for block in &self.hover.blocks {
                    info = info.child(hover_block(block, &c, &family, ui_c));
                }
                body = body.child(info);
            }
            let footer = self.hover.doc.as_ref().map(|doc| self.hover_footer(doc, offset, cx));
            let bounds_cell = self.hover.bounds.clone();
            let widget = popup(::ui::colors(cx))
                .id("code-hover")
                .occlude()
                .w(px(max_w))
                .line_height(px(18.))
                .overflow_hidden()
                .child(canvas(move |b, _, _| bounds_cell.set(Some(b)), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
                .child(body)
                .children(footer);
            let left = self.bounds.left() + px(x.min(width - max_w - 8.).max(0.));
            let (at, corner) = if above {
                (point(left, self.bounds.top() + px(y - 4.)), Anchor::BottomLeft)
            } else {
                (point(left, self.bounds.top() + px(y) + metrics.line_height + px(4.)), Anchor::TopLeft)
            };
            root = root.child(float_at(widget, at, corner));
        }
        if let Some(bar) = &self.find.bar {
            root = root.child(div().absolute().top(px(6.)).right(px(18.)).w(px((width - 24.).min(440.))).child(bar.clone()));
        }
        if let Some(bar) = &self.goto.bar {
            let w = (width - 24.).min(320.);
            root = root.child(div().absolute().top(px(6.)).left(px(((width - w) / 2.).max(0.))).w(px(w)).child(bar.clone()));
        }
        let _ = window;
        root
    }
}

impl CodeEditor {
    /// Under the docs: Go to definition, the online docs, and what provides
    /// the name (a C header).
    fn hover_footer(&self, doc: &hover_docs::Doc, offset: usize, cx: &mut Context<Self>) -> AnyElement {
        let ui_c = *::ui::colors(cx);
        let mut row =
            div().flex().items_center().gap(px(4.)).px(px(8.)).py(px(5.)).border_t_1().border_color(ui_c.border).text_size(px(12.));
        row = row.child(::ui::Button::new("code-hover-definition").label("Go to definition").ghost().xsmall().on_click(cx.listener(
            move |this, _, _, cx| {
                this.hover.hide();
                this.go_to_definition(offset, cx);
                cx.notify();
            },
        )));
        row = row.child(div().text_size(px(11.)).text_color(ui_c.muted_foreground).child("F12"));
        if let Some(link) = &doc.docs_link {
            let target = link.target.clone();
            let label = super::docs_view::plain_text(&link.text);
            let label = if label.trim().is_empty() { "Open docs".to_owned() } else { label };
            row = row.child(
                ::ui::Button::new("code-hover-docs-link")
                    .label(format!("{label} ↗"))
                    .ghost()
                    .xsmall()
                    .on_click(cx.listener(move |this, _, _, cx| this.follow_doc_link(&target, cx))),
            );
        }
        row = row.child(div().flex_1());
        if let Some(provided) = &doc.provided_by {
            row = row.child(
                div()
                    .font_family(SharedString::from(crate::code::MONO))
                    .text_size(px(11.))
                    .text_color(ui_c.muted_foreground)
                    .bg(ui_c.foreground.opacity(0.06))
                    .rounded(px(4.))
                    .px(px(5.))
                    .child(provided.clone()),
            );
        }
        // The whole doc in a large dialog.
        row = row.child(
            ::ui::Button::new("code-hover-expand")
                .icon("maximize-2")
                .ghost()
                .xsmall()
                .tooltip("Expand")
                .on_click(cx.listener(|this, _, window, cx| this.expand_docs(window, cx))),
        );
        row.into_any_element()
    }
}

/// One block of the hover's server text: code in the editor's font and
/// colours, a rule, or a paragraph with inline code, bold and link text.
fn hover_block(block: &HoverBlock, c: &crate::appearance::Colors, family: &SharedString, ui_c: ::ui::Colors) -> AnyElement {
    match block {
        HoverBlock::Rule => div().h(px(1.)).bg(ui_c.border).into_any_element(),
        HoverBlock::Code { text, highlights } => {
            let color = |class: code_highlight::TokenClass| match class {
                code_highlight::TokenClass::Keyword => c[Var::SyntaxKeyword],
                code_highlight::TokenClass::Name => c[Var::SyntaxName],
                code_highlight::TokenClass::Function => c[Var::SyntaxFunction],
                code_highlight::TokenClass::Number => c[Var::SyntaxNumber],
                code_highlight::TokenClass::Operator => c[Var::SyntaxOperator],
                code_highlight::TokenClass::Comment => c.syntax_comment(),
                code_highlight::TokenClass::String => c[Var::SyntaxString],
                code_highlight::TokenClass::Invalid => c[Var::Danger],
            };
            let base = TextRun {
                len: 0,
                font: gpui_kit::font(family.clone()),
                color: c[Var::NoteText],
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let mut runs = Vec::new();
            let mut at = 0;
            for (range, class) in highlights {
                if range.start > at {
                    runs.push(TextRun { len: range.start - at, ..base.clone() });
                }
                if range.end > range.start.max(at) {
                    runs.push(TextRun { len: range.end - range.start.max(at), color: color(*class), ..base.clone() });
                    at = range.end;
                }
            }
            if text.len() > at {
                runs.push(TextRun { len: text.len() - at, ..base.clone() });
            }
            div()
                .font_family(family.clone())
                .text_size(px(12.))
                .whitespace_normal()
                .child(StyledText::new(SharedString::from(text.clone())).with_runs(runs))
                .into_any_element()
        }
        HoverBlock::Text(text) => {
            let (plain, styles) = super::popups::inline_markdown(text);
            let highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = styles
                .into_iter()
                .map(|(range, style)| {
                    let style = match style {
                        super::popups::InlineStyle::Code => HighlightStyle {
                            background_color: Some(mix_srgb(ui_c.foreground, ui_c.surface, 0.1)),
                            color: Some(c[Var::SyntaxName]),
                            ..Default::default()
                        },
                        super::popups::InlineStyle::Bold => {
                            HighlightStyle { font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() }
                        }
                        super::popups::InlineStyle::Link => HighlightStyle { color: Some(c[Var::Accent]), ..Default::default() },
                    };
                    (range, style)
                })
                .collect();
            div()
                .text_color(ui_c.foreground)
                .child(StyledText::new(SharedString::from(plain)).with_highlights(highlights))
                .into_any_element()
        }
    }
}
