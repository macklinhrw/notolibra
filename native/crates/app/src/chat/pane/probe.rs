//! Where named controls were last drawn, so the hidden checks can press
//! them with real mouse events (the limit banner's buttons, Cite, a
//! message's Copy link, the chat list's search). Recording costs a hash
//! insert per drawn control.

use gpui_kit::*;
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static PLACES: RefCell<HashMap<String, Bounds<Pixels>>> = RefCell::default();
}

/// An absolutely placed, empty element that records its parent's bounds
/// under `name` (the parent must be `relative`).
pub fn probe(name: impl Into<String>) -> impl IntoElement {
    let name = name.into();
    canvas(
        move |bounds, _, _| {
            PLACES.with(|p| p.borrow_mut().insert(name.clone(), bounds));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Where `name` was last drawn.
pub fn probed(name: &str) -> Option<Bounds<Pixels>> {
    PLACES.with(|p| p.borrow().get(name).copied())
}

/// Forgets every place (a check about to look for one that must appear).
pub fn forget_probes() {
    PLACES.with(|p| p.borrow_mut().clear());
}
