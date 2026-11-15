//! Furigana: a word split so each run of kanji carries its part of the
//! reading (食べる + たべる → 食[た] べる). Kana in the word must match the
//! reading where they stand; a run of kanji takes the fewest kana that let
//! the rest match. A word that can't be aligned carries the whole reading.

use pack_japanese::kana::{is_kana, katakana_to_hiragana};

/// One piece of a word: its text, and the reading over it (kanji only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub ruby: Option<String>,
}

fn is_plain(c: char) -> bool {
    is_kana(c) || c == 'ー'
}

/// `word` with `reading` over its kanji.
pub fn furigana(word: &str, reading: &str) -> Vec<Piece> {
    let word = word.trim();
    let reading: Vec<char> = katakana_to_hiragana(reading.trim()).chars().filter(|c| !c.is_whitespace()).collect();
    // Runs of kana (matched as written) and of anything else (read).
    let mut runs: Vec<(bool, String)> = Vec::new();
    for c in word.chars() {
        let plain = is_plain(c);
        match runs.last_mut() {
            Some((p, text)) if *p == plain => text.push(c),
            _ => runs.push((plain, c.to_string())),
        }
    }
    if runs.iter().all(|(plain, _)| *plain) || reading.is_empty() {
        return vec![Piece { text: word.to_owned(), ruby: None }];
    }
    let mut out = Vec::new();
    if align(&runs, 0, &reading, 0, &mut out) {
        return out;
    }
    vec![Piece { text: word.to_owned(), ruby: Some(reading.into_iter().collect()) }]
}

fn align(runs: &[(bool, String)], r: usize, reading: &[char], at: usize, out: &mut Vec<Piece>) -> bool {
    let Some((plain, text)) = runs.get(r) else { return at == reading.len() };
    if *plain {
        let kana: Vec<char> = katakana_to_hiragana(text).chars().collect();
        if reading.len() < at + kana.len() || reading[at..at + kana.len()] != kana[..] {
            return false;
        }
        out.push(Piece { text: text.clone(), ruby: None });
        if align(runs, r + 1, reading, at + kana.len(), out) {
            return true;
        }
        out.pop();
        return false;
    }
    // Kanji: one kana or more, fewest first, leaving one for each later kanji run.
    let later_kanji = runs[r + 1..].iter().filter(|(p, _)| !*p).count();
    let later_kana: usize = runs[r + 1..].iter().filter(|(p, _)| *p).map(|(_, t)| t.chars().count()).sum();
    let most = reading.len().saturating_sub(at + later_kanji + later_kana);
    for len in 1..=most {
        out.push(Piece { text: text.clone(), ruby: Some(reading[at..at + len].iter().collect()) });
        if align(runs, r + 1, reading, at + len, out) {
            return true;
        }
        out.pop();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(pieces: &[Piece]) -> String {
        pieces
            .iter()
            .map(|p| match &p.ruby {
                Some(r) => format!("{}[{r}]", p.text),
                None => p.text.clone(),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn kanji_carry_their_part_of_the_reading() {
        assert_eq!(show(&furigana("食べる", "たべる")), "食[た] べる");
        assert_eq!(show(&furigana("学校", "がっこう")), "学校[がっこう]");
        assert_eq!(show(&furigana("取り扱い", "とりあつかい")), "取[と] り 扱[あつか] い");
        assert_eq!(show(&furigana("お酒", "おさけ")), "お 酒[さけ]");
        assert_eq!(show(&furigana("テレビ", "てれび")), "テレビ");
        // Katakana in the reading matches katakana in the word.
        assert_eq!(show(&furigana("消しゴム", "けしごむ")), "消[け] しゴム");
        // A reading that doesn't fit: over the whole word.
        assert_eq!(show(&furigana("食べる", "のむ")), "食べる[のむ]");
    }
}
