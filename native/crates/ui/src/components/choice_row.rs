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

use crate::state::Interaction;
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
    force: Option<Interaction>,
    on_click: Option<Handler>,
}

impl ChoiceRow {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> ChoiceRow {
        ChoiceRow { id: id.into(), label: label.into(), content: None, description: None, shortcut: None, selected: false, disabled: false, force: None, on_click: None }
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

    /// `Hover` shows the row under the pointer or the keyboard's current
    /// row (the gallery, checks).
    pub fn force_state(mut self, state: Option<Interaction>) -> ChoiceRow {
        self.force = state;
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
        // November 4, 2026, after T3 Code's select rows: the pointer's row a
        // faint fill of the text colour (pressing a step more), the chosen row
        // a quiet accent tint and an accent check; the end is one fixed 20 px
        // slot, so the check and the number keys line up.
        let hover = c.foreground.opacity(0.05);
        let pressed = c.foreground.opacity(0.1);
        let chosen = c.accent.opacity(0.2);
        let forced = match self.force {
            Some(Interaction::Hover) => Some(hover),
            Some(Interaction::Pressed) => Some(pressed),
            _ => None,
        };
        let end = if self.selected {
            svg().path("bold-icons/check.svg").size(px(14.)).text_color(c.accent).into_any_element()
        } else {
            div()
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
            .min_h(px(32.))
            .pl(px(10.))
            .pr(px(6.))
            .py(px(6.))
            .rounded(radius::MD)
            .font_family(FONT)
            .text_color(c.foreground)
            .when(self.selected, |d| d.bg(chosen))
            .when(!self.selected, |d| d.when_some(forced, |d, bg| d.bg(bg)))
            .when(self.disabled, |d| d.opacity(crate::tokens::DISABLED_OPACITY))
            .when(!self.disabled, |d| d.cursor_pointer().when(!self.selected, |d| d.hover(move |s| s.bg(hover)).active(move |s| s.bg(pressed))))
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
                    .when_some(self.description, |d, description| d.child(div().text_style(Type::Small).text_color(c.muted_foreground).child(description))),
            )
            .child(div().flex_none().size(px(20.)).flex().items_center().justify_center().child(end))
            .when_some(self.on_click.filter(|_| !self.disabled), |d, handler| d.on_click(move |event, window, cx| handler(event, window, cx)))
    }
}
