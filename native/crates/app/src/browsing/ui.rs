//! Controls the browsing dialogs share, in the creation dialog's metrics
//! (`launcher/creation_dialog.rs`: `.creation-dialog`, `.dialog-actions`):
//! captions over controls, 36 px fields, select buttons that open menus,
//! and plain and primary buttons.

pub use crate::tools::Pal;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use note_model::palette::Var;

/// The dialog's heading (21 px semibold).
pub fn heading(text: impl Into<SharedString>) -> Div {
    div().text_size(px(21.)).line_height(px(29.4)).font_weight(FontWeight::SEMIBOLD).mb(px(9.)).child(text.into())
}

/// A caption above its control.
pub fn labelled(caption: impl Into<SharedString>, control: impl IntoElement, pal: &Pal) -> Div {
    div().flex().flex_col().gap(px(7.)).my(px(10.)).text_size(px(12.)).text_color(pal.muted).child(div().text_size(px(13.)).text_color(pal.text).child(caption.into())).child(control)
}

/// A text field.
pub fn field(state: &Entity<InputState>, pal: &Pal) -> Div {
    div()
        .flex()
        .items_center()
        .h(px(36.))
        .bg(pal.window)
        .border_1()
        .border_color(pal.border)
        .rounded(px(6.))
        .text_color(pal.text)
        .child(Input::new(state).appearance(false).px(px(11.)).text_size(px(13.)))
}

/// A `<select>`: the current label and a menu of choices.
pub fn select(id: impl Into<ElementId>, label: String, choices: Vec<(String, bool)>, on_choose: impl Fn(usize, &mut App) + 'static, pal: &Pal) -> AnyElement {
    let on_choose = std::rc::Rc::new(on_choose);
    Button::new(id)
        .ghost()
        .w_full()
        .h(px(33.))
        .pl(px(11.))
        .pr(px(6.))
        .bg(pal.window)
        .border_1()
        .border_color(pal.control_border)
        .rounded(px(6.))
        .text_color(pal.text)
        .text_size(px(13.))
        .child(div().flex().w_full().min_w_0().items_center().justify_between().child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(label)).child(crate::icons::icon("chevron-down", crate::icons::NAV, pal.text)))
        .dropdown_menu(move |mut menu, _, _| {
            for (index, (choice, checked)) in choices.iter().enumerate() {
                let on_choose = on_choose.clone();
                menu = menu.item(PopupMenuItem::new(choice.clone()).checked(*checked).on_click(move |_, _, cx| on_choose(index, cx)));
            }
            menu
        })
        .into_any_element()
}

/// A plain dialog button (`.dialog-actions button`).
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, enabled: bool, cx: &App) -> Stateful<Div> {
    let colors = crate::appearance::colors(cx);
    let (hover, hover_text) = (colors[Var::Hover], colors[Var::HoverText]);
    div()
        .id(id)
        .px(px(10.))
        .py(px(7.))
        .rounded(px(6.))
        .text_size(px(13.))
        .line_height(px(19.5))
        .when(!enabled, |this| this.opacity(0.5))
        .when(enabled, |this| this.cursor_pointer().hover(move |s| s.bg(hover).text_color(hover_text)))
        .child(label.into())
}

/// A bordered button, for actions in a row (Settings' Change…).
pub fn outlined(id: impl Into<ElementId>, label: impl Into<SharedString>, cx: &App) -> Stateful<Div> {
    let colors = crate::appearance::colors(cx);
    let (hover, hover_text, border) = (colors[Var::Hover], colors[Var::HoverText], colors[Var::ControlBorder]);
    div()
        .id(id)
        .px(px(10.))
        .py(px(4.))
        .rounded(px(6.))
        .border_1()
        .border_color(border)
        .text_size(px(12.))
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |style| style.bg(hover).text_color(hover_text))
        .child(label.into())
}

/// The primary button (`button.primary`).
pub fn primary(id: impl Into<ElementId>, label: impl Into<SharedString>, enabled: bool, cx: &App) -> Stateful<Div> {
    let colors = crate::appearance::colors(cx);
    let (background, hover, ink) = (colors.button_background(), colors.button_hover(), colors[Var::AccentInk]);
    div()
        .id(id)
        .px(px(10.))
        .py(px(7.))
        .rounded(px(6.))
        .text_size(px(13.))
        .line_height(px(19.5))
        .font_weight(FontWeight::SEMIBOLD)
        .bg(background)
        .text_color(ink)
        .when(!enabled, |this| this.opacity(0.5))
        .when(enabled, |this| this.cursor_pointer().hover(move |s| s.bg(hover).text_color(ink)))
        .child(label.into())
}

/// A checkbox and its label (`.settings-check`), with an optional detail.
pub fn checkbox(id: impl Into<ElementId>, label: impl Into<SharedString>, detail: Option<String>, checked: bool, enabled: bool, pal: &Pal) -> Stateful<Div> {
    let (accent, border, ink) = (pal.accent, pal.control_border, pal.window);
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(9.))
        .py(px(5.))
        .when(!enabled, |d| d.opacity(0.5))
        .when(enabled, |d| d.cursor_pointer())
        .child(
            div()
                .size(px(16.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .border_1()
                .border_color(if checked { accent } else { border })
                .when(checked, |d| d.bg(accent).child(crate::icons::icon("check", 12., ink))),
        )
        .child(div().text_size(px(13.)).text_color(pal.text).child(label.into()))
        .when_some(detail, |d, detail| d.child(div().text_size(px(12.)).text_color(pal.muted).child(detail)))
}
