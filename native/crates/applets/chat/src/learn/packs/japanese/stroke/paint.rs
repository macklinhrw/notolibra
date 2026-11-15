//! Painting a character's box: the grid, outlines filled as the font draws
//! them, and ink. Points are in the stroke box (1024 units, y down), mapped
//! onto a square of the bounds.

use gpui_kit::*;
use pack_japanese::STROKE_BOX;
use pack_japanese::stroke::Point as BoxPoint;

/// Pixels per box unit in `bounds`.
pub fn scale(bounds: Bounds<Pixels>) -> f32 {
    f32::from(bounds.size.width.min(bounds.size.height)) / STROKE_BOX as f32
}

pub fn to_px(bounds: Bounds<Pixels>, p: BoxPoint) -> Point<Pixels> {
    let s = scale(bounds);
    point(bounds.origin.x + px(p[0] * s), bounds.origin.y + px(p[1] * s))
}

/// A window point in the box.
pub fn to_box(bounds: Bounds<Pixels>, p: Point<Pixels>) -> BoxPoint {
    let s = scale(bounds).max(f32::EPSILON);
    [f32::from(p.x - bounds.origin.x) / s, f32::from(p.y - bounds.origin.y) / s]
}

/// Polygons filled as one path (non-zero, so a stroke's overlapping parts
/// stay filled). Paths of the same shape are tessellated once (gpui-fast's
/// path cache), so a still character costs little to draw again.
pub fn fill(window: &mut Window, bounds: Bounds<Pixels>, polygons: &[Vec<BoxPoint>], offset: Point<Pixels>, color: Hsla) {
    if polygons.is_empty() || color.a <= 0. {
        return;
    }
    let mut builder = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions::non_zero()));
    let mut points = Vec::new();
    for polygon in polygons {
        points.clear();
        points.extend(polygon.iter().map(|p| to_px(bounds, *p) + offset));
        builder.add_polygon(&points, true);
    }
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

/// The practice grid: the box's edge, and its centre lines and diagonals
/// dashed.
pub fn grid(window: &mut Window, bounds: Bounds<Pixels>, edge: Hsla, guide: Hsla) {
    let side = bounds.size.width.min(bounds.size.height);
    let (o, s) = (bounds.origin, side);
    let corner = |x: f32, y: f32| point(o.x + s * x, o.y + s * y);
    let mut border = PathBuilder::stroke(px(1.));
    border.add_polygon(&[corner(0., 0.), corner(1., 0.), corner(1., 1.), corner(0., 1.)], true);
    if let Ok(path) = border.build() {
        window.paint_path(path, edge);
    }
    for (a, b) in [((0.5, 0.), (0.5, 1.)), ((0., 0.5), (1., 0.5)), ((0., 0.), (1., 1.)), ((1., 0.), (0., 1.))] {
        let mut line = PathBuilder::stroke(px(1.)).dash_array(&[px(4.), px(5.)]);
        line.move_to(corner(a.0, a.1));
        line.line_to(corner(b.0, b.1));
        if let Ok(path) = line.build() {
            window.paint_path(path, guide);
        }
    }
}

/// Ink along `points`, `width` pixels wide with round ends (a stroked line,
/// and a disc at each end and at each sharp turn, since gpui's strokes have
/// square ends).
pub fn ink(window: &mut Window, bounds: Bounds<Pixels>, points: &[BoxPoint], offset: Point<Pixels>, width: f32, color: Hsla) {
    let Some(&first) = points.first() else { return };
    let at = |p: BoxPoint| to_px(bounds, p) + offset;
    let r = width / 2.;
    let mut discs = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions::non_zero()));
    let mut disc = |c: Point<Pixels>| {
        let ring: Vec<Point<Pixels>> = (0..16)
            .map(|k| {
                let a = k as f32 / 16. * std::f32::consts::TAU;
                point(c.x + px(a.cos() * r), c.y + px(a.sin() * r))
            })
            .collect();
        discs.add_polygon(&ring, true);
    };
    disc(at(first));
    if points.len() >= 2 {
        let mut line = PathBuilder::stroke(px(width));
        line.move_to(at(first));
        for (k, p) in points.iter().enumerate().skip(1) {
            line.line_to(at(*p));
            // A turn sharper than 50°: a square join would show its corner.
            if let Some(next) = points.get(k + 1) {
                let (u, v) = ([p[0] - points[k - 1][0], p[1] - points[k - 1][1]], [next[0] - p[0], next[1] - p[1]]);
                let (lu, lv) = (u[0].hypot(u[1]), v[0].hypot(v[1]));
                if lu > 0. && lv > 0. && (u[0] * v[0] + u[1] * v[1]) / (lu * lv) < 0.64 {
                    disc(at(*p));
                }
            }
        }
        if let Ok(path) = line.build() {
            window.paint_path(path, color);
        }
        disc(at(*points.last().expect("points")));
    }
    if let Ok(path) = discs.build() {
        window.paint_path(path, color);
    }
}
