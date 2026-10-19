//! The Pomodoro applet (`src/pomodoro/PomodoroPane.tsx`, `pomodoro.css`):
//! the profile menu, the phases, the dial with the time left, the round
//! dots, Reset / Start·Pause·Resume / Skip, the linked task with its
//! picker, and Today (the sessions, the total, Open today's log, the week).
//!
//! Only the dial redraws each second, and only while a phase runs and the
//! applet is on screen; the rest redraws when the timer's state changes.

use super::clock;
use super::pane::PaneEvent;
use super::service::Organize;
use super::ui::{self, Pal, UI_FONT};
use crate::icons;
use crate::workspace::LinkOptions;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use organize::format::{day_label, duration_label, long_day, narrow_weekday, time_label};
use organize::pomodoro::{self as pomo, Phase, Status, TimerState};
use std::rc::Rc;

/// The tone of a phase: focus takes the accent, breaks the green.
fn tone(phase: Phase, pal: Pal) -> (Hsla, Hsla, Hsla) {
    match phase {
        Phase::Focus => (pal.accent, pal.button, pal.accent_ink),
        _ => (pal.green, pal.green, pal.window),
    }
}

/// The dial: the ring and the time left, redrawn each second while running.
pub struct Dial {
    organize: Entity<Organize>,
    size: f32,
    ticking: Option<Task<()>>,
    _subscription: Subscription,
}

impl Dial {
    pub fn new(organize: Entity<Organize>, size: f32, cx: &mut Context<Self>) -> Dial {
        let subscription = cx.observe(&organize, |this: &mut Dial, organize, cx| {
            let running = organize.read(cx).pomodoro.status == Status::Running;
            if running != this.ticking.is_some() {
                this.schedule(cx);
            }
            cx.notify();
        });
        let mut dial = Dial { organize, size, ticking: None, _subscription: subscription };
        dial.schedule(cx);
        dial
    }

    /// Ticks at each second boundary of the countdown while running.
    fn schedule(&mut self, cx: &mut Context<Self>) {
        let state = self.organize.read(cx).pomodoro.clone();
        if state.status != Status::Running {
            self.ticking = None;
            return;
        }
        self.ticking = Some(cx.spawn(async move |this, cx| {
            loop {
                let ends = state.ends_at.unwrap_or(0);
                let wait = (ends - clock::now_ms()).rem_euclid(1000);
                cx.background_executor().timer(std::time::Duration::from_millis(if wait == 0 { 1000 } else { wait as u64 + 5 })).await;
                if this.update(cx, |dial, cx| if dial.organize.read(cx).pomodoro_shown() { cx.notify() }).is_err() {
                    break;
                }
            }
        }));
    }
}

/// The dial's draws, for verification runs (one a second while running).
pub static DIAL_DRAWS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl Render for Dial {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        DIAL_DRAWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let pal = Pal::new(cx);
        let organize = self.organize.read(cx);
        let state = organize.pomodoro.clone();
        let config = organize.pomodoro_settings();
        let now = clock::now_ms();
        let progress = pomo::progress_of(&state, &config, now) as f32;
        let left = pomo::clock(pomo::remaining_of(&state, &config, now));
        let status = if state.status == Status::Paused { "Paused".to_owned() } else if state.waiting { format!("Up next: {}", state.phase.name()) } else { state.phase.name().to_owned() };
        let (color, _, _) = tone(state.phase, pal);
        let size = self.size;
        div()
            .relative()
            .size(px(size))
            .flex_none()
            .child(ui::ring(size, 8., 6., progress, pal.border, color))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(4.))
                    .child(div().text_size(px(52.)).font_weight(FontWeight::LIGHT).line_height(px(52.)).child(left))
                    .child(div().text_size(px(13.)).text_color(pal.muted).child(status)),
            )
    }
}

enum Popup {
    Profiles(Point<Pixels>),
    Picker(Point<Pixels>),
}

pub struct PomodoroPane {
    organize: Entity<Organize>,
    pub focus_handle: FocusHandle,
    dial: Entity<Dial>,
    popup: Option<Popup>,
    search: Entity<InputState>,
    error: Option<String>,
    width: Rc<std::cell::Cell<f32>>,
    profile_bounds: Rc<std::cell::Cell<Bounds<Pixels>>>,
    task_bounds: Rc<std::cell::Cell<Bounds<Pixels>>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PaneEvent> for PomodoroPane {}

impl PomodoroPane {
    pub fn new(organize: Entity<Organize>, window: &mut Window, cx: &mut Context<Self>) -> PomodoroPane {
        let dial = cx.new(|cx| Dial::new(organize.clone(), 232., cx));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search tasks"));
        let subscriptions = vec![
            cx.observe(&organize, |_, _, cx| cx.notify()),
            cx.subscribe_in(&search, window, |this: &mut Self, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => {
                    if let Some(first) = this.candidates(cx).into_iter().next() {
                        this.link(&first.task, cx);
                    }
                }
                _ => {}
            }),
        ];
        PomodoroPane { organize, focus_handle: cx.focus_handle(), dial, popup: None, search, error: None, width: Rc::new(std::cell::Cell::new(600.)), profile_bounds: Rc::default(), task_bounds: Rc::default(), _subscriptions: subscriptions }
    }

    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        self.organize.update(cx, |o, cx| o.pomodoro_change(cx, |state, settings, now| if state.status == Status::Running { pomo::pause(state, now) } else { pomo::start(state, settings, now) }));
    }

    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.organize.update(cx, |o, cx| o.pomodoro_change(cx, |state, _, _| pomo::reset(state)));
    }

    pub fn skip(&mut self, cx: &mut Context<Self>) {
        self.organize.update(cx, |o, cx| o.pomodoro_change(cx, |state, settings, now| pomo::skip(state, settings, now)));
    }

    pub fn select(&mut self, phase: Phase, cx: &mut Context<Self>) {
        self.organize.update(cx, |o, cx| o.pomodoro_change(cx, |state, _, _| pomo::select(state, phase)));
    }

    fn link(&mut self, task: &organize::document::TaskEntry, cx: &mut Context<Self>) {
        let linked = pomo::LinkedTask::of(task);
        self.organize.update(cx, |o, cx| o.pomodoro_change(cx, |state, _, _| pomo::link(state, Some(linked))));
        self.popup = None;
        cx.notify();
    }

    fn candidates(&self, cx: &mut Context<Self>) -> Vec<pomo::Candidate> {
        let query = self.search.read(cx).value().to_string();
        let organize = self.organize.clone();
        let (tasks, ledger) = organize.update(cx, |o, _| (o.index.tasks.clone(), o.ledger()));
        pomo::focus_candidates(&tasks, ledger.as_ref(), &clock::today(), &clock::clock_time(), &query, 60)
    }

    fn choose_profile(&mut self, id: &str, cx: &mut Context<Self>) {
        self.popup = None;
        if let Err(error) = crate::appearance::save("pomodoroProfile", note_model::settings::SettingValue::Text(id.to_owned()), cx) {
            self.error = Some(error);
        }
        cx.notify();
    }

    pub fn choose_profile_for_test(&mut self, id: &str, cx: &mut Context<Self>) {
        self.choose_profile(id, cx);
    }

    pub fn link_for_test(&mut self, title: &str, cx: &mut Context<Self>) {
        let task = self.organize.read(cx).index.tasks.iter().find(|t| organize::task::display_title(&t.title) == title).cloned();
        if let Some(task) = task {
            self.link(&task, cx);
        }
    }

    pub fn complete_linked_for_test(&mut self, cx: &mut Context<Self>) {
        self.complete_linked(cx);
    }

    fn complete_linked(&mut self, cx: &mut Context<Self>) {
        let Some(linked) = self.organize.read(cx).pomodoro.task.clone() else { return };
        let Some(task) = self.organize.read(cx).index.find(&linked.reference()) else { return };
        self.error = None;
        let reference = task.reference();
        if let Err(error) = self.organize.update(cx, |o, cx| o.act(true, cx, |a| a.toggle(&reference, None).map(|_| ()))) {
            self.error = Some(error);
        }
        cx.notify();
    }

    fn render_picker(&mut self, at: Point<Pixels>, pal: Pal, cx: &mut Context<Self>) -> AnyElement {
        let today = clock::today();
        let list = self.candidates(cx);
        let index = self.organize.read(cx).index.clone();
        let any_open = index.tasks.iter().any(|t| !t.completed);
        let rows: Vec<AnyElement> = list
            .into_iter()
            .map(|candidate| {
                let task = candidate.task.clone();
                let project = index.project(&task.path).map(|p| if p.inbox { "Inbox".to_owned() } else { p.name.clone() }).unwrap_or_default();
                let when = candidate.date.as_ref().map(|d| format!("{}{}", day_label(d, &today), candidate.time.as_ref().map_or(String::new(), |t| format!(" {}", time_label(t)))));
                let small = [when, Some(project)].into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
                div()
                    .id(SharedString::from(format!("pick-{}", task.key())))
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.list_hover).text_color(pal.list_hover_text))
                    .child(div().truncate().child(ui::task_text(SharedString::from(format!("pick-title-{}", task.key())), &organize::task::display_title(&task.title), pal, None)))
                    .child(div().text_size(px(11.5)).text_color(pal.muted).child(small))
                    .on_click(cx.listener(move |this, _, _, cx| this.link(&task, cx)))
                    .into_any_element()
            })
            .collect();
        let empty = rows.is_empty();
        let weak = cx.entity().downgrade();
        ui::anchored_popover(
            at,
            ui::popover(pal)
                .w(px(340.))
                .max_h(px(440.))
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(div().m(px(8.)).px(px(9.)).py(px(4.)).bg(pal.window).border_1().border_color(pal.border).rounded(px(6.)).child(Input::new(&self.search).appearance(false).with_size(Size::XSmall).text_size(px(13.))))
                .child(
                    div()
                        .id("picker-list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px(px(4.))
                        .pb(px(6.))
                        .flex()
                        .flex_col()
                        .when(empty, |d| d.child(div().py(px(14.)).px(px(8.)).text_center().text_size(px(12.5)).text_color(pal.muted).child(if any_open { "No matching tasks." } else { "No open tasks. Add some in Tasks." })))
                        .children(rows),
                ),
            move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.popup = None;
                    cx.notify();
                });
            },
        )
        .into_any_element()
    }

    fn render_profiles(&mut self, at: Point<Pixels>, pal: Pal, cx: &mut Context<Self>) -> AnyElement {
        let settings = crate::appearance::settings(cx).clone();
        let current = settings.pomodoro_profiles.iter().find(|p| p.id == settings.pomodoro_profile).or(settings.pomodoro_profiles.first()).map(|p| p.id.clone()).unwrap_or_default();
        let rows: Vec<AnyElement> = settings
            .pomodoro_profiles
            .iter()
            .map(|profile| {
                let id = profile.id.clone();
                let active = profile.id == current;
                div()
                    .id(SharedString::from(format!("profile-{}", profile.id)))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.hover).text_color(pal.hover_text))
                    .child(div().w(px(14.)).flex_none().when(active, |d| d.child(icons::icon("check", 14., pal.accent))))
                    .child(div().flex_1().min_w_0().truncate().child(profile.name.clone()))
                    .child(div().flex_none().text_size(px(11.5)).text_color(pal.muted).child(format!("{} · {} · {} min", profile.focus, profile.short, profile.long)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !active {
                            this.choose_profile(&id, cx);
                        } else {
                            this.popup = None;
                            cx.notify();
                        }
                    }))
                    .into_any_element()
            })
            .collect();
        let weak = cx.entity().downgrade();
        ui::anchored_popover(
            at,
            ui::popover(pal)
                .w(px(260.))
                .p(px(6.))
                .flex()
                .flex_col()
                .gap(px(1.))
                .children(rows)
                .child(ui::button("profiles-edit", pal).self_start().mt(px(2.)).mx(px(8.)).mb(px(4.)).px_0().py(px(2.)).text_size(px(12.)).text_color(pal.accent).hover(|s| s.bg(gpui_kit::transparent_black())).child("Edit profiles…").on_click(cx.listener(|this, _, _, cx| {
                    this.popup = None;
                    cx.emit(PaneEvent::Settings("pomodoro"));
                }))),
            move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.popup = None;
                    cx.notify();
                });
            },
        )
        .into_any_element()
    }

    fn render_today(&mut self, pal: Pal, cx: &mut Context<Self>) -> AnyElement {
        let today = clock::today();
        let organize = self.organize.read(cx);
        let logging = organize.settings.pomodoro_log;
        let days = organize.focus_history(cx, &today);
        let current = days.last().cloned();
        let most = days.iter().map(|d| d.minutes).max().unwrap_or(0).max(1);
        let mut body = div().flex().flex_col().gap(px(10.));
        if !logging {
            body = body.child(div().text_size(px(12.5)).line_height(relative(1.45)).text_color(pal.muted).child("Focus sessions aren’t logged. Turn on Keep a focus log in Settings → Pomodoro."));
        } else {
            let sessions = current.as_ref().map(|d| d.sessions.clone()).unwrap_or_default();
            if sessions.is_empty() {
                body = body.child(div().text_size(px(12.5)).line_height(relative(1.45)).text_color(pal.muted).child("Finished focus sessions are written to a note for each day in your Pomodoro folder."));
            } else {
                body = body.child(div().flex().flex_col().children(sessions.iter().map(|s| {
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(10.))
                        .py(px(4.))
                        .child(div().flex_none().w(px(64.)).text_color(pal.muted).child(time_label(&s.start)))
                        .child(div().flex_1().min_w_0().truncate().child(if s.title.is_empty() { "Focus".to_owned() } else { s.title.clone() }))
                        .child(div().flex_none().text_size(px(12.)).text_color(pal.muted).child(format!("{} min", s.minutes)))
                })));
                let path = current.as_ref().map(|d| d.path.clone()).unwrap_or_default();
                body = body.child(ui::button("pomodoro-open-log", pal).self_start().px_0().py(px(2.)).text_size(px(12.)).text_color(pal.accent).hover(|s| s.bg(gpui_kit::transparent_black())).child("Open today’s log").on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(PaneEvent::Open { path: path.clone(), offset: None, options: LinkOptions { keep: true, ..LinkOptions::default() } });
                })));
            }
            let count = days.len();
            body = body.child(div().flex().gap(px(6.)).mt(px(4.)).children(days.iter().enumerate().map(|(i, day)| {
                let last = i + 1 == count;
                let share = day.minutes as f32 / most as f32;
                div()
                    .id(SharedString::from(format!("week-{}", day.day)))
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.))
                    .tooltip(ui::tip(format!("{} · {}", long_day(&day.day), duration_label(day.minutes))))
                    .child(div().w_full().max_w(px(26.)).h(px(44.)).rounded(px(4.)).bg(pal.hover).overflow_hidden().flex().flex_col().justify_end().child(div().w_full().h(px(44. * share)).bg(ui::fade(pal.accent, 0.7))))
                    .child(div().text_size(px(11.)).text_color(if last { pal.text } else { pal.muted }).when(last, |d| d.font_weight(FontWeight::SEMIBOLD)).child(narrow_weekday(&day.day)))
            })));
        }
        let summary = current.filter(|d| !d.sessions.is_empty() && logging).map(|d| format!("{} {} · {}", d.sessions.len(), if d.sessions.len() == 1 { "session" } else { "sessions" }, duration_label(d.minutes)));
        div()
            .w_full()
            .max_w(px(380.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(div().flex().items_baseline().gap(px(10.)).child(div().flex_1().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child("Today")).children(summary.map(|s| div().text_size(px(12.)).text_color(pal.muted).child(s))))
            .child(body)
            .into_any_element()
    }
}

/// The pane's draws, for verification runs (none while idle).
pub static PANE_DRAWS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl Render for PomodoroPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        PANE_DRAWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let pal = Pal::new(cx);
        let organize = self.organize.read(cx);
        let state: TimerState = organize.pomodoro.clone();
        let config = organize.pomodoro_settings();
        let settings = organize.settings.clone();
        let index = organize.index.clone();
        let (color, fill, ink) = tone(state.phase, pal);
        let current = settings.pomodoro_profiles.iter().find(|p| p.id == settings.pomodoro_profile).or(settings.pomodoro_profiles.first()).cloned();
        let lengths = current.as_ref().map_or(String::new(), |p| format!("{}/{}/{}", p.focus, p.short, p.long));
        let profile_bounds = self.profile_bounds.clone();
        let profile = div()
            .id("pomodoro-profile")
            .relative()
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(10.))
            .pr(px(8.))
            .py(px(4.))
            .rounded(px(14.))
            .text_size(px(12.5))
            .cursor_pointer()
            .hover(move |s| s.bg(pal.hover))
            .child(ui::measure(profile_bounds))
            .child(current.as_ref().map_or(String::new(), |p| p.name.clone()))
            .child(div().text_size(px(11.5)).text_color(pal.muted).child(lengths))
            .child(icons::icon("chevron-down", 13., pal.muted))
            .on_click(cx.listener(|this, _, _, cx| {
                let b = this.profile_bounds.get();
                this.popup = Some(Popup::Profiles(point(b.center().x - px(130.), b.bottom() + px(4.))));
                cx.notify();
            }));
        let running = state.status == Status::Running;
        let phases = div().flex().gap(px(2.)).p(px(3.)).rounded(px(9.)).bg(ui::fade(pal.hover, 0.6)).children(Phase::ALL.into_iter().map(|phase| {
            let active = state.phase == phase;
            let disabled = running && !active;
            div()
                .id(SharedString::from(format!("phase-{}", phase.id())))
                .px(px(12.))
                // A button's 1 px (transparent) border.
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .py(px(5.))
                .rounded(px(7.))
                .text_size(px(12.5))
                .text_color(if active { pal.text } else { pal.muted })
                .when(active, |d| d.bg(pal.pane).font_weight(FontWeight::SEMIBOLD).shadow_sm())
                .when(disabled, |d| d.opacity(0.5).tooltip(ui::tip("Pause or reset to change phase")))
                .when(!disabled && !active, |d| d.cursor_pointer().hover(move |s| s.bg(pal.hover).text_color(pal.hover_text)))
                .child(phase.name())
                .when(!disabled, |d| d.on_click(cx.listener(move |this, _, _, cx| this.select(phase, cx))))
        }));
        let every = config.every as usize;
        let done = (state.round as usize).min(every);
        let rounds = div().flex().gap(px(7.)).children((0..every).map(|i| {
            let color = if i < done { pal.accent } else if i == done && state.phase == Phase::Focus && state.status != Status::Idle { ui::mix(pal.accent, 0.45, pal.border) } else { pal.border };
            div().size(px(8.)).rounded_full().bg(color)
        }));
        let reset_disabled = state.status == Status::Idle && !state.waiting;
        let next = if state.phase == Phase::Focus { if state.round + 1 >= config.every { "long break" } else { "short break" } } else { "focus" };
        let (label, icon) = match state.status {
            Status::Running => ("Pause", "pause"),
            Status::Paused => ("Resume", "play"),
            Status::Idle => ("Start", "play"),
        };
        let controls = div()
            .flex()
            .items_center()
            .gap(px(14.))
            .child(ui::icon_button("pomodoro-reset", "rotate-ccw", 34., 16., pal).rounded_full().when(reset_disabled, |d| d.opacity(0.5)).tooltip(ui::tip("Reset")).on_click(cx.listener(move |this, _, _, cx| if !reset_disabled { this.reset(cx) })))
            .child(
                div()
                    .id("pomodoro-primary")
                    .min_w(px(132.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .px(px(18.))
                    .py(px(9.))
                    .rounded(px(20.))
                    .bg(fill)
                    .text_color(ink)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(14.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(ui::mix(fill, 0.88, pal.text)))
                    .child(icons::icon(icon, 16., ink))
                    .child(label)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle(cx))),
            )
            .child(ui::icon_button("pomodoro-skip", "skip-forward", 34., 16., pal).rounded_full().tooltip(ui::tip(format!("Skip to {next}"))).on_click(cx.listener(|this, _, _, cx| this.skip(cx))));
        let task_bounds = self.task_bounds.clone();
        let linked = state.task.clone();
        let found = linked.as_ref().and_then(|l| index.find(&l.reference()));
        let task: AnyElement = match &linked {
            Some(linked) => {
                let completed = found.as_ref().is_some_and(|t| t.completed);
                let title = found.as_ref().map_or_else(|| linked.title.clone(), |t| organize::task::display_title(&t.title));
                let mark: AnyElement = match &found {
                    Some(task) => ui::checkbox("pomodoro-task-check", task.completed, task.priority, 18., pal).tooltip(ui::tip(format!("{} {}", if task.completed { "Reopen" } else { "Complete" }, linked.title))).on_click(cx.listener(|this, _, _, cx| this.complete_linked(cx))).into_any_element(),
                    None => icons::icon("list-todo", 16., pal.muted).into_any_element(),
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pl(px(12.))
                    .pr(px(6.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .bg(pal.hover)
                    .child(mark)
                    .child(
                        div()
                            .id("pomodoro-task-title")
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .px(px(4.))
                            .py(px(2.))
                            .rounded(px(6.))
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .cursor_pointer()
                            .when(completed, |d| d.text_color(pal.muted).line_through())
                            .tooltip(ui::tip("Change task"))
                            .child(ui::measure(task_bounds))
                            .child(title)
                            .on_click(cx.listener(|this, _, window, cx| {
                                let b = this.task_bounds.get();
                                this.popup = Some(Popup::Picker(point(b.center().x - px(170.), b.bottom() + px(4.))));
                                this.search.update(cx, |s, cx| {
                                    s.set_value("", window, cx);
                                    s.focus(window, cx);
                                });
                                cx.notify();
                            })),
                    )
                    .child(ui::icon_button("pomodoro-task-remove", "x", 26., 16., pal).tooltip(ui::tip("Remove task")).on_click(cx.listener(|this, _, _, cx| this.organize.update(cx, |o, cx| o.pomodoro_change(cx, |state, _, _| pomo::link(state, None))))))
                    .into_any_element()
            }
            None => div()
                .id("pomodoro-choose")
                .relative()
                .self_center()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(10.))
                .py(px(7.))
                .rounded(px(6.))
                .text_color(pal.muted)
                .cursor_pointer()
                .hover(move |s| s.bg(pal.hover).text_color(pal.hover_text))
                .child(ui::measure(task_bounds))
                .child(icons::icon("list-todo", 15., pal.muted))
                .child("Choose a task")
                .on_click(cx.listener(|this, _, window, cx| {
                    let b = this.task_bounds.get();
                    this.popup = Some(Popup::Picker(point(b.center().x - px(170.), b.bottom() + px(4.))));
                    this.search.update(cx, |s, cx| {
                        s.set_value("", window, cx);
                        s.focus(window, cx);
                    });
                    cx.notify();
                }))
                .into_any_element(),
        };
        let main = div()
            .w_full()
            .max_w(px(380.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(18.))
            .child(profile)
            .child(phases)
            .child(self.dial.clone())
            .child(rounds)
            .child(controls)
            .child(div().w_full().flex().flex_col().gap(px(6.)).child(task).children(self.error.clone().map(|e| div().text_center().text_size(px(12.)).text_color(pal.danger).child(e))));
        let wide = self.width.get() >= 720.;
        let today = self.render_today(pal, cx);
        let popup = match self.popup {
            Some(Popup::Profiles(at)) => Some(self.render_profiles(at, pal, cx)),
            Some(Popup::Picker(at)) => Some(self.render_picker(at, pal, cx)),
            None => None,
        };
        let width = self.width.clone();
        let id = cx.entity_id();
        let measure = canvas(
            move |bounds, _, cx| {
                let before = width.get() >= 720.;
                width.set(f32::from(bounds.size.width));
                if before != (width.get() >= 720.) {
                    cx.notify(id);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let _ = (window, color);
        div()
            .id("pomodoro-pane")
            .key_context("PomodoroPane")
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .overflow_y_scroll()
            .bg(pal.note_surface)
            .text_color(pal.text)
            .font_family(UI_FONT)
            .text_size(px(13.))
            .line_height(relative(1.5))
            .child(measure)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                if !this.focus_handle.contains_focused(window, cx) {
                    window.focus(&this.focus_handle, cx);
                }
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.focus_handle.is_focused(window) && event.keystroke.key == "space" && !event.keystroke.modifiers.modified() {
                    cx.stop_propagation();
                    this.toggle(cx);
                }
            }))
            .child(ui::icon_button("pomodoro-settings", "settings-2", 30., 16., pal).absolute().top(px(10.)).right(px(10.)).tooltip(ui::tip("Pomodoro settings")).on_click(cx.listener(|_, _, _, cx| cx.emit(PaneEvent::Settings("pomodoro")))))
            .child(if wide {
                div().flex().justify_center().items_start().gap(px(40.)).pt(px(56.)).px(px(24.)).pb(px(32.)).child(div().flex_1().min_w_0().flex().justify_center().child(main)).child(div().w(px(320.)).min_w(px(260.)).pt(px(4.)).child(today)).into_any_element()
            } else {
                div().flex().flex_col().items_center().gap(px(28.)).pt(px(36.)).px(px(24.)).pb(px(32.)).child(main).child(div().w_full().max_w(px(380.)).pt(px(18.)).border_t_1().border_color(pal.border).child(today)).into_any_element()
            })
            .children(popup)
    }
}
