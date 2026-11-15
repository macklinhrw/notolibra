//! Pressure-sensitive ink outlines: a port of perfect-freehand 1.2.3 (Steve
//! Ruiz), operation for operation, so strokes outline as the Electron app's do.
//! It turns input points into a polygon around a variable-width stroke; callers
//! build paths from the polygon (the Drawing applet smooths it with midpoint
//! quadratics).
//!
//! Floating-point results match the library's to the last bit except where
//! `sin`/`cos` differ between V8 and the platform's libm (an ulp or so, in
//! caps and corners). `hypot`, `min` and `max` follow JavaScript's definitions.
//!
//! perfect-freehand's license:
//!
//! MIT License
//!
//! Copyright (c) 2021 Stephen Ruiz Ltd
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! SOFTWARE.

use crate::geom::{js_hypot, js_max, js_min};
use std::f64::consts::PI;

type Vec2 = [f64; 2];

/// PI nudged so browsers don't mis-render exact half turns (the library's constant).
const FIXED_PI: f64 = PI + 0.0001;
const RATE_OF_PRESSURE_CHANGE: f64 = 0.275;
const START_CAP_SEGMENTS: f64 = 13.0;
const END_CAP_SEGMENTS: f64 = 29.0;
const CORNER_CAP_SEGMENTS: f64 = 13.0;
/// Points this close to the end are skipped as noise.
const END_NOISE_THRESHOLD: f64 = 3.0;
const MIN_STREAMLINE_T: f64 = 0.15;
const STREAMLINE_T_RANGE: f64 = 0.85;
const MIN_RADIUS: f64 = 0.01;
const DEFAULT_FIRST_PRESSURE: f64 = 0.25;
const DEFAULT_PRESSURE: f64 = 0.5;

/// How far a stroke end tapers: the library's `taper: false | true | number`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum TaperLength {
    /// `false`/absent: no taper.
    #[default]
    None,
    /// `true`: over the whole stroke (at least `size`).
    Full,
    /// A distance along the stroke, in input units.
    Distance(f64),
}

/// Options for one end of the stroke (`start` / `end`).
#[derive(Clone, Copy, Debug)]
pub struct Taper {
    /// Round cap (`true`) or flat; ignored when tapered.
    pub cap: bool,
    pub taper: TaperLength,
    /// Taper easing; `None` is the library's default for that end
    /// (`t * (2 - t)` at the start, `(t - 1)³ + 1` at the end).
    pub easing: Option<fn(f64) -> f64>,
}

impl Default for Taper {
    fn default() -> Self {
        Self { cap: true, taper: TaperLength::None, easing: None }
    }
}

/// The library's `StrokeOptions`, with its defaults. (Not `PartialEq`: the easings
/// are function pointers, which don't compare meaningfully.)
#[derive(Clone, Copy, Debug)]
pub struct StrokeOptions {
    /// Base diameter.
    pub size: f64,
    /// How much pressure narrows the stroke (negative widens; 0 is constant width).
    pub thinning: f64,
    /// How far apart outline points must be, as a fraction of `size`.
    pub smoothing: f64,
    /// How much input points are pulled toward the previous one (0–1).
    pub streamline: f64,
    /// Easing applied to pressure.
    pub easing: fn(f64) -> f64,
    /// Derive pressure from speed instead of reading it from the input.
    pub simulate_pressure: bool,
    pub start: Taper,
    pub end: Taper,
    /// The stroke is complete: keep its exact last point, and draw a lone point as a dot.
    pub last: bool,
}

fn identity(t: f64) -> f64 {
    t
}
fn ease_start(t: f64) -> f64 {
    t * (2.0 - t)
}
fn ease_end(t: f64) -> f64 {
    let t = t - 1.0;
    t * t * t + 1.0
}

impl Default for StrokeOptions {
    fn default() -> Self {
        Self {
            size: 16.0,
            thinning: 0.5,
            smoothing: 0.5,
            streamline: 0.5,
            easing: identity,
            simulate_pressure: true,
            start: Taper::default(),
            end: Taper::default(),
            last: false,
        }
    }
}

/// An input point after streamlining (`getStrokePoints`' output).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokePoint {
    pub point: Vec2,
    pub pressure: f64,
    /// Unit vector from this point back to the previous one.
    pub vector: Vec2,
    /// Distance from the previous point.
    pub distance: f64,
    /// Length of the stroke up to here.
    pub running_length: f64,
}

// ── Vector helpers (the library's vec.ts) ───────────────────────────────

fn add(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] + b[0], a[1] + b[1]]
}
fn sub(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] - b[0], a[1] - b[1]]
}
fn mul(a: Vec2, n: f64) -> Vec2 {
    [a[0] * n, a[1] * n]
}
fn per(a: Vec2) -> Vec2 {
    [a[1], -a[0]]
}
fn neg(a: Vec2) -> Vec2 {
    [-a[0], -a[1]]
}
fn dpr(a: Vec2, b: Vec2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn uni(a: Vec2) -> Vec2 {
    let len = js_hypot(a[0], a[1]);
    [a[0] / len, a[1] / len]
}
fn dist(a: Vec2, b: Vec2) -> f64 {
    js_hypot(a[1] - b[1], a[0] - b[0])
}
fn dist2(a: Vec2, b: Vec2) -> f64 {
    let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
    dx * dx + dy * dy
}
fn lrp(a: Vec2, b: Vec2, t: f64) -> Vec2 {
    add(a, mul(sub(b, a), t))
}
/// `lrpInto`, which rounds differently from `lrp` (`a + (b − a)·t` per component).
fn lrp_into(a: Vec2, b: Vec2, t: f64) -> Vec2 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    [a[0] + dx * t, a[1] + dy * t]
}
fn prj(a: Vec2, b: Vec2, c: f64) -> Vec2 {
    add(a, mul(b, c))
}
fn rot_around(a: Vec2, c: Vec2, r: f64) -> Vec2 {
    let (s, co) = (r.sin(), r.cos());
    let (px, py) = (a[0] - c[0], a[1] - c[1]);
    [px * co - py * s + c[0], px * s + py * co + c[1]]
}

/// JavaScript truthiness of a number.
fn truthy(x: f64) -> bool {
    x != 0.0 && !x.is_nan()
}

/// Pressures below 0 (or NaN) count as missing, as the library's `isValidPressure` says.
fn valid_pressure(p: f64) -> bool {
    p >= 0.0
}

fn stroke_radius(size: f64, thinning: f64, pressure: f64, easing: fn(f64) -> f64) -> f64 {
    size * easing(0.5 - thinning * (0.5 - pressure))
}

fn simulate_pressure(previous: f64, distance: f64, size: f64) -> f64 {
    let sp = js_min(1.0, distance / size);
    let rp = js_min(1.0, 1.0 - sp);
    js_min(1.0, previous + (rp - previous) * (sp * RATE_OF_PRESSURE_CHANGE))
}

/// The outline polygon around `points` (`[x, y, pressure]`; a negative or NaN
/// pressure means none). Empty for no points or a non-positive size.
pub fn get_stroke(points: &[[f64; 3]], options: &StrokeOptions) -> Vec<[f64; 2]> {
    get_stroke_outline_points(&get_stroke_points(points, options), options)
}

/// Streamlines input points and measures them. Uses `streamline`, `size` and `last`.
pub fn get_stroke_points(points: &[[f64; 3]], options: &StrokeOptions) -> Vec<StrokePoint> {
    if points.is_empty() {
        return Vec::new();
    }
    let t = MIN_STREAMLINE_T + (1.0 - options.streamline) * STREAMLINE_T_RANGE;
    let mut pts: Vec<[f64; 3]> = points.to_vec();
    // Two points get three more between them so tapers don't turn into dashes;
    // the library's interpolated points carry no pressure.
    if pts.len() == 2 {
        let (first, last) = (pts[0], pts[1]);
        pts.truncate(1);
        for i in 1..5 {
            let p = lrp([first[0], first[1]], [last[0], last[1]], i as f64 / 4.0);
            pts.push([p[0], p[1], f64::NAN]);
        }
    }
    // One point gets a second, one unit away.
    if pts.len() == 1 {
        let p = pts[0];
        pts.push([p[0] + 1.0, p[1] + 1.0, p[2]]);
    }
    let mut out = vec![StrokePoint {
        point: [pts[0][0], pts[0][1]],
        pressure: if valid_pressure(pts[0][2]) { pts[0][2] } else { DEFAULT_FIRST_PRESSURE },
        vector: [1.0, 1.0],
        distance: 0.0,
        running_length: 0.0,
    }];
    let mut reached_minimum_length = false;
    let mut running_length = 0.0;
    let mut prev = out[0];
    let max = pts.len() - 1;
    for (i, input) in pts.iter().enumerate().skip(1) {
        let point = if options.last && i == max { [input[0], input[1]] } else { lrp(prev.point, [input[0], input[1]], t) };
        if prev.point[0] == point[0] && prev.point[1] == point[1] {
            continue;
        }
        let distance = dist(point, prev.point);
        running_length += distance;
        // Near the start, wait until the stroke is `size` long, to skip noise.
        if i < max && !reached_minimum_length {
            if running_length < options.size {
                continue;
            }
            reached_minimum_length = true;
        }
        prev = StrokePoint {
            point,
            pressure: if valid_pressure(input[2]) { input[2] } else { DEFAULT_PRESSURE },
            vector: uni(sub(prev.point, point)),
            distance,
            running_length,
        };
        out.push(prev);
    }
    out[0].vector = out.get(1).map_or([0.0, 0.0], |p| p.vector);
    out
}

fn taper_distance(taper: TaperLength, size: f64, total_length: f64) -> f64 {
    match taper {
        TaperLength::None => 0.0,
        TaperLength::Full => js_max(size, total_length),
        TaperLength::Distance(d) => d,
    }
}

/// Fractions `step, 2·step, …` accumulated as the library's loops do, while `keep` holds.
fn steps(step: f64, from: f64, keep: impl Fn(f64) -> bool) -> impl Iterator<Item = f64> {
    std::iter::successors(Some(from), move |t| Some(t + step)).take_while(move |t| keep(*t))
}

fn dot(center: Vec2, radius: f64) -> Vec<Vec2> {
    let offset_point = add(center, [1.0, 1.0]);
    let start = prj(center, uni(per(sub(center, offset_point))), -radius);
    let step = 1.0 / START_CAP_SEGMENTS;
    steps(step, step, |t| t <= 1.0).map(|t| rot_around(start, center, FIXED_PI * 2.0 * t)).collect()
}

fn round_start_cap(center: Vec2, right: Vec2, segments: f64) -> Vec<Vec2> {
    let step = 1.0 / segments;
    steps(step, step, |t| t <= 1.0).map(|t| rot_around(right, center, FIXED_PI * t)).collect()
}

fn flat_start_cap(center: Vec2, left: Vec2, right: Vec2) -> Vec<Vec2> {
    let corners = sub(left, right);
    let (a, b) = (mul(corners, 0.5), mul(corners, 0.51));
    vec![sub(center, a), sub(center, b), add(center, b), add(center, a)]
}

/// 1.5 turns, so sharp turns at the very end still close.
fn round_end_cap(center: Vec2, direction: Vec2, radius: f64, segments: f64) -> Vec<Vec2> {
    let start = prj(center, direction, radius);
    let step = 1.0 / segments;
    steps(step, step, |t| t < 1.0).map(|t| rot_around(start, center, FIXED_PI * 3.0 * t)).collect()
}

fn flat_end_cap(center: Vec2, direction: Vec2, radius: f64) -> Vec<Vec2> {
    vec![
        add(center, mul(direction, radius)),
        add(center, mul(direction, radius * 0.99)),
        sub(center, mul(direction, radius * 0.99)),
        sub(center, mul(direction, radius)),
    ]
}

/// The outline polygon around streamlined points: the left side, the end cap,
/// the right side backward, then the start cap.
pub fn get_stroke_outline_points(points: &[StrokePoint], options: &StrokeOptions) -> Vec<[f64; 2]> {
    let StrokeOptions { size, smoothing, thinning, simulate_pressure: simulate, easing, start, end, last: complete, .. } = *options;
    let ease_taper_start = start.easing.unwrap_or(ease_start);
    let ease_taper_end = end.easing.unwrap_or(ease_end);
    // `points.length === 0 || size <= 0`
    if points.is_empty() || size <= 0.0 {
        return Vec::new();
    }
    let last_index = points.len() - 1;
    let total_length = points[last_index].running_length;
    let taper_start = taper_distance(start.taper, size, total_length);
    let taper_end = taper_distance(end.taper, size, total_length);
    let min_distance = (size * smoothing) * (size * smoothing);
    let mut left: Vec<Vec2> = Vec::new();
    let mut right: Vec<Vec2> = Vec::new();

    // Average the first few pressures: strokes start slow, so their raw start is fat.
    let mut prev_pressure = points.iter().take(10).fold(points[0].pressure, |acc, p| {
        let pressure = if simulate { simulate_pressure(acc, p.distance, size) } else { p.pressure };
        (acc + pressure) / 2.0
    });
    let mut radius = stroke_radius(size, thinning, points[last_index].pressure, easing);
    let mut first_radius: Option<f64> = None;
    let mut prev_vector = points[0].vector;
    let mut prev_left = points[0].point;
    let mut prev_right = prev_left;
    let mut temp_left;
    let mut temp_right;
    let mut prev_sharp = false;

    for (i, sp) in points.iter().enumerate() {
        let StrokePoint { point, vector, distance, running_length, mut pressure } = *sp;
        let is_last = i == last_index;
        if !is_last && total_length - running_length < END_NOISE_THRESHOLD {
            continue;
        }
        if truthy(thinning) {
            if simulate {
                pressure = simulate_pressure(prev_pressure, distance, size);
            }
            radius = stroke_radius(size, thinning, pressure, easing);
        } else {
            radius = size / 2.0;
        }
        first_radius.get_or_insert(radius);

        let taper_start_strength = if running_length < taper_start { ease_taper_start(running_length / taper_start) } else { 1.0 };
        let taper_end_strength =
            if total_length - running_length < taper_end { ease_taper_end((total_length - running_length) / taper_end) } else { 1.0 };
        radius = js_max(MIN_RADIUS, radius * js_min(taper_start_strength, taper_end_strength));

        // A turn sharper than a right angle gets a round cap of its own.
        let next_vector = if is_last { vector } else { points[i + 1].vector };
        let next_dpr = if is_last { 1.0 } else { dpr(vector, next_vector) };
        let prev_dpr = dpr(vector, prev_vector);
        let point_sharp = prev_dpr < 0.0 && !prev_sharp;
        let next_sharp = next_dpr < 0.0;
        if point_sharp || next_sharp {
            let offset = mul(per(prev_vector), radius);
            temp_left = prev_left;
            temp_right = prev_right;
            for t in steps(1.0 / CORNER_CAP_SEGMENTS, 0.0, |t| t <= 1.0) {
                temp_left = rot_around(sub(point, offset), point, FIXED_PI * t);
                left.push(temp_left);
                temp_right = rot_around(add(point, offset), point, FIXED_PI * -t);
                right.push(temp_right);
            }
            prev_left = temp_left;
            prev_right = temp_right;
            if next_sharp {
                prev_sharp = true;
            }
            continue;
        }
        prev_sharp = false;

        if is_last {
            let offset = mul(per(vector), radius);
            left.push(sub(point, offset));
            right.push(add(point, offset));
            continue;
        }

        let offset = mul(per(lrp_into(next_vector, vector, next_dpr)), radius);
        temp_left = sub(point, offset);
        if i <= 1 || dist2(prev_left, temp_left) > min_distance {
            left.push(temp_left);
            prev_left = temp_left;
        }
        temp_right = add(point, offset);
        if i <= 1 || dist2(prev_right, temp_right) > min_distance {
            right.push(temp_right);
            prev_right = temp_right;
        }
        prev_pressure = pressure;
        prev_vector = vector;
    }

    let first_point = points[0].point;
    let last_point = if points.len() > 1 { points[last_index].point } else { add(points[0].point, [1.0, 1.0]) };
    let mut start_cap = Vec::new();
    let mut end_cap = Vec::new();
    let (tapers_start, tapers_end) = (truthy(taper_start), truthy(taper_end));
    if points.len() == 1 {
        // A lone point is a dot, unless an unfinished stroke tapers.
        if !(tapers_start || tapers_end) || complete {
            let r = first_radius.filter(|r| truthy(*r)).unwrap_or(radius);
            return dot(first_point, r);
        }
    } else {
        // (The library also tests `taperEnd && length === 1` here, which can't hold.)
        if !tapers_start {
            start_cap = if start.cap {
                round_start_cap(first_point, right[0], START_CAP_SEGMENTS)
            } else {
                flat_start_cap(first_point, left[0], right[0])
            };
        }
        let direction = per(neg(points[last_index].vector));
        end_cap = if tapers_end {
            vec![last_point]
        } else if end.cap {
            round_end_cap(last_point, direction, radius, END_CAP_SEGMENTS)
        } else {
            flat_end_cap(last_point, direction, radius)
        };
    }
    right.reverse();
    left.extend(end_cap);
    left.extend(right);
    left.extend(start_cap);
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_zero_size() {
        assert!(get_stroke(&[], &StrokeOptions::default()).is_empty());
        assert!(get_stroke(&[[0.0, 0.0, 0.5], [10.0, 0.0, 0.5]], &StrokeOptions { size: 0.0, ..Default::default() }).is_empty());
    }

    #[test]
    fn a_lone_point_is_a_dot() {
        // Repeated points collapse to one stroke point, outlined as a dot of radius size / 2.
        let same = [[100.0, 100.0, 0.5]; 3];
        assert_eq!(get_stroke_points(&same, &StrokeOptions::default()).len(), 1);
        let dot = get_stroke(&same, &StrokeOptions::default());
        assert!((12..=13).contains(&dot.len()));
        for p in &dot {
            let r = js_hypot(p[0] - 100.0, p[1] - 100.0);
            assert!((r - 8.0).abs() < 1e-9, "radius {r}");
        }
        // An unfinished tapered point is just its two sides.
        let tapered = StrokeOptions { start: Taper { taper: TaperLength::Distance(10.0), ..Default::default() }, ..Default::default() };
        assert_eq!(get_stroke(&same, &tapered).len(), 2);
        assert_eq!(get_stroke(&same, &StrokeOptions { last: true, ..tapered }).len(), dot.len());
    }

    #[test]
    fn stroke_points_streamline() {
        let points = get_stroke_points(&[[0.0, 0.0, 0.5], [40.0, 0.0, -1.0]], &StrokeOptions { size: 4.0, ..Default::default() });
        // Two points become five; the interpolated ones get the default pressure.
        assert!(points.len() > 1 && points.iter().skip(1).all(|p| p.pressure == 0.5));
        assert_eq!(points[0].vector, points[1].vector);
        assert!(points.windows(2).all(|w| w[1].running_length > w[0].running_length));
    }
}
