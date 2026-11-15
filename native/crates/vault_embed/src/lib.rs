//! The vault's embeddings (docs/vault-embeddings.md): every note cut into
//! passages ([`passages`]), each embedded on the device ([`embed`]), kept in
//! the vault ([`store`]) and in memory, and kept current as the vault index
//! changes. [`VaultEmbeddings::search`] finds the notes whose passages are
//! nearest a query in meaning.
//!
//! - **Incremental.** It follows the [`VaultIndex`]: a note whose text
//!   changed is cut again and only passages not embedded before are
//!   embedded (the store keys vectors by the text embedded). Notes removed
//!   are dropped; vectors no note uses are pruned after a full catch-up.
//! - **In the background.** One thread embeds, newest notes first, in
//!   batches of up to [`INDEX_BATCH`] tokens, resting as long as each batch
//!   took (half the GPU at most), so the app stays smooth while a vault is
//!   embedded the first time; a stop is heard between batches.
//! - **Queries never wait for indexing.** They have their own llama.cpp
//!   context on the same loaded model, and score the vectors in memory.
//! - **Scoring** (tuned on scripts/search's test sets; docs/vault-
//!   embeddings.md): a passage scores its cosine with the query less
//!   [`HUB_WEIGHT`] times its hubness ([`hubness`]), so passages near
//!   every query (a stub note titled "question") stop winning; a note
//!   scores its best passage less [`LENGTH_WEIGHT`] times the logarithm of
//!   its passage count, since a note of hundreds of passages has more
//!   chances at a close one.

pub mod passages;
pub mod store;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{Duration, Instant};

use embed::{Embedder, LoadedModel, Model};
use half::f16;
use store::{Hash, Store, StoredNote};
use vault_index::{Change, VaultIndex};

/// Tokens per indexing batch: small enough that the GPU is shared in
/// short turns.
pub const INDEX_BATCH: usize = 2048;

/// How much a passage's hubness is taken from its score.
pub const HUB_WEIGHT: f32 = 0.3;
/// How much a note's score falls with the logarithm of its passages.
pub const LENGTH_WEIGHT: f32 = 0.01;
/// Probe queries: up to this many of the vault's note titles.
pub const PROBES: usize = 1000;
/// A passage's hubness: its mean similarity to its nearest probes.
pub const HUB_NEIGHBOURS: usize = 10;

/// Hubness (CSLS, Conneau et al. 2018): how close a passage is to queries
/// in general, the mean cosine to its [`HUB_NEIGHBOURS`] nearest probe
/// queries.
pub fn hubness(vector: &[f32], probes: &[f32], dim: usize) -> f32 {
    let mut top = [f32::MIN; HUB_NEIGHBOURS];
    for probe in probes.chunks_exact(dim) {
        let s: f32 = probe.iter().zip(vector).map(|(a, b)| a * b).sum();
        if s > top[HUB_NEIGHBOURS - 1] {
            let at = top.iter().position(|&t| s > t).unwrap_or(HUB_NEIGHBOURS - 1);
            top.copy_within(at..HUB_NEIGHBOURS - 1, at + 1);
            top[at] = s;
        }
    }
    let kept: Vec<f32> = top.into_iter().filter(|&t| t > f32::MIN).collect();
    if kept.is_empty() { 0. } else { kept.iter().sum::<f32>() / kept.len() as f32 }
}

/// How [`VaultEmbeddings::start`] runs.
#[derive(Clone, Debug)]
pub struct Options {
    /// The store's file; `None`: the vault's (`store::store_path`).
    pub store: Option<PathBuf>,
    /// Run the model on Metal.
    pub gpu: bool,
    /// Rest between batches as long as each took (off for benchmarks).
    pub rest: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { store: None, gpu: true, rest: true }
    }
}

/// What [`VaultEmbeddings::search`] returns for a note.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub path: String,
    /// The best passage's byte range in the note.
    pub start: usize,
    pub end: usize,
    /// Its score: the passage's cosine with the query less its hubness,
    /// less the note's length term (see the module docs).
    pub score: f32,
}

/// Progress, for the UI and checks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// Notes with vectors in memory.
    pub notes: usize,
    pub passages: usize,
    /// Notes waiting to be embedded.
    pub pending: usize,
    /// Passages embedded since opening (not taken from the store).
    pub embedded: usize,
    /// The index's notes are all embedded.
    pub current: bool,
    pub error: Option<String>,
}

struct NoteVectors {
    revision: Hash,
    passages: Vec<(Hash, u32, u32)>,
    /// `passages.len() * dim` values, each passage a unit vector.
    vectors: Vec<f16>,
    /// Each passage's hubness, once the probes are known (else empty).
    hubs: Vec<f32>,
}

struct Shared {
    root: PathBuf,
    model: Model,
    dim: usize,
    notes: RwLock<HashMap<String, NoteVectors>>,
    queue: Mutex<Queue>,
    wake: Condvar,
    status: Mutex<Status>,
    query: Mutex<Option<Embedder>>,
    rest: bool,
    store_file: PathBuf,
    /// The probe queries' vectors, flat (see [`hubness`]).
    probes: RwLock<Vec<f32>>,
}

#[derive(Default)]
struct Queue {
    /// Notes to look at, most recent first.
    changed: VecDeque<String>,
    queued: HashSet<String>,
    removed: Vec<String>,
    reconcile: bool,
    stop: bool,
}

/// The embeddings of one vault with one model (see the module docs).
#[derive(Clone)]
pub struct VaultEmbeddings {
    shared: Arc<Shared>,
    listener: Arc<Mutex<Option<(VaultIndex, u64)>>>,
}

impl VaultEmbeddings {
    /// Opens the store for `index`'s vault, loads the model at `model_path`
    /// and starts following the index. Loading takes a moment (and the
    /// first time in a process, compiling Metal's shaders, several
    /// seconds): call it off the UI thread.
    pub fn start(index: &VaultIndex, model: Model, model_path: &Path, options: Options) -> Result<VaultEmbeddings, String> {
        let loaded = LoadedModel::load(model, model_path, options.gpu)?;
        let query = loaded.embedder(1024, 4)?;
        let indexer = loaded.embedder(INDEX_BATCH, 64)?;
        let dim = query.dim();
        let root = index.root().to_path_buf();
        let store_file = options.store.clone().unwrap_or_else(|| store::store_path(&root, model.id()));
        let store = Store::open(&store_file, model.id(), dim)?;
        let shared = Arc::new(Shared {
            root,
            model,
            dim,
            notes: RwLock::new(HashMap::new()),
            queue: Mutex::new(Queue { reconcile: true, ..Default::default() }),
            wake: Condvar::new(),
            status: Mutex::new(Status::default()),
            query: Mutex::new(Some(query)),
            rest: options.rest,
            store_file,
            probes: RwLock::new(Vec::new()),
        });
        let this = VaultEmbeddings { shared: shared.clone(), listener: Arc::new(Mutex::new(None)) };
        let weak = Arc::downgrade(&shared);
        let id = index.subscribe(Arc::new(move |change: &Change| {
            if let Some(shared) = weak.upgrade() {
                shared.heard(change);
            }
        }));
        *this.listener.lock().unwrap() = Some((index.clone(), id));
        let index = index.clone();
        std::thread::Builder::new()
            .name("vault-embed".into())
            .spawn(move || worker(shared, index, store, indexer))
            .map_err(|e| e.to_string())?;
        Ok(this)
    }

    pub fn model(&self) -> Model {
        self.shared.model
    }

    pub fn status(&self) -> Status {
        self.shared.status.lock().unwrap().clone()
    }

    /// Waits until every indexed note is embedded, or `timeout`.
    pub fn wait_current(&self, timeout: Duration) -> bool {
        let until = Instant::now() + timeout;
        while Instant::now() < until {
            if self.status().current {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    /// The `limit` notes whose passages are nearest `query`, best first,
    /// each with its best passage. Only notes below `scope` (a folder) when
    /// it isn't empty.
    pub fn search(&self, query: &str, scope: &str, limit: usize) -> Result<Vec<Hit>, String> {
        let vector = {
            let mut guard = self.shared.query.lock().unwrap();
            let embedder = guard.as_mut().ok_or("the embedding model is closed")?;
            embedder.embed(&[self.shared.model.query(query)])?.remove(0)
        };
        Ok(self.nearest(&vector, scope, limit))
    }

    /// The notes nearest a query vector (see [`VaultEmbeddings::search`]).
    pub fn nearest(&self, vector: &[f32], scope: &str, limit: usize) -> Vec<Hit> {
        let dim = self.shared.dim;
        let prefix = if scope.is_empty() { String::new() } else { format!("{}/", scope.trim_end_matches('/')) };
        let notes = self.shared.notes.read().unwrap();
        let entries: Vec<(&String, &NoteVectors)> = notes.iter().filter(|(p, _)| prefix.is_empty() || p.starts_with(&prefix)).collect();
        let score = |part: &[(&String, &NoteVectors)]| -> Vec<Hit> {
            let mut buffer = vec![0f32; dim];
            let mut out = Vec::with_capacity(part.len());
            for (path, note) in part {
                let mut best = (f32::MIN, 0usize);
                for (i, chunk) in note.vectors.chunks_exact(dim).enumerate() {
                    half::slice::HalfFloatSliceExt::convert_to_f32_slice(chunk, &mut buffer);
                    let s: f32 =
                        buffer.iter().zip(vector).map(|(a, b)| a * b).sum::<f32>() - HUB_WEIGHT * note.hubs.get(i).copied().unwrap_or(0.);
                    if s > best.0 {
                        best = (s, i);
                    }
                }
                if let Some(&(_, start, end)) = note.passages.get(best.1) {
                    let score = best.0 - LENGTH_WEIGHT * (note.passages.len() as f32).ln();
                    out.push(Hit { path: (*path).clone(), start: start as usize, end: end as usize, score });
                }
            }
            out
        };
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 6);
        let mut hits: Vec<Hit> = if entries.len() < 512 {
            score(&entries)
        } else {
            let chunk = entries.len().div_ceil(threads);
            std::thread::scope(|s| {
                let handles: Vec<_> = entries.chunks(chunk).map(|part| s.spawn(move || score(part))).collect();
                handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
            })
        };
        hits.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.path.cmp(&b.path)));
        hits.truncate(limit);
        hits
    }

    /// Stops the worker and closes the model.
    pub fn shutdown(&self) {
        if let Some((index, id)) = self.listener.lock().unwrap().take() {
            index.unsubscribe(id);
        }
        self.shared.queue.lock().unwrap().stop = true;
        self.shared.wake.notify_all();
        self.shared.query.lock().unwrap().take();
    }
}

impl Shared {
    fn heard(&self, change: &Change) {
        let mut queue = self.queue.lock().unwrap();
        if change.initial {
            queue.reconcile = true;
        }
        for path in &change.changed {
            if queue.queued.insert(path.clone()) {
                // Edited now: ahead of the backlog.
                queue.changed.push_front(path.clone());
            }
        }
        queue.removed.extend(change.removed.iter().cloned());
        drop(queue);
        self.wake.notify_all();
    }

    /// Updates the status's counts; whether every note is embedded.
    fn count(&self) -> bool {
        let queue = self.queue.lock().unwrap();
        let (pending, current) = (queue.changed.len(), queue.changed.is_empty() && queue.removed.is_empty());
        drop(queue);
        let notes = self.notes.read().unwrap();
        let mut status = self.status.lock().unwrap();
        status.notes = notes.len();
        status.passages = notes.values().map(|n| n.passages.len()).sum();
        status.pending = pending;
        status.current = current;
        current
    }

    fn fail(&self, error: String) {
        log::warn!("embeddings: {error}");
        self.status.lock().unwrap().error = Some(error);
    }
}

fn worker(shared: Arc<Shared>, index: VaultIndex, mut store: Store, mut embedder: Embedder) {
    // What the store already has, into memory.
    match load(&shared, &store) {
        Ok(n) => log::info!("embeddings: {n} notes from {}", shared.store_file.display()),
        Err(e) => shared.fail(format!("reading the store: {e}")),
    }
    index.wait_ready(Duration::from_secs(600));
    if let Err(e) = probe(&shared, &index, &mut store, &mut embedder) {
        shared.fail(e);
    }
    let mut pruned = false;
    loop {
        let (batch, removed, reconcile) = {
            let mut queue = shared.queue.lock().unwrap();
            while !queue.stop && !queue.reconcile && queue.changed.is_empty() && queue.removed.is_empty() {
                queue = shared.wake.wait(queue).unwrap();
            }
            if queue.stop {
                return;
            }
            let reconcile = std::mem::take(&mut queue.reconcile);
            let removed = std::mem::take(&mut queue.removed);
            let mut batch = Vec::new();
            while batch.len() < 16 {
                let Some(path) = queue.changed.pop_front() else { break };
                queue.queued.remove(&path);
                batch.push(path);
            }
            (batch, removed, reconcile)
        };
        if reconcile {
            reconcile_with(&shared, &index);
            shared.count();
            pruned = false;
            continue;
        }
        if !removed.is_empty() {
            let gone: Vec<&str> = removed.iter().map(String::as_str).collect();
            if let Err(e) = store.apply(&[], &[], &gone) {
                shared.fail(format!("writing the store: {e}"));
            }
            let mut notes = shared.notes.write().unwrap();
            for path in &removed {
                notes.remove(path);
            }
        }
        if !batch.is_empty()
            && let Err(e) = embed_notes(&shared, &index, &mut store, &mut embedder, &batch)
        {
            shared.fail(e);
        }
        let current = shared.count();
        if current && !pruned {
            let keep: HashSet<Hash> = shared.notes.read().unwrap().values().flat_map(|n| n.passages.iter().map(|p| p.0)).collect();
            match store.prune(&keep) {
                Ok(n) if n > 0 => log::info!("embeddings: pruned {n} unused vectors"),
                Ok(_) => {}
                Err(e) => shared.fail(format!("pruning the store: {e}")),
            }
            pruned = true;
        }
    }
}

/// Makes sure the probes are known (the store's, else up to [`PROBES`] of
/// the vault's note titles asked as queries, chosen by a hash of their
/// paths so another run picks the same), then gives every passage in
/// memory its hubness, on a few threads.
fn probe(shared: &Shared, index: &VaultIndex, store: &mut Store, embedder: &mut Embedder) -> Result<(), String> {
    let mut probes = store.probes().map_err(|e| format!("reading the store: {e}"))?;
    if probes.is_empty() {
        let mut titles: Vec<(Hash, String)> = index.records().iter().map(|r| (store::hash(&r.path), r.title.clone())).collect();
        titles.sort();
        titles.truncate(PROBES);
        if titles.is_empty() {
            return Ok(());
        }
        let texts: Vec<String> = titles.iter().map(|(_, t)| shared.model.query(t)).collect();
        probes = embedder.embed(&texts)?;
        store.set_probes(&probes).map_err(|e| format!("writing the store: {e}"))?;
    }
    let flat: Vec<f32> = probes.concat();
    let dim = shared.dim;
    {
        let mut notes = shared.notes.write().unwrap();
        let mut entries: Vec<&mut NoteVectors> = notes.values_mut().filter(|n| n.hubs.len() != n.passages.len()).collect();
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 6);
        let chunk = entries.len().div_ceil(threads).max(1);
        std::thread::scope(|s| {
            for part in entries.chunks_mut(chunk) {
                let flat = &flat;
                s.spawn(move || {
                    let mut buffer = vec![0f32; dim];
                    for note in part {
                        note.hubs = note
                            .vectors
                            .chunks_exact(dim)
                            .map(|v| {
                                half::slice::HalfFloatSliceExt::convert_to_f32_slice(v, &mut buffer);
                                hubness(&buffer, flat, dim)
                            })
                            .collect();
                    }
                });
            }
        });
    }
    *shared.probes.write().unwrap() = flat;
    Ok(())
}

/// Reads the store's notes and vectors into memory.
fn load(shared: &Shared, store: &Store) -> rusqlite::Result<usize> {
    let stored = store.notes()?;
    let vectors = store.vectors(stored.values().flat_map(|n| n.passages.iter().map(|p| p.0)))?;
    let mut notes = shared.notes.write().unwrap();
    for (path, note) in stored {
        if note.passages.iter().all(|p| vectors.contains_key(&p.0)) {
            let flat = note.passages.iter().flat_map(|p| vectors[&p.0].iter().map(|x| f16::from_f32(*x))).collect();
            notes.insert(path, NoteVectors { revision: note.revision, passages: note.passages, vectors: flat, hubs: Vec::new() });
        }
    }
    Ok(notes.len())
}

/// Queues every note the store lacks or has at another revision (newest
/// first), and drops notes the index no longer has.
fn reconcile_with(shared: &Shared, index: &VaultIndex) {
    let records = index.records();
    let mut wanted: Vec<(i64, String)> = Vec::new();
    let present: HashSet<&str> = records.iter().map(|r| r.path.as_str()).collect();
    {
        let notes = shared.notes.read().unwrap();
        for record in &records {
            // Stale when the store lacks it or its text changed since.
            let known = notes.get(&record.path);
            let stale = known.is_none_or(|n| n.revision != stamp_revision(record));
            if stale {
                wanted.push((record.stamp.modified, record.path.clone()));
            }
        }
    }
    wanted.sort_by(|a, b| b.0.cmp(&a.0));
    let gone: Vec<String> = shared.notes.read().unwrap().keys().filter(|p| !present.contains(p.as_str())).cloned().collect();
    let mut queue = shared.queue.lock().unwrap();
    for (_, path) in wanted {
        if queue.queued.insert(path.clone()) {
            queue.changed.push_back(path);
        }
    }
    queue.removed.extend(gone);
}

/// A note's revision as the store keeps it: the index's (a SHA-256 prefix
/// of the note's text), so reconciling reads no files.
fn stamp_revision(record: &vault_index::record::NoteRecord) -> Hash {
    let mut out = [0u8; 16];
    out[..8].copy_from_slice(&record.revision.to_le_bytes());
    out
}

/// Reads, cuts and embeds `paths`, and writes them to the store and memory.
fn embed_notes(shared: &Shared, index: &VaultIndex, store: &mut Store, embedder: &mut Embedder, paths: &[String]) -> Result<(), String> {
    struct Prepared {
        path: String,
        revision: Hash,
        passages: Vec<(Hash, u32, u32)>,
        texts: Vec<String>,
    }
    let mut prepared = Vec::new();
    for path in paths {
        let Some(record) = index.note(path) else { continue };
        let Ok(text) = std::fs::read_to_string(shared.root.join(path)) else { continue };
        let title = record.title.clone();
        let cut = passages::passages(&text);
        let texts: Vec<String> = cut.iter().map(|p| shared.model.document(&title, &p.text)).collect();
        let passages = cut.iter().zip(&texts).map(|(p, t)| (store::hash(t), p.start as u32, p.end as u32)).collect();
        prepared.push(Prepared { path: path.clone(), revision: stamp_revision(&record), passages, texts });
    }
    // Vectors already known: in memory, else in the store.
    let mut known: HashMap<Hash, Vec<f32>> = HashMap::new();
    {
        let notes = shared.notes.read().unwrap();
        let wanted: HashSet<Hash> = prepared.iter().flat_map(|p| p.passages.iter().map(|x| x.0)).collect();
        for note in notes.values() {
            for (i, (hash, _, _)) in note.passages.iter().enumerate() {
                if wanted.contains(hash) && !known.contains_key(hash) {
                    known.insert(*hash, note.vectors[i * shared.dim..(i + 1) * shared.dim].iter().map(|x| x.to_f32()).collect());
                }
            }
        }
    }
    let missing: Vec<Hash> = prepared.iter().flat_map(|p| p.passages.iter().map(|x| x.0)).filter(|h| !known.contains_key(h)).collect();
    known.extend(store.vectors(missing).map_err(|e| format!("reading the store: {e}"))?);
    // Embed the rest.
    let mut todo: Vec<(Hash, &String)> = Vec::new();
    let mut seen = HashSet::new();
    for p in &prepared {
        for ((hash, _, _), text) in p.passages.iter().zip(&p.texts) {
            if !known.contains_key(hash) && seen.insert(*hash) {
                todo.push((*hash, text));
            }
        }
    }
    // In groups of at most INDEX_BATCH tokens, resting after each (the GPU
    // is shared) and stopping if asked: one long note may hold thousands of
    // passages.
    let mut fresh: Vec<(Hash, Vec<f32>)> = Vec::new();
    let tokens: Vec<Vec<i32>> = todo.iter().map(|(_, t)| embedder.tokens(t)).collect();
    let mut start = 0;
    while start < todo.len() {
        if shared.queue.lock().unwrap().stop {
            return Ok(());
        }
        let (mut end, mut total) = (start, 0);
        while end < todo.len() && (end == start || total + tokens[end].len() <= INDEX_BATCH) {
            total += tokens[end].len();
            end += 1;
        }
        let started = Instant::now();
        let vectors = embedder.embed_tokens(&tokens[start..end])?;
        fresh.extend(todo[start..end].iter().map(|(h, _)| *h).zip(vectors));
        shared.status.lock().unwrap().embedded += end - start;
        if shared.rest {
            std::thread::sleep(started.elapsed().min(Duration::from_secs(2)));
        }
        start = end;
    }
    for (hash, vector) in &fresh {
        known.insert(*hash, vector.clone());
    }
    let stored: Vec<(String, StoredNote)> =
        prepared.iter().map(|p| (p.path.clone(), StoredNote { revision: p.revision, passages: p.passages.clone() })).collect();
    let rows: Vec<(&str, &StoredNote)> = stored.iter().map(|(p, n)| (p.as_str(), n)).collect();
    let new: Vec<(Hash, &[f32])> = fresh.iter().map(|(h, v)| (*h, v.as_slice())).collect();
    store.apply(&rows, &new, &[]).map_err(|e| format!("writing the store: {e}"))?;
    let probes = shared.probes.read().unwrap();
    let made: Vec<(String, NoteVectors)> = prepared
        .into_iter()
        .map(|p| {
            let hubs = if probes.is_empty() {
                Vec::new()
            } else {
                p.passages.iter().map(|(h, _, _)| hubness(&known[h], &probes, shared.dim)).collect()
            };
            let vectors = p.passages.iter().flat_map(|(h, _, _)| known[h].iter().map(|x| f16::from_f32(*x))).collect();
            (p.path, NoteVectors { revision: p.revision, passages: p.passages, vectors, hubs })
        })
        .collect();
    drop(probes);
    shared.notes.write().unwrap().extend(made);
    Ok(())
}
