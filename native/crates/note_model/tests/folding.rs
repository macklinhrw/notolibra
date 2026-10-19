//! Port of tests/folding.test.ts ("note folding").

use markdown::parse;
use note_model::folding::{
    FoldEffect, FoldRegion, FoldState, FoldTransaction, fold_regions, outer_folds,
};
use note_model::{Change, DocChange};

const CONTENT: &str = "# Main\n\nIntro\n\n- Parent\n  wrapped parent\n  - Child\n    - Grandchild\n  - Sibling\n- Peer\n\n## Child heading\n\nText\n\n# Next\n\nEnd";

fn regions(text: &str) -> Vec<FoldRegion> {
    fold_regions(text, &parse(text))
}

fn slice(text: &str, region: &FoldRegion) -> String {
    text[region.from..region.to].to_string()
}

#[test]
fn retains_wrapped_parents_and_stops_at_peer_list_items_and_same_level_headings() {
    let regions = regions(CONTENT);
    let main = regions.iter().find(|r| r.label == "Main").unwrap();
    let parent = regions
        .iter()
        .find(|r| r.label.starts_with("Parent"))
        .unwrap();
    assert!(slice(CONTENT, main).contains("## Child heading"));
    assert!(!slice(CONTENT, main).contains("# Next"));
    assert!(slice(CONTENT, parent).contains("Grandchild"));
    assert!(!slice(CONTENT, parent).contains("wrapped parent"));
    assert!(!slice(CONTENT, parent).contains("Peer"));
    let anchors: Vec<usize> = regions.iter().map(|r| r.anchor).collect();
    let outer: Vec<&str> = outer_folds(&regions, &anchors)
        .iter()
        .map(|r| r.label.as_str())
        .collect();
    assert_eq!(outer, ["Main", "Next"]);
}

#[test]
fn ignores_code_lookalikes_and_handles_setext_headings_and_ordered_task_parents() {
    let regions = regions(
        "Title\n=====\n\n```\n# fake\n- fake\n  - nested\n```\n\n1. [ ] Task\n   - Child\n2. Peer\n",
    );
    let labels: Vec<&str> = regions.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, ["Title", "Task"]);
}

#[test]
fn anchors_nested_folds_to_the_visible_marker_with_indentation() {
    for indent in ["  ", "    ", "\t"] {
        let text = format!("- Root\n{indent}- Parent\n{indent}{indent}- Child\n{indent}- Peer\n");
        let regions = regions(&text);
        let region = regions
            .iter()
            .find(|r| r.label == "Parent")
            .unwrap_or_else(|| panic!("{indent:?}"));
        assert_eq!(region.anchor, text.find("- Parent").unwrap(), "{indent:?}");
        assert!(slice(&text, region).contains("Child"), "{indent:?}");
        assert!(!slice(&text, region).contains("Peer"), "{indent:?}");
    }
}

#[test]
fn includes_the_complete_empty_final_child_with_trailing_whitespace() {
    for trailing in [" ", "   ", "\t", ""] {
        let text = format!("- Parent\n    - Child\n    -{trailing}\n\n- Peer\n");
        let regions = regions(&text);
        let parent = regions.iter().find(|r| r.label == "Parent").unwrap();
        assert_eq!(parent.to, text.find("\n\n- Peer").unwrap(), "{trailing:?}");
        assert_eq!(
            slice(&text, parent),
            format!("\n    - Child\n    -{trailing}"),
            "{trailing:?}"
        );
    }
}

#[test]
fn maps_folds_after_edits_preserves_nested_folds_and_reveals_destinations() {
    let tree = parse(CONTENT);
    let mut state = FoldState::new(CONTENT, &tree);
    let regions = state.regions().to_vec();
    let parent = regions
        .iter()
        .find(|r| r.label.starts_with("Parent"))
        .unwrap();
    let all: Vec<usize> = regions.iter().map(|r| r.anchor).collect();
    state.update(&FoldTransaction {
        effects: &[FoldEffect::SetFolds(all)],
        ..Default::default()
    });
    let grandchild = CONTENT.find("Grandchild").unwrap();
    state.update(&FoldTransaction {
        effects: &[FoldEffect::RevealPosition(grandchild)],
        ..Default::default()
    });
    let next = CONTENT.find("# Next").unwrap();
    assert!(!state.collapsed().contains(&parent.anchor));
    assert!(state.collapsed().contains(&next));

    let edited = format!("Preface\n\n{CONTENT}");
    let edited_tree = parse(&edited);
    let changes: [Change; 1] = [(0, 0, "Preface\n\n".len())];
    state.update(&FoldTransaction {
        doc: Some(DocChange {
            changes: &changes,
            text: &edited,
            tree: &edited_tree,
        }),
        ..Default::default()
    });
    assert!(state.collapsed().contains(&(next + 9)));
    assert_eq!(edited, format!("Preface\n\n{CONTENT}"));
}
