//! A lesson's evidence, gathered from its notes when the library is scanned
//! (docs/learn-course-design.md, sections 3 and 5; November 2, 2026), and
//! each skill's measure (`crate::measure`) and history. Nothing is stored:
//! the notes stay the only record, and a change to the model re-scores
//! every lesson's history the same way.
//!
//! **Occasions** ([`Occasion`]): a test taken (quizzes, re-checks,
//! diagnostics and placements alike), an assignment attempt graded, an
//! entry in `Evidence.md`. Each gives evidence:
//!
//! - **A test question** with a grade, on its objective (else the test's
//!   only skill): multiple choice with *k* options has guess rate 1/*k*
//!   and slip [`SLIP_CHOICE`]; "I don't know" has no guess rate; other
//!   types slip [`SLIP_WRITTEN`]. Its difficulty weighs it, a `lucky`
//!   state zeroes it, and questions sharing a `group:` are a testlet per
//!   skill. **A practice** (`kind: practice`) isn't an occasion: it is
//!   practice, reviewed on its own schedule, and never counts toward
//!   mastery (November 2, 2026).
//! - **A rubric criterion** of a graded attempt, on each skill it names:
//!   difficulty 3, slip [`SLIP_WRITTEN`]; the attempt's criteria on a skill
//!   are a testlet; a part's help discounts the criteria for the skills it
//!   lists ([`Assignment::assist_for`]); a revision counts nothing.
//! - **An evidence entry**: a written answer with its assistance and
//!   difficulty.
//!
//! **Credit flows down** ([`infer`]): only successes, the right part of a
//! grade, count for the skills a question or criterion lists in `uses:` at
//! half weight; without `uses:`, for the skill's `requires` at half and
//! theirs at a quarter, no further (a skill reached both ways counts once,
//! at the larger weight). **A failure is attributed by diagnosis:** an
//! answer with `gap: [[Skill]]` also counts as a failure on that skill, at
//! the answer's own weight. This is the design note's *C = mA + nB + kD*:
//! success propagates mechanically, failure by diagnosis.
//!
//! **A skill's history** ([`history`]): its occasions newest first, each
//! with its grade, what the full measure takes from it, and, for each
//! unaided success, the help on that skill since the previous one (help
//! entries in `Evidence.md` on the skill, and an assignment's help on the
//! parts that list it), so the tutor can see which help works for this
//! learner.

use crate::assignment::{Assignment, AttemptKind};
use crate::atom::Kind;
use crate::evidence::Help;
use crate::library::LessonData;
use crate::measure::{Assist, Evidence, Measure, SLIP_CHOICE, SLIP_WRITTEN, State, guess_rate, testlet_scale, weights};
use crate::props::{link, same_name};
use crate::question::{self, Question};
use crate::test_atom::Status;
use chrono::{DateTime, Utc};

/// What an occasion is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OccasionKind {
    /// A test, by index in `LessonData::tests`.
    Test(usize),
    /// An assignment's attempt: the assignment's index and the attempt's.
    Attempt { assignment: usize, attempt: usize },
    /// An `Evidence.md` entry, by index.
    Conversation(usize),
}

/// One occasion that gave evidence.
#[derive(Clone, Debug, PartialEq)]
pub struct Occasion {
    pub kind: OccasionKind,
    /// The note it is in.
    pub path: String,
    /// How it reads: `[[Quiz Limits]]`, `[[Rebuild micrograd]] attempt 2`,
    /// `conversation: "explained why …"`.
    pub title: String,
    pub when: Option<DateTime<Utc>>,
}

/// A lesson's occasions and every piece of evidence they gave.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Record {
    pub occasions: Vec<Occasion>,
    pub evidence: Vec<Evidence>,
}

/// A direct piece, with what its success credits (`uses:`, when given).
struct Direct {
    evidence: Evidence,
    uses: Vec<String>,
    gap: Option<String>,
}

impl Record {
    /// Everything `data`'s notes hold as evidence.
    pub fn of(data: &LessonData) -> Record {
        let mut record = Record::default();
        for (ti, test) in data.tests.iter().enumerate() {
            if test.status != Status::Taken || test.is_practice() {
                continue;
            }
            let occasion = record.add(Occasion {
                kind: OccasionKind::Test(ti),
                path: test.path.clone(),
                title: link(&test.title),
                when: test.taken.or(test.started),
            });
            let pieces = test_pieces(test, occasion, record.occasions[occasion].when);
            record.extend(data, pieces);
        }
        for (ai, a) in data.assignments.iter().enumerate() {
            for (ti, attempt) in a.attempts.iter().enumerate().filter(|(_, t)| t.graded.is_some()) {
                let kind = match attempt.kind {
                    AttemptKind::Revision => " (revision)",
                    AttemptKind::Redo => " (redo)",
                    AttemptKind::First => "",
                };
                let title = format!("{} attempt {}{kind}", link(&a.title), attempt.number);
                let occasion = record.add(Occasion {
                    kind: OccasionKind::Attempt { assignment: ai, attempt: ti },
                    path: a.path.clone(),
                    title,
                    when: attempt.submitted.or(attempt.graded),
                });
                let pieces = attempt_pieces(a, ti, occasion, record.occasions[occasion].when);
                record.extend(data, pieces);
            }
        }
        for (ei, entry) in data.evidence.entries.iter().enumerate() {
            let title =
                if entry.note.is_empty() { format!("conversation ({})", entry.kind) } else { format!("conversation: \"{}\"", entry.note) };
            let occasion = record.add(Occasion {
                kind: OccasionKind::Conversation(ei),
                path: crate::evidence::path(&data.lesson.folder),
                title,
                when: entry.when,
            });
            let (right, wrong) = weights(entry.difficulty);
            let weight = entry.assist.weight();
            let evidence = Evidence {
                skill: entry.skill.clone(),
                grade: f64::from(entry.grade),
                guess: 0.,
                slip: SLIP_WRITTEN,
                right: right * weight,
                wrong: wrong * weight,
                when: entry.when,
                occasion,
                direct: true,
                from: format!("{} answer", entry.kind),
                assist: entry.assist,
                state: None,
            };
            record.extend(data, vec![Direct { evidence, uses: Vec::new(), gap: None }]);
        }
        record
    }

    fn add(&mut self, occasion: Occasion) -> usize {
        self.occasions.push(occasion);
        self.occasions.len() - 1
    }

    /// Adds direct pieces, the failures their gaps name, and the credit
    /// their successes give.
    fn extend(&mut self, data: &LessonData, pieces: Vec<Direct>) {
        for direct in pieces {
            if let Some(gap) = &direct.gap {
                let e = &direct.evidence;
                self.evidence.push(Evidence {
                    skill: gap.clone(),
                    grade: 0.,
                    guess: 0.,
                    right: e.right,
                    wrong: e.wrong,
                    from: format!("gap in {}", e.from),
                    ..e.clone()
                });
            }
            self.evidence.extend(infer(data, &direct.evidence, &direct.uses));
            self.evidence.push(direct.evidence);
        }
    }

    /// `skill`'s occasions newest first, each with its pieces on the skill.
    pub fn occasions_of(&self, skill: &str) -> Vec<(usize, Vec<&Evidence>)> {
        let mut out: Vec<(usize, Vec<&Evidence>)> = Vec::new();
        for e in self.evidence.iter().filter(|e| same_name(&e.skill, skill)) {
            match out.iter_mut().find(|(o, _)| *o == e.occasion) {
                Some((_, pieces)) => pieces.push(e),
                None => out.push((e.occasion, vec![e])),
            }
        }
        // Newest first; an occasion without a time is the oldest; ties keep
        // the notes' order, later first.
        out.sort_by(|a, b| self.occasions[b.0].when.cmp(&self.occasions[a.0].when).then(b.0.cmp(&a.0)));
        out
    }

    /// `skill`'s measure: the newest full measure of its evidence.
    pub fn measure(&self, skill: &str) -> Measure {
        Measure::of(&self.occasions_of(skill))
    }
}

/// A taken test's direct pieces.
fn test_pieces(test: &crate::test_atom::TestAtom, occasion: usize, when: Option<DateTime<Utc>>) -> Vec<Direct> {
    let graded: Vec<(&Question, &str)> = test
        .questions
        .iter()
        .filter(|q| q.is_supported() && q.grade().is_some())
        .filter_map(|q| test.objective_of(q).map(|o| (q, o)))
        .collect();
    graded
        .iter()
        .map(|&(q, skill)| {
            let response = q.response.as_ref();
            let dont_know = response.is_some_and(|r| r.dont_know);
            let (guess, slip) = match &q.kind {
                question::Kind::MultipleChoice { options, .. } => (if dont_know { 0. } else { guess_rate(options.len()) }, SLIP_CHOICE),
                _ => (0., SLIP_WRITTEN),
            };
            let (right, wrong) = weights(q.difficulty);
            // Questions on one stimulus are a testlet, per skill.
            let scale = match &q.group {
                Some(group) => {
                    testlet_scale(graded.iter().filter(|(o, s)| o.group.as_ref() == Some(group) && same_name(s, skill)).map(|(o, _)| {
                        let (r, w) = weights(o.difficulty);
                        r.max(w)
                    }))
                }
                None => 1.,
            };
            let state = response.and_then(|r| r.state);
            let weight = scale * state.map_or(1., State::weight);
            let evidence = Evidence {
                skill: skill.to_owned(),
                grade: f64::from(q.grade().unwrap_or(0.)),
                guess,
                slip,
                right: right * weight,
                wrong: wrong * weight,
                when,
                occasion,
                direct: true,
                from: q.heading.clone(),
                assist: Assist::Unaided,
                state,
            };
            Direct { evidence, uses: q.uses.clone(), gap: response.and_then(|r| r.gap.clone()) }
        })
        .collect()
}

/// A graded attempt's direct pieces: each graded criterion on each skill it names.
fn attempt_pieces(a: &Assignment, index: usize, occasion: usize, when: Option<DateTime<Utc>>) -> Vec<Direct> {
    let attempt = &a.attempts[index];
    let criteria = a.criteria_for(attempt);
    let mut out = Vec::new();
    for &c in &criteria {
        let (criterion, Some(grade)) = (&a.rubric[c - 1], attempt.grade_of(c)) else { continue };
        for skill in &criterion.skills {
            // The attempt's criteria on this skill are one testlet.
            let on_skill = criteria
                .iter()
                .filter(|&&k| attempt.grade_of(k).is_some() && a.rubric[k - 1].skills.iter().any(|s| same_name(s, skill)))
                .count();
            let assist = a.assist_for(attempt, skill);
            let weight = testlet_scale(std::iter::repeat_n(1., on_skill)) * assist.weight() * grade.state.map_or(1., State::weight);
            let evidence = Evidence {
                skill: skill.clone(),
                grade: f64::from(grade.grade),
                guess: 0.,
                slip: SLIP_WRITTEN,
                right: weight,
                wrong: weight,
                when,
                occasion,
                direct: true,
                from: format!("criterion {c}"),
                assist,
                state: grade.state,
            };
            out.push(Direct { evidence, uses: criterion.uses.clone(), gap: grade.gap.clone() });
        }
    }
    out
}

/// The skills a success on `skill` credits, with their weights: `uses`
/// at half; else its `requires` at half and theirs at a quarter. Only
/// skill atoms of the lesson, never `skill` itself.
pub fn credited(data: &LessonData, skill: &str, uses: &[String]) -> Vec<(String, f64)> {
    let mut out: Vec<(String, f64)> = Vec::new();
    let mut add = |name: &str, weight: f64| {
        if same_name(name, skill) {
            return;
        }
        match out.iter_mut().find(|(n, _)| same_name(n, name)) {
            Some((_, w)) => *w = w.max(weight),
            None => out.push((name.to_owned(), weight)),
        }
    };
    let skill_atom = |name: &str| data.atom_named(name).filter(|&i| data.atoms[i].kind == Kind::Skill);
    if !uses.is_empty() {
        for name in uses {
            add(name, crate::measure::INFERRED_STEP);
        }
        return out;
    }
    let mut level = vec![skill.to_owned()];
    let mut weight = 1.;
    for _ in 0..crate::measure::INFERRED_LEVELS {
        weight *= crate::measure::INFERRED_STEP;
        let next: Vec<String> = level
            .iter()
            .filter_map(|n| skill_atom(n))
            .flat_map(|i| data.atoms[i].requires.clone())
            .filter(|r| skill_atom(r).is_some())
            .collect();
        for name in &next {
            add(name, weight);
        }
        level = next;
    }
    out
}

/// The credit a direct piece's success gives: its right part, at each
/// credited skill's weight.
pub fn infer(data: &LessonData, e: &Evidence, uses: &[String]) -> Vec<Evidence> {
    if e.grade <= 0. || e.right <= 0. {
        return Vec::new();
    }
    credited(data, &e.skill, uses)
        .into_iter()
        .map(|(skill, weight)| Evidence {
            skill,
            grade: 1.,
            right: e.right * e.grade * weight,
            wrong: 0.,
            direct: false,
            from: format!("via {}", link(&e.skill)),
            ..e.clone()
        })
        .collect()
}

/// One occasion in a skill's history.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub occasion: Occasion,
    /// The evidence-weighted grade of its direct evidence on the skill;
    /// `None` when it only credited the skill.
    pub grade: Option<f32>,
    /// Item-equivalents on the skill.
    pub items: f32,
    /// The share of it the full measure takes: 1, a fraction, 0 (history).
    pub fraction: f32,
    /// The skills its credit came through.
    pub via: Vec<String>,
    /// The most help its direct evidence had.
    pub assist: Assist,
    /// Direct, unaided, and at least three-quarters right.
    pub unaided_success: bool,
    /// For an unaided success: the help on the skill since the previous one.
    pub help_before: Vec<Help>,
}

/// The help given on `skill`, oldest first: `Evidence.md`'s entries on it,
/// and assignment help on parts that list it.
pub fn help_on(data: &LessonData, skill: &str) -> Vec<Help> {
    let mut out: Vec<Help> =
        data.evidence.help.iter().filter(|h| h.skill.as_deref().is_some_and(|s| same_name(s, skill))).cloned().collect();
    for a in &data.assignments {
        for attempt in &a.attempts {
            for h in &attempt.help {
                let lists = h.part.and_then(|n| a.part(n)).is_some_and(|p| p.skills.iter().any(|s| same_name(s, skill)));
                if lists {
                    out.push(Help { skill: Some(skill.to_owned()), ..h.clone() });
                }
            }
        }
    }
    out.sort_by_key(|h| h.when);
    out
}

/// Skill `atom`'s history, newest first.
pub fn history(data: &LessonData, record: &Record, atom: usize) -> Vec<Entry> {
    let Some(skill) = data.atoms.get(atom).map(|a| a.title.clone()) else { return Vec::new() };
    let occasions = record.occasions_of(&skill);
    let measure = Measure::of(&occasions);
    let mut entries: Vec<Entry> = occasions
        .iter()
        .map(|(o, pieces)| {
            let direct: Vec<&Evidence> = pieces.iter().copied().filter(|e| e.direct).collect();
            let grade = crate::measure::weighted_grade(direct.iter().copied()).map(|g| g as f32);
            let assist = direct.iter().map(|e| e.assist).max().unwrap_or_default();
            let mut via: Vec<String> = pieces
                .iter()
                .filter(|e| !e.direct)
                .map(|e| e.from.trim_start_matches("via ").trim_start_matches("[[").trim_end_matches("]]").to_owned())
                .collect();
            via.dedup();
            let counted = measure.occasions.iter().find(|c| c.occasion == *o);
            Entry {
                occasion: record.occasions[*o].clone(),
                grade,
                items: counted.map_or(0., |c| c.items),
                fraction: counted.map_or(0., |c| c.fraction),
                via,
                assist,
                unaided_success: !direct.is_empty() && assist == Assist::Unaided && grade.is_some_and(|g| g >= 0.75),
                help_before: Vec::new(),
            }
        })
        .collect();
    // The help before each unaided success, since the one before it.
    let help = help_on(data, &skill);
    let mut since: Option<DateTime<Utc>> = None;
    for entry in entries.iter_mut().rev() {
        if !entry.unaided_success {
            continue;
        }
        let until = entry.occasion.when;
        entry.help_before =
            help.iter().filter(|h| h.when.is_some_and(|w| since.is_none_or(|s| w > s) && until.is_none_or(|u| w <= u))).cloned().collect();
        since = until;
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assignment::{self, CriterionInput};
    use crate::atom::{Atom, new_note};
    use crate::question::{Grader, Response, with_diagnosis, with_grade, with_response};
    use crate::test_atom::{TestAtom, TestKind};

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text).unwrap().with_timezone(&Utc)
    }

    /// A lesson: Graphs ← Topological sort ← Backward pass; MLP alone.
    fn lesson() -> LessonData {
        let mut data = LessonData::default();
        data.lesson.folder = "Learning/M".into();
        data.lesson.title = "M".into();
        for (name, requires) in [
            ("Graphs", vec![]),
            ("Topological sort", vec!["Graphs".to_owned()]),
            ("Backward pass", vec!["Topological sort".to_owned()]),
            ("MLP classes", vec![]),
        ] {
            data.atoms.push(Atom::parse(&format!("Learning/M/{name}.md"), &new_note(Kind::Skill, name, "M", &requires, None)).unwrap());
        }
        data
    }

    /// A taken test on `skill` from `questions`, each answered as given.
    fn taken(skill: &str, questions: &str, answers: &[Response], when: &str) -> TestAtom {
        let mut text = crate::test_atom::new_note(TestKind::Quiz, &format!("Quiz {when}"), "M", &[(skill.into(), None)], Some(questions));
        for (i, r) in answers.iter().enumerate() {
            let start = text.len() - crate::props::body(&text).len();
            text = format!("{}{}", &text[..start], with_response(&text[start..], i, r).unwrap());
        }
        let mut test = TestAtom::parse(&format!("Learning/M/Quiz {when}.md"), &text).unwrap();
        test.status = Status::Taken;
        test.taken = Some(at(when));
        test
    }

    const WRITTEN: &str = "## Q1\n\n- type: free-response\n\nWhy?\n\n### Answer\n\nx\n\n### Rubric\n\n- x (1)\n";

    fn written(n: usize, group: Option<&str>) -> String {
        let group = group.map(|g| format!("- group: {g}\n")).unwrap_or_default();
        (1..=n)
            .map(|i| format!("## Q{i}\n\n- type: free-response\n{group}\nWhy?\n\n### Answer\n\nx\n\n### Rubric\n\n- x (1)\n"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn graded(grade: f32) -> Response {
        Response { answer: "a".into(), grade: Some(grade), graded: Some(Grader::Tutor), ..Default::default() }
    }

    #[test]
    fn success_credits_prerequisites_and_gaps_name_failures() {
        let mut data = lesson();
        // Two right written answers on Backward pass.
        data.tests.push(taken("Backward pass", &written(2, None), &[graded(1.), graded(1.)], "2026-11-03T10:00:00Z"));
        data.refresh_measures();
        let record = Record::of(&data);
        let sort = record.measure("Topological sort");
        let graphs = record.measure("Graphs");
        // The design's placement table: half weight 0.67 / 0.45, quarter 0.60 / 0.34.
        assert!((sort.estimate - 0.667).abs() < 0.005 && (sort.low - 0.4475).abs() < 0.005, "{sort:?}");
        assert!((graphs.estimate - 0.600).abs() < 0.005 && (graphs.low - 0.342).abs() < 0.005, "{graphs:?}");
        assert!(sort.placed() && graphs.placed());
        assert!(record.measure("MLP classes").items == 0., "not connected");
        let sort_atom = data.atom_named("Topological sort").unwrap();
        assert!(
            data.is_placed(sort_atom) && !data.is_passed(&crate::schedule::Scheduler::default(), sort_atom, at("2026-11-03T10:00:00Z"))
        );
        // A half-right answer credits half its right part; a wrong one nothing.
        let half = infer(&data, &Evidence::answer("Backward pass", 0.5, 0., SLIP_WRITTEN, 1.), &[]);
        assert_eq!(half.iter().map(|e| (e.skill.as_str(), e.right)).collect::<Vec<_>>(), [("Topological sort", 0.25), ("Graphs", 0.125)]);
        assert!(infer(&data, &Evidence::answer("Backward pass", 0., 0., SLIP_WRITTEN, 1.), &[]).is_empty());
        // `uses:` replaces the graph: only what it names, at half.
        let used = infer(&data, &Evidence::answer("Backward pass", 1., 0., SLIP_WRITTEN, 1.), &["MLP classes".into()]);
        assert_eq!(used.iter().map(|e| (e.skill.as_str(), e.right)).collect::<Vec<_>>(), [("MLP classes", 0.5)]);
        // A gap names a prerequisite: a full-weight failure on it, and the placement ends.
        let mut text = crate::test_atom::new_note(TestKind::Quiz, "Gap quiz", "M", &[("Backward pass".into(), None)], Some(WRITTEN));
        let start = text.len() - crate::props::body(&text).len();
        let body = with_response(&text[start..], 0, &Response { answer: "a".into(), ..Default::default() }).unwrap();
        let body = with_grade(&body, 0, 0., Grader::Tutor, "").unwrap();
        let body = with_diagnosis(&body, 0, Some(State::Gap), Some("[[Topological sort]]")).unwrap();
        text = format!("{}{body}", &text[..start]);
        let mut gap = TestAtom::parse("Learning/M/Gap quiz.md", &text).unwrap();
        gap.status = Status::Taken;
        gap.taken = Some(at("2026-11-04T10:00:00Z"));
        data.tests.push(gap);
        let record = Record::of(&data);
        let sort = record.measure("Topological sort");
        let failure = record.evidence.iter().find(|e| e.skill == "Topological sort" && e.direct).unwrap();
        assert_eq!((failure.grade, failure.wrong, failure.from.as_str()), (0., 1., "gap in Q1"));
        assert!(!sort.placed() && sort.direct_failed, "{sort:?}");
    }

    #[test]
    fn testlets_lucky_and_i_dont_know() {
        let mut data = lesson();
        // Five questions on one listing count as three.
        data.tests.push(taken("MLP classes", &written(5, Some("listing")), &vec![graded(1.); 5], "2026-11-03T10:00:00Z"));
        let record = Record::of(&data);
        assert!((record.measure("MLP classes").items - 3.).abs() < 1e-6);
        // Multiple choice: its guess rate; "I don't know": none; lucky: nothing.
        let choice = "## Q1\n\n- type: multiple-choice\n\nPick.\n\n- [x] A\n- [ ] B\n- [ ] C\n- [ ] D\n\n## Q2\n\n- type: multiple-choice\n\nPick.\n\n- [x] A\n- [ ] B\n- [ ] C\n\n## Q3\n\n- type: multiple-choice\n\nPick.\n\n- [x] A\n- [ ] B\n- [ ] C\n";
        let mut test = taken(
            "Graphs",
            choice,
            &[
                Response::choice(0, true, 5, String::new()),
                Response::dont_know(3, String::new()),
                Response::choice(0, true, 5, String::new()),
            ],
            "2026-11-05T10:00:00Z",
        );
        if let Some(r) = test.questions[2].response.as_mut() {
            r.state = Some(State::Lucky);
        }
        data.tests.push(test);
        let record = Record::of(&data);
        let pieces: Vec<&Evidence> = record.evidence.iter().filter(|e| e.skill == "Graphs" && e.direct).collect();
        assert_eq!(
            pieces.iter().map(|e| (e.guess, e.grade, e.size())).collect::<Vec<_>>(),
            [(0.25, 1., 1.), (0., 0., 1.), (1. / 3., 1., 0.)]
        );
        assert_eq!(pieces[0].slip, SLIP_CHOICE);
    }

    #[test]
    fn attempts_count_as_testlets_with_their_help_and_history_links_help() {
        let mut data = lesson();
        let note = assignment::tests::NOTE.replace("Backward closures", "Backward pass");
        let path = "Learning/M/Atoms/Assignments/Rebuild micrograd.md";
        let mut text = assignment::start(&note, at("2026-11-03T18:00:00Z")).unwrap();
        text = assignment::record_help(&text, at("2026-11-03T19:00:00Z"), 1, "hint", "draw the graph").unwrap();
        let pass = crate::question::CheckRun { passed: true, status: String::new(), output: String::new() };
        text = assignment::hand_in(&text, at("2026-11-03T20:00:00Z"), &[(1, pass.clone()), (2, pass)], None).unwrap();
        data.assignments.push(assignment::Assignment::parse(path, &text).unwrap());
        let s = crate::schedule::Scheduler::default();
        let read = |p: &str| -> Result<String, String> {
            let name = p.rsplit('/').next().unwrap().trim_end_matches(".md");
            let requires: Vec<String> = match name {
                "Topological sort" => vec!["Graphs".into()],
                "Backward pass" => vec!["Topological sort".into()],
                _ => vec![],
            };
            Ok(new_note(Kind::Skill, name, "M", &requires, None))
        };
        let grades: Vec<CriterionInput> =
            (1..=4).map(|c| CriterionInput { criterion: c, grade: 1., state: None, gap: None, note: String::new() }).collect();
        let local = at("2026-11-04T09:00:00Z").naive_utc();
        let done =
            assignment::grade(&data, 0, &text, &grades, Grader::Tutor, "Good.", &s, at("2026-11-04T09:00:00Z"), local, read).unwrap();
        assert!(done.complete && done.score == Some(1.));
        assert_eq!(done.redo.as_ref().map(|r| r.parts.clone()), Some(vec![1]), "part 1 had help");
        let data = done.data;
        let record = Record::of(&data);
        // Backward pass: two criteria, both in part 1 (hinted): two right at half.
        let backward: Vec<&Evidence> = record.evidence.iter().filter(|e| e.skill == "Backward pass" && e.direct).collect();
        assert_eq!(backward.iter().map(|e| (e.right, e.assist)).collect::<Vec<_>>(), [(0.5, Assist::Hinted), (0.5, Assist::Hinted)]);
        // MLP classes: part 2, unaided.
        let mlp: Vec<&Evidence> = record.evidence.iter().filter(|e| e.skill == "MLP classes" && e.direct).collect();
        assert_eq!(mlp.iter().map(|e| (e.right, e.assist)).collect::<Vec<_>>(), [(1., Assist::Unaided)]);
        // Help in Evidence.md on MLP classes before the attempt: it preceded the unaided success.
        let mut data = data;
        let mlp_atom = data.atom_named("MLP classes").unwrap();
        let line = crate::evidence::help_line(
            at("2026-11-02T10:00:00Z").naive_local(),
            "MLP classes",
            "worked example",
            "a Layer of two Neurons",
            None,
        );
        data.evidence = crate::evidence::parse(&crate::evidence::append_help(None, "M", &line));
        let entries = history(&data, &record, mlp_atom);
        assert_eq!(entries.len(), 1);
        assert!(entries[0].unaided_success && entries[0].fraction == 1. && entries[0].grade == Some(1.));
        assert_eq!(entries[0].help_before.iter().map(|h| h.text.as_str()).collect::<Vec<_>>(), ["a Layer of two Neurons"]);
        // Backward pass's success was hinted: no help linked; its credit reached Graphs.
        let backward = history(&data, &record, data.atom_named("Backward pass").unwrap());
        assert!(!backward[0].unaided_success && backward[0].help_before.is_empty());
        let graphs = history(&data, &record, data.atom_named("Graphs").unwrap());
        // Credit through the graph (Backward pass, a quarter) and `uses:` (Topological sort, a half).
        assert_eq!((graphs[0].grade, graphs[0].via.clone()), (None, vec!["Backward pass".to_owned(), "Topological sort".to_owned()]));
    }

    #[test]
    fn conversation_counts_as_a_written_answer() {
        let mut data = lesson();
        let entry = crate::evidence::Entry {
            when: None,
            skill: "Graphs".into(),
            grade: 1.,
            kind: "written".into(),
            assist: Assist::Hinted,
            difficulty: 4,
            note: "drew it".into(),
            link: None,
        };
        let line = crate::evidence::entry_line(at("2026-11-03T10:00:00Z").naive_utc(), &entry);
        data.evidence = crate::evidence::parse(&crate::evidence::append_entry(None, "M", &line));
        let record = Record::of(&data);
        let e = record.evidence.iter().find(|e| e.skill == "Graphs").unwrap();
        assert!(
            (e.right - 4. / 3. * 0.5).abs() < 1e-12 && (e.wrong - 2. / 3. * 0.5).abs() < 1e-12 && e.slip == SLIP_WRITTEN && e.guess == 0.
        );
        assert_eq!(record.occasions[e.occasion].title, "conversation: \"drew it\"");
    }
}
