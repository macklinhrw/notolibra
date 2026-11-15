//! The `reading` review: the word shown, its reading typed in kana. Romaji
//! turns into kana as it is typed, as an IME does (`romaji_to_kana_typing`:
//! `taberu` → たべる, `kitte` → きって, `n` before a consonant ん). Return
//! checks it against the card's `reading` (`learn_japanese::grade::reading`),
//! and the app suggests a rating the learner can change.

use super::render::{WORD, plain_word, ruby_word};
use crate::learn::kinds::{Answered, KindInput, KindView, Outcome, ReviewKind};
use gpui_kit::*;
use learn::typed::Verdict;
use learn_japanese::grade::{self, Graded};
use std::cell::RefCell;
use std::rc::Rc;
use ui::StyledExt as _;

pub struct Reading;

impl ReviewKind for Reading {
    fn id(&self) -> &str {
        "reading"
    }
    fn pack(&self) -> &str {
        learn_japanese::ID
    }
    fn unavailable(&self, input: &KindInput) -> Option<String> {
        super::readings(input.field("reading"))
            .is_empty()
            .then(|| "This card has no `reading` to check a typed answer against, so it shows as a flip card.".to_owned())
    }
    fn start(&self, input: KindInput, answered: Answered, window: &mut Window, cx: &mut App) -> KindView {
        let view = cx.new(|cx| ReadingView::new(input, answered, window, cx));
        let focus = view.read(cx).answer.read(cx).state.read(cx).focus_handle(cx);
        let probe = {
            let view = view.clone();
            Rc::new(move |cx: &App| {
                let v = view.read(cx);
                serde_json::json!({ "typed": v.answer.read(cx).text(cx), "verdict": v.result.as_ref().map(|r| r.1.verdict.label()), "rating": v.result.as_ref().map(|r| r.1.rating.label()) })
            }) as Rc<dyn Fn(&App) -> serde_json::Value>
        };
        KindView { view: view.into(), focus: Some(focus), key: None, probe: Some(probe) }
    }
}

pub struct ReadingView {
    input: KindInput,
    readings: Vec<String>,
    pub answer: Entity<ui::TextInput>,
    answered: Answered,
    /// What was typed and its grade, once checked.
    result: Option<(String, Graded)>,
}

impl ReadingView {
    fn new(input: KindInput, answered: Answered, window: &mut Window, cx: &mut Context<Self>) -> ReadingView {
        let me = cx.entity().downgrade();
        let this: Rc<RefCell<Option<WeakEntity<ui::TextInput>>>> = Rc::default();
        let cell = this.clone();
        let answer = cx.new(|cx| {
            let mut field =
                ui::TextInput::sized("Type the reading (romaji turns into kana)", "", 20., window, cx, move |text, window, cx| {
                    // Romaji to kana as typed; the letters of a syllable not yet complete stay.
                    let (kana, pending) = pack_japanese::romaji_to_kana_typing(&text);
                    let converted = format!("{kana}{pending}");
                    if converted != text
                        && let Some(input) = cell.borrow().as_ref().and_then(WeakEntity::upgrade)
                    {
                        window.defer(cx, move |window, cx| input.update(cx, |i, cx| i.set_text(&converted, window, cx)));
                    }
                });
            let me = me.clone();
            field.on_key(move |key, window, cx| match key {
                ui::InputKey::Enter { .. } => {
                    let _ = me.update(cx, |this, cx| this.check(window, cx));
                    true
                }
                _ => false,
            });
            field
        });
        *this.borrow_mut() = Some(answer.downgrade());
        let readings = super::readings(input.field("reading"));
        ReadingView { input, readings, answer, answered, result: None }
    }

    /// Grades what was typed and tells the review screen.
    pub fn check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.result.is_some() {
            return;
        }
        let typed = self.answer.read(cx).text(cx);
        let graded = grade::reading(&typed, &self.readings, self.input.shown.elapsed());
        (self.answered)(Outcome { rating: graded.rating, verdict: graded.verdict, summary: graded.summary.clone() }, window, cx);
        self.result = Some((typed, graded));
        cx.notify();
    }

    fn give_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.result.is_some() {
            return;
        }
        let graded = Graded {
            verdict: Verdict::Wrong,
            rating: learn::schedule::Rating::Again,
            summary: format!("The reading is {}.", self.readings.first().cloned().unwrap_or_default()),
        };
        (self.answered)(Outcome { rating: graded.rating, verdict: graded.verdict, summary: graded.summary.clone() }, window, cx);
        self.result = Some((String::new(), graded));
        cx.notify();
    }
}

impl Render for ReadingView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        let word = self.input.field("word").unwrap_or("").trim().to_owned();
        let mut column = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child("Type its reading"));
        match &self.result {
            None => {
                column = column.child(plain_word(&word, WORD)).child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().child(ui::TextField::input(&self.answer)))
                        .child(
                            ui::Button::new("ja-reading-check")
                                .label("Check")
                                .primary()
                                .shortcut("Return")
                                .on_click(cx.listener(|this, _, window, cx| this.check(window, cx))),
                        )
                        .child(
                            ui::Button::new("ja-reading-give-up")
                                .label("I don't know")
                                .ghost()
                                .on_click(cx.listener(|this, _, window, cx| this.give_up(window, cx))),
                        ),
                );
            }
            Some((typed, graded)) => {
                let reading = self.readings.first().cloned().unwrap_or_default();
                let tone = match graded.verdict {
                    Verdict::Right => ui::Tone::Success,
                    Verdict::Near => ui::Tone::Warning,
                    Verdict::Wrong => ui::Tone::Danger,
                };
                column = column.child(ruby_word(&learn_japanese::furigana::furigana(&word, &reading), WORD, c)).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(ui::Badge::new(graded.verdict.label()).tone(tone))
                        .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child("You typed"))
                        .child(div().text_style(ui::Type::Large).child(if typed.trim().is_empty() {
                            "(nothing)".to_owned()
                        } else {
                            typed.clone()
                        }))
                        .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(graded.summary.clone())),
                );
            }
        }
        column
    }
}
