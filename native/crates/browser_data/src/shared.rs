//! The app's SQLite store (`browser_data::Store`, `browser-data.sqlite` in
//! the support folder), shared by the process: the browser's history and
//! bookmarks' ranking, and the few settings kept outside the vault (the
//! look's blur, audio levels: `app_core::app_store`, which the browser
//! applet connects to this).
//! It opens at launch; if it can't, an in-memory store stands in for the
//! session and the log says why. Writes go to one background thread in
//! order ([`submit`]); reads run on gpui's background executor. See
//! docs/browser-data.md.

use crate::Store;
use std::path::Path;
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// A write for the writer thread.
type Job = Box<dyn FnOnce(&Store) + Send>;

struct Shared {
    store: Store,
    writer: Mutex<Sender<Job>>,
}

static SHARED: OnceLock<Shared> = OnceLock::new();

/// Opens the store in `support_dir` and starts its writer. Call once at launch.
pub fn init(support_dir: &Path) {
    let path = support_dir.join(crate::store::FILE_NAME);
    let store = Store::open(&path).unwrap_or_else(|error| {
        log::error!("browser data: can’t open {}: {error}; this session’s history and bookmarks won’t be kept", path.display());
        Store::in_memory().expect("an in-memory store")
    });
    let (sender, receiver) = std::sync::mpsc::channel::<Job>();
    let writer_store = store.clone();
    std::thread::Builder::new()
        .name("browser-data-writer".into())
        .spawn(move || {
            for job in receiver {
                job(&writer_store);
            }
        })
        .expect("start the browser data writer");
    let _ = SHARED.set(Shared { store, writer: Mutex::new(sender) });
}


/// The store (in memory if `init` hasn't run, as in unit tests).
pub fn store() -> Store {
    match SHARED.get() {
        Some(shared) => shared.store.clone(),
        None => {
            static FALLBACK: OnceLock<Store> = OnceLock::new();
            FALLBACK.get_or_init(|| Store::in_memory().expect("an in-memory store")).clone()
        }
    }
}

/// Runs a write on the store's writer thread, after the ones before it.
pub fn submit(job: impl FnOnce(&Store) + Send + 'static) {
    match SHARED.get() {
        Some(shared) => {
            let _ = shared.writer.lock().unwrap().send(Box::new(job));
        }
        None => job(&store()),
    }
}

/// Waits until the writes submitted so far are done (checks, and quitting).
pub fn flush() {
    let (done, wait) = std::sync::mpsc::channel();
    submit(move |_| {
        let _ = done.send(());
    });
    let _ = wait.recv_timeout(Duration::from_secs(5));
}

