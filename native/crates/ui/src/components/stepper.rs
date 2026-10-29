//! A stepper: a value between − and + buttons, for settings that move in
//! steps (a text size, a spacing, a level). The caller owns the value;
//! a missing handler disables its side (at the end of the range).
//!
//! ```ignore
//! Stepper::new("text-size", "18px").on_decrement(..).on_increment(..)
//! ```

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::button::Button;
use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Size, Type, radius};

type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Stepper {
    id: ElementId,
    value: AnyElement,
    less: Option<AnyElement>,
    more: Option<AnyElement>,
    on_decrement: Option<Handler>,
    on_increment: Option<Handler>,
    size: Size,
    style: StyleRefinement,
}

impl Stepper {
    pub fn new(id: impl Into<ElementId>, value: impl IntoElement) -> Stepper {
        Stepper { id: id.into(), value: value.into_any_element(), less: None, more: None, on_decrement: None, on_increment: None, size: Size::Md, style: StyleRefinement::default() }
    }

    /// The buttons' content in place of − and + (a small and a large "A").
    pub fn ends(mut self, less: impl IntoElement, more: impl IntoElement) -> Stepper {
        self.less = Some(less.into_any_element());
        self.more = Some(more.into_any_element());
        self
    }

    pub fn on_decrement(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stepper {
        self.on_decrement = Some(Rc::new(handler));
        self
    }

    pub fn on_increment(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stepper {
        self.on_increment = Some(Rc::new(handler));
        self
    }
}

impl Styled for Stepper {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Stepper {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        let id = self.id;
        let child = |name: &str| ElementId::NamedChild(std::sync::Arc::new(id.clone()), SharedString::from(name.to_owned()));
        let side = |name: &str, label: &str, icon: &str, content: Option<AnyElement>, handler: Option<Handler>| {
            let button = Button::new(child(name)).ghost().with_size(self.size).w(px(52.)).flex_none().accessibility_label(label.to_owned()).disabled(handler.is_none());
            let button = match content {
                Some(content) => button.child(content),
                None => button.icon(icon),
            };
            button.when_some(handler, |b, handler| b.on_click(move |event, window, cx| handler(event, window, cx)))
        };
        let stepper = div()
            .flex()
            .items_center()
            .p(px(2.))
            .gap(px(2.))
            .rounded(radius::LG)
            .bg(c.surface_sunken)
            .font_family(FONT)
            .text_style(Type::Small)
            .text_color(c.foreground)
            .child(side("less", "Less", "minus", self.less, self.on_decrement))
            .child(div().flex_1().min_w_0().flex().justify_center().tabular_nums().child(self.value))
            .child(side("more", "More", "plus", self.more, self.on_increment));
        gpui_kit::base::StyledExt::refine_style(stepper, &self.style)
    }
}

crate::sizable!(Stepper);
