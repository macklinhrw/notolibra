//! `gq` and `gw`: lines refilled to 'textwidth', Markdown-aware. Blank
//! lines end paragraphs; headings, rules, code and math blocks, tables, HTML
//! and link references (which the caller marks verbatim, from the syntax
//! tree) are left as they are; each list item is a paragraph of its own whose
//! continuation lines hang under its text; quote markers are kept on every
//! line; a hard break (two trailing spaces or a backslash) ends a line; and
//! a word that would start a block at a line's start (`-`, `1.`, `#`, `>`)
//! is never wrapped there.

use unicode_segmentation::UnicodeSegmentation;

/// A line's prefixes: what the first line of its paragraph starts with,
/// what continuation lines start with, and its quote depth.
struct Prefix {
    first: String,
    cont: String,
    quote: usize,
    item: bool,
}

fn width(s: &str, tab: usize) -> usize {
    let mut col = 0;
    for g in s.graphemes(true) {
        col += if g == "\t" { tab - col % tab } else { 1 };
    }
    col
}

fn prefix(line: &str, tab: usize) -> Prefix {
    let mut p = line.len() - line.trim_start_matches([' ', '\t']).len();
    let mut quote = 0;
    while line[p..].starts_with('>') {
        quote += 1;
        p += 1;
        if line[p..].starts_with(' ') {
            p += 1;
        }
    }
    let ws = line[p..].len() - line[p..].trim_start_matches([' ', '\t']).len();
    let rest = &line[p + ws..];
    if let Some(end) = crate::text::list_marker_end(rest, 0)
        && rest[end..].starts_with(' ')
    {
        let mut m = end + 1;
        if crate::text::checkbox_at(rest, m) && rest[m + 3..].starts_with(' ') {
            m += 4;
        }
        let first = line[..p + ws + m].to_string();
        let hang = width(&line[..p + ws + m], tab) - width(&line[..p], tab);
        let cont = format!("{}{}", &line[..p], " ".repeat(hang));
        return Prefix { first, cont, quote, item: true };
    }
    let first = line[..p + ws].to_string();
    Prefix { cont: first.clone(), first, quote, item: false }
}

/// Whether `word` at a line's start would begin a block of its own.
fn starts_block(word: &str) -> bool {
    let all = |c: char| word.len() >= 3 && word.chars().all(|w| w == c);
    matches!(word, "-" | "+" | "*" | ">")
        || (1..=6).contains(&word.len()) && word.chars().all(|c| c == '#')
        || word.strip_suffix(['.', ')']).is_some_and(|n| !n.is_empty() && n.len() <= 9 && n.bytes().all(|b| b.is_ascii_digit()))
        || all('-')
        || all('=')
        || all('_')
        || all('*')
        || word.starts_with("```")
        || word.starts_with("~~~")
}

fn hard_break(line: &str) -> bool {
    line.ends_with("  ") || line.ends_with('\\')
}

/// Refills `lines` (each with whether to keep it verbatim) to `text_width`
/// columns.
pub(crate) fn format_lines(lines: &[(&str, bool)], text_width: usize, tab: usize) -> Vec<String> {
    let tab = tab.max(1);
    let text_width = if text_width == 0 { 79 } else { text_width };
    let mut out = vec![];
    let mut i = 0;
    while i < lines.len() {
        let (line, verbatim) = lines[i];
        if verbatim || line.trim().is_empty() {
            out.push(line.to_string());
            i += 1;
            continue;
        }
        let head = prefix(line, tab);
        let mut words: Vec<&str> = line[head.first.len()..].split_whitespace().collect();
        let mut hard = hard_break(line);
        let mut j = i + 1;
        while !hard && j < lines.len() {
            let (next, verbatim) = lines[j];
            if verbatim || next.trim().is_empty() {
                break;
            }
            let p = prefix(next, tab);
            if p.quote != head.quote || p.item {
                break;
            }
            words.extend(next[p.first.len()..].split_whitespace());
            hard = hard_break(next);
            j += 1;
        }
        let two_spaces = hard && lines[j - 1].0.ends_with("  ");
        let mut current = head.first.clone();
        let mut has_word = false;
        for word in words {
            let fits = width(&current, tab) + 1 + width(word, tab) <= text_width;
            if has_word && !fits && !starts_block(word) {
                out.push(current);
                current = format!("{}{word}", head.cont);
            } else {
                if has_word {
                    current.push(' ');
                }
                current.push_str(word);
            }
            has_word = true;
        }
        if two_spaces {
            current.push_str("  ");
        }
        out.push(current);
        i = j;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(text: &str, width: usize) -> String {
        let lines: Vec<(&str, bool)> = text.split('\n').map(|l| (l, false)).collect();
        format_lines(&lines, width, 4).join("\n")
    }

    #[test]
    fn fills_paragraphs() {
        assert_eq!(fmt("aaa bbb ccc ddd", 7), "aaa bbb\nccc ddd");
        assert_eq!(fmt("aaa\nbbb\nccc", 80), "aaa bbb ccc");
        assert_eq!(fmt("a\n\nb\nc", 80), "a\n\nb c");
        assert_eq!(fmt("- one two three\n- four", 9), "- one two\n  three\n- four");
        assert_eq!(fmt("- [ ] one two", 9), "- [ ] one\n      two");
        assert_eq!(fmt("> aa bb cc\n> dd", 8), "> aa bb\n> cc dd");
        assert_eq!(fmt("aa bb  \ncc dd", 80), "aa bb  \ncc dd");
        assert_eq!(fmt("aaaa - b", 5), "aaaa -\nb", "a dash never starts a line");
        assert_eq!(fmt("日本 語の 文章", 5), "日本 語の\n文章");
    }
}
