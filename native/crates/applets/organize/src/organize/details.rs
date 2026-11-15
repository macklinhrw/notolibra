//! A task's details in the right panel (docs/tasks.md → Every screen in one
//! design, November 5, 2026), replacing the task dialog (`TaskEditor.tsx`)
//! on every screen: lists, the calendar, Today and its rail.
//!
//! Top to bottom: what it is (Routine, Task, Sub-task) with ⋯ (Start focus,
//! Show in note, Delete) and ×; done and the title; **When** (the date
//! picker: day, time, length, repeat); **Repeats**, with the routine's scope
//! for changes to When and Length (this day only, this and following, every
//! day); **Length**; **Label**s; **Project** (moving keeps its sub-tasks);
//! **Priority**; **Block** (which block a to-do is placed in, or Place it)
//! or, for a routine's day, **Fills from** and the tasks **Placed here** with
//! Place a task and Fill; **Sub-tasks**; **Notes** and the links in them;
//! and a footer: Show in note, Skip today and +15 m for a routine's day,
//! Delete (confirmed) for a to-do. Every edit applies at once, as one undo
//! step; leaving a text field saves it. The panel follows its task through
//! edits by id or text, and closes when it goes.

use super::clock;
use super::date_picker::{DateEvent, DatePicker};
use super::pane::{Notice, Undo};
use super::pieces::{self, label_color, label_dot};
use super::quick_add::{QuickAdd, QuickAddDefaults, QuickAddEvent};
use super::service::Organize;
use super::ui::{self, Schedule};
use crate::host::LinkOptions;
use ::ui::menu::{DropdownMenu as _, PopupMenuItem};
use ::ui::{InputEvent, InputState, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use organize::blocks;
use organize::document::{Placement, TaskEntry, TaskRef};
use organize::format::{add_days, day_label, duration_label, short_weekday, time_label};
use organize::layout::{minutes_of, time_of};
use organize::occurrences::{Occurrence, current_occurrence, occurrences_in};
use organize::screens::{NewWork, suggest_blocks};
use organize::task::{BlockSlot, TaskPatch, clean_label, display_title, with_label};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub enum DetailsEvent {
    Close,
    Error(String),
    Notice(Notice),
    Reveal { path: String, offset: usize, options: LinkOptions },
    Link { from: String, target: String, options: LinkOptions },
    Tag(String),
}

impl EventEmitter<DetailsEvent> for TaskDetails {}

/// How far a change to a routine's When or Length reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Day,
    Following,
    All,
}

impl Scope {
    const ALL: [Scope; 3] = [Scope::Day, Scope::Following, Scope::All];

    fn label(self) -> &'static str {
        match self {
            Scope::Day => "this day only",
            Scope::Following => "this and following",
            Scope::All => "every day",
        }
    }
}

const LENGTHS: [u32; 9] = [10, 15, 25, 30, 45, 60, 90, 120, 180];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Menu {
    Priority,
    Length,
    Place,
    PlaceTask,
    More,
    Scope,
}

pub struct TaskDetails {
    organize: Entity<Organize>,
    reference: TaskRef,
    /// The occurrence shown, for a routine: its day (the ledger's key).
    day: Option<String>,
    title: Entity<TextareaState>,
    description: Entity<TextareaState>,
    label: Entity<InputState>,
    shown: String,
    adding: Option<Entity<QuickAdd>>,
    confirming: bool,
    scope: Scope,
    picker: Option<(Entity<DatePicker>, Point<Pixels>)>,
    menu: Option<(Menu, Point<Pixels>)>,
    pub focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl TaskDetails {
    pub fn new(
        organize: Entity<Organize>,
        reference: TaskRef,
        day: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TaskDetails {
        let task = organize.read(cx).index.find(&reference);
        let title = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(1, 6).default_value(task.as_ref().map(|t| display_title(&t.title)).unwrap_or_default())
        });
        let description = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 16)
                .placeholder("Notes")
                .default_value(task.as_ref().map(|t| t.description.clone()).unwrap_or_default())
        });
        let label = cx.new(|cx| InputState::new(window, cx).placeholder("Add label"));
        let subscriptions = vec![
            cx.observe_in(&organize, window, |this: &mut Self, _, window, cx| this.follow(window, cx)),
            cx.subscribe_in(&title, window, |this: &mut Self, _, event: &InputEvent, window, cx| match event {
                InputEvent::Blur => this.commit_title(cx),
                InputEvent::PressEnter { .. } => {
                    this.commit_title(cx);
                    window.focus(&this.focus_handle, cx);
                }
                _ => {}
            }),
            cx.subscribe_in(&description, window, |this: &mut Self, _, event: &InputEvent, _, cx| {
                if let InputEvent::Blur = event {
                    this.commit_description(cx);
                }
            }),
            cx.subscribe_in(&label, window, |this: &mut Self, state, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    let value = clean_label(&state.read(cx).value());
                    this.add_label(&value, cx);
                    state.update(cx, |s, cx| s.set_value("", window, cx));
                }
            }),
        ];
        TaskDetails {
            organize,
            shown: task.as_ref().map(|t| t.key()).unwrap_or_default(),
            reference,
            day,
            title,
            description,
            label,
            adding: None,
            confirming: false,
            scope: Scope::Day,
            picker: None,
            menu: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// The task shown.
    pub fn task(&self, cx: &App) -> Option<Arc<TaskEntry>> {
        self.organize.read(cx).index.find(&self.reference)
    }

    /// The task and occurrence day shown (screens mark them selected).
    pub fn showing(&self, cx: &App) -> Option<(String, Option<String>)> {
        self.task(cx).map(|t| (t.key(), self.day.clone()))
    }

    /// Shows another task (a click on another row), keeping the panel.
    pub fn show(&mut self, reference: TaskRef, day: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_title(cx);
        self.commit_description(cx);
        self.reference = reference;
        self.day = day;
        self.confirming = false;
        self.adding = None;
        self.picker = None;
        self.menu = None;
        self.scope = Scope::Day;
        self.follow(window, cx);
    }

    /// The routine's occurrence shown: the day given, else its next open one.
    fn occurrence(&self, task: &Arc<TaskEntry>, cx: &mut Context<Self>) -> Option<Occurrence> {
        if task.rule.is_none() {
            return None;
        }
        let ledger = self.organize.update(cx, |o, _| o.ledger());
        let today = clock::today();
        match &self.day {
            Some(day) => occurrences_in(std::slice::from_ref(task), ledger.as_ref(), &add_days(day, -14), &add_days(day, 14))
                .into_iter()
                .find(|o| o.day == *day),
            None => Some(current_occurrence(task, ledger.as_ref(), &today)).filter(|o| o.recurring),
        }
    }

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.task(cx) else {
            if self.organize.read(cx).index.ready {
                cx.emit(DetailsEvent::Close);
            }
            return;
        };
        self.reference = task.reference();
        let key = task.key();
        let changed = key != self.shown;
        self.shown = key;
        if (changed || !self.title.read(cx).focus_handle(cx).is_focused(window))
            && self.title.read(cx).value().as_ref() != display_title(&task.title).as_str()
        {
            let title = display_title(&task.title);
            self.title.update(cx, |s, cx| s.set_value(title, window, cx));
        }
        if (changed || !self.description.read(cx).focus_handle(cx).is_focused(window))
            && self.description.read(cx).value().as_ref() != task.description.as_str()
        {
            let description = task.description.clone();
            self.description.update(cx, |s, cx| s.set_value(description, window, cx));
        }
        cx.notify();
    }

    fn run<R>(&mut self, work: impl FnOnce(&mut organize::actions::Actions) -> Result<R, String>, cx: &mut Context<Self>) -> Option<R> {
        match self.organize.update(cx, |o, cx| o.act(true, cx, work)) {
            Ok(result) => Some(result),
            Err(error) => {
                cx.emit(DetailsEvent::Error(error));
                None
            }
        }
    }

    fn commit_title(&mut self, cx: &mut Context<Self>) {
        let Some(task) = self.task(cx) else { return };
        // The field shows the title without its trailing label tags (the
        // Label row shows them); an edit keeps them on the line.
        let edited = self.title.read(cx).value().split_whitespace().collect::<Vec<_>>().join(" ");
        let tags = task.title.strip_prefix(display_title(&task.title).as_str()).unwrap_or("").trim().to_owned();
        // Typing tags of your own takes them as written.
        let next = if tags.is_empty() || edited.split_whitespace().any(|w| w.starts_with('#')) {
            edited.clone()
        } else {
            format!("{edited} {tags}")
        };
        if !edited.is_empty() && next != task.title {
            let reference = task.reference();
            self.run(|a| a.update(&reference, &TaskPatch { title: Some(next), ..TaskPatch::default() }, None), cx);
        }
    }

    fn commit_description(&mut self, cx: &mut Context<Self>) {
        let Some(task) = self.task(cx) else { return };
        let next = self.description.read(cx).value().to_string();
        if next.trim() != task.description.trim() {
            let reference = task.reference();
            self.run(|a| a.update(&reference, &TaskPatch::default(), Some(&next)), cx);
        }
    }

    fn add_label(&mut self, value: &str, cx: &mut Context<Self>) {
        let Some(task) = self.task(cx) else { return };
        if value.is_empty() {
            return;
        }
        let reference = task.reference();
        let title = with_label(&task.title, value, true);
        self.run(|a| a.update(&reference, &TaskPatch { title: Some(title), ..TaskPatch::default() }, None), cx);
    }

    /// Closing keeps what was typed, as leaving a field does.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.commit_title(cx);
        self.commit_description(cx);
        cx.emit(DetailsEvent::Close);
    }

    /// A new day, time, length or repeat: a to-do changes; a routine's
    /// repeat changes the series, its time and length as far as the scope.
    fn apply_schedule(&mut self, value: Schedule, cx: &mut Context<Self>) {
        let Some(task) = self.task(cx) else { return };
        let reference = task.reference();
        let occurrence = self.occurrence(&task, cx);
        match occurrence {
            Some(o) if value.recurrence == task.recurrence => {
                let patch = TaskPatch { time: Some(value.time.clone()), duration: Some(value.duration), ..TaskPatch::default() };
                match self.scope {
                    Scope::Day => {
                        let moved = (
                            value.date.clone().filter(|d| *d != o.day),
                            value.time.clone().or_else(|| o.time.clone()),
                            value.duration.or(o.duration),
                        );
                        self.run(|a| a.reschedule(&reference, &o.day, Some(moved)), cx);
                    }
                    Scope::Following => {
                        let placed = task
                            .id
                            .as_deref()
                            .map(|id| blocks::placed_from(&self.organize.read(cx).index.tasks, id, &o.day))
                            .unwrap_or_default();
                        self.run(|a| a.split(&reference, &o.day, &patch, &placed), cx);
                    }
                    Scope::All => {
                        self.run(|a| a.update(&reference, &patch, None), cx);
                    }
                }
            }
            _ => {
                let patch = TaskPatch::schedule(value.date, value.time, value.duration, value.recurrence);
                self.run(|a| a.update(&reference, &patch, None), cx);
            }
        }
    }

    fn schedule_of(&self, task: &Arc<TaskEntry>, occurrence: Option<&Occurrence>) -> Schedule {
        match occurrence {
            Some(o) => {
                Schedule { date: Some(o.date.clone()), time: o.time.clone(), duration: o.duration, recurrence: task.recurrence.clone() }
            }
            None => {
                Schedule { date: task.date.clone(), time: task.time.clone(), duration: task.duration, recurrence: task.recurrence.clone() }
            }
        }
    }

    fn open_date(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.task(cx) else { return };
        let occurrence = self.occurrence(&task, cx);
        let value = self.schedule_of(&task, occurrence.as_ref());
        let picker = cx.new(|cx| DatePicker::new(value, clock::today(), window, cx));
        let subscription = cx.subscribe_in(&picker, window, |this: &mut Self, _, event: &DateEvent, _, cx| match event {
            DateEvent::Changed { value, close } => {
                this.apply_schedule(value.clone(), cx);
                if *close {
                    this.picker = None;
                }
                cx.notify();
            }
            DateEvent::Close => {
                this.picker = None;
                cx.notify();
            }
        });
        self._subscriptions.push(subscription);
        picker.update(cx, |p, cx| p.focus(window, cx));
        self.menu = None;
        self.picker = Some((picker, at));
        cx.notify();
    }

    fn set_length(&mut self, length: Option<u32>, cx: &mut Context<Self>) {
        let Some(task) = self.task(cx) else { return };
        let occurrence = self.occurrence(&task, cx);
        let mut value = self.schedule_of(&task, occurrence.as_ref());
        value.duration = length;
        self.menu = None;
        self.apply_schedule(value, cx);
    }

    fn open_subtask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.task(cx) else { return };
        let defaults = QuickAddDefaults {
            project: task.path.clone(),
            section: task.section.clone(),
            parent: Some(task.reference()),
            ..QuickAddDefaults::default()
        };
        let organize = self.organize.clone();
        let adding = cx.new(|cx| QuickAdd::new(organize, defaults, true, false, "Sub-task name", window, cx));
        let subscription = cx.subscribe_in(&adding, window, |this: &mut Self, _, event: &QuickAddEvent, _, cx| match event {
            QuickAddEvent::Close => {
                this.adding = None;
                cx.notify();
            }
            QuickAddEvent::Error(error) => cx.emit(DetailsEvent::Error(error.clone())),
            QuickAddEvent::Added => {}
        });
        self._subscriptions.push(subscription);
        adding.update(cx, |q, cx| q.focus(window, cx));
        self.adding = Some(adding);
        cx.notify();
    }

    fn place(&mut self, slot: Option<BlockSlot>, cx: &mut Context<Self>) {
        let Some(task) = self.task(cx) else { return };
        self.menu = None;
        let reference = task.reference();
        let recurring = task.recurrence.is_some();
        self.run(|a| a.place(&reference, slot.as_ref(), recurring), cx);
    }

    fn place_here(&mut self, other: &Arc<TaskEntry>, slot: BlockSlot, cx: &mut Context<Self>) {
        self.menu = None;
        let reference = other.reference();
        let recurring = other.recurrence.is_some();
        self.run(|a| a.place(&reference, Some(&slot), recurring), cx);
    }

    fn skip_today(&mut self, cx: &mut Context<Self>) {
        let Some(task) = self.task(cx) else { return };
        let Some(o) = self.occurrence(&task, cx) else { return };
        let reference = task.reference();
        if self.run(|a| a.skip(&reference, &o.day, true), cx).is_some() {
            cx.emit(DetailsEvent::Notice(Notice {
                text: format!("Skipped {} · {}", display_title(&task.title), day_label(&o.day, &clock::today())),
                undo: Some(Undo::Skip { task: reference, day: o.day.clone() }),
            }));
        }
    }

    fn extend(&mut self, cx: &mut Context<Self>) {
        let Some(task) = self.task(cx) else { return };
        let Some(o) = self.occurrence(&task, cx) else { return };
        let reference = task.reference();
        let moved = ((o.date != o.day).then(|| o.date.clone()), o.time.clone(), Some(o.duration.unwrap_or(blocks::FALLBACK_LENGTH) + 15));
        self.run(|a| a.reschedule(&reference, &o.day, Some(moved)), cx);
    }

    fn fill(&mut self, cx: &mut Context<Self>) {
        let Some(task) = self.task(cx) else { return };
        let Some(o) = self.occurrence(&task, cx) else { return };
        match fill_block(&self.organize, &o, cx) {
            Ok(text) => cx.emit(DetailsEvent::Notice(Notice::text(text))),
            Err(error) => cx.emit(DetailsEvent::Error(error)),
        }
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        if !self.confirming {
            self.confirming = true;
            cx.notify();
            return;
        }
        if let Some(task) = self.task(cx) {
            let reference = task.reference();
            self.run(|a| a.remove(&reference), cx);
        }
        cx.emit(DetailsEvent::Close);
    }

    fn toggle_menu(&mut self, menu: Menu, event: &ClickEvent, cx: &mut Context<Self>) {
        self.picker = None;
        self.menu = if self.menu.is_some_and(|(m, _)| m == menu) { None } else { Some((menu, event.position())) };
        cx.notify();
    }

    // Verification runs.

    /// What the title field shows (checks).
    pub fn title_field_for_test(&self, cx: &App) -> String {
        self.title.read(cx).value().to_string()
    }

    pub fn set_title_for_test(&mut self, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.title.update(cx, |s, cx| s.set_value(title.to_owned(), window, cx));
        self.commit_title(cx);
    }

    pub fn set_description_for_test(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.description.update(cx, |s, cx| s.set_value(text.to_owned(), window, cx));
        self.commit_description(cx);
    }

    pub fn set_priority_for_test(&mut self, priority: u8, cx: &mut Context<Self>) {
        let Some(task) = self.task(cx) else { return };
        let reference = task.reference();
        self.run(|a| a.update(&reference, &TaskPatch { priority: Some(priority), ..TaskPatch::default() }, None), cx);
    }

    pub fn add_label_for_test(&mut self, label: &str, cx: &mut Context<Self>) {
        self.add_label(label, cx);
    }

    pub fn add_subtask_for_test(&mut self, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_subtask(window, cx);
        if let Some(adding) = &self.adding {
            adding.update(cx, |q, cx| {
                q.set_text_for_test(title, window, cx);
                q.submit_for_test(window, cx);
            });
        }
    }

    pub fn move_for_test(&mut self, project: &str, cx: &mut Context<Self>) {
        let Some(task) = self.task(cx) else { return };
        let reference = task.reference();
        let project = project.to_owned();
        self.run(|a| a.move_to(&reference, &project, &Placement::default()), cx);
    }

    /// Sets When's time and length under `scope` (checks).
    pub fn retime_for_test(&mut self, time: &str, length: u32, scope: Scope, cx: &mut Context<Self>) {
        let Some(task) = self.task(cx) else { return };
        let occurrence = self.occurrence(&task, cx);
        let mut value = self.schedule_of(&task, occurrence.as_ref());
        value.time = Some(time.to_owned());
        value.duration = Some(length);
        self.scope = scope;
        self.apply_schedule(value, cx);
    }

    pub fn place_for_test(&mut self, slot: Option<BlockSlot>, cx: &mut Context<Self>) {
        self.place(slot, cx);
    }

    pub fn skip_for_test(&mut self, cx: &mut Context<Self>) {
        self.skip_today(cx);
    }

    pub fn extend_for_test(&mut self, cx: &mut Context<Self>) {
        self.extend(cx);
    }

    pub fn delete_for_test(&mut self, cx: &mut Context<Self>) {
        self.delete(cx);
        self.delete(cx);
    }

    /// The panel's rows as text (checks): "Field: value" lines.
    pub fn rows_for_test(&mut self, cx: &mut Context<Self>) -> Vec<String> {
        let Some(task) = self.task(cx) else { return vec!["(closed)".into()] };
        let index = self.organize.read(cx).index.clone();
        let occurrence = self.occurrence(&task, cx);
        let today = clock::today();
        let mut out = vec![
            format!("kind: {}", kind_of(&task)),
            format!("title: {}", display_title(&task.title)),
            format!("when: {}", when_text(&self.schedule_of(&task, occurrence.as_ref()), &today)),
        ];
        if let Some(rule) = &task.recurrence {
            out.push(format!("repeats: {rule} · {}", self.scope.label()));
        }
        out.push(format!("labels: {}", task.labels.join(", ")));
        out.push(format!("project: {}", index.project(&task.path).map(|p| p.label()).unwrap_or_default()));
        out.push(format!("priority: {}", task.priority));
        match occurrence.as_ref().and_then(blocks::slot_of) {
            Some(slot) => {
                let placed = blocks::placed_in(&index.tasks, &slot);
                out.push(format!("placed here: {}", placed.iter().map(|t| display_title(&t.title)).collect::<Vec<_>>().join(", ")));
                if let Some(source) = blocks::fill_source(&task, &index) {
                    out.push(format!("fills from: {}", source.name));
                }
            }
            None if task.rule.is_none() => {
                out.push(format!("block: {}", pieces::block_name(&task, &index, &today).unwrap_or_else(|| "not placed".into())))
            }
            None => {}
        }
        out.push(format!("sub-tasks: {}", index.children_of(&task).iter().map(|t| display_title(&t.title)).collect::<Vec<_>>().join(", ")));
        out.push(format!("notes: {}", task.description.trim()));
        out.push(format!("links: {}", links_of(&task).join(", ")));
        out
    }
}

/// **Fill from <project>**: open tasks from the routine's project or label,
/// by priority then date, until their estimates fill the block; one undo
/// step. The notice to show, or why nothing was placed.
pub fn fill_block(organize: &Entity<Organize>, occurrence: &Occurrence, cx: &mut App) -> Result<String, String> {
    let (index, ledger) = organize.update(cx, |o, _| (o.index.clone(), o.ledger()));
    let today = clock::today();
    let (Some(slot), Some(source)) = (blocks::slot_of(occurrence), blocks::fill_source(&occurrence.task, &index)) else {
        return Err("This block has no project or label to fill from.".into());
    };
    let placed = blocks::placed_in(&index.tasks, &slot);
    let length = occurrence.duration.unwrap_or(blocks::FALLBACK_LENGTH);
    let room = length.saturating_sub(blocks::planned(&placed).0);
    let candidates = blocks::fill_candidates(&index, ledger.as_ref(), &source, &occurrence.day, &today);
    let chosen = blocks::fill(&candidates, room.max(5));
    let title = display_title(&occurrence.task.title);
    if chosen.is_empty() {
        return Ok(format!("{} has no open tasks to fill {title} with.", source.name));
    }
    let label = format!("filling “{title}” from {}", source.name);
    let refs: Vec<TaskRef> = chosen.iter().map(|t| t.reference()).collect();
    organize.update(cx, |o, cx| {
        o.act(true, cx, |a| {
            a.group(&label, |inner| {
                for task in &refs {
                    inner.place(task, Some(&slot), false)?;
                }
                Ok(())
            })
        })
    })?;
    Ok(format!("Placed {} task{} in {title}", refs.len(), if refs.len() == 1 { "" } else { "s" }))
}

fn kind_of(task: &TaskEntry) -> &'static str {
    if task.rule.is_some() {
        "Routine"
    } else if task.parent.is_some() {
        "Sub-task"
    } else {
        "Task"
    }
}

/// "Today · 6:15 – 7:15 PM", "Fri, Nov 6", "No date".
fn when_text(value: &Schedule, today: &str) -> String {
    let Some(date) = &value.date else { return "No date".into() };
    let day = day_label(date, today);
    match &value.time {
        Some(time) => {
            let start = minutes_of(time);
            match value.duration {
                Some(length) if length > 0 => {
                    let end = (start + i64::from(length)).min(24 * 60 - 1);
                    let first = time_label(time);
                    // "6:15 – 7:15 PM": the first time drops a half of the day both share.
                    let first =
                        if (start < 720) == (end < 720) { first.trim_end_matches(" AM").trim_end_matches(" PM").to_owned() } else { first };
                    format!("{day} · {first} – {}", time_label(&time_of(end)))
                }
                _ => format!("{day} · {}", time_label(time)),
            }
        }
        None => day,
    }
}

/// The wiki links in a task's title and notes.
fn links_of(task: &TaskEntry) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for text in [task.title.as_str(), task.description.as_str()] {
        let mut rest = text;
        while let Some(start) = rest.find("[[") {
            let after = &rest[start + 2..];
            let Some(end) = after.find("]]") else { break };
            let target = after[..end].split('|').next().unwrap_or("").trim();
            if !target.is_empty() && !out.iter().any(|t| t == target) {
                out.push(target.to_owned());
            }
            rest = &after[end + 2..];
        }
    }
    out
}

impl Render for TaskDetails {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = *::ui::colors(cx);
        let today = clock::today();
        let Some(task) = self.task(cx) else { return div().into_any_element() };
        let (index, ledger) = self.organize.update(cx, |o, _| (o.index.clone(), o.ledger()));
        let occurrence = self.occurrence(&task, cx);
        let schedule = self.schedule_of(&task, occurrence.as_ref());
        let project = index.project(&task.path).cloned();
        let parent = index.parent_of(&task);
        let subtasks: Vec<Arc<TaskEntry>> = index.children_of(&task).to_vec();
        let color = pieces::task_color(&task, &pal);
        let weak = cx.entity().downgrade();
        let muted = pal.muted_foreground;

        // What it is, ⋯ and ×.
        let kind = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(7.))
            .py(px(1.))
            .rounded(px(5.))
            .border_1()
            .border_color(pal.input)
            .text_size(px(11.5))
            .text_color(muted)
            .child(label_dot(color.unwrap_or(muted)))
            .child(kind_of(&task));
        let more_open = self.menu.is_some_and(|(m, _)| m == Menu::More);
        let head = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(kind)
            .when_some(parent.clone(), |d, parent| {
                let reference = parent.reference();
                d.child(
                    ::ui::Button::new("details-parent")
                        .label(format!("in {}", display_title(&parent.title)))
                        .quiet()
                        .xsmall()
                        .on_click(cx.listener(move |this, _, window, cx| this.show(reference.clone(), None, window, cx))),
                )
            })
            .child(div().flex_1())
            .child(::ui::Button::new("details-more").icon("ellipsis").quiet().small().open(more_open).tooltip("More actions").on_click(
                cx.listener(|this, event: &ClickEvent, _, cx| {
                    if ::ui::press::reopens_click("details-more", event) {
                        return;
                    }
                    this.toggle_menu(Menu::More, event, cx);
                }),
            ))
            .child(
                ::ui::Button::new("details-close")
                    .icon("x")
                    .quiet()
                    .small()
                    .tooltip("Close (Esc)")
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
            );

        // Done and the title.
        let (toggle_task, toggle_day) = (task.reference(), occurrence.as_ref().map(|o| o.day.clone()));
        let done = occurrence.as_ref().map_or(task.completed, |o| o.done);
        let title = div()
            .flex()
            .items_start()
            .gap(px(8.))
            .mt(px(12.))
            .child(
                ui::checkbox("details-check", done, task.priority, 18., pal)
                    .mt(px(4.))
                    .tooltip(if done { "Reopen" } else { "Complete" })
                    .on_change(cx.listener(move |this, _: &bool, _, cx| {
                        let (reference, day) = (toggle_task.clone(), toggle_day.clone());
                        this.run(|a| a.toggle(&reference, day.as_deref()).map(|_| ()), cx);
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .ml(px(-6.))
                    .child(::ui::TextArea::new(&self.title).bare().w_full().input_text_size(px(17.)).font_weight(FontWeight::SEMIBOLD)),
            );

        // The fields.
        let field = |name: &'static str, value: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .min_h(px(30.))
                .child(div().w(px(78.)).flex_none().text_size(px(12.5)).text_color(muted).child(name))
                .child(div().flex_1().min_w_0().flex().items_center().gap(px(6.)).text_size(px(13.)).child(value))
        };
        let picker_open = self.picker.is_some();
        let when = ::ui::Button::new("details-date")
            .label(when_text(&schedule, &today))
            .ghost()
            .small()
            .ml(px(-8.))
            .open(picker_open)
            .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                if ::ui::press::reopens_click("details-date", event) {
                    return;
                }
                if this.picker.is_some() {
                    this.picker = None;
                    cx.notify();
                    return;
                }
                this.open_date(event.position(), window, cx);
            }))
            .into_any_element();
        let mut fields = div().mt(px(10.)).flex().flex_col().child(field("When", when));
        if let Some(rule) = &task.recurrence {
            let scope_open = self.menu.is_some_and(|(m, _)| m == Menu::Scope);
            let mut rule_text = rule.clone();
            if let Some(first) = rule_text.get(..1) {
                rule_text = first.to_uppercase() + &rule_text[1..];
            }
            fields = fields.child(field(
                "Repeats",
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .min_w_0()
                    .child(div().min_w_0().truncate().child(rule_text))
                    .when(occurrence.is_some(), |d| {
                        d.child(
                            ::ui::Button::new("details-scope")
                                .label(self.scope.label())
                                .icon("chevron-down")
                                .quiet()
                                .xsmall()
                                .open(scope_open)
                                .tooltip("How far a change to When or Length reaches")
                                .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                                    if ::ui::press::reopens_click("details-scope", event) {
                                        return;
                                    }
                                    this.toggle_menu(Menu::Scope, event, cx);
                                })),
                        )
                    })
                    .into_any_element(),
            ));
        }
        let length_open = self.menu.is_some_and(|(m, _)| m == Menu::Length);
        fields = fields.child(field(
            "Length",
            ::ui::Button::new("details-length")
                .label(schedule.duration.map_or("None".to_owned(), duration_label))
                .ghost()
                .small()
                .ml(px(-8.))
                .open(length_open)
                .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                    if ::ui::press::reopens_click("details-length", event) {
                        return;
                    }
                    this.toggle_menu(Menu::Length, event, cx);
                }))
                .into_any_element(),
        ));
        // Labels: chips, and a field with the labels in use.
        let mut in_use: Vec<String> = index.tasks.iter().flat_map(|t| t.labels.clone()).collect();
        in_use.sort_by(|a, b| note_model::locale_compare(a, b));
        in_use.dedup();
        in_use.retain(|l| !task.labels.contains(l));
        let chips: Vec<AnyElement> = task
            .labels
            .iter()
            .map(|label| {
                let (name, reference, title) = (label.clone(), task.reference(), task.title.clone());
                let tag = label.clone();
                div()
                    .id(SharedString::from(format!("details-label-{label}")))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .pl(px(6.))
                    .pr(px(2.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(pal.input)
                    .text_size(px(12.))
                    .child(label_dot(label_color(label, &pal)))
                    .child(
                        div()
                            .cursor_pointer()
                            .child(label.clone())
                            .on_mouse_down(MouseButton::Left, cx.listener(move |_, _, _, cx| cx.emit(DetailsEvent::Tag(tag.clone())))),
                    )
                    .child(
                        ::ui::Button::new(SharedString::from(format!("details-label-remove-{label}")))
                            .icon("x")
                            .quiet()
                            .xsmall()
                            .tooltip("Remove label")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let next = with_label(&title, &name, false);
                                let reference = reference.clone();
                                this.run(|a| a.update(&reference, &TaskPatch { title: Some(next), ..TaskPatch::default() }, None), cx);
                            })),
                    )
                    .into_any_element()
            })
            .collect();
        let label_field = ::ui::TextField::new(&self.label).xsmall().w(px(110.)).when(!in_use.is_empty(), |d| {
            let weak = weak.clone();
            d.trailing(
                ::ui::Button::new("details-label-suggestions")
                    .icon("chevron-down")
                    .quiet()
                    .xsmall()
                    .tooltip("Labels in use")
                    .dropdown_menu(move |mut menu, _, _| {
                        for label in in_use.clone() {
                            let weak = weak.clone();
                            menu = menu.item(PopupMenuItem::new(label.clone()).on_click(move |_, _, cx| {
                                let _ = weak.update(cx, |this, cx| this.add_label(&label, cx));
                            }));
                        }
                        menu
                    }),
            )
        });
        fields = fields.child(
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .min_h(px(30.))
                .py(px(3.))
                .child(div().w(px(78.)).flex_none().pt(px(3.)).text_size(px(12.5)).text_color(muted).child(if task.labels.len() > 1 {
                    "Labels"
                } else {
                    "Label"
                }))
                .child(div().flex_1().min_w_0().flex().flex_wrap().items_center().gap(px(4.)).children(chips).child(label_field)),
        );
        // Project: moving keeps its sub-tasks (the whole sub-tree moves).
        let projects: Vec<(String, String)> =
            index.projects.iter().map(|p| (p.path.clone(), if p.inbox { "Inbox".into() } else { p.name.clone() })).collect();
        let current = project.as_ref().and_then(|p| projects.iter().position(|(path, _)| *path == p.path));
        let move_task = task.reference();
        let move_weak = weak.clone();
        let project_select = ::ui::Select::new("details-project")
            .options(projects.iter().map(|(_, name)| name.clone()))
            .selected(current)
            .small()
            .w_full()
            .disabled(parent.is_some())
            .on_change(move |index: &usize, _, cx| {
                let Some((path, _)) = projects.get(*index).cloned() else { return };
                let reference = move_task.clone();
                let _ = move_weak.update(cx, |this, cx| {
                    if reference.path != path {
                        this.run(|a| a.move_to(&reference, &path, &Placement::default()), cx);
                    }
                });
            });
        fields = fields.child(field("Project", project_select.into_any_element()));
        let priority_open = self.menu.is_some_and(|(m, _)| m == Menu::Priority);
        fields = fields.child(field(
            "Priority",
            ::ui::Button::new("details-priority")
                .label(ui::priority_name(task.priority))
                .ghost()
                .small()
                .ml(px(-8.))
                .open(priority_open)
                .child(ui::flag(task.priority, 14., pal))
                .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                    if ::ui::press::reopens_click("details-priority", event) {
                        return;
                    }
                    this.toggle_menu(Menu::Priority, event, cx);
                }))
                .into_any_element(),
        ));
        // Where its work goes.
        let slot = occurrence.as_ref().and_then(blocks::slot_of);
        let source = task.rule.as_ref().and_then(|_| blocks::fill_source(&task, &index));
        if task.rule.is_none() && !task.completed {
            let place_open = self.menu.is_some_and(|(m, _)| m == Menu::Place);
            let current = pieces::block_name(&task, &index, &today);
            let value = div()
                .flex()
                .items_center()
                .gap(px(4.))
                .min_w_0()
                .child(match &current {
                    Some(name) => pieces::block_chip(name.clone(), &pal).into_any_element(),
                    None => pieces::not_placed(&pal).into_any_element(),
                })
                .child(
                    ::ui::Button::new("details-place")
                        .label(if current.is_some() { "Move" } else { "Place" })
                        .icon("chevron-down")
                        .quiet()
                        .xsmall()
                        .open(place_open)
                        .tooltip("Put it in a block")
                        .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                            if ::ui::press::reopens_click("details-place", event) {
                                return;
                            }
                            this.toggle_menu(Menu::Place, event, cx);
                        })),
                )
                .when(current.is_some(), |d| {
                    d.child(
                        ::ui::Button::new("details-unplace")
                            .icon("x")
                            .quiet()
                            .xsmall()
                            .tooltip("Take out of its block")
                            .on_click(cx.listener(|this, _, _, cx| this.place(None, cx))),
                    )
                });
            fields = fields.child(field("Block", value.into_any_element()));
        }
        if let Some(source) = &source {
            fields = fields.child(field("Fills from", div().child(source.name.clone()).into_any_element()));
        }

        let section = |title: String, right: String| {
            div()
                .mt(px(14.))
                .pt(px(12.))
                .border_t_1()
                .border_color(pal.border)
                .flex()
                .items_center()
                .mb(px(4.))
                .child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).child(title))
                .child(div().flex_1())
                .child(div().text_size(px(12.)).text_color(muted).child(right))
        };
        let mut body = div().flex().flex_col().child(head).child(title).child(fields);

        // A routine's day: the tasks placed in it, Place a task, Fill.
        if let (Some(slot), Some(o)) = (&slot, &occurrence) {
            let placed = blocks::placed_in(&index.tasks, slot);
            let (minutes, _) = blocks::planned(&placed);
            let length = o.duration.unwrap_or(blocks::FALLBACK_LENGTH);
            let mut list = div().flex().flex_col();
            for other in &placed {
                let (toggle, unplace, open) = (other.clone(), other.clone(), other.reference());
                list = list.child(
                    div()
                        .id(SharedString::from(format!("details-placed-{}", other.key())))
                        .group("details-placed")
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .min_h(px(30.))
                        .px(px(4.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(pal.hover))
                        .child(
                            ui::checkbox(
                                SharedString::from(format!("details-placed-check-{}", other.key())),
                                other.completed,
                                other.priority,
                                16.,
                                pal,
                            )
                            .on_change(cx.listener(move |this, _: &bool, _, cx| {
                                let reference = toggle.reference();
                                this.run(|a| a.toggle(&reference, None).map(|_| ()), cx);
                            })),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .when(other.completed, |d| d.line_through().text_color(muted))
                                .child(display_title(&other.title)),
                        )
                        .children(
                            other
                                .duration
                                .map(|d| div().flex_none().text_size(px(12.)).text_color(muted).child(pieces::minutes_label(d as i64))),
                        )
                        .child(
                            div().invisible().group_hover("details-placed", |s| s.visible()).child(
                                ::ui::Button::new(SharedString::from(format!("details-placed-out-{}", other.key())))
                                    .icon("x")
                                    .quiet()
                                    .xsmall()
                                    .tooltip("Take out of this block")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let reference = unplace.reference();
                                        this.run(|a| a.place(&reference, None, false), cx);
                                    })),
                            ),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| this.show(open.clone(), None, window, cx))),
                );
            }
            let place_task_open = self.menu.is_some_and(|(m, _)| m == Menu::PlaceTask);
            list = list.child(
                div()
                    .mt(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        ::ui::Button::new("details-place-task")
                            .label("Place a task")
                            .icon("plus")
                            .quiet()
                            .small()
                            .open(place_task_open)
                            .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                                if ::ui::press::reopens_click("details-place-task", event) {
                                    return;
                                }
                                this.toggle_menu(Menu::PlaceTask, event, cx);
                            })),
                    )
                    .child(div().flex_1())
                    .children(source.as_ref().map(|source| {
                        ::ui::Button::new("details-fill")
                            .label(format!("Fill from {}", source.name))
                            .outline()
                            .xsmall()
                            .tooltip("Place open tasks from it, by priority then date, until their estimates fill the block")
                            .on_click(cx.listener(|this, _, _, cx| this.fill(cx)))
                    })),
            );
            body = body
                .child(section(
                    "Placed here".into(),
                    format!(
                        "{} of {}",
                        if minutes == 0 { "0 m".to_owned() } else { pieces::minutes_label(minutes as i64) },
                        pieces::minutes_label(length as i64)
                    ),
                ))
                .child(list);
        }

        // Sub-tasks.
        let sub_done = subtasks.iter().filter(|s| s.completed).count();
        body = body
            .child(section("Sub-tasks".into(), if subtasks.is_empty() { String::new() } else { format!("{sub_done}/{}", subtasks.len()) }));
        for sub in &subtasks {
            let (toggle, open) = (sub.reference(), sub.reference());
            body = body.child(
                div()
                    .id(SharedString::from(format!("details-sub-{}", sub.key())))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_h(px(30.))
                    .px(px(4.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.hover))
                    .child(
                        ui::checkbox(SharedString::from(format!("details-sub-check-{}", sub.key())), sub.completed, sub.priority, 16., pal)
                            .on_change(cx.listener(move |this, _: &bool, _, cx| {
                                let reference = toggle.clone();
                                this.run(|a| a.toggle(&reference, None).map(|_| ()), cx);
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(sub.completed, |d| d.line_through().text_color(muted))
                            .child(ui::task_text(SharedString::from(format!("details-sub-title-{}", sub.key())), &sub.title, pal, None)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.show(open.clone(), None, window, cx))),
            );
        }
        body = body.child(match &self.adding {
            Some(adding) => adding.clone().into_any_element(),
            None => ::ui::Button::new("details-add-subtask")
                .label("Add sub-task")
                .icon("plus")
                .quiet()
                .small()
                .self_start()
                .on_click(cx.listener(|this, _, window, cx| this.open_subtask(window, cx)))
                .into_any_element(),
        });

        // Notes and their links.
        let links = links_of(&task);
        body = body
            .child(section("Notes".into(), String::new()))
            .child(div().ml(px(-4.)).child(::ui::TextArea::new(&self.description).bare().w_full().input_text_size(px(13.))));
        if !links.is_empty() {
            let from = task.path.clone();
            body = body.child(div().mt(px(6.)).flex().flex_wrap().gap(px(5.)).children(links.into_iter().map(|target| {
                let (from, to) = (from.clone(), target.clone());
                ::ui::Chip::new(SharedString::from(format!("details-link-{target}")), format!("[[{target}]]"))
                    .colors(pal.link_soft, pal.link)
                    .on_click(cx.listener(move |_, event: &ClickEvent, _, cx| {
                        cx.emit(DetailsEvent::Link {
                            from: from.clone(),
                            target: format!("[[{to}]]"),
                            options: LinkOptions::from_modifiers(event.modifiers()),
                        })
                    }))
            })));
        }

        // The footer.
        let reveal = task.clone();
        let routine_day = occurrence.is_some();
        let footer = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(14.))
            .py(px(10.))
            .border_t_1()
            .border_color(pal.border)
            .child(::ui::Button::new("details-reveal").label("Show in note").outline().small().on_click(cx.listener(
                move |_, event: &ClickEvent, _, cx| {
                    cx.emit(DetailsEvent::Reveal {
                        path: reveal.path.clone(),
                        offset: reveal.offset,
                        options: LinkOptions::from_modifiers(event.modifiers()),
                    });
                },
            )))
            .when(routine_day, |d| {
                d.child(
                    ::ui::Button::new("details-skip")
                        .label("Skip today")
                        .quiet()
                        .small()
                        .tooltip("Skip this day's occurrence (Undo in the notice)")
                        .on_click(cx.listener(|this, _, _, cx| this.skip_today(cx))),
                )
                .child(div().flex_1())
                .child(
                    ::ui::Button::new("details-extend")
                        .label("+15 m")
                        .quiet()
                        .small()
                        .tooltip("This day's block runs 15 minutes longer (⌘Z undoes it)")
                        .on_click(cx.listener(|this, _, _, cx| this.extend(cx))),
                )
            })
            .when(!routine_day, |d| {
                d.child(div().flex_1()).child(
                    ::ui::Button::new("details-delete")
                        .label(if self.confirming { "Delete with sub-tasks?" } else { "Delete" })
                        .icon("trash")
                        .when(self.confirming, |b| b.danger())
                        .when(!self.confirming, |b| b.danger_outline())
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.delete(cx))),
                )
            });

        // Popups.
        let close = {
            let weak = weak.clone();
            move |_: &mut Window, cx: &mut App| {
                let _ = weak.update(cx, |this, cx| {
                    this.menu = None;
                    cx.notify();
                });
            }
        };
        let popup: Option<AnyElement> = if let Some((picker, at)) = &self.picker {
            let weak = weak.clone();
            Some(
                ::ui::popover_at("details-date", *at, ::ui::Panel::popover().w(px(300.)).p(px(10.)).child(picker.clone()), move |_, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.picker = None;
                        cx.notify();
                    });
                })
                .into_any_element(),
            )
        } else if let Some((menu, at)) = self.menu {
            let panel = ::ui::Panel::popover().min_w(px(200.)).max_h(px(360.)).p(px(4.));
            Some(match menu {
                Menu::Priority => {
                    let rows = (1..=4u8).map(|p| {
                        let reference = task.reference();
                        ::ui::MenuRow::new(("details-priority-row", p as usize), ui::priority_name(p))
                            .prefix(ui::flag(p, 15., pal))
                            .checked(p == task.priority)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.menu = None;
                                let reference = reference.clone();
                                this.run(|a| a.update(&reference, &TaskPatch { priority: Some(p), ..TaskPatch::default() }, None), cx);
                            }))
                    });
                    ::ui::popover_at("details-priority", at, panel.children(rows), close).into_any_element()
                }
                Menu::Length => {
                    let current = schedule.duration;
                    let rows = LENGTHS.iter().map(|&m| {
                        ::ui::MenuRow::new(("details-length-row", m as usize), duration_label(m))
                            .checked(current == Some(m))
                            .on_click(cx.listener(move |this, _, _, cx| this.set_length(Some(m), cx)))
                    });
                    let none = ::ui::MenuRow::new("details-length-none", "None")
                        .checked(current.is_none())
                        .on_click(cx.listener(|this, _, _, cx| this.set_length(None, cx)));
                    ::ui::popover_at("details-length", at, panel.children(rows).child(none), close).into_any_element()
                }
                Menu::Scope => {
                    let rows = Scope::ALL.iter().enumerate().map(|(i, &scope)| {
                        ::ui::MenuRow::new(("details-scope-row", i), scope.label()).checked(scope == self.scope).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.scope = scope;
                                this.menu = None;
                                cx.notify();
                            },
                        ))
                    });
                    ::ui::popover_at("details-scope", at, panel.children(rows), close).into_any_element()
                }
                Menu::Place => {
                    let now = clock::minutes_now();
                    let work = NewWork {
                        date: task.date.as_deref().filter(|d| *d >= today.as_str()),
                        length: task.duration,
                        labels: &task.labels,
                        project: Some(task.path.as_str()),
                    };
                    let mut found = suggest_blocks(&index, ledger.as_ref(), &work, &today, now, 6);
                    if found.is_empty() {
                        // Nothing matches its label or project: today's and tomorrow's coming blocks.
                        found = occurrences_in(&index.tasks, ledger.as_ref(), &today, &add_days(&today, 1))
                            .into_iter()
                            .filter(|o| {
                                blocks::is_block(o) && !o.skipped && !o.done && blocks::phase(o, &today, now) != blocks::Phase::Past
                            })
                            .filter_map(|o| {
                                Some(organize::screens::Suggestion {
                                    slot: blocks::slot_of(&o)?,
                                    free: 0,
                                    empty: false,
                                    fits: false,
                                    occurrence: o,
                                })
                            })
                            .take(8)
                            .collect();
                    }
                    let rows: Vec<AnyElement> = found
                        .into_iter()
                        .enumerate()
                        .map(|(i, s)| {
                            let (start, end) = blocks::span(&s.occurrence).unwrap_or((0, 0));
                            let name = display_title(&s.occurrence.task.title);
                            let when = format!(
                                "{} {}",
                                if s.occurrence.date == today { "Today".to_owned() } else { short_weekday(&s.occurrence.date).to_owned() },
                                pieces::range(start, end)
                            );
                            let slot = s.slot.clone();
                            ::ui::MenuRow::new(("details-place-row", i), format!("{name} · {when}"))
                                .prefix(label_dot(label_color(&blocks::label_of(&s.occurrence.task, &index), &pal)))
                                .checked(task.block.as_ref() == Some(&s.slot))
                                .on_click(cx.listener(move |this, _, _, cx| this.place(Some(slot.clone()), cx)))
                                .into_any_element()
                        })
                        .collect();
                    let empty = rows.is_empty().then(|| {
                        div().px(px(8.)).py(px(6.)).text_size(px(12.)).text_color(muted).child("No blocks to come today or tomorrow.")
                    });
                    ::ui::popover_at("details-place", at, panel.children(rows).children(empty), close).into_any_element()
                }
                Menu::PlaceTask => {
                    let candidates: Vec<Arc<TaskEntry>> = match (&source, &occurrence) {
                        (Some(source), Some(o)) => blocks::fill_candidates(&index, ledger.as_ref(), source, &o.day, &today),
                        _ => Vec::new(),
                    };
                    let candidates = if candidates.is_empty() {
                        occurrence.as_ref().map(|o| blocks::unplaced(&index, ledger.as_ref(), &o.day)).unwrap_or_default()
                    } else {
                        candidates
                    };
                    let rows: Vec<AnyElement> = candidates
                        .into_iter()
                        .take(12)
                        .enumerate()
                        .map(|(i, other)| {
                            let slot = slot.clone().unwrap_or_default();
                            let other2 = other.clone();
                            ::ui::MenuRow::new(("details-place-task-row", i), display_title(&other.title))
                                .prefix(label_dot(pieces::task_color(&other, &pal).unwrap_or(muted)))
                                .on_click(cx.listener(move |this, _, _, cx| this.place_here(&other2, slot.clone(), cx)))
                                .into_any_element()
                        })
                        .collect();
                    let empty = rows
                        .is_empty()
                        .then(|| div().px(px(8.)).py(px(6.)).text_size(px(12.)).text_color(muted).child("No open tasks to place."));
                    ::ui::popover_at("details-place-task", at, panel.children(rows).children(empty), close).into_any_element()
                }
                Menu::More => {
                    let focus = task.clone();
                    let reveal = task.clone();
                    let confirming = self.confirming;
                    let panel = panel
                        .when(!task.completed, |d| {
                            d.child(::ui::MenuRow::new("details-focus", "Start focus").icon("timer").on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.menu = None;
                                    let linked = organize::pomodoro::LinkedTask::of(&focus);
                                    let title = linked.title.clone();
                                    this.organize.update(cx, |o, cx| {
                                        o.pomodoro_change(cx, |state, settings, now| {
                                            organize::pomodoro::focus_on(state, linked, settings, now)
                                        })
                                    });
                                    cx.emit(DetailsEvent::Notice(Notice::text(format!("Focusing on {title}"))));
                                },
                            )))
                        })
                        .child(::ui::MenuRow::new("details-menu-reveal", "Show in note").icon("file-text").on_click(cx.listener(
                            move |this, event: &ClickEvent, _, cx| {
                                this.menu = None;
                                cx.emit(DetailsEvent::Reveal {
                                    path: reveal.path.clone(),
                                    offset: reveal.offset,
                                    options: LinkOptions::from_modifiers(event.modifiers()),
                                });
                            },
                        )))
                        .child(
                            ::ui::MenuRow::new("details-menu-delete", if confirming { "Delete task and sub-tasks" } else { "Delete task" })
                                .icon("trash")
                                .text_color(pal.danger)
                                .on_click(cx.listener(|this, _, _, cx| this.delete(cx))),
                        );
                    ::ui::popover_at("details-more", at, panel, close).into_any_element()
                }
            })
        } else {
            None
        };
        let _ = window;
        div()
            .id("task-details")
            .key_context("TaskDetails")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .font_family(::ui::FONT)
            .text_size(px(13.))
            .line_height(relative(1.5))
            .text_color(pal.foreground)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.close(cx);
                }
            }))
            .child(div().id("task-details-body").flex_1().min_h_0().overflow_y_scroll().px(px(16.)).pt(px(12.)).pb(px(16.)).child(body))
            .child(footer)
            .children(popup)
            .into_any_element()
    }
}
