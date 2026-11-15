//! Private copies of a source profile's files, for one import run.
//!
//! The source browser may be running. Firefox keeps `places.sqlite` and its
//! other databases in WAL mode with an exclusive lock (so nothing else can
//! open them), and its latest writes live in the `-wal` file until a
//! checkpoint. So each database is copied together with its `-wal` into a
//! folder only this user can read, and the copy is opened instead; SQLite
//! replays the WAL into the copy when it opens it. The `-shm` file isn't
//! copied: it is only an index of the WAL, which SQLite rebuilds on first
//! open (exclusive-mode databases don't have one at all).
//!
//! A database written to while it's being copied could pair a database file
//! and a WAL from different moments, so the copy is retried until both
//! files' sizes and modification times held still across it, and the copy
//! must pass `PRAGMA quick_check`. Nothing is ever written to the source.

use super::ImportError;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

/// How many times a copy is retried while the source keeps changing.
const ATTEMPTS: usize = 5;

/// The run's private folder and what has been copied into it. Removed when
/// dropped.
pub struct Snapshots {
    dir: Mutex<Option<PathBuf>>,
    copies: Mutex<HashMap<PathBuf, PathBuf>>,
}

impl Default for Snapshots {
    fn default() -> Self {
        Self::new()
    }
}

impl Snapshots {
    pub fn new() -> Self {
        Snapshots { dir: Mutex::new(None), copies: Mutex::new(HashMap::new()) }
    }

    /// The private folder, created on first use with owner-only access.
    fn private_dir(&self) -> Result<PathBuf, ImportError> {
        let mut dir = self.dir.lock().unwrap();
        if let Some(dir) = dir.as_ref() {
            return Ok(dir.clone());
        }
        static RUN: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("notolibra-import-{}-{}", std::process::id(), RUN.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&path);
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.recursive(true).create(&path).map_err(|e| ImportError::Source(format!("can’t make a private folder: {e}")))?;
        *dir = Some(path.clone());
        Ok(path)
    }

    /// Where `relative` of `profile` is copied to (flattened, so two
    /// profiles' files never meet).
    fn target(&self, profile: &Path, relative: &str) -> Result<PathBuf, ImportError> {
        let profile_name = profile.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let flat: String = format!("{profile_name}-{relative}").chars().map(|c| if c == '/' || c == '\\' { '_' } else { c }).collect();
        Ok(self.private_dir()?.join(flat))
    }

    fn cached(&self, source: &Path) -> Option<PathBuf> {
        self.copies.lock().unwrap().get(source).cloned()
    }

    /// A copy of a SQLite database with its WAL, opened (see the module
    /// docs). `Ok(None)` when the profile has no such file.
    pub fn sqlite(&self, profile: &Path, relative: &str) -> Result<Option<rusqlite::Connection>, ImportError> {
        let source = profile.join(relative);
        if !source.is_file() {
            return Ok(None);
        }
        let copy = match self.cached(&source) {
            Some(copy) => copy,
            None => {
                let copy = self.target(profile, relative)?;
                copy_database(&source, &copy)?;
                self.copies.lock().unwrap().insert(source.clone(), copy.clone());
                copy
            }
        };
        let connection = rusqlite::Connection::open_with_flags(
            &copy,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| ImportError::Source(format!("{relative}: {e}")))?;
        connection.pragma_update(None, "query_only", true)?;
        Ok(Some(connection))
    }

    /// A copy of a plain file. `Ok(None)` when it's missing.
    pub fn file(&self, profile: &Path, relative: &str) -> Result<Option<PathBuf>, ImportError> {
        let source = profile.join(relative);
        if !source.is_file() {
            return Ok(None);
        }
        if let Some(copy) = self.cached(&source) {
            return Ok(Some(copy));
        }
        let copy = self.target(profile, relative)?;
        stable_copy(&[(&source, &copy)])?;
        self.copies.lock().unwrap().insert(source, copy.clone());
        Ok(Some(copy))
    }

    /// A copy of a folder (regular files and folders; links are skipped).
    /// `Ok(None)` when it's missing.
    pub fn dir(&self, profile: &Path, relative: &str) -> Result<Option<PathBuf>, ImportError> {
        let source = profile.join(relative);
        if !source.is_dir() {
            return Ok(None);
        }
        if let Some(copy) = self.cached(&source) {
            return Ok(Some(copy));
        }
        let copy = self.target(profile, relative)?;
        copy_tree(&source, &copy).map_err(|e| ImportError::Source(format!("{relative}: {e}")))?;
        self.copies.lock().unwrap().insert(source, copy.clone());
        Ok(Some(copy))
    }

    /// The private folder, if anything was copied (for tests).
    pub fn folder(&self) -> Option<PathBuf> {
        self.dir.lock().unwrap().clone()
    }
}

impl Drop for Snapshots {
    fn drop(&mut self) {
        if let Some(dir) = self.dir.lock().unwrap().take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// A file's size and modification time, or None when it doesn't exist.
fn stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// Copies each (source, target) pair until no source changed during the
/// copy. A missing source removes its target.
fn stable_copy(pairs: &[(&Path, &Path)]) -> Result<(), ImportError> {
    for attempt in 0..ATTEMPTS {
        let before: Vec<_> = pairs.iter().map(|(source, _)| stamp(source)).collect();
        for (source, target) in pairs {
            let _ = std::fs::remove_file(target);
            if source.exists() {
                std::fs::copy(source, target).map_err(|e| ImportError::Source(format!("can’t copy {}: {e}", file_name(source))))?;
            }
        }
        let after: Vec<_> = pairs.iter().map(|(source, _)| stamp(source)).collect();
        if before == after {
            return Ok(());
        }
        log::debug!("import: {} changed while copying (attempt {})", file_name(pairs[0].0), attempt + 1);
        std::thread::sleep(Duration::from_millis(100 * (attempt as u64 + 1)));
    }
    // Still changing: keep the last copy; the integrity check decides.
    Ok(())
}

/// Copies a database and its WAL, then checks the copy.
fn copy_database(source: &Path, target: &Path) -> Result<(), ImportError> {
    let wal_source = sidecar(source, "-wal");
    let wal_target = sidecar(target, "-wal");
    let _ = std::fs::remove_file(sidecar(target, "-shm"));
    for attempt in 0..ATTEMPTS {
        stable_copy(&[(source, target), (&wal_source, &wal_target)])?;
        match quick_check(target) {
            Ok(()) => return Ok(()),
            Err(message) if attempt + 1 == ATTEMPTS => {
                return Err(ImportError::Source(format!(
                    "{} is being written too quickly to copy ({message}); try again",
                    file_name(source)
                )));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
    Ok(())
}

fn quick_check(path: &Path) -> Result<(), String> {
    let connection = rusqlite::Connection::open(path).map_err(|e| e.to_string())?;
    let result: String = connection.query_row("PRAGMA quick_check", [], |row| row.get(0)).map_err(|e| e.to_string())?;
    if result == "ok" { Ok(()) } else { Err(result) }
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn copy_tree(source: &Path, target: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(target)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let to = target.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&entry.path(), &to)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &to)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_a_live_wal_database_without_touching_it() {
        let profile = tempfile::tempdir().unwrap();
        let path = profile.path().join("places.sqlite");
        // A writer that keeps its connection open, as Firefox does: the
        // rows live only in the WAL.
        let writer = rusqlite::Connection::open(&path).unwrap();
        writer.pragma_update(None, "journal_mode", "wal").unwrap();
        writer.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
        writer.execute_batch("CREATE TABLE t (x INTEGER); INSERT INTO t VALUES (1), (2), (3);").unwrap();
        assert!(sidecar(&path, "-wal").metadata().unwrap().len() > 0);
        let before: Vec<_> = ["", "-wal", "-shm"].iter().map(|s| std::fs::read(sidecar(&path, s)).ok()).collect();

        let snapshots = Snapshots::new();
        let copy = snapshots.sqlite(profile.path(), "places.sqlite").unwrap().unwrap();
        let count: i64 = copy.query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap();
        assert_eq!(count, 3);
        // Read-only, and the source is byte for byte as it was.
        assert!(copy.execute("INSERT INTO t VALUES (4)", []).is_err());
        let after: Vec<_> = ["", "-wal", "-shm"].iter().map(|s| std::fs::read(sidecar(&path, s)).ok()).collect();
        assert_eq!(before, after);
        // A second open shares the copy.
        drop(copy);
        assert!(snapshots.sqlite(profile.path(), "places.sqlite").unwrap().is_some());
        assert_eq!(
            std::fs::read_dir(snapshots.folder().unwrap())
                .unwrap()
                .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".sqlite"))
                .count(),
            1
        );
        drop(writer);

        let folder = snapshots.folder().unwrap();
        drop(snapshots);
        assert!(!folder.exists(), "the private copies go with the run");
    }

    #[test]
    fn missing_files_are_none() {
        let profile = tempfile::tempdir().unwrap();
        let snapshots = Snapshots::new();
        assert!(snapshots.sqlite(profile.path(), "places.sqlite").unwrap().is_none());
        assert!(snapshots.file(profile.path(), "logins.json").unwrap().is_none());
        assert!(snapshots.dir(profile.path(), "storage").unwrap().is_none());
        assert!(snapshots.folder().is_none(), "nothing copied, no folder");
    }

    #[test]
    fn copies_files_and_folders() {
        let profile = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(profile.path().join("storage/default/site")).unwrap();
        std::fs::write(profile.path().join("storage/default/site/data"), b"x").unwrap();
        std::fs::write(profile.path().join("logins.json"), b"{}").unwrap();
        let snapshots = Snapshots::new();
        let file = snapshots.file(profile.path(), "logins.json").unwrap().unwrap();
        assert_eq!(std::fs::read(file).unwrap(), b"{}");
        let dir = snapshots.dir(profile.path(), "storage").unwrap().unwrap();
        assert_eq!(std::fs::read(dir.join("default/site/data")).unwrap(), b"x");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(snapshots.folder().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        }
    }
}
