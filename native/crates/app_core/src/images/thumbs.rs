//! The Library grid's thumbnails: `image_cache::thumbs` on disk, decoded on
//! the shared decoding threads into gpui payloads, kept in memory under a
//! byte budget (least recently drawn first), newest request first, and
//! dropped before decoding when the card scrolled away meanwhile. While a
//! larger tier loads, the largest smaller one ready stands in.

use super::Texture;
use image_cache::pool::{Pool, Priority};
use image_cache::thumbs::{TIERS, ThumbnailCache, tier};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// Decoded thumbnails kept in memory.
const MEMORY_BUDGET: usize = 256 * 1024 * 1024;
/// A thumbnail asked for within this many ticks is still wanted.
const WANTED_TICKS: u64 = 6;
/// One drawn this recently is never evicted.
const RECENT_TICKS: u64 = 4;

enum Slot {
    Pending { asked: u64 },
    Ready { texture: Texture, size: (u32, u32), used: u64 },
    Failed,
}

#[derive(Default)]
struct State {
    slots: HashMap<(PathBuf, u32), Slot>,
    bytes: usize,
    tick: u64,
    retired: Vec<Texture>,
    listeners: Vec<(u64, Arc<dyn Fn() + Send + Sync>)>,
    next_listener: u64,
    /// Thumbnails decoded so far (for measurements).
    decoded: usize,
}

pub struct Thumbnails {
    disk: ThumbnailCache,
    pool: Pool,
    state: Mutex<State>,
}

/// What [`Thumbnails::get`] has now.
pub enum Thumb {
    /// The tier wanted, or a smaller one standing in.
    Ready {
        texture: Texture,
        size: (u32, u32),
        exact: bool,
    },
    Pending,
    /// No thumbnail can be made (missing file, a format nothing previews).
    Failed,
}

pub fn service() -> &'static Thumbnails {
    static SERVICE: OnceLock<Thumbnails> = OnceLock::new();
    SERVICE.get_or_init(|| {
        let root = crate::vaults::support_dir().map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir);
        Thumbnails {
            disk: ThumbnailCache::new(root.join("library-thumbnails"), image_cache::thumbs::DEFAULT_LIMIT),
            pool: Pool::new("thumbnail", 3),
            state: Mutex::default(),
        }
    })
}

/// Textures evicted from memory, for the atlas to drop.
pub fn drain_retired() -> Vec<Texture> {
    match service().state.try_lock() {
        Ok(mut state) => std::mem::take(&mut state.retired),
        Err(_) => Vec::new(),
    }
}

impl Thumbnails {
    pub fn subscribe(&self, listener: impl Fn() + Send + Sync + 'static) -> u64 {
        let mut state = self.state.lock().unwrap();
        state.next_listener += 1;
        let id = state.next_listener;
        state.listeners.push((id, Arc::new(listener)));
        id
    }

    pub fn unsubscribe(&self, id: u64) {
        self.state.lock().unwrap().listeners.retain(|(other, _)| *other != id);
    }

    /// The thumbnail of `absolute` (vault path `relative`) for a card `size`
    /// device pixels on its longer side.
    pub fn get(&'static self, absolute: &Path, relative: &str, size: u32) -> Thumb {
        let wanted = tier(size);
        let mut state = self.state.lock().unwrap();
        let tick = state.tick;
        let key = (absolute.to_path_buf(), wanted);
        match state.slots.get_mut(&key) {
            Some(Slot::Ready { texture, size, used }) => {
                *used = tick;
                return Thumb::Ready { texture: texture.clone(), size: *size, exact: true };
            }
            Some(Slot::Failed) => return Thumb::Failed,
            Some(Slot::Pending { asked }) => *asked = tick,
            None => {
                state.slots.insert(key, Slot::Pending { asked: tick });
                let (absolute, relative) = (absolute.to_path_buf(), relative.to_owned());
                self.pool.push(Priority::First, move || self.make(absolute, relative, wanted));
            }
        }
        // Meanwhile the largest smaller tier ready, else the smallest larger one.
        let mut ready: Vec<(u32, Texture, (u32, u32))> = Vec::new();
        for tier in TIERS {
            if let Some(Slot::Ready { texture, size, used }) = state.slots.get_mut(&(absolute.to_path_buf(), tier)) {
                *used = tick;
                ready.push((tier, texture.clone(), *size));
            }
        }
        let below = ready.iter().filter(|t| t.0 <= wanted).max_by_key(|t| t.0);
        match below.or_else(|| ready.iter().filter(|t| t.0 > wanted).min_by_key(|t| t.0)) {
            Some((_, texture, size)) => Thumb::Ready { texture: texture.clone(), size: *size, exact: false },
            None => Thumb::Pending,
        }
    }

    /// Forgets `absolute`'s thumbnails in memory (its file changed).
    pub fn invalidate(&self, absolute: &Path) {
        let mut state = self.state.lock().unwrap();
        let keys: Vec<(PathBuf, u32)> = state.slots.keys().filter(|(path, _)| path == absolute).cloned().collect();
        for key in keys {
            if let Some(Slot::Ready { texture, .. }) = state.slots.remove(&key) {
                state.bytes -= texture.bytes();
                state.retired.push(texture);
            }
        }
    }

    /// Once per drawn frame of a view showing thumbnails.
    pub fn tick(&self) {
        let mut state = self.state.lock().unwrap();
        state.tick += 1;
        if state.bytes <= MEMORY_BUDGET {
            return;
        }
        let tick = state.tick;
        let mut old: Vec<(u64, (PathBuf, u32))> = state
            .slots
            .iter()
            .filter_map(|(key, slot)| match slot {
                Slot::Ready { used, .. } if tick - used >= RECENT_TICKS => Some((*used, key.clone())),
                _ => None,
            })
            .collect();
        old.sort();
        for (_, key) in old {
            if state.bytes <= MEMORY_BUDGET / 4 * 3 {
                break;
            }
            if let Some(Slot::Ready { texture, .. }) = state.slots.remove(&key) {
                state.bytes -= texture.bytes();
                state.retired.push(texture);
            }
        }
    }

    pub fn stats(&self) -> (usize, usize, usize) {
        let state = self.state.lock().unwrap();
        (state.bytes, state.decoded, self.pool.waiting())
    }

    fn make(&self, absolute: PathBuf, relative: String, wanted: u32) {
        {
            let mut state = self.state.lock().unwrap();
            let tick = state.tick;
            let key = (absolute.clone(), wanted);
            if let Some(Slot::Pending { asked }) = state.slots.get(&key)
                && tick.saturating_sub(*asked) > WANTED_TICKS
            {
                state.slots.remove(&key);
                return;
            }
        }
        let result = self.disk.thumbnail(&absolute, &relative, wanted);
        let listeners = {
            let mut state = self.state.lock().unwrap();
            state.decoded += 1;
            let key = (absolute, wanted);
            if !matches!(state.slots.get(&key), Some(Slot::Pending { .. })) {
                return;
            }
            match result {
                Ok(bitmap) => {
                    let size = (bitmap.width, bitmap.height);
                    let texture = Texture::from_bitmap(bitmap);
                    state.bytes += texture.bytes();
                    let used = state.tick;
                    state.slots.insert(key, Slot::Ready { texture, size, used });
                }
                Err(_) => {
                    state.slots.insert(key, Slot::Failed);
                }
            }
            state.listeners.iter().map(|(_, l)| l.clone()).collect::<Vec<_>>()
        };
        for listener in listeners {
            listener();
        }
    }
}
