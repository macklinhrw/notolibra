//! A reasoning effort as rising bars (T3 Code's `EffortGlyph`, upstream
//! 67eebaca2): `count` 2 px bars 2 px apart on whole pixels, rising by one
//! whole-pixel step from about half height, their flat base 2 px above the
//! box's bottom (on the text's baseline). The first `filled` are in the
//! text's colour, the rest at 40 %. Max and other named levels aren't drawn:
//! `chat_model::models::effort_glyph` gives the count and filled bars.
//!
//! ```ignore
//! EffortBars::new(3, 4)          // high of low…extra high, 14 px box
//! EffortBars::new(3, 4).small()  // 12 px box, for 24 px controls
//! ```

use gpui_kit::*;

/// The box's height: 14 px, or 12 px small (T3's `GLYPH_HEIGHT_SM`/`_XS`).
const HEIGHT: f32 = 14.;
const HEIGHT_SMALL: f32 = 12.;
/// Bars stop this far above the box's bottom.
const BASELINE_INSET: f32 = 2.;

#[derive(IntoElement, Clone, Copy)]
pub struct EffortBars {
    filled: usize,
    count: usize,
    small: bool,
    color: Option<Hsla>,
}

impl EffortBars {
    pub fn new(filled: usize, count: usize) -> EffortBars {
        EffortBars { filled, count: count.max(1), small: false, color: None }
    }

    pub fn color(mut self, color: Hsla) -> EffortBars {
        self.color = Some(color);
        self
    }

    /// The 12 px box, beside 12 px text.
    pub fn small(mut self) -> EffortBars {
        self.small = true;
        self
    }

    /// Each bar's height for a tallest bar of `max_bar` px (T3's
    /// `effortBarHeights`): the step is rounded once, so every step is the
    /// same whole number of pixels.
    pub fn heights(count: usize, max_bar: f32) -> Vec<f32> {
        let count = count.max(1);
        let step = (max_bar / 2. / (count.saturating_sub(1).max(1)) as f32).round().max(1.);
        (0..count).map(|i| max_bar - (count - 1 - i) as f32 * step).collect()
    }
}

impl RenderOnce for EffortBars {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let on = self.color.unwrap_or(crate::colors(cx).foreground);
        let height = if self.small { HEIGHT_SMALL } else { HEIGHT };
        let max_bar = height - BASELINE_INSET;
        div()
            .flex()
            .flex_none()
            .items_end()
            .gap(px(2.))
            .h(px(height))
            .pb(px(BASELINE_INSET))
            .children(EffortBars::heights(self.count, max_bar).into_iter().enumerate().map(|(i, h)| div().w(px(2.)).h(px(h)).bg(if i < self.filled { on } else { on.opacity(0.4) })))
    }
}

#[cfg(test)]
mod tests {
    use super::EffortBars;

    /// T3's `effortBarHeights`: one whole-pixel step up to the tallest bar.
    #[test]
    fn bars_rise_by_one_whole_step() {
        assert_eq!(EffortBars::heights(4, 12.), vec![6., 8., 10., 12.]);
        assert_eq!(EffortBars::heights(3, 12.), vec![6., 9., 12.]);
        assert_eq!(EffortBars::heights(4, 10.), vec![4., 6., 8., 10.]);
        assert_eq!(EffortBars::heights(1, 12.), vec![12.]);
    }
}
