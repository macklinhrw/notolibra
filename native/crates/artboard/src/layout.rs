//! Layout over items' world boxes (`src/artboard/layout.ts`): the guillotine
//! packer, rows, sorted arrangements, push-to-wall, row and column, stack and
//! normalize. Each returns the translation (or scale factor) per entry, so
//! the editor applies a whole arrangement as one undo step. Rotated items
//! count by their rotated box.

use crate::geometry::{Rect, rect, union};
use std::cmp::Ordering;
use std::collections::HashMap;

/// One item as layouts see it (`Entry`).
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub r#box: Rect,
    pub scale: f64,
    pub name: String,
    pub z: String,
    pub added: f64,
}

/// A translation per entry id (`Moves`).
pub type Moves = HashMap<String, (f64, f64)>;
pub const DEFAULT_PADDING: f64 = 10.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKind {
    Name,
    Order,
    Added,
    Random,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NormalizeRule {
    Width,
    Height,
    Size,
    Area,
    Scale,
}

fn move_to(moves: &mut Moves, entry: &Entry, x: f64, y: f64) {
    moves.insert(entry.id.clone(), (x - entry.r#box.x, y - entry.r#box.y));
}
fn by_id(a: &Entry, b: &Entry) -> Ordering {
    a.id.cmp(&b.id)
}
fn bounds(entries: &[Entry]) -> Option<Rect> {
    union(entries.iter().map(|e| &e.r#box))
}
fn cmp_f64(a: f64, b: f64) -> Ordering {
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}

// ── Guillotine bin packing ───────────────────────────────────────────────

/// What [`GuillotinePacker::insert`] answers: a placed rectangle, or the
/// smallest growth in one dimension that would make room.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Insert {
    Placed(Rect),
    Grow { width: bool, by: f64 },
}

/// Best-short-side-fit placement, minimize-area splits and free-rectangle
/// merging, after the public-domain RectangleBinPack algorithms (our own
/// implementation), with no rotation (`GuillotinePacker`).
#[derive(Default)]
pub struct GuillotinePacker {
    pub free: Vec<Rect>,
}

impl GuillotinePacker {
    pub fn init(&mut self, w: f64, h: f64) {
        self.free = vec![rect(0., 0., w, h)];
    }
    pub fn insert(&mut self, w: f64, h: f64) -> Insert {
        let (mut best, mut score) = (None, f64::INFINITY);
        for (i, f) in self.free.iter().enumerate() {
            if w > f.w + 1e-9 || h > f.h + 1e-9 {
                continue;
            }
            if (f.w - w).abs() < 1e-9 && (f.h - h).abs() < 1e-9 {
                best = Some(i);
                break;
            }
            let fit = (f.w - w).min(f.h - h);
            if fit < score {
                score = fit;
                best = Some(i);
            }
        }
        let Some(best) = best else {
            let (mut grow_w, mut by) = (true, f64::INFINITY);
            for f in &self.free {
                if h <= f.h + 1e-9 && w - f.w < by {
                    by = w - f.w;
                    grow_w = true;
                }
                if w <= f.w + 1e-9 && h - f.h < by {
                    by = h - f.h;
                    grow_w = false;
                }
            }
            return if by.is_finite() { Insert::Grow { width: grow_w, by } } else { Insert::Grow { width: true, by: w } };
        };
        let f = self.free[best];
        let placed = rect(f.x, f.y, w, h);
        let (rw, rh) = (f.w - w, f.h - h);
        // Minimize area: give the larger leftover the full length of its side.
        let horizontal = w * rh > rw * h;
        let bottom = rect(f.x, f.y + h, if horizontal { f.w } else { w }, rh);
        let right = rect(f.x + w, f.y, rw, if horizontal { h } else { f.h });
        self.free.remove(best);
        if bottom.w > 1e-9 && bottom.h > 1e-9 {
            self.free.push(bottom);
        }
        if right.w > 1e-9 && right.h > 1e-9 {
            self.free.push(right);
        }
        self.merge();
        Insert::Placed(placed)
    }
    /// Fuses free rectangles that share a whole edge.
    fn merge(&mut self) {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        let mut i = 0;
        while i < self.free.len() {
            let mut j = i + 1;
            while j < self.free.len() {
                let (a, b) = (self.free[i], self.free[j]);
                let mut merged = None;
                if near(a.w, b.w) && near(a.x, b.x) {
                    if near(a.y, b.y + b.h) {
                        merged = Some(rect(a.x, a.y - b.h, a.w, a.h + b.h));
                    } else if near(a.y + a.h, b.y) {
                        merged = Some(rect(a.x, a.y, a.w, a.h + b.h));
                    }
                } else if near(a.h, b.h) && near(a.y, b.y) {
                    if near(a.x, b.x + b.w) {
                        merged = Some(rect(a.x - b.w, a.y, a.w + b.w, a.h));
                    } else if near(a.x + a.w, b.x) {
                        merged = Some(rect(a.x, a.y, a.w + b.w, a.h));
                    }
                }
                match merged {
                    Some(m) => {
                        self.free[i] = m;
                        self.free.remove(j);
                    }
                    None => j += 1,
                }
            }
            i += 1;
        }
    }
}

/// `packOptimal`: a bin shaped to the view's aspect ratio, about 5% larger
/// than the padded items, grown only in the blocked dimension (plus a slack
/// that rises each attempt) until all fit. Items keep reading order on the
/// first two attempts, then go largest first. Anchored at the old top-left;
/// padding falls to the right of and below each item.
pub fn pack_optimal(entries: &[Entry], aspect: f64, pad: f64) -> Moves {
    let mut moves = Moves::new();
    let Some(b) = bounds(entries) else { return moves };
    if entries.len() < 2 {
        return moves;
    }
    let aspect = if aspect.is_finite() && aspect > 0. { aspect } else { 1. };
    let mut order: Vec<Entry> = entries.to_vec();
    order.sort_by(|a, c| cmp_f64(a.r#box.x + a.r#box.y, c.r#box.x + c.r#box.y).then_with(|| by_id(a, c)));
    let area = 1.05 * order.iter().map(|e| (e.r#box.w + pad) * (e.r#box.h + pad)).sum::<f64>();
    let mut h = (area / aspect).sqrt();
    let mut w = h * aspect;
    let mut packer = GuillotinePacker::default();
    for attempt in 0..20 {
        if attempt >= 2 {
            order.sort_by(|a, c| cmp_f64(c.r#box.w.max(c.r#box.h), a.r#box.w.max(a.r#box.h)).then_with(|| by_id(a, c)));
        }
        packer.init(w, h);
        let (mut grow_w, mut grow_h, mut failed) = (0f64, 0f64, false);
        let mut placed = Vec::new();
        for entry in &order {
            match packer.insert(entry.r#box.w + pad, entry.r#box.h + pad) {
                Insert::Placed(r) => placed.push((entry, r)),
                Insert::Grow { width, by } => {
                    failed = true;
                    if width {
                        grow_w = grow_w.max(by);
                    } else {
                        grow_h = grow_h.max(by);
                    }
                }
            }
        }
        if !failed {
            for (entry, r) in placed {
                move_to(&mut moves, entry, b.x + r.x, b.y + r.y);
            }
            return moves;
        }
        let slack = 0.02 * w.max(h) * (attempt + 1) as f64;
        if grow_w != 0. {
            w += slack + grow_w;
        }
        if grow_h != 0. {
            h += slack + grow_h;
        }
    }
    // Never leave items where they were: fall back to rows.
    flow_rows(&order, aspect, pad)
}

/// `flowRows`: row-wrapped flow in list order, rows as wide as the view's
/// shape suggests; each row as tall as its tallest item.
pub fn flow_rows(entries: &[Entry], aspect: f64, pad: f64) -> Moves {
    let mut moves = Moves::new();
    let Some(b) = bounds(entries) else { return moves };
    if entries.len() < 2 {
        return moves;
    }
    let aspect = if aspect.is_finite() && aspect > 0. { aspect } else { 1. };
    let sum_w: f64 = entries.iter().map(|e| e.r#box.w).sum();
    let max_h = entries.iter().map(|e| e.r#box.h).fold(f64::NEG_INFINITY, f64::max);
    let limit = (max_h * sum_w / aspect).sqrt() * aspect;
    let (mut x, mut y, mut row_width, mut row_height) = (b.x, b.y, 0., 0f64);
    for entry in entries {
        move_to(&mut moves, entry, x, y);
        row_width += entry.r#box.w;
        row_height = row_height.max(entry.r#box.h);
        if row_width >= limit {
            x = b.x;
            y += row_height + pad;
            row_width = 0.;
            row_height = 0.;
        } else {
            x += entry.r#box.w + pad;
        }
    }
    moves
}

/// `Intl.Collator(undefined, { sensitivity: 'base', numeric: true })`, closely:
/// letters compared by base letter (case and accents ignored), runs of
/// digits by value.
pub fn collate(a: &str, b: &str) -> Ordering {
    use unicode_normalization::UnicodeNormalization as _;
    use unicode_normalization::char::is_combining_mark;
    let fold = |s: &str| -> Vec<char> { s.nfd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase).collect() };
    let (a, b) = (fold(a), fold(b));
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < a.len() && a[i].is_ascii_digit() {
                i += 1;
            }
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let da: String = a[si..i].iter().collect::<String>().trim_start_matches('0').to_owned();
            let db: String = b[sj..j].iter().collect::<String>().trim_start_matches('0').to_owned();
            let order = da.len().cmp(&db.len()).then_with(|| da.cmp(&db));
            if order != Ordering::Equal {
                return order;
            }
            continue;
        }
        let order = a[i].cmp(&b[j]);
        if order != Ordering::Equal {
            return order;
        }
        i += 1;
        j += 1;
    }
    (a.len() - i).cmp(&(b.len() - j))
}

/// `arrange`: sorted flows; `Random` shuffles with `random` (0 ≤ r < 1).
pub fn arrange(entries: &[Entry], kind: SortKind, aspect: f64, descending: bool, pad: f64, random: &mut dyn FnMut() -> f64) -> Moves {
    let mut order: Vec<Entry> = entries.to_vec();
    if kind == SortKind::Random {
        for i in (1..order.len()).rev() {
            let j = ((random() * (i + 1) as f64).floor() as usize).min(i);
            order.swap(i, j);
        }
    } else {
        match kind {
            SortKind::Name => order.sort_by(|a, b| collate(&a.name, &b.name).then_with(|| by_id(a, b))),
            SortKind::Order => order.sort_by(|a, b| a.z.cmp(&b.z).then_with(|| by_id(a, b))),
            _ => order.sort_by(|a, b| cmp_f64(a.added, b.added).then_with(|| by_id(a, b))),
        }
        if descending {
            order.reverse();
        }
    }
    flow_rows(&order, aspect, pad)
}

/// `alignPush`: items slide toward the selection's edge, nearest first, and
/// stop one padding short of items already placed in their path.
pub fn align_push(entries: &[Entry], side: Side, pad: f64) -> Moves {
    let mut moves = Moves::new();
    let Some(b) = bounds(entries) else { return moves };
    if entries.len() < 2 {
        return moves;
    }
    let horizontal = matches!(side, Side::Left | Side::Right);
    let forward = matches!(side, Side::Left | Side::Top);
    let start = |r: &Rect| if horizontal { r.x } else { r.y };
    let length = |r: &Rect| if horizontal { r.w } else { r.h };
    let cross = |r: &Rect| if horizontal { (r.y, r.h) } else { (r.x, r.w) };
    let mut order: Vec<&Entry> = entries.iter().collect();
    order.sort_by(|a, c| {
        let key = if forward {
            start(&a.r#box) - start(&c.r#box)
        } else {
            start(&c.r#box) + length(&c.r#box) - start(&a.r#box) - length(&a.r#box)
        };
        cmp_f64(key, 0.).then_with(|| by_id(a, c))
    });
    let mut placed: Vec<Rect> = Vec::new();
    for entry in order {
        let (c0, cl) = cross(&entry.r#box);
        let size = length(&entry.r#box);
        // `edge` is the near side for left/top and the far side for right/bottom.
        let mut edge = if forward {
            if horizontal { b.x } else { b.y }
        } else if horizontal {
            b.x + b.w
        } else {
            b.y + b.h
        };
        let mut scan = true;
        let mut guard = 0;
        while scan && guard < 10_000 {
            guard += 1;
            scan = false;
            for other in &placed {
                let (o0, ol) = cross(other);
                if !(c0 < o0 + ol && o0 < c0 + cl) {
                    continue;
                }
                let os = start(other);
                let oe = os + length(other);
                let mine0 = if forward { edge } else { edge - size };
                let mine1 = mine0 + size;
                if mine0 < oe + pad - 1e-9 && os - pad < mine1 - 1e-9 {
                    edge = if forward { oe + pad } else { os - pad };
                    scan = true;
                }
            }
        }
        let offset = if forward { edge } else { edge - size };
        let placed_box = if horizontal { Rect { x: offset, ..entry.r#box } } else { Rect { y: offset, ..entry.r#box } };
        placed.push(placed_box);
        move_to(&mut moves, entry, placed_box.x, placed_box.y);
    }
    moves
}

/// `distribute`: a row (or column) in left-to-right order with equal padding
/// gaps, centred on the largest item's line.
pub fn distribute(entries: &[Entry], horizontal: bool, pad: f64) -> Moves {
    let mut moves = Moves::new();
    let Some(b) = bounds(entries) else { return moves };
    if entries.len() < 2 {
        return moves;
    }
    let mut order: Vec<&Entry> = entries.iter().collect();
    order
        .sort_by(|a, c| (if horizontal { cmp_f64(a.r#box.x, c.r#box.x) } else { cmp_f64(a.r#box.y, c.r#box.y) }).then_with(|| by_id(a, c)));
    let mut reference = order[0];
    for entry in &order {
        if if horizontal { entry.r#box.w > reference.r#box.w } else { entry.r#box.h > reference.r#box.h } {
            reference = entry;
        }
    }
    let line = if horizontal { reference.r#box.y + reference.r#box.h / 2. } else { reference.r#box.x + reference.r#box.w / 2. };
    let mut at = if horizontal { b.x } else { b.y };
    for entry in order {
        if horizontal {
            move_to(&mut moves, entry, at, line - entry.r#box.h / 2.);
            at += entry.r#box.w + pad;
        } else {
            move_to(&mut moves, entry, line - entry.r#box.w / 2., at);
            at += entry.r#box.h + pad;
        }
    }
    moves
}

/// `stack`: piles everything on the selection's centre; painting order is unchanged.
pub fn stack(entries: &[Entry]) -> Moves {
    let mut moves = Moves::new();
    let Some(b) = bounds(entries) else { return moves };
    if entries.len() < 2 {
        return moves;
    }
    let (cx, cy) = (b.x + b.w / 2., b.y + b.h / 2.);
    for entry in entries {
        move_to(&mut moves, entry, cx - entry.r#box.w / 2., cy - entry.r#box.h / 2.);
    }
    moves
}

/// `normalize`: uniform scale factors so a metric matches the average, or the
/// first item's value (`first`).
pub fn normalize(entries: &[Entry], rule: NormalizeRule, first: bool) -> HashMap<String, f64> {
    let mut factors = HashMap::new();
    if entries.len() < 2 {
        return factors;
    }
    let metric = |e: &Entry| match rule {
        NormalizeRule::Width => e.r#box.w,
        NormalizeRule::Height => e.r#box.h,
        NormalizeRule::Size => e.r#box.w.max(e.r#box.h),
        NormalizeRule::Area => e.r#box.w * e.r#box.h,
        NormalizeRule::Scale => e.scale,
    };
    let values: Vec<f64> = entries.iter().map(metric).collect();
    let target = if first { values[0] } else { values.iter().sum::<f64>() / values.len() as f64 };
    for (entry, value) in entries.iter().zip(values) {
        // Zero, negative and NaN metrics are skipped.
        if value.partial_cmp(&0.) != Some(Ordering::Greater) || target.partial_cmp(&0.) != Some(Ordering::Greater) {
            continue;
        }
        factors.insert(entry.id.clone(), if rule == NormalizeRule::Area { (target / value).sqrt() } else { target / value });
    }
    factors
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, x: f64, y: f64, w: f64, h: f64) -> Entry {
        Entry { id: id.into(), r#box: rect(x, y, w, h), scale: 1., name: id.into(), z: "a0".into(), added: 0. }
    }
    fn overlap(a: &Rect, b: &Rect) -> bool {
        a.x < b.x + b.w - 1e-6 && b.x < a.x + a.w - 1e-6 && a.y < b.y + b.h - 1e-6 && b.y < a.y + a.h - 1e-6
    }
    fn placed(moves: &Moves, list: &[Entry]) -> Vec<Rect> {
        list.iter()
            .map(|e| {
                let (dx, dy) = moves.get(&e.id).copied().unwrap_or((0., 0.));
                Rect { x: e.r#box.x + dx, y: e.r#box.y + dy, ..e.r#box }
            })
            .collect()
    }
    fn entries() -> Vec<Entry> {
        [[300., 200.], [120., 400.], [250., 250.], [80., 60.], [500., 120.], [90., 90.], [200., 310.], [150., 75.]]
            .iter()
            .enumerate()
            .map(|(i, [w, h])| entry(&format!("e{i}"), i as f64 * 37., i as f64 * 11., *w, *h))
            .collect()
    }

    #[test]
    fn packs_without_overlaps_anchored() {
        let list = entries();
        let boxes = placed(&pack_optimal(&list, 16. / 9., 10.), &list);
        for i in 0..boxes.len() {
            for j in i + 1..boxes.len() {
                assert!(!overlap(&Rect { w: boxes[i].w + 10., h: boxes[i].h + 10., ..boxes[i] }, &boxes[j]));
            }
        }
        let extent = union(&boxes).unwrap();
        let before = union(list.iter().map(|e| &e.r#box)).unwrap();
        assert!((extent.x - before.x).abs() < 1e-6 && (extent.y - before.y).abs() < 1e-6);
        let wide = union(&placed(&pack_optimal(&list, 3., 10.), &list)).unwrap();
        let tall = union(&placed(&pack_optimal(&list, 0.4, 10.), &list)).unwrap();
        assert!(wide.w / wide.h > tall.w / tall.h);
    }

    #[test]
    fn packer_reports_growth() {
        let mut packer = GuillotinePacker::default();
        packer.init(100., 100.);
        assert_eq!(packer.insert(100., 50.), Insert::Placed(rect(0., 0., 100., 50.)));
        assert_eq!(packer.insert(100., 50.), Insert::Placed(rect(0., 50., 100., 50.)));
        assert!(matches!(packer.insert(40., 10.), Insert::Grow { .. }));
    }

    #[test]
    fn flows_rows_and_reverses() {
        let mut list = vec![entry("b", 0., 0., 100., 100.), entry("a", 500., 0., 100., 100.), entry("c", 900., 0., 100., 100.)];
        list[2].name = "C".into();
        let mut never = || 0.;
        let moves = arrange(&list, SortKind::Name, 10., false, 10., &mut never);
        let x = |m: &Moves, i: usize| list[i].r#box.x + m[&list[i].id].0;
        assert!(x(&moves, 1) < x(&moves, 0) && x(&moves, 0) < x(&moves, 2));
        let reversed = arrange(&list, SortKind::Name, 10., true, 10., &mut never);
        assert_eq!(x(&reversed, 2), 0.);
        let squares: Vec<Entry> =
            entries()[..4].iter().map(|e| Entry { r#box: Rect { w: 100., h: 100., ..e.r#box }, ..e.clone() }).collect();
        let rows = placed(&flow_rows(&squares, 1., 10.), &squares);
        let mut ys: Vec<f64> = rows.iter().map(|r| r.y).collect();
        ys.dedup();
        assert!(ys.len() > 1);
    }

    #[test]
    fn pushes_to_a_wall() {
        let list = vec![entry("a", 0., 0., 100., 100.), entry("b", 300., 20., 100., 100.), entry("c", 600., 400., 50., 50.)];
        let boxes = placed(&align_push(&list, Side::Left, 10.), &list);
        assert_eq!([boxes[0].x, boxes[1].x, boxes[2].x], [0., 110., 0.]);
        assert_eq!(boxes.iter().map(|b| b.y).collect::<Vec<_>>(), [0., 20., 400.]);
        let right = placed(&align_push(&list, Side::Right, 10.), &list);
        assert_eq!([right[2].x + right[2].w, right[1].x + right[1].w, right[0].x + right[0].w], [650., 650., 540.]);
    }

    #[test]
    fn distributes_stacks_and_normalizes() {
        let list = vec![entry("a", 0., 0., 100., 40.), entry("b", 50., 100., 30., 200.), entry("c", 400., 0., 60., 60.)];
        let mut row = placed(&distribute(&list, true, 10.), &list);
        row.sort_by(|p, q| cmp_f64(p.x, q.x));
        assert_eq!(row[1].x - (row[0].x + row[0].w), 10.);
        assert_eq!(row[2].x - (row[1].x + row[1].w), 10.);
        let piled = placed(&stack(&list), &list);
        assert!(piled.iter().all(|b| b.x + b.w / 2. == piled[0].x + piled[0].w / 2.));
        let heights = normalize(&list, NormalizeRule::Height, false);
        assert!((40. * heights["a"] - 100.).abs() < 1e-6 && (200. * heights["b"] - 100.).abs() < 1e-6);
        let areas = normalize(&list, NormalizeRule::Area, true);
        assert_eq!(heights.len(), 3);
        assert_eq!(areas["a"], 1.);
        assert!((30. * 200. * areas["b"].powi(2) - 4000.).abs() < 1e-6);
    }

    #[test]
    fn collates_numerically_and_by_base_letter() {
        assert_eq!(collate("img 2", "img 10"), Ordering::Less);
        assert_eq!(collate("b", "C"), Ordering::Less);
        assert_eq!(collate("é", "e"), Ordering::Equal);
    }
}
