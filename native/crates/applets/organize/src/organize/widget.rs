//! The floating Pomodoro timer (`PomodoroWidget.tsx`): while a session runs
//! (or waits for Start between phases) and Settings → Pomodoro → Floating
//! timer is on, a pill over the workspace shows the ring, the time left, the
//! task or phase, and Pause/Start, Skip and Minimize. It steps aside while a
//! Pomodoro pane is on screen. A click opens the applet.
//!
//! - **Dragging** follows the pointer 1:1 from where it was pressed (the grab
//!   offset), once it has moved 3 px; a press that doesn't move is a click.
//!   The move and the release are taken at the window (capture phase), so a
//!   release anywhere ends it; so does a move with no button held (a release
//!   the window never saw, over a page's native surface or outside the
//!   window), the window losing focus, and Escape.
//! - **Minimized** (the native app's own; Electron's widget has none): a
//!   small pill of the ring and the time; a click restores it.
//! - The place (from the window's right and bottom, as Electron keeps it)
//!   and whether it's minimized are kept app-wide in the support folder's
//!   `organize/widget.json`; the pill stays inside the window when the
//!   window shrinks.
//!
//! A root plugin over each window, so it floats above every pane. It redraws
//! each second while it shows a running countdown, and on each pointer move
//! while dragged; gpui-fast copies the workspace from the last frame then,
//! as nothing it drew changed.

use super::clock;
use super::service::{Organize, OrganizeEvent};
use gpui_kit::base::{Root, RootPlugin};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use organize::pomodoro::{self as pomo, Status};
use serde_json::json;
use std::cell::Cell;
use std::rc::Rc;

const MARGIN: f32 = 8.;
/// How far a press moves before it is a drag rather than a click.
const DRAG_THRESHOLD: f32 = 3.;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Place {
    pub right: f32,
    pub bottom: f32,
    pub minimized: bool,
}

impl Default for Place {
    fn default() -> Self {
        Place { right: 20., bottom: 20., minimized: false }
    }
}

fn place_file() -> Option<std::path::PathBuf> {
    super::service::support().map(|dir| dir.join("organize").join("widget.json"))
}

/// The place saved last (what a new window, or the next launch, starts from).
pub fn saved_place() -> Place {
    let read = || -> Option<Place> {
        let value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(place_file()?).ok()?).ok()?;
        Some(Place {
            right: value.get("right")?.as_f64()? as f32,
            bottom: value.get("bottom")?.as_f64()? as f32,
            minimized: value.get("minimized").and_then(serde_json::Value::as_bool).unwrap_or(false),
        })
    };
    read().filter(|p| p.right.is_finite() && p.bottom.is_finite()).unwrap_or_default()
}

/// A press on the pill: where, and where inside the pill.
#[derive(Clone, Copy)]
struct Press {
    from: Point<Pixels>,
    grab: Point<Pixels>,
    dragging: bool,
}

pub struct PomodoroWidget {
    place: Place,
    press: Option<Press>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    ticking: Option<(i64, Task<()>)>,
    observed: Option<(EntityId, Subscription)>,
    _subscriptions: Vec<Subscription>,
}

impl RootPlugin for PomodoroWidget {}

/// Mounts the floating timer over every window.
pub fn register(cx: &mut App) {
    Root::register_plugin(cx, |window, cx| {
        cx.observe_global::<crate::appearance::Appearance>(|_: &mut PomodoroWidget, cx| cx.notify()).detach();
        // A drag ends when the window stops being the active one.
        let activation = cx.observe_window_activation(window, |this: &mut PomodoroWidget, window, cx| {
            if !window.is_window_active() {
                this.end_press(false, cx);
            }
        });
        // Escape, in any window, ends a drag (the window's key listeners only
        // see keys on the focused path, which the floating timer is not on).
        let escape = cx.observe_keystrokes(|this: &mut PomodoroWidget, event, _, cx| {
            if event.keystroke.key == "escape" {
                this.end_press(false, cx);
            }
        });
        PomodoroWidget {
            place: saved_place(),
            press: None,
            bounds: Rc::default(),
            ticking: None,
            observed: None,
            _subscriptions: vec![activation, escape],
        }
    });
}

/// Draws and frame costs, for verification runs.
pub static DRAWS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl PomodoroWidget {
    /// Follows the vault's Organize state (a new one when another vault opens).
    fn follow(&mut self, cx: &mut Context<Self>) -> Option<Entity<Organize>> {
        let organize = Organize::current(cx)?;
        if self.observed.as_ref().is_none_or(|(id, _)| *id != organize.entity_id()) {
            let subscription = cx.observe(&organize, |_, _, cx| cx.notify());
            self.observed = Some((organize.entity_id(), subscription));
        }
        Some(organize)
    }

    /// A redraw at each second of a running countdown, only while shown.
    fn tick(&mut self, ends: Option<i64>, cx: &mut Context<Self>) {
        let Some(ends) = ends else {
            self.ticking = None;
            return;
        };
        if self.ticking.as_ref().is_some_and(|(at, _)| *at == ends) {
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            let wait = (ends - clock::now_ms()).rem_euclid(1000);
            cx.background_executor().timer(std::time::Duration::from_millis(wait as u64 + 5)).await;
            let _ = this.update(cx, |this, cx| {
                this.ticking = None;
                cx.notify();
            });
        });
        self.ticking = Some((ends, task));
    }

    fn save(&self) {
        let Some(file) = place_file() else { return };
        let value = json!({ "right": self.place.right, "bottom": self.place.bottom, "minimized": self.place.minimized });
        if let Err(error) = super::notes::write_file(&file, &value.to_string()) {
            log::warn!("organize: widget place: {error}");
        }
    }

    fn set_minimized(&mut self, minimized: bool, cx: &mut Context<Self>) {
        if self.place.minimized != minimized {
            self.place.minimized = minimized;
            self.save();
            cx.notify();
        }
    }

    /// The pointer moved while pressed: a drag once past the threshold, the
    /// pill's corner kept at the grab offset from the pointer.
    fn pointer_moved(&mut self, event: &MouseMoveEvent, window: &Window, cx: &mut Context<Self>) {
        let Some(press) = &mut self.press else { return };
        // A release this window never saw.
        if event.pressed_button != Some(MouseButton::Left) {
            self.end_press(false, cx);
            return;
        }
        let moved = event.position - press.from;
        if !press.dragging && f32::from(moved.x).hypot(f32::from(moved.y)) < DRAG_THRESHOLD {
            return;
        }
        press.dragging = true;
        let grab = press.grab;
        let viewport = window.viewport_size();
        let size = self.bounds.get().size;
        let left = f32::from(event.position.x - grab.x);
        let top = f32::from(event.position.y - grab.y);
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        let max_left = (f32::from(viewport.width) - width - MARGIN).max(MARGIN);
        let max_top = (f32::from(viewport.height) - height - MARGIN).max(MARGIN);
        let (left, top) = (left.clamp(MARGIN, max_left), top.clamp(MARGIN, max_top));
        self.place.right = f32::from(viewport.width) - left - width;
        self.place.bottom = f32::from(viewport.height) - top - height;
        cx.stop_propagation();
        cx.notify();
    }

    /// The press ended: a drag saves the place; a click (`clicked`) opens the
    /// applet, or restores the minimized pill.
    fn end_press(&mut self, clicked: bool, cx: &mut Context<Self>) {
        let Some(press) = self.press.take() else { return };
        if press.dragging {
            self.save();
        } else if clicked {
            if self.place.minimized {
                self.set_minimized(false, cx);
            } else if let Some(organize) = Organize::current(cx) {
                organize.update(cx, |_, cx| cx.emit(OrganizeEvent::OpenApplet { kind: "pomodoro", state: serde_json::Map::new() }));
            }
        }
        cx.notify();
    }

    pub fn place_for_test(&self) -> Place {
        self.place
    }

    pub fn bounds_for_test(&self) -> Bounds<Pixels> {
        self.bounds.get()
    }

    pub fn pressed_for_test(&self) -> bool {
        self.press.is_some()
    }
}

/// The window's floating timer, for verification runs.
pub fn widget(window: &Window, cx: &App) -> Option<Entity<PomodoroWidget>> {
    Root::read(window, cx).plugin::<PomodoroWidget>()
}

/// Whether the floating timer shows now (`active` in `PomodoroWidget`).
pub fn active(organize: &Organize) -> bool {
    let state = &organize.pomodoro;
    organize.settings.pomodoro_widget && (state.status != Status::Idle || state.waiting) && !organize.pomodoro_shown()
}

impl Render for PomodoroWidget {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        DRAWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let Some(organize) = self.follow(cx) else { return div().into_any_element() };
        let o = organize.read(cx);
        // Edit layout hides it (`App.tsx`).
        if !active(o) || cx.try_global::<crate::host::LayoutEditing>().is_some_and(|e| e.0) {
            self.ticking = None;
            self.press = None;
            return div().into_any_element();
        }
        let state = o.pomodoro.clone();
        let config = o.pomodoro_settings();
        let now = clock::now_ms();
        let progress = pomo::progress_of(&state, &config, now) as f32;
        let left = pomo::clock(pomo::remaining_of(&state, &config, now));
        self.tick((state.status == Status::Running).then_some(state.ends_at).flatten(), cx);
        let pal = *::ui::colors(cx);
        let tone = if state.phase == pomo::Phase::Focus { pal.accent } else { pal.success };
        let label = state.task.as_ref().map_or_else(|| state.phase.name().to_owned(), |t| t.title.clone());
        let label = match state.status {
            Status::Paused => format!("Paused · {label}"),
            Status::Idle => format!("Up next: {}", state.phase.name()),
            Status::Running => label,
        };
        let viewport = window.viewport_size();
        let size = self.bounds.get().size;
        // Kept inside the window when it shrinks.
        let right = self.place.right.min((f32::from(viewport.width) - f32::from(size.width) - MARGIN).max(MARGIN)).max(MARGIN);
        let bottom = self.place.bottom.min((f32::from(viewport.height) - f32::from(size.height) - MARGIN).max(MARGIN)).max(MARGIN);
        let running = state.status == Status::Running;
        let minimized = self.place.minimized;
        let dragging = self.press.is_some_and(|p| p.dragging);
        let small = |id: &'static str, icon: &'static str, tip: String| {
            div()
                .id(id)
                .size(px(26.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .hover(move |s| s.bg(pal.floating_hover()))
                .child(::ui::Icon::new(icon).color(pal.muted_foreground))
                .tooltip(::ui::tip(tip))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        let start_tip =
            if state.status == Status::Idle { format!("Start {}", state.phase.name().to_lowercase()) } else { "Resume".to_owned() };
        let (organize_toggle, organize_skip) = (organize.clone(), organize.clone());
        let me = cx.entity().downgrade();
        let pill = div()
            .id("pomodoro-widget")
            .max_w(px(340f32.min(f32::from(viewport.width) - 16.)))
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(10.))
            .pr(px(if minimized { 12. } else { 5. }))
            .py(px(5.))
            .when(minimized, |d| d.h(px(36.)))
            .rounded(px(20.))
            // The floating material (docs/design-system.md): its fill and
            // edge, at the floating opacity with a blur beneath, no soft shadow.
            .bg(pal.floating())
            .text_color(pal.foreground)
            .border_1()
            .border_color(pal.floating_edge())
            .font_family(::ui::FONT)
            .text_size(px(13.))
            .line_height(relative(1.5))
            .cursor(if dragging { CursorStyle::ClosedHand } else { CursorStyle::OpenHand })
            .occlude()
            .when(!dragging, |d| {
                d.tooltip(::ui::tip(if minimized { "Show the timer · drag to move" } else { "Open Pomodoro · drag to move" }))
            })
            .child(::ui::measure(self.bounds.clone()))
            .child(::ui::ProgressRing::new(progress, 16.).inset(1.75).stroke(3.5).track(pal.border).color(tone).square_caps())
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .font_features(::ui::tabular())
                    .when(state.status == Status::Paused, |d| d.text_color(pal.muted_foreground))
                    .child(left),
            )
            .when(!minimized, |d| {
                d.child(div().flex_1().min_w_0().max_w(px(180.)).truncate().text_color(pal.muted_foreground).child(label))
                    .child(if running {
                        small("pomodoro-widget-pause", "pause", "Pause".into())
                            .on_click(move |_, _, cx| {
                                organize_toggle.update(cx, |o, cx| o.pomodoro_change(cx, |s, _, now| pomo::pause(s, now)))
                            })
                            .into_any_element()
                    } else {
                        small("pomodoro-widget-start", "play", start_tip)
                            .on_click(move |_, _, cx| {
                                organize_toggle.update(cx, |o, cx| o.pomodoro_change(cx, |s, c, now| pomo::start(s, c, now)))
                            })
                            .into_any_element()
                    })
                    .child(small("pomodoro-widget-skip", "skip-forward", "Skip".into()).on_click(move |_, _, cx| {
                        organize_skip.update(cx, |o, cx| o.pomodoro_change(cx, |s, c, now| pomo::skip(s, c, now)))
                    }))
                    .child(
                        small("pomodoro-widget-minimize", "minus", "Minimize".into())
                            .on_click(cx.listener(|this, _, _, cx| this.set_minimized(true, cx))),
                    )
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let origin = this.bounds.get().origin;
                    this.press = Some(Press { from: event.position, grab: event.position - origin, dragging: false });
                    cx.notify();
                }),
            )
            // A release before the next frame has put the window's listeners
            // in place (a quick click): the pill's own, wherever it lands.
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.end_press(true, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| this.end_press(true, cx)));
        // While pressed, the window's moves and release come here first,
        // wherever the pointer is.
        let listeners = self.press.is_some().then(|| {
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let weak = me.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture {
                            let _ = weak.update(cx, |this, cx| this.pointer_moved(event, window, cx));
                        }
                    });
                    let weak = me.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                            let _ = weak.update(cx, |this, cx| {
                                let dragged = this.press.is_some_and(|p| p.dragging);
                                this.end_press(true, cx);
                                if dragged {
                                    cx.stop_propagation();
                                }
                            });
                        }
                    });
                },
            )
            .absolute()
            .size_0()
        });
        deferred(
            anchored().position(point(px(0.), px(0.))).child(
                div()
                    .w(viewport.width)
                    .h(viewport.height)
                    .child(
                        div()
                            .absolute()
                            .right(px(right))
                            .bottom(px(bottom))
                            .child(::ui::floating(::ui::themed(pal.floating_scope(), pill), px(20.))),
                    )
                    .children(listeners),
            ),
        )
        .with_priority(1)
        .into_any_element()
    }
}
