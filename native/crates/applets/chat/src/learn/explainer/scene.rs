//! A figure's 3D scenes (the frame's `scene3d` shape; docs/learn-explainer-native.md
//! → 3D): rasterized by the `scene3d` crate into a picture at the display's
//! scale, painted in the display list's order with the 2D shapes around it.
//!
//! - **Geometry stays out of frames.** A scene's objects name buffers; each
//!   is fetched from the engine once (`FigureEngine::buffer`), prepared by
//!   the page's one `scene3d::Renderer`, and let go once no recent frame
//!   names it. Orbiting sends matrices, not meshes.
//! - **Quality.** While a scene changes (a drag, a zoom, an animation) it is
//!   drawn at one sample a pixel; [`SETTLE`] after its last change, once
//!   more at four, off the UI thread, so a still scene is antialiased.
//! - **Where it's made.** A scene whose pictures have lately taken [`SYNC_MS`]
//!   or less is drawn where it's painted, so the picture and the frame's 2D shapes
//!   (labels pinned by `f.project`) are always of one frame. A heavier one
//!   is drawn off the UI thread, and until its picture is ready the figure
//!   keeps showing the last frame whose pictures are: the whole frame, 2D
//!   shapes too, so nothing runs ahead of the scene, nothing flashes blank,
//!   and frames that arrive meanwhile are skipped, not queued.
//! - **Windows never shown** (agents' views and previews) draw every scene
//!   at rest where it's painted, so a picture taken at any time has it.
//! - **Labels that belong to a scene.** A group with a `probe` (a label
//!   of `f.label3d`, a `THREE.SpriteText`) names its scene and a point of
//!   the world. The points are tested against the depth buffer of the very
//!   picture shown (`Renderer::render_probed`), and the group is painted
//!   whole where its point is seen, at its `hidden` opacity where geometry
//!   is in front of it (or where a point it yields to, `unless`, is seen).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::*;
use scene3d::{Quality, Renderer};
use serde::Deserialize;
use serde_json::Value;

use super::engine::FigureEngine;
use super::paint::Affine;
use crate::learn::pane::LearnPane;

/// How long after a scene's last change it is drawn again at rest.
pub const SETTLE: Duration = Duration::from_millis(100);
/// A scene whose pictures have lately taken longer than this (ms) is drawn off the UI thread.
const SYNC_MS: f32 = 4.;
/// The most pixels a scene's picture has; a larger one is drawn smaller and stretched.
const MAX_PIXELS: f64 = 8_000_000.;
/// How many of a figure's latest frames keep their buffers prepared.
const RECENT: usize = 8;

/// What of a `scene3d` shape decides its picture (handler ids and the
/// camera's description don't).
const DRAWN: [&str; 11] = ["x", "y", "w", "h", "view", "projection", "background", "ambient", "ground", "lights", "objects"];

/// One scene of a frame, read.
struct Entry {
    /// The shape's address in its frame.
    shape: usize,
    scene: Arc<scene3d::Scene>,
    /// What is drawn and what is probed, as one number.
    content: u64,
    /// The points of the world its labels ask about, in the order found.
    probes: Arc<Vec<scene3d::Probe>>,
}

/// A group's `probe`: which scene's picture hides it, and where.
struct Probe {
    /// The scene, among the frame's.
    scene: usize,
    /// Its own point, among the scene's probes.
    at: usize,
    /// Points it yields to: seen, they are shown in its place.
    unless: Vec<usize>,
    /// More points of its own, all of which must be seen too (text on a face: the part of the face it covers).
    also: Vec<usize>,
    /// Its opacity when it isn't seen.
    hidden: f32,
}

/// The objects a probe's point is inside (their places in the scene's list): they don't hide it.
fn inside_of(probe: &Value) -> Vec<u32> {
    probe.get("inside").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64).map(|n| n as u32).collect()
}

/// A frame's scenes, in paint order, and the groups that ask about them (by their address in the frame).
struct Parsed {
    frame: Rc<Vec<Value>>,
    entries: Vec<Entry>,
    probes: HashMap<usize, Probe>,
}

/// A frame and the pictures of its scenes.
struct Shown {
    frame: Rc<Vec<Value>>,
    /// Each scene's content and size in pixels, as one number.
    keys: Vec<u64>,
    images: Vec<Option<Arc<RenderImage>>>,
    /// How much of each scene's probes its picture shows (0 to 1).
    seen: Vec<Vec<f32>>,
    quality: Quality,
    /// Which change of the figure's scenes this is.
    seq: u64,
}

#[derive(Default)]
struct Place {
    shown: Option<Shown>,
    /// The keys of the newest frame asked for.
    seen: Option<Vec<u64>>,
    /// Counts the changes of its scenes.
    seq: u64,
    changed: Option<Instant>,
    /// A picture being made off the UI thread while the scene changes.
    busy: bool,
    /// The change whose picture at rest is being made.
    resting: Option<u64>,
    /// Draws the page again once the scene has settled.
    settle: Option<Task<()>>,
    /// How long its pictures have lately taken while changing (ms): a running average, so one slow
    /// picture (the machine busy for a moment) doesn't send a quick scene off the UI thread.
    interactive_ms: f32,
    /// The buffers its latest frames name.
    recent: VecDeque<(usize, HashSet<String>)>,
}

impl Place {
    fn took(&mut self, ms: f32) {
        self.interactive_ms = if self.interactive_ms > 0. { 0.7 * self.interactive_ms + 0.3 * ms } else { ms };
    }
}

/// What was made, for verification runs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    /// Buffers fetched from the engine.
    pub fetched: usize,
    /// Buffers prepared now.
    pub prepared: usize,
    /// Pictures made while a scene changed, where they were painted and off the UI thread.
    pub interactive: usize,
    pub interactive_off_thread: usize,
    /// Pictures made at rest.
    pub rest: usize,
    /// The last picture made while changing, and at rest (ms).
    pub interactive_ms: f32,
    pub rest_ms: f32,
    /// Times a figure with scenes was painted.
    pub paints: usize,
}

/// The open page's 3D scenes.
#[derive(Default)]
pub struct Scenes {
    renderer: Renderer,
    /// The engine whose buffers are prepared (`FigureEngine::serial`).
    engine: Option<u64>,
    frames: HashMap<usize, Parsed>,
    places: HashMap<usize, Place>,
    retired: Vec<Arc<RenderImage>>,
    /// Every scene is drawn at rest where it's painted (a window never shown).
    pub sync: bool,
    /// Verification runs: a changing scene is drawn off the UI thread however quick it is.
    pub off_thread_for_test: bool,
    pub stats: Stats,
}

/// Where a scene is drawn, in the display's pixels from the drawing's top left.
#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub shape: usize,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub opacity: f32,
}

fn number(shape: &Value, key: &str) -> f32 {
    shape.get(key).and_then(Value::as_f64).unwrap_or(0.) as f32
}

/// A scene's place through `t`, at `k` display pixels a figure unit.
pub fn rect_of(shape: &Value, t: &Affine, opacity: f32, k: f32) -> Rect {
    let (x, y) = t.apply(number(shape, "x"), number(shape, "y"));
    let scale = t.length() * k;
    Rect {
        shape: shape as *const Value as usize,
        x: (x * k).round() as i32,
        y: (y * k).round() as i32,
        w: (number(shape, "w") * scale).round().max(1.) as u32,
        h: (number(shape, "h") * scale).round().max(1.) as u32,
        opacity,
    }
}

fn walk<'v>(shapes: &'v [Value], t: Affine, opacity: f32, out: &mut Vec<(&'v Value, Affine, f32)>) {
    for shape in shapes {
        match shape.get("k").and_then(Value::as_str) {
            Some("scene3d") => out.push((shape, t, opacity)),
            Some("group") => {
                let inner = super::paint::compose(t, super::paint::group_transform(shape));
                let alpha = opacity * shape.get("opacity").and_then(Value::as_f64).map_or(1., |o| o as f32);
                walk(shape.get("children").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default(), inner, alpha, out);
            }
            _ => {}
        }
    }
}

/// Every scene of a frame, in paint order, with the transform and opacity it's drawn through.
pub fn scenes_of(shapes: &[Value]) -> Vec<(&Value, Affine, f32)> {
    let mut out = Vec::new();
    walk(shapes, Affine::IDENTITY, 1., &mut out);
    out
}

/// The size a picture is made at: its place's, or smaller when that is past [`MAX_PIXELS`].
fn picture_size(rect: &Rect) -> (u32, u32) {
    let pixels = rect.w as f64 * rect.h as f64;
    if pixels <= MAX_PIXELS {
        return (rect.w, rect.h);
    }
    let k = (MAX_PIXELS / pixels).sqrt();
    (((rect.w as f64 * k) as u32).max(1), ((rect.h as f64 * k) as u32).max(1))
}

/// One picture to make.
struct Shot {
    scene: Arc<scene3d::Scene>,
    size: (u32, u32),
    opacity: f32,
    probes: Arc<Vec<scene3d::Probe>>,
}

/// A picture as gpui's images take it (BGRA, straight alpha), its size, and how much of each probe it shows.
type Picture = (Vec<u8>, u32, u32, Vec<f32>);

/// The pictures, each with its probes answered from its own depth buffer, and how long they took (ms).
fn render(renderer: &Renderer, shots: &[Shot], quality: Quality) -> (Vec<Picture>, f32) {
    let started = Instant::now();
    let out = shots
        .iter()
        .map(|shot| {
            let (image, seen) = renderer.render_probed(&shot.scene, shot.size.0, shot.size.1, quality, &shot.probes);
            let mut bgra = image.into_bgra();
            if shot.opacity < 0.999 {
                for pixel in bgra.chunks_exact_mut(4) {
                    pixel[3] = (pixel[3] as f32 * shot.opacity.clamp(0., 1.)).round() as u8;
                }
            }
            (bgra, shot.size.0, shot.size.1, seen)
        })
        .collect();
    (out, started.elapsed().as_secs_f32() * 1000.)
}

fn images(pictures: Vec<Picture>) -> (Vec<Option<Arc<RenderImage>>>, Vec<Vec<f32>>) {
    pictures
        .into_iter()
        .map(|(bgra, w, h, seen)| {
            (image::RgbaImage::from_raw(w, h, bgra).map(|buffer| Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]))), seen)
        })
        .unzip()
}

/// A point of the world as a frame writes it: `[x, y, z]`.
fn point_of(value: &Value) -> Option<[f64; 3]> {
    let list = value.as_array().filter(|a| a.len() == 3)?;
    Some([list[0].as_f64()?, list[1].as_f64()?, list[2].as_f64()?])
}

/// Every group of a frame that carries a `probe`, in paint order.
fn probing<'v>(shapes: &'v [Value], out: &mut Vec<(&'v Value, &'v Value)>) {
    for shape in shapes {
        if shape.get("k").and_then(Value::as_str) == Some("group") {
            if let Some(probe) = shape.get("probe").filter(|p| p.is_object()) {
                out.push((shape, probe));
            }
            probing(shape.get("children").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default(), out);
        }
    }
}

impl Scenes {
    /// A page render begins: pictures no longer shown, to drop from the
    /// window's atlas; frames no longer shown take what was read of them.
    pub fn begin(&mut self) -> Vec<Arc<RenderImage>> {
        self.frames.retain(|_, parsed| Rc::strong_count(&parsed.frame) > 1);
        std::mem::take(&mut self.retired)
    }

    /// From the page's render: the frame's scenes read, and the buffers they
    /// name that aren't prepared yet fetched from the engine (once each).
    pub fn prepare(&mut self, place: usize, frame: &Rc<Vec<Value>>, engine: &FigureEngine) {
        let address = Rc::as_ptr(frame) as usize;
        if self.frames.contains_key(&address) {
            return;
        }
        // The page was read and run again (its file changed): the engine before it is gone, and its geometry
        // goes with it. The pictures shown stay until the new frames' are made.
        if self.engine != Some(engine.serial()) {
            self.engine = Some(engine.serial());
            self.renderer = Renderer::new();
            for state in self.places.values_mut() {
                state.recent.clear();
            }
        }
        // An engine's buffer ids are its figure's own: here they are the page's.
        let prefix = format!("{place}/");
        let mut entries = Vec::new();
        let mut named = HashSet::new();
        // The points the frame's labels ask each scene about (by the scene's `id`), and which group asks what.
        let found = scenes_of(frame);
        let scene_at = |id: &str| found.iter().position(|(shape, _, _)| shape.get("id").and_then(Value::as_str) == Some(id));
        let mut asked: Vec<Vec<scene3d::Probe>> = vec![Vec::new(); found.len()];
        let mut probes = HashMap::new();
        let mut groups = Vec::new();
        probing(frame, &mut groups);
        for (group, probe) in groups {
            let Some(scene) = probe.get("scene").and_then(Value::as_str).and_then(scene_at) else { continue };
            let Some(point) = probe.get("point").and_then(point_of) else { continue };
            let list = &mut asked[scene];
            // The objects it is inside (their places in the scene's list) don't hide it.
            list.push(scene3d::Probe { point, inside: inside_of(probe) });
            let at = list.len() - 1;
            let unless = probe
                .get("unless")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(point_of)
                .map(|p| {
                    list.push(p.into());
                    list.len() - 1
                })
                .collect();
            let also = probe
                .get("also")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(point_of)
                .map(|p| {
                    list.push(scene3d::Probe { point: p, inside: inside_of(probe) });
                    list.len() - 1
                })
                .collect();
            let hidden = probe.get("hidden").and_then(Value::as_f64).map_or(0., |h| h.clamp(0., 1.) as f32);
            probes.insert(group as *const Value as usize, Probe { scene, at, unless, also, hidden });
        }
        for (n, (shape, _, _)) in found.iter().enumerate() {
            let shape: &Value = shape;
            let Ok(mut scene) = scene3d::Scene::deserialize(shape) else { continue };
            for object in &mut scene.objects {
                let id = format!("{prefix}{}", object.geometry);
                if !self.renderer.contains(&id) && !named.contains(&id) {
                    self.stats.fetched += 1;
                    if let Some(geometry) =
                        engine.buffer_text(place, &object.geometry).and_then(|json| serde_json::from_str::<scene3d::Geometry>(&json).ok())
                    {
                        self.renderer.insert(&id, &geometry);
                    }
                }
                named.insert(id.clone());
                object.geometry = id;
            }
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            for key in DRAWN {
                super::sprite::hash_value(shape.get(key).unwrap_or(&Value::Null), &mut hasher);
            }
            let points = std::mem::take(&mut asked[n]);
            for probe in &points {
                (probe.point.map(f64::to_bits), &probe.inside).hash(&mut hasher);
            }
            entries.push(Entry {
                shape: shape as *const Value as usize,
                scene: Arc::new(scene),
                content: hasher.finish(),
                probes: Arc::new(points),
            });
        }
        self.frames.insert(address, Parsed { frame: frame.clone(), entries, probes });
        // Buffers no recent frame of any figure names are let go (the engine has released them, or will).
        let state = self.places.entry(place).or_default();
        state.recent.retain(|(of, _)| *of != address);
        state.recent.push_back((address, named));
        while state.recent.len() > RECENT {
            state.recent.pop_front();
        }
        let places = &self.places;
        self.renderer.retain(|id| places.values().any(|p| p.recent.iter().any(|(_, ids)| ids.contains(id))));
        self.stats.prepared = self.renderer.len();
    }

    /// The picture of a scene of the frame being painted.
    pub fn image(&self, place: usize, frame: &Rc<Vec<Value>>, shape: &Value) -> Option<Arc<RenderImage>> {
        let shown = self.places.get(&place)?.shown.as_ref().filter(|shown| Rc::ptr_eq(&shown.frame, frame))?;
        let parsed = self.frames.get(&(Rc::as_ptr(frame) as usize))?;
        let n = parsed.entries.iter().position(|entry| entry.shape == shape as *const Value as usize)?;
        shown.images.get(n).cloned().flatten()
    }

    /// How opaque a group with a `probe` is painted in the frame being painted: 1 where its point is seen
    /// in its scene's picture (and no point it yields to is), its `hidden` opacity where it isn't; 1 for
    /// any other group, and while the picture isn't made.
    pub fn label_opacity(&self, place: usize, frame: &Rc<Vec<Value>>, group: &Value) -> f32 {
        let Some(parsed) = self.frames.get(&(Rc::as_ptr(frame) as usize)) else { return 1. };
        let Some(probe) = parsed.probes.get(&(group as *const Value as usize)) else { return 1. };
        let Some(shown) = self.places.get(&place).and_then(|p| p.shown.as_ref()).filter(|shown| Rc::ptr_eq(&shown.frame, frame)) else {
            return 1.;
        };
        let seen = |at: usize| shown.seen.get(probe.scene).and_then(|list| list.get(at)).is_none_or(|v| *v >= 0.5);
        if seen(probe.at) && probe.also.iter().all(|at| seen(*at)) && !probe.unless.iter().any(|at| seen(*at)) { 1. } else { probe.hidden }
    }

    /// Whether the frame's scenes have been read (`prepare`): what is asked of them can be answered.
    pub fn read(&self, frame: &Rc<Vec<Value>>) -> bool {
        self.frames.contains_key(&(Rc::as_ptr(frame) as usize))
    }

    /// The part of its viewport a scene's objects cover, as fractions of it `[left, top, right, bottom]`:
    /// `None` when nothing of it is inside (or the frame isn't read).
    pub fn coverage(&self, frame: &Rc<Vec<Value>>, shape: &Value) -> Option<[f64; 4]> {
        let parsed = self.frames.get(&(Rc::as_ptr(frame) as usize))?;
        let entry = parsed.entries.iter().find(|entry| entry.shape == shape as *const Value as usize)?;
        self.renderer.coverage(&entry.scene)
    }

    fn retire(&mut self, images: Vec<Option<Arc<RenderImage>>>) {
        self.retired.extend(images.into_iter().flatten());
    }

    /// Verification runs: whether the figure's shown pictures are of `frame`, and at rest.
    pub fn shown_for_test(&self, place: usize, frame: &Rc<Vec<Value>>) -> Option<(bool, bool, usize)> {
        let shown = self.places.get(&place)?.shown.as_ref()?;
        Some((Rc::ptr_eq(&shown.frame, frame), shown.quality == Quality::Rest, shown.images.iter().flatten().count()))
    }
}

/// From a drawing's paint: the frame to paint for the figure at `place`,
/// its scenes' pictures ready. `current` when they are (made here if that's
/// quick), else the last frame whose pictures are, while `current`'s are
/// made off the UI thread. `k` is the display's pixels a figure unit.
pub fn resolve(
    cell: &Rc<RefCell<Scenes>>,
    place: usize,
    current: &Rc<Vec<Value>>,
    k: f32,
    entity: &WeakEntity<LearnPane>,
    cx: &mut App,
) -> Rc<Vec<Value>> {
    let mut scenes = cell.borrow_mut();
    let scenes = &mut *scenes;
    scenes.stats.paints += 1;
    let Some(parsed) = scenes.frames.get(&(Rc::as_ptr(current) as usize)) else { return current.clone() };
    let rects: Vec<Rect> = scenes_of(current).into_iter().map(|(shape, t, opacity)| rect_of(shape, &t, opacity, k)).collect();
    if rects.len() != parsed.entries.len() || rects.is_empty() {
        return current.clone();
    }
    let shots: Vec<Shot> = parsed
        .entries
        .iter()
        .zip(&rects)
        .map(|(entry, rect)| Shot {
            scene: entry.scene.clone(),
            size: picture_size(rect),
            opacity: rect.opacity,
            probes: entry.probes.clone(),
        })
        .collect();
    let keys: Vec<u64> = parsed
        .entries
        .iter()
        .zip(&shots)
        .map(|(entry, shot)| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            (entry.content, shot.size, shot.opacity.to_bits()).hash(&mut hasher);
            hasher.finish()
        })
        .collect();
    let sync = scenes.sync;
    let state = scenes.places.entry(place).or_default();
    // A change of what is drawn: the scene is drawn quickly while it changes, and at rest once it settles.
    if state.seen.as_ref() != Some(&keys) {
        let first = state.seen.is_none();
        state.seen = Some(keys.clone());
        state.seq += 1;
        if !first && !sync {
            state.changed = Some(Instant::now());
            let (entity, wait) = (entity.clone(), SETTLE + Duration::from_millis(8));
            state.settle = Some(cx.spawn(async move |cx| {
                cx.background_executor().timer(wait).await;
                let _ = entity.update(cx, |_, cx| cx.notify());
            }));
        }
    }
    let seq = state.seq;
    let active = !sync && state.changed.is_some_and(|at| at.elapsed() < SETTLE);
    let rest_later = |state: &mut Place, shots: Vec<Shot>, renderer: &Renderer, cx: &mut App| {
        if state.resting == Some(seq) {
            return;
        }
        state.resting = Some(seq);
        let (renderer, cell, entity) = (renderer.clone(), cell.clone(), entity.clone());
        let made = cx.background_executor().spawn(async move { render(&renderer, &shots, Quality::Rest) });
        cx.spawn(async move |cx| {
            let (pictures, ms) = made.await;
            let mut scenes = cell.borrow_mut();
            scenes.stats.rest += 1;
            scenes.stats.rest_ms = ms;
            let Some(state) = scenes.places.get_mut(&place) else { return };
            if state.resting == Some(seq) {
                state.resting = None;
            }
            // Still the scene shown: its picture at rest takes the quick one's place.
            let old = match state.shown.as_mut().filter(|shown| shown.seq == seq && shown.quality == Quality::Interactive) {
                Some(shown) => {
                    shown.quality = Quality::Rest;
                    let (made, seen) = images(pictures);
                    shown.seen = seen;
                    std::mem::replace(&mut shown.images, made)
                }
                None => return,
            };
            scenes.retire(old);
            drop(scenes);
            let _ = entity.update(cx, |_, cx| cx.notify());
        })
        .detach();
    };
    if let Some(shown) = state.shown.as_mut().filter(|shown| shown.keys == keys) {
        // The same scenes (the figure drew something else again, or nothing): their pictures stay.
        shown.frame = current.clone();
        shown.seq = seq;
        if shown.quality == Quality::Interactive && !active {
            rest_later(state, shots, &scenes.renderer, cx);
        }
        return current.clone();
    }
    if sync || state.shown.is_none() || (state.interactive_ms <= SYNC_MS && !scenes.off_thread_for_test) {
        // Made here: the picture and the frame's 2D shapes are of one frame.
        let quality = if sync { Quality::Rest } else { Quality::Interactive };
        let (pictures, ms) = render(&scenes.renderer, &shots, quality);
        if sync {
            scenes.stats.rest += 1;
            scenes.stats.rest_ms = ms;
        } else {
            state.took(ms);
            scenes.stats.interactive += 1;
            scenes.stats.interactive_ms = ms;
        }
        let (made, seen) = images(pictures);
        let old = state.shown.replace(Shown { frame: current.clone(), keys, images: made, seen, quality, seq });
        if !sync && !active {
            rest_later(state, shots, &scenes.renderer, cx);
        }
        if let Some(old) = old {
            scenes.retire(old.images);
        }
        return current.clone();
    }
    // Heavier: made off the UI thread, one at a time; the last frame whose pictures are ready is shown meanwhile.
    let held = state.shown.as_ref().map_or_else(|| current.clone(), |shown| shown.frame.clone());
    if !state.busy {
        state.busy = true;
        let (renderer, cell, entity, frame) = (scenes.renderer.clone(), cell.clone(), entity.clone(), current.clone());
        let made = cx.background_executor().spawn(async move { render(&renderer, &shots, Quality::Interactive) });
        cx.spawn(async move |cx| {
            let (pictures, ms) = made.await;
            let mut scenes = cell.borrow_mut();
            scenes.stats.interactive += 1;
            scenes.stats.interactive_off_thread += 1;
            scenes.stats.interactive_ms = ms;
            let Some(state) = scenes.places.get_mut(&place) else { return };
            state.busy = false;
            state.took(ms);
            // Unless a newer frame's pictures are shown already.
            if state.shown.as_ref().is_some_and(|shown| shown.seq >= seq) {
                return;
            }
            let (made, seen) = images(pictures);
            let old = state.shown.replace(Shown { frame, keys, images: made, seen, quality: Quality::Interactive, seq });
            if let Some(old) = old {
                scenes.retire(old.images);
            }
            drop(scenes);
            // The page draws again: this frame is shown, and the newest one's pictures are made next.
            let _ = entity.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }
    held
}

/// A scene as agents read it: where its camera is, what it looks at, and how many objects it draws.
pub fn describe(shape: &Value) -> String {
    let triple = |v: Option<&Value>| {
        v.and_then(Value::as_array).filter(|a| a.len() == 3).map(|a| {
            format!(
                "({})",
                a.iter().map(|n| format!("{}", (n.as_f64().unwrap_or(0.) * 100.).round() / 100.)).collect::<Vec<_>>().join(", ")
            )
        })
    };
    let camera = shape.get("camera");
    let objects = shape.get("objects").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let count = |kind: &str| objects.iter().filter(|o| o.get("kind").and_then(Value::as_str) == Some(kind)).count();
    let mut kinds = Vec::new();
    for (kind, one, many) in [
        ("mesh", "mesh", "meshes"),
        ("lines", "line", "lines"),
        ("segments", "set of segments", "sets of segments"),
        ("points", "set of points", "sets of points"),
    ] {
        let n = count(kind);
        if n > 0 {
            kinds.push(format!("{n} {}", if n == 1 { one } else { many }));
        }
    }
    let mut out = format!(
        "3D scene at ({:.0}, {:.0}), {:.0} × {:.0}",
        number(shape, "x"),
        number(shape, "y"),
        number(shape, "w"),
        number(shape, "h")
    );
    match (triple(camera.and_then(|c| c.get("position"))), triple(camera.and_then(|c| c.get("target")))) {
        (Some(position), Some(target)) => out.push_str(&format!(": camera at {position} looking at {target}")),
        (Some(position), None) => out.push_str(&format!(": camera at {position}")),
        _ => {}
    }
    if camera.and_then(|c| c.get("orthographic")).and_then(Value::as_bool) == Some(true) {
        out.push_str(" (orthographic)");
    }
    out.push_str(&format!("; {} object{}", objects.len(), if objects.len() == 1 { "" } else { "s" }));
    if !kinds.is_empty() {
        out.push_str(&format!(" ({})", kinds.join(", ")));
    }
    let transparent = objects.iter().filter(|o| o.get("opacity").and_then(Value::as_f64).is_some_and(|a| a < 1.)).count();
    if transparent > 0 {
        out.push_str(&format!(", {transparent} transparent"));
    }
    let turns = shape.get("drag").is_some_and(|v| !v.is_null());
    let zooms = shape.get("wheel").is_some_and(|v| !v.is_null());
    out.push_str(match (turns, zooms) {
        (true, true) => "; a drag turns it, a pinch or wheel zooms",
        (true, false) => "; a drag turns it",
        (false, true) => "; a pinch or wheel zooms",
        (false, false) => "; still",
    });
    out
}
