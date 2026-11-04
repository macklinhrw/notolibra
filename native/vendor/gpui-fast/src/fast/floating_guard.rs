// Notolibra patch (vendor/README.md, gpui-fast, twentieth patch).
//! The floating guard: finds surfaces drawn over the window (menus,
//! dropdowns, popovers, pickers, dialogs) that skip the app's floating
//! material, so they don't take the floating panes' opacity and blur.
//!
//! Every fill drawn on the overlay surface (deferred and window-level
//! draws) that is large and solid enough to be a surface must lie inside a
//! rectangle something declared as a floating surface this frame or the last
//! ([`Window::declare_floating`]): gpui-component's `floating` wrapper, a
//! modal dialog's panel, or a deliberate exception (a dragged tab's ghost).
//! The last frame's rectangles count too, since a view redrawn inside a
//! surface drawn from its cache doesn't run the surface's paint again.
//!
//! October 31, 2026 (Macklin): "some dropdowns in the settings menu do not get
//! their blurred applied … none of these kinds of components/ui should ever
//! be inconsistent with the rest of the app or uncaught." Each surface had
//! to opt in to the material; the ones that didn't went unnoticed.
//!
//! The guard is off unless [`set_floating_guard`] turns it on (verification
//! runs). Each fault is logged once as `floating: FAIL …` and kept for
//! [`floating_faults`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::{Bounds, Pixels, WindowId};

static ON: AtomicBool = AtomicBool::new(false);
static FAULTS: Mutex<Vec<String>> = Mutex::new(Vec::new());
const MAX_FAULTS: usize = 32;
/// A fill smaller than this on either side (logical pixels) is a mark (a
/// caret, a focus ring's edge, a divider's highlight), not a surface.
const MIN_SIDE: f32 = 24.;
/// A fill fainter than this is a tint, not a surface.
const MIN_ALPHA: f32 = 0.5;
/// Antialiasing and snapping, in logical pixels.
const TOLERANCE: f32 = 2.;

#[derive(Default)]
struct State {
    declared: Vec<Bounds<Pixels>>,
    declared_last: Vec<Bounds<Pixels>>,
    fills: Vec<(Bounds<Pixels>, String)>,
}

thread_local! {
    static WINDOWS: RefCell<HashMap<WindowId, State>> = RefCell::new(HashMap::new());
}

/// Turns the guard on or off for the process.
pub fn set_floating_guard(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// The faults found since the guard was turned on, each described once.
pub fn floating_faults() -> Vec<String> {
    FAULTS.lock().map(|faults| faults.clone()).unwrap_or_default()
}

pub(crate) fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

pub(crate) fn declare(window: WindowId, bounds: Bounds<Pixels>) {
    if !on() {
        return;
    }
    WINDOWS.with(|w| w.borrow_mut().entry(window).or_default().declared.push(bounds));
}

/// A fill painted on the overlay: `bounds` logical, `alpha` after opacity.
/// A fill covering most of the window (`viewport`) is a modal's scrim, not
/// a surface.
pub(crate) fn fill(window: WindowId, viewport: crate::Size<Pixels>, bounds: Bounds<Pixels>, alpha: f32, describe: impl FnOnce() -> String) {
    if alpha < MIN_ALPHA || f32::from(bounds.size.width) < MIN_SIDE || f32::from(bounds.size.height) < MIN_SIDE {
        return;
    }
    if bounds.size.width >= viewport.width * 0.9 && bounds.size.height >= viewport.height * 0.9 {
        return;
    }
    let description = describe();
    WINDOWS.with(|w| w.borrow_mut().entry(window).or_default().fills.push((bounds, description)));
}

fn inside(inner: &Bounds<Pixels>, outer: &Bounds<Pixels>) -> bool {
    let t = TOLERANCE;
    f32::from(inner.origin.x) >= f32::from(outer.origin.x) - t
        && f32::from(inner.origin.y) >= f32::from(outer.origin.y) - t
        && f32::from(inner.origin.x + inner.size.width) <= f32::from(outer.origin.x + outer.size.width) + t
        && f32::from(inner.origin.y + inner.size.height) <= f32::from(outer.origin.y + outer.size.height) + t
}

/// After a frame is drawn: every fill must be inside a declared surface.
pub(crate) fn finish_frame(window: WindowId) {
    if !on() {
        return;
    }
    let faults: Vec<String> = WINDOWS.with(|w| {
        let mut w = w.borrow_mut();
        let state = w.entry(window).or_default();
        let fills = std::mem::take(&mut state.fills);
        let faults = fills
            .into_iter()
            .filter(|(bounds, _)| !state.declared.iter().chain(state.declared_last.iter()).any(|outer| inside(bounds, outer)))
            .map(|(bounds, description)| {
                format!(
                    "a surface drawn over the window without the floating material (`ui::floating`, `ui::Panel` or `ui::popover_at`): {description} at ({:.0}, {:.0}) {:.0}×{:.0}",
                    f32::from(bounds.origin.x),
                    f32::from(bounds.origin.y),
                    f32::from(bounds.size.width),
                    f32::from(bounds.size.height)
                )
            })
            .collect();
        state.declared_last = std::mem::take(&mut state.declared);
        faults
    });
    if faults.is_empty() {
        return;
    }
    let Ok(mut kept) = FAULTS.lock() else { return };
    for fault in faults {
        // Once per element and colour, wherever it moves.
        let key = fault.rsplit_once(" at (").map_or(fault.as_str(), |(key, _)| key);
        if kept.len() >= MAX_FAULTS || kept.iter().any(|k| k.starts_with(key)) {
            continue;
        }
        log::error!("floating: FAIL {fault}");
        kept.push(fault);
    }
}
