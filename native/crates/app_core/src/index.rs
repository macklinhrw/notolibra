//! The open vault's index in the app: `vault_index::VaultIndex` (one per
//! vault, without gpui; see `docs/vault-index.md`) and [`IndexService`],
//! the gpui entity that brings its change events to the UI thread.
//!
//! - **One per vault**, opened with the workspace ([`open`]) and kept
//!   until another vault opens, so every view shares it: notes (links,
//!   mentions, tags, completion), the tool panes, the graph, Files, PDFs
//!   and books, the Organize applets and web bookmarks.
//! - **Changes** arrive as `vault_index::Change` events: views subscribe to
//!   the service ([`IndexService::of`]) and look at what changed. Nothing
//!   polls; an idle vault costs nothing.
//! - **The app's own writes** go to the index at once
//!   (`VaultIndex::note_saved`, `touched`, `moved`), so views update
//!   without waiting for the watcher, and the watcher's echo costs a stat.
//! - **Unsaved drafts** aren't the index's: views overlay them (search,
//!   the graph, Organize). [`DraftsChanged`] tells those views a draft
//!   changed.

use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use vault_index::{Change, Options, VaultIndex};

/// The index of `root`, shared (opened on first use, with the cache in the
/// support folder and the watcher running). The vault asked for last is
/// kept open, so short-lived handles (a background lookup) don't close
/// and reopen it; it closes when another vault's index replaces it and its
/// last view lets go.
pub fn of(root: &Path) -> VaultIndex {
    static KEEP: std::sync::Mutex<Option<(PathBuf, VaultIndex)>> = std::sync::Mutex::new(None);
    let options = Options { support: crate::vaults::support_dir().map(Path::to_owned), watch: true, threads: 0 };
    let index = VaultIndex::shared(root, options);
    let key = vault_index::canonical(root);
    let mut keep = KEEP.lock().unwrap();
    if keep.as_ref().is_none_or(|(kept, _)| *kept != key) {
        *keep = Some((key, index.clone()));
    }
    index
}

/// What a refresh found, for the tool panes' logs and checks.
#[derive(Debug, Default, Clone, Copy)]
pub struct Refreshed {
    pub notes: usize,
    pub elapsed_ms: f64,
}

/// The index as the tool panes query it (the queries the tools' own index
/// had, now over the shared one). The catalog the UI thread reads is the
/// one the latest change event brought, so it never waits on the index.
#[derive(Clone)]
pub struct Index(pub VaultIndex, Arc<std::sync::Mutex<Arc<vault_index::catalog::Catalog>>>);

impl std::ops::Deref for Index {
    type Target = VaultIndex;
    fn deref(&self) -> &VaultIndex {
        &self.0
    }
}

impl Index {
    /// `search(query, options)`, with unsaved drafts searched in place of
    /// their files (`useSearch`'s overlay).
    pub fn search_with_drafts(
        &self,
        query: &str,
        scope: &str,
        limit: usize,
        filters: note_model::search::SearchFilters,
        drafts: &[(String, String)],
    ) -> note_model::search::SearchResults {
        search_with_drafts(&self.0, query, scope, limit, filters, drafts)
    }

    /// The catalog as of the latest change event.
    pub fn shown_catalog(&self) -> Arc<vault_index::catalog::Catalog> {
        self.1.lock().unwrap().clone()
    }

    /// Every note's path, sorted, as of the latest change event.
    pub fn note_paths(&self) -> Arc<Vec<String>> {
        Arc::new(self.shown_catalog().notes().map(|e| e.path.clone()).collect())
    }

    /// Every note's path and title.
    pub fn titles(&self) -> HashMap<String, String> {
        self.shown_catalog().notes().map(|e| (e.path.clone(), vault_index::catalog::title_of(&e.path))).collect()
    }

    /// The vault's folders and every file (Bookmarks, Recent files).
    pub fn entries(&self) -> (HashSet<String>, HashSet<String>) {
        let catalog = self.shown_catalog();
        let mut folders = HashSet::new();
        let mut files = HashSet::new();
        for entry in catalog.entries() {
            files.insert(entry.path.clone());
            if entry.folder {
                folders.insert(entry.path.clone());
            }
        }
        (folders, files)
    }

    /// Compares the vault with the disk now and waits (checks and timings).
    pub fn refresh(&self) -> Refreshed {
        let started = std::time::Instant::now();
        self.0.rescan();
        self.0.flush();
        Refreshed { notes: self.0.stats().notes, elapsed_ms: started.elapsed().as_secs_f64() * 1000. }
    }
}

/// `search(query, options)` over `index`, with unsaved drafts searched in
/// place of their files (`useSearch`'s overlay): the Search applet's and
/// the chat's `search_vault`.
pub fn search_with_drafts(
    index: &VaultIndex,
    query: &str,
    scope: &str,
    limit: usize,
    filters: note_model::search::SearchFilters,
    drafts: &[(String, String)],
) -> note_model::search::SearchResults {
    use note_model::search::{SearchIndex, SearchOptions, merge_results};
    let exclude: Vec<String> = drafts.iter().map(|(path, _)| path.clone()).collect();
    let disk = index.search(query, &SearchOptions { scope, exclude: &exclude, limit, filters });
    if drafts.is_empty() {
        return disk;
    }
    let mut overlay = SearchIndex::new();
    for (path, text) in drafts {
        let title = vault_index::catalog::title_of(path);
        let aliases = note_model::rename::page_aliases(&note_model::references::knowledge_text(text));
        overlay.update(path, &title, text, &aliases);
    }
    let local = overlay.search(query, &SearchOptions { scope, exclude: &[], limit, filters });
    merge_results(disk, local, limit)
}

/// The index of one vault for gpui views: observe it, or subscribe to its
/// `Arc<Change>` events.
pub struct IndexService {
    pub index: Index,
    /// Bumped with every change event (and once the first scan finished).
    pub generation: u64,
    /// Counts from the latest event.
    pub last: Refreshed,
    /// The latest change.
    pub change: Arc<Change>,
    listener: u64,
    _task: Task<()>,
}

impl EventEmitter<Arc<Change>> for IndexService {}

impl Drop for IndexService {
    fn drop(&mut self) {
        self.index.unsubscribe(self.listener);
    }
}

/// The services by vault (canonical path), held: views subscribe to a
/// service without holding it, so it lives until another vault opens.
#[derive(Default)]
struct Services(HashMap<PathBuf, Entity<IndexService>>);

impl Global for Services {}

/// Opens (or keeps) the index of `root` as the open vault's: called when
/// the workspace opens a vault. Other vaults' services are let go; each
/// stops once its last view does.
pub fn open(root: PathBuf, cx: &mut App) -> Entity<IndexService> {
    let service = IndexService::of(&root, cx);
    let key = vault_index::canonical(&root);
    cx.default_global::<Services>().0.retain(|path, _| *path == key);
    service
}

impl IndexService {
    /// The vault's service, started on first use.
    pub fn of(root: &Path, cx: &mut App) -> Entity<IndexService> {
        let key = vault_index::canonical(root);
        if let Some(service) = cx.try_global::<Services>().and_then(|s| s.0.get(&key)) {
            return service.clone();
        }
        let root = root.to_owned();
        let index = of(&root);
        let service = cx.new(|cx: &mut Context<IndexService>| {
            let (tx, mut rx) = futures::channel::mpsc::unbounded::<Change>();
            let listener = index.subscribe(Arc::new(move |change: &Change| {
                let _ = tx.unbounded_send(change.clone());
            }));
            let task = cx.spawn(async move |this: WeakEntity<IndexService>, cx: &mut AsyncApp| {
                use futures::StreamExt as _;
                while let Some(change) = rx.next().await {
                    let alive = this.update(cx, |this, cx| this.take(change, cx));
                    if alive.is_err() {
                        break;
                    }
                }
            });
            let ready = index.ready();
            let catalog = index.catalog_now().unwrap_or_default();
            IndexService {
                index: Index(index, Arc::new(std::sync::Mutex::new(catalog))),
                generation: u64::from(ready),
                last: Refreshed::default(),
                change: Arc::new(Change::default()),
                listener,
                _task: task,
            }
        });
        cx.default_global::<Services>().0.insert(key, service.clone());
        service
    }

    fn take(&mut self, change: Change, cx: &mut Context<Self>) {
        // Nothing here waits on the index (a change may be applying).
        let elapsed_ms = if change.initial { self.index.first_scan_ms() } else { self.last.elapsed_ms };
        self.last = Refreshed { notes: change.notes, elapsed_ms };
        if let Some(catalog) = self.index.0.catalog_now() {
            *self.index.1.lock().unwrap() = catalog;
        }
        // Settings saved by the Electron app or by hand.
        if change.settings {
            crate::appearance::reload(cx);
        }
        self.generation += 1;
        let change = Arc::new(change);
        self.change = change.clone();
        cx.emit(change);
        cx.notify();
    }

    /// Whether the first scan finished.
    pub fn ready(&self) -> bool {
        self.index.ready()
    }
}

/// The vault's notes as the note views take them: vault-relative paths
/// (embeds), the same indexed (embeds' drawings) and `[[` completion's
/// files, built once per catalog and shared by every note view. Call off
/// the UI thread (a large vault's completion list takes a few tens of
/// milliseconds to build).
pub fn note_catalog(index: &VaultIndex) -> NoteCatalog {
    static CACHE: std::sync::Mutex<Option<(usize, NoteCatalog)>> = std::sync::Mutex::new(None);
    let paths = index.note_paths();
    let key = Arc::as_ptr(&paths) as usize;
    if let Some((at, catalog)) = CACHE.lock().unwrap().as_ref()
        && *at == key
    {
        return catalog.clone();
    }
    let wiki = Arc::new(note_model::completion::wiki_files(&paths));
    let lookup = Arc::new(note_model::embeds::PathIndex::new(&paths));
    let catalog = NoteCatalog { paths, lookup, wiki };
    *CACHE.lock().unwrap() = Some((key, catalog.clone()));
    catalog
}

/// [`note_catalog`]'s answer.
#[derive(Clone)]
pub struct NoteCatalog {
    pub paths: Arc<Vec<String>>,
    pub lookup: Arc<note_model::embeds::PathIndex>,
    pub wiki: Arc<Vec<note_model::completion::WikiFile>>,
}

/// `createReferencedPage(raw)` (`electron/page-links.ts`): an opened,
/// unresolved wiki or tag link becomes a page in the inbox, with the
/// new-note properties; a name that can't be a file name keeps its
/// spelling as an alias; a taken name gets ` - ` and a hash. `Ok(None)`
/// for links that never create pages (paths, attachments).
pub fn create_referenced_page(root: &Path, raw: &str) -> Result<Option<PathBuf>, String> {
    let Some(page) = vault_index::links::referenced_page(raw) else { return Ok(None) };
    let settings = vault_ops::creation::workspace_settings(root).unwrap_or_default();
    let inbox = settings.inbox.trim_matches('/').to_owned();
    let folder = if inbox.is_empty() { root.to_owned() } else { root.join(&inbox) };
    std::fs::create_dir_all(&folder).map_err(|e| format!("Could not create the inbox: {e}"))?;
    let today = chrono::Local::now().date_naive();
    for filename in [page.filename.clone(), page.fallback()] {
        let content = note_model::creation::properties::with_note_properties(
            &page.content(&filename),
            today,
            Some(settings.periodic_notes.daily()),
            false,
        )
        .0;
        let path = folder.join(format!("{filename}.md"));
        use std::io::Write as _;
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                file.write_all(content.as_bytes()).map_err(|e| format!("Could not create the page: {e}"))?;
                log::info!("links: created the page {}", path.display());
                return Ok(Some(path));
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("Could not create the page: {error}")),
        }
    }
    Err("A note with this name already exists in the inbox. Choose another title.".into())
}

/// A note's unsaved draft changed (typed, saved, discarded): views that
/// overlay drafts on the index (Organize's tasks and reminders) look again.
#[derive(Default)]
pub struct DraftsChanged {
    pub generation: u64,
}

impl DraftsChanged {
    pub fn entity(cx: &mut App) -> Entity<DraftsChanged> {
        #[derive(Default)]
        struct Global_(Option<Entity<DraftsChanged>>);
        impl Global for Global_ {}
        if let Some(entity) = cx.default_global::<Global_>().0.clone() {
            return entity;
        }
        let entity = cx.new(|_| DraftsChanged::default());
        cx.default_global::<Global_>().0 = Some(entity.clone());
        entity
    }

    /// Says a draft changed.
    pub fn bump(cx: &mut App) {
        let entity = DraftsChanged::entity(cx);
        entity.update(cx, |drafts, cx| {
            drafts.generation += 1;
            cx.notify();
        });
    }
}
