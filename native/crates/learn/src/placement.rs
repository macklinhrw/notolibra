//! A placement asked adaptively (docs/learn-course-design.md, section 5,
//! "Placement (reassessment)"; docs/research/learn-zpd-and-probing.md,
//! principles 2 and 3): "where should this learner start?", one question
//! at a time, each chosen after the last answer, never deciding on one
//! wrong answer.
//!
//! A placement is a test atom (`kind: placement`) whose questions are the
//! **candidates** the quiz writer drew from the pool. The app asks some of
//! them: [`plan`] picks the next after each answer, and says when to stop.
//! On finishing, the questions never asked are taken out of the test's note
//! ([`asked_only`]), so they stay unused in their pools; those asked are
//! marked used there (`pool::mark_used`, by [`pool_ref`]).
//!
//! The search, as the design states it:
//!
//! 1. **Each skill keeps its estimate** (`crate::measure`): the lesson's
//!    evidence with the placement's answers so far counted as if the test
//!    were taken, so credit flows down to prerequisites and a diagnosed gap
//!    names its skill, exactly as once it is scored.
//! 2. **Decided:** passed (the low end at the pass bar), placed (resting on
//!    credit through a harder skill), or *not yet* (the high end under the
//!    pass bar: two wrong answers, or a gap; one wrong answer leaves the high
//!    end at 0.605, just over it). A skill built on a skill decided *not yet*
//!    isn't asked about in this placement (the surmise relation), nor marked
//!    failed.
//! 3. **Ask next where an answer decides the most:** for each undecided
//!    skill with a question left, the uncertainty of its pass decision (the
//!    chance it is past the bar, nearest one half, is most uncertain) times
//!    how many undecided skills the answer would settle: itself, the
//!    prerequisites a success credits (`history::credited`) and the skills
//!    built on it, which a failure would leave not worth asking about. A
//!    written or code question first, at the difficulty nearest where the
//!    learner is about as likely to miss as to succeed.
//!    A skill whose answer is mostly implied already (below a skill
//!    answered well, or above one answered badly) counts a quarter, so the
//!    questions go to the edge first.
//! 4. **Start** in the middle of the graph (the median depth), where an
//!    answer splits it most, or at the top when the learner reported study
//!    beyond the lesson ([`Start`]).
//! 5. **Stop** when every skill in the placement is decided (or has no
//!    question left), or at the time budget ([`BUDGET_SECONDS`]).
//!
//! Written answers count once graded (by the tutor, or yourself); until
//! then a code answer counts by its check (pass 1, fail 0), and a written
//! one waits. "I don't know" is graded 0 at once.

use crate::atom::Kind as AtomKind;
use crate::history;
use crate::library::LessonData;
use crate::measure::{Measure, PASS_BAR};
use crate::props::{Props, body, same_name};
use crate::question::{self, Kind, Question};
use crate::test_atom::Status;
use chrono::{DateTime, Utc};

/// A placement's time budget (the design's default, 20 minutes).
pub const BUDGET_SECONDS: u32 = 20 * 60;
/// How much a skill's answer is worth when it is mostly implied already:
/// below a skill answered well, or above one answered badly.
const IMPLIED: f32 = 0.25;

/// Where a placement starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Start {
    /// The middle of the lesson's graph, where an answer splits it most.
    #[default]
    Middle,
    /// The most advanced skills: the learner reported study beyond the
    /// lesson ("I took calculus since").
    Top,
}

impl Start {
    /// From the notes: the test's `start: top`, else the lesson's
    /// `reported_study` (what the learner said they studied since), else
    /// the middle.
    pub fn from_notes(test_note: &str, lesson_note: &str) -> Start {
        let test = Props::read(test_note);
        match test.text("start").map(str::trim) {
            Some("top") => return Start::Top,
            Some("middle") => return Start::Middle,
            _ => {}
        }
        let lesson = Props::read(lesson_note);
        if lesson.text("reported_study").is_some_and(|s| !s.trim().is_empty()) { Start::Top } else { Start::Middle }
    }
}

/// How a skill is decided in the placement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decided {
    /// The low end at the pass bar.
    Passed,
    /// Resting on credit through a harder skill (`Measure::placed`).
    Placed,
    /// The high end under the pass bar.
    NotYet,
    /// Built on a skill decided not yet: not asked about now.
    Excluded,
}

impl Decided {
    pub fn label(self) -> &'static str {
        match self {
            Decided::Passed => "passed",
            Decided::Placed => "placed",
            Decided::NotYet => "not yet",
            Decided::Excluded => "after its prerequisites",
        }
    }
}

/// One skill of the placement as the search sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct SkillState {
    /// Its atom's index.
    pub atom: usize,
    pub measure: Measure,
    /// The chance it is past the pass bar.
    pub chance: f32,
    pub decided: Option<Decided>,
    /// What an answer on it is worth now (0 when decided or with no
    /// question left).
    pub weight: f32,
    /// Its questions not asked yet.
    pub left: usize,
}

/// Why a placement stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// Every skill in it is decided.
    Decided,
    /// The time budget is spent.
    Time,
    /// Undecided skills remain, but no question on them is left.
    NoQuestions,
}

/// The search's state after the answers so far.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// The placement's skills, in the lesson's order.
    pub skills: Vec<SkillState>,
    /// The question to ask next (its index in the test), unless it stops.
    pub next: Option<usize>,
    pub stop: Option<Stop>,
    /// Seconds spent so far.
    pub spent: u32,
}

impl Plan {
    /// How many of its skills are decided.
    pub fn decided(&self) -> usize {
        self.skills.iter().filter(|s| s.decided.is_some()).count()
    }
}

/// A question's grade for the search: its grade; a code answer not graded
/// yet, by its check; else none (a written answer waiting).
fn provisional(q: &Question) -> Option<f32> {
    if !q.is_answered() {
        return None;
    }
    q.grade().or_else(|| q.response.as_ref().and_then(|r| r.check.as_ref()).map(|c| if c.passed { 1. } else { 0. }))
}

/// The chance a proficiency is past `bar`, from a measure's low end (20th
/// percentile), estimate (taken as the median) and high end (80th): the
/// distribution's CDF drawn through those points.
pub fn chance_past(m: &Measure, bar: f32) -> f32 {
    let (low, high) = (m.low.min(m.high), m.high.max(m.low));
    let mid = m.estimate.clamp(low, high);
    let points = [(0f32, 0f32), (low, 0.2), (mid, 0.5), (high, 0.8), (1., 1.)];
    let mut cdf = 1.;
    for pair in points.windows(2) {
        let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
        if bar <= x1 {
            cdf = if x1 - x0 <= 1e-6 { y1 } else { y0 + (y1 - y0) * ((bar - x0) / (x1 - x0)).clamp(0., 1.) };
            break;
        }
    }
    (1. - cdf).clamp(0., 1.)
}

/// The placement's skills: the test's, else every skill of the lesson; in
/// the lesson's order.
fn scope(data: &LessonData, ti: usize) -> Vec<usize> {
    let test = &data.tests[ti];
    let named: Vec<usize> =
        test.tests.iter().filter_map(|s| data.atom_named(s)).filter(|&i| data.atoms[i].kind == AtomKind::Skill).collect();
    let order = data.skill_order();
    if named.is_empty() { order } else { order.into_iter().filter(|i| named.contains(i)).collect() }
}

/// Skills (of `among`) that require `skill`, directly or through others.
fn built_on(data: &LessonData, skill: usize, among: &[usize]) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    let mut frontier = vec![skill];
    while let Some(s) = frontier.pop() {
        for &other in among {
            if other != skill && !out.contains(&other) && data.atoms[other].requires.iter().any(|r| same_name(r, &data.atoms[s].title)) {
                out.push(other);
                frontier.push(other);
            }
        }
    }
    out
}

/// The search after the answers so far: each skill's estimate and decision,
/// the next question (never one in `asked`, the questions already shown),
/// and whether to stop. `extra` is the time on the question being shown,
/// not yet in its response.
pub fn plan(data: &LessonData, ti: usize, asked: &[usize], start: Start, extra: u32, now: DateTime<Utc>) -> Plan {
    let test = &data.tests[ti];
    let spent = test.questions.iter().filter_map(|q| q.response.as_ref()).map(|r| r.seconds).sum::<u32>() + extra;
    // The lesson as if the placement were taken with its answers so far.
    let mut trial = data.clone();
    {
        let t = &mut trial.tests[ti];
        t.status = Status::Taken;
        t.taken = Some(now);
        for q in &mut t.questions {
            match provisional(q) {
                Some(grade) => {
                    if let Some(r) = q.response.as_mut() {
                        r.grade = Some(grade);
                    }
                }
                None => q.response = None,
            }
        }
    }
    trial.refresh_measures();
    let skills = scope(data, ti);
    let answered_any = test.questions.iter().any(|q| provisional(q).is_some());
    // Decisions: passed, placed, not yet; then what rests on a not-yet skill.
    let mut decided: Vec<Option<Decided>> = skills
        .iter()
        .map(|&s| {
            let m = trial.measure(s);
            if m.passed() {
                Some(Decided::Passed)
            } else if m.placed() {
                Some(Decided::Placed)
            } else if m.not_yet() {
                Some(Decided::NotYet)
            } else {
                None
            }
        })
        .collect();
    for (k, &s) in skills.iter().enumerate() {
        if decided[k] == Some(Decided::NotYet) {
            for above in built_on(data, s, &skills) {
                let j = skills.iter().position(|&x| x == above).unwrap_or(k);
                if decided[j].is_none() {
                    decided[j] = Some(Decided::Excluded);
                }
            }
        }
    }
    let undecided = |atom: usize| skills.iter().position(|&x| x == atom).is_some_and(|j| decided[j].is_none());
    // The questions left on each skill.
    let left_on = |atom: usize| -> Vec<usize> {
        (0..test.questions.len())
            .filter(|&i| {
                let q = &test.questions[i];
                q.is_supported()
                    && !q.is_answered()
                    && !asked.contains(&i)
                    && test.objective_of(q).is_some_and(|o| same_name(o, &data.atoms[atom].title))
            })
            .collect()
    };
    // Which way a skill's own answers lean: up (more right than wrong) or down.
    let lean = |atom: usize| -> Option<bool> {
        let m = trial.measure(atom);
        (m.newest_direct.is_some() && m.has_evidence()).then_some(m.estimate > 0.5)
    };
    // Below a skill whose answers lean up, or above one leaning down, a
    // skill's answer is mostly implied already (the surmise relation): it
    // waits while the frontier is open.
    let implied = |atom: usize| -> bool {
        let below_success = built_on(data, atom, &skills).into_iter().any(|above| lean(above) == Some(true));
        let above_failure =
            skills.iter().any(|&below| below != atom && built_on(data, below, &skills).contains(&atom) && lean(below) == Some(false));
        below_success || above_failure
    };
    let mut states: Vec<SkillState> = Vec::new();
    for (k, &s) in skills.iter().enumerate() {
        let measure = trial.measure(s).into_owned();
        let chance = chance_past(&measure, PASS_BAR);
        let left = left_on(s).len();
        let weight = if decided[k].is_some() || left == 0 {
            0.
        } else {
            let uncertainty = 1. - (2. * chance - 1.).abs();
            let below = history::credited(data, &data.atoms[s].title, &[])
                .iter()
                .filter_map(|(name, _)| data.atom_named(name))
                .filter(|&i| undecided(i))
                .count();
            let above = built_on(data, s, &skills).into_iter().filter(|&i| undecided(i)).count();
            let frontier = if implied(s) { IMPLIED } else { 1. };
            uncertainty.max(0.05) * (1 + below + above) as f32 * frontier
        };
        states.push(SkillState { atom: s, measure, chance, decided: decided[k], weight, left });
    }
    if spent >= BUDGET_SECONDS {
        return Plan { skills: states, next: None, stop: Some(Stop::Time), spent };
    }
    // The first question: at the top (the skills nothing undecided is built
    // on), or in the middle (the median depth of the skills it can ask on).
    let depth = |atom: usize| -> usize {
        let mut d = 0;
        let mut level = vec![atom];
        while !level.is_empty() && d < skills.len() {
            level = level
                .iter()
                .flat_map(|&a| {
                    data.atoms[a].requires.iter().filter_map(|r| data.atom_named(r)).filter(|i| skills.contains(i)).collect::<Vec<_>>()
                })
                .collect();
            if !level.is_empty() {
                d += 1;
            }
        }
        d
    };
    let open: Vec<&SkillState> = states.iter().filter(|st| st.weight > 0.).collect();
    let candidates: Vec<&SkillState> = if answered_any {
        open
    } else {
        match start {
            Start::Top => open.into_iter().filter(|st| built_on(data, st.atom, &skills).into_iter().all(|i| !undecided(i))).collect(),
            Start::Middle => {
                let mut depths: Vec<usize> = open.iter().map(|st| depth(st.atom)).collect();
                depths.sort_unstable();
                let middle = depths.get(depths.len().saturating_sub(1) / 2).copied().unwrap_or(0);
                open.into_iter().filter(|st| depth(st.atom) == middle).collect()
            }
        }
    };
    // The highest weight; ties go to the lesson's order.
    let best = candidates.iter().copied().fold(None::<&SkillState>, |best, st| match best {
        Some(b) if b.weight + 1e-4 >= st.weight => Some(b),
        _ => Some(st),
    });
    let Some(best) = best else {
        let stop = if states.iter().all(|s| s.decided.is_some()) { Stop::Decided } else { Stop::NoQuestions };
        return Plan { skills: states, next: None, stop: Some(stop), spent };
    };
    // A written or code question first, at the difficulty where a miss and a
    // success are about as likely (1 + 4 × the estimate).
    let target = (1. + 4. * best.measure.estimate).round().clamp(1., 5.) as i32;
    let next = left_on(best.atom).into_iter().min_by_key(|&i| {
        let q = &test.questions[i];
        let choice = matches!(q.kind, Kind::MultipleChoice { .. });
        (choice, (i32::from(q.difficulty) - target).abs(), i)
    });
    Plan { skills: states, next, stop: None, spent }
}

/// The questions a placement asked so far, in the order they were
/// answered (an answer's time, then the note's order).
pub fn asked_order(questions: &[Question]) -> Vec<usize> {
    let mut asked: Vec<usize> = (0..questions.len()).filter(|&i| questions[i].is_answered()).collect();
    asked.sort_by_key(|&i| (questions[i].response.as_ref().and_then(|r| r.answered), i));
    asked
}

/// A placement's body with only the questions `asked`, in that order,
/// renumbered `## Question 1`, `## Question 2`, …: the others are left in
/// their pools, unused.
pub fn asked_only(body_text: &str, asked: &[usize]) -> String {
    let sections = question::sections(body_text);
    let head = sections.first().map_or(body_text, |s| &body_text[..s.range.start]);
    let mut out = head.to_owned();
    for (n, &i) in asked.iter().enumerate() {
        let Some(s) = sections.get(i) else { continue };
        let text = &body_text[s.range.clone()];
        let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
        let _ = first;
        out.push_str(&format!("## Question {}\n{}", n + 1, rest.trim_end_matches('\n')));
        out.push_str("\n\n");
    }
    let trimmed = out.trim_end_matches('\n').len();
    out.truncate(trimmed);
    out.push('\n');
    out
}

/// `content` (a test's note) with only the questions `asked`.
pub fn note_asked_only(content: &str, asked: &[usize]) -> String {
    let start = content.len() - body(content).len();
    format!("{}{}", &content[..start], asked_only(&content[start..], asked))
}

/// A test question's place in its pool (`pool: "[[<pool note>#<id>]]"`):
/// the pool note's vault path (with `.md`) and the question's id.
pub fn pool_ref(q: &Question) -> Option<(String, String)> {
    let raw = q.field("pool")?;
    let inner = raw.trim().trim_start_matches("[[").trim_end_matches("]]");
    let target = inner.split('|').next().unwrap_or("").trim();
    let (path, id) = target.rsplit_once('#')?;
    let path = if path.ends_with(".md") { path.to_owned() } else { format!("{path}.md") };
    Some((path, id.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atom::{Atom, new_note};
    use crate::question::{Grader, Response};
    use crate::test_atom::{TestAtom, TestKind};

    const SKILLS: [&str; 5] = ["A", "B", "C", "D", "E"];

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-11-03T10:00:00Z").unwrap().with_timezone(&Utc)
    }

    /// A chain A ← B ← C ← D ← E, and a placement on all five with three
    /// written candidates on each and one multiple-choice.
    fn lesson() -> LessonData {
        let mut data = LessonData::default();
        data.lesson.folder = "Learning/P".into();
        data.lesson.title = "P".into();
        for (i, name) in SKILLS.iter().enumerate() {
            let requires: Vec<String> = if i == 0 { Vec::new() } else { vec![SKILLS[i - 1].to_owned()] };
            data.atoms.push(
                Atom::parse(&format!("Learning/P/Atoms/Skills/{name}.md"), &new_note(AtomKind::Skill, name, "P", &requires, None)).unwrap(),
            );
        }
        let mut questions = String::new();
        let mut n = 0;
        for name in SKILLS {
            n += 1;
            questions.push_str(&format!("## Question {n}\n\n- type: multiple-choice\n- objective: [[{name}]]\n- difficulty: 3\n- pool: \"[[Learning/P/Research/Questions/{name}#Q9]]\"\n\nPick.\n\n- [x] Yes\n- [ ] No\n\n"));
            for d in [2, 3, 4] {
                n += 1;
                questions.push_str(&format!("## Question {n}\n\n- type: free-response\n- objective: [[{name}]]\n- difficulty: {d}\n- pool: \"[[Learning/P/Research/Questions/{name}#Q{d}]]\"\n\nExplain {name}.\n\n### Answer\n\nIt.\n\n### Rubric\n\n- Says it (1).\n\n"));
            }
        }
        let skills: Vec<(String, Option<crate::atom::Bloom>)> = SKILLS.iter().map(|s| (s.to_string(), None)).collect();
        let note = crate::test_atom::new_note(TestKind::Placement, "Placement P", "P", &skills, Some(&questions));
        data.tests.push(TestAtom::parse("Learning/P/Atoms/Quizzes/Placement P.md", &note).unwrap());
        data.refresh_measures();
        data
    }

    fn objective(data: &LessonData, i: usize) -> String {
        data.tests[0].questions[i].objective.clone()
    }

    /// Answers question `i` with `grade` (written, graded by the tutor).
    fn answer(data: &mut LessonData, i: usize, grade: f32, seconds: u32) {
        let at = now() + chrono::Duration::seconds(i as i64);
        let q = &mut data.tests[0].questions[i];
        q.response = Some(Response {
            answered: Some(at),
            answer: "my answer".into(),
            seconds,
            grade: Some(grade),
            graded: Some(Grader::Tutor),
            ..Default::default()
        });
    }

    fn state<'a>(plan: &'a Plan, data: &LessonData, name: &str) -> &'a SkillState {
        plan.skills.iter().find(|s| data.atoms[s.atom].title == name).unwrap()
    }

    #[test]
    fn it_starts_in_the_middle_with_a_written_question() {
        let data = lesson();
        let plan = plan(&data, 0, &[], Start::Middle, 0, now());
        let next = plan.next.expect("a question");
        assert_eq!(objective(&data, next), "C", "the middle of A ← … ← E splits it most");
        assert!(matches!(data.tests[0].questions[next].kind, Kind::FreeResponse), "written before multiple choice");
        assert_eq!(data.tests[0].questions[next].difficulty, 3, "a fresh estimate (0.5) wants difficulty 3");
        assert_eq!(plan.stop, None);
    }

    #[test]
    fn reported_study_starts_at_the_top() {
        let data = lesson();
        let plan = plan(&data, 0, &[], Start::Top, 0, now());
        assert_eq!(objective(&data, plan.next.unwrap()), "E");
        assert_eq!(Start::from_notes("---\ntype: test-atom\nstart: top\n---\n", ""), Start::Top);
        assert_eq!(
            Start::from_notes("---\ntype: test-atom\n---\n", "---\ntype: lesson\nreported_study: \"calculus since\"\n---\n"),
            Start::Top
        );
        assert_eq!(Start::from_notes("---\ntype: test-atom\n---\n", "---\ntype: lesson\n---\n"), Start::Middle);
    }

    #[test]
    fn one_wrong_answer_never_decides_and_two_exclude_what_rests_on_it() {
        let mut data = lesson();
        let first = plan(&data, 0, &[], Start::Middle, 0, now()).next.unwrap();
        assert_eq!(objective(&data, first), "C");
        answer(&mut data, first, 0., 60);
        let after_one = plan(&data, 0, &[first], Start::Middle, 0, now());
        let c = state(&after_one, &data, "C");
        assert_eq!(c.decided, None, "one wrong answer leaves the high end just over the bar");
        assert!(c.measure.high >= PASS_BAR && c.measure.high < 0.62, "{:?}", c.measure);
        assert!(after_one.next.is_some_and(|n| n != first));
        // A second wrong answer on C: not yet, and D and E aren't asked about.
        let second = (0..data.tests[0].questions.len())
            .find(|&i| i != first && objective(&data, i) == "C" && matches!(data.tests[0].questions[i].kind, Kind::FreeResponse))
            .unwrap();
        answer(&mut data, second, 0., 60);
        let after_two = plan(&data, 0, &[first, second], Start::Middle, 0, now());
        assert_eq!(state(&after_two, &data, "C").decided, Some(Decided::NotYet));
        assert_eq!(state(&after_two, &data, "D").decided, Some(Decided::Excluded));
        assert_eq!(state(&after_two, &data, "E").decided, Some(Decided::Excluded));
        let next = after_two.next.unwrap();
        assert!(["A", "B"].contains(&objective(&data, next).as_str()), "below the gap: {}", objective(&data, next));
    }

    #[test]
    fn right_answers_climb_and_the_search_stops_once_everything_is_decided() {
        let mut data = lesson();
        let mut asked = Vec::new();
        let mut path = Vec::new();
        let stop = loop {
            let p = plan(&data, 0, &asked, Start::Middle, 0, now());
            if let Some(stop) = p.stop {
                break (stop, p);
            }
            let next = p.next.unwrap();
            asked.push(next);
            path.push(objective(&data, next));
            answer(&mut data, next, 1., 45);
            assert!(asked.len() <= 20, "it never stopped: {path:?}");
        };
        let (stop, last) = stop;
        assert_eq!(stop, Stop::Decided, "{path:?}");
        assert_eq!(path[0], "C");
        assert!(path.iter().all(|s| s != "A" && s != "B"), "credit places what C builds on: {path:?}");
        assert_eq!(state(&last, &data, "E").decided, Some(Decided::Passed));
        assert!(matches!(state(&last, &data, "A").decided, Some(Decided::Placed | Decided::Passed)));
        assert!(last.decided() == 5);
    }

    #[test]
    fn the_time_budget_stops_it() {
        let mut data = lesson();
        let first = plan(&data, 0, &[], Start::Middle, 0, now()).next.unwrap();
        answer(&mut data, first, 1., BUDGET_SECONDS - 30);
        assert_eq!(plan(&data, 0, &[first], Start::Middle, 0, now()).stop, None);
        assert_eq!(plan(&data, 0, &[first], Start::Middle, 40, now()).stop, Some(Stop::Time));
    }

    #[test]
    fn a_written_answer_waits_for_its_grade_and_dont_know_counts_at_once() {
        let mut data = lesson();
        let first = plan(&data, 0, &[], Start::Middle, 0, now()).next.unwrap();
        // Answered, not graded: no evidence yet.
        data.tests[0].questions[first].response =
            Some(Response { answered: Some(now()), answer: "x".into(), seconds: 30, ..Default::default() });
        let waiting = plan(&data, 0, &[first], Start::Middle, 0, now());
        assert!(!state(&waiting, &data, "C").measure.has_evidence());
        assert!(waiting.next.is_some_and(|n| n != first));
        // "I don't know": graded 0 by the app at once.
        data.tests[0].questions[first].response = Some(Response { answered: Some(now()), ..Response::dont_know(20, String::new()) });
        let known = plan(&data, 0, &[first], Start::Middle, 0, now());
        assert!(state(&known, &data, "C").measure.has_evidence());
        assert!(state(&known, &data, "C").measure.estimate < 0.5);
    }

    #[test]
    fn the_chance_past_the_bar_follows_the_range() {
        let m = Measure::none();
        assert!((chance_past(&m, PASS_BAR) - 0.4).abs() < 0.02, "uniform: {}", chance_past(&m, PASS_BAR));
        let sure = Measure { estimate: 0.9, low: 0.85, high: 0.95, ..Measure::none() };
        assert!(chance_past(&sure, PASS_BAR) > 0.8);
        let not = Measure { estimate: 0.3, low: 0.2, high: 0.45, ..Measure::none() };
        assert!(chance_past(&not, PASS_BAR) < 0.2);
    }

    #[test]
    fn unasked_questions_leave_the_note_and_asked_ones_point_to_their_pools() {
        let data = lesson();
        let note = crate::test_atom::new_note(
            TestKind::Placement,
            "Placement P",
            "P",
            &[("C".into(), None)],
            Some(
                "## Question 1\n\n- type: multiple-choice\n- objective: [[C]]\n- pool: \"[[Learning/P/Research/Questions/C#Q1]]\"\n\nOne?\n\n- [x] Yes\n- [ ] No\n\n## Question 2\n\n- type: multiple-choice\n- objective: [[C]]\n- pool: \"[[Learning/P/Research/Questions/C#Q2]]\"\n\nTwo?\n\n- [x] Yes\n- [ ] No\n\n## Question 3\n\n- type: multiple-choice\n- objective: [[C]]\n\nThree?\n\n- [x] Yes\n- [ ] No\n",
            ),
        );
        let kept = note_asked_only(&note, &[2, 0]);
        let test = TestAtom::parse("Learning/P/Atoms/Quizzes/Placement P.md", &kept).unwrap();
        assert_eq!(test.questions.len(), 2);
        assert_eq!(test.questions.iter().map(|q| q.heading.clone()).collect::<Vec<_>>(), ["Question 1", "Question 2"]);
        assert_eq!(test.questions[0].prompt, "Three?");
        assert_eq!(test.questions[1].prompt, "One?");
        assert!(kept.starts_with("---\ntype: test-atom"));
        assert_eq!(pool_ref(&test.questions[1]), Some(("Learning/P/Research/Questions/C.md".to_owned(), "Q1".to_owned())));
        assert_eq!(pool_ref(&test.questions[0]), None);
        let _ = data;
        // The asked order is the answers' order.
        let mut questions = TestAtom::parse("x.md", &note).unwrap().questions;
        questions[2].response = Some(Response { answered: Some(now()), chosen: Some(0), grade: Some(1.), ..Default::default() });
        questions[0].response =
            Some(Response { answered: Some(now() + chrono::Duration::seconds(5)), chosen: Some(0), grade: Some(1.), ..Default::default() });
        assert_eq!(asked_order(&questions), [2, 0]);
    }
}
