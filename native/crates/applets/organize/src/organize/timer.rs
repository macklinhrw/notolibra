//! The Timer applet (`src/timer/TimerPane.tsx`, `timer.css`): countdown
//! timers (a typed length or a preset; a card per timer with its ring,
//! Dismiss while it rings, Pause/Resume, Add a minute, Restart and Remove;
//! Clear finished) and the stopwatch (Start/Pause, Lap/Reset, the laps with
//! the fastest and slowest marked; Space and L). The mode is the pane's
//! `mode` state; a dot on the other mode tells of a ringing timer or a
//! running stopwatch.
//!
//! Timers redraw at each second boundary while one runs or rings; the
//! stopwatch's readouts redraw each frame while it runs and shows, as
//! Electron's `useFrameNow`. Timers finish, notify and chime from
//! [`super::service`], with the applet open or not.

use super::clock;
use super::pane::{PaneEvent, patch};
use super::service::Organize;
use ::ui::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use organize::timer::{self as tm, Stopwatch, Timer, TimerStatus, WatchStatus};
use serde_json::{Map, Value};
use std::time::Duration;
use ui::StyledExt as _;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Timer,
    Stopwatch,
}

impl Mode {
    fn read(state: &Map<String, Value>) -> Mode {
        if state.get("mode").and_then(Value::as_str) == Some("stopwatch") { Mode::Stopwatch } else { Mode::Timer }
    }
}

/// A stopwatch readout: the total, or the current lap's split.
pub struct WatchTime {
    organize: Entity<Organize>,
    split: bool,
    size: f32,
    weight: FontWeight,
    color: Option<Hsla>,
    _subscription: Subscription,
}

impl WatchTime {
    fn new(organize: Entity<Organize>, split: bool, size: f32, weight: FontWeight, cx: &mut Context<Self>) -> WatchTime {
        let subscription = cx.observe(&organize, |_, _, cx| cx.notify());
        WatchTime { organize, split, size, weight, color: None, _subscription: subscription }
    }
}

impl Render for WatchTime {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let watch = self.organize.read(cx).stopwatch.clone();
        let now = clock::now_ms();
        if watch.status == WatchStatus::Running {
            window.request_animation_frame();
        }
        let elapsed = tm::elapsed_of(&watch, now);
        let value = if self.split { elapsed - watch.laps.last().copied().unwrap_or(0) } else { elapsed };
        div()
            .text_size(px(self.size))
            .font_weight(self.weight)
            .font_features(::ui::tabular())
            .when_some(self.color, |d, c| d.text_color(c))
            .child(tm::stopwatch_clock(value))
    }
}

pub struct TimerPane {
    organize: Entity<Organize>,
    pub focus_handle: FocusHandle,
    mode: Mode,
    input: Entity<InputState>,
    error: Option<String>,
    big: Entity<WatchTime>,
    lap_split: Entity<WatchTime>,
    lap_total: Entity<WatchTime>,
    ticking: Option<(i64, Task<()>)>,
    width: std::rc::Rc<std::cell::Cell<f32>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PaneEvent> for TimerPane {}

impl TimerPane {
    pub fn new(organize: Entity<Organize>, state: &Map<String, Value>, window: &mut Window, cx: &mut Context<Self>) -> TimerPane {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("5m, 1:30 or 25 laundry"));
        let subscriptions = vec![
            cx.observe(&organize, |_, _, cx| cx.notify()),
            cx.subscribe_in(&input, window, |this: &mut Self, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.error = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                _ => {}
            }),
        ];
        let big = cx.new(|cx| WatchTime::new(organize.clone(), false, 64., FontWeight::LIGHT, cx));
        let lap_split = cx.new(|cx| WatchTime::new(organize.clone(), true, 13., FontWeight::NORMAL, cx));
        let lap_total = cx.new(|cx| WatchTime::new(organize.clone(), false, 13., FontWeight::NORMAL, cx));
        TimerPane {
            organize,
            focus_handle: cx.focus_handle(),
            mode: Mode::read(state),
            input,
            error: None,
            big,
            lap_split,
            lap_total,
            ticking: None,
            width: std::rc::Rc::new(std::cell::Cell::new(600.)),
            _subscriptions: subscriptions,
        }
    }

    pub fn set_state(&mut self, state: &Map<String, Value>, cx: &mut Context<Self>) {
        if state.contains_key("mode") {
            self.mode = Mode::read(state);
            cx.notify();
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        if self.mode == Mode::Timer {
            self.input.update(cx, |input, cx| input.focus(window, cx));
        } else {
            window.focus(&self.focus_handle, cx);
        }
    }

    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.mode != mode {
            self.mode = mode;
            cx.emit(PaneEvent::State(patch("mode", Value::from(if mode == Mode::Stopwatch { "stopwatch" } else { "timer" }))));
            cx.notify();
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        if text.trim().is_empty() {
            self.input.update(cx, |input, cx| input.focus(window, cx));
            return;
        }
        let Some((length, label)) = tm::parse_timer(&text) else {
            self.error = Some("Type a length such as 5, 5m, 1:30, 90s or 1h 20m.".into());
            cx.notify();
            return;
        };
        self.start(length, label, cx);
        self.input.update(cx, |input, cx| input.set_value("", window, cx));
        self.error = None;
        cx.notify();
    }

    fn start(&mut self, length: i64, label: Option<String>, cx: &mut Context<Self>) {
        self.organize.update(cx, |o, cx| {
            o.timers_change(cx, |timers, now| {
                let mut next = vec![tm::start_timer(organize::ledger::uuid(), length, now, label)];
                next.extend(timers.iter().cloned());
                next
            })
        });
    }

    fn change(&mut self, id: &str, edit: impl Fn(&Timer, i64) -> Timer, cx: &mut Context<Self>) {
        let id = id.to_owned();
        self.organize.update(cx, |o, cx| {
            o.timers_change(cx, |timers, now| timers.iter().map(|t| if t.id == id { edit(t, now) } else { t.clone() }).collect())
        });
    }

    fn watch(&mut self, change: impl FnOnce(&Stopwatch, i64) -> Stopwatch, cx: &mut Context<Self>) {
        self.organize.update(cx, |o, cx| o.stopwatch_change(cx, change));
    }

    fn toggle_watch(&mut self, cx: &mut Context<Self>) {
        let running = self.organize.read(cx).stopwatch.status == WatchStatus::Running;
        self.watch(|w, now| if running { tm::pause_watch(w, now) } else { tm::start_watch(w, now) }, cx);
    }

    /// A redraw at the next second boundary while a timer runs or rings.
    fn tick(&mut self, timers: &[Timer], now: i64, cx: &mut Context<Self>) {
        let anchor = timers
            .iter()
            .filter(|t| t.status == TimerStatus::Running)
            .filter_map(|t| t.ends_at)
            .next()
            .or_else(|| timers.iter().any(|t| t.status == TimerStatus::Done).then_some(0));
        let Some(anchor) = anchor else {
            self.ticking = None;
            return;
        };
        let wait = (anchor - now).rem_euclid(1000);
        let at = now + wait;
        if self.ticking.as_ref().is_some_and(|(due, _)| *due == at) {
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(wait as u64 + 5)).await;
            let _ = this.update(cx, |this, cx| {
                this.ticking = None;
                cx.notify();
            });
        });
        self.ticking = Some((at, task));
    }

    pub fn start_for_test(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.set_value(text, window, cx));
        self.submit(window, cx);
    }

    pub fn error_for_test(&self) -> Option<String> {
        self.error.clone()
    }

    pub fn set_mode_for_test(&mut self, stopwatch: bool, cx: &mut Context<Self>) {
        self.set_mode(if stopwatch { Mode::Stopwatch } else { Mode::Timer }, cx);
    }

    pub fn toggle_watch_for_test(&mut self, cx: &mut Context<Self>) {
        self.toggle_watch(cx);
    }

    pub fn lap_for_test(&mut self, cx: &mut Context<Self>) {
        self.watch(tm::lap, cx);
    }

    pub fn dismiss_for_test(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.organize.read(cx).timers.iter().map(|t| t.id.clone()).collect();
        for id in ids {
            self.change(&id, |t, _| Timer { dismissed: true, ..t.clone() }, cx);
        }
    }

    fn render_card(&self, timer: &Timer, now: i64, alerting: bool, narrow: bool, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let left = tm::remaining_of(timer, now);
        let progress = tm::progress_of(timer, now) as f32;
        let status = match timer.status {
            TimerStatus::Running => format!("Ends at {}", clock_label(timer.ends_at.unwrap_or(now))),
            TimerStatus::Paused => "Paused".into(),
            TimerStatus::Done if alerting => "Time’s up".into(),
            TimerStatus::Done => "Finished".into(),
        };
        let muted_time = timer.status == TimerStatus::Paused || (timer.status == TimerStatus::Done && !alerting);
        let arc = if timer.status == TimerStatus::Paused { pal.muted_foreground } else { pal.accent };
        let fraction = if progress < 0.998 { 1. - progress } else { 0. };
        let id = timer.id.clone();
        let time = div()
            .relative()
            .text_size(px(20.))
            .font_features(::ui::tabular())
            .text_color(if alerting {
                pal.accent
            } else if muted_time {
                pal.muted_foreground
            } else {
                pal.foreground
            })
            .child(tm::clock(left));
        let time: AnyElement = if alerting {
            time.with_animation(SharedString::from(format!("pulse-{id}")), Animation::new(Duration::from_secs(1)).repeat(), |d, t| {
                // `timer-pulse`: ease-in-out to .45 at the middle and back.
                let eased = (1. - (t * std::f32::consts::TAU).cos()) / 2.;
                d.opacity(1. - 0.55 * eased)
            })
            .into_any_element()
        } else {
            time.into_any_element()
        };
        let button = |name: &str, icon: &'static str, tip: &'static str| {
            ::ui::Button::new(SharedString::from(format!("timer-{name}-{id}"))).icon(icon).quiet().tooltip(tip)
        };
        let actions = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .flex_wrap()
            .when(narrow, |d| d.w_full().justify_start())
            .when(!narrow, |d| d.justify_end())
            .when(alerting, |d| {
                let id = id.clone();
                d.child(
                    div()
                        .id(SharedString::from(format!("timer-dismiss-{id}")))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .mr(px(4.))
                        .px(px(10.))
                        .py(px(5.))
                        .rounded(px(8.))
                        .bg(pal.primary)
                        .text_color(pal.accent_foreground)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(12.5))
                        .cursor_pointer()
                        .hover(move |s| s.bg(::ui::mix(pal.foreground, pal.primary, 0.88)))
                        .child(::ui::Icon::new("bell-off").size(::ui::IconSize::Sm).color(pal.accent_foreground))
                        .child("Dismiss")
                        .on_click(cx.listener(move |this, _, _, cx| this.change(&id, |t, _| Timer { dismissed: true, ..t.clone() }, cx))),
                )
            })
            .when(timer.status == TimerStatus::Running, |d| {
                let id = id.clone();
                d.child(button("pause", "pause", "Pause").on_click(cx.listener(move |this, _, _, cx| this.change(&id, tm::pause, cx))))
            })
            .when(timer.status == TimerStatus::Paused, |d| {
                let id = id.clone();
                d.child(button("resume", "play", "Resume").on_click(cx.listener(move |this, _, _, cx| this.change(&id, tm::resume, cx))))
            })
            .child({
                let id = id.clone();
                button("add", "plus", "Add a minute").on_click(cx.listener(move |this, _, _, cx| this.change(&id, tm::add_minute, cx)))
            })
            .child({
                let id = id.clone();
                button("restart", "rotate-ccw", if timer.status == TimerStatus::Done { "Start again" } else { "Restart" })
                    .on_click(cx.listener(move |this, _, _, cx| this.change(&id, tm::restart, cx)))
            })
            .child({
                let id = id.clone();
                button("remove", "x", "Remove timer").on_click(cx.listener(move |this, _, _, cx| {
                    let id = id.clone();
                    this.organize
                        .update(cx, |o, cx| o.timers_change(cx, |timers, _| timers.iter().filter(|t| t.id != id).cloned().collect()));
                }))
            });
        div()
            .flex()
            .items_center()
            .when(narrow, |d| d.flex_wrap())
            .gap(px(14.))
            .px(px(12.))
            .py(px(10.))
            .rounded(px(14.))
            .bg(if alerting { ::ui::mix(pal.surface, pal.accent, 0.1) } else { pal.surface })
            .border_1()
            .border_color(if alerting { pal.accent } else { pal.border })
            .child(
                div()
                    .relative()
                    .flex_none()
                    .size(px(88.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .child(::ui::ProgressRing::new(fraction, 88.).inset(4.).stroke(4.).track(pal.border).color(arc)),
                    )
                    .child(time),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).truncate().child(tm::timer_name(timer)))
                    .child(div().text_size(px(12.)).text_color(pal.muted_foreground).child(status)),
            )
            .child(actions)
            .into_any_element()
    }

    fn render_timers(&mut self, pal: ::ui::Colors, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let timers = self.organize.read(cx).timers.clone();
        let now = clock::now_ms();
        self.tick(&timers, now, cx);
        let alerting: Vec<String> = tm::ringing(&timers, now).iter().map(|t| t.id.clone()).collect();
        let text = self.input.read(cx).value().to_string();
        let parsed = if text.trim().is_empty() { None } else { tm::parse_timer(&text) };
        let empty = text.trim().is_empty();
        let hint = match (&self.error, &parsed) {
            (Some(error), _) => error.clone(),
            (None, Some((length, label))) => {
                format!("{}{}", tm::length_label(*length), label.as_ref().map_or(String::new(), |l| format!(" · {l}")))
            }
            (None, None) => "A number on its own is minutes. Words after it name the timer.".into(),
        };
        let narrow = self.width.get() <= 340. + 48.;
        let start = ::ui::Button::new("timer-start")
            .label("Start")
            .icon("play")
            .primary()
            .small()
            .disabled(empty)
            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)));
        let field = ::ui::TextField::new(&self.input).leading_icon("hourglass").xlarge().trailing(start);
        let presets = div().flex().flex_wrap().gap(px(6.)).children(tm::PRESETS.iter().map(|&minutes| {
            ::ui::Chip::new(
                SharedString::from(format!("timer-preset-{minutes}")),
                if minutes == 60 { "1 h".to_owned() } else { format!("{minutes} min") },
            )
            .icon("timer")
            .on_click(cx.listener(move |this, _, _, cx| this.start(minutes as i64 * 60_000, None, cx)))
        }));
        let form = div()
            .w_full()
            .max_w(px(460.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(field)
            .child(
                div()
                    .mx(px(4.))
                    .min_h(px(18.))
                    .text_style(::ui::Type::Small)
                    .text_color(if self.error.is_some() { pal.danger } else { pal.muted_foreground })
                    .child(hint),
            )
            .child(presets);
        let any_done = timers.iter().any(|t| t.status == TimerStatus::Done);
        let list: AnyElement = if timers.is_empty() {
            div()
                .max_w(px(340.))
                .mt(px(12.))
                .text_center()
                .text_color(pal.muted_foreground)
                .child("No timers yet. When one finishes you get a notification and a chime until you dismiss it.")
                .into_any_element()
        } else {
            let cards: Vec<AnyElement> =
                timers.iter().map(|t| self.render_card(t, now, alerting.contains(&t.id), narrow, pal, cx)).collect();
            div()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(22.))
                .child(div().w_full().max_w(px(460.)).flex().flex_col().gap(px(10.)).children(cards))
                .when(any_done, |d| {
                    d.child(::ui::Button::new("timer-clear").label("Clear finished").icon("check-check").ghost().small().on_click(
                        cx.listener(|this, _, _, cx| {
                            this.organize.update(cx, |o, cx| {
                                o.timers_change(cx, |timers, _| timers.iter().filter(|t| t.status != TimerStatus::Done).cloned().collect())
                            });
                        }),
                    ))
                })
                .into_any_element()
        };
        div().w_full().flex().flex_col().items_center().gap(px(22.)).child(form).child(list).into_any_element()
    }

    fn render_stopwatch(&mut self, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        self.ticking = None;
        let watch = self.organize.read(cx).stopwatch.clone();
        let running = watch.status == WatchStatus::Running;
        let rows = tm::lap_rows(&watch, clock::now_ms());
        let reset_disabled = !running && watch.status == WatchStatus::Idle;
        let size = (self.width.get() - 48.).max(0.) * 0.14;
        self.big.update(cx, |big, _| big.size = size.clamp(40., 64.));
        let primary_bg = if running { pal.hover } else { pal.primary };
        let primary_ink = if running { pal.foreground } else { pal.accent_foreground };
        let primary_hover = if running { pal.tool_hover } else { ::ui::mix(pal.foreground, pal.primary, 0.88) };
        let control = |id: &'static str| {
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .gap(px(7.))
                .min_w(px(120.))
                .px(px(18.))
                .py(px(9.))
                .rounded(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(14.))
        };
        let secondary = control("stopwatch-secondary")
            .bg(pal.hover)
            .text_color(pal.foreground)
            .when(reset_disabled, |d| d.opacity(0.45))
            .when(!reset_disabled, |d| d.cursor_pointer().hover(move |s| s.bg(pal.tool_hover)))
            .child(::ui::Icon::new(if running { "flag" } else { "rotate-ccw" }).size_px(px(15.)).color(pal.foreground))
            .child(if running { "Lap" } else { "Reset" })
            .when(!reset_disabled, |d| {
                d.on_click(cx.listener(move |this, _, _, cx| {
                    this.watch(move |w, now| if running { tm::lap(w, now) } else { tm::reset_watch() }, cx)
                }))
            });
        let primary = control("stopwatch-primary")
            .bg(primary_bg)
            .text_color(primary_ink)
            .cursor_pointer()
            .hover(move |s| s.bg(primary_hover))
            .child(::ui::Icon::new(if running { "pause" } else { "play" }).size_px(px(15.)).color(primary_ink))
            .child(if running {
                "Pause"
            } else if watch.status == WatchStatus::Paused {
                "Resume"
            } else {
                "Start"
            })
            .on_click(cx.listener(|this, _, _, cx| this.toggle_watch(cx)));
        let laps = (!rows.is_empty()).then(|| {
            div().w_full().border_t_1().border_color(pal.border).children(rows.iter().map(|row| {
                let mark = if row.fastest {
                    Some(("Fastest", pal.success))
                } else if row.slowest {
                    Some(("Slowest", pal.danger))
                } else {
                    None
                };
                let split_color = mark.map_or(pal.foreground, |(_, c)| c);
                let split: AnyElement = if row.current {
                    self.lap_split.update(cx, |w, _| w.color = Some(split_color));
                    self.lap_split.clone().into_any_element()
                } else {
                    div().font_features(::ui::tabular()).text_color(split_color).child(tm::stopwatch_clock(row.split)).into_any_element()
                };
                let total: AnyElement = if row.current {
                    self.lap_total.update(cx, |w, _| w.color = Some(pal.muted_foreground));
                    self.lap_total.clone().into_any_element()
                } else {
                    div()
                        .font_features(::ui::tabular())
                        .text_color(pal.muted_foreground)
                        .child(tm::stopwatch_clock(row.total))
                        .into_any_element()
                };
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(18.))
                    .px(px(4.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(pal.border)
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_baseline()
                            .gap(px(8.))
                            .text_color(pal.muted_foreground)
                            .child(format!("Lap {}", row.number))
                            .children(mark.map(|(text, color)| div().text_size(px(11.)).text_color(color).child(text))),
                    )
                    .child(split)
                    .child(total)
            }))
        });
        div()
            .w_full()
            .max_w(px(460.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(22.))
            .child(div().mt(px(12.)).line_height(relative(1.)).child(self.big.clone()))
            .child(div().flex().gap(px(12.)).child(secondary).child(primary))
            .children(laps)
            .into_any_element()
    }
}

/// `toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })`.
fn clock_label(ms: i64) -> String {
    let hm = organize::time::local_hm(ms, clock::zone());
    organize::format::time_label(&hm)
}

/// The pane's draws, for verification runs.
pub static PANE_DRAWS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl Render for TimerPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        PANE_DRAWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let pal = *::ui::colors(cx);
        let organize = self.organize.read(cx);
        let now = clock::now_ms();
        let alerting = !tm::ringing(&organize.timers, now).is_empty();
        let watch_running = organize.stopwatch.status == WatchStatus::Running;
        let mode = self.mode;
        let mode_button = |id: &'static str, this: Mode, icon: &'static str, label: &'static str, dot: Option<Hsla>| {
            let active = mode == this;
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(12.))
                // A button's 1 px (transparent) border.
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .py(px(5.))
                .rounded(px(7.))
                .text_size(px(12.5))
                .text_color(if active { pal.foreground } else { pal.muted_foreground })
                .when(active, |d| d.bg(pal.surface).font_weight(FontWeight::SEMIBOLD).shadow_sm())
                .when(!active, |d| d.cursor_pointer().hover(move |s| s.bg(pal.hover).text_color(pal.hover_foreground)))
                .child(::ui::Icon::new(icon).size(::ui::IconSize::Sm).color(if active { pal.foreground } else { pal.muted_foreground }))
                .child(label)
                .children(dot.filter(|_| !active).map(|c| div().size(px(7.)).rounded_full().bg(c)))
        };
        let modes = div()
            .flex()
            .gap(px(2.))
            .p(px(3.))
            .rounded(px(9.))
            .bg(pal.hover.opacity(0.6))
            .child(
                mode_button("timer-mode-timer", Mode::Timer, "hourglass", "Timer", alerting.then_some(pal.accent))
                    .on_click(cx.listener(|this, _, _, cx| this.set_mode(Mode::Timer, cx))),
            )
            .child(
                mode_button("timer-mode-stopwatch", Mode::Stopwatch, "timer", "Stopwatch", watch_running.then_some(pal.success))
                    .on_click(cx.listener(|this, _, _, cx| this.set_mode(Mode::Stopwatch, cx))),
            );
        let body = if mode == Mode::Timer { self.render_timers(pal, window, cx) } else { self.render_stopwatch(pal, cx) };
        let width = self.width.clone();
        let id = cx.entity_id();
        let measure = canvas(
            move |bounds, _, cx| {
                let w = f32::from(bounds.size.width);
                if (w - width.get()).abs() > 0.5 {
                    width.set(w);
                    cx.notify(id);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        div()
            .id("timer-pane")
            .key_context("TimerPane")
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .overflow_y_scroll()
            .bg(pal.document)
            .text_color(pal.foreground)
            .font_family(::ui::FONT)
            .text_size(px(13.))
            .line_height(relative(1.5))
            .child(measure)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if this.mode == Mode::Stopwatch && !this.focus_handle.contains_focused(window, cx) {
                        window.focus(&this.focus_handle, cx);
                    }
                }),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                // Space starts and pauses, L records a lap (not while typing).
                if this.mode != Mode::Stopwatch || !this.focus_handle.is_focused(window) || event.keystroke.modifiers.modified() {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "space" => {
                        cx.stop_propagation();
                        this.toggle_watch(cx);
                    }
                    "l" if this.organize.read(cx).stopwatch.status == WatchStatus::Running => {
                        cx.stop_propagation();
                        this.watch(tm::lap, cx);
                    }
                    _ => {}
                }
            }))
            .child(div().flex().flex_col().items_center().gap(px(22.)).px(px(24.)).py(px(32.)).child(modes).child(body))
    }
}
