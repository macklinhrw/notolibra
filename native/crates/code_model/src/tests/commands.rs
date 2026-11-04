//! The commands with no TypeScript original: [`crate::commands`],
//! [`crate::expand`], subword movement, bracket jumps, paste re-indenting
//! and Python's dedenting clauses.

use ropey::Rope;

use super::{cursor, mark, range, show};
use crate::movement::{subword_left, subword_right, word_right};
use crate::*;

const FOUR: IndentConfig = IndentConfig { tabs: false, size: 4 };
const TABS: IndentConfig = IndentConfig { tabs: true, size: 4 };

/// Text with any number of `|` cursors and `[` `]` selections, in order.
fn marks(source: &str) -> (String, Vec<Selection>) {
    let mut text = String::new();
    let mut selections = Vec::new();
    let mut open = None;
    for c in source.chars() {
        match c {
            '|' => selections.push(cursor(text.len())),
            '[' => open = Some(text.len()),
            ']' => selections.push(range(open.take().unwrap(), text.len())),
            _ => text.push(c),
        }
    }
    (text, selections)
}

/// Text after `edits`, with every selection marked as [`marks`] reads them.
fn show_all(text: &str, edits: &[Edit], selections: &[Selection]) -> String {
    let mut out = apply_edits(text, edits);
    let mut at: Vec<(usize, char)> = Vec::new();
    for s in selections {
        if s.is_empty() {
            at.push((s.head, '|'));
        } else {
            at.extend([(s.start(), '['), (s.end(), ']')]);
        }
    }
    at.sort_by(|a, b| b.cmp(a));
    for (offset, c) in at {
        out.insert(offset, c);
    }
    out
}

/// Run a plan command on marked text and show the result.
fn run(source: &str, command: impl Fn(&str, &[Selection]) -> Option<Plan>) -> Option<String> {
    let (text, selections) = marks(source);
    command(&text, &selections).map(|plan| show_all(&text, &plan.edits, &plan.selections))
}

fn some(text: &str) -> Option<String> {
    Some(text.to_string())
}

mod join {
    use super::*;

    fn join(source: &str) -> Option<String> {
        run(source, join_lines)
    }

    #[test]
    fn joins_a_cursor_line_with_the_next_through_one_space() {
        assert_eq!(join("foo|\n    bar"), some("foo| bar"));
        assert_eq!(join("x = 1;   |\n    y"), some("x = 1;| y"));
        assert_eq!(join("f|oo\nbar\nbaz"), some("foo| bar\nbaz"));
    }

    #[test]
    fn adds_no_space_before_an_empty_line_or_a_closer_or_after_an_opener() {
        assert_eq!(join("foo  |\n\n  bar"), some("foo|\n  bar"));
        assert_eq!(join("f(|\n  x,\n  y\n)"), some("f(|x,\n  y\n)"));
        assert_eq!(join("[f(\n  x\n  , y\n)]"), some("[f(x, y)]"));
        assert_eq!(join("a|\n  .b()"), some("a|.b()"));
        assert_eq!(join("   |\n  b"), some("|b"));
    }

    #[test]
    fn joins_a_selections_rows_and_keeps_it_selected() {
        assert_eq!(join("[a\n  b\n  c]\nd"), some("[a b c]\nd"));
        assert_eq!(join("x[a\n   \nb]"), some("x[a b]"));
        assert_eq!(join("[ab]\ncd"), some("[ab] cd"));
    }

    #[test]
    fn handles_several_cursors_separately_or_merged() {
        assert_eq!(join("a|\nb\nc|\nd"), some("a| b\nc| d"));
        assert_eq!(join("a|\nb|\nc"), some("a| b| c"));
    }

    #[test]
    fn does_nothing_on_the_last_line_or_an_empty_text() {
        assert_eq!(join("a\nb|"), None);
        assert_eq!(join("|"), None);
        assert_eq!(join("a|\nb|"), some("a| b|"));
    }

    #[test]
    fn works_in_bytes_and_on_a_rope() {
        assert_eq!(join("héllo|\n  wörld\n日本"), some("héllo| wörld\n日本"));
        let (text, selections) = marks("日本|\n  語\n[é\n  ü]");
        let rope = Rope::from_str(&text);
        assert_eq!(join_lines(&rope, &selections), join_lines(text.as_str(), &selections));
        assert_eq!(join("日本|\n  語\n[é\n  ü]"), some("日本| 語\n[é ü]"));
    }
}

mod transposing {
    use super::*;

    fn swap(source: &str) -> Option<String> {
        run(source, transpose)
    }

    #[test]
    fn swaps_around_the_cursor_and_steps_right() {
        assert_eq!(swap("ab|c"), some("acb|"));
        assert_eq!(swap("ab|cd|ef"), some("acb|ed|f"));
    }

    #[test]
    fn swaps_the_two_before_the_cursor_at_a_line_end() {
        assert_eq!(swap("abc|\nx"), some("acb|\nx"));
        assert_eq!(swap("a|\nx"), None);
    }

    #[test]
    fn leaves_line_starts_empty_lines_and_selections_alone() {
        assert_eq!(swap("a\n|bc"), None);
        assert_eq!(swap("a\n|\nb"), None);
        assert_eq!(swap("|"), None);
        assert_eq!(swap("[ab]c"), None);
        assert_eq!(swap("[ab]c|d"), some("[ab]dc|"));
    }

    #[test]
    fn swaps_whole_characters() {
        assert_eq!(swap("é|ü"), some("üé|"));
        assert_eq!(swap("x日本|"), some("x本日|"));
    }

    #[test]
    fn drops_a_swap_that_overlaps_an_earlier_one() {
        let (text, selections) = marks("a|b|c");
        let plan = transpose(text.as_str(), &selections).unwrap();
        assert_eq!(apply_edits(&text, &plan.edits), "bac");
        assert_eq!(plan.selections, [cursor(2), cursor(2)]);
    }
}

mod deleting {
    use super::*;

    fn to_start(source: &str) -> String {
        let (text, selections) = marks(source);
        let plan = delete_to_line_start(text.as_str(), &selections);
        show_all(&text, &plan.edits, &plan.selections)
    }

    fn to_end(source: &str) -> String {
        let (text, selections) = marks(source);
        let plan = delete_to_line_end(text.as_str(), &selections);
        show_all(&text, &plan.edits, &plan.selections)
    }

    #[test]
    fn deletes_back_to_the_indentation_then_to_column_0_then_the_line_break() {
        assert_eq!(to_start("    foo|bar"), "    |bar");
        assert_eq!(to_start("    |foo"), "|foo");
        assert_eq!(to_start("  |  foo"), "|  foo");
        assert_eq!(to_start("a\n|b"), "a|b");
        assert_eq!(to_start("|ab"), "|ab");
        assert_eq!(to_start("|"), "|");
    }

    #[test]
    fn deletes_selections_and_merges_overlapping_deletions() {
        assert_eq!(to_start("a[bc]d"), "a|d");
        assert_eq!(to_start("  ab|\n  cd|"), "  |\n  |");
        assert_eq!(to_start("ab|c|"), "|");
        assert_eq!(to_start("  héllo|\n日本|"), "  |\n|");
    }

    #[test]
    fn deletes_to_the_line_end_or_the_line_break() {
        assert_eq!(to_end("ab|cd\nef"), "ab|\nef");
        assert_eq!(to_end("ab|\nef"), "ab|ef");
        assert_eq!(to_end("ab|"), "ab|");
        assert_eq!(to_end("a|b\nc|d"), "a|\nc|");
        assert_eq!(to_end("x|日本\ny"), "x|\ny");
        assert_eq!(to_end("a[b\nc]d"), "a|d");
        assert_eq!(to_end("|"), "|");
    }

    #[test]
    fn delete_the_same_on_a_rope() {
        let (text, selections) = marks("  é|ü\n日|本\n|x");
        let rope = Rope::from_str(&text);
        assert_eq!(delete_to_line_start(&rope, &selections), delete_to_line_start(text.as_str(), &selections));
        assert_eq!(delete_to_line_end(&rope, &selections), delete_to_line_end(text.as_str(), &selections));
    }
}

mod subwords {
    use super::*;

    fn stops(text: &str, step: fn(&str, usize) -> usize, from: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut at = from;
        loop {
            let next = step(text, at);
            if next == at {
                return out;
            }
            out.push(next);
            at = next;
        }
    }

    fn right(text: &str, at: usize) -> usize {
        subword_right(text, at)
    }

    fn left(text: &str, at: usize) -> usize {
        subword_left(text, at)
    }

    #[test]
    fn stops_at_camel_case_humps_and_capital_runs() {
        assert_eq!(stops("fooBarBaz", right, 0), [3, 6, 9]);
        assert_eq!(stops("fooBarBaz", left, 9), [6, 3, 0]);
        assert_eq!(stops("parseHTMLString", right, 0), [5, 9, 15]);
        assert_eq!(stops("parseHTMLString", left, 15), [9, 5, 0]);
        assert_eq!(stops("HTMLParser", right, 0), [4, 10]);
        assert_eq!(stops("HTMLParser", left, 10), [4, 0]);
    }

    #[test]
    fn stops_at_underscores_and_between_digits_and_letters() {
        assert_eq!(stops("foo_bar", right, 0), [3, 7]);
        assert_eq!(stops("foo_bar", left, 7), [4, 0]);
        assert_eq!(stops("abc123def", right, 0), [3, 6, 9]);
        assert_eq!(stops("abc123def", left, 9), [6, 3, 0]);
        assert_eq!(stops("MAX_SIZE", right, 0), [3, 8]);
    }

    #[test]
    fn otherwise_moves_like_word_movement() {
        assert_eq!(right("foo  += bar", 3), 7);
        assert_eq!(left("foo  += bar", 8), 5);
        assert_eq!(right("ab\ncd", 2), 3);
        assert_eq!(left("ab\ncd", 3), 2);
        assert_eq!(right("", 0), 0);
        assert_eq!(left("", 0), 0);
        let text = "héllo wörld";
        for at in [0, 1, 3, 6] {
            assert_eq!(right(text, at), word_right(text, at), "at {at}");
        }
    }
}

mod bracket_jumps {
    use super::*;

    #[test]
    fn finds_the_innermost_pair_around_the_cursor() {
        let text = "f(a, [b], c)";
        assert_eq!(enclosing_pair(text, 7, "javascript"), Some((5, 7)));
        assert_eq!(enclosing_pair(text, 6, "javascript"), Some((5, 7)));
        assert_eq!(enclosing_pair(text, 9, "javascript"), Some((1, 11)));
        assert_eq!(enclosing_pair(text, 1, "javascript"), None);
        assert_eq!(enclosing_pair(text, 12, "javascript"), None);
        assert_eq!(enclosing_pair("f(\"(\", x)", 7, "javascript"), Some((1, 8)));
        assert_eq!(enclosing_pair("", 0, "rust"), None);
    }

    #[test]
    fn jumps_between_partners_and_to_the_enclosing_closer() {
        let text = "if (a) { b }";
        assert_eq!(jump_to_bracket(text, 9, "javascript"), Some(11));
        assert_eq!(jump_to_bracket(text, 11, "javascript"), Some(7));
        assert_eq!(jump_to_bracket(text, 7, "javascript"), Some(11));
        assert_eq!(jump_to_bracket(text, 4, "javascript"), Some(5));
        assert_eq!(jump_to_bracket("{}", 1, "javascript"), Some(0));
        assert_eq!(jump_to_bracket("abc", 1, "javascript"), None);
        assert_eq!(jump_to_bracket("é(ü)", 3, "rust"), Some(5));
    }
}

mod expanding {
    use super::*;

    /// Every selection Expand Selection goes through from `start`.
    fn steps(text: &str, start: Selection, language: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut at = start;
        while let Some(next) = expand_selection(text, at, language) {
            out.push(text[next.start()..next.end()].to_string());
            at = next;
        }
        out
    }

    #[test]
    fn grows_through_word_string_brackets_line_and_text() {
        let text = "let x = foo(\"hello world\", [a, b]);\nnext";
        assert_eq!(
            steps(text, cursor(15), "javascript"),
            [
                "hello",
                "hello world",
                "\"hello world\"",
                "\"hello world\", [a, b]",
                "(\"hello world\", [a, b])",
                "let x = foo(\"hello world\", [a, b]);",
                text,
            ]
        );
        assert_eq!(steps(text, cursor(31), "javascript")[..3], ["b", "a, b", "[a, b]"]);
    }

    #[test]
    fn trims_whitespace_inside_brackets_first() {
        let text = "fn f() {\n    body();\n}\n";
        assert_eq!(
            steps(text, cursor(14), "rust"),
            [
                "body",
                "body();",
                "    body();",
                "\n    body();\n",
                "{\n    body();\n}",
                "fn f() {\n    body();\n}",
                text
            ]
        );
    }

    #[test]
    fn keeps_direction_and_ignores_quotes_in_comments() {
        let text = "x // \"a b\"";
        assert_eq!(expand_selection(text, cursor(6), "javascript"), Some(range(6, 7)));
        assert_eq!(expand_selection(text, range(6, 7), "javascript"), Some(range(0, 10)));
        let text = "f(ab)";
        assert_eq!(expand_selection(text, range(4, 2), "rust"), Some(range(5, 1)));
        // Rust's ' is a lifetime, not a quote.
        let text = "fn f<'a>(x: &'a str)";
        assert_eq!(expand_selection(text, range(9, 10), "rust"), Some(range(9, 19)));
    }

    #[test]
    fn handles_wide_characters_and_an_empty_text() {
        let text = "say(\"héllo\")";
        let s = expand_selection(text, cursor(9), "javascript").unwrap();
        assert_eq!(&text[s.start()..s.end()], "llo");
        let s = expand_selection(text, s, "javascript").unwrap();
        assert_eq!(&text[s.start()..s.end()], "héllo");
        assert_eq!(expand_selection("", cursor(0), "rust"), None);
        assert_eq!(expand_selection("ab", range(0, 2), "rust"), None);
    }
}

mod line_ends {
    use super::*;

    fn split(source: &str) -> String {
        let (text, selections) = marks(source);
        show_all(&text, &[], &select_line_ends(text.as_str(), &selections))
    }

    #[test]
    fn puts_a_cursor_at_each_rows_end() {
        assert_eq!(split("[ab\ncd\nef]"), "ab|\ncd|\nef|");
        assert_eq!(split("a[b\ncd\ne]f"), "ab|\ncd|\ne|f");
        assert_eq!(split("[ab\ncd\n]ef"), "ab|\ncd|\nef");
        assert_eq!(split("a[bc]d"), "abc|d");
    }

    #[test]
    fn keeps_cursors_and_drops_duplicates() {
        assert_eq!(split("|ab\n[cd\né]ü"), "|ab\ncd|\né|ü");
        assert_eq!(split("[ab\nc]d\n[e\nf]"), "ab|\nc|d\ne|\nf|");
        let (text, selections) = marks("[ab\ncd][\nef]");
        assert_eq!(select_line_ends(text.as_str(), &selections), [cursor(2), cursor(5), cursor(8)]);
        assert_eq!(select_line_ends("", &[cursor(0)]), [cursor(0)]);
    }
}

mod sorting_and_case {
    use super::*;

    fn sort(source: &str) -> Option<String> {
        run(source, sort_lines)
    }

    fn upper(source: &str) -> Option<String> {
        run(source, |text, s| case(text, s, true))
    }

    fn lower(source: &str) -> Option<String> {
        run(source, |text, s| case(text, s, false))
    }

    #[test]
    fn sorts_selected_rows_case_sensitively() {
        assert_eq!(sort("[c\nb\na]\nz"), some("[a\nb\nc]\nz"));
        assert_eq!(sort("[b\nB\na\nA]"), some("[A\nB\na\nb]"));
        assert_eq!(sort("[é\ne\nz]"), some("[e\nz\né]"));
        assert_eq!(sort("[b\na\n]c"), some("[a\nb\n]c"));
        assert_eq!(sort("x\n[b\na]\n[d\nc]"), some("x\n[a\nb]\n[c\nd]"));
    }

    #[test]
    fn sorts_nothing_already_sorted_or_on_one_row() {
        assert_eq!(sort("[a\nb]"), None);
        assert_eq!(sort("b|\na"), None);
        assert_eq!(sort("|"), None);
    }

    #[test]
    fn changes_the_case_of_selections_and_words_at_cursors() {
        assert_eq!(upper("[héllo] world"), some("[HÉLLO] world"));
        assert_eq!(upper("hel|lo world"), some("HEL|LO world"));
        assert_eq!(upper("a|b c|d"), some("A|B C|D"));
        assert_eq!(lower("[ABC]"), some("[abc]"));
        assert_eq!(lower("[abc]"), None);
        assert_eq!(upper("|"), None);
        assert_eq!(upper("a |, b"), None);
        assert_eq!(upper("x|y x|y"), some("X|Y X|Y"));
    }

    #[test]
    fn keeps_selections_on_text_whose_length_changes() {
        // Dotless ı (two bytes) upper-cases to I (one).
        assert_eq!(upper("[ıx] [ıı]"), some("[IX] [II]"));
        assert_eq!(lower("x [İ]"), some("x [i\u{307}]"));
    }
}

mod pasting {
    use super::*;

    #[test]
    fn indents_a_block_to_the_cursor() {
        assert_eq!(reindent_paste("if x {\n    y();\n}", "    ", FOUR, 4), "if x {\n        y();\n    }");
        assert_eq!(reindent_paste("if x {\n        y();\n    }", "  ", FOUR, 4), "if x {\n      y();\n  }");
        assert_eq!(reindent_paste("def f():\n        return 1", "    ", FOUR, 4), "def f():\n        return 1");
        assert_eq!(reindent_paste("x = 1\n    y = 2", "", FOUR, 4), "x = 1\ny = 2");
    }

    #[test]
    fn drops_the_first_lines_own_indentation() {
        assert_eq!(reindent_paste("    a\n        b\n    c", "", FOUR, 4), "a\n    b\nc");
        assert_eq!(reindent_paste("\n    x\n      y", "  ", FOUR, 4), "\n  x\n    y");
        assert_eq!(reindent_paste("  \n    x", "", FOUR, 4), "\nx");
    }

    #[test]
    fn writes_the_files_indent_style_and_empties_blank_lines() {
        assert_eq!(reindent_paste("a {\n    b\n}", "\t", TABS, 4), "a {\n\t\tb\n\t}");
        assert_eq!(reindent_paste("a {\n\tb\n}", "  ", FOUR, 4), "a {\n      b\n  }");
        assert_eq!(reindent_paste("a\n\n   \n  b", "", FOUR, 4), "a\n\n\nb");
        assert_eq!(reindent_paste("a\n  b\n", "  ", FOUR, 4), "a\n  b\n");
        assert_eq!(reindent_paste("é {\n    ü\n}", "  ", FOUR, 4), "é {\n      ü\n  }");
    }

    #[test]
    fn leaves_one_line_or_a_paste_after_text_alone() {
        assert_eq!(reindent_paste("    a", "  ", FOUR, 4), "    a");
        assert_eq!(reindent_paste("a\n    b", "x = ", FOUR, 4), "a\n    b");
        assert_eq!(reindent_paste("", "", FOUR, 4), "");
    }
}

mod python_clauses {
    use super::*;

    fn dedent(source: &str) -> Option<String> {
        dedent_with(source, FOUR)
    }

    fn dedent_with(source: &str, indent: IndentConfig) -> Option<String> {
        let row = source.line_count() - 1;
        python_dedent(source, row, indent).map(|edit| apply_edits(source, &[edit]))
    }

    #[test]
    fn lines_a_clause_up_with_its_opener() {
        assert_eq!(dedent("if a:\n    x\n    else:"), some("if a:\n    x\nelse:"));
        assert_eq!(
            dedent("if a:\n    if b:\n        y\n        else:"),
            some("if a:\n    if b:\n        y\n    else:")
        );
        assert_eq!(dedent("if a:\n    x\n\n    elif b == 1:"), some("if a:\n    x\n\nelif b == 1:"));
        assert_eq!(
            dedent("try:\n    x()\n    except ValueError as e:"),
            some("try:\n    x()\nexcept ValueError as e:")
        );
        assert_eq!(
            dedent("try:\n    a\nexcept E:\n    b\n    finally:"),
            some("try:\n    a\nexcept E:\n    b\nfinally:")
        );
        assert_eq!(dedent("async for x in y:\n    pass\n    else:"), some("async for x in y:\n    pass\nelse:"));
        assert_eq!(dedent_with("if a:\n\tx\n\telse:", TABS), some("if a:\n\tx\nelse:"));
    }

    #[test]
    fn leaves_a_clause_already_in_place() {
        assert_eq!(dedent("if a:\n    x\nelse:"), None);
        assert_eq!(dedent("if a:\n    for x in y:\n        pass\n    else:"), None);
    }

    #[test]
    fn needs_a_matching_opener_not_closed_off() {
        assert_eq!(dedent("for x in y:\n    if a:\n        pass\n    z\n    elif b:"), None);
        assert_eq!(dedent("if a:\n    pass\nx = 1\n    else:"), None);
        assert_eq!(
            dedent("while x:\n    with f:\n        g\n        else:"),
            some("while x:\n    with f:\n        g\nelse:")
        );
        assert_eq!(dedent("    else:"), None);
    }

    #[test]
    fn only_reads_whole_clauses() {
        assert_eq!(dedent("if a:\n    elsewhere:"), None);
        assert_eq!(dedent("if a:\n    x\n    else"), None);
        assert_eq!(dedent("if a:\n    x\n    exceptional:"), None);
        assert_eq!(dedent("if a:\n    x\n    else: # é"), None);
    }

    #[test]
    fn works_on_a_rope() {
        let text = "if a:\n    é\n    else:";
        let rope = Rope::from_str(text);
        assert_eq!(python_dedent(&rope, 2, FOUR), python_dedent(text, 2, FOUR));
        assert!(python_dedent(&rope, 2, FOUR).is_some());
    }
}

#[test]
fn shared_helpers_still_read_one_selection() {
    let (text, selection) = mark("ab|\ncd");
    let plan = join_lines(text.as_str(), &[selection]).unwrap();
    assert_eq!(show(&text, &plan), "ab| cd");
}
