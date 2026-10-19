//! Port of `tests/markdown-pairs.test.ts` ("Markdown delimiter pairing").

use crate::pairing::apply_markdown_pair;
use crate::{ChangeSpec, Config, EditorSelection, EditorState, MarkdownPair, history};

/// `markdown({ base: markdownLanguage })` plus `generatedPairs`.
fn pairing_config() -> Config {
    Config {
        auto_pair: true,
        ..Config::bare()
    }
}

/// The test file's `editor(doc, from, to)`.
struct Editor {
    state: EditorState,
}

fn editor(doc: &str) -> Editor {
    editor_at(doc, doc.len(), doc.len())
}

fn editor_at(doc: &str, from: usize, to: usize) -> Editor {
    Editor {
        state: EditorState::new(doc, pairing_config())
            .with_selection(EditorSelection::single(from, to)),
    }
}

impl Editor {
    /// Types each character through pairing, or inserts it plainly.
    fn r#type(&mut self, text: &str) {
        for c in text.chars() {
            let c = c.to_string();
            let main = self.state.selection().main();
            let tr =
                apply_markdown_pair(&self.state, main.from, main.to, &c).unwrap_or_else(|| {
                    self.state
                        .update([ChangeSpec::replace(main.from, main.to, c.as_str())])
                        .with_cursor(main.from + c.len())
                });
            self.state.apply(tr);
        }
    }

    fn backspace(&mut self) -> bool {
        let main = self.state.selection().main();
        match apply_markdown_pair(&self.state, main.from, main.to, "Backspace") {
            Some(tr) => {
                self.state.apply(tr);
                true
            }
            None => false,
        }
    }

    fn text(&self) -> &str {
        self.state.text()
    }

    fn cursor(&self) -> usize {
        self.state.selection().main().head()
    }

    fn selection(&self) -> &str {
        let main = self.state.selection().main();
        self.state.slice(main.from, main.to)
    }
}

#[test]
fn grows_emphasis_and_code_delimiters_and_skips_generated_closers() {
    for marker in ["*", "**", "***", "_", "__", "~~", "==", "`", "``"] {
        // Two backticks alone on a line would be a fence; they pair within a line of text.
        let prefix = if marker == "``" { "say " } else { "" };
        let mut e = editor(prefix);
        e.r#type(marker);
        assert_eq!(e.text(), format!("{prefix}{marker}{marker}"), "{marker}");
        assert_eq!(e.cursor(), prefix.len() + marker.len(), "{marker}");
        e.r#type("words");
        e.r#type(marker);
        assert_eq!(
            e.text(),
            format!("{prefix}{marker}words{marker}"),
            "{marker}"
        );
        assert_eq!(e.cursor(), e.text().len(), "{marker}");
    }
}

#[test]
fn wraps_selected_text_and_preserves_selection_for_a_second_star() {
    let mut e = editor_at("hello world", 6, 11);
    e.r#type("*");
    assert_eq!(e.text(), "hello *world*");
    assert_eq!(e.selection(), "world");
    e.r#type("*");
    assert_eq!(e.text(), "hello **world**");
    assert_eq!(e.selection(), "world");
}

#[test]
fn wraps_a_selection_with_two_equals_while_retaining_the_selected_text() {
    let mut e = editor_at("hello world", 6, 11);
    e.r#type("=");
    assert_eq!(e.text(), "hello =world=");
    assert_eq!(e.selection(), "world");
    e.r#type("=");
    assert_eq!(e.text(), "hello ==world==");
    assert_eq!(e.selection(), "world");
}

#[test]
fn leaves_single_equals_escaped_equals_and_code_literal() {
    let mut single = editor("");
    single.r#type("=");
    assert_eq!(single.text(), "=");
    let mut equation = editor("x ");
    equation.r#type("= y");
    assert_eq!(equation.text(), "x = y");
    let mut code = editor_at("`word`", 1, 5);
    code.r#type("==");
    assert_eq!(code.text(), "`==`");
    let mut escaped = editor("\\");
    escaped.r#type("==");
    assert_eq!(escaped.text(), "\\==");
}

#[test]
fn removes_empty_pairs_in_one_backspace() {
    for marker in ["*", "**", "***", "_", "__", "~~", "==", "`", "```"] {
        let mut e = editor("");
        e.r#type(marker);
        assert!(e.backspace(), "{marker}");
        assert_eq!(e.text(), "", "{marker}");
    }
}

#[test]
fn preserves_star_bullets_and_literal_markers_in_words_escapes_code_and_metadata() {
    let mut bullet = editor("");
    bullet.r#type("* item");
    assert_eq!(bullet.text(), "* item");
    let mut nested = editor("  ");
    nested.r#type("* item");
    assert_eq!(nested.text(), "  * item");
    for (doc, position, typed, result) in [
        ("file", 4, "_name", "file_name"),
        ("2", 1, "*3", "2*3"),
        ("\\", 1, "*", "\\*"),
        ("`code`", 3, "*", "`co*de`"),
        ("```\ncode\n```", 6, "**", "```\nco**de\n```"),
        (
            "---\ntitle: value\n---\n",
            11,
            "*",
            "---\ntitle: *value\n---\n",
        ),
    ] {
        let mut e = editor_at(doc, position, position);
        e.r#type(typed);
        assert_eq!(e.text(), result, "{doc:?}");
    }
}

#[test]
fn leaves_pasted_text_alone_and_creates_a_fenced_block_on_enter() {
    let mut e = editor("");
    e.r#type("```\n");
    assert_eq!(e.text(), "```\n\n```");
    assert_eq!(e.cursor(), 4);
    let state = EditorState::new("", pairing_config());
    assert!(apply_markdown_pair(&state, 0, 0, "**pasted**").is_none());
}

#[test]
fn closes_a_fence_typed_on_its_own_line_on_the_next_line_so_the_markdown_below_stays_out_of_it() {
    // ```|``` on one line is a six-backtick fence that never closes: the table below became code.
    let table = "\n| a | b |\n|---|---|\n| 1 | 2 |";
    let mut e = editor_at(table, 0, 0);
    e.r#type("```");
    assert_eq!(e.text(), format!("```\n```{table}"));
    assert_eq!(e.cursor(), 3);
    e.r#type("js\nx = 1");
    assert_eq!(e.text(), format!("```js\nx = 1\n```{table}"));
    let mut indented = editor("  ");
    indented.r#type("```");
    assert_eq!(indented.text(), "  ```\n  ```");
    let mut removed = editor_at(table, 0, 0);
    removed.r#type("```");
    assert!(removed.backspace());
    assert_eq!(removed.text(), table);
    // Two backticks on their own line stay two: four would open a fence over everything below.
    let mut two = editor_at(table, 0, 0);
    two.r#type("``");
    assert_eq!(two.text(), format!("``{table}"));
    assert_eq!(two.cursor(), 2);
    two.r#type("`");
    assert_eq!(two.text(), format!("```\n```{table}"));
    assert_eq!(two.cursor(), 3);
    // Inside a code block, three backticks on a line close it, unpaired.
    let mut closing = editor_at("```\ncode\n", 9, 9);
    closing.r#type("```");
    assert_eq!(closing.text(), "```\ncode\n```");
    // A fourth backtick lengthens both fences, so they still match.
    let mut longer = editor_at(table, 0, 0);
    longer.r#type("````");
    assert_eq!(longer.text(), format!("````\n````{table}"));
    assert_eq!(longer.cursor(), 4);
    longer.r#type("md\ntext");
    assert_eq!(longer.text(), format!("````md\ntext\n````{table}"));
    let mut longer_removed = editor_at(table, 0, 0);
    longer_removed.r#type("````");
    assert!(longer_removed.backspace());
    assert_eq!(longer_removed.text(), table);
    // Within a sentence, three backticks are still an inline code span.
    let mut inline = editor("say ");
    inline.r#type("```");
    assert_eq!(inline.text(), "say ``````");
}

#[test]
fn restores_generated_pairs_through_undo_redo() {
    let mut state = EditorState::new(
        "",
        Config {
            auto_pair: true,
            history: true,
            ..Config::bare()
        },
    );
    for c in ["*", "*"] {
        let main = state.selection().main();
        let tr = apply_markdown_pair(&state, main.from, main.to, c).expect("pairs");
        state.apply(tr);
    }
    assert!(state.run(history::undo));
    assert_eq!(state.text(), "**");
    assert!(state.run(history::redo));
    assert_eq!(state.text(), "****");
    assert_eq!(state.generated_pairs(), [MarkdownPair::new(0, 2, "**")]);
}

#[test]
fn does_not_pair_in_read_only_documents() {
    let state = EditorState::new(
        "",
        Config {
            read_only: true,
            ..pairing_config()
        },
    );
    assert!(apply_markdown_pair(&state, 0, 0, "*").is_none());
}
