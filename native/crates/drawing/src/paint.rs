//! Each shape describes itself once as paint operations in its local frame;
//! the canvas's tiles and overlay, embed previews, PNG export and SVG export
//! all consume them (tldraw's component/`toSvg` pair, collapsed into one
//! description). A port of `src/drawings/paint.ts`: the inked stroke style,
//! hatch fills, arrowheads, sticky notes, frames, and Markdown text as runs
//! between decoration paths, with the same seeded noise, so a drawing looks
//! the same in both apps.
//!
//! Paths are built at full precision (the TypeScript writes SVG path text
//! rounded to hundredths; the difference is under 0.005 units).

use crate::geometry::{FRAME_TITLE, arrow_curve, arrowhead_size, geo_polygon, highlight_diameter, ink_diameter, label_box, line_samples};
use crate::layout::{Block, Font, LINE_HEIGHT, css_font, family, font_pixels, layout_markdown, markdown_font, metrics_em as m};
use crate::markdown::{CODE, HIGHLIGHT, LINK, MATH_ERROR, MUTED, Marker, STRIKE, TAG};
use crate::math::MATH_ERROR_COLOR;
use crate::model::{Arrowhead, DrawDash, DrawFill, DrawFont, GeoKind, Palette, Shape, ShapeKind, TextAlign, stroke_width};
use canvas_core::freehand::{StrokeOptions, get_stroke};
use canvas_core::geom::Rect;
use canvas_core::raster::Rgba;
use canvas_core::raster::kurbo::{Affine, BezPath, Circle, Shape as _};
use canvas_core::text::Family;
use std::sync::Arc;

/// A filled and/or stroked path. `text` marks decorations of the shape's text (backgrounds,
/// underlines, markers), hidden with it while it's edited.
#[derive(Clone, Debug)]
pub struct PathOp {
    pub path: Arc<BezPath>,
    pub fill: Option<Rgba>,
    pub stroke: Option<Rgba>,
    pub width: f64,
    pub dash: Option<Vec<f64>>,
    pub alpha: f64,
    pub hatch: Option<Hatch>,
    pub text: bool,
}

/// Diagonal hatching over a fill, clipped to the path, across `bounds`.
#[derive(Clone, Debug)]
pub struct Hatch {
    pub color: Rgba,
    pub bounds: [f64; 4],
}

/// A stretch of text in one font, drawn from its alphabetic baseline `y`.
#[derive(Clone, Debug)]
pub struct TextRun {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub font: Font,
    pub color: Rgba,
    pub alpha: f64,
}

/// Where a link or tag opens, or a task checkbox toggles (`task` is its source offset), in the shape's frame.
#[derive(Clone, Debug, PartialEq)]
pub struct TextSpot {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub target: Option<String>,
    pub task: Option<usize>,
}

#[derive(Clone, Debug)]
pub enum PaintOp {
    Path(PathOp),
    Text { runs: Vec<TextRun>, spots: Vec<TextSpot> },
    Image { src: String, x: f64, y: f64, w: f64, h: f64 },
}

impl PaintOp {
    /// Whether the op belongs to the shape's text (hidden while the text field edits it).
    pub fn is_text(&self) -> bool {
        matches!(self, PaintOp::Text { .. } | PaintOp::Path(PathOp { text: true, .. }))
    }
}

/// A shape's paint: its frame (position, rotation, opacity) and operations in local coordinates.
#[derive(Clone, Debug)]
pub struct Paint {
    pub x: f64,
    pub y: f64,
    pub rotation: f64,
    pub opacity: f64,
    pub ops: Vec<PaintOp>,
}

impl Paint {
    /// The local-to-page transform.
    pub fn transform(&self) -> Affine {
        Affine::translate((self.x, self.y)) * Affine::rotate(self.rotation)
    }
}

/// A palette colour (the model's palette is CSS strings).
pub fn css(value: &str) -> Rgba {
    Rgba::parse(value).unwrap_or(Rgba::BLACK)
}

pub fn paint_shape(shape: &Shape, palette: &'static Palette) -> Paint {
    Paint { x: shape.x, y: shape.y, rotation: shape.rotation, opacity: shape.opacity, ops: ops_for(shape, palette) }
}

// ── Path helpers ─────────────────────────────────────────────────────

fn fill_op(path: BezPath, color: Rgba, alpha: f64) -> PaintOp {
    PaintOp::Path(PathOp { path: Arc::new(path), fill: Some(color), stroke: None, width: 0.0, dash: None, alpha, hatch: None, text: false })
}
fn stroke_op(path: BezPath, color: Rgba, width: f64, dash: Option<Vec<f64>>) -> PaintOp {
    PaintOp::Path(PathOp { path: Arc::new(path), fill: None, stroke: Some(color), width, dash, alpha: 1.0, hatch: None, text: false })
}

pub fn polygon_path(points: &[f64], closed: bool) -> BezPath {
    let mut path = BezPath::new();
    if points.len() < 2 {
        return path;
    }
    path.move_to((points[0], points[1]));
    for pair in points[2..].chunks_exact(2) {
        path.line_to((pair[0], pair[1]));
    }
    if closed {
        path.close_path();
    }
    path
}

/// Smooth outline through perfect-freehand's polygon, via midpoint quadratics.
fn smooth_closed(outline: &[[f64; 2]]) -> BezPath {
    let mut path = BezPath::new();
    if outline.len() < 3 {
        if let Some(first) = outline.first() {
            path.move_to((first[0], first[1]));
            path.close_path();
        }
        return path;
    }
    let mid = |a: [f64; 2], b: [f64; 2]| ((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0);
    path.move_to(mid(outline[0], outline[1]));
    let count = outline.len();
    for i in 1..=count {
        let (current, next) = (outline[i % count], outline[(i + 1) % count]);
        path.quad_to((current[0], current[1]), mid(current, next));
    }
    path.close_path();
    path
}

fn smooth_closed_into(path: &mut BezPath, outline: &[[f64; 2]]) {
    for element in smooth_closed(outline).elements() {
        path.push(*element);
    }
}

pub fn round_rect(w: f64, h: f64, r: f64, x: f64, y: f64) -> BezPath {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let (l, t, rt, b) = (x, y, x + w, y + h);
    let mut path = BezPath::new();
    path.move_to((l + r, t));
    path.line_to((rt - r, t));
    path.quad_to((rt, t), (rt, t + r));
    path.line_to((rt, b - r));
    path.quad_to((rt, b), (rt - r, b));
    path.line_to((l + r, b));
    path.quad_to((l, b), (l, b - r));
    path.line_to((l, t + r));
    path.quad_to((l, t), (l + r, t));
    path.close_path();
    path
}

fn circle(cx: f64, cy: f64, r: f64) -> BezPath {
    Circle::new((cx, cy), r).to_path(0.05)
}

/// Deterministic noise so hand-drawn outlines stay put between renders: the TypeScript's
/// FNV-seeded integer hash, with `Math.imul` as wrapping u32 multiplication.
pub struct Random(u32);

impl Random {
    pub fn new(seed: &str) -> Self {
        let mut state: u32 = 2_166_136_261;
        for unit in seed.encode_utf16() {
            state = (state ^ unit as u32).wrapping_mul(16_777_619);
        }
        Self(state)
    }
    pub fn next(&mut self) -> f64 {
        let mut state = self.0;
        state = (state ^ (state >> 15)).wrapping_mul(2_246_822_507);
        state = (state ^ (state >> 13)).wrapping_mul(3_266_489_909);
        state ^= state >> 16;
        self.0 = state;
        state as f64 / 4_294_967_296.0
    }
}

struct Drawn {
    path: BezPath,
    samples: Vec<[f64; 2]>,
}

/// The drawn line under the one stroke style: the shape's outline with corners within a fifth of
/// a stroke width of true and softly rounded, straight edges, and sampled curves (ellipses,
/// clouds, bent arrows) smoothed with a faint drift. Open paths keep their ends, so arrows stay
/// attached. Returns the path and the same line sampled every few pixels for [`inked`].
fn drawn_path(points: &[f64], closed: bool, width: f64, seed: &str, extent: f64) -> Drawn {
    let mut next = Random::new(seed);
    let count = points.len() / 2;
    let segments = if closed { count } else { count.saturating_sub(1) };
    let wrap = |i: isize| ((i + count as isize) % count as isize) as usize;
    let end = |i: usize| !closed && (i == 0 || i + 1 == count);
    let px = |i: usize| points[i * 2];
    let py = |i: usize| points[i * 2 + 1];
    // Corners turn by more than about 25°; gentler vertices lie on a sampled curve.
    let corner: Vec<bool> = (0..count)
        .map(|i| {
            if end(i) {
                return true;
            }
            let (p, q) = (wrap(i as isize - 1), wrap(i as isize + 1));
            let (ax, ay, bx, by) = (px(i) - px(p), py(i) - py(p), px(q) - px(i), py(q) - py(i));
            (ax * by - ay * bx).atan2(ax * bx + ay * by).abs() > 0.45
        })
        .collect();
    let mut x = vec![0.0; count];
    let mut y = vec![0.0; count];
    if corner.iter().all(|c| *c) {
        let shift_size = (width * 0.2).min(extent * 0.012);
        for i in 0..count {
            let shift = if end(i) { 0.0 } else { shift_size };
            x[i] = px(i) + (next.next() * 2.0 - 1.0) * shift;
            y[i] = py(i) + (next.next() * 2.0 - 1.0) * shift;
        }
    } else {
        // A smooth drift along each vertex's normal: seeded values at knots, eased between them.
        let mut along = vec![0.0];
        let drift = (width * 0.15).min(extent * 0.01);
        for i in 1..=segments {
            let (a, b) = (i - 1, wrap(i as isize));
            along.push(along[i - 1] + (px(b) - px(a)).hypot(py(b) - py(a)));
        }
        let total = if along[segments] != 0.0 { along[segments] } else { 1.0 };
        let knots =
            if closed { (crate::model::js_round(total / 180.0) as usize).max(4) } else { ((total / 180.0).ceil() as usize + 1).max(2) };
        let values: Vec<f64> =
            (0..knots).map(|k| if !closed && (k == 0 || k == knots - 1) { 0.0 } else { (next.next() * 2.0 - 1.0) * drift }).collect();
        for i in 0..count {
            let u = along[i] / total * if closed { knots as f64 } else { (knots - 1) as f64 };
            let k = u.floor();
            let f = (1.0 - (std::f64::consts::PI * (u - k)).cos()) / 2.0;
            let k = k as usize;
            let offset = values[k % knots] + (values[(k + 1) % knots] - values[k % knots]) * f;
            let p = if end(i) && i == 0 { i } else { wrap(i as isize - 1) };
            let q = if end(i) && i + 1 == count { i } else { wrap(i as isize + 1) };
            let (tx, ty) = (px(q) - px(p), py(q) - py(p));
            let length = {
                let l = tx.hypot(ty);
                if l != 0.0 { l } else { 1.0 }
            };
            x[i] = px(i) - ty / length * offset;
            y[i] = py(i) + tx / length * offset;
        }
    }
    // The path, and the same centreline sampled every few pixels for the ink band.
    let mut samples: Vec<[f64; 2]> = Vec::new();
    let sample = |samples: &mut Vec<[f64; 2]>, count: usize, at: &dyn Fn(f64) -> [f64; 2]| {
        for k in 1..=count {
            samples.push(at(k as f64 / count as f64));
        }
    };
    let point = |i: isize| [x[wrap(i)], y[wrap(i)]];
    let middle = |i: isize| [(x[wrap(i)] + x[wrap(i + 1)]) / 2.0, (y[wrap(i)] + y[wrap(i + 1)]) / 2.0];
    let length = |i: isize| (x[wrap(i + 1)] - x[wrap(i)]).hypot(y[wrap(i + 1)] - y[wrap(i)]);
    // A corner is rounded between points on its two edges, at most halfway along either.
    let radius = (width * 1.6).max(2.0);
    let toward = |i: isize, j: isize, r: f64| {
        let (dx, dy) = (x[wrap(j)] - x[wrap(i)], y[wrap(j)] - y[wrap(i)]);
        let size = {
            let s = dx.hypot(dy);
            if s != 0.0 { s } else { 1.0 }
        };
        [x[wrap(i)] + dx / size * r, y[wrap(i)] + dy / size * r]
    };
    let round_corner = |i: isize| {
        let r = radius.min(length(wrap(i - 1) as isize) / 2.0).min(length(i) / 2.0);
        (toward(i, i - 1, r), toward(i, i + 1, r))
    };
    let mut path = BezPath::new();
    let line = |path: &mut BezPath, samples: &mut Vec<[f64; 2]>, from: [f64; 2], to: [f64; 2]| {
        let steps = (((to[0] - from[0]).hypot(to[1] - from[1]) / 3.0).ceil() as usize).max(1);
        sample(samples, steps, &|t| [from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t]);
        path.line_to((to[0], to[1]));
    };
    let quad = |path: &mut BezPath, samples: &mut Vec<[f64; 2]>, from: [f64; 2], control: [f64; 2], to: [f64; 2]| {
        let steps = ((((control[0] - from[0]).hypot(control[1] - from[1]) + (to[0] - control[0]).hypot(to[1] - control[1])) / 3.0).ceil()
            as usize)
            .max(4);
        sample(samples, steps, &|t| {
            let u = 1.0 - t;
            [u * u * from[0] + 2.0 * u * t * control[0] + t * t * to[0], u * u * from[1] + 2.0 * u * t * control[1] + t * t * to[1]]
        });
        path.quad_to((control[0], control[1]), (to[0], to[1]));
    };
    if count == 0 {
        return Drawn { path, samples };
    }
    let first = if closed { corner.iter().position(|c| *c) } else { Some(0) };
    let Some(first) = first else {
        // A closed curve without corners: midpoint quadratics all the way round.
        let mut at = middle(0);
        path.move_to((at[0], at[1]));
        for i in 1..=count as isize {
            quad(&mut path, &mut samples, at, point(i), middle(i));
            at = middle(i);
        }
        samples.pop();
        path.close_path();
        return Drawn { path, samples };
    };
    let mut at = if closed { round_corner(first as isize).1 } else { point(first as isize) };
    path.move_to((at[0], at[1]));
    if !closed {
        samples.push(at);
    }
    for k in 0..segments {
        let i = wrap((first + k) as isize);
        let j = if closed { wrap(i as isize + 1) } else { i + 1 };
        if !corner[j] {
            if corner[i] {
                line(&mut path, &mut samples, at, middle(i as isize));
                at = middle(i as isize);
            }
            quad(&mut path, &mut samples, at, point(j as isize), middle(j as isize));
            at = middle(j as isize);
        } else if end(j) {
            line(&mut path, &mut samples, at, point(j as isize));
            at = point(j as isize);
        } else {
            let (into, out) = round_corner(j as isize);
            line(&mut path, &mut samples, at, into);
            quad(&mut path, &mut samples, into, point(j as isize), out);
            at = out;
        }
    }
    if closed {
        samples.pop();
        path.close_path();
    }
    Drawn { path, samples }
}

/// The solid line as ink rather than a ruled stroke: a band whose inner edge follows the drawn
/// line at half the stroke width, so the shape stays true, while its outer edge swells by up to
/// half a width more and eases back along the way, so the thickness varies. Open lines have no
/// inside: they swell evenly on both sides, with round ends. Seeded, so it never shimmers.
fn inked(samples: &[[f64; 2]], closed: bool, width: f64, seed: &str) -> BezPath {
    let count = samples.len();
    if count < 2 {
        return BezPath::new();
    }
    let mut next = Random::new(&format!("{seed}:ink"));
    let (half, extra) = (width / 2.0, width * 0.5);
    let mut along = vec![0.0];
    for i in 1..count {
        along.push(along[i - 1] + (samples[i][0] - samples[i - 1][0]).hypot(samples[i][1] - samples[i - 1][1]));
    }
    let raw_total = if closed {
        along[count - 1] + (samples[0][0] - samples[count - 1][0]).hypot(samples[0][1] - samples[count - 1][1])
    } else {
        along[count - 1]
    };
    let total = if raw_total != 0.0 { raw_total } else { 1.0 };
    let knots = if closed { (crate::model::js_round(total / 70.0) as usize).max(3) } else { ((total / 70.0).ceil() as usize + 1).max(2) };
    let values: Vec<f64> = (0..knots).map(|_| next.next()).collect();
    let swell = |i: usize| {
        let u = along[i] / total * if closed { knots as f64 } else { (knots - 1) as f64 };
        let k = u.floor();
        let f = (1.0 - (std::f64::consts::PI * (u - k)).cos()) / 2.0;
        let k = k as usize;
        values[k % knots] + (values[(k + 1) % knots] - values[k % knots]) * f
    };
    let normal = |i: usize| {
        let p = samples[if closed { (i + count - 1) % count } else { i.saturating_sub(1) }];
        let q = samples[if closed { (i + 1) % count } else { (i + 1).min(count - 1) }];
        let (tx, ty) = (q[0] - p[0], q[1] - p[1]);
        let size = {
            let s = tx.hypot(ty);
            if s != 0.0 { s } else { 1.0 }
        };
        [-ty / size, tx / size]
    };
    let mut path = BezPath::new();
    if closed {
        // Outward is the side the rightmost point's normal faces.
        let mut right = 0;
        for i in 1..count {
            if samples[i][0] > samples[right][0] {
                right = i;
            }
        }
        let sign = if normal(right)[0] >= 0.0 { 1.0 } else { -1.0 };
        let mut outer = Vec::with_capacity(count);
        let mut inner = Vec::with_capacity(count);
        for i in 0..count {
            let ([nx, ny], [x, y], out) = (normal(i), samples[i], half + extra * swell(i));
            outer.push([x + nx * sign * out, y + ny * sign * out]);
            inner.push([x - nx * sign * half, y - ny * sign * half]);
        }
        inner.reverse();
        // Opposite windings leave the inside open under the nonzero rule.
        smooth_closed_into(&mut path, &outer);
        smooth_closed_into(&mut path, &inner);
        return path;
    }
    let mut left = Vec::with_capacity(count);
    let mut right = Vec::with_capacity(count);
    let mut radius = Vec::with_capacity(count);
    for i in 0..count {
        let ([nx, ny], [x, y]) = (normal(i), samples[i]);
        let r = half + extra * swell(i) / 2.0;
        left.push([x + nx * r, y + ny * r]);
        right.push([x - nx * r, y - ny * r]);
        radius.push(r);
    }
    let cap = |i: usize, forward: f64| {
        let ([nx, ny], [x, y]) = (normal(i), samples[i]);
        let (tx, ty) = (ny * forward, -nx * forward);
        (1..6)
            .map(|k| {
                let angle = std::f64::consts::PI * k as f64 / 6.0;
                let (a, b) = (angle.cos() * forward, angle.sin());
                [x + (nx * a + tx * b) * radius[i], y + (ny * a + ty * b) * radius[i]]
            })
            .collect::<Vec<_>>()
    };
    let mut ring = left;
    ring.extend(cap(count - 1, 1.0));
    right.reverse();
    ring.extend(right);
    ring.extend(cap(0, -1.0));
    smooth_closed(&ring)
}

fn extent_of(points: &[f64], stride: usize) -> [f64; 4] {
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for point in points.chunks(stride) {
        min_x = min_x.min(point[0]);
        max_x = max_x.max(point[0]);
        min_y = min_y.min(point[1]);
        max_y = max_y.max(point[1]);
    }
    [min_x, min_y, max_x - min_x, max_y - min_y]
}

fn dash_array(dash: DrawDash, width: f64) -> Option<Vec<f64>> {
    match dash {
        DrawDash::Dashed => Some(vec![width * 2.6, width * 2.4]),
        DrawDash::Dotted => Some(vec![0.01, width * 2.3]),
        DrawDash::Draw => None,
    }
}

/// Solid lines are inked bands; dashed and dotted are even strokes along the same line.
fn line_op(drawn: Drawn, closed: bool, dash: DrawDash, width: f64, color: Rgba, seed: &str) -> PaintOp {
    match dash {
        DrawDash::Draw => fill_op(inked(&drawn.samples, closed, width, seed), color, 1.0),
        _ => stroke_op(drawn.path, color, width, dash_array(dash, width)),
    }
}

fn outline_op(points: &[f64], closed: bool, dash: DrawDash, width: f64, color: Rgba, seed: &str, extent: f64) -> PaintOp {
    line_op(drawn_path(points, closed, width, seed, extent), closed, dash, width, color, seed)
}

fn fill_ops(path: &BezPath, fill: DrawFill, color: Rgba, palette: &Palette, bounds: [f64; 4]) -> Vec<PaintOp> {
    match fill {
        DrawFill::None => Vec::new(),
        DrawFill::Pattern => vec![PaintOp::Path(PathOp {
            path: Arc::new(path.clone()),
            fill: Some(color),
            stroke: None,
            width: 0.0,
            dash: None,
            alpha: palette.semi * 0.5,
            hatch: Some(Hatch { color, bounds }),
            text: false,
        })],
        DrawFill::Semi => vec![fill_op(path.clone(), color, palette.semi)],
        DrawFill::Solid => vec![fill_op(path.clone(), color, 1.0)],
    }
}

// ── Markdown text ─────────────────────────────────────────────────────

struct Background {
    kind: u16,
    x: f64,
    end: f64,
    top: f64,
    bottom: f64,
    spread: f64,
    radius: f64,
}

fn decoration(path: BezPath, tint: Rgba, alpha: f64) -> PaintOp {
    PaintOp::Path(PathOp { path: Arc::new(path), fill: Some(tint), stroke: None, width: 0.0, dash: None, alpha, hatch: None, text: true })
}

/// Markdown text as runs between decoration paths: backgrounds (code, highlights, tags, quote
/// bars) paint beneath it, lines and markers above. Colors derive from the text color, so
/// formatting reads on any fill and follows the shape's color, as its plain text does.
#[allow(clippy::too_many_arguments)]
fn text_ops(
    text: &str,
    font: DrawFont,
    pixels: f64,
    bounds: Rect,
    align: TextAlign,
    vertical_align: TextAlign,
    color: Rgba,
    wrap: bool,
    backdrop: Rgba,
) -> Vec<PaintOp> {
    if text.is_empty() {
        return Vec::new();
    }
    let family = family(font);
    let layout = layout_markdown(text, family, pixels, wrap.then(|| bounds.w.max(1.0)));
    let top = match vertical_align {
        TextAlign::Start => bounds.y,
        TextAlign::End => bounds.y + bounds.h - layout.height,
        TextAlign::Middle => bounds.y + (bounds.h - layout.height) / 2.0,
    };
    let (mut under, mut over, mut runs, mut spots) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let hair = (pixels / 16.0).max(1.0);
    let (muted, faint) = (0.6, 0.35);
    let error = Rgba::parse(MATH_ERROR_COLOR).expect("color");
    for block in &layout.blocks {
        let y = top + block.y;
        let line = &block.line;
        let available = bounds.w - block.left - block.right;
        if line.code {
            under.push(decoration(round_rect(bounds.w, block.h, 0.0, bounds.x, y), color, 0.12));
        }
        if line.quote {
            under.push(decoration(round_rect(pixels * m::QUOTE_BAR, block.h, 0.0, bounds.x, y), color, faint));
        }
        // A rule sits where CSS's vertical-align: middle puts it: half an x-height above the baseline.
        if line.rule {
            let baseline = block.rows.first().map_or(block.h / 2.0, |row| row.baseline);
            over.push(decoration(
                round_rect(available.max(0.0), hair, 0.0, bounds.x + block.left, y + baseline - block.metrics.x_height / 2.0 - hair / 2.0),
                color,
                faint,
            ));
        }
        for (index, row) in block.rows.iter().enumerate() {
            // Display math centers, as KaTeX's display mode does in notes.
            let dx = bounds.x
                + block.left
                + if align == TextAlign::Middle || row.display {
                    (available - row.width) / 2.0
                } else if align == TextAlign::End {
                    available - row.width
                } else {
                    0.0
                };
            let baseline = y + row.baseline;
            if index == 0 && line.list.as_ref().is_some_and(|list| list.marker.is_some()) {
                marker_ops(block, family, pixels, dx, baseline, color, backdrop, &mut runs, &mut over, &mut spots);
            }
            // The field's CSS: rounded backgrounds, widened by a box-shadow spread that doesn't move text.
            let mut background: Option<Background> = None;
            let flush = |background: &mut Option<Background>, under: &mut Vec<PaintOp>| {
                if let Some(b) = background.take() {
                    let tint = if b.kind == HIGHLIGHT { Rgba::rgb(0xd6, 0xb9, 0x4a) } else { color };
                    let alpha = if b.kind == HIGHLIGHT {
                        0.25
                    } else if b.kind == CODE {
                        0.12
                    } else {
                        0.14
                    };
                    under.push(decoration(
                        round_rect(
                            b.end - b.x + b.spread * 2.0,
                            b.bottom - b.top + b.spread * 2.0,
                            b.radius + b.spread,
                            b.x - b.spread,
                            b.top - b.spread,
                        ),
                        tint,
                        alpha,
                    ));
                }
            };
            for piece in &row.pieces {
                let x = dx + piece.x;
                let metrics = canvas_core::text::metrics(piece.font.face, piece.font.size);
                let alpha = if piece.flags & MUTED != 0 { muted } else { 1.0 };
                if let Some(math) = &piece.math {
                    // A formula paints as its outlines (and any fallback text), in the text color unless TeX colored it.
                    let scale = piece.size / 1000.0;
                    let place = Affine::translate((x, baseline)) * Affine::scale(scale);
                    for part in &math.parts {
                        let tint = part.color.as_deref().and_then(Rgba::parse).unwrap_or(color);
                        let path = place * part.path.clone();
                        over.push(match part.stroke {
                            Some(width) => PaintOp::Path(PathOp {
                                path: Arc::new(path),
                                fill: None,
                                stroke: Some(tint),
                                width: width * scale,
                                dash: None,
                                alpha,
                                hatch: None,
                                text: true,
                            }),
                            None => decoration(path, tint, alpha),
                        });
                    }
                    for item in &math.texts {
                        runs.push(TextRun {
                            text: item.text.clone(),
                            x: x + item.x * scale,
                            y: baseline + item.y * scale,
                            font: Font { face: item.face, size: crate::model::round(item.size * scale) },
                            color: item.color.as_deref().and_then(Rgba::parse).unwrap_or(color),
                            alpha,
                        });
                    }
                    continue;
                }
                if !piece.text.trim().is_empty() {
                    runs.push(TextRun {
                        text: piece.text.clone(),
                        x,
                        y: baseline,
                        font: piece.font,
                        color: if piece.flags & MATH_ERROR != 0 { error } else { color },
                        alpha,
                    });
                }
                // Inline code, tags and highlights tint their text's content area; the tint may spread past it without moving text.
                let kind = if piece.flags & CODE != 0 {
                    CODE
                } else if piece.flags & TAG != 0 {
                    TAG
                } else if piece.flags & HIGHLIGHT != 0 {
                    HIGHLIGHT
                } else {
                    0
                };
                if background.as_ref().is_some_and(|b| kind != b.kind || (b.end - x).abs() > 0.5) {
                    flush(&mut background, &mut under);
                }
                if kind != 0 {
                    let size = if kind == CODE { piece.size } else { pixels };
                    let spread = size
                        * if kind == CODE {
                            0.12
                        } else if kind == TAG {
                            0.08
                        } else {
                            0.0
                        };
                    match background.as_mut() {
                        Some(b) => b.end = x + piece.w,
                        None => {
                            background = Some(Background {
                                kind,
                                x,
                                end: x + piece.w,
                                top: baseline - metrics.ascent,
                                bottom: baseline + metrics.descent,
                                spread,
                                radius: size * if kind == HIGHLIGHT { 0.125 } else { 0.2 },
                            })
                        }
                    }
                }
                if piece.flags & LINK != 0 && !piece.text.trim().is_empty() {
                    over.push(decoration(round_rect(piece.w, hair, 0.0, x, baseline + pixels * 0.12), color, 1.0));
                }
                if piece.flags & STRIKE != 0 && !piece.text.trim().is_empty() {
                    over.push(decoration(round_rect(piece.w, hair, 0.0, x, baseline - metrics.x_height / 2.0 - hair / 2.0), color, muted));
                }
                if let Some(target) = &piece.target {
                    spots.push(TextSpot { x, y: y + row.y, w: piece.w, h: row.h, target: Some(target.clone()), task: None });
                }
            }
            flush(&mut background, &mut under);
        }
    }
    let mut ops = under;
    ops.push(PaintOp::Text { runs, spots });
    ops.extend(over);
    ops
}

/// List markers hang left of the first row: a bullet dot, the item number, or a task checkbox.
#[allow(clippy::too_many_arguments)]
fn marker_ops(
    block: &Block,
    family: Family,
    pixels: f64,
    text_x: f64,
    baseline: f64,
    color: Rgba,
    backdrop: Rgba,
    runs: &mut Vec<TextRun>,
    ops: &mut Vec<PaintOp>,
    spots: &mut Vec<TextSpot>,
) {
    let list = block.line.list.as_ref().expect("a list line");
    let marker = list.marker.as_ref().expect("a marker");
    let x = text_x - list.width * pixels / 16.0;
    let middle = baseline - block.metrics.x_height / 2.0;
    match marker {
        Marker::Bullet => {
            let r = pixels * m::BULLET / 2.0;
            ops.push(decoration(circle(x + pixels * m::BULLET_INSET + r, middle, r), color, 0.6));
        }
        Marker::Number(text) => {
            runs.push(TextRun { text: text.clone(), x, y: baseline, font: markdown_font(family, pixels, 0), color, alpha: 0.6 })
        }
        Marker::Task { checked, at } => {
            let size = pixels * m::BOX;
            let top = middle - size / 2.0;
            let hair = (pixels / 16.0).max(1.0);
            let radius = size / 4.0;
            if *checked {
                // The note editor's check glyph: a 24-unit path in the middle three quarters of the box.
                let unit = size * 0.75 / 24.0;
                let point = |px: f64, py: f64| (x + size / 8.0 + px * unit, top + size / 8.0 + py * unit);
                ops.push(decoration(round_rect(size, size, radius, x, top), color, 1.0));
                let mut tick = BezPath::new();
                tick.move_to(point(20.0, 6.0));
                tick.line_to(point(9.0, 17.0));
                tick.line_to(point(4.0, 12.0));
                ops.push(PaintOp::Path(PathOp {
                    path: Arc::new(tick),
                    fill: None,
                    stroke: Some(backdrop),
                    width: unit * 3.0,
                    dash: None,
                    alpha: 1.0,
                    hatch: None,
                    text: true,
                }));
            } else {
                ops.push(PaintOp::Path(PathOp {
                    path: Arc::new(round_rect(size - hair, size - hair, radius, x + hair / 2.0, top + hair / 2.0)),
                    fill: None,
                    stroke: Some(color),
                    width: hair,
                    dash: None,
                    alpha: 0.6,
                    hatch: None,
                    text: true,
                }));
            }
            // A little slack around the box makes it easier to hit.
            spots.push(TextSpot {
                x: x - hair * 2.0,
                y: top - hair * 2.0,
                w: size + hair * 4.0,
                h: size + hair * 4.0,
                target: None,
                task: Some(*at),
            });
        }
    }
}

// ── Shapes ────────────────────────────────────────────────────────────

#[allow(clippy::too_many_arguments)]
fn head(kind: Arrowhead, x: f64, y: f64, angle: f64, size: f64, width: f64, color: Rgba, background: Rgba) -> Vec<PaintOp> {
    let at = |distance: f64, spread: f64| (x - (angle + spread).cos() * distance, y - (angle + spread).sin() * distance);
    let both = |path: BezPath| {
        PaintOp::Path(PathOp {
            path: Arc::new(path),
            fill: Some(color),
            stroke: Some(color),
            width,
            dash: None,
            alpha: 1.0,
            hatch: None,
            text: false,
        })
    };
    match kind {
        Arrowhead::None => Vec::new(),
        Arrowhead::Arrow => {
            let (a, b) = (at(size, 0.45), at(size, -0.45));
            let mut path = BezPath::new();
            path.move_to(a);
            path.line_to((x, y));
            path.line_to(b);
            vec![stroke_op(path, color, width, None)]
        }
        Arrowhead::Triangle => {
            let (a, b) = (at(size, 0.45), at(size, -0.45));
            let mut path = BezPath::new();
            path.move_to(a);
            path.line_to((x, y));
            path.line_to(b);
            path.close_path();
            vec![both(path)]
        }
        Arrowhead::Diamond => {
            let (a, b, c) = (at(size * 0.55, 0.6), at(size * 1.1, 0.0), at(size * 0.55, -0.6));
            let mut path = BezPath::new();
            path.move_to((x, y));
            path.line_to(a);
            path.line_to(b);
            path.line_to(c);
            path.close_path();
            vec![both(path)]
        }
        Arrowhead::Square => {
            let r = size * 0.3;
            let (cx, cy) = at(r, 0.0);
            vec![fill_op(polygon_path(&[cx - r, cy - r, cx + r, cy - r, cx + r, cy + r, cx - r, cy + r], true), color, 1.0)]
        }
        Arrowhead::Dot => {
            let r = (width * 1.2).max(size * 0.22);
            let (cx, cy) = at(r * 0.6, 0.0);
            vec![PaintOp::Path(PathOp {
                path: Arc::new(circle(cx, cy, r)),
                fill: Some(color),
                stroke: Some(background),
                width: width * 0.4,
                dash: None,
                alpha: 1.0,
                hatch: None,
                text: false,
            })]
        }
        Arrowhead::Bar => {
            let (a, b) = (at(size * 0.45, std::f64::consts::FRAC_PI_2), at(size * 0.45, -std::f64::consts::FRAC_PI_2));
            let mut path = BezPath::new();
            path.move_to(a);
            path.line_to(b);
            vec![stroke_op(path, color, width, None)]
        }
    }
}

fn freehand_input(points: &[f64]) -> Vec<[f64; 3]> {
    points.chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect()
}

/// The ink of a freehand stroke (perfect-freehand's outline), for the canvas's live stroke too.
pub fn ink_outline(points: &[f64], size: crate::model::DrawSize, pen: bool, highlight: bool) -> BezPath {
    let input = freehand_input(points);
    let options = if highlight {
        StrokeOptions {
            size: highlight_diameter(size),
            thinning: 0.0,
            smoothing: 0.6,
            streamline: 0.5,
            simulate_pressure: false,
            last: true,
            ..StrokeOptions::default()
        }
    } else {
        StrokeOptions {
            size: ink_diameter(size),
            thinning: if pen { 0.62 } else { 0.5 },
            smoothing: 0.62,
            streamline: 0.4,
            simulate_pressure: !pen,
            last: true,
            ..StrokeOptions::default()
        }
    };
    smooth_closed(&get_stroke(&input, &options))
}

fn ops_for(shape: &Shape, palette: &'static Palette) -> Vec<PaintOp> {
    let color = css(palette.ink(shape.color));
    let background = css(palette.background);
    match &shape.kind {
        ShapeKind::Highlight { points, pen } => {
            vec![fill_op(ink_outline(points, shape.size, *pen, true), css(palette.highlight(shape.color)), 0.42)]
        }
        ShapeKind::Draw { points, pen, closed } => {
            let pairs: Vec<f64> = points.chunks_exact(3).flat_map(|p| [p[0], p[1]]).collect();
            let mut ops =
                if *closed { fill_ops(&polygon_path(&pairs, true), shape.fill, color, palette, extent_of(points, 3)) } else { Vec::new() };
            if shape.dash == DrawDash::Draw {
                ops.push(fill_op(ink_outline(points, shape.size, *pen, false), color, 1.0));
            } else {
                let width = ink_diameter(shape.size) * 0.62;
                ops.push(stroke_op(polygon_path(&pairs, false), color, width, dash_array(shape.dash, width)));
            }
            ops
        }
        ShapeKind::Geo { geo, w, h, label, font, align, vertical_align } => {
            let width = stroke_width(shape.size);
            let polygon = geo_polygon(*geo, *w, *h);
            // The fill follows the drawn outline, so nudged corners stay filled.
            let outline = drawn_path(&polygon, true, width, &shape.id, w.min(*h));
            let mut ops = fill_ops(&outline.path, shape.fill, color, palette, [0.0, 0.0, *w, *h]);
            ops.push(line_op(outline, true, shape.dash, width, color, &shape.id));
            if *geo == GeoKind::XBox {
                ops.push(outline_op(&[0.0, 0.0, *w, *h], false, shape.dash, width, color, &format!("{}a", shape.id), f64::INFINITY));
                ops.push(outline_op(&[*w, 0.0, 0.0, *h], false, shape.dash, width, color, &format!("{}b", shape.id), f64::INFINITY));
            }
            if *geo == GeoKind::CheckBox {
                let s = w.min(*h);
                let points = [w / 2.0 - s * 0.25, h / 2.0, w / 2.0 - s * 0.05, h / 2.0 + s * 0.2, w / 2.0 + s * 0.28, h / 2.0 - s * 0.22];
                ops.push(outline_op(&points, false, shape.dash, width, color, &format!("{}c", shape.id), f64::INFINITY));
            }
            // Labels use the default ink (tldraw's labelColor), dark on solid fills.
            let solid = shape.fill == DrawFill::Solid;
            let ink = if solid { background } else { css(palette.ink(crate::model::DrawColor::Black)) };
            ops.extend(text_ops(
                label,
                *font,
                font_pixels(shape.size, 1.0),
                label_box(shape).expect("label box"),
                *align,
                *vertical_align,
                ink,
                true,
                if solid { color } else { background },
            ));
            ops
        }
        ShapeKind::Arrow { dx, dy, bend, start_head, end_head, label, font, .. } => {
            let width = stroke_width(shape.size);
            let (points, _) = arrow_curve(*dx, *dy, *bend);
            let size = arrowhead_size(shape.size, dx.hypot(*dy));
            let mut ops = vec![outline_op(&points, false, shape.dash, width, color, &shape.id, f64::INFINITY)];
            let n = points.len();
            if n >= 4 {
                let end_angle = (points[n - 1] - points[n - 3]).atan2(points[n - 2] - points[n - 4]);
                let start_angle = (points[1] - points[3]).atan2(points[0] - points[2]);
                ops.extend(head(*end_head, *dx, *dy, end_angle, size, width, color, background));
                ops.extend(head(*start_head, 0.0, 0.0, start_angle, size, width, color, background));
            }
            // The label knocks the line out behind it.
            if let Some(label_rect) = label_box(shape) {
                ops.push(fill_op(round_rect(label_rect.w, label_rect.h, 4.0, label_rect.x, label_rect.y), background, 1.0));
                ops.extend(text_ops(
                    label,
                    *font,
                    font_pixels(shape.size, 1.0),
                    label_rect,
                    TextAlign::Middle,
                    TextAlign::Middle,
                    css(palette.ink(crate::model::DrawColor::Black)),
                    true,
                    background,
                ));
            }
            ops
        }
        ShapeKind::Line { points, spline } => {
            let width = stroke_width(shape.size);
            vec![outline_op(&line_samples(points, *spline), false, shape.dash, width, color, &shape.id, f64::INFINITY)]
        }
        ShapeKind::Text { text, w, h, font, align, auto_size, scale } => text_ops(
            text,
            *font,
            font_pixels(shape.size, *scale),
            Rect { x: 0.0, y: 0.0, w: *w, h: *h },
            *align,
            TextAlign::Start,
            color,
            !auto_size,
            background,
        ),
        ShapeKind::Note { text, w, h, font, align, vertical_align, scale } => {
            let radius = 6.0 * scale;
            let mut ops = vec![
                fill_op(round_rect(*w, *h, radius, 0.0, 3.0 * scale), Rgba::BLACK, 0.28),
                fill_op(round_rect(*w, *h, radius, 0.0, 0.0), css(palette.note(shape.color)), 1.0),
            ];
            ops.extend(text_ops(
                text,
                *font,
                font_pixels(shape.size, *scale),
                label_box(shape).expect("label box"),
                *align,
                *vertical_align,
                css(palette.note_text),
                true,
                css(palette.note(shape.color)),
            ));
            ops
        }
        ShapeKind::Frame { w, h, name } => {
            // Frame names are titles, not Markdown.
            let title = label_box(shape).expect("label box");
            let font = css_font(Family::Sans, FRAME_TITLE);
            let metrics = canvas_core::text::metrics(font.face, font.size);
            let line = FRAME_TITLE * LINE_HEIGHT;
            vec![
                PaintOp::Path(PathOp {
                    path: Arc::new(polygon_path(&[0.0, 0.0, *w, 0.0, *w, *h, 0.0, *h], true)),
                    fill: Some(css(palette.frame_fill)),
                    stroke: Some(css(palette.frame)),
                    width: 1.0,
                    dash: None,
                    alpha: 1.0,
                    hatch: None,
                    text: false,
                }),
                PaintOp::Text {
                    runs: vec![TextRun {
                        text: if name.is_empty() { "Frame".into() } else { name.clone() },
                        x: title.x + 2.0,
                        y: title.y + 2.0 + (line - metrics.ascent - metrics.descent) / 2.0 + metrics.ascent,
                        font,
                        color: css(palette.frame),
                        alpha: 1.0,
                    }],
                    spots: Vec::new(),
                },
            ]
        }
        ShapeKind::Image { w, h, src } => vec![PaintOp::Image { src: src.clone(), x: 0.0, y: 0.0, w: *w, h: *h }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_matches_the_typescript() {
        // `random(seed)()` in node.
        let mut r = Random::new("s1");
        assert_eq!([r.next(), r.next(), r.next()], [0.2541439088527113, 0.9939423422329128, 0.9733732666354626]);
        let mut r = Random::new("日x:ink");
        assert_eq!([r.next(), r.next()], [0.8994129921775311, 0.8797900839708745]);
    }

    #[test]
    fn the_inner_edge_stays_true_while_the_outer_edge_swells() {
        // tests/drawings.test.ts "inks the one solid stroke".
        let square = [0.0, 0.0, 200.0, 0.0, 200.0, 200.0, 0.0, 200.0];
        let drawn = drawn_path(&square, true, 3.5, "geo", 200.0);
        let band = inked(&drawn.samples, true, 3.5, "geo");
        let bounds = band.bounding_box();
        assert!(bounds.x0 < -1.0 && bounds.x0 > -3.5 * 1.6 - 1.0, "{bounds:?}");
        assert!(bounds.x1 > 201.0 && bounds.x1 < 200.0 + 3.5 * 1.6 + 1.0, "{bounds:?}");
        // Corners stay within a fifth of a stroke width of true.
        let first = drawn.samples[0];
        assert!(first[1].abs() <= 3.5 * 0.2 + 1e-9 || first[0].abs() <= 3.5 * 0.2 + 1e-9 + 3.5 * 1.6);
    }
}
