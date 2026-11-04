//! Small helpers over inline runs: entities, plain text, lines, prefixes.

use crate::convert::{is_soft, SOFT};
use crate::{Block, Inline};

/// Pushes `inline`, merging text into a preceding text (never into or from
/// a soft break, which stays its own element while lifting).
pub(crate) fn merge_push(out: &mut Vec<Inline>, inline: Inline) {
    if let Inline::Text(new) = &inline {
        if new.is_empty() {
            return;
        }
        if new != SOFT
            && let Some(Inline::Text(last)) = out.last_mut()
                && last != SOFT {
                    last.push_str(new);
                    return;
                }
    }
    out.push(inline);
}

/// The text of inlines, without formatting: line breaks as `\n`, soft
/// breaks as spaces.
pub(crate) fn plain(inlines: &[Inline]) -> String {
    let mut out = String::new();
    plain_into(inlines, &mut out);
    out
}

fn plain_into(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Text(t) if t == SOFT => out.push(' '),
            Inline::Text(t) | Inline::Code(t) | Inline::Math(t) => out.push_str(t),
            Inline::Emphasis(c) | Inline::Strong(c) | Inline::Strike(c) => plain_into(c, out),
            Inline::Link(l) => plain_into(&l.text, out),
            Inline::LineBreak => out.push('\n'),
        }
    }
}

/// A paragraph's lines, split at hard and soft breaks.
pub(crate) fn lines(inlines: &[Inline]) -> Vec<Vec<Inline>> {
    let mut out = vec![Vec::new()];
    for inline in inlines {
        if *inline == Inline::LineBreak || is_soft(inline) {
            out.push(Vec::new());
        } else {
            out.last_mut().unwrap().push(inline.clone());
        }
    }
    out
}

/// Lines joined back into one run, with soft breaks between them (so they
/// reflow), each line's indentation removed.
pub(crate) fn join_soft(lines: &[Vec<Inline>]) -> Vec<Inline> {
    let mut out = Vec::new();
    for line in lines {
        let line = trim_start(line.clone());
        if line.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(Inline::Text(SOFT.to_string()));
        }
        for inline in line {
            merge_push(&mut out, inline);
        }
    }
    out
}

/// Lines joined with hard breaks (the layout kept).
pub(crate) fn join_hard(lines: &[Vec<Inline>]) -> Vec<Inline> {
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            out.push(Inline::LineBreak);
        }
        for inline in line.iter().cloned() {
            merge_push(&mut out, inline);
        }
    }
    out
}

/// Whitespace (including no-break spaces from `&nbsp;` indentation) removed
/// from the start of a run.
pub(crate) fn trim_start(mut line: Vec<Inline>) -> Vec<Inline> {
    while let Some(first) = line.first_mut() {
        match first {
            Inline::Text(t) => {
                let trimmed = t.trim_start().to_string();
                if trimmed.is_empty() {
                    line.remove(0);
                } else {
                    *t = trimmed;
                    break;
                }
            }
            Inline::LineBreak => {
                line.remove(0);
            }
            _ => break,
        }
    }
    line
}

pub(crate) fn trim_end(mut line: Vec<Inline>) -> Vec<Inline> {
    while let Some(last) = line.last_mut() {
        match last {
            Inline::Text(t) => {
                let trimmed = t.trim_end().to_string();
                if trimmed.is_empty() {
                    line.pop();
                } else {
                    *t = trimmed;
                    break;
                }
            }
            Inline::LineBreak => {
                line.pop();
            }
            _ => break,
        }
    }
    line
}

pub(crate) fn trim(line: Vec<Inline>) -> Vec<Inline> {
    trim_end(trim_start(line))
}

/// Whether a line starts with indentation (spaces or `&nbsp;`s).
pub(crate) fn indented(line: &[Inline]) -> bool {
    matches!(line.first(), Some(Inline::Text(t)) if t.starts_with([' ', '\u{a0}', '\t']))
}

/// The leading text of a line (its first inline, when that's text).
pub(crate) fn leading_text(line: &[Inline]) -> &str {
    match line.first() {
        Some(Inline::Text(t)) => t,
        _ => "",
    }
}

/// Removes the first `n` bytes of the line's leading text.
pub(crate) fn drop_prefix(mut line: Vec<Inline>, n: usize) -> Vec<Inline> {
    if let Some(Inline::Text(t)) = line.first_mut() {
        if n >= t.len() {
            line.remove(0);
        } else {
            *t = t[n..].to_string();
        }
    }
    line
}

/// Removes a leading separator (` - `, ` — `, ` – `, `: `) and spaces.
pub(crate) fn drop_separator(line: Vec<Inline>) -> Vec<Inline> {
    let line = trim_start(line);
    let lead = leading_text(&line);
    for sep in ["—", "–", "-", ":"] {
        if let Some(rest) = lead.strip_prefix(sep)
            && (rest.is_empty() || rest.starts_with(char::is_whitespace)) {
                let n = lead.len() - rest.len();
                return trim_start(drop_prefix(line, n));
            }
    }
    line
}

/// Whether a run has no visible content.
pub(crate) fn is_blank(inlines: &[Inline]) -> bool {
    plain(inlines).trim().is_empty()
}

/// A paragraph block from inlines, or nothing when they're blank.
pub(crate) fn paragraph(inlines: Vec<Inline>) -> Option<Block> {
    let inlines = trim(inlines);
    (!is_blank(&inlines)).then_some(Block::Paragraph(inlines))
}

/// An identifier-like name (`n_samples`, `*args`, `**kwargs`, `self.x`, `T`).
pub(crate) fn is_name(s: &str) -> bool {
    let s = s.trim_start_matches('*').trim_start_matches("...");
    !s.is_empty()
        && s.len() <= 64
        && s.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
        && s.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '$'))
}

/// `word` with its first letter in upper case.
pub(crate) fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// An HTML entity (`&nbsp;`, `&#39;`, `&#x27;`) as text, or `None` if unknown.
pub(crate) fn decode_entity(raw: &str) -> Option<String> {
    let name = raw.strip_prefix('&')?.strip_suffix(';')?;
    if let Some(num) = name.strip_prefix('#') {
        let code = match num.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => num.parse().ok()?,
        };
        let c = char::from_u32(code).filter(|&c| c != '\0').unwrap_or('\u{fffd}');
        return Some(c.to_string());
    }
    let c = match name {
        "nbsp" => '\u{a0}',
        "lt" => '<',
        "gt" => '>',
        "amp" => '&',
        "quot" => '"',
        "apos" => '\'',
        "ensp" => '\u{2002}',
        "emsp" => '\u{2003}',
        "thinsp" => '\u{2009}',
        "ndash" => '–',
        "mdash" => '—',
        "hellip" => '…',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "laquo" => '«',
        "raquo" => '»',
        "bull" => '•',
        "middot" => '·',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "deg" => '°',
        "plusmn" => '±',
        "times" => '×',
        "divide" => '÷',
        "minus" => '−',
        "le" => '≤',
        "ge" => '≥',
        "ne" => '≠',
        "asymp" => '≈',
        "infin" => '∞',
        "larr" => '←',
        "rarr" => '→',
        "uarr" => '↑',
        "darr" => '↓',
        "harr" => '↔',
        "lArr" => '⇐',
        "rArr" => '⇒',
        "hArr" => '⇔',
        "sect" => '§',
        "para" => '¶',
        "euro" => '€',
        "pound" => '£',
        "yen" => '¥',
        "cent" => '¢',
        "micro" => 'µ',
        "alpha" => 'α',
        "beta" => 'β',
        "gamma" => 'γ',
        "delta" => 'δ',
        "epsilon" => 'ε',
        "lambda" => 'λ',
        "mu" => 'μ',
        "pi" => 'π',
        "sigma" => 'σ',
        "theta" => 'θ',
        "omega" => 'ω',
        "zwj" => '\u{200d}',
        "zwnj" => '\u{200c}',
        "shy" => '\u{ad}',
        "iexcl" => '¡',
        "iquest" => '¿',
        "dagger" => '†',
        "Dagger" => '‡',
        "prime" => '′',
        "Prime" => '″',
        "sup2" => '²',
        "sup3" => '³',
        "frac12" => '½',
        "frac14" => '¼',
        "frac34" => '¾',
        "not" => '¬',
        "and" => '∧',
        "or" => '∨',
        "isin" => '∈',
        "sum" => '∑',
        "radic" => '√',
        _ => return None,
    };
    Some(c.to_string())
}
