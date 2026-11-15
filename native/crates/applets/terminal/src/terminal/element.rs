//! Drawing a terminal: the emulator's visible rows read under its lock
//! (`Terminal::snapshot`), then background boxes, the selection, text runs
//! placed on the cell grid, the cursor and a scrollbar thumb. The grid is
//! fitted to the pane here, as xterm.js's fit addon fits it.

use super::{Cell, PAD_BOTTOM, PAD_LEFT, PAD_RIGHT, PAD_TOP, SCROLLBAR, TerminalPane, hsla};
use gpui_kit::*;
use note_model::palette::Var;
use std::sync::atomic::Ordering;
use terminal_core::CursorKind;

/// xterm.js's `fontSize` and `lineHeight` in the Electron terminal.
const FONT_SIZE: f32 = 13.;
const LINE_HEIGHT: f32 = 1.2;

pub struct TerminalElement {
    pub pane: Entity<TerminalPane>,
}

pub struct Prepainted {
    hitbox: Hitbox,
    fills: Vec<(Bounds<Pixels>, Hsla)>,
    text: Vec<(Point<Pixels>, ShapedLine, Option<Hsla>)>,
    cursor: Option<(Bounds<Pixels>, CursorKind, Hsla, Option<(Point<Pixels>, ShapedLine)>)>,
    thumb: Option<Bounds<Pixels>>,
    line_height: Pixels,
    background: Hsla,
    scrollbar: Hsla,
}

impl IntoElement for TerminalElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

fn font(family: &SharedString, bold: bool, italic: bool) -> Font {
    let mut font = gpui_kit::font(family.clone());
    if bold {
        font.weight = FontWeight::BOLD;
    }
    if italic {
        font.style = FontStyle::Italic;
    }
    font
}

impl Element for TerminalElement {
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
        let started = std::time::Instant::now();
        let prepainted = self.layout(bounds, window, cx);
        self.pane.update(cx, |pane, _| pane.prepaint = started.elapsed());
        prepainted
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
        self.draw(bounds, prepainted, window, cx);
    }
}

impl TerminalElement {
    fn layout(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) -> Prepainted {
        let c = crate::appearance::colors(cx).clone();
        let family = SharedString::from(crate::app_theme::MONO);
        let focused = self.pane.read(cx).focus_handle.is_focused(window);
        let cell = match self.pane.read(cx).cell {
            Some(cell) => cell,
            None => {
                // xterm.js measures `W` repeated; its rows are the font's
                // height times the line height.
                let run = TextRun {
                    len: 100,
                    font: font(&family, false, false),
                    color: c[Var::NoteText],
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let width = window.text_system().shape_line("W".repeat(100).into(), px(FONT_SIZE), &[run], None).width / 100.;
                let font_id = window.text_system().resolve_font(&font(&family, false, false));
                let metrics = window.text_system().ascent(font_id, px(FONT_SIZE)) - window.text_system().descent(font_id, px(FONT_SIZE));
                // xterm.js: the measured character height (whole pixels) times the line height, floored.
                let height = px((f32::from(metrics).floor() * LINE_HEIGHT).floor());
                Cell { width, height, font_size: px(FONT_SIZE) }
            }
        };
        let available_width = f32::from(bounds.size.width) - PAD_LEFT - PAD_RIGHT - SCROLLBAR;
        let available_height = f32::from(bounds.size.height) - PAD_TOP - PAD_BOTTOM;
        let columns = ((available_width / f32::from(cell.width)).floor() as i32).max(2) as u16;
        let lines = ((available_height / f32::from(cell.height)).floor() as i32).max(1) as u16;
        self.pane.update(cx, |pane, cx| {
            pane.cell = Some(cell);
            pane.bounds = bounds;
            pane.frames += 1;
            pane.wanted.store(false, Ordering::Release);
            pane.fit(columns, lines, cx);
        });
        let pane = self.pane.read(cx);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let mut prepainted = Prepainted {
            hitbox,
            fills: Vec::new(),
            text: Vec::new(),
            cursor: None,
            thumb: None,
            line_height: cell.height,
            background: c[Var::NoteSurface],
            scrollbar: c[Var::Scrollbar],
        };
        let Some(terminal) = pane.terminal.clone() else { return prepainted };
        let hovered = pane.hovered_link.clone();
        let cursor_visible = pane.cursor_visible;
        let snapshot = terminal.snapshot(focused);
        let origin = point(bounds.left() + px(PAD_LEFT), bounds.top() + px(PAD_TOP));
        let at = |row: usize, column: usize| point(origin.x + cell.width * column as f32, origin.y + cell.height * row as f32);
        for (index, row) in snapshot.rows.iter().enumerate() {
            for fill in &row.fills {
                prepainted
                    .fills
                    .push((Bounds::new(at(index, fill.column), size(cell.width * fill.cells as f32, cell.height)), hsla(fill.color)));
            }
        }
        for &(row, from, to) in &snapshot.selection {
            prepainted.fills.push((Bounds::new(at(row, from), size(cell.width * (to - from) as f32, cell.height)), c[Var::Selection]));
        }
        for (index, row) in snapshot.rows.iter().enumerate() {
            for run in &row.runs {
                let mut color = hsla(run.color);
                if run.dim {
                    color = color.opacity(0.5);
                }
                let line = UnderlineStyle { thickness: px(1.), color: Some(color), wavy: false };
                let strikethrough = run.strike.then(|| StrikethroughStyle { thickness: px(1.), color: Some(color) });
                let piece = |len: usize, underline: bool| TextRun {
                    len,
                    font: font(&family, run.bold, run.italic),
                    color,
                    background_color: None,
                    underline: underline.then_some(line),
                    strikethrough,
                };
                // A hovered link is underlined over its own cells only (a run
                // of one style can hold text around it). Runs of more than
                // one cell are ASCII, so a cell is a byte.
                let link = hovered
                    .iter()
                    .flat_map(|(cells, _)| cells)
                    .find(|(r, start, end)| *r == index && run.column < *end && run.column + run.cells > *start);
                let pieces = match link {
                    Some((_, start, end)) if !run.underline && run.ascii => {
                        let from = start.saturating_sub(run.column).min(run.text.len());
                        let to = (end - run.column).min(run.text.len());
                        [(from, false), (to - from, true), (run.text.len() - to, false)]
                            .into_iter()
                            .filter(|(len, _)| *len > 0)
                            .map(|(len, on)| piece(len, on))
                            .collect::<Vec<_>>()
                    }
                    Some(_) => vec![piece(run.text.len(), true)],
                    None => vec![piece(run.text.len(), run.underline)],
                };
                let shaped = window.text_system().shape_line(run.text.clone().into(), cell.font_size, &pieces, None);
                prepainted.text.push((at(index, run.column), shaped, None));
            }
        }
        if let Some((row, column)) = pane.normal_cursor() {
            // Terminal-normal's cursor (Vim mode): a block over the cell, the
            // caret at 45% so the letter shows through, as in notes.
            prepainted.cursor = Some((
                Bounds::new(at(row, column), size(cell.width, cell.height)),
                CursorKind::Block,
                c[Var::NoteCaret].opacity(0.45),
                None,
            ));
        } else if let Some(cursor) = snapshot.cursor
            && (cursor_visible || !focused)
        {
            let width = cell.width * if cursor.wide { 2. } else { 1. };
            let bounds = Bounds::new(at(cursor.row, cursor.column), size(width, cell.height));
            let caret = c[Var::NoteCaret];
            // A block cursor shows the character under it in the surface colour.
            let glyph = (cursor.kind == CursorKind::Block && cursor.ch != ' ').then(|| {
                let run = TextRun {
                    len: cursor.ch.len_utf8(),
                    font: font(&family, false, false),
                    color: c[Var::NoteSurface],
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                (bounds.origin, window.text_system().shape_line(cursor.ch.to_string().into(), cell.font_size, &[run], None))
            });
            prepainted.cursor = Some((bounds, cursor.kind, caret, glyph));
        }
        // The scrollback's thumb (`.xterm-viewport::-webkit-scrollbar`: 10 px,
        // a 2 px border of the surface).
        if snapshot.history > 0 {
            let total = (snapshot.history + snapshot.lines) as f32;
            let height = bounds.size.height;
            let thumb = (height * (snapshot.lines as f32 / total)).max(px(20.));
            let top_fraction = (snapshot.history - snapshot.display_offset) as f32 / snapshot.history as f32;
            let top = bounds.top() + (height - thumb) * top_fraction;
            prepainted.thumb =
                Some(Bounds::new(point(bounds.right() - px(SCROLLBAR) + px(2.), top + px(2.)), size(px(SCROLLBAR - 4.), thumb - px(4.))));
        }
        prepainted
    }

    fn draw(&mut self, bounds: Bounds<Pixels>, prepainted: &mut Prepainted, window: &mut Window, cx: &mut App) {
        let focus = self.pane.read(cx).focus_handle.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.pane.clone()), cx);
        let link = self.pane.read(cx).hovered_link.is_some();
        window.set_cursor_style(if link { CursorStyle::PointingHand } else { CursorStyle::IBeam }, &prepainted.hitbox);
        window.paint_quad(fill(bounds, prepainted.background));
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (rect, color) in &prepainted.fills {
                window.paint_quad(fill(*rect, *color));
            }
            for (origin, line, _) in &prepainted.text {
                let _ = line.paint(*origin, prepainted.line_height, TextAlign::Left, None, window, cx);
            }
            if let Some((rect, kind, color, glyph)) = &prepainted.cursor {
                match kind {
                    CursorKind::Block => {
                        window.paint_quad(fill(*rect, *color));
                        if let Some((origin, line)) = glyph {
                            let _ = line.paint(*origin, prepainted.line_height, TextAlign::Left, None, window, cx);
                        }
                    }
                    CursorKind::Hollow => window.paint_quad(quad(*rect, px(0.), transparent_black(), px(1.), *color, Default::default())),
                    CursorKind::Underline => window
                        .paint_quad(fill(Bounds::new(point(rect.left(), rect.bottom() - px(2.)), size(rect.size.width, px(2.))), *color)),
                    CursorKind::Beam => window.paint_quad(fill(Bounds::new(rect.origin, size(px(1.), rect.size.height)), *color)),
                }
            }
            if let Some(thumb) = prepainted.thumb {
                window.paint_quad(quad(thumb, px(3.), prepainted.scrollbar, px(0.), transparent_black(), Default::default()));
            }
        });
        let pane = self.pane.clone();
        let hitbox = prepainted.hitbox.clone();
        window.on_mouse_event({
            let (pane, hitbox) = (pane.clone(), hitbox.clone());
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && event.button == MouseButton::Left && hitbox.is_hovered(window) {
                    pane.update(cx, |pane, cx| pane.mouse_down(event, window, cx));
                    cx.stop_propagation();
                }
            }
        });
        window.on_mouse_event({
            let (pane, hitbox) = (pane.clone(), hitbox.clone());
            move |event: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && event.pressed_button == Some(MouseButton::Left) {
                    pane.update(cx, |pane, cx| pane.mouse_drag(event.position, cx));
                }
                if phase == DispatchPhase::Bubble && event.pressed_button.is_none() && hitbox.is_hovered(window) {
                    pane.update(cx, |pane, cx| pane.mouse_move(event.position, cx));
                }
            }
        });
        window.on_mouse_event({
            let pane = pane.clone();
            move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    pane.update(cx, |pane, cx| pane.mouse_up(event, cx));
                }
            }
        });
        window.on_mouse_event({
            let pane = pane.clone();
            move |event: &ScrollWheelEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                    pane.update(cx, |pane, cx| pane.scroll_wheel(event, cx));
                    cx.stop_propagation();
                }
            }
        });
    }
}
