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
use crate::components::text_field::{Shell, shell};
use crate::state::Interaction;
use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Size, radius};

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
    disabled: bool,
    force: Option<(usize, Interaction)>,
    style: StyleRefinement,
}

impl Stepper {
    pub fn new(id: impl Into<ElementId>, value: impl IntoElement) -> Stepper {
        Stepper {
            id: id.into(),
            value: value.into_any_element(),
            less: None,
            more: None,
            on_decrement: None,
            on_increment: None,
            size: Size::Md,
            disabled: false,
            force: None,
            style: StyleRefinement::default(),
        }
    }

    /// The buttons' content in place of − and + (a small and a large "A").
    pub fn ends(mut self, less: impl IntoElement, more: impl IntoElement) -> Stepper {
        self.less = Some(less.into_any_element());
        self.more = Some(more.into_any_element());
        self
    }

    /// Neither side steps (the setting is off or locked).
    pub fn disabled(mut self, disabled: bool) -> Stepper {
        self.disabled = disabled;
        self
    }

    /// Shows side `0` (−) or `1` (+) in `state` (the gallery, checks).
    pub fn force_state(mut self, state: Option<(usize, Interaction)>) -> Stepper {
        self.force = state;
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
        let c = *crate::colors(cx);
        let id = self.id;
        let size = self.size;
        let disabled = self.disabled;
        // November 4, 2026, after T3 Code's NumberField: the input shell
        // (text fields' edge, fill and rim) with − and + as full-height
        // square cells inside it that fill on hover, and the value centred
        // in tabular figures between them.
        let look = shell(&c, Shell::default());
        let inner = radius::inside(size.radius(), px(1.));
        let child = |name: &str| ElementId::NamedChild(std::sync::Arc::new(id.clone()), SharedString::from(name.to_owned()));
        let force = self.force;
        let side = |name: &str, label: &str, icon: &str, content: Option<AnyElement>, handler: Option<Handler>, left: bool| {
            let handler = handler.filter(|_| !disabled);
            let forced = force.filter(|(i, _)| *i == usize::from(!left)).map(|(_, state)| state);
            let button = Button::new(child(name))
                .ghost()
                .force_state(forced)
                .with_size(size)
                .h_full()
                .w(size.height() - px(2.))
                .flex_none()
                .border_0()
                .accessibility_label(label.to_owned())
                .disabled(handler.is_none());
            let button = if handler.is_none() { button.opacity(crate::tokens::DISABLED_OPACITY) } else { button };
            let button = if left { button.rounded_l(inner).rounded_r(px(0.)) } else { button.rounded_r(inner).rounded_l(px(0.)) };
            let button = match content {
                Some(content) => button.child(content),
                None => button.icon(icon),
            };
            button.when_some(handler, |b, handler| b.on_click(move |event, window, cx| handler(event, window, cx)))
        };
        let stepper = div()
            .flex()
            .items_center()
            .h(size.height())
            .min_w(size.height() * 3.)
            .rounded(size.radius())
            .border_1()
            .border_color(look.border)
            .bg(look.fill)
            .shadow(look.shadow)
            .font_family(FONT)
            .text_style(size.text())
            .text_color(c.foreground)
            .when(disabled, |d| d.border_color(look.border.opacity(0.6)))
            .child(side("less", "Less", "minus", self.less, self.on_decrement, true))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(4.))
                    .flex()
                    .justify_center()
                    .tabular_nums()
                    .truncate()
                    .when(disabled, |d| d.opacity(0.5))
                    .child(self.value),
            )
            .child(side("more", "More", "plus", self.more, self.on_increment, false));
        gpui_kit::base::StyledExt::refine_style(stepper, &self.style)
    }
}

crate::sizable!(Stepper);
