//! The two badges on ribbon buttons, each its own small view so that what
//! they count redraws them alone, and only when the number changes:
//!
//! - [`PomodoroBadge`] (`PomodoroRibbonButton`, `.pomodoro-badge`): the
//!   minutes left while a session runs or is paused, on `--accent` for
//!   focus, `--green` for breaks, `--muted` paused. It follows the Organize
//!   state but redraws only when the phase, the status or the whole minutes
//!   change, with one timer per minute (`useNow(…, 60_000)`), never per second.
//! - [`BellBadge`] (`NotificationBell`, `.notification-badge`): unread
//!   arrivals on `--danger`, `9+` past nine; it redraws when the count
//!   changes and wakes when the next item is due.

use crate::organize::clock;
use crate::organize::service::{Organize, pomodoro_settings};
use gpui_kit::*;
use note_model::palette::Var;
use organize::pomodoro::{self as pomo, Status};

/// Follows the vault's Organize state (another one when another vault opens).
fn follow<V: 'static>(observed: &mut Option<(EntityId, Subscription)>, cx: &mut Context<V>, changed: fn(&mut V, &mut Context<V>)) -> Option<Entity<Organize>> {
    let organize = Organize::current(cx)?;
    if observed.as_ref().is_none_or(|(id, _)| *id != organize.entity_id()) {
        let subscription = cx.observe(&organize, move |this, _, cx| changed(this, cx));
        *observed = Some((organize.entity_id(), subscription));
    }
    Some(organize)
}

/// What the Pomodoro badge shows: the phase, the status and whole minutes
/// left (`Math.ceil(left / 60_000)`), with the countdown's end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shown {
    phase: pomo::Phase,
    status: Status,
    minutes: i64,
    ends_at: Option<i64>,
}

fn pomodoro_shown(cx: &App) -> Option<Shown> {
    let organize = Organize::current(cx)?;
    let organize = organize.read(cx);
    let state = &organize.pomodoro;
    if state.status == Status::Idle {
        return None;
    }
    let settings = pomodoro_settings(&organize.settings);
    let left = pomo::remaining_of(state, &settings, clock::now_ms());
    Some(Shown { phase: state.phase, status: state.status, minutes: (left + 59_999) / 60_000, ends_at: (state.status == Status::Running).then_some(state.ends_at).flatten() })
}

/// The Pomodoro button's muted tooltip line.
pub fn pomodoro_hint(cx: &App) -> String {
    match pomodoro_shown(cx) {
        None => "Focus in timed sessions with breaks".into(),
        Some(shown) => format!("{} · {}{} min left", shown.phase.name(), if shown.status == Status::Paused { "paused, " } else { "" }, shown.minutes),
    }
}

pub struct PomodoroBadge {
    shown: Option<Shown>,
    observed: Option<(EntityId, Subscription)>,
    ticking: Option<(std::time::Instant, Task<()>)>,
    /// Draws, for verification runs.
    pub draws: usize,
}

impl PomodoroBadge {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut this = PomodoroBadge { shown: None, observed: None, ticking: None, draws: 0 };
        this.shown = pomodoro_shown(cx);
        follow(&mut this.observed, cx, Self::changed);
        this
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        let shown = pomodoro_shown(cx);
        if shown != self.shown {
            self.shown = shown;
            cx.notify();
        }
    }

    /// One wake-up when the whole minutes left next change.
    fn tick(&mut self, cx: &mut Context<Self>) {
        let Some(ends) = self.shown.and_then(|s| s.ends_at) else {
            self.ticking = None;
            return;
        };
        let left = ends - clock::now_ms();
        let wait = match left.rem_euclid(60_000) {
            0 => 60_000,
            rest => rest,
        };
        // Kept while it would wake within a quarter second of when it should
        // (a clock that jumped, after sleep say, schedules it again).
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(wait.max(0) as u64);
        if self.ticking.as_ref().is_some_and(|(at, _)| (*at).max(deadline).duration_since((*at).min(deadline)) < std::time::Duration::from_millis(250)) {
            return;
        }
        log::debug!("ribbon: Pomodoro badge wakes in {wait} ms");
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(wait.max(0) as u64 + 5)).await;
            let _ = this.update(cx, |this, cx| {
                log::debug!("ribbon: Pomodoro badge woke");
                this.ticking = None;
                this.changed(cx);
                this.tick(cx);
            });
        });
        self.ticking = Some((deadline, task));
    }

    pub fn minutes_for_test(&self) -> Option<i64> {
        self.shown.map(|s| s.minutes)
    }
}

impl Render for PomodoroBadge {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draws += 1;
        follow(&mut self.observed, cx, Self::changed);
        self.shown = pomodoro_shown(cx);
        self.tick(cx);
        let Some(shown) = self.shown else { return div().into_any_element() };
        let c = crate::appearance::colors(cx);
        let tone = match (shown.status, shown.phase) {
            (Status::Paused, _) => c[Var::Muted],
            (_, pomo::Phase::Focus) => c[Var::Accent],
            _ => c[Var::Green],
        };
        badge(shown.minutes.to_string(), tone, c[Var::Sidebar], 3.).into_any_element()
    }
}

/// `.pomodoro-badge` / `.notification-badge`: top 1px, right 0, 15px high,
/// 10px bold on the sidebar colour.
fn badge(text: String, background: Hsla, color: Hsla, padding: f32) -> Div {
    div()
        .absolute()
        .top(px(1.))
        .right_0()
        .min_w(px(15.))
        .h(px(15.))
        .px(px(padding))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .bg(background)
        .text_color(color)
        .text_size(px(10.))
        .line_height(px(15.))
        .font_weight(FontWeight::BOLD)
        .font_family(".SystemUIFont")
        .child(text)
}

/// Unread arrivals, as the bell counts them.
pub fn unread(cx: &mut App) -> usize {
    Organize::current(cx).map_or(0, |organize| organize.update(cx, |o, _| o.notification_view().arrived.iter().filter(|a| a.unread).count()))
}

pub struct BellBadge {
    pub unread: usize,
    observed: Option<(EntityId, Subscription)>,
    waking: Option<(i64, Task<()>)>,
    pub draws: usize,
}

impl BellBadge {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut this = BellBadge { unread: 0, observed: None, waking: None, draws: 0 };
        follow(&mut this.observed, cx, Self::changed);
        this.unread = unread(cx);
        this
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        let count = unread(cx);
        if count != self.unread {
            self.unread = count;
            cx.notify();
        }
        self.wake(cx);
    }

    /// Counts again when the next item comes due.
    fn wake(&mut self, cx: &mut Context<Self>) {
        let Some(organize) = Organize::current(cx) else { return };
        let next = organize.update(cx, |o, _| o.notification_view().next);
        let Some(next) = next else {
            self.waking = None;
            return;
        };
        if self.waking.as_ref().is_some_and(|(at, _)| *at == next) {
            return;
        }
        let wait = (next - clock::now_ms()).max(0) as u64 + 50;
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(wait.min(3_600_000))).await;
            let _ = this.update(cx, |this, cx| {
                this.waking = None;
                this.changed(cx);
            });
        });
        self.waking = Some((next, task));
    }
}

impl Render for BellBadge {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draws += 1;
        follow(&mut self.observed, cx, Self::changed);
        self.unread = unread(cx);
        self.wake(cx);
        if self.unread == 0 {
            return div().into_any_element();
        }
        let c = crate::appearance::colors(cx);
        badge(if self.unread > 9 { "9+".into() } else { self.unread.to_string() }, c[Var::Danger], c[Var::Sidebar], 4.).into_any_element()
    }
}
