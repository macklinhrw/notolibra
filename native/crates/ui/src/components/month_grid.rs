//! A month's days in a 7-column grid under the weekdays' initials: the
//! days around the month dimmed, today marked, the chosen day filled, a
//! dot under days that have something. Date pickers and calendar panes
//! draw it; the caller computes the cells from its own calendar.
//!
//! ```ignore
//! MonthGrid::new("calendar").weekdays(["M", "T", "W", "T", "F", "S", "S"]).days(cells)
//!     .on_choose(cx.listener(|this, index: &usize, window, cx| ..))
//! ```

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Type, radius};

type Handler = Rc<dyn Fn(&usize, &mut Window, &mut App)>;

/// One day of the grid.
#[derive(Clone, Debug, Default)]
pub struct DayCell {
    /// The cell's id suffix (`2026-10-21`).
    pub key: SharedString,
    /// What the cell shows (the day of the month).
    pub label: SharedString,
    /// A day of the month before or after.
    pub outside: bool,
    pub today: bool,
    pub selected: bool,
    /// The keyboard's current day.
    pub focused: bool,
    /// Something is on this day (a note, a task).
    pub marker: bool,
    pub disabled: bool,
    /// Muted, but still choosable (a day that has passed).
    pub dim: bool,
    /// Shown under the pointer whatever it does (the gallery, checks).
    pub hovered: bool,
    pub tooltip: Option<SharedString>,
}

#[derive(IntoElement)]
pub struct MonthGrid {
    id: ElementId,
    weekdays: Vec<SharedString>,
    days: Vec<DayCell>,
    round: bool,
    cell_height: Pixels,
    today_color: Option<Hsla>,
    selected_color: Option<Hsla>,
    on_choose: Option<Handler>,
    style: StyleRefinement,
}

impl MonthGrid {
    pub fn new(id: impl Into<ElementId>) -> MonthGrid {
        MonthGrid {
            id: id.into(),
            weekdays: Vec::new(),
            days: Vec::new(),
            round: false,
            cell_height: px(34.),
            today_color: None,
            selected_color: None,
            on_choose: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn weekdays<S: Into<SharedString>>(mut self, names: impl IntoIterator<Item = S>) -> MonthGrid {
        self.weekdays = names.into_iter().map(Into::into).collect();
        self
    }

    /// The days, a multiple of seven, row by row.
    pub fn days(mut self, days: Vec<DayCell>) -> MonthGrid {
        self.days = days;
        self
    }

    /// Round day cells (a compact picker) instead of rounded squares.
    pub fn round(mut self) -> MonthGrid {
        self.round = true;
        self
    }

    pub fn cell_height(mut self, height: Pixels) -> MonthGrid {
        self.cell_height = height;
        self
    }

    /// Today's mark (a short bar under the number; the accent by default).
    pub fn today_color(mut self, color: Hsla) -> MonthGrid {
        self.today_color = Some(color);
        self
    }

    /// The index of the day chosen.
    /// The chosen day's fill (the accent by default).
    pub fn selected_color(mut self, color: Hsla) -> MonthGrid {
        self.selected_color = Some(color);
        self
    }

    pub fn on_choose(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> MonthGrid {
        self.on_choose = Some(Rc::new(handler));
        self
    }
}

impl Styled for MonthGrid {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for MonthGrid {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        // November 4, 2026, after T3 Code's calendar: the chosen day is the
        // accent under its ink; today is a short accent bar under its number
        // (as T3 marks today; hover is the only fill), days around the month are muted
        // further (a day that can't be chosen is struck through), weekdays
        // are regular muted captions, and a day with
        // something on it has a 4 px accent dot near its foot (above today's bar).
        let corner = if self.round { radius::FULL } else { radius::LG };
        let height = self.cell_height;
        let header = div().flex().pb(px(4.)).children(self.weekdays.iter().map(|name| {
            div().flex_1().flex().justify_center().text_style(Type::Caption).text_color(c.muted_foreground).child(name.clone())
        }));
        // Days around the month sit at 3.2:1 on the surface and dim days at
        // 4.5:1, measured, rather than the theme's muted colour (which in
        // some themes is nearly the text colour).
        let outside = crate::components::checkbox::dim_to(c.foreground, c.surface, 3.2);
        let dim = crate::components::checkbox::dim_to(c.foreground, c.surface, 4.6);
        let mut rows = div().flex().flex_col().gap(px(2.));
        for (week, cells) in self.days.chunks(7).enumerate() {
            let mut row = div().flex().gap(px(2.));
            for (offset, day) in cells.iter().enumerate() {
                let index = week * 7 + offset;
                let selected_fill = self.selected_color.unwrap_or(if day.today && self.today_color.is_some() {
                    self.today_color.unwrap_or(c.accent)
                } else {
                    c.accent
                });
                let fg = if day.selected {
                    crate::components::checkbox::ink_on(selected_fill, &c)
                } else if day.today {
                    c.foreground
                } else if day.outside {
                    outside
                } else if day.dim {
                    dim
                } else {
                    c.foreground
                };
                let ink = crate::components::checkbox::ink_on(selected_fill, &c);
                let marker_color = if day.selected { ink } else { c.accent };
                let today_dot = if day.selected { ink } else { self.today_color.unwrap_or(c.accent) };
                let handler = self.on_choose.clone();
                let hover = c.foreground.opacity(0.1);
                let cell = div()
                    .id(ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), day.key.clone()))
                    .relative()
                    .flex_1()
                    .h(height)
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .rounded(corner)
                    .text_style(Type::Small)
                    .text_color(fg)
                    .when(day.today || day.selected, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .when(day.selected, |d| d.bg(selected_fill))
                    .when(day.hovered && !day.selected && !day.disabled, |d| d.bg(hover))
                    .when(day.disabled, |d| d.opacity(crate::tokens::DISABLED_OPACITY).line_through())
                    .when(!day.disabled && !day.selected, |d| d.cursor_pointer().hover(move |s| s.bg(hover)))
                    .when(!day.disabled && day.selected, |d| d.cursor_pointer())
                    .when(day.focused, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top(px(-1.))
                                .left(px(-1.))
                                .right(px(-1.))
                                .bottom(px(-1.))
                                .rounded(corner)
                                .border_2()
                                .border_color(c.ring),
                        )
                    })
                    .when_some(day.tooltip.clone(), |d, tip| d.tooltip(crate::components::tooltip::tip(tip)))
                    .child(day.label.clone())
                    // Today's bar; a marked today puts its dot beside a shorter
                    // bar on the same line, so the two never stack.
                    .when(day.marker && !day.today, |d| {
                        d.child(div().absolute().bottom(px(3.)).size(px(4.)).rounded_full().bg(marker_color))
                    })
                    .when(day.today, |d| {
                        let bar = div().w(px(if day.marker { 8. } else { 12. })).h(px(2.)).rounded_full().bg(today_dot);
                        d.child(
                            div()
                                .absolute()
                                .bottom(px(2.))
                                .left_0()
                                .right_0()
                                .h(px(4.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(3.))
                                .child(bar)
                                .when(day.marker, |d| d.child(div().size(px(4.)).rounded_full().bg(marker_color))),
                        )
                    })
                    .when_some(handler.filter(|_| !day.disabled), |d, handler| {
                        d.on_click(move |_, window, cx| handler(&index, window, cx))
                    });
                row = row.child(cell);
            }
            rows = rows.child(row);
        }
        let grid = div().flex().flex_col().font_family(FONT).child(header).child(rows);
        gpui_kit::base::StyledExt::refine_style(grid, &self.style)
    }
}
