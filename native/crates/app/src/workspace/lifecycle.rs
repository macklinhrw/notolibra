//! When tabs' views are built and let go (native/README.md, Pane workspace
//! → Tab switching and unloading).
//!
//! **Swap first, load after.** A tab whose view isn't built (never shown
//! since launch, or unloaded) is shown at once: the press makes it active
//! and the next frame draws its tab and its pane's theme surface. Its view
//! is built at the start of the frame after that, so building a long note
//! or a reader never holds back the swap.
//!
//! **Unloading** (`src/workspace/unloading.ts`, docs/workspaces.md): a
//! hidden tab not seen for the "Unload tabs not viewed for" setting's time
//! (`unloadTabsAfter`, 30 minutes by default, 0 never) lets go of its view
//! and keeps its tab, dimmed; selecting it builds the view again where it
//! was. Checked once a minute and when the window becomes active (the clock
//! may have jumped, as after sleep). Only the heavy kinds unload: notes,
//! PDFs, books, the Books library, code, the graph, Feeds (its view, list
//! and reader come back from the pane's state) and (as Chrome discards
//! tabs; the Electron app's web panes didn't unload) web pages. Never: a
//! visible tab, a note with unsaved edits (nor its other views, which share
//! the draft), unsaved code, a web page the Audio panel lists (playing
//! sound, or muted or paused from the panel, as Chrome keeps audible tabs;
//! Macklin, November 1, 2026: a tab unloaded while playing audio), or a
//! terminal (its shell would end with the view). A tab hidden since launch isn't counted as seen: it was never
//! built, so it isn't dimmed.
//!
//! What a reloaded view gets back: a note its view, scroll, selection and
//! collapsed folds; a PDF its page, zoom, rotation and modes and a book its
//! position (both kept in the pane's state as they change); a web page its
//! address and scroll (the engine starts a new page, without the old one's
//! back and forward list).
//!
//! **Memory pressure**, as Chrome's Memory Saver: when macOS reports memory
//! pressure (a dispatch source), hidden tabs unload early, least recently
//! seen first: at "warning" those not seen for five minutes, at "critical"
//! all of them.
//!
//! **Workspaces** (`spaces`): every tab of a hidden workspace is a hidden
//! tab, so the minute check and pressure reach them too
//! (`check_unloading_everywhere`, `relieve_pressure_everywhere`: hidden
//! workspaces' pages first).

use super::{PaneContent, PaneWorkspace};
use crate::note_pane::NoteSnapshot;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// The pane state key marking a web page `browse` opened minimized for a
/// chat (`open_page_behind`); restoring it removes the mark.
pub(super) const BEHIND_KEY: &str = "agentBehind";
/// How long an agent's minimized page stays once its chat's turn has ended
/// and no tool has used it (Macklin, November 1, 2026: "the tabs don't seem
/// to be expiring and closing on their own when the agent is no longer
/// using them and its task is complete"). Long enough for a quick
/// follow-up message to find the page where it was.
pub const AGENT_PAGE_EXPIRY: Duration = Duration::from_secs(5 * 60);

/// `unloadableKinds`, plus web pages.
const UNLOADABLE: &[&str] = &["note", "pdf", "epub", "ebooks", "code", "graph", "browser", "feeds"];
/// A note or code file at least this long is built after the swap frame;
/// a shorter one builds in a few milliseconds and shows in the swap frame
/// itself. PDFs, books and pages build at once and load off the UI thread,
/// showing their own progress.
const DEFER_FROM_BYTES: u64 = 16 * 1024;
/// How often the timer looks; unloading itself is checked every minute.
const TICK: Duration = Duration::from_secs(10);
const CHECK_EVERY: u32 = 6;

/// What a reloaded view gets back.
enum Restore {
    Note(NoteSnapshot),
    Browser(f64),
}

#[derive(Default)]
pub(super) struct Lifecycle {
    /// When each pane was last on screen (now, for the visible ones).
    last_seen: HashMap<String, Instant>,
    /// Panes unloaded for being idle (dimmed tabs).
    pub unloaded: HashSet<String>,
    restore: HashMap<String, Restore>,
    /// Shown panes whose views are built at the start of the next frame.
    waiting: HashSet<String>,
    /// The waiting pane to focus once built.
    focus_after: Option<String>,
    scheduled: bool,
    /// The checks' clock, ahead of the real one.
    pub clock_offset: Duration,
    /// The checks' setting, in place of the vault's.
    pub minutes: Option<u32>,
    ticks: u32,
    _ticker: Option<Task<()>>,
    _activation: Option<Subscription>,
    _quit: Option<Subscription>,
}

/// Memory pressure levels, from the dispatch source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pressure {
    Warning,
    Critical,
}

impl PaneWorkspace {
    /// Starts the minute check and the memory-pressure watch.
    pub(super) fn start_lifecycle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use futures::StreamExt as _;
        let mut pressure = pressure::subscribe();
        let handle = window.window_handle();
        self.lifecycle._ticker = Some(cx.spawn(async move |this, cx| {
            let mut listening = true;
            loop {
                let wait = cx.background_executor().timer(TICK);
                let level = if listening {
                    match futures::future::select(wait, pressure.next()).await {
                        futures::future::Either::Left(_) => None,
                        futures::future::Either::Right((level, _)) => {
                            listening = level.is_some();
                            level
                        }
                    }
                } else {
                    wait.await;
                    None
                };
                // Every workspace's tabs, hidden workspaces' too (`spaces`).
                let tick = |this: &mut Self, cx: &mut Context<Self>| match level {
                    Some(level) => {
                        this.relieve_pressure_everywhere(level, cx);
                    }
                    None => {
                        this.lifecycle.ticks += 1;
                        if this.lifecycle.ticks % CHECK_EVERY == 0 {
                            this.check_unloading_everywhere(cx);
                        }
                    }
                };
                if this.update(cx, tick).is_err() {
                    break;
                }
                // Agents' pages they're done with close (needs the window).
                let _ = cx.update_window(handle, |_, window, cx| {
                    let _ = this.update(cx, |this, cx| this.expire_agent_pages(window, cx));
                });
            }
        }));
        self.lifecycle._activation = Some(cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.check_unloading_everywhere(cx);
            }
        }));
        // Layouts are written off the UI thread (`store`): finish at quit.
        self.lifecycle._quit = Some(cx.on_app_quit(|_, _| {
            super::store::flush();
            async {}
        }));
    }

    /// The clock unloading runs on (the checks move it forward).
    pub(super) fn now(&self) -> Instant {
        Instant::now() + self.lifecycle.clock_offset
    }

    fn unload_minutes(&self, cx: &App) -> u32 {
        self.lifecycle.minutes.unwrap_or_else(|| crate::appearance::settings(cx).unload_tabs_after)
    }

    /// The panes on screen; none while a hidden workspace is swapped in
    /// (`spaces`).
    pub(super) fn shown_panes(&self) -> Vec<String> {
        if self.spaces.hidden {
            return Vec::new();
        }
        self.layout.visible_groups().iter().filter_map(|g| g.active_view.clone()).collect()
    }

    /// Marks the panes on screen as seen now.
    pub(super) fn mark_seen(&mut self) {
        let now = self.now();
        for id in self.shown_panes() {
            self.lifecycle.last_seen.insert(id, now);
        }
    }

    /// Closes the agents' pages that are done: opened minimized by `browse`
    /// (still marked [`BEHIND_KEY`], so never brought into sight), their
    /// chat's turn over, and neither a tool nor the turn has used them for
    /// [`AGENT_PAGE_EXPIRY`]. Checked every tick (10 s); the active
    /// workspace's pages only. Returns how many closed.
    pub(super) fn expire_agent_pages(&mut self, window: &mut Window, cx: &mut Context<Self>) -> usize {
        use crate::app_tools::tab_control::OWNER_KEY;
        let now = self.now();
        let vault = self.vault.clone();
        let behind: Vec<(String, String)> = self
            .layout
            .minimized
            .iter()
            .flat_map(|m| m.group.views.iter())
            .filter_map(|id| {
                let pane = self.layout.panels.get(id)?;
                pane.state.get(BEHIND_KEY)?;
                let owner = pane.state.get(OWNER_KEY)?.as_str()?;
                Some((id.clone(), owner.to_owned()))
            })
            .collect();
        let mut closed = 0;
        for (id, chat) in behind {
            // While the turn runs the page counts as in use, so the wait
            // starts when the turn ends.
            if crate::chat::chat_busy(&vault, &chat, cx) == Some(true) {
                self.lifecycle.last_seen.insert(id, now);
                continue;
            }
            // Not seen since launch: counted from now.
            let used = *self.lifecycle.last_seen.entry(id.clone()).or_insert(now);
            if now.saturating_duration_since(used) < AGENT_PAGE_EXPIRY {
                continue;
            }
            self.close(&id, window, cx);
            closed += 1;
        }
        closed
    }

    /// The checks: [`Self::expire_agent_pages`] as if `later` had passed.
    pub fn expire_agent_pages_for_test(&mut self, later: Duration, window: &mut Window, cx: &mut Context<Self>) -> usize {
        let before = self.lifecycle.clock_offset;
        self.lifecycle.clock_offset += later;
        let closed = self.expire_agent_pages(window, cx);
        self.lifecycle.clock_offset = before;
        closed
    }

    /// Counts pane `id` as seen now, though it isn't on screen (an agent
    /// works in it), so it isn't unloaded meanwhile.
    pub(super) fn touch(&mut self, id: &str) {
        let now = self.now();
        self.lifecycle.last_seen.insert(id.to_owned(), now);
    }

    /// Whether `id`'s view, not yet built, waits for the frame after the
    /// one that shows it.
    pub(super) fn waits_to_mount(&self, id: &str) -> bool {
        self.lifecycle.waiting.contains(id)
    }

    /// Called as `id` becomes active: a pane without its view is shown
    /// first and built a frame later.
    pub(super) fn defer_mount(&mut self, id: &str, focus: bool) {
        if self.contents.contains_key(id) || self.restoring {
            return;
        }
        let Some(pane) = self.layout.panels.get(id) else { return };
        let long = |resource: &Option<String>| {
            resource
                .as_ref()
                .is_some_and(|resource| std::fs::metadata(self.vault.join(resource)).is_ok_and(|meta| meta.len() >= DEFER_FROM_BYTES))
        };
        let defer = match pane.kind.as_str() {
            "note" | "code" => long(&pane.resource),
            "graph" => true,
            _ => false,
        };
        if defer {
            self.lifecycle.waiting.insert(id.to_owned());
            if focus {
                self.lifecycle.focus_after = Some(id.to_owned());
            }
        }
    }

    /// A workspace switch (`spaces`): every visible pane without its view
    /// is shown first and built a frame later; `focus` once built.
    pub(super) fn defer_shown(&mut self, focus: Option<&str>) {
        for id in self.shown_panes() {
            if !self.contents.contains_key(&id) && self.layout.panels.contains_key(&id) {
                self.lifecycle.waiting.insert(id.clone());
                if focus == Some(id.as_str()) {
                    self.lifecycle.focus_after = Some(id);
                }
            }
        }
    }

    /// A tab moving to another workspace takes its clock, dimming and
    /// place to return to (`spaces::move_to_workspace`).
    pub(super) fn take_lifecycle(&mut self, id: &str) -> Kept {
        Kept {
            seen: self.lifecycle.last_seen.remove(id),
            unloaded: self.lifecycle.unloaded.remove(id),
            restore: self.lifecycle.restore.remove(id),
        }
    }

    pub(super) fn put_lifecycle(&mut self, id: &str, kept: Kept) {
        if let Some(seen) = kept.seen {
            self.lifecycle.last_seen.insert(id.to_owned(), seen);
        }
        if kept.unloaded {
            self.lifecycle.unloaded.insert(id.to_owned());
        }
        if let Some(restore) = kept.restore {
            self.lifecycle.restore.insert(id.to_owned(), restore);
        }
    }

    /// A tab switch (a press on its tab, the tab list, ⌘-number, ⌃Tab):
    /// shows the tab now and builds its view after the frame that shows it.
    pub fn switch_to_tab(&mut self, id: &str, focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.defer_mount(id, focus);
        self.activate(id, focus, window, cx);
    }

    /// From the workspace's render: once the frame showing the waiting
    /// panes is drawn, builds them at the start of the next.
    pub(super) fn schedule_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lifecycle.waiting.is_empty() || self.lifecycle.scheduled {
            return;
        }
        self.lifecycle.scheduled = true;
        let workspace = cx.entity().downgrade();
        window.on_next_frame(move |window, cx| {
            let _ = workspace.update(cx, |this, cx| this.mount_waiting(window, cx));
        });
    }

    fn mount_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.lifecycle.scheduled = false;
        let shown: HashSet<String> = self.shown_panes().into_iter().collect();
        let focus = self.lifecycle.focus_after.take();
        let waiting: Vec<String> = self.lifecycle.waiting.drain().collect();
        for id in waiting {
            // Switched away again before it was built: it waits to be shown.
            if !shown.contains(&id) || self.contents.contains_key(&id) {
                continue;
            }
            self.mount(&id, window, cx);
            if focus.as_deref() == Some(id.as_str()) && self.active_pane().as_deref() == Some(id.as_str()) {
                self.focus_pane(&id, window, cx);
            }
        }
        cx.notify();
    }

    /// After `mount`: gives a reloaded view its place back.
    pub(super) fn restore_after_mount(&mut self, id: &str, cx: &mut Context<Self>) {
        self.lifecycle.unloaded.remove(id);
        let Some(restore) = self.lifecycle.restore.remove(id) else { return };
        match (restore, self.contents.get(id)) {
            (Restore::Note(snapshot), Some(PaneContent::Note(note))) => note.update(cx, |note, cx| note.restore(snapshot, cx)),
            (Restore::Browser(top), Some(PaneContent::Browser(browser))) if top > 0. => {
                let browser = browser.downgrade();
                cx.spawn(async move |_, cx| {
                    // Once the page has loaded again (up to 15 s).
                    for _ in 0..300 {
                        cx.background_executor().timer(Duration::from_millis(50)).await;
                        let Ok(loaded) = browser.update(cx, |browser, _| browser.has_loaded_page()) else { return };
                        if loaded {
                            let _ = browser.update(cx, |browser, _| browser.run_script(&format!("window.scrollTo(0, {top})")));
                            return;
                        }
                    }
                })
                .detach();
            }
            _ => {}
        }
    }

    /// Forgets a closed pane.
    pub(super) fn forget_lifecycle(&mut self, id: &str) {
        self.lifecycle.last_seen.remove(id);
        self.lifecycle.unloaded.remove(id);
        self.lifecycle.restore.remove(id);
        self.lifecycle.waiting.remove(id);
    }

    /// Whether `id`'s view may be let go of now (see the module's notes).
    pub(super) fn can_unload(&self, id: &str, cx: &App) -> bool {
        let Some(pane) = self.layout.panels.get(id) else { return false };
        if !UNLOADABLE.contains(&pane.kind.as_str()) || self.shown_panes().iter().any(|shown| shown == id) {
            return false;
        }
        match self.contents.get(id) {
            Some(PaneContent::Note(note)) => {
                // Views of one note share its draft: any unsaved keeps all.
                let resource = pane.resource.clone();
                !note.read(cx).has_unsaved(cx)
                    && !self.contents.iter().any(|(other, content)| {
                        matches!(content, PaneContent::Note(view) if view.read(cx).has_unsaved(cx))
                            && self.layout.panels.get(other).is_some_and(|p| p.resource == resource)
                    })
            }
            Some(PaneContent::Code(code)) => !code.read(cx).dirty(cx),
            Some(PaneContent::Browser(browser)) => !browser.read(cx).keeps_audio(),
            Some(PaneContent::Pdf(_) | PaneContent::Epub(_) | PaneContent::Books(_) | PaneContent::Tool(_) | PaneContent::Feeds(_)) => true,
            _ => false,
        }
    }

    /// Lets go of `id`'s view, keeping its tab and what reloading needs.
    pub(super) fn unload(&mut self, id: &str, cx: &mut Context<Self>) {
        let restore = match self.contents.get(id) {
            Some(PaneContent::Note(note)) => Some(Restore::Note(note.read(cx).snapshot(cx))),
            Some(PaneContent::Browser(browser)) => browser.read(cx).scroll_metrics().map(|m| Restore::Browser(m.top)),
            _ => None,
        };
        let kind = self.layout.panels.get(id).map(|p| p.kind.clone()).unwrap_or_default();
        log::info!("workspace: unloaded {kind} {}", self.title(id).title);
        self.unmount(id, cx);
        self.update_shared();
        if let Some(restore) = restore {
            self.lifecycle.restore.insert(id.to_owned(), restore);
        }
        self.lifecycle.unloaded.insert(id.to_owned());
        cx.notify();
    }

    /// The minute check: unloads hidden tabs not seen for the setting's
    /// time. Returns how many it unloaded.
    pub(super) fn check_unloading(&mut self, cx: &mut Context<Self>) -> usize {
        self.mark_seen();
        let minutes = self.unload_minutes(cx);
        if minutes == 0 {
            return 0;
        }
        let limit = Duration::from_secs(u64::from(minutes) * 60);
        let now = self.now();
        let idle: Vec<String> = self
            .contents
            .keys()
            // Built but never on screen (as a check may): it counts from now.
            .filter(|id| now.saturating_duration_since(self.lifecycle.last_seen.get(*id).copied().unwrap_or(now)) >= limit)
            .cloned()
            .collect();
        for id in &idle {
            self.lifecycle.last_seen.entry(id.clone()).or_insert(now);
        }
        let mut count = 0;
        for id in idle {
            if self.can_unload(&id, cx) {
                self.unload(&id, cx);
                count += 1;
            }
        }
        count
    }

    /// Under memory pressure: unloads hidden tabs early, least recently
    /// seen first. Returns how many it unloaded.
    pub(super) fn relieve_pressure(&mut self, level: Pressure, cx: &mut Context<Self>) -> usize {
        let count = self.unload_idle(pressure_floor(level), None, cx);
        log::info!("workspace: memory pressure ({level:?}): unloaded {count} tabs");
        count
    }

    /// Unloads hidden tabs not seen for `floor` (of `kinds` only, if
    /// given), least recently seen first. Returns how many it unloaded.
    pub(super) fn unload_idle(&mut self, floor: Duration, kinds: Option<&[&str]>, cx: &mut Context<Self>) -> usize {
        self.mark_seen();
        let now = self.now();
        let mut idle: Vec<(Instant, String)> = self
            .contents
            .keys()
            .filter(|id| kinds.is_none_or(|kinds| self.layout.panels.get(*id).is_some_and(|p| kinds.contains(&p.kind.as_str()))))
            .map(|id| (self.lifecycle.last_seen.get(id).copied().unwrap_or(now), id.clone()))
            .filter(|(seen, _)| now.saturating_duration_since(*seen) >= floor)
            .collect();
        idle.sort();
        let mut count = 0;
        for (_, id) in idle {
            if self.can_unload(&id, cx) {
                self.unload(&id, cx);
                count += 1;
            }
        }
        count
    }
}

/// How long a hidden tab must have gone unseen to unload at a pressure level.
pub(super) fn pressure_floor(level: Pressure) -> Duration {
    match level {
        Pressure::Warning => Duration::from_secs(5 * 60),
        Pressure::Critical => Duration::ZERO,
    }
}

/// Whether tabs of this kind unload.
pub(super) fn unloadable_kind(kind: &str) -> bool {
    UNLOADABLE.contains(&kind)
}

/// A tab's unloading state, carried to another workspace with it.
pub(super) struct Kept {
    seen: Option<Instant>,
    unloaded: bool,
    restore: Option<Restore>,
}

/// macOS's memory-pressure notifications (`DISPATCH_SOURCE_TYPE_MEMORYPRESSURE`),
/// passed to every workspace that listens.
mod pressure {
    use super::Pressure;
    use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
    use std::ffi::c_void;
    use std::sync::{Mutex, Once};

    static LISTENERS: Mutex<Vec<UnboundedSender<Pressure>>> = Mutex::new(Vec::new());
    static START: Once = Once::new();

    const WARN: usize = 0x02;
    const CRITICAL: usize = 0x04;

    #[link(name = "System", kind = "dylib")]
    unsafe extern "C" {
        static _dispatch_source_type_memorypressure: c_void;
        fn dispatch_get_global_queue(identifier: isize, flags: usize) -> *mut c_void;
        fn dispatch_source_create(kind: *const c_void, handle: usize, mask: usize, queue: *mut c_void) -> *mut c_void;
        fn dispatch_source_set_event_handler(source: *mut c_void, handler: &block2::Block<dyn Fn()>);
        fn dispatch_source_get_data(source: *mut c_void) -> usize;
        fn dispatch_resume(object: *mut c_void);
    }

    pub fn subscribe() -> UnboundedReceiver<Pressure> {
        START.call_once(|| {
            if std::env::var_os("NOTOLIBRA_CAPTURE").is_some() {
                // Checks simulate pressure (`relieve_pressure`) instead.
                return;
            }
            // SAFETY: libdispatch calls on the main thread at startup; the
            // source lives for the process, its handler on a global queue.
            unsafe {
                let queue = dispatch_get_global_queue(0, 0);
                let source = dispatch_source_create(&raw const _dispatch_source_type_memorypressure, 0, WARN | CRITICAL, queue);
                if source.is_null() {
                    return;
                }
                let source_address = source as usize;
                let handler = block2::RcBlock::new(move || {
                    let data = dispatch_source_get_data(source_address as *mut c_void);
                    let level = if data & CRITICAL != 0 { Pressure::Critical } else { Pressure::Warning };
                    log::info!("memory pressure: {level:?}");
                    LISTENERS.lock().unwrap().retain(|sender| sender.unbounded_send(level).is_ok());
                });
                dispatch_source_set_event_handler(source, &handler);
                dispatch_resume(source);
            }
        });
        let (sender, receiver) = unbounded();
        LISTENERS.lock().unwrap().push(sender);
        receiver
    }
}
