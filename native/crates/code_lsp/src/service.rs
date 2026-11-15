//! Language intelligence from real language servers
//! (`electron/code/language-servers.ts`): one process per (server, project
//! root), started when the first file needs it, stopped a while after the
//! last one closes, restarted after a crash (up to three times in five
//! minutes). Positions the servers speak are converted through a mirror of
//! each document, and answers computed for an older version are carried to
//! the text as it is when they arrive.
//!
//! Paths are vault-relative; `absolute` is where the file is on disk.
//! Offsets are UTF-8 bytes. Every answer and event carries the document
//! version it is valid in: the mirror's version, which starts at 1 when a
//! document opens and grows by one with each [`LanguageServers::change`].
//!
//! Threads: starting a server (finding it, spawning it, `initialize`), pull
//! diagnostics, idle stops and restarts each run on short-lived threads of
//! their own; the client's reader thread delivers notifications. All of
//! them meet in one mutex that is never held while waiting on a server.
//! Events go to `on_event`, which is called with that mutex held, so it
//! must only queue them (the app sends them to its UI thread).

use crate::client::{ClientOptions, LspClient};
use crate::convert::{
    self, Bias, CompletionList, Diagnostic, Edit, Location, Patch, Position, SignatureHelp, View, file_uri, path_of_uri, position_at,
};
use crate::servers::{ServerChoices, ServerSpec, Source, Surface, Toolchain, project_root};
use crate::slot;
use ropey::Rope;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// A server's state for a document, as the status bar shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// No server covers the language (JSON, CSS, HTML, shell).
    None,
    Starting,
    Ready,
    Missing,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerState {
    pub language_id: String,
    pub server: Option<String>,
    pub status: Status,
    pub message: Option<String>,
}

impl ServerState {
    fn none(language_id: &str) -> ServerState {
        ServerState { language_id: language_id.to_owned(), server: None, status: Status::None, message: None }
    }
}

/// What the service tells the app.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A document's problems, in offsets valid at `version`.
    Diagnostics {
        path: String,
        version: u64,
        diagnostics: Vec<Diagnostic>,
    },
    State {
        path: String,
        state: ServerState,
    },
}

/// How a completion request came about (`CompletionTrigger`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// Typing a name, or ⌃Space.
    Invoked,
    /// One of the server's trigger characters.
    Character(String),
    /// Typing on while the last list was incomplete.
    Incomplete,
}

/// Settings → Code's row for a server.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub languages: &'static [&'static str],
    pub source: Source,
    pub path: Option<PathBuf>,
    pub available: bool,
    /// Found in an Electron app's bundle.
    pub bundled: bool,
    pub install: Option<&'static str>,
}

/// A hover reply's `contents`, untouched, and the server that sent it.
#[derive(Clone, Debug, PartialEq)]
pub struct HoverReply {
    pub contents: Value,
    pub server: &'static str,
}

/// An answer, with the version of the text its offsets are valid in.
#[derive(Clone, Debug, PartialEq)]
pub struct Versioned<T> {
    pub version: u64,
    pub value: T,
}

pub struct Options {
    /// The vault folder: project roots never go above it.
    pub vault: PathBuf,
    /// Where servers keep data of ours (jdtls's workspaces).
    pub data_dir: PathBuf,
    pub toolchain: Arc<Toolchain>,
    pub servers: Vec<ServerSpec>,
    /// How long a server outlives its last document.
    pub idle: Duration,
    pub restart_delay: Duration,
    pub pull_delay: Duration,
    pub on_event: Arc<dyn Fn(Event) + Send + Sync>,
}

impl Options {
    /// The Electron defaults: a minute idle, 300 ms before a restart, pulls
    /// 250 ms after typing pauses.
    pub fn new(vault: PathBuf, data_dir: PathBuf, toolchain: Arc<Toolchain>, on_event: Arc<dyn Fn(Event) + Send + Sync>) -> Options {
        Options {
            vault,
            data_dir,
            toolchain,
            servers: crate::servers::default_servers(),
            idle: Duration::from_secs(60),
            restart_delay: Duration::from_millis(300),
            pull_delay: Duration::from_millis(250),
            on_event,
        }
    }
}

const HISTORY_LIMIT: usize = 24;
const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(120);

struct Revision {
    version: u64,
    before: Rope,
    patches: Vec<Patch>,
}

struct Doc {
    /// Tells a reopened document from the one a request was made for.
    serial: u64,
    language_id: String,
    uri: String,
    lsp_language: String,
    /// What the server has been told; its version is the LSP version.
    mirror: Rope,
    version: u64,
    revisions: VecDeque<Revision>,
    server: Option<String>,
    /// The current server process has the document open.
    opened: bool,
    pull_generation: u64,
    /// Where it's edited (its server can be chosen per surface).
    surface: Surface,
}

impl Doc {
    /// Applies patches; returns them as incremental LSP changes, each range
    /// measured before its own patch.
    fn edit(&mut self, patches: &[Patch], measure: bool) -> Vec<Value> {
        let before = self.mirror.clone();
        let changes = patches
            .iter()
            .map(|patch| {
                let len = self.mirror.len_bytes();
                let (start, end) = (patch.start.min(len), patch.end.min(len).max(patch.start.min(len)));
                let change = if measure {
                    let range =
                        json!({ "start": position_at(&self.mirror, start).to_json(), "end": position_at(&self.mirror, end).to_json() });
                    json!({ "range": range, "text": patch.text })
                } else {
                    Value::Null
                };
                let (from, to) = (self.mirror.byte_to_char(start), self.mirror.byte_to_char(end));
                self.mirror.remove(from..to);
                self.mirror.insert(from, &patch.text);
                change
            })
            .collect();
        self.version += 1;
        self.revisions.push_back(Revision { version: self.version, before, patches: patches.to_vec() });
        if self.revisions.len() > HISTORY_LIMIT {
            self.revisions.pop_front();
        }
        changes
    }

    /// The text as it was at `version`, with the patches since; `None` when
    /// too many edits have happened since.
    fn view(&self, version: u64) -> Option<View> {
        if version > self.version {
            return None;
        }
        if version == self.version {
            return Some(View::current(self.mirror.clone()));
        }
        let first = self.revisions.iter().find(|r| r.version == version + 1)?;
        let patches = self.revisions.iter().filter(|r| r.version > version).flat_map(|r| r.patches.iter().cloned()).collect();
        Some(View { text: first.before.clone(), patches })
    }

    /// Where `offset` (valid at `from`) is now.
    fn carry(&self, offset: usize, from: u64) -> Option<usize> {
        let view = self.view(from)?;
        Some(view.map(offset.min(view.text.len_bytes()), Bias::Right))
    }
}

struct Process {
    spec: ServerSpec,
    root: PathBuf,
    marked: bool,
    status: Status,
    message: Option<String>,
    capabilities: Value,
    client: Option<LspClient>,
    generation: u64,
    crashes: Vec<Instant>,
    stopped: bool,
    docs: BTreeSet<String>,
    /// Rust files outside any Cargo project, handed to rust-analyzer.
    detached: Arc<Mutex<Vec<String>>>,
    waiters: Vec<slot::Sender<Option<LspClient>>>,
    idle_generation: u64,
}

impl Process {
    fn state(&self, language_id: &str) -> ServerState {
        ServerState {
            language_id: language_id.to_owned(),
            server: Some(self.spec.name.to_owned()),
            status: self.status,
            message: self.message.clone(),
        }
    }

    fn capability(&self, name: &str) -> bool {
        self.capabilities.get(name).is_some_and(|c| !c.is_null() && c != &Value::Bool(false))
    }

    /// `textDocumentSync`'s change kind: 0 none, 1 full, 2 incremental.
    fn sync_kind(&self) -> u64 {
        match self.capabilities.get("textDocumentSync") {
            Some(Value::Number(kind)) => kind.as_u64().unwrap_or(1),
            Some(Value::Object(sync)) => sync.get("change").and_then(Value::as_u64).unwrap_or(1),
            _ => 1,
        }
    }

    fn settle(&mut self, client: Option<LspClient>) {
        for waiter in self.waiters.drain(..) {
            waiter.send(client.clone());
        }
    }
}

struct Inner {
    docs: HashMap<String, Doc>,
    processes: HashMap<String, Process>,
    by_absolute: HashMap<PathBuf, String>,
    next_serial: u64,
}

struct Shared {
    options: Options,
    inner: Mutex<Inner>,
    /// The Python each folder's code runs on (a notebook's kernel), given
    /// to Pyright when it asks (`workspace/configuration`, `python`), so
    /// imports resolve in that environment. Newest last.
    pythons: Arc<Mutex<Vec<(PathBuf, PathBuf)>>>,
    /// Which server each language uses ([`ServerChoices`]).
    choices: Mutex<ServerChoices>,
    /// Whether each server can be started here, as last looked (Automatic's choice).
    available: Mutex<HashMap<&'static str, bool>>,
}

/// The Python registered for a configuration scope: the newest whose folder
/// is inside the scope or holds it.
fn python_for(pythons: &[(PathBuf, PathBuf)], scope: Option<&Path>) -> Option<PathBuf> {
    pythons
        .iter()
        .rev()
        .find(|(folder, _)| scope.is_none_or(|s| folder.starts_with(s) || s.starts_with(folder)))
        .map(|(_, python)| python.clone())
}

/// The language service for one vault. Cheap to clone; every clone is the
/// same service.
#[derive(Clone)]
pub struct LanguageServers {
    shared: Arc<Shared>,
}

impl LanguageServers {
    pub fn new(options: Options) -> LanguageServers {
        let toolchain = options.toolchain.clone();
        // The login shell's PATH while the window is still opening.
        std::thread::spawn(move || {
            toolchain.search_path();
        });
        LanguageServers {
            shared: Arc::new(Shared {
                options,
                inner: Mutex::new(Inner { docs: HashMap::new(), processes: HashMap::new(), by_absolute: HashMap::new(), next_serial: 1 }),
                pythons: Arc::new(Mutex::new(Vec::new())),
                choices: Mutex::new(ServerChoices::default()),
                available: Mutex::new(HashMap::new()),
            }),
        }
    }

    /// Whether a server can be started here (looked for once, then remembered).
    fn is_available(&self, spec: &ServerSpec) -> bool {
        if let Some(known) = self.shared.available.lock().unwrap().get(spec.id) {
            return *known;
        }
        let found = (spec.resolve)(&self.shared.options.toolchain).is_some();
        self.shared.available.lock().unwrap().insert(spec.id, found);
        found
    }

    /// The server for a language on a surface: the one chosen, else the
    /// first installed one listed for it (else the first, which then says
    /// it's missing and how to install it).
    pub fn pick(&self, language: &str, surface: Surface) -> Option<ServerSpec> {
        let servers = &self.shared.options.servers;
        let named = self.shared.choices.lock().unwrap().named(language, surface).map(str::to_owned);
        if let Some(spec) = named.and_then(|id| servers.iter().find(|s| s.id == id && s.languages.contains(&language))) {
            return Some(spec.clone());
        }
        let candidates: Vec<&ServerSpec> = servers.iter().filter(|s| s.languages.contains(&language)).collect();
        candidates.iter().find(|s| self.is_available(s)).or(candidates.first()).map(|s| (*s).clone())
    }

    /// The server [`Self::pick`] gives, and whether it was chosen (not automatic).
    pub fn chosen(&self, language: &str, surface: Surface) -> (Option<&'static str>, bool) {
        let named = self.shared.choices.lock().unwrap().named(language, surface).is_some();
        (self.pick(language, surface).map(|s| s.id), named)
    }

    pub fn choices(&self) -> ServerChoices {
        self.shared.choices.lock().unwrap().clone()
    }

    /// New server choices: every open document whose server changes moves
    /// to its new one (its text and version kept).
    pub fn set_choices(&self, choices: ServerChoices) {
        {
            let mut current = self.shared.choices.lock().unwrap();
            if *current == choices {
                return;
            }
            *current = choices;
        }
        let moving: Vec<String> = {
            let inner = self.shared.inner.lock().unwrap();
            inner
                .docs
                .iter()
                .filter(|(_, doc)| {
                    let now = doc.server.as_ref().and_then(|key| inner.processes.get(key)).map(|p| p.spec.id);
                    let want = self.pick(&doc.language_id, doc.surface).map(|s| s.id);
                    now != want
                })
                .map(|(path, _)| path.clone())
                .collect()
        };
        for path in moving {
            self.reopen(&path);
        }
    }

    /// A document closed and opened again (on the server it should have now).
    fn reopen(&self, path: &str) {
        let (absolute, language, text, version, surface) = {
            let inner = self.shared.inner.lock().unwrap();
            let Some(doc) = inner.docs.get(path) else { return };
            let Some(absolute) = convert::path_of_uri(&doc.uri) else { return };
            (absolute, doc.language_id.clone(), doc.mirror.clone(), doc.version, doc.surface)
        };
        self.open_in(path, &absolute, &language, text, version, surface);
    }

    /// Code in `folder` runs on `python` (a notebook's kernel): Pyright
    /// resolves imports there. `None` forgets it. Running Pyrights are told
    /// to read their configuration again.
    pub fn set_python(&self, folder: &Path, python: Option<&Path>) {
        {
            let mut pythons = self.shared.pythons.lock().unwrap();
            pythons.retain(|(f, _)| f != folder);
            if let Some(python) = python {
                pythons.push((folder.to_owned(), python.to_owned()));
            }
        }
        let mut inner = self.shared.inner.lock().unwrap();
        for process in inner.processes.values().filter(|p| p.spec.id == "pyright") {
            if let Some(client) = &process.client {
                client.notify("workspace/didChangeConfiguration", json!({ "settings": null }));
            }
        }
        // ty reads the environment when it starts: its servers for this
        // folder start again, their documents with them.
        let keys: Vec<String> = inner
            .processes
            .iter()
            .filter(|(_, p)| p.spec.id == "ty" && (p.root.starts_with(folder) || folder.starts_with(&p.root)))
            .map(|(k, _)| k.clone())
            .collect();
        let mut paths = Vec::new();
        for key in keys {
            if let Some(process) = inner.processes.get(&key) {
                paths.extend(process.docs.iter().cloned());
            }
            self.stop(&mut inner, &key);
        }
        drop(inner);
        for path in paths {
            self.reopen(&path);
        }
    }

    pub fn vault(&self) -> &Path {
        &self.shared.options.vault
    }

    // Documents.

    /// Opens a document at version 1. A server for its language starts if
    /// none is running for its project.
    pub fn open(&self, path: &str, absolute: &Path, language_id: &str, text: Rope) {
        self.open_at(path, absolute, language_id, text, 1);
    }

    /// Opens a document whose text is already at `version` (an editor that
    /// had it open without a server), so answers' versions stay the editor's.
    pub fn open_at(&self, path: &str, absolute: &Path, language_id: &str, text: Rope, version: u64) {
        self.open_in(path, absolute, language_id, text, version, Surface::File);
    }

    /// [`Self::open_at`] for a document edited on `surface` (a notebook's
    /// joined cells), whose server can be chosen apart from files'.
    pub fn open_in(&self, path: &str, absolute: &Path, language_id: &str, text: Rope, version: u64, surface: Surface) {
        self.close(path);
        let spec = self.pick(language_id, surface);
        let shared = &self.shared;
        let mut inner = shared.inner.lock().unwrap();
        let serial = inner.next_serial;
        inner.next_serial += 1;
        let doc = Doc {
            serial,
            language_id: language_id.to_owned(),
            uri: file_uri(absolute),
            lsp_language: spec.as_ref().map_or_else(|| language_id.to_owned(), |spec| spec.lsp_language(language_id, absolute)),
            mirror: text,
            version: version.max(1),
            revisions: VecDeque::new(),
            server: None,
            opened: false,
            pull_generation: 0,
            surface,
        };
        inner.docs.insert(path.to_owned(), doc);
        inner.by_absolute.insert(absolute.to_owned(), path.to_owned());
        if let Ok(real) = std::fs::canonicalize(absolute) {
            inner.by_absolute.insert(real, path.to_owned());
        }
        let Some(spec) = spec else {
            (shared.options.on_event)(Event::State { path: path.to_owned(), state: ServerState::none(language_id) });
            return;
        };
        let (root, marked) = project_root(&spec.markers, absolute, &shared.options.vault);
        let key = format!("{}\0{}", spec.id, root.display());
        if !inner.processes.contains_key(&key) {
            inner.processes.insert(
                key.clone(),
                Process {
                    spec,
                    root,
                    marked,
                    status: Status::Starting,
                    message: None,
                    capabilities: Value::Null,
                    client: None,
                    generation: 0,
                    crashes: Vec::new(),
                    stopped: false,
                    docs: BTreeSet::new(),
                    detached: Arc::new(Mutex::new(Vec::new())),
                    waiters: Vec::new(),
                    idle_generation: 0,
                },
            );
            self.start(&mut inner, &key);
        }
        self.attach(&mut inner, path, &key, absolute);
    }

    fn attach(&self, inner: &mut Inner, path: &str, key: &str, absolute: &Path) {
        let Some(process) = inner.processes.get_mut(key) else { return };
        process.idle_generation += 1;
        process.docs.insert(path.to_owned());
        if process.spec.id == "rust-analyzer" && !process.marked {
            let absolute = absolute.to_string_lossy().into_owned();
            let mut detached = process.detached.lock().unwrap();
            if !detached.contains(&absolute) {
                detached.push(absolute);
                drop(detached);
                // rust-analyzer reads detachedFiles from its configuration.
                if let Some(client) = &process.client {
                    client.notify("workspace/didChangeConfiguration", json!({ "settings": null }));
                }
            }
        }
        let ready = process.status == Status::Ready && process.client.is_some();
        let state = process.state(&inner.docs[path].language_id);
        if let Some(doc) = inner.docs.get_mut(path) {
            doc.server = Some(key.to_owned());
        }
        // The document hears which server it's on, even one already running
        // (a document moved to another server must learn it).
        (self.shared.options.on_event)(Event::State { path: path.to_owned(), state });
        if ready {
            self.send_open(inner, path);
        }
    }

    /// Edits to an open document, in order, each in the coordinates the ones
    /// before it left. The version grows by one.
    pub fn change(&self, path: &str, patches: &[Patch]) {
        if patches.is_empty() {
            return;
        }
        let mut inner = self.shared.inner.lock().unwrap();
        let Some(doc) = inner.docs.get(path) else { return };
        let process = doc.server.as_ref().and_then(|key| inner.processes.get(key));
        let client = process.and_then(|p| p.client.clone());
        let kind = process.map_or(1, Process::sync_kind);
        let opened = doc.opened;
        let incremental = client.is_some() && opened && kind == 2;
        let Some(doc) = inner.docs.get_mut(path) else { return };
        let changes = doc.edit(patches, incremental);
        let (uri, version) = (doc.uri.clone(), doc.version);
        let Some(client) = client.filter(|_| opened && kind != 0) else { return };
        let content = if incremental { Value::Array(changes) } else { json!([{ "text": doc.mirror.to_string() }]) };
        client.notify("textDocument/didChange", json!({ "textDocument": { "uri": uri, "version": version }, "contentChanges": content }));
        self.schedule_pull(&mut inner, path);
    }

    /// The document was written to disk.
    pub fn saved(&self, path: &str) {
        let mut inner = self.shared.inner.lock().unwrap();
        let Some(doc) = inner.docs.get(path) else { return };
        let Some(process) = doc.server.as_ref().and_then(|key| inner.processes.get(key)) else { return };
        let Some(client) = process.client.clone().filter(|_| doc.opened) else { return };
        let include = process
            .capabilities
            .get("textDocumentSync")
            .and_then(|s| s.get("save"))
            .and_then(|s| s.get("includeText"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut params = json!({ "textDocument": { "uri": doc.uri } });
        if include {
            params["text"] = Value::String(doc.mirror.to_string());
        }
        client.notify("textDocument/didSave", params);
        self.schedule_pull(&mut inner, path);
    }

    pub fn close(&self, path: &str) {
        let mut inner = self.shared.inner.lock().unwrap();
        let Some(doc) = inner.docs.remove(path) else { return };
        inner.by_absolute.retain(|_, p| p != path);
        let Some(key) = doc.server.clone() else { return };
        let idle = self.shared.options.idle;
        let Some(process) = inner.processes.get_mut(&key) else { return };
        process.docs.remove(path);
        if doc.opened
            && let Some(client) = &process.client
        {
            client.notify("textDocument/didClose", json!({ "textDocument": { "uri": doc.uri } }));
        }
        if !process.docs.is_empty() {
            return;
        }
        // A server that never ran has nothing worth keeping; a running one
        // stays a while for the next file.
        let live = matches!(process.status, Status::Ready | Status::Starting);
        process.idle_generation += 1;
        let generation = process.idle_generation;
        let delay = if live { idle } else { Duration::ZERO };
        let weak = Arc::downgrade(&self.shared);
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            let Some(shared) = weak.upgrade() else { return };
            let this = LanguageServers { shared };
            let mut inner = this.shared.inner.lock().unwrap();
            if inner.processes.get(&key).is_some_and(|p| p.idle_generation == generation && p.docs.is_empty()) {
                this.stop(&mut inner, &key);
            }
        });
    }

    /// A document's server state.
    pub fn state(&self, path: &str) -> ServerState {
        let inner = self.shared.inner.lock().unwrap();
        let Some(doc) = inner.docs.get(path) else { return ServerState::none("plaintext") };
        match doc.server.as_ref().and_then(|key| inner.processes.get(key)) {
            Some(process) => process.state(&doc.language_id),
            None => ServerState::none(&doc.language_id),
        }
    }

    /// The characters that open completion and signature help in a
    /// document. Before the server answers `initialize` its triggers aren't
    /// known; "." and "(" are right nearly everywhere.
    pub fn triggers(&self, path: &str) -> (Vec<String>, Vec<String>) {
        let inner = self.shared.inner.lock().unwrap();
        let Some(process) = inner.docs.get(path).and_then(|doc| doc.server.as_ref()).and_then(|key| inner.processes.get(key)) else {
            return (Vec::new(), Vec::new());
        };
        match process.status {
            Status::Starting => (vec![".".into()], vec!["(".into(), ",".into()]),
            Status::Ready => {
                let strings = |value: Option<&Value>| -> Vec<String> {
                    value
                        .and_then(Value::as_array)
                        .map(|list| list.iter().filter_map(Value::as_str).map(str::to_owned).collect())
                        .unwrap_or_default()
                };
                let completion = strings(process.capabilities.get("completionProvider").and_then(|c| c.get("triggerCharacters")));
                let help = process.capabilities.get("signatureHelpProvider");
                let mut signature = strings(help.and_then(|h| h.get("triggerCharacters")));
                for extra in strings(help.and_then(|h| h.get("retriggerCharacters"))) {
                    if !signature.contains(&extra) {
                        signature.push(extra);
                    }
                }
                (completion, signature)
            }
            _ => (Vec::new(), Vec::new()),
        }
    }

    // The server's side.

    fn start(&self, inner: &mut Inner, key: &str) {
        let Some(process) = inner.processes.get_mut(key) else { return };
        process.generation += 1;
        let generation = process.generation;
        process.status = Status::Starting;
        process.message = None;
        self.emit_states(inner, key);
        let weak = Arc::downgrade(&self.shared);
        let key = key.to_owned();
        std::thread::Builder::new()
            .name("lsp start".into())
            .spawn(move || {
                if let Some(shared) = weak.upgrade() {
                    LanguageServers { shared }.run_start(&key, generation);
                }
            })
            .ok();
    }

    /// Finds the server, spawns it and initialises it (on its own thread).
    fn run_start(&self, key: &str, generation: u64) {
        let (spec, root, marked, detached) = {
            let inner = self.shared.inner.lock().unwrap();
            let Some(process) = inner.processes.get(key) else { return };
            (process.spec.clone(), process.root.clone(), process.marked, process.detached.clone())
        };
        let launch = (spec.resolve)(&self.shared.options.toolchain);
        let current = |inner: &Inner| inner.processes.get(key).is_some_and(|p| !p.stopped && p.generation == generation);
        let Some(launch) = launch else {
            let mut inner = self.shared.inner.lock().unwrap();
            if !current(&inner) {
                return;
            }
            let process = inner.processes.get_mut(key).unwrap();
            process.status = Status::Missing;
            process.message = Some(match (spec.source, spec.install) {
                (Source::Bundled, Some(install)) => {
                    format!("{} was not found. Install it with: {install}. Notolibra ships it, so its copy may be missing.", spec.name)
                }
                (_, Some(install)) => format!("{} was not found. Install it with: {install}", spec.name),
                _ => format!("{} was not found.", spec.name),
            });
            process.settle(None);
            self.emit_states(&inner, key);
            return;
        };
        let mut args = launch.args.clone();
        args.extend(spec.extra_arguments(&root, &self.shared.options.data_dir));
        let weak: Weak<Shared> = Arc::downgrade(&self.shared);
        let (notify_weak, exit_weak) = (weak.clone(), weak.clone());
        let (notify_key, exit_key) = (key.to_owned(), key.to_owned());
        let rust_analyzer = spec.id == "rust-analyzer";
        let (question_root, question_detached) = (root.clone(), detached.clone());
        let question_pythons = self.shared.pythons.clone();
        let pyright = spec.id == "pyright";
        let options = ClientOptions {
            env: {
                // ty reads the environment it checks against from these (a
                // notebook's kernel: its conda environment or virtualenv).
                let mut env = launch.env.clone();
                if spec.id == "ty"
                    && let Some(python) = python_for(&self.shared.pythons.lock().unwrap(), Some(&root))
                    && let Some(prefix) = python.parent().and_then(Path::parent)
                {
                    let name = if prefix.join("conda-meta").is_dir() { "CONDA_PREFIX" } else { "VIRTUAL_ENV" };
                    env.push((name.into(), prefix.to_string_lossy().into_owned()));
                }
                env
            },
            on_notification: Arc::new(move |method: &str, params: Value| {
                if let Some(shared) = notify_weak.upgrade() {
                    LanguageServers { shared }.notification(&notify_key, generation, method, params);
                }
            }),
            on_request: Arc::new(move |method: &str, params: &Value| {
                let name = question_root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "workspace".into());
                match method {
                    "workspace/workspaceFolders" => Some(json!([{ "uri": file_uri(&question_root), "name": name }])),
                    "workspace/configuration" if pyright => {
                        let items = params.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
                        let pythons = question_pythons.lock().unwrap().clone();
                        Some(Value::Array(
                            items
                                .iter()
                                .map(|item| {
                                    let scope = item.get("scopeUri").and_then(Value::as_str).and_then(convert::path_of_uri);
                                    match (item.get("section").and_then(Value::as_str), python_for(&pythons, scope.as_deref())) {
                                        (Some("python"), Some(python)) => json!({ "pythonPath": python.to_string_lossy() }),
                                        _ => Value::Null,
                                    }
                                })
                                .collect(),
                        ))
                    }
                    "workspace/configuration" if rust_analyzer => {
                        let items = params.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
                        let files = question_detached.lock().unwrap().clone();
                        Some(Value::Array(
                            items
                                .iter()
                                .map(|item| {
                                    if item.get("section").and_then(Value::as_str) == Some("rust-analyzer") {
                                        json!({ "detachedFiles": files })
                                    } else {
                                        Value::Null
                                    }
                                })
                                .collect(),
                        ))
                    }
                    _ => None,
                }
            }),
            on_exit: Box::new(move |reason: String, stderr: String| {
                if let Some(shared) = exit_weak.upgrade() {
                    LanguageServers { shared }.exited(&exit_key, generation, reason, stderr);
                }
            }),
        };
        let client = match LspClient::spawn(&launch.command, &args, &root, options) {
            Ok(client) => client,
            Err(error) => {
                self.exited(key, generation, format!("{} could not start: {error}", spec.name), String::new());
                return;
            }
        };
        {
            let mut inner = self.shared.inner.lock().unwrap();
            if !current(&inner) {
                drop(inner);
                client.kill();
                return;
            }
            // Kept (still starting) so that stopping it during `initialize`
            // ends the process.
            inner.processes.get_mut(key).unwrap().client = Some(client.clone());
        }
        let params = initialize_params(&root, &spec, marked, &detached.lock().unwrap());
        let answer = client.request("initialize", params).wait(INITIALIZE_TIMEOUT);
        let mut inner = self.shared.inner.lock().unwrap();
        if !current(&inner) {
            drop(inner);
            client.kill();
            return;
        }
        match answer {
            Some(Ok(result)) => {
                let process = inner.processes.get_mut(key).unwrap();
                process.capabilities = result.get("capabilities").cloned().unwrap_or(Value::Null);
                client.notify("initialized", json!({}));
                process.client = Some(client.clone());
                process.status = Status::Ready;
                process.settle(Some(client));
                self.emit_states(&inner, key);
                let docs: Vec<String> = inner.processes[key].docs.iter().cloned().collect();
                for path in docs {
                    self.send_open(&mut inner, &path);
                }
            }
            other => {
                // The exit handler counts it as a crash.
                log::warn!("{} failed to initialize: {other:?}", spec.name);
                drop(inner);
                client.kill();
            }
        }
    }

    fn exited(&self, key: &str, generation: u64, reason: String, stderr: String) {
        let mut inner = self.shared.inner.lock().unwrap();
        let Some(process) = inner.processes.get_mut(key) else { return };
        if process.stopped || process.generation != generation {
            return;
        }
        process.generation += 1;
        process.client = None;
        let paths: Vec<String> = process.docs.iter().cloned().collect();
        let now = Instant::now();
        process.crashes.retain(|at| now.duration_since(*at) < Duration::from_secs(5 * 60));
        process.crashes.push(now);
        let crashes = process.crashes.len();
        let name = process.spec.name;
        for path in &paths {
            if let Some(doc) = inner.docs.get_mut(path) {
                doc.opened = false;
                doc.pull_generation += 1;
            }
        }
        if crashes <= 3 {
            let process = inner.processes.get_mut(key).unwrap();
            process.status = Status::Starting;
            process.message = None;
            self.emit_states(&inner, key);
            let delay = self.shared.options.restart_delay;
            let weak = Arc::downgrade(&self.shared);
            let key = key.to_owned();
            std::thread::spawn(move || {
                std::thread::sleep(delay);
                let Some(shared) = weak.upgrade() else { return };
                let this = LanguageServers { shared };
                let mut inner = this.shared.inner.lock().unwrap();
                if inner.processes.get(&key).is_some_and(|p| !p.stopped) {
                    this.start(&mut inner, &key);
                }
            });
            return;
        }
        let process = inner.processes.get_mut(key).unwrap();
        process.status = Status::Failed;
        process.message =
            Some(format!("{name} keeps stopping. {reason}{}", if stderr.is_empty() { String::new() } else { format!("\n{stderr}") }));
        process.settle(None);
        self.emit_states(&inner, key);
    }

    fn stop(&self, inner: &mut Inner, key: &str) {
        let Some(mut process) = inner.processes.remove(key) else { return };
        process.stopped = true;
        process.settle(None);
        for path in &process.docs {
            if let Some(doc) = inner.docs.get_mut(path) {
                doc.opened = false;
                doc.server = None;
            }
        }
        if let Some(client) = process.client.take() {
            std::thread::spawn(move || client.dispose(Duration::from_millis(1500)));
        }
    }

    fn emit_states(&self, inner: &Inner, key: &str) {
        let Some(process) = inner.processes.get(key) else { return };
        for path in &process.docs {
            if let Some(doc) = inner.docs.get(path) {
                (self.shared.options.on_event)(Event::State { path: path.clone(), state: process.state(&doc.language_id) });
            }
        }
    }

    /// Tells the server about a document, with its text as it is now.
    fn send_open(&self, inner: &mut Inner, path: &str) {
        let Some(doc) = inner.docs.get(path) else { return };
        let Some(client) = doc.server.as_ref().and_then(|key| inner.processes.get(key)).and_then(|p| p.client.clone()) else { return };
        client.notify(
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": doc.uri, "languageId": doc.lsp_language, "version": doc.version, "text": doc.mirror.to_string() } }),
        );
        inner.docs.get_mut(path).unwrap().opened = true;
        self.schedule_pull(inner, path);
    }

    fn notification(&self, key: &str, generation: u64, method: &str, params: Value) {
        if method != "textDocument/publishDiagnostics" {
            return;
        }
        let Some(uri) = params.get("uri").and_then(Value::as_str) else { return };
        let Some(items) = params.get("diagnostics").and_then(Value::as_array) else { return };
        let Some(absolute) = path_of_uri(uri) else { return };
        let inner = self.shared.inner.lock().unwrap();
        let Some(path) = inner
            .by_absolute
            .get(&absolute)
            .or_else(|| std::fs::canonicalize(&absolute).ok().and_then(|real| inner.by_absolute.get(&real)))
        else {
            return;
        };
        let Some(doc) = inner.docs.get(path) else { return };
        let Some(process) = inner.processes.get(key) else { return };
        if doc.server.as_deref() != Some(key) || !doc.opened || process.generation != generation {
            return;
        }
        let version = params.get("version").and_then(Value::as_u64).unwrap_or(doc.version);
        self.report(&inner, path, version, items);
    }

    fn report(&self, inner: &Inner, path: &str, version: u64, items: &[Value]) {
        let Some(doc) = inner.docs.get(path) else { return };
        let Some(process) = doc.server.as_ref().and_then(|key| inner.processes.get(key)) else { return };
        // Too stale to place: the server publishes again after the edit.
        let Some(view) = doc.view(version) else { return };
        let diagnostics = convert::diagnostics(&view, process.spec.name, items);
        (self.shared.options.on_event)(Event::Diagnostics { path: path.to_owned(), version: doc.version, diagnostics });
    }

    /// Servers with pull diagnostics are asked once typing pauses.
    fn schedule_pull(&self, inner: &mut Inner, path: &str) {
        let Some(doc) = inner.docs.get(path) else { return };
        let pull = doc.server.as_ref().and_then(|key| inner.processes.get(key)).is_some_and(|p| p.capability("diagnosticProvider"));
        if !pull {
            return;
        }
        let doc = inner.docs.get_mut(path).unwrap();
        doc.pull_generation += 1;
        let (generation, serial) = (doc.pull_generation, doc.serial);
        let delay = self.shared.options.pull_delay;
        let weak = Arc::downgrade(&self.shared);
        let path = path.to_owned();
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            let Some(shared) = weak.upgrade() else { return };
            let this = LanguageServers { shared };
            let (response, version) = {
                let inner = this.shared.inner.lock().unwrap();
                let Some(doc) = inner.docs.get(&path).filter(|d| d.serial == serial && d.pull_generation == generation && d.opened) else {
                    return;
                };
                let Some(client) = doc.server.as_ref().and_then(|key| inner.processes.get(key)).and_then(|p| p.client.clone()) else {
                    return;
                };
                (client.request("textDocument/diagnostic", json!({ "textDocument": { "uri": doc.uri } })), doc.version)
            };
            let Some(Ok(report)) = response.wait(Duration::from_secs(30)) else { return };
            let inner = this.shared.inner.lock().unwrap();
            let Some(doc) = inner.docs.get(&path).filter(|d| d.serial == serial && d.opened) else { return };
            // The report is for `version`; if the text changed, a newer pull is scheduled.
            if doc.version != version || report.get("kind").and_then(Value::as_str) == Some("unchanged") {
                return;
            }
            if let Some(items) = report.get("items").and_then(Value::as_array) {
                this.report(&inner, &path, version, items);
            }
        });
    }

    // Requests.

    /// The client once the document's server is initialised; `None` when it
    /// is missing, failed or stopped.
    fn ready(&self, path: &str) -> slot::Receiver<Option<LspClient>> {
        let mut inner = self.shared.inner.lock().unwrap();
        let Some(key) = inner.docs.get(path).and_then(|doc| doc.server.clone()) else { return slot::ready(None) };
        let Some(process) = inner.processes.get_mut(&key) else { return slot::ready(None) };
        match process.status {
            Status::Ready => slot::ready(process.client.clone()),
            Status::Starting => {
                let (sender, receiver) = slot::channel();
                process.waiters.push(sender);
                receiver
            }
            _ => slot::ready(None),
        }
    }

    /// A position request, with the position carried to the text the server
    /// has. `None`: nothing to say (no server, no such feature, an error).
    fn ask(
        &self,
        path: &str,
        offset: usize,
        feature: &'static str,
        method: &'static str,
        extra: Value,
    ) -> impl Future<Output = Option<(Value, View, usize, u64)>> + 'static + use<> {
        let this = self.clone();
        let path = path.to_owned();
        async move {
            let (serial, requested) = {
                let inner = this.shared.inner.lock().unwrap();
                let doc = inner.docs.get(&path)?;
                doc.server.as_ref()?;
                (doc.serial, doc.version)
            };
            this.ready(&path).await.flatten()?;
            let (response, cursor, version) = {
                let inner = this.shared.inner.lock().unwrap();
                let doc = inner.docs.get(&path).filter(|d| d.serial == serial && d.opened)?;
                let process = inner.processes.get(doc.server.as_ref()?)?;
                if !process.capability(feature) {
                    return None;
                }
                let client = process.client.clone()?;
                // Edits may have landed while the server started.
                let cursor = doc.carry(offset, requested)?;
                let position = position_at(&doc.mirror, cursor);
                let mut params = json!({ "textDocument": { "uri": doc.uri }, "position": position.to_json() });
                if let (Value::Object(params), Value::Object(extra)) = (&mut params, extra) {
                    params.extend(extra);
                }
                (client.request(method, params), cursor, doc.version)
            };
            let result = response.await?.ok()?;
            if result.is_null() {
                return None;
            }
            let inner = this.shared.inner.lock().unwrap();
            let view = inner.docs.get(&path).filter(|d| d.serial == serial)?.view(version)?;
            let now = inner.docs[&path].version;
            Some((result, view, cursor, now))
        }
    }

    /// Hover text (Markdown), or `None`.
    pub fn hover(&self, path: &str, offset: usize) -> impl Future<Output = Option<String>> + 'static + use<> {
        let answer = self.ask(path, offset, "hoverProvider", "textDocument/hover", json!({}));
        async move {
            let (result, ..) = answer.await?;
            let text = convert::text_of(result.get("contents").unwrap_or(&Value::Null));
            let text = text.trim();
            (!text.is_empty()).then(|| text.to_owned())
        }
    }

    /// Hover docs as the server sent them (`contents`: MarkupContent,
    /// MarkedString or an array), with the id of the server that answered,
    /// for a renderer that reads each server's conventions (`hover_docs`).
    pub fn hover_reply(&self, path: &str, offset: usize) -> impl Future<Output = Option<HoverReply>> + 'static + use<> {
        let server = self.server_of(path);
        let answer = self.ask(path, offset, "hoverProvider", "textDocument/hover", json!({}));
        async move {
            let (result, ..) = answer.await?;
            let contents = result.get("contents").cloned().unwrap_or(Value::Null);
            (!contents.is_null()).then_some(HoverReply { contents, server: server.unwrap_or("") })
        }
    }

    /// The id of the server a document is on (`ty`, `pyright`, …).
    pub fn server_of(&self, path: &str) -> Option<&'static str> {
        let inner = self.shared.inner.lock().unwrap();
        let key = inner.docs.get(path)?.server.clone()?;
        inner.processes.get(&key).map(|p| p.spec.id)
    }

    /// The definition's file and position (its line and UTF-16 character).
    pub fn definition(&self, path: &str, offset: usize) -> impl Future<Output = Option<Location>> + 'static + use<> {
        let answer = self.ask(path, offset, "definitionProvider", "textDocument/definition", json!({}));
        async move { convert::definition(&answer.await?.0) }
    }

    pub fn completion(
        &self,
        path: &str,
        offset: usize,
        trigger: Trigger,
    ) -> impl Future<Output = Option<Versioned<CompletionList>>> + 'static + use<> {
        let context = match &trigger {
            Trigger::Character(character) => json!({ "triggerKind": 2, "triggerCharacter": character }),
            Trigger::Incomplete => json!({ "triggerKind": 3 }),
            Trigger::Invoked => json!({ "triggerKind": 1 }),
        };
        let answer = self.ask(path, offset, "completionProvider", "textDocument/completion", json!({ "context": context }));
        async move {
            let (result, view, cursor, version) = answer.await?;
            let list = convert::completion(&view, cursor, &result)?;
            Some(Versioned { version, value: list })
        }
    }

    /// Fills in a completion item's docs and detail, when the server
    /// resolves items (`completionProvider.resolveProvider`).
    pub fn resolve_completion(&self, path: &str, item: Value) -> impl Future<Output = Option<convert::Resolved>> + 'static + use<> {
        let request = {
            let inner = self.shared.inner.lock().unwrap();
            inner.docs.get(path).and_then(|doc| doc.server.as_ref()).and_then(|key| inner.processes.get(key)).and_then(|process| {
                let resolves = process
                    .capabilities
                    .get("completionProvider")
                    .and_then(|c| c.get("resolveProvider"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                resolves.then(|| process.client.clone()).flatten().map(|client| client.request("completionItem/resolve", item))
            })
        };
        async move {
            let result = request?.await?.ok()?;
            (!result.is_null()).then(|| convert::resolved(&result))
        }
    }

    pub fn signature_help(&self, path: &str, offset: usize) -> impl Future<Output = Option<SignatureHelp>> + 'static + use<> {
        let answer = self.ask(path, offset, "signatureHelpProvider", "textDocument/signatureHelp", json!({}));
        async move { convert::signature_help(&answer.await?.0) }
    }

    /// Formats the whole document: edits in offsets valid at the version.
    pub fn format(&self, path: &str, tab_size: usize, insert_spaces: bool) -> impl Future<Output = Versioned<Vec<Edit>>> + 'static + use<> {
        let this = self.clone();
        let path = path.to_owned();
        async move {
            let none = Versioned { version: 0, value: Vec::new() };
            let Some(serial) = this.shared.inner.lock().unwrap().docs.get(&path).map(|d| d.serial) else { return none };
            if this.ready(&path).await.flatten().is_none() {
                return none;
            }
            let (response, version) = {
                let inner = this.shared.inner.lock().unwrap();
                let Some(doc) = inner.docs.get(&path).filter(|d| d.serial == serial && d.opened) else { return none };
                let Some(process) = doc.server.as_ref().and_then(|key| inner.processes.get(key)) else { return none };
                let Some(client) = process.client.clone().filter(|_| process.capability("documentFormattingProvider")) else { return none };
                let params =
                    json!({ "textDocument": { "uri": doc.uri }, "options": { "tabSize": tab_size, "insertSpaces": insert_spaces } });
                (client.request("textDocument/formatting", params), doc.version)
            };
            let Some(Ok(result)) = response.await else { return none };
            let inner = this.shared.inner.lock().unwrap();
            let Some(doc) = inner.docs.get(&path).filter(|d| d.serial == serial) else { return none };
            let Some(view) = doc.view(version) else { return none };
            Versioned { version: doc.version, value: convert::formatting(&view, &result) }
        }
    }

    /// Settings → Code's list. Finding servers may take a moment (the login
    /// shell's PATH, `--version` checks): call it off the UI thread.
    pub fn servers(&self) -> Vec<ServerInfo> {
        self.shared
            .options
            .servers
            .iter()
            .map(|spec| {
                let launch = (spec.resolve)(&self.shared.options.toolchain);
                ServerInfo {
                    id: spec.id,
                    name: spec.name,
                    languages: spec.languages,
                    source: spec.source,
                    available: launch.is_some(),
                    bundled: launch.as_ref().is_some_and(|l| l.bundled),
                    path: launch.map(|l| l.path),
                    install: spec.install,
                }
            })
            .collect()
    }

    /// The process ids of running servers (for checks that clean up).
    pub fn running_pids(&self) -> Vec<i32> {
        self.shared.inner.lock().unwrap().processes.values().filter_map(|p| p.client.as_ref().map(LspClient::pid)).collect()
    }

    /// Shuts every server down politely, waiting at most about 1.5 s.
    pub fn dispose(&self) {
        let clients: Vec<LspClient> = {
            let mut inner = self.shared.inner.lock().unwrap();
            let keys: Vec<String> = inner.processes.keys().cloned().collect();
            let mut clients = Vec::new();
            for key in keys {
                if let Some(mut process) = inner.processes.remove(&key) {
                    process.stopped = true;
                    process.settle(None);
                    clients.extend(process.client.take());
                }
            }
            for doc in inner.docs.values_mut() {
                doc.opened = false;
                doc.server = None;
            }
            clients
        };
        let threads: Vec<_> =
            clients.into_iter().map(|client| std::thread::spawn(move || client.dispose(Duration::from_millis(1500)))).collect();
        for thread in threads {
            let _ = thread.join();
        }
    }
}

/// `initializeParams`.
fn initialize_params(root: &Path, spec: &ServerSpec, marked: bool, detached: &[String]) -> Value {
    let uri = file_uri(root);
    let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "workspace".into());
    let documentation = json!(["markdown", "plaintext"]);
    json!({
        "processId": std::process::id(),
        "clientInfo": { "name": "Notolibra" },
        "rootUri": uri,
        "workspaceFolders": [{ "uri": uri, "name": name }],
        "initializationOptions": if spec.id == "rust-analyzer" && !marked { json!({ "detachedFiles": detached }) } else { Value::Null },
        "capabilities": {
            "general": { "positionEncodings": ["utf-16"] },
            "workspace": { "configuration": true, "workspaceFolders": true, "didChangeConfiguration": { "dynamicRegistration": false } },
            "textDocument": {
                "synchronization": { "didSave": true, "dynamicRegistration": false },
                "hover": { "contentFormat": documentation },
                "definition": { "linkSupport": true },
                "completion": {
                    "completionItem": {
                        "snippetSupport": true, "documentationFormat": documentation, "labelDetailsSupport": true, "insertReplaceSupport": false,
                        "deprecatedSupport": true, "preselectSupport": true, "tagSupport": { "valueSet": [1] },
                        "resolveSupport": { "properties": ["documentation", "detail"] },
                    },
                    "completionList": { "itemDefaults": ["editRange", "insertTextFormat"] },
                    "contextSupport": true,
                },
                "signatureHelp": { "signatureInformation": { "documentationFormat": documentation, "parameterInformation": { "labelOffsetSupport": true }, "activeParameterSupport": true }, "contextSupport": false },
                "publishDiagnostics": { "versionSupport": true, "tagSupport": { "valueSet": [1, 2] } },
                "diagnostic": { "dynamicRegistration": false },
                "formatting": {},
            },
        },
    })
}

/// A position in a version of a document, for callers converting a
/// definition's target (which may be another file).
pub fn offset_in(text: &Rope, line: usize, character: usize) -> usize {
    convert::offset_at(text, Position { line, character })
}
