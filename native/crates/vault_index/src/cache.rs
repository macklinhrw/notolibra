//! The index's cache on disk, as `electron/knowledge-cache.ts` keeps it:
//! one SQLite database per vault (`knowledge/<sha256(root)>.sqlite` in the
//! app's support folder), in WAL mode, with one row per note (its stamp,
//! the encoding's version, a digest and the payload) and the reference
//! history. It is derived data: a row whose version or digest doesn't match
//! is a miss, and a database that can't be read is moved aside
//! (`.corrupt-<ms>`) and started again.

use crate::catalog::Stamp;
use crate::codec::{self, Codec};
use note_model::activity::ReferenceEvent;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The schema's version (`PRAGMA user_version`).
const SCHEMA: i64 = 1;

/// A row read back: the stamp the note had and its payload.
pub struct Row {
    pub stamp: Stamp,
    pub payload: Vec<u8>,
}

pub struct Cache {
    db: Connection,
    file: PathBuf,
}

/// `<support>/knowledge/<sha256(root)>.sqlite`.
pub fn file_for(support: &Path, root: &Path) -> PathBuf {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(root.to_string_lossy().as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    support.join("knowledge").join(format!("{hex}.sqlite"))
}

fn digest(bytes: &[u8]) -> Vec<u8> {
    use sha2::Digest as _;
    sha2::Sha256::digest(bytes)[..16].to_vec()
}

impl Cache {
    /// Opens (or creates) the cache; one that can't be read is moved aside
    /// and a new one started. `None` when neither works (the index then
    /// runs without a cache).
    pub fn open(file: &Path) -> Option<Cache> {
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match Cache::try_open(file) {
            Ok(cache) => Some(cache),
            Err(error) => {
                log::warn!("vault index: rebuilding the unreadable cache {}: {error}", file.display());
                let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
                let aside = file.with_extension(format!("sqlite.corrupt-{millis}"));
                let _ = std::fs::rename(file, &aside);
                for suffix in ["-wal", "-shm"] {
                    let _ = std::fs::remove_file(format!("{}{suffix}", file.display()));
                }
                Cache::try_open(file).map_err(|error| log::warn!("vault index: no cache: {error}")).ok()
            }
        }
    }

    fn try_open(file: &Path) -> rusqlite::Result<Cache> {
        let db = Connection::open(file)?;
        db.busy_timeout(std::time::Duration::from_secs(2))?;
        // Reading the header checks this is a database at all.
        let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        if version != SCHEMA {
            // An unknown layout (a newer or older app): start again.
            db.execute_batch(
                "DROP TABLE IF EXISTS notes; DROP TABLE IF EXISTS reference_activity; DROP TABLE IF EXISTS reference_activity_state;",
            )?;
        }
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS notes (path TEXT PRIMARY KEY, version INTEGER NOT NULL, stamp BLOB NOT NULL, digest BLOB NOT NULL, payload BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS reference_activity (path TEXT PRIMARY KEY, events TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS reference_activity_state (id INTEGER PRIMARY KEY CHECK (id = 1));",
        )?;
        db.pragma_update(None, "user_version", SCHEMA)?;
        Ok(Cache { db, file: file.to_owned() })
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    /// Every row of this `version` whose digest matches its payload; the
    /// rest are misses.
    pub fn read(&self, version: u64) -> rusqlite::Result<HashMap<String, Row>> {
        let mut statement = self.db.prepare("SELECT path, version, stamp, digest, payload FROM notes")?;
        let mut rows = statement.query([])?;
        let mut out = HashMap::new();
        while let Some(row) = rows.next()? {
            let (Ok(path), Ok(row_version), Ok(stamp), Ok(sum), Ok(payload)) = (
                row.get::<_, String>(0),
                row.get::<_, i64>(1),
                row.get::<_, Vec<u8>>(2),
                row.get::<_, Vec<u8>>(3),
                row.get::<_, Vec<u8>>(4),
            ) else {
                continue;
            };
            if row_version as u64 != version || digest(&payload) != sum {
                continue;
            }
            let Some(stamp) = codec::decode::<Stamp>(&stamp) else { continue };
            out.insert(path, Row { stamp, payload });
        }
        Ok(out)
    }

    /// Writes rows and removes others, in one transaction.
    pub fn write(&mut self, version: u64, rows: &[(String, Stamp, Vec<u8>)], removed: &[String]) -> rusqlite::Result<()> {
        let tx = self.db.transaction()?;
        {
            let mut insert = tx.prepare_cached("INSERT OR REPLACE INTO notes VALUES (?1, ?2, ?3, ?4, ?5)")?;
            for (path, stamp, payload) in rows {
                insert.execute(params![path, version as i64, codec::encode(stamp), digest(payload), payload])?;
            }
            let mut delete = tx.prepare_cached("DELETE FROM notes WHERE path = ?1")?;
            for path in removed {
                delete.execute(params![path])?;
            }
        }
        tx.commit()
    }

    /// Whether reference history has been baselined (`hasActivityBaseline`):
    /// the marker, or rows from before it existed.
    pub fn has_activity_baseline(&self) -> bool {
        let marker =
            self.db.query_row("SELECT id FROM reference_activity_state LIMIT 1", [], |_| Ok(())).optional().ok().flatten().is_some();
        marker || self.db.query_row("SELECT path FROM reference_activity LIMIT 1", [], |_| Ok(())).optional().ok().flatten().is_some()
    }

    pub fn mark_activity_baseline(&self) -> rusqlite::Result<()> {
        self.db.execute("INSERT OR IGNORE INTO reference_activity_state VALUES (1)", []).map(|_| ())
    }

    /// `readActivity`: rows that don't parse, or carry an invalid event, are
    /// dropped (unknown dates after a damaged row).
    pub fn read_activity(&self) -> rusqlite::Result<HashMap<String, Vec<ReferenceEvent>>> {
        let mut statement = self.db.prepare("SELECT path, events FROM reference_activity")?;
        let mut rows = statement.query([])?;
        let mut out = HashMap::new();
        while let Some(row) = rows.next()? {
            let (Ok(path), Ok(events)) = (row.get::<_, String>(0), row.get::<_, String>(1)) else { continue };
            if let Some(events) = parse_events(&events) {
                out.insert(path, events);
            }
        }
        Ok(out)
    }

    /// `writeActivity` for several paths in one transaction (`None`: none left).
    pub fn write_activity(&mut self, changes: &[(String, Option<Vec<ReferenceEvent>>)]) -> rusqlite::Result<()> {
        let tx = self.db.transaction()?;
        {
            let mut insert = tx.prepare_cached("INSERT OR REPLACE INTO reference_activity VALUES (?1, ?2)")?;
            let mut delete = tx.prepare_cached("DELETE FROM reference_activity WHERE path = ?1")?;
            for (path, events) in changes {
                match events {
                    Some(events) => insert.execute(params![path, events_json(events)])?,
                    None => delete.execute(params![path])?,
                };
            }
        }
        tx.commit()
    }
}

/// `JSON.stringify(events)`.
pub fn events_json(events: &[ReferenceEvent]) -> String {
    serde_json::Value::Array(events.iter().map(|e| serde_json::json!({ "target": e.target, "count": e.count, "added": e.added })).collect())
        .to_string()
}

/// `readActivity`'s check: every event a target, a positive count and a
/// finite, non-negative date.
pub fn parse_events(text: &str) -> Option<Vec<ReferenceEvent>> {
    let serde_json::Value::Array(items) = serde_json::from_str(text).ok()? else { return None };
    items
        .iter()
        .map(|e| {
            let target = e.get("target")?.as_str()?.to_owned();
            let count = e.get("count")?.as_u64().filter(|c| *c > 0)? as usize;
            let added = e.get("added")?.as_f64().filter(|a| a.is_finite() && *a >= 0.)?;
            Some(ReferenceEvent { target, count, added })
        })
        .collect()
}

impl Codec for ReferenceEvent {
    fn put(&self, w: &mut codec::Writer) {
        self.target.put(w);
        self.count.put(w);
        self.added.put(w);
    }
    fn get(r: &mut codec::Reader) -> Option<Self> {
        Some(ReferenceEvent { target: Codec::get(r)?, count: Codec::get(r)?, added: Codec::get(r)? })
    }
}

/// The reference history the tools index kept before the cache, in
/// `<support>/activity/<hash>.json` (`{ version: 1, paths: { path: events } }`),
/// keyed by the vault's canonical path's `DefaultHasher` hash.
pub fn legacy_activity_file(support: &Path, root: &Path) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    root.canonicalize().unwrap_or_else(|_| root.to_owned()).hash(&mut hasher);
    support.join("activity").join(format!("{:016x}.json", hasher.finish()))
}

/// Reads the legacy file's history (`None`: no file, or unreadable).
pub fn read_legacy_activity(file: &Path) -> Option<HashMap<String, Vec<ReferenceEvent>>> {
    let text = std::fs::read_to_string(file).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let paths = value.get("paths")?.as_object()?;
    Some(paths.iter().filter_map(|(path, events)| Some((path.clone(), parse_events(&events.to_string())?))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vault-index-cache-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn round_trips_and_treats_damage_as_misses() {
        let dir = temp("rows");
        let file = dir.join("knowledge/x.sqlite");
        let stamp = Stamp { size: 3, modified: 1, changed: 2, created: 3, inode: 4, device: 5 };
        {
            let mut cache = Cache::open(&file).unwrap();
            cache.write(7, &[("a.md".into(), stamp, vec![1, 2, 3]), ("b.md".into(), stamp, vec![4])], &[]).unwrap();
            // Another version's row is a miss.
            cache.write(6, &[("old.md".into(), stamp, vec![9])], &[]).unwrap();
            // A damaged payload is a miss.
            cache.db.execute("UPDATE notes SET payload = X'0909' WHERE path = 'b.md'", []).unwrap();
        }
        let cache = Cache::open(&file).unwrap();
        let rows = cache.read(7).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows["a.md"].payload, [1, 2, 3]);
        assert_eq!(rows["a.md"].stamp, stamp);
        drop(cache);
        // A file that isn't a database is moved aside and replaced.
        std::fs::write(&file, b"not a database, just some bytes that are long enough to look like a header....").unwrap();
        let _ = std::fs::remove_file(format!("{}-wal", file.display()));
        let _ = std::fs::remove_file(format!("{}-shm", file.display()));
        let cache = Cache::open(&file).unwrap();
        assert!(cache.read(7).unwrap().is_empty());
        let aside =
            std::fs::read_dir(file.parent().unwrap()).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains(".corrupt-"));
        assert!(aside, "the damaged file was kept aside");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn activity_rows_and_baseline() {
        let dir = temp("activity");
        let file = dir.join("k.sqlite");
        let mut cache = Cache::open(&file).unwrap();
        assert!(!cache.has_activity_baseline());
        let events = vec![ReferenceEvent { target: "brain-note:A".into(), count: 2, added: 5. }];
        cache.write_activity(&[("n.md".into(), Some(events.clone())), ("gone.md".into(), None)]).unwrap();
        assert!(cache.has_activity_baseline(), "rows from before the marker count");
        cache.db.execute("INSERT INTO reference_activity VALUES ('bad.md', '[{\"target\":\"x\",\"count\":0,\"added\":1}]')", []).unwrap();
        let read = cache.read_activity().unwrap();
        assert_eq!(read.len(), 1);
        assert_eq!(read["n.md"], events);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_the_legacy_history() {
        let dir = temp("legacy");
        let file = dir.join("old.json");
        std::fs::write(
            &file,
            r#"{"version":1,"paths":{"a.md":[{"target":"brain-note:B","count":1,"added":12.5}],"bad.md":[{"count":1}]}}"#,
        )
        .unwrap();
        let history = read_legacy_activity(&file).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history["a.md"][0].added, 12.5);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
