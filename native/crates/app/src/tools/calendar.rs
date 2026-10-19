//! The Calendar pane (`src/calendar/CalendarPane.tsx`, `calendar.css`,
//! docs/calendar.md): a six-week month of daily notes in a column of at
//! most 340 px.
//!
//! - **Days** open their daily note (by the daily rule's folder and format,
//!   `dateFromNote`); several notes for one day offer a chooser; a missing
//!   one asks first when `calendarConfirmCreate` is on (the default), then
//!   is created from the rule. A dot marks days with a note
//!   (`calendarNoteDots`); weeks start on Sunday or Monday
//!   (`calendarWeekStart`): Settings → Calendar, kept in the vault's
//!   settings file and shared with the Electron app.
//! - **Looks** (0.2.146–0.2.147): today in bold theme text, no underline;
//!   the followed daily note on the tool's active surface with an accent
//!   edge; days of other months and the year in secondary text; tool hover.
//! - **Follows** the note view the Outline follows: opening another daily
//!   note brings its month into view. The month shown is the pane's
//!   `month` state.
//! - **Keys:** arrows move by a day or a week, Home and End within the
//!   week, Page Up and Down by a month; Enter and Space open the day.
//! - **Periodic notes:** Open today, and the enabled weekly, monthly,
//!   quarterly and yearly reviews for the focused day.

use super::index::IndexService;
use super::{Pal, ToolEvent, UI_FONT, patch};
use crate::icons;
use crate::workspace::LinkOptions;
use gpui_kit::component::WindowExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use note_model::calendar::{Day, date_key, parse_day};
use note_model::calendar_month::{Month, calendar_days, daily_note_index, key_offset, long_label, short_weekday};
use note_model::creation::{PeriodKind, Periods};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;

actions!(calendar, [CalendarLeft, CalendarRight, CalendarUp, CalendarDown, CalendarHome, CalendarEnd, CalendarPageUp, CalendarPageDown, CalendarOpen]);

const CONTEXT: &str = "CalendarGrid";

pub fn init(cx: &mut App) {
    let c = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("left", CalendarLeft, c),
        KeyBinding::new("right", CalendarRight, c),
        KeyBinding::new("up", CalendarUp, c),
        KeyBinding::new("down", CalendarDown, c),
        KeyBinding::new("home", CalendarHome, c),
        KeyBinding::new("end", CalendarEnd, c),
        KeyBinding::new("pageup", CalendarPageUp, c),
        KeyBinding::new("pagedown", CalendarPageDown, c),
        KeyBinding::new("enter", CalendarOpen, c),
        KeyBinding::new("space", CalendarOpen, c),
    ]);
}

/// Settings → Calendar (`calendarWeekStart`, `calendarConfirmCreate`,
/// `calendarNoteDots`), read from the vault's settings file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalendarSettings {
    pub monday: bool,
    pub confirm: bool,
    pub dots: bool,
}

impl Default for CalendarSettings {
    fn default() -> Self {
        CalendarSettings { monday: false, confirm: true, dots: true }
    }
}

impl CalendarSettings {
    /// Settings → Calendar, from the vault's settings
    /// (`calendarWeekStart`, `calendarConfirmCreate`, `calendarNoteDots`).
    pub fn of(cx: &App) -> CalendarSettings {
        let settings = crate::appearance::settings(cx);
        CalendarSettings { monday: settings.calendar_monday, confirm: settings.calendar_confirm_create, dots: settings.calendar_note_dots }
    }
}

fn today() -> Day {
    let now = chrono::Local::now().date_naive();
    parse_day(&now.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

pub struct CalendarPane {
    service: Entity<IndexService>,
    settings: CalendarSettings,
    periods: Periods,
    /// Notes per day under the daily rule.
    index: HashMap<String, Vec<String>>,
    generation: u64,
    month: Month,
    /// The pane's saved month, if any.
    saved_month: bool,
    today: Day,
    focused: Day,
    /// The followed note's day, if it is a daily note.
    active_day: Option<Day>,
    active_path: Option<String>,
    hovered: Option<Day>,
    width: std::rc::Rc<std::cell::Cell<f32>>,
    keyboard: bool,
    error: Option<SharedString>,
    pub focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
    _clock: Task<()>,
}

impl CalendarPane {
    pub fn new(root: PathBuf, state: &serde_json::Map<String, Value>, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let service = IndexService::of(&root, cx);
        let now = today();
        let saved = state.get("month").and_then(Value::as_str).and_then(Month::parse);
        let subscriptions = vec![
            cx.observe(&service, |this: &mut Self, _, cx| this.read_index(cx)),
            cx.observe_global::<crate::appearance::Appearance>(|this: &mut Self, cx| {
                this.settings = CalendarSettings::of(cx);
                cx.notify();
            }),
            cx.observe_global::<crate::launcher::CreationState>(|this: &mut Self, cx| {
                let periods = crate::launcher::creation_settings(cx).periodic_notes;
                if periods != this.periods {
                    this.periods = periods;
                    this.generation = u64::MAX;
                    this.read_index(cx);
                }
                cx.notify();
            }),
        ];
        // Today changes at midnight; checked every minute.
        let clock = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(60)).await;
                let alive = this.update(cx, |this, cx| {
                    let now = today();
                    if now != this.today {
                        this.today = now;
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        let mut this = CalendarPane {
            settings: CalendarSettings::of(cx),
            periods: crate::launcher::creation_settings(cx).periodic_notes,
            service,
            index: HashMap::new(),
            generation: u64::MAX,
            month: saved.unwrap_or_else(|| Month::of(now)),
            saved_month: saved.is_some(),
            today: now,
            focused: now,
            active_day: None,
            active_path: None,
            hovered: None,
            width: std::rc::Rc::new(std::cell::Cell::new(300.)),
            keyboard: false,
            error: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
            _clock: clock,
        };
        this.read_index(cx);
        this
    }

    fn read_index(&mut self, cx: &mut Context<Self>) {
        let service = self.service.read(cx);
        if service.generation == self.generation {
            return;
        }
        self.generation = service.generation;
        let paths = service.index.note_paths();
        self.index = daily_note_index(paths.iter().map(String::as_str), Some(self.periods.daily()));
        cx.notify();
    }

    /// The followed note (`noteViews.source.path`), vault-relative.
    pub fn set_active(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        if path == self.active_path {
            return;
        }
        self.active_path = path.clone();
        let day = path.and_then(|p| note_model::creation::model::date_from_note(&p, self.periods.daily())).and_then(|key| parse_day(&key));
        if day != self.active_day {
            self.active_day = day;
            if let Some(day) = day {
                self.change_month(Month::of(day), cx);
                self.focused = day;
            }
        }
        cx.notify();
    }

    fn change_month(&mut self, month: Month, cx: &mut Context<Self>) {
        self.month = month;
        self.saved_month = true;
        cx.emit(ToolEvent::State(patch("month", Value::String(month.key()))));
        cx.notify();
    }

    /// A day was chosen (`choose`).
    fn choose(&mut self, day: Day, options: LinkOptions, window: &mut Window, cx: &mut Context<Self>) {
        if crate::launcher::busy(cx) {
            return;
        }
        self.focused = day;
        self.error = None;
        let key = date_key(day);
        let matches = self.index.get(&key).cloned().unwrap_or_default();
        if matches.len() == 1 {
            cx.emit(ToolEvent::OpenDaily { day: key, options, path: Some(matches[0].clone()) });
        } else if matches.len() > 1 || self.settings.confirm {
            self.ask(key, matches, options, window, cx);
        } else {
            cx.emit(ToolEvent::OpenDaily { day: key, options, path: None });
        }
        cx.notify();
    }

    /// The chooser or the creation question (`CalendarDialog`).
    fn ask(&mut self, day: String, matches: Vec<String>, options: LinkOptions, window: &mut Window, cx: &mut Context<Self>) {
        let entity = cx.entity().downgrade();
        let path = parse_day(&day).and_then(|d| chrono::NaiveDate::parse_from_str(&date_key(d), "%Y-%m-%d").ok()).map(|date| note_model::creation::model::dated_path(self.periods.daily(), date)).unwrap_or_default();
        log::info!("calendar: asking about {day} ({} notes)", matches.len());
        let colors = crate::appearance::colors(cx);
        let pal = Pal::new(cx);
        let (primary, primary_hover, ink) = (colors.button_background(), colors.button_hover(), colors[note_model::palette::Var::AccentInk]);
        // `<dialog>`: 460 px, 28 px padding (`.calendar-dialog` 26), `--pane`
        // on `--control-border`, a 21 px title and muted text, and
        // `.dialog-actions`' plain and primary buttons.
        // `<dialog>` is centred; its height is about 180 px, plus 40 px a match.
        let height = px(180. + 40. * matches.len() as f32);
        let top = ((window.viewport_size().height - height) / 2.).max(px(20.));
        window.open_dialog(cx, move |dialog, _, _| {
            let button = |id: SharedString, label: SharedString, primary_style: bool| {
                div()
                    .id(id)
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(6.))
                    .text_size(px(13.))
                    .line_height(px(19.5))
                    .cursor_pointer()
                    .when(primary_style, |b| b.bg(primary).text_color(ink).font_weight(FontWeight::SEMIBOLD).hover(move |s| s.bg(primary_hover).text_color(ink)))
                    .when(!primary_style, |b| b.text_color(pal.text).hover(move |s| s.bg(pal.hover).text_color(pal.hover_text)))
                    .child(label)
            };
            let entity = entity.clone();
            let day = day.clone();
            let title = if matches.is_empty() { format!("Create {day}?") } else { format!("Open {day}") };
            let body: AnyElement = if matches.is_empty() {
                div()
                    .text_size(px(13.))
                    .line_height(relative(1.7))
                    .text_color(pal.muted)
                    .child({
                        let lead = "Create this daily note in ";
                        StyledText::new(format!("{lead}{path}.")).with_highlights(vec![(lead.len()..lead.len() + path.len(), HighlightStyle { font_weight: Some(FontWeight::BOLD), ..Default::default() })])
                    })
                    .into_any_element()
            } else {
                let rows: Vec<AnyElement> = matches
                    .iter()
                    .enumerate()
                    .map(|(i, note)| {
                        let (entity, day, note) = (entity.clone(), day.clone(), note.clone());
                        div()
                            .id(("calendar-match", i))
                            .px(px(10.))
                            .py(px(7.))
                            .rounded(px(6.))
                            .bg(pal.hover)
                            .text_color(pal.text)
                            .cursor_pointer()
                            .child(note.clone())
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                let (day, note) = (day.clone(), note.clone());
                                let _ = entity.update(cx, |_, cx| cx.emit(ToolEvent::OpenDaily { day, options, path: Some(note) }));
                            })
                            .into_any_element()
                    })
                    .collect();
                div()
                    .child(div().text_size(px(13.)).line_height(relative(1.7)).text_color(pal.muted).mb(px(23.)).child("Choose a daily note."))
                    .child(div().flex().flex_col().gap(px(6.)).children(rows))
                    .into_any_element()
            };
            let mut actions = div().flex().justify_end().gap(px(8.)).mt(px(28.)).child(button("calendar-cancel".into(), "Cancel".into(), false).on_click(|_, window, cx| window.close_dialog(cx)));
            if matches.is_empty() {
                let (entity, day) = (entity.clone(), day.clone());
                actions = actions.child(button("calendar-create".into(), "Create daily note".into(), true).on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    let day = day.clone();
                    let _ = entity.update(cx, |_, cx| cx.emit(ToolEvent::OpenDaily { day, options, path: None }));
                }));
            }
            dialog
                .w(px(460.))
                .p(px(26.))
                .bg(pal.pane)
                .border_1()
                .border_color(pal.control_border)
                .rounded(px(12.))
                .text_color(pal.text)
                .font_family(UI_FONT)
                .close_button(false)
                .margin_top(top)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .child(div().mb(px(9.)).text_size(px(21.)).line_height(relative(1.4)).font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(body)
                        .child(actions),
                )
        });
    }

    fn focus_date(&mut self, day: Day, cx: &mut Context<Self>) {
        self.focused = day;
        self.keyboard = true;
        if !self.month.contains(day) {
            self.change_month(Month::of(day), cx);
        }
        cx.notify();
    }

    fn move_by(&mut self, key: &str, cx: &mut Context<Self>) {
        let day = self.tab_stop();
        if let Some(offset) = key_offset(key, day, self.settings.monday) {
            self.focus_date(day + offset, cx);
        } else if key == "pageup" || key == "pagedown" {
            let (year, month, date) = note_model::calendar::parts(day);
            let target = note_model::calendar::local_day(year, month - 1 + if key == "pageup" { -1 } else { 1 }, 1);
            let _ = date;
            self.focus_date(target, cx);
        }
    }

    /// The day holding keyboard focus: the focused day if shown, else the 1st.
    fn tab_stop(&self) -> Day {
        let days = calendar_days(self.month, self.settings.monday);
        if days.contains(&self.focused) { self.focused } else { self.month.first() }
    }

    pub fn focus_grid(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub fn month_for_test(&self) -> String {
        self.month.key()
    }

    pub fn days_for_test(&self) -> Vec<(String, bool, bool, bool)> {
        calendar_days(self.month, self.settings.monday)
            .iter()
            .map(|&d| {
                let key = date_key(d);
                let dot = self.index.contains_key(&key);
                (key, d == self.today, Some(d) == self.active_day, dot)
            })
            .collect()
    }

    pub fn choose_for_test(&mut self, day: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(day) = parse_day(day) {
            self.choose(day, LinkOptions::default(), window, cx);
        }
    }

    pub fn focused_for_test(&self) -> String {
        date_key(self.focused)
    }

    pub fn settings_for_test(&self) -> CalendarSettings {
        self.settings
    }

    pub fn shift_month_for_test(&mut self, months: i64, cx: &mut Context<Self>) {
        let month = self.month.offset(months);
        self.change_month(month, cx);
    }
}

impl Render for CalendarPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = Pal::new(cx);
        let narrow = self.width.get() <= 235.;
        let monday = self.settings.monday;
        let days = calendar_days(self.month, monday);
        let daily_enabled = self.periods.daily().enabled;
        let pending = crate::launcher::busy(cx);
        let tab_stop = self.tab_stop();
        let grid_focused = self.focus_handle.is_focused(window);
        let nav_button = |id: &'static str, icon: &'static str, label: &'static str, months: i64, cx: &mut Context<Self>| {
            div()
                .id(id)
                .w(px(24.))
                .h(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|s| s.bg(pal.tool_hover).text_color(pal.tool_hover_text))
                .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(label).build(w, cx))
                .child(icons::icon(icon, icons::DEFAULT, pal.muted))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let month = this.month.offset(months);
                    this.change_month(month, cx);
                }))
        };
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .when(narrow, |d| d.flex_wrap().gap(px(6.)).mb(px(12.)))
            .when(!narrow, |d| d.gap(px(8.)).mb(px(18.)))
            .child(
                div()
                    .whitespace_nowrap()
                    .text_size(px(if narrow { 18. } else { 20. }))
                    .line_height(relative(1.15))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(StyledText::new(format!("{} {}", self.month.short_name(), self.month.year)).with_highlights(vec![(4..4 + self.month.year.to_string().len(), HighlightStyle { color: Some(pal.muted), ..Default::default() })])),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(nav_button("calendar-previous", "chevron-left", "Previous month", -1, cx))
                    .child(
                        div()
                            .id("calendar-today")
                            .p(px(4.))
                            .rounded(px(6.))
                            .text_size(px(10.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(pal.muted)
                            .cursor_pointer()
                            .hover(|s| s.bg(pal.tool_hover).text_color(pal.tool_hover_text))
                            .child("TODAY")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let now = today();
                                this.today = now;
                                this.focused = now;
                                this.change_month(Month::of(now), cx);
                            })),
                    )
                    .child(nav_button("calendar-next", "chevron-right", "Next month", 1, cx)),
            );
        let weekdays = div().flex().children(days[..7].iter().map(|&d| {
            div()
                .flex_1()
                .pb(px(5.))
                .flex()
                .justify_center()
                .text_size(px(if narrow { 8. } else { 9. }))
                .font_weight(FontWeight(650.))
                .text_color(pal.muted)
                .child(short_weekday(d).to_uppercase())
        }));
        let weeks = (0..6).map(|week| {
            div().flex().children(days[week * 7..week * 7 + 7].iter().map(|&day| {
                let key = date_key(day);
                let notes = self.index.get(&key).map_or(0, Vec::len);
                let outside = !self.month.contains(day);
                let is_today = day == self.today;
                let selected = Some(day) == self.active_day;
                let hovered = self.hovered == Some(day) && daily_enabled && !pending;
                let color = if (selected || is_today) && (hovered || selected || is_today) {
                    pal.tool_active_text
                } else if hovered {
                    pal.tool_hover_text
                } else if outside {
                    pal.muted
                } else {
                    pal.text
                };
                let background = if hovered { Some(pal.tool_hover) } else if selected { Some(pal.tool_active) } else { None };
                let focused = grid_focused && self.keyboard && day == tab_stop;
                let disabled = pending || !daily_enabled;
                let title: SharedString = if notes > 0 { self.index[&key].join("\n").into() } else { format!("Create {key}").into() };
                let _ = long_label(day);
                div().flex_1().p(px(1.)).child(
                    div()
                        .id(SharedString::from(format!("calendar-day-{key}")))
                        .relative()
                        .w_full()
                        .h(px(35.))
                        .pt(px(4.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .rounded(px(5.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(color)
                        .when(is_today, |d| d.font_weight(FontWeight::BOLD))
                        .when_some(background, |d, bg| d.bg(bg))
                        .when(selected, |d| d.border_1().border_color(pal.accent))
                        .when(disabled, |d| d.opacity(0.5))
                        .when(!disabled, |d| d.cursor_pointer())
                        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(title.clone()).build(w, cx))
                        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                            let next = if *hovered { Some(day) } else if this.hovered == Some(day) { None } else { this.hovered };
                            if next != this.hovered {
                                this.hovered = next;
                                cx.notify();
                            }
                        }))
                        .when(!disabled, |d| {
                            d.on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                                if let ClickEvent::Mouse(mouse) = event
                                    && mouse.down.button == MouseButton::Right
                                {
                                    return;
                                }
                                this.keyboard = false;
                                this.choose(day, LinkOptions::from_modifiers(event.modifiers()), window, cx);
                            }))
                        })
                        // A selected day's border is inset (`box-shadow: inset`): the
                        // number stays put.
                        .when(selected, |d| d.pt(px(3.)))
                        .child(note_model::calendar::parts(day).2.to_string())
                        .child(div().h(px(7.)).flex().items_center().justify_center().when(self.settings.dots && notes > 0, |d| d.child(div().size(px(3.)).rounded_full().bg(color))))
                        .when(focused, |d| d.child(super::ring(pal.accent, 1., 5.))),
                )
            }))
        });
        let periods: Vec<AnyElement> = PeriodKind::ALL
            .iter()
            .filter(|kind| self.periods.get(**kind).enabled)
            .map(|&kind| {
                let label = match kind {
                    PeriodKind::Daily => "Open today",
                    PeriodKind::Weekly => "Weekly",
                    PeriodKind::Monthly => "Monthly",
                    PeriodKind::Quarterly => "Quarterly",
                    PeriodKind::Yearly => "Yearly",
                };
                div()
                    .id(SharedString::from(format!("calendar-period-{label}")))
                    .px(px(7.))
                    .py(px(5.))
                    .rounded(px(6.))
                    .text_size(px(11.))
                    .line_height(relative(1.5))
                    .when(pending, |d| d.opacity(0.5))
                    .when(!pending, |d| d.cursor_pointer().hover(|s| s.bg(pal.hover).text_color(pal.hover_text)))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if crate::launcher::busy(cx) {
                            return;
                        }
                        let day = if kind == PeriodKind::Daily { this.today } else { this.focused };
                        cx.emit(ToolEvent::Periodic { kind, day: date_key(day) });
                    }))
                    .into_any_element()
            })
            .collect();
        let width = self.width.clone();
        let id = cx.entity_id();
        div()
            .id("calendar-pane")
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .size_full()
            .overflow_y_scroll()
            .bg(pal.sidebar)
            .text_color(pal.text)
            .font_family(UI_FONT)
            .text_size(px(13.))
            .line_height(relative(1.5))
            .py(px(18.))
            .px(px(14.))
            .child(canvas(
                move |bounds, _, cx| {
                    let before = width.get() <= 235.;
                    width.set(f32::from(bounds.size.width));
                    if before != (width.get() <= 235.) {
                        cx.notify(id);
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full())
            .on_action(cx.listener(|this, _: &CalendarLeft, _, cx| this.move_by("left", cx)))
            .on_action(cx.listener(|this, _: &CalendarRight, _, cx| this.move_by("right", cx)))
            .on_action(cx.listener(|this, _: &CalendarUp, _, cx| this.move_by("up", cx)))
            .on_action(cx.listener(|this, _: &CalendarDown, _, cx| this.move_by("down", cx)))
            .on_action(cx.listener(|this, _: &CalendarHome, _, cx| this.move_by("home", cx)))
            .on_action(cx.listener(|this, _: &CalendarEnd, _, cx| this.move_by("end", cx)))
            .on_action(cx.listener(|this, _: &CalendarPageUp, _, cx| this.move_by("pageup", cx)))
            .on_action(cx.listener(|this, _: &CalendarPageDown, _, cx| this.move_by("pagedown", cx)))
            .on_action(cx.listener(|this, _: &CalendarOpen, window, cx| {
                let day = this.tab_stop();
                if this.periods.daily().enabled {
                    this.choose(day, LinkOptions::default(), window, cx);
                }
            }))
            .child(
                div()
                    .w_full()
                    .max_w(px(340.))
                    .mx_auto()
                    .child(header)
                    .child(weekdays)
                    .children(weeks)
                    .child(div().flex().flex_wrap().gap(px(5.)).px(px(6.)).py(px(12.)).border_t_1().border_color(pal.border).children(periods))
                    .children(self.error.clone().map(|e| div().text_size(px(13.)).text_color(pal.warning).child(e))),
            )
    }
}
