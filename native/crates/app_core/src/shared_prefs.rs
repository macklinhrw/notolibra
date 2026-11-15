//! Bookmarks and recent files, stored where the Electron app stores them so
//! both apps share them: `localStorage['explorer:<vault root>']`, the JSON
//! `{ expanded, bookmarks, recent, sort }` that `src/explorer/preferences.tsx`
//! writes and `readSettings` reads (`src/explorer/model.ts`; at most 30
//! recent files).
//!
//! - **Reading (always):** the Electron app's `localStorage` database
//!   (`leveldb`) is read without its lock whenever a pane asks (every few
//!   seconds while Bookmarks or Recent files is open), so the Electron app's
//!   lists seed this app's and its later changes appear here.
//! - **This app's changes** are operations (bookmark added or removed, file
//!   opened, files moved or deleted) kept in the support folder
//!   (`explorer-prefs/<hash>.json`, beside the explorer state) and replayed
//!   over the Electron value on every read, so they survive both apps'
//!   changes and restarts.
//! - **Read only by default.** Writing the Electron profile is a change to
//!   another app's data that is hard to undo, so it happens only with
//!   Settings → Files & links → "Share bookmarks and recent files with the
//!   Electron app" on (`electron-sharing.json` in the support folder, off
//!   by default). Then, while the Electron app is closed, the operations are
//!   applied to its current value and written (`leveldb::write`), after the
//!   database is copied to `electron-local-storage-backup/`; `expanded` and
//!   `sort` are left as the Electron app has them.
//! - **Verification runs** never touch the real Electron profile: they read
//!   only `NOTOLIBRA_ELECTRON_STORAGE` when it is set, and write only a
//!   scratch database under `/tmp`.

use crate::leveldb;
use gpui_kit::*;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The most recent files kept (`slice(0, 30)`).
pub const RECENT_LIMIT: usize = 30;

/// One change, replayable on any base value.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Bookmark(String, bool),
    Visit(String),
    Moved(String, String),
    Removed(String),
}

impl Op {
    fn to_json(&self) -> Value {
        match self {
            Op::Bookmark(path, on) => json!({ "op": "bookmark", "path": path, "on": on }),
            Op::Visit(path) => json!({ "op": "visit", "path": path }),
            Op::Moved(from, to) => json!({ "op": "moved", "from": from, "to": to }),
            Op::Removed(path) => json!({ "op": "removed", "path": path }),
        }
    }

    fn from_json(value: &Value) -> Option<Op> {
        let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
        Some(match value.get("op")?.as_str()? {
            "bookmark" => Op::Bookmark(text("path")?, value.get("on")?.as_bool()?),
            "visit" => Op::Visit(text("path")?),
            "moved" => Op::Moved(text("from")?, text("to")?),
            "removed" => Op::Removed(text("path")?),
            _ => return None,
        })
    }
}

/// The two lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Saved {
    pub bookmarks: Vec<String>,
    pub recent: Vec<String>,
}

/// `path` or below `path/`, rebased onto `to`.
fn remap(path: &str, from: &str, to: &str) -> Option<String> {
    if path == from {
        Some(to.to_owned())
    } else {
        path.strip_prefix(from).filter(|rest| rest.starts_with('/')).map(|rest| format!("{to}{rest}"))
    }
}

fn within(path: &str, folder: &str) -> bool {
    path == folder || path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
}

impl Saved {
    /// `readSettings`' lists from the stored JSON (non-strings dropped).
    pub fn parse(value: Option<&str>) -> Saved {
        let parsed: Option<Value> = value.and_then(|v| serde_json::from_str(v).ok());
        let strings = |key: &str| -> Vec<String> {
            parsed
                .as_ref()
                .and_then(|v| v.get(key))
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|i| i.as_str().map(str::to_owned)).collect())
                .unwrap_or_default()
        };
        let mut recent = strings("recent");
        recent.truncate(RECENT_LIMIT);
        Saved { bookmarks: strings("bookmarks"), recent }
    }

    pub fn apply(&mut self, op: &Op) {
        match op {
            Op::Bookmark(path, true) => {
                if !self.bookmarks.contains(path) {
                    self.bookmarks.push(path.clone());
                }
            }
            Op::Bookmark(path, false) => self.bookmarks.retain(|p| p != path),
            Op::Visit(path) => {
                self.recent.retain(|p| p != path);
                self.recent.insert(0, path.clone());
                self.recent.truncate(RECENT_LIMIT);
            }
            Op::Moved(from, to) => {
                for list in [&mut self.bookmarks, &mut self.recent] {
                    for path in list.iter_mut() {
                        if let Some(moved) = remap(path, from, to) {
                            *path = moved;
                        }
                    }
                    let mut seen = std::collections::HashSet::new();
                    list.retain(|p| seen.insert(p.clone()));
                }
            }
            Op::Removed(gone) => {
                self.bookmarks.retain(|p| !within(p, gone));
                self.recent.retain(|p| !within(p, gone));
            }
        }
    }

    /// The Electron value with these lists, its other keys kept.
    fn merged_into(&self, electron: Option<&str>) -> String {
        let mut object =
            electron.and_then(|v| serde_json::from_str::<Value>(v).ok()).and_then(|v| v.as_object().cloned()).unwrap_or_else(|| {
                let mut map = serde_json::Map::new();
                map.insert("expanded".into(), json!([]));
                map
            });
        object.insert("bookmarks".into(), json!(self.bookmarks));
        object.insert("recent".into(), json!(self.recent));
        if !object.contains_key("sort") {
            object.insert("sort".into(), json!("name-asc"));
        }
        Value::Object(object).to_string()
    }
}

/// One vault's lists and where they live.
struct VaultPrefs {
    /// The `localStorage` key, `explorer:<root>`.
    key: String,
    mirror: Option<PathBuf>,
    electron: Option<PathBuf>,
    backup: Option<PathBuf>,
    saved: Saved,
    /// The Electron value's sequence number when last read or written.
    sequence: u64,
    pending: Vec<Op>,
    /// A read or write of the Electron database is running.
    busy: bool,
}

impl VaultPrefs {
    fn load(root: &Path) -> VaultPrefs {
        let canonical = root.canonicalize().unwrap_or_else(|_| root.to_owned());
        let key = format!("explorer:{}", canonical.to_string_lossy());
        let support = crate::vaults::support_dir().map(Path::to_owned);
        let mirror = support.as_ref().map(|dir| {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            canonical.hash(&mut hasher);
            dir.join("explorer-prefs").join(format!("{:016x}.json", hasher.finish()))
        });
        let electron = electron_storage();
        let backup = support.map(|dir| dir.join("electron-local-storage-backup"));
        let mut prefs =
            VaultPrefs { key, mirror, electron, backup, saved: Saved::default(), sequence: 0, pending: Vec::new(), busy: false };
        if let Some(text) = prefs.mirror.as_ref().and_then(|m| std::fs::read_to_string(m).ok())
            && let Ok(value) = serde_json::from_str::<Value>(&text)
        {
            prefs.saved = Saved::parse(Some(&text));
            prefs.sequence = value.get("electronSequence").and_then(Value::as_u64).unwrap_or(0);
            prefs.pending =
                value.get("pending").and_then(Value::as_array).map(|a| a.iter().filter_map(Op::from_json).collect()).unwrap_or_default();
        }
        prefs
    }

    fn save_mirror(&self) {
        let Some(file) = &self.mirror else { return };
        let value = json!({
            "version": 1,
            "bookmarks": self.saved.bookmarks,
            "recent": self.saved.recent,
            "electronSequence": self.sequence,
            "pending": self.pending.iter().map(Op::to_json).collect::<Vec<_>>(),
        });
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let temporary = file.with_extension("json.tmp");
        if std::fs::write(&temporary, value.to_string()).is_ok() {
            let _ = std::fs::rename(&temporary, file);
        }
    }
}

/// The Electron app's `localStorage` folder, unless this is a verification
/// run without `NOTOLIBRA_ELECTRON_STORAGE`.
fn electron_storage() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("NOTOLIBRA_ELECTRON_STORAGE") {
        return Some(PathBuf::from(dir));
    }
    if std::env::var_os("NOTOLIBRA_CAPTURE").is_some() || cfg!(test) {
        return None;
    }
    let home = std::env::var_os("HOME")?;
    let dir = PathBuf::from(home).join("Library/Application Support/Second Brain/Local Storage/leveldb");
    dir.join("CURRENT").is_file().then_some(dir)
}

/// The opt-in switch's file in the support folder.
const SHARING: &str = "electron-sharing.json";

static WRITE_BACK: std::sync::OnceLock<std::sync::atomic::AtomicBool> = std::sync::OnceLock::new();

fn write_back_flag() -> &'static std::sync::atomic::AtomicBool {
    WRITE_BACK.get_or_init(|| {
        let on = crate::vaults::support_dir()
            .and_then(|dir| std::fs::read_to_string(dir.join(SHARING)).ok())
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|value| value.get("writeBack").and_then(Value::as_bool))
            .unwrap_or(false);
        std::sync::atomic::AtomicBool::new(on)
    })
}

/// Whether this app writes its changes into the Electron app's storage
/// (Settings → Files & links; off by default).
pub fn write_back_enabled() -> bool {
    write_back_flag().load(std::sync::atomic::Ordering::Relaxed)
}

/// Switches writing back on or off (saved app-wide), then syncs every vault
/// seen, so turning it on writes the changes kept so far.
pub fn set_write_back(on: bool, cx: &mut App) {
    write_back_flag().store(on, std::sync::atomic::Ordering::Relaxed);
    if let Some(dir) = crate::vaults::support_dir() {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(dir.join(SHARING), json!({ "version": 1, "writeBack": on }).to_string());
    }
    log::info!("prefs: writing back to the Electron app {}", if on { "on" } else { "off" });
    if cx.has_global::<Prefs>() {
        let roots: Vec<PathBuf> = cx.global::<Prefs>().vaults.borrow().keys().cloned().collect();
        for root in roots {
            sync(&root, cx);
        }
    }
}

/// Whether `dir` may be written: verification runs write only a scratch
/// database under `/tmp`, never a real profile.
fn writable(dir: &Path) -> bool {
    if std::env::var_os("NOTOLIBRA_CAPTURE").is_some() || cfg!(test) {
        let text = dir.to_string_lossy();
        return text.starts_with("/tmp/") || text.starts_with("/private/tmp/");
    }
    true
}

/// Keeps the operation log bounded while nothing takes it: only the last
/// visits matter, and a bookmark operation replaced by a later one for the
/// same path (with no move or deletion between) changes nothing.
pub fn compact(ops: &mut Vec<Op>) {
    if ops.len() <= 200 {
        return;
    }
    let mut keep = vec![true; ops.len()];
    let mut visits = 0;
    // Per path, from the end: the last operation, and when it adds, the
    // removal before it (so the bookmark lands last, as replaying all does).
    // `true` while that removal is still wanted.
    let mut later_bookmark: HashMap<String, bool> = HashMap::new();
    for i in (0..ops.len()).rev() {
        match &ops[i] {
            Op::Visit(_) => {
                visits += 1;
                keep[i] = visits <= RECENT_LIMIT;
            }
            Op::Bookmark(path, on) => match later_bookmark.get_mut(path) {
                None => {
                    later_bookmark.insert(path.clone(), *on);
                }
                Some(wanted) if *wanted && !*on => *wanted = false,
                Some(_) => keep[i] = false,
            },
            Op::Moved(..) | Op::Removed(_) => later_bookmark.clear(),
        }
    }
    let mut index = 0;
    ops.retain(|_| {
        index += 1;
        keep[index - 1]
    });
}

/// The lists of every vault seen, as a global the panes observe. The
/// vaults sit behind a `RefCell`: reading or bookkeeping doesn't count as a
/// change to the global (gpui notifies its observers on every mutable
/// access); only a change to a list bumps `revision` through `global_mut`.
#[derive(Default)]
pub struct Prefs {
    vaults: std::rc::Rc<std::cell::RefCell<HashMap<PathBuf, VaultPrefs>>>,
    /// Bumped on every change to a list, for observers.
    pub revision: u64,
}

impl Global for Prefs {}

fn vaults(root: &Path, cx: &mut App) -> std::rc::Rc<std::cell::RefCell<HashMap<PathBuf, VaultPrefs>>> {
    if !cx.has_global::<Prefs>() {
        cx.set_global(Prefs::default());
    }
    let vaults = cx.global::<Prefs>().vaults.clone();
    if !vaults.borrow().contains_key(root) {
        let loaded = VaultPrefs::load(root);
        vaults.borrow_mut().insert(root.to_owned(), loaded);
    }
    vaults
}

fn changed(cx: &mut App) {
    cx.global_mut::<Prefs>().revision += 1;
}

/// A vault's lists.
pub fn saved(root: &Path, cx: &mut App) -> Saved {
    vaults(root, cx).borrow()[root].saved.clone()
}

pub fn is_bookmarked(root: &Path, path: &str, cx: &mut App) -> bool {
    saved(root, cx).bookmarks.iter().any(|p| p == path)
}

/// Applies a change and passes it on to the Electron app.
pub fn change(root: &Path, op: Op, cx: &mut App) {
    let all = vaults(root, cx);
    {
        let mut all = all.borrow_mut();
        let vault = all.get_mut(root).unwrap();
        let before = vault.saved.clone();
        vault.saved.apply(&op);
        if vault.saved == before {
            return;
        }
        log::debug!("prefs: {op:?}");
        // Operations are kept only for an Electron database to take.
        if vault.electron.is_some() {
            vault.pending.push(op);
            compact(&mut vault.pending);
        }
        vault.save_mirror();
    }
    changed(cx);
    sync(root, cx);
}

/// `bookmark(path)`: adds or removes a bookmark.
pub fn toggle_bookmark(root: &Path, path: &str, cx: &mut App) {
    let on = !is_bookmarked(root, path, cx);
    change(root, Op::Bookmark(path.to_owned(), on), cx);
}

/// A file was opened (the explorer's `selected` changing).
pub fn visit(root: &Path, path: &str, cx: &mut App) {
    change(root, Op::Visit(path.to_owned()), cx);
}

/// Files the app moved or deleted.
pub fn files_changed(root: &Path, moved: &[(String, String)], removed: &[String], cx: &mut App) {
    for (from, to) in moved {
        change(root, Op::Moved(from.clone(), to.clone()), cx);
    }
    for gone in removed {
        change(root, Op::Removed(gone.clone()), cx);
    }
}

/// Reads the Electron value (off the main thread) and replays this app's
/// changes over it; with writing back on, writes them there while its app
/// is closed.
pub fn sync(root: &Path, cx: &mut App) {
    let all = vaults(root, cx);
    let (electron, key, pending, sequence, backup) = {
        let mut all = all.borrow_mut();
        let vault = all.get_mut(root).unwrap();
        let Some(electron) = vault.electron.clone() else { return };
        if vault.busy {
            return;
        }
        vault.busy = true;
        (electron, vault.key.clone(), vault.pending.clone(), vault.sequence, vault.backup.clone())
    };
    let root = root.to_owned();
    let write_back = write_back_enabled() && writable(&electron);
    let task = cx.background_executor().spawn(async move {
        let current = leveldb::read(&electron, &key);
        let (seen, value) = match &current {
            Some((sequence, value)) => (*sequence, value.clone()),
            None => (0, None),
        };
        let changed = seen > sequence;
        let mut saved = Saved::parse(value.as_deref());
        for op in &pending {
            saved.apply(op);
        }
        let mut written = None;
        if write_back && !pending.is_empty() {
            let text = saved.merged_into(value.as_deref());
            match leveldb::write(&electron, &key, &text, backup.as_deref()) {
                Ok(sequence) => written = Some(sequence),
                Err(error) => log::debug!("bookmarks: kept for the Electron app ({error})"),
            }
        }
        (changed, seen, saved, written, pending.len())
    });
    cx.spawn(async move |cx| {
        let (changed_there, seen, saved, written, applied) = task.await;
        let _ = cx.update(|cx| {
            let dirty = {
                let mut all = all.borrow_mut();
                let Some(vault) = all.get_mut(&root) else { return };
                vault.busy = false;
                if !changed_there && written.is_none() {
                    log::debug!("prefs: nothing to sync ({} pending)", vault.pending.len());
                    return;
                }
                // Operations added while this ran stay pending on top.
                let later: Vec<Op> = vault.pending.split_off(applied.min(vault.pending.len()));
                let mut next = saved;
                for op in &later {
                    next.apply(op);
                }
                if written.is_some() {
                    vault.pending = later;
                } else {
                    vault.pending.extend(later);
                }
                vault.sequence = written.unwrap_or(seen).max(seen);
                let dirty = vault.saved != next;
                log::debug!("prefs: synced (electron changed {changed_there}, wrote {written:?}), {} pending", vault.pending.len());
                vault.saved = next;
                vault.save_mirror();
                (dirty, written.is_some() && !vault.pending.is_empty())
            };
            if dirty.0 {
                changed(cx);
            }
            // Operations made while this ran go next.
            if dirty.1 {
                sync(&root, cx);
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would replace the standard one.
    use super::{Op, RECENT_LIMIT, Saved, compact, remap, writable};
    use serde_json::{Value, json};

    #[test]
    fn operations_replay_on_any_base() {
        let mut saved = Saved::parse(Some(r#"{"expanded":["a"],"bookmarks":["A.md","Folder"],"recent":["B.md",3],"sort":"name-asc"}"#));
        assert_eq!(saved, Saved { bookmarks: vec!["A.md".into(), "Folder".into()], recent: vec!["B.md".into()] });
        saved.apply(&Op::Bookmark("C.md".into(), true));
        saved.apply(&Op::Bookmark("A.md".into(), false));
        saved.apply(&Op::Visit("A.md".into()));
        saved.apply(&Op::Visit("B.md".into()));
        assert_eq!(saved.recent, ["B.md", "A.md"]);
        saved.apply(&Op::Moved("Folder".into(), "Renamed".into()));
        assert_eq!(saved.bookmarks, ["Renamed", "C.md"]);
        saved.apply(&Op::Removed("Renamed".into()));
        assert_eq!(saved.bookmarks, ["C.md"]);
        for i in 0..40 {
            saved.apply(&Op::Visit(format!("{i}.md")));
        }
        assert_eq!(saved.recent.len(), RECENT_LIMIT);
        assert_eq!(saved.recent[0], "39.md");
        for op in [Op::Bookmark("x".into(), true), Op::Visit("y".into()), Op::Moved("a".into(), "b".into()), Op::Removed("z".into())] {
            assert_eq!(Op::from_json(&op.to_json()), Some(op));
        }
    }

    #[test]
    fn compacting_keeps_what_replay_gives() {
        let mut ops: Vec<Op> = Vec::new();
        for i in 0..150 {
            ops.push(Op::Visit(format!("{}.md", i % 40)));
            ops.push(Op::Bookmark(format!("{}.md", i % 7), i % 2 == 0));
        }
        ops.push(Op::Moved("3.md".into(), "Moved.md".into()));
        ops.push(Op::Bookmark("Moved.md".into(), true));
        let base = Saved::parse(Some(r#"{"bookmarks":["Kept.md","1.md"],"recent":["Old.md"]}"#));
        let replay = |ops: &[Op]| {
            let mut saved = base.clone();
            ops.iter().for_each(|op| saved.apply(op));
            saved
        };
        let full = replay(&ops);
        let mut compacted = ops.clone();
        compact(&mut compacted);
        assert!(compacted.len() < 70, "{}", compacted.len());
        assert_eq!(replay(&compacted), full);
    }

    #[test]
    fn test_runs_write_only_under_tmp() {
        assert!(writable(std::path::Path::new("/tmp/notolibra-tools-electron-1/leveldb")));
        assert!(!writable(std::path::Path::new("/Users/someone/Library/Application Support/Second Brain/Local Storage/leveldb")));
    }

    #[test]
    fn writes_keep_the_electron_values_other_keys() {
        let saved = Saved { bookmarks: vec!["N.md".into()], recent: vec![] };
        let merged: Value =
            serde_json::from_str(&saved.merged_into(Some(r#"{"expanded":["x"],"bookmarks":[],"recent":["old"],"sort":"modified-desc"}"#)))
                .unwrap();
        assert_eq!(merged, json!({ "expanded": ["x"], "bookmarks": ["N.md"], "recent": [], "sort": "modified-desc" }));
        let fresh: Value = serde_json::from_str(&saved.merged_into(None)).unwrap();
        assert_eq!(fresh, json!({ "expanded": [], "bookmarks": ["N.md"], "recent": [], "sort": "name-asc" }));
        assert_eq!(remap("Folder/Note.md", "Folder", "New"), Some("New/Note.md".into()));
        assert_eq!(remap("Folders/Note.md", "Folder", "New"), None);
    }
}
