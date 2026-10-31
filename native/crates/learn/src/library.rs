//! Every lesson in the vault's `Learning` folder, with its atoms, tests,
//! explainers and the day's reviews, and the queue of what to do today.
//!
//! An atom or test belongs to the lesson whose folder holds it (the
//! deepest one, when lessons nest). Notes in `Learning` that are none of
//! these are ignored.
//!
//! **The day's queue** ([`Library::queue`]), per lesson, in this order:
//! 1. memory atoms due (most overdue first), as flashcards;
//! 2. tests not yet taken whose skills are all unlocked (diagnostics
//!    always);
//! 3. skills due with no test waiting: they need a new quiz;
//! 4. new atoms in the lesson's order: memories to recall, skills to learn
//!    (read the explainer, then a quiz).
//!
//! Reviews (1, 3) keep within the lesson's `reviews_per_day`, new atoms
//! (4) within its `new_per_day`, less what today's log already counts, and
//! all lessons within [`DAILY_NEW`] and [`DAILY_REVIEWS`]. A new atom
//! waits until every atom it requires in its lesson is mastered, so a
//! lesson moves on one objective at a time.

use crate::atom::{Atom, Kind};
use crate::graph;
use crate::lesson::Lesson;
use crate::log;
use crate::props::same_name;
use crate::schedule::Scheduler;
use crate::test_atom::TestAtom;
use chrono::{DateTime, NaiveDate, Utc};
use std::path::Path;

/// Limits over every lesson, as Anki's global limits.
pub const DAILY_NEW: u32 = 30;
pub const DAILY_REVIEWS: u32 = 300;
/// The shortest interval a mastered memory has.
pub const MASTERED_INTERVAL: chrono::Duration = chrono::Duration::days(1);
/// The test questions a skill needs answered before it can be mastered:
/// fewer can't tell knowing from luck (a diagnostic's two and a quiz's four).
pub const MIN_EVIDENCE: u32 = 6;
/// The FSRS stability (days) at which a skill counts as fully held.
pub const HELD_STABILITY: f32 = 7.;
/// A skill passed (what builds on it unlocks): its last test at least this
/// score (a Good rating) …
pub const PASS_SCORE: f32 = 0.75;
/// … with at least this many questions answered on it (a quiz's worth).
pub const PASS_EVIDENCE: u32 = 4;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LessonData {
    pub lesson: Lesson,
    pub atoms: Vec<Atom>,
    pub tests: Vec<TestAtom>,
    /// HTML files in the lesson's folder (explainers), vault-relative.
    pub pages: Vec<String>,
    /// Today's new atoms and reviews, from the log.
    pub done_today: (u32, u32),
    /// The review log's text, if there is one.
    pub log: Option<String>,
    /// Its objectives' question pools (`Research/Questions/`).
    pub pools: Vec<crate::pool::Pool>,
}

impl Default for Lesson {
    fn default() -> Self {
        Lesson::parse("Learning/Lesson/Lesson.md", "---\ntype: lesson\n---\n").unwrap()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Library {
    pub lessons: Vec<LessonData>,
}

/// What one thing in the queue is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// A memory atom to recall.
    Memory(usize),
    /// A skill atom to learn (new) or that needs a new quiz (due).
    Skill(usize),
    /// A test atom to take.
    Test(usize),
}

/// One thing to do today.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Queued {
    pub lesson: usize,
    pub item: Item,
    /// Learned for the first time (a test: one of its skills is new).
    pub new: bool,
}

/// How far a lesson is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    pub mastered: usize,
    pub learning: usize,
    pub total: usize,
}

impl LessonData {
    pub fn atom_named(&self, name: &str) -> Option<usize> {
        self.atoms.iter().position(|a| same_name(&a.title, name))
    }

    pub fn test_named(&self, name: &str) -> Option<usize> {
        self.tests.iter().position(|t| same_name(&t.title, name))
    }

    /// The tests covering a skill, newest first.
    pub fn tests_of(&self, atom: usize) -> Vec<usize> {
        let Some(skill) = self.atoms.get(atom) else { return Vec::new() };
        let mut found: Vec<usize> = (0..self.tests.len()).filter(|&t| self.tests[t].tests.iter().any(|s| same_name(s, &skill.title))).collect();
        found.sort_by(|&a, &b| self.tests[b].taken.cmp(&self.tests[a].taken).then(self.tests[a].is_open().cmp(&self.tests[b].is_open()).reverse()));
        found
    }

    /// A test covering `atom` that hasn't been taken yet.
    pub fn open_test_of(&self, atom: usize) -> Option<usize> {
        self.tests_of(atom).into_iter().find(|&t| self.tests[t].is_open())
    }

    /// A finished test covering `atom` whose answers wait for grades: the
    /// skill isn't queued again until it is scored.
    pub fn grading_test_of(&self, atom: usize) -> Option<usize> {
        self.tests_of(atom).into_iter().find(|&t| self.tests[t].is_grading())
    }

    /// A skill's explainer: its `explainer` (a vault path, or a file name
    /// anywhere in the lesson's folder, normally its `Content` folder), else
    /// `<title>.html` there.
    pub fn explainer_of(&self, atom: usize) -> Option<String> {
        let a = self.atoms.get(atom)?;
        // A path names the file itself, wherever it is in the vault.
        if let Some(path) = a.explainer.as_ref().filter(|e| e.contains('/')) {
            return Some(path.clone());
        }
        let wanted = match &a.explainer {
            Some(name) if name.contains('.') => name.clone(),
            Some(name) => format!("{name}.html"),
            None => format!("{}.html", a.title),
        };
        self.pages.iter().find(|p| p.rsplit('/').next().is_some_and(|f| same_name(f, &wanted))).cloned()
    }

    /// An atom's mastery (skills) or recall (memories) now, 0 to 1.
    ///
    /// - **A skill:** its last test's score times how well it has held,
    ///   its FSRS stability against [`HELD_STABILITY`]. Not FSRS's
    ///   retrievability: that is near 1 just after any review, a failed
    ///   one too, since it assumes the answer was just seen.
    /// - **A memory:** its recall (retrievability), but none after a miss
    ///   until it is next recalled.
    pub fn mastery(&self, scheduler: &Scheduler, atom: usize, now: DateTime<Utc>) -> f32 {
        let Some(a) = self.atoms.get(atom) else { return 0. };
        if a.memory.is_new() {
            return 0.;
        }
        let last = a.last_score.unwrap_or(1.);
        match a.kind {
            Kind::Skill => last * (a.memory.state.map_or(0., |s| s.stability) / HELD_STABILITY).clamp(0., 1.),
            Kind::Memory => scheduler.retrievability(&a.memory, now).min(last),
        }
    }

    /// How many more test questions a skill needs before it can be
    /// mastered (0 for memories and skills with enough).
    pub fn evidence_needed(&self, atom: usize) -> u32 {
        self.atoms.get(atom).filter(|a| a.kind == Kind::Skill).map_or(0, |a| MIN_EVIDENCE.saturating_sub(a.evidence))
    }

    /// Mastered: at or above the lesson's threshold now.
    /// - **A skill** also needs [`MIN_EVIDENCE`] questions answered on it.
    /// - **A memory** must be expected to stay there for at least
    ///   [`MASTERED_INTERVAL`] (its current interval), so one just failed
    ///   and relearned the same day isn't mastered yet.
    pub fn is_mastered(&self, scheduler: &Scheduler, atom: usize, now: DateTime<Utc>) -> bool {
        let Some(a) = self.atoms.get(atom) else { return false };
        let enough = match a.kind {
            Kind::Skill => a.evidence >= MIN_EVIDENCE,
            Kind::Memory => match (a.memory.last_review, a.memory.due) {
                (Some(last), Some(due)) => due - last >= MASTERED_INTERVAL,
                _ => false,
            },
        };
        !a.memory.is_new() && enough && self.mastery(scheduler, atom, now) >= self.lesson.mastery_threshold - 1e-4
    }

    pub fn progress(&self, scheduler: &Scheduler, now: DateTime<Utc>) -> Progress {
        let mastered = (0..self.atoms.len()).filter(|&i| self.is_mastered(scheduler, i, now)).count();
        let started = self.atoms.iter().filter(|a| !a.memory.is_new()).count();
        Progress { mastered, learning: started - mastered, total: self.atoms.len() }
    }

    /// Whether every atom `atom` requires (in this lesson) is mastered.
    pub fn is_unlocked(&self, scheduler: &Scheduler, atom: usize, now: DateTime<Utc>) -> bool {
        let Some(a) = self.atoms.get(atom) else { return false };
        a.requires.iter().filter_map(|r| self.atom_named(r)).filter(|&r| r != atom).all(|r| self.is_passed(scheduler, r, now))
    }

    /// Passed: enough for what builds on it to unlock, a lower bar than
    /// mastered (Macklin, October 30, 2026, so a chain of prerequisites
    /// doesn't wait days at each step).
    /// - **A skill:** its last test [`PASS_SCORE`] or more, with
    ///   [`PASS_EVIDENCE`] questions answered on it.
    /// - **A memory:** its last recall wasn't a miss.
    ///
    /// Mastered counts too, and so does a note from before results were
    /// kept, by mastery alone.
    pub fn is_passed(&self, scheduler: &Scheduler, atom: usize, now: DateTime<Utc>) -> bool {
        let Some(a) = self.atoms.get(atom) else { return false };
        if a.memory.is_new() {
            return false;
        }
        if self.is_mastered(scheduler, atom, now) {
            return true;
        }
        match (a.kind, a.last_score) {
            (Kind::Skill, Some(score)) => a.evidence >= PASS_EVIDENCE && score >= PASS_SCORE - 1e-4,
            (Kind::Memory, Some(score)) => score > 0.,
            (_, None) => false,
        }
    }

    /// Whether a test can be taken: a diagnostic always, a quiz once the
    /// skills it tests are unlocked.
    pub fn is_test_ready(&self, scheduler: &Scheduler, test: usize, now: DateTime<Utc>) -> bool {
        let Some(t) = self.tests.get(test) else { return false };
        t.is_open() && (t.kind == crate::test_atom::TestKind::Diagnostic || t.tests.iter().filter_map(|s| self.atom_named(s)).all(|s| self.is_unlocked(scheduler, s, now)))
    }

    /// The atoms in the lesson's order: its `sequence`, then the graph's
    /// order (prerequisites first) for the rest.
    pub fn order(&self) -> Vec<usize> {
        let mut out: Vec<usize> = self.lesson.sequence.iter().filter_map(|s| self.atom_named(s)).collect();
        out.dedup();
        let layout = graph::layout(&self.atoms, &self.lesson.sequence);
        let mut rest: Vec<&graph::Node> = layout.nodes.iter().filter(|n| !out.contains(&n.atom)).collect();
        rest.sort_by_key(|n| (n.column, n.row));
        out.extend(rest.into_iter().map(|n| n.atom));
        out
    }

    /// The skills in the lesson's order.
    pub fn skill_order(&self) -> Vec<usize> {
        self.order().into_iter().filter(|&i| self.atoms[i].kind == Kind::Skill).collect()
    }

    /// The skill being worked on: the first in the lesson's order that is
    /// unlocked and not yet passed; failing that, the first not mastered.
    pub fn current_skill(&self, scheduler: &Scheduler, now: DateTime<Utc>) -> Option<usize> {
        let skills = self.skill_order();
        skills
            .iter()
            .copied()
            .find(|&i| self.is_unlocked(scheduler, i, now) && !self.is_passed(scheduler, i, now))
            .or_else(|| skills.iter().copied().find(|&i| !self.is_mastered(scheduler, i, now)))
    }

    /// The skill after `skill` in the lesson's order that isn't passed yet.
    pub fn next_skill_after(&self, scheduler: &Scheduler, skill: usize, now: DateTime<Utc>) -> Option<usize> {
        let skills = self.skill_order();
        let at = skills.iter().position(|&i| i == skill)?;
        skills[at + 1..].iter().copied().find(|&i| !self.is_passed(scheduler, i, now))
    }

    /// The skill worked on last, and when: its latest test (started or
    /// taken), review, or `read(skill)` (its explainer last read).
    pub fn last_skill(&self, read: &dyn Fn(usize) -> Option<DateTime<Utc>>) -> Option<(usize, DateTime<Utc>)> {
        (0..self.atoms.len())
            .filter(|&i| self.atoms[i].kind == Kind::Skill)
            .filter_map(|i| {
                let tests = self.tests_of(i).into_iter().flat_map(|t| [self.tests[t].taken, self.tests[t].started]);
                let latest = [self.atoms[i].memory.last_review, read(i)].into_iter().chain(tests).flatten().max()?;
                Some((i, latest))
            })
            .max_by_key(|&(_, when)| when)
    }

    /// The lesson's memory atoms at a glance.
    pub fn memory_summary(&self, scheduler: &Scheduler, now: DateTime<Utc>) -> MemorySummary {
        let mut summary = MemorySummary::default();
        let week = now + chrono::Duration::days(7);
        let mut missed: Vec<(DateTime<Utc>, usize)> = Vec::new();
        for (i, atom) in self.atoms.iter().enumerate().filter(|(_, a)| a.kind == Kind::Memory) {
            summary.total += 1;
            if self.is_mastered(scheduler, i, now) {
                summary.mastered += 1;
            }
            if atom.memory.is_new() {
                continue;
            }
            if let Some(due) = atom.memory.due.filter(|&d| d > now) {
                if due <= week {
                    summary.this_week += 1;
                }
                summary.next_due = Some(summary.next_due.map_or(due, |n: DateTime<Utc>| n.min(due)));
            }
            if atom.last_score == Some(0.) {
                missed.push((atom.memory.last_review.unwrap_or(now), i));
            }
        }
        missed.sort_by(|a, b| b.0.cmp(&a.0));
        summary.missed = missed.into_iter().map(|(_, i)| i).collect();
        summary
    }
}

/// A lesson's memory atoms at a glance (what's due today is the queue's).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemorySummary {
    pub total: usize,
    pub mastered: usize,
    /// Coming back within seven days (not due yet).
    pub this_week: usize,
    /// The soonest one not due yet.
    pub next_due: Option<DateTime<Utc>>,
    /// Missed at their last recall, the latest first.
    pub missed: Vec<usize>,
}

impl Library {
    /// Reads `vault/Learning`. Call off the UI thread.
    pub fn scan(vault: &Path, today: NaiveDate) -> Library {
        let mut files = Vec::new();
        let mut pages = Vec::new();
        collect(&vault.join(crate::FOLDER), crate::FOLDER, &mut files, &mut pages);
        files.sort();
        pages.sort();
        let mut lessons: Vec<LessonData> = files
            .iter()
            .filter_map(|(path, text)| Lesson::parse(path, text))
            .map(|lesson| LessonData { lesson, ..Default::default() })
            .collect();
        // The deepest lesson folder holding a path.
        let owner = |lessons: &[LessonData], path: &str| -> Option<usize> {
            lessons.iter().enumerate().filter(|(_, l)| path.starts_with(&format!("{}/", l.lesson.folder))).max_by_key(|(_, l)| l.lesson.folder.len()).map(|(i, _)| i)
        };
        for (path, text) in &files {
            let Some(index) = owner(&lessons, path) else { continue };
            if let Some(atom) = Atom::parse(path, text) {
                lessons[index].atoms.push(atom);
            } else if let Some(test) = TestAtom::parse(path, text) {
                lessons[index].tests.push(test);
            } else if let Some(objective) = crate::pool::objective_of(text) {
                lessons[index].pools.push(crate::pool::Pool { path: path.clone(), objective, questions: crate::pool::questions(text) });
            } else if path.rsplit('/').next() == Some(log::FILE) && path.rsplit_once('/').map(|(f, _)| f) == Some(lessons[index].lesson.folder.as_str()) {
                lessons[index].done_today = log::counts(text, today);
                lessons[index].log = Some(text.clone());
            }
        }
        for page in pages {
            if let Some(index) = owner(&lessons, &page) {
                lessons[index].pages.push(page);
            }
        }
        // Newest first, then by title.
        lessons.sort_by(|a, b| b.lesson.created.cmp(&a.lesson.created).then_with(|| a.lesson.title.to_lowercase().cmp(&b.lesson.title.to_lowercase())));
        Library { lessons }
    }

    pub fn lesson_at(&self, path: &str) -> Option<usize> {
        self.lessons.iter().position(|l| l.lesson.path == path)
    }

    /// Today's queue, over every lesson or just `only`.
    pub fn queue(&self, scheduler: &Scheduler, now: DateTime<Utc>, only: Option<usize>) -> Vec<Queued> {
        let mut out = Vec::new();
        let (mut new_left_all, mut reviews_left_all) = (
            DAILY_NEW.saturating_sub(self.lessons.iter().map(|l| l.done_today.0).sum()),
            DAILY_REVIEWS.saturating_sub(self.lessons.iter().map(|l| l.done_today.1).sum()),
        );
        for (li, data) in self.lessons.iter().enumerate() {
            if only.is_some_and(|o| o != li) || data.lesson.status == crate::lesson::Status::Done {
                continue;
            }
            let mut reviews_left = data.lesson.reviews_per_day.saturating_sub(data.done_today.1);
            let mut take_review = || {
                if reviews_left == 0 || reviews_left_all == 0 {
                    return false;
                }
                reviews_left -= 1;
                reviews_left_all -= 1;
                true
            };
            let mut due: Vec<(DateTime<Utc>, usize)> = data.atoms.iter().enumerate().filter(|(_, a)| a.memory.is_due(now)).map(|(i, a)| (a.memory.due.unwrap_or(now), i)).collect();
            due.sort_by_key(|(when, _)| *when);
            // 1. Memories due.
            for &(_, ai) in &due {
                if data.atoms[ai].kind == Kind::Memory && take_review() {
                    out.push(Queued { lesson: li, item: Item::Memory(ai), new: false });
                }
            }
            // 2. Tests to take.
            for ti in 0..data.tests.len() {
                if data.is_test_ready(scheduler, ti, now) {
                    let new = data.tests[ti].tests.iter().filter_map(|s| data.atom_named(s)).any(|s| data.atoms[s].memory.is_new());
                    out.push(Queued { lesson: li, item: Item::Test(ti), new });
                }
            }
            // 3. Skills due with no test waiting.
            for &(_, ai) in &due {
                if data.atoms[ai].kind == Kind::Skill && data.open_test_of(ai).is_none() && data.grading_test_of(ai).is_none() && take_review() {
                    out.push(Queued { lesson: li, item: Item::Skill(ai), new: false });
                }
            }
            // 4. New atoms.
            let mut new_left = data.lesson.new_per_day.saturating_sub(data.done_today.0);
            for ai in data.order() {
                if new_left == 0 || new_left_all == 0 {
                    break;
                }
                let atom = &data.atoms[ai];
                if !atom.memory.is_new() || !data.is_unlocked(scheduler, ai, now) {
                    continue;
                }
                // A new skill with a test waiting is queued as that test (or
                // waits for its finished test's grades).
                if atom.kind == Kind::Skill && (data.open_test_of(ai).is_some() || data.grading_test_of(ai).is_some()) {
                    continue;
                }
                new_left -= 1;
                new_left_all -= 1;
                let item = if atom.kind == Kind::Memory { Item::Memory(ai) } else { Item::Skill(ai) };
                out.push(Queued { lesson: li, item, new: true });
            }
        }
        out
    }
}

/// Every Markdown file under `dir`, as (vault-relative path, text).
fn collect(dir: &Path, relative: &str, out: &mut Vec<(String, String)>, pages: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let child = format!("{relative}/{name}");
        if path.is_dir() {
            collect(&path, &child, out, pages);
        } else if name.ends_with(".html") || name.ends_with(".htm") {
            pages.push(child);
        } else if name.ends_with(".md")
            && let Ok(text) = std::fs::read_to_string(&path)
        {
            out.push((child, text));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atom::{Kind, new_note, memory_properties};
    use super::{HELD_STABILITY};
    use crate::props;
    use crate::schedule::Rating;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text).unwrap().with_timezone(&Utc)
    }

    fn vault() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("learn-library-test-{}-{}", std::process::id(), std::thread::current().name().unwrap_or("main").replace(':', "-")));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Learning/Calculus")).unwrap();
        dir
    }

    fn title(data: &LessonData, q: &Queued) -> String {
        match q.item {
            Item::Memory(i) | Item::Skill(i) => data.atoms[i].title.clone(),
            Item::Test(i) => data.tests[i].title.clone(),
        }
    }

    fn write(vault: &Path, path: &str, text: &str) {
        if let Some(parent) = vault.join(path).parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(vault.join(path), text).unwrap();
    }

    #[test]
    fn scans_lessons_and_gates_new_atoms_on_prerequisites() {
        let v = vault();
        let today = NaiveDate::from_ymd_opt(2026, 10, 29).unwrap();
        let mut lesson = crate::lesson::new_note("Calculus", "Learn calculus", None, None, today);
        lesson = lesson.replace("sequence: []", "sequence: [\"[[Limits]]\"]");
        write(&v, "Learning/Calculus/Calculus.md", &lesson);
        write(&v, "Learning/Calculus/Atoms/Skills/Limits.md", &new_note(Kind::Skill, "Limits", "Calculus", &[], None));
        write(&v, "Learning/Calculus/Atoms/Skills/Derivatives.md", &new_note(Kind::Skill, "Derivatives", "Calculus", &["Limits".into()], None));
        write(&v, "Learning/Calculus/Atoms/Memory/Sine.md", &new_note(Kind::Memory, "Sine", "Calculus", &[], None));
        write(&v, "Learning/Stray.md", &new_note(Kind::Memory, "Stray", "None", &[], None));
        let library = Library::scan(&v, today);
        assert_eq!(library.lessons.len(), 1);
        let data = &library.lessons[0];
        assert_eq!(data.atoms.len(), 3);
        let s = Scheduler::default();
        let now = at("2026-10-29T09:00:00Z");
        let names = |q: &[Queued]| q.iter().map(|q| title(data, q)).collect::<Vec<_>>();
        // Derivatives waits for Limits; the sequence puts Limits first.
        assert_eq!(names(&library.queue(&s, now, None)), ["Limits", "Sine"]);
        assert_eq!(data.progress(&s, now), Progress { mastered: 0, learning: 0, total: 3 });

        // Limits passed in a quiz of two: not mastered on so little evidence, nor
        // after one review (its stability is under a week), whatever its recall.
        let limits = data.atom_named("Limits").unwrap();
        let path = data.atoms[limits].path.clone();
        let first = s.review(&data.atoms[limits].memory, Rating::Good, now).unwrap();
        let review = |memory: &crate::schedule::Memory, score: f32, evidence: u32| {
            let text = std::fs::read_to_string(v.join(&path)).unwrap();
            let text = props::set(&text, &memory_properties(memory)).unwrap();
            write(&v, &path, &props::set(&text, &crate::atom::result_properties(score, evidence)).unwrap());
        };
        review(&first, 1., 2);
        let line = log::line(now.naive_utc(), "Limits", Rating::Good, true, "2d");
        write(&v, "Learning/Calculus/Review log.md", &log::append(None, "Calculus", &line));
        let library = Library::scan(&v, today);
        let data = &library.lessons[0];
        assert_eq!(data.done_today, (1, 0));
        assert!(s.retrievability(&data.atoms[limits].memory, now) > 0.99);
        let held = first.state.unwrap().stability / HELD_STABILITY;
        assert!((data.mastery(&s, limits, now) - held.min(1.)).abs() < 1e-4, "score × stability, not recall");
        assert_eq!(data.evidence_needed(limits), 4);
        assert!(!data.is_mastered(&s, limits, now));

        assert!(!data.is_passed(&s, limits, now), "two questions are too few to pass");
        assert_eq!(names(&library.queue(&s, now, None)), ["Sine"], "Derivatives waits");

        // A quiz's worth at 75%: passed, so Derivatives unlocks, though not mastered.
        review(&first, 0.75, 4);
        let library = Library::scan(&v, today);
        let data = &library.lessons[0];
        let names = |q: &[Queued]| q.iter().map(|q| title(data, q)).collect::<Vec<_>>();
        assert!(data.is_passed(&s, limits, now) && !data.is_mastered(&s, limits, now));
        assert_eq!(names(&library.queue(&s, now, None)), ["Sine", "Derivatives"]);

        // A failed quiz: its score caps the mastery, however the stability went, and it no longer passes.
        review(&first, 0.25, 6);
        let library = Library::scan(&v, today);
        assert!(library.lessons[0].mastery(&s, limits, now) <= 0.25);
        assert!(!library.lessons[0].is_passed(&s, limits, now));

        // Passed again when due, four of four: enough evidence, held a week, mastered; Derivatives unlocks.
        let due = first.due.unwrap();
        let second = s.review(&first, Rating::Good, due).unwrap();
        assert!(second.state.unwrap().stability >= HELD_STABILITY);
        review(&second, 1., 6);
        let library = Library::scan(&v, today);
        let data = &library.lessons[0];
        let now = due;
        let names = |q: &[Queued]| q.iter().map(|q| title(data, q)).collect::<Vec<_>>();
        assert!(data.is_mastered(&s, limits, now));
        assert_eq!(names(&library.queue(&s, now, None)), ["Sine", "Derivatives"]);
        assert_eq!(data.progress(&s, now), Progress { mastered: 1, learning: 0, total: 3 });

        // When it falls due it comes back first.
        let due = data.atoms[data.atom_named("Limits").unwrap()].memory.due.unwrap();
        let later = library.queue(&s, due, None);
        assert_eq!(names(&later)[0], "Limits");
        assert!(!later[0].new);

        // A memory missed: no recall until it is next recalled; then recalled
        // again the same day, due within minutes, so not mastered.
        let mut lapsed = library.clone();
        let si = lapsed.lessons[0].atom_named("Sine").unwrap();
        let atom = &mut lapsed.lessons[0].atoms[si];
        atom.memory = s.review(&atom.memory, Rating::Again, now).unwrap();
        atom.last_score = Some(0.);
        assert_eq!(lapsed.lessons[0].mastery(&s, si, now), 0.);
        let atom = &mut lapsed.lessons[0].atoms[si];
        atom.memory = s.review(&atom.memory, Rating::Again, now + chrono::Duration::minutes(2)).unwrap();
        atom.last_score = Some(1.);
        assert!(lapsed.lessons[0].mastery(&s, si, now + chrono::Duration::minutes(2)) > 0.9);
        assert!(!lapsed.lessons[0].is_mastered(&s, si, now + chrono::Duration::minutes(2)));

        // The day's limit for new atoms.
        let mut capped = library.clone();
        capped.lessons[0].lesson.new_per_day = 1;
        assert_eq!(capped.queue(&s, now, None).len(), 0, "one new atom already learned today");
        let _ = std::fs::remove_dir_all(&v);
    }

    #[test]
    fn current_last_and_next_skills_and_the_memory_summary() {
        let v = vault();
        let today = NaiveDate::from_ymd_opt(2026, 10, 29).unwrap();
        let lesson = crate::lesson::new_note("Calculus", "Learn calculus", None, None, today).replace("sequence: []", "sequence: [\"[[Limits]]\", \"[[Derivatives]]\", \"[[Integrals]]\"]");
        write(&v, "Learning/Calculus/Calculus.md", &lesson);
        write(&v, "Learning/Calculus/Atoms/Skills/Limits.md", &new_note(Kind::Skill, "Limits", "Calculus", &[], None));
        write(&v, "Learning/Calculus/Atoms/Skills/Derivatives.md", &new_note(Kind::Skill, "Derivatives", "Calculus", &["Limits".into()], None));
        write(&v, "Learning/Calculus/Atoms/Skills/Integrals.md", &new_note(Kind::Skill, "Integrals", "Calculus", &["Derivatives".into()], None));
        write(&v, "Learning/Calculus/Atoms/Memory/Sine.md", &new_note(Kind::Memory, "Sine", "Calculus", &[], None));
        write(&v, "Learning/Calculus/Atoms/Memory/Cosine.md", &new_note(Kind::Memory, "Cosine", "Calculus", &[], None));
        let s = Scheduler::default();
        let now = at("2026-10-29T09:00:00Z");
        let mut data = Library::scan(&v, today).lessons.remove(0);
        let named = |d: &LessonData, n: &str| d.atom_named(n).unwrap();
        let (limits, derivatives, integrals) = (named(&data, "Limits"), named(&data, "Derivatives"), named(&data, "Integrals"));
        assert_eq!(data.skill_order(), [limits, derivatives, integrals]);
        assert_eq!(data.current_skill(&s, now), Some(limits));
        assert_eq!(data.next_skill_after(&s, limits, now), Some(derivatives));
        assert_eq!(data.last_skill(&|_| None), None);
        // Limits passed: Derivatives is worked on next.
        data.atoms[limits].memory = s.review(&data.atoms[limits].memory, Rating::Good, now).unwrap();
        data.atoms[limits].last_score = Some(1.);
        data.atoms[limits].evidence = 4;
        assert_eq!(data.current_skill(&s, now), Some(derivatives));
        assert_eq!(data.next_skill_after(&s, derivatives, now), Some(integrals));
        assert_eq!(data.last_skill(&|_| None), Some((limits, now)));
        // Reading Integrals' explainer later makes it the last worked on.
        let later = now + chrono::Duration::hours(2);
        assert_eq!(data.last_skill(&|i| (i == integrals).then_some(later)), Some((integrals, later)));
        // Memories: one missed, one recalled and due in days.
        let (sine, cosine) = (named(&data, "Sine"), named(&data, "Cosine"));
        data.atoms[sine].memory = s.review(&data.atoms[sine].memory, Rating::Again, now).unwrap();
        data.atoms[sine].last_score = Some(0.);
        data.atoms[cosine].memory = s.review(&data.atoms[cosine].memory, Rating::Good, now).unwrap();
        data.atoms[cosine].last_score = Some(1.);
        let summary = data.memory_summary(&s, now);
        assert_eq!((summary.total, summary.missed.clone()), (2, vec![sine]));
        assert_eq!(summary.this_week, 2);
        assert_eq!(summary.next_due, data.atoms[sine].memory.due);
        let _ = std::fs::remove_dir_all(&v);
    }

    #[test]
    fn tests_stand_in_for_skills_and_explainers_are_found() {
        let v = vault();
        let today = NaiveDate::from_ymd_opt(2026, 10, 29).unwrap();
        write(&v, "Learning/Calculus/Calculus.md", &crate::lesson::new_note("Calculus", "Learn calculus", None, None, today));
        // An atom outside `Atoms/` (moved by hand) still counts: atoms are found by their type.
        write(&v, "Learning/Calculus/Limits.md", &new_note(Kind::Skill, "Limits", "Calculus", &[], None));
        write(&v, "Learning/Calculus/Content/Limits.html", "<html></html>");
        let quiz = crate::test_atom::new_note(crate::test_atom::TestKind::Quiz, "Quiz Limits", "Calculus", &[("Limits".into(), None)], None);
        write(&v, "Learning/Calculus/Atoms/Quizzes/Quiz Limits.md", &quiz);
        let library = Library::scan(&v, today);
        let data = &library.lessons[0];
        assert_eq!((data.atoms.len(), data.tests.len()), (1, 1));
        assert_eq!(data.explainer_of(0).as_deref(), Some("Learning/Calculus/Content/Limits.html"));
        let mut elsewhere = data.clone();
        elsewhere.atoms[0].explainer = Some(props::link_target("[[Teaching/Limits - Explainer.html|explainer]]"));
        assert_eq!(elsewhere.explainer_of(0).as_deref(), Some("Teaching/Limits - Explainer.html"));
        assert_eq!(data.tests_of(0), [0]);
        let s = Scheduler::default();
        let now = at("2026-10-29T09:00:00Z");
        // The new skill is queued as its quiz.
        let queue = library.queue(&s, now, None);
        assert_eq!(queue, [Queued { lesson: 0, item: Item::Test(0), new: true }]);
        // Taken: nothing waits for the new skill, and no test is open.
        let taken = quiz.replace("status: pending", "status: taken");
        write(&v, "Learning/Calculus/Atoms/Quizzes/Quiz Limits.md", &taken);
        let library = Library::scan(&v, today);
        assert_eq!(library.lessons[0].open_test_of(0), None);
        assert_eq!(library.queue(&s, now, None), [Queued { lesson: 0, item: Item::Skill(0), new: true }]);
        let _ = std::fs::remove_dir_all(&v);
    }
}
