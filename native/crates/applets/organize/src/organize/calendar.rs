//! The Tasks applet's calendar (`src/tasks/CalendarView.tsx`, the Schedule
//! half of `tasks.css`): Day, 3 days, Week and Month over the tasks'
//! occurrences and the notes' reminders.
//!
//! - **Timed occurrences** are blocks laid out as Google Calendar lays them
//!   out (`organize::layout`): close starts share columns, a late start is
//!   drawn over what it overlaps, crowded clusters and runs of short blocks
//!   become one card. Drag a block to move it (15-minute steps, across
//!   days), its bottom edge to resize it, into All day to drop its time; a
//!   routine's change asks how far it reaches.
//! - **Empty slots**: press and drag to select a range, then name the task.
//! - **The tray** lists overdue and undated tasks to drag onto the grid.
//! - The view opens scrolled to about an hour and a half before now, and
//!   ⌘-scroll or a pinch zooms the hours.

use super::clock;
use super::pane::{Notice, Undo, patch};
use super::pieces;
use super::quick_add::QuickAddDefaults;
use super::service::{Organize, Revisions};
use super::tasks::{DraggedTask, drag_chip};
use super::ui::{self, Schedule, TaskColors as _};
use ::ui::StyledExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use note_model::calendar::{date_key, parse_day};
use note_model::calendar_month::{Month, calendar_days};
use organize::blocks;
use organize::document::{TaskEntry, TaskRef};
use organize::format::{
    add_days, compact_time, day_label, full_day, hour_label, long_day, month_year, short_weekday, time_label, week_start,
};
use organize::layout::{
    CrowdedGroup, EVENT_LINE, ItemPlacement, MIN_EVENT_HEIGHT, TimeFit, TimedItem, crowded_groups, event_fit, hour_height, layout_day,
    minutes_of, sequence_groups, snap_minutes, time_of,
};
use organize::notify::{ReminderEntry, reminder_id};
use organize::occurrences::{Occurrence, current_occurrence, occurrences_in, open_date};
use organize::task::{TaskPatch, display_title};
use serde_json::{Map, Value};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarMode {
    Day,
    Three,
    Week,
    Month,
}

impl CalendarMode {
    pub const ALL: [CalendarMode; 4] = [CalendarMode::Day, CalendarMode::Three, CalendarMode::Week, CalendarMode::Month];

    pub fn id(self) -> &'static str {
        match self {
            CalendarMode::Day => "day",
            CalendarMode::Three => "three",
            CalendarMode::Week => "week",
            CalendarMode::Month => "month",
        }
    }

    pub fn from_id(id: &str) -> CalendarMode {
        CalendarMode::ALL.into_iter().find(|m| m.id() == id).unwrap_or(CalendarMode::Week)
    }

    pub fn label(self) -> &'static str {
        match self {
            CalendarMode::Day => "Day",
            CalendarMode::Three => "3 days",
            CalendarMode::Week => "Week",
            CalendarMode::Month => "Month",
        }
    }
}

/// A routine's change waiting for "only this day / this and following / every day".
#[derive(Clone, Debug)]
pub struct ScopeRequest {
    pub occurrence: Occurrence,
    pub time: Option<String>,
    pub duration: Option<u32>,
}

#[derive(Clone, Debug)]
pub enum CalendarEvent {
    Patch(Map<String, Value>),
    /// A task's details; a routine's occurrence day.
    Open(TaskRef, Option<String>),
    Add(QuickAddDefaults),
    Notice(Notice),
    Error(String),
    Scope(ScopeRequest),
    OpenNote {
        path: String,
        offset: usize,
    },
    ToggleNav,
    Replan(Point<Pixels>),
    /// Ask chat: the days shown (from, to) and their label.
    AskChat {
        from: String,
        to: String,
        label: String,
    },
    /// A day was clicked in Month (the right panel lists it).
    Selected,
}

impl EventEmitter<CalendarEvent> for CalendarView {}

/// Timed tasks without a duration show as this many minutes.
const DEFAULT_MINUTES: i64 = 30;
/// Side by side, items narrower than this are unreadable.
const MIN_EVENT_WIDTH: f32 = 56.;
/// More overlapping items than this group at any width.
const MAX_SIDE_BY_SIDE: usize = 3;
const GROUP_ROW_WIDTH: f32 = 170.;
const GROUP_ROW_HEIGHT: f32 = 17.;
const ALL_DAY_CHIPS: usize = 3;
const CASCADE_INDENT: f32 = 10.;

/// A reminder's occurrence on a day.
#[derive(Clone, Debug, PartialEq)]
struct ReminderDay {
    key: String,
    id: String,
    reminder: ReminderEntry,
    day: String,
    done: bool,
}

#[derive(Clone, Debug)]
enum Entry {
    Task(Occurrence),
    Reminder(ReminderDay),
}

impl Entry {
    fn key(&self) -> &str {
        match self {
            Entry::Task(o) => &o.key,
            Entry::Reminder(r) => &r.key,
        }
    }
    fn done(&self) -> bool {
        match self {
            Entry::Task(o) => o.done || o.skipped,
            Entry::Reminder(r) => r.done,
        }
    }
    fn title(&self) -> String {
        match self {
            Entry::Task(o) => display_title(&o.task.title),
            Entry::Reminder(r) => {
                if r.reminder.text.is_empty() {
                    "Reminder".into()
                } else {
                    r.reminder.text.clone()
                }
            }
        }
    }
    fn time(&self) -> Option<String> {
        match self {
            Entry::Task(o) => o.time.clone(),
            Entry::Reminder(r) => Some(r.reminder.time.clone()),
        }
    }
}

#[derive(Clone, Debug)]
enum Gesture {
    Move { occurrence: Occurrence, start: Point<Pixels>, grab: f64, length: i64, moved: bool, day: String, minutes: i64, all_day: bool },
    Resize { occurrence: Occurrence, start: i64, end: i64, moved: bool },
    Create { day: String, anchor: i64, from: i64, to: i64, moved: bool },
    Reminder { occurrence: ReminderDay, start: Point<Pixels>, grab: f64, moved: bool, day: String, minutes: i64 },
}

#[derive(Clone, Debug)]
struct Point2 {
    day: String,
    minutes: Option<f64>,
}

#[derive(Clone)]
struct OpenList {
    key: String,
    at: Point<Pixels>,
    heading: String,
    entries: Vec<Entry>,
    day: String,
    skipped: bool,
}

#[derive(Clone)]
struct Menu {
    at: Point<Pixels>,
    day: String,
    occurrence: Option<Occurrence>,
}

pub struct CalendarView {
    organize: Entity<Organize>,
    /// The width of the container its `@container` rules ask (the Tasks pane's).
    pub container: Option<Rc<std::cell::Cell<f32>>>,
    embedded: bool,
    mode: CalendarMode,
    anchor: String,
    tray: Option<bool>,
    zoom: f32,
    gesture: Option<Gesture>,
    external: Option<Point2>,
    menu: Option<Menu>,
    /// The Tasks pane's Re-plan menu is open, so Re-plan shows as open.
    pub replan_open: bool,
    /// The Tasks pane shows its right panel beside the calendar (with Not
    /// yet placed and undated tasks), so the tray stays shut.
    pub side_panel: bool,
    /// The task (and occurrence day) whose details are open: its block is outlined.
    pub selected: Option<(String, Option<String>)>,
    /// The day clicked in Month, listed in the right panel.
    pub selected_day: Option<String>,
    list: Option<OpenList>,
    columns: Rc<Cell<Bounds<Pixels>>>,
    all_day: Rc<Cell<Bounds<Pixels>>>,
    viewport: Rc<Cell<Bounds<Pixels>>>,
    scroll: ScrollHandle,
    scrolled_for: String,
    zoom_settle: Option<Task<()>>,
    clock: Task<()>,
    seen: Option<Revisions>,
    replan: Rc<Cell<Bounds<Pixels>>>,
    _subscriptions: Vec<Subscription>,
}

impl CalendarView {
    pub fn new(organize: Entity<Organize>, embedded: bool, _: &mut Window, cx: &mut Context<Self>) -> CalendarView {
        let subscriptions = vec![cx.observe(&organize, |this: &mut Self, organize, cx| {
            let revisions = organize.read(cx).revisions;
            if this.seen != Some(revisions) {
                this.seen = Some(revisions);
                cx.notify();
            }
        })];
        // The red now line moves each minute while the view shows today.
        let clock = cx.spawn(async move |this, cx| {
            loop {
                let wait = 60_000 - clock::now_ms().rem_euclid(60_000) + 50;
                cx.background_executor().timer(std::time::Duration::from_millis(wait as u64)).await;
                if this
                    .update(cx, |this, cx| {
                        if this.days().contains(&clock::today()) {
                            cx.notify()
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        CalendarView {
            organize,
            embedded,
            mode: if embedded { CalendarMode::Day } else { CalendarMode::Week },
            anchor: clock::today(),
            tray: None,
            zoom: 1.,
            gesture: None,
            external: None,
            menu: None,
            replan_open: false,
            side_panel: false,
            selected: None,
            selected_day: None,
            list: None,
            columns: Rc::default(),
            all_day: Rc::default(),
            viewport: Rc::default(),
            scroll: ScrollHandle::new(),
            scrolled_for: String::new(),
            zoom_settle: None,
            clock,
            container: None,
            seen: None,
            replan: Rc::default(),
            _subscriptions: subscriptions,
        }
    }

    pub fn set_view(&mut self, mode: CalendarMode, anchor: String, tray: Option<bool>, zoom: f32, cx: &mut Context<Self>) {
        if (self.mode, &self.anchor, self.tray, self.zoom) != (mode, &anchor, tray, zoom) {
            self.mode = mode;
            self.anchor = anchor;
            self.tray = tray;
            self.zoom = zoom.clamp(0.5, 2.5);
            cx.notify();
        }
    }

    fn monday(cx: &App) -> bool {
        crate::appearance::settings(cx).calendar_monday
    }

    fn days_in(&self, monday: bool) -> Vec<String> {
        match self.mode {
            CalendarMode::Day => vec![self.anchor.clone()],
            CalendarMode::Three => (0..3).map(|i| add_days(&self.anchor, i)).collect(),
            CalendarMode::Week => {
                let start = week_start(&self.anchor, monday);
                (0..7).map(|i| add_days(&start, i)).collect()
            }
            CalendarMode::Month => {
                let month = Month::of(parse_day(&self.anchor).unwrap_or_default());
                calendar_days(month, monday).iter().map(|d| date_key(*d)).collect()
            }
        }
    }

    fn days(&self) -> Vec<String> {
        self.days_in(false)
    }

    /// The days on screen (a month's whole grid).
    pub fn days_shown(&self, cx: &App) -> Vec<String> {
        self.days_in(Self::monday(cx))
    }

    /// Ask chat's range (`askChat` in TasksPane.tsx): the days on screen
    /// (a month: its own days, not the grid's) and how to name them.
    fn chat_range(&self, cx: &App) -> (String, String, String) {
        let anchor = self.anchor.clone();
        match self.mode {
            CalendarMode::Day => (anchor.clone(), anchor.clone(), long_day(&anchor)),
            CalendarMode::Three => {
                let to = add_days(&anchor, 2);
                let label = format!("{} – {}", long_day(&anchor), long_day(&to));
                (anchor, to, label)
            }
            CalendarMode::Week => {
                let start = week_start(&anchor, Self::monday(cx));
                (start.clone(), add_days(&start, 6), format!("week of {}", long_day(&start)))
            }
            CalendarMode::Month => {
                let first = format!("{}-01", &anchor[..7.min(anchor.len())]);
                let next = format!("{}-01", &add_days(&first, 32)[..7]);
                (first.clone(), add_days(&next, -1), month_year(&first))
            }
        }
    }

    fn hour(&self, days: usize) -> f32 {
        hour_height(days, self.zoom)
    }

    fn patch(&mut self, state: Map<String, Value>, cx: &mut Context<Self>) {
        cx.emit(CalendarEvent::Patch(state));
    }

    fn step(&mut self, direction: i64, cx: &mut Context<Self>) {
        let anchor = if self.mode == CalendarMode::Month {
            let month = Month::of(parse_day(&self.anchor).unwrap_or_default()).offset(direction);
            date_key(month.first())
        } else {
            add_days(
                &self.anchor,
                direction
                    * match self.mode {
                        CalendarMode::Day => 1,
                        CalendarMode::Three => 3,
                        _ => 7,
                    },
            )
        };
        self.patch(patch("anchor", Value::String(anchor)), cx);
    }

    /// The occurrences by the day they fall on, in display order.
    fn by_day(&self, days: &[String], cx: &mut Context<Self>) -> HashMap<String, Vec<Occurrence>> {
        let organize = self.organize.clone();
        let (tasks, ledger) = organize.update(cx, |o, _| (o.index.tasks.clone(), o.ledger()));
        let mut map: HashMap<String, Vec<Occurrence>> = HashMap::new();
        for item in occurrences_in(&tasks, ledger.as_ref(), &days[0], &days[days.len() - 1]) {
            map.entry(item.date.clone()).or_default().push(item);
        }
        let order = |o: &Occurrence| {
            if o.skipped {
                2
            } else if o.done {
                1
            } else {
                0
            }
        };
        for list in map.values_mut() {
            list.sort_by(|a, b| {
                order(a)
                    .cmp(&order(b))
                    .then_with(|| a.time.as_deref().unwrap_or("99").cmp(b.time.as_deref().unwrap_or("99")))
                    .then(a.task.priority.cmp(&b.task.priority))
                    .then_with(|| a.key.cmp(&b.key))
            });
        }
        map
    }

    fn reminders_by_day(&self, days: &[String], cx: &App) -> HashMap<String, Vec<ReminderDay>> {
        let organize = self.organize.read(cx);
        let dismissed = &organize.notifications.dismissed;
        let (first, last) = (&days[0], &days[days.len() - 1]);
        let mut map: HashMap<String, Vec<ReminderDay>> = HashMap::new();
        for reminder in organize.reminders.iter() {
            let rule = reminder.recurrence.as_deref().and_then(note_model::recurrence::parse_recurrence);
            let dates = match &rule {
                Some(rule) => note_model::recurrence::occurrences(rule, &reminder.date, first, last, 400),
                None if reminder.date.as_str() >= first.as_str() && reminder.date.as_str() <= last.as_str() => vec![reminder.date.clone()],
                None => Vec::new(),
            };
            for day in dates {
                let id = reminder_id(reminder, &day);
                map.entry(day.clone()).or_default().push(ReminderDay {
                    key: format!("{id}@{}", reminder.from),
                    done: dismissed.contains_key(&id),
                    id,
                    reminder: reminder.clone(),
                    day,
                });
            }
        }
        map
    }

    /// The day and time under a window point, in the grid or the all-day row.
    fn point_at(&self, position: Point<Pixels>, days: &[String]) -> Option<Point2> {
        let grid = self.columns.get();
        if grid.size.width <= px(0.) {
            return None;
        }
        let column = ((position.x - grid.left()) / (grid.size.width / days.len() as f32)).floor() as i64;
        if column < 0 || column >= days.len() as i64 {
            return None;
        }
        let day = days[column as usize].clone();
        let row = self.all_day.get();
        if row.size.height > px(0.) && position.y >= row.top() && position.y <= row.bottom() {
            return Some(Point2 { day, minutes: None });
        }
        let view = self.viewport.get();
        if position.y < view.top() {
            return Some(Point2 { day, minutes: None });
        }
        let hour = self.hour(days.len());
        Some(Point2 { day, minutes: Some(f64::from(f32::from(position.y - grid.top())) / hour as f64 * 60.) })
    }

    fn autoscroll(&self, y: Pixels) {
        let view = self.viewport.get();
        let offset = self.scroll.offset();
        if y < view.top() + px(24.) {
            self.scroll.set_offset(point(offset.x, (offset.y + px(12.)).min(px(0.))));
        } else if y > view.bottom() - px(24.) {
            self.scroll.set_offset(point(offset.x, offset.y - px(12.)));
        }
    }

    fn begin(&mut self, gesture: Gesture, cx: &mut Context<Self>) {
        self.gesture = Some(gesture);
        self.menu = None;
        cx.notify();
    }

    fn pointer_moved(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(gesture) = self.gesture.clone() else { return };
        let days = self.days_in(Self::monday(cx));
        let point = self.point_at(position, &days);
        self.autoscroll(position.y);
        let moved = |start: Point<Pixels>| {
            let d = position - start;
            (f32::from(d.x).powi(2) + f32::from(d.y).powi(2)).sqrt() > 4.
        };
        let next = match gesture {
            Gesture::Move { occurrence, start, grab, length, moved: was, day, minutes, all_day } => {
                let moved = was || moved(start);
                match point {
                    Some(p) => {
                        let minutes = p.minutes.map_or(minutes, |m| snap_minutes(m - grab, 15));
                        Gesture::Move { occurrence, start, grab, length, moved, day: p.day, minutes, all_day: p.minutes.is_none() }
                    }
                    None => Gesture::Move { occurrence, start, grab, length, moved, day, minutes, all_day },
                }
            }
            Gesture::Resize { occurrence, start, end, .. } => {
                let minutes = point.and_then(|p| p.minutes).unwrap_or(end as f64);
                let snapped = snap_minutes(minutes, 15);
                let end = (start + 15).max((24 * 60).min(snapped + if snapped == start { 15 } else { 0 }));
                Gesture::Resize { occurrence, start, end, moved: true }
            }
            Gesture::Create { day, anchor, from, to, moved } => match point {
                Some(Point2 { day: d, minutes: Some(m) }) if d == day => {
                    let minutes = ((m / 15.).round() as i64 * 15).clamp(0, 24 * 60);
                    let (from, to) = (anchor.min(minutes), if minutes < anchor { anchor + 15 } else { (anchor + 15).max(minutes) });
                    Gesture::Create { day, anchor, from, to, moved: moved || minutes != anchor }
                }
                _ => Gesture::Create { day, anchor, from, to, moved },
            },
            Gesture::Reminder { occurrence, start, grab, moved: was, day, minutes } => {
                let moved = was || moved(start);
                match point {
                    Some(p) => {
                        let minutes = p.minutes.map_or(minutes, |m| snap_minutes(m - grab, 15));
                        Gesture::Reminder { occurrence, start, grab, moved, day: p.day, minutes }
                    }
                    None => Gesture::Reminder { occurrence, start, grab, moved, day, minutes },
                }
            }
        };
        self.gesture = Some(next);
        cx.notify();
    }

    fn pointer_up(&mut self, cx: &mut Context<Self>) {
        let Some(gesture) = self.gesture.take() else { return };
        cx.notify();
        match gesture {
            Gesture::Reminder { occurrence, moved, day, minutes, .. } => {
                if !moved {
                    cx.emit(CalendarEvent::OpenNote { path: occurrence.reminder.path.clone(), offset: occurrence.reminder.from });
                } else if occurrence.reminder.date != day || occurrence.reminder.time != time_of(minutes) {
                    self.move_reminder(&occurrence.reminder, &day, &time_of(minutes), cx);
                }
            }
            Gesture::Move { occurrence, moved, day, minutes, all_day, .. } => {
                if !moved {
                    cx.emit(CalendarEvent::Open(occurrence.task.reference(), occurrence.recurring.then(|| occurrence.day.clone())));
                    return;
                }
                self.place(&occurrence, &day, if all_day { None } else { Some(time_of(minutes)) }, cx);
            }
            Gesture::Resize { occurrence, start, end, moved } => {
                let length = (end - start) as u32;
                if !moved || length as i64 == occurrence.duration.map_or(DEFAULT_MINUTES, |d| d as i64) {
                    return;
                }
                if occurrence.recurring {
                    self.retime(&occurrence, None, None, Some(length), cx);
                } else {
                    self.update(&occurrence.task.reference(), TaskPatch { duration: Some(Some(length)), ..TaskPatch::default() }, cx);
                }
            }
            Gesture::Create { day, from, to, moved, .. } => {
                let inbox = self.organize.read(cx).index.inbox.clone();
                cx.emit(CalendarEvent::Add(QuickAddDefaults {
                    project: inbox,
                    schedule: Schedule {
                        date: Some(day),
                        time: Some(time_of(from)),
                        duration: moved.then_some((to - from) as u32),
                        recurrence: None,
                    },
                    ..QuickAddDefaults::default()
                }));
            }
        }
    }

    fn update(&mut self, task: &TaskRef, patch: TaskPatch, cx: &mut Context<Self>) {
        if let Err(error) = self.organize.update(cx, |o, cx| o.act(true, cx, |a| a.update(task, &patch, None))) {
            cx.emit(CalendarEvent::Error(error));
        }
    }

    /// A finished move: a one-off task changes; a routine's occurrence moves or retimes.
    fn place(&mut self, occurrence: &Occurrence, day: &str, time: Option<String>, cx: &mut Context<Self>) {
        if !occurrence.recurring {
            if occurrence.task.date.as_deref() != Some(day) || occurrence.task.time != time {
                self.update(
                    &occurrence.task.reference(),
                    TaskPatch { date: Some(Some(day.to_owned())), time: Some(time), ..TaskPatch::default() },
                    cx,
                );
            }
            return;
        }
        // A routine keeps a time: dropping it on the all-day row only changes its day.
        let at = time.or_else(|| occurrence.time.clone());
        if day == occurrence.date && at == occurrence.time {
            return;
        }
        self.retime(occurrence, (day != occurrence.date).then(|| day.to_owned()), at, None, cx);
    }

    /// `retime`: another day moves that day only; otherwise asks how far.
    fn retime(
        &mut self,
        occurrence: &Occurrence,
        date: Option<String>,
        time: Option<String>,
        duration: Option<u32>,
        cx: &mut Context<Self>,
    ) {
        if let Some(date) = date {
            let task = occurrence.task.reference();
            let moved = (Some(date), time.clone(), duration);
            if let Err(error) = self.organize.update(cx, |o, cx| o.act(true, cx, |a| a.reschedule(&task, &occurrence.day, Some(moved)))) {
                cx.emit(CalendarEvent::Error(error));
            }
            return;
        }
        cx.emit(CalendarEvent::Scope(ScopeRequest { occurrence: occurrence.clone(), time, duration }));
    }

    fn toggle(&mut self, occurrence: &Occurrence, cx: &mut Context<Self>) {
        let task = occurrence.task.reference();
        let day = occurrence.recurring.then(|| occurrence.day.clone());
        let today = clock::today();
        let was = occurrence.done;
        let title = display_title(&occurrence.task.title);
        match self.organize.update(cx, |o, cx| o.act(true, cx, |a| a.toggle(&task, day.as_deref()))) {
            Ok(done) if !was && done.completed => {
                let text = if occurrence.recurring {
                    format!("Completed · {title} · {}", day_label(&occurrence.day, &today))
                } else {
                    format!("Completed · {title}")
                };
                cx.emit(CalendarEvent::Notice(Notice { text, undo: Some(Undo::Completion(done.undo)) }));
            }
            Ok(_) => {}
            Err(error) => cx.emit(CalendarEvent::Error(error)),
        }
    }

    fn skip(&mut self, occurrence: &Occurrence, skipped: bool, cx: &mut Context<Self>) {
        let task = occurrence.task.reference();
        match self.organize.update(cx, |o, cx| o.act(true, cx, |a| a.skip(&task, &occurrence.day, skipped))) {
            Ok(()) if skipped => cx.emit(CalendarEvent::Notice(Notice {
                text: format!("Skipped {} · {}", display_title(&occurrence.task.title), day_label(&occurrence.day, &clock::today())),
                undo: Some(Undo::Skip { task, day: occurrence.day.clone() }),
            })),
            Ok(()) => {}
            Err(error) => cx.emit(CalendarEvent::Error(error)),
        }
    }

    fn restore(&mut self, occurrence: &Occurrence, cx: &mut Context<Self>) {
        let task = occurrence.task.reference();
        if let Err(error) = self.organize.update(cx, |o, cx| o.act(true, cx, |a| a.reschedule(&task, &occurrence.day, None))) {
            cx.emit(CalendarEvent::Error(error));
        }
    }

    fn reset_day(&mut self, day: &str, cx: &mut Context<Self>) {
        let organize = self.organize.clone();
        let (tasks, ledger) = organize.update(cx, |o, _| (o.index.tasks.clone(), o.ledger()));
        let skipped: Vec<Occurrence> = occurrences_in(&tasks, ledger.as_ref(), day, day).into_iter().filter(|o| o.skipped).collect();
        let day = day.to_owned();
        let result = self.organize.update(cx, |o, cx| {
            o.act(true, cx, |a| {
                for item in &skipped {
                    a.skip(&item.task.reference(), &item.day, false)?;
                }
                a.reset_day(&day)
            })
        });
        match result {
            Ok(()) => cx.emit(CalendarEvent::Notice(Notice::text(format!("{} is back to its routine", day_label(&day, &clock::today()))))),
            Err(error) => cx.emit(CalendarEvent::Error(error)),
        }
    }

    fn move_reminder(&mut self, reminder: &ReminderEntry, day: &str, time: &str, cx: &mut Context<Self>) {
        let reminder = reminder.clone();
        let (day, time) = (day.to_owned(), time.to_owned());
        let result = self.organize.update(cx, |o, cx| {
            o.act(false, cx, |a| {
                organize::actions::edit_note(a.notes, &reminder.path, |content| move_reminder(content, &reminder, &day, &time))
            })
        });
        if let Err(error) = result {
            cx.emit(CalendarEvent::Error(error));
        }
    }

    fn drop_task(&mut self, dragged: &DraggedTask, point: Option<Point2>, cx: &mut Context<Self>) {
        self.external = None;
        let index = self.organize.read(cx).index.clone();
        let (Some(task), Some(point)) = (index.find(&dragged.task), point) else { return };
        let patch = if self.mode == CalendarMode::Month || point.minutes.is_none() {
            TaskPatch {
                date: Some(Some(point.day)),
                time: if self.mode == CalendarMode::Month { None } else { Some(None) },
                ..TaskPatch::default()
            }
        } else {
            TaskPatch {
                date: Some(Some(point.day)),
                time: Some(Some(time_of(snap_minutes(point.minutes.unwrap_or(0.), 15)))),
                ..TaskPatch::default()
            }
        };
        self.update(&task.reference(), patch, cx);
    }

    // Verification runs.

    pub fn mode_for_test(&self) -> (CalendarMode, String) {
        (self.mode, self.anchor.clone())
    }

    /// Ask chat: these days, as a Tasks chip in the current chat.
    pub fn ask_chat(&mut self, cx: &mut Context<Self>) {
        let (from, to, label) = self.chat_range(cx);
        cx.emit(CalendarEvent::AskChat { from, to, label });
    }

    pub fn place_for_test(&mut self, title: &str, day: &str, time: Option<&str>, cx: &mut Context<Self>) {
        let days = vec![day.to_owned()];
        let found = self.by_day(&days, cx).remove(day).unwrap_or_default().into_iter().find(|o| display_title(&o.task.title) == title);
        if let Some(occurrence) = found {
            self.place(&occurrence, day, time.map(str::to_owned), cx);
        }
    }

    pub fn resize_for_test(&mut self, title: &str, day: &str, minutes: u32, cx: &mut Context<Self>) {
        let days = vec![day.to_owned()];
        let found = self.by_day(&days, cx).remove(day).unwrap_or_default().into_iter().find(|o| display_title(&o.task.title) == title);
        if let Some(occurrence) = found {
            let start = minutes_of(occurrence.time.as_deref().unwrap_or("09:00"));
            self.gesture = Some(Gesture::Resize { occurrence, start, end: start + minutes as i64, moved: true });
            self.pointer_up(cx);
        }
    }

    pub fn skip_for_test(&mut self, title: &str, day: &str, skipped: bool, cx: &mut Context<Self>) {
        let days = vec![day.to_owned()];
        let found = self.by_day(&days, cx).remove(day).unwrap_or_default().into_iter().find(|o| display_title(&o.task.title) == title);
        if let Some(occurrence) = found {
            self.skip(&occurrence, skipped, cx);
        }
    }

    pub fn reset_day_for_test(&mut self, day: &str, cx: &mut Context<Self>) {
        self.reset_day(day, cx);
    }

    pub fn toggle_for_test(&mut self, title: &str, day: &str, cx: &mut Context<Self>) {
        let days = vec![day.to_owned()];
        let found = self.by_day(&days, cx).remove(day).unwrap_or_default().into_iter().find(|o| display_title(&o.task.title) == title);
        if let Some(occurrence) = found {
            self.toggle(&occurrence, cx);
        }
    }

    /// The day's blocks as drawn: (title, top, height, left fraction, width fraction, grouped).
    pub fn blocks_for_test(&mut self, day: &str, cx: &mut Context<Self>) -> Vec<(String, String)> {
        let days = vec![day.to_owned()];
        self.by_day(&days, cx)
            .remove(day)
            .unwrap_or_default()
            .into_iter()
            .map(|o| {
                (
                    display_title(&o.task.title),
                    format!(
                        "{}{}{}",
                        o.time.unwrap_or_default(),
                        if o.done { " done" } else { "" },
                        if o.skipped { " skipped" } else { "" }
                    ),
                )
            })
            .collect()
    }

    pub fn create_for_test(&mut self, day: &str, from: &str, to: &str, cx: &mut Context<Self>) {
        let (from, to) = (minutes_of(from), minutes_of(to));
        self.gesture = Some(Gesture::Create { day: day.to_owned(), anchor: from, from, to, moved: true });
        self.pointer_up(cx);
    }
}

/// `moveReminder`: a reminder to another date and time, keeping its text.
fn move_reminder(content: &str, reminder: &ReminderEntry, date: &str, time: &str) -> Result<String, String> {
    let head = format!("{} {} {}", note_model::reminders::REMINDER_PREFIX, reminder.date, reminder.time);
    let mut at = content.get(reminder.from..).filter(|rest| rest.starts_with(&head)).map(|_| reminder.from);
    if at.is_none() {
        // The note changed above it: the same reminder nearest its old place.
        let mut best = usize::MAX;
        for (index, _) in content.match_indices(&head) {
            let distance = index.abs_diff(reminder.from);
            if distance < best && content[index + head.len()..].trim_start().starts_with(&reminder.text) {
                best = distance;
                at = Some(index);
            }
        }
    }
    let at = at.ok_or("This reminder changed in its note. Try again.")?;
    Ok(format!("{}{} {date} {time}{}", &content[..at], note_model::reminders::REMINDER_PREFIX, &content[at + head.len()..]))
}

/// Where each block draws (`stack`): a block shorter than a readable card
/// pushes the next down rather than running into it.
fn stack(
    items: &[&Occurrence],
    placed: &HashMap<String, ItemPlacement>,
    hour: f32,
    cards: &[(f32, f32, f32, f32)],
    resize: Option<(&str, i64)>,
) -> HashMap<String, (f32, f32)> {
    let mut spots = HashMap::new();
    let mut drawn: Vec<(f32, f32, f32)> = Vec::new();
    let moment = |o: &Occurrence| o.duration.is_none_or(|d| d == 0);
    let mut ordered: Vec<&&Occurrence> = items.iter().collect();
    ordered.sort_by(|a, b| {
        minutes_of(a.time.as_deref().unwrap_or(""))
            .cmp(&minutes_of(b.time.as_deref().unwrap_or("")))
            .then(moment(b).cmp(&moment(a)))
            .then(b.duration.unwrap_or(0).cmp(&a.duration.unwrap_or(0)))
            .then_with(|| a.key.cmp(&b.key))
    });
    for item in ordered {
        let place = placed.get(&item.key);
        let (start, end) = block(item, resize);
        let (from, to) = place.map_or((0., 1.), |p| (p.column as f32 / p.columns as f32, (p.column + p.span) as f32 / p.columns as f32));
        let natural = start as f32 * hour / 60.;
        let beside = |rf: f32, rt: f32| rf < to - 1e-6 && from < rt - 1e-6;
        let mut floor = f32::NEG_INFINITY;
        if place.is_none_or(|p| p.depth == 0) {
            for (rf, rt, bottom) in &drawn {
                if beside(*rf, *rt) {
                    floor = floor.max(*bottom);
                }
            }
        }
        for (cf, ct, top, bottom) in cards {
            if beside(*cf, *ct) && *top <= natural {
                floor = floor.max(*bottom);
            }
        }
        let top = natural.max(floor + 1.);
        let height = MIN_EVENT_HEIGHT.max(end as f32 * hour / 60. - 2. - top);
        drawn.push((from, to, top + height));
        spots.insert(item.key.clone(), (top, height));
    }
    spots
}

/// A changed block's old place under the pending proposal: a dashed
/// outline saying where it was, with its row's number.
fn was_outline(
    item: &Occurrence,
    change: &organize::proposal::Change,
    placed: &HashMap<String, ItemPlacement>,
    spots: &HashMap<String, (f32, f32)>,
    column_width: f32,
    pal: ::ui::Colors,
) -> AnyElement {
    let place = placed.get(&item.key).copied().unwrap_or(ItemPlacement { column: 0, span: 1, columns: 1, cluster: 0, depth: 0 });
    let (start, _) = block(item, None);
    let (top, height) = spots.get(&item.key).copied().unwrap_or((start as f32, MIN_EVENT_HEIGHT));
    let pixels = place.span as f32 / place.columns as f32 * column_width - 3.;
    let was = change.was.as_ref().map(|s| s.short()).unwrap_or_default();
    div()
        .id(SharedString::from(format!("event-was-{}", item.key)))
        .absolute()
        .top(px(top))
        .h(px(height))
        .left(relative(place.column as f32 / place.columns as f32))
        .ml(px(1.))
        .w(px(pixels.max(8.)))
        .flex()
        .items_start()
        .gap(px(5.))
        .px(px(5.))
        .py(px(1.))
        .overflow_hidden()
        .rounded(px(6.))
        .border_1()
        .border_dashed()
        .border_color(pal.input)
        .text_size(px(11.))
        .line_height(px(EVENT_LINE))
        .text_color(pal.muted_foreground)
        .tooltip(::ui::tip(format!("{} · was {was} · proposed #{}", display_title(&item.task.title), change.number)))
        .child(div().min_w_0().truncate().child(format!("was {was}")))
        .into_any_element()
}

/// Where the pending proposal puts a block: its title and time, with the
/// number of its row in the chat's card.
fn proposed_block(change: &organize::proposal::Change, start: i64, length: u32, hour: f32, pal: ::ui::Colors) -> AnyElement {
    let end = start + i64::from(length);
    div()
        .id(SharedString::from(format!("event-proposed-{}", change.number)))
        .absolute()
        .top(px(start as f32 * hour / 60.))
        .h(px((length as f32 * hour / 60. - 2.).max(MIN_EVENT_HEIGHT)))
        .left(px(1.))
        .w(relative(0.62))
        .flex()
        .items_start()
        .gap(px(5.))
        .px(px(5.))
        .py(px(2.))
        .overflow_hidden()
        .rounded(px(6.))
        .bg(::ui::mix(pal.document, pal.accent, 0.3))
        .border_1()
        .border_color(pal.accent)
        .text_size(px(12.))
        .line_height(px(EVENT_LINE))
        .text_color(pal.foreground)
        .tooltip(::ui::tip(format!(
            "Proposed #{}: {} · {}–{}{}",
            change.number,
            change.title,
            time_label(&time_of(start)),
            time_label(&time_of(end.min(24 * 60 - 1))),
            if change.note.is_empty() { String::new() } else { format!(" · {}", change.note) }
        )))
        .child(
            div()
                .flex_none()
                .mt(px(1.))
                .size(px(16.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.))
                .font_weight(FontWeight::BOLD)
                .bg(pal.accent)
                .text_color(pal.background)
                .child(change.number.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(change.title.clone()))
                .child(div().text_size(px(11.)).truncate().child(format!(
                    "{}–{}",
                    compact_time(&time_of(start)),
                    compact_time(&time_of(end.min(24 * 60 - 1)))
                ))),
        )
        .into_any_element()
}

fn block(item: &Occurrence, resize: Option<(&str, i64)>) -> (i64, i64) {
    let start = minutes_of(item.time.as_deref().unwrap_or("00:00"));
    let length = match resize {
        Some((key, length)) if key == item.key => length,
        _ => item.duration.unwrap_or(0) as i64,
    };
    (start, (start + length).min(24 * 60))
}

impl CalendarView {
    /// A press on the box doesn't start dragging its block.
    fn checkbox(&self, item: &Occurrence, size: f32, pal: ::ui::Colors, cx: &mut Context<Self>) -> Div {
        let occurrence = item.clone();
        let label = format!(
            "{} {}{}",
            if item.done { "Reopen" } else { "Complete" },
            display_title(&item.task.title),
            if item.recurring { format!(", {}", long_day(&item.day)) } else { String::new() }
        );
        div().flex_none().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(
            ui::checkbox(SharedString::from(format!("cal-check-{}", item.key)), item.done, item.task.priority, size, pal)
                .disabled(item.skipped)
                .tooltip(label)
                .on_change(cx.listener(move |this, _: &bool, _, cx| {
                    cx.stop_propagation();
                    this.toggle(&occurrence, cx);
                })),
        )
    }

    fn open_menu(&mut self, at: Point<Pixels>, day: String, occurrence: Option<Occurrence>, cx: &mut Context<Self>) {
        self.menu = Some(Menu { at, day, occurrence });
        self.list = None;
        cx.notify();
    }

    /// A "N more" list, at the click; the click that closed it leaves it
    /// closed (`ui::press`).
    fn open_list(
        &mut self,
        key: String,
        event: &ClickEvent,
        heading: String,
        entries: Vec<Entry>,
        day: String,
        skipped: bool,
        cx: &mut Context<Self>,
    ) {
        if ::ui::press::reopens_click(&format!("cal-list:{key}"), event) {
            return;
        }
        let at = event.position();
        self.list = Some(OpenList { key, at, heading, entries, day, skipped });
        self.menu = None;
        cx.notify();
    }

    /// The header's title: "Nov 1 – 7", "Thursday, November 5", "November 2026".
    fn heading(&self, days: &[String]) -> String {
        match self.mode {
            CalendarMode::Month => month_year(&format!("{}-01", &self.anchor[..7])),
            CalendarMode::Day => {
                organize::time::long_date(&self.anchor).rsplit_once(", ").map_or_else(|| self.anchor.clone(), |(day, _)| day.to_owned())
            }
            _ => {
                let (first, last) = (&days[0], &days[days.len() - 1]);
                let short = |d: &str| long_day(d).split(", ").last().unwrap_or("").to_owned();
                if first[..7] == last[..7] {
                    format!(
                        "{} – {}",
                        short(first),
                        parse_day(last).map(|d| note_model::calendar::parts(d).2.to_string()).unwrap_or_default()
                    )
                } else {
                    format!("{} – {}", short(first), short(last))
                }
            }
        }
    }

    /// The header's muted line: the week's number, planned hours and share
    /// done; a day's time left or planned; a month's hours and the week's one-offs.
    fn subtitle(&mut self, days: &[String], cx: &mut Context<Self>) -> String {
        let (index, ledger) = self.organize.update(cx, |o, _| (o.index.clone(), o.ledger()));
        let today = clock::today();
        let now = clock::minutes_now();
        let all = occurrences_in(&index.tasks, ledger.as_ref(), &days[0], &days[days.len() - 1]);
        let in_month: Vec<String> = if self.mode == CalendarMode::Month {
            days.iter().filter(|d| d[..7] == self.anchor[..7]).cloned().collect()
        } else {
            days.to_vec()
        };
        let plans: Vec<organize::screens::DayPlan> =
            in_month.iter().map(|d| organize::screens::day_plan(&all, &index, d, &today, now)).collect();
        let planned: u32 = plans.iter().map(|p| p.planned).sum();
        let done: u32 = plans.iter().map(|p| p.done).sum();
        let share = if planned == 0 { String::new() } else { format!(" · {:.0}% done", done as f32 / planned as f32 * 100.) };
        match self.mode {
            CalendarMode::Week => {
                format!("Week {} · {} planned{share}", organize::format::iso_week(&days[days.len() / 2]), pieces::hours_label(planned))
            }
            CalendarMode::Three => format!("{} planned{share}", pieces::hours_label(planned)),
            CalendarMode::Day if days[0] == today => {
                let left: i64 = all
                    .iter()
                    .filter(|o| o.date == today && !o.skipped && !o.done)
                    .filter_map(blocks::span)
                    .map(|(s, e)| (e - s.max(now)).max(0))
                    .sum();
                if left > 0 { format!("{} · {} left", clock::clock_time(), pieces::minutes_label(left)) } else { clock::clock_time() }
            }
            CalendarMode::Day => {
                if planned > 0 {
                    format!("{} planned", pieces::hours_label(planned))
                } else {
                    String::new()
                }
            }
            CalendarMode::Month => {
                let week = week_start(&today, Self::monday(cx));
                let end = add_days(&week, 6);
                let one_offs = index
                    .tasks
                    .iter()
                    .filter(|t| {
                        !t.completed && t.recurrence.is_none() && t.date.as_deref().is_some_and(|d| d >= week.as_str() && d <= end.as_str())
                    })
                    .count();
                format!("{} planned · {one_offs} one-off{} this week", pieces::hours_label(planned), if one_offs == 1 { "" } else { "s" })
            }
        }
    }

    fn render_header(&mut self, days: &[String], pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let tray = self.tray_open(cx);
        let today = clock::today();
        let replan = days.contains(&today);
        let replan_bounds = self.replan.clone();
        let subtitle = self.subtitle(days, cx);
        let modes = ::ui::Segmented::new("cal-mode")
            .segments(CalendarMode::ALL.map(|mode| mode.label()))
            .selected(CalendarMode::ALL.iter().position(|mode| *mode == self.mode).unwrap_or(0))
            .small()
            .on_change(cx.listener(|this, index: &usize, _, cx| {
                let mode = CalendarMode::ALL[*index];
                this.patch(patch("mode", Value::String(mode.id().into())), cx)
            }));
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .min_h(px(54.))
            .px(px(14.))
            .py(px(8.))
            .border_b_1()
            .border_color(pal.border)
            .child(
                ::ui::Button::new("cal-nav")
                    .icon("panel-left")
                    .quiet()
                    .tooltip("Show or hide the sidebar")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(CalendarEvent::ToggleNav))),
            )
            .when(!self.side_panel, |d| {
                d.child(
                    ::ui::Button::new("cal-tray")
                        .icon("list-todo")
                        .quiet()
                        .selected(tray)
                        .tooltip("Unscheduled tasks")
                        .on_click(cx.listener(move |this, _, _, cx| this.patch(patch("tray", Value::Bool(!tray)), cx))),
                )
            })
            .child(
                ::ui::Button::new("cal-today")
                    .label("Today")
                    .outline()
                    .small()
                    .mx(px(4.))
                    .on_click(cx.listener(|this, _, _, cx| this.patch(patch("anchor", Value::String(clock::today())), cx))),
            )
            .child(
                ::ui::Button::new("cal-previous")
                    .icon("chevron-left")
                    .quiet()
                    .small()
                    .tooltip("Previous")
                    .on_click(cx.listener(|this, _, _, cx| this.step(-1, cx))),
            )
            .child(
                ::ui::Button::new("cal-next")
                    .icon("chevron-right")
                    .quiet()
                    .small()
                    .tooltip("Next")
                    .on_click(cx.listener(|this, _, _, cx| this.step(1, cx))),
            )
            .child(
                div().ml(px(8.)).flex_none().whitespace_nowrap().text_size(px(19.)).font_weight(FontWeight::BOLD).child(self.heading(days)),
            )
            .child(div().ml(px(8.)).min_w_0().truncate().pt(px(3.)).text_size(px(12.5)).text_color(pal.muted_foreground).child(subtitle))
            .child(div().flex_1())
            .when(replan, |d| {
                d.child(
                    div().relative().child(::ui::measure(replan_bounds)).child(
                        ::ui::Button::new("cal-replan")
                            .label("Re-plan")
                            .ghost()
                            .small()
                            .open(self.replan_open)
                            .tooltip("Re-plan the rest of today")
                            .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                                // The Tasks pane's Re-plan menu (`tasks`).
                                if ::ui::press::reopens_click("tasks-replan", event) {
                                    return;
                                }
                                let b = this.replan.get();
                                cx.emit(CalendarEvent::Replan(point(b.right() - px(260.), b.bottom() + px(4.))));
                            })),
                    ),
                )
            })
            .child(
                ::ui::Button::new("cal-ask-chat")
                    .label(format!("Ask {}", crate::host::chat_target(cx)))
                    .outline()
                    .small()
                    .mr(px(6.))
                    .tooltip("Open chat with these days' tasks attached, and a guide to changing them")
                    .on_click(cx.listener(|this, _, _, cx| this.ask_chat(cx))),
            )
            .child(modes)
            .into_any_element()
    }

    fn tray_open(&self, cx: &App) -> bool {
        if self.side_panel {
            return false;
        }
        self.tray.unwrap_or_else(|| {
            let organize = self.organize.read(cx);
            let today = clock::today();
            organize.index.tasks.iter().any(|t| {
                !t.completed
                    && (t.date.is_none() || (t.time.is_none() && t.rule.is_none() && t.date.as_deref().unwrap_or("") < today.as_str()))
            })
        })
    }

    fn render_tray(&mut self, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let organize = self.organize.clone();
        let (index, ledger) = organize.update(cx, |o, _| (o.index.clone(), o.ledger()));
        let today = clock::today();
        let open: Vec<Arc<TaskEntry>> = index.tasks.iter().filter(|t| !t.completed).cloned().collect();
        let mut overdue: Vec<Arc<TaskEntry>> = open
            .iter()
            .filter(|t| t.time.is_none() && open_date(t, ledger.as_ref(), &today).as_deref().unwrap_or("9999") < today.as_str())
            .cloned()
            .collect();
        overdue.sort_by(|a, b| a.date.cmp(&b.date).then_with(|| a.time.cmp(&b.time)));
        let undated: Vec<Arc<TaskEntry>> = open.iter().filter(|t| t.date.is_none()).cloned().collect();
        let group = |this: &mut Self,
                     title: &'static str,
                     overdue: bool,
                     tasks: Vec<Arc<TaskEntry>>,
                     empty: Option<&'static str>,
                     cx: &mut Context<Self>| {
            let count = tasks.len();
            let rows: Vec<AnyElement> = tasks
                .into_iter()
                .map(|task| {
                    let project =
                        index.project(&task.path).map(|p| if p.inbox { "Inbox".to_owned() } else { p.name.clone() }).unwrap_or_default();
                    let small =
                        format!("{}{project}", task.date.as_ref().map_or(String::new(), |d| format!("{} · ", day_label(d, &today))));
                    let title = display_title(&task.title);
                    let dragged = DraggedTask { task: task.reference(), title: title.clone() };
                    let (open, complete) = (task.reference(), task.clone());
                    let ledger = ledger.clone();
                    div()
                        .id(SharedString::from(format!("tray-{}", task.key())))
                        .flex()
                        .items_start()
                        .gap(px(8.))
                        .p(px(6.))
                        .rounded(px(6.))
                        .cursor_grab()
                        .hover(move |s| s.bg(pal.list_hover).text_color(pal.list_hover_foreground))
                        .child(
                            ui::checkbox(SharedString::from(format!("tray-check-{}", task.key())), false, task.priority, 18., pal)
                                .on_change(cx.listener(move |this, _: &bool, _, cx| {
                                    cx.stop_propagation();
                                    let occurrence = current_occurrence(&complete, ledger.as_ref(), &clock::today());
                                    this.toggle(&occurrence, cx);
                                })),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(div().line_height(px(18.)).child(ui::task_text(
                                    SharedString::from(format!("tray-title-{}", task.key())),
                                    &title,
                                    pal,
                                    None,
                                )))
                                .child(div().text_size(px(11.)).text_color(pal.muted_foreground).child(small)),
                        )
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(CalendarEvent::Open(open.clone(), None))))
                        .on_drag(dragged, |dragged, _, _, cx| drag_chip(dragged, cx))
                        .into_any_element()
                })
                .collect();
            let _ = this;
            div()
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(6.))
                        .mt(px(10.))
                        .mx(px(6.))
                        .mb(px(4.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if overdue { pal.danger } else { pal.muted_foreground })
                        .child(title)
                        .when(count > 0, |d| d.child(div().font_weight(FontWeight::NORMAL).child(count.to_string()))),
                )
                .when(count == 0 && empty.is_some(), |d| {
                    d.child(
                        div().py(px(8.)).px(px(32.)).text_size(px(12.)).text_color(pal.muted_foreground).child(empty.unwrap_or_default()),
                    )
                })
                .children(rows)
        };
        let ready = index.ready;
        let mut tray = div()
            .id("cal-tray-list")
            .w(px(220.))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .bg(pal.surface_sunken)
            .border_r_1()
            .border_color(pal.border)
            .pt(px(8.))
            .px(px(8.))
            .pb(px(24.));
        if !overdue.is_empty() {
            tray = tray.child(group(self, "Overdue", true, overdue, None, cx));
        }
        tray.child(group(
            self,
            "No date",
            false,
            undated,
            Some(if ready { "Tasks without a date appear here. Drag one onto the calendar to schedule it." } else { "Loading tasks…" }),
            cx,
        ))
        .into_any_element()
    }

    fn render_chip(&mut self, item: &Occurrence, month: bool, pal: ::ui::Colors, cx: &mut Context<Self>) -> Stateful<Div> {
        let color = pal.priority(item.task.priority);
        let event = if item.task.priority == 4 { pal.accent } else { color };
        let moving = matches!(&self.gesture, Some(Gesture::Move { occurrence, moved: true, .. }) if occurrence.key == item.key);
        let occurrence = item.clone();
        let menu_item = item.clone();
        div()
            .id(SharedString::from(format!("chip-{}", item.key)))
            .flex()
            .items_center()
            .gap(px(5.))
            .min_w_0()
            .px(px(6.))
            .py(px(2.))
            .rounded(px(5.))
            .text_size(px(12.))
            .line_height(px(16.))
            .bg(::ui::mix(pal.document, event, 0.22))
            .text_color(pal.foreground)
            .cursor_grab()
            .hover(move |s| s.bg(::ui::mix(pal.document, event, 0.30)))
            .when(item.done || moving, |d| d.opacity(if moving { 0.35 } else { 0.55 }))
            .when(item.skipped, |d| {
                d.opacity(0.4).bg(gpui_kit::transparent_black()).border_1().border_dashed().border_color(::ui::mix(
                    pal.document,
                    event,
                    0.55,
                ))
            })
            .child(self.checkbox(item, 14., pal, cx))
            .when(month && item.time.is_some(), |d| {
                d.child(
                    div()
                        .text_size(px(11.))
                        .text_color(pal.muted_foreground)
                        .whitespace_nowrap()
                        .child(compact_time(item.time.as_deref().unwrap_or(""))),
                )
            })
            .child(div().flex_1().min_w_0().truncate().when(item.done || item.skipped, |d| d.line_through()).child(ui::task_text(
                SharedString::from(format!("chip-title-{}", item.key)),
                &display_title(&item.task.title),
                pal,
                None,
            )))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_menu(event.position, menu_item.date.clone(), Some(menu_item.clone()), cx);
                }),
            )
            .when(!month, |d| {
                d.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        let start = occurrence.time.as_deref().map_or(9 * 60, minutes_of);
                        this.begin(
                            Gesture::Move {
                                occurrence: occurrence.clone(),
                                start: event.position,
                                grab: 0.,
                                length: occurrence.duration.map_or(DEFAULT_MINUTES, |d| d as i64),
                                moved: false,
                                day: occurrence.date.clone(),
                                minutes: start,
                                all_day: occurrence.time.is_none(),
                            },
                            cx,
                        );
                    }),
                )
            })
    }

    fn list_rows(&mut self, entries: &[Entry], day: &str, pal: ::ui::Colors, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut sorted = entries.to_vec();
        sorted.sort_by(|a, b| a.time().unwrap_or_default().cmp(&b.time().unwrap_or_default()));
        sorted
            .into_iter()
            .map(|entry| {
                let done = entry.done();
                let time = entry.time().map_or("All day".to_owned(), |t| time_label(&t));
                let title = entry.title();
                let key = entry.key().to_owned();
                let check: AnyElement = match &entry {
                    Entry::Task(o) => self.checkbox(o, 16., pal, cx).into_any_element(),
                    Entry::Reminder(_) => ::ui::Icon::new("bell").size_px(px(15.)).color(pal.accent).mx(px(1.)).into_any_element(),
                };
                let open = entry.clone();
                let menu = entry.clone();
                let day = day.to_owned();
                div()
                    .id(SharedString::from(format!("list-row-{key}")))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pl(px(8.))
                    .pr(px(4.))
                    .py(px(2.))
                    .rounded(px(6.))
                    .hover(move |s| s.bg(pal.list_hover))
                    .child(check)
                    .child(
                        div()
                            .id(SharedString::from(format!("list-open-{key}")))
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .px(px(4.))
                            .py(px(5.))
                            .cursor_pointer()
                            .child(div().flex_none().min_w(px(64.)).text_size(px(12.)).text_color(pal.muted_foreground).child(time))
                            .child(
                                div().min_w_0().truncate().when(done, |d| d.line_through().text_color(pal.muted_foreground)).child(title),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.list = None;
                                match &open {
                                    Entry::Task(o) => cx.emit(CalendarEvent::Open(o.task.reference(), o.recurring.then(|| o.day.clone()))),
                                    Entry::Reminder(r) => {
                                        cx.emit(CalendarEvent::OpenNote { path: r.reminder.path.clone(), offset: r.reminder.from })
                                    }
                                }
                                cx.notify();
                            })),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            if let Entry::Task(o) = &menu {
                                cx.stop_propagation();
                                this.open_menu(event.position, day.clone(), Some(o.clone()), cx);
                            }
                        }),
                    )
                    .into_any_element()
            })
            .collect()
    }

    fn render_list(&mut self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let list = self.list.clone()?;
        let weak = cx.entity().downgrade();
        let close = move |_: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |this, cx| {
                this.list = None;
                cx.notify();
            });
        };
        let today = clock::today();
        let rows: Vec<AnyElement> = if list.skipped {
            list.entries
                .iter()
                .filter_map(|e| match e {
                    Entry::Task(o) => Some(o.clone()),
                    _ => None,
                })
                .map(|o| {
                    let (open, restore) = (o.task.reference(), o.clone());
                    let open_day = o.recurring.then(|| o.day.clone());
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .pl(px(8.))
                        .pr(px(4.))
                        .py(px(2.))
                        .rounded(px(6.))
                        .hover(move |s| s.bg(pal.list_hover))
                        .child(
                            div()
                                .id(SharedString::from(format!("skipped-open-{}", o.key)))
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .gap(px(10.))
                                .px(px(4.))
                                .py(px(5.))
                                .cursor_pointer()
                                .child(
                                    div()
                                        .flex_none()
                                        .min_w(px(64.))
                                        .text_size(px(12.))
                                        .text_color(pal.muted_foreground)
                                        .child(o.time.as_deref().map_or("All day".to_owned(), time_label)),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .line_through()
                                        .text_color(pal.muted_foreground)
                                        .child(display_title(&o.task.title)),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.list = None;
                                    cx.emit(CalendarEvent::Open(open.clone(), open_day.clone()));
                                })),
                        )
                        .child(
                            ::ui::Button::new(SharedString::from(format!("skipped-restore-{}", o.key)))
                                .label("Restore")
                                .icon("undo-2")
                                .secondary()
                                .xsmall()
                                .flex_none()
                                .mr(px(8.))
                                .on_click(cx.listener(move |this, _, _, cx| this.skip(&restore, false, cx))),
                        )
                        .into_any_element()
                })
                .collect()
        } else {
            self.list_rows(&list.entries, &list.day, pal, cx)
        };
        let count = list.entries.len();
        let day = list.day.clone();
        let footer: Option<AnyElement> = if list.skipped {
            Some(
                div()
                    .p(px(4.))
                    .border_t_1()
                    .border_color(pal.border)
                    .child(
                        ::ui::Button::new("list-reset")
                            .label(format!("Reset {} to routine", day_label(&day, &today)))
                            .ghost()
                            .small()
                            .w_full()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.list = None;
                                this.reset_day(&day, cx);
                            })),
                    )
                    .into_any_element(),
            )
        } else if self.mode != CalendarMode::Day {
            Some(
                div()
                    .p(px(4.))
                    .border_t_1()
                    .border_color(pal.border)
                    .child(::ui::Button::new("list-day").label("Open in day view").ghost().small().w_full().on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.list = None;
                            let mut state = patch("mode", Value::String("day".into()));
                            state.insert("anchor".into(), Value::String(day.clone()));
                            this.patch(state, cx);
                        },
                    )))
                    .into_any_element(),
            )
        } else {
            None
        };
        let surface = ::ui::Panel::popover()
            .w(px(340.))
            .max_h(px(520.))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    .px(px(14.))
                    .pt(px(12.))
                    .pb(px(8.))
                    .border_b_1()
                    .border_color(pal.border)
                    .child(div().flex_1().min_w_0().font_weight(FontWeight::SEMIBOLD).child(list.heading.clone()))
                    .child(div().text_size(px(12.)).text_color(pal.muted_foreground).child(if list.skipped {
                        count.to_string()
                    } else {
                        format!("{count} items")
                    })),
            )
            .child(div().id("list-rows").flex_1().min_h_0().overflow_y_scroll().p(px(4.)).children(rows))
            .children(footer);
        Some(::ui::popover_at(format!("cal-list:{}", list.key), list.at, surface, close).into_any_element())
    }

    fn render_menu(&mut self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.menu.clone()?;
        let weak = cx.entity().downgrade();
        let close = move |_: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |this, cx| {
                this.menu = None;
                cx.notify();
            });
        };
        let today = clock::today();
        let changed = self.changed_days(cx).contains(&menu.day);
        let mut surface = ::ui::Panel::popover().min_w(px(180.)).p(px(4.)).text_size(px(12.5));
        if let Some(o) = &menu.occurrence {
            let (open, toggle, skip, restore) = (o.task.reference(), o.clone(), o.clone(), o.clone());
            let open_day = o.recurring.then(|| o.day.clone());
            surface = surface.child(::ui::MenuRow::new("menu-open", "Open task").on_click(cx.listener(move |this, _, _, cx| {
                this.menu = None;
                cx.emit(CalendarEvent::Open(open.clone(), open_day.clone()));
            })));
            if !o.skipped {
                let label = format!("{}{}", if o.done { "Mark not done" } else { "Complete" }, if o.recurring { " this day" } else { "" });
                surface = surface.child(::ui::MenuRow::new("menu-toggle", label).on_click(cx.listener(move |this, _, _, cx| {
                    this.menu = None;
                    this.toggle(&toggle, cx);
                })));
            }
            if o.recurring {
                let skipped = o.skipped;
                surface = surface.child(
                    ::ui::MenuRow::new("menu-skip", if skipped { "Restore this day" } else { "Skip this day" })
                        .icon(if skipped { "undo-2" } else { "circle-slash" })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.menu = None;
                            this.skip(&skip, !skipped, cx);
                        })),
                );
                if o.changed {
                    surface = surface.child(::ui::MenuRow::new("menu-restore", "Back to its routine time").icon("undo-2").on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.menu = None;
                            this.restore(&restore, cx);
                        }),
                    ));
                }
            }
            surface = surface.child(div().h(px(1.)).my(px(3.)).mx(px(4.)).bg(pal.border));
        }
        let (reset_day, add_day) = (menu.day.clone(), menu.day.clone());
        surface = surface
            .child(
                ::ui::MenuRow::new("menu-reset", format!("Reset {} to routine", day_label(&menu.day, &today)))
                    .icon("undo-2")
                    .when(!changed, |d| d.opacity(0.5))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if changed {
                            this.menu = None;
                            this.reset_day(&reset_day, cx);
                        }
                    })),
            )
            .child(::ui::MenuRow::new("menu-add", format!("Add task on {}", day_label(&menu.day, &today))).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.menu = None;
                    let inbox = this.organize.read(cx).index.inbox.clone();
                    cx.emit(CalendarEvent::Add(QuickAddDefaults {
                        project: inbox,
                        schedule: Schedule { date: Some(add_day.clone()), ..Schedule::default() },
                        ..QuickAddDefaults::default()
                    }));
                },
            )));
        // A right-click menu: a right-click elsewhere opens it there.
        // press-outside: a right-click menu, no trigger to toggle.
        Some(::ui::popover_at("cal-menu", menu.at, surface, close).into_any_element())
    }

    fn changed_days(&mut self, cx: &mut Context<Self>) -> HashSet<String> {
        let days = self.days_in(Self::monday(cx));
        self.by_day(&days, cx).values().flatten().filter(|o| o.skipped || o.changed).flat_map(|o| [o.day.clone(), o.date.clone()]).collect()
    }

    /// Month: each day's planned hours as a bar by label (done % once
    /// past), its one-off tasks and reminders, and a count of its routines
    /// instead of every routine; days the chat's proposal changes carry its
    /// numbers. A click lists the day in the right panel; its date opens it
    /// in Day; a double click adds a task on it.
    fn render_month(&mut self, days: &[String], pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let by_day = self.by_day(days, cx);
        let reminders = self.reminders_by_day(days, cx);
        let index = self.organize.read(cx).index.clone();
        let proposal = self.organize.read(cx).pending_proposal().cloned();
        let today = clock::today();
        let now = clock::minutes_now();
        let month = self.anchor[..7].to_owned();
        let all: Vec<Occurrence> = by_day.values().flatten().cloned().collect();
        let chosen = self.selected_day.clone();
        let head = div().flex().flex_none().border_b_1().border_color(pal.border).children(days[..7].iter().map(|day| {
            div()
                .flex_1()
                .px(px(8.))
                .py(px(6.))
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.muted_foreground)
                .child(short_weekday(day).to_uppercase())
        }));
        let external = self.external.clone();
        let weeks = (0..6).map(|week| {
            div().flex_1().min_h_0().flex().children(days[week * 7..week * 7 + 7].iter().map(|day| {
                let plan = organize::screens::day_plan(&all, &index, day, &today, now);
                let day_reminders = reminders.get(day).cloned().unwrap_or_default();
                let inside = day[..7] == month;
                let past = day.as_str() < today.as_str();
                let is_today = *day == today;
                let selected = chosen.as_deref() == Some(day.as_str());
                let target = external.as_ref().is_some_and(|e| e.day == *day);
                let figure = if !inside || plan.planned == 0 {
                    String::new()
                } else if past || is_today && plan.done > 0 {
                    format!("{:.0}%", plan.share_done() * 100.)
                } else {
                    pieces::hours_label(plan.planned)
                };
                let shown = 2usize;
                let one_offs: Vec<AnyElement> = plan
                    .one_offs
                    .iter()
                    .filter(|o| !o.skipped)
                    .take(shown)
                    .map(|o| {
                        let open = o.task.reference();
                        let line = div()
                            .id(SharedString::from(format!("month-task-{}", o.key)))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .min_w_0()
                            .text_size(px(11.5))
                            .line_height(px(16.))
                            .cursor_pointer()
                            .when(o.done, |d| d.opacity(0.55))
                            .child(
                                pieces::label_dot(pieces::task_color(&o.task, &pal).unwrap_or(pal.foreground.opacity(0.6)))
                                    .size(px(5.))
                                    .rounded_full(),
                            )
                            .when_some(o.time.clone(), |d, t| {
                                d.child(div().flex_none().text_color(pal.muted_foreground).child(pieces::clock(minutes_of(&t))))
                            })
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .when(o.done, |d| d.line_through())
                                    .child(display_title(&o.task.title)),
                            )
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(CalendarEvent::Open(open.clone(), None))));
                        let dragged = DraggedTask { task: o.task.reference(), title: display_title(&o.task.title) };
                        line.on_drag(dragged, |dragged, _, _, cx| drag_chip(dragged, cx)).into_any_element()
                    })
                    .collect();
                let reminder_rows: Vec<AnyElement> = day_reminders
                    .iter()
                    .take(shown.saturating_sub(one_offs.len()))
                    .map(|r| {
                        let (path, offset) = (r.reminder.path.clone(), r.reminder.from);
                        div()
                            .id(SharedString::from(format!("month-reminder-{}", r.key)))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .min_w_0()
                            .text_size(px(11.5))
                            .line_height(px(16.))
                            .cursor_pointer()
                            .when(r.done, |d| d.opacity(0.55))
                            .child(::ui::Icon::new("bell").size_px(px(11.)).color(pal.muted_foreground))
                            .child(div().flex_none().text_color(pal.muted_foreground).child(compact_time(&r.reminder.time)))
                            .child(div().min_w_0().truncate().child(if r.reminder.text.is_empty() {
                                "Reminder".to_owned()
                            } else {
                                r.reminder.text.clone()
                            }))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(CalendarEvent::OpenNote { path: path.clone(), offset })))
                            .into_any_element()
                    })
                    .collect();
                let hidden = (plan.one_offs.iter().filter(|o| !o.skipped).count() + day_reminders.len())
                    .saturating_sub(one_offs.len() + reminder_rows.len());
                let more: Option<AnyElement> = (hidden > 0).then(|| {
                    let items: Vec<Occurrence> =
                        by_day.get(day).map(|l| l.iter().filter(|o| !o.skipped && !o.recurring).cloned().collect()).unwrap_or_default();
                    let entries: Vec<Entry> =
                        items.into_iter().map(Entry::Task).chain(day_reminders.iter().cloned().map(Entry::Reminder)).collect();
                    let day = day.clone();
                    ::ui::Button::new(SharedString::from(format!("month-more-{day}")))
                        .label(format!("{hidden} more"))
                        .quiet()
                        .xsmall()
                        .self_start()
                        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                            this.open_list(format!("month:{day}"), event, long_day(&day), entries.clone(), day.clone(), false, cx);
                        }))
                        .into_any_element()
                });
                // The pending proposal's rows that land on or leave this day.
                let marks: Vec<usize> = proposal
                    .as_ref()
                    .map(|p| {
                        p.changes
                            .iter()
                            .filter(|c| {
                                c.included
                                    && (c.now.as_ref().is_some_and(|n| n.date == *day) || c.was.as_ref().is_some_and(|w| w.date == *day))
                            })
                            .map(|c| c.number)
                            .collect()
                    })
                    .unwrap_or_default();
                let (date_day, add_day, menu_day, drop_day, pick_day) = (day.clone(), day.clone(), day.clone(), day.clone(), day.clone());
                div()
                    .id(SharedString::from(format!("month-cell-{day}")))
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h(px(84.))
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .pt(px(5.))
                    .px(px(7.))
                    .pb(px(5.))
                    .border_r_1()
                    .border_b_1()
                    .border_color(pal.border)
                    .overflow_hidden()
                    .cursor_pointer()
                    .when(!inside, |d| d.bg(pal.surface_sunken.opacity(0.6)))
                    .when(selected, |d| d.bg(pal.accent.opacity(0.06)))
                    .when(target, |d| d.bg(pal.drop_target))
                    .when(selected, |d| {
                        d.child(div().absolute().inset_0().border_2().border_color(::ui::mix(pal.document, pal.accent, 0.7)))
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(
                                div()
                                    .id(SharedString::from(format!("month-date-{day}")))
                                    .flex_none()
                                    .min_w(px(20.))
                                    .h(px(20.))
                                    .px(px(4.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(5.))
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(if is_today {
                                        pal.background
                                    } else if inside {
                                        pal.foreground
                                    } else {
                                        pal.muted_foreground
                                    })
                                    .when(is_today, |d| d.bg(pal.warning))
                                    .when(!is_today, |d| d.hover(move |s| s.bg(pal.hover)))
                                    .tooltip(::ui::tip(format!("Open {} in Day", day_label(day, &today))))
                                    .child(parse_day(day).map(|d| note_model::calendar::parts(d).2.to_string()).unwrap_or_default())
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let mut state = patch("mode", Value::String("day".into()));
                                        state.insert("anchor".into(), Value::String(date_day.clone()));
                                        this.patch(state, cx);
                                    })),
                            )
                            .children(marks.iter().map(|n| pieces::badge(*n, 15., &pal)))
                            .child(div().flex_1())
                            .child(div().flex_none().text_size(px(11.)).tabular_nums().text_color(pal.muted_foreground).child(figure)),
                    )
                    .when(inside && plan.planned > 0, |d| {
                        d.child(pieces::label_bar(&plan.labels, &pal).height(px(3.)).dim(!past && !is_today))
                    })
                    .children(one_offs)
                    .children(reminder_rows)
                    .children(more)
                    .when(inside && plan.routines > 0, |d| {
                        d.child(div().text_size(px(11.)).text_color(pal.muted_foreground).child(format!(
                            "{} routine{}",
                            plan.routines,
                            if plan.routines == 1 { "" } else { "s" }
                        )))
                    })
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        if this.gesture.is_some() {
                            return;
                        }
                        if event.click_count() >= 2 {
                            let inbox = this.organize.read(cx).index.inbox.clone();
                            cx.emit(CalendarEvent::Add(QuickAddDefaults {
                                project: inbox,
                                schedule: Schedule { date: Some(add_day.clone()), ..Schedule::default() },
                                ..QuickAddDefaults::default()
                            }));
                            return;
                        }
                        this.selected_day = Some(pick_day.clone());
                        cx.emit(CalendarEvent::Selected);
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| this.open_menu(event.position, menu_day.clone(), None, cx)),
                    )
                    .on_drag_move::<DraggedTask>(cx.listener({
                        let day = day.clone();
                        move |this, _: &DragMoveEvent<DraggedTask>, _, cx| {
                            if this.external.as_ref().is_none_or(|e| e.day != day) {
                                this.external = Some(Point2 { day: day.clone(), minutes: None });
                                cx.notify();
                            }
                        }
                    }))
                    .on_drop(cx.listener(move |this, dragged: &DraggedTask, _, cx| {
                        this.drop_task(dragged, Some(Point2 { day: drop_day.clone(), minutes: None }), cx)
                    }))
            }))
        });
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(head)
            .child(div().flex_1().min_h_0().flex().flex_col().children(weeks))
            .into_any_element()
    }

    /// Clicks a day in Month (checks).
    pub fn select_day_for_test(&mut self, day: &str, cx: &mut Context<Self>) {
        self.selected_day = Some(day.to_owned());
        cx.emit(CalendarEvent::Selected);
        cx.notify();
    }

    /// Month's cells as text (checks): "day · figure · one-offs · N routines".
    pub fn month_for_test(&mut self, cx: &mut Context<Self>) -> Vec<String> {
        let days = self.days_in(Self::monday(cx));
        let by_day = self.by_day(&days, cx);
        let index = self.organize.read(cx).index.clone();
        let today = clock::today();
        let now = clock::minutes_now();
        let all: Vec<Occurrence> = by_day.values().flatten().cloned().collect();
        days.iter()
            .filter(|d| d[..7] == self.anchor[..7])
            .map(|day| {
                let plan = organize::screens::day_plan(&all, &index, day, &today, now);
                let labels: Vec<String> = plan.labels.iter().map(|l| format!("{} {}", l.label, l.planned)).collect();
                format!(
                    "{day} · {} m · [{}] · {} · {} routines",
                    plan.planned,
                    labels.join(", "),
                    plan.one_offs.iter().map(|o| display_title(&o.task.title)).collect::<Vec<_>>().join(", "),
                    plan.routines
                )
            })
            .collect()
    }

    #[allow(clippy::too_many_lines)]
    fn render_week(&mut self, days: &[String], pal: ::ui::Colors, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let n = days.len();
        let hour = self.hour(n);
        let by_day = self.by_day(days, cx);
        let reminders = self.reminders_by_day(days, cx);
        let today = clock::today();
        let changed: HashSet<String> =
            by_day.values().flatten().filter(|o| o.skipped || o.changed).flat_map(|o| [o.day.clone(), o.date.clone()]).collect();
        // `@container (max-width: 620px)`: the Tasks pane's width, else this view's.
        let narrow = match &self.container {
            Some(width) => width.get() <= 620.,
            None => self.columns.get().size.width > px(0.) && f32::from(self.columns.get().size.width) + 56. < 620.,
        };
        let gutter = if narrow { 40. } else { 56. };
        let column_width = f32::from(self.columns.get().size.width) / n as f32;
        // Shown for the first time (a Tasks pane that had shown Today): no
        // width measured yet, so the blocks are laid out again once it is.
        if column_width <= 0. {
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        let max_columns = MAX_SIDE_BY_SIDE
            .min(if column_width > 0. { (column_width / MIN_EVENT_WIDTH).floor() as usize } else { MAX_SIDE_BY_SIDE })
            .max(1);
        let moving = match &self.gesture {
            Some(Gesture::Move { moved: true, .. }) => self.gesture.clone(),
            _ => None,
        };
        let moving_key = match &moving {
            Some(Gesture::Move { occurrence, .. }) => Some(occurrence.key.clone()),
            _ => None,
        };
        let moving_all_day = matches!(&moving, Some(Gesture::Move { all_day: true, .. }));
        let resize = match &self.gesture {
            Some(Gesture::Resize { occurrence, start, end, .. }) => Some((occurrence.key.clone(), end - start)),
            _ => None,
        };
        // The chat's pending proposal, drawn in place (docs/tasks.md → Redesign D).
        let proposal = self.organize.read(cx).pending_proposal().cloned();
        let moving_reminder = match &self.gesture {
            Some(Gesture::Reminder { moved: true, occurrence, day, minutes, .. }) => {
                Some((occurrence.key.clone(), day.clone(), *minutes, occurrence.reminder.text.clone()))
            }
            _ => None,
        };
        let index = self.organize.read(cx).index.clone();
        let now = clock::minutes_now();
        let all: Vec<Occurrence> = by_day.values().flatten().cloned().collect();
        let plans: HashMap<String, organize::screens::DayPlan> =
            days.iter().map(|d| (d.clone(), organize::screens::day_plan(&all, &index, d, &today, now))).collect();
        // Each day's name, date and planned hours over a bar of them by label.
        let head: Option<AnyElement> = (!self.embedded && n > 1).then(|| {
            div()
                .flex()
                .flex_none()
                .pr(px(11.))
                .border_b_1()
                .border_color(pal.border)
                .child(div().flex_none().w(px(gutter)))
                .children(days.iter().map(|day| {
                    let is_today = *day == today;
                    let replanned = changed.contains(day);
                    let plan = plans.get(day).cloned().unwrap_or_default();
                    let (open_day, menu_day) = (day.clone(), day.clone());
                    let number = parse_day(day).map(|d| note_model::calendar::parts(d).2.to_string()).unwrap_or_default();
                    div()
                        .id(SharedString::from(format!("day-name-{day}")))
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .px(px(8.))
                        .pt(px(8.))
                        .pb(px(7.))
                        .border_l_1()
                        .border_color(pal.border)
                        .cursor_pointer()
                        .hover(move |s| s.bg(pal.hover))
                        .tooltip(::ui::tip(if replanned {
                            "Re-planned · right-click to reset to routine".to_owned()
                        } else {
                            format!("{}, day view", full_day(day))
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .min_w_0()
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(pal.muted_foreground)
                                        .child(short_weekday(day).to_uppercase()),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .min_w(px(22.))
                                        .h(px(22.))
                                        .px(px(4.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(6.))
                                        .text_size(px(15.))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(if is_today { pal.background } else { pal.foreground })
                                        .when(is_today, |d| d.bg(pal.warning))
                                        .when(replanned && !is_today, |d| d.border_1().border_color(pal.accent.opacity(0.7)))
                                        .child(number),
                                )
                                .child(div().flex_1())
                                .when(plan.planned > 0 && !narrow, |d| {
                                    d.child(
                                        div()
                                            .flex_none()
                                            .text_size(px(11.))
                                            .text_color(pal.muted_foreground)
                                            .child(pieces::hours_label(plan.planned)),
                                    )
                                }),
                        )
                        .child(pieces::label_bar(&plan.labels, &pal).height(px(3.)).dim(day.as_str() > today.as_str()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let mut state = patch("mode", Value::String("day".into()));
                            state.insert("anchor".into(), Value::String(open_day.clone()));
                            this.patch(state, cx);
                        }))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                this.open_menu(event.position, menu_day.clone(), None, cx)
                            }),
                        )
                        .into_any_element()
                }))
                .into_any_element()
        });
        let skipped_button = |this: &mut Self, day: &str, cx: &mut Context<Self>| -> Option<AnyElement> {
            let skipped: Vec<Occurrence> = by_day.get(day).map(|l| l.iter().filter(|o| o.skipped).cloned().collect()).unwrap_or_default();
            if skipped.is_empty() {
                return None;
            }
            let _ = this;
            let day = day.to_owned();
            let count = skipped.len();
            Some(
                ::ui::Button::new(SharedString::from(format!("skipped-{day}")))
                    .label(format!("{count} skipped"))
                    .icon("circle-slash")
                    .quiet()
                    .xsmall()
                    .self_start()
                    .tooltip(format!("Skipped on {}", long_day(&day)))
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        let entries = skipped.iter().cloned().map(Entry::Task).collect();
                        this.open_list(
                            format!("skipped:{day}"),
                            event,
                            format!("Skipped · {}", long_day(&day)),
                            entries,
                            day.clone(),
                            true,
                            cx,
                        );
                    }))
                    .into_any_element(),
            )
        };
        let all_day_bounds = self.all_day.clone();
        let all_day: Option<AnyElement> = (!self.embedded).then(|| {
            let cells: Vec<AnyElement> = days
                .iter()
                .map(|day| {
                    // A task placed in one of the day's blocks is drawn in Today's block, not here.
                    let items: Vec<Occurrence> = by_day
                        .get(day)
                        .map(|l| {
                            l.iter()
                                .filter(|o| o.time.is_none() && !o.skipped && o.task.block.as_ref().is_none_or(|b| b.day != o.day))
                                .cloned()
                                .collect()
                        })
                        .unwrap_or_default();
                    let target = self.external.as_ref().is_some_and(|e| e.day == *day && e.minutes.is_none())
                        || matches!(&moving, Some(Gesture::Move { all_day: true, day: d, .. }) if d == day);
                    let crowded = items.len() > ALL_DAY_CHIPS;
                    let visible: Vec<&Occurrence> = if crowded {
                        items
                            .iter()
                            .enumerate()
                            .filter(|(i, o)| *i < ALL_DAY_CHIPS - 1 || moving_key.as_deref() == Some(o.key.as_str()))
                            .map(|(_, o)| o)
                            .collect()
                    } else {
                        items.iter().collect()
                    };
                    let chips: Vec<AnyElement> = visible.iter().map(|o| self.render_chip(o, false, pal, cx).into_any_element()).collect();
                    let more: Option<AnyElement> = crowded.then(|| {
                        let entries: Vec<Entry> = items.iter().cloned().map(Entry::Task).collect();
                        let day = day.clone();
                        let hidden = items.len() - visible.len();
                        ::ui::Button::new(SharedString::from(format!("all-day-more-{day}")))
                            .label(format!("{hidden} more"))
                            .quiet()
                            .xsmall()
                            .self_start()
                            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                                this.open_list(
                                    format!("all-day:{day}"),
                                    event,
                                    format!("{} · All day", long_day(&day)),
                                    entries.clone(),
                                    day.clone(),
                                    false,
                                    cx,
                                );
                            }))
                            .into_any_element()
                    });
                    let skipped = skipped_button(self, day, cx);
                    let add_day = day.clone();
                    div()
                        .id(SharedString::from(format!("all-day-{day}")))
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .pt(px(3.))
                        .px(px(3.))
                        .pb(px(4.))
                        .border_l_1()
                        .border_color(pal.border)
                        .when(target, |d| d.bg(pal.drop_target))
                        .children(chips)
                        .children(more)
                        .children(skipped)
                        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                            if event.click_count() == 2 {
                                let inbox = this.organize.read(cx).index.inbox.clone();
                                cx.emit(CalendarEvent::Add(QuickAddDefaults {
                                    project: inbox,
                                    schedule: Schedule { date: Some(add_day.clone()), ..Schedule::default() },
                                    ..QuickAddDefaults::default()
                                }));
                            }
                        }))
                        .into_any_element()
                })
                .collect();
            div()
                .relative()
                .flex()
                .pr(px(11.))
                .min_h(px(28.))
                .border_b_1()
                .border_color(pal.border)
                .child(::ui::measure(all_day_bounds))
                .child(
                    div()
                        .flex_none()
                        .w(px(gutter))
                        .text_size(px(10.))
                        .text_color(pal.muted_foreground)
                        .text_right()
                        .pt(px(6.))
                        .pr(px(8.))
                        .child("All day"),
                )
                .children(cells)
                .into_any_element()
        });
        let skipped_row: Option<AnyElement> = if self.embedded {
            skipped_button(self, &days[0], cx)
                .map(|b| div().flex().px(px(8.)).py(px(3.)).border_b_1().border_color(pal.border).child(b).into_any_element())
        } else {
            None
        };
        // The time grid.
        let hours = div().relative().flex_none().w(px(gutter)).h(px(24. * hour)).bg(pal.document).children((1..24).map(|h| {
            div()
                .absolute()
                .top(px(h as f32 * hour - 7.))
                .right(px(8.))
                .text_size(px(10.))
                .text_color(pal.muted_foreground)
                .whitespace_nowrap()
                .child(hour_label(h))
        }));
        let columns: Vec<AnyElement> = days
            .iter()
            .map(|day| {
                let timed: Vec<Occurrence> = by_day
                    .get(day)
                    .map(|l| {
                        l.iter()
                            .filter(|o| {
                                o.time.is_some() && !o.skipped && !(moving_all_day && moving_key.as_deref() == Some(o.key.as_str()))
                            })
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                let day_reminders: Vec<ReminderDay> = reminders
                    .get(day)
                    .map(|l| l.iter().filter(|r| moving_reminder.as_ref().is_none_or(|(k, ..)| *k != r.key)).cloned().collect())
                    .unwrap_or_default();
                let reminder_block = |r: &ReminderDay| {
                    let start = minutes_of(&r.reminder.time);
                    (start, (start + DEFAULT_MINUTES).min(24 * 60))
                };
                let resize_ref = resize.as_ref().map(|(k, l)| (k.as_str(), *l));
                let mut spans: Vec<TimedItem> = timed
                    .iter()
                    .map(|o| {
                        let (start, end) = block(o, resize_ref);
                        TimedItem { id: o.key.clone(), start, end }
                    })
                    .collect();
                spans.extend(day_reminders.iter().map(|r| {
                    let (start, end) = reminder_block(r);
                    TimedItem { id: r.key.clone(), start, end }
                }));
                let placed = layout_day(&spans);
                let mut entries: HashMap<String, Entry> = timed.iter().map(|o| (o.key.clone(), Entry::Task(o.clone()))).collect();
                entries.extend(day_reminders.iter().map(|r| (r.key.clone(), Entry::Reminder(r.clone()))));
                let crowded = crowded_groups(&spans, &placed, max_columns);
                let in_crowd: HashSet<&String> = crowded.iter().flat_map(|g| g.ids.iter()).collect();
                let rest: Vec<TimedItem> = spans.iter().filter(|s| !in_crowd.contains(&s.id)).cloned().collect();
                let mut groups: Vec<CrowdedGroup> = crowded.clone();
                groups.extend(sequence_groups(&rest, &placed, hour, 3, 5));
                let grouped: HashSet<String> = groups.iter().flat_map(|g| g.ids.iter().cloned()).collect();
                let across = (((column_width - 20.) / GROUP_ROW_WIDTH).floor() as usize).max(1);
                let group_height = |g: &CrowdedGroup| {
                    let natural = (g.end - g.start) as f32 * hour / 60. - 2.;
                    if g.is_run() {
                        natural.max((4usize.min(g.ids.len().div_ceil(across))) as f32 * GROUP_ROW_HEIGHT + 6.)
                    } else {
                        natural.max(24. + GROUP_ROW_HEIGHT + 4.)
                    }
                };
                let cards: Vec<(f32, f32, f32, f32)> =
                    groups.iter().map(|g| (0., 1., g.start as f32 * hour / 60., g.start as f32 * hour / 60. + group_height(g))).collect();
                let ungrouped: Vec<&Occurrence> = timed.iter().filter(|o| !grouped.contains(&o.key)).collect();
                let spots = stack(&ungrouped, &placed, hour, &cards, resize_ref);
                let mut children: Vec<AnyElement> = Vec::new();
                for group in &groups {
                    children.push(self.render_group(group, &entries, day, hour, across, group_height(group), pal, cx));
                }
                for item in &ungrouped {
                    match proposal.as_ref().and_then(|p| p.change_for(&item.key)).filter(|c| c.included) {
                        Some(change) => children.push(was_outline(item, change, &placed, &spots, column_width, pal)),
                        None => children.push(self.render_event(
                            item,
                            day,
                            &placed,
                            &spots,
                            column_width,
                            resize_ref,
                            moving_key.as_deref(),
                            &index,
                            n == 1,
                            pal,
                            cx,
                        )),
                    }
                }
                // Where the proposal puts blocks on this day, numbered.
                if let Some(proposal) = &proposal {
                    for change in proposal.changes.iter().filter(|c| c.included) {
                        if let Some(next) = change.now.as_ref().filter(|n| n.date == *day)
                            && let Some(start) = next.start
                        {
                            children.push(proposed_block(change, start, next.length, hour, pal));
                        }
                    }
                }
                for r in day_reminders.iter().filter(|r| !grouped.contains(&r.key)) {
                    let place =
                        placed.get(&r.key).copied().unwrap_or(ItemPlacement { column: 0, span: 1, columns: 1, cluster: 0, depth: 0 });
                    let (start, _) = reminder_block(r);
                    let indent = place.depth as f32 * CASCADE_INDENT;
                    let occurrence = r.clone();
                    let label = format!(
                        "Reminder: {}, {}, in {}",
                        if r.reminder.text.is_empty() { "Reminder" } else { &r.reminder.text },
                        time_label(&r.reminder.time),
                        r.reminder.note
                    );
                    children.push(
                        div()
                            .id(SharedString::from(format!("reminder-{}", r.key)))
                            .absolute()
                            .top(px(start as f32 * hour / 60.))
                            .h(px(DEFAULT_MINUTES as f32 * hour / 60. - 2.))
                            .left(relative(place.column as f32 / place.columns as f32))
                            .ml(px(1. + indent))
                            .w(relative(place.span as f32 / place.columns as f32))
                            .mr(px(3.))
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .px(px(5.))
                            .overflow_hidden()
                            .rounded(px(6.))
                            .text_size(px(12.))
                            .line_height(px(14.))
                            .bg(::ui::mix(pal.document, pal.accent, 0.24))
                            .border_1()
                            .border_color(::ui::mix(pal.document, pal.accent, 0.55))
                            .when(r.done, |d| d.opacity(0.55))
                            .cursor_grab()
                            .tooltip(::ui::tip(label))
                            .child(::ui::Icon::new("bell").size_px(px(13.)).color(pal.accent))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .when(r.done, |d| d.line_through())
                                    .child(if r.reminder.text.is_empty() { "Reminder".to_owned() } else { r.reminder.text.clone() }),
                            )
                            .when(r.reminder.recurrence.is_some(), |d| {
                                d.child(::ui::Icon::new("repeat").size_px(px(11.)).color(pal.muted_foreground))
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    let start = minutes_of(&occurrence.reminder.time);
                                    this.begin(
                                        Gesture::Reminder {
                                            occurrence: occurrence.clone(),
                                            start: event.position,
                                            grab: 0.,
                                            moved: false,
                                            day: occurrence.day.clone(),
                                            minutes: start,
                                        },
                                        cx,
                                    );
                                }),
                            )
                            .into_any_element(),
                    );
                }
                // Ghosts: a block being moved, a range being made, a drop.
                let ghost = |top: f32, height: f32, title: Option<String>, time: String, creating: bool| {
                    div()
                        .absolute()
                        .top(px(top))
                        .h(px(height))
                        .left(px(1.))
                        .right(px(2.))
                        .px(px(5.))
                        .py(px(1.))
                        .rounded(px(6.))
                        .text_size(px(12.))
                        .line_height(px(14.))
                        .border_1()
                        .border_color(pal.accent)
                        .bg(if creating { pal.accent.opacity(0.18) } else { ::ui::mix(pal.document, pal.accent, 0.3) })
                        .when(!creating, |d| d.shadow_lg())
                        .children(title.map(|t| div().font_weight(FontWeight::SEMIBOLD).truncate().child(t)))
                        .child(div().text_size(px(11.)).child(time))
                        .into_any_element()
                };
                if let Some(Gesture::Move { occurrence, day: d, minutes, length, all_day: false, .. }) = &moving
                    && d == day
                {
                    children.push(ghost(
                        *minutes as f32 * hour / 60.,
                        (*length as f32 * hour / 60. - 2.).max(18.),
                        Some(display_title(&occurrence.task.title)),
                        time_label(&time_of(*minutes)),
                        false,
                    ));
                }
                if let Some((_, d, minutes, text)) = &moving_reminder
                    && d == day
                {
                    children.push(ghost(
                        *minutes as f32 * hour / 60.,
                        DEFAULT_MINUTES as f32 * hour / 60. - 2.,
                        Some(if text.is_empty() { "Reminder".into() } else { text.clone() }),
                        time_label(&time_of(*minutes)),
                        false,
                    ));
                }
                if let Some(Gesture::Create { day: d, from, to, .. }) = &self.gesture
                    && d == day
                {
                    children.push(ghost(
                        *from as f32 * hour / 60.,
                        (*to - *from) as f32 * hour / 60. - 2.,
                        None,
                        format!("{} – {}", time_label(&time_of(*from)), time_label(&time_of((*to).min(24 * 60 - 1)))),
                        true,
                    ));
                }
                if let Some(Point2 { day: d, minutes: Some(m) }) = &self.external
                    && d == day
                {
                    let snapped = snap_minutes(*m, 15);
                    children.push(ghost(
                        snapped as f32 * hour / 60.,
                        DEFAULT_MINUTES as f32 * hour / 60. - 2.,
                        None,
                        time_label(&time_of(snapped)),
                        false,
                    ));
                }
                if *day == today {
                    children.push(
                        div()
                            .absolute()
                            .left(px(-1.))
                            .right_0()
                            .top(px(now as f32 * hour / 60.))
                            .h(px(2.))
                            .bg(pal.warning)
                            .child(div().absolute().left(px(-5.)).top(px(-4.)).size(px(10.)).rounded_full().bg(pal.warning))
                            .into_any_element(),
                    );
                }
                let (create_day, menu_day, drop_day) = (day.clone(), day.clone(), day.clone());
                let days_for_point: Vec<String> = days.to_vec();
                div()
                    .id(SharedString::from(format!("column-{day}")))
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .border_l_1()
                    .border_color(pal.border)
                    .cursor(CursorStyle::Crosshair)
                    .when(*day == today && n > 1, |d| d.bg(pal.warning.opacity(0.03)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            let Some(Point2 { minutes: Some(m), .. }) = this.point_at(event.position, &days_for_point) else { return };
                            let start = (m / 15.).floor() as i64 * 15;
                            this.begin(
                                Gesture::Create { day: create_day.clone(), anchor: start, from: start, to: start + 15, moved: false },
                                cx,
                            );
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| this.open_menu(event.position, menu_day.clone(), None, cx)),
                    )
                    .on_drop(cx.listener(move |this, dragged: &DraggedTask, window, cx| {
                        let days = this.days_in(Self::monday(cx));
                        let point = this.point_at(window.mouse_position(), &days).or(Some(Point2 { day: drop_day.clone(), minutes: None }));
                        this.drop_task(dragged, point, cx);
                    }))
                    .children(children)
                    .into_any_element()
            })
            .collect();
        let columns_bounds = self.columns.clone();
        let viewport_bounds = self.viewport.clone();
        let grid_lines = (1..24).map(|h| div().absolute().left_0().right_0().top(px(h as f32 * hour - 1.)).h(px(1.)).bg(pal.border));
        let days_for_moves: Vec<String> = days.to_vec();
        let scroll = div()
            .id("schedule-scroll")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(::ui::measure(viewport_bounds))
            .child(
                div()
                    .relative()
                    .flex()
                    .pr(px(11.))
                    .h(px(24. * hour))
                    .children(grid_lines)
                    .child(hours)
                    .child(div().relative().flex_1().min_w_0().flex().h_full().child(::ui::measure(columns_bounds)).children(columns)),
            )
            .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, window, cx| {
                if !(event.modifiers.platform || event.modifiers.control) {
                    return;
                }
                cx.stop_propagation();
                let delta = f32::from(event.delta.pixel_delta(px(16.)).y);
                let view = this.viewport.get();
                let offset = f32::from(event.position.y - view.top());
                let days = this.days_in(Self::monday(cx)).len();
                let before = this.hour(days);
                let minutes = (-f32::from(this.scroll.offset().y) + offset) / before * 60.;
                this.zoom = (this.zoom * (delta * 0.01).exp()).clamp(0.5, 2.5);
                let after = this.hour(days);
                this.scroll.set_offset(point(px(0.), px(-(minutes * after / 60. - offset).max(0.))));
                let zoom = (this.zoom * 100.).round() / 100.;
                this.zoom_settle = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
                    let _ = this.update(cx, |this, cx| this.patch(patch("zoom", serde_json::json!(zoom)), cx));
                }));
                let _ = window;
                cx.notify();
            }))
            .on_drag_move::<DraggedTask>(cx.listener(move |this, event: &DragMoveEvent<DraggedTask>, _, cx| {
                let point = this
                    .point_at(event.event.position, &days_for_moves)
                    .map(|p| Point2 { day: p.day, minutes: p.minutes.map(|m| snap_minutes(m, 15) as f64) });
                let same = match (&point, &this.external) {
                    (Some(a), Some(b)) => a.day == b.day && a.minutes == b.minutes,
                    (None, None) => true,
                    _ => false,
                };
                if !same {
                    this.external = point;
                    cx.notify();
                }
            }));
        // Open near the current time, or at the start of a working day.
        let key = format!("{}:{}", self.mode.id(), days[0]);
        if self.scrolled_for != key {
            self.scrolled_for = key;
            let minutes = if days.contains(&today) { now - 90 } else { 7 * 60 };
            self.scroll.set_offset(point(px(0.), px(-((minutes as f32 * hour / 60.).max(0.)))));
        }
        let _ = window;
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .children(head)
            .children(all_day)
            .children(skipped_row)
            .child(scroll)
            .into_any_element()
    }

    /// A run of short steps (a wind-down) as one strip: its section's name,
    /// how many steps, and a dot per step, filled when done. A click lists them.
    #[allow(clippy::too_many_arguments)]
    fn render_strip(
        &mut self,
        group: &CrowdedGroup,
        members: &[Entry],
        day: &str,
        hour: f32,
        height: f32,
        pal: ::ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tasks: Vec<&Occurrence> = members
            .iter()
            .filter_map(|e| match e {
                Entry::Task(o) => Some(o),
                Entry::Reminder(_) => None,
            })
            .collect();
        let section = tasks
            .first()
            .and_then(|o| o.task.section.clone())
            .filter(|s| tasks.iter().all(|o| o.task.section.as_deref() == Some(s.as_str())));
        let title = section.unwrap_or_else(|| "Steps".into());
        let done = members.iter().filter(|e| e.done()).count();
        let range = format!("{} – {}", time_label(&time_of(group.start)), time_label(&time_of(group.end.min(24 * 60 - 1))));
        let heading = format!("{} · {range}", long_day(day));
        let key = format!("{day}:{}", group.key);
        let (list_members, list_day, list_key) = (members.to_vec(), day.to_owned(), key.clone());
        let muted = pal.muted_foreground;
        let all_done = done == members.len();
        div()
            .id(SharedString::from(format!("group-{key}")))
            .absolute()
            .top(px(group.start as f32 * hour / 60.))
            .h(px(height.max(18.)))
            .left(px(1.))
            .right(px(6.))
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(6.))
            .overflow_hidden()
            .rounded(px(6.))
            .border_1()
            .border_color(pal.border)
            .bg(::ui::mix(pal.document, pal.foreground, 0.04))
            .when(all_done, |d| d.opacity(0.62))
            .text_size(px(11.5))
            .text_color(muted)
            .cursor_pointer()
            .hover(move |s| s.bg(::ui::mix(pal.document, pal.foreground, 0.08)))
            .tooltip(::ui::tip(format!("{title}: {} steps, {done} done · {range}. Show all", members.len())))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).max_w(relative(0.6)).truncate().child(title))
            .child(div().flex_1().min_w_0().flex().items_center().gap(px(3.)).overflow_hidden().children(members.iter().map(|e| {
                div()
                    .flex_none()
                    .size(px(5.))
                    .rounded_full()
                    .when(e.done(), |d| d.bg(muted))
                    .when(!e.done(), |d| d.border_1().border_color(muted))
            })))
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                this.open_list(list_key.clone(), event, heading.clone(), list_members.clone(), list_day.clone(), false, cx)
            }))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_group(
        &mut self,
        group: &CrowdedGroup,
        entries: &HashMap<String, Entry>,
        day: &str,
        hour: f32,
        across: usize,
        height: f32,
        pal: ::ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let members: Vec<Entry> = group.ids.iter().filter_map(|id| entries.get(id).cloned()).collect();
        let run = group.is_run();
        if run {
            return self.render_strip(group, &members, day, hour, height, pal, cx);
        }
        let capacity = (((height - if run { 6. } else { 24. }) / GROUP_ROW_HEIGHT).floor().max(0.) as usize) * across;
        let shown = if members.len() > capacity { capacity.saturating_sub(1) } else { members.len() };
        let range = format!("{} – {}", time_label(&time_of(group.start)), time_label(&time_of(group.end.min(24 * 60 - 1))));
        let noun = if members.iter().all(|e| matches!(e, Entry::Reminder(_))) {
            "reminders"
        } else if members.iter().all(|e| matches!(e, Entry::Task(_))) {
            "tasks"
        } else {
            "items"
        };
        let heading = format!("{} · {range}", long_day(day));
        let (list_members, list_day, list_heading) = (members.clone(), day.to_owned(), heading.clone());
        let key = format!("{day}:{}", group.key);
        let open = self.list.as_ref().is_some_and(|l| l.key == key);
        let list_key = key.clone();
        let head = div()
            .id(SharedString::from(format!("group-head-{key}")))
            .flex()
            .items_center()
            .gap(px(5.))
            .min_w_0()
            .whitespace_nowrap()
            .rounded(px(4.))
            .cursor_pointer()
            .when(run, |d| {
                d.absolute().top(px(2.)).right(px(5.)).px(px(4.)).bg(::ui::mix(pal.document, pal.accent, 0.18)).text_size(px(11.))
            })
            .child(::ui::Icon::new("layers").size_px(px(if run { 11. } else { 13. })).color(pal.muted_foreground))
            .child(div().font_weight(FontWeight::BOLD).child(members.len().to_string()))
            .when(!run, |d| d.child(div().text_size(px(11.)).text_color(pal.foreground.opacity(0.75)).truncate().child(noun)))
            .tooltip(::ui::tip(format!("{} {noun}, {range}. Show all", members.len())))
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                this.open_list(list_key.clone(), event, list_heading.clone(), list_members.clone(), list_day.clone(), false, cx);
            }));
        let lines: Vec<AnyElement> = members
            .iter()
            .take(shown)
            .map(|entry| {
                let done = entry.done();
                let mark: AnyElement = match entry {
                    Entry::Task(o) => self.checkbox(o, 13., pal, cx).into_any_element(),
                    Entry::Reminder(_) => ::ui::Icon::new("bell").size_px(px(11.)).color(pal.accent).into_any_element(),
                };
                let open = entry.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .min_w_0()
                    .h(px(17.))
                    .whitespace_nowrap()
                    .child(mark)
                    .child(
                        div()
                            .id(SharedString::from(format!("group-open-{}", entry.key())))
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .min_w_0()
                            .cursor_pointer()
                            .when(across > 1 && entry.time().is_some(), |d| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .text_size(px(11.))
                                        .text_color(pal.foreground.opacity(0.7))
                                        .child(compact_time(&entry.time().unwrap_or_default())),
                                )
                            })
                            .child(div().min_w_0().truncate().when(done, |d| d.line_through().opacity(0.6)).child(entry.title()))
                            .on_click(cx.listener(move |_, _, _, cx| match &open {
                                Entry::Task(o) => cx.emit(CalendarEvent::Open(o.task.reference(), o.recurring.then(|| o.day.clone()))),
                                Entry::Reminder(r) => {
                                    cx.emit(CalendarEvent::OpenNote { path: r.reminder.path.clone(), offset: r.reminder.from })
                                }
                            })),
                    )
                    .into_any_element()
            })
            .collect();
        let more: Option<AnyElement> = (shown < members.len()).then(|| {
            let (members, day, heading, key) = (members.clone(), day.to_owned(), heading.clone(), key.clone());
            div()
                .id(SharedString::from(format!("group-more-{key}")))
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.accent)
                .cursor_pointer()
                .child(if shown > 0 { format!("+{} more", members.len() - shown) } else { "Show all".into() })
                .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    this.open_list(key.clone(), event, heading.clone(), members.clone(), day.clone(), false, cx)
                }))
                .into_any_element()
        });
        let rows = (lines.len() + usize::from(more.is_some())).div_ceil(across);
        let _ = rows;
        div()
            .id(SharedString::from(format!("group-{key}")))
            .absolute()
            .top(px(group.start as f32 * hour / 60.))
            .h(px(height))
            .left(px(1.))
            .right(px(6.))
            .flex()
            .flex_col()
            .gap(px(1.))
            .px(px(6.))
            .py(px(3.))
            .overflow_hidden()
            .rounded(px(6.))
            .border_1()
            .border_color(pal.input)
            .bg(::ui::mix(pal.document, pal.foreground, if open { 0.1 } else { 0.06 }))
            .hover(move |s| s.bg(::ui::mix(pal.document, pal.foreground, 0.1)))
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(pal.foreground)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(head)
            .child(
                div().grid().grid_cols(across as u16).gap_x(px(14.)).min_w_0().when(run, |d| d.pr(px(34.))).children(lines).children(more),
            )
            .into_any_element()
    }

    /// A block or timed task on the grid, drawn as Today draws it: tinted by
    /// its label (neutral without one), its edge in the warning colour while
    /// under way, dashed with nothing placed in it, dimmed once over or done,
    /// outlined while its details show. Under the title: what's placed in a
    /// block ("2 tasks", "empty", "15 m over"; the Day view names them), or a
    /// one-off's time. Dropping a task on a block places it there.
    #[allow(clippy::too_many_arguments)]
    fn render_event(
        &mut self,
        item: &Occurrence,
        day: &str,
        placed: &HashMap<String, ItemPlacement>,
        spots: &HashMap<String, (f32, f32)>,
        column_width: f32,
        resize: Option<(&str, i64)>,
        moving: Option<&str>,
        index: &organize::index::TaskIndex,
        single: bool,
        pal: ::ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let place = placed.get(&item.key).copied().unwrap_or(ItemPlacement { column: 0, span: 1, columns: 1, cluster: 0, depth: 0 });
        let (start, end) = block(item, resize);
        let (top, height) = spots.get(&item.key).copied().unwrap_or((start as f32, MIN_EVENT_HEIGHT));
        let indent = place.depth as f32 * CASCADE_INDENT;
        let pixels = place.span as f32 / place.columns as f32 * column_width - 3. - indent;
        let fit = event_fit(height, pixels);
        let today = clock::today();
        let now = clock::minutes_now();
        let label = blocks::label_of(&item.task, index);
        let color = (label != blocks::NO_LABEL).then(|| pieces::label_color(&label, &pal));
        let phase = blocks::phase(item, &today, now);
        let is_block = blocks::is_block(item);
        let slot = blocks::slot_of(item);
        let work = slot.as_ref().map(|s| blocks::placed_in(&index.tasks, s)).unwrap_or_default();
        let tone = if item.done || phase == blocks::Phase::Past {
            pieces::BlockTone::Done
        } else if phase == blocks::Phase::Now {
            pieces::BlockTone::Current
        } else if is_block && work.is_empty() {
            pieces::BlockTone::Empty
        } else {
            pieces::BlockTone::Normal
        };
        let (fill, edge, dashed, opacity) = pieces::block_fill(tone, color, &pal);
        let selected = self
            .selected
            .as_ref()
            .is_some_and(|(key, d)| *key == item.task.key() && (!item.recurring || d.as_deref() == Some(item.day.as_str())));
        let last = time_of(end.min(24 * 60 - 1));
        let moment = end == start;
        let time = match fit.time {
            TimeFit::Range if moment => time_label(&time_of(start)),
            TimeFit::Range => format!("{} – {}", time_label(&time_of(start)), time_label(&last)),
            TimeFit::Compact if !moment => format!("{}–{}", compact_time(&time_of(start)), compact_time(&last)),
            _ => compact_time(&time_of(start)),
        };
        // What the card says under its title.
        let length = (end - start).max(0) as u32;
        let over = blocks::over_by(length, &work);
        let done_count = work.iter().filter(|t| t.completed).count();
        let (sub, warn) = if is_block {
            let names = || work.iter().map(|t| display_title(&t.title)).collect::<Vec<_>>().join(" · ");
            match tone {
                pieces::BlockTone::Done if work.is_empty() => (if item.done { "done".to_owned() } else { String::new() }, false),
                pieces::BlockTone::Done => (format!("{done_count} of {} done", work.len()), false),
                pieces::BlockTone::Empty if single => (
                    match blocks::fill_source(&item.task, index) {
                        Some(source) => format!("Nothing planned · Fill from {}", source.name),
                        None => "Nothing planned".into(),
                    },
                    false,
                ),
                pieces::BlockTone::Empty => ("empty".into(), false),
                _ => {
                    let what = if single { names() } else { format!("{} task{}", work.len(), if work.len() == 1 { "" } else { "s" }) };
                    let tail = match (tone, over) {
                        (pieces::BlockTone::Current, _) => format!(" · {} left", pieces::minutes_label(end - now)),
                        (_, Some(m)) => format!(" · {} over", pieces::minutes_label(m as i64)),
                        _ => String::new(),
                    };
                    let what = if work.is_empty() {
                        if tone == pieces::BlockTone::Current { "now".to_owned() } else { String::new() }
                    } else {
                        what
                    };
                    (format!("{what}{tail}").trim_start_matches(" · ").to_owned(), over.is_some() && tone != pieces::BlockTone::Current)
                }
            }
        } else {
            (time.clone(), false)
        };
        let title = if item.done { format!("✓ {}", display_title(&item.task.title)) } else { display_title(&item.task.title) };
        let tooltip = format!(
            "{title}\n{}{}{}",
            time_label(&time_of(start)),
            if end > start { format!(" – {}", time_label(&last)) } else { String::new() },
            if item.skipped {
                " · skipped"
            } else if item.done {
                " · done"
            } else {
                ""
            }
        );
        let short = height < 2. * EVENT_LINE + 4.;
        let dragging = moving == Some(item.key.as_str());
        let (menu_item, move_item, resize_item) = (item.clone(), item.clone(), item.clone());
        let day = day.to_owned();
        let inline_time = single && is_block;
        let title_line = div()
            .when(!short, |d| d.line_clamp(fit.title_lines).max_h(px(fit.title_lines as f32 * EVENT_LINE)))
            .when(short || inline_time, |d| d.flex().items_center().gap(px(6.)).min_w_0())
            .overflow_hidden()
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(px(EVENT_LINE))
            .when(item.skipped, |d| d.line_through())
            .when(short || inline_time, |d| d.child(div().min_w_0().truncate().child(title.clone())))
            .when(!short && !inline_time, |d| d.child(title.clone()))
            .when(inline_time, |d| {
                d.child(
                    div().flex_none().font_weight(FontWeight::NORMAL).text_color(pal.muted_foreground).whitespace_nowrap().child(format!(
                        "{}–{}",
                        compact_time(&time_of(start)),
                        compact_time(&last)
                    )),
                )
            })
            .when(short && !inline_time && !sub.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::NORMAL)
                        .whitespace_nowrap()
                        .text_color(if warn { pal.warning } else { pal.muted_foreground })
                        .child(sub.clone()),
                )
            })
            .when(fit.marks && item.recurring && !is_block, |d| {
                d.child(::ui::Icon::new("repeat").size_px(px(11.)).color(pal.foreground.opacity(0.75)))
            })
            .when(item.changed, |d| d.child(::ui::Icon::new("move").size_px(px(11.)).color(pal.foreground.opacity(0.6))));
        let drop_slot = slot.clone();
        div()
            .id(SharedString::from(format!("event-{}", item.key)))
            .absolute()
            .top(px(top))
            .h(px(height))
            .left(relative(place.column as f32 / place.columns as f32))
            .ml(px(1. + indent))
            .w(px(pixels.max(8.)))
            .flex()
            .when(short, |d| d.items_center().py_0())
            .when(!short, |d| d.items_start().py(px(2.)))
            .gap(px(5.))
            .px(px(6.))
            .overflow_hidden()
            .rounded(px(6.))
            .text_size(px(12.))
            .line_height(px(EVENT_LINE))
            .bg(fill)
            .border_1()
            .border_color(edge)
            .when(dashed, |d| d.border_dashed())
            .when(tone == pieces::BlockTone::Current, |d| d.border(px(1.5)))
            .when(selected, |d| d.border(px(2.)).border_color(pal.accent))
            .text_color(pal.foreground)
            .cursor_grab()
            .opacity(if dragging { 0.35 } else { opacity })
            .tooltip(::ui::tip(tooltip))
            .when(fit.checkbox && !item.done && !is_block, |d| {
                d.child(self.checkbox(item, 13., pal, cx).mt(px(if short { 0. } else { 1. })))
            })
            .child(div().flex_1().min_w_0().flex().flex_col().child(title_line).when(
                !short && !sub.is_empty() && (fit.time_line || inline_time || is_block),
                |d| {
                    d.child(
                        div()
                            .text_size(px(11.))
                            .line_height(px(EVENT_LINE))
                            .whitespace_nowrap()
                            .truncate()
                            .text_color(if warn { pal.warning } else { pal.foreground.opacity(0.72) })
                            .child(sub.clone()),
                    )
                },
            ))
            .child(
                div()
                    .id(SharedString::from(format!("event-resize-{}", item.key)))
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(7.))
                    .cursor(CursorStyle::ResizeUpDown)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let (start, end) = block(&resize_item, None);
                            let end = if end == start { start + DEFAULT_MINUTES } else { end };
                            this.begin(Gesture::Resize { occurrence: resize_item.clone(), start, end, moved: false }, cx);
                        }),
                    ),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let days = this.days_in(Self::monday(cx));
                    let start = move_item.time.as_deref().map_or(9 * 60, minutes_of);
                    let grab = this.point_at(event.position, &days).and_then(|p| p.minutes).map_or(0., |m| m - start as f64);
                    this.begin(
                        Gesture::Move {
                            occurrence: move_item.clone(),
                            start: event.position,
                            grab,
                            length: move_item.duration.map_or(DEFAULT_MINUTES, |d| d as i64),
                            moved: false,
                            day: move_item.date.clone(),
                            minutes: start,
                            all_day: false,
                        },
                        cx,
                    );
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_menu(event.position, day.clone(), Some(menu_item.clone()), cx);
                }),
            )
            .when_some(drop_slot, |d, slot| {
                d.drag_over::<DraggedTask>(move |style, _, _, _| style.bg(pal.drop_target))
                    .on_drop(cx.listener(move |this, dragged: &DraggedTask, _, cx| this.place_task(dragged, slot.clone(), cx)))
            })
            .into_any_element()
    }

    /// A task dropped on a block: placed in it, as one undo step.
    fn place_task(&mut self, dragged: &DraggedTask, slot: organize::task::BlockSlot, cx: &mut Context<Self>) {
        self.external = None;
        let index = self.organize.read(cx).index.clone();
        let Some(task) = index.find(&dragged.task) else { return };
        if task.is_routine() || task.block.as_ref() == Some(&slot) {
            cx.notify();
            return;
        }
        let reference = task.reference();
        let recurring = task.recurrence.is_some();
        if let Err(error) = self.organize.update(cx, |o, cx| o.act(true, cx, |a| a.place(&reference, Some(&slot), recurring))) {
            cx.emit(CalendarEvent::Error(error));
        }
    }

    /// Drops `title` on `routine`'s block on `day`, as a drag would (checks).
    pub fn place_task_for_test(&mut self, title: &str, routine: &str, day: &str, cx: &mut Context<Self>) {
        let index = self.organize.read(cx).index.clone();
        let (Some(task), Some(block)) = (
            index.tasks.iter().find(|t| display_title(&t.title) == title).cloned(),
            index.tasks.iter().find(|t| display_title(&t.title) == routine).and_then(|t| t.id.clone()),
        ) else {
            return;
        };
        let dragged = DraggedTask { task: task.reference(), title: title.to_owned() };
        self.place_task(&dragged, organize::task::BlockSlot::new(&block, day), cx);
    }
}

impl Render for CalendarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = *::ui::colors(cx);
        let monday = Self::monday(cx);
        let days = self.days_in(monday);
        let tray = !self.embedded && self.tray_open(cx);
        let header = (!self.embedded).then(|| self.render_header(&days, pal, cx));
        let tray_view = tray.then(|| self.render_tray(pal, cx));
        let body = if self.mode == CalendarMode::Month && !self.embedded {
            self.render_month(&days, pal, cx)
        } else {
            self.render_week(&days, pal, window, cx)
        };
        let list = self.render_list(pal, cx);
        let menu = self.render_menu(pal, cx);
        let gesture = self.gesture.is_some();
        let entity = cx.entity().downgrade();
        // While a gesture runs, the pointer is followed anywhere in the window.
        let capture = gesture.then(|| {
            let (moves, ups) = (entity.clone(), entity.clone());
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let moves = moves.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            let _ = moves.update(cx, |this, cx| this.pointer_moved(event.position, cx));
                        }
                    });
                    let ups = ups.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                            let _ = ups.update(cx, |this, cx| this.pointer_up(cx));
                        }
                    });
                },
            )
            .absolute()
            .size_full()
        });
        div()
            .id("calendar-view")
            .size_full()
            .flex()
            .flex_col()
            .bg(pal.document)
            .text_color(pal.foreground)
            .font_family(::ui::FONT)
            .text_size(px(13.))
            .line_height(relative(1.5))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" && this.gesture.is_some() {
                    cx.stop_propagation();
                    this.gesture = None;
                    cx.notify();
                }
            }))
            .children(header)
            .child(div().flex_1().min_h_0().flex().relative().children(tray_view).child(body).children(capture))
            .children(list)
            .children(menu)
            .when(!gesture, |d| {
                d.on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        if this.external.take().is_some() {
                            cx.notify();
                        }
                    }),
                )
            })
    }
}
