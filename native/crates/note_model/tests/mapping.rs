//! Own tests: mapping anchors through edits, and the fold and focus state
//! rules that run on each transaction.

use editor_core::{ChangeSet, ChangeSpec};
use markdown::parse;
use note_model::focus::{FocusState, FocusTransaction};
use note_model::folding::{FoldEffect, FoldState, FoldTransaction};
use note_model::{Change, DocChange, map_anchors, map_pos};

#[test]
fn maps_positions_around_an_insertion() {
    let changes: [Change; 1] = [(5, 5, 3)];
    assert_eq!(map_pos(4, &changes, 1), 4);
    assert_eq!(map_pos(5, &changes, 1), 8);
    assert_eq!(map_pos(5, &changes, -1), 5);
    assert_eq!(map_pos(6, &changes, 1), 9);
}

#[test]
fn maps_positions_through_deletions_and_replacements() {
    let deletion: [Change; 1] = [(2, 6, 0)];
    assert_eq!(
        [1, 2, 4, 6, 8].map(|pos| map_pos(pos, &deletion, 1)),
        [1, 2, 2, 2, 4]
    );
    let replacement: [Change; 1] = [(2, 6, 3)];
    // CodeMirror: the start of a replaced range stays before the insert even with assoc 1.
    assert_eq!(map_pos(2, &replacement, 1), 2);
    assert_eq!(map_pos(4, &replacement, 1), 5);
    assert_eq!(map_pos(4, &replacement, -1), 2);
    assert_eq!(map_pos(6, &replacement, 1), 5);
    assert_eq!(map_pos(7, &replacement, 1), 6);
    let several: [Change; 2] = [(0, 0, 2), (4, 6, 1)];
    assert_eq!(map_anchors(&[0, 3, 5, 8], &several), [2, 5, 7, 9]);
}

/// A tiny deterministic generator, so the parity sweep needs no extra crate.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % bound.max(1)
    }
}

#[test]
fn matches_editor_core_change_set_mapping() {
    let mut rng = Lcg(7);
    for _ in 0..2000 {
        let len = 1 + rng.next(24);
        // Sorted, non-overlapping specs in old-document coordinates.
        let mut specs = Vec::new();
        let mut pos = 0;
        while pos <= len && specs.len() < 4 {
            let from = pos + rng.next(len - pos + 1);
            let to = from + rng.next(len - from + 1).min(4);
            let insert = "x".repeat(rng.next(4));
            if from == to && insert.is_empty() {
                pos = from + 1;
                continue;
            }
            specs.push(ChangeSpec::replace(from, to, insert));
            pos = to + 1;
        }
        let set = ChangeSet::of(specs, len);
        let mut changes: Vec<Change> = Vec::new();
        set.iter_changes(
            |_, from, to, _, _, inserted| changes.push((from, to, inserted.len())),
            false,
        );
        for pos in 0..=len {
            for assoc in [-1, 1] {
                assert_eq!(
                    map_pos(pos, &changes, assoc),
                    set.map_pos(pos, assoc),
                    "{changes:?} pos {pos} assoc {assoc}"
                );
            }
        }
    }
}

const NOTE: &str = "# Main\n\n- Parent\n  - Child\n    - Leaf\n- Peer\n  - Kid\n";

fn edit(text: &str, from: usize, to: usize, insert: &str) -> (String, Change) {
    let mut next = text.to_string();
    next.replace_range(from..to, insert);
    (next, (from, to, insert.len()))
}

#[test]
fn folds_follow_edits_and_drop_when_their_region_disappears() {
    let tree = parse(NOTE);
    let mut state = FoldState::new(NOTE, &tree);
    let parent = NOTE.find("- Parent").unwrap();
    let peer = NOTE.find("- Peer").unwrap();
    state.update(&FoldTransaction {
        effects: &[FoldEffect::SetFolds(vec![parent, peer, 9999])],
        ..Default::default()
    });
    assert_eq!(
        state.collapsed(),
        [parent, peer],
        "unknown anchors are dropped"
    );

    // Typing before the list shifts both anchors.
    let (text, change) = edit(NOTE, 2, 2, "The ");
    let tree = parse(&text);
    let changes = [change];
    assert!(state.update(&FoldTransaction {
        doc: Some(DocChange {
            changes: &changes,
            text: &text,
            tree: &tree
        }),
        ..Default::default()
    }));
    assert_eq!(state.collapsed(), [parent + 4, peer + 4]);

    // Deleting Peer's child leaves Peer with no region, so its fold drops.
    let kid = text.find("\n  - Kid").unwrap();
    let (text, change) = edit(&text, kid, kid + "\n  - Kid".len(), "");
    let tree = parse(&text);
    let changes = [change];
    state.update(&FoldTransaction {
        doc: Some(DocChange {
            changes: &changes,
            text: &text,
            tree: &tree,
        }),
        ..Default::default()
    });
    assert_eq!(state.collapsed(), [parent + 4]);
}

#[test]
fn selection_and_focus_unfold_what_would_hide_them() {
    let tree = parse(NOTE);
    let mut state = FoldState::new(NOTE, &tree);
    let main = 0;
    let parent = NOTE.find("- Parent").unwrap();
    let child = NOTE.find("- Child").unwrap();
    let all = vec![main, parent, child];
    state.update(&FoldTransaction {
        effects: &[FoldEffect::SetFolds(all.clone())],
        ..Default::default()
    });

    // A selection on the hidden leaf, in the same transaction as SetFolds, is ignored.
    let leaf = NOTE.find("Leaf").unwrap();
    state.update(&FoldTransaction {
        effects: &[FoldEffect::SetFolds(all.clone())],
        selection: Some(&[leaf]),
        ..Default::default()
    });
    assert_eq!(state.collapsed(), all);
    // On its own it unfolds every region hiding the head.
    state.update(&FoldTransaction {
        selection: Some(&[leaf]),
        ..Default::default()
    });
    assert!(state.collapsed().is_empty());

    // Focusing Child unfolds the regions that contain Child's anchor.
    state.update(&FoldTransaction {
        effects: &[FoldEffect::SetFolds(all.clone())],
        ..Default::default()
    });
    state.update(&FoldTransaction {
        effects: &[FoldEffect::SetFocus(Some(child))],
        ..Default::default()
    });
    assert!(state.collapsed().is_empty(), "{:?}", state.collapsed());
    // Clearing focus leaves folds alone.
    state.update(&FoldTransaction {
        effects: &[FoldEffect::SetFolds(vec![parent])],
        ..Default::default()
    });
    state.update(&FoldTransaction {
        effects: &[FoldEffect::SetFocus(None)],
        ..Default::default()
    });
    assert_eq!(state.collapsed(), [parent]);
    // A head at a region's `from` (the end of its visible line) stays visible.
    let region_from = state.region(parent).unwrap().from;
    state.update(&FoldTransaction {
        selection: Some(&[region_from]),
        ..Default::default()
    });
    assert_eq!(state.collapsed(), [parent]);
}

#[test]
fn focus_follows_edits_and_ends_when_the_caret_leaves_or_the_anchor_goes() {
    let tree = parse(NOTE);
    let parent = NOTE.find("- Parent").unwrap();
    let mut focus = FocusState::new(NOTE, &tree, Some(parent));
    assert_eq!(focus.target().map(|t| t.label.as_str()), Some("Parent"));
    assert_eq!(
        focus
            .chain()
            .iter()
            .map(|t| t.label.as_str())
            .collect::<Vec<_>>(),
        ["Main", "Parent"]
    );

    // Typing inside the item keeps focus and maps the anchor.
    let (text, change) = edit(NOTE, 0, 0, "x");
    let tree = parse(&text);
    let changes = [change];
    let inside = parent + 5;
    focus.update(
        &text,
        &tree,
        &FocusTransaction {
            doc: Some(DocChange {
                changes: &changes,
                text: &text,
                tree: &tree,
            }),
            selection: Some(&[inside]),
            ..Default::default()
        },
    );
    assert_eq!(focus.target().map(|t| t.anchor), Some(parent + 1));

    // An edit whose selection lands outside the target ends focus.
    let (text2, change) = edit(&text, text.len(), text.len(), "- New\n");
    let tree2 = parse(&text2);
    let changes = [change];
    focus.update(
        &text2,
        &tree2,
        &FocusTransaction {
            doc: Some(DocChange {
                changes: &changes,
                text: &text2,
                tree: &tree2,
            }),
            selection: Some(&[text2.len()]),
            ..Default::default()
        },
    );
    assert!(focus.target().is_none());

    // Without a doc change, the same anchor is a no-op; a missing anchor clears.
    let mut focus = FocusState::new(&text, &tree, Some(parent + 1));
    assert!(!focus.update(
        &text,
        &tree,
        &FocusTransaction {
            set_focus: Some(Some(parent + 1)),
            ..Default::default()
        }
    ));
    assert!(focus.update(
        &text,
        &tree,
        &FocusTransaction {
            set_focus: Some(Some(3)),
            ..Default::default()
        }
    ));
    assert!(focus.target().is_none());
}
