//! Pictures sent with a message, above its bubble (T3 Code's user message
//! media, upstream 67eebaca2 `b8397e5ca`): one picture 192 px tall at its
//! own aspect (96 px wide at least, `max_width` at most); two to four as a
//! 320 px collage with 1 px gaps, 192 px rows (96 px when they stack);
//! 16 px corners. A click opens the picture (`on_open`).
//!
//! ```ignore
//! MediaGrid::new("msg-images", paths).max_width(px(400.)).on_open(|index, window, cx| ..)
//! ```

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

type OpenHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct MediaGrid {
    id: ElementId,
    images: Vec<ImageSource>,
    max_width: Pixels,
    on_open: Option<OpenHandler>,
}

/// The collage's width.
pub const COLLAGE: f32 = 320.;
/// A lone picture's, and a collage row's, height.
pub const TALL: f32 = 192.;

impl MediaGrid {
    pub fn new(id: impl Into<ElementId>, images: impl IntoIterator<Item = impl Into<ImageSource>>) -> MediaGrid {
        MediaGrid { id: id.into(), images: images.into_iter().map(Into::into).collect(), max_width: px(480.), on_open: None }
    }

    /// The widest a lone picture is drawn.
    pub fn max_width(mut self, width: Pixels) -> MediaGrid {
        self.max_width = width;
        self
    }

    pub fn on_open(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> MediaGrid {
        self.on_open = Some(Rc::new(handler));
        self
    }

    /// Where each of `count` pictures sits in the collage: (x, y, width,
    /// height) as fractions of 320 × 192.
    pub fn tiles(count: usize) -> Vec<(f32, f32, f32, f32)> {
        match count {
            0 | 1 => vec![(0., 0., 1., 1.)],
            2 => vec![(0., 0., 0.5, 1.), (0.5, 0., 0.5, 1.)],
            3 => vec![(0., 0., 0.5, 1.), (0.5, 0., 0.5, 0.5), (0.5, 0.5, 0.5, 0.5)],
            _ => vec![(0., 0., 0.5, 0.5), (0.5, 0., 0.5, 0.5), (0., 0.5, 0.5, 0.5), (0.5, 0.5, 0.5, 0.5)],
        }
    }
}

impl RenderOnce for MediaGrid {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        let gap = if crate::tint::is_light(c) { gpui_kit::black().opacity(0.09) } else { gpui_kit::white().opacity(0.12) };
        let open = self.on_open.clone();
        let tile = move |index: usize, source: ImageSource| {
            let open = open.clone();
            div()
                .id(("media", index))
                .size_full()
                .overflow_hidden()
                .cursor(CursorStyle::PointingHand)
                .child(img(source).size_full().object_fit(ObjectFit::Cover))
                .when_some(open, |d, open| d.on_click(move |_, window, cx| open(index, window, cx)))
        };
        if self.images.len() <= 1 {
            let Some(source) = self.images.into_iter().next() else { return div().id(self.id) };
            let open = self.on_open.clone();
            return div()
                .id(self.id)
                .h(px(TALL))
                .min_w(px(96.))
                .max_w(self.max_width)
                .rounded(px(16.))
                .overflow_hidden()
                .cursor(CursorStyle::PointingHand)
                .child(img(source).h(px(TALL)).max_w(self.max_width).object_fit(ObjectFit::Cover))
                .when_some(open, |d, open| d.on_click(move |_, window, cx| open(0, window, cx)));
        }
        let tiles = MediaGrid::tiles(self.images.len());
        let mut grid = div().id(self.id).relative().w(px(COLLAGE)).h(px(TALL)).rounded(px(16.)).overflow_hidden().bg(gap);
        for (index, (source, (x, y, w, h))) in self.images.into_iter().zip(tiles).enumerate() {
            // A 1 px seam between tiles, the grid's own colour showing through.
            let left = px(COLLAGE * x) + if x > 0. { px(0.5) } else { px(0.) };
            let top = px(TALL * y) + if y > 0. { px(0.5) } else { px(0.) };
            let width = px(COLLAGE * w) - if w < 1. { px(0.5) } else { px(0.) };
            let height = px(TALL * h) - if h < 1. { px(0.5) } else { px(0.) };
            grid = grid.child(div().absolute().left(left).top(top).w(width).h(height).child(tile(index, source)));
        }
        grid
    }
}

#[cfg(test)]
mod tests {
    use super::MediaGrid;

    #[test]
    fn collages_cover_the_frame() {
        for count in 1..=4 {
            let area: f32 = MediaGrid::tiles(count).iter().map(|(_, _, w, h)| w * h).sum();
            assert!((area - 1.).abs() < 1e-6, "{count}: {area}");
        }
    }
}
