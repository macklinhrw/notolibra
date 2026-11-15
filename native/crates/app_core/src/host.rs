//! The workspace as applets see it: the host side of the applet API
//! (docs/cross-platform-core.md → Core applets and extensions; native/README.md → Crates).
//!
//! Applets live in crates of their own and can't name the app's
//! `PaneWorkspace`. What they ask of it goes through [`WorkspaceHost`], which
//! the app implements (`crate::workspace::WorkspaceHandle` in the app crate)
//! and registers per window ([`register`]). The app's own code gets the
//! concrete workspace back with `crate::workspace::of`.
//!
//! Also here, because applets and the workspace share them: how a followed
//! link opens ([`LinkOptions`]), the workspace's frame timing ([`perf`]),
//! whether a layout is being edited ([`LayoutEditing`]), and the checks that
//! say a modal surface is open ([`modal_open`]).

use gpui_kit::*;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// How a followed link opens (`OpenOptions`): `keep` keeps the tab,
/// `background` opens it without showing it, `side` in a split beside.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkOptions {
    pub keep: bool,
    pub background: bool,
    pub side: bool,
}

impl LinkOptions {
    /// `linkOptions`: ⌘- or Ctrl-click opens a kept tab in the background
    /// (⇧ as well brings it to the front); ⇧-click opens beside.
    pub fn from_modifiers(modifiers: Modifiers) -> Self {
        let separate = modifiers.platform || modifiers.control;
        LinkOptions { keep: separate, background: separate && !modifiers.shift, side: modifiers.shift && !separate }
    }
}

/// Frame timing for the off-screen perf check (the workspace's `check`).
pub mod perf {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    pub static ENABLED: AtomicBool = AtomicBool::new(false);
    /// Frames are drawn by the check's driver, not requested by motion.
    pub static DRIVEN: AtomicBool = AtomicBool::new(false);
    /// Presses on the titlebar's empty space: window moves and zooms asked
    /// of AppKit (a hidden window can't show either happening).
    pub static WINDOW_MOVES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    pub static ZOOMS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    /// Each workspace render: when it started and how long it took.
    pub static RENDERS: Mutex<Vec<(Instant, Duration)>> = Mutex::new(Vec::new());

    pub fn record_render(started: Instant) {
        if ENABLED.load(Ordering::Relaxed) {
            RENDERS.lock().unwrap().push((started, started.elapsed()));
        }
    }
}

/// Whether a window's workspace is editing its layout (for the floating
/// Pomodoro timer, which stands down meanwhile).
#[derive(Default)]
pub struct LayoutEditing(pub bool);

impl Global for LayoutEditing {}

// ⌘L: the active pane's selection, or the document, into the chat (the
// workspace's `chat_context`). Any pane's menu dispatches it.
actions!(chat, [AddToChat, ToggleTutorMode]);

/// Tutor mode (docs/learn.md → Tutor mode): Add to chat, from anywhere,
/// goes to the lesson's tutor instead of the Chat applet. Set by the
/// workspace from the vault's Learn state; menus and buttons read it for
/// their label.
#[derive(Default)]
pub struct TutorMode(pub bool);

impl Global for TutorMode {}

/// Whether tutor mode is on.
pub fn tutor_mode(cx: &App) -> bool {
    cx.try_global::<TutorMode>().is_some_and(|mode| mode.0)
}

/// Where Add to chat goes, for its labels: "tutor" in tutor mode, else "chat".
pub fn chat_target(cx: &App) -> &'static str {
    if tutor_mode(cx) { "tutor" } else { "chat" }
}

/// The name Add to chat's buttons and menu rows show: "Add to tutor" in tutor mode.
pub fn add_to_chat_label(cx: &App) -> &'static str {
    if tutor_mode(cx) { "Add to tutor" } else { "Add to chat" }
}

// Keeps the active tab (a preview becomes a kept tab); panes that take the
// key first, such as a chat composer, capture it.
actions!(pane_workspace, [KeepOpen]);

// Zen mode: the workspace hides everything but the active pane.
actions!(pane_workspace, [ToggleZenMode]);

/// What applets ask of the workspace hosting them. Calls update the
/// workspace, so none may be made from inside one of its own updates.
pub trait WorkspaceHost {
    /// The workspace's entity, for identity and for the app crate's downcast.
    fn entity(&self) -> AnyWeakEntity;
    /// The open vault's folder.
    fn vault(&self, cx: &App) -> PathBuf;
    /// The active pane's id.
    fn active_pane(&self, cx: &App) -> Option<String>;
    /// Gives the active pane focus.
    fn focus_active_pane(&self, window: &mut Window, cx: &mut App);
    /// `openNote`: opens a file (note, PDF, book, code…) from the pane
    /// `from`, at a byte `offset`; returns the pane shown.
    fn open_note(
        &self,
        path: &Path,
        from: Option<&str>,
        options: LinkOptions,
        offset: Option<usize>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<String>;
    /// Shows a code pane at a line and UTF-16 character.
    fn reveal_code(&self, pane: &str, line: usize, character: usize, window: &mut Window, cx: &mut App);
    /// Whether a visible pane shows the chat thread `chat`.
    fn shows_chat(&self, chat: &str, cx: &App) -> bool;
}

/// A registered workspace.
#[derive(Clone)]
pub struct Host(Rc<dyn WorkspaceHost>);

impl Host {
    pub fn new(host: impl WorkspaceHost + 'static) -> Self {
        Host(Rc::new(host))
    }

    pub fn is_alive(&self) -> bool {
        self.0.entity().upgrade().is_some()
    }

    /// The same workspace.
    pub fn same(&self, other: &Host) -> bool {
        self.0.entity().entity_id() == other.0.entity().entity_id()
    }
}

impl std::ops::Deref for Host {
    type Target = dyn WorkspaceHost;
    fn deref(&self) -> &Self::Target {
        &*self.0
    }
}

thread_local! {
    static HOSTS: RefCell<Vec<(Host, AnyWindowHandle)>> = const { RefCell::new(Vec::new()) };
    static CURRENT: RefCell<Option<Host>> = const { RefCell::new(None) };
}

/// A workspace in `window` (once per window and workspace).
pub fn register(host: Host, window: AnyWindowHandle) {
    HOSTS.with_borrow_mut(|hosts| {
        hosts.retain(|(h, _)| h.is_alive());
        if !hosts.iter().any(|(h, w)| h.same(&host) && *w == window) {
            hosts.push((host, window));
        }
    });
}

/// The live workspaces and their windows.
pub fn hosts() -> Vec<(Host, AnyWindowHandle)> {
    HOSTS.with_borrow(|hosts| hosts.iter().filter(|(h, _)| h.is_alive()).cloned().collect())
}

/// The workspace (and its window) showing `chat`, else the active window's,
/// else the first: where the app tools read tabs and open things.
pub fn for_chat(chat: Option<&str>, cx: &App) -> Option<(Host, AnyWindowHandle)> {
    let live = hosts();
    chat.and_then(|chat| live.iter().find(|(h, _)| h.shows_chat(chat, cx)).cloned())
        .or_else(|| cx.active_window().and_then(|active| live.iter().find(|(_, w)| *w == active).cloned()))
        .or_else(|| live.first().cloned())
}

/// Remembers the workspace that rendered last (each workspace render).
pub fn set_current(host: impl FnOnce() -> Host, entity: EntityId) {
    CURRENT.with_borrow_mut(|current| {
        if current.as_ref().is_none_or(|c| c.0.entity().entity_id() != entity) {
            *current = Some(host());
        }
    });
}

/// The workspace that rendered last.
pub fn current() -> Option<Host> {
    CURRENT.with_borrow(|current| current.clone().filter(Host::is_alive))
}

/// Sets the app's menus (`crate::app_menus` in the app crate), again after
/// the keymap changes: AppKit takes each item's shortcut as it is then.
#[derive(Default)]
struct MenuInstaller(Option<fn(&mut App)>);

impl Global for MenuInstaller {}

pub fn set_menu_installer(install: fn(&mut App), cx: &mut App) {
    cx.set_global(MenuInstaller(Some(install)));
}

pub fn install_menus(cx: &mut App) {
    if let Some(install) = cx.try_global::<MenuInstaller>().and_then(|m| m.0) {
        install(cx);
    }
}

/// The strip under a web tab's toolbar, or over a terminal, saying which
/// chat may act in it (the app's `app_tools::agent_control`).
type AgentStrip = fn(EntityId, Option<String>, bool, &mut App) -> Option<AnyElement>;

#[derive(Default)]
struct AgentStrips(Option<AgentStrip>);

impl Global for AgentStrips {}

pub fn set_agent_strip(strip: AgentStrip, cx: &mut App) {
    cx.set_global(AgentStrips(Some(strip)));
}

/// The agent strip for the pane `pane` (a browser tab or a terminal); `because`
/// is why a chat opened it.
pub fn agent_strip(pane: EntityId, because: Option<String>, terminal: bool, cx: &mut App) -> Option<AnyElement> {
    let strip = cx.try_global::<AgentStrips>().and_then(|s| s.0)?;
    strip(pane, because, terminal, cx)
}

#[derive(Default)]
struct ModalChecks(Vec<fn(&mut Window, &mut App) -> bool>);

impl Global for ModalChecks {}

/// Adds a check that a modal surface of the caller's (Settings) is open.
pub fn add_modal_check(check: fn(&mut Window, &mut App) -> bool, cx: &mut App) {
    cx.default_global::<ModalChecks>().0.push(check);
}

/// Whether a dialog (the launcher, the palette, the address bar…) or
/// another modal surface (Settings) is open: overlays take all input, so
/// focus follows mouse and refocusing leave focus where it is.
pub fn modal_open(window: &mut Window, cx: &mut App) -> bool {
    if ::ui::has_dialog(window, cx) {
        return true;
    }
    let checks = cx.try_global::<ModalChecks>().map(|c| c.0.clone()).unwrap_or_default();
    checks.into_iter().any(|check| check(window, cx))
}
