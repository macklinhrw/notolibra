//! Importing from other browsers: one framework for every browser and every
//! kind of data, with one importer per (browser family, data kind).
//!
//! ```text
//! profiles::discover()        every profile of every known browser on this machine
//!   └ SourceProfile           Zen's "Default (release)", Firefox's "default-release", …
//! Registry                    the importers the app has
//!   ├ available(profile)      what each can import from that profile (`Probe`)
//!   └ run(request, …)         the chosen kinds, in `DataKind` order, one report
//!       └ Importer::import    reads private copies (`ImportContext`), writes its destination
//! ```
//!
//! # The importer contract
//!
//! Every kind of data is imported by an [`Importer`]. This crate has the
//! Firefox-family importers for bookmarks, history, open tabs, cookies and
//! sites' local storage ([`firefox`]). Cookies and local storage go to a
//! [`cookies::CookieStore`] / [`site_storage::LocalStorageStore`] the app
//! provides (the engine's profile); passwords, autofill and form history
//! will be written elsewhere (the system keychain) and register the same way.
//!
//! **Registering.** The app builds one [`Registry`] (`crates/app/src/browsing/import.rs`,
//! `registry()`) and adds each importer with [`Registry::register`]. An
//! importer is constructed with its destination (a store, a handle to the
//! engine's profile) and keeps it; the framework never knows where data goes.
//! One importer per (`Importer::family`, `Importer::kind`): registering a
//! second replaces the first.
//!
//! **What an importer must do:**
//! 1. **Never write the source profile.** Read only through the
//!    [`ImportContext`]: [`ImportContext::sqlite`] copies a database with its
//!    `-wal` into a private temporary folder and opens the copy;
//!    [`ImportContext::file`] and [`ImportContext::dir`] copy other files.
//!    The source browser may be running and writing while you read. The
//!    copies are shared by the run's importers (one copy of `places.sqlite`
//!    for bookmarks and history) and removed when the run ends.
//! 2. **Be idempotent.** Importing the same profile again must not duplicate
//!    anything. Key what you write on the source's own stable identifiers
//!    (a GUID, a `(host, name, path)` triple) together with
//!    [`ImportContext::source_key`], or on natural keys; update in place when
//!    the source changed. Something the user deleted after an import may come
//!    back on the next import only if that's the sensible reading for the
//!    kind (history visits do; bookmarks don't, see `firefox::bookmarks`).
//! 3. **Report progress and honour cancelling.** Call
//!    [`ImportContext::progress`] at least every few hundred items and check
//!    [`ImportContext::cancelled`] between batches; return
//!    [`ImportError::Cancelled`] when it is set. Write in transactions, so a
//!    cancelled or failed import leaves whole batches.
//! 4. **Run off the UI thread.** [`Registry::run`] is called on a background
//!    thread. An importer that has to reach the main thread (the engine's
//!    cookie store) marshals its work there itself and waits for it.
//! 5. **Fail per kind.** Return an error for your kind only; the run goes on
//!    with the other kinds, and the report shows each kind's result. Put
//!    anything the user should know but that didn't fail the kind ("312
//!    passwords skipped: no username") in [`Outcome::notes`].
//! 6. **Keep secrets out of logs and reports.** Counts and file names only:
//!    no passwords, cookie values or form entries. (Never log page addresses
//!    either: they're the user's history.)
//! 7. **Ask, don't guess.** A Firefox primary password or a keychain prompt
//!    goes through [`ImportContext::ask`], which the app answers with a
//!    dialog (or declines, in which case skip what needs it and say so in
//!    `notes`).
//!
//! **Probing.** [`Importer::probe`] says cheaply whether the profile has
//! anything of the kind (files present, a quick count from a copy if that's
//! cheap); the import dialog shows it beside the kind's checkbox. It must not
//! write anything either.
//!
//! **Other browser families.** Discovery already lists Chromium-family
//! profiles (Chrome, Arc, Brave, Helium, Edge; `profiles`), with no importers
//! yet. A Chromium importer is one more `Importer` with `family()` returning
//! [`Family::Chromium`]; the registry then offers those profiles.

pub mod cookies;
pub mod firefox;
pub mod profiles;
pub mod site_storage;
pub mod snapshot;

pub use profiles::{Browser, Family, SourceProfile, discover};

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// A kind of data an importer brings over. Runs go in this order, so
/// bookmarks exist before history gives their places visit counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DataKind {
    Bookmarks,
    History,
    /// Open tabs, with Zen's workspaces, essentials and pinned tabs.
    OpenTabs,
    Passwords,
    Cookies,
    /// Local storage, IndexedDB and the like, per site.
    SiteStorage,
    /// Saved addresses and payment cards.
    Autofill,
    /// What was typed into forms' fields, for their suggestions.
    FormHistory,
}

impl DataKind {
    pub const ALL: [DataKind; 8] = [
        DataKind::Bookmarks,
        DataKind::History,
        DataKind::OpenTabs,
        DataKind::Passwords,
        DataKind::Cookies,
        DataKind::SiteStorage,
        DataKind::Autofill,
        DataKind::FormHistory,
    ];

    /// The label in the import dialog.
    pub fn label(self) -> &'static str {
        match self {
            DataKind::Bookmarks => "Bookmarks",
            DataKind::History => "Browsing history",
            DataKind::OpenTabs => "Open tabs and workspaces",
            DataKind::Passwords => "Saved passwords",
            DataKind::Cookies => "Cookies (stay signed in)",
            DataKind::SiteStorage => "Site data",
            DataKind::Autofill => "Addresses and cards",
            DataKind::FormHistory => "Form history",
        }
    }

    /// A stable name, for settings and logs.
    pub fn id(self) -> &'static str {
        match self {
            DataKind::Bookmarks => "bookmarks",
            DataKind::History => "history",
            DataKind::OpenTabs => "open-tabs",
            DataKind::Passwords => "passwords",
            DataKind::Cookies => "cookies",
            DataKind::SiteStorage => "site-storage",
            DataKind::Autofill => "autofill",
            DataKind::FormHistory => "form-history",
        }
    }
}

/// What a profile has of an importer's kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Probe {
    /// There is something to import; `detail` is a short count or note for
    /// the dialog ("12,408 pages").
    Available { detail: Option<String> },
    /// Nothing to import, and why ("No places.sqlite in this profile").
    Unavailable(String),
}

impl Probe {
    pub fn available(&self) -> bool {
        matches!(self, Probe::Available { .. })
    }
}

/// What an importer did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// New entries written.
    pub added: u64,
    /// Entries that existed and were brought up to date.
    pub updated: u64,
    /// Entries left alone: already imported and unchanged, deleted here
    /// since, or not importable (each reason belongs in `notes`).
    pub skipped: u64,
    /// What the user should know, without secrets.
    pub notes: Vec<String>,
}

#[derive(Debug)]
pub enum ImportError {
    Cancelled,
    /// The source can't be read (a missing or corrupt file, an unknown schema).
    Source(String),
    /// The destination refused the data.
    Destination(String),
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImportError::Cancelled => write!(f, "Cancelled"),
            ImportError::Source(message) => write!(f, "Couldn’t read it: {message}"),
            ImportError::Destination(message) => write!(f, "Couldn’t save it: {message}"),
        }
    }
}

impl std::error::Error for ImportError {}

impl From<rusqlite::Error> for ImportError {
    /// SQLite errors while reading a source copy. (Map destination errors
    /// with `ImportError::Destination` yourself.)
    fn from(error: rusqlite::Error) -> Self {
        ImportError::Source(error.to_string())
    }
}

/// A question an importer needs the user to answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Question {
    /// A secret, such as Firefox's primary password. The answer is the text.
    Secret { title: String, message: String },
    /// Yes or no. The answer is `Some(String::new())` for yes.
    Confirm { title: String, message: String },
}

/// Answers importers' questions; the app shows a dialog and blocks the
/// import thread until the user answers. `None` declines.
pub trait Prompter: Send + Sync {
    fn ask(&self, question: Question) -> Option<String>;
}

/// A prompter that declines everything (checks, and runs without a window).
pub struct Decline;

impl Prompter for Decline {
    fn ask(&self, _: Question) -> Option<String> {
        None
    }
}

/// One importer: one kind of data from one browser family.
pub trait Importer: Send + Sync {
    fn kind(&self) -> DataKind;
    fn family(&self) -> Family;
    /// Whether the profile has anything of this kind; cheap and read-only.
    fn probe(&self, profile: &SourceProfile) -> Probe;
    /// Imports from the profile into the importer's destination.
    fn import(&self, cx: &ImportContext<'_>) -> Result<Outcome, ImportError>;
}

/// What an importer is given while it runs.
pub struct ImportContext<'a> {
    profile: &'a SourceProfile,
    kind: DataKind,
    snapshots: &'a snapshot::Snapshots,
    events: &'a (dyn Fn(ImportEvent) + Send + Sync),
    cancel: &'a AtomicBool,
    prompter: &'a dyn Prompter,
}

impl<'a> ImportContext<'a> {
    /// A context outside a registry run: an importer's own tests, or a
    /// preview of what it would bring (`firefox::preview_session`).
    pub fn for_test(profile: &'a SourceProfile, kind: DataKind, snapshots: &'a snapshot::Snapshots, cancel: &'a AtomicBool) -> Self {
        static NO_EVENTS: fn(ImportEvent) = |_| {};
        ImportContext { profile, kind, snapshots, events: &NO_EVENTS, cancel, prompter: &Decline }
    }

    pub fn profile(&self) -> &SourceProfile {
        self.profile
    }

    /// The source's stable identity for provenance records
    /// (`"zen:abcd1234.Default (release)"`): the browser's id and the
    /// profile folder's name, the same on every machine and run.
    pub fn source_key(&self) -> String {
        self.profile.key()
    }

    /// A private copy of a SQLite database in the profile (with its `-wal`,
    /// so recent writes are in it), opened from the copy. `Ok(None)` when the
    /// profile has no such file. The copy is made once per run.
    pub fn sqlite(&self, relative: &str) -> Result<Option<rusqlite::Connection>, ImportError> {
        self.snapshots.sqlite(&self.profile.path, relative)
    }

    /// A private copy of a file in the profile; `Ok(None)` when it's missing.
    pub fn file(&self, relative: &str) -> Result<Option<PathBuf>, ImportError> {
        self.snapshots.file(&self.profile.path, relative)
    }

    /// A private copy of a folder in the profile (APFS clones where the
    /// system has them); `Ok(None)` when it's missing.
    pub fn dir(&self, relative: &str) -> Result<Option<PathBuf>, ImportError> {
        self.snapshots.dir(&self.profile.path, relative)
    }

    /// Reports progress: `done` of `total` (None: unknown) items.
    pub fn progress(&self, done: u64, total: Option<u64>) {
        (self.events)(ImportEvent::Progress { kind: self.kind, done, total });
    }

    /// Whether the user cancelled the run.
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// `Err(Cancelled)` once cancelled, for `?` between batches.
    pub fn check_cancelled(&self) -> Result<(), ImportError> {
        if self.cancelled() { Err(ImportError::Cancelled) } else { Ok(()) }
    }

    /// Asks the user (blocks until answered); `None` when declined.
    pub fn ask(&self, question: Question) -> Option<String> {
        self.prompter.ask(question)
    }
}

/// What a run tells its caller as it goes.
#[derive(Clone, Debug)]
pub enum ImportEvent {
    Started(DataKind),
    Progress { kind: DataKind, done: u64, total: Option<u64> },
    Finished(KindReport),
}

/// One kind's result.
#[derive(Clone, Debug)]
pub struct KindReport {
    pub kind: DataKind,
    /// The outcome, or the error's message.
    pub result: Result<Outcome, String>,
    pub duration: Duration,
}

/// A run's results, in the order the kinds ran.
#[derive(Clone, Debug)]
pub struct ImportReport {
    pub profile: SourceProfile,
    pub kinds: Vec<KindReport>,
    pub cancelled: bool,
}

impl ImportReport {
    /// One line per kind for the dialog: "Bookmarks: 1,204 added, 3 updated".
    pub fn summary(&self) -> Vec<String> {
        self.kinds
            .iter()
            .map(|report| match &report.result {
                Ok(outcome) => {
                    let mut parts = vec![format!("{} added", outcome.added)];
                    if outcome.updated > 0 {
                        parts.push(format!("{} updated", outcome.updated));
                    }
                    if outcome.skipped > 0 {
                        parts.push(format!("{} already here or skipped", outcome.skipped));
                    }
                    format!("{}: {}", report.kind.label(), parts.join(", "))
                }
                Err(message) => format!("{}: {message}", report.kind.label()),
            })
            .collect()
    }
}

/// What to import.
#[derive(Clone, Debug)]
pub struct ImportRequest {
    pub profile: SourceProfile,
    pub kinds: Vec<DataKind>,
}

/// The app's importers.
#[derive(Default, Clone)]
pub struct Registry {
    importers: Vec<Arc<dyn Importer>>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an importer, replacing one of the same family and kind.
    pub fn register(&mut self, importer: Arc<dyn Importer>) {
        self.importers.retain(|existing| (existing.family(), existing.kind()) != (importer.family(), importer.kind()));
        self.importers.push(importer);
    }

    pub fn importer(&self, family: Family, kind: DataKind) -> Option<Arc<dyn Importer>> {
        self.importers.iter().find(|i| i.family() == family && i.kind() == kind).cloned()
    }

    /// Whether any importer reads this family (the dialog lists only those
    /// browsers' profiles).
    pub fn supports(&self, family: Family) -> bool {
        self.importers.iter().any(|i| i.family() == family)
    }

    /// The kinds the profile's family has importers for, in run order, with
    /// what each found.
    pub fn available(&self, profile: &SourceProfile) -> Vec<(DataKind, Probe)> {
        let mut kinds: Vec<(DataKind, Probe)> =
            self.importers.iter().filter(|i| i.family() == profile.browser.family).map(|i| (i.kind(), i.probe(profile))).collect();
        kinds.sort_by_key(|(kind, _)| *kind);
        kinds
    }

    /// Runs the request's kinds in `DataKind` order, each with its importer,
    /// sharing one set of private copies. Blocks; call it off the UI thread.
    /// After a cancel, the remaining kinds are reported as cancelled.
    pub fn run(
        &self,
        request: &ImportRequest,
        events: &(dyn Fn(ImportEvent) + Send + Sync),
        cancel: &AtomicBool,
        prompter: &dyn Prompter,
    ) -> ImportReport {
        let snapshots = snapshot::Snapshots::new();
        let mut kinds = request.kinds.clone();
        kinds.sort();
        kinds.dedup();
        let mut report = ImportReport { profile: request.profile.clone(), kinds: Vec::new(), cancelled: false };
        for kind in kinds {
            let started = Instant::now();
            events(ImportEvent::Started(kind));
            let result = match self.importer(request.profile.browser.family, kind) {
                _ if cancel.load(Ordering::Relaxed) => Err(ImportError::Cancelled),
                None => Err(ImportError::Source(format!("{} can’t be imported from {} yet", kind.label(), request.profile.browser.name))),
                Some(importer) => {
                    let cx = ImportContext { profile: &request.profile, kind, snapshots: &snapshots, events, cancel, prompter };
                    importer.import(&cx)
                }
            };
            if matches!(result, Err(ImportError::Cancelled)) {
                report.cancelled = true;
            }
            let kind_report = KindReport { kind, result: result.map_err(|error| error.to_string()), duration: started.elapsed() };
            match &kind_report.result {
                Ok(outcome) => log::info!(
                    "import {} from {}: {} added, {} updated, {} skipped in {:.1} s",
                    kind.id(),
                    request.profile.browser.id,
                    outcome.added,
                    outcome.updated,
                    outcome.skipped,
                    kind_report.duration.as_secs_f64()
                ),
                Err(message) => log::warn!("import {} from {}: {message}", kind.id(), request.profile.browser.id),
            }
            events(ImportEvent::Finished(kind_report.clone()));
            report.kinds.push(kind_report);
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Fake {
        kind: DataKind,
        fail: bool,
        ran: Arc<Mutex<Vec<DataKind>>>,
    }

    impl Importer for Fake {
        fn kind(&self) -> DataKind {
            self.kind
        }
        fn family(&self) -> Family {
            Family::Firefox
        }
        fn probe(&self, _: &SourceProfile) -> Probe {
            Probe::Available { detail: None }
        }
        fn import(&self, cx: &ImportContext<'_>) -> Result<Outcome, ImportError> {
            self.ran.lock().unwrap().push(self.kind);
            cx.progress(1, Some(1));
            if self.fail { Err(ImportError::Source("broken".into())) } else { Ok(Outcome { added: 2, ..Default::default() }) }
        }
    }

    fn profile() -> SourceProfile {
        SourceProfile {
            browser: profiles::browser("zen").unwrap(),
            name: "Default".into(),
            path: "/nonexistent/abc.Default".into(),
            default: true,
        }
    }

    #[test]
    fn runs_kinds_in_order_and_isolates_failures() {
        let ran = Arc::new(Mutex::new(Vec::new()));
        let mut registry = Registry::new();
        for (kind, fail) in [(DataKind::History, true), (DataKind::Cookies, false), (DataKind::Bookmarks, false)] {
            registry.register(Arc::new(Fake { kind, fail, ran: ran.clone() }));
        }
        let events = Mutex::new(Vec::new());
        let request = ImportRequest {
            profile: profile(),
            kinds: vec![DataKind::Cookies, DataKind::History, DataKind::Bookmarks, DataKind::Passwords],
        };
        let report = registry.run(&request, &|event| events.lock().unwrap().push(format!("{event:?}")), &AtomicBool::new(false), &Decline);
        assert_eq!(*ran.lock().unwrap(), [DataKind::Bookmarks, DataKind::History, DataKind::Cookies]);
        let results: Vec<(DataKind, bool)> = report.kinds.iter().map(|k| (k.kind, k.result.is_ok())).collect();
        assert_eq!(
            results,
            [(DataKind::Bookmarks, true), (DataKind::History, false), (DataKind::Passwords, false), (DataKind::Cookies, true)]
        );
        assert!(report.summary()[0].starts_with("Bookmarks: 2 added"));
        assert_eq!(events.lock().unwrap().iter().filter(|e| e.starts_with("Progress")).count(), 3);
    }

    #[test]
    fn cancelling_stops_the_remaining_kinds() {
        let ran = Arc::new(Mutex::new(Vec::new()));
        let mut registry = Registry::new();
        registry.register(Arc::new(Fake { kind: DataKind::History, fail: false, ran: ran.clone() }));
        let request = ImportRequest { profile: profile(), kinds: vec![DataKind::History] };
        let report = registry.run(&request, &|_| {}, &AtomicBool::new(true), &Decline);
        assert!(report.cancelled);
        assert!(ran.lock().unwrap().is_empty());
    }

    #[test]
    fn registering_again_replaces() {
        let ran = Arc::new(Mutex::new(Vec::new()));
        let mut registry = Registry::new();
        registry.register(Arc::new(Fake { kind: DataKind::History, fail: true, ran: ran.clone() }));
        registry.register(Arc::new(Fake { kind: DataKind::History, fail: false, ran: ran.clone() }));
        assert_eq!(registry.available(&profile()).len(), 1);
        let request = ImportRequest { profile: profile(), kinds: vec![DataKind::History] };
        assert!(registry.run(&request, &|_| {}, &AtomicBool::new(false), &Decline).kinds[0].result.is_ok());
    }
}
