//! The list screens' own parts (docs/tasks.md → Every screen in one design,
//! November 5, 2026), built from [`super::pieces`]:
//!
//! - **Upcoming:** day headers with planned hours by label; each day's
//!   routines folded to one line that opens; the panel's next 14 days,
//!   placed tasks this week by label, and Not yet placed.
//! - **A project, and Inbox:** a line of progress and estimates over the
//!   project's inline add; the panel's hours this week (done, and placed as
//!   dashed outlines), the notes linking to it, and the blocks that fill
//!   from it. Inbox's panel is Not yet placed.
//! - **Completed:** each day's header with what got done, its time by
//!   label, and the routines missed; rows with the time and the block a
//!   task was done in; the panel's 14-day streaks, the week's time by label
//!   and the log note.
//! - **The calendar's panel:** the days' time by label, Not yet placed and
//!   undated tasks (Week, 3 days, Day), or the day clicked in Month.

use super::*;
use organize::blocks;
use organize::screens::{self as model, Mark};

/// Completed's filter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DoneFilter {
    #[default]
    All,
    Tasks,
    Routines,
}

impl DoneFilter {
    pub const ALL: [DoneFilter; 3] = [DoneFilter::All, DoneFilter::Tasks, DoneFilter::Routines];

    pub fn label(self) -> &'static str {
        match self {
            DoneFilter::All => "All",
            DoneFilter::Tasks => "Tasks",
            DoneFilter::Routines => "Routines",
        }
    }
}

/// Rows a day of Completed shows before "Show N more".
const DONE_SHOWN: usize = 8;

/// "Today", "Tomorrow", else the weekday's name.
fn day_name(day: &str, today: &str) -> String {
    match days_between(today, day) {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        _ => note_model::calendar::parse_day(day)
            .map(|d| note_model::calendar::WEEKDAY_NAMES[note_model::calendar::weekday(d) as usize].to_owned())
            .unwrap_or_else(|| day.to_owned()),
    }
}

impl TasksPane {
    /// Whether the panel goes beside the content (else under it, or not at all).
    pub(super) fn side_wide(&self) -> bool {
        let nav = if self.nav_shown() && !self.narrow() { 250. } else { 0. };
        self.width.get() - nav >= 860.
    }

    /// The minutes still planned today, and the day's figure for headers.
    fn left_today(&self, cx: &mut Context<Self>) -> i64 {
        let (tasks, ledger) = self.organize.update(cx, |o, _| (o.index.tasks.clone(), o.ledger()));
        let today = clock::today();
        let now = clock::minutes_now();
        occurrences_in(&tasks, ledger.as_ref(), &today, &today)
            .iter()
            .filter(|o| o.date == today && !o.skipped && !o.done)
            .filter_map(blocks::span)
            .map(|(s, e)| (e - s.max(now)).max(0))
            .sum()
    }

    /// Completed's items: each day's header, its done rows (as filtered),
    /// its missed routines, and "Show N more".
    pub(super) fn done_items(&self, index: &TaskIndex, data: &organize::ledger::TaskData, ledger: &dyn Ledger, items: &mut Vec<Item>) {
        let today = clock::today();
        let now = clock::minutes_now();
        let mut days = completed_days(index, data, ledger);
        // The last week's missed routines, on days with nothing done too.
        let week = occurrences_in(&index.tasks, ledger, &add_days(&today, -6), &today);
        let mut missed: Vec<(String, Vec<Occurrence>)> = (0..7)
            .map(|i| add_days(&today, -i))
            .map(|day| (day.clone(), model::missed(&week, &day, &today, now)))
            .filter(|(_, m)| !m.is_empty())
            .collect();
        if self.done_filter == DoneFilter::Tasks {
            missed.clear();
        }
        for (day, _) in &missed {
            if !days.iter().any(|(d, _)| d == day) {
                days.push((day.clone(), Vec::new()));
            }
        }
        days.sort_by(|a, b| b.0.cmp(&a.0));
        if days.is_empty() {
            items.push(Item::Empty("Completed tasks appear here."));
        }
        for (day, list) in days {
            let rows: Vec<Done> = list
                .into_iter()
                .filter(|d| match self.done_filter {
                    DoneFilter::All => true,
                    DoneFilter::Tasks => !d.recurring,
                    DoneFilter::Routines => d.recurring,
                })
                .collect();
            let gone: Vec<Occurrence> = missed.iter().find(|(d, _)| *d == day).map(|(_, m)| m.clone()).unwrap_or_default();
            if rows.is_empty() && gone.is_empty() {
                continue;
            }
            items.push(Item::DoneTitle { day: day.clone(), count: rows.len() });
            let whole = self.done_open.contains(&day);
            let total = rows.len() + gone.len();
            let shown = if whole || total <= DONE_SHOWN + 1 { total } else { DONE_SHOWN };
            let mut left = shown;
            for row in rows.into_iter() {
                if left == 0 {
                    break;
                }
                left -= 1;
                items.push(Item::DoneRow(row));
            }
            for o in gone.into_iter() {
                if left == 0 {
                    break;
                }
                left -= 1;
                items.push(Item::Missed(o));
            }
            if shown < total {
                items.push(Item::DoneMore { day, hidden: total - shown });
            }
        }
    }

    /// A day's header in Upcoming: its name and date, planned time by label,
    /// and what's left (today) or planned.
    pub(super) fn render_day_title(&mut self, g: usize, day: &str, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let (index, ledger) = self.organize.update(cx, |o, _| (o.index.clone(), o.ledger()));
        let today = clock::today();
        let now = clock::minutes_now();
        let all = occurrences_in(&index.tasks, ledger.as_ref(), day, day);
        let plan = model::day_plan(&all, &index, day, &today, now);
        let figure = if day == today {
            let left = self.left_today(cx);
            if left > 0 { format!("{} left", pieces::minutes_label(left)) } else { String::new() }
        } else if plan.planned > 0 {
            format!("{} planned", pieces::hours_label(plan.planned))
        } else {
            String::new()
        };
        let bar = (plan.planned > 0).then(|| pieces::label_bar(&plan.labels, &pal).dim(day != today));
        let header = pieces::day_header(day_name(day, &today), long_day(day), bar, figure, &pal);
        let drop = self.groups.get(g).and_then(|g| g.drop.clone());
        let title = div().id(("task-day-title", g)).child(header);
        match drop {
            Some(drop) => self.drop_target(title, drop, cx).into_any_element(),
            None => title.into_any_element(),
        }
    }

    /// A day's routines as one line: "Routines · 11 blocks · 10 h 50 m ·
    /// 3 with tasks", opening to list them.
    pub(super) fn render_routines(&mut self, day: &str, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let (index, ledger) = self.organize.update(cx, |o, _| (o.index.clone(), o.ledger()));
        let today = clock::today();
        let all = occurrences_in(&index.tasks, ledger.as_ref(), day, day);
        let fold = model::fold_routines(&all, &index.tasks, day);
        let open = self.show_routines || self.routines_open.contains(day);
        let key = day.to_owned();
        let mut parts = vec![format!("{} block{}", fold.blocks, if fold.blocks == 1 { "" } else { "s" })];
        if fold.minutes > 0 {
            parts.push(pieces::minutes_label(fold.minutes as i64));
        }
        if fold.with_tasks > 0 {
            parts.push(format!("{} with tasks", fold.with_tasks));
        }
        div()
            .id(SharedString::from(format!("routines-{day}")))
            .flex()
            .items_center()
            .gap(px(8.))
            .min_h(px(30.))
            .px(px(8.))
            .rounded(px(6.))
            .cursor_pointer()
            .text_size(px(12.5))
            .hover(move |s| s.bg(pal.list_hover.opacity(0.45)))
            .child(
                ::ui::Icon::new(if open { "chevron-down" } else { "chevron-right" }).size(::ui::IconSize::Sm).color(pal.muted_foreground),
            )
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Routines"))
            .child(div().min_w_0().truncate().text_color(pal.muted_foreground).child(parts.join(" · ")))
            .child(div().flex_1())
            .when(day <= today.as_str() && fold.blocks > 0, |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(px(12.))
                        .text_color(pal.muted_foreground)
                        .child(format!("{} of {} done", fold.done, fold.blocks)),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.routines_open.remove(&key) {
                    this.routines_open.insert(key.clone());
                }
                this.built = None;
                cx.notify();
            }))
            .into_any_element()
    }

    /// One routine of an opened fold: its time, label, title, and what's placed in it.
    pub(super) fn render_routine_row(
        &mut self,
        o: &Occurrence,
        index: &TaskIndex,
        pal: ::ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let item = o.clone();
        let (open, day) = (o.task.reference(), o.day.clone());
        let label = blocks::label_of(&o.task, index);
        let color = (label != blocks::NO_LABEL).then(|| pieces::label_color(&label, &pal));
        let span = blocks::span(o).map(|(s, e)| pieces::range(s, e)).unwrap_or_else(|| "any time".into());
        let placed = blocks::slot_of(o).map(|slot| blocks::placed_in(&index.tasks, &slot)).unwrap_or_default();
        let note = if placed.is_empty() {
            if blocks::is_block(o) { "empty".to_owned() } else { String::new() }
        } else {
            format!("{} task{}", placed.len(), if placed.len() == 1 { "" } else { "s" })
        };
        let selected = self.selected(cx).is_some_and(|(k, d)| k == o.task.key() && d.as_deref() == Some(o.day.as_str()));
        let check = ui::checkbox(SharedString::from(format!("routine-check-{}", o.key)), o.done, o.task.priority, 15., pal)
            .on_change(cx.listener(move |this, _: &bool, _, cx| this.toggle_occurrence(&item, cx)))
            .into_any_element();
        let title = div().child(display_title(&o.task.title)).into_any_element();
        let meta =
            pieces::RowMeta { when: Some((span, pal.muted_foreground)), length: (!note.is_empty()).then_some(note), ..Default::default() };
        pieces::task_line(SharedString::from(format!("routine-row-{}", o.key)), check, color, title, meta, o.done, &pal)
            .ml(px(22.))
            .min_h(px(28.))
            .cursor_pointer()
            .when(selected, |d| d.bg(pal.selected))
            .hover(move |s| s.bg(pal.list_hover.opacity(0.45)))
            .on_click(cx.listener(move |this, _, window, cx| this.open_details(&open, Some(day.clone()), window, cx)))
            .into_any_element()
    }

    /// A project's line over its tasks: open count, estimates, how many are
    /// placed this week, and done of all; then its inline add.
    pub(super) fn render_project_head(&mut self, pal: ::ui::Colors, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let index = self.organize.read(cx).index.clone();
        let path = match &self.view {
            View::Project(path) => path.clone(),
            _ => index.inbox.clone(),
        };
        let today = clock::today();
        let week = week_start(&today, crate::appearance::settings(cx).calendar_monday);
        let end = add_days(&week, 6);
        let mine: Vec<&Arc<TaskEntry>> = index.tasks.iter().filter(|t| t.path == path && t.recurrence.is_none()).collect();
        let open: Vec<&&Arc<TaskEntry>> = mine.iter().filter(|t| !t.completed).collect();
        let done = mine.len() - open.len();
        let estimated: u32 = open.iter().filter_map(|t| t.duration).sum();
        let placed = open.iter().filter(|t| t.block.as_ref().is_some_and(|b| b.day >= week && b.day <= end)).count();
        let share = if mine.is_empty() { 0. } else { done as f32 / mine.len() as f32 };
        let mut parts = vec![format!("{} open", open.len())];
        if estimated > 0 {
            parts.push(format!("{} estimated", pieces::minutes_label(estimated as i64)));
        }
        if placed > 0 {
            parts.push(format!("{placed} placed this week"));
        }
        let color = project_color(&index, &path, &pal);
        let inbox = path == index.inbox;
        let name = if inbox { "Inbox".to_owned() } else { index.project(&path).map(|p| p.name.clone()).unwrap_or_default() };
        let composing = self.composer.as_ref().is_some_and(|(k, _)| *k == format!("{path}#"));
        let add: AnyElement = if composing {
            div().into_any_element()
        } else {
            div()
                .id("project-inline-add")
                .flex()
                .items_center()
                .gap(px(8.))
                .mt(px(10.))
                .h(px(36.))
                .px(px(12.))
                .rounded(px(8.))
                .border_1()
                .border_color(pal.input)
                .cursor_text()
                .text_size(px(13.))
                .text_color(pal.muted_foreground)
                .hover(move |s| s.border_color(::ui::mix(pal.input, pal.accent, 0.5)))
                .child(::ui::Icon::new("plus").size(::ui::IconSize::Sm).color(pal.muted_foreground))
                .child(div().flex_1().min_w_0().truncate().child(format!("Add to {name}… “Fix week header tomorrow for 45m p2”")))
                .child(::ui::Kbd::new("Q"))
                .on_click(cx.listener(|this, _, window, cx| {
                    if let Some(g) = this.groups.iter().position(|g| g.add.is_some()) {
                        this.open_composer(g, window, cx);
                    }
                }))
                .into_any_element()
        };
        let _ = window;
        div()
            .pt(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(8.))
                    .text_size(px(13.))
                    .child(div().size(px(10.)).rounded(px(3.)).flex_none().bg(color))
                    .child(div().min_w_0().truncate().child(parts.join(" · ")))
                    .child(div().flex_1())
                    .when(!mine.is_empty(), |d| {
                        d.child(div().w(px(160.)).flex_none().child(::ui::Progress::new(share).color(color))).child(
                            div()
                                .flex_none()
                                .w(px(36.))
                                .text_right()
                                .text_size(px(12.))
                                .text_color(pal.muted_foreground)
                                .child(format!("{:.0}%", share * 100.)),
                        )
                    }),
            )
            .child(add)
            .into_any_element()
    }

    /// A section's heading in a project: its name, count and estimate.
    pub(super) fn render_section_title(&mut self, g: usize, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let group = self.groups[g].clone();
        let minutes: u32 = group.tasks.iter().filter(|t| !t.completed).filter_map(|t| t.duration).sum();
        let right = match (group.tasks.iter().filter(|t| !t.completed).count(), minutes) {
            (0, _) => String::new(),
            (n, 0) => n.to_string(),
            (n, m) => format!("{n} · {}", pieces::minutes_label(m as i64)),
        };
        let title = div()
            .id(("task-section-title", g))
            .flex()
            .items_center()
            .mt(px(18.))
            .mb(px(2.))
            .px(px(8.))
            .py(px(4.))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(div().min_w_0().truncate().when(group.overdue, |d| d.text_color(pal.danger)).child(group.title.clone()))
            .child(div().flex_1())
            .child(div().text_size(px(12.)).font_weight(FontWeight::NORMAL).text_color(pal.muted_foreground).child(right))
            .when(group.reschedule, |d| {
                d.child(
                    ::ui::Button::new("reschedule-overdue")
                        .label("Reschedule to today")
                        .link()
                        .xsmall()
                        .ml(px(10.))
                        .on_click(cx.listener(|this, _, _, cx| this.reschedule_overdue(cx))),
                )
            });
        match group.drop {
            Some(drop) => self.drop_target(title, drop, cx).into_any_element(),
            None => title.into_any_element(),
        }
    }

    /// A day's header in Completed: what got done, the routines missed,
    /// time by label and the hours.
    pub(super) fn render_done_title(&mut self, day: &str, count: usize, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let (index, ledger) = self.organize.update(cx, |o, _| (o.index.clone(), o.ledger()));
        let today = clock::today();
        let now = clock::minutes_now();
        let all = occurrences_in(&index.tasks, ledger.as_ref(), day, day);
        let missed = model::missed(&all, day, &today, now).len();
        // Time done by label: done routines' blocks, and done tasks' estimates.
        let mut done: Vec<organize::blocks::LabelTime> = Vec::new();
        let mut add = |label: String, minutes: u32| match done.iter_mut().find(|l| l.label.eq_ignore_ascii_case(&label)) {
            Some(l) => l.planned += minutes,
            None => done.push(organize::blocks::LabelTime { label, done: 0, planned: minutes }),
        };
        for o in all.iter().filter(|o| o.date == day && o.done && !o.skipped) {
            if let Some((s, e)) = blocks::span(o) {
                add(blocks::label_of(&o.task, &index), (e - s).max(0) as u32);
            } else if let Some(d) = o.duration {
                add(blocks::label_of(&o.task, &index), d);
            }
        }
        done.sort_by(|a, b| (a.label == blocks::NO_LABEL).cmp(&(b.label == blocks::NO_LABEL)).then(b.planned.cmp(&a.planned)));
        let minutes: u32 = done.iter().map(|l| l.planned).sum();
        let mut sub = vec![long_day(day), format!("{count} done")];
        if missed > 0 {
            sub.push(format!("{missed} missed"));
        }
        let bar = (minutes > 0).then(|| pieces::label_bar(&done, &pal));
        let _ = cx;
        pieces::day_header(
            day_name(day, &today),
            sub.join(" · "),
            bar,
            if minutes > 0 { pieces::minutes_label(minutes as i64) } else { String::new() },
            &pal,
        )
        .into_any_element()
    }

    /// A routine that ended unchecked: its time, an open ring, "missed".
    pub(super) fn render_missed(&mut self, o: &Occurrence, index: &TaskIndex, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let item = o.clone();
        let (open, day) = (o.task.reference(), o.day.clone());
        let label = blocks::label_of(&o.task, index);
        let color = (label != blocks::NO_LABEL).then(|| pieces::label_color(&label, &pal));
        let check = ui::checkbox(SharedString::from(format!("missed-check-{}", o.key)), false, o.task.priority, 16., pal)
            .tooltip("Check it off for that day")
            .on_change(cx.listener(move |this, _: &bool, _, cx| this.toggle_occurrence(&item, cx)))
            .into_any_element();
        let title = div().text_color(pal.muted_foreground).child(display_title(&o.task.title)).into_any_element();
        let meta = pieces::RowMeta { length: Some("missed".into()), ..Default::default() };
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
                    .child(o.time.as_deref().map(|t| pieces::clock(organize::layout::minutes_of(t))).unwrap_or_default()),
            )
            .child(
                pieces::task_line(SharedString::from(format!("missed-{}", o.key)), check, color, title, meta, false, &pal)
                    .flex_1()
                    .min_w_0()
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.list_hover.opacity(0.45)))
                    .on_click(cx.listener(move |this, _, window, cx| this.open_details(&open, Some(day.clone()), window, cx))),
            )
            .into_any_element()
    }

    /// "Show N more" under a day of Completed.
    pub(super) fn render_done_more(&mut self, day: &str, hidden: usize, cx: &mut Context<Self>) -> AnyElement {
        let day = day.to_owned();
        ::ui::Button::new(SharedString::from(format!("done-more-{day}")))
            .label(format!("Show {hidden} more"))
            .quiet()
            .small()
            .ml(px(46.))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.done_open.insert(day.clone());
                this.built = None;
                cx.notify();
            }))
            .into_any_element()
    }

    /// Today's open to-dos not yet in a block, as cards to drag onto one.
    pub(super) fn unplaced_list(
        &mut self,
        index: &TaskIndex,
        ledger: &dyn Ledger,
        today: &str,
        pal: ::ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let unplaced = blocks::unplaced(index, ledger, today);
        if unplaced.is_empty() {
            return div()
                .text_size(px(12.))
                .text_color(pal.muted_foreground)
                .child("Every task for today is in a block.")
                .into_any_element();
        }
        div()
            .flex()
            .flex_col()
            .gap(px(3.))
            .children(unplaced.iter().take(30).map(|task| {
                let dragged = DraggedTask { task: task.reference(), title: display_title(&task.title) };
                let open_task = task.reference();
                let date = open_date(task, ledger, today);
                let right = match (&date, task.duration) {
                    (Some(d), _) if d.as_str() < today => (format!("due {}", organize::format::short_weekday(d)), pal.danger),
                    (_, Some(m)) => (pieces::minutes_label(m as i64), pal.muted_foreground),
                    _ => (String::new(), pal.muted_foreground),
                };
                pieces::drag_card(
                    SharedString::from(format!("today-unplaced-{}", task.key())),
                    pieces::task_color(task, &pal),
                    display_title(&task.title),
                    right,
                    &pal,
                )
                .on_click(cx.listener(move |this, _, window, cx| this.open_task(&open_task, window, cx)))
                .on_drag(dragged, |dragged, _, _, cx| drag_chip(dragged, cx))
                .into_any_element()
            }))
            .into_any_element()
    }

    /// The view's panel: what it shows beside (or under) the content.
    pub(super) fn side_content(&mut self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.query.trim().is_empty() {
            return None;
        }
        let (index, ledger) = self.organize.update(cx, |o, _| (o.index.clone(), o.ledger()));
        let today = clock::today();
        let now = clock::minutes_now();
        let monday = crate::appearance::settings(cx).calendar_monday;
        let sections: Vec<AnyElement> = match self.view.clone() {
            View::Today => return None,
            View::Inbox | View::Label(_) => vec![
                pieces::panel_section(
                    "Not yet placed",
                    "drag onto a block",
                    self.unplaced_list(&index, ledger.as_ref(), &today, pal, cx),
                    &pal,
                )
                .into_any_element(),
            ],
            View::Upcoming => {
                let plans = model::day_plans(&index.tasks, &index, ledger.as_ref(), &today, 14, &today, now);
                let last = plans.len().saturating_sub(1);
                let columns = plans.iter().enumerate().map(|(i, p)| ::ui::Column {
                    value: p.planned as f32 / 60.,
                    target: None,
                    label: if i == 0 {
                        organize::format::short_weekday(&p.day).into()
                    } else if i == last {
                        long_day(&p.day).split(", ").last().unwrap_or("").to_owned().into()
                    } else {
                        SharedString::default()
                    },
                    strong: i == 0,
                });
                let week = occurrences_in(&index.tasks, ledger.as_ref(), &today, &add_days(&week_start(&today, monday), 6));
                let placed = model::placed_by_label(&week, &index.tasks, &index);
                let placed_rows = div().flex().flex_col().gap(px(7.)).children(placed.iter().map(|p| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(12.5))
                        .child(pieces::label_dot(pieces::label_color(&p.label, &pal)))
                        .child(div().min_w_0().truncate().child(p.label.clone()))
                        .child(div().flex_1())
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(pal.muted_foreground)
                                .child(format!("{} of {} blocks", p.with_tasks, p.blocks)),
                        )
                }));
                vec![
                    pieces::panel_section(
                        "Next 14 days",
                        "planned hours",
                        ::ui::ColumnBars::new(columns).color(pal.accent).height(px(52.)),
                        &pal,
                    )
                    .into_any_element(),
                    pieces::panel_section(
                        "Placed tasks",
                        "this week",
                        placed_rows.when(placed.is_empty(), |d| {
                            d.child(div().text_size(px(12.)).text_color(pal.muted_foreground).child("No labelled blocks this week."))
                        }),
                        &pal,
                    )
                    .into_any_element(),
                    pieces::panel_section(
                        "Not yet placed",
                        "drag onto a block",
                        self.unplaced_list(&index, ledger.as_ref(), &today, pal, cx),
                        &pal,
                    )
                    .into_any_element(),
                ]
            }
            View::Project(path) => self.project_side(&path, &index, &today, monday, pal, cx),
            View::Completed => self.completed_side(&index, ledger.as_ref(), &today, now, monday, pal, cx),
            View::Calendar => self.calendar_side(&index, ledger.as_ref(), &today, now, pal, cx),
        };
        Some(div().flex().flex_col().gap(px(22.)).p(px(16.)).children(sections).into_any_element())
    }

    fn project_side(
        &mut self,
        path: &str,
        index: &TaskIndex,
        today: &str,
        monday: bool,
        pal: ::ui::Colors,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let week = week_start(today, monday);
        let days = model::project_week(index, path, &week);
        let columns = days.iter().map(|d| ::ui::Column {
            value: d.done as f32 / 60.,
            target: Some(d.placed as f32 / 60.),
            label: organize::format::narrow_weekday(&d.day).into(),
            strong: true,
        });
        let color = project_color(index, path, &pal);
        // Notes that link to the project note.
        let vault = self.organize.read(cx).vault.clone();
        let (groups, _) = crate::index::of(&vault).linked(path);
        let links: Vec<AnyElement> = groups
            .iter()
            .filter(|g| g.path != path)
            .take(5)
            .map(|g| {
                let target = g.path.clone();
                let preview = g.mentions.first().map(|m| m.preview.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
                div()
                    .id(SharedString::from(format!("linked-{}", g.path)))
                    .flex()
                    .flex_col()
                    .py(px(5.))
                    .border_b_1()
                    .border_color(pal.border)
                    .cursor_pointer()
                    .child(div().text_size(px(12.5)).text_color(pal.link).truncate().child(g.title.clone()))
                    .when(!preview.is_empty(), |d| {
                        d.child(div().text_size(px(12.)).text_color(pal.muted_foreground).line_clamp(2).child(preview))
                    })
                    .on_click(cx.listener(move |_, event: &ClickEvent, _, cx| {
                        cx.emit(PaneEvent::Open {
                            path: target.clone(),
                            offset: None,
                            options: LinkOptions::from_modifiers(event.modifiers()),
                        })
                    }))
                    .into_any_element()
            })
            .collect();
        let fills = model::filling_from(index, path);
        let fill_text: AnyElement = if fills.is_empty() {
            div()
                .text_size(px(12.))
                .text_color(pal.muted_foreground)
                .child("No routine fills from this project. A routine fills from a project named like its label or title.")
                .into_any_element()
        } else {
            let ledger = self.organize.update(cx, |o, _| o.ledger());
            let occurrences = occurrences_in(&fills, ledger.as_ref(), &week, &add_days(&week, 6));
            let blocks_now: Vec<&Occurrence> = occurrences.iter().filter(|o| !o.skipped).collect();
            let with = blocks_now
                .iter()
                .filter(|o| blocks::slot_of(o).is_some_and(|s| index.tasks.iter().any(|t| t.block.as_ref() == Some(&s))))
                .count();
            let rule = fills.first().and_then(|t| t.recurrence.clone()).unwrap_or_default();
            div()
                .flex()
                .flex_col()
                .text_size(px(12.5))
                .text_color(pal.muted_foreground)
                .child(format!("{}{}", model::routine_names(&fills), if rule.is_empty() { String::new() } else { format!(" · {rule}") }))
                .child(format!("{} this week, {with} with tasks", blocks_now.len()))
                .into_any_element()
        };
        vec![
            pieces::panel_section("Hours this week", "done · placed", ::ui::ColumnBars::new(columns).color(color).height(px(44.)), &pal)
                .into_any_element(),
            pieces::panel_section(
                "Linked from",
                "",
                div().flex().flex_col().children(links).when(groups.is_empty(), |d| {
                    d.child(div().text_size(px(12.)).text_color(pal.muted_foreground).child("No notes link here yet."))
                }),
                &pal,
            )
            .into_any_element(),
            pieces::panel_section("Blocks that fill from it", "", fill_text, &pal).into_any_element(),
        ]
    }

    #[allow(clippy::too_many_arguments)]
    fn completed_side(
        &mut self,
        index: &TaskIndex,
        ledger: &dyn Ledger,
        today: &str,
        now: i64,
        monday: bool,
        pal: ::ui::Colors,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let streaks = model::streaks(&index.tasks, ledger, today, 14);
        let rows = div().flex().flex_col().gap(px(7.)).children(streaks.iter().take(12).map(|s| {
            let color = pieces::label_color(&s.label, &pal);
            let (done, of) = s.score();
            let squares = s.marks.iter().map(|m| match m {
                Mark::Done => ::ui::Square::Full,
                Mark::Some => ::ui::Square::Half,
                Mark::Missed => ::ui::Square::Empty,
                Mark::Off => ::ui::Square::Off,
            });
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.))
                .child(div().w(px(70.)).flex_none().truncate().child(s.name.clone()))
                .child(div().flex_1().min_w_0().child(::ui::Squares::new(squares).color(color).size(px(9.))))
                .child(
                    div().flex_none().w(px(36.)).text_right().tabular_nums().text_color(pal.muted_foreground).child(format!("{done}/{of}")),
                )
        }));
        let week = week_start(today, monday);
        let occurrences = occurrences_in(&index.tasks, ledger, &week, &add_days(&week, 6));
        let times = blocks::label_times(&occurrences, index, today, now);
        let settings = self.organize.read(cx).settings.tasks_log;
        let folder = self.organize.read(cx).folder();
        let log_path = organize::log::task_log_path(&folder, today);
        let log: AnyElement = if settings {
            let path = log_path.clone();
            div()
                .id("completed-log-note")
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.5))
                .cursor_pointer()
                .child(div().text_color(pal.link).truncate().child(log_path.trim_end_matches(".md").to_owned()))
                .child(div().text_color(pal.muted_foreground).child("· written as you go"))
                .on_click(cx.listener(move |_, event: &ClickEvent, _, cx| {
                    cx.emit(PaneEvent::Open { path: path.clone(), offset: None, options: LinkOptions::from_modifiers(event.modifiers()) })
                }))
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .text_size(px(12.))
                .text_color(pal.muted_foreground)
                .child("Keep a completion log is off.")
                .child(
                    ::ui::Button::new("completed-log-settings")
                        .label("Turn it on in Settings")
                        .outline()
                        .xsmall()
                        .self_start()
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(PaneEvent::Settings("tasks")))),
                )
                .into_any_element()
        };
        vec![
            pieces::panel_section(
                "Routines",
                "last 14 days",
                rows.child(
                    div()
                        .mt(px(4.))
                        .text_size(px(11.5))
                        .text_color(pal.muted_foreground)
                        .child("A half square: some of the day's blocks done."),
                ),
                &pal,
            )
            .into_any_element(),
            pieces::panel_section("This week", "done · planned", pieces::label_time_rows(&times, &pal), &pal).into_any_element(),
            pieces::panel_section("Log notes", "", log, &pal).into_any_element(),
        ]
    }

    /// Week, 3 days and Day: the days' time by label, Not yet placed and
    /// undated tasks. Month: the day clicked, as Today lists it.
    #[allow(clippy::too_many_arguments)]
    fn calendar_side(
        &mut self,
        index: &TaskIndex,
        ledger: &dyn Ledger,
        today: &str,
        now: i64,
        pal: ::ui::Colors,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (mode, days, chosen) = {
            let calendar = self.calendar.read(cx);
            (calendar.mode_for_test().0, calendar.days_shown(cx), calendar.selected_day.clone())
        };
        if mode == CalendarMode::Month {
            let day = chosen.filter(|d| days.contains(d)).unwrap_or_else(|| {
                if days.iter().any(|d| d == today) { today.to_owned() } else { days.get(7).cloned().unwrap_or_default() }
            });
            return self.month_day_side(&day, index, ledger, today, now, pal, cx);
        }
        let (first, last) = (days.first().cloned().unwrap_or_default(), days.last().cloned().unwrap_or_default());
        let occurrences = occurrences_in(&index.tasks, ledger, &first, &last);
        let times = blocks::label_times(&occurrences, index, today, now);
        let title = match mode {
            CalendarMode::Week => "This week".to_owned(),
            CalendarMode::Three => "These days".to_owned(),
            _ => day_name(&first, today),
        };
        let undated: Vec<Arc<TaskEntry>> = index
            .tasks
            .iter()
            .filter(|t| !t.completed && t.date.is_none() && t.parent.is_none() && t.block.is_none())
            .take(12)
            .cloned()
            .collect();
        let undated_list = div().flex().flex_col().gap(px(3.)).children(undated.iter().map(|task| {
            let dragged = DraggedTask { task: task.reference(), title: display_title(&task.title) };
            let open_task = task.reference();
            let right = (task.duration.map(|m| pieces::minutes_label(m as i64)).unwrap_or_default(), pal.muted_foreground);
            pieces::drag_card(
                SharedString::from(format!("undated-{}", task.key())),
                pieces::task_color(task, &pal),
                display_title(&task.title),
                right,
                &pal,
            )
            .on_click(cx.listener(move |this, _, window, cx| this.open_task(&open_task, window, cx)))
            .on_drag(dragged, |dragged, _, _, cx| drag_chip(dragged, cx))
            .into_any_element()
        }));
        let mut out = vec![
            pieces::panel_section(
                title,
                "done · planned",
                pieces::label_time_rows(&times, &pal).when(times.is_empty(), |d| {
                    d.child(div().text_size(px(12.)).text_color(pal.muted_foreground).child("No timed routines on these days."))
                }),
                &pal,
            )
            .into_any_element(),
            pieces::panel_section("Not yet placed", "drag onto a block", self.unplaced_list(index, ledger, today, pal, cx), &pal)
                .into_any_element(),
        ];
        if !undated.is_empty() {
            out.push(pieces::panel_section("No date", "drag onto a day", undated_list, &pal).into_any_element());
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn month_day_side(
        &mut self,
        day: &str,
        index: &TaskIndex,
        ledger: &dyn Ledger,
        today: &str,
        now: i64,
        pal: ::ui::Colors,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let occurrences: Vec<Occurrence> = occurrences_in(&index.tasks, ledger, day, day).into_iter().filter(|o| o.date == day).collect();
        let plan = model::day_plan(&occurrences, index, day, today, now);
        let lines = today::lines(&occurrences, day, None);
        let mut rows: Vec<AnyElement> = Vec::new();
        for line in &lines {
            let (title, right, color, open): (String, String, Option<Hsla>, Option<(TaskRef, Option<String>)>) = match &line.kind {
                today::Kind::Block(o) | today::Kind::Timed(o) => {
                    let placed = blocks::slot_of(o).map(|s| blocks::placed_in(&index.tasks, &s)).unwrap_or_default();
                    let right = if o.done {
                        "done".to_owned()
                    } else if blocks::is_block(o) {
                        if placed.is_empty() {
                            "empty".into()
                        } else {
                            format!("{} task{}", placed.len(), if placed.len() == 1 { "" } else { "s" })
                        }
                    } else {
                        String::new()
                    };
                    let label = blocks::label_of(&o.task, index);
                    (
                        display_title(&o.task.title),
                        right,
                        (label != blocks::NO_LABEL).then(|| pieces::label_color(&label, &pal)),
                        Some((o.task.reference(), o.recurring.then(|| o.day.clone()))),
                    )
                }
                today::Kind::Run(items) => {
                    let section = items.first().and_then(|o| o.task.section.clone()).unwrap_or_else(|| "Steps".into());
                    (section, format!("{} steps", items.len()), None, None)
                }
                _ => continue,
            };
            let key = format!("month-day-{}", line.key());
            rows.push(
                div()
                    .id(SharedString::from(key))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_h(px(30.))
                    .px(px(4.))
                    .rounded(px(5.))
                    .text_size(px(12.5))
                    .when(open.is_some(), |d| d.cursor_pointer().hover(move |s| s.bg(pal.hover)))
                    .child(
                        div()
                            .w(px(40.))
                            .flex_none()
                            .text_size(px(11.5))
                            .tabular_nums()
                            .text_color(pal.muted_foreground)
                            .child(pieces::clock(line.start)),
                    )
                    .child(pieces::label_dot(color.unwrap_or(pal.muted_foreground)))
                    .child(div().flex_1().min_w_0().truncate().child(title))
                    .child(div().flex_none().text_size(px(11.5)).text_color(pal.muted_foreground).child(right))
                    .when_some(open, |d, (task, day)| {
                        d.on_click(cx.listener(move |this, _, window, cx| this.open_details(&task, day.clone(), window, cx)))
                    })
                    .into_any_element(),
            );
        }
        let due: Vec<Occurrence> = occurrences.iter().filter(|o| !o.recurring && o.time.is_none()).cloned().collect();
        let due_rows = div().flex().flex_col().children(due.iter().map(|o| {
            let item = o.clone();
            let open = o.task.reference();
            let check = ui::checkbox(SharedString::from(format!("month-due-check-{}", o.key)), o.done, o.task.priority, 15., pal)
                .on_change(cx.listener(move |this, _: &bool, _, cx| this.toggle_occurrence(&item, cx)))
                .into_any_element();
            let meta = pieces::RowMeta { project: Some(index.project_label(&o.task)), ..Default::default() };
            pieces::task_line(
                SharedString::from(format!("month-due-{}", o.key)),
                check,
                pieces::task_color(&o.task, &pal),
                div().child(display_title(&o.task.title)).into_any_element(),
                meta,
                o.done,
                &pal,
            )
            .px(px(4.))
            .cursor_pointer()
            .hover(move |s| s.bg(pal.hover))
            .on_click(cx.listener(move |this, _, window, cx| this.open_task(&open, window, cx)))
            .into_any_element()
        }));
        let open_day = day.to_owned();
        let heading = format!(
            "{}, {}",
            note_model::calendar::parse_day(day)
                .map(|d| note_model::calendar::WEEKDAY_NAMES[note_model::calendar::weekday(d) as usize])
                .unwrap_or(""),
            long_day(day).split(", ").last().unwrap_or("")
        );
        let mut out = vec![
            pieces::panel_section(
                heading,
                if plan.planned > 0 { format!("{} planned", pieces::hours_label(plan.planned)) } else { String::new() },
                div().flex().flex_col().children(rows).when(lines.is_empty(), |d| {
                    d.child(div().text_size(px(12.)).text_color(pal.muted_foreground).child("Nothing timed on this day."))
                }),
                &pal,
            )
            .into_any_element(),
        ];
        if !due.is_empty() {
            out.push(pieces::panel_section("Due that day", "", due_rows, &pal).into_any_element());
        }
        out.push(
            ::ui::Button::new("month-open-day")
                .label(format!("Open {} in Day", long_day(day).split(", ").last().unwrap_or(day)))
                .outline()
                .small()
                .self_start()
                .on_click(cx.listener(move |this, _, window, cx| {
                    let mut state = patch("mode", Value::String("day".into()));
                    state.insert("anchor".into(), Value::String(open_day.clone()));
                    this.calendar_event(&CalendarEvent::Patch(state), window, cx);
                }))
                .into_any_element(),
        );
        out
    }
}

/// A project's colour: its open tasks' most common label's, else muted.
pub(super) fn project_color(index: &TaskIndex, path: &str, pal: &::ui::Colors) -> Hsla {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for task in index.tasks.iter().filter(|t| t.path == path && !t.completed) {
        if let Some(label) = task.labels.first() {
            match counts.iter_mut().find(|(l, _)| l.eq_ignore_ascii_case(label)) {
                Some((_, n)) => *n += 1,
                None => counts.push((label.clone(), 1)),
            }
        }
    }
    counts.into_iter().max_by_key(|(_, n)| *n).map_or(pal.muted_foreground, |(l, _)| pieces::label_color(&l, pal))
}
