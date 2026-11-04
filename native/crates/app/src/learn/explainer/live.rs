//! Figures acting (docs/learn-explainer-native.md, phase 2): controls send
//! their events to the engine and the figure takes the frame it gives back;
//! drags send `grab`, then `drag` in the drawing's coordinates; a figure
//! waiting for time is ticked when its timer is due, and every display frame
//! while it animates, as `browser.js`'s `schedule` does. A readout that
//! changes fades in.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::*;
use serde_json::{Value, json};

use super::engine::{Frame, Mounted};
use super::page::ExplainerPage;
use crate::learn::pane::LearnPane;

/// How long a changed readout takes to fade in (`.readout.fade`: `fadeUp .3s ease`).
pub const FADE: Duration = Duration::from_millis(300);

/// An open explainer's figures as they act.
#[derive(Default)]
pub struct Live {
    /// When each figure's readout last changed (its fade's start).
    pub readout_at: RefCell<HashMap<usize, Instant>>,
    /// Each figure's timer, waiting for its first due callback.
    pub timers: HashMap<usize, Task<()>>,
    /// Figures playing an animation: ticked every display frame.
    pub animating: BTreeSet<usize>,
    /// A display frame is asked for the animating figures.
    pub frame_asked: Cell<bool>,
    /// Text fields, by figure and control id.
    pub inputs: RefCell<HashMap<(usize, String), Entity<ui::TextInput>>>,
    /// The handle being dragged: its figure and id (from the frame the pointer went down on).
    pub drag: Rc<RefCell<Option<(usize, Value)>>>,
    /// Events and ticks that gave a new frame (verification runs read it).
    pub frames: Cell<usize>,
    /// Where each control's button and each draggable drawing were last
    /// drawn (window coordinates; a drawing's origin and scale), for checks.
    pub bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// How long building the page took: the last time and the longest (ms).
    pub render_ms: Cell<(f32, f32)>,
    pub drawings: Rc<RefCell<HashMap<usize, (Point<Pixels>, f32)>>>,
    /// Where each figure's card was last drawn (window coordinates), by
    /// [`Figure::index`](learn::explainer::doc::Figure::index).
    pub cards: Rc<RefCell<HashMap<usize, Bounds<Pixels>>>>,
}

impl ExplainerPage {
    /// The figure at `place` takes `frame`, as `browser.js`'s `render` does:
    /// a frame with an error keeps the controls, parts and readout as they
    /// were; a frame without a readout keeps the last one shown.
    pub fn apply(&mut self, place: usize, mut frame: Frame) {
        let Some(loaded) = self.loaded.as_mut() else { return };
        let Some(slot) = loaded.figures.get_mut(place) else { return };
        let Mounted::Frame(previous) = slot else { return };
        let where_ = loaded.doc.figures.get(place).map(|s| s.id.as_ref().map_or_else(|| format!("figure {}", s.figure + 1), |id| format!("figure #{id}"))).unwrap_or_default();
        for problem in &frame.problems {
            // The browser lists problems once, as the page is built; later ones go to its console.
            ::log::warn!("learn: explainer {}: {where_}: {problem}", self.path);
        }
        if frame.error.is_some() {
            previous.shapes = std::mem::take(&mut frame.shapes);
            previous.error = frame.error.take();
            previous.width = frame.width;
            previous.height = frame.height;
            return;
        }
        if frame.readout.is_none() {
            frame.readout = previous.readout.take();
        } else if frame.readout != previous.readout {
            self.live.readout_at.borrow_mut().insert(place, Instant::now());
        }
        *previous = frame;
        self.live.frames.set(self.live.frames.get() + 1);
    }

    /// The readout's fade: its opacity and how far below its place it is.
    pub fn readout_fade(&self, place: usize, reduce_motion: bool) -> (f32, f32) {
        let Some(at) = self.live.readout_at.borrow().get(&place).copied() else { return (1., 0.) };
        let t = at.elapsed().as_secs_f32() / FADE.as_secs_f32();
        if t >= 1. || reduce_motion {
            return (1., 0.);
        }
        // CSS's `ease`, near enough: fast, then settling.
        let eased = 1. - (1. - t).powi(3);
        (eased, 6. * (1. - eased))
    }

    /// A readout is still fading in.
    pub fn fading(&self) -> bool {
        self.live.readout_at.borrow().values().any(|at| at.elapsed() < FADE)
    }
}

impl LearnPane {
    /// An event for the figure at `place`: the engine's new frame shown, and
    /// its timers scheduled again.
    pub fn explainer_event(&mut self, place: usize, event: Value, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_mut() else { return };
        let Some(frame) = state.loaded.as_ref().and_then(|l| l.engine.as_ref()).and_then(|e| e.event(place, &event)) else {
            self.schedule_figure(place, cx);
            return;
        };
        state.apply(place, frame);
        self.schedule_figure(place, cx);
        cx.notify();
    }

    /// The pointer went down on a drag handle.
    pub fn explainer_grab(&mut self, place: usize, handle: Value, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_mut() else { return };
        *state.live.drag.borrow_mut() = Some((place, handle.clone()));
        self.explainer_event(place, json!({ "k": "grab", "handle": handle }), cx);
    }

    /// The pointer moved while dragging, at `(x, y)` in the drawing's coordinates.
    pub fn explainer_drag(&mut self, x: f32, y: f32, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_ref() else { return };
        let Some((place, handle)) = state.live.drag.borrow().clone() else { return };
        self.explainer_event(place, json!({ "k": "drag", "handle": handle, "x": x, "y": y }), cx);
    }

    pub fn explainer_release(&mut self, cx: &mut Context<Self>) {
        if let Some(state) = self.explainer.as_ref()
            && state.live.drag.borrow_mut().take().is_some()
        {
            cx.notify();
        }
    }

    /// Ticks the figure when the engine next needs it: every display frame
    /// while it animates, else when its first timer is due; nothing when it
    /// waits for nothing.
    pub fn schedule_figure(&mut self, place: usize, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_mut() else { return };
        let Some(engine) = state.loaded.as_ref().and_then(|l| l.engine.as_ref()) else { return };
        let timing = engine.timing(place);
        let now = engine.now();
        state.live.timers.remove(&place);
        if !timing.pending {
            state.live.animating.remove(&place);
            return;
        }
        if timing.animating {
            // The render asks for the display frame (it has the window).
            state.live.animating.insert(place);
            cx.notify();
            return;
        }
        state.live.animating.remove(&place);
        let Some(due) = timing.due else { return };
        let wait = Duration::from_secs_f64(((due - now).max(0.) + 1.) / 1000.);
        let path = state.path.clone();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                if this.explainer.as_ref().is_some_and(|e| e.path == path) {
                    this.tick_figure(place, cx);
                }
            });
        });
        state.live.timers.insert(place, task);
    }

    /// Timers and animation due by now, then the next tick scheduled.
    pub fn tick_figure(&mut self, place: usize, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_mut() else { return };
        if let Some(frame) = state.loaded.as_ref().and_then(|l| l.engine.as_ref()).and_then(|e| e.tick(place)) {
            state.apply(place, frame);
            cx.notify();
        }
        self.schedule_figure(place, cx);
    }

    /// After the page mounts: figures whose setup started a timer or an animation.
    pub fn schedule_figures(&mut self, cx: &mut Context<Self>) {
        let n = self.explainer.as_ref().and_then(|e| e.loaded.as_ref()).map_or(0, |l| l.figures.len());
        for place in 0..n {
            self.schedule_figure(place, cx);
        }
    }

    /// From the render: a display frame for the animating figures, and for
    /// readouts fading in.
    pub fn ask_explainer_frame(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_ref() else { return };
        if !state.live.animating.is_empty() && !state.live.frame_asked.replace(true) {
            let path = state.path.clone();
            cx.on_next_frame(window, move |this, _, cx| {
                let Some(state) = this.explainer.as_ref().filter(|e| e.path == path) else { return };
                state.live.frame_asked.set(false);
                let playing: Vec<usize> = state.live.animating.iter().copied().collect();
                for place in playing {
                    this.tick_figure(place, cx);
                }
            });
        }
        if state.fading() && !cx.reduce_motion() {
            window.request_animation_frame();
        }
    }
}

impl LearnPane {
    /// Each figure's text fields, made once (before the page is drawn) and
    /// kept showing the engine's value.
    pub fn ensure_explainer_inputs(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_ref() else { return };
        let Some(loaded) = state.loaded.as_ref() else { return };
        for (place, mounted) in loaded.figures.iter().enumerate() {
            let Mounted::Frame(frame) = mounted else { continue };
            for control in &frame.controls {
                let super::engine::Control::Input { id, value, placeholder, .. } = control else { continue };
                let key = (place, id.clone());
                let existing = state.live.inputs.borrow().get(&key).cloned();
                match existing {
                    Some(input) => {
                        if input.read(cx).text(cx) != *value {
                            input.update(cx, |input, cx| input.set_text(value, window, cx));
                        }
                    }
                    None => {
                        let (entity, control_id) = (cx.entity().downgrade(), id.clone());
                        let input = cx.new(|cx| {
                            ui::TextInput::sized(placeholder, value, 14., window, cx, move |text, _, cx| {
                                let _ = entity.update(cx, |pane, cx| pane.explainer_event(place, json!({ "k": "input", "control": control_id, "value": text }), cx));
                            })
                        });
                        state.live.inputs.borrow_mut().insert(key, input);
                    }
                }
            }
        }
    }

    /// Verification runs: whether the figure waits for time.
    pub fn explainer_timing_for_test(&self, place: usize) -> Option<super::engine::Timing> {
        Some(self.explainer.as_ref()?.loaded.as_ref()?.engine.as_ref()?.timing(place))
    }

    /// Verification runs: the figures' frames as shown (readout, step and
    /// controls), by place.
    pub fn explainer_frames_for_test(&self) -> Vec<Option<Frame>> {
        let Some(loaded) = self.explainer.as_ref().and_then(|e| e.loaded.as_ref()) else { return Vec::new() };
        loaded.figures.iter().map(|m| if let Mounted::Frame(f) = m { Some(f.clone()) } else { None }).collect()
    }
}
