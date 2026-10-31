//! Finishing and scoring a test (docs/learn-questions.md, "Grading and
//! results"), shared by the Learn pane (Finish test, Grade it myself) and
//! the tutor's `grade_answers` tool, so a test is scored the same way
//! whoever gives its last grade.
//!
//! - **Finishing** ([`finish`]): multiple choice is graded as it is
//!   answered. If every question has a grade, the test is scored at once;
//!   otherwise it waits, `status: grading`, its free-response and code
//!   answers waiting for the tutor's grades (or the learner's).
//! - **Scoring** ([`score`]): once every question has a grade, each skill
//!   the test covers gets one FSRS review rated from its questions' grades
//!   weighted by difficulty (`test_atom::grade`), the review log gets a line
//!   per skill, and the test is closed (`status: taken`, its `score`).
//!   A taken test is never scored again.

use crate::atom::{self, Atom};
use crate::library::LessonData;
use crate::log;
use crate::props;
use crate::schedule::{Rating, Scheduler, short_interval};
use crate::test_atom::{self, Grade, Status, TestKind};
use chrono::{DateTime, NaiveDateTime, Utc};
use note_model::frontmatter::PropertyValue;

/// A result's "next" for a skill a diagnostic found unknown: it is taught
/// first (explainer, then quiz) rather than reviewed.
pub const UNKNOWN_NEXT: &str = "\u{0}unknown";

/// A scored test: what to write, and the lesson as it is after.
#[derive(Clone, Debug)]
pub struct Scored {
    /// Notes to write, in order: the skills' atoms, the review log, the test.
    pub files: Vec<(String, String)>,
    /// Each skill's grade and when it is next tested (a short interval,
    /// [`UNKNOWN_NEXT`], or empty when the skill isn't an atom).
    pub grades: Vec<(Grade, String)>,
    /// The lesson after: its atoms, log, today's counts and the test.
    pub data: LessonData,
}

/// What finishing a test did.
#[derive(Clone, Debug)]
pub enum Finished {
    /// Every question had a grade: it is scored.
    Scored(Scored),
    /// Some answers wait for grades: the test's new note text, the
    /// questions waiting, and the lesson after.
    Waiting { files: Vec<(String, String)>, waiting: Vec<usize>, data: LessonData },
}

/// A test's note text, finished: its status, when it was taken, its score.
fn closed_text(text: &str, status: Status, taken: DateTime<Utc>, score: Option<f32>) -> Result<String, String> {
    props::set(
        text,
        &[("status", PropertyValue::Text(status.id().into())), ("taken", props::time_value(taken)), ("score", score.map_or(PropertyValue::Null, |s| PropertyValue::Number((f64::from(s) * 1000.).round() / 1000.)))],
    )
}

/// Finishes test `ti` of `data` (every question it can ask answered), its
/// note being `text`: scored when every answer has a grade, else waiting.
pub fn finish(data: &LessonData, ti: usize, text: &str, scheduler: &Scheduler, at: DateTime<Utc>, local: NaiveDateTime, read: impl Fn(&str) -> Result<String, String>) -> Result<Finished, String> {
    let test = data.tests.get(ti).ok_or("No such test.")?;
    if !test.is_open() {
        return Err(format!("{} is already finished.", test.title));
    }
    if test.next_question().is_some() {
        return Err(format!("{} has questions still to answer.", test.title));
    }
    if test.all_graded() {
        return score(data, ti, text, scheduler, at, local, read).map(Finished::Scored);
    }
    let waiting = test.waiting();
    let mut data = data.clone();
    let test = &mut data.tests[ti];
    test.status = Status::Grading;
    test.taken = Some(at);
    let files = vec![(test.path.clone(), closed_text(text, Status::Grading, at, None)?)];
    Ok(Finished::Waiting { files, waiting, data })
}

/// Scores test `ti` of `data` once every answer has a grade, its note being
/// `text` (with every grade written): one FSRS review per skill, the log,
/// and the test closed. Refuses a test already scored.
pub fn score(data: &LessonData, ti: usize, text: &str, scheduler: &Scheduler, at: DateTime<Utc>, local: NaiveDateTime, read: impl Fn(&str) -> Result<String, String>) -> Result<Scored, String> {
    let test = data.tests.get(ti).ok_or("No such test.")?.clone();
    if test.status == Status::Taken {
        return Err(format!("{} was already scored.", test.title));
    }
    if !test.all_graded() {
        return Err(format!("{} has answers still waiting for grades.", test.title));
    }
    let mut data = data.clone();
    let diagnostic = test.kind == TestKind::Diagnostic;
    let log_path = format!("{}/{}", data.lesson.folder, log::FILE);
    let mut files = Vec::new();
    let mut shown = Vec::new();
    for grade in test_atom::grade(&test) {
        let next = match data.atom_named(&grade.skill) {
            // Missed in a diagnostic before it was ever learned: taught first.
            Some(ai) if diagnostic && grade.rating == Rating::Again && data.atoms[ai].memory.is_new() => {
                files.push(unknown(&mut data, ai, &test.title, &grade, local, &read)?);
                UNKNOWN_NEXT.to_owned()
            }
            Some(ai) => {
                files.push(review(&mut data, ai, &test.title, &grade, scheduler, at, local, &read)?);
                data.atoms[ai].memory.due.map(|due| short_interval(due - at)).unwrap_or_default()
            }
            None => String::new(),
        };
        shown.push((grade, next));
    }
    if let Some(log_text) = &data.log
        && !shown.is_empty()
    {
        files.push((log_path, log_text.clone()));
    }
    let score = test.score_now();
    let taken = test.taken.unwrap_or(at);
    files.push((test.path.clone(), closed_text(text, Status::Taken, taken, score)?));
    let t = &mut data.tests[ti];
    t.status = Status::Taken;
    t.taken = Some(taken);
    t.score = score;
    Ok(Scored { files, grades: shown, data })
}

/// A skill's FSRS review from a test: its atom's note and the log line.
#[allow(clippy::too_many_arguments)]
fn review(data: &mut LessonData, ai: usize, title: &str, grade: &Grade, scheduler: &Scheduler, at: DateTime<Utc>, local: NaiveDateTime, read: &impl Fn(&str) -> Result<String, String>) -> Result<(String, String), String> {
    let atom: &Atom = &data.atoms[ai];
    let first = atom.memory.is_new();
    let memory = scheduler.review(&atom.memory, grade.rating, at)?;
    let next = memory.due.map(|due| short_interval(due - at)).unwrap_or_default();
    let evidence = atom.evidence + grade.answered as u32;
    let line = log::test_line(local, &atom.title, grade.rating, first, title, (grade.correct, grade.answered), &next);
    let path = atom.path.clone();
    let text = props::set(&read(&path)?, &atom::memory_properties(&memory))?;
    let text = props::set(&text, &atom::result_properties(grade.score, evidence))?;
    data.log = Some(log::append(data.log.as_deref(), &data.lesson.title, &line));
    let atom = &mut data.atoms[ai];
    atom.memory = memory;
    atom.last_score = Some(grade.score);
    atom.evidence = evidence;
    if first {
        data.done_today.0 += 1;
    } else {
        data.done_today.1 += 1;
    }
    Ok((path, text))
}

/// A new skill a diagnostic found unknown: it stays new, its result and
/// evidence kept, and the log says so.
fn unknown(data: &mut LessonData, ai: usize, title: &str, grade: &Grade, local: NaiveDateTime, read: &impl Fn(&str) -> Result<String, String>) -> Result<(String, String), String> {
    let atom: &Atom = &data.atoms[ai];
    let evidence = atom.evidence + grade.answered as u32;
    let line = log::unknown_line(local, &atom.title, title, (grade.correct, grade.answered));
    let path = atom.path.clone();
    let text = props::set(&read(&path)?, &atom::result_properties(grade.score, evidence))?;
    data.log = Some(log::append(data.log.as_deref(), &data.lesson.title, &line));
    let atom = &mut data.atoms[ai];
    atom.last_score = Some(grade.score);
    atom.evidence = evidence;
    Ok((path, text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atom::Kind;
    use crate::question::{Grader, Response, with_grade, with_response};
    use crate::test_atom::TestAtom;
    use std::collections::HashMap;

    const QUESTIONS: &str = "## Question 1\n\n- type: multiple-choice\n- difficulty: 2\n\nEasy?\n\n- [x] Yes\n- [ ] No\n- [ ] Maybe\n\n## Question 2\n\n- type: free-response\n- difficulty: 4\n- time: 5m\n\nWhy?\n\n### Answer\n\nBecause.\n\n### Rubric\n\n- Says because (1).\n";

    fn lesson() -> (LessonData, HashMap<String, String>, String) {
        let folder = "Learning/Calculus";
        let skill_path = format!("{folder}/Atoms/Skills/Chain rule.md");
        let skill = atom::new_note(Kind::Skill, "Chain rule", "Calculus", &[], Some(crate::atom::Bloom::Apply));
        let test_path = format!("{folder}/Atoms/Quizzes/Quiz.md");
        let test = test_atom::new_note(TestKind::Quiz, "Quiz", "Calculus", &[("Chain rule".into(), None)], Some(QUESTIONS));
        let mut data = LessonData::default();
        data.lesson.folder = folder.into();
        data.lesson.title = "Calculus".into();
        data.atoms.push(Atom::parse(&skill_path, &skill).unwrap());
        data.tests.push(TestAtom::parse(&test_path, &test).unwrap());
        (data, HashMap::from([(skill_path, skill)]), test)
    }

    fn answer(data: &mut LessonData, text: &str, index: usize, response: &Response) -> String {
        let start = text.len() - props::body(text).len();
        let text = format!("{}{}", &text[..start], with_response(&text[start..], index, response).unwrap());
        data.tests[0] = TestAtom::parse(&data.tests[0].path, &text).unwrap();
        text
    }

    #[test]
    fn a_test_waits_for_grades_then_is_scored_once() {
        let (mut data, notes, text) = lesson();
        let read = |p: &str| notes.get(p).cloned().ok_or_else(|| format!("no {p}"));
        let scheduler = Scheduler::default();
        let at = Utc::now();
        let local = chrono::Local::now().naive_local();
        let text = answer(&mut data, &text, 0, &Response::choice(0, true, 10, String::new()));
        assert!(finish(&data, 0, &text, &scheduler, at, local, read).is_err(), "a question is unanswered");
        let text = answer(&mut data, &text, 1, &Response { seconds: 400, over: 100, answer: "Because it is.".into(), ..Default::default() });
        // Finished with the free response waiting: no review yet.
        let Finished::Waiting { files, waiting, data: after } = finish(&data, 0, &text, &scheduler, at, local, read).unwrap() else { panic!("should wait") };
        assert_eq!(waiting, [1]);
        assert_eq!(files.len(), 1);
        assert!(files[0].1.contains("status: grading") || files[0].1.contains("status: \"grading\""));
        assert!(after.atoms[0].memory.is_new() && after.tests[0].is_grading() && !after.tests[0].is_open());
        let mut data = after;
        let text = files[0].1.clone();
        assert!(score(&data, 0, &text, &scheduler, at, local, read).is_err(), "not every answer is graded");
        // The tutor's grade lands: half right. 2·1 + 4·0.5 of 6 = 2/3: Hard.
        let start = text.len() - props::body(&text).len();
        let text = format!("{}{}", &text[..start], with_grade(&text[start..], 1, 0.5, Grader::Tutor, "Half of it.").unwrap());
        data.tests[0] = TestAtom::parse(&data.tests[0].path, &text).unwrap();
        data.tests[0].status = Status::Grading;
        let scored = score(&data, 0, &text, &scheduler, at, local, read).unwrap();
        assert_eq!(scored.grades.len(), 1);
        let (grade, next) = &scored.grades[0];
        assert!((grade.score - 4. / 6.).abs() < 1e-5 && (grade.correct - 1.5).abs() < 1e-6 && grade.rating == Rating::Hard && !next.is_empty());
        assert_eq!(scored.data.atoms[0].memory.reps, 1);
        assert_eq!(scored.data.atoms[0].evidence, 2);
        assert!(scored.data.log.as_deref().is_some_and(|l| l.contains("[[Quiz]] 1.5/2")));
        let closed = &scored.files.last().unwrap().1;
        assert!(closed.contains("score: 0.667") && (closed.contains("status: taken") || closed.contains("status: \"taken\"")));
        assert_eq!(scored.files.len(), 3, "the atom, the log, the test");
        // Recorded once: a taken test isn't scored again.
        assert!(score(&scored.data, 0, closed, &scheduler, at, local, read).is_err());
    }

    #[test]
    fn a_test_with_every_answer_graded_is_scored_when_finished() {
        let (mut data, notes, text) = lesson();
        let read = |p: &str| notes.get(p).cloned().ok_or_else(|| format!("no {p}"));
        let text = answer(&mut data, &text, 0, &Response::choice(1, false, 10, String::new()));
        let text = answer(&mut data, &text, 1, &Response { answer: "x".into(), grade: Some(1.), graded: Some(Grader::Learner), ..Default::default() });
        let Finished::Scored(scored) = finish(&data, 0, &text, &Scheduler::default(), Utc::now(), chrono::Local::now().naive_local(), read).unwrap() else { panic!("should score") };
        assert!((scored.data.tests[0].score.unwrap() - 4. / 6.).abs() < 1e-5);
    }
}
