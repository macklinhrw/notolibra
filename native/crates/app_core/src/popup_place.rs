//! Where the caret popups (`[[` and `#` completion, the `/` menu, the
//! reminder menu, math completion) hang: below the caret's line, or above
//! it when there isn't room below, never over the line being typed. As the
//! Electron pickers place themselves (`place()` in wiki-completion.ts:
//! `rect.bottom + 6 + height > innerHeight - 8 ? rect.top - height - 6 :
//! rect.bottom + 6`). Until October 20, 2026 they were pushed up into the
//! window instead, over the text (Macklin: "i cant see what im typing
//! because the popover covers it").
//!
//! The popup goes in a column with a clear spacer the line's height (plus
//! the gap) above it and the gap below, anchored at the line's top. gpui's
//! default fit (`SwitchAnchor`) hangs the column down from there when it
//! fits, which puts the popup just below the line, and otherwise up from
//! there, which ends the popup just above it. The spacers draw nothing
//! and take no clicks.

use gpui_kit::gpui;
use gpui::{AnyElement, IntoElement, ParentElement, Pixels, Styled, anchored, deferred, div, point};

/// The caret's line, in window coordinates, and the gap to keep from it.
#[derive(Clone, Copy, Debug)]
pub struct Anchor {
    pub x: Pixels,
    /// The line's top and height (the caret's).
    pub top: Pixels,
    pub height: Pixels,
    pub gap: Pixels,
}

pub fn place(popup: impl IntoElement, at: Anchor) -> AnyElement {
    let column = div()
        .flex()
        .flex_col()
        .child(div().h(at.height + at.gap))
        .child(popup)
        .child(div().h(at.gap));
    deferred(anchored().position(point(at.x, at.top)).child(column))
        .with_priority(1)
        .into_any_element()
}
