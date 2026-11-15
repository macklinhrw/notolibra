//! KaTeX's Unicode tables: `unicodeScripts.ts`, `unicodeSupOrSub.ts`,
//! `unicodeAccents.js`, `unicodeSymbols.js` (generated) and `wide-character.ts`.

use crate::error::ParseError;
use crate::tables::UNICODE_SYMBOLS;

/// `scriptData`: script families allowed in `\text{}` without font metrics.
const SCRIPTS: &[(&str, &[(u32, u32)])] = &[
    ("latin", &[(0x0100, 0x024f), (0x0300, 0x036f)]),
    ("cyrillic", &[(0x0400, 0x04ff)]),
    ("armenian", &[(0x0530, 0x058F)]),
    ("brahmic", &[(0x0900, 0x109F)]),
    ("georgian", &[(0x10A0, 0x10ff)]),
    ("cjk", &[(0x3000, 0x30FF), (0x4E00, 0x9FAF), (0xFF00, 0xFF60)]),
    ("hangul", &[(0xAC00, 0xD7AF)]),
];

/// `scriptFromCodepoint`.
pub fn script_from_codepoint(code: u32) -> Option<&'static str> {
    SCRIPTS.iter().find(|(_, blocks)| blocks.iter().any(|&(a, b)| code >= a && code <= b)).map(|(name, _)| *name)
}

/// The `<script>_fallback` CSS class.
pub fn script_fallback_class(code: u32) -> Option<&'static str> {
    Some(match script_from_codepoint(code)? {
        "latin" => "latin_fallback",
        "cyrillic" => "cyrillic_fallback",
        "armenian" => "armenian_fallback",
        "brahmic" => "brahmic_fallback",
        "georgian" => "georgian_fallback",
        "cjk" => "cjk_fallback",
        _ => "hangul_fallback",
    })
}

/// `supportedCodepoint`.
pub fn supported_codepoint(code: u32) -> bool {
    script_from_codepoint(code).is_some()
}

/// `uSubsAndSups`: a Unicode sub/superscript character's plain equivalent.
pub fn sub_or_sup(c: &str) -> Option<&'static str> {
    let mut chars = c.chars();
    let ch = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    Some(match ch {
        '₊' => "+",
        '₋' => "-",
        '₌' => "=",
        '₍' => "(",
        '₎' => ")",
        '₀' => "0",
        '₁' => "1",
        '₂' => "2",
        '₃' => "3",
        '₄' => "4",
        '₅' => "5",
        '₆' => "6",
        '₇' => "7",
        '₈' => "8",
        '₉' => "9",
        '\u{2090}' => "a",
        '\u{2091}' => "e",
        '\u{2095}' => "h",
        '\u{1D62}' => "i",
        '\u{2C7C}' => "j",
        '\u{2096}' => "k",
        '\u{2097}' => "l",
        '\u{2098}' => "m",
        '\u{2099}' => "n",
        '\u{2092}' => "o",
        '\u{209A}' => "p",
        '\u{1D63}' => "r",
        '\u{209B}' => "s",
        '\u{209C}' => "t",
        '\u{1D64}' => "u",
        '\u{1D65}' => "v",
        '\u{2093}' => "x",
        '\u{1D66}' => "β",
        '\u{1D67}' => "γ",
        '\u{1D68}' => "ρ",
        '\u{1D69}' => "\u{03d5}",
        '\u{1D6A}' => "χ",
        '⁺' => "+",
        '⁻' => "-",
        '⁼' => "=",
        '⁽' => "(",
        '⁾' => ")",
        '⁰' => "0",
        '¹' => "1",
        '²' => "2",
        '³' => "3",
        '⁴' => "4",
        '⁵' => "5",
        '⁶' => "6",
        '⁷' => "7",
        '⁸' => "8",
        '⁹' => "9",
        '\u{1D2C}' => "A",
        '\u{1D2E}' => "B",
        '\u{1D30}' => "D",
        '\u{1D31}' => "E",
        '\u{1D33}' => "G",
        '\u{1D34}' => "H",
        '\u{1D35}' => "I",
        '\u{1D36}' => "J",
        '\u{1D37}' => "K",
        '\u{1D38}' => "L",
        '\u{1D39}' => "M",
        '\u{1D3A}' => "N",
        '\u{1D3C}' => "O",
        '\u{1D3E}' => "P",
        '\u{1D3F}' => "R",
        '\u{1D40}' => "T",
        '\u{1D41}' => "U",
        '\u{2C7D}' => "V",
        '\u{1D42}' => "W",
        '\u{1D43}' => "a",
        '\u{1D47}' => "b",
        '\u{1D9C}' => "c",
        '\u{1D48}' => "d",
        '\u{1D49}' => "e",
        '\u{1DA0}' => "f",
        '\u{1D4D}' => "g",
        '\u{02B0}' => "h",
        '\u{2071}' => "i",
        '\u{02B2}' => "j",
        '\u{1D4F}' => "k",
        '\u{02E1}' => "l",
        '\u{1D50}' => "m",
        '\u{207F}' => "n",
        '\u{1D52}' => "o",
        '\u{1D56}' => "p",
        '\u{02B3}' => "r",
        '\u{02E2}' => "s",
        '\u{1D57}' => "t",
        '\u{1D58}' => "u",
        '\u{1D5B}' => "v",
        '\u{02B7}' => "w",
        '\u{02E3}' => "x",
        '\u{02B8}' => "y",
        '\u{1DBB}' => "z",
        '\u{1D5D}' => "β",
        '\u{1D5E}' => "γ",
        '\u{1D5F}' => "δ",
        '\u{1D60}' => "\u{03d5}",
        '\u{1D61}' => "χ",
        '\u{1DBF}' => "θ",
        _ => return None,
    })
}

/// `unicodeSubRegEx`: whether the character is one of the subscripts.
pub fn is_unicode_sub(c: &str) -> bool {
    c.chars().next().is_some_and(|ch| "₊₋₌₍₎₀₁₂₃₄₅₆₇₈₉ₐₑₕᵢⱼₖₗₘₙₒₚᵣₛₜᵤᵥₓᵦᵧᵨᵩᵪ".contains(ch))
}

/// `unicodeAccents`: a combining mark's (text, math) accent commands.
pub fn unicode_accent(c: char) -> Option<(&'static str, Option<&'static str>)> {
    Some(match c {
        '\u{0301}' => ("\\'", Some("\\acute")),
        '\u{0300}' => ("\\`", Some("\\grave")),
        '\u{0308}' => ("\\\"", Some("\\ddot")),
        '\u{0303}' => ("\\~", Some("\\tilde")),
        '\u{0304}' => ("\\=", Some("\\bar")),
        '\u{0306}' => ("\\u", Some("\\breve")),
        '\u{030c}' => ("\\v", Some("\\check")),
        '\u{0302}' => ("\\^", Some("\\hat")),
        '\u{0307}' => ("\\.", Some("\\dot")),
        '\u{030a}' => ("\\r", Some("\\mathring")),
        '\u{030b}' => ("\\H", None),
        '\u{0327}' => ("\\c", None),
        _ => return None,
    })
}

/// `unicodeSymbols[c]`: a precomposed letter's decomposition.
pub fn unicode_symbol(c: char) -> Option<&'static str> {
    UNICODE_SYMBOLS.binary_search_by_key(&c, |&(k, _)| k).ok().map(|i| UNICODE_SYMBOLS[i].1)
}

/// Whether `c` is a combining diacritical mark (U+0300–U+036F).
pub fn is_combining(c: char) -> bool {
    ('\u{0300}'..='\u{036f}').contains(&c)
}

/// `WideChar` (`wide-character.ts`).
#[derive(Clone, Copy, Debug)]
pub struct WideChar {
    pub math_class: &'static str,
    pub text_class: &'static str,
    pub font: &'static str,
}

const BOLD_UPRIGHT: WideChar = WideChar { math_class: "mathbf", text_class: "textbf", font: "Main-Bold" };
const ITALIC: WideChar = WideChar { math_class: "mathnormal", text_class: "textit", font: "Math-Italic" };
const BOLD_ITALIC: WideChar = WideChar { math_class: "boldsymbol", text_class: "boldsymbol", font: "Main-BoldItalic" };
const SCRIPT: WideChar = WideChar { math_class: "mathscr", text_class: "textscr", font: "Script-Regular" };
const NO_FONT: WideChar = WideChar { math_class: "", text_class: "", font: "" };
const FRAKTUR: WideChar = WideChar { math_class: "mathfrak", text_class: "textfrak", font: "Fraktur-Regular" };
const DOUBLE_STRUCK: WideChar = WideChar { math_class: "mathbb", text_class: "textbb", font: "AMS-Regular" };
const BOLD_FRAKTUR: WideChar = WideChar { math_class: "mathboldfrak", text_class: "textboldfrak", font: "Fraktur-Regular" };
const SANS_SERIF: WideChar = WideChar { math_class: "mathsf", text_class: "textsf", font: "SansSerif-Regular" };
const BOLD_SANS_SERIF: WideChar = WideChar { math_class: "mathboldsf", text_class: "textboldsf", font: "SansSerif-Bold" };
const ITALIC_SANS_SERIF: WideChar = WideChar { math_class: "mathitsf", text_class: "textitsf", font: "SansSerif-Italic" };
const MONOSPACE: WideChar = WideChar { math_class: "mathtt", text_class: "texttt", font: "Typewriter-Regular" };

const WIDE_LATIN: [WideChar; 26] = [
    BOLD_UPRIGHT,
    BOLD_UPRIGHT,
    ITALIC,
    ITALIC,
    BOLD_ITALIC,
    BOLD_ITALIC,
    SCRIPT,
    NO_FONT,
    NO_FONT,
    NO_FONT,
    FRAKTUR,
    FRAKTUR,
    DOUBLE_STRUCK,
    DOUBLE_STRUCK,
    BOLD_FRAKTUR,
    BOLD_FRAKTUR,
    SANS_SERIF,
    SANS_SERIF,
    BOLD_SANS_SERIF,
    BOLD_SANS_SERIF,
    ITALIC_SANS_SERIF,
    ITALIC_SANS_SERIF,
    NO_FONT,
    NO_FONT,
    MONOSPACE,
    MONOSPACE,
];
const WIDE_NUMERAL: [WideChar; 5] = [BOLD_UPRIGHT, NO_FONT, SANS_SERIF, BOLD_SANS_SERIF, MONOSPACE];

/// `wideCharacterFont`.
pub fn wide_character_font(wide: &str) -> Result<WideChar, ParseError> {
    let code = wide.chars().next().map_or(0, |c| c as u32);
    if (0x1D400..0x1D6A4).contains(&code) {
        Ok(WIDE_LATIN[((code - 0x1D400) / 26) as usize])
    } else if (0x1D7CE..=0x1D7FF).contains(&code) {
        Ok(WIDE_NUMERAL[((code - 0x1D7CE) / 10) as usize])
    } else if code == 0x1D6A5 || code == 0x1D6A6 {
        Ok(WIDE_LATIN[0])
    } else if 0x1D6A6 < code && code < 0x1D7CE {
        Ok(NO_FONT)
    } else {
        Err(ParseError::new(format!("Unsupported character: {wide}")))
    }
}
