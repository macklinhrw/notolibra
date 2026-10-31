//! A lesson's dashboard (docs/learn-dashboard.md): the page a lesson opens
//! on, beside the lesson list. One calm column:
//!
//! - **The header:** the lesson's title and goal, one bar of its atoms
//!   (mastered, learning, ready, locked), and Map (the graph), Tutor and
//!   the lesson's note.
//! - **The next step:** one card with the page's only primary action, for
//!   the skill being worked on (continue or read its explainer, take its
//!   quiz), else the memory review.
//! - **Skills:** the one being worked on, the one worked on last, and the
//!   next.
//! - **Explainers:** the lesson's explainers in its order, with how far
//!   each has been read, five a page.
//! - **Memory:** what's due today (as the map's Review), what comes back
//!   this week, how many are mastered, and those missed last time.

use super::pane::LearnPane;
use super::render::{count, percent};
use chrono::{DateTime, Utc};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use learn::atom::Kind;
use learn::explainer::reading::{Progress, Status};
use learn::library::{Item, LessonData};
use learn::schedule::short_interval;
use learn::test_atom;
use ui::ScrollableElement as _;
use ui::StyledExt as _;

/// The page's column.
const COLUMN: f32 = 760.;
/// Explainers shown a page.
pub const PER_PAGE: usize = 5;

/// One explainer in the lesson, as the dashboard lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct ExplainerRow {
    pub path: String,
    pub title: String,
    /// The skill it teaches.
    pub skill: Option<usize>,
    pub status: Status,
    /// Seconds still to read (its whole time when not started).
    pub seconds_left: f32,
    /// How far, 0 to 1 (1 once read or skimmed).
    pub fraction: f32,
}

/// What the next-step card offers.
enum Next {
    Read { skill: usize, page: String, started: bool },
    Quiz { test: String, started: bool },
    Waiting,
    NewQuiz,
    Later(String),
    Review(usize),
    Making,
    Done,
}

impl LearnPane {
    fn reading_record(&self, page: &str) -> Progress {
        let mut record = self.reading_records.get(page).cloned().unwrap_or_default();
        if record.estimate <= 0. {
            record.estimate = self.reading_estimates.get(page).copied().unwrap_or(0.);
        }
        record
    }

    /// The lesson's explainers: its skills', in its order, then any other
    /// page in its `Content` folder.
    pub fn explainer_rows(&self, data: &LessonData) -> Vec<ExplainerRow> {
        let mut rows: Vec<ExplainerRow> = Vec::new();
        let add = |path: String, title: String, skill: Option<usize>, rows: &mut Vec<ExplainerRow>| {
            if rows.iter().any(|r| r.path == path) {
                return;
            }
            let record = self.reading_record(&path);
            let status = record.status();
            let fraction = match status {
                Status::Read | Status::Skimmed => 1.,
                Status::Reading(f) => f,
                Status::NotStarted => 0.,
            };
            rows.push(ExplainerRow { path, title, skill, status, seconds_left: record.seconds_left(), fraction });
        };
        for ai in data.skill_order() {
            if let Some(page) = data.explainer_of(ai) {
                add(page, data.atoms[ai].title.clone(), Some(ai), &mut rows);
            }
        }
        let content = data.lesson.path.rsplit_once('/').map(|(folder, _)| format!("{}/", learn::content_folder(folder)));
        for page in &data.pages {
            if content.as_ref().is_some_and(|c| page.starts_with(c.as_str())) {
                let name = page.rsplit('/').next().unwrap_or(page);
                let title = name.strip_suffix(".html").or_else(|| name.strip_suffix(".htm")).unwrap_or(name).to_owned();
                add(page.clone(), title, None, &mut rows);
            }
        }
        rows
    }

    /// When each skill's explainer was last read.
    fn read_times(&self, data: &LessonData) -> impl Fn(usize) -> Option<DateTime<Utc>> + '_ {
        let pages: Vec<Option<String>> = (0..data.atoms.len()).map(|i| data.explainer_of(i)).collect();
        move |i| {
            let page = pages.get(i)?.as_ref()?;
            let last = self.reading_records.get(page)?.last?;
            DateTime::<Utc>::from_timestamp_millis(last as i64)
        }
    }

    /// The explainers' page shown, for the lesson: the one asked for, else
    /// the page holding the explainer being worked on.
    fn explainer_page(&self, data: &LessonData, rows: &[ExplainerRow], current: Option<usize>) -> usize {
        let pages = rows.len().div_ceil(PER_PAGE).max(1);
        match &self.explainer_list_page {
            Some((lesson, page)) if *lesson == data.lesson.path => (*page).min(pages - 1),
            _ => current.and_then(|c| rows.iter().position(|r| r.skill == Some(c))).map_or(0, |i| i / PER_PAGE),
        }
    }

    pub fn set_explainer_page(&mut self, page: usize, cx: &mut Context<Self>) {
        if let Some(lesson) = self.page_lesson().cloned() {
            self.explainer_list_page = Some((lesson, page));
            cx.notify();
        }
    }

    /// An explainer from the dashboard: drawn in Learn when it's in the
    /// format, else in the app's browser.
    pub fn open_explainer_page(&mut self, page: &str, cx: &mut Context<Self>) {
        let native = self.vault.as_ref().is_some_and(|vault| std::fs::read_to_string(vault.join(page)).is_ok_and(|html| learn::explainer::uses_format(&html)));
        if native {
            self.open_native_explainer(page, cx);
        } else {
            cx.emit(super::pane::LearnEvent::OpenFile(page.to_owned()));
        }
    }

    /// A skill's row: its card on the map.
    pub fn show_on_map(&mut self, atom: &str, cx: &mut Context<Self>) {
        let Some(lesson) = self.page_lesson().cloned() else { return };
        self.show_lesson(&lesson, cx);
        self.select_atom(Some(atom.to_owned()), cx);
    }

    fn next_step(&self, li: usize, rows: &[ExplainerRow], due: usize, now: DateTime<Utc>) -> (Option<usize>, Next) {
        let data = &self.library.lessons[li];
        if data.atoms.is_empty() {
            return (None, Next::Making);
        }
        let Some(ai) = data.current_skill(&self.scheduler, now) else {
            return (None, if due > 0 { Next::Review(due) } else { Next::Done });
        };
        let row = rows.iter().find(|r| r.skill == Some(ai));
        let read = row.is_some_and(|r| matches!(r.status, Status::Read | Status::Skimmed));
        let next = if let Some(row) = row.filter(|_| !read && data.atoms[ai].memory.is_new()) {
            Next::Read { skill: ai, page: row.path.clone(), started: !matches!(row.status, Status::NotStarted) }
        } else if let Some(t) = data.open_test_of(ai).filter(|&t| data.is_test_ready(&self.scheduler, t, now)) {
            Next::Quiz { test: data.tests[t].path.clone(), started: data.tests[t].status == test_atom::Status::Started }
        } else if data.grading_test_of(ai).is_some() {
            Next::Waiting
        } else if let Some(row) = row.filter(|_| !read) {
            Next::Read { skill: ai, page: row.path.clone(), started: !matches!(row.status, Status::NotStarted) }
        } else if let Some(due_at) = data.atoms[ai].memory.due.filter(|d| *d > now) {
            Next::Later(format!("Its next quiz is in {}", short_interval(due_at - now)))
        } else {
            Next::NewQuiz
        };
        (Some(ai), next)
    }

    pub(super) fn render_dashboard(&self, li: usize, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let now = Utc::now();
        let data = &self.library.lessons[li];
        let queue = self.library.queue(&self.scheduler, now, Some(li));
        let memories_today: Vec<_> = queue.iter().filter(|q| matches!(q.item, Item::Memory(_))).collect();
        let due = memories_today.len();
        let rows = self.explainer_rows(data);
        let (current, next) = self.next_step(li, &rows, due, now);
        let lesson_path = data.lesson.path.clone();

        // ---------- the header ----------
        let progress = data.progress(&self.scheduler, now);
        let locked = (0..data.atoms.len()).filter(|&i| data.atoms[i].memory.is_new() && !data.is_unlocked(&self.scheduler, i, now)).count();
        let ready = data.atoms.iter().filter(|a| a.memory.is_new()).count().saturating_sub(locked);
        let total = progress.total.max(1) as f32;
        let segment = |n: usize, color: Hsla| (n > 0).then(|| div().h_full().w(relative(n as f32 / total)).bg(color));
        let bar = div()
            .id("learn-dash-atoms")
            .w_full()
            .h(px(6.))
            .rounded_full()
            .overflow_hidden()
            .flex()
            .gap(px(2.))
            .bg(c.foreground.opacity(0.08))
            .children(segment(progress.mastered, c.success))
            .children(segment(progress.learning, c.accent))
            .children(segment(ready, c.accent.opacity(0.35)));
        let key = |color: Hsla, text: String| div().flex().items_center().gap_1p5().child(div().size(px(7.)).rounded_full().bg(color)).child(text);
        let tally = div()
            .flex()
            .flex_wrap()
            .gap_x_4()
            .gap_y_1()
            .text_style(ui::Type::Small)
            .text_color(c.muted_foreground)
            .child(div().text_color(c.foreground).font_weight(FontWeight::MEDIUM).child(format!("{} of {} mastered", progress.mastered, progress.total)))
            .when(progress.learning > 0, |d| d.child(key(c.accent, format!("{} learning", progress.learning))))
            .when(ready > 0, |d| d.child(key(c.accent.opacity(0.35), format!("{ready} ready to start"))))
            .when(locked > 0, |d| d.child(key(c.foreground.opacity(0.16), format!("{locked} locked"))));
        let note_path = lesson_path.clone();
        let map_path = lesson_path.clone();
        let header = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap_4()
                    .child(div().min_w_0().flex().flex_col().gap_1().child(div().text_style(ui::Type::Display).line_clamp(2).child(data.lesson.title.clone())).when(!data.lesson.goal.is_empty(), |d| {
                        d.child(div().text_style(ui::Type::Body).text_color(c.muted_foreground).line_clamp(2).child(data.lesson.goal.trim().to_owned()))
                    }))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(ui::Button::new("learn-dash-map").label("Map").leading(ui::Icon::new("network")).outline().tooltip("The lesson's graph").on_click(cx.listener(move |this, _, _, cx| this.show_lesson(&map_path, cx))))
                            .child(ui::Button::new("learn-dash-tutor").label("Tutor").leading(ui::Icon::new("messages-square")).ghost().tooltip("The lesson's tutor, in a pane beside").on_click(cx.listener(|this, _, _, cx| this.open_tutor_pane(cx))))
                            .child(ui::Button::new("learn-dash-note").icon("file-text").ghost().tooltip("The lesson's note").on_click(cx.listener(move |this, _, _, cx| this.open_note(&note_path, cx)))),
                    ),
            )
            .when(progress.total > 0, |d| d.child(div().flex().flex_col().gap_2().child(bar).child(tally)));

        // ---------- the next step ----------
        let step = self.render_next(li, current, next, &rows, due, c, cx);

        // ---------- skills ----------
        let skills = self.render_skills(li, current, &rows, c, cx);

        // ---------- explainers ----------
        let explainers = self.render_explainer_list(data, &rows, current, c, cx);

        // ---------- memory ----------
        let memory = self.render_memory(li, &memories_today.iter().map(|q| q.new).collect::<Vec<_>>(), c, cx);

        let column = div()
            .w_full()
            .max_w(px(COLUMN))
            .flex()
            .flex_col()
            .gap(px(36.))
            .child(div().flex().flex_col().gap_5().child(header).children(self.render_notice(c)).child(step))
            .children(skills)
            .child(explainers)
            .child(memory);
        div().id("learn-dashboard").size_full().overflow_y_scrollbar().child(div().w_full().flex().justify_center().px_8().pt_8().pb_12().child(column)).into_any_element()
    }

    fn render_next(&self, li: usize, current: Option<usize>, next: Next, rows: &[ExplainerRow], due: usize, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let data = &self.library.lessons[li];
        let title = current.map(|ai| data.atoms[ai].title.clone());
        let row = current.and_then(|ai| rows.iter().find(|r| r.skill == Some(ai)));
        let (heading, detail, action, fraction): (String, String, Option<AnyElement>, Option<f32>) = match next {
            Next::Read { skill, page, started } => {
                let row = row.cloned();
                let detail = match row.as_ref().map(|r| (r.status, r.seconds_left)) {
                    Some((Status::Reading(f), left)) if started => format!("Reading its explainer · {} · {} left", percent(f), crate::reading::duration(left as f64 / 60.)),
                    Some((_, left)) if left > 0. => format!("Start with its explainer · about {}", crate::reading::duration(left as f64 / 60.)),
                    _ => "Start with its explainer".to_owned(),
                };
                let _ = skill;
                let button = ui::Button::new("learn-dash-next")
                    .label(if started { "Continue reading" } else { "Read the explainer" })
                    .leading(ui::Icon::new("book-open"))
                    .primary()
                    .on_click(cx.listener(move |this, _, _, cx| this.open_explainer_page(&page, cx)));
                (title.clone().unwrap_or_default(), detail, Some(button.into_any_element()), row.filter(|_| started).map(|r| r.fraction))
            }
            Next::Quiz { test, started } => {
                let button = ui::Button::new("learn-dash-next").label(if started { "Continue quiz" } else { "Take quiz" }).leading(ui::Icon::new("play")).primary().on_click(cx.listener(move |this, _, window, cx| this.start_test(&test, window, cx)));
                (title.clone().unwrap_or_default(), "Its explainer is read; the quiz measures it".to_owned(), Some(button.into_any_element()), None)
            }
            Next::Waiting => (title.clone().unwrap_or_default(), "Its last quiz is waiting for grades".to_owned(), None, None),
            Next::NewQuiz => {
                let button = ui::Button::new("learn-dash-next").label("Ask the tutor").leading(ui::Icon::new("messages-square")).outline().on_click(cx.listener(|this, _, _, cx| this.open_tutor_pane(cx)));
                (title.clone().unwrap_or_default(), "It needs a new quiz, which the tutor writes".to_owned(), Some(button.into_any_element()), None)
            }
            // Nothing to do on it until its quiz: the memories meanwhile.
            Next::Later(when) if due > 0 => {
                let button = ui::Button::new("learn-dash-next").label(format!("Review {due}")).leading(ui::Icon::new("play")).primary().on_click(cx.listener(move |this, _, window, cx| this.start_review(Some(li), window, cx)));
                (title.clone().unwrap_or_default(), format!("{when}; meanwhile, {} to recall today", count(due, "memory", "memories")), Some(button.into_any_element()), None)
            }
            Next::Later(when) => (title.clone().unwrap_or_default(), when, None, None),
            Next::Review(n) => {
                let button = ui::Button::new("learn-dash-next").label(format!("Review {n}")).leading(ui::Icon::new("play")).primary().on_click(cx.listener(move |this, _, window, cx| this.start_review(Some(li), window, cx)));
                ("Every skill is passed".to_owned(), format!("{} to recall today", count(n, "memory", "memories")), Some(button.into_any_element()), None)
            }
            Next::Making => {
                let button = ui::Button::new("learn-dash-next").label("Open the tutor").leading(ui::Icon::new("messages-square")).primary().on_click(cx.listener(|this, _, _, cx| this.open_tutor_pane(cx)));
                ("The tutor is still making this lesson".to_owned(), "Its skills and memories appear here as its agents write them".to_owned(), Some(button.into_any_element()), None)
            }
            Next::Done => ("Every skill is mastered".to_owned(), "Skills come back for a new quiz when they're due".to_owned(), None, None),
        };
        ui::Card::new()
            .w_full()
            .px_5()
            .py_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(div().flex_1().min_w_0().flex().flex_col().gap_1().child(div().text_style(ui::Type::Title).line_clamp(2).child(heading)).child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(detail)))
                    .children(action.map(|a| div().flex_none().child(a))),
            )
            .children(fraction.map(|f| ui::Progress::new(f).height(px(3.))))
            .into_any_element()
    }

    fn render_skills(&self, li: usize, current: Option<usize>, rows: &[ExplainerRow], c: ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let now = Utc::now();
        let data = &self.library.lessons[li];
        if !data.atoms.iter().any(|a| a.kind == Kind::Skill) {
            return None;
        }
        let read = self.read_times(data);
        let last = data.last_skill(&read);
        let mut list = div().flex().flex_col().gap_px();
        let state = |ai: usize| -> String {
            let atom = &data.atoms[ai];
            let mut parts = Vec::new();
            if !atom.memory.is_new() {
                parts.push(format!("{} mastery", percent(data.mastery(&self.scheduler, ai, now))));
            }
            let needed = data.evidence_needed(ai);
            if needed > 0 && (atom.evidence > 0 || !atom.memory.is_new()) {
                parts.push(format!("{needed} more {} to be sure", if needed == 1 { "question" } else { "questions" }));
            }
            if parts.is_empty() {
                parts.push(if data.is_unlocked(&self.scheduler, ai, now) { "new".to_owned() } else { "locked".to_owned() });
            }
            parts.join(" · ")
        };
        let label = |text: &'static str| div().w(px(92.)).flex_none().text_style(ui::Type::Small).text_color(c.muted_foreground).child(text);
        let mut n: usize = 0;
        let mut row = |id: &'static str, what: &'static str, ai: usize, detail: String, list: Div| -> Div {
            n += 1;
            let path = data.atoms[ai].path.clone();
            list.child(ui::ListItem::new((id, n), data.atoms[ai].title.clone()).prefix(label(what)).trailing(div().child(detail)).on_click(cx.listener(move |this, _, _, cx| this.show_on_map(&path, cx))))
        };
        if let Some(ai) = current {
            list = row("learn-dash-skill-current", "Working on", ai, state(ai), list);
        }
        if let Some((ai, when)) = last {
            let ago = short_interval(now - when);
            let what = match data.atoms[ai].last_score {
                Some(score) if !data.atoms[ai].memory.is_new() || data.atoms[ai].evidence > 0 => format!("{ago} ago · last quiz {}", percent(score)),
                _ => match rows.iter().find(|r| r.skill == Some(ai)).map(|r| r.status) {
                    Some(Status::Reading(f)) => format!("{ago} ago · read {}", percent(f)),
                    Some(Status::Read) => format!("{ago} ago · explainer read"),
                    _ => format!("{ago} ago"),
                },
            };
            list = row("learn-dash-skill-last", "Last worked", ai, what, list);
        }
        if let Some(ai) = current.and_then(|c| data.next_skill_after(&self.scheduler, c, now)) {
            let waits: Vec<String> = data.atoms[ai].requires.iter().filter(|r| data.atom_named(r).is_some_and(|i| !data.is_passed(&self.scheduler, i, now))).cloned().collect();
            let detail = if waits.is_empty() { "ready".to_owned() } else { format!("after {}", waits.join(", ")) };
            list = row("learn-dash-skill-next", "Next", ai, detail, list);
        }
        let skills = data.atoms.iter().filter(|a| a.kind == Kind::Skill).count();
        let passed = (0..data.atoms.len()).filter(|&i| data.atoms[i].kind == Kind::Skill && data.is_passed(&self.scheduler, i, now)).count();
        Some(section("Skills", format!("{passed} of {skills} passed"), None, list.into_any_element(), c).into_any_element())
    }

    fn render_explainer_list(&self, data: &LessonData, rows: &[ExplainerRow], current: Option<usize>, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        if rows.is_empty() {
            return section("Explainers", "None yet: each is written as its skill comes up".to_owned(), None, div().into_any_element(), c).into_any_element();
        }
        let read = rows.iter().filter(|r| matches!(r.status, Status::Read)).count();
        let left: f32 = rows.iter().map(|r| r.seconds_left).sum();
        let summary = format!("{read} of {} read · {} to go", rows.len(), crate::reading::duration(left as f64 / 60.).to_lowercase());
        let pages = rows.len().div_ceil(PER_PAGE);
        let page = self.explainer_page(data, rows, current);
        let mut list = div().id("learn-dash-explainers").flex().flex_col().gap_px();
        for (i, row) in rows.iter().enumerate().skip(page * PER_PAGE).take(PER_PAGE) {
            let (icon, tone, status) = match row.status {
                Status::Read => ("circle-check", c.success, "Read".to_owned()),
                Status::Skimmed => ("circle-check", c.muted_foreground, "Skimmed".to_owned()),
                Status::Reading(f) => ("book-open", c.accent, format!("{} · {} left", percent(f), crate::reading::duration(row.seconds_left as f64 / 60.))),
                Status::NotStarted => ("book", c.muted_foreground, if row.seconds_left > 0. { crate::reading::duration(row.seconds_left as f64 / 60.) } else { "Not started".to_owned() }),
            };
            let working = current.is_some() && row.skill == current;
            let path = row.path.clone();
            let bar = div().w(px(88.)).child(ui::Progress::new(row.fraction).height(px(3.)).tone(if matches!(row.status, Status::Read) { ui::Tone::Success } else { ui::Tone::Accent }));
            let trailing = div()
                .flex()
                .items_center()
                .gap_3()
                .when(working, |d| d.child(ui::Badge::new("Working on").tone(ui::Tone::Accent)))
                .child(div().tabular_nums().child(status))
                .child(bar);
            list = list.child(
                ui::ListItem::new(("learn-dash-explainer", i), row.title.clone())
                    .leading(ui::Icon::new(icon).color(tone))
                    .trailing(trailing)
                    .on_click(cx.listener(move |this, _, _, cx| this.open_explainer_page(&path, cx))),
            );
        }
        let pager = (pages > 1).then(|| {
            let start = page * PER_PAGE + 1;
            let end = ((page + 1) * PER_PAGE).min(rows.len());
            ui::Pager::new("learn-dash-explainer-pages")
                .page(page, pages)
                .label(format!("{start}–{end} of {}", rows.len()))
                .on_previous(cx.listener(move |this, _, _, cx| this.set_explainer_page(page.saturating_sub(1), cx)))
                .on_next(cx.listener(move |this, _, _, cx| this.set_explainer_page(page + 1, cx)))
                .into_any_element()
        });
        section("Explainers", summary, None, div().flex().flex_col().gap_3().child(list).children(pager).into_any_element(), c).into_any_element()
    }

    fn render_memory(&self, li: usize, today: &[bool], c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let now = Utc::now();
        let data = &self.library.lessons[li];
        let summary = data.memory_summary(&self.scheduler, now);
        let n = today.len();
        let review = ui::Button::new("learn-dash-review")
            .label(if n > 0 { format!("Review {n}") } else { "Review".to_owned() })
            .leading(ui::Icon::new("play"))
            .when(n > 0, |b| b.outline())
            .when(n == 0, |b| b.ghost())
            .disabled(n == 0)
            .on_click(cx.listener(move |this, _, window, cx| this.start_review(Some(li), window, cx)));
        if summary.total == 0 {
            return section("Memory", "No memories yet".to_owned(), Some(review.into_any_element()), div().into_any_element(), c).into_any_element();
        }
        let new = today.iter().filter(|n| **n).count();
        let mut parts = Vec::new();
        parts.push(match (n, new) {
            (0, _) => "Nothing to recall today".to_owned(),
            (n, 0) => format!("{} to recall today", n),
            (n, new) if new == n => format!("{n} new to learn today"),
            (n, new) => format!("{n} to recall today ({} due, {new} new)", n - new),
        });
        if summary.this_week > 0 {
            parts.push(format!("{} more this week", summary.this_week));
        } else if let Some(next) = summary.next_due.filter(|_| n == 0) {
            parts.push(format!("the next in {}", short_interval(next - now)));
        }
        parts.push(format!("{} of {} mastered", summary.mastered, summary.total));
        let mut body = div().flex().flex_col().gap_3().child(div().id("learn-dash-memory-summary").text_style(ui::Type::Body).child(parts.join(" · ")));
        if !summary.missed.is_empty() {
            let mut chips = div().flex().flex_wrap().gap_1p5();
            for (k, &ai) in summary.missed.iter().take(5).enumerate() {
                let path = data.atoms[ai].path.clone();
                chips = chips.child(ui::Chip::new(("learn-dash-missed", k), data.atoms[ai].title.clone()).icon("rotate-ccw").on_click(cx.listener(move |this, _, window, cx| this.practise(&path, window, cx))));
            }
            body = body.child(div().flex().flex_col().gap_2().child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child("Missed last time")).child(chips));
        }
        section("Memory", count(summary.total, "memory", "memories"), Some(review.into_any_element()), body.into_any_element(), c).into_any_element()
    }

    /// Verification runs: what the dashboard shows of a lesson: the
    /// explainer rows, the page of them shown, the working and last skill
    /// (titles), and the memories to recall today.
    pub fn dashboard_for_test(&self) -> Option<DashboardReport> {
        let li = self.lesson_index()?;
        let now = Utc::now();
        let data = &self.library.lessons[li];
        let rows = self.explainer_rows(data);
        let current = data.current_skill(&self.scheduler, now);
        let read = self.read_times(data);
        let last = data.last_skill(&read).map(|(i, _)| data.atoms[i].title.clone());
        Some(DashboardReport {
            page: self.explainer_page(data, &rows, current),
            rows,
            current: current.map(|i| data.atoms[i].title.clone()),
            last,
            memories_today: self.library.queue(&self.scheduler, now, Some(li)).iter().filter(|q| matches!(q.item, Item::Memory(_))).count(),
            summary: data.memory_summary(&self.scheduler, now),
        })
    }
}

/// What a verification run reads of the dashboard.
#[derive(Clone, Debug)]
pub struct DashboardReport {
    pub rows: Vec<ExplainerRow>,
    pub page: usize,
    pub current: Option<String>,
    pub last: Option<String>,
    pub memories_today: usize,
    pub summary: learn::library::MemorySummary,
}

/// A section: its title and a line beside it, an action at the right, its body.
fn section(title: &'static str, line: String, action: Option<AnyElement>, body: AnyElement, c: ui::Colors) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .items_end()
                .justify_between()
                .gap_4()
                .pb_2()
                .border_b_1()
                .border_color(c.border)
                .child(div().flex().items_baseline().gap_3().min_w_0().child(div().flex_none().text_style(ui::Type::Title).child(title)).child(div().min_w_0().truncate().text_style(ui::Type::Small).text_color(c.muted_foreground).child(line)))
                .children(action),
        )
        .child(body)
}
