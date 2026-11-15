//! Points, boxes and the segment and polygon tests behind hit testing, ported
//! from the Drawing applet's `geometry.ts`. Formulas, operand order and edge
//! cases match the TypeScript so stored values (and hit results on boundaries)
//! agree with the Electron app; the `js_*` helpers carry JavaScript's `Math`
//! semantics where Rust's differ (rounding half up, NaN-propagating min/max,
//! V8's `hypot`).

use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// An axis-aligned box (the TypeScript `Box`). `w`/`h` are normally ≥ 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

impl Rect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> f64 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }
    /// TS `inBox`: edges count as inside.
    pub fn contains_point(&self, point: Point) -> bool {
        point.x >= self.x && point.x <= self.x + self.w && point.y >= self.y && point.y <= self.y + self.h
    }
}

/// `Math.round`: halves round toward +∞ (`-2.5` → `-2`), and `[-0.5, 0)` gives `-0`.
/// Rust's `f64::round` rounds halves away from zero, so it differs on negative halves.
pub fn js_round(x: f64) -> f64 {
    let r = x.floor();
    let rounded = if x - r >= 0.5 { r + 1.0 } else { r };
    if rounded == 0.0 && x < 0.0 { -0.0 } else { rounded }
}

/// `Math.min(a, b)`: NaN if either is NaN, and `-0` below `+0` (Rust's `min` drops NaN).
pub fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a < b || (a == b && a.is_sign_negative()) {
        a
    } else {
        b
    }
}

/// `Math.max(a, b)`: NaN if either is NaN, and `+0` above `-0`.
pub fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a > b || (a == b && a.is_sign_positive()) {
        a
    } else {
        b
    }
}

/// `Math.hypot(a, b)` as V8 computes it (normalize by the larger magnitude, then
/// sum squares), which can differ from libm's `hypot` in the last bit.
pub fn js_hypot(a: f64, b: f64) -> f64 {
    let (a, b) = (a.abs(), b.abs());
    if a == f64::INFINITY || b == f64::INFINITY {
        return f64::INFINITY;
    }
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    let max = if a > b { a } else { b };
    if max == 0.0 {
        return 0.0;
    }
    // V8 sums the squares with Kahan compensation, which stays exactly 0 for two terms.
    let (na, nb) = (a / max, b / max);
    (na * na + nb * nb).sqrt() * max
}

/// Rotates `point` by `angle` radians about `center`.
pub fn rotate_point(point: Point, angle: f64, center: Point) -> Point {
    let (cos, sin) = (angle.cos(), angle.sin());
    let (x, y) = (point.x - center.x, point.y - center.y);
    Point { x: center.x + x * cos - y * sin, y: center.y + x * sin + y * cos }
}

/// Grows a box by `by` on every side.
pub fn expand(rect: Rect, by: f64) -> Rect {
    Rect { x: rect.x - by, y: rect.y - by, w: rect.w + by * 2.0, h: rect.h + by * 2.0 }
}

/// The smallest box around all of them; `None` when there are none.
pub fn union<I: IntoIterator<Item = Rect>>(boxes: I) -> Option<Rect> {
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for r in boxes {
        min_x = js_min(min_x, r.x);
        min_y = js_min(min_y, r.y);
        max_x = js_max(max_x, r.x + r.w);
        max_y = js_max(max_y, r.y + r.h);
    }
    (min_x != f64::INFINITY).then_some(Rect { x: min_x, y: min_y, w: max_x - min_x, h: max_y - min_y })
}

/// True when the boxes touch or overlap (shared edges count).
pub fn overlaps(a: Rect, b: Rect) -> bool {
    a.x <= b.x + b.w && b.x <= a.x + a.w && a.y <= b.y + b.h && b.y <= a.y + a.h
}

/// True when `inner` lies entirely within `outer` (edges may coincide).
pub fn contains(outer: Rect, inner: Rect) -> bool {
    inner.x >= outer.x && inner.y >= outer.y && inner.x + inner.w <= outer.x + outer.w && inner.y + inner.h <= outer.y + outer.h
}

/// The box with `a` and `b` as opposite corners.
pub fn box_from_points(a: Point, b: Point) -> Rect {
    Rect { x: js_min(a.x, b.x), y: js_min(a.y, b.y), w: (a.x - b.x).abs(), h: (a.y - b.y).abs() }
}

pub fn center(rect: Rect) -> Point {
    Point { x: rect.x + rect.w / 2.0, y: rect.y + rect.h / 2.0 }
}

/// Bounds of flat `[x0, y0, x1, y1, …]` coordinates; a zero box at the origin when empty.
/// NaN coordinates are skipped (they fail every comparison), as in the TypeScript.
pub fn bounds_of(points: &[f64]) -> Rect {
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for &[x, y] in points.as_chunks::<2>().0 {
        if x < min_x {
            min_x = x;
        }
        if x > max_x {
            max_x = x;
        }
        if y < min_y {
            min_y = y;
        }
        if y > max_y {
            max_y = y;
        }
    }
    if min_x == f64::INFINITY { Rect::default() } else { Rect { x: min_x, y: min_y, w: max_x - min_x, h: max_y - min_y } }
}

/// Distance from `p` to the segment `a`–`b` (to `a` when the segment is a point).
pub fn segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length = dx * dx + dy * dy;
    let t = if length != 0.0 && !length.is_nan() { js_max(0.0, js_min(1.0, ((p.x - a.x) * dx + (p.y - a.y) * dy) / length)) } else { 0.0 };
    js_hypot(p.x - a.x - t * dx, p.y - a.y - t * dy)
}

/// True when segments `a`–`b` and `c`–`d` intersect (endpoints included).
/// Parallel and collinear segments never count, even when they overlap.
pub fn crosses(a: Point, b: Point, c: Point, d: Point) -> bool {
    let det = (b.x - a.x) * (d.y - c.y) - (b.y - a.y) * (d.x - c.x);
    if det == 0.0 || det.is_nan() {
        return false;
    }
    let t = ((c.x - a.x) * (d.y - c.y) - (c.y - a.y) * (d.x - c.x)) / det;
    let u = ((c.x - a.x) * (b.y - a.y) - (c.y - a.y) * (b.x - a.x)) / det;
    (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)
}

/// Shortest distance between segments `a`–`b` and `c`–`d` (0 when they cross).
pub fn segments_distance(a: Point, b: Point, c: Point, d: Point) -> f64 {
    if crosses(a, b, c, d) {
        return 0.0;
    }
    let m = js_min(segment_distance(a, c, d), segment_distance(b, c, d));
    js_min(m, js_min(segment_distance(c, a, b), segment_distance(d, a, b)))
}

/// Even-odd test of `point` against the closed polygon of flat `[x0, y0, …]` vertices.
/// A trailing odd coordinate is ignored.
pub fn point_in_polygon(points: &[f64], point: Point) -> bool {
    let n = points.len() / 2;
    let mut result = false;
    if n == 0 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi, xj, yj) = (points[i * 2], points[i * 2 + 1], points[j * 2], points[j * 2 + 1]);
        if (yi > point.y) != (yj > point.y) && point.x < (xj - xi) * (point.y - yi) / (yj - yi) + xi {
            result = !result;
        }
        j = i;
    }
    result
}

/// An angle wrapped into (-π, π].
pub fn normalize_angle(angle: f64) -> f64 {
    let turn = PI * 2.0;
    let value = ((angle % turn) + turn) % turn;
    if value > PI { value - turn } else { value }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    #[test]
    fn round_matches_math_round() {
        let cases = [
            (0.5, 1.0),
            (1.5, 2.0),
            (2.5, 3.0),
            (-0.5, -0.0),
            (-1.5, -1.0),
            (-2.5, -2.0),
            (-2.6, -3.0),
            (0.49999999999999994, 0.0),
            (4503599627370497.0, 4503599627370497.0),
            (-0.2, -0.0),
        ];
        for (x, expected) in cases {
            let r = js_round(x);
            assert_eq!(r, expected, "{x}");
            assert_eq!(r.is_sign_negative(), expected.is_sign_negative(), "sign of {x}");
        }
        assert!(js_round(f64::NAN).is_nan());
        assert_eq!(js_round(f64::INFINITY), f64::INFINITY);
    }

    #[test]
    fn min_max_propagate_nan() {
        assert!(js_min(1.0, f64::NAN).is_nan() && js_max(f64::NAN, 1.0).is_nan());
        assert!(js_min(0.0, -0.0).is_sign_negative() && js_max(-0.0, 0.0).is_sign_positive());
        assert_eq!(js_min(2.0, 3.0), 2.0);
        assert_eq!(js_max(2.0, 3.0), 3.0);
    }

    #[test]
    fn hypot_edge_cases() {
        assert_eq!(js_hypot(3.0, 4.0), 5.0);
        assert_eq!(js_hypot(0.0, 0.0), 0.0);
        assert_eq!(js_hypot(-3.0, 0.0), 3.0);
        assert_eq!(js_hypot(f64::NAN, f64::INFINITY), f64::INFINITY);
        assert!(js_hypot(f64::NAN, 1.0).is_nan());
        assert_eq!(js_hypot(1e300, 1e300), 1e300 * 2f64.sqrt());
    }

    #[test]
    fn rotation_and_angles() {
        let r = rotate_point(p(2.0, 1.0), PI / 2.0, p(1.0, 1.0));
        assert!((r.x - 1.0).abs() < 1e-12 && (r.y - 2.0).abs() < 1e-12);
        assert_eq!(normalize_angle(PI), PI);
        assert!((normalize_angle(-PI) - PI).abs() < 1e-12);
        assert!((normalize_angle(3.0 * PI / 2.0) + PI / 2.0).abs() < 1e-12);
        assert!((normalize_angle(-7.0) - (-7.0 + 2.0 * PI)).abs() < 1e-12);
        assert_eq!(normalize_angle(0.0), 0.0);
    }

    #[test]
    fn boxes() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let b = Rect::new(10.0, 10.0, 5.0, 5.0);
        assert!(overlaps(a, b), "touching edges overlap");
        assert!(!overlaps(a, Rect::new(10.1, 0.0, 1.0, 1.0)));
        assert!(contains(a, Rect::new(0.0, 0.0, 10.0, 10.0)) && !contains(a, b));
        assert!(a.contains_point(p(10.0, 0.0)) && !a.contains_point(p(10.0, 10.1)));
        assert_eq!(expand(a, 2.0), Rect::new(-2.0, -2.0, 14.0, 14.0));
        assert_eq!(union([a, b]), Some(Rect::new(0.0, 0.0, 15.0, 15.0)));
        assert_eq!(union(std::iter::empty()), None);
        assert_eq!(box_from_points(p(5.0, 1.0), p(2.0, 4.0)), Rect::new(2.0, 1.0, 3.0, 3.0));
        assert_eq!(center(a), p(5.0, 5.0));
        assert_eq!(bounds_of(&[]), Rect::default());
        assert_eq!(bounds_of(&[3.0, 4.0, -1.0, 9.0, 2.0, 2.0]), Rect::new(-1.0, 2.0, 4.0, 7.0));
        assert_eq!(bounds_of(&[f64::NAN, f64::NAN]), Rect::default());
    }

    #[test]
    fn segments() {
        assert_eq!(segment_distance(p(5.0, 3.0), p(0.0, 0.0), p(10.0, 0.0)), 3.0);
        assert_eq!(segment_distance(p(13.0, 4.0), p(0.0, 0.0), p(10.0, 0.0)), 5.0);
        assert_eq!(segment_distance(p(3.0, 4.0), p(0.0, 0.0), p(0.0, 0.0)), 5.0);
        assert!(crosses(p(0.0, 0.0), p(10.0, 10.0), p(0.0, 10.0), p(10.0, 0.0)));
        assert!(crosses(p(0.0, 0.0), p(10.0, 0.0), p(10.0, 0.0), p(10.0, 5.0)), "shared endpoint");
        assert!(!crosses(p(0.0, 0.0), p(10.0, 0.0), p(5.0, 0.0), p(15.0, 0.0)), "collinear overlap is parallel");
        assert!(!crosses(p(0.0, 0.0), p(1.0, 1.0), p(5.0, 0.0), p(6.0, -3.0)));
        assert_eq!(segments_distance(p(0.0, 0.0), p(10.0, 10.0), p(0.0, 10.0), p(10.0, 0.0)), 0.0);
        assert_eq!(segments_distance(p(0.0, 0.0), p(10.0, 0.0), p(0.0, 2.0), p(10.0, 2.0)), 2.0);
        assert_eq!(segments_distance(p(0.0, 0.0), p(1.0, 0.0), p(4.0, 4.0), p(4.0, 10.0)), 5.0);
    }

    #[test]
    fn polygons() {
        let square = [0.0, 0.0, 10.0, 0.0, 10.0, 10.0, 0.0, 10.0];
        assert!(point_in_polygon(&square, p(5.0, 5.0)));
        assert!(!point_in_polygon(&square, p(15.0, 5.0)));
        assert!(point_in_polygon(&square, p(0.0, 5.0)), "left edge is inside (ray crosses the right edge once)");
        assert!(!point_in_polygon(&square, p(10.0, 5.0)), "right edge is outside");
        assert!(!point_in_polygon(&[], p(0.0, 0.0)));
        // A bow tie: the two lobes are inside, the crossing's surroundings above/below aren't.
        let bow = [0.0, 0.0, 10.0, 10.0, 10.0, 0.0, 0.0, 10.0];
        assert!(point_in_polygon(&bow, p(2.0, 5.0)) && point_in_polygon(&bow, p(8.0, 5.0)) && !point_in_polygon(&bow, p(5.0, 1.0)));
    }
}
