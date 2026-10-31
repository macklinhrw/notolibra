//! Test atoms: quizzes and diagnostics, the only way a skill atom's
//! mastery is measured (skill atoms are learned from their explainers, not
//! reviewed as flashcards). A test is taken once: a later quiz on the same
//! skill is a new test atom with new questions, so the learner is measured
//! on the skill rather than on remembered answers.
//!
//! ```markdown
//! ---
//! type: test-atom
//! lesson: "[[Calculus]]"
//! kind: quiz                    # quiz or diagnostic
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
//! once every answer has a grade, rated from its questions' grades (0 to
//! 1) weighted by difficulty: under 50% Again, under 75% Hard, under 100%
//! Good, all correct Easy if the questions averaged difficulty 3.5 or more,
//! else Good. Questions with no objective count for the test's only skill.
//! A finished test whose free-response or code answers wait for the
//! tutor's (or the learner's) grade is `grading` until the last one lands
//! (`crate::grading`).

use crate::atom::Bloom;
use crate::props::{Props, body, link, link_name};
use crate::question::{self, Question};
use crate::schedule::Rating;
use chrono::{DateTime, Utc};
use note_model::frontmatter::json_string;

/// Test atoms' folder under the lesson's `Atoms` folder
/// (`crate::atoms_folder`): quizzes and diagnostics alike.
pub const FOLDER: &str = "Quizzes";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestKind {
    /// After an explainer: does the learner have the skill now?
    Quiz,
    /// Before or across skills: where the edges of what they know are.
    Diagnostic,
}

impl TestKind {
    pub fn id(self) -> &'static str {
        match self {
            TestKind::Quiz => "quiz",
            TestKind::Diagnostic => "diagnostic",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TestKind::Quiz => "Quiz",
            TestKind::Diagnostic => "Diagnostic",
        }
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
            kind: if props.text("kind") == Some("diagnostic") { TestKind::Diagnostic } else { TestKind::Quiz },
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
        })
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

/// One grade per skill the test's graded questions cover.
pub fn grade(test: &TestAtom) -> Vec<Grade> {
    let mut skills: Vec<String> = Vec::new();
    for q in test.questions.iter().filter(|q| q.is_supported() && q.grade().is_some()) {
        if let Some(objective) = test.objective_of(q)
            && !skills.iter().any(|s| crate::props::same_name(s, objective))
        {
            skills.push(objective.to_owned());
        }
    }
    skills
        .into_iter()
        .filter_map(|skill| {
            let mine: Vec<&Question> = test.questions.iter().filter(|q| q.is_supported() && q.grade().is_some() && test.objective_of(q).is_some_and(|o| crate::props::same_name(o, &skill))).collect();
            let score = weighted(mine.iter().copied())?;
            let correct = mine.iter().filter_map(|q| q.grade()).sum::<f32>();
            let mean_difficulty = mine.iter().map(|q| f32::from(q.difficulty)).sum::<f32>() / mine.len() as f32;
            let rating = if score < 0.5 {
                Rating::Again
            } else if score < 0.75 {
                Rating::Hard
            } else if score < 1. || mean_difficulty < 3.5 {
                Rating::Good
            } else {
                Rating::Easy
            };
            Some(Grade { skill, correct, answered: mine.len(), score, rating })
        })
        .collect()
}

/// A new test's note: its questions, or one template question per skill
/// for a test written by hand.
pub fn new_note(kind: TestKind, title: &str, lesson: &str, skills: &[(String, Option<Bloom>)], questions: Option<&str>) -> String {
    let tests = skills.iter().map(|(s, _)| json_string(&link(s))).collect::<Vec<_>>().join(", ");
    let mut out = format!("---\ntype: test-atom\nlesson: {}\nkind: {}\ntests: [{tests}]\nstatus: pending\nstarted: null\ntaken: null\nscore: null\n---\n# {title}\n\n", json_string(&link(lesson)), kind.id());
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
        assert_eq!((grades[0].skill.as_str(), grades[0].correct, grades[0].answered, grades[0].rating), ("Chain rule", 1., 2, Rating::Again));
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
    }
}
