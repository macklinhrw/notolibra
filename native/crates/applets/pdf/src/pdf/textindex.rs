//! Every page's text items, extracted once per document and cached on disk.
//!
//! - **Extraction:** a few workers, each with its own PDF.js
//!   (`super::js`, JavaScriptCore on macOS) over the shared bytes, take
//!   pages from one queue, the current page first, at utility priority.
//!   The items are PDF.js's own, so selection tuples stay the Electron
//!   app's. The workers end when every page is done.
//! - **Cache:** `<support>/pdf-text/<SHA-256 of the file>.txt1`, a compact
//!   binary file of each page's items and an index of their offsets,
//!   written as pages arrive (a partial file is readable at once) and
//!   renamed into place when complete. The folder keeps at most
//!   [`CACHE_BUDGET`], the least recently opened files going first. The
//!   next opening of the same file reads it back without running PDF.js.
//! - **Reading:** a page decodes from the file in well under a millisecond,
//!   so nothing keeps every page in memory; search scans page by page.

use super::bytes::PdfBytes;
use super::js;
use super::model::{PageText, TextItem, TextStyle};
use futures::channel::mpsc::UnboundedSender;
use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The cache folder's size budget.
pub const CACHE_BUDGET: u64 = 512 * 1024 * 1024;
/// Remembered file hashes kept (64 bytes each).
const REMEMBERED: usize = 4096;
const MAGIC: &[u8; 8] = b"NLPDFTX1";
const END: &[u8; 8] = b"NLPDFEND";

/// What the index tells the pane.
pub enum IndexEvent {
    /// Every page is available; `cached` if it came from disk.
    Complete { cached: bool, elapsed: Duration },
}

#[derive(Default)]
struct State {
    pages: usize,
    offsets: Vec<Option<(u64, u32)>>,
    file: Option<Arc<File>>,
    queue: VecDeque<usize>,
    done: usize,
    complete: bool,
    closed: bool,
    /// The workers have all stopped (finished, or failed to start).
    extraction_over: bool,
    /// Whether the workers (which open PDF.js while the file is hashed)
    /// are to extract: `None` until the cache has been looked for.
    go: Option<bool>,
    /// Searches waiting for a page: the worker runs at user-initiated
    /// priority meanwhile, so a busy machine doesn't starve the reader.
    waiting: usize,
}

/// The pane's handle; clones share one index. The last drop stops the
/// workers (an unfinished cache file is removed).
#[derive(Clone)]
pub struct TextIndex {
    shared: Arc<(Mutex<State>, Condvar)>,
    _owner: Arc<Owner>,
}

/// Closes the index when the pane's handles are gone.
struct Owner(Arc<(Mutex<State>, Condvar)>);

impl Drop for Owner {
    fn drop(&mut self) {
        let (state, wake) = &*self.0;
        if let Ok(mut state) = state.lock() {
            state.closed = true;
            state.queue.clear();
        }
        wake.notify_all();
    }
}

/// A search worker's view of the index: it doesn't keep the index open.
#[derive(Clone)]
pub struct Reader {
    shared: Arc<(Mutex<State>, Condvar)>,
}

fn cache_dir() -> PathBuf {
    crate::vaults::support_dir().map(|dir| dir.join("pdf-text")).unwrap_or_else(|| std::env::temp_dir().join("notolibra-pdf-text"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl TextIndex {
    /// Starts reading or building the index of `bytes` (`pages` pages),
    /// extracting from `first` on.
    pub fn start(bytes: Arc<PdfBytes>, pages: usize, first: usize, events: UnboundedSender<IndexEvent>) -> TextIndex {
        let shared: Arc<(Mutex<State>, Condvar)> = Default::default();
        {
            let mut state = shared.0.lock().unwrap();
            state.pages = pages;
            state.offsets = vec![None; pages];
            state.queue = (0..pages).map(|i| (first + i) % pages.max(1)).collect();
        }
        let thread_shared = shared.clone();
        let _ = std::thread::Builder::new().name("pdf-text-index".into()).spawn(move || build(bytes, thread_shared, events));
        TextIndex { _owner: Arc::new(Owner(shared.clone())), shared }
    }

    pub fn reader(&self) -> Reader {
        Reader { shared: self.shared.clone() }
    }

    /// Moves `pages` to the front of the queue, in order, leaving the rest
    /// of it as it was (a search's order, say).
    pub fn prioritize_pages(&self, pages: &[usize]) {
        let mut state = self.shared.0.lock().unwrap();
        let wanted: Vec<usize> = pages.iter().copied().filter(|page| state.queue.contains(page)).collect();
        if wanted.is_empty() || state.queue.iter().take(wanted.len()).eq(wanted.iter()) {
            return;
        }
        state.queue.retain(|page| !wanted.contains(page));
        for &page in wanted.iter().rev() {
            state.queue.push_front(page);
        }
    }

    /// Moves `page` (and the pages after it) to the front of the queue.
    pub fn prioritize(&self, page: usize) {
        let mut state = self.shared.0.lock().unwrap();
        if state.queue.front() == Some(&page) || !state.queue.contains(&page) {
            return;
        }
        let mut pending: Vec<usize> = state.queue.drain(..).collect();
        pending.sort_unstable();
        let at = pending.partition_point(|p| *p < page);
        pending.rotate_left(at);
        state.queue = pending.into();
    }

    /// Whether pages may still arrive (the file is being read or the
    /// workers extract).
    pub fn pending(&self) -> bool {
        !self.shared.0.lock().unwrap().extraction_over
    }

    /// Pages done and all pages.
    pub fn progress(&self) -> (usize, usize) {
        let state = self.shared.0.lock().unwrap();
        (state.done, state.pages)
    }

    pub fn page(&self, page: usize) -> Option<PageText> {
        self.reader().page(page)
    }
}

impl Reader {
    /// A page's text, if it has been extracted.
    pub fn page(&self, page: usize) -> Option<PageText> {
        let (file, (offset, len)) = {
            let state = self.shared.0.lock().unwrap();
            (state.file.clone()?, (*state.offsets.get(page)?)?)
        };
        let mut buffer = vec![0u8; len as usize];
        file.read_exact_at(&mut buffer, offset).ok()?;
        decode(&buffer)
    }

    /// Waits until `page` is extracted (or the index closes or stops):
    /// whether it's there.
    pub fn wait(&self, page: usize, cancelled: &dyn Fn() -> bool) -> bool {
        let (state, wake) = &*self.shared;
        let mut state = state.lock().unwrap();
        state.waiting += 1;
        let found = loop {
            if state.offsets.get(page).is_some_and(Option::is_some) {
                break true;
            }
            if state.closed || cancelled() || state.extraction_over {
                break false;
            }
            state = wake.wait_timeout(state, Duration::from_millis(50)).unwrap().0;
        };
        state.waiting -= 1;
        found
    }
}

/// One worker: with JavaScriptCore's JIT it extracts the 4,061-page manual
/// in about 12 s, and search reads pages as they arrive, the current page
/// first. Each worker holds a PDF.js document of its own (about +300 MB
/// at its peak on the manual, see [`RESTART_EVERY`]); four took 7.9 s but
/// +2.2 GB.
fn worker_count() -> usize {
    1
}

/// PDF.js keeps what it has read of every page (its caches grow about
/// 0.8 MB a page on the manual after the first fonts, and `cleanup` and
/// garbage collection give little back), so the worker starts a fresh
/// document every this many pages. Measured over 1,500 pages of the
/// manual: never 2.1 s, +600 MB; every 256 pages 3.1 s, +480 MB; every
/// 128 pages 4.3 s, +310 MB; every 64 pages 6.3 s, +210 MB.
const RESTART_EVERY: usize = 128;

/// The file's SHA-256: CommonCrypto (hardware SHA, ~2 GB/s) on macOS.
fn sha256(bytes: &[u8]) -> [u8; 32] {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn CC_SHA256(data: *const std::ffi::c_void, len: u32, md: *mut u8) -> *mut u8;
            fn CC_SHA256_Init(ctx: *mut [u8; 104]) -> i32;
            fn CC_SHA256_Update(ctx: *mut [u8; 104], data: *const std::ffi::c_void, len: u32) -> i32;
            fn CC_SHA256_Final(md: *mut u8, ctx: *mut [u8; 104]) -> i32;
        }
        let mut digest = [0u8; 32];
        // SAFETY: CommonCrypto over our own buffers; `CC_SHA256_CTX` is 104 bytes.
        unsafe {
            if bytes.len() <= u32::MAX as usize {
                CC_SHA256(bytes.as_ptr().cast(), bytes.len() as u32, digest.as_mut_ptr());
            } else {
                let mut context = [0u8; 104];
                CC_SHA256_Init(&mut context);
                for chunk in bytes.chunks(1 << 30) {
                    CC_SHA256_Update(&mut context, chunk.as_ptr().cast(), chunk.len() as u32);
                }
                CC_SHA256_Final(digest.as_mut_ptr(), &mut context);
            }
        }
        digest
    }
    #[cfg(not(target_os = "macos"))]
    {
        use sha2::Digest as _;
        sha2::Sha256::digest(bytes).into()
    }
}

/// The file's SHA-256 as hex, remembered by its identity (a small file
/// per identity beside the caches, `<SHA-256 of the identity>.id`) so a
/// file seen before, unchanged, isn't read in full again.
fn file_digest(bytes: &PdfBytes, dir: &Path) -> String {
    let started = Instant::now();
    let remembered = bytes.identity.as_ref().map(|identity| dir.join(format!("{}.id", hex(&sha256(identity.as_bytes())))));
    if let Some(digest) = remembered
        .as_ref()
        .and_then(|file| std::fs::read_to_string(file).ok())
        .filter(|digest| digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        if let Some(file) = remembered.as_ref().and_then(|file| File::options().write(true).open(file).ok()) {
            let _ = file.set_modified(std::time::SystemTime::now());
        }
        log::info!("pdf: text index: hash remembered ({:.1} ms)", started.elapsed().as_secs_f64() * 1000.);
        return digest;
    }
    let digest = hex(&bytes.read_all(sha256));
    if let Some(file) = remembered {
        let _ = std::fs::write(file, &digest);
    }
    log::info!("pdf: text index: hashed {} MB in {:.0} ms", bytes.len() / 1_000_000, started.elapsed().as_secs_f64() * 1000.);
    digest
}

fn build(bytes: Arc<PdfBytes>, shared: Arc<(Mutex<State>, Condvar)>, events: UnboundedSender<IndexEvent>) {
    let started = Instant::now();
    let pages = shared.0.lock().unwrap().pages;
    // The workers open their PDF.js while the file is hashed (each takes
    // about as long), then extract only if there's no cache.
    let (tx, rx) = std::sync::mpsc::channel::<(usize, Vec<u8>)>();
    let workers = worker_count().min(pages.max(1));
    for index in 0..workers {
        let (bytes, shared, tx) = (bytes.clone(), shared.clone(), tx.clone());
        let _ = std::thread::Builder::new()
            .name(format!("pdf-text-{index}"))
            .stack_size(32 * 1024 * 1024)
            .spawn(move || extract(bytes, shared, tx));
    }
    drop(tx);
    let release = |shared: &Arc<(Mutex<State>, Condvar)>, go: bool| {
        shared.0.lock().unwrap().go = Some(go);
        shared.1.notify_all();
    };
    let dir = cache_dir();
    let _ = std::fs::create_dir_all(&dir);
    let digest = file_digest(&bytes, &dir);
    drop(bytes);
    let path = dir.join(format!("{digest}.txt1"));
    if let Some((file, offsets)) = read_cache(&path, pages) {
        release(&shared, false);
        let _ = file.set_modified(std::time::SystemTime::now());
        let mut state = shared.0.lock().unwrap();
        state.offsets = offsets.into_iter().map(Some).collect();
        state.file = Some(Arc::new(file));
        state.queue.clear();
        state.done = pages;
        state.complete = true;
        state.extraction_over = true;
        drop(state);
        shared.1.notify_all();
        log::info!("pdf: text index: {pages} pages from the cache in {:.0} ms", started.elapsed().as_secs_f64() * 1000.);
        let _ = events.unbounded_send(IndexEvent::Complete { cached: true, elapsed: started.elapsed() });
        return;
    }
    // Build it: workers extract, this thread writes.
    let partial = dir.join(format!("{digest}.partial-{}", std::process::id()));
    let stop = |shared: &Arc<(Mutex<State>, Condvar)>| {
        let mut state = shared.0.lock().unwrap();
        state.extraction_over = true;
        state.go = Some(false);
        drop(state);
        shared.1.notify_all();
    };
    let Ok(mut writer) = std::fs::OpenOptions::new().create(true).truncate(true).read(true).write(true).open(&partial) else {
        return stop(&shared);
    };
    let Ok(reader) = File::open(&partial) else { return stop(&shared) };
    if writer.write_all(MAGIC).and_then(|_| writer.write_all(&(pages as u32).to_le_bytes())).is_err() {
        return stop(&shared);
    }
    let mut position = 12u64;
    shared.0.lock().unwrap().file = Some(Arc::new(reader));
    release(&shared, true);
    let mut written = 0;
    while let Ok((page, record)) = rx.recv() {
        if writer.write_all(&record).is_err() {
            break;
        }
        let mut state = shared.0.lock().unwrap();
        if page < state.offsets.len() && state.offsets[page].is_none() {
            state.offsets[page] = Some((position, record.len() as u32));
            state.done += 1;
            written += 1;
        }
        drop(state);
        shared.1.notify_all();
        position += record.len() as u64;
    }
    let (offsets, closed) = {
        let mut state = shared.0.lock().unwrap();
        state.extraction_over = true;
        (state.offsets.clone(), state.closed)
    };
    shared.1.notify_all();
    if closed || written < pages || offsets.iter().any(Option::is_none) {
        let _ = std::fs::remove_file(&partial);
        return;
    }
    // The index, then the file renamed into place.
    let mut index = Vec::with_capacity(pages * 12 + 16);
    for (offset, len) in offsets.into_iter().flatten() {
        index.extend_from_slice(&offset.to_le_bytes());
        index.extend_from_slice(&len.to_le_bytes());
    }
    index.extend_from_slice(&position.to_le_bytes());
    index.extend_from_slice(END);
    if writer.write_all(&index).and_then(|_| writer.flush()).is_ok() && std::fs::rename(&partial, &path).is_ok() {
        shared.0.lock().unwrap().complete = true;
        log::info!(
            "pdf: text index: {pages} pages extracted by {workers} workers in {:.0} ms ({} KB cached)",
            started.elapsed().as_secs_f64() * 1000.,
            (position as usize + index.len()) / 1024
        );
        trim_cache(&dir, &path);
        let _ = events.unbounded_send(IndexEvent::Complete { cached: false, elapsed: started.elapsed() });
    } else {
        let _ = std::fs::remove_file(&partial);
    }
}

fn extract(bytes: Arc<PdfBytes>, shared: Arc<(Mutex<State>, Condvar)>, tx: std::sync::mpsc::Sender<(usize, Vec<u8>)>) {
    set_priority(Priority::Background);
    let mut boosted = false;
    let Ok((mut engine, _)) = js::start(bytes.clone()) else { return };
    {
        let (state, wake) = &*shared;
        let mut state = state.lock().unwrap();
        while state.go.is_none() && !state.closed {
            state = wake.wait(state).unwrap();
        }
        if state.go != Some(true) || state.closed {
            return;
        }
    }
    let mut since_restart = 0;
    loop {
        let (page, urgent) = {
            let mut state = shared.0.lock().unwrap();
            if state.closed {
                return;
            }
            match state.queue.pop_front() {
                Some(page) => (page, state.waiting > 0),
                None => return,
            }
        };
        if urgent != boosted {
            boosted = urgent;
            set_priority(if urgent { Priority::Reader } else { Priority::Background });
        }
        let record = engine.call("text", Some(page)).and_then(|json| super::model::page_text(&json)).map(|text| encode(&text));
        let record = match record {
            Ok(record) => record,
            // An unreadable page is cached empty, as the model reports it.
            Err(_) => encode(&PageText { view: [0.; 4], rotate: 0, items: Vec::new(), styles: HashMap::new() }),
        };
        if tx.send((page, record)).is_err() {
            return;
        }
        since_restart += 1;
        if since_restart >= RESTART_EVERY {
            since_restart = 0;
            drop(engine);
            let Ok((fresh, _)) = js::start(bytes.clone()) else { return };
            engine = fresh;
        }
    }
}

enum Priority {
    Background,
    Reader,
}

fn set_priority(priority: Priority) {
    #[cfg(target_os = "macos")]
    // SAFETY: sets the calling thread's own QoS class.
    unsafe {
        let class = match priority {
            Priority::Background => libc::qos_class_t::QOS_CLASS_UTILITY,
            Priority::Reader => libc::qos_class_t::QOS_CLASS_USER_INITIATED,
        };
        libc::pthread_set_qos_class_self_np(class, 0);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = priority;
}

/// A complete cache file's offsets, if it matches.
fn read_cache(path: &Path, pages: usize) -> Option<(File, Vec<(u64, u32)>)> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut head = [0u8; 12];
    file.read_exact(&mut head).ok()?;
    if &head[..8] != MAGIC || u32::from_le_bytes(head[8..12].try_into().ok()?) as usize != pages {
        return None;
    }
    let mut tail = [0u8; 16];
    file.seek(SeekFrom::Start(len.checked_sub(16)?)).ok()?;
    file.read_exact(&mut tail).ok()?;
    if &tail[8..] != END {
        return None;
    }
    let index_at = u64::from_le_bytes(tail[..8].try_into().ok()?);
    let mut index = vec![0u8; pages * 12];
    file.seek(SeekFrom::Start(index_at)).ok()?;
    file.read_exact(&mut index).ok()?;
    let offsets = index
        .chunks_exact(12)
        .map(|c| (u64::from_le_bytes(c[..8].try_into().unwrap()), u32::from_le_bytes(c[8..].try_into().unwrap())))
        .collect();
    Some((file, offsets))
}

/// Removes the least recently opened cache files over the budget.
/// Keeps the caches within [`CACHE_BUDGET`] and the remembered hashes to
/// the [`REMEMBERED`] most recent, the least recently used going first.
fn trim_cache(dir: &Path, keep: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut caches = Vec::new();
    let mut hashes = Vec::new();
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        let path = entry.path();
        let file = (meta.modified().unwrap_or(std::time::UNIX_EPOCH), meta.len(), path.clone());
        match path.extension().and_then(|e| e.to_str()) {
            Some("txt1") => caches.push(file),
            Some("id") => hashes.push(file),
            _ => {}
        }
    }
    let mut total: u64 = caches.iter().map(|f| f.1).sum();
    caches.sort();
    for (_, len, path) in caches {
        if total <= CACHE_BUDGET {
            break;
        }
        if path != keep {
            let _ = std::fs::remove_file(&path);
            total -= len;
        }
    }
    hashes.sort();
    let excess = hashes.len().saturating_sub(REMEMBERED);
    for (_, _, path) in hashes.into_iter().take(excess) {
        let _ = std::fs::remove_file(path);
    }
}

// The record format: little-endian; strings as a u32 length and UTF-8.

fn put_str(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(text.as_bytes());
}

fn put_f64(out: &mut Vec<u8>, value: f64) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// A page's text as a cache record.
pub fn encode(page: &PageText) -> Vec<u8> {
    let mut out = Vec::with_capacity(64 + page.items.len() * 96);
    for v in page.view {
        put_f64(&mut out, v);
    }
    out.extend_from_slice(&page.rotate.to_le_bytes());
    let mut styles: Vec<(&String, &TextStyle)> = page.styles.iter().collect();
    styles.sort_by(|a, b| a.0.cmp(b.0));
    out.extend_from_slice(&(styles.len() as u32).to_le_bytes());
    for (name, style) in styles {
        put_str(&mut out, name);
        put_str(&mut out, &style.family);
        put_f64(&mut out, style.ascent);
        put_f64(&mut out, style.descent);
        out.push(style.vertical as u8);
    }
    out.extend_from_slice(&(page.items.len() as u32).to_le_bytes());
    for item in &page.items {
        put_str(&mut out, &item.text);
        put_str(&mut out, &item.dir);
        for v in item.transform {
            put_f64(&mut out, v);
        }
        put_f64(&mut out, item.width);
        put_f64(&mut out, item.height);
        out.push(item.has_eol as u8);
        put_str(&mut out, &item.font);
    }
    out
}

struct Cursor<'a> {
    data: &'a [u8],
    at: usize,
}

impl Cursor<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let slice = self.data.get(self.at..self.at + n)?;
        self.at += n;
        Some(slice)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn i32(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn f64(&mut self) -> Option<f64> {
        Some(f64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn str(&mut self) -> Option<String> {
        let len = self.u32()? as usize;
        String::from_utf8(self.take(len)?.to_vec()).ok()
    }
}

/// A cache record back as a page's text.
pub fn decode(data: &[u8]) -> Option<PageText> {
    let mut c = Cursor { data, at: 0 };
    let view = [c.f64()?, c.f64()?, c.f64()?, c.f64()?];
    let rotate = c.i32()?;
    let mut styles = HashMap::new();
    for _ in 0..c.u32()? {
        let name = c.str()?;
        let style = TextStyle { family: c.str()?, ascent: c.f64()?, descent: c.f64()?, vertical: c.u8()? != 0 };
        styles.insert(name, style);
    }
    let count = c.u32()? as usize;
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        let text = c.str()?;
        let dir = c.str()?;
        let transform = [c.f64()?, c.f64()?, c.f64()?, c.f64()?, c.f64()?, c.f64()?];
        let (width, height) = (c.f64()?, c.f64()?);
        let has_eol = c.u8()? != 0;
        let font = c.str()?;
        items.push(TextItem { units: text.encode_utf16().count() as u32, text, dir, transform, width, height, has_eol, font });
    }
    Some(PageText { view, rotate, items, styles })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_round_trip() {
        let pages = super::super::model::extract_all(&crate::pdf::fixture::fixture(false)).unwrap();
        for page in &pages {
            let back = decode(&encode(page)).unwrap();
            assert_eq!(back.view, page.view);
            assert_eq!(back.items.len(), page.items.len());
            for (a, b) in back.items.iter().zip(&page.items) {
                assert_eq!(
                    (&a.text, a.transform, a.width, a.height, a.has_eol, &a.font, a.units),
                    (&b.text, b.transform, b.width, b.height, b.has_eol, &b.font, b.units)
                );
            }
            assert_eq!(back.styles.len(), page.styles.len());
        }
    }

    #[test]
    fn prioritizing_pages_keeps_the_rest_of_the_order() {
        let shared: Arc<(Mutex<State>, Condvar)> = Default::default();
        shared.0.lock().unwrap().queue = [3, 4, 5, 6, 0, 1, 2].into();
        let index = TextIndex { _owner: Arc::new(Owner(shared.clone())), shared: shared.clone() };
        index.prioritize_pages(&[1, 0, 9]);
        assert_eq!(shared.0.lock().unwrap().queue, [1, 0, 3, 4, 5, 6, 2]);
        index.prioritize(5);
        assert_eq!(shared.0.lock().unwrap().queue, [5, 6, 0, 1, 2, 3, 4]);
    }

    #[test]
    fn a_file_seen_before_is_not_hashed_again() {
        let dir = std::env::temp_dir().join(format!("notolibra-pdf-digest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.pdf");
        std::fs::write(&file, crate::pdf::fixture::fixture(false)).unwrap();
        let bytes = PdfBytes::load(&file).unwrap();
        assert!(bytes.identity.is_some());
        let digest = file_digest(&bytes, &dir);
        assert_eq!(digest, hex(&sha256(&bytes)));
        let remembered: Vec<_> =
            std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "id")).collect();
        assert_eq!(remembered.len(), 1);
        // The remembered digest is used as is (here, a stand-in for it).
        std::fs::write(remembered[0].path(), "ab".repeat(32)).unwrap();
        assert_eq!(file_digest(&PdfBytes::load(&file).unwrap(), &dir), "ab".repeat(32));
        // A changed file has a new identity.
        std::thread::sleep(Duration::from_millis(5));
        std::fs::write(&file, b"%PDF-1.4 changed").unwrap();
        let changed = PdfBytes::load(&file).unwrap();
        assert_eq!(file_digest(&changed, &dir), hex(&sha256(&changed)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A cache file the app built (JavaScriptCore with its JIT) against
    /// Node's PDF.js: `NOTOLIBRA_PDF_INDEX=<.txt1> NOTOLIBRA_PDFJS_DUMP=<json>
    /// cargo test -p notolibra-native index_matches_a_node_dump -- --ignored`.
    #[test]
    #[ignore]
    fn index_matches_a_node_dump() {
        let (Ok(index), Ok(dump)) = (std::env::var("NOTOLIBRA_PDF_INDEX"), std::env::var("NOTOLIBRA_PDFJS_DUMP")) else { return };
        let expected: Vec<Vec<(String, [f64; 6], f64, bool)>> = serde_json::from_str(&std::fs::read_to_string(dump).unwrap()).unwrap();
        let (file, offsets) = read_cache(Path::new(&index), expected.len()).expect("a complete cache of as many pages");
        let mut items = 0;
        for (page, ((offset, len), want)) in offsets.into_iter().zip(&expected).enumerate() {
            let mut buffer = vec![0u8; len as usize];
            file.read_exact_at(&mut buffer, offset).unwrap();
            let text = decode(&buffer).unwrap();
            let got: Vec<(String, [f64; 6], f64, bool)> =
                text.items.iter().map(|i| (i.text.clone(), i.transform, i.width, i.has_eol)).collect();
            assert_eq!(&got, want, "page {}", page + 1);
            items += got.len();
        }
        eprintln!("{} pages, {items} items identical", expected.len());
    }

    #[test]
    fn builds_and_reads_back_the_cache() {
        let dir = std::env::temp_dir().join(format!("notolibra-pdf-index-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::vaults::set_support_dir(dir.clone());
        let bytes = Arc::new(PdfBytes::from_vec(crate::pdf::fixture::fixture(false)));
        for cached in [false, true] {
            let (tx, mut rx) = futures::channel::mpsc::unbounded();
            let index = TextIndex::start(bytes.clone(), 3, 1, tx);
            match futures::executor::block_on(futures::StreamExt::next(&mut rx)) {
                Some(IndexEvent::Complete { cached: from_disk, .. }) => assert_eq!(from_disk, cached),
                None => panic!("no index"),
            }
            let page = index.page(1).unwrap();
            assert_eq!(page.items[2].text, "A useful passage on page 2.");
        }
    }
}
