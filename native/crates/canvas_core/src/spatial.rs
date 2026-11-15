//! A uniform-grid index of boxes: which shapes a viewport or brush overlaps,
//! and the candidates for a hit test, among tens of thousands of shapes. A grid
//! (rather than a tree) keeps updates cheap while a drag moves shapes every
//! frame: re-inserting a box that stays within the same cells only rewrites it.
//!
//! Each box is listed in every cell it touches, with its rect beside the key so
//! queries test boxes without a second lookup. A query reports a box only from
//! the first cell its range shares with the query's, so results need no set to
//! deduplicate. Boxes spanning more than [`MAX_CELLS`] cells (and degenerate ones:
//! negative sizes, NaN or infinite edges) go to an overflow list that every
//! query checks linearly; there should be few of them.

use crate::geom::{Rect, overlaps};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hash, Hasher};

/// Boxes covering more cells than this go to the overflow list.
pub const MAX_CELLS: i64 = 64;

/// Cell coordinates are clamped to this magnitude so huge pages can't overflow.
const LIMIT: f64 = (1 << 30) as f64;

/// FxHash-style mixing: the keys are small integers and cell pairs, for which
/// SipHash's DoS resistance only costs time.
#[derive(Default)]
struct Fx(u64);

impl Hasher for Fx {
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut word = [0u8; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.write_u64(u64::from_le_bytes(word));
        }
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    fn write_u32(&mut self, n: u32) {
        self.write_u64(n as u64);
    }
    fn write_i32(&mut self, n: i32) {
        self.write_u64(n as u32 as u64);
    }
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<Fx>>;

/// Inclusive cell ranges `[x0, x1] × [y0, y1]`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Range {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

impl Range {
    fn count(&self) -> i64 {
        (self.x1 as i64 - self.x0 as i64 + 1) * (self.y1 as i64 - self.y0 as i64 + 1)
    }
    fn has(&self, (x, y): (i32, i32)) -> bool {
        x >= self.x0 && x <= self.x1 && y >= self.y0 && y <= self.y1
    }
}

#[derive(Clone, Copy, Debug)]
enum Place {
    Cells(Range),
    /// Position in `overflow`.
    Overflow(usize),
}

/// Boxes by key, queried by overlap (shared edges count, as in [`overlaps`]).
pub struct SpatialIndex<K> {
    inv: f64,
    cells: FxMap<(i32, i32), Vec<(K, Rect)>>,
    entries: FxMap<K, (Rect, Place)>,
    overflow: Vec<(K, Rect)>,
}

impl<K: Copy + Eq + Hash + Ord> SpatialIndex<K> {
    /// An empty index with square cells `cell` page units wide. A few times a
    /// typical shape's size works well (most shapes then touch one to four cells).
    pub fn new(cell: f64) -> Self {
        assert!(cell > 0.0 && cell.is_finite(), "cell size must be positive");
        Self { inv: 1.0 / cell, cells: FxMap::default(), entries: FxMap::default(), overflow: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn clear(&mut self) {
        self.cells.clear();
        self.entries.clear();
        self.overflow.clear();
    }
    pub fn get(&self, key: K) -> Option<Rect> {
        self.entries.get(&key).map(|(rect, _)| *rect)
    }

    fn cell_of(&self, v: f64) -> i32 {
        (v * self.inv).floor().clamp(-LIMIT, LIMIT) as i32
    }
    fn range(&self, r: Rect) -> Range {
        Range { x0: self.cell_of(r.x), y0: self.cell_of(r.y), x1: self.cell_of(r.x + r.w), y1: self.cell_of(r.y + r.h) }
    }
    /// The cells a box goes in, or `None` for the overflow list.
    fn placement(&self, r: Rect) -> Option<Range> {
        let regular = r.w >= 0.0 && r.h >= 0.0 && (r.x + r.w).is_finite() && (r.y + r.h).is_finite() && r.x.is_finite() && r.y.is_finite();
        let range = self.range(r);
        (regular && range.count() <= MAX_CELLS).then_some(range)
    }

    /// Adds `key` with `rect`, replacing any box it had.
    pub fn insert(&mut self, key: K, rect: Rect) {
        let next = self.placement(rect);
        if let Some(&(_, Place::Cells(old))) = self.entries.get(&key)
            && next == Some(old)
        {
            // Same cells: rewrite the rect in place.
            for x in old.x0..=old.x1 {
                for y in old.y0..=old.y1 {
                    if let Some(slot) = self.cells.get_mut(&(x, y)).and_then(|list| list.iter_mut().find(|(k, _)| *k == key)) {
                        slot.1 = rect;
                    }
                }
            }
            self.entries.insert(key, (rect, Place::Cells(old)));
            return;
        }
        self.remove(key);
        let place = match next {
            Some(range) => {
                for x in range.x0..=range.x1 {
                    for y in range.y0..=range.y1 {
                        self.cells.entry((x, y)).or_default().push((key, rect));
                    }
                }
                Place::Cells(range)
            }
            None => {
                self.overflow.push((key, rect));
                Place::Overflow(self.overflow.len() - 1)
            }
        };
        self.entries.insert(key, (rect, place));
    }

    /// Removes `key`'s box, returning it. Touches only the cells the box was in.
    pub fn remove(&mut self, key: K) -> Option<Rect> {
        let (rect, place) = self.entries.remove(&key)?;
        match place {
            Place::Cells(range) => {
                for x in range.x0..=range.x1 {
                    for y in range.y0..=range.y1 {
                        if let Some(list) = self.cells.get_mut(&(x, y)) {
                            if let Some(i) = list.iter().position(|(k, _)| *k == key) {
                                list.swap_remove(i);
                            }
                            if list.is_empty() {
                                self.cells.remove(&(x, y));
                            }
                        }
                    }
                }
            }
            Place::Overflow(i) => {
                self.overflow.swap_remove(i);
                if let Some(&(moved, _)) = self.overflow.get(i)
                    && let Some(entry) = self.entries.get_mut(&moved)
                {
                    entry.1 = Place::Overflow(i);
                }
            }
        }
        Some(rect)
    }

    /// Keys whose boxes overlap `rect` (edges touching counts), each once, in no
    /// particular order: it depends on the grid's hashing and insertion history.
    /// Sort the result if order matters (e.g. by z-index for hit tests).
    pub fn query(&self, rect: Rect) -> Vec<K> {
        let mut out = Vec::new();
        self.query_into(rect, &mut out);
        out
    }

    /// [`query`](Self::query) into a reused buffer; replaces `out`'s contents.
    pub fn query_into(&self, rect: Rect, out: &mut Vec<K>) {
        out.clear();
        out.extend(self.overflow.iter().filter(|(_, r)| overlaps(*r, rect)).map(|(k, _)| *k));
        let Some(q) = self.placement_for_query(rect) else {
            // A degenerate query (NaN, infinite or negative extent): test every box.
            out.extend(
                self.entries.iter().filter(|(_, (r, place))| matches!(place, Place::Cells(_)) && overlaps(*r, rect)).map(|(k, _)| *k),
            );
            return;
        };
        let mut visit = |cell: (i32, i32), list: &Vec<(K, Rect)>| {
            for (key, r) in list {
                if overlaps(*r, rect) {
                    // Report each box from the first cell its range shares with the query's.
                    let own = self.range(*r);
                    if cell == (own.x0.max(q.x0), own.y0.max(q.y0)) {
                        out.push(*key);
                    }
                }
            }
        };
        if q.count() > self.cells.len() as i64 {
            for (cell, list) in &self.cells {
                if q.has(*cell) {
                    visit(*cell, list);
                }
            }
        } else {
            for x in q.x0..=q.x1 {
                for y in q.y0..=q.y1 {
                    if let Some(list) = self.cells.get(&(x, y)) {
                        visit((x, y), list);
                    }
                }
            }
        }
    }

    fn placement_for_query(&self, r: Rect) -> Option<Range> {
        let finite = r.x.is_finite() && r.y.is_finite() && (r.x + r.w).is_finite() && (r.y + r.h).is_finite();
        (finite && r.w >= 0.0 && r.h >= 0.0).then(|| self.range(r))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// xorshift64*: deterministic test data without a rand crate.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }
        fn float(&mut self) -> f64 {
            (self.next() >> 11) as f64 / (1u64 << 53) as f64
        }
        fn range(&mut self, lo: f64, hi: f64) -> f64 {
            lo + (hi - lo) * self.float()
        }
    }

    fn random_rect(rng: &mut Rng, extent: f64, big: f64) -> Rect {
        let w = if rng.float() < 0.02 { rng.range(0.0, big) } else { rng.range(0.0, 120.0) };
        let h = if rng.float() < 0.02 { rng.range(0.0, big) } else { rng.range(0.0, 120.0) };
        // Snap some edges to cell boundaries to exercise inclusive overlaps.
        let snap = |v: f64, rng: &mut Rng| if rng.float() < 0.1 { (v / 64.0).round() * 64.0 } else { v };
        Rect::new(snap(rng.range(-extent, extent), rng), snap(rng.range(-extent, extent), rng), w, h)
    }

    fn sorted(mut keys: Vec<u32>) -> Vec<u32> {
        keys.sort_unstable();
        keys
    }

    #[test]
    fn basics() {
        let mut index = SpatialIndex::new(100.0);
        index.insert(1u32, Rect::new(0.0, 0.0, 10.0, 10.0));
        index.insert(2, Rect::new(95.0, 95.0, 10.0, 10.0));
        index.insert(3, Rect::new(-1e6, -1e6, 2e6, 2e6));
        assert_eq!(index.len(), 3);
        assert_eq!(sorted(index.query(Rect::new(5.0, 5.0, 1.0, 1.0))), vec![1, 3]);
        assert_eq!(sorted(index.query(Rect::new(10.0, 10.0, 85.0, 85.0))), vec![1, 2, 3], "edges touch");
        assert_eq!(sorted(index.query(Rect::new(100.0, 100.0, 0.0, 0.0))), vec![2, 3]);
        index.insert(2, Rect::new(500.0, 500.0, 1.0, 1.0));
        assert_eq!(index.get(2), Some(Rect::new(500.0, 500.0, 1.0, 1.0)));
        assert_eq!(sorted(index.query(Rect::new(90.0, 90.0, 20.0, 20.0))), vec![3]);
        assert_eq!(index.remove(3), Some(Rect::new(-1e6, -1e6, 2e6, 2e6)));
        assert_eq!(index.remove(3), None);
        assert_eq!(index.query(Rect::new(400.0, 400.0, 200.0, 200.0)), vec![2]);
        index.insert(4, Rect::new(f64::NAN, 0.0, 1.0, 1.0));
        assert_eq!(
            sorted(index.query(Rect::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::INFINITY))),
            Vec::<u32>::new(),
            "NaN never overlaps; -inf + inf is NaN"
        );
        index.clear();
        assert!(index.is_empty() && index.query(Rect::new(0.0, 0.0, 1e9, 1e9)).is_empty());
    }

    #[test]
    fn matches_brute_force() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        let mut index = SpatialIndex::new(64.0);
        let mut truth: std::collections::BTreeMap<u32, Rect> = Default::default();
        let mut out = Vec::new();
        for round in 0..20_000u32 {
            let key = (rng.next() % 1500) as u32;
            match rng.next() % 10 {
                0..=5 => {
                    let rect = random_rect(&mut rng, 3000.0, 2000.0);
                    index.insert(key, rect);
                    truth.insert(key, rect);
                }
                6 => {
                    // Nudge within (usually) the same cells.
                    if let Some(r) = truth.get(&key).copied() {
                        let moved = Rect::new(r.x + rng.range(-2.0, 2.0), r.y + rng.range(-2.0, 2.0), r.w, r.h);
                        index.insert(key, moved);
                        truth.insert(key, moved);
                    }
                }
                7 => assert_eq!(index.remove(key), truth.remove(&key)),
                _ => {}
            }
            if round % 7 == 0 {
                let query = if rng.float() < 0.05 { Rect::new(-1e5, -1e5, 2e5, 2e5) } else { random_rect(&mut rng, 3000.0, 4000.0) };
                index.query_into(query, &mut out);
                let expected: Vec<u32> = truth.iter().filter(|(_, r)| overlaps(**r, query)).map(|(k, _)| *k).collect();
                assert_eq!(sorted(out.clone()), expected, "round {round}, query {query:?}");
            }
            assert_eq!(index.len(), truth.len());
        }
        for (key, rect) in &truth {
            assert_eq!(index.get(*key), Some(*rect));
        }
    }

    /// `cargo test -p canvas_core --release -- --ignored --nocapture spatial` prints timings.
    #[test]
    #[ignore]
    fn benchmark_50k() {
        use std::time::Instant;
        let mut rng = Rng(42);
        let rects: Vec<Rect> = (0..50_000).map(|_| random_rect(&mut rng, 20_000.0, 1000.0)).collect();
        let mut index = SpatialIndex::new(256.0);
        let start = Instant::now();
        for (i, r) in rects.iter().enumerate() {
            index.insert(i as u32, *r);
        }
        println!("insert 50k: {:?} ({} overflow)", start.elapsed(), index.overflow.len());
        let viewport = Rect::new(-800.0, -500.0, 1600.0, 1000.0);
        let mut out = Vec::new();
        let start = Instant::now();
        for _ in 0..1000 {
            index.query_into(viewport, &mut out);
        }
        println!("viewport query: {:?} each, {} hits", start.elapsed() / 1000, out.len());
        let start = Instant::now();
        for _ in 0..100 {
            index.query_into(Rect::new(-30_000.0, -30_000.0, 60_000.0, 60_000.0), &mut out);
        }
        println!("whole-page query: {:?} each, {} hits", start.elapsed() / 100, out.len());
        let start = Instant::now();
        let brute = rects.iter().filter(|r| overlaps(**r, viewport)).count();
        println!("brute-force viewport: {:?}, {brute} hits", start.elapsed());
        let start = Instant::now();
        for (i, r) in rects.iter().enumerate().take(10_000) {
            index.insert(i as u32, Rect::new(r.x + 3.0, r.y + 3.0, r.w, r.h));
        }
        println!("move 10k by 3: {:?}", start.elapsed());
        let start = Instant::now();
        for i in 0..50_000u32 {
            index.remove(i);
        }
        println!("remove 50k: {:?}", start.elapsed());
    }
}
