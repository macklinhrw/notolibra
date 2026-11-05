//! A light sweeping across a live label (T3 Code's `live-tool-shine` and
//! `live-activity-focus`, upstream 67eebaca2: a highlight that crosses the
//! text every 2.2 s in 30 steps): a running tool's name, "Thinking",
//! "Compacting for 12s".
//!
//! The text is drawn once, its glyphs coloured from `color` towards
//! `highlight` near the sweep's position, so it costs a text run per step,
//! not a second layer. Thirty steps a cycle repeat the same few colourings,
//! which the text system caches. With reduced motion it is plain text.
//!
//! ```ignore
//! Shimmer::new("thinking", "Thinking").color(c.muted_foreground)
//! ```

use std::time::Duration;

use gpui_kit::*;

use crate::theme::mix;

/// One sweep across the text.
pub const PERIOD: Duration = Duration::from_millis(2200);
/// Positions a sweep takes (CSS `steps(30)`).
pub const STEPS: f32 = 30.;
/// How many characters the light spans either side of its centre.
const BAND: f32 = 6.;

#[derive(IntoElement)]
pub struct Shimmer {
    id: ElementId,
    text: SharedString,
    color: Option<Hsla>,
    highlight: Option<Hsla>,
}

impl Shimmer {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Shimmer {
        Shimmer { id: id.into(), text: text.into(), color: None, highlight: None }
    }

    /// The text's colour at rest (default: the muted foreground).
    pub fn color(mut self, color: Hsla) -> Shimmer {
        self.color = Some(color);
        self
    }

    /// The colour at the light's centre (default: the foreground).
    pub fn highlight(mut self, color: Hsla) -> Shimmer {
        self.highlight = Some(color);
        self
    }
}

/// How lit each character is (0–1, in quarters) with the sweep `delta`
/// (0–1) of the way across `len` characters: the light enters before the
/// first and leaves after the last.
pub fn light(len: usize, delta: f32) -> Vec<f32> {
    let step = (delta * STEPS).floor() / STEPS;
    let centre = -BAND + step * (len as f32 + 2. * BAND);
    (0..len)
        .map(|index| {
            let distance = (index as f32 + 0.5 - centre).abs();
            let lit = (1. - distance / BAND).max(0.);
            (lit * 4.).round() / 4.
        })
        .collect()
}

/// Text runs for `text` lit by `light` (one level per character), merging
/// neighbours of the same level.
fn runs(text: &str, light: &[f32], base: &TextStyle, color: Hsla, highlight: Hsla) -> Vec<TextRun> {
    let mut runs: Vec<(usize, f32)> = Vec::new();
    for (ch, level) in text.chars().zip(light.iter().copied()) {
        match runs.last_mut() {
            Some((len, last)) if *last == level => *len += ch.len_utf8(),
            _ => runs.push((ch.len_utf8(), level)),
        }
    }
    runs.into_iter().map(|(len, level)| base.to_run(len).color_with(mix(color, highlight, level))).collect()
}

trait RunColor {
    fn color_with(self, color: Hsla) -> Self;
}

impl RunColor for TextRun {
    fn color_with(mut self, color: Hsla) -> TextRun {
        self.color = color;
        self
    }
}

impl RenderOnce for Shimmer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        let color = self.color.unwrap_or(c.muted_foreground);
        let highlight = self.highlight.unwrap_or(c.foreground);
        let text = self.text;
        let len = text.chars().count();
        let base = window.text_style();
        div().min_w_0().truncate().with_animation(self.id, Animation::new(PERIOD).repeat(), move |d, delta| {
            let lit = light(len, delta);
            d.child(StyledText::new(text.clone()).with_runs(runs(&text, &lit, &base, color, highlight)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::light;

    /// The light enters before the text, crosses it and leaves after it, and
    /// takes only a few levels (so the colourings repeat).
    #[test]
    fn the_light_crosses_the_text() {
        let dark = |l: &[f32]| l.iter().all(|v| *v == 0.);
        assert!(dark(&light(8, 0.)), "starts before the text");
        assert!(dark(&light(8, 0.999)), "ends after it");
        let middle = light(8, 0.5);
        assert!(middle.iter().any(|v| *v == 1.), "{middle:?}");
        let levels: std::collections::BTreeSet<u32> = (0..30).flat_map(|s| light(20, s as f32 / 30.)).map(|v| (v * 4.) as u32).collect();
        assert!(levels.len() <= 5);
    }

    /// Thirty positions a cycle, as CSS `steps(30)`.
    #[test]
    fn the_sweep_steps() {
        assert_eq!(light(10, 0.010), light(10, 0.032));
        assert_ne!(light(10, 0.0), light(10, 0.5));
    }
}
