//! Reading positions and reader preferences, kept as the Electron reader
//! keeps them (`position.ts`, `preferences.ts`) but in the native app's
//! support folder rather than Chromium's local storage:
//!
//! - `epub-positions.json`: `{ cfi, fraction, chapter, updated }` per book,
//!   keyed `JSON.stringify([root, path])` as the Electron key is. CFIs are
//!   the same, so a position read from either app opens the same passage.
//! - `epub-preferences.json`: one preference set per vault, keyed by its
//!   root. A change applies to every open reader at once (a gpui global the
//!   panes observe), as `epub-preferences-changed` does.
//!
//! Verification runs keep both in their temporary profile, through
//! `crate::vaults::support_dir`.

use epub::position::{PositionStore, SavedPosition};
use epub::preferences::ReaderPreferences;
use gpui_kit::{App, Global};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

fn support() -> PathBuf {
    crate::vaults::support_dir().map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir)
}

static POSITIONS: Mutex<Option<PositionStore>> = Mutex::new(None);

/// Counts saved positions, so the Books library knows when to read them again.
static REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn positions_revision() -> u64 {
    REVISION.load(std::sync::atomic::Ordering::Relaxed)
}

fn with_positions<T>(f: impl FnOnce(&mut PositionStore) -> T) -> T {
    let mut guard = POSITIONS.lock().unwrap();
    let store = guard.get_or_insert_with(|| PositionStore::load(&support().join("epub-positions.json")));
    f(store)
}

pub fn position(root: &Path, path: &str) -> Option<SavedPosition> {
    with_positions(|store| store.get(&root.to_string_lossy(), path))
}

/// Saves a position (with the time it was read) and writes the file.
pub fn save_position(root: &Path, path: &str, cfi: &str, fraction: f64, chapter: &str) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0., |d| d.as_millis() as f64);
    with_positions(|store| {
        store.set(&root.to_string_lossy(), path, cfi, fraction, chapter, now);
        REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if let Err(error) = store.save() {
            log::warn!("epub: saving the reading position: {error}");
        }
    });
}

/// The preferences of the open vault, as a global the reader panes observe.
#[derive(Clone, Debug, Default)]
pub struct Preferences {
    pub root: PathBuf,
    pub value: ReaderPreferences,
}

impl Global for Preferences {}

fn preferences_file() -> PathBuf {
    support().join("epub-preferences.json")
}

pub fn read_preferences(root: &Path) -> ReaderPreferences {
    let value = std::fs::read_to_string(preferences_file()).ok().and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
    match value.as_ref().and_then(|value| value.get(root.to_string_lossy().as_ref())) {
        Some(saved) => epub::preferences::sanitize(saved),
        None => ReaderPreferences::default(),
    }
}

/// The preferences for `root`, loading them on first use.
pub fn preferences(root: &Path, cx: &mut App) -> ReaderPreferences {
    if let Some(current) = cx.try_global::<Preferences>()
        && current.root == root
    {
        return current.value;
    }
    let value = read_preferences(root);
    cx.set_global(Preferences { root: root.to_path_buf(), value });
    value
}

/// Saves new preferences (`None` resets them) and tells every reader.
pub fn set_preferences(root: &Path, value: Option<ReaderPreferences>, cx: &mut App) {
    let value = value.unwrap_or_default();
    let file = preferences_file();
    let mut all = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    if !all.is_object() {
        all = serde_json::json!({});
    }
    all[root.to_string_lossy().as_ref()] = value.to_json();
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let temporary = file.with_extension("json.tmp");
    if std::fs::write(&temporary, serde_json::to_string_pretty(&all).unwrap_or_default())
        .and_then(|_| std::fs::rename(&temporary, &file))
        .is_err()
    {
        log::warn!("epub: preferences could not be saved; they apply for this session");
    }
    cx.set_global(Preferences { root: root.to_path_buf(), value });
}
