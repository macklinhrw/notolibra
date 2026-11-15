//! Following the vault on disk: a file watcher (FSEvents on macOS, through
//! `notify`) whose events settle before the index looks, as the Electron
//! watcher's `awaitWriteFinish` waits for 180 ms of quiet.
//!
//! Events only name paths: the index stats each one and compares it with
//! the catalog, so what an event claims (created, renamed) never matters,
//! and an event for a file the app just wrote, whose stamp the index
//! already holds, costs one stat (that is the echo suppression). When the
//! system dropped events (FSEvents' `MustScanSubDirs`), the batch asks for
//! a rescan: every path is stated again and only changed notes are read.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How long events must stop before a batch is delivered.
pub const SETTLE: Duration = Duration::from_millis(180);
/// The longest a batch waits while events keep arriving.
pub const MAX_WAIT: Duration = Duration::from_millis(1500);

/// The changes one batch reports.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Batch {
    /// Vault-relative paths that may have changed (`""` is the vault folder).
    pub paths: BTreeSet<String>,
    /// Events were dropped: compare the whole vault.
    pub rescan: bool,
    /// `.second-brain/settings.md` changed.
    pub settings: bool,
}

impl Batch {
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty() && !self.rescan && !self.settings
    }
}

#[derive(Default)]
struct Pending {
    batch: Batch,
    first: Option<Instant>,
    last: Option<Instant>,
    closed: bool,
}

/// Collects events and hands them on once they settle.
#[derive(Clone)]
pub struct Debouncer {
    state: Arc<(Mutex<Pending>, Condvar)>,
}

impl Debouncer {
    /// Starts the thread that calls `sink` with each settled batch.
    pub fn start(settle: Duration, max_wait: Duration, sink: impl Fn(Batch) + Send + 'static) -> Debouncer {
        let debouncer = Debouncer { state: Arc::new((Mutex::new(Pending::default()), Condvar::new())) };
        let state = debouncer.state.clone();
        std::thread::Builder::new()
            .name("vault-index watch".into())
            .spawn(move || {
                let (lock, wake) = &*state;
                let mut pending = lock.lock().unwrap();
                loop {
                    if pending.closed {
                        return;
                    }
                    let (Some(first), Some(last)) = (pending.first, pending.last) else {
                        pending = wake.wait(pending).unwrap();
                        continue;
                    };
                    let due = (last + settle).min(first + max_wait);
                    let now = Instant::now();
                    if now < due {
                        pending = wake.wait_timeout(pending, due - now).unwrap().0;
                        continue;
                    }
                    let batch = std::mem::take(&mut pending.batch);
                    pending.first = None;
                    pending.last = None;
                    drop(pending);
                    if !batch.is_empty() {
                        sink(batch);
                    }
                    pending = lock.lock().unwrap();
                }
            })
            .expect("watch thread");
        debouncer
    }

    fn update(&self, change: impl FnOnce(&mut Batch)) {
        let (lock, wake) = &*self.state;
        let mut pending = lock.lock().unwrap();
        change(&mut pending.batch);
        let now = Instant::now();
        pending.first.get_or_insert(now);
        pending.last = Some(now);
        wake.notify_all();
    }

    pub fn path(&self, relative: String) {
        self.update(|batch| {
            batch.paths.insert(relative);
        });
    }

    pub fn rescan(&self) {
        self.update(|batch| batch.rescan = true);
    }

    pub fn settings(&self) {
        self.update(|batch| batch.settings = true);
    }

    /// Ends the thread (pending events are dropped).
    pub fn close(&self) {
        let (lock, wake) = &*self.state;
        lock.lock().unwrap().closed = true;
        wake.notify_all();
    }
}

/// What a path in the vault means to the index: a vault-relative path, the
/// settings file, or nothing (hidden).
#[derive(Debug, PartialEq, Eq)]
pub enum Kind {
    Path(String),
    Settings,
    Ignored,
}

/// Sorts an event's absolute path. `roots` are the vault folder's spellings
/// (as opened and canonical: FSEvents reports `/private/var/…` for `/var/…`).
pub fn classify(roots: &[PathBuf], path: &Path) -> Kind {
    let Some(relative) = roots.iter().find_map(|root| path.strip_prefix(root).ok()) else { return Kind::Ignored };
    let relative = relative.to_string_lossy().replace('\\', "/");
    if relative == ".second-brain/settings.md" || relative == ".second-brain" {
        return Kind::Settings;
    }
    if relative.split('/').any(crate::catalog::hidden) {
        return Kind::Ignored;
    }
    Kind::Path(relative)
}

/// The running watcher: dropping it stops the events.
pub struct Watcher {
    _watcher: notify::RecommendedWatcher,
    debouncer: Debouncer,
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.debouncer.close();
    }
}

/// Watches `root` recursively and calls `sink` with settled batches (on
/// the debouncer's thread).
pub fn watch(root: &Path, sink: impl Fn(Batch) + Send + 'static) -> notify::Result<Watcher> {
    use notify::Watcher as _;
    let debouncer = Debouncer::start(SETTLE, MAX_WAIT, sink);
    let mut roots = vec![root.to_owned()];
    if let Ok(canonical) = root.canonicalize()
        && canonical != root
    {
        roots.push(canonical);
    }
    let events = debouncer.clone();
    let mut watcher = notify::recommended_watcher(move |result: notify::Result<notify::Event>| match result {
        Ok(event) => {
            if event.need_rescan() {
                events.rescan();
                return;
            }
            for path in &event.paths {
                match classify(&roots, path) {
                    Kind::Path(relative) => events.path(relative),
                    Kind::Settings => events.settings(),
                    Kind::Ignored => {}
                }
            }
        }
        Err(error) => {
            log::warn!("vault index: watcher error ({error}); rescanning");
            events.rescan();
        }
    })?;
    watcher.watch(root, notify::RecursiveMode::Recursive)?;
    Ok(Watcher { _watcher: watcher, debouncer })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn batches_settle_and_coalesce() {
        let (tx, rx) = mpsc::channel();
        let debouncer =
            Debouncer::start(Duration::from_millis(60), Duration::from_millis(400), move |batch| tx.send((Instant::now(), batch)).unwrap());
        let started = Instant::now();
        for i in 0..5 {
            debouncer.path(format!("a{}.md", i % 2));
            std::thread::sleep(Duration::from_millis(15));
        }
        let (at, batch) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(batch.paths.into_iter().collect::<Vec<_>>(), ["a0.md", "a1.md"], "one batch, each path once");
        assert!(at - started >= Duration::from_millis(60 + 60), "waited for quiet");
        assert!(rx.recv_timeout(Duration::from_millis(150)).is_err(), "nothing more");
        // Events that never stop still flush by the longest wait.
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(700) {
            debouncer.path("busy.md".into());
            std::thread::sleep(Duration::from_millis(20));
        }
        let (at, batch) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(at - started < Duration::from_millis(600), "flushed within the longest wait");
        assert!(batch.paths.contains("busy.md"));
        debouncer.rescan();
        let (_, batch) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(batch.rescan || rx.recv_timeout(Duration::from_secs(2)).unwrap().1.rescan);
        debouncer.close();
    }

    #[test]
    fn classifies_event_paths() {
        let roots = [PathBuf::from("/v"), PathBuf::from("/private/v")];
        assert_eq!(classify(&roots, Path::new("/v/a/b.md")), Kind::Path("a/b.md".into()));
        assert_eq!(classify(&roots, Path::new("/private/v/x.md")), Kind::Path("x.md".into()));
        assert_eq!(classify(&roots, Path::new("/v/.git/x")), Kind::Ignored);
        assert_eq!(classify(&roots, Path::new("/v/a/node_modules/x.md")), Kind::Ignored);
        assert_eq!(classify(&roots, Path::new("/v/.second-brain/settings.md")), Kind::Settings);
        assert_eq!(classify(&roots, Path::new("/elsewhere/x.md")), Kind::Ignored);
        assert_eq!(classify(&roots, Path::new("/v")), Kind::Path(String::new()));
    }

    /// The real watcher on a temporary folder: a write, a new folder with a
    /// note, a removal, hidden files ignored.
    #[test]
    fn watches_a_folder() {
        let root = std::env::temp_dir().join(format!("vault-index-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".hidden")).unwrap();
        std::fs::write(root.join("a.md"), "one").unwrap();
        let (tx, rx) = mpsc::channel();
        let watcher = watch(&root, move |batch| tx.send(batch).unwrap()).unwrap();
        // FSEvents starts delivering shortly after the stream starts.
        std::thread::sleep(Duration::from_millis(300));
        while rx.try_recv().is_ok() {}
        std::fs::write(root.join("a.md"), "two").unwrap();
        std::fs::create_dir_all(root.join("New")).unwrap();
        std::fs::write(root.join("New/b.md"), "b").unwrap();
        std::fs::write(root.join(".hidden/c.md"), "c").unwrap();
        let mut seen = BTreeSet::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !(seen.contains("a.md") && seen.contains("New/b.md")) && Instant::now() < deadline {
            if let Ok(batch) = rx.recv_timeout(Duration::from_millis(200)) {
                seen.extend(batch.paths);
            }
        }
        assert!(seen.contains("a.md") && seen.contains("New/b.md"), "{seen:?}");
        assert!(!seen.iter().any(|p| p.contains(".hidden")), "{seen:?}");
        std::fs::remove_file(root.join("a.md")).unwrap();
        let mut gone = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        while !gone && Instant::now() < deadline {
            if let Ok(batch) = rx.recv_timeout(Duration::from_millis(200)) {
                gone = batch.paths.contains("a.md");
            }
        }
        assert!(gone);
        drop(watcher);
        let _ = std::fs::remove_dir_all(&root);
    }
}
