//! Ported TypeScript tests: `tests/code-editor.test.ts` (all but `find`) in
//! [`editor`], the `detectIndent` and code-file cases of
//! `tests/code-host.test.ts` in [`host`], and the [`crate::Text`]
//! implementations checked against each other in [`text`]; [`commands`]
//! covers the commands with no TypeScript original. The ported cases
//! are ASCII, so their offsets are the same in bytes; cases added here cover
//! characters wider than one byte.

mod commands;
mod editor;
mod host;
mod text;

use crate::{Plan, Selection, apply_edits};

pub(crate) fn cursor(offset: usize) -> Selection {
    Selection::cursor(offset)
}

pub(crate) fn range(tail: usize, head: usize) -> Selection {
    Selection::new(tail, head)
}

/// Text with `|` marking the cursor (or `[` `]` a selection): the text and
/// the selection.
pub(crate) fn mark(source: &str) -> (String, Selection) {
    if let Some(open) = source.find('[') {
        let close = source.find(']').unwrap();
        let text = format!("{}{}{}", &source[..open], &source[open + 1..close], &source[close + 1..]);
        return (text, range(open, close - 1));
    }
    let at = source.find('|').unwrap();
    (source.replacen('|', "", 1), cursor(at))
}

/// Run a plan and print the result with its first selection marked the same
/// way.
pub(crate) fn show(text: &str, plan: &Plan) -> String {
    let out = apply_edits(text, &plan.edits);
    let s = plan.selections[0];
    let (a, b) = (s.start(), s.end());
    if a == b {
        format!("{}|{}", &out[..a], &out[a..])
    } else {
        format!("{}[{}]{}", &out[..a], &out[a..b], &out[b..])
    }
}
