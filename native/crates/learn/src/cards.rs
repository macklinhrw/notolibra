//! Deck cards at scale (docs/learn-language-courses.md, sections 2 and 4):
//! when a card's review may start, its state, counts by state and review,
//! the listing the Cards tab reads, the per-skill or per-deck groups the
//! map draws as one moon, and suspend, reset and move.
//!
//! **States** of one review ([`CardState`]):
//!
//! - **New:** not started and not ready yet: its place not reached, its
//!   skill not begun, or its stage not open;
//! - **Taught, not started:** ready to start, waiting for a day's new limit;
//! - **Learning:** started (a first look, or reviewed), not mastered, not due;
//! - **Due:** reviewed and due now;
//! - **Mastered:** as `LessonData::is_mastered` says;
//! - **Suspended:** set aside by the learner (`suspended=yes`).
//!
//! Two flags go across them: a **leech** (more than [`LEECH_LAPSES`]
//! lapses, Anki's default threshold), and *Needs a sense*
//! (`needs_sense: true`).
//!
//! **One card a day:** two reviews of one card are never shown the same
//! day, except a miss coming back (a review already reviewed today).

use crate::deck::{self, CardRef, Taught};
use crate::library::LessonData;
use crate::schedule::Scheduler;
use crate::settings::After;
use chrono::{DateTime, Local, NaiveDate, Utc};
use std::collections::HashMap;

/// A review with more lapses than this is a leech (suggested for the
/// tutor to rework).
pub const LEECH_LAPSES: u32 = 8;

/// One review's state (module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CardState {
    New,
    TaughtNotStarted,
    Learning,
    Due,
    Mastered,
    Suspended,
}

impl CardState {
    pub const ALL: [CardState; 6] =
        [CardState::New, CardState::TaughtNotStarted, CardState::Learning, CardState::Due, CardState::Mastered, CardState::Suspended];

    pub fn label(self) -> &'static str {
        match self {
            CardState::New => "new",
            CardState::TaughtNotStarted => "taught, not started",
            CardState::Learning => "learning",
            CardState::Due => "due",
            CardState::Mastered => "mastered",
            CardState::Suspended => "suspended",
        }
    }
}

/// Counts of reviews by state, and the two flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StateCounts {
    pub new: usize,
    pub taught_not_started: usize,
    pub learning: usize,
    pub due: usize,
    pub mastered: usize,
    pub suspended: usize,
    pub leeches: usize,
    pub needs_sense: usize,
}

impl StateCounts {
    pub fn add(&mut self, state: CardState, leech: bool, needs_sense: bool) {
        match state {
            CardState::New => self.new += 1,
            CardState::TaughtNotStarted => self.taught_not_started += 1,
            CardState::Learning => self.learning += 1,
            CardState::Due => self.due += 1,
            CardState::Mastered => self.mastered += 1,
            CardState::Suspended => self.suspended += 1,
        }
        self.leeches += usize::from(leech);
        self.needs_sense += usize::from(needs_sense);
    }

    pub fn get(&self, state: CardState) -> usize {
        match state {
            CardState::New => self.new,
            CardState::TaughtNotStarted => self.taught_not_started,
            CardState::Learning => self.learning,
            CardState::Due => self.due,
            CardState::Mastered => self.mastered,
            CardState::Suspended => self.suspended,
        }
    }

    pub fn total(&self) -> usize {
        CardState::ALL.iter().map(|s| self.get(*s)).sum()
    }
}

/// A Cards tab filter by state or flag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardFilter {
    State(CardState),
    Leech,
    NeedsSense,
}

/// How the listing is sorted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CardSort {
    /// Soonest due first (not started last).
    #[default]
    Due,
    /// By unit (the outline's), then deck order.
    Unit,
    /// Weakest recall first.
    Recall,
    /// Most lapses first.
    Lapses,
}

/// What the Cards tab asks for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardQuery {
    /// Words found in any field or the heading, any case.
    pub text: Option<String>,
    /// A deck, by its note's path.
    pub deck: Option<String>,
    /// An outline unit (`LessonData::units`), from 0.
    pub unit: Option<usize>,
    /// A review, by name.
    pub review: Option<String>,
    /// The cards of a skill (the map's [`GroupKey::Skill`]): the first
    /// skill of the lesson they require is this one.
    pub skill: Option<usize>,
    pub filter: Option<CardFilter>,
    pub sort: CardSort,
}

/// One review of a listed card.
#[derive(Clone, Debug, PartialEq)]
pub struct ReviewRow {
    /// Its atom in its lesson.
    pub atom: usize,
    pub review: String,
    pub state: CardState,
    pub due: Option<DateTime<Utc>>,
    pub recall: f32,
    pub lapses: u32,
    pub reps: u32,
}

/// One card in the listing.
#[derive(Clone, Debug, PartialEq)]
pub struct CardRow {
    /// The lesson (its index in the library) whose deck has the card's content.
    pub lesson: usize,
    pub deck: String,
    pub id: String,
    pub heading: String,
    /// It is another lesson's card, referenced by this one.
    pub shared: bool,
    pub needs_sense: bool,
    pub reviews: Vec<ReviewRow>,
}

impl CardRow {
    /// Its soonest due review, its weakest recall, its most lapses.
    pub fn due(&self) -> Option<DateTime<Utc>> {
        self.reviews.iter().filter_map(|r| r.due).min()
    }

    pub fn recall(&self) -> f32 {
        self.reviews.iter().filter(|r| r.reps > 0).map(|r| r.recall).fold(f32::INFINITY, f32::min).min(1.)
    }

    pub fn lapses(&self) -> u32 {
        self.reviews.iter().map(|r| r.lapses).max().unwrap_or(0)
    }
}

/// The listing: the cards that match (in order), and counts of the
/// matching reviews by state before the state filter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardList {
    pub rows: Vec<CardRow>,
    pub counts: StateCounts,
}

/// What a group of cards is gathered under on the map.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum GroupKey {
    /// A skill's cards (the first skill of the lesson they require).
    Skill(usize),
    /// A deck's cards that wait for no skill (a place), by its path.
    Deck(String),
}

/// A skill's or a deck's cards, summed up for one moon on the map.
#[derive(Clone, Debug, PartialEq)]
pub struct CardGroup {
    pub key: GroupKey,
    /// Cards and their reviews (joined senses aside).
    pub cards: usize,
    pub reviews: usize,
    /// Reviews ready (started, not suspended), and how many of those
    /// have recall at the lesson's threshold or above: the ring.
    pub ready: usize,
    pub above: usize,
    pub counts: StateCounts,
}

impl CardGroup {
    /// The recall ring: the share of ready reviews above the threshold.
    pub fn ring(&self) -> f32 {
        if self.ready == 0 { 0. } else { self.above as f32 / self.ready as f32 }
    }
}

/// The lesson's memory, summed up for the tutor (`lesson_status`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemoryReport {
    pub counts: StateCounts,
    /// By review name: counts.
    pub by_review: Vec<(String, StateCounts)>,
    /// Units (decks) by mean recall of their started reviews, weakest
    /// first: the deck's path, its recall and its started reviews.
    pub weakest: Vec<(String, f32, usize)>,
    /// Leeches, most lapses first (at most `cap`): atom and lapses.
    pub leeches: Vec<(usize, u32)>,
    /// Cards taught but not started, past the day's new limit (strain).
    pub waiting: usize,
    /// Memory atoms with notes of their own (not cards).
    pub notes: usize,
    /// Cards of other lessons this one references.
    pub shared: usize,
}

/// A day in local time.
fn local_day(t: DateTime<Utc>) -> NaiveDate {
    t.with_timezone(&Local).date_naive()
}

impl LessonData {
    /// The card a memory atom is, if it is one.
    pub fn card_of(&self, ai: usize) -> Option<&CardRef> {
        self.atoms.get(ai)?.card.as_ref()
    }

    /// Whether a card review is past its place (always, for one with none).
    pub fn is_taught(&self, ai: usize) -> bool {
        self.card_of(ai).is_none_or(|c| c.taught != Taught::No)
    }

    /// Its stage is open: it starts with the card, the review it follows
    /// has the stability the stage asks, or its place is reached.
    pub fn stage_open(&self, ai: usize) -> bool {
        let Some(card) = self.card_of(ai) else { return true };
        match &card.after {
            After::Start => true,
            After::Place(_) => card.after_reached,
            After::Review(name) => {
                self.sibling(ai, name).is_some_and(|s| self.atoms[s].memory.state.is_some_and(|st| st.stability >= card.stability - 1e-4))
            }
        }
    }

    /// Another review of the same card, by name.
    pub fn sibling(&self, ai: usize, review: &str) -> Option<usize> {
        let card = self.card_of(ai)?;
        let (start, end) = card.siblings;
        (start..end.min(self.atoms.len())).find(|&i| self.atoms[i].card.as_ref().is_some_and(|c| c.review == review && c.id == card.id))
    }

    /// The other reviews of the same card.
    pub fn siblings_of(&self, ai: usize) -> impl Iterator<Item = usize> + '_ {
        let range = self.card_of(ai).map_or((0, 0), |c| c.siblings);
        let id = self.card_of(ai).map(|c| c.id.clone());
        (range.0..range.1.min(self.atoms.len())).filter(move |&i| i != ai && self.atoms[i].card.as_ref().map(|c| &c.id) == id.as_ref())
    }

    /// A first look shows before this review: a taught card's (or a later
    /// sense's) first appearance.
    pub fn needs_first_look(&self, ai: usize) -> bool {
        self.card_of(ai).is_some_and(|c| c.first && c.gated() && c.seen.is_none()) && self.atoms[ai].memory.is_new()
    }

    /// When the first review after a first look is ready.
    pub fn first_review_at(&self, ai: usize) -> Option<DateTime<Utc>> {
        let card = self.card_of(ai)?;
        (self.atoms[ai].memory.is_new() && !card.suspended).then_some(card.seen? + deck::FIRST_REVIEW_AFTER)
    }

    /// Two reviews of one card aren't shown the same day: whether another
    /// of this card's reviews was reviewed on `today` (local), unless this
    /// one was too (a miss coming back).
    pub fn card_reviewed_today(&self, ai: usize, today: NaiveDate) -> bool {
        if self.atoms[ai].memory.last_review.is_some_and(|t| local_day(t) == today) {
            return false;
        }
        self.siblings_of(ai).any(|s| self.atoms[s].memory.last_review.is_some_and(|t| local_day(t) == today))
    }

    /// A new card review can start: not suspended, not a sense already
    /// joined, past its place (a card with none: its skill begun), and
    /// its stage open.
    pub fn card_ready(&self, scheduler: &Scheduler, ai: usize, now: DateTime<Utc>) -> bool {
        let Some(card) = self.card_of(ai) else { return self.memory_ready(scheduler, ai, now) };
        if card.suspended || card.joined {
            return false;
        }
        let gate = match card.taught {
            Taught::Ungated => self.skills_of_memory(ai).into_iter().any(|s| self.skill_begun(scheduler, s, now)),
            Taught::No => false,
            Taught::Yes(_) => true,
        };
        gate && self.stage_open(ai)
    }

    /// One review's state now.
    pub fn card_state(&self, scheduler: &Scheduler, ai: usize, now: DateTime<Utc>) -> CardState {
        let atom = &self.atoms[ai];
        if atom.card.as_ref().is_some_and(|c| c.suspended) {
            return CardState::Suspended;
        }
        let seen = atom.card.as_ref().is_some_and(|c| c.seen.is_some());
        if atom.memory.is_new() {
            return if seen {
                CardState::Learning
            } else if self.card_ready(scheduler, ai, now) {
                CardState::TaughtNotStarted
            } else {
                CardState::New
            };
        }
        if self.is_mastered(scheduler, ai, now) {
            CardState::Mastered
        } else if atom.memory.is_due(now) {
            CardState::Due
        } else {
            CardState::Learning
        }
    }

    /// A leech: more than [`LEECH_LAPSES`] lapses.
    pub fn is_leech(&self, ai: usize) -> bool {
        self.atoms.get(ai).is_some_and(|a| a.memory.lapses > LEECH_LAPSES)
    }

    /// The card reviews that count: every card's, but a sense's once it
    /// has joined the first review.
    fn card_reviews(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.atoms.len()).filter(|&i| self.atoms[i].card.as_ref().is_some_and(|c| !c.joined))
    }

    /// Counts of the lesson's card reviews by state.
    pub fn card_counts(&self, scheduler: &Scheduler, now: DateTime<Utc>) -> StateCounts {
        let mut counts = StateCounts::default();
        for ai in self.card_reviews() {
            counts.add(self.card_state(scheduler, ai, now), self.is_leech(ai), self.card_of(ai).is_some_and(|c| c.needs_sense));
        }
        counts
    }

    /// The deck a card review is in, by its index in `decks`.
    fn deck_index(&self, deck: &str) -> Option<usize> {
        self.decks.iter().position(|d| d.path == deck)
    }

    /// The lesson's cards for the map: one group per skill their cards
    /// require (the first of the lesson's skills), else per deck.
    pub fn card_groups(&self, scheduler: &Scheduler, now: DateTime<Utc>) -> Vec<CardGroup> {
        self.card_groups_by_atom(scheduler, now).0
    }

    /// [`LessonData::card_groups`], and each atom's group (an index into
    /// them; `usize::MAX` for an atom that isn't a card's review).
    pub fn card_groups_by_atom(&self, scheduler: &Scheduler, now: DateTime<Utc>) -> (Vec<CardGroup>, Vec<usize>) {
        let mut member = vec![usize::MAX; self.atoms.len()];
        let mut groups: Vec<CardGroup> = Vec::new();
        let mut index: HashMap<GroupKey, usize> = HashMap::new();
        let mut cards_seen: std::collections::HashSet<(String, String)> = std::collections::HashSet::new();
        let threshold = self.lesson.mastery_threshold;
        for ai in self.card_reviews() {
            let card = self.card_of(ai).expect("a card");
            let key = match self.skills_of_memory(ai).first() {
                Some(&s) => GroupKey::Skill(s),
                None => GroupKey::Deck(card.deck.clone()),
            };
            let at = *index.entry(key.clone()).or_insert_with(|| {
                groups.push(CardGroup { key, cards: 0, reviews: 0, ready: 0, above: 0, counts: StateCounts::default() });
                groups.len() - 1
            });
            member[ai] = at;
            let group = &mut groups[at];
            if cards_seen.insert((card.deck.clone(), card.id.clone())) {
                group.cards += 1;
            }
            group.reviews += 1;
            let state = self.card_state(scheduler, ai, now);
            group.counts.add(state, self.is_leech(ai), card.needs_sense);
            if !self.atoms[ai].memory.is_new() && state != CardState::Suspended {
                group.ready += 1;
                if self.mastery(scheduler, ai, now) >= threshold - 1e-4 {
                    group.above += 1;
                }
            }
        }
        (groups, member)
    }

    /// The lesson's own cards as listed ([`CardQuery`]), as lesson `li`.
    pub fn cards(&self, li: usize, scheduler: &Scheduler, now: DateTime<Utc>, query: &CardQuery) -> CardList {
        let unit_of: Option<Vec<usize>> = query.unit.map(|u| {
            let outline = self.outline();
            outline
                .get(u)
                .map(|entries| {
                    entries.iter().filter_map(|e| if let crate::library::Entry::Atom(a) = e { Some(*a) } else { None }).collect()
                })
                .unwrap_or_default()
        });
        let words: Vec<String> = query.text.as_deref().unwrap_or("").to_lowercase().split_whitespace().map(str::to_owned).collect();
        let mut list = CardList::default();
        let mut rows: Vec<CardRow> = Vec::new();
        let mut last: Option<(String, String)> = None;
        let mut memo: Option<(String, String, bool)> = None;
        let mut home_memo: Option<(String, String, Option<usize>)> = None;
        for ai in self.card_reviews() {
            let card = self.card_of(ai).expect("a card");
            if query.deck.as_ref().is_some_and(|d| *d != card.deck) || query.review.as_ref().is_some_and(|r| *r != card.review) {
                continue;
            }
            if query.skill.is_some() && self.skills_of_memory(ai).first().copied() != query.skill {
                continue;
            }
            if let Some(unit) = &unit_of {
                // A card is in the unit of its skill: the one it requires, else
                // the one that teaches it (`card_home`), worked out once a card.
                let home = match &home_memo {
                    Some((deck, id, home)) if *deck == card.deck && *id == card.id => *home,
                    _ => {
                        let home = self.card_home(ai);
                        home_memo = Some((card.deck.clone(), card.id.clone(), home));
                        home
                    }
                };
                if !home.is_some_and(|s| unit.contains(&s)) {
                    continue;
                }
            }
            // A card's reviews are next to each other: matched once a card.
            if !words.is_empty() {
                let matched = match &memo {
                    Some((deck, id, m)) if *deck == card.deck && *id == card.id => *m,
                    _ => {
                        let m = self.card_matches(ai, &words);
                        memo = Some((card.deck.clone(), card.id.clone(), m));
                        m
                    }
                };
                if !matched {
                    continue;
                }
            }
            let state = self.card_state(scheduler, ai, now);
            let leech = self.is_leech(ai);
            list.counts.add(state, leech, card.needs_sense);
            let keep = match query.filter {
                None => true,
                Some(CardFilter::State(s)) => s == state,
                Some(CardFilter::Leech) => leech,
                Some(CardFilter::NeedsSense) => card.needs_sense,
            };
            let atom = &self.atoms[ai];
            let row = ReviewRow {
                atom: ai,
                review: card.review.clone(),
                state,
                due: atom.memory.due.filter(|_| !atom.memory.is_new()),
                recall: self.mastery(scheduler, ai, now),
                lapses: atom.memory.lapses,
                reps: atom.memory.reps,
            };
            let key = (card.deck.clone(), card.id.clone());
            if last.as_ref() != Some(&key) {
                let heading = self.deck_card(ai).map_or_else(|| atom.title.clone(), |c| c.heading.clone());
                rows.push(CardRow {
                    lesson: li,
                    deck: card.deck.clone(),
                    id: card.id.clone(),
                    heading,
                    shared: false,
                    needs_sense: card.needs_sense,
                    reviews: Vec::new(),
                });
                last = Some(key);
            }
            let current = rows.last_mut().expect("a row");
            current.reviews.push(row);
            // A card stays listed if any review it has passes the filter.
            if !keep {
                current.reviews.pop();
            }
        }
        rows.retain(|r| !r.reviews.is_empty());
        sort_rows(&mut rows, query.sort, self);
        list.rows = rows;
        list
    }

    /// A card review's card in its deck.
    pub fn deck_card(&self, ai: usize) -> Option<&deck::Card> {
        let c = self.card_of(ai)?;
        let d = self.decks.get(self.deck_index(&c.deck)?)?;
        d.cards.get(c.order).filter(|card| card.id == c.id).or_else(|| d.card(&c.id))
    }

    /// Whether every word is in a card's heading or fields.
    fn card_matches(&self, ai: usize, words: &[String]) -> bool {
        let atom = &self.atoms[ai];
        let mut pieces: Vec<&str> = vec![&atom.title, &atom.question, &atom.answer];
        if let Some(card) = self.deck_card(ai) {
            pieces.extend([card.heading.as_str(), card.id.as_str(), card.text.as_str()]);
            pieces.extend(card.properties.iter().map(|(_, v)| v.as_str()));
            pieces.extend(card.fields.iter().flat_map(|(k, v)| [k.as_str(), v.as_str()]));
        }
        words.iter().all(|w| pieces.iter().any(|p| contains_folded(p, w)))
    }

    /// The lesson's memory for the tutor: counts by state and review, the
    /// weakest decks, leeches (at most `cap`).
    pub fn memory_report(&self, scheduler: &Scheduler, now: DateTime<Utc>, cap: usize) -> MemoryReport {
        let mut report = MemoryReport::default();
        let mut by_review: Vec<(String, StateCounts)> = Vec::new();
        let mut decks: HashMap<String, (f32, usize)> = HashMap::new();
        for ai in self.card_reviews() {
            let card = self.card_of(ai).expect("a card");
            let state = self.card_state(scheduler, ai, now);
            let leech = self.is_leech(ai);
            report.counts.add(state, leech, card.needs_sense);
            let name = card.sense.as_ref().map_or_else(|| card.review.clone(), |_| "new senses".to_owned());
            match by_review.iter_mut().find(|(n, _)| *n == name) {
                Some((_, c)) => c.add(state, leech, card.needs_sense),
                None => {
                    let mut c = StateCounts::default();
                    c.add(state, leech, card.needs_sense);
                    by_review.push((name, c));
                }
            }
            if !self.atoms[ai].memory.is_new() && state != CardState::Suspended {
                let entry = decks.entry(card.deck.clone()).or_insert((0., 0));
                entry.0 += self.mastery(scheduler, ai, now);
                entry.1 += 1;
            }
            if leech {
                report.leeches.push((ai, self.atoms[ai].memory.lapses));
            }
        }
        report.by_review = by_review;
        let mut weakest: Vec<(String, f32, usize)> = decks.into_iter().map(|(d, (sum, n))| (d, sum / n as f32, n)).collect();
        weakest.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        weakest.truncate(3);
        report.weakest = weakest;
        report.leeches.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        report.leeches.truncate(cap);
        report.waiting = report.counts.taught_not_started;
        report.notes = self.atoms.iter().filter(|a| a.kind == crate::atom::Kind::Memory && a.card.is_none()).count();
        report.shared = self.shared.len();
        report
    }

    /// The notes to write to suspend (or restore) card `id` of `deck`:
    /// every review of it gets `suspended=yes` on its schedule line.
    pub fn suspend_card(
        &self,
        deck: &str,
        id: &str,
        suspended: bool,
        read: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Vec<(String, String)>, String> {
        let d = self.decks.iter().find(|d| d.path == deck).ok_or_else(|| format!("No deck {deck} in this lesson."))?;
        let card = d.card(id).ok_or_else(|| format!("No card {id} in {}.", d.title))?;
        let mut reviews: Vec<String> = d.reviews.iter().map(|r| r.name.clone()).collect();
        reviews.extend(card.senses().iter().skip(1).map(deck::sense_review));
        let path = deck::schedule_path(deck);
        Ok(vec![(path.clone(), deck::with_suspended(read(&path).as_deref(), &d.title, id, &reviews, suspended))])
    }

    /// The notes to write to reset card `id` of `deck`: its schedule lines
    /// removed, so it starts again (the review log keeps its history).
    pub fn reset_card(&self, deck: &str, id: &str, read: &dyn Fn(&str) -> Option<String>) -> Result<Vec<(String, String)>, String> {
        let d = self.decks.iter().find(|d| d.path == deck).ok_or_else(|| format!("No deck {deck} in this lesson."))?;
        d.card(id).ok_or_else(|| format!("No card {id} in {}.", d.title))?;
        let path = deck::schedule_path(deck);
        Ok(match read(&path) {
            Some(text) => vec![(path, deck::without_card_lines(&text, id))],
            None => Vec::new(),
        })
    }

    /// The notes to write to move card `id` from deck `from` to deck `to`
    /// (both this lesson's, or `to` a new deck's path): its section and its
    /// schedule lines go with it.
    pub fn move_card(
        &self,
        from: &str,
        id: &str,
        to: &str,
        read: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Vec<(String, String)>, String> {
        if from == to {
            return Ok(Vec::new());
        }
        let source = self.decks.iter().find(|d| d.path == from).ok_or_else(|| format!("No deck {from} in this lesson."))?;
        let card = source.card(id).ok_or_else(|| format!("No card {id} in {}.", source.title))?;
        let target = self.decks.iter().find(|d| d.path == to);
        if target.is_some_and(|t| t.card(id).is_some()) {
            return Err(format!("{} already has a card {id}.", target.map_or("", |t| t.title.as_str())));
        }
        let to_title = to.rsplit('/').next().unwrap_or(to).trim_end_matches(".md").to_owned();
        let from_text = read(from).ok_or_else(|| format!("Couldn't read {from}."))?;
        let to_text = match target {
            Some(_) => read(to).ok_or_else(|| format!("Couldn't read {to}."))?,
            None => deck::new_note(&self.lesson.title, &source.requires, &source.fields, &source.reviews),
        };
        let mut files = vec![
            (from.to_owned(), deck::without_card(&from_text, id).unwrap_or(from_text)),
            (to.to_owned(), deck::with_card(&to_text, card)),
        ];
        let from_schedule = deck::schedule_path(from);
        if let Some(text) = read(&from_schedule) {
            let lines = deck::card_lines(&text, id);
            if !lines.is_empty() {
                let to_schedule = deck::schedule_path(to);
                let mut moved = read(&to_schedule).unwrap_or_else(|| deck::new_schedule(&to_title));
                let mut kept: Vec<String> = moved.lines().map(str::to_owned).collect();
                while kept.last().is_some_and(|l| l.trim().is_empty()) {
                    kept.pop();
                }
                kept.extend(lines);
                moved = format!("{}\n", kept.join("\n"));
                files.push((from_schedule, deck::without_card_lines(&text, id)));
                files.push((to_schedule, moved));
            }
        }
        Ok(files)
    }
}

/// `word` (lowercase) is in `text`, any case: lowercased only when it has capitals.
fn contains_folded(text: &str, word: &str) -> bool {
    if text.chars().any(char::is_uppercase) { text.to_lowercase().contains(word) } else { text.contains(word) }
}

fn sort_rows(rows: &mut [CardRow], sort: CardSort, data: &LessonData) {
    match sort {
        CardSort::Due => rows.sort_by_key(|r| (r.due().is_none(), r.due())),
        CardSort::Recall => rows.sort_by(|a, b| a.recall().total_cmp(&b.recall())),
        CardSort::Lapses => rows.sort_by_key(|r| std::cmp::Reverse(r.lapses())),
        CardSort::Unit => {
            let outline = data.outline();
            let unit = |r: &CardRow| {
                let ai = r.reviews.first().map(|v| v.atom).unwrap_or(0);
                let skills = data.skills_of_memory(ai);
                outline
                    .iter()
                    .position(|u| u.iter().any(|e| matches!(e, crate::library::Entry::Atom(a) if skills.contains(a))))
                    .unwrap_or(usize::MAX)
            };
            rows.sort_by_key(|r| (unit(r), r.reviews.first().map(|v| v.atom)));
        }
    }
}

impl crate::library::Library {
    /// A lesson's cards as listed: its own, then those of other lessons it
    /// references (`## [[id]]`), each counted where it is listed.
    pub fn cards(&self, li: usize, scheduler: &Scheduler, now: DateTime<Utc>, query: &CardQuery) -> CardList {
        let Some(data) = self.lessons.get(li) else { return CardList::default() };
        let mut list = data.cards(li, scheduler, now, query);
        for shared in &data.shared {
            let Some(lj) = self.lesson_at(&shared.lesson) else { continue };
            let other = &self.lessons[lj];
            let q = CardQuery { deck: Some(shared.deck.clone()), unit: None, skill: None, sort: query.sort, ..query.clone() };
            let found = other.cards(lj, scheduler, now, &q);
            for mut row in found.rows.into_iter().filter(|r| r.id == shared.id) {
                row.shared = true;
                for r in &row.reviews {
                    let card = other.card_of(r.atom);
                    list.counts.add(r.state, other.is_leech(r.atom), card.is_some_and(|c| c.needs_sense));
                }
                list.rows.push(row);
            }
        }
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deck::{Deck, Schedule};
    use crate::schedule::Rating;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text).unwrap().with_timezone(&Utc)
    }

    const DECK: &str = "---\ntype: memory-deck\nlesson: \"[[L]]\"\ntaught_in: \"[[Book.pdf#page=10]]\"\nreviews:\n  - name: recognition\n    front: [word]\n    back: [meaning]\n  - name: production\n    front: [meaning]\n    back: [word]\n---\n\n## 食べる\nid: taberu\nword: 食べる\nmeaning: to eat\n\n## 飲む\nid: nomu\nword: 飲む\nmeaning: to drink\ntaught_in: \"[[Book.pdf#page=30]]\"\n";

    fn lesson(studied_to: Option<u32>) -> LessonData {
        let mut data = LessonData::default();
        let skill = crate::atom::Atom::parse(
            "Learning/L/Atoms/Skills/Read.md",
            &format!("---\ntype: skill-atom\nlesson: \"[[L]]\"\ncontent:\n  - kind: reading\n    source: \"[[Book.pdf]]\"\n    range: \"pp. 1–{}\"\nstudied: {}\n---\n# Read\n", studied_to.unwrap_or(20), if studied_to.is_some() { format!("[\"[[Book.pdf]] · pp. 1–{}\"]", studied_to.unwrap()) } else { "[]".into() }),
        )
        .unwrap();
        data.atoms.push(skill);
        data.add_deck(Deck::parse("Learning/L/Atoms/Decks/D.md", DECK).unwrap(), &Schedule::default());
        let mut library = crate::library::Library { lessons: vec![data], ..Default::default() };
        library.refresh_taught();
        library.lessons.remove(0)
    }

    #[test]
    fn cards_wait_for_their_place_then_start_one_stage_at_a_time() {
        let s = Scheduler::default();
        let now = at("2026-11-05T09:00:00Z");
        let data = lesson(None);
        let taberu = data.atom_named("食べる").unwrap();
        assert!(!data.is_taught(taberu), "page 10 not reached: nothing marked done");
        assert_eq!(data.card_state(&s, taberu, now), CardState::New);
        let data = lesson(Some(20));
        assert!(data.is_taught(taberu) && data.needs_first_look(taberu));
        assert_eq!(data.card_state(&s, taberu, now), CardState::TaughtNotStarted);
        let nomu = data.atom_named("飲む").unwrap();
        assert!(!data.is_taught(nomu), "page 30 is past pages 1–20");
        // Production waits for recognition's stability.
        let production = data.atom_named("食べる · production").unwrap();
        assert!(!data.stage_open(production));
        let mut data = data;
        let memory = s.review(&Default::default(), Rating::Easy, now).unwrap();
        let memory = s.review(&memory, Rating::Easy, memory.due.unwrap()).unwrap();
        assert!(memory.state.unwrap().stability >= 3.);
        data.atoms[taberu].memory = memory;
        assert!(data.stage_open(production));
        let counts = data.card_counts(&s, memory.last_review.unwrap());
        assert_eq!(counts.total(), 4);
    }

    #[test]
    fn the_map_gathers_cards_into_one_node_a_group() {
        let s = Scheduler::default();
        let now = at("2026-11-05T09:00:00Z");
        // A deck waiting for its place, not a skill: one moon of the skill
        // whose content teaches its first card (page 10, in pages 1–20).
        let data = lesson(Some(40));
        let map = crate::map::build(&[&data]);
        let cards: Vec<&crate::map::MapNode> = map.nodes.iter().filter(|n| n.kind == crate::map::MapKind::Cards).collect();
        assert_eq!(cards.len(), 1);
        let teacher = map.nodes.iter().position(|n| n.kind == crate::map::MapKind::Skill);
        assert!(teacher.is_some());
        assert_eq!((cards[0].group.clone(), cards[0].parent), (Some(GroupKey::Deck("Learning/L/Atoms/Decks/D.md".into())), teacher));
        // Taught where no content of the lesson reaches: a node of its own.
        let mut far = LessonData::default();
        far.add_deck(
            Deck::parse("Learning/L/Atoms/Decks/D.md", &DECK.replace("page=10", "page=900").replace("page=30", "page=901")).unwrap(),
            &Schedule::default(),
        );
        let map = crate::map::build(&[&far]);
        assert_eq!(map.nodes.iter().find(|n| n.kind == crate::map::MapKind::Cards).map(|n| n.parent), Some(None));
        assert!(!map.nodes.iter().any(|n| n.kind == crate::map::MapKind::Memory), "no card is a moon of its own");
        assert_eq!(data.card_groups(&s, now)[0].key, cards[0].group.clone().unwrap());
        // Its cards require a skill: one moon of that skill, and the Cards tab's skill filter finds them.
        let mut data = LessonData::default();
        let skill =
            crate::atom::Atom::parse("Learning/L/Atoms/Skills/Read.md", "---\ntype: skill-atom\nlesson: \"[[L]]\"\n---\n# Read\n").unwrap();
        data.atoms.push(skill);
        let deck = DECK
            .replace("taught_in: \"[[Book.pdf#page=10]]\"\n", "requires: [\"[[Read]]\"]\n")
            .replace("taught_in: \"[[Book.pdf#page=30]]\"\n", "");
        data.add_deck(Deck::parse("Learning/L/Atoms/Decks/D.md", &deck).unwrap(), &Schedule::default());
        let map = crate::map::build(&[&data]);
        let moon = map.nodes.iter().find(|n| n.kind == crate::map::MapKind::Cards).unwrap();
        assert_eq!((moon.group.clone(), moon.parent), (Some(GroupKey::Skill(0)), Some(0)));
        assert_eq!(map.nodes.len(), 2, "the skill and its one moon");
        let untaught = lesson(None);
        assert_eq!(
            untaught.cards(0, &s, now, &CardQuery { deck: Some("Learning/L/Atoms/Decks/D.md".into()), ..Default::default() }).rows.len(),
            2,
            "cards not taught yet are listed too"
        );
        let of_skill = data.cards(0, &s, now, &CardQuery { skill: Some(0), ..Default::default() });
        assert_eq!(of_skill.rows.len(), 2);
        assert!(data.cards(0, &s, now, &CardQuery { skill: Some(1), ..Default::default() }).rows.is_empty());
    }

    #[test]
    fn one_card_a_day() {
        let s = Scheduler::default();
        let mut data = lesson(Some(40));
        let now = Local::now().with_timezone(&Utc);
        let taberu = data.atom_named("食べる").unwrap();
        let production = data.atom_named("食べる · production").unwrap();
        data.atoms[taberu].memory = s.review(&Default::default(), Rating::Good, now).unwrap();
        let today = local_day(now);
        assert!(data.card_reviewed_today(production, today));
        assert!(!data.card_reviewed_today(taberu, today), "a miss coming back");
    }

    #[test]
    fn the_listing_filters_and_counts() {
        let s = Scheduler::default();
        let now = at("2026-11-05T09:00:00Z");
        let data = lesson(Some(40));
        let all = data.cards(0, &s, now, &CardQuery::default());
        assert_eq!(all.rows.len(), 2);
        assert_eq!(all.counts.taught_not_started, 2, "both recognitions; productions wait: {:?}", all.counts);
        assert_eq!(all.counts.new, 2);
        let found = data.cards(0, &s, now, &CardQuery { text: Some("drink".into()), ..Default::default() });
        assert_eq!(found.rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["nomu"]);
        let ready =
            data.cards(0, &s, now, &CardQuery { filter: Some(CardFilter::State(CardState::TaughtNotStarted)), ..Default::default() });
        assert!(ready.rows.iter().all(|r| r.reviews.len() == 1 && r.reviews[0].review == "recognition"));
        let groups = data.card_groups(&s, now);
        assert_eq!(groups.len(), 1);
        assert_eq!((groups[0].cards, groups[0].reviews, groups[0].ready), (2, 4, 0));
        let report = data.memory_report(&s, now, 5);
        assert_eq!(report.by_review.len(), 2);
        assert_eq!(report.waiting, 2);
    }

    #[test]
    fn suspend_reset_and_move() {
        let data = lesson(Some(40));
        let files: std::cell::RefCell<HashMap<String, String>> = Default::default();
        files.borrow_mut().insert("Learning/L/Atoms/Decks/D.md".into(), DECK.into());
        let read = |p: &str| files.borrow().get(p).cloned();
        let written = data.suspend_card("Learning/L/Atoms/Decks/D.md", "taberu", true, &read).unwrap();
        let schedule = Schedule::parse(&written[0].1);
        assert!(schedule.suspended("taberu") && !schedule.suspended("nomu"));
        assert_eq!(schedule.len(), 2, "both reviews carry the flag");
        files.borrow_mut().insert(written[0].0.clone(), written[0].1.clone());
        let mut again = data.clone();
        again.atoms.retain(|a| a.card.is_none());
        again.add_deck(Deck::parse("Learning/L/Atoms/Decks/D.md", DECK).unwrap(), &schedule);
        let taberu = again.atom_named("食べる").unwrap();
        assert_eq!(again.card_state(&Scheduler::default(), taberu, Utc::now()), CardState::Suspended);
        let reset = data.reset_card("Learning/L/Atoms/Decks/D.md", "taberu", &read).unwrap();
        assert!(Schedule::parse(&reset[0].1).is_empty());
        let moved = data.move_card("Learning/L/Atoms/Decks/D.md", "taberu", "Learning/L/Atoms/Decks/E.md", &read).unwrap();
        let from = Deck::parse("Learning/L/Atoms/Decks/D.md", &moved[0].1).unwrap();
        let to = Deck::parse("Learning/L/Atoms/Decks/E.md", &moved[1].1).unwrap();
        assert_eq!((from.cards.len(), to.cards.len()), (1, 1));
        assert_eq!(to.cards[0].id, "taberu");
        assert!(Schedule::parse(&moved[3].1).suspended("taberu"), "its lines go with it");
        assert!(Schedule::parse(&moved[2].1).is_empty());
    }

    // ---------- through the scan: places, first looks, senses, shared cards, logs ----------

    fn vault(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("learn-cards-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(vault: &std::path::Path, path: &str, text: &str) {
        std::fs::create_dir_all(vault.join(path).parent().unwrap()).unwrap();
        std::fs::write(vault.join(path), text).unwrap();
    }

    fn lesson_note(title: &str) -> String {
        crate::lesson::new_note(title, "Learn", crate::lesson::Pace::default(), None, NaiveDate::from_ymd_opt(2026, 11, 1).unwrap())
    }

    fn skill(lesson: &str, source: &str, range: &str, studied: bool) -> String {
        let mark = if studied { format!("[\"{source} · {range}\"]") } else { "[]".into() };
        format!(
            "---\ntype: skill-atom\nlesson: \"[[{lesson}]]\"\ncontent:\n  - kind: reading\n    source: \"{source}\"\n    range: \"{range}\"\nstudied: {mark}\n---\n# Read\n"
        )
    }

    const L1: &str = "---\ntype: memory-deck\nlesson: \"[[Japanese]]\"\ntaught_in: \"[[Tobira 1.pdf#page=40]]\"\nfields: [word, meaning]\nreviews:\n  - name: recognition\n    front: [word]\n    back: [meaning]\n  - name: production\n    kind: type\n    front: [meaning]\n    back: [word]\n---\n\n## する\nid: suru\nword: する\nsenses:\n  - { sense: 0, gloss: \"to do\" }\nlist_gloss: do (the book's)\n\n## 食べる\nid: taberu\nword: 食べる\nmeaning: to eat\n";
    const READING: &str = "---\ntype: memory-deck\nlesson: \"[[Reading]]\"\ntaught_in: \"[[Novel.pdf#page=5]]\"\n---\n\n## [[suru]]\nsenses:\n  - { sense: 3, gloss: \"to put on (a tie)\", example: \"ネクタイをする。\" }\n";

    fn scan(v: &std::path::Path, now: DateTime<Utc>) -> crate::library::Library {
        crate::library::Library::scan(v, local_day(now))
    }

    fn names(library: &crate::library::Library, li: usize, now: DateTime<Utc>) -> Vec<(String, bool)> {
        let data = &library.lessons[li];
        library
            .queue(&Scheduler::default(), now, Some(li))
            .into_iter()
            .filter_map(|q| match q.item {
                crate::library::Item::Memory(i) => Some((data.atoms[i].title.clone(), q.new)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn back_matter_teaches_only_its_own_pages() {
        let v = vault("back-matter");
        let now = Local::now().with_timezone(&Utc);
        let two = |studied: &str| {
            format!(
                "---\ntype: skill-atom\nlesson: \"[[Book]]\"\ncontent:\n  - kind: reading\n    source: \"[[Book.pdf]]\"\n    range: \"pp. 25–46\"\n  - kind: reading\n    source: \"[[Book.pdf]]\"\n    range: \"pp. 238–241\"\nstudied: [{studied}]\n---\n# Unit 1\n"
            )
        };
        write(&v, "Learning/Book/Book.md", &lesson_note("Book"));
        write(&v, "Learning/Book/Atoms/Skills/Unit 2.md", &skill("Book", "[[Book.pdf]]", "pp. 47–68", false));
        let deck = "---\ntype: memory-deck\nlesson: \"[[Book]]\"\n---\n\n## one\ntaught_in: \"[[Book.pdf#page=44]]\"\n\n## two\ntaught_in: \"[[Book.pdf#page=60]]\"\n\n## three\ntaught_in: \"[[Book.pdf#page=239]]\"\n\n## four\ntaught_in: \"[[Book.pdf#page=20]]\"\n";
        write(&v, "Learning/Book/Atoms/Decks/Words.md", deck);
        let taught = |studied: &str| {
            write(&v, "Learning/Book/Atoms/Skills/Unit 1.md", &two(studied));
            let library = scan(&v, now);
            let data = &library.lessons[0];
            ["one", "two", "three", "four"].map(|n| data.is_taught(data.atom_named(n).unwrap()))
        };
        assert_eq!(
            taught("\"[[Book.pdf]] · pp. 25–46\""),
            [true, false, false, true],
            "the unit's pages, not the booklet's; page 20, which no item covers, by any item past it"
        );
        assert_eq!(
            taught("\"[[Book.pdf]] · pp. 238–241\""),
            [false, false, true, true],
            "the booklet teaches its own pages, not every page before it"
        );
    }

    #[test]
    fn a_skill_set_aside_as_known_teaches_its_pages() {
        // November 5, 2026: Beginning Lessons 1–3 set aside after a
        // placement left their vocabulary untaught. A skipped skill's items
        // count as done for cards; a dropped skill (its note removed) and
        // a plain unmarked one don't.
        let v = vault("skipped");
        let now = Local::now().with_timezone(&Utc);
        write(&v, "Learning/Book/Book.md", &lesson_note("Book"));
        write(&v, "Learning/Book/Atoms/Skills/Unit 2.md", &skill("Book", "[[Book.pdf]]", "pp. 53–59", false));
        let deck = "---\ntype: memory-deck\nlesson: \"[[Book]]\"\n---\n\n## one\ntaught_in: \"[[Book.pdf#page=34]]\"\n\n## two\ntaught_in: \"[[Book.pdf#page=55]]\"\n\n## three\ntaught_in: \"[[Book.pdf#page=20]]\"\n";
        write(&v, "Learning/Book/Atoms/Decks/Words.md", deck);
        let unit_1 = "Learning/Book/Atoms/Skills/Unit 1.md";
        let taught = || {
            let library = scan(&v, now);
            let data = &library.lessons[0];
            ["one", "two", "three"].map(|n| data.is_taught(data.atom_named(n).unwrap()))
        };
        write(&v, unit_1, &skill("Book", "[[Book.pdf]]", "pp. 31–37", false));
        assert_eq!(taught(), [false, false, false], "nothing marked done, nothing skipped");
        write(
            &v,
            unit_1,
            &skill("Book", "[[Book.pdf]]", "pp. 31–37", false).replace("studied: []\n", "studied: []\nskipped: \"2026-11-04T10:00:00Z\"\n"),
        );
        assert_eq!(taught(), [true, false, true], "its pages, and page 20, which no item covers, by an item past it; not the next unit's");
        std::fs::remove_file(v.join(unit_1)).unwrap();
        assert_eq!(taught(), [false, false, false], "dropped: no note left to count");
        let _ = std::fs::remove_dir_all(&v);
    }

    #[test]
    fn taught_cards_look_first_then_review_and_senses_grow() {
        let v = vault("taught");
        let now = Local::now().with_timezone(&Utc);
        write(&v, "Learning/Japanese/Japanese.md", &lesson_note("Japanese"));
        write(&v, "Learning/Japanese/Atoms/Skills/Read.md", &skill("Japanese", "[[Tobira 1.pdf]]", "pp. 1–50", false));
        write(&v, "Learning/Japanese/Atoms/Decks/L1.md", L1);
        write(&v, "Learning/Reading/Reading.md", &lesson_note("Reading"));
        write(&v, "Learning/Reading/Atoms/Skills/Novel.md", &skill("Reading", "[[Novel.pdf]]", "pp. 1–10", true));
        write(&v, "Learning/Reading/Atoms/Decks/Novel words.md", READING);
        let library = scan(&v, now);
        let li = library.lessons.iter().position(|l| l.lesson.title == "Japanese").unwrap();
        let ri = library.lessons.iter().position(|l| l.lesson.title == "Reading").unwrap();
        assert!(names(&library, li, now).is_empty(), "untaught cards aren't queued: {:?}", names(&library, li, now));
        let data = &library.lessons[li];
        let suru = data.atom_named("する").unwrap();
        assert_eq!(data.card_state(&Scheduler::default(), suru, now), CardState::New);
        assert_eq!(library.lessons[ri].shared.len(), 1, "the reference counts in the reading lesson");
        let shared = library.cards(ri, &Scheduler::default(), now, &CardQuery::default());
        assert!(shared.rows.iter().any(|r| r.id == "suru" && r.shared), "{:?}", shared.rows);
        // The sense the reading lesson adds has its own review, taught where that lesson says.
        let sense = data.atom_named("する · sense 3").unwrap();
        assert!(data.is_taught(sense), "Novel.pdf pp. 1–10 marked done in Reading");
        assert!(data.atoms[sense].question.contains("ネクタイを**する**"), "{}", data.atoms[sense].question);
        assert_eq!(data.atoms[suru].answer, "to do", "the first review shows the senses taught with the card");
        assert!(!data.atoms[suru].answer.contains("do (the book's)"), "list_gloss isn't shown");

        // Mark done: the lesson's pages 1–50 reach page 40.
        write(&v, "Learning/Japanese/Atoms/Skills/Read.md", &skill("Japanese", "[[Tobira 1.pdf]]", "pp. 1–50", true));
        let library = scan(&v, now);
        let queued = names(&library, li, now);
        assert_eq!(queued.first(), Some(&("する".to_owned(), true)), "{queued:?}");
        assert!(queued.contains(&("食べる".to_owned(), true)));
        assert!(!queued.iter().any(|(n, _)| n.contains("production")), "production waits for recognition's stability");
        assert!(!queued.iter().any(|(n, _)| n.contains("sense")), "never two of one card's reviews in a day");
        let data = &library.lessons[li];
        assert!(data.needs_first_look(suru));
        let look = data.decks[0].first_look(&data.decks[0].cards[0], None);
        assert!(!look.contains("**Word:**"), "a field repeating the heading is left out: {look}");
        assert!(look.contains("to do") && !look.contains("do (the book's)"), "{look}");

        // The first look: a line with `seen`; the first review comes at the end, not new.
        let entry = crate::deck::Entry { seen: Some(now - chrono::Duration::hours(1)), ..Default::default() };
        write(&v, "Learning/Japanese/Atoms/Decks/L1.schedule.md", &crate::deck::with_entry(None, "L1", "suru", "recognition", &entry));
        let library = scan(&v, now);
        let queued = names(&library, li, now);
        assert_eq!(queued.last(), Some(&("する".to_owned(), false)), "{queued:?}");
        assert_eq!(library.lessons[li].card_state(&Scheduler::default(), suru, now), CardState::Learning);

        // The new sense, once its stability holds, joins the first review, newest marked.
        let held = crate::deck::Entry {
            memory: crate::schedule::Memory {
                state: Some(fsrs::MemoryState { stability: 4., difficulty: 5., stability_fast: 4. }),
                last_review: Some(now - chrono::Duration::days(3)),
                due: Some(now + chrono::Duration::days(3)),
                reps: 2,
                lapses: 0,
            },
            score: Some(1.),
            ..Default::default()
        };
        let schedule = std::fs::read_to_string(v.join("Learning/Japanese/Atoms/Decks/L1.schedule.md")).unwrap();
        write(
            &v,
            "Learning/Japanese/Atoms/Decks/L1.schedule.md",
            &crate::deck::with_entry(Some(&schedule), "L1", "suru", "sense 3", &held),
        );
        let library = scan(&v, now);
        let data = &library.lessons[li];
        assert_eq!(data.atoms[suru].answer, "1. to do\n2. to put on (a tie) *(new)*");
        assert!(data.card_of(data.atom_named("する · sense 3").unwrap()).unwrap().joined);
    }

    #[test]
    fn monthly_logs_count_with_the_old_one() {
        let v = vault("logs");
        let now = Local::now().with_timezone(&Utc);
        let local = now.with_timezone(&Local).naive_local();
        write(&v, "Learning/Japanese/Japanese.md", &lesson_note("Japanese"));
        let old = crate::log::append(None, "Japanese", &crate::log::line(local, "A", crate::schedule::Rating::Good, true, "1d"));
        write(&v, "Learning/Japanese/Review log.md", &old);
        let month = local.format("%Y-%m").to_string();
        let new = crate::log::append(None, "Japanese", &crate::log::line(local, "B", crate::schedule::Rating::Good, false, "1d"));
        write(&v, &format!("Learning/Japanese/Review log {month}.md"), &new);
        write(
            &v,
            "Learning/Japanese/Review log 2020-01.md",
            &crate::log::append(None, "Japanese", "- 2020-01-01 10:00 · [[C]] · Good · next in 1d"),
        );
        let library = scan(&v, now);
        let data = &library.lessons[0];
        assert_eq!(data.done_today, (1, 1));
        assert_eq!(data.log.as_deref(), Some(new.as_str()), "the month's file is the one written");
        assert_eq!(data.log_path(), format!("Learning/Japanese/Review log {month}.md"));
        let mut data = data.clone();
        data.append_log(local, "- x");
        assert!(data.log.as_deref().unwrap().ends_with("- x\n"));
        // A line in another month starts that month's file.
        data.append_log(local + chrono::Duration::days(40), "- y");
        assert!(!data.log.as_deref().unwrap().contains("- x"));
    }

    #[test]
    fn explainer_sections_teach_once_read_past() {
        let v = vault("explainer");
        let now = Local::now().with_timezone(&Utc);
        write(&v, "Learning/Japanese/Japanese.md", &lesson_note("Japanese"));
        let html = "<!doctype html><html><head><title>Verbs</title></head><body><main><h1>Verbs</h1><section id=\"ichidan\"><h2>Ichidan</h2><p>one two three four five six seven eight nine ten</p></section><section id=\"godan\"><h2>Godan</h2><p>one two three four five six seven eight nine ten</p></section></main></body></html>";
        write(&v, "Learning/Japanese/Content/Verbs.html", html);
        write(
            &v,
            "Learning/Japanese/Atoms/Decks/Verbs.md",
            "---\ntype: memory-deck\nlesson: \"[[Japanese]]\"\n---\n\n## 食べる\nid: taberu\ntaught_in: \"[[Verbs.html#ichidan]]\"\n\n### Question\nたべる?\n\n### Answer\nto eat\n\n## 書く\nid: kaku\ntaught_in: \"[[Verbs.html#godan]]\"\n\n### Question\nかく?\n\n### Answer\nto write\n",
        );
        let mut library = scan(&v, now);
        let page = "Learning/Japanese/Content/Verbs.html".to_owned();
        let read = |furthest: f32| move |p: &str| (p == "Learning/Japanese/Content/Verbs.html").then_some((furthest, false));
        let html_of = |p: &str| std::fs::read_to_string(v.join(p)).ok();
        library.set_explainer_progress(read(0.2), html_of);
        assert!(names(&library, 0, now).is_empty());
        library.set_explainer_progress(read(0.6), html_of);
        assert_eq!(names(&library, 0, now), vec![("食べる".to_owned(), true)], "past the first section only");
        assert!(library.lessons[0].explainer_progress.contains_key(&page));
        library.set_explainer_progress(read(1.), html_of);
        assert_eq!(names(&library, 0, now).len(), 2);
    }

    #[test]
    fn a_vault_of_thirty_thousand_reviews_scans_quickly() {
        let v = vault("scale");
        let now = Local::now().with_timezone(&Utc);
        write(&v, "Learning/Japanese/Japanese.md", &lesson_note("Japanese"));
        write(&v, "Learning/Japanese/Atoms/Skills/Read.md", &skill("Japanese", "[[Tobira 1.pdf]]", "pp. 1–400", true));
        let scheduler = Scheduler::default();
        let memory = scheduler.review(&Default::default(), crate::schedule::Rating::Good, now - chrono::Duration::days(2)).unwrap();
        // 100 decks of 150 cards, two reviews each, every review scheduled: 30,000 reviews.
        for d in 0..100 {
            let mut deck = format!(
                "---\ntype: memory-deck\nlesson: \"[[Japanese]]\"\ntaught_in: \"[[Tobira 1.pdf#page={}]]\"\nfields: [word, reading, meaning]\nreviews:\n  - name: recognition\n    front: [word]\n    back: [reading, meaning]\n  - name: production\n    front: [meaning]\n    back: [word]\n---\n",
                d + 1
            );
            let mut schedule = crate::deck::new_schedule(&format!("Unit {d}"));
            for c in 0..150 {
                deck.push_str(&format!("\n## word {d}-{c}\nid: w{d}-{c}\nword: 語{d}-{c}\nreading: ご{c}\n\n### Meaning\nmeaning {c}, with a longer gloss to read\n\n### Examples\n- an example sentence for the word {c}\n"));
                for review in ["recognition", "production"] {
                    schedule.push_str(&crate::deck::line(
                        &format!("w{d}-{c}"),
                        review,
                        &crate::deck::Entry { memory, score: Some(1.), ..Default::default() },
                    ));
                    schedule.push('\n');
                }
            }
            write(&v, &format!("Learning/Japanese/Atoms/Decks/Unit {d}.md"), &deck);
            write(&v, &format!("Learning/Japanese/Atoms/Decks/Unit {d}.schedule.md"), &schedule);
        }
        let started = std::time::Instant::now();
        let library = scan(&v, now);
        let scan_time = started.elapsed();
        assert_eq!(library.lessons[0].atoms.len(), 30_001);
        let started = std::time::Instant::now();
        let queue = library.queue(&scheduler, now, None);
        let queue_time = started.elapsed();
        let started = std::time::Instant::now();
        let _ = library.queue(&scheduler, now, None);
        let again = started.elapsed();
        let started = std::time::Instant::now();
        let counts = library.lessons[0].card_counts(&scheduler, now);
        let count_time = started.elapsed();
        eprintln!("30,000 reviews: scan {scan_time:?}, queue {queue_time:?} then {again:?} ({} items), counts {count_time:?}", queue.len());
        // The Cards tab's listings and the map's moons on the same lesson.
        let time = |query: CardQuery| {
            let started = std::time::Instant::now();
            let list = library.cards(0, &scheduler, now, &query);
            (started.elapsed(), list.rows.len())
        };
        let (all, rows) = time(CardQuery::default());
        assert_eq!(rows, 15_000);
        let (search, found) = time(CardQuery { text: Some("語42-1".into()), ..Default::default() });
        assert_eq!(found, 61, "語42-1, 語42-10…19, 語42-100…149");
        let (filtered, _) =
            time(CardQuery { filter: Some(CardFilter::State(CardState::Due)), sort: CardSort::Recall, ..Default::default() });
        let (deck, in_deck) =
            time(CardQuery { deck: Some("Learning/Japanese/Atoms/Decks/Unit 7.md".into()), sort: CardSort::Lapses, ..Default::default() });
        assert_eq!(in_deck, 150);
        let started = std::time::Instant::now();
        let groups = library.lessons[0].card_groups(&scheduler, now);
        let group_time = started.elapsed();
        let started = std::time::Instant::now();
        let map = crate::map::build(&[&library.lessons[0]]);
        let map_time = started.elapsed();
        assert_eq!(map.nodes.iter().filter(|n| n.kind == crate::map::MapKind::Cards).count(), groups.len());
        let data = &library.lessons[0];
        let t = std::time::Instant::now();
        let units = data.units(&scheduler, now);
        let units_time = t.elapsed();
        let t = std::time::Instant::now();
        let _ = data.current_unit(&units, &scheduler, now);
        let current_time = t.elapsed();
        let t = std::time::Instant::now();
        let _ = data.grade(&scheduler, now);
        let grade_time = t.elapsed();
        let t = std::time::Instant::now();
        let _ = data.memory_summary(&scheduler, now);
        let summary_time = t.elapsed();
        let t = std::time::Instant::now();
        let _ = data.progress(&scheduler, now);
        let progress_time = t.elapsed();
        let t = std::time::Instant::now();
        let _ = library.queue(&scheduler, now, Some(0));
        let lesson_queue = t.elapsed();
        let t = std::time::Instant::now();
        let _ = data.scheduled_practices();
        let practices = t.elapsed();
        eprintln!(
            "the course page: units {units_time:?}, current unit {current_time:?}, grade {grade_time:?}, memory summary {summary_time:?}, progress {progress_time:?}, the lesson's queue {lesson_queue:?}, practices {practices:?}"
        );
        eprintln!(
            "the Cards tab: every card {all:?}, a search {search:?}, due by recall {filtered:?}, a deck by lapses {deck:?}; the map's moons {group_time:?} ({} groups), the map {map_time:?} ({} nodes)",
            groups.len(),
            map.nodes.len()
        );
        assert_eq!(counts.total(), 30_000);
        assert!(scan_time < std::time::Duration::from_secs(3), "scan took {scan_time:?}");
        let _ = std::fs::remove_dir_all(&v);
    }

    #[test]
    fn stages_default_and_override() {
        let text = "---\ntype: memory-deck\nlesson: \"[[L]]\"\nreviews:\n  - name: recognition\n    front: [word]\n  - name: production\n    front: [meaning]\n  - name: stroke\n    front: [meaning]\n  - name: pitch\n    front: [word]\n---\n## a\nword: a\n";
        let deck = Deck::parse("D.md", text).unwrap();
        assert_eq!(deck.stage(0, &[]).0, After::Start);
        assert_eq!(deck.stage(1, &[]), (After::Review("recognition".into()), 3.));
        assert_eq!(deck.stage(2, &[]).0, After::Review("production".into()), "stroke after production");
        assert_eq!(deck.stage(3, &[]).0, After::Review("recognition".into()));
        let lesson = [crate::settings::StageRule { review: "pitch".into(), after: After::Start, stability: 3. }];
        assert_eq!(deck.stage(3, &lesson).0, After::Start, "the lesson's stages");
        let own = text.replace("reviews:", "stages: [{ review: pitch, after: production, stability: 5 }]\nreviews:");
        let deck = Deck::parse("D.md", &own).unwrap();
        assert_eq!(deck.stage(3, &lesson), (After::Review("production".into()), 5.), "the deck's over the lesson's");
    }

    #[test]
    fn lesson_limits_carry_who_set_them() {
        use crate::settings::SetBy;
        let today = NaiveDate::from_ymd_opt(2026, 11, 5).unwrap();
        let note = crate::lesson::new_note("L", "x", crate::lesson::Pace { minutes: Some(30), finish_by: None }, None, today);
        let lesson = crate::lesson::Lesson::parse("Learning/L/L.md", &note).unwrap();
        assert_eq!((lesson.new_per_day, lesson.set_by("new_per_day")), (10, SetBy::Default));
        // Still the default: it follows the minutes a day.
        let more = note.replace("minutes_per_day: 30", "minutes_per_day: 60");
        assert_eq!(crate::lesson::Lesson::parse("Learning/L/L.md", &more).unwrap().new_per_day, 20);
        // Before `set_by`, a number written by hand is the learner's, and it stays.
        let hand = more.replace("new_per_day: 10", "new_per_day: 12").replace("set_by: {}\n", "");
        let lesson = crate::lesson::Lesson::parse("Learning/L/L.md", &hand).unwrap();
        assert_eq!((lesson.new_per_day, lesson.set_by("new_per_day")), (12, SetBy::You));
        let tutor = crate::settings::apply(&note, &[crate::settings::Change::NewPerDay(Some(10))], SetBy::Tutor, lesson.default_limits())
            .unwrap()
            .replace("minutes_per_day: 30", "minutes_per_day: 90");
        let lesson = crate::lesson::Lesson::parse("Learning/L/L.md", &tutor).unwrap();
        assert_eq!(
            (lesson.new_per_day, lesson.set_by("new_per_day")),
            (10, SetBy::Tutor),
            "a value the tutor set stays when the minutes change"
        );
    }

    #[test]
    fn a_review_limit_caps_its_new_cards() {
        let v = vault("caps");
        let now = Local::now().with_timezone(&Utc);
        write(
            &v,
            "Learning/Japanese/Japanese.md",
            &lesson_note("Japanese").replace("sequence: []", "review_limits: [{ review: recognition, new: 1 }]\nsequence: []"),
        );
        write(&v, "Learning/Japanese/Atoms/Skills/Read.md", &skill("Japanese", "[[Tobira 1.pdf]]", "pp. 1–50", true));
        write(&v, "Learning/Japanese/Atoms/Decks/L1.md", L1);
        let library = scan(&v, now);
        let queued = names(&library, 0, now);
        assert_eq!(queued.len(), 1, "{queued:?}");
        let mut data = library.lessons[0].clone();
        // The settings across lessons cap every lesson's new cards.
        data.lesson.review_limits.clear();
        let library = crate::library::Library {
            lessons: vec![data],
            settings: crate::settings::Settings {
                new_per_day: crate::settings::Setting { value: 0, set_by: crate::settings::SetBy::You },
                ..Default::default()
            },
        };
        assert!(names(&library, 0, now).is_empty());
    }
}
