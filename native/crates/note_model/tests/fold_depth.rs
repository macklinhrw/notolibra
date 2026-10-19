//! Port of tests/fold-depth.test.ts ("collapse to a visible depth").

use markdown::parse;
use note_model::Scope;
use note_model::folding::{FoldRegion, collapse_till, fold_level_at, fold_levels, fold_regions};

const TEXT: &str = "# Main\n\n### Section\n\n- Parent\n  - Child\n    - Leaf\n- Peer\n\n# Other\n\n- Elsewhere\n  - Child\n";

fn regions(text: &str) -> Vec<FoldRegion> {
    fold_regions(text, &parse(text))
}

fn find<'a>(regions: &'a [FoldRegion], label: &str) -> &'a FoldRegion {
    regions.iter().find(|r| r.label == label).unwrap()
}

fn at(needle: &str) -> usize {
    TEXT.find(needle).unwrap()
}

#[test]
fn uses_the_clicked_level_for_parent_and_leaf_bullets_relative_to_focused_scope() {
    let regions = regions(TEXT);
    let parent = find(&regions, "Parent");
    assert_eq!(fold_level_at(&regions, at("- Parent"), None), 3);
    assert_eq!(fold_level_at(&regions, at("- Peer"), None), 3);
    assert_eq!(fold_level_at(&regions, at("- Leaf"), None), 5);
    assert_eq!(
        fold_level_at(
            &regions,
            at("- Leaf"),
            Some(Scope::new(parent.anchor, parent.to))
        ),
        3
    );
}

#[test]
fn counts_real_heading_and_list_ancestry_rather_than_heading_ranks() {
    let regions = regions(TEXT);
    let levels: Vec<(&str, usize)> = fold_levels(&regions, None)
        .iter()
        .map(|e| (e.region.label.as_str(), e.level))
        .collect();
    assert_eq!(
        levels,
        [
            ("Main", 1),
            ("Section", 2),
            ("Parent", 3),
            ("Child", 4),
            ("Other", 1),
            ("Elsewhere", 2)
        ]
    );
    let labels = |depth: usize| -> Vec<String> {
        collapse_till(&regions, depth, &[], None)
            .iter()
            .map(|anchor| {
                regions
                    .iter()
                    .find(|r| r.anchor == *anchor)
                    .unwrap()
                    .label
                    .clone()
            })
            .collect()
    };
    assert_eq!(
        labels(1),
        ["Main", "Section", "Parent", "Child", "Other", "Elsewhere"]
    );
    assert_eq!(labels(3), ["Parent", "Child"]);
    assert!(labels(5).is_empty());
}

#[test]
fn replaces_previous_folds_in_the_focused_branch_and_preserves_unrelated_folds() {
    let regions = regions(TEXT);
    let parent = find(&regions, "Parent");
    let other = find(&regions, "Other");
    let child = regions
        .iter()
        .find(|r| r.label == "Child" && r.anchor > parent.anchor && r.to <= parent.to)
        .unwrap();
    let scope = Some(Scope::new(parent.anchor, parent.to));
    let levels: Vec<usize> = fold_levels(&regions, scope)
        .iter()
        .map(|e| e.level)
        .collect();
    assert_eq!(levels, [1, 2]);
    assert_eq!(
        collapse_till(&regions, 2, &[parent.anchor, other.anchor], scope),
        [other.anchor, child.anchor]
    );
    assert_eq!(
        collapse_till(&regions, 3, &[parent.anchor, other.anchor], scope),
        [other.anchor]
    );
}

#[test]
fn counts_independent_list_trees_and_excludes_code_lookalikes() {
    let regions = regions(
        "- Root\n    - Nested\n        - Leaf\n\n```\n- Fake\n  - Child\n```\n\n- Second\n  - Leaf\n",
    );
    let levels: Vec<usize> = fold_levels(&regions, None)
        .iter()
        .map(|e| e.level)
        .collect();
    assert_eq!(levels, [1, 2, 1]);
}
