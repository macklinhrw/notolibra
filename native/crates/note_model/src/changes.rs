//! Mapping positions through document changes, as CodeMirror's
//! `ChangeSet.mapPos` (`@codemirror/state`, MIT) does in `foldingState` and
//! `focusState`.

/// One replacement `(from, to, inserted_len)`.
///
/// A list of changes is a change set: every `from..to` is in the coordinates
/// of the document *before* the edit, the ranges are sorted and don't
/// overlap, and an insertion next to a deletion at the same position is one
/// change (`(from, to, len)`), exactly as `ChangeSet::iter_changes` in
/// `editor_core` yields them.
pub type Change = (usize, usize, usize);

/// A document change as fold and focus state see it: the edit, and the new
/// document with its tree.
#[derive(Clone, Copy)]
pub struct DocChange<'a> {
    pub changes: &'a [Change],
    pub text: &'a str,
    pub tree: &'a markdown::Tree,
}

/// Maps `pos` through `changes`, like `changes.mapPos(pos, assoc)`.
///
/// - Positions in untouched text shift by the net length of earlier changes.
/// - A pure insertion at `pos` moves it after the inserted text when
///   `assoc > 0`, and leaves it before when `assoc < 0`.
/// - A position at the start of a replaced range stays at the start; one
///   strictly inside a replaced range moves to the end of the replacement
///   with `assoc > 0` and to its start with `assoc < 0`. (CodeMirror's
///   quirk: with `assoc > 0` a position at a replacement's start does *not*
///   move past the inserted text, unlike at a pure insertion.)
pub fn map_pos(pos: usize, changes: &[Change], assoc: i8) -> usize {
    // `delta` is posB - posA: the net growth of the document so far.
    let mut delta: isize = 0;
    for &(from, to, inserted) in changes {
        debug_assert!(from <= to);
        if pos < from {
            break;
        }
        let start_b = (from as isize + delta) as usize;
        if to > pos || (to == pos && assoc < 0 && from == to) {
            return if pos == from || assoc < 0 {
                start_b
            } else {
                start_b + inserted
            };
        }
        delta += inserted as isize - (to - from) as isize;
    }
    (pos as isize + delta) as usize
}

/// Maps every anchor through `changes` with `assoc = 1`, as `foldingState`
/// and `focusState` map their anchors (`tr.changes.mapPos(pos, 1)`).
pub fn map_anchors(anchors: &[usize], changes: &[Change]) -> Vec<usize> {
    anchors
        .iter()
        .map(|&pos| map_pos(pos, changes, 1))
        .collect()
}
