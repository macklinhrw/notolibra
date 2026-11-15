//! Every lesson in the vault's `Learning` folder, with its atoms, tests,
//! assignments, evidence, explainers and the day's reviews, and the queue
//! of what to do today.
//!
//! An atom, test or assignment belongs to the lesson whose folder holds it
//! (the deepest one, when lessons nest). Notes in `Learning` that are none
//! of these are ignored.
//!
//! **A skill's measure** ([`LessonData::measure`]) is computed when the
//! library is scanned, from the notes alone (`crate::history`,
//! `crate::measure`; November 2, 2026): its estimate, low and high ends from
//! the newest full measure of evidence. On top of it:
//!
//! - **Passed** (the suggestions move on): the low end at
//!   [`PASS_BAR`] or more.
//! - **Mastered:** the low end at the lesson's threshold and held: FSRS
//!   stability of at least [`HELD_STABILITY`] days, the delayed check that
//!   durable learning needs.
//! - **Shown mastery** ([`LessonData::mastery`]): the estimate times how
//!   well it has held (stability against [`HELD_STABILITY`]); 0 with no
//!   evidence.
//! - **Needs more evidence:** the low end under the threshold, the high
//!   end at or over it.
//! - **Placed:** resting mostly on credit inferred through harder skills
//!   (`measure::Measure::placed`): not suggested as new or for re-checks.
//! - **Skipped** ("I already know this", `skipped`): not suggested until
//!   direct evidence newer than the skip measures it; adds no evidence.
//!
//! Memory atoms keep their recall (FSRS retrievability, none after a miss).
//!
//! **The day's queue** ([`Library::queue`]), per lesson, in the design's
//! order (section 7):
//! 1. memory atoms due (most overdue first), as flashcards;
//! 2. work in progress: a test left part-way, an assignment started (or
//!    being revised), a redo due;
//! 3. re-checks: tests the tutor queued (`recheck: true`), diagnostics and
//!    placements, and tests on skills reviewed but not passed (or due
//!    again); then skills due by FSRS with no test waiting (they need a
//!    new quiz);
//! 4. the next unit: the current skill's study step (its first content
//!    not yet studied), then its check, then the assignments whose skills
//!    have all been checked;
//! 5. new atoms in the lesson's order: a new skill as its study step, else
//!    its quiz, else to learn; a new memory once its skill is begun
//!    ([`LessonData::memory_ready`]).
//!
//! Placed, skipped and passed skills aren't suggested as new or for
//! re-checks. **Daily limits:** reviews (1, 3) keep within the lesson's
//! `reviews_per_day`, new atoms within its `new_per_day`, less what today's
//! log already counts, and all lessons within [`DAILY_NEW`] and
//! [`DAILY_REVIEWS`]; when the lesson has `minutes_per_day`, items with
//! minutes (a study step's `minutes`, a test's question times, an
//! assignment's next part) are added while the day's minutes last, the
//! atom counts staying a cap. Minutes already spent today aren't known.
//!
//! **The next step** ([`LessonData::next_step`]): one per lesson, for the
//! dashboard and the tutor alike.
//!
//! **A review** picks each memory as it goes ([`Library::next_memory`]),
//! from the queue at that moment, so a memory that comes due while the
//! learner reviews (a miss a minute ago, or one due at 10:04) joins it.
//! Nothing is shown before it's due: with none due, the review waits for
//! the next ([`Library::next_due_memory`]).
//!
//! Nothing is locked (Macklin, October 31, 2026: "the learner can start
//! from wherever they like or skip"). `requires` orders the graph and the
//! suggestions; every quiz, assignment and content item can be opened at
//! any time.

use crate::assignment::{self, Assignment};
use crate::atom::{Atom, Content, ContentKind, Kind};
use crate::graph;
use crate::history::Record;
use crate::lesson::Lesson;
use crate::log;
use crate::measure::Measure;
pub use crate::measure::PASS_BAR;
use crate::props::same_name;
use crate::schedule::Scheduler;
use crate::test_atom::TestAtom;
use chrono::{DateTime, NaiveDate, Utc};
use std::borrow::Cow;
use std::path::Path;

/// A lesson's folder of notes moved aside, which the scan skips.
pub const ARCHIVE: &str = "Archive";

/// Limits over every lesson by default, as Anki's global limits; the
/// learner or the tutor sets them in `Learning/Settings.md` (`crate::settings`).
pub const DAILY_NEW: u32 = crate::settings::DEFAULT_NEW;
pub const DAILY_REVIEWS: u32 = crate::settings::DEFAULT_REVIEWS;
/// The shortest interval a mastered memory has.
pub const MASTERED_INTERVAL: chrono::Duration = chrono::Duration::days(1);
/// The FSRS stability (days) at which a skill counts as fully held.
pub const HELD_STABILITY: f32 = 7.;
/// A study step's minutes when its content doesn't say.
pub const DEFAULT_STUDY_MINUTES: u32 = 10;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LessonData {
    pub lesson: Lesson,
    pub atoms: Vec<Atom>,
    pub tests: Vec<TestAtom>,
    /// Its assignment atoms.
    pub assignments: Vec<Assignment>,
    /// `Evidence.md`, read, and its text (to append to).
    pub evidence: crate::evidence::Log,
    pub evidence_note: Option<String>,
    /// HTML files in the lesson's folder (explainers), vault-relative.
    pub pages: Vec<String>,
    /// Today's new atoms and reviews, from the log.
    pub done_today: (u32, u32),
    /// The review log's text, if there is one.
    pub log: Option<String>,
    /// Its objectives' question pools (`Research/Questions/`).
    pub pools: Vec<crate::pool::Pool>,
    /// Its explainers the learner has started reading (vault paths). The
    /// app keeps reading progress, so it fills this in ([`Library::set_reading`]).
    pub reading: std::collections::HashSet<String>,
    /// Each atom's measure (memories: none), from the notes: kept by
    /// [`LessonData::refresh_measures`], which the scan and every grading
    /// call. Read it through [`LessonData::measure`].
    pub measures: Vec<Measure>,
    /// [`LessonData::order`], kept until the sequence or an atom's title or
    /// `requires` changes.
    pub order_cache: OrderCache,
    /// [`LessonData::atom_named`]'s index of titles, kept while the atoms
    /// are as many (as `measures` is).
    pub names: NameCache,
    /// [`LessonData::page_named`]'s index of `pages` by file name, kept
    /// while the pages are as many.
    pub page_names: PageIndex,
    /// The tests naming each atom, for [`LessonData::tests_of`] and the
    /// lookups built on it.
    pub test_index: TestIndex,
    /// Its source notes' videos: a YouTube video's id → the note's name
    /// ("Makemore Part 1 video"), so a step names the video, not its address.
    pub videos: std::collections::HashMap<String, String>,
    /// Its memory decks (`crate::deck`); their cards are among `atoms`.
    pub decks: Vec<crate::deck::Deck>,
    /// Cards of other lessons its decks reference (`## [[id]]`): they count
    /// in this lesson too; their schedules stay with their own deck.
    pub shared: Vec<SharedCard>,
    /// The reading records of the explainers its cards are taught in, by
    /// vault path ([`Library::set_explainer_progress`]).
    pub explainer_progress: std::collections::HashMap<String, crate::taught::ExplainerProgress>,
    /// The month `log` is (`2026-11`): new lines go to that month's file.
    pub log_month: String,
    /// The limits across lessons (`Learning/Settings.md`), for the next step.
    pub across: Across,
}

/// A card of another lesson a deck of this one references.
#[derive(Clone, Debug, PartialEq)]
pub struct SharedCard {
    /// The lesson whose deck has the card, by its note's path.
    pub lesson: String,
    pub deck: String,
    pub id: String,
}

/// New atoms and reviews a day across every lesson (`crate::settings`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Across {
    pub new_per_day: u32,
    pub reviews_per_day: u32,
}

impl Default for Across {
    fn default() -> Self {
        Across { new_per_day: crate::settings::DEFAULT_NEW, reviews_per_day: crate::settings::DEFAULT_REVIEWS }
    }
}

/// A YouTube address's video id (`watch?v=…`, `youtu.be/…`, `embed/…`).
pub fn youtube_id(url: &str) -> Option<&str> {
    let start = ["watch?v=", "youtu.be/", "/embed/", "/shorts/"].iter().find_map(|k| url.find(k).map(|i| i + k.len()))?;
    let rest = &url[start..];
    let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).unwrap_or(rest.len());
    (end == 11).then(|| &rest[..end])
}

/// The lesson's order, worked out once (its graph's layout took about a
/// millisecond, asked for dozens of times a draw: the Progress popup took
/// some 80 ms on Makemore, November 2, 2026), with the fingerprint of the
/// sequence and atoms it came from. Clones copy it; it never makes two
/// lessons unequal.
///
/// The fingerprint is the sequence's hash and the atoms' count and the
/// lengths of their titles and `requires`, not a hash of every title: a
/// 3,325-card course is some 11,000 atoms (a card is an atom a review), and
/// hashing them all took about 3 ms a call in a debug build, called once a
/// skill row: its course page took 250 ms a frame (November 5, 2026).
/// The scan builds lessons anew; nothing edits a title in place.
#[derive(Default)]
pub struct OrderCache(std::sync::Mutex<Option<(u64, Ordered)>>);

/// The lesson's order, and its skills alone, shared.
#[derive(Clone, Default)]
pub struct Ordered {
    pub all: std::sync::Arc<[usize]>,
    pub skills: std::sync::Arc<[usize]>,
}

impl Clone for OrderCache {
    fn clone(&self) -> Self {
        OrderCache(std::sync::Mutex::new(self.0.lock().map(|c| c.clone()).unwrap_or(None)))
    }
}

/// Titles, trimmed and lowercased, to the first atom with each: a lookup
/// by name was a pass over every atom, lowercasing each title (the map of
/// an 11,000-atom course made millions of those a frame, November 5, 2026).
/// Kept while the atoms are as many; a hit is checked against the atom,
/// so a title edited in place is no longer found by its old name, and by
/// its new one once the atoms change (nothing edits one: the scan builds
/// lessons anew).
#[derive(Default)]
pub struct NameCache(std::sync::Mutex<Option<(usize, std::collections::HashMap<String, usize>)>>);

impl Clone for NameCache {
    fn clone(&self) -> Self {
        NameCache(std::sync::Mutex::new(self.0.lock().map(|c| c.clone()).unwrap_or(None)))
    }
}

impl std::fmt::Debug for NameCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NameCache")
    }
}

impl PartialEq for NameCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// `pages` by file name, trimmed and lowercased ([`same_name`]'s key),
/// the first page of each name. Finding an explainer was a pass over every
/// page comparing names a character at a time, and the scan's
/// [`Library::set_reading`] asks it of every atom: Macklin's TOBIRA course
/// (11,346 atoms) froze the app's main thread for seconds after each scan,
/// and a chat agent writing to the course rescans it after every write
/// (November 5, 2026). Kept while the pages are as many: only the scan adds
/// pages.
#[derive(Default)]
pub struct PageIndex(std::sync::Mutex<Option<(usize, std::collections::HashMap<String, usize>)>>);

impl Clone for PageIndex {
    fn clone(&self) -> Self {
        PageIndex(std::sync::Mutex::new(self.0.lock().map(|c| c.clone()).unwrap_or(None)))
    }
}

impl std::fmt::Debug for PageIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PageIndex")
    }
}

impl PartialEq for PageIndex {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// The tests naming each atom in their `tests` (by its title, trimmed and
/// in any case), each list in the tests' order. [`LessonData::tests_of`]
/// was a pass over every test comparing names, lowercasing both, and the
/// queue asks it of every atom: Macklin's TOBIRA course (11,346 atoms, one
/// placement over 28 skills) made 600,000 lowercased copies a queue, some
/// 65 ms in the development build, and its course page worked the queue
/// out five times a frame (November 5, 2026). Kept while the tests' and
/// the atoms' lists are the same (their addresses and lengths, checked on
/// every lookup): the scan builds lessons anew, and the app's edits of a
/// test (parsed again in place) change its answers and status, not what it
/// covers, nor an atom's title.
#[derive(Default)]
pub struct TestIndex(std::sync::Mutex<Option<(u64, std::sync::Arc<Vec<Vec<usize>>>)>>);

impl Clone for TestIndex {
    fn clone(&self) -> Self {
        TestIndex(std::sync::Mutex::new(self.0.lock().map(|c| c.clone()).unwrap_or(None)))
    }
}

impl std::fmt::Debug for TestIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TestIndex")
    }
}

impl PartialEq for TestIndex {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for OrderCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OrderCache")
    }
}

impl PartialEq for OrderCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Default for Lesson {
    fn default() -> Self {
        Lesson::parse("Learning/Lesson/Lesson.md", "---\ntype: lesson\n---\n").unwrap()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Library {
    pub lessons: Vec<LessonData>,
    /// The limits across lessons (`Learning/Settings.md`).
    pub settings: crate::settings::Settings,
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
    /// An assignment to start, continue, hand in or redo.
    Assignment(usize),
    /// A skill's content item to study (its index in `Atom::content`).
    Study { skill: usize, content: usize },
}

/// One thing to do today.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Queued {
    pub lesson: usize,
    pub item: Item,
    /// Learned for the first time (a test: one of its skills is new).
    pub new: bool,
    /// The time it is planned for (0: counted by the atom limits only).
    pub minutes: u32,
}

/// One unit of a lesson's outline, summed up ([`LessonData::units`]).
#[derive(Clone, Debug, PartialEq)]
pub struct UnitSummary {
    pub entries: Vec<Entry>,
    /// Its skills, and how many are passed, placed or skipped.
    pub skills: usize,
    pub done: usize,
    /// Its study still to do (content not studied, of skills not set aside)
    /// and its assignments' time not done.
    pub minutes_left: u32,
    /// Its assignments, in order.
    pub assignments: Vec<usize>,
}

impl UnitSummary {
    /// Every skill set aside and every assignment passed.
    pub fn complete(&self, data: &LessonData) -> bool {
        self.done == self.skills && self.assignments.iter().all(|&a| data.assignments[a].passed(data.lesson.mastery_threshold))
    }

    /// Its name: its assignments' headings ("Build a trigram language
    /// model"), else "Unit n" (`index` from 0).
    pub fn name(&self, data: &LessonData, index: usize) -> String {
        if self.assignments.is_empty() {
            format!("Unit {}", index + 1)
        } else {
            self.assignments.iter().map(|&a| data.assignments[a].heading.as_str()).collect::<Vec<_>>().join(" · ")
        }
    }
}

/// One entry of a lesson's outline ([`LessonData::outline`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Atom(usize),
    Assignment(usize),
}

/// The memory a review shows next ([`Library::next_memory`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NextMemory {
    pub lesson: usize,
    pub atom: usize,
    /// Recalled for the first time.
    pub new: bool,
    /// Memories left to recall, this one included.
    pub left: usize,
}

/// How far a lesson is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    pub mastered: usize,
    pub learning: usize,
    pub total: usize,
}

/// A lesson's one next step ([`LessonData::next_step`]), so the dashboard
/// and the tutor agree.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// A test left part-way.
    ContinueTest(usize),
    /// An assignment in progress: its next part (by number) and how many
    /// parts the attempt has.
    ContinueAssignment { assignment: usize, part: Option<usize>, parts: usize },
    /// An assignment in progress with every part's check passing.
    HandIn(usize),
    /// A redo due, on its parts.
    Redo { assignment: usize, parts: Vec<usize> },
    /// A re-check (or a placement or diagnostic) to take, and its minutes.
    Recheck { test: usize, minutes: u32 },
    /// Memories due.
    Review(usize),
    /// A content item to study.
    Study { skill: usize, content: usize },
    /// A practice right after the content item it follows, and its minutes.
    Practice { test: usize, minutes: u32 },
    /// A quiz to take.
    TakeTest(usize),
    /// An assignment to start.
    StartAssignment(usize),
    /// A skill with neither content nor a quiz waiting (the tutor writes
    /// one), or due again.
    Learn(usize),
    /// Nothing to do but wait for grades: tests and assignments handed in.
    WaitingForGrades { tests: Vec<usize>, assignments: Vec<usize> },
}

impl LessonData {
    /// The page (an explainer's vault path) whose file name is `file`, in
    /// any case ([`same_name`]).
    pub fn page_named(&self, file: &str) -> Option<String> {
        let file_name = |p: &String| p.rsplit('/').next().unwrap_or(p).to_owned();
        if let Ok(mut cache) = self.page_names.0.lock() {
            if cache.as_ref().is_none_or(|(n, _)| *n != self.pages.len()) {
                let mut index = std::collections::HashMap::with_capacity(self.pages.len());
                for (i, p) in self.pages.iter().enumerate() {
                    index.entry(file_name(p).trim().to_lowercase()).or_insert(i);
                }
                *cache = Some((self.pages.len(), index));
            }
            if let Some((_, index)) = cache.as_ref() {
                return index.get(&file.trim().to_lowercase()).map(|&i| self.pages[i].clone());
            }
        }
        self.pages.iter().find(|p| same_name(&file_name(p), file)).cloned()
    }

    pub fn atom_named(&self, name: &str) -> Option<usize> {
        let key = name.trim().to_lowercase();
        if let Ok(mut cache) = self.names.0.lock() {
            if cache.as_ref().is_none_or(|(n, _)| *n != self.atoms.len()) {
                let mut index = std::collections::HashMap::with_capacity(self.atoms.len());
                for (i, a) in self.atoms.iter().enumerate() {
                    index.entry(a.title.trim().to_lowercase()).or_insert(i);
                }
                *cache = Some((self.atoms.len(), index));
            }
            if let Some((_, index)) = cache.as_ref() {
                match index.get(&key) {
                    Some(&i) if same_name(&self.atoms[i].title, name) => return Some(i),
                    // Renamed in place since: look the slow way.
                    Some(_) => {}
                    None => return None,
                }
            }
        }
        self.atoms.iter().position(|a| same_name(&a.title, name))
    }

    pub fn test_named(&self, name: &str) -> Option<usize> {
        self.tests.iter().position(|t| same_name(&t.title, name))
    }

    pub fn assignment_named(&self, name: &str) -> Option<usize> {
        self.assignments.iter().position(|a| same_name(&a.title, name))
    }

    /// The tests whose `tests` name atom `atom` (by its title, any case,
    /// trimmed), in their order, through [`TestIndex`].
    fn tests_naming(&self, atom: usize) -> Vec<usize> {
        // The tests' and atoms' lists themselves: replaced or grown means built again.
        let key = (self.tests.as_ptr() as u64)
            .wrapping_mul(31)
            .wrapping_add(self.tests.len() as u64)
            .wrapping_mul(31)
            .wrapping_add(self.atoms.as_ptr() as u64)
            .wrapping_mul(31)
            .wrapping_add(self.atoms.len() as u64);
        let index = match self.test_index.0.lock() {
            Ok(mut cache) => {
                if cache.as_ref().is_none_or(|(k, _)| *k != key) {
                    let mut by_name: std::collections::HashMap<String, Vec<usize>> = std::collections::HashMap::new();
                    for (t, test) in self.tests.iter().enumerate() {
                        for s in &test.tests {
                            let list = by_name.entry(s.trim().to_lowercase()).or_default();
                            if list.last() != Some(&t) {
                                list.push(t);
                            }
                        }
                    }
                    let mut by_atom: Vec<Vec<usize>> = vec![Vec::new(); self.atoms.len()];
                    if !by_name.is_empty() {
                        for (i, a) in self.atoms.iter().enumerate() {
                            if let Some(tests) = by_name.get(&a.title.trim().to_lowercase()) {
                                by_atom[i] = tests.clone();
                            }
                        }
                    }
                    *cache = Some((key, std::sync::Arc::new(by_atom)));
                }
                cache.as_ref().map(|(_, index)| index.clone())
            }
            Err(_) => None,
        };
        match index {
            Some(index) => index.get(atom).cloned().unwrap_or_default(),
            None => {
                let Some(a) = self.atoms.get(atom) else { return Vec::new() };
                (0..self.tests.len()).filter(|&t| self.tests[t].tests.iter().any(|s| same_name(s, &a.title))).collect()
            }
        }
    }

    /// The tests covering a skill, newest first: its checks, not its
    /// practices ([`LessonData::practices_of`]).
    pub fn tests_of(&self, atom: usize) -> Vec<usize> {
        let mut found: Vec<usize> = self.tests_naming(atom).into_iter().filter(|&t| !self.tests[t].is_practice()).collect();
        found.sort_by(|&a, &b| {
            self.tests[b].taken.cmp(&self.tests[a].taken).then(self.tests[a].is_open().cmp(&self.tests[b].is_open()).reverse())
        });
        found
    }

    /// The assignments testing a skill, in their order.
    pub fn assignments_of(&self, atom: usize) -> Vec<usize> {
        let Some(skill) = self.atoms.get(atom) else { return Vec::new() };
        (0..self.assignments.len()).filter(|&a| self.assignments[a].tests.iter().any(|s| same_name(s, &skill.title))).collect()
    }

    /// A skill's practices (not their reviews), in the order of the
    /// content items they follow (`crate::practice`).
    pub fn practices_of(&self, atom: usize) -> Vec<(usize, usize)> {
        let Some(skill) = self.atoms.get(atom) else { return Vec::new() };
        let mut found: Vec<(usize, usize)> = self
            .tests_naming(atom)
            .into_iter()
            .filter(|&t| self.tests[t].is_practice() && !self.tests[t].is_review())
            .filter_map(|t| Some((skill.content_named(self.tests[t].after.as_deref()?)?, t)))
            .collect();
        found.sort();
        found
    }

    /// The practice after a skill's content item `content`.
    pub fn practice_after(&self, atom: usize, content: usize) -> Option<usize> {
        self.practices_of(atom).into_iter().find(|&(c, _)| c == content).map(|(_, t)| t)
    }

    /// The practice to suggest now: the one after the skill's last item
    /// studied, still open. Moving on to the next item passes it by (it
    /// stays on the study page).
    pub fn practice_now(&self, atom: usize) -> Option<usize> {
        let a = self.atoms.get(atom)?;
        let last = (0..a.content.len()).rev().find(|&i| self.is_studied(atom, i))?;
        self.practice_after(atom, last).filter(|&t| self.tests[t].is_open())
    }

    /// Practices with a review schedule (a miss on their first attempt),
    /// in the lesson's order.
    pub fn scheduled_practices(&self) -> Vec<usize> {
        (0..self.tests.len()).filter(|&t| crate::practice::is_scheduled(&self.tests[t])).collect()
    }

    /// A practice's reviews, oldest first.
    pub fn reviews_of(&self, practice: usize) -> Vec<usize> {
        let Some(p) = self.tests.get(practice) else { return Vec::new() };
        let mut found: Vec<usize> =
            (0..self.tests.len()).filter(|&t| self.tests[t].review_of.as_deref().is_some_and(|r| same_name(r, &p.title))).collect();
        found.sort_by_key(|&t| (self.tests[t].taken.is_none(), self.tests[t].taken));
        found
    }

    /// A practice's review not finished yet: Review continues it.
    pub fn open_review_of(&self, practice: usize) -> Option<usize> {
        self.reviews_of(practice).into_iter().find(|&t| self.tests[t].is_open())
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

    /// An explainer's vault path from its name or path: a path names the
    /// file itself; a name is found anywhere in the lesson's folder
    /// (normally its `Content` folder), `.html` added when it has no
    /// extension.
    fn resolve_explainer(&self, name: &str) -> Option<String> {
        if name.contains('/') {
            return Some(name.to_owned());
        }
        let wanted = if name.contains('.') { name.to_owned() } else { format!("{name}.html") };
        self.page_named(&wanted)
    }

    /// A skill's explainer: its `explainer`, else the first explainer in
    /// its `content`, else `<title>.html` in the lesson's folder.
    pub fn explainer_of(&self, atom: usize) -> Option<String> {
        let a = self.atoms.get(atom)?;
        if let Some(name) = &a.explainer {
            return self.resolve_explainer(name);
        }
        if let Some(item) = a.content.iter().find(|c| c.kind == ContentKind::Explainer) {
            return self.resolve_explainer(&crate::props::link_target(&item.source));
        }
        self.resolve_explainer(&format!("{}.html", a.title))
    }

    /// A content item's vault path, when it is a file in the vault: an
    /// explainer resolved as [`LessonData::explainer_of`] does, another
    /// vault link as its target. `None` for web addresses.
    pub fn content_path(&self, atom: usize, content: usize) -> Option<String> {
        let item = self.atoms.get(atom)?.content.get(content)?;
        if !item.source.trim().starts_with("[[") {
            return None;
        }
        let target = crate::props::link_target(&item.source);
        match item.kind {
            ContentKind::Explainer => self.resolve_explainer(&target),
            _ => Some(target),
        }
    }

    /// A skill's content, resolved: each item with its vault path (if it
    /// is a vault file) and whether it is studied.
    pub fn content_of(&self, atom: usize) -> Vec<(Content, Option<String>, bool)> {
        let Some(a) = self.atoms.get(atom) else { return Vec::new() };
        (0..a.content.len()).map(|i| (a.content[i].clone(), self.content_path(atom, i), self.is_studied(atom, i))).collect()
    }

    /// Whether a content item is studied: marked done (`studied`), or, for
    /// an explainer, its reading started (the app's records, `reading`).
    pub fn is_studied(&self, atom: usize, content: usize) -> bool {
        let Some(item) = self.atoms.get(atom).and_then(|a| a.content.get(content)) else { return false };
        self.atoms[atom].content_marked(content)
            || item.kind == ContentKind::Explainer && self.content_path(atom, content).is_some_and(|p| self.reading.contains(&p))
    }

    /// The first content item of a skill not yet studied.
    pub fn next_content(&self, atom: usize) -> Option<usize> {
        let a = self.atoms.get(atom)?;
        (0..a.content.len()).find(|&i| !self.is_studied(atom, i))
    }

    /// A skill the learner has begun: some content studied (its explainer
    /// started), or the skill passed, placed or skipped.
    pub fn skill_begun(&self, scheduler: &Scheduler, skill: usize, now: DateTime<Utc>) -> bool {
        let studied = self.atoms.get(skill).is_some_and(|a| (0..a.content.len()).any(|i| self.is_studied(skill, i)));
        studied
            || self.explainer_of(skill).is_some_and(|page| self.reading.contains(&page))
            || self.is_passed(scheduler, skill, now)
            || self.is_placed(skill)
            || self.is_skipped(skill)
    }

    /// A new memory is queued for review once a skill it belongs to (one it
    /// `requires`, in this lesson) is begun (Macklin, November 1, 2026:
    /// memories wait "until I've started reading their associated skills, or
    /// mastered them, or skipped that skill"). Every memory has a skill
    /// (`write_atoms` refuses one without); one that somehow has none is
    /// never queued, and `lesson_status` names it for the tutor to fix.
    ///
    /// A deck card with a place (`taught_in`) waits for that place instead
    /// (`crate::cards`), and for its stage.
    pub fn memory_ready(&self, scheduler: &Scheduler, memory: usize, now: DateTime<Utc>) -> bool {
        if self.atoms.get(memory).is_some_and(|a| a.card.is_some()) {
            return self.card_ready(scheduler, memory, now);
        }
        self.skills_of_memory(memory).into_iter().any(|s| self.skill_begun(scheduler, s, now))
    }

    /// Adds a deck's cards (one memory atom per card and review, their
    /// memory from `schedule`) and the deck.
    pub fn add_deck(&mut self, deck: crate::deck::Deck, schedule: &crate::deck::Schedule) {
        let start = self.atoms.len();
        let mut atoms = deck.atoms(schedule, &self.lesson.stages);
        // Each card's reviews sit together: note where, for its siblings.
        let mut i = 0;
        while i < atoms.len() {
            let id = atoms[i].card.as_ref().map(|c| c.id.clone());
            let mut end = i;
            while end < atoms.len() && atoms[end].card.as_ref().map(|c| &c.id) == id.as_ref() {
                end += 1;
            }
            for atom in &mut atoms[i..end] {
                if let Some(card) = &mut atom.card {
                    card.siblings = (start + i, start + end);
                }
            }
            i = end.max(i + 1);
        }
        self.atoms.extend(atoms);
        self.decks.push(deck);
    }

    /// The review log's path for new lines: its month's file
    /// (`Review log 2026-11.md`).
    pub fn log_path(&self) -> String {
        let month = if self.log_month.is_empty() { chrono::Local::now().format("%Y-%m").to_string() } else { self.log_month.clone() };
        format!("{}/{}", self.lesson.folder, log::month_file(&month))
    }

    /// Appends a line to the review log, its month's file: a line in a new
    /// month starts that month's.
    pub fn append_log(&mut self, local: chrono::NaiveDateTime, line: &str) {
        let month = local.format("%Y-%m").to_string();
        if !self.log_month.is_empty() && self.log_month != month {
            self.log = None;
        }
        self.log_month = month;
        self.log = Some(log::append(self.log.as_deref(), &self.lesson.title, line));
    }

    /// A memory's skills: the skill atoms of this lesson it `requires`.
    pub fn skills_of_memory(&self, memory: usize) -> Vec<usize> {
        let Some(atom) = self.atoms.get(memory) else { return Vec::new() };
        atom.requires.iter().filter_map(|r| self.atom_named(r)).filter(|&i| self.atoms[i].kind == Kind::Skill).collect()
    }

    /// Recomputes every skill's measure from the notes (tests, assignment
    /// attempts, `Evidence.md`). The scan and grading call it; call it after
    /// changing `tests`, `assignments` or `evidence` by hand.
    pub fn refresh_measures(&mut self) {
        let record = Record::of(self);
        self.measures = self.atoms.iter().map(|a| if a.kind == Kind::Skill { record.measure(&a.title) } else { Measure::none() }).collect();
    }

    /// Everything the notes hold as evidence (for a skill's history and the
    /// tutor's diagnosis): computed on each call.
    pub fn record(&self) -> Record {
        Record::of(self)
    }

    /// A skill's measure now: the newest full measure of its evidence (the
    /// prior for a memory, or a skill with none).
    pub fn measure(&self, atom: usize) -> Cow<'_, Measure> {
        match self.measures.get(atom) {
            Some(m) if self.measures.len() == self.atoms.len() => Cow::Borrowed(m),
            _ => match self.atoms.get(atom) {
                Some(a) if a.kind == Kind::Skill => Cow::Owned(Record::of(self).measure(&a.title)),
                _ => Cow::Owned(Measure::none()),
            },
        }
    }

    /// A skill's history, newest first (`history::history`).
    pub fn history(&self, atom: usize) -> Vec<crate::history::Entry> {
        crate::history::history(self, &Record::of(self), atom)
    }

    /// How well an atom has held: its FSRS stability against
    /// [`HELD_STABILITY`], 0 to 1.
    pub fn held(&self, atom: usize) -> f32 {
        self.atoms.get(atom).and_then(|a| a.memory.state).map_or(0., |s| (s.stability / HELD_STABILITY).clamp(0., 1.))
    }

    /// An atom's mastery (skills) or recall (memories) now, 0 to 1.
    ///
    /// - **A skill:** its estimate times how well it has held
    ///   ([`LessonData::held`]); 0 with no evidence. Not FSRS's
    ///   retrievability: that is near 1 just after any review, a failed
    ///   one too, since it assumes the answer was just seen.
    /// - **A memory:** its recall (retrievability), but none after a miss
    ///   until it is next recalled.
    pub fn mastery(&self, scheduler: &Scheduler, atom: usize, now: DateTime<Utc>) -> f32 {
        let Some(a) = self.atoms.get(atom) else { return 0. };
        match a.kind {
            Kind::Skill => {
                let m = self.measure(atom);
                if m.has_evidence() { m.estimate * self.held(atom) } else { 0. }
            }
            Kind::Memory if a.memory.is_new() => 0.,
            Kind::Memory => scheduler.retrievability(&a.memory, now).min(a.last_score.unwrap_or(1.)),
        }
    }

    /// A skill whose evidence can't yet tell: the low end under the
    /// lesson's threshold, the high end at or over it. Replaces "N more
    /// questions needed".
    pub fn needs_more_evidence(&self, atom: usize) -> bool {
        self.atoms.get(atom).is_some_and(|a| a.kind == Kind::Skill) && self.measure(atom).needs_more_evidence(self.lesson.mastery_threshold)
    }

    /// A skill placed: resting mostly on credit through harder skills.
    pub fn is_placed(&self, atom: usize) -> bool {
        self.atoms.get(atom).is_some_and(|a| a.kind == Kind::Skill) && self.measure(atom).placed()
    }

    /// A skill skipped ("I already know this") with no direct evidence
    /// since.
    pub fn is_skipped(&self, atom: usize) -> bool {
        let Some(skipped) = self.atoms.get(atom).filter(|a| a.kind == Kind::Skill).and_then(|a| a.skipped) else { return false };
        self.measure(atom).newest_direct.is_none_or(|w| w <= skipped)
    }

    /// Set aside by the suggestions: passed, placed or skipped.
    pub fn is_set_aside(&self, scheduler: &Scheduler, atom: usize, now: DateTime<Utc>) -> bool {
        self.is_passed(scheduler, atom, now) || self.is_placed(atom) || self.is_skipped(atom)
    }

    /// Mastered: at or above the lesson's threshold now.
    /// - **A skill:** the low end at the threshold, and held (FSRS
    ///   stability at least [`HELD_STABILITY`]).
    /// - **A memory** must be expected to stay there for at least
    ///   [`MASTERED_INTERVAL`] (its current interval), so one just failed
    ///   and relearned the same day isn't mastered yet.
    pub fn is_mastered(&self, scheduler: &Scheduler, atom: usize, now: DateTime<Utc>) -> bool {
        let Some(a) = self.atoms.get(atom) else { return false };
        match a.kind {
            Kind::Skill => {
                self.measure(atom).reaches(self.lesson.mastery_threshold)
                    && a.memory.state.is_some_and(|s| s.stability >= HELD_STABILITY - 1e-4)
            }
            Kind::Memory => {
                let enough = match (a.memory.last_review, a.memory.due) {
                    (Some(last), Some(due)) => due - last >= MASTERED_INTERVAL,
                    _ => false,
                };
                !a.memory.is_new() && enough && self.mastery(scheduler, atom, now) >= self.lesson.mastery_threshold - 1e-4
            }
        }
    }

    pub fn progress(&self, scheduler: &Scheduler, now: DateTime<Utc>) -> Progress {
        let mastered = (0..self.atoms.len()).filter(|&i| self.is_mastered(scheduler, i, now)).count();
        let started = (0..self.atoms.len()).filter(|&i| !self.atoms[i].memory.is_new() || self.measure(i).has_evidence()).count();
        Progress { mastered, learning: started.saturating_sub(mastered), total: self.atoms.len() }
    }

    /// Passed: enough for the suggestions to move on, a lower bar than
    /// mastered (Macklin, October 30, 2026, so a chain of prerequisites
    /// doesn't wait days at each step).
    /// - **A skill:** the low end at [`PASS_BAR`] or more.
    /// - **A memory:** reviewed, and its last recall wasn't a miss.
    pub fn is_passed(&self, scheduler: &Scheduler, atom: usize, now: DateTime<Utc>) -> bool {
        let Some(a) = self.atoms.get(atom) else { return false };
        match a.kind {
            Kind::Skill => self.measure(atom).passed(),
            Kind::Memory => !a.memory.is_new() && (a.last_score.is_none_or(|s| s > 0.) || self.is_mastered(scheduler, atom, now)),
        }
    }

    /// A content item's name and range, without its verb: a video by its
    /// source note's name ("Makemore Part 1 video · 12:45–18:19"), else as
    /// written ("SLP3 Ch3 - N-gram Language Models.pdf · §3.2, pp. 7–9").
    pub fn content_name(&self, skill: usize, content: usize) -> String {
        let Some(item) = self.atoms.get(skill).and_then(|a| a.content.get(content)) else { return String::new() };
        let video = (!item.source.starts_with("[[")).then(|| youtube_id(&item.source)).flatten().and_then(|id| self.videos.get(id));
        let name = match video {
            Some(name) => name.clone(),
            None if item.source.starts_with("[[") => crate::props::link_name(&item.source),
            None if item.kind == ContentKind::Video && youtube_id(&item.source).is_some() => "a YouTube video".to_owned(),
            None => item.source.clone(),
        };
        match &item.range {
            Some(range) => format!("{name} · {range}"),
            None => name,
        }
    }

    /// A content item as a step: its verb, then [`Self::content_name`]
    /// ("Watch Makemore Part 1 video · 12:45–18:19").
    pub fn content_label(&self, skill: usize, content: usize) -> String {
        let Some(item) = self.atoms.get(skill).and_then(|a| a.content.get(content)) else { return String::new() };
        format!("{} {}", item.kind.verb(), self.content_name(skill, content))
    }

    /// The atoms in the lesson's order: its `sequence`, then the graph's
    /// order (prerequisites first) for the rest.
    pub fn order(&self) -> Vec<usize> {
        self.ordered().all.to_vec()
    }

    /// [`LessonData::order`] and its skills, shared from the cache.
    pub fn ordered(&self) -> Ordered {
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.lesson.sequence.hash(&mut hasher);
        let (mut titles, mut requires) = (0usize, 0usize);
        for atom in &self.atoms {
            titles = titles.wrapping_mul(31).wrapping_add(atom.title.len());
            requires = requires.wrapping_mul(31).wrapping_add(atom.requires.len() + atom.requires.iter().map(String::len).sum::<usize>());
        }
        (self.atoms.len(), titles, requires).hash(&mut hasher);
        let key = hasher.finish();
        if let Ok(cache) = self.order_cache.0.lock()
            && let Some((k, ordered)) = cache.as_ref()
            && *k == key
        {
            return ordered.clone();
        }
        let all = self.compute_order();
        let skills: Vec<usize> = all.iter().copied().filter(|&i| self.atoms[i].kind == Kind::Skill).collect();
        let ordered = Ordered { all: all.into(), skills: skills.into() };
        if let Ok(mut cache) = self.order_cache.0.lock() {
            *cache = Some((key, ordered.clone()));
        }
        ordered
    }

    fn compute_order(&self) -> Vec<usize> {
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
        self.ordered().skills.to_vec()
    }

    /// The skill being worked on: the first in the lesson's order not yet
    /// passed (placed and skipped ones aside); failing that, the first not
    /// mastered.
    pub fn current_skill(&self, scheduler: &Scheduler, now: DateTime<Utc>) -> Option<usize> {
        let skills = self.ordered().skills;
        skills
            .iter()
            .copied()
            .find(|&i| !self.is_set_aside(scheduler, i, now))
            .or_else(|| skills.iter().copied().find(|&i| !self.is_mastered(scheduler, i, now)))
    }

    /// The skill after `skill` in the lesson's order that isn't passed yet
    /// (placed and skipped ones aside).
    pub fn next_skill_after(&self, scheduler: &Scheduler, skill: usize, now: DateTime<Utc>) -> Option<usize> {
        let skills = self.skill_order();
        let at = skills.iter().position(|&i| i == skill)?;
        skills[at + 1..].iter().copied().find(|&i| !self.is_set_aside(scheduler, i, now))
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
        let counts = self.card_counts(scheduler, now);
        summary.taught_not_started = counts.taught_not_started;
        let mut leeches: Vec<usize> = (0..self.atoms.len()).filter(|&i| self.atoms[i].kind == Kind::Memory && self.is_leech(i)).collect();
        leeches.sort_by_key(|&i| std::cmp::Reverse(self.atoms[i].memory.lapses));
        leeches.truncate(5);
        summary.leeches = leeches;
        summary
    }

    /// An assignment is ready to suggest: not started, and every skill of
    /// this lesson it tests passed, placed or skipped. Evidence alone isn't
    /// enough (November 2, 2026: a placement gives every skill it asks
    /// about evidence, misses too, and Makemore's first two assignments
    /// were suggested with indexing at 0.47 and add-k smoothing at 0.25;
    /// Macklin: "it has assignments that require a lot of unmastered
    /// skills"). Nothing is locked: the learner can still open it.
    pub fn assignment_ready(&self, scheduler: &Scheduler, a: usize, now: DateTime<Utc>) -> bool {
        let Some(assignment) = self.assignments.get(a) else { return false };
        assignment.status == assignment::Status::Assigned && self.assignment_waits_on(scheduler, a, now).is_empty()
    }

    /// The skills of this lesson assignment `a` tests that aren't passed,
    /// placed or skipped yet, in the lesson's order.
    pub fn assignment_waits_on(&self, scheduler: &Scheduler, a: usize, now: DateTime<Utc>) -> Vec<usize> {
        let Some(assignment) = self.assignments.get(a) else { return Vec::new() };
        let tested: Vec<usize> = assignment.tests.iter().filter_map(|s| self.atom_named(s)).collect();
        self.skill_order().into_iter().filter(|s| tested.contains(s) && !self.is_set_aside(scheduler, *s, now)).collect()
    }

    /// The outline's units, each summed up.
    pub fn units(&self, scheduler: &Scheduler, now: DateTime<Utc>) -> Vec<UnitSummary> {
        let threshold = self.lesson.mastery_threshold;
        self.outline()
            .into_iter()
            .map(|entries| {
                let skills: Vec<usize> = entries
                    .iter()
                    .filter_map(|e| if let Entry::Atom(a) = e { Some(*a) } else { None })
                    .filter(|&a| self.atoms[a].kind == Kind::Skill)
                    .collect();
                let assignments: Vec<usize> =
                    entries.iter().filter_map(|e| if let Entry::Assignment(a) = e { Some(*a) } else { None }).collect();
                let done = skills.iter().filter(|&&s| self.is_set_aside(scheduler, s, now)).count();
                let study: u32 =
                    skills.iter().filter(|&&s| !self.is_set_aside(scheduler, s, now)).map(|&s| self.study_minutes_left(s)).sum();
                let work: u32 = assignments
                    .iter()
                    .map(|&a| &self.assignments[a])
                    .filter(|a| !a.passed(threshold))
                    .map(|a| {
                        if a.in_progress() {
                            a.parts_left().iter().map(|&n| a.part_minutes(n)).sum()
                        } else {
                            a.minutes.unwrap_or_else(|| a.parts.iter().map(|p| a.part_minutes(p.number)).sum())
                        }
                    })
                    .sum();
                UnitSummary { skills: skills.len(), done, minutes_left: study + work, assignments, entries }
            })
            .collect()
    }

    /// The unit being worked on: the one holding the current skill, else
    /// the first with an assignment not passed.
    pub fn current_unit(&self, units: &[UnitSummary], scheduler: &Scheduler, now: DateTime<Utc>) -> Option<usize> {
        let current = self.current_skill(scheduler, now).filter(|&s| !self.is_set_aside(scheduler, s, now));
        current
            .and_then(|s| units.iter().position(|u| u.entries.contains(&Entry::Atom(s))))
            .or_else(|| units.iter().position(|u| !u.complete(self)))
    }

    /// A skill's content not studied yet, in minutes.
    pub fn study_minutes_left(&self, skill: usize) -> u32 {
        let Some(atom) = self.atoms.get(skill) else { return 0 };
        (0..atom.content.len())
            .filter(|&i| !self.is_studied(skill, i))
            .map(|i| atom.content[i].minutes.unwrap_or(DEFAULT_STUDY_MINUTES))
            .sum()
    }

    /// The course in order, as units: each unit the atoms of the lesson's
    /// order up to an assignment's last skill (and the memories right after
    /// it), then that assignment. Assignments with the same last skill
    /// close one unit together; the atoms after the last assignment are a
    /// unit with none, and an assignment testing no skill of the lesson
    /// ends the outline.
    pub fn outline(&self) -> Vec<Vec<Entry>> {
        let order = self.order();
        let anchor =
            |a: &Assignment| a.tests.iter().filter_map(|s| self.atom_named(s)).filter_map(|s| order.iter().position(|&o| o == s)).max();
        let mut waiting: Vec<(Option<usize>, usize)> = self.assignments.iter().enumerate().map(|(i, a)| (anchor(a), i)).collect();
        waiting.sort_by_key(|&(at, i)| (at.is_none(), at, i));
        let mut units = Vec::new();
        let mut unit = Vec::new();
        for (at, &atom) in order.iter().enumerate() {
            unit.push(Entry::Atom(atom));
            // Close the unit before the next skill, so a skill's memories stay with it.
            let next_is_skill = order.get(at + 1).is_none_or(|&n| self.atoms[n].kind == Kind::Skill);
            if !next_is_skill {
                continue;
            }
            let due: Vec<usize> = waiting.iter().filter(|(a, _)| a.is_some_and(|a| a <= at)).map(|&(_, i)| i).collect();
            if !due.is_empty() {
                waiting.retain(|(_, i)| !due.contains(i));
                unit.extend(due.into_iter().map(Entry::Assignment));
                units.push(std::mem::take(&mut unit));
            }
        }
        unit.extend(waiting.into_iter().map(|(_, i)| Entry::Assignment(i)));
        if !unit.is_empty() {
            units.push(unit);
        }
        units
    }

    /// The lesson's one next step: work in progress first (a test or an
    /// assignment, hand in when every check passes), a redo due, a
    /// re-check, the memories due, the next study step, a quiz, an
    /// assignment to start, a skill to learn; else waiting for grades.
    pub fn next_step(&self, scheduler: &Scheduler, now: DateTime<Utc>) -> Option<Step> {
        let (mut new_all, mut reviews_all) =
            (self.across.new_per_day.saturating_sub(self.done_today.0), self.across.reviews_per_day.saturating_sub(self.done_today.1));
        let queue = if self.lesson.status == crate::lesson::Status::Done {
            Vec::new()
        } else {
            self.queue(0, scheduler, now, &mut new_all, &mut reviews_all)
        };
        let today = now.with_timezone(&chrono::Local).date_naive();
        let step = |q: &Queued| -> Step {
            match q.item {
                Item::Test(t) if self.tests[t].status == crate::test_atom::Status::Started => Step::ContinueTest(t),
                Item::Test(t) if self.tests[t].is_practice() => Step::Practice { test: t, minutes: q.minutes },
                Item::Test(t)
                    if self.tests[t].recheck || self.tests[t].kind != crate::test_atom::TestKind::Quiz || self.tests_skills_reviewed(t) =>
                {
                    Step::Recheck { test: t, minutes: q.minutes }
                }
                Item::Test(t) => Step::TakeTest(t),
                Item::Assignment(a) => {
                    let assignment = &self.assignments[a];
                    if assignment.in_progress() {
                        let left = assignment.parts_left();
                        if left.is_empty() {
                            Step::HandIn(a)
                        } else {
                            let parts = assignment.open_attempt().map_or(assignment.parts.len(), |t| {
                                if t.parts.is_empty() { assignment.parts.len() } else { t.parts.len() }
                            });
                            Step::ContinueAssignment { assignment: a, part: left.first().copied(), parts }
                        }
                    } else if let Some(redo) = assignment.redo_due(today) {
                        Step::Redo { assignment: a, parts: redo.parts.clone() }
                    } else {
                        Step::StartAssignment(a)
                    }
                }
                Item::Study { skill, content } => Step::Study { skill, content },
                Item::Skill(s) => Step::Learn(s),
                Item::Memory(_) => Step::Review(0),
            }
        };
        let others: Vec<&Queued> = queue.iter().filter(|q| !matches!(q.item, Item::Memory(_))).collect();
        let first = others.first().map(|q| step(q));
        let memories = queue.iter().filter(|q| matches!(q.item, Item::Memory(_))).count();
        let urgent = |s: &Step| {
            matches!(
                s,
                Step::ContinueTest(_) | Step::ContinueAssignment { .. } | Step::HandIn(_) | Step::Redo { .. } | Step::Recheck { .. }
            )
        };
        match first {
            Some(s) if urgent(&s) => Some(s),
            _ if memories > 0 => Some(Step::Review(memories)),
            Some(s) => Some(s),
            None => {
                let tests: Vec<usize> = (0..self.tests.len()).filter(|&t| self.tests[t].is_grading()).collect();
                let assignments: Vec<usize> = (0..self.assignments.len()).filter(|&a| self.assignments[a].waiting()).collect();
                (!tests.is_empty() || !assignments.is_empty()).then_some(Step::WaitingForGrades { tests, assignments })
            }
        }
    }

    /// The lesson's part of today's queue ([`Library::queue`]), as lesson
    /// `li`, within the limits over every lesson left (`new_all`,
    /// `reviews_all`), which it takes from.
    pub fn queue(&self, li: usize, scheduler: &Scheduler, now: DateTime<Utc>, new_all: &mut u32, reviews_all: &mut u32) -> Vec<Queued> {
        let data = self;
        let today = now.with_timezone(&chrono::Local).date_naive();
        let mut plan = Plan { lesson: li, out: Vec::new(), budget: data.lesson.minutes_per_day, used: 0 };
        let mut reviews_left = data.lesson.reviews_per_day.saturating_sub(data.done_today.1);
        let mut take_review = || {
            if reviews_left == 0 || *reviews_all == 0 {
                return false;
            }
            reviews_left -= 1;
            *reviews_all -= 1;
            true
        };
        let set_aside = |s: usize| data.is_set_aside(scheduler, s, now);
        let mut due: Vec<(DateTime<Utc>, usize)> =
            data.atoms.iter().enumerate().filter(|(_, a)| a.memory.is_due(now)).map(|(i, a)| (a.memory.due.unwrap_or(now), i)).collect();
        due.sort_by_key(|(when, _)| *when);
        // A review's own caps (`review_limits`), counted from today's reviews.
        let mut caps = Caps::of(data, today);
        // Two reviews of one card aren't shown the same day (but a miss coming back).
        let card_free = |plan: &Plan, ai: usize| -> bool {
            let Some(card) = data.atoms[ai].card.as_ref() else { return true };
            !card.suspended
                && !card.joined
                && !data.card_reviewed_today(ai, today)
                && !data.siblings_of(ai).any(|s| plan.has(Item::Memory(s)))
        };
        // 1. Memories due.
        for &(_, ai) in &due {
            if data.atoms[ai].kind == Kind::Memory && card_free(&plan, ai) && caps.allows(data, ai, false) && take_review() {
                caps.take(data, ai, false);
                plan.add(Item::Memory(ai), false, 0);
            }
        }
        // 2. Work in progress: tests started, assignments started or being revised, redos due.
        // (A practice's review is the learner's choice, never queued.)
        for (ti, test) in data.tests.iter().enumerate().filter(|(_, t)| t.status == crate::test_atom::Status::Started && !t.is_review()) {
            let new = test.tests.iter().filter_map(|s| data.atom_named(s)).any(|s| data.atoms[s].memory.is_new());
            plan.add(Item::Test(ti), new, test.minutes());
        }
        for (ai, a) in data.assignments.iter().enumerate() {
            if a.in_progress() || a.redo_due(today).is_some() {
                plan.add(Item::Assignment(ai), false, a.next_minutes());
            }
        }
        // 3. Re-checks, diagnostics and placements, and tests on skills
        //    reviewed but not passed; not a new skill's first quiz (that
        //    waits for its turn, 4 and 5).
        for (ti, test) in data.tests.iter().enumerate() {
            // Practices come with their study step (4 and 5).
            if test.status != crate::test_atom::Status::Pending || test.is_practice() {
                continue;
            }
            let skills: Vec<usize> = test.tests.iter().filter_map(|s| data.atom_named(s)).collect();
            let new = skills.iter().any(|&s| data.atoms[s].memory.is_new());
            let first_quiz = !skills.is_empty() && skills.iter().all(|&s| data.atoms[s].memory.is_new() && !data.measure(s).has_evidence());
            // Skills passed, placed or skipped and not due: their quiz waits, but stays on the map.
            let settled = !skills.is_empty() && skills.iter().all(|&s| set_aside(s) && !data.atoms[s].memory.is_due(now));
            let placed = !skills.is_empty() && skills.iter().all(|&s| data.is_placed(s));
            let asked = test.kind != crate::test_atom::TestKind::Quiz;
            if asked || !placed && (test.recheck && !settled || !(first_quiz || settled)) {
                plan.add(Item::Test(ti), new, test.minutes());
            }
        }
        //    Skills due with no test waiting (placed ones aren't re-checked).
        for &(_, ai) in &due {
            if data.atoms[ai].kind == Kind::Skill
                && !data.is_placed(ai)
                && data.open_test_of(ai).is_none()
                && data.grading_test_of(ai).is_none()
                && take_review()
            {
                plan.add(Item::Skill(ai), false, 0);
            }
        }
        let mut new_left = data.lesson.new_per_day.saturating_sub(data.done_today.0);
        // 4. The next unit: the current skill's study step (a practice
        //    right after the item it follows), its check, then the
        //    assignments its skills are ready for.
        if let Some(current) = data.current_skill(scheduler, now).filter(|&s| !set_aside(s) && data.grading_test_of(s).is_none()) {
            let new = data.atoms[current].memory.is_new();
            if let Some(t) = data.practice_now(current) {
                if !plan.has(Item::Test(t)) {
                    plan.add(Item::Test(t), new, data.tests[t].minutes());
                }
            } else if let Some(content) = data.next_content(current) {
                if !plan.has(Item::Study { skill: current, content }) && take(new, &mut new_left, new_all) {
                    plan.add(
                        Item::Study { skill: current, content },
                        new,
                        data.atoms[current].content[content].minutes.unwrap_or(DEFAULT_STUDY_MINUTES),
                    );
                }
            } else if let Some(t) = data.open_test_of(current).filter(|&t| !plan.has(Item::Test(t)))
                && take(new, &mut new_left, new_all)
            {
                plan.add(Item::Test(t), new, data.tests[t].minutes());
            }
        }
        for ai in 0..data.assignments.len() {
            if data.assignment_ready(scheduler, ai, now) && !plan.has(Item::Assignment(ai)) {
                plan.add(Item::Assignment(ai), false, data.assignments[ai].next_minutes());
            }
        }
        // 5. New atoms. Cards taught in a place come after, in the order
        //    they were taught.
        let mut taught: Vec<(u32, usize)> = Vec::new();
        for ai in data.order() {
            let atom = &data.atoms[ai];
            // A skill with evidence but not passed (a placement's miss, a
            // failed assignment criterion) is still to learn, in its turn;
            // a memory with evidence waits for its review.
            if !atom.memory.is_new() || atom.kind == Kind::Memory && data.measure(ai).has_evidence() || data.grading_test_of(ai).is_some() {
                continue;
            }
            if atom.kind == Kind::Memory && !data.memory_ready(scheduler, ai, now) {
                continue;
            }
            if let Some(card) = &atom.card {
                // Seen (a first look) and waiting for its first review (6), or another review of it today.
                if card.seen.is_some() || !card_free(&plan, ai) {
                    continue;
                }
                if let crate::deck::Taught::Yes(order) = card.taught {
                    taught.push((order, ai));
                    continue;
                }
            }
            if atom.kind == Kind::Skill && set_aside(ai) {
                continue;
            }
            // A new skill: its study step, else its quiz, else to learn,
            // unless (2–4) already have it.
            let (item, minutes) = match atom.kind {
                Kind::Memory => (Item::Memory(ai), 0),
                Kind::Skill => match (data.practice_now(ai), data.next_content(ai), data.open_test_of(ai)) {
                    (Some(t), _, _) => (Item::Test(t), data.tests[t].minutes()),
                    (None, Some(content), _) => {
                        (Item::Study { skill: ai, content }, atom.content[content].minutes.unwrap_or(DEFAULT_STUDY_MINUTES))
                    }
                    (None, None, Some(t)) => (Item::Test(t), data.tests[t].minutes()),
                    (None, None, None) => (Item::Skill(ai), 0),
                },
            };
            // One step per skill: its study item or the practice after one.
            let skill_step = |q: &Queued| {
                matches!(q.item, Item::Study { skill: s, .. } if s == ai)
                    || matches!(q.item, Item::Test(t) if data.tests[t].is_practice() && data.tests[t].tests.iter().any(|n| same_name(n, &atom.title)))
            };
            if plan.has(item) || matches!(item, Item::Study { .. } | Item::Test(_)) && plan.out.iter().any(skill_step) {
                continue;
            }
            if new_left == 0 || *new_all == 0 {
                break;
            }
            if !plan.fits(minutes) || !caps.allows(data, ai, true) || !take(true, &mut new_left, new_all) {
                continue;
            }
            caps.take(data, ai, true);
            plan.add(item, true, minutes);
        }
        taught.sort();
        for (_, ai) in taught {
            if new_left == 0 || *new_all == 0 {
                break;
            }
            if !card_free(&plan, ai) || !caps.allows(data, ai, true) || !take(true, &mut new_left, new_all) {
                continue;
            }
            caps.take(data, ai, true);
            plan.add(Item::Memory(ai), true, 0);
        }
        // 6. First reviews after a first look, at the end (the session's, or the next day).
        let mut looked: Vec<(DateTime<Utc>, usize)> =
            (0..data.atoms.len()).filter_map(|ai| data.first_review_at(ai).filter(|&at| at <= now).map(|at| (at, ai))).collect();
        looked.sort();
        for (_, ai) in looked {
            if card_free(&plan, ai) && caps.allows(data, ai, false) && take_review() {
                caps.take(data, ai, false);
                plan.add(Item::Memory(ai), false, 0);
            }
        }
        plan.out
    }

    /// Every skill test `t` covers has been reviewed before.
    fn tests_skills_reviewed(&self, t: usize) -> bool {
        let skills: Vec<usize> = self.tests[t].tests.iter().filter_map(|s| self.atom_named(s)).collect();
        !skills.is_empty() && skills.iter().all(|&s| !self.atoms[s].memory.is_new())
    }

    /// A step as the dashboard says it: "Watch Part 2 · 01:48–32:17",
    /// "Continue Rebuild micrograd · part 2 of 3", "Re-check Quiz Limits · 5 min".
    pub fn step_label(&self, step: &Step) -> String {
        let parts = |p: &[usize]| p.iter().map(usize::to_string).collect::<Vec<_>>().join(", ");
        match step {
            Step::ContinueTest(t) => format!("Continue {}", self.tests[*t].title),
            Step::ContinueAssignment { assignment, part: Some(part), parts } => {
                // A redo covers only some parts: number the part within the
                // whole assignment and say it's a redo ("part 2 of 3, redo").
                let a = &self.assignments[*assignment];
                let total = a.parts.len().max(*parts);
                let redo = if *parts < a.parts.len() { ", redo" } else { "" };
                format!("Continue {} · part {part} of {total}{redo}", a.title)
            }
            Step::ContinueAssignment { assignment, .. } => format!("Continue {}", self.assignments[*assignment].title),
            Step::HandIn(a) => format!("Hand in {}", self.assignments[*a].title),
            Step::Redo { assignment, parts: p } if p.is_empty() => format!("Redo {}", self.assignments[*assignment].title),
            Step::Redo { assignment, parts: p } => format!("Redo {} · parts {}", self.assignments[*assignment].title, parts(p)),
            // A placement or diagnostic is taken, not a re-check ("Take Placement Makemore · 20 min").
            Step::Recheck { test, minutes } if self.tests[*test].kind != crate::test_atom::TestKind::Quiz => {
                format!("Take {} · {minutes} min", self.tests[*test].title)
            }
            // A re-check's title usually says so already ("Re-check Indexing"): don't say it twice.
            Step::Recheck { test, minutes } => {
                let title = &self.tests[*test].title;
                let title = title.strip_prefix("Re-check ").unwrap_or(title);
                format!("Re-check {title} · {minutes} min")
            }
            Step::Review(1) => "Review 1 memory".to_owned(),
            Step::Review(n) => format!("Review {n} memories"),
            Step::Study { skill, content } => self.content_label(*skill, *content),
            Step::Practice { test, minutes } => format!("{} · {minutes} min", self.tests[*test].title),
            Step::TakeTest(t) => format!("Take {}", self.tests[*t].title),
            Step::StartAssignment(a) => format!("Start {}", self.assignments[*a].title),
            Step::Learn(s) => format!("Learn {}", self.atoms[*s].title),
            Step::WaitingForGrades { .. } => "Waiting for the tutor's grades".to_owned(),
        }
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
    /// Cards taught (or ready) but not started: waiting for the day's new limit.
    pub taught_not_started: usize,
    /// Leeches (`crate::cards::LEECH_LAPSES`), most lapses first, at most five.
    pub leeches: Vec<usize>,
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
            lessons
                .iter()
                .enumerate()
                .filter(|(_, l)| path.starts_with(&format!("{}/", l.lesson.folder)))
                .max_by_key(|(_, l)| l.lesson.folder.len())
                .map(|(i, _)| i)
        };
        // Decks, with their schedule notes (read once every file is).
        let mut decks: Vec<(usize, crate::deck::Deck)> = Vec::new();
        let mut schedules: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
        for (path, text) in &files {
            let Some(index) = owner(&lessons, path) else { continue };
            if let Some(deck) = crate::deck::Deck::parse(path, text) {
                decks.push((index, deck));
                continue;
            }
            if crate::deck::is_schedule(text) {
                schedules.insert(path.as_str(), text.as_str());
                continue;
            }
            let in_folder = |file: &str| {
                path.rsplit('/').next() == Some(file)
                    && path.rsplit_once('/').map(|(f, _)| f) == Some(lessons[index].lesson.folder.as_str())
            };
            if let Some(atom) = Atom::parse(path, text) {
                lessons[index].atoms.push(atom);
            } else if let Some(test) = TestAtom::parse(path, text) {
                lessons[index].tests.push(test);
            } else if let Some(assignment) = Assignment::parse(path, text) {
                lessons[index].assignments.push(assignment);
            } else if in_folder(crate::evidence::FILE) {
                lessons[index].evidence = crate::evidence::parse(text);
                lessons[index].evidence_note = Some(text.clone());
            } else if let Some(objective) = crate::pool::objective_of(text) {
                lessons[index].pools.push(crate::pool::Pool { path: path.clone(), objective, questions: crate::pool::questions(text) });
            } else if in_folder(log::FILE) {
                // The log before monthly files: still read, never written.
                let (n, r) = log::counts(text, today);
                lessons[index].done_today.0 += n;
                lessons[index].done_today.1 += r;
            } else if let Some(month) = path
                .rsplit('/')
                .next()
                .and_then(log::month_of)
                .filter(|_| path.rsplit_once('/').map(|(f, _)| f) == Some(lessons[index].lesson.folder.as_str()))
            {
                // This month's file is the one new lines go to.
                if month == today.format("%Y-%m").to_string() {
                    let (n, r) = log::counts(text, today);
                    lessons[index].done_today.0 += n;
                    lessons[index].done_today.1 += r;
                    lessons[index].log = Some(text.clone());
                }
            } else if text.lines().take(12).any(|l| l.trim() == "type: source") {
                // A source note: the videos it points to, named by the note.
                let name = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".md").to_owned();
                let mut rest = text.as_str();
                while let Some(at) = rest.find("youtu") {
                    let tail = &rest[at..];
                    let end = tail.find(|c: char| c.is_whitespace() || matches!(c, '>' | ')' | ']' | '"' | '\'')).unwrap_or(tail.len());
                    if let Some(id) = youtube_id(&tail[..end]) {
                        lessons[index].videos.entry(id.to_owned()).or_insert_with(|| name.clone());
                    }
                    rest = &tail[end.max(1)..];
                }
            }
        }
        // References (`## [[id]]`): the card they name, in any lesson, is
        // taught where they say too, and gains their senses.
        let mut by_id: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for (d, (_, deck)) in decks.iter().enumerate() {
            for card in &deck.cards {
                by_id.entry(card.id.clone()).or_insert(d);
            }
        }
        let mut additions: Vec<(usize, String, Vec<crate::deck::Sense>, Option<(String, Option<String>)>)> = Vec::new();
        for (index, deck) in &decks {
            for reference in &deck.references {
                let Some(&d) = by_id.get(&reference.id) else { continue };
                let (owner, content) = (&decks[d].0, &decks[d].1);
                let other = owner != index;
                let lesson = other.then(|| lessons[*index].lesson.path.clone());
                let place = reference.taught_in().map(str::to_owned).or_else(|| deck.taught_in.clone());
                let mut senses = reference.senses();
                for sense in &mut senses {
                    sense.lesson = lesson.clone();
                    if sense.taught_in.is_none() {
                        sense.taught_in = place.clone();
                    }
                    // A sense from another deck of the same lesson is a later sense too.
                    if sense.lesson.is_none() {
                        sense.lesson = Some(lessons[*index].lesson.path.clone());
                    }
                }
                // A reference that adds senses teaches those; one that adds none teaches the card.
                let teaches = if senses.is_empty() { place.map(|p| (p, lesson.clone())) } else { None };
                additions.push((d, reference.id.clone(), senses, teaches));
                if other {
                    let shared =
                        SharedCard { lesson: lessons[*owner].lesson.path.clone(), deck: content.path.clone(), id: reference.id.clone() };
                    lessons[*index].shared.push(shared);
                }
            }
        }
        for (d, id, senses, place) in additions {
            if let Some(card) = decks[d].1.cards.iter_mut().find(|c| c.id == id) {
                card.extra_senses.extend(senses);
                card.extra_places.extend(place);
            }
        }
        for (index, deck) in decks {
            let schedule =
                schedules.get(crate::deck::schedule_path(&deck.path).as_str()).map(|t| crate::deck::Schedule::parse(t)).unwrap_or_default();
            lessons[index].add_deck(deck, &schedule);
        }
        let settings =
            files.iter().find(|(p, _)| *p == crate::settings::path()).map(|(_, t)| crate::settings::Settings::parse(t)).unwrap_or_default();
        let month = today.format("%Y-%m").to_string();
        for data in &mut lessons {
            data.log_month = month.clone();
            data.across = Across { new_per_day: settings.new_per_day.value, reviews_per_day: settings.reviews_per_day.value };
        }
        for page in pages {
            if let Some(index) = owner(&lessons, &page) {
                lessons[index].pages.push(page);
            }
        }
        for data in &mut lessons {
            data.refresh_measures();
        }
        // Newest first, then by title.
        lessons.sort_by(|a, b| {
            b.lesson.created.cmp(&a.lesson.created).then_with(|| a.lesson.title.to_lowercase().cmp(&b.lesson.title.to_lowercase()))
        });
        let mut library = Library { lessons, settings };
        library.refresh_taught();
        library
    }

    /// Works out which cards are taught (`crate::taught`): each card review
    /// with a place is taught once any of its places is reached, each in
    /// the lesson that names it. Call after the reading records, a
    /// content item's mark or a skill's `skipped` change (a skill set
    /// aside as known teaches its items' places, `crate::taught`).
    pub fn refresh_taught(&mut self) {
        let mut results: Vec<(usize, usize, crate::deck::Taught, bool)> = Vec::new();
        // A deck's cards share a few places: each is worked out once.
        let mut known: std::collections::HashMap<(usize, &str), Option<u32>> = std::collections::HashMap::new();
        for (li, data) in self.lessons.iter().enumerate() {
            for (ai, atom) in data.atoms.iter().enumerate() {
                let Some(card) = &atom.card else { continue };
                // A stage that starts at a place: reached in the card's own lesson.
                let after = match &card.after {
                    crate::settings::After::Place(raw) => known
                        .entry((li, raw.as_str()))
                        .or_insert_with(|| crate::taught::Place::parse(raw).filter(|p| data.place_reached(p)).map(|p| p.order()))
                        .is_some(),
                    _ => false,
                };
                if card.places.is_empty() {
                    results.push((li, ai, crate::deck::Taught::Ungated, after));
                    continue;
                }
                let mut taught = crate::deck::Taught::No;
                for (raw, lesson) in &card.places {
                    let context = match lesson {
                        Some(path) => match self.lesson_at(path) {
                            Some(l) => l,
                            None => continue,
                        },
                        None => li,
                    };
                    let reached = *known.entry((context, raw.as_str())).or_insert_with(|| {
                        crate::taught::Place::parse(raw).filter(|p| self.lessons[context].place_reached(p)).map(|p| p.order())
                    });
                    if let Some(order) = reached {
                        taught = crate::deck::Taught::Yes(order);
                        break;
                    }
                }
                results.push((li, ai, taught, after));
            }
        }
        for (li, ai, taught, after) in results {
            if let Some(card) = &mut self.lessons[li].atoms[ai].card {
                card.taught = taught;
                card.after_reached = after;
            }
        }
    }

    /// Notes how far the explainers cards are taught in have been read
    /// (`progress`: a vault path's furthest reading line, 0 to 1, and
    /// whether it was read through), with each one's sections from its
    /// HTML (`html`: a vault path's text), then which cards are taught.
    pub fn set_explainer_progress(&mut self, progress: impl Fn(&str) -> Option<(f32, bool)>, html: impl Fn(&str) -> Option<String>) {
        for data in &mut self.lessons {
            let mut pages: Vec<String> = Vec::new();
            for atom in &data.atoms {
                let Some(card) = &atom.card else { continue };
                let rules = std::iter::once(match &card.after {
                    crate::settings::After::Place(p) => Some(p.as_str()),
                    _ => None,
                })
                .flatten();
                for raw in card.places.iter().map(|(p, _)| p.as_str()).chain(rules) {
                    let Some(place) = crate::taught::Place::parse(raw) else { continue };
                    let lower = place.target.to_lowercase();
                    if !(lower.ends_with(".html") || lower.ends_with(".htm")) {
                        continue;
                    }
                    let path = if place.target.contains('/') { Some(place.target.clone()) } else { data.page_named(&place.target) };
                    if let Some(path) = path.filter(|p| !pages.contains(p)) {
                        pages.push(path);
                    }
                }
            }
            let mut found = std::collections::HashMap::new();
            for page in pages {
                let Some((furthest, read)) = progress(&page) else { continue };
                let sections = data
                    .explainer_progress
                    .get(&page)
                    .map(|p| p.sections.clone())
                    .filter(|s| !s.is_empty())
                    .or_else(|| html(&page).map(|h| crate::taught::section_ends(&h)))
                    .unwrap_or_default();
                found.insert(page, crate::taught::ExplainerProgress { furthest, read, sections });
            }
            data.explainer_progress = found;
        }
        self.refresh_taught();
    }

    /// Notes which explainers the learner has started reading, by vault
    /// path (`started`), for every lesson: every skill's explainers, its
    /// `explainer` and those in its `content`.
    pub fn set_reading(&mut self, started: impl Fn(&str) -> bool) {
        for data in &mut self.lessons {
            let mut pages: Vec<String> = (0..data.atoms.len()).filter_map(|i| data.explainer_of(i)).collect();
            for i in 0..data.atoms.len() {
                pages.extend(
                    (0..data.atoms[i].content.len())
                        .filter(|&c| data.atoms[i].content[c].kind == ContentKind::Explainer)
                        .filter_map(|c| data.content_path(i, c)),
                );
            }
            data.reading = pages.into_iter().filter(|p| started(p)).collect();
        }
    }

    pub fn lesson_at(&self, path: &str) -> Option<usize> {
        self.lessons.iter().position(|l| l.lesson.path == path)
    }

    /// Today's queue, over every lesson or just `only`.
    pub fn queue(&self, scheduler: &Scheduler, now: DateTime<Utc>, only: Option<usize>) -> Vec<Queued> {
        let mut out = Vec::new();
        let (mut new_left_all, mut reviews_left_all) = (
            self.settings.new_per_day.value.saturating_sub(self.lessons.iter().map(|l| l.done_today.0).sum()),
            self.settings.reviews_per_day.value.saturating_sub(self.lessons.iter().map(|l| l.done_today.1).sum()),
        );
        for (li, data) in self.lessons.iter().enumerate() {
            if only.is_some_and(|o| o != li) || data.lesson.status == crate::lesson::Status::Done {
                continue;
            }
            out.extend(data.queue(li, scheduler, now, &mut new_left_all, &mut reviews_left_all));
        }
        out
    }

    /// The memory a review shows next, over every lesson or just `only`,
    /// from the queue at `now`, so one that came due during the review is
    /// in it. None is shown early.
    pub fn next_memory(&self, scheduler: &Scheduler, now: DateTime<Utc>, only: Option<usize>) -> Option<NextMemory> {
        let due: Vec<NextMemory> = self
            .queue(scheduler, now, only)
            .into_iter()
            .filter_map(|q| match q.item {
                Item::Memory(atom) => Some(NextMemory { lesson: q.lesson, atom, new: q.new, left: 0 }),
                _ => None,
            })
            .collect();
        due.first().map(|next| NextMemory { left: due.len(), ..*next })
    }

    /// When the next memory not yet due comes due, over every lesson or just `only`.
    pub fn next_due_memory(&self, now: DateTime<Utc>, only: Option<usize>) -> Option<DateTime<Utc>> {
        self.lessons
            .iter()
            .enumerate()
            .filter(|(li, data)| only.is_none_or(|o| o == *li) && data.lesson.status != crate::lesson::Status::Done)
            .flat_map(|(_, data)| (0..data.atoms.len()).map(move |i| (data, i)))
            .filter(|(data, i)| {
                data.atoms[*i].kind == Kind::Memory && !data.atoms[*i].card.as_ref().is_some_and(|c| c.suspended || c.joined)
            })
            .filter_map(|(data, i)| if data.atoms[i].memory.is_new() { data.first_review_at(i) } else { data.atoms[i].memory.due })
            .filter(|&due| due > now)
            .min()
    }
}

/// Takes one from a day's limit (`left`, and `all` over every lesson) for
/// a new item; anything else passes.
fn take(new: bool, left: &mut u32, all: &mut u32) -> bool {
    if !new {
        return true;
    }
    if *left == 0 || *all == 0 {
        return false;
    }
    *left -= 1;
    *all -= 1;
    true
}

/// A lesson's per-review caps (`review_limits`, the deck's over the
/// lesson's), with what today has used: each card review's first review
/// today (or first look) counts as new, any later one as a review.
struct Caps {
    /// By (deck path or "", review name or kind): the caps.
    limits: Vec<(String, String, Option<u32>, Option<u32>)>,
    used: std::collections::HashMap<(String, String), (u32, u32)>,
}

impl Caps {
    fn of(data: &LessonData, today: NaiveDate) -> Caps {
        let mut limits: Vec<(String, String, Option<u32>, Option<u32>)> =
            data.lesson.review_limits.iter().map(|l| (String::new(), l.review.to_lowercase(), l.new_per_day, l.reviews_per_day)).collect();
        for deck in &data.decks {
            limits
                .extend(deck.review_limits.iter().map(|l| (deck.path.clone(), l.review.to_lowercase(), l.new_per_day, l.reviews_per_day)));
        }
        let mut caps = Caps { limits, used: std::collections::HashMap::new() };
        if caps.limits.is_empty() {
            return caps;
        }
        for (ai, atom) in data.atoms.iter().enumerate() {
            let Some(card) = &atom.card else { continue };
            let looked = card.seen.is_some_and(|t| t.with_timezone(&chrono::Local).date_naive() == today);
            let reviewed = atom.memory.last_review.is_some_and(|t| t.with_timezone(&chrono::Local).date_naive() == today);
            if looked || reviewed {
                let new = looked || atom.memory.reps == 1 && card.seen.is_none();
                caps.take(data, ai, new);
            }
        }
        caps
    }

    /// The cap a card review counts against: its deck's, else the lesson's.
    fn key(&self, data: &LessonData, ai: usize) -> Option<(usize, (String, String))> {
        let card = data.atoms[ai].card.as_ref()?;
        let names = [card.review.to_lowercase(), card.kind.id().to_lowercase()];
        let found = self
            .limits
            .iter()
            .position(|(d, r, _, _)| *d == card.deck && names.contains(r))
            .or_else(|| self.limits.iter().position(|(d, r, _, _)| d.is_empty() && names.contains(r)))?;
        let (deck, review, _, _) = &self.limits[found];
        Some((found, (deck.clone(), review.clone())))
    }

    fn allows(&self, data: &LessonData, ai: usize, new: bool) -> bool {
        let Some((at, key)) = self.key(data, ai) else { return true };
        let used = self.used.get(&key).copied().unwrap_or((0, 0));
        let (_, _, new_cap, reviews_cap) = &self.limits[at];
        if new { new_cap.is_none_or(|c| used.0 < c) } else { reviews_cap.is_none_or(|c| used.1 < c) }
    }

    fn take(&mut self, data: &LessonData, ai: usize, new: bool) {
        if let Some((_, key)) = self.key(data, ai) {
            let used = self.used.entry(key).or_insert((0, 0));
            if new { used.0 += 1 } else { used.1 += 1 }
        }
    }
}

/// A lesson's queue as it fills: items with minutes go in while the day's
/// minutes last (`budget`; none: no limit).
struct Plan {
    lesson: usize,
    out: Vec<Queued>,
    budget: Option<u32>,
    used: u32,
}

impl Plan {
    fn has(&self, item: Item) -> bool {
        self.out.iter().any(|q| q.item == item)
    }

    /// Whether an item of `minutes` still fits today: any while minutes
    /// are left (a part longer than what's left still starts).
    fn fits(&self, minutes: u32) -> bool {
        minutes == 0 || self.budget.is_none_or(|b| self.used < b)
    }

    /// Adds `item` once, if it fits.
    fn add(&mut self, item: Item, new: bool, minutes: u32) {
        if self.has(item) || !self.fits(minutes) {
            return;
        }
        self.used += minutes;
        self.out.push(Queued { lesson: self.lesson, item, new, minutes });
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
        // Notes moved aside (migrated memory atoms) aren't part of a lesson.
        if name == ARCHIVE && path.is_dir() {
            continue;
        }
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
    use crate::atom::{Kind, new_note};
    use crate::props;
    use crate::schedule::Rating;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text).unwrap().with_timezone(&Utc)
    }

    fn vault() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "learn-library-test-{}-{}",
            std::process::id(),
            std::thread::current().name().unwrap_or("main").replace(':', "-")
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Learning/Calculus")).unwrap();
        dir
    }

    #[test]
    fn names_and_order_are_kept_and_follow_changes() {
        let atom = |name: &str, requires: &[String]| {
            Atom::parse(&format!("Learning/L/Atoms/Skills/{name}.md"), &new_note(Kind::Skill, name, "L", requires, None)).unwrap()
        };
        let mut data = LessonData::default();
        data.atoms.push(atom("Limits", &[]));
        data.atoms.push(atom("Derivatives", &["Limits".to_owned()]));
        data.atoms.push(atom("limits", &[]));
        // Trimmed and in any case, the first of two with one name.
        assert_eq!(data.atom_named(" LIMITS "), Some(0));
        assert_eq!(data.atom_named("Derivatives"), Some(1));
        assert_eq!(data.atom_named("Integrals"), None);
        assert_eq!(data.order(), [0, 2, 1]);
        // An atom added: found, and in the order.
        data.atoms.push(atom("Integrals", &["Derivatives".to_owned()]));
        assert_eq!(data.atom_named("integrals"), Some(3));
        assert_eq!(data.skill_order(), [0, 2, 1, 3]);
        // Renamed in place (nothing does: the scan builds atoms anew): the
        // old name is no longer found; the new one once the atoms change.
        data.atoms[1].title = "Slopes".into();
        assert_eq!(data.atom_named("Derivatives"), None);
        data.atoms.push(atom("Series", &[]));
        assert_eq!(data.atom_named("Slopes"), Some(1));
        // The sequence changes the order.
        data.lesson.sequence = vec!["[[Integrals]]".into()];
        assert_eq!(data.order().first(), Some(&3));
    }

    fn title(data: &LessonData, q: &Queued) -> String {
        match q.item {
            Item::Memory(i) | Item::Skill(i) => data.atoms[i].title.clone(),
            Item::Test(i) => data.tests[i].title.clone(),
            Item::Assignment(i) => data.assignments[i].title.clone(),
            Item::Study { skill, content } => format!("study {} {content}", data.atoms[skill].title),
        }
    }

    fn write(vault: &Path, path: &str, text: &str) {
        if let Some(parent) = vault.join(path).parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(vault.join(path), text).unwrap();
    }

    /// A taken quiz's note on `skill`: `right` right and `wrong` wrong
    /// written answers (difficulty 3), taken at `when`.
    pub(crate) fn quiz_note(name: &str, skill: &str, right: usize, wrong: usize, when: &str) -> String {
        let questions: String = (0..right + wrong)
            .map(|i| format!("## Q{}\n\n- type: free-response\n\nWhy?\n\n### Answer\n\nx\n\n### Rubric\n\n- x (1)\n\n### Response\n\n- seconds: 1\n- grade: {}\n- graded: tutor\n\n#### Answer\n\ny\n\n", i + 1, if i < right { 1 } else { 0 }))
            .collect();
        crate::test_atom::new_note(crate::test_atom::TestKind::Quiz, name, "Calculus", &[(skill.into(), None)], Some(&questions))
            .replace("status: pending", "status: taken")
            .replace("taken: null", &format!("taken: \"{when}\""))
    }

    /// The same quiz, parsed.
    fn quiz(name: &str, skill: &str, right: usize, wrong: usize, when: &str) -> TestAtom {
        TestAtom::parse(&format!("Learning/Calculus/Atoms/Quizzes/{name}.md"), &quiz_note(name, skill, right, wrong, when)).unwrap()
    }

    #[test]
    fn memory_atoms_migrate_into_decks_that_behave_the_same() {
        let vault = vault();
        let today = at("2026-11-04T09:00:00Z").date_naive();
        write(
            &vault,
            "Learning/Calculus/Calculus.md",
            &crate::lesson::new_note("Calculus", "Learn calculus", crate::lesson::Pace::default(), None, today),
        );
        write(&vault, "Learning/Calculus/Atoms/Skills/Limits.md", &new_note(Kind::Skill, "Limits", "Calculus", &[], None));
        let memory = new_note(Kind::Memory, "Definition of a limit", "Calculus", &["Limits".into()], None)
            .replace("## Question\n\n\n\n", "## Question\n\nWhat is a limit?\n\n")
            .replace("## Answer\n\n", "## Answer\n\nThe value approached.\n");
        let reviewed = props::set(
            &memory,
            &crate::atom::memory_properties(
                &Scheduler::default().review(&Default::default(), Rating::Good, at("2026-10-30T10:00:00Z")).unwrap(),
            ),
        )
        .unwrap();
        write(&vault, "Learning/Calculus/Atoms/Memory/Definition of a limit.md", &reviewed);
        write(
            &vault,
            "Learning/Calculus/Atoms/Memory/Loose fact.md",
            &new_note(Kind::Memory, "Loose fact", "Calculus", &[], None).replace("## Question\n\n\n\n", "## Question\n\nWhich fact?\n\n"),
        );
        let before = Library::scan(&vault, today);
        let old: Vec<(String, crate::schedule::Memory, String)> = before.lessons[0]
            .atoms
            .iter()
            .filter(|a| a.kind == Kind::Memory)
            .map(|a| (a.title.clone(), a.memory, a.question.clone()))
            .collect();
        let read = |p: &str| std::fs::read_to_string(vault.join(p)).ok();
        let plan = crate::deck::migration(&before.lessons[0], &read);
        assert_eq!(plan.decks, vec![("Learning/Calculus/Atoms/Decks/Memories.md".to_owned(), 2)], "a lesson of one unit has one deck");
        for (path, text) in &plan.writes {
            write(&vault, path, text);
        }
        for (from, to) in &plan.moves {
            std::fs::create_dir_all(vault.join(to).parent().unwrap()).unwrap();
            std::fs::rename(vault.join(from), vault.join(to)).unwrap();
        }
        let after = Library::scan(&vault, today);
        let data = &after.lessons[0];
        let mut new: Vec<(String, crate::schedule::Memory, String)> =
            data.atoms.iter().filter(|a| a.kind == Kind::Memory).map(|a| (a.title.clone(), a.memory, a.question.clone())).collect();
        new.sort_by(|a, b| a.0.cmp(&b.0));
        let mut old = old;
        old.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(new.len(), old.len(), "archived notes aren't read again");
        for (o, n) in old.iter().zip(&new) {
            assert_eq!((&o.0, &o.2, o.1.reps, o.1.due.map(|d| d.timestamp())), (&n.0, &n.2, n.1.reps, n.1.due.map(|d| d.timestamp())));
        }
        let card = data.atoms.iter().find(|a| a.title == "Definition of a limit").unwrap();
        assert_eq!(card.requires, vec!["Limits"]);
        assert_eq!(card.note_path(), "Learning/Calculus/Atoms/Decks/Memories.md");
        assert!(vault.join("Learning/Calculus/Archive/Memory/Loose fact.md").exists());
        // Migrating again finds nothing to move.
        assert!(crate::deck::migration(data, &read).moves.is_empty());
    }

    #[test]
    fn scans_lessons_and_queues_new_atoms_in_order() {
        let v = vault();
        let today = NaiveDate::from_ymd_opt(2026, 10, 29).unwrap();
        let mut lesson = crate::lesson::new_note("Calculus", "Learn calculus", crate::lesson::Pace::default(), None, today);
        lesson = lesson.replace("sequence: []", "sequence: [\"[[Limits]]\"]");
        write(&v, "Learning/Calculus/Calculus.md", &lesson);
        write(&v, "Learning/Calculus/Atoms/Skills/Limits.md", &new_note(Kind::Skill, "Limits", "Calculus", &[], None));
        write(
            &v,
            "Learning/Calculus/Atoms/Skills/Derivatives.md",
            &new_note(Kind::Skill, "Derivatives", "Calculus", &["Limits".into()], None),
        );
        write(&v, "Learning/Calculus/Atoms/Memory/Sine.md", &new_note(Kind::Memory, "Sine", "Calculus", &["Limits".into()], None));
        write(&v, "Learning/Stray.md", &new_note(Kind::Memory, "Stray", "None", &[], None));
        let library = Library::scan(&v, today);
        assert_eq!(library.lessons.len(), 1);
        let data = &library.lessons[0];
        assert_eq!(data.atoms.len(), 3);
        assert_eq!(data.measures.len(), 3, "measured at scan time");
        let s = Scheduler::default();
        let now = at("2026-10-29T09:00:00Z");
        let names = |q: &[Queued]| q.iter().map(|q| title(data, q)).collect::<Vec<_>>();
        // Nothing is locked: Derivatives is offered too, after the sequence and what it builds on.
        // Sine waits for its skill, Limits, to be begun.
        assert_eq!(names(&library.queue(&s, now, None)), ["Limits", "Derivatives"]);
        assert_eq!(data.progress(&s, now), Progress { mastered: 0, learning: 0, total: 3 });

        // Limits: a quiz of two, both right, and its review. Not passed on so
        // little (the low end 0.585), nor mastered after one review.
        let limits = data.atom_named("Limits").unwrap();
        let path = data.atoms[limits].path.clone();
        let first = s.review(&data.atoms[limits].memory, Rating::Good, now).unwrap();
        let review = |memory: &crate::schedule::Memory| {
            let text = std::fs::read_to_string(v.join(&path)).unwrap();
            write(&v, &path, &props::set(&text, &crate::atom::memory_properties(memory)).unwrap());
        };
        review(&first);
        write(&v, "Learning/Calculus/Atoms/Quizzes/Quiz 1.md", &quiz_note("Quiz 1", "Limits", 2, 0, "2026-10-29T09:00:00Z"));
        let line = log::line(now.naive_utc(), "Limits", Rating::Good, true, "2d");
        write(&v, "Learning/Calculus/Review log.md", &log::append(None, "Calculus", &line));
        let library = Library::scan(&v, today);
        let data = &library.lessons[0];
        assert_eq!(data.done_today, (1, 0));
        assert!(s.retrievability(&data.atoms[limits].memory, now) > 0.99);
        let m = data.measure(limits);
        assert!((m.estimate - 0.75).abs() < 0.005 && (m.low - 0.585).abs() < 0.005, "{m:?}");
        let held = first.state.unwrap().stability / HELD_STABILITY;
        assert!((data.mastery(&s, limits, now) - m.estimate * held.min(1.)).abs() < 1e-4, "estimate × held, not recall");
        assert!(data.needs_more_evidence(limits), "the low end under 0.8, the high end over");
        assert!(!data.is_mastered(&s, limits, now) && !data.is_passed(&s, limits, now));
        assert_eq!(
            names(&library.queue(&s, now, None)),
            ["Derivatives"],
            "Derivatives is offered without waiting; Sine waits for Limits to be begun"
        );

        // A second quiz of four right: six right, passed (low end 0.67), not mastered.
        write(&v, "Learning/Calculus/Atoms/Quizzes/Quiz 2.md", &quiz_note("Quiz 2", "Limits", 4, 0, "2026-10-29T10:00:00Z"));
        let library = Library::scan(&v, today);
        let data = &library.lessons[0];
        let names = |q: &[Queued]| q.iter().map(|q| title(data, q)).collect::<Vec<_>>();
        assert!(data.is_passed(&s, limits, now) && !data.is_mastered(&s, limits, now));
        assert_eq!(names(&library.queue(&s, now, None)), ["Derivatives", "Sine"]);

        // A failed quiz after: two of six. It no longer passes.
        write(&v, "Learning/Calculus/Atoms/Quizzes/Quiz 3.md", &quiz_note("Quiz 3", "Limits", 2, 4, "2026-10-29T11:00:00Z"));
        let library = Library::scan(&v, today);
        assert!(!library.lessons[0].is_passed(&s, limits, now));

        // Two clean re-checks of five: the failure still counts in part (low end 0.73).
        write(&v, "Learning/Calculus/Atoms/Quizzes/Quiz 4.md", &quiz_note("Quiz 4", "Limits", 5, 0, "2026-10-30T11:00:00Z"));
        write(&v, "Learning/Calculus/Atoms/Quizzes/Quiz 5.md", &quiz_note("Quiz 5", "Limits", 5, 0, "2026-10-31T11:00:00Z"));
        let library = Library::scan(&v, today);
        let m = library.lessons[0].measure(limits).into_owned();
        assert_eq!(m.occasions.iter().map(|c| c.fraction).collect::<Vec<_>>(), [1., 1., 5. / 6., 0., 0.], "the newest fifteen");
        assert!(m.passed() && !m.reaches(0.8));
        // A third, and a week held: the failure is history, mastered.
        write(&v, "Learning/Calculus/Atoms/Quizzes/Quiz 6.md", &quiz_note("Quiz 6", "Limits", 5, 0, "2026-11-01T11:00:00Z"));
        let due = first.due.unwrap();
        let second = s.review(&first, Rating::Good, due).unwrap();
        assert!(second.state.unwrap().stability >= HELD_STABILITY);
        review(&second);
        let library = Library::scan(&v, today);
        let data = &library.lessons[0];
        let now = due;
        let names = |q: &[Queued]| q.iter().map(|q| title(data, q)).collect::<Vec<_>>();
        assert!(data.is_mastered(&s, limits, now), "{:?}", data.measure(limits));
        assert_eq!(names(&library.queue(&s, now, None)), ["Derivatives", "Sine"]);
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
    fn a_review_takes_memories_as_they_come_due() {
        let v = vault();
        let today = NaiveDate::from_ymd_opt(2026, 10, 29).unwrap();
        write(
            &v,
            "Learning/Calculus/Calculus.md",
            &crate::lesson::new_note("Calculus", "Learn calculus", crate::lesson::Pace::default(), None, today),
        );
        for name in ["Sine", "Cosine", "Tangent"] {
            write(&v, &format!("Learning/Calculus/Atoms/Memory/{name}.md"), &new_note(Kind::Memory, name, "Calculus", &[], None));
        }
        let s = Scheduler::default();
        let now = at("2026-10-29T09:00:00Z");
        let mut library = Library::scan(&v, today);
        let data = &mut library.lessons[0];
        let named = |d: &LessonData, n: &str| d.atom_named(n).unwrap();
        let (sine, cosine, tangent) = (named(data, "Sine"), named(data, "Cosine"), named(data, "Tangent"));
        // Each reviewed before: Sine due now, Cosine in 5 minutes, Tangent in 2 hours.
        for (atom, wait) in [(sine, 0), (cosine, 5), (tangent, 120)] {
            let mut memory = s.review(&data.atoms[atom].memory, Rating::Good, now - chrono::Duration::days(3)).unwrap();
            memory.due = Some(now + chrono::Duration::minutes(wait));
            data.atoms[atom].memory = memory;
        }
        let next = |l: &Library, at| l.next_memory(&s, at, None).map(|n| (n.atom, n.left));
        assert_eq!(next(&library, now), Some((sine, 1)));
        // Sine missed: back in minutes. Nothing is shown early; the review waits for Sine.
        let data = &mut library.lessons[0];
        data.atoms[sine].memory = s.review(&data.atoms[sine].memory, Rating::Again, now).unwrap();
        let sine_due = data.atoms[sine].memory.due.unwrap();
        assert!(sine_due < now + chrono::Duration::minutes(5));
        assert_eq!(next(&library, now), None);
        assert_eq!(library.next_due_memory(now, None), Some(sine_due));
        // Sine came due during the review, then Cosine.
        assert_eq!(next(&library, sine_due), Some((sine, 1)));
        assert_eq!(next(&library, now + chrono::Duration::minutes(6)), Some((sine, 2)));
        let data = &mut library.lessons[0];
        let later = now + chrono::Duration::minutes(6);
        data.atoms[sine].memory = s.review(&data.atoms[sine].memory, Rating::Good, later).unwrap();
        assert_eq!(next(&library, later), Some((cosine, 1)));
        let data = &mut library.lessons[0];
        data.atoms[cosine].memory = s.review(&data.atoms[cosine].memory, Rating::Good, later).unwrap();
        // Then nothing until Tangent, in two hours.
        assert_eq!(next(&library, later), None);
        assert_eq!(library.next_due_memory(later, None), Some(now + chrono::Duration::minutes(120)));
        assert_eq!(next(&library, now + chrono::Duration::minutes(120)), Some((tangent, 1)));
        let _ = std::fs::remove_dir_all(&v);
    }

    #[test]
    fn current_last_and_next_skills_and_the_memory_summary() {
        let v = vault();
        let today = NaiveDate::from_ymd_opt(2026, 10, 29).unwrap();
        let lesson = crate::lesson::new_note("Calculus", "Learn calculus", crate::lesson::Pace::default(), None, today)
            .replace("sequence: []", "sequence: [\"[[Limits]]\", \"[[Derivatives]]\", \"[[Integrals]]\"]");
        write(&v, "Learning/Calculus/Calculus.md", &lesson);
        write(&v, "Learning/Calculus/Atoms/Skills/Limits.md", &new_note(Kind::Skill, "Limits", "Calculus", &[], None));
        write(
            &v,
            "Learning/Calculus/Atoms/Skills/Derivatives.md",
            &new_note(Kind::Skill, "Derivatives", "Calculus", &["Limits".into()], None),
        );
        write(
            &v,
            "Learning/Calculus/Atoms/Skills/Integrals.md",
            &new_note(Kind::Skill, "Integrals", "Calculus", &["Derivatives".into()], None),
        );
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
        // Limits passed (six right): Derivatives is worked on next.
        data.atoms[limits].memory = s.review(&data.atoms[limits].memory, Rating::Good, now).unwrap();
        data.tests.push(quiz("Quiz Limits", "Limits", 6, 0, "2026-10-29T09:00:00Z"));
        data.refresh_measures();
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
    fn the_tests_index_follows_tests_added_and_parsed_again() {
        let v = vault();
        let today = NaiveDate::from_ymd_opt(2026, 10, 29).unwrap();
        write(
            &v,
            "Learning/Calculus/Calculus.md",
            &crate::lesson::new_note("Calculus", "Learn calculus", crate::lesson::Pace::default(), None, today),
        );
        write(&v, "Learning/Calculus/Atoms/Skills/Limits.md", &new_note(Kind::Skill, "Limits", "Calculus", &[], None));
        write(&v, "Learning/Calculus/Atoms/Skills/Chain rule.md", &new_note(Kind::Skill, "Chain rule", "Calculus", &[], None));
        let library = Library::scan(&v, today);
        let mut data = library.lessons[0].clone();
        let (limits, chain) = (data.atom_named("Limits").unwrap(), data.atom_named("Chain rule").unwrap());
        assert!(data.tests_of(limits).is_empty() && data.grading_test_of(limits).is_none());
        // Named in another case and spacing; then a second test; the newest first.
        data.tests.push(quiz("Quiz Limits", " limits ", 1, 0, "2026-10-29T08:00:00Z"));
        assert_eq!(data.tests_of(limits), [0]);
        assert!(data.tests_of(chain).is_empty());
        data.tests.push(quiz("Quiz Limits again", "LIMITS", 1, 0, "2026-10-29T09:00:00Z"));
        assert_eq!(data.tests_of(limits), [1, 0]);
        // Parsed again in place (as a test run saves its answers): still found.
        data.tests[0] = quiz("Quiz Limits", "Limits", 0, 1, "2026-10-29T10:00:00Z");
        assert_eq!(data.tests_of(limits), [0, 1]);
        // The list replaced: built again.
        data.tests = vec![quiz("Quiz Chain rule", "Chain rule", 1, 0, "2026-10-29T08:00:00Z")];
        assert_eq!((data.tests_of(limits), data.tests_of(chain)), (vec![], vec![0]));
        let _ = std::fs::remove_dir_all(&v);
    }

    #[test]
    fn tests_stand_in_for_skills_and_explainers_are_found() {
        let v = vault();
        let today = NaiveDate::from_ymd_opt(2026, 10, 29).unwrap();
        write(
            &v,
            "Learning/Calculus/Calculus.md",
            &crate::lesson::new_note("Calculus", "Learn calculus", crate::lesson::Pace::default(), None, today),
        );
        // An atom outside `Atoms/` (moved by hand) still counts: atoms are found by their type.
        write(&v, "Learning/Calculus/Limits.md", &new_note(Kind::Skill, "Limits", "Calculus", &[], None));
        write(&v, "Learning/Calculus/Content/Limits.html", "<html></html>");
        let quiz =
            crate::test_atom::new_note(crate::test_atom::TestKind::Quiz, "Quiz Limits", "Calculus", &[("Limits".into(), None)], None);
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
        // The new skill is queued as its quiz (the current skill's check).
        let queue = library.queue(&s, now, None);
        assert_eq!(queue, [Queued { lesson: 0, item: Item::Test(0), new: true, minutes: 2 }]);
        // Taken (with no answers): nothing waits for the new skill, and no test is open.
        let taken = quiz.replace("status: pending", "status: taken");
        write(&v, "Learning/Calculus/Atoms/Quizzes/Quiz Limits.md", &taken);
        let library = Library::scan(&v, today);
        assert_eq!(library.lessons[0].open_test_of(0), None);
        assert_eq!(library.queue(&s, now, None), [Queued { lesson: 0, item: Item::Skill(0), new: true, minutes: 0 }]);
        let _ = std::fs::remove_dir_all(&v);
    }

    #[test]
    fn nothing_is_locked_behind_prerequisites() {
        // October 31, 2026: a re-check quiz the tutor pointed to was hidden
        // because the skill it tests built on one not yet passed.
        let v = vault();
        let today = NaiveDate::from_ymd_opt(2026, 10, 31).unwrap();
        write(
            &v,
            "Learning/Backprop/Backprop.md",
            &crate::lesson::new_note("Backprop", "Learn backprop", crate::lesson::Pace::default(), None, today),
        );
        write(&v, "Learning/Backprop/Atoms/Skills/Chain rule.md", &new_note(Kind::Skill, "Chain rule", "Backprop", &[], None));
        write(
            &v,
            "Learning/Backprop/Atoms/Skills/Tanh neuron.md",
            &new_note(Kind::Skill, "Tanh neuron", "Backprop", &["Chain rule".into()], None),
        );
        write(&v, "Learning/Backprop/Atoms/Skills/MLP.md", &new_note(Kind::Skill, "MLP", "Backprop", &["Tanh neuron".into()], None));
        for name in ["Tanh neuron", "MLP"] {
            let quiz = crate::test_atom::new_note(
                crate::test_atom::TestKind::Quiz,
                &format!("Quiz {name}"),
                "Backprop",
                &[(name.into(), None)],
                None,
            );
            write(&v, &format!("Learning/Backprop/Atoms/Quizzes/Quiz {name}.md"), &quiz);
        }
        let s = Scheduler::default();
        let now = at("2026-10-31T09:00:00Z");
        let mut data = Library::scan(&v, today).lessons.remove(0);
        let (chain, tanh) = (data.atom_named("Chain rule").unwrap(), data.atom_named("Tanh neuron").unwrap());
        // Chain rule failed a quiz; the tanh neuron was seen once, two right answers.
        data.atoms[chain].memory = s.review(&data.atoms[chain].memory, Rating::Hard, now).unwrap();
        data.tests.push(quiz("Quiz Chain rule", "Chain rule", 4, 2, "2026-10-31T08:00:00Z"));
        data.atoms[tanh].memory = s.review(&data.atoms[tanh].memory, Rating::Good, now).unwrap();
        data.tests.push(quiz("Quiz Tanh old", "Tanh neuron", 2, 0, "2026-10-31T08:30:00Z"));
        data.refresh_measures();
        let library = Library { lessons: vec![data], ..Default::default() };
        let data = &library.lessons[0];
        let names = |q: &[Queued]| q.iter().map(|q| title(data, q)).collect::<Vec<_>>();
        // The re-check is offered now, and the new skill's first quiz in its turn.
        assert_eq!(names(&library.queue(&s, now, None)), ["Quiz Tanh neuron", "Quiz MLP"]);
        assert_eq!(data.current_skill(&s, now), Some(chain));
        // Skipped ("I already know this"): its re-check stops being pushed, with no evidence added.
        let mut known = library.clone();
        let atom = &mut known.lessons[0].atoms[tanh];
        atom.memory = s.review(&atom.memory, Rating::Easy, now).unwrap();
        atom.skipped = Some(now);
        let data = &known.lessons[0];
        let names = |q: &[Queued]| q.iter().map(|q| title(data, q)).collect::<Vec<_>>();
        assert!(data.is_skipped(tanh) && !data.is_passed(&s, tanh, now));
        assert_eq!(names(&known.queue(&s, now, None)), ["Quiz MLP"]);
        // Direct evidence after the skip measures it again.
        let mut measured = known.clone();
        measured.lessons[0].tests.push(quiz("Quiz Tanh new", "Tanh neuron", 1, 2, "2026-10-31T10:00:00Z"));
        measured.lessons[0].refresh_measures();
        assert!(!measured.lessons[0].is_skipped(tanh));
        let _ = std::fs::remove_dir_all(&v);
    }

    #[test]
    fn a_new_memory_waits_for_its_skill_to_be_begun() {
        let v = vault();
        let today = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
        write(
            &v,
            "Learning/Calculus/Calculus.md",
            &crate::lesson::new_note("Calculus", "Learn calculus", crate::lesson::Pace::default(), None, today),
        );
        write(&v, "Learning/Calculus/Atoms/Skills/Limits.md", &new_note(Kind::Skill, "Limits", "Calculus", &[], None));
        write(&v, "Learning/Calculus/Atoms/Skills/Series.md", &new_note(Kind::Skill, "Series", "Calculus", &[], None));
        write(&v, "Learning/Calculus/Content/Limits.html", "<html></html>");
        write(&v, "Learning/Calculus/Atoms/Memory/Epsilon.md", &new_note(Kind::Memory, "Epsilon", "Calculus", &["Limits".into()], None));
        write(
            &v,
            "Learning/Calculus/Atoms/Memory/Ratio test.md",
            &new_note(Kind::Memory, "Ratio test", "Calculus", &["Series".into()], None),
        );
        write(&v, "Learning/Calculus/Atoms/Memory/Pi.md", &new_note(Kind::Memory, "Pi", "Calculus", &[], None));
        let mut library = Library::scan(&v, today);
        let s = Scheduler::default();
        let now = at("2026-11-01T09:00:00Z");
        let memories = |library: &Library| {
            let data = &library.lessons[0];
            let mut out: Vec<String> =
                library.queue(&s, now, None).iter().filter(|q| matches!(q.item, Item::Memory(_))).map(|q| title(data, q)).collect();
            out.sort();
            out
        };
        // Neither skill begun: no memory, and one with no skill never comes.
        assert!(memories(&library).is_empty());
        assert!(library.next_memory(&s, now, None).is_none());
        // Its explainer opened: Limits' memory joins.
        library.set_reading(|page| page == "Learning/Calculus/Content/Limits.html");
        assert_eq!(memories(&library), ["Epsilon"]);
        // Series skipped ("I already know this").
        let data = &mut library.lessons[0];
        let series = data.atom_named("Series").unwrap();
        data.atoms[series].memory = s.review(&data.atoms[series].memory, Rating::Easy, now).unwrap();
        data.atoms[series].skipped = Some(now);
        assert_eq!(memories(&library), ["Epsilon", "Ratio test"]);
    }

    /// A lesson for the new queue: Shapes (a video, then an explainer), then
    /// Indexing; an assignment testing both.
    fn course() -> (std::path::PathBuf, Library) {
        let v = vault();
        let today = NaiveDate::from_ymd_opt(2026, 11, 2).unwrap();
        let lesson = crate::lesson::new_note("Calculus", "x", crate::lesson::Pace { minutes: Some(60), finish_by: None }, None, today)
            .replace("sequence: []", "sequence: [\"[[Shapes]]\", \"[[Indexing]]\"]");
        write(&v, "Learning/Calculus/Calculus.md", &lesson);
        let shapes = new_note(Kind::Skill, "Shapes", "Calculus", &[], None).replace("reps: 0\n", "reps: 0\ncontent:\n  - kind: video\n    source: \"https://youtu.be/x\"\n    range: \"01:48–32:17\"\n    minutes: 31\n  - kind: explainer\n    source: \"[[Shapes.html]]\"\n    minutes: 12\n");
        write(&v, "Learning/Calculus/Atoms/Skills/Shapes.md", &shapes);
        write(&v, "Learning/Calculus/Content/Shapes.html", "<html></html>");
        write(&v, "Learning/Calculus/Atoms/Skills/Indexing.md", &new_note(Kind::Skill, "Indexing", "Calculus", &["Shapes".into()], None));
        let note = crate::assignment::tests::NOTE
            .replace("[\"[[Backward closures]]\", \"[[Topological sort]]\", \"[[MLP classes]]\"]", "[\"[[Shapes]]\", \"[[Indexing]]\"]");
        write(&v, "Learning/Calculus/Atoms/Assignments/Rebuild.md", &note);
        let library = Library::scan(&v, today);
        (v, library)
    }

    #[test]
    fn evidence_short_of_passing_keeps_the_assignment_waiting_and_the_skill_to_learn() {
        let (v, _) = course();
        // Like a placement's misses: both skills have evidence, neither passed.
        let evidence = "---\ntype: evidence-log\nlesson: \"[[Calculus]]\"\n---\n# Calculus: evidence\n\n## Evidence\n\n- 2026-11-02 08:00 · [[Shapes]] · grade 0.3 · code · unaided · difficulty 3 · \"missed\"\n- 2026-11-02 08:00 · [[Indexing]] · grade 0.4 · code · unaided · difficulty 3 · \"missed\"\n";
        write(&v, "Learning/Calculus/Evidence.md", evidence);
        let library = Library::scan(&v, NaiveDate::from_ymd_opt(2026, 11, 2).unwrap());
        let s = Scheduler::default();
        let now = at("2026-11-02T09:00:00Z");
        let data = &library.lessons[0];
        let (shapes, indexing) = (data.atom_named("Shapes").unwrap(), data.atom_named("Indexing").unwrap());
        assert!(data.measure(shapes).has_evidence() && !data.is_set_aside(&s, shapes, now));
        assert!(!data.assignment_ready(&s, 0, now), "evidence isn't passing");
        assert_eq!(data.assignment_waits_on(&s, 0, now), [shapes, indexing]);
        let names: Vec<String> = library.queue(&s, now, None).iter().map(|q| title(data, q)).collect();
        assert_eq!(names, ["study Shapes 0", "Indexing"], "both still to learn, in order; no assignment");
    }

    #[test]
    fn a_video_step_is_named_by_its_source_note() {
        assert_eq!(youtube_id("https://www.youtube.com/watch?v=PaCmpygFfXo&t=765s"), Some("PaCmpygFfXo"));
        assert_eq!(youtube_id("https://youtu.be/PaCmpygFfXo?t=3"), Some("PaCmpygFfXo"));
        assert_eq!(youtube_id("https://youtu.be/x"), None);
        let (v, _) = course();
        write(
            &v,
            "Learning/Calculus/Research/Sources/Makemore Part 1 video.md",
            "---\ntype: source\n---\n# Makemore Part 1 video (pointer)\n\n**What:** the lecture, <https://www.youtube.com/watch?v=PaCmpygFfXo>.\n",
        );
        let path = "Learning/Calculus/Atoms/Skills/Shapes.md";
        let text = std::fs::read_to_string(v.join(path))
            .unwrap()
            .replace("https://youtu.be/x", "https://www.youtube.com/watch?v=PaCmpygFfXo&t=108s");
        write(&v, path, &text);
        let library = Library::scan(&v, NaiveDate::from_ymd_opt(2026, 11, 2).unwrap());
        let data = &library.lessons[0];
        let shapes = data.atom_named("Shapes").unwrap();
        assert_eq!(data.content_label(shapes, 0), "Watch Makemore Part 1 video · 01:48–32:17");
        assert_eq!(data.step_label(&Step::Study { skill: shapes, content: 0 }), "Watch Makemore Part 1 video · 01:48–32:17");
    }

    #[test]
    fn the_outline_closes_each_unit_with_its_assignment() {
        let (v, _) = course();
        // A third skill after the assignment's two, and a memory of Indexing.
        write(&v, "Learning/Calculus/Atoms/Skills/Limits.md", &new_note(Kind::Skill, "Limits", "Calculus", &["Indexing".into()], None));
        write(
            &v,
            "Learning/Calculus/Atoms/Memory/Index rule.md",
            &new_note(Kind::Memory, "Index rule", "Calculus", &["Indexing".into()], None),
        );
        let lesson = std::fs::read_to_string(v.join("Learning/Calculus/Calculus.md")).unwrap().replace(
            "sequence: [\"[[Shapes]]\", \"[[Indexing]]\"]",
            "sequence: [\"[[Shapes]]\", \"[[Indexing]]\", \"[[Index rule]]\", \"[[Limits]]\"]",
        );
        write(&v, "Learning/Calculus/Calculus.md", &lesson);
        let library = Library::scan(&v, NaiveDate::from_ymd_opt(2026, 11, 2).unwrap());
        let data = &library.lessons[0];
        let a = |n: &str| Entry::Atom(data.atom_named(n).unwrap());
        assert_eq!(data.outline(), vec![vec![a("Shapes"), a("Indexing"), a("Index rule"), Entry::Assignment(0)], vec![a("Limits")]]);
    }

    #[test]
    fn study_comes_first_then_the_check_then_the_assignment() {
        let (v, mut library) = course();
        let s = Scheduler::default();
        let now = at("2026-11-02T09:00:00Z");
        let names = |l: &Library| l.queue(&s, now, None).iter().map(|q| (title(&l.lessons[0], q), q.minutes)).collect::<Vec<_>>();
        assert_eq!(library.lessons[0].assignments.len(), 1);
        // The video first; Indexing (no content, no quiz) to learn; the assignment waits for its skills.
        assert_eq!(names(&library), [("study Shapes 0".to_owned(), 31), ("Indexing".to_owned(), 0)]);
        let data = &library.lessons[0];
        let step = data.next_step(&s, now).unwrap();
        assert_eq!(step, Step::Study { skill: data.atom_named("Shapes").unwrap(), content: 0 });
        assert_eq!(data.step_label(&step), "Watch https://youtu.be/x · 01:48–32:17");
        // Marked done: the explainer; its reading started: the skill is begun, its quiz next.
        let shapes = library.lessons[0].atom_named("Shapes").unwrap();
        let path = library.lessons[0].atoms[shapes].path.clone();
        let text = crate::atom::mark_studied(&std::fs::read_to_string(v.join(&path)).unwrap(), "https://youtu.be/x · 01:48–32:17").unwrap();
        write(&v, &path, &text);
        write(
            &v,
            "Learning/Calculus/Atoms/Quizzes/Quiz Shapes.md",
            &crate::test_atom::new_note(crate::test_atom::TestKind::Quiz, "Quiz Shapes", "Calculus", &[("Shapes".into(), None)], None),
        );
        library = Library::scan(&v, NaiveDate::from_ymd_opt(2026, 11, 2).unwrap());
        assert_eq!(names(&library)[0], ("study Shapes 1".to_owned(), 12));
        library.set_reading(|p| p == "Learning/Calculus/Content/Shapes.html");
        assert_eq!(names(&library)[0], ("Quiz Shapes".to_owned(), 2));
        // Both skills checked: the assignment is suggested; started, it is work in progress.
        for (name, skill) in [("Quiz Shapes", "Shapes"), ("Quiz Indexing", "Indexing")] {
            write(&v, &format!("Learning/Calculus/Atoms/Quizzes/{name}.md"), &quiz_note(name, skill, 3, 0, "2026-11-02T08:00:00Z"));
        }
        library = Library::scan(&v, NaiveDate::from_ymd_opt(2026, 11, 2).unwrap());
        for data in &mut library.lessons {
            for i in 0..data.atoms.len() {
                data.atoms[i].memory = s.review(&data.atoms[i].memory, Rating::Good, now - chrono::Duration::hours(1)).unwrap();
            }
        }
        let data = &library.lessons[0];
        assert!(data.assignment_ready(&s, 0, now));
        assert!(names(&library).contains(&("Rebuild".to_owned(), 60)));
        assert_eq!(data.next_step(&s, now), Some(Step::StartAssignment(0)));
        let started = crate::assignment::start(&std::fs::read_to_string(v.join(&data.assignments[0].path)).unwrap(), now).unwrap();
        library.lessons[0].assignments[0] = Assignment::parse(&data.assignments[0].path.clone(), &started).unwrap();
        let data = &library.lessons[0];
        let step = data.next_step(&s, now).unwrap();
        assert_eq!(data.step_label(&step), "Continue Rebuild · part 1 of 2");
        assert_eq!(library.queue(&s, now, None)[0].item, Item::Assignment(0), "work in progress first");
        // Handed in: waiting for the tutor's grades.
        let pass = crate::question::CheckRun { passed: true, status: String::new(), output: String::new() };
        let handed = crate::assignment::hand_in(&started, now, &[(1, pass.clone()), (2, pass)], None).unwrap();
        library.lessons[0].assignments[0] = Assignment::parse("Learning/Calculus/Atoms/Assignments/Rebuild.md", &handed).unwrap();
        let data = &library.lessons[0];
        assert!(!library.queue(&s, now, None).iter().any(|q| q.item == Item::Assignment(0)));
        assert_eq!(data.step_label(&Step::WaitingForGrades { tests: vec![], assignments: vec![0] }), "Waiting for the tutor's grades");
        let _ = std::fs::remove_dir_all(&v);
    }

    #[test]
    fn a_practice_comes_right_after_its_item_and_counts_nothing() {
        let (v, mut library) = course();
        let s = Scheduler::default();
        let now = at("2026-11-02T09:00:00Z");
        let names = |l: &Library| l.queue(&s, now, None).iter().map(|q| title(&l.lessons[0], q)).collect::<Vec<_>>();
        // A practice after the video (31 minutes of study), one question.
        let practice = crate::test_atom::new_note(
            crate::test_atom::TestKind::Practice,
            "Practice Shapes",
            "Calculus",
            &[("Shapes".into(), None)],
            Some("## Question 1\n\n- type: multiple-choice\n- time: 3m\n\nWhich?\n\n- [x] A\n- [ ] B\n"),
        )
        .replace("kind: practice\n", "kind: practice\nafter: \"https://youtu.be/x · 01:48–32:17\"\n");
        let practice_path = "Learning/Calculus/Atoms/Quizzes/Practice Shapes.md";
        write(&v, practice_path, &practice);
        library = Library::scan(&v, NaiveDate::from_ymd_opt(2026, 11, 2).unwrap());
        let data = &library.lessons[0];
        let shapes = data.atom_named("Shapes").unwrap();
        assert_eq!(data.practices_of(shapes), [(0, 0)]);
        assert!(data.tests_of(shapes).is_empty() && data.open_test_of(shapes).is_none(), "a practice isn't the skill's check");
        assert_eq!(names(&library)[0], "study Shapes 0", "not before its item");
        // The video done: the practice, then the explainer.
        let path = data.atoms[shapes].path.clone();
        let text = crate::atom::mark_studied(&std::fs::read_to_string(v.join(&path)).unwrap(), "https://youtu.be/x · 01:48–32:17").unwrap();
        write(&v, &path, &text);
        library = Library::scan(&v, NaiveDate::from_ymd_opt(2026, 11, 2).unwrap());
        let data = &library.lessons[0];
        assert_eq!(names(&library), ["Practice Shapes", "Indexing"]);
        let step = data.next_step(&s, now).unwrap();
        assert_eq!(step, Step::Practice { test: 0, minutes: 3 });
        assert_eq!(data.step_label(&step), "Practice Shapes · 3 min");
        // Missed: scored, no evidence, no review of the skill; its own schedule.
        let start = practice.len() - crate::props::body(&practice).len();
        let answered = crate::question::with_response(
            crate::props::body(&practice),
            0,
            &crate::question::Response::choice(1, false, 20, String::new()),
        )
        .unwrap();
        let text = format!("{}{answered}", &practice[..start]);
        let mut data = library.lessons[0].clone();
        data.tests[0] = TestAtom::parse(practice_path, &text).unwrap();
        let read = |p: &str| std::fs::read_to_string(v.join(p)).map_err(|e| e.to_string());
        let scored = match crate::grading::finish(&data, 0, &text, &s, now, now.naive_utc(), read).unwrap() {
            crate::grading::Finished::Scored(scored) => scored,
            other => panic!("{other:?}"),
        };
        let after = &scored.data;
        assert!(after.atoms[shapes].memory.is_new(), "no FSRS review for the skill");
        assert!(!after.measure(shapes).has_evidence(), "never mastery");
        assert_eq!(after.scheduled_practices(), [0]);
        assert!(after.tests[0].memory.due.is_some());
        assert!(
            scored.files.iter().all(|(p, _)| p == practice_path),
            "only the practice's note: {:?}",
            scored.files.iter().map(|(p, _)| p).collect::<Vec<_>>()
        );
        for (p, t) in &scored.files {
            write(&v, p, t);
        }
        library = Library::scan(&v, NaiveDate::from_ymd_opt(2026, 11, 2).unwrap());
        let data = &library.lessons[0];
        assert!(data.tests[0].memory.due.is_some() && data.practice_now(shapes).is_none());
        assert_eq!(names(&library)[0], "study Shapes 1", "on to the explainer");
        let _ = std::fs::remove_dir_all(&v);
    }

    #[test]
    fn minutes_fill_the_day_and_placed_skills_are_not_suggested() {
        let (v, mut library) = course();
        let s = Scheduler::default();
        let now = at("2026-11-02T09:00:00Z");
        // Twenty minutes a day: a re-check of ten questions (2 min each) fills it; the video waits.
        let indexing = library.lessons[0].atom_named("Indexing").unwrap();
        let questions = (1..=10)
            .map(|i| format!("## Q{i}\n\n- type: free-response\n\nWhy?\n\n### Answer\n\nx\n\n### Rubric\n\n- x (1)\n"))
            .collect::<Vec<_>>()
            .join("\n");
        let recheck = crate::test_atom::new_note(
            crate::test_atom::TestKind::Quiz,
            "Re-check Indexing",
            "Calculus",
            &[("Indexing".into(), None)],
            Some(&questions),
        )
        .replace("status: pending", "status: pending\nrecheck: true\ntargets: [\"paired indexing\"]");
        library.lessons[0].tests.push(TestAtom::parse("Learning/Calculus/Atoms/Quizzes/Re-check Indexing.md", &recheck).unwrap());
        library.lessons[0].atoms[indexing].memory = s.review(&library.lessons[0].atoms[indexing].memory, Rating::Again, now).unwrap();
        library.lessons[0].lesson.minutes_per_day = Some(20);
        let queue = library.queue(&s, now, None);
        assert_eq!(queue.iter().map(|q| (q.item, q.minutes)).collect::<Vec<_>>(), [(Item::Test(0), 20)], "{queue:?}");
        assert_eq!(library.lessons[0].next_step(&s, now), Some(Step::Recheck { test: 0, minutes: 20 }));
        assert_eq!(library.lessons[0].step_label(&Step::Recheck { test: 0, minutes: 20 }), "Re-check Indexing · 20 min");
        // A placement of 30 candidates asks only some, within its 20 minutes, and is taken, not re-checked.
        let candidates = (1..=30)
            .map(|i| {
                format!("## Q{i}\n\n- type: free-response\n- objective: [[Indexing]]\n\nWhy?\n\n### Answer\n\nx\n\n### Rubric\n\n- x (1)\n")
            })
            .collect::<Vec<_>>()
            .join("\n");
        let placement = TestAtom::parse(
            "Learning/Calculus/Atoms/Quizzes/Placement Calculus.md",
            &crate::test_atom::new_note(
                crate::test_atom::TestKind::Placement,
                "Placement Calculus",
                "Calculus",
                &[("Indexing".into(), None)],
                Some(&candidates),
            ),
        )
        .unwrap();
        assert_eq!(placement.minutes(), 20);
        let mut placing = library.lessons[0].clone();
        placing.tests = vec![placement];
        assert_eq!(placing.step_label(&Step::Recheck { test: 0, minutes: 20 }), "Take Placement Calculus · 20 min");
        // With an hour, the video starts after it.
        library.lessons[0].lesson.minutes_per_day = Some(60);
        assert_eq!(library.queue(&s, now, None).len(), 2);
        // Indexing (requires Shapes) answered right eight times: Shapes is placed, not suggested.
        let mut placed = library.clone();
        placed.lessons[0].lesson.minutes_per_day = None;
        placed.lessons[0].tests = vec![quiz("Quiz Indexing", "Indexing", 8, 0, "2026-11-01T08:00:00Z")];
        placed.lessons[0].refresh_measures();
        let data = &placed.lessons[0];
        let shapes = data.atom_named("Shapes").unwrap();
        let m = data.measure(shapes);
        assert!(data.is_placed(shapes) || data.is_passed(&s, shapes, now), "{m:?}");
        assert!(!placed.queue(&s, now, None).iter().any(|q| matches!(q.item, Item::Study { skill, .. } if skill == shapes)));
        let _ = std::fs::remove_dir_all(&v);
    }
}
