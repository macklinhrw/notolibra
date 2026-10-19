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
pub mod markdown;
pub mod records;
mod markdown_blocks;
pub mod model_picker;
pub mod pane;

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

pub struct ChatHub {
    pub service: ChatService,
    /// The Electron import's result, when it ran in this session.
    pub import: Option<chat_store::import::ImportReport>,
    pub import_error: Option<String>,
    _pump: Task<()>,
}

impl EventEmitter<HubUpdate> for ChatHub {}

#[derive(Default)]
struct Hubs(HashMap<PathBuf, Entity<ChatHub>>);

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

/// The hub for a vault, created (with the one-time Electron import and a
/// Codex and Claude Code check) the first time a chat pane asks.
pub fn hub(vault: &Path, cx: &mut App) -> Option<Entity<ChatHub>> {
    if let Some(hub) = cx.global::<Hubs>().0.get(vault) {
        return Some(hub.clone());
    }
    let (sender, mut receiver) = futures::channel::mpsc::unbounded::<()>();
    let waker: chat_runtime::Waker = std::sync::Arc::new(move || {
        let _ = sender.unbounded_send(());
    });
    let mut service = match ChatService::open(vault, &store_root(), waker) {
        Ok(service) => service,
        Err(error) => {
            log::error!("chat: cannot open the chat store: {error}");
            return None;
        }
    };
    let (mut import, mut import_error) = (None, None);
    if let Some(data) = electron_data()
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
    service.probe();
    let hub = cx.new(|cx| {
        let pump = cx.spawn(async move |this: WeakEntity<ChatHub>, cx: &mut AsyncApp| {
            use futures::StreamExt as _;
            while receiver.next().await.is_some() {
                // Everything that arrived since: one pump per wake.
                let alive = this
                    .update(cx, |hub, cx| {
                        let update = perf::time(|| perf::timed("pump", || hub.service.pump()));
                        if !update.changes.is_empty() || !update.errors.is_empty() || !update.loaded.is_empty() || update.status {
                            cx.emit(HubUpdate(Rc::new(update)));
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        });
        ChatHub { service, import, import_error, _pump: pump }
    });
    cx.global_mut::<Hubs>().0.insert(vault.to_owned(), hub.clone());
    Some(hub)
}

/// Drops a vault's hub, as quitting does (verification runs; its service
/// must be shut down first).
pub fn forget_hub_for_test(vault: &Path, cx: &mut App) {
    cx.global_mut::<Hubs>().0.remove(vault);
}

impl ChatHub {
    /// Runs a command and tells the panes what changed.
    pub fn command(&mut self, command: chat_model::Command, cx: &mut Context<Self>) -> Rc<Update> {
        let update = Rc::new(self.service.command(command));
        cx.emit(HubUpdate(update.clone()));
        update
    }
}
