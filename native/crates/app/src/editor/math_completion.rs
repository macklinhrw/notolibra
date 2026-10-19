//! The `\command` completion list in math (`src/math/completion.ts`, drawn
//! by CodeMirror's autocomplete tooltip as `src/settings/editor-theme.ts`
//! themes it: the pane surface, muted text, the soft accent for the
//! selected option, monospace labels with the keyword icon).

use crate::appearance::Colors;
use gpui_kit::gpui;
use note_model::palette::Var;
use gpui::{
    AnyElement, App, IntoElement, ParentElement, Pixels, Point, Styled, Window, anchored, deferred, div, prelude::*,
    px,
};
use editor_core::math::MathCompletion;

/// Rows shown at once (`max-height: 10em` at the list's line height).
pub const VISIBLE: usize = 7;

/// The first row shown, keeping the selection in view.
pub fn first_visible(count: usize, selected: usize) -> usize {
    if count <= VISIBLE { 0 } else { selected.saturating_sub(VISIBLE - 1).min(count - VISIBLE) }
}

pub fn render(
    completion: &MathCompletion,
    c: &Colors,
    selected: usize,
    mono: gpui::SharedString,
    position: Point<Pixels>,
    on_accept: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let on_accept = std::rc::Rc::new(on_accept);
    let first = first_visible(completion.options.len(), selected);
    let end = (first + VISIBLE).min(completion.options.len());
    let rows = completion.options[first..end].iter().enumerate().map(|(offset, (label, _))| {
        let index = first + offset;
        let accept = on_accept.clone();
        div()
            .id(("math-completion", index))
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(3.))
            .py(px(1.))
            .cursor_pointer()
            // `.cm-tooltip-autocomplete > ul > li[aria-selected]` (editor-theme.ts).
            .when(index == selected, |row| row.bg(c[Var::AccentSoft]).text_color(c[Var::Text]))
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                accept(index, window, cx);
            })
            // `.cm-completionIcon-keyword`: 🔑 at 90%, 0.6 opacity, 0.8em wide.
            .child(div().w(px(12.8)).text_size(px(14.4)).opacity(0.6).child("🔑\u{FE0E}"))
            .child(div().child(label.clone()))
    });
    // `.cm-tooltip`: the pane, muted text, the border.
    let popup = div()
        .id("math-completion-popup")
        .occlude()
        .min_w(px(250.))
        .bg(c[Var::Pane])
        .border_1()
        .border_color(c[Var::Border])
        .text_color(c[Var::Muted])
        .font_family(mono)
        .text_size(px(16.))
        .line_height(px(16. * 1.2))
        .flex()
        .flex_col()
        .children(rows);
    deferred(anchored().position(position).snap_to_window_with_margin(px(8.)).child(popup))
        .with_priority(1)
        .into_any_element()
}
