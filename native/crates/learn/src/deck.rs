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

use crate::atom::{Atom, Kind};
use crate::props::{Props, body, link, link_name};
use crate::schedule::Memory;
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
    /// Its properties, in order, keys lowercased (`id` not among them).
    pub properties: Vec<(String, String)>,
    /// Its text before any `###` field.
    pub text: String,
    /// Its `###` fields: each heading as written, and its text.
    pub fields: Vec<(String, String)>,
}

impl Card {
    /// A field by name, in any case: a property, else a `###` section.
    pub fn field(&self, name: &str) -> Option<&str> {
        let name = name.trim().to_lowercase();
        self.properties
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v.as_str())
            .or_else(|| self.fields.iter().find(|(h, _)| h.trim().to_lowercase() == name).map(|(_, t)| t.as_str()))
            .filter(|v| !v.trim().is_empty())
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
            out.push_str(&format!("{key}: {}\n", value.trim()));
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
                (!name.is_empty()).then(|| Review { kind: ReviewKind::parse(get("kind").unwrap_or("")), front: list_value(get("front").unwrap_or("")), back: list_value(get("back").unwrap_or("")), name })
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
            cards: cards_of(body(content)),
        })
    }

    /// The card `id` names.
    pub fn card(&self, id: &str) -> Option<&Card> {
        self.cards.iter().find(|c| c.id == id)
    }

    /// Its cards as Learn schedules them: one memory atom per card and
    /// review, with the review's memory from `schedule`.
    pub fn atoms(&self, schedule: &Schedule) -> Vec<Atom> {
        let mut out = Vec::new();
        for card in &self.cards {
            let requires = card.requires().unwrap_or_else(|| self.requires.clone());
            for (r, review) in self.reviews.iter().enumerate() {
                let title = if r == 0 { card.heading.clone() } else { format!("{} · {}", card.heading, review.name) };
                let (question, answer) = sides(card, review);
                let entry = schedule.get(&card.id, &review.name);
                out.push(Atom {
                    path: card_path(&self.path, card, review, r),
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
                    card: Some(CardRef { deck: self.path.clone(), id: card.id.clone(), review: review.name.clone(), kind: review.kind.clone() }),
                });
            }
        }
        out
    }
}

/// Which deck, card and review a memory atom is.
#[derive(Clone, Debug, PartialEq)]
pub struct CardRef {
    /// The deck note's vault path.
    pub deck: String,
    pub id: String,
    pub review: String,
    pub kind: ReviewKind,
}

/// A card review's key in the library: the deck's path with the card's
/// heading as a link's heading (`Deck.md#食べる`), so a link to it opens
/// the card; a second review adds ` · review`.
fn card_path(deck: &str, card: &Card, review: &Review, index: usize) -> String {
    if index == 0 { format!("{deck}#{}", card.heading) } else { format!("{deck}#{} · {}", card.heading, review.name) }
}

/// The note a memory atom's path is in: a card's deck, else the path.
pub fn note_of(path: &str) -> &str {
    match path.find(".md#") {
        Some(at) => &path[..at + 3],
        None => path,
    }
}

/// A review's front and back for a card, as Markdown.
fn sides(card: &Card, review: &Review) -> (String, String) {
    let join = |names: &[String]| -> String {
        let parts: Vec<String> = names.iter().filter_map(|n| card.field(n).map(|v| v.trim().to_owned())).collect();
        parts.join("\n\n")
    };
    match review.kind {
        ReviewKind::Cloze => {
            let text = join(&review.front);
            let text = if text.is_empty() { card.text.trim().to_owned() } else { text };
            let extra = join(&review.back);
            let shown = cloze(&text, true);
            (cloze(&text, false), if extra.is_empty() { shown } else { format!("{shown}\n\n{extra}") })
        }
        _ => {
            let front = join(&review.front);
            let back = join(&review.back);
            let front = if front.is_empty() { card.heading.trim().to_owned() } else { front };
            let back = if back.is_empty() { card.text.trim().to_owned() } else { back };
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
    let inner = if raw.starts_with('[') && !raw.starts_with("[[") { raw.strip_prefix('[').and_then(|r| r.strip_suffix(']')).unwrap_or(raw) } else { raw };
    let mut items = Vec::new();
    let mut current = String::new();
    let (mut quote, mut depth) = (None::<char>, 0usize);
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            if c == q { quote = None } else { current.push(c) }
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

fn unquote(text: &str) -> &str {
    let t = text.trim();
    for q in ['"', '\''] {
        if t.len() >= 2 && t.starts_with(q) && t.ends_with(q) {
            return &t[1..t.len() - 1];
        }
    }
    t
}

/// A `key: value` property line: a lowercase key of letters, digits, `_`
/// and `-`.
fn property_line(line: &str) -> Option<(String, String)> {
    let (key, value) = line.split_once(':')?;
    let key = key.trim_end();
    let ok = !key.is_empty() && key.chars().next().is_some_and(|c| c.is_ascii_lowercase()) && key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    (ok && (value.is_empty() || value.starts_with(' '))).then(|| (key.to_owned(), unquote(value).to_owned()))
}

/// The cards of a deck's body. A `## [[…]]` heading (a reference to a card
/// elsewhere) isn't a card of this deck.
fn cards_of(body: &str) -> Vec<Card> {
    let mut cards: Vec<Card> = Vec::new();
    // Per card: still reading its properties; in a field.
    let (mut in_props, mut field, mut fence) = (false, false, false);
    let mut skip = false;
    for line in body.lines() {
        let toggles = line.trim_start().starts_with("```");
        if !fence && let Some(heading) = line.strip_prefix("## ") {
            let heading = heading.trim();
            skip = heading.starts_with("[[");
            if !skip {
                cards.push(Card { heading: heading.to_owned(), ..Default::default() });
            }
            (in_props, field) = (true, false);
            continue;
        }
        if toggles {
            fence = !fence;
        }
        if skip {
            continue;
        }
        let Some(card) = cards.last_mut() else { continue };
        if !fence && let Some(heading) = line.strip_prefix("### ") {
            card.fields.push((heading.trim().to_owned(), String::new()));
            (in_props, field) = (false, true);
            continue;
        }
        if in_props && !fence {
            if line.trim().is_empty() && card.properties.is_empty() && card.id.is_empty() {
                continue;
            }
            if let Some((key, value)) = property_line(line) {
                if key == "id" { card.id = value } else { card.properties.push((key, value)) }
                continue;
            }
            in_props = false;
        }
        let into = if field { &mut card.fields.last_mut().expect("a field").1 } else { &mut card.text };
        into.push_str(line);
        into.push('\n');
    }
    let mut taken: Vec<String> = cards.iter().map(|c| c.id.clone()).filter(|i| !i.is_empty()).collect();
    for card in &mut cards {
        card.text = card.text.trim().to_owned();
        for (_, text) in &mut card.fields {
            *text = text.trim().to_owned();
        }
        if card.id.is_empty() {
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
        out.push_str("reviews:\n");
        for review in reviews {
            out.push_str(&format!("  - name: {}\n", review.name));
            if review.kind != ReviewKind::Flip {
                out.push_str(&format!("    kind: {}\n", review.kind.id()));
            }
            out.push_str(&format!("    front: [{}]\n    back: [{}]\n", review.front.join(", "), review.back.join(", ")));
        }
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
        Some((start, end, _)) => format!("{}{section}\n{}", &content[..start], &content[end..]),
        None => format!("{}\n\n{section}", content.trim_end()),
    }
}

/// `content` (a deck note) without the card `id`, if it has it.
pub fn without_card(content: &str, id: &str) -> Option<String> {
    let (start, end, _) = card_sections(content).into_iter().find(|(_, _, i)| i == id)?;
    Some(format!("{}{}", &content[..start], &content[end..]))
}

/// One review's schedule: its memory and its last result (0 to 1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Entry {
    pub memory: Memory,
    pub score: Option<f32>,
}

/// A deck's schedule note, read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Schedule(HashMap<(String, String), Entry>);

impl Schedule {
    pub fn parse(content: &str) -> Schedule {
        Schedule(body(content).lines().filter_map(parse_line).map(|(id, review, entry)| ((id, review), entry)).collect())
    }

    pub fn get(&self, id: &str, review: &str) -> Option<&Entry> {
        self.0.get(&(id.to_owned(), review.to_owned()))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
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
    format!("---\ntype: {SCHEDULE_TYPE}\ndeck: {}\n---\nWritten by Learn after each review: one line per card and review.\n\n", json_string(&link(deck)))
}

/// A review's line in a schedule note.
pub fn line(id: &str, review: &str, entry: &Entry) -> String {
    let round = |n: f32| ((f64::from(n) * 10000.).round() / 10000.).to_string();
    let time = |t: Option<DateTime<Utc>>| t.map_or("-".to_owned(), |t| t.to_rfc3339_opts(SecondsFormat::Secs, true));
    let (s, d, sf) = match entry.memory.state {
        Some(state) => (round(state.stability), round(state.difficulty), round(state.stability_fast)),
        None => ("-".into(), "-".into(), "-".into()),
    };
    let mut out = format!("- {id} · {review} · s={s} d={d} sf={sf} last={} due={} reps={} lapses={}", time(entry.memory.last_review), time(entry.memory.due), entry.memory.reps, entry.memory.lapses);
    if let Some(score) = entry.score {
        out.push_str(&format!(" score={}", (f64::from(score.clamp(0., 1.)) * 1000.).round() / 1000.));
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
        (Some(s), Some(d)) if s > 0. => Some(MemoryState { stability: s as f32, difficulty: d as f32, stability_fast: number("sf").unwrap_or(s) as f32 }),
        _ => None,
    };
    let memory = Memory { state, last_review: time("last"), due: time("due"), reps: number("reps").unwrap_or(0.).max(0.) as u32, lapses: number("lapses").unwrap_or(0.).max(0.) as u32 };
    Some((id.to_owned(), review.to_owned(), Entry { memory, score: number("score").map(|s| s.clamp(0., 1.) as f32) }))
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
    groups.sort_by_key(|(t, _, _)| (t == "Memories", t.trim_start_matches("Unit ").split(' ').next().and_then(|n| n.parse::<usize>().ok())));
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
                properties.push(("requires".to_owned(), format!("[{}]", atom.requires.iter().map(|r| json_string(&link(r))).collect::<Vec<_>>().join(", "))));
            }
            let mut fields = vec![("Question".to_owned(), atom.question.clone())];
            fields.push(("Answer".to_owned(), atom.answer.clone()));
            let card = Card { id: id.clone(), heading: atom.title.clone(), properties, text: atom.description.clone(), fields };
            deck_text = with_card(&deck_text, &card);
            if !atom.memory.is_new() || atom.last_score.is_some() {
                schedule = Some(with_entry(schedule.as_deref(), &title, &id, DEFAULT_REVIEW, &Entry { memory: atom.memory, score: atom.last_score }));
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
        let atoms = deck.atoms(&Schedule::default());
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
    fn a_deck_with_no_reviews_has_recall() {
        let text = "---\ntype: memory-deck\nlesson: \"[[L]]\"\n---\n## Derivative of sin\nid: derivative-of-sin\nrequires: [\"[[Derivatives]]\"]\n\n### Question\nd/dx sin x?\n\n### Answer\ncos x\n\n## Plain card\n\nIts text is the back.\n";
        let deck = Deck::parse("Learning/L/Atoms/Decks/D.md", text).unwrap();
        let atoms = deck.atoms(&Schedule::default());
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
        let new = Card { id: "kaku".into(), heading: "書く".into(), properties: vec![("word".into(), "書く".into())], text: String::new(), fields: vec![("Meaning".into(), "to write".into())] };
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

    #[test]
    fn a_new_deck_reads_back() {
        let reviews = vec![Review { name: "recognition".into(), kind: ReviewKind::Flip, front: vec!["word".into()], back: vec!["meaning".into()] }, Review { name: "cloze".into(), kind: ReviewKind::Cloze, front: vec!["sentence".into()], back: vec![] }];
        let text = new_note("Tobira", &["Greetings".into()], &["word".into(), "meaning".into()], &reviews);
        let deck = Deck::parse("D.md", &text).unwrap();
        assert_eq!(deck.reviews, reviews);
        assert_eq!(deck.requires, vec!["Greetings"]);
        let plain = Deck::parse("D.md", &new_note("L", &[], &[], &[])).unwrap();
        assert_eq!(plain.reviews, vec![Review::default_review()]);
    }

    #[test]
    fn lists_keep_commas_inside_links_and_quotes() {
        assert_eq!(list_value(r#"["[[Use Counter, defaultdict and deque]]", "[[B]]"]"#), vec!["[[Use Counter, defaultdict and deque]]", "[[B]]"]);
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
        let entry = Entry { memory, score: Some(1.) };
        let text = with_entry(None, "L3", "jmdict-1358280", "recognition", &entry);
        assert!(is_schedule(&text));
        let text = with_entry(Some(&text), "L3", "toshokan", "recognition", &Entry::default());
        let later = scheduler.review(&memory, Rating::Again, now + chrono::Duration::days(2)).unwrap();
        let text = with_entry(Some(&text), "L3", "jmdict-1358280", "recognition", &Entry { memory: later, score: Some(0.) });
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
        let mut text = String::from("---\ntype: memory-deck\nlesson: \"[[L]]\"\nreviews:\n  - name: a\n    front: [word]\n    back: [meaning]\n  - name: b\n    front: [meaning]\n    back: [word]\n---\n");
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
        let atoms = deck.atoms(&Schedule::parse(&schedule));
        assert_eq!(atoms.len(), 20_000);
        assert!(started.elapsed() < std::time::Duration::from_secs(if cfg!(debug_assertions) { 5 } else { 1 }), "took {:?}", started.elapsed());
    }
}
