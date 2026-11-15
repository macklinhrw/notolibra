//! Finishing and scoring a test (docs/learn-questions.md, "Grading and
//! results"), shared by the Learn pane (Finish test, Grade it myself) and
//! the tutor's `grade_answers` tool, so a test is scored the same way
//! whoever gives its last grade. Assignments are graded the same way
//! (`crate::assignment::grade`), with the reviews below.
//!
//! - **Finishing** ([`finish`]): multiple choice (and "I don't know") is
//!   graded as it is answered. If every question has a grade, the test is
//!   scored at once; otherwise it waits, `status: grading`, its
//!   free-response and code answers waiting for the tutor's grades (or the
//!   learner's).
//! - **Scoring** ([`score`]): once every question has a grade, each skill
//!   the test covers gets one FSRS review rated from its questions' grades
//!   weighted by difficulty, lucky answers left out (`test_atom::grade`),
//!   the review log gets a line per skill, and the test is closed
//!   (`status: taken`, its `score`). A taken test is never scored again.
//!   Its answers count as evidence from then on (`crate::history`).
//! - **Diagnostics and placements** count like any test (November 2, 2026,
//!   reversing November 1's rule that a diagnostic adds nothing: the
//!   problem was two multiple-choice answers read as 100%, which the
//!   measurement no longer does). They review their skills and add
//!   evidence.
//! - **A practice** (`kind: practice`) is scored and its answers count
//!   (for little: `crate::history`), but it gives no FSRS review, no
//!   credit and no log line: it comes minutes after the study it follows,
//!   so it says nothing about what has been retained, and a review would
//!   move the skill's schedule as if it had been retrieved after a gap.
//! - **Credit** ([`credit`]): a skill rated Good or Easy also gives each
//!   prerequisite it credits (`uses:`, else `requires` two levels down;
//!   `history::credited`) a review at that rating, so its stability builds
//!   with use; once per occasion at the best rating, never for a skill the
//!   occasion covers itself, and for a skill never reviewed only when the
//!   credit leaves it placed (else it stays new for the suggestions). Its
//!   log line says `credited by`, and isn't counted in the day's limits.

use crate::atom::{self, Atom};
use crate::library::LessonData;
use crate::log;
use crate::props::{self, link};
use crate::schedule::{Rating, Scheduler, short_interval};
use crate::test_atom::{self, Grade, Status};
use chrono::{DateTime, NaiveDateTime, Utc};
use note_model::frontmatter::PropertyValue;

/// What a result's "next" says to the learner or the tutor, after the
/// skill's grade: "next quiz in 2d", or nothing.
pub fn next_words(next: &str) -> Option<String> {
    match next {
        "" => None,
        next if next.starts_with('\u{0}') => None,
        next => Some(format!("next quiz in {next}")),
    }
}

/// A scored test: what to write, and the lesson as it is after.
#[derive(Clone, Debug)]
pub struct Scored {
    /// Notes to write, in order: the skills' atoms, the review log, the test.
    pub files: Vec<(String, String)>,
    /// Each skill's grade and when it is next tested (a short interval, or
    /// empty when the skill isn't an atom).
    pub grades: Vec<(Grade, String)>,
    /// The lesson after: its atoms, log, today's counts, the test and the
    /// measures.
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
        &[
            ("status", PropertyValue::Text(status.id().into())),
            ("taken", props::time_value(taken)),
            ("score", score.map_or(PropertyValue::Null, |s| PropertyValue::Number((f64::from(s) * 1000.).round() / 1000.))),
        ],
    )
}

/// Finishes test `ti` of `data` (every question it can ask answered), its
/// note being `text`: scored when every answer has a grade, else waiting.
pub fn finish(
    data: &LessonData,
    ti: usize,
    text: &str,
    scheduler: &Scheduler,
    at: DateTime<Utc>,
    local: NaiveDateTime,
    read: impl Fn(&str) -> Result<String, String>,
) -> Result<Finished, String> {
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
/// `text` (with every grade written): one FSRS review per skill, credit
/// for what the successes build on, the log, and the test closed. Refuses
/// a test already scored.
pub fn score(
    data: &LessonData,
    ti: usize,
    text: &str,
    scheduler: &Scheduler,
    at: DateTime<Utc>,
    local: NaiveDateTime,
    read: impl Fn(&str) -> Result<String, String>,
) -> Result<Scored, String> {
    let test = data.tests.get(ti).ok_or("No such test.")?.clone();
    if test.status == Status::Taken {
        return Err(format!("{} was already scored.", test.title));
    }
    if !test.all_graded() {
        return Err(format!("{} has answers still waiting for grades.", test.title));
    }
    let mut data = data.clone();
    // Closed first, so its evidence is in the measures credit is decided by.
    let score = test.score_now();
    let taken = test.taken.unwrap_or(at);
    let t = &mut data.tests[ti];
    t.status = Status::Taken;
    t.taken = Some(taken);
    t.score = score;
    data.refresh_measures();
    let occasion = link(&test.title);
    let mut files = Vec::new();
    let mut shown = Vec::new();
    let mut credited = Vec::new();
    for grade in test_atom::grade(&test) {
        // A practice reviews nothing (above).
        if test.is_practice() {
            shown.push((grade, String::new()));
            continue;
        }
        let next = match data.atom_named(&grade.skill).filter(|&ai| data.atoms[ai].kind == atom::Kind::Skill) {
            Some(ai) => {
                files.push(review(&mut data, ai, &occasion, &grade, scheduler, at, local, &read)?);
                if grade.rating >= Rating::Good {
                    let uses: Vec<String> = test
                        .questions
                        .iter()
                        .filter(|q| test.objective_of(q).is_some_and(|o| props::same_name(o, &grade.skill)))
                        .flat_map(|q| q.uses.iter().cloned())
                        .collect();
                    credited.push((ai, grade.rating, uses));
                }
                data.atoms[ai].memory.due.map(|due| short_interval(due - at)).unwrap_or_default()
            }
            None => String::new(),
        };
        shown.push((grade, next));
    }
    let direct: Vec<usize> = shown.iter().filter_map(|(g, _)| data.atom_named(&g.skill)).collect();
    files.extend(credit(&mut data, &credited, &direct, &occasion, scheduler, at, local, &read)?);
    if let Some(log_text) = &data.log
        && !shown.is_empty()
        && !test.is_practice()
    {
        files.push((data.log_path(), log_text.clone()));
    }
    let mut closed = closed_text(text, Status::Taken, taken, score)?;
    // A practice with a miss, or a review of one: the practice's own
    // schedule moves (`crate::practice`), never the skill's.
    if test.is_practice() {
        let practice = match &test.review_of {
            Some(name) => data.test_named(name).filter(|&p| data.tests[p].is_practice() && !data.tests[p].is_review()),
            None => Some(ti),
        };
        if let Some(pi) = practice
            && let Some(memory) = crate::practice::schedule(&data.tests[pi], &test, scheduler, at)?
        {
            let props = atom::memory_properties(&memory);
            if pi == ti {
                closed = props::set(&closed, &props)?;
            } else {
                let path = data.tests[pi].path.clone();
                files.push((path.clone(), props::set(&read(&path)?, &props)?));
            }
            data.tests[pi].memory = memory;
        }
    }
    files.push((test.path.clone(), closed));
    Ok(Scored { files, grades: shown, data })
}

/// A skill's FSRS review from an occasion (`occasion`, as the log shows
/// it: `[[Quiz]]`, `[[Assignment]] attempt 2`): its atom's note and the
/// log line, applied to `data`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn review(
    data: &mut LessonData,
    ai: usize,
    occasion: &str,
    grade: &Grade,
    scheduler: &Scheduler,
    at: DateTime<Utc>,
    local: NaiveDateTime,
    read: &impl Fn(&str) -> Result<String, String>,
) -> Result<(String, String), String> {
    let atom: &Atom = &data.atoms[ai];
    let first = atom.memory.is_new();
    let memory = scheduler.review(&atom.memory, grade.rating, at)?;
    let next = memory.due.map(|due| short_interval(due - at)).unwrap_or_default();
    let evidence = atom.evidence + grade.answered as u32;
    let line = log::occasion_line(local, &atom.title, grade.rating, first, occasion, (grade.correct, grade.answered), &next);
    let path = atom.path.clone();
    let text = props::set(&read(&path)?, &atom::memory_properties(&memory))?;
    // Kept for the cards' "last quiz"; the measure doesn't use them.
    let text = props::set(&text, &atom::result_properties(grade.score, evidence))?;
    data.append_log(local, &line);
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

/// The credit reviews an occasion's successes give: `credited`, each
/// skill reviewed Good or Easy with its rating and the `uses:` its
/// questions or criteria named; `direct`, the skills the occasion covered
/// itself (never credited). Each credited skill gets one review at the best
/// rating that reaches it; a skill never reviewed only when it is placed
/// now. `data`'s measures must include the occasion.
#[allow(clippy::too_many_arguments)]
pub(crate) fn credit(
    data: &mut LessonData,
    credited: &[(usize, Rating, Vec<String>)],
    direct: &[usize],
    occasion: &str,
    scheduler: &Scheduler,
    at: DateTime<Utc>,
    local: NaiveDateTime,
    read: &impl Fn(&str) -> Result<String, String>,
) -> Result<Vec<(String, String)>, String> {
    let mut targets: Vec<(usize, Rating, usize)> = Vec::new();
    for (from, rating, uses) in credited {
        let title = data.atoms[*from].title.clone();
        let uses: Vec<String> = uses.iter().fold(Vec::new(), |mut out, u| {
            if !out.iter().any(|o: &String| props::same_name(o, u)) {
                out.push(u.clone());
            }
            out
        });
        for (name, _) in crate::history::credited(data, &title, &uses) {
            let Some(ti) = data.atom_named(&name).filter(|&i| data.atoms[i].kind == atom::Kind::Skill && !direct.contains(&i)) else {
                continue;
            };
            match targets.iter_mut().find(|(t, _, _)| *t == ti) {
                Some((_, best, by)) if *rating > *best => {
                    *best = *rating;
                    *by = *from;
                }
                Some(_) => {}
                None => targets.push((ti, *rating, *from)),
            }
        }
    }
    let mut files = Vec::new();
    for (ti, rating, from) in targets {
        let atom = &data.atoms[ti];
        if atom.memory.is_new() && !data.is_placed(ti) {
            continue;
        }
        let first = atom.memory.is_new();
        let memory = scheduler.review(&atom.memory, rating, at)?;
        let next = memory.due.map(|due| short_interval(due - at)).unwrap_or_default();
        let line = log::credit_line(local, &atom.title, rating, first, &data.atoms[from].title, occasion, &next);
        let path = atom.path.clone();
        let text = props::set(&read(&path)?, &atom::memory_properties(&memory))?;
        data.append_log(local, &line);
        data.atoms[ti].memory = memory;
        files.push((path, text));
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atom::Kind;
    use crate::question::{Grader, Response, with_grade, with_response};
    use crate::test_atom::{TestAtom, TestKind};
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
        let text =
            answer(&mut data, &text, 1, &Response { seconds: 400, over: 100, answer: "Because it is.".into(), ..Default::default() });
        // Finished with the free response waiting: no review yet.
        let Finished::Waiting { files, waiting, data: after } = finish(&data, 0, &text, &scheduler, at, local, read).unwrap() else {
            panic!("should wait")
        };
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
        assert!(
            (grade.score - 4. / 6.).abs() < 1e-5 && (grade.correct - 1.5).abs() < 1e-6 && grade.rating == Rating::Hard && !next.is_empty()
        );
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
    fn a_diagnostic_counts_as_evidence_and_reviews() {
        let (mut data, notes, text) = lesson();
        let read = |p: &str| notes.get(p).cloned().ok_or_else(|| format!("no {p}"));
        data.tests[0].kind = TestKind::Diagnostic;
        let text = answer(&mut data, &text, 0, &Response::choice(0, true, 10, String::new()));
        let mut text = answer(
            &mut data,
            &text,
            1,
            &Response { answer: "x".into(), grade: Some(1.), graded: Some(Grader::Learner), ..Default::default() },
        );
        data.tests[0].kind = TestKind::Diagnostic;
        text = text.replace("kind: quiz", "kind: diagnostic");
        let Finished::Scored(scored) =
            finish(&data, 0, &text, &Scheduler::default(), Utc::now(), chrono::Local::now().naive_local(), read).unwrap()
        else {
            panic!("should score")
        };
        let atom = &scored.data.atoms[0];
        assert_eq!(atom.memory.reps, 1, "{atom:?}");
        assert!(!scored.grades[0].1.is_empty() && next_words(&scored.grades[0].1).is_some());
        assert_eq!(scored.files.len(), 3, "the atom, the log, the test");
        assert!(scored.data.log.as_deref().is_some_and(|l| l.contains("[[Chain rule]] · Good · first review · [[Quiz]] 2/2")));
        assert_eq!(scored.data.done_today, (1, 0));
        // Its two answers are evidence: one multiple choice of three, one written.
        let m = scored.data.measure(0);
        // Each weighs its larger weight: 4/3 at difficulty 2 (wrong) and at 4 (right).
        assert!((m.items - 8. / 3.).abs() < 1e-5, "{m:?}");
        assert_eq!(scored.data.record().occasions.len(), 1);
    }

    #[test]
    fn a_success_credits_its_prerequisites_with_reviews() {
        // Chain rule requires Limits (reviewed before) and Algebra (new); Limits requires Numbers (new).
        let (mut data, mut notes, text) = lesson();
        let folder = "Learning/Calculus/Atoms/Skills";
        for (name, requires) in [("Limits", vec!["Numbers".to_owned()]), ("Algebra", vec![]), ("Numbers", vec![])] {
            let path = format!("{folder}/{name}.md");
            let note = atom::new_note(Kind::Skill, name, "Calculus", &requires, None);
            data.atoms.push(Atom::parse(&path, &note).unwrap());
            notes.insert(path, note);
        }
        let chain_path = data.atoms[0].path.clone();
        let chain = atom::new_note(Kind::Skill, "Chain rule", "Calculus", &["Limits".into(), "Algebra".into()], None);
        data.atoms[0] = Atom::parse(&chain_path, &chain).unwrap();
        notes.insert(chain_path, chain);
        let scheduler = Scheduler::default();
        let at = Utc::now();
        let limits = data.atom_named("Limits").unwrap();
        data.atoms[limits].memory = scheduler.review(&data.atoms[limits].memory, Rating::Good, at - chrono::Duration::days(3)).unwrap();
        let read = |p: &str| notes.get(p).cloned().ok_or_else(|| format!("no {p}"));
        let text = answer(&mut data, &text, 0, &Response::choice(0, true, 10, String::new()));
        let text = answer(
            &mut data,
            &text,
            1,
            &Response { answer: "x".into(), grade: Some(1.), graded: Some(Grader::Learner), ..Default::default() },
        );
        let Finished::Scored(scored) = finish(&data, 0, &text, &scheduler, at, chrono::Local::now().naive_local(), read).unwrap() else {
            panic!("should score")
        };
        let data = &scored.data;
        let named = |n: &str| &data.atoms[data.atom_named(n).unwrap()];
        // Limits was reviewed before: credited. Algebra and Numbers are new: reviewed
        // only when the credit leaves them placed.
        assert_eq!(named("Limits").memory.reps, 2);
        for name in ["Algebra", "Numbers"] {
            let i = data.atom_named(name).unwrap();
            assert_eq!(named(name).memory.is_new(), !data.is_placed(i), "{name}: {:?}", data.measure(i));
        }
        let log = data.log.clone().unwrap();
        assert!(log.contains("[[Limits]] · Good · credited by [[Chain rule]] in [[Quiz]]"), "{log}");
        assert_eq!(data.done_today, (1, 0), "credit isn't the learner's review");
    }

    #[test]
    fn a_test_with_every_answer_graded_is_scored_when_finished() {
        let (mut data, notes, text) = lesson();
        let read = |p: &str| notes.get(p).cloned().ok_or_else(|| format!("no {p}"));
        let text = answer(&mut data, &text, 0, &Response::choice(1, false, 10, String::new()));
        let text = answer(
            &mut data,
            &text,
            1,
            &Response { answer: "x".into(), grade: Some(1.), graded: Some(Grader::Learner), ..Default::default() },
        );
        let Finished::Scored(scored) =
            finish(&data, 0, &text, &Scheduler::default(), Utc::now(), chrono::Local::now().naive_local(), read).unwrap()
        else {
            panic!("should score")
        };
        assert!((scored.data.tests[0].score.unwrap() - 4. / 6.).abs() < 1e-5);
    }
}
