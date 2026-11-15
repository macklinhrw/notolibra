//! The Japanese pack's `stroke` review (docs/learn-language-courses.md →
//! Review kinds and packs): the card's front above, then the learner draws
//! the character in a box, stroke by stroke (a word's characters in turn).
//! Each stroke is checked against the next one (`pack_japanese::stroke`:
//! shape, direction, order, length): a right one snaps to its outline, so it
//! looks like the font; a wrong one shakes, red, and goes, with what was
//! wrong said under the box; after two misses on a stroke it is shown as a
//! hint. Give up writes the character. Then the app's grade (no mistakes
//! Good, quick and clean Easy, a mistake or hint Hard, given up Again),
//! which the learner can override.
//!
//! - [`StrokeReview`]: the review. Emits [`StrokeEvent::Answered`] when the
//!   drawing ends, and [`StrokeEvent::Graded`] from its own grade buttons
//!   (shown unless the host has its own: [`StrokeReview::host_grades`]).
//! - [`order::StrokeOrder`]: the stroke-order animation, for a first look
//!   and the Cards tab; [`order::diagram`], a still one.
//! - [`kind`]: the `stroke` review kind and the stroke-order field for
//!   Learn's registry (`learn::kinds`).
//!
//! Keys while focused: ⌘Z or Backspace undoes the last stroke; with its own
//! grade buttons, once done, 1–4 grade and Space or Return takes the app's.

pub mod ink;
pub mod kind;
pub mod order;
pub mod paint;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ink::{Ink, InkEvent};
use learn::schedule::Rating;
use order::StrokeOrder;
use pack_japanese::Character;
use pack_japanese::stroke::{Glyph, Grade, Miss, Point as BoxPoint, Quiz, Verdict, easy_seconds};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;
use ui::prelude::*;

/// What the review tells its host.
#[derive(Clone, Debug, PartialEq)]
pub enum StrokeEvent {
    /// The drawing ended (every character written, or given up): the app's
    /// grade and a line saying why.
    Answered { suggested: Rating, summary: String, gave_up: bool },
    /// The learner's grade from the review's own buttons.
    Graded(Rating),
}

impl EventEmitter<StrokeEvent> for StrokeReview {}

/// The card's front, shown above the box.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StrokeFront {
    /// What to write: the meaning, or the word with its characters blanked.
    pub prompt: SharedString,
    /// A second line: readings, a hint from the card.
    pub detail: Option<SharedString>,
}

impl StrokeFront {
    /// A kanji's meanings and readings (KANJIDIC2's).
    pub fn of(character: &Character) -> StrokeFront {
        // A kana has no meanings: its card's front says which to write.
        let prompt = if character.meanings.is_empty() {
            "Write the kana".to_owned()
        } else {
            character.meanings.iter().take(3).cloned().collect::<Vec<_>>().join(", ")
        };
        let readings: Vec<String> = character.on.iter().chain(&character.kun).take(4).cloned().collect();
        StrokeFront { prompt: prompt.into(), detail: (!readings.is_empty()).then(|| readings.join("、").into()) }
    }
}

/// The app's grade as Learn's rating.
pub fn rating(grade: Grade) -> Rating {
    match grade {
        Grade::Again => Rating::Again,
        Grade::Hard => Rating::Hard,
        Grade::Good => Rating::Good,
        Grade::Easy => Rating::Easy,
    }
}

/// What a check reads.
#[derive(Clone, Debug, PartialEq)]
pub struct StrokeState {
    /// The characters, and the one being written.
    pub characters: String,
    pub at: usize,
    /// The current character's strokes, and the next one's index.
    pub strokes: usize,
    pub next: usize,
    /// Over every character so far.
    pub mistakes: u32,
    pub hints: usize,
    pub done: bool,
    pub gave_up: bool,
    pub last_miss: Option<Miss>,
    pub hinting: Option<usize>,
    pub suggested: Option<Rating>,
    pub graded: Option<Rating>,
    pub seconds: Option<f32>,
    /// Milliseconds each drawn stroke took to judge.
    pub judge_ms: Vec<f32>,
}

/// Mistakes, hints and strokes of the characters finished.
#[derive(Clone, Copy, Debug, Default)]
struct Totals {
    mistakes: u32,
    hints: usize,
    strokes: usize,
}

/// Called with the app's grade when the drawing ends, for a host that
/// takes it as a callback (Learn's review kinds).
pub type OnAnswered = Rc<dyn Fn(Rating, String, &mut Window, &mut App)>;

/// The `stroke` review of a character, or of a word's characters in turn.
pub struct StrokeReview {
    characters: Vec<(char, Arc<Glyph>)>,
    at: usize,
    quiz: Quiz,
    before: Totals,
    front: StrokeFront,
    figure: Entity<StrokeOrder>,
    ink: Entity<Ink>,
    focus: FocusHandle,
    size: f32,
    started: Instant,
    seconds: Option<f32>,
    last_miss: Option<Miss>,
    hinting: Option<usize>,
    intervals: Option<[SharedString; 4]>,
    own_grades: bool,
    on_answered: Option<OnAnswered>,
    graded: Option<Rating>,
    judge_ms: Vec<f32>,
    _subscriptions: Vec<Subscription>,
}

impl StrokeReview {
    /// Whether `character` can be reviewed this way (it has strokes).
    pub fn available(character: &Character) -> bool {
        !character.strokes.is_empty()
    }

    /// A review of `character` (from `pack_japanese::Pack::kanji`) with
    /// `front` above the box; the clock for Easy starts now.
    pub fn new(character: &Character, front: StrokeFront, window: &mut Window, cx: &mut Context<Self>) -> StrokeReview {
        StrokeReview::word(std::slice::from_ref(character), front, window, cx)
    }

    /// A review of several characters written in turn (a word's kanji), one
    /// grade for them all. Characters without strokes are left out.
    pub fn word(characters: &[Character], front: StrokeFront, window: &mut Window, cx: &mut Context<Self>) -> StrokeReview {
        let characters: Vec<(char, Arc<Glyph>)> = characters
            .iter()
            .filter(|c| StrokeReview::available(c))
            .filter_map(|c| Some((c.literal.chars().next()?, Arc::new(Glyph::new(&c.strokes)))))
            .collect();
        let glyph = characters.first().map(|c| c.1.clone()).unwrap_or_default();
        let size = 300.;
        let figure = cx.new(|_| StrokeOrder::new(glyph.clone()).size(size).ghost(false).showing(0));
        let ink = cx.new(|_| Ink::new());
        let subscriptions = vec![
            cx.subscribe_in(&ink, window, |this, _, event: &InkEvent, window, cx| match event {
                InkEvent::Stroke(points) => this.submit(points, window, cx),
            }),
            cx.subscribe(&figure, |_, _, _: &order::StrokeOrderEvent, cx| cx.notify()),
        ];
        StrokeReview {
            quiz: Quiz::new((*glyph).clone()),
            characters,
            at: 0,
            before: Totals::default(),
            front,
            figure,
            ink,
            focus: cx.focus_handle(),
            size,
            started: Instant::now(),
            seconds: None,
            last_miss: None,
            hinting: None,
            intervals: None,
            own_grades: true,
            on_answered: None,
            graded: None,
            judge_ms: Vec::new(),
            _subscriptions: subscriptions,
        }
    }

    /// The host shows the grade buttons (and takes 1–4): the review shows
    /// none, and calls `answered` with the app's grade when the drawing ends.
    pub fn host_grades(mut self, answered: OnAnswered) -> StrokeReview {
        self.own_grades = false;
        self.on_answered = Some(answered);
        self
    }

    /// When the card was shown, for the time that makes a clean answer Easy.
    pub fn shown_at(mut self, shown: Instant) -> StrokeReview {
        self.started = shown;
        self
    }

    /// The wait each grade gives, shown on its button ("3d"), from the
    /// host's scheduler.
    pub fn set_intervals(&mut self, intervals: [SharedString; 4], cx: &mut Context<Self>) {
        self.intervals = Some(intervals);
        cx.notify();
    }

    /// Focus for the review's keys.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }

    /// Every character written, or given up.
    pub fn done(&self) -> bool {
        self.characters.is_empty() || self.quiz.gave_up() || (self.quiz.done() && self.at + 1 >= self.characters.len())
    }

    fn totals(&self) -> Totals {
        Totals {
            mistakes: self.before.mistakes + self.quiz.mistakes(),
            hints: self.before.hints + self.quiz.hints(),
            strokes: self.before.strokes + self.quiz.glyph().len(),
        }
    }

    /// The app's grade, once done.
    pub fn suggested(&self) -> Option<Rating> {
        if !self.done() {
            return None;
        }
        let t = self.totals();
        let strokes = self.characters.iter().map(|c| c.1.len()).sum();
        Some(rating(pack_japanese::stroke::grade(self.quiz.gave_up(), t.mistakes, t.hints, strokes, self.seconds.unwrap_or(f32::MAX))))
    }

    /// A drawn stroke, in box points (the ink's, or a check's).
    pub fn submit(&mut self, points: &[BoxPoint], window: &mut Window, cx: &mut Context<Self>) {
        let started = Instant::now();
        let outcome = if self.done() { None } else { self.quiz.submit(points) };
        if outcome.is_some() {
            self.judge_ms.push(started.elapsed().as_secs_f32() * 1000.);
        }
        let wrong = !matches!(outcome, Some(o) if o.verdict == Verdict::Correct);
        self.ink.update(cx, |ink, cx| ink.settle(wrong, cx));
        let Some(outcome) = outcome else { return };
        match outcome.verdict {
            Verdict::Correct => {
                self.last_miss = None;
                self.hinting = None;
                let next = self.quiz.next();
                self.figure.update(cx, |f, cx| f.show(next, cx));
            }
            Verdict::Wrong(miss) => {
                self.last_miss = Some(miss);
                if outcome.hint {
                    self.hinting = Some(outcome.stroke);
                    self.figure.update(cx, |f, cx| f.hint(outcome.stroke, cx));
                }
            }
        }
        if outcome.done {
            if self.at + 1 < self.characters.len() {
                self.next_character(cx);
            } else {
                self.finish(window, cx);
            }
        }
        cx.notify();
    }

    /// The word's next character, on a clear box.
    fn next_character(&mut self, cx: &mut Context<Self>) {
        let t = self.totals();
        self.before = t;
        self.at += 1;
        let glyph = self.characters[self.at].1.clone();
        self.quiz = Quiz::new((*glyph).clone());
        self.figure.update(cx, |f, cx| f.set_glyph(glyph, 0, cx));
    }

    fn summary(&self) -> String {
        let n: usize = self.characters.iter().map(|c| c.1.len()).sum();
        let what: String = self.characters.iter().map(|c| c.0).collect();
        let seconds = self.seconds.unwrap_or(0.);
        if self.quiz.gave_up() {
            return format!("{what} written for you · {n} stroke{}", if n == 1 { "" } else { "s" });
        }
        let t = self.totals();
        match (t.mistakes, t.hints) {
            (0, _) if seconds <= easy_seconds(n) => format!("Clean and quick · {seconds:.1} s"),
            (0, _) => format!("Clean · {seconds:.1} s"),
            (m, 0) => format!("{m} mistake{} · {seconds:.1} s", if m == 1 { "" } else { "s" }),
            (m, h) => format!("{m} mistake{}, {h} hint{} · {seconds:.1} s", if m == 1 { "" } else { "s" }, if h == 1 { "" } else { "s" }),
        }
    }

    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.seconds = Some(self.started.elapsed().as_secs_f32());
        self.ink.update(cx, |ink, cx| ink.set_enabled(false, cx));
        let Some(suggested) = self.suggested() else { return };
        let summary = self.summary();
        cx.emit(StrokeEvent::Answered { suggested, summary: summary.clone(), gave_up: self.quiz.gave_up() });
        if let Some(answered) = self.on_answered.clone() {
            // After this update: the host may read the review.
            window.defer(cx, move |window, cx| answered(suggested, summary, window, cx));
        }
    }

    /// Takes back the last right stroke of the character being written.
    pub fn undo(&mut self, cx: &mut Context<Self>) {
        if self.done() || !self.quiz.undo() {
            return;
        }
        self.last_miss = None;
        self.hinting = None;
        let next = self.quiz.next();
        self.figure.update(cx, |f, cx| f.show(next, cx));
        cx.notify();
    }

    /// Ends the drawing and writes the character.
    pub fn give_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.done() {
            return;
        }
        self.quiz.give_up();
        self.last_miss = None;
        self.hinting = None;
        self.finish(window, cx);
        self.figure.update(cx, |f, cx| f.play(cx));
        cx.notify();
    }

    /// The learner's grade from the review's buttons: emitted once.
    pub fn grade(&mut self, rating: Rating, cx: &mut Context<Self>) {
        if !self.done() || self.graded.is_some() {
            return;
        }
        self.graded = Some(rating);
        cx.emit(StrokeEvent::Graded(rating));
        cx.notify();
    }

    /// The character written again, in order, once done.
    pub fn replay(&mut self, cx: &mut Context<Self>) {
        if self.done() {
            self.figure.update(cx, |f, cx| f.play(cx));
        }
    }

    /// A key the host passes on (Learn's review screen before the answer):
    /// true when taken.
    pub fn key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        match key {
            "backspace" | "cmd-z" => {
                self.undo(cx);
                true
            }
            _ => false,
        }
    }

    pub fn state_for_test(&self) -> StrokeState {
        StrokeState {
            characters: self.characters.iter().map(|c| c.0).collect(),
            at: self.at,
            strokes: self.quiz.glyph().len(),
            next: self.quiz.next(),
            mistakes: self.totals().mistakes,
            hints: self.totals().hints,
            done: self.done(),
            gave_up: self.quiz.gave_up(),
            last_miss: self.last_miss,
            hinting: self.hinting,
            suggested: self.suggested(),
            graded: self.graded,
            seconds: self.seconds,
            judge_ms: self.judge_ms.clone(),
        }
    }

    /// The box in the window, once drawn; and the ink's paint times.
    pub fn ink_for_test(&self, cx: &App) -> (Option<Bounds<Pixels>>, Vec<f32>) {
        let ink = self.ink.read(cx);
        (ink.bounds(), ink.times.borrow().paint_ms.clone())
    }

    /// The character under the ink.
    pub fn figure(&self) -> &Entity<StrokeOrder> {
        &self.figure
    }

    /// The ink over it.
    pub fn ink(&self) -> &Entity<Ink> {
        &self.ink
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        let plain = !k.modifiers.modified();
        let used = match k.key.as_str() {
            "z" if k.modifiers.platform && !k.modifiers.shift => self.key("cmd-z", cx),
            "backspace" if plain => self.key("backspace", cx),
            // Before the drawing ends they do nothing: no grade without drawing.
            "1" | "2" | "3" | "4" if plain && self.own_grades => {
                self.grade(Rating::ALL[k.key.parse::<usize>().unwrap_or(1) - 1], cx);
                true
            }
            "space" | "enter" if plain && self.own_grades && self.done() => {
                if let Some(r) = self.suggested() {
                    self.grade(r, cx);
                }
                true
            }
            _ => false,
        };
        if used {
            cx.stop_propagation();
        }
    }

    fn status(&self, c: &ui::Colors) -> AnyElement {
        let line = |text: String, color: Hsla| div().text_style(Type::Small).text_color(color).child(text).into_any_element();
        if self.done() {
            return line(self.summary(), c.muted_foreground);
        }
        let n = self.quiz.glyph().len();
        let progress = if self.characters.len() > 1 {
            format!("Character {} of {} · stroke {} of {n}", self.at + 1, self.characters.len(), self.quiz.next() + 1)
        } else {
            format!("Stroke {} of {n}", self.quiz.next() + 1)
        };
        let mut row = div().flex().flex_wrap().items_center().justify_center().gap_x_2().child(line(progress, c.muted_foreground));
        if let Some(miss) = self.last_miss {
            row = row.child(line(miss.label(), c.danger));
        }
        if self.hinting.is_some() {
            row = row.child(line("Follow the highlighted stroke".into(), c.accent));
        }
        row.into_any_element()
    }
}

impl Focusable for StrokeReview {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for StrokeReview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        let done = self.done();
        let front = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_style(Type::Title).child(self.front.prompt.clone()))
            .when_some(self.front.detail.clone(), |d, detail| {
                d.child(div().text_style(Type::Body).text_color(c.muted_foreground).child(detail))
            });
        // A word's characters: those written, then blanks.
        let word = (self.characters.len() > 1).then(|| {
            div().flex().gap_1().text_style(Type::Heading).children(self.characters.iter().enumerate().map(|(k, (ch, _))| {
                let written = k < self.at || done;
                div()
                    .text_color(if written {
                        c.foreground
                    } else if k == self.at {
                        c.accent
                    } else {
                        c.muted_foreground
                    })
                    .child(if written { ch.to_string() } else { "＿".to_owned() })
            }))
        });
        let board = div()
            .relative()
            .size(px(self.size))
            .rounded(ui::radius::MD)
            .bg(c.surface)
            .child(self.figure.clone())
            .child(div().absolute().top_0().left_0().size_full().child(self.ink.clone()));
        let actions = if done {
            let replay = ui::Button::new("stroke-replay")
                .label("Replay")
                .leading(ui::Icon::new("rotate-ccw"))
                .ghost()
                .tooltip("Write it again, in order")
                .on_click(cx.listener(|this, _, _, cx| this.replay(cx)));
            if self.own_grades {
                let suggested = self.suggested();
                let mut row = div().flex().flex_wrap().items_center().gap_2();
                for (index, rating) in Rating::ALL.into_iter().enumerate() {
                    let label = match &self.intervals {
                        Some(waits) => format!("{} · {}", rating.label(), waits[index]),
                        None => rating.label().to_owned(),
                    };
                    let button = ui::Button::new(("stroke-grade", index))
                        .label(label)
                        .shortcut((index + 1).to_string())
                        .disabled(self.graded.is_some());
                    let button = if Some(rating) == suggested {
                        button.primary().tooltip("The app's grade: Space or Return")
                    } else {
                        button.outline()
                    };
                    row = row.child(button.on_click(cx.listener(move |this, _, _, cx| this.grade(rating, cx))));
                }
                row.child(replay).into_any_element()
            } else {
                div().flex().child(replay).into_any_element()
            }
        } else {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    ui::Button::new("stroke-undo")
                        .label("Undo")
                        .leading(ui::Icon::new("undo-2"))
                        .outline()
                        .shortcut("⌘Z")
                        .disabled(self.quiz.next() == 0)
                        .on_click(cx.listener(|this, _, _, cx| this.undo(cx))),
                )
                .child(
                    ui::Button::new("stroke-give-up")
                        .label("Give up")
                        .ghost()
                        .tooltip("Show the character, written in order")
                        .on_click(cx.listener(|this, _, window, cx| this.give_up(window, cx))),
                )
                .into_any_element()
        };
        div()
            .id("stroke-review")
            .key_context("StrokeReview")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| window.focus(&this.focus, cx)))
            .flex()
            .flex_col()
            .gap_4()
            .child(front)
            .child(div().flex().flex_col().items_center().gap_2().children(word).child(board).child(self.status(&c)))
            .child(actions)
    }
}
