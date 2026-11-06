//! The pure parts of a notebook's keys and outputs (docs/code.md → Notebook
//! keys; November 3, 2026): which cells a command acts on, moving a block
//! of cells, merging and splitting, pasting, the cell flags Jupyter keeps
//! in metadata, and an output area's stick-to-bottom. No gpui here, so the
//! unit tests below drive them directly; `notebook_keys` applies them to
//! the view's cells and their editors.

use notebook::{Cell, CellKind};
use serde_json::{Map, Value};
use std::ops::Range;

/// The cells a command acts on: from the selection's anchor to the active
/// cell, either way round (JupyterLab's marked cells), else the active one.
pub fn selected(anchor: Option<usize>, active: usize, len: usize) -> Range<usize> {
    if len == 0 {
        return 0..0;
    }
    let active = active.min(len - 1);
    let anchor = anchor.map_or(active, |a| a.min(len - 1));
    anchor.min(active)..anchor.max(active) + 1
}

/// The neighbour swaps that move the block `cells` one place up
/// (`delta` < 0) or down, in order; `None` at the notebook's edge. Each
/// swap is an undo step of its own (`CellStep::Swap`), so the move undoes
/// as their group.
pub fn block_swaps(cells: Range<usize>, delta: isize, len: usize) -> Option<Vec<(usize, usize)>> {
    if cells.is_empty() || cells.end > len {
        return None;
    }
    if delta < 0 {
        if cells.start == 0 {
            return None;
        }
        Some(cells.map(|i| (i - 1, i)).collect())
    } else {
        if cells.end >= len {
            return None;
        }
        Some(cells.rev().map(|i| (i, i + 1)).collect())
    }
}

/// Applies swaps to a list (the notebook's cells and the view's cells
/// alike).
#[cfg(test)]
pub fn apply_swaps<T>(items: &mut [T], swaps: &[(usize, usize)]) {
    for &(a, b) in swaps {
        items.swap(a, b);
    }
}

/// Cells merged into the first (JupyterLab's `mergeCells`): its id, kind
/// and metadata, the sources joined by a blank line; a code cell loses its
/// outputs and count, which belonged to the parts.
pub fn merge(cells: &[Cell]) -> Option<Cell> {
    let first = cells.first()?;
    let mut merged = first.clone();
    merged.source = cells.iter().map(|c| c.source.as_str()).collect::<Vec<_>>().join("\n\n");
    if merged.kind == CellKind::Code {
        merged.outputs.clear();
        merged.execution_count = None;
    }
    Some(merged)
}

/// A source split at byte `at` (JupyterLab's `splitCell`): the part above
/// and the rest, each without the blank lines at the cut.
pub fn split_source(source: &str, at: usize) -> (String, String) {
    let mut at = at.min(source.len());
    while !source.is_char_boundary(at) {
        at -= 1;
    }
    let (above, rest) = source.split_at(at);
    (above.trim_end_matches('\n').to_owned(), rest.trim_start_matches('\n').to_owned())
}

/// Copies of cut or copied cells to paste: new ids, everything else kept
/// (JupyterLab pastes outputs too).
pub fn pasted(cells: &[Cell]) -> Vec<Cell> {
    cells
        .iter()
        .map(|cell| {
            let mut copy = cell.clone();
            copy.id = notebook::new_id();
            copy.stored_id = true;
            copy
        })
        .collect()
}

/// A cell made another kind: its text and metadata kept, a code cell's
/// outputs and count gone (the view's `set_kind`, Jupyter's `m` `y` `r`).
pub fn with_kind(cell: &Cell, kind: CellKind) -> Cell {
    let mut changed = cell.clone();
    changed.kind = kind;
    changed.outputs.clear();
    changed.execution_count = None;
    changed
}

/// Whether a cell's outputs scroll in a bounded area. Jupyter keeps it as
/// the cell's `scrolled` metadata (`true`, `false`, or `"auto"`, the
/// classic Notebook's default for long outputs); here an absent or
/// `"auto"` value scrolls, as Macklin asked (November 3, 2026), and only
/// `false` doesn't.
pub fn outputs_scrolled(metadata: &Map<String, Value>) -> bool {
    !matches!(metadata.get("scrolled"), Some(Value::Bool(false)))
}

/// A `jupyter.<name>` flag (`outputs_hidden`, `source_hidden`), as
/// JupyterLab stores them.
pub fn jupyter_flag(metadata: &Map<String, Value>, name: &str) -> bool {
    metadata.get("jupyter").and_then(|j| j.get(name)).and_then(Value::as_bool).unwrap_or(false)
}

/// Sets or removes a `jupyter.<name>` flag; an emptied `jupyter` goes too.
pub fn set_jupyter_flag(metadata: &mut Map<String, Value>, name: &str, on: bool) {
    let jupyter = metadata.entry("jupyter").or_insert_with(|| Value::Object(Map::new()));
    if let Some(map) = jupyter.as_object_mut() {
        if on {
            map.insert(name.into(), Value::Bool(true));
        } else {
            map.remove(name);
        }
    }
    if metadata.get("jupyter").and_then(Value::as_object).is_some_and(|m| m.is_empty()) {
        metadata.remove("jupyter");
    }
}

/// The last `keep` lines of a long output (a scrolled area shows the end,
/// where it's growing), and how many lines came before them.
pub fn tail_lines(text: &str, keep: usize) -> (&str, usize) {
    let lines = text.matches('\n').count() + 1;
    if lines <= keep {
        return (text, 0);
    }
    let skip = lines - keep;
    let start = text.match_indices('\n').nth(skip - 1).map_or(0, |(i, _)| i + 1);
    (&text[start..], skip)
}

/// Whether Vim's `j` or `k` at `row` of a cell's `rows` lines leaves the
/// cell (Zed's and VS Code's Vim notebooks continue into the next cell).
pub fn leaves_cell(row: usize, rows: usize, down: bool) -> bool {
    if down { row + 1 >= rows.max(1) } else { row == 0 }
}

/// Pixels from the end that still count as "at the bottom".
const AT_END: f32 = 2.;

/// An output area's stick-to-bottom, as T3 Code's chat timeline does it
/// (and the app's chat, gpui's `FollowMode::Tail`): while following, the
/// area is held at its end as it grows; scrolling up stops it; scrolling
/// back to the end starts it again. Distances are how far the area is
/// scrolled from its top (0 to `max`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Follow {
    pub following: bool,
}

impl Default for Follow {
    fn default() -> Self {
        Follow { following: true }
    }
}

impl Follow {
    /// A wheel moved the area by `delta` (gpui's: positive scrolls toward
    /// the top) from `before`. Returns whether the area itself moved (not
    /// at its edge). Either way the area keeps the wheel: the notebook
    /// around it doesn't scroll (gpui-fast's twenty-fifth patch).
    pub fn wheel(&mut self, before: f32, delta: f32, max: f32) -> bool {
        if max <= AT_END {
            self.following = true;
            return false;
        }
        let before = before.clamp(0., max);
        let after = (before - delta).clamp(0., max);
        if after >= max - AT_END {
            self.following = true;
        } else if delta > 0. {
            self.following = false;
        }
        (after - before).abs() > 0.01
    }

    /// Whether the area should be put at its end now: following, and its
    /// content changed since it was last put there (`seen` holds what it
    /// was then), so nothing is done while nothing changes.
    pub fn pin(&self, seen: &mut u64, now: u64) -> bool {
        if !self.following || *seen == now {
            return false;
        }
        *seen = now;
        true
    }
}

/// What an output area holds, cheaply: the outputs' count and their text's
/// length, and the width it is laid out at. A change means it grew (or
/// changed) and a following area goes to its end.
pub fn outputs_signature(outputs: &[Value], width: f32) -> u64 {
    let mut size = outputs.len() as u64;
    for output in outputs {
        size = size.wrapping_mul(31).wrapping_add(match output.get("text") {
            Some(Value::String(text)) => text.len() as u64,
            _ => output.get("data").map_or(1, |d| d.as_object().map_or(1, |m| m.len() as u64 + 7)),
        });
    }
    size.wrapping_mul(1_000_003).wrapping_add(width.round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(kind: CellKind, source: &str) -> Cell {
        Cell::new(kind, source)
    }

    #[test]
    fn the_selection_runs_from_the_anchor_to_the_active_cell() {
        assert_eq!(selected(None, 2, 5), 2..3);
        assert_eq!(selected(Some(4), 1, 5), 1..5);
        assert_eq!(selected(Some(0), 3, 5), 0..4);
        assert_eq!(selected(Some(9), 9, 3), 2..3);
        assert_eq!(selected(None, 0, 0), 0..0);
    }

    #[test]
    fn a_block_moves_one_place_and_stops_at_the_edges() {
        let mut cells = vec!['a', 'b', 'c', 'd', 'e'];
        let up = block_swaps(1..3, -1, 5).unwrap();
        apply_swaps(&mut cells, &up);
        assert_eq!(cells, vec!['b', 'c', 'a', 'd', 'e']);
        let down = block_swaps(0..2, 1, 5).unwrap();
        apply_swaps(&mut cells, &down);
        assert_eq!(cells, vec!['a', 'b', 'c', 'd', 'e']);
        // Undone, in reverse order, the swaps put it back.
        let swaps = block_swaps(2..4, 1, 5).unwrap();
        apply_swaps(&mut cells, &swaps);
        assert_eq!(cells, vec!['a', 'b', 'e', 'c', 'd']);
        let reversed: Vec<_> = swaps.iter().rev().copied().collect();
        apply_swaps(&mut cells, &reversed);
        assert_eq!(cells, vec!['a', 'b', 'c', 'd', 'e']);
        assert_eq!(block_swaps(0..1, -1, 5), None);
        assert_eq!(block_swaps(3..5, 1, 5), None);
        assert_eq!(block_swaps(2..2, 1, 5), None);
    }

    #[test]
    fn merging_joins_sources_into_the_first_cell() {
        let mut first = cell(CellKind::Code, "x = 1");
        first.outputs.push(serde_json::json!({"output_type": "stream", "text": "1"}));
        first.execution_count = Some(3);
        let merged = merge(&[first.clone(), cell(CellKind::Markdown, "# no"), cell(CellKind::Code, "print(x)")]).unwrap();
        assert_eq!(merged.id, first.id);
        assert_eq!(merged.kind, CellKind::Code);
        assert_eq!(merged.source, "x = 1\n\n# no\n\nprint(x)");
        assert!(merged.outputs.is_empty() && merged.execution_count.is_none());
        let markdown = merge(&[cell(CellKind::Markdown, "a"), cell(CellKind::Markdown, "b")]).unwrap();
        assert_eq!((markdown.kind, markdown.source.as_str()), (CellKind::Markdown, "a\n\nb"));
        assert!(merge(&[]).is_none());
    }

    #[test]
    fn splitting_cuts_at_the_cursor_without_blank_lines_at_the_cut() {
        assert_eq!(split_source("a = 1\n\nb = 2", 6), ("a = 1".into(), "b = 2".into()));
        assert_eq!(split_source("abc", 0), ("".into(), "abc".into()));
        assert_eq!(split_source("abc", 99), ("abc".into(), "".into()));
        // Never inside a character.
        assert_eq!(split_source("é1", 1), ("".into(), "é1".into()));
    }

    #[test]
    fn pasted_cells_get_new_ids_and_keep_the_rest() {
        let mut original = cell(CellKind::Code, "x");
        original.outputs.push(serde_json::json!({"output_type": "stream", "text": "x"}));
        let pasted = pasted(std::slice::from_ref(&original));
        assert_ne!(pasted[0].id, original.id);
        assert_eq!((pasted[0].source.as_str(), pasted[0].outputs.len()), ("x", 1));
    }

    #[test]
    fn changing_a_cells_kind_keeps_its_text() {
        let mut code = cell(CellKind::Code, "x");
        code.execution_count = Some(1);
        let raw = with_kind(&code, CellKind::Raw);
        assert_eq!((raw.kind, raw.source.as_str(), raw.execution_count), (CellKind::Raw, "x", None));
    }

    #[test]
    fn outputs_scroll_unless_the_cell_says_not() {
        let mut metadata = Map::new();
        assert!(outputs_scrolled(&metadata));
        metadata.insert("scrolled".into(), Value::String("auto".into()));
        assert!(outputs_scrolled(&metadata));
        metadata.insert("scrolled".into(), Value::Bool(false));
        assert!(!outputs_scrolled(&metadata));
        metadata.insert("scrolled".into(), Value::Bool(true));
        assert!(outputs_scrolled(&metadata));
    }

    #[test]
    fn jupyter_flags_are_set_and_cleared_as_jupyterlab_keeps_them() {
        let mut metadata = Map::new();
        set_jupyter_flag(&mut metadata, "source_hidden", true);
        assert!(jupyter_flag(&metadata, "source_hidden"));
        assert_eq!(Value::Object(metadata.clone()).to_string(), r#"{"jupyter":{"source_hidden":true}}"#);
        set_jupyter_flag(&mut metadata, "source_hidden", false);
        assert!(metadata.is_empty());
    }

    #[test]
    fn a_long_outputs_tail_is_its_last_lines() {
        assert_eq!(tail_lines("a\nb\nc", 5), ("a\nb\nc", 0));
        assert_eq!(tail_lines("a\nb\nc\nd", 2), ("c\nd", 2));
        assert_eq!(tail_lines("a\nb\nc\n", 2), ("c\n", 2));
    }

    #[test]
    fn j_and_k_leave_a_cell_at_its_first_and_last_lines() {
        assert!(leaves_cell(2, 3, true));
        assert!(!leaves_cell(1, 3, true));
        assert!(leaves_cell(0, 3, false));
        assert!(!leaves_cell(1, 3, false));
        assert!(leaves_cell(0, 1, true) && leaves_cell(0, 1, false));
    }

    #[test]
    fn following_stops_on_scrolling_up_and_resumes_at_the_end() {
        let mut follow = Follow::default();
        assert!(follow.following);
        // Down at the end: nothing moves, the notebook scrolls instead.
        assert!(!follow.wheel(500., -40., 500.));
        assert!(follow.following);
        // Up: it lets go.
        assert!(follow.wheel(500., 40., 500.));
        assert!(!follow.following);
        // Down but not to the end: still let go.
        assert!(follow.wheel(460., -20., 500.));
        assert!(!follow.following);
        // Back to the end: following again.
        assert!(follow.wheel(480., -40., 500.));
        assert!(follow.following);
        // Up at the very top: nothing moves; it isn't following.
        let mut top = Follow::default();
        assert!(!top.wheel(0., 30., 500.));
        assert!(!top.following);
        // Nothing to scroll: always following.
        let mut short = Follow { following: false };
        assert!(!short.wheel(0., 30., 0.));
        assert!(short.following);
    }

    #[test]
    fn pinning_happens_only_when_the_content_changed() {
        let mut follow = Follow::default();
        let mut seen = 0;
        assert!(follow.pin(&mut seen, 5));
        assert!(!follow.pin(&mut seen, 5));
        assert!(follow.pin(&mut seen, 6));
        follow.following = false;
        assert!(!follow.pin(&mut seen, 7));
        follow.following = true;
        assert!(follow.pin(&mut seen, 7));
        let a = outputs_signature(&[serde_json::json!({"text": "1\n"})], 600.);
        let b = outputs_signature(&[serde_json::json!({"text": "1\n2\n"})], 600.);
        let c = outputs_signature(&[serde_json::json!({"text": "1\n2\n"})], 640.);
        assert!(a != b && b != c);
    }
}
