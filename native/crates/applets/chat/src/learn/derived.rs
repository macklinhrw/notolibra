//! What Learn's pages show that is worked out from the whole library: the
//! queue, a lesson's next step, its units, current unit and skill, its
//! progress and its memories' counts. Each is worked out once and kept
//! until the library may have changed, so a page drawn again for a hover,
//! a wheel turn or a scrollbar's fade doesn't work it out again.
//!
//! November 5, 2026 (Macklin: Learn's lesson pages "so laggy it is
//! unusable" with his Japanese course, 11,000 atoms): a course page drawn
//! once worked the queue out five times (Home, the rail, the memory counts
//! and the next step twice, which makes its own), the lesson list twice
//! more (every lesson's and each lesson's) and the map's bar once each
//! frame it moved: 340 ms a frame in the development build, and the lesson
//! list made every other page pay for the big course too. A queue is now
//! about 1 ms (`learn`'s test index), but the page is drawn again for
//! every hover.
//!
//! **Kept until:** a scan; anything notifying the pane (every change the
//! pane makes to the library or the scheduler, a review recorded, marks,
//! settings, a test's answers, is followed by a notify, which is what draws
//! it: `observe_self` counts them in [`Derived::revision`]); the day's
//! reviews done changing; the Cards tab's writes; and the minute, for what
//! comes due. A hover and an animation frame don't notify; the course
//! page's scroll does, at each wheel turn ([`Derived::notified`] knows it
//! by the turn and the offset), and so does a scrollbar, so the page's is
//! a view of its own (`course_rows::PageScrollbar`).

use super::pane::LearnPane;
use chrono::Utc;
use gpui_kit::{Pixels, Point};
use learn::library::{MemorySummary, Progress, Queued, Step, UnitSummary};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// When the kept data was worked out: scans, notifies, the day's reviews
/// done, the Cards tab's writes, the minute.
type Key = (u64, u64, u32, u64, i64);

#[derive(Default)]
pub struct Derived {
    /// Notifies of the pane so far (`observe_self`), but the course page's
    /// scroll's.
    pub revision: Cell<u64>,
    /// A wheel turn over the pane since the last frame (the pane's root
    /// listens, `render.rs`; cleared at the next frame).
    pub wheel: Rc<Cell<bool>>,
    /// The course page's scroll offset at the last notify.
    scrolled: Cell<Point<Pixels>>,
    kept: RefCell<Kept>,
}

impl Derived {
    /// The pane was notified, the course page scrolled to `offset`. A
    /// scrolling element notifies the view it is in at every wheel turn
    /// (gpui-fast's `div.rs`), and each turn worked everything out again
    /// and built every row of the page again: a notify that comes with a
    /// wheel turn and the course page's scroll moved is that scroll, and
    /// changes nothing kept. Any other notify does, even right after a turn
    /// (the offset hasn't moved since), or after the page clamped its
    /// scroll to a shorter tab (no wheel turn).
    pub fn notified(&self, offset: Point<Pixels>) {
        let scrolled = self.wheel.get() && offset != self.scrolled.get();
        self.scrolled.set(offset);
        if !scrolled {
            self.revision.set(self.revision.get() + 1);
        }
    }
}

#[derive(Default)]
struct Kept {
    key: Option<Key>,
    /// The queue over every lesson.
    all: Option<Rc<Vec<Queued>>>,
    lessons: HashMap<usize, Lesson>,
}

/// One lesson's.
#[derive(Default, Clone)]
struct Lesson {
    queue: Option<Rc<Vec<Queued>>>,
    next_step: Option<Option<Step>>,
    progress: Option<Progress>,
    units: Option<Rc<Vec<UnitSummary>>>,
    current_unit: Option<Option<usize>>,
    current_skill: Option<Option<usize>>,
    summary: Option<Rc<MemorySummary>>,
    /// Each unit's rows on the course page, by unit.
    unit_rows: HashMap<usize, Rc<UnitRows>>,
}

/// A unit's rows (`course_rows::CourseRow`) and what its header counts.
#[derive(Default)]
pub struct UnitRows {
    pub rows: Vec<super::course_rows::CourseRow>,
    /// Memories that aren't cards, and cards.
    pub memories: usize,
    pub cards: usize,
}

impl LearnPane {
    fn derived_key(&self) -> Key {
        let done: u32 = self.library.lessons.iter().map(|l| l.done_today.0 + l.done_today.1).sum();
        (self.scans, self.derived.revision.get(), done, self.cards.generation, Utc::now().timestamp() / 60)
    }

    /// The kept data, emptied first when the key changed.
    fn kept(&self) -> std::cell::RefMut<'_, Kept> {
        let key = self.derived_key();
        let mut kept = self.derived.kept.borrow_mut();
        if kept.key != Some(key) {
            *kept = Kept { key: Some(key), ..Kept::default() };
        }
        kept
    }

    /// Lesson `li`'s kept value `get`, else `make`'s, kept with `set`.
    /// `make` runs with nothing borrowed, so it may ask for others.
    fn lesson_derived<T: Clone>(
        &self,
        li: usize,
        get: impl Fn(&Lesson) -> Option<T>,
        make: impl FnOnce() -> T,
        set: impl FnOnce(&mut Lesson, T),
    ) -> T {
        if let Some(value) = self.kept().lessons.get(&li).and_then(&get) {
            return value;
        }
        let value = make();
        set(self.kept().lessons.entry(li).or_default(), value.clone());
        value
    }

    /// Today's queue (`Library::queue`), over every lesson or just `only`.
    pub(super) fn queue_of(&self, only: Option<usize>) -> Rc<Vec<Queued>> {
        let make = || Rc::new(self.library.queue(&self.scheduler, Utc::now(), only));
        match only {
            Some(li) => self.lesson_derived(li, |l| l.queue.clone(), make, |l, q| l.queue = Some(q)),
            None => {
                if let Some(all) = self.kept().all.clone() {
                    return all;
                }
                let all = make();
                self.kept().all = Some(all.clone());
                all
            }
        }
    }

    /// Lesson `li`'s one next step (`LessonData::next_step`).
    pub(super) fn next_step_of(&self, li: usize) -> Option<Step> {
        self.lesson_derived(
            li,
            |l| l.next_step.clone(),
            || self.library.lessons[li].next_step(&self.scheduler, Utc::now()),
            |l, s| l.next_step = Some(s),
        )
    }

    /// Lesson `li`'s atoms mastered and begun (`LessonData::progress`).
    pub(super) fn progress_of(&self, li: usize) -> Progress {
        self.lesson_derived(
            li,
            |l| l.progress.clone(),
            || self.library.lessons[li].progress(&self.scheduler, Utc::now()),
            |l, p| l.progress = Some(p),
        )
    }

    /// Lesson `li`'s units (`LessonData::units`).
    pub(super) fn units_of(&self, li: usize) -> Rc<Vec<UnitSummary>> {
        self.lesson_derived(
            li,
            |l| l.units.clone(),
            || Rc::new(self.library.lessons[li].units(&self.scheduler, Utc::now())),
            |l, u| l.units = Some(u),
        )
    }

    /// The unit lesson `li` is on (`LessonData::current_unit`).
    pub(super) fn current_unit_of(&self, li: usize) -> Option<usize> {
        self.lesson_derived(
            li,
            |l| l.current_unit,
            || {
                let units = self.units_of(li);
                self.library.lessons[li].current_unit(&units, &self.scheduler, Utc::now())
            },
            |l, u| l.current_unit = Some(u),
        )
    }

    /// The skill lesson `li` is on (`LessonData::current_skill`).
    pub(super) fn current_skill_of(&self, li: usize) -> Option<usize> {
        self.lesson_derived(
            li,
            |l| l.current_skill,
            || self.library.lessons[li].current_skill(&self.scheduler, Utc::now()),
            |l, s| l.current_skill = Some(s),
        )
    }

    /// Unit `u`'s rows of lesson `li` (`make`'s, kept).
    pub(super) fn unit_rows_of(&self, li: usize, u: usize, make: impl FnOnce() -> UnitRows) -> Rc<UnitRows> {
        if let Some(rows) = self.kept().lessons.get(&li).and_then(|l| l.unit_rows.get(&u).cloned()) {
            return rows;
        }
        let rows = Rc::new(make());
        self.kept().lessons.entry(li).or_default().unit_rows.insert(u, rows.clone());
        rows
    }

    /// Lesson `li`'s memories at a glance (`LessonData::memory_summary`).
    pub(super) fn memory_summary_of(&self, li: usize) -> Rc<MemorySummary> {
        self.lesson_derived(
            li,
            |l| l.summary.clone(),
            || Rc::new(self.library.lessons[li].memory_summary(&self.scheduler, Utc::now())),
            |l, s| l.summary = Some(s),
        )
    }
}
