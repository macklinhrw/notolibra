//! The `/` command menu's popup (`.slash-menu` in src/blocks/blocks.css,
//! built by `render` in src/editor/block-commands.ts).

use crate::appearance::Colors;
use gpui_kit::gpui;
use note_model::palette::Var;
use gpui::{
    AnyElement, App, IntoElement, ParentElement, Pixels, Point, Styled, Window, anchored, deferred, div, prelude::*,
    px,
};
use note_model::slash::EditorCommand;

/// The open menu: the range the query occupies and the matching commands.
#[derive(Clone, Debug)]
pub struct SlashMenu {
    pub from: usize,
    pub to: usize,
    pub query: String,
    pub commands: Vec<&'static EditorCommand>,
    pub selected: usize,
}

impl SlashMenu {
    /// `${from}:${query}`: Escape or a click outside dismisses this exact query.
    pub fn signature(&self) -> String {
        format!("{}:{}", self.from, self.query)
    }
}

/// The popup, its top-left at `position` (window coordinates): 300px wide,
/// a row per command (label over description), and the key hint footer.
pub fn render(menu: &SlashMenu, c: &Colors, position: Point<Pixels>, on_accept: impl Fn(usize, &mut Window, &mut App) + 'static) -> AnyElement {
    let on_accept = std::rc::Rc::new(on_accept);
    let rows = menu.commands.iter().enumerate().map(|(index, command)| {
        let accept = on_accept.clone();
        div()
            .id(("slash-command", index))
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(4.))
            .cursor_pointer()
            .when(index == menu.selected, |row| row.bg(c[Var::AccentSoft]))
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                accept(index, window, cx);
            })
            .child(div().text_size(px(13.)).text_color(c[Var::Text]).child(command.label))
            .child(div().text_size(px(11.)).text_color(c[Var::Muted]).child(command.description))
    });
    let footer = if menu.commands.is_empty() { "No matching commands" } else { "↑↓ Choose · Enter Select · Esc Dismiss" };
    let popup = div()
        .id("slash-menu")
        .occlude()
        .w(px(300.))
        .p(px(5.))
        .bg(c[Var::Pane])
        .border_1()
        .border_color(c[Var::Border])
        .rounded(px(7.))
        .shadow_lg()
        .text_size(px(13.))
        .line_height(px(13. * 1.4))
        .children(rows)
        .child(div().px(px(10.)).py(px(5.)).text_size(px(11.)).text_color(c[Var::Muted]).child(footer));
    deferred(anchored().position(position).snap_to_window_with_margin(px(8.)).child(popup))
        .with_priority(1)
        .into_any_element()
}
