//! Todoist's scheduler (`DatePicker` in `src/tasks/controls.tsx`): a typed
//! date ("fri 3pm", "every monday"), quick choices, a month grid, and the
//! time, duration and repeat. Choosing a day closes it; time, duration and
//! repeat apply in place.

use super::clock;
use super::ui::Schedule;
use ::ui::menu::{DropdownMenu as _, PopupMenuItem};
use ::ui::{InputEvent, InputState};
use gpui_kit::*;
use note_model::calendar::parse_day;
use note_model::calendar_month::Month;
use note_model::quick_add::{QuickAddContext, parse_quick_add};
use note_model::recurrence::parse_recurrence;
use organize::format::{add_days, day_label, duration_label, short_weekday, time_label};
use ui::StyledExt as _;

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
        let repeat =
            cx.new(|cx| InputState::new(window, cx).placeholder("every week").default_value(value.recurrence.clone().unwrap_or_default()));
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
                        let value =
                            Schedule { date: this.value.date.clone().or_else(|| Some(this.today.clone())), time, ..this.value.clone() };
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
        let parsed = parse_quick_add(
            &text,
            &QuickAddContext { projects: &[], today: &self.today, inbox: None, now: Some(now), zone: clock::zone() },
            true,
        );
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
        let pal = *::ui::colors(cx);
        let monday = crate::appearance::settings(cx).calendar_monday;
        let today = self.today.clone();
        let weekday = parse_day(&today).map_or(0, note_model::calendar::weekday);
        let saturday = add_days(&today, (6 - weekday + 7) % 7);
        let next_week = add_days(&today, {
            let d = (8 - weekday) % 7;
            if d == 0 { 7 } else { d }
        });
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
            div().mt(px(6.)).mx(px(2.)).text_style(::ui::Type::Small).text_color(pal.muted_foreground).child(text).into_any_element()
        });
        let quick_rows = quick.into_iter().enumerate().map(|(i, (name, date, icon))| {
            let small = date.as_deref().map_or("", short_weekday);
            let value = self.value.clone();
            ::ui::MenuRow::new(("date-quick", i), name).icon(icon).hint(small).on_click(cx.listener(move |this, _, _, cx| {
                let next = match &date {
                    Some(date) => Schedule { date: Some(date.clone()), ..value.clone() },
                    None => Schedule::default(),
                };
                this.set(next, true, cx);
            }))
        });
        // The month: past days muted, today and the chosen day in Todoist's red.
        let page = crate::month_page::month_page(self.month, monday, &today, self.value.date.as_deref(), true);
        let keys = page.keys;
        let value = self.value.clone();
        let grid = ::ui::MonthGrid::new("date-days")
            .weekdays(page.weekdays)
            .days(page.cells)
            .round()
            .cell_height(px(30.))
            .today_color(pal.danger)
            .selected_color(pal.danger)
            .on_choose(cx.listener(move |this, index: &usize, _, cx| {
                let next = Schedule { date: Some(keys[*index].clone()), ..value.clone() };
                this.set(next, true, cx);
            }));
        let calendar =
            ::ui::Calendar::new("date-month", self.month.title()).grid(grid).on_month(cx.listener(|this, delta: &i32, _, cx| {
                this.month = this.month.offset(i64::from(*delta));
                cx.notify();
            }));
        let mut durations: Vec<Option<u32>> = std::iter::once(None).chain(DURATIONS.iter().copied().map(Some)).collect();
        if let Some(current) = self.value.duration
            && !durations.contains(&Some(current))
        {
            durations.push(Some(current));
            durations[1..].sort();
        }
        let chosen = durations.iter().position(|d| *d == self.value.duration);
        let duration = ::ui::Select::new("date-duration")
            .options(durations.iter().map(|d| d.map_or("None".to_owned(), duration_label)))
            .selected(chosen)
            .small()
            .w_full()
            .on_change(cx.listener(move |this, index: &usize, _, cx| {
                let value = Schedule { duration: durations[*index], ..this.value.clone() };
                this.set(value, false, cx);
            }));
        let repeat_text = self.repeat.read(cx).value().to_string();
        let repeat_valid = repeat_text.trim().is_empty() || parse_recurrence(repeat_text.trim()).is_some();
        let weak = cx.entity().downgrade();
        let suggestions =
            ::ui::Button::new("date-repeat-suggestions").icon("chevron-down").quiet().xsmall().tooltip("Common repeats").dropdown_menu(
                move |mut menu, _, _| {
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
                },
            );
        let section = || div().border_t_1().border_color(pal.border).pt(px(8.));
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
            .child(div().child(::ui::TextField::new(&self.typed).small()).children(hint))
            .child(div().flex().flex_col().mx(px(-4.)).children(quick_rows))
            .child(section().child(calendar))
            .child(
                section()
                    .flex()
                    .gap(px(8.))
                    .child(::ui::Field::new("Time").control(::ui::TextField::new(&self.time).small()).flex_1())
                    .child(::ui::Field::new("Duration").control(duration).flex_1()),
            )
            .child(
                section().child(
                    ::ui::Field::new("Repeat")
                        .control(::ui::TextField::new(&self.repeat).small().invalid(!repeat_valid).trailing(suggestions))
                        .error((!repeat_valid).then_some("Try “every weekday”, “every 2 weeks on Monday” or “every month on the 15th”.")),
                ),
            )
            .font_ui()
            .text_style(::ui::Type::Body)
            .text_color(pal.foreground)
            .w(px(280.))
    }
}
