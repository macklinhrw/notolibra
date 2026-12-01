//! `ChatService`: the engine, the store and the provider sessions together,
//! with no gpui (docs/native-chat.md, D7). The UI calls [`ChatService::command`]
//! and, whenever the waker fires, [`ChatService::pump`] once per frame.
//!
//! - **Sessions** are actors: one thread per session owns the driver and
//!   runs its calls in order (start first). Their events land in the
//!   [`Inbox`], where streamed text merges per (item, stream), so a fast
//!   stream costs one string append per token and the UI sees one batch per
//!   frame. The reader never waits on the UI.
//! - **Persistence** is one thread: journal lines are coalesced and appended
//!   every 250 ms (at once, with an fsync, at item and turn ends); snapshots,
//!   notes, the list index and deletes run there too.

use crate::antigravity::AntigravitySession;
use crate::claude::ClaudeSession;
use crate::codex::CodexSession;
use crate::opencode::OpenCodeSession;
use crate::process::{self, Launch};
use crate::tools::{ToolHost, Tools};

mod delegation;
mod extras;
mod idle;
mod schedules;

use chat_model::*;
use chat_store::{ThreadStore, notes::NoteSettings};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub type Waker = Arc<dyn Fn() + Send + Sync>;

enum Item {
    Events {
        thread: ThreadId,
        generation: u64,
        events: Vec<RuntimeEvent>,
    },
    Completed {
        id: EffectId,
        result: EffectResult,
    },
    Loaded {
        id: ThreadId,
        result: Result<ThreadRecord, String>,
        ms: f64,
    },
    Status(ProviderId, ProviderStatus),
    Limits(ProviderId, Result<UsageLimits, String>),
    /// The Usage page's reading of a provider's limits (no /usage banner).
    PageLimits(ProviderId, Result<UsageLimits, String>),
    /// A Codex reset credit's outcome.
    ResetCredit(Result<String, String>),
    /// A chat's changes couldn't be saved.
    Unsaved {
        thread: ThreadId,
        error: String,
    },
}

/// /usage: the account's rate-limit windows, as they arrive.
#[derive(Clone, Debug, PartialEq)]
pub enum LimitsState {
    Loading(ProviderId),
    Ready(ProviderId, UsageLimits),
    Failed(ProviderId, String),
}

/// The Usage page's Limits: how a provider's reading went.
#[derive(Clone, Debug, PartialEq)]
pub enum LimitRead {
    Loading,
    Done,
    Failed(String),
}

/// What sessions and threads hand back to the UI thread.
pub struct Inbox {
    items: Mutex<Vec<Item>>,
    woken: AtomicBool,
    waker: Waker,
}

impl Inbox {
    fn new(waker: Waker) -> Arc<Inbox> {
        Arc::new(Inbox { items: Mutex::new(Vec::new()), woken: AtomicBool::new(false), waker })
    }

    fn push(&self, item: Item) {
        {
            let mut items = self.items.lock().unwrap();
            // Streamed text merges into the delta before it, for the same item and stream.
            if let Item::Events { thread, generation, events } = &item
                && let [RuntimeEvent::Delta { item: id, stream, text, .. }] = events.as_slice()
                && let Some(Item::Events { thread: last_thread, generation: last_generation, events: last }) = items.last_mut()
                && last_thread == thread
                && last_generation == generation
            {
                if let Some(RuntimeEvent::Delta { item: last_id, stream: last_stream, text: joined, .. }) = last.last_mut()
                    && last_id == id
                    && last_stream == stream
                {
                    joined.push_str(text);
                } else {
                    last.push(events[0].clone());
                }
            } else if let Item::Events { thread, generation, events } = item {
                match items.last_mut() {
                    Some(Item::Events { thread: t, generation: g, events: last }) if *t == thread && *g == generation => {
                        last.extend(events)
                    }
                    _ => items.push(Item::Events { thread, generation, events }),
                }
            } else {
                items.push(item);
            }
        }
        if !self.woken.swap(true, Ordering::SeqCst) {
            (self.waker)();
        }
    }

    fn drain(&self) -> Vec<Item> {
        self.woken.store(false, Ordering::SeqCst);
        std::mem::take(&mut *self.items.lock().unwrap())
    }
}

// ---- session actors ----

enum Message {
    Call { id: EffectId, call: ProviderCall },
    Shutdown,
}

struct SessionHandle {
    generation: u64,
    tx: Sender<Message>,
    /// Disconnects when the session's thread has ended (its process stopped).
    ended: Receiver<()>,
}

/// How long a new session of a chat waits for its old one to end: Codex
/// keeps a thread's writer lock while any app server has it loaded (T3
/// `a445272c7`), and Claude's session file has one writer too.
const PREVIOUS_SESSION_WAIT: Duration = Duration::from_secs(6);

/// A started session of either provider.
enum Live {
    Codex(CodexSession),
    Claude(ClaudeSession),
    OpenCode(OpenCodeSession),
    Antigravity(AntigravitySession),
}

impl Live {
    fn start(provider: ProviderId, launch: &Launch, spec: &SessionSpec, sink: crate::codex::Sink, tools: Tools) -> Result<Live, String> {
        match provider {
            ProviderId::Codex => CodexSession::start(launch, spec, sink, tools).map(Live::Codex),
            ProviderId::Claude => ClaudeSession::start(launch, spec, sink, tools).map(Live::Claude),
            ProviderId::OpenCode => OpenCodeSession::start(launch, spec, sink, tools).map(Live::OpenCode),
            ProviderId::Antigravity => AntigravitySession::start(launch, spec, sink, tools).map(Live::Antigravity),
        }
    }

    fn info(&self) -> &SessionInfo {
        match self {
            Live::Codex(session) => &session.info,
            Live::Claude(session) => &session.info,
            Live::OpenCode(session) => &session.info,
            Live::Antigravity(session) => &session.info,
        }
    }

    fn call(&self, call: ProviderCall) -> EffectResult {
        match self {
            Live::Codex(session) => session.call(call),
            Live::Claude(session) => session.call(call),
            Live::OpenCode(session) => session.call(call),
            Live::Antigravity(session) => session.call(call),
        }
    }

    fn shutdown(self, grace: Duration) {
        match self {
            Live::Codex(session) => session.shutdown(grace),
            Live::Claude(session) => session.shutdown(grace),
            Live::OpenCode(session) => session.shutdown(grace),
            Live::Antigravity(session) => session.shutdown(grace),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_session(
    thread: ThreadId,
    generation: u64,
    spec: SessionSpec,
    start: EffectId,
    launch: Result<Launch, String>,
    inbox: Arc<Inbox>,
    tools: Tools,
    owner: u64,
    previous: Option<Receiver<()>>,
) -> SessionHandle {
    let (tx, rx) = mpsc::channel::<Message>();
    let (alive, ended) = mpsc::channel::<()>();
    let name = format!("chat-session-{generation}");
    let _ = std::thread::Builder::new().name(name).spawn(move || {
        let _alive = alive;
        // Its processes are the service's, stopped with it at quit.
        process::set_owner(owner);
        // The chat's previous session ends first (it resumes the same thread).
        if let Some(previous) = previous {
            let _ = previous.recv_timeout(PREVIOUS_SESSION_WAIT);
        }
        let sink_inbox = inbox.clone();
        let sink_thread = thread.clone();
        let sink: crate::codex::Sink =
            Arc::new(move |event| sink_inbox.push(Item::Events { thread: sink_thread.clone(), generation, events: vec![event] }));
        let started = launch.and_then(|launch| Live::start(spec.provider, &launch, &spec, sink, tools));
        let session = match started {
            Ok(session) => {
                inbox.push(Item::Completed { id: start, result: EffectResult::Started(Ok(session.info().clone())) });
                session
            }
            Err(message) => {
                inbox.push(Item::Completed { id: start, result: EffectResult::Started(Err(message)) });
                // Calls queued behind the start never ran.
                while let Ok(message) = rx.recv() {
                    match message {
                        Message::Call { id, .. } => inbox.push(Item::Completed { id, result: EffectResult::Cancelled }),
                        Message::Shutdown => break,
                    }
                }
                return;
            }
        };
        while let Ok(message) = rx.recv() {
            match message {
                Message::Call { id, call } => {
                    let result = session.call(call);
                    inbox.push(Item::Completed { id, result });
                }
                Message::Shutdown => break,
            }
        }
        // The process stops last, after every call has been answered.
        session.shutdown(Duration::from_secs(2));
    });
    SessionHandle { generation, tx, ended }
}

fn resolve(provider: ProviderId) -> Result<Launch, String> {
    match provider {
        ProviderId::Codex => process::resolve_codex(),
        ProviderId::Claude => process::resolve_claude(),
        ProviderId::OpenCode => process::resolve_opencode(),
        ProviderId::Antigravity => process::resolve_antigravity(),
    }
}

// ---- persistence ----

enum Job {
    Append {
        thread: ThreadId,
        entries: Vec<JournalEntry>,
        sync: bool,
    },
    Snapshot(Box<ThreadRecord>),
    Note {
        id: EffectId,
        record: Box<ThreadRecord>,
    },
    CutNote {
        record: Box<ThreadRecord>,
        keep: usize,
    },
    Index(Vec<ThreadSummary>),
    Delete(ThreadId),
    Load(ThreadId),
    Flush(Sender<()>),
    /// Once per store: notes written before their images were copied into the vault get them (`notes::backfill_note`).
    BackfillNotes,
}

fn spawn_persister(store: Arc<ThreadStore>, vault: PathBuf, inbox: Arc<Inbox>) -> Sender<Job> {
    let (tx, rx) = mpsc::channel::<Job>();
    let _ = std::thread::Builder::new().name("chat-persist".into()).spawn(move || persist_loop(rx, &store, &vault, &inbox));
    tx
}

fn persist_loop(rx: Receiver<Job>, store: &ThreadStore, vault: &Path, inbox: &Inbox) {
    let mut buffered: Vec<(ThreadId, Vec<JournalEntry>)> = Vec::new();
    let mut due: Option<Instant> = None;
    let flush = |buffered: &mut Vec<(ThreadId, Vec<JournalEntry>)>, sync: bool| {
        for (thread, entries) in buffered.drain(..) {
            let entries = journal::coalesce(entries);
            if let Err(error) = store.append(&thread, &entries, sync) {
                log::error!("chat store: could not append to {thread}: {error}");
                inbox.push(Item::Unsaved { thread, error: error.to_string() });
            }
        }
    };
    loop {
        let job = match due {
            Some(at) => match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(job) => Some(job),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            },
            None => match rx.recv() {
                Ok(job) => Some(job),
                Err(_) => break,
            },
        };
        let Some(job) = job else {
            flush(&mut buffered, false);
            due = None;
            continue;
        };
        match job {
            Job::Append { thread, entries, sync } => {
                match buffered.iter_mut().find(|(t, _)| *t == thread) {
                    Some((_, batch)) => batch.extend(entries),
                    None => buffered.push((thread, entries)),
                }
                if sync {
                    flush(&mut buffered, true);
                    due = None;
                } else if due.is_none() {
                    due = Some(Instant::now() + Duration::from_millis(250));
                }
            }
            Job::Snapshot(record) => {
                // Lines for this thread already buffered are in the snapshot.
                buffered.retain(|(t, _)| *t != record.meta.id);
                if let Err(error) = store.snapshot(&record) {
                    log::error!("chat store: could not write {}: {error}", record.meta.id);
                    inbox.push(Item::Unsaved { thread: record.meta.id.clone(), error: error.to_string() });
                }
            }
            Job::Note { id, record } => {
                let settings = NoteSettings::read(vault);
                let dirs =
                    chat_store::notes::ChatDirs { images: store.images_dir(&record.meta.id), files: store.files_dir(&record.meta.id) };
                let result = chat_store::notes::write_note(vault, &record, &settings, &dirs);
                if let Err(error) = &result {
                    log::warn!("chat: conversation note: {error}");
                }
                inbox.push(Item::Completed { id, result: EffectResult::Note(result) });
            }
            Job::CutNote { record, keep } => {
                if let Err(error) = chat_store::notes::cut_note(vault, &record, keep) {
                    log::warn!("chat: could not shorten the conversation note: {error}");
                }
            }
            Job::Index(list) => {
                let _ = store.save_index(&list);
            }
            Job::BackfillNotes => {
                let marker = store.dir().join("note-assets-v1");
                if marker.exists() {
                    continue;
                }
                let mut changed = 0;
                for summary in store.list() {
                    let Ok(record) = store.read(&summary.id) else { continue };
                    let dirs =
                        chat_store::notes::ChatDirs { images: store.images_dir(&record.meta.id), files: store.files_dir(&record.meta.id) };
                    match chat_store::notes::backfill_note(vault, &record, &dirs) {
                        Ok(true) => changed += 1,
                        Ok(false) => {}
                        Err(error) => log::warn!("chat: images for the note of {}: {error}", record.meta.id),
                    }
                }
                log::info!("chat: notes given their images and files: {changed}");
                let _ = std::fs::write(&marker, b"done\n");
            }
            Job::Delete(thread) => {
                buffered.retain(|(t, _)| *t != thread);
                let _ = store.delete(&thread);
            }
            Job::Load(thread) => {
                flush(&mut buffered, false);
                // The chat checks' slow disk (`NOTOLIBRA_CHAT_TEST=composer2`): a chat still loading.
                if let Some(ms) = std::env::var("NOTOLIBRA_CHAT_LOAD_DELAY_MS").ok().and_then(|v| v.parse::<u64>().ok()) {
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                }
                let started = Instant::now();
                let result = store.load(&thread).map_err(|e| e.to_string());
                inbox.push(Item::Loaded { id: thread, result, ms: started.elapsed().as_secs_f64() * 1000. });
            }
            Job::Flush(done) => {
                flush(&mut buffered, true);
                due = None;
                let _ = done.send(());
            }
        }
    }
    flush(&mut buffered, true);
}

// ---- the service ----

/// What a pump or command changed, for the UI.
#[derive(Debug, Default)]
pub struct Update {
    pub changes: Vec<ThreadChange>,
    pub errors: Vec<String>,
    /// Chats that finished loading (id, milliseconds to read and parse).
    pub loaded: Vec<(ThreadId, f64)>,
    /// A provider status arrived.
    pub status: bool,
    /// /usage's limits arrived.
    pub limits: bool,
}

pub struct ChatService {
    engine: ChatEngine,
    store: Arc<ThreadStore>,
    inbox: Arc<Inbox>,
    persist: Sender<Job>,
    sessions: HashMap<ThreadId, SessionHandle>,
    vault: PathBuf,
    /// Threads stored at least once (journal lines need a snapshot first).
    stored: std::collections::HashSet<ThreadId>,
    list: Vec<ThreadSummary>,
    index_dirty: bool,
    index_written: Instant,
    loading: std::collections::HashSet<ThreadId>,
    pub codex: ProviderStatus,
    pub claude: ProviderStatus,
    pub opencode: ProviderStatus,
    pub antigravity: ProviderStatus,
    /// When each provider was last checked (skills are read again on demand).
    checked: HashMap<ProviderId, Instant>,
    /// /usage's answer, for the banner.
    pub limits: Option<LimitsState>,
    /// The Usage page's readings of each provider's limits.
    pub limit_reads: HashMap<ProviderId, LimitRead>,
    /// A reset credit being used (`None` inside), then its outcome.
    pub reset_credit: Option<Option<Result<String, String>>>,
    /// The app tools sessions are offered.
    tools: Option<Arc<dyn ToolHost>>,
    /// Search and usage-limit recovery (`extras`).
    extras: extras::Extras,
    /// Settings → Text generation's model, asked before a title run
    /// ([`ChatService::set_text_model`]); `None`: each chat's own provider's.
    text_model: Option<TextModelSource>,
    /// Chats told they stopped saving (once each, until a write works again… or the app restarts).
    unsaved: std::collections::HashSet<ThreadId>,
    /// Owns the processes its sessions spawn (`process::stop_all`).
    owner: u64,
    /// Sessions told to end, until the chat's next one starts after them.
    ending: HashMap<ThreadId, Receiver<()>>,
}

/// The chosen text generation model (saved or the default), read when
/// needed: the app keeps it, app-wide.
pub type TextModelSource = Arc<dyn Fn() -> chat_model::text_generation::TextModel + Send + Sync>;

impl ChatService {
    /// The service for `vault`, storing under `support` (the app's support folder).
    pub fn open(vault: &Path, support: &Path, waker: Waker) -> std::io::Result<ChatService> {
        let vault_string = vault.to_string_lossy().trim_end_matches('/').to_owned();
        let store = Arc::new(ThreadStore::open(support, &vault_string)?);
        let inbox = Inbox::new(waker);
        let persist = spawn_persister(store.clone(), vault.to_owned(), inbox.clone());
        let _ = persist.send(Job::BackfillNotes);
        let list = store.list();
        let stored = store.ids().into_iter().collect();
        Ok(ChatService {
            engine: ChatEngine::new(EngineConfig::new(vault_string), Box::new(SystemClock)),
            store,
            inbox,
            persist,
            sessions: HashMap::new(),
            vault: vault.to_owned(),
            stored,
            list,
            index_dirty: false,
            index_written: Instant::now(),
            loading: Default::default(),
            codex: ProviderStatus::checking(),
            claude: ProviderStatus::checking(),
            opencode: ProviderStatus::checking(),
            antigravity: ProviderStatus::checking(),
            checked: HashMap::new(),
            limits: None,
            limit_reads: HashMap::new(),
            reset_credit: None,
            tools: None,
            extras: Default::default(),
            text_model: None,
            unsaved: Default::default(),
            owner: process::new_owner(),
            ending: HashMap::new(),
        })
    }

    /// Offers the app's tools, with the instructions' paragraphs about
    /// them, to sessions started from now on.
    pub fn set_tools(&mut self, tools: Arc<dyn ToolHost>, guide: &str) {
        self.engine.set_tool_guide(Some(guide.into()));
        self.tools = Some(tools);
    }

    /// Where titles' model comes from (Settings → Text generation). Before
    /// each first message or Regenerate it is read and, when its provider
    /// isn't installed or signed in, swapped for an available one's cheap
    /// model (`text_generation::resolve`).
    pub fn set_text_model(&mut self, source: TextModelSource) {
        self.text_model = Some(source);
    }

    /// The model titles run on now: the source's, after the fallback.
    pub fn text_model(&self) -> Option<chat_model::text_generation::TextModel> {
        let chosen = (self.text_model.as_ref()?)();
        Some(chat_model::text_generation::resolve(Some(&chosen), chosen.provider, |p| self.status(p).state))
    }

    /// Each role's instructions (`EngineConfig::roles`), for sessions started from now on.
    pub fn set_roles(&mut self, roles: std::collections::HashMap<String, Arc<str>>) {
        self.engine.set_roles(roles);
    }

    /// Whether this store has the chat (loaded or not).
    pub fn has_thread(&self, id: &str) -> bool {
        self.engine.thread(id).is_some() || self.stored.contains(id)
    }

    pub fn engine(&self) -> &ChatEngine {
        &self.engine
    }

    pub fn store(&self) -> &ThreadStore {
        &self.store
    }

    pub fn vault(&self) -> &Path {
        &self.vault
    }

    /// Imports Electron's chats for this vault (idempotent; Electron's files are only read).
    pub fn import_electron(&mut self, user_data: &Path) -> std::io::Result<chat_store::import::ImportReport> {
        let source = chat_store::import::electron_folder(user_data, self.store.vault());
        let report = chat_store::import::import(&source, &self.store)?;
        if report.imported > 0 {
            self.stored = self.store.ids().into_iter().collect();
            self.list = self.store.list();
        }
        Ok(report)
    }

    /// Stored chats merged with loaded ones, newest first.
    pub fn summaries(&self) -> Vec<ThreadSummary> {
        let mut by_id: HashMap<String, ThreadSummary> = self.list.iter().map(|s| (s.id.clone(), s.clone())).collect();
        for summary in self.engine.summaries() {
            by_id.insert(summary.id.clone(), summary);
        }
        let mut list: Vec<ThreadSummary> = by_id.into_values().collect();
        list.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
        list
    }

    /// Reads a stored chat on the persistence thread; [`Update::loaded`] reports it.
    pub fn load(&mut self, id: &str) {
        if self.engine.thread(id).is_some() || !self.loading.insert(id.to_owned()) {
            return;
        }
        let _ = self.persist.send(Job::Load(id.to_owned()));
    }

    pub fn is_loading(&self, id: &str) -> bool {
        self.loading.contains(id)
    }

    /// A provider's status (installed, version, account, models).
    pub fn status(&self, provider: ProviderId) -> &ProviderStatus {
        match provider {
            ProviderId::Codex => &self.codex,
            ProviderId::Claude => &self.claude,
            ProviderId::OpenCode => &self.opencode,
            ProviderId::Antigravity => &self.antigravity,
        }
    }

    /// Checks Codex and Claude Code (installed, version, account, models)
    /// in the background, each with a short-lived process that only
    /// initializes.
    pub fn probe(&mut self) {
        for provider in ProviderId::ALL {
            self.probe_provider(provider);
        }
    }

    /// Checks one provider again: status, models and skills.
    pub fn probe_provider(&mut self, provider: ProviderId) {
        self.checked.insert(provider, Instant::now());
        let inbox = self.inbox.clone();
        let cwd = self.vault.clone();
        let _ = std::thread::Builder::new().name(format!("chat-probe-{}", provider.key())).spawn(move || {
            let status = match (provider, resolve(provider)) {
                (_, Err(message)) => ProviderStatus::failed(ProviderState::Missing, Some(message)),
                (ProviderId::Codex, Ok(launch)) => crate::codex::probe(&launch, &cwd),
                (ProviderId::Claude, Ok(launch)) => crate::claude::probe(&launch, &cwd),
                (ProviderId::OpenCode, Ok(launch)) => crate::opencode::probe(&launch, &cwd),
                (ProviderId::Antigravity, Ok(launch)) => crate::antigravity::probe(&launch, &cwd),
            };
            inbox.push(Item::Status(provider, status));
        });
    }

    /// Reads a provider's skills again when the `/` or `$` menu opens, at
    /// most every 30 s (skills added on disk show up without a restart).
    pub fn refresh_skills(&mut self, provider: ProviderId) {
        if self.checked.get(&provider).is_none_or(|at| at.elapsed() > Duration::from_secs(30)) {
            self.probe_provider(provider);
        }
    }

    /// /usage: asks the provider for the account's rate-limit windows.
    pub fn ask_limits(&mut self, provider: ProviderId) {
        self.limits = Some(LimitsState::Loading(provider));
        let inbox = self.inbox.clone();
        let cwd = self.vault.clone();
        let now = SystemClock.now();
        let _ = std::thread::Builder::new().name("chat-limits".into()).spawn(move || {
            let result = resolve(provider).and_then(|launch| match provider {
                ProviderId::Codex => crate::codex::limits(&launch, &cwd, now),
                ProviderId::Claude => crate::claude::limits(&launch, &cwd, now),
                ProviderId::OpenCode => crate::opencode::limits(),
                ProviderId::Antigravity => crate::antigravity::limits(),
            });
            inbox.push(Item::Limits(provider, result));
        });
    }

    /// The Usage page's Limits: reads a provider's windows without the
    /// /usage banner; they become the engine's picture of the account.
    pub fn read_limits(&mut self, provider: ProviderId) {
        if self.limit_reads.get(&provider) == Some(&LimitRead::Loading) {
            return;
        }
        self.limit_reads.insert(provider, LimitRead::Loading);
        let inbox = self.inbox.clone();
        let cwd = self.vault.clone();
        let now = SystemClock.now();
        let _ = std::thread::Builder::new().name("chat-limits".into()).spawn(move || {
            let result = resolve(provider).and_then(|launch| match provider {
                ProviderId::Codex => crate::codex::limits(&launch, &cwd, now),
                ProviderId::Claude => crate::claude::limits(&launch, &cwd, now),
                ProviderId::OpenCode => crate::opencode::limits(),
                ProviderId::Antigravity => crate::antigravity::limits(),
            });
            inbox.push(Item::PageLimits(provider, result));
        });
    }

    /// Uses one of the Codex account's reset credits (T3's `consumeResetCredit`),
    /// then reads the limits again.
    pub fn use_reset_credit(&mut self) {
        if matches!(self.reset_credit, Some(None)) {
            return;
        }
        self.reset_credit = Some(None);
        let inbox = self.inbox.clone();
        let cwd = self.vault.clone();
        let _ = std::thread::Builder::new().name("chat-reset-credit".into()).spawn(move || {
            let result = resolve(ProviderId::Codex).and_then(|launch| crate::codex::consume_reset_credit(&launch, &cwd));
            inbox.push(Item::ResetCredit(result));
        });
    }

    pub fn dismiss_limits(&mut self) {
        self.limits = None;
    }

    pub fn command(&mut self, command: Command) -> Update {
        // Claude's auto-compact size is a launch flag: read before a session
        // can start; the title settings before a first message or a Regenerate.
        if matches!(
            command,
            Command::Send { .. }
                | Command::Prestart { .. }
                | Command::Compact { .. }
                | Command::Configure { .. }
                | Command::Queue { .. }
                | Command::Rewind { .. }
                | Command::RegenerateTitle { .. }
                | Command::LimitReset { .. }
                | Command::LimitRecovery { .. }
        ) {
            let settings = NoteSettings::read(&self.vault);
            self.engine.set_auto_compact(settings.auto_compact);
            self.engine.set_titles(settings.titles(), settings.title_instructions);
            if matches!(command, Command::Send { .. } | Command::Queue { .. } | Command::RegenerateTitle { .. }) {
                let model = self.text_model();
                self.engine.set_text_model(model);
            }
        }
        // A chat leaving memory keeps its place in the list, and is stored whole.
        let unloading = match &command {
            Command::Unload { thread } if self.engine.unloadable(thread) => {
                self.engine.thread(thread).map(|t| (t.summary(), self.engine.snapshot(thread)))
            }
            _ => None,
        };
        let outcome = self.engine.command(command);
        let mut update = Update::default();
        self.apply(outcome, &mut update);
        if let Some((summary, record)) = unloading {
            if let Some(record) = record.filter(|r| self.stored.contains(&r.meta.id) && self.store.has_journal(&r.meta.id)) {
                let _ = self.persist.send(Job::Snapshot(Box::new(record)));
            }
            self.list.retain(|s| s.id != summary.id);
            self.list.push(summary);
        }
        self.settle_delegations(&mut update);
        self.flush_search(true);
        update
    }

    /// Takes in what sessions and threads reported since the last call.
    pub fn pump(&mut self) -> Update {
        let mut update = Update::default();
        for item in self.inbox.drain() {
            let outcome = match item {
                Item::Events { thread, generation, mut events } => {
                    self.keep_generated_images(&thread, &mut events);
                    self.engine.ingest(&thread, generation, events)
                }
                Item::Completed { id, result } => self.engine.completed(id, result),
                Item::Loaded { id, result, ms } => {
                    self.loading.remove(&id);
                    match result {
                        Ok(record) => {
                            update.loaded.push((id, ms));
                            self.engine.command(Command::Insert(Box::new(record)))
                        }
                        Err(error) => {
                            update.errors.push(error);
                            continue;
                        }
                    }
                }
                Item::Status(provider, status) => {
                    match provider {
                        ProviderId::Codex => self.codex = status,
                        ProviderId::Claude => self.claude = status,
                        ProviderId::OpenCode => self.opencode = status,
                        ProviderId::Antigravity => self.antigravity = status,
                    }
                    update.status = true;
                    continue;
                }
                // Said once per chat: a full disk would otherwise repeat it every write.
                Item::Unsaved { thread, error } => {
                    if self.unsaved.insert(thread.clone()) {
                        let title = self.engine.thread(&thread).map(|t| t.record.meta.title.clone()).unwrap_or_else(|| "A chat".into());
                        update
                            .errors
                            .push(format!("“{title}” couldn’t be saved: {error}. New messages in it may be lost if the app quits."));
                    }
                    continue;
                }
                Item::PageLimits(provider, result) => {
                    match result {
                        Ok(limits) => {
                            self.engine.set_limits(provider, chat_model::limits::AccountLimits::from_probe(&limits, provider));
                            self.limit_reads.insert(provider, LimitRead::Done);
                        }
                        Err(message) => {
                            self.limit_reads.insert(provider, LimitRead::Failed(message));
                        }
                    }
                    update.limits = true;
                    continue;
                }
                Item::ResetCredit(result) => {
                    let reset = result.is_ok();
                    self.reset_credit = Some(Some(result));
                    if reset {
                        self.read_limits(ProviderId::Codex);
                    }
                    update.limits = true;
                    continue;
                }
                Item::Limits(provider, result) => {
                    // The reading becomes the engine's picture of the account too.
                    if let Ok(limits) = &result {
                        self.engine.set_limits(provider, chat_model::limits::AccountLimits::from_probe(limits, provider));
                        update.limits = true;
                    }
                    // A banner dismissed meanwhile stays dismissed.
                    if self.limits.is_some() {
                        self.limits = Some(match result {
                            Ok(limits) => LimitsState::Ready(provider, limits),
                            Err(message) => LimitsState::Failed(provider, message),
                        });
                        update.limits = true;
                    }
                    continue;
                }
            };
            self.apply(outcome, &mut update);
        }
        self.run_after_load(&mut update);
        self.settle_delegations(&mut update);
        self.flush_search(false);
        if self.index_dirty && self.index_written.elapsed() > Duration::from_secs(1) {
            self.index_dirty = false;
            self.index_written = Instant::now();
            let _ = self.persist.send(Job::Index(self.summaries()));
        }
        update
    }

    fn apply(&mut self, outcome: Outcome, update: &mut Update) {
        if let Some(error) = outcome.error {
            update.errors.push(error);
        }
        for effect in outcome.effects {
            match effect {
                Effect::StartSession { thread, generation, mut spec, id } => {
                    // Attached files are readable beside the vault; Auto needs a CLI that has it.
                    let files = self.store.files_root();
                    if std::fs::create_dir_all(&files).is_ok() {
                        spec.read_dirs.push(files.to_string_lossy().into_owned());
                    }
                    if spec.provider == ProviderId::Claude {
                        spec.settings.mode =
                            chat_model::models::effective_mode(spec.settings.mode, ProviderId::Claude, self.claude.version.as_deref());
                    }
                    let launch = resolve(spec.provider);
                    let tools = Tools::new(self.tools.clone(), thread.clone());
                    if let Some(old) = self.sessions.remove(&thread) {
                        let _ = old.tx.send(Message::Shutdown);
                        self.ending.insert(thread.clone(), old.ended);
                    }
                    let previous = self.ending.remove(&thread);
                    let handle =
                        spawn_session(thread.clone(), generation, spec, id, launch, self.inbox.clone(), tools, self.owner, previous);
                    self.sessions.insert(thread, handle);
                }
                Effect::RetireSession { thread, generation } => {
                    if self.sessions.get(&thread).is_some_and(|h| h.generation == generation)
                        && let Some(handle) = self.sessions.remove(&thread)
                    {
                        let _ = handle.tx.send(Message::Shutdown);
                        // Those that have ended need no waiting.
                        self.ending.retain(|_, ended| !matches!(ended.try_recv(), Err(mpsc::TryRecvError::Disconnected)));
                        self.ending.insert(thread, handle.ended);
                    }
                }
                Effect::Provider { thread, generation, mut call, id } => {
                    // Images go to the provider as files in the chat's image folder.
                    if let ProviderCall::SendTurn(input) | ProviderCall::Steer(input) = &mut call {
                        let folder = self.store.images_dir(&thread);
                        for image in &mut input.images {
                            *image = folder.join(&*image).to_string_lossy().into_owned();
                        }
                        // Other files: their paths, named in the text as T3 names them.
                        let folder = self.store.files_dir(&thread);
                        for file in input.files.iter_mut().filter(|f| !f.folder) {
                            file.path = folder.join(&file.path).to_string_lossy().into_owned();
                            if let Some(text) = &mut file.text {
                                *text = folder.join(&*text).to_string_lossy().into_owned();
                            }
                        }
                        input.text = chat_model::attachments::with_references(&input.text, &input.files);
                    }
                    let sent = self
                        .sessions
                        .get(&thread)
                        .filter(|h| h.generation == generation)
                        .is_some_and(|h| h.tx.send(Message::Call { id, call }).is_ok());
                    if !sent {
                        let outcome = self.engine.completed(id, EffectResult::Cancelled);
                        self.apply(outcome, update);
                    }
                }
                Effect::Journal { thread, entries, sync } => {
                    if self.stored.contains(&thread) {
                        let _ = self.persist.send(Job::Append { thread: thread.clone(), entries, sync });
                        if sync
                            && self.store.wants_snapshot(&thread)
                            && let Some(record) = self.engine.snapshot(&thread)
                        {
                            let _ = self.persist.send(Job::Snapshot(Box::new(record)));
                        }
                    } else if let Some(record) = self.engine.snapshot(&thread) {
                        self.stored.insert(thread.clone());
                        let _ = self.persist.send(Job::Snapshot(Box::new(record)));
                    }
                    self.index_dirty = true;
                }
                Effect::WriteNote { thread, id } => match self.engine.snapshot(&thread) {
                    Some(record) => {
                        let _ = self.persist.send(Job::Note { id, record: Box::new(record) });
                    }
                    None => {
                        let outcome = self.engine.completed(id, EffectResult::Cancelled);
                        self.apply(outcome, update);
                    }
                },
                Effect::CutNote { thread, keep } => {
                    if let Some(record) = self.engine.snapshot(&thread) {
                        let _ = self.persist.send(Job::CutNote { record: Box::new(record), keep });
                    }
                }
                Effect::GenerateTitle { thread, id, mut request } => {
                    let folder = self.store.images_dir(&thread);
                    for image in &mut request.images {
                        *image = folder.join(&*image).to_string_lossy().into_owned();
                    }
                    let inbox = self.inbox.clone();
                    let _ = std::thread::Builder::new().name("chat-title".into()).spawn(move || {
                        let started = Instant::now();
                        let result = resolve(request.provider).and_then(|launch| crate::titles::generate(&launch, &request));
                        let ms = started.elapsed().as_millis();
                        let model = request.text_model();
                        match &result {
                            Ok(title) => log::info!(
                                "chat {thread}: {} ({}) wrote a title in {ms} ms: {}",
                                request.provider.name(),
                                model.model,
                                title.trim()
                            ),
                            // The provisional title stays; nothing is shown.
                            Err(error) => log::warn!("chat {thread}: no generated title after {ms} ms: {error}"),
                        }
                        inbox.push(Item::Completed { id, result: EffectResult::Title(result) });
                    });
                }
                // Stop's deadline: reported back after the time, from a thread of its own.
                Effect::Timer { id, after_ms, .. } => {
                    let inbox = self.inbox.clone();
                    let _ = std::thread::Builder::new().name("chat-timer".into()).spawn(move || {
                        std::thread::sleep(Duration::from_millis(after_ms));
                        inbox.push(Item::Completed { id, result: EffectResult::Done(Ok(())) });
                    });
                }
                Effect::Delete { thread } => {
                    self.stored.remove(&thread);
                    self.list.retain(|s| s.id != thread);
                    let _ = self.persist.send(Job::Delete(thread));
                    self.index_dirty = true;
                }
            }
        }
        self.note_search_changes(&outcome.changes);
        self.note_delegations(&outcome.changes);
        update.changes.extend(outcome.changes);
    }

    /// A picture Codex generated lives in its own folder: it is copied into
    /// the chat's image folder, where a reply's pictures are drawn from, and
    /// the reply names the copy (left as text if the copy fails).
    fn keep_generated_images(&self, thread: &str, events: &mut [RuntimeEvent]) {
        for event in events.iter_mut() {
            let RuntimeEvent::Item { item, .. } = event else { continue };
            if item.kind.is_some() || !item.id.starts_with(crate::codex::GENERATED_IMAGE) {
                continue;
            }
            let Some(text) = item.text.as_mut() else { continue };
            let Some(source) = text.rsplit_once("](<").and_then(|(_, rest)| rest.strip_suffix(">)")).map(PathBuf::from) else { continue };
            let folder = self.store.images_dir(thread);
            let name = source.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "generated.png".into());
            let target = folder.join(format!(
                "{}-{name}",
                item.id
                    .trim_start_matches(crate::codex::GENERATED_IMAGE)
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                    .collect::<String>()
            ));
            match std::fs::create_dir_all(&folder).and_then(|_| std::fs::copy(&source, &target)) {
                Ok(_) => *text = text.replace(&source.to_string_lossy().into_owned(), &target.to_string_lossy()),
                Err(error) => log::warn!("chat {thread}: couldn't keep the generated image {}: {error}", source.display()),
            }
        }
    }

    /// Writes everything still buffered and snapshots chats with journals;
    /// waits for the disk (quit, and tests).
    pub fn flush(&mut self) {
        let ids: Vec<ThreadId> = self.engine.threads().map(|t| t.record.meta.id.clone()).collect();
        for id in ids {
            if self.stored.contains(&id)
                && self.store.has_journal(&id)
                && let Some(record) = self.engine.snapshot(&id)
            {
                let _ = self.persist.send(Job::Snapshot(Box::new(record)));
            }
        }
        let _ = self.persist.send(Job::Index(self.summaries()));
        let (tx, rx) = mpsc::channel();
        let _ = self.persist.send(Job::Flush(tx));
        let _ = rx.recv_timeout(Duration::from_secs(10));
    }

    /// Ends every session (the app quits). Their process groups are
    /// stopped now, not after each session's grace: the app may exit before
    /// those threads run, and an agent outliving it would go on with its
    /// turn and write the session the next launch resumes (T3 `5ffe04593`;
    /// the group watchdog covers a crash).
    pub fn shutdown(&mut self) {
        for (_, handle) in self.sessions.drain() {
            let _ = handle.tx.send(Message::Shutdown);
        }
        process::stop_all(self.owner, Duration::from_secs(1));
        self.flush();
    }
}

impl Drop for ChatService {
    fn drop(&mut self) {
        for (_, handle) in self.sessions.drain() {
            let _ = handle.tx.send(Message::Shutdown);
        }
    }
}
