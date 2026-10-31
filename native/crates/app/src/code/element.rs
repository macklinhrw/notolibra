//! Drawing the code editor (`src/code/editor/view.ts`, `code.css`): only the
//! rows on screen, each one shaped run of token colours (tabs expanded),
//! line numbers in a 56 px gutter that scrolls only vertically, selections,
//! problems, find matches and the matching bracket under the text, carets
//! over it. Positions are monospace arithmetic (column × character width),
//! never asked of the text system, so a frame lists quads and glyphs and
//! does no layout work beyond the visible rows. Rows far wider than the
//! view are shaped only over their visible columns.

use super::editor::{CONTENT_LEFT, CodeEditor, Drag, EditorEvent, GUTTER, Metrics, Unit};
use super::popups::{hover_blocks, kind_letter};
use code_model::{Selection, Text as _};
use code_syntax::Color as Role;
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::palette::Var;
use std::ops::Range;
use ui::StyledExt as _;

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

pub struct Prepainted {
    hitbox: Hitbox,
    palette: Palette,
    metrics: Metrics,
    /// Visible rows: where each starts on screen and its shaped text.
    rows: Vec<(Point<Pixels>, ShapedLine)>,
    numbers: Vec<(Point<Pixels>, ShapedLine)>,
    under: Vec<(Bounds<Pixels>, Hsla, Option<Hsla>)>,
    squiggles: Vec<(Bounds<Pixels>, Hsla)>,
    composition: Vec<Bounds<Pixels>>,
    carets: Vec<Bounds<Pixels>>,
    caret_color: Hsla,
    thumbs: Vec<Bounds<Pixels>>,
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

impl Element for CodeElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepainted;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Prepainted {
        let palette = Palette::current(cx);
        let focused = self.editor.read(cx).focus_handle.is_focused(window);
        // The font's metrics, measured as the view measures them ('x' × 100).
        let metrics = match self.editor.read(cx).metrics {
            Some(metrics) => metrics,
            None => {
                let run = TextRun { len: 100, font: font(&palette.family, false), color: palette.text, background_color: None, underline: None, strikethrough: None };
                let width = window.text_system().shape_line("x".repeat(100).into(), px(FONT_SIZE), &[run], None).width / 100.;
                Metrics { font_size: px(FONT_SIZE), line_height: px(LINE_HEIGHT), char_width: width }
            }
        };
        self.editor.update(cx, |editor, cx| {
            editor.metrics = Some(metrics);
            editor.bounds = bounds;
            if editor.autoscroll {
                editor.autoscroll = false;
                editor.reveal_head(cx);
            }
            let max = editor.max_scroll();
            editor.scroll.y = editor.scroll.y.clamp(px(0.), max.y);
            editor.scroll.x = editor.scroll.x.clamp(px(0.), max.x.max(px(0.)));
            editor.schedule_find_refresh(cx);
        });
        let (lh, cw) = (metrics.line_height, metrics.char_width);
        let (scroll, rope, tab, document, plain) = {
            let editor = self.editor.read(cx);
            (editor.scroll, editor.rope().clone(), editor.tab_size(cx), editor.document.clone(), editor.plain)
        };
        let lines = rope.len_lines();
        let height = bounds.size.height;
        let first = ((f32::from(scroll.y) / f32::from(lh)).floor() as isize - 2).max(0) as usize;
        let last = (((f32::from(scroll.y + height) / f32::from(lh)).ceil() as usize) + 2).min(lines);
        let start = rope.line_to_byte(first.min(lines));
        let end = if last < lines { rope.line_to_byte(last) } else { rope.len_bytes() };
        let tokens = if plain { Vec::new() } else { document.update(cx, |document, cx| document.tokens(start, end, cx)) };
        let origin = point(bounds.left() + px(GUTTER + CONTENT_LEFT) - scroll.x, bounds.top() - scroll.y);
        // Columns on screen, with a margin; wider rows are cut to these.
        let visible_from = (f32::from(scroll.x) / f32::from(cw)).floor().max(0.) as usize;
        let visible_to = visible_from + (f32::from(bounds.size.width) / f32::from(cw)).ceil() as usize + 8;
        let first_column = visible_from.saturating_sub(8);
        let mut rows = Vec::new();
        let mut widest = 0;
        let mut t = 0;
        for row in first..last {
            let line = rope.line(row);
            let line_start = rope.line_to_byte(row);
            let text: String = code_model::Text::line(&rope, row).into_owned();
            let _ = line;
            let (display, map) = expand(&text, tab);
            let columns = display.chars().count();
            widest = widest.max(columns);
            // Cut to the visible columns (ASCII-only text cuts by bytes).
            let (cut_from, cut_to) = if columns > visible_to + 64 || first_column > 64 {
                let to_byte = |column: usize| display.char_indices().nth(column).map_or(display.len(), |(at, _)| at);
                (to_byte(first_column.min(columns)), to_byte(visible_to.min(columns)))
            } else {
                (0, display.len())
            };
            let x_column = display[..cut_from].chars().count();
            while t < tokens.len() && tokens[t].end <= line_start {
                t += 1;
            }
            let mut runs: Vec<TextRun> = Vec::new();
            let mut at = cut_from;
            let push = |runs: &mut Vec<TextRun>, len: usize, color: Hsla, italic: bool| {
                if len > 0 {
                    runs.push(TextRun { len, font: font(&palette.family, italic), color, background_color: None, underline: None, strikethrough: None });
                }
            };
            let mut k = t;
            while k < tokens.len() && tokens[k].start < line_start + text.len() {
                let token = &tokens[k];
                let from = map[token.start.saturating_sub(line_start).min(text.len())].clamp(cut_from, cut_to);
                let to = map[(token.end - line_start).min(text.len())].clamp(cut_from, cut_to);
                if from > at {
                    push(&mut runs, from - at, palette.text, false);
                    at = from;
                }
                if to > at {
                    push(&mut runs, to - at, palette.role(token.style.color), token.style.italic);
                    at = to;
                }
                k += 1;
            }
            if cut_to > at {
                push(&mut runs, cut_to - at, palette.text, false);
            }
            let slice = &display[cut_from..cut_to];
            if slice.is_empty() {
                continue;
            }
            let shaped = window.text_system().shape_line(SharedString::from(slice.to_owned()), metrics.font_size, &runs, None);
            rows.push((point(origin.x + cw * x_column as f32, origin.y + lh * row as f32), shaped));
        }
        let selections = self.editor.read(cx).selections();
        // Line numbers: the rows with a cursor are bright.
        let active: std::collections::HashSet<usize> = selections.iter().map(|s| rope.byte_to_line(s.head.min(rope.len_bytes()))).collect();
        let mut numbers = Vec::new();
        for row in first..last {
            let label = (row + 1).to_string();
            let color = if active.contains(&row) { palette.text } else { palette.muted.opacity(0.75) };
            let run = TextRun { len: label.len(), font: font(&palette.family, false), color, background_color: None, underline: None, strikethrough: None };
            let shaped = window.text_system().shape_line(label.into(), metrics.font_size, &[run], None);
            // Right-aligned, 14 px before the gutter's edge.
            let x = bounds.left() + px(GUTTER - 14.) - shaped.width;
            numbers.push((point(x, origin.y + lh * row as f32), shaped));
        }
        let editor = self.editor.read(cx);
        let rect = |from: usize, to: usize, line_breaks: bool| -> Vec<Bounds<Pixels>> {
            let a = rope.point_at(from.min(rope.len_bytes()));
            let b = rope.point_at(to.min(rope.len_bytes()));
            // A range ending at the very start of a row doesn't reach into it.
            let last_row = if b.1 == 0 && b.0 > a.0 { b.0 - 1 } else { b.0 };
            let mut rects = Vec::new();
            for row in a.0.max(first)..=last_row.min(last.saturating_sub(1)) {
                if row < a.0 {
                    continue;
                }
                let line = code_model::Text::line(&rope, row);
                let left = if row == a.0 { code_model::movement::display_column(&line, a.1, tab) } else { 0 };
                let right = if row == b.0 { code_model::movement::display_column(&line, b.1, tab) } else { code_model::movement::display_column(&line, line.len(), tab) + line_breaks as usize };
                let width = (right as f32 - left as f32).max(0.5);
                rects.push(Bounds::new(point(origin.x + cw * left as f32, origin.y + lh * row as f32), size(cw * width, lh)));
            }
            rects
        };
        let mut under = Vec::new();
        let mut squiggles = Vec::new();
        let doc = document.read(cx);
        for problem in doc.problems.iter().filter(|_| !plain) {
            if problem.end < start || problem.start > end {
                continue;
            }
            let color = match problem.severity {
                code_lsp::Severity::Error => palette.danger,
                code_lsp::Severity::Warning => palette.warning,
                _ => palette.muted,
            };
            for r in rect(problem.start, problem.end, false) {
                squiggles.push((r, color));
            }
        }
        for ((from, to), current) in editor.find_matches_in(start, end) {
            let tint = super::find::mix(palette.warning, if current { 0.5 } else { 0.28 });
            for r in rect(from, to, false) {
                under.push((r, tint, current.then_some(palette.warning)));
            }
        }
        let pair = self.editor.update(cx, |editor, cx| editor.bracket_pair(cx));
        if let Some((a, b)) = pair {
            for at in [a, b] {
                for r in rect(at, at + 1, false) {
                    under.push((r, super::find::mix(palette.accent, 0.24), Some(super::find::mix(palette.accent, 0.55))));
                }
            }
        }
        let editor = self.editor.read(cx);
        for s in &selections {
            if !s.is_empty() {
                for r in rect(s.start(), s.end(), true) {
                    under.push((r, palette.selection, None));
                }
            }
        }
        let composition = editor.marked.as_ref().map(|m| rect(m.start, m.end, false)).unwrap_or_default();
        // Carets: 2 px; blinking while focused, dim when not (`.cursor`).
        let mut carets = Vec::new();
        if !focused || editor.cursor_visible {
            for s in &selections {
                let (x, y) = editor.offset_position(s.head, cx);
                carets.push(Bounds::new(point(origin.x + x, origin.y + y), size(px(2.), lh)));
            }
        }
        let caret_color = if focused { palette.caret } else { palette.caret.opacity(0.35) };
        // Overlay scrollbars, as macOS draws them for the scroller.
        let mut thumbs = Vec::new();
        let max = editor.max_scroll();
        if max.y > px(0.) {
            let total = max.y + height;
            let thumb = (height * (height / total)).max(px(24.));
            let top = bounds.top() + (height - thumb) * (scroll.y / max.y);
            thumbs.push(Bounds::new(point(bounds.right() - px(9.), top + px(2.)), size(px(7.), thumb - px(4.))));
        }
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let widest_now = widest;
        self.editor.update(cx, |editor, _| editor.widest = editor.widest.max(widest_now));
        Prepainted { hitbox, palette, metrics, rows, numbers, under, squiggles, composition, carets, caret_color, thumbs }
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), prepainted: &mut Prepainted, window: &mut Window, cx: &mut App) {
        let focus_handle = self.editor.read(cx).focus_handle.clone();
        window.handle_input(&focus_handle, ElementInputHandler::new(bounds, self.editor.clone()), cx);
        let content = Bounds::new(point(bounds.left() + px(GUTTER), bounds.top()), size(bounds.size.width - px(GUTTER), bounds.size.height));
        window.set_cursor_style(CursorStyle::IBeam, &prepainted.hitbox);
        let palette = prepainted.palette.clone();
        let lh = prepainted.metrics.line_height;
        window.paint_quad(fill(bounds, palette.surface));
        window.with_content_mask(Some(ContentMask { bounds: content }), |window| {
            for (rect, color, border) in &prepainted.under {
                match border {
                    Some(border) => window.paint_quad(quad(*rect, px(2.), *color, px(1.), *border, Default::default())),
                    None => window.paint_quad(fill(*rect, *color)),
                }
            }
            // Problems: a zigzag along the bottom (6 × 3 px).
            for (rect, color) in &prepainted.squiggles {
                let bottom = rect.bottom() - px(0.5);
                let mut path = PathBuilder::stroke(px(1.));
                let mut x = rect.left();
                path.move_to(point(x, bottom));
                let mut up = true;
                while x < rect.right() {
                    x += px(1.5);
                    path.line_to(point(x.min(rect.right()), if up { bottom - px(2.5) } else { bottom }));
                    up = !up;
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, *color);
                }
            }
            for (origin, line) in &prepainted.rows {
                let _ = line.paint(*origin, lh, TextAlign::Left, None, window, cx);
            }
            for rect in &prepainted.composition {
                window.paint_quad(fill(Bounds::new(point(rect.left(), rect.bottom() - px(1.)), size(rect.size.width, px(1.))), palette.text));
            }
            for caret in &prepainted.carets {
                window.paint_quad(fill(*caret, prepainted.caret_color));
            }
            for thumb in &prepainted.thumbs {
                window.paint_quad(quad(*thumb, px(3.5), palette.scrollbar, px(0.), transparent_black(), Default::default()));
            }
        });
        let gutter = Bounds::new(bounds.origin, size(px(GUTTER), bounds.size.height));
        window.with_content_mask(Some(ContentMask { bounds: gutter }), |window| {
            for (origin, line) in &prepainted.numbers {
                let _ = line.paint(*origin, lh, TextAlign::Left, None, window, cx);
            }
        });

        // Pointer input.
        let editor = self.editor.clone();
        let hitbox = prepainted.hitbox.clone();
        window.on_mouse_event({
            let (editor, hitbox) = (editor.clone(), hitbox.clone());
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && event.button == MouseButton::Left && hitbox.is_hovered(window) {
                    editor.update(cx, |editor, cx| editor.mouse_down(event, window, cx));
                    cx.stop_propagation();
                }
            }
        });
        window.on_mouse_event({
            let (editor, hitbox) = (editor.clone(), hitbox.clone());
            move |event: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && event.pressed_button == Some(MouseButton::Left) {
                    editor.update(cx, |editor, cx| editor.mouse_drag(event.position, cx));
                }
                if phase == DispatchPhase::Bubble && event.pressed_button.is_none() {
                    let inside = hitbox.is_hovered(window);
                    editor.update(cx, |editor, cx| {
                        if inside && event.position.x >= editor.bounds.left() + px(GUTTER) {
                            let offset = editor.offset_at(event.position, cx);
                            editor.schedule_hover(offset, cx);
                        } else if editor.hover.visible() || editor.hover.task.is_some() {
                            editor.hover.hide();
                            cx.notify();
                        }
                    });
                }
            }
        });
        window.on_mouse_event({
            let editor = editor.clone();
            move |_: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    editor.update(cx, |editor, _| editor.drag = None);
                }
            }
        });
        window.on_mouse_event({
            let editor = editor.clone();
            move |event: &ScrollWheelEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                    let delta = event.delta.pixel_delta(lh);
                    editor.update(cx, |editor, cx| editor.scroll_by(point(-delta.x, -delta.y), cx));
                    cx.stop_propagation();
                }
            }
        });
    }
}

impl CodeEditor {
    /// Clicks: ⌘-click goes to the definition; a double click selects a
    /// word, a triple click a line (dragging extends by that unit); ⌥-click
    /// adds a cursor, ⇧-click extends the selection.
    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        cx.emit(EditorEvent::Used);
        if event.position.x < self.bounds.left() + px(GUTTER) {
            // The gutter selects the line, as the text would.
        }
        let offset = self.offset_at(event.position, cx);
        if event.modifiers.platform || event.modifiers.control {
            self.go_to_definition(offset, cx);
            return;
        }
        self.hover.hide();
        let rope = self.rope().clone();
        let unit = match event.click_count {
            n if n >= 3 => Unit::Line,
            2 => Unit::Word,
            _ => Unit::Char,
        };
        if unit != Unit::Char {
            let first = span(&rope, unit, offset);
            self.set_selections(vec![Selection::new(first.start, first.end)], false, cx);
            self.drag = Some(Drag { unit, first, others: Vec::new(), tail: offset });
            return;
        }
        let others = if event.modifiers.alt { self.selections() } else { Vec::new() };
        let tail = if event.modifiers.shift { self.primary().tail } else { offset };
        let mut selections = others.clone();
        selections.push(Selection::new(tail, offset));
        self.set_selections(selections, false, cx);
        self.drag = Some(Drag { unit, first: offset..offset, others, tail });
    }

    fn mouse_drag(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.as_ref() else { return };
        let offset = self.offset_at(position, cx);
        let rope = self.rope().clone();
        let selections = match drag.unit {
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
        };
        self.set_selections(selections, true, cx);
    }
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
    fn text_for_range(&mut self, range: Range<usize>, adjusted: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let rope = self.rope();
        let (start, end) = (utf16_to_byte(rope, range.start), utf16_to_byte(rope, range.end));
        *adjusted = Some(byte_to_utf16(rope, start)..byte_to_utf16(rope, end));
        Some(rope.byte_slice(start..end.max(start)).to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let primary = self.primary();
        let rope = self.rope();
        Some(UTF16Selection { range: byte_to_utf16(rope, primary.start())..byte_to_utf16(rope, primary.end()), reversed: primary.head < primary.tail })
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
                self.replace_each(|_, s| Some(super::editor::Change { start: s.head.saturating_sub(before), end: s.head + after, text: text.clone(), cursor: None, anchor: None }), cx);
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

    fn replace_and_mark_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, selected: Option<Range<usize>>, _: &mut Window, cx: &mut Context<Self>) {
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

    fn bounds_for_range(&mut self, range: Range<usize>, _: Bounds<Pixels>, _: &mut Window, cx: &mut Context<Self>) -> Option<Bounds<Pixels>> {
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

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        true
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
fn popup(c: &::ui::Colors) -> Div {
    div()
        .absolute()
        .bg(c.surface)
        .text_color(c.foreground)
        .border_1()
        .border_color(c.input)
        .rounded(::ui::radius::LG)
        .elevation(::ui::Elevation::Md)
        .text_size(px(12.))
}

impl Render for CodeEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.completion.stale {
            self.refilter(cx);
        }
        let c = crate::appearance::colors(cx).clone();
        let family = SharedString::from(crate::code::MONO);
        let root = div()
            .id("code-editor")
            .key_context(super::editor::CONTEXT)
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .overflow_hidden();
        let mut root = Self::actions(root, cx).child(CodeElement { editor: cx.entity() });
        let Some(metrics) = self.metrics else { return root };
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
                let item = &session.items[session.filtered[session.selected]];
                let docs: String = [item.detail.clone(), item.documentation.clone()].into_iter().flatten().collect::<Vec<_>>().join("\n\n");
                let docs = if docs.chars().count() > 700 { format!("{}…", docs.chars().take(700).collect::<String>()) } else { docs };
                let list_height = (session.filtered.len() as f32 * 22. + 6.).min(224.);
                let total = list_height + if docs.is_empty() { 0. } else { 96. };
                let below = y + f32::from(metrics.line_height) + 2.;
                let top = if below + total <= height || y - total - 2. < 0. { below } else { y - total - 2. };
                let left = x.min(width - 300.).max(0.);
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
                        .child(div().font_family(family.clone()).text_size(px(12.)).overflow_hidden().text_ellipsis().child(item.label.clone()))
                        .children(item.detail.clone().map(|detail| div().ml_auto().pl(px(14.)).overflow_hidden().text_ellipsis().text_color(c[Var::Muted]).text_size(px(11.)).child(detail)))
                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            let Some(item) = this.completion.session.as_ref().and_then(|s| s.items.get(item_index)).cloned() else { return };
                            this.accept(item, version, cx);
                        }))
                });
                let mut widget = popup(::ui::colors(cx))
                    .id("code-completion")
                    .top(px(top))
                    .left(px(left))
                    .min_w(px(240.))
                    .max_w(px((width * 0.94).min(540.)))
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
                            div().absolute().top(px(3. + y.clamp(0., track - h))).right(px(3.)).w(px(6.)).h(px(h)).rounded(px(3.)).bg(c[Var::Scrollbar])
                        });
                        div()
                            .relative()
                            .child(div().id("code-completion-list").track_scroll(&scroll).max_h(px(224.)).overflow_y_scroll().p(px(3.)).when(overflows, |d| d.pr(px(12.))).children(rows))
                            .children(thumb)
                    });
                if !docs.is_empty() {
                    widget = widget.child(
                        div().max_h(px(96.)).overflow_hidden().px(px(10.)).py(px(6.)).border_t_1().border_color(c[Var::ControlBorder]).text_color(c[Var::Muted]).child(docs),
                    );
                }
                root = root.child(widget);
            }
        }
        // Signature help, above the cursor.
        if let Some(help) = &self.signature.help {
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
            let docs = help.documentation.as_ref().map(|d| d.trim()).filter(|d| !d.is_empty()).map(|d| if d.chars().count() > 300 { format!("{}…", d.chars().take(300).collect::<String>()) } else { d.to_owned() });
            let above = y > 40.;
            let mut widget = popup(::ui::colors(cx)).left(px(x.min(width - 200.).max(0.))).max_w(px((width * 0.94).min(640.))).px(px(9.)).py(px(5.)).child(line);
            widget = if above { widget.bottom(px(height - y + 2.)) } else { widget.top(px(y + f32::from(metrics.line_height) + 2.)) };
            if let Some(docs) = docs {
                widget = widget.child(div().mt(px(3.)).text_color(c[Var::Muted]).child(docs));
            }
            root = root.child(widget);
        }
        // Hover, above the character.
        if let Some(offset) = self.hover.offset.filter(|_| self.hover.visible()) {
            let (x, y) = anchor(self, offset, cx);
            let mut widget = popup(::ui::colors(cx))
                .left(px(x.max(0.)))
                .max_w(px((width * 0.9).min(560.)))
                .max_h(px(320.))
                .overflow_hidden()
                .px(px(10.))
                .py(px(6.))
                .line_height(px(18.))
                .bottom(px((height - y + 4.).min(height)));
            for problem in &self.hover.problems {
                widget = widget.child(div().text_color(c[Var::Danger]).child(collapse_whitespace(problem)));
            }
            if let Some(info) = &self.hover.info {
                for (code, text) in hover_blocks(info) {
                    widget = widget.child(if code { div().my(px(4.)).font_family(family.clone()).child(text) } else { div().my(px(4.)).child(text) });
                }
            }
            root = root.child(widget);
        }
        if let Some(bar) = &self.find.bar {
            root = root.child(div().absolute().top(px(6.)).right(px(18.)).w(px((width - 24.).min(440.))).child(bar.clone()));
        }
        let _ = window;
        root
    }
}

/// CSS's `white-space: normal` (the hover's `.problem` divs): runs of ASCII
/// whitespace, newlines included, become one space; no-break spaces stay.
fn collapse_whitespace(text: &str) -> String {
    text.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
}
