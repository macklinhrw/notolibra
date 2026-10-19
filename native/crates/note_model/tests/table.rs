//! Port of tests/table.test.ts ("table source editing").

use markdown::parse;
use note_model::table::{
    TableAlignment, TableChange, TableModel, add_table_column, add_table_row, apply_changes,
    change_table_cell, encode_table_cell, parse_table, table_models, table_row,
};

const SOURCE: &str = "| Name | Notes | Count |\n| :--- | :---: | ---: |\n| Ada | **Early** idea | 4 |\n| Lin | a\\|b | 12 |";

fn parsed(text: &str, from: usize) -> TableModel {
    parse_table(text, from).expect("Invalid fixture")
}

fn apply(doc: &str, changes: &[TableChange]) -> String {
    apply_changes(doc, changes)
}

fn texts(model: &TableModel, row: usize) -> Vec<String> {
    model.rows[row]
        .cells
        .iter()
        .map(|cell| cell.text.clone())
        .collect()
}

#[test]
fn recognizes_alignments_optional_outer_pipes_empty_cells_and_escaped_delimiters() {
    let table = parsed(SOURCE, 0);
    assert_eq!(
        table.align,
        [
            TableAlignment::Left,
            TableAlignment::Center,
            TableAlignment::Right
        ]
    );
    assert_eq!(texts(&table, 2), ["Lin", "a\\|b", "12"]);
    let cells: Vec<String> = table_row(" a | | c ", 0)
        .cells
        .into_iter()
        .map(|c| c.text)
        .collect();
    assert_eq!(cells, ["a", "", "c"]);
    assert_eq!(table_row("| | |", 0).cells.len(), 2);
    assert!(parse_table("a | b\n---\n1 | 2", 0).is_none());
}

#[test]
fn patches_only_the_selected_value_preserving_surrounding_content_and_formatting() {
    let doc = format!("# Before\n\n{SOURCE}\n\nAfter\n");
    let model = parsed(SOURCE, 10);
    assert_eq!(
        apply(&doc, &[change_table_cell(&model, 1, 1, "*New*")]),
        doc.replace("**Early** idea", "*New*")
    );
    assert_eq!(encode_table_cell("a|b\\|c\nd"), "a\\|b\\|c d");
}

#[test]
fn adds_missing_cells_and_columns_without_dropping_existing_source() {
    for row in ["| Ada |", "Ada", "| Ada |   "] {
        let text = format!("| A | B | C |\n| --- | --- | --- |\n{row}");
        let edited = apply(&text, &[change_table_cell(&parsed(&text, 0), 1, 2, "Last")]);
        assert_eq!(
            texts(&parsed(&edited, 0), 1),
            ["Ada", "", "Last"],
            "{row:?}"
        );
    }
    let wider = apply(SOURCE, &add_table_column(&parsed(SOURCE, 0)));
    assert_eq!(parsed(&wider, 0).align.len(), 4);
    assert_eq!(texts(&parsed(&wider, 0), 2), ["Lin", "a\\|b", "12", ""]);
}

#[test]
fn adds_rows_while_retaining_crlf_and_all_existing_bytes() {
    let text = SOURCE.replace('\n', "\r\n");
    let result = apply(&text, &[add_table_row(&parsed(&text, 0))]);
    assert!(result.starts_with(&format!("{text}\r\n")));
    assert_eq!(parsed(&result, 0).rows.len(), 4);
}

#[test]
fn only_decorates_real_top_level_tables_and_preserves_markdown_on_open() {
    let doc = format!("# Intro\n\n{SOURCE}\n\n```md\n{SOURCE}\n```\n\n> A | B\n> -- | --\n> x | y");
    let tree = parse(&doc);
    let models = table_models(&doc, &tree);
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].source, SOURCE);
    assert_eq!(models[0].from, doc.find(SOURCE).unwrap());
}
