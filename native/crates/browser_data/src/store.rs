//! The browser data store: one SQLite database in the app's support folder
//! (`browser-data.sqlite`), holding history, favicons, imported sessions,
//! import provenance, and a derived copy of the vault's bookmarks for
//! ranking (`bookmarks.rs`; the bookmarks themselves are notes,
//! `bookmark_notes.rs`).
//!
//! - **Versioned from the start.** `PRAGMA user_version` is the schema's
//!   version; [`MIGRATIONS`] holds one step per version (SQL, or Rust where a
//!   step needs it), each run in its own transaction, in order, when the
//!   store opens. A database from a newer app (a version past the last step)
//!   is refused rather than misread.
//! - **Version 2** (October 18, 2026) retired the bookmark tree when
//!   bookmarks became notes: its tables are renamed `legacy_bookmarks` and
//!   `legacy_bookmark_tags` until the app has written them into the vault
//!   ([`Store::legacy_bookmarks`], [`Store::retire_legacy_bookmarks`]), and
//!   places gained `key`, their normalized address.
//! - **Every entry has a GUID** (12 characters of URL-safe base64, as
//!   Firefox's), so entries can be matched across devices and imports.
//! - **Sync hooks.** Each change to a place's visits or an imported
//!   session (bookmarks are notes, which sync with the vault) records its entity and GUID in `changes` under a new
//!   sequence number (one row per entity, so the log stays as small as the
//!   data). A future sync reads [`Store::changes_since`] and remembers the
//!   last sequence it sent; deletions are rows with `deleted = 1`.
//! - **Views poll a revision.** [`Store::revision`] counts changes made
//!   through this process's store, so a view can refresh when it moved
//!   without being told.
//! - **Threads.** One connection behind a mutex; every call is short.
//!   Call from background threads where the UI shouldn't wait. Lookups
//!   made while typing (address-bar suggestions and their favicons) use a
//!   second, read-only connection (`read`), so they never wait on writes;
//!   WAL lets it read beside the writer. Settings are kept in memory, so
//!   reading one never waits on the database.

use rusqlite::{Connection, OpenFlags, params};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// One schema step.
pub enum Step {
    Sql(&'static str),
    Rust(fn(&Connection) -> rusqlite::Result<()>),
}

/// The schema's steps: entry `n` takes the database from version `n` to
/// `n + 1`. Append; never edit a released step.
pub const MIGRATIONS: &[Step] = &[
    // 0 → 1: places and visits, bookmarks, favicons, import provenance,
    // imported sessions, the change log and settings.
    Step::Sql(
        r#"
    CREATE TABLE places (
        id INTEGER PRIMARY KEY,
        guid TEXT NOT NULL UNIQUE,
        url TEXT NOT NULL UNIQUE,
        title TEXT NOT NULL DEFAULT '',
        host TEXT NOT NULL DEFAULT '',
        visit_count INTEGER NOT NULL DEFAULT 0,
        typed_count INTEGER NOT NULL DEFAULT 0,
        last_visit INTEGER,
        -- ln of the decayed visit score at FRECENCY_EPOCH (frecency.rs); NULL: nothing to rank
        frecency REAL,
        -- redirect sources and the like: kept for visit counts, never listed
        hidden INTEGER NOT NULL DEFAULT 0,
        icon_id INTEGER REFERENCES icons(id) ON DELETE SET NULL
    );
    CREATE INDEX places_frecency ON places(frecency DESC);
    CREATE INDEX places_last_visit ON places(last_visit DESC);
    CREATE INDEX places_host ON places(host);

    CREATE TABLE visits (
        id INTEGER PRIMARY KEY,
        place_id INTEGER NOT NULL REFERENCES places(id) ON DELETE CASCADE,
        time INTEGER NOT NULL,
        transition INTEGER NOT NULL,
        -- '' for visits made here, else the import source's key
        source TEXT NOT NULL DEFAULT '',
        UNIQUE (place_id, time)
    );
    CREATE INDEX visits_time ON visits(time);

    CREATE TABLE bookmarks (
        id INTEGER PRIMARY KEY,
        guid TEXT NOT NULL UNIQUE,
        parent INTEGER REFERENCES bookmarks(id) ON DELETE CASCADE,
        kind INTEGER NOT NULL,
        position INTEGER NOT NULL DEFAULT 0,
        title TEXT NOT NULL DEFAULT '',
        url TEXT,
        added INTEGER NOT NULL,
        modified INTEGER NOT NULL
    );
    CREATE INDEX bookmarks_parent ON bookmarks(parent, position);
    CREATE INDEX bookmarks_url ON bookmarks(url);

    CREATE TABLE bookmark_tags (
        bookmark_id INTEGER NOT NULL REFERENCES bookmarks(id) ON DELETE CASCADE,
        tag TEXT NOT NULL,
        PRIMARY KEY (bookmark_id, tag)
    );

    CREATE TABLE icons (
        id INTEGER PRIMARY KEY,
        url TEXT NOT NULL UNIQUE,
        png BLOB NOT NULL,
        updated INTEGER NOT NULL
    );

    -- What each import source's entries became here: (source, kind, the
    -- source's id) → our GUID. Re-imports update through it, and an entry
    -- deleted here since isn't brought back.
    CREATE TABLE import_map (
        source TEXT NOT NULL,
        kind TEXT NOT NULL,
        source_id TEXT NOT NULL,
        guid TEXT NOT NULL,
        PRIMARY KEY (source, kind, source_id)
    );

    CREATE TABLE sessions (
        id INTEGER PRIMARY KEY,
        guid TEXT NOT NULL UNIQUE,
        source TEXT NOT NULL UNIQUE,
        imported INTEGER NOT NULL,
        json TEXT NOT NULL
    );

    CREATE TABLE changes (
        entity TEXT NOT NULL,
        guid TEXT NOT NULL,
        seq INTEGER NOT NULL,
        deleted INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (entity, guid)
    );
    CREATE INDEX changes_seq ON changes(seq);

    CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    "#,
    ),
    // 1 → 2: bookmarks become notes.
    Step::Rust(bookmarks_become_notes),
];

/// Version 2: retires the bookmark tree (kept as `legacy_*` until written
/// into the vault), adds the derived `bookmark_index` (the vault's bookmark
/// notes, by normalized address, for ranking), gives places their
/// normalized address, and turns import provenance for bookmarks into
/// source GUID → address (what identifies a bookmark note).
fn bookmarks_become_notes(connection: &Connection) -> rusqlite::Result<()> {
    connection.execute_batch(
        "ALTER TABLE bookmarks RENAME TO legacy_bookmarks;
         ALTER TABLE bookmark_tags RENAME TO legacy_bookmark_tags;
         CREATE TABLE bookmark_index (
             key TEXT PRIMARY KEY,
             url TEXT NOT NULL,
             title TEXT NOT NULL DEFAULT '',
             tags TEXT NOT NULL DEFAULT '',
             added INTEGER NOT NULL DEFAULT 0
         );
         ALTER TABLE places ADD COLUMN key TEXT;
         INSERT OR REPLACE INTO import_map (source, kind, source_id, guid)
             SELECT m.source, 'bookmark-url', m.source_id, b.url FROM import_map m JOIN legacy_bookmarks b ON b.guid = m.guid
             WHERE m.kind = 'bookmark' AND b.url IS NOT NULL;
         DELETE FROM import_map WHERE kind = 'bookmark';
         DELETE FROM changes WHERE entity = 'bookmark';",
    )?;
    let places: Vec<(i64, String)> = {
        let mut statement = connection.prepare("SELECT id, url FROM places")?;
        statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<rusqlite::Result<_>>()?
    };
    let mut update = connection.prepare("UPDATE places SET key = ?2 WHERE id = ?1")?;
    for (id, url) in places {
        update.execute(params![id, crate::url::normalize(&url)])?;
    }
    connection.execute_batch("CREATE INDEX places_key ON places(key);")
}

/// The schema version this build writes.
pub const VERSION: i64 = MIGRATIONS.len() as i64;

/// The database's file name in the support folder.
pub const FILE_NAME: &str = "browser-data.sqlite";

#[derive(Debug)]
pub enum StoreError {
    Sqlite(rusqlite::Error),
    /// The database is from a newer app.
    TooNew {
        found: i64,
        supported: i64,
    },
    /// An entry that doesn't exist, or an operation it can't take.
    Invalid(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Sqlite(error) => write!(f, "{error}"),
            StoreError::TooNew { found, supported } => {
                write!(f, "the browser data was saved by a newer version of Notolibra (schema {found}; this one reads up to {supported})")
            }
            StoreError::Invalid(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        StoreError::Sqlite(error)
    }
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// An entity a change concerns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entity {
    /// A place: its title, or its visits (added or deleted).
    Place,
    Session,
}

impl Entity {
    fn name(self) -> &'static str {
        match self {
            Entity::Place => "place",
            Entity::Session => "session",
        }
    }

    fn parse(name: &str) -> Option<Entity> {
        match name {
            "place" => Some(Entity::Place),
            "session" => Some(Entity::Session),
            _ => None,
        }
    }
}

/// One entry of the change log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub entity: Entity,
    pub guid: String,
    pub seq: i64,
    pub deleted: bool,
}

struct Inner {
    connection: Mutex<Connection>,
    /// The read-only connection (`read`); none in memory.
    reader: Option<Mutex<Connection>>,
    /// The `meta` settings, read at open and kept current by `set_setting`.
    settings: Mutex<HashMap<String, String>>,
    path: Option<PathBuf>,
    revision: AtomicU64,
}

/// The store. Clones share one database connection.
#[derive(Clone)]
pub struct Store {
    inner: Arc<Inner>,
}

impl Store {
    /// Opens (creating, then migrating) the database at `path`.
    pub fn open(path: &Path) -> Result<Store> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let connection = Connection::open(path)?;
        Self::with_connection(connection, Some(path.to_owned()))
    }

    /// A store in memory, for tests and private sessions.
    pub fn in_memory() -> Result<Store> {
        Self::with_connection(Connection::open_in_memory()?, None)
    }

    fn with_connection(mut connection: Connection, path: Option<PathBuf>) -> Result<Store> {
        connection.pragma_update(None, "foreign_keys", true)?;
        if path.is_some() {
            connection.pragma_update(None, "journal_mode", "wal")?;
            connection.pragma_update(None, "synchronous", "normal")?;
        }
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        migrate(&mut connection)?;
        let settings = {
            let mut statement = connection.prepare("SELECT key, value FROM meta")?;
            statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<rusqlite::Result<HashMap<String, String>>>()?
        };
        let reader = match &path {
            Some(path) => {
                let reader = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
                reader.busy_timeout(std::time::Duration::from_secs(5))?;
                Some(Mutex::new(reader))
            }
            None => None,
        };
        Ok(Store {
            inner: Arc::new(Inner {
                connection: Mutex::new(connection),
                reader,
                settings: Mutex::new(settings),
                path,
                revision: AtomicU64::new(0),
            }),
        })
    }

    /// The database file, unless it's in memory.
    pub fn path(&self) -> Option<&Path> {
        self.inner.path.as_deref()
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Connection> {
        self.inner.connection.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The read-only connection, else (in memory) the one connection.
    pub(crate) fn read(&self) -> MutexGuard<'_, Connection> {
        match &self.inner.reader {
            Some(reader) => reader.lock().unwrap_or_else(|poisoned| poisoned.into_inner()),
            None => self.lock(),
        }
    }

    /// Counts changes made through this store since it opened.
    pub fn revision(&self) -> u64 {
        self.inner.revision.load(Ordering::Relaxed)
    }

    pub(crate) fn bump(&self) {
        self.inner.revision.fetch_add(1, Ordering::Relaxed);
    }

    /// Changes recorded after `seq`, oldest first, at most `limit`.
    pub fn changes_since(&self, seq: i64, limit: usize) -> Result<Vec<Change>> {
        let connection = self.lock();
        let mut statement =
            connection.prepare_cached("SELECT entity, guid, seq, deleted FROM changes WHERE seq > ?1 ORDER BY seq LIMIT ?2")?;
        let rows = statement.query_map(params![seq, limit as i64], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?, row.get::<_, bool>(3)?))
        })?;
        let mut changes = Vec::new();
        for row in rows {
            let (entity, guid, seq, deleted) = row?;
            if let Some(entity) = Entity::parse(&entity) {
                changes.push(Change { entity, guid, seq, deleted });
            }
        }
        Ok(changes)
    }

    /// A setting (`meta`), if set.
    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self.inner.settings.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(key).cloned())
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.lock().execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        self.inner.settings.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    /// Whether visits are recorded (`record-history`, on unless set off).
    pub fn records_history(&self) -> bool {
        self.setting("record-history").ok().flatten().is_none_or(|v| v != "0")
    }

    pub fn set_records_history(&self, record: bool) -> Result<()> {
        self.set_setting("record-history", if record { "1" } else { "0" })
    }
}

/// Records a change to an entity in the log (inside the caller's transaction).
pub(crate) fn record_change(connection: &Connection, entity: Entity, guid: &str, deleted: bool) -> rusqlite::Result<()> {
    let seq: i64 =
        connection.query_row("SELECT COALESCE((SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'change-seq'), 0) + 1", [], |row| {
            row.get(0)
        })?;
    connection.execute(
        "INSERT INTO meta (key, value) VALUES ('change-seq', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [seq.to_string()],
    )?;
    connection.execute(
        "INSERT INTO changes (entity, guid, seq, deleted) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(entity, guid) DO UPDATE SET seq = excluded.seq, deleted = excluded.deleted",
        params![entity.name(), guid, seq, deleted],
    )?;
    Ok(())
}

/// Runs the steps from the database's version to [`VERSION`].
fn migrate(connection: &mut Connection) -> Result<()> {
    let found: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if found > VERSION {
        return Err(StoreError::TooNew { found, supported: VERSION });
    }
    for (version, step) in MIGRATIONS.iter().enumerate().skip(found as usize) {
        let transaction = connection.transaction()?;
        match step {
            Step::Sql(sql) => transaction.execute_batch(sql)?,
            Step::Rust(run) => run(&transaction)?,
        }
        transaction.pragma_update(None, "user_version", version as i64 + 1)?;
        transaction.commit()?;
        log::info!("browser data: schema {} → {}", version, version + 1);
    }
    Ok(())
}

/// A new GUID: 12 characters of URL-safe base64 from 9 random bytes.
pub fn new_guid() -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut bytes = [0u8; 9];
    getrandom::fill(&mut bytes).expect("system randomness");
    let mut guid = String::with_capacity(12);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (chunk[1] as u32) << 8 | chunk[2] as u32;
        for shift in [18, 12, 6, 0] {
            guid.push(ALPHABET[(n >> shift & 63) as usize] as char);
        }
    }
    guid
}

/// Milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_a_new_database_and_reopens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let store = Store::open(&path).unwrap();
        let version: i64 = store.lock().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version, VERSION);
        store.set_setting("k", "v").unwrap();
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.setting("k").unwrap().as_deref(), Some("v"));
    }

    #[test]
    fn settings_and_suggestions_never_wait_on_a_write() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join(FILE_NAME)).unwrap();
        store.set_setting("search-engine", "duckduckgo").unwrap();
        let held = store.clone();
        let (locked, wait) = std::sync::mpsc::channel();
        let writer = std::thread::spawn(move || {
            let _connection = held.lock();
            locked.send(()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(500));
        });
        wait.recv().unwrap();
        let started = std::time::Instant::now();
        assert_eq!(store.setting("search-engine").unwrap().as_deref(), Some("duckduckgo"));
        store.suggest("a", 5).unwrap();
        assert!(started.elapsed().as_millis() < 100, "{:?}", started.elapsed());
        writer.join().unwrap();
    }

    #[test]
    fn the_read_connection_sees_each_write() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join(FILE_NAME)).unwrap();
        assert!(store.inner.reader.is_some());
        let visit = crate::history::Visit {
            url: "https://a.example/".into(),
            title: Some("A".into()),
            time: 1_792_000_000_000,
            transition: crate::history::Transition::Typed,
        };
        store.record_visit(&visit).unwrap();
        assert_eq!(store.suggest("a.ex", 5).unwrap().len(), 1);
    }

    #[test]
    fn refuses_a_newer_schema() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        {
            let connection = Connection::open(&path).unwrap();
            connection.pragma_update(None, "user_version", VERSION + 1).unwrap();
        }
        match Store::open(&path) {
            Err(StoreError::TooNew { found, supported }) => assert_eq!((found, supported), (VERSION + 1, VERSION)),
            other => panic!("expected TooNew, got {:?}", other.map(|_| ())),
        }
    }

    #[test]
    fn migrations_run_one_step_at_a_time() {
        // A database at version 0 with an unrelated table keeps it.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        {
            let connection = Connection::open(&path).unwrap();
            connection.execute_batch("CREATE TABLE unrelated (x); INSERT INTO unrelated VALUES (7);").unwrap();
        }
        let store = Store::open(&path).unwrap();
        let x: i64 = store.lock().query_row("SELECT x FROM unrelated", [], |r| r.get(0)).unwrap();
        assert_eq!(x, 7);
        let tables: i64 = store
            .lock()
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name IN ('places', 'visits', 'bookmark_index', 'changes')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tables, 4);
    }

    #[test]
    fn guids_are_twelve_url_safe_characters() {
        let guid = new_guid();
        assert_eq!(guid.len(), 12);
        assert!(guid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
        assert_ne!(guid, new_guid());
    }

    #[test]
    fn the_change_log_keeps_one_row_per_entity() {
        let store = Store::in_memory().unwrap();
        {
            let connection = store.lock();
            record_change(&connection, Entity::Place, "a", false).unwrap();
            record_change(&connection, Entity::Place, "b", false).unwrap();
            record_change(&connection, Entity::Place, "a", true).unwrap();
        }
        let changes = store.changes_since(0, 10).unwrap();
        assert_eq!(changes.iter().map(|c| (c.guid.as_str(), c.seq, c.deleted)).collect::<Vec<_>>(), [("b", 2, false), ("a", 3, true)]);
        assert_eq!(store.changes_since(2, 10).unwrap().len(), 1);
    }
}
