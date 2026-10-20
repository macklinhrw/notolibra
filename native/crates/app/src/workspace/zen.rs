//! Zen mode (Macklin, October 18, 2026: "a 'Zen' mode that makes the
//! browser full screen, removes the three dots in top left of macos, window
//! dec, stops showing the tabs bars, stops showing ribbon, etc, then you can
//! hover your mouse over top right it will show the minimize button which you
//! can click and it will exit zen mode").
//!
//! The active pane fills the window edge to edge: no ribbon, tab strips,
//! other panes, dividers or pane toggle, the window's buttons hidden, and a
//! page without its toolbar or scrollbar column. It fills the window, not a
//! Space of its own: macOS's full screen (View → Enter Full Screen, ⌃⌘F)
//! still works with it. Zen mode follows the active tab, so ⌃Tab, ⌘1–⌘9, F6
//! or closing the tab show the next pane full-window; an emptied workspace
//! leaves it. Nothing in the layout changes, so leaving puts every pane,
//! size and maximized group back as they were, and the window's buttons as
//! they were found. It isn't saved.
//!
//! - **On and off:** ⌃⌘Z, View → Zen Mode, Zen mode in a page's ⋯ menu,
//!   and to leave, the button the window's top-right corner reveals. Escape
//!   stays the page's: an element in fullscreen (a video) leaves with it,
//!   and Zen mode stays.
//! - **Motion:** the pane grows from where it is to the whole window on the
//!   workspace's springs (`motion::OMEGA`) as the window's buttons fade and
//!   a page's toolbar slides up out of it; leaving runs it backwards. A page
//!   is frozen meanwhile (`BrowserPane::freeze`, as for a maximize) and lays
//!   out once, at its final size. Reduce motion makes it instant.
//! - **The corner:** a window-level listener sees the pointer everywhere,
//!   over the page too, without taking any event from it. Within 48 pt of
//!   the top-right corner (72 pt once shown) it fades in the exit button,
//!   which is the only thing there that takes the pointer.
//! - **No titlebar:** the window's top belongs to the page in Zen mode, so
//!   nothing there moves the window (leave Zen mode, or use the Window
//!   menu's tiling). AppKit's resize band along every edge still resizes
//!   it (`vendor/README.md`, gpui-fast-macos's third patch).

use super::motion::{Fade, OMEGA, Spring, reduce_motion};
use super::render::{HEADER_HEIGHT, Pal, RIBBON};
use super::{PaneContent, PaneWorkspace};
use crate::{appearance, icons};
use gpui_kit::*;
use note_model::palette::Var;
use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

actions!(pane_workspace, [ToggleZenMode]);

/// Progress from the workspace (0) to Zen mode (`FULL`), on a layout
/// spring, in units fine enough for its rest distance.
const FULL: f32 = 1000.;
/// How near the window's top-right corner the pointer reveals the exit
/// button, and how far it may wander once the button shows (points).
const CORNER: f32 = 48.;
const CORNER_KEEP: f32 = 72.;
/// The exit button, inset from the corner beyond AppKit's 10 pt resize band.
const BUTTON: f32 = 28.;
const BUTTON_INSET: f32 = 12.;
/// The button waits this long before fading in, so a pointer passing
/// through the corner doesn't flash it, and fades over `CORNER_FADE`.
const REVEAL_DELAY: Duration = Duration::from_millis(90);
const CORNER_FADE: Duration = Duration::from_millis(150);

/// Zen mode's state, kept by the workspace.
pub struct Zen {
    on: bool,
    progress: Spring,
    /// Whether the pointer is in the corner (shared with the listener, which
    /// updates the workspace only when it changes: an update on every move
    /// would build the workspace again), and the exit button's fade.
    hovered: Rc<Cell<bool>>,
    corner: Fade,
    /// The pane shown over the window; a page shown there is told so.
    shown: Option<String>,
    /// What the shown page was last told: Zen mode, and its toolbar's share.
    told: Option<(bool, f32)>,
    /// Where the pane was last drawn (window coordinates), for checks.
    drawn: Option<Bounds<Pixels>>,
    /// The window's buttons as they were found (hidden, alpha), put back
    /// once Zen mode has gone.
    #[cfg(target_os = "macos")]
    buttons: Option<[(bool, f64); 3]>,
}

impl Default for Zen {
    fn default() -> Self {
        Zen {
            on: false,
            progress: Spring::at(0.),
            hovered: Default::default(),
            corner: Fade::new(CORNER_FADE),
            shown: None,
            told: None,
            drawn: None,
            #[cfg(target_os = "macos")]
            buttons: None,
        }
    }
}

impl Zen {
    pub(super) fn animating(&self) -> bool {
        !self.progress.settled() || !self.corner.settled()
    }
}

/// Zen mode as one frame draws it.
pub(super) struct ZenFrame {
    pub pane: Option<String>,
    /// Where the pane is drawn, in window coordinates, and in the panes'
    /// area's (beside the ribbon).
    pub rect: Bounds<Pixels>,
    pub area_rect: Bounds<Pixels>,
    /// Settled in Zen mode: the pane covers the window and nothing else is
    /// drawn.
    pub full: bool,
    /// Growing or shrinking: a page in it, or under it, is frozen.
    pub moving: bool,
}

/// The View menu (installed by `appearance`).
pub fn menus() -> Vec<Menu> {
    vec![Menu::new("View").items([MenuItem::action("Zen Mode", ToggleZenMode)])]
}

impl PaneWorkspace {
    /// Whether Zen mode is on (or going on).
    pub fn zen_mode(&self) -> bool {
        self.zen.on
    }

    /// Turns Zen mode on or off, moving there on the next frames. It needs
    /// a pane to show.
    pub fn set_zen_mode(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.zen.on == on || (on && self.active_pane().is_none()) {
            return;
        }
        log::info!("workspace: Zen mode {}", if on { "on" } else { "off" });
        self.zen.on = on;
        self.zen.progress.target = if on { FULL } else { 0. };
        if reduce_motion() {
            self.zen.progress.snap();
        }
        if !on {
            self.zen.hovered.set(false);
            self.zen.corner.set(0., Duration::ZERO, true);
        }
        cx.notify();
    }

    pub(super) fn on_toggle_zen(&mut self, _: &ToggleZenMode, _: &mut Window, cx: &mut Context<Self>) {
        if self.editing_layout() {
            return;
        }
        self.set_zen_mode(!self.zen.on, cx);
    }

    /// Leaves Zen mode at once, everything put back (before the workspace is
    /// replaced by another vault's).
    pub(super) fn end_zen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.zen.on = false;
        self.zen.progress = Spring::at(0.);
        self.zen.hovered.set(false);
        self.zen.corner.set(0., Duration::ZERO, true);
        self.zen_frame(0., window.viewport_size(), window, cx);
    }

    /// Lets go of the page Zen mode shows, as its workspace is hidden or the
    /// tab moves to another (`spaces`): it gets its toolbar back, and the
    /// next frame tells the pane shown instead.
    pub(super) fn zen_release_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.zen.shown.take()
            && let Some(PaneContent::Browser(page)) = self.contents.get(&id)
        {
            page.update(cx, |page, cx| {
                page.set_zen(false, window, cx);
                page.set_chrome(1., cx);
            });
        }
        self.zen.told = None;
    }

    /// Whether a group's drawing leaves `id` out, because Zen mode draws it.
    pub(super) fn zen_draws(&self, id: &str) -> bool {
        self.zen.shown.as_deref() == Some(id)
    }

    /// Steps Zen mode's motion by `dt` and says where its pane goes this
    /// frame; `None` once it's off and settled.
    pub(super) fn zen_frame(&mut self, dt: f32, viewport: Size<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> Option<ZenFrame> {
        let idle = !self.zen.on && self.zen.progress.position == 0. && self.zen.shown.is_none();
        #[cfg(target_os = "macos")]
        let idle = idle && self.zen.buttons.is_none();
        if idle {
            return None;
        }
        let pane = self.active_pane();
        if pane.is_none() && self.zen.on {
            // Nothing left to show.
            self.zen.on = false;
            self.zen.progress = Spring::at(0.);
        }
        self.zen.progress.step(dt, OMEGA);
        self.zen.corner.step(dt);
        let p = (self.zen.progress.position / FULL).clamp(0., 1.);
        let done = !self.zen.on && self.zen.progress.position == 0.;
        self.sync_zen_page(if done { None } else { pane.as_deref() }, p, window, cx);
        self.sync_window_buttons(p, done, window);
        if done {
            self.zen.drawn = None;
            return None;
        }
        let full = Bounds::new(point(px(0.), px(0.)), viewport);
        let slot = pane.as_deref().and_then(|id| self.zen_slot(id)).unwrap_or(full);
        let lerp = |a: Pixels, b: Pixels| (f32::from(a) + (f32::from(b) - f32::from(a)) * p).round();
        let (left, top) = (lerp(slot.origin.x, full.origin.x), lerp(slot.origin.y, full.origin.y));
        let (right, bottom) = (lerp(slot.right(), full.right()), lerp(slot.bottom(), full.bottom()));
        let rect = Bounds::new(point(px(left), px(top)), size(px((right - left).max(0.)), px((bottom - top).max(0.))));
        let area_rect = Bounds::new(point(rect.origin.x - px(RIBBON), rect.origin.y), rect.size);
        let settled = self.zen.progress.settled();
        self.zen.drawn = Some(rect);
        Some(ZenFrame { pane, rect, area_rect, full: self.zen.on && settled, moving: !settled })
    }

    /// Where a pane's view sits in the window outside Zen mode: its group's
    /// rectangle below the tab strip.
    fn zen_slot(&self, id: &str) -> Option<Bounds<Pixels>> {
        let group = self.layout.group_of(id)?.id.clone();
        let (_, rect) = self.group_targets().into_iter().find(|(g, _)| *g == group)?;
        Some(Bounds::new(
            point(rect.origin.x + px(RIBBON), rect.origin.y + px(HEADER_HEIGHT)),
            size(rect.size.width, (rect.size.height - px(HEADER_HEIGHT)).max(px(0.))),
        ))
    }

    /// Tells the page Zen mode shows (and one it no longer shows) whether
    /// it's in Zen mode and how much of its toolbar shows. Only on a change:
    /// updating the page from this render on every frame would tie the
    /// workspace to its frames.
    fn sync_zen_page(&mut self, pane: Option<&str>, p: f32, window: &mut Window, cx: &mut Context<Self>) {
        let browser = |this: &Self, id: &str| match this.contents.get(id) {
            Some(PaneContent::Browser(browser)) => Some(browser.clone()),
            _ => None,
        };
        if self.zen.shown.as_deref() != pane {
            if let Some(old) = self.zen.shown.take().and_then(|id| browser(self, &id)) {
                old.update(cx, |page, cx| {
                    page.set_zen(false, window, cx);
                    page.set_chrome(1., cx);
                });
            }
            self.zen.shown = pane.map(str::to_owned);
            self.zen.told = None;
        }
        let Some(page) = pane.and_then(|id| browser(self, id)) else {
            // Not built yet (a tab switched to waits a frame): told once it is.
            self.zen.told = None;
            return;
        };
        let state = (self.zen.on, 1. - p);
        if self.zen.told != Some(state) {
            self.zen.told = Some(state);
            page.update(cx, |page, cx| {
                page.set_zen(state.0, window, cx);
                page.set_chrome(state.1, cx);
            });
        }
    }

    /// The window's buttons fade out as Zen mode comes and are hidden in it;
    /// once it has gone they are as they were found.
    #[cfg(target_os = "macos")]
    fn sync_window_buttons(&mut self, p: f32, done: bool, window: &Window) {
        let Some(ns) = crate::capture::mac::ns_window(window) else { return };
        // AppKit lays the buttons out again as they show: gpui's placement
        // (`trafficLightPosition`) follows.
        let (x, y) = super::TRAFFIC_LIGHTS;
        if done {
            if let Some(saved) = self.zen.buttons.take() {
                buttons::restore(ns, &saved);
                window.set_traffic_light_position(point(px(x), px(y)));
            }
            return;
        }
        let saved = *self.zen.buttons.get_or_insert_with(|| buttons::read(ns));
        buttons::show(ns, &saved, 1. - p);
        if p < 1. {
            window.set_traffic_light_position(point(px(x), px(y)));
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn sync_window_buttons(&mut self, _: f32, _: bool, _: &Window) {}

    /// The exit button fades in or out as the pointer enters or leaves the
    /// corner (`corner_hovered`).
    fn zen_corner(&mut self, inside: bool, cx: &mut Context<Self>) {
        if !self.zen.on {
            return;
        }
        log::debug!("workspace: Zen mode's corner {}", if inside { "entered" } else { "left" });
        self.zen.hovered.set(inside);
        self.zen.corner.set(if inside { 1. } else { 0. }, REVEAL_DELAY, reduce_motion());
        cx.notify();
    }

    /// The pane over the window, with the corner's listener and exit
    /// button while Zen mode is on. Pages in it are frozen while it moves.
    pub(super) fn render_zen(&mut self, frame: &ZenFrame, pal: Pal, drawn_browsers: &mut HashSet<String>, cx: &mut Context<Self>) -> AnyElement {
        let rect = frame.rect;
        let mut layer = div()
            .id("zen")
            .absolute()
            .left(rect.origin.x)
            .top(rect.origin.y)
            .w(rect.size.width)
            .h(rect.size.height)
            .overflow_hidden()
            .bg(pal.surface);
        let mut style = StyleRefinement::default();
        style.size.width = Some(rect.size.width.into());
        style.size.height = Some(rect.size.height.into());
        if let Some(id) = &frame.pane {
            let view: Option<AnyView> = match self.contents.get(id) {
                Some(PaneContent::Browser(browser)) => {
                    let browser = browser.clone();
                    let covered = frame.moving;
                    if self.frozen_browsers.contains(id) != covered {
                        browser.update(cx, |browser, cx| browser.freeze(covered, cx));
                        if covered {
                            self.frozen_browsers.insert(id.clone());
                        } else {
                            self.frozen_browsers.remove(id);
                        }
                    }
                    if !covered {
                        drawn_browsers.insert(id.clone());
                    }
                    Some(browser.into())
                }
                Some(PaneContent::Note(note)) => Some(note.clone().into()),
                Some(PaneContent::Files(explorer)) => Some(explorer.clone().into()),
                Some(PaneContent::Launcher(launcher)) => Some(launcher.clone().into()),
                Some(PaneContent::Epub(reader)) => Some(reader.clone().into()),
                Some(PaneContent::Books(books)) => Some(books.clone().into()),
                Some(PaneContent::Pdf(pdf)) => Some(pdf.clone().into()),
                Some(PaneContent::Code(code)) => Some(code.clone().into()),
                Some(PaneContent::Terminal(terminal)) => Some(terminal.clone().into()),
                Some(PaneContent::Tool(tool)) => Some(tool.view()),
                Some(PaneContent::Organize(view)) => Some(view.view()),
                Some(PaneContent::Feeds(view)) => Some(view.clone().into()),
                Some(PaneContent::Chat(view)) => Some(view.clone().into()),
                Some(PaneContent::Piano(view)) => Some(view.clone().into()),
                Some(PaneContent::Missing | PaneContent::Unavailable) | None => None,
            };
            if let Some(view) = view {
                layer = layer.child(view.cached(style));
            }
        }
        if !self.zen.on {
            return layer.into_any_element();
        }
        // The pointer, wherever it is: the page under the corner keeps
        // every event (capture-phase listeners only watch).
        let workspace = cx.entity().downgrade();
        let hovered = self.zen.hovered.clone();
        layer = layer.child(
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    let (moved, moved_hovered) = (workspace.clone(), hovered.clone());
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        let inside = corner_hovered(Some(event.position), event.pressed_button.is_some(), window.viewport_size(), moved_hovered.get());
                        if phase == DispatchPhase::Capture && inside != moved_hovered.get() {
                            let _ = moved.update(cx, |this, cx| this.zen_corner(inside, cx));
                        }
                    });
                    let (left, left_hovered) = (workspace.clone(), hovered.clone());
                    window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && left_hovered.get() {
                            let _ = left.update(cx, |this, cx| this.zen_corner(false, cx));
                        }
                    });
                },
            )
            .absolute()
            .size_0(),
        );
        let opacity = self.zen.corner.value();
        if opacity > 0. {
            let colors = appearance::colors(cx);
            let button = div()
                .id("zen-exit")
                .absolute()
                .top(px(BUTTON_INSET))
                .right(px(BUTTON_INSET))
                .size(px(BUTTON))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .bg(colors[Var::Pane])
                .border_1()
                .border_color(colors[Var::ControlBorder])
                .shadow_md()
                .opacity(opacity)
                .hover(|s| s.bg(pal.hover))
                .child(icons::icon("minimize-2", icons::PANE, pal.muted))
                .tooltip(|window, cx| gpui_kit::component::tooltip::Tooltip::new("Exit Zen mode (⌃⌘Z)").build(window, cx))
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    log::debug!("workspace: Zen mode's exit button pressed");
                    cx.stop_propagation()
                })
                .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                    log::debug!("workspace: Zen mode's exit button clicked ({:?})", event.standard_click());
                    if event.standard_click() {
                        this.set_zen_mode(false, cx);
                    }
                }));
            // Over the page (deferred draws go above native surfaces).
            layer = layer.child(deferred(button).with_priority(2));
        }
        layer.into_any_element()
    }

    /// Zen mode for checks: on, its progress (0–1), whether it's settled,
    /// the pane it shows and the exit button's opacity.
    pub fn zen_for_check(&self) -> (bool, f32, bool, Option<String>, f32) {
        (self.zen.on, self.zen.progress.position / FULL, self.zen.progress.settled(), self.zen.shown.clone(), self.zen.corner.value())
    }

    /// Where Zen mode last drew its pane, for checks.
    pub fn zen_rect_for_check(&self) -> Option<Bounds<Pixels>> {
        self.zen.drawn
    }

    /// The arrangement as drawn outside Zen mode (groups' rectangles, the
    /// active tab, the maximized group), for checks that it comes back.
    pub fn arrangement_for_check(&self) -> String {
        format!("{:?}; active {:?}; maximized {:?}", self.group_targets(), self.active_pane(), self.maximized)
    }
}

/// Whether the pointer (`None`: outside the window) is in the corner that
/// shows the exit button: within `CORNER` of the window's top-right
/// corner, or `CORNER_KEEP` once it shows. A press dragged there (a
/// selection in the page) doesn't bring it.
fn corner_hovered(position: Option<Point<Pixels>>, pressed: bool, viewport: Size<Pixels>, hovered: bool) -> bool {
    let reach = if hovered { CORNER_KEEP } else { CORNER };
    position.is_some_and(|at| f32::from(at.x) >= f32::from(viewport.width) - reach && f32::from(at.y) <= reach) && (!pressed || hovered)
}

/// The window's close, minimize and zoom buttons.
#[cfg(target_os = "macos")]
mod buttons {
    use objc2::{msg_send, runtime::AnyObject};

    fn all(ns: *mut AnyObject) -> [*mut AnyObject; 3] {
        // SAFETY: a live NSWindow on the main thread; AppKit returns the
        // window's own buttons (or nil).
        [0usize, 1, 2].map(|kind| unsafe { msg_send![ns, standardWindowButton: kind] })
    }

    /// Each button's hidden state and alpha.
    pub fn read(ns: *mut AnyObject) -> [(bool, f64); 3] {
        all(ns).map(|button| {
            if button.is_null() {
                return (true, 1.);
            }
            // SAFETY: as above.
            unsafe {
                let hidden: bool = msg_send![button, isHidden];
                let alpha: f64 = msg_send![button, alphaValue];
                (hidden, alpha)
            }
        })
    }

    /// Shows the buttons that were shown, at `shown` (0–1) of their alpha;
    /// hidden at 0.
    pub fn show(ns: *mut AnyObject, saved: &[(bool, f64); 3], shown: f32) {
        for (button, (hidden, alpha)) in all(ns).into_iter().zip(saved) {
            if button.is_null() || *hidden {
                continue;
            }
            // SAFETY: as above.
            unsafe {
                let gone = shown <= 0.;
                let _: () = msg_send![button, setHidden: gone];
                let _: () = msg_send![button, setAlphaValue: if gone { *alpha } else { alpha * shown as f64 }];
            }
        }
    }

    /// Puts the buttons back as they were found.
    pub fn restore(ns: *mut AnyObject, saved: &[(bool, f64); 3]) {
        for (button, (hidden, alpha)) in all(ns).into_iter().zip(saved) {
            if button.is_null() {
                continue;
            }
            // SAFETY: as above.
            unsafe {
                let _: () = msg_send![button, setAlphaValue: *alpha];
                let _: () = msg_send![button, setHidden: *hidden];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::corner_hovered;
    use gpui_kit::{point, px, size};

    #[test]
    fn the_corner_reveals_within_reach_and_keeps_a_little_further() {
        let viewport = size(px(1400.), px(860.));
        let at = |x: f32, y: f32| Some(point(px(x), px(y)));
        assert!(corner_hovered(at(1380., 20.), false, viewport, false));
        assert!(!corner_hovered(at(1340., 20.), false, viewport, false));
        assert!(corner_hovered(at(1340., 20.), false, viewport, true));
        assert!(!corner_hovered(at(1300., 20.), false, viewport, true));
        assert!(!corner_hovered(at(1380., 100.), false, viewport, false));
        // A press dragged into the corner doesn't reveal it; one there keeps it.
        assert!(!corner_hovered(at(1380., 20.), true, viewport, false));
        assert!(corner_hovered(at(1380., 20.), true, viewport, true));
        assert!(!corner_hovered(None, false, viewport, true));
    }
}
