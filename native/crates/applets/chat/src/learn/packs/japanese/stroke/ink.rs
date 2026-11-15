//! The review canvas's ink: the stroke being drawn (pointer, pen or
//! trackpad), and strokes leaving once judged: a right one fades as its
//! outline takes its place, a wrong one shakes, red, and fades.
//!
//! Its own view over the character, so a pointer move redraws only the ink
//! (`notify_visual`, docs/design-system.md → Hover and cursor performance).

use super::paint;
use gpui_kit::*;
use pack_japanese::stroke::Point as BoxPoint;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

/// What the ink tells the review.
pub enum InkEvent {
    /// A stroke drawn, in box points (raw, as the pointer went).
    Stroke(Vec<BoxPoint>),
}

impl EventEmitter<InkEvent> for Ink {}

/// Ink's width as a share of the box (animCJK's strokes are about 7%).
const WIDTH: f32 = 0.05;
/// Box units the pointer must move before a point is kept.
const STEP: f32 = 3.;
/// Seconds a right stroke's ink takes to fade, and a wrong one's.
const FADE_RIGHT: f32 = 0.16;
const FADE_WRONG: f32 = 0.5;

struct Leaving {
    points: Vec<BoxPoint>,
    wrong: bool,
    clock: ui::motion::Clock,
}

/// Paint and input times, for the check.
#[derive(Default)]
pub struct InkTimes {
    /// Milliseconds painting each frame while a stroke was drawn.
    pub paint_ms: Vec<f32>,
}

pub struct Ink {
    /// The stroke being drawn, raw.
    live: Option<Vec<BoxPoint>>,
    /// The same, smoothed for drawing (perfect-freehand's streamline).
    smooth: Vec<BoxPoint>,
    /// A stroke drawn and not yet judged.
    pending: Option<Vec<BoxPoint>>,
    leaving: Vec<Leaving>,
    enabled: bool,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub times: Rc<RefCell<InkTimes>>,
}

impl Ink {
    pub fn new() -> Ink {
        Ink {
            live: None,
            smooth: Vec::new(),
            pending: None,
            leaving: Vec::new(),
            enabled: true,
            bounds: Rc::default(),
            times: Rc::default(),
        }
    }

    /// Takes strokes (off once the character is done).
    pub fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.enabled = enabled;
        if !enabled {
            self.live = None;
            self.smooth.clear();
        }
        cx.notify();
    }

    /// Where the box was last drawn, in the window.
    pub fn bounds(&self) -> Option<Bounds<Pixels>> {
        self.bounds.get()
    }

    pub fn drawing(&self) -> bool {
        self.live.is_some()
    }

    /// The pending stroke judged: it leaves, faded, or shaken and faded.
    pub fn settle(&mut self, wrong: bool, cx: &mut Context<Self>) {
        if let Some(points) = self.pending.take() {
            self.leaving.push(Leaving { points, wrong, clock: ui::motion::Clock::start() });
        }
        cx.notify();
    }

    fn down(&mut self, at: BoxPoint, cx: &mut Context<Self>) {
        if !self.enabled {
            return;
        }
        self.live = Some(vec![at]);
        self.smooth = vec![at];
        cx.notify_visual();
    }

    fn moved(&mut self, at: BoxPoint, cx: &mut Context<Self>) {
        let Some(live) = self.live.as_mut() else { return };
        let last = *live.last().expect("live");
        if (at[0] - last[0]).hypot(at[1] - last[1]) < STEP {
            return;
        }
        live.push(at);
        let s = *self.smooth.last().expect("smooth");
        self.smooth.push([s[0] + (at[0] - s[0]) * 0.6, s[1] + (at[1] - s[1]) * 0.6]);
        cx.notify_visual();
    }

    fn up(&mut self, at: BoxPoint, cx: &mut Context<Self>) {
        let Some(mut live) = self.live.take() else { return };
        if live.last().is_some_and(|l| (at[0] - l[0]).hypot(at[1] - l[1]) >= 0.5) {
            live.push(at);
        }
        self.smooth.clear();
        self.pending = Some(live.clone());
        cx.notify_visual();
        cx.emit(InkEvent::Stroke(live));
    }
}

impl Default for Ink {
    fn default() -> Ink {
        Ink::new()
    }
}

impl Render for Ink {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        let reduce = cx.reduce_motion();
        // Strokes leaving: (points, x offset, colour).
        self.leaving.retain(|l| l.clock.seconds() < if l.wrong { FADE_WRONG } else { FADE_RIGHT });
        let leaving: Vec<(Vec<BoxPoint>, f32, Hsla)> = self
            .leaving
            .iter()
            .map(|l| {
                let t = l.clock.seconds();
                if l.wrong {
                    let fade = (t / FADE_WRONG).min(1.);
                    // A shake that dies away in a third of a second.
                    let shake = if reduce { 0. } else { 7. * (t * std::f32::consts::TAU * 6.).sin() * (1. - t / 0.33).max(0.) };
                    (l.points.clone(), shake, c.danger.opacity(1. - fade * fade))
                } else {
                    (l.points.clone(), 0., c.foreground.opacity(0.85 * (1. - t / FADE_RIGHT)))
                }
            })
            .collect();
        if !self.leaving.is_empty() {
            window.request_animation_frame();
        }
        // The live stroke: smoothed points, then the pointer itself, so the
        // ink never trails behind it.
        let mut live = self.smooth.clone();
        if let Some(last) = self.live.as_ref().and_then(|l| l.last()) {
            live.push(*last);
        }
        let pending = self.pending.clone();
        let drawing = self.live.is_some();
        let entity = cx.entity().downgrade();
        let (bounds_cell, times) = (self.bounds.clone(), self.times.clone());
        canvas(
            move |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                let started = Instant::now();
                bounds_cell.set(Some(bounds));
                window.set_cursor_style(CursorStyle::Crosshair, &hitbox);
                let width = paint::scale(bounds) * WIDTH * pack_japanese::STROKE_BOX as f32;
                for (points, dx, color) in &leaving {
                    paint::ink(window, bounds, points, point(px(*dx), px(0.)), width, *color);
                }
                let none = point(px(0.), px(0.));
                if let Some(points) = &pending {
                    paint::ink(window, bounds, points, none, width, c.foreground.opacity(0.85));
                }
                paint::ink(window, bounds, &live, none, width, c.foreground.opacity(0.85));
                if drawing {
                    times.borrow_mut().paint_ms.push(started.elapsed().as_secs_f32() * 1000.);
                }
                window.on_mouse_event({
                    let (entity, hitbox) = (entity.clone(), hitbox.clone());
                    move |event: &MouseDownEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble
                            && event.button == MouseButton::Left
                            && hitbox.is_hovered(window)
                            && let Some(ink) = entity.upgrade()
                        {
                            ink.update(cx, |ink, cx| ink.down(paint::to_box(bounds, event.position), cx));
                        }
                    }
                });
                // A pressed pointer keeps the canvas until it is released.
                window.on_mouse_event({
                    let entity = entity.clone();
                    move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture
                            && let Some(ink) = entity.upgrade()
                            && ink.read(cx).drawing()
                        {
                            ink.update(cx, |ink, cx| ink.moved(paint::to_box(bounds, event.position), cx));
                        }
                    }
                });
                window.on_mouse_event({
                    let entity = entity.clone();
                    move |event: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture
                            && let Some(ink) = entity.upgrade()
                            && ink.read(cx).drawing()
                        {
                            ink.update(cx, |ink, cx| ink.up(paint::to_box(bounds, event.position), cx));
                        }
                    }
                });
            },
        )
        .size_full()
    }
}
