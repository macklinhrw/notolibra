//! The new-tab launcher as a popup over the window, as macOS's Launchpad
//! and rofi open (Macklin, October 21, 2026: "lets change it so new tab is
//! not its own window/tab - it becomes a launcher popup directly like how
//! current mac launcher works or regular rofi").
//!
//! - ⌘T, a header's +, Workspace views → New tab and the empty workspace's
//!   New tab open it (`PaneWorkspace::open_new_tab`), unless New tabs open
//!   is set to the address bar. No tab is added until an applet is chosen.
//! - It is the launcher view (`crate::launcher`, `popup_view`: macOS's
//!   Applications panel with rofi's keys) in a dialog: centred, at most
//!   780 × 600 points, with its search field focused. Choosing an applet closes it and opens the applet as a new
//!   tab in the group it was opened from (`launch_into`).
//! - Escape clears what's typed, then closes it; so does a click outside.
//! - A group a file operation empties, and a new workspace, still show a
//!   launcher tab (`open_launcher_tab`): something has to fill the group.

use super::PaneWorkspace;
use crate::launcher::{LauncherEvent, LauncherPane};
use gpui_kit::component::WindowExt as _;
use gpui_kit::*;
use std::cell::RefCell;

const MAX_WIDTH: f32 = 780.;
const MAX_HEIGHT: f32 = 600.;

thread_local! {
    /// The open popup, for checks.
    static CURRENT: RefCell<Option<WeakEntity<LauncherPopup>>> = const { RefCell::new(None) };
}

pub struct LauncherPopup {
    launcher: Entity<LauncherPane>,
    size: Size<Pixels>,
    _subscription: Subscription,
}

/// Opens the popup for a new tab in `group`.
pub fn open(workspace: WeakEntity<PaneWorkspace>, group: Option<String>, window: &mut Window, cx: &mut App) {
    // Never two: one already open takes focus again (Macklin, November 3,
    // 2026, found two stacked in Vim mode).
    if let Some(launcher) = current(cx) {
        launcher.update(cx, |launcher, cx| launcher.focus_search(window, cx));
        return;
    }
    OPENED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let viewport = window.viewport_size();
    let width = (f32::from(viewport.width) - 80.).clamp(320., MAX_WIDTH);
    let height = (f32::from(viewport.height) - 110.).clamp(280., MAX_HEIGHT);
    let top = ((f32::from(viewport.height) - height) / 2.).max(24.);
    let popup = cx.new(|cx| LauncherPopup::new(workspace, group, size(px(width), px(height)), window, cx));
    CURRENT.with(|current| *current.borrow_mut() = Some(popup.downgrade()));
    let view = popup.clone();
    ::ui::open_dialog(window, cx, move |_, _| {
        ::ui::Dialog::new("launcher-popup").unframed(px(crate::launcher::POPUP_CORNER)).width(px(width)).top(px(top)).child(view.clone())
    });
    let launcher = popup.read(cx).launcher.clone();
    launcher.update(cx, |launcher, cx| launcher.focus_search(window, cx));
}

/// How many popups have opened, for checks.
static OPENED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn opened_for_test() -> usize {
    OPENED.load(std::sync::atomic::Ordering::Relaxed)
}

/// The open popup's launcher, for checks.
pub fn current(cx: &App) -> Option<Entity<LauncherPane>> {
    let popup = CURRENT.with(|current| current.borrow().as_ref().and_then(WeakEntity::upgrade))?;
    Some(popup.read(cx).launcher.clone())
}

impl LauncherPopup {
    fn new(
        workspace: WeakEntity<PaneWorkspace>,
        group: Option<String>,
        size: Size<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let launcher = cx.new(|cx| LauncherPane::popup(f32::from(size.width), window, cx));
        let subscription = cx.subscribe_in(&launcher, window, move |_, _, event: &LauncherEvent, window, cx| {
            window.close_dialog(cx);
            if let LauncherEvent::Launch(action) = event {
                let action = *action;
                let group = group.clone();
                let _ = workspace.update(cx, |ws, cx| ws.launch_into(group.as_deref(), action, window, cx));
            }
        });
        LauncherPopup { launcher, size, _subscription: subscription }
    }
}

impl Render for LauncherPopup {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // The launcher draws the panel, corners of `CORNER`
        // (`popup_view`); the dialog casts its shadow. A shadow cast here
        // would be clipped to the panel's rectangle, darkening its corners.
        div().w(self.size.width).h(self.size.height).child(self.launcher.clone())
    }
}
