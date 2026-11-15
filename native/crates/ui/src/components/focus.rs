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

/// A focus ring around a small part (a checkbox's box, a radio's dot, a
/// switch, a swatch) with corner `radius`: a 2 px outline in `color`, 2 px
/// outside the part, so the gap keeps it apart from a fill of the same
/// colour (a checked box) and it takes no layout room. Add it as a child;
/// the part is its containing block. Controls and rows use [`inset_ring`].
pub fn ring(radius: Pixels, color: Hsla) -> Div {
    let reach = px(4.);
    div().absolute().top(-reach).left(-reach).right(-reach).bottom(-reach).rounded(radius + reach).border_2().border_color(color)
}

/// The focus ring of a control or a row with corner `radius` (T3 Code's
/// `ring-2 ring-offset-1`, drawn inside; November 4, 2026): a 2 px ring in
/// `color` on the element's own edge, then a 1 px line of `gap` (the
/// window's background) inside it, so it reads on any fill, its own colour
/// included, and never reaches past the element or over its neighbours.
/// Add it as a child; the element is its containing block.
pub fn inset_ring(radius: Pixels, color: Hsla, gap: Hsla) -> Div {
    div().absolute().top_0().left_0().right_0().bottom_0().rounded(radius).border_2().border_color(color).child(
        div().absolute().top_0().left_0().right_0().bottom_0().rounded(crate::radius::inside(radius, px(2.))).border_1().border_color(gap),
    )
}

/// [`inset_ring`] for an element with a 1 px border (a button): the caller
/// turns its own border `color` while focused, and this adds the second
/// pixel of ring and the 1 px `gap` inside it, so the element's edge is the
/// ring's outer pixel and never shows as a rim outside it.
pub fn ring_within_border(radius: Pixels, color: Hsla, gap: Hsla) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom_0()
        .rounded(crate::radius::inside(radius, px(1.)))
        .border_1()
        .border_color(color)
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0()
                .rounded(crate::radius::inside(radius, px(2.)))
                .border_1()
                .border_color(gap),
        )
}

/// The id of `id`'s part `name`.
pub fn child_id(id: &ElementId, name: &'static str) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new(id.clone()), SharedString::new_static(name))
}
