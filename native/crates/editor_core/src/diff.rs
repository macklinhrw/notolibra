//! Bringing an editor to a text another view or the disk produced
//! (`shared-draft.ts`'s `draftChange`). The diff itself is
//! `text_crdt::diff` (moved there October 30, 2026), re-exported here.

pub use text_crdt::diff::{DiffOptions, Edit, apply_edits, diff_text};

/// `draftChange` and `sharedDraftUpdates` (`shared-draft.ts`): the
/// transaction that brings `state` to `text`, another view's draft or a
/// disk change, as small separate changes outside the undo history. Local
/// undo then maps across it, and a caret between two changes stays put.
/// `None` when the text is the same.
pub fn draft_update(state: &crate::EditorState, text: &str) -> Option<crate::Transaction> {
    let edits = diff_text(state.text(), text, DiffOptions::default());
    if edits.is_empty() {
        return None;
    }
    Some(
        state
            .update(edits.into_iter().map(|edit| crate::change::ChangeSpec::replace(edit.start, edit.end, edit.text)))
            .add_to_history(false)
            .unfiltered(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(start: usize, end: usize, text: &str) -> Edit {
        Edit { start, end, text: text.into() }
    }

    // tests/panes.test.ts: shared drafts.

    fn history_state(doc: &str) -> crate::EditorState {
        crate::EditorState::new(doc, crate::Config { history: true, ..crate::Config::bare() })
    }

    #[test]
    fn maps_local_undo_around_another_panes_edits_without_reverting_its_draft() {
        use crate::change::ChangeSpec;
        use crate::selection::EditorSelection;
        let mut state = history_state("Alpha\nBeta");
        let tr = state.update([ChangeSpec::insert(5, " one")]).with_selection(EditorSelection::single_cursor(9)).user_event("input.type");
        state.apply(tr);
        let tr = draft_update(&state, "Alpha one\nBeta two").unwrap();
        state.apply(tr);
        assert_eq!(state.selection().main().head(), 9);
        state.run(crate::history::undo);
        assert_eq!(state.text(), "Alpha\nBeta two");
        assert_eq!(diff_text("prefix suffix", "prefix NEW suffix", DiffOptions::default()), [edit(7, 7, "NEW ")]);
    }

    #[test]
    fn keeps_the_caret_and_its_undo_history_when_a_merged_change_lands_on_both_sides_of_it() {
        use crate::change::ChangeSpec;
        use crate::selection::EditorSelection;
        let mut state = history_state("Top\nMiddle\nBottom");
        let tr =
            state.update([ChangeSpec::insert(10, " typed")]).with_selection(EditorSelection::single_cursor(16)).user_event("input.type");
        state.apply(tr);
        // The draft now also has the agent's edits above and below the typing.
        let tr = draft_update(&state, "Top (agent)\nMiddle typed\nBottom (agent)").unwrap();
        state.apply(tr);
        assert_eq!(state.text(), "Top (agent)\nMiddle typed\nBottom (agent)");
        assert_eq!(state.selection().main().head(), 24);
        state.run(crate::history::undo);
        assert_eq!(state.text(), "Top (agent)\nMiddle\nBottom (agent)");
        assert_eq!(diff_text("Top\nMiddle typed\nBottom", "Top (agent)\nMiddle typed\nBottom (agent)", DiffOptions::default()).len(), 2);
    }
}
