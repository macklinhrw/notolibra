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
/// for them, only their line break).
pub struct PageGeometry {
    pub boxes: Vec<Option<ItemBox>>,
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
                if a > 0. { a / (a + d) } else { style.map_or(0.8, |s| if s.ascent != 0. { s.ascent } else if s.descent != 0. { 1. + s.descent } else { 0.8 }) }
            });
            let ascent = font_height * ratio;
            let (left, top) = if angle == 0. { (tx[4], tx[5] - ascent) } else { (tx[4] + ascent * angle.sin(), tx[5] - ascent * angle.cos()) };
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
    PageGeometry { boxes }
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

/// Where a drag at a page-unit point puts the selection's end: the span
/// under it, else the nearest span on the point's line, else the nearest
/// span (as a browser extends a selection over a text layer's gaps).
pub fn nearest(geometry: &PageGeometry, x: f64, y: f64) -> Option<(usize, u32)> {
    if let Some(found) = hit(geometry, x, y) {
        return Some(found);
    }
    let mut best: Option<(f64, usize, u32)> = None;
    for (index, item) in geometry.boxes.iter().enumerate() {
        let Some(item) = item else { continue };
        let (u, v) = item.local(x, y);
        let across = if v < item.content_top { item.content_top - v } else if v > item.content_top + item.content_height { v - item.content_top - item.content_height } else { 0. };
        let along = if u < 0. { -u } else if u > item.width() { u - item.width() } else { 0. };
        // Lines first: a span on the pointer's line wins over a closer one
        // above or below.
        let score = across * 1000. + along;
        if best.is_none_or(|b| score < b.0) {
            best = Some((score, index, item.offset_at(u.clamp(0., item.width()))));
        }
    }
    best.map(|(_, index, offset)| (index, offset))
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
        TextItem { units: text.encode_utf16().count() as u32, text: text.into(), dir: "ltr".into(), transform: [size, 0., 0., size, x, y], width, height: size, has_eol: eol, font: "f".into() }
    }

    fn fixture() -> PageText {
        let mut styles = HashMap::new();
        styles.insert("f".into(), super::super::model::TextStyle { family: "sans-serif".into(), ascent: 0.9, descent: -0.2, vertical: false });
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
        assert_eq!(passage_text(&page.items, [0, 0, 4, 4]), "Reading and remembering - 2\nA useful passage on page 2.\nKnowledge grows through connections.\nCopy");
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
