//! The `pitch-listen` review: the reading heard with two or three accents
//! (`learn_japanese::grade::choices`: the card's and others that sound
//! different, the particle が after each so odaka and heiban differ); the
//! learner plays each and picks the one that is right.
//!
//! The readings are sung by the app's voice (`learn_japanese::voice`): it
//! has no Japanese of its own and no accent to choose, but it follows a
//! pitch curve, so each choice is the same voice on a different curve, and
//! the timbre never tells which is right. They are made off the UI thread
//! when the review shows (the voice loads the first time) and played
//! through the app's speaker (`tts::Speaker::play_samples`). Keys: 1–3
//! play a choice; the Choose buttons pick.

use super::pitch::reading_of;
use super::render::{WORD, pitch_graph, plain_word};
use crate::learn::kinds::{Answered, KindInput, KindView, Outcome, ReviewKind};
use gpui_kit::*;
use learn_japanese::grade::{self, Graded};
use learn_japanese::voice::{RATE, Sung};
use pack_japanese::kana::{katakana_to_hiragana, split_mora};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
use ui::StyledExt as _;

pub struct Listen;

impl ReviewKind for Listen {
    fn id(&self) -> &str {
        "pitch-listen"
    }
    fn pack(&self) -> &str {
        learn_japanese::ID
    }
    fn unavailable(&self, input: &KindInput) -> Option<String> {
        if reading_of(input).is_none() || input.field("pitch").map(learn_japanese::accents).unwrap_or_default().is_empty() {
            return Some(
                "This card needs a `reading` and a `pitch` (its accent) to be heard with other accents, so it shows as a flip card."
                    .to_owned(),
            );
        }
        None
    }
    fn start(&self, input: KindInput, answered: Answered, _: &mut Window, cx: &mut App) -> KindView {
        let view = cx.new(|cx| ListenView::new(input, answered, cx));
        let key = {
            let view = view.downgrade();
            Rc::new(move |key: &str, _: &mut Window, cx: &mut App| -> bool {
                let Ok(n) = key.parse::<usize>() else { return false };
                view.update(cx, |v, cx| {
                    if (1..=v.choices.len()).contains(&n) {
                        v.play(n - 1, cx);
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
                let sung: Vec<serde_json::Value> = v
                    .sung
                    .iter()
                    .map(|s| match s {
                        Some(Ok(s)) => serde_json::json!({ "seconds": s.samples.len() as f32 / RATE as f32, "morae": learn_japanese::voice::sung_as_marked(s).iter().map(|(hz, high, ok)| serde_json::json!({ "hz": hz, "high": high, "ok": ok })).collect::<Vec<_>>() }),
                        Some(Err(e)) => serde_json::json!({ "error": e }),
                        None => serde_json::Value::Null,
                    })
                    .collect();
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
                serde_json::json!({ "targets": targets, "choices": v.choices, "accents": v.accents, "sung": sung, "played": v.played, "picked": v.picked, "verdict": v.result.as_ref().map(|r| r.verdict.label()), "rating": v.result.as_ref().map(|r| r.rating.label()) })
            }) as Rc<dyn Fn(&App) -> serde_json::Value>
        };
        KindView { view: view.into(), focus: None, key: Some(key), probe: Some(probe) }
    }
}

pub struct ListenView {
    input: KindInput,
    reading: String,
    morae: usize,
    accents: Vec<u8>,
    /// The drops to hear, in order.
    pub choices: Vec<u8>,
    /// Each choice sung, once made.
    sung: Vec<Option<Result<Sung, String>>>,
    playing: Option<usize>,
    /// Choices played, in order.
    played: Vec<usize>,
    picked: Option<usize>,
    result: Option<Graded>,
    answered: Answered,
    /// Where each choice's buttons were drawn (for the hidden check's clicks).
    targets: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
}

impl ListenView {
    fn new(input: KindInput, answered: Answered, cx: &mut Context<Self>) -> ListenView {
        let reading = reading_of(&input).unwrap_or_default();
        let morae = split_mora(&katakana_to_hiragana(&reading)).len();
        let accents = input.field("pitch").map(learn_japanese::accents).unwrap_or_default();
        let choices = grade::choices(&accents, morae);
        let sung = vec![None; choices.len()];
        let (r, drops) = (reading.clone(), choices.clone());
        let task =
            cx.background_executor().spawn(async move { drops.iter().map(|&d| learn_japanese::voice::sing(&r, d)).collect::<Vec<_>>() });
        cx.spawn(async move |this, cx| {
            let sung = task.await;
            let _ = this.update(cx, |this, cx| {
                this.sung = sung.into_iter().map(Some).collect();
                cx.notify();
            });
        })
        .detach();
        ListenView {
            input,
            reading,
            morae,
            accents,
            choices,
            sung,
            playing: None,
            played: Vec::new(),
            picked: None,
            result: None,
            answered,
            targets: Rc::default(),
        }
    }

    /// Plays choice `i` (once it is sung).
    pub fn play(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(Some(Ok(sung))) = self.sung.get(i) else { return };
        let seconds = sung.samples.len() as f64 / RATE as f64;
        tts::Speaker::shared().play_samples(i as u64, sung.samples.clone(), |_| {});
        self.playing = Some(i);
        self.played.push(i);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs_f64(seconds)).await;
            let _ = this.update(cx, |this, cx| {
                if this.playing == Some(i) {
                    this.playing = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Picks choice `i` as the right accent.
    pub fn pick(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.result.is_some() {
            return;
        }
        let Some(&drop) = self.choices.get(i) else { return };
        let graded = grade::listen(drop, &self.accents, self.morae);
        (self.answered)(Outcome { rating: graded.rating, verdict: graded.verdict, summary: graded.summary.clone() }, window, cx);
        self.picked = Some(i);
        self.result = Some(graded);
        cx.notify();
    }
}

impl Render for ListenView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        let word = self.input.field("word").unwrap_or("").trim().to_owned();
        let mut list = div().flex().flex_col().gap_2();
        for (i, &drop) in self.choices.iter().enumerate() {
            let ready = matches!(self.sung.get(i), Some(Some(Ok(_))));
            let failed = match self.sung.get(i) {
                Some(Some(Err(e))) => Some(e.clone()),
                _ => None,
            };
            let mut row = div().flex().items_center().gap_3().px_3().py_2().rounded(ui::radius::LG).border_1().border_color(c.border);
            let targets = self.targets.clone();
            row = row.child(
                div()
                    .relative()
                    .child(
                        ui::Button::new(("ja-listen-play", i))
                            .icon(if self.playing == Some(i) { "volume-2" } else { "play" })
                            .label(format!("{}", i + 1))
                            .outline()
                            .shortcut((i + 1).to_string())
                            .disabled(!ready)
                            .on_click(cx.listener(move |this, _, _, cx| this.play(i, cx))),
                    )
                    .child(super::pitch::probe(&targets, format!("play:{i}"))),
            );
            match &self.result {
                // After the pick: each choice's graph, the right one marked.
                Some(_) => {
                    let right = self.accents.contains(&drop);
                    let tone = if right {
                        c.success
                    } else if self.picked == Some(i) {
                        c.danger
                    } else {
                        c.muted_foreground
                    };
                    row = row.child(pitch_graph(&self.reading, drop, "が", tone, c)).child(
                        div()
                            .text_style(ui::Type::Small)
                            .text_color(c.muted_foreground)
                            .child(format!("{drop}: {}", grade::pattern_name(drop, self.morae))),
                    );
                    if right {
                        row = row.child(ui::Badge::new("Right").tone(ui::Tone::Success));
                    } else if self.picked == Some(i) {
                        row = row.child(ui::Badge::new("Your pick").tone(ui::Tone::Danger));
                    }
                }
                None => {
                    row = row.child(div().flex_1().text_style(ui::Type::Small).text_color(c.muted_foreground).child(
                        match (&failed, ready) {
                            (Some(e), _) => e.clone(),
                            (None, true) => format!("Reading {}", i + 1),
                            (None, false) => "Being sung…".to_owned(),
                        },
                    ));
                    row = row.child(
                        div()
                            .relative()
                            .child(
                                ui::Button::new(("ja-listen-pick", i))
                                    .label("This one")
                                    .small()
                                    .ghost()
                                    .on_click(cx.listener(move |this, _, window, cx| this.pick(i, window, cx))),
                            )
                            .child(super::pitch::probe(&targets, format!("pick:{i}"))),
                    );
                }
            }
            list = list.child(row);
        }
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_style(ui::Type::Small)
                    .text_color(c.muted_foreground)
                    .child("Listen to each, then pick the one said with the right accent."),
            )
            .child(plain_word(&word, WORD))
            .child(list)
            .child(
                div()
                    .text_style(ui::Type::Caption)
                    .text_color(c.muted_foreground)
                    .child("Sung by the app's voice on each accent: listen for the highs and lows, not the vowels."),
            )
    }
}
