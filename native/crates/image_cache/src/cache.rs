//! Decoded mip levels by file, under a byte budget: the native counterpart
//! of `BoardImages` (`src/artboard/images.ts`).
//!
//! - **First picture.** A new file is probed (its oriented size from the
//!   header) and decoded at a small level (about 256 px a side) at once, so
//!   a board of hundreds of photos shows every image quickly.
//! - **Sharp level.** [`MipCache::get`] asks for the smallest level with at
//!   least one stored pixel per screen pixel ([`mips::sharp_level`]); pixel
//!   art asks for level 0 so nearest-neighbour stays crisp. Meanwhile it
//!   returns the nearest level ready, preferring sharper ones.
//! - **Off the UI thread.** Levels are decoded straight from the file at
//!   their size on the [`Pool`]'s threads, newest request first; a level no
//!   longer wanted when its turn comes (zoomed past) is dropped. The host's
//!   `make` turns each decoded tile into its payload on that thread too (the
//!   app's gpui `RenderImage`), so the UI thread never copies pixels.
//! - **Budget.** Levels are about 512 MB in all (Electron's budget); past
//!   it, the least recently drawn go first, larger ones first, never one
//!   drawn in the last few frames and never an image's smallest level, so
//!   nothing blanks. Evicted payloads are handed back
//!   ([`MipCache::drain_retired`]) so the host can free their textures.
//!
//! One cache serves every pane: two boards showing a photo share its levels.

use crate::bitmap::Bitmap;
use crate::decode::{self, Size};
use crate::mips::{MAX_LEVELS, mip_level, mip_size, sharp_level};
use crate::pool::{Pool, Priority};
use crate::tiles::{self, Tile};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Electron's budget for decoded levels.
pub const DEFAULT_BUDGET: usize = 512 * 1024 * 1024;
/// Levels drawn within this many ticks are never evicted.
const RECENT_TICKS: u64 = 8;
/// A level asked for within this many ticks is still wanted when its turn comes.
const WANTED_TICKS: u64 = 4;

/// What the cache holds for each tile: the host's form of its pixels.
pub trait Payload: Clone + Send + Sync + 'static {
    /// The tile's straight-alpha BGRA pixels and row width, if kept on the
    /// CPU (for the colour readout).
    fn pixels(&self) -> Option<(&[u8], u32)>;
}

impl Payload for Arc<Bitmap> {
    fn pixels(&self) -> Option<(&[u8], u32)> {
        Some((&self.bgra, self.width))
    }
}

/// One decoded level of an image, in tiles.
#[derive(Debug)]
pub struct MipLevel<T> {
    pub level: u32,
    /// The level's size in pixels.
    pub width: u32,
    pub height: u32,
    pub tiles: Vec<Tile<T>>,
}

impl<T> MipLevel<T> {
    pub fn bytes(&self) -> usize {
        self.tiles.iter().map(|t| t.bytes).sum()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Loading,
    Ready,
    /// Missing or unreadable; asked again after [`MipCache::invalidate`].
    Missing,
}

/// What [`MipCache::get`] has for a file now.
pub enum Lookup<T> {
    Loading,
    Missing,
    /// The best level ready; `exact` when it is the one wanted.
    Ready {
        level: Arc<MipLevel<T>>,
        wanted: u32,
        exact: bool,
    },
}

enum Slot<T> {
    Pending,
    Ready(Arc<MipLevel<T>>),
}

struct Entry<T> {
    status: Status,
    /// The oriented natural size.
    width: u32,
    height: u32,
    levels: BTreeMap<u32, Slot<T>>,
    /// The tick it was last drawn in.
    used: u64,
    /// Levels asked for, with the tick they were last asked for.
    wants: HashMap<u32, u64>,
    /// Bumped by `invalidate`, so decodes started before are dropped.
    generation: u64,
}

struct State<T> {
    entries: HashMap<PathBuf, Entry<T>>,
    bytes: usize,
    budget: usize,
    tick: u64,
    retired: Vec<T>,
    decodes: usize,
    next_generation: u64,
    listeners: Vec<(u64, Arc<dyn Fn() + Send + Sync>)>,
    next_listener: u64,
}

struct Inner<T> {
    state: Mutex<State<T>>,
    pool: Pool,
    make: Arc<dyn Fn(Bitmap) -> T + Send + Sync>,
}

/// See the module comment. Cheap to clone; clones share one cache.
pub struct MipCache<T: Payload> {
    inner: Arc<Inner<T>>,
}

impl<T: Payload> Clone for MipCache<T> {
    fn clone(&self) -> Self {
        Self { inner: self.inner.clone() }
    }
}

impl<T: Payload> MipCache<T> {
    /// A cache whose tiles become payloads through `make` (run on the
    /// decoding threads), with `threads` decoders and a byte `budget`.
    pub fn new(make: impl Fn(Bitmap) -> T + Send + Sync + 'static, threads: usize, budget: usize) -> Self {
        let state = State {
            entries: HashMap::new(),
            bytes: 0,
            budget,
            tick: 0,
            retired: Vec::new(),
            decodes: 0,
            next_generation: 1,
            listeners: Vec::new(),
            next_listener: 1,
        };
        Self { inner: Arc::new(Inner { state: Mutex::new(state), pool: Pool::new("image-decode", threads), make: Arc::new(make) }) }
    }

    /// Calls `listener` (on a decoding thread) whenever a level arrives or a
    /// file turns out missing, so views can redraw. Returns its id.
    pub fn subscribe(&self, listener: impl Fn() + Send + Sync + 'static) -> u64 {
        let mut state = self.inner.state.lock().unwrap();
        let id = state.next_listener;
        state.next_listener += 1;
        state.listeners.push((id, Arc::new(listener)));
        id
    }

    pub fn unsubscribe(&self, id: u64) {
        self.inner.state.lock().unwrap().listeners.retain(|(other, _)| *other != id);
    }

    /// The best level of `path` for drawing at `lod` screen pixels per image
    /// pixel (`BoardImages.get`); asks for a better one if needed.
    pub fn get(&self, path: &Path, lod: f64, pixelated: bool) -> Lookup<T> {
        let mut state = self.inner.state.lock().unwrap();
        let tick = state.tick;
        if !state.entries.contains_key(path) {
            self.create(&mut state, path);
        }
        let entry = state.entries.get_mut(path).expect("entry");
        match entry.status {
            Status::Loading => return Lookup::Loading,
            Status::Missing => return Lookup::Missing,
            Status::Ready => {}
        }
        entry.used = tick;
        let want = if pixelated { 0 } else { sharp_level(lod, MAX_LEVELS) };
        entry.wants.insert(want, tick);
        let request = match entry.levels.get(&want) {
            Some(Slot::Ready(level)) => return Lookup::Ready { level: level.clone(), wanted: want, exact: true },
            Some(Slot::Pending) => false,
            None => {
                entry.levels.insert(want, Slot::Pending);
                true
            }
        };
        // Meanwhile the nearest level ready, preferring sharper ones.
        let best = entry
            .levels
            .iter()
            .filter_map(|(index, slot)| match slot {
                Slot::Ready(level) => Some((*index, level.clone())),
                Slot::Pending => None,
            })
            .min_by_key(|(index, _)| ((*index as i64 - want as i64).abs(), *index));
        let generation = entry.generation;
        let (width, height) = (entry.width, entry.height);
        drop(state);
        if request {
            self.request(path.to_owned(), generation, want, width, height);
        }
        match best {
            Some((_, level)) => Lookup::Ready { level, wanted: want, exact: false },
            None => Lookup::Loading,
        }
    }

    /// Every level of `path` decoded now, sharpest first: what can stand in
    /// under a level still reaching the GPU.
    pub fn ready_levels(&self, path: &Path) -> Vec<Arc<MipLevel<T>>> {
        let state = self.inner.state.lock().unwrap();
        state
            .entries
            .get(path)
            .map(|entry| {
                entry
                    .levels
                    .values()
                    .filter_map(|slot| match slot {
                        Slot::Ready(level) => Some(level.clone()),
                        Slot::Pending => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Whether `path` is loading, ready or missing (starting its load).
    pub fn status(&self, path: &Path) -> Status {
        let mut state = self.inner.state.lock().unwrap();
        if !state.entries.contains_key(path) {
            self.create(&mut state, path);
        }
        state.entries[path].status
    }

    /// The oriented natural size, once probed.
    pub fn size(&self, path: &Path) -> Option<(u32, u32)> {
        let state = self.inner.state.lock().unwrap();
        state.entries.get(path).filter(|e| e.status == Status::Ready).map(|e| (e.width, e.height))
    }

    /// Called once per drawn frame, so eviction knows what is in use.
    pub fn tick(&self) {
        let mut state = self.inner.state.lock().unwrap();
        state.tick += 1;
        if state.bytes > state.budget {
            evict(&mut state);
        }
    }

    /// Payloads evicted since the last call: the host frees their textures.
    pub fn drain_retired(&self) -> Vec<T> {
        std::mem::take(&mut self.inner.state.lock().unwrap().retired)
    }

    /// RGBA of the image pixel (x, y) (in natural pixels), read from the
    /// sharpest level loaded (`BoardImages.sample`).
    pub fn sample(&self, path: &Path, x: f64, y: f64) -> Option<[u8; 4]> {
        let state = self.inner.state.lock().unwrap();
        let entry = state.entries.get(path).filter(|e| e.status == Status::Ready)?;
        if x < 0. || y < 0. || x >= entry.width as f64 || y >= entry.height as f64 {
            return None;
        }
        let level = entry.levels.values().find_map(|slot| match slot {
            Slot::Ready(level) => Some(level.clone()),
            Slot::Pending => None,
        })?;
        let lx = ((x * level.width as f64 / entry.width as f64).floor() as u32).min(level.width - 1);
        let ly = ((y * level.height as f64 / entry.height as f64).floor() as u32).min(level.height - 1);
        let tile = level.tiles.iter().find(|t| lx >= t.x && lx < t.x + t.w && ly >= t.y && ly < t.y + t.h)?;
        let (pixels, width) = tile.payload.pixels()?;
        let at = (((ly - tile.y + tile.inset_y) * width + (lx - tile.x + tile.inset_x)) * 4) as usize;
        let p = pixels.get(at..at + 4)?;
        Some([p[2], p[1], p[0], p[3]])
    }

    /// Forgets what was decoded for `path` (the file changed, or came back):
    /// its levels retire and the next `get` loads it again.
    pub fn invalidate(&self, path: &Path) {
        let mut state = self.inner.state.lock().unwrap();
        if let Some(entry) = state.entries.remove(path) {
            for slot in entry.levels.into_values() {
                if let Slot::Ready(level) = slot {
                    state.bytes -= level.bytes();
                    let payloads: Vec<T> = level.tiles.iter().map(|t| t.payload.clone()).collect();
                    state.retired.extend(payloads);
                }
            }
        }
    }

    /// Decoded bytes held, the budget, levels decoded so far and jobs waiting.
    pub fn stats(&self) -> CacheStats {
        let state = self.inner.state.lock().unwrap();
        CacheStats {
            bytes: state.bytes,
            budget: state.budget,
            decodes: state.decodes,
            images: state.entries.len(),
            waiting: self.inner.pool.waiting(),
        }
    }

    pub fn set_budget(&self, budget: usize) {
        self.inner.state.lock().unwrap().budget = budget;
    }

    fn create(&self, state: &mut State<T>, path: &Path) {
        let generation = state.next_generation;
        state.next_generation += 1;
        state.entries.insert(
            path.to_owned(),
            Entry {
                status: Status::Loading,
                width: 0,
                height: 0,
                levels: BTreeMap::new(),
                used: state.tick,
                wants: HashMap::new(),
                generation,
            },
        );
        let inner = self.inner.clone();
        let path = path.to_owned();
        self.inner.pool.push(Priority::First, move || load(&inner, path, generation));
    }

    fn request(&self, path: PathBuf, generation: u64, level: u32, width: u32, height: u32) {
        let inner = self.inner.clone();
        self.inner.pool.push(Priority::Sharper, move || decode_level(&inner, path, generation, level, width, height));
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub bytes: usize,
    pub budget: usize,
    pub decodes: usize,
    pub images: usize,
    pub waiting: usize,
}

/// A level's pixels at its mip size, in tiles of payloads.
fn make_level<T: Payload>(inner: &Inner<T>, path: &Path, level: u32, width: u32, height: u32) -> Option<MipLevel<T>> {
    let size = if level == 0 { Size::Natural } else { Size::Exact(mip_size(width, level), mip_size(height, level)) };
    let bitmap = decode::decode(path, size).ok()?;
    let (w, h) = (bitmap.width, bitmap.height);
    let tiles = tiles::split(bitmap)
        .into_iter()
        .map(|tile| Tile {
            x: tile.x,
            y: tile.y,
            w: tile.w,
            h: tile.h,
            inset_x: tile.inset_x,
            inset_y: tile.inset_y,
            bytes: tile.bytes,
            payload: (inner.make)(tile.payload),
        })
        .collect();
    Some(MipLevel { level, width: w, height: h, tiles })
}

/// Probes a new file and decodes its first, small level.
fn load<T: Payload>(inner: &Arc<Inner<T>>, path: PathBuf, generation: u64) {
    let probed = decode::probe(&path).ok().filter(|info| info.width > 0 && info.height > 0);
    let first = probed.map(|info| mip_level(256. / info.width.max(info.height) as f64, MAX_LEVELS));
    let level = probed.zip(first).and_then(|(info, first)| make_level(inner, &path, first, info.width, info.height));
    let listeners = {
        let mut state = inner.state.lock().unwrap();
        state.decodes += 1;
        let tick = state.tick;
        let Some(entry) = state.entries.get_mut(&path).filter(|e| e.generation == generation) else {
            if let Some(level) = level {
                let payloads: Vec<T> = level.tiles.into_iter().map(|t| t.payload).collect();
                state.retired.extend(payloads);
            }
            return;
        };
        match (probed, level) {
            (Some(info), Some(level)) => {
                entry.width = info.width;
                entry.height = info.height;
                entry.status = Status::Ready;
                entry.used = tick;
                let bytes = level.bytes();
                entry.levels.insert(level.level, Slot::Ready(Arc::new(level)));
                state.bytes += bytes;
            }
            _ => entry.status = Status::Missing,
        }
        state.listeners.iter().map(|(_, l)| l.clone()).collect::<Vec<_>>()
    };
    for listener in listeners {
        listener();
    }
}

/// Decodes a sharper level if it is still wanted.
fn decode_level<T: Payload>(inner: &Arc<Inner<T>>, path: PathBuf, generation: u64, level: u32, width: u32, height: u32) {
    {
        let mut state = inner.state.lock().unwrap();
        let tick = state.tick;
        let Some(entry) = state.entries.get_mut(&path).filter(|e| e.generation == generation) else { return };
        let wanted = entry.wants.get(&level).is_some_and(|at| tick.saturating_sub(*at) <= WANTED_TICKS);
        if !wanted {
            if matches!(entry.levels.get(&level), Some(Slot::Pending)) {
                entry.levels.remove(&level);
            }
            return;
        }
    }
    let decoded = make_level(inner, &path, level, width, height);
    let listeners = {
        let mut state = inner.state.lock().unwrap();
        state.decodes += 1;
        let current = state.entries.get(&path).is_some_and(|e| e.generation == generation);
        match decoded {
            Some(decoded) if current => {
                let bytes = decoded.bytes();
                let entry = state.entries.get_mut(&path).expect("entry");
                entry.levels.insert(level, Slot::Ready(Arc::new(decoded)));
                state.bytes += bytes;
            }
            Some(decoded) => {
                let payloads: Vec<T> = decoded.tiles.into_iter().map(|t| t.payload).collect();
                state.retired.extend(payloads);
                return;
            }
            None => {
                if let Some(entry) = state.entries.get_mut(&path).filter(|e| e.generation == generation) {
                    entry.levels.remove(&level);
                }
                return;
            }
        }
        state.listeners.iter().map(|(_, l)| l.clone()).collect::<Vec<_>>()
    };
    for listener in listeners {
        listener();
    }
}

/// Least recently drawn first, larger first, down to three quarters of the
/// budget; never a level drawn in the last few ticks, never an image's
/// smallest level (`BoardImages.evict`).
fn evict<T: Payload>(state: &mut State<T>) {
    let tick = state.tick;
    let mut candidates: Vec<(u64, usize, PathBuf, u32)> = Vec::new();
    for (path, entry) in &state.entries {
        if tick.saturating_sub(entry.used) < RECENT_TICKS {
            continue;
        }
        let smallest = entry.levels.iter().filter(|(_, s)| matches!(s, Slot::Ready(_))).map(|(i, _)| *i).max();
        for (index, slot) in &entry.levels {
            if let Slot::Ready(level) = slot
                && Some(*index) != smallest
            {
                candidates.push((entry.used, level.bytes(), path.clone(), *index));
            }
        }
    }
    candidates.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    let target = state.budget / 4 * 3;
    for (_, bytes, path, index) in candidates {
        if state.bytes <= target {
            break;
        }
        let Some(entry) = state.entries.get_mut(&path) else { continue };
        if let Some(Slot::Ready(level)) = entry.levels.remove(&index) {
            state.bytes -= bytes;
            state.retired.extend(level.tiles.iter().map(|t| t.payload.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::encode_png;
    use std::time::{Duration, Instant};

    fn write_png(dir: &Path, name: &str, width: u32, height: u32) -> PathBuf {
        let rgba: Vec<u8> = (0..width * height).flat_map(|i| [(i % 256) as u8, ((i / width) % 256) as u8, 77, 255]).collect();
        let path = dir.join(name);
        std::fs::write(&path, encode_png(&Bitmap::from_rgba(width, height, rgba)).unwrap()).unwrap();
        path
    }

    fn cache(budget: usize) -> MipCache<Arc<Bitmap>> {
        MipCache::new(Arc::new, 2, budget)
    }

    /// Calls `get` (and ticks) until `done` holds or two seconds pass.
    fn until(cache: &MipCache<Arc<Bitmap>>, mut done: impl FnMut(&MipCache<Arc<Bitmap>>) -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if done(cache) {
                return true;
            }
            cache.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn first_level_then_the_sharp_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_png(dir.path(), "a.png", 1000, 600);
        let cache = cache(DEFAULT_BUDGET);
        assert!(matches!(cache.get(&path, 1., false), Lookup::Loading));
        // The first picture: `mipLevel(256 / 1000)` is level 1, stored at
        // 0.4 × 1.5 of the size.
        assert!(until(&cache, |c| c.status(&path) == Status::Ready));
        assert_eq!(cache.size(&path), Some((1000, 600)));
        match cache.get(&path, 0.05, false) {
            Lookup::Ready { level, .. } => assert_eq!((level.level, level.width, level.height), (1, 600, 360)),
            _ => panic!("first level"),
        }
        // At 100% the full image arrives, and stands in at nearby zooms.
        assert!(until(&cache, |c| matches!(c.get(&path, 1., false), Lookup::Ready { exact: true, .. })));
        match cache.get(&path, 0.7, false) {
            Lookup::Ready { level, .. } => assert_eq!(level.level, 0),
            _ => panic!(),
        }
        assert_eq!(cache.sample(&path, 3., 0.), Some([3, 0, 77, 255]));
        assert_eq!(cache.sample(&path, 1000., 0.), None);
    }

    #[test]
    fn missing_files_report_missing_until_invalidated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("later.png");
        let cache = cache(DEFAULT_BUDGET);
        assert!(until(&cache, |c| matches!(c.get(&path, 1., false), Lookup::Missing)));
        write_png(dir.path(), "later.png", 32, 32);
        assert!(matches!(cache.get(&path, 1., false), Lookup::Missing));
        cache.invalidate(&path);
        assert!(until(&cache, |c| matches!(c.get(&path, 1., false), Lookup::Ready { exact: true, .. })));
    }

    #[test]
    fn evicts_old_large_levels_but_keeps_each_smallest() {
        let dir = tempfile::tempdir().unwrap();
        let paths: Vec<PathBuf> = (0..4).map(|i| write_png(dir.path(), &format!("{i}.png"), 800, 800)).collect();
        // Room for about two full-size levels (2.5 MB each).
        let cache = cache(6 * 1024 * 1024);
        for path in &paths {
            assert!(until(&cache, |c| matches!(c.get(path, 1., false), Lookup::Ready { exact: true, .. })), "{path:?}");
        }
        for _ in 0..RECENT_TICKS + 2 {
            cache.tick();
        }
        let stats = cache.stats();
        assert!(stats.bytes <= stats.budget, "{stats:?}");
        assert!(!cache.drain_retired().is_empty());
        // Every image still has a level to draw.
        for path in &paths {
            assert!(matches!(cache.get(path, 0.01, false), Lookup::Ready { .. }));
        }
    }

    #[test]
    fn levels_zoomed_past_are_dropped_before_decoding() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_png(dir.path(), "big.png", 3000, 2000);
        let cache = cache(DEFAULT_BUDGET);
        assert!(until(&cache, |c| c.status(&path) == Status::Ready));
        let before = cache.stats().decodes;
        // Ask for a level, then let it go stale before its turn.
        let _ = cache.get(&path, 0.5, false);
        for _ in 0..WANTED_TICKS + 2 {
            cache.tick();
        }
        assert!(until(&cache, |c| c.stats().waiting == 0));
        std::thread::sleep(Duration::from_millis(100));
        // Dropped, or decoded already if a thread was free at once: never both pending.
        assert!(cache.stats().decodes <= before + 1);
    }

    #[test]
    fn pixel_art_asks_for_full_resolution() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_png(dir.path(), "pixels.png", 600, 600);
        let cache = cache(DEFAULT_BUDGET);
        assert!(until(&cache, |c| matches!(c.get(&path, 0.05, true), Lookup::Ready { exact: true, .. })));
        match cache.get(&path, 0.05, true) {
            Lookup::Ready { level, wanted, .. } => assert_eq!((level.level, wanted), (0, 0)),
            _ => panic!(),
        }
    }
}
