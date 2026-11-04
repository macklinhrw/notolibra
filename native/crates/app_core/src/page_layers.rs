//! Where each browser page's native surface sits among the workspace's
//! layers (the workspace's `pane_layers` draws the layers): inside its
//! pane's surface, or under every layer. The page side lives here, so the
//! browser applet reaches it without the workspace.

use gpui_kit::*;
use std::cell::RefCell;
use std::collections::HashMap;

/// A floating pane's resize bands, along its sides and foot (the workspace's `floats::GRAB`).
pub const GRAB: f32 = 4.;
/// The pane divider's grab area over a tiled page's left edge (the browser's `DIVIDER_CLEARANCE`).
pub const DIVIDER_CLEARANCE: f32 = 2.;

#[derive(Default)]
pub struct Stack {
    /// Each page's surface, by its `BrowserPane` entity.
    pub pages: HashMap<EntityId, CompositionSurfaceId>,
    /// The surface each hosted page is inside, and whether it floats.
    pub hosts: HashMap<EntityId, (CompositionSurfaceId, bool)>,
    /// The lowest layer: pages at the root stay under it.
    pub lowest: Option<CompositionSurfaceId>,
    /// The floating panes' surfaces and rectangles, bottom to top.
    pub rects: Vec<(CompositionSurfaceId, Bounds<Pixels>)>,
}

thread_local! {
    pub static STACK: RefCell<Stack> = RefCell::new(Stack::default());
}

/// A floating page leaves the pointer to its pane's resize bands along its
/// sides and foot (`floats::GRAB`); a tiled one to the divider at its left
/// (`browser_pane`).
pub const FLOATING_INSETS: [f32; 4] = [GRAB, 0., GRAB, GRAB];

pub fn tiled_insets() -> [f32; 4] {
    [DIVIDER_CLEARANCE, 0., 0., 0.]
}

/// A page's surface was made (`BrowserPane`'s first layout): it goes inside
/// its pane's surface, or under every layer.
pub fn page_created(window: &Window, page: EntityId, surface: CompositionSurfaceId) {
    let (host, lowest) = STACK.with(|stack| {
        let mut stack = stack.borrow_mut();
        stack.pages.insert(page, surface);
        (stack.hosts.get(&page).copied(), stack.lowest)
    });
    let Ok(composition) = window.enable_window_composition() else { return };
    let placed = match (host, lowest) {
        (Some((host, floating)), _) => composition
            .reparent(surface, Some(host))
            .and_then(|()| composition.set_input_insets(surface, if floating { FLOATING_INSETS } else { tiled_insets() })),
        (None, Some(lowest)) => composition.place_below(surface, lowest),
        (None, None) => Ok(()),
    };
    if let Err(error) = placed {
        log::warn!("pane layers: placing a new page: {error:#}");
    }
}

/// Whether a floating pane above `page` covers `point` (window
/// coordinates). A page's element hears presses by its bounds, so it asks
/// before taking one (`browser_pane`).
pub fn covers(page: EntityId, point: Point<Pixels>) -> bool {
    STACK.with(|stack| {
        let stack = stack.borrow();
        let above = match stack.hosts.get(&page) {
            Some((host, true)) => stack.rects.iter().position(|(s, _)| s == host).map_or(0, |at| at + 1),
            _ => 0,
        };
        stack.rects[above.min(stack.rects.len())..].iter().any(|(_, rect)| rect.contains(&point))
    })
}

/// A page's surface is gone (its tab closed).
pub fn page_closed(page: EntityId) {
    STACK.with(|stack| {
        let mut stack = stack.borrow_mut();
        stack.pages.remove(&page);
        stack.hosts.remove(&page);
    });
}
