//! What the reader and the Books library share for the keyboard: bringing
//! the cursor's row into view, and Vim mode's `f` hints over the pane
//! (`app_core::hints::NativeHints`, as Learn's).

use crate::hints::{HintAction, HintKey, NativeHints};
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;

/// Keeps a keyboard cursor in view: the cursor's element paints its bounds
/// here, and while `pending` is set its scroll moves just enough to show it.
#[derive(Clone, Default)]
pub struct Reveal {
    pending: Rc<Cell<bool>>,
}

impl Reveal {
    /// The cursor moved: show it in the next frame.
    pub fn request(&self) {
        self.pending.set(true);
    }

    /// An empty element for the cursor's element to hold (it fills it):
    /// when it paints and a reveal is pending, `scroll` moves to show it.
    pub fn marker(&self, scroll: &ScrollHandle) -> impl IntoElement + use<> {
        let (pending, scroll) = (self.pending.clone(), scroll.clone());
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                if pending.replace(false) && scroll_into_view(&scroll, bounds, px(12.)) {
                    window.request_animation_frame();
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

/// Scrolls `scroll` so `item` (window coordinates, as painted) shows with
/// `margin` around it; true when it moved.
pub fn scroll_into_view(scroll: &ScrollHandle, item: Bounds<Pixels>, margin: Pixels) -> bool {
    let view = scroll.bounds();
    if view.size.height <= px(0.) {
        return false;
    }
    let offset = scroll.offset();
    let mut y = offset.y;
    if item.top() < view.top() + margin || item.size.height > view.size.height - margin * 2. {
        y += view.top() + margin - item.top();
    } else if item.bottom() > view.bottom() - margin {
        y -= item.bottom() - (view.bottom() - margin);
    }
    let y = y.min(px(0.)).max(-scroll.max_offset().y);
    if (y - offset.y).abs() < px(0.5) {
        return false;
    }
    scroll.set_offset(point(offset.x, y));
    true
}

/// A key while hints show: `None` when they took it and are still showing,
/// or the action of the hint chosen; they end on any other key.
pub fn hint_key(hints: &mut Option<NativeHints>, keystroke: &Keystroke) -> Option<HintAction> {
    let shown = hints.as_mut()?;
    let m = &keystroke.modifiers;
    let key = if m.control || m.platform || m.alt { "cancel" } else { keystroke.key.as_str() };
    match shown.key(key) {
        HintKey::Narrowed => None,
        HintKey::Cancelled => {
            *hints = None;
            None
        }
        HintKey::Chosen(action) => {
            *hints = None;
            Some(action)
        }
    }
}

/// Does what a chosen hint says, after this key's frame, so the press lands
/// on what was hinted.
pub fn activate_later(action: HintAction, window: &mut Window, cx: &mut App) {
    window.defer(cx, move |window, cx| crate::hints::activate(action, window, cx));
}
