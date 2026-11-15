//! The `stroke` review kind and the stroke-order field, for Learn's
//! registry (`learn::kinds`). Registered by the pack's module:
//!
//! ```ignore
//! kinds::register_kind(Arc::new(stroke::kind::Stroke));
//! kinds::register_renderer(Arc::new(stroke::kind::StrokeOrderField));
//! ```
//!
//! What is written: the card's `character` field, else the kanji of its
//! word (its heading), else the word's kana; each from the pack's data
//! (animCJK's strokes), so the review needs the pack installed.

use super::order::StrokeDiagrams;
use super::{StrokeFront, StrokeReview};
use crate::learn::kinds::{Answered, FieldInput, FieldRenderer, KindInput, KindView, Outcome, ReviewKind, Side};
use gpui_kit::*;
use learn::schedule::Rating;
use learn::typed::Verdict;
use pack_japanese::Character;
use pack_japanese::kana::{is_kana, is_kanji};
use pack_japanese::stroke::Glyph;
use std::rc::Rc;
use std::sync::Arc;
use ui::StyledExt as _;

/// The characters a card asks to write: its `character` field's, else its
/// word's kanji, else the word's kana.
pub fn targets(character: Option<&str>, word: &str) -> Vec<char> {
    if let Some(field) = character.map(str::trim).filter(|f| !f.is_empty()) {
        return field.chars().filter(|c| is_kanji(*c) || is_kana(*c)).collect();
    }
    let kanji: Vec<char> = word.chars().filter(|c| is_kanji(*c)).collect();
    if !kanji.is_empty() {
        return kanji;
    }
    word.chars().filter(|c| is_kana(*c)).collect()
}

/// The front: the review's front fields with the characters to write
/// blanked (a field that is only them is left out); without any, the
/// character's meanings and readings.
pub fn front(fields: &[(String, String)], targets: &[char], characters: &[Character]) -> StrokeFront {
    let lines: Vec<String> = fields
        .iter()
        .map(|(_, value)| value.trim().chars().map(|c| if targets.contains(&c) { '＿' } else { c }).collect::<String>())
        .filter(|v| v.chars().any(|c| c != '＿' && !c.is_whitespace()))
        .collect();
    match lines.split_first() {
        Some((prompt, rest)) => StrokeFront { prompt: prompt.clone().into(), detail: (!rest.is_empty()).then(|| rest.join(" · ").into()) },
        None if characters.len() == 1 => StrokeFront::of(&characters[0]),
        None => {
            let meanings: Vec<String> = characters.iter().filter_map(|c| c.meanings.first().cloned()).collect();
            StrokeFront {
                prompt: format!("Write {}", "＿".repeat(targets.len())).into(),
                detail: (!meanings.is_empty()).then(|| meanings.join(" · ").into()),
            }
        }
    }
}

fn characters(input: &KindInput) -> Result<(Vec<char>, Vec<Character>), String> {
    let Some(pack) = learn_japanese::installed() else {
        return Err(format!(
            "The stroke review needs the Japanese pack's data, so it shows as a flip card. {}",
            learn_japanese::install_hint()
        ));
    };
    let targets = targets(input.field("character"), input.field("word").unwrap_or(""));
    if targets.is_empty() {
        return Err(
            "This card has no character to write (a `character` field, or kanji or kana in its word), so it shows as a flip card.".into()
        );
    }
    let mut found = Vec::new();
    let mut missing = Vec::new();
    for c in &targets {
        match pack.data.kanji(*c).filter(StrokeReview::available) {
            Some(ch) => found.push(ch),
            None => missing.push(*c),
        }
    }
    if !missing.is_empty() {
        let list: String = missing.iter().collect();
        return Err(format!("The pack has no stroke order for {list}, so this review shows as a flip card."));
    }
    Ok((targets, found))
}

/// The `stroke` review kind.
pub struct Stroke;

impl ReviewKind for Stroke {
    fn id(&self) -> &str {
        "stroke"
    }

    fn pack(&self) -> &str {
        learn_japanese::ID
    }

    fn unavailable(&self, input: &KindInput) -> Option<String> {
        characters(input).err()
    }

    fn start(&self, input: KindInput, answered: Answered, window: &mut Window, cx: &mut App) -> KindView {
        let (targets, found) = characters(&input).unwrap_or_default();
        let front = front(&input.front, &targets, &found);
        let on_answered: super::OnAnswered = Rc::new(move |rating, summary, window, cx| {
            let verdict = match rating {
                Rating::Good | Rating::Easy => Verdict::Right,
                Rating::Hard => Verdict::Near,
                Rating::Again => Verdict::Wrong,
            };
            answered(Outcome { rating, verdict, summary }, window, cx);
        });
        let shown = input.shown;
        let view = cx.new(|cx| StrokeReview::word(&found, front, window, cx).host_grades(on_answered).shown_at(shown));
        let focus = view.read(cx).focus.clone();
        let key = {
            let view = view.clone();
            Rc::new(move |key: &str, _: &mut Window, cx: &mut App| view.update(cx, |r, cx| r.key(key, cx)))
                as Rc<dyn Fn(&str, &mut Window, &mut App) -> bool>
        };
        let probe = {
            let view = view.clone();
            Rc::new(move |cx: &App| {
                let s = view.read(cx).state_for_test();
                let mut m = serde_json::Map::new();
                let mut put = |k: &str, v: serde_json::Value| {
                    m.insert(k.to_owned(), v);
                };
                put("characters", s.characters.into());
                put("at", s.at.into());
                put("strokes", s.strokes.into());
                put("next", s.next.into());
                put("mistakes", s.mistakes.into());
                put("hints", s.hints.into());
                put("done", s.done.into());
                put("gave_up", s.gave_up.into());
                put("last_miss", s.last_miss.map(|m| m.label()).into());
                put("hinting", s.hinting.into());
                put("suggested", s.suggested.map(|r| r.label()).into());
                put("seconds", s.seconds.into());
                put("judge_ms", s.judge_ms.into());
                // Where the writing box is, for the hidden check's drags.
                let ink = view.read(cx).ink_for_test(cx).0;
                put(
                    "box",
                    ink.map(|b| {
                        serde_json::json!([f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height)])
                    })
                    .unwrap_or(serde_json::Value::Null),
                );
                serde_json::Value::Object(m)
            }) as Rc<dyn Fn(&App) -> serde_json::Value>
        };
        KindView { view: view.into(), focus: Some(focus), key: Some(key), probe: Some(probe) }
    }
}

/// The stroke-order field: each kanji of the word drawn with its strokes
/// numbered, on the back, the first look and the Cards tab (never the
/// front). Field `stroke_order`, drawn from the pack's data even when the
/// card has no such field.
pub struct StrokeOrderField;

impl FieldRenderer for StrokeOrderField {
    fn pack(&self) -> &str {
        learn_japanese::ID
    }

    fn fields(&self) -> &[&str] {
        &["stroke_order"]
    }

    fn computed(&self) -> &[&str] {
        &["stroke_order"]
    }

    fn render(&self, input: &FieldInput, c: ui::Colors, _: &App) -> Option<AnyElement> {
        if input.side == Side::Front {
            return None;
        }
        let pack = learn_japanese::installed()?;
        let targets = targets(input.other("character"), input.other("word").unwrap_or(""));
        let glyphs: Vec<Arc<Glyph>> = targets
            .iter()
            .filter_map(|t| pack.data.kanji(*t))
            .filter(StrokeReview::available)
            .map(|ch| Arc::new(Glyph::new(&ch.strokes)))
            .collect();
        if glyphs.is_empty() {
            return None;
        }
        // One figure per card and its characters, so a play or a toggle
        // survives the card's next frame.
        let key = format!("learn-stroke-card:{}:{}", input.card.heading, targets.iter().collect::<String>());
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_style(ui::Type::Caption).text_color(c.muted_foreground).child("Stroke order"))
                .child(StrokeDiagrams::new(key, glyphs, 160.))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would replace the standard one.
    use super::{front, targets};

    #[test]
    fn targets_come_from_the_character_field_then_kanji_then_kana() {
        assert_eq!(targets(Some("食"), "食べる"), vec!['食']);
        assert_eq!(targets(None, "食べる"), vec!['食']);
        assert_eq!(targets(Some("  "), "日本"), vec!['日', '本']);
        assert_eq!(targets(None, "ひらがな"), vec!['ひ', 'ら', 'が', 'な']);
        assert!(targets(None, "TV").is_empty());
    }

    #[test]
    fn the_front_blanks_what_is_written() {
        let fields = vec![
            ("word".to_owned(), "食".to_owned()),
            ("meaning".to_owned(), "eat, food".to_owned()),
            ("example".to_owned(), "食べる".to_owned()),
        ];
        let f = front(&fields, &['食'], &[]);
        assert_eq!(f.prompt.as_ref(), "eat, food");
        assert_eq!(f.detail.as_ref().map(|d| d.as_ref()), Some("＿べる"));
    }
}
