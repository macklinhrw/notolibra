//! Grading the pack's reviews. The app suggests a rating; the learner can
//! choose another (docs/learn-language-courses.md, section 3).
//!
//! - `reading`: the kana typed against the card's reading (any of them),
//!   katakana and hiragana alike, romaji still pending converted. Right is
//!   Good (Easy when answered within [`QUICK`]); a near miss (one mora off, in a
//!   word of three or more: a long vowel or a small っ) is Hard; else Again.
//! - `pitch`: the drop marked against the card's accents: right is Good
//!   (Easy within [`QUICK`]), else Again.
//! - `pitch-listen`: the choices to hear ([`choices`]), and the one picked:
//!   right is Good, else Again.

use learn::schedule::Rating;
use learn::typed::Verdict;
use pack_japanese::kana::{katakana_to_hiragana, romaji_to_kana, split_mora};
use pack_japanese::pitch_levels;
use std::time::Duration;

/// An answer this quick, and right, is Easy.
pub const QUICK: Duration = Duration::from_secs(4);

/// The app's grade: how it compares, and the rating it suggests.
#[derive(Clone, Debug, PartialEq)]
pub struct Graded {
    pub verdict: Verdict,
    pub rating: Rating,
    /// What the learner is told, in a line.
    pub summary: String,
}

fn kana_of(text: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_whitespace() && *c != '・').collect();
    katakana_to_hiragana(&romaji_to_kana(&text.to_lowercase()))
}

/// The edit distance between two lists of morae.
fn distance(a: &[String], b: &[String]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut last = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let next = (last + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            last = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

/// A typed reading against the card's readings.
pub fn reading(typed: &str, readings: &[String], took: Duration) -> Graded {
    let typed = kana_of(typed);
    let expected: Vec<String> = readings.iter().map(|r| kana_of(r)).filter(|r| !r.is_empty()).collect();
    let shown = expected.first().cloned().unwrap_or_default();
    if typed.is_empty() {
        return Graded { verdict: Verdict::Wrong, rating: Rating::Again, summary: format!("The reading is {shown}.") };
    }
    if expected.iter().any(|r| *r == typed) {
        let rating = if took <= QUICK { Rating::Easy } else { Rating::Good };
        return Graded { verdict: Verdict::Right, rating, summary: "Right.".to_owned() };
    }
    let typed_morae = split_mora(&typed);
    let near = expected.iter().find(|r| {
        let morae = split_mora(r);
        morae.len() >= 3 && distance(&typed_morae, &morae) == 1
    });
    match near {
        Some(r) => Graded { verdict: Verdict::Near, rating: Rating::Hard, summary: format!("Nearly: the reading is {r}.") },
        None => Graded { verdict: Verdict::Wrong, rating: Rating::Again, summary: format!("The reading is {shown}.") },
    }
}

/// The pitch pattern's name, as the review says it.
pub fn pattern_name(drop: u8, morae: usize) -> &'static str {
    match pack_japanese::pitch_pattern(drop, morae) {
        Some(pack_japanese::PitchPattern::Heiban) => "heiban (no fall)",
        Some(pack_japanese::PitchPattern::Atamadaka) => "atamadaka (falls after the first mora)",
        Some(pack_japanese::PitchPattern::Nakadaka) => "nakadaka (falls inside the word)",
        Some(pack_japanese::PitchPattern::Odaka) => "odaka (falls after the last mora, onto the particle)",
        None => "a fall past the word",
    }
}

/// A marked drop against the card's accents.
pub fn pitch(marked: u8, accents: &[u8], morae: usize, took: Duration) -> Graded {
    if accents.contains(&marked) {
        let rating = if took <= QUICK { Rating::Easy } else { Rating::Good };
        let also = accents.iter().filter(|a| **a != marked).map(|a| a.to_string()).collect::<Vec<_>>();
        let summary = if also.is_empty() {
            format!("Right: {}.", pattern_name(marked, morae))
        } else {
            format!("Right: {}. Also said: {}.", pattern_name(marked, morae), also.join(", "))
        };
        return Graded { verdict: Verdict::Right, rating, summary };
    }
    let right = accents.first().copied().unwrap_or(0);
    Graded { verdict: Verdict::Wrong, rating: Rating::Again, summary: format!("It is {}: {}.", right, pattern_name(right, morae)) }
}

/// The drops pitch-listen plays: the right one and up to two others that
/// sound different (their highs and lows, with the particle, differ from
/// every right accent's), in order of the drop.
pub fn choices(accents: &[u8], morae: usize) -> Vec<u8> {
    let Some(&right) = accents.first() else { return Vec::new() };
    let levels = |d: u8| pitch_levels(d, morae);
    let rights: Vec<Vec<bool>> = accents.iter().map(|&a| levels(a)).collect();
    let n = morae as u8;
    // Heiban and atamadaka first, then the neighbours of the right drop, then odaka.
    let mut order = vec![0, 1, right.saturating_sub(1), right + 1, n];
    order.extend(2..n);
    let mut out = vec![right];
    for d in order {
        if out.len() >= 3 || d > n {
            continue;
        }
        let l = levels(d);
        if !out.contains(&d) && !rights.contains(&l) && !out.iter().any(|&o| levels(o) == l) {
            out.push(d);
        }
    }
    out.sort_unstable();
    out
}

/// A pick among the choices.
pub fn listen(picked: u8, accents: &[u8], morae: usize) -> Graded {
    if accents.contains(&picked) {
        Graded { verdict: Verdict::Right, rating: Rating::Good, summary: format!("Right: {}.", pattern_name(picked, morae)) }
    } else {
        let right = accents.first().copied().unwrap_or(0);
        Graded { verdict: Verdict::Wrong, rating: Rating::Again, summary: format!("It is {}: {}.", right, pattern_name(right, morae)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reading_is_graded_by_kana() {
        let r = vec!["たべる".to_owned()];
        let slow = Duration::from_secs(9);
        assert_eq!(reading("たべる", &r, slow).rating, Rating::Good);
        assert_eq!(reading("タベル", &r, Duration::from_secs(1)).rating, Rating::Easy);
        // Romaji still pending converts.
        assert_eq!(reading("taberu", &r, slow).verdict, Verdict::Right);
        assert_eq!(reading("たべ", &r, slow).verdict, Verdict::Near);
        assert_eq!(reading("のむ", &r, slow).rating, Rating::Again);
        assert_eq!(reading("", &r, slow).verdict, Verdict::Wrong);
        // A long vowel or small っ missing is near.
        let g = vec!["がっこう".to_owned()];
        assert_eq!(reading("がこう", &g, slow).rating, Rating::Hard);
    }

    #[test]
    fn pitch_is_right_on_any_accent() {
        assert_eq!(pitch(2, &[2], 3, Duration::from_secs(9)).rating, Rating::Good);
        assert_eq!(pitch(0, &[0, 2], 3, Duration::from_secs(1)).rating, Rating::Easy);
        let wrong = pitch(1, &[2], 3, Duration::from_secs(9));
        assert_eq!(wrong.rating, Rating::Again);
        assert!(wrong.summary.contains("nakadaka"), "{}", wrong.summary);
    }

    #[test]
    fn choices_sound_different() {
        // たべる (3 morae, drop 2): heiban, atamadaka and the right one.
        assert_eq!(choices(&[2], 3), vec![0, 1, 2]);
        // いぬ (odaka, 2): differs from heiban only on the particle, which is played.
        assert_eq!(choices(&[2], 2), vec![0, 1, 2]);
        // One mora: heiban or atamadaka.
        assert_eq!(choices(&[1], 1), vec![0, 1]);
        for (accents, morae) in [(vec![0], 4), (vec![3], 4), (vec![1], 2)] {
            let c = choices(&accents, morae);
            assert!(c.contains(&accents[0]) && c.len() == 3, "{c:?}");
            let mut levels: Vec<Vec<bool>> = c.iter().map(|&d| pitch_levels(d, morae)).collect();
            levels.dedup();
            assert_eq!(levels.len(), 3);
        }
        assert_eq!(listen(2, &[2], 3).rating, Rating::Good);
        assert_eq!(listen(0, &[2], 3).rating, Rating::Again);
    }
}
