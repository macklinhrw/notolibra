//! Where pages sit, as PDF.js's viewer and its CSS place them
//! (`pdf_viewer.css`, `src/pdf/pdf.css`): page boxes of the page's size at
//! the zoom's CSS scale (`scale × 96/72`), a 9 px transparent border, 1 px
//! above and −8 px below each page, 12 px of padding above and below, pages
//! centred; spreads and the horizontal and wrapped modes as inline blocks
//! with −3.5 px side margins. Coordinates are CSS pixels in the scrolled
//! content, each rectangle the page's drawn area (inside its border).
//!
//! Also the viewer's arithmetic around it: preset zooms (`#setScale`), the
//! visible pages and their visible fractions (`getVisibleElements`), the
//! current page (`update`), and the zoom's anchor (`_location`).

/// `PixelsPerInch.PDF_TO_CSS_UNITS`.
pub const CSS_PER_POINT: f64 = 96. / 72.;
const BORDER: f64 = 9.;
const MARGIN_TOP: f64 = 1.;
const MARGIN_BOTTOM: f64 = -8.;
const PADDING: f64 = 12.;
const INLINE_MARGIN: f64 = -3.5;
const VIEWER_INLINE: f64 = 3.5;
/// `SCROLLBAR_PADDING` and `VERTICAL_PADDING`.
const H_PADDING: f64 = 40.;
const V_PADDING: f64 = 5.;
pub const MIN_SCALE: f64 = 0.1;
pub const MAX_SCALE: f64 = 5.;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn right(&self) -> f64 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }
    pub fn intersects(&self, other: &Rect) -> bool {
        self.x < other.right() && other.x < self.right() && self.y < other.bottom() && other.y < self.bottom()
    }
    pub fn intersection(&self, other: &Rect) -> Option<Rect> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let r = self.right().min(other.right());
        let b = self.bottom().min(other.bottom());
        (r > x && b > y).then_some(Rect { x, y, w: r - x, h: b - y })
    }
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }
}

/// `ScrollMode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollMode {
    #[default]
    Vertical = 0,
    Horizontal = 1,
    Wrapped = 2,
    Page = 3,
}

impl ScrollMode {
    pub fn from_index(value: i64) -> ScrollMode {
        match value {
            1 => ScrollMode::Horizontal,
            2 => ScrollMode::Wrapped,
            3 => ScrollMode::Page,
            _ => ScrollMode::Vertical,
        }
    }
    pub const LABELS: [(ScrollMode, &'static str); 4] = [
        (ScrollMode::Vertical, "Vertical"),
        (ScrollMode::Horizontal, "Horizontal"),
        (ScrollMode::Wrapped, "Wrapped"),
        (ScrollMode::Page, "Page by page"),
    ];
}

/// `SpreadMode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpreadMode {
    #[default]
    None = 0,
    Odd = 1,
    Even = 2,
}

impl SpreadMode {
    pub fn from_index(value: i64) -> SpreadMode {
        match value {
            1 => SpreadMode::Odd,
            2 => SpreadMode::Even,
            _ => SpreadMode::None,
        }
    }
    pub const LABELS: [(SpreadMode, &'static str); 3] =
        [(SpreadMode::None, "No spreads"), (SpreadMode::Odd, "Odd spreads"), (SpreadMode::Even, "Even spreads")];
}

/// The laid-out pages: each page's drawn rectangle (`None` for pages
/// page-by-page mode hides) and the content's size.
#[derive(Clone, Debug, Default)]
pub struct PageLayout {
    pub pages: Vec<Option<Rect>>,
    pub width: f64,
    pub height: f64,
}

/// The spreads: runs of page indices (`#updateSpreadMode`). Odd spreads
/// pair 1–2, 3–4…; even spreads start 1 alone, then 2–3…
pub fn spreads(count: usize, spread: SpreadMode) -> Vec<Vec<usize>> {
    match spread {
        SpreadMode::None => (0..count).map(|i| vec![i]).collect(),
        SpreadMode::Odd => (0..count).step_by(2).map(|i| (i..(i + 2).min(count)).collect()).collect(),
        SpreadMode::Even => {
            let mut out = vec![vec![0]];
            out.extend((1..count).step_by(2).map(|i| (i..(i + 2).min(count)).collect()));
            out.retain(|s: &Vec<usize>| s.iter().all(|&i| i < count) && !s.is_empty());
            out
        }
    }
}

/// Lays out pages of `sizes` (CSS pixels, already scaled and rotated) in a
/// container `container_width` wide; `current` is the page page-by-page
/// mode shows.
pub fn layout(sizes: &[(f64, f64)], mode: ScrollMode, spread: SpreadMode, container_width: f64, current: usize) -> PageLayout {
    let count = sizes.len();
    let mut pages = vec![None; count];
    if count == 0 {
        return PageLayout { pages, width: container_width, height: 0. };
    }
    let rows: Vec<Vec<usize>> = match mode {
        ScrollMode::Vertical => spreads(count, spread),
        ScrollMode::Page => {
            let all = spreads(count, spread);
            all.into_iter().filter(|s| s.contains(&current.min(count - 1))).collect()
        }
        ScrollMode::Horizontal => {
            let flat: Vec<usize> = spreads(count, spread).into_iter().flatten().collect();
            vec![flat]
        }
        ScrollMode::Wrapped => {
            // Lines filled to the container's width, each spread kept together.
            let mut lines: Vec<Vec<usize>> = Vec::new();
            let mut width = 0.;
            let available = (container_width - 2. * VIEWER_INLINE).max(1.);
            for group in spreads(count, spread) {
                let group_width: f64 = group.iter().map(|&i| sizes[i].0 + 2. * BORDER + 2. * INLINE_MARGIN).sum();
                if lines.is_empty() || (width + group_width > available && width > 0.) {
                    lines.push(Vec::new());
                    width = 0.;
                }
                width += group_width;
                lines.last_mut().unwrap().extend(group);
            }
            lines
        }
    };
    let inline = mode != ScrollMode::Vertical && mode != ScrollMode::Page || spread != SpreadMode::None;
    let mut y = PADDING;
    let mut max_width: f64 = 0.;
    for row in &rows {
        if !inline {
            let i = row[0];
            let (w, h) = sizes[i];
            let outer = w + 2. * BORDER;
            let left = ((container_width - outer) / 2.).max(0.);
            let top = y + MARGIN_TOP + BORDER;
            pages[i] = Some(Rect { x: left + BORDER, y: top, w, h });
            y = top + h + BORDER + MARGIN_BOTTOM;
            max_width = max_width.max(outer);
            continue;
        }
        // Inline blocks on one line, vertically centred.
        let tallest = row.iter().map(|&i| sizes[i].1).fold(0., f64::max);
        let line_width: f64 = row.iter().map(|&i| sizes[i].0 + 2. * BORDER + 2. * INLINE_MARGIN).sum();
        let span = line_width + 2. * VIEWER_INLINE;
        let mut x = if mode == ScrollMode::Horizontal { VIEWER_INLINE } else { VIEWER_INLINE + ((container_width - span) / 2.).max(0.) };
        let line_top = y + MARGIN_TOP;
        for &i in row {
            let (w, h) = sizes[i];
            let top = line_top + BORDER + (tallest - h) / 2.;
            pages[i] = Some(Rect { x: x + INLINE_MARGIN + BORDER, y: top, w, h });
            x += w + 2. * BORDER + 2. * INLINE_MARGIN;
        }
        max_width = max_width.max(span);
        y = line_top + tallest + 2. * BORDER + MARGIN_BOTTOM;
    }
    let height = y + PADDING;
    PageLayout { pages, width: container_width.max(max_width), height }
}

/// A preset or numeric zoom as a scale (`#setScale`), for the page
/// `reference` (the current page's unscaled, rotated size in points).
pub fn preset_scale(value: &str, reference: (f64, f64), container: (f64, f64), mode: ScrollMode, spread: SpreadMode) -> Option<f64> {
    if let Ok(number) = value.parse::<f64>()
        && number > 0.
    {
        return Some(number);
    }
    let (mut h_padding, mut v_padding) = (H_PADDING, V_PADDING);
    if mode == ScrollMode::Horizontal {
        std::mem::swap(&mut h_padding, &mut v_padding);
    }
    let factor = if spread != SpreadMode::None && mode != ScrollMode::Horizontal { 2. } else { 1. };
    let (w, h) = (reference.0 * CSS_PER_POINT, reference.1 * CSS_PER_POINT);
    let width_scale = (container.0 - h_padding) / w / factor;
    let height_scale = (container.1 - v_padding) / h;
    let scale = match value {
        "page-actual" => 1.,
        "page-width" => width_scale,
        "page-height" => height_scale,
        "page-fit" => width_scale.min(height_scale),
        "auto" => {
            let horizontal = if reference.0 <= reference.1 { width_scale } else { height_scale.min(width_scale) };
            horizontal.min(1.25)
        }
        _ => return None,
    };
    (scale.is_finite() && scale > 0.).then_some(scale)
}

/// A visible page: its index, its rectangle and the visible fraction
/// (`percent`, truncated as PDF.js does).
#[derive(Clone, Copy, Debug)]
pub struct Visible {
    pub index: usize,
    pub rect: Rect,
    pub percent: u32,
}

/// `getVisibleElements`: pages intersecting the viewport, in page order.
pub fn visible(layout: &PageLayout, viewport: Rect) -> Vec<Visible> {
    let mut out = Vec::new();
    for (index, rect) in layout.pages.iter().enumerate() {
        let Some(rect) = rect else { continue };
        if rect.bottom() <= viewport.y || rect.y >= viewport.bottom() || rect.right() <= viewport.x || rect.x >= viewport.right() {
            continue;
        }
        let hidden_h = (viewport.y - rect.y).max(0.) + (rect.bottom() - viewport.bottom()).max(0.);
        let hidden_w = (viewport.x - rect.x).max(0.) + (rect.right() - viewport.right()).max(0.);
        let percent = ((rect.h - hidden_h) / rect.h * ((rect.w - hidden_w) / rect.w) * 100.).max(0.) as u32;
        out.push(Visible { index, rect: *rect, percent });
    }
    out
}

/// `update`'s current page: the most visible (lowest number on ties),
/// unless the current one is still entirely visible in a simple layout.
pub fn current_page(visible: &[Visible], current: usize, simple: bool) -> Option<usize> {
    if visible.is_empty() {
        return None;
    }
    let mut sorted = visible.to_vec();
    sorted.sort_by(|a, b| b.percent.cmp(&a.percent).then(a.index.cmp(&b.index)));
    for page in &sorted {
        if page.percent < 100 {
            break;
        }
        if page.index == current && simple {
            return Some(current);
        }
    }
    Some(sorted[0].index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertical_pages_follow_the_viewers_css() {
        let letter = (612. * CSS_PER_POINT, 792. * CSS_PER_POINT);
        let l = layout(&[letter, letter, letter], ScrollMode::Vertical, SpreadMode::None, 1000., 0);
        let first = l.pages[0].unwrap();
        // 12 px padding, 1 px margin, 9 px border.
        assert_eq!(first.y, 22.);
        assert_eq!(first.x, (1000. - 816. - 18.) / 2. + 9.);
        assert_eq!((first.w, first.h), (816., 1056.));
        // 9 + (−8) + 1 + 9 between pages.
        assert_eq!(l.pages[1].unwrap().y, 22. + 1056. + 11.);
        assert_eq!(l.height, l.pages[2].unwrap().bottom() + 9. - 8. + 12.);
        // A page wider than the container starts at its left edge.
        let wide = layout(&[(1200., 800.)], ScrollMode::Vertical, SpreadMode::None, 1000., 0);
        assert_eq!(wide.pages[0].unwrap().x, 9.);
        assert_eq!(wide.width, 1218.);
    }

    #[test]
    fn modes_and_spreads() {
        assert_eq!(spreads(5, SpreadMode::Odd), vec![vec![0, 1], vec![2, 3], vec![4]]);
        assert_eq!(spreads(5, SpreadMode::Even), vec![vec![0], vec![1, 2], vec![3, 4]]);
        let size = (100., 200.);
        let page = layout(&[size; 4], ScrollMode::Page, SpreadMode::None, 500., 2);
        assert!(page.pages[0].is_none() && page.pages[2].is_some());
        let row = layout(&[size; 3], ScrollMode::Horizontal, SpreadMode::None, 300., 0);
        let (a, b) = (row.pages[0].unwrap(), row.pages[1].unwrap());
        assert_eq!(a.y, b.y);
        assert_eq!(b.x - a.right(), 11.);
        let wrapped = layout(&[size; 6], ScrollMode::Wrapped, SpreadMode::None, 300., 0);
        assert!(wrapped.pages[2].unwrap().y > wrapped.pages[0].unwrap().y);
    }

    #[test]
    fn presets_match_set_scale() {
        let letter = (612., 792.);
        let width = preset_scale("page-width", letter, (856., 700.), ScrollMode::Vertical, SpreadMode::None).unwrap();
        assert!((width - (856. - 40.) / (612. * CSS_PER_POINT)).abs() < 1e-12);
        let fit = preset_scale("page-fit", letter, (856., 700.), ScrollMode::Vertical, SpreadMode::None).unwrap();
        assert!((fit - (700. - 5.) / (792. * CSS_PER_POINT)).abs() < 1e-12);
        assert_eq!(preset_scale("1.3", letter, (1., 1.), ScrollMode::Vertical, SpreadMode::None), Some(1.3));
        let spread = preset_scale("page-width", letter, (856., 700.), ScrollMode::Vertical, SpreadMode::Odd).unwrap();
        assert!((spread - width / 2.).abs() < 1e-12);
    }

    #[test]
    fn current_page_is_the_most_visible() {
        let l = layout(&[(100., 100.); 3], ScrollMode::Vertical, SpreadMode::None, 200., 0);
        let view = Rect { x: 0., y: 90., w: 200., h: 100. };
        let v = visible(&l, view);
        assert_eq!(v.iter().map(|v| v.index).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(current_page(&v, 0, true), Some(1));
    }
}
