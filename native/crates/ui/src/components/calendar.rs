//! A calendar: the month's name, previous and next buttons, an optional
//! Today button, and a [`MonthGrid`] of its days. It draws the month the
//! caller says; turning the page asks the caller (`on_month(-1 | 1)`), and
//! Today asks it to jump back (`on_today`). Date fields' popovers and
//! schedulers draw it.
//!
//! ```ignore
//! Calendar::new("due", "October 2026")
//!     .grid(MonthGrid::new("due-days").weekdays(names).days(cells).on_choose(..))
//!     .on_month(cx.listener(|this, delta: &i32, _, cx| ..))
//!     .on_today(cx.listener(|this, _: &(), _, cx| ..))
//! ```

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::button::Button;
use crate::components::month_grid::MonthGrid;
use crate::components::tooltip::Tip;
use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Type};

type MonthHandler = Rc<dyn Fn(&i32, &mut Window, &mut App)>;
type TodayHandler = Rc<dyn Fn(&(), &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Calendar {
    id: ElementId,
    title: SharedString,
    grid: Option<MonthGrid>,
    on_month: Option<MonthHandler>,
    on_today: Option<TodayHandler>,
    style: StyleRefinement,
}

impl Calendar {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Calendar {
        Calendar { id: id.into(), title: title.into(), grid: None, on_month: None, on_today: None, style: StyleRefinement::default() }
    }

    /// The month's days.
    pub fn grid(mut self, grid: MonthGrid) -> Calendar {
        self.grid = Some(grid);
        self
    }

    /// Previous (−1) and next (+1) month.
    pub fn on_month(mut self, handler: impl Fn(&i32, &mut Window, &mut App) + 'static) -> Calendar {
        self.on_month = Some(Rc::new(handler));
        self
    }

    /// A Today button in the header.
    pub fn on_today(mut self, handler: impl Fn(&(), &mut Window, &mut App) + 'static) -> Calendar {
        self.on_today = Some(Rc::new(handler));
        self
    }
}

impl Styled for Calendar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Calendar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let id = self.id;
        let child = |name: &str| ElementId::NamedChild(std::sync::Arc::new(id.clone()), SharedString::from(name.to_owned()));
        let turn = |name: &str, icon: &str, tip: &str, delta: i32, handler: Option<MonthHandler>| {
            Button::new(child(name))
                .icon(icon)
                .ghost()
                .small()
                .tooltip_with(Tip::new(tip.to_owned()))
                .when_some(handler, |b, handler| b.on_click(move |_, window, cx| handler(&delta, window, cx)))
        };
        let header = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .pl(px(6.))
            .pb(px(8.))
            .child(div().flex_1().min_w_0().text_style(Type::BodyStrong).text_color(c.foreground).child(self.title))
            .when_some(self.on_today, |d, handler| {
                d.child(
                    Button::new(child("today"))
                        .label("Today")
                        .ghost()
                        .small()
                        .mr(px(2.))
                        .on_click(move |_, window, cx| handler(&(), window, cx)),
                )
            })
            .child(turn("previous", "chevron-left", "Previous month", -1, self.on_month.clone()))
            .child(turn("next", "chevron-right", "Next month", 1, self.on_month));
        let calendar = div().flex().flex_col().font_family(FONT).child(header).children(self.grid);
        gpui_kit::base::StyledExt::refine_style(calendar, &self.style)
    }
}
