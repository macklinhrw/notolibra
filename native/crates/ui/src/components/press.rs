//! Triggers toggle what they open (Macklin, October 27, 2026: "if you click
//! a trigger button which opens some sort of menu/dropdown/etc, clicking
//! that trigger again will always close that thing, not re-open it with a
//! flash").
//!
//! A popup closes on a press outside it in the press's capture phase, before
//! the trigger under the pointer hears it, so the trigger found it closed and
//! opened it again. Now a popup closed by a press outside it records the
//! press with its key ([`closed_by_press`]); its trigger, handed that same
//! press, leaves it closed ([`reopens`], [`reopens_click`]). The key names
//! the popup, so a press on another trigger still closes one popup and opens
//! the other. A record is used once.
//!
//! Popups built on gpui-base's popover (`ui::menu::Popover`, `DropdownMenu`)
//! already toggle: their trigger only acts when the open state is what it
//! drew. [`crate::popover_at`] records for its callers.

use gpui_kit::{ClickEvent, Point, Pixels, SharedString};
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// Long enough for a slow click's release; a record is also used up by the
/// first trigger that asks.
const SAME_PRESS: Duration = Duration::from_secs(3);

thread_local! {
    static CLOSED: RefCell<Option<(SharedString, Point<Pixels>, Instant)>> = const { RefCell::new(None) };
}

/// `key`'s popup closed on a press at `position` outside it.
pub fn closed_by_press(key: impl Into<SharedString>, position: Point<Pixels>) {
    CLOSED.with(|closed| *closed.borrow_mut() = Some((key.into(), position, Instant::now())));
}

/// Whether the press at `position` just closed `key`'s popup, so its trigger
/// should leave it closed. Answers yes once.
pub fn reopens(key: &str, position: Point<Pixels>) -> bool {
    CLOSED.with(|closed| {
        let mut closed = closed.borrow_mut();
        let hit = closed.as_ref().is_some_and(|(k, at, when)| {
            k.as_ref() == key && (f32::from(at.x - position.x)).abs() < 0.5 && (f32::from(at.y - position.y)).abs() < 0.5 && when.elapsed() < SAME_PRESS
        });
        if hit {
            *closed = None;
        }
        hit
    })
}

/// [`reopens`] for a click: its press's position (keyboard clicks never are).
pub fn reopens_click(key: &str, event: &ClickEvent) -> bool {
    match event {
        ClickEvent::Mouse(click) => reopens(key, click.down.position),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{closed_by_press, reopens};
    use gpui_kit::{point, px};

    #[test]
    fn the_closing_press_reopens_only_its_own_popup_once() {
        let at = point(px(10.), px(20.));
        closed_by_press("menu", at);
        assert!(!reopens("other", at));
        assert!(!reopens("menu", point(px(12.), px(20.))));
        assert!(reopens("menu", at));
        // Used up: the next press on the trigger opens it.
        assert!(!reopens("menu", at));
    }
}
