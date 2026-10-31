//! Skill and memory atoms: notes in a lesson's folder.
//!
//! ```markdown
//! ---
//! type: skill-atom            # or memory-atom
//! lesson: "[[Calculus]]"
//! bloom: apply                # skill atoms: remember … create
//! explainer: "[[Apply the chain rule.html]]"  # skill atoms: their content (a name, or a vault path)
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
//! (an HTML explainer, `explainer`, else `<title>.html` in the lesson's
//! folder) and measured only by test atoms (`crate::test_atom`): each test
//! that covers it is one FSRS review. **Memory atoms** are flashcards,
//! reviewed by recall.

use crate::props::{Props, body, link, link_name, link_target, time_value};
use crate::schedule::Memory;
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
    pub evidence: u32,
}

impl Atom {
    /// The note at `path` (vault-relative) if it is an atom.
    pub fn parse(path: &str, content: &str) -> Option<Atom> {
        let props = Props::read(content);
        let kind = Kind::parse(props.text("type")?)?;
        let title = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".md").to_owned();
        let sections = Sections::of(body(content));
        let state = match (props.number("stability"), props.number("difficulty")) {
            (Some(stability), Some(difficulty)) if stability > 0. => {
                Some(MemoryState { stability: stability as f32, difficulty: difficulty as f32, stability_fast: props.number("stability_fast").unwrap_or(stability) as f32 })
            }
            _ => None,
        };
        Some(Atom {
            path: path.to_owned(),
            title,
            kind,
            bloom: props.text("bloom").and_then(Bloom::parse),
            requires: props.list("requires").iter().map(|r| link_name(r)).filter(|r| !r.is_empty()).collect(),
            explainer: props.text("explainer").map(link_target).filter(|e| !e.is_empty()),
            question: sections.get("question"),
            answer: sections.get("answer"),
            description: sections.lead,
            memory: Memory {
                state,
                last_review: props.time("last_review"),
                due: props.time("due"),
                reps: props.number("reps").unwrap_or(0.).max(0.) as u32,
                lapses: props.number("lapses").unwrap_or(0.).max(0.) as u32,
            },
            last_score: props.number("last_score").map(|n| n.clamp(0., 1.) as f32),
            evidence: props.number("evidence").unwrap_or(0.).max(0.) as u32,
        })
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
    fn other_notes_are_not_atoms() {
        assert!(Atom::parse("a.md", "# Just a note\n").is_none());
        assert!(Atom::parse("a.md", "---\ntype: lesson\n---\n").is_none());
        assert_eq!(Bloom::parse("Analyse"), Some(Bloom::Analyze));
    }
}
