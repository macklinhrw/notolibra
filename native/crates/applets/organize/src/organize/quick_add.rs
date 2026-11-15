//! Todoist's task composer (`src/tasks/QuickAdd.tsx`): the title reads
//! quick-add syntax as it is typed (dates, `every …`, `for 45 min`, `p1`,
//! `#Project`, `/Section`, `@label`) and shows what it recognized as chips;
//! the Date and Priority buttons and the project menu set the same fields
//! and win over what was typed. Inline under a group, or in a dialog (`q`).
//!
//! In the dialog (a floating panel, docs/tasks.md → Every screen in one
//! design) it also suggests blocks with room for the task, matched by its
//! label or project (`organize::screens::suggest_blocks`): ⇥ goes through
//! them and "Don't place it"; Enter adds the task placed in the one chosen.

use super::clock;
use super::date_picker::{DateEvent, DatePicker};
use super::service::Organize;
use super::ui::{self, Schedule};
use ::ui::menu::{DropdownMenu as _, PopupMenuItem};
use ::ui::{InputEvent, InputState, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use note_model::quick_add::{QuickAdd as Parsed, QuickAddContext, QuickAddProject, parse_quick_add};
use organize::document::{Placement, TaskRef};
use organize::format::{day_label, duration_label, time_label};
use organize::task::{NewTask, display_title};
use std::rc::Rc;

/// Where a new task goes and what it starts with (`QuickAddDefaults`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuickAddDefaults {
    pub project: String,
    pub section: Option<String>,
    pub parent: Option<TaskRef>,
    pub schedule: Schedule,
    pub priority: Option<u8>,
}

#[derive(Clone, Debug)]
pub enum QuickAddEvent {
    Close,
    /// A task was added (a dialog closes; an inline composer stays).
    Added,
    Error(String),
}

impl EventEmitter<QuickAddEvent> for QuickAdd {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    Date,
    Priority,
}

pub struct QuickAdd {
    organize: Entity<Organize>,
    defaults: QuickAddDefaults,
    keep_open: bool,
    /// In a dialog (`.task-add-dialog`): no border, the pane's colour.
    dialog: bool,
    title: Entity<InputState>,
    description: Entity<TextareaState>,
    parsed: Parsed,
    /// The × on the date chip: words stay in the title.
    dates: bool,
    schedule: Option<Schedule>,
    priority: Option<u8>,
    target: Option<(String, Option<String>)>,
    open: Option<(Open, Point<Pixels>)>,
    picker: Option<Entity<DatePicker>>,
    pending: bool,
    date_bounds: Rc<std::cell::Cell<Bounds<Pixels>>>,
    priority_bounds: Rc<std::cell::Cell<Bounds<Pixels>>>,
    /// The suggested block chosen (its index; the list's length is "Don't
    /// place it"), in the dialog.
    choice: usize,
    _subscriptions: Vec<Subscription>,
}

impl QuickAdd {
    pub fn new(
        organize: Entity<Organize>,
        defaults: QuickAddDefaults,
        keep_open: bool,
        dialog: bool,
        placeholder: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> QuickAdd {
        let title = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder.to_owned()));
        let description = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 7).placeholder("Description"));
        let subscriptions = vec![
            cx.subscribe_in(&title, window, |this: &mut Self, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    // A tab typed as text (the key's text path): ⇥, the next block.
                    let value = this.title.read(cx).value().to_string();
                    if value.contains('\t') {
                        let clean = value.replace('\t', "");
                        this.title.update(cx, |s, cx| s.set_value(clean, window, cx));
                        this.reparse(cx);
                        this.cycle(cx);
                        return;
                    }
                    this.reparse(cx);
                    this.choice = 0;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                _ => {}
            }),
            cx.subscribe_in(&description, window, |this: &mut Self, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { secondary: true, .. } = event {
                    this.submit(window, cx);
                }
            }),
            cx.observe(&organize, |_, _, cx| cx.notify()),
        ];
        let mut this = QuickAdd {
            organize,
            defaults,
            keep_open,
            dialog,
            title,
            description,
            parsed: Parsed::default(),
            dates: true,
            schedule: None,
            priority: None,
            target: None,
            open: None,
            picker: None,
            pending: false,
            date_bounds: Rc::default(),
            priority_bounds: Rc::default(),
            choice: 0,
            _subscriptions: subscriptions,
        };
        this.reparse(cx);
        this
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.title.update(cx, |state, cx| state.focus(window, cx));
    }

    /// Types text into the title (verification runs).
    pub fn set_text_for_test(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.title.update(cx, |state, cx| state.set_value(text.to_owned(), window, cx));
        self.reparse(cx);
        cx.notify();
    }

    pub fn submit_for_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.submit(window, cx);
    }

    /// Blocks with room for the task as typed (the dialog only).
    fn suggestions(&self, cx: &mut Context<Self>) -> Vec<organize::screens::Suggestion> {
        if !self.dialog || self.subtask() || self.parsed.title.trim().is_empty() {
            return Vec::new();
        }
        let schedule = self.schedule();
        if schedule.time.is_some() || schedule.recurrence.is_some() {
            return Vec::new();
        }
        let (project, _) = self.target();
        let (index, ledger) = self.organize.update(cx, |o, _| (o.index.clone(), o.ledger()));
        let today = clock::today();
        let work = organize::screens::NewWork {
            date: schedule.date.as_deref(),
            length: schedule.duration,
            labels: &self.parsed.labels,
            project: Some(project.as_str()),
        };
        organize::screens::suggest_blocks(&index, ledger.as_ref(), &work, &today, clock::minutes_now(), 4)
    }

    /// ⇥: the next suggestion, then "Don't place it", then the first again.
    pub fn cycle(&mut self, cx: &mut Context<Self>) {
        let count = self.suggestions(cx).len();
        if count > 0 {
            self.choice = (self.choice + 1) % (count + 1);
            cx.notify();
        }
    }

    /// The suggestions as text, the chosen one marked (checks).
    pub fn suggestions_for_test(&mut self, cx: &mut Context<Self>) -> Vec<String> {
        let found = self.suggestions(cx);
        let choice = self.choice.min(found.len());
        let mut out: Vec<String> = found
            .iter()
            .enumerate()
            .map(|(i, s)| {
                format!("{}{} {} free {}", if i == choice { "> " } else { "" }, display_title(&s.occurrence.task.title), s.slot.day, s.free)
            })
            .collect();
        out.push(format!("{}Don't place it", if choice == found.len() { "> " } else { "" }));
        out
    }

    fn projects(&self, cx: &App) -> Vec<QuickAddProject> {
        self.organize
            .read(cx)
            .index
            .projects
            .iter()
            .map(|p| QuickAddProject {
                path: p.path.clone(),
                name: p.name.clone(),
                sections: p.sections.iter().map(|s| s.title.clone()).collect(),
            })
            .collect()
    }

    fn reparse(&mut self, cx: &mut Context<Self>) {
        let text = self.title.read(cx).value().to_string();
        let projects = self.projects(cx);
        let today = clock::today();
        let inbox = self.organize.read(cx).index.inbox.clone();
        let now = note_model::js_date::JsDate::new(clock::now_ms(), clock::zone());
        let context = QuickAddContext { projects: &projects, today: &today, inbox: Some(&inbox), now: Some(now), zone: clock::zone() };
        self.parsed = parse_quick_add(&text, &context, self.dates);
    }

    /// Where the task goes: the menu's choice, else a typed `#Project`, else the defaults.
    fn target(&self) -> (String, Option<String>) {
        if let Some(target) = &self.target {
            return target.clone();
        }
        match &self.parsed.project {
            Some(project) => (project.clone(), self.parsed.section.clone()),
            None => (self.defaults.project.clone(), self.parsed.section.clone().or_else(|| self.defaults.section.clone())),
        }
    }

    fn schedule(&self) -> Schedule {
        if let Some(schedule) = &self.schedule {
            return schedule.clone();
        }
        let typed = self.parsed.date.is_some();
        Schedule {
            date: self.parsed.date.clone().or_else(|| self.defaults.schedule.date.clone()),
            time: if typed { self.parsed.time.clone() } else { self.parsed.time.clone().or_else(|| self.defaults.schedule.time.clone()) },
            duration: self.parsed.duration.map(|d| d as u32).or(self.defaults.schedule.duration),
            recurrence: self.parsed.recurrence.clone().or_else(|| self.defaults.schedule.recurrence.clone()),
        }
    }

    fn priority(&self) -> u8 {
        self.priority.or(self.parsed.priority).or(self.defaults.priority).unwrap_or(4)
    }

    fn subtask(&self) -> bool {
        self.defaults.parent.is_some() && self.target.is_none() && self.parsed.project.is_none()
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.parsed.title.trim().to_owned();
        if name.is_empty() || self.pending {
            return;
        }
        self.pending = true;
        let (project, section) = self.target();
        let at = if self.subtask() {
            Placement { parent: self.defaults.parent.clone(), ..Placement::default() }
        } else {
            Placement::section(section.as_deref())
        };
        let schedule = self.schedule();
        // Placed in the block chosen: dated its day, without a time of its own.
        let found = self.suggestions(cx);
        let block = found.get(self.choice).map(|s| s.slot.clone());
        let task = NewTask {
            title: name,
            labels: self.parsed.labels.clone(),
            date: block.as_ref().map(|b| b.day.clone()).or(schedule.date),
            time: if block.is_some() { None } else { schedule.time },
            duration: schedule.duration,
            recurrence: schedule.recurrence,
            priority: self.priority(),
            done: None,
            id: None,
            block,
        };
        let description = self.description.read(cx).value().to_string();
        let result = self.organize.update(cx, |o, cx| o.act(true, cx, |actions| actions.add(&project, &at, &task, &description)));
        self.pending = false;
        match result {
            Ok(()) => {
                self.title.update(cx, |s, cx| s.set_value("", window, cx));
                self.description.update(cx, |s, cx| s.set_value("", window, cx));
                self.schedule = None;
                self.priority = None;
                self.target = None;
                self.dates = true;
                self.choice = 0;
                self.reparse(cx);
                cx.emit(QuickAddEvent::Added);
                if self.keep_open {
                    self.focus(window, cx);
                } else {
                    cx.emit(QuickAddEvent::Close);
                }
            }
            Err(error) => cx.emit(QuickAddEvent::Error(error)),
        }
        cx.notify();
    }

    fn open_date(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.schedule();
        let picker = cx.new(|cx| DatePicker::new(value, clock::today(), window, cx));
        let subscription = cx.subscribe_in(&picker, window, |this: &mut Self, _, event: &DateEvent, _, cx| match event {
            DateEvent::Changed { value, close } => {
                this.schedule = Some(value.clone());
                if *close {
                    this.open = None;
                    this.picker = None;
                }
                cx.notify();
            }
            DateEvent::Close => {
                this.open = None;
                this.picker = None;
                cx.notify();
            }
        });
        self._subscriptions.push(subscription);
        picker.update(cx, |p, cx| p.focus(window, cx));
        self.picker = Some(picker);
        let bounds = self.date_bounds.get();
        self.open = Some((Open::Date, point(bounds.left(), bounds.bottom() + px(4.))));
        cx.notify();
    }

    fn chip(&self, icon: Option<&'static str>, label: String, pal: ::ui::Colors, remove: Option<AnyElement>) -> Div {
        self.chip_with(
            icon.map(|icon| ::ui::Icon::new(icon).size_px(px(13.)).color(pal.selected_foreground).into_any_element()),
            label,
            pal,
            remove,
        )
    }

    fn chip_with(&self, icon: Option<AnyElement>, label: String, pal: ::ui::Colors, remove: Option<AnyElement>) -> Div {
        // `.task-token`.
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .pl(px(7.))
            .pr(px(4.))
            .py(px(2.))
            .rounded(px(5.))
            .bg(pal.selected)
            .text_color(pal.selected_foreground)
            .text_size(px(12.))
            .children(icon)
            .child(label)
            .children(remove)
    }
}

impl Render for QuickAdd {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = *::ui::colors(cx);
        let today = clock::today();
        let schedule = self.schedule();
        let priority = self.priority();
        let (project, section) = self.target();
        let subtask = self.subtask();
        let focused = self.title.read(cx).focus_handle(cx).contains_focused(window, cx)
            || self.description.read(cx).focus_handle(cx).contains_focused(window, cx);
        let found = self.suggestions(cx);
        let choice = self.choice.min(found.len());
        let index_for_labels = self.organize.read(cx).index.clone();
        let organize = self.organize.read(cx);
        let projects: Vec<(String, String, Vec<String>)> = organize
            .index
            .projects
            .iter()
            .map(|p| {
                (
                    p.path.clone(),
                    if p.inbox { "Inbox".to_owned() } else { p.name.clone() },
                    p.sections.iter().map(|s| s.title.clone()).collect(),
                )
            })
            .collect();
        let parsed = self.parsed.clone();
        // What was recognized, as chips.
        let mut chips: Vec<AnyElement> = Vec::new();
        if let Some(date) = &parsed.date
            && self.dates
        {
            let label =
                format!("{}{}", day_label(date, &today), parsed.time.as_ref().map_or(String::new(), |t| format!(" {}", time_label(t))));
            let remove = div()
                .id("quick-add-no-date")
                .size(px(18.))
                .p(px(2.))
                .rounded(px(4.))
                .cursor_pointer()
                .hover(move |s| s.bg(pal.hover))
                .tooltip(::ui::tip("Don’t read a date from the title"))
                .child(::ui::Icon::new("x").size_px(px(13.)).color(pal.selected_foreground))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.dates = false;
                    this.reparse(cx);
                    cx.notify();
                }))
                .into_any_element();
            chips.push(self.chip(Some("calendar-days"), label, pal, Some(remove)).into_any_element());
        }
        if let Some(rule) = &parsed.recurrence {
            chips.push(self.chip(None, rule.clone(), pal, None).into_any_element());
        }
        if let Some(duration) = parsed.duration {
            chips.push(self.chip(Some("timer"), duration_label(duration as u32), pal, None).into_any_element());
        }
        if let Some(p) = parsed.priority {
            chips.push(
                self.chip_with(Some(ui::flag(p, 13., pal).into_any_element()), ui::priority_name(p).to_owned(), pal, None)
                    .into_any_element(),
            );
        }
        if let Some(path) = &parsed.project {
            chips.push(
                self.chip(
                    Some("hash"),
                    format!(
                        "{}{}",
                        organize::index::project_name(path),
                        parsed.section.as_ref().map_or(String::new(), |s| format!(" / {s}"))
                    ),
                    pal,
                    None,
                )
                .into_any_element(),
            );
        }
        for label in &parsed.labels {
            chips.push(self.chip(Some("tag"), label.clone(), pal, None).into_any_element());
        }
        let date_label: AnyElement = match ui::date_chip(&schedule, &today, false, pal) {
            Some(chip) => chip.into_any_element(),
            None => div()
                .flex()
                .items_center()
                .gap(px(5.))
                .child(::ui::Icon::new("calendar-days").size(::ui::IconSize::Sm).color(pal.muted_foreground))
                .child("Date")
                .into_any_element(),
        };
        let option = |id: &'static str| {
            // `.task-option`.
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(5.))
                .px(px(8.))
                .py(px(4.))
                .border_1()
                .border_color(pal.input)
                .rounded(px(6.))
                .text_size(px(12.))
                .text_color(pal.muted_foreground)
                .cursor_pointer()
                .hover(move |s| s.bg(pal.hover).text_color(pal.hover_foreground))
        };
        let date_bounds = self.date_bounds.clone();
        let priority_bounds = self.priority_bounds.clone();
        let weak = cx.entity().downgrade();
        let target_label = if subtask {
            "Sub-task".to_owned()
        } else {
            let name = projects
                .iter()
                .find(|(p, _, _)| *p == project)
                .map(|(_, n, _)| n.clone())
                .unwrap_or_else(|| organize::index::project_name(&project));
            match &section {
                Some(section) => format!("{name} / {section}"),
                None => name,
            }
        };
        // `select.task-composer-target`: the label, and Chromium's arrow.
        let target = div()
            .id("quick-add-target")
            .flex()
            .items_center()
            .gap(px(8.))
            .max_w(px(320.))
            .when(!subtask, |d| d.min_w(px(120.)))
            .px(px(6.))
            .py(px(4.))
            .rounded(px(6.))
            .text_size(px(12.))
            .text_color(pal.foreground)
            .when(!subtask, |d| d.cursor_pointer().hover(move |s| s.bg(pal.hover)))
            .child(div().flex_1().min_w_0().truncate().child(target_label))
            .when(!subtask, |d| d.child(::ui::Icon::new("chevron-down").size(::ui::IconSize::Sm).color(pal.foreground)));
        let target: AnyElement = if subtask {
            target.into_any_element()
        } else {
            let weak = weak.clone();
            ::ui::Button::new("quick-add-project")
                .ghost()
                .small()
                .child(target)
                .dropdown_menu(move |mut menu, _, _| {
                    for (path, name, sections) in projects.clone() {
                        for section in std::iter::once(None).chain(sections.into_iter().map(Some)) {
                            let label = match &section {
                                Some(s) => format!("{name} / {s}"),
                                None => name.clone(),
                            };
                            let weak = weak.clone();
                            let (path, section2) = (path.clone(), section.clone());
                            menu = menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                                let (path, section) = (path.clone(), section2.clone());
                                let _ = weak.update(cx, |this, cx| {
                                    this.target = Some((path, section));
                                    cx.notify();
                                });
                            }));
                        }
                    }
                    menu
                })
                .into_any_element()
        };
        let popup: Option<AnyElement> = match self.open {
            Some((Open::Date, at)) => self.picker.clone().map(|picker| {
                let weak = weak.clone();
                ::ui::popover_at("quick-add-date", at, ::ui::Panel::popover().w(px(300.)).p(px(10.)).child(picker), move |_, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.open = None;
                        this.picker = None;
                        cx.notify();
                    });
                })
                .into_any_element()
            }),
            Some((Open::Priority, at)) => {
                let weak2 = weak.clone();
                let rows = (1..=4u8).map(|p| {
                    let weak = weak.clone();
                    ::ui::MenuRow::new(("quick-add-priority", p as usize), ui::priority_name(p))
                        .prefix(ui::flag(p, 15., pal))
                        .checked(p == priority)
                        .on_click(move |_, _, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.priority = Some(p);
                                this.open = None;
                                cx.notify();
                            });
                        })
                });
                Some(
                    ::ui::popover_at(
                        "quick-add-priority",
                        at,
                        ::ui::Panel::popover().min_w(px(192.)).p(px(4.)).children(rows),
                        move |_, cx| {
                            let _ = weak2.update(cx, |this, cx| {
                                this.open = None;
                                cx.notify();
                            });
                        },
                    )
                    .into_any_element(),
                )
            }
            None => None,
        };
        // Blocks with room for it: ⇥ goes through them and "Don't place it".
        let suggestions: Option<AnyElement> = (!found.is_empty()).then(|| {
            let row = |id: SharedString, chosen: bool| {
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(30.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .text_size(px(12.5))
                    .cursor_pointer()
                    .when(chosen, |d| d.bg(pal.floating_selected()))
                    .when(!chosen, |d| d.hover(move |s| s.bg(pal.floating_hover())))
            };
            let mut list = div().flex().flex_col().mt(px(6.)).mx(px(-8.)).child(
                div()
                    .px(px(8.))
                    .pb(px(3.))
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.muted_foreground)
                    .child("PLACE IT IN A BLOCK · ⇥"),
            );
            for (i, suggestion) in found.iter().enumerate() {
                let o = &suggestion.occurrence;
                let (start, end) = organize::blocks::span(o).unwrap_or((0, 0));
                let label = organize::blocks::label_of(&o.task, &index_for_labels);
                let when = format!(
                    "{} {}",
                    if o.date == today { "Today".to_owned() } else { organize::format::short_weekday(&o.date).to_owned() },
                    super::pieces::range(start, end)
                );
                let note = match (suggestion.empty, suggestion.fits) {
                    (true, true) => "empty · fits".to_owned(),
                    (true, false) => "empty".to_owned(),
                    _ if suggestion.free >= 0 => format!("{} free", super::pieces::minutes_label(suggestion.free)),
                    _ => format!("{} over", super::pieces::minutes_label(-suggestion.free)),
                };
                list = list.child(
                    row(SharedString::from(format!("quick-add-block-{i}")), i == choice)
                        .child(super::pieces::label_dot(super::pieces::label_color(&label, &pal)))
                        .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child(display_title(&o.task.title)))
                        .child(div().min_w_0().truncate().text_color(pal.muted_foreground).child(when))
                        .child(div().flex_1())
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(12.))
                                .text_color(if suggestion.fits { pal.muted_foreground } else { pal.warning })
                                .child(note),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.choice = i;
                            cx.notify();
                        })),
                );
            }
            let count = found.len();
            list =
                list.child(
                    row("quick-add-no-block".into(), choice == count)
                        .child(div().size(px(8.)).flex_none())
                        .child(div().flex_1().child("Don't place it"))
                        .children(schedule.date.as_ref().map(|d| {
                            div().text_size(px(12.)).text_color(pal.muted_foreground).child(format!("due {}", day_label(d, &today)))
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.choice = count;
                            cx.notify();
                        })),
                );
            list.into_any_element()
        });
        let border = if focused { ::ui::mix(pal.input, pal.accent, 0.6) } else { pal.input };
        div()
            .id("quick-add")
            .key_context("QuickAdd")
            .font_family(::ui::FONT)
            .text_size(px(13.))
            .line_height(relative(1.5))
            .text_color(pal.foreground)
            .flex()
            .flex_col()
            .gap(px(2.))
            .when(!self.dialog, |d| {
                d.my(px(8.)).pt(px(10.)).px(px(12.)).pb(px(8.)).border_1().border_color(border).rounded(px(10.)).bg(pal.document)
            })
            // In the dialog, the dialog's floating surface shows through.
            .when(self.dialog, |d| d.pt(px(14.)).px(px(16.)).pb(px(10.)))
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    cx.emit(QuickAddEvent::Close);
                }
            }))
            // ⇥ in the title (the field's tab action): the next block.
            .capture_action(cx.listener(|this, _: &::ui::InputTab, _, cx| {
                if this.dialog && !this.suggestions(cx).is_empty() {
                    cx.stop_propagation();
                    this.cycle(cx);
                }
            }))
            .child(::ui::TextField::new(&self.title).bare().input_text_size(px(13.)).disabled(self.pending))
            .child(::ui::TextArea::new(&self.description).bare().w_full().input_text_size(px(13.)))
            .when(!chips.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(6.)).mt(px(4.)).mb(px(2.)).children(chips)))
            .children(suggestions)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .mt(px(8.))
                    .child(option("quick-add-date").relative().child(::ui::measure(date_bounds)).child(date_label).on_click(cx.listener(
                        |this, event: &ClickEvent, window, cx| {
                            if !::ui::press::reopens_click("quick-add-date", event) {
                                this.open_date(window, cx);
                            }
                        },
                    )))
                    .child(
                        option("quick-add-priority-button")
                            .relative()
                            .child(::ui::measure(priority_bounds))
                            .child(ui::flag(priority, 14., pal))
                            .child(if priority == 4 { "Priority".to_owned() } else { format!("P{priority}") })
                            .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                                if ::ui::press::reopens_click("quick-add-priority", event) {
                                    return;
                                }
                                let b = this.priority_bounds.get();
                                this.open = Some((Open::Priority, point(b.left(), b.bottom() + px(4.))));
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .when(!self.dialog, |d| d.mt(px(8.)).mx(px(-12.)).pt(px(8.)).px(px(12.)))
                    .when(self.dialog, |d| d.mt(px(10.)).mx(px(-16.)).pt(px(10.)).px(px(16.)))
                    .border_t_1()
                    .border_color(pal.border)
                    .child(target)
                    .child(div().flex_1())
                    .child(
                        ::ui::Button::new("quick-add-cancel")
                            .label("Cancel")
                            .secondary()
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(QuickAddEvent::Close))),
                    )
                    .child({
                        let disabled = parsed.title.trim().is_empty() || self.pending;
                        ::ui::Button::new("quick-add-submit")
                            .label("Add task")
                            .primary()
                            .disabled(disabled)
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))
                    }),
            )
            .children(popup)
    }
}
