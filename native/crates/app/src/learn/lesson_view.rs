//! A lesson's page: its graph across the whole pane, the lesson list put
//! away, and one floating bar at the bottom (Macklin, October 29, 2026:
//! "the UI should be a floating bar at the bottom … don't cram too much
//! information, make it visually appealing").
//!
//! - **The bar:** back to the lessons; the lesson's name with a ring of its
//!   progress; Review (its memories due); the lesson's note; Fit; and
//!   Progress. Atoms and quizzes aren't made here: the lesson's agent
//!   writes them (docs/learn.md, milestone 2).
//! - **Progress** opens a panel above the bar with four tabs: Progress (how
//!   far the lesson is, its goal and the graph's key), Next (today's next
//!   steps), Upcoming (what comes back, soonest first) and Overdue (what is
//!   past due, and tests left part-way). A row selects its node.
//! - **A selected node** shows a card beside it, where it was clicked: its
//!   title, one line of state, its description or question, and its
//!   actions (Read explainer, Take quiz, Recall now, I already know this,
//!   the note). It opens to the node's right, or its left near the right
//!   edge, or above (else below) it when the page is too narrow for either
//!   side; it never covers its node, stays inside the page above the bar,
//!   and follows the node as the graph moves, pans and zooms.
//!
//! The bar, panel and card are in-pane floating chrome: the floating fill
//! and edge (`Colors::floating`), solid, and they take the pointer
//! (`occlude`) so the graph under them isn't clicked through.

use super::graph_view::{GraphNode, NodeKind};
use super::pane::LearnPane;
use super::render::{count, percent};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use learn::atom::Kind;
use learn::library::{Item, LessonData};
use learn::pipeline::Stage;
use learn::schedule::short_interval;
use learn::test_atom;
use ui::ScrollableElement as _;
use ui::StyledExt as _;

/// The Progress panel's tabs.
pub const TABS: [&str; 4] = ["Progress", "Next", "Upcoming", "Overdue"];
const PANEL_WIDTH: f32 = 420.;
/// The tutor popup's size: room for a conversation.
const TUTOR_WIDTH: f32 = 560.;
const TUTOR_HEIGHT: f32 = 600.;
const CARD_WIDTH: f32 = 380.;
/// The tallest a card's description shows before it scrolls.
const CARD_TEXT_HEIGHT: f32 = 220.;
/// The bar and its margin at the page's foot, which a card stays above.
const BAR_ROOM: f32 = 84.;
/// A card's usual height, to decide where it fits (it is placed by the edge
/// nearest its node, so its real height never matters).
const CARD_GUESS: f32 = 320.;

/// The card's edge that is placed, in the page's coordinates.
enum Edge {
    Top(f32),
    Bottom(f32),
}
/// The Progress panel's content height, the same for every tab (a longer
/// tab scrolls).
const PANEL_CONTENT_HEIGHT: f32 = 260.;

/// A row in a tab: a node and what to say about it.
struct Row {
    path: String,
    title: String,
    kind: NodeKind,
    detail: String,
}

fn node_kind(data: &LessonData, path: &str) -> NodeKind {
    match data.atoms.iter().find(|a| a.path == path) {
        Some(a) if a.kind == Kind::Skill => NodeKind::Skill,
        Some(_) => NodeKind::Memory,
        None => NodeKind::Test,
    }
}

impl LearnPane {
    pub(super) fn render_lesson(&self, li: usize, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let now = chrono::Utc::now();
        let data = &self.library.lessons[li];
        let body: AnyElement = if data.atoms.is_empty() {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .pb(px(96.))
                .child(
                    ui::EmptyState::new("No atoms yet")
                        .icon("network")
                        .description("The lesson's tutor and its agents make the atoms: skills to master and memories to recall, joined by what each requires. Open the Tutor to see them at work."),
                )
                .into_any_element()
        } else {
            self.feed_graph(li, now, cx);
            self.graph.clone().into_any_element()
        };
        // Enlarged, the popup covers the whole pane (over the bar too); its button shrinks it back.
        let whole: Option<AnyElement> = (self.tutor_open && self.tutor_large).then(|| div().absolute().inset_0().p_3().child(self.render_tutor(li, c, cx)).into_any_element());
        let above: Option<AnyElement> = if self.tutor_open && !self.tutor_large {
            Some(self.render_tutor(li, c, cx).into_any_element())
        } else if self.tutor_open {
            None
        } else {
            self.progress_open.then(|| self.render_progress(li, c, cx).into_any_element())
        };
        // A selected node's card opens beside the node: to its right, or to
        // its left near the right edge, kept inside the page above the bar.
        let place = if self.progress_open || self.tutor_open { None } else { self.selected.as_ref().and_then(|path| self.graph.read(cx).place_of(path)) };
        let card = place.and_then(|(x, y, r, (w, h))| {
            let card = self.render_card(li, c, cx)?.into_any_element();
            // The edge nearest the node is the one placed, so the card's
            // height (its text lays out a frame late) never moves it onto
            // the node: beside it, its top; above it, its bottom.
            // `r` is the node's circle: the card sits just beside it, over the node's own label (the card's title).
            let gap = r + 12.;
            let floor = h - BAR_ROOM;
            let side = |left: f32| {
                // Low on the page: its bottom on the floor instead.
                if y - 28. + CARD_GUESS > floor { (left, Edge::Bottom(floor.max(CARD_GUESS))) } else { (left, Edge::Top((y - 28.).max(12.))) }
            };
            let (left, edge) = if x + gap + CARD_WIDTH + 12. <= w {
                side(x + gap)
            } else if x - gap - CARD_WIDTH >= 12. {
                side(x - gap - CARD_WIDTH)
            } else {
                // Too narrow for either side: above the node, else below it, centred on it.
                let left = (x - CARD_WIDTH / 2.).clamp(12., (w - CARD_WIDTH - 12.).max(12.));
                if y - gap - CARD_GUESS >= 12. { (left, Edge::Bottom(y - gap)) } else { (left, Edge::Top(y + gap)) }
            };
            self.card_at.set(Some((left, match edge {
                Edge::Top(top) => top,
                Edge::Bottom(bottom) => bottom - CARD_GUESS,
            })));
            let placed = div().absolute().left(px(left)).w(px(CARD_WIDTH));
            Some(match edge {
                Edge::Top(top) => placed.top(px(top)),
                Edge::Bottom(bottom) => placed.bottom(px(h - bottom)),
            }.child(card))
        });
        if card.is_none() {
            self.card_at.set(None);
        }
        let open = card.is_some();
        self.graph.update(cx, |graph, _| graph.card_open = open);
        div()
            .relative()
            .size_full()
            .child(body)
            .children(card)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(px(16.))
                    .px_4()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .children(self.notice.as_ref().map(|(text, error)| {
                        div().occlude().px_3().py_1().rounded_full().bg(c.floating()).border_1().border_color(c.floating_edge()).text_style(ui::Type::Small).text_color(if *error { c.danger } else { c.muted_foreground }).child(text.clone())
                    }))
                    .children(above)
                    .child(self.render_bar(li, c, cx)),
            )
            .children(whole)
            .into_any_element()
    }

    /// The graph's nodes and edges, from the lesson as it is now.
    fn feed_graph(&self, li: usize, now: chrono::DateTime<chrono::Utc>, cx: &mut Context<Self>) {
        let data = &self.library.lessons[li];
        let atoms = data.atoms.len();
        let mut nodes: Vec<GraphNode> = data
            .atoms
            .iter()
            .enumerate()
            .map(|(i, atom)| GraphNode {
                path: atom.path.clone(),
                title: atom.title.clone(),
                kind: if atom.kind == Kind::Skill { NodeKind::Skill } else { NodeKind::Memory },
                mastery: data.mastery(&self.scheduler, i, now),
                mastered: data.is_mastered(&self.scheduler, i, now),
                locked: atom.memory.is_new() && !data.is_unlocked(&self.scheduler, i, now),
            })
            .collect();
        nodes.extend(data.tests.iter().enumerate().map(|(ti, test)| GraphNode {
            path: test.path.clone(),
            title: test.title.clone(),
            kind: NodeKind::Test,
            mastery: test.score.unwrap_or(0.),
            mastered: test.score.is_some_and(|s| s >= 0.75),
            locked: test.is_open() && !data.is_test_ready(&self.scheduler, ti, now),
        }));
        let mut edges: Vec<(usize, usize)> = Vec::new();
        for (i, atom) in data.atoms.iter().enumerate() {
            for name in &atom.requires {
                if let Some(j) = data.atom_named(name).filter(|&j| j != i) {
                    edges.push((j, i));
                }
            }
        }
        for (ti, test) in data.tests.iter().enumerate() {
            for name in &test.tests {
                if let Some(j) = data.atom_named(name) {
                    edges.push((j, atoms + ti));
                }
            }
        }
        edges.sort_unstable();
        edges.dedup();
        let selected = self.selected.clone();
        let sequence: Vec<String> = data.lesson.sequence.iter().filter_map(|name| data.atom_named(name)).map(|i| data.atoms[i].path.clone()).collect();
        self.graph.update(cx, |graph, cx| graph.set_data(nodes, edges, sequence, selected, cx));
    }

    fn render_bar(&self, li: usize, c: ui::Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let now = chrono::Utc::now();
        let data = &self.library.lessons[li];
        let progress = data.progress(&self.scheduler, now);
        let fraction = if progress.total == 0 { 0. } else { progress.mastered as f32 / progress.total as f32 };
        let due = self.library.queue(&self.scheduler, now, Some(li)).iter().filter(|q| matches!(q.item, Item::Memory(_))).count();
        let narrow = self.content_width() < 720.;
        let lesson_path = data.lesson.path.clone();
        let rule = || div().w(px(1.)).h(px(20.)).mx_1().bg(c.floating_edge());
        let bar = ui::floating_surface(&c)
            .id("learn-bar")
            .occlude()
            .rounded(ui::radius::XL)
            .p_1p5()
            .flex()
            .items_center()
            .gap_1()
            .child(ui::Button::new("learn-back").icon("arrow-left").ghost().tooltip("All lessons").on_click(cx.listener(|this, _, _, cx| this.back(cx))))
            .child(rule())
            .child(
                div()
                    .px_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(ui::ProgressRing::new(fraction, 20.).stroke(3.).color(c.success))
                    .child(div().min_w_0().max_w(px(if narrow { 130. } else { 240. })).truncate().text_style(ui::Type::BodyStrong).child(data.lesson.title.clone()))
                    .child(div().flex_none().text_style(ui::Type::Caption).text_color(c.muted_foreground).tabular_nums().child(format!("{}/{}", progress.mastered, progress.total))),
            )
            .child(rule())
            .child(
                ui::Button::new("learn-review-lesson")
                    .label(if due > 0 { format!("Review {due}") } else { "Review".to_owned() })
                    .leading(ui::Icon::new("play"))
                    .primary()
                    .disabled(due == 0)
                    .tooltip(if due > 0 { "Recall the memories due" } else { "No memories are due" })
                    .on_click(cx.listener(move |this, _, window, cx| this.start_review(Some(li), window, cx))),
            )
            .when(!narrow, |d| {
                d.child(ui::Button::new("learn-open-lesson").icon("file-text").ghost().tooltip("The lesson's note").on_click(cx.listener(move |this, _, _, cx| this.open_note(&lesson_path, cx))))
                    .child(ui::Button::new("learn-graph-fit").icon("scan").ghost().tooltip("Fit the graph").on_click(cx.listener(|this, _, _, cx| this.graph.update(cx, |g, cx| g.fit(cx)))))
            })
            .child(rule())
            .child(
                ui::Button::new("learn-tutor")
                    .label("Tutor")
                    .leading(ui::Icon::new("messages-square"))
                    .ghost()
                    .selected(self.tutor_open)
                    .tooltip("The lesson's tutor and its agents")
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_tutor(cx))),
            )
            .child(
                ui::Button::new("learn-progress")
                    .label("Progress")
                    .leading(ui::Icon::new("chart-no-axes-column"))
                    .ghost()
                    .selected(self.progress_open)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_progress(cx))),
            );
        ui::themed(c.floating_scope(), bar)
    }

    /// The tutor popup: where the lesson's making is (its stage; hovered,
    /// every stage with what it is), then the chat as the Chat applet shows
    /// it: its header, its chat list (the lesson's chats: the tutor, its
    /// forks and other chats) and New chat (another chat with the tutor),
    /// its agents, their work and the composer. A lesson made before it had
    /// a tutor offers to start one.
    fn render_tutor(&self, li: usize, c: ui::Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let data = &self.library.lessons[li];
        let stage = data.lesson.stage;
        let at = Stage::ALL.iter().position(|s| *s == stage).unwrap_or(0);
        let summary = data.lesson.stage_summary.clone().unwrap_or_else(|| stage.description().to_owned());
        let mut steps = div().flex().gap(px(3.)).w_full();
        for (i, _) in Stage::ALL.iter().enumerate() {
            let fill = if i < at { c.success } else if i == at { c.accent } else { c.border };
            steps = steps.child(div().flex_1().h(px(4.)).rounded_full().bg(fill));
        }
        let card = StageCard { at, summary: summary.clone().into() };
        let stage_block = div()
            .id("learn-stage-header")
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .cursor_default()
            .hoverable_tooltip(move |_, cx| cx.new(|_| card.clone()).into())
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .child(div().flex_none().text_style(ui::Type::BodyStrong).child(stage.label()))
                    .child(div().flex_none().text_style(ui::Type::Caption).text_color(c.muted_foreground).tabular_nums().child(format!("step {} of {}", at + 1, Stage::ALL.len())))
                    .child(div().flex_1().min_w_0().truncate().text_style(ui::Type::Caption).text_color(c.muted_foreground).child(summary)),
            )
            .child(steps);
        // Grow to the whole pane (and back), or move the conversation into a Tutor pane beside Learn.
        let large = self.tutor_large;
        let has_chat = data.lesson.tutor.is_some();
        let actions = div()
            .flex_none()
            .flex()
            .items_center()
            .gap_0p5()
            .when(has_chat, |d| {
                d.child(ui::Button::new("learn-tutor-pane").icon("panel-right").ghost().small().tooltip("Open as a pane").on_click(cx.listener(|this, _, _, cx| this.open_tutor_pane(cx))))
            })
            .child(
                ui::Button::new("learn-tutor-size")
                    .icon(if large { "minimize-2" } else { "maximize-2" })
                    .ghost()
                    .small()
                    .tooltip(if large { "Shrink" } else { "Enlarge" })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_tutor_size(cx))),
            );
        // How the lesson was made shows while it's being made, and for a day after it
        // starts teaching (`Lesson::made_a_while_ago`); then only the buttons remain.
        let header = if data.lesson.made_a_while_ago(chrono::Utc::now()) {
            div().flex_none().px_3().py_1().flex().items_center().justify_end().child(actions)
        } else {
            div().flex_none().px_4().pt_3().pb_2().flex().items_start().gap_3().child(stage_block).child(actions)
        };
        let showing = self.tutor_view.as_ref().is_some_and(|(path, _)| *path == data.lesson.path);
        // The chat's width, known here before it's drawn (the popup's, less its 1 px
        // border; enlarged, the pane's less its 12 px margins), so growing or shrinking
        // the popup lays the chat out at the new width at once.
        if let Some((_, view)) = self.tutor_view.as_ref().filter(|_| showing) {
            let pane = self.width.get();
            let width = if large { pane - 24. } else { TUTOR_WIDTH.min(pane) } - 2.;
            view.update(cx, |chat, cx| chat.set_width_hint(width, cx));
        }
        let body: AnyElement = match &self.tutor_view {
            Some((_, view)) if showing => div().flex_1().min_h_0().border_t_1().border_color(c.border).child(view.clone()).into_any_element(),
            _ if data.lesson.tutor.is_some() => div().flex_1().into_any_element(),
            _ => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    ui::EmptyState::new("No tutor yet")
                        .icon("messages-square")
                        .description("This lesson was made before lessons had tutors. Start one to plan the rest with you and its agents.")
                        .action(ui::Button::new("learn-start-tutor").label("Start the tutor").primary().on_click(cx.listener(move |this, _, _, cx| this.start_lesson_tutor(li, cx)))),
                )
                .into_any_element(),
        };
        ui::themed(
            c.floating_scope(),
            ui::floating_surface(&c)
                .id("learn-tutor-panel")
                .occlude()
                .when(!large, |d| d.w(px(TUTOR_WIDTH)).max_w_full().h(px(TUTOR_HEIGHT)))
                // Enlarged, it fills the pane (placed by `render_lesson`).
                .when(large, |d| d.size_full())
                .rounded(ui::radius::XL)
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(header)
                .child(body),
        )
    }

    /// The rows of the Next, Upcoming and Overdue tabs.
    fn tab_rows(&self, li: usize, tab: usize) -> Vec<Row> {
        let now = chrono::Utc::now();
        let data = &self.library.lessons[li];
        match tab {
            1 => self
                .library
                .queue(&self.scheduler, now, Some(li))
                .into_iter()
                .map(|q| match q.item {
                    Item::Test(t) => {
                        let test = &data.tests[t];
                        let detail = if test.status == test_atom::Status::Started { "Continue the test" } else { "Take the test" };
                        Row { path: test.path.clone(), title: test.title.clone(), kind: NodeKind::Test, detail: detail.into() }
                    }
                    Item::Skill(a) => {
                        let detail = if q.new { "Read the explainer, then a quiz" } else { "Needs a new quiz" };
                        Row { path: data.atoms[a].path.clone(), title: data.atoms[a].title.clone(), kind: NodeKind::Skill, detail: detail.into() }
                    }
                    Item::Memory(a) => Row { path: data.atoms[a].path.clone(), title: data.atoms[a].title.clone(), kind: NodeKind::Memory, detail: if q.new { "Learn it".into() } else { "Recall it".into() } },
                })
                .collect(),
            2 => {
                let mut coming: Vec<_> = data.atoms.iter().filter(|a| !a.memory.is_new() && a.memory.due.is_some_and(|d| d > now)).collect();
                coming.sort_by_key(|a| a.memory.due);
                coming
                    .into_iter()
                    .map(|a| {
                        let wait = short_interval(a.memory.due.unwrap_or(now) - now);
                        let detail = if a.kind == Kind::Skill { format!("Quiz in {wait}") } else { format!("Review in {wait}") };
                        Row { path: a.path.clone(), title: a.title.clone(), kind: node_kind(data, &a.path), detail }
                    })
                    .collect()
            }
            3 => {
                let mut late: Vec<_> = data.atoms.iter().filter(|a| a.memory.is_due(now)).collect();
                late.sort_by_key(|a| a.memory.due);
                let mut rows: Vec<Row> = late
                    .into_iter()
                    .map(|a| {
                        let over = now - a.memory.due.unwrap_or(now);
                        let detail = if over < chrono::Duration::minutes(1) { "Due now".to_owned() } else { format!("{} overdue", short_interval(over)) };
                        Row { path: a.path.clone(), title: a.title.clone(), kind: node_kind(data, &a.path), detail }
                    })
                    .collect();
                rows.extend(data.tests.iter().filter(|t| t.status == test_atom::Status::Started).map(|t| {
                    let answered = t.questions.iter().filter(|q| q.is_answered()).count();
                    Row { path: t.path.clone(), title: t.title.clone(), kind: NodeKind::Test, detail: format!("Left at {answered} of {}", t.questions.len()) }
                }));
                rows
            }
            _ => Vec::new(),
        }
    }

    fn render_progress(&self, li: usize, c: ui::Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let now = chrono::Utc::now();
        let data = &self.library.lessons[li];
        let tab = self.progress_tab.min(TABS.len() - 1);
        let counts: Vec<usize> = (0..TABS.len()).map(|t| self.tab_rows(li, t).len()).collect();
        let tabs = ui::FilterTabs::new("learn-progress-tabs")
            .tabs(TABS.iter().enumerate().map(|(i, name)| {
                let tab = ui::FilterTab::new(*name);
                if i == 0 || counts[i] == 0 { tab } else { tab.count(counts[i].to_string()) }
            }))
            .selected(tab)
            .fill()
            .on_change(cx.listener(|this, index: &usize, _, cx| {
                this.progress_tab = *index;
                cx.notify();
            }));
        let content: AnyElement = if tab == 0 {
            let progress = data.progress(&self.scheduler, now);
            let fraction = if progress.total == 0 { 0. } else { progress.mastered as f32 / progress.total as f32 };
            let locked = (0..data.atoms.len()).filter(|&i| data.atoms[i].memory.is_new() && !data.is_unlocked(&self.scheduler, i, now)).count();
            let fresh = data.atoms.iter().filter(|a| a.memory.is_new()).count() - locked;
            let taken = data.tests.iter().filter(|t| !t.is_open()).count();
            let stat = |value: usize, label: &str| div().flex().flex_col().child(div().text_style(ui::Type::Title).tabular_nums().child(value.to_string())).child(div().text_style(ui::Type::Caption).text_color(c.muted_foreground).child(label.to_owned()));
            let dot = |color: Hsla, label: &'static str| div().flex().items_center().gap_1p5().child(div().size(px(8.)).rounded_full().bg(color)).child(label);
            div()
                .flex()
                .flex_col()
                .gap_4()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_4()
                        .child(ui::ProgressRing::new(fraction, 56.).stroke(6.).color(c.success))
                        .child(div().flex().flex_col().child(div().text_style(ui::Type::Heading).child(format!("{} of {}", progress.mastered, progress.total))).child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child("atoms mastered"))),
                )
                .child(div().flex().gap_6().child(stat(progress.learning, "learning")).child(stat(fresh, "ready to start")).child(stat(locked, "locked")).child(stat(taken, if taken == 1 { "test taken" } else { "tests taken" })))
                .when(!data.lesson.goal.is_empty(), |d| d.child(div().text_color(c.muted_foreground).child(self.markdown(format!("{}#goal", data.lesson.path), &data.lesson.goal, PANEL_WIDTH - 32., cx))))
                .child(
                    div()
                        .flex()
                        .gap_3()
                        .text_style(ui::Type::Caption)
                        .text_color(c.muted_foreground)
                        .child(dot(NodeKind::Skill.color(&c), "Skill"))
                        .child(dot(NodeKind::Memory.color(&c), "Memory"))
                        .child(dot(NodeKind::Test.color(&c), "Test"))
                        .child(dot(c.success, "Mastered")),
                )
                .into_any_element()
        } else {
            let rows = self.tab_rows(li, tab);
            if rows.is_empty() {
                let empty = match tab {
                    1 => "Nothing to do today.",
                    2 => "Nothing is scheduled yet.",
                    _ => "Nothing is overdue.",
                };
                div().py_4().text_style(ui::Type::Small).text_color(c.muted_foreground).child(empty).into_any_element()
            } else {
                let mut list = div().flex().flex_col().gap_px();
                for (index, row) in rows.into_iter().enumerate() {
                    let path = row.path.clone();
                    list = list.child(
                        ui::ListItem::new(("learn-progress-row", index), row.title)
                            .prefix(div().size(px(8.)).rounded_full().bg(row.kind.color(&c)))
                            .detail(row.detail)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.progress_open = false;
                                this.select_atom(Some(path.clone()), cx);
                            })),
                    );
                }
                list.into_any_element()
            }
        };
        ui::themed(
            c.floating_scope(),
            ui::floating_surface(&c)
                .id("learn-progress-panel")
                .occlude()
                .w(px(PANEL_WIDTH))
                .max_w_full()
                .rounded(ui::radius::XL)
                .p_4()
                .flex()
                .flex_col()
                .gap_4()
                .child(tabs)
                // One height for every tab, so the panel doesn't jump as tabs change; a longer one scrolls.
                .child(div().id("learn-progress-content").flex_none().h(px(PANEL_CONTENT_HEIGHT)).overflow_y_scrollbar().child(content)),
        )
    }

    /// The selected node's card, above the bar.
    fn render_card(&self, li: usize, c: ui::Colors, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let now = chrono::Utc::now();
        let data = &self.library.lessons[li];
        let path = self.selected.clone()?;
        let close = ui::Button::new("learn-card-close").icon("x").ghost().small().tooltip("Close").on_click(cx.listener(|this, _, _, cx| this.select_atom(None, cx)));
        let open = {
            let path = path.clone();
            ui::Button::new("learn-card-note").icon("file-text").ghost().tooltip("Open its note").on_click(cx.listener(move |this, _, _, cx| this.open_note(&path, cx)))
        };
        let (kind, title, eyebrow, meta, label, text, actions): (NodeKind, String, String, String, &str, String, Div) = if let Some(ti) = data.tests.iter().position(|t| t.path == path) {
            let test = &data.tests[ti];
            let ready = data.is_test_ready(&self.scheduler, ti, now);
            let state = match (test.status, test.score) {
                (test_atom::Status::Taken, Some(score)) => format!("taken, {}", percent(score)),
                (test_atom::Status::Started, _) => "started".to_owned(),
                _ if ready => "ready".to_owned(),
                _ => "opens once its skills are unlocked".to_owned(),
            };
            let meta = format!("{} · {state}", count(test.questions.len(), "question", "questions"));
            let take = test.path.clone();
            let open = test.is_open();
            let actions = div().child(if open {
                ui::Button::new("learn-take-test")
                    .label(if test.status == test_atom::Status::Started { "Continue" } else { "Take test" })
                    .leading(ui::Icon::new("play"))
                    .primary()
                    .disabled(!ready)
                    .on_click(cx.listener(move |this, _, window, cx| this.start_test(&take, window, cx)))
            } else {
                // A taken test opens on its results, its answers and explanations to review.
                ui::Button::new("learn-take-test").label("Review answers").outline().on_click(cx.listener(move |this, _, window, cx| this.start_test(&take, window, cx)))
            });
            (NodeKind::Test, test.title.clone(), test.kind.label().to_owned(), meta, "What it tests", test.tests.iter().map(|t| format!("- {t}")).collect::<Vec<_>>().join("\n"), actions)
        } else {
            let ai = data.atoms.iter().position(|a| a.path == path)?;
            let atom = &data.atoms[ai];
            let skill = atom.kind == Kind::Skill;
            let mastery = data.mastery(&self.scheduler, ai, now);
            let locked = atom.memory.is_new() && !data.is_unlocked(&self.scheduler, ai, now);
            let when = match atom.memory.due {
                _ if atom.memory.is_new() => if locked { "locked".to_owned() } else { "new".to_owned() },
                Some(due) if due > now => format!("{} in {}", if skill { "quiz" } else { "review" }, short_interval(due - now)),
                _ => if skill { "needs a new quiz".to_owned() } else { "due now".to_owned() },
            };
            let eyebrow = match atom.bloom {
                Some(bloom) => format!("{} · {}", atom.kind.label(), bloom.label()),
                None => atom.kind.label().to_owned(),
            };
            let mut parts = Vec::new();
            if !atom.memory.is_new() {
                parts.push(format!("{} {}", percent(mastery), if skill { "mastery" } else { "recall" }));
            }
            // Too few questions answered to call it mastered yet.
            let needed = data.evidence_needed(ai);
            if skill && needed > 0 && (atom.evidence > 0 || !atom.memory.is_new()) {
                parts.push(format!("{needed} more question{} to be sure", if needed == 1 { "" } else { "s" }));
            }
            parts.push(when);
            if locked {
                let missing: Vec<String> = atom.requires.iter().filter(|r| data.atom_named(r).is_some_and(|i| !data.is_passed(&self.scheduler, i, now))).cloned().collect();
                if !missing.is_empty() {
                    parts.push(format!("after {}", missing.join(", ")));
                }
            }
            let known = atom.path.clone();
            let mut actions = div();
            if skill {
                let explain = atom.path.clone();
                let explainer = data.explainer_of(ai);
                actions = actions.child(
                    ui::Button::new("learn-explainer")
                        .label("Read explainer")
                        .leading(ui::Icon::new("book-open"))
                        .primary()
                        .disabled(explainer.is_none())
                        .tooltip(if explainer.is_some() { "Opens in the app's browser" } else { "No explainer yet" })
                        .on_click(cx.listener(move |this, _, _, cx| this.open_explainer(&explain, cx))),
                );
                let ready = data.open_test_of(ai).filter(|&t| data.is_test_ready(&self.scheduler, t, now)).map(|t| (data.tests[t].path.clone(), data.tests[t].status == test_atom::Status::Started));
                actions = match ready {
                    Some((test, started)) => actions.child(ui::Button::new("learn-take-test").label(if started { "Continue quiz" } else { "Take quiz" }).outline().on_click(cx.listener(move |this, _, window, cx| this.start_test(&test, window, cx)))),
                    // Quizzes are written by the lesson's agent, not here.
                    None => actions,
                };
            } else {
                let recall = atom.path.clone();
                actions = actions.child(ui::Button::new("learn-practise").label("Recall now").leading(ui::Icon::new("play")).primary().on_click(cx.listener(move |this, _, window, cx| this.practise(&recall, window, cx))));
                // The memory, attached to the lesson's chat in a Tutor pane beside Learn.
                let ask = atom.path.clone();
                actions = actions.child(
                    ui::Button::new("learn-ask-tutor")
                        .label("Ask the tutor")
                        .leading(ui::Icon::new("message-circle-question-mark"))
                        .outline()
                        .tooltip("Talk it through with the lesson's tutor")
                        .on_click(cx.listener(move |this, _, _, cx| this.ask_tutor_about(&ask, "its card in the lesson's graph", false, cx))),
                );
            }
            if atom.memory.is_new() {
                actions = actions.child(ui::Button::new("learn-known").label("I know this").ghost().tooltip("Counts it as learned (an Easy first review), so the lesson can start further along").on_click(cx.listener(move |this, _, _, cx| this.mark_known(&known, cx))));
            }
            let text = if skill { atom.description.clone() } else { atom.question.clone() };
            (if skill { NodeKind::Skill } else { NodeKind::Memory }, atom.title.clone(), eyebrow, parts.join(" · "), if skill { "What mastering it looks like" } else { "Question" }, text, actions)
        };
        // The text scrolls past its height, with a fade at its foot while there is more below.
        let scroll = self.card_scroll.clone();
        let more = {
            let max = scroll.max_offset().y;
            max > px(1.) && -scroll.offset().y < max - px(1.)
        };
        let surface = c.floating();
        let body = (!text.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(div().text_style(ui::Type::Caption).font_weight(FontWeight::SEMIBOLD).text_color(c.muted_foreground).child(label.to_uppercase()))
                .child(
                    // The scrollbar sits on this frame, which doesn't scroll: inside the
                    // scrolling element it would move with the text and seem stuck.
                    div()
                        .id("learn-card-text-frame")
                        .relative()
                        .child(
                            div()
                                .id("learn-card-text")
                                .max_h(px(CARD_TEXT_HEIGHT))
                                .overflow_y_scroll()
                                .track_scroll(&scroll)
                                .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
                                .child(div().pr_2().child(self.card_markdown(format!("{path}#card"), &text, CARD_WIDTH - 52., cx))),
                        )
                        .when(more, |d| d.child(div().absolute().left_0().right_0().bottom_0().h(px(36.)).bg(linear_gradient(180., linear_color_stop(surface.opacity(0.), 0.), linear_color_stop(surface, 1.)))))
                        .vertical_scrollbar(&scroll),
                )
        });
        Some(ui::themed(
            c.floating_scope(),
            ui::floating_surface(&c)
                .id("learn-card")
                .occlude()
                .w(px(CARD_WIDTH))
                .max_w_full()
                .rounded(ui::radius::XL)
                .px_5()
                .pt_4()
                .pb_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().flex_none().size(px(8.)).rounded_full().bg(kind.color(&c)))
                                .child(div().flex_1().min_w_0().truncate().text_style(ui::Type::Caption).font_weight(FontWeight::SEMIBOLD).text_color(c.muted_foreground).child(eyebrow.to_uppercase()))
                                .child(close),
                        )
                        // The whole title, wrapped; an unreasonably long one stops at three lines.
                        .child(div().text_style(ui::Type::Large).font_weight(FontWeight::SEMIBOLD).line_height(rems(1.35)).line_clamp(3).text_ellipsis().child(title))
                        .when(!meta.is_empty(), |d| d.child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(meta))),
                )
                .children(body)
                .child(actions.pt_1().flex().flex_wrap().items_center().gap_2().child(div().flex_1()).child(open)),
        ))
    }
}

/// The stage header's hover card: every stage of a lesson's making, those
/// done, the one under way (with the tutor's line on it) and those to come,
/// scrolling when the card is taller than its room.
#[derive(Clone)]
struct StageCard {
    at: usize,
    summary: SharedString,
}

impl Render for StageCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = ui::colors(cx);
        let mut list = div().id("learn-stage-list").flex().flex_col().gap(px(2.)).max_h(px(560.)).overflow_y_scroll();
        for (i, s) in Stage::ALL.iter().enumerate() {
            let (icon, tone) = if i < self.at { ("circle-check", c.success) } else if i == self.at { ("circle-dot", c.accent) } else { ("circle", c.muted_foreground.opacity(0.6)) };
            let now = i == self.at;
            let mut text = div()
                .flex()
                .flex_col()
                .gap(px(1.))
                .min_w_0()
                .child(div().text_style(if now { ui::Type::BodyStrong } else { ui::Type::Body }).text_color(if i > self.at { c.muted_foreground } else { c.foreground }).child(s.label()))
                .child(div().text_style(ui::Type::Caption).text_color(c.muted_foreground).child(s.description()));
            if now && self.summary.as_ref() != s.description() {
                text = text.child(div().pt(px(2.)).text_style(ui::Type::Caption).text_color(c.foreground).child(self.summary.clone()));
            }
            list = list.child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .px_2()
                    .py(px(6.))
                    .rounded(ui::radius::MD)
                    .when(now, |d| d.bg(c.accent.opacity(0.1)))
                    .child(div().pt(px(2.)).flex_none().child(ui::Icon::new(icon).size_px(px(14.)).color(tone)))
                    .child(text),
            );
        }
        ui::themed(
            c.floating_scope(),
            ui::floating_surface(&c)
                .id("learn-stage-card")
                // Its scrolls and clicks are its own, never the graph's under it.
                .occlude()
                .w(px(340.))
                .p_2()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().px_2().pt_1().pb(px(2.)).text_style(ui::Type::Caption).text_color(c.muted_foreground).child(format!("Making the lesson · step {} of {}", self.at + 1, Stage::ALL.len())))
                .child(list),
        )
    }
}
