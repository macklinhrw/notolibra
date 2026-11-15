//! Rotation-aware geometry (`src/drawings/geometry.ts`). A shape's local frame
//! has its origin at x/y and is rotated by `rotation` about that origin (as in
//! tldraw). Generic box and segment math is `canvas_core::geom`.

use crate::layout::{LABEL_PADDING, font_pixels, layout_markdown, layout_text, measure_text_shape};
use crate::model::{DrawFill, DrawSize, GeoKind, NOTE_SIZE, Shape, ShapeKind, Spline, round, stroke_width};
pub use canvas_core::geom::normalize_angle;
use canvas_core::geom::{
    Point, Rect, bounds_of, box_from_points, contains, crosses, expand, js_hypot, js_max, js_min, overlaps, point_in_polygon, rotate_point,
    segment_distance, segments_distance, union,
};
use canvas_core::text::Family;
use std::f64::consts::PI;

pub fn ink_diameter(size: DrawSize) -> f64 {
    stroke_width(size) * 1.75
}
pub fn highlight_diameter(size: DrawSize) -> f64 {
    stroke_width(size) * 6.0 + 8.0
}
pub fn arrowhead_size(size: DrawSize, length: f64) -> f64 {
    (length / 2.5).min(10.0 + stroke_width(size) * 2.4)
}
pub const FRAME_TITLE: f64 = 14.0;

pub fn to_page(shape: &Shape, x: f64, y: f64) -> Point {
    if shape.rotation != 0.0 {
        let (sin, cos) = shape.rotation.sin_cos();
        Point { x: shape.x + x * cos - y * sin, y: shape.y + x * sin + y * cos }
    } else {
        Point { x: shape.x + x, y: shape.y + y }
    }
}
pub fn to_local(shape: &Shape, point: Point) -> Point {
    canvas_core::geom::rotate_point(Point { x: point.x - shape.x, y: point.y - shape.y }, -shape.rotation, Point { x: 0.0, y: 0.0 })
}

// ── Local geometry per shape ──────────────────────────────────────────

fn regular(sides: usize, w: f64, h: f64, offset: f64) -> Vec<f64> {
    let mut points = Vec::with_capacity(sides * 2);
    for i in 0..sides {
        let angle = offset + i as f64 / sides as f64 * PI * 2.0;
        points.extend([w / 2.0 + angle.cos() * w / 2.0, h / 2.0 + angle.sin() * h / 2.0]);
    }
    points
}

/// Outline polygon of a geo kind in a w×h box, shared by painting, hit tests and arrow clipping.
pub fn geo_polygon(kind: GeoKind, w: f64, h: f64) -> Vec<f64> {
    use GeoKind::*;
    match kind {
        Rectangle | XBox | CheckBox => vec![0.0, 0.0, w, 0.0, w, h, 0.0, h],
        Ellipse => regular(64, w, h, 0.0),
        Triangle => vec![w / 2.0, 0.0, w, h, 0.0, h],
        Diamond => vec![w / 2.0, 0.0, w, h / 2.0, w / 2.0, h, 0.0, h / 2.0],
        Pentagon => regular(5, w, h, -PI / 2.0),
        Hexagon => regular(6, w, h, 0.0),
        Octagon => regular(8, w, h, PI / 8.0),
        Rhombus => vec![w * 0.25, 0.0, w, 0.0, w * 0.75, h, 0.0, h],
        Trapezoid => vec![w * 0.2, 0.0, w * 0.8, 0.0, w, h, 0.0, h],
        Star => {
            let mut points = Vec::with_capacity(20);
            for i in 0..10 {
                let angle = -PI / 2.0 + i as f64 * PI / 5.0;
                let r = if i % 2 == 1 { 0.42 } else { 1.0 };
                points.extend([w / 2.0 + angle.cos() * w / 2.0 * r, h / 2.0 + angle.sin() * h / 2.0 * r]);
            }
            points
        }
        Oval => {
            let horizontal = w >= h;
            let r = w.min(h) / 2.0;
            let mut points = Vec::with_capacity(100);
            for i in 0..=24 {
                let a = -PI / 2.0 + i as f64 / 24.0 * PI;
                points.extend([
                    if horizontal { w - r + a.cos() * r } else { w / 2.0 + a.cos() * w / 2.0 },
                    if horizontal { h / 2.0 + a.sin() * h / 2.0 } else { h - r + a.sin() * r },
                ]);
            }
            for i in 0..=24 {
                let a = PI / 2.0 + i as f64 / 24.0 * PI;
                points.extend([
                    if horizontal { r + a.cos() * r } else { w / 2.0 + a.cos() * w / 2.0 },
                    if horizontal { h / 2.0 + a.sin() * h / 2.0 } else { r + a.sin() * r },
                ]);
            }
            if horizontal || w != h { points } else { regular(48, w, h, 0.0) }
        }
        Cloud => {
            let (steps, bumps) = (96, 7.0);
            let mut points = Vec::with_capacity(steps * 2);
            for i in 0..steps {
                let a = i as f64 / steps as f64 * PI * 2.0;
                let r = 0.86 + 0.14 * (a * bumps / 2.0 + 0.3).sin().abs();
                points.extend([w / 2.0 + a.cos() * w / 2.0 * r, h / 2.0 + a.sin() * h / 2.0 * r]);
            }
            points
        }
        Heart => {
            let steps = 64;
            let mut points = Vec::with_capacity(steps * 2);
            for i in 0..steps {
                let t = i as f64 / steps as f64 * PI * 2.0;
                let x = 16.0 * t.sin().powi(3);
                let y = -(13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos());
                points.extend([w / 2.0 + x / 34.0 * w, h * 0.42 + y / 30.5 * h]);
            }
            points
        }
        ArrowRight => vec![0.0, h * 0.25, w * 0.6, h * 0.25, w * 0.6, 0.0, w, h / 2.0, w * 0.6, h, w * 0.6, h * 0.75, 0.0, h * 0.75],
        ArrowLeft => vec![w, h * 0.25, w * 0.4, h * 0.25, w * 0.4, 0.0, 0.0, h / 2.0, w * 0.4, h, w * 0.4, h * 0.75, w, h * 0.75],
        ArrowDown => vec![w * 0.25, 0.0, w * 0.75, 0.0, w * 0.75, h * 0.6, w, h * 0.6, w / 2.0, h, 0.0, h * 0.6, w * 0.25, h * 0.6],
        ArrowUp => vec![w * 0.25, h, w * 0.75, h, w * 0.75, h * 0.4, w, h * 0.4, w / 2.0, 0.0, 0.0, h * 0.4, w * 0.25, h * 0.4],
    }
}

/// Arc (or straight) connector samples in the arrow's local frame, and the bend point.
pub fn arrow_curve(dx: f64, dy: f64, bend: f64) -> (Vec<f64>, Point) {
    let length = dx.hypot(dy);
    let (nx, ny) = if length != 0.0 { (dy / length, dx / length) } else { (0.0, 0.0) };
    let mid = Point { x: dx / 2.0 - nx * bend, y: dy / 2.0 + ny * bend };
    if bend.abs() < 0.5 || length < 1.0 {
        return (vec![0.0, 0.0, dx, dy], mid);
    }
    // Circle through start, bend point and end.
    let (ax, ay, bx, by, cx, cy) = (0.0f64, 0.0f64, mid.x, mid.y, dx, dy);
    let d = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
    if d.abs() < 1e-9 {
        return (vec![0.0, 0.0, dx, dy], mid);
    }
    let ux = ((ax * ax + ay * ay) * (by - cy) + (bx * bx + by * by) * (cy - ay) + (cx * cx + cy * cy) * (ay - by)) / d;
    let uy = ((ax * ax + ay * ay) * (cx - bx) + (bx * bx + by * by) * (ax - cx) + (cx * cx + cy * cy) * (bx - ax)) / d;
    let radius = (ax - ux).hypot(ay - uy);
    let (start, through, end) = ((ay - uy).atan2(ax - ux), (by - uy).atan2(bx - ux), (cy - uy).atan2(cx - ux));
    let normalize = |angle: f64| ((angle % (PI * 2.0)) + PI * 2.0) % (PI * 2.0);
    let mut sweep = normalize(end - start);
    if normalize(through - start) > sweep {
        sweep -= PI * 2.0;
    }
    let steps = ((sweep.abs() * radius / 12.0).ceil()).clamp(8.0, 48.0) as usize;
    let mut points = Vec::with_capacity((steps + 1) * 2);
    for i in 0..=steps {
        let angle = start + sweep * i as f64 / steps as f64;
        points.extend([ux + angle.cos() * radius, uy + angle.sin() * radius]);
    }
    (points, mid)
}

/// Line vertices, smoothed through a Catmull-Rom curve when `spline` is cubic.
pub fn line_samples(points: &[f64], spline: Spline) -> Vec<f64> {
    let p = points;
    if spline != Spline::Cubic || p.len() < 6 {
        return p.to_vec();
    }
    let mut out = vec![p[0], p[1]];
    let mut i = 0;
    while i < p.len() - 2 {
        let (x0, y0) = (p[i.saturating_sub(2)], p[(i as isize - 1).max(1) as usize]);
        let (x1, y1, x2, y2) = (p[i], p[i + 1], p[i + 2], p[i + 3]);
        let (x3, y3) = (p[(i + 4).min(p.len() - 2)], p[(i + 5).min(p.len() - 1)]);
        for t in 1..=12 {
            let s = t as f64 / 12.0;
            let (s2, s3) = (s * s, s * s * s);
            out.push(
                0.5 * (2.0 * x1 + (-x0 + x2) * s + (2.0 * x0 - 5.0 * x1 + 4.0 * x2 - x3) * s2 + (-x0 + 3.0 * x1 - 3.0 * x2 + x3) * s3),
            );
            out.push(
                0.5 * (2.0 * y1 + (-y0 + y2) * s + (2.0 * y0 - 5.0 * y1 + 4.0 * y2 - y3) * s2 + (-y0 + 3.0 * y1 - 3.0 * y2 + y3) * s3),
            );
        }
        i += 2;
    }
    out
}

/// Where a shape's text sits, in local coordinates.
pub fn label_box(shape: &Shape) -> Option<Rect> {
    match &shape.kind {
        ShapeKind::Geo { w, h, .. } => {
            Some(Rect { x: LABEL_PADDING, y: LABEL_PADDING, w: (w - LABEL_PADDING * 2.0).max(1.0), h: (h - LABEL_PADDING * 2.0).max(1.0) })
        }
        ShapeKind::Note { w, h, scale, .. } => Some(Rect { x: 16.0 * scale, y: 16.0 * scale, w: w - 32.0 * scale, h: h - 32.0 * scale }),
        ShapeKind::Text { w, h, .. } => Some(Rect { x: 0.0, y: 0.0, w: *w, h: *h }),
        ShapeKind::Arrow { label, dx, dy, bend, font, .. } => {
            if label.is_empty() {
                return None;
            }
            let (_, mid) = arrow_curve(*dx, *dy, *bend);
            let layout = layout_markdown(label, crate::layout::family(*font), font_pixels(shape.size, 1.0), Some(320.0));
            Some(Rect {
                x: mid.x - layout.width / 2.0 - 6.0,
                y: mid.y - layout.height / 2.0 - 3.0,
                w: layout.width + 12.0,
                h: layout.height + 6.0,
            })
        }
        ShapeKind::Frame { w, name, .. } => {
            let width = layout_text(if name.is_empty() { "Frame" } else { name }, Family::Sans, FRAME_TITLE, None).width;
            Some(Rect { x: 0.0, y: -FRAME_TITLE * 1.35 - 6.0, w: w.min(width + 8.0), h: FRAME_TITLE * 1.35 + 4.0 })
        }
        _ => None,
    }
}

/// Minimum height for a geo or note box so its label fits.
pub fn label_height(shape: &Shape) -> f64 {
    let (text, font, note_scale) = match &shape.kind {
        ShapeKind::Geo { label, font, .. } => (label, *font, None),
        ShapeKind::Note { text, font, scale, .. } => (text, *font, Some(*scale)),
        _ => return 0.0,
    };
    if text.is_empty() {
        return 0.0;
    }
    let label = label_box(shape).expect("geo and notes have label boxes");
    let pixels = font_pixels(shape.size, note_scale.unwrap_or(1.0));
    layout_markdown(text, crate::layout::family(font), pixels, Some(label.w)).height
        + note_scale.map_or(LABEL_PADDING * 2.0, |scale| 32.0 * scale)
}

/// A text-bearing shape laid out for its text and the fonts now loaded: free text sizes to its
/// content (or its wrap width), and geo and note boxes grow to fit their labels. Returns `None`
/// when nothing changes.
pub fn fit_shape(shape: &Shape) -> Option<Shape> {
    match &shape.kind {
        ShapeKind::Text { text, w, h, font, auto_size, scale, .. } => {
            let (mw, mh) =
                measure_text_shape(text, crate::layout::family(*font), font_pixels(shape.size, *scale), (!auto_size).then_some(*w));
            let (nw, nh) = (round(mw), round(mh));
            if nw == *w && nh == *h {
                return None;
            }
            let mut next = shape.clone();
            if let ShapeKind::Text { w, h, .. } = &mut next.kind {
                (*w, *h) = (nw, nh);
            }
            Some(next)
        }
        ShapeKind::Geo { h, .. } | ShapeKind::Note { h, .. } => {
            let minimum = label_height(shape).max(if let ShapeKind::Note { scale, .. } = &shape.kind { NOTE_SIZE * scale } else { 0.0 });
            if *h >= minimum {
                return None;
            }
            let mut next = shape.clone();
            if let ShapeKind::Geo { h, .. } | ShapeKind::Note { h, .. } = &mut next.kind {
                *h = round(minimum);
            }
            Some(next)
        }
        _ => None,
    }
}

// ── Outlines and bounds ───────────────────────────────────────────────

/// A shape's outline as flat x, y pairs (`Outline`): what hit tests, the eraser, the marquee
/// and arrow clipping measure. `radius` is how far from the line still counts as on it (half
/// the stroke); `filled` outlines are solid inside.
#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    pub points: Vec<f64>,
    pub closed: bool,
    pub radius: f64,
    pub filled: bool,
}

/// `pointPairs`: x, y, pressure triples to x, y pairs.
fn point_pairs(points: &[f64]) -> Vec<f64> {
    let mut out = Vec::with_capacity(points.len() / 3 * 2);
    for p in points.as_chunks::<3>().0.iter() {
        out.extend([p[0], p[1]]);
    }
    out
}

fn rect_points(w: f64, h: f64) -> Vec<f64> {
    vec![0.0, 0.0, w, 0.0, w, h, 0.0, h]
}

/// Port of `localPolyline`: the outline in the shape's own frame.
pub fn local_polyline(shape: &Shape) -> Outline {
    let half = stroke_width(shape.size) / 2.0;
    let (points, closed, radius, filled) = match &shape.kind {
        ShapeKind::Draw { points, closed, .. } => {
            (point_pairs(points), *closed, ink_diameter(shape.size) / 2.0, *closed && shape.fill != DrawFill::None)
        }
        ShapeKind::Highlight { points, .. } => (point_pairs(points), false, highlight_diameter(shape.size) / 2.0, false),
        ShapeKind::Geo { geo, w, h, .. } => (geo_polygon(*geo, *w, *h), true, half, shape.fill != DrawFill::None),
        ShapeKind::Arrow { dx, dy, bend, .. } => (arrow_curve(*dx, *dy, *bend).0, false, half, false),
        ShapeKind::Line { points, spline } => (line_samples(points, *spline), false, half, false),
        ShapeKind::Frame { w, h, .. } => (rect_points(*w, *h), true, 1.0, false),
        ShapeKind::Text { w, h, .. } | ShapeKind::Note { w, h, .. } | ShapeKind::Image { w, h, .. } => {
            (rect_points(*w, *h), true, 0.0, true)
        }
    };
    Outline { points, closed, radius, filled }
}

/// The w×h box of the shapes that have one (geo, text, notes, frames, images).
pub fn box_size(shape: &Shape) -> Option<(f64, f64)> {
    match &shape.kind {
        ShapeKind::Geo { w, h, .. }
        | ShapeKind::Text { w, h, .. }
        | ShapeKind::Note { w, h, .. }
        | ShapeKind::Frame { w, h, .. }
        | ShapeKind::Image { w, h, .. } => Some((*w, *h)),
        _ => None,
    }
}

/// `boundsOf` over x, y pairs produced one at a time, so page bounds need no point buffer.
/// NaN coordinates fail every comparison and are skipped, as in the TypeScript.
fn bounds_iter(points: impl Iterator<Item = Point>) -> Rect {
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for Point { x, y } in points {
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

/// Port of `localBounds`: the unrotated local extent of the shape's geometry.
pub fn local_bounds(shape: &Shape) -> Rect {
    match (&shape.kind, box_size(shape)) {
        (_, Some((w, h))) => Rect::new(0.0, 0.0, w, h),
        // Ink is measured from its triples directly rather than through an outline copy.
        (ShapeKind::Draw { points, .. } | ShapeKind::Highlight { points, .. }, None) => {
            bounds_iter(points.as_chunks::<3>().0.iter().map(|p| Point::new(p[0], p[1])))
        }
        _ => bounds_of(&local_polyline(shape).points),
    }
}

/// Port of `pageOutline`: the outline in page coordinates. Computed on demand: hit tests
/// reject by [`visual_bounds`] first, so only shapes near the pointer get here.
pub fn page_outline(shape: &Shape) -> Outline {
    let mut outline = local_polyline(shape);
    for pair in outline.points.as_chunks_mut::<2>().0.iter_mut() {
        let point = to_page(shape, pair[0], pair[1]);
        (pair[0], pair[1]) = (point.x, point.y);
    }
    outline
}

fn corners_of(shape: &Shape, b: Rect) -> [Point; 4] {
    [to_page(shape, b.x, b.y), to_page(shape, b.x + b.w, b.y), to_page(shape, b.x + b.w, b.y + b.h), to_page(shape, b.x, b.y + b.h)]
}

/// `union(cornersOf(shape, box).map(point => ({ ...point, w: 0, h: 0 })))`.
fn corner_bounds(shape: &Shape, b: Rect) -> Rect {
    union(corners_of(shape, b).map(|p| Rect::new(p.x, p.y, 0.0, 0.0))).expect("four corners")
}

// Bounds of ink, connectors and frames cost a pass over their points (or a text measurement);
// the TypeScript caches them per immutable record in WeakMaps. Here a shape put into the store
// is `track`ed: its `Arc` allocation is filed by address with a weak reference, and its bounds
// are computed on first use. While the weak reference exists the allocation isn't freed, so no
// other shape can appear at that address; a dead entry (no strong reference left) is a miss.
// Boxes (geo, text, notes, images) are four corner transforms, cheaper than the lookup.

type Measured = [Rect; 2];
type BoundsMap = std::collections::HashMap<usize, (std::sync::Weak<Shape>, Option<Measured>)>;
static BOUNDS: std::sync::LazyLock<std::sync::RwLock<BoundsMap>> = std::sync::LazyLock::new(Default::default);

fn costly(shape: &Shape) -> bool {
    matches!(
        shape.kind,
        ShapeKind::Draw { .. } | ShapeKind::Highlight { .. } | ShapeKind::Line { .. } | ShapeKind::Arrow { .. } | ShapeKind::Frame { .. }
    )
}

/// Files a shape held by the store so [`geometry_bounds`] and [`visual_bounds`] cache its bounds.
pub fn track(shape: &std::sync::Arc<Shape>) {
    if !costly(shape) {
        return;
    }
    let mut map = BOUNDS.write().unwrap_or_else(|e| e.into_inner());
    if map.len() >= 8192 && map.len().is_power_of_two() {
        map.retain(|_, (weak, _)| weak.strong_count() > 0);
    }
    map.insert(std::sync::Arc::as_ptr(shape) as usize, (std::sync::Arc::downgrade(shape), None));
}

/// Both bounds of a tracked shape, computed once; `None` for untracked shapes.
fn measured(shape: &Shape) -> Option<Measured> {
    if !costly(shape) {
        return None;
    }
    let key = shape as *const Shape as usize;
    match BOUNDS.read().unwrap_or_else(|e| e.into_inner()).get(&key) {
        Some((weak, cached)) if weak.strong_count() > 0 => {
            if let Some(cached) = cached {
                return Some(*cached);
            }
        }
        _ => return None,
    }
    let geometry = measure_geometry(shape);
    let bounds = [geometry, visual_around(shape, geometry)];
    if let Some((weak, cached)) = BOUNDS.write().unwrap_or_else(|e| e.into_inner()).get_mut(&key)
        && weak.strong_count() > 0
    {
        *cached = Some(bounds);
    }
    Some(bounds)
}

/// Port of `geometryBounds`: page-space bounds of the geometry, excluding stroke; selection,
/// alignment and snapping use it.
pub fn geometry_bounds(shape: &Shape) -> Rect {
    measured(shape).map_or_else(|| measure_geometry(shape), |b| b[0])
}

/// Port of `visualBounds`: everything the shape paints (stroke, heads, labels), for culling,
/// previews and export.
pub fn visual_bounds(shape: &Shape) -> Rect {
    measured(shape).map_or_else(|| measure_visual(shape), |b| b[1])
}

fn measure_geometry(shape: &Shape) -> Rect {
    match &shape.kind {
        ShapeKind::Draw { points, .. } | ShapeKind::Highlight { points, .. } => {
            bounds_iter(points.as_chunks::<3>().0.iter().map(|p| to_page(shape, p[0], p[1])))
        }
        ShapeKind::Arrow { .. } | ShapeKind::Line { .. } => {
            let outline = local_polyline(shape);
            bounds_iter(outline.points.as_chunks::<2>().0.iter().map(|p| to_page(shape, p[0], p[1])))
        }
        _ => corner_bounds(shape, local_bounds(shape)),
    }
}

fn measure_visual(shape: &Shape) -> Rect {
    visual_around(shape, measure_geometry(shape))
}

/// The visual bounds given the geometry bounds.
fn visual_around(shape: &Shape, geometry: Rect) -> Rect {
    let stroke = stroke_width(shape.size);
    let pad = match &shape.kind {
        ShapeKind::Draw { .. } => ink_diameter(shape.size) / 2.0 + 1.0,
        ShapeKind::Highlight { .. } => highlight_diameter(shape.size) / 2.0 + 1.0,
        // Inked lines swell outward by up to a full stroke width, plus the line's own looseness.
        ShapeKind::Arrow { dx, dy, .. } => js_max(stroke * 1.6 + 3.0, arrowhead_size(shape.size, js_hypot(*dx, *dy)) * 0.8),
        // Text backgrounds (inline code, tags) may spread a little past the text.
        ShapeKind::Text { scale, .. } => js_max(1.0, font_pixels(shape.size, *scale) * 0.12),
        ShapeKind::Image { .. } => 1.0,
        ShapeKind::Note { .. } => 6.0,
        _ => stroke * 1.6 + 3.0,
    };
    let painted = expand(geometry, pad);
    match (&shape.kind, label_box(shape)) {
        (ShapeKind::Arrow { .. } | ShapeKind::Frame { .. }, Some(label)) => {
            union([painted, corner_bounds(shape, label)]).expect("two boxes")
        }
        _ => painted,
    }
}

/// `drawingSummary`'s measure for files without a header line: pass it to
/// [`crate::format::drawing_summary`].
pub fn summary_measure() -> crate::format::Measure<'static> {
    fn array(r: Rect) -> crate::format::Bounds {
        [r.x, r.y, r.w, r.h]
    }
    fn visual(shape: &Shape) -> crate::format::Bounds {
        array(visual_bounds(shape))
    }
    fn geometry(shape: &Shape) -> crate::format::Bounds {
        array(geometry_bounds(shape))
    }
    crate::format::Measure { visual_bounds: &visual, geometry_bounds: &geometry }
}

// ── Hit testing ───────────────────────────────────────────────────────

/// `forEachSegment`: visits each segment (a lone point is a zero-length one) until `visit`
/// returns true.
fn any_segment(points: &[f64], closed: bool, mut visit: impl FnMut(Point, Point) -> bool) -> bool {
    let count = points.len() / 2;
    let at = |i: usize| Point::new(points[i * 2], points[i * 2 + 1]);
    if count == 1 {
        return visit(at(0), at(0));
    }
    let segments = if closed { count } else { count.saturating_sub(1) };
    (0..segments).any(|i| visit(at(i), at((i + 1) % count)))
}

/// `onLabel`: inside the shape's text box (geo shapes only when they have a label).
fn on_label(shape: &Shape, point: Point) -> bool {
    let Some(label) = label_box(shape) else { return false };
    if let ShapeKind::Geo { label: text, .. } = &shape.kind
        && text.is_empty()
    {
        return false;
    }
    label.contains_point(to_local(shape, point))
}

/// Port of `hitShape`: filled shapes, text and labels are solid; hollow shapes and ink only
/// hit near their stroke.
pub fn hit_shape(shape: &Shape, point: Point, tolerance: f64) -> bool {
    if !expand(visual_bounds(shape), tolerance).contains_point(point) {
        return false;
    }
    let outline = page_outline(shape);
    if outline.closed && outline.filled && point_in_polygon(&outline.points, point) {
        return true;
    }
    if matches!(shape.kind, ShapeKind::Geo { .. } | ShapeKind::Arrow { .. } | ShapeKind::Frame { .. }) && on_label(shape, point) {
        return true;
    }
    any_segment(&outline.points, outline.closed, |a, b| segment_distance(point, a, b) <= outline.radius + tolerance)
}

/// Port of `insideShape`: inside a closed shape, filled or not (hollow shapes are grabbable
/// from inside once selected).
pub fn inside_shape(shape: &Shape, point: Point) -> bool {
    let local = local_polyline(shape);
    if !local.closed || !geometry_bounds(shape).contains_point(point) {
        return false;
    }
    point_in_polygon(&page_outline(shape).points, point)
}

/// Port of `topShapeAt`: the topmost of `shapes` (in paint order) under `point`.
pub fn top_shape_at<'a, I>(shapes: I, point: Point, tolerance: f64, skip: Option<&std::collections::HashSet<String>>) -> Option<&'a Shape>
where
    I: IntoIterator<Item = &'a Shape>,
    I::IntoIter: DoubleEndedIterator,
{
    shapes.into_iter().rev().find(|shape| !skip.is_some_and(|skip| skip.contains(&shape.id)) && hit_shape(shape, point, tolerance))
}

/// Port of `brushHits` (marquee selection): enclosed shapes, or shapes whose outline crosses
/// the brush. Frames only by enclosure.
pub fn brush_hits(shape: &Shape, brush: Rect) -> bool {
    if !overlaps(visual_bounds(shape), brush) {
        return false;
    }
    if contains(brush, geometry_bounds(shape)) {
        return true;
    }
    if matches!(shape.kind, ShapeKind::Frame { .. }) {
        return false;
    }
    let outline = page_outline(shape);
    if outline.points.as_chunks::<2>().0.iter().any(|p| brush.contains_point(Point::new(p[0], p[1]))) {
        return true;
    }
    let (left, top, right, bottom) = (brush.x, brush.y, brush.x + brush.w, brush.y + brush.h);
    let edges = [
        (Point::new(left, top), Point::new(right, top)),
        (Point::new(right, top), Point::new(right, bottom)),
        (Point::new(left, bottom), Point::new(right, bottom)),
        (Point::new(left, top), Point::new(left, bottom)),
    ];
    any_segment(&outline.points, outline.closed, |a, b| edges.iter().any(|&(c, d)| crosses(a, b, c, d)))
}

/// Port of `eraserHits`: the eraser sweeps a segment per pointer move so fast strokes don't
/// skip shapes. Frames are never erased (deleting one would take its contents).
pub fn eraser_hits(shape: &Shape, from: Point, to: Point, radius: f64) -> bool {
    if matches!(shape.kind, ShapeKind::Frame { .. }) {
        return false;
    }
    if !overlaps(expand(visual_bounds(shape), radius), expand(box_from_points(from, to), radius)) {
        return false;
    }
    let outline = page_outline(shape);
    if outline.closed && outline.filled && (point_in_polygon(&outline.points, to) || point_in_polygon(&outline.points, from)) {
        return true;
    }
    any_segment(&outline.points, outline.closed, |a, b| segments_distance(a, b, from, to) <= radius + outline.radius)
}

/// Port of `exitPoint`: where the segment from `inside` toward `outside` last crosses the
/// shape's outline (for arrow ends).
pub fn exit_point(shape: &Shape, inside: Point, outside: Point) -> Option<Point> {
    let outline = page_outline(shape);
    let (mut best, mut best_t) = (None, -1.0);
    any_segment(&outline.points, outline.closed, |a, b| {
        let (rx, ry, sx, sy) = (outside.x - inside.x, outside.y - inside.y, b.x - a.x, b.y - a.y);
        let d = rx * sy - ry * sx;
        if d == 0.0 || d.is_nan() {
            return false;
        }
        let t = ((a.x - inside.x) * sy - (a.y - inside.y) * sx) / d;
        let u = ((a.x - inside.x) * ry - (a.y - inside.y) * rx) / d;
        if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) && t > best_t {
            best_t = t;
            best = Some(Point::new(inside.x + rx * t, inside.y + ry * t));
        }
        false
    });
    best
}

// ── Transforms ───────────────────────────────────────────────────────

/// Port of `moveShape`: positions round to hundredths, as stored.
pub fn move_shape(shape: &Shape, dx: f64, dy: f64) -> Shape {
    Shape { x: round(shape.x + dx), y: round(shape.y + dy), ..shape.clone() }
}

/// Port of `rotateShape`: rotates a shape about a page point. Connectors keep rotation 0 and
/// move their endpoints instead.
pub fn rotate_shape(shape: &Shape, pivot: Point, delta: f64) -> Shape {
    let mut next = shape.clone();
    let origin = rotate_point(Point::new(shape.x, shape.y), delta, pivot);
    (next.x, next.y) = (origin.x, origin.y);
    if let ShapeKind::Arrow { dx, dy, .. } = &mut next.kind {
        let end = rotate_point(Point::new(shape.x + *dx, shape.y + *dy), delta, pivot);
        (*dx, *dy) = (end.x - origin.x, end.y - origin.y);
    } else {
        next.rotation = normalize_angle(shape.rotation + delta);
    }
    next
}

/// `Math.sign(sx * sy || 1)`: how a scale flips an arrow's bend.
fn flip_sign(product: f64) -> f64 {
    if product < 0.0 { -1.0 } else { 1.0 }
}

fn scale_points(points: &mut [f64], stride: usize, sx: f64, sy: f64) {
    for point in points.chunks_exact_mut(stride) {
        point[0] *= sx;
        point[1] *= sy;
    }
}

/// Port of `scaleLocal`: scales a shape's content in its own frame by `sx`/`sy` about local
/// point `anchor` (negative values mirror). Text and notes keep their proportions and scale
/// their type by `uniform` (default √|sx·sy|); frames, geo shapes and images take the new size.
pub fn scale_local(shape: &Shape, sx: f64, sy: f64, anchor: Point, uniform: Option<f64>) -> Shape {
    let uniform = uniform.unwrap_or_else(|| (sx * sy).abs().sqrt());
    let map = |x: f64, y: f64| to_page(shape, anchor.x + (x - anchor.x) * sx, anchor.y + (y - anchor.y) * sy);
    let mut next = shape.clone();
    let origin = match &mut next.kind {
        ShapeKind::Draw { points, .. } | ShapeKind::Highlight { points, .. } => {
            scale_points(points, 3, sx, sy);
            map(0.0, 0.0)
        }
        ShapeKind::Line { points, .. } => {
            scale_points(points, 2, sx, sy);
            map(0.0, 0.0)
        }
        ShapeKind::Arrow { dx, dy, bend, .. } => {
            let (start, end) = (map(0.0, 0.0), map(*dx, *dy));
            (*dx, *dy) = (end.x - start.x, end.y - start.y);
            *bend *= flip_sign(sx * sy) * (sx * sy).abs().sqrt();
            start
        }
        ShapeKind::Text { w, h, scale, .. } | ShapeKind::Note { w, h, scale, .. } => {
            let (old_w, old_h) = (*w, *h);
            (*scale, *w, *h) = (*scale * uniform, old_w * uniform, old_h * uniform);
            let left = js_min(anchor.x + (0.0 - anchor.x) * sx, anchor.x + (old_w - anchor.x) * sx);
            let top = js_min(anchor.y + (0.0 - anchor.y) * sy, anchor.y + (old_h - anchor.y) * sy);
            // Keep the box's scaled corner, then size it by the uniform factor.
            let flip = |s: f64| if s < 0.0 { 1.0 } else { 0.0 };
            to_page(shape, left + ((old_w * sx).abs() - *w) * flip(sx), top + ((old_h * sy).abs() - *h) * flip(sy))
        }
        ShapeKind::Geo { w, h, .. } | ShapeKind::Frame { w, h, .. } | ShapeKind::Image { w, h, .. } => {
            let left = js_min(anchor.x - anchor.x * sx, anchor.x + (*w - anchor.x) * sx);
            let top = js_min(anchor.y - anchor.y * sy, anchor.y + (*h - anchor.y) * sy);
            (*w, *h) = ((*w * sx).abs(), (*h * sy).abs());
            to_page(shape, left, top)
        }
    };
    (next.x, next.y) = (origin.x, origin.y);
    next
}

/// Port of `resizeShape`: maps a shape from one page-space selection box to another.
/// Unrotated shapes scale exactly; rotated shapes keep their angle and scale along their own
/// axes. `uniform` is the text scale factor (see [`scale_local`]).
pub fn resize_shape(shape: &Shape, from: Rect, to: Rect, uniform: Option<f64>) -> Shape {
    let ratio = |a: f64, b: f64| if b != 0.0 && !b.is_nan() { a / b } else { 1.0 };
    let (sx, sy) = (ratio(to.w, from.w), ratio(to.h, from.h));
    let map = |p: Point| Point::new(to.x + (p.x - from.x) * sx, to.y + (p.y - from.y) * sy);
    if let ShapeKind::Arrow { dx, dy, .. } = &shape.kind {
        let (start, end) = (map(Point::new(shape.x, shape.y)), map(Point::new(shape.x + dx, shape.y + dy)));
        let mut next = shape.clone();
        (next.x, next.y) = (start.x, start.y);
        if let ShapeKind::Arrow { dx, dy, bend, .. } = &mut next.kind {
            (*dx, *dy) = (end.x - start.x, end.y - start.y);
            *bend *= flip_sign(sx * sy) * (sx * sy).abs().sqrt();
        }
        return next;
    }
    let origin = map(Point::new(shape.x, shape.y));
    if shape.rotation == 0.0 || shape.rotation.is_nan() {
        // scale_local kept the local origin in place; move it to where the selection box maps it.
        let scaled = scale_local(shape, sx, sy, Point::default(), uniform);
        return move_shape(&scaled, origin.x - shape.x, origin.y - shape.y);
    }
    let (sin, cos) = shape.rotation.sin_cos();
    let (local_x, local_y) = (js_hypot(cos * sx, sin * sy), js_hypot(sin * sx, cos * sy));
    let scaled = scale_local(shape, local_x, local_y, Point::default(), Some(uniform.unwrap_or_else(|| (local_x * local_y).sqrt())));
    Shape { x: origin.x, y: origin.y, ..scaled }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_a_closed_outline_for_every_geo_kind() {
        for kind in GeoKind::ALL {
            let points = geo_polygon(*kind, 100.0, 60.0);
            assert!(points.len() >= 6 && points.len() % 2 == 0, "{kind:?}");
            let bounds = canvas_core::geom::bounds_of(&points);
            assert!(
                bounds.x >= -0.01 && bounds.y >= -0.01 && bounds.x + bounds.w <= 100.01 && bounds.y + bounds.h <= 60.01,
                "{kind:?} {bounds:?}"
            );
        }
    }

    #[test]
    fn arcs_bent_arrows_through_their_bend_point() {
        let (straight, _) = arrow_curve(100.0, 0.0, 0.0);
        assert_eq!(straight, [0.0, 0.0, 100.0, 0.0]);
        let (arc, mid) = arrow_curve(100.0, 0.0, 30.0);
        assert!(arc.len() > 8);
        assert!((mid.x - 50.0).abs() < 1e-9 && (mid.y - 30.0).abs() < 1e-9);
        let middle = arc.len() / 2;
        assert!(arc.chunks(2).any(|p| (p[1] - 30.0).abs() < 1.0), "{:?}", &arc[middle - 2..middle + 2]);
        assert!((arc[arc.len() - 2] - 100.0).abs() < 1e-6 && arc[arc.len() - 1].abs() < 1e-6);
    }

    #[test]
    fn smooths_cubic_lines() {
        let points = [0.0, 0.0, 50.0, 50.0, 100.0, 0.0];
        assert_eq!(line_samples(&points, Spline::Line), points);
        let smooth = line_samples(&points, Spline::Cubic);
        assert_eq!(smooth.len(), 2 + 2 * 12 * 2);
        assert_eq!(&smooth[smooth.len() - 2..], &[100.0, 0.0]);
    }
}
