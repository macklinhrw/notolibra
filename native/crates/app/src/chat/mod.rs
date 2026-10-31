//! The Chat applet (docs/native-chat.md; Electron's `src/chat`). The model,
//! store and provider runtime are the gpui-free crates `chat_model`,
//! `chat_store` and `chat_runtime`; this module is their gpui side:
//!
//! - [`ChatHub`]: one per vault, app-wide, owning the `ChatService`. Chats
//!   keep running when their pane closes or another workspace shows. A
//!   background event wakes it once; it drains everything that arrived
//!   (`ChatService::pump`) and tells the panes what changed.
//! - [`pane::ChatPane`]: the applet's pane (header, timeline, cards,
//!   composer).
//! - [`markdown`]: messages drawn by the note editor's Markdown pipeline.
//! - [`model_picker`]: the model dropup (provider rail, search,
//!   favourites), the traits trigger and the provider marks.

pub mod check;
pub mod chips;
pub mod find;
pub mod idle_compact;
pub mod limits;
pub mod links;
pub mod markdown;
pub mod records;
pub mod schedules_dialog;
pub mod search;
mod markdown_blocks;
pub mod model_picker;
pub mod notify;
pub mod pane;
pub mod unload;

/// Main-thread time spent on chat work (pumping, rendering rows, Markdown
/// updates, layout and paint), for the performance checks: the check reads
/// and resets it around each frame.
pub mod perf {
    use std::cell::Cell;
    use std::time::Instant;

    thread_local! {
        static WORK: Cell<f64> = const { Cell::new(0.) };
        static SHAPED: Cell<usize> = const { Cell::new(0) };
    }

    pub fn time<R>(f: impl FnOnce() -> R) -> R {
        let started = Instant::now();
        let result = f();
        WORK.with(|w| w.set(w.get() + started.elapsed().as_secs_f64() * 1000.));
        result
    }

    thread_local! {
        static BUCKETS: std::cell::RefCell<std::collections::BTreeMap<&'static str, f64>> = Default::default();
    }

    /// `time`, also counted under `name` (for finding where chat work goes).
    pub fn timed<R>(name: &'static str, f: impl FnOnce() -> R) -> R {
        let started = Instant::now();
        let result = f();
        BUCKETS.with(|b| *b.borrow_mut().entry(name).or_default() += started.elapsed().as_secs_f64() * 1000.);
        result
    }

    pub fn take_buckets() -> Vec<(&'static str, f64)> {
        BUCKETS.with(|b| std::mem::take(&mut *b.borrow_mut()).into_iter().collect())
    }

    pub fn shaped(lines: usize) {
        SHAPED.with(|s| s.set(s.get() + lines));
    }

    /// Milliseconds of chat work and lines shaped since the last call.
    pub fn take() -> (f64, usize) {
        (WORK.with(|w| w.replace(0.)), SHAPED.with(|s| s.replace(0)))
    }
}

pub use pane::{ChatEvent, ChatPane};

actions!(chat, [AddToChat]);

/// The chat that ⌘L adds to: the last one whose composer was used.
#[derive(Default)]
struct CurrentChat(Option<WeakEntity<ChatPane>>);

impl Global for CurrentChat {}

pub fn current_chat(cx: &App) -> Option<Entity<ChatPane>> {
    cx.try_global::<CurrentChat>().and_then(|c| c.0.as_ref()).and_then(WeakEntity::upgrade)
}

pub fn set_current_chat(chat: WeakEntity<ChatPane>, cx: &mut App) {
    cx.set_global(CurrentChat(Some(chat)));
}

use chat_runtime::{ChatService, Update};
use gpui_kit::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// What a hub tells its panes after a pump.
pub struct HubUpdate(pub Rc<Update>);

/// Which chats a hub holds. Each space has its own store and hub on the
/// same engine (docs/learn-pipeline.md): the Chat applet's chats, or Learn's
/// lesson agents, which never show in the Chat applet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Space {
    #[default]
    Chat,
    Learn,
}

impl Space {
    /// The support folder its store lives under (`<support>/chats/…` for
    /// Chat, `<support>/learn/chats/…` for Learn).
    pub(crate) fn store_root(self) -> PathBuf {
        match self {
            Space::Chat => store_root(),
            Space::Learn => store_root().join("learn"),
        }
    }
}

pub struct ChatHub {
    pub service: ChatService,
    /// Which chats it holds.
    pub space: Space,
    /// The Electron import's result, when it ran in this session.
    pub import: Option<chat_store::import::ImportReport>,
    pub import_error: Option<String>,
    watch: notify::Watch,
    /// The chat panes, for unloading chats none shows (`unload`).
    views: unload::Views,
    _pump: Task<()>,
    _sweep: Task<()>,
    /// Usage-limit recovery's clock (`limits`).
    _limits: Task<()>,
}

impl EventEmitter<HubUpdate> for ChatHub {}

#[derive(Default)]
struct Hubs(HashMap<(PathBuf, Space), Entity<ChatHub>>);

impl Global for Hubs {}

/// Where chats are stored: `NOTOLIBRA_CHAT_STORE`, else the app's support folder.
fn store_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("NOTOLIBRA_CHAT_STORE") {
        return PathBuf::from(dir);
    }
    crate::vaults::support_dir().map(Path::to_owned).unwrap_or_else(std::env::temp_dir)
}

/// Electron's app data to import from: `NOTOLIBRA_ELECTRON_DATA` in
/// verification runs (never the real one), the real folder otherwise.
fn electron_data() -> Option<PathBuf> {
    let hidden = std::env::var_os("NOTOLIBRA_CAPTURE").is_some() || std::env::var_os("NOTOLIBRA_BACKGROUND").is_some();
    match std::env::var_os("NOTOLIBRA_ELECTRON_DATA") {
        Some(dir) => Some(PathBuf::from(dir)),
        None if hidden => None,
        None => chat_store::import::electron_user_data(),
    }
}

pub fn init(cx: &mut App) {
    cx.set_global(Hubs::default());
    pane::init_select(cx);
    pane::init_find(cx);
    pane::init_keys(cx);
    // ⌘L from notes, PDFs, books, code and terminals (`AddToChat`, handled by the workspace).
    cx.bind_keys([KeyBinding::new("cmd-l", AddToChat, None)]);
    cx.on_app_quit(|cx| {
        let hubs: Vec<Entity<ChatHub>> = cx.global::<Hubs>().0.values().cloned().collect();
        for hub in hubs {
            hub.update(cx, |hub, _| hub.service.shutdown());
        }
        async {}
    })
    .detach();
}

/// The Chat applet's hub for a vault, created (with the one-time Electron
/// import and a Codex and Claude Code check) the first time a chat pane asks.
pub fn hub(vault: &Path, cx: &mut App) -> Option<Entity<ChatHub>> {
    hub_in(vault, Space::Chat, cx)
}

/// The hub that holds `chat`, among the vault's open hubs (chat ids are
/// unique across spaces), else the Chat applet's.
pub fn hub_of(vault: &Path, chat: &str, cx: &mut App) -> Option<Entity<ChatHub>> {
    let found = cx.global::<Hubs>().0.iter().find(|((v, _), hub)| v == vault && hub.read(cx).service.has_thread(chat)).map(|(_, hub)| hub.clone());
    found.or_else(|| hub(vault, cx))
}

/// What picks up a reply cut off by the app closing: the Chat applet's
/// "Continue where you left off.", and for a lesson's agents an app event
/// that says why.
pub fn resume_text(space: Space) -> String {
    match space {
        Space::Chat => chat_model::limits::RESUME_TEXT.to_owned(),
        Space::Learn => "<learn_event type=\"resumed\" summary=\"Notolibra restarted\">\nNotolibra closed while you were working, so your last reply was cut off. Continue where you left off: check what you had already done (the lesson's files, your tools' results, your agents' reports) before redoing anything.\n</learn_event>".to_owned(),
    }
}

/// The vault's Chat hub if it is open (none is opened).
pub fn open_hub(vault: &Path, cx: &App) -> Option<Entity<ChatHub>> {
    cx.try_global::<Hubs>()?.0.get(&(vault.to_owned(), Space::Chat)).cloned()
}

/// The open hub that holds `chat`, without opening one.
fn open_hub_of(vault: &Path, chat: &str, cx: &App) -> Option<Entity<ChatHub>> {
    let hubs = &cx.try_global::<Hubs>()?.0;
    hubs.iter().find(|((v, _), hub)| v == vault && hub.read(cx).service.has_thread(chat)).map(|(_, hub)| hub.clone())
}

/// A space's hub for a vault if it is open, without opening it.
pub fn hub_in_if_open(vault: &Path, space: Space, cx: &App) -> Option<Entity<ChatHub>> {
    cx.try_global::<Hubs>()?.0.get(&(vault.to_owned(), space)).cloned()
}

/// A space's hub for a vault, created the first time it is asked for. The
/// Learn hub has its own store, no Electron import and no search index; its
/// chats get the Learn tools and the roles' instructions.
pub fn hub_in(vault: &Path, space: Space, cx: &mut App) -> Option<Entity<ChatHub>> {
    if let Some(hub) = cx.global::<Hubs>().0.get(&(vault.to_owned(), space)) {
        return Some(hub.clone());
    }
    let (sender, mut receiver) = futures::channel::mpsc::unbounded::<()>();
    let waker: chat_runtime::Waker = std::sync::Arc::new(move || {
        let _ = sender.unbounded_send(());
    });
    let mut service = match ChatService::open(vault, &space.store_root(), waker) {
        Ok(service) => service,
        Err(error) => {
            log::error!("chat: cannot open the chat store: {error}");
            return None;
        }
    };
    let (mut import, mut import_error) = (None, None);
    if space == Space::Chat
        && let Some(data) = electron_data()
        && !chat_store::import::imported_before(service.store())
    {
        match service.import_electron(&data) {
            Ok(report) => {
                log::info!("chat: imported {} Electron chats ({} already here, {} unreadable)", report.imported, report.existing, report.unreadable.len());
                import = Some(report);
            }
            Err(error) => {
                log::error!("chat: the Electron import failed: {error}");
                import_error = Some(error.to_string());
            }
        }
    }
    service.set_tools(crate::app_tools::host::host(vault.to_owned(), space, cx), &crate::app_tools::guide(space));
    // Settings → Text generation's model, app-wide; read before each title run.
    service.set_text_model(std::sync::Arc::new(|| model_picker::text_model_choice(model_picker::TextFeature::Text)));
    if space == Space::Learn {
        service.set_roles(crate::learn::agents::roles());
        // A lesson's agents cut off by the app closing carry on by themselves.
        crate::learn::agents::resume_closed(&mut service);
    }
    service.probe();
    // Searching every chat's messages: the service keeps the index current.
    if space == Space::Chat
        && let Some(index) = search::index(vault, cx)
    {
        service.set_search(index);
    }
    let hub = cx.new(|cx| {
        let pump = cx.spawn(async move |this: WeakEntity<ChatHub>, cx: &mut AsyncApp| {
            use futures::StreamExt as _;
            while receiver.next().await.is_some() {
                // Everything that arrived since: one pump per wake.
                let alive = this
                    .update(cx, |hub, cx| {
                        let update = perf::time(|| perf::timed("pump", || hub.service.pump()));
                        if !update.changes.is_empty() || !update.errors.is_empty() || !update.loaded.is_empty() || update.status {
                            hub.watch(&update, cx);
                            cx.emit(HubUpdate(Rc::new(update)));
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        });
        let sweep = unload::start(cx);
        let limits = limits::start(cx);
        // Idle compaction's clock (`idle_compact`); it ends with the hub.
        idle_compact::start(cx).detach();
        ChatHub { service, space, import, import_error, watch: Default::default(), views: Default::default(), _pump: pump, _sweep: sweep, _limits: limits }
    });
    cx.global_mut::<Hubs>().0.insert((vault.to_owned(), space), hub.clone());
    Some(hub)
}

/// A chat's title, if its vault's hub has it loaded and it has one.
pub fn chat_title(vault: &Path, chat: &str, cx: &App) -> Option<String> {
    let hub = &open_hub_of(vault, chat, cx)?;
    hub.read(cx).service.engine().thread(chat).map(|t| t.record.meta.title.trim().to_owned()).filter(|t| !t.is_empty())
}

/// Whether a chat's turn is running, if its vault's hub has it loaded
/// (`request_tab` waits only while it is).
pub fn chat_busy(vault: &Path, chat: &str, cx: &App) -> Option<bool> {
    let hub = &open_hub_of(vault, chat, cx)?;
    hub.read(cx).service.engine().thread(chat).map(|t| t.record.meta.status.busy())
}

/// A chat's permissions now, if its vault's hub has it loaded.
pub fn chat_mode(vault: &Path, chat: &str, cx: &App) -> Option<chat_model::RuntimeMode> {
    let hub = &open_hub_of(vault, chat, cx)?;
    hub.read(cx).service.engine().thread(chat).map(|t| t.record.meta.settings.mode)
}

/// The folder a chat's images are kept in (its sent images, and pictures
/// the app tools save for its replies), if the chat exists.
pub fn chat_images_dir(vault: &Path, chat: &str, cx: &App) -> Option<PathBuf> {
    let hub = &open_hub_of(vault, chat, cx)?;
    let hub = hub.read(cx);
    hub.service.engine().thread(chat)?;
    Some(hub.service.store().images_dir(chat))
}

/// Drops a vault's hub, as quitting does (verification runs; its service
/// must be shut down first).
pub fn forget_hub_for_test(vault: &Path, cx: &mut App) {
    cx.global_mut::<Hubs>().0.retain(|(v, _), _| v != vault);
}

impl ChatHub {
    /// Runs a command and tells the panes what changed.
    pub fn command(&mut self, command: chat_model::Command, cx: &mut Context<Self>) -> Rc<Update> {
        // Stop ends the chat's requests to act in a web tab (`request_tab`).
        if let chat_model::Command::Interrupt { thread } = &command
            && let Some(control) = crate::app_tools::tab_control::TabControl::get(cx)
        {
            control.update(cx, |control, cx| control.stop_chat(thread, cx));
        }
        // …and its asks to message other chats (`app_tools::chats`).
        if let chat_model::Command::Interrupt { thread } = &command {
            let asks = crate::app_tools::chats::ChatAsks::entity(cx);
            asks.update(cx, |asks, cx| asks.stop_chat(thread, cx));
        }
        let update = Rc::new(self.service.command(command));
        cx.emit(HubUpdate(update.clone()));
        update
    }
}
