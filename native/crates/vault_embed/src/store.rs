//! The vault's embeddings on disk: `.second-brain/embeddings/<model>.sqlite`
//! in the vault, so they travel with it and a rebuild is rarely needed.
//!
//! - `vectors(hash, vector)`: one row per distinct text embedded, keyed by
//!   the first 16 bytes of its SHA-256 (the prompted text, title included),
//!   the vector as little-endian f16. Passages are shared: a note moved,
//!   renamed back or copied embeds nothing new.
//! - `notes(path, revision, passages)`: each note's revision (a SHA-256
//!   prefix of its text) and its passages, `hash[16] start:u32 end:u32`
//!   each.
//! - `meta`: the model, dimensions and passage version. A store made with
//!   other ones is emptied; a file that isn't a readable database is moved
//!   aside (`.corrupt-<ms>`) and started again. It is all derived: deleting
//!   the folder costs only time.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use half::f16;
use rusqlite::{Connection, OptionalExtension, params};

pub type Hash = [u8; 16];

/// Bumped when the tables change.
const SCHEMA: u32 = 2;

/// A note as stored: its revision and its passages' hashes and ranges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredNote {
    pub revision: Hash,
    pub passages: Vec<(Hash, u32, u32)>,
}

pub struct Store {
    db: Connection,
    dim: usize,
}

/// Where a vault keeps a model's store.
pub fn store_path(vault: &Path, model_id: &str) -> PathBuf {
    vault.join(".second-brain").join("embeddings").join(format!("{model_id}.sqlite"))
}

pub fn hash(text: &str) -> Hash {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(text.as_bytes());
    let mut out = [0u8; 16];
    out.copy_from_slice(&digest[..16]);
    out
}

impl Store {
    /// Opens (or makes) the store for `model_id` at `dim` dimensions.
    pub fn open(path: &Path, model_id: &str, dim: usize) -> Result<Store, String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        match Self::try_open(path, model_id, dim) {
            Ok(store) => Ok(store),
            Err(error) => {
                log::warn!("embeddings: {} unreadable ({error}); starting again", path.display());
                let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
                let _ = std::fs::rename(path, path.with_extension(format!("sqlite.corrupt-{millis}")));
                for suffix in ["-wal", "-shm"] {
                    let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
                }
                Self::try_open(path, model_id, dim).map_err(|e| e.to_string())
            }
        }
    }

    fn try_open(path: &Path, model_id: &str, dim: usize) -> rusqlite::Result<Store> {
        let db = Connection::open(path)?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);")?;
        let wanted = format!("{model_id} {dim} {} {SCHEMA}", crate::passages::VERSION);
        let found: Option<String> = db.query_row("SELECT value FROM meta WHERE key = 'model'", [], |r| r.get(0)).optional()?;
        if found.as_deref() != Some(wanted.as_str()) {
            db.execute_batch("DROP TABLE IF EXISTS vectors; DROP TABLE IF EXISTS notes; DROP TABLE IF EXISTS probes;")?;
        }
        // A rowid table: rows of 1.5 KB in a WITHOUT ROWID table spill into
        // overflow pages, which took three times the vectors' size.
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS vectors (hash BLOB PRIMARY KEY, vector BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS notes (path TEXT PRIMARY KEY, revision BLOB NOT NULL, passages BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS probes (i INTEGER PRIMARY KEY, vector BLOB NOT NULL);",
        )?;
        if found.as_deref() != Some(wanted.as_str()) {
            db.execute("INSERT OR REPLACE INTO meta (key, value) VALUES ('model', ?1)", [&wanted])?;
            db.execute_batch("VACUUM;")?;
        }
        Ok(Store { db, dim })
    }

    pub fn dim(&self) -> usize {
        self.dim
    }

    /// Every note as stored.
    pub fn notes(&self) -> rusqlite::Result<HashMap<String, StoredNote>> {
        let mut statement = self.db.prepare("SELECT path, revision, passages FROM notes")?;
        let rows = statement.query_map([], |r| {
            let path: String = r.get(0)?;
            let revision: Vec<u8> = r.get(1)?;
            let packed: Vec<u8> = r.get(2)?;
            Ok((path, revision, packed))
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let (path, revision, packed) = row?;
            let Ok(revision) = Hash::try_from(revision.as_slice()) else { continue };
            let passages = packed
                .chunks_exact(24)
                .map(|c| {
                    (
                        Hash::try_from(&c[..16]).unwrap(),
                        u32::from_le_bytes(c[16..20].try_into().unwrap()),
                        u32::from_le_bytes(c[20..24].try_into().unwrap()),
                    )
                })
                .collect();
            out.insert(path, StoredNote { revision, passages });
        }
        Ok(out)
    }

    /// The vectors of `hashes` that are stored.
    pub fn vectors(&self, hashes: impl IntoIterator<Item = Hash>) -> rusqlite::Result<HashMap<Hash, Vec<f32>>> {
        let mut statement = self.db.prepare_cached("SELECT vector FROM vectors WHERE hash = ?1")?;
        let mut out = HashMap::new();
        for hash in hashes {
            if out.contains_key(&hash) {
                continue;
            }
            let bytes: Option<Vec<u8>> = statement.query_row([&hash[..]], |r| r.get(0)).optional()?;
            if let Some(bytes) = bytes.filter(|b| b.len() == self.dim * 2) {
                out.insert(hash, bytes.chunks_exact(2).map(|c| f16::from_le_bytes([c[0], c[1]]).to_f32()).collect());
            }
        }
        Ok(out)
    }

    /// Writes notes (with any new vectors) and removes notes, in one
    /// transaction.
    pub fn apply(&mut self, notes: &[(&str, &StoredNote)], vectors: &[(Hash, &[f32])], removed: &[&str]) -> rusqlite::Result<()> {
        let tx = self.db.transaction()?;
        {
            let mut put = tx.prepare_cached("INSERT OR IGNORE INTO vectors (hash, vector) VALUES (?1, ?2)")?;
            for (hash, vector) in vectors {
                let bytes: Vec<u8> = vector.iter().flat_map(|x| f16::from_f32(*x).to_le_bytes()).collect();
                put.execute(params![&hash[..], bytes])?;
            }
            let mut note = tx.prepare_cached("INSERT OR REPLACE INTO notes (path, revision, passages) VALUES (?1, ?2, ?3)")?;
            for (path, stored) in notes {
                let packed: Vec<u8> =
                    stored.passages.iter().flat_map(|(h, s, e)| h.iter().copied().chain(s.to_le_bytes()).chain(e.to_le_bytes())).collect();
                note.execute(params![path, &stored.revision[..], packed])?;
            }
            let mut gone = tx.prepare_cached("DELETE FROM notes WHERE path = ?1")?;
            for path in removed {
                gone.execute([path])?;
            }
        }
        tx.commit()
    }

    /// The probe queries' vectors (see `crate::hubness`), in order.
    pub fn probes(&self) -> rusqlite::Result<Vec<Vec<f32>>> {
        let mut statement = self.db.prepare("SELECT vector FROM probes ORDER BY i")?;
        let rows = statement.query_map([], |r| r.get::<_, Vec<u8>>(0))?;
        let mut out = Vec::new();
        for bytes in rows {
            let bytes = bytes?;
            if bytes.len() == self.dim * 2 {
                out.push(bytes.chunks_exact(2).map(|c| f16::from_le_bytes([c[0], c[1]]).to_f32()).collect());
            }
        }
        Ok(out)
    }

    pub fn set_probes(&mut self, probes: &[Vec<f32>]) -> rusqlite::Result<()> {
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM probes", [])?;
        {
            let mut put = tx.prepare_cached("INSERT INTO probes (i, vector) VALUES (?1, ?2)")?;
            for (i, vector) in probes.iter().enumerate() {
                let bytes: Vec<u8> = vector.iter().flat_map(|x| f16::from_f32(*x).to_le_bytes()).collect();
                put.execute(params![i as i64, bytes])?;
            }
        }
        tx.commit()
    }

    /// Deletes vectors no note uses any more.
    pub fn prune(&mut self, keep: &std::collections::HashSet<Hash>) -> rusqlite::Result<usize> {
        let stored: Vec<Vec<u8>> = {
            let mut statement = self.db.prepare("SELECT hash FROM vectors")?;
            statement.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
        };
        let tx = self.db.transaction()?;
        let mut removed = 0;
        {
            let mut delete = tx.prepare_cached("DELETE FROM vectors WHERE hash = ?1")?;
            for hash in stored {
                if Hash::try_from(hash.as_slice()).is_ok_and(|h| !keep.contains(&h)) {
                    removed += delete.execute([&hash])?;
                }
            }
        }
        tx.commit()?;
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_notes_and_vectors_and_resets_for_another_model() {
        let dir = std::env::temp_dir().join(format!("vault-embed-store-{}", std::process::id()));
        let path = dir.join("m.sqlite");
        let mut store = Store::open(&path, "m", 2).unwrap();
        let h = hash("a");
        let note = StoredNote { revision: hash("text"), passages: vec![(h, 0, 4)] };
        store.apply(&[("A.md", &note)], &[(h, &[0.6, 0.8][..])], &[]).unwrap();
        assert_eq!(store.notes().unwrap()["A.md"], note);
        let v = &store.vectors([h]).unwrap()[&h];
        assert!((v[0] - 0.6).abs() < 1e-3 && (v[1] - 0.8).abs() < 1e-3);
        store.apply(&[], &[], &["A.md"]).unwrap();
        assert_eq!(store.prune(&Default::default()).unwrap(), 1);
        drop(store);
        let store = Store::open(&path, "other", 2).unwrap();
        assert!(store.notes().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
