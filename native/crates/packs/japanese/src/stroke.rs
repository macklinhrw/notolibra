//! The `stroke` review's logic without UI (docs/learn-language-courses.md →
//! Review kinds and packs): a drawn stroke matched against the character's
//! next stroke, the quiz that grades a whole character, and the geometry the
//! canvas and the stroke-order animation draw.
//!
//! Matching follows Hanzi Writer's quiz (its behaviour, not its code), with
//! remlang's `stroke-canvas` checks (distance, start and end, direction):
//! a drawn stroke must lie near the expected stroke's median, start and end
//! near its ends, run its way, have its shape (the Fréchet distance between
//! the two curves, each centred and scaled, within a few small rotations)
//! and roughly its length. A stroke that fits a later stroke better is an
//! order mistake; one that fits only when reversed is drawn backwards. Two
//! misses on a stroke show it as a hint.
//!
//! Coordinates are animCJK's 1024 × 1024 box ([`STROKE_BOX`]), y down.

use crate::model::{STROKE_BOX, Stroke};

/// A point in the stroke box.
pub type Point = [f32; 2];

/// Misses on one stroke before it is shown as a hint (Hanzi Writer's
/// `showHintAfterMisses`).
pub const HINT_AFTER: u32 = 2;

/// Points a curve is resampled to for its shape and distances.
const SAMPLES: usize = 32;

/// Shorter than this (box units) is a tap, not a stroke.
pub const MIN_STROKE: f32 = 12.;

// Geometry ------------------------------------------------------------------

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn dist(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn lerp(a: Point, b: Point, t: f32) -> Point {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// A polyline's length.
pub fn length(points: &[Point]) -> f32 {
    points.windows(2).map(|w| dist(w[0], w[1])).sum()
}

/// `n` points evenly spaced along a polyline (its ends included).
pub fn resample(points: &[Point], n: usize) -> Vec<Point> {
    let Some(&first) = points.first() else {
        return Vec::new();
    };
    let total = length(points);
    if total <= f32::EPSILON || n < 2 {
        return vec![first; n.max(1)];
    }
    let step = total / (n - 1) as f32;
    let mut out = Vec::with_capacity(n);
    out.push(first);
    let (mut seg, mut walked) = (0, 0.);
    for i in 1..n - 1 {
        let target = step * i as f32;
        while seg + 1 < points.len() - 1 && walked + dist(points[seg], points[seg + 1]) < target {
            walked += dist(points[seg], points[seg + 1]);
            seg += 1;
        }
        let len = dist(points[seg], points[seg + 1]);
        let t = if len > 0. {
            ((target - walked) / len).clamp(0., 1.)
        } else {
            0.
        };
        out.push(lerp(points[seg], points[seg + 1], t));
    }
    out.push(*points.last().expect("points"));
    out
}

/// The nearest point of a polyline to `p`: its distance, and how far along
/// the polyline it is (box units from its start).
pub fn nearest(p: Point, line: &[Point]) -> (f32, f32) {
    if line.len() == 1 {
        return (dist(p, line[0]), 0.);
    }
    let (mut best, mut at, mut walked) = (f32::INFINITY, 0., 0.);
    for w in line.windows(2) {
        let d = sub(w[1], w[0]);
        let len2 = d[0] * d[0] + d[1] * d[1];
        let t = if len2 > 0. {
            (((p[0] - w[0][0]) * d[0] + (p[1] - w[0][1]) * d[1]) / len2).clamp(0., 1.)
        } else {
            0.
        };
        let q = lerp(w[0], w[1], t);
        let e = dist(p, q);
        let len = len2.sqrt();
        if e < best {
            best = e;
            at = walked + t * len;
        }
        walked += len;
    }
    (best, at)
}

/// The discrete Fréchet distance between two curves.
fn frechet(a: &[Point], b: &[Point]) -> f32 {
    let (n, m) = (a.len(), b.len());
    if n == 0 || m == 0 {
        return f32::INFINITY;
    }
    let mut row = vec![0f32; m];
    let mut prev = vec![0f32; m];
    for (i, pa) in a.iter().enumerate() {
        for (j, pb) in b.iter().enumerate() {
            let d = dist(*pa, *pb);
            row[j] = match (i, j) {
                (0, 0) => d,
                (0, _) => row[j - 1].max(d),
                (_, 0) => prev[0].max(d),
                _ => prev[j].min(prev[j - 1]).min(row[j - 1]).max(d),
            };
        }
        std::mem::swap(&mut row, &mut prev);
    }
    prev[m - 1]
}

/// A curve resampled, centred on its mean and scaled to unit RMS radius, so
/// only its shape is left; and that radius.
fn normalized(points: &[Point]) -> (Vec<Point>, f32) {
    let mut c = resample(points, SAMPLES);
    let n = c.len() as f32;
    let mean = c
        .iter()
        .fold([0., 0.], |m, p| [m[0] + p[0] / n, m[1] + p[1] / n]);
    let rms = (c
        .iter()
        .map(|p| {
            let d = sub(*p, mean);
            d[0] * d[0] + d[1] * d[1]
        })
        .sum::<f32>()
        / n)
        .sqrt();
    let scale = if rms > f32::EPSILON { 1. / rms } else { 0. };
    for p in &mut c {
        let d = sub(*p, mean);
        *p = [d[0] * scale, d[1] * scale];
    }
    (c, rms)
}

fn rotated(points: &[Point], angle: f32) -> Vec<Point> {
    let (s, c) = angle.sin_cos();
    points
        .iter()
        .map(|p| [p[0] * c - p[1] * s, p[0] * s + p[1] * c])
        .collect()
}

const ROTATIONS: [f32; 5] = [
    std::f32::consts::PI / 16.,
    std::f32::consts::PI / 32.,
    0.,
    -std::f32::consts::PI / 32.,
    -std::f32::consts::PI / 16.,
];

// Outlines (SVG path `d`) ---------------------------------------------------

/// An outline that couldn't be read.
#[derive(Clone, Debug, PartialEq)]
pub struct PathError {
    /// Byte offset in the path.
    pub at: usize,
    pub message: String,
}

impl std::fmt::Display for PathError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} at byte {} (SVG path data with M, L, H, V, Q, C and Z, absolute or relative, is supported)",
            self.message, self.at
        )
    }
}

/// Segments a curve is flattened into.
const CURVE_STEPS: usize = 10;

/// An SVG path's `d` as closed polygons (its subpaths), curves flattened.
/// Reads M, L, H, V, Q, C and Z, absolute and relative: what animCJK writes.
pub fn parse_outline(d: &str) -> Result<Vec<Vec<Point>>, PathError> {
    let bytes = d.as_bytes();
    let mut i = 0;
    let skip = |i: &mut usize| {
        while *i < bytes.len() && (bytes[*i].is_ascii_whitespace() || bytes[*i] == b',') {
            *i += 1;
        }
    };
    let number = |i: &mut usize| -> Result<f32, PathError> {
        skip(i);
        let start = *i;
        if *i < bytes.len() && matches!(bytes[*i], b'-' | b'+') {
            *i += 1;
        }
        let mut dot = false;
        while *i < bytes.len() && (bytes[*i].is_ascii_digit() || (bytes[*i] == b'.' && !dot)) {
            dot |= bytes[*i] == b'.';
            *i += 1;
        }
        if *i < bytes.len() && matches!(bytes[*i], b'e' | b'E') {
            *i += 1;
            if *i < bytes.len() && matches!(bytes[*i], b'-' | b'+') {
                *i += 1;
            }
            while *i < bytes.len() && bytes[*i].is_ascii_digit() {
                *i += 1;
            }
        }
        d[start..*i].parse::<f32>().map_err(|_| PathError {
            at: start,
            message: "expected a number".into(),
        })
    };
    let mut polygons = Vec::new();
    let mut current: Vec<Point> = Vec::new();
    let (mut pos, mut start) = ([0f32, 0.], [0f32, 0.]);
    let mut command: Option<u8> = None;
    let finish = |current: &mut Vec<Point>, polygons: &mut Vec<Vec<Point>>| {
        if current.len() >= 3 {
            polygons.push(std::mem::take(current));
        } else {
            current.clear();
        }
    };
    loop {
        skip(&mut i);
        if i >= bytes.len() {
            break;
        }
        let c = bytes[i];
        if c.is_ascii_alphabetic() {
            i += 1;
            if matches!(c, b'Z' | b'z') {
                finish(&mut current, &mut polygons);
                pos = start;
                command = None;
                continue;
            }
            if !b"MmLlHhVvQqCc".contains(&c) {
                return Err(PathError {
                    at: i - 1,
                    message: format!("the command {} isn't supported", c as char),
                });
            }
            command = Some(c);
        }
        let Some(cmd) = command else {
            return Err(PathError {
                at: i,
                message: "expected a command".into(),
            });
        };
        let rel = cmd.is_ascii_lowercase();
        let base = if rel { pos } else { [0., 0.] };
        let point = |i: &mut usize| -> Result<Point, PathError> {
            Ok([base[0] + number(i)?, base[1] + number(i)?])
        };
        match cmd.to_ascii_uppercase() {
            b'M' => {
                let p = point(&mut i)?;
                finish(&mut current, &mut polygons);
                current.push(p);
                (pos, start) = (p, p);
                // Pairs after a moveto are linetos.
                command = Some(if rel { b'l' } else { b'L' });
            }
            b'L' => {
                pos = point(&mut i)?;
                current.push(pos);
            }
            b'H' => {
                pos = [number(&mut i)? + if rel { pos[0] } else { 0. }, pos[1]];
                current.push(pos);
            }
            b'V' => {
                pos = [pos[0], number(&mut i)? + if rel { pos[1] } else { 0. }];
                current.push(pos);
            }
            b'Q' => {
                let (c1, to) = (point(&mut i)?, point(&mut i)?);
                for s in 1..=CURVE_STEPS {
                    let t = s as f32 / CURVE_STEPS as f32;
                    let u = 1. - t;
                    current.push([
                        u * u * pos[0] + 2. * u * t * c1[0] + t * t * to[0],
                        u * u * pos[1] + 2. * u * t * c1[1] + t * t * to[1],
                    ]);
                }
                pos = to;
            }
            _ => {
                let (c1, c2, to) = (point(&mut i)?, point(&mut i)?, point(&mut i)?);
                for s in 1..=CURVE_STEPS {
                    let t = s as f32 / CURVE_STEPS as f32;
                    let u = 1. - t;
                    let (a, b, c, e) = (u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t);
                    current.push([
                        a * pos[0] + b * c1[0] + c * c2[0] + e * to[0],
                        a * pos[1] + b * c1[1] + c * c2[1] + e * to[1],
                    ]);
                }
                pos = to;
            }
        }
    }
    finish(&mut current, &mut polygons);
    Ok(polygons)
}

// The character's strokes as drawn ------------------------------------------

/// One stroke ready to draw and match: its outline as polygons, its median,
/// and for each outline vertex how far along the median it lies (the
/// reveal's clip).
#[derive(Clone, Debug)]
pub struct StrokeShape {
    pub outline: Vec<Vec<Point>>,
    pub median: Vec<Point>,
    pub length: f32,
    along: Vec<Vec<f32>>,
    /// The median resampled, centred and scaled (its shape), and its RMS
    /// radius before scaling.
    shape: Vec<Point>,
    radius: f32,
}

impl StrokeShape {
    pub fn new(stroke: &Stroke) -> StrokeShape {
        let median: Vec<Point> = stroke
            .median
            .iter()
            .map(|p| [p[0] as f32, p[1] as f32])
            .collect();
        let outline: Vec<Vec<Point>> = stroke
            .outline
            .iter()
            .filter_map(|d| parse_outline(d).ok())
            .flatten()
            .collect();
        let along = outline
            .iter()
            .map(|poly| poly.iter().map(|p| nearest(*p, &median).1).collect())
            .collect();
        let (shape, radius) = normalized(&median);
        StrokeShape {
            length: length(&median),
            shape,
            radius,
            outline,
            median,
            along,
        }
    }

    /// The outline revealed along the median up to `fraction` (0 to 1), as
    /// animCJK and Hanzi Writer reveal a stroke as it is written: each
    /// polygon clipped to the part whose nearest median point is no further
    /// along than that.
    pub fn reveal(&self, fraction: f32) -> Vec<Vec<Point>> {
        if fraction >= 1. {
            return self.outline.clone();
        }
        if fraction <= 0. {
            return Vec::new();
        }
        let limit = fraction.max(0.) * self.length;
        let mut out = Vec::new();
        for (poly, along) in self.outline.iter().zip(&self.along) {
            let mut clipped = Vec::with_capacity(poly.len() + 4);
            for k in 0..poly.len() {
                let (a, b) = (poly[k], poly[(k + 1) % poly.len()]);
                let (ta, tb) = (along[k], along[(k + 1) % poly.len()]);
                if ta <= limit {
                    clipped.push(a);
                }
                if (ta <= limit) != (tb <= limit) {
                    clipped.push(lerp(a, b, (limit - ta) / (tb - ta)));
                }
            }
            if clipped.len() >= 3 {
                out.push(clipped);
            }
        }
        out
    }

    /// The point `fraction` of the way along the median (the brush's tip in
    /// an animation).
    pub fn point_at(&self, fraction: f32) -> Point {
        let target = fraction.clamp(0., 1.) * self.length;
        let mut walked = 0.;
        for w in self.median.windows(2) {
            let len = dist(w[0], w[1]);
            if walked + len >= target && len > 0. {
                return lerp(w[0], w[1], (target - walked) / len);
            }
            walked += len;
        }
        self.median.last().copied().unwrap_or([0., 0.])
    }

    /// Where the stroke's number goes: just before its start, against the
    /// way it is written, kept inside the box.
    pub fn number_at(&self) -> Point {
        let Some(&first) = self.median.first() else {
            return [0., 0.];
        };
        let ahead = self.point_at(0.15);
        let d = sub(first, ahead);
        let len = d[0].hypot(d[1]).max(1.);
        let edge = STROKE_BOX as f32;
        [
            (first[0] + d[0] / len * 44.).clamp(36., edge - 36.),
            (first[1] + d[1] / len * 44.).clamp(36., edge - 36.),
        ]
    }
}

/// A character's strokes, in writing order.
#[derive(Clone, Debug, Default)]
pub struct Glyph {
    pub strokes: Vec<StrokeShape>,
}

impl Glyph {
    pub fn new(strokes: &[Stroke]) -> Glyph {
        Glyph {
            strokes: strokes.iter().map(StrokeShape::new).collect(),
        }
    }

    pub fn len(&self) -> usize {
        self.strokes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.strokes.is_empty()
    }

    /// Where each stroke's number goes and how big, as a fraction of
    /// `apart` (a label's width at the size it is drawn, in box units):
    /// numbers don't overlap, and each sits on its own stroke rather than
    /// another's. Each tries [`StrokeShape::number_at`] first, then places
    /// along the first half of its stroke and either side of it, and takes
    /// the free one nearest the first that is nearer its own stroke's line
    /// than any other's. Where a crowded character leaves none, the number
    /// shrinks (to 0.8, then 0.65) before it settles for the least
    /// ambiguous free place (remlang's stroke canvas does both).
    pub fn numbers(&self, apart: f32) -> Vec<(Point, f32)> {
        const SIZES: [f32; 3] = [1., 0.8, 0.65];
        let edge = STROKE_BOX as f32;
        let mut placed: Vec<(Point, f32)> = Vec::with_capacity(self.strokes.len());
        for (i, s) in self.strokes.iter().enumerate() {
            let own = |p: Point| nearest(p, &s.median).0;
            let other = |p: Point| self.strokes.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, t)| nearest(p, &t.median).0).fold(f32::INFINITY, f32::min);
            let mut fallback: Option<(f32, Point, f32)> = None;
            let mut chosen = None;
            for size in SIZES {
                let a = apart * size;
                let margin = (a / 2.).min(edge / 4.);
                let inside = |p: Point| [p[0].clamp(margin, edge - margin), p[1].clamp(margin, edge - margin)];
                let preferred = inside(s.number_at());
                let mut candidates = vec![preferred];
                for f in [0., 0.08, 0.16, 0.25, 0.35, 0.5] {
                    let base = s.point_at(f);
                    let d = sub(s.point_at(f + 0.05), s.point_at((f - 0.05).max(0.)));
                    let len = d[0].hypot(d[1]).max(f32::EPSILON);
                    let normal = [-d[1] / len, d[0] / len];
                    for off in [0., 0.55, -0.55, 1., -1.] {
                        candidates.push(inside([base[0] + normal[0] * off * a, base[1] + normal[1] * off * a]));
                    }
                }
                let free = |p: Point| placed.iter().all(|(q, qs)| dist(p, *q) >= apart * (size + qs) / 2.);
                let ambiguity = |p: Point| (own(p) - other(p)).max(0.);
                let cost = |p: Point| dist(p, preferred) + 3. * ambiguity(p);
                let best = candidates.iter().copied().filter(|p| free(*p)).min_by(|x, y| cost(*x).total_cmp(&cost(*y)));
                if let Some(p) = best {
                    if ambiguity(p) == 0. {
                        chosen = Some((p, size));
                        break;
                    }
                    if fallback.is_none_or(|(c, ..)| cost(p) < c) {
                        fallback = Some((cost(p), p, size));
                    }
                }
            }
            let at = chosen.or(fallback.map(|(_, p, size)| (p, size))).unwrap_or_else(|| {
                // Nowhere free at any size: the smallest, where the stroke starts.
                (s.number_at(), SIZES[SIZES.len() - 1])
            });
            placed.push(at);
        }
        placed
    }
}

// Matching ------------------------------------------------------------------

/// How far a drawn stroke may be from the one expected, in box units unless
/// said otherwise. Hanzi Writer's defaults, adapted to distances measured to
/// the median's segments in a fixed box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerance {
    /// The drawn stroke's mean distance from the median.
    pub near: f32,
    /// Its start from the median's start, its end from the median's end.
    pub ends: f32,
    /// The Fréchet distance between the two shapes (unit RMS radius).
    pub shape: f32,
    /// The same in box units, at least: a short stroke (a dot, a tick)
    /// scaled up turns a hand's wobble into a different shape.
    pub shape_floor: f32,
    /// Drawn length over the median's (each plus 25), at least and at most.
    pub min_length: f32,
    pub max_length: f32,
    /// Multiplies every threshold (bigger is more lenient).
    pub leniency: f32,
}

impl Default for Tolerance {
    fn default() -> Tolerance {
        Tolerance {
            near: 120.,
            ends: 220.,
            shape: 0.45,
            shape_floor: 40.,
            min_length: 0.4,
            max_length: 3.,
            leniency: 1.,
        }
    }
}

/// What was wrong with a drawn stroke.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Miss {
    /// Not where the stroke goes.
    Position,
    /// Started or ended away from the stroke's ends.
    Ends,
    /// The stroke, drawn the other way.
    Backwards,
    /// A later stroke (its index) drawn before this one.
    Order { drawn: usize },
    /// The wrong shape (its course or turns).
    Shape,
    /// Much too short or too long.
    Length,
}

impl Miss {
    /// A short line for the canvas.
    pub fn label(&self) -> String {
        match self {
            Miss::Position => "Not where that stroke goes".into(),
            Miss::Ends => "Starts or ends in the wrong place".into(),
            Miss::Backwards => "Right stroke, drawn the wrong way".into(),
            Miss::Order { drawn } => format!("That's stroke {}: wrong order", drawn + 1),
            Miss::Shape => "Not that stroke's shape".into(),
            Miss::Length => "Too short or too long".into(),
        }
    }
}

/// A drawn stroke's verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Correct,
    Wrong(Miss),
}

/// A drawn stroke, resampled once for every comparison.
struct Drawn {
    points: Vec<Point>,
    length: f32,
    shape: Vec<Point>,
}

impl Drawn {
    fn new(points: &[Point]) -> Drawn {
        Drawn {
            points: resample(points, SAMPLES),
            length: length(points),
            shape: normalized(points).0,
        }
    }

    fn reversed(&self) -> Drawn {
        let mut points = self.points.clone();
        points.reverse();
        let mut shape = self.shape.clone();
        shape.reverse();
        Drawn {
            points,
            length: self.length,
            shape,
        }
    }
}

/// How a drawn stroke fits one stroke: its mean distance and the first test
/// it failed.
struct Fit {
    mean: f32,
    failed: Option<Miss>,
}

fn fit(drawn: &Drawn, stroke: &StrokeShape, tol: &Tolerance, leniency: f32) -> Fit {
    let (Some(&m0), Some(&m1)) = (stroke.median.first(), stroke.median.last()) else {
        return Fit {
            mean: f32::INFINITY,
            failed: Some(Miss::Position),
        };
    };
    let mean = drawn
        .points
        .iter()
        .map(|p| nearest(*p, &stroke.median).0)
        .sum::<f32>()
        / drawn.points.len() as f32;
    let failed = if mean > tol.near * leniency {
        Some(Miss::Position)
    } else if dist(drawn.points[0], m0) > tol.ends * leniency
        || dist(*drawn.points.last().expect("points"), m1) > tol.ends * leniency
    {
        Some(Miss::Ends)
    } else if !direction_matches(&drawn.points, &stroke.median)
        || ROTATIONS
            .iter()
            .map(|a| frechet(&drawn.shape, &rotated(&stroke.shape, *a)))
            .fold(f32::INFINITY, f32::min)
            > tol.shape.max(tol.shape_floor / stroke.radius.max(1.)) * leniency
    {
        Some(Miss::Shape)
    } else {
        let ratio = (drawn.length + 25.) / (stroke.length + 25.);
        (ratio * leniency < tol.min_length || ratio / leniency > tol.max_length)
            .then_some(Miss::Length)
    };
    Fit { mean, failed }
}

/// Each drawn segment's best cosine with any of the median's segments, on
/// average above zero (Hanzi Writer's direction test).
fn direction_matches(points: &[Point], median: &[Point]) -> bool {
    let unit = |a: Point, b: Point| {
        let d = sub(b, a);
        let l = d[0].hypot(d[1]);
        (l > 0.).then(|| [d[0] / l, d[1] / l])
    };
    let theirs: Vec<Point> = median.windows(2).filter_map(|w| unit(w[0], w[1])).collect();
    let ours: Vec<Point> = points.windows(2).filter_map(|w| unit(w[0], w[1])).collect();
    if theirs.is_empty() || ours.is_empty() {
        return true;
    }
    let total: f32 = ours
        .iter()
        .map(|a| {
            theirs
                .iter()
                .map(|b| a[0] * b[0] + a[1] * b[1])
                .fold(-1., f32::max)
        })
        .sum();
    total / ours.len() as f32 > 0.
}

/// A drawn stroke (box points) against stroke `next` of `glyph`.
pub fn judge(glyph: &Glyph, next: usize, points: &[Point], tol: &Tolerance) -> Verdict {
    let Some(expected) = glyph.strokes.get(next) else {
        return Verdict::Wrong(Miss::Position);
    };
    let drawn = Drawn::new(points);
    let first = fit(&drawn, expected, tol, tol.leniency);
    // The best fit among the strokes not drawn yet.
    let later = || {
        glyph
            .strokes
            .iter()
            .enumerate()
            .skip(next + 1)
            .map(|(j, s)| (j, fit(&drawn, s, tol, tol.leniency)))
            .filter(|(_, f)| f.failed.is_none())
            .min_by(|a, b| a.1.mean.total_cmp(&b.1.mean))
    };
    if first.failed.is_none() {
        // A later stroke fits better: try again stricter, as Hanzi Writer does.
        if let Some((j, best)) = later().filter(|(_, f)| f.mean < first.mean) {
            let stricter = 0.6 * (best.mean + first.mean) / (2. * first.mean);
            if fit(&drawn, expected, tol, tol.leniency * stricter)
                .failed
                .is_some()
            {
                return Verdict::Wrong(Miss::Order { drawn: j });
            }
        }
        return Verdict::Correct;
    }
    if fit(&drawn.reversed(), expected, tol, tol.leniency)
        .failed
        .is_none()
    {
        return Verdict::Wrong(Miss::Backwards);
    }
    if let Some((j, _)) = later() {
        return Verdict::Wrong(Miss::Order { drawn: j });
    }
    Verdict::Wrong(first.failed.expect("failed"))
}

// The quiz ------------------------------------------------------------------

/// The app's grade for a character drawn, before the learner overrides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grade {
    Again,
    Hard,
    Good,
    Easy,
}

/// The longest a clean character may take to be Easy: 2 s to recall it,
/// then 1.2 s a stroke.
pub fn easy_seconds(strokes: usize) -> f32 {
    2. + 1.2 * strokes as f32
}

/// A drawn stroke's result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// The stroke expected.
    pub stroke: usize,
    pub verdict: Verdict,
    /// Show the expected stroke as a hint now.
    pub hint: bool,
    /// Every stroke is drawn.
    pub done: bool,
}

/// One character drawn stroke by stroke.
#[derive(Clone, Debug)]
pub struct Quiz {
    glyph: Glyph,
    tolerance: Tolerance,
    next: usize,
    misses: Vec<u32>,
    hinted: Vec<bool>,
    mistakes: u32,
    gave_up: bool,
}

impl Quiz {
    pub fn new(glyph: Glyph) -> Quiz {
        Quiz::with_tolerance(glyph, Tolerance::default())
    }

    pub fn with_tolerance(glyph: Glyph, tolerance: Tolerance) -> Quiz {
        let n = glyph.len();
        Quiz {
            glyph,
            tolerance,
            next: 0,
            misses: vec![0; n],
            hinted: vec![false; n],
            mistakes: 0,
            gave_up: false,
        }
    }

    pub fn glyph(&self) -> &Glyph {
        &self.glyph
    }

    /// Strokes drawn so far (the next one's index).
    pub fn next(&self) -> usize {
        self.next
    }

    pub fn done(&self) -> bool {
        self.next >= self.glyph.len() || self.gave_up
    }

    pub fn gave_up(&self) -> bool {
        self.gave_up
    }

    /// Wrong strokes so far.
    pub fn mistakes(&self) -> u32 {
        self.mistakes
    }

    /// Strokes shown as hints.
    pub fn hints(&self) -> usize {
        self.hinted.iter().filter(|h| **h).count()
    }

    /// Wrong tries on the next stroke.
    pub fn misses_on_next(&self) -> u32 {
        self.misses.get(self.next).copied().unwrap_or(0)
    }

    /// A drawn stroke (box points). `None` for a tap or once done.
    pub fn submit(&mut self, points: &[Point]) -> Option<Outcome> {
        if self.done() || points.len() < 2 || length(points) < MIN_STROKE {
            return None;
        }
        let stroke = self.next;
        let verdict = judge(&self.glyph, stroke, points, &self.tolerance);
        let mut hint = false;
        match verdict {
            Verdict::Correct => self.next += 1,
            Verdict::Wrong(_) => {
                self.mistakes += 1;
                self.misses[stroke] += 1;
                if self.misses[stroke] >= HINT_AFTER {
                    hint = true;
                    self.hinted[stroke] = true;
                }
            }
        }
        Some(Outcome {
            stroke,
            verdict,
            hint,
            done: self.done(),
        })
    }

    /// Takes back the last accepted stroke. Mistakes and hints stay counted.
    pub fn undo(&mut self) -> bool {
        if self.gave_up || self.next == 0 {
            return false;
        }
        self.next -= 1;
        true
    }

    /// Ends the quiz without drawing the rest.
    pub fn give_up(&mut self) {
        self.gave_up = true;
    }

    /// The grade ([`grade`]) after `seconds`.
    pub fn grade(&self, seconds: f32) -> Grade {
        grade(
            self.gave_up,
            self.mistakes,
            self.hints(),
            self.glyph.len(),
            seconds,
        )
    }
}

/// The grade of characters written (one, or a word's in turn): given up
/// Again, any mistake or hint Hard, clean Good, clean and within
/// [`easy_seconds`] of their strokes Easy.
pub fn grade(gave_up: bool, mistakes: u32, hints: usize, strokes: usize, seconds: f32) -> Grade {
    if gave_up {
        Grade::Again
    } else if mistakes > 0 || hints > 0 {
        Grade::Hard
    } else if seconds <= easy_seconds(strokes) {
        Grade::Easy
    } else {
        Grade::Good
    }
}

// The stroke-order animation ------------------------------------------------

/// Seconds to write one stroke of `length` box units (Hanzi Writer's
/// `(length + 600) / 3` ms at speed 1).
pub fn stroke_seconds(length: f32) -> f32 {
    (length + 600.) / 3000.
}

/// The pause between strokes.
pub const STROKE_PAUSE: f32 = 0.25;

/// Where an animation is: strokes finished, and the one being written with
/// how far along it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub finished: usize,
    pub writing: Option<(usize, f32)>,
}

/// When each stroke is written, from stroke `from` on (those before it are
/// shown at once).
#[derive(Clone, Debug)]
pub struct Timeline {
    from: usize,
    spans: Vec<(f32, f32)>,
}

impl Timeline {
    pub fn new(glyph: &Glyph, from: usize) -> Timeline {
        let mut at = 0.;
        let spans = glyph
            .strokes
            .iter()
            .skip(from)
            .map(|s| {
                let span = (at, stroke_seconds(s.length));
                at += span.1 + STROKE_PAUSE;
                span
            })
            .collect();
        Timeline { from, spans }
    }

    /// The animation's length in seconds.
    pub fn total(&self) -> f32 {
        self.spans.last().map_or(0., |(start, len)| start + len)
    }

    pub fn at(&self, seconds: f32) -> Frame {
        let mut finished = self.from;
        for (k, (start, len)) in self.spans.iter().enumerate() {
            if seconds >= start + len {
                finished = self.from + k + 1;
            } else if seconds >= *start {
                // Eased in and out, as a brush slows at both ends.
                let t = (seconds - start) / len;
                let eased = t * t * (3. - 2. * t);
                return Frame {
                    finished,
                    writing: Some((self.from + k, eased)),
                };
            } else {
                break;
            }
        }
        Frame {
            finished,
            writing: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(median: &[[i32; 2]], outline: &str) -> Stroke {
        Stroke {
            outline: vec![outline.into()],
            median: median.to_vec(),
        }
    }

    /// A box outline around a median, for strokes without a real outline.
    fn around(median: &[[i32; 2]]) -> Stroke {
        let xs = median.iter().map(|p| p[0]);
        let ys = median.iter().map(|p| p[1]);
        let (x0, x1) = (xs.clone().min().unwrap() - 30, xs.max().unwrap() + 30);
        let (y0, y1) = (ys.clone().min().unwrap() - 30, ys.max().unwrap() + 30);
        stroke(
            median,
            &format!("M{x0} {y0}L{x1} {y0}L{x1} {y1}L{x0} {y1}Z"),
        )
    }

    // Medians as animCJK has them (from the pack, November 5, 2026).
    fn ichi() -> Glyph {
        Glyph::new(&[around(&[[109, 520], [195, 531], [791, 467], [917, 490]])])
    }
    fn juu() -> Glyph {
        Glyph::new(&[
            stroke(
                &[[103, 458], [184, 476], [810, 396], [939, 420]],
                "M541 450C683 435 802 431 901 438C923 439 937 436 940 433C946 423 944 414 935 406C886 362 839 349 793 362C761 370 677 385 542 401C502 406 502 406 482 408C429 414 334 427 290 431C241 435 182 443 112 445Z",
            ),
            around(&[[447, 88], [526, 140], [504, 942]]),
        ])
    }
    fn hito() -> Glyph {
        Glyph::new(&[
            around(&[[474, 152], [516, 212], [402, 494], [262, 664], [68, 806]]),
            around(&[[471, 427], [741, 746], [802, 783], [982, 809]]),
        ])
    }
    fn kuchi() -> Glyph {
        Glyph::new(&[
            around(&[[223, 311], [285, 371], [344, 756]]),
            around(&[
                [298, 336],
                [343, 347],
                [687, 289],
                [752, 321],
                [778, 360],
                [671, 647],
            ]),
            around(&[[363, 716], [382, 697], [669, 660], [749, 673]]),
        ])
    }
    fn san() -> Glyph {
        Glyph::new(&[
            around(&[[276, 245], [368, 255], [717, 208]]),
            around(&[[303, 498], [687, 475]]),
            around(&[[109, 768], [195, 779], [791, 715], [917, 738]]),
        ])
    }

    /// A median drawn by hand: resampled, wobbled, a little off.
    fn drawn(glyph: &Glyph, i: usize, offset: Point, wobble: f32) -> Vec<Point> {
        resample(&glyph.strokes[i].median, 40)
            .iter()
            .enumerate()
            .map(|(k, p)| {
                [
                    p[0] + offset[0] + wobble * (k as f32 * 0.35).sin(),
                    p[1] + offset[1] + wobble * (k as f32 * 0.5).cos(),
                ]
            })
            .collect()
    }

    fn line(a: Point, b: Point) -> Vec<Point> {
        resample(&[a, b], 30)
    }

    #[test]
    fn outlines_parse_absolute_and_relative() {
        let polys = parse_outline("M10 10L20 10L20 20Z m5 5 l10 0 0 10z").unwrap();
        assert_eq!(polys.len(), 2);
        assert_eq!(polys[0], vec![[10., 10.], [20., 10.], [20., 20.]]);
        // After Z the pen is back at the subpath's start.
        assert_eq!(polys[1], vec![[15., 15.], [25., 15.], [25., 25.]]);
        let curve = parse_outline("M0 0C0 100 100 100 100 0Q50-50 0 0Z").unwrap();
        assert_eq!(curve[0].len(), 1 + 2 * CURVE_STEPS);
        assert_eq!(*curve[0].last().unwrap(), [0., 0.]);
        let err = parse_outline("M0 0A5 5 0 0 1 10 10Z").unwrap_err();
        assert!(
            err.to_string().contains("A isn't supported")
                && err.to_string().contains("M, L, H, V, Q, C and Z"),
            "{err}"
        );
        assert!(parse_outline("M0 0L1").is_err());
        assert_eq!(juu().strokes[0].outline[0].len(), 1 + 8 * CURVE_STEPS);
    }

    #[test]
    fn resampling_keeps_the_ends_and_spaces_evenly() {
        let r = resample(&[[0., 0.], [10., 0.], [10., 10.]], 5);
        assert_eq!(
            r,
            vec![[0., 0.], [5., 0.], [10., 0.], [10., 5.], [10., 10.]]
        );
        assert_eq!(resample(&[[3., 3.]], 4), vec![[3., 3.]; 4]);
    }

    #[test]
    fn strokes_drawn_well_are_correct() {
        for (name, glyph) in [
            ("一", ichi()),
            ("十", juu()),
            ("人", hito()),
            ("口", kuchi()),
            ("三", san()),
        ] {
            let mut quiz = Quiz::new(glyph.clone());
            for i in 0..glyph.len() {
                let outcome = quiz.submit(&drawn(&glyph, i, [0., 0.], 0.)).unwrap();
                assert_eq!(outcome.verdict, Verdict::Correct, "{name} stroke {}", i + 1);
            }
            assert!(quiz.done());
            assert_eq!(quiz.grade(1.), Grade::Easy, "{name}");
        }
    }

    #[test]
    fn sloppy_but_recognisable_strokes_pass() {
        // Shifted 50 units, wobbling 20: a hasty hand in a 280 pt box.
        for glyph in [juu(), hito(), kuchi(), san()] {
            let mut quiz = Quiz::new(glyph.clone());
            for i in 0..glyph.len() {
                let o = quiz.submit(&drawn(&glyph, i, [40., -30.], 20.)).unwrap();
                assert_eq!(o.verdict, Verdict::Correct, "stroke {}", i + 1);
            }
        }
        // 一 as a straight line, ignoring its slight dip and lead-in.
        let mut quiz = Quiz::new(ichi());
        assert_eq!(
            quiz.submit(&line([150., 500.], [900., 480.]))
                .unwrap()
                .verdict,
            Verdict::Correct
        );
        // 十's vertical, straight down.
        let mut quiz = Quiz::new(juu());
        quiz.submit(&drawn(&juu(), 0, [0., 0.], 0.));
        assert_eq!(
            quiz.submit(&line([500., 120.], [505., 930.]))
                .unwrap()
                .verdict,
            Verdict::Correct
        );
    }

    #[test]
    fn reversed_strokes_are_backwards() {
        let mut quiz = Quiz::new(ichi());
        assert_eq!(
            quiz.submit(&line([900., 480.], [150., 500.]))
                .unwrap()
                .verdict,
            Verdict::Wrong(Miss::Backwards)
        );
        let mut quiz = Quiz::new(juu());
        quiz.submit(&drawn(&juu(), 0, [0., 0.], 0.));
        // The vertical drawn upwards.
        assert_eq!(
            quiz.submit(&line([505., 930.], [500., 120.]))
                .unwrap()
                .verdict,
            Verdict::Wrong(Miss::Backwards)
        );
        let mut up = drawn(&hito(), 1, [0., 0.], 5.);
        up.reverse();
        assert_eq!(
            Quiz::new(hito())
                .submit(&{
                    let mut d = drawn(&hito(), 0, [0., 0.], 0.);
                    d.reverse();
                    d
                })
                .unwrap()
                .verdict,
            Verdict::Wrong(Miss::Backwards)
        );
        let mut quiz = Quiz::new(hito());
        quiz.submit(&drawn(&hito(), 0, [0., 0.], 0.));
        assert_eq!(
            quiz.submit(&up).unwrap().verdict,
            Verdict::Wrong(Miss::Backwards)
        );
    }

    #[test]
    fn a_later_stroke_first_is_an_order_mistake() {
        // 十's vertical before its horizontal.
        let mut quiz = Quiz::new(juu());
        assert_eq!(
            quiz.submit(&drawn(&juu(), 1, [0., 0.], 3.))
                .unwrap()
                .verdict,
            Verdict::Wrong(Miss::Order { drawn: 1 })
        );
        // 口's bottom before its left side.
        let mut quiz = Quiz::new(kuchi());
        assert_eq!(
            quiz.submit(&drawn(&kuchi(), 2, [0., 0.], 3.))
                .unwrap()
                .verdict,
            Verdict::Wrong(Miss::Order { drawn: 2 })
        );
        // 三's bottom line first.
        let mut quiz = Quiz::new(san());
        assert_eq!(
            quiz.submit(&drawn(&san(), 2, [0., 0.], 0.))
                .unwrap()
                .verdict,
            Verdict::Wrong(Miss::Order { drawn: 2 })
        );
        // 人's right sweep first.
        let mut quiz = Quiz::new(hito());
        assert_eq!(
            quiz.submit(&drawn(&hito(), 1, [0., 0.], 0.))
                .unwrap()
                .verdict,
            Verdict::Wrong(Miss::Order { drawn: 1 })
        );
    }

    #[test]
    fn wrong_shapes_places_and_lengths_are_named() {
        // 口's second stroke (across, then down) drawn as a straight line
        // from its start to its end.
        let mut quiz = Quiz::new(kuchi());
        quiz.submit(&drawn(&kuchi(), 0, [0., 0.], 0.));
        let v = quiz
            .submit(&line([298., 336.], [671., 647.]))
            .unwrap()
            .verdict;
        assert_eq!(v, Verdict::Wrong(Miss::Shape));
        // 一 drawn far below it.
        let mut quiz = Quiz::new(ichi());
        assert_eq!(
            quiz.submit(&line([150., 900.], [900., 880.]))
                .unwrap()
                .verdict,
            Verdict::Wrong(Miss::Position)
        );
        // 一 drawn as a short dash in its middle.
        assert_eq!(
            quiz.submit(&line([480., 500.], [560., 498.]))
                .unwrap()
                .verdict,
            Verdict::Wrong(Miss::Ends)
        );
        // A dot drawn three times too long, with distance and ends let go.
        let dot = Glyph::new(&[around(&[[500, 400], [520, 440]])]);
        let mut quiz = Quiz::with_tolerance(
            dot.clone(),
            Tolerance {
                ends: 400.,
                near: 400.,
                ..Tolerance::default()
            },
        );
        assert_eq!(
            quiz.submit(&line([500., 400.], [530., 460.]))
                .unwrap()
                .verdict,
            Verdict::Correct
        );
        let mut quiz = Quiz::with_tolerance(
            dot,
            Tolerance {
                ends: 400.,
                near: 400.,
                ..Tolerance::default()
            },
        );
        assert_eq!(
            quiz.submit(&line([500., 400.], [640., 680.]))
                .unwrap()
                .verdict,
            Verdict::Wrong(Miss::Length)
        );
    }

    #[test]
    fn taps_are_not_strokes() {
        let mut quiz = Quiz::new(ichi());
        assert_eq!(quiz.submit(&[[500., 500.]]), None);
        assert_eq!(quiz.submit(&[[500., 500.], [504., 503.]]), None);
        assert_eq!(quiz.mistakes(), 0);
    }

    #[test]
    fn two_misses_show_a_hint_and_grade_hard() {
        let mut quiz = Quiz::new(juu());
        let wrong = line([150., 900.], [900., 880.]);
        let first = quiz.submit(&wrong).unwrap();
        assert!(!first.hint);
        let second = quiz.submit(&wrong).unwrap();
        assert!(second.hint && second.stroke == 0);
        assert!(
            quiz.submit(&wrong).unwrap().hint,
            "the hint shows again on each later miss"
        );
        quiz.submit(&drawn(&juu(), 0, [0., 0.], 0.));
        assert_eq!(quiz.misses_on_next(), 0);
        let last = quiz.submit(&drawn(&juu(), 1, [0., 0.], 0.)).unwrap();
        assert!(last.done);
        assert_eq!((quiz.mistakes(), quiz.hints()), (3, 1));
        assert_eq!(quiz.grade(1.), Grade::Hard);
    }

    #[test]
    fn grades_follow_mistakes_time_and_giving_up() {
        let clean = || {
            let mut q = Quiz::new(kuchi());
            for i in 0..3 {
                q.submit(&drawn(&kuchi(), i, [0., 0.], 0.));
            }
            q
        };
        assert!((easy_seconds(3) - 5.6).abs() < 1e-4);
        assert_eq!(clean().grade(5.), Grade::Easy);
        assert_eq!(clean().grade(9.), Grade::Good);
        let mut slip = Quiz::new(kuchi());
        slip.submit(&drawn(&kuchi(), 2, [0., 0.], 0.));
        for i in 0..3 {
            slip.submit(&drawn(&kuchi(), i, [0., 0.], 0.));
        }
        assert_eq!(slip.grade(5.), Grade::Hard, "one slip, no hint");
        let mut given = Quiz::new(kuchi());
        given.submit(&drawn(&kuchi(), 0, [0., 0.], 0.));
        given.give_up();
        assert!(given.done() && given.gave_up());
        assert_eq!(given.submit(&drawn(&kuchi(), 1, [0., 0.], 0.)), None);
        assert_eq!(given.grade(2.), Grade::Again);
        // A word's characters graded together: 食べる's 9 strokes, 2 + 10.8 s.
        assert_eq!(grade(false, 0, 0, 9, 12.5), Grade::Easy);
        assert_eq!(grade(false, 0, 0, 9, 13.), Grade::Good);
        assert_eq!(grade(false, 0, 1, 9, 5.), Grade::Hard);
    }

    #[test]
    fn undo_takes_back_a_stroke_but_not_its_mistakes() {
        let mut quiz = Quiz::new(san());
        assert!(!quiz.undo());
        quiz.submit(&line([100., 100.], [100., 990.]));
        quiz.submit(&drawn(&san(), 0, [0., 0.], 0.));
        assert_eq!(quiz.next(), 1);
        assert!(quiz.undo());
        assert_eq!((quiz.next(), quiz.mistakes()), (0, 1));
        assert_eq!(
            quiz.submit(&drawn(&san(), 0, [0., 0.], 0.))
                .unwrap()
                .verdict,
            Verdict::Correct
        );
    }

    #[test]
    fn reveal_grows_along_the_median() {
        let glyph = ichi();
        let s = &glyph.strokes[0];
        assert!(s.reveal(0.).is_empty());
        let area = |polys: &[Vec<Point>]| -> f32 {
            polys
                .iter()
                .map(|p| {
                    (0..p.len())
                        .map(|k| {
                            let (a, b) = (p[k], p[(k + 1) % p.len()]);
                            a[0] * b[1] - b[0] * a[1]
                        })
                        .sum::<f32>()
                        .abs()
                        / 2.
                })
                .sum()
        };
        let (quarter, half, full) = (
            area(&s.reveal(0.25)),
            area(&s.reveal(0.5)),
            area(&s.reveal(1.)),
        );
        assert!(
            0. < quarter && quarter < half && half < full,
            "{quarter} {half} {full}"
        );
        // Revealed from the left: 一 is written left to right.
        let right = s
            .reveal(0.5)
            .iter()
            .flatten()
            .map(|p| p[0])
            .fold(0., f32::max);
        assert!(right < 600., "{right}");
        assert!((s.point_at(0.)[0] - 109.).abs() < 0.01 && (s.point_at(1.)[0] - 917.).abs() < 0.01);
        let n = s.number_at();
        assert!(n[0] < 109. && n[0] >= 36., "{n:?}");
    }

    #[test]
    fn stroke_numbers_keep_apart() {
        // 口's first two strokes start 79 units apart: closer than a label.
        let glyph = kuchi();
        let apart = 150.;
        let at = glyph.numbers(apart);
        assert_eq!(at.len(), 3);
        for i in 0..at.len() {
            for j in i + 1..at.len() {
                assert!(dist(at[i].0, at[j].0) >= apart * (at[i].1 + at[j].1) / 2., "{i} {j}: {at:?}");
            }
            assert!(at[i].0.iter().all(|v| (48. ..=1024. - 48.).contains(v)), "{at:?}");
        }
        // Each on its own stroke: nearer its line than any other's.
        for (i, (p, _)) in at.iter().enumerate() {
            let own = nearest(*p, &glyph.strokes[i].median).0;
            assert!(glyph.strokes.iter().enumerate().all(|(j, t)| j == i || nearest(*p, &t.median).0 >= own), "{i}: {p:?}");
        }
        // Numbers far apart stay where each stroke starts, full size.
        assert_eq!(san().numbers(150.)[1], (san().strokes[1].number_at(), 1.));
    }

    #[test]
    fn the_timeline_writes_strokes_in_turn() {
        let glyph = kuchi();
        let t = Timeline::new(&glyph, 0);
        assert_eq!(t.at(0.).finished, 0);
        assert!(matches!(t.at(0.01).writing, Some((0, f)) if f > 0. && f < 0.1));
        let first = stroke_seconds(glyph.strokes[0].length);
        assert_eq!(
            t.at(first + STROKE_PAUSE / 2.),
            Frame {
                finished: 1,
                writing: None
            }
        );
        assert!(matches!(
            t.at(first + STROKE_PAUSE + 0.01).writing,
            Some((1, _))
        ));
        assert_eq!(
            t.at(t.total() + 1.),
            Frame {
                finished: 3,
                writing: None
            }
        );
        // From the second stroke on: the first shows already.
        let later = Timeline::new(&glyph, 1);
        assert_eq!(later.at(0.).finished, 1);
        assert!(later.total() < t.total());
    }
}
