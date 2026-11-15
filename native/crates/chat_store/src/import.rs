//! The one-time import of Electron's chats (Macklin, October 19, 2026;
//! docs/native-chat.md, D5).
//!
//! Electron keeps `<userData>/chats/<vault key>/<id>.json` and
//! `images/<id>/`. Each thread is decoded as Electron reads it
//! (`parseStoredThread`: its schema, the vault check, the de-duplication of
//! doubled Claude replies), written as a native snapshot, and its images
//! copied. Electron's files are only ever opened for reading. A thread
//! already in the native store is never overwritten, so running the import
//! again changes nothing; the ledger records what each run saw.

use crate::{ThreadStore, file_id, vault_key, write_file};
use chat_model::ThreadRecord;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Electron's chat folder for a vault under its app data folder
/// (`~/Library/Application Support/Second Brain`).
pub fn electron_folder(user_data: &Path, vault: &str) -> PathBuf {
    user_data.join("chats").join(vault_key(vault))
}

/// Electron's app data folder on this Mac; `NOTOLIBRA_ELECTRON_DATA` overrides it.
pub fn electron_user_data() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("NOTOLIBRA_ELECTRON_DATA") {
        return Some(PathBuf::from(dir));
    }
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support/Second Brain"))
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportReport {
    pub imported: usize,
    /// Already in the native store (an earlier run, or a chat made here).
    pub existing: usize,
    /// Another vault's chat in this folder (Electron skips these too).
    pub other_vault: usize,
    /// Files Electron itself would skip: not JSON, or not its schema.
    pub unreadable: Vec<String>,
    pub images: usize,
    pub messages: usize,
    pub activities: usize,
    pub turns: usize,
    /// Doubled Claude replies dropped, as Electron drops them when reading.
    pub doubled: usize,
}

#[derive(Default, Serialize, Deserialize)]
struct Ledger {
    /// Source file name → sha256 of the bytes imported (or seen).
    files: BTreeMap<String, String>,
    runs: Vec<LedgerRun>,
}

#[derive(Serialize, Deserialize)]
struct LedgerRun {
    at: i64,
    source: String,
    imported: usize,
}

/// Decodes one Electron thread file as `parseStoredThread` would.
pub fn decode(bytes: &[u8]) -> Result<ThreadRecord, String> {
    let mut record: ThreadRecord = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    record.drop_doubled_replies();
    Ok(record)
}

/// Imports every chat in `source` (an Electron `chats/<vault key>` folder)
/// for the store's vault.
pub fn import(source: &Path, store: &ThreadStore) -> io::Result<ImportReport> {
    let mut report = ImportReport::default();
    let ledger_path = store.dir().join("import.json");
    let mut ledger: Ledger = fs::read(&ledger_path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let mut names: Vec<String> = match fs::read_dir(source) {
        Ok(entries) => {
            entries.flatten().filter_map(|e| e.file_name().to_str().map(str::to_owned)).filter(|n| n.ends_with(".json")).collect()
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(report),
        Err(e) => return Err(e),
    };
    names.sort();
    for name in names {
        let path = source.join(&name);
        let Ok(bytes) = fs::read(&path) else {
            report.unreadable.push(name);
            continue;
        };
        let hash: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        let mut record = match decode(&bytes) {
            Ok(record) => record,
            Err(error) => {
                log::warn!("chat import: {name}: {error}");
                report.unreadable.push(name);
                continue;
            }
        };
        if record.meta.vault != store.vault() {
            report.other_vault += 1;
            continue;
        }
        if store.exists(&record.meta.id) {
            report.existing += 1;
            ledger.files.entry(name).or_insert(hash);
            continue;
        }
        report.doubled += {
            let before =
                serde_json::from_slice::<serde_json::Value>(&bytes).ok().and_then(|v| v["messages"].as_array().map(Vec::len)).unwrap_or(0);
            before.saturating_sub(record.messages.len())
        };
        // Images first, so a stored chat never points at missing files.
        let images = source.join("images").join(file_id(&record.meta.id));
        if images.is_dir() {
            let target = store.images_dir(&record.meta.id);
            fs::create_dir_all(&target)?;
            for entry in fs::read_dir(&images)?.flatten() {
                if entry.file_type().is_ok_and(|t| t.is_file()) {
                    // APFS clones the file (std's copy uses fclonefileat where it can).
                    fs::copy(entry.path(), target.join(entry.file_name()))?;
                    report.images += 1;
                }
            }
        }
        // As Electron's `recover` would show it: running turns were cut off when it quit.
        record.recover("Second Brain closed before this reply finished.");
        report.messages += record.messages.len();
        report.activities += record.activities.len();
        report.turns += record.turns.len();
        store.snapshot(&record)?;
        report.imported += 1;
        ledger.files.insert(name, hash);
    }
    ledger.runs.push(LedgerRun {
        at: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0),
        source: source.to_string_lossy().into_owned(),
        imported: report.imported,
    });
    write_file(&ledger_path, &serde_json::to_vec_pretty(&ledger)?)?;
    Ok(report)
}

/// Whether this store has run an import before.
pub fn imported_before(store: &ThreadStore) -> bool {
    store.dir().join("import.json").exists()
}
