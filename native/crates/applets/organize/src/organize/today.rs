//! Today: blocks hold the work (docs/tasks.md → Redesign, mockup A,
//! November 5, 2026). The day is a timeline centred on now, with a time
//! spine down its left:
//!
//! - finished blocks fold to one line each, saying what got done;
//! - the current block opens: a bar of the time gone, the tasks placed in
//!   it (checkboxes, estimates), the notes its routine links to, the
//!   running focus session with Pause, and +15 m (this day only);
//! - coming blocks list their tasks and say when the estimates run over;
//! - a block with nothing placed is drawn dashed, with Fill from <project>;
//! - a run of short steps (the wind-down) is one card of step chips;
//! - overdue tasks (Reschedule to today), the day's untimed tasks and the
//!   skipped count stay above it, as before.
//!
//! A right rail (below the timeline under 860 px) has each label's time
//! today, the tasks not yet placed (drag one onto a block to place it) and
//! the daily note. The chat's pending proposal is drawn in place: a banner
//! with Discard and Apply (⌘↩), each changed block's old place dashed
//! ("was 3:20–4:20") and its new one with its row's number.
//!
//! Colours are the theme's roles, one per label ([`label_color`]); state
//! is shown by fills, never glows. The pane redraws once a minute while
//! Today shows (the clock moves the blocks), and the focus readout once a
//! second while a session runs, on its own.

use super::*;
use organize::blocks::{self, Phase};
use organize::pomodoro::{self as pomo, Status};
use organize::proposal::{Action, Change, Proposal};
use organize::task::BlockSlot;

/// Today's own state in the pane.
#[derive(Default)]
pub(super) struct TodayState {
    pub(super) scroll: ScrollHandle,
    /// The key of the block last scrolled into view (once per block).
    centred: Option<String>,
    now_row: Rc<Cell<Bounds<Pixels>>>,
    viewport: Rc<Cell<Bounds<Pixels>>>,
    tick: Option<Task<()>>,
    skipped_open: bool,
    focus: Option<Entity<FocusReadout>>,
    /// Today's own width at the last paint: the rail goes below under 860 px.
    width: Rc<Cell<f32>>,
}

use super::pieces::{clock, label_color, minutes_label, range};

/// What a line of the timeline is.
#[derive(Clone)]
pub(super) enum Kind {
    /// One day's occurrence of a timed routine.
    Block(Occurrence),
    /// A timed one-off task.
    Timed(Occurrence),
    /// Back-to-back short steps, drawn as one card.
    Run(Vec<Occurrence>),
    /// A block's old place under the pending proposal.
    Was { title: String, change: Change },
    /// A new task the proposal adds.
    New { change: Change },
}

#[derive(Clone)]
pub(super) struct Line {
    pub(super) start: i64,
    pub(super) end: i64,
    pub(super) kind: Kind,
    /// The proposal row that moved it here.
    pub(super) badge: Option<usize>,
}

impl Line {
    pub(super) fn key(&self) -> String {
        match &self.kind {
            Kind::Block(o) | Kind::Timed(o) => o.key.clone(),
            Kind::Run(items) => format!("run:{}", items.first().map_or("", |o| o.key.as_str())),
            Kind::Was { change, .. } => format!("was:{}", change.number),
            Kind::New { change } => format!("new:{}", change.number),
        }
    }
}

/// The day's timed lines in time order, the pending proposal drawn in.
pub(super) fn lines(day: &[Occurrence], today: &str, proposal: Option<&Proposal>) -> Vec<Line> {
    let mut timed: Vec<(i64, i64, Occurrence, Option<usize>)> = Vec::new();
    let mut out: Vec<Line> = Vec::new();
    for o in day.iter().filter(|o| o.time.is_some() && !o.skipped && o.date == today) {
        let Some((start, end)) = blocks::span(o) else { continue };
        match proposal.and_then(|p| p.change_for(&o.key)).filter(|c| c.included) {
            Some(change) => {
                out.push(Line {
                    start,
                    end,
                    kind: Kind::Was { title: display_title(&o.task.title), change: change.clone() },
                    badge: Some(change.number),
                });
                if let Some(next) = change.now.as_ref().filter(|n| n.date == today)
                    && let (Some(s), Some(e)) = (next.start, next.end())
                {
                    let mut moved = o.clone();
                    moved.time = Some(organize::layout::time_of(s));
                    moved.duration = Some(next.length);
                    timed.push((s, e, moved, Some(change.number)));
                }
            }
            None => timed.push((start, end, o.clone(), None)),
        }
    }
    if let Some(proposal) = proposal {
        for change in proposal.changes.iter().filter(|c| c.included && matches!(c.action, Action::Add { .. })) {
            if let Some(next) = change.now.as_ref().filter(|n| n.date == today)
                && let (Some(s), Some(e)) = (next.start, next.end())
            {
                out.push(Line { start: s, end: e, kind: Kind::New { change: change.clone() }, badge: Some(change.number) });
            }
        }
    }
    timed.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.key.cmp(&b.2.key)));
    // Runs: three or more short steps (20 min or less), each starting within
    // five minutes of the last one's end (Electron's run grouping).
    let short = |t: &(i64, i64, Occurrence, Option<usize>)| t.1 - t.0 <= 20 && t.3.is_none();
    let mut i = 0;
    while i < timed.len() {
        let mut j = i;
        while j + 1 < timed.len()
            && short(&timed[j])
            && short(&timed[j + 1])
            && timed[j + 1].0 - timed[j].1 <= 5
            && timed[j + 1].0 >= timed[j].0
        {
            j += 1;
        }
        if short(&timed[i]) && j - i + 1 >= 3 {
            let items: Vec<Occurrence> = timed[i..=j].iter().map(|t| t.2.clone()).collect();
            out.push(Line {
                start: timed[i].0,
                end: timed[i..=j].iter().map(|t| t.1).max().unwrap_or(timed[j].1),
                kind: Kind::Run(items),
                badge: None,
            });
            i = j + 1;
            continue;
        }
        let (start, end, o, badge) = timed[i].clone();
        let kind = if blocks::is_block(&o) { Kind::Block(o) } else { Kind::Timed(o) };
        out.push(Line { start, end, kind, badge });
        i += 1;
    }
    out.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| matches!(b.kind, Kind::Was { .. }).cmp(&matches!(a.kind, Kind::Was { .. }))));
    out
}

fn phase_of(start: i64, end: i64, now: i64) -> Phase {
    if end <= now {
        Phase::Past
    } else if start <= now {
        Phase::Now
    } else {
        Phase::Next
    }
}

/// The wiki links in a routine's description, as targets.
fn links_in(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("]]") else { break };
        let target = after[..end].split('|').next().unwrap_or("").trim();
        if !target.is_empty() && !out.iter().any(|t: &String| t == target) {
            out.push(target.to_owned());
        }
        rest = &after[end + 2..];
    }
    out
}

/// The focus readout in the current block: the ring, the time left and the
/// session, redrawn each second on its own while a session runs.
pub struct FocusReadout {
    organize: Entity<Organize>,
    ticking: Option<Task<()>>,
    _subscription: Subscription,
}

impl FocusReadout {
    fn new(organize: Entity<Organize>, cx: &mut Context<Self>) -> FocusReadout {
        let subscription = cx.observe(&organize, |this: &mut FocusReadout, _, cx| {
            this.schedule(cx);
            cx.notify();
        });
        let mut readout = FocusReadout { organize, ticking: None, _subscription: subscription };
        readout.schedule(cx);
        readout
    }

    fn schedule(&mut self, cx: &mut Context<Self>) {
        let state = self.organize.read(cx).pomodoro.clone();
        if state.status != Status::Running {
            self.ticking = None;
            return;
        }
        if self.ticking.is_some() {
            return;
        }
        self.ticking = Some(cx.spawn(async move |this, cx| {
            loop {
                let wait = (state.ends_at.unwrap_or(0) - clock::now_ms()).rem_euclid(1000);
                cx.background_executor().timer(std::time::Duration::from_millis(if wait == 0 { 1000 } else { wait as u64 + 5 })).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        }));
    }
}

impl Render for FocusReadout {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = *::ui::colors(cx);
        let organize = self.organize.read(cx);
        let state = organize.pomodoro.clone();
        let config = organize.pomodoro_settings();
        let now = clock::now_ms();
        let progress = pomo::progress_of(&state, &config, now) as f32;
        let left = pomo::clock(pomo::remaining_of(&state, &config, now));
        let label =
            if state.status == Status::Paused { format!("{} · paused", state.phase.name()) } else { state.phase.name().to_owned() };
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(::ui::ProgressRing::new(progress, 32.).stroke(4.).track(pal.border).color(pal.warning))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().font_weight(FontWeight::SEMIBOLD).tabular_nums().child(left))
                    .child(div().text_size(px(12.)).text_color(pal.muted_foreground).child(label)),
            )
    }
}

impl TasksPane {
    /// The minute tick while Today shows: the clock moves the blocks.
    fn tick_today(&mut self, cx: &mut Context<Self>) {
        if self.today.tick.is_some() {
            return;
        }
        self.today.tick = Some(cx.spawn(async move |this, cx| {
            loop {
                let wait = 60_000 - clock::now_ms().rem_euclid(60_000);
                cx.background_executor().timer(std::time::Duration::from_millis(wait as u64 + 20)).await;
                let still = this
                    .update(cx, |this, cx| {
                        if this.view != View::Today {
                            this.today.tick = None;
                            return false;
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !still {
                    break;
                }
            }
        }));
    }

    /// Places a task in a block (a drop), as one undo step.
    fn place_in(&mut self, dragged: &DraggedTask, slot: BlockSlot, cx: &mut Context<Self>) {
        let index = self.organize.read(cx).index.clone();
        let Some(task) = index.find(&dragged.task) else { return };
        if task.is_routine() || task.block.as_ref() == Some(&slot) {
            return;
        }
        let reference = task.reference();
        let recurring = task.recurrence.is_some();
        if let Err(error) = self.organize.update(cx, |o, cx| o.act(true, cx, |a| a.place(&reference, Some(&slot), recurring))) {
            self.fail(error, cx);
        }
    }

    /// Takes a task out of its block.
    fn unplace(&mut self, task: &Arc<TaskEntry>, cx: &mut Context<Self>) {
        let reference = task.reference();
        let recurring = task.recurrence.is_some();
        if let Err(error) = self.organize.update(cx, |o, cx| o.act(true, cx, |a| a.place(&reference, None, recurring))) {
            self.fail(error, cx);
        }
    }

    /// **Fill from <project>**: open tasks from the routine's project or
    /// label, by priority then date, until the estimates fill the block;
    /// one undo step.
    pub fn fill_block(&mut self, occurrence: &Occurrence, cx: &mut Context<Self>) {
        let organize = self.organize.clone();
        match super::super::details::fill_block(&organize, occurrence, cx) {
            Ok(text) => self.show_notice(Notice::text(text), cx),
            Err(error) => self.fail(error, cx),
        }
    }

    /// **+15 m**: this day's occurrence runs 15 minutes longer.
    fn extend(&mut self, occurrence: &Occurrence, cx: &mut Context<Self>) {
        let task = occurrence.task.reference();
        let moved = (
            (occurrence.date != occurrence.day).then(|| occurrence.date.clone()),
            occurrence.time.clone(),
            Some(occurrence.duration.unwrap_or(blocks::FALLBACK_LENGTH) + 15),
        );
        let day = occurrence.day.clone();
        if let Err(error) = self.organize.update(cx, |o, cx| o.act(true, cx, |a| a.reschedule(&task, &day, Some(moved)))) {
            self.fail(error, cx);
        }
    }

    pub fn apply_proposal(&mut self, cx: &mut Context<Self>) {
        let outcome = self.organize.update(cx, |o, cx| o.apply_proposal(cx));
        if let Some(outcome) = outcome {
            self.show_notice(Notice::text(outcome.label()), cx);
        }
    }

    pub fn discard_proposal(&mut self, cx: &mut Context<Self>) {
        self.organize.update(cx, |o, cx| o.discard_proposal(cx));
        self.show_notice(Notice::text("Discarded the proposed changes"), cx);
    }

    /// The banner over the timeline (Today and the calendar).
    pub(super) fn render_proposal_banner(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let proposal = self.organize.read(cx).pending_proposal()?.clone();
        let on = proposal.included();
        let total = proposal.changes.len();
        Some(
            div()
                .id("proposal-banner")
                .flex()
                .items_center()
                .gap(px(10.))
                .mx(px(16.))
                .mt(px(6.))
                .mb(px(4.))
                .px(px(12.))
                .py(px(7.))
                .rounded(px(8.))
                .bg(pal.accent_soft)
                .border_1()
                .border_color(::ui::mix(pal.document, pal.accent, 0.35))
                .child(
                    div().font_weight(FontWeight::SEMIBOLD).child(format!("{total} proposed change{}", if total == 1 { "" } else { "s" })),
                )
                .child(div().min_w_0().truncate().text_color(pal.muted_foreground).child(if on == total {
                    "from chat · nothing changed yet".to_owned()
                } else {
                    format!("from chat · {} left out · nothing changed yet", total - on)
                }))
                .child(div().flex_1())
                .child(
                    ::ui::Button::new("proposal-banner-discard")
                        .label("Discard")
                        .ghost()
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.discard_proposal(cx))),
                )
                .child(
                    ::ui::Button::new("proposal-banner-apply")
                        .label(format!("Apply {on}"))
                        .primary()
                        .small()
                        .disabled(on == 0)
                        .tooltip("Apply the checked changes as one step (⌘↩); ⌘Z undoes them")
                        .on_click(cx.listener(|this, _, _, cx| this.apply_proposal(cx))),
                )
                .into_any_element(),
        )
    }

    /// The header's line under the title: the time, and what's left.
    pub(super) fn today_subtitle(&self, cx: &mut Context<Self>) -> String {
        let (tasks, ledger) = self.organize.update(cx, |o, _| (o.index.tasks.clone(), o.ledger()));
        let today = clock::today();
        let now = clock::minutes_now();
        let left: i64 = occurrences_in(&tasks, ledger.as_ref(), &today, &today)
            .iter()
            .filter(|o| o.date == today && !o.skipped && !o.done)
            .filter_map(blocks::span)
            .map(|(s, e)| (e - s.max(now)).max(0))
            .sum();
        if left > 0 { format!("{} · {} planned left", clock::clock_time(), minutes_label(left)) } else { clock::clock_time() }
    }

    /// Today's main area: the banner, the timeline and the rail.
    pub(super) fn render_today(
        &mut self,
        header: AnyElement,
        pal: ::ui::Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.tick_today(cx);
        let (index, ledger, proposal) = self.organize.update(cx, |o, _| (o.index.clone(), o.ledger(), o.pending_proposal().cloned()));
        let today = clock::today();
        let now = clock::minutes_now();
        let day: Vec<Occurrence> =
            occurrences_in(&index.tasks, ledger.as_ref(), &today, &today).into_iter().filter(|o| o.date == today).collect();
        let timeline = lines(&day, &today, proposal.as_ref());
        let nav = self.nav_shown() && !self.narrow();
        let measured = self.today.width.get();
        let stacked = if measured > 0. { measured < 860. } else { self.width.get() - if nav { 250. } else { 0. } < 860. };
        let mut children: Vec<AnyElement> = Vec::new();
        if self.notice.is_some() {
            children.push(div().px(px(16.)).pb(px(6.)).child(self.render_notice(pal, cx)).into_any_element());
        }
        // Overdue, as the list had it, with Reschedule to today.
        if let Some(g) = self.groups.iter().position(|g| g.key == "overdue") {
            children.push(div().px(px(16.)).child(self.render_group_title(g, pal, cx)).into_any_element());
            let tasks = self.groups[g].tasks.clone();
            for task in &tasks {
                children
                    .push(div().px(px(16.)).child(self.render_row(g, task, 0, None, &today, &index, pal, window, cx)).into_any_element());
            }
            children.push(div().h(px(14.)).into_any_element());
        }
        // The day's tasks with no time: their checkbox rows.
        let untimed: Vec<Occurrence> = day.iter().filter(|o| o.time.is_none() && !o.skipped && o.task.block.is_none()).cloned().collect();
        let today_group = self.groups.iter().position(|g| g.key == "today").unwrap_or(0);
        if !untimed.is_empty() {
            children.push(
                div()
                    .px(px(16.))
                    .pb(px(2.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.muted_foreground)
                    .child("Any time today")
                    .into_any_element(),
            );
            for o in &untimed {
                children.push(
                    div()
                        .px(px(16.))
                        .child(self.render_row(today_group, &o.task.clone(), 0, Some(o.clone()), &today, &index, pal, window, cx))
                        .into_any_element(),
                );
            }
            children.push(div().h(px(10.)).into_any_element());
        }
        // Skipped: a count that opens the list, with Restore and Reset day.
        let skipped: Vec<Occurrence> = day.iter().filter(|o| o.skipped).cloned().collect();
        if !skipped.is_empty() {
            children.push(self.render_skipped(&skipped, &today, pal, cx));
        }
        if timeline.is_empty() && untimed.is_empty() && index.ready {
            children.push(
                div()
                    .px(px(32.))
                    .py(px(8.))
                    .text_size(px(12.))
                    .text_color(pal.muted_foreground)
                    .child("Nothing planned for today.")
                    .into_any_element(),
            );
        }
        // The timeline.
        let mut now_key: Option<String> = None;
        let current = timeline.iter().position(|l| phase_of(l.start, l.end, now) != Phase::Past && !matches!(l.kind, Kind::Was { .. }));
        // The row scrolled to the top: the one before the current block, for context.
        let mark = current.map(|c| c.saturating_sub(1));
        for (i, line) in timeline.iter().enumerate() {
            let phase = phase_of(line.start, line.end, now);
            let is_now = phase == Phase::Now && !matches!(line.kind, Kind::Was { .. });
            if is_now && now_key.is_none() {
                now_key = Some(line.key());
            }
            let body = self.render_line(line, phase, now, &index, ledger.as_ref(), proposal.as_ref(), pal, cx);
            let dot = match phase {
                _ if matches!(line.kind, Kind::Was { .. } | Kind::New { .. }) => {
                    div().size(px(10.)).rounded_full().border_2().border_dashed().border_color(pal.accent)
                }
                Phase::Past => div().size(px(10.)).rounded_full().bg(pal.border).border_2().border_color(pal.border),
                Phase::Now => div().size(px(10.)).rounded_full().bg(pal.warning).border_2().border_color(pal.warning),
                Phase::Next => div().size(px(10.)).rounded_full().bg(pal.document).border_2().border_color(pal.input),
            };
            let row = div()
                .id(SharedString::from(format!("today-line-{}", line.key())))
                .relative()
                .flex()
                .items_stretch()
                .px(px(12.))
                .child(
                    div()
                        .w(px(58.))
                        .flex_none()
                        .text_right()
                        .pr(px(12.))
                        .pt(px(if matches!(line.kind, Kind::Block(_) | Kind::Run(_) | Kind::New { .. }) && phase != Phase::Past {
                            10.
                        } else {
                            5.
                        }))
                        .text_size(px(11.5))
                        .tabular_nums()
                        .text_color(if is_now { pal.warning } else { pal.muted_foreground })
                        .child(clock(line.start)),
                )
                .child(
                    div()
                        .w(px(18.))
                        .flex_none()
                        .relative()
                        .child(div().absolute().left(px(8.)).top_0().bottom_0().w(px(2.)).bg(if phase == Phase::Past {
                            pal.input
                        } else {
                            pal.border
                        }))
                        .child(
                            div()
                                .absolute()
                                .left(px(4.))
                                .top(px(if matches!(line.kind, Kind::Block(_) | Kind::Run(_) | Kind::New { .. }) && phase != Phase::Past {
                                    14.
                                } else {
                                    9.
                                }))
                                .child(dot),
                        ),
                )
                .child(div().flex_1().min_w_0().pl(px(10.)).pt(px(3.)).pb(px(5.)).child(body))
                .when(Some(i) == mark, |d| d.child(::ui::measure(self.today.now_row.clone())));
            children.push(row.into_any_element());
        }
        let mut rail = Some(self.render_rail(&day, &index, ledger.as_ref(), &today, now, stacked, pal, cx));
        if stacked {
            children.push(div().mt(px(16.)).border_t_1().border_color(pal.border).children(rail.take()).into_any_element());
        }
        children.push(div().h(px(60.)).into_any_element());
        // Centre on now: the current block (or the next) near the top, once per block.
        let key = now_key.clone().or_else(|| current.map(|c| timeline[c].key())).unwrap_or_default();
        if self.today.centred.as_deref() != Some(key.as_str()) && !key.is_empty() {
            let (row, view) = (self.today.now_row.get(), self.today.viewport.get());
            if row.size.height > px(0.) && view.size.height > px(0.) {
                let offset = self.today.scroll.offset().y;
                let top = row.top() - view.top() - offset;
                self.today.scroll.set_offset(point(px(0.), -(top - px(8.)).max(px(0.))));
                self.today.centred = Some(key);
            } else {
                cx.on_next_frame(window, |_, _, cx| cx.notify());
            }
        }
        let scroll = div()
            .id("today-scroll")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.today.scroll)
            .child(::ui::measure(self.today.viewport.clone()))
            .child(div().w_full().max_w(px(860.)).mx_auto().pt(px(6.)).children(children));
        let banner = self.render_proposal_banner(pal, cx);
        let body = if stacked {
            div().flex_1().min_h_0().flex().child(scroll).into_any_element()
        } else if let Some(details) = self.details.clone() {
            // A selected task's details take the rail's place.
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(scroll)
                .child(pieces::panel("today-rail", &pal).w(px(pieces::PANEL_WIDTH + 30.)).overflow_hidden().child(details))
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(scroll)
                .child(pieces::panel("today-rail", &pal).w(px(320.)).children(rail))
                .into_any_element()
        };
        // Lays out again when Today's measured width disagrees with the layout drawn.
        let (cell, weak) = (self.today.width.clone(), cx.entity().downgrade());
        let measure = canvas(
            move |bounds, window, _| {
                let width = f32::from(bounds.size.width);
                cell.set(width);
                if (width < 860.) != stacked {
                    let weak = weak.clone();
                    window.on_next_frame(move |_, cx| {
                        let _ = weak.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(measure)
            .child(header)
            .children(banner)
            .child(body)
            .into_any_element()
    }

    fn render_skipped(&mut self, skipped: &[Occurrence], today: &str, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let open = self.today.skipped_open;
        let count = skipped.len();
        let mut out = div().px(px(16.)).pb(px(8.)).flex().flex_col().gap(px(2.)).child(
            div().flex().items_center().gap(px(6.)).child(
                ::ui::Button::new("today-skipped")
                    .label(format!("{count} skipped"))
                    .icon("circle-slash")
                    .quiet()
                    .xsmall()
                    .tooltip("Skipped today: restore one, or reset the day")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.today.skipped_open = !this.today.skipped_open;
                        cx.notify();
                    })),
            ),
        );
        if open {
            for o in skipped {
                let item = o.clone();
                let span = blocks::span(o).map(|(s, e)| range(s, e)).unwrap_or_else(|| "all day".into());
                out = out.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .pl(px(8.))
                        .text_color(pal.muted_foreground)
                        .child(div().flex_1().min_w_0().truncate().line_through().child(display_title(&o.task.title)))
                        .child(div().text_size(px(12.)).child(span))
                        .child(
                            ::ui::Button::new(SharedString::from(format!("restore-{}", o.key))).label("Restore").quiet().xsmall().on_click(
                                cx.listener(move |this, _, _, cx| {
                                    let task = item.task.reference();
                                    let day = item.day.clone();
                                    if let Err(error) = this.organize.update(cx, |o, cx| o.act(true, cx, |a| a.skip(&task, &day, false))) {
                                        this.fail(error, cx);
                                    }
                                }),
                            ),
                        ),
                );
            }
            let day = today.to_owned();
            out = out.child(
                div().pl(px(8.)).child(
                    ::ui::Button::new("today-reset-day")
                        .label("Reset day to routine")
                        .quiet()
                        .xsmall()
                        .on_click(cx.listener(move |this, _, _, cx| this.reset_day(&day, cx))),
                ),
            );
        }
        out.into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_line(
        &mut self,
        line: &Line,
        phase: Phase,
        now: i64,
        index: &TaskIndex,
        ledger: &dyn Ledger,
        proposal: Option<&Proposal>,
        pal: ::ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let badge = |n: usize| {
            div()
                .flex_none()
                .size(px(18.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(11.))
                .font_weight(FontWeight::BOLD)
                .bg(pal.accent)
                .text_color(pal.background)
                .child(n.to_string())
        };
        match &line.kind {
            Kind::Was { title, change } => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(28.))
                .px(px(10.))
                .rounded(px(6.))
                .border_1()
                .border_dashed()
                .border_color(pal.input)
                .text_size(px(12.5))
                .text_color(pal.muted_foreground)
                .child(badge(change.number))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(format!("{title} · was {}", change.was.as_ref().map(|s| s.short()).unwrap_or_default())),
                )
                .child(div().flex_1())
                .child(div().text_size(px(12.)).child(change.note.clone()))
                .into_any_element(),
            Kind::New { change } => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(12.))
                .py(px(9.))
                .rounded(px(8.))
                .bg(pal.accent_soft)
                .border_1()
                .border_color(::ui::mix(pal.document, pal.accent, 0.35))
                .child(badge(change.number))
                .child(div().font_weight(FontWeight::SEMIBOLD).min_w_0().truncate().child(change.title.clone()))
                .child(div().flex_1())
                .child(div().text_size(px(12.)).text_color(pal.muted_foreground).child(format!("{} · new", range(line.start, line.end))))
                .into_any_element(),
            Kind::Run(items) => self.render_run(items, line, phase, pal, cx),
            Kind::Timed(o) => self.render_folded(o, line, phase, None, index, pal, cx),
            Kind::Block(o) => {
                let slot = blocks::slot_of(o).unwrap_or_default();
                let placed = blocks::placed_in(&index.tasks, &slot);
                if phase == Phase::Past && line.badge.is_none() {
                    return self.render_folded(o, line, phase, Some(&placed), index, pal, cx);
                }
                self.render_block(o, line, phase, now, &placed, index, ledger, proposal, pal, cx)
            }
        }
    }

    /// A finished block, or a timed one-off: one line.
    #[allow(clippy::too_many_arguments)]
    fn render_folded(
        &mut self,
        o: &Occurrence,
        line: &Line,
        phase: Phase,
        placed: Option<&[Arc<TaskEntry>]>,
        index: &TaskIndex,
        pal: ::ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = blocks::label_of(&o.task, index);
        let color = label_color(&label, &pal);
        let item = o.clone();
        let summary = placed.map(|p| blocks::summary(o, p));
        let past = phase == Phase::Past;
        let open_task = o.task.reference();
        let open_day = o.recurring.then(|| o.day.clone());
        div()
            .id(SharedString::from(format!("today-fold-{}", o.key)))
            .flex()
            .items_center()
            .gap(px(9.))
            .h(px(28.))
            .px(px(8.))
            .rounded(px(6.))
            .text_size(px(12.5))
            .text_color(if past { pal.muted_foreground } else { pal.foreground })
            .hover(|s| s.bg(pal.hover))
            .cursor_pointer()
            .child(
                ui::checkbox(SharedString::from(format!("today-check-{}", o.key)), o.done, o.task.priority, 15., pal)
                    .on_change(cx.listener(move |this, _: &bool, _, cx| this.toggle_occurrence(&item, cx))),
            )
            .when(placed.is_some(), |d| d.child(div().size(px(8.)).rounded(px(3.)).flex_none().bg(color)))
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if past { pal.foreground.opacity(0.8) } else { pal.foreground })
                    .max_w(px(260.))
                    .truncate()
                    .child(display_title(&o.task.title)),
            )
            .child(div().flex_none().text_color(pal.muted_foreground).child(range(line.start, line.end)))
            .child(div().flex_1())
            .children(summary.map(|s| div().min_w_0().truncate().text_size(px(12.)).text_color(pal.muted_foreground).child(s)))
            .on_click(cx.listener(move |this, _, window, cx| this.open_details(&open_task, open_day.clone(), window, cx)))
            .into_any_element()
    }

    fn render_run(&mut self, items: &[Occurrence], line: &Line, phase: Phase, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let section = items
            .first()
            .and_then(|o| o.task.section.clone())
            .filter(|s| items.iter().all(|o| o.task.section.as_deref() == Some(s.as_str())));
        let done = items.iter().filter(|o| o.done).count();
        let title = section.unwrap_or_else(|| format!("{} steps", items.len()));
        let chips: Vec<AnyElement> = items
            .iter()
            .map(|o| {
                let item = o.clone();
                let text = format!(
                    "{} {}",
                    display_title(&o.task.title),
                    o.time.as_deref().map(|t| clock(organize::layout::minutes_of(t))).unwrap_or_default()
                );
                ::ui::Chip::new(SharedString::from(format!("today-step-{}", o.key)), text)
                    .when(o.done, |c| c.icon("check").selected(true))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_occurrence(&item, cx)))
                    .into_any_element()
            })
            .collect();
        div()
            .rounded(px(8.))
            .px(px(12.))
            .py(px(9.))
            .border_1()
            .border_color(pal.border)
            .when(phase == Phase::Past, |d| d.opacity(0.75))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(pal.muted_foreground).child(title))
                    .child(div().flex_1())
                    .child(div().text_size(px(12.)).text_color(pal.muted_foreground).child(format!(
                        "{} · {done} of {}",
                        range(line.start, line.end),
                        items.len()
                    ))),
            )
            .child(div().mt(px(7.)).flex().flex_wrap().gap(px(4.)).children(chips))
            .into_any_element()
    }

    /// The current block (open), a coming one, or an empty one (dashed).
    #[allow(clippy::too_many_arguments)]
    fn render_block(
        &mut self,
        o: &Occurrence,
        line: &Line,
        phase: Phase,
        now: i64,
        placed: &[Arc<TaskEntry>],
        index: &TaskIndex,
        _ledger: &dyn Ledger,
        proposal: Option<&Proposal>,
        pal: ::ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = blocks::label_of(&o.task, index);
        let color = label_color(&label, &pal);
        let is_now = phase == Phase::Now;
        let length = (line.end - line.start).max(1) as u32;
        let slot = blocks::slot_of(o).unwrap_or_default();
        // Rows the proposal places here.
        let proposed: Vec<&Change> = proposal
            .map(|p| {
                p.changes.iter().filter(|c| c.included && matches!(&c.action, Action::Place { slot: Some(s), .. } if *s == slot)).collect()
            })
            .unwrap_or_default();
        let empty = placed.is_empty() && proposed.is_empty();
        let over = blocks::over_by(length, placed);
        let (minutes, _) = blocks::planned(placed);
        let item = o.clone();
        let title = display_title(&o.task.title);
        let right = if is_now {
            format!("{} · {} left", range(line.start, line.end), minutes_label(line.end - now))
        } else if empty {
            range(line.start, line.end)
        } else {
            let planned = if minutes == 0 { String::new() } else { format!(" · {} planned", minutes_label(minutes as i64)) };
            format!("{} · {} task{}{planned}", range(line.start, line.end), placed.len(), if placed.len() == 1 { "" } else { "s" })
        };
        let open_task = o.task.reference();
        let open_day = Some(o.day.clone());
        let heading = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                ui::checkbox(SharedString::from(format!("today-block-check-{}", o.key)), o.done, o.task.priority, 15., pal)
                    .tooltip("Done for today")
                    .on_change(cx.listener(move |this, _: &bool, _, cx| this.toggle_occurrence(&item, cx))),
            )
            .child(div().size(px(8.)).rounded(px(3.)).flex_none().bg(color))
            .child(
                div()
                    .id(SharedString::from(format!("today-block-title-{}", o.key)))
                    .flex_shrink_0()
                    .max_w(relative(0.6))
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(13.5))
                    .cursor_pointer()
                    .child(title.clone())
                    .on_click(cx.listener(move |this, _, window, cx| this.open_details(&open_task, open_day.clone(), window, cx))),
            )
            .when(is_now, |d| d.child(::ui::Badge::new("Now").tone(::ui::Tone::Warning)))
            .when_some(line.badge, |d, n| {
                d.child(
                    div()
                        .flex_none()
                        .size(px(18.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.))
                        .font_weight(FontWeight::BOLD)
                        .bg(pal.accent)
                        .text_color(pal.background)
                        .child(n.to_string()),
                )
            })
            .child(div().flex_1())
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(if over.is_some() && !is_now { pal.warning } else { pal.muted_foreground })
                    .child(match over {
                        Some(over) if !is_now => format!("{right} · {} over", minutes_label(over as i64)),
                        _ => right,
                    }),
            );
        let mut card = div()
            .id(SharedString::from(format!("today-block-{}", o.key)))
            .rounded(px(8.))
            .px(px(if is_now { 16. } else { 12. }))
            .py(px(if is_now { 13. } else { 10. }))
            .child(heading);
        let tone = if is_now {
            pieces::BlockTone::Current
        } else if empty {
            pieces::BlockTone::Empty
        } else {
            pieces::BlockTone::Normal
        };
        let (fill, edge, dashed, _) = pieces::block_fill(tone, (label != blocks::NO_LABEL).then_some(color), &pal);
        card = card.bg(fill).border_1().border_color(edge).when(dashed, |d| d.border_dashed());
        if is_now {
            let gone = ((now - line.start) as f32 / length as f32).clamp(0., 1.);
            card = card.child(div().mt(px(10.)).mb(px(8.)).child(::ui::Progress::new(gone).color(pal.warning)));
        }
        // The tasks placed in it.
        if !placed.is_empty() || !proposed.is_empty() {
            let mut list = div().mt(px(6.)).flex().flex_col().gap(px(1.));
            let last_open = placed.iter().rposition(|t| !t.completed);
            for (i, task) in placed.iter().enumerate() {
                list = list.child(self.render_placed(task, over.filter(|_| Some(i) == last_open && !is_now), pal, cx));
            }
            for change in proposed {
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .h(px(28.))
                        .px(px(6.))
                        .rounded(px(5.))
                        .border_1()
                        .border_dashed()
                        .border_color(pal.accent)
                        .text_color(pal.muted_foreground)
                        .child(
                            div()
                                .flex_none()
                                .size(px(18.))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(11.))
                                .font_weight(FontWeight::BOLD)
                                .bg(pal.accent)
                                .text_color(pal.background)
                                .child(change.number.to_string()),
                        )
                        .child(div().min_w_0().truncate().child(change.title.clone()))
                        .child(div().flex_1())
                        .child(div().text_size(px(11.5)).child("proposed")),
                );
            }
            card = card.child(list);
        } else {
            let source = blocks::fill_source(&o.task, index);
            let item = o.clone();
            card = card.child(
                div()
                    .mt(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(px(12.5))
                    .text_color(pal.muted_foreground)
                    .child(div().flex_1().min_w_0().child(if source.is_some() {
                        "Nothing planned. Drop tasks here, or fill from the project."
                    } else {
                        "Nothing planned. Drop tasks here."
                    }))
                    .children(source.map(|source| {
                        ::ui::Button::new(SharedString::from(format!("today-fill-{}", o.key)))
                            .label(format!("Fill from {}", source.name))
                            .outline()
                            .small()
                            .tooltip("Place open tasks from it, by priority then date, until their estimates fill the block")
                            .on_click(cx.listener(move |this, _, _, cx| this.fill_block(&item, cx)))
                    })),
            );
        }
        // The notes its routine links to.
        let links = links_in(&o.task.description);
        if !links.is_empty() && phase != Phase::Past {
            let from = o.task.clone();
            let chips: Vec<AnyElement> = links
                .into_iter()
                .map(|target| {
                    let task = from.clone();
                    let to = target.clone();
                    ::ui::Chip::new(SharedString::from(format!("today-link-{}-{target}", o.key)), format!("[[{target}]]"))
                        .colors(pal.link_soft, pal.link)
                        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                            this.follow(&task, &format!("wiki:{to}"), event.modifiers(), cx)
                        }))
                        .into_any_element()
                })
                .collect();
            card = card.child(div().mt(px(7.)).flex().flex_wrap().gap(px(5.)).children(chips));
        }
        // The current block's footer: the focus session, Pause, +15 m.
        if is_now {
            let state = self.organize.read(cx).pomodoro.clone();
            let focus = (state.status != Status::Idle).then(|| {
                let organize = self.organize.clone();
                self.today.focus.get_or_insert_with(|| cx.new(|cx| FocusReadout::new(organize, cx))).clone()
            });
            let running = state.status == Status::Running;
            let item = o.clone();
            card = card.child(
                div()
                    .mt(px(10.))
                    .pt(px(10.))
                    .border_t_1()
                    .border_color(pal.foreground.opacity(0.08))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .children(focus.map(|f| f.into_any_element()))
                    .child(div().flex_1())
                    .when(state.status != Status::Idle, |d| {
                        d.child(
                            ::ui::Button::new("today-focus-pause")
                                .label(if running { "Pause" } else { "Resume" })
                                .outline()
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.organize.update(cx, |o, cx| {
                                        o.pomodoro_change(cx, |state, settings, now| {
                                            if state.status == Status::Running {
                                                pomo::pause(state, now)
                                            } else {
                                                pomo::start(state, settings, now)
                                            }
                                        })
                                    });
                                })),
                        )
                    })
                    .child(
                        ::ui::Button::new("today-extend")
                            .label("+15 m")
                            .outline()
                            .small()
                            .tooltip("This block runs 15 minutes longer today only (⌘Z undoes it)")
                            .on_click(cx.listener(move |this, _, _, cx| this.extend(&item, cx))),
                    ),
            );
        }
        card.drag_over::<DraggedTask>(move |style, _, _, _| style.bg(pal.drop_target))
            .on_drop(cx.listener(move |this, dragged: &DraggedTask, _, cx| this.place_in(dragged, slot.clone(), cx)))
            .into_any_element()
    }

    fn render_placed(&mut self, task: &Arc<TaskEntry>, over: Option<u32>, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let item = task.clone();
        let unplace = task.clone();
        let open_task = task.reference();
        let link_task = task.clone();
        let weak = cx.entity().downgrade();
        let on_link: ui::OnLink = Rc::new(move |target: &str, modifiers, _, cx| {
            let target = target.to_owned();
            let task = link_task.clone();
            let _ = weak.update(cx, |this, cx| this.follow(&task, &target, modifiers, cx));
        });
        let estimate = task.duration.map(|d| minutes_label(d as i64));
        let dragged = DraggedTask { task: task.reference(), title: display_title(&task.title) };
        div()
            .id(SharedString::from(format!("today-placed-{}", task.key())))
            .group("today-placed")
            .flex()
            .items_center()
            .gap(px(9.))
            .min_h(px(28.))
            .px(px(6.))
            .rounded(px(5.))
            .text_color(if task.completed { pal.muted_foreground } else { pal.foreground })
            .hover(|s| s.bg(pal.foreground.opacity(0.05)))
            .child(
                ui::checkbox(SharedString::from(format!("today-placed-check-{}", task.key())), task.completed, task.priority, 15., pal)
                    .on_change(cx.listener(move |this, _: &bool, _, cx| this.toggle(&item, None, cx))),
            )
            .child(div().flex_1().min_w_0().when(task.completed, |d| d.line_through()).child(ui::task_text(
                SharedString::from(format!("today-placed-text-{}", task.key())),
                &display_title(&task.title),
                pal,
                Some(on_link),
            )))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(11.5))
                    .text_color(if over.is_some() { pal.warning } else { pal.muted_foreground })
                    .children(estimate.map(|e| match over {
                        Some(over) => format!("{e} · {} over", minutes_label(over as i64)),
                        None => e,
                    }))
                    .child(
                        div().invisible().group_hover("today-placed", |s| s.visible()).child(
                            ::ui::Button::new(SharedString::from(format!("today-unplace-{}", task.key())))
                                .icon("x")
                                .quiet()
                                .xsmall()
                                .tooltip("Take out of this block")
                                .on_click(cx.listener(move |this, _, _, cx| this.unplace(&unplace, cx))),
                        ),
                    ),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.open_task(&open_task, window, cx)))
            .on_drag(dragged, |dragged, _, _, cx| drag_chip(dragged, cx))
            .into_any_element()
    }

    /// The rail: time by label, tasks not yet placed, the daily note.
    #[allow(clippy::too_many_arguments)]
    fn render_rail(
        &mut self,
        day: &[Occurrence],
        index: &TaskIndex,
        ledger: &dyn Ledger,
        today: &str,
        now: i64,
        stacked: bool,
        pal: ::ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let times = blocks::label_times(day, index, today, now);
        let budget = pieces::label_time_rows(&times, &pal);
        let place = self.unplaced_list(index, ledger, today, pal, cx);
        let note_from = index.inbox.clone();
        let day_note = today.to_owned();
        let note = div()
            .id("today-daily-note")
            .px(px(10.))
            .py(px(8.))
            .rounded(px(6.))
            .bg(pal.document)
            .border_1()
            .border_color(pal.border)
            .text_size(px(12.5))
            .cursor_pointer()
            .hover(|s| s.border_color(pal.input))
            .child(div().text_color(pal.link).child(format!("[[{today}]]")))
            .on_click(cx.listener(move |_, event: &ClickEvent, _, cx| {
                cx.emit(PaneEvent::Link {
                    from: note_from.clone(),
                    target: format!("[[{day_note}]]"),
                    options: LinkOptions::from_modifiers(event.modifiers()),
                })
            }));
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .p(px(16.))
            .when(stacked, |d| d.max_w(px(860.)).mx_auto().w_full())
            .when(!times.is_empty(), |d| d.child(pieces::panel_section("Time left today", "done · planned", budget, &pal)))
            .child(pieces::panel_section("Not yet placed", "drag onto a block", place, &pal))
            .child(pieces::panel_section("Today's note", "", note, &pal))
            .into_any_element()
    }

    /// Today as lines of text, for checks: each timeline line, then the rail.
    pub fn today_for_test(&mut self, cx: &mut Context<Self>) -> Vec<String> {
        self.build(cx);
        let (index, ledger, proposal) = self.organize.update(cx, |o, _| (o.index.clone(), o.ledger(), o.pending_proposal().cloned()));
        let today = clock::today();
        let now = clock::minutes_now();
        let day: Vec<Occurrence> =
            occurrences_in(&index.tasks, ledger.as_ref(), &today, &today).into_iter().filter(|o| o.date == today).collect();
        let mut out = Vec::new();
        for line in lines(&day, &today, proposal.as_ref()) {
            let phase = phase_of(line.start, line.end, now);
            let at = range(line.start, line.end);
            out.push(match &line.kind {
                Kind::Was { title, change } => {
                    format!("was #{} {title} {}", change.number, change.was.as_ref().map(|s| s.short()).unwrap_or_default())
                }
                Kind::New { change } => format!("new #{} {} {at}", change.number, change.title),
                Kind::Run(items) => format!("run {} steps {at}", items.len()),
                Kind::Timed(o) => format!("{:?} timed {} {at}", phase, display_title(&o.task.title)),
                Kind::Block(o) => {
                    let placed = blocks::placed_in(&index.tasks, &blocks::slot_of(o).unwrap_or_default());
                    let badge = line.badge.map(|n| format!(" #{n}")).unwrap_or_default();
                    let what = if phase == Phase::Past {
                        blocks::summary(o, &placed)
                    } else if placed.is_empty() {
                        match blocks::fill_source(&o.task, &index) {
                            Some(source) => format!("empty · Fill from {}", source.name),
                            None => "empty".into(),
                        }
                    } else {
                        let over =
                            blocks::over_by((line.end - line.start) as u32, &placed).map(|m| format!(" · {m} m over")).unwrap_or_default();
                        format!("{}{over}", placed.iter().map(|t| display_title(&t.title)).collect::<Vec<_>>().join(", "))
                    };
                    format!("{phase:?} block{badge} {} {at} · {what}", display_title(&o.task.title))
                }
            });
        }
        for t in blocks::label_times(&day, &index, &today, now) {
            out.push(format!("time {} {} of {}", t.label, t.done, t.planned));
        }
        for task in blocks::unplaced(&index, ledger.as_ref(), &today) {
            out.push(format!("unplaced {}", display_title(&task.title)));
        }
        out
    }

    /// Drops `title` on the block of `routine` today, as a drag would (checks).
    pub fn place_for_test(&mut self, title: &str, routine: &str, cx: &mut Context<Self>) {
        let Some(task) = self.task_for_test(title, cx) else { return };
        let Some(block) = self.task_for_test(routine, cx).and_then(|r| r.id.clone()) else { return };
        let dragged = DraggedTask { task: task.reference(), title: title.to_owned() };
        self.place_in(&dragged, BlockSlot::new(&block, &clock::today()), cx);
    }

    /// Presses +15 m on `routine`'s block today (checks).
    pub fn extend_for_test(&mut self, routine: &str, cx: &mut Context<Self>) {
        let (tasks, ledger) = self.organize.update(cx, |o, _| (o.index.tasks.clone(), o.ledger()));
        let today = clock::today();
        if let Some(o) =
            occurrences_in(&tasks, ledger.as_ref(), &today, &today).into_iter().find(|o| display_title(&o.task.title) == routine)
        {
            self.extend(&o, cx);
        }
    }

    /// Presses Fill from <project> on `routine`'s block today (checks).
    pub fn fill_for_test(&mut self, routine: &str, cx: &mut Context<Self>) {
        let (tasks, ledger) = self.organize.update(cx, |o, _| (o.index.tasks.clone(), o.ledger()));
        let today = clock::today();
        if let Some(o) =
            occurrences_in(&tasks, ledger.as_ref(), &today, &today).into_iter().find(|o| display_title(&o.task.title) == routine)
        {
            self.fill_block(&o, cx);
        }
    }
}
