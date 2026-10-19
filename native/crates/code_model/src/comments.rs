//! Port of `src/code/editor/comments.ts`: toggling line comments, or block
//! comments around each line when the language has no line comment.
//!
//! Offsets are UTF-8 bytes.

use std::borrow::Cow;

use crate::js;
use crate::languages::CodeLanguage;
use crate::plans::{Bias, Edit, Plan, Selection, leading_whitespace, map_offset, selected_rows};
use crate::text::Text;

/// How a language writes comments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommentSyntax<'a> {
    pub line_comment: Option<&'a str>,
    pub block_comment: Option<(&'a str, &'a str)>,
}

impl From<&CodeLanguage> for CommentSyntax<'static> {
    fn from(language: &CodeLanguage) -> Self {
        CommentSyntax { line_comment: language.line_comment, block_comment: language.block_comment }
    }
}

/// `line[at] === ' '`.
fn space_at(line: &str, at: usize) -> bool {
    line.as_bytes().get(at) == Some(&b' ')
}

/// Toggle comments on the selected lines, as VS Code does: if any line isn't
/// commented, comment them all (at the shallowest indent, so they stay
/// aligned); otherwise uncomment them all. Blank lines are left alone.
/// Without a line comment token the language's block comment wraps each
/// line. `None` when the language has no comments.
pub fn toggle_comment<T: Text + ?Sized>(text: &T, selections: &[Selection], syntax: CommentSyntax<'_>) -> Option<Plan> {
    if syntax.line_comment.is_none() && syntax.block_comment.is_none() {
        return None;
    }
    let rows = selected_rows(text, selections);
    let lines: Vec<Cow<'_, str>> = rows.iter().map(|&row| text.line(row)).collect();
    // Indices into `rows`.
    let mut candidates: Vec<usize> = (0..rows.len()).filter(|&k| !js::trim(&lines[k]).is_empty()).collect();
    if candidates.is_empty() {
        candidates = (0..rows.len()).collect();
    }
    let start = |k: usize| text.line_start(rows[k]);
    let mut edits: Vec<Edit> = Vec::new();

    if let Some(token) = syntax.line_comment {
        let commented = candidates.iter().all(|&k| js::trim_start(&lines[k]).starts_with(token));
        if commented {
            for &k in &candidates {
                let line = &lines[k];
                let at = leading_whitespace(line).len();
                // Whitespace other than spaces and tabs before the token: keep the edit on a character boundary.
                let token_end = js::ceil_boundary(line, at + token.len());
                let end = token_end + usize::from(space_at(line, token_end));
                edits.push(Edit::new(start(k) + at, start(k) + end, ""));
            }
        } else {
            let column = candidates.iter().map(|&k| leading_whitespace(&lines[k]).len()).min().unwrap_or(0);
            for &k in &candidates {
                edits.push(Edit::insert(start(k) + column, format!("{token} ")));
            }
        }
    } else if let Some((open, close)) = syntax.block_comment {
        let wrapped = |line: &str| {
            let trimmed = js::trim(line);
            trimmed.starts_with(open) && trimmed.ends_with(close)
        };
        if candidates.iter().all(|&k| wrapped(&lines[k])) {
            for &k in &candidates {
                let line = &lines[k];
                let at = leading_whitespace(line).len();
                let trimmed_end = js::trim_end(line).len();
                let open_end = js::ceil_boundary(line, at + open.len());
                let open_end = open_end + usize::from(space_at(line, open_end));
                let close_start = trimmed_end.saturating_sub(close.len());
                let close_start = close_start
                    - usize::from(close_start > 0 && space_at(line, close_start - 1) && trimmed_end >= close.len());
                edits.push(Edit::new(start(k) + at, start(k) + open_end, ""));
                edits.push(Edit::new(start(k) + close_start, start(k) + trimmed_end, ""));
            }
        } else {
            for &k in &candidates {
                let line = &lines[k];
                let at = leading_whitespace(line).len();
                let end = js::trim_end(line).len();
                edits.push(Edit::insert(start(k) + at, format!("{open} ")));
                edits.push(Edit::insert(start(k) + end, format!(" {close}")));
            }
        }
    }
    edits.sort_by_key(|e| e.start);
    let selections = selections
        .iter()
        .map(|s| {
            // A cursor stays where its text is, even at the start of a line that gained a comment.
            if s.is_empty() {
                return Selection::cursor(map_offset(&edits, s.head, Bias::After));
            }
            let forward = s.tail <= s.head;
            let a = map_offset(&edits, s.tail, if forward { Bias::Before } else { Bias::After });
            let b = map_offset(&edits, s.head, if forward { Bias::After } else { Bias::Before });
            Selection::new(a, b)
        })
        .collect();
    Some(Plan { edits, selections })
}
