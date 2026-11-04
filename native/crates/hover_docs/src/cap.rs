//! The size cap: docs over [`LIMIT`] bytes (module docstrings, crate docs)
//! are cut at a block boundary, never inside a fence marker, with a `…`
//! paragraph to say so. VS Code and Zed both cap hovers at 100,000.

use crate::lift::Part;

pub(crate) const LIMIT: usize = 100_000;

/// Parts within `limit` bytes in total; what's past it is dropped.
pub(crate) fn cap_parts(parts: Vec<Part>, limit: usize) -> Vec<Part> {
    let mut budget = limit;
    let mut out = Vec::with_capacity(parts.len());
    for part in parts {
        if budget == 0 {
            break;
        }
        let len = part.len();
        let part = if len <= budget {
            part
        } else {
            match part {
                Part::Markdown(t) => Part::Markdown(cap_markdown(&t, budget)),
                Part::Plain(t) => Part::Plain(format!("{}\n…", t[..line_cut(&t, budget)].trim_end())),
                Part::Code { language, text } => Part::Code { language, text: text[..line_cut(&text, budget)].trim_end().to_string() },
            }
        };
        budget = budget.saturating_sub(len.min(budget));
        out.push(part);
        if len > limit {
            break;
        }
    }
    out
}

/// The last line start at or before `budget` (or the last char boundary,
/// for a single huge line).
fn line_cut(text: &str, budget: usize) -> usize {
    let mut budget = budget.min(text.len());
    while !text.is_char_boundary(budget) {
        budget -= 1;
    }
    match text[..budget].rfind('\n') {
        Some(at) if at > 0 => at,
        _ => budget,
    }
}

/// Markdown cut at the last blank line outside a fence before `budget`;
/// if a fence runs past it, the fence is cut at a line and closed.
pub(crate) fn cap_markdown(text: &str, budget: usize) -> String {
    if text.len() <= budget {
        return text.to_string();
    }
    let mut fence: Option<(u8, usize)> = None;
    let mut best_blank: Option<usize> = None;
    let mut last_line = (0usize, None::<(u8, usize)>);
    let mut pos = 0;
    for line in text.split_inclusive('\n') {
        if pos > budget {
            break;
        }
        if pos > 0 {
            last_line = (pos, fence);
        }
        if fence.is_none() && line.trim().is_empty() && pos > 0 {
            best_blank = Some(pos);
        }
        fence = next_fence_state(fence, line);
        pos += line.len();
    }
    let (cut, open) = match best_blank {
        Some(at) => (at, None),
        None => last_line,
    };
    let cut = if cut == 0 { line_cut(text, budget) } else { cut };
    let mut out = text[..cut].trim_end().to_string();
    if let Some((ch, len)) = open {
        out.push('\n');
        out.push_str(&(ch as char).to_string().repeat(len));
    }
    out.push_str("\n\n…\n");
    out
}

/// CommonMark fences: up to three spaces, then three or more backticks or
/// tildes; closed by the same character, at least as many, and nothing else.
fn next_fence_state(fence: Option<(u8, usize)>, line: &str) -> Option<(u8, usize)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return fence;
    }
    let body = line.trim_start_matches(' ');
    let ch = match body.bytes().next() {
        Some(c @ (b'`' | b'~')) => c,
        _ => return fence,
    };
    let run = body.bytes().take_while(|&b| b == ch).count();
    if run < 3 {
        return fence;
    }
    match fence {
        None if ch == b'`' && body[run..].contains('`') => None,
        None => Some((ch, run)),
        Some((open, len)) if open == ch && run >= len && body[run..].trim().is_empty() => None,
        Some(open) => Some(open),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_inside_a_fence() {
        let text = format!("intro\n\n````\n```\n{}```\n````\n\nafter\n", "x\n".repeat(100));
        let out = cap_markdown(&text, 60);
        assert_eq!(out, "intro\n\n…\n");
        // A fence that starts the text is cut at a line and closed.
        let text = format!("```py\n{}```\n", "a = 1\n".repeat(100));
        let out = cap_markdown(&text, 40);
        assert!(out.starts_with("```py\na = 1\n"), "{out}");
        assert!(out.ends_with("a = 1\n```\n\n…\n"), "{out}");
    }
}
