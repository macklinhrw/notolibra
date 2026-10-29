//! Focus helpers for components whose focus ring belongs to a part (a
//! checkbox's box, a radio's dot) rather than to the element that takes
//! focus.

use gpui_kit::*;

/// A focus handle kept for the element `id` across renders.
pub fn keyed(id: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    window.use_keyed_state(child_id(id, "ui-focus"), cx, |_, cx| cx.focus_handle()).read(cx).clone()
}

/// Whether `handle` is focused and the focus came from the keyboard, as
/// `:focus-visible` decides.
pub fn visible(handle: &FocusHandle, window: &Window) -> bool {
    handle.is_focused(window) && window.last_input_was_keyboard()
}

/// A focus ring for an element with corner `radius`: a 2 px outline in
/// `color`, 1 px outside the element, so it shows on any fill (a ghost
/// button's, a checked box's) and takes no layout room. Add it as a child;
/// the element is its containing block.
pub fn ring(radius: Pixels, color: Hsla) -> Div {
    let gap = px(3.);
    div().absolute().top(-gap).left(-gap).right(-gap).bottom(-gap).rounded(radius + gap).border_2().border_color(color)
}

/// The id of `id`'s part `name`.
pub fn child_id(id: &ElementId, name: &'static str) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new(id.clone()), SharedString::new_static(name))
}
