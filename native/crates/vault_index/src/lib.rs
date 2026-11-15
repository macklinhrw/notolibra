//! One index per open vault, without gpui: the native counterpart of the
//! Electron app's knowledge worker (`electron/knowledge.ts`,
//! `knowledge-worker.ts`, `vault-files.ts`, `knowledge-cache.ts`). See
//! `docs/vault-index.md`.
//!
//! | Module | What |
//! | --- | --- |
//! | [`catalog`] | every visible file and folder with its stat stamp (`scanVault`'s walk) |
//! | [`record`] | one note read and analysed once: aliases, tags, references, prose, search and block pages, reminders, frontmatter, rename targets |
//! | [`links`] | following a link over the catalog (`resolveLink`), the page a missing wiki link creates |
//! | [`relink`] | which links a catalog change can re-resolve (link keys and the notes holding them) |
//! | [`blocks`] | the block index (`BlockIndex`) |
//! | [`watch`] | the file watcher and its settling |
//! | [`cache`] | the SQLite cache (`KnowledgeCache`) |
//! | [`codec`] | the cache's encoding |
//!
//! [`VaultIndex`] owns them: a worker thread applies changes in order
//! (`KnowledgeIndex`'s queue) and tells subscribers what changed; queries
//! run on any thread against the current state, reading no files.

pub mod blocks;
pub mod cache;
pub mod catalog;
pub mod codec;
pub mod links;
pub mod record;
pub mod relink;
pub mod watch;

use catalog::{Catalog, FileEntry, is_markdown, parent_of, title_of};
use links::{Destination, LinkError};
use note_model::activity::{ActivityIndex, ActivityQuery, ActivityResults};
use note_model::mentions::{MentionGroup, MentionIndex, NoteDates, SourceNote};
use note_model::rename::PageResolver;
use note_model::search::{SearchIndex, SearchOptions, SearchResults};
use note_model::unlinked::{ProseNote, unlinked_mentions};
use record::{Analysis, NoteRecord};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock, Weak};
use std::time::{Duration, Instant};

/// What one round of changes did, for subscribers.
#[derive(Clone, Debug, Default)]
pub struct Change {
    /// Counts rounds that changed something.
    pub generation: u64,
    /// The first scan finished: every note is indexed.
    pub initial: bool,
    /// Files or folders were added or removed.
    pub structure: bool,
    /// Some file or folder changed, its stamp included (time sorts).
    pub files: bool,
    /// Every file and folder added, changed or removed (vault-relative).
    pub entries: Vec<String>,
    /// Link resolution may have changed (structure or aliases).
    pub resolver: bool,
    /// Notes added or changed, as analysed.
    pub changed: Vec<String>,
    /// Notes gone (deleted, moved away, no longer notes).
    pub removed: Vec<String>,
    /// Destinations whose incoming mentions changed.
    pub touched: HashSet<String>,
    /// `.second-brain/settings.md` changed.
    pub settings: bool,
    /// How many notes the index holds now.
    pub notes: usize,
}

impl Change {
    pub fn is_empty(&self) -> bool {
        !self.initial
            && !self.structure
            && !self.files
            && !self.resolver
            && self.changed.is_empty()
            && self.removed.is_empty()
            && !self.settings
            && self.entries.is_empty()
    }
}

/// Hears each round's changes, on the index's thread, without its locks.
pub type Listener = Arc<dyn Fn(&Change) + Send + Sync>;

/// How the index runs.
#[derive(Clone, Debug)]
pub struct Options {
    /// The app's support folder: the cache goes in its `knowledge` folder,
    /// and an old `activity/<hash>.json` there is migrated. `None`: no cache.
    pub support: Option<PathBuf>,
    /// Follow the disk with a file watcher.
    pub watch: bool,
    /// Threads reading and analysing notes (0: the machine's, at most 8).
    pub threads: usize,
}

impl Default for Options {
    fn default() -> Self {
        Options { support: None, watch: true, threads: 0 }
    }
}

/// Counts, for logs and checks.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub notes: usize,
    pub files: usize,
    /// Notes read from disk and analysed, since the index opened.
    pub reads: u64,
    /// Notes taken from the cache.
    pub cached: u64,
    /// Watcher batches handled.
    pub batches: u64,
    /// The first scan: total, and the parts (cache read and decode, walk,
    /// reading and analysing, building the indexes, writing the cache).
    pub first_scan_ms: f64,
    pub scan_parts_ms: [f64; 5],
    /// Notes resolved again by the last incremental change.
    pub relinked: usize,
    /// Whether the watcher runs.
    pub watching: bool,
}

#[derive(Default)]
struct State {
    catalog: Arc<Catalog>,
    notes: HashMap<String, Arc<NoteRecord>>,
    search: SearchIndex,
    mentions: MentionIndex,
    /// Which notes link under which keys (`relink`), so a catalog change
    /// resolves only the links it can affect.
    link_keys: relink::LinkKeys,
    activity: Mutex<ActivityIndex>,
    resolver: Arc<PageResolver>,
    /// Counts changes to link resolution.
    resolver_generation: u64,
    /// Counts catalog structure changes.
    structure_generation: u64,
    generation: u64,
    ready: bool,
    /// Notes the app moved: their history moves when they're read.
    renames: Vec<(String, String)>,
}

/// Lazily built views, keyed by the generation they were built at.
#[derive(Default)]
struct Views {
    blocks: Option<(u64, Arc<blocks::Snapshot>)>,
    rename_resolver: Option<(u64, Arc<PageResolver>)>,
    pdf_resolver: Option<(u64, Arc<PageResolver>)>,
    epub_resolver: Option<(u64, Arc<PageResolver>)>,
    note_paths: Option<(u64, Arc<Vec<String>>)>,
    page_options: Option<(u64, Arc<PageOptions>, Arc<note_model::completion::CompletionRanking>)>,
}

/// The vault's page options, and which name only one note has.
struct PageOptions {
    options: Vec<note_model::tags::TagOption>,
    unique: Vec<bool>,
}

enum Command {
    Scan,
    Paths(BTreeSet<String>),
    Saved { path: String, text: String },
    Moved(Vec<(String, String)>),
    Settings,
    Flush(std::sync::mpsc::Sender<()>),
}

struct Inner {
    root: PathBuf,
    options: Options,
    state: RwLock<State>,
    views: Mutex<Views>,
    queue: Mutex<VecDeque<Command>>,
    wake: Condvar,
    ready: (Mutex<bool>, Condvar),
    listeners: Mutex<Vec<(u64, Listener)>>,
    next_listener: AtomicU64,
    closed: AtomicBool,
    stats: Mutex<Stats>,
    reads: AtomicU64,
    cache: Mutex<Option<cache::Cache>>,
    watcher: Mutex<Option<watch::Watcher>>,
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
}

/// Closes the index when the last handle goes.
struct Guard(Arc<Inner>);

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.close();
        self.0.watcher.lock().unwrap().take();
    }
}

/// One vault's index (cheap to clone; the last clone dropping stops it).
#[derive(Clone)]
pub struct VaultIndex {
    inner: Arc<Inner>,
    _guard: Arc<Guard>,
}

static SHARED: Mutex<Vec<(PathBuf, Weak<Guard>)>> = Mutex::new(Vec::new());

/// Whether indexes may start working (see [`hold`]).
static GATE: (Mutex<bool>, Condvar) = (Mutex::new(true), Condvar::new());

/// Holds every index's work until [`release`]: an index opened meanwhile
/// waits before its first scan. The app holds it while the browser engine
/// starts: Chromium installs its allocator in the running process, and
/// threads allocating while it does crash it ("No zone found").
pub fn hold() {
    *GATE.0.lock().unwrap() = false;
}

/// Lets held indexes start.
pub fn release() {
    *GATE.0.lock().unwrap() = true;
    GATE.1.notify_all();
}

/// `root`'s canonical path (remembered, so asking again costs no `realpath`).
pub fn canonical(root: &Path) -> PathBuf {
    static KNOWN: Mutex<Vec<(PathBuf, PathBuf)>> = Mutex::new(Vec::new());
    let mut known = KNOWN.lock().unwrap();
    if let Some((_, canonical)) = known.iter().find(|(given, _)| given == root) {
        return canonical.clone();
    }
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_owned());
    if known.len() > 64 {
        known.clear();
    }
    known.push((root.to_owned(), canonical.clone()));
    canonical
}

impl VaultIndex {
    /// The index of `root` (an absolute, canonical folder), shared with
    /// every other holder of it; started on first use.
    /// Spellings of one folder (`/tmp/v` and `/private/tmp/v`) share it.
    pub fn shared(root: &Path, options: Options) -> VaultIndex {
        let key = canonical(root);
        let mut shared = SHARED.lock().unwrap();
        shared.retain(|(_, guard)| guard.strong_count() > 0);
        if let Some(guard) = shared.iter().find(|(path, _)| *path == key).and_then(|(_, guard)| guard.upgrade()) {
            return VaultIndex { inner: guard.0.clone(), _guard: guard };
        }
        let index = VaultIndex::open(root, options);
        shared.push((key, Arc::downgrade(&index._guard)));
        index
    }

    /// A new index of `root`, not shared.
    pub fn open(root: &Path, options: Options) -> VaultIndex {
        log::info!("vault index: opening {} (cache in {:?}, watching: {})", root.display(), options.support, options.watch);
        let inner = Arc::new(Inner {
            root: root.to_owned(),
            options,
            state: RwLock::new(State::default()),
            views: Mutex::new(Views::default()),
            queue: Mutex::new(VecDeque::from([Command::Scan])),
            wake: Condvar::new(),
            ready: (Mutex::new(false), Condvar::new()),
            listeners: Mutex::new(Vec::new()),
            next_listener: AtomicU64::new(1),
            closed: AtomicBool::new(false),
            stats: Mutex::new(Stats::default()),
            reads: AtomicU64::new(0),
            cache: Mutex::new(None),
            watcher: Mutex::new(None),
            worker: Mutex::new(None),
        });
        let worker = inner.clone();
        let handle = std::thread::Builder::new().name("vault-index".into()).spawn(move || worker.run()).expect("index thread");
        *inner.worker.lock().unwrap() = Some(handle);
        VaultIndex { _guard: Arc::new(Guard(inner.clone())), inner }
    }

    pub fn root(&self) -> &Path {
        &self.inner.root
    }

    /// Stops the index now and waits for its thread (which closes the
    /// cache); queued changes are dropped. Dropping the last handle stops
    /// it too, without waiting.
    pub fn shutdown(&self) {
        self.inner.close();
        self.inner.watcher.lock().unwrap().take();
        let handle = self.inner.worker.lock().unwrap().take();
        if let Some(handle) = handle
            && handle.thread().id() != std::thread::current().id()
        {
            let _ = handle.join();
        }
    }

    // ----- Changes ---------------------------------------------------------------

    /// Adds a listener; it hears every round from now on. Returns its id.
    pub fn subscribe(&self, listener: Listener) -> u64 {
        let id = self.inner.next_listener.fetch_add(1, Ordering::Relaxed);
        self.inner.listeners.lock().unwrap().push((id, listener));
        id
    }

    pub fn unsubscribe(&self, id: u64) {
        self.inner.listeners.lock().unwrap().retain(|(other, _)| *other != id);
    }

    /// The app saved `text` to `path` (vault-relative): the index takes it
    /// now, and the watcher's echo of the write costs one stat.
    pub fn note_saved(&self, path: &str, text: &str) {
        self.inner.push(Command::Saved { path: path.to_owned(), text: text.to_owned() });
    }

    /// The app wrote, created or removed these paths: look now, without
    /// waiting for the watcher.
    pub fn touched(&self, paths: impl IntoIterator<Item = String>) {
        let paths: BTreeSet<String> = paths.into_iter().collect();
        if !paths.is_empty() {
            self.inner.push(Command::Paths(paths));
        }
    }

    /// The app moved files or folders (old path, new path): moved notes keep
    /// their reference history (`renameActivity`).
    pub fn moved(&self, moves: &[(String, String)]) {
        if !moves.is_empty() {
            self.inner.push(Command::Moved(moves.to_vec()));
        }
    }

    /// Compares the whole vault with the disk again (stats only; changed
    /// notes are read).
    pub fn rescan(&self) {
        self.inner.push(Command::Scan);
    }

    /// Waits until every change asked for so far is applied.
    pub fn flush(&self) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.inner.push(Command::Flush(tx));
        let _ = rx.recv();
    }

    /// Whether the first scan finished.
    pub fn ready(&self) -> bool {
        *self.inner.ready.0.lock().unwrap()
    }

    /// Waits up to `timeout` for the first scan; whether it finished.
    pub fn wait_ready(&self, timeout: Duration) -> bool {
        let (lock, wake) = &self.inner.ready;
        let ready = lock.lock().unwrap();
        *wake.wait_timeout_while(ready, timeout, |ready| !*ready).unwrap().0
    }

    pub fn generation(&self) -> u64 {
        self.inner.state.read().unwrap().generation
    }

    /// How long the first scan took (0 before it finished), without
    /// waiting on the index.
    pub fn first_scan_ms(&self) -> f64 {
        self.inner.stats.lock().unwrap().first_scan_ms
    }

    pub fn stats(&self) -> Stats {
        let mut stats = self.inner.stats.lock().unwrap().clone();
        let state = self.inner.state.read().unwrap();
        stats.notes = state.notes.len();
        stats.files = state.catalog.len();
        stats.reads = self.inner.reads.load(Ordering::Relaxed);
        stats.watching = self.inner.watcher.lock().unwrap().is_some();
        stats
    }

    // ----- Queries ---------------------------------------------------------------

    /// The file catalog as it is now.
    pub fn catalog(&self) -> Arc<Catalog> {
        self.inner.state.read().unwrap().catalog.clone()
    }

    /// [`Self::catalog`] without waiting: `None` while a change is being
    /// applied (for the UI thread, which must never wait on the index).
    pub fn catalog_now(&self) -> Option<Arc<Catalog>> {
        self.inner.state.try_read().ok().map(|state| state.catalog.clone())
    }

    /// The last block snapshot built (possibly behind the latest change),
    /// without waiting or building.
    pub fn blocks_built(&self) -> Option<Arc<blocks::Snapshot>> {
        self.inner.views.lock().unwrap().blocks.as_ref().map(|(_, snapshot)| snapshot.clone())
    }

    pub fn note(&self, path: &str) -> Option<Arc<NoteRecord>> {
        self.inner.state.read().unwrap().notes.get(path).cloned()
    }

    /// Every note's record.
    pub fn records(&self) -> Vec<Arc<NoteRecord>> {
        self.inner.state.read().unwrap().notes.values().cloned().collect()
    }

    /// Notes' paths, sorted (completion, embeds, the Calendar).
    pub fn note_paths(&self) -> Arc<Vec<String>> {
        let state = self.inner.state.read().unwrap();
        let mut views = self.inner.views.lock().unwrap();
        if let Some((at, paths)) = &views.note_paths
            && *at == state.structure_generation
        {
            return paths.clone();
        }
        let mut paths: Vec<String> = state.notes.keys().cloned().collect();
        paths.sort();
        let paths = Arc::new(paths);
        views.note_paths = Some((state.structure_generation, paths.clone()));
        paths
    }

    /// The page resolver over the notes (`pageResolver(snapshot)`), and its
    /// generation.
    pub fn resolver(&self) -> (Arc<PageResolver>, u64) {
        let state = self.inner.state.read().unwrap();
        (state.resolver.clone(), state.resolver_generation)
    }

    /// The resolver renames and moves use: the notes and every other file
    /// as pages (`moveFile`'s and `FileOperations`' catalog).
    pub fn rename_resolver(&self) -> Arc<PageResolver> {
        let state = self.inner.state.read().unwrap();
        let mut views = self.inner.views.lock().unwrap();
        let key = state.resolver_generation;
        if let Some((at, resolver)) = &views.rename_resolver
            && *at == key
        {
            return resolver.clone();
        }
        let (files, folders) = state.catalog.link_paths();
        let mut pages: Vec<(String, Vec<String>)> = state.notes.values().map(|n| (n.path.clone(), n.aliases.clone())).collect();
        pages.extend(state.catalog.files().filter(|e| !is_markdown(&e.path)).map(|e| (e.path.clone(), Vec::new())));
        let resolver = Arc::new(PageResolver::new(&self.inner.root.to_string_lossy(), &pages, &folders, &files));
        views.rename_resolver = Some((key, resolver.clone()));
        resolver
    }

    /// The resolver over PDFs as pages (`pdfAnnotations`' catalog).
    pub fn pdf_resolver(&self) -> Arc<PageResolver> {
        self.document_resolver("pdf")
    }

    /// The resolver over books as pages (the reader's `bookNotesSelector`).
    pub fn epub_resolver(&self) -> Arc<PageResolver> {
        self.document_resolver("epub")
    }

    fn document_resolver(&self, ext: &str) -> Arc<PageResolver> {
        let state = self.inner.state.read().unwrap();
        let mut views = self.inner.views.lock().unwrap();
        let key = state.structure_generation;
        let slot = if ext == "pdf" { &mut views.pdf_resolver } else { &mut views.epub_resolver };
        if let Some((at, resolver)) = slot
            && *at == key
        {
            return resolver.clone();
        }
        let pages: Vec<(String, Vec<String>)> = state.catalog.with_extension(ext).map(|e| (e.path.clone(), Vec::new())).collect();
        let (files, folders) = if ext == "pdf" { state.catalog.link_paths() } else { (Vec::new(), Vec::new()) };
        let resolver = Arc::new(PageResolver::new(&self.inner.root.to_string_lossy(), &pages, &folders, &files));
        *slot = Some((key, resolver.clone()));
        resolver
    }

    /// Follows a link written in `from` (`vault.link`): a generated block
    /// id goes to the one block carrying it; everything else is
    /// [`links::resolve_link`]. Before the first scan finishes, waits for
    /// it up to two seconds, then resolves against a fresh walk of the
    /// vault (no aliases yet), so a click never misses an existing note.
    pub fn link(&self, from: &str, raw: &str) -> Result<Destination, LinkError> {
        if !self.wait_ready(Duration::from_secs(2)) {
            let catalog = Catalog::new(catalog::walk(&self.inner.root, ""));
            let (files, folders) = catalog.link_paths();
            let pages: Vec<(String, Vec<String>)> = catalog.notes().map(|e| (e.path.clone(), Vec::new())).collect();
            let resolver = PageResolver::new(&self.inner.root.to_string_lossy(), &pages, &folders, &files);
            return links::resolve_link(&self.inner.root, &catalog, &resolver, from, raw);
        }
        let block = raw
            .strip_prefix("brain-note:")
            .and_then(note_model::rename::decode_uri_component)
            .unwrap_or_else(|| raw.to_owned())
            .split_once("#^")
            .map(|(_, id)| id.to_owned())
            .filter(|id| note_model::blocks::generated_block_id(id));
        if let Some(id) = block {
            let snapshot = self.blocks();
            let paths: Vec<&str> = snapshot
                .pages
                .iter()
                .flat_map(|p| {
                    p.blocks.iter().filter(|b| b.id.as_deref() == Some(id.as_str()) || b.aliases.contains(&id)).map(|_| p.path.as_str())
                })
                .collect();
            return match paths.as_slice() {
                [one] => Ok(Destination::Note { path: (*one).to_owned(), fragment: format!("^{id}") }),
                [] => Err(LinkError {
                    code: "NOT_FOUND",
                    message: "Source block not found. It may have been deleted or its ID removed.".into(),
                }),
                _ => Err(LinkError {
                    code: "AMBIGUOUS",
                    message: "This block ID occurs more than once. Repair the duplicate before following it.".into(),
                }),
            };
        }
        let state = self.inner.state.read().unwrap();
        links::resolve_link(&self.inner.root, &state.catalog, &state.resolver, from, raw)
    }

    /// `target`'s incoming mentions (`MentionIndex.get`), with the sources'
    /// dates.
    pub fn linked(&self, target: &str) -> (Arc<Vec<MentionGroup>>, HashMap<String, NoteDates>) {
        let state = self.inner.state.read().unwrap();
        let groups = state.mentions.get(target).unwrap_or_default();
        let dates = groups
            .iter()
            .filter_map(|group| {
                state
                    .notes
                    .get(&group.path)
                    .map(|n| (group.path.clone(), NoteDates { modified: Some(n.modified_ms()), created: Some(n.created_ms()) }))
            })
            .collect();
        (groups, dates)
    }

    /// The names unlinked mentions look for: the title and aliases.
    pub fn names(&self, target: &str) -> Vec<String> {
        let state = self.inner.state.read().unwrap();
        let mut names = vec![title_of(target)];
        if let Some(note) = state.notes.get(target) {
            names.extend(note.aliases.iter().cloned());
        }
        names
    }

    /// `SearchIndex.unlinked(target, names, exclude)`: only prose blocks
    /// whose trigrams hold a name's are matched ([`record::Bloom`]).
    pub fn unlinked(&self, target: &str, names: &[String], exclude: &[String]) -> Vec<MentionGroup> {
        let state = self.inner.state.read().unwrap();
        let blooms: Vec<Option<record::Bloom>> = names.iter().map(|n| record::Bloom::of_name(n)).collect();
        let unfiltered = blooms.iter().any(Option::is_none);
        let mut candidates: Vec<(&NoteRecord, Vec<note_model::unlinked::ProseBlock>)> = Vec::new();
        for note in state.notes.values() {
            if note.path == target || exclude.contains(&note.path) {
                continue;
            }
            if unfiltered {
                candidates.push((note, note.prose.to_vec()));
                continue;
            }
            let blocks: Vec<note_model::unlinked::ProseBlock> = note
                .prose
                .iter()
                .zip(&note.prose_grams)
                .filter(|(_, grams)| blooms.iter().flatten().any(|name| grams.contains(name)))
                .map(|(block, _)| block.clone())
                .collect();
            if !blocks.is_empty() {
                candidates.push((note, blocks));
            }
        }
        unlinked_mentions(candidates.iter().map(|(n, blocks)| ProseNote { path: &n.path, title: &n.title, blocks }), target, names, exclude)
    }

    /// `SearchIndex.search(query, options)`.
    pub fn search(&self, query: &str, options: &SearchOptions) -> SearchResults {
        self.inner.state.read().unwrap().search.search(query, options)
    }

    /// Whether a note's title or alias is `name` (the create-page row).
    pub fn has_page(&self, name: &str) -> bool {
        self.inner.state.read().unwrap().search.has_name(name)
    }

    /// `ActivityIndex.query(options)`.
    pub fn activity(&self, query: &ActivityQuery) -> ActivityResults {
        let state = self.inner.state.read().unwrap();
        let mut activity = state.activity.lock().unwrap();
        activity.query_resolved(query, Some(&state.resolver))
    }

    /// The vault graph's catalog: each note's aliases, tags and reference
    /// targets as indexed.
    pub fn graph_catalog(&self) -> note_model::graph::GraphCatalog {
        let state = self.inner.state.read().unwrap();
        let (files, folders) = state.catalog.link_paths();
        let notes = state
            .notes
            .values()
            .map(|n| {
                note_model::graph::GraphNote::new(
                    &n.path,
                    &n.title,
                    n.aliases.clone(),
                    n.tags.clone(),
                    n.references.iter().map(|r| r.target.clone()),
                )
            })
            .collect();
        note_model::graph::GraphCatalog { root: self.inner.root.to_string_lossy().into_owned(), notes, folders, files }.normalize()
    }

    /// Every note's blocks, in search order (`BlockIndex`).
    pub fn blocks(&self) -> Arc<blocks::Snapshot> {
        let state = self.inner.state.read().unwrap();
        let mut views = self.inner.views.lock().unwrap();
        if let Some((at, snapshot)) = &views.blocks
            && *at == state.generation
        {
            return snapshot.clone();
        }
        let snapshot = Arc::new(blocks::Snapshot::new(state.notes.values().map(|n| n.blocks.clone()).collect()));
        views.blocks = Some((state.generation, snapshot.clone()));
        snapshot
    }

    /// `pageOptions(vault, from)` (`src/notes/page-options.ts`): every note
    /// as a page tag, tags naming no note by name, with use counts; targets
    /// are the shortest reference that resolves from `from`
    /// (`tagOptionsForSource`). Also the completion ranking: `from` open,
    /// and each note's creation time.
    pub fn page_options(&self, from: Option<&str>) -> (Vec<note_model::tags::TagOption>, note_model::completion::CompletionRanking) {
        use note_model::rename::page_link;
        let (base, ranking, resolver) = self.base_page_options();
        let mut ranking = (*ranking).clone();
        ranking.open.extend(from.map(str::to_owned));
        let stem = |path: &str| -> String { if is_markdown(path) { path[..path.len() - 3].to_owned() } else { path.to_owned() } };
        let tags = base
            .options
            .iter()
            .zip(&base.unique)
            .map(|(option, unique)| {
                let mut option = option.clone();
                // A name no other note shares resolves to its note from
                // anywhere, as its catalog target already says; only shared
                // names depend on where the link is written.
                if let (Some(from), Some(path), false) = (from, option.path.as_deref(), *unique) {
                    let short = resolver.resolve(from, &page_link(&option.name)).as_deref() == Some(path);
                    option.target = Some(if short { option.name.clone() } else { format!("/{}", stem(path)) });
                }
                option
            })
            .collect();
        (tags, ranking)
    }

    /// `pageOptions(vault)` without a source, built once per round of changes.
    fn base_page_options(&self) -> (Arc<PageOptions>, Arc<note_model::completion::CompletionRanking>, Arc<PageResolver>) {
        use note_model::rename::page_link;
        use note_model::tags::TagOption;
        let state = self.inner.state.read().unwrap();
        let mut views = self.inner.views.lock().unwrap();
        if let Some((at, options, ranking)) = &views.page_options
            && *at == state.generation
        {
            return (options.clone(), ranking.clone(), state.resolver.clone());
        }
        let resolver = &state.resolver;
        let mut notes: Vec<&Arc<NoteRecord>> = state.notes.values().collect();
        notes.sort_by(|a, b| a.path.cmp(&b.path));
        let mut titles: HashMap<String, usize> = HashMap::new();
        for note in &notes {
            *titles.entry(note.title.to_lowercase()).or_default() += 1;
        }
        let stem = |path: &str| -> String { if is_markdown(path) { path[..path.len() - 3].to_owned() } else { path.to_owned() } };
        let mut order: Vec<String> = Vec::new();
        let mut options: HashMap<String, TagOption> = HashMap::new();
        for note in &notes {
            let target = if titles[&note.title.to_lowercase()] == 1 { note.title.clone() } else { format!("/{}", stem(&note.path)) };
            order.push(note.path.clone());
            options.insert(
                note.path.clone(),
                TagOption {
                    name: note.title.clone(),
                    path: Some(note.path.clone()),
                    aliases: note.aliases.clone(),
                    target: Some(target),
                    count: 0,
                    persisted: true,
                },
            );
        }
        for note in &notes {
            let mut used = HashSet::new();
            for name in &note.tags {
                let key = resolver.resolve(&note.path, &page_link(name)).unwrap_or_else(|| format!("missing:{}", name.to_lowercase()));
                if !used.insert(key.clone()) {
                    continue;
                }
                match options.get_mut(&key) {
                    Some(option) => {
                        option.count += 1;
                        if option.path.is_some() && !option.aliases.contains(name) {
                            option.aliases.push(name.clone());
                        }
                    }
                    None => {
                        order.push(key.clone());
                        options.insert(
                            key,
                            TagOption { name: name.clone(), target: Some(name.clone()), count: 1, persisted: true, ..Default::default() },
                        );
                    }
                }
            }
        }
        let created = notes.iter().map(|note| (note.path.clone(), note.created_ms())).collect::<HashMap<_, _>>();
        let ranking = note_model::completion::CompletionRanking { created: Arc::new(created), ..Default::default() };
        let options: Vec<TagOption> = order.into_iter().filter_map(|key| options.remove(&key)).collect();
        // Unique: one note has the title, no other file is called just
        // that (it would occupy the name nearby), and the name has no `/`,
        // `#` or `%` that would read as a path, fragment or escape.
        let unique = options
            .iter()
            .map(|o| {
                o.path.is_none()
                    || (titles.get(&o.name.to_lowercase()) == Some(&1)
                        && !o.name.contains(['/', '#', '%'])
                        && state.catalog.named(&o.name).is_empty())
            })
            .collect();
        let options = Arc::new(PageOptions { options, unique });
        let ranking = Arc::new(ranking);
        views.page_options = Some((state.generation, options.clone(), ranking.clone()));
        (options, ranking, state.resolver.clone())
    }

    /// Every note's reminders, in path order.
    pub fn reminders(&self) -> Vec<(String, note_model::reminders::NoteReminder)> {
        let state = self.inner.state.read().unwrap();
        let mut out: Vec<(String, note_model::reminders::NoteReminder)> =
            state.notes.values().flat_map(|n| n.reminders.iter().map(|r| (n.path.clone(), r.clone()))).collect();
        out.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.from.cmp(&b.1.from)));
        out
    }

    /// Notes a move of `paths` (old path to new path) may rewrite: the
    /// moved notes, and notes with a link target resolving to a moved file
    /// (`FileOperations`' and `moveFile`'s candidates, from Electron's scan
    /// cache's `targets`). Only targets naming a moved file's name, an
    /// alias or their URL forms are resolved. `None` before the first scan,
    /// when every note is a candidate.
    pub fn rename_candidates(&self, paths: &HashMap<String, String>) -> Option<Vec<String>> {
        if !self.ready() {
            return None;
        }
        let resolver = self.rename_resolver();
        let state = self.inner.state.read().unwrap();
        let mut needles: Vec<String> = Vec::new();
        for file in paths.keys() {
            let stem = title_of(file);
            needles.push(stem.to_lowercase());
            needles.push(note_model::rename::encode_uri_component(&stem).to_lowercase());
            // The page link of a name with `%` encodes it twice.
            needles.push(note_model::rename::page_link(&stem).trim_start_matches("brain-note:").to_lowercase());
            if let Some(note) = state.notes.get(file) {
                for alias in &note.aliases {
                    needles.push(alias.to_lowercase());
                    needles.push(note_model::rename::encode_uri_component(alias).to_lowercase());
                }
            }
        }
        needles.retain(|n| !n.is_empty());
        needles.sort();
        needles.dedup();
        let matcher = aho_corasick::AhoCorasick::new(&needles).ok();
        let names = |target: &str| matcher.as_ref().is_none_or(|m| m.is_match(&target.to_lowercase()));
        let mut out: Vec<String> = state
            .notes
            .values()
            .filter(|note| {
                paths.contains_key(&note.path)
                    || note
                        .targets
                        .iter()
                        .any(|t| names(t) && resolver.resolve(&note.path, t).is_some_and(|found| paths.contains_key(&found)))
            })
            .map(|note| note.path.clone())
            .collect();
        out.sort();
        Some(out)
    }
}

// ----- The worker ------------------------------------------------------------------

/// One note read and analysed off the lock, with its cache payload.
struct Read {
    analysis: Analysis,
    payload: Vec<u8>,
}

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0., |d| d.as_secs_f64() * 1000.)
}

impl Inner {
    /// Queues `command` for the worker. Once the index is closed, commands
    /// are dropped: a flush's sender with them, so its wait ends.
    fn push(&self, command: Command) {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        queue.push_back(command);
        self.wake.notify_all();
    }

    /// Stops the worker. `closed` is set under the queue's lock, which the
    /// worker holds from checking it until it waits, so the wake-up can't
    /// fall between the two. (Set without the lock until October 19, 2026,
    /// a close could be missed: the worker slept for good, `shutdown`
    /// waited on it for good, and a dropped index left its thread and
    /// cache open.) Queued commands are dropped.
    fn close(&self) {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        self.closed.store(true, Ordering::Release);
        queue.clear();
        self.wake.notify_all();
    }

    fn threads(&self) -> usize {
        match self.options.threads {
            0 => std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8),
            n => n,
        }
    }

    fn run(self: Arc<Self>) {
        // However the worker ends (closed, or a panic), the index is closed,
        // so a `flush` never waits on a worker that's gone.
        struct Closing<'a>(&'a Inner);
        impl Drop for Closing<'_> {
            fn drop(&mut self) {
                self.0.close();
            }
        }
        let _closing = Closing(&self);
        {
            let open = GATE.0.lock().unwrap();
            drop(GATE.1.wait_while(open, |open| !*open).unwrap());
        }
        loop {
            let commands: Vec<Command> = {
                let mut queue = self.queue.lock().unwrap();
                while queue.is_empty() && !self.closed.load(Ordering::Acquire) {
                    queue = self.wake.wait(queue).unwrap();
                }
                if self.closed.load(Ordering::Acquire) {
                    break;
                }
                queue.drain(..).collect()
            };
            // Consecutive path batches are one round.
            let mut paths: BTreeSet<String> = BTreeSet::new();
            let mut flushes = Vec::new();
            for command in commands {
                match command {
                    Command::Paths(more) => paths.extend(more),
                    other => {
                        if !paths.is_empty() {
                            self.apply_paths(std::mem::take(&mut paths));
                        }
                        match other {
                            Command::Scan => self.scan(),
                            Command::Saved { path, text } => self.saved(&path, &text),
                            Command::Moved(moves) => self.moved(moves),
                            Command::Settings => self.emit(Change { settings: true, ..Default::default() }),
                            Command::Flush(done) => flushes.push(done),
                            Command::Paths(_) => unreachable!(),
                        }
                    }
                }
            }
            if !paths.is_empty() {
                self.apply_paths(paths);
            }
            for done in flushes {
                let _ = done.send(());
            }
        }
        self.watcher.lock().unwrap().take();
        self.cache.lock().unwrap().take();
    }

    fn emit(&self, mut change: Change) {
        if change.is_empty() {
            return;
        }
        {
            let state = self.state.read().unwrap();
            change.generation = state.generation;
            change.notes = state.notes.len();
        }
        let listeners: Vec<Listener> = self.listeners.lock().unwrap().iter().map(|(_, l)| l.clone()).collect();
        for listener in listeners {
            listener(&change);
        }
    }

    /// Reads and analyses `notes` on a few threads.
    fn read_all(&self, notes: Vec<FileEntry>) -> Vec<Read> {
        let threads = self.threads().min(notes.len().max(1));
        let next = std::sync::atomic::AtomicUsize::new(0);
        let out = Mutex::new(Vec::with_capacity(notes.len()));
        let root = &self.root;
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| {
                    let mut local = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(entry) = notes.get(i) else { break };
                        // An unreadable note is left out; the next change retries it.
                        let Ok(bytes) = std::fs::read(root.join(&entry.path)) else { continue };
                        let text = String::from_utf8_lossy(&bytes);
                        let analysis = record::analyse(&entry.path, &text, entry.stamp);
                        let payload = record::encode(&analysis);
                        local.push(Read { analysis, payload });
                    }
                    out.lock().unwrap().extend(local);
                });
            }
        });
        let reads = out.into_inner().unwrap();
        self.reads.fetch_add(reads.len() as u64, Ordering::Relaxed);
        reads
    }

    /// Decodes cached rows on a few threads; rows that fail are left out.
    fn decode_all(&self, rows: Vec<(String, cache::Row)>) -> Vec<Analysis> {
        let threads = self.threads().min(rows.len().max(1));
        let chunk = rows.len().div_ceil(threads).max(1);
        std::thread::scope(|scope| {
            let handles: Vec<_> = rows
                .chunks(chunk)
                .map(|part| {
                    scope.spawn(move || {
                        part.iter()
                            .filter_map(|(path, row)| record::decode(path, &row.payload).filter(|a| a.record.stamp == row.stamp))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
        })
    }

    fn open_cache(&self) {
        let Some(support) = &self.options.support else { return };
        let file = cache::file_for(support, &self.root);
        *self.cache.lock().unwrap() = cache::Cache::open(&file);
    }

    /// The first scan, or a full rescan.
    fn scan(self: &Arc<Self>) {
        let started = Instant::now();
        let first = !self.state.read().unwrap().ready;
        let mut parts = [0f64; 5];
        // Cached notes, and reference history, before the walk.
        let mut cached: HashMap<String, cache::Row> = HashMap::new();
        let mut history = None;
        // Electron's `initial && !cache?.hasActivityBaseline()`.
        let mut baseline = first;
        if first {
            self.open_cache();
            if let Some(cache) = self.cache.lock().unwrap().as_ref() {
                match cache.read(record::VERSION) {
                    Ok(rows) => cached = rows,
                    Err(error) => log::warn!("vault index: cache unreadable: {error}"),
                }
                baseline = !cache.has_activity_baseline();
                history = cache.read_activity().ok();
            }
            if baseline && let Some(support) = &self.options.support {
                // The tools index's history file, before this cache: once.
                let legacy = cache::legacy_activity_file(support, &self.root);
                if let Some(old) = cache::read_legacy_activity(&legacy) {
                    log::info!("vault index: migrated {} notes' reference history from {}", old.len(), legacy.display());
                    let rows: Vec<(String, Option<Vec<note_model::activity::ReferenceEvent>>)> =
                        old.iter().map(|(p, e)| (p.clone(), Some(e.clone()))).collect();
                    if let Some(cache) = self.cache.lock().unwrap().as_mut() {
                        let _ = cache.write_activity(&rows);
                    }
                    history.get_or_insert_with(HashMap::new).extend(old);
                    let _ = std::fs::rename(&legacy, legacy.with_extension("json.migrated"));
                }
            }
            if self.options.watch {
                self.start_watcher();
            }
        }
        parts[0] = started.elapsed().as_secs_f64() * 1000.;
        let walked = Instant::now();
        let catalog = Catalog::new(catalog::walk(&self.root, ""));
        parts[1] = walked.elapsed().as_secs_f64() * 1000.;
        // Which notes need reading: not indexed, or not as they are now.
        let (mut stale, hits): (Vec<FileEntry>, Vec<(FileEntry, cache::Row)>) = {
            let state = self.state.read().unwrap();
            let mut stale = Vec::new();
            let mut hits = Vec::new();
            for entry in catalog.notes() {
                if state.notes.get(&entry.path).is_some_and(|n| n.stamp == entry.stamp) {
                    continue;
                }
                match cached.remove(&entry.path) {
                    Some(row) if row.stamp == entry.stamp => hits.push((entry.clone(), row)),
                    _ => stale.push(entry.clone()),
                }
            }
            (stale, hits)
        };
        let decoding = Instant::now();
        let (entries, rows): (Vec<FileEntry>, Vec<(String, cache::Row)>) =
            hits.into_iter().map(|(e, row)| (e.clone(), (e.path, row))).unzip();
        let decoded = self.decode_all(rows);
        parts[0] += decoding.elapsed().as_secs_f64() * 1000.;
        // Rows that didn't decode are read like any other change.
        let decoded_paths: HashSet<&str> = decoded.iter().map(|a| a.record.path.as_str()).collect();
        stale.extend(entries.into_iter().filter(|e| !decoded_paths.contains(e.path.as_str())));
        let reading = Instant::now();
        let read = self.read_all(stale);
        parts[2] = reading.elapsed().as_secs_f64() * 1000.;
        let cached_count = decoded.len() as u64;
        let applying = Instant::now();
        let (rows, read): (Vec<(String, catalog::Stamp, Vec<u8>)>, Vec<Analysis>) =
            read.into_iter().map(|r| ((r.analysis.record.path.clone(), r.analysis.record.stamp, r.payload), r.analysis)).unzip();
        let analyses: Vec<Analysis> = decoded.into_iter().chain(read).collect();
        let mut change = self.apply(Arc::new(catalog), analyses, first.then_some((history.unwrap_or_default(), baseline)), None);
        parts[3] = applying.elapsed().as_secs_f64() * 1000.;
        let writing = Instant::now();
        self.write_cache(&rows, &change.removed);
        parts[4] = writing.elapsed().as_secs_f64() * 1000.;
        if first {
            if let Some(cache) = self.cache.lock().unwrap().as_ref() {
                let _ = cache.mark_activity_baseline();
            }
            let elapsed = started.elapsed().as_secs_f64() * 1000.;
            {
                let mut stats = self.stats.lock().unwrap();
                stats.first_scan_ms = elapsed;
                stats.scan_parts_ms = parts;
                stats.cached = cached_count;
            }
            let notes = self.state.read().unwrap().notes.len();
            log::info!(
                "vault index: {notes} notes ({cached_count} from the cache, {} read) in {elapsed:.0} ms (cache {:.0}, walk {:.0}, read {:.0}, index {:.0}, write {:.0} ms)",
                rows.len(),
                parts[0],
                parts[1],
                parts[2],
                parts[3],
                parts[4]
            );
            change.initial = true;
            *self.ready.0.lock().unwrap() = true;
            self.ready.1.notify_all();
        }
        self.emit(change);
    }

    fn start_watcher(self: &Arc<Self>) {
        let me = Arc::downgrade(self);
        let started = watch::watch(&self.root, move |batch: watch::Batch| {
            let Some(inner) = me.upgrade() else { return };
            inner.stats.lock().unwrap().batches += 1;
            if batch.rescan {
                inner.push(Command::Scan);
            }
            if !batch.paths.is_empty() {
                inner.push(Command::Paths(batch.paths));
            }
            if batch.settings {
                inner.push(Command::Settings);
            }
        });
        match started {
            Ok(watcher) => *self.watcher.lock().unwrap() = Some(watcher),
            Err(error) => {
                // No events: compare with the disk now and then instead.
                log::warn!("vault index: no file watcher ({error}); rescanning every 10 s");
                let me = Arc::downgrade(self);
                std::thread::spawn(move || {
                    loop {
                        std::thread::sleep(Duration::from_secs(10));
                        match me.upgrade() {
                            Some(inner) if !inner.closed.load(Ordering::Acquire) => inner.push(Command::Scan),
                            _ => break,
                        }
                    }
                });
            }
        }
    }

    /// Paths the watcher (or the app) reported: each is stated and the
    /// catalog brought in line; notes whose stamp changed are read.
    fn apply_paths(&self, paths: BTreeSet<String>) {
        let mut catalog = (*self.state.read().unwrap().catalog).clone();
        catalog.record();
        let mut dirty: Vec<String> = paths.into_iter().collect();
        // Folders before what they hold.
        dirty.sort_by_key(|p| p.matches('/').count());
        let mut touched_notes: Vec<String> = Vec::new();
        let mut files_changed = false;
        for path in dirty {
            files_changed |= reconcile(&self.root, &mut catalog, &path, &mut touched_notes);
        }
        let edits = catalog.take_edits().map(diff_edits);
        let stale: Vec<FileEntry> = {
            let state = self.state.read().unwrap();
            touched_notes
                .iter()
                .filter_map(|p| catalog.get(p))
                .filter(|e| e.is_note() && state.notes.get(&e.path).is_none_or(|n| n.stamp != e.stamp))
                .cloned()
                .collect()
        };
        let read = self.read_all(stale);
        let (rows, analyses): (Vec<(String, catalog::Stamp, Vec<u8>)>, Vec<Analysis>) =
            read.into_iter().map(|r| ((r.analysis.record.path.clone(), r.analysis.record.stamp, r.payload), r.analysis)).unzip();
        let mut change = self.apply(Arc::new(catalog), analyses, None, edits);
        change.files |= files_changed;
        self.write_cache(&rows, &change.removed);
        self.emit(change);
    }

    /// The app's save: its text, if the disk still holds it.
    fn saved(&self, path: &str, text: &str) {
        let Some(before) = catalog::stat(&self.root, path) else {
            return self.apply_paths(BTreeSet::from([path.to_owned()]));
        };
        let bytes = std::fs::read(self.root.join(path)).ok();
        let after = catalog::stat(&self.root, path);
        if after.as_ref() != Some(&before) || bytes.as_deref() != Some(text.as_bytes()) || !before.is_note() {
            // Written again since: take the disk's version.
            return self.apply_paths(BTreeSet::from([path.to_owned()]));
        }
        let mut catalog = (*self.state.read().unwrap().catalog).clone();
        if !catalog.contains(path) {
            return self.apply_paths(BTreeSet::from([path.to_owned()]));
        }
        catalog.record();
        let structure = catalog.insert(before.clone());
        let edits = catalog.take_edits().map(diff_edits);
        let analysis = record::analyse(path, text, before.stamp);
        let payload = record::encode(&analysis);
        self.reads.fetch_add(1, Ordering::Relaxed);
        let mut change = self.apply(Arc::new(catalog), vec![analysis], None, edits);
        change.files = true;
        change.structure |= structure;
        self.write_cache(&[(path.to_owned(), before.stamp, payload)], &change.removed);
        self.emit(change);
    }

    fn moved(&self, moves: Vec<(String, String)>) {
        let mut paths = BTreeSet::new();
        {
            let mut state = self.state.write().unwrap();
            let notes: Vec<String> = state.notes.keys().cloned().collect();
            for (from, to) in &moves {
                paths.insert(from.clone());
                paths.insert(to.clone());
                for note in &notes {
                    if note == from || note.starts_with(&format!("{from}/")) {
                        state.renames.push((note.clone(), format!("{to}{}", &note[from.len()..])));
                    }
                }
            }
        }
        self.apply_paths(paths);
    }

    /// Applies a new catalog and analyses under the lock: removed notes go,
    /// analysed ones replace theirs, and the derived indexes follow.
    /// `first` carries the restored history and whether to baseline it.
    /// `edits`: how the catalog changed, when the caller knows (else the
    /// catalogs are compared).
    fn apply(
        &self,
        catalog: Arc<Catalog>,
        analyses: Vec<Analysis>,
        first: Option<(HashMap<String, Vec<note_model::activity::ReferenceEvent>>, bool)>,
        edits: Option<Diff>,
    ) -> Change {
        let started = Instant::now();
        let mut phases = [0f64; 5];
        let lap =
            |phases: &mut [f64; 5], at: usize| phases[at] = started.elapsed().as_secs_f64() * 1000. - phases[..at].iter().sum::<f64>();
        // The analysed notes' link keys, worked out before the lock (on a
        // few threads for many notes; the first scan keys every note later).
        let mut dependencies: Vec<(Vec<String>, bool)> = if first.is_some() {
            Vec::new()
        } else if analyses.len() < 256 {
            analyses.iter().map(|a| relink::dependencies(a.record.references.iter().map(|r| r.target.as_str()))).collect()
        } else {
            let chunk = analyses.len().div_ceil(self.threads()).max(1);
            std::thread::scope(|scope| {
                let handles: Vec<_> = analyses
                    .chunks(chunk)
                    .map(|part| {
                        scope.spawn(move || {
                            part.iter()
                                .map(|a| relink::dependencies(a.record.references.iter().map(|r| r.target.as_str())))
                                .collect::<Vec<_>>()
                        })
                    })
                    .collect();
                handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
            })
        };
        let mut state = self.state.write().unwrap();
        let mut change = Change::default();
        let old = std::mem::replace(&mut state.catalog, catalog.clone());
        let d = edits.unwrap_or_else(|| diff(&old, &catalog));
        change.structure = d.structure();
        change.files = !d.restamped.is_empty() || change.structure;
        // The first scan, or no resolver yet: everything is built afresh.
        let full = first.is_some() || state.resolver_generation == 0;
        // Pages and entries whose names changed (`relink`), for the
        // links that can resolve differently now.
        let mut keys: HashSet<String> = HashSet::new();
        // Notes gone: removed, or no longer notes (grown past the limit).
        let gone: Vec<String> = if full {
            state.notes.keys().filter(|p| !catalog.is_note(p)).cloned().collect()
        } else {
            d.removed.iter().chain(&d.restamped).filter(|p| state.notes.contains_key(*p) && !catalog.is_note(p)).cloned().collect()
        };
        let renames = std::mem::take(&mut state.renames);
        let renamed_from: HashSet<&str> = renames.iter().map(|(from, _)| from.as_str()).collect();
        for path in &gone {
            if let Some(note) = state.notes.remove(path)
                && !full
            {
                Arc::make_mut(&mut state.resolver).remove_page(path, &note.aliases);
                relink::page_keys(path, &note.aliases, &mut keys);
            }
            state.search.remove(path);
            state.link_keys.remove(path);
            if !renamed_from.contains(path.as_str()) {
                state.activity.get_mut().unwrap().remove(path);
            }
        }
        change.removed = gone;
        if !full {
            // Files and folders occupy names too.
            let resolver = Arc::make_mut(&mut state.resolver);
            for path in &d.removed {
                resolver.remove_entry(path);
                relink::page_keys(path, &[], &mut keys);
            }
            for (path, folder) in &d.added {
                resolver.insert_entry(path, *folder);
                relink::page_keys(path, &[], &mut keys);
            }
        }
        change.entries = d.entries;
        // Notes analysed.
        let now = now_ms();
        let mut activity_notes = Vec::with_capacity(analyses.len());
        dependencies.reverse();
        for Analysis { record, search } in analyses {
            let path = record.path.clone();
            if !full {
                match state.notes.get(&path).map(|old| old.aliases.clone()) {
                    Some(aliases) if aliases == record.aliases => {}
                    Some(aliases) => {
                        let resolver = Arc::make_mut(&mut state.resolver);
                        resolver.remove_page(&path, &aliases);
                        resolver.insert_page(&path, &record.aliases);
                        relink::page_keys(&path, &aliases, &mut keys);
                        relink::page_keys(&path, &record.aliases, &mut keys);
                    }
                    None => {
                        Arc::make_mut(&mut state.resolver).insert_page(&path, &record.aliases);
                        relink::page_keys(&path, &record.aliases, &mut keys);
                    }
                }
            }
            state.search.insert(&path, search);
            activity_notes.push(record.activity());
            if let Some((keys, always)) = dependencies.pop()
                && !full
            {
                state.link_keys.set_keys(&path, keys, always);
            }
            state.notes.insert(path.clone(), Arc::new(record));
            change.changed.push(path);
        }
        change.changed.sort();
        lap(&mut phases, 0);
        // Reference history.
        {
            let root = self.root.to_string_lossy().into_owned();
            let State { notes, activity, .. } = &mut *state;
            let activity = activity.get_mut().unwrap();
            if let Some((history, baseline)) = first {
                let (files, folders) = catalog.link_paths();
                activity.restore(history);
                let all = notes.values().map(|n| n.activity()).collect();
                activity.catalog(&root, all, folders, files, baseline, now);
            } else {
                // Rows resolve with the index's resolver (`query_resolved`).
                if !keys.is_empty() {
                    activity.resolution_changed();
                }
                // `renameActivity`: moved notes keep their dates; the sources
                // whose links the move rewrote go with the last rename.
                let mut rest = activity_notes;
                let count = renames.len();
                for (at, (from, to)) in renames.iter().enumerate() {
                    let (mut batch, others): (Vec<_>, Vec<_>) = rest.into_iter().partition(|n| &n.path == to);
                    rest = others;
                    if at + 1 == count {
                        batch.append(&mut rest);
                    }
                    activity.rename(from, to, batch);
                }
                for note in rest {
                    activity.update(note, false, now);
                }
            }
        }
        lap(&mut phases, 1);
        // Resolution and mentions.
        change.resolver = full || !keys.is_empty();
        if change.structure {
            state.structure_generation += 1;
        }
        if full {
            let (files, folders) = catalog.link_paths();
            let pages: Vec<(String, Vec<String>)> = state.notes.values().map(|n| (n.path.clone(), n.aliases.clone())).collect();
            state.resolver = Arc::new(PageResolver::new(&self.root.to_string_lossy(), &pages, &folders, &files));
            let State { notes, link_keys, .. } = &mut *state;
            link_keys.clear();
            let all: Vec<&NoteRecord> = notes.values().map(Arc::as_ref).collect();
            let chunk = all.len().div_ceil(self.threads()).max(1);
            let parsed: Vec<(&str, (Vec<String>, bool))> = std::thread::scope(|scope| {
                let handles: Vec<_> = all
                    .chunks(chunk)
                    .map(|part| {
                        scope.spawn(move || {
                            part.iter()
                                .map(|n| (n.path.as_str(), relink::dependencies(n.references.iter().map(|r| r.target.as_str()))))
                                .collect::<Vec<_>>()
                        })
                    })
                    .collect();
                handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
            });
            for (path, (keys, always)) in parsed {
                link_keys.set_keys(path, keys, always);
            }
        }
        if change.resolver {
            state.resolver_generation += 1;
        }
        lap(&mut phases, 2);
        {
            let State { notes, mentions, resolver, resolver_generation, link_keys, .. } = &mut *state;
            // The notes to resolve again: the analysed ones, and those
            // holding links the changed names can affect.
            let mut again: HashSet<Arc<str>> = if keys.is_empty() { HashSet::new() } else { link_keys.affected(&keys) };
            again.extend(change.changed.iter().map(|p| Arc::from(p.as_str())));
            let again: Vec<&NoteRecord> = again.iter().filter_map(|p| notes.get(&**p)).map(Arc::as_ref).collect();
            // Most of the vault: resolving everything at once is as fast.
            if full || again.len() * 2 > notes.len() {
                let all: Vec<&NoteRecord> = notes.values().map(Arc::as_ref).collect();
                let resolved = resolve_all(&all, resolver, self.threads());
                let resolve = |from: &str, raw: &str| match resolved.get(&(from, raw)) {
                    Some(found) => found.clone(),
                    None => resolver.resolve(from, raw),
                };
                let sources: Vec<SourceNote> = notes
                    .values()
                    .map(|n| SourceNote { path: &n.path, title: &n.title, revision: n.revision, references: &n.references })
                    .collect();
                // A resolver change (a new generation) resolves every source
                // again; otherwise the edited ones.
                change.touched = mentions.update(&sources, &resolve, *resolver_generation);
            } else {
                let resolved = resolve_all(&again, resolver, self.threads());
                let resolve = |from: &str, raw: &str| match resolved.get(&(from, raw)) {
                    Some(found) => found.clone(),
                    None => resolver.resolve(from, raw),
                };
                let sources: Vec<SourceNote> = again
                    .iter()
                    .map(|n| SourceNote { path: &n.path, title: &n.title, revision: n.revision, references: &n.references })
                    .collect();
                let removed: Vec<&str> = change.removed.iter().map(String::as_str).collect();
                change.touched = mentions.apply(&sources, &removed, &resolve, *resolver_generation);
                self.stats.lock().unwrap().relinked = sources.len();
            }
        }
        lap(&mut phases, 3);
        state.search.rank();
        lap(&mut phases, 4);
        if started.elapsed() > Duration::from_millis(50) {
            log::info!(
                "vault index: applied in {:.0} ms (notes {:.0}, history {:.0}, resolver {:.0}, mentions {:.0}, ranking {:.0})",
                started.elapsed().as_secs_f64() * 1000.,
                phases[0],
                phases[1],
                phases[2],
                phases[3],
                phases[4]
            );
        }
        if !change.is_empty() || !change.touched.is_empty() {
            state.generation += 1;
        }
        // Reference history rows.
        let history: Vec<(String, Option<Vec<note_model::activity::ReferenceEvent>>)> = {
            let activity = state.activity.get_mut().unwrap();
            let changed = activity.take_changed();
            changed.into_iter().map(|p| (p.clone(), activity.history.get(&p).cloned())).collect()
        };
        state.ready = true;
        drop(state);
        if !history.is_empty()
            && let Some(cache) = self.cache.lock().unwrap().as_mut()
            && let Err(error) = cache.write_activity(&history)
        {
            log::warn!("vault index: reference history not saved: {error}");
        }
        change
    }

    fn write_cache(&self, rows: &[(String, catalog::Stamp, Vec<u8>)], removed: &[String]) {
        if rows.is_empty() && removed.is_empty() {
            return;
        }
        let mut cache = self.cache.lock().unwrap();
        if let Some(db) = cache.as_mut()
            && let Err(error) = db.write(record::VERSION, rows, removed)
        {
            // Derived data: without it the next start reads the notes.
            log::warn!("vault index: cache write failed ({error}); continuing without it");
            *cache = None;
        }
    }
}

/// How two catalogs differ.
#[derive(Default)]
struct Diff {
    /// Every path whose entry was added, removed or changed.
    entries: Vec<String>,
    /// Entries added (or changed kind), with whether each is a folder.
    added: Vec<(String, bool)>,
    /// Entries removed (or changed kind).
    removed: Vec<String>,
    /// Files whose stamp changed.
    restamped: Vec<String>,
}

impl Diff {
    fn structure(&self) -> bool {
        !self.added.is_empty() || !self.removed.is_empty()
    }
}

/// The difference a recorded catalog's edits make.
fn diff_edits(edits: HashMap<Arc<str>, catalog::Edit>) -> Diff {
    let mut d = Diff::default();
    let mut edits: Vec<(Arc<str>, catalog::Edit)> = edits.into_iter().collect();
    edits.sort_by(|a, b| a.0.cmp(&b.0));
    for (path, (old, new)) in edits {
        let path = path.to_string();
        match (old, new) {
            (None, Some(new)) => {
                d.entries.push(path.clone());
                d.added.push((path, new.folder));
            }
            (Some(_), None) => {
                d.entries.push(path.clone());
                d.removed.push(path);
            }
            (Some(old), Some(new)) if old.folder != new.folder => {
                d.entries.push(path.clone());
                d.removed.push(path.clone());
                d.added.push((path, new.folder));
            }
            (Some(old), Some(new)) if old.stamp != new.stamp => {
                d.entries.push(path.clone());
                if !new.folder {
                    d.restamped.push(path);
                }
            }
            _ => {}
        }
    }
    d
}

/// The difference between two catalogs, in one walk over both.
fn diff(old: &Catalog, new: &Catalog) -> Diff {
    let mut d = Diff::default();
    let (mut a, mut b) = (old.entries().peekable(), new.entries().peekable());
    loop {
        let order = match (a.peek(), b.peek()) {
            (None, None) => break,
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (Some(x), Some(y)) => x.path.cmp(&y.path),
        };
        match order {
            std::cmp::Ordering::Less => {
                let x = a.next().unwrap();
                d.entries.push(x.path.clone());
                d.removed.push(x.path.clone());
            }
            std::cmp::Ordering::Greater => {
                let y = b.next().unwrap();
                d.entries.push(y.path.clone());
                d.added.push((y.path.clone(), y.folder));
            }
            std::cmp::Ordering::Equal => {
                let (x, y) = (a.next().unwrap(), b.next().unwrap());
                if x.folder != y.folder {
                    d.entries.push(x.path.clone());
                    d.removed.push(x.path.clone());
                    d.added.push((y.path.clone(), y.folder));
                } else if x.stamp != y.stamp {
                    d.entries.push(x.path.clone());
                    if !x.folder {
                        d.restamped.push(x.path.clone());
                    }
                }
            }
        }
    }
    d
}

/// Every reference of `notes`, resolved on `threads` threads.
fn resolve_all<'a>(notes: &[&'a NoteRecord], resolver: &PageResolver, threads: usize) -> HashMap<(&'a str, &'a str), Option<String>> {
    let resolve = |part: &[&'a NoteRecord]| -> Vec<((&'a str, &'a str), Option<String>)> {
        part.iter()
            .flat_map(|n| n.references.iter().map(move |r| ((n.path.as_str(), r.target.as_str()), resolver.resolve(&n.path, &r.target))))
            .collect()
    };
    if notes.len() < 64 {
        return resolve(notes).into_iter().collect();
    }
    let chunk = notes.len().div_ceil(threads.max(1));
    std::thread::scope(|scope| {
        let handles: Vec<_> = notes.chunks(chunk).map(|part| scope.spawn(move || resolve(part))).collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    })
}

/// Brings one reported path in line with the disk. Returns whether any
/// entry changed; notes added or changed are pushed to `notes`.
fn reconcile(root: &Path, catalog: &mut Catalog, path: &str, notes: &mut Vec<String>) -> bool {
    let current = if path.is_empty() { None } else { catalog::stat(root, path) };
    if path.is_empty() {
        return reconcile_children(root, catalog, "", notes);
    }
    let Some(entry) = current else {
        return !catalog.remove_tree(path).is_empty();
    };
    // Every ancestor is in the catalog (a folder made with its contents).
    let parent = parent_of(path);
    if !parent.is_empty() && !catalog.is_folder(parent) {
        let top = top_missing(catalog, parent);
        let mut changed = false;
        for found in catalog::walk(root, &top) {
            if found.is_note() {
                notes.push(found.path.clone());
            }
            changed |= catalog.get(&found.path) != Some(&found);
            catalog.insert(found);
        }
        return changed;
    }
    match catalog.get(path).cloned() {
        Some(old) if old == entry => {
            if entry.folder {
                reconcile_children(root, catalog, path, notes)
            } else {
                false
            }
        }
        Some(old) if old.folder && entry.folder => {
            catalog.insert(entry);
            reconcile_children(root, catalog, path, notes);
            true
        }
        old => {
            if old.as_ref().is_some_and(|o| o.folder != entry.folder) {
                catalog.remove_tree(path);
            }
            if entry.folder {
                for found in catalog::walk(root, path) {
                    if found.is_note() {
                        notes.push(found.path.clone());
                    }
                    catalog.insert(found);
                }
            } else {
                if entry.is_note() {
                    notes.push(path.to_owned());
                }
                catalog.insert(entry);
            }
            true
        }
    }
}

/// The highest ancestor of `path` (itself included) not in the catalog.
fn top_missing(catalog: &Catalog, path: &str) -> String {
    let mut top = path.to_owned();
    let mut at = parent_of(path);
    while !at.is_empty() && !catalog.is_folder(at) {
        top = at.to_owned();
        at = parent_of(at);
    }
    top
}

/// Lists one folder and adds or removes its direct children to match.
fn reconcile_children(root: &Path, catalog: &mut Catalog, folder: &str, notes: &mut Vec<String>) -> bool {
    let Ok(items) = std::fs::read_dir(if folder.is_empty() { root.to_path_buf() } else { root.join(folder) }) else { return false };
    let on_disk: HashSet<String> = items
        .flatten()
        .filter_map(|item| item.file_name().to_str().map(str::to_owned))
        .filter(|name| !catalog::hidden(name))
        .map(|name| if folder.is_empty() { name } else { format!("{folder}/{name}") })
        .collect();
    let known: Vec<String> = catalog.below(folder).filter(|e| parent_of(&e.path) == folder).map(|e| e.path.clone()).collect();
    let mut changed = false;
    for path in &known {
        if !on_disk.contains(path) {
            changed |= !catalog.remove_tree(path).is_empty();
        }
    }
    for path in on_disk {
        if !catalog.contains(&path) {
            for found in catalog::walk(root, &path) {
                if found.is_note() {
                    notes.push(found.path.clone());
                }
                catalog.insert(found);
                changed = true;
            }
        }
    }
    changed
}
