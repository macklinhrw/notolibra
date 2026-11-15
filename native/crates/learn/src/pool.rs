//! Question pools (docs/learn-pipeline.md, "The question pool"): an
//! objective's questions in `Research/Questions/<objective>.md`, which
//! diagnostics and quizzes are drawn from, after PathBuilder's
//! expert-validated bank: human-written questions first (textbooks, exams,
//! courses), then adaptations that keep the objective, Bloom level and
//! difficulty, then original ones; each verified before use and kept with
//! its source.
//!
//! ```markdown
//! ---
//! type: question-pool
//! lesson: "[[Calculus]]"
//! objective: "[[Apply the chain rule]]"
//! ---
//! # Questions: Apply the chain rule
//!
//! ## Q1
//!
//! - type: multiple-choice
//! - objective: [[Apply the chain rule]]
//! - bloom: apply
//! - difficulty: 3
//! - source: "[[Research/Sources/Stewart Calculus#Exercise 3.4.12]]"
//! - provenance: adapted
//! - adapted: "multiple choice from an open exercise"
//! - verified: 2026-10-30
//! - used: "[[Quiz Apply the chain rule]]"
//! - for: practice             # set aside for practices (crate::practice)
//!
//! What is dy/dx for y = sin(3x²)?
//!
//! - [ ] cos(3x²) ← misconception: forgot the inner derivative
//! - [x] 6x·cos(3x²)
//!
//! ### Solution
//! …
//! ### Explanation
//! …
//! ```

use crate::props::{Props, body, link, link_name, same_name};
#[cfg(test)]
use crate::question::Kind;
use crate::question::{self, Question};
use note_model::frontmatter::json_string;

/// Pools' folder inside a lesson's.
pub const FOLDER: &str = "Research/Questions";

/// Where the provenance of a question is from, most preferred first.
pub const PROVENANCE: [&str; 5] = ["textbook", "exam", "course", "adapted", "original"];

/// Fields that belong to the pool and not to a test's copy of a question.
const POOL_ONLY: [&str; 7] = ["provenance", "adapted", "verified", "repaired", "rejected", "used", "for"];

/// An objective's pool: its note and its questions.
#[derive(Clone, Debug, PartialEq)]
pub struct Pool {
    pub path: String,
    pub objective: String,
    pub questions: Vec<PoolQuestion>,
}

impl Pool {
    /// Verified questions never used, for checks (not those set aside for
    /// practices).
    pub fn ready(&self) -> usize {
        self.questions.iter().filter(|q| q.is_ready() && !q.practice).count()
    }

    /// Verified practice questions never used (`for: practice`).
    pub fn ready_practice(&self) -> usize {
        self.questions.iter().filter(|q| q.is_ready() && q.practice).count()
    }
}

/// One pool question: its id (its heading), the question, and where it
/// stands.
#[derive(Clone, Debug, PartialEq)]
pub struct PoolQuestion {
    pub id: String,
    pub question: Question,
    pub verified: bool,
    pub rejected: bool,
    /// The test it was used in, if any.
    pub used: Option<String>,
    /// Set aside for practices (`for: practice`, `crate::practice`): the
    /// source's own exercises, kept out of checks so measuring questions
    /// aren't spent on practice.
    pub practice: bool,
    /// Its section as written.
    pub text: String,
}

impl PoolQuestion {
    /// Verified, not rejected and never used: ready for a test.
    pub fn is_ready(&self) -> bool {
        self.verified && !self.rejected && self.used.is_none()
    }
}

/// A pool note's path for `objective`, in `lesson_folder`.
pub fn path(lesson_folder: &str, objective: &str) -> String {
    format!("{}/{FOLDER}/{}.md", lesson_folder.trim_end_matches('/'), crate::props::file_title(objective))
}

/// A new, empty pool note.
pub fn new_note(lesson: &str, objective: &str) -> String {
    format!(
        "---\ntype: question-pool\nlesson: {}\nobjective: {}\n---\n# Questions: {objective}\n",
        json_string(&link(lesson)),
        json_string(&link(objective))
    )
}

/// Whether `content` is a pool note, and its objective.
pub fn objective_of(content: &str) -> Option<String> {
    let props = Props::read(content);
    (props.text("type") == Some("question-pool")).then(|| props.text("objective").map(link_name).unwrap_or_default())
}

/// The pool's questions.
pub fn questions(content: &str) -> Vec<PoolQuestion> {
    let text = body(content);
    question::sections(text)
        .into_iter()
        .map(|s| {
            let q = s.question;
            PoolQuestion {
                id: q.heading.clone(),
                verified: q.field("verified").is_some(),
                rejected: q.field("rejected").is_some(),
                used: q.field("used").map(link_name),
                practice: q.field(crate::practice::POOL_FIELD) == Some("practice"),
                text: text[s.range].to_owned(),
                question: q,
            }
        })
        .collect()
}

/// Why a new question can't join the pool, if it can't.
fn problem(q: &Question) -> Option<String> {
    // Each type's own parts (question::Question::problem).
    if let Some(why) = q.problem() {
        return Some(why);
    }
    if q.source.is_none() {
        return Some(format!("{}: every pool question needs a `source:` the learner can follow.", q.heading));
    }
    match q.field("provenance") {
        Some(p) if PROVENANCE.contains(&p) => {}
        _ => return Some(format!("{}: `provenance:` is one of {}.", q.heading, PROVENANCE.join(", "))),
    }
    if q.field("provenance") == Some("adapted") && q.field("adapted").is_none() {
        return Some(format!("{}: an adapted question says what changed in `adapted:`.", q.heading));
    }
    // Multiple choice needs the reference path; the other types' `### Answer` is it.
    if q.kind.graded_by_app() && q.solution.trim().is_empty() {
        return Some(format!("{}: it needs a `### Solution`, step by step.", q.heading));
    }
    if q.explanation.trim().is_empty() {
        return Some(format!("{}: it needs an `### Explanation`.", q.heading));
    }
    if q.field("verified").is_some() {
        return Some(format!("{}: leave `verified:` out; the verifier sets it.", q.heading));
    }
    if let Some(other) = q.field(crate::practice::POOL_FIELD).filter(|f| *f != "practice") {
        return Some(format!(
            "{}: `for:` is practice (a question set aside for practices), not {other}; leave it out for a check's question.",
            q.heading
        ));
    }
    None
}

/// `content` (a pool note) with `sections` (one or more `##` questions)
/// added, each renamed `Q<n>` after the pool's last and given the pool's
/// objective when it names none. Returns the new note and the new ids.
pub fn add(content: &str, sections: &str, objective: &str) -> Result<(String, Vec<String>), String> {
    let found = question::sections(sections);
    if found.is_empty() {
        return Err("No questions found: each is a `## ` section with a `- type:` field (multiple-choice with `- [ ]`/`- [x]` options, free-response or code).".into());
    }
    if let Some(why) = found.iter().find_map(|s| problem(&s.question)) {
        return Err(why);
    }
    if let Some(other) = found.iter().find(|s| !s.question.objective.is_empty() && !same_name(&s.question.objective, objective)) {
        return Err(format!(
            "{}: its objective is [[{}]], but this is the pool of [[{objective}]].",
            other.question.heading, other.question.objective
        ));
    }
    let mut next =
        questions(content).iter().filter_map(|q| q.id.strip_prefix('Q').and_then(|n| n.parse::<usize>().ok())).max().unwrap_or(0) + 1;
    let mut out = content.trim_end().to_owned();
    let mut ids = Vec::new();
    for s in found {
        let id = format!("Q{next}");
        next += 1;
        let mut text = sections[s.range].trim().to_owned();
        // Its heading becomes its id.
        let heading_end = text.find('\n').unwrap_or(text.len());
        text.replace_range(..heading_end, &format!("## {id}"));
        if s.question.objective.is_empty() {
            text = with_field(&text, "objective", &link(objective));
        }
        out.push_str("\n\n");
        out.push_str(&text);
        ids.push(id);
    }
    out.push('\n');
    Ok((out, ids))
}

/// A question's section with `- key: value` added after its last field
/// (or replacing the field when it has one).
pub fn with_field(section: &str, key: &str, value: &str) -> String {
    let mut lines: Vec<String> = section.lines().map(str::to_owned).collect();
    let field = format!("- {key}: {value}");
    let prefix = format!("- {key}:");
    // The fields are the `- key: value` lines right after the heading (blank lines allowed before the prompt).
    let mut last = 0;
    for (i, line) in lines.iter().enumerate().skip(1) {
        let t = line.trim();
        if t.is_empty() {
            if last > 0 {
                break;
            }
            continue;
        }
        if t.starts_with("- ") && !t.starts_with("- [") && t.contains(':') {
            if t.starts_with(&prefix) {
                lines[i] = field;
                return lines.join("\n");
            }
            last = i;
        } else {
            break;
        }
    }
    let at = if last == 0 { 1 } else { last + 1 };
    if last == 0 {
        lines.insert(at, String::new());
        lines.insert(at + 1, field);
    } else {
        lines.insert(at, field);
    }
    lines.join("\n")
}

/// `content` with the questions `ids` marked as used in `test`.
pub fn mark_used(content: &str, ids: &[String], test: &str) -> String {
    let start = content.len() - body(content).len();
    let text = body(content);
    let mut out = content[..start].to_owned();
    let mut at = 0;
    for s in question::sections(text) {
        out.push_str(&text[at..s.range.start]);
        let section = &text[s.range.clone()];
        if ids.iter().any(|id| id == &s.question.heading) {
            let trailing = &section[section.trim_end().len()..];
            out.push_str(&with_field(section.trim_end(), "used", &json_string(&link(test))));
            out.push_str(trailing);
        } else {
            out.push_str(section);
        }
        at = s.range.end;
    }
    out.push_str(&text[at..]);
    out
}

/// A pool question as a test's question `number`: the pool's own fields
/// dropped, its place in the pool kept (`pool`), everything else as written
/// (its source, solution and misconceptions included, for the tutor).
pub fn test_section(pool_path: &str, q: &PoolQuestion, number: usize) -> String {
    let mut lines: Vec<&str> = Vec::new();
    for (i, line) in q.text.lines().enumerate() {
        if i == 0 {
            continue;
        }
        let t = line.trim();
        let pool_field = POOL_ONLY.iter().any(|k| t.starts_with(&format!("- {k}:")));
        if !pool_field {
            lines.push(line);
        }
    }
    let target = format!("{}#{}", pool_path.trim_end_matches(".md"), q.id);
    let section = format!("## Question {number}\n{}", lines.join("\n"));
    with_field(section.trim_end(), "pool", &json_string(&format!("[[{target}]]")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUESTIONS: &str = "## Chain rule one\n\n- type: multiple-choice\n- bloom: apply\n- difficulty: 3\n- source: \"[[Research/Sources/Stewart#Exercise 3.4.12]]\"\n- provenance: adapted\n- adapted: \"multiple choice\"\n\nWhat is dy/dx for y = sin(3x²)?\n\n- [ ] cos(3x²) ← misconception: forgot the inner derivative\n- [x] 6x·cos(3x²)\n- [ ] 6x·sin(3x²) ← misconception: differentiated sin as sin\n\n### Solution\n\n1. Outer. 2. Inner. 3. Multiply.\n\n### Explanation\n\nOuter times inner.\n";

    #[test]
    fn questions_join_a_pool_with_ids_and_are_checked() {
        let pool = new_note("Calculus", "Apply the chain rule");
        assert_eq!(objective_of(&pool).as_deref(), Some("Apply the chain rule"));
        let (pool, ids) = add(&pool, QUESTIONS, "Apply the chain rule").unwrap();
        assert_eq!(ids, ["Q1"]);
        let (pool, ids) = add(&pool, QUESTIONS, "Apply the chain rule").unwrap();
        assert_eq!(ids, ["Q2"]);
        let found = questions(&pool);
        assert_eq!(found.len(), 2);
        let q = &found[0].question;
        assert_eq!(
            (q.objective.as_str(), q.source.as_deref(), q.field("provenance")),
            ("Apply the chain rule", Some("[[Research/Sources/Stewart#Exercise 3.4.12]]"), Some("adapted"))
        );
        assert_eq!(q.misconceptions, [Some("forgot the inner derivative".to_owned()), None, Some("differentiated sin as sin".to_owned())]);
        assert!(matches!(&q.kind, Kind::MultipleChoice { options, correct: 1 } if options[0] == "cos(3x²)"));
        assert_eq!(q.solution, "1. Outer. 2. Inner. 3. Multiply.");
        assert!(!found[0].is_ready(), "not verified yet");
        // Refused: no source; wrong objective.
        assert!(
            add(&pool, &QUESTIONS.replace("- source: \"[[Research/Sources/Stewart#Exercise 3.4.12]]\"\n", ""), "Apply the chain rule")
                .unwrap_err()
                .contains("source")
        );
        assert!(
            add(&pool, &QUESTIONS.replace("- bloom", "- objective: [[Other]]\n- bloom"), "Apply the chain rule")
                .unwrap_err()
                .contains("Other")
        );
    }

    #[test]
    fn free_response_and_code_questions_join_a_pool() {
        let text = "## Why\n\n- type: free-response\n- bloom: understand\n- difficulty: 3\n- time: 5m\n- source: \"[[Research/Sources/Karpathy#Backprop]]\"\n- provenance: course\n\nWhy multiply?\n\n### Answer\n\nThe chain rule.\n\n### Rubric\n\n- Chain rule (1).\n\n### Explanation\n\nUpstream times local.\n\n## Neuron\n\n- type: code\n- bloom: apply\n- difficulty: 4\n- language: python\n- file: Exercises/neuron.py\n- check: python3 check_neuron.py\n- source: \"[[Research/Sources/Karpathy#Neuron]]\"\n- provenance: adapted\n- adapted: \"made a file exercise\"\n\nWrite the neuron.\n\n### Starter\n\n```python\nclass Neuron:\n    pass\n```\n\n### Answer\n\n```python\nclass Neuron:\n    def __call__(self, x):\n        return x\n```\n\n### Explanation\n\nA weighted sum.\n";
        let (pool, ids) = add(&new_note("Calculus", "Backprop"), text, "Backprop").unwrap();
        assert_eq!(ids, ["Q1", "Q2"]);
        let found = questions(&pool);
        assert_eq!(found[0].question.kind, Kind::FreeResponse);
        assert!(
            matches!(&found[1].question.kind, Kind::Code { file, starter, .. } if file == "Exercises/neuron.py" && starter == "class Neuron:\n    pass\n")
        );
        // A free response with no rubric, a code question with no starter: refused.
        assert!(add(&pool, &text.replace("### Rubric\n\n- Chain rule (1).\n\n", ""), "Backprop").unwrap_err().contains("Rubric"));
        assert!(
            add(&pool, &text.replace("### Starter\n\n```python\nclass Neuron:\n    pass\n```\n\n", ""), "Backprop")
                .unwrap_err()
                .contains("Starter")
        );
        assert!(add(&pool, &text.replace("type: code", "type: essay"), "Backprop").unwrap_err().contains("essay"));
    }

    #[test]
    fn verified_questions_are_used_once_and_copied_into_tests() {
        let (pool, _) =
            add(&new_note("Calculus", "Apply the chain rule"), &format!("{QUESTIONS}\n{QUESTIONS}"), "Apply the chain rule").unwrap();
        let pool = pool.replace("- adapted: \"multiple choice\"", "- adapted: \"multiple choice\"\n- verified: 2026-10-30");
        assert!(questions(&pool).iter().all(PoolQuestion::is_ready));
        let used = mark_used(&pool, &["Q2".to_owned()], "Quiz Apply the chain rule");
        let found = questions(&used);
        assert_eq!((found[0].used.as_deref(), found[1].used.as_deref()), (None, Some("Quiz Apply the chain rule")));
        assert!(found[0].is_ready() && !found[1].is_ready());
        assert_eq!(used.matches("- used:").count(), 1);
        // A test's copy drops the pool's fields and points back to the pool.
        let copy = test_section("Learning/Calculus/Research/Questions/Apply the chain rule.md", &found[0], 1);
        assert!(copy.starts_with("## Question 1\n"));
        assert!(
            !copy.contains("provenance") && !copy.contains("verified") && copy.contains("- source:") && copy.contains("← misconception")
        );
        assert!(copy.contains("- pool: \"[[Learning/Calculus/Research/Questions/Apply the chain rule#Q1]]\""));
        let parsed = question::sections(&copy);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].question.solution, "1. Outer. 2. Inner. 3. Multiply.");
    }
}
