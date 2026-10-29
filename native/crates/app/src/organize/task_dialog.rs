//! The task dialog (`src/tasks/TaskEditor.tsx`): title, description,
//! sub-tasks, and beside them the project (moving the task with its
//! sub-tree), date, time, duration and repeat, priority, labels, Show in
//! note, and delete (confirmed twice). Leaving a field saves it; closing
//! keeps what was typed. It follows its task through edits by id or text.

use super::clock;
use super::date_picker::{DateEvent, DatePicker};
use super::quick_add::{QuickAdd, QuickAddDefaults, QuickAddEvent};
use super::service::Organize;
use super::ui::{self, Schedule};
use crate::workspace::LinkOptions;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use ::ui::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use organize::document::{Placement, TaskEntry, TaskRef};
use organize::task::{TaskPatch, clean_label, display_title, with_label};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub enum TaskDialogEvent {
    Close,
    Error(String),
    Reveal { path: String, offset: usize, options: LinkOptions },
    Link { from: String, target: String, options: LinkOptions },
    Tag(String),
}

impl EventEmitter<TaskDialogEvent> for TaskDialog {}

pub struct TaskDialog {
    organize: Entity<Organize>,
    reference: TaskRef,
    title: Entity<TextareaState>,
    description: Entity<TextareaState>,
    label: Entity<InputState>,
    shown: String,
    adding: Option<Entity<QuickAdd>>,
    confirming: bool,
    picker: Option<(Entity<DatePicker>, Point<Pixels>)>,
    priority_at: Option<Point<Pixels>>,
    date_bounds: Rc<std::cell::Cell<Bounds<Pixels>>>,
    pub focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl TaskDialog {
    pub fn new(organize: Entity<Organize>, reference: TaskRef, window: &mut Window, cx: &mut Context<Self>) -> TaskDialog {
        let task = organize.read(cx).index.find(&reference);
        let title = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 6).default_value(task.as_ref().map(|t| t.title.clone()).unwrap_or_default()));
        let description = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 20).placeholder("Description").default_value(task.as_ref().map(|t| t.description.clone()).unwrap_or_default()));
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
        TaskDialog {
            organize,
            shown: task.as_ref().map(|t| t.key()).unwrap_or_default(),
            reference,
            title,
            description,
            label,
            adding: None,
            confirming: false,
            picker: None,
            priority_at: None,
            date_bounds: Rc::default(),
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    fn task(&self, cx: &App) -> Option<Arc<TaskEntry>> {
        self.organize.read(cx).index.find(&self.reference)
    }

    /// Follows the task through edits; another task, or a change made
    /// elsewhere, replaces what an unfocused field shows.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.task(cx) else {
            if self.organize.read(cx).index.ready {
                cx.emit(TaskDialogEvent::Close);
            }
            return;
        };
        self.reference = task.reference();
        let key = task.key();
        let changed = key != self.shown;
        self.shown = key;
        if (changed || !self.title.read(cx).focus_handle(cx).is_focused(window)) && self.title.read(cx).value().as_ref() != task.title.as_str() {
            let title = task.title.clone();
            self.title.update(cx, |s, cx| s.set_value(title, window, cx));
        }
        if (changed || !self.description.read(cx).focus_handle(cx).is_focused(window)) && self.description.read(cx).value().as_ref() != task.description.as_str() {
            let description = task.description.clone();
            self.description.update(cx, |s, cx| s.set_value(description, window, cx));
        }
        cx.notify();
    }

    fn run(&mut self, work: impl FnOnce(&mut organize::actions::Actions) -> Result<(), String>, cx: &mut Context<Self>) {
        if let Err(error) = self.organize.update(cx, |o, cx| o.act(true, cx, work)) {
            cx.emit(TaskDialogEvent::Error(error));
        }
    }

    fn commit_title(&mut self, cx: &mut Context<Self>) {
        let Some(task) = self.task(cx) else { return };
        let next = self.title.read(cx).value().split_whitespace().collect::<Vec<_>>().join(" ");
        if !next.is_empty() && next != task.title {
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
        cx.emit(TaskDialogEvent::Close);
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

    pub fn add_subtask_for_test(&mut self, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_subtask(window, cx);
        if let Some(adding) = &self.adding {
            adding.update(cx, |q, cx| {
                q.set_text_for_test(title, window, cx);
                q.submit_for_test(window, cx);
            });
        }
    }

    fn open_subtask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.task(cx) else { return };
        let defaults = QuickAddDefaults { project: task.path.clone(), section: task.section.clone(), parent: Some(task.reference()), ..QuickAddDefaults::default() };
        let organize = self.organize.clone();
        let adding = cx.new(|cx| QuickAdd::new(organize, defaults, true, false, "Sub-task name", window, cx));
        let subscription = cx.subscribe_in(&adding, window, |this: &mut Self, _, event: &QuickAddEvent, _, cx| match event {
            QuickAddEvent::Close => {
                this.adding = None;
                cx.notify();
            }
            QuickAddEvent::Error(error) => cx.emit(TaskDialogEvent::Error(error.clone())),
            QuickAddEvent::Added => {}
        });
        self._subscriptions.push(subscription);
        adding.update(cx, |q, cx| q.focus(window, cx));
        self.adding = Some(adding);
        cx.notify();
    }

    fn open_date(&mut self, task: &Arc<TaskEntry>, window: &mut Window, cx: &mut Context<Self>) {
        let value = Schedule { date: task.date.clone(), time: task.time.clone(), duration: task.duration, recurrence: task.recurrence.clone() };
        let picker = cx.new(|cx| DatePicker::new(value, clock::today(), window, cx));
        let subscription = cx.subscribe_in(&picker, window, |this: &mut Self, _, event: &DateEvent, _, cx| match event {
            DateEvent::Changed { value, close } => {
                if let Some(task) = this.task(cx) {
                    let reference = task.reference();
                    let patch = TaskPatch::schedule(value.date.clone(), value.time.clone(), value.duration, value.recurrence.clone());
                    this.run(|a| a.update(&reference, &patch, None), cx);
                }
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
        let b = self.date_bounds.get();
        self.picker = Some((picker, point(b.left(), b.bottom() + px(4.))));
        cx.notify();
    }
}

impl Render for TaskDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = *::ui::colors(cx);
        let today = clock::today();
        let Some(task) = self.task(cx) else { return div().into_any_element() };
        let index = self.organize.read(cx).index.clone();
        let project = index.project(&task.path).cloned();
        let parent = index.parent_of(&task);
        let subtasks: Vec<Arc<TaskEntry>> = index.children_of(&task).to_vec();
        let mut labels: Vec<String> = index.tasks.iter().flat_map(|t| t.labels.clone()).collect();
        labels.sort_by(|a, b| note_model::locale_compare(a, b));
        labels.dedup();
        labels.retain(|l| !task.labels.contains(l));
        let weak = cx.entity().downgrade();
        // Crumbs: project › section › parent.
        let mut crumbs = div().flex_1().min_w_0().flex().items_center().gap(px(4.)).text_size(px(12.)).text_color(pal.muted_foreground).overflow_hidden().whitespace_nowrap();
        crumbs = crumbs.child(div().flex().items_center().gap(px(3.)).child(::ui::Icon::new("hash").size_px(px(13.)).color(pal.muted_foreground)).child(project.as_ref().map_or(String::new(), |p| if p.inbox { "Inbox".into() } else { p.name.clone() })));
        if let Some(section) = &task.section {
            crumbs = crumbs.child(::ui::Icon::new("chevron-right").size_px(px(13.)).color(pal.muted_foreground)).child(section.clone());
        }
        if let Some(parent) = &parent {
            let reference = parent.reference();
            crumbs = crumbs.child(::ui::Icon::new("chevron-right").size_px(px(13.)).color(pal.muted_foreground)).child(
                ::ui::Button::new("dialog-parent").label(display_title(&parent.title)).quiet().xsmall().on_click(cx.listener(move |this, _, window, cx| {
                    this.reference = reference.clone();
                    this.follow(window, cx);
                })),
            );
        }
        let reveal_task = task.clone();
        let header = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .pl(px(18.))
            .pr(px(10.))
            .py(px(8.))
            .border_b_1()
            .border_color(pal.border)
            .child(crumbs)
            .child(::ui::Button::new("dialog-reveal").icon("file-text").quiet().tooltip("Show in note").on_click(cx.listener(move |_, event: &ClickEvent, _, cx| {
                cx.emit(TaskDialogEvent::Reveal { path: reveal_task.path.clone(), offset: reveal_task.offset, options: LinkOptions::from_modifiers(event.modifiers()) });
            })))
            .child(::ui::Button::new("dialog-close").icon("x").quiet().tooltip("Close").on_click(cx.listener(|this, _, _, cx| this.close(cx))));
        let toggle_task = task.reference();
        let main = div()
            .id("dialog-main")
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .pt(px(18.))
            .px(px(20.))
            .pb(px(24.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .child(ui::checkbox("dialog-check", task.completed, task.priority, 18., pal).mt(px(5.)).tooltip(if task.completed { "Reopen task" } else { "Complete task" }).on_change(cx.listener(move |this, _: &bool, _, cx| {
                        let reference = toggle_task.clone();
                        if let Err(error) = this.organize.update(cx, |o, cx| o.act(true, cx, |a| a.toggle(&reference, None).map(|_| ()))) {
                            cx.emit(TaskDialogEvent::Error(error));
                        }
                    })))
                    .child(div().flex_1().ml(px(-6.)).px(px(6.)).py(px(3.)).rounded(px(6.)).hover(move |s| s.border_color(pal.border)).child(::ui::TextArea::new(&self.title).bare().w_full().input_text_size(px(19.)).font_weight(FontWeight::SEMIBOLD))),
            )
            .child(div().mt(px(6.)).ml(px(22.)).px(px(6.)).py(px(3.)).min_h(px(60.)).rounded(px(6.)).child(::ui::TextArea::new(&self.description).bare().w_full().input_text_size(px(13.))))
            .child(
                div()
                    .mt(px(20.))
                    .ml(px(28.))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(8.))
                            .mb(px(4.))
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Sub-tasks")
                            .when(!subtasks.is_empty(), |d| d.child(div().font_weight(FontWeight::NORMAL).text_color(pal.muted_foreground).child(format!("{}/{}", subtasks.iter().filter(|s| s.completed).count(), subtasks.len())))),
                    )
                    .children(subtasks.iter().map(|sub| {
                        let (toggle, open) = (sub.reference(), sub.reference());
                        let schedule = Schedule { date: sub.date.clone(), time: sub.time.clone(), duration: sub.duration, recurrence: sub.recurrence.clone() };
                        div()
                            .id(SharedString::from(format!("subtask-{}", sub.key())))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .py(px(7.))
                            .px(px(4.))
                            .border_b_1()
                            .border_color(pal.border)
                            .cursor_pointer()
                            .hover(move |s| s.bg(pal.list_hover.opacity(0.45)))
                            .child(ui::checkbox(SharedString::from(format!("subtask-check-{}", sub.key())), sub.completed, sub.priority, 18., pal).on_change(cx.listener(move |this, _: &bool, _, cx| {
                                cx.stop_propagation();
                                let reference = toggle.clone();
                                if let Err(error) = this.organize.update(cx, |o, cx| o.act(true, cx, |a| a.toggle(&reference, None).map(|_| ()))) {
                                    cx.emit(TaskDialogEvent::Error(error));
                                }
                            })))
                            .child(div().flex_1().min_w_0().when(sub.completed, |d| d.text_color(pal.muted_foreground).line_through()).child(ui::task_text(SharedString::from(format!("subtask-title-{}", sub.key())), &sub.title, pal, None)))
                            .children(ui::date_chip(&schedule, &today, true, pal).map(|c| c.text_size(px(12.))))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.reference = open.clone();
                                this.follow(window, cx);
                            }))
                    }))
                    .child(match &self.adding {
                        Some(adding) => adding.clone().into_any_element(),
                        None => ::ui::Button::new("dialog-add-subtask")
                            .label("Add sub-task")
                            .icon("plus")
                            .quiet()
                            .w_full()
                            .justify_start()
                            .mt(px(4.))
                            .on_click(cx.listener(|this, _, window, cx| this.open_subtask(window, cx)))
                            .into_any_element(),
                    }),
            );
        // The side: project, date, priority, labels, delete.
        let field = |label: &'static str| div().flex().flex_col().gap(px(5.)).text_size(px(12.)).text_color(pal.muted_foreground).child(label);
        let projects: Vec<(String, String)> = index.projects.iter().map(|p| (p.path.clone(), if p.inbox { "Inbox".into() } else { p.name.clone() })).collect();
        let move_task = task.reference();
        let move_weak = weak.clone();
        let current_project = project.as_ref().and_then(|p| projects.iter().position(|(path, _)| *path == p.path));
        let project_button = ::ui::Select::new("dialog-project")
            .options(projects.iter().map(|(_, name)| name.clone()))
            .selected(current_project)
            .small()
            .w_full()
            .on_change(move |index: &usize, _, cx| {
                let Some((path, _)) = projects.get(*index).cloned() else { return };
                let reference = move_task.clone();
                let _ = move_weak.update(cx, |this, cx| {
                    if reference.path == path {
                        return;
                    }
                    this.run(|a| a.move_to(&reference, &path, &Placement::default()), cx);
                    cx.emit(TaskDialogEvent::Close);
                });
            });
        let schedule = Schedule { date: task.date.clone(), time: task.time.clone(), duration: task.duration, recurrence: task.recurrence.clone() };
        let date_task = task.clone();
        let date_label: AnyElement = match ui::date_chip(&schedule, &today, false, pal) {
            Some(chip) => chip.into_any_element(),
            None => div().child("No date").into_any_element(),
        };
        let priority_task = task.reference();
        let side = div()
            .id("dialog-side")
            .w(px(240.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(14.))
            .pt(px(18.))
            .px(px(16.))
            .pb(px(18.))
            .bg(pal.surface_sunken)
            .border_l_1()
            .border_color(pal.border)
            .overflow_y_scroll()
            .child(field("Project").child(project_button))
            .child(
                field("Date")
                    .child(
                        ::ui::Button::new("dialog-date")
                            .ghost()
                            .small()
                            .relative()
                            .justify_start()
                            .ml(px(-8.))
                            .child(::ui::measure(self.date_bounds.clone()))
                            .child(date_label)
                            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                                if !::ui::press::reopens_click("dialog-date", event) {
                                    this.open_date(&date_task, window, cx);
                                }
                            })),
                    )
                    .when_some(task.recurrence.clone(), |d, rule| d.child(div().text_color(pal.muted_foreground).child(rule))),
            )
            .child(field("Priority").child(
                ::ui::Button::new("dialog-priority").label(ui::priority_name(task.priority)).ghost().small().justify_start().ml(px(-8.)).child(ui::flag(task.priority, 15., pal)).on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                    if ::ui::press::reopens_click("dialog-priority", event) {
                        return;
                    }
                    this.priority_at = Some(event.position());
                    cx.notify();
                })),
            ))
            .child(
                field("Labels")
                    .when(!task.labels.is_empty(), |d| {
                        d.child(div().flex().flex_wrap().gap(px(4.)).children(task.labels.iter().map(|label| {
                            let (label2, reference, title) = (label.clone(), task.reference(), task.title.clone());
                            ::ui::Chip::new(SharedString::from(format!("label-{label}")), label.clone()).icon("tag").on_remove(cx.listener(move |this, _, _, cx| {
                                let next = with_label(&title, &label2, false);
                                let reference = reference.clone();
                                this.run(|a| a.update(&reference, &TaskPatch { title: Some(next), ..TaskPatch::default() }, None), cx);
                            }))
                        })))
                    })
                    .child(
                        ::ui::TextField::new(&self.label)
                            .small()
                            .leading_icon("tag")
                            .when(!labels.is_empty(), |d| {
                                let weak = weak.clone();
                                d.trailing(::ui::Button::new("dialog-label-suggestions").icon("chevron-down").quiet().xsmall().tooltip("Labels in use").dropdown_menu(move |mut menu, _, _| {
                                    for label in labels.clone() {
                                        let weak = weak.clone();
                                        menu = menu.item(PopupMenuItem::new(label.clone()).on_click(move |_, _, cx| {
                                            let _ = weak.update(cx, |this, cx| this.add_label(&label, cx));
                                        }));
                                    }
                                    menu
                                }))
                            }),
                    ),
            )
            .child(div().flex_1())
            .child(
                ::ui::Button::new("dialog-delete")
                    .label(if self.confirming { "Delete task and sub-tasks" } else { "Delete task" })
                    .icon("trash")
                    .when(self.confirming, |b| b.danger())
                    .when(!self.confirming, |b| b.danger_outline())
                    .small()
                    .self_start()
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.confirming {
                            this.confirming = true;
                            cx.notify();
                            return;
                        }
                        if let Some(task) = this.task(cx) {
                            let reference = task.reference();
                            this.run(|a| a.remove(&reference), cx);
                        }
                        cx.emit(TaskDialogEvent::Close);
                    })),
            );
        let popup: Option<AnyElement> = if let Some((picker, at)) = &self.picker {
            let weak = weak.clone();
            Some(::ui::popover_at("dialog-date", *at, ::ui::Panel::popover().w(px(300.)).p(px(10.)).child(picker.clone()), move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.picker = None;
                    cx.notify();
                });
            }).into_any_element())
        } else if let Some(at) = self.priority_at {
            let close = weak.clone();
            let rows = (1..=4u8).map(|p| {
                let reference = priority_task.clone();
                ::ui::MenuRow::new(("dialog-priority-row", p as usize), ui::priority_name(p)).prefix(ui::flag(p, 15., pal)).checked(p == task.priority).on_click(cx.listener(move |this, _, _, cx| {
                    this.priority_at = None;
                    let reference = reference.clone();
                    this.run(|a| a.update(&reference, &TaskPatch { priority: Some(p), ..TaskPatch::default() }, None), cx);
                }))
            });
            Some(::ui::popover_at("dialog-priority", at, ::ui::Panel::popover().min_w(px(192.)).p(px(4.)).children(rows), move |_, cx| {
                let _ = close.update(cx, |this, cx| {
                    this.priority_at = None;
                    cx.notify();
                });
            }).into_any_element())
        } else {
            None
        };
        let narrow = window.viewport_size().width < px(700.);
        let height = (window.viewport_size().height - px(60.)).min(px(720.));
        div()
            .id("task-dialog")
            .key_context("TaskDialog")
            .track_focus(&self.focus_handle)
            .w_full()
            .max_h(height)
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(12.))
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
            .child(header)
            .child(div().flex_1().min_h_0().flex().when(narrow, |d| d.flex_col()).child(main).child(side))
            .children(popup)
            .into_any_element()
    }
}
