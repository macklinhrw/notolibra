//! The Tasks applet (`src/tasks/TasksPane.tsx`, `TaskRow.tsx`, `tasks.css`):
//! one applet for to-dos and the day's schedule. List views (Inbox, Today,
//! Upcoming, projects, labels, Completed, search) and the calendar
//! (`super::calendar`) over the same tasks; Today shows the day's checklist
//! beside its timeline. The Schedule pane is this applet opening on its
//! calendar without the sidebar.
//!
//! Lists are virtualized (`list`): only rows on screen are built, so a
//! project of hundreds of tasks opens at once. The pane redraws when the
//! tasks, the ledger or its own state change, never on a timer.

use super::calendar::{CalendarEvent, CalendarMode, CalendarView, ScopeRequest};
use super::clock;
use super::date_picker::{DateEvent, DatePicker};
use super::details::{DetailsEvent, TaskDetails};
use super::pane::{Notice, PaneEvent, Undo, patch};
use super::pieces::{self, PANEL_WIDTH};
use super::quick_add::{QuickAdd, QuickAddDefaults, QuickAddEvent};
use super::service::{Organize, Revisions};
use super::ui::{self, Schedule};
use crate::host::LinkOptions;
use ::ui::StyledExt as _;
use ::ui::{InputEvent, InputState};
use gpui_kit::component::WindowExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use organize::document::{Placement, TaskEntry, TaskRef};
use organize::format::{add_days, by_date, by_time, day_label, days_between, long_day, time_label, week_start};
use organize::index::{TaskIndex, project_name};
use organize::ledger::Ledger;
use organize::occurrences::{Occurrence, current_occurrence, occurrences_in, open_date};
use organize::task::{TaskPatch, display_title};
use serde_json::{Map, Value};
use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

#[path = "today.rs"]
mod today;
pub use super::pieces::label_color;
pub use today::FocusReadout;

#[path = "screens.rs"]
mod screens;
pub use screens::DoneFilter;

/// The list a pane shows (`View`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum View {
    Inbox,
    Today,
    Upcoming,
    Completed,
    Calendar,
    Project(String),
    Label(String),
}

impl View {
    /// `readView(state, fallback)`.
    pub fn read(state: &Map<String, Value>, calendar: bool) -> View {
        let text = |key: &str| state.get(key).and_then(Value::as_str).map(str::to_owned);
        match state.get("view").and_then(Value::as_str) {
            Some("project") if text("project").is_some() => View::Project(text("project").unwrap()),
            Some("label") if text("label").is_some() => View::Label(text("label").unwrap()),
            Some("inbox") => View::Inbox,
            Some("upcoming") => View::Upcoming,
            Some("completed") => View::Completed,
            Some("calendar") => View::Calendar,
            Some("today") => View::Today,
            _ if calendar => View::Calendar,
            _ => View::Today,
        }
    }

    fn state(&self) -> Map<String, Value> {
        let mut map = Map::new();
        let id = match self {
            View::Inbox => "inbox",
            View::Today => "today",
            View::Upcoming => "upcoming",
            View::Completed => "completed",
            View::Calendar => "calendar",
            View::Project(path) => {
                map.insert("project".into(), Value::String(path.clone()));
                "project"
            }
            View::Label(label) => {
                map.insert("label".into(), Value::String(label.clone()));
                "label"
            }
        };
        map.insert("view".into(), Value::String(id.into()));
        map
    }
}

/// The task being dragged (`taskMime`).
#[derive(Clone, Debug)]
pub struct DraggedTask {
    pub task: TaskRef,
    pub title: String,
}

/// What a drag shows under the pointer.
pub struct DragChip {
    title: SharedString,
}

impl Render for DragChip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = *::ui::colors(cx);
        div()
            .px(px(10.))
            .py(px(5.))
            .rounded(px(6.))
            .bg(pal.surface)
            .border_1()
            .border_color(pal.input)
            .text_size(px(13.))
            .text_color(pal.foreground)
            .font_family(::ui::FONT)
            .shadow_md()
            .child(self.title.clone())
    }
}

pub fn drag_chip(task: &DraggedTask, cx: &mut App) -> Entity<DragChip> {
    let title: SharedString = task.title.clone().into();
    cx.new(|_| DragChip { title })
}

#[derive(Clone, Debug)]
enum Drop {
    Date(String),
    Move { project: String, section: Option<String> },
}

#[derive(Clone)]
struct Group {
    key: String,
    title: String,
    count: Option<usize>,
    overdue: bool,
    tasks: Vec<Arc<TaskEntry>>,
    /// Today's checklist: each occurrence of the day.
    occurrences: Option<Vec<Occurrence>>,
    tree: bool,
    add: Option<QuickAddDefaults>,
    drop: Option<Drop>,
    /// "Reschedule to today" on the overdue group.
    reschedule: bool,
    /// A day's group (Upcoming): drawn under a day header.
    day: Option<String>,
}

#[derive(Clone)]
struct Done {
    key: String,
    /// The day it was done on.
    day: String,
    task: Arc<TaskEntry>,
    time: String,
    occurrence: String,
    recurring: bool,
}

#[derive(Clone)]
enum Item {
    Notice,
    Loading,
    Empty(&'static str),
    Title(usize),
    /// An untitled group's top margin (`.task-group { margin-top: 20px }`).
    Gap,
    Row {
        group: usize,
        task: Arc<TaskEntry>,
        depth: usize,
        occurrence: Option<Occurrence>,
    },
    DayEmpty,
    Add(usize),
    Composer(usize),
    AddSection,
    SectionForm,
    DoneTitle {
        day: String,
        count: usize,
    },
    DoneRow(Done),
    /// A routine's occurrence that ended unchecked (Completed).
    Missed(Occurrence),
    /// "Show N more" under a long day (Completed).
    DoneMore {
        day: String,
        hidden: usize,
    },
    /// A project's line: progress, estimates, Open note; and its inline add.
    ProjectHead,
    /// A day's routines folded to one line (Upcoming); opens to list them.
    Routines(String),
    /// One of a day's routines, when its fold is open.
    RoutineRow(Occurrence),
    /// The view's panel, under the list in a narrow pane.
    Rail,
    Bottom,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Naming {
    Project,
    Section,
}

enum Popup {
    Menu { task: Arc<TaskEntry>, at: Point<Pixels>, confirming: bool },
    Date { task: Arc<TaskEntry>, at: Point<Pixels>, picker: Entity<DatePicker> },
    Replan { at: Point<Pixels> },
}

const NARROW: f32 = 640.;

pub struct TasksPane {
    /// Vim mode's task cursor (`j` `k`): the row's task key and, for an
    /// occurrence row, its day.
    cursor: Option<(String, String)>,
    organize: Entity<Organize>,
    pub focus_handle: FocusHandle,
    pub view: View,
    show_completed: bool,
    nav: Option<bool>,
    schedule: bool,
    overlay: bool,
    width: Rc<Cell<f32>>,
    height: Rc<Cell<f32>>,
    query: String,
    search: Entity<InputState>,
    composer: Option<(String, Entity<QuickAdd>)>,
    collapsed: HashSet<String>,
    pub notice: Option<Notice>,
    notice_timer: Option<Task<()>>,
    naming: Option<Naming>,
    name: Entity<InputState>,
    popup: Option<Popup>,
    list: ListState,
    groups: Rc<Vec<Group>>,
    items: Rc<Vec<Item>>,
    built: Option<(Revisions, String)>,
    pub calendar: Entity<CalendarView>,
    pub timeline: Entity<CalendarView>,
    mode: CalendarMode,
    anchor: Option<String>,
    tray: Option<bool>,
    zoom: f32,
    replan_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// Today's timeline (`today`).
    today: today::TodayState,
    /// The selected task's details, in the right panel.
    details: Option<Entity<TaskDetails>>,
    /// Upcoming's days whose routines are unfolded, or all of them.
    routines_open: HashSet<String>,
    show_routines: bool,
    /// Completed: all, tasks or routines; days shown whole.
    done_filter: DoneFilter,
    done_open: HashSet<String>,
    /// The sidebar's search field, shown.
    search_open: bool,
    /// Quick add's last dialog (checks).
    last_add: Option<Entity<QuickAdd>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PaneEvent> for TasksPane {}

impl TasksPane {
    pub fn new(
        organize: Entity<Organize>,
        kind: &str,
        state: &Map<String, Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TasksPane {
        let schedule = kind == "schedule";
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let name = cx.new(|cx| InputState::new(window, cx));
        let calendar = cx.new(|cx| CalendarView::new(organize.clone(), false, window, cx));
        let timeline = cx.new(|cx| CalendarView::new(organize.clone(), true, window, cx));
        let mut subscriptions = vec![
            cx.observe(&organize, |this: &mut Self, _, cx| this.organize_changed(cx)),
            cx.subscribe_in(&search, window, |this: &mut Self, state, event: &InputEvent, _, cx| {
                if let InputEvent::Change = event {
                    this.query = state.read(cx).value().to_string();
                    this.built = None;
                    cx.notify();
                }
            }),
            cx.subscribe_in(&name, window, |this: &mut Self, state, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    let text = state.read(cx).value().trim().to_owned();
                    this.submit_name(&text, window, cx);
                }
                _ => {}
            }),
        ];
        let width = Rc::new(Cell::new(1000.));
        for view in [&calendar, &timeline] {
            let container = width.clone();
            view.update(cx, |view, _| view.container = Some(container));
            subscriptions.push(cx.subscribe_in(view, window, |this: &mut Self, _, event: &CalendarEvent, window, cx| {
                this.calendar_event(event, window, cx)
            }));
        }
        let mut this = TasksPane {
            cursor: None,
            organize,
            focus_handle: cx.focus_handle(),
            view: View::read(state, schedule),
            show_completed: state.get("completed") == Some(&Value::Bool(true)),
            nav: state.get("nav").and_then(Value::as_bool),
            schedule,
            overlay: false,
            width,
            height: Rc::new(Cell::new(800.)),
            query: String::new(),
            search,
            composer: None,
            collapsed: HashSet::new(),
            notice: None,
            notice_timer: None,
            naming: None,
            name,
            popup: None,
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            groups: Rc::new(Vec::new()),
            items: Rc::new(Vec::new()),
            built: None,
            calendar,
            timeline,
            mode: CalendarMode::from_id(state.get("mode").and_then(Value::as_str).unwrap_or("week")),
            anchor: state.get("anchor").and_then(Value::as_str).filter(|a| note_model::calendar::parse_day(a).is_some()).map(str::to_owned),
            tray: state.get("tray").and_then(Value::as_bool),
            zoom: state.get("zoom").and_then(Value::as_f64).map_or(1., |z| z as f32),
            replan_bounds: Rc::default(),
            today: Default::default(),
            details: None,
            routines_open: HashSet::new(),
            show_routines: false,
            done_filter: DoneFilter::All,
            done_open: HashSet::new(),
            search_open: false,
            last_add: None,
            _subscriptions: subscriptions,
        };
        this.sync_calendars(cx);
        this
    }

    /// The pane's state from a saved layout (the descriptor changed).
    pub fn set_state(&mut self, state: &Map<String, Value>, cx: &mut Context<Self>) {
        if state.contains_key("view") {
            self.view = View::read(state, self.schedule);
        }
        if let Some(mode) = state.get("mode").and_then(Value::as_str) {
            self.mode = CalendarMode::from_id(mode);
        }
        if let Some(anchor) = state.get("anchor").and_then(Value::as_str) {
            self.anchor = Some(anchor.to_owned());
        }
        self.built = None;
        self.sync_calendars(cx);
        cx.notify();
    }

    fn organize_changed(&mut self, cx: &mut Context<Self>) {
        let revisions = self.organize.read(cx).revisions;
        if self.built.as_ref().is_some_and(|(seen, _)| *seen == revisions) {
            return;
        }
        if let Some(message) = self.organize.update(cx, |o, _| o.message.take()) {
            self.show_notice(Notice::text(message), cx);
        }
        cx.notify();
    }

    fn emit_state(&mut self, state: Map<String, Value>, cx: &mut Context<Self>) {
        cx.emit(PaneEvent::State(state));
    }

    /// `patch`: a change of view closes the narrow sidebar.
    fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        if self.narrow() {
            self.overlay = false;
        }
        self.view = view;
        self.query.clear();
        self.composer = None;
        self.built = None;
        self.list.scroll_to(ListOffset::default());
        let state = self.view.state();
        self.emit_state(state, cx);
        self.sync_calendars(cx);
        cx.notify();
    }

    pub fn narrow(&self) -> bool {
        self.width.get() < NARROW
    }

    /// Wide panes keep the saved sidebar choice; narrow ones overlay it.
    fn nav_shown(&self) -> bool {
        if self.narrow() { self.overlay } else { self.nav.unwrap_or(!self.schedule) }
    }

    fn toggle_nav(&mut self, cx: &mut Context<Self>) {
        if self.narrow() {
            self.overlay = !self.overlay;
        } else {
            let next = !self.nav_shown();
            self.nav = Some(next);
            self.emit_state(patch("nav", Value::Bool(next)), cx);
        }
        cx.notify();
    }

    fn sync_calendars(&mut self, cx: &mut Context<Self>) {
        let today = clock::today();
        let anchor = self.anchor.clone().unwrap_or_else(|| today.clone());
        let tray = self.tray;
        let (mode, zoom) = (self.mode, self.zoom);
        self.calendar.update(cx, |c, cx| c.set_view(mode, anchor, tray, zoom, cx));
        self.timeline.update(cx, |c, cx| c.set_view(CalendarMode::Day, today, Some(false), 1., cx));
    }

    pub fn show_notice(&mut self, notice: Notice, cx: &mut Context<Self>) {
        self.notice = Some(notice);
        self.built = None;
        self.notice_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(6)).await;
            let _ = this.update(cx, |this, cx| {
                this.notice = None;
                this.built = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn fail(&mut self, error: String, cx: &mut Context<Self>) {
        self.show_notice(Notice::text(error), cx);
    }

    // Actions.

    /// `completeWithNotice`: completes or reopens; completions offer Undo.
    pub fn toggle(&mut self, task: &Arc<TaskEntry>, day: Option<String>, cx: &mut Context<Self>) {
        let reference = task.reference();
        let completed_before = task.completed;
        let title = display_title(&task.title);
        let today = clock::today();
        let result = self.organize.update(cx, |o, cx| o.act(true, cx, |a| a.toggle(&reference, day.as_deref())));
        match result {
            Ok(done) => {
                if completed_before || !done.completed {
                    return;
                }
                let text = match (&day, &done.next) {
                    (Some(day), _) if task.rule.is_some() => format!("Completed · {title} · {}", day_label(day, &today)),
                    (_, Some(next)) => format!("{title} · next {}", day_label(next, &today)),
                    _ => format!("Completed · {title}"),
                };
                self.show_notice(Notice { text, undo: Some(Undo::Completion(done.undo)) }, cx);
            }
            Err(error) => self.fail(error, cx),
        }
    }

    fn toggle_occurrence(&mut self, occurrence: &Occurrence, cx: &mut Context<Self>) {
        if !occurrence.recurring {
            let task = occurrence.task.clone();
            self.toggle(&task, None, cx);
            return;
        }
        let task = occurrence.task.clone();
        self.toggle(&task, Some(occurrence.day.clone()), cx);
    }

    fn undo_notice(&mut self, cx: &mut Context<Self>) {
        let Some(notice) = self.notice.take() else { return };
        self.built = None;
        let result = match notice.undo {
            Some(Undo::Completion(undo)) => self.organize.update(cx, |o, cx| o.act(false, cx, |a| a.undo_completion(&undo))),
            Some(Undo::Skip { task, day }) => self.organize.update(cx, |o, cx| o.act(true, cx, |a| a.skip(&task, &day, false))),
            None => Ok(()),
        };
        if let Err(error) = result {
            self.fail(error, cx);
        }
        cx.notify();
    }

    fn update_task(&mut self, task: &TaskRef, patch: TaskPatch, cx: &mut Context<Self>) {
        if let Err(error) = self.organize.update(cx, |o, cx| o.act(true, cx, |a| a.update(task, &patch, None))) {
            self.fail(error, cx);
        }
    }

    fn move_task(&mut self, task: &TaskRef, project: &str, at: Placement, cx: &mut Context<Self>) {
        if let Err(error) = self.organize.update(cx, |o, cx| o.act(true, cx, |a| a.move_to(task, project, &at))) {
            self.fail(error, cx);
        }
    }

    fn remove(&mut self, task: &TaskRef, cx: &mut Context<Self>) {
        if let Err(error) = self.organize.update(cx, |o, cx| o.act(true, cx, |a| a.remove(task))) {
            self.fail(error, cx);
        }
    }

    fn drop_on(&mut self, drop: &Drop, dragged: &DraggedTask, cx: &mut Context<Self>) {
        let index = self.organize.read(cx).index.clone();
        let Some(task) = index.find(&dragged.task) else { return };
        let reference = task.reference();
        match drop {
            Drop::Date(day) => self.update_task(&reference, TaskPatch { date: Some(Some(day.clone())), ..TaskPatch::default() }, cx),
            Drop::Move { project, section } => self.move_task(&reference, project, Placement::section(section.as_deref()), cx),
        }
    }

    /// A task dropped on another, in a project: placed before it.
    fn drop_before(&mut self, target: &Arc<TaskEntry>, dragged: &DraggedTask, cx: &mut Context<Self>) {
        let index = self.organize.read(cx).index.clone();
        let Some(task) = index.find(&dragged.task) else { return };
        if task.path == target.path && target.line >= task.line && target.line < task.end {
            return;
        }
        self.move_task(&task.reference(), &target.path, Placement { before: Some(target.reference()), ..Placement::default() }, cx);
    }

    /// Shows a task's details in the right panel (a click on its row).
    pub fn open_task(&mut self, task: &TaskRef, window: &mut Window, cx: &mut Context<Self>) {
        self.open_details(task, None, window, cx);
    }

    /// Shows a task's details; `day` picks a routine's occurrence.
    pub fn open_details(&mut self, task: &TaskRef, day: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(details) = &self.details {
            details.update(cx, |d, cx| d.show(task.clone(), day, window, cx));
            self.built = None;
            cx.notify();
            return;
        }
        let organize = self.organize.clone();
        let reference = task.clone();
        let details = cx.new(|cx| TaskDetails::new(organize, reference, day, window, cx));
        let subscription = cx.subscribe_in(&details, window, |this: &mut Self, _, event: &DetailsEvent, window, cx| match event {
            DetailsEvent::Close => this.close_details(window, cx),
            DetailsEvent::Error(error) => this.fail(error.clone(), cx),
            DetailsEvent::Notice(notice) => this.show_notice(notice.clone(), cx),
            DetailsEvent::Reveal { path, offset, options } => {
                cx.emit(PaneEvent::Open { path: path.clone(), offset: Some(*offset), options: *options })
            }
            DetailsEvent::Link { from, target, options } => {
                cx.emit(PaneEvent::Link { from: from.clone(), target: target.clone(), options: *options })
            }
            DetailsEvent::Tag(tag) => this.set_view(View::Label(tag.clone()), cx),
        });
        self._subscriptions.push(subscription);
        self.details = Some(details);
        self.built = None;
        cx.notify();
    }

    fn close_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.details.take().is_some() {
            self.built = None;
            window.focus(&self.focus_handle, cx);
            cx.notify();
        }
    }

    /// The task (and occurrence day) the details panel shows.
    fn selected(&self, cx: &App) -> Option<(String, Option<String>)> {
        self.details.as_ref().and_then(|d| d.read(cx).showing(cx))
    }

    fn open_add(&mut self, defaults: QuickAddDefaults, window: &mut Window, cx: &mut Context<Self>) {
        let organize = self.organize.clone();
        let composer = cx.new(|cx| QuickAdd::new(organize, defaults, false, true, "Task name", window, cx));
        let subscription = cx.subscribe_in(&composer, window, |this: &mut Self, _, event: &QuickAddEvent, window, cx| match event {
            QuickAddEvent::Close => window.close_dialog(cx),
            QuickAddEvent::Added => {}
            QuickAddEvent::Error(error) => this.fail(error.clone(), cx),
        });
        self._subscriptions.push(subscription);
        composer.update(cx, |c, cx| c.focus(window, cx));
        self.last_add = Some(composer.clone());
        let top = window.viewport_size().height * 0.12;
        let width = (window.viewport_size().width - px(40.)).min(px(560.));
        ::ui::open_dialog(window, cx, move |_, _| {
            ::ui::Dialog::new("quick-add-dialog").bare(px(0.)).width(width).top(top).keyboard(false).child(composer.clone())
        });
    }

    /// The add-task dialog's defaults for the view (`dialogDefaults`).
    fn dialog_defaults(&self, cx: &App) -> QuickAddDefaults {
        let index = self.organize.read(cx).index.clone();
        match &self.view {
            View::Project(path) => QuickAddDefaults { project: path.clone(), ..QuickAddDefaults::default() },
            View::Today => QuickAddDefaults {
                project: index.inbox.clone(),
                schedule: Schedule { date: Some(clock::today()), ..Schedule::default() },
                ..QuickAddDefaults::default()
            },
            _ => QuickAddDefaults { project: index.inbox.clone(), ..QuickAddDefaults::default() },
        }
    }

    pub fn add_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let defaults = self.dialog_defaults(cx);
        self.open_add(defaults, window, cx);
    }

    fn open_composer(&mut self, group: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(defaults) = self.groups.get(group).and_then(|g| g.add.clone()) else { return };
        let key = self.groups[group].key.clone();
        let organize = self.organize.clone();
        let composer = cx.new(|cx| QuickAdd::new(organize, defaults, true, false, "Task name", window, cx));
        let subscription = cx.subscribe_in(&composer, window, |this: &mut Self, _, event: &QuickAddEvent, _, cx| match event {
            QuickAddEvent::Close => {
                this.composer = None;
                this.built = None;
                cx.notify();
            }
            QuickAddEvent::Added => {}
            QuickAddEvent::Error(error) => this.fail(error.clone(), cx),
        });
        self._subscriptions.push(subscription);
        composer.update(cx, |c, cx| c.focus(window, cx));
        self.composer = Some((key, composer));
        self.built = None;
        cx.notify();
    }

    fn start_naming(&mut self, naming: Naming, window: &mut Window, cx: &mut Context<Self>) {
        self.naming = Some(naming);
        self.name.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.set_placeholder(if naming == Naming::Section { "Name this section" } else { "Project name" }, window, cx);
            s.focus(window, cx);
        });
        self.built = None;
        cx.notify();
    }

    fn submit_name(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if name.is_empty() {
            return;
        }
        let result = match self.naming {
            Some(Naming::Project) => self.organize.update(cx, |o, cx| o.act(false, cx, |a| a.create_project(name))).map(Some),
            Some(Naming::Section) => {
                let project = match &self.view {
                    View::Project(path) => path.clone(),
                    _ => self.organize.read(cx).index.inbox.clone(),
                };
                self.organize.update(cx, |o, cx| o.act(true, cx, |a| a.add_section(&project, name))).map(|_| None)
            }
            None => return,
        };
        match result {
            Ok(created) => {
                self.naming = None;
                self.built = None;
                if let Some(path) = created {
                    self.set_view(View::Project(path), cx);
                }
                window.focus(&self.focus_handle, cx);
                cx.notify();
            }
            Err(error) => self.fail(error, cx),
        }
    }

    fn calendar_event(&mut self, event: &CalendarEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            CalendarEvent::Patch(state) => {
                // The Today view's timeline opens the calendar on its day or mode.
                let from_timeline = self.view == View::Today;
                if let Some(mode) = state.get("mode").and_then(Value::as_str) {
                    self.mode = CalendarMode::from_id(mode);
                }
                if let Some(anchor) = state.get("anchor").and_then(Value::as_str) {
                    self.anchor = Some(anchor.to_owned());
                }
                if let Some(tray) = state.get("tray").and_then(Value::as_bool) {
                    self.tray = Some(tray);
                }
                if let Some(zoom) = state.get("zoom").and_then(Value::as_f64) {
                    self.zoom = zoom as f32;
                }
                let mut state = state.clone();
                if from_timeline && (state.contains_key("mode") || state.contains_key("anchor")) {
                    state.insert("view".into(), Value::String("calendar".into()));
                    self.view = View::Calendar;
                    self.built = None;
                }
                self.emit_state(state, cx);
                self.sync_calendars(cx);
                cx.notify();
            }
            CalendarEvent::Open(task, day) => self.open_details(task, day.clone(), window, cx),
            CalendarEvent::Add(defaults) => self.open_add(defaults.clone(), window, cx),
            CalendarEvent::Notice(notice) => self.show_notice(notice.clone(), cx),
            CalendarEvent::Error(error) => self.fail(error.clone(), cx),
            CalendarEvent::Scope(request) => self.open_scope(request.clone(), window, cx),
            CalendarEvent::OpenNote { path, offset } => {
                cx.emit(PaneEvent::Open { path: path.clone(), offset: Some(*offset), options: LinkOptions::default() })
            }
            CalendarEvent::ToggleNav => self.toggle_nav(cx),
            CalendarEvent::AskChat { from, to, label } => {
                cx.emit(PaneEvent::AskChat { title: format!("Tasks · {label}"), from: from.clone(), to: to.clone(), project: None })
            }
            CalendarEvent::Selected => cx.notify(),
            CalendarEvent::Replan(at) => {
                self.popup = Some(Popup::Replan { at: *at });
                cx.notify();
            }
        }
    }

    /// "Only this day", "this and following" or "every day" (`ScopeDialog`).
    fn open_scope(&mut self, request: ScopeRequest, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let what =
            [request.time.as_ref().map(|t| format!("start at {}", time_label(t))), request.duration.map(|d| format!("last {d} min"))]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" and ");
        let title = display_title(&request.occurrence.task.title);
        let day = long_day(&request.occurrence.day);
        let top = (window.viewport_size().height * 0.3).max(px(20.));
        ::ui::open_dialog(window, cx, move |_, _| {
            let choice = |id: &'static str, label: String, primary: bool, reach: Option<&'static str>| {
                let weak = weak.clone();
                let request = request.clone();
                ::ui::Button::new(id)
                    .label(label)
                    .when(primary, |b| b.primary())
                    .when(!primary, |b| b.outline())
                    .large()
                    .w_full()
                    .justify_start()
                    .on_click(move |_, window, cx| {
                        ::ui::close_dialog(window, cx);
                        if let Some(reach) = reach {
                            let request = request.clone();
                            let _ = weak.update(cx, |this, cx| this.apply_scope(&request, reach, cx));
                        }
                    })
            };
            ::ui::Dialog::new("repeat-scope")
                .title("Change a repeating task")
                .description(format!("{title} will {what}. Which days does this change?"))
                .width(px(420.))
                .top(top)
                .without_close_button()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(choice("scope-day", format!("Only {day}"), true, Some("day")))
                        .child(choice("scope-following", "This and following days".into(), false, Some("following")))
                        .child(choice("scope-all", "Every day".into(), false, Some("all")))
                        .child(choice("scope-cancel", "Cancel".into(), false, None)),
                )
        });
    }

    pub fn apply_scope(&mut self, request: &ScopeRequest, reach: &str, cx: &mut Context<Self>) {
        let occurrence = &request.occurrence;
        let task = occurrence.task.reference();
        let change = TaskPatch { time: request.time.clone().map(Some), duration: request.duration.map(Some), ..TaskPatch::default() };
        let result = self.organize.update(cx, |o, cx| {
            let placed =
                task.id.as_deref().map(|id| organize::blocks::placed_from(&o.index.tasks, id, &occurrence.day)).unwrap_or_default();
            o.act(true, cx, |a| match reach {
                "day" => a.reschedule(
                    &task,
                    &occurrence.day,
                    Some((
                        (occurrence.date != occurrence.day).then(|| occurrence.date.clone()),
                        request.time.clone().or_else(|| occurrence.time.clone()),
                        request.duration.or(occurrence.duration),
                    )),
                ),
                "following" => a.split(&task, &occurrence.day, &change, &placed),
                _ => a.update(&task, &change, None),
            })
        });
        if let Err(error) = result {
            self.fail(error, cx);
        }
    }

    /// Re-plan: applies new times, routines for that day only.
    fn replan(&mut self, changes: Vec<organize::replan::Retimed>, label: &str, cx: &mut Context<Self>) {
        self.popup = None;
        if changes.is_empty() {
            self.show_notice(Notice::text("Nothing left to re-plan today."), cx);
            return;
        }
        let count = changes.len();
        let result = self.organize.update(cx, |o, cx| {
            o.act(true, cx, |a| {
                for change in &changes {
                    let occurrence = &change.occurrence;
                    let task = occurrence.task.reference();
                    if occurrence.recurring {
                        a.reschedule(
                            &task,
                            &occurrence.day,
                            Some((
                                (occurrence.date != occurrence.day).then(|| occurrence.date.clone()),
                                Some(change.time.clone()),
                                Some(change.duration),
                            )),
                        )?;
                    } else {
                        a.update(
                            &task,
                            &TaskPatch {
                                time: Some(Some(change.time.clone())),
                                duration: Some(Some(change.duration)),
                                ..TaskPatch::default()
                            },
                            None,
                        )?;
                    }
                }
                Ok(())
            })
        });
        match result {
            Ok(()) => self.show_notice(Notice::text(format!("{label} · {count} block{}", if count == 1 { "" } else { "s" })), cx),
            Err(error) => self.fail(error, cx),
        }
    }

    fn rest_of_day(&self, cx: &mut Context<Self>) -> (Vec<Occurrence>, i64) {
        let today = clock::today();
        let minutes = clock::minutes_now();
        let organize = self.organize.clone();
        let (tasks, ledger) = organize.update(cx, |o, _| (o.index.tasks.clone(), o.ledger()));
        let all = occurrences_in(&tasks, ledger.as_ref(), &today, &today);
        (organize::replan::remaining(&all, &today, minutes), minutes)
    }

    pub fn reset_day(&mut self, day: &str, cx: &mut Context<Self>) {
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
            Ok(()) => self.show_notice(Notice::text(format!("{} is back to its routine", day_label(&day, &clock::today()))), cx),
            Err(error) => self.fail(error, cx),
        }
    }

    pub fn undo(&mut self, direction: organize::history::Direction, cx: &mut Context<Self>) {
        let text = self.organize.update(cx, |o, cx| o.undo(direction, cx));
        self.show_notice(Notice::text(text), cx);
    }

    // The lists.

    fn build(&mut self, cx: &mut Context<Self>) {
        let revisions = self.organize.read(cx).revisions;
        let wide = self.side_wide();
        let key = format!(
            "{:?}|{}|{}|{:?}|{:?}|{}|{}|{}|{}|{:?}|{}|{wide}|{}",
            self.view,
            self.query,
            self.show_completed,
            self.composer.as_ref().map(|(k, _)| k.clone()),
            self.naming.map(|n| n == Naming::Section),
            self.notice.is_some(),
            self.collapsed.len(),
            self.routines_open.len(),
            self.show_routines,
            self.done_filter,
            self.done_open.len(),
            clock::today(),
        );
        if self.built.as_ref().is_some_and(|(r, k)| *r == revisions && *k == key) {
            return;
        }
        let (index, ledger) = self.organize.update(cx, |o, _| (o.index.clone(), o.ledger()));
        let today = clock::today();
        let groups = groups(&self.view, &index, ledger.as_ref(), &today, &self.query, self.show_completed);
        let mut items = Vec::new();
        if self.notice.is_some() {
            items.push(Item::Notice);
        }
        if !index.ready {
            items.push(Item::Loading);
        }
        let searching = !self.query.trim().is_empty();
        let project_view = matches!(self.view, View::Project(_) | View::Inbox);
        if project_view && !searching && index.ready {
            items.push(Item::ProjectHead);
        }
        if self.view == View::Completed && !searching {
            let data = self.organize.read(cx).store.data.clone();
            self.done_items(&index, &data, ledger.as_ref(), &mut items);
        } else if index.ready
            && groups.iter().all(|g| g.tasks.is_empty() && g.occurrences.as_ref().is_none_or(Vec::is_empty) && g.day.is_none())
            && !groups.iter().any(|g| g.add.is_some())
        {
            items.push(Item::Empty(if searching { "No matching tasks." } else { "No tasks here." }));
        }
        let upcoming = self.view == View::Upcoming && !searching;
        let span = (today.clone(), add_days(&today, 13));
        let ahead = if upcoming { occurrences_in(&index.tasks, ledger.as_ref(), &span.0, &span.1) } else { Vec::new() };
        for (gi, group) in groups.iter().enumerate() {
            if !group.title.is_empty() {
                items.push(Item::Title(gi));
            } else if !project_view {
                items.push(Item::Gap);
            }
            // A day's routines, folded to one line (Upcoming).
            if let Some(day) = group.day.as_ref().filter(|_| upcoming) {
                let mut routines: Vec<Occurrence> =
                    ahead.iter().filter(|o| o.date == *day && o.recurring && !o.skipped && o.task.time.is_some()).cloned().collect();
                if !routines.is_empty() {
                    items.push(Item::Routines(day.clone()));
                    if self.show_routines || self.routines_open.contains(day) {
                        routines.sort_by(|a, b| a.time.cmp(&b.time).then_with(|| a.key.cmp(&b.key)));
                        items.extend(routines.into_iter().map(Item::RoutineRow));
                    }
                }
            }
            if let Some(occurrences) = &group.occurrences {
                for occurrence in occurrences {
                    items.push(Item::Row { group: gi, task: occurrence.task.clone(), depth: 0, occurrence: Some(occurrence.clone()) });
                }
            } else {
                self.push_tasks(&mut items, gi, group, &group.tasks, 0, &index);
            }
            if group.key == "today" && group.tasks.is_empty() && group.occurrences.as_ref().is_none_or(Vec::is_empty) && index.ready {
                items.push(Item::DayEmpty);
            }
            if group.add.is_some() {
                items.push(if self.composer.as_ref().is_some_and(|(k, _)| *k == group.key) { Item::Composer(gi) } else { Item::Add(gi) });
            }
        }
        if project_view && !searching {
            items.push(if self.naming == Some(Naming::Section) { Item::SectionForm } else { Item::AddSection });
        }
        if !wide && !searching && !matches!(self.view, View::Today | View::Calendar) {
            items.push(Item::Rail);
        }
        items.push(Item::Bottom);
        self.groups = Rc::new(groups);
        self.items = Rc::new(items);
        self.list.reset(self.items.len());
        self.built = Some((revisions, key));
    }

    fn push_tasks(&self, items: &mut Vec<Item>, gi: usize, group: &Group, tasks: &[Arc<TaskEntry>], depth: usize, index: &TaskIndex) {
        for task in tasks {
            items.push(Item::Row { group: gi, task: task.clone(), depth, occurrence: None });
            if group.tree && !self.collapsed.contains(&task.key()) {
                let kids: Vec<Arc<TaskEntry>> =
                    index.children_of(task).iter().filter(|c| self.show_completed || !c.completed).cloned().collect();
                if !kids.is_empty() {
                    self.push_tasks(items, gi, group, &kids, depth + 1, index);
                }
            }
        }
    }

    /// Ask chat from a list view (`askChat`): its days, and its project.
    fn ask_chat(&mut self, cx: &mut Context<Self>) {
        let today = clock::today();
        let (from, to, label) = match &self.view {
            View::Upcoming => (today.clone(), add_days(&today, 13), "next two weeks".to_owned()),
            View::Today => (today.clone(), today.clone(), "Today".to_owned()),
            _ => (today.clone(), add_days(&today, 6), self.title(cx)),
        };
        let project = match &self.view {
            View::Inbox => Some("Inbox".to_owned()),
            View::Project(path) => organize::engine::project_of(&self.organize.read(cx).index, path),
            _ => None,
        };
        cx.emit(PaneEvent::AskChat { title: format!("Tasks · {label}"), from, to, project });
    }

    fn title(&self, cx: &App) -> String {
        if !self.query.trim().is_empty() {
            return "Search".into();
        }
        match &self.view {
            View::Today => "Today".into(),
            View::Upcoming => "Upcoming".into(),
            View::Completed => "Completed".into(),
            View::Calendar => "Calendar".into(),
            View::Label(label) => format!("#{label}"),
            View::Inbox => "Inbox".into(),
            View::Project(path) => self.organize.read(cx).index.project(path).map_or_else(|| "Project".into(), |p| p.name.clone()),
        }
    }

    // Verification runs.

    /// The Re-plan button's bounds at the last paint, and whether its menu is open (checks).
    pub fn replan_menu_for_test(&self) -> (Bounds<Pixels>, bool) {
        (self.replan_bounds.get(), matches!(self.popup, Some(Popup::Replan { .. })))
    }

    pub fn rows_for_test(&mut self, cx: &mut Context<Self>) -> Vec<String> {
        self.build(cx);
        let (index, ledger) = self.organize.update(cx, |o, _| (o.index.clone(), o.ledger()));
        let today = clock::today();
        self.items
            .iter()
            .filter_map(|item| match item {
                Item::Title(g) => Some(format!("## {}", self.groups[*g].title)),
                Item::Row { task, depth, occurrence, .. } => {
                    let place = match pieces::block_name(task, &index, &today) {
                        Some(name) => format!(" [block: {name}]"),
                        None if pieces::shows_not_placed(task) => " [not placed]".into(),
                        None => String::new(),
                    };
                    Some(format!(
                        "{}{} {}{place}",
                        "  ".repeat(*depth),
                        if occurrence.as_ref().map_or(task.completed, |o| o.done) { "[x]" } else { "[ ]" },
                        display_title(&task.title)
                    ))
                }
                Item::DoneRow(done) => Some(format!("✓ {}", display_title(&done.task.title))),
                Item::DoneTitle { day, count } => Some(format!("## done {day} {count}")),
                Item::Missed(o) => Some(format!("missed {}", display_title(&o.task.title))),
                Item::ProjectHead => Some("project head".into()),
                Item::Routines(day) => {
                    let all = occurrences_in(&index.tasks, ledger.as_ref(), day, day);
                    let fold = organize::screens::fold_routines(&all, &index.tasks, day);
                    Some(format!("routines {day} {} blocks {} m {} with tasks", fold.blocks, fold.minutes, fold.with_tasks))
                }
                Item::RoutineRow(o) => Some(format!("  routine {}", display_title(&o.task.title))),
                Item::Rail => Some("rail".into()),
                Item::Empty(text) => Some(format!("({text})")),
                _ => None,
            })
            .collect()
    }

    /// The details panel, when a task's details show (checks).
    pub fn details_for_test(&self) -> Option<Entity<TaskDetails>> {
        self.details.clone()
    }

    /// Shows `title`'s details, as a click on its row or block does (checks).
    pub fn open_details_for_test(
        &mut self,
        title: &str,
        day: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<TaskDetails>> {
        let task = self.task_for_test(title, cx)?;
        self.open_details(&task.reference(), day.map(str::to_owned), window, cx);
        self.details.clone()
    }

    pub fn close_details_for_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_details(window, cx);
    }

    /// Opens Quick add, as `q` does, and returns it (checks).
    pub fn add_dialog_for_test(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<QuickAdd>> {
        self.add_dialog(window, cx);
        self.last_add.clone()
    }

    pub fn show_routines_for_test(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.show_routines = shown;
        self.built = None;
        cx.notify();
    }

    pub fn set_view_for_test(&mut self, view: View, cx: &mut Context<Self>) {
        self.set_view(view, cx);
    }

    pub fn set_query_for_test(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.set_value(query.to_owned(), window, cx));
        self.query = query.to_owned();
        self.built = None;
        cx.notify();
    }

    pub fn task_for_test(&self, title: &str, cx: &App) -> Option<Arc<TaskEntry>> {
        self.organize.read(cx).index.tasks.iter().find(|t| display_title(&t.title) == title).cloned()
    }

    pub fn reschedule_overdue_for_test(&mut self, cx: &mut Context<Self>) {
        self.reschedule_overdue(cx);
    }

    pub fn drop_for_test(&mut self, title: &str, view: View, cx: &mut Context<Self>) {
        let Some(task) = self.task_for_test(title, cx) else { return };
        let dragged = DraggedTask { task: task.reference(), title: title.to_owned() };
        let index = self.organize.read(cx).index.clone();
        let drop = match view {
            View::Today => Drop::Date(clock::today()),
            View::Inbox => Drop::Move { project: index.inbox.clone(), section: None },
            View::Project(path) => Drop::Move { project: path, section: None },
            _ => return,
        };
        self.drop_on(&drop, &dragged, cx);
    }

    pub fn open_composer_for_test(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<QuickAdd>> {
        self.build(cx);
        let group = self.groups.iter().position(|g| g.add.is_some())?;
        self.open_composer(group, window, cx);
        self.composer.as_ref().map(|(_, c)| c.clone())
    }

    pub fn start_section_for_test(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.start_naming(Naming::Section, window, cx);
        self.submit_name(name, window, cx);
    }

    pub fn create_project_for_test(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.start_naming(Naming::Project, window, cx);
        self.submit_name(name, window, cx);
    }

    pub fn undo_notice_for_test(&mut self, cx: &mut Context<Self>) {
        self.undo_notice(cx);
    }

    pub fn replan_for_test(&mut self, how: &str, cx: &mut Context<Self>) {
        let (rest, minutes) = self.rest_of_day(cx);
        let changes = match how {
            "now" => organize::replan::pack_from_now(&rest, minutes),
            "squeeze" => organize::replan::compress(&rest, minutes, 5),
            _ => organize::replan::shift(&rest, how.parse().unwrap_or(15), minutes),
        };
        self.replan(changes, "Re-planned", cx);
    }

    fn reschedule_overdue(&mut self, cx: &mut Context<Self>) {
        let Some(group) = self.groups.iter().find(|g| g.reschedule) else { return };
        let today = clock::today();
        let tasks: Vec<TaskRef> = group.tasks.iter().rev().map(|t| t.reference()).collect();
        let result = self.organize.update(cx, |o, cx| {
            o.act(true, cx, |a| {
                for task in &tasks {
                    a.update(task, &TaskPatch { date: Some(Some(today.clone())), ..TaskPatch::default() }, None)?;
                }
                Ok(())
            })
        });
        if let Err(error) = result {
            self.fail(error, cx);
        }
    }
}

/// The groups a view lists (`groups` in `TasksApp`).
fn groups(view: &View, index: &TaskIndex, ledger: &dyn Ledger, today: &str, query: &str, show_completed: bool) -> Vec<Group> {
    let open: Vec<Arc<TaskEntry>> = index.tasks.iter().filter(|t| !t.completed).cloned().collect();
    let when: std::collections::HashMap<*const TaskEntry, Option<String>> =
        open.iter().map(|t| (Arc::as_ptr(t), open_date(t, ledger, today))).collect();
    let date_of = |t: &Arc<TaskEntry>| when.get(&Arc::as_ptr(t)).cloned().flatten();
    let dated = |day: &str| {
        let mut list: Vec<Arc<TaskEntry>> = open.iter().filter(|t| date_of(t).as_deref() == Some(day)).cloned().collect();
        list.sort_by(|a, b| by_time(a, b));
        list
    };
    // A timed task is a block in its day: once the day passes it is missed, not overdue.
    let late = || {
        let mut list: Vec<Arc<TaskEntry>> =
            open.iter().filter(|t| date_of(t).as_deref().unwrap_or("9999") < today && t.time.is_none()).cloned().collect();
        list.sort_by(|a, b| date_of(a).cmp(&date_of(b)).then_with(|| by_time(a, b)));
        list
    };
    let group = |key: &str, title: String, tasks: Vec<Arc<TaskEntry>>| Group {
        key: key.to_owned(),
        title,
        count: None,
        overdue: false,
        tasks,
        occurrences: None,
        tree: false,
        add: None,
        drop: None,
        reschedule: false,
        day: None,
    };
    let words: Vec<String> = query.trim().to_lowercase().split_whitespace().map(str::to_owned).collect();
    if !words.is_empty() {
        let mut matches: Vec<Arc<TaskEntry>> = index
            .tasks
            .iter()
            .filter(|t| {
                let text = format!("{}\n{}", t.title, t.description).to_lowercase();
                words.iter().all(|w| text.contains(w.as_str()))
            })
            .cloned()
            .collect();
        matches.sort_by(|a, b| a.completed.cmp(&b.completed).then_with(|| by_date(a, b)));
        let count = matches.len();
        return vec![Group { count: Some(count), ..group("search", "Results".into(), matches) }];
    }
    let inbox_add = |date: Option<&str>| QuickAddDefaults {
        project: index.inbox.clone(),
        schedule: Schedule { date: date.map(str::to_owned), ..Schedule::default() },
        ..QuickAddDefaults::default()
    };
    match view {
        View::Today => {
            let overdue = late();
            let mut day: Vec<Occurrence> =
                occurrences_in(&index.tasks, ledger, today, today).into_iter().filter(|o| o.date == today && !o.skipped).collect();
            day.sort_by(|a, b| {
                a.time
                    .as_deref()
                    .unwrap_or("99:99")
                    .cmp(b.time.as_deref().unwrap_or("99:99"))
                    .then(a.task.priority.cmp(&b.task.priority))
                    .then_with(|| a.key.cmp(&b.key))
            });
            let mut out = Vec::new();
            if !overdue.is_empty() {
                let count = overdue.len();
                out.push(Group { count: Some(count), overdue: true, reschedule: true, ..group("overdue", "Overdue".into(), overdue) });
            }
            let count = day.iter().filter(|o| !o.done).count();
            out.push(Group {
                count: Some(count),
                occurrences: Some(day),
                add: Some(inbox_add(Some(today))),
                drop: Some(Drop::Date(today.to_owned())),
                ..group("today", format!("{} · Today", long_day(today)), Vec::new())
            });
            out
        }
        View::Calendar | View::Completed => Vec::new(),
        View::Upcoming => {
            let overdue = late();
            let days: Vec<String> = (0..14).map(|i| add_days(today, i)).collect();
            let last = days.last().cloned().unwrap_or_default();
            let mut later: Vec<Arc<TaskEntry>> = open.iter().filter(|t| date_of(t).is_some_and(|d| d > last)).cloned().collect();
            later.sort_by(|a, b| by_date(a, b));
            let mut out = Vec::new();
            if !overdue.is_empty() {
                let count = overdue.len();
                out.push(Group { count: Some(count), overdue: true, ..group("overdue", "Overdue".into(), overdue) });
            }
            for day in &days {
                // Routines are the day's folded line, not rows.
                let tasks: Vec<Arc<TaskEntry>> = dated(day).into_iter().filter(|t| !t.is_routine()).collect();
                out.push(Group {
                    add: Some(inbox_add(Some(day))),
                    drop: Some(Drop::Date(day.clone())),
                    day: Some(day.clone()),
                    ..group(day, long_day(day), tasks)
                });
            }
            if !later.is_empty() {
                let count = later.len();
                out.push(Group { count: Some(count), ..group("later", "Later".into(), later) });
            }
            out
        }
        View::Label(label) => {
            let lower = label.to_lowercase();
            let tagged: Vec<Arc<TaskEntry>> = index
                .tasks
                .iter()
                .filter(|t| (show_completed || !t.completed) && t.labels.iter().any(|l| l.to_lowercase() == lower))
                .cloned()
                .collect();
            index
                .projects
                .iter()
                .filter_map(|p| {
                    let mut tasks: Vec<Arc<TaskEntry>> = tagged.iter().filter(|t| t.path == p.path).cloned().collect();
                    tasks.sort_by(|a, b| by_date(a, b));
                    (!tasks.is_empty()).then(|| {
                        let count = tasks.len();
                        Group { count: Some(count), ..group(&p.path, if p.inbox { "Inbox".into() } else { p.name.clone() }, tasks) }
                    })
                })
                .collect()
        }
        View::Inbox | View::Project(_) => {
            let path = match view {
                View::Project(path) => path.clone(),
                _ => index.inbox.clone(),
            };
            let Some(project) = index.project(&path) else { return Vec::new() };
            let note = index.notes.get(&path);
            let first_section = project.sections.first().map(|s| s.line);
            let top = |section: Option<&str>| -> Vec<Arc<TaskEntry>> {
                note.map(|n| {
                    n.tasks
                        .iter()
                        .filter(|t| t.parent.is_none() && t.section.as_deref() == section && (show_completed || !t.completed))
                        .cloned()
                        .collect()
                })
                .unwrap_or_default()
            };
            let _ = first_section;
            let mut out = vec![Group {
                tree: true,
                add: Some(QuickAddDefaults { project: path.clone(), ..QuickAddDefaults::default() }),
                drop: Some(Drop::Move { project: path.clone(), section: None }),
                ..group(&format!("{path}#"), String::new(), top(None))
            }];
            for section in &project.sections {
                let tasks = top(Some(&section.title));
                let count = tasks.len();
                out.push(Group {
                    count: Some(count),
                    tree: true,
                    add: Some(QuickAddDefaults {
                        project: path.clone(),
                        section: Some(section.title.clone()),
                        ..QuickAddDefaults::default()
                    }),
                    drop: Some(Drop::Move { project: path.clone(), section: Some(section.title.clone()) }),
                    ..group(&format!("{path}#{}", section.line), section.title.clone(), tasks)
                });
            }
            out
        }
    }
}

/// `CompletedLog`: what was done, newest first, from the ledger and ✅ dates.
fn completed_days(index: &TaskIndex, data: &organize::ledger::TaskData, ledger: &dyn Ledger) -> Vec<(String, Vec<Done>)> {
    let zone = clock::zone();
    let mut items: Vec<(String, String, Done)> = Vec::new();
    let mut logged = HashSet::new();
    for row in data.completions.values().filter_map(Value::as_object) {
        if !organize::rows::is_live(Some(row)) {
            continue;
        }
        let Some(id) = organize::rows::str_field(row, "task_id") else { continue };
        let Some(task) = index.by_id.get(id) else { continue };
        let (day, time) = organize::log::completed_at(row, zone);
        let at = organize::rows::str_field(row, "completed_at").unwrap_or_default().to_owned();
        let occurrence = organize::rows::str_field(row, "occurrence_date").unwrap_or_default().to_owned();
        logged.insert(id.to_owned());
        items.push((
            day.clone(),
            at,
            Done {
                day,
                key: organize::rows::str_field(row, "id").unwrap_or_default().to_owned(),
                task: task.clone(),
                time,
                occurrence,
                recurring: task.recurrence.is_some() && !task.completed,
            },
        ));
    }
    let _ = ledger;
    // Tasks completed before the ledger began keep their ✅ date.
    for task in &index.tasks {
        if task.completed
            && let Some(done) = &task.done
            && !task.id.as_ref().is_some_and(|id| logged.contains(id))
        {
            items.push((
                done.clone(),
                done.clone(),
                Done {
                    day: done.clone(),
                    key: task.key(),
                    task: task.clone(),
                    time: String::new(),
                    occurrence: task.date.clone().unwrap_or_else(|| done.clone()),
                    recurring: false,
                },
            ));
        }
    }
    items.sort_by(|a, b| b.1.cmp(&a.1));
    let mut days: Vec<(String, Vec<Done>)> = Vec::new();
    for (day, _, done) in items {
        match days.iter_mut().find(|(d, _)| *d == day) {
            Some((_, list)) => list.push(done),
            None => days.push((day, vec![done])),
        }
    }
    days
}

impl TasksPane {
    fn render_item(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(item) = self.items.get(ix).cloned() else { return div().into_any_element() };
        let pal = *::ui::colors(cx);
        let today = clock::today();
        let index = self.organize.read(cx).index.clone();
        let body = match item {
            Item::Notice => self.render_notice(pal, cx).mt(px(8.)).into_any_element(),
            Item::Loading => {
                div().py(px(32.)).px(px(8.)).text_center().text_color(pal.muted_foreground).child("Loading tasks…").into_any_element()
            }
            Item::Empty(text) => div().py(px(32.)).px(px(8.)).text_center().text_color(pal.muted_foreground).child(text).into_any_element(),
            Item::DayEmpty => div()
                .py(px(8.))
                .px(px(32.))
                .text_size(px(12.))
                .text_color(pal.muted_foreground)
                .child("Nothing planned for today.")
                .into_any_element(),
            Item::Title(g) => match self.groups.get(g).and_then(|grp| grp.day.clone()) {
                Some(day) if self.view == View::Upcoming => self.render_day_title(g, &day, pal, cx),
                _ if matches!(self.view, View::Project(_) | View::Inbox | View::Upcoming) && self.query.trim().is_empty() => {
                    self.render_section_title(g, pal, cx)
                }
                _ => self.render_group_title(g, pal, cx),
            },
            Item::Gap => div().h(px(12.)).into_any_element(),
            Item::ProjectHead => self.render_project_head(pal, window, cx),
            Item::Routines(day) => self.render_routines(&day, pal, cx),
            Item::RoutineRow(o) => self.render_routine_row(&o, &index, pal, cx),
            Item::Missed(o) => self.render_missed(&o, &index, pal, cx),
            Item::DoneMore { day, hidden } => self.render_done_more(&day, hidden, cx),
            Item::Rail => match self.side_content(pal, cx) {
                Some(content) => div().mt(px(24.)).border_t_1().border_color(pal.border).child(content).into_any_element(),
                None => div().into_any_element(),
            },
            Item::Row { group, task, depth, occurrence } => {
                self.render_row(group, &task, depth, occurrence, &today, &index, pal, window, cx)
            }
            Item::Add(g) => {
                let drop = self.groups.get(g).and_then(|grp| grp.drop.clone());
                ::ui::Button::new(("task-add", g))
                    .label("Add task")
                    .icon("plus")
                    .quiet()
                    .small()
                    .w_full()
                    .justify_start()
                    .pl(px(8.))
                    .on_click(cx.listener(move |this, _, window, cx| this.open_composer(g, window, cx)))
                    .when_some(drop, |d, drop| self.drop_target(d, drop, cx))
                    .into_any_element()
            }
            Item::Composer(_) => {
                self.composer.as_ref().map(|(_, c)| c.clone().into_any_element()).unwrap_or_else(|| div().into_any_element())
            }
            Item::AddSection => div()
                .id("task-add-section")
                .flex()
                .items_center()
                .w_full()
                .gap(px(10.))
                .mt(px(16.))
                .py(px(6.))
                .text_color(pal.danger)
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .opacity(0.)
                .group_hover("tasks-scroll", |s| s.opacity(0.8))
                .hover(|s| s.opacity(1.))
                .child(div().flex_1().h(px(1.)).bg(pal.danger))
                .child("Add section")
                .child(div().flex_1().h(px(1.)).bg(pal.danger))
                .on_click(cx.listener(|this, _, window, cx| this.start_naming(Naming::Section, window, cx)))
                .into_any_element(),
            Item::SectionForm => self.render_name_form(true, pal, cx).mt(px(20.)).mb(px(8.)).into_any_element(),
            Item::DoneTitle { day, count } => self.render_done_title(&day, count, pal, cx),
            Item::DoneRow(done) => self.render_done(&done, &today, &index, pal, cx),
            Item::Bottom => div().h(px(80.)).into_any_element(),
        };
        // `.tasks-scroll > * { max-width: 804px; margin-inline: auto }`, inside 28 px padding.
        let padding = if self.width.get() <= 640. { 16. } else { 28. };
        div().w_full().px(px(padding)).child(div().w_full().max_w(px(804.)).mx_auto().child(body)).into_any_element()
    }

    fn drop_target<E: InteractiveElement + StatefulInteractiveElement + Styled + 'static>(
        &self,
        element: E,
        drop: Drop,
        cx: &mut Context<Self>,
    ) -> E {
        let pal = *::ui::colors(cx);
        element
            .drag_over::<DraggedTask>(move |style, _, _, _| style.bg(pal.drop_target))
            .on_drop(cx.listener(move |this, dragged: &DraggedTask, _, cx| this.drop_on(&drop, dragged, cx)))
    }

    fn render_group_title(&mut self, g: usize, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let group = self.groups[g].clone();
        let title = div()
            .id(("task-group-title", g))
            .mt(px(20.))
            .flex()
            .items_baseline()
            .gap(px(8.))
            .py(px(6.))
            .pr(px(4.))
            .border_b_1()
            .border_color(pal.border)
            .text_size(px(14.))
            .font_weight(FontWeight::BOLD)
            .child(div().when(group.overdue, |d| d.text_color(pal.danger)).child(group.title.clone()))
            .when_some(group.count.filter(|c| *c > 0), |d, count| {
                d.child(div().text_size(px(12.)).font_weight(FontWeight::NORMAL).text_color(pal.muted_foreground).child(count.to_string()))
            })
            .when(group.reschedule, |d| {
                d.child(
                    ::ui::Button::new("reschedule-overdue")
                        .label("Reschedule to today")
                        .link()
                        .xsmall()
                        .ml_auto()
                        .on_click(cx.listener(|this, _, _, cx| this.reschedule_overdue(cx))),
                )
            });
        match group.drop {
            Some(drop) => self.drop_target(title, drop, cx).into_any_element(),
            None => title.into_any_element(),
        }
    }

    fn render_notice(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Div {
        let Some(notice) = &self.notice else { return div() };
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(12.))
            .pr(px(8.))
            .py(px(7.))
            .rounded(px(7.))
            .bg(pal.hover)
            .text_color(pal.foreground)
            .text_size(px(13.))
            .child(div().flex_1().min_w_0().truncate().child(notice.text.clone()))
            .when(notice.undo.is_some(), |d| {
                d.child(
                    ::ui::Button::new("notice-undo")
                        .label("Undo")
                        .link()
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.undo_notice(cx))),
                )
            })
            .child(::ui::Button::new("notice-dismiss").icon("x").quiet().small().tooltip("Dismiss").on_click(cx.listener(
                |this, _, _, cx| {
                    this.notice = None;
                    this.built = None;
                    cx.notify();
                },
            )))
    }

    fn render_name_form(&self, section: bool, pal: ::ui::Colors, cx: &mut Context<Self>) -> Div {
        // A section's name reads as the heading it becomes.
        let field = ::ui::TextField::new(&self.name).when(section, |f| f.input_text_size(px(14.)).font_weight(FontWeight::BOLD));
        let _ = pal;
        let empty = self.name.read(cx).value().trim().is_empty();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.naming = None;
                    this.built = None;
                    window.focus(&this.focus_handle, cx);
                    cx.notify();
                }
            }))
            .child(field)
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(
                        ::ui::Button::new("name-submit")
                            .label(if section { "Add section" } else { "Add" })
                            .primary()
                            .small()
                            .disabled(empty)
                            .on_click(cx.listener(|this, _, window, cx| {
                                let text = this.name.read(cx).value().trim().to_owned();
                                this.submit_name(&text, window, cx);
                            })),
                    )
                    .child(::ui::Button::new("name-cancel").label("Cancel").secondary().small().on_click(cx.listener(|this, _, _, cx| {
                        this.naming = None;
                        this.built = None;
                        cx.notify();
                    }))),
            )
    }

    /// The one-line task row (`pieces::task_line`): the priority ring,
    /// label dot and title, then its time, length, sub-tasks, block (or Not
    /// placed) and project. A click shows its details; hovering shows Set
    /// date and More over its right side.
    #[allow(clippy::too_many_arguments)]
    fn render_row(
        &mut self,
        group: usize,
        task: &Arc<TaskEntry>,
        depth: usize,
        occurrence: Option<Occurrence>,
        today: &str,
        index: &TaskIndex,
        pal: ::ui::Colors,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let group_info = self.groups.get(group).cloned();
        let tree = group_info.as_ref().is_some_and(|g| g.tree);
        let label_view = matches!(self.view, View::Label(_));
        let title = display_title(&task.title);
        let done = occurrence.as_ref().map_or(task.completed, |o| o.done);
        let key = task.key();
        let day_key = occurrence.as_ref().map_or(String::new(), |o| o.day.clone());
        let all = index.children_of(task);
        let kids = if tree { all.iter().filter(|c| self.show_completed || !c.completed).count() } else { 0 };
        let shut = self.collapsed.contains(&key);
        let row_id = SharedString::from(format!("task-row-{key}-{day_key}"));
        let at_cursor = self.cursor.as_ref().is_some_and(|(k, day)| *k == key && *day == day_key);
        let selected = self
            .selected(cx)
            .is_some_and(|(k, d)| k == key && (occurrence.is_none() || d.as_deref() == occurrence.as_ref().map(|o| o.day.as_str())));
        let dragged = DraggedTask { task: task.reference(), title: title.clone() };
        let link_task = task.clone();
        let weak = cx.entity().downgrade();
        let on_link: ui::OnLink = Rc::new(move |target: &str, modifiers, _, cx| {
            let target = target.to_owned();
            let task = link_task.clone();
            let _ = weak.update(cx, |this, cx| this.follow(&task, &target, modifiers, cx));
        });
        let collapse = (kids > 0).then(|| {
            div()
                .id(SharedString::from(format!("collapse-{key}")))
                .absolute()
                .left(px(-20.))
                .top(px(7.))
                .size(px(20.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(
                    ::ui::Icon::new(if shut { "chevron-right" } else { "chevron-down" })
                        .size(::ui::IconSize::Sm)
                        .color(pal.muted_foreground),
                )
                .tooltip(::ui::tip(if shut { "Show sub-tasks" } else { "Hide sub-tasks" }))
                .on_click(cx.listener({
                    let key = key.clone();
                    move |this, _, _, cx| {
                        cx.stop_propagation();
                        if !this.collapsed.remove(&key) {
                            this.collapsed.insert(key.clone());
                        }
                        this.built = None;
                        cx.notify();
                    }
                }))
        });
        let toggle_task = task.clone();
        let toggle_occurrence = occurrence.clone();
        let checkbox = ui::checkbox(SharedString::from(format!("check-{key}-{day_key}")), done, task.priority, 16., pal)
            .tooltip(format!("{} {title}", if done { "Reopen" } else { "Complete" }))
            .on_change(cx.listener(move |this, _: &bool, _, cx| {
                cx.stop_propagation();
                match &toggle_occurrence {
                    Some(o) => this.toggle_occurrence(o, cx),
                    None => this.toggle(&toggle_task, None, cx),
                }
            }))
            .into_any_element();
        // The right side.
        let (date, time, length) = match &occurrence {
            Some(o) => (Some(o.date.clone()), o.time.clone(), o.duration),
            None => (task.date.clone(), task.time.clone(), task.duration),
        };
        let in_day = group_info.as_ref().is_some_and(|g| g.day.is_some() || g.key == "today");
        let when = match (&time, &date) {
            (Some(t), _) => {
                let start = organize::layout::minutes_of(t);
                let at = match length {
                    Some(l) if l > 0 => pieces::range(start, start + i64::from(l)),
                    _ => pieces::clock(start),
                };
                let at = if in_day { at } else { format!("{} {at}", day_label(date.as_deref().unwrap_or(today), today)) };
                Some((at, pal.muted_foreground))
            }
            (None, Some(d)) if d.as_str() < today && !done => Some((organize::format::short_weekday(d).to_owned(), pal.danger)),
            (None, Some(d)) if !in_day => {
                let tone = organize::format::day_tone(d, today);
                let color = match tone {
                    organize::format::DayTone::Today => pal.success,
                    organize::format::DayTone::Tomorrow => pal.warning,
                    _ => pal.muted_foreground,
                };
                Some((
                    if days_between(today, d) < 7 && days_between(today, d) > 1 {
                        organize::format::short_weekday(d).to_owned()
                    } else {
                        day_label(d, today)
                    },
                    color,
                ))
            }
            _ => None,
        };
        let subtasks =
            (!all.is_empty() && occurrence.is_none()).then(|| format!("{}/{}", all.iter().filter(|c| c.completed).count(), all.len()));
        let block = match pieces::block_name(task, index, today) {
            Some(name) => Some(Some(name)),
            None if pieces::shows_not_placed(task) => Some(None),
            None => None,
        };
        let project = (!tree && !label_view && !self.narrow()).then(|| index.project_label(task));
        let meta = pieces::RowMeta {
            when,
            length: length.filter(|_| time.is_none()).map(|l| pieces::minutes_label(l as i64)),
            subtasks,
            block,
            project,
        };
        let date_task = task.clone();
        let actions_task = task.clone();
        let open_popup = self.popup_open();
        let date_open = open_popup.as_deref() == Some(popup_key("tasks-date", task).as_str());
        let menu_open = open_popup.as_deref() == Some(popup_key("tasks-menu", task).as_str());
        let hover_bg = ::ui::mix(pal.document, pal.list_hover, 0.6);
        let actions = div()
            .absolute()
            .right(px(2.))
            .top_0()
            .bottom_0()
            .flex()
            .items_center()
            .gap(px(2.))
            .pl(px(6.))
            .rounded(px(6.))
            .bg(if selected { pal.selected } else { hover_bg })
            .when(!date_open && !menu_open, |d| d.invisible().group_hover("task-row", |s| s.visible()))
            .child(
                ::ui::Button::new(SharedString::from(format!("date-{key}")))
                    .icon("calendar-days")
                    .quiet()
                    .xsmall()
                    .open(date_open)
                    .tooltip("Set date")
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        if ::ui::press::reopens_click(&popup_key("tasks-date", &date_task), event) {
                            return;
                        }
                        this.open_date(&date_task, event.position(), window, cx);
                    })),
            )
            .child(
                ::ui::Button::new(SharedString::from(format!("more-{key}")))
                    .icon("ellipsis")
                    .quiet()
                    .xsmall()
                    .open(menu_open)
                    .tooltip("More actions")
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        if ::ui::press::reopens_click(&popup_key("tasks-menu", &actions_task), event) {
                            return;
                        }
                        this.popup = Some(Popup::Menu { task: actions_task.clone(), at: event.position(), confirming: false });
                        cx.notify();
                    })),
            );
        let open_task = task.reference();
        let open_day = occurrence.as_ref().filter(|o| o.recurring).map(|o| o.day.clone());
        let title_text = ui::task_text(SharedString::from(format!("title-{key}")), &title, pal, Some(on_link));
        let row = pieces::task_line(row_id, checkbox, pieces::task_color(task, &pal), title_text, meta, done, &pal)
            .group("task-row")
            .relative()
            .cursor_pointer()
            .when(selected, |d| d.bg(pal.selected))
            .when(!selected, |d| d.hover(move |s| s.bg(hover_bg)))
            // The task cursor: an accent bar at the row's edge.
            .when(at_cursor, |row| {
                row.child(div().absolute().left(px(-6.)).top(px(6.)).bottom(px(6.)).w(px(3.)).rounded(px(2.)).bg(pal.accent))
            })
            .children(collapse)
            .child(actions)
            .on_click(cx.listener(move |this, _, window, cx| this.open_details(&open_task, open_day.clone(), window, cx)))
            .on_drag(dragged, |dragged, _, _, cx| drag_chip(dragged, cx));
        let row = if tree {
            let target = task.clone();
            row.drag_over::<DraggedTask>(move |style, _, _, _| style.border_t_2().border_color(pal.accent))
                .on_drop(cx.listener(move |this, dragged: &DraggedTask, _, cx| this.drop_before(&target, dragged, cx)))
                .into_any_element()
        } else if let Some(drop) = group_info.and_then(|g| g.drop) {
            self.drop_target(row, drop, cx).into_any_element()
        } else {
            row.into_any_element()
        };
        div().pl(px(depth as f32 * 26.)).child(row).into_any_element()
    }

    /// A done row: the time, the checked ring, label dot and title, and the
    /// block it was done in (else its project), or a routine's length.
    fn render_done(&mut self, done: &Done, today: &str, index: &TaskIndex, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let title = display_title(&done.task.title);
        let reopen = done.clone();
        let open = done.task.reference();
        let open_day = done.recurring.then(|| done.occurrence.clone());
        let right = if done.recurring {
            let length = done.task.duration.map(|d| pieces::minutes_label(d as i64)).unwrap_or_default();
            let day = if done.occurrence != done.day { format!("for {}", day_label(&done.occurrence, today)) } else { String::new() };
            [length, day].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
        } else {
            match done.task.block.as_ref().and_then(|b| index.by_id.get(&b.routine)) {
                Some(routine) => display_title(&routine.title),
                None => format!(
                    "{}{}",
                    if done.task.path == index.inbox { "Inbox".to_owned() } else { project_name(&done.task.path) },
                    done.task.section.as_ref().map_or(String::new(), |s| format!(" / {s}"))
                ),
            }
        };
        let check = ui::checkbox(SharedString::from(format!("done-check-{}", done.key)), true, done.task.priority, 16., pal)
            .tooltip(format!("Reopen {title}"))
            .on_change(cx.listener(move |this, _: &bool, _, cx| {
                cx.stop_propagation();
                if reopen.recurring {
                    let task = reopen.task.clone();
                    this.toggle(&task, Some(reopen.occurrence.clone()), cx);
                } else {
                    let organize = this.organize.clone();
                    let ledger = organize.update(cx, |o, _| o.ledger());
                    let occurrence = current_occurrence(&reopen.task, ledger.as_ref(), &clock::today());
                    this.toggle_occurrence(&occurrence, cx);
                }
            }))
            .into_any_element();
        let title_text = ui::task_text(SharedString::from(format!("done-title-{}", done.key)), &title, pal, None);
        let meta = pieces::RowMeta { length: (!right.is_empty()).then_some(right), ..Default::default() };
        let hover_bg = ::ui::mix(pal.document, pal.list_hover, 0.6);
        div()
            .flex()
            .items_center()
            .child(
                div()
                    .w(px(46.))
                    .flex_none()
                    .text_size(px(11.5))
                    .tabular_nums()
                    .text_color(pal.muted_foreground)
                    .child(if done.time.is_empty() { String::new() } else { pieces::clock(organize::layout::minutes_of(&done.time)) }),
            )
            .child(
                pieces::task_line(
                    SharedString::from(format!("done-{}", done.key)),
                    check,
                    pieces::task_color(&done.task, &pal),
                    title_text,
                    meta,
                    false,
                    &pal,
                )
                .flex_1()
                .min_w_0()
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(cx.listener(move |this, _, window, cx| this.open_details(&open, open_day.clone(), window, cx))),
            )
            .into_any_element()
    }

    /// Follows a link or tag in a task title.
    fn follow(&mut self, task: &TaskEntry, target: &str, modifiers: Modifiers, cx: &mut Context<Self>) {
        if let Some(tag) = target.strip_prefix("tag:") {
            self.set_view(View::Label(tag.to_owned()), cx);
            return;
        }
        let target = target.strip_prefix("wiki:").map_or_else(|| target.to_owned(), |t| format!("[[{t}]]"));
        cx.emit(PaneEvent::Link { from: task.path.clone(), target, options: LinkOptions::from_modifiers(modifiers) });
    }

    fn open_date(&mut self, task: &Arc<TaskEntry>, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let value =
            Schedule { date: task.date.clone(), time: task.time.clone(), duration: task.duration, recurrence: task.recurrence.clone() };
        let picker = cx.new(|cx| DatePicker::new(value, clock::today(), window, cx));
        let target = task.reference();
        let subscription = cx.subscribe_in(&picker, window, move |this: &mut Self, _, event: &DateEvent, _, cx| match event {
            DateEvent::Changed { value, close } => {
                this.update_task(
                    &target,
                    TaskPatch::schedule(value.date.clone(), value.time.clone(), value.duration, value.recurrence.clone()),
                    cx,
                );
                if *close {
                    this.popup = None;
                }
                cx.notify();
            }
            DateEvent::Close => {
                this.popup = None;
                cx.notify();
            }
        });
        self._subscriptions.push(subscription);
        picker.update(cx, |p, cx| p.focus(window, cx));
        self.popup = Some(Popup::Date { task: task.clone(), at, picker });
        cx.notify();
    }

    /// The open popup's key, so its trigger can show as open (and hide its tooltip).
    fn popup_open(&self) -> Option<String> {
        Some(match self.popup.as_ref()? {
            Popup::Date { task, .. } => popup_key("tasks-date", task),
            Popup::Menu { task, .. } => popup_key("tasks-menu", task),
            Popup::Replan { .. } => "tasks-replan".into(),
        })
    }

    fn render_popup(&mut self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let weak = cx.entity().downgrade();
        let close = move |_: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |this, cx| {
                this.popup = None;
                cx.notify();
            });
        };
        match self.popup.as_ref()? {
            Popup::Date { task, at, picker } => Some(
                ::ui::popover_at(
                    popup_key("tasks-date", task),
                    *at,
                    ::ui::Panel::popover().w(px(300.)).p(px(10.)).child(picker.clone()),
                    close,
                )
                .into_any_element(),
            ),
            Popup::Menu { task, at, confirming } => {
                let task = task.clone();
                let confirming = *confirming;
                let (focus, reveal, delete) = (task.clone(), task.clone(), task.clone());
                let menu = ::ui::Panel::popover()
                    .min_w(px(192.))
                    .p(px(4.))
                    .when(!task.completed, |d| {
                        d.child(::ui::MenuRow::new("menu-focus", "Start focus").icon("timer").on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.popup = None;
                                let linked = organize::pomodoro::LinkedTask::of(&focus);
                                let title = linked.title.clone();
                                this.organize.update(cx, |o, cx| {
                                    o.pomodoro_change(cx, |state, settings, now| organize::pomodoro::focus_on(state, linked, settings, now))
                                });
                                this.show_notice(Notice::text(format!("Focusing on {title}")), cx);
                            },
                        )))
                    })
                    .child(::ui::MenuRow::new("menu-reveal", "Show in note").icon("file-text").on_click(cx.listener(
                        move |this, event: &ClickEvent, _, cx| {
                            this.popup = None;
                            cx.emit(PaneEvent::Open {
                                path: reveal.path.clone(),
                                offset: Some(reveal.offset),
                                options: LinkOptions::from_modifiers(event.modifiers()),
                            });
                            cx.notify();
                        },
                    )))
                    .child(
                        ::ui::MenuRow::new("menu-delete", if confirming { "Delete task and sub-tasks" } else { "Delete task" })
                            .icon("trash")
                            .text_color(pal.danger)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !confirming {
                                    if let Some(Popup::Menu { confirming, .. }) = &mut this.popup {
                                        *confirming = true;
                                    }
                                    cx.notify();
                                    return;
                                }
                                this.popup = None;
                                this.remove(&delete.reference(), cx);
                            })),
                    );
                Some(::ui::popover_at(popup_key("tasks-menu", &task), *at, menu, close).into_any_element())
            }
            Popup::Replan { at } => {
                let row = |id: &'static str, icon: Option<&'static str>, label: String| {
                    ::ui::MenuRow::new(id, label).when_some(icon, |row, icon| row.icon(icon))
                };
                let mut menu = ::ui::Panel::popover().min_w(px(192.)).p(px(4.)).child(
                    row("replan-now", Some("check"), "Start the rest from now".into()).on_click(cx.listener(|this, _, _, cx| {
                        let (rest, minutes) = this.rest_of_day(cx);
                        this.replan(organize::replan::pack_from_now(&rest, minutes), "Started the rest of the day from now", cx);
                    })),
                );
                for by in [15i64, 30, 60] {
                    menu = menu.child(
                        row(["replan-15", "replan-30", "replan-60"][(by / 30) as usize], None, format!("Push the rest {by} min later"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let (rest, minutes) = this.rest_of_day(cx);
                                this.replan(organize::replan::shift(&rest, by, minutes), &format!("Pushed later by {by} min"), cx);
                            })),
                    );
                }
                let menu = menu
                    .child(row("replan-squeeze", None, "Squeeze the rest into the time left".into()).on_click(cx.listener(
                        |this, _, _, cx| {
                            let (rest, minutes) = this.rest_of_day(cx);
                            this.replan(organize::replan::compress(&rest, minutes, 5), "Squeezed into the time left", cx);
                        },
                    )))
                    .child(row("replan-skip", None, "Skip the rest of today’s routines".into()).on_click(cx.listener(|this, _, _, cx| {
                        this.popup = None;
                        let (rest, _) = this.rest_of_day(cx);
                        let result = this.organize.update(cx, |o, cx| {
                            o.act(true, cx, |a| {
                                for item in rest.iter().filter(|i| i.recurring) {
                                    a.skip(&item.task.reference(), &item.day, true)?;
                                }
                                Ok(())
                            })
                        });
                        if let Err(error) = result {
                            this.fail(error, cx);
                        }
                    })))
                    .child(row("replan-reset", None, "Reset day to routine".into()).on_click(cx.listener(|this, _, _, cx| {
                        this.popup = None;
                        this.reset_day(&clock::today(), cx);
                    })));
                Some(::ui::popover_at("tasks-replan", *at, menu, close).into_any_element())
            }
        }
    }

    /// The sidebar: Add task, Today, Upcoming, Calendar, Inbox, Completed,
    /// the projects and labels (each with its colour), and Planning rules
    /// at the bottom. The search field opens from beside Add task.
    fn render_nav(&mut self, pal: ::ui::Colors, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let organize = self.organize.clone();
        let (index, ledger) = organize.update(cx, |o, _| (o.index.clone(), o.ledger()));
        let today = clock::today();
        let open: Vec<&Arc<TaskEntry>> = index.tasks.iter().filter(|t| !t.completed).collect();
        let mut counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        let mut labels: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for task in &open {
            *counts.entry(task.path.as_str()).or_default() += 1;
            for label in &task.labels {
                *labels.entry(label.clone()).or_default() += 1;
            }
        }
        let due = open
            .iter()
            .filter(|t| {
                let day = open_date(t, ledger.as_ref(), &today).unwrap_or_else(|| "9999".into());
                day == today || (day.as_str() < today.as_str() && t.time.is_none())
            })
            .count();
        let searching = !self.query.trim().is_empty();
        enum Lead {
            Icon(&'static str),
            Dot(Hsla),
        }
        let item = |this: &mut Self,
                    id: String,
                    lead: Lead,
                    label: String,
                    active: bool,
                    view: Option<View>,
                    count: Option<usize>,
                    drop: Option<Drop>,
                    cx: &mut Context<Self>|
         -> AnyElement {
            let current = active && !searching;
            let lead: AnyElement = match lead {
                Lead::Icon(icon) => ::ui::Icon::new(icon)
                    .size_px(px(16.))
                    .color(if current { pal.selected_foreground } else { pal.muted_foreground })
                    .into_any_element(),
                Lead::Dot(color) => div().w(px(16.)).flex_none().flex().justify_center().child(pieces::label_dot(color)).into_any_element(),
            };
            let row = div()
                .id(SharedString::from(id))
                .w_full()
                .flex()
                .items_center()
                .gap(px(9.))
                .px(px(8.))
                .py(px(5.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_color(if current { pal.selected_foreground } else { pal.foreground })
                .when(current, |d| d.bg(pal.selected).font_weight(FontWeight::SEMIBOLD))
                .when(!current, |d| d.hover(move |s| s.bg(pal.list_hover).text_color(pal.list_hover_foreground)))
                .child(lead)
                .child(div().flex_1().min_w_0().truncate().child(label))
                .when_some(count.filter(|c| *c > 0), |d, c| {
                    d.child(div().text_size(px(12.)).text_color(pal.muted_foreground).child(c.to_string()))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.search.update(cx, |s, cx| s.set_value("", window, cx));
                    this.query.clear();
                    match &view {
                        Some(view) => this.set_view(view.clone(), cx),
                        None => this.open_rules(cx),
                    }
                }));
            match drop {
                Some(drop) => this.drop_target(row, drop, cx).into_any_element(),
                None => row.into_any_element(),
            }
        };
        let view = self.view.clone();
        let fixed = vec![
            item(
                self,
                "nav-today".into(),
                Lead::Icon("calendar-check"),
                "Today".into(),
                view == View::Today,
                Some(View::Today),
                Some(due),
                Some(Drop::Date(today.clone())),
                cx,
            ),
            item(
                self,
                "nav-upcoming".into(),
                Lead::Icon("list"),
                "Upcoming".into(),
                view == View::Upcoming,
                Some(View::Upcoming),
                None,
                None,
                cx,
            ),
            item(
                self,
                "nav-calendar".into(),
                Lead::Icon("calendar-days"),
                "Calendar".into(),
                view == View::Calendar,
                Some(View::Calendar),
                None,
                None,
                cx,
            ),
            item(
                self,
                "nav-inbox".into(),
                Lead::Icon("inbox"),
                "Inbox".into(),
                view == View::Inbox,
                Some(View::Inbox),
                counts.get(index.inbox.as_str()).copied(),
                Some(Drop::Move { project: index.inbox.clone(), section: None }),
                cx,
            ),
            item(
                self,
                "nav-completed".into(),
                Lead::Icon("circle-check"),
                "Completed".into(),
                view == View::Completed,
                Some(View::Completed),
                None,
                None,
                cx,
            ),
        ];
        let rules = item(self, "nav-rules".into(), Lead::Icon("scroll-text"), "Planning rules".into(), false, None, None, None, cx);
        let projects: Vec<AnyElement> = index
            .projects
            .iter()
            .filter(|p| !p.inbox)
            .map(|p| {
                let active = view == View::Project(p.path.clone());
                let color = screens::project_color(&index, &p.path, &pal);
                item(
                    self,
                    format!("nav-project-{}", p.path),
                    Lead::Dot(color),
                    p.label(),
                    active,
                    Some(View::Project(p.path.clone())),
                    counts.get(p.path.as_str()).copied(),
                    Some(Drop::Move { project: p.path.clone(), section: None }),
                    cx,
                )
            })
            .collect();
        let label_items: Vec<AnyElement> = labels
            .iter()
            .map(|(label, count)| {
                let active = view == View::Label(label.clone());
                item(
                    self,
                    format!("nav-label-{label}"),
                    Lead::Dot(pieces::label_color(label, &pal)),
                    label.clone(),
                    active,
                    Some(View::Label(label.clone())),
                    Some(*count),
                    None,
                    cx,
                )
            })
            .collect();
        let heading = |text: &'static str| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .mt(px(16.))
                .mb(px(2.))
                .pl(px(8.))
                .pr(px(2.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.muted_foreground)
                .child(text)
        };
        let narrow = self.narrow();
        let show_search = self.search_open || searching;
        let top = div()
            .id("tasks-nav-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .pt(px(12.))
            .px(px(10.))
            .pb(px(12.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .mb(px(8.))
                    .child(
                        ::ui::Button::new("tasks-add")
                            .label("Add task")
                            .icon("plus")
                            .primary()
                            .flex_1()
                            .tooltip("Add a task (Q)")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.overlay = false;
                                this.add_dialog(window, cx);
                            })),
                    )
                    .child(
                        ::ui::Button::new("tasks-search-toggle")
                            .icon("search")
                            .quiet()
                            .selected(show_search)
                            .tooltip("Search tasks")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.search_open = !this.search_open;
                                if this.search_open {
                                    this.search.update(cx, |s, cx| s.focus(window, cx));
                                } else {
                                    this.search.update(cx, |s, cx| s.set_value("", window, cx));
                                    this.query.clear();
                                    this.built = None;
                                }
                                cx.notify();
                            })),
                    )
                    .when(narrow, |d| {
                        d.child(
                            ::ui::Button::new("tasks-nav-close")
                                .icon("panel-left")
                                .quiet()
                                .tooltip("Hide sidebar")
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_nav(cx))),
                        )
                    }),
            )
            .when(show_search, |d| d.child(::ui::TextField::new(&self.search).leading_icon("search").cleanable().mb(px(8.))))
            .child(div().flex().flex_col().gap(px(1.)).children(fixed))
            .child(
                heading("Projects").child(
                    ::ui::Button::new("add-project")
                        .icon("plus")
                        .quiet()
                        .small()
                        .tooltip("Add project")
                        .on_click(cx.listener(|this, _, window, cx| this.start_naming(Naming::Project, window, cx))),
                ),
            )
            .when(self.naming == Some(Naming::Project), |d| d.child(self.render_name_form(false, pal, cx).mt(px(4.)).mb(px(8.))))
            .child(div().flex().flex_col().gap(px(1.)).children(projects).when(index.projects.iter().all(|p| p.inbox), |d| {
                d.child(
                    div()
                        .mx(px(8.))
                        .my(px(4.))
                        .text_size(px(12.))
                        .line_height(relative(1.5))
                        .text_color(pal.muted_foreground)
                        .child(format!("Projects are notes in {}/.", index.folder)),
                )
            }))
            .when(!label_items.is_empty(), |d| d.child(heading("Labels")).child(div().flex().flex_col().gap(px(1.)).children(label_items)));
        div()
            .id("tasks-nav")
            .h_full()
            .min_h_0()
            .bg(pal.surface_sunken)
            .border_r_1()
            .border_color(pal.border)
            .flex()
            .flex_col()
            .when(narrow, |d| d.absolute().top_0().bottom_0().left_0().w(relative(0.85)).max_w(px(280.)).shadow_lg())
            .when(!narrow, |d| d.w(px(250.)).flex_none())
            .child(top)
            .child(div().flex_none().px(px(10.)).py(px(8.)).border_t_1().border_color(pal.border).child(rules))
            .into_any_element()
    }

    /// The planning rules note, opened beside; created on first use.
    fn open_rules(&mut self, cx: &mut Context<Self>) {
        self.overlay = false;
        let folder = self.organize.read(cx).folder();
        let path = organize::index::rules_path(&folder);
        let vault = self.organize.read(cx).vault.clone();
        if !vault.join(&path).exists() {
            let result = self.organize.update(cx, |o, cx| {
                o.act(false, cx, |a| {
                    a.notes
                        .create(&organize::actions::Create::Tasks {
                            title: organize::index::RULES_TITLE.into(),
                            content: organize::RULES_TEMPLATE.into(),
                        })
                        .map(|_| ())
                })
            });
            if result.is_err() {
                self.show_notice(Notice::text("The planning rules note couldn’t be created."), cx);
                return;
            }
        }
        cx.emit(PaneEvent::Open { path, offset: Some(0), options: LinkOptions::default() });
    }

    /// The view's header: its title and a muted line, then its buttons.
    fn render_header(&mut self, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let title = self.title(cx);
        let searching = !self.query.trim().is_empty();
        let nav_toggle = (!self.nav_shown() || self.narrow()).then(|| {
            ::ui::Button::new("tasks-nav-toggle")
                .icon("panel-left")
                .quiet()
                .ml(px(-8.))
                .tooltip(if self.nav_shown() { "Hide sidebar" } else { "Show sidebar" })
                .on_click(cx.listener(|this, _, _, cx| this.toggle_nav(cx)))
        });
        let header_button = |id: &'static str, label: &'static str| ::ui::Button::new(id).label(label).ghost().small();
        let project = match &self.view {
            View::Project(path) => self.organize.read(cx).index.project(path).cloned(),
            View::Inbox => {
                let organize = self.organize.read(cx);
                organize.index.project(&organize.index.inbox).cloned()
            }
            _ => None,
        };
        let today = clock::today();
        let sub = if searching {
            String::new()
        } else {
            match &self.view {
                View::Today => format!("{} · {}", organize::time::long_date(&today), self.today_subtitle(cx)),
                View::Upcoming => format!(
                    "{} – {}",
                    long_day(&today).split(", ").last().unwrap_or(""),
                    long_day(&add_days(&today, 13)).split(", ").last().unwrap_or("")
                ),
                View::Completed => "By day".into(),
                View::Inbox => {
                    let index = self.organize.read(cx).index.clone();
                    let open = index.tasks.iter().filter(|t| t.path == index.inbox && !t.completed && t.parent.is_none()).count();
                    format!("{open} to triage")
                }
                View::Project(path) => path.clone(),
                _ => String::new(),
            }
        };
        let replan_bounds = self.replan_bounds.clone();
        let narrow_padding = self.narrow();
        div()
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(54.))
            .px(px(if narrow_padding { 16. } else { 20. }))
            .border_b_1()
            .border_color(pal.border)
            .children(nav_toggle)
            .child(div().flex_none().text_size(px(19.)).font_weight(FontWeight::BOLD).child(title))
            .when(!sub.is_empty(), |d| {
                d.child(div().min_w_0().truncate().pt(px(3.)).text_size(px(12.5)).text_color(pal.muted_foreground).child(sub))
            })
            .child(div().flex_1())
            .when(self.view == View::Today && !searching, |d| {
                d.child(
                    header_button("tasks-replan", "Re-plan")
                        .icon("wand-sparkles")
                        .relative()
                        .open(matches!(self.popup, Some(Popup::Replan { .. })))
                        .tooltip("Re-plan the rest of the day")
                        .child(::ui::measure(replan_bounds))
                        .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                            if ::ui::press::reopens_click("tasks-replan", event) {
                                return;
                            }
                            let b = this.replan_bounds.get();
                            this.popup = Some(Popup::Replan { at: point(b.right() - px(260.), b.bottom() + px(4.)) });
                            cx.notify();
                        })),
                )
            })
            .when(self.view == View::Upcoming && !searching, |d| {
                let shown = self.show_routines;
                d.child(
                    header_button("tasks-show-routines", if shown { "Fold routines" } else { "Show routines" }).selected(shown).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.show_routines = !this.show_routines;
                            this.built = None;
                            cx.notify();
                        }),
                    ),
                )
            })
            .when(matches!(self.view, View::Project(_) | View::Inbox | View::Label(_)) && !searching, |d| {
                let shown = self.show_completed;
                d.child(header_button("tasks-show-completed", if shown { "Hide completed" } else { "Show completed" }).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.show_completed = !this.show_completed;
                        this.built = None;
                        let value = this.show_completed;
                        this.emit_state(patch("completed", Value::Bool(value)), cx);
                        cx.notify();
                    }),
                ))
            })
            .when_some(project.filter(|p| p.exists && !p.inbox && !searching), |d, p| {
                d.child(header_button("tasks-open-note", "Open note").tooltip("Open the project's note").on_click(cx.listener(
                    move |_, event: &ClickEvent, _, cx| {
                        cx.emit(PaneEvent::Open {
                            path: p.path.clone(),
                            offset: Some(0),
                            options: LinkOptions::from_modifiers(event.modifiers()),
                        });
                    },
                )))
            })
            .when(self.view == View::Completed && !searching, |d| {
                d.child(
                    ::ui::Segmented::new("done-filter")
                        .segments(DoneFilter::ALL.map(DoneFilter::label))
                        .selected(DoneFilter::ALL.iter().position(|f| *f == self.done_filter).unwrap_or(0))
                        .small()
                        .on_change(cx.listener(|this, index: &usize, _, cx| {
                            this.done_filter = DoneFilter::ALL[*index];
                            this.built = None;
                            cx.notify();
                        })),
                )
            })
            .when(self.view != View::Completed && !searching, |d| {
                d.child(
                    ::ui::Button::new("tasks-ask-chat")
                        .label(format!("Ask {}", crate::host::chat_target(cx)))
                        .outline()
                        .small()
                        .tooltip("Open chat with this view's tasks attached, and a guide to changing them")
                        .on_click(cx.listener(|this, _, _, cx| this.ask_chat(cx))),
                )
            })
            .into_any_element()
    }
}

impl Render for TasksPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = *::ui::colors(cx);
        let narrow = self.narrow();
        let nav = self.nav_shown();
        let searching = !self.query.trim().is_empty();
        let calendar = self.view == View::Calendar && !searching;
        let replan_open = matches!(self.popup, Some(Popup::Replan { .. }));
        let wide = self.side_wide();
        let selected = self.selected(cx);
        {
            let calendar = self.calendar.read(cx);
            if calendar.replan_open != replan_open || calendar.side_panel != wide || calendar.selected != selected {
                let view = self.calendar.clone();
                let selected = selected.clone();
                cx.defer(move |cx| {
                    view.update(cx, |view, cx| {
                        view.replan_open = replan_open;
                        view.side_panel = wide;
                        view.selected = selected;
                        cx.notify();
                    })
                });
            }
        }
        if !calendar {
            self.build(cx);
        }
        let width = self.width.clone();
        let height = self.height.clone();
        let id = cx.entity_id();
        let measure = canvas(
            move |bounds, _, cx| {
                // The widths layouts change at: narrow, Today's rail below the
                // timeline without the sidebar (860) and with it (860 + 250).
                let side = |w: f32| (w < NARROW, w < 860., w < 1110.);
                let before = side(width.get());
                width.set(f32::from(bounds.size.width));
                height.set(f32::from(bounds.size.height));
                if before != side(width.get()) {
                    cx.notify(id);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let today_view = self.view == View::Today && !searching;
        let details = self.details.clone();
        let main: AnyElement = if details.is_some() && !wide {
            // A narrow pane: the details take the content's place.
            div().flex_1().min_w_0().min_h_0().flex().flex_col().children(details.clone()).into_any_element()
        } else if calendar {
            let banner = self.render_proposal_banner(pal, cx);
            div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .relative()
                .children(banner)
                .child(self.calendar.clone())
                .children(self.notice.as_ref().map(|_| {
                    div()
                        .absolute()
                        .bottom(px(16.))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(self.render_notice(pal, cx).shadow_lg().max_w(px(520.)))
                }))
                .into_any_element()
        } else {
            let list = list(self.list.clone(), cx.processor(|this, ix, window, cx| this.render_item(ix, window, cx))).size_full();
            // `.tasks-scroll { padding-top: 4px }`.
            let scroll = div().id("tasks-scroll").group("tasks-scroll").flex_1().min_h_0().min_w_0().pt(px(4.)).child(list);
            let header = self.render_header(pal, cx);
            if today_view {
                self.render_today(header, pal, window, cx)
            } else {
                div().flex_1().min_w_0().min_h_0().flex().flex_col().child(header).child(scroll).into_any_element()
            }
        };
        // The right panel: the selected task's details, else the view's own
        // (Today draws its rail itself).
        let side: Option<AnyElement> = if !wide || today_view {
            None
        } else if let Some(details) = details {
            Some(pieces::panel("tasks-details-panel", &pal).w(px(PANEL_WIDTH + 30.)).overflow_hidden().child(details).into_any_element())
        } else {
            self.side_content(pal, cx).map(|content| pieces::panel("tasks-side-panel", &pal).child(content).into_any_element())
        };
        let popup = self.render_popup(pal, cx);
        let nav_view = nav.then(|| self.render_nav(pal, window, cx));
        let (side_nav, overlay_nav) = if narrow { (None, nav_view) } else { (nav_view, None) };
        div()
            .id("tasks-pane")
            .key_context("TasksPane")
            .track_focus(&self.focus_handle)
            .size_full()
            .relative()
            .flex()
            .bg(pal.document)
            .text_color(pal.foreground)
            .font_family(::ui::FONT)
            .text_size(px(13.))
            .line_height(relative(1.5))
            .child(measure)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if !this.focus_handle.contains_focused(window, cx) {
                        window.focus(&this.focus_handle, cx);
                    }
                }),
            )
            // Vim mode's task cursor (docs/keymaps.md → Lists and trees).
            .on_action(cx.listener(|this, _: &CursorDown, _, cx| this.move_cursor(true, cx)))
            .on_action(cx.listener(|this, _: &CursorUp, _, cx| this.move_cursor(false, cx)))
            .on_action(cx.listener(|this, _: &ToggleDone, _, cx| this.toggle_at_cursor(cx)))
            .on_action(cx.listener(|this, _: &OpenAtCursor, window, cx| this.open_at_cursor(window, cx)))
            // Vim mode's `o` (docs/keymaps.md → Lists and trees): quick add, as `q`.
            .on_action(cx.listener(|this, _: &NewTask, window, cx| {
                if this.focus_handle.is_focused(window) {
                    this.add_dialog(window, cx);
                }
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                // Only when the pane itself has the keys, not a field.
                if !this.focus_handle.is_focused(window) {
                    return;
                }
                let keys = &event.keystroke;
                if keys.key == "escape" && this.details.is_some() {
                    cx.stop_propagation();
                    this.close_details(window, cx);
                } else if keys.key == "q" && !keys.modifiers.platform && !keys.modifiers.control && !keys.modifiers.alt {
                    cx.stop_propagation();
                    this.add_dialog(window, cx);
                } else if keys.key == "z" && (keys.modifiers.platform || keys.modifiers.control) && !keys.modifiers.alt {
                    cx.stop_propagation();
                    let direction =
                        if keys.modifiers.shift { organize::history::Direction::Redo } else { organize::history::Direction::Undo };
                    this.undo(direction, cx);
                } else if keys.key == "enter" && keys.modifiers.platform && this.organize.read(cx).pending_proposal().is_some() {
                    cx.stop_propagation();
                    this.apply_proposal(cx);
                } else if keys.key == "y" && keys.modifiers.control && !keys.modifiers.platform {
                    cx.stop_propagation();
                    this.undo(organize::history::Direction::Redo, cx);
                }
            }))
            .children(side_nav)
            .child(main)
            .children(side)
            .when(narrow, |d| {
                d.children(overlay_nav.map(|nav| {
                    div()
                        .absolute()
                        .inset_0()
                        .child(div().absolute().inset_0().on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.overlay = false;
                                cx.notify();
                            }),
                        ))
                        .child(nav)
                }))
            })
            .children(popup)
    }
}

actions!(tasks_pane, [NewTask, CursorDown, CursorUp, ToggleDone, OpenAtCursor]);

/// A row's identity for the task cursor: its task key and occurrence day.
fn row_key(item: &Item) -> Option<(String, String)> {
    match item {
        Item::Row { task, occurrence, .. } => Some((task.key(), occurrence.as_ref().map_or(String::new(), |o| o.day.clone()))),
        _ => None,
    }
}

impl TasksPane {
    /// The cursor's row in `items`.
    fn cursor_index(&self) -> Option<usize> {
        let cursor = self.cursor.as_ref()?;
        self.items.iter().position(|item| row_key(item).as_ref() == Some(cursor))
    }

    /// `j` (`down`) and `k`: the next or previous task row, the first or
    /// last when none has the cursor.
    fn move_cursor(&mut self, down: bool, cx: &mut Context<Self>) {
        let rows: Vec<usize> = self.items.iter().enumerate().filter(|(_, item)| row_key(item).is_some()).map(|(i, _)| i).collect();
        if rows.is_empty() {
            return;
        }
        let old = self.cursor_index();
        let next = match old.and_then(|at| rows.iter().position(|&r| r == at)) {
            Some(at) if down => rows[(at + 1).min(rows.len() - 1)],
            Some(at) => rows[at.saturating_sub(1)],
            None if down => rows[0],
            None => rows[rows.len() - 1],
        };
        self.cursor = row_key(&self.items[next]);
        // Only the two rows involved draw again.
        for ix in old.into_iter().chain([next]) {
            self.list.splice(ix..ix + 1, 1);
        }
        self.list.scroll_to_reveal_item(next);
        cx.notify();
    }

    /// `x`: the cursor's task done or open again.
    fn toggle_at_cursor(&mut self, cx: &mut Context<Self>) {
        let Some(Item::Row { task, occurrence, .. }) = self.cursor_index().and_then(|ix| self.items.get(ix).cloned()) else { return };
        match &occurrence {
            Some(o) => self.toggle_occurrence(o, cx),
            None => self.toggle(&task, None, cx),
        }
    }

    /// Enter: the cursor's task opens.
    fn open_at_cursor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Item::Row { task, .. }) = self.cursor_index().and_then(|ix| self.items.get(ix).cloned()) else { return };
        self.open_task(&task.reference(), window, cx);
    }

    /// The cursor's task title, for verification runs.
    pub fn cursor_for_test(&self) -> Option<(String, bool)> {
        match self.cursor_index().and_then(|ix| self.items.get(ix)) {
            Some(Item::Row { task, occurrence, .. }) => {
                Some((display_title(&task.title).to_string(), occurrence.as_ref().map_or(task.completed, |o| o.done)))
            }
            _ => None,
        }
    }
}

/// A row popup's key for `ui::press`: its kind and its task, so another
/// row's trigger still opens its own.
fn popup_key(kind: &str, task: &TaskEntry) -> String {
    format!("{kind}:{}:{}", task.path, task.offset)
}
