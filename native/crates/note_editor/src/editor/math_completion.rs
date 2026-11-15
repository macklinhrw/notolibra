//! The `\command` completion list in math (`src/math/completion.ts`, drawn
//! by CodeMirror's autocomplete tooltip as `src/settings/editor-theme.ts`
//! themes it: the pane surface, muted text, the soft accent for the
//! selected option, monospace labels with the keyword icon).

use crate::appearance::Colors;
use editor_core::math::MathCompletion;
use gpui::{AnyElement, App, ParentElement, Styled, Window, prelude::*, px};
use gpui_kit::gpui;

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
    at: crate::popup_place::Anchor,
    on_accept: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let on_accept = std::rc::Rc::new(on_accept);
    let first = first_visible(completion.options.len(), selected);
    let end = (first + VISIBLE).min(completion.options.len());
    let u = crate::app_theme::ui_colors(c);
    // LaTeX commands, in the editor's monospace; rows choose on press, so
    // the formula keeps its caret.
    let rows = completion.options[first..end].iter().enumerate().map(|(offset, (label, _))| {
        let index = first + offset;
        let accept = on_accept.clone();
        ::ui::MenuRow::new(("math-completion", index), label.clone())
            .icon("sigma")
            .font_family(mono.clone())
            .active(index == selected)
            .on_press(move |_, window, cx| accept(index, window, cx))
    });
    let popup = ::ui::floating_surface(&u).id("math-completion-popup").occlude().min_w(px(250.)).p(px(4.)).flex().flex_col().children(rows);
    crate::popup_place::place(popup, at)
}
