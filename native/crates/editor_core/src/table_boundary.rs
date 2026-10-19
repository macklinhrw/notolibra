//! Port of `src/editor/table-boundary.ts`.
//!
//! In live preview a table is drawn as a widget, so the blank line under it
//! looks like free space. In Markdown, though, text on the line right after a
//! table is another row: typing there pulled the text into the table
//! (2026-10-03). Typing on that blank line now keeps it blank, as the
//! table's end, and starts the text on a new line below. Text that begins
//! with `|` still adds a row.

use markdown::NodeKind;

use crate::change::ChangeSpec;
use crate::selection::EditorSelection;
use crate::state::{EditorState, Transaction};
use crate::text::trim;

/// Port of `endsTable`: line `line` (1-based) is the last line of a table.
fn ends_table(state: &EditorState, line: usize) -> bool {
    if line < 1 {
        return false;
    }
    let previous = state.line(line);
    if trim(state.line_text(previous)).is_empty() {
        return false;
    }
    let inner = state.tree().resolve_inner(previous.to as u32, -1);
    for node in std::iter::once(inner).chain(inner.ancestors()) {
        if node.is(NodeKind::Table) {
            return node.to() as usize + 1 >= previous.to;
        }
    }
    false
}

/// Port of `tableBoundary`, a transaction filter for typed and pasted text.
pub fn table_boundary(state: &EditorState, tr: Transaction) -> Transaction {
    if !tr.doc_changed() || !(tr.is_user_event("input.type") || tr.is_user_event("input.paste")) {
        return tr;
    }
    let mut count = 0;
    let mut target: Option<(usize, String)> = None;
    tr.changes.iter_changes(
        |_, from_a, to_a, _, _, inserted| {
            count += 1;
            if from_a == to_a {
                target = Some((from_a, inserted.to_string()));
            }
        },
        false,
    );
    let Some((at, text)) = target else { return tr };
    if count != 1 || text.is_empty() || text.starts_with('|') || text.starts_with('\n') {
        return tr;
    }
    let line = state.line_at(at);
    if !trim(state.line_text(line)).is_empty() || !ends_table(state, line.number - 1) {
        return tr;
    }
    // Keep the blank line and put the text on the next one. Like the
    // TypeScript filter's returned spec, this replaces the transaction and
    // keeps only its user event.
    let insert = format!("\n{text}");
    let mut replaced = state
        .update([ChangeSpec::insert(line.to, insert.as_str())])
        .with_selection(EditorSelection::create(
            vec![EditorSelection::cursor(line.to + insert.len(), 0)],
            0,
        ))
        .scroll()
        .unfiltered();
    replaced.user_event = tr.user_event;
    replaced
}
