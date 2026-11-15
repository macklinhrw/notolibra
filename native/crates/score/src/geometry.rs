//! Where things are in an engraving, read from Verovio's SVG: each bar's
//! staves (their lines' height and extent) and each note's and rest's
//! position, in the engraving's pixels. The score editor draws its caret,
//! selection and playhead over the picture from these, and finds what a
//! click hit. MEI ids carry through: notes keep theirs (`n12`, a chord's
//! notes `c12-p0`), bars are `m{index}`, a bar's staves `m{index}s{n}`.

use crate::frac::Frac;
use crate::model::{Kind, Score};
use std::collections::HashMap;

/// One staff in one bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StaffBox {
    pub measure: usize,
    /// 0-based.
    pub staff: usize,
    pub left: f32,
    pub right: f32,
    /// The top line's y.
    pub top: f32,
    /// The distance between lines.
    pub space: f32,
}

impl StaffBox {
    pub fn bottom(&self) -> f32 {
        self.top + self.space * 4.
    }
}

/// A note, chord note, rest or bar rest: its glyph's origin (the notehead's
/// left edge, on its line or space).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemBox {
    pub x: f32,
    pub y: f32,
    pub measure: usize,
    pub staff: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Geometry {
    pub staves: Vec<StaffBox>,
    pub items: HashMap<String, ItemBox>,
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!(" {name}=\"");
    let at = tag.find(&needle)? + needle.len();
    let end = tag[at..].find('"')? + at;
    Some(&tag[at..end])
}

fn numbers(text: &str) -> Vec<f32> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).filter(|s| !s.is_empty()).filter_map(|s| s.parse().ok()).collect()
}

impl Geometry {
    /// Reads a one-page engraving (what [`crate::engrave_score`] returns).
    pub fn read(svg: &str) -> Geometry {
        let mut geometry = Geometry::default();
        // The outer size in px and the inner viewBox give the scale; the
        // page margin's translate offsets everything.
        let (mut scale, mut offset) = (1f32, (0f32, 0f32));
        let mut width_px = None;
        // Open <g>s: (class, id).
        let mut stack: Vec<(String, String)> = Vec::new();
        let (mut measure, mut staff): (Option<usize>, Option<usize>) = (None, None);
        let mut lines: Vec<(f32, f32, f32)> = Vec::new();
        let mut pending: Option<String> = None;
        let mut rest = svg;
        while let Some(open) = rest.find('<') {
            let after = &rest[open..];
            let Some(close) = after.find('>') else { break };
            let tag = &after[..=close];
            rest = &after[close + 1..];
            if tag.starts_with("</g") {
                if let Some((class, _)) = stack.pop() {
                    match class.as_str() {
                        "staff" => {
                            if let (Some(m), Some(s)) = (measure, staff)
                                && lines.len() >= 2
                            {
                                let top = lines.iter().map(|l| l.2).fold(f32::MAX, f32::min);
                                let bottom = lines.iter().map(|l| l.2).fold(f32::MIN, f32::max);
                                let left = lines.iter().map(|l| l.0).fold(f32::MAX, f32::min);
                                let right = lines.iter().map(|l| l.1).fold(f32::MIN, f32::max);
                                let space = (bottom - top) / (lines.len() - 1) as f32;
                                let px = |v: f32, o: f32| (v + o) * scale;
                                geometry.staves.push(StaffBox {
                                    measure: m,
                                    staff: s,
                                    left: px(left, offset.0),
                                    right: px(right, offset.0),
                                    top: px(top, offset.1),
                                    space: space * scale,
                                });
                            }
                            staff = None;
                            lines.clear();
                        }
                        "measure" => measure = None,
                        _ => {}
                    }
                }
                continue;
            }
            if tag.starts_with("<svg") {
                if width_px.is_none() {
                    width_px = attr(tag, "width").and_then(|w| w.trim_end_matches("px").parse::<f32>().ok());
                } else if let Some(view_box) = attr(tag, "viewBox") {
                    let parts = numbers(view_box);
                    if parts.len() == 4
                        && let Some(width) = width_px
                        && parts[2] > 0.
                    {
                        scale = width / parts[2];
                    }
                }
                continue;
            }
            if tag.starts_with("<g") {
                let class = attr(tag, "class").unwrap_or("").split(' ').next().unwrap_or("").to_owned();
                let id = attr(tag, "id").unwrap_or("").to_owned();
                if class == "page-margin"
                    && let Some(transform) = attr(tag, "transform")
                {
                    let n = numbers(transform);
                    if n.len() >= 2 {
                        offset = (n[0], n[1]);
                    }
                }
                if class == "measure" {
                    measure = id.strip_prefix('m').and_then(|n| n.parse().ok());
                }
                if class == "staff" {
                    staff = id.split_once('s').and_then(|(_, n)| n.parse::<usize>().ok()).map(|n| n.saturating_sub(1));
                    lines.clear();
                }
                if matches!(class.as_str(), "note" | "rest" | "mRest") {
                    pending = Some(id.clone());
                }
                if !tag.ends_with("/>") {
                    stack.push((class, id));
                }
                continue;
            }
            // Staff lines: `<path d="M0 540 L4107 540" …/>` directly in a staff.
            if tag.starts_with("<path")
                && stack.last().is_some_and(|(c, _)| c == "staff")
                && let Some(d) = attr(tag, "d")
            {
                let n = numbers(d);
                if n.len() == 4 && (n[1] - n[3]).abs() < 0.5 {
                    lines.push((n[0].min(n[2]), n[0].max(n[2]), n[1]));
                }
                continue;
            }
            if tag.starts_with("<use")
                && let Some(id) = pending.take()
            {
                let (x, y) = if let Some(transform) = attr(tag, "transform") {
                    let n = numbers(transform);
                    (n.first().copied().unwrap_or(0.), n.get(1).copied().unwrap_or(0.))
                } else {
                    (attr(tag, "x").and_then(|v| v.parse().ok()).unwrap_or(0.), attr(tag, "y").and_then(|v| v.parse().ok()).unwrap_or(0.))
                };
                if let (Some(m), Some(s)) = (measure, staff_of(&stack)) {
                    geometry.items.insert(id, ItemBox { x: (x + offset.0) * scale, y: (y + offset.1) * scale, measure: m, staff: s });
                }
            }
        }
        geometry
    }

    pub fn staff_box(&self, measure: usize, staff: usize) -> Option<&StaffBox> {
        self.staves.iter().find(|b| b.measure == measure && b.staff == staff)
    }

    /// The x of `time` on `staff`: between the notes of its bar that are
    /// drawn, by time; before the first, at the bar's start.
    pub fn x_at(&self, score: &Score, staff: usize, time: Frac) -> Option<(f32, StaffBox)> {
        let barlines = score.barlines();
        let measure = barlines.partition_point(|b| *b <= time).saturating_sub(1).min(barlines.len().saturating_sub(2));
        let (staff_box, mut points) = self.anchors(score, &barlines, measure, staff, true)?;
        // The bar ends where the next one starts when it's on the same
        // line, so a playhead crossing the barline doesn't hop.
        let end = barlines.get(measure + 1).copied().unwrap_or(barlines[measure]);
        let next = self
            .anchors(score, &barlines, measure + 1, staff, false)
            .filter(|(b, _)| (b.top - staff_box.top).abs() < 0.5 && b.left >= staff_box.left);
        let end_x = match next {
            Some((_, next_points)) => next_points[0].1,
            None => staff_box.right - staff_box.space,
        };
        points.push((end, end_x.max(points.last().map(|p| p.1).unwrap_or(end_x))));
        let i = points.partition_point(|p| p.0 <= time).saturating_sub(1).min(points.len() - 2);
        let ((t0, x0), (t1, x1)) = (points[i], points[i + 1]);
        let span = (t1 - t0).to_f64();
        let along = if span > 0. { ((time - t0).to_f64() / span).clamp(0., 1.) as f32 } else { 0. };
        Some((x0 + (x1 - x0) * along, staff_box))
    }

    /// A bar's staff box and where its times are drawn: the bar's start,
    /// then each note's or rest's onset (a bar rest is centred, so it
    /// doesn't count, nor do invisible spacers).
    fn anchors(
        &self,
        score: &Score,
        barlines: &[Frac],
        measure: usize,
        staff: usize,
        fallback: bool,
    ) -> Option<(StaffBox, Vec<(Frac, f32)>)> {
        let staff_box = match self.staff_box(measure, staff) {
            Some(b) => *b,
            // Past the engraving (the music grew since): its last bar. A
            // bar other staves have is one this staff is left out of (a
            // resting staff hidden on its system): no playhead there.
            None if fallback && !self.staves.iter().any(|b| b.measure == measure) => {
                *self.staves.iter().filter(|b| b.staff == staff).last()?
            }
            None => return None,
        };
        let (start, end) = (*barlines.get(measure)?, barlines.get(measure + 1).copied().unwrap_or(barlines[measure]));
        let mut points: Vec<(Frac, f32)> = Vec::new();
        for voice in &score.staves.get(staff)?.voices {
            for event in voice {
                if event.time < start
                    || event.time >= end
                    || event.length.is_zero()
                    || matches!(event.kind, Kind::BarRest | Kind::Space | Kind::Clef(_))
                {
                    continue;
                }
                let id = match &event.kind {
                    Kind::Note { chord: true, .. } => format!("{}-p0", event.id),
                    _ => event.id.clone(),
                };
                if let Some(item) = self.items.get(&id).filter(|i| i.measure == measure) {
                    points.push((event.time, item.x));
                }
            }
        }
        points.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        points.dedup_by(|b, a| a.0 == b.0);
        // Positions only move right with time (a voice's rest can sit left
        // of another's note).
        for i in 1..points.len() {
            if points[i].1 < points[i - 1].1 {
                points[i].1 = points[i - 1].1;
            }
        }
        let first_x = points.first().map(|p| p.1).unwrap_or(staff_box.left + staff_box.space * 2.);
        if points.first().is_none_or(|p| p.0 > start) {
            points.insert(
                0,
                (start, if points.is_empty() { first_x } else { (first_x - staff_box.space * 2.).max(staff_box.left + staff_box.space) }),
            );
        }
        Some((staff_box, points))
    }

    /// The diatonic pitch (steps from C0) at height `y` on a staff in
    /// `clef`: the nearest line or space.
    pub fn diatonic_at(staff: &StaffBox, clef: &str, y: f32) -> i32 {
        top_line(clef) - ((y - staff.top) / (staff.space / 2.)).round() as i32
    }

    /// The height of a diatonic pitch on a staff in `clef`.
    pub fn y_of(staff: &StaffBox, clef: &str, diatonic: i32) -> f32 {
        staff.top + (top_line(clef) - diatonic) as f32 * staff.space / 2.
    }

    /// The item nearest a point, within `reach` pixels.
    pub fn hit(&self, x: f32, y: f32, reach: f32) -> Option<&str> {
        self.items
            .iter()
            .map(|(id, item)| {
                // Noteheads extend about a space right of their origin.
                let dx = (x - (item.x + 4.)).abs();
                let dy = (y - item.y).abs();
                (id, dx * dx + dy * dy)
            })
            .filter(|(_, d)| *d <= reach * reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id.as_str())
    }

    /// The staff (and bar) under a point.
    pub fn staff_at(&self, x: f32, y: f32) -> Option<&StaffBox> {
        self.staves.iter().filter(|b| x >= b.left && x <= b.right).min_by(|a, b| {
            let distance = |s: &StaffBox| {
                if y < s.top {
                    s.top - y
                } else if y > s.bottom() {
                    y - s.bottom()
                } else {
                    0.
                }
            };
            distance(a).total_cmp(&distance(b))
        })
    }
}

/// The top line's diatonic pitch (steps from C0) in a clef.
fn top_line(clef: &str) -> i32 {
    match clef {
        "bass" => 3 * 7 + 5,
        "bass_8" => 2 * 7 + 5,
        "bass^8" => 4 * 7 + 5,
        "alto" => 4 * 7 + 4,
        "tenor" => 4 * 7 + 2,
        "baritone" => 4 * 7,
        "treble_8" => 4 * 7 + 3,
        "treble^8" => 6 * 7 + 3,
        _ => 5 * 7 + 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pitch_at_height() {
        let staff = StaffBox { measure: 0, staff: 0, left: 0., right: 100., top: 20., space: 8. };
        // Treble: the top line is F5, the bottom E4, below it D4.
        assert_eq!(Geometry::diatonic_at(&staff, "treble", 20.), 5 * 7 + 3);
        assert_eq!(Geometry::diatonic_at(&staff, "treble", 52.), 4 * 7 + 2);
        assert_eq!(Geometry::diatonic_at(&staff, "treble", 55.), 4 * 7 + 1);
        // Bass: the top line is A3; middle C is a step above the space above it.
        assert_eq!(Geometry::diatonic_at(&staff, "bass", 20. - 8.), 4 * 7);
        assert_eq!(Geometry::y_of(&staff, "treble", 4 * 7 + 2), 52.);
    }
}

fn staff_of(stack: &[(String, String)]) -> Option<usize> {
    stack
        .iter()
        .rev()
        .find(|(c, _)| c == "staff")
        .and_then(|(_, id)| id.split_once('s'))
        .and_then(|(_, n)| n.parse::<usize>().ok())
        .map(|n| n.saturating_sub(1))
}
