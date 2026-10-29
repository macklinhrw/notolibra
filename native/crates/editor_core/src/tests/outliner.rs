//! Enter, Tab and Shift-Tab in lists, after Logseq's outliner (revision
//! 50e184962fb5e28f20c0ec34013284ecd09db8db, `keydown-new-block`,
//! `insert-new-block!` and `indent-outdent-blocks`; behavior only). Macklin,
//! October 20, 2026: "copy logseq's behavior when it comes to
//! tabbing/untabbing creating new bullets and where those bullets go".
//! Documents mark the caret with `‸` and a selection with `«…»`.

use super::marked;
use crate::history::undo;
use crate::lists::{continue_list, indent_list};
use crate::view::{CommandContext, FocusTarget, FoldRegion};
use crate::{Config, EditorState, Transaction};

fn show(state: &EditorState) -> String {
    let mut text = state.text().to_string();
    let main = state.selection().main();
    if main.is_empty() {
        text.insert(main.head(), '‸');
    } else {
        text.insert(main.to, '»');
        text.insert(main.from, '«');
    }
    text
}

fn run(doc: &str, ctx: &CommandContext, command: impl Fn(&EditorState, &CommandContext) -> Option<Transaction>) -> String {
    let mut state = marked(doc, Config::default());
    let tr = command(&state, ctx).expect("handled");
    state.apply(tr);
    show(&state)
}

fn enter(doc: &str) -> String {
    run(doc, &CommandContext::default(), continue_list)
}

fn tab(doc: &str) -> String {
    run(doc, &CommandContext::default(), |s, c| indent_list(s, false, c))
}

fn shift_tab(doc: &str) -> String {
    run(doc, &CommandContext::default(), |s, c| indent_list(s, true, c))
}

// Enter

#[test]
fn enter_at_the_end_of_a_leaf_opens_the_next_sibling() {
    assert_eq!(enter("- a‸\n- b"), "- a\n- ‸\n- b");
    assert_eq!(enter("- a\n  - x‸\n- b"), "- a\n  - x\n  - ‸\n- b");
}

#[test]
fn enter_at_the_end_of_a_parent_opens_its_first_child() {
    assert_eq!(enter("- a‸\n  - c\n  - d\n- e"), "- a\n  - ‸\n  - c\n  - d\n- e");
    assert_eq!(enter("- a‸\n    - c"), "- a\n    - ‸\n    - c");
    assert_eq!(enter("- a‸\n\t- c"), "- a\n\t- ‸\n\t- c");
}

#[test]
fn enter_at_the_end_of_a_collapsed_parent_opens_a_sibling_after_its_subtree() {
    let ctx = CommandContext {
        collapsed_folds: &[FoldRegion { anchor: 0, from: 3, to: 15 }],
        ..CommandContext::default()
    };
    assert_eq!(run("- a‸\n  - c\n  - d\n- e", &ctx, continue_list), "- a\n  - c\n  - d\n- ‸\n- e");
}

#[test]
fn splitting_moves_the_rest_into_the_new_item_and_children_stay() {
    assert_eq!(enter("- ab‸cd\n- e"), "- ab\n- ‸cd\n- e");
    assert_eq!(enter("- ab‸cd\n  - c"), "- ab\n  - ‸cd\n  - c");
    // The moved text is left-trimmed.
    assert_eq!(enter("- ab‸   cd"), "- ab\n- ‸cd");
    // A selection is replaced.
    assert_eq!(enter("- a«bc»d"), "- a\n- ‸d");
}

#[test]
fn splitting_a_multi_line_item_reindents_its_continuation_lines() {
    assert_eq!(enter("- ab‸cd\n  ef\n- g"), "- ab\n- ‸cd\n  ef\n- g");
    assert_eq!(enter("- ab‸cd\n  ef\n  - c"), "- ab\n  - ‸cd\n    ef\n  - c");
    // From a continuation line.
    assert_eq!(enter("- ab\n  cd‸ef\n- g"), "- ab\n  cd\n- ‸ef\n- g");
}

#[test]
fn enter_at_the_start_of_the_text_opens_an_item_above() {
    assert_eq!(enter("- ‸ab\n  - c"), "- \n- ‸ab\n  - c");
    assert_eq!(enter("- x\n- ‸ab"), "- x\n- \n- ‸ab");
    assert_eq!(enter("- [x] ‸done"), "- [ ] \n- [x] ‸done");
}

#[test]
fn an_empty_item_outdents_opens_a_sibling_or_ends_the_list() {
    // The last child: outdent, to just after its parent.
    assert_eq!(enter("- a\n  - ‸"), "- a\n- ‸");
    assert_eq!(enter("- a\n  - b\n    - ‸\n- c"), "- a\n  - b\n  - ‸\n- c");
    // Siblings after it: another empty sibling.
    assert_eq!(enter("- a\n  - ‸\n  - b"), "- a\n  - \n  - ‸\n  - b");
    // Top level: the list ends.
    assert_eq!(enter("- a\n- ‸"), "- a\n\n‸");
    assert_eq!(enter("- ‸"), "‸");
}

#[test]
fn tasks_continue_unchecked_and_numbers_count_up() {
    assert_eq!(enter("- [x] a‸"), "- [x] a\n- [ ] ‸");
    assert_eq!(enter("1. a‸\n2. b\n3. c"), "1. a\n2. ‸\n3. b\n4. c");
    assert_eq!(enter("1. ‸a\n2. b"), "1. \n2. ‸a\n3. b");
    assert_eq!(enter("- a‸\n  1. c\n  2. d"), "- a\n  1. ‸\n  2. c\n  3. d");
    assert_eq!(enter("1. a\n   1. ‸\n   2. b"), "1. a\n   1. \n   2. ‸\n   3. b");
}

#[test]
fn a_focused_item_keeps_new_items_in_its_branch() {
    let ctx = CommandContext {
        focus: Some(FocusTarget { anchor: 0, to: 3 }),
        ..CommandContext::default()
    };
    assert_eq!(run("- a‸\n- b", &ctx, continue_list), "- a\n  - ‸\n- b");
    assert_eq!(run("- ‸\n- b", &ctx, continue_list), "- \n  - ‸\n- b");
}

#[test]
fn enter_is_one_undo_step() {
    for doc in ["- ab‸cd\n  - c", "- ‸ab", "- a\n  - ‸", "1. a‸\n2. b"] {
        let mut state = marked(doc, Config::default());
        let tr = continue_list(&state, &CommandContext::default()).unwrap();
        state.apply(tr);
        let tr = undo(&state).unwrap();
        state.apply(tr);
        assert_eq!(show(&state).replace('‸', ""), doc.replace('‸', ""), "{doc:?}");
    }
}

// Tab and Shift-Tab

#[test]
fn tab_makes_the_item_the_last_child_of_the_one_above() {
    assert_eq!(tab("- a\n- b‸"), "- a\n  - b‸");
    assert_eq!(tab("- a\n  - x\n- b‸\n  - y"), "- a\n  - x\n  - b‸\n    - y");
    // The first item of a list stays put.
    assert_eq!(tab("- a‸\n- b"), "- a‸\n- b");
    assert_eq!(tab("- a\n  - x‸"), "- a\n  - x‸");
}

#[test]
fn tab_sets_the_caret_so_a_collapsed_new_parent_unfolds() {
    let state = marked("- a\n  - x\n- b‸", Config::default());
    let tr = indent_list(&state, false, &CommandContext::default()).unwrap();
    assert!(tr.selection.is_some(), "the caret is set, not just mapped");
}

#[test]
fn shift_tab_moves_the_item_after_its_parent_with_the_following_siblings_as_children() {
    assert_eq!(shift_tab("- p\n  - a\n  - b‸\n  - c\n  - d\n- q"), "- p\n  - a\n- b‸\n  - c\n  - d\n- q");
    assert_eq!(shift_tab("- p\n  - b‸\n    - x\n  - c"), "- p\n- b‸\n  - x\n  - c");
    // The last child just moves out.
    assert_eq!(shift_tab("- p\n  - a\n  - b‸\n- q"), "- p\n  - a\n- b‸\n- q");
    // Top level stays put.
    assert_eq!(shift_tab("- a‸"), "- a‸");
}

#[test]
fn shift_tab_reindents_following_siblings_into_a_wider_content_column() {
    // `1. ` puts the text at column 3; the siblings were at 2, where they
    // would stay its siblings.
    assert_eq!(shift_tab("- p\n  1. b‸\n  2. c\n     - x"), "- p\n1. b‸\n   2. c\n      - x");
}

#[test]
fn tab_and_shift_tab_keep_bullet_focus_in_place() {
    // The focused item doesn't move, and nothing leaves its branch.
    let ctx = CommandContext {
        focus: Some(FocusTarget { anchor: 4, to: 9 }),
        ..CommandContext::default()
    };
    assert_eq!(run("- a\n- b‸", &ctx, |s, c| indent_list(s, false, c)), "- a\n- b‸");
    let ctx = CommandContext {
        focus: Some(FocusTarget { anchor: 0, to: 9 }),
        ..CommandContext::default()
    };
    assert_eq!(run("- a\n  - b‸", &ctx, |s, c| indent_list(s, true, c)), "- a\n  - b‸");
}
