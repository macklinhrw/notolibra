//! Review kinds and field renderers a pack adds (docs/learn-language-courses.md,
//! section 3, "Review kinds and packs"). Learn's core knows no subject:
//! a pack's module (`packs/<pack>/`) registers its kinds and renderers here
//! at startup, and the review screen, the first look and the Cards tab ask
//! this registry.
//!
//! - **A review kind** ([`ReviewKind`], registered with [`register_kind`]) is
//!   a review's `kind:` other than flip, type and cloze. For each review of
//!   that kind it makes a view ([`ReviewKind::start`]) that draws the front
//!   and takes the answer; when answered, the view calls [`Answered`] with
//!   an [`Outcome`]: the rating the app suggests and a line saying why. The
//!   review screen then shows the view (now showing the answer as it likes),
//!   the review's back and the four ratings, the suggested one first; the
//!   learner presses any of them (their override). A kind that can't run for
//!   a card ([`ReviewKind::unavailable`], a pack's data not installed) shows
//!   that review as a flip card with the reason, never an error.
//! - **A field renderer** ([`FieldRenderer`], [`register_renderer`]) draws
//!   named fields of a pack's decks (furigana over the word, a pitch graph)
//!   on the review's front and back, the first look and the Cards tab;
//!   fields no renderer claims are Markdown, as before.
//!
//! The registry holds factories (`Send + Sync`); the views they make are
//! ordinary gpui entities living as long as the review shown.

use gpui_kit::*;
use learn::deck::{Card, Review};
use learn::schedule::Rating;
use learn::typed::Verdict;
use std::rc::Rc;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Instant;

/// What a kind's view is given for one review.
#[derive(Clone, Debug)]
pub struct KindInput {
    /// The pack its deck names (`pack:`).
    pub pack: Option<String>,
    /// The deck note's path and the card's review.
    pub deck: String,
    pub card: Card,
    pub review: Review,
    /// The front and back as fields (`learn::deck::Sides`).
    pub front: Vec<(String, String)>,
    pub back: Vec<(String, String)>,
    /// When the card was shown (a quick right answer can be Easy).
    pub shown: Instant,
}

impl KindInput {
    /// A field of the card by name (a property or a `###` section; `word` and `heading` are its heading).
    pub fn field(&self, name: &str) -> Option<&str> {
        match name {
            "word" | "heading" => self.card.field("word").or(Some(self.card.heading.as_str())),
            _ => self.card.field(name),
        }
    }
}

/// How a kind's answer went: the rating the app suggests (the learner may
/// choose another), how it compares, and a line for the learner.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub rating: Rating,
    pub verdict: Verdict,
    pub summary: String,
}

/// Called once by a kind's view when the learner has answered.
pub type Answered = Rc<dyn Fn(Outcome, &mut Window, &mut App)>;

/// A kind's view for one review.
pub struct KindView {
    pub view: AnyView,
    /// Focused when the review shows (an answer box), if it takes keys.
    pub focus: Option<FocusHandle>,
    /// Keys the review screen passes on before the answer (a digit for a
    /// choice): true when taken. Escape and, once answered, the ratings'
    /// 1–4 stay the screen's.
    pub key: Option<Rc<dyn Fn(&str, &mut Window, &mut App) -> bool>>,
    /// For the hidden check: what the view holds, as JSON.
    pub probe: Option<Rc<dyn Fn(&App) -> serde_json::Value>>,
}

pub trait ReviewKind: Send + Sync {
    /// The `kind:` it is (`reading`).
    fn id(&self) -> &str;
    /// The pack it comes with (`japanese`).
    fn pack(&self) -> &str;
    /// Why it can't run for this review (the pack's data missing, the card
    /// lacking a field it needs); `None` when it can. The review then shows
    /// as a flip card with this note.
    fn unavailable(&self, _input: &KindInput) -> Option<String> {
        None
    }
    /// Its view for one review.
    fn start(&self, input: KindInput, answered: Answered, window: &mut Window, cx: &mut App) -> KindView;
}

/// Where a field is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// A review's front: nothing of the answer may show.
    Front,
    /// A review's back, shown after the answer.
    Back,
    /// The first look and the Cards tab: the whole card.
    Look,
}

/// What a renderer is given.
pub struct FieldInput<'a> {
    pub card: &'a Card,
    /// The field's name, lowercase (`word` is the heading).
    pub field: &'a str,
    /// Its text: the card's field (for a review, as the review shows it).
    pub value: Option<&'a str>,
    pub side: Side,
}

impl FieldInput<'_> {
    /// Another field of the card (`word`: its heading).
    pub fn other(&self, name: &str) -> Option<&str> {
        match name {
            "word" | "heading" => self.card.field("word").or(Some(self.card.heading.as_str())),
            _ => self.card.field(name),
        }
    }
}

pub trait FieldRenderer: Send + Sync {
    /// The pack whose decks it draws for.
    fn pack(&self) -> &str;
    /// The fields it draws, lowercase; `word` is the card's heading.
    fn fields(&self) -> &[&str];
    /// Fields it draws on a first look and the Cards tab even when a card
    /// has no such field, from the pack's data (a kanji's stroke count).
    fn computed(&self) -> &[&str] {
        &[]
    }
    /// The field drawn, or `None` to leave it as Markdown.
    fn render(&self, input: &FieldInput, c: ui::Colors, cx: &App) -> Option<AnyElement>;
}

#[derive(Default)]
struct Registry {
    kinds: Vec<Arc<dyn ReviewKind>>,
    renderers: Vec<Arc<dyn FieldRenderer>>,
}

fn registry() -> &'static RwLock<Registry> {
    static REGISTRY: OnceLock<RwLock<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(Default::default)
}

/// Adds a review kind, in place of one with its id.
pub fn register_kind(kind: Arc<dyn ReviewKind>) {
    let mut r = registry().write().unwrap_or_else(|e| e.into_inner());
    r.kinds.retain(|k| k.id() != kind.id());
    r.kinds.push(kind);
}

/// Adds a field renderer (after those registered before: the first to draw a field wins).
pub fn register_renderer(renderer: Arc<dyn FieldRenderer>) {
    registry().write().unwrap_or_else(|e| e.into_inner()).renderers.push(renderer);
}

/// The kind with this id.
pub fn kind(id: &str) -> Option<Arc<dyn ReviewKind>> {
    registry().read().unwrap_or_else(|e| e.into_inner()).kinds.iter().find(|k| k.id().eq_ignore_ascii_case(id)).cloned()
}

/// The renderers for a pack's decks.
pub fn renderers(pack: Option<&str>) -> Vec<Arc<dyn FieldRenderer>> {
    let Some(pack) = pack else { return Vec::new() };
    registry()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .renderers
        .iter()
        .filter(|r| r.pack().eq_ignore_ascii_case(pack.trim()))
        .cloned()
        .collect()
}

/// A field drawn by a pack's renderer, if one draws it.
pub fn render_field(pack: Option<&str>, input: &FieldInput, c: ui::Colors, cx: &App) -> Option<AnyElement> {
    renderers(pack)
        .iter()
        .filter(|r| r.fields().contains(&input.field) || r.computed().contains(&input.field))
        .find_map(|r| r.render(input, c, cx))
}

/// A card's first look by its pack's renderers: the heading's element
/// (when a renderer draws `word`), the fields they draw (the deck's, then
/// computed ones), and the names drawn, for the Markdown to leave out.
pub fn look(
    pack: Option<&str>,
    deck_fields: &[String],
    card: &Card,
    c: ui::Colors,
    cx: &App,
) -> (Option<AnyElement>, Vec<AnyElement>, Vec<String>) {
    let all = renderers(pack);
    if all.is_empty() {
        return (None, Vec::new(), Vec::new());
    }
    let input = |field: &str| -> Option<AnyElement> {
        render_field(pack, &FieldInput { card, field, value: card.field(field), side: Side::Look }, c, cx)
    };
    let heading = render_field(pack, &FieldInput { card, field: "word", value: Some(card.heading.as_str()), side: Side::Look }, c, cx);
    let mut drawn: Vec<String> = Vec::new();
    if heading.is_some() {
        drawn.push("word".into());
    }
    let mut parts = Vec::new();
    // The deck's fields in its order, then the card's own, then computed ones.
    let mut names: Vec<String> = deck_fields.iter().map(|f| f.trim().to_lowercase()).collect();
    names.extend(card.properties.iter().map(|(k, _)| k.clone()));
    for r in &all {
        for f in r.fields().iter().chain(r.computed()) {
            names.push((*f).to_owned());
        }
    }
    for name in names {
        if drawn.contains(&name) || name == "word" || name == "heading" {
            continue;
        }
        let Some(field) = all.iter().flat_map(|r| r.fields().iter().chain(r.computed())).find(|f| **f == name).map(|f| f.to_string())
        else {
            continue;
        };
        let field = field.as_str();
        let has = card.field(field).is_some();
        let computed = all.iter().any(|r| r.computed().contains(&field));
        if !has && !computed {
            continue;
        }
        if let Some(element) = input(field) {
            parts.push(element);
        }
        // Claimed either way: a renderer that draws nothing for it (a reading
        // shown over the heading) keeps it out of the Markdown too.
        if has || computed {
            drawn.push(name);
        }
    }
    (heading, parts, drawn)
}

/// A piece of a review's side: drawn by a renderer, or Markdown to draw.
pub enum Piece {
    Drawn(AnyElement),
    Markdown(String),
}

/// A review's side: each part drawn by a renderer where one draws its
/// field, the rest as Markdown (adjacent parts joined).
pub fn side(pack: Option<&str>, card: &Card, parts: &[(String, String)], side: Side, c: ui::Colors, cx: &App) -> Vec<Piece> {
    let mut text = String::new();
    let mut out = Vec::new();
    for (field, value) in parts {
        let drawn = (!field.is_empty()).then(|| render_field(pack, &FieldInput { card, field, value: Some(value), side }, c, cx)).flatten();
        match drawn {
            Some(element) => {
                if !text.is_empty() {
                    out.push(Piece::Markdown(std::mem::take(&mut text)));
                }
                out.push(Piece::Drawn(element));
            }
            None => {
                if !text.is_empty() {
                    text.push_str("\n\n");
                }
                text.push_str(value);
            }
        }
    }
    if !text.is_empty() {
        out.push(Piece::Markdown(text));
    }
    out
}
