//! The Japanese pack's field renderers (docs/learn-language-courses.md,
//! section 3): the word with furigana over its kanji (from `reading`), the
//! pitch-accent graph (dots and lines over the morae, the particle after),
//! and each kanji's stroke count (from the pack's data). The stroke-order
//! animation is `stroke`'s own.

use crate::learn::kinds::{FieldInput, FieldRenderer, Side};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use learn_japanese::furigana::{Piece, furigana};
use pack_japanese::kana::{is_kanji, katakana_to_hiragana, split_mora};
use pack_japanese::pitch_levels;
use ui::StyledExt as _;

thread_local! {
    /// What the renderers drew last, for the hidden check (at most 64 lines).
    static DRAWN: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn drew(what: String) {
    DRAWN.with(|d| {
        let mut d = d.borrow_mut();
        if d.len() >= 64 {
            d.remove(0);
        }
        d.push(what);
    });
}

/// For the hidden check: what the renderers drew since the last call
/// (`furigana 食[た]べる`, `pitch たべる 2`, `strokes 食 9`), then cleared.
pub fn drawn_for_test() -> Vec<String> {
    DRAWN.with(|d| std::mem::take(&mut *d.borrow_mut()))
}

/// The word's size on a card (points).
pub const WORD: f32 = 34.;

/// A word with its readings over the kanji.
pub fn ruby_word(pieces: &[Piece], size: f32, c: ui::Colors) -> AnyElement {
    drew(format!(
        "furigana {}",
        pieces
            .iter()
            .map(|p| match &p.ruby {
                Some(r) => format!("{}[{r}]", p.text),
                None => p.text.clone(),
            })
            .collect::<String>()
    ));
    div()
        .flex()
        .items_end()
        .children(pieces.iter().map(|p| {
            div()
                .flex()
                .flex_col()
                .items_center()
                .child(
                    div()
                        .text_size(px(size * 0.42))
                        .line_height(px(size * 0.55))
                        .text_color(c.muted_foreground)
                        .child(p.ruby.clone().unwrap_or_else(|| "\u{a0}".to_owned())),
                )
                .child(div().text_size(px(size)).line_height(px(size * 1.25)).child(p.text.clone()))
        }))
        .into_any_element()
}

/// A word, large, no reading over it (a front).
pub fn plain_word(word: &str, size: f32) -> AnyElement {
    div().text_size(px(size)).line_height(px(size * 1.25)).child(word.to_owned()).into_any_element()
}

/// Column width of a mora in the graph.
const COLUMN: f32 = 30.;
const GRAPH: f32 = 30.;

/// The pitch graph: a dot per mora, high or low, joined by lines; the
/// particle's dot hollow and its line dashed-looking (fainter). `tone`
/// colours the word's dots and lines (the answer's colour on a result).
pub fn pitch_graph(reading: &str, drop: u8, particle: &str, tone: Hsla, c: ui::Colors) -> AnyElement {
    let morae = split_mora(&katakana_to_hiragana(reading));
    let levels = pitch_levels(drop, morae.len());
    let n = morae.len();
    drew(format!("pitch {reading} {drop}"));
    let width = COLUMN * (n + 1) as f32;
    let (muted, background) = (c.muted_foreground, c.background);
    let graph = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let at = |i: usize| {
                point(bounds.origin.x + px(COLUMN * (i as f32 + 0.5)), bounds.origin.y + px(if levels[i] { 6. } else { GRAPH - 6. }))
            };
            for i in 0..n {
                let mut line = PathBuilder::stroke(px(2.));
                line.move_to(at(i));
                line.line_to(at(i + 1));
                if let Ok(path) = line.build() {
                    window.paint_path(path, if i + 1 == n { muted.opacity(0.6) } else { tone });
                }
            }
            for i in 0..=n {
                let p = at(i);
                let r = 4.5;
                let dot = Bounds::new(point(p.x - px(r), p.y - px(r)), size(px(2. * r), px(2. * r)));
                if i == n {
                    window.paint_quad(quad(dot, px(r), background, px(2.), muted, BorderStyle::Solid));
                } else {
                    window.paint_quad(fill(dot, tone).corner_radii(px(r)));
                }
            }
        },
    )
    .w(px(width))
    .h(px(GRAPH));
    let labels = div()
        .flex()
        .children(morae.iter().map(|m| div().w(px(COLUMN)).flex().justify_center().text_size(px(15.)).child(m.clone())))
        .child(div().w(px(COLUMN)).flex().justify_center().text_size(px(15.)).text_color(c.muted_foreground).child(particle.to_owned()));
    div().flex().flex_col().gap_0p5().child(graph).child(labels).into_any_element()
}

/// A labelled graph of every accent a card gives (the first marked as usual).
fn accents_view(reading: &str, accents: &[u8], c: ui::Colors) -> AnyElement {
    let morae = split_mora(&katakana_to_hiragana(reading)).len();
    div()
        .flex()
        .flex_wrap()
        .gap_6()
        .children(accents.iter().enumerate().map(|(i, &d)| {
            div().flex().flex_col().gap_1().child(pitch_graph(reading, d, "が", c.foreground, c)).child(
                div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(format!(
                    "{}{d}: {}",
                    if i == 0 { "" } else { "also " },
                    learn_japanese::grade::pattern_name(d, morae)
                )),
            )
        }))
        .into_any_element()
}

/// A field's label, as the first look writes it.
fn labelled(label: &str, body: AnyElement, c: ui::Colors) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_style(ui::Type::Caption)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c.muted_foreground)
                .child(label.to_uppercase()),
        )
        .child(body)
        .into_any_element()
}

/// Furigana: the word (`word`, the heading) on every side, with its reading
/// over it except on a front; `reading` on a back is the word with furigana.
pub struct Furigana;

impl FieldRenderer for Furigana {
    fn pack(&self) -> &str {
        learn_japanese::ID
    }
    fn fields(&self) -> &[&str] {
        &["word", "reading"]
    }
    fn render(&self, input: &FieldInput, c: ui::Colors, _: &App) -> Option<AnyElement> {
        let word = input.other("word")?.trim().to_owned();
        let reading = input.other("reading").map(str::trim).unwrap_or("").to_owned();
        match (input.field, input.side) {
            ("word", Side::Front) => Some(plain_word(&word, WORD)),
            ("word", _) => Some(ruby_word(&furigana(&word, &reading), WORD, c)),
            // On a first look the reading is over the heading already.
            ("reading", Side::Look) => Some(div().into_any_element()),
            ("reading", _) if !reading.is_empty() => {
                let value = input.value.map(str::trim).unwrap_or(&reading);
                Some(div().flex().items_end().gap_3().child(ruby_word(&furigana(&word, value), WORD, c)).into_any_element())
            }
            _ => None,
        }
    }
}

/// The pitch graph, for `pitch` (with the card's `reading`).
pub struct PitchGraph;

impl FieldRenderer for PitchGraph {
    fn pack(&self) -> &str {
        learn_japanese::ID
    }
    fn fields(&self) -> &[&str] {
        &["pitch"]
    }
    fn render(&self, input: &FieldInput, c: ui::Colors, _: &App) -> Option<AnyElement> {
        if input.side == Side::Front {
            return None;
        }
        let reading = input
            .other("reading")
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .or_else(|| input.other("word").filter(|w| pack_japanese::kana::is_kana_only(w.trim())))?;
        let accents = learn_japanese::accents(input.value?);
        if accents.is_empty() {
            return None;
        }
        Some(labelled("Pitch", accents_view(reading, &accents, c), c))
    }
}

/// Each kanji's stroke count: the card's `strokes`, else the pack's data.
pub struct StrokeCount;

impl FieldRenderer for StrokeCount {
    fn pack(&self) -> &str {
        learn_japanese::ID
    }
    fn fields(&self) -> &[&str] {
        &["strokes"]
    }
    fn computed(&self) -> &[&str] {
        &["strokes"]
    }
    fn render(&self, input: &FieldInput, c: ui::Colors, _: &App) -> Option<AnyElement> {
        if input.side == Side::Front {
            return None;
        }
        let word = input.other("word")?.trim().to_owned();
        let kanji: Vec<char> = word.chars().filter(|c| is_kanji(*c)).collect();
        let own = input.value.and_then(|v| v.trim().parse::<u8>().ok());
        let pack = learn_japanese::installed();
        let counts: Vec<(char, u8)> = kanji
            .iter()
            .filter_map(|&k| {
                let n = if kanji.len() == 1 { own } else { None }
                    .or_else(|| pack.as_ref().and_then(|p| p.data.kanji(k)).and_then(|ch| ch.stroke_count))?;
                Some((k, n))
            })
            .collect();
        if counts.is_empty() {
            return None;
        }
        for (k, n) in &counts {
            drew(format!("strokes {k} {n}"));
        }
        let row = div().flex().flex_wrap().gap_3().children(counts.iter().map(|(k, n)| {
            div().flex().items_baseline().gap_1().child(div().text_size(px(20.)).child(k.to_string())).child(
                div()
                    .text_style(ui::Type::Small)
                    .tabular_nums()
                    .text_color(c.muted_foreground)
                    .when(*n == 1, |d| d.child("1 stroke"))
                    .when(*n != 1, |d| d.child(format!("{n} strokes"))),
            )
        }));
        Some(labelled("Strokes", row.into_any_element(), c))
    }
}
