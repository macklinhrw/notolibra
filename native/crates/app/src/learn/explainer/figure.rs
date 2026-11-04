//! A figure's card: in its frame's order, the controls (above, if asked),
//! the parts placed before, the drawing (scaled down to fit, never up), the
//! controls, the readout, the parts placed after, then the caption.
//! Controls send their events to the engine (`live`); handles in the
//! drawing are dragged.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use learn::explainer::doc::{Block, Figure, FigureContent, Inline};
use serde_json::{Value, json};

use super::engine::{Control, Fonts, Frame, Mounted, Part};
use super::flow::Align;
use super::palette::Palette;
use super::view::{Draw, Item, Place, Text, stack};

impl Draw<'_> {
    pub fn figure(&self, figure: &Figure, avail: f32, inside_details: bool, window: &mut Window) -> AnyElement {
        let pal = self.pal;
        // `figure { padding: 18px 20px 14px }`, `figure.small` 14 18 10, in a folded section 12 14 8.
        let (top, side, bottom) = if inside_details {
            (12., 14., 8.)
        } else if figure.small {
            (14., 18., 10.)
        } else {
            (18., 20., 14.)
        };
        let width = if figure.small { avail.min(self.prose_width) } else { avail };
        let inner = width - 2. * side - 2.;
        let mut items: Vec<Item> = Vec::new();
        match &figure.content {
            FigureContent::Program(i) => match self.loaded.figures.get(*i) {
                Some(Mounted::Frame(frame)) => self.unselectable(|| self.frame(*i, frame, inner, window, &mut items)),
                Some(Mounted::Failed(error)) => items.push(Item::new(self.stopped(error), 0., 0.)),
                None => {}
            },
            FigureContent::Table(table) => items.push(Item::new(self.table(table, inner, window), 0., 0.)),
            FigureContent::Code(code) => items.push(Item::new(self.code(code, inner, window), 0., 10.)),
            FigureContent::Image(image) => self.block(&Block::Image(image.clone()), Place::Figure, inner, window, &mut items),
            FigureContent::Blocks(blocks) => {
                for block in blocks {
                    self.block(block, Place::Figure, inner, window, &mut items);
                }
                // `figure > .pre:first-child { margin-top: 0 }`.
                if let Some(first) = items.first_mut() {
                    first.top = 0.;
                }
            }
        }
        if let Some(caption) = &figure.caption {
            let text = Text { color: pal.muted, bold_color: Some(pal.ink), ..self.ui_text(14., 21.7) };
            let mut inlines = Vec::new();
            if let Some(n) = figure.number {
                inlines.push(Inline::Bold(vec![Inline::Text(format!("Figure {n}. "))]));
            }
            inlines.extend(caption.iter().cloned());
            let element = div().w_full().border_t_1().border_color(pal.line).pt(px(10.)).child(self.paragraph(&inlines, &text, Align::Left));
            items.push(Item::new(element, 12., 0.));
        }
        // Where the card was drawn (window coordinates), for agents' pictures (`agent_view`).
        let cards = self.page.live.cards.clone();
        let index = figure.index;
        let record = canvas(move |b, _, _| {
            cards.borrow_mut().insert(index, b);
        }, |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        div()
            .relative()
            .w_full()
            .bg(if inside_details { pal.bg } else { pal.card })
            .border_1()
            .border_color(pal.line)
            .rounded(px(14.))
            .pt(px(top))
            .px(px(side))
            .pb(px(bottom))
            .child(stack(items, false))
            .child(record)
            .into_any_element()
    }

    fn stopped(&self, error: &str) -> AnyElement {
        div()
            .w_full()
            .font_family(self.mono.clone())
            .text_size(self.sz(14.))
            .line_height(self.sz(20.))
            .text_color(self.pal.class("red").unwrap_or(self.c.danger))
            .child(format!("This figure stopped: {error}"))
            .into_any_element()
    }

    fn frame(&self, place: usize, frame: &Frame, inner: f32, window: &mut Window, items: &mut Vec<Item>) {
        let controls = (!frame.controls.is_empty()).then(|| self.controls(place, &frame.controls));
        let mut controls = controls;
        if frame.controls_above
            && let Some(row) = controls.take()
        {
            items.push(Item::new(row, 0., 10.));
        }
        for part in &frame.before {
            self.part(part, frame.error.is_some(), inner, window, items);
        }
        if frame.drawing && frame.width > 0. && frame.height > 0. {
            let draggable = frame.error.is_none() && frame.shapes.iter().any(has_handle);
            let drawing = Drawing {
                shapes: Rc::new(frame.shapes.clone()),
                width: frame.width,
                height: frame.height,
                palette: self.pal,
                fonts: self.fonts.clone(),
                drag: draggable.then(|| DragTarget { place, entity: self.entity.clone(), dragging: self.page.live.drag.clone(), drawn: self.page.live.drawings.clone() }),
            };
            items.push(Item::new(drawing, 0., 0.));
        }
        if let Some(row) = controls {
            items.push(Item::new(row, 10., 0.));
        }
        if frame.error.is_none()
            && let Some(readout) = &frame.readout
        {
            let blocks = self.page.fragment(readout);
            // Its text selects (and Find finds it) as the page's does.
            let content = self.selectable(|| self.as_kind("readout", || stack(self.blocks(&blocks, Place::Readout, inner - 28., window), false)));
            // A changed readout fades up into place (`fadeUp .3s ease`).
            let (opacity, below) = self.page.readout_fade(place, self.reduce_motion);
            let element = div().w_full().min_h(px(48.)).bg(self.pal.raised).rounded(px(10.)).px(px(14.)).py(px(10.)).relative().top(px(below)).opacity(opacity).child(content);
            items.push(Item::new(element, 8., 0.));
        }
        for part in &frame.after {
            self.part(part, frame.error.is_some(), inner, window, items);
        }
        if let Some(error) = &frame.error {
            items.push(Item::new(self.stopped(error), 0., 0.));
        }
    }

    /// A control row, as last shown; each control sends its event.
    fn controls(&self, place: usize, controls: &[Control]) -> AnyElement {
        let pal = self.pal;
        let label_text = Text { weight: FontWeight::SEMIBOLD, ..self.ui_text(14., 18.) };
        let muted = |s: String| div().flex_none().text_size(self.sz(14.)).font_family(self.sans.clone()).text_color(pal.muted).child(s);
        let send = |event: Value| {
            let entity = self.entity.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                let event = event.clone();
                let _ = entity.update(cx, |pane, cx| pane.explainer_event(place, event, cx));
            }
        };
        let id = |control: &str, part: &str| ElementId::Name(format!("explainer-f{place}-{control}-{part}").into());
        // `button`: hovered, its border ink; disabled, faded and inert.
        let button = |html: &str, on: bool, disabled: bool, key: ElementId, event: Value| {
            let inlines = self.page.inline_fragment(html);
            let text = Text { color: if on { pal.class("blue").unwrap_or(pal.ink) } else { pal.ink }, ..label_text.clone() };
            let name = match &key {
                ElementId::Name(n) => n.to_string(),
                _ => String::new(),
            };
            let bounds = self.page.live.bounds.clone();
            let record = canvas(move |b, _, _| {
                bounds.borrow_mut().insert(name.clone(), b);
            }, |_, _, _, _| {})
            .absolute()
            .top_0()
            .left_0()
            .size_full();
            let b = self.button_box(self.label(&inlines, &text), on, disabled).relative().child(record).id(key);
            if disabled { b } else { b.cursor_pointer().hover(move |s| s.border_color(if on { pal.class("blue").unwrap_or(pal.ink) } else { pal.ink })).on_click(send(event)) }
        };
        let mut row = div().w_full().flex().flex_wrap().items_center().gap(px(10.));
        for control in controls {
            match control {
                Control::Button { id: cid, label, disabled, on } => row = row.child(button(label, *on, *disabled, id(cid, "b"), json!({ "k": "click", "control": cid }))),
                Control::Play { id: cid, label, playing, .. } => row = row.child(button(&escape(label), *playing, false, id(cid, "p"), json!({ "k": "click", "control": cid }))),
                Control::Choice { id: cid, label, options, value } => {
                    if let Some(label) = label {
                        row = row.child(muted(label.clone()));
                    }
                    for (n, (v, l)) in options.iter().enumerate() {
                        row = row.child(button(l, v == value, false, id(cid, &format!("o{n}")), json!({ "k": "choose", "control": cid, "value": v })));
                    }
                }
                Control::Stepper { id: cid, value, count, word } => {
                    let (k, n) = (*value as i64, (*count as i64).max(1));
                    row = row.child(button("◀ Back", false, k == 0, id(cid, "back"), json!({ "k": "click", "control": format!("{cid}:back") })));
                    row = row.child(button("Next ▶", false, k >= n - 1, id(cid, "next"), json!({ "k": "click", "control": format!("{cid}:next") })));
                    row = row.child(div().flex_none().text_size(self.sz(13.)).font_family(self.mono.clone()).text_color(pal.muted).child(format!("{word} {} of {n}", k + 1)));
                }
                Control::Slider { id: cid, label, min, max, step, value } => {
                    let (lo, hi) = (number(min).unwrap_or(0.), number(max).unwrap_or(1.));
                    // `step: 'any'`: as fine as the slider can tell apart.
                    let step = number(step).filter(|s| *s > 0.).unwrap_or((hi - lo).abs() / 1000.);
                    let entity = self.entity.clone();
                    let control_id = cid.clone();
                    let slider = ui::Slider::new(id(cid, "s"), *value as f32).range(lo as f32, hi as f32).step(step as f32).w(px(220.)).on_change(move |v, _, cx| {
                        // Back on the step grid in full precision, as a range input's value reads.
                        let snapped = lo + (((*v as f64) - lo) / step).round() * step;
                        let decimals = step_decimals(step);
                        let value = (snapped * 10f64.powi(decimals)).round() / 10f64.powi(decimals);
                        let event = json!({ "k": "input", "control": control_id, "value": value });
                        let _ = entity.update(cx, |pane, cx| pane.explainer_event(place, event, cx));
                    });
                    row = row.child(div().flex_none().flex().items_center().gap(px(8.)).child(muted(label.clone())).child(slider));
                }
                Control::Toggle { id: cid, label, value } => {
                    let entity = self.entity.clone();
                    let control_id = cid.clone();
                    let check = ui::Checkbox::new(id(cid, "t")).checked(*value).color(pal.class("blue").unwrap_or(pal.ink)).label(label.clone()).on_change(move |checked, _, cx| {
                        let event = json!({ "k": "input", "control": control_id, "value": *checked });
                        let _ = entity.update(cx, |pane, cx| pane.explainer_event(place, event, cx));
                    });
                    row = row.child(div().flex_none().text_size(self.sz(14.)).text_color(pal.muted).child(check));
                }
                Control::Input { id: cid, label, value, placeholder } => {
                    let input = self.page.live.inputs.borrow().get(&(place, cid.clone())).cloned();
                    let field = match input {
                        Some(input) => ui::TextField::input(&input).w(px(200.)).into_any_element(),
                        None => div().w(px(200.)).px(px(10.)).py(px(6.)).rounded(px(8.)).border_1().border_color(pal.edge).bg(pal.bg).text_size(self.sz(14.)).text_color(if value.is_empty() { pal.muted } else { pal.ink }).child(if value.is_empty() { placeholder.clone() } else { value.clone() }).into_any_element(),
                    };
                    let (bounds, name) = (self.page.live.bounds.clone(), format!("explainer-f{place}-{cid}-i"));
                    let record = canvas(move |b, _, _| {
                        bounds.borrow_mut().insert(name.clone(), b);
                    }, |_, _, _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full();
                    let mut group = div().flex_none().flex().items_center().gap(px(8.));
                    if !label.is_empty() {
                        group = group.child(muted(label.clone()));
                    }
                    row = row.child(group.child(div().relative().child(field).child(record)));
                }
                Control::Unknown => {}
            }
        }
        row.into_any_element()
    }

    /// A code panel, a panel or a legend. When the figure stopped on
    /// mounting, code panels are empty and panels unset, as in the browser.
    fn part(&self, part: &Part, stopped: bool, inner: f32, window: &mut Window, items: &mut Vec<Item>) {
        let pal = self.pal;
        match part {
            Part::Code { lines, current, marks, .. } => {
                let current: Vec<i64> = current.iter().filter_map(|v| v.as_f64().map(|n| n as i64)).collect();
                let mut column = div().flex().flex_col().min_w_full();
                if !stopped {
                    for (i, line) in lines.iter().enumerate() {
                        let n = i as i64 + 1;
                        let mark = marks.get(&n.to_string()).map(String::as_str);
                        let colour = match mark {
                            Some("deleted" | "changed") => pal.class("red"),
                            Some("added") => pal.class("green"),
                            _ => None,
                        };
                        let inlines = self.code_inlines(line);
                        // A selectable code line, as a listing's.
                        let (text, mut runs) = self.code_runs(&inlines, colour);
                        if mark == Some("deleted") {
                            for run in &mut runs {
                                run.strikethrough = Some(StrikethroughStyle { thickness: px(1.), color: Some(run.color) });
                            }
                        }
                        let text = if text.is_empty() { " ".to_owned() } else { text };
                        let text = self.selectable(|| {
                            self.as_kind("code", || {
                                if i > 0 {
                                    self.joiner.set(Some("\n"));
                                }
                                super::select::CodeLine::new(text.into(), runs, px(14.), px(22.4), false, self.slot(), self.selection_color)
                            })
                        });
                        let on = current.contains(&n);
                        column = column.child(
                            div()
                                .min_h(px(22.4))
                                .px(px(6.))
                                .rounded(px(4.))
                                .whitespace_nowrap()
                                .when(on, |d| d.bg(pal.raised).border_1().border_color(pal.ink).mx(px(-1.)))
                                .when(mark == Some("pending"), |d| d.opacity(0.4))
                                .child(text),
                        );
                    }
                }
                let element = div()
                    .w_full()
                    .bg(pal.bg)
                    .border_1()
                    .border_color(pal.line)
                    .rounded(px(10.))
                    .px(px(10.))
                    .py(px(8.))
                    .font_family(self.mono.clone())
                    .text_size(self.sz(14.))
                    .line_height(self.sz(22.4))
                    .text_color(pal.ink)
                    .child(div().id(self.id("code-panel")).w_full().overflow_x_scroll().child(column));
                items.push(Item::new(element, 10., 10.));
            }
            Part::Panel { html, .. } => {
                if stopped {
                    return;
                }
                let Some(html) = html else { return };
                let blocks = self.page.fragment(html);
                let content = self.selectable(|| self.as_kind("panel", || stack(self.blocks(&blocks, Place::Readout, inner, window), false)));
                items.push(Item::new(div().w_full().child(content), 8., 0.));
            }
            Part::Legend { items: keys, .. } => {
                let text = Text { color: pal.muted, ..self.ui_text(14., 21.) };
                let mut row = div().w_full().flex().flex_wrap().gap_x(px(16.)).gap_y(px(6.));
                for (colour, html) in keys {
                    let swatch = super::paint::color_of(&pal, colour).unwrap_or(pal.muted);
                    let inlines = self.page.inline_fragment(html);
                    row = row.child(div().flex_none().flex().items_center().gap(px(6.)).child(div().w(px(14.)).h(px(4.)).rounded(px(2.)).bg(swatch)).child(self.label(&inlines, &text)));
                }
                items.push(Item::new(row, 4., 10.));
            }
            Part::Unknown => {}
        }
    }

    /// A code panel's line of HTML (its comment in `span.comment`) as inlines, spaces kept.
    fn code_inlines(&self, line: &str) -> learn::explainer::doc::Inlines {
        let html = format!("<pre>{}</pre>", line.replace("class=\"comment\"", "class=\"muted\""));
        match self.page.fragment(&html).first() {
            Some(Block::Code(code)) => code.lines.first().cloned().unwrap_or_default(),
            _ => vec![Inline::Text(line.to_owned())],
        }
    }
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

/// How many decimals a slider's step has (0.01 → 2), so a value reads as a range input's does.
fn step_decimals(step: f64) -> i32 {
    let text = format!("{step}");
    text.split_once('.').map_or(0, |(_, d)| d.len() as i32).min(12)
}

/// A shape (or a shape in a group) that can be dragged.
fn has_handle(shape: &Value) -> bool {
    shape.get("drag").is_some_and(|d| !d.is_null()) || shape.get("children").and_then(Value::as_array).is_some_and(|c| c.iter().any(has_handle))
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// A frame's drawing: as wide as the figure's coordinates, or the room it
/// has if that's less; its height kept in proportion.
pub struct Drawing {
    pub shapes: Rc<Vec<Value>>,
    pub width: f32,
    pub height: f32,
    pub palette: Palette,
    pub fonts: Fonts,
    /// Its handles drag (when it has any).
    pub drag: Option<DragTarget>,
}

/// Where a drawing's drags go.
pub struct DragTarget {
    pub place: usize,
    pub entity: WeakEntity<crate::learn::pane::LearnPane>,
    /// The handle being dragged, page-wide.
    pub dragging: Rc<RefCell<Option<(usize, Value)>>>,
    /// Where each draggable drawing was drawn: its origin and scale.
    pub drawn: Rc<RefCell<std::collections::HashMap<usize, (Point<Pixels>, f32)>>>,
}

impl IntoElement for Drawing {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for Drawing {
    type RequestLayoutState = ();
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, _: &mut App) -> (LayoutId, ()) {
        // As wide as its container (the figure's inside); drawn centred in it, at most `width` wide.
        let (w, h) = (self.width, self.height);
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let id = window.request_measured_layout(style, move |known, available, _, _| {
            let room = known.width.unwrap_or(match available.width {
                AvailableSpace::Definite(room) => room,
                _ => px(w),
            });
            let width = px(w).min(room);
            size(room, width * (h / w))
        });
        (id, ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, _: &mut App) -> Option<Hitbox> {
        self.drag.is_some().then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal))
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), hitbox: &mut Option<Hitbox>, window: &mut Window, cx: &mut App) {
        let width = bounds.size.width.min(px(self.width));
        let bounds = Bounds::new(point(bounds.origin.x + (bounds.size.width - width) / 2., bounds.origin.y), size(width, width * (self.height / self.width)));
        let scale = f32::from(width) / self.width;
        let canvas = super::paint::Canvas { origin: bounds.origin, scale, palette: &self.palette, fonts: &self.fonts };
        // Drawn only when in view.
        if window.content_mask().bounds.intersects(&bounds) {
            window.with_content_mask(Some(ContentMask { bounds }), |window| super::paint::paint(&self.shapes, &canvas, window, cx));
        }
        let (Some(target), Some(hitbox)) = (&self.drag, hitbox.clone()) else { return };
        // The pointer in the drawing's coordinates (the scale undone).
        let origin = bounds.origin;
        let to_drawing = move |p: Point<Pixels>| (f32::from(p.x - origin.x) / scale, f32::from(p.y - origin.y) / scale);
        let slack = 3. / scale.max(0.01);
        let place = target.place;
        target.drawn.borrow_mut().insert(place, (origin, scale));
        let dragging_here = target.dragging.borrow().as_ref().is_some_and(|(p, _)| *p == place);
        if dragging_here {
            window.set_cursor_style(CursorStyle::ClosedHand, &hitbox);
        } else if hitbox.is_hovered(window) {
            let (x, y) = to_drawing(window.mouse_position());
            if super::paint::handle_at(&self.shapes, x, y, slack).is_some() {
                window.set_cursor_style(CursorStyle::OpenHand, &hitbox);
            }
        }
        let shapes = self.shapes.clone();
        let entity = target.entity.clone();
        let down_hitbox = hitbox.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || event.button != MouseButton::Left || !down_hitbox.is_hovered(window) {
                return;
            }
            let (x, y) = to_drawing(event.position);
            if let Some(handle) = super::paint::handle_at(&shapes, x, y, slack) {
                cx.stop_propagation();
                let _ = entity.update(cx, |pane, cx| pane.explainer_grab(place, handle, cx));
            }
        });
        if dragging_here {
            let (entity, release) = (target.entity.clone(), target.entity.clone());
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    let (x, y) = to_drawing(event.position);
                    let _ = entity.update(cx, |pane, cx| pane.explainer_drag(x, y, cx));
                }
            });
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    let _ = release.update(cx, |pane, cx| pane.explainer_release(cx));
                }
            });
        }
    }
}
