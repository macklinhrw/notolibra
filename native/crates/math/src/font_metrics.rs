//! `fontMetrics.ts`: TeX's font parameters (sigmas and xis) and per-glyph
//! metrics from `fontMetricsData.js` (generated into `tables.rs`).

use crate::parse_node::Mode;
use crate::tables::METRICS;
use crate::unicode::supported_codepoint;
use std::collections::HashMap;
use std::sync::LazyLock;

/// `CharacterMetrics`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CharacterMetrics {
    pub depth: f64,
    pub height: f64,
    pub italic: f64,
    pub skew: f64,
    pub width: f64,
}

static FONTS: LazyLock<HashMap<&'static str, &'static [(u32, [f64; 5])]>> =
    LazyLock::new(|| METRICS.iter().map(|&(name, rows)| (name, rows)).collect());

/// `extraCharacterMap`: Latin-1 and Cyrillic letters measured as a similar Latin glyph.
fn extra_character(c: char) -> Option<char> {
    Some(match c {
        'Å' => 'A',
        'Ð' => 'D',
        'Þ' => 'o',
        'å' => 'a',
        'ð' => 'd',
        'þ' => 'o',
        'А' => 'A',
        'Б' => 'B',
        'В' => 'B',
        'Г' => 'F',
        'Д' => 'A',
        'Е' => 'E',
        'Ж' => 'K',
        'З' => '3',
        'И' => 'N',
        'Й' => 'N',
        'К' => 'K',
        'Л' => 'N',
        'М' => 'M',
        'Н' => 'H',
        'О' => 'O',
        'П' => 'N',
        'Р' => 'P',
        'С' => 'C',
        'Т' => 'T',
        'У' => 'y',
        'Ф' => 'O',
        'Х' => 'X',
        'Ц' => 'U',
        'Ч' => 'h',
        'Ш' => 'W',
        'Щ' => 'W',
        'Ъ' => 'B',
        'Ы' => 'X',
        'Ь' => 'B',
        'Э' => '3',
        'Ю' => 'X',
        'Я' => 'R',
        'а' => 'a',
        'б' => 'b',
        'в' => 'a',
        'г' => 'r',
        'д' => 'y',
        'е' => 'e',
        'ж' => 'm',
        'з' => 'e',
        'и' => 'n',
        'й' => 'n',
        'к' => 'n',
        'л' => 'n',
        'м' => 'm',
        'н' => 'n',
        'о' => 'o',
        'п' => 'n',
        'р' => 'p',
        'с' => 'c',
        'т' => 'o',
        'у' => 'y',
        'ф' => 'b',
        'х' => 'x',
        'ц' => 'n',
        'ч' => 'n',
        'ш' => 'w',
        'щ' => 'w',
        'ъ' => 'a',
        'ы' => 'm',
        'ь' => 'a',
        'э' => 'e',
        'ю' => 'm',
        'я' => 'r',
        _ => return None,
    })
}

fn lookup(font: &str, code: u32) -> Option<[f64; 5]> {
    let rows = FONTS.get(font)?;
    rows.binary_search_by_key(&code, |&(c, _)| c).ok().map(|i| rows[i].1)
}

/// `fontMetricsData[font][code]`, without fallbacks.
pub fn raw_metrics(font: &str, code: u32) -> Option<[f64; 5]> {
    lookup(font, code)
}

/// The UTF-16 code unit KaTeX's `charCodeAt(0)` sees: astral characters give
/// their high surrogate.
pub fn char_code_at0(text: &str) -> u32 {
    match text.chars().next() {
        Some(c) if (c as u32) >= 0x10000 => 0xD800 + (((c as u32) - 0x10000) >> 10),
        Some(c) => c as u32,
        None => 0,
    }
}

/// `getCharacterMetrics`.
pub fn get_character_metrics(character: &str, font: &str, mode: Mode) -> Option<CharacterMetrics> {
    let mut ch = char_code_at0(character);
    let mut metrics = lookup(font, ch);
    if metrics.is_none()
        && let Some(extra) = character.chars().next().and_then(extra_character)
    {
        ch = extra as u32;
        metrics = lookup(font, ch);
    }
    if metrics.is_none() && mode == Mode::Text && supported_codepoint(ch) {
        metrics = lookup(font, 77); // 'M'
    }
    metrics.map(|m| CharacterMetrics { depth: m[0], height: m[1], italic: m[2], skew: m[3], width: m[4] })
}

/// Whether KaTeX has metrics for `font` at all.
pub fn has_font(font: &str) -> bool {
    FONTS.contains_key(font)
}

/// `FontMetrics`: the sigmas and xis at one of three size indexes.
#[derive(Clone, Copy, Debug)]
pub struct FontMetrics {
    pub css_em_per_mu: f64,
    pub slant: f64,
    pub space: f64,
    pub stretch: f64,
    pub shrink: f64,
    pub x_height: f64,
    pub quad: f64,
    pub extra_space: f64,
    pub num1: f64,
    pub num2: f64,
    pub num3: f64,
    pub denom1: f64,
    pub denom2: f64,
    pub sup1: f64,
    pub sup2: f64,
    pub sup3: f64,
    pub sub1: f64,
    pub sub2: f64,
    pub sup_drop: f64,
    pub sub_drop: f64,
    pub delim1: f64,
    pub delim2: f64,
    pub axis_height: f64,
    pub default_rule_thickness: f64,
    pub big_op_spacing1: f64,
    pub big_op_spacing2: f64,
    pub big_op_spacing3: f64,
    pub big_op_spacing4: f64,
    pub big_op_spacing5: f64,
    pub sqrt_rule_thickness: f64,
    pub pt_per_em: f64,
    pub double_rule_sep: f64,
    pub array_rule_width: f64,
    pub fboxsep: f64,
    pub fboxrule: f64,
}

fn metrics(i: usize) -> FontMetrics {
    const QUAD: [f64; 3] = [1.000, 1.171, 1.472];
    let pick = |v: [f64; 3]| v[i];
    FontMetrics {
        css_em_per_mu: QUAD[i] / 18.0,
        slant: pick([0.250, 0.250, 0.250]),
        space: 0.0,
        stretch: 0.0,
        shrink: 0.0,
        x_height: pick([0.431, 0.431, 0.431]),
        quad: QUAD[i],
        extra_space: 0.0,
        num1: pick([0.677, 0.732, 0.925]),
        num2: pick([0.394, 0.384, 0.387]),
        num3: pick([0.444, 0.471, 0.504]),
        denom1: pick([0.686, 0.752, 1.025]),
        denom2: pick([0.345, 0.344, 0.532]),
        sup1: pick([0.413, 0.503, 0.504]),
        sup2: pick([0.363, 0.431, 0.404]),
        sup3: pick([0.289, 0.286, 0.294]),
        sub1: pick([0.150, 0.143, 0.200]),
        sub2: pick([0.247, 0.286, 0.400]),
        sup_drop: pick([0.386, 0.353, 0.494]),
        sub_drop: pick([0.050, 0.071, 0.100]),
        delim1: pick([2.390, 1.700, 1.980]),
        delim2: pick([1.010, 1.157, 1.420]),
        axis_height: pick([0.250, 0.250, 0.250]),
        default_rule_thickness: pick([0.04, 0.049, 0.049]),
        big_op_spacing1: pick([0.111, 0.111, 0.111]),
        big_op_spacing2: pick([0.166, 0.166, 0.166]),
        big_op_spacing3: pick([0.2, 0.2, 0.2]),
        big_op_spacing4: pick([0.6, 0.611, 0.611]),
        big_op_spacing5: pick([0.1, 0.143, 0.143]),
        sqrt_rule_thickness: pick([0.04, 0.04, 0.04]),
        pt_per_em: pick([10.0, 10.0, 10.0]),
        double_rule_sep: pick([0.2, 0.2, 0.2]),
        array_rule_width: pick([0.04, 0.04, 0.04]),
        fboxsep: pick([0.3, 0.3, 0.3]),
        fboxrule: pick([0.04, 0.04, 0.04]),
    }
}

static GLOBAL: LazyLock<[FontMetrics; 3]> = LazyLock::new(|| [metrics(0), metrics(1), metrics(2)]);

/// `getGlobalMetrics`.
pub fn get_global_metrics(size: usize) -> &'static FontMetrics {
    let index = if size >= 5 {
        0
    } else if size >= 3 {
        1
    } else {
        2
    };
    &GLOBAL[index]
}
