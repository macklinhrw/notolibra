//! A lesson's course page (November 2, 2026; Macklin: "maybe we should have
//! a course page that is less like we have it on that list, but more
//! something you would see for example in the Canvas interface"; the
//! mockup is `mockups/learn-course-page.html`). It replaces the lesson
//! dashboard as the page a lesson opens on, beside the lesson list.
//!
//! - **The header:** the lesson's title and goal; Map, Tutor and its note;
//!   then its numbers: the grade against its bar, the unit it's on, skills
//!   passed or placed, assignments passed and the study left.
//! - **Tabs:**
//!   - *Home:* the one next step (`LessonData::next_step`), the unit being
//!     worked on as a module (its skills with their memories under them,
//!     then its assignment and the skills it still waits for), the units
//!     coming up, and a rail with today's work (the queue, overdue in the
//!     warning colour) and the tutor's latest change.
//!   - *Units:* every unit (`LessonData::units`), the current one open.
//!   - *Assignments:* grouped by where they stand.
//!   - *Grades:* what counts, item by item, beside the grade's parts.
//!   - *Skills:* each unit's skills against the pass and mastery bars.
//!   - *Cards:* every card of the lesson's decks (`cards_view`).
//!   - *Changes:* the tutor's decisions, each with Undo.
//!   - *Settings:* the lesson's limits and stages, and Learn's (`settings_view`).
//! - **One step vocabulary** everywhere, `ui::StepMark`: done (passed or
//!   mastered), credited (placed or skipped), now, partly (begun, due, in a
//!   check) and to do.

use super::course_rows::{CourseRow, On};
use super::pane::LearnPane;
use super::render::{count, percent};
use chrono::{DateTime, Utc};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use learn::atom::Kind;
use learn::explainer::reading::{Progress, Status};
use learn::library::{Entry, Item, LessonData, UnitSummary};
use learn::schedule::short_interval;
use ui::StyledExt as _;

/// The page's widest content.
const MAX_WIDTH: f32 = 1120.;
/// Content this wide or wider puts the rail beside the main column.
const TWO_COLUMNS: f32 = 860.;
const RAIL_WIDTH: f32 = 300.;
/// Content this wide or wider shows every column of the assignments table.
pub(super) const WIDE_TABLE: f32 = 760.;
/// Units shown under Coming up on Home.
const COMING_UP: usize = 3;
/// Rows of today's work on the rail.
const TODAY_ROWS: usize = 6;
/// The course page's tabs.
pub const TABS: [&str; 9] = ["Home", "Units", "Assignments", "Practice", "Cards", "Grades", "Skills", "Changes", "Settings"];
pub const HOME: usize = 0;
pub const UNITS: usize = 1;
pub const ASSIGNMENTS: usize = 2;
pub const PRACTICE: usize = 3;
pub const CARDS: usize = 4;
pub const GRADES: usize = 5;
pub const SKILLS: usize = 6;
pub const CHANGES: usize = 7;
pub const SETTINGS: usize = 8;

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

    /// An explainer from the course page: drawn in Learn when it's in the
    /// format, else in the app's browser.
    pub fn open_explainer_page(&mut self, page: &str, cx: &mut Context<Self>) {
        let native = self
            .vault
            .as_ref()
            .is_some_and(|vault| std::fs::read_to_string(vault.join(page)).is_ok_and(|html| learn::explainer::uses_format(&html)));
        if native {
            self.open_native_explainer(page, cx);
        } else {
            cx.emit(super::pane::LearnEvent::OpenFile(page.to_owned()));
        }
    }

    /// The course page: a header (the lesson, its grade, the unit it's on,
    /// skills and assignments done, the study left), then its tabs.
    pub(super) fn render_course_page(&self, li: usize, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let started = std::time::Instant::now();
        let page = self.render_course_page_inner(li, c, cx);
        self.cards.page_ms.set(started.elapsed().as_secs_f32() * 1000.);
        self.cards.page_renders.set(self.cards.page_renders.get() + 1);
        page
    }

    fn render_course_page_inner(&self, li: usize, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let now = Utc::now();
        let data = &self.library.lessons[li];
        let t0 = std::time::Instant::now();
        let units = self.units_of(li);
        let current_unit = self.current_unit_of(li);
        let tab = self.course_tab.min(TABS.len() - 1);
        let width = self.content_width();
        let inner = (width - 80.).clamp(320., MAX_WIDTH);

        let t1 = std::time::Instant::now();
        let header = self.render_course_header(li, &units, current_unit, c, cx);
        let t2 = std::time::Instant::now();
        let decisions = self.decisions.get(&data.lesson.path).map(|d| d.iter().filter(|d| !d.undone).count()).unwrap_or(0);
        let skills = data.atoms.iter().filter(|a| a.kind == Kind::Skill).count();
        // Practice counts the reviews due.
        let due = data.scheduled_practices().into_iter().filter(|&t| data.tests[t].memory.due.is_none_or(|d| d <= now)).count();
        // Cards counts the lesson's cards.
        let cards = if data.decks.is_empty() && data.shared.is_empty() { 0 } else { self.all_cards(li).rows.len() };
        let counts =
            [None, Some(units.len()), Some(data.assignments.len()), Some(due), Some(cards), None, Some(skills), Some(decisions), None];
        let tabs = ui::Tabs::new("learn-course-tabs")
            .tabs(TABS.iter().zip(counts).map(|(name, n)| {
                let item = ui::TabItem::new(*name);
                match n {
                    Some(n) if n > 0 => item.count(n),
                    _ => item,
                }
            }))
            .selected(tab)
            .on_change(cx.listener(|this, index: &usize, _, cx| {
                this.course_tab = *index;
                this.undo_confirm = None;
                cx.notify();
            }));
        let t3 = std::time::Instant::now();
        let body: AnyElement = match tab {
            HOME => self.render_course_home(li, &units, current_unit, inner, c, cx),
            UNITS => self.render_units_tab(li, &units, current_unit, c, cx),
            ASSIGNMENTS => self.render_assignments_tab(li, &units, inner, c, cx),
            PRACTICE => self.render_practice_tab(li, &units, inner, c, cx),
            CARDS => self.render_cards_tab(li, &units, inner, c, cx),
            GRADES => self.render_grades_tab(li, inner, c, cx),
            SKILLS => self.render_skills_tab(li, &units, c, cx),
            SETTINGS => self.render_settings_tab(li, c, cx),
            _ => {
                let decisions = self.decisions.get(&data.lesson.path).cloned().unwrap_or_default();
                div().max_w(px(720.)).child(self.render_decisions(li, &decisions, c, cx)).into_any_element()
            }
        };
        let ms = |a: std::time::Instant, b: std::time::Instant| (b - a).as_secs_f32() * 1000.;
        self.cards.page_parts.set([ms(t0, t1), ms(t1, t2), ms(t2, t3), ms(t3, std::time::Instant::now())]);
        let column =
            |child: AnyElement| div().w_full().flex().justify_center().px_10().child(div().w_full().max_w(px(MAX_WIDTH)).child(child));
        // Its scrollbar in a view of its own (`course_rows::PageScrollbar`).
        let scrollbar = self
            .page_scrollbar
            .borrow_mut()
            .get_or_insert_with(|| cx.new(|_| super::course_rows::PageScrollbar { handle: self.course_scroll.clone() }))
            .clone();
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id("learn-course")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.course_scroll)
                    .child(column(
                        div().pt_8().flex().flex_col().gap_5().child(header).children(self.render_notice(c)).child(tabs).into_any_element(),
                    ))
                    .child(column(div().pt_6().pb_12().child(body).into_any_element())),
            )
            .child(scrollbar)
            .into_any_element()
    }

    /// The title and goal, Map, Tutor and the note, and the course's numbers.
    fn render_course_header(
        &self,
        li: usize,
        units: &[UnitSummary],
        current_unit: Option<usize>,
        c: ui::Colors,
        cx: &mut Context<Self>,
    ) -> Div {
        let now = Utc::now();
        let data = &self.library.lessons[li];
        let finished = data.lesson.status == learn::lesson::Status::Done;
        let (map_path, note_path) = (data.lesson.path.clone(), data.lesson.path.clone());
        let title = div()
            .flex_1()
            .min_w(px(280.))
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x_3()
                    .gap_y_1()
                    .child(div().text_style(ui::Type::Display).child(data.lesson.title.clone()))
                    .when(finished, |d| d.child(ui::Badge::new("Finished").tone(ui::Tone::Success))),
            )
            .when(!data.lesson.goal.is_empty(), |d| {
                d.child(
                    div()
                        .max_w(px(680.))
                        .text_style(ui::Type::Body)
                        .text_color(c.muted_foreground)
                        .line_clamp(2)
                        .child(goal_line(&data.lesson.goal)),
                )
            });
        let actions = div()
            .flex_none()
            .flex()
            .items_center()
            .gap_1()
            .child(
                ui::Button::new("learn-dash-map")
                    .label("Map")
                    .leading(ui::Icon::new("network"))
                    .outline()
                    .tooltip("The lesson's graph")
                    .on_click(cx.listener(move |this, _, _, cx| this.show_lesson(&map_path, cx))),
            )
            .child(
                ui::Button::new("learn-dash-tutor")
                    .label("Tutor")
                    .leading(ui::Icon::new("messages-square"))
                    .outline()
                    .tooltip("The lesson's tutor, in a pane beside")
                    .on_click(cx.listener(|this, _, _, cx| this.open_tutor_pane(cx))),
            )
            .child(
                ui::Button::new("learn-dash-note")
                    .icon("file-text")
                    .ghost()
                    .tooltip("The lesson's note")
                    .on_click(cx.listener(move |this, _, _, cx| this.open_note(&note_path, cx))),
            );
        let stat = |value: String, unit: String, label: String| {
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap_1()
                        .child(div().text_style(ui::Type::Title).tabular_nums().child(value))
                        .child(div().text_style(ui::Type::Body).text_color(c.muted_foreground).tabular_nums().child(unit)),
                )
                .child(div().max_w(px(220.)).truncate().text_style(ui::Type::Small).text_color(c.muted_foreground).child(label))
        };
        let mut stats = div().flex().flex_wrap().items_start().gap_x(px(36.)).gap_y_3();
        if !data.atoms.is_empty() || !data.assignments.is_empty() {
            let grade = self.lesson_grade(li);
            stats = stats.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap_1()
                            .child(
                                div()
                                    .text_style(ui::Type::Title)
                                    .tabular_nums()
                                    .text_color(if grade.finished { c.success } else { c.foreground })
                                    .child(percent(grade.total)),
                            )
                            .child(
                                div()
                                    .text_style(ui::Type::Body)
                                    .text_color(c.muted_foreground)
                                    .tabular_nums()
                                    .child(format!("of {} to finish", percent(grade.threshold))),
                            ),
                    )
                    .child(
                        div().w(px(180.)).child(
                            ui::RangeMeter::new(grade.total, grade.total, grade.total)
                                .height(px(4.))
                                .tone(if grade.finished { ui::Tone::Success } else { ui::Tone::Accent })
                                .mark(grade.threshold, "finish"),
                        ),
                    ),
            );
        }
        if let Some(u) = current_unit {
            stats = stats.child(stat(format!("Unit {}", u + 1), format!("of {}", units.len()), units[u].name(data, u)));
        }
        let skills: Vec<usize> = (0..data.atoms.len()).filter(|&i| data.atoms[i].kind == Kind::Skill).collect();
        if !skills.is_empty() {
            let done = skills.iter().filter(|&&s| data.is_set_aside(&self.scheduler, s, now)).count();
            stats = stats.child(stat(done.to_string(), format!("of {} skills", skills.len()), "passed or placed".to_owned()));
        }
        if !data.assignments.is_empty() {
            let passed = data.assignments.iter().filter(|a| a.passed(data.lesson.mastery_threshold)).count();
            stats = stats.child(stat(passed.to_string(), format!("of {}", data.assignments.len()), "assignments passed".to_owned()));
        }
        let left: u32 = units.iter().map(|u| u.minutes_left).sum();
        if left > 0 {
            let pace = data.lesson.minutes_per_day.map(|m| format!(" · {} a day", learn::lesson::minutes_label(m))).unwrap_or_default();
            stats = stats.child(stat(format!("≈ {}", hours_label(left)), String::new(), format!("of study left{pace}")));
        }
        div().flex().flex_col().gap_5().child(div().flex().flex_wrap().items_start().gap_4().child(title).child(actions)).child(stats)
    }

    /// Home: the next step, the unit being worked on, the units after it;
    /// beside them (below, when narrow) today's work and the tutor's latest change.
    fn render_course_home(
        &self,
        li: usize,
        units: &[UnitSummary],
        current_unit: Option<usize>,
        inner: f32,
        c: ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let data = &self.library.lessons[li];
        let due = self.queue_of(Some(li)).iter().filter(|q| matches!(q.item, Item::Memory(_))).count();
        let step_unit =
            self.next_step_of(li).and_then(|step| step_entry(data, &step)).and_then(|e| units.iter().position(|u| u.entries.contains(&e)));
        let mut main = div().flex_1().min_w_0().flex().flex_col().gap_7().child(self.render_next_step(li, due, step_unit, c, cx));
        if let Some(u) = current_unit {
            let unit = &units[u];
            let left = if unit.minutes_left > 0 { format!(" · ≈ {} left", hours_label(unit.minutes_left)) } else { String::new() };
            let line = format!(
                "{} of {}{left} · then {}",
                unit.done,
                count(unit.skills, "skill", "skills"),
                if unit.assignments.len() == 1 { "the assignment" } else { "its assignments" }
            );
            main = main.child(section(
                "This unit",
                line,
                Some(text_link(
                    "learn-course-all-units",
                    "All units",
                    cx.listener(|this, _, _, cx| {
                        this.course_tab = UNITS;
                        cx.notify();
                    }),
                )),
                self.render_unit(li, u, unit, true, true, c, cx),
                c,
            ));
            let after: Vec<usize> = (u + 1..units.len()).collect();
            if !after.is_empty() {
                let mut list = div().flex().flex_col().gap_2();
                for &k in after.iter().take(COMING_UP) {
                    list = list.child(self.render_unit(li, k, &units[k], false, false, c, cx));
                }
                let more = after.len().saturating_sub(COMING_UP);
                main = main.child(section(
                    "Coming up",
                    count(after.len(), "more unit", "more units"),
                    (more > 0).then(|| {
                        text_link(
                            "learn-course-more-units",
                            &format!("{more} more"),
                            cx.listener(|this, _, _, cx| {
                                this.course_tab = UNITS;
                                cx.notify();
                            }),
                        )
                    }),
                    list.into_any_element(),
                    c,
                ));
            }
        } else if units.is_empty() && !data.atoms.is_empty() {
            main = main.child(
                div()
                    .text_style(ui::Type::Small)
                    .text_color(c.muted_foreground)
                    .child("This lesson has no assignments yet, so it has no units: the Skills tab lists what it teaches."),
            );
        }
        let rail = self.render_rail(li, c, cx);
        if inner >= TWO_COLUMNS {
            div().flex().items_start().gap(px(36.)).child(main).child(div().w(px(RAIL_WIDTH)).flex_none().child(rail)).into_any_element()
        } else {
            div().flex().flex_col().gap_8().child(main).child(rail).into_any_element()
        }
    }

    /// Units: every unit, the current one open; a header opens or closes one.
    fn render_units_tab(
        &self,
        li: usize,
        units: &[UnitSummary],
        current_unit: Option<usize>,
        c: ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if units.is_empty() {
            return empty(
                c,
                "No units yet. A unit is the skills an assignment needs, then that assignment; the tutor writes them as it plans the course.",
            );
        }
        let lesson = self.library.lessons[li].lesson.path.clone();
        let mut list = div().max_w(px(900.)).flex().flex_col().gap_2();
        for (u, unit) in units.iter().enumerate() {
            let open = (Some(u) == current_unit) != self.unit_toggles.contains(&(lesson.clone(), u));
            list = list.child(self.render_unit(li, u, unit, open, true, c, cx));
        }
        list.into_any_element()
    }

    /// A unit as a module: its header (number, name, what's in it, how far),
    /// then, open, its skills (each memory under its skill) and its
    /// assignments. `toggles`: the header opens and closes it.
    fn render_unit(
        &self,
        li: usize,
        u: usize,
        unit: &UnitSummary,
        open: bool,
        toggles: bool,
        c: ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now = Utc::now();
        let data = &self.library.lessons[li];
        // Once for the unit: every skill row asks which skill is current.
        let current_skill = self.current_skill_of(li);
        let current = current_skill.is_some_and(|s| unit.entries.contains(&Entry::Atom(s)) && !data.is_set_aside(&self.scheduler, s, now));
        let complete = unit.complete(data);
        // A deck's cards are one row a skill (or a deck), as on the map: a
        // card is an atom a review, and a language course's unit had
        // 11,000 rows, 160 ms a frame to lay out (November 5, 2026). Its
        // rows are worked out once (`derived`): the unit is 11,000 entries.
        let made = self.unit_rows_of(li, u, || {
            let groups = self.map_card_groups(&[li], now);
            let (lesson_groups, member): (&[learn::cards::CardGroup], &[usize]) =
                groups.iter().find(|(l, _, _)| *l == li).map_or((&[], &[]), |(_, g, m)| (g.as_slice(), m.as_slice()));
            let mut made = super::derived::UnitRows::default();
            // Each group's row goes where its first card in the unit is.
            let mut placed = vec![false; lesson_groups.len()];
            for entry in &unit.entries {
                let n = made.rows.len();
                let row = match *entry {
                    Entry::Atom(a) if data.atoms[a].kind == Kind::Skill => CourseRow::Skill { atom: a, n },
                    Entry::Atom(a) if data.atoms[a].card.is_some() => {
                        let Some(&g) = member.get(a).filter(|&&g| g < placed.len() && !placed[g]) else { continue };
                        placed[g] = true;
                        made.cards += lesson_groups[g].cards;
                        CourseRow::Cards { group: g, n }
                    }
                    Entry::Atom(a) => {
                        made.memories += 1;
                        CourseRow::Memory { atom: a, n }
                    }
                    Entry::Assignment(a) => CourseRow::Assignment { assignment: a, n },
                };
                made.rows.push(row);
            }
            made
        });
        let (memories, cards) = (made.memories, made.cards);
        let mut what = vec![count(unit.skills, "skill", "skills")];
        if memories > 0 {
            what.push(count(memories, "memory", "memories"));
        }
        if cards > 0 {
            what.push(count(cards, "card", "cards"));
        }
        what.extend(unit.assignments.iter().map(|&a| {
            let assignment = &data.assignments[a];
            let minutes = assignment.minutes.map(|m| format!("{} ", learn::lesson::minutes_label(m))).unwrap_or_default();
            if assignment.capstone { format!("{minutes}capstone") } else { format!("{minutes}assignment") }
        }));
        let (tile_bg, tile_fg) = if complete {
            (c.success_soft(), c.success)
        } else if current {
            (c.accent_soft, c.accent)
        } else {
            (c.border, c.muted_foreground)
        };
        let fraction = if unit.skills == 0 { 0. } else { unit.done as f32 / unit.skills as f32 };
        let left = if complete { "Done".to_owned() } else { format!("{} of {}", unit.done, unit.skills) };
        if !complete && unit.minutes_left > 0 {
            what.push(format!("≈ {} left", hours_label(unit.minutes_left)));
        }
        let lesson = data.lesson.path.clone();
        let header = div()
            .id(("learn-unit-header", u))
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .py_3()
            .bg(c.surface_sunken)
            .when(toggles, |d| {
                d.cursor_pointer().hover(move |s| s.bg(c.hover)).on_click(cx.listener(move |this, _, _, cx| {
                    let key = (lesson.clone(), u);
                    if !this.unit_toggles.remove(&key) {
                        this.unit_toggles.insert(key);
                    }
                    cx.notify();
                }))
            })
            .when(toggles, |d| {
                d.child(ui::Icon::new(if open { "chevron-down" } else { "chevron-right" }).size(ui::IconSize::Sm).color(c.muted_foreground))
            })
            .child(
                div()
                    .flex_none()
                    .size(px(24.))
                    .rounded(ui::radius::MD)
                    .bg(tile_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_style(ui::Type::Small)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tile_fg)
                    .tabular_nums()
                    .child((u + 1).to_string()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().truncate().text_style(ui::Type::BodyStrong).child(unit.name(data, u)))
                    .child(div().truncate().text_style(ui::Type::Small).text_color(c.muted_foreground).child(what.join(" · "))),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().w(px(72.)).child(ui::Progress::new(fraction).height(px(4.)).tone(ui::Tone::Success)))
                    .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).tabular_nums().whitespace_nowrap().child(left)),
            );
        let mut module = div().w_full().flex().flex_col().rounded_clip(ui::radius::XL).border_1().border_color(c.border).child(header);
        if open {
            // The rows, in views of their own (`course_rows`).
            module = module.child(div().flex().flex_col().border_t_1().border_color(c.border).children(self.row_chunks(
                li,
                Some(u),
                made.rows.clone(),
                cx,
            )));
        }
        module.into_any_element()
    }

    /// A skill in a unit: where it stands, what studying it means now, and
    /// its standing on the right. A click opens its page.
    pub(super) fn skill_row(&self, li: usize, ai: usize, u: usize, n: usize, current: Option<usize>, c: ui::Colors, on: &On) -> AnyElement {
        let data = &self.library.lessons[li];
        let atom = &data.atoms[ai];
        let (step, meta, badge) = self.skill_standing(li, ai, current, c);
        let now = step == ui::Step::Now;
        let path = atom.path.clone();
        div()
            .id(("learn-unit-skill", u * 1000 + n))
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .py_2p5()
            .min_h(px(52.))
            .cursor_pointer()
            .when(now, |d| d.bg(c.accent_soft))
            .hover(move |s| s.bg(if now { c.accent_soft } else { c.hover }))
            .child(ui::StepMark::new(step))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().truncate().text_style(ui::Type::Body).child(atom.title.clone()))
                    .when(!meta.is_empty(), |d| {
                        d.child(div().truncate().text_style(ui::Type::Small).text_color(c.muted_foreground).child(meta))
                    }),
            )
            .child(div().flex_none().child(badge))
            .on_click(on.click(move |this, _, window, cx| this.open_skill(&path, window, cx)))
            .into_any_element()
    }

    /// A skill's (or a deck's) cards in a unit, as one row: how many, how
    /// they stand; a click opens the Cards tab filtered to them.
    pub(super) fn cards_row(&self, li: usize, group: &learn::cards::CardGroup, u: usize, n: usize, c: ui::Colors, on: &On) -> AnyElement {
        let (step, state) = if group.reviews > 0 && group.counts.mastered == group.reviews {
            (ui::Step::Done, "Mastered".to_owned())
        } else if group.counts.due > 0 {
            (ui::Step::Partly, format!("{} due", group.counts.due))
        } else if group.ready > 0 {
            (ui::Step::Partly, "Learning".to_owned())
        } else {
            (ui::Step::ToDo, "New".to_owned())
        };
        let title = match &group.key {
            learn::cards::GroupKey::Skill(_) => count(group.cards, "card", "cards"),
            learn::cards::GroupKey::Deck(deck) => {
                format!("{} · {}", deck.rsplit('/').next().unwrap_or(deck).trim_end_matches(".md"), count(group.cards, "card", "cards"))
            }
        };
        let key = group.key.clone();
        div()
            .id(("learn-unit-cards", u * 100_000 + n))
            .flex()
            .items_center()
            .gap_2p5()
            .pl(px(44.))
            .pr_4()
            .py_1p5()
            .min_h(px(36.))
            .cursor_pointer()
            .hover(move |s| s.bg(c.hover))
            .child(ui::StepMark::new(step))
            .child(ui::Icon::new("layers").size(ui::IconSize::Sm).color(c.muted_foreground))
            .child(div().flex_1().min_w_0().truncate().text_style(ui::Type::Body).text_color(c.muted_foreground).child(title))
            .child(div().flex_none().text_style(ui::Type::Small).text_color(c.muted_foreground).child(state))
            .on_click(on.click(move |this, _, _, cx| this.open_group(li, key.clone(), cx)))
            .into_any_element()
    }

    /// A memory, under its skill: smaller, indented. A click recalls it.
    pub(super) fn memory_row(&self, li: usize, ai: usize, u: usize, n: usize, c: ui::Colors, on: &On) -> AnyElement {
        let now = Utc::now();
        let data = &self.library.lessons[li];
        let atom = &data.atoms[ai];
        let (step, state) = if data.is_mastered(&self.scheduler, ai, now) {
            (ui::Step::Done, "Mastered".to_owned())
        } else if atom.memory.is_due(now) {
            (ui::Step::Partly, "Due now".to_owned())
        } else if !atom.memory.is_new() {
            (
                ui::Step::Partly,
                atom.memory.due.map(|d| format!("Back in {}", short_interval(d - now))).unwrap_or_else(|| "Learning".to_owned()),
            )
        } else if data.memory_ready(&self.scheduler, ai, now) {
            (ui::Step::ToDo, "New".to_owned())
        } else {
            (ui::Step::ToDo, "After its skill".to_owned())
        };
        let path = atom.path.clone();
        div()
            .id(("learn-unit-memory", u * 1000 + n))
            .flex()
            .items_center()
            .gap_2p5()
            .pl(px(44.))
            .pr_4()
            .py_1p5()
            .min_h(px(36.))
            .cursor_pointer()
            .hover(move |s| s.bg(c.hover))
            .child(ui::StepMark::new(step))
            .child(ui::Icon::new("brain").size(ui::IconSize::Sm).color(c.muted_foreground))
            .child(div().flex_1().min_w_0().truncate().text_style(ui::Type::Body).text_color(c.muted_foreground).child(atom.title.clone()))
            .child(div().flex_none().text_style(ui::Type::Small).text_color(c.muted_foreground).child(state))
            .on_click(on.click(move |this, _, window, cx| this.practise(&path, window, cx)))
            .into_any_element()
    }

    /// An assignment closing its unit: what it is, the skills it still
    /// waits for, and where it stands. A click opens its page.
    /// An assignment's row; `in_unit` puts its unit's number first (a list
    /// that isn't one unit's).
    pub(super) fn assignment_row(
        &self,
        li: usize,
        a: usize,
        u: usize,
        n: usize,
        in_unit: Option<usize>,
        c: ui::Colors,
        on: &On,
    ) -> AnyElement {
        let now = Utc::now();
        let data = &self.library.lessons[li];
        let assignment = &data.assignments[a];
        let (step, badge) = self.assignment_standing(li, a);
        let mut meta = in_unit.map(|u| format!("Unit {}", u + 1)).into_iter().collect::<Vec<_>>();
        meta.extend([
            if assignment.capstone { "Capstone".to_owned() } else { "Assignment".to_owned() },
            count(assignment.parts.len(), "part", "parts"),
        ]);
        if let Some(m) = assignment.minutes {
            meta.push(learn::lesson::minutes_label(m));
        }
        if assignment.help == learn::assignment::HelpMode::HintsOnly {
            meta.push("hints only".to_owned());
        }
        let waits = if assignment.status == learn::assignment::Status::Assigned {
            data.assignment_waits_on(&self.scheduler, a, now)
        } else {
            Vec::new()
        };
        let path = assignment.path.clone();
        div()
            .id(("learn-unit-assignment", u * 1000 + n))
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .py_3()
            .cursor_pointer()
            .hover(move |s| s.bg(c.hover))
            .child(ui::StepMark::new(step))
            .child(ui::Icon::new("clipboard-check").size(ui::IconSize::Md).color(c.muted_foreground))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().truncate().text_style(ui::Type::BodyStrong).child(assignment.heading.clone()))
                    .child(div().truncate().text_style(ui::Type::Small).text_color(c.muted_foreground).child(meta.join(" · ")))
                    .when(!waits.is_empty(), |d| {
                        d.child(
                            div()
                                .pt_1()
                                .flex()
                                .flex_wrap()
                                .gap_1()
                                .children(waits.iter().map(|&s| ui::Badge::new(data.atoms[s].title.clone()).outline())),
                        )
                    }),
            )
            .child(div().flex_none().child(badge))
            .on_click(on.click(move |this, _, window, cx| this.open_assignment(&path, window, cx)))
            .into_any_element()
    }

    /// The assignments that test skill `ai`, in sections: those in the
    /// skill's unit, then the other units' (each row naming its unit), with
    /// the course page's rows (Macklin, November 2, 2026: "it would be
    /// useful if i knew directly which assessment is actually in the current
    /// unit, separated from which ones aren't (in sections)"). None when no
    /// assignment tests it. The skill and study pages show it.
    pub(super) fn skill_assignments(&self, li: usize, ai: usize, c: ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let groups = self.skill_assignment_groups(li, ai);
        if groups.is_empty() {
            return None;
        }
        let heading = |text: String| {
            div()
                .px_4()
                .py_2()
                .bg(c.surface_sunken)
                .text_style(ui::Type::Caption)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c.muted_foreground)
                .child(text)
        };
        let mut list = div().w_full().flex().flex_col().rounded_clip(ui::radius::XL).border_1().border_color(c.border);
        let on = On(cx.entity().downgrade());
        let mut n = 0usize;
        for (g, (title, rows)) in groups.into_iter().enumerate() {
            list = list.child(div().when(g > 0, |d| d.border_t_1().border_color(c.border)).child(heading(title)));
            for (a, unit) in rows {
                list = list.child(div().border_t_1().border_color(c.border).child(self.assignment_row(li, a, 9000, n, unit, c, &on)));
                n += 1;
            }
        }
        Some(list.into_any_element())
    }

    /// [`Self::skill_assignments`]' sections: (heading, its assignments,
    /// each with the unit its row names: none in the skill's own unit).
    pub(super) fn skill_assignment_groups(&self, li: usize, ai: usize) -> Vec<(String, Vec<(usize, Option<usize>)>)> {
        let data = &self.library.lessons[li];
        let tested = data.assignments_of(ai);
        if tested.is_empty() {
            return Vec::new();
        }
        let units = self.units_of(li);
        let unit_of = |entry: Entry| units.iter().position(|u| u.entries.contains(&entry));
        let home = unit_of(Entry::Atom(ai));
        let (mut here, mut other) = (Vec::new(), Vec::new());
        for a in tested {
            let u = unit_of(Entry::Assignment(a));
            if home.is_some() && u == home { here.push((a, None)) } else { other.push((a, u)) }
        }
        other.sort_by_key(|&(a, u)| (u.unwrap_or(usize::MAX), a));
        let mut groups = Vec::new();
        if let (Some(h), false) = (home, here.is_empty()) {
            let current = self.current_unit_of(li) == Some(h);
            groups.push((format!("In this unit · Unit {} of {}{}", h + 1, units.len(), if current { " · current" } else { "" }), here));
        }
        if !other.is_empty() {
            let later = home.is_some_and(|h| other.iter().all(|&(_, u)| u.is_some_and(|u| u > h)));
            let title = if later {
                "In later units"
            } else if home.is_some() {
                "In other units"
            } else {
                "In the course"
            };
            groups.push((title.to_owned(), other));
        }
        groups
    }

    /// Verification runs: a skill's assignment sections, by heading and
    /// the assignments' headings.
    pub fn skill_assignments_for_test(&self, skill: &str) -> Vec<(String, Vec<String>)> {
        let Some((li, ai)) = self
            .library
            .lessons
            .iter()
            .enumerate()
            .find_map(|(li, l)| l.atoms.iter().position(|a| a.path == skill || a.title == skill).map(|ai| (li, ai)))
        else {
            return Vec::new();
        };
        let data = &self.library.lessons[li];
        self.skill_assignment_groups(li, ai)
            .into_iter()
            .map(|(title, rows)| (title, rows.into_iter().map(|(a, _)| data.assignments[a].heading.clone()).collect()))
            .collect()
    }

    /// Where a skill stands: its mark, a line on what studying it means
    /// now, and its badge (Now, Passed, Placed, Re-check…).
    /// `current`: the lesson's current skill ([`learn::library::LessonData::current_skill`]),
    /// worked out once by the caller for all its rows.
    pub(super) fn skill_standing(&self, li: usize, ai: usize, current: Option<usize>, c: ui::Colors) -> (ui::Step, String, AnyElement) {
        let now = Utc::now();
        let data = &self.library.lessons[li];
        let atom = &data.atoms[ai];
        let quiet = |text: String| {
            div()
                .text_style(ui::Type::Small)
                .text_color(c.muted_foreground)
                .tabular_nums()
                .whitespace_nowrap()
                .child(text)
                .into_any_element()
        };
        let badge = |text: &str, tone: ui::Tone| ui::Badge::new(text.to_owned()).tone(tone).into_any_element();
        let total = atom.content.len();
        let studied = (0..total).filter(|&i| data.is_studied(ai, i)).count();
        let left = data.study_minutes_left(ai);
        let first = (0..total).find(|&i| !data.is_studied(ai, i));
        let content_line = || -> String {
            match first {
                Some(i) if studied > 0 => {
                    format!("{studied} of {total} studied · next: {} · {}", data.content_name(ai, i), learn::lesson::minutes_label(left))
                }
                Some(i) if total > 1 => {
                    format!("{} and {} more · {}", data.content_name(ai, i), total - 1, learn::lesson::minutes_label(left))
                }
                Some(i) => format!("{} · {}", data.content_name(ai, i), learn::lesson::minutes_label(left)),
                None if total > 0 => format!("{} studied", count(total, "item", "items")),
                None => String::new(),
            }
        };
        let open = data.open_test_of(ai);
        let started = open.is_some_and(|t| data.tests[t].status == learn::test_atom::Status::Started);
        let is_current = current == Some(ai) && !data.is_set_aside(&self.scheduler, ai, now);
        if data.is_mastered(&self.scheduler, ai, now) {
            (ui::Step::Done, content_line(), badge("Mastered", ui::Tone::Success))
        } else if data.is_passed(&self.scheduler, ai, now) {
            (ui::Step::Done, content_line(), badge("Passed", ui::Tone::Success))
        } else if data.is_placed(ai) {
            (ui::Step::Credited, "Credited from the placement".to_owned(), badge("Placed", ui::Tone::Success))
        } else if data.is_skipped(ai) {
            (ui::Step::Credited, "You said you know it".to_owned(), badge("Skipped", ui::Tone::Neutral))
        } else if data.grading_test_of(ai).is_some() {
            (ui::Step::Partly, content_line(), badge("Being graded", ui::Tone::Warning))
        } else if started {
            let test = &data.tests[open.unwrap_or(0)];
            let answered = test.questions.iter().filter(|q| q.is_answered()).count();
            let what = if test.recheck { "Re-check" } else { "Check" };
            (
                if is_current { ui::Step::Now } else { ui::Step::Partly },
                format!("{what} · {answered} of {} answered · {} min", test.questions.len(), test.minutes()),
                badge(what, ui::Tone::Warning),
            )
        } else if is_current {
            let line = if first.is_none() && open.is_some() { "Studied · its check is next".to_owned() } else { content_line() };
            (ui::Step::Now, line, ui::Badge::new("Now").tone(ui::Tone::Accent).solid().into_any_element())
        } else if data.measure(ai).has_evidence() {
            (ui::Step::Partly, content_line(), quiet(format!("{} · not passed", percent(data.measure(ai).estimate))))
        } else {
            (ui::Step::ToDo, content_line(), quiet(if left > 0 { "To study".to_owned() } else { "To learn".to_owned() }))
        }
    }

    /// Where an assignment stands: its mark and badge.
    pub(super) fn assignment_standing(&self, li: usize, a: usize) -> (ui::Step, AnyElement) {
        let now = Utc::now();
        let today = chrono::Local::now().date_naive();
        let data = &self.library.lessons[li];
        let assignment = &data.assignments[a];
        let badge = |text: String, tone: ui::Tone| ui::Badge::new(text).tone(tone).into_any_element();
        if assignment.passed(data.lesson.mastery_threshold) {
            (
                ui::Step::Done,
                badge(assignment.score().map(percent).map_or("Passed".to_owned(), |s| format!("Passed · {s}")), ui::Tone::Success),
            )
        } else if assignment.redo_due(today).is_some() {
            (ui::Step::Partly, badge("Redo due".to_owned(), ui::Tone::Warning))
        } else if assignment.in_progress() {
            let label =
                assignment.parts_left().first().map_or("Hand it in".to_owned(), |n| format!("Part {n} of {}", assignment.parts.len()));
            (ui::Step::Partly, badge(label, ui::Tone::Warning))
        } else if assignment.waiting() {
            (ui::Step::Partly, badge("Handed in".to_owned(), ui::Tone::Neutral))
        } else if assignment.status == learn::assignment::Status::Assigned {
            let waits = data.assignment_waits_on(&self.scheduler, a, now).len();
            if waits == 0 {
                (ui::Step::ToDo, ui::Badge::new("Ready").tone(ui::Tone::Accent).solid().into_any_element())
            } else {
                (ui::Step::ToDo, badge(format!("After {}", count(waits, "skill", "skills")), ui::Tone::Neutral))
            }
        } else {
            (ui::Step::Partly, badge(assignment.status.label().to_owned(), ui::Tone::Neutral))
        }
    }

    /// The rail: today's work, in the queue's order (overdue in the warning
    /// colour), and the tutor's latest change.
    fn render_rail(&self, li: usize, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let now = Utc::now();
        let data = &self.library.lessons[li];
        let queue = self.queue_of(Some(li));
        let planned: u32 = queue.iter().map(|q| q.minutes).sum();
        let budget = data.lesson.minutes_per_day;
        let mut rows: Vec<AnyElement> = Vec::new();
        // The memories as one row, where the first of them is.
        let memories: Vec<usize> = queue.iter().filter_map(|q| if let Item::Memory(a) = q.item { Some(a) } else { None }).collect();
        let late = |due: Option<DateTime<Utc>>| due.filter(|d| now - *d >= chrono::Duration::hours(1)).map(|d| short_interval(now - d));
        let mut memories_shown = false;
        for (k, q) in queue.iter().enumerate() {
            let (icon, title, meta, overdue): (&'static str, String, String, bool) = match q.item {
                Item::Memory(_) if memories_shown => continue,
                Item::Memory(_) => {
                    memories_shown = true;
                    let names: Vec<String> = memories.iter().take(2).map(|&a| data.atoms[a].title.clone()).collect();
                    let more = memories.len().saturating_sub(2);
                    let overdue = memories.iter().filter_map(|&a| late(data.atoms[a].memory.due)).next();
                    let mut meta = names.join(", ");
                    if more > 0 {
                        meta.push_str(&format!(" and {more} more"));
                    }
                    if let Some(late) = &overdue {
                        meta = format!("Overdue by {late} · {meta}");
                    }
                    ("brain", format!("Review {}", count(memories.len(), "memory", "memories")), meta, overdue.is_some())
                }
                Item::Test(t) => {
                    let test = &data.tests[t];
                    if test.status == learn::test_atom::Status::Started {
                        let answered = test.questions.iter().filter(|q| q.is_answered()).count();
                        (
                            if test.kind == learn::test_atom::TestKind::Quiz { "list-checks" } else { "clipboard-list" },
                            format!("Continue {}", test.title),
                            format!("Left at {answered} of {} · {} min", test.questions.len(), q.minutes),
                            true,
                        )
                    } else if test.is_practice() {
                        let after = practice_after_label(data, t).map(|a| format!("After {a} · ")).unwrap_or_default();
                        ("pencil-line", test.title.clone(), format!("{after}{} min", q.minutes), false)
                    } else {
                        ("list-checks", format!("Take {}", test.title), format!("{} min", q.minutes), false)
                    }
                }
                Item::Assignment(a) => {
                    let assignment = &data.assignments[a];
                    let today = chrono::Local::now().date_naive();
                    let redo = assignment.redo_due(today).is_some();
                    let what = if assignment.in_progress() {
                        assignment
                            .parts_left()
                            .first()
                            .map_or("Hand it in".to_owned(), |n| format!("Part {n} of {}", assignment.parts.len()))
                    } else if redo {
                        "Redo due".to_owned()
                    } else {
                        "Start it".to_owned()
                    };
                    ("clipboard-check", assignment.heading.clone(), format!("{what} · {}", learn::lesson::minutes_label(q.minutes)), redo)
                }
                Item::Study { skill, content } => {
                    let item = &data.atoms[skill].content[content];
                    (
                        content_icon(item.kind),
                        data.atoms[skill].title.clone(),
                        format!("{} · {}", data.content_label(skill, content), learn::lesson::minutes_label(q.minutes)),
                        false,
                    )
                }
                Item::Skill(s) => ("target", data.atoms[s].title.clone(), "Due for a new check".to_owned(), true),
            };
            if rows.len() == TODAY_ROWS {
                break;
            }
            let item = q.item;
            rows.push(
                div()
                    .id(("learn-course-today", k))
                    .flex()
                    .items_start()
                    .gap_2p5()
                    .px_2()
                    .py_1p5()
                    .mx(px(-8.))
                    .rounded(ui::radius::LG)
                    .cursor_pointer()
                    .hover(move |s| s.bg(c.hover))
                    .child(div().pt(px(2.)).child(ui::Icon::new(icon).size(ui::IconSize::Sm).color(c.muted_foreground)))
                    .child(
                        div().flex_1().min_w_0().flex().flex_col().child(div().text_style(ui::Type::Body).child(title)).child(
                            div()
                                .text_style(ui::Type::Small)
                                .text_color(if overdue { c.warning } else { c.muted_foreground })
                                .line_clamp(2)
                                .child(meta),
                        ),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.open_queued(li, item, window, cx)))
                    .into_any_element(),
            );
        }
        let shown_items = rows.len() + memories.len().saturating_sub(1);
        let more = queue.len().saturating_sub(shown_items);
        let aside = match budget {
            Some(b) if planned > 0 => format!("≈ {} planned of {}", hours_label(planned), hours_label(b)),
            _ if planned > 0 => format!("≈ {} planned", hours_label(planned)),
            _ => String::new(),
        };
        let mut today = div().flex().flex_col().gap_1().child(rail_heading("Today", aside, c));
        if let Some(b) = budget.filter(|_| planned > 0) {
            today = today.child(div().pb_2().child(ui::Progress::new((planned as f32 / b.max(1) as f32).min(1.)).height(px(4.))));
        }
        if rows.is_empty() {
            today = today.child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child("Nothing left for today."));
        }
        today = today.children(rows).when(more > 0, |d| {
            d.child(
                div().pt_1().text_style(ui::Type::Small).text_color(c.muted_foreground).child(format!("and {more} more in course order")),
            )
        });
        let mut rail = div().flex().flex_col().gap_8().child(today);
        if let Some(memory) = self.render_memory_counts(li, c, cx) {
            rail = rail.child(memory);
        }
        // The tutor's latest change.
        let decisions = self.decisions.get(&data.lesson.path).cloned().unwrap_or_default();
        if let Some(latest) = decisions.iter().find(|d| !d.undone) {
            let total = decisions.iter().filter(|d| !d.undone).count();
            let id = latest.id.clone();
            let card = div()
                .flex()
                .flex_col()
                .gap_1()
                .px_3()
                .py_2p5()
                .rounded(ui::radius::LG)
                .border_1()
                .border_color(c.border)
                .child(div().text_style(ui::Type::BodyStrong).child(latest.title.replace("[[", "").replace("]]", "")))
                .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(latest.when.clone()))
                .child(
                    div()
                        .pt_1()
                        .flex()
                        .items_center()
                        .justify_between()
                        .when(latest.undoable, |d| {
                            d.child(
                                ui::Button::new("learn-course-latest-undo")
                                    .label("Undo")
                                    .leading(ui::Icon::new("undo-2"))
                                    .ghost()
                                    .small()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.course_tab = CHANGES;
                                        this.undo_confirm = Some(id.clone());
                                        cx.notify();
                                    })),
                            )
                        })
                        .child(text_link(
                            "learn-course-changes",
                            &count(total, "change", "changes"),
                            cx.listener(|this, _, _, cx| {
                                this.course_tab = CHANGES;
                                cx.notify();
                            }),
                        )),
                );
            rail =
                rail.child(div().flex().flex_col().gap_2().child(rail_heading("Latest change by the tutor", String::new(), c)).child(card));
        }
        rail.into_any_element()
    }

    /// The rail's Memory: counts only (docs/learn-language-courses.md,
    /// section 4): due today, taught but not started, coming back this
    /// week, missed last time, and leeches (at most five counted). Each
    /// opens the Cards tab filtered to it.
    fn render_memory_counts(&self, li: usize, c: ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        use learn::cards::{CardFilter, CardState};
        let data = &self.library.lessons[li];
        if !data.atoms.iter().any(|a| a.kind == Kind::Memory) {
            return None;
        }
        let summary = self.memory_summary_of(li);
        let due = self.queue_of(Some(li)).iter().filter(|q| matches!(q.item, Item::Memory(_))).count();
        let leeches = if summary.leeches.len() >= 5 { "5+".to_owned() } else { summary.leeches.len().to_string() };
        let cards = !data.decks.is_empty();
        let rows: [(&str, String, Option<CardFilter>, bool); 5] = [
            ("Due today", due.to_string(), Some(CardFilter::State(CardState::Due)), due > 0),
            ("Taught, not started", summary.taught_not_started.to_string(), Some(CardFilter::State(CardState::TaughtNotStarted)), false),
            ("Coming back this week", summary.this_week.to_string(), None, false),
            ("Missed last time", summary.missed.len().to_string(), None, false),
            ("Leeches", leeches, Some(CardFilter::Leech), !summary.leeches.is_empty()),
        ];
        let lesson = data.lesson.path.clone();
        let mut list = div().flex().flex_col().gap_px().child(rail_heading(
            "Memory",
            format!("{} of {} mastered", summary.mastered, summary.total),
            c,
        ));
        for (k, (label, n, filter, strong)) in rows.into_iter().enumerate() {
            let lesson = lesson.clone();
            let opens = cards && filter.is_some();
            list = list.child(
                div()
                    .id(("learn-course-memory", k))
                    .relative()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .mx(px(-8.))
                    .rounded(ui::radius::LG)
                    .when(opens, |d| {
                        d.cursor_pointer()
                            .hover(move |s| s.bg(c.hover))
                            .on_click(cx.listener(move |this, _, _, cx| this.show_cards(&lesson, None, None, filter, cx)))
                    })
                    .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(label))
                    .child(
                        div()
                            .text_style(ui::Type::BodyStrong)
                            .tabular_nums()
                            .text_color(if strong && k == 4 {
                                c.danger
                            } else if strong {
                                c.warning
                            } else {
                                c.foreground
                            })
                            .child(n),
                    )
                    .child(super::cards_view::probe(&self.cards.targets, format!("memory:{label}"))),
            );
        }
        Some(list.into_any_element())
    }

    /// Does a next step (`LessonData::next_step`): opens what it names.
    pub(super) fn take_step(&mut self, li: usize, step: learn::library::Step, window: &mut Window, cx: &mut Context<Self>) {
        use learn::library::Step;
        let Some(data) = self.library.lessons.get(li) else { return };
        match step {
            Step::ContinueTest(t) | Step::TakeTest(t) | Step::Recheck { test: t, .. } | Step::Practice { test: t, .. } => {
                let path = data.tests[t].path.clone();
                self.start_test(&path, window, cx);
            }
            Step::ContinueAssignment { assignment: a, .. }
            | Step::HandIn(a)
            | Step::Redo { assignment: a, .. }
            | Step::StartAssignment(a) => {
                let path = data.assignments[a].path.clone();
                self.open_assignment(&path, window, cx);
            }
            Step::Review(_) => self.start_review(Some(li), window, cx),
            Step::Study { skill, content } => self.open_queued(li, Item::Study { skill, content }, window, cx),
            Step::Learn(s) => {
                let path = data.atoms[s].path.clone();
                self.open_skill(&path, window, cx);
            }
            Step::WaitingForGrades { tests, assignments } => {
                if let Some(&a) = assignments.first() {
                    let path = data.assignments[a].path.clone();
                    self.open_assignment(&path, window, cx);
                } else if let Some(&t) = tests.first() {
                    let path = data.tests[t].path.clone();
                    self.start_test(&path, window, cx);
                }
            }
        }
    }

    /// Opens what a row of today's work names.
    fn open_queued(&mut self, li: usize, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        let Some(data) = self.library.lessons.get(li) else { return };
        match item {
            Item::Memory(_) => self.start_review(Some(li), window, cx),
            Item::Test(t) => {
                let path = data.tests[t].path.clone();
                self.start_test(&path, window, cx);
            }
            Item::Assignment(a) => {
                let path = data.assignments[a].path.clone();
                self.open_assignment(&path, window, cx);
            }
            Item::Study { skill, content } => {
                let path = data.atoms[skill].path.clone();
                self.open_skill_at(&path, content, window, cx);
            }
            Item::Skill(s) => {
                let path = data.atoms[s].path.clone();
                self.open_skill(&path, window, cx);
            }
        }
    }

    /// Assignments: grouped by where they stand, each with its unit, the
    /// skills it needs (passed of all), its time, its standing and score.
    fn render_assignments_tab(&self, li: usize, units: &[UnitSummary], inner: f32, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        // Narrow: unit, skills and time join the line under the title.
        let wide = inner >= WIDE_TABLE;
        let now = Utc::now();
        let today = chrono::Local::now().date_naive();
        let data = &self.library.lessons[li];
        if data.assignments.is_empty() {
            return empty(c, "No assignments yet. The tutor makes them from the course's own exercises as it plans the course.");
        }
        let threshold = data.lesson.mastery_threshold;
        let unit_of = |a: usize| units.iter().position(|u| u.assignments.contains(&a));
        let group = |a: &learn::assignment::Assignment, i: usize| -> usize {
            if a.passed(threshold) || a.status == learn::assignment::Status::Done {
                3
            } else if a.in_progress() || a.redo_due(today).is_some() || a.waiting() || a.status != learn::assignment::Status::Assigned {
                0
            } else if data.assignment_waits_on(&self.scheduler, i, now).is_empty() {
                1
            } else {
                2
            }
        };
        let names = ["In progress", "Ready to start", "Waiting on skills", "Done"];
        let mut order: Vec<usize> = (0..data.assignments.len()).collect();
        order.sort_by_key(|&i| (group(&data.assignments[i], i), unit_of(i).unwrap_or(usize::MAX), i));
        let mut table = div().max_w(px(1000.)).flex().flex_col();
        table = table.child(if wide {
            table_row(
                c,
                true,
                [
                    cell("Assignment", None),
                    cell("Unit", Some(56.)),
                    cell("Skills", Some(150.)),
                    cell("Time", Some(90.)),
                    cell("Standing", Some(140.)),
                    cell("Score", Some(64.)),
                ],
            )
        } else {
            table_row(c, true, [cell("Assignment", None), cell("Standing", Some(140.)), cell("Score", Some(64.))])
        });
        let mut last = None;
        for i in order {
            let a = &data.assignments[i];
            let g = group(a, i);
            if last != Some(g) {
                table = table.child(
                    div()
                        .pt_5()
                        .pb_1p5()
                        .text_style(ui::Type::Caption)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.muted_foreground)
                        .child(names[g].to_uppercase()),
                );
                last = Some(g);
            }
            let tested: Vec<usize> = a.tests.iter().filter_map(|s| data.atom_named(s)).collect();
            let passed = tested.iter().filter(|&&s| data.is_set_aside(&self.scheduler, s, now)).count();
            let (_, badge) = self.assignment_standing(li, i);
            let mut meta = vec![count(a.parts.len(), "part", "parts")];
            if a.help == learn::assignment::HelpMode::HintsOnly {
                meta.push("hints only".to_owned());
            }
            if a.capstone {
                meta.push("capstone".to_owned());
            }
            if !wide {
                meta.insert(0, unit_of(i).map_or("No unit".to_owned(), |u| format!("Unit {}", u + 1)));
                meta.push(format!("{passed} of {} skills passed", tested.len()));
                if let Some(m) = a.minutes {
                    meta.push(hours_label(m));
                }
            }
            let path = a.path.clone();
            table = table.child(
                div()
                    .id(("learn-course-assignment", i))
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_2()
                    .py_2p5()
                    .border_t_1()
                    .border_color(c.border)
                    .cursor_pointer()
                    .hover(move |s| s.bg(c.hover))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().truncate().text_style(ui::Type::Body).child(a.heading.clone()))
                            .child(div().truncate().text_style(ui::Type::Small).text_color(c.muted_foreground).child(meta.join(" · "))),
                    )
                    .when(wide, |d| {
                        d.child(fixed(56., c.muted_foreground, unit_of(i).map_or("—".to_owned(), |u| (u + 1).to_string())))
                            .child(fixed(150., c.muted_foreground, format!("{passed} of {} passed", tested.len())))
                            .child(fixed(90., c.muted_foreground, a.minutes.map_or("—".to_owned(), hours_label)))
                    })
                    .child(div().w(px(140.)).flex_none().flex().child(badge))
                    .child(
                        div()
                            .w(px(64.))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .text_style(ui::Type::Body)
                            .tabular_nums()
                            .child(a.score().map_or("—".to_owned(), percent)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.open_assignment(&path, window, cx))),
            );
        }
        table.into_any_element()
    }

    /// Grades: what counts toward the grade, item by item, beside the
    /// grade's parts with their weights and what holds it back.
    fn render_grades_tab(&self, li: usize, inner: f32, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let now = Utc::now();
        let data = &self.library.lessons[li];
        if data.atoms.is_empty() && data.assignments.is_empty() {
            return empty(c, "Nothing graded yet.");
        }
        let threshold = data.lesson.mastery_threshold;
        let mut table = div().flex_1().min_w_0().flex().flex_col();
        table = table.child(table_row(c, true, [cell("Item", None), cell("Standing", Some(170.)), cell("Score", Some(64.))]));
        let group = |name: &str| {
            div()
                .pt_5()
                .pb_1p5()
                .text_style(ui::Type::Caption)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c.muted_foreground)
                .child(name.to_uppercase())
        };
        let line = |id: (&'static str, usize),
                    title: String,
                    meta: String,
                    standing: String,
                    score: Option<f32>,
                    path: String,
                    assignment: bool,
                    cx: &mut Context<Self>| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_3()
                .px_2()
                .py_2()
                .border_t_1()
                .border_color(c.border)
                .cursor_pointer()
                .hover(move |s| s.bg(c.hover))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().truncate().text_style(ui::Type::Body).child(title))
                        .when(!meta.is_empty(), |d| {
                            d.child(div().truncate().text_style(ui::Type::Small).text_color(c.muted_foreground).child(meta))
                        }),
                )
                .child(fixed(170., c.muted_foreground, standing))
                .child(
                    div()
                        .w(px(64.))
                        .flex_none()
                        .flex()
                        .justify_end()
                        .text_style(ui::Type::Body)
                        .tabular_nums()
                        .text_color(if score.is_some_and(|s| s >= threshold - 1e-4) { c.success } else { c.foreground })
                        .child(score.map_or("—".to_owned(), percent)),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if assignment { this.open_assignment(&path, window, cx) } else { this.open_skill(&path, window, cx) }
                }))
        };
        if !data.assignments.is_empty() {
            table = table.child(group("Assignments"));
            for (i, a) in data.assignments.iter().enumerate() {
                let standing = if a.passed(threshold) {
                    "Passed".to_owned()
                } else if a.waiting() {
                    "Handed in".to_owned()
                } else {
                    a.status.label().to_owned()
                };
                let meta = if a.capstone {
                    "Capstone".to_owned()
                } else {
                    a.attempts.last().map(|t| format!("Attempt {}", t.number)).unwrap_or_default()
                };
                table = table.child(line(
                    ("learn-grade-assignment", i),
                    a.heading.clone(),
                    meta,
                    standing,
                    a.score(),
                    a.path.clone(),
                    true,
                    cx,
                ));
            }
        }
        let measured: Vec<usize> = data.skill_order().into_iter().filter(|&s| data.measure(s).has_evidence()).collect();
        table = table.child(group("Checks"));
        if measured.is_empty() {
            table = table.child(
                div()
                    .px_2()
                    .py_2()
                    .border_t_1()
                    .border_color(c.border)
                    .text_style(ui::Type::Small)
                    .text_color(c.muted_foreground)
                    .child("No skill measured yet: checks, placements and assignments measure them."),
            );
        }
        for (k, &s) in measured.iter().enumerate() {
            let standing = if data.is_passed(&self.scheduler, s, now) {
                "Passed"
            } else if data.is_placed(s) {
                "Placed"
            } else {
                "Not passed yet"
            };
            let m = data.measure(s);
            let meta = format!("Likely {}–{}", percent(m.low), percent(m.high));
            table = table.child(line(
                ("learn-grade-skill", k),
                data.atoms[s].title.clone(),
                meta,
                standing.to_owned(),
                Some(data.mastery(&self.scheduler, s, now)),
                data.atoms[s].path.clone(),
                false,
                cx,
            ));
        }
        let unmeasured = data.atoms.iter().filter(|a| a.kind == Kind::Skill).count() - measured.len();
        if unmeasured > 0 && !measured.is_empty() {
            table = table.child(
                div()
                    .px_2()
                    .py_2()
                    .border_t_1()
                    .border_color(c.border)
                    .text_style(ui::Type::Small)
                    .text_color(c.muted_foreground)
                    .child(format!("and {} not measured yet, which count as 0", count(unmeasured, "skill", "skills"))),
            );
        }
        let weights = self.render_grade(li, c);
        if inner >= TWO_COLUMNS {
            div()
                .flex()
                .items_start()
                .gap(px(36.))
                .child(table)
                .child(div().w(px(RAIL_WIDTH + 20.)).flex_none().child(weights))
                .into_any_element()
        } else {
            div().flex().flex_col().gap_6().child(weights).child(table).into_any_element()
        }
    }

    /// Skills: each unit's skills with their mastery against the bars, and
    /// where each stands.
    fn render_skills_tab(&self, li: usize, units: &[UnitSummary], c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let data = &self.library.lessons[li];
        let mut groups: Vec<(String, Vec<usize>)> = units
            .iter()
            .enumerate()
            .map(|(u, unit)| {
                (
                    format!("Unit {} · {}", u + 1, unit.name(data, u)),
                    unit.entries
                        .iter()
                        .filter_map(|e| if let Entry::Atom(a) = e { Some(*a) } else { None })
                        .filter(|&a| data.atoms[a].kind == Kind::Skill)
                        .collect(),
                )
            })
            .collect();
        let listed: Vec<usize> = groups.iter().flat_map(|(_, s)| s.clone()).collect();
        let rest: Vec<usize> = data.skill_order().into_iter().filter(|s| !listed.contains(s)).collect();
        if !rest.is_empty() {
            groups.push((if groups.is_empty() { "Skills".to_owned() } else { "Not in a unit".to_owned() }, rest));
        }
        if groups.iter().all(|(_, s)| s.is_empty()) {
            return empty(c, "No skills yet.");
        }
        // The rows, in views of their own (`course_rows`).
        let mut rows = Vec::new();
        let mut n = 0usize;
        for (name, skills) in groups.into_iter().filter(|(_, s)| !s.is_empty()) {
            rows.push(CourseRow::SkillsHeading(name));
            for s in skills {
                rows.push(CourseRow::SkillsRow { atom: s, n });
                n += 1;
            }
        }
        div().max_w(px(900.)).flex().flex_col().children(self.row_chunks(li, None, rows, cx)).into_any_element()
    }

    /// A row of the Skills tab: the skill's mark, its title, its mastery
    /// against the bars and its badge. A click opens its page.
    pub(super) fn skills_tab_row(&self, li: usize, s: usize, n: usize, c: ui::Colors, on: &On) -> AnyElement {
        let now = Utc::now();
        let data = &self.library.lessons[li];
        let (step, _, badge) = self.skill_standing(li, s, self.current_skill_of(li), c);
        let m = data.measure(s);
        let path = data.atoms[s].path.clone();
        let meter = if m.has_evidence() {
            ui::RangeMeter::new(m.estimate, m.low, m.high)
                .height(px(4.))
                .tone(if data.is_set_aside(&self.scheduler, s, now) { ui::Tone::Success } else { ui::Tone::Accent })
                .mark(learn::measure::PASS_BAR, "pass")
                .mark(data.lesson.mastery_threshold, "mastery")
                .into_any_element()
        } else {
            div().text_style(ui::Type::Small).text_color(c.muted_foreground).child("not measured").into_any_element()
        };
        div()
            .id(("learn-course-skill", n))
            .flex()
            .items_center()
            .gap_3()
            .px_2()
            .py_2()
            .border_t_1()
            .border_color(c.border)
            .cursor_pointer()
            .hover(move |st| st.bg(c.hover))
            .child(ui::StepMark::new(step))
            .child(div().flex_1().min_w_0().truncate().text_style(ui::Type::Body).child(data.atoms[s].title.clone()))
            .child(div().w(px(150.)).flex_none().child(meter))
            .child(div().w(px(110.)).flex_none().flex().justify_end().child(badge))
            .on_click(on.click(move |this, _, window, cx| this.open_skill(&path, window, cx)))
            .into_any_element()
    }

    /// Verification runs: the unit popup's unit (its index and name) and
    /// its rows' titles, as the popup shows them.
    pub fn unit_popup_for_test(&self) -> Option<(usize, String, Vec<String>)> {
        let li = self.lesson_index()?;
        let now = Utc::now();
        let data = &self.library.lessons[li];
        let units = data.units(&self.scheduler, now);
        let u = data.current_unit(&units, &self.scheduler, now)?;
        let rows = units[u]
            .entries
            .iter()
            .filter_map(|e| match *e {
                Entry::Atom(a) if data.atoms[a].kind == Kind::Skill => Some(data.atoms[a].title.clone()),
                Entry::Atom(_) => None,
                Entry::Assignment(a) => Some(data.assignments[a].heading.clone()),
            })
            .collect();
        Some((u, units[u].name(data, u), rows))
    }

    /// Verification runs: opens or closes the lesson list's drawer.
    pub fn set_list_open_for_test(&mut self, open: bool, cx: &mut Context<Self>) {
        self.list_open = open;
        cx.notify();
    }

    /// Verification runs: shows a tab of the course page.
    pub fn set_course_tab_for_test(&mut self, tab: usize, cx: &mut Context<Self>) {
        self.course_tab = tab;
        cx.notify();
    }

    /// The lesson's grade: the total against its threshold, each part as a
    /// small bar with its weight, and the part holding it back named.
    pub(super) fn render_grade(&self, li: usize, c: ui::Colors) -> Div {
        let now = Utc::now();
        let data = &self.library.lessons[li];
        let grade = data.grade(&self.scheduler, now);
        let tone = if grade.finished { c.success } else { c.foreground };
        let mut parts = div().flex().flex_wrap().gap_x_6().gap_y_3();
        for p in grade.parts.iter().filter(|p| p.score.is_some()) {
            let score = p.score.unwrap_or(0.);
            let holding = grade.holding_back == Some(p.part);
            let weight = format!("{} of the grade{}", percent(p.share), if p.required { " · required" } else { "" });
            parts = parts.child(
                div()
                    .flex_1()
                    .min_w(px(150.))
                    .max_w(px(240.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_style(ui::Type::Small)
                                    .text_color(if holding { c.foreground } else { c.muted_foreground })
                                    .font_weight(if holding { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                    .child(p.part.label().to_owned()),
                            )
                            .child(div().flex_none().text_style(ui::Type::Small).tabular_nums().child(percent(score))),
                    )
                    .child(div().text_style(ui::Type::Caption).text_color(c.muted_foreground).tabular_nums().child(weight))
                    .child(ui::Progress::new(score).height(px(3.)).tone(if score >= grade.threshold - 1e-4 {
                        ui::Tone::Success
                    } else if holding {
                        ui::Tone::Warning
                    } else {
                        ui::Tone::Accent
                    })),
            );
        }
        let held_back = grade.holding_back.and_then(|part| {
            let p = grade.parts.iter().find(|p| p.part == part)?;
            // "Assignments give 22 of their 71 points so far: Idle work isn't handed in."
            let plural = p.part.label().ends_with('s');
            Some(format!(
                "{} {} {} of {} {} points so far: {}",
                p.part.label(),
                if plural { "give" } else { "gives" },
                (p.share * p.score.unwrap_or(0.) * 100.).round(),
                (p.share * 100.).round(),
                if plural { "their" } else { "its" },
                self.holding_reason(li, part)
            ))
        });
        let unpassed = (grade.total >= grade.threshold - 1e-4 && !grade.unpassed.is_empty()).then(|| {
            let names: Vec<String> = grade.unpassed.iter().map(|&a| data.assignments[a].heading.clone()).collect();
            format!("The grade is there; to finish, {} must pass (from an unaided attempt or a redo).", names.join(", "))
        });
        let line = if grade.finished {
            Some("Finished: the grade reaches its bar and the required assignments pass.".to_owned())
        } else {
            unpassed.or(held_back)
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .px_4()
            .py_3()
            .rounded(ui::radius::LG)
            .border_1()
            .border_color(c.border)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x_4()
                    .gap_y_2()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap_2()
                            .child(div().text_style(ui::Type::Heading).tabular_nums().text_color(tone).child(percent(grade.total)))
                            .child(
                                div()
                                    .text_style(ui::Type::Small)
                                    .text_color(c.muted_foreground)
                                    .tabular_nums()
                                    .child(format!("of {} to finish", percent(grade.threshold))),
                            ),
                    )
                    .child(
                        div().flex_1().min_w(px(160.)).child(
                            ui::RangeMeter::new(grade.total, grade.total, grade.total)
                                .tone(if grade.finished { ui::Tone::Success } else { ui::Tone::Accent })
                                .mark(grade.threshold, "finish"),
                        ),
                    ),
            )
            .child(parts)
            .when_some(line, |d, line| d.child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(line)))
    }

    /// Why a part holds the grade back, in a few words.
    fn holding_reason(&self, li: usize, part: learn::lesson::GradePart) -> String {
        use learn::lesson::GradePart;
        let now = Utc::now();
        let data = &self.library.lessons[li];
        let threshold = data.lesson.mastery_threshold;
        match part {
            GradePart::Assignments | GradePart::Capstone => {
                let capstone = part == GradePart::Capstone;
                let mut weakest: Vec<&learn::assignment::Assignment> = data.assignments.iter().filter(|a| a.capstone == capstone).collect();
                weakest.sort_by(|a, b| a.score().unwrap_or(0.).total_cmp(&b.score().unwrap_or(0.)));
                match weakest.first() {
                    Some(a) => match (a.status, a.score()) {
                        (learn::assignment::Status::Assigned, _) => format!("{} not started", a.heading),
                        (_, None) if a.waiting() => format!("{} waiting for grades", a.heading),
                        (_, None) => format!("{} not handed in", a.heading),
                        (_, Some(s)) if a.redo.is_some() => format!("{} at {}, its redo due", a.heading, percent(s)),
                        (_, Some(s)) if s < threshold => format!("{} at {}", a.heading, percent(s)),
                        (_, Some(_)) => format!("{} not passed unaided yet", a.heading),
                    },
                    None => "nothing in it yet".to_owned(),
                }
            }
            GradePart::Checks => {
                let low: Vec<(usize, f32)> = (0..data.atoms.len())
                    .filter(|&i| data.atoms[i].kind == Kind::Skill)
                    .map(|i| (i, data.mastery(&self.scheduler, i, now)))
                    .filter(|(_, m)| *m < threshold)
                    .collect();
                let unmeasured = low.iter().filter(|(i, _)| !data.measure(*i).has_evidence()).count();
                match low.iter().min_by(|a, b| a.1.total_cmp(&b.1)) {
                    Some(_) if unmeasured > 0 => format!("{} not measured yet", count(unmeasured, "skill", "skills")),
                    Some((i, m)) => format!("{} at {}", data.atoms[*i].title, percent(*m)),
                    None => "skills still to hold a week".to_owned(),
                }
            }
            GradePart::Memory => {
                let summary = self.memory_summary_of(li);
                format!("{} of {} memories mastered", summary.mastered, summary.total)
            }
        }
    }

    /// The one next step, from `LessonData::next_step`.
    fn render_next_step(&self, li: usize, due: usize, unit: Option<usize>, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        use learn::library::Step;
        let now = Utc::now();
        let data = &self.library.lessons[li];
        let step = self.next_step_of(li);
        let finished = data.lesson.status == learn::lesson::Status::Done;
        let lesson_path = data.lesson.path.clone();
        let button =
            |label: String, icon: &'static str| ui::Button::new("learn-dash-next").label(label).leading(ui::Icon::new(icon)).primary();
        let (heading, detail, action, fraction): (String, String, Option<AnyElement>, Option<f32>) = match step.clone() {
            None if data.atoms.is_empty() && data.assignments.is_empty() => {
                let open = ui::Button::new("learn-dash-next")
                    .label("Open the tutor")
                    .leading(ui::Icon::new("messages-square"))
                    .primary()
                    .on_click(cx.listener(|this, _, _, cx| this.open_tutor_pane(cx)));
                (
                    "The tutor is still making this lesson".to_owned(),
                    "Its skills, content and assignments appear here as its agents write them".to_owned(),
                    Some(open.into_any_element()),
                    None,
                )
            }
            None if finished => {
                let grade = data.grade(&self.scheduler, now);
                (
                    "Lesson finished".to_owned(),
                    format!("Grade {}. Its memories and skills come back when they're due, so they stay held.", percent(grade.total)),
                    None,
                    None,
                )
            }
            None => (
                "All caught up".to_owned(),
                "Skills come back for a re-check when they're due, memories when you're about to forget them".to_owned(),
                None,
                None,
            ),
            Some(step) => {
                let label = data.step_label(&step);
                match step {
                    Step::ContinueTest(t) => {
                        let test = &data.tests[t];
                        let answered = test.questions.iter().filter(|q| q.is_answered()).count();
                        let path = test.path.clone();
                        (
                            label,
                            format!("Left at {answered} of {} answered · about {} min left", test.questions.len(), test.minutes()),
                            Some(
                                button("Continue".into(), "play")
                                    .on_click(cx.listener(move |this, _, window, cx| this.start_test(&path, window, cx)))
                                    .into_any_element(),
                            ),
                            Some(answered as f32 / test.questions.len().max(1) as f32),
                        )
                    }
                    Step::ContinueAssignment { assignment, part, parts } => {
                        let a = &data.assignments[assignment];
                        let path = a.path.clone();
                        let detail = part
                            .and_then(|n| a.part(n))
                            .map(|p| {
                                format!(
                                    "{} · about {} min · stop when {}",
                                    p.title,
                                    a.part_minutes(p.number),
                                    p.stop_when.trim_end_matches('.')
                                )
                            })
                            .unwrap_or_default();
                        let done = parts.saturating_sub(a.parts_left().len());
                        // A redo covers some parts: name the part, not "2 of 1".
                        let redo = a.open_attempt().is_some_and(|t| t.kind == learn::assignment::AttemptKind::Redo);
                        let label = match part {
                            Some(n) if redo => format!("Continue the redo of {} · part {n}", a.heading),
                            Some(n) => format!("Continue {} · part {n} of {parts}", a.heading),
                            None => label,
                        };
                        (
                            label,
                            detail,
                            Some(
                                button("Continue".into(), "play")
                                    .on_click(cx.listener(move |this, _, window, cx| this.open_assignment(&path, window, cx)))
                                    .into_any_element(),
                            ),
                            Some(done as f32 / parts.max(1) as f32),
                        )
                    }
                    Step::HandIn(a) => {
                        let path = data.assignments[a].path.clone();
                        (
                            label,
                            "Every check passes: hand it in for grading".to_owned(),
                            Some(
                                button("Hand in".into(), "send")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_assignment(&path, window, cx);
                                        this.toggle_hand_in(cx);
                                    }))
                                    .into_any_element(),
                            ),
                            None,
                        )
                    }
                    Step::Redo { assignment, .. } => {
                        let path = data.assignments[assignment].path.clone();
                        (
                            label,
                            "Cold, in a fresh copy of the starter files: it shows you can do it alone".to_owned(),
                            Some(
                                button("Redo".into(), "rotate-ccw")
                                    .on_click(cx.listener(move |this, _, window, cx| this.open_assignment(&path, window, cx)))
                                    .into_any_element(),
                            ),
                            None,
                        )
                    }
                    Step::Recheck { test, minutes } => {
                        let t = &data.tests[test];
                        let path = t.path.clone();
                        let detail = match t.kind {
                            learn::test_atom::TestKind::Placement => {
                                format!("A placement: each question chosen from your answers · up to {minutes} min")
                            }
                            learn::test_atom::TestKind::Diagnostic => format!("A diagnostic · about {minutes} min"),
                            _ if t.targets.is_empty() => format!("New questions on {} · {minutes} min", t.tests.join(", ")),
                            _ => format!("Aims at {} · {minutes} min", t.targets.join("; ")),
                        };
                        let verb = if t.kind == learn::test_atom::TestKind::Placement { "Start" } else { "Take it" };
                        (
                            label,
                            detail,
                            Some(
                                button(verb.into(), "clipboard-check")
                                    .on_click(cx.listener(move |this, _, window, cx| this.start_test(&path, window, cx)))
                                    .into_any_element(),
                            ),
                            None,
                        )
                    }
                    Step::Review(n) => (
                        label,
                        format!("{} to recall today", count(n.max(due), "memory", "memories")),
                        Some(
                            button("Review".into(), "play")
                                .on_click(cx.listener(move |this, _, window, cx| this.start_review(Some(li), window, cx)))
                                .into_any_element(),
                        ),
                        None,
                    ),
                    Step::Study { skill, content } => {
                        let atom = &data.atoms[skill];
                        let item = &atom.content[content];
                        let path = atom.path.clone();
                        let minutes = item.minutes.map(|m| format!(" · {m} min")).unwrap_or_default();
                        let (verb, icon) = match item.kind {
                            learn::atom::ContentKind::Video => ("Watch", "circle-play"),
                            learn::atom::ContentKind::Audio => ("Listen", "headphones"),
                            learn::atom::ContentKind::CodeAlong => ("Code along", "square-terminal"),
                            _ => ("Read", "book-open"),
                        };
                        (
                            label,
                            format!("For {}{minutes}", atom.title),
                            Some(
                                button(verb.into(), icon)
                                    .on_click(cx.listener(move |this, _, window, cx| this.open_skill(&path, window, cx)))
                                    .into_any_element(),
                            ),
                            None,
                        )
                    }
                    Step::Practice { test, minutes } => {
                        let t = &data.tests[test];
                        let path = t.path.clone();
                        let after = practice_after_label(data, test).map(|a| format!("Right after {a} · ")).unwrap_or_default();
                        let detail = format!(
                            "{after}{} · {minutes} min · practice: it doesn't count toward mastery, and misses come back for review",
                            count(t.questions.len(), "question", "questions")
                        );
                        (
                            label,
                            detail,
                            Some(
                                button("Practice".into(), "pencil-line")
                                    .on_click(cx.listener(move |this, _, window, cx| this.start_test(&path, window, cx)))
                                    .into_any_element(),
                            ),
                            None,
                        )
                    }
                    Step::TakeTest(t) => {
                        let test = &data.tests[t];
                        let path = test.path.clone();
                        (
                            label,
                            format!("Measures {} · about {} min", test.tests.join(", "), test.minutes()),
                            Some(
                                button("Take it".into(), "play")
                                    .on_click(cx.listener(move |this, _, window, cx| this.start_test(&path, window, cx)))
                                    .into_any_element(),
                            ),
                            None,
                        )
                    }
                    Step::StartAssignment(a) => {
                        let assignment = &data.assignments[a];
                        let path = assignment.path.clone();
                        (
                            label,
                            format!(
                                "{} · {}",
                                count(assignment.parts.len(), "part", "parts"),
                                assignment
                                    .minutes
                                    .map(learn::lesson::minutes_label)
                                    .unwrap_or_else(|| format!("about {} min", assignment.next_minutes()))
                            ),
                            Some(
                                button("Start".into(), "hammer")
                                    .on_click(cx.listener(move |this, _, window, cx| this.open_assignment(&path, window, cx)))
                                    .into_any_element(),
                            ),
                            None,
                        )
                    }
                    Step::Learn(s) => {
                        let path = data.atoms[s].path.clone();
                        let ask = ui::Button::new("learn-dash-next")
                            .label("Ask the tutor")
                            .leading(ui::Icon::new("messages-square"))
                            .outline()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.ask_tutor_about(&path, "the dashboard's next step: it has no content or check yet", false, cx)
                            }));
                        (label, "It has no content or check yet: the tutor writes them".to_owned(), Some(ask.into_any_element()), None)
                    }
                    Step::WaitingForGrades { tests, assignments } => {
                        let mut names: Vec<String> = assignments.iter().map(|&a| data.assignments[a].heading.clone()).collect();
                        names.extend(tests.iter().map(|&t| data.tests[t].title.clone()));
                        let first = assignments
                            .first()
                            .map(|&a| (data.assignments[a].path.clone(), true))
                            .or_else(|| tests.first().map(|&t| (data.tests[t].path.clone(), false)));
                        let action = first.map(|(path, assignment)| {
                            ui::Button::new("learn-dash-next")
                                .label("Grade it myself")
                                .leading(ui::Icon::new("check"))
                                .outline()
                                .tooltip("You can grade written work yourself meanwhile; the tutor's grade replaces yours")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if assignment { this.open_assignment(&path, window, cx) } else { this.start_test(&path, window, cx) }
                                }))
                                .into_any_element()
                        });
                        (
                            label,
                            format!("{} handed in: {}", if names.len() == 1 { "One is" } else { "These are" }, names.join(", ")),
                            action,
                            None,
                        )
                    }
                }
            }
        };
        let _ = lesson_path;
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
                    .flex_wrap()
                    .items_center()
                    .gap_x_4()
                    .gap_y_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(240.))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_style(ui::Type::Title).child(heading))
                            .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(inline_markdown(
                                &match unit {
                                    Some(u) if !detail.is_empty() => format!("Up next in Unit {} · {detail}", u + 1),
                                    Some(u) => format!("Up next in Unit {}", u + 1),
                                    None => detail,
                                },
                                c,
                            ))),
                    )
                    .children(action.map(|a| div().flex_none().child(a))),
            )
            .children(fraction.map(|f| ui::Progress::new(f).height(px(3.))))
            .into_any_element()
    }

    /// Verification runs: what the course page shows of a lesson: the
    /// explainer rows, the page of them shown, the working and last skill
    /// (titles), and the memories to recall today.
    pub fn course_for_test(&self) -> Option<CourseReport> {
        let li = self.lesson_index()?;
        let now = Utc::now();
        let data = &self.library.lessons[li];
        let rows = self.explainer_rows(data);
        let current = data.current_skill(&self.scheduler, now);
        let read = self.read_times(data);
        let last = data.last_skill(&read).map(|(i, _)| data.atoms[i].title.clone());
        Some(CourseReport {
            unit: data.current_unit(&data.units(&self.scheduler, now), &self.scheduler, now),
            rows,
            current: current.map(|i| data.atoms[i].title.clone()),
            last,
            memories_today: self.library.queue(&self.scheduler, now, Some(li)).iter().filter(|q| matches!(q.item, Item::Memory(_))).count(),
            summary: data.memory_summary(&self.scheduler, now),
        })
    }
}

/// What a verification run reads of the course page.
#[derive(Clone, Debug)]
pub struct CourseReport {
    pub rows: Vec<ExplainerRow>,
    /// The unit Home shows (from 0).
    pub unit: Option<usize>,
    pub current: Option<String>,
    pub last: Option<String>,
    pub memories_today: usize,
    pub summary: learn::library::MemorySummary,
}

/// What a next step is about, as an outline entry (a review: nothing).
fn step_entry(data: &LessonData, step: &learn::library::Step) -> Option<Entry> {
    use learn::library::Step;
    match step {
        Step::Study { skill, .. } | Step::Learn(skill) => Some(Entry::Atom(*skill)),
        Step::ContinueTest(t) | Step::TakeTest(t) | Step::Recheck { test: t, .. } | Step::Practice { test: t, .. } => {
            data.tests[*t].tests.iter().find_map(|s| data.atom_named(s)).map(Entry::Atom)
        }
        Step::ContinueAssignment { assignment: a, .. } | Step::HandIn(a) | Step::Redo { assignment: a, .. } | Step::StartAssignment(a) => {
            Some(Entry::Assignment(*a))
        }
        Step::Review(_) | Step::WaitingForGrades { .. } => None,
    }
}

/// The content item a practice follows, as its study step names it
/// ("Read S02 NeetCode Python Cheat Sheet · § Math").
pub(super) fn practice_after_label(data: &LessonData, test: usize) -> Option<String> {
    let t = data.tests.get(test)?;
    let review_of = t.review_of.as_deref().and_then(|r| data.test_named(r));
    let t = review_of.map_or(t, |p| &data.tests[p]);
    let skill = t.tests.iter().find_map(|s| data.atom_named(s))?;
    let content = data.atoms[skill].content_named(t.after.as_deref()?)?;
    Some(data.content_label(skill, content))
}

/// The goal's first line, for the header (the note keeps the rest).
fn goal_line(goal: &str) -> String {
    goal.trim().lines().find(|l| !l.trim().is_empty() && !l.starts_with('#')).unwrap_or_default().trim().to_owned()
}

/// Minutes as the page says them: "45 min", "1 h 50 min", "34 h".
fn hours_label(minutes: u32) -> String {
    match minutes {
        0..60 => format!("{minutes} min"),
        60..600 if minutes % 60 == 0 => format!("{} h", minutes / 60),
        60..600 => format!("{} h {} min", minutes / 60, minutes % 60),
        _ => format!("{} h", (minutes + 30) / 60),
    }
}

/// A content item's icon.
fn content_icon(kind: learn::atom::ContentKind) -> &'static str {
    match kind {
        learn::atom::ContentKind::Video => "circle-play",
        learn::atom::ContentKind::Audio => "headphones",
        learn::atom::ContentKind::CodeAlong => "square-terminal",
        learn::atom::ContentKind::Explainer => "file-text",
        learn::atom::ContentKind::Reading => "book-open",
    }
}

/// A section of Home: its title and a line beside it, a link at the right, its body.
fn section(title: &'static str, line: String, action: Option<AnyElement>, body: AnyElement, c: ui::Colors) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2p5()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_4()
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap_2p5()
                        .min_w_0()
                        .child(div().flex_none().text_style(ui::Type::BodyStrong).child(title))
                        .child(div().min_w_0().truncate().text_style(ui::Type::Small).text_color(c.muted_foreground).child(line)),
                )
                .children(action),
        )
        .child(body)
}

/// A small link-like button ("All units", "5 changes").
fn text_link(id: &'static str, label: &str, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> AnyElement {
    ui::Button::new(id).label(label.to_owned()).trailing_icon("arrow-right").link().small().on_click(handler).into_any_element()
}

/// The rail's section heading, with a note at its right.
fn rail_heading(text: &str, aside: String, c: ui::Colors) -> Div {
    div()
        .flex()
        .items_baseline()
        .justify_between()
        .gap_2()
        .pb_1()
        .child(
            div().text_style(ui::Type::Caption).font_weight(FontWeight::SEMIBOLD).text_color(c.muted_foreground).child(text.to_uppercase()),
        )
        .when(!aside.is_empty(), |d| {
            d.child(div().min_w_0().truncate().text_style(ui::Type::Caption).text_color(c.muted_foreground).tabular_nums().child(aside))
        })
}

/// A tab with nothing in it yet: what goes there and where it comes from.
pub(super) fn empty(c: ui::Colors, text: &str) -> AnyElement {
    div().max_w(px(560.)).py_4().text_style(ui::Type::Small).text_color(c.muted_foreground).child(text.to_owned()).into_any_element()
}

/// One line of Markdown (a re-check's targets, written by the tutor) in muted
/// text: `code` in the mono font on a faint fill, **bold** semibold.
fn inline_markdown(text: &str, c: ui::Colors) -> StyledText {
    use crate::code::popups::InlineStyle;
    let (plain, styles) = crate::code::popups::inline_markdown(text);
    let run = |len: usize, family: &'static str, weight: FontWeight, color: Hsla, background: Option<Hsla>| TextRun {
        len,
        font: Font { family: family.into(), weight, ..Font::default() },
        color,
        background_color: background,
        underline: None,
        strikethrough: None,
    };
    let mut runs = Vec::new();
    let mut at = 0;
    for (range, style) in styles {
        if range.start > at {
            runs.push(run(range.start - at, ui::FONT, FontWeight::NORMAL, c.muted_foreground, None));
        }
        runs.push(match style {
            InlineStyle::Code => run(range.len(), ui::MONO, FontWeight::NORMAL, c.foreground, Some(c.surface_sunken)),
            InlineStyle::Bold => run(range.len(), ui::FONT, FontWeight::SEMIBOLD, c.foreground, None),
            InlineStyle::Link => run(range.len(), ui::FONT, FontWeight::NORMAL, c.muted_foreground, None),
        });
        at = range.end;
    }
    if plain.len() > at {
        runs.push(run(plain.len() - at, ui::FONT, FontWeight::NORMAL, c.muted_foreground, None));
    }
    StyledText::new(plain).with_runs(runs)
}

/// A table's column: its heading and width (none: the rest).
pub(super) fn cell(text: &'static str, width: Option<f32>) -> (&'static str, Option<f32>) {
    (text, width)
}

/// A table's heading row.
pub(super) fn table_row<const N: usize>(c: ui::Colors, _header: bool, cells: [(&'static str, Option<f32>); N]) -> Div {
    let mut row = div().flex().items_center().gap_3().px_2().pb_2().text_style(ui::Type::Small).text_color(c.muted_foreground);
    for (text, width) in cells {
        row = row.child(match width {
            Some(w) => div().w(px(w)).flex_none().child(text),
            None => div().flex_1().min_w_0().child(text),
        });
    }
    row
}

/// A table cell of a fixed width.
pub(super) fn fixed(width: f32, color: Hsla, text: String) -> Div {
    div().w(px(width)).flex_none().truncate().text_style(ui::Type::Small).text_color(color).tabular_nums().child(text)
}
