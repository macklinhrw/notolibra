//! Charts for figures over time and shares of a whole (November 5, 2026;
//! the Usage page, after T3 Code's at 67eebaca2, behaviour and look only):
//!
//! - [`AreaChart`]: one smoothed line per series over the same periods,
//!   each with a faint area under it (12%), on four round-number gridlines
//!   labelled at the left, the first, middle and last period named under
//!   it. Hovering a period draws a rule there and a card with each
//!   series' value and the total. Controlled: the caller keeps the hovered
//!   period (`hover`, `on_hover`), as React-style props.
//! - [`ShareBar`]: a stacked bar of a whole's parts with a legend; each part
//!   tells its value and share in a tooltip.
//! - [`LimitBar`]: what's left of an allowance, with a tick where even
//!   spending would be now.
//!
//! Colours come from the caller (a series' or part's colour, from the
//! theme's roles); no glow, no shadow but the floating card's own.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::styled::StyledExt as _;
use crate::tokens::Type;

/// Four intervals on the value axis (T3's `TICK_COUNT`).
const TICKS: usize = 4;
/// Room above the highest gridline, so a peak's line isn't cut.
const PLOT_TOP: f32 = 8.;
/// The value axis's column (T3's `w-14`).
const AXIS_WIDTH: f32 = 56.;

pub type Format = Rc<dyn Fn(f64) -> String>;
pub type OnHover = Rc<dyn Fn(&Option<usize>, &mut Window, &mut App)>;

/// One line of an [`AreaChart`].
#[derive(Clone)]
pub struct Series {
    pub label: SharedString,
    pub color: Hsla,
    /// One value per period.
    pub values: Vec<f64>,
    /// Still loading: drawn faint.
    pub loading: bool,
}

/// Round-number steps up to `peak` (T3's `niceScale`): 1, 2 or 5 × 10ⁿ.
pub fn nice_scale(peak: f64, count: usize) -> (f64, Vec<f64>) {
    if peak <= 0. || !peak.is_finite() {
        return (0., vec![0.]);
    }
    let raw = peak / count as f64;
    let magnitude = 10f64.powf(raw.log10().floor());
    let normalized = raw / magnitude;
    let step = magnitude
        * if normalized > 5. {
            10.
        } else if normalized > 2. {
            5.
        } else if normalized > 1. {
            2.
        } else {
            1.
        };
    let max = (peak / step).ceil() * step;
    let mut ticks = Vec::new();
    let mut value = 0.;
    while value <= max + step * 1e-6 {
        ticks.push(value);
        value += step;
    }
    (max, ticks)
}

/// Monotone cubic tangents (Fritsch–Carlson, as T3's `monotoneTangents`):
/// the curve never overshoots a point, so a quiet day never dips below zero.
pub fn monotone_tangents(points: &[(f32, f32)]) -> Vec<f32> {
    let n = points.len();
    if n < 2 {
        return vec![0.; n];
    }
    let slopes: Vec<f32> = points.windows(2).map(|w| if w[1].0 == w[0].0 { 0. } else { (w[1].1 - w[0].1) / (w[1].0 - w[0].0) }).collect();
    let mut t = vec![0.; n];
    t[0] = slopes[0];
    t[n - 1] = slopes[n - 2];
    for i in 1..n - 1 {
        let (a, b) = (slopes[i - 1], slopes[i]);
        t[i] = if a * b <= 0. { 0. } else { (a + b) / 2. };
    }
    for i in 0..n - 1 {
        let slope = slopes[i];
        if slope == 0. {
            t[i] = 0.;
            t[i + 1] = 0.;
            continue;
        }
        let (a, b) = (t[i] / slope, t[i + 1] / slope);
        let magnitude = a * a + b * b;
        if magnitude > 9. {
            let scale = 3. / magnitude.sqrt();
            t[i] = scale * a * slope;
            t[i + 1] = scale * b * slope;
        }
    }
    t
}

/// A line through `points` as cubic pieces: `(from, c1, c2, to)`.
fn curve(points: &[(f32, f32)]) -> Vec<[(f32, f32); 4]> {
    let t = monotone_tangents(points);
    points
        .windows(2)
        .enumerate()
        .map(|(i, w)| {
            let (from, to) = (w[0], w[1]);
            let dx = to.0 - from.0;
            [from, (from.0 + dx / 3., from.1 + t[i] * dx / 3.), (to.0 - dx / 3., to.1 - t[i + 1] * dx / 3.), to]
        })
        .collect()
}

/// Figures for each period, by series (T3's `UsageProviderChart`).
#[derive(IntoElement)]
pub struct AreaChart {
    id: ElementId,
    series: Vec<Series>,
    periods: Vec<SharedString>,
    hover_labels: Option<Vec<SharedString>>,
    format: Format,
    height: Pixels,
    hover: Option<usize>,
    on_hover: Option<OnHover>,
    total_label: SharedString,
}

impl AreaChart {
    pub fn new(id: impl Into<ElementId>, format: Format) -> AreaChart {
        AreaChart {
            id: id.into(),
            series: Vec::new(),
            periods: Vec::new(),
            hover_labels: None,
            format,
            height: px(224.),
            hover: None,
            on_hover: None,
            total_label: "Total".into(),
        }
    }

    pub fn series(mut self, series: Series) -> AreaChart {
        self.series.push(series);
        self
    }

    /// The periods' names, under the axis (the first, middle and last).
    pub fn periods(mut self, periods: Vec<SharedString>) -> AreaChart {
        self.periods = periods;
        self
    }

    /// Longer names for the hover card ("3 PM yesterday"); the periods' otherwise.
    pub fn hover_labels(mut self, labels: Vec<SharedString>) -> AreaChart {
        self.hover_labels = Some(labels);
        self
    }

    pub fn height(mut self, height: Pixels) -> AreaChart {
        self.height = height;
        self
    }

    /// The hovered period, kept by the caller.
    pub fn hover(mut self, hover: Option<usize>) -> AreaChart {
        self.hover = hover;
        self
    }

    pub fn on_hover(mut self, on_hover: impl Fn(&Option<usize>, &mut Window, &mut App) + 'static) -> AreaChart {
        self.on_hover = Some(Rc::new(on_hover));
        self
    }
}

impl RenderOnce for AreaChart {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let n = self.periods.len().max(self.series.iter().map(|s| s.values.len()).max().unwrap_or(0));
        // Layered series each start at zero: the scale fits the highest one, not their sum.
        let peak = self.series.iter().flat_map(|s| s.values.iter().copied()).fold(0., f64::max);
        let (max, ticks) = nice_scale(peak, TICKS);
        let height = f32::from(self.height);
        let y_of = move |value: f64, h: f32| if max == 0. { h } else { h - (value / max) as f32 * (h - PLOT_TOP) };
        let format = self.format.clone();
        let axis = div().relative().w(px(AXIS_WIDTH)).h(self.height).flex_none().children(ticks.iter().map(|tick| {
            let label = if *tick == 0. { "0".to_owned() } else { format(*tick) };
            div()
                .absolute()
                .right_0()
                .top(px(y_of(*tick, height) - 8.))
                .text_style(Type::Caption)
                .text_size(px(10.))
                .text_color(c.muted_foreground)
                .tabular_nums()
                .whitespace_nowrap()
                .child(label)
        }));

        // Biggest series behind, so a small one stays visible on top.
        let mut order: Vec<usize> = (0..self.series.len()).collect();
        order.sort_by(|a, b| self.series[*b].values.iter().sum::<f64>().total_cmp(&self.series[*a].values.iter().sum::<f64>()));
        let series = self.series.clone();
        let hover = self.hover.filter(|i| *i < n);
        let bounds_cell: Rc<Cell<Bounds<Pixels>>> = Rc::default();
        let grid = c.border;
        let rule = c.muted_foreground;
        let plot_canvas = canvas(
            {
                let cell = bounds_cell.clone();
                move |bounds, _, _| cell.set(bounds)
            },
            move |bounds, _, window, _| {
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let step = if n < 2 { 0. } else { w / (n - 1) as f32 };
                let at = |x: f32, y: f32| point(bounds.left() + px(x), bounds.top() + px(y));
                for tick in &ticks {
                    let y = y_of(*tick, h).round().min(h - 1.);
                    window.paint_quad(fill(Bounds::new(at(0., y), size(bounds.size.width, px(1.))), grid));
                }
                let lines: Vec<(usize, Vec<[(f32, f32); 4]>)> = order
                    .iter()
                    .map(|i| {
                        (*i, curve(&series[*i].values.iter().enumerate().map(|(k, v)| (k as f32 * step, y_of(*v, h))).collect::<Vec<_>>()))
                    })
                    .collect();
                for (i, pieces) in &lines {
                    let Some(first) = pieces.first() else { continue };
                    let alpha = if series[*i].loading { 0.4 } else { 1. };
                    let mut area = PathBuilder::fill();
                    area.move_to(at(first[0].0, h));
                    area.line_to(at(first[0].0, first[0].1));
                    for [_, c1, c2, to] in pieces {
                        area.cubic_bezier_to(at(to.0, to.1), at(c1.0, c1.1), at(c2.0, c2.1));
                    }
                    area.line_to(at(pieces.last().unwrap()[3].0, h));
                    area.close();
                    if let Ok(path) = area.build() {
                        window.paint_path(path, series[*i].color.opacity(0.12 * alpha));
                    }
                }
                for (i, pieces) in &lines {
                    let Some(first) = pieces.first() else { continue };
                    let alpha = if series[*i].loading { 0.4 } else { 1. };
                    let mut line = PathBuilder::stroke(px(2.));
                    line.move_to(at(first[0].0, first[0].1));
                    for [_, c1, c2, to] in pieces {
                        line.cubic_bezier_to(at(to.0, to.1), at(c1.0, c1.1), at(c2.0, c2.1));
                    }
                    if let Ok(path) = line.build() {
                        window.paint_path(path, series[*i].color.opacity(alpha));
                    }
                }
                if let Some(i) = hover {
                    let x = (i as f32 * step).round().min(w - 1.);
                    window.paint_quad(fill(Bounds::new(at(x, PLOT_TOP), size(px(1.), px(h - PLOT_TOP))), rule));
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        // The card beside the rule, on whichever side has room.
        let card = hover.map(|i| {
            let label = self.hover_labels.as_ref().and_then(|l| l.get(i)).or_else(|| self.periods.get(i)).cloned().unwrap_or_default();
            let total: f64 = self.series.iter().map(|s| s.values.get(i).copied().unwrap_or(0.)).sum();
            let partial = self.series.iter().any(|s| s.loading);
            let left_half = n < 2 || (i as f32) < (n - 1) as f32 / 2.;
            let fraction = if n < 2 { 0. } else { i as f32 / (n - 1) as f32 };
            let row = |label: SharedString, value: String, color: Option<Hsla>, strong: bool| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_color(c.muted_foreground)
                            .when_some(color, |d, color| d.child(div().size(px(8.)).rounded_full().bg(color)))
                            .child(label),
                    )
                    .child(div().tabular_nums().text_color(if strong { c.foreground } else { c.muted_foreground }).child(value))
            };
            crate::components::floating_surface(&c)
                .absolute()
                .top(px(4.))
                .when(left_half, |d| d.left(relative(fraction)).ml(px(12.)))
                .when(!left_half, |d| d.right(relative(1. - fraction)).mr(px(12.)))
                .min_w(px(144.))
                .px(px(10.))
                .py(px(8.))
                .text_style(Type::Small)
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_color(c.muted_foreground).mb(px(2.)).child(label))
                .children(
                    self.series
                        .iter()
                        .map(|s| row(s.label.clone(), (self.format)(s.values.get(i).copied().unwrap_or(0.)), Some(s.color), !s.loading)),
                )
                .child(div().mt(px(2.)).pt(px(4.)).border_t_1().border_color(c.floating_edge()).child(row(
                    self.total_label.clone(),
                    (self.format)(total),
                    None,
                    !partial,
                )))
        });

        let on_hover = self.on_hover.clone();
        let (move_bounds, current) = (bounds_cell.clone(), hover);
        let plot = div()
            .id(self.id.clone())
            .relative()
            .flex_1()
            .min_w_0()
            .h(self.height)
            .child(plot_canvas)
            .children(card)
            .when_some(on_hover.clone(), |d, on_hover| {
                d.on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
                    let bounds = move_bounds.get();
                    if n == 0 || bounds.size.width <= px(0.) {
                        return;
                    }
                    let x = f32::from((event.position.x - bounds.left()).clamp(px(0.), bounds.size.width));
                    let index = ((x / f32::from(bounds.size.width)) * (n.max(1) - 1) as f32).round() as usize;
                    let index = index.min(n - 1);
                    if current != Some(index) {
                        on_hover(&Some(index), window, cx);
                    }
                })
            })
            .when_some(on_hover, |d, on_hover| {
                d.on_hover(move |hovered: &bool, window, cx| {
                    if !*hovered && current.is_some() {
                        on_hover(&None, window, cx);
                    }
                })
            });

        let pick = |i: usize| self.periods.get(i).cloned().unwrap_or_default();
        let names = if self.periods.is_empty() {
            [SharedString::default(), SharedString::default(), SharedString::default()]
        } else {
            [pick(0), pick(self.periods.len() / 2), pick(self.periods.len() - 1)]
        };
        div().flex().flex_col().gap(px(4.)).child(div().flex().gap(px(8.)).child(axis).child(plot)).child(
            div()
                .flex()
                .justify_between()
                .pl(px(AXIS_WIDTH + 8.))
                .text_style(Type::Caption)
                .text_size(px(10.))
                .text_color(c.muted_foreground)
                .children(names.into_iter().map(|n| div().child(n.to_uppercase()))),
        )
    }
}

/// One part of a [`ShareBar`].
#[derive(Clone)]
pub struct Share {
    pub label: SharedString,
    pub value: f64,
    pub color: Hsla,
}

/// A whole's parts (T3's `UsageShareBar`): a heading, an 8 px stacked bar,
/// a legend with each part's value. Parts at zero are left out; nothing
/// at all draws nothing.
#[derive(IntoElement)]
pub struct ShareBar {
    id: SharedString,
    label: SharedString,
    parts: Vec<Share>,
    format: Format,
    aside: Option<AnyElement>,
}

impl ShareBar {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>, format: Format) -> ShareBar {
        ShareBar { id: id.into(), label: label.into(), parts: Vec::new(), format, aside: None }
    }

    pub fn part(mut self, label: impl Into<SharedString>, value: f64, color: Hsla) -> ShareBar {
        self.parts.push(Share { label: label.into(), value, color });
        self
    }

    /// Beside the heading, at the right ("Premium $4.20").
    pub fn aside(mut self, aside: impl IntoElement) -> ShareBar {
        self.aside = Some(aside.into_any_element());
        self
    }

    /// Nothing to show.
    pub fn is_empty(&self) -> bool {
        self.parts.iter().all(|p| p.value <= 0.)
    }
}

/// The share as T3 writes it: one decimal, "<0.1%" below that.
pub fn percent(share: f64) -> String {
    let percent = share * 100.;
    if percent > 0. && percent < 0.1 { "<0.1%".into() } else { format!("{percent:.1}%") }
}

impl RenderOnce for ShareBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let parts: Vec<Share> = self.parts.into_iter().filter(|p| p.value > 0.).collect();
        let total: f64 = parts.iter().map(|p| p.value).sum();
        if total <= 0. {
            return div().into_any_element();
        }
        let last = parts.len() - 1;
        let format = self.format;
        let bar = div().flex().w_full().h(px(8.)).gap(px(2.)).children(parts.iter().enumerate().map(|(i, p)| {
            let tip = format!("{} · {} · {}", p.label, format(p.value), percent(p.value / total));
            div()
                .id((self.id.clone(), i))
                .h_full()
                .min_w(px(4.))
                // Shares of 100: a total of grow under 1 would leave space unfilled.
                .flex_grow((p.value / total * 100.) as f32)
                .flex_shrink(1.)
                .flex_basis(px(0.))
                .bg(p.color)
                .rounded(px(2.))
                .when(i == 0, |d| d.rounded_l_full())
                .when(i == last, |d| d.rounded_r_full())
                .tooltip(crate::components::tip(tip))
        }));
        let legend = div().flex().flex_wrap().gap_x(px(16.)).gap_y(px(4.)).text_style(Type::Small).children(parts.iter().map(|p| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(div().size(px(8.)).rounded(px(2.)).bg(p.color))
                .child(div().text_color(c.muted_foreground).child(p.label.clone()))
                .child(div().tabular_nums().text_color(c.foreground).child(format(p.value)))
        }));
        div()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(div().text_style(Type::BodyStrong).text_color(c.foreground).child(self.label))
                    .children(self.aside),
            )
            .child(bar)
            .child(legend)
            .into_any_element()
    }
}

/// What's left of an allowance (T3's limit `WindowBar`): a 12 px bar of
/// `remaining` (0–100) on a muted track, and a 2 px tick at `pace` (where
/// even spending would leave it now) in a gap cut from the bar.
#[derive(IntoElement)]
pub struct LimitBar {
    id: ElementId,
    remaining: f32,
    pace: Option<f32>,
    color: Option<Hsla>,
    tip: Option<SharedString>,
}

impl LimitBar {
    pub fn new(id: impl Into<ElementId>, remaining: f32) -> LimitBar {
        LimitBar { id: id.into(), remaining: remaining.clamp(0., 100.), pace: None, color: None, tip: None }
    }

    /// Where even pace is, in percent left.
    pub fn pace(mut self, pace: Option<f32>) -> LimitBar {
        self.pace = pace.map(|p| p.clamp(0., 100.));
        self
    }

    pub fn color(mut self, color: Hsla) -> LimitBar {
        self.color = Some(color);
        self
    }

    pub fn tooltip(mut self, tip: impl Into<SharedString>) -> LimitBar {
        self.tip = Some(tip.into());
        self
    }
}

impl RenderOnce for LimitBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let color = self.color.unwrap_or(c.foreground);
        let track = crate::theme::mix(c.surface, c.foreground, 0.12);
        let (remaining, pace) = (self.remaining, self.pace);
        let gap = c.surface;
        let bars = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let bar_h = 12.;
                let top = (h - bar_h) / 2.;
                let at = |x: f32| Bounds::new(point(bounds.left() + px(x), bounds.top() + px(top)), size(px(0.), px(bar_h)));
                let rounded = |x: f32, width: f32, color: Hsla| {
                    let mut b = at(x);
                    b.size.width = px(width.max(0.));
                    fill(b, color).corner_radii(px(bar_h / 2.))
                };
                window.paint_quad(rounded(0., w, track));
                if remaining > 0. {
                    window.paint_quad(rounded(0., (w * remaining / 100.).max(bar_h), color));
                }
                // The tick, clamped inside the ends, in a 2 px gap either side.
                if let Some(pace) = pace
                    && w >= 6.
                {
                    let x = (w * pace / 100.).clamp(3., w - 3.);
                    window.paint_quad(fill(
                        Bounds::new(point(bounds.left() + px(x - 3.), bounds.top()), size(px(6.), bounds.size.height)),
                        gap,
                    ));
                    window.paint_quad(
                        fill(
                            Bounds::new(
                                point(bounds.left() + px(x - 1.), bounds.top() + px(2.)),
                                size(px(2.), bounds.size.height - px(4.)),
                            ),
                            c.foreground,
                        )
                        .corner_radii(px(1.)),
                    );
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        div()
            .id(self.id)
            .relative()
            .h(px(24.))
            .w_full()
            .min_w_0()
            .child(bars)
            .when_some(self.tip, |d, tip| d.tooltip(crate::components::tip(tip)))
    }
}

#[cfg(test)]
mod tests {
    use super::{curve, monotone_tangents, nice_scale};

    #[test]
    fn nice_scales_round_up_to_1_2_5_steps() {
        assert_eq!(nice_scale(0., 4), (0., vec![0.]));
        assert_eq!(nice_scale(87., 4), (100., vec![0., 50., 100.]));
        let (max, ticks) = nice_scale(3.2, 4);
        assert_eq!((max, ticks), (4., vec![0., 1., 2., 3., 4.]));
        let (max, _) = nice_scale(1_200_000., 4);
        assert_eq!(max, 1_500_000.);
    }

    #[test]
    fn monotone_curves_never_overshoot() {
        // A spike between two quiet days: the tangents at the quiet days are flat.
        let t = monotone_tangents(&[(0., 100.), (1., 0.), (2., 100.), (3., 100.)]);
        assert_eq!((t[1], t[2], t[3]), (0., 0., 0.));
        let pieces = curve(&[(0., 10.), (1., 20.), (2., 40.)]);
        assert_eq!(pieces.len(), 2);
        assert!(pieces.iter().all(|[from, c1, c2, to]| c1.1 >= from.1.min(to.1) - 1e-3 && c2.1 <= from.1.max(to.1) + 1e-3));
    }
}
