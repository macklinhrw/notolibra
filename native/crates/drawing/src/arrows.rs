//! Arrow bindings (`src/drawings/arrows.ts`): an arrow end attached to a shape follows it,
//! aiming at an anchor (precise) or the shape's center and stopping at its outline (loose).

use crate::geometry::{arrow_curve, exit_point, local_bounds, to_local, to_page};
use crate::model::{Binding, Shape, ShapeKind, round, stroke_width};
use canvas_core::geom::{Point, js_hypot, js_max, js_min};

/// Port of `bindable`: shapes an arrow end can attach to (not connectors or ink).
pub fn bindable(shape: &Shape) -> bool {
    !matches!(shape.kind, ShapeKind::Arrow { .. } | ShapeKind::Draw { .. } | ShapeKind::Highlight { .. } | ShapeKind::Line { .. })
}

/// `aim`: the page point a binding aims at: its anchor, or the target's center for loose bindings.
fn aim(target: &Shape, binding: &Binding) -> Point {
    let b = local_bounds(target);
    if binding.precise {
        to_page(target, b.x + b.w * binding.nx, b.y + b.h * binding.ny)
    } else {
        to_page(target, b.x + b.w / 2.0, b.y + b.h / 2.0)
    }
}

/// Port of `bindingAt`: a binding for a pointer over `target`; `precise` keeps the exact anchor.
pub fn binding_at(target: &Shape, point: Point, precise: bool) -> Binding {
    let (b, local) = (local_bounds(target), to_local(target, point));
    let along = |offset: f64, size: f64| if size != 0.0 && !size.is_nan() { round(js_max(0.0, js_min(1.0, offset / size))) } else { 0.5 };
    Binding { id: target.id.clone(), nx: along(local.x - b.x, b.w), ny: along(local.y - b.y, b.h), precise }
}

/// `farther`: extends the segment so it certainly crosses a large target's outline.
fn farther(from: Point, to: Point) -> Point {
    Point::new(from.x + (to.x - from.x) * 4.0, from.y + (to.y - from.y) * 4.0)
}

fn offset(point: Point, toward: Point, distance: f64) -> Point {
    let (dx, dy) = (toward.x - point.x, toward.y - point.y);
    let length = js_hypot(dx, dy);
    if length <= distance * 2.0 {
        return point;
    }
    Point::new(point.x + dx / length * distance, point.y + dy / length * distance)
}

/// Port of `resolveArrow`: recomputes a bound arrow's endpoints from its targets, clipping
/// loose ends to the target outline with a small gap. Unbound ends keep their position; a
/// binding whose target is gone is dropped. `None` when nothing changes (the TypeScript
/// returns the same object), and for shapes that aren't arrows.
pub fn resolve_arrow<'a>(arrow: &Shape, get: impl Fn(&str) -> Option<&'a Shape>) -> Option<Shape> {
    let ShapeKind::Arrow { dx, dy, bend, start: start_binding, end: end_binding, .. } = &arrow.kind else { return None };
    if start_binding.is_none() && end_binding.is_none() {
        return None;
    }
    let start_target = start_binding.as_ref().and_then(|b| get(&b.id).map(|target| (target, b)));
    let end_target = end_binding.as_ref().and_then(|b| get(&b.id).map(|target| (target, b)));
    let mut start = start_target.map_or(Point::new(arrow.x, arrow.y), |(target, b)| aim(target, b));
    let mut end = end_target.map_or(Point::new(arrow.x + dx, arrow.y + dy), |(target, b)| aim(target, b));
    // Clip against outlines along the first/last leg of the (possibly curved) path.
    let (curve, _) = arrow_curve(end.x - start.x, end.y - start.y, *bend);
    let gap = 4.0 + stroke_width(arrow.size);
    // As in the TypeScript, `curve[length / 2]` may be a y coordinate when the sample count is odd.
    let middle = |start: Point| Point::new(start.x + curve[curve.len() / 2], start.y + curve[curve.len() / 2 + 1]);
    if let Some((target, b)) = start_target
        && !b.precise
    {
        let toward = if curve.len() > 4 { middle(start) } else { end };
        if let Some(hit) = exit_point(target, start, farther(start, toward)) {
            start = offset(hit, toward, gap);
        }
    }
    if let Some((target, b)) = end_target
        && !b.precise
    {
        let from = if curve.len() > 4 { middle(start) } else { start };
        if let Some(hit) = exit_point(target, end, farther(end, from)) {
            end = offset(hit, from, gap);
        }
    }
    let (x, y, ndx, ndy) = (round(start.x), round(start.y), round(end.x - start.x), round(end.y - start.y));
    let dropped = (start_binding.is_some() && start_target.is_none()) || (end_binding.is_some() && end_target.is_none());
    if x == arrow.x && y == arrow.y && ndx == *dx && ndy == *dy && !dropped {
        return None;
    }
    let mut next = arrow.clone();
    (next.x, next.y) = (x, y);
    if let ShapeKind::Arrow { dx, dy, start, end, .. } = &mut next.kind {
        (*dx, *dy) = (ndx, ndy);
        if start_target.is_none() {
            *start = None;
        }
        if end_target.is_none() {
            *end = None;
        }
    }
    Some(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Arrowhead, DrawColor, DrawDash, DrawFill, DrawFont, DrawSize, GeoKind, TextAlign};
    use std::collections::HashMap;

    fn geo(id: &str, x: f64, y: f64, w: f64, h: f64) -> Shape {
        Shape {
            id: id.into(),
            index: "a0".into(),
            x,
            y,
            rotation: 0.0,
            opacity: 1.0,
            color: DrawColor::Black,
            size: DrawSize::M,
            fill: DrawFill::None,
            dash: DrawDash::Draw,
            locked: false,
            groups: vec![],
            frame: None,
            page: None,
            link: None,
            kind: ShapeKind::Geo {
                geo: GeoKind::Rectangle,
                w,
                h,
                label: String::new(),
                font: DrawFont::Draw,
                align: TextAlign::Middle,
                vertical_align: TextAlign::Middle,
            },
        }
    }
    fn arrow(start: Option<Binding>, end: Option<Binding>) -> Shape {
        Shape {
            id: "arrow".into(),
            index: "a9".into(),
            kind: ShapeKind::Arrow {
                dx: 100.0,
                dy: 0.0,
                bend: 0.0,
                start_head: Arrowhead::None,
                end_head: Arrowhead::Arrow,
                label: String::new(),
                font: DrawFont::Draw,
                start,
                end,
            },
            ..geo("arrow", 0.0, 0.0, 0.0, 0.0)
        }
    }
    fn loose(id: &str) -> Option<Binding> {
        Some(Binding { id: id.into(), nx: 0.5, ny: 0.5, precise: false })
    }
    fn ends(shape: &Shape) -> (f64, f64, f64, f64, bool, bool) {
        let ShapeKind::Arrow { dx, dy, start, end, .. } = &shape.kind else { panic!() };
        (shape.x, shape.y, shape.x + dx, shape.y + dy, start.is_some(), end.is_some())
    }

    // tests/drawings.test.ts "attaches ends to targets, clipped to their outline, and drops missing targets".
    #[test]
    fn attaches_ends_to_targets_clipped_to_their_outline_and_drops_missing_targets() {
        let shapes: HashMap<String, Shape> =
            [geo("left", 0.0, 0.0, 100.0, 100.0), geo("right", 300.0, 0.0, 100.0, 100.0)].into_iter().map(|s| (s.id.clone(), s)).collect();
        let get = |id: &str| shapes.get(id);
        let bound = resolve_arrow(&arrow(loose("left"), loose("right")), get).unwrap();
        let (x, y, end_x, _, _, _) = ends(&bound);
        assert!(x > 100.0 && x < 115.0, "{x}");
        assert!(end_x < 300.0 && end_x > 285.0, "{end_x}");
        assert!((y - 50.0).abs() < 0.01);
        let precise = resolve_arrow(&arrow(None, Some(Binding { id: "right".into(), nx: 0.25, ny: 0.75, precise: true })), get).unwrap();
        let (_, _, end_x, end_y, _, _) = ends(&precise);
        assert!((end_x - 325.0).abs() < 0.01 && (end_y - 75.0).abs() < 0.01);
        let gone = resolve_arrow(&arrow(None, loose("gone")), |_| None).unwrap();
        assert!(!ends(&gone).5);
        // Resolving again changes nothing.
        assert_eq!(resolve_arrow(&bound, get), None);
        assert_eq!(resolve_arrow(&arrow(None, None), get), None);
    }

    #[test]
    fn binds_at_the_pointer() {
        let target = geo("t", 100.0, 100.0, 200.0, 100.0);
        assert_eq!(binding_at(&target, Point::new(150.0, 175.0), true), Binding { id: "t".into(), nx: 0.25, ny: 0.75, precise: true });
        assert_eq!(binding_at(&target, Point::new(0.0, 500.0), false), Binding { id: "t".into(), nx: 0.0, ny: 1.0, precise: false });
        assert!(bindable(&target) && !bindable(&arrow(None, None)));
    }
}
