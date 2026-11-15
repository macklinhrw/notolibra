//! Selecting text in an explainer (docs/learn-explainer-native.md, phase 3):
//! a drag, a double click (a word), a triple click (a paragraph) or a
//! shift-click selects across the page's prose (paragraphs, list items,
//! headings, captions, table cells and code listings, in document order);
//! ⌘C copies it as plain text, math as its TeX in `$…$`.
//!
//! Each piece of selectable text is a **unit**, numbered in document order
//! as the page is drawn, and registered with its text and its glyphs'
//! places when painted. The selection is two (unit, byte) points;
//! [`Selection::selected`] gives its text and where it is (the section and
//! figure), which is what "Add to Tutor" will read.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use gpui_kit::*;

use crate::learn::pane::LearnPane;

actions!(learn_explainer, [CopyExplainerSelection]);

/// Where a unit is on the page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Location {
    /// The numbered section it's in: its number and title.
    pub section: Option<(usize, String)>,
    /// The figure it's in (its caption or listing): its number, else its place among the figures.
    pub figure: Option<String>,
    /// What it is: "paragraph", "heading", "item", "caption", "cell", "code", …
    pub kind: &'static str,
}

/// What a unit needs to take part: its number, what goes before it when
/// it follows another unit in a copy, and where it is.
#[derive(Clone)]
pub struct Slot {
    pub layer: Rc<RefCell<Selection>>,
    pub index: usize,
    pub joiner: &'static str,
    pub location: Location,
}

/// A run of a unit's text painted on one line: bytes `start..end` of the
/// unit's text, shaped (a word, a code line's row) or a box (a formula).
#[derive(Clone)]
pub struct Run {
    pub start: usize,
    pub end: usize,
    pub line: usize,
    /// Its left edge in the window.
    pub x: Pixels,
    pub width: Pixels,
    pub shaped: Option<Rc<ShapedLine>>,
}

impl Run {
    fn x_for(&self, byte: usize) -> Pixels {
        let local = byte.saturating_sub(self.start).min(self.end - self.start);
        match &self.shaped {
            Some(line) => self.x + line.x_for_index(local),
            None if local == 0 => self.x,
            None => self.x + self.width,
        }
    }

    fn byte_at(&self, x: Pixels) -> usize {
        match &self.shaped {
            Some(line) => self.start + line.closest_index_for_x(x - self.x).min(self.end - self.start),
            None if x < self.x + self.width / 2. => self.start,
            None => self.end,
        }
    }
}

/// A unit as last painted.
#[derive(Clone)]
pub struct Unit {
    pub text: String,
    pub joiner: &'static str,
    pub location: Location,
    pub bounds: Bounds<Pixels>,
    /// Each line's top and height, in the window.
    pub lines: Vec<(Pixels, Pixels)>,
    pub runs: Vec<Run>,
}

impl Unit {
    /// The byte nearest a point.
    pub fn byte_at(&self, p: Point<Pixels>) -> usize {
        if self.lines.is_empty() {
            return 0;
        }
        let line = self.lines.iter().position(|(top, h)| p.y < *top + *h).unwrap_or(self.lines.len() - 1);
        let runs: Vec<&Run> = self.runs.iter().filter(|r| r.line == line).collect();
        let Some(first) = runs.first() else { return self.runs.iter().rev().find(|r| r.line < line).map_or(0, |r| r.end) };
        if p.x <= first.x {
            return first.start;
        }
        for (i, run) in runs.iter().enumerate() {
            if p.x <= run.x + run.width {
                return run.byte_at(p.x);
            }
            // Between this run and the next: the space after it.
            if let Some(next) = runs.get(i + 1)
                && p.x < next.x
            {
                return if p.x < (run.x + run.width + next.x) / 2. { run.end } else { next.start };
            }
        }
        runs.last().map_or(0, |r| r.end)
    }

    /// The rectangles that show `start..end` selected.
    pub fn rects(&self, start: usize, end: usize) -> Vec<Bounds<Pixels>> {
        let mut out = Vec::new();
        for (line, (top, height)) in self.lines.iter().enumerate() {
            let runs: Vec<&Run> = self.runs.iter().filter(|r| r.line == line).collect();
            let mut span: Option<(Pixels, Pixels)> = None;
            for (i, run) in runs.iter().enumerate() {
                if run.end <= start || run.start >= end {
                    // An empty run (a blank code line) inside the selection still shows a sliver.
                    if run.start == run.end && run.start >= start && run.start < end {
                        span = Some((run.x, run.x + px(6.)));
                    }
                    continue;
                }
                let x0 = run.x_for(start.max(run.start));
                let mut x1 = run.x_for(end.min(run.end));
                // The space to the next run, when the selection goes on past it.
                if end > run.end
                    && let Some(next) = runs.get(i + 1)
                {
                    x1 = next.x;
                }
                span = Some(match span {
                    Some((a, b)) => (a.min(x0), b.max(x1)),
                    None => (x0, x1),
                });
            }
            if let Some((a, b)) = span
                && b > a
            {
                out.push(Bounds::new(point(a, *top), size(b - a, *height)));
            }
        }
        out
    }
}

/// How a press selects as it's dragged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Grain {
    #[default]
    Character,
    Word,
    Unit,
}

/// The page's selection, and its units as last painted.
#[derive(Default)]
pub struct Selection {
    pub units: BTreeMap<usize, Unit>,
    /// Where the selection started and where it ends now: (unit, byte).
    pub anchor: Option<(usize, usize)>,
    pub focus: Option<(usize, usize)>,
    dragging: bool,
    grain: Grain,
    /// The word or unit the press selected, kept whole while dragging.
    pressed: Option<((usize, usize), (usize, usize))>,
    /// Find's matches (unit, start, end) in document order, and the current one.
    found: Vec<(usize, usize, usize)>,
    found_current: Option<usize>,
    /// Find's marks: every match, and the current one.
    pub found_colors: (Hsla, Hsla),
}

/// What's selected: its text and where it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Selected {
    pub text: String,
    /// Where it starts and ends.
    pub start: Location,
    pub end: Location,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Selection {
    pub fn set_found(&mut self, found: Vec<(usize, usize, usize)>, current: Option<usize>) {
        self.found = found;
        self.found_current = current;
    }

    pub fn found(&self) -> &[(usize, usize, usize)] {
        &self.found
    }

    pub fn found_current(&self) -> Option<usize> {
        self.found_current
    }

    /// Find's marks on unit `index`: its matches' rectangles, each with its colour.
    pub fn found_rects(&self, index: usize, unit: &Unit) -> Vec<(Bounds<Pixels>, Hsla)> {
        let mut out = Vec::new();
        let first = self.found.partition_point(|(u, _, _)| *u < index);
        for (i, (u, a, b)) in self.found.iter().enumerate().skip(first) {
            if *u != index {
                break;
            }
            let color = if self.found_current == Some(i) { self.found_colors.1 } else { self.found_colors.0 };
            out.extend(unit.rects(*a, *b).into_iter().map(|r| (r, color)));
        }
        out
    }

    pub fn register(&mut self, index: usize, unit: Unit) {
        self.units.insert(index, unit);
    }

    /// The units drawn last time are forgotten as a new render starts.
    pub fn clear_units(&mut self) {
        self.units.clear();
    }

    pub fn clear(&mut self) {
        self.anchor = None;
        self.focus = None;
        self.pressed = None;
        self.dragging = false;
    }

    fn ordered(&self) -> Option<((usize, usize), (usize, usize))> {
        let (a, f) = (self.anchor?, self.focus?);
        Some(if a <= f { (a, f) } else { (f, a) })
    }

    /// Something is selected (not just a caret).
    pub fn has_range(&self) -> bool {
        self.ordered().is_some_and(|(a, b)| a != b)
    }

    /// The bytes of unit `index` that are selected.
    pub fn range_in(&self, index: usize) -> Option<(usize, usize)> {
        let (start, end) = self.ordered()?;
        if start == end || index < start.0 || index > end.0 {
            return None;
        }
        let len = self.units.get(&index).map_or(usize::MAX, |u| u.text.len());
        let from = if index == start.0 { start.1 } else { 0 };
        let to = if index == end.0 { end.1 } else { len };
        (to > from).then_some((from, to))
    }

    /// The selected text, units joined (paragraphs by a blank line, code
    /// lines by a line break, table cells by a tab), and where it is.
    pub fn selected(&self) -> Option<Selected> {
        let (start, end) = self.ordered()?;
        if start == end {
            return None;
        }
        let mut text = String::new();
        let mut first = true;
        for (index, unit) in self.units.range(start.0..=end.0) {
            let from = if *index == start.0 { start.1.min(unit.text.len()) } else { 0 };
            let to = if *index == end.0 { end.1.min(unit.text.len()) } else { unit.text.len() };
            let (from, to) = (floor_char(&unit.text, from), floor_char(&unit.text, to));
            if to < from {
                continue;
            }
            if !first {
                text.push_str(unit.joiner);
            }
            first = false;
            text.push_str(&unit.text[from..to]);
        }
        let location = |i: usize| self.units.get(&i).map(|u| u.location.clone()).unwrap_or_default();
        (!text.is_empty()).then(|| Selected { text, start: location(start.0), end: location(end.0) })
    }

    /// Where the selection ends on screen, as last painted: its last line's
    /// box (the Add to Tutor toolbar hangs from it). None while dragging.
    pub fn end_rect(&self) -> Option<Bounds<Pixels>> {
        if self.dragging {
            return None;
        }
        let (_, end) = self.ordered().filter(|(a, b)| a != b)?;
        // The last unit holding selected text (the end may sit at a unit's very start).
        let (index, (from, to)) = self.units.range(..=end.0).rev().find_map(|(i, _)| self.range_in(*i).map(|r| (*i, r)))?;
        self.units.get(&index)?.rects(from, to).into_iter().last()
    }

    /// The unit and byte at a point: the unit under it (`strict`), or else the nearest.
    pub fn hit(&self, p: Point<Pixels>, strict: bool) -> Option<(usize, usize)> {
        let pad = px(3.);
        let inside =
            |b: &Bounds<Pixels>| p.x >= b.left() - pad && p.x <= b.right() + pad && p.y >= b.top() - pad && p.y <= b.bottom() + pad;
        if let Some((i, unit)) = self.units.iter().find(|(_, u)| inside(&u.bounds)) {
            return Some((*i, unit.byte_at(p)));
        }
        if strict {
            return None;
        }
        // Nearest: a unit level with the point, else the closest above or below.
        let distance = |b: &Bounds<Pixels>| {
            let dy = if p.y < b.top() {
                b.top() - p.y
            } else if p.y > b.bottom() {
                p.y - b.bottom()
            } else {
                px(0.)
            };
            let dx = if p.x < b.left() {
                b.left() - p.x
            } else if p.x > b.right() {
                p.x - b.right()
            } else {
                px(0.)
            };
            (f32::from(dy), f32::from(dx))
        };
        let (i, unit) = self
            .units
            .iter()
            .min_by(|a, b| distance(&a.1.bounds).partial_cmp(&distance(&b.1.bounds)).unwrap_or(std::cmp::Ordering::Equal))?;
        Some((*i, unit.byte_at(p)))
    }

    fn word_around(&self, at: (usize, usize)) -> ((usize, usize), (usize, usize)) {
        let Some(unit) = self.units.get(&at.0) else { return (at, at) };
        let text = &unit.text;
        let i = floor_char(text, at.1.min(text.len()));
        let here = text[i..].chars().next().or_else(|| text[..i].chars().next_back());
        let Some(c) = here else { return (at, at) };
        if !is_word(c) {
            let end = (i + c.len_utf8()).min(text.len());
            return ((at.0, i), (at.0, end));
        }
        let start = text[..i].char_indices().rev().take_while(|(_, c)| is_word(*c)).last().map_or(i, |(j, _)| j);
        let end = text[i..].char_indices().find(|(_, c)| !is_word(*c)).map_or(text.len(), |(j, _)| i + j);
        ((at.0, start), (at.0, end))
    }

    /// A press at `p`: a caret (or a word, or the unit), or the selection
    /// extended to it with shift. Gives whether it landed on text.
    pub fn press(&mut self, p: Point<Pixels>, clicks: usize, shift: bool) -> bool {
        let Some(at) = self.hit(p, !shift) else {
            self.clear();
            return false;
        };
        self.dragging = true;
        if shift && self.anchor.is_some() {
            self.focus = Some(at);
            self.grain = Grain::Character;
            self.pressed = None;
            return true;
        }
        match clicks {
            2 => {
                let (a, b) = self.word_around(at);
                (self.anchor, self.focus, self.grain, self.pressed) = (Some(a), Some(b), Grain::Word, Some((a, b)));
            }
            n if n >= 3 => {
                let len = self.units.get(&at.0).map_or(0, |u| u.text.len());
                let (a, b) = ((at.0, 0), (at.0, len));
                (self.anchor, self.focus, self.grain, self.pressed) = (Some(a), Some(b), Grain::Unit, Some((a, b)));
            }
            _ => {
                (self.anchor, self.focus, self.grain, self.pressed) = (Some(at), Some(at), Grain::Character, None);
            }
        }
        true
    }

    /// The pointer dragged to `p`: the selection follows it.
    pub fn drag_to(&mut self, p: Point<Pixels>) -> bool {
        if !self.dragging {
            return false;
        }
        let Some(at) = self.hit(p, false) else { return false };
        let before = (self.anchor, self.focus);
        match (self.grain, self.pressed) {
            (Grain::Character, _) | (_, None) => self.focus = Some(at),
            (grain, Some((a, b))) => {
                let (wa, wb) = if grain == Grain::Word {
                    self.word_around(at)
                } else {
                    ((at.0, 0), (at.0, self.units.get(&at.0).map_or(0, |u| u.text.len())))
                };
                if at < a {
                    (self.anchor, self.focus) = (Some(b), Some(wa));
                } else {
                    (self.anchor, self.focus) = (Some(a), Some(wb.max(b)));
                }
            }
        }
        before != (self.anchor, self.focus)
    }

    pub fn release(&mut self) {
        self.dragging = false;
    }

    pub fn dragging(&self) -> bool {
        self.dragging
    }
}

/// How far to scroll this frame for a drag at `p`: up (negative) above the
/// page's view, down below it, nothing inside; up to 40 px a frame.
fn edge_speed(scroll: &ScrollHandle, p: Point<Pixels>) -> f32 {
    let view = scroll.bounds();
    if view.size.height <= px(0.) {
        return 0.;
    }
    let edge = px(24.);
    let (top, bottom) = (view.top() + edge, view.bottom() - edge);
    let speed = |past: Pixels| (f32::from(past) / 3.).clamp(2., 40.);
    if p.y < top {
        -speed(top - p.y)
    } else if p.y > bottom {
        speed(p.y - bottom)
    } else {
        0.
    }
}

fn floor_char(text: &str, mut i: usize) -> usize {
    i = i.min(text.len());
    while i > 0 && !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

// ---------- a code listing's line, selectable ----------

/// One line of a code listing: shaped whole, in rows when it wraps (a
/// program's output), its text selectable as a unit.
pub struct CodeLine {
    text: SharedString,
    runs: Vec<TextRun>,
    font_size: Pixels,
    line_height: Pixels,
    wrap: bool,
    slot: Option<Slot>,
    selection_color: Hsla,
}

impl CodeLine {
    pub fn new(
        text: SharedString,
        runs: Vec<TextRun>,
        font_size: Pixels,
        line_height: Pixels,
        wrap: bool,
        slot: Option<Slot>,
        selection_color: Hsla,
    ) -> CodeLine {
        CodeLine { text, runs, font_size, line_height, wrap, slot, selection_color }
    }

    /// The line in rows no wider than `width` (broken after a space when it can be), with each row's first byte.
    fn rows(&self, width: Option<Pixels>, window: &mut Window) -> Vec<(usize, Rc<ShapedLine>)> {
        let line = window.text_system().shape_line(self.text.clone(), self.font_size, &self.runs, None);
        let Some(width) = width.filter(|_| self.wrap) else { return vec![(0, Rc::new(line))] };
        let mut out = Vec::new();
        let mut rest = line;
        let mut at = 0;
        while rest.width > width && rest.len() > 1 {
            let mut cut = rest.closest_index_for_x(width).max(1);
            let text = rest.text.to_string();
            cut = cut.min(text.len());
            while cut > 0 && !text.is_char_boundary(cut) {
                cut -= 1;
            }
            if let Some(space) = text[..cut].rfind(' ').filter(|s| *s > 0) {
                cut = space + 1;
            }
            if cut == 0 {
                break;
            }
            let (head, tail) = rest.split_at(cut);
            out.push((at, head));
            at += cut;
            rest = tail;
        }
        out.push((at, rest));
        out.into_iter().map(|(at, line)| (at, Rc::new(line))).collect()
    }
}

impl IntoElement for CodeLine {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

pub struct CodeLineState {
    rows: Rc<RefCell<Option<(Option<Pixels>, Vec<(usize, Rc<ShapedLine>)>)>>>,
}

impl Element for CodeLine {
    type RequestLayoutState = CodeLineState;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, CodeLineState) {
        let rows: Rc<RefCell<Option<(Option<Pixels>, Vec<(usize, Rc<ShapedLine>)>)>>> = Rc::default();
        let slot = rows.clone();
        let this = CodeLine {
            text: self.text.clone(),
            runs: self.runs.clone(),
            font_size: self.font_size,
            line_height: self.line_height,
            wrap: self.wrap,
            slot: None,
            selection_color: self.selection_color,
        };
        let mut style = Style::default();
        if self.wrap {
            style.size.width = relative(1.).into();
        }
        style.flex_shrink = 0.;
        let line_height = self.line_height;
        let wrap = self.wrap;
        let id = window.request_measured_layout(style, move |known, available, window, _| {
            let width = if wrap {
                Some(known.width.unwrap_or(match available.width {
                    AvailableSpace::Definite(w) => w,
                    _ => px(10_000.),
                }))
            } else {
                None
            };
            let laid = this.rows(width, window);
            let widest = laid.iter().map(|(_, l)| l.width).fold(px(0.), Pixels::max);
            let n = laid.len().max(1);
            *slot.borrow_mut() = Some((width, laid));
            size(width.unwrap_or(widest.ceil()), line_height * n as f32)
        });
        (id, CodeLineState { rows })
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut CodeLineState,
        window: &mut Window,
        _: &mut App,
    ) {
        let width = self.wrap.then_some(bounds.size.width);
        let fresh = !state.rows.borrow().as_ref().is_some_and(|(w, _)| *w == width);
        if fresh {
            let laid = self.rows(width, window);
            *state.rows.borrow_mut() = Some((width, laid));
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut CodeLineState,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let rows = state.rows.borrow();
        let Some((_, rows)) = rows.as_ref() else { return };
        let mut unit_runs = Vec::new();
        let mut lines = Vec::new();
        for (i, (start, row)) in rows.iter().enumerate() {
            let top = bounds.origin.y + self.line_height * i as f32;
            lines.push((top, self.line_height));
            unit_runs.push(Run {
                start: *start,
                end: start + row.len(),
                line: i,
                x: bounds.origin.x,
                width: row.width,
                shaped: Some(row.clone()),
            });
        }
        if let Some(slot) = &self.slot {
            // A blank line is drawn as one space; it copies as nothing.
            let text = if &*self.text == " " { String::new() } else { self.text.to_string() };
            let unit = Unit { text, joiner: slot.joiner, location: slot.location.clone(), bounds, lines, runs: unit_runs };
            let mut layer = slot.layer.borrow_mut();
            for (rect, color) in layer.found_rects(slot.index, &unit) {
                window.paint_quad(fill(rect, color).corner_radii(px(2.)));
            }
            let range = layer.range_in(slot.index);
            if let Some((a, b)) = range {
                for rect in unit.rects(a, b) {
                    window.paint_quad(fill(rect, self.selection_color));
                }
            }
            layer.register(slot.index, unit);
        }
        if !window.content_mask().bounds.intersects(&bounds) {
            return;
        }
        for (i, (_, row)) in rows.iter().enumerate() {
            let origin = point(bounds.origin.x, bounds.origin.y + self.line_height * i as f32);
            let _ = row.paint(origin, self.line_height, TextAlign::Left, None, window, cx);
        }
    }
}

// ---------- the pane: pressing, dragging, copying ----------

impl LearnPane {
    pub fn explainer_press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_ref() else { return };
        let had = state.selection.borrow().has_range();
        let on_text = state.selection.borrow_mut().press(event.position, event.click_count, event.modifiers.shift);
        // The page takes focus (for ⌘C), unless the press just focused a figure's text field.
        if on_text || !state.focus.contains_focused(window, cx) {
            state.focus.focus(window, cx);
        }
        if had || on_text {
            cx.notify();
        }
    }

    /// The pointer moved anywhere in the window (heard window-wide, so a
    /// drag carries on past the page's edges).
    pub fn explainer_pointer_moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_ref() else { return };
        if !state.selection.borrow().dragging() {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            state.selection.borrow_mut().release();
            state.drag_pointer.set(None);
            return;
        }
        state.drag_pointer.set(Some(event.position));
        if state.selection.borrow_mut().drag_to(event.position) {
            cx.notify();
        }
        // A visual in a chat has no scroll of its own: the chat's list scrolls.
        if self.inline.is_none() && edge_speed(&state.scroll, event.position) != 0. && state.autoscroll.is_none() {
            self.start_autoscroll(cx);
        }
    }

    pub fn explainer_pointer_up(&mut self, cx: &mut Context<Self>) {
        if let Some(state) = self.explainer.as_mut() {
            // A selection just made: its Add to Tutor toolbar shows now.
            if state.selection.borrow().dragging() && state.selection.borrow().has_range() {
                cx.notify();
            }
            state.selection.borrow_mut().release();
            state.drag_pointer.set(None);
            state.autoscroll = None;
        }
        self.explainer_release(cx);
    }

    /// While a selection is dragged past the page's top or bottom edge, the
    /// page scrolls (faster the further past) and the selection follows.
    fn start_autoscroll(&mut self, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(16)).await;
                let going = this
                    .update(cx, |this, cx| {
                        let Some(state) = this.explainer.as_mut() else { return false };
                        let Some(pointer) = state.drag_pointer.get().filter(|_| state.selection.borrow().dragging()) else {
                            state.autoscroll = None;
                            return false;
                        };
                        let speed = edge_speed(&state.scroll, pointer);
                        if speed == 0. {
                            state.autoscroll = None;
                            return false;
                        }
                        let offset = state.scroll.offset();
                        let max = state.scroll.max_offset().y;
                        let y = (offset.y - px(speed)).clamp(-max, px(0.));
                        if y != offset.y {
                            state.scroll.set_offset(point(offset.x, y));
                        }
                        // The units moved with the page: the selection follows the pointer over them.
                        state.selection.borrow_mut().drag_to(pointer);
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !going {
                    break;
                }
            }
        });
        if let Some(state) = self.explainer.as_mut() {
            state.autoscroll = Some(task);
        }
    }

    /// ⌘C: the selection as plain text.
    pub fn copy_explainer_selection(&mut self, _: &CopyExplainerSelection, _: &mut Window, cx: &mut Context<Self>) {
        let selected = self.explainer.as_ref().and_then(|e| e.selection.borrow().selected());
        match selected {
            Some(selected) => crate::app_clipboard::write_text(selected.text, cx),
            None => cx.propagate(),
        }
    }

    /// What's selected on the open explainer, and where.
    pub fn explainer_selection(&self) -> Option<Selected> {
        self.explainer.as_ref()?.selection.borrow().selected()
    }

    /// Verification runs: the units drawn (their text, location and bounds).
    pub fn explainer_units_for_test(&self) -> Vec<(usize, String, Location, Bounds<Pixels>)> {
        self.explainer
            .as_ref()
            .map(|e| e.selection.borrow().units.iter().map(|(i, u)| (*i, u.text.clone(), u.location.clone(), u.bounds)).collect())
            .unwrap_or_default()
    }

    /// Verification runs: the window point of a byte in a unit.
    pub fn explainer_point_for_test(&self, unit: usize, byte: usize) -> Option<Point<Pixels>> {
        let state = self.explainer.as_ref()?;
        let selection = state.selection.borrow();
        let u = selection.units.get(&unit)?;
        let run = u.runs.iter().find(|r| byte >= r.start && byte <= r.end)?;
        let (top, height) = u.lines.get(run.line)?;
        Some(point(run.x_for(byte), *top + *height / 2.))
    }
}
