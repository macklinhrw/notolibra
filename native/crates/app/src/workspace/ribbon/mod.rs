//! The ribbon down the window's left side (`src/ribbon/Ribbon.tsx`,
//! `ribbon.css`, `.workspace-ribbon` in `styles.css`), drawn from the
//! vault's layout (`note_model::ribbon`, `Settings::ribbon_layout`):
//!
//! - **Order:** the layout's visible actions top to bottom; the flexible
//!   space takes what height is left (at least 14px), so the actions after
//!   it sit at the foot. Actions the native app doesn't have yet are left
//!   off (`items`), keeping their place in the layout.
//! - **Buttons:** `.ribbon-item .icon-button`, 34 × 32 with 16px icons in
//!   `--muted`; hovering paints `--tool-hover` behind `--tool-hover-text`
//!   (the theme-contrast entries: ribbon hover uses the tool roles in every
//!   theme).
//! - **Tooltips** (0.2.180): beside the ribbon on the menu surface, after
//!   600 ms of hovering, at once when moving from one icon to another within
//!   400 ms of the last closing; the shortcut in a `Kbd`, a muted second
//!   line; keyboard focus opens them; pressing dismisses them.
//! - **Reordering** (0.2.163, 0.2.164, 0.2.167, the icon-drag anchoring of
//!   September 25): hold a button 300 ms, then drag; one icon follows the
//!   pointer, centred under it, and an empty filled slot moves through the
//!   ribbon while the others glide aside (the pane workspace's springs,
//!   `motion.rs`, where Electron moves them at once). Moving more than 6px
//!   before the hold completes is an ordinary press. Escape, the window
//!   losing focus, a release the window never saw or a release away from
//!   the ribbon cancels; no action fires. The drop is saved through
//!   `note_model::settings::set_ribbon`.
//! - **Configure ribbon…** in the right-click menu of the ribbon (its blank
//!   space too) and, above its targets, of the left pane toggle; ⌘,
//!   (`appearance`) still opens Settings when every action is hidden.
//! - **Keys** while the ribbon has focus (a press focuses it, as Chromium
//!   focuses a clicked button): ↑ ↓ Tab ⇧Tab move between buttons, ⌥↑ ⌥↓
//!   move the focused one past its visible neighbour, Return and Space press
//!   it, ⇧F10 opens the ribbon's menu, Escape gives focus back to the panes.
//!
//! The ribbon is its own view: hovering, holding and dragging redraw it,
//! not the panes. The Pomodoro minutes, the bell's count and the session's
//! ring round the bell are smaller views of their own (`badges`), which
//! redraw once a minute (or when what they show changes), not every second.
//!
//! The bell opens the control centre (`control`, November 10, 2026):
//! toggles, the master volume, the Pomodoro session, what's next today,
//! what's playing and the notifications in stacks, in one panel beside it.

mod audio;
mod badges;
mod bell;
pub mod builder;
pub mod control;
mod items;
pub mod minimized;
pub mod switcher;

#[cfg(target_os = "macos")]
pub mod check;

use super::motion::{Clock, OMEGA, Spring, reduce_motion};
use super::toggles::Slot;
use super::{PaneWorkspace, menus};
use crate::icons;
use ::ui::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::ribbon::{self as model, RibbonEntry, SPACE};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// `.app-shell`'s first column.
pub const WIDTH: f32 = 44.;
/// `.workspace-ribbon { padding: 48px 5px 8px 4px; gap: 6px }`.
const TOP: f32 = 48.;
const BOTTOM: f32 = 8.;
const GAP: f32 = 6.;
/// `.ribbon-item`: 34 × 32, centred in the 35px between the paddings.
const ITEM_W: f32 = icons::boxes::RIBBON[0];
const ITEM_H: f32 = icons::boxes::RIBBON[1];
const LEFT: f32 = 4.5;
/// `.ribbon-spacer { flex: 1; min-height: 14px }`.
const SPACE_MIN: f32 = 14.;
/// The hold that picks a button up, and how far the pointer may wander first.
const HOLD: Duration = Duration::from_millis(300);
const SLOP: f32 = 6.;
/// Base UI's tooltip delay and the provider's hand-off window.
const TIP_DELAY: Duration = Duration::from_millis(600);
const TIP_HANDOFF: Duration = Duration::from_millis(400);
/// The workspace switcher's hover delays (`openOnHover delay={150} closeDelay={250}`).
const SWITCHER_OPEN: Duration = Duration::from_millis(150);
const SWITCHER_CLOSE: Duration = Duration::from_millis(250);

/// The layout's actions this ribbon draws, in order.
pub fn shown_ids(layout: &[RibbonEntry]) -> Vec<String> {
    layout.iter().filter(|entry| entry.visible && items::shown(&entry.id)).map(|entry| entry.id.clone()).collect()
}

/// Where each shown action sits (`id`, top, height, in the ribbon's own
/// coordinates before scrolling), and the content's height, at `height`.
pub fn place(ids: &[String], height: f32) -> (Vec<(String, f32, f32)>, f32) {
    let buttons = ids.iter().filter(|id| *id != SPACE).count();
    let fixed = TOP + BOTTOM + buttons as f32 * ITEM_H + GAP * ids.len().saturating_sub(1) as f32;
    let space = (height - fixed).max(SPACE_MIN);
    let mut y = TOP;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let h = if id == SPACE { space } else { ITEM_H };
        out.push((id.clone(), y, h));
        y += h + GAP;
    }
    let content = if ids.is_empty() { TOP + BOTTOM } else { y - GAP + BOTTOM };
    (out, content)
}

/// Where a dragged action goes, as `onPointerMove` finds it: while the
/// pointer stays inside the empty slot nothing changes (neighbours that
/// just moved mustn't swap back under a still pointer); otherwise before the
/// first other row whose middle is below the pointer, else at the end.
pub fn drop_before(rows: &[(String, f32, f32)], dragged: &str, y: f32, current: Option<&str>, was_valid: bool) -> Option<String> {
    let slot = rows.iter().find(|(id, _, _)| id == dragged);
    if was_valid
        && let Some((_, top, h)) = slot
        && y >= *top
        && y <= top + h
    {
        return current.map(str::to_owned);
    }
    rows.iter().filter(|(id, _, _)| id != dragged).find(|(_, top, h)| y < top + h / 2.).map(|(id, _, _)| id.clone())
}

/// A press that becomes a pickup after [`HOLD`].
struct Press {
    id: String,
    start: Point<Pixels>,
    at: Point<Pixels>,
    _timer: Task<()>,
}

/// An action being moved.
struct Drag {
    id: String,
    pointer: Point<Pixels>,
    /// What it goes before (`None`: the end; its own id: where it was).
    before: Option<String>,
    valid: bool,
}

/// An open menu or panel, drawn above everything at `at` (window coordinates).
/// A menu holds its dismissal's subscription.
#[allow(dead_code)]
enum Popup {
    Menu(Entity<PopupMenu>, Point<Pixels>, Subscription),
    /// The bell's control centre (`control`).
    Bell(Entity<control::ControlCentre>, Bounds<Pixels>),
    /// The Audio button's panel: what is playing.
    Audio(Entity<audio::AudioPanel>, Bounds<Pixels>),
    /// The Minimized tabs button's panel.
    Minimized(Entity<minimized::MinimizedPanel>, Bounds<Pixels>),
    /// The workspace switcher beside its button; `sticky` once clicked open
    /// (it no longer closes when the pointer leaves).
    Switcher(Entity<switcher::SwitcherPanel>, Bounds<Pixels>, bool),
}

pub struct Ribbon {
    workspace: WeakEntity<PaneWorkspace>,
    focus: FocusHandle,
    /// The ribbon's bounds in the window at the last paint.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    press: Option<Press>,
    drag: Option<Drag>,
    /// A pickup ended: the click that may follow does nothing.
    suppress_click: bool,
    /// Each shown action's top, gliding to where the layout puts it.
    springs: HashMap<String, Spring>,
    clock: Clock,
    /// The height the springs were placed at (a resize places them at once).
    height: f32,
    scroll: f32,
    hovered: Option<String>,
    tip: Option<String>,
    tip_closed: Option<Instant>,
    tip_timer: Option<Task<()>>,
    /// Pressed while hovered: no tooltip until the pointer leaves it.
    tip_blocked: Option<String>,
    /// The button with keyboard focus, and whether keys put it there.
    focused: Option<String>,
    keyboard: bool,
    popup: Option<Popup>,
    /// Which menu is open (`ribbon`, `toggle`, `workspace`), for checks.
    menu_kind: &'static str,
    error: Option<SharedString>,
    pomodoro: Entity<badges::PomodoroBadge>,
    bell: Entity<badges::BellBadge>,
    /// The running session as a ring round the bell.
    ring: Entity<badges::PomodoroBadge>,
    audio: Entity<badges::AudioBadge>,
    /// Frames drawn, for verification runs.
    pub renders: usize,
    /// Losing the window's focus cancels a drag (observed from the first frame).
    activation: Option<Subscription>,
    /// The pointer over the workspace switcher's button and over its list,
    /// and the pending open or close.
    switcher_hover: (bool, bool),
    switcher_timer: Option<Task<()>>,
    switcher_open_pending: bool,
    /// The window it's drawn in, for opening the switcher from a timer.
    window: Option<AnyWindowHandle>,
    _subscriptions: Vec<Subscription>,
}

impl Ribbon {
    pub fn new(workspace: WeakEntity<PaneWorkspace>, cx: &mut Context<Self>) -> Self {
        let me = cx.entity().downgrade();
        // Escape cancels a hold or a drag before anything focused sees it.
        let escape = cx.intercept_keystrokes(move |event, window, cx| {
            if event.keystroke.key == "escape" {
                let _ = me.update(cx, |this, cx| {
                    if this.press.is_some() || this.drag.is_some() {
                        this.cancel(cx);
                        cx.stop_propagation();
                    } else if matches!(this.popup, Some(Popup::Bell(..) | Popup::Audio(..) | Popup::Minimized(..))) {
                        this.close_popup(window, cx);
                        cx.stop_propagation();
                    } else if let Some(Popup::Switcher(panel, ..)) = &this.popup {
                        // The workspace list: Escape cancels its form, else closes it.
                        let panel = panel.clone();
                        if panel.read(cx).editing.is_some() {
                            panel.update(cx, |panel, cx| panel.edit(None, window, cx));
                        } else {
                            this.close_popup(window, cx);
                        }
                        cx.stop_propagation();
                    }
                });
            }
        });
        // The control centre's letters in Vim mode (`control::control_key`).
        let ribbon = cx.entity().downgrade();
        let letters = cx.intercept_keystrokes(move |event, window, cx| {
            if let Some(ribbon) = ribbon.upgrade()
                && control::control_key(&ribbon, &event.keystroke, window, cx)
            {
                cx.stop_propagation();
            }
        });
        let appearance = cx.observe_global::<crate::appearance::Appearance>(|_: &mut Ribbon, cx| cx.notify());
        let tutor_mode = cx.observe_global::<crate::host::TutorMode>(|_: &mut Ribbon, cx| cx.notify());
        let mut subscriptions = vec![escape, letters, appearance, tutor_mode];
        if let Some(ws) = workspace.upgrade() {
            subscriptions.push(cx.observe(&ws, |_, _, cx| cx.notify()));
        }
        Ribbon {
            workspace,
            focus: cx.focus_handle(),
            bounds: Rc::default(),
            press: None,
            drag: None,
            suppress_click: false,
            springs: HashMap::new(),
            clock: Clock::default(),
            height: 0.,
            scroll: 0.,
            hovered: None,
            tip: None,
            tip_closed: None,
            tip_timer: None,
            tip_blocked: None,
            focused: None,
            keyboard: false,
            popup: None,
            menu_kind: "",
            error: None,
            pomodoro: cx.new(badges::PomodoroBadge::new),
            bell: cx.new(badges::BellBadge::new),
            ring: cx.new(badges::PomodoroBadge::ring),
            audio: cx.new(badges::AudioBadge::new),
            renders: 0,
            activation: None,
            switcher_hover: (false, false),
            switcher_timer: None,
            switcher_open_pending: false,
            window: None,
            _subscriptions: subscriptions,
        }
    }

    /// The vault's layout, completed.
    pub fn layout(cx: &App) -> Vec<RibbonEntry> {
        crate::appearance::settings(cx).ribbon_layout()
    }

    /// The layout as drawn: with a drag's move previewed.
    fn displayed(&self, cx: &App) -> Vec<RibbonEntry> {
        let layout = Self::layout(cx);
        match &self.drag {
            Some(drag) if drag.valid => model::move_item(&layout, &drag.id, drag.before.as_deref()),
            _ => layout,
        }
    }

    fn rows(&self, cx: &App) -> Vec<(String, f32, f32)> {
        place(&shown_ids(&self.displayed(cx)), self.height.max(f32::from(self.bounds.get().size.height))).0
    }

    // Saving.

    /// Saves a new layout (`commit`); a refused save keeps the old one and
    /// says so ("Couldn’t save ribbon order. Try again.").
    fn commit(&mut self, next: Vec<RibbonEntry>, cx: &mut Context<Self>) {
        if next == Self::layout(cx) {
            return;
        }
        match crate::appearance::save_with(|old| note_model::settings::set_ribbon(old, &next), cx) {
            Ok(()) => self.error = None,
            Err(error) => {
                log::warn!("ribbon: cannot save the layout: {error}");
                self.error = Some("Couldn’t save ribbon order. Try again.".into());
            }
        }
        cx.notify();
    }

    // Holding and dragging.

    fn pressed(&mut self, id: &str, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tip(Some(id));
        // The bell's own press toggles its panel when it clicks (`activate`),
        // and the workspace switcher's button its list.
        if self.popup.is_some()
            && !(id == "notifications" && matches!(self.popup, Some(Popup::Bell(..))))
            && !(id == "audio" && matches!(self.popup, Some(Popup::Audio(..))))
            && !(id == "minimized" && matches!(self.popup, Some(Popup::Minimized(..))))
            && !(id == "workspaces" && matches!(self.popup, Some(Popup::Switcher(..))))
        {
            // The press closes the open menu; on that menu's own button it
            // leaves it closed (`ui::press`; the menu's dismissal goes with
            // its subscription here).
            if matches!(self.popup, Some(Popup::Menu(..))) {
                ::ui::press::closed_by_press(menu_key(self.menu_kind), event.position);
            }
            self.close_popup(window, cx);
        }
        // A press focuses the button, as Chromium focuses a clicked one.
        self.focused = Some(id.to_owned());
        self.keyboard = false;
        window.focus(&self.focus, cx);
        if event.modifiers.control
            || event.modifiers.platform
            || event.modifiers.alt
            || event.modifiers.shift
            || id == SPACE
            || self.editing_layout(cx)
        {
            cx.notify();
            return;
        }
        let owned = id.to_owned();
        let timer = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOLD).await;
            let _ = this.update(cx, |this, cx| this.pick_up(&owned, cx));
        });
        self.press = Some(Press { id: id.to_owned(), start: event.position, at: event.position, _timer: timer });
        cx.notify();
    }

    fn pick_up(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(press) = self.press.take_if(|press| press.id == id) else { return };
        log::info!("ribbon: picked up {id}");
        self.suppress_click = true;
        self.close_tip(Some(id));
        self.drag = Some(Drag { id: id.to_owned(), pointer: press.at, before: Some(id.to_owned()), valid: true });
        cx.notify();
    }

    fn pointer_moved(&mut self, position: Point<Pixels>, left_held: bool, cx: &mut Context<Self>) {
        if let Some(press) = &mut self.press {
            let moved = f32::from(position.x - press.start.x).hypot(f32::from(position.y - press.start.y));
            if moved > SLOP || !left_held {
                self.press = None;
            } else {
                press.at = position;
            }
            return;
        }
        if self.drag.is_none() {
            return;
        }
        // A release the window never saw.
        if !left_held {
            self.cancel(cx);
            return;
        }
        self.drag_to(position, cx);
    }

    fn drag_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let rect = self.bounds.get();
        let (x, y) = (f32::from(position.x), f32::from(position.y));
        let (left, right, top, bottom) = (f32::from(rect.left()), f32::from(rect.right()), f32::from(rect.top()), f32::from(rect.bottom()));
        let valid = x >= left - 24. && x <= right + 24. && y >= top + 40. && y <= bottom;
        let Some(drag) = &mut self.drag else { return };
        drag.pointer = position;
        let was_valid = drag.valid;
        drag.valid = valid;
        if valid {
            // Near an edge, an overflowing ribbon scrolls.
            let max = self.max_scroll(cx);
            if y < top + 64. {
                self.scroll = (self.scroll - 8.).clamp(0., max);
            } else if y > bottom - 24. {
                self.scroll = (self.scroll + 8.).clamp(0., max);
            }
            let rows = self.rows(cx);
            let Some(drag) = &mut self.drag else { return };
            let local = y - top + self.scroll;
            drag.before = drop_before(&rows, &drag.id, local, drag.before.as_deref(), was_valid);
        }
        cx.notify();
    }

    fn released(&mut self, cx: &mut Context<Self>) {
        self.press = None;
        let Some(drag) = self.drag.take() else { return };
        if drag.valid {
            let layout = Self::layout(cx);
            let next = model::move_item(&layout, &drag.id, drag.before.as_deref());
            log::info!("ribbon: dropped {} before {:?}", drag.id, drag.before);
            self.commit(next, cx);
        } else {
            log::info!("ribbon: drag of {} cancelled (released outside)", drag.id);
        }
        cx.notify();
    }

    /// Escape, blur, a lost release, a right-click: nothing moves.
    fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            log::info!("ribbon: drag cancelled");
            self.suppress_click = true;
        }
        self.press = None;
        cx.notify();
    }

    fn max_scroll(&self, cx: &App) -> f32 {
        let height = f32::from(self.bounds.get().size.height);
        let (_, content) = place(&shown_ids(&self.displayed(cx)), height);
        (content - height).max(0.)
    }

    // Tooltips.

    fn hover(&mut self, id: &str, hovered: bool, cx: &mut Context<Self>) {
        // The workspace switcher opens on hover instead of a tooltip.
        if id == "workspaces" {
            if hovered {
                self.hovered = Some(id.to_owned());
            } else if self.hovered.as_deref() == Some(id) {
                self.hovered = None;
            }
            if self.press.is_none() && self.drag.is_none() {
                self.switcher_hovered_at(hovered, true, cx);
            }
            cx.notify();
            return;
        }
        if !hovered {
            if self.hovered.as_deref() == Some(id) {
                self.hovered = None;
            }
            if self.tip_blocked.as_deref() == Some(id) {
                self.tip_blocked = None;
            }
            if self.tip.as_deref() == Some(id) && !(self.keyboard && self.focused.as_deref() == Some(id)) {
                self.close_tip(None);
            }
            self.tip_timer = None;
            cx.notify_visual();
            return;
        }
        self.hovered = Some(id.to_owned());
        if self.press.is_some() || self.drag.is_some() || self.tip_blocked.as_deref() == Some(id) {
            cx.notify();
            return;
        }
        let handoff = self.tip.is_some() || self.tip_closed.is_some_and(|at| at.elapsed() < TIP_HANDOFF);
        if handoff {
            self.tip = Some(id.to_owned());
            self.tip_timer = None;
        } else {
            let owned = id.to_owned();
            self.tip_timer = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(TIP_DELAY).await;
                let _ = this.update(cx, |this, cx| {
                    if this.hovered.as_deref() == Some(owned.as_str()) && this.press.is_none() && this.drag.is_none() {
                        this.tip = Some(owned);
                        cx.notify_visual();
                    }
                });
            }));
        }
        cx.notify_visual();
    }

    /// The button whose menu or panel is open: it shows no tooltip meanwhile.
    fn popup_button(&self) -> Option<&'static str> {
        match self.popup.as_ref()? {
            Popup::Menu(..) => Some(if self.menu_kind == "toggle" { "left-pane" } else { self.menu_kind }),
            Popup::Bell(..) => Some("notifications"),
            Popup::Audio(..) => Some("audio"),
            Popup::Minimized(..) => Some("minimized"),
            Popup::Switcher(..) => Some("workspaces"),
        }
    }

    /// Closes the tooltip; `blocked` keeps it closed until the pointer leaves.
    fn close_tip(&mut self, blocked: Option<&str>) {
        if self.tip.take().is_some() {
            self.tip_closed = Some(Instant::now());
        }
        self.tip_timer = None;
        if let Some(id) = blocked {
            self.tip_blocked = Some(id.to_owned());
        }
    }

    /// The tooltip's lines for `id`: title, shortcut, muted line.
    fn tip_text(&self, id: &str, cx: &App) -> (String, Option<&'static str>, Option<String>) {
        let Some(item) = items::get(id) else { return (items::label(id).to_owned(), None, None) };
        match id {
            "left-pane" => {
                let (label, has_target) = self.toggle_label(cx);
                (label, None, Some(if has_target { "Right-click to choose pane or column" } else { "Right-click to change" }.to_owned()))
            }
            "workspace" => {
                let vault = crate::appearance::vault(cx).and_then(|v| v.file_name()).map(|n| n.to_string_lossy().into_owned());
                (item.title.to_owned(), None, vault)
            }
            "pomodoro" => (item.title.to_owned(), None, Some(badges::pomodoro_hint(cx))),
            "tutor-mode" => {
                let on = crate::host::tutor_mode(cx);
                (
                    format!("Tutor mode: {}", if on { "on" } else { "off" }),
                    item.shortcut,
                    Some(
                        if on { "Add to chat goes to the lesson’s tutor" } else { "Send Add to chat to the lesson’s tutor instead" }
                            .to_owned(),
                    ),
                )
            }
            "layout" if self.editing_layout(cx) => ("Finish editing layout".to_owned(), None, None),
            "notifications" => {
                let unread = self.bell.read(cx).unread;
                (
                    "Control centre".to_owned(),
                    item.shortcut,
                    Some(if unread > 0 { format!("{unread} new") } else { "Toggles, timers, today and notifications".to_owned() }),
                )
            }
            "audio" => {
                let playing = self.audio.read(cx).playing;
                (
                    item.title.to_owned(),
                    None,
                    Some(match playing {
                        0 => item.hint.unwrap_or_default().to_owned(),
                        1 => "1 playing".to_owned(),
                        n => format!("{n} playing"),
                    }),
                )
            }
            _ => (item.title.to_owned(), item.shortcut, item.hint.map(str::to_owned)),
        }
    }

    /// The left pane toggle's title (`PaneToggle`'s label), and whether it has a target.
    fn toggle_label(&self, cx: &App) -> (String, bool) {
        let Some(ws) = self.workspace.upgrade() else { return ("Choose pane or column".into(), false) };
        let ws = ws.read(cx);
        match ws.toggle_target(Slot::Left) {
            Some(target) => {
                let shown = ws.target_visible(&target);
                let names: Vec<String> = target.groups().iter().map(|g| ws.group_title(g)).collect();
                let column = matches!(target, pane_layout::toggle::ToggleTarget::Column(_));
                (format!("{} {}{}", if shown { "Hide" } else { "Show" }, if column { "column: " } else { "" }, names.join(" + ")), true)
            }
            None => ("Choose pane or column".into(), false),
        }
    }

    // Actions.

    /// Whether an action can be pressed now (Electron's `disabled`): while
    /// the layout is edited, only Edit layout itself.
    fn enabled(&self, id: &str, cx: &App) -> bool {
        if self.editing_layout(cx) {
            return id == "layout";
        }
        match id {
            "new-note" | "note-options" | "layout" => !crate::launcher::busy(cx),
            "daily-note" => !crate::launcher::busy(cx) && crate::launcher::creation_settings(cx).periodic_notes.daily().enabled,
            _ => true,
        }
    }

    /// Whether the workspace is in Edit layout.
    fn editing_layout(&self, cx: &App) -> bool {
        self.workspace.upgrade().is_some_and(|ws| ws.read(cx).editing_layout())
    }

    /// Presses an action: what its Electron button does, in the native app.
    pub fn activate(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !items::shown(id) || !self.enabled(id, cx) {
            return;
        }
        log::info!("ribbon: {id}");
        self.close_tip(None);
        let button = self.button_bounds(id, cx);
        match id {
            "settings" => crate::settings_dialog::open(cx),
            // The applets, whatever New tabs open is set to.
            "launcher" => super::launcher_popup::open(self.workspace.clone(), None, window, cx),
            "workspace" => {
                let Some(button) = button else { return };
                let builder = menus::workspace_views(self.workspace.clone());
                self.menu_kind = "workspace";
                self.open_menu(point(button.right() + px(6.), button.top()), window, cx, move |menu, window, cx| builder(menu, window, cx));
            }
            // Hidden from the ribbon (the default since the control centre),
            // these open beside the bell.
            "minimized" => {
                if matches!(self.popup, Some(Popup::Minimized(..))) {
                    self.close_popup(window, cx);
                    return;
                }
                self.open_minimized(button, window, cx);
            }
            "workspaces" => {
                let Some(button) = button else { return };
                match &mut self.popup {
                    // Opened by hovering: the click keeps it open and gives it focus.
                    Some(Popup::Switcher(panel, _, sticky)) if !*sticky => {
                        *sticky = true;
                        let panel = panel.clone();
                        panel.update(cx, |panel, cx| panel.take_focus(window, cx));
                    }
                    Some(Popup::Switcher(..)) => self.close_switcher(window, cx),
                    _ => {
                        self.open_switcher(button, true, window, cx);
                    }
                }
            }
            "notifications" => self.toggle_control_centre(window, cx),
            "audio" => {
                if matches!(self.popup, Some(Popup::Audio(..))) {
                    self.close_popup(window, cx);
                    return;
                }
                self.open_audio(button, window, cx);
            }
            "layout" => {
                let _ = self.workspace.update(cx, |ws, cx| ws.toggle_layout_editor(window, cx));
            }
            "tutor-mode" => {
                let _ = self.workspace.update(cx, |ws, cx| ws.set_tutor_mode(!crate::host::tutor_mode(cx), cx));
            }
            "left-pane" => {
                let has_target = self.workspace.upgrade().is_some_and(|ws| ws.read(cx).toggle_target(Slot::Left).is_some());
                if has_target {
                    let _ = self.workspace.update(cx, |ws, cx| ws.toggle_pane(Slot::Left, window, cx));
                } else if let Some(button) = button {
                    self.open_toggle_menu(point(button.right() + px(6.), button.bottom() + px(4.)), window, cx);
                }
            }
            _ => {
                let id = id.to_owned();
                let _ = self.workspace.update(cx, |ws, cx| run_action(ws, &id, window, cx));
            }
        }
        cx.notify();
    }

    /// Opens the Minimized tabs list beside `button`, or (from the control
    /// centre) beside the bell.
    pub(super) fn open_minimized(&mut self, button: Option<Bounds<Pixels>>, window: &mut Window, cx: &mut Context<Self>) {
        let button = button.unwrap_or_else(|| self.anchor(cx));
        self.close_popup(window, cx);
        let me = cx.entity().downgrade();
        let workspace = self.workspace.clone();
        let panel = cx.new(|cx| minimized::MinimizedPanel::new(workspace, me, cx));
        window.focus(&panel.focus_handle(cx), cx);
        self.popup = Some(Popup::Minimized(panel, button));
        cx.notify();
    }

    /// Opens the Audio panel beside `button`, or (from the control centre)
    /// beside the bell.
    pub(super) fn open_audio(&mut self, button: Option<Bounds<Pixels>>, window: &mut Window, cx: &mut Context<Self>) {
        let button = button.unwrap_or_else(|| self.anchor(cx));
        self.close_popup(window, cx);
        let me = cx.entity().downgrade();
        let workspace = self.workspace.clone();
        let panel = cx.new(|cx| audio::AudioPanel::new(workspace, me, cx));
        window.focus(&panel.focus_handle(cx), cx);
        self.popup = Some(Popup::Audio(panel, button));
        cx.notify();
    }

    /// A shown action's button in window coordinates, at the last paint.
    pub fn button_bounds(&self, id: &str, cx: &App) -> Option<Bounds<Pixels>> {
        let origin = self.bounds.get().origin;
        let (_, top, h) = self.rows(cx).into_iter().find(|(row, _, _)| row == id)?;
        let y = self.springs.get(id).map_or(top, |s| s.target) - self.scroll;
        let width = if id == SPACE { WIDTH - 9. } else { ITEM_W };
        Some(Bounds::new(point(origin.x + px(LEFT), origin.y + px(y)), size(px(width), px(h))))
    }

    // Menus.

    fn open_menu(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
        build: impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) {
        self.close_popup(window, cx);
        let menu = PopupMenu::build(window, cx, build);
        window.focus(&menu.focus_handle(cx), cx);
        let subscription = cx.subscribe_in(&menu, window, |this, menu, _: &DismissEvent, window, cx| {
            // A press outside closed it: its button, if that's where the
            // press landed, leaves it closed (`ui::press`).
            if let Some(at) = menu.read(cx).closed_by_press() {
                ::ui::press::closed_by_press(menu_key(this.menu_kind), at);
            }
            this.popup = None;
            // Focus goes back to the ribbon, unless the menu's choice took it.
            if window.focused(cx).is_none() {
                window.focus(&this.focus, cx);
            }
            cx.notify();
        });
        self.popup = Some(Popup::Menu(menu, at, subscription));
        cx.notify();
    }

    /// The ribbon's own menu: Configure ribbon….
    pub fn open_ribbon_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        log::info!("ribbon: menu");
        self.menu_kind = "ribbon";
        self.open_menu(at, window, cx, |menu, _, _| {
            menu.min_w(px(200.))
                .item(PopupMenuItem::new("Configure ribbon…").icon(::ui::menu::icon("settings-2")).on_click(|_, _, cx| configure(cx)))
        });
    }

    /// The left pane toggle's menu: Configure ribbon…, then its targets.
    pub fn open_toggle_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        log::info!("ribbon: toggle menu");
        let workspace = self.workspace.clone();
        self.menu_kind = "toggle";
        self.open_menu(at, window, cx, move |menu, window, cx| {
            let menu = menu
                .item(PopupMenuItem::new("Configure ribbon…").icon(::ui::menu::icon("settings-2")).on_click(|_, _, cx| configure(cx)))
                .separator();
            menus::toggle_targets(workspace, Slot::Left, menu, window, cx)
        });
    }

    fn close_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.take().is_some() && window.focused(cx).is_none() {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    // The workspace switcher (`switcher`).

    /// Opens the workspace list beside its button; `focus` (a click) gives
    /// it the keyboard, hovering doesn't take it from elsewhere.
    pub fn open_switcher(&mut self, button: Bounds<Pixels>, focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popup(window, cx);
        self.close_tip(None);
        let me = cx.entity().downgrade();
        let workspace = self.workspace.clone();
        let panel = cx.new(|cx| switcher::SwitcherPanel::new(workspace, me, window, cx));
        if focus {
            panel.update(cx, |panel, cx| panel.take_focus(window, cx));
        }
        log::info!("ribbon: workspace switcher");
        self.popup = Some(Popup::Switcher(panel, button, focus));
        cx.notify();
    }

    pub fn close_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.popup, Some(Popup::Switcher(..))) {
            self.switcher_timer = None;
            self.close_popup(window, cx);
        }
    }

    /// The pointer entered or left the switcher's list.
    pub fn switcher_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        self.switcher_hovered_at(hovered, false, cx);
    }

    /// Hovering the button opens the list after 150 ms; leaving both closes
    /// it 250 ms later, unless it was clicked open or its form is open.
    fn switcher_hovered_at(&mut self, hovered: bool, button: bool, cx: &mut Context<Self>) {
        if button {
            self.switcher_hover.0 = hovered;
        } else {
            self.switcher_hover.1 = hovered;
        }
        let over = self.switcher_hover.0 || self.switcher_hover.1;
        let open = matches!(self.popup, Some(Popup::Switcher(..)));
        if over && open {
            self.switcher_timer = None;
            return;
        }
        if over && button && self.popup.is_none() {
            self.switcher_timer = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SWITCHER_OPEN).await;
                let _ = this.update(cx, |this, _| {
                    if this.switcher_hover.0 && this.popup.is_none() && this.press.is_none() && this.drag.is_none() {
                        this.switcher_open_pending = true;
                    }
                });
                // The list's fields need the window.
                let Some(handle) = this.update(cx, |this, _| this.window).ok().flatten() else { return };
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = this.update(cx, |this, cx| {
                        if std::mem::take(&mut this.switcher_open_pending)
                            && this.popup.is_none()
                            && let Some(button) = this.button_bounds("workspaces", cx)
                        {
                            this.open_switcher(button, false, window, cx);
                        }
                    });
                });
            }));
            return;
        }
        if !over && open {
            self.switcher_timer = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SWITCHER_CLOSE).await;
                let _ = this.update(cx, |this, cx| {
                    let (sticky, editing) = match &this.popup {
                        Some(Popup::Switcher(panel, _, sticky)) => (*sticky, panel.read(cx).editing.is_some()),
                        _ => return,
                    };
                    if !(this.switcher_hover.0 || this.switcher_hover.1) && !sticky && !editing {
                        this.popup = None;
                        cx.notify();
                    }
                });
            }));
        } else if !over {
            self.switcher_timer = None;
        }
    }

    /// The open switcher, for checks.
    pub fn switcher_for_test(&self) -> Option<Entity<switcher::SwitcherPanel>> {
        match &self.popup {
            Some(Popup::Switcher(panel, ..)) => Some(panel.clone()),
            _ => None,
        }
    }

    /// The bell's panel closed itself (an item opened, Escape).
    fn bell_closed(&mut self, cx: &mut Context<Self>) {
        if matches!(self.popup, Some(Popup::Bell(..))) {
            self.popup = None;
            cx.notify();
        }
    }

    /// The open Audio panel's master level and rows (key, pane, shown
    /// muted), for verification runs.
    pub fn audio_rows_for_test(&self, cx: &mut App) -> Option<(crate::audio::Level, Vec<(String, crate::audio::PaneKey, bool)>)> {
        match &self.popup {
            Some(Popup::Audio(panel, _)) => Some(panel.update(cx, |panel, cx| panel.rows_for_test(cx))),
            _ => None,
        }
    }

    /// The Audio panel changed what plays: the badge counts again now.
    fn audio_changed(&mut self, cx: &mut Context<Self>) {
        self.audio.update(cx, |badge, cx| badge.recount(cx));
    }

    /// The Minimized tabs panel closed itself (a row restored, a press elsewhere).
    fn minimized_closed(&mut self, cx: &mut Context<Self>) {
        if matches!(self.popup, Some(Popup::Minimized(..))) {
            self.popup = None;
            cx.notify();
        }
    }

    /// The Audio panel closed itself (a source shown, a press elsewhere).
    fn audio_closed(&mut self, cx: &mut Context<Self>) {
        if matches!(self.popup, Some(Popup::Audio(..))) {
            self.popup = None;
            cx.notify();
        }
    }

    fn right_clicked(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel(cx);
        if self.editing_layout(cx) {
            return;
        }
        self.close_tip(None);
        let on_toggle = self.button_bounds("left-pane", cx).is_some_and(|b| b.contains(&position));
        if on_toggle {
            self.open_toggle_menu(position, window, cx);
        } else {
            self.open_ribbon_menu(position, window, cx);
        }
    }

    // Keys.

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let shown: Vec<String> = shown_ids(&Self::layout(cx)).into_iter().filter(|id| id != SPACE).collect();
        if shown.is_empty() {
            if keystroke.key == "f10" && keystroke.modifiers.shift {
                let rect = self.bounds.get();
                self.open_ribbon_menu(point(rect.right(), rect.top() + px(48.)), window, cx);
                cx.stop_propagation();
            }
            return;
        }
        let index = self.focused.as_ref().and_then(|id| shown.iter().position(|s| s == id));
        let m = keystroke.modifiers;
        let step = |delta: isize| -> Option<String> {
            let len = shown.len() as isize;
            let at = index.map_or(if delta > 0 { -1 } else { len }, |i| i as isize);
            Some(shown[(at + delta).rem_euclid(len) as usize].clone())
        };
        let handled = match keystroke.key.as_str() {
            "up" | "down" if m.alt && !m.platform && !m.control => {
                if let Some(i) = index {
                    self.move_by_key(&shown[i], keystroke.key == "up", cx);
                }
                true
            }
            "up" if !m.modified() => {
                self.focus_item(step(-1), true, cx);
                true
            }
            "down" if !m.modified() => {
                self.focus_item(step(1), true, cx);
                true
            }
            "tab" if !m.platform && !m.control && !m.alt => {
                self.focus_item(step(if m.shift { -1 } else { 1 }), true, cx);
                true
            }
            "enter" | "space" if !m.modified() => {
                if let Some(i) = index {
                    let id = shown[i].clone();
                    self.activate(&id, window, cx);
                }
                true
            }
            "f10" if m.shift => {
                let at = index
                    .and_then(|i| self.button_bounds(&shown[i], cx))
                    .map_or_else(|| point(self.bounds.get().right(), px(48.)), |b| point(b.right(), b.top()));
                self.open_ribbon_menu(at, window, cx);
                true
            }
            "escape" => {
                self.leave(window, cx);
                true
            }
            _ => false,
        };
        if handled {
            cx.stop_propagation();
        }
    }

    /// ⌥↑ and ⌥↓: past the visible neighbour (hidden and unavailable
    /// actions keep their places).
    pub fn move_by_key(&mut self, id: &str, up: bool, cx: &mut Context<Self>) {
        let layout = Self::layout(cx);
        let shown: Vec<String> = shown_ids(&layout);
        let Some(index) = shown.iter().position(|s| s == id) else { return };
        let before = if up {
            let Some(previous) = index.checked_sub(1).map(|i| shown[i].clone()) else { return };
            Some(previous)
        } else {
            let Some(next) = shown.get(index + 1) else { return };
            let at = layout.iter().position(|e| &e.id == next).unwrap_or(layout.len());
            layout.get(at + 1).map(|e| e.id.clone())
        };
        let next = model::move_item(&layout, id, before.as_deref());
        log::info!("ribbon: {id} moved {} by key", if up { "up" } else { "down" });
        self.commit(next, cx);
        self.focused = Some(id.to_owned());
        self.keyboard = true;
    }

    fn focus_item(&mut self, id: Option<String>, keyboard: bool, cx: &mut Context<Self>) {
        self.focused = id;
        self.keyboard = keyboard;
        self.tip_blocked = None;
        if keyboard {
            self.tip = self.focused.clone();
            self.tip_timer = None;
        }
        cx.notify();
    }

    /// Gives keyboard focus to the ribbon at `id` (or its first button).
    pub fn focus_with_keyboard(&mut self, id: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let first = shown_ids(&Self::layout(cx)).into_iter().find(|i| i != SPACE);
        window.focus(&self.focus, cx);
        self.focus_item(id.map(str::to_owned).or(first), true, cx);
    }

    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tip(None);
        self.focused = None;
        if let Some(ws) = self.workspace.upgrade() {
            let handle = ws.read(cx).focus_handle.clone();
            window.focus(&handle, cx);
            let _ = ws.update(cx, |ws, cx| {
                if let Some(active) = ws.active_pane() {
                    ws.focus_pane(&active, window, cx);
                }
            });
        }
        cx.notify();
    }

    // Verification runs.

    pub fn drag_for_test(&self) -> Option<(String, Option<String>, bool)> {
        self.drag.as_ref().map(|d| (d.id.clone(), d.before.clone(), d.valid))
    }

    pub fn tip_for_test(&self) -> Option<String> {
        self.tip.clone()
    }

    /// The open menu's kind (`ribbon`, `toggle`, `workspace`), if one is open.
    pub fn menu_open_for_test(&self) -> Option<&'static str> {
        matches!(self.popup, Some(Popup::Menu(..))).then_some(self.menu_kind)
    }

    /// Whether the Minimized tabs panel is open.
    pub fn minimized_open_for_test(&self) -> bool {
        matches!(self.popup, Some(Popup::Minimized(..)))
    }

    /// The control centre's notifications, while it is open.
    pub fn bell_for_test(&self, cx: &App) -> Option<Entity<bell::BellPanel>> {
        match &self.popup {
            Some(Popup::Bell(panel, _)) => Some(panel.read(cx).bell.clone()),
            _ => None,
        }
    }

    pub fn error_for_test(&self) -> Option<SharedString> {
        self.error.clone()
    }

    pub fn focused_for_test(&self) -> Option<String> {
        self.focused.clone()
    }

    pub fn animating(&self) -> bool {
        self.springs.values().any(|s| !s.settled())
    }

    pub fn pomodoro_badge(&self) -> &Entity<badges::PomodoroBadge> {
        &self.pomodoro
    }

    pub fn bell_badge(&self) -> &Entity<badges::BellBadge> {
        &self.bell
    }

    /// The session's ring round the bell.
    pub fn bell_ring(&self) -> &Entity<badges::PomodoroBadge> {
        &self.ring
    }
}

impl PaneWorkspace {
    /// The ribbon's view, once drawn.
    pub fn ribbon_view(&self) -> Option<Entity<Ribbon>> {
        self.ribbon.clone()
    }

    /// The ribbon's view, made on first use (`render`).
    pub(super) fn ribbon_entity(&mut self, cx: &mut Context<Self>) -> Entity<Ribbon> {
        let workspace = cx.entity().downgrade();
        self.ribbon.get_or_insert_with(|| cx.new(|cx| Ribbon::new(workspace, cx))).clone()
    }
}

/// Configure ribbon…: Settings → Ribbon.
fn configure(cx: &mut App) {
    crate::settings_dialog::open_at(crate::settings_dialog::Category::Ribbon, cx);
}

impl PaneWorkspace {
    /// The control centre's key (`workspace::ToggleControlCentre`): opens
    /// or closes it, after this update (the ribbon reads the workspace).
    pub(super) fn toggle_control_centre(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ribbon) = self.ribbon.clone() else { return };
        window.defer(cx, move |window, cx| ribbon.update(cx, |ribbon, cx| ribbon.toggle_control_centre(window, cx)));
    }

    /// Runs a ribbon action as its button does (verification runs).
    pub fn ribbon_action_for_test(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        run_action(self, id, window, cx);
    }
}

/// What an action does (the rest of `App.tsx`'s `render`).
fn run_action(ws: &mut PaneWorkspace, id: &str, window: &mut Window, cx: &mut Context<PaneWorkspace>) {
    let tool = |kind: &str, mode: Option<&str>| {
        let state = mode.map(|mode| crate::tools::patch("mode", serde_json::Value::from(mode))).unwrap_or_default();
        (kind.to_owned(), state)
    };
    let open = match id {
        "new-note" => {
            ws.new_note(None, window, cx);
            None
        }
        "daily-note" => {
            ws.daily_note(None, window, cx);
            None
        }
        "search" => {
            ws.open_palette(crate::tools::palette::Mode::All, window, cx);
            None
        }
        "note-options" => {
            let from = ws.active_pane();
            ws.open_creation_dialog(from, window, cx);
            None
        }
        "files" => {
            ws.open_files(window, cx);
            None
        }
        "terminal" => {
            ws.open_terminal(None, window, cx);
            None
        }
        "code" => {
            ws.open_code_start(None, window, cx);
            None
        }
        "score" => {
            ws.open_score_start(None, window, cx);
            None
        }
        "activity" => Some(tool("activity", None)),
        "references" => Some(tool("references", None)),
        "recent-references" => Some(tool("references", Some("referenced"))),
        "bookmarks" => Some(tool("bookmarks", None)),
        "recent-history" => Some(tool("recent", None)),
        "calendar" => Some(tool("calendar", None)),
        "outline" => Some(tool("outline", None)),
        "tasks" => Some(tool("tasks", None)),
        "schedule" => Some(tool("schedule", None)),
        "pomodoro" => Some(tool("pomodoro", None)),
        "timer" => Some(tool("timer", None)),
        "feeds" => Some(tool("feeds", None)),
        "piano" => Some(tool("piano", None)),
        "chat" => Some(tool("chat", None)),
        "layout" => {
            ws.toggle_layout_editor(window, cx);
            None
        }
        _ => None,
    };
    if let Some((kind, state)) = open {
        ws.open_tool(&kind, state, None, window, cx);
    }
}

/// The ribbon a check's scratch vault starts with when its pictures and
/// coordinates predate the ribbon's layout: the left pane toggle at the
/// top, Workspace views and Settings at the foot (the native ribbon until
/// October 18, 2026), with Minimized tabs above them (its check clicks it).
/// Written as `.second-brain/settings.md`.
pub fn classic_settings() -> String {
    let order = ["left-pane", "space", "minimized", "workspace", "settings"];
    let mut layout: Vec<RibbonEntry> = order.iter().map(|id| RibbonEntry::new(id, true)).collect();
    layout.extend(model::RIBBON_IDS.iter().filter(|id| !order.contains(id)).map(|id| RibbonEntry::new(id, false)));
    note_model::settings::set_ribbon("", &layout).unwrap_or_default()
}

impl Focusable for Ribbon {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Ribbon {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        self.window = Some(window.window_handle());
        if self.activation.is_none() {
            self.activation = Some(cx.observe_window_activation(window, |this: &mut Ribbon, window, cx| {
                if !window.is_window_active() && (this.press.is_some() || this.drag.is_some()) {
                    this.cancel(cx);
                }
            }));
        }
        let pal = *ui::colors(cx);
        let entity = cx.entity();
        let height = f32::from(window.viewport_size().height);
        let displayed = self.displayed(cx);
        let ids = shown_ids(&displayed);
        let (rows, content) = place(&ids, height);
        self.scroll = self.scroll.clamp(0., (content - height).max(0.));

        // Motion: each button glides to its place; a resize or Reduce motion places them at once.
        let snap = (height - self.height).abs() > 0.5 || reduce_motion();
        self.height = height;
        let dt = self.clock.tick();
        self.springs.retain(|id, _| rows.iter().any(|(row, _, _)| row == id));
        for (id, top, _) in &rows {
            let spring = self.springs.entry(id.clone()).or_insert_with(|| Spring::at(*top));
            spring.target = *top;
            if snap {
                spring.snap();
            } else {
                spring.step(dt, OMEGA);
            }
        }
        if self.animating() {
            window.request_animation_frame();
        } else {
            self.clock.idle();
        }

        let focused = self.focus.is_focused(window);
        let dragging = self.drag.as_ref().map(|d| d.id.clone());
        let creation = crate::launcher::creation_settings(cx);
        let busy = crate::launcher::busy(cx);
        let editing = self.editing_layout(cx);
        let mut root = div()
            .id("ribbon")
            .key_context("Ribbon")
            .track_focus(&self.focus)
            .relative()
            .w(px(WIDTH))
            .h_full()
            .flex_none()
            .overflow_hidden()
            .bg(pal.surface_sunken)
            .font_family(::ui::FONT)
            .when(dragging.is_some(), |root| root.cursor(CursorStyle::ClosedHand))
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.right_clicked(event.position, window, cx);
                }),
            )
            .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, _, cx| {
                let max = this.max_scroll(cx);
                if max <= 0. {
                    return;
                }
                let dy = match event.delta {
                    ScrollDelta::Pixels(delta) => f32::from(delta.y),
                    ScrollDelta::Lines(delta) => delta.y * 40.,
                };
                this.scroll = (this.scroll - dy).clamp(0., max);
                cx.notify();
            }))
            // The titlebar's part, which moves the window.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(px(super::HEADER_HEIGHT))
                    .on_mouse_down(MouseButton::Left, super::render::titlebar_press),
            )
            .child(div().absolute().top(px(super::HEADER_HEIGHT - 1.)).left_0().right_0().h(px(1.)).bg(pal.border))
            .child(div().absolute().top(px(super::HEADER_HEIGHT)).right_0().bottom_0().w(px(1.)).bg(pal.border));
        let bounds = self.bounds.clone();
        root = root.child(canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full());

        for (id, _, h) in &rows {
            let y = self.springs.get(id).map_or(0., |s| s.position) - self.scroll;
            if id == SPACE {
                // The flexible space draws nothing; dragged, it is the slot.
                if dragging.as_deref() == Some(SPACE) {
                    root =
                        root.child(div().absolute().left(px(LEFT)).top(px(y)).w(px(ITEM_W)).h(px(*h)).rounded(px(4.)).bg(pal.tool_hover));
                }
                continue;
            }
            let Some(item) = items::get(id) else { continue };
            let enabled = match id.as_str() {
                "layout" => !busy || editing,
                _ if editing => false,
                "new-note" | "note-options" => !busy,
                "daily-note" => !busy && creation.periodic_notes.daily().enabled,
                _ => true,
            };
            let slot = dragging.as_deref() == Some(id.as_str());
            let hovered = self.hovered.as_deref() == Some(id.as_str()) && enabled && dragging.is_none();
            // `.layout-mode-toggle[aria-pressed=true]`: the accent on its soft
            // fill; Tutor mode's button is pressed while the mode is on.
            let pressed = (editing && id == "layout")
                || (id == "tutor-mode" && crate::host::tutor_mode(cx))
                || (id == "notifications" && matches!(self.popup, Some(Popup::Bell(..))));
            let icon_color = if pressed {
                pal.accent
            } else if hovered {
                pal.tool_hover_foreground
            } else {
                pal.muted_foreground
            };
            let owned = id.clone();
            let mut button = div()
                .id(SharedString::from(format!("ribbon-{id}")))
                .absolute()
                .left(px(LEFT))
                .top(px(y))
                .w(px(ITEM_W))
                .h(px(ITEM_H))
                .flex()
                .items_center()
                .justify_center()
                // `.ribbon-item[data-dragging=true]`: a filled, empty slot.
                .rounded(px(if slot { 4. } else { 6. }))
                .when(slot, |b| b.bg(pal.tool_hover))
                .when(hovered && !slot && !pressed, |b| b.bg(pal.tool_hover))
                .when(pressed && !slot, |b| b.bg(pal.accent_soft))
                .when(!enabled, |b| b.opacity(0.5))
                // A button: the pointing hand, as `ui::Button` shows.
                .when(enabled && !slot && dragging.is_none(), |b| b.cursor_pointer())
                .when(!slot && id == "workspaces", |b| match self.workspace.upgrade() {
                    // The workspace switcher's button shows the active workspace's mark.
                    Some(ws) => b.child(switcher::mark(ws.read(cx).active_workspace(), 22., cx)),
                    None => b.child(ui::Icon::new(item.icon).color(icon_color)),
                })
                .when(!slot && id != "workspaces", |b| {
                    let icon_name = if id == "notifications" && self.bell.read(cx).unread > 0 { "bell-ring" } else { item.icon };
                    b.child(ui::Icon::new(icon_name).color(icon_color))
                })
                .on_hover(cx.listener({
                    let id = owned.clone();
                    move |this, hovered: &bool, _, cx| this.hover(&id, *hovered, cx)
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener({
                        let id = owned.clone();
                        move |this, event: &MouseDownEvent, window, cx| {
                            this.suppress_click = false;
                            if enabled {
                                this.pressed(&id, event, window, cx);
                            }
                        }
                    }),
                )
                .on_click(cx.listener({
                    let id = owned.clone();
                    move |this, event: &ClickEvent, window, cx| {
                        if std::mem::take(&mut this.suppress_click) || !event.standard_click() {
                            return;
                        }
                        // The press that closed this button's menu leaves it closed.
                        if ::ui::press::reopens_click(&format!("ribbon-menu:{id}"), event) {
                            cx.notify();
                            return;
                        }
                        this.activate(&id, window, cx);
                    }
                }));
            if !slot {
                if id == "pomodoro" {
                    button = button.child(self.pomodoro.clone());
                } else if id == "notifications" {
                    // The session's ring first, beneath the unread count.
                    button = button.child(self.ring.clone()).child(self.bell.clone());
                } else if id == "audio" {
                    button = button.child(self.audio.clone());
                } else if id == "minimized"
                    && let Some(count) = self.workspace.upgrade().map(|ws| ws.read(cx).layout.minimized.len()).filter(|n| *n > 0)
                {
                    // How many are minimized, on the button's corner.
                    button = button.child(
                        div()
                            .absolute()
                            .top(px(2.))
                            .right(px(2.))
                            .min_w(px(14.))
                            .h(px(14.))
                            .px(px(3.))
                            .rounded_full()
                            .bg(pal.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(9.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.accent_foreground)
                            .child(count.to_string()),
                    );
                }
            }
            root = root.child(button);
            // `:focus-visible`: a 2px accent ring, 2px out.
            if focused && self.keyboard && self.focused.as_deref() == Some(id.as_str()) {
                root = root.child(
                    div().absolute().left(px(LEFT)).top(px(y)).w(px(ITEM_W)).h(px(ITEM_H)).child(ui::focus::ring(ui::radius::MD, pal.ring)),
                );
            }
        }

        // While a button is held or moved, the pointer is followed anywhere in the window.
        if self.press.is_some() || self.drag.is_some() {
            let listener = entity.clone();
            root = root.child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        let moved = listener.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture {
                                moved.update(cx, |this, cx| {
                                    this.pointer_moved(event.position, event.pressed_button == Some(MouseButton::Left), cx)
                                });
                            }
                        });
                        let released = listener.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                                released.update(cx, |this, cx| this.released(cx));
                            }
                        });
                    },
                )
                .absolute()
                .size_0(),
            );
        }

        // The dragged icon, centred under the pointer, above everything.
        if let Some(drag) = &self.drag
            && let Some(item) = items::get(&drag.id)
        {
            let at = drag.pointer - point(px(ITEM_W / 2.), px(ITEM_H / 2.));
            root = root.child(
                deferred(
                    anchored().position(at).child(
                        div()
                            .w(px(ITEM_W))
                            .h(px(ITEM_H))
                            .flex()
                            .items_center()
                            .justify_center()
                            .relative()
                            .rounded(px(4.))
                            .bg(pal.tool_hover)
                            .cursor(CursorStyle::ClosedHand)
                            // The button being dragged, not a floating surface.
                            .child(ui::declared_floating())
                            .child(ui::Icon::new(item.icon).color(pal.tool_hover_foreground)),
                    ),
                )
                .with_priority(4),
            );
        }

        // The tooltip, beside the ribbon and centred on its button.
        if let Some(tip) = self.tip.clone()
            && self.drag.is_none()
            && self.popup_button() != Some(tip.as_str())
            && let Some(button) = self.button_bounds(&tip, cx)
        {
            let (title, shortcut, hint) = self.tip_text(&tip, cx);
            root = root.child(
                deferred(
                    anchored().position(point(button.right() + px(6.), button.top())).child(
                        div()
                            .h(button.size.height)
                            .flex()
                            .items_center()
                            .child(ui::floating(tooltip(title, shortcut, hint, cx), ui::radius::MD)),
                    ),
                )
                .with_priority(3),
            );
        }

        // A menu, or the bell's panel.
        match &self.popup {
            Some(Popup::Menu(menu, at, _)) => {
                root = root.child(
                    deferred(anchored().position(*at).snap_to_window_with_margin(px(8.)).child(menu.clone()))
                        .with_priority(gpui_kit::base::POPUP_PRIORITY),
                );
            }
            Some(Popup::Switcher(panel, button, _)) => {
                // `side="right" align="end"`: beside the button, its foot level with the button's.
                root = root.child(
                    deferred(
                        anchored()
                            .anchor(Anchor::BottomLeft)
                            .position(point(button.right() + px(4.), button.bottom()))
                            .snap_to_window_with_margin(px(8.))
                            .child(panel.clone()),
                    )
                    .with_priority(gpui_kit::base::POPUP_PRIORITY),
                );
            }
            Some(Popup::Bell(panel, button)) => {
                // The control centre: beside the bell, its foot level with the bell's.
                root = root.child(
                    deferred(
                        anchored()
                            .anchor(Anchor::BottomLeft)
                            .position(point(button.right() + px(4.), button.bottom()))
                            .snap_to_window_with_margin(px(8.))
                            .child(panel.clone()),
                    )
                    .with_priority(gpui_kit::base::POPUP_PRIORITY),
                );
            }
            Some(Popup::Audio(panel, button)) => {
                // As the bell's: beside the button, its foot level with the button's.
                root = root.child(
                    deferred(
                        anchored()
                            .anchor(Anchor::BottomLeft)
                            .position(point(button.right() + px(4.), button.bottom()))
                            .snap_to_window_with_margin(px(8.))
                            .child(panel.clone()),
                    )
                    .with_priority(gpui_kit::base::POPUP_PRIORITY),
                );
            }
            Some(Popup::Minimized(panel, button)) => {
                // Beside the button, its top level with the button's.
                root = root.child(
                    deferred(
                        anchored()
                            .position(point(button.right() + px(4.), button.top()))
                            .snap_to_window_with_margin(px(8.))
                            .child(panel.clone()),
                    )
                    .with_priority(gpui_kit::base::POPUP_PRIORITY),
                );
            }
            None => {}
        }

        // `.ribbon-save-error`.
        if let Some(error) = self.error.clone() {
            let bottom = window.viewport_size().height - px(12.);
            root = root.child(
                deferred(anchored().anchor(Anchor::BottomLeft).position(point(px(52.), bottom)).child(
                    div().id("ribbon-save-error").child(ui::Toast::new(error).tone(ui::Tone::Danger).action(
                        ui::Button::new("ribbon-save-error-dismiss").label("Dismiss").ghost().small().on_click(cx.listener(
                            |this, _, _, cx| {
                                this.error = None;
                                cx.notify();
                            },
                        )),
                    )),
                ))
                .with_priority(3),
            );
        }
        root
    }
}

/// A ribbon button's tooltip: its title, shortcut and hint, in `ui`'s
/// tooltip bubble (placed beside the button by the ribbon itself).
fn tooltip(title: String, shortcut: Option<&'static str>, hint: Option<String>, cx: &App) -> Div {
    let tip = ::ui::Tip::new(title)
        .when_some(shortcut.and_then(|id| crate::keymap::hint(id, cx)), |tip, keys| tip.shortcut(keys))
        .when_some(hint, |tip, hint| tip.detail(hint));
    ui::tooltip::bubble(&tip, cx).whitespace_nowrap()
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would shadow the standard one.
    use super::{classic_settings, drop_before, place, shown_ids};

    fn ids(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn places_the_space_between_the_groups() {
        let (rows, content) = place(&ids(&["a", "space", "b", "c"]), 400.);
        assert_eq!(rows[0], ("a".into(), 48., 32.));
        // The foot: c ends 8px above the bottom.
        assert_eq!(rows[3].1 + rows[3].2, 392.);
        assert_eq!(rows[2].1, 392. - 32. - 6. - 32.);
        assert_eq!(content, 400.);
        // Too tall: the space keeps 14px and the ribbon scrolls.
        let many: Vec<String> = (0..12).map(|i| i.to_string()).chain(["space".to_owned()]).collect();
        let (rows, content) = place(&many, 300.);
        assert_eq!(rows.last().unwrap().2, 14.);
        assert!(content > 300.);
        assert_eq!(place(&[], 300.).1, 56.);
    }

    #[test]
    fn a_still_pointer_in_the_slot_keeps_its_place() {
        let rows = vec![("a".to_owned(), 48., 32.), ("b".to_owned(), 86., 32.), ("c".to_owned(), 124., 32.)];
        // Over b's upper half: before b.
        assert_eq!(drop_before(&rows, "c", 90., Some("c"), true), Some("b".into()));
        // Inside c's own slot: unchanged.
        assert_eq!(drop_before(&rows, "c", 130., Some("b"), true), Some("b".into()));
        // Below everything: the end.
        assert_eq!(drop_before(&rows, "a", 300., Some("a"), false), None);
        assert_eq!(drop_before(&rows, "a", 50., None, false), Some("b".into()));
    }

    #[test]
    fn the_classic_ribbon_reads_back() {
        let settings = note_model::settings::read_settings(&classic_settings()).unwrap();
        assert_eq!(shown_ids(&settings.ribbon_layout()), ["left-pane", "space", "minimized", "workspace", "settings"]);
    }
}

/// A ribbon menu's `ui::press` key: the button it opens from.
fn menu_key(kind: &str) -> String {
    format!("ribbon-menu:{}", if kind == "toggle" { "left-pane" } else { kind })
}
