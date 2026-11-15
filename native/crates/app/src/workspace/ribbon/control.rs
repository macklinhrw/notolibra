//! The control centre (November 10, 2026; docs/product-design.md →
//! "Control centre"): the bell's panel became a shade, after Android's
//! quick settings with iOS's notification stacks, holding what used to take
//! ribbon slots. Beside the bell, on the floating material, top to bottom:
//!
//! - **The date and the time.**
//! - **Toggles**, two columns of pills (an icon in a circle, a name, a
//!   second line; the primary colour when on): Tutor mode (the lesson Add to
//!   chat goes to), Zen mode, Vim mode, Dark pages (Settings → Web pages),
//!   Edit layout, and Minimized, which opens the Minimized tabs list
//!   (`minimized.rs`) and is dimmed with nothing minimized. Second lines
//!   show the registry's shortcut where there is no better state.
//! - **Master volume**, the Audio panel's master slider, its speaker muting all.
//! - **Live rows**: the Pomodoro session (a ring, the time left, the
//!   session, Pause or Resume and Skip; Start when idle), Next up today
//!   (the Schedule's timed tasks and the notes' reminders still to come;
//!   a click opens Schedule), and Now playing (the first source playing,
//!   else the last paused; a click opens the Audio panel), hidden with no
//!   player.
//! - **Notifications** in stacks by source (`bell.rs`).
//!
//! In Vim mode every toggle and live row shows a letter (t z v d l m p n a)
//! and the letter acts; `b` closes it, so `Space b` toggles it from inside.
//! Redraws: the panel follows the workspace, the Organize state and the
//! audio sources by comparing what it shows, and once a minute for the
//! clock; the Pomodoro row is a view of its own that ticks each second only
//! while a session runs and the panel is open.

use super::bell::{BellPanel, tile};
use super::{PaneWorkspace, Popup, Ribbon};
use crate::clock;
use crate::organize::service::{Organize, Revisions, pomodoro_settings};
use gpui_kit::{prelude::FluentBuilder as _, *};
use organize::pomodoro::{self as pomo, Status};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use ui::prelude::*;

/// The panel's width (the mockup's 356 px).
pub const WIDTH: f32 = 356.;
/// Its padding, and the gap between its rows.
const PAD: f32 = 12.;
const GAP: f32 = 8.;

/// What a letter or a click acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Control {
    Tutor,
    Zen,
    Vim,
    Dark,
    Layout,
    Minimized,
    Pomodoro,
    Next,
    Audio,
}

impl Control {
    /// The Vim-mode letter that acts on it.
    pub fn letter(self) -> &'static str {
        match self {
            Control::Tutor => "t",
            Control::Zen => "z",
            Control::Vim => "v",
            Control::Dark => "d",
            Control::Layout => "l",
            Control::Minimized => "m",
            Control::Pomodoro => "p",
            Control::Next => "n",
            Control::Audio => "a",
        }
    }

    pub const ALL: [Control; 9] = [
        Control::Tutor,
        Control::Zen,
        Control::Vim,
        Control::Dark,
        Control::Layout,
        Control::Minimized,
        Control::Pomodoro,
        Control::Next,
        Control::Audio,
    ];

    pub fn from_letter(key: &str) -> Option<Control> {
        Control::ALL.into_iter().find(|c| c.letter() == key)
    }
}

/// Whether the letter hints show: Vim mode.
fn hinting(cx: &App) -> bool {
    crate::keymap::mode(cx) == crate::keymap::Mode::Vim
}

/// A letter hint on a tile's top-right corner, in the link hints' look
/// (`hints::NativeHints::render`): a key cap on the floating material.
fn hint_tag(letter: &'static str, cx: &App) -> Div {
    let c = ui::colors(cx);
    div()
        .absolute()
        .top(px(-5.))
        .right(px(-4.))
        .min_w(px(16.))
        .h(px(16.))
        .px(px(4.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::SM)
        .bg(c.floating())
        .border_1()
        .border_color(c.floating_edge())
        .font_family(ui::MONO)
        .text_size(px(11.))
        .line_height(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c.foreground)
        .child(letter.to_uppercase())
}

/// What the workspace part of the panel shows, to redraw only on a change.
#[derive(Clone, Debug, PartialEq, Eq)]
struct WorkspaceShown {
    zen: bool,
    editing: bool,
    minimized: usize,
}

/// The audio row: the source it names and how many others there are.
#[derive(Clone, Debug, PartialEq)]
struct Playing {
    key: String,
    title: String,
    detail: String,
    icon: &'static str,
    playing: bool,
    more_playing: usize,
    more_paused: usize,
}

/// The first source playing, else the last paused.
fn now_playing(cx: &mut App) -> Option<(Playing, Option<Arc<Vec<u8>>>)> {
    let sources = crate::audio::sources(cx);
    let index = sources.iter().position(|s| s.playing).or(sources.len().checked_sub(1))?;
    let source = &sources[index];
    let others = sources.iter().enumerate().filter(|(i, _)| *i != index);
    let more_playing = others.clone().filter(|(_, s)| s.playing).count();
    let more_paused = others.count() - more_playing;
    Some((
        Playing {
            key: source.key.clone(),
            title: source.title.clone(),
            detail: source.detail.clone(),
            icon: source.kind.icon(),
            playing: source.playing,
            more_playing,
            more_paused,
        },
        source.favicon.clone(),
    ))
}

/// Today's timed tasks and reminders still to come, by time: (`14:00`, title).
fn next_up(organize: &Entity<Organize>, cx: &mut App) -> Vec<(String, String)> {
    let now = clock::now_ms();
    let zone = clock::zone();
    organize.update(cx, |o, _| {
        let today = o.today.clone();
        let at = organize::time::local_hm(now, zone);
        let ledger = o.ledger();
        let mut out: Vec<(String, String)> = organize::occurrences::occurrences_in(&o.index.tasks, ledger.as_ref(), &today, &today)
            .into_iter()
            .filter(|occ| occ.date == today && !occ.done && !occ.skipped && occ.time.as_deref().is_some_and(|t| t >= at.as_str()))
            .map(|occ| (occ.time.clone().unwrap_or_default(), organize::task::display_title(&occ.task.title)))
            .collect();
        for item in organize::notify::reminder_items(&o.reminders, &today, zone) {
            if item.due >= now && organize::time::local_day(item.due, zone) == today {
                out.push((organize::time::local_hm(item.due, zone), item.title.clone()));
            }
        }
        out.sort();
        out.dedup();
        out
    })
}

/// "Tuesday 10 Nov".
fn date_line(today: &str) -> String {
    let Some(day) = note_model::calendar::parse_day(today) else { return today.to_owned() };
    let (_, month, date) = note_model::calendar::parts(day);
    let weekday = note_model::calendar::WEEKDAY_NAMES[note_model::calendar::weekday(day) as usize];
    format!("{weekday} {date} {}", &note_model::calendar::MONTH_NAMES[month as usize - 1][..3])
}

pub struct ControlCentre {
    workspace: WeakEntity<PaneWorkspace>,
    ribbon: WeakEntity<Ribbon>,
    focus: FocusHandle,
    pub bell: Entity<BellPanel>,
    pomodoro: Entity<PomodoroRow>,
    playing: Option<(Playing, Option<Arc<Vec<u8>>>)>,
    shown: Option<WorkspaceShown>,
    revisions: Option<Revisions>,
    next: Vec<(String, String)>,
    /// Where it was drawn last (window coordinates), for checks.
    pub drawn: Rc<Cell<Bounds<Pixels>>>,
    /// Where each toggle and row was drawn, for checks.
    pub spots: std::collections::HashMap<Control, Rc<Cell<Bounds<Pixels>>>>,
    /// Draws, for verification runs.
    pub draws: usize,
    _subscriptions: Vec<Subscription>,
    _poll: Task<()>,
}

impl ControlCentre {
    pub fn new(workspace: WeakEntity<PaneWorkspace>, ribbon: WeakEntity<Ribbon>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let bell = cx.new(|cx| BellPanel::new(workspace.clone(), ribbon.clone(), window, cx));
        let pomodoro = cx.new(|cx| PomodoroRow::new(ribbon.clone(), cx));
        let mut subscriptions = Vec::new();
        if let Some(ws) = workspace.upgrade() {
            subscriptions.push(cx.observe(&ws, |this: &mut ControlCentre, ws, cx| {
                let shown = Self::workspace_shown(&ws, cx);
                if this.shown.as_ref() != Some(&shown) {
                    this.shown = Some(shown);
                    cx.notify();
                }
            }));
        }
        if let Some(organize) = Organize::current(cx) {
            subscriptions.push(cx.observe(&organize, |this: &mut ControlCentre, organize, cx| {
                let revisions = organize.read(cx).revisions;
                let changed = this.revisions.is_none_or(|old| {
                    (old.tasks, old.ledger, old.reminders, old.today, old.settings)
                        != (revisions.tasks, revisions.ledger, revisions.reminders, revisions.today, revisions.settings)
                });
                if changed {
                    this.revisions = Some(revisions);
                    this.next = next_up(&organize, cx);
                    cx.notify();
                }
            }));
        }
        subscriptions.push(cx.observe_global::<crate::host::TutorMode>(|_, cx| cx.notify()));
        subscriptions.push(cx.observe_global::<crate::audio::Revision>(|_, cx| cx.notify()));
        // Sources don't announce themselves: what plays is asked once a
        // second, and the clock and Next up move on at each minute.
        let poll = cx.spawn(async move |this, cx| {
            let mut minute = clock::now_ms() / 60_000;
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let alive = this.update(cx, |this, cx| {
                    let playing = now_playing(cx);
                    let changed = playing.as_ref().map(|p| &p.0) != this.playing.as_ref().map(|p| &p.0);
                    if changed {
                        this.playing = playing;
                    }
                    let now = clock::now_ms() / 60_000;
                    let new_minute = now != minute;
                    if new_minute {
                        minute = now;
                        if let Some(organize) = Organize::current(cx) {
                            this.next = next_up(&organize, cx);
                        }
                    }
                    if changed || new_minute {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        let next = Organize::current(cx).map(|organize| next_up(&organize, cx)).unwrap_or_default();
        let revisions = Organize::current(cx).map(|organize| organize.read(cx).revisions);
        let shown = workspace.upgrade().map(|ws| Self::workspace_shown(&ws, cx));
        ControlCentre {
            workspace,
            ribbon,
            focus: cx.focus_handle(),
            bell,
            pomodoro,
            playing: now_playing(cx),
            shown,
            revisions,
            next,
            drawn: Default::default(),
            spots: Control::ALL.into_iter().map(|c| (c, Rc::default())).collect(),
            draws: 0,
            _subscriptions: subscriptions,
            _poll: poll,
        }
    }

    fn workspace_shown(ws: &Entity<PaneWorkspace>, cx: &App) -> WorkspaceShown {
        let ws = ws.read(cx);
        WorkspaceShown { zen: ws.zen_mode(), editing: ws.editing_layout(), minimized: ws.layout.minimized.len() }
    }

    /// Opening: the bell's part remembers what was new and marks it read.
    pub fn opened(&mut self, cx: &mut Context<Self>) {
        self.bell.update(cx, |bell, cx| bell.opened(cx));
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.ribbon.update(cx, |ribbon, cx| ribbon.close_popup(window, cx));
    }

    /// A toggle, a live row or its letter.
    pub fn act(&mut self, control: Control, window: &mut Window, cx: &mut Context<Self>) {
        log::info!("ribbon: control centre {control:?}");
        match control {
            Control::Tutor => {
                let _ = self.workspace.update(cx, |ws, cx| ws.set_tutor_mode(!crate::host::tutor_mode(cx), cx));
            }
            Control::Zen => {
                let on = self.workspace.upgrade().is_some_and(|ws| ws.read(cx).zen_mode());
                // Zen hides the ribbon: the panel goes with it.
                if !on {
                    self.close(window, cx);
                }
                let _ = self.workspace.update(cx, |ws, cx| ws.set_zen_mode(!on, cx));
            }
            Control::Vim => {
                let next = if hinting(cx) { crate::keymap::Mode::Regular } else { crate::keymap::Mode::Vim };
                crate::keymap::set_mode(next, cx);
            }
            Control::Dark => {
                crate::dark_mode::update(true, |settings| settings.enabled = !settings.enabled);
            }
            Control::Layout => {
                self.close(window, cx);
                let _ = self.workspace.update(cx, |ws, cx| ws.toggle_layout_editor(window, cx));
            }
            Control::Minimized => {
                if self.shown.as_ref().is_some_and(|s| s.minimized > 0) {
                    let _ = self.ribbon.update(cx, |ribbon, cx| ribbon.open_minimized(None, window, cx));
                }
            }
            Control::Pomodoro => self.pomodoro.update(cx, |row, cx| row.toggle(cx)),
            Control::Next => {
                self.close(window, cx);
                let _ = self.workspace.update(cx, |ws, cx| super::run_action(ws, "schedule", window, cx));
            }
            Control::Audio => {
                if self.playing.is_some() {
                    let _ = self.ribbon.update(cx, |ribbon, cx| ribbon.open_audio(None, window, cx));
                }
            }
        }
        cx.notify();
    }

    /// One pill: its letter, icon, name and second line.
    fn toggle(
        &self,
        control: Control,
        icon: &'static str,
        name: &'static str,
        line: String,
        on: bool,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let c = *ui::colors(cx);
        let (fill, hover) = if on { (c.primary, c.primary_hover) } else { (tile(&c), c.floating_hover()) };
        let (ink, sub, circle) = if on {
            (c.primary_foreground, c.primary_foreground.opacity(0.8), c.primary_foreground.opacity(0.2))
        } else {
            (c.foreground, c.muted_foreground, c.foreground.opacity(ui::tint::alpha(&c, 0.07, 0.08)))
        };
        div()
            .id(SharedString::from(format!("control-{}", control.letter())))
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(46.))
            .flex()
            .items_center()
            .gap(px(9.))
            .px(px(9.))
            .rounded(radius::XL)
            .bg(fill)
            .when(enabled, |t| t.cursor_pointer().hover(move |s| s.bg(hover)))
            .when(!enabled, |t| t.opacity(ui::tokens::DISABLED_OPACITY))
            .child(
                div()
                    .flex_none()
                    .size(px(28.))
                    .rounded_full()
                    .bg(circle)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(icon).size(IconSize::Sm).color(if on { c.primary_foreground } else { c.muted_foreground })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().text_style(Type::Small).font_weight(FontWeight::SEMIBOLD).text_color(ink).truncate().child(name))
                    .child(div().text_style(Type::Caption).text_color(sub).truncate().child(line)),
            )
            .when(hinting(cx), |t| t.child(hint_tag(control.letter(), cx)))
            .when_some(self.spots.get(&control).cloned(), |t, spot| t.child(ui::measure(spot)))
            .when(enabled, |t| t.on_click(cx.listener(move |this, _, window, cx| this.act(control, window, cx))))
    }

    /// The second line from the registry's key, else On or Off.
    fn key_or(id: &str, on: bool, cx: &App) -> String {
        if on {
            return "On".to_owned();
        }
        crate::keymap::hint(id, cx).unwrap_or_else(|| "Off".to_owned())
    }

    fn toggles(&self, cx: &mut Context<Self>) -> Div {
        let shown = self.shown.clone().unwrap_or(WorkspaceShown { zen: false, editing: false, minimized: 0 });
        let tutor = crate::host::tutor_mode(cx);
        let lesson = if tutor {
            self.workspace
                .upgrade()
                .and_then(|ws| ws.read(cx).tutor_mode_lesson(cx))
                .map(|lesson| lesson.rsplit('/').next().unwrap_or(&lesson).trim_end_matches(".md").to_owned())
                .unwrap_or_else(|| "No lesson yet".to_owned())
        } else {
            "Off".to_owned()
        };
        let vim = hinting(cx);
        let dark = crate::dark_mode::settings().enabled;
        let minimized =
            self.workspace.upgrade().map_or(0, |ws| ws.read(cx).minimized_entries(cx).iter().map(|e| e.tabs.max(1)).sum::<usize>());
        let tabs = match minimized {
            0 => "None".to_owned(),
            1 => "1 tab".to_owned(),
            n => format!("{n} tabs"),
        };
        let row = |a: Stateful<Div>, b: Stateful<Div>| div().flex().gap(px(GAP)).child(a).child(b);
        div()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .child(row(
                self.toggle(Control::Tutor, "graduation-cap", "Tutor mode", lesson, tutor, true, cx),
                self.toggle(Control::Zen, "scan", "Zen mode", Self::key_or("workspace::ToggleZenMode", shown.zen, cx), shown.zen, true, cx),
            ))
            .child(row(
                self.toggle(Control::Vim, "keyboard", "Vim mode", if vim { "On".to_owned() } else { "Off".to_owned() }, vim, true, cx),
                self.toggle(Control::Dark, "moon", "Dark pages", if dark { "On".to_owned() } else { "Off".to_owned() }, dark, true, cx),
            ))
            .child(row(
                self.toggle(
                    Control::Layout,
                    "layout-dashboard",
                    "Edit layout",
                    Self::key_or("pane::EditLayout", shown.editing, cx),
                    shown.editing,
                    !crate::launcher::busy(cx),
                    cx,
                ),
                self.toggle(Control::Minimized, "eye", "Minimized", tabs, false, minimized > 0, cx),
            ))
    }

    /// The master volume: the speaker mutes everything, the slider sets it.
    fn volume(&self, cx: &mut Context<Self>) -> Div {
        let level = crate::audio::master(cx);
        let tip = if level.muted { "Unmute all" } else { "Mute all" };
        let mute = Button::new("control-master-mute")
            .icon(super::audio::speaker(level))
            .quiet()
            .small()
            .tooltip(tip)
            .accessibility_label(tip)
            .on_click(cx.listener(move |this, _, _, cx| {
                crate::audio::set_muted(&crate::audio::Target::Master, !level.muted, cx);
                let _ = this.ribbon.update(cx, |ribbon, cx| ribbon.audio_changed(cx));
                cx.notify();
            }));
        let c = *ui::colors(cx);
        div().flex().items_center().gap(px(6.)).h(px(36.)).pl(px(4.)).pr(px(10.)).rounded(radius::XL).bg(tile(&c)).child(mute).child(
            div().flex_1().min_w_0().child(super::audio::volume_slider(
                "control-master-volume".into(),
                crate::audio::Target::Master,
                level,
                cx,
            )),
        )
    }

    /// A live row's frame: a tile with its letter, clickable.
    fn live(
        &self,
        control: Control,
        leading: AnyElement,
        title: String,
        line: String,
        trailing: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let c = *ui::colors(cx);
        let hover = c.floating_hover();
        div()
            .id(SharedString::from(format!("control-{}", control.letter())))
            .relative()
            .flex()
            .items_center()
            .gap(px(10.))
            .min_h(px(52.))
            .px(px(10.))
            .py(px(8.))
            .rounded(radius::XL)
            .bg(tile(&c))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(leading)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().text_style(Type::BodyStrong).text_color(c.foreground).truncate().child(title))
                    .child(div().text_style(Type::Caption).text_color(c.muted_foreground).truncate().child(line)),
            )
            .children(trailing)
            .when(hinting(cx), |t| t.child(hint_tag(control.letter(), cx)))
            .when_some(self.spots.get(&control).cloned(), |t, spot| t.child(ui::measure(spot)))
            .on_click(cx.listener(move |this, _, window, cx| this.act(control, window, cx)))
    }

    fn next_row(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = *ui::colors(cx);
        let leading = div()
            .flex_none()
            .size(px(34.))
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new("calendar-clock").color(c.muted_foreground))
            .into_any_element();
        let (title, line) = match self.next.split_first() {
            None => ("Nothing else scheduled today".to_owned(), "Open Schedule".to_owned()),
            Some(((time, title), rest)) => {
                let line = if rest.is_empty() {
                    "Nothing else scheduled today".to_owned()
                } else {
                    format!("Then {}", rest.iter().take(3).map(|(t, title)| format!("{t} {title}")).collect::<Vec<_>>().join(" · "))
                };
                (format!("{time} · {title}"), line)
            }
        };
        let chevron = Icon::new("chevron-right").size(IconSize::Sm).color(c.muted_foreground).into_any_element();
        self.live(Control::Next, leading, title, line, vec![chevron], cx)
    }

    fn audio_row(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let (playing, favicon) = self.playing.clone()?;
        let c = *ui::colors(cx);
        let key = playing.key.clone();
        let leading = match &favicon {
            Some(png) => div()
                .flex_none()
                .size(px(34.))
                .flex()
                .items_center()
                .justify_center()
                .child(img(crate::browsing::page_icon(&format!("audio:{key}"), png)).size(px(16.)))
                .into_any_element(),
            None => div()
                .flex_none()
                .size(px(34.))
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(playing.icon).color(c.muted_foreground))
                .into_any_element(),
        };
        let more = match (playing.more_playing, playing.more_paused) {
            (0, 0) => None,
            (n, 0) => Some(format!("{n} more playing")),
            (0, n) => Some(format!("{n} more paused")),
            (a, b) => Some(format!("{} more", a + b)),
        };
        let state = if playing.playing { None } else { Some("Paused".to_owned()) };
        let line = [(!playing.detail.is_empty()).then(|| playing.detail.clone()), state, more]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        let (icon, tip, control) =
            if playing.playing { ("pause", "Pause", crate::audio::Control::Pause) } else { ("play", "Play", crate::audio::Control::Play) };
        let button =
            Button::new("control-audio-play").icon(icon).secondary().small().tooltip(tip).on_click(cx.listener(move |this, _, _, cx| {
                crate::audio::control(&key, control, cx);
                let _ = this.ribbon.update(cx, |ribbon, cx| ribbon.audio_changed(cx));
                this.playing = now_playing(cx);
                cx.notify();
            }));
        Some(self.live(Control::Audio, leading, playing.title.clone(), line, vec![button.into_any_element()], cx))
    }

    /// The panel's foot in Vim mode: how to open it and that letters act.
    fn foot(&self, cx: &App) -> Option<Div> {
        if !hinting(cx) {
            return None;
        }
        let c = ui::colors(cx);
        let keys = crate::keymap::vim_hint("workspace::ToggleControlCentre", cx);
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.))
                .pt(px(9.))
                .mt(px(2.))
                .border_t_1()
                .border_color(c.floating_edge())
                .text_style(Type::Caption)
                .text_color(c.muted_foreground)
                .when_some(keys, |f, keys| {
                    f.child(div().flex().items_center().gap(px(5.)).child(Kbd::new(keys)).child("opens or closes it"))
                })
                .child("A letter acts")
                .child(div().flex().items_center().gap(px(5.)).child(Kbd::new("Esc")).child("closes")),
        )
    }

    /// The Pomodoro row's view, for checks.
    pub fn pomodoro_row(&self) -> &Entity<PomodoroRow> {
        &self.pomodoro
    }

    pub fn shown_for_test(&self) -> (Vec<(String, String)>, Option<String>) {
        (self.next.clone(), self.playing.as_ref().map(|p| p.0.title.clone()))
    }
}

impl Focusable for ControlCentre {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ControlCentre {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draws += 1;
        let c = *ui::colors(cx);
        let height = (window.viewport_size().height - px(24.)).min(px(820.));
        let now = clock::now_ms();
        let header = div()
            .flex()
            .items_baseline()
            .gap(px(8.))
            .px(px(2.))
            .child(
                div().text_style(Type::Large).font_weight(FontWeight::SEMIBOLD).text_color(c.foreground).child(date_line(&clock::today())),
            )
            .child(
                div()
                    .text_style(Type::Body)
                    .font_features(ui::tabular())
                    .text_color(c.muted_foreground)
                    .child(organize::time::local_hm(now, clock::zone())),
            );
        let body = div()
            .id("control-scroll")
            .flex()
            .flex_col()
            .gap(px(GAP))
            .min_h_0()
            .overflow_y_scroll()
            .p(px(PAD))
            .child(header)
            .child(self.toggles(cx))
            .child(self.volume(cx))
            .child(self.pomodoro.clone())
            .child(self.next_row(cx))
            .children(self.audio_row(cx))
            .child(div().pt(px(6.)).child(self.bell.clone()))
            .children(self.foot(cx));
        div()
            .id("control-centre")
            .key_context("ControlCentre")
            .relative()
            .track_focus(&self.focus)
            // A press elsewhere closes it; the bell's own press toggles it (`activate`).
            // press-outside: the bell is excluded by its bounds and toggles it itself.
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                let on_bell = this
                    .ribbon
                    .upgrade()
                    .is_some_and(|r| r.read(cx).button_bounds("notifications", cx).is_some_and(|b| b.contains(&event.position)));
                if !on_bell {
                    this.close(window, cx);
                }
            }))
            .child(Panel::panel().w(px(WIDTH)).max_h(height).child(body))
            .child(ui::measure(self.drawn.clone()))
    }
}

/// The Pomodoro row, a view of its own: while a session runs it redraws
/// each second (its own time left), and nothing else does.
pub struct PomodoroRow {
    ribbon: WeakEntity<Ribbon>,
    revision: Option<u64>,
    ticking: Option<Task<()>>,
    _observe: Option<Subscription>,
    /// Draws, for verification runs.
    pub draws: usize,
}

impl PomodoroRow {
    fn new(ribbon: WeakEntity<Ribbon>, cx: &mut Context<Self>) -> Self {
        let observe = Organize::current(cx).map(|organize| {
            cx.observe(&organize, |this: &mut PomodoroRow, organize, cx| {
                let revision = organize.read(cx).revisions.pomodoro;
                if this.revision != Some(revision) {
                    this.revision = Some(revision);
                    cx.notify();
                }
            })
        });
        PomodoroRow { ribbon, revision: None, ticking: None, _observe: observe, draws: 0 }
    }

    /// Pause, resume or start (`p`, the row's button).
    fn toggle(&mut self, cx: &mut Context<Self>) {
        if let Some(organize) = Organize::current(cx) {
            organize.update(cx, |o, cx| {
                o.pomodoro_change(cx, |state, settings, now| {
                    if state.status == Status::Running { pomo::pause(state, now) } else { pomo::start(state, settings, now) }
                })
            });
        }
        cx.notify();
    }

    fn skip(&mut self, cx: &mut Context<Self>) {
        if let Some(organize) = Organize::current(cx) {
            organize.update(cx, |o, cx| o.pomodoro_change(cx, |state, settings, now| pomo::skip(state, settings, now)));
        }
        cx.notify();
    }

    /// One wake-up at the next whole second while running.
    fn tick(&mut self, running: Option<i64>, cx: &mut Context<Self>) {
        let Some(ends) = running else {
            self.ticking = None;
            return;
        };
        if self.ticking.is_some() {
            return;
        }
        let wait = match (ends - clock::now_ms()).rem_euclid(1000) {
            0 => 1000,
            rest => rest,
        };
        self.ticking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(wait as u64 + 5)).await;
            let _ = this.update(cx, |this, cx| {
                this.ticking = None;
                cx.notify();
            });
        }));
    }
}

impl Render for PomodoroRow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draws += 1;
        let c = *ui::colors(cx);
        let Some(organize) = Organize::current(cx) else { return div().into_any_element() };
        let (state, settings) = {
            let o = organize.read(cx);
            (o.pomodoro.clone(), pomodoro_settings(&o.settings))
        };
        let now = clock::now_ms();
        self.tick((state.status == Status::Running).then_some(state.ends_at).flatten(), cx);
        let progress = pomo::progress_of(&state, &settings, now) as f32;
        let left = pomo::clock(pomo::remaining_of(&state, &settings, now));
        let color = match (state.status, state.phase) {
            (Status::Paused, _) => c.muted_foreground,
            (_, pomo::Phase::Focus) => c.accent,
            _ => c.success,
        };
        let track = c.foreground.opacity(ui::tint::alpha(&c, 0.12, 0.12));
        let (title, line) = match state.status {
            Status::Idle if state.waiting => (
                format!("Up next: {}", state.phase.name()),
                format!("{} min · Start when you’re ready", pomo::minutes_of(state.phase, &settings)),
            ),
            Status::Idle => ("Pomodoro".to_owned(), format!("{} · {} min", state.phase.name(), pomo::minutes_of(state.phase, &settings))),
            Status::Running => (format!("{} · {left} left", state.phase.name()), String::new()),
            Status::Paused => (format!("{} · paused, {left} left", state.phase.name()), String::new()),
        };
        let line = if state.status == Status::Idle {
            line
        } else {
            let session = match state.phase {
                pomo::Phase::Focus => format!("Session {} of {}", state.round + 1, settings.every.max(1)),
                _ => format!("Break after session {}", state.round.max(1)),
            };
            match &state.task {
                Some(task) => format!("{session} · {}", task.title),
                None => session,
            }
        };
        let running = state.status == Status::Running;
        let (icon, tip) = match state.status {
            Status::Running => ("pause", "Pause"),
            Status::Paused => ("play", "Resume"),
            Status::Idle => ("play", "Start"),
        };
        let toggle = Button::new("control-pomodoro-toggle")
            .icon(icon)
            .secondary()
            .small()
            .tooltip(tip)
            .accessibility_label(tip)
            .on_click(cx.listener(|this, _, _, cx| this.toggle(cx)));
        let skip = (state.status != Status::Idle).then(|| {
            Button::new("control-pomodoro-skip")
                .icon("skip-forward")
                .secondary()
                .small()
                .tooltip("Skip")
                .on_click(cx.listener(|this, _, _, cx| this.skip(cx)))
        });
        let hover = c.floating_hover();
        let ribbon = self.ribbon.clone();
        div()
            .id("control-p")
            .relative()
            .flex()
            .items_center()
            .gap(px(10.))
            .min_h(px(52.))
            .px(px(10.))
            .py(px(8.))
            .rounded(radius::XL)
            .bg(tile(&c))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .tooltip(::ui::tip("Open Pomodoro"))
            .child(
                ProgressRing::new(progress, 34.)
                    .stroke(3.5)
                    .inset(2.)
                    .track(track)
                    .color(color)
                    .when(state.status == Status::Idle, |ring| ring.child(Icon::new("timer").size(IconSize::Sm).color(c.muted_foreground))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_style(Type::BodyStrong)
                            .font_features(ui::tabular())
                            .text_color(if running || state.status == Status::Idle { c.foreground } else { c.muted_foreground })
                            .truncate()
                            .child(title),
                    )
                    .child(div().text_style(Type::Caption).text_color(c.muted_foreground).truncate().child(line)),
            )
            .child(toggle)
            .children(skip)
            .when(hinting(cx), |t| t.child(hint_tag(Control::Pomodoro.letter(), cx)))
            // The row opens the Pomodoro applet (its ribbon button is hidden by default now).
            .on_click(move |_, window, cx| {
                let _ = ribbon.update(cx, |ribbon, cx| {
                    ribbon.close_popup(window, cx);
                    let _ = ribbon.workspace.update(cx, |ws, cx| super::run_action(ws, "pomodoro", window, cx));
                });
            })
            .into_any_element()
    }
}

impl Ribbon {
    /// Opens the control centre beside the bell, or closes it (the bell's
    /// click, its key). With the bell hidden it opens at the ribbon's foot.
    pub fn toggle_control_centre(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.popup, Some(Popup::Bell(..))) {
            self.close_popup(window, cx);
            return;
        }
        if !self.enabled("notifications", cx) {
            return;
        }
        self.close_popup(window, cx);
        self.close_tip(None);
        let anchor = self.anchor(cx);
        let me = cx.entity().downgrade();
        let workspace = self.workspace.clone();
        let panel = cx.new(|cx| ControlCentre::new(workspace, me, window, cx));
        panel.update(cx, |panel, cx| panel.opened(cx));
        window.focus(&panel.focus_handle(cx), cx);
        log::info!("ribbon: control centre");
        self.popup = Some(Popup::Bell(panel, anchor));
        cx.notify();
    }

    /// The bell's bounds, else a point at the ribbon's foot.
    pub(super) fn anchor(&self, cx: &App) -> Bounds<Pixels> {
        self.button_bounds("notifications", cx).unwrap_or_else(|| {
            let ribbon = self.bounds.get();
            Bounds::new(
                point(ribbon.left() + px(super::LEFT), ribbon.bottom() - px(8. + super::ITEM_H)),
                size(px(super::ITEM_W), px(super::ITEM_H)),
            )
        })
    }

    /// The open control centre, for checks.
    pub fn control_for_test(&self) -> Option<Entity<ControlCentre>> {
        match &self.popup {
            Some(Popup::Bell(panel, _)) => Some(panel.clone()),
            _ => None,
        }
    }
}

/// A key while the control centre has focus (the ribbon's keystroke
/// interceptor, before the Vim layer and the bindings): in Vim mode its
/// letters act and `b` closes it, so `Space b` closes it from inside. The
/// panel's context is one of the Vim layer's own-key views, so the layer
/// leaves those letters alone.
pub(super) fn control_key(ribbon: &Entity<Ribbon>, keystroke: &Keystroke, window: &mut Window, cx: &mut App) -> bool {
    let Some(panel) = ribbon.read(cx).control_for_test() else { return false };
    if keystroke.modifiers.modified() || !hinting(cx) || !panel.focus_handle(cx).contains_focused(window, cx) {
        return false;
    }
    if keystroke.key == "b" {
        ribbon.update(cx, |ribbon, cx| ribbon.close_popup(window, cx));
        return true;
    }
    let Some(control) = Control::from_letter(&keystroke.key) else { return false };
    panel.update(cx, |panel, cx| panel.act(control, window, cx));
    true
}
