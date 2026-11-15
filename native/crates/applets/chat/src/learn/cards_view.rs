//! The course page's Cards tab (docs/learn-language-courses.md, section 4):
//! every card of the lesson in a virtualized list (`uniform_list`), so a
//! course of 20,000 reviews scrolls as one of twenty.
//!
//! - **Find:** a search over any field, filters by unit, deck, review and
//!   state (taught not started, new, learning, due, mastered, leech,
//!   suspended, needs a sense) with counts, and sorts by due, unit, recall
//!   or lapses. The map's moons link here filtered to their skill or deck.
//! - **A selected card** shows as its first look does (`Deck::first_look`),
//!   with each review's schedule: due, stability, reps, lapses, and its
//!   stage (open, or what it waits for).
//! - **Bulk:** cards ticked in the list are suspended, reset or moved to
//!   another deck at once, through `LessonData::suspend_card`, `reset_card`
//!   and `move_card`, written by the pane's merged writer as a review is.
//!
//! The listing is `Library::cards`, kept until the library, the query or
//! the minute changes: scrolling draws rows, it never lists again.

use super::pane::LearnPane;
use super::render::percent;
use chrono::{DateTime, Utc};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use learn::cards::{CardFilter, CardList, CardQuery, CardRow, CardSort, CardState, StateCounts};
use learn::library::UnitSummary;
use learn::schedule::short_interval;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use ui::ScrollableElement as _;
use ui::StyledExt as _;

/// A row's height in the list.
const ROW: f32 = 46.;
/// The detail beside the list from this width.
const BESIDE: f32 = 940.;
const DETAIL_WIDTH: f32 = 400.;
/// The sorts, as the segmented control names them.
pub const SORTS: [(&str, CardSort); 4] =
    [("Due", CardSort::Due), ("Unit", CardSort::Unit), ("Recall", CardSort::Recall), ("Lapses", CardSort::Lapses)];
/// The state filters, in the order the chips show them.
pub const FILTERS: [(&str, Option<CardFilter>); 9] = [
    ("All", None),
    ("Taught, not started", Some(CardFilter::State(CardState::TaughtNotStarted))),
    ("New", Some(CardFilter::State(CardState::New))),
    ("Learning", Some(CardFilter::State(CardState::Learning))),
    ("Due", Some(CardFilter::State(CardState::Due))),
    ("Mastered", Some(CardFilter::State(CardState::Mastered))),
    ("Leeches", Some(CardFilter::Leech)),
    ("Suspended", Some(CardFilter::State(CardState::Suspended))),
    ("Needs a sense", Some(CardFilter::NeedsSense)),
];

/// A card, by its deck's path and its id.
pub type CardKey = (String, String);

/// What changes cards.
#[derive(Clone, Debug, PartialEq)]
pub enum CardAction {
    Suspend(bool),
    Reset,
    /// To another deck of the lesson, by its path.
    Move(String),
}

/// When a listing was made: the library's scans, the lesson, the reviews
/// done today, the tab's own writes and the minute.
type Key = (u64, usize, u32, u64, i64);

struct Cached {
    key: Key,
    query: CardQuery,
    list: Rc<CardList>,
}

/// The Cards tab's state.
#[derive(Default)]
pub struct CardsTab {
    /// The lesson the filters are for (its note).
    pub lesson: Option<String>,
    pub search: Option<Entity<ui::TextInput>>,
    pub text: String,
    pub deck: Option<String>,
    pub unit: Option<usize>,
    pub review: Option<String>,
    /// A skill's cards (from the map's moon).
    pub skill: Option<usize>,
    pub filter: Option<CardFilter>,
    pub sort: CardSort,
    pub selected: Option<CardKey>,
    pub checked: BTreeSet<CardKey>,
    pub confirm_reset: bool,
    pub scroll: UniformListScrollHandle,
    /// The list's rows view (`CardRows`).
    rows: RefCell<Option<Entity<CardRows>>>,
    /// Bumped by the tab's writes, so the listing is made again.
    pub generation: u64,
    cached: RefCell<Option<Cached>>,
    /// The lesson's grade, kept as the listing is (the header draws it every frame).
    grade: RefCell<Option<(Key, Rc<learn::lesson_grade::LessonGrade>)>>,
    all: RefCell<Option<(Key, Rc<CardList>)>>,
    /// The last listing's time (ms), and the tab's last render.
    pub list_ms: Cell<f32>,
    pub render_ms: Cell<f32>,
    /// The whole course page's last render (ms), and how many times it rendered.
    pub page_ms: Cell<f32>,
    pub page_renders: Cell<u64>,
    /// The page's last render in parts (ms): its units, header, tabs and body.
    pub page_parts: Cell<[f32; 4]>,
    /// Where controls were drawn (window points), for the check's clicks.
    pub targets: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
}

impl CardsTab {
    /// The query the tab shows.
    pub fn query(&self) -> CardQuery {
        let text = self.text.trim();
        CardQuery {
            text: (!text.is_empty()).then(|| text.to_owned()),
            deck: self.deck.clone(),
            unit: self.unit,
            review: self.review.clone(),
            skill: self.skill,
            filter: self.filter,
            sort: self.sort,
        }
    }

    /// Filters put back for another lesson.
    pub fn for_lesson(&mut self, lesson: &str) {
        if self.lesson.as_deref() == Some(lesson) {
            return;
        }
        let search = self.search.take();
        let rows = self.rows.take();
        *self = CardsTab {
            lesson: Some(lesson.to_owned()),
            search,
            rows: RefCell::new(rows),
            scroll: self.scroll.clone(),
            targets: self.targets.clone(),
            ..Default::default()
        };
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.text.clear();
    }
}

/// An element that records where its parent was drawn under `name`.
pub(super) fn probe(targets: &Rc<RefCell<HashMap<String, Bounds<Pixels>>>>, name: String) -> impl IntoElement {
    let targets = targets.clone();
    canvas(
        move |bounds, _, _| {
            targets.borrow_mut().insert(name.clone(), bounds);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A state's tone, as the list and the detail show it.
fn tone(state: CardState) -> ui::Tone {
    match state {
        CardState::Due => ui::Tone::Warning,
        CardState::Mastered => ui::Tone::Success,
        CardState::TaughtNotStarted => ui::Tone::Accent,
        CardState::Learning | CardState::New | CardState::Suspended => ui::Tone::Neutral,
    }
}

fn filter_count(counts: &StateCounts, filter: Option<CardFilter>) -> usize {
    match filter {
        None => counts.total(),
        Some(CardFilter::State(s)) => counts.get(s),
        Some(CardFilter::Leech) => counts.leeches,
        Some(CardFilter::NeedsSense) => counts.needs_sense,
    }
}

fn when(due: Option<DateTime<Utc>>, now: DateTime<Utc>) -> String {
    match due {
        None => "—".to_owned(),
        Some(d) if d <= now => "due".to_owned(),
        Some(d) => format!("in {}", short_interval(d - now)),
    }
}

impl LearnPane {
    fn cards_key(&self, li: usize) -> Key {
        let done: u32 = self.library.lessons.iter().map(|l| l.done_today.0 + l.done_today.1).sum();
        (self.scans, li, done, self.cards.generation, Utc::now().timestamp() / 60)
    }

    /// The listing the tab shows, made again only when something changed.
    pub(super) fn card_list(&self, li: usize) -> Rc<CardList> {
        let key = self.cards_key(li);
        let query = self.cards.query();
        if let Some(c) = self.cards.cached.borrow().as_ref().filter(|c| c.key == key && c.query == query) {
            return c.list.clone();
        }
        let started = std::time::Instant::now();
        let list = Rc::new(self.library.cards(li, &self.scheduler, Utc::now(), &query));
        let ms = started.elapsed().as_secs_f32() * 1000.;
        self.cards.list_ms.set(ms);
        log::debug!("learn: the Cards tab listed {} cards in {ms:.1} ms", list.rows.len());
        *self.cards.cached.borrow_mut() = Some(Cached { key, query, list: list.clone() });
        list
    }

    /// The lesson's grade, worked out again only when something changed: a
    /// lesson of 20,000 cards waiting for their skill took about 20 ms.
    pub(super) fn lesson_grade(&self, li: usize) -> Rc<learn::lesson_grade::LessonGrade> {
        let key = self.cards_key(li);
        if let Some((k, g)) = self.cards.grade.borrow().as_ref()
            && *k == key
        {
            return g.clone();
        }
        let grade = Rc::new(self.library.lessons[li].grade(&self.scheduler, Utc::now()));
        *self.cards.grade.borrow_mut() = Some((key, grade.clone()));
        grade
    }

    /// Every card of the lesson (the tab's count and the dashboard's).
    pub(super) fn all_cards(&self, li: usize) -> Rc<CardList> {
        let key = self.cards_key(li);
        if let Some((k, list)) = self.cards.all.borrow().as_ref()
            && *k == key
        {
            return list.clone();
        }
        let list = if self.cards.query() == CardQuery::default() {
            self.card_list(li)
        } else {
            Rc::new(self.library.cards(li, &self.scheduler, Utc::now(), &CardQuery::default()))
        };
        *self.cards.all.borrow_mut() = Some((key, list.clone()));
        list
    }

    /// The search field, made once the tab shows (it needs the window).
    pub(super) fn ensure_cards_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cards.search.is_some() {
            return;
        }
        let pane = cx.entity().downgrade();
        let text = self.cards.text.clone();
        let input = cx.new(|cx| {
            ui::TextInput::new("Search every field", &text, window, cx, move |text: String, _, cx: &mut App| {
                let _ = pane.update(cx, |this, cx| {
                    if this.cards.text != text {
                        this.cards.text = text;
                        this.cards.scroll.scroll_to_item(0, ScrollStrategy::Top);
                        cx.notify();
                    }
                });
            })
        });
        self.cards.search = Some(input);
    }

    /// The Cards tab: the controls, the list and the selected card.
    pub(super) fn render_cards_tab(
        &self,
        li: usize,
        units: &[UnitSummary],
        inner: f32,
        c: ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let started = std::time::Instant::now();
        let data = &self.library.lessons[li];
        let all = self.all_cards(li);
        if all.rows.is_empty() {
            return super::course_page::empty(
                c,
                "No cards yet. A deck note (`type: memory-deck`) holds a unit's cards; the tutor writes them with write_deck, and an imported list makes them in bulk.",
            );
        }
        let list = self.card_list(li);
        let tab = &self.cards;
        let targets = tab.targets.clone();
        // Search, then the selects and the sort.
        let search = tab
            .search
            .as_ref()
            .map(|input| div().relative().w(px(280.)).child(ui::TextField::input(input)).child(probe(&targets, "search".into())));
        let unit_names: Vec<String> = std::iter::once("All units".to_owned())
            .chain(units.iter().enumerate().map(|(u, s)| format!("Unit {} · {}", u + 1, s.name(data, u))))
            .collect();
        let unit = ui::Select::new("learn-cards-unit")
            .options(unit_names)
            .selected(Some(tab.unit.filter(|&u| u < units.len()).map_or(0, |u| u + 1)))
            .on_change(cx.listener(|this, index: &usize, _, cx| {
                this.cards.unit = index.checked_sub(1);
                cx.notify();
            }));
        let decks: Vec<(String, String)> = data.decks.iter().map(|d| (d.path.clone(), d.title.clone())).collect();
        let deck_at = tab.deck.as_ref().and_then(|d| decks.iter().position(|(p, _)| p == d)).map_or(0, |i| i + 1);
        let deck_paths: Vec<String> = decks.iter().map(|(p, _)| p.clone()).collect();
        let deck = ui::Select::new("learn-cards-deck")
            .options(std::iter::once("All decks".to_owned()).chain(decks.iter().map(|(_, t)| t.clone())))
            .selected(Some(deck_at))
            .on_change(cx.listener(move |this, index: &usize, _, cx| {
                this.cards.deck = index.checked_sub(1).and_then(|i| deck_paths.get(i).cloned());
                cx.notify();
            }));
        let mut review_names: Vec<String> = Vec::new();
        for d in &data.decks {
            for r in &d.reviews {
                if !review_names.contains(&r.name) {
                    review_names.push(r.name.clone());
                }
            }
        }
        let review_at = tab.review.as_ref().and_then(|r| review_names.iter().position(|n| n == r)).map_or(0, |i| i + 1);
        let names = review_names.clone();
        let review = ui::Select::new("learn-cards-review")
            .options(std::iter::once("All reviews".to_owned()).chain(review_names.iter().cloned()))
            .selected(Some(review_at))
            .on_change(cx.listener(move |this, index: &usize, _, cx| {
                this.cards.review = index.checked_sub(1).and_then(|i| names.get(i).cloned());
                cx.notify();
            }));
        let sort_at = SORTS.iter().position(|(_, s)| *s == tab.sort).unwrap_or(0);
        let sorts = div()
            .relative()
            .child(ui::Segmented::new("learn-cards-sort").segments(SORTS.iter().map(|(n, _)| *n)).selected(sort_at).on_change(cx.listener(
                |this, index: &usize, _, cx| {
                    this.cards.sort = SORTS.get(*index).map_or(CardSort::Due, |s| s.1);
                    cx.notify();
                },
            )))
            .child(probe(&targets, "sort".into()));
        let controls = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .children(search)
            .child(div().w(px(200.)).child(unit))
            .child(div().w(px(200.)).child(deck))
            .when(review_names.len() > 1, |d| d.child(div().w(px(160.)).child(review)))
            .child(div().flex_1())
            .child(sorts);
        // The state filters, with the reviews each holds (before the state filter).
        let mut chips = div().flex().flex_wrap().items_center().gap_1p5();
        if let Some(s) = tab.skill.filter(|&s| s < data.atoms.len()) {
            chips = chips.child(
                ui::Chip::new("learn-cards-skill", format!("Cards of {}", data.atoms[s].title)).icon("target").selected(true).on_remove(
                    cx.listener(|this, _, _, cx| {
                        this.cards.skill = None;
                        cx.notify();
                    }),
                ),
            );
        }
        for (k, (name, filter)) in FILTERS.iter().enumerate() {
            let n = filter_count(&list.counts, *filter);
            if n == 0 && filter.is_some() && tab.filter != *filter {
                continue;
            }
            let filter = *filter;
            chips = chips.child(
                div()
                    .relative()
                    .child(ui::Chip::new(("learn-cards-filter", k), format!("{name} {n}")).selected(tab.filter == filter).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.cards.filter = filter;
                            this.cards.scroll.scroll_to_item(0, ScrollStrategy::Top);
                            cx.notify();
                        }),
                    ))
                    .child(probe(&targets, format!("filter:{name}"))),
            );
        }
        let shown_reviews: usize = list.rows.iter().map(|r| r.reviews.len()).sum();
        let summary = format!(
            "{} · {} shown, of {}",
            super::render::count(list.rows.len(), "card", "cards"),
            super::render::count(shown_reviews, "review", "reviews"),
            super::render::count(all.rows.len(), "card", "cards")
        );
        let bulk = self.render_bulk_bar(li, &list, c, cx);
        let beside = inner >= BESIDE;
        let height = (f32::from(self.bounds.get().size.height) - 330.).max(360.);
        let table = self.render_card_table(list.clone(), height, c, cx);
        let detail = self.render_card_detail(li, &list, if beside { DETAIL_WIDTH } else { inner.min(720.) }, c, cx);
        let body = if beside {
            div()
                .flex()
                .items_start()
                .gap_6()
                .child(div().flex_1().min_w_0().child(table))
                .child(div().w(px(DETAIL_WIDTH)).flex_none().children(detail))
                .into_any_element()
        } else {
            div().flex().flex_col().gap_6().child(table).children(detail).into_any_element()
        };
        let out = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(controls)
            .child(chips)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).tabular_nums().child(summary))
                    .child(div().flex_1())
                    .children(bulk),
            )
            .children(self.render_notice(c))
            .child(body)
            .into_any_element();
        self.cards.render_ms.set(started.elapsed().as_secs_f32() * 1000.);
        out
    }

    /// The ticked cards' actions: suspend, unsuspend, reset (asked once
    /// more), move to a deck, clear.
    fn render_bulk_bar(&self, li: usize, list: &CardList, c: ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tab = &self.cards;
        if tab.checked.is_empty() {
            return None;
        }
        let n = tab.checked.len();
        let targets = tab.targets.clone();
        let picked: Vec<CardKey> = tab.checked.iter().cloned().collect();
        let button =
            |id: &'static str, label: String, icon: &'static str, action: CardAction, keys: Vec<CardKey>, cx: &mut Context<Self>| {
                div()
                    .relative()
                    .child(
                        ui::Button::new(id)
                            .label(label)
                            .leading(ui::Icon::new(icon))
                            .outline()
                            .small()
                            .on_click(cx.listener(move |this, _, _, cx| this.card_action(li, keys.clone(), action.clone(), cx))),
                    )
                    .child(probe(&targets, id.to_owned()))
            };
        let mut bar =
            div().flex().items_center().gap_2().child(div().text_style(ui::Type::BodyStrong).tabular_nums().child(format!("{n} selected")));
        let any_suspended = list
            .rows
            .iter()
            .filter(|r| tab.checked.contains(&(r.deck.clone(), r.id.clone())))
            .any(|r| r.reviews.iter().any(|v| v.state == CardState::Suspended));
        bar = bar.child(button("learn-cards-bulk-suspend", "Suspend".into(), "pause", CardAction::Suspend(true), picked.clone(), cx));
        if any_suspended {
            bar =
                bar.child(button("learn-cards-bulk-unsuspend", "Unsuspend".into(), "play", CardAction::Suspend(false), picked.clone(), cx));
        }
        if tab.confirm_reset {
            let keys = picked.clone();
            bar = bar
                .child(div().text_style(ui::Type::Small).text_color(c.warning).child("Their schedules start again"))
                .child(
                    ui::Button::new("learn-cards-bulk-reset-confirm")
                        .label(format!("Reset {n}"))
                        .danger()
                        .small()
                        .on_click(cx.listener(move |this, _, _, cx| this.card_action(li, keys.clone(), CardAction::Reset, cx))),
                )
                .child(ui::Button::new("learn-cards-bulk-reset-cancel").label("Cancel").ghost().small().on_click(cx.listener(
                    |this, _, _, cx| {
                        this.cards.confirm_reset = false;
                        cx.notify();
                    },
                )));
        } else {
            bar = bar.child(
                ui::Button::new("learn-cards-bulk-reset").label("Reset").leading(ui::Icon::new("rotate-ccw")).outline().small().on_click(
                    cx.listener(|this, _, _, cx| {
                        this.cards.confirm_reset = true;
                        cx.notify();
                    }),
                ),
            );
        }
        let data = &self.library.lessons[li];
        let decks: Vec<(String, String)> = data.decks.iter().map(|d| (d.path.clone(), d.title.clone())).collect();
        if decks.len() > 1 {
            let paths: Vec<String> = decks.iter().map(|(p, _)| p.clone()).collect();
            let keys = picked.clone();
            bar = bar.child(
                div()
                    .relative()
                    .w(px(190.))
                    .child(
                        ui::Select::new("learn-cards-bulk-move")
                            .placeholder("Move to deck…")
                            .options(decks.iter().map(|(_, t)| t.clone()))
                            .selected(None)
                            .on_change(cx.listener(move |this, index: &usize, _, cx| {
                                if let Some(to) = paths.get(*index) {
                                    this.card_action(li, keys.clone(), CardAction::Move(to.clone()), cx);
                                }
                            })),
                    )
                    .child(probe(&targets, "learn-cards-bulk-move".into())),
            );
        }
        bar =
            bar.child(ui::Button::new("learn-cards-bulk-clear").label("Clear").ghost().small().on_click(cx.listener(|this, _, _, cx| {
                this.cards.checked.clear();
                this.cards.confirm_reset = false;
                cx.notify();
            })));
        Some(bar.into_any_element())
    }

    /// The list: a heading row, then every card, only those in view drawn.
    fn render_card_table(&self, list: Rc<CardList>, height: f32, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let tab = &self.cards;
        let all_checked = !list.rows.is_empty() && list.rows.iter().all(|r| tab.checked.contains(&(r.deck.clone(), r.id.clone())));
        let some_checked = !all_checked && list.rows.iter().any(|r| tab.checked.contains(&(r.deck.clone(), r.id.clone())));
        let keys: Vec<CardKey> = list.rows.iter().map(|r| (r.deck.clone(), r.id.clone())).collect();
        let header = div()
            .flex()
            .items_center()
            .gap_3()
            .px_2()
            .pb_2()
            .text_style(ui::Type::Small)
            .text_color(c.muted_foreground)
            .child(
                ui::Checkbox::new("learn-cards-all")
                    .checked(all_checked)
                    .indeterminate(some_checked)
                    .accessibility_label("Select every card shown")
                    .on_change(cx.listener(move |this, on: &bool, _, cx| {
                        if *on {
                            this.cards.checked.extend(keys.iter().cloned());
                        } else {
                            this.cards.checked.clear();
                        }
                        this.cards.confirm_reset = false;
                        cx.notify();
                    })),
            )
            .child(div().flex_1().min_w_0().child("Card"))
            .child(div().w(px(190.)).flex_none().child("Reviews"))
            .child(div().w(px(70.)).flex_none().child("Due"))
            .child(div().w(px(52.)).flex_none().child("Recall"))
            .child(div().w(px(48.)).flex_none().child("Lapses"));
        if list.rows.is_empty() {
            return div()
                .flex()
                .flex_col()
                .child(header)
                .child(super::course_page::empty(c, "No cards match. Clear the search or choose All."))
                .into_any_element();
        }
        let count = list.rows.len();
        // The rows are a view of their own: a scroll redraws them, not the whole course page.
        let version = {
            use std::hash::{Hash as _, Hasher as _};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (Rc::as_ptr(&list) as usize).hash(&mut h);
            tab.selected.hash(&mut h);
            tab.checked.hash(&mut h);
            h.finish()
        };
        let pane = cx.entity().downgrade();
        let view = tab
            .rows
            .borrow_mut()
            .get_or_insert_with(|| cx.new(|_| CardRows { pane: pane.clone(), list: list.clone(), version: 0, scroll: tab.scroll.clone() }))
            .clone();
        view.update(cx, |v, cx| {
            if v.version != version {
                v.list = list.clone();
                v.version = version;
                cx.notify();
            }
        });
        let rows = view.into_any_element();
        div()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .id("learn-cards-frame")
                    .relative()
                    .h(px(height.min(count as f32 * ROW + 2.)))
                    .border_t_1()
                    .border_color(c.border)
                    .child(rows)
                    .child(probe(&tab.targets, "list".into())),
            )
            .into_any_element()
    }

    /// The selected card: as its first look shows it, then each review's
    /// schedule, then its actions.
    fn render_card_detail(&self, li: usize, list: &CardList, width: f32, c: ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let now = Utc::now();
        let (deck_path, id) = self.cards.selected.clone()?;
        let found = list.rows.iter().find(|r| r.deck == deck_path && r.id == id).cloned().or_else(|| {
            let q = CardQuery { deck: Some(deck_path.clone()), ..Default::default() };
            self.library.cards(li, &self.scheduler, now, &q).rows.into_iter().find(|r| r.id == id)
        })?;
        let lj = found.lesson;
        let data = &self.library.lessons[lj];
        let deck = data.decks.iter().find(|d| d.path == deck_path)?;
        let card = deck.card(&id)?;
        let inner = width - 40.;
        let (heading, look) = self.card_look(deck, card, None, format!("{deck_path}#cards-tab#{id}"), inner, c, cx);
        let mut badges = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .child(div().text_style(ui::Type::Caption).text_color(c.muted_foreground).child(deck.title.clone()));
        if found.shared {
            badges = badges.child(ui::Badge::new("Shared").tone(ui::Tone::Accent).outline());
        }
        if found.needs_sense {
            badges = badges.child(ui::Badge::new("Needs a sense").tone(ui::Tone::Warning));
        }
        let suspended = found.reviews.iter().all(|r| r.state == CardState::Suspended);
        if suspended {
            badges = badges.child(ui::Badge::new("Suspended"));
        }
        // Each review: its state, when it's due, its memory and its stage.
        let mut schedule = div().flex().flex_col().gap_2();
        for r in &found.reviews {
            let atom = &data.atoms[r.atom];
            let cref = atom.card.as_ref();
            let stability = atom.memory.state.map(|s| format!("{:.1} d", s.stability)).unwrap_or_else(|| "—".to_owned());
            let difficulty = atom.memory.state.map(|s| format!("{:.1}", s.difficulty)).unwrap_or_else(|| "—".to_owned());
            let stage = match cref {
                Some(_) if !data.is_taught(r.atom) => "waits for where it's taught".to_owned(),
                Some(cr) if !data.stage_open(r.atom) => match &cr.after {
                    learn::settings::After::Review(name) => format!("locked: after {name} reaches {} d", cr.stability),
                    learn::settings::After::Place(p) => format!("locked: after {}", p.trim_start_matches("[[").trim_end_matches("]]")),
                    learn::settings::After::Start => "locked".to_owned(),
                },
                Some(cr) => match &cr.after {
                    learn::settings::After::Start => "starts with the card".to_owned(),
                    learn::settings::After::Review(name) => format!("open (after {name})"),
                    learn::settings::After::Place(_) => "open (its place reached)".to_owned(),
                },
                None => String::new(),
            };
            let due = if r.state == CardState::Suspended { "suspended".to_owned() } else { when(r.due, now) };
            let facts = format!("due {due} · stability {stability} · difficulty {difficulty} · {} reps · {} lapses", r.reps, r.lapses);
            schedule = schedule.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .px_3()
                    .py_2()
                    .rounded(ui::radius::LG)
                    .border_1()
                    .border_color(c.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().text_style(ui::Type::BodyStrong).child(r.review.clone()))
                            .child(ui::Badge::new(r.state.label()).tone(tone(r.state)))
                            .when(r.lapses > learn::cards::LEECH_LAPSES, |d| d.child(ui::Badge::new("Leech").tone(ui::Tone::Danger)))
                            .child(div().flex_1())
                            .child(div().text_style(ui::Type::Small).tabular_nums().text_color(c.muted_foreground).child(if r.reps > 0 {
                                format!("{} recall", percent(r.recall))
                            } else {
                                String::new()
                            })),
                    )
                    .child(div().text_style(ui::Type::Small).tabular_nums().text_color(c.muted_foreground).child(facts))
                    .when(!stage.is_empty(), |d| {
                        d.child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(format!("Stage: {stage}")))
                    }),
            );
        }
        let key = vec![(deck_path.clone(), id.clone())];
        let targets = self.cards.targets.clone();
        let mut actions = div().flex().flex_wrap().items_center().gap_2();
        if !found.shared {
            let k = key.clone();
            actions = actions.child(
                div()
                    .relative()
                    .child(
                        ui::Button::new("learn-cards-suspend")
                            .label(if suspended { "Unsuspend" } else { "Suspend" })
                            .leading(ui::Icon::new(if suspended { "play" } else { "pause" }))
                            .outline()
                            .small()
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.card_action(li, k.clone(), CardAction::Suspend(!suspended), cx)),
                            ),
                    )
                    .child(probe(&targets, "learn-cards-suspend".into())),
            );
            let k = key.clone();
            actions = actions.child(
                ui::Button::new("learn-cards-reset")
                    .label("Reset")
                    .leading(ui::Icon::new("rotate-ccw"))
                    .ghost()
                    .small()
                    .tooltip("Its schedules start again; the review log keeps its history")
                    .on_click(cx.listener(move |this, _, _, cx| this.card_action(li, k.clone(), CardAction::Reset, cx))),
            );
            let others: Vec<(String, String)> =
                data.decks.iter().filter(|d| d.path != deck_path).map(|d| (d.path.clone(), d.title.clone())).collect();
            if !others.is_empty() {
                let paths: Vec<String> = others.iter().map(|(p, _)| p.clone()).collect();
                let k = key.clone();
                actions = actions.child(
                    div().w(px(170.)).child(
                        ui::Select::new("learn-cards-move")
                            .placeholder("Move to deck…")
                            .options(others.iter().map(|(_, t)| t.clone()))
                            .selected(None)
                            .on_change(cx.listener(move |this, index: &usize, _, cx| {
                                if let Some(to) = paths.get(*index) {
                                    this.card_action(li, k.clone(), CardAction::Move(to.clone()), cx);
                                }
                            })),
                    ),
                );
            }
        }
        if let Some(first) = found.reviews.iter().find(|r| r.state != CardState::Suspended).map(|r| data.atoms[r.atom].path.clone()) {
            actions = actions.child(
                ui::Button::new("learn-cards-recall")
                    .label("Recall now")
                    .leading(ui::Icon::new("play"))
                    .ghost()
                    .small()
                    .on_click(cx.listener(move |this, _, window, cx| this.practise(&first, window, cx))),
            );
        }
        let open = deck_path.clone();
        actions = actions.child(
            ui::Button::new("learn-cards-open-deck")
                .icon("file-text")
                .ghost()
                .small()
                .tooltip("Open its deck note")
                .on_click(cx.listener(move |this, _, _, cx| this.open_note(&open, cx))),
        );
        Some(
            div()
                .id("learn-cards-detail")
                .relative()
                .flex()
                .flex_col()
                .gap_4()
                .p_5()
                .rounded(ui::radius::XL)
                .border_1()
                .border_color(c.border)
                .bg(super::render::card_fill(c))
                .child(badges)
                .child(heading)
                .child(actions)
                .child(look)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_style(ui::Type::Caption)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(c.muted_foreground)
                                .child("REVIEWS"),
                        )
                        .child(schedule),
                )
                .child(probe(&self.cards.targets, "detail".into()))
                .into_any_element(),
        )
    }

    /// Suspends, resets or moves `cards`, writing their notes through the
    /// pane's merged writer, and the library at once where it can.
    pub fn card_action(&mut self, li: usize, cards: Vec<CardKey>, action: CardAction, cx: &mut Context<Self>) {
        let mut files: Vec<(String, String)> = Vec::new();
        let mut errors: Vec<String> = Vec::new();
        let mut moved: Vec<(CardKey, CardKey)> = Vec::new();
        {
            let data = &self.library.lessons[li];
            for (deck, id) in &cards {
                // Notes written for an earlier card are read back from what's to be written.
                let pending = files.clone();
                let read = |path: &str| {
                    pending.iter().rev().find(|(p, _)| p == path).map(|(_, t)| t.clone()).or_else(|| self.read_note(path).ok())
                };
                let result = match &action {
                    CardAction::Suspend(on) => data.suspend_card(deck, id, *on, &read),
                    CardAction::Reset => data.reset_card(deck, id, &read),
                    CardAction::Move(to) => data.move_card(deck, id, to, &read),
                };
                match result {
                    Ok(written) => {
                        if let CardAction::Move(to) = &action
                            && !written.is_empty()
                        {
                            moved.push(((deck.clone(), id.clone()), (to.clone(), id.clone())));
                        }
                        for (path, text) in written {
                            match files.iter_mut().find(|(p, _)| *p == path) {
                                Some(f) => f.1 = text,
                                None => files.push((path, text)),
                            }
                        }
                    }
                    Err(e) => errors.push(e),
                }
            }
        }
        // The library at once: suspended and reset cards (a move waits for the scan).
        let data = &mut self.library.lessons[li];
        for atom in data.atoms.iter_mut() {
            let Some(card) = atom.card.as_mut() else { continue };
            if !cards.iter().any(|(d, i)| *d == card.deck && *i == card.id) {
                continue;
            }
            match action {
                CardAction::Suspend(on) => card.suspended = on,
                CardAction::Reset => {
                    card.seen = None;
                    atom.memory = Default::default();
                    atom.last_score = None;
                }
                CardAction::Move(_) => {}
            }
        }
        for (from, to) in moved {
            if self.cards.checked.remove(&from) {
                self.cards.checked.insert(to.clone());
            }
            if self.cards.selected.as_ref() == Some(&from) {
                self.cards.selected = Some(to);
            }
        }
        self.cards.confirm_reset = false;
        self.cards.generation += 1;
        let paths: Vec<String> = files.iter().map(|(p, _)| p.clone()).collect();
        log::info!("learn: {action:?} on {} cards: {}", cards.len(), paths.join(", "));
        self.save(files, cx);
        self.notice = (!errors.is_empty()).then(|| (errors.join(" "), true));
        cx.notify();
    }

    /// The course page on its Cards tab, filtered (the map's moons, the
    /// dashboard's counts).
    pub fn show_cards(
        &mut self,
        lesson: &str,
        deck: Option<String>,
        skill: Option<usize>,
        filter: Option<CardFilter>,
        cx: &mut Context<Self>,
    ) {
        self.show_course(lesson, cx);
        self.cards.for_lesson(lesson);
        self.cards.deck = deck;
        self.cards.skill = skill;
        self.cards.unit = None;
        self.cards.review = None;
        self.cards.filter = filter;
        self.cards.selected = None;
        // A search typed before doesn't hide what was asked for.
        self.cards.text.clear();
        self.cards.search = None;
        self.course_tab = super::course_page::CARDS;
        self.cards.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    /// Verification runs: the listing shown (each card's heading and its
    /// reviews' states), its counts, and the tab's last listing, the tab's
    /// render and the whole page's render times.
    pub fn cards_for_test(&self) -> Option<(Vec<(String, Vec<CardState>)>, StateCounts, f32, f32, f32)> {
        let li = self.lesson_index()?;
        let list = self.card_list(li);
        Some((
            list.rows.iter().map(|r| (r.heading.clone(), r.reviews.iter().map(|v| v.state).collect())).collect(),
            list.counts,
            self.cards.list_ms.get(),
            self.cards.render_ms.get(),
            self.cards.page_ms.get(),
        ))
    }

    /// Verification runs: how many times the course page has rendered.
    pub fn course_renders_for_test(&self) -> u64 {
        self.cards.page_renders.get()
    }

    /// Verification runs: the course page's last render in parts (ms).
    pub fn course_parts_for_test(&self) -> [f32; 4] {
        self.cards.page_parts.get()
    }

    /// Verification runs: where a control was drawn.
    pub fn cards_target_for_test(&self, name: &str) -> Option<Bounds<Pixels>> {
        self.cards.targets.borrow().get(name).copied()
    }

    /// Verification runs: the tab's state (query, selected, ticked).
    pub fn cards_state_for_test(&self) -> (CardQuery, Option<CardKey>, usize) {
        (self.cards.query(), self.cards.selected.clone(), self.cards.checked.len())
    }

    /// Verification runs: the list's scroll offset (points from its top).
    pub fn cards_scroll_for_test(&self) -> f32 {
        -f32::from(self.cards.scroll.0.borrow().base_handle.offset().y)
    }

    /// The course page's own scroll: how far down it is, and how far it goes.
    pub fn course_scroll_for_test(&self) -> (f32, f32) {
        (-f32::from(self.course_scroll.offset().y), f32::from(self.course_scroll.max_offset().y))
    }
}

/// One row of the list.
fn card_row(pane: &Entity<LearnPane>, row: &CardRow, i: usize, c: ui::Colors, cx: &App) -> AnyElement {
    let now = Utc::now();
    let tab = &pane.read(cx).cards;
    let key = (row.deck.clone(), row.id.clone());
    let selected = tab.selected.as_ref() == Some(&key);
    let checked = tab.checked.contains(&key);
    let deck = row.deck.rsplit('/').next().unwrap_or(&row.deck).trim_end_matches(".md").to_owned();
    let mut line = vec![deck];
    if row.shared {
        line.push("shared".into());
    }
    if row.needs_sense {
        line.push("needs a sense".into());
    }
    let state = row.reviews.iter().map(|r| r.state).min_by_key(|s| match s {
        CardState::Due => 0,
        CardState::Learning => 1,
        CardState::TaughtNotStarted => 2,
        CardState::New => 3,
        CardState::Mastered => 4,
        CardState::Suspended => 5,
    });
    let started = row.reviews.iter().any(|r| r.reps > 0);
    let (toggle, pick) = (key.clone(), key);
    div()
        .id(("learn-cards-row", i))
        .w_full()
        .h(px(ROW))
        .flex()
        .items_center()
        .gap_3()
        .px_2()
        .border_b_1()
        .border_color(c.border)
        .cursor_pointer()
        .when(selected, |d| d.bg(c.selected))
        .when(!selected, |d| d.hover(move |s| s.bg(c.hover)))
        .child(ui::Checkbox::new(("learn-cards-check", i)).checked(checked).accessibility_label("Select this card").on_change({
            let pane = pane.downgrade();
            move |on: &bool, _, cx| {
                let _ = pane.update(cx, |this, cx| {
                    if *on {
                        this.cards.checked.insert(toggle.clone());
                    } else {
                        this.cards.checked.remove(&toggle);
                    }
                    this.cards.confirm_reset = false;
                    cx.notify();
                });
            }
        }))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().truncate().text_style(ui::Type::Body).child(row.heading.clone()))
                .child(div().truncate().text_style(ui::Type::Small).text_color(c.muted_foreground).child(line.join(" · "))),
        )
        .child(
            div()
                .w(px(190.))
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .children(state.map(|s| ui::Badge::new(s.label()).tone(tone(s))))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_style(ui::Type::Caption)
                        .text_color(c.muted_foreground)
                        .child(if row.reviews.len() > 1 { format!("{} reviews", row.reviews.len()) } else { String::new() }),
                ),
        )
        .child(
            div()
                .w(px(70.))
                .flex_none()
                .truncate()
                .text_style(ui::Type::Small)
                .tabular_nums()
                .text_color(if row.due().is_some_and(|d| d <= now) { c.warning } else { c.muted_foreground })
                .child(when(row.due(), now)),
        )
        .child(div().w(px(52.)).flex_none().text_style(ui::Type::Small).tabular_nums().text_color(c.muted_foreground).child(if started {
            percent(row.recall())
        } else {
            "—".to_owned()
        }))
        .child(
            div()
                .w(px(48.))
                .flex_none()
                .text_style(ui::Type::Small)
                .tabular_nums()
                .text_color(if row.lapses() > learn::cards::LEECH_LAPSES { c.danger } else { c.muted_foreground })
                .child(row.lapses().to_string()),
        )
        .on_click({
            let pane = pane.downgrade();
            move |_, _, cx| {
                let _ = pane.update(cx, |this, cx| {
                    this.cards.selected = Some(pick.clone());
                    cx.notify();
                });
            }
        })
        .into_any_element()
}

/// The list's rows, a view of its own so a scroll redraws only them
/// (gpui notifies the view an element was drawn in).
pub struct CardRows {
    pane: WeakEntity<LearnPane>,
    list: Rc<CardList>,
    version: u64,
    scroll: UniformListScrollHandle,
}

impl Render for CardRows {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (pane, list) = (self.pane.clone(), self.list.clone());
        let rows = uniform_list("learn-cards-rows", list.rows.len(), move |range, _, cx| {
            let Some(pane) = pane.upgrade() else { return Vec::new() };
            let c = *ui::colors(cx);
            range.map(|i| card_row(&pane, &list.rows[i], i, c, cx)).collect::<Vec<_>>()
        })
        .track_scroll(&self.scroll)
        .size_full();
        // The scrollbar here too: its fade while scrolling redraws this view only.
        div().id("learn-cards-rows-frame").relative().size_full().child(rows).vertical_scrollbar(&self.scroll)
    }
}
