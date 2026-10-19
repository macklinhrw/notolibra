//! Todoist's scheduler (`DatePicker` in `src/tasks/controls.tsx`): a typed
//! date ("fri 3pm", "every monday"), quick choices, a month grid, and the
//! time, duration and repeat. Choosing a day closes it; time, duration and
//! repeat apply in place.

use super::clock;
use super::ui::{self, Pal, Schedule};
use crate::icons;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use note_model::calendar::{date_key, parse_day};
use note_model::calendar_month::{Month, calendar_days};
use note_model::quick_add::{QuickAddContext, parse_quick_add};
use note_model::recurrence::parse_recurrence;
use organize::format::{add_days, day_label, duration_label, short_weekday, time_label};

#[derive(Clone, Debug)]
pub enum DateEvent {
    Changed { value: Schedule, close: bool },
    Close,
}

impl EventEmitter<DateEvent> for DatePicker {}

const DURATIONS: [u32; 8] = [15, 30, 45, 60, 90, 120, 180, 240];
const REPEATS: [&str; 6] = ["every day", "every weekday", "every week", "every other week", "every month", "every year"];

pub struct DatePicker {
    value: Schedule,
    today: String,
    month: Month,
    typed: Entity<InputState>,
    time: Entity<InputState>,
    repeat: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl DatePicker {
    pub fn new(value: Schedule, today: String, window: &mut Window, cx: &mut Context<Self>) -> DatePicker {
        let typed = cx.new(|cx| InputState::new(window, cx).placeholder("Type a date, e.g. fri 3pm, every monday"));
        let time = cx.new(|cx| InputState::new(window, cx).placeholder("--:--").default_value(value.time.clone().unwrap_or_default()));
        let repeat = cx.new(|cx| InputState::new(window, cx).placeholder("every week").default_value(value.recurrence.clone().unwrap_or_default()));
        let month = Month::of(value.date.as_deref().and_then(parse_day).or_else(|| parse_day(&today)).unwrap_or_default());
        let subscriptions = vec![
            cx.subscribe_in(&typed, window, |this: &mut Self, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => {
                    if let Some(found) = this.found(cx) {
                        let value = Schedule {
                            date: found.date,
                            time: found.time.or_else(|| this.value.time.clone()),
                            duration: found.duration.map(|d| d as u32).or(this.value.duration),
                            recurrence: found.recurrence.or_else(|| this.value.recurrence.clone()),
                        };
                        this.set(value, true, cx);
                    }
                }
                _ => {}
            }),
            cx.subscribe_in(&time, window, |this: &mut Self, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    let text = state.read(cx).value().trim().to_owned();
                    let time = if text.is_empty() { None } else { valid_time(&text) };
                    if (text.is_empty() || time.is_some()) && time != this.value.time {
                        let value = Schedule { date: this.value.date.clone().or_else(|| Some(this.today.clone())), time, ..this.value.clone() };
                        this.set(value, false, cx);
                    }
                }
            }),
            cx.subscribe_in(&repeat, window, |this: &mut Self, state, event: &InputEvent, _, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    let text = state.read(cx).value().trim().to_owned();
                    this.apply_repeat(&text, cx);
                }
                _ => {}
            }),
        ];
        DatePicker { value, today, month, typed, time, repeat, _subscriptions: subscriptions }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.typed.update(cx, |state, cx| state.focus(window, cx));
    }

    fn found(&self, cx: &App) -> Option<note_model::quick_add::QuickAdd> {
        let text = self.typed.read(cx).value().to_string();
        if text.trim().is_empty() {
            return None;
        }
        let now = note_model::js_date::JsDate::new(clock::now_ms(), clock::zone());
        let parsed = parse_quick_add(&text, &QuickAddContext { projects: &[], today: &self.today, inbox: None, now: Some(now), zone: clock::zone() }, true);
        (parsed.date.is_some() || parsed.recurrence.is_some()).then_some(parsed)
    }

    fn set(&mut self, value: Schedule, close: bool, cx: &mut Context<Self>) {
        self.value = value.clone();
        cx.emit(DateEvent::Changed { value, close });
        cx.notify();
    }

    fn apply_repeat(&mut self, text: &str, cx: &mut Context<Self>) {
        let valid = text.is_empty() || parse_recurrence(text).is_some();
        let next = (!text.is_empty()).then(|| text.to_owned());
        if valid && next != self.value.recurrence {
            let date = self.value.date.clone().or_else(|| next.as_ref().map(|_| self.today.clone()));
            let value = Schedule { date, recurrence: next, ..self.value.clone() };
            self.set(value, false, cx);
        }
    }

    /// Chooses a day (verification runs).
    pub fn choose_for_test(&mut self, day: &str, cx: &mut Context<Self>) {
        let value = Schedule { date: Some(day.to_owned()), ..self.value.clone() };
        self.set(value, true, cx);
    }
}

fn valid_time(text: &str) -> Option<String> {
    let (h, m) = text.split_once(':')?;
    let (hours, minutes): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (hours < 24 && minutes < 60 && m.trim().len() == 2).then(|| format!("{hours:02}:{minutes:02}"))
}

impl Render for DatePicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = Pal::new(cx);
        let monday = crate::appearance::settings(cx).calendar_monday;
        let today = self.today.clone();
        let weekday = parse_day(&today).map_or(0, note_model::calendar::weekday);
        let saturday = add_days(&today, (6 - weekday + 7) % 7);
        let next_week = add_days(&today, { let d = (8 - weekday) % 7; if d == 0 { 7 } else { d } });
        let quick: [(&str, Option<String>, &str); 5] = [
            ("Today", Some(today.clone()), "sun"),
            ("Tomorrow", Some(add_days(&today, 1)), "sunrise"),
            ("This weekend", Some(saturday), "sofa"),
            ("Next week", Some(next_week), "arrow-right"),
            ("No date", None, "ban"),
        ];
        let typed_text = self.typed.read(cx).value().to_string();
        let found = self.found(cx);
        let hint: Option<AnyElement> = (!typed_text.trim().is_empty()).then(|| {
            let text = match &found {
                Some(found) => {
                    let mut text = found.date.as_ref().map_or(String::new(), |d| day_label(d, &today));
                    if let Some(time) = &found.time {
                        text.push_str(&format!(" {}", time_label(time)));
                    }
                    if let Some(rule) = &found.recurrence {
                        text.push_str(&format!(" · {rule}"));
                    }
                    format!("{text} ↵")
                }
                None => "No date recognized".to_owned(),
            };
            div().mt(px(6.)).mx(px(2.)).text_size(px(12.)).text_color(pal.muted).child(text).into_any_element()
        });
        let quick_rows = quick.into_iter().enumerate().map(|(i, (name, date, icon))| {
            let small = date.as_deref().map_or("", short_weekday);
            let value = self.value.clone();
            ui::menu_row(("date-quick", i), Some(icon), name, pal).child(div().text_color(pal.muted).child(small)).on_click(cx.listener(move |this, _, _, cx| {
                let next = match &date {
                    Some(date) => Schedule { date: Some(date.clone()), ..value.clone() },
                    None => Schedule::default(),
                };
                this.set(next, true, cx);
            }))
        });
        let days = calendar_days(self.month, monday);
        let headers = days[..7].iter().map(|&d| div().flex_1().text_center().text_size(px(11.)).text_color(pal.muted).pt(px(2.)).pb(px(4.)).child(organize::format::narrow_weekday(&date_key(d))));
        let selected = self.value.date.clone();
        let weeks = (0..6).map(|week| {
            div().flex().gap(px(1.)).children(days[week * 7..week * 7 + 7].iter().map(|&day| {
                let key = date_key(day);
                let outside = !self.month.contains(day);
                let past = key < today;
                let is_today = key == today;
                let chosen = selected.as_deref() == Some(key.as_str());
                let value = self.value.clone();
                let label = organize::time::long_date(&key);
                div()
                    .id(SharedString::from(format!("date-day-{key}")))
                    .flex_1()
                    .h(px(30.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .text_size(px(12.))
                    .cursor_pointer()
                    .text_color(if chosen { pal.sidebar } else if is_today { pal.danger } else if outside || past { pal.muted } else { pal.text })
                    .when(is_today || chosen, |d| d.font_weight(FontWeight::BOLD))
                    .when(chosen, |d| d.bg(pal.danger))
                    .when(!chosen, |d| d.hover(move |s| s.bg(pal.hover)))
                    .tooltip(ui::tip(label))
                    .child(note_model::calendar::parts(day).2.to_string())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let next = Schedule { date: Some(key.clone()), ..value.clone() };
                        this.set(next, true, cx);
                    }))
            }))
        });
        let duration_text = self.value.duration.map_or("None".to_owned(), duration_label);
        let mut durations: Vec<u32> = DURATIONS.to_vec();
        if let Some(current) = self.value.duration
            && !durations.contains(&current)
        {
            durations.push(current);
            durations.sort();
        }
        let weak = cx.entity().downgrade();
        let duration = Button::new("date-duration")
            .ghost()
            .with_size(Size::Small)
            .w_full()
            .bg(pal.window)
            .border_1()
            .border_color(pal.border)
            .rounded(px(6.))
            .child(div().flex().w_full().items_center().justify_between().text_size(px(13.)).text_color(pal.text).child(duration_text).child(icons::icon("chevron-down", 14., pal.muted)))
            .dropdown_menu(move |mut menu, _, _| {
                for minutes in std::iter::once(None).chain(durations.iter().copied().map(Some)) {
                    let weak = weak.clone();
                    menu = menu.item(PopupMenuItem::new(minutes.map_or("None".to_owned(), duration_label)).on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            let value = Schedule { duration: minutes, ..this.value.clone() };
                            this.set(value, false, cx);
                        });
                    }));
                }
                menu
            });
        let repeat_text = self.repeat.read(cx).value().to_string();
        let repeat_valid = repeat_text.trim().is_empty() || parse_recurrence(repeat_text.trim()).is_some();
        let weak = cx.entity().downgrade();
        let suggestions = Button::new("date-repeat-suggestions").ghost().with_size(Size::XSmall).child(icons::icon("chevron-down", 14., pal.muted)).dropdown_menu(move |mut menu, _, _| {
            for rule in REPEATS {
                let weak = weak.clone();
                menu = menu.item(PopupMenuItem::new(rule).on_click(move |_, window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.repeat.update(cx, |s, cx| s.set_value(rule, window, cx));
                        this.apply_repeat(rule, cx);
                    });
                }));
            }
            menu
        });
        let field = |child: AnyElement| div().w_full().px(px(9.)).py(px(4.)).bg(pal.window).border_1().border_color(pal.border).rounded(px(6.)).child(child);
        div()
            .id("date-picker")
            .flex()
            .flex_col()
            .gap(px(8.))
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    cx.emit(DateEvent::Close);
                }
            }))
            .child(div().child(field(Input::new(&self.typed).appearance(false).with_size(Size::XSmall).text_size(px(13.)).into_any_element())).children(hint))
            .child(div().flex().flex_col().mx(px(-4.)).children(quick_rows))
            .child(
                div()
                    .border_t_1()
                    .border_color(pal.border)
                    .pt(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .pl(px(4.))
                            .pr(px(2.))
                            .pb(px(4.))
                            .child(div().flex_1().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(self.month.title()))
                            .child(ui::icon_button("date-previous", "chevron-left", 26., 16., pal).tooltip(ui::tip("Previous month")).on_click(cx.listener(|this, _, _, cx| {
                                this.month = this.month.offset(-1);
                                cx.notify();
                            })))
                            .child(ui::icon_button("date-next", "chevron-right", 26., 16., pal).tooltip(ui::tip("Next month")).on_click(cx.listener(|this, _, _, cx| {
                                this.month = this.month.offset(1);
                                cx.notify();
                            }))),
                    )
                    .child(div().flex().children(headers))
                    .children(weeks),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .border_t_1()
                    .border_color(pal.border)
                    .pt(px(8.))
                    .child(div().flex_1().flex().flex_col().gap(px(4.)).text_size(px(12.)).text_color(pal.muted).child("Time").child(field(Input::new(&self.time).appearance(false).with_size(Size::XSmall).text_size(px(13.)).into_any_element())))
                    .child(div().flex_1().flex().flex_col().gap(px(4.)).text_size(px(12.)).text_color(pal.muted).child("Duration").child(duration)),
            )
            .child(
                div()
                    .border_t_1()
                    .border_color(pal.border)
                    .pt(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(div().flex().items_center().gap(px(4.)).text_size(px(12.)).text_color(pal.muted).child(icons::icon("repeat", 14., pal.muted)).child("Repeat"))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .pl(px(9.))
                            .pr(px(2.))
                            .py(px(2.))
                            .bg(pal.window)
                            .border_1()
                            .border_color(if repeat_valid { pal.border } else { pal.warning })
                            .rounded(px(6.))
                            .child(div().flex_1().child(Input::new(&self.repeat).appearance(false).with_size(Size::XSmall).text_size(px(13.))))
                            .child(suggestions),
                    )
                    .when(!repeat_valid, |d| d.child(div().mt(px(6.)).text_size(px(12.)).line_height(relative(1.4)).text_color(pal.warning).child("Try “every weekday”, “every 2 weeks on Monday” or “every month on the 15th”."))),
            )
            .text_size(px(13.))
            .text_color(pal.text)
            .font_family(ui::UI_FONT)
            .line_height(relative(1.5))
            .min_w(px(280.))
            .max_w(px(280.))
    }
}
