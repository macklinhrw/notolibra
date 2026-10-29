//! Ported TypeScript tests (named after the originals) and editor-level
//! tests of the input pipeline.

mod bare_marker;
mod editing;
mod lists;
mod markdown_pairs;
mod outliner;
mod table_boundary;

use crate::{Config, EditorSelection, EditorState, Transaction};

/// The TypeScript tests' `state(doc, anchor)`: the Markdown language only.
pub(crate) fn state_at(doc: &str, anchor: usize, config: Config) -> EditorState {
    EditorState::new(doc, config).with_selection(EditorSelection::single_cursor(anchor))
}

/// A document with `‸` marking the cursor, or `«` and `»` marking a
/// selection's anchor and head, for tests written here. (Not `|` or `[`,
/// which are Markdown.)
pub(crate) fn marked(doc: &str, config: Config) -> EditorState {
    let text: String = doc
        .chars()
        .filter(|c| !matches!(c, '‸' | '«' | '»'))
        .collect();
    let selection = if let Some(cursor) = doc.find('‸') {
        EditorSelection::single_cursor(cursor)
    } else {
        let anchor = doc.find('«').expect("a cursor or selection marker");
        let head = doc.find('»').expect("a selection end") - '«'.len_utf8();
        EditorSelection::single(anchor, head)
    };
    EditorState::new(&text, config).with_selection(selection)
}

/// The state rendered back with `‸` (or `«`…`»`) markers.
pub(crate) fn show(state: &EditorState) -> String {
    let main = state.selection().main();
    let text = state.text();
    if main.is_empty() {
        format!("{}‸{}", &text[..main.head()], &text[main.head()..])
    } else {
        format!(
            "{}«{}»{}",
            &text[..main.from],
            &text[main.from..main.to],
            &text[main.to..]
        )
    }
}

/// Applies a command's transaction if it handled the input.
pub(crate) fn run(
    state: &mut EditorState,
    command: impl FnOnce(&EditorState) -> Option<Transaction>,
) -> bool {
    state.run(command)
}
