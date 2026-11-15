//! Practices: short exercises inside a skill's study (docs/learn-course-design.md,
//! "Practice inside study"; November 2, 2026). Macklin: "frequent
//! small-tests/exercises, maybe take at most 10 minutes to complete -> fire
//! a tutor event (for corrections), after each piece of content or
//! reading", placed "right after the content, and min 20 minutes of
//! study"; and "fair game for small practice checks like this to become
//! visible again to the user on the FSRS schedule based on review; just
//! not counting towards mastery, similar to memories". The study before a
//! practice was 20 minutes until November 5, 2026, when it became 10 at
//! Macklin's request ("I think we can change the rule to at least 10
//! minutes, 20 minutes is a bit arbitrary and 10 minutes of reading can
//! still be practiced"): in his Japanese course most grammar skills have a
//! single 10-minute reading, so `write_test` refused practices on 48 of 61
//! skills.
//!
//! - **What it is:** a test atom with `kind: practice` and `after:`, the
//!   content item it follows (`atom::Content::key`). It is suggested right
//!   after that item is marked done, before the next one.
//! - **Its rules** ([`problems`], which `write_test` applies): one skill;
//!   at most [`MAX_MINUTES`]; at least [`MIN_STUDY_MINUTES`] of study since
//!   the skill's previous practice (or its first item); one practice per
//!   item; questions marked `for: practice` in their pools (the measuring
//!   questions stay for checks); every code question with a check.
//! - **Grading:** multiple choice by the app, code by its check (it passes:
//!   right; it fails: a miss), written answers by the learner or the tutor.
//! - **Never mastery:** a practice is no occasion (`crate::history`) and
//!   gives the skill no FSRS review (`crate::grading`).
//! - **Its own schedule:** a practice with a miss gets an FSRS memory of
//!   its own, in its note as an atom's is ([`schedule`]); the Practice tab
//!   lists missed practices by unit and when each is due, and the learner
//!   reviews the ones they choose. A review ([`review_note`]) is a new
//!   test atom, `review_of:` the practice, asking the questions the
//!   practice missed; its result is the practice's next review.

use crate::atom::Atom;
use crate::library::DEFAULT_STUDY_MINUTES;
use crate::props::{body, link};
use crate::question::{self, Kind};
use crate::schedule::{Memory, Rating, Scheduler};
use crate::test_atom::{self, TestAtom, TestKind};
use chrono::{DateTime, NaiveDate, Utc};
use note_model::frontmatter::json_string;
use std::path::{Path, PathBuf};

/// The longest a practice may take, in minutes (its questions' `time`s).
pub const MAX_MINUTES: u32 = 10;

/// The study a practice follows, at least, in minutes: since the skill's
/// previous practice, or its first content item (20 until November 5, 2026).
pub const MIN_STUDY_MINUTES: u32 = 10;

/// The pool field that sets a question aside for practices
/// (`- for: practice`).
pub const POOL_FIELD: &str = "for";

/// Minutes of study a practice after item `content` of `atom` would
/// follow: the items after the previous practiced item (the highest of
/// `practiced` below `content`), up to `content` itself. Items without
/// `minutes` count [`DEFAULT_STUDY_MINUTES`].
pub fn study_before(atom: &Atom, content: usize, practiced: &[usize]) -> u32 {
    if content >= atom.content.len() {
        return 0;
    }
    let start = practiced.iter().copied().filter(|&i| i < content).max().map_or(0, |i| i + 1);
    (start..=content).map(|i| atom.content[i].minutes.unwrap_or(DEFAULT_STUDY_MINUTES)).sum()
}

/// Where practices could follow, with none yet: each item where
/// [`MIN_STUDY_MINUTES`] have gathered since the previous one (for the
/// agents' planning; `lesson_status` lists them).
pub fn points(atom: &Atom) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for i in 0..atom.content.len() {
        if study_before(atom, i, &out) >= MIN_STUDY_MINUTES {
            out.push(i);
        }
    }
    out
}

/// Why a practice on `skill`, after item `content`, with `questions`, can't
/// be written, if it can't. `practiced`: the skill's items that already
/// have a practice.
pub fn problems(skill: &Atom, content: usize, practiced: &[usize], questions: &[&question::Question]) -> Option<String> {
    let item = skill.content.get(content)?;
    if practiced.contains(&content) {
        return Some(format!("{} already has a practice after \"{}\"; one per content item.", skill.title, item.key()));
    }
    let study = study_before(skill, content, practiced);
    if study < MIN_STUDY_MINUTES {
        let suggest = (content + 1..skill.content.len()).find(|&i| study_before(skill, i, practiced) >= MIN_STUDY_MINUTES);
        let hint = match suggest {
            Some(i) => format!(" The first item after which there is: {} (\"{}\").", i + 1, skill.content[i].key()),
            None => " No later item of the skill reaches it either: its check covers the rest.".to_owned(),
        };
        return Some(format!(
            "A practice follows at least {MIN_STUDY_MINUTES} minutes of study since the skill's previous practice (or its first item); after item {} there are {study}.{hint}",
            content + 1
        ));
    }
    let seconds: u32 = questions.iter().map(|q| q.time.unwrap_or(test_atom::DEFAULT_QUESTION_MINUTES * 60)).sum();
    if seconds > MAX_MINUTES * 60 {
        return Some(format!(
            "A practice takes at most {MAX_MINUTES} minutes; these questions take {} (each question's `time`, else {} minutes). Use fewer or shorter ones.",
            seconds.div_ceil(60),
            test_atom::DEFAULT_QUESTION_MINUTES
        ));
    }
    if let Some(q) = questions.iter().find(|q| matches!(&q.kind, Kind::Code { check: None, .. })) {
        return Some(format!(
            "{}: a practice's code question needs a `check`: its check grades it, so the learner hears at once whether it worked.",
            q.heading
        ));
    }
    None
}

/// The questions a practice (or a review) missed: graded under full credit,
/// "I don't know" included.
pub fn missed(test: &TestAtom) -> Vec<usize> {
    test.questions
        .iter()
        .enumerate()
        .filter(|(_, q)| q.is_supported() && q.grade().is_some_and(|g| g < 1. - 1e-6))
        .map(|(i, _)| i)
        .collect()
}

/// The rating a practice's (or a review's) result gives the practice's
/// schedule: today's bands on its score (`test_atom::rating`).
pub fn rating(test: &TestAtom) -> Option<Rating> {
    let score = test.score_now()?;
    let graded: Vec<f32> = test.questions.iter().filter(|q| q.grade().is_some()).map(|q| f32::from(q.difficulty)).collect();
    let mean = graded.iter().sum::<f32>() / graded.len().max(1) as f32;
    Some(test_atom::rating(score, mean))
}

/// The practice's schedule after its result `test` (the practice itself,
/// or a review of it) at `at`: a first practice with no miss isn't
/// scheduled (`None`); otherwise its memory reviewed at the result's rating.
pub fn schedule(practice: &TestAtom, test: &TestAtom, scheduler: &Scheduler, at: DateTime<Utc>) -> Result<Option<Memory>, String> {
    let first = !test.is_review();
    if first && missed(test).is_empty() {
        return Ok(None);
    }
    let Some(rating) = rating(test) else { return Ok(None) };
    scheduler.review(&practice.memory, rating, at).map(Some)
}

/// A missed practice to review: scheduled (its first attempt had a miss).
pub fn is_scheduled(test: &TestAtom) -> bool {
    test.is_practice() && !test.is_review() && !test.memory.is_new()
}

/// A review's note: the questions `practice` missed (`practice_text` its
/// note), unanswered and renumbered; `None` when it missed none.
pub fn review_note(practice: &TestAtom, practice_text: &str, title: &str, lesson: &str) -> Option<String> {
    let missed = missed(practice);
    if missed.is_empty() {
        return None;
    }
    let body = body(practice_text);
    let sections = question::sections(body);
    let questions: Vec<String> = missed
        .iter()
        .enumerate()
        .filter_map(|(n, &i)| sections.get(i).map(|s| question::unanswered_section(&body[s.range.clone()], n + 1)))
        .collect();
    let skills: Vec<(String, Option<crate::atom::Bloom>)> = practice.tests.iter().map(|s| (s.clone(), None)).collect();
    let note = test_atom::new_note(TestKind::Practice, title, lesson, &skills, Some(&questions.join("\n")));
    let extra = format!("review_of: {}\n", json_string(&link(&practice.title)));
    // After `kind`, so it reads with the test's other fields.
    Some(note.replacen("kind: practice\n", &format!("kind: practice\n{extra}"), 1))
}

/// A review's title: "Review <practice> <date>", made unique by `taken`
/// (the lesson's test titles).
pub fn review_title(practice: &str, today: NaiveDate, taken: impl Fn(&str) -> bool) -> String {
    let base = crate::props::file_title(&format!("Review {practice} {today}"));
    let mut name = base.clone();
    let mut n = 2;
    while taken(&name) {
        name = format!("{base} {n}");
        n += 1;
    }
    name
}

/// A review starts its code questions from their starters: the file the
/// practice was answered in (`path`, absolute) is kept beside it, renamed
/// `<stem>.<date>.<ext>` (or `<stem>.<date>-2.<ext>` …). Returns where it
/// went, if it existed.
pub fn set_aside(path: &Path, today: NaiveDate) -> std::io::Result<Option<PathBuf>> {
    if !path.exists() {
        return Ok(None);
    }
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("answer");
    let ext = path.extension().and_then(|s| s.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
    let mut n = 1;
    loop {
        let suffix = if n == 1 { today.to_string() } else { format!("{today}-{n}") };
        let to = path.with_file_name(format!("{stem}.{suffix}{ext}"));
        if !to.exists() {
            std::fs::rename(path, &to)?;
            return Ok(Some(to));
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::question::{Response, with_grade, with_response};

    fn skill(minutes: &[u32]) -> Atom {
        let items: String = minutes
            .iter()
            .enumerate()
            .map(|(i, m)| format!("  - kind: reading\n    source: \"[[Book]]\"\n    range: \"§{}\"\n    minutes: {m}\n", i + 1))
            .collect();
        Atom::parse(
            "Learning/L/Atoms/Skills/S.md",
            &format!("---\ntype: skill-atom\nlesson: \"[[L]]\"\nbloom: apply\ncontent:\n{items}---\n# S\n"),
        )
        .unwrap()
    }

    #[test]
    fn practices_follow_ten_minutes_of_study() {
        let s = skill(&[4, 8, 15, 3, 2, 6]);
        assert_eq!(study_before(&s, 1, &[]), 12);
        assert_eq!(points(&s), vec![1, 2, 5], "4+8, then 15, then 3+2+6");
        assert_eq!(study_before(&s, 4, &[1, 2]), 5);
        let q = question::sections(
            "## Question 1\n\n- type: free-response\n- time: 4m\n\nWhy?\n\n### Answer\n\nBecause.\n\n### Rubric\n\n- Says why (1).\n",
        )
        .remove(0)
        .question;
        let why = problems(&s, 0, &[], &[&q]).unwrap();
        assert!(
            why.contains("at least 10 minutes") && why.contains("after item 1 there are 4") && why.contains("item after which there is: 2"),
            "{why}"
        );
        assert!(problems(&s, 1, &[], &[&q]).is_none());
        assert!(problems(&s, 1, &[1], &[&q]).unwrap().contains("one per content item"));
        let later = problems(&s, 3, &[1, 2], &[&q]).unwrap();
        assert!(later.contains("there are 3") && later.contains("item after which there is: 6"), "item 6 still reaches 11: {later}");
        let long = question::sections(
            "## Question 1\n\n- type: free-response\n- time: 11m\n\nWhy?\n\n### Answer\n\nB.\n\n### Rubric\n\n- C (1).\n",
        )
        .remove(0)
        .question;
        assert!(problems(&s, 1, &[], &[&long]).unwrap().contains("at most 10 minutes"));
        let code = question::sections("## Question 1\n\n- type: code\n- language: python\n- file: Exercises/a.py\n\nWrite f.\n\n### Starter\n\n```python\ndef f(): ...\n```\n\n### Answer\n\n```python\ndef f(): return 1\n```\n").remove(0).question;
        assert!(problems(&s, 1, &[], &[&code]).unwrap().contains("needs a `check`"));
    }

    const PRACTICE: &str = "## Question 1\n\n- type: free-response\n- objective: [[S]]\n- difficulty: 3\n\nWhy?\n\n### Answer\n\nBecause.\n\n### Rubric\n\n- Says why (1).\n\n## Question 2\n\n- type: multiple-choice\n- objective: [[S]]\n- difficulty: 3\n\nWhich?\n\n- [x] A\n- [ ] B\n";

    fn taken(grades: (f32, bool)) -> (TestAtom, String) {
        let note = test_atom::new_note(TestKind::Practice, "Practice S", "L", &[("S".into(), None)], Some(PRACTICE))
            .replace("kind: practice\n", "kind: practice\nafter: \"[[Book]] · §2\"\n");
        let start = note.len() - body(&note).len();
        let mut b = body(&note).to_owned();
        b = with_response(&b, 0, &Response { answered: Some(Utc::now()), answer: "Since.".into(), ..Default::default() }).unwrap();
        b = with_grade(&b, 0, grades.0, question::Grader::Learner, "").unwrap();
        b = with_response(&b, 1, &Response::choice(if grades.1 { 0 } else { 1 }, grades.1, 5, String::new())).unwrap();
        let text = format!("{}{b}", &note[..start]);
        (TestAtom::parse("Learning/L/Atoms/Quizzes/Practice S.md", &text).unwrap(), text)
    }

    #[test]
    fn a_missed_practice_is_scheduled_and_its_review_asks_the_misses() {
        let scheduler = Scheduler::default();
        let now = Utc::now();
        let (clean, _) = taken((1., true));
        assert_eq!(clean.after.as_deref(), Some("[[Book]] · §2"));
        assert!(missed(&clean).is_empty());
        assert_eq!(schedule(&clean, &clean, &scheduler, now).unwrap(), None, "no miss, no schedule");
        let (half, text) = taken((1., false));
        assert_eq!(missed(&half), vec![1]);
        let memory = schedule(&half, &half, &scheduler, now).unwrap().unwrap();
        assert!(memory.due.is_some() && !memory.is_new());
        let review = review_note(&half, &text, "Review Practice S 2026-11-03", "L").unwrap();
        let parsed = TestAtom::parse("Learning/L/Atoms/Quizzes/Review.md", &review).unwrap();
        assert!(parsed.is_review() && parsed.review_of.as_deref() == Some("Practice S"));
        assert_eq!(parsed.questions.len(), 1);
        assert!(parsed.questions[0].response.is_none() && parsed.questions[0].heading == "Question 1" && review.contains("Which?"));
        assert!(review_note(&clean, &taken((1., true)).1, "R", "L").is_none());
        // A review's result moves the practice's schedule, misses or not.
        let mut practice = half.clone();
        practice.memory = memory;
        let (all_right, _) = taken((1., true));
        let reviewed = TestAtom { review_of: Some("Practice S".into()), ..all_right };
        let next = schedule(&practice, &reviewed, &scheduler, now + chrono::Duration::days(1)).unwrap().unwrap();
        assert!(next.reps > practice.memory.reps);
        assert_eq!(
            review_title("Practice S", NaiveDate::from_ymd_opt(2026, 11, 3).unwrap(), |t| t == "Review Practice S 2026-11-03"),
            "Review Practice S 2026-11-03 2"
        );
    }

    #[test]
    fn a_review_keeps_the_old_answer_beside_its_file() {
        let dir = std::env::temp_dir().join(format!("learn-practice-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("summarize.py");
        let day = NaiveDate::from_ymd_opt(2026, 11, 3).unwrap();
        assert_eq!(set_aside(&file, day).unwrap(), None);
        std::fs::write(&file, "old").unwrap();
        assert_eq!(set_aside(&file, day).unwrap(), Some(dir.join("summarize.2026-11-03.py")));
        std::fs::write(&file, "older").unwrap();
        assert_eq!(set_aside(&file, day).unwrap(), Some(dir.join("summarize.2026-11-03-2.py")));
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
