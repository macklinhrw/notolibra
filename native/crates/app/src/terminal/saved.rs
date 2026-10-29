//! Terminals across restarts (VS Code's persistent sessions; Zed restores
//! the folder only): each terminal's scrollback and screen, with their
//! colours, and its shell's working directory, kept in
//! `<support>/terminals/<terminalId>.json`. A reopened terminal shows them
//! again above a new shell started in that folder. The old processes don't
//! survive a restart.
//!
//! Written when the app quits, when another vault opens, and, so a crash
//! or a killed app loses little, 30 seconds after output at most. A
//! terminal's file goes when its tab closes (or its workspace is deleted).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    /// The shell's last working directory.
    pub cwd: Option<PathBuf>,
    pub columns: u16,
    pub lines: u16,
    /// Seconds since 1970.
    pub saved_at: u64,
    /// [`terminal_core::history`]'s bytes.
    pub screen: String,
}

/// One write at a time, so a periodic save that started first can't land
/// after the one made at quit.
static WRITING: Mutex<()> = Mutex::new(());

fn file(id: &str) -> Option<PathBuf> {
    // Ids are the app's own UUIDs; anything else never names a path.
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    Some(crate::vaults::support_dir()?.join("terminals").join(format!("{id}.json")))
}

pub fn load(id: &str) -> Option<Saved> {
    let text = std::fs::read_to_string(file(id)?).ok()?;
    serde_json::from_str(&text).map_err(|error| log::warn!("terminal: saved {id} unreadable: {error}")).ok()
}

/// Writes `saved` (through a temporary file, so a half-written one is never read).
pub fn write(id: &str, saved: &Saved) {
    let Some(path) = file(id) else { return };
    let _writing = WRITING.lock().unwrap();
    let result = (|| {
        std::fs::create_dir_all(path.parent().unwrap())?;
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, serde_json::to_vec(saved)?)?;
        std::fs::rename(&temporary, &path)
    })();
    if let Err(error) = result {
        log::warn!("terminal: saving {id}: {error}");
    }
}

/// The terminal is gone for good (its tab closed).
pub fn forget(id: &str) {
    let Some(path) = file(id) else { return };
    let _writing = WRITING.lock().unwrap();
    let _ = std::fs::remove_file(path);
}
