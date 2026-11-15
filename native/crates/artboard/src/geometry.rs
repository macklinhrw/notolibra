//! Item maths (`src/artboard/geometry.ts`): boxes, the item matrix, world
//! bounds, hit tests, the rubber band's separating-axis test, and the
//! transforms gestures apply (all returning new records).

use crate::model::{GROUP_PADDING, Item, Kind, Stroke, crop_of};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

pub const fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

/// An axis-aligned box (`Box`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

pub const fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { x, y, w, h }
}

/// Affine matrix `[a, b, c, d, e, f]`: x' = a·x + c·y + e, y' = b·x + d·y + f
/// (canvas order).
pub type Matrix = [f64; 6];

pub fn center(b: &Rect) -> Point {
    point(b.x + b.w / 2., b.y + b.h / 2.)
}

pub fn union<'a>(boxes: impl IntoIterator<Item = &'a Rect>) -> Option<Rect> {
    let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    let mut any = false;
    for b in boxes {
        any = true;
        x0 = x0.min(b.x);
        y0 = y0.min(b.y);
        x1 = x1.max(b.x + b.w);
        y1 = y1.max(b.y + b.h);
    }
    any.then(|| rect(x0, y0, x1 - x0, y1 - y0))
}

pub fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.x <= b.x + b.w && b.x <= a.x + a.w && a.y <= b.y + b.h && b.y <= a.y + a.h
}

pub fn expand(b: &Rect, by: f64) -> Rect {
    rect(b.x - by, b.y - by, b.w + by * 2., b.h + by * 2.)
}

pub fn box_from_points(a: Point, b: Point) -> Rect {
    rect(a.x.min(b.x), a.y.min(b.y), (a.x - b.x).abs(), (a.y - b.y).abs())
}

pub fn in_box(p: Point, b: &Rect) -> bool {
    p.x >= b.x && p.x <= b.x + b.w && p.y >= b.y && p.y <= b.y + b.h
}

/// `strokeBox`: a stroke's point bounds plus half its ink width
/// (perfect-freehand swells to about 1.75×).
pub fn stroke_box(stroke: &Stroke) -> Rect {
    *stroke.extent.get_or_init(|| {
        let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for p in stroke.points.chunks(3) {
            x0 = x0.min(p[0]);
            y0 = y0.min(p[1]);
            x1 = x1.max(p[0]);
            y1 = y1.max(p[1]);
        }
        let pad = stroke.size.stroke_width() * 0.9 + 1.;
        rect(x0 - pad, y0 - pad, x1 - x0 + pad * 2., y1 - y0 + pad * 2.)
    })
}

/// `localBox`: the item's own box before its transform (groups have none).
pub fn local_box(item: &Item) -> Rect {
    let (w, h) = match &item.kind {
        Kind::Stroke(stroke) => return stroke_box(stroke),
        Kind::Image(image) => {
            let crop = crop_of(image);
            (crop[2], crop[3])
        }
        Kind::Note(note) => (note.w, note.h),
        Kind::Group(_) => (0., 0.),
    };
    rect(-w / 2., -h / 2., w, h)
}

/// `itemMatrix`: translate · rotate · scale × flip.
pub fn item_matrix(item: &Item) -> Matrix {
    let (cos, sin) = (item.rotation.cos(), item.rotation.sin());
    let sx = item.scale * if item.flip_x { -1. } else { 1. };
    let sy = item.scale * if item.flip_y { -1. } else { 1. };
    [cos * sx, sin * sx, -sin * sy, cos * sy, item.x, item.y]
}

pub fn apply(m: &Matrix, p: Point) -> Point {
    point(m[0] * p.x + m[2] * p.y + m[4], m[1] * p.x + m[3] * p.y + m[5])
}

pub fn invert(m: &Matrix) -> Matrix {
    let mut det = m[0] * m[3] - m[1] * m[2];
    if det == 0. || det.is_nan() {
        det = 1e-12;
    }
    [m[3] / det, -m[1] / det, -m[2] / det, m[0] / det, (m[2] * m[5] - m[3] * m[4]) / det, (m[1] * m[4] - m[0] * m[5]) / det]
}

/// `corners`: world corners of an item's local box, clockwise from its local
/// top-left.
pub fn corners(item: &Item) -> [Point; 4] {
    let b = local_box(item);
    let m = item_matrix(item);
    [point(b.x, b.y), point(b.x + b.w, b.y), point(b.x + b.w, b.y + b.h), point(b.x, b.y + b.h)].map(|p| apply(&m, p))
}

/// The corners of an axis-aligned box, clockwise (`boxCorners`).
pub fn box_corners(b: &Rect) -> [Point; 4] {
    [point(b.x, b.y), point(b.x + b.w, b.y), point(b.x + b.w, b.y + b.h), point(b.x, b.y + b.h)]
}

fn points_box(points: &[Point]) -> Rect {
    let boxes: Vec<Rect> = points.iter().map(|p| rect(p.x, p.y, 0., 0.)).collect();
    union(&boxes).unwrap_or_default()
}

/// Members of a group, looked up through the board (`Lookup`).
pub trait Lookup {
    fn get(&self, id: &str) -> Option<Arc<Item>>;
    /// Direct members of a group (or the top level for `""`), in painting order.
    fn children(&self, id: &str) -> Vec<Arc<Item>>;
}

/// `worldBox`: axis-aligned world bounds. Rotated items count by their
/// rotated box; groups by their members plus padding.
pub fn world_box(item: &Item, board: &dyn Lookup) -> Rect {
    world_box_at(item, board, 0)
}

fn world_box_at(item: &Item, board: &dyn Lookup, depth: usize) -> Rect {
    if !item.is_group() {
        return points_box(&corners(item));
    }
    let members: Vec<Rect> =
        if depth > 32 { Vec::new() } else { board.children(&item.id).iter().map(|child| world_box_at(child, board, depth + 1)).collect() };
    expand(&union(&members).unwrap_or_default(), GROUP_PADDING)
}

/// `hitItem`: whether a world point touches the item; `tolerance` is in world units.
pub fn hit_item(item: &Item, p: Point, board: &dyn Lookup, tolerance: f64) -> bool {
    if item.is_group() {
        return in_box(p, &world_box(item, board));
    }
    let local = apply(&invert(&item_matrix(item)), p);
    let slack = tolerance / item.scale;
    if let Kind::Stroke(stroke) = &item.kind {
        let reach = stroke.size.stroke_width() * 0.9 + slack + 2.;
        let points = &stroke.points;
        if points.len() <= 3 {
            return (local.x - points[0]).hypot(local.y - points[1]) <= reach;
        }
        let mut i = 3;
        while i < points.len() {
            if segment_distance(local, points[i - 3], points[i - 2], points[i], points[i + 1]) <= reach {
                return true;
            }
            i += 3;
        }
        return false;
    }
    in_box(local, &expand(&local_box(item), slack))
}

/// `segmentDistance`.
pub fn segment_distance(p: Point, ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let (dx, dy) = (bx - ax, by - ay);
    let length = dx * dx + dy * dy;
    let t = if length != 0. { (((p.x - ax) * dx + (p.y - ay) * dy) / length).clamp(0., 1.) } else { 0. };
    (p.x - (ax + t * dx)).hypot(p.y - (ay + t * dy))
}

/// `polygonTouchesBox`: separating-axis test between a convex polygon and an
/// axis-aligned box.
pub fn polygon_touches_box(points: &[Point], b: &Rect) -> bool {
    let corners = box_corners(b);
    let mut axes = vec![point(1., 0.), point(0., 1.)];
    for i in 0..points.len() {
        let (a, c) = (points[i], points[(i + 1) % points.len()]);
        axes.push(point(a.y - c.y, c.x - a.x));
    }
    for axis in axes {
        let project = |p: &Point| p.x * axis.x + p.y * axis.y;
        let (a0, a1) = points.iter().map(project).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
        let (b0, b1) = corners.iter().map(project).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
        if a1 < b0 || b1 < a0 {
            return false;
        }
    }
    true
}

/// `itemTouchesBox`: the rubber band selects by intersection, not containment.
pub fn item_touches_box(item: &Item, b: &Rect, board: &dyn Lookup) -> bool {
    if item.is_group() {
        return overlaps(&world_box(item, board), b);
    }
    if let Kind::Stroke(stroke) = &item.kind {
        let m = item_matrix(item);
        let p = &stroke.points;
        if !overlaps(&world_box(item, board), b) {
            return false;
        }
        for i in (0..p.len()).step_by(3) {
            if in_box(apply(&m, point(p[i], p[i + 1])), b) {
                return true;
            }
        }
        let mut i = 3;
        while i < p.len() {
            if polygon_touches_box(&[apply(&m, point(p[i - 3], p[i - 2])), apply(&m, point(p[i], p[i + 1]))], b) {
                return true;
            }
            i += 3;
        }
        return false;
    }
    polygon_touches_box(&corners(item), b)
}

// ── Transforms on items ──────────────────────────────────────────────────

/// `moveItem`: groups hold no position.
pub fn move_item(item: &Item, dx: f64, dy: f64) -> Item {
    let mut next = item.clone();
    if !item.is_group() {
        next.x += dx;
        next.y += dy;
    }
    next
}

/// `rotateItem`: about `pivot`.
pub fn rotate_item(item: &Item, pivot: Point, angle: f64) -> Item {
    let (cos, sin) = (angle.cos(), angle.sin());
    let (dx, dy) = (item.x - pivot.x, item.y - pivot.y);
    let mut next = item.clone();
    next.x = pivot.x + dx * cos - dy * sin;
    next.y = pivot.y + dx * sin + dy * cos;
    next.rotation = normalize_angle(item.rotation + angle);
    next
}

/// `scaleItem`: about `pivot`, the scale kept within 1e-4…1e5.
pub fn scale_item(item: &Item, pivot: Point, factor: f64) -> Item {
    let mut next = item.clone();
    next.x = pivot.x + (item.x - pivot.x) * factor;
    next.y = pivot.y + (item.y - pivot.y) * factor;
    next.scale = (item.scale * factor).clamp(1e-4, 1e5);
    next
}

/// `flipItem`: mirror across the world axis through `pivot`; mirroring
/// negates the rotation and toggles the flip.
pub fn flip_item(item: &Item, pivot: Point, horizontal: bool) -> Item {
    let mut next = item.clone();
    next.rotation = normalize_angle(-item.rotation);
    if horizontal {
        next.x = 2. * pivot.x - item.x;
        next.flip_x = !item.flip_x;
    } else {
        next.y = 2. * pivot.y - item.y;
        next.flip_y = !item.flip_y;
    }
    next
}

/// `normalizeAngle`: into (-π, π], tiny values to 0.
pub fn normalize_angle(angle: f64) -> f64 {
    let turn = std::f64::consts::PI * 2.;
    // JavaScript's `%` keeps the dividend's sign, as Rust's does.
    let mut value = ((angle % turn) + turn) % turn;
    if value > std::f64::consts::PI {
        value -= turn;
    }
    if value.abs() < 1e-9 { 0. } else { value }
}

/// `snapAngle`: an absolute angle to the nearest multiple of `step`.
pub fn snap_angle(angle: f64, step: f64) -> f64 {
    crate::js::round(angle / step) * step
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::BoardStore;
    use crate::test_support::{group, image};
    use std::f64::consts::PI;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn rotated_boxes_and_group_padding() {
        let mut a = image("a", "a1", 0., 0., 100., 50.);
        a.rotation = PI / 2.;
        a.parent = Some("g".into());
        let store = BoardStore::with(vec![group("g", "a0"), a]);
        let b = world_box(&store.get("a").unwrap(), &store);
        assert!(close(b.w, 50.) && close(b.h, 100.));
        let g = world_box(&store.get("g").unwrap(), &store);
        assert!(close(g.x, -35.) && close(g.y, -60.) && close(g.w, 70.) && close(g.h, 120.));
    }

    #[test]
    fn hits_and_band_selects_by_shape() {
        let mut a = image("a", "a0", 0., 0., 100., 100.);
        a.rotation = PI / 4.;
        let store = BoardStore::with(vec![a]);
        let a = store.get("a").unwrap();
        assert!(hit_item(&a, point(0., 65.), &store, 0.));
        assert!(!hit_item(&a, point(60., 60.), &store, 0.));
        assert!(!item_touches_box(&a, &rect(60., 60., 10., 10.), &store));
        assert!(item_touches_box(&a, &rect(30., 30., 10., 10.), &store));
    }

    #[test]
    fn composes_rotate_scale_and_flip() {
        let a = image("a", "a0", 100., 0., 100., 50.);
        let turned = rotate_item(&a, point(0., 0.), PI / 2.);
        assert!(close(turned.x, 0.) && close(turned.y, 100.) && close(turned.rotation, PI / 2.));
        let scaled = scale_item(&a, point(0., 0.), 2.);
        assert_eq!((scaled.x, scaled.scale), (200., 2.));
        let mut tilted = a.clone();
        tilted.rotation = 0.3;
        let flipped = flip_item(&tilted, point(0., 0.), true);
        assert!(flipped.x == -100. && flipped.flip_x && close(flipped.rotation, -0.3));
        let back = flip_item(&flipped, point(0., 0.), true);
        assert!(!back.flip_x && close(back.rotation, 0.3));
        let (original, mirrored) = (corners(&tilted), corners(&flipped));
        for p in original {
            assert!(mirrored.iter().any(|o| (o.x + p.x).abs() < 1e-6 && (o.y - p.y).abs() < 1e-6));
        }
    }
}
