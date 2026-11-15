//! The `pitch` review: the word and its reading as morae; the learner
//! clicks the mora the pitch falls after (the last high one), or No fall
//! (heiban). Then both graphs show, theirs and the card's, and the app
//! suggests a rating (`learn_japanese::grade::pitch`). Keys: 1–9 mark a
//! mora, 0 no fall.

use super::render::{WORD, pitch_graph, plain_word};
use crate::learn::kinds::{Answered, KindInput, KindView, Outcome, ReviewKind};
use gpui_kit::*;
use learn::typed::Verdict;
use learn_japanese::grade::{self, Graded};
use pack_japanese::kana::{katakana_to_hiragana, split_mora};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use ui::StyledExt as _;

pub struct Pitch;

/// The reading a pitch review marks: the card's first, else a kana word.
pub fn reading_of(input: &KindInput) -> Option<String> {
    super::readings(input.field("reading"))
        .into_iter()
        .next()
        .or_else(|| input.field("word").map(str::trim).filter(|w| pack_japanese::kana::is_kana_only(w)).map(str::to_owned))
}

impl ReviewKind for Pitch {
    fn id(&self) -> &str {
        "pitch"
    }
    fn pack(&self) -> &str {
        learn_japanese::ID
    }
    fn unavailable(&self, input: &KindInput) -> Option<String> {
        if reading_of(input).is_none() || input.field("pitch").map(learn_japanese::accents).unwrap_or_default().is_empty() {
            return Some(
                "This card needs a `reading` and a `pitch` (its accent) for a pitch review, so it shows as a flip card.".to_owned(),
            );
        }
        None
    }
    fn start(&self, input: KindInput, answered: Answered, _: &mut Window, cx: &mut App) -> KindView {
        let view = cx.new(|_| PitchView::new(input, answered));
        let key = {
            let view = view.downgrade();
            Rc::new(move |key: &str, window: &mut Window, cx: &mut App| -> bool {
                let Ok(n) = key.parse::<usize>() else { return false };
                view.update(cx, |v, cx| {
                    if n <= v.morae.len() {
                        v.mark(n as u8, window, cx);
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false)
            }) as Rc<dyn Fn(&str, &mut Window, &mut App) -> bool>
        };
        let probe = {
            let view = view.clone();
            Rc::new(move |cx: &App| {
                let v = view.read(cx);
                let targets: serde_json::Map<String, serde_json::Value> = v
                    .targets
                    .borrow()
                    .iter()
                    .map(|(k, b)| {
                        (
                            k.clone(),
                            serde_json::json!([
                                f32::from(b.origin.x),
                                f32::from(b.origin.y),
                                f32::from(b.size.width),
                                f32::from(b.size.height)
                            ]),
                        )
                    })
                    .collect();
                serde_json::json!({ "morae": v.morae, "marked": v.marked, "verdict": v.result.as_ref().map(|r| r.verdict.label()), "rating": v.result.as_ref().map(|r| r.rating.label()), "targets": targets })
            }) as Rc<dyn Fn(&App) -> serde_json::Value>
        };
        KindView { view: view.into(), focus: None, key: Some(key), probe: Some(probe) }
    }
}

pub struct PitchView {
    input: KindInput,
    reading: String,
    morae: Vec<String>,
    accents: Vec<u8>,
    answered: Answered,
    marked: Option<u8>,
    result: Option<Graded>,
    /// Where each mora and No fall were drawn (for the hidden check's clicks).
    targets: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
}

impl PitchView {
    fn new(input: KindInput, answered: Answered) -> PitchView {
        let reading = reading_of(&input).unwrap_or_default();
        let morae = split_mora(&katakana_to_hiragana(&reading));
        let accents = input.field("pitch").map(learn_japanese::accents).unwrap_or_default();
        PitchView { input, reading, morae, accents, answered, marked: None, result: None, targets: Rc::default() }
    }

    /// Marks the fall after mora `drop` (0: none) and grades it.
    pub fn mark(&mut self, drop: u8, window: &mut Window, cx: &mut Context<Self>) {
        if self.result.is_some() {
            return;
        }
        let graded = grade::pitch(drop, &self.accents, self.morae.len(), self.input.shown.elapsed());
        (self.answered)(Outcome { rating: graded.rating, verdict: graded.verdict, summary: graded.summary.clone() }, window, cx);
        self.marked = Some(drop);
        self.result = Some(graded);
        cx.notify();
    }
}

/// An element recording where its parent was drawn under `name`.
pub(super) fn probe(targets: &Rc<RefCell<HashMap<String, Bounds<Pixels>>>>, name: String) -> impl IntoElement {
    let targets = targets.clone();
    canvas(
        move |bounds, _, _| {
            targets.borrow_mut().insert(name.clone(), bounds);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

impl Render for PitchView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        let word = self.input.field("word").unwrap_or("").trim().to_owned();
        let mut column = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_style(ui::Type::Small)
                    .text_color(c.muted_foreground)
                    .child("Where does the pitch fall? Click the mora it falls after, or No fall."),
            )
            .child(plain_word(&word, WORD));
        match (&self.result, self.marked) {
            (Some(graded), Some(marked)) => {
                let right = graded.verdict == Verdict::Right;
                let tone = if right { c.success } else { c.danger };
                let mut graphs = div().flex().flex_wrap().gap_8().child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_style(ui::Type::Caption)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(c.muted_foreground)
                                .child("YOURS"),
                        )
                        .child(pitch_graph(&self.reading, marked, "が", tone, c)),
                );
                if !right {
                    graphs = graphs.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_style(ui::Type::Caption)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(c.muted_foreground)
                                    .child("RIGHT"),
                            )
                            .child(pitch_graph(&self.reading, self.accents[0], "が", c.success, c)),
                    );
                }
                column = column.child(graphs);
            }
            _ => {
                let targets = self.targets.clone();
                let mut row = div().flex().items_center().gap_1();
                for (i, mora) in self.morae.iter().enumerate() {
                    let drop = (i + 1) as u8;
                    row = row.child(
                        div()
                            .id(("ja-pitch-mora", i))
                            .relative()
                            .w(px(46.))
                            .h(px(46.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(ui::radius::LG)
                            .border_1()
                            .border_color(c.border)
                            .bg(c.surface)
                            .hover(|s| s.bg(c.hover))
                            .cursor_pointer()
                            .text_size(px(22.))
                            .child(mora.clone())
                            .on_click(cx.listener(move |this, _, window, cx| this.mark(drop, window, cx)))
                            .child(probe(&targets, format!("mora:{i}"))),
                    );
                }
                row = row.child(
                    div()
                        .w(px(46.))
                        .h(px(46.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(22.))
                        .text_color(c.muted_foreground)
                        .child("が"),
                );
                column = column.child(row).child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            div()
                                .relative()
                                .child(
                                    ui::Button::new("ja-pitch-heiban")
                                        .label("No fall (heiban)")
                                        .outline()
                                        .shortcut("0")
                                        .on_click(cx.listener(|this, _, window, cx| this.mark(0, window, cx))),
                                )
                                .child(probe(&targets, "heiban".into())),
                        )
                        .child(
                            div()
                                .text_style(ui::Type::Small)
                                .text_color(c.muted_foreground)
                                .child(format!("Keys: 1–{} the mora, 0 no fall.", self.morae.len())),
                        ),
                );
            }
        }
        column
    }
}
