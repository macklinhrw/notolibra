//! Measuring a skill (docs/learn-course-design.md, section 3; designed
//! November 2, 2026): a skill's **proficiency** is the chance the learner
//! answers a fresh question at the skill's Bloom level right, unaided,
//! apart from slips. Every answer, rubric criterion and piece of evidence
//! from conversation is evidence about it, and the estimate is a
//! probability distribution, not a score. It replaces "the last test's
//! score" (October 30, 2026) and the question counts (`MIN_EVIDENCE`,
//! `PASS_SCORE`, `PASS_EVIDENCE`), which Macklin found let luck through: "if
//! I got two lucky guesses the two proofs of my mastery were both 100%".
//!
//! The model is knowledge space theory's response model reduced to one
//! skill, and `scripts/learn/mastery_model.py` states it in a few lines;
//! this module reproduces its numbers (the tests carry its tables).
//!
//! - **A piece of evidence** ([`Evidence`]) has a grade (0 to 1), a guess
//!   rate *c* (multiple choice with *k* options 1/*k*, else 0, and 0 for "I
//!   don't know"), a slip rate *s* ([`SLIP_CHOICE`], [`SLIP_WRITTEN`]) and a
//!   right and a wrong weight. A learner with proficiency *p* is right with
//!   chance *q* = *c* + (1 − *c* − *s*)·*p*; the grade's right part and wrong
//!   part update the distribution by their weights.
//! - **Weights** ([`weights`]): difficulty *d* gives *d*/3 right and
//!   (6 − *d*)/3 wrong; assistance multiplies them ([`Assist::weight`]:
//!   unaided 1, hinted 0.5, post-explanation 0), and so does the answer's
//!   state ([`State::weight`]: `lucky` 0).
//! - **Testlets** ([`testlet_scale`]): items graded from one piece of work
//!   (an assignment attempt's criteria on one skill, a test's questions
//!   sharing a `group:`) count together for at most [`TESTLET_CAP`]
//!   item-equivalents, scaled evenly so the share met is kept.
//! - **The estimate** ([`estimate`]): a uniform prior on a grid of
//!   [`GRID_POINTS`] points; the estimate is the posterior's mean, the low
//!   end its [`LOW_PERCENTILE`] and the high end its [`HIGH_PERCENTILE`].
//! - **The full measure** ([`Measure::of`]): occasions newest first, up to
//!   [`FULL_MEASURE`] item-equivalents (a piece's size is the larger of its
//!   weights); the occasion that crosses it counts at the fraction that
//!   fits, and anything older is history.
//! - **Bars** ([`Measure`]): passed when the low end is at [`PASS_BAR`] or
//!   more; mastered at the lesson's threshold (with FSRS stability, in
//!   `library`); "needs more evidence" while the low end is under the
//!   threshold and the high end at or over it; decided "not yet" when the
//!   high end is under the pass bar; **placed** when more than
//!   [`PLACED_SHARE`] of the measure is inferred credit and the estimate
//!   is at the pass bar or more, but it isn't passed.
//!
//! What counts as evidence, and inferred credit down the graph, are
//! gathered from the notes by `crate::history`.

use chrono::{DateTime, Utc};

/// The grid the posterior is computed on: exact enough, and fast.
pub const GRID_POINTS: usize = 2001;
/// The low end: the learner is 80% likely to be above it.
pub const LOW_PERCENTILE: f64 = 0.2;
/// The high end.
pub const HIGH_PERCENTILE: f64 = 0.8;
/// Item-equivalents the estimate is taken from, newest first. 10 couldn't
/// tell a learner at 70% from one at 90% (the research note, November 2).
pub const FULL_MEASURE: f64 = 15.;
/// Passed (the suggestions move on): the low end at this or more.
pub const PASS_BAR: f32 = 0.6;
/// Written answers, code and rubric criteria: even a learner who has the
/// skill misses this share (principle 9, Doble et al. 2019).
pub const SLIP_WRITTEN: f64 = 0.1;
/// Multiple choice's slip rate.
pub const SLIP_CHOICE: f64 = 0.05;
/// The most item-equivalents one piece of work gives one skill: an
/// assignment attempt's criteria, or a test's questions on one stimulus
/// (`group:`), aren't independent (Wainer & Kiely 1987).
pub const TESTLET_CAP: f64 = 3.;
/// The cap's name in the design's tables.
pub const ASSIGNMENT_CAP: f64 = TESTLET_CAP;
/// Inferred credit's weight per level down the graph: half, then a quarter.
pub const INFERRED_STEP: f64 = 0.5;
/// How many levels of `requires` a success credits.
pub const INFERRED_LEVELS: usize = 2;
/// A skill is placed when more than this share of its measure is inferred.
pub const PLACED_SHARE: f32 = 0.5;
/// Bars are compared with this much slack, as floating point needs.
const EPSILON: f32 = 1e-4;

/// How much help an answer had (`assist:` in an attempt, `assistance` in
/// an evidence entry).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Assist {
    #[default]
    Unaided,
    /// Hints, an analogy, a smaller subproblem, a partial model.
    Hinted,
    /// A worked solution seen, or a revision after feedback: it proves
    /// nothing about doing it alone.
    PostExplanation,
}

impl Assist {
    pub const ALL: [Assist; 3] = [Assist::Unaided, Assist::Hinted, Assist::PostExplanation];

    pub fn id(self) -> &'static str {
        match self {
            Assist::Unaided => "unaided",
            Assist::Hinted => "hinted",
            Assist::PostExplanation => "post-explanation",
        }
    }

    pub fn parse(text: &str) -> Option<Assist> {
        let text = text.trim().to_lowercase().replace(['_', ' '], "-");
        Assist::ALL.into_iter().find(|a| a.id() == text)
    }

    /// What it multiplies an answer's weights by.
    pub fn weight(self) -> f64 {
        match self {
            Assist::Unaided => 1.,
            Assist::Hinted => 0.5,
            Assist::PostExplanation => 0.,
        }
    }
}

/// An answer's state, as the tutor diagnoses it (quizzes and rubric
/// criteria alike).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    Sound,
    /// Right, with thoughts showing a guess: counts for nothing.
    Lucky,
    /// Partly right, graded so.
    Slip,
    Misconception,
    /// A missing prerequisite, named with `gap: [[…]]`.
    Gap,
    Confused,
}

impl State {
    pub const ALL: [State; 6] = [State::Sound, State::Lucky, State::Slip, State::Misconception, State::Gap, State::Confused];

    pub fn id(self) -> &'static str {
        match self {
            State::Sound => "sound",
            State::Lucky => "lucky",
            State::Slip => "slip",
            State::Misconception => "misconception",
            State::Gap => "gap",
            State::Confused => "confused",
        }
    }

    pub fn parse(text: &str) -> Option<State> {
        let text = text.trim().to_lowercase();
        State::ALL.into_iter().find(|s| s.id() == text)
    }

    /// What it multiplies an answer's weights by: a lucky answer proves nothing.
    pub fn weight(self) -> f64 {
        if self == State::Lucky { 0. } else { 1. }
    }
}

/// An answer's right and wrong weights at difficulty `d` (1 to 5): right on
/// a hard question proves more, wrong on a hard one less.
pub fn weights(difficulty: u8) -> (f64, f64) {
    let d = f64::from(difficulty.clamp(1, 5));
    (d / 3., (6. - d) / 3.)
}

/// The guess rate of a multiple-choice question with `options` options.
pub fn guess_rate(options: usize) -> f64 {
    if options == 0 { 0. } else { 1. / options as f64 }
}

/// What a testlet's items are scaled by: together they count for at most
/// [`TESTLET_CAP`] item-equivalents, `sizes` being each item's size.
pub fn testlet_scale(sizes: impl IntoIterator<Item = f64>) -> f64 {
    let total: f64 = sizes.into_iter().sum();
    if total > TESTLET_CAP { TESTLET_CAP / total } else { 1. }
}

/// One piece of evidence on one skill.
#[derive(Clone, Debug, PartialEq)]
pub struct Evidence {
    /// The skill it is about, by name.
    pub skill: String,
    /// 0 to 1: its right part and its wrong part.
    pub grade: f64,
    pub guess: f64,
    pub slip: f64,
    /// The right part's weight and the wrong part's (difficulty, testlet,
    /// assistance, state and inference all multiplied in).
    pub right: f64,
    pub wrong: f64,
    /// When it was given (its occasion's time).
    pub when: Option<DateTime<Utc>>,
    /// Its occasion: an index into `history::Record::occasions`.
    pub occasion: usize,
    /// On the skill itself (`true`), or credit inferred from a harder
    /// skill's success (`false`).
    pub direct: bool,
    /// Where it came from, for the skill's history: `Question 3`,
    /// `criterion 2`, `via [[Harder skill]]`, `gap in Question 2`.
    pub from: String,
    pub assist: Assist,
    pub state: Option<State>,
}

impl Evidence {
    /// A plain answer: `grade`, guess and slip rates, difficulty 3, times
    /// `weight`. The evidence's other fields are empty.
    pub fn answer(skill: &str, grade: f64, guess: f64, slip: f64, weight: f64) -> Evidence {
        Evidence {
            skill: skill.to_owned(),
            grade: grade.clamp(0., 1.),
            guess,
            slip,
            right: weight,
            wrong: weight,
            when: None,
            occasion: 0,
            direct: true,
            from: String::new(),
            assist: Assist::Unaided,
            state: None,
        }
    }

    /// Its size in item-equivalents: the larger of its weights.
    pub fn size(&self) -> f64 {
        self.right.max(self.wrong)
    }

    /// The same evidence with both weights times `factor`.
    pub fn scaled(&self, factor: f64) -> Evidence {
        Evidence { right: self.right * factor, wrong: self.wrong * factor, ..self.clone() }
    }
}

/// A distribution's summary.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Estimate {
    pub mean: f64,
    pub low: f64,
    pub high: f64,
}

/// The posterior from a uniform prior after `evidence`: its mean, low end
/// and high end.
pub fn estimate<'a>(evidence: impl IntoIterator<Item = &'a Evidence>) -> Estimate {
    // Pieces with the same guess and slip rates add up: Σ g·r times log q,
    // Σ (1 − g)·w times log (1 − q).
    let mut terms: Vec<(f64, f64, f64, f64)> = Vec::new();
    for e in evidence {
        let (r, w) = (e.grade * e.right, (1. - e.grade) * e.wrong);
        if r == 0. && w == 0. {
            continue;
        }
        match terms.iter_mut().find(|t| t.0 == e.guess && t.1 == e.slip) {
            Some(t) => {
                t.2 += r;
                t.3 += w;
            }
            None => terms.push((e.guess, e.slip, r, w)),
        }
    }
    let step = 1. / (GRID_POINTS - 1) as f64;
    let mut log_p = vec![0f64; GRID_POINTS];
    for &(c, s, r, w) in &terms {
        for (i, lp) in log_p.iter_mut().enumerate() {
            let q = (c + (1. - c - s) * (i as f64 * step)).clamp(1e-12, 1. - 1e-12);
            *lp += r * q.ln() + w * (1. - q).ln();
        }
    }
    let top = log_p.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let p: Vec<f64> = log_p.iter().map(|lp| (lp - top).exp()).collect();
    let total: f64 = p.iter().sum();
    let (mut mean, mut cumulative) = (0., 0.);
    let (mut low, mut high) = (None, None);
    for (i, value) in p.iter().enumerate() {
        let x = i as f64 * step;
        let share = value / total;
        mean += x * share;
        cumulative += share;
        // The first grid point whose cumulative share reaches the percentile
        // (NumPy's `searchsorted`, as the reference script does).
        if low.is_none() && cumulative >= LOW_PERCENTILE {
            low = Some(x);
        }
        if high.is_none() && cumulative >= HIGH_PERCENTILE {
            high = Some(x);
        }
    }
    Estimate { mean, low: low.unwrap_or(1.), high: high.unwrap_or(1.) }
}

/// One occasion's part in a skill's measure.
#[derive(Clone, Debug, PartialEq)]
pub struct Counted {
    /// The occasion (`history::Record::occasions`).
    pub occasion: usize,
    /// Its item-equivalents on the skill.
    pub items: f32,
    /// The share of it the full measure includes: 1, a fraction for the
    /// occasion that crosses it, 0 for history.
    pub fraction: f32,
}

/// A skill's measure now: the newest full measure of its evidence.
#[derive(Clone, Debug, PartialEq)]
pub struct Measure {
    /// The posterior's mean, low end and high end.
    pub estimate: f32,
    pub low: f32,
    pub high: f32,
    /// Item-equivalents in the measure, and how many of them are inferred.
    pub items: f32,
    pub inferred: f32,
    /// Every occasion with evidence on the skill, newest first, with what
    /// the measure takes from it.
    pub occasions: Vec<Counted>,
    /// The newest occasion with direct evidence failed it (its grade under
    /// a half): placement credit no longer stands.
    pub direct_failed: bool,
    /// When the newest direct evidence was given.
    pub newest_direct: Option<DateTime<Utc>>,
}

impl Default for Measure {
    fn default() -> Self {
        Measure::none()
    }
}

impl Measure {
    /// No evidence: the uniform prior. Worked out once: the scan gives one
    /// to every memory, and 30,000 of them took 300 ms (November 5, 2026).
    pub fn none() -> Measure {
        static NONE: std::sync::OnceLock<Measure> = std::sync::OnceLock::new();
        NONE.get_or_init(|| {
            let prior = estimate(std::iter::empty());
            Measure {
                estimate: prior.mean as f32,
                low: prior.low as f32,
                high: prior.high as f32,
                items: 0.,
                inferred: 0.,
                occasions: Vec::new(),
                direct_failed: false,
                newest_direct: None,
            }
        })
        .clone()
    }

    /// The measure from `occasions`, newest first, each its pieces on the
    /// skill: the newest up to [`FULL_MEASURE`].
    pub fn of(occasions: &[(usize, Vec<&Evidence>)]) -> Measure {
        let mut kept: Vec<Evidence> = Vec::new();
        let mut counted = Vec::new();
        let (mut total, mut inferred) = (0f64, 0f64);
        let mut direct_failed = None;
        let newest_direct = occasions.iter().flat_map(|(_, pieces)| pieces.iter()).filter(|e| e.direct).filter_map(|e| e.when).max();
        for (occasion, pieces) in occasions {
            let size: f64 = pieces.iter().map(|e| e.size()).sum();
            let fraction = if size > 0. { ((FULL_MEASURE - total) / size).clamp(0., 1.) } else { 1. };
            if direct_failed.is_none() && pieces.iter().any(|e| e.direct && e.size() > 0.) {
                direct_failed = Some(weighted_grade(pieces.iter().copied().filter(|e| e.direct)).is_some_and(|g| g < 0.5));
            }
            counted.push(Counted { occasion: *occasion, items: size as f32, fraction: fraction as f32 });
            if fraction <= 0. {
                continue;
            }
            for e in pieces {
                kept.push(e.scaled(fraction));
                if !e.direct {
                    inferred += e.size() * fraction;
                }
            }
            total += size * fraction;
        }
        if kept.is_empty() {
            return Measure { occasions: counted, newest_direct, ..Measure::none() };
        }
        let e = estimate(&kept);
        Measure {
            estimate: e.mean as f32,
            low: e.low as f32,
            high: e.high as f32,
            items: total as f32,
            inferred: inferred as f32,
            occasions: counted,
            direct_failed: direct_failed.unwrap_or(false),
            newest_direct,
        }
    }

    /// Any evidence at all in the measure.
    pub fn has_evidence(&self) -> bool {
        self.items > 0.
    }

    /// Passed: the low end at [`PASS_BAR`] or more.
    pub fn passed(&self) -> bool {
        self.has_evidence() && self.low >= PASS_BAR - EPSILON
    }

    /// The low end at `threshold` or more (mastered also needs it held).
    pub fn reaches(&self, threshold: f32) -> bool {
        self.has_evidence() && self.low >= threshold - EPSILON
    }

    /// The answers so far can't tell: the low end under `threshold`, the
    /// high end at or over it.
    pub fn needs_more_evidence(&self, threshold: f32) -> bool {
        self.has_evidence() && self.low < threshold - EPSILON && self.high >= threshold - EPSILON
    }

    /// Decided "not yet" (for placement): the high end under the pass bar.
    /// One wrong written answer leaves it at 0.605, so it takes two, or a
    /// diagnosed gap.
    pub fn not_yet(&self) -> bool {
        self.has_evidence() && self.high < PASS_BAR - EPSILON
    }

    /// Placed: resting mostly on credit inferred through harder skills,
    /// with an estimate at the pass bar or more, not passed, and no newer
    /// direct evidence that failed.
    pub fn placed(&self) -> bool {
        self.has_evidence()
            && self.inferred > self.items * PLACED_SHARE
            && self.estimate >= PASS_BAR - EPSILON
            && !self.passed()
            && !self.direct_failed
    }
}

/// The evidence-weighted grade of `pieces`: Σ grade·size / Σ size.
pub fn weighted_grade<'a>(pieces: impl IntoIterator<Item = &'a Evidence>) -> Option<f64> {
    let (mut right, mut total) = (0., 0.);
    for e in pieces {
        right += e.grade * e.size();
        total += e.size();
    }
    (total > 0.).then(|| right / total)
}

#[cfg(test)]
mod tests {
    //! The reference script's tables (`scripts/learn/mastery_model.py`,
    //! printed November 2, 2026), within 0.005.
    use super::*;

    const MASTERY_BAR: f32 = 0.8;

    fn written(n: usize, grade: f64, weight: f64) -> Vec<Evidence> {
        vec![Evidence::answer("S", grade, 0., SLIP_WRITTEN, weight); n]
    }

    fn right(n: usize) -> Vec<Evidence> {
        written(n, 1., 1.)
    }

    fn wrong(n: usize) -> Vec<Evidence> {
        written(n, 0., 1.)
    }

    fn choice(n: usize) -> Vec<Evidence> {
        vec![Evidence::answer("S", 1., guess_rate(4), SLIP_CHOICE, 1.); n]
    }

    /// An attempt's criteria on one skill, as a testlet.
    fn assignment(met: usize, missed: usize) -> Vec<Evidence> {
        let scale = testlet_scale(std::iter::repeat_n(1., met + missed));
        [written(met, 1., scale), written(missed, 0., scale)].concat()
    }

    /// The measure of `occasions`, oldest first, as the script lists them.
    fn measure(occasions: &[Vec<Evidence>]) -> Measure {
        let listed: Vec<(usize, Vec<&Evidence>)> = occasions.iter().enumerate().rev().map(|(i, o)| (i, o.iter().collect())).collect();
        Measure::of(&listed)
    }

    fn close(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() <= 0.005
    }

    fn binomial(n: usize, k: usize) -> f64 {
        (0..k).fold(1., |acc, i| acc * (n - i) as f64 / (i + 1) as f64)
    }

    /// The chance `n` written answers from a learner right at `rate` reach `bar`.
    fn judged(rate: f64, n: usize, bar: f32) -> f64 {
        (0..=n)
            .filter(|&k| estimate(&[right(k), wrong(n - k)].concat()).low as f32 >= bar)
            .map(|k| binomial(n, k) * rate.powi(k as i32) * (1. - rate).powi((n - k) as i32))
            .sum()
    }

    fn needed(n: usize, bar: f32) -> Option<usize> {
        (0..=n).find(|&k| estimate(&[right(k), wrong(n - k)].concat()).low as f32 >= bar)
    }

    #[test]
    fn the_bars_error_rates() {
        let table = [
            (0.6, 0.0271, 0.4032),
            (0.7, 0.1268, 0.7216),
            (0.8, 0.3980, 0.9389),
            (0.85, 0.6042, 0.9832),
            (0.9, 0.8159, 0.9978),
            (0.95, 0.9638, 0.9999),
        ];
        for (rate, mastered, passed) in table {
            let (m, p) = (judged(rate, 15, MASTERY_BAR), judged(rate, 15, PASS_BAR));
            assert!(close(m, mastered) && close(p, passed), "{rate}: {m:.3} {p:.3}");
        }
    }

    #[test]
    fn right_answers_needed() {
        let table = [
            (3, None, Some(3)),
            (5, None, Some(4)),
            (7, Some(7), Some(6)),
            (10, Some(10), Some(7)),
            (12, Some(11), Some(9)),
            (15, Some(13), Some(10)),
        ];
        for (n, mastered, passed) in table {
            assert_eq!((needed(n, MASTERY_BAR), needed(n, PASS_BAR)), (mastered, passed), "n = {n}");
        }
    }

    #[test]
    fn the_worked_cases() {
        let failed_quiz = [right(2), wrong(3)].concat();
        let clean = || right(4);
        let cases: Vec<(&str, Vec<Vec<Evidence>>, f64, f64, bool, bool)> = vec![
            ("two multiple-choice right", vec![choice(2)], 0.67, 0.456, false, false),
            ("four multiple-choice right", vec![choice(4)], 0.78, 0.628, true, false),
            ("two written right", vec![right(2)], 0.75, 0.585, false, false),
            ("an assignment, four criteria met", vec![assignment(4, 0)], 0.80, 0.669, true, false),
            ("then three written right", vec![assignment(4, 0), right(3)], 0.88, 0.795, true, false),
            ("then its redo", vec![assignment(4, 0), assignment(4, 0)], 0.88, 0.795, true, false),
            ("assignment, redo, clean re-check", vec![assignment(4, 0), assignment(4, 0), clean()], 0.92, 0.864, true, true),
            ("nine of ten written", vec![[right(9), wrong(1)].concat()], 0.88, 0.798, true, false),
            ("a failed quiz, a clean re-check", vec![failed_quiz.clone(), clean()], 0.70, 0.572, false, false),
            ("a failed quiz, an assignment of six", vec![failed_quiz.clone(), assignment(6, 0)], 0.66, 0.522, false, false),
            ("a failed quiz, the assignment, a re-check", vec![failed_quiz.clone(), assignment(6, 0), clean()], 0.79, 0.681, true, false),
            ("a failed quiz, three re-checks", vec![failed_quiz.clone(), clean(), clean(), clean()], 0.89, 0.826, true, true),
            ("a long clean record, one wrong", vec![clean(), clean(), clean(), clean(), wrong(1)], 0.92, 0.867, true, true),
            (
                "a long clean record, two wrong of four",
                vec![clean(), clean(), clean(), clean(), [right(2), wrong(2)].concat()],
                0.88,
                0.815,
                true,
                true,
            ),
        ];
        for (name, occasions, mean, low, passed, mastered) in cases {
            let m = measure(&occasions);
            assert!(close(f64::from(m.estimate), mean) && close(f64::from(m.low), low), "{name}: {} {}", m.estimate, m.low);
            assert_eq!((m.passed(), m.reaches(MASTERY_BAR)), (passed, mastered), "{name}");
        }
    }

    #[test]
    fn placement_credit() {
        // The script prints these to two places; these are its unrounded values.
        let table = [
            (2, 0.6668, 0.4475, 0.6002, 0.342),
            (4, 0.7502, 0.585, 0.6668, 0.4475),
            (6, 0.8002, 0.669, 0.7145, 0.5255),
            (8, 0.8335, 0.725, 0.7502, 0.585),
        ];
        for (k, half_mean, half_low, quarter_mean, quarter_low) in table {
            let half = estimate(&written(k, 1., 0.5));
            let quarter = estimate(&written(k, 1., 0.25));
            assert!(close(half.mean, half_mean) && close(half.low, half_low), "{k}: {half:?}");
            assert!(close(quarter.mean, quarter_mean) && close(quarter.low, quarter_low), "{k}: {quarter:?}");
        }
    }

    #[test]
    fn weights_and_rates() {
        assert_eq!(weights(3), (1., 1.));
        let (r, w) = weights(5);
        assert!((r - 5. / 3.).abs() < 1e-12 && (w - 1. / 3.).abs() < 1e-12);
        assert_eq!(Assist::Hinted.weight(), 0.5);
        assert_eq!(Assist::PostExplanation.weight(), 0.);
        assert_eq!(State::Lucky.weight(), 0.);
        assert_eq!(State::Slip.weight(), 1.);
        assert_eq!(guess_rate(4), 0.25);
        assert_eq!(Assist::parse("post explanation"), Some(Assist::PostExplanation));
        assert!(Assist::Hinted > Assist::Unaided, "the most help any part had is the max");
        // Four criteria count as three; two count as two.
        assert_eq!(testlet_scale([1.; 4]), 0.75);
        assert_eq!(testlet_scale([1.; 2]), 1.);
        // Six criteria, two missed: two right and one wrong's worth.
        let six = assignment(4, 2);
        let met: f64 = six.iter().filter(|e| e.grade == 1.).map(Evidence::size).sum();
        let missed: f64 = six.iter().filter(|e| e.grade == 0.).map(Evidence::size).sum();
        assert!((met - 2.).abs() < 1e-12 && (missed - 1.).abs() < 1e-12);
    }

    #[test]
    fn the_full_measure_takes_the_newest_fifteen() {
        // An old failure of ten, then fifteen right: the failure is history.
        let m = measure(&[wrong(10), right(15)]);
        assert_eq!(m.occasions.iter().map(|c| c.fraction).collect::<Vec<_>>(), [1., 0.]);
        assert!(m.reaches(0.8) && (m.items - 15.).abs() < 1e-6);
        // Ten right, then ten wrong: half the older occasion counts.
        let m = measure(&[right(10), wrong(10)]);
        assert_eq!(m.occasions.iter().map(|c| c.fraction).collect::<Vec<_>>(), [1., 0.5]);
        assert!(m.not_yet());
        // Nothing yet: the prior, nothing passed or decided.
        let none = Measure::none();
        assert!((none.estimate - 0.5).abs() < 1e-6 && !none.passed() && !none.not_yet() && !none.needs_more_evidence(0.8));
        // One wrong written answer leaves the high end just over the bar.
        let one = measure(&[wrong(1)]);
        assert!(!one.not_yet() && (one.high - 0.605).abs() < 0.006, "{one:?}");
        assert!(measure(&[wrong(2)]).not_yet());
        // Two right written answers: needs more evidence for a 0.8 bar.
        assert!(measure(&[right(2)]).needs_more_evidence(0.8));
    }

    #[test]
    fn lucky_and_i_dont_know() {
        // A lucky answer proves nothing: the prior.
        let lucky = Evidence { state: Some(State::Lucky), ..Evidence::answer("S", 1., 0.25, SLIP_CHOICE, State::Lucky.weight()) };
        let m = measure(&[vec![lucky]]);
        assert!(!m.has_evidence() && (m.estimate - 0.5).abs() < 1e-6);
        // "I don't know" is a wrong answer with no guess rate: it costs what
        // a wrong guess would, without the guess's dilution.
        let dont_know = estimate(&[Evidence::answer("S", 0., 0., SLIP_CHOICE, 1.)]);
        let wrong_guess = estimate(&[Evidence::answer("S", 0., 0.25, SLIP_CHOICE, 1.)]);
        assert!(dont_know.mean < 0.5 && wrong_guess.mean < 0.5);
    }

    #[test]
    fn placed_rests_on_inferred_credit() {
        let credit = |n: usize| vec![Evidence { direct: false, ..Evidence::answer("S", 1., 0., SLIP_WRITTEN, 0.5) }; n];
        let m = measure(&[credit(2)]);
        assert!(m.placed() && !m.passed(), "{m:?}");
        // Six right answers above pass it.
        assert!(measure(&[credit(6)]).passed() && !measure(&[credit(6)]).placed());
        // Direct evidence that fails ends the placement.
        assert!(!measure(&[credit(4), wrong(1)]).placed());
        // A direct success keeps it while credit is most of the measure.
        assert!(measure(&[credit(4), right(1)]).inferred > 0.);
    }
}
