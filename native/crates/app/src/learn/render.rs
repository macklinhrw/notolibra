//! The Learn pane's layout, as the chat's: the lesson list docked on the
//! left (Today, then each lesson with how far it is), the page beside it.

use super::pane::{DOCK_WIDTH, LearnPane, MINUTES, Page};
use crate::chat::markdown::{MarkdownElement, MessageDoc, chat_metrics};

/// Learn's reading size: 15.5 px text on 28 px lines (chat's is 14 on 22.4),
/// so a fraction in a line doesn't touch the lines around it.
fn learn_metrics() -> crate::editor::layout::Metrics {
    crate::editor::layout::Metrics { font_size: px(15.5), line_height: px(28.), code_font_size: px(13.5), code_line_height: px(22.), ..chat_metrics() }
}

/// A node's card: smaller text than a page's, for a few lines beside the graph.
fn card_metrics() -> crate::editor::layout::Metrics {
    crate::editor::layout::Metrics { font_size: px(14.), line_height: px(22.), code_font_size: px(12.5), code_line_height: px(19.), ..chat_metrics() }
}
use learn::library::{Item, Queued};
use std::cell::RefCell;
use std::rc::Rc;
use ui::press::PressOutside as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use learn::atom::Kind;
use learn::schedule::{Rating, short_interval};
use ui::ScrollableElement as _;
use ui::StyledExt as _;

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
        let lesson = matches!(self.page, Page::Lesson(_) | Page::Explainer(_)) && self.session.is_none() && self.test_run.is_none();
        if width >= DOCK_WIDTH && !lesson { width - LIST_WIDTH } else { width }
    }

    fn render_sidebar(&self, c: ui::Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let now = chrono::Utc::now();
        let due_all = self.library.queue(&self.scheduler, now, None).len();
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
            let progress = data.progress(&self.scheduler, now);
            let due = self.library.queue(&self.scheduler, now, Some(index)).len();
            let description = if progress.total == 0 { data.lesson.status.label().to_owned() } else { format!("{} of {} mastered", progress.mastered, progress.total) };
            let path = data.lesson.path.clone();
            let selected = (self.page == Page::Dashboard(path.clone()) || self.page == Page::Lesson(path.clone())) && self.session.is_none();
            list = list.child(
                ui::ListItem::new(("learn-lesson", index), data.lesson.title.clone())
                    .icon("graduation-cap")
                    .description(description)
                    .selected(selected)
                    .when(due > 0, |item| item.trailing(ui::Badge::count(due.to_string())))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.session = None;
                        this.show_dashboard(&path, cx);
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
                    .child(ui::Button::new("learn-new-lesson").icon("plus").ghost().tooltip("New lesson").on_click(cx.listener(|this, _, window, cx| this.start_new_lesson(window, cx)))),
            )
            .child(list)
    }

    pub(super) fn render_notice(&self, c: ui::Colors) -> Option<AnyElement> {
        let (text, error) = self.notice.clone()?;
        Some(div().text_style(ui::Type::Small).text_color(if error { c.danger } else { c.muted_foreground }).child(text).into_any_element())
    }

    fn render_today(&self, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let now = chrono::Utc::now();
        let queue = self.library.queue(&self.scheduler, now, None);
        let memories: Vec<&Queued> = queue.iter().filter(|q| matches!(q.item, Item::Memory(_))).collect();
        let tests: Vec<&Queued> = queue.iter().filter(|q| matches!(q.item, Item::Test(_))).collect();
        let skills: Vec<&Queued> = queue.iter().filter(|q| matches!(q.item, Item::Skill(_))).collect();
        let mut parts = Vec::new();
        if !tests.is_empty() {
            parts.push(count(tests.len(), "test to take", "tests to take"));
        }
        if !memories.is_empty() {
            parts.push(count(memories.len(), "memory to recall", "memories to recall"));
        }
        if !skills.is_empty() {
            parts.push(count(skills.len(), "skill to learn", "skills to learn"));
        }
        let summary = if parts.is_empty() { "Nothing due.".to_owned() } else { format!("{}.", parts.join(", ")) };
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
        let heading = |text: &str| div().pt_2().pb_1().px_2().text_style(ui::Type::Caption).text_color(c.muted_foreground).child(text.to_owned());
        if !tests.is_empty() {
            let mut rows = div().flex().flex_col().gap_px().child(heading("Tests"));
            for (index, q) in tests.iter().enumerate() {
                let Item::Test(ti) = q.item else { continue };
                let data = &self.library.lessons[q.lesson];
                let test = &data.tests[ti];
                let path = test.path.clone();
                let detail = format!("{} · {}", test.kind.label(), count(test.questions.len(), "question", "questions"));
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
                let detail = if q.new { "New".to_owned() } else { format!("{} recall", percent(self.scheduler.retrievability(&atom.memory, now))) };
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
            .child(ui::SectionHeader::new("New lesson").page().description("Say what you want to learn. The lesson is made from your goal, and is saved in the Learning folder once you start it."))
            .child(ui::Field::new("Goal").control(ui::TextArea::new(&draft.goal)))
            .child(
                ui::Field::new("Time a day").help("Sets how many new atoms a day the lesson opens; change it in the lesson's note.").control(
                    ui::Segmented::new("learn-minutes")
                        .full_width()
                        .segments(MINUTES.iter().map(|(_, label)| ui::Segment::new(*label)))
                        .selected(draft.minutes)
                        .on_change(cx.listener(|this, index: &usize, _, cx| this.set_minutes(*index, cx))),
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
                    ui::Button::new("learn-create").label(if naming { "Naming the lesson…" } else { "Start lesson" }).primary().disabled(naming).on_click(cx.listener(|this, _, _, cx| this.create_lesson(cx)))
                })
                .child(ui::Button::new("learn-cancel").label("Cancel").ghost().on_click(cx.listener(|this, _, _, cx| this.cancel_new_lesson(cx)))),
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
        // Keyed by the text too, so a note edited meanwhile is drawn anew.
        let key = format!("{key}\u{0}{text}");
        let mut docs = self.docs.borrow_mut();
        if docs.len() > 64 && !docs.contains_key(&key) {
            docs.clear();
        }
        let doc = docs.entry(key).or_insert_with(|| Rc::new(RefCell::new(MessageDoc::new(text, false)))).clone();
        drop(docs);
        let theme = self.theme.borrow_mut().get_or_insert_with(|| Rc::new(crate::editor::theme::Theme::current(cx))).clone();
        MarkdownElement::new(doc, theme, metrics, px(width.max(120.)))
    }

    fn render_review(&self, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let Some(session) = &self.session else { return div().into_any_element() };
        let now = chrono::Utc::now();
        let total = session.items.len();
        let bar = div()
            .flex_none()
            .h(px(40.))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(c.border)
            .child(ui::Button::new("learn-end-review").icon("arrow-left").ghost().tooltip("End review · Esc").on_click(cx.listener(|this, _, _, cx| this.end_session(cx))))
            .child(div().flex_1().text_style(ui::Type::Small).text_color(c.muted_foreground).child(format!("Review · {} of {total}", (session.index + 1).min(total))))
            .children(self.current().map(|(li, ai)| {
                let (path, revealed) = (self.library.lessons[li].atoms[ai].path.clone(), session.revealed);
                ui::Button::new("learn-review-ask-tutor")
                    .label("Ask the tutor")
                    .leading(ui::Icon::new("message-circle-question-mark"))
                    .ghost()
                    .tooltip("Talk this memory through with the lesson's tutor")
                    .on_click(cx.listener(move |this, _, _, cx| this.ask_tutor_about(&path, if revealed { "the review screen, answer shown" } else { "the review screen, while recalling it" }, revealed, cx)))
            }));
        let content: AnyElement = match self.current() {
            None => ui::EmptyState::new("Review done")
                .icon("circle-check")
                .description(match session.reviewed {
                    1 => "You reviewed one atom.".to_owned(),
                    n => format!("You reviewed {n} atoms."),
                })
                .action(ui::Button::new("learn-review-back").label("Done").primary().on_click(cx.listener(|this, _, _, cx| this.end_session(cx))))
                .into_any_element(),
            Some((li, ai)) => {
                let data = &self.library.lessons[li];
                let atom = &data.atoms[ai];
                let memory = atom.kind == Kind::Memory;
                let answering = !memory || session.revealed;
                let mut card = ui::Card::new()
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
                            .when(atom.memory.is_new(), |d| d.child(ui::Badge::new("New").tone(ui::Tone::Accent))),
                    )
                    .child(div().text_style(ui::Type::Heading).child(atom.title.clone()));
                // Sessions hold memories only: skills are measured by tests.
                let width = (self.content_width() - 48. - 48.).min(640. - 48.);
                let question = if atom.question.is_empty() { "This memory has no question yet: write one under ## Question in its note.".to_owned() } else { atom.question.clone() };
                card = card.child(self.markdown(format!("{}#question", atom.path), &question, width, cx));
                if session.revealed {
                    let answer = if atom.answer.is_empty() { "(No answer written yet.)".to_owned() } else { atom.answer.clone() };
                    card = card.child(ui::separator(cx)).child(self.markdown(format!("{}#answer", atom.path), &answer, width, cx));
                }
                let actions = if answering {
                    let waits = self.scheduler.preview(&atom.memory, now).ok();
                    let mut row = div().flex().flex_wrap().gap_2();
                    for (index, rating) in Rating::ALL.into_iter().enumerate() {
                        let wait = waits.as_ref().map(|w| short_interval(w[index].1)).unwrap_or_default();
                        let button = ui::Button::new(("learn-rate", index)).label(format!("{} · {wait}", rating.label())).shortcut((index + 1).to_string());
                        let button = if rating == Rating::Good { button.primary() } else { button.outline() };
                        row = row.child(button.on_click(cx.listener(move |this, _, _, cx| this.rate(rating, cx))));
                    }
                    row.into_any_element()
                } else {
                    ui::Button::new("learn-reveal").label("Show answer").primary().shortcut("Space").on_click(cx.listener(|this, _, _, cx| this.reveal(cx))).into_any_element()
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
        if event.keystroke.modifiers.modified() {
            return;
        }
        let key = event.keystroke.key.as_str();
        if let Some(run) = &self.test_run {
            // Typing in one of the test's editors: keys are the editor's, Escape leaves it.
            if self.test_editor_focused(window, cx) {
                if key == "escape" {
                    self.focus(window, cx);
                    cx.stop_propagation();
                }
                return;
            }
            let (finished, results) = (run.grades.is_some(), run.results);
            let last = self.test_now().is_some_and(|(_, _, t)| run.index + 1 >= t.questions.len());
            match key {
                "escape" => self.end_test(cx),
                "enter" if results => self.end_test(cx),
                "enter" if last && finished => self.show_results(cx),
                "enter" if last => self.finish_test(window, cx),
                "enter" | "right" => self.step_question(1, window, cx),
                "left" => self.step_question(-1, window, cx),
                digit if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() && digit != "0" && !finished => self.choose(digit.parse::<usize>().unwrap_or(1) - 1, cx),
                _ => return,
            }
            cx.stop_propagation();
            return;
        }
        // Escape closes the reading settings and a floating outline first.
        if key == "escape" && matches!(self.page, Page::Explainer(_)) && (self.reading_settings_open || (self.outline_open && self.width.get() < super::explainer::reading::OUTLINE_DOCK)) {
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
        match key {
            "escape" => self.end_session(cx),
            "space" | "enter" if memory == Some(true) && !session.revealed => self.reveal(cx),
            key @ ("1" | "2" | "3" | "4") if answering => {
                let rating = Rating::ALL[key.parse::<usize>().unwrap_or(1) - 1];
                self.rate(rating, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for LearnPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        if self.tutor_open {
            self.ensure_tutor_view(window, cx);
        }
        // An explainer left behind: its figures' engine goes with it.
        if !matches!(self.page, Page::Explainer(_)) && self.explainer.is_some() {
            self.save_reading();
            self.explainer = None;
        }
        let main: AnyElement = if self.test_run.is_some() {
            self.render_test(c, window, cx)
        } else if self.session.is_some() {
            self.render_review(c, cx)
        } else {
            match self.page.clone() {
                Page::Today => div().id("learn-today-page").size_full().overflow_y_scrollbar().px_6().py_5().child(self.render_today(c, cx)).into_any_element(),
                Page::NewLesson => div().id("learn-new-page").size_full().overflow_y_scrollbar().px_6().py_5().child(self.render_new_lesson(c, cx)).into_any_element(),
                Page::Lesson(_) => match self.lesson_index() {
                    Some(li) => self.render_lesson(li, c, cx),
                    None => div().into_any_element(),
                },
                Page::Dashboard(_) => match self.lesson_index() {
                    Some(li) => self.render_dashboard(li, c, cx),
                    None => div().into_any_element(),
                },
                Page::Explainer(_) => self.render_explainer(c, window, cx),
            }
        };
        // A lesson, a review or a test takes the whole pane: no list, no top bar
        // (a lesson's bar floats at the bottom; a review's and a test's have a back arrow).
        let lesson = matches!(self.page, Page::Lesson(_) | Page::Explainer(_)) || self.session.is_some() || self.test_run.is_some();
        let docked = self.width.get() >= DOCK_WIDTH && !lesson;
        let measure = {
            let cell = self.width.clone();
            let entity = cx.entity().downgrade();
            canvas(
                move |bounds, _, cx| {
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
                (None, Page::Lesson(_) | Page::Dashboard(_)) => self.lesson_index().map(|li| self.library.lessons[li].lesson.title.clone()).unwrap_or_default(),
                (None, Page::Explainer(_)) => "Explainer".to_owned(),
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
                .child(ui::Button::new("learn-list").icon("panel-left").ghost().selected(self.list_open).tooltip("Lessons").on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                    // The press that just closed the drawer leaves it closed.
                    if ui::press::reopens_click("learn-list", event) {
                        return;
                    }
                    this.list_open = !this.list_open;
                    cx.notify();
                })))
                .child(div().min_w_0().truncate().text_style(ui::Type::BodyStrong).child(label))
        });
        div()
            .id("learn")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::key_down))
            .relative()
            .size_full()
            .flex()
            .bg(c.background)
            .text_color(c.foreground)
            .font_ui()
            .child(measure)
            .when(docked, |d| d.child(self.render_sidebar(c, cx)))
            .child(div().flex_1().min_w_0().h_full().flex().flex_col().children(bar).child(div().flex_1().min_h_0().child(main)))
            .when(!docked && !lesson && self.list_open, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(40.))
                        .left_0()
                        .bottom_0()
                        .shadow_lg()
                        .child(self.render_sidebar(c, cx))
                        .close_on_press_outside("learn-list", cx.listener(|this, _, _, cx| {
                            this.list_open = false;
                            cx.notify();
                        })),
                )
            })
    }
}
