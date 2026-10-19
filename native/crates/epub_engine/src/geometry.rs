//! Where pages sit in the reading area, as the Electron reader's paginator
//! places them: foliate-js `paginator.js` (MIT, revision
//! 78914aef4466eb960965702401634c2cb348e9b1), with the attributes
//! `src/epub/engine.ts` sets (`margin` 60px, `gap` 7%, `max-inline-size` the
//! column width, `max-column-count` from `spreadColumns`).
//!
//! The paginator is a five-column grid: an outer `minmax(gap / 2, 1fr)` on
//! each side, `gap / 2` gutters, and the text container `minmax(0,
//! max-width - gap)`, where `max-width` is the column width times the spread's
//! column count. Rows are `minmax(margin, 1fr)`, `minmax(0, 1440px)`,
//! `minmax(margin, 1fr)`. Inside the container, CSS columns of
//! `container / columns - gap` with `gap = g / (1 - g) * container`
//! (`#beforeRender`), so the outer padding and the column gap look even.

/// The paginator's `--_max-block-size`.
pub const MAX_BLOCK_SIZE: f32 = 1440.;
/// `view.renderer.setAttribute('margin', '60px')` in engine.ts: the top and
/// bottom bands the hover chrome floats in.
pub const MARGIN: f32 = 60.;
/// `view.renderer.setAttribute('gap', '7%')`.
pub const GAP: f32 = 0.07;

/// One laid-out spread: the container's place in the reading area and its
/// columns. All values in CSS pixels (gpui points).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    /// The reading area (the `.epub-book` host).
    pub width: f32,
    pub height: f32,
    /// The text container, relative to the reading area.
    pub container_x: f32,
    pub container_y: f32,
    pub container_width: f32,
    pub container_height: f32,
    /// Columns per spread (`divisor`).
    pub columns: usize,
    /// Each column's text width (`columnWidth`).
    pub column_width: f32,
    /// The column gap.
    pub gap: f32,
}

impl Geometry {
    /// The paginator's grid for a reading area of `width` × `height`, with
    /// `max_inline` the chosen column width and `max_columns` the spread
    /// count `spreadColumns` gave (1 or 2).
    pub fn new(width: f32, height: f32, max_inline: f32, max_columns: usize) -> Geometry {
        let width = width.max(1.);
        let height = height.max(1.);
        // `@container (orientation: portrait)` uses the portrait count, 1.
        let spread = if height > width { 1 } else { max_columns.max(1) };
        let half_gap = GAP / 2. * width;
        let max_width = max_inline * spread as f32;
        // Track 3 grows to `max-width - gap` if the 1fr tracks (each at least
        // half a gap) leave room; the container spans tracks 2–4.
        let middle = (max_width - 2. * half_gap).max(0.).min((width - 4. * half_gap).max(0.));
        let container_width = middle + 2. * half_gap;
        let container_height = (height - 2. * MARGIN).clamp(0., MAX_BLOCK_SIZE);
        let container_x = (width - container_width) / 2.;
        let container_y = (height - container_height) / 2.;
        let gap = -GAP / (GAP - 1.) * container_width;
        let columns = spread.min((container_width / max_inline).ceil().max(1.) as usize);
        let column_width = (container_width / columns as f32 - gap).max(1.);
        Geometry { width, height, container_x, container_y, container_width, container_height, columns, column_width, gap }
    }

    /// The left edge of column `index` (0-based within the spread), relative
    /// to the reading area: each column has half a gap of padding each side.
    pub fn column_x(&self, index: usize) -> f32 {
        self.container_x + index as f32 * (self.container_width / self.columns as f32) + self.gap / 2.
    }

    /// `setImageSize`: images may be at most the container's height less
    /// both margins tall (`height - margin * 2`, with the container's own
    /// height, as the paginator computes it).
    pub fn image_max_height(&self) -> f32 {
        (self.container_height - 2. * MARGIN).max(0.)
    }
}

/// The paginator's own rules, as the stylesheets the reader adds to each
/// section: `before` goes first in `<head>` (so the book's CSS can override
/// it), `after` last, following the reader's `book_styles`.
///
/// `columnize` and `setImageSize` in paginator.js set these as `!important`
/// inline styles on the root, the body and every image; the single column
/// here needs no column properties. The page colour is left out of the
/// picture (the reader paints it beneath, with highlights and selection).
pub fn paginator_css(geometry: &Geometry) -> (String, String) {
    let before = "img, svg, video { max-width: 100%; }".to_owned();
    let after = format!(
        "html {{ box-sizing: border-box !important; padding: 0 !important; margin: 0 !important; border: 0 !important; position: static !important; \
         max-height: none !important; max-width: none !important; min-height: 0 !important; min-width: 0 !important; overflow-wrap: break-word !important; \
         background: transparent !important; width: {}px !important; }}\n\
         body {{ max-height: none !important; max-width: none !important; margin: 0 !important; }}\n\
         img, svg, video {{ max-height: {}px !important; object-fit: contain !important; box-sizing: border-box !important; }}\n",
        // The column's width as Chromium lays it out, in 1/64 px units
        // (LayoutUnit, rounded); Blitz's viewport is whole device pixels.
        (geometry.column_width * 64.).round() / 64.,
        geometry.image_max_height()
    );
    (before, after)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_panes_center_one_column_at_its_width() {
        // 1200 × 900 host, medium (680) column, single.
        let g = Geometry::new(1200., 900., 680., 1);
        assert_eq!(g.columns, 1);
        assert!((g.container_width - 680.).abs() < 0.01, "{g:?}");
        assert!((g.container_x - 260.).abs() < 0.01);
        assert!((g.container_height - 780.).abs() < 0.01);
        let gap = 0.07 / 0.93 * 680.;
        assert!((g.column_width - (680. - gap)).abs() < 0.01);
        assert!((g.column_x(0) - (260. + gap / 2.)).abs() < 0.01);
    }

    #[test]
    fn narrow_panes_keep_outer_gutters() {
        let g = Geometry::new(400., 700., 680., 1);
        // Container = width - gap (half a gap each side).
        assert!((g.container_width - 400. * 0.93).abs() < 0.01, "{g:?}");
        assert_eq!(g.columns, 1);
    }

    #[test]
    fn spreads_need_landscape_and_room() {
        let g = Geometry::new(1500., 900., 680., 2);
        assert_eq!(g.columns, 2);
        assert!((g.container_width - 1360.).abs() < 0.01, "{g:?}");
        // Portrait: one column even when asked for two.
        assert_eq!(Geometry::new(1000., 1200., 560., 2).columns, 1);
        // Tall blocks are capped.
        assert!((Geometry::new(1500., 2000., 680., 1).container_height - 1440.).abs() < 0.01);
    }
}
