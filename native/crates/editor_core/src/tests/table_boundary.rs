//! Port of `tests/table-boundary.test.ts` ("typing under a table (2026-10-03)").

use crate::{ChangeSpec, Config, EditorState};

const DOC: &str = "# Log\n\n| # | Problem |\n|---|---|\n| 1 | Two Sum |\n\n```python\nx = 1\n```\n";

/// The test file's `type(text, at, source)`: a typed insertion with the
/// filter installed.
fn type_at(text: &str, at: usize, source: &str) -> (String, usize) {
    let mut state = EditorState::new(
        source,
        Config {
            live: true,
            ..Config::bare()
        },
    );
    let tr = state
        .update([ChangeSpec::insert(at, text)])
        .with_cursor(at + text.len())
        .user_event("input.type");
    state.apply(tr);
    (state.text().to_string(), state.selection().main().head())
}

fn blank() -> usize {
    DOC.find("\n\n```").unwrap() + 1
}

#[test]
fn keeps_the_blank_line_that_ends_the_table_and_types_on_a_new_line() {
    let (text, caret) = type_at("1", blank(), DOC);
    assert_eq!(
        text,
        DOC.replacen("| 1 | Two Sum |\n\n```", "| 1 | Two Sum |\n\n1\n```", 1)
    );
    assert_eq!(caret, blank() + 2);
}

#[test]
fn still_adds_a_row_when_the_text_starts_with_a_pipe() {
    assert_eq!(
        type_at("|", blank(), DOC).0,
        DOC.replacen("| 1 | Two Sum |\n\n```", "| 1 | Two Sum |\n|\n```", 1)
    );
}

#[test]
fn leaves_other_blank_lines_and_lines_with_text_alone() {
    let after_heading = DOC.find("\n\n|").unwrap() + 1;
    assert_eq!(
        type_at("x", after_heading, DOC).0,
        format!("{}x{}", &DOC[..after_heading], &DOC[after_heading..])
    );
    let in_cell = DOC.find("Two Sum").unwrap();
    assert_eq!(
        type_at("x", in_cell, DOC).0,
        format!("{}x{}", &DOC[..in_cell], &DOC[in_cell..])
    );
}

#[test]
fn works_for_a_table_at_the_end_of_the_note() {
    let end = "| a | b |\n|---|---|\n| 1 | 2 |\n";
    assert_eq!(type_at("Next", end.len(), end).0, format!("{end}\nNext"));
}
