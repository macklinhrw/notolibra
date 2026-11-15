//! Skill and memory atoms: notes in a lesson's folder.
//!
//! ```markdown
//! ---
//! type: skill-atom            # or memory-atom
//! lesson: "[[Calculus]]"
//! bloom: apply                # skill atoms: remember … create
//! explainer: "[[Apply the chain rule.html]]"  # skill atoms: one explainer (or `content:`, below)
//! requires: ["[[Product rule]]"]
//! stability: 3.2              # FSRS-7's memory, once reviewed
//! difficulty: 5.1
//! stability_fast: 2.9
//! last_review: "2026-10-29T14:03:00Z"
//! due: "2026-11-02T08:11:00Z"
//! reps: 1
//! lapses: 0
//! ---
//! # Apply the chain rule
//!
//! What the objective asks, for a skill atom. A memory atom has
//! `## Question` and `## Answer` sections instead.
//! ```
//!
//! An atom's title is its file name. `requires` names the atoms (in any
//! lesson) it builds on; edges are unweighted for now.
//!
//! **Skill atoms are not flashcards.** A skill is learned from its content
//! and measured by evidence (`crate::history`): tests, assignment attempts
//! and evidence from conversation; each occasion that covers it is one
//! FSRS review. **Memory atoms** are flashcards, reviewed by recall.
//!
//! **A skill's content** (November 2, 2026: "courses that operate through
//! delegating content exposure to watching high quality lecture videos,
//! reading content from a textbook directly"), in the order it is studied:
//!
//! ```yaml
//! content:
//!   - kind: video                  # video, reading, code-along, audio, explainer
//!     source: "https://www.youtube.com/watch?v=TCH_1BHY58I"
//!     range: "01:48–32:17"
//!     minutes: 31
//!     how: code along              # read, watch, code along, listen
//!     before: "Predict the shape of C[X] when X is (32, 3)."
//!   - kind: explainer
//!     source: "[[Trace shapes through an MLP language model.html]]"
//!     purpose: bridge              # first pass, bridge, repair, reference
//! knowledge: concept               # concept or procedure: what comes first
//! confusable: ["[[Product rule]]"] # mixed with it in re-checks
//! same_as: ["[[Another lesson's skill]]"]
//! studied: ["https://www.youtube.com/watch?v=TCH_1BHY58I · 01:48–32:17"]   # marked done
//! skipped: "2026-11-02T10:00:00Z"  # "I already know this"
//! ```
//!
//! `explainer:` still works: a one-item list when there's no `content:`.
//! Content is exposure, not evidence: studying never raises mastery.
//!
//! **The learner's predictions** (a content item's `before`) are kept in
//! the note under `## Before`, one `### <key>` subsection per content
//! item ([`with_before`]). An item's key is its source as `content:` writes
//! it, with its range after ` · ` when it has one ([`Content::key`]), so two
//! passages of one book are marked done and predicted separately. Marks
//! written before keys had ranges (the source alone) still count for an
//! item whose source no other item of the skill shares.
//!
//! **"I already know this"** writes `skipped`, the time: the suggestions
//! move past the skill until direct evidence newer than the skip measures
//! it. The skip adds no evidence (November 2, 2026).

use crate::props::{Props, body, link, link_name, link_target, time_value};
use crate::schedule::Memory;
use chrono::{DateTime, Utc};
use fsrs::MemoryState;
use note_model::frontmatter::{PropertyValue, json_string};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A learning objective, mastered by practice.
    Skill,
    /// Something to remember, recalled from a question.
    Memory,
}

impl Kind {
    pub fn type_id(self) -> &'static str {
        match self {
            Kind::Skill => "skill-atom",
            Kind::Memory => "memory-atom",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Skill => "Skill",
            Kind::Memory => "Memory",
        }
    }

    pub fn parse(text: &str) -> Option<Kind> {
        [Kind::Skill, Kind::Memory].into_iter().find(|k| k.type_id() == text.trim())
    }

    /// Its folder under the lesson's `Atoms` folder (`crate::atoms_folder`).
    pub fn folder(self) -> &'static str {
        match self {
            Kind::Skill => "Skills",
            Kind::Memory => "Memory",
        }
    }
}

/// Bloom's revised taxonomy, lowest to highest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Bloom {
    Remember,
    Understand,
    Apply,
    Analyze,
    Evaluate,
    Create,
}

impl Bloom {
    pub const ALL: [Bloom; 6] = [Bloom::Remember, Bloom::Understand, Bloom::Apply, Bloom::Analyze, Bloom::Evaluate, Bloom::Create];

    pub fn id(self) -> &'static str {
        match self {
            Bloom::Remember => "remember",
            Bloom::Understand => "understand",
            Bloom::Apply => "apply",
            Bloom::Analyze => "analyze",
            Bloom::Evaluate => "evaluate",
            Bloom::Create => "create",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Bloom::Remember => "Remember",
            Bloom::Understand => "Understand",
            Bloom::Apply => "Apply",
            Bloom::Analyze => "Analyze",
            Bloom::Evaluate => "Evaluate",
            Bloom::Create => "Create",
        }
    }

    pub fn parse(text: &str) -> Option<Bloom> {
        let text = text.trim().to_lowercase();
        let text = if text == "analyse" { "analyze".to_owned() } else { text };
        Bloom::ALL.into_iter().find(|b| b.id() == text)
    }
}

/// What a content item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ContentKind {
    Video,
    Reading,
    CodeAlong,
    Audio,
    Explainer,
}

impl ContentKind {
    pub const ALL: [ContentKind; 5] =
        [ContentKind::Video, ContentKind::Reading, ContentKind::CodeAlong, ContentKind::Audio, ContentKind::Explainer];

    pub fn id(self) -> &'static str {
        match self {
            ContentKind::Video => "video",
            ContentKind::Reading => "reading",
            ContentKind::CodeAlong => "code-along",
            ContentKind::Audio => "audio",
            ContentKind::Explainer => "explainer",
        }
    }

    /// The study step's verb: Watch, Read, Code along, Listen.
    pub fn verb(self) -> &'static str {
        match self {
            ContentKind::Video => "Watch",
            ContentKind::Reading | ContentKind::Explainer => "Read",
            ContentKind::CodeAlong => "Code along",
            ContentKind::Audio => "Listen",
        }
    }

    pub fn parse(text: &str) -> Option<ContentKind> {
        let text = text.trim().to_lowercase().replace([' ', '_'], "-");
        ContentKind::ALL.into_iter().find(|k| k.id() == text)
    }
}

/// Why an explainer is in a skill's content.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Purpose {
    /// No source can serve.
    FirstPass,
    /// Between two sources, or from a source to the lesson's setting.
    Bridge,
    /// For a misconception a check found (what `extend_explainer` writes).
    Repair,
    /// For lookup.
    Reference,
}

impl Purpose {
    pub const ALL: [Purpose; 4] = [Purpose::FirstPass, Purpose::Bridge, Purpose::Repair, Purpose::Reference];

    pub fn id(self) -> &'static str {
        match self {
            Purpose::FirstPass => "first pass",
            Purpose::Bridge => "bridge",
            Purpose::Repair => "repair",
            Purpose::Reference => "reference",
        }
    }

    pub fn parse(text: &str) -> Option<Purpose> {
        let text = text.trim().to_lowercase().replace(['-', '_'], " ");
        Purpose::ALL.into_iter().find(|p| p.id() == text)
    }
}

/// What kind of knowledge a skill is, which decides what comes first
/// (Sinha & Kapur 2021): an attempt for a concept, a worked example for a
/// procedure the learner is new to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Knowledge {
    Concept,
    Procedure,
}

impl Knowledge {
    pub fn id(self) -> &'static str {
        match self {
            Knowledge::Concept => "concept",
            Knowledge::Procedure => "procedure",
        }
    }

    pub fn parse(text: &str) -> Option<Knowledge> {
        match text.trim().to_lowercase().as_str() {
            "concept" | "conceptual" => Some(Knowledge::Concept),
            "procedure" | "procedural" => Some(Knowledge::Procedure),
            _ => None,
        }
    }
}

/// One item of a skill's content.
#[derive(Clone, Debug, PartialEq)]
pub struct Content {
    pub kind: ContentKind,
    /// A web address or a vault link, as written (`[[…]]` kept).
    pub source: String,
    /// Pages, sections or timestamps.
    pub range: Option<String>,
    pub minutes: Option<u32>,
    /// How to engage: read, watch, code along, listen.
    pub how: Option<String>,
    /// A prediction or attempt to write before starting.
    pub before: Option<String>,
    /// An explainer's purpose.
    pub purpose: Option<Purpose>,
}

impl Content {
    /// What names this item in the skill's marks and predictions: its
    /// source, and its range after ` · ` when it has one, so two passages
    /// of one source are told apart ("[[B&H.pdf]] · §5.5, pp. 218–222").
    pub fn key(&self) -> String {
        match self.range.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
            Some(range) => format!("{} · {range}", self.source.trim()),
            None => self.source.trim().to_owned(),
        }
    }

    /// An item read from its keys; `None` without a source or a kind it knows.
    fn from_pairs(pairs: &[(String, String)]) -> Option<Content> {
        let get = |key: &str| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.trim().to_owned()).filter(|v| !v.is_empty());
        let source = get("source")?;
        let kind =
            get("kind").and_then(|k| ContentKind::parse(&k)).or_else(|| source.ends_with(".html]]").then_some(ContentKind::Explainer))?;
        Some(Content {
            kind,
            source,
            range: get("range"),
            minutes: get("minutes").and_then(|m| m.parse::<f64>().ok()).filter(|m| m.is_finite() && *m >= 0.).map(|m| m.round() as u32),
            how: get("how"),
            before: get("before"),
            purpose: get("purpose").and_then(|p| Purpose::parse(&p)),
        })
    }

    /// Its keys as `content:` writes them ([`content_yaml`]).
    fn pairs(&self) -> Vec<(&'static str, String)> {
        vec![
            ("kind", self.kind.id().to_owned()),
            ("source", self.source.clone()),
            ("range", self.range.clone().unwrap_or_default()),
            ("minutes", self.minutes.map(|m| m.to_string()).unwrap_or_default()),
            ("how", self.how.clone().unwrap_or_default()),
            ("before", self.before.clone().unwrap_or_default()),
            ("purpose", self.purpose.map(|p| p.id().to_owned()).unwrap_or_default()),
        ]
    }

    /// Whether `source` (as written anywhere: a link, a path, an address)
    /// names this item's source.
    pub fn is_source(&self, source: &str) -> bool {
        same_source(&self.source, source)
    }

    /// The dashboard's words for it: "Watch Part 2 · 01:48–32:17".
    pub fn label(&self) -> String {
        let name = if self.source.starts_with("[[") { link_name(&self.source) } else { self.source.clone() };
        match &self.range {
            Some(range) => format!("{} {name} · {range}", self.kind.verb()),
            None => format!("{} {name}", self.kind.verb()),
        }
    }
}

/// Two sources are the same: links compared by their target, case ignored.
pub fn same_source(a: &str, b: &str) -> bool {
    let norm = |s: &str| if s.trim().starts_with("[[") { link_target(s) } else { s.trim().to_owned() }.to_lowercase();
    norm(a) == norm(b)
}

/// A key's source and range ([`Content::key`]).
fn key_parts(key: &str) -> (&str, Option<String>) {
    match key.split_once(" · ") {
        Some((source, range)) if !range.trim().is_empty() => (source, Some(range.trim().to_lowercase())),
        Some((source, _)) => (source, None),
        None => (key, None),
    }
}

/// Whether two keys ([`Content::key`]) name the same content item: the
/// same source and the same range (or neither has one).
pub fn same_key(a: &str, b: &str) -> bool {
    let ((sa, ra), (sb, rb)) = (key_parts(a), key_parts(b));
    same_source(sa, sb) && ra == rb
}

/// A content list as the YAML block `content:` holds (`props::set_raw`).
pub fn content_yaml(items: &[Content]) -> String {
    crate::props::object_list(&items.iter().map(Content::pairs).collect::<Vec<_>>())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Atom {
    /// Vault-relative path.
    pub path: String,
    /// The file name, without `.md`.
    pub title: String,
    pub kind: Kind,
    pub bloom: Option<Bloom>,
    /// The names of the atoms it requires.
    pub requires: Vec<String>,
    /// A skill's explainer: a file name in the lesson's folder
    /// (`Apply the chain rule.html`), or a vault path to one anywhere
    /// (`Teaching/micrograd/Explainer.html`).
    pub explainer: Option<String>,
    /// A skill's description (its body before any `##` heading).
    pub description: String,
    /// A memory atom's question and answer.
    pub question: String,
    pub answer: String,
    pub memory: Memory,
    /// How the last review went, 0 to 1: a test's score for a skill (its
    /// questions on it, weighted by difficulty), 0 or 1 for a flashcard.
    /// `None` before the first (or in notes older than it).
    pub last_score: Option<f32>,
    /// A skill's evidence: every test question answered on it so far.
    /// Kept in older notes; the measure (`crate::history`) doesn't use it.
    pub evidence: u32,
    /// A skill's content, in order: `content:`, else `explainer:` as a
    /// list of one.
    pub content: Vec<Content>,
    /// Concept or procedure (`knowledge`).
    pub knowledge: Option<Knowledge>,
    /// Skills easily confused with it, by name (`confusable`).
    pub confusable: Vec<String>,
    /// The same skill in other lessons, by name (`same_as`).
    pub same_as: Vec<String>,
    /// Content sources the learner marked done (`studied`), as written.
    pub studied: Vec<String>,
    /// When the learner said "I already know this" (`skipped`).
    pub skipped: Option<DateTime<Utc>>,
    /// The learner's predictions under `## Before`: each content source
    /// (the `###` heading) and what they wrote.
    pub before: Vec<(String, String)>,
    /// A deck card's review (`crate::deck`): its deck, card and review.
    /// `None` for an atom that is its own note.
    pub card: Option<crate::deck::CardRef>,
}

impl Atom {
    /// The note it is kept in: a card's deck, else its own note.
    pub fn note_path(&self) -> &str {
        self.card.as_ref().map_or(self.path.as_str(), |c| c.deck.as_str())
    }

    /// The note at `path` (vault-relative) if it is an atom.
    pub fn parse(path: &str, content: &str) -> Option<Atom> {
        let props = Props::read(content);
        let kind = Kind::parse(props.text("type")?)?;
        let title = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".md").to_owned();
        let sections = Sections::of(body(content));
        Some(Atom {
            path: path.to_owned(),
            title,
            kind,
            bloom: props.text("bloom").and_then(Bloom::parse),
            requires: props.list("requires").iter().map(|r| link_name(r)).filter(|r| !r.is_empty()).collect(),
            explainer: props.text("explainer").map(link_target).filter(|e| !e.is_empty()),
            question: sections.get("question"),
            answer: sections.get("answer"),
            description: sections.lead.clone(),
            memory: memory_of(&props),
            last_score: props.number("last_score").map(|n| n.clamp(0., 1.) as f32),
            evidence: props.number("evidence").unwrap_or(0.).max(0.) as u32,
            content: content_of(&props),
            knowledge: props.text("knowledge").and_then(Knowledge::parse),
            confusable: names(&props, "confusable"),
            same_as: names(&props, "same_as"),
            studied: props.list("studied"),
            skipped: props.time("skipped"),
            before: sections.subsections("before"),
            card: None,
        })
    }

    /// Whether the learner marked content item `i` done: a mark naming its
    /// key, or (written before keys had ranges) its source alone, when no
    /// other item of the skill has that source.
    pub fn content_marked(&self, i: usize) -> bool {
        self.content.get(i).is_some_and(|item| self.studied.iter().any(|s| self.names_item(s, item)))
    }

    /// What the learner wrote before studying content item `i`.
    pub fn before_of(&self, i: usize) -> Option<&str> {
        let item = self.content.get(i)?;
        self.before.iter().find(|(s, _)| self.names_item(s, item)).map(|(_, t)| t.as_str())
    }

    /// The content item `key` names (a key, or a source alone when no
    /// other item of the skill has it), as a practice's `after` does.
    pub fn content_named(&self, key: &str) -> Option<usize> {
        (0..self.content.len()).find(|&i| self.names_item(key, &self.content[i]))
    }

    /// Whether `key` (a mark or a prediction's heading) names `item`.
    fn names_item(&self, key: &str, item: &Content) -> bool {
        if same_key(key, &item.key()) {
            return true;
        }
        let alone = self.content.iter().filter(|c| same_source(&c.source, &item.source)).count() == 1;
        alone && key_parts(key).1.is_none() && same_source(key, &item.source)
    }
}

/// The FSRS memory a note's properties hold (`stability`, `difficulty`,
/// `stability_fast`, `last_review`, `due`, `reps`, `lapses`), as
/// [`memory_properties`] writes them.
pub fn memory_of(props: &Props) -> Memory {
    let state = match (props.number("stability"), props.number("difficulty")) {
        (Some(stability), Some(difficulty)) if stability > 0. => Some(MemoryState {
            stability: stability as f32,
            difficulty: difficulty as f32,
            stability_fast: props.number("stability_fast").unwrap_or(stability) as f32,
        }),
        _ => None,
    };
    Memory {
        state,
        last_review: props.time("last_review"),
        due: props.time("due"),
        reps: props.number("reps").unwrap_or(0.).max(0.) as u32,
        lapses: props.number("lapses").unwrap_or(0.).max(0.) as u32,
    }
}

fn names(props: &Props, key: &str) -> Vec<String> {
    props.list(key).iter().map(|r| link_name(r)).filter(|r| !r.is_empty()).collect()
}

/// `content:`, else `explainer:` as one item.
fn content_of(props: &Props) -> Vec<Content> {
    let listed: Vec<Content> = props.objects("content").iter().filter_map(|pairs| Content::from_pairs(pairs)).collect();
    if !listed.is_empty() {
        return listed;
    }
    match props.text("explainer") {
        Some(explainer) => vec![Content {
            kind: ContentKind::Explainer,
            source: explainer.to_owned(),
            range: None,
            minutes: None,
            how: None,
            before: None,
            purpose: None,
        }],
        None => Vec::new(),
    }
}

/// `content` with a content item's `key` ([`Content::key`]) added to
/// `studied` (once).
pub fn mark_studied(content: &str, key: &str) -> Result<String, String> {
    let props = Props::read(content);
    let mut studied = props.list("studied");
    if studied.iter().any(|s| same_key(s, key)) {
        return Ok(content.to_owned());
    }
    studied.push(key.trim().to_owned());
    crate::props::set(content, &[("studied", PropertyValue::List(studied))])
}

/// The property "I already know this" writes: when, as `skipped`.
pub fn skip_properties(at: DateTime<Utc>) -> Vec<(&'static str, PropertyValue)> {
    vec![("skipped", time_value(at))]
}

/// `content` with the learner's prediction for a content item (by its
/// `key`, [`Content::key`]) under `## Before` (its `### <key>` subsection
/// replaced or added; the section added at the body's end when there is none).
pub fn with_before(content: &str, key: &str, text: &str) -> String {
    let text = crate::question::contained(text);
    let entry = format!("### {}\n\n{}\n", key.trim(), text.trim());
    let lines: Vec<&str> = content.split_inclusive('\n').collect();
    let start_body = content.len() - body(content).len();
    let mut offset = 0;
    let (mut section, mut sub, mut sub_end, mut section_end) = (None, None, None, None);
    let mut fences = false;
    for line in &lines {
        let at = offset;
        offset += line.len();
        if at < start_body {
            continue;
        }
        if line.trim_start().starts_with("```") {
            fences = !fences;
        }
        if fences {
            continue;
        }
        if line.starts_with("## ") {
            if section.is_some() && section_end.is_none() {
                section_end = Some(at);
            }
            if line.strip_prefix("## ").is_some_and(|h| h.trim().eq_ignore_ascii_case("before")) {
                section = Some(at);
            }
        } else if section.is_some() && section_end.is_none() && line.starts_with("### ") {
            if sub.is_some() && sub_end.is_none() {
                sub_end = Some(at);
            }
            if same_key(line[4..].trim(), key) {
                sub = Some(at);
            }
        }
    }
    let section_end = section_end.unwrap_or(content.len());
    match (section, sub) {
        (Some(_), Some(sub)) => {
            let end = sub_end.unwrap_or(section_end).min(section_end);
            let tail = &content[end..];
            let gap = if tail.is_empty() { "" } else { "\n" };
            format!("{}{entry}{gap}{tail}", &content[..sub])
        }
        (Some(_), None) => {
            let head = content[..section_end].trim_end_matches('\n');
            let tail = &content[section_end..];
            let gap = if tail.is_empty() { "" } else { "\n" };
            format!("{head}\n\n{entry}{gap}{tail}")
        }
        _ => format!("{}\n\n## Before\n\n{entry}", content.trim_end_matches('\n')),
    }
}

/// The properties a review writes.
pub fn memory_properties(memory: &Memory) -> Vec<(&'static str, PropertyValue)> {
    let round = |n: f32| PropertyValue::Number((f64::from(n) * 10000.).round() / 10000.);
    let time = |t: Option<chrono::DateTime<chrono::Utc>>| t.map_or(PropertyValue::Null, time_value);
    let (stability, difficulty, fast) = match memory.state {
        Some(s) => (round(s.stability), round(s.difficulty), round(s.stability_fast)),
        None => (PropertyValue::Null, PropertyValue::Null, PropertyValue::Null),
    };
    vec![
        ("stability", stability),
        ("difficulty", difficulty),
        ("stability_fast", fast),
        ("last_review", time(memory.last_review)),
        ("due", time(memory.due)),
        ("reps", PropertyValue::Number(f64::from(memory.reps))),
        ("lapses", PropertyValue::Number(f64::from(memory.lapses))),
    ]
}

/// The properties a review's result writes beside the memory's:
/// [`Atom::last_score`] and [`Atom::evidence`].
pub fn result_properties(last_score: f32, evidence: u32) -> Vec<(&'static str, PropertyValue)> {
    vec![
        ("last_score", PropertyValue::Number((f64::from(last_score.clamp(0., 1.)) * 1000.).round() / 1000.)),
        ("evidence", PropertyValue::Number(f64::from(evidence))),
    ]
}

/// A new atom's note.
pub fn new_note(kind: Kind, title: &str, lesson: &str, requires: &[String], bloom: Option<Bloom>) -> String {
    let requires = requires.iter().map(|r| json_string(&link(r))).collect::<Vec<_>>().join(", ");
    let mut out = format!("---\ntype: {}\nlesson: {}\n", kind.type_id(), json_string(&link(lesson)));
    if kind == Kind::Skill {
        out.push_str(&format!("bloom: {}\n", bloom.unwrap_or(Bloom::Apply).id()));
    }
    // The memory's fields, empty until the first review fills them in place.
    out.push_str(&format!("requires: [{requires}]\nstability: null\ndifficulty: null\nstability_fast: null\nlast_review: null\ndue: null\nreps: 0\nlapses: 0\n---\n# {title}\n\n"));
    match kind {
        Kind::Skill => out.push_str("What this objective asks you to be able to do.\n"),
        Kind::Memory => out.push_str("## Question\n\n\n\n## Answer\n\n"),
    }
    out
}

/// What an atom says: a skill's description, a memory's question and answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AtomText {
    pub description: String,
    pub question: String,
    pub answer: String,
}

/// An atom's body (under its frontmatter): its title, then a skill's
/// description, or a memory's `## Question` and `## Answer`.
pub fn body_of(kind: Kind, title: &str, text: &AtomText) -> String {
    match kind {
        Kind::Skill => format!("# {title}\n\n{}\n", text.description.trim()),
        Kind::Memory => {
            let lead = if text.description.trim().is_empty() { String::new() } else { format!("{}\n\n", text.description.trim()) };
            format!("# {title}\n\n{lead}## Question\n\n{}\n\n## Answer\n\n{}\n", text.question.trim(), text.answer.trim())
        }
    }
}

/// `content` with its body (everything after the frontmatter) replaced.
pub fn with_body(content: &str, body_text: &str) -> String {
    let start = content.len() - body(content).len();
    format!("{}{body_text}", &content[..start])
}

/// A body's text before its first `##` heading, and its `##` sections.
struct Sections {
    lead: String,
    sections: Vec<(String, String)>,
}

impl Sections {
    fn of(body: &str) -> Sections {
        let mut lead = String::new();
        let mut sections: Vec<(String, String)> = Vec::new();
        let mut fence = false;
        for line in body.lines() {
            if line.trim_start().starts_with("```") {
                fence = !fence;
            }
            if !fence && let Some(heading) = line.strip_prefix("## ") {
                sections.push((heading.trim().to_lowercase(), String::new()));
                continue;
            }
            // The title heading isn't part of the description.
            if !fence && sections.is_empty() && line.starts_with("# ") && lead.trim().is_empty() {
                continue;
            }
            let into = match sections.last_mut() {
                Some((_, text)) => text,
                None => &mut lead,
            };
            into.push_str(line);
            into.push('\n');
        }
        Sections { lead: lead.trim().to_owned(), sections: sections.into_iter().map(|(h, t)| (h, t.trim().to_owned())).collect() }
    }

    fn get(&self, heading: &str) -> String {
        self.sections.iter().find(|(h, _)| h == heading).map(|(_, t)| t.clone()).unwrap_or_default()
    }

    /// A section's `###` subsections: each heading (as written) and text.
    fn subsections(&self, heading: &str) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        let mut fence = false;
        for line in self.get(heading).lines() {
            if line.trim_start().starts_with("```") {
                fence = !fence;
            }
            if !fence && let Some(title) = line.strip_prefix("### ") {
                out.push((title.trim().to_owned(), String::new()));
            } else if let Some((_, text)) = out.last_mut() {
                text.push_str(line);
                text.push('\n');
            }
        }
        out.into_iter().map(|(h, t)| (h, t.trim().to_owned())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::props;
    use crate::schedule::{Rating, Scheduler};

    #[test]
    fn a_new_memory_atom_reads_back() {
        let note = new_note(Kind::Memory, "Derivative of sin", "Calculus", &["Limits".into()], None);
        let note = note.replace("## Question\n\n\n\n", "## Question\n\nd/dx sin x?\n\n").replace("## Answer\n\n", "## Answer\n\ncos x\n");
        let atom = Atom::parse("Learning/Calculus/Derivative of sin.md", &note).unwrap();
        assert_eq!(atom.title, "Derivative of sin");
        assert_eq!(atom.kind, Kind::Memory);
        assert_eq!(atom.requires, ["Limits"]);
        assert_eq!((atom.question.as_str(), atom.answer.as_str()), ("d/dx sin x?", "cos x"));
        assert!(atom.memory.is_new());
    }

    #[test]
    fn a_skill_atom_and_its_review_round_trip() {
        let note = new_note(Kind::Skill, "Apply the chain rule", "Calculus", &[], Some(Bloom::Apply));
        let atom = Atom::parse("Learning/Calculus/Apply the chain rule.md", &note).unwrap();
        assert_eq!((atom.kind, atom.bloom), (Kind::Skill, Some(Bloom::Apply)));
        assert_eq!(atom.description, "What this objective asks you to be able to do.");
        let now = chrono::DateTime::parse_from_rfc3339("2026-10-29T09:00:00Z").unwrap().with_timezone(&chrono::Utc);
        let memory = Scheduler::default().review(&atom.memory, Rating::Good, now).unwrap();
        let written = props::set(&note, &memory_properties(&memory)).unwrap();
        let again = Atom::parse(&atom.path, &written).unwrap();
        assert_eq!(again.memory.reps, 1);
        assert_eq!(again.memory.last_review, Some(now));
        assert_eq!(again.memory.due.map(|d| d.timestamp()), memory.due.map(|d| d.timestamp()));
        let (a, b) = (again.memory.state.unwrap(), memory.state.unwrap());
        assert!((a.stability - b.stability).abs() < 1e-3 && (a.difficulty - b.difficulty).abs() < 1e-3);
        assert!(written.contains("# Apply the chain rule"));
        // Written in place: no keys added (which would be quoted).
        assert!(!written.contains("\"stability\""), "{written}");
        assert_eq!(written.matches("stability:").count(), 1, "{written}");
    }

    #[test]
    fn content_studied_and_predictions() {
        let note = new_note(Kind::Skill, "Trace shapes", "Makemore", &[], None).replace(
            "reps: 0\n",
            "reps: 0\ncontent:\n  - kind: video\n    source: \"https://youtu.be/TCH\"\n    range: \"01:48–32:17\"\n    minutes: 31\n    how: code along\n    before: \"Predict the shape of C[X].\"\n  - kind: explainer\n    source: \"[[Trace shapes.html]]\"\n    purpose: bridge\nknowledge: procedure\nconfusable: [\"[[Broadcasting]]\"]\nsame_as: [\"[[Other/Shapes]]\"]\n",
        );
        let atom = Atom::parse("Learning/M/Trace shapes.md", &note).unwrap();
        assert_eq!(atom.content.len(), 2);
        assert_eq!(
            (atom.content[0].kind, atom.content[0].minutes, atom.content[0].before.as_deref()),
            (ContentKind::Video, Some(31), Some("Predict the shape of C[X]."))
        );
        assert_eq!((atom.content[1].kind, atom.content[1].purpose), (ContentKind::Explainer, Some(Purpose::Bridge)));
        assert_eq!(atom.content[0].label(), "Watch https://youtu.be/TCH · 01:48–32:17");
        assert_eq!(
            (atom.knowledge, atom.confusable.clone(), atom.same_as.clone()),
            (Some(Knowledge::Procedure), vec!["Broadcasting".to_owned()], vec!["Shapes".to_owned()])
        );
        // Marked done by its key (source and range), once; the prediction
        // kept under Before, replaced when rewritten.
        assert_eq!(
            (atom.content[0].key().as_str(), atom.content[1].key().as_str()),
            ("https://youtu.be/TCH · 01:48–32:17", "[[Trace shapes.html]]")
        );
        let key = atom.content[0].key();
        let done = mark_studied(&mark_studied(&note, &key).unwrap(), &key).unwrap();
        let atom = Atom::parse("Learning/M/Trace shapes.md", &done).unwrap();
        assert!(atom.content_marked(0) && atom.studied.len() == 1 && !atom.content_marked(1));
        let predicted = with_before(&done, &key, "(32, 3, 2)");
        let predicted = with_before(&predicted, "[[Trace shapes.html]]", "Rows by index");
        let predicted = with_before(&predicted, &key, "(32, 3, 2), I think");
        let atom = Atom::parse("Learning/M/Trace shapes.md", &predicted).unwrap();
        assert_eq!(atom.before_of(0), Some("(32, 3, 2), I think"));
        assert_eq!(atom.before_of(1), Some("Rows by index"));
        // A mark of the source alone (written before keys had ranges) still counts for its only item.
        let older = Atom::parse("a.md", &mark_studied(&note, "https://youtu.be/TCH").unwrap()).unwrap();
        assert!(older.content_marked(0));
        // Two passages of one book are marked separately; a mark of the book alone names neither.
        let book = note
            .replace(
                "source: \"https://youtu.be/TCH\"\n    range: \"01:48–32:17\"",
                "source: \"[[B&H.pdf]]\"\n    range: \"§5.5, pp. 218–222\"",
            )
            .replace("source: \"[[Trace shapes.html]]\"\n    purpose: bridge", "source: \"[[B&H.pdf]]\"\n    range: \"§5.6\"");
        let two = Atom::parse("a.md", &book).unwrap();
        let first = Atom::parse("a.md", &mark_studied(&book, &two.content[0].key()).unwrap()).unwrap();
        assert!(first.content_marked(0) && !first.content_marked(1));
        let bare = Atom::parse("a.md", &mark_studied(&book, "[[B&H.pdf]]").unwrap()).unwrap();
        assert!(!bare.content_marked(0) && !bare.content_marked(1));
        assert_eq!(atom.description, "What this objective asks you to be able to do.");
        assert_eq!(predicted.matches("## Before").count(), 1);
        // Written back as a list; an `explainer:` alone is a list of one.
        let yaml = content_yaml(&atom.content);
        let rewritten = crate::props::set_raw(&note, "content", &yaml).unwrap();
        assert_eq!(Atom::parse("a.md", &rewritten).unwrap().content, atom.content);
        let old = new_note(Kind::Skill, "Limits", "Calculus", &[], None).replace("reps: 0\n", "reps: 0\nexplainer: \"[[Limits.html]]\"\n");
        let old = Atom::parse("a.md", &old).unwrap();
        assert_eq!((old.content.len(), old.content[0].kind, old.explainer.as_deref()), (1, ContentKind::Explainer, Some("Limits.html")));
        // Skipped.
        let at = chrono::DateTime::parse_from_rfc3339("2026-11-02T10:00:00Z").unwrap().with_timezone(&Utc);
        let skipped = props::set(&note, &skip_properties(at)).unwrap();
        assert_eq!(Atom::parse("a.md", &skipped).unwrap().skipped, Some(at));
    }

    #[test]
    fn other_notes_are_not_atoms() {
        assert!(Atom::parse("a.md", "# Just a note\n").is_none());
        assert!(Atom::parse("a.md", "---\ntype: lesson\n---\n").is_none());
        assert_eq!(Bloom::parse("Analyse"), Some(Bloom::Analyze));
    }
}
