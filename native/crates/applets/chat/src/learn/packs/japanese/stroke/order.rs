//! The stroke-order animation: a character's strokes written in order, each
//! revealed along its median as animCJK and Hanzi Writer draw them, with
//! replay and stroke numbers optional. For a card's first look and the Cards
//! tab, and under the `stroke` review's ink (accepted strokes, a hint, the
//! whole character after Give up).
//!
//! Reduced motion shows the strokes at once (with their numbers when asked).

use super::paint;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pack_japanese::STROKE_BOX;
use pack_japanese::stroke::{Glyph, STROKE_PAUSE, Timeline, stroke_seconds};
use std::sync::Arc;
use ui::prelude::*;

/// What the animation tells its host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrokeOrderEvent {
    /// A play or a hint ran to its end.
    Finished,
}

impl EventEmitter<StrokeOrderEvent> for StrokeOrder {}

enum Motion {
    Play(Timeline),
    Hint(usize),
}

/// A character drawn stroke by stroke.
pub struct StrokeOrder {
    glyph: Arc<Glyph>,
    size: f32,
    numbers: bool,
    grid: bool,
    controls: bool,
    ghost: bool,
    /// Strokes shown whole when nothing moves.
    shown: usize,
    /// A stroke shown as a hint, faint, until `show` changes what's shown.
    hinted: Option<usize>,
    motion: Option<(Motion, ui::motion::Clock)>,
}

impl StrokeOrder {
    /// The whole character, still. `play` writes it.
    pub fn new(glyph: Arc<Glyph>) -> StrokeOrder {
        let shown = glyph.len();
        StrokeOrder { glyph, size: 160., numbers: false, grid: true, controls: false, ghost: true, shown, hinted: None, motion: None }
    }

    /// The box's side in points (160 by default).
    pub fn size(mut self, size: f32) -> StrokeOrder {
        self.size = size;
        self
    }

    /// Each stroke's number by its start.
    pub fn numbers(mut self, numbers: bool) -> StrokeOrder {
        self.numbers = numbers;
        self
    }

    /// The practice grid behind (on by default).
    pub fn grid(mut self, grid: bool) -> StrokeOrder {
        self.grid = grid;
        self
    }

    /// A Replay button under the box.
    pub fn controls(mut self, controls: bool) -> StrokeOrder {
        self.controls = controls;
        self
    }

    /// The strokes not written yet, faint, while playing (on by default; the
    /// review's canvas turns it off, so the answer isn't shown).
    pub fn ghost(mut self, ghost: bool) -> StrokeOrder {
        self.ghost = ghost;
        self
    }

    /// Starts with only the first `strokes` strokes.
    pub fn showing(mut self, strokes: usize) -> StrokeOrder {
        self.shown = strokes.min(self.glyph.len());
        self
    }

    pub fn glyph(&self) -> &Arc<Glyph> {
        &self.glyph
    }

    pub fn playing(&self) -> bool {
        self.motion.is_some()
    }

    /// Strokes shown whole (all of them while nothing plays, unless `show`
    /// said fewer).
    pub fn shown(&self) -> usize {
        self.shown
    }

    /// Another character, its first `strokes` strokes shown.
    pub fn set_glyph(&mut self, glyph: Arc<Glyph>, strokes: usize, cx: &mut Context<Self>) {
        self.shown = strokes.min(glyph.len());
        self.glyph = glyph;
        self.hinted = None;
        self.motion = None;
        cx.notify();
    }

    /// Writes the whole character from its first stroke.
    pub fn play(&mut self, cx: &mut Context<Self>) {
        self.play_from(0, cx);
    }

    /// Shows strokes before `from` and writes the rest.
    pub fn play_from(&mut self, from: usize, cx: &mut Context<Self>) {
        self.hinted = None;
        if cx.reduce_motion() || from >= self.glyph.len() {
            self.shown = self.glyph.len();
            self.motion = None;
            cx.emit(StrokeOrderEvent::Finished);
        } else {
            self.shown = from;
            self.motion = Some((Motion::Play(Timeline::new(&self.glyph, from)), ui::motion::Clock::start()));
        }
        cx.notify();
    }

    /// The first `strokes` strokes, still (the review's accepted strokes).
    pub fn show(&mut self, strokes: usize, cx: &mut Context<Self>) {
        self.shown = strokes.min(self.glyph.len());
        self.hinted = None;
        self.motion = None;
        cx.notify();
    }

    /// Writes one stroke as a hint, over what's shown; it stays faint after.
    pub fn hint(&mut self, stroke: usize, cx: &mut Context<Self>) {
        if stroke >= self.glyph.len() {
            return;
        }
        self.hinted = Some(stroke);
        self.motion = (!cx.reduce_motion()).then(|| (Motion::Hint(stroke), ui::motion::Clock::start()));
        cx.notify();
    }

    /// Where things are now: strokes whole, and the one being written (its
    /// index, how far, whether it is a hint).
    fn frame(&mut self, cx: &mut Context<Self>) -> (usize, Option<(usize, f32, bool)>) {
        let Some((motion, clock)) = &self.motion else { return (self.shown, None) };
        let t = clock.seconds();
        let (now, done) = match motion {
            Motion::Play(timeline) => {
                let f = timeline.at(t);
                ((f.finished, f.writing.map(|(i, at)| (i, at, false))), t >= timeline.total())
            }
            Motion::Hint(i) => {
                let len = stroke_seconds(self.glyph.strokes[*i].length);
                let at = (t / len).min(1.);
                ((self.shown, Some((*i, at * at * (3. - 2. * at), true))), t >= len + STROKE_PAUSE)
            }
        };
        if done {
            if matches!(motion, Motion::Play(_)) {
                self.shown = self.glyph.len();
            }
            self.motion = None;
            cx.emit(StrokeOrderEvent::Finished);
            return (self.shown, None);
        }
        now
    }
}

impl Render for StrokeOrder {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        let (shown, writing) = self.frame(cx);
        if self.motion.is_some() {
            window.request_animation_frame();
        }
        let glyph = self.glyph.clone();
        let (grid, ghost, hinted, playing) = (self.grid, self.ghost && self.motion.is_some(), self.hinted, self.motion.is_some());
        let size = self.size;
        let figure = div()
            .relative()
            .size(px(size))
            .child(
                canvas(|_, _, _| (), move |bounds, _, window, _| {
                    if grid {
                        paint::grid(window, bounds, c.border, c.border.opacity(0.6));
                    }
                    let none = point(px(0.), px(0.));
                    if ghost {
                        for s in glyph.strokes.iter().skip(shown) {
                            paint::fill(window, bounds, &s.outline, none, c.muted_foreground.opacity(0.16));
                        }
                    }
                    for s in glyph.strokes.iter().take(shown) {
                        paint::fill(window, bounds, &s.outline, none, c.foreground);
                    }
                    match (hinted, writing) {
                        (Some(h), Some((i, _, true))) if h == i => {}
                        (Some(h), _) if h >= shown => paint::fill(window, bounds, &glyph.strokes[h].outline, none, c.accent.opacity(0.3)),
                        _ => {}
                    }
                    if let Some((i, at, hint)) = writing {
                        let s = &glyph.strokes[i];
                        paint::fill(window, bounds, &s.reveal(at), none, if hint { c.accent } else { c.foreground });
                    }
                })
                .absolute()
                .size_full(),
            )
            .when(self.numbers, |d| {
                let scale = size / STROKE_BOX as f32;
                // While writing, numbers for the strokes begun.
                let upto = if playing { writing.map_or(shown, |(i, ..)| i + 1).max(shown) } else { self.glyph.len() };
                let badge = badge_size(size);
                d.children(self.glyph.numbers(apart(badge, scale)).into_iter().take(upto).enumerate().map(|(k, at)| number(k, at, scale, badge, c)))
            });
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .child(figure)
            .when(self.controls, |d| {
                d.child(
                    ui::Button::new("stroke-order-replay")
                        .label(if playing { "Playing" } else { "Replay" })
                        .leading(ui::Icon::new("rotate-ccw"))
                        .ghost()
                        .disabled(playing)
                        .tooltip("Write the strokes again, in order")
                        .on_click(cx.listener(|this, _, _, cx| this.play(cx))),
                )
            })
    }
}

/// A still stroke-order diagram: the character with each stroke's number,
/// for places that draw an element, not a view (a field renderer). Strokes
/// fade from the first to the last, so the order shows without the numbers
/// (remlang's order tint).
pub fn diagram(glyph: Arc<Glyph>, size: f32, c: ui::Colors) -> AnyElement {
    let scale = size / STROKE_BOX as f32;
    let badge = badge_size(size);
    let numbers = glyph.numbers(apart(badge, scale));
    div()
        .relative()
        .size(px(size))
        .child(
            canvas(|_, _, _| (), move |bounds, _, window, _| {
                paint::grid(window, bounds, c.border, c.border.opacity(0.6));
                let last = glyph.len().saturating_sub(1).max(1) as f32;
                for (k, s) in glyph.strokes.iter().enumerate() {
                    paint::fill(window, bounds, &s.outline, point(px(0.), px(0.)), order_tint(k as f32 / last, c));
                }
            })
            .absolute()
            .size_full(),
        )
        .children(numbers.into_iter().enumerate().map(|(k, at)| number(k, at, scale, badge, c)))
        .into_any_element()
}

/// The `t`th of the way from the first stroke (0) to the last (1): the ink,
/// faded toward the surface.
fn order_tint(t: f32, c: ui::Colors) -> Hsla {
    ui::mix(c.foreground, c.surface, 0.6 * t)
}

/// A number's disc, in points, for a box `size` points wide.
fn badge_size(size: f32) -> f32 {
    (size * 0.1).clamp(14., 18.)
}

/// Box units between numbers' centres: a disc and a gap.
fn apart(badge: f32, scale: f32) -> f32 {
    (badge + 2.) / scale.max(f32::EPSILON)
}

/// Stroke `k`'s number on a disc that reads over the ink: the surface,
/// nearly opaque, edged in the accent.
fn number(k: usize, at: [f32; 2], scale: f32, badge: f32, c: ui::Colors) -> Div {
    div()
        .absolute()
        .left(px(at[0] * scale - badge / 2.))
        .top(px(at[1] * scale - badge / 2.))
        .size(px(badge))
        .rounded_full()
        .bg(c.surface.opacity(0.85))
        .border_1()
        .border_color(c.accent)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px((badge * 0.6).round()))
        .font_weight(FontWeight::BOLD)
        .text_color(c.foreground)
        .child((k + 1).to_string())
}
