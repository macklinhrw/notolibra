//! Test atoms: quizzes, diagnostics and placements, which measure skill
//! atoms beside assignments and evidence from conversation
//! (`crate::history`); skills are learned from their content, not reviewed
//! as flashcards. A test is taken once: a later quiz on the same skill is a
//! new test atom with new questions, so the learner is measured on the
//! skill rather than on remembered answers.
//!
//! - **A placement** (`kind: placement`, November 2, 2026) asks where the
//!   learner should start; a diagnostic is the lesson's first placement.
//!   Both count as evidence like any test (reversing November 1's rule
//!   that a diagnostic adds nothing).
//! - **A re-check** is a quiz with `recheck: true` and `targets:` (free
//!   text: the parts it aims at, as the answers' states showed them),
//!   queued by the tutor after an occasion that left a skill not mastered.
//! - **A practice** (`kind: practice`, November 2, 2026) is a short
//!   exercise inside a skill's study, right after the content item it
//!   names in `after:` (that item's key, `atom::Content::key`): ten minutes
//!   at most, after ten minutes of study or more (`crate::practice`).
//!   It is practice, not measurement: it never counts toward mastery and
//!   gives the skill no FSRS review. A practice with a miss gets its own
//!   review schedule (FSRS, kept in its note as an atom's is), and a
//!   review (`review_of:`) asks its missed questions again. The tutor
//!   hears of a practice only when there is something to correct.
//!
//! ```markdown
//! ---
//! type: test-atom
//! lesson: "[[Calculus]]"
//! kind: quiz                    # quiz, diagnostic, placement or practice
//! after: "[[S02 Cheat Sheet]] · § Math"   # a practice: the content item it follows
//! recheck: true                 # a re-check (a quiz), with the parts it aims at:
//! targets: ["reused nodes' gradients accumulate"]
//! tests: ["[[Apply the chain rule]]"]
//! status: pending               # pending, started, grading or taken
//! started: null
//! taken: null
//! score: null                   # 0 to 1, once taken
//! ---
//! # Quiz: Apply the chain rule
//!
//! ## Question 1
//! …                             (crate::question)
//! ```
//!
//! **Grading** ([`grade`]): each skill a test covers gets one FSRS review
//! once every answer has a grade, rated from its questions' grades (from 0
//! to 1) weighted by difficulty, lucky answers left out ([`rating`]):
//! under 50% Again, under 75% Hard, under 100% Good, all correct Easy if
//! the questions averaged difficulty 3.5 or more, else Good. Questions with
//! no objective count for the test's only skill.
//! A finished test whose free-response or code answers wait for the
//! tutor's (or the learner's) grade is `grading` until the last one lands
//! (`crate::grading`).

use crate::atom::Bloom;
use crate::props::{Props, body, link, link_name};
use crate::question::{self, Question};
use crate::schedule::{Memory, Rating};
use chrono::{DateTime, Utc};
use note_model::frontmatter::json_string;

/// Test atoms' folder under the lesson's `Atoms` folder
/// (`crate::atoms_folder`): quizzes, diagnostics and placements alike.
pub const FOLDER: &str = "Quizzes";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestKind {
    /// After an explainer: does the learner have the skill now?
    Quiz,
    /// Before or across skills: where the edges of what they know are
    /// (the lesson's first placement).
    Diagnostic,
    /// Where should this learner start? Asked question by question where an
    /// answer settles the most.
    Placement,
    /// A short exercise right after a content item, inside a skill's study.
    Practice,
}

impl TestKind {
    pub const ALL: [TestKind; 4] = [TestKind::Quiz, TestKind::Diagnostic, TestKind::Placement, TestKind::Practice];

    pub fn id(self) -> &'static str {
        match self {
            TestKind::Quiz => "quiz",
            TestKind::Diagnostic => "diagnostic",
            TestKind::Placement => "placement",
            TestKind::Practice => "practice",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TestKind::Quiz => "Quiz",
            TestKind::Diagnostic => "Diagnostic",
            TestKind::Placement => "Placement",
            TestKind::Practice => "Practice",
        }
    }

    pub fn parse(text: &str) -> Option<TestKind> {
        TestKind::ALL.into_iter().find(|k| k.id() == text.trim())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Pending,
    Started,
    /// Finished, its free-response or code answers waiting for grades.
    Grading,
    /// Finished and scored.
    Taken,
}

impl Status {
    pub fn id(self) -> &'static str {
        match self {
            Status::Pending => "pending",
            Status::Started => "started",
            Status::Grading => "grading",
            Status::Taken => "taken",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Status::Pending => "Not taken",
            Status::Started => "Started",
            Status::Grading => "Waiting for grades",
            Status::Taken => "Taken",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TestAtom {
    pub path: String,
    pub title: String,
    pub kind: TestKind,
    /// The skills it tests, by name.
    pub tests: Vec<String>,
    pub status: Status,
    pub started: Option<DateTime<Utc>>,
    pub taken: Option<DateTime<Utc>>,
    pub score: Option<f32>,
    pub questions: Vec<Question>,
    /// A re-check (`recheck: true`), queued by the tutor.
    pub recheck: bool,
    /// What a re-check aims at (`targets`), as written.
    pub targets: Vec<String>,
    /// A practice's content item (`after`): its key, as written.
    pub after: Option<String>,
    /// A practice review's practice, by name (`review_of`): the questions
    /// a practice missed, asked again (`crate::practice`).
    pub review_of: Option<String>,
    /// A missed practice's review schedule (FSRS), as an atom's is kept.
    pub memory: Memory,
}

impl TestAtom {
    pub fn parse(path: &str, content: &str) -> Option<TestAtom> {
        let props = Props::read(content);
        if props.text("type") != Some("test-atom") {
            return None;
        }
        let title = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".md").to_owned();
        Some(TestAtom {
            path: path.to_owned(),
            title,
            kind: props.text("kind").and_then(TestKind::parse).unwrap_or(TestKind::Quiz),
            tests: props.list("tests").iter().map(|t| link_name(t)).filter(|t| !t.is_empty()).collect(),
            status: match props.text("status") {
                Some("taken") => Status::Taken,
                Some("grading") => Status::Grading,
                Some("started") => Status::Started,
                _ => Status::Pending,
            },
            started: props.time("started"),
            taken: props.time("taken"),
            score: props.number("score").map(|s| s.clamp(0., 1.) as f32),
            questions: question::sections(body(content)).into_iter().map(|s| s.question).collect(),
            recheck: props.bool("recheck").unwrap_or(false),
            targets: props.list("targets"),
            after: props.text("after").map(str::trim).filter(|a| !a.is_empty()).map(str::to_owned),
            review_of: props.text("review_of").map(link_name).filter(|r| !r.is_empty()),
            memory: crate::atom::memory_of(&props),
        })
    }

    /// Minutes to set aside for it: its questions' `time`s, and
    /// [`DEFAULT_QUESTION_MINUTES`] for each question without one. A
    /// placement asks only some of its candidates and stops at its time
    /// budget ([`crate::placement::BUDGET_SECONDS`]), so it takes at most that.
    pub fn minutes(&self) -> u32 {
        let seconds: u32 = self
            .questions
            .iter()
            .filter(|q| q.is_supported() && !q.is_answered())
            .map(|q| q.time.unwrap_or(DEFAULT_QUESTION_MINUTES * 60))
            .sum();
        let seconds = if self.kind == TestKind::Placement { seconds.min(crate::placement::BUDGET_SECONDS) } else { seconds };
        seconds.div_ceil(60)
    }

    /// A practice (or a practice's review): a short exercise, not a check.
    pub fn is_practice(&self) -> bool {
        self.kind == TestKind::Practice
    }

    /// A practice's review: its missed questions asked again.
    pub fn is_review(&self) -> bool {
        self.is_practice() && self.review_of.is_some()
    }

    /// Still to be taken (not finished).
    pub fn is_open(&self) -> bool {
        matches!(self.status, Status::Pending | Status::Started)
    }

    /// Finished, with answers waiting for grades.
    pub fn is_grading(&self) -> bool {
        self.status == Status::Grading
    }

    /// The questions answered and waiting for a grade.
    pub fn waiting(&self) -> Vec<usize> {
        self.questions.iter().enumerate().filter(|(_, q)| q.waits_for_grade()).map(|(i, _)| i).collect()
    }

    /// Every question it can ask is answered and graded.
    pub fn all_graded(&self) -> bool {
        self.questions.iter().filter(|q| q.is_supported()).all(|q| q.grade().is_some())
    }

    /// The question each one tests: its own objective, else the test's only skill.
    pub fn objective_of<'a>(&'a self, question: &'a Question) -> Option<&'a str> {
        if !question.objective.is_empty() {
            Some(&question.objective)
        } else if self.tests.len() == 1 {
            Some(&self.tests[0])
        } else {
            None
        }
    }

    /// The first question it can ask that isn't answered yet.
    pub fn next_question(&self) -> Option<usize> {
        self.questions.iter().position(|q| q.is_supported() && !q.is_answered())
    }

    /// The share of its graded questions it got right, weighted by difficulty.
    pub fn score_now(&self) -> Option<f32> {
        weighted(self.questions.iter().filter(|q| q.is_supported()))
    }
}

/// The time a question without `time` is given in the day's plan.
pub const DEFAULT_QUESTION_MINUTES: u32 = 2;

/// A skill's result in a test.
#[derive(Clone, Debug, PartialEq)]
pub struct Grade {
    pub skill: String,
    /// The questions' grades added up (a half-right answer counts 0.5).
    pub correct: f32,
    pub answered: usize,
    /// Weighted by difficulty, 0 to 1.
    pub score: f32,
    pub rating: Rating,
}

fn weighted<'a>(questions: impl Iterator<Item = &'a Question>) -> Option<f32> {
    let (mut right, mut total) = (0., 0.);
    for q in questions {
        if let Some(grade) = q.grade() {
            let w = f32::from(q.difficulty);
            total += w;
            right += w * grade;
        }
    }
    (total > 0.).then(|| right / total)
}

/// Today's bands (October 30, 2026): an occasion's evidence-weighted grade,
/// `score`, as an FSRS rating; all right is Easy only when the questions
/// averaged difficulty 3.5 or more.
pub fn rating(score: f32, mean_difficulty: f32) -> Rating {
    if score < 0.5 {
        Rating::Again
    } else if score < 0.75 {
        Rating::Hard
    } else if score < 1. - 1e-6 || mean_difficulty < 3.5 {
        Rating::Good
    } else {
        Rating::Easy
    }
}

/// A question's grade counts toward the rating: graded, and not lucky.
fn rated(q: &Question) -> bool {
    q.is_supported() && q.grade().is_some() && q.response.as_ref().and_then(|r| r.state) != Some(crate::measure::State::Lucky)
}

/// One grade per skill the test's graded questions cover.
pub fn grade(test: &TestAtom) -> Vec<Grade> {
    let mut skills: Vec<String> = Vec::new();
    for q in test.questions.iter().filter(|q| rated(q)) {
        if let Some(objective) = test.objective_of(q)
            && !skills.iter().any(|s| crate::props::same_name(s, objective))
        {
            skills.push(objective.to_owned());
        }
    }
    skills
        .into_iter()
        .filter_map(|skill| {
            let mine: Vec<&Question> = test
                .questions
                .iter()
                .filter(|q| rated(q) && test.objective_of(q).is_some_and(|o| crate::props::same_name(o, &skill)))
                .collect();
            let score = weighted(mine.iter().copied())?;
            let correct = mine.iter().filter_map(|q| q.grade()).sum::<f32>();
            let mean_difficulty = mine.iter().map(|q| f32::from(q.difficulty)).sum::<f32>() / mine.len() as f32;
            Some(Grade { skill, correct, answered: mine.len(), score, rating: rating(score, mean_difficulty) })
        })
        .collect()
}

/// The properties that make a quiz a re-check aimed at `targets` (for
/// `props::set` on a new test's note).
pub fn recheck_properties(targets: &[String]) -> Vec<(&'static str, note_model::frontmatter::PropertyValue)> {
    use note_model::frontmatter::PropertyValue;
    vec![
        ("recheck", PropertyValue::Bool(true)),
        ("targets", PropertyValue::List(targets.iter().map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()).collect())),
    ]
}

/// A new test's note: its questions, or one template question per skill
/// for a test written by hand.
pub fn new_note(kind: TestKind, title: &str, lesson: &str, skills: &[(String, Option<Bloom>)], questions: Option<&str>) -> String {
    let tests = skills.iter().map(|(s, _)| json_string(&link(s))).collect::<Vec<_>>().join(", ");
    let mut out = format!(
        "---\ntype: test-atom\nlesson: {}\nkind: {}\ntests: [{tests}]\nstatus: pending\nstarted: null\ntaken: null\nscore: null\n---\n# {title}\n\n",
        json_string(&link(lesson)),
        kind.id()
    );
    match questions {
        Some(questions) => out.push_str(questions),
        None => {
            for (i, (skill, bloom)) in skills.iter().enumerate() {
                if i > 0 {
                    out.push('\n');
                }
                out.push_str(&question::template(i + 1, skill, *bloom));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::question::{Response, with_response};

    fn quiz() -> String {
        let questions = "## Question 1\n\n- type: multiple-choice\n- difficulty: 2\n\nEasy one?\n\n- [x] Yes\n- [ ] No\n\n## Question 2\n\n- type: multiple-choice\n- difficulty: 4\n\nHard one?\n\n- [ ] Yes\n- [x] No\n";
        new_note(TestKind::Quiz, "Quiz: Chain rule", "Calculus", &[("Chain rule".into(), Some(Bloom::Apply))], Some(questions))
    }

    fn answer(text: &str, index: usize, chosen: usize, correct: bool) -> String {
        let body_start = text.len() - body(text).len();
        let response = Response::choice(chosen, correct, 10, "thinking".into());
        format!("{}{}", &text[..body_start], with_response(body(text), index, &response).unwrap())
    }

    #[test]
    fn a_quiz_reads_back_and_is_graded_by_difficulty() {
        let text = quiz();
        let test = TestAtom::parse("Learning/Calculus/Atoms/Quizzes/Quiz.md", &text).unwrap();
        assert_eq!((test.kind, test.status, test.tests.clone()), (TestKind::Quiz, Status::Pending, vec!["Chain rule".to_owned()]));
        assert_eq!(test.questions.len(), 2);
        assert_eq!(test.next_question(), Some(0));
        assert!(grade(&test).is_empty());

        // The easy one right, the hard one wrong: 2 of 6 by weight.
        let text = answer(&answer(&text, 0, 0, true), 1, 0, false);
        let test = TestAtom::parse("Learning/Calculus/Atoms/Quizzes/Quiz.md", &text).unwrap();
        assert_eq!(test.next_question(), None);
        let grades = grade(&test);
        assert_eq!(grades.len(), 1);
        assert_eq!(
            (grades[0].skill.as_str(), grades[0].correct, grades[0].answered, grades[0].rating),
            ("Chain rule", 1., 2, Rating::Again)
        );
        assert!((grades[0].score - 2. / 6.).abs() < 1e-6);
        assert_eq!(test.questions[0].response.as_ref().map(|r| r.thoughts.as_str()), Some("thinking"));
    }

    #[test]
    fn ratings_from_scores() {
        let rated = |answers: &[(usize, bool)]| {
            let mut text = quiz();
            for (i, (chosen, correct)) in answers.iter().enumerate() {
                text = answer(&text, i, *chosen, *correct);
            }
            grade(&TestAtom::parse("t.md", &text).unwrap())[0].rating
        };
        assert_eq!(rated(&[(1, false), (1, true)]), Rating::Hard, "4 of 6");
        assert_eq!(rated(&[(0, true), (1, true)]), Rating::Good, "all right, mean difficulty 3");
        // A template test: one question per skill, objectives named.
        let text = new_note(TestKind::Diagnostic, "Diagnostic", "Calculus", &[("A".into(), None), ("B".into(), None)], None);
        let test = TestAtom::parse("d.md", &text).unwrap();
        assert_eq!(test.questions.iter().map(|q| q.objective.as_str()).collect::<Vec<_>>(), ["A", "B"]);
        assert_eq!(test.minutes(), 4, "two questions without a time");
        // A lucky answer is left out of the rating: the other one decides it.
        let lucky = answer(&answer(&quiz(), 0, 1, false), 1, 1, true);
        let start = lucky.len() - body(&lucky).len();
        let lucky = format!(
            "{}{}",
            &lucky[..start],
            crate::question::with_diagnosis(body(&lucky), 1, Some(crate::measure::State::Lucky), None).unwrap()
        );
        let grades = grade(&TestAtom::parse("t.md", &lucky).unwrap());
        assert_eq!((grades[0].answered, grades[0].rating), (1, Rating::Again));
    }

    #[test]
    fn placements_and_rechecks_read_back() {
        let text = new_note(TestKind::Placement, "Placement", "Calculus", &[("A".into(), None)], None)
            .replace("status: pending", "status: pending\nrecheck: true\ntargets: [\"reused nodes\", \"the sign\"]");
        let test = TestAtom::parse("p.md", &text).unwrap();
        assert_eq!(
            (test.kind, test.recheck, test.targets.clone()),
            (TestKind::Placement, true, vec!["reused nodes".to_owned(), "the sign".to_owned()])
        );
        assert_eq!(TestKind::parse("diagnostic"), Some(TestKind::Diagnostic));
        assert!(!TestAtom::parse("q.md", &quiz()).unwrap().recheck);
        let written = crate::props::set(&quiz(), &recheck_properties(&["the sign".into()])).unwrap();
        let test = TestAtom::parse("q.md", &written).unwrap();
        assert_eq!((test.recheck, test.targets.clone()), (true, vec!["the sign".to_owned()]));
    }
}
