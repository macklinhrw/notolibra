//! Practices in the app (`learn::practice`; docs/learn-course-design.md,
//! "Practice inside study"): the card under the content item a practice
//! follows on the study page, a review of a missed practice, and the
//! course page's Practice tab, which lists them by unit with when each
//! review is due (Macklin: "the user can see all their failed practices on
//! a schedule, maybe in another tab, and choose to review them if they
//! please (maybe we have sorting/filtering by unit so its easy to view in
//! list format)").

use super::pane::LearnPane;
use super::render::count;
use chrono::{DateTime, Utc};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use learn::library::{Entry, LessonData, UnitSummary};
use learn::schedule::short_interval;
use learn::test_atom::Status;
use ui::StyledExt as _;

/// The Practice tab's scopes.
pub const SCOPES: [&str; 3] = ["Due", "Missed", "All"];
pub const DUE: usize = 0;
pub const MISSED: usize = 1;
pub const ALL: usize = 2;
/// The Practice tab's orders.
pub const ORDERS: [&str; 2] = ["When due", "By unit"];
pub const BY_DUE: usize = 0;
pub const BY_UNIT: usize = 1;

/// One practice, as the Practice tab lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct PracticeRow {
    pub test: usize,
    pub skill: Option<usize>,
    /// The content item it follows (its index in the skill's content).
    pub content: Option<usize>,
    /// Its skill's unit (from 0).
    pub unit: Option<usize>,
    /// Missed on its first attempt: it has a review schedule.
    pub scheduled: bool,
    pub due: Option<DateTime<Utc>>,
    /// The newest result (a review's, else its own): right of asked.
    pub last: Option<(usize, usize)>,
    pub reviews: usize,
    /// A review started or not yet taken: Review continues it.
    pub open_review: Option<usize>,
}

impl PracticeRow {
    pub fn is_due(&self, now: DateTime<Utc>) -> bool {
        self.scheduled && self.due.is_none_or(|d| d <= now)
    }
}

/// A test's result: right (graded in full) of the questions graded.
fn result(test: &learn::test_atom::TestAtom) -> Option<(usize, usize)> {
    if test.status != Status::Taken {
        return None;
    }
    let graded: Vec<f32> = test.questions.iter().filter(|q| q.is_supported()).filter_map(|q| q.grade()).collect();
    (!graded.is_empty()).then(|| (graded.iter().filter(|&&g| g >= 1. - 1e-6).count(), graded.len()))
}

/// Every practice of the lesson (not the reviews), with its unit and
/// schedule, in the lesson's order (skill, then content item).
pub fn practice_rows(data: &LessonData, units: &[UnitSummary]) -> Vec<PracticeRow> {
    let unit_of = |skill: usize| units.iter().position(|u| u.entries.contains(&Entry::Atom(skill)));
    let mut rows = Vec::new();
    let mut seen = Vec::new();
    for ai in data.skill_order() {
        for (content, t) in data.practices_of(ai) {
            seen.push(t);
            rows.push(row(data, t, Some(ai), Some(content), unit_of(ai)));
        }
    }
    // Practices whose skill or item isn't found any more still show.
    for t in 0..data.tests.len() {
        if data.tests[t].is_practice() && !data.tests[t].is_review() && !seen.contains(&t) {
            let skill = data.tests[t].tests.iter().find_map(|s| data.atom_named(s));
            rows.push(row(data, t, skill, None, skill.and_then(unit_of)));
        }
    }
    rows
}

fn row(data: &LessonData, t: usize, skill: Option<usize>, content: Option<usize>, unit: Option<usize>) -> PracticeRow {
    let test = &data.tests[t];
    let reviews = data.reviews_of(t);
    let last = reviews.iter().rev().find_map(|&r| result(&data.tests[r])).or_else(|| result(test));
    PracticeRow {
        test: t,
        skill,
        content,
        unit,
        scheduled: learn::practice::is_scheduled(test),
        due: test.memory.due,
        last,
        reviews: reviews.iter().filter(|&&r| data.tests[r].status == Status::Taken).count(),
        open_review: data.open_review_of(t),
    }
}

/// The rows a scope, unit and order show.
pub fn shown_rows(rows: &[PracticeRow], scope: usize, unit: Option<usize>, order: usize, now: DateTime<Utc>) -> Vec<PracticeRow> {
    let mut shown: Vec<PracticeRow> = rows
        .iter()
        .filter(|r| match scope {
            DUE => r.is_due(now),
            MISSED => r.scheduled,
            _ => true,
        })
        .filter(|r| unit.is_none() || r.unit == unit)
        .cloned()
        .collect();
    if order == BY_DUE {
        // Scheduled first, soonest due first; the lesson's order otherwise (a stable sort).
        shown.sort_by_key(|r| (!r.scheduled, r.due));
    } else {
        shown.sort_by_key(|r| r.unit.unwrap_or(usize::MAX));
    }
    shown
}

impl LearnPane {
    /// The card under a content item that a practice follows: what it is,
    /// how it went, and Practice, Continue, Results or Review.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn practice_block(
        &self,
        li: usize,
        ai: usize,
        i: usize,
        t: usize,
        focused: bool,
        c: ui::Colors,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let data = &self.library.lessons[li];
        let test = &data.tests[t];
        let path = test.path.clone();
        let studied = data.is_studied(ai, i);
        let questions = count(test.questions.len(), "question", "questions");
        let (badge, line): (Option<ui::Badge>, String) = match test.status {
            Status::Pending => (
                None,
                format!(
                    "{questions} · about {} min. Put it to use while it's fresh: practice, not a check, so it doesn't count toward mastery.",
                    test.minutes()
                ),
            ),
            Status::Started => {
                (Some(ui::Badge::new("Started").tone(ui::Tone::Accent)), format!("{questions} · about {} min left", test.minutes()))
            }
            Status::Grading => (
                Some(ui::Badge::new("Waiting for grades").tone(ui::Tone::Neutral)),
                "Your written answers wait for a grade: yours from the results, or the tutor's.".to_owned(),
            ),
            Status::Taken => {
                let (right, asked) = result(test).unwrap_or((0, test.questions.len()));
                let tone = if right == asked { ui::Tone::Success } else { ui::Tone::Warning };
                let line = if learn::practice::is_scheduled(test) {
                    match test.memory.due {
                        Some(due) if due > Utc::now() => {
                            format!("Missed questions come back for review in {}, on the Practice tab.", short_interval(due - Utc::now()))
                        }
                        _ => "Its missed questions are due for review.".to_owned(),
                    }
                } else {
                    "All right: nothing to review.".to_owned()
                };
                (Some(ui::Badge::new(format!("{right} of {asked} right")).tone(tone)), line)
            }
        };
        let open = test.is_open();
        let primary = open && studied && (focused || data.practice_now(ai) == Some(t));
        let label = match test.status {
            Status::Pending => "Practice",
            Status::Started => "Continue",
            _ => "Results",
        };
        let main = ui::Button::new(("learn-study-practice", i))
            .label(label)
            .leading(ui::Icon::new(if open { "pencil-line" } else { "list-checks" }))
            .tooltip_with(
                ui::Tip::new(if open {
                    "A short practice on what you just studied"
                } else {
                    "Your answers, with the reference and feedback"
                })
                .shortcut("P"),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.keep_predictions(cx);
                this.start_test(&path, window, cx);
            }));
        let review = (learn::practice::is_scheduled(test)).then(|| {
            ui::Button::new(("learn-study-practice-review", i))
                .label("Review")
                .leading(ui::Icon::new("rotate-ccw"))
                .ghost()
                .tooltip("Its missed questions again, from a fresh start")
                .on_click(cx.listener(move |this, _, window, cx| this.start_practice_review(li, t, window, cx)))
        });
        div()
            .id(("learn-study-practice-card", i))
            .flex()
            .items_center()
            .gap_3()
            .ml(px(16.))
            .px_4()
            .py_3()
            .rounded(ui::radius::LG)
            .bg(c.surface_sunken)
            .child(
                div()
                    .flex_none()
                    .size(px(28.))
                    .rounded(ui::radius::MD)
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(c.accent.opacity(0.12))
                    .child(ui::Icon::new("pencil-line").size(ui::IconSize::Sm).color(c.accent)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().text_style(ui::Type::BodyStrong).child("Practice"))
                            .when_some(badge, |d, b| d.child(b)),
                    )
                    .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(line)),
            )
            .children(review)
            .child(if primary { main.primary() } else { main.outline() })
    }

    /// Review a missed practice: its open review, else a new one with the
    /// questions it missed, each code question from its starter (the
    /// earlier answer kept beside it, `learn::practice::set_aside`).
    pub fn start_practice_review(&mut self, li: usize, practice: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.library.lessons.get(li).and_then(|d| d.tests.get(practice)).is_some_and(|t| t.is_practice() && !t.is_review()) {
            return;
        }
        let data = &self.library.lessons[li];
        if let Some(open) = data.open_review_of(practice) {
            let path = data.tests[open].path.clone();
            self.start_test(&path, window, cx);
            return;
        }
        let Some(vault) = self.vault.clone() else { return };
        let p = data.tests[practice].clone();
        let today = chrono::Local::now().date_naive();
        let title = learn::practice::review_title(&p.title, today, |t| data.test_named(t).is_some());
        // Written already started: the save runs in the background, so
        // `start_test` reading the note back to mark it started could find
        // it empty and put a second header on top (November 7, 2026: the
        // review then wasn't a test and the pane went blank).
        let made = self
            .read_note(&p.path)
            .and_then(|text| {
                learn::practice::review_note(&p, &text, &title, &data.lesson.title)
                    .ok_or_else(|| "This practice has no missed question to review.".to_owned())
            })
            .and_then(|note| {
                let started = [
                    ("status", note_model::frontmatter::PropertyValue::Text("started".into())),
                    ("started", learn::props::time_value(Utc::now())),
                ];
                learn::props::set(&note, &started)
            });
        let note = match made {
            Ok(note) => note,
            Err(error) => {
                self.notice = Some((error, true));
                cx.notify();
                return;
            }
        };
        let Some(review) = learn::test_atom::TestAtom::parse(
            &format!("{}/{title}.md", learn::atoms_folder(&data.lesson.folder, learn::test_atom::FOLDER)),
            &note,
        ) else {
            return;
        };
        // Code from a fresh start: the earlier answer goes beside it.
        for q in &review.questions {
            if let learn::question::Kind::Code { file, .. } = &q.kind
                && let Some(path) = learn::code::file_path(&data.lesson.folder, file)
                && let Err(error) = learn::practice::set_aside(&vault.join(&path), today)
            {
                self.notice = Some((format!("Couldn't keep your earlier answer in {path}: {error}"), true));
                cx.notify();
                return;
            }
        }
        let path = review.path.clone();
        self.save(vec![(path.clone(), note)], cx);
        self.library.lessons[li].tests.push(review);
        self.start_test(&path, window, cx);
    }

    /// The Practice tab: the lesson's practices (missed ones by default),
    /// filtered by unit, by when each review is due or by unit.
    pub(super) fn render_practice_tab(
        &self,
        li: usize,
        units: &[UnitSummary],
        inner: f32,
        c: ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now = Utc::now();
        let data = &self.library.lessons[li];
        let rows = practice_rows(data, units);
        if rows.is_empty() {
            return super::course_page::empty(
                c,
                "No practices yet. The tutor writes a short practice after a skill's content items, at least 10 minutes of study apart; a practice you miss comes back here on its own schedule, like a memory.",
            );
        }
        let wide = inner >= super::course_page::WIDE_TABLE;
        let scope = self.practice_scope.min(SCOPES.len() - 1);
        let unit = self.practice_unit.filter(|&u| u < units.len());
        let order = self.practice_order.min(ORDERS.len() - 1);
        let in_unit = |r: &&PracticeRow| unit.is_none() || r.unit == unit;
        let counts = [
            rows.iter().filter(in_unit).filter(|r| r.is_due(now)).count(),
            rows.iter().filter(in_unit).filter(|r| r.scheduled).count(),
            rows.iter().filter(in_unit).count(),
        ];
        let scopes = ui::FilterTabs::new("learn-practice-scope")
            .tabs(SCOPES.iter().zip(counts).map(|(name, n)| ui::FilterTab::new(*name).count(n.to_string())))
            .selected(scope)
            .on_change(cx.listener(|this, index: &usize, _, cx| {
                this.practice_scope = *index;
                cx.notify();
            }));
        let unit_names: Vec<String> = std::iter::once("All units".to_owned())
            .chain(units.iter().enumerate().map(|(u, s)| format!("Unit {} · {}", u + 1, s.name(data, u))))
            .collect();
        let units_select = ui::Select::new("learn-practice-unit").options(unit_names).selected(Some(unit.map_or(0, |u| u + 1))).on_change(
            cx.listener(|this, index: &usize, _, cx| {
                this.practice_unit = index.checked_sub(1);
                cx.notify();
            }),
        );
        let orders = ui::Segmented::new("learn-practice-order").segments(ORDERS).selected(order).on_change(cx.listener(
            |this, index: &usize, _, cx| {
                this.practice_order = *index;
                cx.notify();
            },
        ));
        let controls = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(scopes)
            .child(div().w(px(260.)).child(units_select))
            .child(div().flex_1())
            .child(orders);
        let shown = shown_rows(&rows, scope, unit, order, now);
        let mut table = div().max_w(px(1000.)).flex().flex_col();
        if shown.is_empty() {
            let text = match scope {
                DUE => "Nothing due. Missed practices come back here when their review is due; Missed lists them all.",
                MISSED => "No missed practices. A practice you miss comes back here on its own schedule, like a memory.",
                _ => "No practices in this unit.",
            };
            return div().flex().flex_col().gap_5().child(controls).child(super::course_page::empty(c, text)).into_any_element();
        }
        use super::course_page::{cell, fixed, table_row};
        table = table.child(if wide {
            table_row(
                c,
                true,
                [
                    cell("Practice", None),
                    cell("Unit", Some(56.)),
                    cell("Last result", Some(110.)),
                    cell("Reviews", Some(64.)),
                    cell("Review", Some(120.)),
                    cell("", Some(104.)),
                ],
            )
        } else {
            table_row(c, true, [cell("Practice", None), cell("Review", Some(120.)), cell("", Some(104.))])
        });
        let mut last_unit = None;
        for r in &shown {
            if order == BY_UNIT && last_unit != Some(r.unit) {
                let name = r.unit.map_or("Not in a unit".to_owned(), |u| format!("Unit {} · {}", u + 1, units[u].name(data, u)));
                table = table.child(
                    div()
                        .pt_5()
                        .pb_1p5()
                        .text_style(ui::Type::Caption)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.muted_foreground)
                        .child(name.to_uppercase()),
                );
                last_unit = Some(r.unit);
            }
            let test = &data.tests[r.test];
            let skill = r.skill.map_or_else(|| test.tests.join(", "), |s| data.atoms[s].title.clone());
            let after = match (r.skill, r.content) {
                (Some(s), Some(i)) => format!("After {}", data.content_label(s, i)),
                _ => test.title.clone(),
            };
            let last = r.last.map_or_else(
                || if test.status == Status::Taken { "—".to_owned() } else { "Not taken".to_owned() },
                |(right, asked)| format!("{right} of {asked} right"),
            );
            let mut meta = vec![after];
            if !wide {
                meta.insert(0, r.unit.map_or("No unit".to_owned(), |u| format!("Unit {}", u + 1)));
                meta.push(last.clone());
            }
            let review_badge = if !r.scheduled {
                div()
                    .text_style(ui::Type::Small)
                    .text_color(c.muted_foreground)
                    .child(if test.status == Status::Taken { "Nothing missed" } else { "—" })
                    .into_any_element()
            } else if r.is_due(now) {
                ui::Badge::new("Due").tone(ui::Tone::Warning).into_any_element()
            } else {
                div()
                    .text_style(ui::Type::Small)
                    .text_color(c.muted_foreground)
                    .tabular_nums()
                    .child(r.due.map_or("—".to_owned(), |d| format!("in {}", short_interval(d - now))))
                    .into_any_element()
            };
            let (t, path) = (r.test, test.path.clone());
            let action = if r.scheduled {
                let label = if r.open_review.is_some() { "Continue" } else { "Review" };
                let button = ui::Button::new(("learn-practice-review", t)).label(label).leading(ui::Icon::new("rotate-ccw")).on_click(
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.start_practice_review(li, t, window, cx);
                    }),
                );
                Some(if r.is_due(now) { button.primary() } else { button.outline() })
            } else if test.is_open() {
                let path = path.clone();
                Some(
                    ui::Button::new(("learn-practice-take", t)).label("Practice").leading(ui::Icon::new("pencil-line")).outline().on_click(
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.start_test(&path, window, cx);
                        }),
                    ),
                )
            } else {
                None
            };
            table = table.child(
                div()
                    .id(("learn-practice-row", t))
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
                            .child(div().truncate().text_style(ui::Type::Body).child(skill))
                            .child(div().truncate().text_style(ui::Type::Small).text_color(c.muted_foreground).child(meta.join(" · "))),
                    )
                    .when(wide, |d| {
                        d.child(fixed(56., c.muted_foreground, r.unit.map_or("—".to_owned(), |u| (u + 1).to_string())))
                            .child(fixed(110., c.muted_foreground, last.clone()))
                            .child(fixed(64., c.muted_foreground, r.reviews.to_string()))
                    })
                    .child(div().w(px(120.)).flex_none().flex().child(review_badge))
                    .child(div().w(px(104.)).flex_none().flex().justify_end().children(action))
                    .on_click(cx.listener(move |this, _, window, cx| this.start_test(&path, window, cx))),
            );
        }
        div().flex().flex_col().gap_5().child(controls).child(table).into_any_element()
    }

    /// Verification runs: the Practice tab's rows as shown (skill, unit,
    /// scheduled, due now) for the scope, unit and order set.
    pub fn practice_rows_for_test(&self, li: usize) -> Vec<(String, Option<usize>, bool, bool)> {
        let now = Utc::now();
        let data = &self.library.lessons[li];
        let units = data.units(&self.scheduler, now);
        let rows = practice_rows(data, &units);
        shown_rows(&rows, self.practice_scope, self.practice_unit, self.practice_order, now)
            .into_iter()
            .map(|r| (r.skill.map_or_else(String::new, |s| data.atoms[s].title.clone()), r.unit, r.scheduled, r.is_due(now)))
            .collect()
    }

    /// Verification runs: the Practice tab's scope, unit and order.
    pub fn set_practice_view_for_test(&mut self, scope: usize, unit: Option<usize>, order: usize, cx: &mut Context<Self>) {
        self.practice_scope = scope;
        self.practice_unit = unit;
        self.practice_order = order;
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would replace the standard one.
    use super::{ALL, BY_DUE, BY_UNIT, DUE, MISSED, PracticeRow, shown_rows};
    use chrono::{DateTime, Utc};

    fn row(test: usize, unit: Option<usize>, due: Option<i64>) -> PracticeRow {
        let now = DateTime::parse_from_rfc3339("2026-11-03T12:00:00Z").unwrap().with_timezone(&Utc);
        PracticeRow {
            test,
            skill: None,
            content: None,
            unit,
            scheduled: due.is_some(),
            due: due.map(|h| now + chrono::Duration::hours(h)),
            last: None,
            reviews: 0,
            open_review: None,
        }
    }

    #[test]
    fn the_practice_tab_filters_by_scope_and_unit_and_sorts() {
        let now = DateTime::parse_from_rfc3339("2026-11-03T12:00:00Z").unwrap().with_timezone(&Utc);
        let rows = vec![row(0, Some(0), None), row(1, Some(1), Some(48)), row(2, Some(0), Some(-2)), row(3, Some(1), Some(-30))];
        let ids = |v: Vec<PracticeRow>| v.into_iter().map(|r| r.test).collect::<Vec<_>>();
        assert_eq!(ids(shown_rows(&rows, DUE, None, BY_DUE, now)), [3, 2], "due ones, the longest overdue first");
        assert_eq!(ids(shown_rows(&rows, MISSED, None, BY_DUE, now)), [3, 2, 1]);
        assert_eq!(ids(shown_rows(&rows, ALL, None, BY_DUE, now)), [3, 2, 1, 0], "never missed last");
        assert_eq!(ids(shown_rows(&rows, ALL, None, BY_UNIT, now)), [0, 2, 1, 3], "by unit, the lesson's order within one");
        assert_eq!(ids(shown_rows(&rows, MISSED, Some(1), BY_DUE, now)), [3, 1]);
    }
}
