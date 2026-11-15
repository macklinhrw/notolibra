//! Scheduled chats (docs/native-chat.md, October 28, 2026; T3 Code's
//! Settings → Scheduled tasks, `ScheduledTasksSettings.tsx`, and the thread
//! details' Automations, `ThreadAutomationsPanel.tsx`, at 125b619;
//! behaviour only).
//!
//! **Where.** T3 lists every task in Settings and the tasks bound to a
//! thread in its details panel. Here the list is a dialog opened from the
//! chat list's header (the clock beside New chat): schedules start and
//! feed chats, so they belong with the chats, and Settings → Chat is a
//! column of single rows. A chat's own schedules show in its details card
//! (`details_section`), with T3's switch and Run now; a run's chat is
//! marked in the list.
//!
//! - **The list:** each schedule's name, when it runs ("Weekdays at
//!   09:00"), where (a new chat each run, or the chat's title), next and
//!   last run with its outcome, the last run's chat (a click opens it), a
//!   switch, Run now, Edit and Delete.
//! - **The form:** Name, Prompt, When (T3's "At a time": HH:MM and days;
//!   "Every interval": minutes; "Once": a date and a time, features audit
//!   P2 21), Runs in (a new chat each run, or this
//!   chat), Model and Permissions for new chats (the user's new-chat
//!   defaults to start with), Enabled. T3's third kind, "On webhook", isn't
//!   offered: nothing here can receive a request.

use super::ChatHub;
use ::ui::{InputState, TextareaState};
use chat_model::schedules::{self as sched, CreatedBy, RunStatus, Schedule, ScheduleKind, ScheduleTarget};
use chat_model::{ChatSettings, Millis, ProviderId, RuntimeMode};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::rc::Rc;
use ui::StyledExt as _;

thread_local! {
    static CURRENT: std::cell::RefCell<Option<WeakEntity<SchedulesDialog>>> = const { std::cell::RefCell::new(None) };
}

/// The open dialog, for the checks.
pub fn current() -> Option<Entity<SchedulesDialog>> {
    CURRENT.with(|c| c.borrow().as_ref().and_then(WeakEntity::upgrade))
}

fn now_ms() -> Millis {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as Millis).unwrap_or(0)
}

const WEEKDAYS: [&str; 7] = ["S", "M", "T", "W", "T", "F", "S"];
const WEEKDAY_NAMES: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// Opens the dialog: the list, or with `chat`, also offering it as a target.
pub fn open(
    hub: Entity<ChatHub>,
    chat: Option<(String, String)>,
    opener: Rc<dyn Fn(String, &mut Window, &mut App)>,
    window: &mut Window,
    cx: &mut App,
) {
    let dialog = cx.new(|cx| SchedulesDialog::new(hub, chat, opener, window, cx));
    CURRENT.with(|c| *c.borrow_mut() = Some(dialog.downgrade()));
    let view = dialog.clone();
    ::ui::open_dialog(window, cx, move |_, _| ::ui::Dialog::new("chat-schedules").bare(px(0.)).width(px(600.)).child(view.clone()));
}

struct Form {
    /// The schedule edited; `None`: a new one.
    id: Option<String>,
    title: Entity<InputState>,
    prompt: Entity<TextareaState>,
    at: Entity<InputState>,
    every: Entity<InputState>,
    interval: bool,
    /// Once, on `date` at `at` (features audit P2 21).
    once: bool,
    date: Entity<InputState>,
    weekdays: Vec<u32>,
    in_chat: bool,
    model: usize,
    mode: RuntimeMode,
    enabled: bool,
}

pub struct SchedulesDialog {
    hub: Entity<ChatHub>,
    /// The chat the dialog was opened from (id, title), a target for runs.
    chat: Option<(String, String)>,
    opener: Rc<dyn Fn(String, &mut Window, &mut App)>,
    form: Option<Form>,
    /// The new-chat model choices (Automatic first).
    models: Vec<(Option<(ProviderId, String)>, String)>,
    error: Option<String>,
    focus_handle: FocusHandle,
    _subscription: Subscription,
}

impl Focusable for SchedulesDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl SchedulesDialog {
    fn new(
        hub: Entity<ChatHub>,
        chat: Option<(String, String)>,
        opener: Rc<dyn Fn(String, &mut Window, &mut App)>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let models = super::model_picker::new_chat_choices(cx);
        let subscription = cx.subscribe(&hub, |_, _, _: &super::HubUpdate, cx| cx.notify());
        SchedulesDialog { hub, chat, opener, form: None, models, error: None, focus_handle: cx.focus_handle(), _subscription: subscription }
    }

    pub fn schedules(&self, cx: &mut App) -> Vec<Schedule> {
        self.hub.update(cx, |hub, _| hub.service.schedules())
    }

    /// The form, for a new schedule or `id`'s.
    pub fn edit(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let existing = id.as_ref().and_then(|id| self.hub.update(cx, |hub, _| hub.service.schedule(id)));
        let (title, prompt) = existing.as_ref().map(|s| (s.title.clone(), s.prompt.clone())).unwrap_or_default();
        let tomorrow = (chrono::Local::now() + chrono::Duration::days(1)).format("%Y-%m-%d").to_string();
        let (interval, at, every, weekdays) = match existing.as_ref().map(|s| &s.kind) {
            Some(ScheduleKind::Interval { every_ms }) => (true, "09:00".to_owned(), (every_ms / 60_000).to_string(), Vec::new()),
            Some(ScheduleKind::FixedTime { hour, minute, weekdays }) => {
                (false, format!("{hour:02}:{minute:02}"), "60".to_owned(), weekdays.clone())
            }
            Some(ScheduleKind::Once { at }) => (
                false,
                chrono::TimeZone::timestamp_millis_opt(&chrono::Local, *at)
                    .single()
                    .map(|t| t.format("%H:%M").to_string())
                    .unwrap_or_else(|| "09:00".into()),
                "60".to_owned(),
                Vec::new(),
            ),
            None => (false, "09:00".to_owned(), "60".to_owned(), Vec::new()),
        };
        let (once, date) = match existing.as_ref().map(|s| &s.kind) {
            Some(ScheduleKind::Once { at }) => (
                true,
                chrono::TimeZone::timestamp_millis_opt(&chrono::Local, *at)
                    .single()
                    .map(|t| t.format("%Y-%m-%d").to_string())
                    .unwrap_or(tomorrow),
            ),
            _ => (false, tomorrow),
        };
        let settings = existing.as_ref().map(|s| s.settings.clone());
        let model = settings
            .as_ref()
            .and_then(|s| {
                self.models.iter().position(|(c, _)| c.as_ref().is_some_and(|(p, m)| *p == s.provider() && Some(m) == s.model.as_ref()))
            })
            .unwrap_or(0);
        let form = Form {
            id: existing.as_ref().map(|s| s.id.clone()),
            title: cx.new(|cx| InputState::new(window, cx).placeholder("e.g. Plan my morning").default_value(title)),
            prompt: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(3, 10)
                    .placeholder("What should the agent do each time this runs?")
                    .default_value(prompt)
            }),
            at: cx.new(|cx| InputState::new(window, cx).placeholder("09:00").default_value(at)),
            every: cx.new(|cx| InputState::new(window, cx).placeholder("60").default_value(every)),
            interval,
            once,
            date: cx.new(|cx| InputState::new(window, cx).placeholder("2026-11-05").default_value(date)),
            weekdays,
            in_chat: match existing.as_ref() {
                Some(s) => s.bound_chat().is_some(),
                None => false,
            },
            model,
            mode: settings.map(|s| s.mode).unwrap_or_else(super::model_picker::new_chat_mode),
            enabled: existing.as_ref().is_none_or(|s| s.enabled),
        };
        let focus = form.title.clone();
        self.form = Some(form);
        self.error = None;
        focus.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    /// Fills the open form (the checks type into it for real; this sets the rest).
    pub fn set_form_for_test(&mut self, interval: bool, weekdays: Vec<u32>, in_chat: bool, cx: &mut Context<Self>) {
        if let Some(form) = self.form.as_mut() {
            form.interval = interval;
            form.weekdays = weekdays;
            form.in_chat = in_chat && self.chat.is_some();
        }
        cx.notify();
    }

    /// Chooses Once on `date` (the checks).
    pub fn set_once_for_test(&mut self, date: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = self.form.as_mut() {
            form.once = true;
            form.interval = false;
            let field = form.date.clone();
            field.update(cx, |s, cx| s.set_value(date.to_owned(), window, cx));
        }
        cx.notify();
    }

    /// Types into the open form's prompt and times (the checks; the title is typed for real).
    pub fn fill_for_test(&mut self, prompt: &str, at: &str, every: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = self.form.as_ref() {
            let (p, a, e) = (form.prompt.clone(), form.at.clone(), form.every.clone());
            p.update(cx, |s, cx| s.set_value(prompt.to_owned(), window, cx));
            a.update(cx, |s, cx| s.set_value(at.to_owned(), window, cx));
            e.update(cx, |s, cx| s.set_value(every.to_owned(), window, cx));
        }
        cx.notify();
    }

    fn kind(form: &Form, cx: &App) -> Result<ScheduleKind, String> {
        if form.once {
            let (hour, minute) = sched::parse_time(&form.at.read(cx).value()).ok_or("Run at: a time as HH:MM, like 09:30.")?;
            let at = sched::local_moment(&form.date.read(cx).value(), hour, minute).ok_or("On: a date as YYYY-MM-DD, like 2026-11-05.")?;
            if at <= now_ms() {
                return Err("Run once: a date and time still to come.".into());
            }
            return Ok(ScheduleKind::Once { at });
        }
        if form.interval {
            let minutes: i64 = form.every.read(cx).value().trim().parse().map_err(|_| "Run every: a number of minutes.".to_owned())?;
            if minutes < 1 {
                return Err("Run every: at least 1 minute.".into());
            }
            Ok(ScheduleKind::Interval { every_ms: minutes * 60_000 })
        } else {
            let (hour, minute) = sched::parse_time(&form.at.read(cx).value()).ok_or("Run at: a time as HH:MM, like 09:30.")?;
            Ok(ScheduleKind::FixedTime { hour, minute, weekdays: form.weekdays.clone() })
        }
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.form.as_ref() else { return };
        let kind = match Self::kind(form, cx) {
            Ok(k) => k,
            Err(e) => {
                self.error = Some(e);
                cx.notify();
                return;
            }
        };
        let (provider, model) = match self.models.get(form.model).and_then(|(c, _)| c.clone()) {
            Some((provider, model)) => (provider, Some(model)),
            None => {
                let choice = super::model_picker::new_chat_model();
                (choice.provider, choice.model)
            }
        };
        let target = match (&self.chat, form.in_chat) {
            (Some((id, _)), true) => ScheduleTarget::Chat { id: id.clone() },
            _ => match form.id.as_ref().and_then(|id| self.hub.update(cx, |hub, _| hub.service.schedule(id))).map(|s| s.target) {
                // Editing from another chat keeps the schedule's own chat.
                Some(ScheduleTarget::Chat { id }) if form.in_chat => ScheduleTarget::Chat { id },
                _ => ScheduleTarget::NewChat,
            },
        };
        let now = now_ms();
        let schedule = Schedule {
            id: form.id.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
            title: form.title.read(cx).value().trim().to_owned(),
            prompt: form.prompt.read(cx).value().trim().to_owned(),
            enabled: form.enabled,
            kind,
            target,
            settings: ChatSettings { provider: Some(provider), model, mode: form.mode, ..Default::default() },
            created_by: CreatedBy::default(),
            created_at: now,
            updated_at: now,
            next_run_at: None,
            last_run_at: None,
            last_run_status: RunStatus::Never,
            last_run_error: None,
            last_chat: None,
            run_count: 0,
        };
        let saved = self.hub.update(cx, |hub, cx| {
            let saved = hub.service.save_schedule(schedule, now);
            cx.emit(super::HubUpdate(Rc::new(Default::default())));
            saved
        });
        match saved {
            Ok(_) => {
                self.form = None;
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    pub fn run_now(&mut self, id: &str, cx: &mut Context<Self>) {
        let result = self.hub.update(cx, |hub, cx| match hub.service.run_schedule(id, now_ms(), true) {
            Ok((_, update)) => {
                let update = Rc::new(update);
                hub.watch(&update, cx);
                cx.emit(super::HubUpdate(update));
                Ok(())
            }
            Err(e) => {
                cx.emit(super::HubUpdate(Rc::new(Default::default())));
                Err(e)
            }
        });
        self.error = result.err();
        cx.notify();
    }

    fn set_enabled(&mut self, id: &str, enabled: bool, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            if let Some(schedule) = hub.service.schedule(id) {
                let _ = hub.service.save_schedule(Schedule { enabled, ..schedule }, now_ms());
            }
            cx.emit(super::HubUpdate(Rc::new(Default::default())));
        });
        cx.notify();
    }

    fn delete(&mut self, id: &str, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            hub.service.delete_schedule(id);
            cx.emit(super::HubUpdate(Rc::new(Default::default())));
        });
        cx.notify();
    }

    fn chat_title(&self, id: &str, cx: &App) -> String {
        self.hub.read(cx).service.summaries().into_iter().find(|s| s.id == id).map(|s| s.title).unwrap_or_else(|| "a deleted chat".into())
    }

    fn render_list(&mut self, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let list = self.schedules(cx);
        let now = now_ms();
        let mut rows = div().flex().flex_col().gap(px(2.));
        if list.is_empty() {
            rows = rows.child(div().px(px(4.)).py(px(18.)).text_style(::ui::Type::Body).text_color(pal.muted_foreground).child("No schedules yet. A schedule sends a prompt at a time of day or every so often, into a new chat each run or into one chat. Agents can make them too."));
        }
        for schedule in list {
            rows = rows.child(self.render_row(&schedule, now, pal, cx));
        }
        div()
            .flex()
            .flex_col()
            .child(rows)
            .child(div().pt(px(12.)).text_style(::ui::Type::Caption).text_color(pal.muted_foreground).child("Runs fire only while Notolibra is open. On opening, a run that came due while it was closed runs once if it repeats every so often; one at a time of day more than 10 minutes late is skipped. A provider at its usage limit runs at the reset."))
            .into_any_element()
    }

    fn render_row(&self, s: &Schedule, now: Millis, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let id = s.id.clone();
        let target = match &s.target {
            ScheduleTarget::NewChat => "A new chat each run".to_owned(),
            ScheduleTarget::Chat { id } => format!("In “{}”", self.chat_title(id, cx)),
        };
        let mut when = vec![s.kind.describe()];
        if s.enabled {
            if let Some(next) = s.next_run_at {
                when.push(format!("next {}", sched::when(next, now)));
            }
        } else {
            when.push("paused".into());
        }
        let mut last = Vec::new();
        if let Some(at) = s.last_run_at {
            last.push(format!("Last {} · {}", sched::when(at, now), s.last_run_status.label()));
        } else if s.last_run_status != RunStatus::Never {
            last.push(s.last_run_status.label().to_owned());
        }
        let failed = s.last_run_status == RunStatus::Failed;
        let (toggle, run, edit, delete, open) = (id.clone(), id.clone(), id.clone(), id.clone(), s.last_chat.clone());
        let opener = self.opener.clone();
        div()
            .id(SharedString::from(format!("chat-schedule-{id}")))
            .flex()
            .items_start()
            .gap(px(12.))
            .px(px(10.))
            .py(px(10.))
            .rounded(px(10.))
            .hover(move |d| d.bg(pal.foreground.opacity(0.04)))
            .child(
                div().pt(px(2.)).child(
                    ::ui::Icon::new(if s.kind.describe().starts_with("Every") { "repeat" } else { "calendar-clock" })
                        .size_px(px(16.))
                        .color(pal.muted_foreground),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_style(::ui::Type::Body)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.foreground)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(s.title.clone()),
                    )
                    .child(
                        div()
                            .text_style(::ui::Type::Small)
                            .text_color(pal.muted_foreground)
                            .child(format!("{} · {target}", when.join(" · "))),
                    )
                    .when(!last.is_empty() || s.last_run_error.is_some(), |d| {
                        let mut line = div().flex().items_center().gap(px(6.)).text_style(::ui::Type::Small).text_color(if failed {
                            pal.danger
                        } else {
                            pal.muted_foreground
                        });
                        line = line.child(last.join(" · "));
                        if let Some(chat) = open.clone() {
                            let title = self.chat_title(&chat, cx);
                            line = line.child(
                                div()
                                    .id(SharedString::from(format!("chat-schedule-open-{}", s.id)))
                                    .relative()
                                    .cursor_pointer()
                                    .text_color(pal.primary)
                                    .hover(|d| d.underline())
                                    .child(format!("Open “{title}”"))
                                    .child(super::pane::probe::probe(format!("chat-schedule-open-{}", s.id)))
                                    .on_click(move |_: &ClickEvent, window, cx| {
                                        ::ui::close_dialog(window, cx);
                                        opener(chat.clone(), window, cx);
                                    }),
                            );
                        }
                        let error = s.last_run_error.clone().filter(|_| s.last_run_status != RunStatus::Succeeded);
                        d.child(line).when_some(error, |d, e| {
                            d.child(
                                div().text_style(::ui::Type::Caption).text_color(if failed { pal.danger } else { pal.warning }).child(e),
                            )
                        })
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .flex_none()
                    .child(
                        div()
                            .relative()
                            .child(
                                ::ui::Switch::new(SharedString::from(format!("chat-schedule-on-{id}")))
                                    .checked(s.enabled)
                                    .accessibility_label("Enabled")
                                    .on_change(cx.listener(move |this, on: &bool, _, cx| this.set_enabled(&toggle, *on, cx))),
                            )
                            .child(super::pane::probe::probe(format!("chat-schedule-on-{id}"))),
                    )
                    .child(
                        div()
                            .relative()
                            .child(
                                ::ui::Button::new(SharedString::from(format!("chat-schedule-run-{id}")))
                                    .icon("play")
                                    .ghost()
                                    .small()
                                    .tooltip("Run now")
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.run_now(&run, cx))),
                            )
                            .child(super::pane::probe::probe(format!("chat-schedule-run-{id}"))),
                    )
                    .child(
                        ::ui::Button::new(SharedString::from(format!("chat-schedule-edit-{id}")))
                            .icon("pencil")
                            .ghost()
                            .small()
                            .tooltip("Edit")
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.edit(Some(edit.clone()), window, cx))),
                    )
                    .child(
                        ::ui::Button::new(SharedString::from(format!("chat-schedule-delete-{id}")))
                            .icon("trash")
                            .ghost()
                            .small()
                            .tooltip("Delete")
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.delete(&delete, cx))),
                    ),
            )
            .into_any_element()
    }

    fn render_form(&mut self, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let form = self.form.as_ref().unwrap();
        let label = |text: &'static str| {
            div()
                .w(px(110.))
                .flex_none()
                .pt(px(6.))
                .text_style(::ui::Type::Small)
                .font_weight(FontWeight::MEDIUM)
                .text_color(pal.muted_foreground)
                .child(text)
        };
        let row =
            |l: AnyElement, body: AnyElement| div().flex().items_start().gap(px(12.)).child(l).child(div().flex_1().min_w_0().child(body));
        let when: AnyElement = if form.once {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(::ui::TextField::new(&form.date).w(px(120.)))
                .child(div().text_style(::ui::Type::Small).text_color(pal.muted_foreground).child("at"))
                .child(::ui::TextField::new(&form.at).w(px(80.)))
                .into_any_element()
        } else if form.interval {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(::ui::TextField::new(&form.every).w(px(90.)))
                .child(div().text_style(::ui::Type::Small).text_color(pal.muted_foreground).child("minutes"))
                .into_any_element()
        } else {
            let mut days = div().flex().items_center().gap(px(3.));
            for (day, short) in WEEKDAYS.iter().enumerate() {
                let on = form.weekdays.contains(&(day as u32));
                days = days.child(
                    ::ui::Button::new(SharedString::from(format!("chat-schedule-day-{day}")))
                        .label(*short)
                        .xsmall()
                        .w(px(26.))
                        .when(on, |b| b.primary())
                        .when(!on, |b| b.outline())
                        .tooltip(WEEKDAY_NAMES[day])
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if let Some(form) = this.form.as_mut() {
                                let day = day as u32;
                                if form.weekdays.contains(&day) {
                                    form.weekdays.retain(|d| *d != day);
                                } else {
                                    form.weekdays.push(day);
                                    form.weekdays.sort_unstable();
                                }
                            }
                            cx.notify();
                        })),
                );
            }
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(::ui::TextField::new(&form.at).w(px(80.)))
                .child(div().text_style(::ui::Type::Small).text_color(pal.muted_foreground).child("on"))
                .child(days)
                .child(div().text_style(::ui::Type::Caption).text_color(pal.muted_foreground).child(if form.weekdays.is_empty() {
                    "every day"
                } else {
                    ""
                }))
                .into_any_element()
        };
        let chat_label = self.chat.as_ref().map(|(_, t)| format!("“{}”", t)).unwrap_or_else(|| "This chat".into());
        let targets = ::ui::Segmented::new("chat-schedule-target")
            .segment("A new chat each run")
            .segment(::ui::Segment::new(chat_label).disabled(self.chat.is_none()))
            .selected(if form.in_chat { 1 } else { 0 })
            .on_change(cx.listener(|this, index: &usize, _, cx| {
                if let Some(form) = this.form.as_mut() {
                    form.in_chat = *index == 1;
                }
                cx.notify();
            }));
        let kinds = ::ui::Segmented::new("chat-schedule-kind")
            .segments(["At a time", "Every interval", "Once"])
            .selected(if form.once {
                2
            } else if form.interval {
                1
            } else {
                0
            })
            .on_change(cx.listener(|this, index: &usize, _, cx| {
                if let Some(form) = this.form.as_mut() {
                    form.interval = *index == 1;
                    form.once = *index == 2;
                }
                cx.notify();
            }));
        let model = ::ui::Select::new("chat-schedule-model")
            .options(self.models.iter().map(|(_, l)| l.clone()))
            .selected(Some(form.model))
            .w(px(240.))
            .on_change(cx.listener(|this, index: &usize, _, cx| {
                if let Some(form) = this.form.as_mut() {
                    form.model = *index;
                }
                cx.notify();
            }));
        let modes = ::ui::Select::new("chat-schedule-mode")
            .options(RuntimeMode::ALL.iter().map(|m| m.label()))
            .selected(RuntimeMode::ALL.iter().position(|m| *m == form.mode))
            .w(px(240.))
            .on_change(cx.listener(|this, index: &usize, _, cx| {
                if let Some(form) = this.form.as_mut() {
                    form.mode = RuntimeMode::ALL[*index];
                }
                cx.notify();
            }));
        let enabled = ::ui::Switch::new("chat-schedule-enabled")
            .checked(form.enabled)
            .label("Enabled")
            .description("Disabled schedules stay saved but don't run.")
            .on_change(cx.listener(|this, on: &bool, _, cx| {
                if let Some(form) = this.form.as_mut() {
                    form.enabled = *on;
                }
                cx.notify();
            }));
        let new_chats_only = form.in_chat;
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(row(label("Name").into_any_element(), ::ui::TextField::new(&form.title).into_any_element()))
            .child(row(label("Prompt").into_any_element(), ::ui::TextArea::new(&form.prompt).into_any_element()))
            .child(row(label("When").into_any_element(), div().flex().flex_col().gap(px(8.)).child(kinds).child(when).into_any_element()))
            .child(row(label("Runs in").into_any_element(), targets.into_any_element()))
            .child(row(
                label("Model").into_any_element(),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(model)
                    .when(new_chats_only, |d| {
                        d.child(
                            div()
                                .text_style(::ui::Type::Caption)
                                .text_color(pal.muted_foreground)
                                .child("A run in a chat uses the chat's own model and permissions."),
                        )
                    })
                    .into_any_element(),
            ))
            .child(row(label("Permissions").into_any_element(), modes.into_any_element()))
            .child(div().pl(px(122.)).child(enabled))
            .into_any_element()
    }
}

impl Render for SchedulesDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = *::ui::colors(cx);
        let editing = self.form.is_some();
        let title = match &self.form {
            Some(form) if form.id.is_some() => "Edit schedule",
            Some(_) => "New schedule",
            None => "Scheduled chats",
        };
        let body = if editing { self.render_form(pal, cx) } else { self.render_list(pal, cx) };
        let actions = if editing {
            div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .child(::ui::Button::new("chat-schedule-cancel").label("Cancel").outline().small().on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| {
                        this.form = None;
                        this.error = None;
                        cx.notify();
                    },
                )))
                .child(
                    div()
                        .relative()
                        .child(
                            ::ui::Button::new("chat-schedule-save")
                                .label(if self.form.as_ref().is_some_and(|f| f.id.is_some()) { "Save schedule" } else { "Create schedule" })
                                .primary()
                                .small()
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.save(cx))),
                        )
                        .child(super::pane::probe::probe("chat-schedule-save")),
                )
                .into_any_element()
        } else {
            div()
                .flex()
                .justify_end()
                .child(
                    div()
                        .relative()
                        .child(
                            ::ui::Button::new("chat-schedule-new")
                                .icon("plus")
                                .label("New schedule")
                                .primary()
                                .small()
                                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.edit(None, window, cx))),
                        )
                        .child(super::pane::probe::probe("chat-schedule-new")),
                )
                .into_any_element()
        };
        div()
            .id("chat-schedules-dialog")
            .track_focus(&self.focus_handle)
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(20.))
            .max_h(px(640.))
            .font_family(::ui::FONT)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(::ui::Icon::new("calendar-clock").size_px(px(18.)).color(pal.muted_foreground))
                    .child(div().text_style(::ui::Type::Large).font_weight(FontWeight::SEMIBOLD).text_color(pal.foreground).child(title)),
            )
            .child(div().id("chat-schedules-body").flex_1().min_h_0().overflow_y_scroll().child(body))
            .when_some(self.error.clone(), |d, e| d.child(div().text_style(::ui::Type::Small).text_color(pal.danger).child(e)))
            .child(actions)
    }
}

/// A chat's own schedules in its details card (T3's Automations): each
/// with when it runs next, a switch and Run now. `None`: it has none.
pub fn details_section(hub: &Entity<ChatHub>, chat: &str, pal: ::ui::Colors, cx: &mut App) -> Option<AnyElement> {
    let mine: Vec<Schedule> =
        hub.update(cx, |hub, _| hub.service.schedules()).into_iter().filter(|s| s.bound_chat() == Some(chat)).collect();
    if mine.is_empty() {
        return None;
    }
    let now = now_ms();
    let mut rows = div().flex().flex_col();
    for s in mine {
        let (toggle_hub, run_hub, id, run_id) = (hub.clone(), hub.clone(), s.id.clone(), s.id.clone());
        let line = if s.enabled {
            s.next_run_at.map(|n| format!("{} · next {}", s.kind.describe(), sched::when(n, now))).unwrap_or_else(|| s.kind.describe())
        } else {
            format!("{} · paused", s.kind.describe())
        };
        let tone = match s.last_run_status {
            RunStatus::Failed => pal.danger,
            RunStatus::Deferred => pal.warning,
            _ => pal.muted_foreground,
        };
        rows = rows.child(
            div()
                .id(SharedString::from(format!("chat-details-schedule-{}", s.id)))
                .flex()
                .items_center()
                .gap(px(10.))
                .min_h(px(40.))
                .px(px(10.))
                .rounded(px(8.))
                .hover(move |d| d.bg(pal.foreground.opacity(0.08)))
                .child(::ui::Icon::new("calendar-clock").size_px(px(16.)).color(pal.muted_foreground))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(pal.foreground.opacity(0.85))
                                .child(s.title.clone()),
                        )
                        .child(div().whitespace_nowrap().overflow_hidden().text_ellipsis().text_size(px(11.)).text_color(tone).child(line)),
                )
                .child(
                    ::ui::Switch::new(SharedString::from(format!("chat-details-schedule-on-{}", s.id)))
                        .checked(s.enabled)
                        .accessibility_label("Enabled")
                        .on_change(move |on: &bool, _, cx| {
                            toggle_hub.update(cx, |hub, cx| {
                                if let Some(schedule) = hub.service.schedule(&id) {
                                    let _ = hub.service.save_schedule(Schedule { enabled: *on, ..schedule }, now_ms());
                                }
                                cx.emit(super::HubUpdate(Rc::new(Default::default())));
                            });
                        }),
                )
                .child(
                    ::ui::Button::new(SharedString::from(format!("chat-details-schedule-run-{}", s.id)))
                        .icon("play")
                        .ghost()
                        .xsmall()
                        .tooltip("Run now")
                        .on_click(move |_: &ClickEvent, _, cx| {
                            run_hub.update(cx, |hub, cx| {
                                let update = hub.service.run_schedule(&run_id, now_ms(), true).map(|(_, u)| u).unwrap_or_default();
                                cx.emit(super::HubUpdate(Rc::new(update)));
                            });
                        }),
                ),
        );
    }
    Some(rows.into_any_element())
}
