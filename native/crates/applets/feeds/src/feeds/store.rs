//! The open vault's feeds, app-wide (`useFeedSync`, `useSubscriptions` and
//! `feedEdits` in `src/feeds/store.ts`): one [`Feeds`] entity per vault,
//! holding the feed service (`::feeds::service`) and the Subscriptions note
//! as parsed.
//!
//! - **The note is the authority.** It is read from an open pane's draft,
//!   else the file, when the vault opens and whenever the vault index
//!   reports it changed (or a draft did), and the service follows it.
//!   Editing it by hand, in Files or in another app changes the applet.
//! - **Edits** (follow, import, unsubscribe, rename) are line edits of the
//!   note: through the open pane's draft (one more change, autosaved) or the
//!   file; the note is created on first use, with the new-note properties.
//! - **Refreshing:** stale feeds are fetched when the vault opens and every
//!   5 minutes, each at most every half hour; all off the UI thread. The
//!   service's changes come back here, settled for 120 ms, and bump
//!   [`Feeds::generation`], which the panes watch.

use ::feeds::net::Ureq;
use ::feeds::service::{self, FeedService, SearchEndpoints};
use ::feeds::subscriptions::{self, Parsed};
use futures::StreamExt as _;
use gpui_kit::*;
use organize::actions::Notes as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub struct Feeds {
    pub vault: PathBuf,
    /// Opened off the UI thread; `None` until its cache is read.
    pub service: Option<Arc<FeedService>>,
    /// The Subscriptions note's vault path.
    pub path: String,
    /// Whether the note exists (or a pane shows it).
    pub exists: bool,
    /// The note has been read at least once.
    pub ready: bool,
    pub parsed: Arc<Parsed>,
    /// Bumped by fetches, marks and the note: panes query again.
    pub generation: u64,
    signature: Option<String>,
    _tasks: Vec<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

struct Global_(Option<Entity<Feeds>>);

impl Global for Global_ {}

fn verification() -> bool {
    std::env::var_os("NOTOLIBRA_CAPTURE").is_some() || cfg!(test)
}

/// The directories words are searched in: Feedly's and Apple's, or a
/// verification run's stand-in (`NOTOLIBRA_FEED_SEARCH=<origin>`).
fn endpoints() -> SearchEndpoints {
    match std::env::var("NOTOLIBRA_FEED_SEARCH") {
        Ok(origin) if verification() => SearchEndpoints { feeds: format!("{origin}/feeds"), podcasts: format!("{origin}/podcasts") },
        _ => SearchEndpoints::default(),
    }
}

/// Starts the open vault's feeds (they refresh with or without the applet
/// open, as Electron's app-level sync does), and again for another vault.
pub fn init(cx: &mut App) {
    Feeds::get(cx);
    cx.observe_global::<crate::appearance::Appearance>(|cx| {
        let vault = crate::appearance::vault(cx).map(Path::to_owned);
        match Feeds::current(cx) {
            Some(feeds) if Some(feeds.read(cx).vault.clone()) == vault => {
                // The Feeds folder may have moved.
                let path = subscriptions::path(&crate::appearance::settings(cx).feeds_folder);
                if feeds.read(cx).path != path {
                    feeds.update(cx, |feeds, cx| {
                        feeds.path = path;
                        feeds.reload(cx);
                    });
                }
            }
            _ => {
                Feeds::get(cx);
            }
        }
    })
    .detach();
}

impl Feeds {
    pub fn get(cx: &mut App) -> Entity<Feeds> {
        let vault = crate::appearance::vault(cx).map(Path::to_owned).unwrap_or_default();
        if let Some(Some(existing)) = cx.try_global::<Global_>().map(|g| g.0.clone())
            && existing.read(cx).vault == vault
        {
            return existing;
        }
        let entity = cx.new(|cx| Feeds::new(vault, cx));
        cx.set_global(Global_(Some(entity.clone())));
        entity
    }

    pub fn current(cx: &App) -> Option<Entity<Feeds>> {
        cx.try_global::<Global_>().and_then(|g| g.0.clone())
    }

    fn new(vault: PathBuf, cx: &mut Context<Self>) -> Feeds {
        let path = subscriptions::path(&crate::appearance::settings(cx).feeds_folder);
        let (wake, mut wakes) = futures::channel::mpsc::unbounded::<()>();
        // The service's changes, settled for 120 ms (`onChanged`'s timer).
        let listen = cx.spawn(async move |this: WeakEntity<Feeds>, cx: &mut AsyncApp| {
            while wakes.next().await.is_some() {
                cx.background_executor().timer(Duration::from_millis(120)).await;
                while wakes.try_recv().is_ok() {}
                if this.update(cx, |this, cx| this.bump(cx)).is_err() {
                    break;
                }
            }
        });
        let support = crate::vaults::support_dir().map(Path::to_owned).unwrap_or_else(|| std::env::temp_dir().join("notolibra-feeds"));
        let key = vault_index::canonical(&vault).to_string_lossy().into_owned();
        let directory = service::vault_directory(&support, &key);
        let open = cx.background_executor().spawn(async move {
            let net: Arc<dyn ::feeds::net::Net> =
                Arc::new(Ureq::new(&format!("Notolibra/{} (+feed reader)", env!("CARGO_PKG_VERSION")), ::feeds::net::TIMEOUT));
            let emit = wake.clone();
            FeedService::open(service::Options {
                directory,
                net,
                emit: Arc::new(move || {
                    let _ = emit.unbounded_send(());
                }),
                now: Arc::new(service::now_ms),
                search: endpoints(),
            })
        });
        let opened = cx.spawn(async move |this: WeakEntity<Feeds>, cx: &mut AsyncApp| {
            let service = open.await;
            let _ = this.update(cx, |this, cx| {
                this.service = Some(service);
                this.signature = None;
                this.reload(cx);
                cx.notify();
            });
        });
        // Stale feeds every 5 minutes (each at most every half hour).
        let timer = cx.spawn(async move |this: WeakEntity<Feeds>, cx: &mut AsyncApp| {
            loop {
                cx.background_executor().timer(Duration::from_millis(service::CHECK_EVERY_MS)).await;
                let Ok(Some(service)) = this.read_with(cx, |this, _| this.service.clone()) else { break };
                cx.background_executor().spawn(async move { service.refresh_stale() }).await;
            }
        });
        let index = crate::index::IndexService::of(&vault, cx);
        let drafts = crate::index::DraftsChanged::entity(cx);
        let subscriptions = vec![
            cx.subscribe(&index, |this: &mut Feeds, _, change: &Arc<vault_index::Change>, cx| {
                let path = &this.path;
                let touched = change.initial || change.entries.iter().chain(&change.changed).chain(&change.removed).any(|p| p == path);
                if touched {
                    this.reload(cx);
                }
            }),
            // Typing in the open note: only its own draft matters.
            cx.observe(&drafts, |this: &mut Feeds, _, cx| {
                let folder = this.path.rsplit_once('/').map_or("", |(folder, _)| folder).to_owned();
                if crate::task_notes::drafts(cx, &folder).iter().any(|(path, _)| *path == this.path) {
                    this.reload(cx);
                }
            }),
        ];
        let mut feeds = Feeds {
            vault,
            service: None,
            path,
            exists: false,
            ready: false,
            parsed: Arc::default(),
            generation: 0,
            signature: None,
            _tasks: vec![listen, opened, timer],
            _subscriptions: subscriptions,
        };
        feeds.reload(cx);
        feeds
    }

    fn bump(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        cx.notify();
    }

    /// The note's text: an open pane's draft, else the file.
    fn read_note(&self, cx: &mut App) -> Option<String> {
        crate::task_notes::AppNotes::new(cx, &self.vault).read(&self.path).ok().flatten()
    }

    /// Reads the note again; the service follows a changed list.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let text = self.read_note(cx);
        self.exists = text.is_some();
        self.ready = true;
        let parsed = text.as_deref().map(subscriptions::parse).unwrap_or_default();
        let list: Vec<(String, String)> = parsed.subscriptions.iter().map(|s| (s.url.clone(), s.title.clone())).collect();
        let signature = list.iter().map(|(u, t)| format!("{u}\t{t}")).collect::<Vec<_>>().join("\n");
        if *self.parsed != parsed {
            self.parsed = Arc::new(parsed);
            self.generation += 1;
            cx.notify();
        }
        let Some(service) = self.service.clone() else { return };
        if self.signature.as_deref() == Some(signature.as_str()) {
            return;
        }
        self.signature = Some(signature);
        let task = cx.background_executor().spawn(async move {
            let due = service.sync(&list);
            if !due.is_empty() {
                service.refresh(Some(&due));
            }
        });
        cx.spawn(async move |this, cx| {
            task.await;
            let _ = this.update(cx, |this, cx| this.bump(cx));
        })
        .detach();
        self.bump(cx);
    }

    /// `feedEdits`' change: `edit` applied to the note, which is created
    /// (from `# Subscriptions`) on first use.
    pub fn edit(&mut self, edit: impl FnOnce(&str) -> String, cx: &mut Context<Self>) -> Result<(), String> {
        let current = self.read_note(cx);
        match current {
            None => {
                let folder = subscriptions::folder_of(&crate::appearance::settings(cx).feeds_folder);
                let now = chrono::Local::now().naive_local();
                let created = crate::kind_notes::create(
                    &self.vault,
                    &folder,
                    "Subscriptions",
                    &edit("# Subscriptions\n"),
                    now,
                    crate::kind_notes::Taken::Refuse,
                )
                .map_err(|e| if e.contains("already exists") { "The Subscriptions note could not be created.".to_owned() } else { e })?;
                crate::index::of(&self.vault).touched([created.path]);
            }
            Some(text) => {
                let next = edit(&text);
                if next != text {
                    let mut notes = crate::task_notes::AppNotes::new(cx, &self.vault);
                    notes.write(&self.path, &next)?;
                    let written: Vec<String> = notes.written.iter().map(|(p, _)| p.clone()).collect();
                    crate::index::of(&self.vault).touched(written);
                }
            }
        }
        self.reload(cx);
        Ok(())
    }

    /// Follows feeds (`add`), each in its folder.
    pub fn add(&mut self, feeds: &[(String, String, String)], cx: &mut Context<Self>) -> Result<(), String> {
        let feeds = feeds.to_vec();
        self.edit(
            move |content| {
                feeds.iter().fold(content.to_owned(), |next, (title, url, folder)| subscriptions::add(&next, title, url, folder))
            },
            cx,
        )
    }

    pub fn remove(&mut self, url: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let url = url.to_owned();
        self.edit(move |content| subscriptions::remove(content, &url), cx)
    }

    /// Runs `job` with the service off the UI thread, then `done` with its
    /// answer here (nothing when the service isn't open yet).
    pub fn with_service<T: Send + 'static, V: 'static>(
        feeds: &Entity<Feeds>,
        job: impl FnOnce(&FeedService) -> T + Send + 'static,
        done: impl FnOnce(&mut V, T, &mut Context<V>) + 'static,
        cx: &mut Context<V>,
    ) {
        let Some(service) = feeds.read(cx).service.clone() else { return };
        let task = cx.background_executor().spawn(async move { job(&service) });
        cx.spawn(async move |view, cx| {
            let value = task.await;
            let _ = view.update(cx, |view, cx| done(view, value, cx));
        })
        .detach();
    }

    /// Refreshes the given feeds, or all, off the UI thread.
    pub fn refresh(feeds: &Entity<Feeds>, urls: Option<Vec<String>>, cx: &mut App) {
        let Some(service) = feeds.read(cx).service.clone() else { return };
        cx.background_executor().spawn(async move { service.refresh(urls.as_deref()) }).detach();
    }
}
