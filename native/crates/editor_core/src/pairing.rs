//! Port of `src/editor/markdown-pairing.ts`: Markdown pairing wired into the
//! editor state. The generated pairs live in [`EditorState`] (the
//! `generatedPairs` field): they are mapped through every change, dropped once
//! their delimiters are gone, and restored by undo and redo through
//! [`Effect::RestorePairs`] (the `invertedEffects` registration).
//!
//! `tablePairing` (table cells' native inputs) is not ported: the native
//! editor's table widget will use the pure [`crate::pairs::pair_edit`].

use crate::change::ChangeSpec;
use crate::pairs::pair_edit;
use crate::selection::EditorSelection;
use crate::state::{EditorState, Effect, Isolate, Transaction};

/// Inputs pairing considers; anything else goes to the default handling.
const PAIRED_INPUTS: [&str; 8] = ["*", "_", "~", "`", "=", " ", "\n", "Backspace"];

/// The length of YAML front matter at the start of `text`: port of the
/// regular expression `/^---\r?\n[\s\S]*?\r?\n(?:---|\.\.\.)(?:\r?\n|$)/`.
pub fn front_matter_len(text: &str) -> Option<usize> {
    let open = if text.starts_with("---\n") {
        4
    } else if text.starts_with("---\r\n") {
        5
    } else {
        return None;
    };
    // The lazy `[\s\S]*?` tries the shortest body first.
    let bytes = text.as_bytes();
    for p in open..text.len() {
        let newline = if bytes[p] == b'\n' {
            1
        } else if bytes[p] == b'\r' && bytes.get(p + 1) == Some(&b'\n') {
            2
        } else {
            continue;
        };
        let close = p + newline;
        let rest = &text[close..];
        if !(rest.starts_with("---") || rest.starts_with("...")) {
            continue;
        }
        let after = &rest[3..];
        let end = if after.starts_with('\n') {
            close + 4
        } else if after.starts_with("\r\n") {
            close + 5
        } else if after.is_empty() {
            close + 3
        } else {
            continue;
        };
        return Some(end);
    }
    None
}

/// Port of `literalContext`: formatting characters stay literal in code,
/// HTML blocks and front matter.
pub fn literal_context(state: &EditorState, position: usize) -> bool {
    let tree = state.tree();
    let pos = position as u32;
    let inner = tree.resolve_inner(pos, -1);
    for node in std::iter::once(inner).chain(inner.ancestors()) {
        let name = node.name();
        if pos > node.from()
            && if name == "InlineCode" {
                pos < node.to()
            } else {
                matches!(name, "FencedCode" | "CodeBlock" | "HTMLBlock")
            }
        {
            return true;
        }
    }
    front_matter_len(state.text()).is_some_and(|len| position < len)
}

/// Port of `applyMarkdownPair`: the pairing transaction for input `text`
/// replacing `from..to`, or `None` to fall through to default handling.
pub fn apply_markdown_pair(
    state: &EditorState,
    from: usize,
    to: usize,
    text: &str,
) -> Option<Transaction> {
    if !state.config().auto_pair
        || state.read_only()
        || state.selection().ranges().len() != 1
        || !PAIRED_INPUTS.contains(&text)
    {
        return None;
    }
    let edit = pair_edit(
        state.text(),
        from,
        to,
        text,
        state.generated_pairs(),
        literal_context(state, from),
        true,
    )?;
    let tr = state
        .update([ChangeSpec::replace(edit.from, edit.to, edit.insert)])
        .with_selection(EditorSelection::single(
            edit.anchor,
            edit.head.unwrap_or(edit.anchor),
        ))
        .with_effects(edit.pair.map(Effect::AddPair))
        .user_event(if text == "Backspace" {
            "delete.backward"
        } else {
            "input.type"
        })
        .isolate(Isolate::Before)
        .scroll();
    Some(tr)
}

/// The key commands pairing binds (`Backspace` and `Enter` as `"\n"`),
/// applied to the main selection.
pub fn pairing_command(state: &EditorState, text: &str) -> Option<Transaction> {
    let range = state.selection().main();
    apply_markdown_pair(state, range.from, range.to, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn front_matter_matches_the_regex() {
        assert_eq!(front_matter_len("---\ntitle: value\n---\n"), Some(21));
        assert_eq!(front_matter_len("---\n\n---"), Some(8));
        assert_eq!(
            front_matter_len("---\n---\n"),
            None,
            "the body needs its own line break"
        );
        assert_eq!(front_matter_len("---\na\n...x\n---"), Some(14));
        assert_eq!(front_matter_len("---\r\na\r\n---\r\n"), Some(13));
        assert_eq!(front_matter_len("--\n"), None);
    }
}
