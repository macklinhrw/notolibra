//! Kana: script tests and conversion, mora splitting, search folding, and
//! romaji to kana as an IME converts it while typing.

/// Small kana that join the mora before them (remlang's
/// `SMALL_COMBINING_KANA`, kept the same so mora counts agree with it).
const SMALL_COMBINING: &[char] = &[
    'ぁ', 'ぃ', 'ぅ', 'ぇ', 'ぉ', 'ゃ', 'ゅ', 'ょ', 'ゎ', 'ゕ', 'ゖ', 'ァ', 'ィ', 'ゥ', 'ェ', 'ォ',
    'ャ', 'ュ', 'ョ', 'ヮ', 'ヵ', 'ヶ',
];

pub fn is_hiragana(c: char) -> bool {
    ('\u{3041}'..='\u{309F}').contains(&c)
}

pub fn is_katakana(c: char) -> bool {
    ('\u{30A0}'..='\u{30FF}').contains(&c)
        || ('\u{31F0}'..='\u{31FF}').contains(&c)
        || ('\u{FF66}'..='\u{FF9F}').contains(&c)
}

pub fn is_kana(c: char) -> bool {
    is_hiragana(c) || is_katakana(c)
}

/// Kanji (CJK ideographs, their extensions, 々 and 〆).
pub fn is_kanji(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3134F)
        || c == '々'
        || c == '〆'
}

/// Only kana, ー and ・ (remlang's `KANA_ONLY_PATTERN`).
pub fn is_kana_only(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| is_kana(c) || c == 'ー' || c == '・')
}

pub fn has_kanji(text: &str) -> bool {
    text.chars().any(is_kanji)
}

/// ァ..ヶ to ぁ..ゖ; everything else unchanged.
pub fn katakana_to_hiragana(text: &str) -> String {
    text.chars()
        .map(|c| match c as u32 {
            0x30A1..=0x30F6 => char::from_u32(c as u32 - 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// ぁ..ゖ to ァ..ヶ; everything else unchanged.
pub fn hiragana_to_katakana(text: &str) -> String {
    text.chars()
        .map(|c| match c as u32 {
            0x3041..=0x3096 => char::from_u32(c as u32 + 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// The key a form is searched by: katakana as hiragana, full-width ASCII as
/// ASCII, ASCII lowercase. A form and its query fold the same way.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let c = match c as u32 {
            0x30A1..=0x30F6 => char::from_u32(c as u32 - 0x60).unwrap_or(c),
            0xFF01..=0xFF5E => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            _ => c,
        };
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// A reading's morae: a small ゃ, ゅ, ょ (or ぁ…) joins the kana before it;
/// っ, ん and ー are morae of their own.
pub fn split_mora(kana: &str) -> Vec<String> {
    let mut morae: Vec<String> = Vec::new();
    for c in kana.chars() {
        if SMALL_COMBINING.contains(&c) && !morae.is_empty() {
            morae.last_mut().expect("not empty").push(c);
        } else {
            morae.push(c.to_string());
        }
    }
    morae
}

pub fn mora_count(kana: &str) -> usize {
    split_mora(kana).len()
}

// Romaji to kana.

/// Romaji syllables, after wāpuro romaji as IMEs take them (Hepburn and
/// Kunrei spellings both).
const ROMAJI: &[(&str, &str)] = &[
    ("a", "あ"),
    ("i", "い"),
    ("u", "う"),
    ("e", "え"),
    ("o", "お"),
    ("ka", "か"),
    ("ki", "き"),
    ("ku", "く"),
    ("ke", "け"),
    ("ko", "こ"),
    ("ga", "が"),
    ("gi", "ぎ"),
    ("gu", "ぐ"),
    ("ge", "げ"),
    ("go", "ご"),
    ("sa", "さ"),
    ("si", "し"),
    ("shi", "し"),
    ("su", "す"),
    ("se", "せ"),
    ("so", "そ"),
    ("za", "ざ"),
    ("zi", "じ"),
    ("ji", "じ"),
    ("zu", "ず"),
    ("ze", "ぜ"),
    ("zo", "ぞ"),
    ("ta", "た"),
    ("ti", "ち"),
    ("chi", "ち"),
    ("tu", "つ"),
    ("tsu", "つ"),
    ("te", "て"),
    ("to", "と"),
    ("da", "だ"),
    ("di", "ぢ"),
    ("du", "づ"),
    ("de", "で"),
    ("do", "ど"),
    ("na", "な"),
    ("ni", "に"),
    ("nu", "ぬ"),
    ("ne", "ね"),
    ("no", "の"),
    ("ha", "は"),
    ("hi", "ひ"),
    ("hu", "ふ"),
    ("fu", "ふ"),
    ("he", "へ"),
    ("ho", "ほ"),
    ("ba", "ば"),
    ("bi", "び"),
    ("bu", "ぶ"),
    ("be", "べ"),
    ("bo", "ぼ"),
    ("pa", "ぱ"),
    ("pi", "ぴ"),
    ("pu", "ぷ"),
    ("pe", "ぺ"),
    ("po", "ぽ"),
    ("ma", "ま"),
    ("mi", "み"),
    ("mu", "む"),
    ("me", "め"),
    ("mo", "も"),
    ("ya", "や"),
    ("yu", "ゆ"),
    ("yo", "よ"),
    ("ye", "いぇ"),
    ("ra", "ら"),
    ("ri", "り"),
    ("ru", "る"),
    ("re", "れ"),
    ("ro", "ろ"),
    ("la", "ぁ"),
    ("li", "ぃ"),
    ("lu", "ぅ"),
    ("le", "ぇ"),
    ("lo", "ぉ"),
    ("xa", "ぁ"),
    ("xi", "ぃ"),
    ("xu", "ぅ"),
    ("xe", "ぇ"),
    ("xo", "ぉ"),
    ("wa", "わ"),
    ("wi", "うぃ"),
    ("we", "うぇ"),
    ("wo", "を"),
    ("wyi", "ゐ"),
    ("wye", "ゑ"),
    ("kya", "きゃ"),
    ("kyi", "きぃ"),
    ("kyu", "きゅ"),
    ("kye", "きぇ"),
    ("kyo", "きょ"),
    ("gya", "ぎゃ"),
    ("gyi", "ぎぃ"),
    ("gyu", "ぎゅ"),
    ("gye", "ぎぇ"),
    ("gyo", "ぎょ"),
    ("sya", "しゃ"),
    ("syu", "しゅ"),
    ("sye", "しぇ"),
    ("syo", "しょ"),
    ("sha", "しゃ"),
    ("shu", "しゅ"),
    ("she", "しぇ"),
    ("sho", "しょ"),
    ("zya", "じゃ"),
    ("zyu", "じゅ"),
    ("zye", "じぇ"),
    ("zyo", "じょ"),
    ("ja", "じゃ"),
    ("ju", "じゅ"),
    ("je", "じぇ"),
    ("jo", "じょ"),
    ("jya", "じゃ"),
    ("jyu", "じゅ"),
    ("jye", "じぇ"),
    ("jyo", "じょ"),
    ("tya", "ちゃ"),
    ("tyu", "ちゅ"),
    ("tye", "ちぇ"),
    ("tyo", "ちょ"),
    ("cha", "ちゃ"),
    ("chu", "ちゅ"),
    ("che", "ちぇ"),
    ("cho", "ちょ"),
    ("cya", "ちゃ"),
    ("cyu", "ちゅ"),
    ("cye", "ちぇ"),
    ("cyo", "ちょ"),
    ("dya", "ぢゃ"),
    ("dyu", "ぢゅ"),
    ("dye", "ぢぇ"),
    ("dyo", "ぢょ"),
    ("tsa", "つぁ"),
    ("tsi", "つぃ"),
    ("tse", "つぇ"),
    ("tso", "つぉ"),
    ("tha", "てゃ"),
    ("thi", "てぃ"),
    ("thu", "てゅ"),
    ("the", "てぇ"),
    ("tho", "てょ"),
    ("dha", "でゃ"),
    ("dhi", "でぃ"),
    ("dhu", "でゅ"),
    ("dhe", "でぇ"),
    ("dho", "でょ"),
    ("twu", "とぅ"),
    ("dwu", "どぅ"),
    ("nya", "にゃ"),
    ("nyi", "にぃ"),
    ("nyu", "にゅ"),
    ("nye", "にぇ"),
    ("nyo", "にょ"),
    ("hya", "ひゃ"),
    ("hyi", "ひぃ"),
    ("hyu", "ひゅ"),
    ("hye", "ひぇ"),
    ("hyo", "ひょ"),
    ("bya", "びゃ"),
    ("byi", "びぃ"),
    ("byu", "びゅ"),
    ("bye", "びぇ"),
    ("byo", "びょ"),
    ("pya", "ぴゃ"),
    ("pyi", "ぴぃ"),
    ("pyu", "ぴゅ"),
    ("pye", "ぴぇ"),
    ("pyo", "ぴょ"),
    ("mya", "みゃ"),
    ("myi", "みぃ"),
    ("myu", "みゅ"),
    ("mye", "みぇ"),
    ("myo", "みょ"),
    ("rya", "りゃ"),
    ("ryi", "りぃ"),
    ("ryu", "りゅ"),
    ("rye", "りぇ"),
    ("ryo", "りょ"),
    ("fa", "ふぁ"),
    ("fi", "ふぃ"),
    ("fe", "ふぇ"),
    ("fo", "ふぉ"),
    ("fyu", "ふゅ"),
    ("va", "ゔぁ"),
    ("vi", "ゔぃ"),
    ("vu", "ゔ"),
    ("ve", "ゔぇ"),
    ("vo", "ゔぉ"),
    ("xya", "ゃ"),
    ("xyu", "ゅ"),
    ("xyo", "ょ"),
    ("lya", "ゃ"),
    ("lyu", "ゅ"),
    ("lyo", "ょ"),
    ("xtu", "っ"),
    ("ltu", "っ"),
    ("xtsu", "っ"),
    ("ltsu", "っ"),
    ("xwa", "ゎ"),
    ("lwa", "ゎ"),
    ("xka", "ゕ"),
    ("xke", "ゖ"),
    ("nn", "ん"),
    ("n'", "ん"),
    ("xn", "ん"),
    ("-", "ー"),
    (",", "、"),
    (".", "。"),
    ("[", "「"),
    ("]", "」"),
    ("~", "〜"),
];

fn romaji_lookup(key: &str) -> Option<&'static str> {
    ROMAJI.iter().find(|(r, _)| *r == key).map(|(_, k)| *k)
}

/// Some syllable starts with `prefix` (so more letters may complete it).
fn romaji_prefix(prefix: &str) -> bool {
    ROMAJI
        .iter()
        .any(|(r, _)| r.len() > prefix.len() && r.starts_with(prefix))
}

fn is_consonant(c: char) -> bool {
    c.is_ascii_lowercase() && !matches!(c, 'a' | 'i' | 'u' | 'e' | 'o')
}

/// Romaji as typed, the way an IME converts it: `taberu` → たべる, `kitte` →
/// きって (a doubled consonant is っ), `konnichiha`/`kon'ya` → こんにちは/こんや
/// (`nn` and `n'` are ん, and so is `n` before a consonant). Returns the kana
/// so far and the letters still pending (`"k"` in `"tabek"`), which an answer
/// box shows as typed until they complete a syllable. Letters that can't
/// start one, and anything not ASCII, pass through unchanged.
pub fn romaji_to_kana_typing(input: &str) -> (String, String) {
    let text: Vec<char> = input.chars().map(|c| c.to_ascii_lowercase()).collect();
    let mut out = String::new();
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        if !c.is_ascii() {
            out.push(c);
            i += 1;
            continue;
        }
        // "nn" is ん; before a vowel or y the second n also starts the next
        // syllable, so "onna" is おんな and "konnichiha" こんにちは.
        if c == 'n' && text.get(i + 1) == Some(&'n') {
            out.push('ん');
            let after = text.get(i + 2).copied();
            i += if matches!(after, Some('a' | 'i' | 'u' | 'e' | 'o' | 'y')) {
                1
            } else {
                2
            };
            continue;
        }
        // Longest syllable first.
        let mut matched = false;
        for len in (1..=4).rev() {
            if i + len > text.len() {
                continue;
            }
            let key: String = text[i..i + len].iter().collect();
            if let Some(kana) = romaji_lookup(&key) {
                out.push_str(kana);
                i += len;
                matched = true;
                break;
            }
        }
        if matched {
            continue;
        }
        let rest: String = text[i..].iter().collect();
        let next = text.get(i + 1).copied();
        if c == 'n' {
            match next {
                None => return (out, rest),
                Some(n) if is_consonant(n) && n != 'y' && n != 'n' => {
                    out.push('ん');
                    i += 1;
                    continue;
                }
                Some(n) if !n.is_ascii_alphabetic() && n != '\'' => {
                    out.push('ん');
                    i += 1;
                    continue;
                }
                _ => {}
            }
        }
        if is_consonant(c) && next == Some(c) {
            out.push('っ');
            i += 1;
            continue;
        }
        // "tch" (matcha) doubles the t as っ.
        if c == 't' && next == Some('c') && text.get(i + 2) == Some(&'h') {
            out.push('っ');
            i += 1;
            continue;
        }
        // An unfinished syllable at the end stays pending.
        if romaji_prefix(&rest) {
            return (out, rest);
        }
        out.push(c);
        i += 1;
    }
    (out, String::new())
}

/// Romaji to hiragana, finished: a trailing `n` becomes ん and other pending
/// letters are kept as typed.
pub fn romaji_to_kana(input: &str) -> String {
    let (mut kana, pending) = romaji_to_kana_typing(input);
    if pending == "n" {
        kana.push('ん');
    } else {
        kana.push_str(&pending);
    }
    kana
}

/// The text is romaji (ASCII letters, apostrophes, hyphens and spaces only).
pub fn looks_like_romaji(text: &str) -> bool {
    let t = text.trim();
    !t.is_empty()
        && t.chars().any(|c| c.is_ascii_alphabetic())
        && t.chars()
            .all(|c| c.is_ascii_alphabetic() || matches!(c, '\'' | '-' | ' '))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mora_split_joins_small_kana() {
        assert_eq!(split_mora("きょう"), vec!["きょ", "う"]);
        assert_eq!(split_mora("がっこう"), vec!["が", "っ", "こ", "う"]);
        assert_eq!(split_mora("しんぶん"), vec!["し", "ん", "ぶ", "ん"]);
        assert_eq!(split_mora("コーヒー"), vec!["コ", "ー", "ヒ", "ー"]);
        assert_eq!(split_mora("ティッシュ"), vec!["ティ", "ッ", "シュ"]);
        assert_eq!(mora_count("とうきょう"), 4);
        assert_eq!(mora_count(""), 0);
        // A leading small kana counts on its own, as remlang counts it.
        assert_eq!(split_mora("ゃあ"), vec!["ゃ", "あ"]);
    }

    #[test]
    fn romaji_converts_as_typed() {
        assert_eq!(romaji_to_kana("taberu"), "たべる");
        assert_eq!(romaji_to_kana("kitte"), "きって");
        assert_eq!(romaji_to_kana("matcha"), "まっちゃ");
        assert_eq!(romaji_to_kana("shinbun"), "しんぶん");
        assert_eq!(romaji_to_kana("sinbun"), "しんぶん");
        assert_eq!(romaji_to_kana("konnnichiha"), "こんにちは");
        assert_eq!(romaji_to_kana("kon'ya"), "こんや");
        assert_eq!(romaji_to_kana("konya"), "こにゃ");
        assert_eq!(romaji_to_kana("hon"), "ほん");
        assert_eq!(romaji_to_kana("onna"), "おんな");
        assert_eq!(romaji_to_kana("konnichiha"), "こんにちは");
        assert_eq!(romaji_to_kana("shinnyuu"), "しんにゅう");
        assert_eq!(romaji_to_kana("kan'an"), "かんあん");
        assert_eq!(romaji_to_kana("gakkou"), "がっこう");
        assert_eq!(romaji_to_kana("toukyou"), "とうきょう");
        assert_eq!(romaji_to_kana("chotto"), "ちょっと");
        assert_eq!(romaji_to_kana("tsukue"), "つくえ");
        assert_eq!(romaji_to_kana("jisho"), "じしょ");
        assert_eq!(romaji_to_kana("ko-hi-"), "こーひー");
        assert_eq!(romaji_to_kana("TABERU"), "たべる");
        assert_eq!(romaji_to_kana("xtu"), "っ");
        assert_eq!(romaji_to_kana("fairu"), "ふぁいる");
        assert_eq!(romaji_to_kana("wo"), "を");
    }

    #[test]
    fn romaji_keeps_unfinished_letters_pending() {
        assert_eq!(romaji_to_kana_typing("tabe"), ("たべ".into(), "".into()));
        assert_eq!(romaji_to_kana_typing("tabek"), ("たべ".into(), "k".into()));
        assert_eq!(romaji_to_kana_typing("ky"), ("".into(), "ky".into()));
        assert_eq!(romaji_to_kana_typing("hon"), ("ほ".into(), "n".into()));
        assert_eq!(romaji_to_kana_typing("ts"), ("".into(), "ts".into()));
        assert_eq!(romaji_to_kana_typing("kit"), ("き".into(), "t".into()));
        assert_eq!(romaji_to_kana_typing("kitt"), ("きっ".into(), "t".into()));
        // Kana already typed passes through.
        assert_eq!(romaji_to_kana("たべru"), "たべる");
    }

    #[test]
    fn folding_matches_scripts() {
        assert_eq!(fold("テレビ"), "てれび");
        assert_eq!(fold("ＣＤプレーヤー"), "cdぷれーやー");
        assert_eq!(katakana_to_hiragana("タベル"), "たべる");
        assert_eq!(hiragana_to_katakana("たべる"), "タベル");
        assert!(is_kana_only("たべる"));
        assert!(!is_kana_only("食べる"));
        assert!(looks_like_romaji("taberu"));
        assert!(!looks_like_romaji("食べる"));
    }
}
