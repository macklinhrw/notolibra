//! The text layer, as the Electron app's PDF.js `TextLayer` builds it: one
//! span per text item, placed and stretched the way `#appendText` and
//! `#layout` place them, measured in the browser's fallback fonts. Here the
//! spans are geometry only: hit testing for selection, the rectangles a
//! selection, a search match or a note's highlight covers, and the
//! passages (`selectedPassages`) whose `selection=` tuples both apps share.
//!
//! Geometry is in page units: PDF points, y down from the top-left of the
//! page's view box, before rotation (the text layer's own space; the pane
//! rotates and scales it for display with [`to_display`]).

use super::links::{Passage, Selection};
use super::model::{PageText, TextItem};

/// The CSS generic families PDF.js gives text (`fontFamily`), as Chromium on
/// macOS resolves them (Helvetica, Times, Courier).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    Sans,
    Serif,
    Mono,
}

impl Family {
    pub fn from_css(family: &str) -> Family {
        match family {
            "serif" => Family::Serif,
            "monospace" => Family::Mono,
            _ => Family::Sans,
        }
    }

    pub fn font_name(self) -> &'static str {
        match self {
            Family::Sans => "Helvetica",
            Family::Serif => "Times",
            Family::Mono => "Courier",
        }
    }
}

/// Font measurement, from the UI's text system (or a stand-in in tests).
pub trait Measure {
    /// The x position of each UTF-16 offset of `text` (`units + 1` values,
    /// from 0) at a font size of 1, with kerning and ligatures as shaping
    /// gives them.
    fn edges(&mut self, family: Family, text: &str) -> Vec<f64>;
    /// The font's ascent and descent at size 1 (both positive).
    fn metrics(&mut self, family: Family) -> (f64, f64);
}

/// One span's box.
#[derive(Clone, Debug)]
pub struct ItemBox {
    pub left: f64,
    pub top: f64,
    /// Radians, clockwise in page units.
    pub angle: f64,
    /// UTF-16 offset → distance from `left` along the baseline.
    pub edges: Vec<f64>,
    /// The text's box across the baseline, from `top`: where a selection of
    /// it is painted (the font's content area within a `line-height: 1` box).
    pub content_top: f64,
    pub content_height: f64,
}

impl ItemBox {
    pub fn width(&self) -> f64 {
        self.edges.last().copied().unwrap_or(0.)
    }

    /// A point in the span's own axes.
    fn local(&self, x: f64, y: f64) -> (f64, f64) {
        let (dx, dy) = (x - self.left, y - self.top);
        let (sin, cos) = self.angle.sin_cos();
        (dx * cos + dy * sin, -dx * sin + dy * cos)
    }

    fn page_point(&self, u: f64, v: f64) -> (f64, f64) {
        let (sin, cos) = self.angle.sin_cos();
        (self.left + u * cos - v * sin, self.top + u * sin + v * cos)
    }

    /// The page-unit bounding rectangle of UTF-16 offsets `from..to`.
    pub fn range_rect(&self, from: u32, to: u32) -> [f64; 4] {
        let at = |offset: u32| self.edges.get(offset as usize).copied().unwrap_or_else(|| self.width());
        let (u0, u1) = (at(from), at(to));
        let (v0, v1) = (self.content_top, self.content_top + self.content_height);
        let corners = [self.page_point(u0, v0), self.page_point(u1, v0), self.page_point(u0, v1), self.page_point(u1, v1)];
        let xs = corners.iter().map(|c| c.0);
        let ys = corners.iter().map(|c| c.1);
        let (x0, x1) = (xs.clone().fold(f64::MAX, f64::min), xs.fold(f64::MIN, f64::max));
        let (y0, y1) = (ys.clone().fold(f64::MAX, f64::min), ys.fold(f64::MIN, f64::max));
        [x0, y0, x1 - x0, y1 - y0]
    }

    /// The offset nearest `u` along the baseline.
    fn offset_at(&self, u: f64) -> u32 {
        let mut best = 0;
        let mut distance = f64::MAX;
        for (offset, edge) in self.edges.iter().enumerate() {
            let d = (edge - u).abs();
            if d < distance {
                distance = d;
                best = offset;
            }
        }
        best as u32
    }
}

/// A page's spans; `None` for empty items (the text layer appends no span
/// for them, only their line break). Spans group into visual lines and
/// lines into blocks (a column's run of lines), as PDF Expert's page
/// content does (words → lines → blocks), so a point between spans finds
/// the line it's on in its own column, never a line of the next column
/// that happens to share its height.
pub struct PageGeometry {
    pub boxes: Vec<Option<ItemBox>>,
    pub lines: Vec<Line>,
    pub blocks: Vec<Block>,
    /// Each span's line.
    line_of: Vec<Option<usize>>,
}

/// Spans along one baseline band, consecutive in reading order.
#[derive(Clone, Debug)]
pub struct Line {
    pub items: Vec<usize>,
    /// Page units `[x, y, w, h]`: the spans' painted boxes together.
    pub rect: [f64; 4],
    /// Upright text (rotated spans each make a line of their own).
    pub upright: bool,
}

/// Lines stacked one under another with overlapping extents: a paragraph
/// or a column's run of them.
#[derive(Clone, Debug)]
pub struct Block {
    pub lines: std::ops::Range<usize>,
    pub rect: [f64; 4],
}

fn union(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let (x0, y0) = (a[0].min(b[0]), a[1].min(b[1]));
    let (x1, y1) = ((a[0] + a[2]).max(b[0] + b[2]), (a[1] + a[3]).max(b[1] + b[3]));
    [x0, y0, x1 - x0, y1 - y0]
}

/// How far `[a0, a1]` and `[b0, b1]` overlap (negative: the gap between).
fn overlap(a0: f64, a1: f64, b0: f64, b1: f64) -> f64 {
    a1.min(b1) - a0.max(b0)
}

/// The distance from `v` to `[a, b]` (0 inside).
fn outside(v: f64, a: f64, b: f64) -> f64 {
    if v < a {
        a - v
    } else if v > b {
        v - b
    } else {
        0.
    }
}

impl PageGeometry {
    fn new(boxes: Vec<Option<ItemBox>>) -> PageGeometry {
        let mut lines: Vec<Line> = Vec::new();
        let mut line_of = vec![None; boxes.len()];
        for (index, item) in boxes.iter().enumerate() {
            let Some(item) = item else { continue };
            let rect = item.range_rect(0, item.edges.len().saturating_sub(1) as u32);
            let upright = item.angle.abs() < 1e-3;
            let joins = lines.last().is_some_and(|line| {
                let r = line.rect;
                let height = r[3].min(rect[3]).max(1e-6);
                // On the line's band (a superscript or a smaller font
                // still overlaps it), to its right, and no further than
                // a wide space or two: a table's next cell, or the next
                // column at the same height, starts a line of its own.
                line.upright
                    && upright
                    && overlap(r[1], r[1] + r[3], rect[1], rect[1] + rect[3]) >= 0.3 * height
                    && rect[0] >= r[0] + r[2] - 0.5 * r[3].max(rect[3])
                    && rect[0] - (r[0] + r[2]) <= 1.5 * r[3].max(rect[3])
            });
            if joins {
                let line = lines.last_mut().unwrap();
                line.items.push(index);
                line.rect = union(line.rect, rect);
            } else {
                lines.push(Line { items: vec![index], rect, upright });
            }
            line_of[index] = Some(lines.len() - 1);
        }
        let mut blocks: Vec<Block> = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            let r = line.rect;
            let joins = blocks.last().is_some_and(|block| {
                let last = &lines[block.lines.end - 1];
                let l = last.rect;
                // Below the block's last line, within about a line's
                // height, and mostly within the block across (a centred
                // page number under a column starts its own).
                last.upright
                    && line.upright
                    && r[1] >= l[1]
                    && r[1] - (l[1] + l[3]) <= 0.8 * l[3].max(r[3])
                    && overlap(block.rect[0], block.rect[0] + block.rect[2], r[0], r[0] + r[2]) >= 0.5 * r[2].min(block.rect[2])
            });
            if joins {
                let block = blocks.last_mut().unwrap();
                block.lines.end = index + 1;
                block.rect = union(block.rect, r);
            } else {
                blocks.push(Block { lines: index..index + 1, rect: r });
            }
        }
        PageGeometry { boxes, lines, blocks, line_of }
    }

    /// The line a span is on.
    pub fn line_of(&self, item: usize) -> Option<usize> {
        self.line_of.get(item).copied().flatten()
    }
}

/// `Util.transform`.
fn transform(m1: &[f64; 6], m2: &[f64; 6]) -> [f64; 6] {
    super::engine::multiply(m1, m2)
}

/// `toFixed(2)`.
fn fixed2(value: f64) -> f64 {
    (value * 100.).round() / 100.
}

/// Builds the spans of `text` (`#appendText` then `#layout`).
pub fn geometry(text: &PageText, measure: &mut dyn Measure) -> PageGeometry {
    let [x0, y0, x1, y1] = text.view;
    let (page_width, page_height) = (x1 - x0, y1 - y0);
    let flip = [1., 0., 0., -1., -x0, y0 + page_height];
    let mut ascents: std::collections::HashMap<Family, f64> = Default::default();
    let boxes = text
        .items
        .iter()
        .map(|item| {
            if item.text.is_empty() {
                return None;
            }
            let style = text.styles.get(&item.font);
            let family = Family::from_css(style.map_or("sans-serif", |s| s.family.as_str()));
            let vertical = style.is_some_and(|s| s.vertical);
            let tx = transform(&flip, &item.transform);
            let mut angle = tx[1].atan2(tx[0]);
            if vertical {
                angle += std::f64::consts::FRAC_PI_2;
            }
            let font_height = tx[2].hypot(tx[3]);
            // `#getAscent`: the family's ascent over its ascent plus descent.
            let ratio = *ascents.entry(family).or_insert_with(|| {
                let (a, d) = measure.metrics(family);
                if a > 0. {
                    a / (a + d)
                } else {
                    style.map_or(0.8, |s| {
                        if s.ascent != 0. {
                            s.ascent
                        } else if s.descent != 0. {
                            1. + s.descent
                        } else {
                            0.8
                        }
                    })
                }
            });
            let ascent = font_height * ratio;
            let (left, top) =
                if angle == 0. { (tx[4], tx[5] - ascent) } else { (tx[4] + ascent * angle.sin(), tx[5] - ascent * angle.cos()) };
            // Positions are percentages to two places; the font height to two.
            let left = fixed2(100. * left / page_width) / 100. * page_width;
            let top = fixed2(100. * top / page_height) / 100. * page_height;
            let font_height = fixed2(font_height);
            let mut edges: Vec<f64> = measure.edges(family, &item.text).into_iter().map(|e| e * font_height).collect();
            let measured = edges.last().copied().unwrap_or(0.);
            if scaled(item) && measured > 0. {
                let target = if vertical { item.height } else { item.width };
                let scale_x = target / measured;
                for edge in &mut edges {
                    *edge *= scale_x;
                }
            }
            let (a, d) = measure.metrics(family);
            let content = (a + d) * font_height;
            let content_top = (font_height - content) / 2.;
            Some(ItemBox { left, top, angle, edges, content_top, content_height: content })
        })
        .collect();
    PageGeometry::new(boxes)
}

/// `shouldScaleText`.
fn scaled(item: &TextItem) -> bool {
    if item.units > 1 {
        return true;
    }
    let (sx, sy) = (item.transform[0].abs(), item.transform[3].abs());
    item.text != " " && item.transform[0] != item.transform[3] && sx != sy && sx.max(sy) / sx.min(sy) > 1.5
}

/// A position in the text: a page, an item and a UTF-16 offset in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TextPos {
    pub page: usize,
    pub item: usize,
    pub offset: u32,
}

/// The span and offset under a page-unit point, if it's over text.
pub fn hit(geometry: &PageGeometry, x: f64, y: f64) -> Option<(usize, u32)> {
    let mut best = None;
    for (index, item) in geometry.boxes.iter().enumerate() {
        let Some(item) = item else { continue };
        let (u, v) = item.local(x, y);
        if u >= 0. && u <= item.width() && v >= item.content_top && v <= item.content_top + item.content_height {
            best = Some((index, item.offset_at(u)));
        }
    }
    best
}

/// Where a press or drag at a page-unit point puts a selection's end, as
/// PDF Expert resolves a point (page → block → line → character): the span
/// under it; else, in the block the point is in (or the nearest block),
/// the line whose band is nearest the point, and on it the nearest
/// character. Between two lines of a column the point stays in that
/// column, and past a short line's end it ends that line.
pub fn nearest(geometry: &PageGeometry, x: f64, y: f64) -> Option<(usize, u32)> {
    if let Some(found) = hit(geometry, x, y) {
        return Some(found);
    }
    // Outside every block, height counts double: level with a heading's
    // end is nearer that heading than the paragraph a little below.
    let distance = |r: &[f64; 4]| outside(x, r[0], r[0] + r[2]).hypot(2. * outside(y, r[1], r[1] + r[3]));
    // The block: one the point is in (several overlap rarely: the one
    // with a line nearest the point), else the nearest.
    let line_distance = |line: &Line| {
        let r = line.rect;
        (outside(y, r[1], r[1] + r[3]), outside(x, r[0], r[0] + r[2]))
    };
    let block = geometry
        .blocks
        .iter()
        .map(|block| {
            let d = distance(&block.rect);
            let inner = geometry.lines[block.lines.clone()].iter().map(|l| line_distance(l).0).fold(f64::MAX, f64::min);
            (d, inner, block)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)))?
        .2;
    // The line: the nearest band, then the nearest across.
    let line = geometry.lines[block.lines.clone()].iter().min_by(|a, b| {
        let (a, b) = (line_distance(a), line_distance(b));
        a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
    })?;
    // The span on it nearest along the baseline, and the offset there.
    let mut best: Option<(f64, usize, u32)> = None;
    for &index in &line.items {
        let Some(item) = &geometry.boxes[index] else { continue };
        let (u, _) = item.local(x, y);
        let along = outside(u, 0., item.width());
        if best.is_none_or(|b| along < b.0) {
            best = Some((along, index, item.offset_at(u.clamp(0., item.width()))));
        }
    }
    best.map(|(_, index, offset)| (index, offset))
}

/// The page-unit rectangles that paint item ranges (`(item, from, to)`, in
/// order) as PDF Expert paints a selection: one per visual line, from the
/// first range's start to the last range's end on it, so the spaces between
/// spans are covered, and the line's full height, so a line is one even
/// band. Bands of neighbouring lines that overlap, or leave leading
/// between them (under three quarters of a line), meet halfway, so a paragraph
/// paints as one shape; overlapping bands of one baseline merge. Nothing
/// is painted twice.
pub fn paint_rects(geometry: &PageGeometry, ranges: impl IntoIterator<Item = (usize, u32, u32)>) -> Vec<[f64; 4]> {
    let mut out: Vec<(Option<usize>, [f64; 4])> = Vec::new();
    for (item, from, to) in ranges {
        let Some(Some(b)) = geometry.boxes.get(item) else { continue };
        if to <= from {
            continue;
        }
        let r = b.range_rect(from, to);
        if !(r[2] > 0. && r[3] > 0.) {
            continue;
        }
        match geometry.line_of(item).map(|l| (l, &geometry.lines[l])) {
            Some((index, line)) if line.upright => {
                let band = [r[0], line.rect[1], r[2], line.rect[3]];
                match out.last_mut() {
                    Some((Some(last), rect)) if *last == index => *rect = union(*rect, band),
                    _ => out.push((Some(index), band)),
                }
            }
            _ => out.push((None, r)),
        }
    }
    let mut rects: Vec<[f64; 4]> = Vec::with_capacity(out.len());
    for (_, mut r) in out {
        // Merge into a band it mostly shares a baseline with.
        if let Some(same) = rects.iter_mut().find(|q| {
            overlap(q[0], q[0] + q[2], r[0], r[0] + r[2]) >= 0. && overlap(q[1], q[1] + q[3], r[1], r[1] + r[3]) >= 0.5 * q[3].min(r[3])
        }) {
            *same = union(*same, r);
            continue;
        }
        // Meet the bands it overlaps, or nearly touches, halfway.
        for q in rects.iter_mut() {
            if overlap(q[0], q[0] + q[2], r[0], r[0] + r[2]) <= 0. {
                continue;
            }
            let shared = overlap(q[1], q[1] + q[3], r[1], r[1] + r[3]);
            if shared <= -0.75 * q[3].min(r[3]) {
                continue;
            }
            if q[1] <= r[1] {
                let middle = r[1] + shared / 2.;
                q[3] = middle - q[1];
                r[3] = r[1] + r[3] - middle;
                r[1] = middle;
            } else {
                let middle = q[1] + shared / 2.;
                r[3] = middle - r[1];
                q[3] = q[1] + q[3] - middle;
                q[1] = middle;
            }
        }
        rects.push(r);
    }
    rects.retain(|r| r[2] > 0. && r[3] > 0.);
    rects
}

/// `selectedPassages` for a selection from `start` to `end` (ordered):
/// per page, the first and last non-empty items it touches and the
/// offsets in them, with the text between (line breaks as `\n`, trimmed).
pub fn passages(start: TextPos, end: TextPos, pages: &dyn Fn(usize) -> Option<std::sync::Arc<PageText>>) -> Vec<Passage> {
    let mut out = Vec::new();
    if start >= end {
        return out;
    }
    for page in start.page..=end.page {
        let Some(text) = pages(page) else { continue };
        let items = &text.items;
        let from = if page == start.page { (start.item, start.offset) } else { (0, 0) };
        let to = if page == end.page { (end.item, end.offset) } else { (items.len(), 0) };
        // Non-empty items the range intersects.
        let touched: Vec<usize> = (0..items.len())
            .filter(|&i| {
                if items[i].text.is_empty() {
                    return false;
                }
                let after_start = i > from.0 || (i == from.0 && from.1 <= items[i].units);
                let before_end = i < to.0 || (i == to.0 && to.1 > 0);
                after_start && before_end
            })
            .collect();
        let (Some(&first), Some(&last)) = (touched.first(), touched.last()) else { continue };
        let b = if first == from.0 { from.1.min(items[first].units) } else { 0 };
        let d = if last == to.0 { to.1.min(items[last].units) } else { items[last].units };
        let selection: Selection = [first as u32, b, last as u32, d];
        let text = passage_text(items, selection).trim().to_owned();
        if !text.is_empty() {
            out.push(Passage { page: page as u32 + 1, selection, text });
        }
    }
    out
}

/// The text a selection tuple covers (`passageRange(…).cloneContents()`,
/// `<br>` as `\n`), untrimmed.
pub fn passage_text(items: &[TextItem], selection: Selection) -> String {
    let [a, b, c, d] = selection.map(|v| v as usize);
    let mut out = String::new();
    for i in a..=c.min(items.len().saturating_sub(1)) {
        let item = &items[i];
        let from = if i == a { b } else { 0 };
        let to = if i == c { d } else { item.units as usize };
        out.push_str(&utf16_slice(&item.text, from, to));
        if item.has_eol && i < c {
            out.push('\n');
        }
    }
    out
}

/// `text`'s UTF-16 units `from..to`.
pub fn utf16_slice(text: &str, from: usize, to: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let (from, to) = (from.min(units.len()), to.min(units.len()));
    if from >= to {
        return String::new();
    }
    String::from_utf16_lossy(&units[from..to])
}

/// The item ranges a selection tuple covers on its page:
/// `(item, from, to)` in UTF-16 offsets, for painting.
pub fn tuple_ranges(items: &[TextItem], selection: Selection) -> Vec<(usize, u32, u32)> {
    let [a, b, c, d] = selection;
    if items.get(a as usize).is_none() || items.get(c as usize).is_none() {
        return Vec::new();
    }
    (a..=c)
        .filter_map(|i| {
            let item = &items[i as usize];
            let from = if i == a { b } else { 0 };
            let to = if i == c { d } else { item.units };
            (to > from && !item.text.is_empty()).then_some((i as usize, from, to.min(item.units)))
        })
        .collect()
}

/// Item ranges with a colour each, flattened so no character is covered
/// twice: where ranges overlap, the later one's colour wins. Returns each
/// colour's ranges in order, for [`paint_rects`]. Highlights of the same
/// words from several notes paint once, not darker (Macklin, October 25,
/// 2026: "shouldn't get double strength highlighted").
pub fn layered<C: Clone + PartialEq>(spans: &[(usize, u32, u32, C)]) -> Vec<(C, Vec<(usize, u32, u32)>)> {
    let mut items: Vec<usize> = spans.iter().filter(|s| s.2 > s.1).map(|s| s.0).collect();
    items.sort_unstable();
    items.dedup();
    let mut out: Vec<(C, Vec<(usize, u32, u32)>)> = Vec::new();
    for item in items {
        let on: Vec<&(usize, u32, u32, C)> = spans.iter().filter(|s| s.0 == item && s.2 > s.1).collect();
        let mut cuts: Vec<u32> = on.iter().flat_map(|s| [s.1, s.2]).collect();
        cuts.sort_unstable();
        cuts.dedup();
        let mut run: Option<(u32, u32, &C)> = None;
        let flush = |run: Option<(u32, u32, &C)>, out: &mut Vec<(C, Vec<(usize, u32, u32)>)>| {
            if let Some((from, to, color)) = run {
                match out.iter_mut().find(|(c, _)| c == color) {
                    Some((_, ranges)) => ranges.push((item, from, to)),
                    None => out.push((color.clone(), vec![(item, from, to)])),
                }
            }
        };
        for pair in cuts.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            let top = on.iter().rev().find(|s| s.1 <= from && to <= s.2).map(|s| &s.3);
            run = match (run, top) {
                (Some((start, end, color)), Some(top)) if end == from && color == top => Some((start, to, color)),
                (run, top) => {
                    flush(run, &mut out);
                    top.map(|top| (from, to, top))
                }
            };
        }
        flush(run, &mut out);
    }
    out
}

/// Whether a selection tuple still fits the page's items (outdated links
/// still open their page, unhighlighted).
pub fn tuple_valid(items: &[TextItem], selection: Selection) -> bool {
    let [a, b, c, d] = selection;
    match (items.get(a as usize), items.get(c as usize)) {
        (Some(first), Some(last)) => b <= first.units && d <= last.units,
        _ => false,
    }
}

/// Page units to page-local display units (before the CSS scale), for the
/// page's total rotation: the text layer rotates with the page.
pub fn to_display(x: f64, y: f64, width: f64, height: f64, rotation: i32) -> (f64, f64) {
    match rotation.rem_euclid(360) {
        90 => (height - y, x),
        180 => (width - x, height - y),
        270 => (y, width - x),
        _ => (x, y),
    }
}

/// The inverse of [`to_display`].
pub fn from_display(x: f64, y: f64, width: f64, height: f64, rotation: i32) -> (f64, f64) {
    match rotation.rem_euclid(360) {
        90 => (y, height - x),
        180 => (width - x, height - y),
        270 => (width - y, x),
        _ => (x, y),
    }
}

/// A page-unit rectangle `[x, y, w, h]` in display units.
pub fn rect_to_display(r: [f64; 4], width: f64, height: f64, rotation: i32) -> [f64; 4] {
    let (ax, ay) = to_display(r[0], r[1], width, height, rotation);
    let (bx, by) = to_display(r[0] + r[2], r[1] + r[3], width, height, rotation);
    [ax.min(bx), ay.min(by), (bx - ax).abs(), (by - ay).abs()]
}

// ---------------------------------------------------------------------------
// Search (`PDFFindController` with phrase search, case- and
// diacritic-insensitive).

/// One page's searchable text: the items joined, each with a line break
/// after it when it ends a line (`#extractText`), case-folded and with
/// whitespace runs collapsed; `origin` maps each byte back to its item and
/// UTF-16 offset.
pub struct SearchText {
    pub text: String,
    /// Per byte: the item, the UTF-16 offset and the units it covers (0 for
    /// the space standing for a line break).
    origin: Vec<(u32, u32, u8)>,
}

pub fn search_text(items: &[TextItem]) -> SearchText {
    let mut text = String::new();
    let mut origin = Vec::new();
    let mut space = true;
    for (index, item) in items.iter().enumerate() {
        let mut offset = 0u32;
        for c in item.text.chars() {
            let width = c.len_utf16() as u32;
            if c.is_whitespace() {
                if !space {
                    text.push(' ');
                    origin.push((index as u32, offset, width as u8));
                    space = true;
                }
            } else {
                for lower in fold(c) {
                    let start = text.len();
                    text.push(lower);
                    for _ in start..text.len() {
                        origin.push((index as u32, offset, width as u8));
                    }
                }
                space = false;
            }
            offset += width;
        }
        if item.has_eol && !space {
            text.push(' ');
            origin.push((index as u32, item.units, 0));
            space = true;
        }
    }
    SearchText { text, origin }
}

/// Case and the common Latin diacritics folded away.
fn fold(c: char) -> impl Iterator<Item = char> {
    let base = match c {
        'à'..='å' | 'À'..='Å' => 'a',
        'ç' | 'Ç' => 'c',
        'è'..='ë' | 'È'..='Ë' => 'e',
        'ì'..='ï' | 'Ì'..='Ï' => 'i',
        'ñ' | 'Ñ' => 'n',
        'ò'..='ö' | 'Ò'..='Ö' | 'ø' | 'Ø' => 'o',
        'ù'..='ü' | 'Ù'..='Ü' => 'u',
        'ý' | 'ÿ' | 'Ý' => 'y',
        '\u{2010}'..='\u{2014}' => '-',
        '\u{2018}' | '\u{2019}' => '\'',
        '\u{201c}' | '\u{201d}' => '"',
        other => other,
    };
    base.to_lowercase()
}

/// A search query, folded like [`search_text`].
pub fn search_query(query: &str) -> String {
    let mut out = String::new();
    let mut space = true;
    for c in query.trim().chars() {
        if c.is_whitespace() {
            if !space {
                out.push(' ');
                space = true;
            }
        } else {
            out.extend(fold(c));
            space = false;
        }
    }
    out
}

/// The matches of `query` (folded) on a page: item ranges per match.
pub fn find(page: &SearchText, query: &str) -> Vec<Vec<(usize, u32, u32)>> {
    if query.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = page.text[from..].find(query) {
        let start = from + at;
        let end = start + query.len();
        let mut ranges: Vec<(usize, u32, u32)> = Vec::new();
        let mut byte = start;
        while byte < end {
            let (item, offset, units) = page.origin[byte];
            let width = page.text[byte..].chars().next().map_or(1, char::len_utf8);
            byte += width;
            if units == 0 {
                continue;
            }
            let units = units as u32;
            match ranges.last_mut() {
                Some(last) if last.0 == item as usize && last.2 >= offset => last.2 = last.2.max(offset + units),
                _ => ranges.push((item as usize, offset, offset + units)),
            }
        }
        out.push(ranges);
        from = start + query.len().max(1);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn overlapping_highlights_paint_once() {
        // Two notes highlight overlapping words yellow; a third, later,
        // highlights some of them red.
        let spans = [(0, 0, 10, "yellow"), (0, 5, 20, "yellow"), (1, 0, 4, "yellow"), (0, 8, 12, "red")];
        assert_eq!(layered(&spans), vec![("yellow", vec![(0, 0, 8), (0, 12, 20), (1, 0, 4)]), ("red", vec![(0, 8, 12)])]);
        // Same colour, same words, twice: one range.
        assert_eq!(layered(&[(3, 2, 9, 1), (3, 2, 9, 1)]), vec![(1, vec![(3, 2, 9)])]);
        // A gap between ranges stays unpainted.
        assert_eq!(layered(&[(0, 0, 2, 1), (0, 4, 6, 1)]), vec![(1, vec![(0, 0, 2), (0, 4, 6)])]);
    }

    /// Every character 0.5 em wide; ascent 0.75, descent 0.25.
    struct Fixed;

    impl Measure for Fixed {
        fn edges(&mut self, _: Family, text: &str) -> Vec<f64> {
            (0..=text.encode_utf16().count()).map(|i| i as f64 * 0.5).collect()
        }
        fn metrics(&mut self, _: Family) -> (f64, f64) {
            (0.75, 0.25)
        }
    }

    fn item(text: &str, x: f64, y: f64, size: f64, width: f64, eol: bool) -> TextItem {
        TextItem {
            units: text.encode_utf16().count() as u32,
            text: text.into(),
            dir: "ltr".into(),
            transform: [size, 0., 0., size, x, y],
            width,
            height: size,
            has_eol: eol,
            font: "f".into(),
        }
    }

    fn fixture() -> PageText {
        let mut styles = HashMap::new();
        styles.insert(
            "f".into(),
            super::super::model::TextStyle { family: "sans-serif".into(), ascent: 0.9, descent: -0.2, vertical: false },
        );
        PageText {
            view: [0., 0., 612., 792.],
            rotate: 0,
            items: vec![
                item("Reading and remembering - 2", 60., 710., 24., 318.792, false),
                item("", 60., 650., 16., 0., true),
                item("A useful passage on page 2.", 60., 650., 16., 202.8, true),
                item("Knowledge grows through connections.", 60., 620., 16., 279.25, true),
                item("Copy a quote and return to its source.", 60., 580., 16., 267.7, false),
            ],
            styles,
        }
    }

    #[test]
    fn spans_follow_the_text_layer() {
        let page = fixture();
        let g = geometry(&page, &mut Fixed);
        assert!(g.boxes[1].is_none(), "empty items have no span");
        let span = g.boxes[2].as_ref().unwrap();
        // top = (792 − 650) − 16 × 0.75, at two decimals of a percent.
        assert!((span.left - 60.).abs() < 0.07);
        assert!((span.top - (142. - 12.)).abs() < 0.08);
        // Stretched to the item's width.
        assert!((span.width() - 202.8).abs() < 1e-9);
        assert_eq!(hit(&g, 61., 140.), Some((2, 0)));
        assert_eq!(hit(&g, 300., 140.), None);
        assert_eq!(nearest(&g, 300., 140.).map(|h| h.0), Some(2));
    }

    #[test]
    fn passages_match_selected_passages() {
        let page = std::sync::Arc::new(fixture());
        let get = |_: usize| Some(page.clone());
        let p = passages(TextPos { page: 1, item: 2, offset: 0 }, TextPos { page: 1, item: 2, offset: 27 }, &get);
        assert_eq!(p, vec![Passage { page: 2, selection: [2, 0, 2, 27], text: "A useful passage on page 2.".into() }]);
        // Starting in the empty item: the first non-empty item it touches.
        let p = passages(TextPos { page: 1, item: 1, offset: 0 }, TextPos { page: 1, item: 3, offset: 9 }, &get);
        assert_eq!(p[0].selection, [2, 0, 3, 9]);
        assert_eq!(p[0].text, "A useful passage on page 2.\nKnowledge");
        // Across pages: one passage per page.
        let p = passages(TextPos { page: 0, item: 4, offset: 5 }, TextPos { page: 1, item: 0, offset: 7 }, &get);
        assert_eq!(p.iter().map(|p| (p.page, p.selection)).collect::<Vec<_>>(), [(1, [4, 5, 4, 38]), (2, [0, 0, 0, 7])]);
        assert_eq!(
            passage_text(&page.items, [0, 0, 4, 4]),
            "Reading and remembering - 2\nA useful passage on page 2.\nKnowledge grows through connections.\nCopy"
        );
    }

    /// Two columns whose lines sit half a line apart, so every gap between
    /// two lines of one column is level with a line of the other (the
    /// paper where a drag below a line jumped to the other column).
    fn two_columns() -> PageText {
        let mut styles = HashMap::new();
        styles.insert("f".into(), super::super::model::TextStyle { family: "serif".into(), ascent: 0.9, descent: -0.2, vertical: false });
        let mut items = Vec::new();
        for (x, first) in [(50., 700.), (300., 694.)] {
            for line in 0..4 {
                let y = first - 12. * line as f64;
                // Two spans per line with a space's gap, the last line short.
                let (a, b) = if line == 3 { ("short", 25.) } else { ("words on a", 50.) };
                items.push(item(a, x, y, 10., b, false));
                items.push(item("line here", x + b + 3., y, 10., 45., true));
            }
        }
        PageText { view: [0., 0., 612., 792.], rotate: 0, items, styles }
    }

    #[test]
    fn drags_between_lines_stay_in_their_column() {
        let g = geometry(&two_columns(), &mut Fixed);
        assert_eq!(g.lines.len(), 8, "one line per baseline per column");
        assert_eq!(g.blocks.len(), 2, "one block per column");
        // Right column, first line at baseline 694: its band is 90.5–100.5,
        // the next 102.5–112.5; the left column's second line (96.5–106.5)
        // covers the gap between them.
        let (x, y) = (360., 101.5);
        assert_eq!(hit(&g, x, y), None, "between the lines");
        let (item, _) = nearest(&g, x, y).unwrap();
        assert!(item >= 8, "stays in the right column, got item {item}");
        // In the right margin, level with that gap: still the right column.
        let (item, offset) = nearest(&g, 560., 101.5).unwrap();
        assert!(item >= 8, "got item {item}");
        assert!(offset > 0);
        // Past the end of a column's short last line: that line's end.
        let short = &g.lines[3];
        let y = short.rect[1] + short.rect[3] / 2.;
        assert_eq!(nearest(&g, 220., y), Some((7, 9)));
        // Left of a column, level with a line: that line's start.
        assert_eq!(nearest(&g, 290., g.lines[5].rect[1] + 1.), Some((10, 0)));
    }

    #[test]
    fn paint_rects_are_one_even_band_per_line() {
        let page = two_columns();
        let g = geometry(&page, &mut Fixed);
        // The left column's first two lines, whole: two spans each.
        let rects = paint_rects(&g, [(0, 0, 10), (1, 0, 9), (2, 0, 10), (3, 0, 9)]);
        assert_eq!(rects.len(), 2, "{rects:?}");
        let (a, b) = (rects[0], rects[1]);
        // Across the space between the spans.
        assert!((a[0] - 50.).abs() < 0.1 && (a[0] + a[2] - 148.).abs() < 0.1, "{a:?}");
        // The lines meet halfway across their leading: no gap, no overlap.
        assert!((a[1] + a[3] - b[1]).abs() < 1e-9, "{a:?} {b:?}");
        assert!((a[3] - b[3]).abs() < 1e-9);
        // A selection inside one span: one band, the line's full height.
        let word = paint_rects(&g, [(0, 0, 5)]);
        assert_eq!(word.len(), 1);
        assert!((word[0][3] - g.lines[0].rect[3]).abs() < 1e-9);
        // Overlapping duplicates of one span paint once.
        let twice = paint_rects(&g, [(0, 0, 5), (0, 0, 5)]);
        assert_eq!(twice.len(), 1);
    }

    /// Every gap between two lines of a block of a real PDF
    /// (`NOTOLIBRA_PDF_PROBE=<pdf>`), probed across the block and in the
    /// margins beside it: the selection's end stays in the block.
    /// `NOTOLIBRA_PDF_PROBE_PAGE=<n>` lists page n's blocks and lines.
    #[test]
    #[ignore]
    fn gaps_of_a_real_pdf_stay_in_their_block() {
        let Ok(path) = std::env::var("NOTOLIBRA_PDF_PROBE") else { return };
        let pages = super::super::model::extract_all(&std::fs::read(path).unwrap()).unwrap();
        let (mut probes, mut strays) = (0, 0);
        let dump: Option<usize> = std::env::var("NOTOLIBRA_PDF_PROBE_PAGE").ok().and_then(|p| p.parse().ok());
        for (page, text) in pages.iter().enumerate() {
            let g = geometry(text, &mut Fixed);
            if dump == Some(page + 1) {
                for block in &g.blocks {
                    eprintln!("block {:?} lines {:?}", block.rect.map(|v| v.round()), block.lines);
                    for line in &g.lines[block.lines.clone()] {
                        eprintln!(
                            "    {:?} {:?}",
                            line.rect.map(|v| v.round()),
                            line.items.iter().map(|&i| text.items[i].text.as_str()).collect::<Vec<_>>()
                        );
                    }
                }
            }
            for block in &g.blocks {
                for pair in block.lines.start..block.lines.end.saturating_sub(1) {
                    let (a, b) = (g.lines[pair].rect, g.lines[pair + 1].rect);
                    let y = (a[1] + a[3] + b[1]) / 2.;
                    let r = block.rect;
                    for x in [r[0] - 3., r[0] + r[2] * 0.25, r[0] + r[2] * 0.5, r[0] + r[2] * 0.75, r[0] + r[2] + 3.] {
                        probes += 1;
                        let Some((item, _)) = nearest(&g, x, y) else { continue };
                        let line = g.line_of(item).unwrap();
                        if !block.lines.contains(&line) {
                            strays += 1;
                            eprintln!(
                                "page {}: ({x:.0}, {y:.0}) between {:?} and {:?} went to {:?}",
                                page + 1,
                                text.items[g.lines[pair].items[0]].text,
                                text.items[g.lines[pair + 1].items[0]].text,
                                text.items[item].text
                            );
                        }
                    }
                }
            }
        }
        eprintln!("{} pages, {probes} probes, {strays} left their block", pages.len());
        // Figures and listings, whose "blocks" are guesses, may lose a few
        // (the paper of October 24, 2026: 3 of 8,470; the earlier rule,
        // nearest line band anywhere on the page, lost 5,768).
        assert!(strays * 1000 <= probes, "{strays} of {probes}");
    }

    #[test]
    fn rotation_round_trips() {
        for rotation in [0, 90, 180, 270] {
            let (x, y) = to_display(10., 20., 612., 792., rotation);
            assert_eq!(from_display(x, y, 612., 792., rotation), (10., 20.));
        }
        assert_eq!(to_display(0., 0., 612., 792., 90), (792., 0.));
    }

    #[test]
    fn search_folds_case_space_and_accents() {
        let items = vec![item("Café  au", 0., 0., 10., 10., true), item("LAIT", 0., 0., 10., 10., false)];
        let page = search_text(&items);
        assert_eq!(page.text, "cafe au lait");
        assert_eq!(find(&page, &search_query("Au   lait")), vec![vec![(0, 6, 8), (1, 0, 4)]]);
        assert_eq!(find(&page, &search_query("CAFE")), vec![vec![(0, 0, 4)]]);
        assert_eq!(find(&page, "x"), Vec::<Vec<(usize, u32, u32)>>::new());
    }
}
