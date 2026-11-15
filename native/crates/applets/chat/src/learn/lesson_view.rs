//! A lesson's page: its graph across the whole pane, the lesson list put
//! away, and one floating bar at the bottom (Macklin, October 29, 2026:
//! "the UI should be a floating bar at the bottom … don't cram too much
//! information, make it visually appealing").
//!
//! - **The bar:** back to the lessons; the lesson's name with a ring of its
//!   progress; Review (its memories due); the lesson's note; Fit; and
//!   Progress. Atoms and quizzes aren't made here: the lesson's agent
//!   writes them (docs/learn.md, milestone 2).
//! - **Unit N** (the bar's last button) opens the unit popup above the bar:
//!   the unit being worked on, each of its skills and its assignment with
//!   where it stands, the one next step and the course page
//!   (`course_page.rs`), which holds what the popup's tabs used to (today's
//!   work, what's coming back, the tutor's changes).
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

use super::graph_view::{GraphNode, MapLesson, NodeKind};
use super::pane::LearnPane;
use super::render::{count, percent};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use learn::atom::Kind;
use learn::graph::GraphItem;
use learn::library::{Entry, Item};
use learn::map::MapKind;
use learn::pipeline::Stage;
use learn::schedule::short_interval;
use learn::test_atom;
use std::rc::Rc;
use ui::ScrollableElement as _;
use ui::StyledExt as _;

/// What [`LearnPane::map_of`] keeps its map for: the scan, and each shown
/// lesson with its atoms', tests' and assignments' counts.
pub(super) type MapKey = (u64, Vec<(usize, usize, usize, usize)>);

/// A lesson's card groups ([`learn::library::LessonData::card_groups_by_atom`]):
/// the lesson, its groups, and each atom's group.
pub(super) type CardGroups = (usize, Vec<learn::cards::CardGroup>, Vec<usize>);

/// The unit popup's rows scroll past this height.
const UNIT_ROWS_HEIGHT: f32 = 320.;
const PANEL_WIDTH: f32 = 480.;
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
        let whole: Option<AnyElement> = (self.tutor_open && self.tutor_large)
            .then(|| div().absolute().inset_0().p_3().child(self.render_tutor(li, c, cx)).into_any_element());
        let above: Option<AnyElement> = if self.tutor_open && !self.tutor_large {
            Some(self.render_tutor(li, c, cx).into_any_element())
        } else if self.tutor_open {
            None
        } else {
            self.progress_open.then(|| self.render_progress(li, c, cx).into_any_element())
        };
        // A selected node's card opens beside the node: to its right, or to
        // its left near the right edge, kept inside the page above the bar.
        // A card not drawn one by one is placed by its moon.
        let place = if self.progress_open || self.tutor_open {
            None
        } else {
            self.selected
                .as_ref()
                .and_then(|path| self.graph.read(cx).place_of(path).or_else(|| self.graph.read(cx).place_of(&self.card_moon(path)?)))
        };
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
                if y - 28. + CARD_GUESS > floor {
                    (left, Edge::Bottom(floor.max(CARD_GUESS)))
                } else {
                    (left, Edge::Top((y - 28.).max(12.)))
                }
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
            self.card_at.set(Some((
                left,
                match edge {
                    Edge::Top(top) => top,
                    Edge::Bottom(bottom) => bottom - CARD_GUESS,
                },
            )));
            let placed = div().absolute().left(px(left)).w(px(CARD_WIDTH));
            Some(
                match edge {
                    Edge::Top(top) => placed.top(px(top)),
                    Edge::Bottom(bottom) => placed.bottom(px(h - bottom)),
                }
                .child(card),
            )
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
                        div()
                            .occlude()
                            .px_3()
                            .py_1()
                            .rounded_full()
                            .bg(c.floating())
                            .border_1()
                            .border_color(c.floating_edge())
                            .text_style(ui::Type::Small)
                            .text_color(if *error { c.danger } else { c.muted_foreground })
                            .child(text.clone())
                    }))
                    .children(above)
                    .child(self.render_bar(li, c, cx)),
            )
            .children(whole)
            .into_any_element()
    }

    /// The map's nodes and edges (`learn::map`): the lesson as it is now,
    /// or every lesson when the map shows them all. A skill's cards are one
    /// moon (`learn::cards::CardGroup`); a group of at most
    /// [`MAP_OPEN_CARDS`] opens into its cards while it is focused and the
    /// zoom is past [`MAP_OPEN_ZOOM`].
    fn feed_graph(&self, li: usize, now: chrono::DateTime<chrono::Utc>, cx: &mut Context<Self>) {
        let shown: Vec<usize> = if self.map_all { (0..self.library.lessons.len()).collect() } else { vec![li] };
        let lessons: Vec<&learn::library::LessonData> = shown.iter().map(|&l| &self.library.lessons[l]).collect();
        let map = self.map_of(&shown, &lessons);
        let groups = self.map_card_groups(&shown, now);
        let scale = self.graph.read(cx).scale();
        let open_before = self.map_open.borrow().clone();
        let mut open_now: Option<String> = None;
        let mut extra: Vec<GraphNode> = Vec::new();
        let mut nodes: Vec<GraphNode> = Vec::with_capacity(map.nodes.len());
        for (index, n) in map.nodes.iter().enumerate() {
            let data = lessons[n.lesson];
            if let (MapKind::Cards, Some(key)) = (n.kind, n.group.as_ref()) {
                let group = groups.iter().find(|(l, _, _)| *l == shown[n.lesson]).and_then(|(_, g, _)| g.iter().find(|g| &g.key == key));
                let path = group_path(data, key);
                let (cards, ring, mastered) =
                    group.map_or((0, 0., false), |g| (g.cards, g.ring(), g.ready > 0 && g.counts.mastered == g.reviews));
                let title = match key {
                    learn::cards::GroupKey::Skill(_) => count(cards, "card", "cards"),
                    learn::cards::GroupKey::Deck(deck) => {
                        format!("{} · {}", deck.rsplit('/').next().unwrap_or(deck).trim_end_matches(".md"), count(cards, "card", "cards"))
                    }
                };
                // Opened: focused (its skill, itself or one of its cards selected), zoomed in, small enough.
                let anchor = n.parent.map_or(index, |p| p);
                let threshold = if open_before.as_deref() == Some(path.as_str()) { MAP_CLOSE_ZOOM } else { MAP_OPEN_ZOOM };
                let members: Vec<usize> = if cards <= MAP_OPEN_CARDS && scale > threshold { group_cards(data, key) } else { Vec::new() };
                let focused = self.selected.as_ref().is_some_and(|s| {
                    *s == path
                        || nodes.get(anchor).is_some_and(|a: &GraphNode| &a.path == s)
                        || members.iter().any(|&m| data.atoms[m].path == *s)
                });
                if focused && !members.is_empty() {
                    open_now = Some(path.clone());
                    for m in members {
                        let atom = &data.atoms[m];
                        let heading = data.deck_card(m).map_or_else(|| atom.title.clone(), |c| c.heading.clone());
                        extra.push(GraphNode {
                            path: atom.path.clone(),
                            title: heading,
                            kind: NodeKind::Memory,
                            mastery: data.mastery(&self.scheduler, m, now),
                            mastered: data.is_mastered(&self.scheduler, m, now),
                            lesson: n.lesson,
                            parent: Some(anchor),
                            depth: n.depth,
                            row: n.row,
                            count: None,
                        });
                    }
                }
                nodes.push(GraphNode {
                    path,
                    title,
                    kind: NodeKind::Cards,
                    mastery: ring,
                    mastered,
                    lesson: n.lesson,
                    parent: n.parent,
                    depth: n.depth,
                    row: n.row,
                    count: Some(cards),
                });
                continue;
            }
            let (path, title, mastery, mastered) = match n.item {
                GraphItem::Atom(i) => (
                    data.atoms[i].path.clone(),
                    data.atoms[i].title.clone(),
                    data.mastery(&self.scheduler, i, now),
                    data.is_mastered(&self.scheduler, i, now),
                ),
                GraphItem::Test(t) => {
                    let test = &data.tests[t];
                    (test.path.clone(), test.title.clone(), test.score.unwrap_or(0.), test.score.is_some_and(|s| s >= 0.75))
                }
                GraphItem::Assignment(a) => {
                    let a = &data.assignments[a];
                    (a.path.clone(), a.heading.clone(), a.score().unwrap_or(0.), a.passed(data.lesson.mastery_threshold))
                }
            };
            let kind = match n.kind {
                MapKind::Skill => NodeKind::Skill,
                MapKind::Memory => NodeKind::Memory,
                MapKind::Test => NodeKind::Test,
                MapKind::Assignment => NodeKind::Assignment,
                MapKind::Cards => NodeKind::Cards,
            };
            nodes.push(GraphNode {
                path,
                title,
                kind,
                mastery,
                mastered,
                lesson: n.lesson,
                parent: n.parent,
                depth: n.depth,
                row: n.row,
                count: None,
            });
        }
        // An opened group's cards come last, so every other node keeps its index.
        nodes.extend(extra);
        *self.map_open.borrow_mut() = open_now;
        let map_lessons: Vec<MapLesson> = lessons
            .iter()
            .map(|data| {
                let skills: Vec<usize> = (0..data.atoms.len()).filter(|&i| data.atoms[i].kind == Kind::Skill).collect();
                let done = skills.iter().filter(|&&i| data.is_mastered(&self.scheduler, i, now)).count();
                MapLesson { title: data.lesson.title.clone(), done, total: skills.len() }
            })
            .collect();
        let home = shown.iter().position(|&l| l == li).unwrap_or(0);
        let data = &self.library.lessons[li];
        let current = self.current_skill_of(li).map(|s| data.atoms[s].path.clone());
        // A selected card not drawn one by one: its moon is selected on the map.
        let selected = self.selected.clone().map(|s| if nodes.iter().any(|n| n.path == s) { s } else { self.card_moon(&s).unwrap_or(s) });
        self.graph.update(cx, |graph, cx| graph.set_data(nodes, map.edges.clone(), map_lessons, home, current, selected, cx));
    }

    /// [`learn::map::build`] of the shown lessons, kept until a scan, a
    /// change of the lessons shown, or of their atoms', tests' or
    /// assignments' count (the app's own edits between scans). The map is
    /// fed every frame it moves: a zoom of an 11,000-atom course built it
    /// each frame, 17 ms of a 33 ms frame (November 5, 2026).
    fn map_of(&self, shown: &[usize], lessons: &[&learn::library::LessonData]) -> Rc<learn::map::Map> {
        let key: MapKey = (
            self.scans,
            shown
                .iter()
                .map(|&l| {
                    (l, self.library.lessons[l].atoms.len(), self.library.lessons[l].tests.len(), self.library.lessons[l].assignments.len())
                })
                .collect(),
        );
        if let Some((k, map)) = self.map_built.borrow().as_ref()
            && *k == key
        {
            return map.clone();
        }
        let map = Rc::new(learn::map::build(lessons));
        *self.map_built.borrow_mut() = Some((key, map.clone()));
        map
    }

    /// The shown lessons' card groups, kept until the library, the day's
    /// reviews, the Cards tab's writes or the minute change (a 30,000-review
    /// lesson's take about 10 ms, and the map is fed every frame it moves).
    pub(super) fn map_card_groups(&self, shown: &[usize], now: chrono::DateTime<chrono::Utc>) -> std::rc::Rc<Vec<CardGroups>> {
        let done: u32 = self.library.lessons.iter().map(|l| l.done_today.0 + l.done_today.1).sum();
        let key = (self.scans, shown.to_vec(), done, self.cards.generation, now.timestamp() / 60);
        if let Some((k, groups)) = self.map_groups.borrow().as_ref()
            && *k == key
        {
            return groups.clone();
        }
        let groups: Vec<CardGroups> = shown
            .iter()
            .filter(|&&l| !self.library.lessons[l].decks.is_empty())
            .map(|&l| {
                let (groups, member) = self.library.lessons[l].card_groups_by_atom(&self.scheduler, now);
                (l, groups, member)
            })
            .collect();
        let groups = std::rc::Rc::new(groups);
        *self.map_groups.borrow_mut() = Some((key, groups.clone()));
        groups
    }

    /// The moon of cards a deck card's review is gathered into on the map.
    pub(super) fn card_moon(&self, path: &str) -> Option<String> {
        let (li, ai) = self.find_atom(path)?;
        let data = &self.library.lessons[li];
        let card = data.atoms[ai].card.as_ref()?;
        let key = data
            .skills_of_memory(ai)
            .first()
            .map_or_else(|| learn::cards::GroupKey::Deck(card.deck.clone()), |&s| learn::cards::GroupKey::Skill(s));
        Some(group_path(data, &key))
    }

    /// A moon of cards, by its path on the map: its lesson and its group.
    pub(super) fn group_of_path(&self, path: &str) -> Option<(usize, learn::cards::GroupKey)> {
        let (lesson, rest) = path.split_once("#cards/")?;
        let li = self.library.lessons.iter().position(|d| d.lesson.path == lesson)?;
        let data = &self.library.lessons[li];
        if let Some(skill) = rest.strip_prefix("skill/") {
            return Some((li, learn::cards::GroupKey::Skill(data.atoms.iter().position(|a| a.path == skill)?)));
        }
        Some((li, learn::cards::GroupKey::Deck(rest.strip_prefix("deck/")?.to_owned())))
    }

    /// A moon of cards opened from the map: the Cards tab, filtered to its skill or deck.
    pub fn open_group(&mut self, li: usize, key: learn::cards::GroupKey, cx: &mut Context<Self>) {
        let lesson = self.library.lessons[li].lesson.path.clone();
        self.selected = None;
        match key {
            learn::cards::GroupKey::Skill(s) => self.show_cards(&lesson, None, Some(s), None, cx),
            learn::cards::GroupKey::Deck(d) => self.show_cards(&lesson, Some(d), None, None, cx),
        }
    }

    fn render_bar(&self, li: usize, c: ui::Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let data = &self.library.lessons[li];
        let unit_label = { self.current_unit_of(li).map_or("Progress".to_owned(), |u| format!("Unit {}", u + 1)) };
        let progress = self.progress_of(li);
        let fraction = if progress.total == 0 { 0. } else { progress.mastered as f32 / progress.total as f32 };
        let due = self.queue_of(Some(li)).iter().filter(|q| matches!(q.item, Item::Memory(_))).count();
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
            .child(
                ui::Button::new("learn-back")
                    .icon("arrow-left")
                    .ghost()
                    .tooltip("All lessons")
                    .on_click(cx.listener(|this, _, _, cx| this.back(cx))),
            )
            .child(rule())
            .child(
                div()
                    .px_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(ui::ProgressRing::new(fraction, 20.).stroke(3.).color(c.success))
                    .child(
                        div()
                            .min_w_0()
                            .max_w(px(if narrow { 130. } else { 240. }))
                            .truncate()
                            .text_style(ui::Type::BodyStrong)
                            .child(data.lesson.title.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_style(ui::Type::Caption)
                            .text_color(c.muted_foreground)
                            .tabular_nums()
                            .child(format!("{}/{}", progress.mastered, progress.total)),
                    ),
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
                d.child(
                    ui::Button::new("learn-open-lesson")
                        .icon("file-text")
                        .ghost()
                        .tooltip("The lesson's note")
                        .on_click(cx.listener(move |this, _, _, cx| this.open_note(&lesson_path, cx))),
                )
                .child(
                    ui::Button::new("learn-graph-fit")
                        .icon("scan")
                        .ghost()
                        .tooltip("Fit the map")
                        .on_click(cx.listener(|this, _, _, cx| this.graph.update(cx, |g, cx| g.fit(cx)))),
                )
                .child(
                    ui::Button::new("learn-graph-current")
                        .icon("target")
                        .ghost()
                        .tooltip("The current skill")
                        .on_click(cx.listener(|this, _, _, cx| this.graph.update(cx, |g, cx| g.show_current(cx)))),
                )
                .child(
                    ui::Button::new("learn-map-all")
                        .icon("network")
                        .ghost()
                        .selected(self.map_all)
                        .tooltip(if self.map_all { "Only this lesson" } else { "Every lesson" })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.map_all = !this.map_all;
                            cx.notify();
                        })),
                )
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
                    .label(unit_label)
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
            let fill = if i < at {
                c.success
            } else if i == at {
                c.accent
            } else {
                c.border
            };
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
                    .child(div().flex_none().text_style(ui::Type::Caption).text_color(c.muted_foreground).tabular_nums().child(format!(
                        "step {} of {}",
                        at + 1,
                        Stage::ALL.len()
                    )))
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
                d.child(
                    ui::Button::new("learn-tutor-pane")
                        .icon("panel-right")
                        .ghost()
                        .small()
                        .tooltip("Open as a pane")
                        .on_click(cx.listener(|this, _, _, cx| this.open_tutor_pane(cx))),
                )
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
                        .description("This lesson has no tutor yet. Start one to take you through it: it grades your work, helps when you're stuck and adjusts the course with its agents.")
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

    /// The bar's unit popup: the unit being worked on (its name, where it
    /// is in the course, how far), each skill and assignment in it with
    /// where it stands, its one next step and the course page (November 2,
    /// 2026: it had six tabs; Next, Upcoming and Overdue are now the course
    /// page's Today, and Decisions its Changes). A row opens its skill or
    /// assignment.
    fn render_progress(&self, li: usize, c: ui::Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let data = &self.library.lessons[li];
        let units = self.units_of(li);
        let current = self.current_unit_of(li);
        let lesson_path = data.lesson.path.clone();
        let course = ui::Button::new("learn-unit-course").label("Course page").trailing_icon("arrow-right").ghost().small().on_click(
            cx.listener(move |this, _, _, cx| {
                this.progress_open = false;
                this.show_course(&lesson_path, cx);
            }),
        );
        let step = self.next_step_of(li);
        let next = step.clone().map(|step| {
            let label = data.step_label(&step);
            ui::Button::new("learn-unit-next")
                .label(label.clone())
                .tooltip(label)
                .leading(ui::Icon::new("play"))
                .primary()
                .small()
                .max_w(px(320.))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.progress_open = false;
                    this.take_step(li, step.clone(), window, cx);
                }))
        });
        let mut body = div().flex().flex_col().gap_2();
        let current_skill = self.current_skill_of(li);
        match current {
            None => {
                let text = if units.is_empty() {
                    "No units yet: a unit is the skills an assignment needs, then that assignment."
                } else {
                    "Every unit is done."
                };
                body = body.child(div().px_1().py_2().text_style(ui::Type::Small).text_color(c.muted_foreground).child(text));
            }
            Some(u) => {
                let unit = &units[u];
                let left = if unit.minutes_left > 0 {
                    format!(" · ≈ {} left", learn::lesson::minutes_label(unit.minutes_left))
                } else {
                    String::new()
                };
                let header = div()
                    .px_1()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().text_style(ui::Type::Title).line_clamp(2).child(unit.name(data, u)))
                    .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).tabular_nums().child(format!(
                        "Unit {} of {} · {} of {} skills{left}",
                        u + 1,
                        units.len(),
                        unit.done,
                        unit.skills
                    )));
                // One segment a skill, in the step colours.
                let mut segments = div().px_1().flex().gap(px(3.));
                let mut rows = div().id("learn-unit-rows").flex().flex_col().gap_px().max_h(px(UNIT_ROWS_HEIGHT)).overflow_y_scrollbar();
                for (k, entry) in unit.entries.iter().enumerate() {
                    match *entry {
                        Entry::Atom(ai) if data.atoms[ai].kind == Kind::Skill => {
                            let (step, _, badge) = self.skill_standing(li, ai, current_skill, c);
                            let color = match step {
                                ui::Step::Done | ui::Step::Credited => c.success,
                                ui::Step::Now => c.accent,
                                ui::Step::Partly => c.warning,
                                ui::Step::ToDo => c.floating_edge(),
                            };
                            segments = segments.child(div().flex_1().h(px(4.)).rounded_full().bg(color));
                            let path = data.atoms[ai].path.clone();
                            let now_row = step == ui::Step::Now;
                            rows = rows.child(
                                div()
                                    .id(("learn-unit-row", k))
                                    .flex()
                                    .items_center()
                                    .gap_2p5()
                                    .px_1()
                                    .py_1()
                                    .rounded(ui::radius::MD)
                                    .cursor_pointer()
                                    .when(now_row, |d| d.bg(c.floating_selected()))
                                    .hover(move |s| s.bg(c.floating_hover()))
                                    .child(ui::StepMark::new(step))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_style(ui::Type::Body)
                                            .text_color(if matches!(step, ui::Step::Done | ui::Step::Credited) {
                                                c.muted_foreground
                                            } else {
                                                c.foreground
                                            })
                                            .child(data.atoms[ai].title.clone()),
                                    )
                                    .child(div().flex_none().child(badge))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.progress_open = false;
                                        this.open_skill(&path, window, cx);
                                    })),
                            );
                        }
                        Entry::Atom(_) => {}
                        Entry::Assignment(a) => {
                            let (step, badge) = self.assignment_standing(li, a);
                            let path = data.assignments[a].path.clone();
                            rows = rows.child(
                                div()
                                    .id(("learn-unit-row", k))
                                    .flex()
                                    .items_center()
                                    .gap_2p5()
                                    .px_1()
                                    .py_1()
                                    .rounded(ui::radius::MD)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(c.floating_hover()))
                                    .child(ui::StepMark::new(step))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_style(ui::Type::BodyStrong)
                                            .child(data.assignments[a].heading.clone()),
                                    )
                                    .child(div().flex_none().child(badge))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.progress_open = false;
                                        this.open_assignment(&path, window, cx);
                                    })),
                            );
                        }
                    }
                }
                body = body.child(header).child(segments.mt_1()).child(rows);
            }
        }
        let foot = div()
            .mt_1()
            .pt_2p5()
            .border_t_1()
            .border_color(c.floating_edge())
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .children(next)
            .child(course);
        ui::themed(
            c.floating_scope(),
            ui::floating_surface(&c)
                .id("learn-progress-panel")
                .occlude()
                .w(px(PANEL_WIDTH))
                .max_w_full()
                .rounded(ui::radius::XL)
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(body)
                .child(foot),
        )
    }

    /// The selected node's card, above the bar.
    fn render_card(&self, li: usize, c: ui::Colors, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let now = chrono::Utc::now();
        let data = &self.library.lessons[li];
        let path = self.selected.clone()?;
        let close = ui::Button::new("learn-card-close")
            .icon("x")
            .ghost()
            .small()
            .tooltip("Close")
            .on_click(cx.listener(|this, _, _, cx| this.select_atom(None, cx)));
        let open = {
            let path = path.clone();
            ui::Button::new("learn-card-note")
                .icon("file-text")
                .ghost()
                .tooltip("Open its note")
                .on_click(cx.listener(move |this, _, _, cx| this.open_note(&path, cx)))
        };
        let (kind, title, eyebrow, meta, label, text, actions): (NodeKind, String, String, String, &str, String, Div) = if let Some(ti) =
            data.tests.iter().position(|t| t.path == path)
        {
            let test = &data.tests[ti];
            let state = match (test.status, test.score) {
                (test_atom::Status::Taken, Some(score)) => format!("taken, {}", percent(score)),
                (test_atom::Status::Started, _) => "started".to_owned(),
                _ => "ready".to_owned(),
            };
            let meta = format!("{} · {state}", count(test.questions.len(), "question", "questions"));
            let take = test.path.clone();
            let open = test.is_open();
            let actions = div().child(if open {
                ui::Button::new("learn-take-test")
                    .label(if test.status == test_atom::Status::Started { "Continue" } else { "Take test" })
                    .leading(ui::Icon::new("play"))
                    .primary()
                    .on_click(cx.listener(move |this, _, window, cx| this.start_test(&take, window, cx)))
            } else {
                // A taken test opens on its results, its answers and explanations to review.
                ui::Button::new("learn-take-test")
                    .label("Review answers")
                    .outline()
                    .on_click(cx.listener(move |this, _, window, cx| this.start_test(&take, window, cx)))
            });
            let eyebrow = if test.recheck { "Re-check".to_owned() } else { test.kind.label().to_owned() };
            let tests = test.tests.iter().map(|t| format!("- {t}")).collect::<Vec<_>>().join("\n");
            let text = if test.recheck && !test.targets.is_empty() {
                format!("{tests}\n\n**Aims at:** {}", test.targets.join("; "))
            } else {
                tests
            };
            (NodeKind::Test, test.title.clone(), eyebrow, meta, "What it tests", text, actions)
        } else if let Some(a) = data.assignments.iter().find(|a| a.path == path) {
            let threshold = data.lesson.mastery_threshold;
            let mut meta = vec![a.status.label().to_owned(), count(a.parts.len(), "part", "parts")];
            if let Some(score) = a.score() {
                meta.push(format!("score {}{}", percent(score), if a.passed(threshold) { ", passed" } else { "" }));
            }
            if let Some(redo) = &a.redo {
                meta.push(format!("redo {}", redo.due.format("%b %-d")));
            }
            let open = a.path.clone();
            let label = match a.status {
                learn::assignment::Status::Assigned => "Start assignment",
                _ if a.in_progress() => "Continue",
                learn::assignment::Status::Submitted | learn::assignment::Status::Grading => "Open (waiting for grades)",
                _ => "Open",
            };
            let actions = div().child(
                ui::Button::new("learn-open-assignment")
                    .label(label)
                    .leading(ui::Icon::new("hammer"))
                    .primary()
                    .on_click(cx.listener(move |this, _, window, cx| this.open_assignment(&open, window, cx))),
            );
            let eyebrow = if a.capstone { "Assignment · capstone".to_owned() } else { "Assignment".to_owned() };
            let mut text = a.goal.clone();
            if !a.tests.is_empty() {
                text.push_str(&format!("\n\n**Tests:** {}", a.tests.join(", ")));
            }
            (NodeKind::Assignment, a.heading.clone(), eyebrow, meta.join(" · "), "Goal", text, actions)
        } else if let Some((gl, key)) = self.group_of_path(&path) {
            // A moon of cards: its counts, and the Cards tab filtered to it.
            let group_data = &self.library.lessons[gl];
            let group = group_data.card_groups(&self.scheduler, now).into_iter().find(|g| g.key == key)?;
            let (title, eyebrow) = match &key {
                learn::cards::GroupKey::Skill(s) => (format!("Cards of {}", group_data.atoms[*s].title), "Cards · a skill's".to_owned()),
                learn::cards::GroupKey::Deck(d) => {
                    (d.rsplit('/').next().unwrap_or(d).trim_end_matches(".md").to_owned(), "Cards · a deck's".to_owned())
                }
            };
            let mut meta = vec![count(group.cards, "card", "cards"), count(group.reviews, "review", "reviews")];
            if group.ready > 0 {
                meta.push(format!("{} at the bar", percent(group.ring())));
            }
            let counts = group.counts;
            let lines: Vec<String> = learn::cards::CardState::ALL
                .iter()
                .filter(|s| counts.get(**s) > 0)
                .map(|s| format!("- {}: {}", s.label(), counts.get(*s)))
                .chain((counts.leeches > 0).then(|| format!("- leeches: {}", counts.leeches)))
                .collect();
            let opens = if group.cards > MAP_OPEN_CARDS {
                format!("\n\nToo many to show one by one on the map ({} past {MAP_OPEN_CARDS}): the Cards tab lists them.", group.cards)
            } else {
                format!("\n\nZoomed in past {MAP_OPEN_ZOOM}×, its cards show one by one around the skill.")
            };
            let link = key.clone();
            let actions = div().child(
                ui::Button::new("learn-open-cards")
                    .label("Open in Cards")
                    .leading(ui::Icon::new("layers"))
                    .primary()
                    .on_click(cx.listener(move |this, _, _, cx| this.open_group(gl, link.clone(), cx))),
            );
            (NodeKind::Cards, title, eyebrow, meta.join(" · "), "By state", format!("{}{opens}", lines.join("\n")), actions)
        } else {
            let ai = data.atoms.iter().position(|a| a.path == path)?;
            let atom = &data.atoms[ai];
            let skill = atom.kind == Kind::Skill;
            let mastery = data.mastery(&self.scheduler, ai, now);
            let when = match atom.memory.due {
                _ if atom.memory.is_new() => "new".to_owned(),
                Some(due) if due > now => format!("{} in {}", if skill { "quiz" } else { "review" }, short_interval(due - now)),
                _ => {
                    if skill {
                        "needs a new quiz".to_owned()
                    } else {
                        "due now".to_owned()
                    }
                }
            };
            let eyebrow = match atom.bloom {
                Some(bloom) => format!("{} · {}", atom.kind.label(), bloom.label()),
                None => atom.kind.label().to_owned(),
            };
            let mut parts = Vec::new();
            if skill {
                // Its standing (needs more evidence, placed, passed, mastered…); the meter shows the range.
                parts.push(super::skill_view::standing(data, &self.scheduler, ai, now).label.to_lowercase());
                if data.measure(ai).has_evidence() {
                    parts.push(format!("{} shown", percent(mastery)));
                }
            } else if !atom.memory.is_new() {
                parts.push(format!("{} recall", percent(mastery)));
            }
            parts.push(when);
            if atom.memory.is_new() {
                let missing: Vec<String> = atom
                    .requires
                    .iter()
                    .filter(|r| data.atom_named(r).is_some_and(|i| !data.is_passed(&self.scheduler, i, now)))
                    .cloned()
                    .collect();
                if !missing.is_empty() {
                    parts.push(format!("builds on {}", missing.join(", ")));
                }
            }
            let known = atom.path.clone();
            let mut actions = div();
            if skill {
                let study_next = data.next_content(ai).is_some();
                if !atom.content.is_empty() || data.explainer_of(ai).is_some() {
                    let study = atom.path.clone();
                    let has_content = !atom.content.is_empty();
                    let button = ui::Button::new("learn-explainer")
                        .label(if has_content { "Study" } else { "Read explainer" })
                        .leading(ui::Icon::new("book-open"))
                        .tooltip(if has_content { "Its readings, videos and explainers" } else { "Its explainer" })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if has_content { this.open_skill(&study, window, cx) } else { this.open_explainer(&study, cx) }
                        }));
                    actions = actions.child(if study_next { button.primary() } else { button.outline() });
                }
                let ready = data
                    .open_test_of(ai)
                    .map(|t| (data.tests[t].path.clone(), data.tests[t].status == test_atom::Status::Started, data.tests[t].recheck));
                if let Some((test, started, recheck)) = ready {
                    let button = ui::Button::new("learn-take-test")
                        .label(if started {
                            "Continue check"
                        } else if recheck {
                            "Take re-check"
                        } else {
                            "Take check"
                        })
                        .on_click(cx.listener(move |this, _, window, cx| this.start_test(&test, window, cx)));
                    actions = actions.child(if study_next { button.outline() } else { button.primary() });
                }
                if let Some(a) = data
                    .assignments_of(ai)
                    .into_iter()
                    .find(|&a| data.assignment_ready(&self.scheduler, a, now) || data.assignments[a].in_progress())
                {
                    let open = data.assignments[a].path.clone();
                    let label = if data.assignments[a].in_progress() { "Continue assignment" } else { "Start assignment" };
                    actions = actions.child(
                        ui::Button::new("learn-card-assignment")
                            .label(label)
                            .leading(ui::Icon::new("hammer"))
                            .outline()
                            .tooltip(data.assignments[a].heading.clone())
                            .on_click(cx.listener(move |this, _, window, cx| this.open_assignment(&open, window, cx))),
                    );
                }
                // Study opens the skill's page; without content, it has its own button.
                if atom.content.is_empty() {
                    let details = atom.path.clone();
                    actions = actions.child(
                        ui::Button::new("learn-card-details")
                            .label("Skill page")
                            .leading(ui::Icon::new("target"))
                            .ghost()
                            .tooltip("Its estimate, range, check and evidence")
                            .on_click(cx.listener(move |this, _, window, cx| this.open_skill(&details, window, cx))),
                    );
                }
                let ask = atom.path.clone();
                actions = actions.child(
                    ui::Button::new("learn-ask-tutor")
                        .icon("message-circle-question-mark")
                        .ghost()
                        .tooltip("Ask the tutor about it")
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.ask_tutor_about(&ask, "its card in the lesson's graph", false, cx)),
                        ),
                );
                if data.is_skipped(ai) {
                    let ask = atom.path.clone();
                    actions = actions.child(
                        ui::Button::new("learn-card-placement")
                            .label("Short placement")
                            .leading(ui::Icon::new("compass"))
                            .ghost()
                            .tooltip("Ask the tutor for a short placement on it and what it builds on")
                            .on_click(cx.listener(move |this, _, _, cx| this.ask_placement(&ask, cx))),
                    );
                }
            } else {
                let recall = atom.path.clone();
                actions = actions.child(
                    ui::Button::new("learn-practise")
                        .label("Recall now")
                        .leading(ui::Icon::new("play"))
                        .primary()
                        .on_click(cx.listener(move |this, _, window, cx| this.practise(&recall, window, cx))),
                );
                // The memory, attached to the lesson's chat in a Tutor pane beside Learn.
                let ask = atom.path.clone();
                actions = actions.child(
                    ui::Button::new("learn-ask-tutor")
                        .label("Ask the tutor")
                        .leading(ui::Icon::new("message-circle-question-mark"))
                        .outline()
                        .tooltip("Talk it through with the lesson's tutor")
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.ask_tutor_about(&ask, "its card in the lesson's graph", false, cx)),
                        ),
                );
            }
            // Any atom not yet mastered, new or started, can be skipped (Macklin, October 31, 2026).
            if !data.is_mastered(&self.scheduler, ai, now) && !data.is_skipped(ai) {
                let tip = if skill {
                    "Skip it: the suggestions move past it, and a short placement can measure it"
                } else {
                    "Counts it as known (an Easy review), so the lesson moves past it"
                };
                actions = actions.child(ui::Button::new("learn-known").label("I know this").ghost().tooltip(tip).on_click(
                    cx.listener(move |this, _, _, cx| if skill { this.skip_skill(&known, cx) } else { this.mark_known(&known, cx) }),
                ));
            }
            let text = if skill { atom.description.clone() } else { atom.question.clone() };
            (
                if skill { NodeKind::Skill } else { NodeKind::Memory },
                atom.title.clone(),
                eyebrow,
                parts.join(" · "),
                if skill { "What mastering it looks like" } else { "Question" },
                text,
                actions,
            )
        };
        // A skill's estimate with its range, against the pass and mastery bars.
        let meter = data
            .atoms
            .iter()
            .position(|a| a.path == path && a.kind == Kind::Skill)
            .filter(|&ai| data.measure(ai).has_evidence())
            .map(|ai| div().pt_1().child(super::skill_view::meter(data, ai, true)));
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
                .child(
                    div()
                        .text_style(ui::Type::Caption)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.muted_foreground)
                        .child(label.to_uppercase()),
                )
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
                        .when(more, |d| {
                            d.child(div().absolute().left_0().right_0().bottom_0().h(px(36.)).bg(linear_gradient(
                                180.,
                                linear_color_stop(surface.opacity(0.), 0.),
                                linear_color_stop(surface, 1.),
                            )))
                        })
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
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_style(ui::Type::Caption)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(c.muted_foreground)
                                        .child(eyebrow.to_uppercase()),
                                )
                                .child(close),
                        )
                        // The whole title, wrapped; an unreasonably long one stops at three lines.
                        .child(
                            div()
                                .text_style(ui::Type::Large)
                                .font_weight(FontWeight::SEMIBOLD)
                                .line_height(rems(1.35))
                                .line_clamp(3)
                                .text_ellipsis()
                                .child(title),
                        )
                        .when(!meta.is_empty(), |d| d.child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(meta)))
                        .children(meter),
                )
                .children(body)
                .child(actions.pt_1().flex().flex_wrap().items_center().gap_2().child(div().flex_1()).child(open)),
        ))
    }
}

impl LearnPane {
    /// The Progress panel's Decisions tab: each decision of the lesson's
    /// tutor, newest first, its moves, and Undo where it can be undone.
    pub(super) fn render_decisions(
        &self,
        li: usize,
        decisions: &[learn::decision::Decision],
        c: ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if decisions.is_empty() {
            return div().py_4().text_style(ui::Type::Small).text_color(c.muted_foreground).child("No decisions yet. After a check, an assignment or a placement, the tutor records here what it changed and why; each can be undone.").into_any_element();
        }
        let _ = li;
        let mut list = div().flex().flex_col().gap_2();
        for (k, d) in decisions.iter().enumerate() {
            let confirming = self.undo_confirm.as_deref() == Some(d.id.as_str());
            let id = d.id.clone();
            let mut row = div()
                .flex()
                .flex_col()
                .gap_1p5()
                .px_3()
                .py_2p5()
                .rounded(ui::radius::LG)
                .border_1()
                .border_color(c.floating_edge())
                .when(d.undone, |r| r.opacity(0.6))
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(div().text_style(ui::Type::Caption).text_color(c.muted_foreground).child(d.when.clone()))
                                .child(div().text_style(ui::Type::BodyStrong).child(d.title.replace("[[", "").replace("]]", ""))),
                        )
                        .child(if d.undone {
                            ui::Badge::new("Undone").into_any_element()
                        } else if d.undoable {
                            ui::Button::new(("learn-decision-undo", k))
                                .label("Undo")
                                .leading(ui::Icon::new("undo-2"))
                                .ghost()
                                .small()
                                .selected(confirming)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.undo_confirm =
                                        if this.undo_confirm.as_deref() == Some(id.as_str()) { None } else { Some(id.clone()) };
                                    cx.notify();
                                }))
                                .into_any_element()
                        } else {
                            div().text_style(ui::Type::Caption).text_color(c.muted_foreground).child("kept").into_any_element()
                        }),
                )
                .when(!d.moves.is_empty(), |r| {
                    r.child(
                        div().flex().flex_wrap().gap_1().children(d.moves.iter().map(|m| ui::Badge::new(m.replace('_', " ")).outline())),
                    )
                });
            if confirming {
                let id = d.id.clone();
                let changes = d
                    .changes
                    .iter()
                    .map(|ch| ch.path.rsplit('/').next().unwrap_or(&ch.path).trim_end_matches(".md").to_owned())
                    .collect::<Vec<_>>();
                row = row.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .pt_1()
                        .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(if changes.is_empty() {
                            "Undo restores what it changed, and logs the undo.".to_owned()
                        } else {
                            format!("Undo restores {} as they were before it; anything edited since is kept and named.", changes.join(", "))
                        }))
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(
                                    ui::Button::new(("learn-decision-undo-confirm", k))
                                        .label("Undo it")
                                        .primary()
                                        .small()
                                        .on_click(cx.listener(move |this, _, _, cx| this.undo_decision(&id, cx))),
                                )
                                .child(ui::Button::new(("learn-decision-undo-cancel", k)).label("Keep it").ghost().small().on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.undo_confirm = None;
                                        cx.notify();
                                    }),
                                )),
                        ),
                );
            }
            list = list.child(row);
        }
        list.into_any_element()
    }

    /// Undo on a decision: what its moves replaced, restored (`learn::decision::undo_report`).
    pub fn undo_decision(&mut self, id: &str, cx: &mut Context<Self>) {
        self.undo_confirm = None;
        let Some(vault) = self.vault.clone() else { return };
        let Some(li) = self.lesson_index() else { return };
        let folder = self.library.lessons[li].lesson.folder.clone();
        let store = crate::chat::Space::Learn.store_root();
        match learn::decision::undo_report(&vault, &store, &folder, id) {
            Ok(undone) => {
                crate::index::of(&vault).touched(undone.written.clone());
                self.notice = Some((
                    if undone.kept.is_empty() {
                        "Undone.".to_owned()
                    } else {
                        format!("Undone; kept as edited since: {}.", undone.kept.join(", "))
                    },
                    false,
                ));
                self.scan(cx);
            }
            Err(error) => self.notice = Some((error, true)),
        }
        cx.notify();
    }

    /// Verification runs: the Decisions tab's decisions (title, undoable, undone).
    pub fn decisions_for_test(&self) -> Vec<(String, bool, bool)> {
        let Some(li) = self.lesson_index() else { return Vec::new() };
        self.decisions
            .get(&self.library.lessons[li].lesson.path)
            .map(|d| d.iter().map(|d| (d.title.clone(), d.undoable, d.undone)).collect())
            .unwrap_or_default()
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
            let (icon, tone) = if i < self.at {
                ("circle-check", c.success)
            } else if i == self.at {
                ("circle-dot", c.accent)
            } else {
                ("circle", c.muted_foreground.opacity(0.6))
            };
            let now = i == self.at;
            let mut text = div()
                .flex()
                .flex_col()
                .gap(px(1.))
                .min_w_0()
                .child(
                    div()
                        .text_style(if now { ui::Type::BodyStrong } else { ui::Type::Body })
                        .text_color(if i > self.at { c.muted_foreground } else { c.foreground })
                        .child(s.label()),
                )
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
        // The floating material (opacity and blur beneath), as every floating surface has.
        ui::floating(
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
                    .child(div().px_2().pt_1().pb(px(2.)).text_style(ui::Type::Caption).text_color(c.muted_foreground).child(format!(
                        "Making the lesson · step {} of {}",
                        self.at + 1,
                        Stage::ALL.len()
                    )))
                    .child(list),
            ),
            ui::radius::LG,
        )
    }
}

/// A card group opens into its cards on the map with at most this many
/// cards, past this zoom (and closes again below the second, so a camera
/// that follows doesn't flicker it).
pub const MAP_OPEN_CARDS: usize = 40;
pub const MAP_OPEN_ZOOM: f32 = 1.2;
const MAP_CLOSE_ZOOM: f32 = 1.1;

/// A card group's node on the map: `{lesson}#cards/skill/{skill}` or `#cards/deck/{deck}`.
pub(super) fn group_path(data: &learn::library::LessonData, key: &learn::cards::GroupKey) -> String {
    match key {
        learn::cards::GroupKey::Skill(s) => {
            format!("{}#cards/skill/{}", data.lesson.path, data.atoms.get(*s).map_or("", |a| a.path.as_str()))
        }
        learn::cards::GroupKey::Deck(d) => format!("{}#cards/deck/{d}", data.lesson.path),
    }
}

/// A group's cards: each card's first review, in the lesson's order.
fn group_cards(data: &learn::library::LessonData, key: &learn::cards::GroupKey) -> Vec<usize> {
    let mut seen: std::collections::HashSet<(&str, &str)> = std::collections::HashSet::new();
    (0..data.atoms.len())
        .filter(|&i| {
            let Some(card) = data.atoms[i].card.as_ref().filter(|c| !c.joined) else { return false };
            let here = match key {
                learn::cards::GroupKey::Skill(s) => data.skills_of_memory(i).first() == Some(s),
                learn::cards::GroupKey::Deck(d) => *d == card.deck && data.skills_of_memory(i).is_empty(),
            };
            here && seen.insert((card.deck.as_str(), card.id.as_str()))
        })
        .collect()
}
