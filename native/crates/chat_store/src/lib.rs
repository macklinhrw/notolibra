//! The native Chat applet's store (docs/native-chat.md, D5).
//!
//! `<root>/chats/<sha256(vault root)[..16]>/`:
//! - `threads/<id>.json`: a snapshot, `{"format":1,"generation":n,"thread":{…}}`,
//!   the thread in Electron's schema (`chat_model::ThreadRecord`).
//! - `threads/<id>.journal`: JSON lines since that snapshot. The first line
//!   names the generation it extends; each other line is a
//!   `chat_model::JournalEntry`. A torn last line ends the replay.
//! - `index.json`: the list's summaries, so it opens without parsing chats.
//! - `images/<id>/`; `import.json`, the Electron import's ledger.
//!
//! Snapshots are written atomically (temp, fsync, rename) and only when the
//! journal has grown, so a long chat isn't rewritten at every turn.

mod atomic;
pub mod import;
pub mod notes;
pub mod schedules;
pub mod search;

pub use atomic::{Revision, WriteError, read_revision, write_atomic};

use chat_model::journal::{self, JournalEntry};
use chat_model::{ThreadRecord, ThreadSummary};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FORMAT: u32 = 1;

/// The folder name for a vault: Electron's `sha256(vault).hex.slice(0, 16)`.
pub fn vault_key(vault: &str) -> String {
    let digest = Sha256::digest(vault.as_bytes());
    digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// A thread id as a file name (Electron's `id.replace(/[^\w-]/g, '')`).
pub fn file_id(id: &str) -> String {
    id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect()
}

#[derive(Debug)]
pub enum StoreError {
    NotFound,
    Io(io::Error),
    /// The snapshot didn't decode.
    Damaged(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::NotFound => write!(f, "This chat no longer exists."),
            StoreError::Io(error) => write!(f, "{error}"),
            StoreError::Damaged(error) => write!(f, "This chat's file is damaged: {error}"),
        }
    }
}

impl From<io::Error> for StoreError {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::NotFound { StoreError::NotFound } else { StoreError::Io(error) }
    }
}

#[derive(Serialize, Deserialize)]
struct Snapshot<T> {
    format: u32,
    generation: u64,
    thread: T,
}

#[derive(Serialize, Deserialize)]
struct JournalHeader {
    generation: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct Index {
    format: u32,
    /// What the summaries carry: an index from before [`INDEX_VERSION`]
    /// is read again from the chats once.
    #[serde(default)]
    version: u32,
    threads: Vec<ThreadSummary>,
}

/// 2 (November 5, 2026): summaries carry the provider's session id (the Usage page).
const INDEX_VERSION: u32 = 2;

/// What the store knows about a thread's files.
#[derive(Clone, Copy, Default)]
struct Files {
    generation: u64,
    snapshot_len: u64,
    journal_len: u64,
}

pub struct ThreadStore {
    dir: PathBuf,
    vault: String,
    files: Mutex<HashMap<String, Files>>,
}

impl ThreadStore {
    /// The store for `vault` under `root` (the app's support folder).
    pub fn open(root: &Path, vault: &str) -> io::Result<ThreadStore> {
        let dir = root.join("chats").join(vault_key(vault));
        fs::create_dir_all(dir.join("threads"))?;
        Ok(ThreadStore { dir, vault: vault.to_owned(), files: Mutex::new(HashMap::new()) })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn vault(&self) -> &str {
        &self.vault
    }

    fn snapshot_path(&self, id: &str) -> PathBuf {
        self.dir.join("threads").join(format!("{}.json", file_id(id)))
    }

    fn journal_path(&self, id: &str) -> PathBuf {
        self.dir.join("threads").join(format!("{}.journal", file_id(id)))
    }

    pub fn images_dir(&self, id: &str) -> PathBuf {
        self.dir.join("images").join(file_id(id))
    }

    /// Where a chat's attached files are copied (beside its images).
    pub fn files_dir(&self, id: &str) -> PathBuf {
        self.files_root().join(file_id(id))
    }

    /// Every chat's attached files: the folder agents may read.
    pub fn files_root(&self) -> PathBuf {
        self.dir.join("files")
    }

    pub fn exists(&self, id: &str) -> bool {
        self.snapshot_path(id).exists()
    }

    /// Every stored thread id.
    pub fn ids(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(self.dir.join("threads")) else { return Vec::new() };
        let mut ids: Vec<String> = entries
            .flatten()
            .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".json")).map(str::to_owned))
            .filter(|n| !n.starts_with('.'))
            .collect();
        ids.sort();
        ids
    }

    /// The snapshot and journal replayed. Running turns are left as stored;
    /// the engine recovers them on insert.
    pub fn load(&self, id: &str) -> Result<ThreadRecord, StoreError> {
        let (record, files) = self.read_files(id)?;
        self.files.lock().unwrap().insert(id.to_owned(), files);
        Ok(record)
    }

    /// [`Self::load`] for a reader beside the writer (the search index): it
    /// leaves the store's own bookkeeping of the files alone.
    pub fn read(&self, id: &str) -> Result<ThreadRecord, StoreError> {
        self.read_files(id).map(|(record, _)| record)
    }

    /// When a chat's files last changed.
    pub fn modified(&self, id: &str) -> Option<std::time::SystemTime> {
        [self.snapshot_path(id), self.journal_path(id)].iter().filter_map(|p| fs::metadata(p).and_then(|m| m.modified()).ok()).max()
    }

    fn read_files(&self, id: &str) -> Result<(ThreadRecord, Files), StoreError> {
        let bytes = fs::read(self.snapshot_path(id))?;
        let snapshot: Snapshot<ThreadRecord> = serde_json::from_slice(&bytes).map_err(|e| StoreError::Damaged(e.to_string()))?;
        let mut record = snapshot.thread;
        // How much of the journal stands: appends go after it (`append`
        // cuts what follows), never after a torn line or a stale journal.
        let mut journal_len = 0;
        if let Ok(file) = File::open(self.journal_path(id)) {
            let mut reader = BufReader::new(file);
            let mut line = Vec::new();
            let header_len = reader.read_until(b'\n', &mut line).unwrap_or(0) as u64;
            let header = serde_json::from_slice::<JournalHeader>(line.trim_ascii()).ok();
            // A header of another generation was written before the snapshot that replaced it.
            if header.is_some_and(|h| h.generation == snapshot.generation) && line.ends_with(b"\n") {
                journal_len = header_len;
                loop {
                    line.clear();
                    let read = reader.read_until(b'\n', &mut line).unwrap_or(0) as u64;
                    // A torn last line (no newline, or not whole): what came before it stands.
                    if read == 0 || !line.ends_with(b"\n") {
                        break;
                    }
                    match serde_json::from_slice::<JournalEntry>(line.trim_ascii()) {
                        Ok(entry) => journal::apply(&mut record, &entry),
                        Err(_) => break,
                    }
                    journal_len += read;
                }
            }
        }
        Ok((record, Files { generation: snapshot.generation, snapshot_len: bytes.len() as u64, journal_len }))
    }

    /// Writes the whole thread and starts a fresh journal.
    pub fn snapshot(&self, record: &ThreadRecord) -> io::Result<()> {
        let id = record.meta.id.as_str();
        let generation = {
            let files = self.files.lock().unwrap();
            match files.get(id) {
                Some(f) => f.generation + 1,
                None => self.stored_generation(id).map(|g| g + 1).unwrap_or(1),
            }
        };
        let bytes = serde_json::to_vec(&Snapshot { format: FORMAT, generation, thread: record })?;
        write_file(&self.snapshot_path(id), &bytes)?;
        // The old journal's header names the old generation, so a crash here loses nothing.
        let header = format!("{}\n", serde_json::to_string(&JournalHeader { generation })?);
        write_file(&self.journal_path(id), header.as_bytes())?;
        self.files
            .lock()
            .unwrap()
            .insert(id.to_owned(), Files { generation, snapshot_len: bytes.len() as u64, journal_len: header.len() as u64 });
        Ok(())
    }

    fn stored_generation(&self, id: &str) -> Option<u64> {
        #[derive(Deserialize)]
        struct Head {
            generation: u64,
        }
        let bytes = fs::read(self.snapshot_path(id)).ok()?;
        serde_json::from_slice::<Head>(&bytes).ok().map(|h| h.generation)
    }

    /// Appends changes; `sync` waits for the disk (item and turn ends).
    pub fn append(&self, id: &str, entries: &[JournalEntry], sync: bool) -> Result<(), StoreError> {
        if entries.is_empty() {
            return Ok(());
        }
        let mut files = self.files.lock().unwrap();
        let known = match files.get(id) {
            Some(f) => *f,
            None => {
                let generation = self.stored_generation(id).ok_or(StoreError::NotFound)?;
                let journal_len = fs::metadata(self.journal_path(id)).map(|m| m.len()).unwrap_or(0);
                let snapshot_len = fs::metadata(self.snapshot_path(id)).map(|m| m.len()).unwrap_or(0);
                Files { generation, snapshot_len, journal_len }
            }
        };
        let mut text = String::new();
        if known.journal_len == 0 {
            text.push_str(&serde_json::to_string(&JournalHeader { generation: known.generation }).unwrap());
            text.push('\n');
        }
        for entry in entries {
            text.push_str(&serde_json::to_string(entry).map_err(|e| StoreError::Io(e.into()))?);
            text.push('\n');
        }
        let mut file = OpenOptions::new().create(true).write(true).open(self.journal_path(id))?;
        // Past what stands is a torn line, or a whole stale journal (a crash
        // between a snapshot and its fresh journal): cut it, or the next load
        // stops there and loses everything appended after it.
        if file.metadata()?.len() != known.journal_len {
            file.set_len(known.journal_len)?;
        }
        io::Seek::seek(&mut file, io::SeekFrom::Start(known.journal_len))?;
        file.write_all(text.as_bytes())?;
        if sync {
            file.sync_data()?;
        }
        files.insert(id.to_owned(), Files { journal_len: known.journal_len + text.len() as u64, ..known });
        Ok(())
    }

    /// The journal has grown enough that a snapshot is worth writing: past
    /// 1 MB, or a quarter of the snapshot.
    pub fn wants_snapshot(&self, id: &str) -> bool {
        self.files
            .lock()
            .unwrap()
            .get(id)
            .is_some_and(|f| f.journal_len > (1 << 20) || f.journal_len > f.snapshot_len / 4 && f.journal_len > 64 * 1024)
    }

    /// The journal holds changes since the last snapshot.
    pub fn has_journal(&self, id: &str) -> bool {
        self.files.lock().unwrap().get(id).is_some_and(|f| f.journal_len > 40)
    }

    /// Removes the chat's files and images (its note stays).
    pub fn delete(&self, id: &str) -> io::Result<()> {
        for path in [self.snapshot_path(id), self.journal_path(id)] {
            match fs::remove_file(path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        let _ = fs::remove_dir_all(self.images_dir(id));
        self.files.lock().unwrap().remove(id);
        Ok(())
    }

    fn index_path(&self) -> PathBuf {
        self.dir.join("index.json")
    }

    /// The list: `index.json`, with threads written after it (or missing
    /// from it) read again, and deleted ones dropped.
    pub fn list(&self) -> Vec<ThreadSummary> {
        let index_path = self.index_path();
        let index_time = fs::metadata(&index_path).and_then(|m| m.modified()).ok();
        let index: Index = fs::read(&index_path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let current = index.version >= INDEX_VERSION;
        let mut by_id: HashMap<String, ThreadSummary> = index.threads.into_iter().map(|t| (t.id.clone(), t)).collect();
        let ids = self.ids();
        let mut stale = false;
        by_id.retain(|id, _| ids.contains(&file_id(id)));
        for id in &ids {
            let modified = [self.snapshot_path(id), self.journal_path(id)]
                .iter()
                .filter_map(|p| fs::metadata(p).and_then(|m| m.modified()).ok())
                .max();
            let fresh = current && by_id.contains_key(id) && matches!((index_time, modified), (Some(index), Some(file)) if file <= index);
            if !fresh {
                stale = true;
                match self.load(id) {
                    Ok(mut record) => {
                        record.recover(chat_model::RECOVERED_REASON);
                        by_id.insert(id.clone(), ThreadSummary::of(&record, false));
                    }
                    Err(error) => log::warn!("chat store: {id}: {error}"),
                }
            }
        }
        let mut list: Vec<ThreadSummary> = by_id.into_values().collect();
        list.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
        if stale {
            let _ = self.save_index(&list);
        }
        list
    }

    /// `index.json` as last written, nothing read again or rewritten (a
    /// reader beside the service: the usage-limit check at launch).
    pub fn indexed(&self) -> Vec<ThreadSummary> {
        fs::read(self.index_path()).ok().and_then(|b| serde_json::from_slice::<Index>(&b).ok()).map(|i| i.threads).unwrap_or_default()
    }

    pub fn save_index(&self, threads: &[ThreadSummary]) -> io::Result<()> {
        let bytes = serde_json::to_vec(&Index { format: FORMAT, version: INDEX_VERSION, threads: threads.to_vec() })?;
        write_file(&self.index_path(), &bytes)
    }
}

/// Temp, fsync, rename.
pub fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    // Hidden, beside the file, so a rename never crosses volumes and a vault watcher ignores it.
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let temp = path.with_file_name(format!(".{name}.tmp-{}", std::process::id()));
    {
        let mut file = File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    fs::rename(&temp, path)
}

#[cfg(test)]
mod tests;
