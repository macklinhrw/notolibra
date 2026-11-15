//! The Organize applets' state for the open vault, app-wide (Electron keeps
//! it in its renderer's stores and app-level hooks: `useTaskIndex`,
//! `taskDataStore`, `usePomodoro`, `useTimerAlerts`, `useNotifications`,
//! `useTaskIds`, `useTaskLog`, `useTaskSync`). One [`Organize`] entity per
//! vault; the panes observe it and draw from it.
//!
//! - **The task index** is the tasks folder's notes, read on a background
//!   thread every 1.5 s (only changed files are read), with open notes'
//!   unsaved drafts and the applet's own writes in place of their files.
//! - **The ledger** (completions, exceptions, the sync journal) is kept in
//!   the support folder (`tasks/<vault hash>.json`, Electron's format);
//!   rows from the Electron app's copy are merged in, read only.
//! - **Timers** (Pomodoro, countdowns, the stopwatch) count to wall-clock
//!   times, kept in `organize/<vault hash>.json`, so they survive closing
//!   their panes and restarting.
//! - **One scheduler** sleeps until the next thing is due: a phase's end, a
//!   timer's, a notification's, the next chime of a ringing timer. While a
//!   countdown runs it also checks once a second (a comparison, no
//!   drawing), as the Electron app does after its stuck 0:00 (2026-09-29);
//!   otherwise every 30 s. Nothing is drawn unless something changed.
//! - **Notifications** go through a [`Sink`]: macOS's center in the app, a
//!   recorder in verification runs.

use super::clock;
use super::notes::{AppNotes, drafts};
use super::scan::{ReminderFiles, TaskFiles, reminder_list, scan_reminders, scan_tasks};
use super::sink::{Posted, Recorder, Sink};
use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui_kit::*;
use note_model::settings::Settings;
use organize::actions::{Actions, Create, TaskStore, edit_note};
use organize::document::{TaskNote, parse_task_note, with_task_ids};
use organize::index::{TaskIndex, project_name, sort_paths, tasks_folder_of};
use organize::ledger::{LedgerIndex, TaskData};
use organize::notify::{NotificationItem, NotificationState, NotificationView, project, pruned, reminder_items, task_items};
use organize::pomodoro::{self as pomo, PomodoroSettings, Status, TimerState};
use organize::timer::{Stopwatch, Timer, finish_due, ringing};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// What the scheduler is woken for.
pub enum Wake {
    /// State changed: work out the next wake again.
    Poke,
    /// A system notification was clicked.
    Click(String),
}

/// What the applets ask of the workspace.
#[derive(Clone, Debug)]
pub enum OrganizeEvent {
    /// Shows a note at a byte offset (`revealTask`, a notification's note).
    Open { path: String, offset: usize },
    /// Opens an applet (`openTool('pomodoro')`), with its state.
    OpenApplet { kind: &'static str, state: serde_json::Map<String, Value> },
    /// Brings a chat up (its notification was clicked; `crate::chat::notify`).
    OpenChat(String),
}

impl EventEmitter<OrganizeEvent> for Organize {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncState {
    Off,
    Idle,
    Syncing,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncStatus {
    pub state: SyncState,
    pub last_sync: Option<i64>,
    pub error: Option<String>,
}

/// Counters the views compare to redraw only on a change of what they show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Revisions {
    pub tasks: u64,
    pub ledger: u64,
    pub pomodoro: u64,
    pub timers: u64,
    pub stopwatch: u64,
    pub notifications: u64,
    pub reminders: u64,
    pub settings: u64,
    pub sync: u64,
    pub today: u64,
    /// The chat's proposed schedule changes (`super::proposals`).
    pub proposal: u64,
}

/// How long each scheduler pass that notified or chimed held the UI thread
/// (milliseconds), for verification runs: a notification must not hold up
/// typing.
pub static ALERT_COSTS: std::sync::Mutex<Vec<f64>> = std::sync::Mutex::new(Vec::new());

pub struct Organize {
    /// Set when this scheduler pass notified or chimed.
    alerted: std::cell::Cell<bool>,
    pub vault: PathBuf,
    hash: String,
    pub settings: Settings,
    pub index: Arc<TaskIndex>,
    task_files: TaskFiles,
    /// Notes this app wrote that the files may not show yet.
    written: HashMap<String, String>,
    /// Unsaved drafts of task notes, as last read.
    draft_texts: Vec<(String, String)>,
    parsed: HashMap<String, (Arc<String>, Arc<TaskNote>)>,
    pub store: TaskStore,
    saved_ledger: u64,
    pub reminders: Arc<Vec<organize::notify::ReminderEntry>>,
    reminder_files: ReminderFiles,
    pub pomodoro: TimerState,
    pub timers: Vec<Timer>,
    pub stopwatch: Stopwatch,
    pub notifications: NotificationState,
    items: Option<(u64, Arc<Vec<NotificationItem>>)>,
    announced: HashSet<String>,
    last_chime: Option<i64>,
    ringing_until: Option<i64>,
    pub today: String,
    pub revisions: Revisions,
    /// The chat's pending proposal and settled ones (`super::proposals`).
    pub proposals: super::proposals::Proposals,
    pub sync: SyncStatus,
    sync_running: bool,
    sync_again: bool,
    sync_soon: Option<Task<()>>,
    observe_soon: Option<Task<()>>,
    ids_soon: Option<Task<()>>,
    save_soon: Option<Task<()>>,
    log_days: Option<BTreeMap<String, String>>,
    /// Pomodoro applets on screen (the floating timer steps aside).
    shown_pomodoro: HashSet<EntityId>,
    pub sink: Arc<dyn Sink>,
    pub recorder: Option<Arc<Recorder>>,
    pub system_error: Option<String>,
    wake: UnboundedSender<Wake>,
    /// The last error the applets couldn't show in place (logging, sync).
    pub message: Option<String>,
    loops: Vec<Task<()>>,
    /// The vault index's and the drafts' change events.
    subscriptions: Vec<Subscription>,
    /// A draft changed: tasks and reminders look again shortly.
    drafts_soon: Option<Task<()>>,
    /// A pass over the tasks folder or the reminders runs, or is due again.
    scanning: (bool, bool),
    rescan: (bool, bool),
}

struct OrganizeGlobal(Option<Entity<Organize>>);

impl Global for OrganizeGlobal {}

fn verification() -> bool {
    std::env::var_os("NOTOLIBRA_CAPTURE").is_some() || cfg!(test)
}

/// The Electron app's data folder, read only (its ledger and tokens), unless
/// this is a verification run without `NOTOLIBRA_ELECTRON_USER_DATA`.
pub fn electron_data() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("NOTOLIBRA_ELECTRON_USER_DATA") {
        return Some(PathBuf::from(dir));
    }
    if verification() {
        return None;
    }
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support/Second Brain"))
}

pub fn support() -> Option<PathBuf> {
    crate::vaults::support_dir().map(Path::to_owned)
}

/// The vault as Electron names it in its data files: the canonical path.
fn vault_key(vault: &Path) -> String {
    vault.canonicalize().unwrap_or_else(|_| vault.to_owned()).to_string_lossy().into_owned()
}

pub fn pomodoro_settings(settings: &Settings) -> PomodoroSettings {
    let profiles: Vec<pomo::Profile> = settings
        .pomodoro_profiles
        .iter()
        .map(|p| pomo::Profile { id: p.id.clone(), name: p.name.clone(), focus: p.focus, short: p.short, long: p.long })
        .collect();
    let profile =
        pomo::active_profile(&profiles, &settings.pomodoro_profile).cloned().unwrap_or_else(|| pomo::default_profiles().remove(0));
    PomodoroSettings {
        focus: profile.focus,
        short: profile.short,
        long: profile.long,
        every: settings.pomodoro_long_break_every as u32,
        pause_between: settings.pomodoro_pause_between,
    }
}

impl Organize {
    /// The open vault's applet state, created on first use and again for
    /// another vault.
    pub fn get(cx: &mut App) -> Entity<Organize> {
        let vault = crate::appearance::vault(cx).map(Path::to_owned).unwrap_or_default();
        if let Some(Some(existing)) = cx.try_global::<OrganizeGlobal>().map(|g| g.0.clone())
            && existing.read(cx).vault == vault
        {
            return existing;
        }
        let entity = cx.new(|cx| Organize::new(vault, cx));
        cx.set_global(OrganizeGlobal(Some(entity.clone())));
        entity
    }

    /// The state, if it was created (verification runs).
    pub fn current(cx: &App) -> Option<Entity<Organize>> {
        cx.try_global::<OrganizeGlobal>().and_then(|g| g.0.clone())
    }

    fn new(vault: PathBuf, cx: &mut Context<Self>) -> Organize {
        let key = vault_key(&vault);
        let hash = organize::sync::vault_hash(&key);
        let settings = crate::appearance::settings(cx).clone();
        let folder = tasks_folder_of(&settings.tasks_folder);
        // The ledger: this app's copy, with the Electron app's rows merged in.
        let mut data = support()
            .and_then(|dir| std::fs::read_to_string(dir.join("tasks").join(format!("{hash}.json"))).ok())
            .map(|text| TaskData::parse(&text))
            .unwrap_or_default();
        if let Some(electron) = electron_data().and_then(|dir| std::fs::read_to_string(dir.join("tasks").join(format!("{hash}.json"))).ok())
        {
            let theirs = TaskData::parse(&electron);
            if data.absorb(&theirs) {
                log::info!("organize: merged the Electron app's task ledger");
            }
        }
        let now = clock::now_ms();
        let local = support()
            .and_then(|dir| std::fs::read_to_string(dir.join("organize").join(format!("{hash}.json"))).ok())
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .unwrap_or(Value::Null);
        let pomodoro = TimerState::restore(&local["pomodoro"]);
        let timers = organize::timer::restore_timers(&local["timers"]);
        let stopwatch = Stopwatch::restore(&local["stopwatch"]);
        let notifications = NotificationState::restore(local.get("notifications"), now);
        let (wake, mut wakes) = unbounded::<Wake>();
        let (sink, recorder): (Arc<dyn Sink>, Option<Arc<Recorder>>) = if verification() {
            let recorder = Arc::new(Recorder::default());
            (recorder.clone(), Some(recorder))
        } else {
            system_sink(wake.clone())
        };
        // Rendered on the chime's thread now, so the first chime starts at once.
        sink.prepare_chime(settings.notification_volume as f64);
        let store = TaskStore::new(&folder, data, clock::zone(), Arc::new(clock::now_ms));
        let mut this = Organize {
            alerted: std::cell::Cell::new(false),
            vault: vault.clone(),
            hash,
            settings,
            index: Arc::new(TaskIndex { folder: folder.clone(), inbox: format!("{folder}/Inbox.md"), ..TaskIndex::default() }),
            task_files: TaskFiles::default(),
            written: HashMap::new(),
            draft_texts: Vec::new(),
            parsed: HashMap::new(),
            saved_ledger: store.revision(),
            store,
            reminders: Arc::new(Vec::new()),
            reminder_files: ReminderFiles::default(),
            pomodoro,
            timers,
            stopwatch,
            notifications,
            items: None,
            announced: HashSet::new(),
            last_chime: None,
            ringing_until: None,
            today: clock::today(),
            revisions: Revisions::default(),
            proposals: super::proposals::Proposals::restore(&local["proposals"]),
            sync: SyncStatus { state: SyncState::Off, last_sync: None, error: None },
            sync_running: false,
            sync_again: false,
            sync_soon: None,
            observe_soon: None,
            ids_soon: None,
            save_soon: None,
            log_days: None,
            shown_pomodoro: HashSet::new(),
            sink,
            recorder,
            system_error: None,
            wake,
            message: None,
            loops: Vec::new(),
            // The last state saved reaches the disk before the app goes.
            subscriptions: vec![cx.on_app_quit(|_, _| {
                saver::flush();
                async {}
            })],
            drafts_soon: None,
            scanning: (false, false),
            rescan: (false, false),
        };
        this.sync = this.initial_sync_status();
        // The tasks folder and every note's reminders, when the vault index
        // reports a change that can touch them, and when a draft changes.
        // (Until October 18, 2026 they were walked every 1.5 and 4 s.)
        let service = crate::index::IndexService::of(&vault, cx);
        this.subscriptions.push(cx.subscribe(&service, |this, _, change: &Arc<vault_index::Change>, cx| {
            let folder = this.folder();
            let below = format!("{folder}/");
            if change.initial || change.entries.iter().any(|p| *p == folder || p.starts_with(&below)) {
                this.scan_tasks(cx);
            }
            if change.initial || !change.changed.is_empty() || !change.removed.is_empty() {
                this.scan_reminders(cx);
            }
        }));
        let drafts = crate::index::DraftsChanged::entity(cx);
        this.subscriptions.push(cx.observe(&drafts, |this, _, cx| {
            this.drafts_soon = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(300)).await;
                let _ = this.update(cx, |this, cx| {
                    this.take_scan(None, cx);
                    let files = this.reminder_files.clone();
                    this.take_reminders(files, false, cx);
                });
            }));
        }));
        this.scan_tasks(cx);
        this.scan_reminders(cx);
        // The scheduler.
        this.loops.push(cx.spawn(async move |this, cx| {
            loop {
                let Ok(wait) = this.update(cx, |o, cx| o.tick(cx)) else { break };
                let mut timer = futures::FutureExt::fuse(cx.background_executor().timer(wait));
                futures::select_biased! {
                    wake = wakes.next() => match wake {
                        Some(Wake::Click(id)) => { let _ = this.update(cx, |o, cx| o.clicked(&id, cx)); }
                        Some(Wake::Poke) => {}
                        None => break,
                    },
                    _ = timer => {}
                }
            }
        }));
        // Sync: every two minutes while it's on.
        this.loops.push(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(organize::sync::PULL_EVERY).await;
                if this.update(cx, |o, cx| o.sync_now(cx)).is_err() {
                    break;
                }
            }
        }));
        cx.observe_global::<crate::appearance::Appearance>(|this, cx| this.settings_changed(cx)).detach();
        if this.sync.state != SyncState::Off {
            this.sync_now(cx);
        }
        this
    }

    pub fn folder(&self) -> String {
        tasks_folder_of(&self.settings.tasks_folder)
    }

    pub fn pomodoro_settings(&self) -> PomodoroSettings {
        pomodoro_settings(&self.settings)
    }

    pub fn ledger(&mut self) -> Arc<LedgerIndex> {
        self.store.ledger()
    }

    fn poke(&self) {
        let _ = self.wake.unbounded_send(Wake::Poke);
    }

    fn settings_changed(&mut self, cx: &mut Context<Self>) {
        let next = crate::appearance::settings(cx).clone();
        if next == self.settings {
            return;
        }
        let folder_changed = tasks_folder_of(&next.tasks_folder) != self.folder();
        let sync_changed =
            (next.tasks_sync, next.tasks_sync_url.clone()) != (self.settings.tasks_sync, self.settings.tasks_sync_url.clone());
        if next.notification_volume != self.settings.notification_volume {
            self.sink.prepare_chime(next.notification_volume as f64);
        }
        self.settings = next;
        self.store.folder = self.folder();
        self.revisions.settings += 1;
        self.items = None;
        if folder_changed {
            self.task_files = TaskFiles::default();
            self.written.clear();
            self.parsed.clear();
            self.scan_tasks(cx);
        }
        if sync_changed {
            self.sync = self.initial_sync_status();
            self.revisions.sync += 1;
            if self.sync.state != SyncState::Off {
                self.sync_now(cx);
            }
        }
        self.poke();
        cx.notify();
    }

    // The index.

    /// Reads the tasks folder's changed notes off the UI thread.
    fn scan_tasks(&mut self, cx: &mut Context<Self>) {
        if self.scanning.0 {
            self.rescan.0 = true;
            return;
        }
        self.scanning.0 = true;
        let (vault, folder, previous) = (self.vault.clone(), self.folder(), self.task_files.clone());
        let task = cx.background_executor().spawn(async move { scan_tasks(&vault, &folder, &previous) });
        cx.spawn(async move |this, cx| {
            let scanned = task.await;
            let _ = this.update(cx, |this, cx| {
                this.scanning.0 = false;
                this.take_scan(scanned, cx);
                if std::mem::take(&mut this.rescan.0) {
                    this.scan_tasks(cx);
                }
            });
        })
        .detach();
    }

    /// Collects the vault's reminders from the index off the UI thread.
    fn scan_reminders(&mut self, cx: &mut Context<Self>) {
        if self.scanning.1 {
            self.rescan.1 = true;
            return;
        }
        self.scanning.1 = true;
        let (vault, previous) = (self.vault.clone(), self.reminder_files.clone());
        let task = cx.background_executor().spawn(async move { scan_reminders(&vault, &previous) });
        cx.spawn(async move |this, cx| {
            let (files, changed) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.scanning.1 = false;
                this.take_reminders(files, changed, cx);
                if std::mem::take(&mut this.rescan.1) {
                    this.scan_reminders(cx);
                }
            });
        })
        .detach();
    }

    fn take_scan(&mut self, scanned: Option<TaskFiles>, cx: &mut Context<Self>) {
        let drafts = drafts(cx, &self.folder());
        let drafts_changed = drafts != self.draft_texts;
        if let Some(files) = scanned {
            // What this app wrote and the files now show is no longer needed in place of them.
            self.written.retain(|path, text| {
                files.files.get(path).is_none_or(|(_, disk)| disk.as_str() != text.as_str())
                    && self.task_files.files.get(path).map(|(s, _)| *s) == files.files.get(path).map(|(s, _)| *s)
            });
            self.task_files = files;
        } else if !drafts_changed && self.index.ready {
            return;
        }
        self.draft_texts = drafts;
        self.rebuild_index(cx);
    }

    fn rebuild_index(&mut self, cx: &mut Context<Self>) {
        let folder = self.folder();
        let mut texts: HashMap<String, Arc<String>> = self.task_files.files.iter().map(|(p, (_, t))| (p.clone(), t.clone())).collect();
        for (path, text) in &self.written {
            if organize::index::is_task_note(&folder, path) {
                texts.insert(path.clone(), Arc::new(text.clone()));
            }
        }
        for (path, text) in &self.draft_texts {
            texts.insert(path.clone(), Arc::new(text.clone()));
        }
        let mut paths: Vec<String> = texts.keys().cloned().collect();
        sort_paths(&mut paths, &format!("{folder}/Inbox.md"));
        let mut notes = Vec::with_capacity(paths.len());
        let mut parsed = HashMap::new();
        for path in paths {
            let text = texts[&path].clone();
            let note = match self.parsed.get(&path) {
                Some((old, note)) if old.as_str() == text.as_str() => note.clone(),
                _ => Arc::new(parse_task_note(&path, &text)),
            };
            parsed.insert(path.clone(), (text, note.clone()));
            notes.push((path, note));
        }
        let unchanged = self.index.ready
            && notes.len() == self.index.notes.len()
            && notes.iter().all(|(p, n)| self.index.notes.get(p).is_some_and(|old| Arc::ptr_eq(old, n)));
        self.parsed = parsed;
        if unchanged {
            return;
        }
        self.index = Arc::new(TaskIndex::build(&folder, notes, true));
        self.revisions.tasks += 1;
        self.items = None;
        self.schedule_ids(cx);
        self.schedule_observe(cx);
        self.write_logs(cx);
        self.poke();
        cx.notify();
    }

    /// `useTaskIds`: every task gets a 🆔 once its notes have been left
    /// alone for 2.5 s.
    fn schedule_ids(&mut self, cx: &mut Context<Self>) {
        let needs = self.index.notes.values().any(|note| note.tasks.iter().any(|t| t.id.is_none())) || {
            let mut seen = HashSet::new();
            self.index.tasks.iter().filter_map(|t| t.id.as_ref()).any(|id| !seen.insert(id))
        };
        if !needs {
            self.ids_soon = None;
            return;
        }
        self.ids_soon = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(2500)).await;
            let _ = this.update(cx, |o, cx| o.assign_ids(cx));
        }));
    }

    fn assign_ids(&mut self, cx: &mut Context<Self>) {
        let mut taken = HashSet::new();
        let index = self.index.clone();
        let mut ordered: Vec<String> = index.notes.keys().cloned().collect();
        sort_paths(&mut ordered, &index.inbox);
        let vault = self.vault.clone();
        let mut writes = Vec::new();
        {
            let mut notes = AppNotes::new(cx, &vault);
            for path in ordered {
                let Ok(Some(content)) = organize::actions::Notes::read(&mut notes, &path) else { continue };
                if let Some(next) = with_task_ids(&path, &content, &mut taken) {
                    let _ = edit_note(&mut notes, &path, |current| Ok(if current == content { next.clone() } else { current.to_owned() }));
                }
            }
            writes.extend(notes.written);
        }
        self.take_written(writes, cx);
    }

    fn take_written(&mut self, written: Vec<(String, String)>, cx: &mut Context<Self>) {
        if written.is_empty() {
            return;
        }
        // The vault index looks at once (its echo is then one stat).
        crate::index::of(&self.vault).touched(written.iter().map(|(path, _)| path.clone()));
        for (path, text) in written {
            self.written.insert(path, text);
        }
        self.rebuild_index(cx);
    }

    fn take_reminders(&mut self, files: ReminderFiles, changed: bool, cx: &mut Context<Self>) {
        self.reminder_files = files;
        let drafts = drafts(cx, "");
        let list = reminder_list(&self.reminder_files, &drafts);
        if !changed && list == *self.reminders {
            return;
        }
        self.reminders = Arc::new(list);
        self.revisions.reminders += 1;
        self.items = None;
        self.poke();
        cx.notify();
    }

    // Actions.

    /// Runs task actions against the notes and the ledger, then takes their
    /// writes into the index at once.
    pub fn act<R>(
        &mut self,
        history: bool,
        cx: &mut Context<Self>,
        work: impl FnOnce(&mut Actions) -> Result<R, String>,
    ) -> Result<R, String> {
        let today = clock::today();
        let vault = self.vault.clone();
        let (result, written) = {
            let mut notes = AppNotes::new(cx, &vault);
            let mut actions = Actions { store: &mut self.store, notes: &mut notes, today, history };
            let result = work(&mut actions);
            (result, notes.written)
        };
        self.take_written(written, cx);
        self.data_changed(cx);
        cx.notify();
        result
    }

    /// After the ledger may have changed: save it soon, update the log
    /// notes, and send it when syncing.
    fn data_changed(&mut self, cx: &mut Context<Self>) {
        if self.store.revision() == self.saved_ledger {
            return;
        }
        self.revisions.ledger += 1;
        self.items = None;
        self.save_ledger_soon(cx);
        self.write_logs(cx);
        if self.sync.state != SyncState::Off && !self.sync_running {
            self.sync_soon = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(organize::sync::SEND_AFTER).await;
                let _ = this.update(cx, |o, cx| o.sync_now(cx));
            }));
        }
        self.poke();
    }

    fn save_ledger_soon(&mut self, cx: &mut Context<Self>) {
        self.save_soon = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(400)).await;
            let _ = this.update(cx, |o, _| o.save_ledger());
        }));
    }

    pub fn save_ledger(&mut self) {
        self.saved_ledger = self.store.revision();
        let Some(dir) = support() else { return };
        let text = self.store.data.to_text();
        let file = dir.join("tasks").join(format!("{}.json", self.hash));
        if let Err(error) = super::notes::write_file(&file, &text) {
            log::error!("organize: the task data couldn’t be saved: {error}");
        }
    }

    pub(super) fn save_local(&self) {
        let Some(dir) = support() else { return };
        let value = json!({
            "pomodoro": self.pomodoro.to_json(),
            "timers": organize::timer::timers_json(&self.timers),
            "stopwatch": self.stopwatch.to_json(),
            "notifications": self.notifications.to_json(),
            "proposals": self.proposals.to_json(),
        });
        saver::save(dir.join("organize").join(format!("{}.json", self.hash)), value.to_string());
    }

    /// `useTaskLog`: each day's log note follows the ledger. Only days whose
    /// completions change while the app runs are written (and, the first
    /// time, days without a log note yet).
    fn write_logs(&mut self, cx: &mut Context<Self>) {
        if !self.index.ready {
            return;
        }
        let now = organize::log::signatures(&self.store.data, clock::zone());
        let first = self.log_days.is_none();
        let before = self.log_days.clone().unwrap_or_default();
        let folder = self.folder();
        let mut changed: Vec<String> = Vec::new();
        for (day, signature) in &now {
            let path = organize::log::task_log_path(&folder, day);
            if if first { !self.vault.join(&path).exists() } else { before.get(day) != Some(signature) } {
                changed.push(day.clone());
            }
        }
        if !first {
            for day in before.keys() {
                if !now.contains_key(day) {
                    changed.push(day.clone());
                }
            }
        }
        self.log_days = Some(now);
        if changed.is_empty() || !self.settings.tasks_log {
            return;
        }
        changed.sort();
        changed.dedup();
        let vault = self.vault.clone();
        let index = self.index.clone();
        let data = self.store.data.clone();
        let mut failed = Vec::new();
        let written = {
            let mut notes = AppNotes::new(cx, &vault);
            for day in &changed {
                let lines = organize::log::day_lines(&data, &index, day, clock::zone());
                let path = organize::log::task_log_path(&folder, day);
                let exists = organize::actions::Notes::read(&mut notes, &path).ok().flatten();
                let result = match exists {
                    Some(_) => edit_note(&mut notes, &path, |content| Ok(organize::log::replace_log_entries(content, &lines))),
                    None if lines.is_empty() => Ok(()),
                    None => {
                        let content = format!("{}\n\n{}\n", organize::log::task_log_title(day), lines.join("\n"));
                        organize::actions::Notes::create(&mut notes, &Create::TasksLog { day: day.clone(), content }).map(|_| ())
                    }
                };
                if let Err(error) = result {
                    failed.push((day.clone(), error));
                }
            }
            notes.written
        };
        for (day, error) in failed {
            // Written again with the next change to the ledger.
            if let Some(days) = &mut self.log_days {
                days.remove(&day);
            }
            self.message = Some(format!("The task log for {day} couldn’t be written. {error}"));
        }
        self.take_written(written, cx);
    }

    // Undo.

    pub fn undo(&mut self, direction: organize::history::Direction, cx: &mut Context<Self>) -> String {
        self.act(false, cx, |actions| Ok(actions.undo(direction))).unwrap_or_else(|e| e)
    }

    // Pomodoro.

    pub fn pomodoro_change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&TimerState, &PomodoroSettings, i64) -> TimerState) {
        let next = change(&self.pomodoro, &self.pomodoro_settings(), clock::now_ms());
        if next == self.pomodoro {
            return;
        }
        self.pomodoro = next;
        self.revisions.pomodoro += 1;
        self.save_local();
        self.poke();
        cx.notify();
    }

    /// Whether a Pomodoro applet is on screen.
    pub fn pomodoro_shown_set(&self) -> &HashSet<EntityId> {
        &self.shown_pomodoro
    }

    pub fn pomodoro_shown(&self) -> bool {
        !self.shown_pomodoro.is_empty()
    }

    /// The Pomodoro panes on screen (`setTimerShown`), from the workspace's
    /// render: the floating timer steps aside while there are any.
    pub fn set_pomodoro_shown(&mut self, shown: HashSet<EntityId>, cx: &mut Context<Self>) {
        if shown != self.shown_pomodoro {
            self.shown_pomodoro = shown;
            self.revisions.pomodoro += 1;
            cx.notify();
        }
    }

    /// `logSession`: a finished focus session in its day's Pomodoro note.
    fn log_session(&mut self, finished: &pomo::FinishedPhase, cx: &mut Context<Self>) -> Result<(), String> {
        let zone = clock::zone();
        let day = organize::time::local_day(finished.started_at, zone);
        let line = pomo::format_session(
            finished.started_at,
            finished.ended_at,
            finished.minutes,
            finished.task.as_ref().map(|t| t.title.as_str()),
            zone,
        );
        let path = pomo::pomodoro_note_path(&self.settings.pomodoro_folder, &day);
        let vault = self.vault.clone();
        let (result, written) = {
            let mut notes = AppNotes::new(cx, &vault);
            let result = (|| {
                let exists = organize::actions::Notes::read(&mut notes, &path)?;
                if exists.is_none() {
                    let content = format!("{}\n\n{line}\n", pomo::pomodoro_note_title(&day));
                    let (created, fresh) = organize::actions::Notes::create(&mut notes, &Create::Pomodoro { day: day.clone(), content })?;
                    if fresh {
                        return Ok(());
                    }
                    return edit_note(&mut notes, &created, |content| Ok(pomo::append_session(content, &line)));
                }
                edit_note(&mut notes, &path, |content| Ok(pomo::append_session(content, &line)))
            })();
            (result, notes.written)
        };
        self.take_written(written, cx);
        result
    }

    /// The focus log's last seven days, from their notes (drafts first).
    pub fn focus_history(&self, cx: &App, today: &str) -> Vec<pomo::FocusDay> {
        (0..7)
            .map(|i| {
                let day = organize::format::add_days(today, i - 6);
                let path = pomo::pomodoro_note_path(&self.settings.pomodoro_folder, &day);
                let text = super::notes::drafts(cx, &pomo::pomodoro_folder_of(&self.settings.pomodoro_folder))
                    .into_iter()
                    .find(|(p, _)| *p == path)
                    .map(|(_, t)| t)
                    .or_else(|| self.written.get(&path).cloned())
                    .or_else(|| std::fs::read_to_string(self.vault.join(&path)).ok())
                    .unwrap_or_default();
                let sessions = pomo::parse_sessions(&text);
                let minutes = sessions.iter().map(|s| s.minutes).sum();
                pomo::FocusDay { day, path, minutes, sessions }
            })
            .collect()
    }

    fn announce_phase(&self, finished: &pomo::FinishedPhase) {
        if clock::now_ms() - finished.ended_at > pomo::ANNOUNCE_WINDOW {
            return;
        }
        let kind = match finished.next {
            pomo::Phase::Long => "long break",
            pomo::Phase::Short => "break",
            pomo::Phase::Focus => "focus session",
        };
        let next = format!("{}-minute {kind}", finished.next_minutes);
        let title =
            if finished.phase == pomo::Phase::Focus { "Focus session done".to_owned() } else { format!("{} over", finished.phase.name()) };
        let done = if finished.phase == pomo::Phase::Focus {
            format!("{} min{}. ", finished.minutes, finished.task.as_ref().map_or(String::new(), |t| format!(" on {}", t.title)))
        } else {
            String::new()
        };
        let body = if finished.started {
            format!("{done}Your {next} has started.")
        } else {
            format!("{done}Your {next} is next. Press Start when you’re ready.")
        };
        if self.settings.system_notifications {
            self.post(&Posted { id: format!("pomodoro:{}", finished.ended_at), title, body });
        }
        if self.settings.notification_sound {
            self.chime();
        }
    }

    fn post(&self, posted: &Posted) {
        self.alerted.set(true);
        if let Err(error) = self.sink.notify(posted) {
            log::warn!("organize: {error}");
        }
    }

    // Timers.

    pub fn timers_change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&[Timer], i64) -> Vec<Timer>) {
        let next = change(&self.timers, clock::now_ms());
        if next == self.timers {
            return;
        }
        self.timers = next;
        self.revisions.timers += 1;
        self.save_local();
        self.poke();
        cx.notify();
    }

    pub fn stopwatch_change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&Stopwatch, i64) -> Stopwatch) {
        let next = change(&self.stopwatch, clock::now_ms());
        if next == self.stopwatch {
            return;
        }
        self.stopwatch = next;
        self.revisions.stopwatch += 1;
        self.save_local();
        cx.notify();
    }

    // Notifications.

    fn items(&mut self) -> Arc<Vec<NotificationItem>> {
        let key = self.revisions.tasks
            ^ (self.revisions.ledger << 16)
            ^ (self.revisions.reminders << 32)
            ^ (self.revisions.settings << 48)
            ^ self.revisions.today.rotate_left(7);
        if let Some((cached, items)) = &self.items
            && *cached == key
        {
            return items.clone();
        }
        let zone = clock::zone();
        let mut items = Vec::new();
        if self.settings.task_notifications {
            let projects: HashMap<String, String> = self
                .index
                .projects
                .iter()
                .map(|p| (p.path.clone(), if p.inbox { "Inbox".to_owned() } else { project_name(&p.path) }))
                .collect();
            let ledger = self.ledger();
            items.extend(task_items(
                &self.index.tasks,
                &projects,
                &self.settings.all_day_reminder_time,
                ledger.as_ref(),
                &self.today,
                zone,
            ));
        }
        items.extend(reminder_items(&self.reminders, &self.today, zone));
        let items = Arc::new(items);
        self.items = Some((key, items.clone()));
        items
    }

    /// What the bell shows now.
    pub fn notification_view(&mut self) -> NotificationView {
        let items = self.items();
        project(&items, &self.notifications, clock::now_ms())
    }

    pub fn notifications_change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut NotificationState, &NotificationView)) {
        let view = self.notification_view();
        change(&mut self.notifications, &view);
        self.notifications = pruned(&self.notifications, clock::now_ms());
        self.revisions.notifications += 1;
        self.save_local();
        self.poke();
        cx.notify();
    }

    fn clicked(&mut self, id: &str, cx: &mut Context<Self>) {
        log::info!("organize: notification clicked: {id}");
        if let Some(thread) = id.strip_prefix("chat:") {
            cx.emit(OrganizeEvent::OpenChat(thread.to_owned()));
            return;
        }
        if id.starts_with("pomodoro:") {
            cx.emit(OrganizeEvent::OpenApplet { kind: "pomodoro", state: serde_json::Map::new() });
            return;
        }
        if let Some(timer) = id.strip_prefix("timer:") {
            let timer = timer.to_owned();
            self.timers_change(cx, |timers, _| {
                timers.iter().map(|t| if t.id == timer { Timer { dismissed: true, ..t.clone() } } else { t.clone() }).collect()
            });
            cx.emit(OrganizeEvent::OpenApplet { kind: "timer", state: serde_json::Map::new() });
            return;
        }
        let view = self.notification_view();
        if let Some(arrived) = view.arrived.iter().find(|a| a.item.id == id) {
            let (path, offset, at) = (arrived.item.path.clone(), arrived.item.offset, arrived.at);
            let id = id.to_owned();
            self.notifications_change(cx, |state, _| {
                state.read.insert(id, at);
            });
            cx.emit(OrganizeEvent::Open { path, offset });
        }
    }

    /// A notification clicked (verification runs, through the recorder).
    pub fn click_for_test(&mut self, id: &str, cx: &mut Context<Self>) {
        self.clicked(id, cx);
    }

    /// Wakes the scheduler now (verification runs move the clock).
    pub fn poke_for_test(&self) {
        self.poke();
    }

    // The scheduler.

    /// Does what is due and returns how long to sleep.
    fn tick(&mut self, cx: &mut Context<Self>) -> Duration {
        let started = std::time::Instant::now();
        self.alerted.set(false);
        let sleep = self.schedule(cx);
        if self.alerted.get() && verification() {
            ALERT_COSTS.lock().unwrap().push(started.elapsed().as_secs_f64() * 1000.);
        }
        sleep
    }

    fn chime(&self) {
        self.alerted.set(true);
        self.sink.chime(self.settings.notification_volume as f64);
    }

    fn schedule(&mut self, cx: &mut Context<Self>) -> Duration {
        let now = clock::now_ms();
        let mut next: Vec<i64> = Vec::new();
        let today = clock::today();
        if today != self.today {
            self.today = today;
            self.revisions.today += 1;
            self.items = None;
            cx.notify();
        }
        // The Pomodoro phase.
        if self.pomodoro.status == Status::Running
            && let Some((state, finished)) = pomo::complete(&self.pomodoro, &self.pomodoro_settings(), now)
        {
            self.pomodoro = state;
            self.revisions.pomodoro += 1;
            self.save_local();
            self.announce_phase(&finished);
            // The log note is written in a turn of its own, after the
            // notification, so keys waiting meanwhile go first.
            if finished.phase == pomo::Phase::Focus && self.settings.pomodoro_log {
                cx.spawn(async move |this, cx| {
                    let _ = this.update(cx, |this, cx| {
                        if let Err(error) = this.log_session(&finished, cx) {
                            this.message = Some(format!("The focus session couldn’t be logged. {error}"));
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            cx.notify();
        }
        if self.pomodoro.status == Status::Running
            && let Some(end) = self.pomodoro.ends_at
        {
            next.push(end + 20);
            next.push(now + 1000);
        }
        // Countdown timers.
        let (timers, finished) = finish_due(&self.timers, now);
        if !finished.is_empty() {
            self.timers = timers;
            self.revisions.timers += 1;
            self.save_local();
            for timer in &finished {
                if now - timer.finished_at.unwrap_or(0) > organize::timer::ANNOUNCE_WINDOW {
                    continue;
                }
                if self.settings.system_notifications {
                    let name = organize::timer::timer_name(timer);
                    self.post(&Posted {
                        id: format!("timer:{}", timer.id),
                        title: format!("{name} — time’s up"),
                        body: format!("Your {} timer has finished.", organize::timer::length_label(timer.length)),
                    });
                }
            }
            cx.notify();
        }
        if let Some(end) = organize::timer::next_end(&self.timers) {
            next.push(end + 20);
            next.push(now + 1000);
        }
        // The chime repeats every 4 s while a timer goes off, for a minute.
        let alerting = ringing(&self.timers, now);
        if alerting.is_empty() {
            self.last_chime = None;
            if self.ringing_until.take().is_some() {
                // Gone quiet: the cards say "Finished" now.
                self.revisions.timers += 1;
                cx.notify();
            }
        } else {
            let latest = alerting.iter().filter_map(|t| t.finished_at).max().unwrap_or(now);
            let until = alerting.iter().filter_map(|t| t.finished_at).max().map_or(now, |f| f + organize::timer::RING_FOR);
            self.ringing_until = Some(until);
            next.push(until + 100);
            if now - latest <= organize::timer::ANNOUNCE_WINDOW {
                if self.last_chime.is_none_or(|last| now - last >= organize::timer::CHIME_EVERY - 50) {
                    if self.settings.notification_sound {
                        self.chime();
                    }
                    self.last_chime = Some(now);
                }
                next.push(self.last_chime.unwrap_or(now) + organize::timer::CHIME_EVERY);
            }
        }
        // Due tasks and reminders.
        if self.index.ready {
            let view = self.notification_view();
            let mut fresh = false;
            for arrived in &view.arrived {
                let key = format!("{}@{}", arrived.item.id, arrived.at);
                if !arrived.unread || !self.announced.insert(key) {
                    continue;
                }
                if arrived.at <= now - organize::notify::ANNOUNCE_WINDOW {
                    continue;
                }
                fresh = true;
                if self.settings.system_notifications {
                    let kind = if arrived.item.source == organize::notify::Source::Task { "Task due" } else { "Reminder" };
                    self.post(&Posted {
                        id: arrived.item.id.clone(),
                        title: arrived.item.title.clone(),
                        body: format!("{kind} · {}", arrived.item.detail),
                    });
                }
            }
            if fresh {
                if self.settings.notification_sound {
                    self.chime();
                }
                self.revisions.notifications += 1;
                cx.notify();
            }
            if let Some(due) = view.next {
                next.push(due + 20);
            }
        }
        next.push(now + 30_000);
        let at = next.into_iter().min().unwrap_or(now + 30_000);
        Duration::from_millis((at - now).clamp(10, 30_000) as u64)
    }

    // Sync with Macklin Life.

    fn token(&self) -> Result<Option<String>, String> {
        let key = vault_key(&self.vault);
        if let Some(dir) = support()
            && let Some(token) = organize::sync::TokenStore::new(&dir).get(&key)?
        {
            return Ok(Some(token));
        }
        // The Electron app's token, kept in its app data (never the keychain), once sync is on.
        match electron_data() {
            Some(dir) if self.settings.tasks_sync => organize::sync::TokenStore::new(&dir).get(&key),
            _ => Ok(None),
        }
    }

    pub fn has_token(&self) -> bool {
        let key = vault_key(&self.vault);
        support().is_some_and(|dir| organize::sync::TokenStore::new(&dir).has(&key))
            || (self.settings.tasks_sync && electron_data().is_some_and(|dir| organize::sync::TokenStore::new(&dir).has(&key)))
    }

    /// Settings → Tasks: saves (or, with `None`, forgets) the token.
    pub fn set_token(&mut self, token: Option<&str>, cx: &mut Context<Self>) -> Result<(), String> {
        let dir = support().ok_or("No support folder.")?;
        organize::sync::TokenStore::new(&dir).set(&vault_key(&self.vault), token)?;
        self.revisions.sync += 1;
        cx.notify();
        Ok(())
    }

    fn initial_sync_status(&self) -> SyncStatus {
        let on = self.settings.tasks_sync && !self.settings.tasks_sync_url.trim().is_empty();
        let journal = &self.store.data.sync;
        SyncStatus {
            state: if !on {
                SyncState::Off
            } else if journal.last_error.is_some() {
                SyncState::Error
            } else {
                SyncState::Idle
            },
            last_sync: journal.last_sync.map(|v| v as i64),
            error: journal.last_error.clone(),
        }
    }

    fn schedule_observe(&mut self, cx: &mut Context<Self>) {
        if self.sync.state == SyncState::Off {
            return;
        }
        self.observe_soon = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(organize::sync::OBSERVE_AFTER).await;
            let _ = this.update(cx, |o, cx| {
                let now = organize::time::iso(clock::now_ms());
                if let Some(next) = organize::engine::observe_local(&o.store.data, &o.index, &now, clock::zone()) {
                    o.store.set_data(next);
                    o.data_changed(cx);
                }
            });
        }));
    }

    /// Sync now: from Settings, the two-minute poll, and soon after a change.
    pub fn sync_now(&mut self, cx: &mut Context<Self>) {
        if self.settings.tasks_sync == false || self.settings.tasks_sync_url.trim().is_empty() {
            if self.sync.state != SyncState::Off {
                self.sync.state = SyncState::Off;
                self.revisions.sync += 1;
                cx.notify();
            }
            return;
        }
        if !self.index.ready {
            return;
        }
        if self.sync_running {
            self.sync_again = true;
            return;
        }
        let token = match self.token() {
            Ok(Some(token)) => token,
            Ok(None) => return self.sync_failed("Add the sync token in Settings → Tasks.".into(), cx),
            Err(error) => return self.sync_failed(error, cx),
        };
        let url = self.settings.tasks_sync_url.trim().to_owned();
        self.sync_running = true;
        self.sync.state = SyncState::Syncing;
        self.revisions.sync += 1;
        cx.notify();
        let now = organize::time::iso(clock::now_ms());
        if let Some(next) = organize::engine::observe_local(&self.store.data, &self.index, &now, clock::zone()) {
            self.store.set_data(next);
        }
        let (client, outbox, cursor) =
            (self.store.data.sync.client_id.clone(), self.store.data.sync.outbox.clone(), self.store.data.sync.cursor.clone());
        cx.spawn(async move |this, cx| {
            let (url2, token2) = (url.clone(), token.clone());
            let fetched = cx
                .background_executor()
                .spawn(async move {
                    let transport = organize::sync::HttpTransport::new(&url2, &token2)?;
                    let through = organize::sync::push(&transport, &client, &outbox)?;
                    let (pulled, cursor) = organize::sync::pull(&transport, cursor.as_deref())?;
                    Ok::<_, String>((through, pulled, cursor))
                })
                .await;
            let planned = this.update(cx, |o, cx| -> Result<(String, Vec<organize::ledger::Outgoing>), String> {
                let (through, pulled, cursor) = fetched?;
                if let Some(through) = through {
                    organize::sync::acknowledge(&mut o.store, through);
                }
                let snapshot = o.store.data.clone();
                let now = organize::time::iso(clock::now_ms());
                let plan = organize::engine::plan_sync(&snapshot, &pulled, cursor.as_deref().unwrap_or("0"), &now);
                let index = o.index.clone();
                let today = clock::today();
                let write = plan.write.clone();
                o.act(false, cx, |actions| {
                    organize::sync::write_rows(actions.store, actions.notes, &index, &write, &today, clock::zone())
                })?;
                let current = o.store.data.clone();
                o.store.set_data(organize::engine::rebase(&current, &snapshot, &plan.data));
                o.save_ledger();
                Ok((o.store.data.sync.client_id.clone(), o.store.data.sync.outbox.clone()))
            });
            let result = match planned {
                Ok(Ok((client, outbox))) => {
                    let (url, token) = (url.clone(), token.clone());
                    cx.background_executor()
                        .spawn(async move {
                            let transport = organize::sync::HttpTransport::new(&url, &token)?;
                            organize::sync::push(&transport, &client, &outbox)
                        })
                        .await
                }
                Ok(Err(error)) => Err(error),
                Err(_) => return,
            };
            let _ = this.update(cx, |o, cx| {
                o.sync_running = false;
                match result {
                    Ok(through) => {
                        if let Some(through) = through {
                            organize::sync::acknowledge(&mut o.store, through);
                        }
                        let at = clock::now_ms();
                        let mut data = o.store.data.clone();
                        data.sync.last_sync = Some(at as f64);
                        data.sync.last_error = None;
                        o.store.set_data(data);
                        o.sync = SyncStatus { state: SyncState::Idle, last_sync: Some(at), error: None };
                        o.save_ledger();
                    }
                    Err(error) => o.sync_failed(error, cx),
                }
                o.revisions.sync += 1;
                o.revisions.ledger += 1;
                cx.notify();
                if std::mem::take(&mut o.sync_again) {
                    o.sync_now(cx);
                }
            });
        })
        .detach();
    }

    fn sync_failed(&mut self, error: String, cx: &mut Context<Self>) {
        log::warn!("organize: sync: {error}");
        self.sync_running = false;
        // Kept with the data, so a failure shows after a restart.
        let mut data = self.store.data.clone();
        data.sync.last_error = Some(error.clone());
        self.store.set_data(data);
        self.save_ledger();
        self.sync = SyncStatus { state: SyncState::Error, last_sync: self.sync.last_sync, error: Some(error) };
        self.revisions.sync += 1;
        cx.notify();
    }
}

#[cfg(target_os = "macos")]
fn system_sink(wake: UnboundedSender<Wake>) -> (Arc<dyn Sink>, Option<Arc<Recorder>>) {
    let wake = std::sync::Mutex::new(wake);
    let system = super::sink::System::new(move |id| {
        let _ = wake.lock().unwrap().unbounded_send(Wake::Click(id));
    });
    (Arc::new(system), None)
}

#[cfg(not(target_os = "macos"))]
fn system_sink(_: UnboundedSender<Wake>) -> (Arc<dyn Sink>, Option<Arc<Recorder>>) {
    let recorder = Arc::new(Recorder::default());
    (recorder.clone(), Some(recorder))
}

/// Saves the app's own Organize state (timers, the Pomodoro, notifications)
/// on a thread of its own, in order: a save took 0.2–1.9 ms on the UI thread,
/// several times as a notification fired (October 21, 2026).
mod saver {
    use std::path::PathBuf;
    use std::sync::mpsc::{Sender, channel};
    use std::sync::{Mutex, OnceLock};
    use std::time::Duration;

    enum Job {
        Write(PathBuf, String),
        Flush(Sender<()>),
    }

    fn jobs() -> &'static Mutex<Sender<Job>> {
        static JOBS: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
        JOBS.get_or_init(|| {
            let (sender, receiver) = channel::<Job>();
            let spawned = std::thread::Builder::new().name("organize-save".into()).spawn(move || {
                for job in receiver {
                    match job {
                        Job::Write(path, text) => {
                            if let Err(error) = super::super::notes::write_file(&path, &text) {
                                log::error!("organize: {error}");
                            }
                        }
                        Job::Flush(done) => {
                            let _ = done.send(());
                        }
                    }
                }
            });
            if let Err(error) = spawned {
                log::error!("organize: no thread to save on: {error}");
            }
            Mutex::new(sender)
        })
    }

    pub fn save(path: PathBuf, text: String) {
        let _ = jobs().lock().unwrap().send(Job::Write(path, text));
    }

    /// Waits (up to two seconds) for the saves sent so far.
    pub fn flush() {
        let (done, finished) = channel();
        if jobs().lock().unwrap().send(Job::Flush(done)).is_ok() {
            let _ = finished.recv_timeout(Duration::from_secs(2));
        }
    }
}
