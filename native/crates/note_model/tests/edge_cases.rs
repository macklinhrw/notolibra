//! Own tests: the APIs a gpui UI calls, UTF-8 offsets and edge cases.

use markdown::parse;
use note_model::Scope;
use note_model::callouts::{CalloutFold, callout_header, callout_models};
use note_model::completion::{
    PickerKey, picker_move, picker_status, wiki_context, wiki_files, wiki_insertion, wiki_query,
};
use note_model::focus::{
    FocusKind, FocusState, base_depth, clamp_to_focus, focus_allows_edit, focus_bounds_after,
    focus_chain, focus_hidden_ranges, focus_target_at, focus_targets,
};
use note_model::folding::{
    FoldKind, FoldState, can_expand_children, collapse_children, collapse_till_max,
    expand_children, fold_guide_at, fold_regions,
};
use note_model::frontmatter::{Frontmatter, inspect_frontmatter};
use note_model::table::{
    CellKey, CellMove, CellRange, add_table_row, cell_input, cell_source_position, navigate,
    parse_table,
};
use note_model::tags::{tag_insertion, tag_query, tag_text};

const NOTE: &str = "# Main\n\n- Parent\n  - Child\n    - Leaf\n- Peer\n\n# Next\n\nEnd";

#[test]
fn utf8_offsets_after_multibyte_text() {
    let text = "# Über 日本\n\n- Ünïcode 🚀\n  - Kind\n";
    let regions = fold_regions(text, &parse(text));
    let heading = &regions[0];
    assert_eq!(heading.label, "Über 日本");
    assert_eq!(heading.from, "# Über 日本".len());
    let item = regions.iter().find(|r| r.kind == FoldKind::List).unwrap();
    assert_eq!(item.anchor, text.find("- Ünïcode").unwrap());
    assert_eq!(item.label, "Ünïcode 🚀");
    assert_eq!(&text[item.from..item.to], "\n  - Kind");
}

#[test]
fn heading_labels_keep_closing_hashes_and_strip_setext_underlines() {
    let text = "## A ##\n\nx\n\nB\n---\n\ny\n";
    let labels: Vec<String> = fold_regions(text, &parse(text))
        .into_iter()
        .map(|r| r.label)
        .collect();
    assert_eq!(labels, ["A ##", "B"]);
}

#[test]
fn chevrons_placeholders_and_hidden_ranges() {
    let tree = parse(NOTE);
    let mut state = FoldState::new(NOTE, &tree);
    let parent = NOTE.find("- Parent").unwrap();
    let child = NOTE.find("- Child").unwrap();
    assert_eq!(state.toggle(child, &[]), None);
    // Collapsing Parent with the caret inside moves the caret to the visible line end.
    let caret = state.toggle(
        parent,
        &[(NOTE.find("Leaf").unwrap(), NOTE.find("Leaf").unwrap())],
    );
    assert_eq!(caret, Some(state.region(parent).unwrap().from));
    let view = state.view(None);
    assert_eq!(
        view.placeholders
            .iter()
            .map(|r| r.anchor)
            .collect::<Vec<_>>(),
        [parent]
    );
    // Child's chevron is inside the hidden range, so it isn't drawn.
    let controls: Vec<(usize, bool)> = view
        .controls
        .iter()
        .map(|c| (c.region.anchor, c.collapsed))
        .collect();
    assert_eq!(
        controls,
        [
            (0, false),
            (parent, true),
            (NOTE.find("# Next").unwrap(), false)
        ]
    );
    assert_eq!(view.controls[1].label(), "Expand Parent");
    // Both collapsed regions go to list commands; only Parent is drawn.
    assert_eq!(state.collapsed_ranges().len(), 2);
    let leaf = NOTE.find("Leaf").unwrap();
    assert!(state.hidden(None, leaf, leaf + 4));
    assert!(!state.hidden(None, 0, 6));
    // Focus on Next: everything before it is outside the focus.
    let next = NOTE.find("# Next").unwrap();
    let focus = Some(Scope::new(next, NOTE.len()));
    assert!(state.hidden(focus, 0, 6));
    assert!(state.view(focus).placeholders.is_empty());
    // Toggling again expands.
    assert_eq!(state.toggle(parent, &[]), None);
    assert_eq!(state.collapsed(), [child]);
}

#[test]
fn guide_clicks_pick_the_nearest_axis_within_five_pixels() {
    let tree = parse(NOTE);
    let regions = fold_regions(NOTE, &tree);
    let parent = NOTE.find("- Parent").unwrap();
    let child = NOTE.find("- Child").unwrap();
    let guides = [(parent, 7.5), (child, 37.5)];
    assert_eq!(
        fold_guide_at(guides, 3.0, &regions).map(|r| r.anchor),
        Some(parent)
    );
    assert_eq!(
        fold_guide_at(guides, 41.0, &regions).map(|r| r.anchor),
        Some(child)
    );
    assert_eq!(fold_guide_at(guides, 20.0, &regions), None);
    // Headings never answer guide clicks.
    assert_eq!(fold_guide_at([(0, 7.5)], 7.5, &regions), None);
}

#[test]
fn fold_menu_children_actions() {
    let tree = parse(NOTE);
    let regions = fold_regions(NOTE, &tree);
    let targets = focus_targets(NOTE, &tree);
    let parent = targets.iter().find(|t| t.label == "Parent").unwrap();
    let collapsed = collapse_children(&regions, &[], parent.scope());
    // The item's own region is in scope, so it collapses with its children.
    assert_eq!(collapsed, [parent.anchor, NOTE.find("- Child").unwrap()]);
    assert!(can_expand_children(&collapsed, parent.anchor, parent.to));
    assert!(expand_children(&collapsed, parent.anchor, parent.to).is_empty());
    assert_eq!(collapse_till_max(&regions, None), 4);
    assert_eq!(collapse_till_max(&[], None), 1);
}

#[test]
fn focus_targets_chain_depth_and_hidden_ranges() {
    let tree = parse(NOTE);
    let targets = focus_targets(NOTE, &tree);
    let labels: Vec<(&str, FocusKind)> =
        targets.iter().map(|t| (t.label.as_str(), t.kind)).collect();
    assert_eq!(
        labels,
        [
            ("Main", FocusKind::Heading),
            ("Parent", FocusKind::List),
            ("Child", FocusKind::List),
            ("Leaf", FocusKind::List),
            ("Peer", FocusKind::List),
            ("Next", FocusKind::Heading),
        ]
    );
    let main = &targets[0];
    // A heading section stops before the newline that ends it.
    assert_eq!(&NOTE[main.to..main.to + 2], "\n#");
    let leaf_pos = NOTE.find("Leaf").unwrap();
    let leaf = focus_target_at(&targets, leaf_pos).unwrap();
    assert_eq!(leaf.label, "Leaf");
    assert_eq!(
        leaf.from,
        NOTE[..leaf.anchor].rfind('\n').unwrap() + 1,
        "from includes indentation"
    );
    let chain: Vec<String> = focus_chain(&targets, leaf)
        .into_iter()
        .map(|t| t.label)
        .collect();
    assert_eq!(chain, ["Main", "Parent", "Child", "Leaf"]);
    let state = FocusState::new(NOTE, &tree, Some(leaf.anchor));
    assert_eq!(state.base_depth(), 2);
    assert_eq!(base_depth(state.chain(), state.target()), 2);
    let hidden = focus_hidden_ranges(NOTE, leaf);
    assert_eq!(hidden[0], (0, leaf.from));
    assert_eq!(hidden[1].0, NOTE.find("- Peer").unwrap());
    assert_eq!(state.hidden_ranges(NOTE), hidden);
    // A target at the start hides nothing before it.
    assert_eq!(
        focus_hidden_ranges(NOTE, main),
        [(NOTE.find("# Next").unwrap(), NOTE.len())]
    );
    // Empty bullets get a placeholder label.
    let empty = "- \n- b\n";
    assert_eq!(focus_targets(empty, &parse(empty))[0].label, "Empty bullet");
    // focusEditor: focusing at a position selects the target's anchor.
    let (focused, caret) = FocusState::focus_at(NOTE, &tree, Some(leaf_pos));
    assert_eq!(
        (focused.target().map(|t| t.anchor), caret),
        (Some(leaf.anchor), Some(leaf.anchor))
    );
}

#[test]
fn focus_boundary_drops_outside_edits_and_clamps_selections() {
    let target = Scope::new(10, 20);
    assert!(focus_allows_edit(target, [(10, 12), (20, 20)]));
    assert!(!focus_allows_edit(target, [(9, 12)]));
    assert!(!focus_allows_edit(target, [(15, 21)]));
    let bounds = focus_bounds_after(target, &[(12, 12, 5)]);
    assert_eq!(bounds, Scope::new(10, 25));
    assert_eq!(
        [0, 15, 30].map(|pos| clamp_to_focus(bounds, pos)),
        [10, 15, 25]
    );
    // Text inserted exactly at the start stays outside, at the end inside.
    assert_eq!(
        focus_bounds_after(target, &[(10, 10, 2), (20, 20, 3)]),
        Scope::new(10, 25)
    );
}

#[test]
fn table_navigation_wraps_adds_rows_and_leaves() {
    let model = parse_table("| A | B |\n| --- | --- |\n| 1 | 2 |", 0).unwrap();
    assert_eq!(
        navigate(&model, 0, 0, CellKey::Tab),
        CellMove::Cell {
            row: 0,
            column: 1,
            add_row: None
        }
    );
    assert_eq!(
        navigate(&model, 0, 1, CellKey::Tab),
        CellMove::Cell {
            row: 1,
            column: 0,
            add_row: None
        }
    );
    assert_eq!(
        navigate(&model, 1, 0, CellKey::ShiftTab),
        CellMove::Cell {
            row: 0,
            column: 1,
            add_row: None
        }
    );
    assert_eq!(navigate(&model, 0, 0, CellKey::ShiftTab), CellMove::Leave);
    assert_eq!(
        navigate(&model, 1, 1, CellKey::Tab),
        CellMove::Cell {
            row: 2,
            column: 0,
            add_row: Some(add_table_row(&model))
        }
    );
    assert_eq!(
        navigate(&model, 1, 1, CellKey::Enter),
        CellMove::Cell {
            row: 2,
            column: 1,
            add_row: Some(add_table_row(&model))
        }
    );
}

#[test]
fn cell_input_tracks_the_active_range_without_reparsing() {
    let source = "| A | B |\n| --- | --- |\n| 1 |";
    let model = parse_table(source, 5).unwrap();
    // A known cell: replace its range and grow it by the encoded text.
    let range = Some(CellRange {
        from: model.rows[1].cells[0].from,
        to: model.rows[1].cells[0].to,
    });
    let (change, next) = cell_input(&model, 1, 0, range, "a|b");
    assert_eq!(change.insert, "a\\|b");
    assert_eq!(
        next,
        Some(CellRange {
            from: change.from,
            to: change.from + 4
        })
    );
    // A missing cell: append it, then find it by reparsing.
    let (change, next) = cell_input(&model, 1, 1, None, "x");
    // The row has a closing pipe, so the cell goes before it.
    assert_eq!(change.insert, "| x ");
    let mut doc = format!("12345{source}");
    doc.replace_range(change.from..change.to, &change.insert);
    let next = next.unwrap();
    assert_eq!(&doc[next.from..next.to], "x");
}

#[test]
fn cell_clicks_map_rendered_text_to_source() {
    // "**bold** &amp; `code`" renders "bold", " & ", "code" runs.
    let source = "**bold** &amp; `code`";
    assert_eq!(cell_source_position(source, Some(2), "bold", 2, false), 4);
    assert_eq!(cell_source_position(source, Some(8), " & ", 2, false), 14);
    assert_eq!(cell_source_position(source, Some(8), " & ", 3, false), 15);
    assert_eq!(cell_source_position(source, Some(15), "code", 1, true), 17);
    assert_eq!(
        cell_source_position(source, None, "x", 0, false),
        source.len()
    );
    assert_eq!(cell_source_position("a\\|b", Some(0), "a|b", 2, false), 3);
}

#[test]
fn frontmatter_delimiting() {
    assert_eq!(inspect_frontmatter("# No"), Frontmatter::None);
    assert_eq!(
        inspect_frontmatter("---\na: 1\n---\nBody").body_start(),
        Some(13)
    );
    let crlf = inspect_frontmatter("\u{FEFF}---\r\na: 1\r\n---  \r\nBody");
    assert!(
        matches!(
            crlf,
            Frontmatter::Valid {
                eol: "\r\n",
                body_start: 21,
                ..
            }
        ),
        "{crlf:?}"
    );
    assert!(matches!(
        inspect_frontmatter("---\na: 1\n"),
        Frontmatter::Invalid { .. }
    ));
    assert_eq!(inspect_frontmatter("---\n---\n").body_start(), Some(8));
    let big = format!("---\n{}\n---\n", "a".repeat(100_001));
    assert!(matches!(
        inspect_frontmatter(&big),
        Frontmatter::Invalid { .. }
    ));
    // 100,000 UTF-16 units of 3-byte characters is still within the limit.
    let wide = format!("---\na: {}\n---\n", "日".repeat(99_990));
    assert!(inspect_frontmatter(&wide).is_valid());
}

#[test]
fn wiki_completion_insertion_and_picker() {
    let text = "See [[Les";
    let query = wiki_query(text, text.len()).unwrap();
    let files = wiki_files(&["Course/Lesson.md"]);
    let insertion = wiki_insertion(&files[0], &query);
    assert_eq!(
        (insertion.from, insertion.to, insertion.insert.as_str()),
        (6, 9, "Lesson]]")
    );
    assert_eq!(insertion.caret, 6 + "Lesson]]".len());
    // Multibyte text before the opener.
    let text = "日本 [[Wö";
    let query = wiki_query(text, text.len()).unwrap();
    assert_eq!((query.from, query.query.as_str()), ("日本 [[".len(), "Wö"));
    assert!(wiki_query("#[[tag", 6).is_none());
    assert!(
        wiki_query("\\\\[[ok", 6).is_some(),
        "an escaped backslash doesn't escape the opener"
    );
    // Rooted targets for URL-like names, and encoded characters.
    let files = wiki_files(&["http:x.md", "a/Q?.md"]);
    let targets: Vec<&str> = files.iter().map(|f| f.target.as_str()).collect();
    assert_eq!(targets, ["/http:x", "Q%3F"]);
    let code = "`[[x`";
    assert!(!wiki_context(&parse(code), 4));
    assert!(wiki_context(&parse("[[x"), 3));
    assert_eq!(picker_move(0, 10, PickerKey::Up), 0);
    assert_eq!(picker_move(5, 10, PickerKey::PageDown), 9);
    assert_eq!(picker_move(0, 0, PickerKey::Down), 0);
    assert_eq!(
        picker_status(1234, false, None),
        "1,234 files · ↑↓ choose · Enter or Tab insert · Esc close"
    );
    assert_eq!(picker_status(0, false, None), "No matching files");
    assert_eq!(picker_status(3, true, None), "Loading files…");
}

#[test]
fn tag_brackets_insertion_and_text() {
    let text = "Hi #[[My page]] x";
    let at = "Hi #[[My".len();
    let query = tag_query(text, at).unwrap();
    assert_eq!(
        (query.from, query.to, query.query.as_str()),
        (4, "Hi #[[My page]]".len(), "My")
    );
    let insertion = tag_insertion(&query, "My page");
    assert_eq!(insertion.insert, "[[My page]]");
    let simple = tag_query("#lea", 4).unwrap();
    assert_eq!(tag_insertion(&simple, "learning").insert, "learning");
    assert_eq!(tag_text("日本語"), "#日本語");
    assert_eq!(tag_text("has space"), "#[[has space]]");
    // A tag after multibyte text.
    let text = "日本 #ta";
    assert_eq!(
        tag_query(text, text.len()).map(|q| q.from),
        Some("日本 #".len())
    );
}

#[test]
fn callout_headers_need_a_separator_and_quotes_in_lists_stay_source() {
    assert!(callout_header("[!note]Title").is_none());
    assert!(callout_header("[!]").is_none());
    let header = callout_header("[!FAQ]- Why?").unwrap();
    assert_eq!(
        (
            header.kind.as_str(),
            header.style,
            header.fold,
            header.length,
            header.title.as_str()
        ),
        (
            "faq",
            "question",
            CalloutFold::Closed,
            "[!FAQ]- ".len(),
            "Faq"
        )
    );
    assert_eq!(callout_header("[!tip]\r\nx").map(|h| h.length), Some(6));
    let listed = "- > [!note] In a list\n";
    assert!(callout_models(listed, &parse(listed)).is_empty());
}
