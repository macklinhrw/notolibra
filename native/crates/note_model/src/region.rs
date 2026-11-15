//! A smooth outline around points (November 4, 2026): the Learn map's
//! lesson regions. Macklin, of the first regions: jagged corners "should
//! never happen". So the outline is the points' convex hull grown by a
//! margin (its Minkowski sum with a disc): straight runs joined by arcs
//! that meet them tangentially, which can't make a corner at any zoom, for
//! any points. [`turns`] measures it, for the tests and the app's checks.

/// A piece of a closed outline: a straight run or a cubic Bézier (its two
/// controls, then where it ends), each starting where the last ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Piece {
    Line((f32, f32)),
    Cubic((f32, f32), (f32, f32), (f32, f32)),
}

/// The outline around `points` at `pad` from them: their convex hull grown
/// by `pad` (its Minkowski sum with a disc), as a start and pieces. Each
/// hull corner becomes an arc whose ends meet the straight runs beside it
/// tangentially, so the outline turns smoothly everywhere and has no
/// corner, whatever the points; one point is a circle, two a capsule.
/// Arcs are drawn as Béziers of at most a quarter turn each.
pub fn outline(points: &[(f32, f32)], pad: f32) -> Option<((f32, f32), Vec<Piece>)> {
    let hull = convex_hull(points.to_vec());
    let n = hull.len();
    if n == 0 || pad <= 0. {
        return None;
    }
    let mut pieces = Vec::new();
    if n == 1 {
        let (cx, cy) = hull[0];
        let start = (cx + pad, cy);
        arc(&mut pieces, (cx, cy), pad, 0., std::f32::consts::TAU);
        return Some((start, pieces));
    }
    // The hull's turning direction (+1 counter-clockwise in these
    // coordinates), so each edge's normal points outward.
    let area: f32 = (0..n)
        .map(|i| {
            let (a, b) = (hull[i], hull[(i + 1) % n]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum();
    let turn = if n == 2 || area >= 0. { 1. } else { -1. };
    let normal = |i: usize| {
        let (a, b) = (hull[i], hull[(i + 1) % n]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = dx.hypot(dy).max(1e-6);
        // Right of the direction of travel for a counter-clockwise hull.
        (turn * dy / length, -turn * dx / length)
    };
    let angle_of = |v: (f32, f32)| v.1.atan2(v.0);
    let start = {
        let (nx, ny) = normal(n - 1);
        (hull[0].0 + nx * pad, hull[0].1 + ny * pad)
    };
    for i in 0..n {
        // The arc round corner i, from the incoming edge's normal to the outgoing's.
        let (incoming, outgoing) = (normal((i + n - 1) % n), normal(i));
        let mut sweep = angle_of(outgoing) - angle_of(incoming);
        // The corner turns the hull's way, never more than a half turn.
        while turn * sweep < 0. {
            sweep += turn * std::f32::consts::TAU;
        }
        while turn * sweep > std::f32::consts::TAU {
            sweep -= turn * std::f32::consts::TAU;
        }
        if n == 2 {
            sweep = turn * std::f32::consts::PI;
        }
        arc(&mut pieces, hull[i], pad, angle_of(incoming), sweep);
        let next = hull[(i + 1) % n];
        pieces.push(Piece::Line((next.0 + outgoing.0 * pad, next.1 + outgoing.1 * pad)));
    }
    Some((start, pieces))
}

/// The sharpest turn where one piece of an outline meets the next, in
/// radians (0: smooth all the way round); `None` when it doesn't close.
pub fn turns(start: (f32, f32), pieces: &[Piece]) -> Option<f32> {
    let mut tangents: Vec<((f32, f32), (f32, f32))> = Vec::new();
    let mut at = start;
    for piece in pieces {
        let (into, out, end) = match *piece {
            Piece::Line(to) => ((to.0 - at.0, to.1 - at.1), (to.0 - at.0, to.1 - at.1), to),
            Piece::Cubic(c1, c2, to) => ((c1.0 - at.0, c1.1 - at.1), (to.0 - c2.0, to.1 - c2.1), to),
        };
        tangents.push((into, out));
        at = end;
    }
    if (at.0 - start.0).hypot(at.1 - start.1) > 1e-2 * (1. + start.0.abs().max(start.1.abs()) / 100.) {
        return None;
    }
    let angle = |v: (f32, f32)| v.1.atan2(v.0);
    let long = |v: (f32, f32)| v.0.hypot(v.1) > 1e-4;
    let n = tangents.len();
    Some(
        (0..n)
            .filter(|&i| long(tangents[i].1) && long(tangents[(i + 1) % n].0))
            .map(|i| {
                let mut d = angle(tangents[(i + 1) % n].0) - angle(tangents[i].1);
                while d > std::f32::consts::PI {
                    d -= std::f32::consts::TAU;
                }
                while d < -std::f32::consts::PI {
                    d += std::f32::consts::TAU;
                }
                d.abs()
            })
            .fold(0f32, f32::max),
    )
}

/// An arc round `centre` at `radius` from angle `from`, turning `sweep`,
/// as Béziers of at most a quarter turn.
fn arc(pieces: &mut Vec<Piece>, centre: (f32, f32), radius: f32, from: f32, sweep: f32) {
    if sweep.abs() < 1e-5 {
        return;
    }
    let parts = (sweep.abs() / std::f32::consts::FRAC_PI_2).ceil().max(1.) as usize;
    let step = sweep / parts as f32;
    let k = 4. / 3. * (step / 4.).tan() * radius;
    let at = |a: f32| (centre.0 + radius * a.cos(), centre.1 + radius * a.sin());
    for p in 0..parts {
        let (a0, a1) = (from + step * p as f32, from + step * (p + 1) as f32);
        let (p0, p1) = (at(a0), at(a1));
        let c1 = (p0.0 - k * a0.sin(), p0.1 + k * a0.cos());
        let c2 = (p1.0 + k * a1.sin(), p1.1 - k * a1.cos());
        pieces.push(Piece::Cubic(c1, c2, p1));
    }
}

/// The convex hull of `points` (Andrew's monotone chain).
fn convex_hull(mut points: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    points.retain(|p| p.0.is_finite() && p.1.is_finite());
    points.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    let cross = |o: (f32, f32), a: (f32, f32), b: (f32, f32)| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
    let mut hull: Vec<(f32, f32)> = Vec::new();
    for pass in 0..2 {
        let start = hull.len();
        let ordered: Box<dyn Iterator<Item = &(f32, f32)>> =
            if pass == 0 { Box::new(points.iter()) } else { Box::new(points.iter().rev()) };
        for &p in ordered {
            while hull.len() >= start + 2 && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0. {
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
    }
    // All on one line: its two ends.
    if hull.len() < 3 {
        hull.truncate(2);
    }
    hull
}

#[cfg(test)]
mod outline_tests {
    use super::{Piece, outline, turns};

    #[test]
    fn an_outline_never_has_a_corner() {
        let cases: Vec<Vec<(f32, f32)>> = vec![
            vec![(10., 10.)],
            vec![(0., 0.), (200., 40.)],
            vec![(0., 0.), (100., 0.), (200., 0.)],
            // Makemore's kind: a sharp wedge, points inside, a near-duplicate.
            vec![(0., 0.), (600., 40.), (590., 60.), (20., 300.), (300., 120.), (300.0001, 120.)],
            (0..40)
                .map(|i| {
                    let a = i as f32 * 0.7;
                    (a.cos() * (100. + 37. * (i % 5) as f32), a.sin() * (60. + 11. * (i % 3) as f32))
                })
                .collect(),
        ];
        for points in cases {
            let (start, pieces) = outline(&points, 30.).unwrap();
            let worst = turns(start, &pieces).expect("closed");
            assert!(worst < 1e-3, "a corner of {worst} rad around {points:?}");
            // Every point stays inside, at least the margin away from the edge.
            let ends: Vec<(f32, f32)> = pieces
                .iter()
                .map(|p| match *p {
                    Piece::Line(t) | Piece::Cubic(_, _, t) => t,
                })
                .collect();
            for p in &points {
                let nearest = ends.iter().map(|e| (e.0 - p.0).hypot(e.1 - p.1)).fold(f32::INFINITY, f32::min);
                assert!(nearest >= 30. - 0.01, "{p:?} is {nearest} from the edge");
            }
        }
    }
}
