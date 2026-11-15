//! A palette's search line: a large bare field over a rule that takes the
//! accent while focused, with Clear while there's text and an Esc key to
//! close. Command palettes, pickers and search panes start with one.
//!
//! ```ignore
//! CommandInput::new("tabs", &self.field).placeholder_icon("search")
//!     .on_clear(cx.listener(|this, _, window, cx| ..)).on_close(cx.listener(|this, _, window, cx| ..))
//! ```

use std::rc::Rc;

use gpui_kit::*;

use crate::components::button::Button;
use crate::components::icon::Icon;
use crate::components::kbd::Kbd;
use crate::components::text_field::TextField;
use crate::components::text_input::TextInput;
use crate::tokens::IconSize;

type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct CommandInput {
    id: ElementId,
    input: Entity<TextInput>,
    icon: &'static str,
    on_clear: Option<Handler>,
    on_close: Option<Handler>,
    style: StyleRefinement,
}

impl CommandInput {
    pub fn new(id: impl Into<ElementId>, input: &Entity<TextInput>) -> CommandInput {
        CommandInput {
            id: id.into(),
            input: input.clone(),
            icon: "search",
            on_clear: None,
            on_close: None,
            style: StyleRefinement::default(),
        }
    }

    /// The icon before the text (search by default).
    pub fn icon(mut self, name: &'static str) -> CommandInput {
        self.icon = name;
        self
    }

    /// A Clear button while there's text.
    pub fn on_clear(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> CommandInput {
        self.on_clear = Some(Rc::new(handler));
        self
    }

    /// An Esc key that closes the palette.
    pub fn on_close(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> CommandInput {
        self.on_close = Some(Rc::new(handler));
        self
    }
}

impl Styled for CommandInput {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for CommandInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let (focused, empty) = {
            let input = self.input.read(cx);
            (input.is_focused(window, cx), input.text(cx).is_empty())
        };
        let child = |name: &'static str| crate::components::focus::child_id(&self.id, name);
        let clear = self.on_clear.filter(|_| !empty).map(|handler| {
            Button::new(child("clear"))
                .icon("x")
                .quiet()
                .xsmall()
                .tooltip("Clear")
                .on_click(move |event, window, cx| handler(event, window, cx))
        });
        let close = self.on_close.map(|handler| {
            Button::new(child("close"))
                .ghost()
                .xsmall()
                .tab_stop(false)
                .child(Kbd::new("Esc"))
                .tooltip("Close")
                .on_click(move |event, window, cx| handler(event, window, cx))
        });
        let line = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .px(px(12.))
            .py(px(8.))
            .border_b_1()
            .border_color(if focused { c.accent } else { c.border })
            .child(
                TextField::input(&self.input)
                    .bare()
                    .leading(Icon::new(self.icon).size(IconSize::Lg))
                    .input_text_size(px(15.))
                    .flex_1()
                    .min_w_0()
                    .px_0()
                    .gap(px(10.)),
            )
            .children(clear)
            .children(close);
        gpui_kit::base::StyledExt::refine_style(line, &self.style)
    }
}
