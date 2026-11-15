//! Tiled rendering for canvases that must pan and zoom at the display's rate
//! however much they hold.
//!
//! The scene renders into square tiles of [`TILE`] device pixels on a grid
//! anchored at the page origin, one grid per zoom: a frame only draws the
//! tiles' pictures, so its cost doesn't grow with the number of shapes. Tiles
//! render off the main thread ([`Workers`]); a pan reveals a few new ones at
//! the edges (a ring around the view renders ahead), and a zoom shows the
//! previous zoom's tiles scaled until the new ones are ready.
//!
//! [`Workers`] is a small pool of named threads with a last-in-first-out
//! queue (what was asked for most recently, what's on screen now, renders
//! first, as the Electron app's preview queue does) and keyed jobs: a job
//! queued again under the same key replaces the waiting one.

use crate::geom::Rect;
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};

/// A tile's side in device pixels.
pub const TILE: u32 = 512;

/// A tile of the grid at one zoom: column, row and the zoom's bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TileKey {
    pub column: i32,
    pub row: i32,
    /// `f64::to_bits` of the device scale (camera zoom × display scale).
    pub scale: u64,
}

impl TileKey {
    pub fn scale(&self) -> f64 {
        f64::from_bits(self.scale)
    }
    /// The page rectangle the tile covers.
    pub fn page_rect(&self) -> Rect {
        let side = TILE as f64 / self.scale();
        Rect { x: self.column as f64 * side, y: self.row as f64 * side, w: side, h: side }
    }
}

/// The tiles at device scale `scale` that cover `view` (page units), plus `margin` tiles around it,
/// nearest the view's centre first.
pub fn covering(view: Rect, scale: f64, margin: i32) -> Vec<TileKey> {
    if !(scale > 0.0) || !view.w.is_finite() || !view.h.is_finite() {
        return Vec::new();
    }
    let side = TILE as f64 / scale;
    let (c0, c1) = ((view.x / side).floor() as i32 - margin, ((view.x + view.w) / side).ceil() as i32 - 1 + margin);
    let (r0, r1) = ((view.y / side).floor() as i32 - margin, ((view.y + view.h) / side).ceil() as i32 - 1 + margin);
    // A pathological zoom-out would ask for millions of tiles; the caller never shows that many.
    if (c1 - c0 + 1) as i64 * (r1 - r0 + 1) as i64 > 4096 {
        return Vec::new();
    }
    let (cx, cy) = (view.x + view.w / 2.0, view.y + view.h / 2.0);
    let mut keys: Vec<TileKey> =
        (r0..=r1).flat_map(|row| (c0..=c1).map(move |column| TileKey { column, row, scale: scale.to_bits() })).collect();
    keys.sort_by(|a, b| {
        let distance = |k: &TileKey| {
            let r = k.page_rect();
            (r.x + r.w / 2.0 - cx).powi(2) + (r.y + r.h / 2.0 - cy).powi(2)
        };
        distance(a).total_cmp(&distance(b))
    });
    keys
}

type Job = Box<dyn FnOnce() + Send>;

struct Queue {
    jobs: VecDeque<(u64, Job)>,
    stopped: bool,
}

/// A pool of worker threads with a LIFO, keyed queue.
pub struct Workers {
    shared: Arc<(Mutex<Queue>, Condvar)>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Workers {
    /// `count` threads named `name-<i>`.
    pub fn new(name: &str, count: usize) -> Self {
        let shared = Arc::new((Mutex::new(Queue { jobs: VecDeque::new(), stopped: false }), Condvar::new()));
        let threads = (0..count.max(1))
            .map(|i| {
                let shared = shared.clone();
                std::thread::Builder::new()
                    .name(format!("{name}-{i}"))
                    .spawn(move || {
                        loop {
                            let job = {
                                let (lock, ready) = &*shared;
                                let mut queue = lock.lock().expect("queue");
                                loop {
                                    if queue.stopped {
                                        return;
                                    }
                                    if let Some((_, job)) = queue.jobs.pop_back() {
                                        break job;
                                    }
                                    queue = ready.wait(queue).expect("queue");
                                }
                            };
                            job();
                        }
                    })
                    .expect("worker thread")
            })
            .collect();
        Self { shared, threads }
    }

    /// Queues `job` as the next to run. A job still waiting under the same `key` is dropped.
    pub fn push(&self, key: u64, job: impl FnOnce() + Send + 'static) {
        let (lock, ready) = &*self.shared;
        let mut queue = lock.lock().expect("queue");
        queue.jobs.retain(|(k, _)| *k != key);
        queue.jobs.push_back((key, Box::new(job)));
        ready.notify_one();
    }

    /// Drops waiting jobs `keep` rejects (running ones finish).
    pub fn retain(&self, mut keep: impl FnMut(u64) -> bool) {
        self.shared.0.lock().expect("queue").jobs.retain(|(k, _)| keep(*k));
    }

    pub fn waiting(&self) -> usize {
        self.shared.0.lock().expect("queue").jobs.len()
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        let (lock, ready) = &*self.shared;
        lock.lock().expect("queue").stopped = true;
        ready.notify_all();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// A stable 64-bit key for a tile (FNV-1a over its fields).
pub fn job_key(parts: &[u64]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for part in parts {
        for byte in part.to_le_bytes() {
            hash = (hash ^ byte as u64).wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn covers_the_view_nearest_first() {
        let view = Rect { x: -100.0, y: 0.0, w: 1000.0, h: 600.0 };
        let keys = covering(view, 2.0, 0);
        // 256 page units per tile at scale 2: columns -1..=3, rows 0..=2.
        assert_eq!(keys.len(), 5 * 3);
        let centre = keys[0].page_rect();
        assert!(centre.x <= 400.0 && centre.x + centre.w >= 400.0);
        assert_eq!(covering(view, 2.0, 1).len(), 7 * 5);
        assert_eq!(covering(view, 1e-6, 0).len(), 2); // the view straddles x = 0
        assert!(covering(view, 1e6, 0).is_empty());
    }

    #[test]
    fn runs_newest_first_and_replaces_by_key() {
        let workers = Workers::new("test-tiles", 1);
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let (done_tx, done_rx) = mpsc::channel::<u32>();
        // Hold the only worker so the rest queue up.
        workers.push(0, move || {
            gate_rx.recv().unwrap();
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        for (key, value) in [(1, 1), (2, 2), (1, 10), (3, 3)] {
            let done = done_tx.clone();
            workers.push(key, move || done.send(value).unwrap());
        }
        gate_tx.send(()).unwrap();
        let order: Vec<u32> = (0..3).map(|_| done_rx.recv().unwrap()).collect();
        assert_eq!(order, [3, 10, 2]);
    }
}
