//! Small tallies drawn from theme roles: a bar split into coloured parts
//! (planned hours by label), a row of day squares (a routine's streak) and
//! a strip of columns (hours per day). Tasks' screens use them
//! (docs/tasks.md → Every screen in one design); colours come from the
//! caller, as theme roles, never from here.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::styled::StyledExt as _;

/// A bar split into parts by share: `SegmentBar::new().part(120., c.accent).part(60., c.link)`.
/// With [`SegmentBar::total`] larger than the parts' sum, the rest is the
/// empty track (a day planned below the week's longest).
#[derive(IntoElement)]
pub struct SegmentBar {
    parts: Vec<(f32, Hsla)>,
    total: Option<f32>,
    height: Pixels,
    dim: bool,
    style: StyleRefinement,
}

impl Default for SegmentBar {
    fn default() -> Self {
        SegmentBar::new()
    }
}

impl SegmentBar {
    pub fn new() -> SegmentBar {
        SegmentBar { parts: Vec::new(), total: None, height: px(4.), dim: false, style: StyleRefinement::default() }
    }

    /// One part; parts of zero or less are left out.
    pub fn part(mut self, value: f32, color: Hsla) -> SegmentBar {
        if value > 0. && value.is_finite() {
            self.parts.push((value, color));
        }
        self
    }

    pub fn parts(mut self, parts: impl IntoIterator<Item = (f32, Hsla)>) -> SegmentBar {
        for (value, color) in parts {
            self = self.part(value, color);
        }
        self
    }

    /// What the full width stands for (default: the parts' sum).
    pub fn total(mut self, total: f32) -> SegmentBar {
        self.total = Some(total);
        self
    }

    pub fn height(mut self, height: Pixels) -> SegmentBar {
        self.height = height;
        self
    }

    /// The parts at half strength (a day still to come, a past week).
    pub fn dim(mut self, dim: bool) -> SegmentBar {
        self.dim = dim;
        self
    }
}

impl Styled for SegmentBar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for SegmentBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        let sum: f32 = self.parts.iter().map(|(v, _)| v).sum();
        let total = self.total.unwrap_or(sum).max(sum).max(f32::EPSILON);
        let surface = c.surface;
        let dim = self.dim;
        let bar = div()
            .w_full()
            .h(self.height)
            .flex()
            .gap(px(2.))
            .rounded_clip(self.height / 2.)
            .bg(crate::tint::lift_to_contrast(crate::mix(c.surface, c.foreground, 0.12), c.surface, 1.4))
            .children(self.parts.into_iter().map(move |(value, color)| {
                let fill = if dim { crate::mix(surface, color, 0.45) } else { color };
                div().h_full().flex_shrink(1.).flex_basis(relative(value / total)).min_w(px(2.)).bg(fill)
            }));
        gpui_kit::base::StyledExt::refine_style(bar, &self.style)
    }
}

/// One day of a [`Squares`] row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Square {
    /// All done: the colour.
    Full,
    /// Partly done: the colour at half strength.
    Half,
    /// Nothing done: the track.
    Empty,
    /// Nothing that day: an outline only.
    Off,
}

/// A row of day squares, oldest first (a routine's last 14 days).
#[derive(IntoElement)]
pub struct Squares {
    squares: Vec<Square>,
    color: Option<Hsla>,
    size: Pixels,
    style: StyleRefinement,
}

impl Squares {
    pub fn new(squares: impl IntoIterator<Item = Square>) -> Squares {
        Squares { squares: squares.into_iter().collect(), color: None, size: px(10.), style: StyleRefinement::default() }
    }

    pub fn color(mut self, color: Hsla) -> Squares {
        self.color = Some(color);
        self
    }

    pub fn size(mut self, size: Pixels) -> Squares {
        self.size = size;
        self
    }
}

impl Styled for Squares {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Squares {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        let color = self.color.unwrap_or(c.accent);
        let track = crate::tint::lift_to_contrast(crate::mix(c.surface, c.foreground, 0.16), c.surface, 1.5);
        let size = self.size;
        let row = div().flex().items_center().gap(size * 0.3).children(self.squares.into_iter().map(move |square| {
            let cell = div().flex_none().size(size).rounded(size * 0.25);
            match square {
                Square::Full => cell.bg(color),
                Square::Half => cell.bg(crate::mix(c.surface, color, 0.42)),
                Square::Empty => cell.bg(track),
                Square::Off => cell.border_1().border_color(track),
            }
        }));
        gpui_kit::base::StyledExt::refine_style(row, &self.style)
    }
}

/// One column of [`ColumnBars`]: a filled value, and a dashed outline for
/// what was planned (`target`), when it's more.
#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub value: f32,
    pub target: Option<f32>,
    pub label: SharedString,
    /// Drawn in the strong colour (today), the rest softer.
    pub strong: bool,
}

/// A strip of columns on one scale (hours per day): filled bars, dashed
/// outlines for planned amounts, a label under each.
#[derive(IntoElement)]
pub struct ColumnBars {
    columns: Vec<Column>,
    color: Option<Hsla>,
    height: Pixels,
    style: StyleRefinement,
}

impl ColumnBars {
    pub fn new(columns: impl IntoIterator<Item = Column>) -> ColumnBars {
        ColumnBars { columns: columns.into_iter().collect(), color: None, height: px(48.), style: StyleRefinement::default() }
    }

    pub fn color(mut self, color: Hsla) -> ColumnBars {
        self.color = Some(color);
        self
    }

    /// The bars' area, labels aside.
    pub fn height(mut self, height: Pixels) -> ColumnBars {
        self.height = height;
        self
    }
}

impl Styled for ColumnBars {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for ColumnBars {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        let color = self.color.unwrap_or(c.accent);
        let soft = crate::mix(c.surface, color, 0.55);
        let max = self.columns.iter().map(|col| col.value.max(col.target.unwrap_or(0.))).fold(0., f32::max).max(f32::EPSILON);
        let height = self.height;
        let labels = self.columns.iter().any(|col| !col.label.is_empty());
        let muted = c.muted_foreground;
        let edge = c.input;
        let strip = div().w_full().flex().items_end().gap(px(4.)).children(self.columns.into_iter().map(move |col| {
            let filled = height * (col.value / max).clamp(0., 1.);
            let outline = col.target.filter(|t| *t > col.value).map(|t| height * (t / max).clamp(0., 1.));
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(3.))
                .child(
                    div()
                        .relative()
                        .w_full()
                        .h(height)
                        .children(outline.map(|h| {
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .right_0()
                                .h(h)
                                .rounded(px(3.))
                                .border_1()
                                .border_dashed()
                                .border_color(edge)
                        }))
                        .when(col.value > 0., |d| {
                            d.child(
                                div().absolute().bottom_0().left_0().right_0().h(filled.max(px(2.))).rounded(px(3.)).bg(if col.strong {
                                    color
                                } else {
                                    soft
                                }),
                            )
                        }),
                )
                .when(labels, |d| d.child(div().h(px(14.)).text_size(px(10.5)).text_color(muted).whitespace_nowrap().child(col.label)))
        }));
        gpui_kit::base::StyledExt::refine_style(strip, &self.style)
    }
}
