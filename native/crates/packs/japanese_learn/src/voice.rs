//! Pitch-listen's readings: the word and a particle sung by the app's
//! voice (the `tts` crate's v2g) on a chosen accent.
//!
//! The voice speaks English: it has no Japanese reading of its own and no
//! accent to choose. What it does have is a pitch curve the model predicts
//! and then follows, so the curve is replaced: each mora is given in IPA
//! (the voice's phoneme set has ɯ, ɾ, ɕ, ʨ, ʦ, ɸ, ɴ), and its frames are
//! sung high or low as the accent's levels say, with a 40 ms glide between
//! them (`tts::native::Engine::synth_tuned`). Every choice is made the same
//! way, so the timbre never gives the answer away. The vowels and
//! consonants keep an English voice's colour; the highs and lows are the
//! point, and [`measure`] checks they are sung.

use pack_japanese::kana::{katakana_to_hiragana, split_mora};
use pack_japanese::pitch_levels;
use std::sync::{Mutex, OnceLock};

/// Sample rate of the voice.
pub const RATE: u32 = 24_000;
/// Samples per frame of the duration predictor (40 frames a second).
const FRAME: usize = 600;

/// A reading sung on an accent.
#[derive(Clone, Debug)]
pub struct Sung {
    pub samples: Vec<f32>,
    /// Each mora's samples (the word's, then the particle's), and whether it is high.
    pub morae: Vec<(std::ops::Range<usize>, bool)>,
    /// The two pitches sung (Hz).
    pub low: f32,
    pub high: f32,
}

/// One mora in the voice's phonemes.
pub fn ipa(mora: &str, next: Option<&str>) -> String {
    let m = katakana_to_hiragana(mora);
    let first = |s: Option<&str>| s.map(|s| ipa(s, None)).and_then(|p| p.chars().next());
    match m.as_str() {
        // ん takes the place of the next consonant.
        "ん" => match first(next) {
            Some('p' | 'b' | 'm') => "m".into(),
            Some('k' | 'ɡ') => "ŋ".into(),
            Some('t' | 'd' | 'n' | 'ʦ' | 'ʨ' | 'ɾ' | 'z' | 'ʥ') => "n".into(),
            _ => "ɴ".into(),
        },
        // っ: a catch before the next consonant.
        "っ" => "ʔ".into(),
        "ー" => "ː".into(),
        _ => {
            let mut chars = m.chars();
            let base = chars.next().map(|c| c.to_string()).unwrap_or_default();
            let small: String = chars.collect();
            let (consonant, vowel) = syllable(&base);
            match small.as_str() {
                "" => format!("{consonant}{vowel}"),
                "ゃ" | "ゅ" | "ょ" => {
                    let v = match small.as_str() {
                        "ゃ" => "a",
                        "ゅ" => "ɯ",
                        _ => "o",
                    };
                    match consonant {
                        "ɕ" | "ʨ" | "ʥ" | "ɲ" | "ç" => format!("{consonant}{v}"),
                        _ => format!("{consonant}j{v}"),
                    }
                }
                "ぁ" | "ぃ" | "ぅ" | "ぇ" | "ぉ" => {
                    let v = match small.as_str() {
                        "ぁ" => "a",
                        "ぃ" => "i",
                        "ぅ" => "ɯ",
                        "ぇ" => "e",
                        _ => "o",
                    };
                    let c = match base.as_str() {
                        "ふ" => "ɸ",
                        "て" => "t",
                        "で" => "d",
                        "う" => "w",
                        "ゔ" => "v",
                        _ => consonant,
                    };
                    format!("{c}{v}")
                }
                _ => format!("{consonant}{vowel}"),
            }
        }
    }
}

/// A kana's consonant and vowel.
fn syllable(kana: &str) -> (&'static str, &'static str) {
    const ROWS: [(&str, [&str; 5]); 19] = [
        ("", ["あ", "い", "う", "え", "お"]),
        ("k", ["か", "き", "く", "け", "こ"]),
        ("s", ["さ", "し", "す", "せ", "そ"]),
        ("t", ["た", "ち", "つ", "て", "と"]),
        ("n", ["な", "に", "ぬ", "ね", "の"]),
        ("h", ["は", "ひ", "ふ", "へ", "ほ"]),
        ("m", ["ま", "み", "む", "め", "も"]),
        ("j", ["や", "", "ゆ", "", "よ"]),
        ("ɾ", ["ら", "り", "る", "れ", "ろ"]),
        ("w", ["わ", "ゐ", "", "ゑ", "を"]),
        ("ɡ", ["が", "ぎ", "ぐ", "げ", "ご"]),
        ("z", ["ざ", "じ", "ず", "ぜ", "ぞ"]),
        ("d", ["だ", "ぢ", "づ", "で", "ど"]),
        ("b", ["ば", "び", "ぶ", "べ", "ぼ"]),
        ("p", ["ぱ", "ぴ", "ぷ", "ぺ", "ぽ"]),
        ("v", ["", "", "ゔ", "", ""]),
        ("", ["ぁ", "ぃ", "ぅ", "ぇ", "ぉ"]),
        ("j", ["ゃ", "", "ゅ", "", "ょ"]),
        ("w", ["ゎ", "", "", "", ""]),
    ];
    const VOWELS: [&str; 5] = ["a", "i", "ɯ", "e", "o"];
    for (consonant, row) in ROWS {
        if let Some(v) = row.iter().position(|k| !k.is_empty() && *k == kana) {
            // The consonants that change before i and u.
            let c = match (consonant, v) {
                ("s", 1) => "ɕ",
                ("t", 1) => "ʨ",
                ("t", 2) => "ʦ",
                ("n", 1) => "ɲ",
                ("h", 1) => "ç",
                ("h", 2) => "ɸ",
                ("z", 1) | ("d", 1) => "ʥ",
                ("d", 2) => "z",
                ("w", 4) => "",
                _ => consonant,
            };
            return (c, VOWELS[v]);
        }
    }
    ("", "a")
}

fn engine() -> &'static Mutex<Option<(tts::native::Engine, tts::text::Tokenizer)>> {
    static ENGINE: OnceLock<Mutex<Option<(tts::native::Engine, tts::text::Tokenizer)>>> = OnceLock::new();
    ENGINE.get_or_init(Default::default)
}

/// `reading` and the particle が sung on the accent `drop` (0: none). Slow
/// the first time (the voice loads); run it off the UI thread.
pub fn sing(reading: &str, drop: u8) -> Result<Sung, String> {
    let morae = split_mora(&katakana_to_hiragana(reading.trim()));
    if morae.is_empty() {
        return Err("no reading to sing".into());
    }
    let levels = pitch_levels(drop, morae.len());
    let mut groups: Vec<String> = morae.iter().enumerate().map(|(i, m)| ipa(m, morae.get(i + 1).map(String::as_str))).collect();
    groups.push("ɡa".into());
    let mut guard = engine().lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let engine = tts::native::v2g().map_err(|e| format!("The voice didn't load: {e}"))?;
        *guard = Some((engine, tts::text::Tokenizer::new()));
    }
    let (engine, tokenizer) = guard.as_mut().expect("loaded");
    let ids = tokenizer.ids(&groups.concat());
    // Each id's mora ($ at both ends: none).
    let mut owner = vec![None];
    for (g, group) in groups.iter().enumerate() {
        owner.extend(std::iter::repeat_n(Some(g), tokenizer.ids(group).len().saturating_sub(2)));
    }
    owner.push(None);
    if owner.len() != ids.len() {
        return Err("the reading's phonemes didn't line up".into());
    }
    let mut spans: Vec<(usize, usize)> = vec![(usize::MAX, 0); groups.len()];
    let (mut low, mut high) = (0., 0.);
    let samples = engine
        .synth_tuned(&ids, 0.9, |durations, f0| {
            // The voice's own pitch sets the two levels: about four semitones apart.
            let mut voiced: Vec<f32> = f0.iter().copied().filter(|f| *f > 60.).collect();
            voiced.sort_by(f32::total_cmp);
            let base = voiced.get(voiced.len() / 2).copied().unwrap_or(200.);
            (low, high) = (base * 0.9, base * 1.12);
            let mut target = Vec::with_capacity(f0.len());
            let mut at = 0;
            for (i, &d) in durations.iter().enumerate() {
                let hz = match owner[i] {
                    Some(g) => {
                        let span = &mut spans[g];
                        *span = (span.0.min(at), span.1.max(at + d));
                        if levels[g] { high } else { low }
                    }
                    None => low,
                };
                at += d;
                target.extend(std::iter::repeat_n(hz, 2 * d));
            }
            let k = 6;
            (0..target.len())
                .map(|i| {
                    let (a, b) = (i.saturating_sub(k), (i + k + 1).min(target.len()));
                    let mean = target[a..b].iter().sum::<f32>() / (b - a) as f32;
                    if f0.get(i).is_some_and(|f| *f < 40.) { f0[i] } else { mean }
                })
                .collect()
        })
        .map_err(|e| format!("The voice failed: {e}"))?;
    let morae =
        spans.iter().zip(&levels).map(|(&(a, b), &h)| ((a.min(b) * FRAME).min(samples.len())..(b * FRAME).min(samples.len()), h)).collect();
    Ok(Sung { samples, morae, low, high })
}

/// The pitch sung in `samples` (Hz): the median of 30 ms windows'
/// autocorrelation peaks, 80–500 Hz; 0 when none is voiced.
pub fn measure(samples: &[f32]) -> f32 {
    let mut found = Vec::new();
    for w in samples.windows(720).step_by(240) {
        let energy: f32 = w.iter().map(|v| v * v).sum();
        if energy < 1e-3 {
            continue;
        }
        let (mut best, mut lag) = (0f32, 0);
        for l in 48..300 {
            let r: f32 = w[..720 - l].iter().zip(&w[l..]).map(|(a, b)| a * b).sum();
            if r > best {
                (best, lag) = (r, l);
            }
        }
        if lag > 0 && best > 0.3 * energy {
            found.push(RATE as f32 / lag as f32);
        }
    }
    found.sort_by(f32::total_cmp);
    found.get(found.len() / 2).copied().unwrap_or(0.)
}

/// Whether each of the word's morae was sung at its level: its measured
/// pitch nearer its level's than the other's (morae too short to measure
/// pass). The particle is left out: a sentence's last sound creaks.
pub fn sung_as_marked(sung: &Sung) -> Vec<(f32, bool, bool)> {
    let word = &sung.morae[..sung.morae.len() - 1];
    word.iter()
        .map(|(range, high)| {
            let hz = measure(&sung.samples[range.clone()]);
            let ok = hz == 0. || ((hz - sung.high).abs() < (hz - sung.low).abs()) == *high;
            (hz, *high, ok)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn morae_in_the_voices_phonemes() {
        let say = |r: &str| {
            let m = split_mora(r);
            m.iter().enumerate().map(|(i, x)| ipa(x, m.get(i + 1).map(String::as_str))).collect::<Vec<_>>().join(".")
        };
        assert_eq!(say("たべる"), "ta.be.ɾɯ");
        assert_eq!(say("がっこう"), "ɡa.ʔ.ko.ɯ");
        assert_eq!(say("せんせい"), "se.ɴ.se.i");
        assert_eq!(say("しんぶん"), "ɕi.m.bɯ.ɴ");
        assert_eq!(say("しゃしん"), "ɕa.ɕi.ɴ");
        assert_eq!(say("きょう"), "kjo.ɯ");
        assert_eq!(say("テレビ"), "te.ɾe.bi");
        assert_eq!(say("ちず"), "ʨi.zɯ");
        // Every phoneme is one the voice has.
        let tokenizer = tts::text::Tokenizer::new();
        for word in ["たべる", "がっこう", "しゃしん", "ふぃるむ", "ぢゅう"] {
            let ipa = say(word).replace('.', "");
            assert_eq!(tokenizer.ids(&ipa).len(), ipa.chars().count() + 2, "{word}: {ipa}");
        }
    }

    #[test]
    #[ignore = "loads the voice (cargo test -p learn_japanese -- --ignored)"]
    fn the_voice_sings_each_accent() {
        for drop in [0, 1, 2] {
            let sung = sing("たべる", drop).unwrap();
            let marks = sung_as_marked(&sung);
            eprintln!("drop {drop}: low {:.0} high {:.0} {marks:?}", sung.low, sung.high);
            assert!(marks.iter().all(|m| m.2), "drop {drop}: {marks:?}");
        }
    }
}
