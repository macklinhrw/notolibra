//! A skill's page (docs/learn-course-design.md, sections 1, 3 and 7): one
//! page for everything about a skill, in the order it is worked through.
//! Until November 4, 2026 its study items were a separate page, which
//! repeated the title, the goal and the assignments.
//!
//! - **The header:** the skill's kind, title and framing (why it matters
//!   now, what to look for).
//! - **The summary:** the estimate with its range drawn against the pass
//!   and mastery marks (`ui::RangeMeter`), its standing in a sentence, and
//!   the next thing to do as the one primary button (write the prediction,
//!   open the next item, its practice, the check), with I know this and
//!   Ask the tutor.
//! - **What mastering it looks like**, then **Study** (`study_view`: items,
//!   predictions, practices), the **Check**, its **Assignments** by unit,
//!   and the **Evidence** newest first (once there is some).
//!
//! The map's card shows the same estimate and range, smaller (`lesson_view`).

use super::pane::{LearnPane, Page};
use super::render::{count, percent};
use super::study_view::{before_first, item_title, kind_icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use learn::history::OccasionKind;
use learn::library::LessonData;
use learn::measure::{Assist, PASS_BAR};
use learn::schedule::Scheduler;
use ui::ScrollableElement as _;
use ui::StyledExt as _;

const COLUMN: f32 = 720.;

/// A skill's standing, in words and a tone.
#[derive(Clone, Debug, PartialEq)]
pub struct Standing {
    pub label: &'static str,
    pub tone: ui::Tone,
    /// What it means, in a sentence.
    pub detail: String,
}

/// What a skill's measure says now.
pub fn standing(data: &LessonData, scheduler: &Scheduler, ai: usize, now: chrono::DateTime<chrono::Utc>) -> Standing {
    let m = data.measure(ai);
    let threshold = data.lesson.mastery_threshold;
    let held = data.held(ai);
    if data.is_mastered(scheduler, ai, now) {
        return Standing {
            label: "Mastered",
            tone: ui::Tone::Success,
            detail: format!("The low end is past {} and it has held a week.", percent(threshold)),
        };
    }
    if data.is_placed(ai) {
        let via = data.history(ai).into_iter().flat_map(|e| e.via).next();
        return Standing {
            label: "Placed",
            tone: ui::Tone::Accent,
            detail: match via {
                Some(v) => format!("It rests on credit from {v}: you start above it, and later work measures it."),
                None => "It rests on credit from harder skills: you start above it, and later work measures it.".to_owned(),
            },
        };
    }
    if data.is_skipped(ai) {
        return Standing {
            label: "Skipped",
            tone: ui::Tone::Neutral,
            detail: "You said you already know it; a short placement would measure it.".to_owned(),
        };
    }
    if !m.has_evidence() {
        return Standing {
            label: "No evidence yet",
            tone: ui::Tone::Neutral,
            detail: "Its check, an assignment or a conversation with the tutor measures it.".to_owned(),
        };
    }
    if m.reaches(threshold) {
        return Standing {
            label: "Passed",
            tone: ui::Tone::Success,
            detail: format!("Past the mastery bar; mastered once it has held a week ({} held).", percent(held)),
        };
    }
    if m.not_yet() {
        return Standing {
            label: "Not yet",
            tone: ui::Tone::Warning,
            detail: "Even the high end is under the pass bar: the evidence says it isn't there yet.".to_owned(),
        };
    }
    if m.needs_more_evidence(threshold) {
        return Standing {
            label: if m.passed() { "Passed · needs more evidence" } else { "Needs more evidence" },
            tone: ui::Tone::Accent,
            detail: "The answers so far can't tell whether it's mastered: its range spans the bar.".to_owned(),
        };
    }
    if m.passed() {
        return Standing {
            label: "Passed",
            tone: ui::Tone::Success,
            detail: "The low end is past the pass bar, so the suggestions move on.".to_owned(),
        };
    }
    Standing { label: "Learning", tone: ui::Tone::Accent, detail: "Under the pass bar for now.".to_owned() }
}

/// The meter of a skill's estimate against the pass and mastery bars.
pub fn meter(data: &LessonData, ai: usize, labels: bool) -> ui::RangeMeter {
    let m = data.measure(ai);
    let tone = if m.reaches(data.lesson.mastery_threshold) {
        ui::Tone::Success
    } else if m.not_yet() {
        ui::Tone::Warning
    } else {
        ui::Tone::Accent
    };
    ui::RangeMeter::new(m.estimate, m.low, m.high)
        .tone(tone)
        .mark(PASS_BAR, "pass")
        .mark(data.lesson.mastery_threshold, "mastery")
        .labels(labels)
}

fn assist_badge(assist: Assist) -> Option<&'static str> {
    match assist {
        Assist::Unaided => None,
        Assist::Hinted => Some("with hints"),
        Assist::PostExplanation => Some("after an explanation"),
    }
}

/// A wiki link's text as plain words: `[[Quiz Limits]] attempt 2` → `Quiz Limits attempt 2`.
fn plain(text: &str) -> String {
    text.replace("[[", "").replace("]]", "")
}

impl LearnPane {
    /// A skill's page (from its card, the course page, Today, a link).
    pub fn open_skill(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.find_atom(path).is_none() {
            return;
        }
        if !matches!(self.page, Page::Skill(_)) {
            self.skill_from = Some(self.page.clone());
        }
        self.keep_predictions(cx);
        self.start_study(path, cx);
        self.page = Page::Skill(path.to_owned());
        self.test_run = None;
        self.session = None;
        self.assignment_run = None;
        self.list_open = false;
        self.notice = None;
        self.focus(window, cx);
        cx.notify();
    }

    /// A skill's page with the keys on its content item `item`.
    pub fn open_skill_at(&mut self, path: &str, item: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.open_skill(path, window, cx);
        self.focus_item(item, cx);
    }

    /// Leaves a skill's page (predictions typed are kept).
    pub fn close_skill(&mut self, cx: &mut Context<Self>) {
        self.keep_predictions(cx);
        self.study = None;
        self.page = match self.skill_from.take() {
            Some(Page::Skill(_)) | None => {
                self.lesson_holding(self.page_path().unwrap_or_default().as_str()).map(Page::Course).unwrap_or(Page::Today)
            }
            Some(page) => page,
        };
        cx.notify();
    }

    /// The skill the page is about.
    fn page_path(&self) -> Option<String> {
        match &self.page {
            Page::Skill(path) => Some(path.clone()),
            _ => None,
        }
    }

    /// "I know this" on a skill: skipped, and a short placement offered.
    pub fn skip_skill(&mut self, path: &str, cx: &mut Context<Self>) {
        self.mark_known(path, cx);
        if self.find_atom(path).is_some_and(|(li, ai)| self.library.lessons[li].atoms[ai].kind == learn::atom::Kind::Skill) {
            self.notice = Some((
                "Skipped: the suggestions move past it. A short placement would measure it; ask the tutor for one from its page or card."
                    .into(),
                false,
            ));
        }
        cx.notify();
    }

    /// Asks the tutor for a short placement on a skill and what it builds on.
    pub fn ask_placement(&mut self, path: &str, cx: &mut Context<Self>) {
        self.ask_tutor_about(path, "its page, asking for a short placement on it and what it builds on (after I know this)", false, cx);
    }

    /// The skill page's keys: its study items' (`study_key`), then Q the
    /// check, T the tutor, Esc back.
    pub(super) fn skill_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(path) = self.page_path() else { return false };
        let Some((li, ai)) = self.find_atom(&path) else { return false };
        if self.study_key(key, window, cx) {
            return true;
        }
        match key {
            "escape" => self.close_skill(cx),
            "q" => {
                if let Some(t) = self.library.lessons[li].open_test_of(ai) {
                    let test = self.library.lessons[li].tests[t].path.clone();
                    self.keep_predictions(cx);
                    self.start_test(&test, window, cx);
                }
            }
            "t" => self.ask_tutor_about(&path, "its page in Learn", false, cx),
            _ => return false,
        }
        true
    }

    pub(super) fn render_skill(&self, path: &str, c: ui::Colors, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some((li, ai)) = self.find_atom(path) else {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    ui::EmptyState::new("This skill isn't in the lesson any more").icon("file-x").action(
                        ui::Button::new("learn-skill-gone").label("Back").on_click(cx.listener(|this, _, _, cx| this.close_skill(cx))),
                    ),
                )
                .into_any_element();
        };
        let data = &self.library.lessons[li];
        let atom = &data.atoms[ai];
        let width = (self.content_width() - 48.).min(COLUMN);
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
                ui::Button::new("learn-skill-back")
                    .icon("arrow-left")
                    .ghost()
                    .tooltip_with(ui::Tip::new("Back").detail("Your predictions are kept").shortcut("Esc"))
                    .on_click(cx.listener(|this, _, _, cx| this.close_skill(cx))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_style(ui::Type::Small)
                    .text_color(c.muted_foreground)
                    .child(data.lesson.title.clone()),
            )
            .child({
                let path = atom.path.clone();
                ui::Button::new("learn-skill-map").label("On the map").leading(ui::Icon::new("network")).ghost().on_click(cx.listener(
                    move |this, _, _, cx| {
                        let lesson = this.lesson_holding(&path);
                        if let Some(lesson) = lesson {
                            this.keep_predictions(cx);
                            this.study = None;
                            this.skill_from = None;
                            this.show_lesson(&lesson, cx);
                            this.select_atom(Some(path.clone()), cx);
                        }
                    },
                ))
            })
            .child({
                let path = atom.path.clone();
                ui::Button::new("learn-skill-note")
                    .icon("file-text")
                    .ghost()
                    .tooltip("The skill's note")
                    .on_click(cx.listener(move |this, _, _, cx| this.open_note(&path, cx)))
            });
        let eyebrow = ["SKILL".to_owned()]
            .into_iter()
            .chain(atom.bloom.map(|b| b.label().to_uppercase()))
            .chain(atom.knowledge.map(|k| k.id().to_uppercase()))
            .collect::<Vec<_>>()
            .join(" · ");
        let framing = self.study.as_ref().filter(|r| r.skill == atom.path).and_then(|r| r.framing.clone());
        let header = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_style(ui::Type::Caption).font_weight(FontWeight::SEMIBOLD).text_color(c.muted_foreground).child(eyebrow))
            .child(div().text_style(ui::Type::Display).child(atom.title.clone()))
            .when_some(framing, |d, f| {
                d.child(div().text_color(c.muted_foreground).child(self.markdown(format!("{}#framing", atom.path), &f, width, cx)))
            });
        let mut column =
            div().w_full().max_w(px(COLUMN)).flex().flex_col().gap(px(32.)).child(header).child(self.skill_summary(li, ai, c, cx));
        column = column.children(self.render_notice(c));
        if !atom.description.trim().is_empty() {
            column = column.child(super::assignment_view::section(
                "What mastering it looks like",
                String::new(),
                self.markdown(format!("{}#skill-description", atom.path), &atom.description, width, cx).into_any_element(),
                c,
            ));
        }
        column = column.children(self.study_section(li, ai, width, c, window, cx));
        column = column.child(self.check_section(li, ai, c, cx));
        // Its assignments, by unit (`skill_assignments`).
        if let Some(list) = self.skill_assignments(li, ai, c, cx) {
            column =
                column.child(super::assignment_view::section("Assignments", "Those that test this skill, by unit".to_owned(), list, c));
        }
        column = column.children(self.skill_history(li, ai, c, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(bar)
            .child(
                div()
                    .id("learn-skill")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(div().w_full().flex().justify_center().px_6().pt_6().pb_12().child(column)),
            )
            .into_any_element()
    }

    /// The summary card: the estimate, its range and standing, and what to
    /// do next.
    fn skill_summary(&self, li: usize, ai: usize, c: ui::Colors, cx: &mut Context<Self>) -> ui::Card {
        let now = chrono::Utc::now();
        let data = &self.library.lessons[li];
        let m = data.measure(ai);
        let state = standing(data, &self.scheduler, ai, now);
        let held = data.held(ai);
        let headline =
            if m.has_evidence() {
                div()
                    .flex()
                    .flex_wrap()
                    .items_baseline()
                    .gap_x_3()
                    .gap_y_1()
                    .child(div().text_style(ui::Type::Display).tabular_nums().child(percent(m.estimate)))
                    .child(
                        div().flex_1().min_w(px(160.)).text_style(ui::Type::Small).text_color(c.muted_foreground).tabular_nums().child(
                            format!("likely {}–{} · {} answers' worth", percent(m.low), percent(m.high), (m.items * 10.).round() / 10.),
                        ),
                    )
            } else {
                div().flex_1().text_style(ui::Type::Title).child("Not measured yet")
            };
        let top = div()
            .flex()
            .items_start()
            .gap_3()
            .child(div().flex_1().min_w_0().child(headline))
            .child(div().flex_none().pt_1().child(ui::Badge::new(state.label).tone(state.tone)));
        let detail = if held > 0.005 && !data.is_mastered(&self.scheduler, ai, now) {
            format!("{} Held {} of a week so far.", state.detail, percent(held))
        } else {
            state.detail.clone()
        };
        ui::Card::new()
            .w_full()
            .bg(super::render::card_fill(c))
            .px_5()
            .py_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(top)
            .when(m.has_evidence(), |d| d.child(meter(data, ai, true)))
            .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(detail))
            .child(div().pt_1().child(self.skill_actions(li, ai, c, cx)))
    }

    /// The next thing to do as the primary button (the prediction before
    /// the next item, the next item, its practice, the check), then I know
    /// this and Ask the tutor.
    pub(super) fn skill_actions(&self, li: usize, ai: usize, c: ui::Colors, cx: &mut Context<Self>) -> Div {
        let now = chrono::Utc::now();
        let data = &self.library.lessons[li];
        let atom = &data.atoms[ai];
        let mut row = div().flex().flex_wrap().items_center().gap_2();
        let practice = data.practice_now(ai);
        let next = data.next_content(ai);
        let test = data.open_test_of(ai);
        let mut primary_is_check = false;
        if let Some(t) = practice {
            let path = data.tests[t].path.clone();
            let started = data.tests[t].status == learn::test_atom::Status::Started;
            row = row.child(
                ui::Button::new("learn-skill-next")
                    .label(if started { "Continue the practice" } else { "Practice what you studied" })
                    .leading(ui::Icon::new("pencil-line"))
                    .primary()
                    .tooltip_with(ui::Tip::new(format!("{} · about {} min", data.tests[t].title, data.tests[t].minutes())).shortcut("P"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.keep_predictions(cx);
                        this.start_test(&path, window, cx);
                    })),
            );
        } else if let Some(i) = next {
            let item = &atom.content[i];
            let unwritten = before_first(atom.knowledge)
                && item.before.is_some()
                && self.study.as_ref().is_some_and(|r| r.before.iter().any(|(k, e, _)| *k == i && e.read(cx).text().trim().is_empty()));
            let button = if unwritten {
                ui::Button::new("learn-skill-next")
                    .label("Write your prediction")
                    .leading(ui::Icon::new("lightbulb"))
                    .tooltip_with(ui::Tip::new("Before the next item: what you think, even a guess"))
                    .on_click(cx.listener(move |this, _, window, cx| this.focus_prediction(i, window, cx)))
            } else {
                let started = (0..atom.content.len()).any(|k| data.is_studied(ai, k));
                ui::Button::new("learn-skill-next")
                    .label(format!("{} {}", if started { "Continue:" } else { "Start:" }, item_title(item)))
                    .leading(ui::Icon::new(kind_icon(item.kind)))
                    .tooltip_with(ui::Tip::new(item.label()).detail("Mark it done below once you've studied it").shortcut("Return"))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_content(i, cx)))
            };
            row = row.child(button.primary());
        } else if let Some(t) = test {
            primary_is_check = true;
            let path = data.tests[t].path.clone();
            let started = data.tests[t].status == learn::test_atom::Status::Started;
            let label = if started {
                "Continue the check"
            } else if data.tests[t].recheck {
                "Take the re-check"
            } else if data.tests[t].kind == learn::test_atom::TestKind::Placement {
                "Take the placement"
            } else {
                "Take the check"
            };
            row = row.child(
                ui::Button::new("learn-skill-next")
                    .label(label)
                    .leading(ui::Icon::new("clipboard-check"))
                    .primary()
                    .tooltip_with(ui::Tip::new(format!("{} · about {} min", data.tests[t].title, data.tests[t].minutes())).shortcut("Q"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.keep_predictions(cx);
                        this.start_test(&path, window, cx);
                    })),
            );
        }
        // Testing out: the check, before studying is finished.
        if let (Some(t), false) = (test, primary_is_check) {
            let path = data.tests[t].path.clone();
            row = row.child(
                ui::Button::new("learn-skill-test-out")
                    .label("Take the check")
                    .outline()
                    .tooltip_with(
                        ui::Tip::new(format!("{} · about {} min", data.tests[t].title, data.tests[t].minutes()))
                            .detail("Now, to test out of studying")
                            .shortcut("Q"),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.keep_predictions(cx);
                        this.start_test(&path, window, cx);
                    })),
            );
        }
        let path = atom.path.clone();
        if !data.is_mastered(&self.scheduler, ai, now) && !data.is_skipped(ai) {
            let known = path.clone();
            row = row.child(
                ui::Button::new("learn-skill-known")
                    .label("I know this")
                    .ghost()
                    .tooltip("Skip it: the suggestions move past it (no evidence is added); a short placement can measure it")
                    .on_click(cx.listener(move |this, _, _, cx| this.skip_skill(&known, cx))),
            );
        }
        if data.is_skipped(ai) {
            let ask = path.clone();
            row = row.child(
                ui::Button::new("learn-skill-placement")
                    .label("Ask for a short placement")
                    .leading(ui::Icon::new("compass"))
                    .ghost()
                    .on_click(cx.listener(move |this, _, _, cx| this.ask_placement(&ask, cx))),
            );
        }
        let ask = path.clone();
        row = row.child(
            ui::Button::new("learn-skill-ask")
                .label("Ask the tutor")
                .leading(ui::Icon::new("message-circle-question-mark"))
                .ghost()
                .tooltip_with(ui::Tip::new("Talk it through with the lesson's tutor").shortcut("T"))
                .on_click(cx.listener(move |this, _, _, cx| this.ask_tutor_about(&ask, "its page in Learn", false, cx))),
        );
        let _ = c;
        row
    }

    /// Its evidence by occasion, newest first.
    /// None before there is any: the summary says so.
    fn skill_history(&self, li: usize, ai: usize, c: ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let data = &self.library.lessons[li];
        let entries = data.history(ai);
        if entries.is_empty() {
            return None;
        }
        let counted = entries.iter().filter(|e| e.fraction > 0.).count();
        let mut list = div().flex().flex_col();
        for (k, e) in entries.iter().enumerate() {
            let date = e.occasion.when.map(|w| w.with_timezone(&chrono::Local).format("%b %-d").to_string()).unwrap_or_default();
            let (inside, tone) = if e.fraction >= 0.999 {
                ("in the measure".to_owned(), c.foreground)
            } else if e.fraction > 0.001 {
                (format!("{} in the measure", percent(e.fraction)), c.foreground)
            } else {
                ("history".to_owned(), c.muted_foreground)
            };
            let grade = match e.grade {
                Some(g) => percent(g),
                None => "credit".to_owned(),
            };
            let grade_color = match e.grade {
                Some(g) if g >= 0.75 => c.success,
                Some(g) if g < 0.5 => c.danger,
                Some(_) => c.warning,
                None => c.muted_foreground,
            };
            let mut meta = vec![format!("{} answers' worth", (e.items * 10.).round() / 10.), inside];
            if !e.via.is_empty() {
                meta.push(format!("credit via {}", e.via.join(", ")));
            }
            if let Some(assist) = assist_badge(e.assist) {
                meta.push(assist.to_owned());
            }
            let kind = e.occasion.kind;
            let path = e.occasion.path.clone();
            let mut row = div()
                .id(("learn-skill-evidence", k))
                .flex()
                .flex_col()
                .gap_1()
                .px_3()
                .py_2p5()
                .rounded(ui::radius::MD)
                .cursor_pointer()
                .hover(|s| s.bg(c.list_hover))
                .when(e.fraction <= 0.001, |d| d.opacity(0.7))
                .on_click(cx.listener(move |this, _, window, cx| match kind {
                    OccasionKind::Test(_) => this.start_test(&path, window, cx),
                    OccasionKind::Attempt { .. } => this.open_assignment(&path, window, cx),
                    OccasionKind::Conversation(_) => this.open_note(&path, cx),
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .flex_none()
                                .w(px(52.))
                                .text_style(ui::Type::Caption)
                                .text_color(c.muted_foreground)
                                .tabular_nums()
                                .child(date),
                        )
                        .child(div().flex_1().min_w_0().text_style(ui::Type::Body).child(plain(&e.occasion.title)))
                        .child(div().flex_none().text_style(ui::Type::BodyStrong).tabular_nums().text_color(grade_color).child(grade)),
                )
                .child(div().pl(px(64.)).text_style(ui::Type::Caption).text_color(tone).child(meta.join(" · ")));
            if e.unaided_success && !e.help_before.is_empty() {
                let help: Vec<String> = e
                    .help_before
                    .iter()
                    .map(|h| if h.text.is_empty() { h.label.clone() } else { format!("{}: {}", h.label, h.text) })
                    .collect();
                row = row.child(
                    div()
                        .pl(px(64.))
                        .flex()
                        .items_start()
                        .gap_1p5()
                        .text_style(ui::Type::Caption)
                        .text_color(c.muted_foreground)
                        .child(div().pt(px(1.)).child(ui::Icon::new("hand-helping").size(ui::IconSize::Xs).color(c.muted_foreground)))
                        .child(div().flex_1().min_w_0().child(format!("Unaided, after: {}", help.join("; ")))),
                );
            }
            list = list.child(row);
        }
        Some(
            super::assignment_view::section(
                "Evidence",
                format!("{} · {counted} in the estimate, newest first", count(entries.len(), "occasion", "occasions")),
                list.into_any_element(),
                c,
            )
            .into_any_element(),
        )
    }

    // ---------- verification runs ----------

    /// The skill page shown: (its title, its standing, its history's length).
    pub fn skill_for_test(&self) -> Option<(String, String, usize)> {
        let Page::Skill(path) = &self.page else { return None };
        let (li, ai) = self.find_atom(path)?;
        let data = &self.library.lessons[li];
        Some((
            data.atoms[ai].title.clone(),
            standing(data, &self.scheduler, ai, chrono::Utc::now()).label.to_owned(),
            data.history(ai).len(),
        ))
    }
}
