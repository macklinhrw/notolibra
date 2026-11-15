//! The `/` command menu's popup (`.slash-menu` in src/blocks/blocks.css,
//! built by `render` in src/editor/block-commands.ts).

use crate::appearance::Colors;
use gpui::{AnyElement, App, ParentElement, Styled, Window, div, prelude::*, px};
use gpui_kit::gpui;
use note_model::slash::EditorCommand;
use ui::StyledExt as _;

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
pub fn render(
    menu: &SlashMenu,
    c: &Colors,
    at: crate::popup_place::Anchor,
    on_accept: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let u = crate::app_theme::ui_colors(c);
    let on_accept = std::rc::Rc::new(on_accept);
    // Rows choose on press, so the editor keeps its caret.
    let rows = menu.commands.iter().enumerate().map(|(index, command)| {
        let accept = on_accept.clone();
        ::ui::MenuRow::new(("slash-command", index), command.label)
            .description(command.description)
            .active(index == menu.selected)
            .on_press(move |_, window, cx| accept(index, window, cx))
    });
    let footer = if menu.commands.is_empty() { "No matching commands" } else { "↑↓ Choose · ↵ Select · Esc Dismiss" };
    let popup = ::ui::floating_surface(&u)
        .id("slash-menu")
        .occlude()
        .w(px(300.))
        .p(px(4.))
        .children(rows)
        .child(div().px(px(8.)).pt(px(6.)).pb(px(2.)).text_style(::ui::Type::Caption).text_color(u.muted_foreground).child(footer));
    crate::popup_place::place(popup, at)
}
