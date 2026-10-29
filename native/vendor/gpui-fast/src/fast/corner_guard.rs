// Notolibra patch (vendor/README.md, gpui-fast, seventh patch).
//! The corner guard: finds two drawing faults that rounded surfaces hide
//! until someone looks closely at a corner (October 22, 2026: the launcher
//! popup's corners showed a darker square where they should have shown the
//! window behind).
//!
//! - **A fill past a rounded element's corner.** An element with corners,
//!   a fill or an edge, and content that is not clipped (`overflow`
//!   visible on either axis) lets a descendant's square fill, or one whose
//!   corners don't nest inside its own, show outside its curve. Content
//!   clipped to a rectangle inside it (a scrolled list) counts with the
//!   clip's square corners.
//! - **A shadow cut by a clip the size of its element.** A shadow paints
//!   outside its element. Inside an ancestor that clips to the element's own
//!   box, it shows only within that box: in the corners, as a dark fill.
//!
//! The guard is off unless [`set_corner_guard`] turns it on (verification
//! runs). Each fault is logged once as `corners: FAIL …` and kept for
//! [`corner_faults`].

use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::{Bounds, BoxShadow, ContentMask, Corners, Pixels, Point, ScaledPixels, point};

static ON: AtomicBool = AtomicBool::new(false);
static FAULTS: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Faults kept and logged; later ones are dropped (an animation would
/// otherwise log one per frame).
const MAX_FAULTS: usize = 32;
/// Antialiasing's allowance, in device pixels.
const TOLERANCE: f32 = 1.;
/// How close, in logical pixels, each edge of a clip must be to an
/// element's for the clip to count as the element's own box.
const HUG: f32 = 4.;

thread_local! {
    /// The rounded elements being painted, innermost last. `None` marks one
    /// that clips its content to its corners: what it contains can't show
    /// outside it, so outer corners don't apply.
    static ROUNDED: RefCell<Vec<Option<Rounded>>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Copy)]
struct Rounded {
    bounds: Bounds<ScaledPixels>,
    radii: Corners<ScaledPixels>,
}

/// Turns the guard on or off for the process.
pub fn set_corner_guard(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// The faults found since the guard was turned on, each described once.
pub fn corner_faults() -> Vec<String> {
    FAULTS.lock().map(|faults| faults.clone()).unwrap_or_default()
}

fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

fn report(fault: String) {
    let Ok(mut faults) = FAULTS.lock() else { return };
    if faults.len() < MAX_FAULTS && !faults.contains(&fault) {
        log::warn!("corners: FAIL {fault}");
        faults.push(fault);
    }
}

/// Called before an element paints its children. `visible`: it draws a
/// fill or an edge; `clips`: its content is clipped to its corners.
/// Returns whether [`leave`] must pop.
pub(crate) fn enter(
    bounds: Bounds<Pixels>,
    radii: Corners<Pixels>,
    visible: bool,
    clips: bool,
    scale: f32,
) -> bool {
    if !enabled() {
        return false;
    }
    let rounded = radii.top_left > Pixels::ZERO
        || radii.top_right > Pixels::ZERO
        || radii.bottom_right > Pixels::ZERO
        || radii.bottom_left > Pixels::ZERO;
    if !rounded || (!visible && !clips) {
        return false;
    }
    let entry = (!clips).then(|| Rounded { bounds: bounds.scale(scale), radii: radii.scale(scale) });
    ROUNDED.with(|stack| stack.borrow_mut().push(entry));
    true
}

/// Called after an element painted its children, with [`enter`]'s result.
pub(crate) fn leave(entered: bool) {
    if entered {
        ROUNDED.with(|stack| {
            stack.borrow_mut().pop();
        });
    }
}

/// Checks a quad about to be drawn against the innermost rounded element
/// that doesn't clip it.
pub(crate) fn check_quad(
    bounds: Bounds<ScaledPixels>,
    radii: Corners<ScaledPixels>,
    content_mask: &ContentMask<ScaledPixels>,
    visible: bool,
    scale: f32,
) {
    if !enabled() || !visible {
        return;
    }
    let Some(outer) = ROUNDED.with(|stack| stack.borrow().last().copied().flatten()) else { return };
    let shown = bounds.intersect(&content_mask.bounds);
    if shown.size.width.0 <= 0. || shown.size.height.0 <= 0. {
        return;
    }
    // Only what lies within the element is its content; a focus ring or a
    // badge drawn past its edge surrounds it rather than filling it.
    let within = shown.left().0 >= outer.bounds.left().0 - TOLERANCE
        && shown.top().0 >= outer.bounds.top().0 - TOLERANCE
        && shown.right().0 <= outer.bounds.right().0 + TOLERANCE
        && shown.bottom().0 <= outer.bounds.bottom().0 + TOLERANCE;
    if !within {
        return;
    }
    for corner in CORNERS {
        let outer_radius = corner.radius(&outer.radii).0;
        if outer_radius <= 0. {
            continue;
        }
        // A corner the clip cut off is square.
        let own = corner.point(&shown);
        let inner_radius = if near(own, corner.point(&bounds)) { corner.radius(&radii).0 } else { 0. };
        if let Some(at) = past_curve(corner, own, inner_radius, corner.point(&outer.bounds), outer_radius) {
            report(format!(
                "a fill at {} reaches past the {} corner ({} px) of a rounded element at {} that doesn't clip its content, near {}: round the parent with ui's rounded_clip, or nest the child's corners with radius::inside",
                logical(shown, scale),
                corner.name,
                outer_radius / scale,
                logical(outer.bounds, scale),
                logical_point(at, scale),
            ));
            return;
        }
    }
}

/// Checks an element's drop shadows against the clip they are drawn in.
pub(crate) fn check_shadows(
    element: Bounds<ScaledPixels>,
    content_mask: &ContentMask<ScaledPixels>,
    viewport: Bounds<ScaledPixels>,
    shadows: &[BoxShadow],
    scale: f32,
) {
    if !enabled() || shadows.iter().all(|shadow| shadow.inset || shadow.color.a == 0.) {
        return;
    }
    let mask = content_mask.bounds;
    if near_bounds(mask, viewport, scale) {
        return;
    }
    let hug = HUG * scale;
    let hugs = (mask.left().0 - element.left().0).abs() <= hug
        && (mask.top().0 - element.top().0).abs() <= hug
        && (mask.right().0 - element.right().0).abs() <= hug
        && (mask.bottom().0 - element.bottom().0).abs() <= hug;
    if !hugs {
        return;
    }
    let cut = shadows.iter().filter(|shadow| !shadow.inset && shadow.color.a > 0.).any(|shadow| {
        let reach = (shadow.spread_radius + shadow.blur_radius).0 * scale;
        let left = element.left().0 + shadow.offset.x.0 * scale - reach;
        let right = element.right().0 + shadow.offset.x.0 * scale + reach;
        let top = element.top().0 + shadow.offset.y.0 * scale - reach;
        let bottom = element.bottom().0 + shadow.offset.y.0 * scale + reach;
        left < mask.left().0 - TOLERANCE
            || top < mask.top().0 - TOLERANCE
            || right > mask.right().0 + TOLERANCE
            || bottom > mask.bottom().0 + TOLERANCE
    });
    if cut {
        report(format!(
            "the shadow of an element at {} is cut by a clip the size of the element ({}): it shows only inside the element's box, darkening its corners. Cast it from the outermost surface (a ui Panel or Dialog), outside any clip",
            logical(element, scale),
            logical(mask, scale),
        ));
    }
}

#[derive(Clone, Copy)]
struct Corner {
    name: &'static str,
    /// Which way the corner points: -1 left or up, 1 right or down.
    x: f32,
    y: f32,
}

const CORNERS: [Corner; 4] = [
    Corner { name: "top-left", x: -1., y: -1. },
    Corner { name: "top-right", x: 1., y: -1. },
    Corner { name: "bottom-right", x: 1., y: 1. },
    Corner { name: "bottom-left", x: -1., y: 1. },
];

impl Corner {
    fn point(self, bounds: &Bounds<ScaledPixels>) -> Point<ScaledPixels> {
        point(
            if self.x < 0. { bounds.left() } else { bounds.right() },
            if self.y < 0. { bounds.top() } else { bounds.bottom() },
        )
    }

    fn radius(self, radii: &Corners<ScaledPixels>) -> ScaledPixels {
        match (self.x < 0., self.y < 0.) {
            (true, true) => radii.top_left,
            (false, true) => radii.top_right,
            (false, false) => radii.bottom_right,
            (true, false) => radii.bottom_left,
        }
    }
}

/// A point of the inner shape's corner (its curve, or its point when
/// square) that lies inside the outer element's box but outside its curve.
fn past_curve(
    corner: Corner,
    inner: Point<ScaledPixels>,
    inner_radius: f32,
    outer: Point<ScaledPixels>,
    outer_radius: f32,
) -> Option<Point<ScaledPixels>> {
    let (inner_x, inner_y) = (inner.x.0 - corner.x * inner_radius, inner.y.0 - corner.y * inner_radius);
    let (outer_x, outer_y) = (outer.x.0 - corner.x * outer_radius, outer.y.0 - corner.y * outer_radius);
    let samples = if inner_radius > 0. { 5 } else { 1 };
    (0..samples).find_map(|step| {
        let angle = std::f32::consts::FRAC_PI_2 * step as f32 / (samples - 1).max(1) as f32;
        let x = inner_x + corner.x * inner_radius * angle.cos();
        let y = inner_y + corner.y * inner_radius * angle.sin();
        // Beyond the outer curve's centre toward the corner, and inside the
        // outer box.
        let in_corner = (x - outer_x) * corner.x > 0.
            && (y - outer_y) * corner.y > 0.
            && (x - outer.x.0) * corner.x <= TOLERANCE
            && (y - outer.y.0) * corner.y <= TOLERANCE;
        let outside = ((x - outer_x).powi(2) + (y - outer_y).powi(2)).sqrt() > outer_radius + TOLERANCE;
        (in_corner && outside).then(|| point(ScaledPixels(x), ScaledPixels(y)))
    })
}

fn near(a: Point<ScaledPixels>, b: Point<ScaledPixels>) -> bool {
    (a.x.0 - b.x.0).abs() <= 0.5 && (a.y.0 - b.y.0).abs() <= 0.5
}

fn near_bounds(a: Bounds<ScaledPixels>, b: Bounds<ScaledPixels>, scale: f32) -> bool {
    let close = |x: ScaledPixels, y: ScaledPixels| (x.0 - y.0).abs() <= scale;
    close(a.left(), b.left()) && close(a.top(), b.top()) && close(a.right(), b.right()) && close(a.bottom(), b.bottom())
}

fn logical(bounds: Bounds<ScaledPixels>, scale: f32) -> String {
    format!(
        "({:.0}, {:.0}) {:.0}×{:.0}",
        bounds.origin.x.0 / scale,
        bounds.origin.y.0 / scale,
        bounds.size.width.0 / scale,
        bounds.size.height.0 / scale
    )
}

fn logical_point(at: Point<ScaledPixels>, scale: f32) -> String {
    format!("({:.1}, {:.1})", at.x.0 / scale, at.y.0 / scale)
}
