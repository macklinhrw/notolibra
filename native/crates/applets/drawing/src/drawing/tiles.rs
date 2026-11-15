//! The canvas's committed shapes as tiles (`canvas_core::tiles`): pictures of
//! 512 device pixels rendered on worker threads and uploaded once, so a frame
//! draws a few dozen images whatever the drawing holds, and panning and
//! zooming never wait on shapes.
//!
//! - **The scene** is the page's shapes minus the live ones (being created or
//!   transformed, which the overlay draws), with a spatial index. A new scene
//!   (an edit, a gesture starting or ending) marks the tiles under what
//!   changed as stale: they keep showing until their replacement arrives, so
//!   nothing blinks.
//! - **Zooming** shows the tiles of the last settled scale, stretched, until
//!   the new scale's tiles are ready (rendered once the zoom rests 90 ms).
//! - **Memory:** tiles not used for a while are dropped beyond 192 MB.

use canvas_core::geom::{Rect, overlaps};
use canvas_core::spatial::SpatialIndex;
use canvas_core::tiles::{TILE, TileKey, Workers, covering, job_key};
use drawing::model::{DARK_PALETTE, Shape};
use drawing::render::{PaintCache, SceneOptions, render_view};
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

/// What tiles are rendered from: an immutable snapshot of a page's committed shapes.
pub struct Scene {
    pub version: u64,
    /// In z-order.
    pub shapes: Arc<Vec<Arc<Shape>>>,
    index: SpatialIndex<u32>,
    by_id: HashMap<String, u32>,
    /// Shapes being edited as text draw without their text.
    pub editing: Option<String>,
    pub dim: HashSet<String>,
}

impl Scene {
    pub fn new(version: u64, shapes: Vec<Arc<Shape>>, editing: Option<String>, dim: HashSet<String>) -> Self {
        let mut index = SpatialIndex::new(512.0);
        let mut by_id = HashMap::with_capacity(shapes.len());
        for (i, shape) in shapes.iter().enumerate() {
            index.insert(i as u32, drawing::geometry::visual_bounds(shape));
            by_id.insert(shape.id.clone(), i as u32);
        }
        Self { version, shapes: Arc::new(shapes), index, by_id, editing, dim }
    }

    /// The shapes meeting `rect`, in z-order, with the frames that clip them.
    fn within(&self, rect: Rect) -> Vec<Arc<Shape>> {
        let mut hits = self.index.query(rect);
        let extra: Vec<u32> = hits
            .iter()
            .filter_map(|i| self.shapes[*i as usize].frame.as_deref().and_then(|frame| self.by_id.get(frame)).copied())
            .collect();
        hits.extend(extra);
        hits.sort_unstable();
        hits.dedup();
        hits.into_iter().map(|i| self.shapes[i as usize].clone()).collect()
    }

    /// The regions where this scene differs from `previous`: the old and new bounds of every
    /// shape added, removed or changed.
    pub fn changes_since(&self, previous: &Scene) -> Vec<Rect> {
        let mut rects = Vec::new();
        for shape in self.shapes.iter() {
            match previous.by_id.get(&shape.id) {
                Some(&i) if Arc::ptr_eq(&previous.shapes[i as usize], shape) => {}
                Some(&i) => {
                    rects.push(drawing::geometry::visual_bounds(&previous.shapes[i as usize]));
                    rects.push(drawing::geometry::visual_bounds(shape));
                }
                None => rects.push(drawing::geometry::visual_bounds(shape)),
            }
        }
        for shape in previous.shapes.iter() {
            if !self.by_id.contains_key(&shape.id) {
                rects.push(drawing::geometry::visual_bounds(shape));
            }
        }
        let editing = [&self.editing, &previous.editing];
        for id in editing.into_iter().flatten().chain(self.dim.symmetric_difference(&previous.dim)) {
            if let Some(&i) = self.by_id.get(id) {
                rects.push(drawing::geometry::visual_bounds(&self.shapes[i as usize]));
            }
        }
        rects
    }
}

struct Tile {
    image: Arc<RenderImage>,
    version: u64,
    used: u64,
}

/// A rendered tile on its way back to the UI thread.
struct Done {
    owner: u64,
    key: TileKey,
    version: u64,
    bgra: Vec<u8>,
}

/// The tile workers shared by every canvas, and where their results wait.
struct Shared {
    workers: Workers,
    done: Mutex<Vec<Done>>,
    paint: PaintCache,
}

fn shared() -> &'static Shared {
    static SHARED: OnceLock<Shared> = OnceLock::new();
    SHARED.get_or_init(|| {
        let threads = std::thread::available_parallelism().map_or(2, |n| (n.get() / 3).clamp(2, 4));
        Shared { workers: Workers::new("drawing-tiles", threads), done: Mutex::new(Vec::new()), paint: PaintCache::new() }
    })
}

/// The paint cache tiles use, for the overlay and exports too.
pub fn paint_cache() -> &'static PaintCache {
    &shared().paint
}

/// Images by attachment path, decoded for the renderers.
pub type ImageSource = Arc<dyn Fn(&str) -> Option<Arc<canvas_core::raster::Pixmap>> + Send + Sync>;

pub struct TileLayer {
    owner: u64,
    scene: Arc<Scene>,
    tiles: HashMap<TileKey, Tile>,
    /// Tiles asked for, with the scene version they'll show.
    pending: HashMap<TileKey, u64>,
    /// Tiles to render again (their region changed) though they still show.
    stale: HashSet<TileKey>,
    /// The scale tiles are drawn at once settled, and when the camera last changed scale.
    settled: Option<f64>,
    scale_changed: Instant,
    frame: u64,
    bytes: usize,
    retired: Vec<Arc<RenderImage>>,
    images: ImageSource,
    /// Called (from any thread) when a tile is ready.
    wake: Arc<dyn Fn() + Send + Sync>,
}

const BUDGET: usize = 192 * 1024 * 1024;
const SETTLE_MS: u128 = 90;

impl TileLayer {
    pub fn new(images: ImageSource, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self {
            owner: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            scene: Arc::new(Scene::new(0, Vec::new(), None, HashSet::new())),
            tiles: HashMap::new(),
            pending: HashMap::new(),
            stale: HashSet::new(),
            settled: None,
            scale_changed: Instant::now(),
            frame: 0,
            bytes: 0,
            retired: Vec::new(),
            images,
            wake,
        }
    }

    pub fn scene(&self) -> &Arc<Scene> {
        &self.scene
    }

    /// Replaces the scene; tiles under what changed render again.
    pub fn set_scene(&mut self, scene: Scene) {
        let dirty = scene.changes_since(&self.scene);
        self.scene = Arc::new(scene);
        if dirty.is_empty() {
            return;
        }
        for key in self.tiles.keys() {
            let rect = key.page_rect();
            if dirty.iter().any(|d| overlaps(*d, rect)) {
                self.stale.insert(*key);
            }
        }
        // Pending renders of an older scene can't show what changed.
        self.pending.retain(|key, _| !dirty.iter().any(|d| overlaps(*d, key.page_rect())));
    }

    /// Drops every tile (fonts, palette or images changed).
    pub fn invalidate(&mut self) {
        self.stale.extend(self.tiles.keys().copied());
        self.pending.clear();
    }

    /// Whether every tile showing `rect` at `scale` is current (for handing shapes from the overlay back to tiles).
    pub fn current(&self, rect: Rect, scale: f64) -> bool {
        let Some(settled) = self.settled else { return false };
        if (settled - scale).abs() > 1e-9 {
            return false;
        }
        covering(rect, settled, 0)
            .iter()
            .all(|key| self.tiles.get(key).is_some_and(|tile| tile.version == self.scene.version && !self.stale.contains(key)))
    }

    fn request(&mut self, key: TileKey) {
        if self.pending.get(&key) == Some(&self.scene.version) {
            return;
        }
        self.pending.insert(key, self.scene.version);
        let (scene, images, wake, owner) = (self.scene.clone(), self.images.clone(), self.wake.clone(), self.owner);
        shared().workers.push(job_key(&[owner, key.column as u64, key.row as u64, key.scale]), move || {
            let rect = key.page_rect();
            let shapes = scene.within(rect);
            let options = SceneOptions { skip: None, dim: Some(&scene.dim), editing: scene.editing.as_deref() };
            let lookup = |src: &str| images(src);
            let pixmap =
                render_view(&shapes, rect, key.scale(), TILE as u16, TILE as u16, None, &DARK_PALETTE, &shared().paint, &lookup, &options);
            let bgra = canvas_core::raster::bgra(&pixmap);
            shared().done.lock().expect("tiles").push(Done { owner, key, version: scene.version, bgra });
            wake();
        });
    }

    /// Takes finished tiles for this layer.
    fn collect(&mut self) {
        let mut done = shared().done.lock().expect("tiles");
        let mine: Vec<Done> = {
            let (mine, others): (Vec<Done>, Vec<Done>) = done.drain(..).partition(|d| d.owner == self.owner);
            *done = others;
            mine
        };
        drop(done);
        for result in mine {
            if self.pending.get(&result.key) == Some(&result.version) {
                self.pending.remove(&result.key);
            }
            if result.version != self.scene.version && self.tiles.get(&result.key).is_some_and(|t| t.version > result.version) {
                continue;
            }
            let Some(buffer) = image::RgbaImage::from_raw(TILE, TILE, result.bgra) else { continue };
            let image = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
            if result.version == self.scene.version {
                self.stale.remove(&result.key);
            }
            self.bytes += (TILE * TILE * 4) as usize;
            if let Some(old) = self.tiles.insert(result.key, Tile { image, version: result.version, used: self.frame }) {
                self.bytes -= (TILE * TILE * 4) as usize;
                self.retired.push(old.image);
            }
        }
    }

    /// Paints the tiles covering `view` (page units) into `bounds` at `zoom` (window points per
    /// unit) on a display of `device` pixels per point, and asks for missing or stale ones.
    /// Returns whether tiles are still on their way.
    pub fn paint(&mut self, bounds: Bounds<Pixels>, view: Rect, zoom: f64, device: f32, window: &mut Window) -> bool {
        self.frame += 1;
        for image in self.retired.drain(..) {
            let _ = window.drop_image(image);
        }
        self.collect();
        let scale = zoom * device as f64;
        let settled = *self.settled.get_or_insert(scale);
        let rested = self.scale_changed.elapsed().as_millis() >= SETTLE_MS;
        // A new scale renders once the zoom rests; until then the settled tiles stretch.
        if settled != scale && rested {
            let wanted = covering(view, scale, 0);
            for key in &wanted {
                if !self.tiles.contains_key(key) {
                    self.request(*key);
                }
            }
            if wanted.iter().all(|key| self.tiles.contains_key(key)) {
                self.settled = Some(scale);
            }
        }
        let settled = self.settled.unwrap_or(scale);
        let device = device as f64;
        // At the settled scale tiles land on whole device pixels; stretched, wherever the zoom puts them.
        let (ox, oy) =
            if settled == scale { ((-view.x * scale).round(), (-view.y * scale).round()) } else { (-view.x * scale, -view.y * scale) };
        let to_window = |rect: Rect| {
            let (x, y) = (rect.x * scale + ox, rect.y * scale + oy);
            Bounds::new(
                point(bounds.origin.x + px((x / device) as f32), bounds.origin.y + px((y / device) as f32)),
                size(px((rect.w * scale / device) as f32), px((rect.h * scale / device) as f32)),
            )
        };
        let visible = covering(view, settled, 0);
        let mut layers: Vec<(Rect, Arc<RenderImage>)> = Vec::new();
        for key in &visible {
            let rect = key.page_rect();
            match self.tiles.get_mut(key) {
                Some(tile) => {
                    tile.used = self.frame;
                    layers.push((rect, tile.image.clone()));
                    if self.stale.contains(key) {
                        self.request(*key);
                    }
                }
                None => {
                    self.request(*key);
                    // Cover the hole with any other scale's tile over it.
                    for (other, tile) in &self.tiles {
                        if other.scale != key.scale && overlaps(other.page_rect(), rect) {
                            layers.insert(0, (other.page_rect(), tile.image.clone()));
                        }
                    }
                }
            }
        }
        // Sharper tiles of the new scale show as they arrive.
        if settled != scale && rested {
            for key in covering(view, scale, 0) {
                if let Some(tile) = self.tiles.get(&key) {
                    layers.push((key.page_rect(), tile.image.clone()));
                }
            }
        }
        // A ring around the view renders ahead for panning.
        if settled == scale {
            let ring = covering(view, scale, 1);
            for key in &ring {
                if !self.tiles.contains_key(key) || self.stale.contains(key) {
                    self.request(*key);
                }
            }
            self.evict(&ring);
        }
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (rect, image) in layers {
                let target = to_window(rect);
                let _ = window.paint_image(target, target, Corners::default(), image, 0, false);
            }
        });
        !self.pending.is_empty() || settled != scale
    }

    /// Notes that the camera's scale changed (zooming): new tiles wait until it rests.
    pub fn scale_changing(&mut self) {
        self.scale_changed = Instant::now();
    }

    fn evict(&mut self, wanted: &[TileKey]) {
        if self.bytes <= BUDGET {
            return;
        }
        let keep: HashSet<&TileKey> = wanted.iter().collect();
        let mut old: Vec<(TileKey, u64)> = self.tiles.iter().filter(|(k, _)| !keep.contains(k)).map(|(k, t)| (*k, t.used)).collect();
        old.sort_by_key(|(_, used)| *used);
        for (key, _) in old {
            if self.bytes <= BUDGET * 3 / 4 {
                break;
            }
            if let Some(tile) = self.tiles.remove(&key) {
                self.bytes -= (TILE * TILE * 4) as usize;
                self.retired.push(tile.image);
            }
        }
    }

    /// Lets go of every tile's picture (the view is unloading).
    pub fn release(&mut self, window: &mut Window) {
        for (_, tile) in self.tiles.drain() {
            let _ = window.drop_image(tile.image);
        }
        for image in self.retired.drain(..) {
            let _ = window.drop_image(image);
        }
        self.bytes = 0;
        self.pending.clear();
        shared().workers.retain(|_| true);
    }
}
