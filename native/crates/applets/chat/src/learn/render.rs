//! The Learn pane's layout, as the chat's: the lesson list docked on the
//! left (Today, then each lesson with how far it is), the page beside it.

use super::pane::{DOCK_WIDTH, LearnPane, Page};
use crate::message_markdown::{MarkdownElement, MessageDoc, chat_metrics};

/// Learn's reading size: 15.5 px text on 28 px lines (chat's is 14 on 22.4),
/// so a fraction in a line doesn't touch the lines around it.
pub(super) fn learn_metrics() -> crate::editor::layout::Metrics {
    crate::editor::layout::Metrics {
        font_size: px(15.5),
        line_height: px(28.),
        code_font_size: px(13.5),
        code_line_height: px(22.),
        chat: false,
        ..chat_metrics()
    }
}

/// A node's card: smaller text than a page's, for a few lines beside the graph.
pub(super) fn card_metrics() -> crate::editor::layout::Metrics {
    crate::editor::layout::Metrics {
        font_size: px(14.),
        line_height: px(22.),
        code_font_size: px(12.5),
        code_line_height: px(19.),
        chat: false,
        ..chat_metrics()
    }
}
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use learn::atom::Kind;
use learn::lesson;
use learn::library::{Item, Queued};
use learn::schedule::{Rating, short_interval};
use std::cell::RefCell;
use std::rc::Rc;
use ui::ScrollableElement as _;
use ui::StyledExt as _;
use ui::press::PressOutside as _;

/// The chat list's width (T3's sidebar, 16rem).
const LIST_WIDTH: f32 = 256.;

/// `1 test`, `3 tests`.
pub(super) fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

pub(super) fn percent(value: f32) -> String {
    format!("{}%", (value * 100.).round() as i32)
}

impl LearnPane {
    /// The page's width: the pane's, less the docked list.
    pub(super) fn content_width(&self) -> f32 {
        let width = self.width.get();
        let whole =
            self.session.is_some() || self.test_run.is_some() || self.assignment_run.is_some() || matches!(self.page, Page::Skill(_));
        let lesson = matches!(self.page, Page::Lesson(_) | Page::Explainer(_)) && self.session.is_none() && self.test_run.is_none();
        if width >= DOCK_WIDTH && !lesson && !whole { width - LIST_WIDTH } else { width }
    }

    fn render_sidebar(&self, c: ui::Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let due_all = self.queue_of(None).len();
        let mut list = div().id("learn-lessons").flex_1().min_h_0().overflow_y_scrollbar().px_2().pb_2().flex().flex_col().gap_px();
        list = list.child(
            ui::ListItem::new("learn-today", "Today")
                .icon("calendar-check")
                .selected(self.page == Page::Today && self.session.is_none())
                .when(due_all > 0, |item| item.trailing(ui::Badge::count(due_all.to_string()).tone(ui::Tone::Accent)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.session = None;
                    this.show_today(cx);
                })),
        );
        list = list.child(div().pt_3().pb_1().px_2().text_style(ui::Type::Caption).text_color(c.muted_foreground).child("Lessons"));
        if self.library.lessons.is_empty() && self.loaded {
            list = list.child(div().px_2().py_1().text_style(ui::Type::Small).text_color(c.muted_foreground).child("No lessons yet."));
        }
        for (index, data) in self.library.lessons.iter().enumerate() {
            let progress = self.progress_of(index);
            let due = self.queue_of(Some(index)).len();
            let description = if progress.total == 0 {
                data.lesson.status.label().to_owned()
            } else {
                format!("{} of {} mastered", progress.mastered, progress.total)
            };
            let path = data.lesson.path.clone();
            let selected = (self.page == Page::Course(path.clone()) || self.page == Page::Lesson(path.clone())) && self.session.is_none();
            list = list.child(
                ui::ListItem::new(("learn-lesson", index), data.lesson.title.clone())
                    .icon("graduation-cap")
                    .description(description)
                    .selected(selected)
                    .when(due > 0, |item| item.trailing(ui::Badge::count(due.to_string())))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.session = None;
                        this.show_course(&path, cx);
                    })),
            );
        }
        div()
            .w(px(LIST_WIDTH))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(c.border)
            .bg(c.surface)
            .child(
                div()
                    .h(px(40.))
                    .flex_none()
                    .pl_4()
                    .pr_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_style(ui::Type::BodyStrong).child("Learn"))
                    .child(
                        ui::Button::new("learn-new-lesson")
                            .icon("plus")
                            .ghost()
                            .tooltip("New lesson")
                            .on_click(cx.listener(|this, _, window, cx| this.start_new_lesson(window, cx))),
                    ),
            )
            .child(list)
    }

    pub(super) fn render_notice(&self, c: ui::Colors) -> Option<AnyElement> {
        let (text, error) = self.notice.clone()?;
        Some(div().text_style(ui::Type::Small).text_color(if error { c.danger } else { c.muted_foreground }).child(text).into_any_element())
    }

    fn render_today(&self, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let now = chrono::Utc::now();
        let queue = self.queue_of(None);
        let memories: Vec<&Queued> = queue.iter().filter(|q| matches!(q.item, Item::Memory(_))).collect();
        let tests: Vec<&Queued> = queue.iter().filter(|q| matches!(q.item, Item::Test(_))).collect();
        let skills: Vec<&Queued> = queue.iter().filter(|q| matches!(q.item, Item::Skill(_))).collect();
        let assignments: Vec<&Queued> = queue.iter().filter(|q| matches!(q.item, Item::Assignment(_))).collect();
        let studies: Vec<&Queued> = queue.iter().filter(|q| matches!(q.item, Item::Study { .. })).collect();
        let mut parts = Vec::new();
        if !assignments.is_empty() {
            parts.push(count(assignments.len(), "assignment", "assignments"));
        }
        if !studies.is_empty() {
            parts.push(count(studies.len(), "thing to study", "things to study"));
        }
        if !tests.is_empty() {
            parts.push(count(tests.len(), "test to take", "tests to take"));
        }
        if !memories.is_empty() {
            parts.push(count(memories.len(), "memory to recall", "memories to recall"));
        }
        if !skills.is_empty() {
            parts.push(count(skills.len(), "skill to learn", "skills to learn"));
        }
        let minutes: u32 = queue.iter().map(|q| q.minutes).sum();
        let summary = if parts.is_empty() {
            "Nothing due.".to_owned()
        } else if minutes > 0 {
            format!("{} · about {}.", parts.join(", "), lesson::minutes_label(minutes))
        } else {
            format!("{}.", parts.join(", "))
        };
        let mut page = div().flex().flex_col().gap_4().child(ui::SectionHeader::new("Today").page().description(summary));
        if let Some(notice) = self.render_notice(c) {
            page = page.child(notice);
        }
        if !self.loaded {
            return page.into_any_element();
        }
        if self.library.lessons.is_empty() {
            return page
                .child(
                    ui::EmptyState::new("Start a lesson")
                        .icon("graduation-cap")
                        .description("Say what you want to learn. A lesson is a map of skills to master and things to remember: skills are learned from explainers and measured by quizzes, memories are recalled as flashcards.")
                        .action(ui::Button::new("learn-empty-new").label("New lesson").primary().on_click(cx.listener(|this, _, window, cx| this.start_new_lesson(window, cx)))),
                )
                .into_any_element();
        }
        if queue.is_empty() {
            return page
                .child(ui::EmptyState::new("All caught up").icon("circle-check").description("Memories come back when you are about to forget them, skills when they need a new quiz, and new atoms open once you master what they build on."))
                .into_any_element();
        }
        let heading =
            |text: &str| div().pt_2().pb_1().px_2().text_style(ui::Type::Caption).text_color(c.muted_foreground).child(text.to_owned());
        let minutes_of = |m: u32| if m > 0 { format!("{m} min") } else { String::new() };
        if !assignments.is_empty() {
            let mut rows = div().flex().flex_col().gap_px().child(heading("Assignments"));
            for (index, q) in assignments.iter().enumerate() {
                let Item::Assignment(ai) = q.item else { continue };
                let data = &self.library.lessons[q.lesson];
                let a = &data.assignments[ai];
                let today = chrono::Local::now().date_naive();
                let what = if a.in_progress() {
                    match a.parts_left().first() {
                        Some(n) => format!("Continue · part {n} of {}", a.parts.len()),
                        None => "Every check passes · hand in".to_owned(),
                    }
                } else if a.redo_due(today).is_some() {
                    "Redo due".to_owned()
                } else {
                    "Ready to start".to_owned()
                };
                let path = a.path.clone();
                rows = rows.child(
                    ui::ListItem::new(("learn-today-assignment", index), a.heading.clone())
                        .icon("hammer")
                        .description(format!("{} · {what}", data.lesson.title))
                        .trailing(
                            div().text_style(ui::Type::Small).text_color(c.muted_foreground).tabular_nums().child(minutes_of(q.minutes)),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| this.open_assignment(&path, window, cx))),
                );
            }
            page = page.child(rows);
        }
        if !studies.is_empty() {
            let mut rows = div().flex().flex_col().gap_px().child(heading("Study"));
            for (index, q) in studies.iter().enumerate() {
                let Item::Study { skill, content } = q.item else { continue };
                let data = &self.library.lessons[q.lesson];
                let atom = &data.atoms[skill];
                let label = atom.content.get(content).map(|c| c.label()).unwrap_or_default();
                let path = atom.path.clone();
                rows = rows.child(
                    ui::ListItem::new(("learn-today-study", index), label)
                        .icon("book-open")
                        .description(format!("{} · {}", data.lesson.title, atom.title))
                        .trailing(
                            div().text_style(ui::Type::Small).text_color(c.muted_foreground).tabular_nums().child(minutes_of(q.minutes)),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| this.open_skill_at(&path, content, window, cx))),
                );
            }
            page = page.child(rows);
        }
        if !tests.is_empty() {
            let mut rows = div().flex().flex_col().gap_px().child(heading("Tests"));
            for (index, q) in tests.iter().enumerate() {
                let Item::Test(ti) = q.item else { continue };
                let data = &self.library.lessons[q.lesson];
                let test = &data.tests[ti];
                let path = test.path.clone();
                let kind = if test.recheck { "Re-check".to_owned() } else { test.kind.label().to_owned() };
                let detail = format!("{kind} · {} · {} min", count(test.questions.len(), "question", "questions"), q.minutes.max(1));
                rows = rows.child(
                    ui::ListItem::new(("learn-today-test", index), test.title.clone())
                        .icon("clipboard-check")
                        .description(data.lesson.title.clone())
                        .detail(detail)
                        .on_click(cx.listener(move |this, _, window, cx| this.start_test(&path, window, cx))),
                );
            }
            page = page.child(rows);
        }
        if !memories.is_empty() {
            let mut rows = div().flex().flex_col().gap_px().child(heading("Recall")).child(
                div().px_2().pb_2().child(
                    ui::Button::new("learn-start-review")
                        .label(format!("Start review ({})", memories.len()))
                        .leading(ui::Icon::new("play"))
                        .primary()
                        .on_click(cx.listener(|this, _, window, cx| this.start_review(None, window, cx))),
                ),
            );
            for (index, q) in memories.iter().enumerate() {
                let Item::Memory(ai) = q.item else { continue };
                let data = &self.library.lessons[q.lesson];
                let atom = &data.atoms[ai];
                let detail =
                    if q.new { "New".to_owned() } else { format!("{} recall", percent(self.scheduler.retrievability(&atom.memory, now))) };
                let path = atom.path.clone();
                rows = rows.child(
                    ui::ListItem::new(("learn-queue", index), atom.title.clone())
                        .icon("brain")
                        .description(data.lesson.title.clone())
                        .detail(detail)
                        .on_click(cx.listener(move |this, _, window, cx| this.practise(&path, window, cx))),
                );
            }
            page = page.child(rows);
        }
        if !skills.is_empty() {
            let mut rows = div().flex().flex_col().gap_px().child(heading("Skills"));
            for (index, q) in skills.iter().enumerate() {
                let Item::Skill(ai) = q.item else { continue };
                let data = &self.library.lessons[q.lesson];
                let atom = &data.atoms[ai];
                let detail = if q.new { "Read the explainer, then a quiz" } else { "Needs a new quiz" };
                let (lesson, path) = (data.lesson.path.clone(), atom.path.clone());
                rows = rows.child(
                    ui::ListItem::new(("learn-today-skill", index), atom.title.clone())
                        .icon("target")
                        .description(data.lesson.title.clone())
                        .detail(detail)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.show_lesson(&lesson, cx);
                            this.select_atom(Some(path.clone()), cx);
                        })),
                );
            }
            page = page.child(rows);
        }
        page.into_any_element()
    }

    fn render_new_lesson(&self, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let Some(draft) = &self.draft else { return div().into_any_element() };
        let mut page = div()
            .max_w(px(640.))
            .flex()
            .flex_col()
            .gap_4()
            .child(ui::SectionHeader::new("New lesson").page().description(
                "Say what you want to learn. The lesson is made from your goal, and is saved in the Learning folder once you start it.",
            ))
            .child(ui::Field::new("Goal").control(ui::TextArea::new(&draft.goal)));
        // The pace: a number and its unit for each, and what they add up to.
        let (minutes, finish) = self.draft_pace(cx).unwrap_or((Ok(None), Ok(None)));
        let daily = ui::Field::new("Time a day").error(minutes.as_ref().err().cloned()).control(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(ui::TextField::input(&draft.daily).invalid(minutes.is_err()).w(px(96.)).flex_none())
                .child(
                    ui::Select::new("learn-day-unit")
                        .options(lesson::DayUnit::ALL.iter().map(|u| u.label()))
                        .selected(lesson::DayUnit::ALL.iter().position(|u| *u == draft.day_unit))
                        .on_change(cx.listener(|this, index: &usize, _, cx| this.set_day_unit(*index, cx)))
                        .w(px(112.))
                        .flex_none(),
                ),
        );
        let length = ui::Field::new("How long").error(finish.as_ref().err().cloned()).control(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(ui::TextField::input(&draft.length).invalid(finish.is_err()).w(px(96.)).flex_none())
                .child(
                    ui::Select::new("learn-length-unit")
                        .options(lesson::LengthUnit::ALL.iter().map(|u| u.label()))
                        .selected(lesson::LengthUnit::ALL.iter().position(|u| *u == draft.length_unit))
                        .on_change(cx.listener(|this, index: &usize, _, cx| this.set_length_unit(*index, cx)))
                        .w(px(112.))
                        .flex_none(),
                ),
        );
        let summary = match (&minutes, &finish) {
            (Ok(minutes), Ok(finish_by)) => {
                lesson::pace_summary(lesson::Pace { minutes: *minutes, finish_by: *finish_by }, chrono::Local::now().date_naive())
            }
            _ => String::new(),
        };
        page =
            page.child(
                div().flex().flex_col().gap_2().child(div().flex().flex_wrap().gap_x_8().gap_y_4().child(daily).child(length)).child(
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded(ui::radius::LG)
                        .bg(c.surface_sunken)
                        .child(
                            div()
                                .flex_none()
                                .pt(px(2.))
                                .child(ui::Icon::new("calendar-clock").size(ui::IconSize::Sm).color(c.muted_foreground)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .when(!summary.is_empty(), |d| {
                                    d.child(div().text_style(ui::Type::Small).text_color(c.foreground).tabular_nums().child(summary))
                                })
                                .child(div().text_style(ui::Type::Caption).text_color(c.muted_foreground).child(
                                    "Leave either empty if you're not sure. Both go in the lesson's note, where you can change them.",
                                )),
                        ),
                ),
            );
        if let Some(error) = &draft.error {
            page = page.child(div().text_style(ui::Type::Small).text_color(c.danger).child(error.clone()));
        }
        page.child(
            div()
                .flex()
                .gap_2()
                .child({
                    // While its title is generated (a few seconds), the lesson isn't made yet.
                    let naming = self.draft.as_ref().is_some_and(|d| d.naming);
                    ui::Button::new("learn-create")
                        .label(if naming { "Naming the lesson…" } else { "Start lesson" })
                        .primary()
                        .disabled(naming)
                        .on_click(cx.listener(|this, _, _, cx| this.create_lesson(cx)))
                })
                .child(
                    ui::Button::new("learn-cancel")
                        .label("Cancel")
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_new_lesson(cx))),
                ),
        )
        .into_any_element()
    }

    /// A question's or explanation's Markdown (math included), as the chat draws it,
    /// a little larger and with room between lines for inline fractions.
    pub(super) fn markdown(&self, key: String, text: &str, width: f32, cx: &App) -> MarkdownElement {
        self.markdown_with(key, text, width, learn_metrics(), cx)
    }

    /// [`Self::markdown`] in a node's card's smaller text.
    pub(super) fn card_markdown(&self, key: String, text: &str, width: f32, cx: &App) -> MarkdownElement {
        self.markdown_with(key, text, width, card_metrics(), cx)
    }

    fn markdown_with(&self, key: String, text: &str, width: f32, metrics: crate::editor::layout::Metrics, cx: &App) -> MarkdownElement {
        let (_, doc) = self.doc_for(key, text);
        MarkdownElement::new(doc, self.note_theme(cx), metrics, px(width.max(120.)))
    }

    /// The parsed Markdown for `text` under `key`, and its key in `docs`.
    pub(super) fn doc_for(&self, key: String, text: &str) -> (String, Rc<RefCell<MessageDoc>>) {
        // Keyed by the text too, so a note edited meanwhile is drawn anew.
        let key = format!("{key}\u{0}{text}");
        let mut docs = self.docs.borrow_mut();
        if docs.len() > 64 && !docs.contains_key(&key) {
            docs.clear();
        }
        let doc = docs.entry(key.clone()).or_insert_with(|| Rc::new(RefCell::new(MessageDoc::new(text, false)))).clone();
        (key, doc)
    }

    pub(super) fn note_theme(&self, cx: &App) -> Rc<crate::editor::theme::Theme> {
        self.theme.borrow_mut().get_or_insert_with(|| Rc::new(crate::editor::theme::Theme::current(cx))).clone()
    }

    fn render_review(&self, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let Some(session) = &self.session else { return div().into_any_element() };
        let now = chrono::Utc::now();
        let bar = div()
            .flex_none()
            .h(px(40.))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(c.border)
            .child(
                ui::Button::new("learn-end-review")
                    .icon("arrow-left")
                    .ghost()
                    .tooltip("End review · Esc")
                    .on_click(cx.listener(|this, _, _, cx| this.end_session(cx))),
            )
            .child(div().flex_1().text_style(ui::Type::Small).text_color(c.muted_foreground).child(match session.left {
                0 => "Review".to_owned(),
                1 => "Review · 1 left".to_owned(),
                n => format!("Review · {n} left"),
            }))
            .children(self.current().map(|(li, ai)| {
                let (path, revealed) = (self.library.lessons[li].atoms[ai].path.clone(), session.revealed);
                ui::Button::new("learn-review-ask-tutor")
                    .label("Ask the tutor")
                    .leading(ui::Icon::new("message-circle-question-mark"))
                    .ghost()
                    .tooltip("Talk this memory through with the lesson's tutor")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.ask_tutor_about(
                            &path,
                            if revealed { "the review screen, answer shown" } else { "the review screen, while recalling it" },
                            revealed,
                            cx,
                        )
                    }))
            }));
        let content: AnyElement = match self.current() {
            None => {
                let reviewed = match session.reviewed {
                    0 => "Nothing reviewed yet.".to_owned(),
                    1 => "You reviewed one atom.".to_owned(),
                    n => format!("You reviewed {n} atoms."),
                };
                // A memory due within the hour: a countdown, and it shows when due.
                let wait = session.waiting.map(|due| due - now).filter(|wait| *wait <= chrono::Duration::hours(1));
                let state = match wait {
                    Some(wait) => {
                        let seconds = wait.num_seconds().max(0);
                        ui::EmptyState::new(format!("Next card in {}:{:02}", seconds / 60, seconds % 60))
                            .icon("timer")
                            .description(format!("{reviewed} It shows here when it's due."))
                    }
                    None => ui::EmptyState::new("Review done").icon("circle-check").description(match session.waiting {
                        Some(due) => format!("{reviewed} The next card is due in {}.", short_interval(due - now)),
                        None => reviewed,
                    }),
                };
                state
                    .action(
                        ui::Button::new("learn-review-back")
                            .label("Done")
                            .primary()
                            .on_click(cx.listener(|this, _, _, cx| this.end_session(cx))),
                    )
                    .into_any_element()
            }
            Some((li, ai)) if self.library.lessons[li].needs_first_look(ai) => self.render_first_look(li, ai, c, cx),
            Some((li, ai)) => {
                let data = &self.library.lessons[li];
                let atom = &data.atoms[ai];
                let memory = atom.kind == Kind::Memory;
                let answering = !memory || session.revealed;
                let mut card = ui::Card::new()
                    .bg(card_fill(c))
                    .w_full()
                    .max_w(px(640.))
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(div().text_style(ui::Type::Caption).text_color(c.muted_foreground).child(data.lesson.title.clone()))
                            .child(ui::Badge::new(atom.kind.label()))
                            // A deck card's review is named, not titled: its heading is often the
                            // answer (the word a production or cloze review asks for).
                            .when_some(atom.card.as_ref(), |d, card| d.child(ui::Badge::new(card.review.clone())))
                            .when(atom.memory.is_new(), |d| d.child(ui::Badge::new("New").tone(ui::Tone::Accent))),
                    )
                    .when(atom.card.is_none(), |d| d.child(div().text_style(ui::Type::Heading).child(atom.title.clone())));
                // Sessions hold memories only: skills are measured by tests.
                let width = (self.content_width() - 48. - 48.).min(640. - 48.);
                // A pack's kind: its view draws the front and takes the answer.
                let kind_view = self.kind_view().map(|k| k.view.clone());
                let outcome = self.kind_outcome().cloned();
                if let Some(note) = self.kind_note() {
                    card = card.child(
                        div()
                            .flex()
                            .items_start()
                            .gap_2()
                            .text_style(ui::Type::Small)
                            .text_color(c.muted_foreground)
                            .child(ui::Icon::new("info"))
                            .child(div().flex_1().child(note.to_owned())),
                    );
                }
                match kind_view.clone() {
                    Some(view) => card = card.child(view),
                    None => card = card.child(self.review_side(li, ai, true, width, c, cx)),
                }
                let typing = self.typing().is_some();
                if let Some(answer_box) = self.render_answer_box(c, cx) {
                    card = card.child(answer_box);
                }
                if session.revealed {
                    card = card.child(ui::separator(cx)).child(self.review_side(li, ai, false, width, c, cx));
                }
                let actions = if kind_view.is_some() && outcome.is_none() {
                    // The kind's view has its own answer controls.
                    div().into_any_element()
                } else if answering {
                    let waits = self.scheduler.preview(&atom.memory, now).ok();
                    let suggested = outcome.as_ref().map_or(Rating::Good, |o| o.rating);
                    let mut row = div().flex().flex_wrap().gap_2();
                    for (index, rating) in Rating::ALL.into_iter().enumerate() {
                        let wait = waits.as_ref().map(|w| short_interval(w[index].1)).unwrap_or_default();
                        let button = ui::Button::new(("learn-rate", index))
                            .label(format!("{} · {wait}", rating.label()))
                            .shortcut((index + 1).to_string());
                        let button = if rating == suggested { button.primary() } else { button.outline() };
                        row = row.child(button.on_click(cx.listener(move |this, _, _, cx| this.rate(rating, cx))));
                    }
                    match &outcome {
                        Some(o) => div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(format!(
                                "Suggested: {} ({}). Return takes it; choose another if you disagree.",
                                o.rating.label(),
                                o.summary.trim_end_matches('.')
                            )))
                            .child(row)
                            .into_any_element(),
                        None => row.into_any_element(),
                    }
                } else if typing {
                    // A `type` review: the answer box's Check comes first.
                    div().into_any_element()
                } else {
                    ui::Button::new("learn-reveal")
                        .label("Show answer")
                        .primary()
                        .shortcut(advance_key(cx))
                        .on_click(cx.listener(|this, _, _, cx| this.reveal(cx)))
                        .into_any_element()
                };
                card.child(actions).children(self.render_notice(c)).into_any_element()
            }
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(bar)
            .child(div().id("learn-review").flex_1().min_h_0().overflow_y_scrollbar().p_6().flex().flex_col().items_center().child(content))
            .into_any_element()
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Vim mode's hints take every key while they show (`vim_keys`).
        if self.hints.is_some() {
            let plain = !event.keystroke.modifiers.control && !event.keystroke.modifiers.platform && !event.keystroke.modifiers.alt;
            let key = if plain { event.keystroke.key.clone() } else { "cancel".to_owned() };
            if self.hints_key(&key, window, cx) {
                cx.stop_propagation();
                return;
            }
        }
        if event.keystroke.modifiers.modified() {
            return;
        }
        let key = event.keystroke.key.as_str();
        // An assignment's page, a study step, a skill's page: typing in one of
        // their editors stays there, and Escape returns focus to the page.
        if self.test_run.is_none() && (self.assignment_run.is_some() || matches!(self.page, Page::Skill(_))) && self.session.is_none() {
            if self.assignment_editor_focused(window, cx) || self.study_editor_focused(window, cx) {
                if key == "escape" {
                    self.focus(window, cx);
                    cx.stop_propagation();
                }
                return;
            }
            let used = if self.assignment_run.is_some() { self.assignment_key(key, window, cx) } else { self.skill_key(key, window, cx) };
            if used {
                cx.stop_propagation();
            }
            return;
        }
        if let Some(run) = &self.test_run {
            // Typing in one of the test's editors: keys are the editor's, Escape leaves it.
            if self.test_editor_focused(window, cx) {
                if key == "escape" {
                    self.focus(window, cx);
                    cx.stop_propagation();
                }
                return;
            }
            let finished = run.grades.is_some();
            match key {
                "escape" => self.end_test(cx),
                "enter" => self.test_forward(window, cx),
                "right" => self.step_question(1, window, cx),
                "left" => self.step_question(-1, window, cx),
                digit if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() && digit != "0" && !finished => {
                    self.choose(digit.parse::<usize>().unwrap_or(1) - 1, cx)
                }
                "d" if !finished => self.dont_know(cx),
                _ => return,
            }
            cx.stop_propagation();
            return;
        }
        // Escape closes the reading settings and a floating outline first.
        if key == "escape"
            && matches!(self.page, Page::Explainer(_))
            && (self.reading_settings_open || (self.outline_open && self.width.get() < super::explainer::reading::OUTLINE_DOCK))
        {
            if self.reading_settings_open {
                self.reading_settings_open = false;
            } else {
                self.outline_open = false;
            }
            cx.notify();
            cx.stop_propagation();
            return;
        }
        // Escape closes an explainer's Find first, then the explainer.
        if key == "escape" && self.explainer.as_ref().is_some_and(|e| e.find.is_some()) && matches!(self.page, Page::Explainer(_)) {
            self.close_explainer_find(window, cx);
            cx.stop_propagation();
            return;
        }
        if self.session.is_none() && key == "escape" && matches!(self.page, Page::Explainer(_)) {
            self.close_explainer(cx);
            cx.stop_propagation();
            return;
        }
        // Typing a `type` review's answer: the keys are the box's (Return checks, Escape leaves it).
        if self.session.is_some() && self.answer_focused(window, cx) {
            return;
        }
        // A pack's kind's view with the keys (its answer box): Escape leaves it.
        if self.session.is_some() && self.kind_focused(window, cx) {
            if key == "escape" {
                self.focus(window, cx);
                cx.stop_propagation();
            }
            return;
        }
        // R plays the card's clip again (Anki's replay key), before a kind's keys.
        if self.session.is_some() && key == "r" && self.replay_clip(cx) {
            cx.stop_propagation();
            return;
        }
        // A pack's kind before its answer: its keys, never Show answer.
        if self.session.is_some() && key != "escape" && self.kind_view().is_some() && self.kind_outcome().is_none() {
            if let Some(handler) = self.kind_view().and_then(|k| k.key.clone())
                && handler(key, window, cx)
            {
                cx.stop_propagation();
            }
            return;
        }
        let Some(session) = &self.session else {
            // On a lesson: Escape closes the Progress panel, then the node's card.
            if key == "escape" && matches!(self.page, Page::Lesson(_)) && (self.progress_open || self.selected.is_some()) {
                if self.progress_open {
                    self.progress_open = false;
                } else {
                    self.selected = None;
                }
                cx.notify();
                cx.stop_propagation();
            }
            return;
        };
        let memory = self.current().map(|(li, ai)| self.library.lessons[li].atoms[ai].kind == Kind::Memory);
        let answering = memory.is_some_and(|m| !m || session.revealed);
        let (looking, typing) = (self.first_look_shown(), self.typing().is_some());
        match key {
            "escape" => self.end_session(cx),
            "space" | "enter" if looking => self.continue_first_look(cx),
            "space" | "enter" if typing && !session.revealed => {
                if let Some(answer) = session.answer.clone() {
                    ui::focus_input(&answer, window, cx);
                }
            }
            "space" | "enter" if memory == Some(true) && !session.revealed => self.reveal(cx),
            "space" | "enter" if answering && self.kind_outcome().is_some() => {
                let rating = self.kind_outcome().map_or(Rating::Good, |o| o.rating);
                self.rate(rating, cx);
            }
            key @ ("1" | "2" | "3" | "4") if answering => {
                let rating = Rating::ALL[key.parse::<usize>().unwrap_or(1) - 1];
                self.rate(rating, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

/// The key a review's main button shows: Space, or ↵ in Vim mode, where
/// Space is the leader (docs/keymaps.md → One leader everywhere).
pub(crate) fn advance_key(cx: &App) -> &'static str {
    if app_core::vim_mode::enabled(cx) { "↵" } else { "Space" }
}

impl Render for LearnPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        self.drawn_docs.borrow_mut().clear();
        // A visual in a chat's reply: only the page.
        if self.inline.is_some() {
            return self.render_inline(c, window, cx);
        }
        if self.tutor_open {
            self.ensure_tutor_view(window, cx);
        }
        // An explainer left behind: its figures' engine goes with it.
        if !matches!(self.page, Page::Explainer(_)) && self.explainer.is_some() {
            self.save_reading();
            self.explainer = None;
        }
        // A skill's page shown again without its study state (back from an
        // explainer it opened, through history): its state again.
        if let Page::Skill(path) = self.page.clone()
            && self.study.as_ref().is_none_or(|s| s.skill != path)
        {
            self.start_study(&path, cx);
        }
        // A test whose note is no longer a test (changed on disk): back to
        // the page with why, not a blank pane with no way out.
        if let Some(run) = &self.test_run
            && self.find_test(&run.test).is_none()
        {
            let name = run.test.rsplit('/').next().unwrap_or(&run.test).trim_end_matches(".md").to_owned();
            self.test_run = None;
            self.notice = Some((format!("{name} can't be read as a test any more: check its note's properties."), true));
        }
        // Back and forward (`history`): the page shown now.
        if self.test_run.is_none() && self.assignment_run.is_none() && self.session.is_none() {
            let page = self.page.clone();
            self.nav.shown(&page);
        }
        let main: AnyElement = if self.test_run.is_some() {
            self.render_test(c, window, cx)
        } else if self.assignment_run.is_some() {
            self.render_assignment(c, window, cx)
        } else if self.session.is_some() {
            self.ensure_answer_box(window, cx);
            self.ensure_kind_view(window, cx);
            self.ensure_card_audio(cx);
            self.render_review(c, cx)
        } else {
            match self.page.clone() {
                Page::Today => div()
                    .id("learn-today-page")
                    .size_full()
                    .overflow_y_scrollbar()
                    .px_6()
                    .py_5()
                    .child(self.render_today(c, cx))
                    .into_any_element(),
                Page::NewLesson => div()
                    .id("learn-new-page")
                    .size_full()
                    .overflow_y_scrollbar()
                    .px_6()
                    .py_5()
                    .child(self.render_new_lesson(c, cx))
                    .into_any_element(),
                Page::Lesson(_) => match self.lesson_index() {
                    Some(li) => self.render_lesson(li, c, cx),
                    None => div().into_any_element(),
                },
                Page::Course(_) => match self.lesson_index() {
                    Some(li) => {
                        if self.course_tab == super::course_page::CARDS {
                            self.ensure_cards_search(window, cx);
                        }
                        self.render_course_page(li, c, cx)
                    }
                    None => div().into_any_element(),
                },
                Page::Explainer(_) => self.render_explainer(c, window, cx),
                Page::Skill(path) => self.render_skill(&path, c, window, cx),
            }
        };
        // A lesson, a review or a test takes the whole pane: no list, no top bar
        // (a lesson's bar floats at the bottom; a review's and a test's have a back arrow).
        let lesson = matches!(self.page, Page::Lesson(_) | Page::Explainer(_) | Page::Skill(_))
            || self.session.is_some()
            || self.test_run.is_some()
            || self.assignment_run.is_some();
        let docked = self.width.get() >= DOCK_WIDTH && !lesson;
        let measure = {
            let cell = self.width.clone();
            let whole = self.bounds.clone();
            let entity = cx.entity().downgrade();
            canvas(
                move |bounds, _, cx| {
                    whole.set(bounds);
                    let width = f32::from(bounds.size.width);
                    if (cell.get() - width).abs() > 0.5 {
                        cell.set(width);
                        let _ = entity.update(cx, |_, cx| cx.notify());
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };
        // Narrow: a bar with the list's button, and the list as a drawer over the page.
        let bar = (!docked && !lesson).then(|| {
            let label = match (&self.session, &self.page) {
                _ if self.test_run.is_some() => "Test".to_owned(),
                (Some(_), _) => "Review".to_owned(),
                (None, Page::Today) => "Today".to_owned(),
                (None, Page::NewLesson) => "New lesson".to_owned(),
                (None, Page::Lesson(_) | Page::Course(_)) => {
                    self.lesson_index().map(|li| self.library.lessons[li].lesson.title.clone()).unwrap_or_default()
                }
                (None, Page::Explainer(_)) => "Explainer".to_owned(),
                (None, Page::Skill(_)) => "Skill".to_owned(),
            };
            div()
                .flex_none()
                .h(px(40.))
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .border_b_1()
                .border_color(c.border)
                .child(ui::Button::new("learn-list").icon("panel-left").ghost().selected(self.list_open).tooltip("Lessons").on_click(
                    cx.listener(|this, event: &ClickEvent, _, cx| {
                        // The press that just closed the drawer leaves it closed.
                        if ui::press::reopens_click("learn-list", event) {
                            return;
                        }
                        this.list_open = !this.list_open;
                        cx.notify();
                    }),
                ))
                .child(div().min_w_0().truncate().text_style(ui::Type::BodyStrong).child(label))
        });
        let root = div().id("learn").track_focus(&self.focus_handle).key_context(self.vim_context());
        let root = self.vim_listeners(root, cx);
        self.history_listeners(root, cx)
            // Escape in an embedded editor (`text_select::LeaveLearnBox`): focus back to the page.
            .on_action(cx.listener(|this, _: &super::text_select::LeaveLearnBox, window, cx| {
                this.focus(window, cx);
                cx.notify();
            }))
            .on_key_down(cx.listener(Self::key_down))
            // Selecting text (`text_select`): a press outside it clears it.
            .on_action(cx.listener(Self::copy_selection))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    if this.hints.take().is_some() {
                        cx.notify();
                    }
                    this.press_elsewhere(cx)
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| this.select_move(event, cx)))
            // A wheel turn, so its scroll's notify isn't taken for a change
            // (`derived::Derived::notified`); no update, no notify.
            .on_scroll_wheel({
                let wheel = self.derived.wheel.clone();
                move |_, window, _| {
                    wheel.set(true);
                    let wheel = wheel.clone();
                    window.on_next_frame(move |_, _| wheel.set(false));
                }
            })
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| this.select_up(cx)))
            .relative()
            .size_full()
            .flex()
            .bg(c.background)
            .text_color(c.foreground)
            .font_ui()
            .child(measure)
            .children(self.render_hints(cx))
            .when(docked, |d| d.child(self.render_sidebar(c, cx)))
            .child(div().flex_1().min_w_0().h_full().flex().flex_col().children(bar).child(div().flex_1().min_h_0().child(main)))
            .when(!docked && !lesson && self.list_open, |d| {
                d.child(
                    // It takes every press over it: a row's click mustn't
                    // also reach the page's row beneath (overlays take all input).
                    div()
                        .absolute()
                        .top(px(40.))
                        .left_0()
                        .bottom_0()
                        .occlude()
                        .shadow_lg()
                        .child(self.render_sidebar(c, cx))
                        .close_on_press_outside(
                            "learn-list",
                            cx.listener(|this, _, _, cx| {
                                this.list_open = false;
                                cx.notify();
                            }),
                        ),
                )
            })
            .into_any_element()
    }
}

/// A question's card fill: the surface lifted a touch toward the text, so
/// the card stands out from the pane it sits on (the two are the same
/// colour, and in Tokyo Night the border is darker than both: Macklin,
/// November 1, 2026, "the background of quizzes is standard bg").
pub(super) fn card_fill(c: ui::Colors) -> gpui_kit::Hsla {
    ui::mix(c.surface, c.foreground, 0.04)
}
