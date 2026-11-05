//! A reasoning effort as rising bars (T3 Code's `EffortGlyph`, upstream
//! 67eebaca2): `count` 2 px bars 2 px apart, heights stepping up to 14 px,
//! the first `filled` in the text's colour and the rest faint.
//!
//! ```ignore
//! EffortBars::new(3, 5)   // high of five levels
//! ```

use gpui_kit::*;

#[derive(IntoElement, Clone, Copy)]
pub struct EffortBars {
    filled: usize,
    count: usize,
    color: Option<Hsla>,
}

impl EffortBars {
    pub fn new(filled: usize, count: usize) -> EffortBars {
        EffortBars { filled, count: count.max(1), color: None }
    }

    pub fn color(mut self, color: Hsla) -> EffortBars {
        self.color = Some(color);
        self
    }

    /// Each bar's height: 4 px up to 14 px, evenly.
    pub fn heights(count: usize) -> Vec<f32> {
        let count = count.max(1);
        (0..count).map(|i| if count == 1 { 14. } else { 4. + 10. * i as f32 / (count - 1) as f32 }).map(|h: f32| h.round()).collect()
    }
}

impl RenderOnce for EffortBars {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        let on = self.color.unwrap_or(c.foreground);
        let off = on.opacity(0.22);
        div().flex().flex_none().items_end().gap(px(2.)).h(px(14.)).children(EffortBars::heights(self.count).into_iter().enumerate().map(|(i, h)| div().w(px(2.)).h(px(h)).rounded(px(1.)).bg(if i < self.filled { on } else { off })))
    }
}

#[cfg(test)]
mod tests {
    use super::EffortBars;

    #[test]
    fn bars_rise_to_fourteen() {
        assert_eq!(EffortBars::heights(5), vec![4., 7., 9., 12., 14.]);
        assert_eq!(EffortBars::heights(1), vec![14.]);
    }
}
