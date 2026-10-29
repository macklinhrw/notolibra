//! The applets launched from the launcher, most recently used first, so the
//! grid lists them first (Macklin, October 21, 2026: "on the applets tab,
//! we should sort by most recently used as its default view").
//!
//! The order is app-wide, kept in the support folder's `applets-used.json`
//! (`{"version": 1, "recent": [ids]}`). It is read once at startup and
//! written on a background thread after each launch, beside and renamed
//! into place. Verification runs keep it in their temporary profile or
//! `NOTOLIBRA_SUPPORT_DIR`, never the real one.

use gpui_kit::gpui::{App, Global};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FILE: &str = "applets-used.json";

/// The launched applets' ids, most recent first.
#[derive(Default)]
pub struct RecentApplets {
    ids: Vec<String>,
    /// Advanced by every launch; a write older than the last one written
    /// is skipped.
    sequence: u64,
}

impl Global for RecentApplets {}

/// The sequence of the last write, so writes finishing out of order keep
/// the newest.
static WRITTEN: Mutex<u64> = Mutex::new(0);

/// The ids saved in `support`, known applets only, without repeats.
pub fn read_in(support: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(support.join(FILE)) else { return Vec::new() };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new() };
    let mut ids: Vec<String> = Vec::new();
    for id in value.get("recent").and_then(|recent| recent.as_array()).into_iter().flatten().filter_map(|id| id.as_str()) {
        if super::applets::APPLETS.iter().any(|applet| applet.id == id) && !ids.iter().any(|known| known == id) {
            ids.push(id.to_owned());
        }
    }
    ids
}

pub fn write_in(support: &Path, ids: &[String]) -> Result<(), String> {
    std::fs::create_dir_all(support).map_err(|error| format!("Cannot save the recent applets: {error}"))?;
    let text = serde_json::json!({ "version": 1, "recent": ids }).to_string();
    let temporary = support.join(format!("{FILE}.tmp"));
    std::fs::write(&temporary, text).map_err(|error| format!("Cannot save the recent applets: {error}"))?;
    std::fs::rename(&temporary, support.join(FILE)).map_err(|error| format!("Cannot save the recent applets: {error}"))
}

/// Reads the saved order (once, at startup).
pub fn init(cx: &mut App) {
    let ids = crate::vaults::support_dir().map(read_in).unwrap_or_default();
    cx.set_global(RecentApplets { ids, sequence: 0 });
}

/// The launched applets' ids, most recent first.
pub fn ids(cx: &App) -> &[String] {
    cx.try_global::<RecentApplets>().map(|recent| recent.ids.as_slice()).unwrap_or_default()
}

/// Puts `id` first and saves the order.
pub fn used(id: &str, cx: &mut App) {
    if !cx.has_global::<RecentApplets>() {
        return;
    }
    let (ids, sequence) = {
        let recent = cx.global_mut::<RecentApplets>();
        recent.ids.retain(|known| known != id);
        recent.ids.insert(0, id.to_owned());
        recent.sequence += 1;
        (recent.ids.clone(), recent.sequence)
    };
    let Some(support) = crate::vaults::support_dir().map(PathBuf::from) else { return };
    cx.background_executor()
        .spawn(async move {
            let mut written = WRITTEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if *written > sequence {
                return;
            }
            if let Err(error) = write_in(&support, &ids) {
                log::warn!("launcher: {error}");
            }
            *written = sequence;
        })
        .detach();
}

/// Forgets the order, for verification runs (their support folder can
/// outlive a run).
pub fn clear_for_test(cx: &mut App) {
    if let Some(support) = crate::vaults::support_dir() {
        let _ = std::fs::remove_file(support.join(FILE));
    }
    if cx.has_global::<RecentApplets>() {
        cx.global_mut::<RecentApplets>().ids.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_reads_known_ids_in_order() {
        let dir = std::env::temp_dir().join(format!("notolibra-recent-applets-unit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(read_in(&dir).is_empty(), "nothing saved yet");
        write_in(&dir, &["tasks".into(), "search".into()]).unwrap();
        assert_eq!(read_in(&dir), ["tasks", "search"]);
        // Applets since removed, repeats and other values are dropped.
        std::fs::write(dir.join(FILE), r#"{"version":1,"recent":["gone","search",3,"tasks","search"]}"#).unwrap();
        assert_eq!(read_in(&dir), ["search", "tasks"]);
        std::fs::write(dir.join(FILE), "not json").unwrap();
        assert!(read_in(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
