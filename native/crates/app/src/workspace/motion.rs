//! Motion for the pane workspace: critically damped springs, and macOS's
//! Reduce motion.
//!
//! Every animated value is a spring toward a target. Retargeting mid-flight
//! keeps the current position and velocity, so an interrupted motion bends
//! toward its new target instead of jumping or restarting. Springs are
//! critically damped (no overshoot) with a natural frequency that settles a
//! 300px move to within a quarter pixel in about 190 ms, 90% of it in the
//! first 80 ms: an ease-out. Nothing waits for a motion to finish; input
//! always applies to the target at once.
//!
//! With Reduce motion on (System Settings › Accessibility › Display, read
//! from `NSWorkspace.accessibilityDisplayShouldReduceMotion` whenever a
//! motion starts), every spring jumps to its target.

use gpui_kit::{Bounds, Pixels, point, px, size};
use std::time::{Duration, Instant};

/// Natural frequency (rad/s) of layout springs: panes, tabs, drop previews.
pub const OMEGA: f32 = 50.;
/// Settled once this close (px) and slower than this (px/s).
const REST_DISTANCE: f32 = 0.25;
const REST_SPEED: f32 = 20.;
/// A frame longer than this (a stall, a hidden window) advances at most this
/// much, so a motion never skips to its end after a hitch.
const MAX_STEP: Duration = Duration::from_millis(34);

/// Whether macOS asks for reduced motion. `NOTOLIBRA_REDUCE_MOTION=1|0`
/// overrides it for checks.
pub fn reduce_motion() -> bool {
    if let Ok(value) = std::env::var("NOTOLIBRA_REDUCE_MOTION") {
        return value == "1";
    }
    #[cfg(target_os = "macos")]
    {
        use objc2::{class, msg_send, runtime::AnyObject};
        // SAFETY: NSWorkspace's shared instance and a BOOL property, on the main thread.
        unsafe {
            let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            if workspace.is_null() {
                return false;
            }
            let reduce: bool = msg_send![workspace, accessibilityDisplayShouldReduceMotion];
            reduce
        }
    }
    #[cfg(not(target_os = "macos"))]
    false
}

/// One critically damped spring.
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub position: f32,
    pub velocity: f32,
    pub target: f32,
}

impl Spring {
    pub fn at(value: f32) -> Self {
        Spring { position: value, velocity: 0., target: value }
    }

    pub fn settled(&self) -> bool {
        (self.position - self.target).abs() <= REST_DISTANCE && self.velocity.abs() <= REST_SPEED
    }

    pub fn snap(&mut self) {
        self.position = self.target;
        self.velocity = 0.;
    }

    /// Advances `dt` seconds toward the target: the exact solution of a
    /// critically damped oscillator, so the result doesn't depend on the
    /// frame rate.
    pub fn step(&mut self, dt: f32, omega: f32) {
        if self.settled() {
            self.snap();
            return;
        }
        let x0 = self.position - self.target;
        let v0 = self.velocity;
        let decay = (-omega * dt).exp();
        let b = v0 + omega * x0;
        self.position = self.target + (x0 + b * dt) * decay;
        self.velocity = (v0 - omega * b * dt) * decay;
        if self.settled() {
            self.snap();
        }
    }
}

/// A rectangle whose edges move as springs.
#[derive(Clone, Copy, Debug)]
pub struct RectSpring {
    pub left: Spring,
    pub top: Spring,
    pub right: Spring,
    pub bottom: Spring,
}

impl RectSpring {
    pub fn at(rect: Bounds<Pixels>) -> Self {
        let (l, t, r, b) = edges(rect);
        RectSpring { left: Spring::at(l), top: Spring::at(t), right: Spring::at(r), bottom: Spring::at(b) }
    }

    fn springs(&mut self) -> [&mut Spring; 4] {
        [&mut self.left, &mut self.top, &mut self.right, &mut self.bottom]
    }

    pub fn retarget(&mut self, rect: Bounds<Pixels>) {
        let (l, t, r, b) = edges(rect);
        self.left.target = l;
        self.top.target = t;
        self.right.target = r;
        self.bottom.target = b;
    }

    pub fn snap(&mut self) {
        self.springs().into_iter().for_each(Spring::snap);
    }

    pub fn step(&mut self, dt: f32) {
        self.springs().into_iter().for_each(|s| s.step(dt, OMEGA));
    }

    pub fn settled(&self) -> bool {
        [self.left, self.top, self.right, self.bottom].iter().all(Spring::settled)
    }

    pub fn current(&self) -> Bounds<Pixels> {
        from_edges(self.left.position, self.top.position, self.right.position, self.bottom.position)
    }
}

fn edges(rect: Bounds<Pixels>) -> (f32, f32, f32, f32) {
    let (x, y) = (f32::from(rect.origin.x), f32::from(rect.origin.y));
    (x, y, x + f32::from(rect.size.width), y + f32::from(rect.size.height))
}

fn from_edges(l: f32, t: f32, r: f32, b: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(l), px(t)), size(px((r - l).max(0.)), px((b - t).max(0.))))
}

/// The time between animation frames, for stepping springs.
#[derive(Default)]
pub struct Clock {
    last: Option<Instant>,
}

impl Clock {
    /// Seconds since the previous tick (0 on the first, capped after a stall).
    pub fn tick(&mut self) -> f32 {
        let now = Instant::now();
        let dt = self.last.map_or(Duration::ZERO, |last| (now - last).min(MAX_STEP));
        self.last = Some(now);
        dt.as_secs_f32()
    }

    /// Forgets the last frame, so the next motion starts from rest.
    pub fn idle(&mut self) {
        self.last = None;
    }
}

/// A 0–1 fade with a delay before rising, as CSS transitions do for the
/// divider highlight (`transition: 180ms 150ms`).
#[derive(Clone, Copy, Debug)]
pub struct Fade {
    value: f32,
    target: f32,
    /// When a rise may start.
    after: Option<Instant>,
    duration: Duration,
}

impl Fade {
    pub fn new(duration: Duration) -> Self {
        Fade { value: 0., target: 0., after: None, duration }
    }

    /// Sets the target, rising only after `delay`. `instant` jumps there.
    pub fn set(&mut self, target: f32, delay: Duration, instant: bool) {
        if instant {
            self.value = target;
            self.target = target;
            self.after = None;
            return;
        }
        if target != self.target {
            self.target = target;
            self.after = (target > self.value).then(|| Instant::now() + delay);
        }
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    pub fn settled(&self) -> bool {
        self.value == self.target
    }

    pub fn step(&mut self, dt: f32) {
        if self.after.is_some_and(|after| Instant::now() < after) {
            return;
        }
        let rate = dt / self.duration.as_secs_f32().max(0.001);
        self.value = if self.target > self.value { (self.value + rate).min(self.target) } else { (self.value - rate).max(self.target) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spring_settles_without_overshoot_in_under_two_hundred_ms() {
        let mut spring = Spring::at(0.);
        spring.target = 300.;
        let mut t = 0.;
        let mut max: f32 = 0.;
        while !spring.settled() {
            spring.step(1. / 120., OMEGA);
            max = max.max(spring.position);
            t += 1. / 120.;
            assert!(t < 1.);
        }
        assert!(max <= 300.0001);
        assert!(t <= 0.2, "settled after {t}s");
    }

    #[test]
    fn retargeting_keeps_position_and_velocity() {
        let mut spring = Spring::at(0.);
        spring.target = 300.;
        for _ in 0..6 {
            spring.step(1. / 120., OMEGA);
        }
        let (position, velocity) = (spring.position, spring.velocity);
        spring.target = -100.;
        assert_eq!((spring.position, spring.velocity), (position, velocity));
        spring.step(1. / 120., OMEGA);
        // No jump: one frame moves it a frame's worth at most.
        assert!((spring.position - position).abs() < velocity.abs() / 120. * 1.5 + 1.);
    }

    #[test]
    fn steps_are_frame_rate_independent() {
        let (mut fast, mut slow) = (Spring::at(0.), Spring::at(0.));
        fast.target = 100.;
        slow.target = 100.;
        for _ in 0..12 {
            fast.step(1. / 120., OMEGA);
        }
        for _ in 0..6 {
            slow.step(1. / 60., OMEGA);
        }
        assert!((fast.position - slow.position).abs() < 0.01);
    }
}
