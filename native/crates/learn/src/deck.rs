//! Memory decks: many flashcards in one note, their schedules in a note
//! beside it (docs/learn-language-courses.md, section 1).
//!
//! ```markdown
//! ---
//! type: memory-deck
//! lesson: "[[Tobira]]"
//! requires: ["[[Greetings]]"]     # the skills its cards wait for
//! fields: [word, reading, meaning]
//! reviews:
//!   - name: recognition
//!     front: word
//!     back: [reading, meaning]
//!   - name: production
//!     kind: type                  # flip (the default), type or cloze
//!     front: meaning
//!     back: word
//! ---
//!
//! ## 食べる
//! id: taberu
//! reading: たべる
//!
//! ### Meaning
//! to eat
//! ```
//!
//! **A card** is a `##` section. The lines right under its heading that
//! read `key: value` (a lowercase key) are its properties; the rest is
//! Markdown: text, then `###` fields. A field is a property or a `###`
//! section of that name, in any case.
//!
//! **Reviews** are declared once per deck, as fronts and backs of fields,
//! after Anki's note types. A deck that declares none has one, `recall`:
//! the `question` field (else the card's heading) on the front, the
//! `answer` field (else its text) on the back. Each review of each card is
//! scheduled on its own, so Learn reads a card as one memory atom per
//! review ([`Deck::atoms`]); the first is named by the heading, the others
//! `heading · review`.
//!
//! **Schedules** are kept by the app in `<deck>.schedule.md`, one line per
//! review that has been reviewed, keyed by the card's `id`:
//!
//! ```markdown
//! - taberu · recognition · s=12.4 d=4.1 sf=10.2 last=2026-11-04T09:00:00Z due=2026-11-20T09:00:00Z reps=5 lapses=0 score=1
//! ```
//!
//! A card's `id` is its property, else made from its heading (the writer
//! always writes one), so renaming a heading keeps its history.
//!
//! **Phase 2** (docs/learn-language-courses.md, section 2):
//!
//! - **`taught_in`** (a card's, else its deck's) names the place a card is
//!   taught: an explainer's section (`[[Page.html#section-id]]`), a PDF's
//!   page (`[[Book.pdf#page=74]]`), a video's time (`…watch?v=…&t=754`).
//!   A card with one waits until the learner is past it
//!   (`crate::taught`); one without waits for its skill to be begun, as
//!   before.
//! - **The first look:** a taught card's first appearance shows every
//!   field, then Continue; the schedule line gets `seen=` (no FSRS state),
//!   and the first review follows [`FIRST_REVIEW_AFTER`] later, at the
//!   session's end, or the next day.
//! - **Stages** (`crate::settings`, `stages:`): the first review at once,
//!   `stroke` after `production`, the rest once the first has 3 days'
//!   stability.
//! - **Senses:** `senses:` lists the senses taught so far, each
//!   `{ sense, gloss, example, taught_in }`, in the order taught. Those
//!   taught with the card (no `taught_in` of their own, or the card's) are
//!   on its first review's back; each later one has its own review,
//!   `sense <key>`, until its stability reaches the senses' stage (3 days),
//!   then joins the first review's back, the newest marked. A deck adds a
//!   sense to a card elsewhere by referencing it (`## [[id]]`, with
//!   `senses:` under it). `list_gloss` (an imported list's own gloss) is
//!   kept, not shown; `needs_sense: true` marks a card whose sense isn't
//!   matched yet, which shows `list_gloss` until it is.
//! - **References** (`## [[id]]`, section 5) count in both lessons; the
//!   schedules stay with the deck that has the card's content, and the card
//!   is taught when either deck's place is reached.
//! - **Schedule lines** also carry `seen=<time>` (the first look) and
//!   `suspended=yes`.

use crate::atom::{Atom, Kind};
use crate::props::{Props, body, link, link_name, link_target};
use crate::schedule::Memory;
use crate::settings::{After, ReviewLimit, SENSE_STAGE, STAGE_STABILITY, StageRule};
use chrono::{DateTime, SecondsFormat, Utc};
use fsrs::MemoryState;
use note_model::frontmatter::json_string;
use std::collections::HashMap;

/// A deck note's `type`.
pub const TYPE: &str = "memory-deck";
/// A schedule note's `type`.
pub const SCHEDULE_TYPE: &str = "memory-schedule";
/// Where a lesson's decks go, under its `Atoms` folder.
pub const FOLDER: &str = "Decks";
/// The review a deck has when it declares none.
pub const DEFAULT_REVIEW: &str = "recall";
/// How long after a card's first look its first review comes.
pub const FIRST_REVIEW_AFTER: chrono::Duration = chrono::Duration::minutes(10);
/// A card's properties a review never shows (and the first look leaves out).
pub const HIDDEN: [&str; 8] = ["id", "requires", "taught_in", "senses", "needs_sense", "list_gloss", "tags", "stages"];
/// A sense review's name: `sense <key>`.
pub const SENSE_PREFIX: &str = "sense ";

/// How a review is taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewKind {
    /// Show the back, rate it.
    Flip,
    /// Type the answer, then rate it.
    Type,
    /// The front field with its `{{c1::…}}` gaps hidden.
    Cloze,
    /// A kind a pack adds: shown as a flip card until the pack is there.
    Other(String),
}

impl ReviewKind {
    pub fn parse(text: &str) -> ReviewKind {
        match text.trim().to_lowercase().as_str() {
            "" | "flip" => ReviewKind::Flip,
            "type" => ReviewKind::Type,
            "cloze" => ReviewKind::Cloze,
            other => ReviewKind::Other(other.to_owned()),
        }
    }

    pub fn id(&self) -> &str {
        match self {
            ReviewKind::Flip => "flip",
            ReviewKind::Type => "type",
            ReviewKind::Cloze => "cloze",
            ReviewKind::Other(name) => name,
        }
    }
}

/// One way a deck's cards are reviewed.
#[derive(Clone, Debug, PartialEq)]
pub struct Review {
    pub name: String,
    pub kind: ReviewKind,
    /// Fields on the front, in order.
    pub front: Vec<String>,
    /// Fields on the back, in order.
    pub back: Vec<String>,
}

impl Review {
    fn default_review() -> Review {
        Review { name: DEFAULT_REVIEW.into(), kind: ReviewKind::Flip, front: vec!["question".into()], back: vec!["answer".into()] }
    }
}

/// A card: a `##` section of a deck.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub id: String,
    pub heading: String,
    /// Its properties, in order, keys lowercased (`id` not among them),
    /// each value as written (a quoted one keeps its quotes, so a card
    /// written back keeps its form; [`Card::field`] reads it unquoted).
    pub properties: Vec<(String, String)>,
    /// Its text before any `###` field.
    pub text: String,
    /// Its `###` fields: each heading as written, and its text.
    pub fields: Vec<(String, String)>,
    /// Senses other decks add by referencing it (not written with it).
    pub extra_senses: Vec<Sense>,
    /// Places other decks teach it (theirs, with their lesson's note).
    pub extra_places: Vec<(String, Option<String>)>,
}

/// One sense of a word a card teaches (`senses:`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sense {
    /// Its key: the dictionary's sense number (`sense: 3`), else its gloss.
    pub key: String,
    /// Its wording; empty when only a pack's data has it.
    pub gloss: String,
    /// An example sentence for it (the front of its own review).
    pub example: Option<String>,
    pub taught_in: Option<String>,
    /// The lesson (its note's path) a referencing deck taught it in; `None`: the card's own.
    pub lesson: Option<String>,
}

impl Sense {
    /// As a review shows it.
    pub fn label(&self) -> String {
        if self.gloss.trim().is_empty() { format!("sense {}", self.key) } else { self.gloss.trim().to_owned() }
    }
}

/// The senses a raw `senses:` value lists.
pub fn senses_of(raw: &str) -> Vec<Sense> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Vec::new();
    }
    crate::props::objects(raw)
        .into_iter()
        .enumerate()
        .filter_map(|(i, pairs)| {
            let get = |key: &str| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.trim().to_owned()).filter(|v| !v.is_empty());
            let gloss = get("gloss").or_else(|| get("meaning")).unwrap_or_default();
            let key = get("sense").or_else(|| (!gloss.is_empty()).then(|| slug(&gloss))).unwrap_or_else(|| i.to_string());
            Some(Sense { key, gloss, example: get("example"), taught_in: get("taught_in"), lesson: None })
        })
        .collect()
}

impl Card {
    /// A field by name, in any case: a property, else a `###` section.
    pub fn field(&self, name: &str) -> Option<&str> {
        let name = name.trim().to_lowercase();
        self.properties
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| unquote(v))
            .or_else(|| self.fields.iter().find(|(h, _)| h.trim().to_lowercase() == name).map(|(_, t)| t.as_str()))
            .filter(|v| !v.trim().is_empty())
    }

    /// Sets property `key` (lowercase) to `value` as written, in its place
    /// (a new one at the end), or removes it (`None`): the others keep
    /// their order and form.
    pub fn set_property(&mut self, key: &str, value: Option<String>) {
        match (self.properties.iter().position(|(k, _)| k == key), value) {
            (Some(i), Some(v)) => {
                self.properties[i].1 = v;
                let mut n = 0;
                self.properties.retain(|(k, _)| {
                    k != key || {
                        n += 1;
                        n == 1
                    }
                });
            }
            (None, Some(v)) => self.properties.push((key.to_owned(), v)),
            (_, None) => self.properties.retain(|(k, _)| k != key),
        }
    }

    /// Where it is taught (`taught_in`), if it says.
    pub fn taught_in(&self) -> Option<&str> {
        self.field("taught_in").map(str::trim)
    }

    /// The senses it teaches: its `senses`, then those other decks add.
    pub fn senses(&self) -> Vec<Sense> {
        let mut out = self.field("senses").map(senses_of).unwrap_or_default();
        for sense in &self.extra_senses {
            if !out.iter().any(|s| s.key == sense.key) {
                out.push(sense.clone());
            }
        }
        out
    }

    /// Marked *Needs a sense* (`needs_sense: true`): an import couldn't
    /// match it to a dictionary sense.
    pub fn needs_sense(&self) -> bool {
        self.field("needs_sense").is_some_and(|v| matches!(v.trim().to_lowercase().as_str(), "true" | "yes"))
    }

    /// The names a card's requirements are (`requires`), if it has its own.
    fn requires(&self) -> Option<Vec<String>> {
        let raw = self.field("requires")?;
        Some(list_value(raw).iter().map(|r| link_name(r)).filter(|r| !r.is_empty()).collect())
    }

    /// Its section as a deck note writes it: the heading, `id` and the
    /// other properties, its text, then its fields.
    pub fn section(&self) -> String {
        let mut out = format!("## {}\nid: {}\n", self.heading.trim(), self.id);
        for (key, value) in &self.properties {
            // A multi-line value (`senses:` as a list) keeps its lines.
            if value.starts_with('\n') {
                out.push_str(&format!("{key}:{}\n", value.trim_end()));
            } else {
                out.push_str(&format!("{key}: {}\n", value.trim()));
            }
        }
        if !self.text.trim().is_empty() {
            out.push_str(&format!("\n{}\n", self.text.trim()));
        }
        for (heading, text) in &self.fields {
            out.push_str(&format!("\n### {}\n\n{}\n", heading.trim(), text.trim()));
        }
        out
    }
}

/// A deck note, read.
#[derive(Clone, Debug, PartialEq)]
pub struct Deck {
    /// Vault-relative path.
    pub path: String,
    /// The file name, without `.md`.
    pub title: String,
    /// The skills its cards wait for, by name (`requires`).
    pub requires: Vec<String>,
    /// The fields it names (`fields`), as written.
    pub fields: Vec<String>,
    /// Its reviews: those it declares, else [`DEFAULT_REVIEW`].
    pub reviews: Vec<Review>,
    /// The pack its review kinds and fields come from (`pack`).
    pub pack: Option<String>,
    pub cards: Vec<Card>,
    /// Where its cards are taught, unless a card says (`taught_in`).
    pub taught_in: Option<String>,
    /// When its cards' reviews start (`stages`), over the lesson's.
    pub stages: Vec<StageRule>,
    /// Its reviews' own caps (`review_limits`), over the lesson's.
    pub review_limits: Vec<ReviewLimit>,
    /// Its references to cards elsewhere (`## [[id]]`): each read as a card
    /// whose `id` is the link's target, with the properties under it.
    pub references: Vec<Card>,
}

impl Deck {
    /// The note at `path` if it is a deck.
    pub fn parse(path: &str, content: &str) -> Option<Deck> {
        let props = Props::read(content);
        if props.text("type") != Some(TYPE) {
            return None;
        }
        let title = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".md").to_owned();
        let mut reviews: Vec<Review> = props
            .objects("reviews")
            .iter()
            .filter_map(|pairs| {
                let get = |key: &str| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
                let name = get("name")?.trim().to_owned();
                (!name.is_empty()).then(|| Review {
                    kind: ReviewKind::parse(get("kind").unwrap_or("")),
                    front: list_value(get("front").unwrap_or("")),
                    back: list_value(get("back").unwrap_or("")),
                    name,
                })
            })
            .collect();
        if reviews.is_empty() {
            reviews.push(Review::default_review());
        }
        Some(Deck {
            path: path.to_owned(),
            title,
            requires: props.list("requires").iter().map(|r| link_name(r)).filter(|r| !r.is_empty()).collect(),
            fields: props.list("fields"),
            reviews,
            pack: props.text("pack").map(str::to_owned),
            taught_in: props.text("taught_in").map(str::to_owned),
            stages: crate::settings::stages(&props),
            review_limits: crate::settings::review_limits(&props),
            references: sections_of(body(content)).into_iter().filter(|(r, _)| *r).map(|(_, c)| c).collect(),
            cards: cards_of(body(content)),
        })
    }

    /// The card `id` names.
    pub fn card(&self, id: &str) -> Option<&Card> {
        self.cards.iter().find(|c| c.id == id)
    }

    /// Its cards as Learn schedules them: one memory atom per card and
    /// review, with the review's memory from `schedule`, and one per
    /// sense taught after the card (until it joins the first review).
    /// `lesson_stages`: the lesson's `stages`, which the deck's override.
    pub fn atoms(&self, schedule: &Schedule, lesson_stages: &[StageRule]) -> Vec<Atom> {
        let mut out = Vec::new();
        // The deck's first field is its cards' heading when no card has it
        // as a field (Anki's first field; `fields: [kanji, meaning]`).
        let heading_field = self.fields.first().map(String::as_str).filter(|f| !self.cards.iter().any(|c| c.field(f).is_some()));
        let sense_stability = self.stage_rule(SENSE_STAGE, lesson_stages).map_or(STAGE_STABILITY, |r| r.stability);
        for (order, card) in self.cards.iter().enumerate() {
            let requires = card.requires().unwrap_or_else(|| self.requires.clone());
            let place = card.taught_in().map(str::to_owned).or_else(|| self.taught_in.clone());
            let mut places: Vec<(String, Option<String>)> = place.iter().map(|p| (p.clone(), None)).collect();
            places.extend(card.extra_places.iter().cloned());
            // Senses taught with the card, and those taught later, each with its own review.
            let senses = card.senses();
            let (base, later): (Vec<&Sense>, Vec<&Sense>) =
                senses.iter().partition(|s| s.lesson.is_none() && (s.taught_in.is_none() || s.taught_in == place));
            let joined: Vec<&Sense> = later
                .iter()
                .copied()
                .filter(|s| {
                    schedule
                        .get(&card.id, &sense_review(s))
                        .and_then(|e| e.memory.state)
                        .is_some_and(|st| st.stability >= sense_stability - 1e-4)
                })
                .collect();
            let shown = senses_text(card, &base, &joined);
            let push = |out: &mut Vec<Atom>,
                        name: String,
                        title: String,
                        kind: ReviewKind,
                        (front, back): Sides,
                        after: After,
                        stability: f32,
                        sense: Option<String>,
                        is_joined: bool,
                        places: Vec<(String, Option<String>)>,
                        first: bool| {
                let (question, answer) = (join_parts(&front), join_parts(&back));
                let entry = schedule.get(&card.id, &name);
                out.push(Atom {
                    path: format!("{}#{title}", self.path),
                    title,
                    kind: Kind::Memory,
                    bloom: None,
                    requires: requires.clone(),
                    explainer: None,
                    description: String::new(),
                    question,
                    answer,
                    memory: entry.map(|e| e.memory).unwrap_or_default(),
                    last_score: entry.and_then(|e| e.score),
                    evidence: 0,
                    content: Vec::new(),
                    knowledge: None,
                    confusable: Vec::new(),
                    same_as: Vec::new(),
                    studied: Vec::new(),
                    skipped: None,
                    before: Vec::new(),
                    card: Some(CardRef {
                        deck: self.path.clone(),
                        id: card.id.clone(),
                        review: name,
                        kind,
                        after,
                        stability,
                        after_reached: false,
                        sense,
                        joined: is_joined,
                        front,
                        back,
                        seen: entry.and_then(|e| e.seen),
                        suspended: entry.is_some_and(|e| e.suspended) || schedule.suspended(&card.id),
                        needs_sense: card.needs_sense(),
                        places,
                        taught: Taught::Ungated,
                        siblings: (0, 0),
                        first,
                        order,
                    }),
                });
            };
            for (r, review) in self.reviews.iter().enumerate() {
                // A later review with nothing for a side named on the card (a
                // word with no `pitch`, no meaning yet) isn't made for it, as
                // Anki makes no card from a template side that comes out empty.
                if r > 0
                    && review.kind != ReviewKind::Cloze
                    && [&review.front, &review.back]
                        .iter()
                        .any(|names| !names.is_empty() && !names.iter().any(|n| has_field(card, n, shown.as_deref(), heading_field)))
                {
                    continue;
                }
                let title = if r == 0 { card.heading.clone() } else { format!("{} · {}", card.heading, review.name) };
                let (after, stability) = self.stage(r, lesson_stages);
                // The taught senses stand for a `meaning` field on any review
                // (production's front); the first review's back also lists them.
                let sides = sides(card, review, shown.as_deref(), r == 0, heading_field);
                // Nor one that asks for what it shows (a kana word's reading).
                if r > 0 && review.kind != ReviewKind::Cloze && join_parts(&sides.0).trim() == join_parts(&sides.1).trim() {
                    continue;
                }
                push(
                    &mut out,
                    review.name.clone(),
                    title,
                    review.kind.clone(),
                    sides,
                    after,
                    stability,
                    None,
                    false,
                    places.clone(),
                    r == 0,
                );
            }
            for sense in &later {
                let name = sense_review(sense);
                let title = format!("{} · {name}", card.heading);
                let front = match &sense.example {
                    Some(example) => marked(example, &card.heading),
                    None => format!("**{}**: a new sense", card.heading.trim()),
                };
                let mut sense_places: Vec<(String, Option<String>)> =
                    sense.taught_in.iter().map(|p| (p.clone(), sense.lesson.clone())).collect();
                if sense_places.is_empty() {
                    sense_places = places.clone();
                }
                let is_joined = joined.iter().any(|j| j.key == sense.key);
                // A new sense waits for the word itself to have been reviewed.
                let after = After::Review(self.reviews[0].name.clone());
                push(
                    &mut out,
                    name,
                    title,
                    ReviewKind::Flip,
                    (vec![(String::new(), front)], vec![("meaning".to_owned(), sense.label())]),
                    after,
                    0.,
                    Some(sense.key.clone()),
                    is_joined,
                    sense_places,
                    true,
                );
            }
        }
        out
    }

    /// The rule `stages:` gives review `name`: the deck's, else the lesson's.
    fn stage_rule<'a>(&'a self, name: &str, lesson: &'a [StageRule]) -> Option<&'a StageRule> {
        let kind = self.reviews.iter().find(|r| r.name == name).map(|r| r.kind.id().to_owned());
        let matches =
            |r: &&StageRule| r.review.eq_ignore_ascii_case(name) || kind.as_deref().is_some_and(|k| r.review.eq_ignore_ascii_case(k));
        self.stages.iter().find(matches).or_else(|| lesson.iter().find(matches))
    }

    /// When review `index` of a card starts, and the stability its
    /// `after` review needs: its rule, else the default (the first review
    /// at once; `stroke` after `production`, when there is one; the rest
    /// after the first).
    pub fn stage(&self, index: usize, lesson_stages: &[StageRule]) -> (After, f32) {
        let review = &self.reviews[index];
        if let Some(rule) = self.stage_rule(&review.name, lesson_stages) {
            return (rule.after.clone(), rule.stability);
        }
        if index == 0 {
            return (After::Start, STAGE_STABILITY);
        }
        let stroke = review.name.eq_ignore_ascii_case("stroke") || review.kind.id() == "stroke";
        let production = self.reviews.iter().position(|r| r.name.eq_ignore_ascii_case("production"));
        match production {
            Some(p) if stroke && p != index => (After::Review(self.reviews[p].name.clone()), STAGE_STABILITY),
            _ => (After::Review(self.reviews[0].name.clone()), STAGE_STABILITY),
        }
    }

    /// A card's first look, as Markdown: every field it has (the deck's
    /// `fields` first), its text, and its senses; for a sense taught
    /// later, that sense beside those already known.
    pub fn first_look(&self, card: &Card, sense: Option<&str>) -> String {
        self.first_look_without(card, sense, &[])
    }

    /// [`Self::first_look`] without the fields in `drawn` (lowercase), which
    /// the caller draws its own way (a pack's renderers).
    pub fn first_look_without(&self, card: &Card, sense: Option<&str>, drawn: &[String]) -> String {
        let senses = card.senses();
        if let Some(key) = sense
            && let Some(new) = senses.iter().find(|s| s.key == key)
        {
            let mut out = format!("**New sense:** {}", new.label());
            if let Some(example) = &new.example {
                out.push_str(&format!("\n\n{}", marked(example, &card.heading)));
            }
            let known: Vec<String> = senses.iter().filter(|s| s.key != key).map(Sense::label).collect();
            if !known.is_empty() {
                out.push_str(&format!("\n\n**Already known:** {}", known.join("; ")));
            }
            return out;
        }
        let mut parts: Vec<String> = Vec::new();
        let mut shown: Vec<String> = Vec::new();
        let label = |name: &str| {
            let mut chars = name.chars();
            chars.next().map(|c| c.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default().replace('_', " ")
        };
        let heading = card.heading.trim().to_owned();
        // `block`: a `###` field, kept as its own Markdown (a list stays a list).
        let mut show = |name: &str, value: &str, block: bool, parts: &mut Vec<String>| {
            let key = name.trim().to_lowercase();
            // The heading shows above it: a field that only repeats it is left out;
            // the audio field is a player, drawn by the view (`crate::audio`).
            if HIDDEN.contains(&key.as_str())
                || key == crate::audio::FIELD
                || drawn.contains(&key)
                || shown.contains(&key)
                || value.trim().is_empty()
                || value.trim() == heading
            {
                return;
            }
            shown.push(key);
            if block || value.contains('\n') || value.chars().count() > 60 {
                parts.push(format!("**{}**\n\n{}", label(name.trim()), value.trim()));
            } else {
                parts.push(format!("**{}:** {}", label(name.trim()), value.trim()));
            }
        };
        let is_block = |name: &str| {
            card.fields.iter().any(|(h, _)| h.trim().eq_ignore_ascii_case(name.trim()))
                && !card.properties.iter().any(|(k, _)| k.eq_ignore_ascii_case(name.trim()))
        };
        for name in &self.fields {
            if let Some(value) = card.field(name) {
                show(name, value, is_block(name), &mut parts);
            }
        }
        for (key, value) in &card.properties {
            show(key, unquote(value), false, &mut parts);
        }
        if !card.text.trim().is_empty() {
            parts.push(card.text.trim().to_owned());
        }
        for (heading, text) in &card.fields {
            show(heading, text, true, &mut parts);
        }
        if let Some(text) = senses_text(
            card,
            &senses
                .iter()
                .filter(|s| {
                    s.lesson.is_none()
                        && (s.taught_in.is_none() || s.taught_in.as_deref() == card.taught_in().or(self.taught_in.as_deref()))
                })
                .collect::<Vec<_>>(),
            &[],
        ) {
            parts.push(format!("**Senses**\n\n{text}"));
        }
        parts.join("\n\n")
    }
}

/// A sense's review name.
pub fn sense_review(sense: &Sense) -> String {
    format!("{SENSE_PREFIX}{}", sense.key)
}

/// `text` with `word` in bold where it appears.
fn marked(text: &str, word: &str) -> String {
    let word = word.trim();
    if word.is_empty() || !text.contains(word) || text.contains(&format!("**{word}")) {
        text.trim().to_owned()
    } else {
        text.trim().replacen(word, &format!("**{word}**"), 1)
    }
}

/// The senses a card's first review shows: those taught with it, then
/// those joined since, the newest marked; a card marked *Needs a sense*
/// with none shows its list's gloss. `None`: no senses to show.
fn senses_text(card: &Card, base: &[&Sense], joined: &[&Sense]) -> Option<String> {
    let all: Vec<&Sense> = base.iter().chain(joined.iter()).copied().collect();
    if all.is_empty() {
        return card.needs_sense().then(|| card.field("list_gloss").map(|g| g.trim().to_owned())).flatten();
    }
    if all.len() == 1 && joined.is_empty() {
        return Some(all[0].label());
    }
    let newest = joined.last().map(|s| s.key.clone());
    Some(
        all.iter()
            .enumerate()
            .map(|(i, s)| format!("{}. {}{}", i + 1, s.label(), if Some(&s.key) == newest.as_ref() { " *(new)*" } else { "" }))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// Whether a card's place has been reached ([`CardRef::taught`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taught {
    /// It names no place: it waits for its skill, as before.
    Ungated,
    No,
    /// Taught; its order among the cards taught (the place's page,
    /// section or time).
    Yes(u32),
}

/// Which deck, card and review a memory atom is, and its state beyond FSRS.
#[derive(Clone, Debug, PartialEq)]
pub struct CardRef {
    /// The deck note's vault path.
    pub deck: String,
    pub id: String,
    pub review: String,
    pub kind: ReviewKind,
    /// When it starts (its stage), and the stability `after` needs.
    pub after: After,
    pub stability: f32,
    /// `after` is a place, and it is reached (`Library::refresh_taught`).
    pub after_reached: bool,
    /// A sense's own review: the sense's key.
    pub sense: Option<String>,
    /// A sense's review whose sense has joined the first review: no longer reviewed on its own.
    pub joined: bool,
    /// Its front and back as the fields drawn on each ([`Sides`]); the
    /// atom's question and answer are their text joined.
    pub front: Vec<(String, String)>,
    pub back: Vec<(String, String)>,
    /// Its first look (`seen=`).
    pub seen: Option<DateTime<Utc>>,
    pub suspended: bool,
    pub needs_sense: bool,
    /// Where it is taught: each place, with the lesson (note path) that
    /// teaches it there when not its deck's own.
    pub places: Vec<(String, Option<String>)>,
    /// Whether it is taught (`Library::refresh_taught`).
    pub taught: Taught,
    /// Its card's reviews in the lesson's atoms (`start..end`).
    pub siblings: (usize, usize),
    /// It starts the card (its first review, or a sense's): a first look shows before it.
    pub first: bool,
    /// The card's place in its deck.
    pub order: usize,
}

impl CardRef {
    /// It waits for a place (`taught_in`), not a skill.
    pub fn gated(&self) -> bool {
        self.taught != Taught::Ungated
    }
}

/// The note a memory atom's path is in: a card's deck, else the path.
pub fn note_of(path: &str) -> &str {
    match path.find(".md#") {
        Some(at) => &path[..at + 3],
        None => path,
    }
}

/// A review's front and back for a card, as Markdown. `senses`: what the
/// card's senses are on its first review's back, in place of a `senses`
/// or `meaning` field (added at the end when the back names neither).
/// A review's front and back, each as the fields drawn on it in order:
/// (field name, its text). The name is empty for text that is no field (a
/// card's heading or text standing in, a cloze); a renderer draws a named
/// field its own way (a pack's furigana, its pitch graph).
pub type Sides = (Vec<(String, String)>, Vec<(String, String)>);

/// The parts' text as one Markdown string. The `audio` field is left out:
/// it is a clip to play (`crate::audio`), not text to read or type.
pub fn join_parts(parts: &[(String, String)]) -> String {
    parts.iter().filter(|(f, _)| !crate::audio::is_field(f)).map(|(_, t)| t.as_str()).collect::<Vec<_>>().join("\n\n")
}

fn is_senses(n: &str) -> bool {
    matches!(n.trim().to_lowercase().as_str(), "senses" | "meaning" | "meanings")
}

/// Whether a card has something for the field `name`: the heading stands
/// for `word` and for the deck's first field (Anki's first field, the one a
/// list's heading column fills), which a kind can draw from the heading.
fn has_field(card: &Card, name: &str, senses: Option<&str>, heading_field: Option<&str>) -> bool {
    let is_heading = name.trim().eq_ignore_ascii_case("word") || heading_field.is_some_and(|f| f.trim().eq_ignore_ascii_case(name.trim()));
    (is_senses(name) && senses.is_some()) || card.field(name).is_some() || (is_heading && !card.heading.trim().is_empty())
}

fn sides(card: &Card, review: &Review, senses: Option<&str>, list_senses: bool, heading_field: Option<&str>) -> Sides {
    let is_heading =
        |n: &str| n.trim().eq_ignore_ascii_case("word") || heading_field.is_some_and(|f| f.trim().eq_ignore_ascii_case(n.trim()));
    let parts = |names: &[String]| -> Vec<(String, String)> {
        names
            .iter()
            .filter_map(|n| {
                if is_senses(n) && senses.is_some() {
                    senses.map(|s| (n.trim().to_lowercase(), s.to_owned()))
                } else {
                    // `word` (or the heading's field) is the heading when the card has no such field.
                    card.field(n)
                        .map(str::to_owned)
                        .or_else(|| is_heading(n).then(|| card.heading.clone()).filter(|h| !h.trim().is_empty()))
                        .map(|v| (n.trim().to_lowercase(), v.trim().to_owned()))
                }
            })
            .collect()
    };
    let senses_extra = senses.filter(|_| list_senses && !review.back.iter().any(|n| is_senses(n)));
    match review.kind {
        ReviewKind::Cloze => {
            let text = join_parts(&parts(&review.front));
            let text = if text.is_empty() { card.text.trim().to_owned() } else { text };
            let extra = join_parts(&parts(&review.back));
            let shown = cloze(&text, true);
            let back = if extra.is_empty() { shown } else { format!("{shown}\n\n{extra}") };
            (vec![(String::new(), cloze(&text, false))], vec![(String::new(), back)])
        }
        _ => {
            let mut front = parts(&review.front);
            let mut back = parts(&review.back);
            if front.is_empty() {
                front.push(("word".to_owned(), card.heading.trim().to_owned()));
            }
            if back.is_empty() && !card.text.trim().is_empty() {
                back.push((String::new(), card.text.trim().to_owned()));
            }
            if let Some(senses) = senses_extra
                && !join_parts(&back).contains(senses)
            {
                back.push(("meaning".to_owned(), senses.to_owned()));
            }
            (front, back)
        }
    }
}

/// `text` with Anki's cloze gaps (`{{c1::answer}}`, `{{c1::answer::hint}}`)
/// hidden (`[…]`, or `[hint]`) or shown in bold.
pub fn cloze(text: &str, shown: bool) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{c") {
        let Some(end) = rest[start..].find("}}") else { break };
        let inner = &rest[start + 2..start + end];
        let Some((tag, content)) = inner.split_once("::") else {
            out.push_str(&rest[..start + end + 2]);
            rest = &rest[start + end + 2..];
            continue;
        };
        if !tag.trim_start_matches('c').chars().all(|c| c.is_ascii_digit()) {
            out.push_str(&rest[..start + end + 2]);
            rest = &rest[start + end + 2..];
            continue;
        }
        let (answer, hint) = content.split_once("::").map_or((content, None), |(a, h)| (a, Some(h)));
        out.push_str(&rest[..start]);
        if shown {
            out.push_str(&format!("**{}**", answer.trim()));
        } else {
            out.push_str(&format!("[{}]", hint.map(str::trim).filter(|h| !h.is_empty()).unwrap_or("…")));
        }
        rest = &rest[start + end + 2..];
    }
    out.push_str(rest);
    out
}

/// A property value as a list: `[a, b]`, `a, b` or one value. Commas
/// inside quotes or a wiki link (`"[[Use Counter, defaultdict]]"`) don't
/// split it; `[[link]]` alone is one value.
fn list_value(raw: &str) -> Vec<String> {
    let raw = raw.trim();
    let inner = if raw.starts_with('[') && !raw.starts_with("[[") {
        raw.strip_prefix('[').and_then(|r| r.strip_suffix(']')).unwrap_or(raw)
    } else {
        raw
    };
    let mut items = Vec::new();
    let mut current = String::new();
    let (mut quote, mut depth) = (None::<char>, 0usize);
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            if c == q {
                quote = None
            } else {
                current.push(c)
            }
            continue;
        }
        match c {
            '"' | '\'' if current.trim().is_empty() => {
                current.clear();
                quote = Some(c);
            }
            '[' if chars.peek() == Some(&'[') => {
                chars.next();
                depth += 1;
                current.push_str("[[");
            }
            ']' if depth > 0 && chars.peek() == Some(&']') => {
                chars.next();
                depth -= 1;
                current.push_str("]]");
            }
            ',' if depth == 0 => items.push(std::mem::take(&mut current)),
            _ => current.push(c),
        }
    }
    items.push(current);
    items.into_iter().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect()
}

/// A property's value without the quotes around it, when it is one quoted
/// string (`"[[Book.pdf#page=3]]"`; not `"a", "b"`).
fn unquote(text: &str) -> &str {
    let t = text.trim();
    let (double, single) = (t.starts_with('"') && t.ends_with('"'), t.starts_with('\'') && t.ends_with('\''));
    if t.len() < 2 || !(double || single) {
        return t;
    }
    let inner = &t[1..t.len() - 1];
    let one = match (double, single) {
        (true, _) => {
            let mut escaped = false;
            inner.chars().all(|c| {
                let ok = escaped || c != '"';
                escaped = !escaped && c == '\\';
                ok
            })
        }
        (_, true) => !inner.replace("''", "").contains('\''),
        _ => false,
    };
    if one { inner } else { t }
}

/// A card property's value as a deck writes it: a wiki link (`taught_in`,
/// `audio`) or text that is itself in quotes is quoted, as YAML would need;
/// anything else (`たべる`, a flow list `[verb]`) as it is.
pub fn property_value(text: &str) -> String {
    let t = text.trim();
    let link = t.starts_with("[[") && t.ends_with("]]") && !t[2..t.len() - 2].contains("]]");
    let quoted = t.len() >= 2 && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')));
    if link || quoted { json_string(t) } else { t.to_owned() }
}

/// A field name in a review's `front` or `back` flow list: plain, else quoted.
fn list_item(name: &str) -> String {
    let plain = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ' ')) && name.trim() == name;
    if plain { name.to_owned() } else { json_string(name) }
}

/// A review's `front` or `back`: a YAML flow list (`[reading, meaning]`).
fn side_list(names: &[String]) -> String {
    format!("[{}]", names.iter().map(|n| list_item(n)).collect::<Vec<_>>().join(", "))
}

/// The `reviews:` block (for `props::set_raw`, after the key) as a new deck
/// writes it: each review's `name`, its `kind` unless flip, then `front` and
/// `back` as flow lists, never quoted strings (`front: [word]`).
pub fn reviews_yaml(reviews: &[Review]) -> String {
    let mut out = String::new();
    for review in reviews {
        out.push_str(&format!("\n  - name: {}", list_item(&review.name)));
        if review.kind != ReviewKind::Flip {
            out.push_str(&format!("\n    kind: {}", list_item(review.kind.id())));
        }
        out.push_str(&format!("\n    front: {}\n    back: {}", side_list(&review.front), side_list(&review.back)));
    }
    out
}

/// A `key: value` property line: a lowercase key of letters, digits, `_`
/// and `-`.
fn property_line(line: &str) -> Option<(String, String)> {
    let (key, value) = line.split_once(':')?;
    let key = key.trim_end();
    let ok = !key.is_empty()
        && key.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    (ok && (value.is_empty() || value.starts_with(' '))).then(|| (key.to_owned(), value.trim().to_owned()))
}

/// The cards of a deck's body. A `## [[…]]` heading (a reference to a card
/// elsewhere) isn't a card of this deck.
fn cards_of(body: &str) -> Vec<Card> {
    sections_of(body).into_iter().filter(|(r, _)| !r).map(|(_, c)| c).collect()
}

/// A deck body's `##` sections, each a card or a reference (true) to one
/// elsewhere, whose `id` is the link's target. A property with no value on
/// its line takes the indented lines under it (`senses:` as a list).
fn sections_of(body: &str) -> Vec<(bool, Card)> {
    let mut cards: Vec<(bool, Card)> = Vec::new();
    // Per card: still reading its properties; in a field.
    let (mut in_props, mut field, mut fence) = (false, false, false);
    for line in body.lines() {
        let toggles = line.trim_start().starts_with("```");
        if !fence && let Some(heading) = line.strip_prefix("## ") {
            let heading = heading.trim();
            let reference = heading.starts_with("[[");
            let id = if reference { link_target(heading).split('#').next().unwrap_or("").trim().to_owned() } else { String::new() };
            cards.push((reference, Card { heading: heading.to_owned(), id, ..Default::default() }));
            (in_props, field) = (true, false);
            continue;
        }
        if toggles {
            fence = !fence;
        }
        let Some((reference, card)) = cards.last_mut() else { continue };
        if !fence && let Some(heading) = line.strip_prefix("### ") {
            card.fields.push((heading.trim().to_owned(), String::new()));
            (in_props, field) = (false, true);
            continue;
        }
        if in_props && !fence {
            if line.trim().is_empty() && card.properties.is_empty() && (card.id.is_empty() || *reference) {
                continue;
            }
            // An indented line under a property with no value of its own on its line.
            if (line.starts_with(' ') || line.starts_with('\t'))
                && !line.trim().is_empty()
                && let Some((_, value)) = card.properties.last_mut()
                && (value.is_empty() || value.starts_with('\n'))
            {
                value.push('\n');
                value.push_str(line.trim_end());
                continue;
            }
            if let Some((key, value)) = property_line(line) {
                if key == "id" && !*reference {
                    card.id = unquote(&value).to_owned()
                } else if key != "id" {
                    card.properties.push((key, value))
                }
                continue;
            }
            in_props = false;
        }
        let into = if field { &mut card.fields.last_mut().expect("a field").1 } else { &mut card.text };
        into.push_str(line);
        into.push('\n');
    }
    let mut taken: Vec<String> = cards.iter().filter(|(r, _)| !r).map(|(_, c)| c.id.clone()).filter(|i| !i.is_empty()).collect();
    for (reference, card) in &mut cards {
        card.text = card.text.trim().to_owned();
        for (_, text) in &mut card.fields {
            *text = text.trim().to_owned();
        }
        if card.id.is_empty() && !*reference {
            card.id = unique_id(&card.heading, &taken);
            taken.push(card.id.clone());
        }
    }
    cards
}

/// An id made from a heading: letters and digits (any script) kept,
/// lowercased, the rest as single dashes.
pub fn slug(heading: &str) -> String {
    let mut out = String::new();
    for c in heading.trim().chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_owned();
    if out.is_empty() { "card".into() } else { out }
}

/// [`slug`], numbered (`-2`, `-3`, …) past the ids `taken`.
pub fn unique_id(heading: &str, taken: &[String]) -> String {
    let base = slug(heading);
    if !taken.contains(&base) {
        return base;
    }
    (2..).map(|n| format!("{base}-{n}")).find(|id| !taken.contains(id)).expect("an unused id")
}

/// A new deck note, with no cards.
pub fn new_note(lesson: &str, requires: &[String], fields: &[String], reviews: &[Review]) -> String {
    let requires = requires.iter().map(|r| json_string(&link(r))).collect::<Vec<_>>().join(", ");
    let mut out = format!("---\ntype: {TYPE}\nlesson: {}\nrequires: [{requires}]\n", json_string(&link(lesson)));
    if !fields.is_empty() {
        out.push_str(&format!("fields: [{}]\n", fields.join(", ")));
    }
    let declared: Vec<&Review> = reviews.iter().filter(|r| **r != Review::default_review()).collect();
    if !declared.is_empty() {
        out.push_str(&format!("reviews:{}\n", reviews_yaml(reviews)));
    }
    out.push_str("---\n");
    out
}

/// A deck note's card sections: each one's byte range and id.
fn card_sections(content: &str) -> Vec<(usize, usize, String)> {
    let start_body = content.len() - body(content).len();
    let mut sections: Vec<(usize, usize, bool)> = Vec::new();
    let mut offset = 0;
    let mut fence = false;
    for line in content.split_inclusive('\n') {
        let at = offset;
        offset += line.len();
        if at < start_body {
            continue;
        }
        if !fence && line.starts_with("## ") {
            if let Some(last) = sections.last_mut() {
                last.1 = at;
            }
            sections.push((at, content.len(), line[3..].trim_start().starts_with("[[")));
        }
        if line.trim_start().starts_with("```") {
            fence = !fence;
        }
    }
    let ids = cards_of(&content[start_body..]).into_iter().map(|c| c.id);
    sections.into_iter().filter(|(_, _, reference)| !reference).zip(ids).map(|((start, end, _), id)| (start, end, id)).collect()
}

/// `content` (a deck note) with `card` written: its section replaced where
/// one has its id, else added at the end.
pub fn with_card(content: &str, card: &Card) -> String {
    let section = card.section();
    match card_sections(content).into_iter().find(|(_, _, id)| *id == card.id) {
        // The blank line after it kept as it was (none at the note's end stays none).
        Some((start, end, _)) => {
            format!("{}{section}{}{}", &content[..start], if content[start..end].ends_with("\n\n") { "\n" } else { "" }, &content[end..])
        }
        None => format!("{}\n\n{section}", content.trim_end()),
    }
}

/// A `senses:` value as a deck writes it: one flow map a line, under the key.
pub fn senses_value(senses: &[Sense]) -> String {
    let quote = |v: &str| if v.parse::<f64>().is_ok() { v.to_owned() } else { json_string(v) };
    senses
        .iter()
        .map(|s| {
            let mut pairs = vec![format!("sense: {}", quote(&s.key))];
            if !s.gloss.is_empty() {
                pairs.push(format!("gloss: {}", json_string(&s.gloss)));
            }
            if let Some(example) = &s.example {
                pairs.push(format!("example: {}", json_string(example)));
            }
            if let Some(place) = &s.taught_in {
                pairs.push(format!("taught_in: {}", json_string(place)));
            }
            format!("\n  - {{ {} }}", pairs.join(", "))
        })
        .collect()
}

/// `content` (a deck note) with a reference to card `id` elsewhere
/// (`## [[id]]`) and its properties (`taught_in`, `senses`): its section
/// replaced, or added at the end.
pub fn with_reference(content: &str, id: &str, properties: &[(String, String)]) -> String {
    let card = Card { id: id.to_owned(), heading: format!("[[{id}]]"), properties: properties.to_vec(), ..Default::default() };
    // A reference's section: its heading and properties, no `id` line.
    let section: String = card.section().lines().filter(|l| !l.starts_with("id: ")).map(|l| format!("{l}\n")).collect();
    let start_body = content.len() - body(content).len();
    let mut offset = 0;
    let (mut found, mut fence) = (None::<(usize, usize)>, false);
    for line in content.split_inclusive('\n') {
        let at = offset;
        offset += line.len();
        if at < start_body {
            continue;
        }
        if !fence && line.starts_with("## ") {
            if let Some((s, e)) = found.as_mut()
                && *e == content.len()
                && *s != at
            {
                *e = at;
            }
            if found.is_none()
                && line[3..].trim_start().starts_with("[[")
                && link_target(line[3..].trim()).split('#').next().unwrap_or("").trim() == id
            {
                found = Some((at, content.len()));
            }
        }
        if line.trim_start().starts_with("```") {
            fence = !fence;
        }
    }
    match found {
        Some((start, end)) => format!("{}{section}\n{}", &content[..start], &content[end..]),
        None => format!("{}\n\n{section}", content.trim_end()),
    }
}

/// `content` (a deck note) without the card `id`, if it has it.
pub fn without_card(content: &str, id: &str) -> Option<String> {
    let (start, end, _) = card_sections(content).into_iter().find(|(_, _, i)| i == id)?;
    Some(format!("{}{}", &content[..start], &content[end..]))
}

/// One review's schedule: its memory and its last result (0 to 1), its
/// first look (`seen`) and whether its card is suspended.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Entry {
    pub memory: Memory,
    pub score: Option<f32>,
    pub seen: Option<DateTime<Utc>>,
    pub suspended: bool,
}

/// A deck's schedule note, read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Schedule {
    entries: HashMap<(String, String), Entry>,
    /// Cards with a line marked `suspended=yes`.
    suspended: std::collections::HashSet<String>,
}

impl Schedule {
    pub fn parse(content: &str) -> Schedule {
        let mut out = Schedule::default();
        for (id, review, entry) in body(content).lines().filter_map(parse_line) {
            if entry.suspended {
                out.suspended.insert(id.clone());
            }
            out.entries.insert((id, review), entry);
        }
        out
    }

    pub fn get(&self, id: &str, review: &str) -> Option<&Entry> {
        self.entries.get(&(id.to_owned(), review.to_owned()))
    }

    /// Whether card `id` is suspended (any of its lines says so).
    pub fn suspended(&self, id: &str) -> bool {
        self.suspended.contains(id)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// `Deck.md` → `Deck.schedule.md`.
pub fn schedule_path(deck: &str) -> String {
    format!("{}.schedule.md", deck.trim_end_matches(".md"))
}

/// Whether a note is a schedule note.
pub fn is_schedule(content: &str) -> bool {
    Props::read(content).text("type") == Some(SCHEDULE_TYPE)
}

/// A new schedule note for the deck named `deck`.
pub fn new_schedule(deck: &str) -> String {
    format!(
        "---\ntype: {SCHEDULE_TYPE}\ndeck: {}\n---\nWritten by Learn after each review: one line per card and review.\n\n",
        json_string(&link(deck))
    )
}

/// A review's line in a schedule note.
pub fn line(id: &str, review: &str, entry: &Entry) -> String {
    let round = |n: f32| ((f64::from(n) * 10000.).round() / 10000.).to_string();
    let time = |t: Option<DateTime<Utc>>| t.map_or("-".to_owned(), |t| t.to_rfc3339_opts(SecondsFormat::Secs, true));
    let (s, d, sf) = match entry.memory.state {
        Some(state) => (round(state.stability), round(state.difficulty), round(state.stability_fast)),
        None => ("-".into(), "-".into(), "-".into()),
    };
    let mut out = format!(
        "- {id} · {review} · s={s} d={d} sf={sf} last={} due={} reps={} lapses={}",
        time(entry.memory.last_review),
        time(entry.memory.due),
        entry.memory.reps,
        entry.memory.lapses
    );
    if let Some(score) = entry.score {
        out.push_str(&format!(" score={}", (f64::from(score.clamp(0., 1.)) * 1000.).round() / 1000.));
    }
    if let Some(seen) = entry.seen {
        out.push_str(&format!(" seen={}", time(Some(seen))));
    }
    if entry.suspended {
        out.push_str(" suspended=yes");
    }
    out
}

fn parse_line(line: &str) -> Option<(String, String, Entry)> {
    let rest = line.trim().strip_prefix("- ")?;
    let mut parts = rest.splitn(3, " · ");
    let (id, review, values) = (parts.next()?.trim(), parts.next()?.trim(), parts.next()?);
    let mut map: HashMap<&str, &str> = HashMap::new();
    for pair in values.split_whitespace() {
        if let Some((k, v)) = pair.split_once('=') {
            map.insert(k, v);
        }
    }
    let number = |k: &str| map.get(k).and_then(|v| v.parse::<f64>().ok()).filter(|n| n.is_finite());
    let time = |k: &str| map.get(k).and_then(|v| DateTime::parse_from_rfc3339(v).ok()).map(|t| t.with_timezone(&Utc));
    let state = match (number("s"), number("d")) {
        (Some(s), Some(d)) if s > 0. => {
            Some(MemoryState { stability: s as f32, difficulty: d as f32, stability_fast: number("sf").unwrap_or(s) as f32 })
        }
        _ => None,
    };
    let memory = Memory {
        state,
        last_review: time("last"),
        due: time("due"),
        reps: number("reps").unwrap_or(0.).max(0.) as u32,
        lapses: number("lapses").unwrap_or(0.).max(0.) as u32,
    };
    let suspended = map.get("suspended").is_some_and(|v| matches!(*v, "yes" | "true" | "1"));
    Some((
        id.to_owned(),
        review.to_owned(),
        Entry { memory, score: number("score").map(|s| s.clamp(0., 1.) as f32), seen: time("seen"), suspended },
    ))
}

/// `content` (a schedule note, or none yet for the deck named `deck`) with
/// the line for `id`'s `review` replaced, or added.
pub fn with_entry(content: Option<&str>, deck: &str, id: &str, review: &str, entry: &Entry) -> String {
    let content = content.map(str::to_owned).unwrap_or_else(|| new_schedule(deck));
    let new = line(id, review, entry);
    let mut found = false;
    let mut out: Vec<String> = content
        .lines()
        .map(|l| match parse_line(l) {
            Some((i, r, _)) if i == id && r == review && !found => {
                found = true;
                new.clone()
            }
            _ => l.to_owned(),
        })
        .collect();
    if !found {
        while out.last().is_some_and(|l| l.trim().is_empty()) {
            out.pop();
        }
        out.push(new);
    }
    let mut text = out.join("\n");
    text.push('\n');
    text
}

/// `content` (a schedule note) without any line of card `id`.
pub fn without_card_lines(content: &str, id: &str) -> String {
    let mut out: Vec<&str> = content.lines().filter(|l| parse_line(l).is_none_or(|(i, _, _)| i != id)).collect();
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    format!("{}\n", out.join("\n"))
}

/// Card `id`'s lines in `content` (a schedule note), as written.
pub fn card_lines(content: &str, id: &str) -> Vec<String> {
    content.lines().filter(|l| parse_line(l).is_some_and(|(i, _, _)| i == id)).map(str::to_owned).collect()
}

/// `content` (a schedule note, or none yet for the deck named `deck`) with
/// card `id` suspended or not: each of `reviews` gets the flag, a review
/// not yet started a line of its own.
pub fn with_suspended(content: Option<&str>, deck: &str, id: &str, reviews: &[String], suspended: bool) -> String {
    let mut text = content.map(str::to_owned).unwrap_or_else(|| new_schedule(deck));
    let schedule = Schedule::parse(&text);
    for review in reviews {
        let mut entry = schedule.get(id, review).copied().unwrap_or_default();
        entry.suspended = suspended;
        text = with_entry(Some(&text), deck, id, review, &entry);
    }
    text
}

/// A lesson's memory atoms moved into decks: the notes to write, the
/// notes to move aside, and what came of each memory.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Migration {
    /// Deck and schedule notes, vault-relative, with their text.
    pub writes: Vec<(String, String)>,
    /// Memory notes to move: from, to (the lesson's `Archive/Memory`).
    pub moves: Vec<(String, String)>,
    /// Each deck written: its path and how many cards it has.
    pub decks: Vec<(String, usize)>,
}

/// The migration of a lesson's memory atoms (their own notes) into decks
/// (docs/learn-language-courses.md, section 1): one deck per unit of the
/// lesson's outline, `Unit <n> memories` (`Memories` for those outside
/// any unit), each memory a card with its title as its heading (so links
/// and `sequence` by name still find it), its own `requires`, its question
/// and answer as fields, and its FSRS memory and last result in the deck's
/// schedule note. Decks already there gain the cards.
///
/// `read` gives a note's current text by vault path (an existing deck or
/// schedule note).
pub fn migration(data: &crate::library::LessonData, read: &dyn Fn(&str) -> Option<String>) -> Migration {
    let folder = data.lesson.folder.trim_end_matches('/');
    let decks_folder = crate::atoms_folder(folder, FOLDER);
    let outline = data.outline();
    let unit_of = |i: usize| outline.iter().position(|u| u.contains(&crate::library::Entry::Atom(i)));
    // Memories in their own notes, grouped by the deck they go to.
    let mut groups: Vec<(String, Vec<String>, Vec<&Atom>)> = Vec::new();
    for (i, atom) in data.atoms.iter().enumerate().filter(|(_, a)| a.kind == Kind::Memory && a.card.is_none()) {
        let title = match unit_of(i) {
            Some(u) if outline.len() > 1 => format!("Unit {} memories", u + 1),
            _ => "Memories".to_owned(),
        };
        match groups.iter_mut().find(|(t, _, _)| *t == title) {
            Some((_, _, atoms)) => atoms.push(atom),
            None => groups.push((title, Vec::new(), vec![atom])),
        }
    }
    groups
        .sort_by_key(|(t, _, _)| (t == "Memories", t.trim_start_matches("Unit ").split(' ').next().and_then(|n| n.parse::<usize>().ok())));
    let mut out = Migration::default();
    for (title, requires, atoms) in groups {
        let path = format!("{decks_folder}/{title}.md");
        let existing = data.decks.iter().find(|d| d.path == path);
        let mut deck_text = existing.and_then(|_| read(&path)).unwrap_or_else(|| new_note(&data.lesson.title, &requires, &[], &[]));
        let mut taken: Vec<String> = existing.map(|d| d.cards.iter().map(|c| c.id.clone()).collect()).unwrap_or_default();
        let mut schedule: Option<String> = existing.and_then(|_| read(&schedule_path(&path)));
        for atom in &atoms {
            let id = unique_id(&atom.title, &taken);
            taken.push(id.clone());
            let mut properties = Vec::new();
            if atom.requires != requires {
                properties.push((
                    "requires".to_owned(),
                    format!("[{}]", atom.requires.iter().map(|r| json_string(&link(r))).collect::<Vec<_>>().join(", ")),
                ));
            }
            let mut fields = vec![("Question".to_owned(), atom.question.clone())];
            fields.push(("Answer".to_owned(), atom.answer.clone()));
            let card = Card {
                id: id.clone(),
                heading: atom.title.clone(),
                properties,
                text: atom.description.clone(),
                fields,
                ..Default::default()
            };
            deck_text = with_card(&deck_text, &card);
            if !atom.memory.is_new() || atom.last_score.is_some() {
                schedule = Some(with_entry(
                    schedule.as_deref(),
                    &title,
                    &id,
                    DEFAULT_REVIEW,
                    &Entry { memory: atom.memory, score: atom.last_score, ..Default::default() },
                ));
            }
            let name = atom.path.rsplit('/').next().unwrap_or(&atom.path);
            out.moves.push((atom.path.clone(), format!("{folder}/{}/Memory/{name}", crate::library::ARCHIVE)));
        }
        out.decks.push((path.clone(), taken.len()));
        out.writes.push((path.clone(), deck_text));
        if let Some(schedule) = schedule {
            out.writes.push((schedule_path(&path), schedule));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::{Rating, Scheduler};

    const DECK: &str = "---\ntype: memory-deck\nlesson: \"[[Tobira]]\"\nrequires: [\"[[Greetings]]\"]\nfields: [word, reading, meaning]\nreviews:\n  - name: recognition\n    front: word\n    back: [reading, meaning]\n  - name: production\n    kind: type\n    front: meaning\n    back: [word]\n---\n\n## 食べる\nid: jmdict-1358280\nword: 食べる\nreading: たべる\ntags: [verb]\n\nOften confused with 飲む.\n\n### Meaning\nto eat\n\n```\n## not a card\n```\n\n## [[jmdict-1]]\n\n## 図書館\nword: 図書館\nreading: としょかん\n\n### Meaning\nlibrary\n";

    #[test]
    fn cards_read_with_properties_text_and_fields() {
        let deck = Deck::parse("Learning/T/Atoms/Decks/L3.md", DECK).unwrap();
        assert_eq!(deck.title, "L3");
        assert_eq!(deck.requires, vec!["Greetings"]);
        assert_eq!(deck.reviews.len(), 2);
        assert_eq!(deck.reviews[1].kind, ReviewKind::Type);
        assert_eq!(deck.cards.len(), 2, "a reference isn't a card of this deck");
        let taberu = &deck.cards[0];
        assert_eq!(taberu.id, "jmdict-1358280");
        assert_eq!(taberu.field("Reading"), Some("たべる"));
        assert_eq!(taberu.field("meaning"), Some("to eat\n\n```\n## not a card\n```"));
        assert_eq!(taberu.text, "Often confused with 飲む.");
        assert_eq!(deck.cards[1].id, "図書館", "an id from the heading");
    }

    #[test]
    fn each_review_is_a_memory_atom() {
        let deck = Deck::parse("Learning/T/Atoms/Decks/L3.md", DECK).unwrap();
        let atoms = deck.atoms(&Schedule::default(), &[]);
        assert_eq!(atoms.len(), 4);
        assert_eq!(atoms[0].title, "食べる");
        assert_eq!(atoms[1].title, "食べる · production");
        assert_eq!(atoms[0].path, "Learning/T/Atoms/Decks/L3.md#食べる");
        assert_eq!(note_of(&atoms[1].path), "Learning/T/Atoms/Decks/L3.md");
        assert_eq!(atoms[0].question, "食べる");
        assert_eq!(atoms[0].answer, "たべる\n\nto eat\n\n```\n## not a card\n```");
        assert_eq!(atoms[3].question, "library");
        assert_eq!(atoms[3].requires, vec!["Greetings"]);
        assert!(atoms[0].memory.is_new());
    }

    #[test]
    fn production_asks_the_senses_and_an_empty_review_isnt_made() {
        let text = "---\ntype: memory-deck\nlesson: \"[[T]]\"\ntaught_in: \"[[B.pdf#page=3]]\"\nreviews:\n  - { name: recognition, front: [word], back: [reading, meaning, pitch] }\n  - { name: production, front: [meaning], back: [word, reading] }\n  - { name: pitch, kind: pitch, front: [word], back: [pitch] }\n  - { name: reading, kind: reading, front: [word], back: [reading] }\n---\n\n## 食べる\nid: jmdict-1358280\nreading: たべる\npitch: 2\nsenses:\n  - { sense: 0, gloss: \"to eat\" }\n\n## ラーメン\nid: ramen\nreading: ラーメン\nsenses:\n  - { sense: 0, gloss: \"ramen\" }\n\n## 〜号\nreading: ごう\nneeds_sense: true\n";
        let deck = Deck::parse("Learning/T/Atoms/Decks/D.md", text).unwrap();
        let atoms = deck.atoms(&Schedule::default(), &[]);
        let titles: Vec<&str> = atoms.iter().map(|a| a.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "食べる",
                "食べる · production",
                "食べる · pitch",
                "食べる · reading",
                "ラーメン",
                "ラーメン · production",
                "〜号",
                "〜号 · reading"
            ],
            "no pitch review without a pitch, no production without a meaning, no reading of a word written as it reads"
        );
        assert_eq!(atoms[1].question, "to eat", "production's front is the taught senses, not the word");
        assert_eq!(atoms[1].answer, "食べる\n\nたべる", "`word` on a side is the heading");
        assert_eq!(atoms[2].answer, "2", "a later review's back isn't given the senses");
    }

    #[test]
    fn a_deck_with_no_reviews_has_recall() {
        let text = "---\ntype: memory-deck\nlesson: \"[[L]]\"\n---\n## Derivative of sin\nid: derivative-of-sin\nrequires: [\"[[Derivatives]]\"]\n\n### Question\nd/dx sin x?\n\n### Answer\ncos x\n\n## Plain card\n\nIts text is the back.\n";
        let deck = Deck::parse("Learning/L/Atoms/Decks/D.md", text).unwrap();
        let atoms = deck.atoms(&Schedule::default(), &[]);
        assert_eq!((atoms[0].question.as_str(), atoms[0].answer.as_str()), ("d/dx sin x?", "cos x"));
        assert_eq!(atoms[0].requires, vec!["Derivatives"], "a card's own requires");
        assert_eq!((atoms[1].question.as_str(), atoms[1].answer.as_str()), ("Plain card", "Its text is the back."));
    }

    #[test]
    fn cloze_hides_and_shows_gaps() {
        assert_eq!(cloze("{{c1::Paris}} is in {{c2::France::country}}.", false), "[…] is in [country].");
        assert_eq!(cloze("{{c1::Paris}} is in {{c2::France::country}}.", true), "**Paris** is in **France**.");
        assert_eq!(cloze("no {{gaps}} here", false), "no {{gaps}} here");
    }

    #[test]
    fn a_written_card_reads_back_and_replaces_its_section() {
        let deck = Deck::parse("D.md", DECK).unwrap();
        let mut card = deck.cards[1].clone();
        card.fields[0].1 = "library; a public library".into();
        let text = with_card(DECK, &card);
        let again = Deck::parse("D.md", &text).unwrap();
        assert_eq!(again.cards.len(), 2);
        assert_eq!(again.cards[1].field("meaning"), Some("library; a public library"));
        assert_eq!(again.cards[0], deck.cards[0], "other cards untouched");
        let new = Card {
            id: "kaku".into(),
            heading: "書く".into(),
            properties: vec![("word".into(), "書く".into())],
            text: String::new(),
            fields: vec![("Meaning".into(), "to write".into())],
            ..Default::default()
        };
        let text = with_card(&text, &new);
        let again = Deck::parse("D.md", &text).unwrap();
        assert_eq!(again.cards.len(), 3);
        assert_eq!(again.cards[2], new);
        let text = without_card(&text, "jmdict-1358280").unwrap();
        let again = Deck::parse("D.md", &text).unwrap();
        assert_eq!(again.cards.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), vec!["図書館", "kaku"]);
        assert!(text.contains("## [[jmdict-1]]"), "references stay");
        assert_eq!(without_card(&text, "missing"), None);
    }

    /// A deck as write_deck finds it: reviews as flow lists, cards' places and
    /// clips quoted wiki links, one older card's place unquoted.
    const WRITTEN: &str = "---\ntype: memory-deck\nlesson: \"[[Tobira]]\"\nfields: [reading, audio]\nreviews:\n  - name: recognition\n    front: [word]\n    back: [reading, meaning, audio]\n  - name: pitch\n    kind: pitch\n    front: [word]\n    back: [pitch, audio]\n---\n\n## アニメ\nid: anime\nreading: アニメ\ntaught_in: \"[[Book.pdf#page=34]]\"\nsenses:\n  - { sense: 0, gloss: \"anime; animation\" }\naudio: \"[[Audio/アニメ.mp3]]\"\n\n## 一\nid: ichi\nreading: いち\ntaught_in: [[Book.pdf#page=34]]\n\n";

    #[test]
    fn reviews_stay_flow_lists_and_places_stay_quoted_when_written_back() {
        let deck = Deck::parse("D.md", WRITTEN).unwrap();
        // write_deck given `reviews`: the block replaced, its sides flow lists (were `front: "[word]"`).
        let yaml = reviews_yaml(&deck.reviews);
        let text = crate::props::set_raw(WRITTEN, "reviews", &yaml).unwrap();
        assert_eq!(text, WRITTEN, "the same reviews write back as they were");
        assert!(!yaml.contains("\"["), "{yaml}");
        // Each card written back as it was read: nothing changes form.
        for card in &deck.cards {
            assert_eq!(with_card(WRITTEN, card), WRITTEN, "{}", card.id);
        }
        // The last card, at the note's end with no blank line after it, stays so.
        let tight = WRITTEN.trim_end().to_owned() + "\n";
        assert_eq!(with_card(&tight, &deck.cards[1]), tight);
        // A card given only its clip (as write_deck sets it): only that line changes, in its
        // place, and its place (`taught_in`) is still quoted.
        let mut card = deck.cards[0].clone();
        card.set_property("reading", Some(property_value("アニメ")));
        card.set_property("audio", Some(json_string("[[Audio/アニメ 2.mp3]]")));
        let text = with_card(WRITTEN, &card);
        assert_eq!(text, WRITTEN.replace("[[Audio/アニメ.mp3]]", "[[Audio/アニメ 2.mp3]]"));
        assert!(text.contains("taught_in: \"[[Book.pdf#page=34]]\"\n"), "{text}");
        let again = Deck::parse("D.md", &text).unwrap();
        assert_eq!(again.reviews, deck.reviews);
        assert_eq!(again.cards[0].taught_in(), Some("[[Book.pdf#page=34]]"), "read without its quotes");
        assert_eq!(again.cards[0].field("audio"), Some("[[Audio/アニメ 2.mp3]]"));
        // An unquoted place (`taught_in: [[…]]`) still reads as the one link, and is placed.
        assert_eq!(again.cards[1].taught_in(), Some("[[Book.pdf#page=34]]"));
        assert!(crate::taught::Place::parse(again.cards[1].taught_in().unwrap()).is_some());
        // A field set to a link is written quoted; plain text and flow lists as they are.
        assert_eq!(property_value("[[Audio/x.mp3]]"), "\"[[Audio/x.mp3]]\"");
        assert_eq!(property_value("たべる"), "たべる");
        assert_eq!(property_value("[verb]"), "[verb]");
    }

    #[test]
    fn reviews_in_either_written_form_read_the_same() {
        let lists = Deck::parse("D.md", WRITTEN).unwrap();
        let quoted = Deck::parse(
            "D.md",
            &WRITTEN
                .replace("front: [word]", "front: \"[word]\"")
                .replace("back: [reading, meaning, audio]", "back: \"[reading, meaning, audio]\""),
        )
        .unwrap();
        let scalar = Deck::parse("D.md", &WRITTEN.replace("front: [word]", "front: word")).unwrap();
        let flow = Deck::parse(
            "D.md",
            &WRITTEN.replace(
                "reviews:\n  - name: recognition\n    front: [word]\n    back: [reading, meaning, audio]\n",
                "reviews:\n  - { name: recognition, front: [word], back: [reading, meaning, audio] }\n",
            ),
        )
        .unwrap();
        assert_eq!(lists.reviews[0].back, vec!["reading", "meaning", "audio"]);
        assert_eq!(quoted.reviews, lists.reviews);
        assert_eq!(scalar.reviews, lists.reviews);
        assert_eq!(flow.reviews, lists.reviews);
        // A quoted-string deck written back is lists again.
        let text = crate::props::set_raw(&WRITTEN.replace("front: [word]", "front: \"[word]\""), "reviews", &reviews_yaml(&quoted.reviews))
            .unwrap();
        assert_eq!(text, WRITTEN);
    }

    #[test]
    fn a_new_deck_reads_back() {
        let reviews = vec![
            Review { name: "recognition".into(), kind: ReviewKind::Flip, front: vec!["word".into()], back: vec!["meaning".into()] },
            Review { name: "cloze".into(), kind: ReviewKind::Cloze, front: vec!["sentence".into()], back: vec![] },
        ];
        let text = new_note("Tobira", &["Greetings".into()], &["word".into(), "meaning".into()], &reviews);
        let deck = Deck::parse("D.md", &text).unwrap();
        assert_eq!(deck.reviews, reviews);
        assert_eq!(deck.requires, vec!["Greetings"]);
        let plain = Deck::parse("D.md", &new_note("L", &[], &[], &[])).unwrap();
        assert_eq!(plain.reviews, vec![Review::default_review()]);
    }

    #[test]
    fn lists_keep_commas_inside_links_and_quotes() {
        assert_eq!(
            list_value(r#"["[[Use Counter, defaultdict and deque]]", "[[B]]"]"#),
            vec!["[[Use Counter, defaultdict and deque]]", "[[B]]"]
        );
        assert_eq!(list_value("[reading, meaning]"), vec!["reading", "meaning"]);
        assert_eq!(list_value("[[Tell a story with context, actions]]"), vec!["[[Tell a story with context, actions]]"]);
        assert_eq!(list_value("\"Python's\", x"), vec!["Python's", "x"]);
        assert_eq!(list_value("word"), vec!["word"]);
    }

    #[test]
    fn slugs_keep_any_script() {
        assert_eq!(slug("Derivative of sin(x)"), "derivative-of-sin-x");
        assert_eq!(slug("食べる"), "食べる");
        assert_eq!(unique_id("A b", &["a-b".into(), "a-b-2".into()]), "a-b-3");
        assert_eq!(slug("!!"), "card");
    }

    #[test]
    fn schedules_round_trip() {
        let scheduler = Scheduler::default();
        let now = DateTime::parse_from_rfc3339("2026-11-04T09:00:00Z").unwrap().with_timezone(&Utc);
        let memory = scheduler.review(&Memory::default(), Rating::Good, now).unwrap();
        let entry = Entry { memory, score: Some(1.), ..Default::default() };
        let text = with_entry(None, "L3", "jmdict-1358280", "recognition", &entry);
        assert!(is_schedule(&text));
        let text = with_entry(Some(&text), "L3", "toshokan", "recognition", &Entry::default());
        let later = scheduler.review(&memory, Rating::Again, now + chrono::Duration::days(2)).unwrap();
        let text =
            with_entry(Some(&text), "L3", "jmdict-1358280", "recognition", &Entry { memory: later, score: Some(0.), ..Default::default() });
        let schedule = Schedule::parse(&text);
        assert_eq!(schedule.len(), 2);
        let read = schedule.get("jmdict-1358280", "recognition").unwrap();
        assert_eq!(read.memory.reps, later.reps);
        assert_eq!(read.memory.lapses, later.lapses);
        assert_eq!(read.memory.due.map(|d| d.timestamp()), later.due.map(|d| d.timestamp()));
        assert!((read.memory.state.unwrap().stability - later.state.unwrap().stability).abs() < 1e-3);
        assert_eq!(read.score, Some(0.));
        assert!(schedule.get("toshokan", "recognition").unwrap().memory.is_new());
        assert_eq!(text.matches("jmdict-1358280").count(), 1, "the line was replaced");
    }

    #[test]
    fn a_large_deck_reads_quickly() {
        let mut text = String::from(
            "---\ntype: memory-deck\nlesson: \"[[L]]\"\nreviews:\n  - name: a\n    front: [word]\n    back: [meaning]\n  - name: b\n    front: [meaning]\n    back: [word]\n---\n",
        );
        for i in 0..10_000 {
            text.push_str(&format!("\n## word {i}\nid: w{i}\nword: word {i}\n\n### Meaning\nmeaning {i}\n"));
        }
        let mut schedule = new_schedule("D");
        for i in 0..20_000 {
            schedule.push_str(&line(&format!("w{}", i / 2), if i % 2 == 0 { "a" } else { "b" }, &Entry::default()));
            schedule.push('\n');
        }
        let started = std::time::Instant::now();
        let deck = Deck::parse("D.md", &text).unwrap();
        let atoms = deck.atoms(&Schedule::parse(&schedule), &[]);
        assert_eq!(atoms.len(), 20_000);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(if cfg!(debug_assertions) { 5 } else { 1 }),
            "took {:?}",
            started.elapsed()
        );
    }
}
