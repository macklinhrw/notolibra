//! Port of `tests/lists.test.ts`. Cases that only check live-preview
//! decorations ("keeps all marker types rendered…", "keeps list syntax
//! literal inside code and metadata") belong to `crates/live_preview`; the
//! mixed cases keep their command assertions here.

use markdown::NodeKind;

use super::state_at;
use crate::lists::{
    continue_list, indent_list, list_backspace, list_delete, list_home, list_line_break,
};
use crate::{CommandContext, Config, EditorState, Transaction};

struct Outcome {
    doc: String,
    cursor: usize,
    handled: bool,
}

/// The test file's `command(doc, run, cursor)`.
fn command(
    doc: &str,
    run: impl FnOnce(&EditorState) -> Option<Transaction>,
    cursor: usize,
) -> Outcome {
    let mut state = state_at(doc, cursor, Config::bare());
    let handled = state.run(run);
    Outcome {
        doc: state.text().to_string(),
        cursor: state.selection().main().head(),
        handled,
    }
}

fn enter(state: &EditorState) -> Option<Transaction> {
    continue_list(state, &CommandContext::default())
}

fn backspace(state: &EditorState) -> Option<Transaction> {
    list_backspace(state, &CommandContext::default())
}

fn delete(state: &EditorState) -> Option<Transaction> {
    list_delete(state, &CommandContext::default())
}

fn indent(state: &EditorState) -> Option<Transaction> {
    indent_list(state, false, &CommandContext::default())
}

fn outdent(state: &EditorState) -> Option<Transaction> {
    indent_list(state, true, &CommandContext::default())
}

// describe('persistent live list markers')

#[test]
fn preserves_children_when_enter_at_a_parent_ending_is_followed_by_deleting_the_empty_item() {
    for indent in ["  ", "    ", "\t"] {
        let doc = format!(
            "- Root\n{indent}- Parent\n{indent}{indent}- Child\n{indent}{indent}{indent}- Grandchild\n{indent}- Peer\n"
        );
        // Logseq: a parent's new item is its first child.
        let entered = command(&doc, enter, doc.find("Parent").unwrap() + "Parent".len());
        assert_eq!(
            entered.doc,
            doc.replacen(
                &format!("{indent}{indent}- Child"),
                &format!("{indent}{indent}- \n{indent}{indent}- Child"),
                1
            ),
            "{indent:?}"
        );
        let deleted = command(&entered.doc, backspace, entered.cursor);
        assert_eq!(deleted.doc, doc, "{indent:?}");
        assert_eq!(
            command(&entered.doc, delete, entered.cursor).doc,
            doc,
            "{indent:?}"
        );
    }
}

#[test]
fn keeps_user_spaces_after_marker_visible_and_editable() {
    // The hidden-range half of this case is live preview's.
    for marker in ["-", "*", "+", "1.", "- [ ]", "- [x]"] {
        let doc = format!("{marker}   ");
        assert_eq!(
            command(&doc, backspace, doc.len()).doc,
            format!("{marker}  "),
            "{marker}"
        );
        assert_eq!(
            command(&doc, list_home, doc.len()).cursor,
            marker.len() + 1,
            "{marker}"
        );
    }
}

#[test]
fn does_not_turn_an_empty_nested_bullet_into_styled_code_after_more_spaces() {
    let doc = "- Parent\n    -       \n";
    assert_eq!(
        command(doc, backspace, doc.len() - 1).doc,
        "- Parent\n    -      \n"
    );
}

#[test]
fn continues_bullets_numbering_and_unchecked_tasks_then_exits_an_empty_list() {
    let at_end = |doc: &str| command(doc, enter, doc.len()).doc;
    assert_eq!(at_end("- item"), "- item\n- ");
    assert_eq!(at_end("1. item"), "1. item\n2. ");
    assert_eq!(at_end("- [x] done"), "- [x] done\n- [ ] ");
    assert_eq!(at_end("- item\n- "), "- item\n\n");
}

#[test]
fn keeps_a_shift_enter_continuation_within_the_item_without_another_bullet() {
    assert_eq!(command("- item", list_line_break, 6).doc, "- item\n  ");
    assert_eq!(
        command("  - nested", list_line_break, 10).doc,
        "  - nested\n    "
    );
    assert!(!command("Plain prose", list_line_break, 11).handled);
    let doc = "- item\n  context";
    assert_eq!(command(doc, enter, doc.len()).doc, "- item\n  context\n- ");
}

#[test]
fn indents_an_item_and_its_children_together_and_round_trips_with_outdent() {
    let doc = "- First\n- Parent\n  - Child\n    continuation\n- Last";
    let result = command(doc, indent, doc.find("Parent").unwrap() + 3);
    assert_eq!(
        result.doc,
        "- First\n  - Parent\n    - Child\n      continuation\n- Last"
    );
    assert_eq!(command(&result.doc, outdent, result.cursor).doc, doc);
    assert_eq!(command("- First", indent, 7).doc, "- First");
}

#[test]
fn removes_structure_at_the_text_boundary_and_preserves_the_text() {
    assert_eq!(command("- item", backspace, 2).doc, "item");
    assert_eq!(command("- [ ] item", backspace, 6).doc, "item");
    assert_eq!(
        command("- Parent\n  - Child", backspace, 13).doc,
        "- Parent\n- Child"
    );
    assert!(!command("```\n- literal\n```", backspace, 6).handled);
}

#[test]
fn deletes_an_empty_child_without_changing_the_hierarchy_of_following_siblings() {
    for indent in ["  ", "\t"] {
        let doc = format!("- Parent\n{indent}- \n{indent}- First\n{indent}- Second\n- Last");
        let first_break = doc.find('\n').unwrap();
        let cursor = first_break + 1 + doc[first_break + 1..].find('\n').unwrap();
        let result = command(&doc, backspace, cursor);
        assert_eq!(
            result.doc,
            doc.replacen(&format!("{indent}- \n"), "", 1),
            "{indent:?}"
        );
        assert_eq!(result.cursor, "- Parent".len(), "{indent:?}");
        let forward = command(&doc, delete, cursor);
        assert_eq!(forward.doc, result.doc, "{indent:?}");
        assert_eq!(
            forward.cursor,
            forward.doc.find("First").unwrap(),
            "{indent:?}"
        );
    }
}

#[test]
fn handles_empty_task_numbered_first_and_final_items_without_losing_neighboring_text() {
    for marker in ["-", "*", "+", "1.", "- [ ]", "- [x]"] {
        let doc = format!("{marker}\n- Next");
        let result = command(&doc, backspace, marker.len());
        assert_eq!(result.doc, "- Next", "{marker}");
        assert_eq!(result.cursor, 2, "{marker}");
        let doc = format!("{marker} Before\n{marker} ");
        assert_eq!(
            command(&doc, backspace, doc.len()).doc,
            format!("{marker} Before"),
            "{marker}"
        );
    }
    assert_eq!(command("-", backspace, 1).doc, "");
    let doc = "- Parent\n  - ";
    assert_eq!(command(doc, delete, doc.len()).doc, "- Parent");
}

#[test]
fn preserves_tab_indentation_when_continuing_a_nested_item() {
    let result = command(
        "- Parent\n\t- First\n\t- Second",
        enter,
        "- Parent\n\t- First".len(),
    );
    assert_eq!(result.doc, "- Parent\n\t- First\n\t- \n\t- Second");
    assert_eq!(result.cursor, "- Parent\n\t- First\n\t- ".len());
}

/// Logseq: Enter on an empty item with siblings after it opens another
/// empty sibling; on an empty last child it outdents to just after its
/// parent; at the top level it ends the list.
#[test]
fn an_empty_item_opens_a_sibling_outdents_or_ends_the_list() {
    for indent in ["  ", "    ", "\t"] {
        let i2 = indent.repeat(2);
        let i3 = indent.repeat(3);
        let doc = format!(
            "- Root\n{indent}- Branch\n{i2}- Leaf\n{i2}- \n{i2}- Following\n{i3}- Descendant\n{indent}- Other\n- Last"
        );
        let cursor = doc.find(&format!("{i2}- \n")).unwrap() + indent.len() * 2 + 2;
        let first = command(&doc, enter, cursor);
        assert_eq!(
            first.doc,
            doc.replacen(&format!("{i2}- \n"), &format!("{i2}- \n{i2}- \n"), 1),
            "{indent:?}"
        );
        assert_eq!(first.cursor, cursor + i2.len() + 3, "{indent:?}");
        let last = format!("- Root\n{indent}- Branch\n{i2}- Leaf\n{i2}- ");
        let outdented = command(&last, enter, last.len());
        assert_eq!(outdented.doc, format!("- Root\n{indent}- Branch\n{i2}- Leaf\n{indent}- "), "{indent:?}");
        let again = command(&outdented.doc, enter, outdented.cursor);
        assert_eq!(again.doc, format!("- Root\n{indent}- Branch\n{i2}- Leaf\n- "), "{indent:?}");
        let ended = command(&again.doc, enter, again.cursor);
        assert_eq!(ended.doc, format!("- Root\n{indent}- Branch\n{i2}- Leaf\n\n"), "{indent:?}");
    }
}

#[test]
fn never_turns_following_nested_bullets_into_a_code_block_when_enter_promotes_an_empty_bullet_repeatedly()
 {
    let mut doc = "- Root\n    - Branch\n        - Leaf\n        - \n        - Following\n            - Descendant\n    - Other\n- Last".to_string();
    let mut cursor = doc.find("        - \n").unwrap() + 10;
    for _ in 0..3 {
        let next = command(&doc, enter, cursor);
        doc = next.doc;
        cursor = next.cursor;
        let state = state_at(&doc, 0, Config::bare());
        let code: Vec<&str> = state
            .tree()
            .iter()
            .filter(|n| n.is(NodeKind::CodeBlock))
            .map(|n| &doc[n.from() as usize..n.to() as usize])
            .collect();
        assert_eq!(code, Vec::<&str>::new(), "{doc:?}");
    }
}

// describe('fresh bullets after extra separator spaces')

#[test]
fn normalizes_the_new_separator_and_nests_on_the_first_tab() {
    let entered = command("-  First\n", enter, 8);
    assert_eq!(entered.doc, "-  First\n- \n");
    assert_eq!(entered.cursor, 11);
    let nested = command(&entered.doc, indent, entered.cursor);
    assert_eq!(nested.doc, "-  First\n   - \n");
}

// describe('list continuation spacing')

#[test]
fn creates_a_clean_empty_marker_after() {
    for (source, next) in [
        ("-  First", "- "),
        ("-   First", "- "),
        (" -  First", " - "),
        ("1.  First", "2. "),
        ("- [x]  First", "- [ ] "),
        ("- Root\n  -  First", "  - "),
        ("- Root\n\t-  First", "\t- "),
    ] {
        let entered = command(source, enter, source.len());
        assert_eq!(entered.doc, format!("{source}\n{next}"), "{source:?}");
        assert_eq!(entered.cursor, entered.doc.len(), "{source:?}");
        assert_eq!(
            command(&entered.doc, backspace, entered.doc.len()).doc,
            source,
            "{source:?}"
        );
        assert_eq!(
            command(&entered.doc, delete, entered.doc.len()).doc,
            source,
            "{source:?}"
        );
    }
}

#[test]
fn nests_under_the_actual_content_column_of() {
    for (first, columns) in [
        ("- First", 2),
        ("-  First", 3),
        ("-   First", 4),
        ("-    First", 5),
        ("1.  First", 4),
        ("-\tFirst", 4),
    ] {
        let child = if first.starts_with("1.") {
            "2. Child"
        } else {
            "- Child"
        };
        let doc = format!("{first}\n{child}");
        let nested = command(&doc, indent, doc.len());
        assert_eq!(
            nested.doc,
            format!("{first}\n{}{child}", " ".repeat(columns)),
            "{first:?}"
        );
        assert_eq!(
            command(&nested.doc, outdent, nested.cursor).doc,
            doc,
            "{first:?}"
        );
    }
}

/// Logseq left-trims the text that moves to the new item
/// (`compute-fst-snd-block-text`); the first item keeps its spacing.
#[test]
fn trims_the_moved_text_when_splitting_in_the_middle() {
    let split = command("-  First remaining", enter, 8);
    assert_eq!(split.doc, "-  First\n- remaining");
    assert_eq!(split.cursor, 11);
}
