//! One answer in a list of choices (a question's options): the label, a
//! line of description, and at the end a check when chosen or else its
//! number key. Lists of them stack with 2 px between.
//!
//! ```ignore
//! ChoiceRow::new("tone-0", "Formal").description("For sharing").shortcut(1).selected(true).on_click(..)
//! ```

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::icon::Icon;
use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Type, radius};

type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct ChoiceRow {
    id: ElementId,
    label: SharedString,
    /// Drawn in the label's place (rich text: a quiz option's Markdown).
    content: Option<AnyElement>,
    description: Option<SharedString>,
    shortcut: Option<usize>,
    selected: bool,
    disabled: bool,
    on_click: Option<Handler>,
}

impl ChoiceRow {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> ChoiceRow {
        ChoiceRow { id: id.into(), label: label.into(), content: None, description: None, shortcut: None, selected: false, disabled: false, on_click: None }
    }

    /// Drawn in the label's place, as the label's size and weight (the
    /// label is still its accessible name).
    pub fn content(mut self, content: impl IntoElement) -> ChoiceRow {
        self.content = Some(content.into_any_element());
        self
    }

    /// Shown under the label, unless it only repeats it.
    pub fn description(mut self, description: impl Into<SharedString>) -> ChoiceRow {
        let description = description.into();
        if description != self.label && !description.is_empty() {
            self.description = Some(description);
        }
        self
    }

    /// The number key that chooses it (1–9).
    pub fn shortcut(mut self, key: usize) -> ChoiceRow {
        self.shortcut = (1..=9).contains(&key).then_some(key);
        self
    }

    pub fn selected(mut self, selected: bool) -> ChoiceRow {
        self.selected = selected;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> ChoiceRow {
        self.disabled = disabled;
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> ChoiceRow {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ChoiceRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let hover = c.foreground.opacity(0.04);
        let end = if self.selected {
            Icon::new("check").size_px(px(14.)).color(c.primary).into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(20.))
                .text_style(Type::Caption)
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.muted_foreground)
                .tabular_nums()
                .children(self.shortcut.map(|k| k.to_string()))
                .into_any_element()
        };
        div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(px(8.))
            .w_full()
            .px(px(10.))
            .py(px(8.))
            .rounded(radius::MD)
            .font_family(FONT)
            .when(self.selected, |d| d.bg(c.foreground.opacity(0.07)).text_color(c.foreground))
            .when(!self.selected, |d| d.text_color(c.foreground.opacity(0.85)))
            .when(self.disabled, |d| d.opacity(0.5))
            .when(!self.disabled, |d| d.cursor_pointer().when(!self.selected, |d| d.hover(move |s| s.bg(hover))))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .flex_1()
                    .min_w_0()
                    .child(match self.content {
                        Some(content) => div().text_style(Type::Body).child(content),
                        None => div().text_style(Type::Body).font_weight(FontWeight::MEDIUM).child(self.label),
                    })
                    .when_some(self.description, |d, description| d.child(div().text_style(Type::Caption).text_color(c.muted_foreground).child(description))),
            )
            .child(div().flex_none().flex().items_center().child(end))
            .when_some(self.on_click.filter(|_| !self.disabled), |d, handler| d.on_click(move |event, window, cx| handler(event, window, cx)))
    }
}
