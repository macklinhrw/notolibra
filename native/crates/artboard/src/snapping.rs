//! Snapping (`src/artboard/snapping.ts`): neighbours, the zoom-adaptive grid,
//! the axis lock and the grid's drawing levels. Distances named here are
//! screen pixels, converted by the zoom wherever they are used.

use crate::geometry::Rect;

pub const NEIGHBOUR_DISTANCE: f64 = 30.;
pub const AXIS_LOCK_DISTANCE: f64 = 10.;
pub const FLIP_DISTANCE: f64 = 10.;
pub const HANDLE_SIZE: f64 = 10.;
pub const ROTATE_REACH: f64 = 20.;

/// A guide line to draw while snapped: vertical at `at` (`vertical`) or
/// horizontal, spanning `from`–`to`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    pub vertical: bool,
    pub at: f64,
    pub from: f64,
    pub to: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snap {
    pub dx: f64,
    pub dy: f64,
    pub guides: Vec<Guide>,
}

/// Candidate edge pairs on one axis: my edge and the position it would snap
/// to (aligned, touching, one padding apart).
fn pairs(start: f64, size: f64, other_start: f64, other_size: f64, pad: f64) -> [(f64, f64); 6] {
    let (end, other_end) = (start + size, other_start + other_size);
    [(start, other_start), (end, other_end), (start, other_end), (end, other_start), (start, other_end + pad), (end, other_start - pad)]
}

/// `snapToNeighbours`: each axis snaps on its own to the nearest edge of an
/// item alongside the moving box, flush or one padding apart, within
/// `threshold` (world units).
pub fn snap_to_neighbours(moving: &Rect, others: &[Rect], threshold: f64, pad: f64) -> Snap {
    let mut best_x: Option<(f64, f64, Rect)> = None;
    let mut best_y: Option<(f64, f64, Rect)> = None;
    for other in others {
        let along_x = moving.y < other.y + other.h + threshold && other.y < moving.y + moving.h + threshold;
        let along_y = moving.x < other.x + other.w + threshold && other.x < moving.x + moving.w + threshold;
        if along_x {
            for (mine, theirs) in pairs(moving.x, moving.w, other.x, other.w, pad) {
                let offset = theirs - mine;
                if offset.abs() < threshold && best_x.is_none_or(|(b, _, _)| offset.abs() < b.abs()) {
                    best_x = Some((offset, theirs, *other));
                }
            }
        }
        if along_y {
            for (mine, theirs) in pairs(moving.y, moving.h, other.y, other.h, pad) {
                let offset = theirs - mine;
                if offset.abs() < threshold && best_y.is_none_or(|(b, _, _)| offset.abs() < b.abs()) {
                    best_y = Some((offset, theirs, *other));
                }
            }
        }
    }
    let dx = best_x.map_or(0., |b| b.0);
    let dy = best_y.map_or(0., |b| b.0);
    let mut guides = Vec::new();
    if let Some((_, at, o)) = best_x {
        guides.push(Guide { vertical: true, at, from: (moving.y + dy).min(o.y), to: (moving.y + dy + moving.h).max(o.y + o.h) });
    }
    if let Some((_, at, o)) = best_y {
        guides.push(Guide { vertical: false, at, from: (moving.x + dx).min(o.x), to: (moving.x + dx + moving.w).max(o.x + o.w) });
    }
    Snap { dx, dy, guides }
}

/// `gridStep`: a power of two near 10 screen pixels at this zoom, at least 1/32.
pub fn grid_step(zoom: f64) -> f64 {
    2f64.powf((10. / zoom).log2().floor().max(-5.))
}

/// `toGrid`: the nearest step, halves away from zero.
pub fn to_grid(value: f64, step: f64) -> f64 {
    // `Math.sign(0)` is 0, where `f64::signum` gives 1.
    if value == 0. {
        return 0.;
    }
    value.signum() * crate::js::round(value.abs() / step) * step
}

/// `lockAxis`: early on the dominant pointer direction wins; once the
/// selection has travelled one threshold along x it stays horizontal.
/// Returns whether the lock is horizontal.
pub fn lock_axis(moved: (f64, f64), pointer: (f64, f64), threshold: f64) -> bool {
    if moved.0.abs() > threshold {
        return true;
    }
    moved.1.abs() <= threshold && pointer.1.abs() < pointer.0.abs()
}

/// `gridLevels`: the two levels of a power-of-`rate` grid around `cell`
/// screen pixels, with the finer level's fade (0–1).
pub fn grid_levels(zoom: f64, cell: f64, rate: f64) -> (f64, f64, f64) {
    let real = ((cell / zoom).ln() / rate.ln()).max(-5.);
    let level = real.floor();
    (rate.powf(level), rate.powf(level + 1.), (1. - (real - level)).clamp(0., 1.))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::rect;

    #[test]
    fn snaps_per_axis_only_alongside() {
        let other = rect(0., 0., 100., 100.);
        let snap = snap_to_neighbours(&rect(118., 5., 50., 50.), &[other], 30., 10.);
        assert_eq!((snap.dx, snap.dy), (-8., -5.));
        assert_eq!(snap_to_neighbours(&rect(104., 0., 50., 50.), &[other], 30., 10.).dx, -4.);
        let far = snap_to_neighbours(&rect(118., 500., 50., 50.), &[other], 30., 10.);
        assert_eq!((far.dx, far.dy), (0., 0.));
    }

    #[test]
    fn grid_and_axis_lock() {
        assert_eq!([grid_step(1.), grid_step(0.5), grid_step(2.), grid_step(10000.)], [8., 16., 4., 1. / 32.]);
        assert_eq!(to_grid(13., 8.), 16.);
        assert_eq!(to_grid(-13., 8.), -16.);
        assert!(lock_axis((0., 0.), (5., 2.), 10.));
        assert!(lock_axis((12., 0.), (0., 50.), 10.));
        assert!(!lock_axis((3., 0.), (2., 9.), 10.));
        let (fine, coarse, _) = grid_levels(1., 50., 4.);
        assert_eq!((fine, coarse), (16., 64.));
    }
}
