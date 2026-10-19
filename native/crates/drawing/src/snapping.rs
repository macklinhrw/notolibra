//! Object snapping (`src/drawings/snapping.ts`): align a moving box's edges and center with
//! other shapes', drawing guides where they line up.

use canvas_core::geom::{js_max, js_min, js_round, Point, Rect};

/// A guide line, in page coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

/// The offset that snaps, and the guides to draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snap {
    pub dx: f64,
    pub dy: f64,
    pub guides: Vec<Guide>,
}

pub const GRID_SIZE: f64 = 16.0;

fn xs(b: &Rect) -> [f64; 3] {
    [b.x, b.x + b.w / 2.0, b.x + b.w]
}
fn ys(b: &Rect) -> [f64; 3] {
    [b.y, b.y + b.h / 2.0, b.y + b.h]
}

/// The smallest offset (within `threshold`) moving one of `values` onto a target's edge or center.
fn axis(values: &[f64], targets: &[Rect], pick: fn(&Rect) -> [f64; 3], threshold: f64) -> Option<f64> {
    let (mut best, mut offset) = (threshold + 1.0, 0.0);
    for &value in values {
        for target in targets {
            for candidate in pick(target) {
                let distance = candidate - value;
                if distance.abs() < best.abs() {
                    best = distance;
                    offset = distance;
                }
            }
        }
    }
    (best.abs() <= threshold).then_some(offset)
}

fn guides(moved: &Rect, targets: &[Rect]) -> Vec<Guide> {
    let mut out = Vec::new();
    for x in xs(moved) {
        let matching: Vec<&Rect> = targets.iter().filter(|target| xs(target).iter().any(|value| (value - x).abs() < 0.01)).collect();
        if !matching.is_empty() {
            let all = std::iter::once(moved).chain(matching.iter().copied());
            let (y1, y2) = all.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), b| (js_min(lo, b.y), js_max(hi, b.y + b.h)));
            out.push(Guide { x1: x, y1, x2: x, y2 });
        }
    }
    for y in ys(moved) {
        let matching: Vec<&Rect> = targets.iter().filter(|target| ys(target).iter().any(|value| (value - y).abs() < 0.01)).collect();
        if !matching.is_empty() {
            let all = std::iter::once(moved).chain(matching.iter().copied());
            let (x1, x2) = all.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), b| (js_min(lo, b.x), js_max(hi, b.x + b.w)));
            out.push(Guide { x1, y1: y, x2, y2: y });
        }
    }
    out
}

/// Port of `snapBox`: the offset that snaps `moving` to the nearest target edge or center on
/// each axis.
pub fn snap_box(moving: Rect, targets: &[Rect], threshold: f64) -> Snap {
    let dx = axis(&xs(&moving), targets, xs, threshold).unwrap_or(0.0);
    let dy = axis(&ys(&moving), targets, ys, threshold).unwrap_or(0.0);
    let moved = Rect { x: moving.x + dx, y: moving.y + dy, ..moving };
    let guides = if dx != 0.0 || dy != 0.0 || !targets.is_empty() { guides(&moved, targets) } else { Vec::new() };
    Snap { dx, dy, guides }
}

/// Port of `snapPoint`: snaps a single point (a resize handle or connector end) to target
/// edges and centers.
pub fn snap_point(point: Point, targets: &[Rect], threshold: f64) -> Snap {
    let dx = axis(&[point.x], targets, xs, threshold).unwrap_or(0.0);
    let dy = axis(&[point.y], targets, ys, threshold).unwrap_or(0.0);
    Snap { dx, dy, guides: guides(&Rect::new(point.x + dx, point.y + dy, 0.0, 0.0), targets) }
}

/// `toGrid(value)`: the nearest grid line.
pub fn to_grid(value: f64) -> f64 {
    to_grid_step(value, GRID_SIZE)
}
/// `toGrid(value, size)`.
pub fn to_grid_step(value: f64, size: f64) -> f64 {
    js_round(value / size) * size
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps_boxes_and_points_to_edges_and_centers() {
        // tests/drawings.test.ts "snaps dragged shapes to neighbours while ⌘ is held".
        assert_eq!(snap_box(Rect::new(103.0, 50.0, 20.0, 20.0), &[Rect::new(100.0, 200.0, 40.0, 40.0)], 8.0).dx, -3.0);
        let snap = snap_box(Rect::new(0.0, 0.0, 10.0, 10.0), &[Rect::new(50.0, 4.0, 10.0, 10.0)], 8.0);
        assert_eq!((snap.dx, snap.dy), (0.0, -1.0), "the center lines up with the top");
        assert!(snap.guides.iter().any(|g| g.y1 == 4.0 && g.y2 == 4.0 && g.x1 == 0.0 && g.x2 == 60.0));
        assert_eq!(snap_box(Rect::new(0.0, 0.0, 10.0, 10.0), &[], 8.0), Snap::default());
        let point = snap_point(Point::new(97.0, 300.0), &[Rect::new(100.0, 0.0, 40.0, 40.0)], 8.0);
        assert_eq!((point.dx, point.dy), (3.0, 0.0));
        // A point's three "edges" coincide, so its guide repeats, as in the TypeScript.
        assert_eq!(point.guides, [Guide { x1: 100.0, y1: 0.0, x2: 100.0, y2: 300.0 }; 3]);
        assert_eq!((to_grid(23.0), to_grid(24.0), to_grid(-24.0)), (16.0, 32.0, -16.0));
    }
}
