//! Figures acting (docs/learn-explainer-native.md, phase 2): controls send
//! their events to the engine and the figure takes the frame it gives back;
//! drags send `grab`, then `drag` in the drawing's coordinates; a figure
//! waiting for time is ticked when its timer is due, and every display frame
//! while it animates, as `browser.js`'s `schedule` does. A readout that
//! changes fades in. Shapes with `click`, `hover` and `wheel` send `press`,
//! `hover` and `wheel`; one with a `title` shows it beside the pointer. A
//! theme change gives the engine the new palette and draws every figure again.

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
    /// Problems figures raised after they mounted (the log has them too), for verification runs.
    pub problems: RefCell<Vec<String>>,
    /// Where each control's button and each draggable drawing were last
    /// drawn (window coordinates; a drawing's origin and scale), for checks.
    pub bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// How long building the page took: the last time and the longest (ms).
    pub render_ms: Cell<(f32, f32)>,
    pub drawings: Rc<RefCell<HashMap<usize, (Point<Pixels>, f32)>>>,
    /// The scale each figure's drawing was last laid out at (window points per unit of the drawing), for agents' layout advice (`lint`).
    pub shown: Rc<RefCell<HashMap<usize, f32>>>,
    /// The frame each figure's drawing last painted (its shapes' address), for checks: what the learner sees, not just what the engine has.
    pub painted: Rc<RefCell<HashMap<usize, usize>>>,
    /// Where each figure's card was last drawn (window coordinates), by
    /// [`Figure::index`](learn::explainer::doc::Figure::index).
    pub cards: Rc<RefCell<HashMap<usize, Bounds<Pixels>>>>,
    /// The pointer over the figures: a press waiting to be a click, the figure whose shape is hovered, the tooltip shown.
    pub pointer: Rc<RefCell<Pointer>>,
    /// What gpui can't paint, rasterized (`sprite`).
    pub sprites: Rc<RefCell<super::sprite::Sprites>>,
    /// The palette the engine computes its colours from (the theme's, as last given).
    pub palette: Cell<Option<super::palette::Palette>>,
    /// Whether the engine was told the system asks for reduced motion.
    pub reduced_motion: Cell<bool>,
    /// Which kinds of handler each figure's frame carries: (the frame's shapes, the kinds).
    pub kinds: RefCell<HashMap<usize, (usize, super::paint::Kinds)>>,
    /// The figures' 3D scenes, rasterized (`scene`).
    pub scenes: Rc<RefCell<super::scene::Scenes>>,
}

/// The pointer over an open explainer's figures.
#[derive(Default)]
pub struct Pointer {
    /// The pointer went down on a shape with `click` (or a handle that has one): the figure and where.
    pub press: Option<(usize, Point<Pixels>)>,
    /// The figure whose `hover` shape the pointer is over.
    pub hovered: Option<usize>,
    /// A shape's `title` shown beside the pointer: the figure, the text, where the pointer met it.
    pub tip: Option<(usize, String, Point<Pixels>)>,
}

impl Live {
    /// The kinds of handler the frame's shapes carry, worked out once per frame.
    pub fn kinds(&self, place: usize, shapes: &Rc<Vec<Value>>) -> super::paint::Kinds {
        let frame = Rc::as_ptr(shapes) as usize;
        let mut kept = self.kinds.borrow_mut();
        match kept.get(&place) {
            Some((of, kinds)) if *of == frame => *kinds,
            _ => {
                let kinds = super::paint::kinds(shapes);
                kept.insert(place, (frame, kinds));
                kinds
            }
        }
    }
}

impl ExplainerPage {
    /// The figure at `place` takes `frame`, as `browser.js`'s `render` does:
    /// a frame with an error keeps the controls, parts and readout as they
    /// were; a frame without a readout keeps the last one shown.
    pub fn apply(&mut self, place: usize, mut frame: Frame) {
        let Some(loaded) = self.loaded.as_mut() else { return };
        let Some(slot) = loaded.figures.get_mut(place) else { return };
        let Mounted::Frame(previous) = slot else { return };
        let where_ = loaded
            .doc
            .figures
            .get(place)
            .map(|s| s.id.as_ref().map_or_else(|| format!("figure {}", s.figure + 1), |id| format!("figure #{id}")))
            .unwrap_or_default();
        for problem in &frame.problems {
            // The browser lists problems once, as the page is built; later ones go to its console.
            ::log::warn!("learn: explainer {}: {where_}: {problem}", self.path);
            self.live.problems.borrow_mut().push(format!("{where_}: {problem}"));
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

    /// Readouts are shown whole at once (a picture taken now has them, not their fade).
    pub fn settle_readouts(&self) {
        self.live.readout_at.borrow_mut().clear();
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

    /// The pointer went down on a drag handle, at `at` in the drawing's coordinates (when known).
    pub fn explainer_grab(&mut self, place: usize, handle: Value, at: Option<(f32, f32)>, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_mut() else { return };
        *state.live.drag.borrow_mut() = Some((place, handle.clone()));
        let event = match at {
            Some((x, y)) => json!({ "k": "grab", "handle": handle, "x": x, "y": y }),
            None => json!({ "k": "grab", "handle": handle }),
        };
        self.explainer_event(place, event, cx);
        // The drawing hears the drag's moves and its release from its next paint (and shows the closed hand):
        // drawn now, not whenever something else next draws the page, or the drag's first moves are lost.
        cx.notify();
    }

    /// The pointer moved while dragging, at `(x, y)` in the drawing's coordinates.
    pub fn explainer_drag(&mut self, x: f32, y: f32, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_ref() else { return };
        let Some((place, handle)) = state.live.drag.borrow().clone() else { return };
        self.explainer_event(place, json!({ "k": "drag", "handle": handle, "x": x, "y": y }), cx);
    }

    /// A press and release on a shape with `click`, at `(x, y)` in the drawing's coordinates.
    pub fn explainer_shape_press(&mut self, place: usize, handle: Value, x: f32, y: f32, cx: &mut Context<Self>) {
        self.explainer_event(place, json!({ "k": "press", "handle": handle, "x": x, "y": y }), cx);
    }

    /// A scroll over a shape with `wheel` (`dy` as the DOM's `deltaY`: positive scrolls down).
    pub fn explainer_shape_wheel(&mut self, place: usize, handle: Value, dy: f32, x: f32, y: f32, cx: &mut Context<Self>) {
        self.explainer_event(place, json!({ "k": "wheel", "handle": handle, "dy": dy, "x": x, "y": y }), cx);
    }

    /// The pointer over a shape with `hover` (its handle), or off the
    /// figure's hovered shape (`None`). Only this figure draws again, and
    /// only this view is told (the hover rules: `notify_visual`).
    pub fn explainer_shape_hover(&mut self, place: usize, handle: Option<Value>, x: f32, y: f32, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_mut() else { return };
        state.live.pointer.borrow_mut().hovered = handle.is_some().then_some(place);
        let event = match handle {
            Some(handle) => json!({ "k": "hover", "handle": handle, "x": x, "y": y }),
            None => json!({ "k": "hover", "handle": null }),
        };
        let Some(frame) = state.loaded.as_ref().and_then(|l| l.engine.as_ref()).and_then(|e| e.event(place, &event)) else { return };
        state.apply(place, frame);
        self.schedule_figure(place, cx);
        cx.notify_visual();
    }

    /// The tooltip (`title`) under the pointer changed: shown where the pointer met its shape, or gone.
    pub fn explainer_tip(&mut self, place: usize, tip: Option<(String, Point<Pixels>)>, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_ref() else { return };
        let mut pointer = state.live.pointer.borrow_mut();
        match tip {
            Some((text, at)) => {
                if pointer.tip.as_ref().is_some_and(|(p, t, _)| *p == place && *t == text) {
                    return;
                }
                pointer.tip = Some((place, text, at));
            }
            None => {
                if !pointer.tip.as_ref().is_some_and(|(p, _, _)| *p == place) {
                    return;
                }
                pointer.tip = None;
            }
        }
        drop(pointer);
        cx.notify_visual();
    }

    /// The tooltip of the shape under the pointer: the app's tooltip bubble, beside the pointer.
    pub fn figure_tip(&self, cx: &App) -> Option<AnyElement> {
        let (_, text, at) = self.explainer.as_ref()?.live.pointer.borrow().tip.clone()?;
        let bubble = ui::tooltip::bubble(&ui::Tip::new(text), cx);
        Some(
            deferred(
                anchored()
                    .position(point(at.x + px(12.), at.y + px(16.)))
                    .snap_to_window_with_margin(px(8.))
                    .child(ui::floating(bubble, ui::radius::MD)),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }

    /// From the render: sprites no longer drawn are let go, and a theme
    /// change is taken (the engine gets the new palette, every figure draws again).
    pub fn ensure_explainer_look(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_ref() else { return };
        for image in state.live.sprites.borrow_mut().begin() {
            let _ = window.drop_image(image);
        }
        let retired = {
            let mut scenes = state.live.scenes.borrow_mut();
            scenes.sync = self.scenes_at_rest;
            scenes.begin()
        };
        for image in retired {
            let _ = window.drop_image(image);
        }
        // The system's reduced motion, when it changes: the engine's tweens and transitions jump to their ends.
        let reduced = cx.reduce_motion();
        if state.live.reduced_motion.replace(reduced) != reduced
            && let Some(engine) = state.loaded.as_ref().and_then(|l| l.engine.as_ref())
        {
            engine.set_reduced_motion(reduced);
        }
        let palette = super::palette::Palette::of(ui::colors(cx));
        if state.live.palette.get().is_some_and(|shown| shown != palette) {
            state.live.palette.set(Some(palette));
            let (entity, path) = (cx.entity().downgrade(), state.path.clone());
            cx.defer(move |cx| {
                let _ = entity.update(cx, |this, cx| this.explainer_repalette(&path, palette, cx));
            });
        }
    }

    /// The theme changed: the engine computes its colours from the new
    /// palette, and every figure draws again (a figure that only drew in
    /// setup has its computed colours put right in place).
    pub fn explainer_repalette(&mut self, path: &str, palette: super::palette::Palette, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_mut().filter(|e| e.path == path) else { return };
        let Some(loaded) = state.loaded.as_ref() else { return };
        let Some(engine) = loaded.engine.as_ref() else { return };
        engine.set_palette(&palette.host_json());
        let frames: Vec<(usize, Frame)> = (0..loaded.figures.len())
            .filter_map(|place| engine.event(place, &json!({ "k": "redraw" })).map(|frame| (place, frame)))
            .collect();
        for (place, frame) in frames {
            state.apply(place, frame);
        }
        cx.notify();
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
                                let _ = entity.update(cx, |pane, cx| {
                                    pane.explainer_event(place, json!({ "k": "input", "control": control_id, "value": text }), cx)
                                });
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
    /// Verification runs: sprites made since the page opened, ready now, and being made.
    pub fn explainer_sprites_for_test(&self) -> (usize, usize, usize) {
        let Some(state) = self.explainer.as_ref() else { return (0, 0, 0) };
        let sprites = state.live.sprites.borrow();
        let (ready, pending) = sprites.counts();
        (sprites.made, ready, pending)
    }

    /// Verification runs: what the page's 3D scenes have fetched and drawn; and whether the figure's
    /// shown pictures are of its newest frame, at rest, and how many there are.
    pub fn explainer_scenes_for_test(&self, place: usize) -> Option<(super::scene::Stats, Option<(bool, bool, usize)>)> {
        let state = self.explainer.as_ref()?;
        let scenes = state.live.scenes.borrow();
        let frame = state.frame_for(place).map(|f| f.shapes.clone());
        Some((scenes.stats, frame.and_then(|f| scenes.shown_for_test(place, &f))))
    }

    /// Verification runs: the figure's labels that belong to a 3D scene (groups with a `probe`), each by its
    /// words and how opaque it is painted now (1 seen, its `hidden` opacity behind the scene's geometry).
    pub fn explainer_labels_for_test(&self, place: usize) -> Vec<(String, f32)> {
        fn walk(shapes: &[Value], out: &mut Vec<(String, Value)>) {
            for shape in shapes {
                let children = shape.get("children").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
                if shape.get("probe").is_some_and(Value::is_object) {
                    let words = children.iter().find_map(|c| {
                        c.get("spans")
                            .and_then(Value::as_array)
                            .map(|spans| spans.iter().filter_map(|s| s.get("t").and_then(Value::as_str)).collect::<String>())
                            .or_else(|| c.get("html").and_then(Value::as_str).map(str::to_owned))
                    });
                    out.push((words.unwrap_or_default(), shape.clone()));
                }
                walk(children, out);
            }
        }
        let Some(state) = self.explainer.as_ref() else { return Vec::new() };
        let Some(frame) = state.frame_for(place) else { return Vec::new() };
        // (By each group's own address in the frame, as the painter asks.)
        fn groups<'v>(shapes: &'v [Value], out: &mut Vec<&'v Value>) {
            for shape in shapes {
                if shape.get("probe").is_some_and(Value::is_object) {
                    out.push(shape);
                }
                groups(shape.get("children").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default(), out);
            }
        }
        let (mut named, mut found) = (Vec::new(), Vec::new());
        walk(&frame.shapes, &mut named);
        groups(&frame.shapes, &mut found);
        let scenes = state.live.scenes.borrow();
        named.into_iter().zip(found).map(|((words, _), group)| (words, scenes.label_opacity(place, &frame.shapes, group))).collect()
    }

    /// Verification runs: changing scenes are drawn off the UI thread however quick they are (or as usual again).
    pub fn explainer_scenes_off_thread_for_test(&self, on: bool) {
        if let Some(state) = self.explainer.as_ref() {
            state.live.scenes.borrow_mut().off_thread_for_test = on;
        }
    }

    /// Verification runs: the tooltip shown over a figure, if any.
    pub fn explainer_tip_for_test(&self) -> Option<String> {
        self.explainer.as_ref()?.live.pointer.borrow().tip.as_ref().map(|(_, text, _)| text.clone())
    }

    /// Verification runs: a buffer a figure keeps for its host (`kit.buffer`).
    pub fn explainer_buffer_for_test(&self, place: usize, id: &str) -> Option<Value> {
        self.explainer.as_ref()?.loaded.as_ref()?.engine.as_ref()?.buffer(place, id)
    }

    pub fn explainer_frames_for_test(&self) -> Vec<Option<Frame>> {
        let Some(loaded) = self.explainer.as_ref().and_then(|e| e.loaded.as_ref()) else { return Vec::new() };
        loaded.figures.iter().map(|m| if let Mounted::Frame(f) = m { Some(f.clone()) } else { None }).collect()
    }
}
