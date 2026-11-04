//! Smooth scrolling for the scroll keys: `j` `k` (⌃E ⌃Y), ⌃D ⌃U, the map's
//! and graph's `h` `j` `k` `l` pans, a PDF's arrows. One feel on every
//! surface (docs/keymaps.md → Smooth scrolling); web pages run the same
//! motion in the page ([`web_script`]).
//!
//! A key adds its distance to a target, and the view follows on a
//! critically damped spring ([`motion::Spring`], natural frequency
//! [`OMEGA`]), driven one step per frame:
//!
//! - **A press from rest moves at once.** The spring starts with the speed
//!   that makes its motion a plain ease-out (an exponential with time
//!   constant 1/[`OMEGA`] = 40 ms): a fifth of a line on the first 120 Hz
//!   frame, all of it in about 200 ms.
//! - **A held key glides.** Key repeats (presses less than [`HELD_GAP`]
//!   apart) keep the spring's speed instead of kicking it again, so the
//!   spring smooths the repeats' steps into one steady speed.
//! - **The other way turns at once**: what was left of the old direction is
//!   dropped.
//! - **An edge stops it.** A surface reports how far it moved; an axis that
//!   moved less than asked comes to rest, so nothing piles up past the end.
//! - Jumps (`gg` `G`) call [`KeyScroll::stop`] first, then jump.
//! - With Reduce motion on, every press jumps its whole distance.
//!
//! A surface implements [`KeyScrolled`] (where its [`KeyScroll`] lives and
//! how it moves its view) and calls [`scroll`] from its key actions.

use crate::motion::{self, Spring};
use gpui_kit::{Context, Pixels, Point, WeakEntity, Window, point, px};
use std::time::{Duration, Instant};

/// The spring's natural frequency (rad/s). Lower glides more and lags more
/// (a held key trails by 2·speed/OMEGA); higher steps more visibly.
pub const OMEGA: f32 = 25.;
/// Presses closer than this are a held key's repeats (macOS repeats every
/// 30–120 ms; its first repeat comes after at least 225 ms, a fresh start).
pub const HELD_GAP: Duration = Duration::from_millis(150);
/// A frame longer than this (a stall) advances at most this much.
const MAX_STEP: Duration = Duration::from_millis(34);

/// The keys' motion on one surface: a spring per axis.
#[derive(Clone, Debug)]
pub struct KeyScroll {
    axes: [Spring; 2],
    last_press: Option<Instant>,
    last_frame: Option<Instant>,
    /// A frame callback is scheduled.
    running: bool,
}

impl Default for KeyScroll {
    fn default() -> Self {
        KeyScroll { axes: [Spring::at(0.), Spring::at(0.)], last_press: None, last_frame: None, running: false }
    }
}

impl KeyScroll {
    /// Whether the view is still moving.
    pub fn active(&self) -> bool {
        self.axes.iter().any(|s| !s.settled())
    }

    /// How far the view has still to go (px, +x right, +y down): a caret
    /// reveal measures from where the view is headed, so it doesn't fight
    /// the motion.
    pub fn remaining(&self) -> Point<Pixels> {
        let [x, y] = self.axes.map(|s| s.target - s.position);
        point(px(x), px(y))
    }

    /// Drops what's left of the motion (before a jump).
    pub fn stop(&mut self) {
        self.axes = [Spring::at(0.), Spring::at(0.)];
        self.last_press = None;
    }

    /// A key's distance (px, +y down, +x right) added to the target.
    pub fn press(&mut self, delta: [f32; 2], now: Instant) {
        let fresh = self.last_press.is_none_or(|at| now.duration_since(at) > HELD_GAP);
        self.last_press = Some(now);
        if !self.active() {
            self.last_frame = Some(now);
        }
        for (s, d) in self.axes.iter_mut().zip(delta) {
            if d == 0. {
                continue;
            }
            let left = s.target - s.position;
            if left * d < 0. || s.velocity * d < 0. {
                rest(s);
            }
            s.target += d;
            if fresh || s.velocity == 0. {
                // The speed of an exponential ease-out over what's left.
                let kick = OMEGA * (s.target - s.position);
                if kick.abs() > s.velocity.abs() {
                    s.velocity = kick;
                }
            }
        }
    }

    /// Advances to `now`: how far the view should move this frame.
    pub fn advance(&mut self, now: Instant) -> [f32; 2] {
        let dt = self.last_frame.map_or(Duration::ZERO, |last| now.saturating_duration_since(last).min(MAX_STEP));
        self.last_frame = Some(now);
        let mut delta = [0.; 2];
        for (s, d) in self.axes.iter_mut().zip(delta.iter_mut()) {
            let before = s.position;
            s.step(dt.as_secs_f32(), OMEGA);
            *d = s.position - before;
            if s.settled() {
                rest(s);
            }
        }
        delta
    }

    /// How far the view moved of what [`advance`](Self::advance) asked: an
    /// axis held back by an edge comes to rest.
    pub fn moved(&mut self, asked: [f32; 2], moved: [f32; 2]) {
        for ((s, a), m) in self.axes.iter_mut().zip(asked).zip(moved) {
            if a != 0. && m.abs() + 0.01 < a.abs() {
                rest(s);
            }
        }
    }
}

/// At rest where it is, measured from there.
fn rest(s: &mut Spring) {
    *s = Spring::at(0.);
}

/// A view the scroll keys move smoothly.
pub trait KeyScrolled: Sized + 'static {
    fn key_scroll(&mut self) -> &mut KeyScroll;

    /// Moves the view by `delta` (px, +y down, +x right) and returns how far
    /// it moved (less at an edge). A view that can't tell returns `delta`.
    fn scroll_view(&mut self, delta: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> Point<Pixels>;
}

/// A scroll key's distance (px, +y down, +x right), moved smoothly.
pub fn scroll<T: KeyScrolled>(this: &mut T, delta: Point<Pixels>, window: &mut Window, cx: &mut Context<T>) {
    if motion::reduce_motion() {
        this.key_scroll().stop();
        this.scroll_view(delta, window, cx);
        return;
    }
    let keys = this.key_scroll();
    keys.press([f32::from(delta.x), f32::from(delta.y)], Instant::now());
    if !keys.running {
        keys.running = true;
        next_frame(cx.entity().downgrade(), window);
    }
}

fn next_frame<T: KeyScrolled>(entity: WeakEntity<T>, window: &Window) {
    window.on_next_frame(move |window, cx| {
        entity
            .update(cx, |this, cx| {
                let asked = this.key_scroll().advance(Instant::now());
                if asked != [0., 0.] {
                    let moved = this.scroll_view(point(px(asked[0]), px(asked[1])), window, cx);
                    this.key_scroll().moved(asked, [f32::from(moved.x), f32::from(moved.y)]);
                }
                let keys = this.key_scroll();
                keys.running = keys.active();
                if keys.running {
                    next_frame(cx.entity().downgrade(), window);
                }
            })
            .ok();
    });
}

/// The same motion inside a web page: a script that moves `target` by `dx`
/// `dy` px (JavaScript expressions, evaluated in the page), or stops a
/// motion in flight when both are 0. The page keeps its motion on
/// `window.__notolibraKeyScroll`, stepping it on `requestAnimationFrame`.
pub fn web_script(target: &str, dx: &str, dy: &str) -> String {
    let (omega, gap, max_step) = (OMEGA, HELD_GAP.as_millis(), MAX_STEP.as_secs_f32());
    format!(
        r#"(() => {{
  const ks = window.__notolibraKeyScroll || (window.__notolibraKeyScroll = (() => {{
    const OMEGA = {omega}, GAP = {gap}, MAX = {max_step};
    // Per axis: moving, distance so far, speed, target, where it started.
    const axes = [0, 1].map(() => ({{ on: false, p: 0, v: 0, t: 0, base: 0 }}));
    const stop = a => {{ a.on = false; a.p = a.t = a.v = 0; }};
    const at = (el, i) => i ? el.scrollTop : el.scrollLeft;
    const side = i => i ? 'top' : 'left';
    let el = null, lastPress = -1e9, lastFrame = 0, frame = 0;
    const tick = now => {{
      const dt = Math.min(Math.max(now - lastFrame, 0) / 1000, MAX);
      lastFrame = now;
      const to = {{}};
      axes.forEach((a, i) => {{
        if (!a.on) return;
        const x0 = a.p - a.t, b = a.v + OMEGA * x0, e = Math.exp(-OMEGA * dt);
        a.p = a.t + (x0 + b * dt) * e;
        a.v = (a.v - OMEGA * b * dt) * e;
        const done = Math.abs(a.t - a.p) <= 0.25 && Math.abs(a.v) <= 20;
        to[side(i)] = a.base + (done ? a.t : a.p);
        if (done) stop(a);
      }});
      el.scrollTo({{ ...to, behavior: 'instant' }});
      // An edge held it back: that axis rests where it is.
      axes.forEach((a, i) => {{ if (a.on && Math.abs(at(el, i) - to[side(i)]) > 1) stop(a); }});
      frame = axes.some(a => a.on) ? requestAnimationFrame(tick) : 0;
    }};
    return (target, delta) => {{
      const now = performance.now();
      const halt = delta.every(d => d === 0);
      if (target !== el || halt) {{
        axes.forEach(stop);
        if (frame) cancelAnimationFrame(frame);
        frame = 0;
        el = target;
        if (halt) return;
      }}
      const fresh = now - lastPress > GAP;
      lastPress = now;
      axes.forEach((a, i) => {{
        const d = delta[i];
        if (!d) return;
        if (a.on && ((a.t - a.p) * d < 0 || a.v * d < 0)) stop(a);
        if (!a.on) {{ a.on = true; a.base = at(el, i); }}
        a.t += d;
        if (fresh || a.v === 0) {{ const kick = OMEGA * (a.t - a.p); if (Math.abs(kick) > Math.abs(a.v)) a.v = kick; }}
      }});
      if (!frame) {{ lastFrame = now; frame = requestAnimationFrame(tick); }}
    }};
  }})());
  ks({target}, [{dx}, {dy}]);
}})()"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_micros(8333);

    /// Runs frames from `start` for `frames` frames; the distance moved.
    fn run(keys: &mut KeyScroll, start: Instant, frames: u32) -> f32 {
        (1..=frames).map(|i| keys.advance(start + FRAME * i)[1]).sum()
    }

    #[test]
    fn a_press_moves_on_the_first_frame_and_lands_exactly() {
        let mut keys = KeyScroll::default();
        let t0 = Instant::now();
        keys.press([0., 60.], t0);
        let first = keys.advance(t0 + FRAME)[1];
        assert!(first > 8., "first frame moved {first}");
        let rest = run(&mut keys, t0 + FRAME, 30);
        assert!((first + rest - 60.).abs() < 1e-3, "moved {}", first + rest);
        assert!(!keys.active(), "settled within 250 ms");
    }

    #[test]
    fn a_held_key_glides_at_a_steady_speed() {
        // Repeats every 33 ms (macOS's fast key repeat) for a second.
        let mut keys = KeyScroll::default();
        let t0 = Instant::now();
        let mut speeds = Vec::new();
        let mut moved = 0.;
        for frame in 1..=120u32 {
            let now = t0 + FRAME * frame;
            if frame % 4 == 1 {
                keys.press([0., 60.], now);
            }
            let d = keys.advance(now)[1];
            moved += d;
            if frame > 60 {
                speeds.push(d);
            }
        }
        let (lo, hi) = speeds.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &s| (lo.min(s), hi.max(s)));
        let mean = speeds.iter().sum::<f32>() / speeds.len() as f32;
        assert!((hi - lo) / mean < 0.1, "speed varies {lo}..{hi} around {mean}");
        // Once released it finishes the presses' distance and stops.
        moved += run(&mut keys, t0 + FRAME * 120, 60);
        assert!((moved - 30. * 60.).abs() < 1e-2, "moved {moved}");
        assert!(!keys.active());
    }

    #[test]
    fn the_other_way_turns_at_once() {
        let mut keys = KeyScroll::default();
        let t0 = Instant::now();
        for i in 0..6 {
            keys.press([0., 60.], t0 + FRAME * (4 * i));
            run(&mut keys, t0 + FRAME * (4 * i), 4);
        }
        let now = t0 + FRAME * 24;
        keys.press([0., -60.], now);
        assert!(keys.advance(now + FRAME)[1] < 0.);
    }

    #[test]
    fn an_edge_stops_the_motion() {
        let mut keys = KeyScroll::default();
        let t0 = Instant::now();
        keys.press([0., 600.], t0);
        let asked = keys.advance(t0 + FRAME);
        keys.moved(asked, [0., 3.]);
        assert!(!keys.active());
        keys.press([0., -60.], t0 + FRAME * 2);
        assert!(keys.advance(t0 + FRAME * 3)[1] < 0., "turns back at once from the edge");
    }
}
