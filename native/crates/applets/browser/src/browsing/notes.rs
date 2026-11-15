//! The open vault's bookmark notes (`browser_data::bookmark_notes`): the
//! index the star, suggestions and Web bookmarks read, and the vault writes
//! behind them.
//!
//! - **Fed, not walking or reading.** The index is fed by the vault index
//!   (`crate::index`): its change events name the notes that changed or
//!   went, and its records hold each note's frontmatter, which
//!   `parse_note` reads (`BookmarkIndex::notes_parsed`), so no note is read
//!   here. Until October 18, 2026 it asked the reference index for a scan
//!   every 1.5 s and read each changed note's first 64 KB.
//! - **The app's own writes** (the star, its editor, imports, the Files
//!   explorer's operations) update the index at once (`touched`); any of
//!   those notes that go before the walk has seen them are dropped each
//!   round (`BookmarkIndex::check_unreported`).
//! - **The store's copy** (`Store::sync_bookmarks`) follows the index's
//!   revision on the writer thread, for suggestions' ranking.
//! - **Once per store**, the retired bookmark tree (schema 1) is written into
//!   the vault as notes, then dropped.
//! - **Moves and Trash** go through the vault's shared file operations
//!   (`explorer::operations`), so links are rewritten and ⌘Z in Files
//!   undoes them.

use browser_data::bookmark_notes::{BookmarkIndex, BookmarkNote, NoteTarget};
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The open vault and its index (any thread reads it: writes happen off
/// the UI thread).
static CURRENT: Mutex<Option<(PathBuf, Arc<BookmarkIndex>)>> = Mutex::new(None);

thread_local! {
    /// The feed's subscription to the vault index (main thread).
    static FEED: std::cell::RefCell<Option<Subscription>> = const { std::cell::RefCell::new(None) };
}

fn current() -> Option<(PathBuf, Arc<BookmarkIndex>)> {
    CURRENT.lock().unwrap().clone()
}

/// The index for the open vault, if one is open.
pub fn index() -> Option<Arc<BookmarkIndex>> {
    current().map(|(_, index)| index)
}

/// The open vault's root.
pub fn root() -> Option<PathBuf> {
    current().map(|(root, _)| root)
}

/// Where bookmark notes are written, for importers and the star.
pub fn target() -> Option<NoteTarget> {
    current().map(|(root, index)| NoteTarget::new(&root, index))
}

/// Starts (or moves to) the index of `root`. Call when a vault opens.
pub fn open_vault(root: &Path, cx: &mut App) {
    if current().is_some_and(|(open, _)| open == root) {
        return;
    }
    let index = Arc::new(BookmarkIndex::new(root));
    let service = crate::index::IndexService::of(root, cx);
    let (fed, feed_root) = (index.clone(), root.to_owned());
    let migrated = Arc::new(std::sync::atomic::AtomicBool::new(false));
    // Every note once (now if the vault index has scanned, else with its
    // first scan), then what each change names.
    let feed = move |vault: vault_index::VaultIndex, change: Option<Arc<vault_index::Change>>, cx: &mut App| {
        let (fed, root, migrated) = (fed.clone(), feed_root.clone(), migrated.clone());
        cx.background_executor()
            .spawn(async move {
                let (changed, removed, all) = match &change {
                    Some(change) if !change.initial => (change.changed.clone(), change.removed.clone(), false),
                    _ => (vault.note_paths().as_ref().clone(), Vec::new(), true),
                };
                if changed.is_empty() && removed.is_empty() && !all {
                    return;
                }
                let parsed: Vec<(String, Option<BookmarkNote>)> = changed
                    .into_iter()
                    .map(|path| {
                        let bookmark = vault.note(&path).and_then(|n| browser_data::bookmark_notes::parse_note(&path, &n.header));
                        (path, bookmark)
                    })
                    .collect();
                let any = fed.notes_parsed(&parsed, &removed);
                log::debug!("bookmarks: {} notes changed, {} gone", parsed.len(), removed.len());
                if all && !fed.ready() {
                    fed.set_ready();
                    log::info!("bookmarks: {} bookmark notes in {} notes", fed.all().len(), parsed.len());
                }
                if fed.ready() && !migrated.swap(true, std::sync::atomic::Ordering::AcqRel) {
                    migrate_legacy(&root, fed.clone());
                    tag_existing(&root, fed.clone());
                }
                if any || all {
                    sync_store(&fed);
                }
            })
            .detach();
    };
    let vault = service.read(cx).index.0.clone();
    if vault.ready() {
        feed(vault, None, cx);
    }
    let subscription = cx.subscribe(&service, move |service, change: &Arc<vault_index::Change>, cx| {
        let vault = service.read(cx).index.0.clone();
        feed(vault, Some(change.clone()), cx);
    });
    *CURRENT.lock().unwrap() = Some((root.to_owned(), index));
    FEED.with(|feed| *feed.borrow_mut() = Some(subscription));
}

/// The store's copy follows the index (on the writer thread).
fn sync_store(index: &Arc<BookmarkIndex>) {
    let refs: Vec<browser_data::bookmarks::BookmarkRef> = index.all().iter().map(Into::into).collect();
    super::submit(move |store| match store.sync_bookmarks(&refs) {
        Ok(0) => {}
        Ok(changed) => log::info!("bookmarks: {changed} addresses synced for suggestions"),
        Err(error) => log::warn!("bookmarks: {error}"),
    });
}

/// Writes the retired bookmark tree (schema 1) into the vault, once.
fn migrate_legacy(root: &Path, index: Arc<BookmarkIndex>) {
    let target = NoteTarget::new(root, index);
    super::submit(move |store| {
        let tree = match store.legacy_bookmarks() {
            Ok(Some(tree)) => tree,
            Ok(None) => return,
            Err(error) => return log::warn!("bookmarks: the old bookmarks can't be read: {error}"),
        };
        match browser_data::bookmark_notes::write_tree(store, &target, None, &tree, &|_| true) {
            Ok(written) => {
                log::info!(
                    "bookmarks: {} old bookmarks written as notes in {} ({} already had notes)",
                    written.added,
                    target.folder,
                    written.existing
                );
                if let Err(error) = store.retire_legacy_bookmarks() {
                    log::warn!("bookmarks: {error}");
                }
            }
            Err(error) => log::warn!("bookmarks: writing the old bookmarks as notes: {error}"),
        }
    });
}

/// Gives the bookmark notes in the bookmarks folder made before October
/// 20, 2026 the bookmark tag (`bookmark_notes::TAG`), once per vault (the
/// store remembers; a tag taken off later stays off). Notes elsewhere that
/// have a `url` count as bookmarks too but are the user's own and keep
/// their tags.
fn tag_existing(root: &Path, index: Arc<BookmarkIndex>) {
    use browser_data::bookmark_notes::{TAG, add_tag, bookmarks_folder};
    let root = root.to_owned();
    super::submit(move |store| {
        let key = format!("bookmark-tag-added:{}", root.display());
        if store.setting(&key).ok().flatten().is_some() {
            return;
        }
        let folder = bookmarks_folder(&root).trim_matches('/').to_owned();
        let prefix = if folder.is_empty() { String::new() } else { format!("{folder}/") };
        let (mut written, mut failed) = (Vec::new(), 0);
        for note in index.all() {
            if !note.path.starts_with(&prefix) || note.tags.iter().any(|t| t == TAG) {
                continue;
            }
            let full = root.join(&note.path);
            let result = std::fs::read_to_string(&full).map_err(|e| e.to_string()).and_then(|text| match add_tag(&text) {
                None => Ok(false),
                Some(edited) => {
                    // Through a temporary file, so the note is never half written.
                    let temporary = full.with_extension("md.tmp");
                    std::fs::write(&temporary, edited?).map_err(|e| e.to_string())?;
                    std::fs::rename(&temporary, &full).map_err(|e| e.to_string())?;
                    Ok(true)
                }
            });
            match result {
                Ok(true) => written.push(note.path.clone()),
                Ok(false) => {}
                Err(error) => {
                    failed += 1;
                    log::warn!("bookmarks: tagging {}: {error}", note.path);
                }
            }
        }
        log::info!("bookmarks: {} notes in {folder} tagged {TAG} ({failed} failed)", written.len());
        // Tried again at the next launch while any failed.
        if failed == 0
            && let Err(error) = store.set_setting(&key, "1")
        {
            log::warn!("bookmarks: {error}");
        }
        touched(&written);
    });
}

/// Notes the app just wrote, moved or removed: the index reads them now,
/// and the vault index looks at them too.
pub fn touched(paths: &[String]) {
    if let Some(root) = root() {
        crate::index::of(&root).touched(paths.iter().cloned());
    }
    if let Some(index) = index()
        && index.refresh_paths(paths)
    {
        sync_store(&index);
    }
}

/// The Files explorer moved or removed notes.
pub fn files_changed(moved: &[(String, String)], removed: &[String]) {
    let mut paths: Vec<String> = removed.to_vec();
    for (from, to) in moved {
        paths.push(from.clone());
        paths.push(to.clone());
    }
    // A moved folder: every note it held.
    if let (Some(index), true) = (index(), !moved.is_empty()) {
        for note in index.all() {
            if moved.iter().any(|(from, _)| note.path.starts_with(&format!("{from}/"))) {
                paths.push(note.path.clone());
            }
        }
        if let Some(root) = root() {
            for (_, to) in moved {
                collect_notes(&root, to, &mut paths);
            }
        }
    }
    touched(&paths);
}

/// The Markdown notes in a folder (vault-relative), recursively.
fn collect_notes(root: &Path, folder: &str, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(root.join(folder)) else { return };
    for entry in entries.flatten() {
        let path = format!("{folder}/{}", entry.file_name().to_string_lossy());
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => collect_notes(root, &path, out),
            Ok(_) if path.to_lowercase().ends_with(".md") => out.push(path),
            _ => {}
        }
    }
}

/// A bookmark note for `url` in the bookmarks folder (the star). Its
/// properties are a new note's (`date`, `tags`, `aliases`, `related` to
/// today's daily note) with `url` first. Returns the note.
pub fn create(url: &str, title: &str) -> Result<BookmarkNote, String> {
    let target = target().ok_or("No vault is open.")?;
    let today = chrono::Local::now().date_naive();
    let daily = vault_ops::creation::workspace_settings(&target.root).ok().map(|s| s.periodic_notes.daily().clone());
    let related = note_model::creation::properties::daily_note_link(daily.as_ref(), today);
    let date = today.format("%Y-%m-%d").to_string();
    let note = browser_data::bookmark_notes::NewNote { title, url, tags: &[], date: &date, related: Some(&related) };
    let path = browser_data::bookmark_notes::write_note(&target.root, &target.folder, &note).map_err(|e| e.to_string())?;
    touched(std::slice::from_ref(&path));
    target.index.notes_for(url).into_iter().find(|n| n.path == path).ok_or_else(|| "The note wasn't readable after writing it.".into())
}

/// Runs a file operation on the shared history (blocking; call off the UI
/// thread). Moved and removed notes reach the index at once.
pub fn run_operation(root: &Path, request: vault_ops::Request) -> Result<vault_ops::Outcome, String> {
    let ops = crate::explorer::operations(root);
    let outcome = ops.lock().map_err(|_| "The file history is unavailable.".to_owned())?.run(&request)?;
    let index = crate::index::of(root);
    index.moved(&outcome.moved);
    index.touched(outcome.written.iter().cloned());
    files_changed(&outcome.moved, &outcome.removed);
    Ok(outcome)
}

/// Edits a bookmark note: its tags (rewriting just the property), then its
/// name and folder (a move, which rewrites links). Blocking; off the UI
/// thread. Returns the note's path afterwards.
pub fn edit(root: &Path, note: &BookmarkNote, title: &str, folder: &str, tags: &[String]) -> Result<String, String> {
    let mut path = note.path.clone();
    if tags != note.tags.as_slice() {
        let full = root.join(&path);
        let text = std::fs::read_to_string(&full).map_err(|e| e.to_string())?;
        let edited = browser_data::bookmark_notes::set_tags(&text, tags)?;
        // Through a temporary file, so the note is never half written.
        let temporary = full.with_extension("md.tmp");
        std::fs::write(&temporary, edited).map_err(|e| e.to_string())?;
        std::fs::rename(&temporary, &full).map_err(|e| e.to_string())?;
        touched(std::slice::from_ref(&path));
    }
    let name = format!("{}.md", browser_data::bookmark_notes::file_title(title, &note.url));
    let current_name = path.rsplit('/').next().unwrap_or(&path).to_owned();
    let folder = folder.trim_matches('/');
    if folder != note.folder() {
        std::fs::create_dir_all(root.join(folder)).map_err(|e| e.to_string())?;
        let outcome = run_operation(root, vault_ops::Request::new(vault_ops::Kind::Move, vec![path.clone()], folder, None))?;
        if let Some((_, to)) = outcome.moved.first() {
            path = to.clone();
        }
    }
    if name != current_name {
        let parent = path.rsplit_once('/').map_or("", |(p, _)| p).to_owned();
        let outcome = run_operation(root, vault_ops::Request::new(vault_ops::Kind::Move, vec![path.clone()], parent, Some(name)))?;
        if let Some((_, to)) = outcome.moved.first() {
            path = to.clone();
        }
    }
    Ok(path)
}

/// Moves bookmark notes to the Trash (un-starring), undoable from Files.
/// Blocking; off the UI thread.
pub fn trash(root: &Path, paths: Vec<String>) -> Result<(), String> {
    run_operation(root, vault_ops::Request::new(vault_ops::Kind::Delete, paths, "", None)).map(|_| ())
}

/// Whether a note has text of its own beyond its properties (worth a
/// confirmation before it goes to the Trash).
pub fn has_body(root: &Path, path: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(root.join(path)) else { return false };
    let body = match note_model::frontmatter::inspect_frontmatter(&text) {
        note_model::frontmatter::Frontmatter::Valid { .. } => text.splitn(3, "---").nth(2).unwrap_or("").to_owned(),
        _ => text,
    };
    !body.trim().is_empty()
}

/// The vault's folders under the bookmarks folder (vault-relative, the
/// folder itself first), for the editor's folder choice.
pub fn folders(root: &Path) -> Vec<String> {
    let base = browser_data::bookmark_notes::bookmarks_folder(root);
    let mut out = vec![base.clone()];
    fn walk(root: &Path, folder: &str, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(root.join(folder)) else { return };
        let mut names: Vec<String> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| !n.starts_with('.'))
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        for name in names {
            let path = format!("{folder}/{name}");
            out.push(path.clone());
            walk(root, &path, out);
        }
    }
    walk(root, &base, &mut out);
    out
}

/// Serialises the app's bookmark writes (the star's create and edit).
pub fn write_lock() -> &'static Mutex<()> {
    static LOCK: Mutex<()> = Mutex::new(());
    &LOCK
}
