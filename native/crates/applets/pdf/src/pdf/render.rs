//! Drawing pages off the UI thread, and the bitmaps kept for them.
//!
//! - **Tiles.** A page at the current zoom × the display's scale is cut into
//!   512-pixel tiles; only tiles near the viewport are drawn. One job draws
//!   the band of missing tiles on one page in a single CoreGraphics pass
//!   (each pass interprets the whole content stream, so a band is cheaper
//!   than its tiles one by one) and slices it.
//! - **Previews.** Every page near the viewport also gets a small preview
//!   (the sidebar's 140 px thumbnail at the display's scale). It stands in,
//!   stretched, wherever sharp tiles aren't drawn yet: while flinging, and
//!   right after a zoom, before the first tile arrives.
//! - **Stale while redrawing.** Tiles of earlier zooms stay in the cache and
//!   are drawn stretched under the new ones until those arrive, as PDF
//!   Expert keeps its last bitmap until the sharp one is ready.
//! - **Threads.** A few render threads share one document (CoreGraphics
//!   draws one document's pages concurrently) and take the most urgent job
//!   first. The pane replaces the
//!   whole queue whenever the view changes, so work for a page scrolled
//!   past is dropped before it starts.
//! - **Memory.** Tiles and previews have byte budgets; the least recently
//!   drawn go first, never ones drawn in the current frame. Dropped images
//!   leave gpui's atlas too, a few frames later (`Cache::retire`).

use super::engine::{self, Document, PageBox};
use futures::channel::mpsc::UnboundedSender;
use gpui_kit::gpui::RenderImage;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

/// Tile edge, device pixels. Four fit one of gpui's 1024² atlas textures.
pub const TILE: u32 = 512;
/// The preview's width in CSS pixels (`Thumbnail`'s `140 / width` scale).
pub const PREVIEW_WIDTH: f64 = 140.;
/// Byte budgets of the bitmaps kept (each also has a GPU copy once drawn).
/// Previews: about forty pages' worth (the pages a fling reaches next and
/// the sidebar's visible thumbnails).
pub const PREVIEW_BUDGET: usize = 16 * 1024 * 1024;

/// The tile budget for a viewport: what PDF Expert sizes its bitmaps to
/// (the window and two thirds of it again) is the viewport and a third of
/// it on each side; half as much again for the zoom just left. At least
/// 24 MB.
pub fn tile_budget(viewport: (f64, f64), dpr: f64) -> usize {
    let area = viewport.0 * viewport.1 * dpr * dpr * (5. / 3.) * (5. / 3.);
    ((area * 4. * 1.5) as usize).max(24 * 1024 * 1024)
}

/// A scale as a key: device pixels per PDF point, in thousandths.
pub fn scale_key(scale: f64) -> u32 {
    (scale * 1000.).round().max(1.) as u32
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct TileKey {
    pub page: u32,
    pub scale: u32,
    pub rotation: u16,
    pub dark: bool,
    pub col: u16,
    pub row: u16,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct PreviewKey {
    pub page: u32,
    pub rotation: u16,
    pub dark: bool,
    /// The preview's width in device pixels.
    pub width: u32,
}

#[derive(Clone, Debug)]
pub enum Job {
    /// Tiles `cols` × `rows` (inclusive) of a page at `scale`.
    Tiles { page: u32, b: PageBox, scale: f64, rotation: u16, dark: bool, cols: (u16, u16), rows: (u16, u16) },
    /// A page's preview, with the page's box as the pane laid it out.
    Preview(PreviewKey, PageBox),
}

impl Job {
    fn tiles(&self) -> Vec<TileKey> {
        match *self {
            Job::Tiles { page, scale, rotation, dark, cols, rows, .. } => {
                let mut keys = Vec::new();
                for row in rows.0..=rows.1 {
                    for col in cols.0..=cols.1 {
                        keys.push(TileKey { page, scale: scale_key(scale), rotation, dark, col, row });
                    }
                }
                keys
            }
            Job::Preview(..) => Vec::new(),
        }
    }
}

pub struct Rendered {
    pub image: Arc<RenderImage>,
    /// Device pixels.
    pub size: (u32, u32),
}

pub enum RenderEvent {
    Tiles(Vec<(TileKey, Rendered)>),
    Preview(PreviewKey, Rendered),
    Failed(u32, String),
}

#[derive(Default)]
struct State {
    queue: Vec<Job>,
    /// Started and not yet delivered.
    tiles: HashSet<TileKey>,
    previews: HashSet<PreviewKey>,
    closed: bool,
    /// Render times, for measurements.
    times: Vec<f64>,
}

/// The pane's render threads.
pub struct RenderService {
    shared: Arc<(Mutex<State>, Condvar)>,
}

impl Drop for RenderService {
    fn drop(&mut self) {
        let (state, wake) = &*self.shared;
        if let Ok(mut state) = state.lock() {
            state.closed = true;
            state.queue.clear();
        }
        wake.notify_all();
    }
}

impl RenderService {
    /// Starts `threads` render threads drawing `document`; each job carries
    /// its page's box as the pane laid the page out.
    pub fn start(document: Arc<dyn Document>, threads: usize, events: UnboundedSender<RenderEvent>) -> RenderService {
        let shared: Arc<(Mutex<State>, Condvar)> = Default::default();
        for index in 0..threads.max(1) {
            let (document, shared, events) = (document.clone(), shared.clone(), events.clone());
            let spawned = std::thread::Builder::new().name(format!("pdf-render-{index}")).spawn(move || {
                // What the reader is waiting to see: above background work
                // (and a compiler running beside).
                #[cfg(target_os = "macos")]
                // SAFETY: sets the calling thread's own QoS class.
                unsafe {
                    libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INITIATED, 0);
                }
                work(&*document, &shared, &events);
            });
            if let Err(error) = spawned {
                log::error!("pdf: cannot start a render thread: {error}");
            }
        }
        RenderService { shared }
    }

    /// Replaces the queue with `jobs`, most urgent first.
    pub fn replace(&self, jobs: Vec<Job>) {
        let (state, wake) = &*self.shared;
        let mut state = state.lock().unwrap();
        let any = !jobs.is_empty();
        state.queue = jobs;
        drop(state);
        if any {
            wake.notify_all();
        }
    }

    /// The pane has these bitmaps now.
    pub fn delivered(&self, event: &RenderEvent) {
        let mut state = self.shared.0.lock().unwrap();
        match event {
            RenderEvent::Tiles(tiles) => {
                for (key, _) in tiles {
                    state.tiles.remove(key);
                }
            }
            RenderEvent::Preview(key, _) => {
                state.previews.remove(key);
            }
            RenderEvent::Failed(..) => {}
        }
    }

    /// Tiles and previews being drawn, or drawn and not yet delivered.
    pub fn in_flight(&self) -> (HashSet<TileKey>, HashSet<PreviewKey>) {
        let state = self.shared.0.lock().unwrap();
        (state.tiles.clone(), state.previews.clone())
    }

    /// Whether nothing is queued or being drawn.
    pub fn idle(&self) -> bool {
        let state = self.shared.0.lock().unwrap();
        state.queue.is_empty() && state.tiles.is_empty() && state.previews.is_empty()
    }

    /// Render times recorded since the last call, in ms.
    pub fn take_times(&self) -> Vec<f64> {
        std::mem::take(&mut self.shared.0.lock().unwrap().times)
    }
}

fn work(document: &dyn Document, shared: &(Mutex<State>, Condvar), events: &UnboundedSender<RenderEvent>) {
    loop {
        let job = {
            let (state, wake) = shared;
            let mut state = state.lock().unwrap();
            loop {
                if state.closed {
                    return;
                }
                if !state.queue.is_empty() {
                    let job = state.queue.remove(0);
                    for key in job.tiles() {
                        state.tiles.insert(key);
                    }
                    if let Job::Preview(key, _) = &job {
                        state.previews.insert(*key);
                    }
                    break job;
                }
                state = wake.wait(state).unwrap();
            }
        };
        let started = Instant::now();
        let event = draw(document, &job);
        let ms = started.elapsed().as_secs_f64() * 1000.;
        if ms > 40. {
            match &job {
                Job::Tiles { page, cols, rows, .. } => {
                    log::debug!("pdf: render: page {} tiles {cols:?} × {rows:?} took {ms:.0} ms", page + 1)
                }
                Job::Preview(key, _) => log::debug!("pdf: render: page {} preview took {ms:.0} ms", key.page + 1),
            }
        }
        {
            // A drawn bitmap stays in flight until the pane has it
            // (`delivered`), so a plan made meanwhile doesn't ask again.
            let mut state = shared.0.lock().unwrap();
            if event.is_err() {
                for key in job.tiles() {
                    state.tiles.remove(&key);
                }
                if let Job::Preview(key, _) = &job {
                    state.previews.remove(key);
                }
            }
            state.times.push(ms);
        }
        let event = match event {
            Ok(other) => other,
            Err(error) => {
                let page = match job {
                    Job::Tiles { page, .. } => page,
                    Job::Preview(key, _) => key.page,
                };
                RenderEvent::Failed(page, error)
            }
        };
        if events.unbounded_send(event).is_err() {
            return;
        }
    }
}

/// A page's size in device pixels at `scale`: the canvas PDF.js would make.
pub fn page_pixels(page: &PageBox, rotation: u16, scale: f64) -> (u32, u32) {
    let (w, h) = page.size(rotation as i32);
    ((w * scale).ceil().max(1.) as u32, (h * scale).ceil().max(1.) as u32)
}

fn image(bgra: Vec<u8>, width: u32, height: u32) -> Option<Arc<RenderImage>> {
    let buffer = image::RgbaImage::from_raw(width, height, bgra)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

fn draw(document: &dyn Document, job: &Job) -> Result<RenderEvent, String> {
    match *job {
        Job::Tiles { page, ref b, scale, rotation, dark, cols, rows } => {
            let (pw, ph) = page_pixels(b, rotation, scale);
            let x0 = cols.0 as u32 * TILE;
            let y0 = rows.0 as u32 * TILE;
            let x1 = ((cols.1 as u32 + 1) * TILE).min(pw);
            let y1 = ((rows.1 as u32 + 1) * TILE).min(ph);
            if x1 <= x0 || y1 <= y0 {
                return Err("Empty tile range.".into());
            }
            let (w, h) = (x1 - x0, y1 - y0);
            let mut pixels = vec![0u8; (w * h * 4) as usize];
            let (t, _, _) = engine::viewport(b.view, b.rotate + rotation as i32, scale);
            document.render(page as usize, engine::translate(t, -(x0 as f64), -(y0 as f64)), w, h, &mut pixels)?;
            if dark {
                note_model::embeds::pdf_filter(&mut pixels);
            }
            let mut tiles = Vec::new();
            for row in rows.0..=rows.1 {
                for col in cols.0..=cols.1 {
                    let tx = col as u32 * TILE - x0;
                    let ty = row as u32 * TILE - y0;
                    let tw = TILE.min(w - tx);
                    let th = TILE.min(h - ty);
                    let mut bytes = Vec::with_capacity((tw * th * 4) as usize);
                    for y in ty..ty + th {
                        let start = ((y * w + tx) * 4) as usize;
                        bytes.extend_from_slice(&pixels[start..start + (tw * 4) as usize]);
                    }
                    let key = TileKey { page, scale: scale_key(scale), rotation, dark, col, row };
                    let image = image(bytes, tw, th).ok_or("Cannot keep a tile.")?;
                    tiles.push((key, Rendered { image, size: (tw, th) }));
                }
            }
            Ok(RenderEvent::Tiles(tiles))
        }
        Job::Preview(key, ref b) => {
            let (w, _) = b.size(key.rotation as i32);
            let scale = key.width as f64 / w;
            let (pw, ph) = page_pixels(b, key.rotation, scale);
            let mut pixels = vec![0u8; (pw * ph * 4) as usize];
            let (t, _, _) = engine::viewport(b.view, b.rotate + key.rotation as i32, scale);
            document.render(key.page as usize, t, pw, ph, &mut pixels)?;
            if key.dark {
                note_model::embeds::pdf_filter(&mut pixels);
            }
            let image = image(pixels, pw, ph).ok_or("Cannot keep a preview.")?;
            Ok(RenderEvent::Preview(key, Rendered { image, size: (pw, ph) }))
        }
    }
}

struct Entry {
    image: Arc<RenderImage>,
    size: (u32, u32),
    used: u64,
}

impl Entry {
    fn bytes(&self) -> usize {
        self.size.0 as usize * self.size.1 as usize * 4
    }
}

/// Frames a retired image stays in gpui's atlas: Metal keeps up to three
/// drawables in flight, so a frame four on is past every one that drew it.
const RETIRE_FRAMES: u64 = 4;

/// The bitmaps kept on the UI thread.
#[derive(Default)]
pub struct Cache {
    tiles: HashMap<TileKey, Entry>,
    previews: HashMap<PreviewKey, Entry>,
    tile_bytes: usize,
    preview_bytes: usize,
    /// The frame counter: entries drawn this frame are never evicted.
    pub clock: u64,
    /// Images dropped from the cache, with the frame they left it in, to
    /// drop from gpui's atlas once no frame in flight can still draw them.
    retired: Vec<(u64, Arc<RenderImage>)>,
    /// Per page: the scales it has tiles at (for stale drawing).
    scales: HashMap<(u32, u16, bool), HashSet<u32>>,
}

impl Cache {
    pub fn insert_tile(&mut self, key: TileKey, rendered: Rendered) {
        let entry = Entry { image: rendered.image, size: rendered.size, used: self.clock };
        self.tile_bytes += entry.bytes();
        self.scales.entry((key.page, key.rotation, key.dark)).or_default().insert(key.scale);
        if let Some(old) = self.tiles.insert(key, entry) {
            self.tile_bytes -= old.bytes();
            self.retire_image(old.image);
        }
    }

    pub fn insert_preview(&mut self, key: PreviewKey, rendered: Rendered) {
        let entry = Entry { image: rendered.image, size: rendered.size, used: self.clock };
        self.preview_bytes += entry.bytes();
        if let Some(old) = self.previews.insert(key, entry) {
            self.preview_bytes -= old.bytes();
            self.retire_image(old.image);
        }
    }

    /// Marks tiles and previews as used this frame (the plan's margin and
    /// the previews fetched ahead).
    pub fn keep(&mut self, tiles: &[TileKey], previews: &[PreviewKey]) {
        let clock = self.clock;
        for key in tiles {
            if let Some(entry) = self.tiles.get_mut(key) {
                entry.used = clock;
            }
        }
        for key in previews {
            if let Some(entry) = self.previews.get_mut(key) {
                entry.used = clock;
            }
        }
    }

    pub fn has_tile(&self, key: &TileKey) -> bool {
        self.tiles.contains_key(key)
    }

    pub fn has_preview(&self, key: &PreviewKey) -> bool {
        self.previews.contains_key(key)
    }

    /// A tile to draw, marked as used this frame.
    pub fn tile(&mut self, key: &TileKey) -> Option<(Arc<RenderImage>, (u32, u32))> {
        let clock = self.clock;
        self.tiles.get_mut(key).map(|entry| {
            entry.used = clock;
            (entry.image.clone(), entry.size)
        })
    }

    pub fn preview(&mut self, key: &PreviewKey) -> Option<(Arc<RenderImage>, (u32, u32))> {
        let clock = self.clock;
        self.previews.get_mut(key).map(|entry| {
            entry.used = clock;
            (entry.image.clone(), entry.size)
        })
    }

    /// The scales a page has tiles at.
    pub fn scales(&self, page: u32, rotation: u16, dark: bool) -> Vec<u32> {
        let mut scales: Vec<u32> = self.scales.get(&(page, rotation, dark)).map(|s| s.iter().copied().collect()).unwrap_or_default();
        scales.sort_unstable();
        scales
    }

    /// Evicts the least recently drawn bitmaps over budget.
    pub fn trim(&mut self, tile_budget: usize, preview_budget: usize) {
        let clock = self.clock;
        if self.tile_bytes > tile_budget {
            let mut order: Vec<(u64, TileKey)> = self.tiles.iter().filter(|(_, e)| e.used < clock).map(|(k, e)| (e.used, *k)).collect();
            order.sort_unstable_by_key(|(used, _)| *used);
            for (_, key) in order {
                if self.tile_bytes <= tile_budget {
                    break;
                }
                self.remove_tile(&key);
            }
        }
        if self.preview_bytes > preview_budget {
            let mut order: Vec<(u64, PreviewKey)> =
                self.previews.iter().filter(|(_, e)| e.used < clock).map(|(k, e)| (e.used, *k)).collect();
            order.sort_unstable_by_key(|(used, _)| *used);
            for (_, key) in order {
                if self.preview_bytes <= preview_budget {
                    break;
                }
                if let Some(entry) = self.previews.remove(&key) {
                    self.preview_bytes -= entry.bytes();
                    self.retire_image(entry.image);
                }
            }
        }
    }

    fn remove_tile(&mut self, key: &TileKey) {
        if let Some(entry) = self.tiles.remove(key) {
            self.tile_bytes -= entry.bytes();
            self.retire_image(entry.image);
            let still =
                self.tiles.keys().any(|k| k.page == key.page && k.scale == key.scale && k.rotation == key.rotation && k.dark == key.dark);
            if !still && let Some(scales) = self.scales.get_mut(&(key.page, key.rotation, key.dark)) {
                scales.remove(&key.scale);
            }
        }
    }

    /// A page's bitmaps, when its box turns out different.
    pub fn drop_page(&mut self, page: u32) {
        let keys: Vec<TileKey> = self.tiles.keys().filter(|k| k.page == page).copied().collect();
        for key in keys {
            self.remove_tile(&key);
        }
        let previews: Vec<PreviewKey> = self.previews.keys().filter(|k| k.page == page).copied().collect();
        for key in previews {
            if let Some(entry) = self.previews.remove(&key) {
                self.preview_bytes -= entry.bytes();
                self.retire_image(entry.image);
            }
        }
    }

    /// Everything, for a reload or close.
    pub fn clear(&mut self) {
        let clock = self.clock;
        let images = self.tiles.drain().map(|(_, e)| e.image).chain(self.previews.drain().map(|(_, e)| e.image));
        self.retired.extend(images.map(|image| (clock, image)));
        self.tile_bytes = 0;
        self.preview_bytes = 0;
        self.scales.clear();
    }

    fn retire_image(&mut self, image: Arc<RenderImage>) {
        self.retired.push((self.clock, image));
    }

    /// Images to drop from gpui's atlas: those retired `RETIRE_FRAMES`
    /// frames ago. gpui commits a frame to the GPU without waiting for it,
    /// and an image dropped at once frees its place in the atlas for the
    /// next tile, whose pixels are written straight in; a frame still on
    /// the GPU then shows that tile in the old one's place.
    pub fn retire(&mut self) -> Vec<Arc<RenderImage>> {
        let clock = self.clock;
        let (due, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.retired).into_iter().partition(|(at, _)| at + RETIRE_FRAMES <= clock);
        self.retired = kept;
        due.into_iter().map(|(_, image)| image).collect()
    }

    pub fn bytes(&self) -> (usize, usize) {
        (self.tile_bytes, self.preview_bytes)
    }
}
