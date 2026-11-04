//! `tests/code-editor.test.ts`, describe block by describe block (without
//! `find`), plus byte-offset cases for text wider than ASCII.

use std::collections::HashMap;

use ropey::Rope;

use super::{cursor, mark, range, show};
use crate::*;

const PY: IndentConfig = IndentConfig { tabs: false, size: 4 };
const TWO: IndentConfig = IndentConfig { tabs: false, size: 2 };
const TABS: IndentConfig = IndentConfig { tabs: true, size: 4 };

fn expand(source: &str) -> Snippet {
    expand_snippet(source, &SnippetOptions::default())
}

mod snippets {
    use super::*;

    #[test]
    fn fills_in_defaults_and_visits_tabstops_in_order() {
        let s = expand("for ${1:item} in ${2:items}:\n\t$0");
        assert_eq!(s.text, "for item in items:\n\t");
        let stops: Vec<(usize, &str)> = s.stops.iter().map(|x| (x.index, &s.text[x.start..x.end])).collect();
        assert_eq!(stops, [(1, "item"), (2, "items"), (0, "")]);
        assert_eq!(s.stops.last().unwrap().start, s.text.len());
    }

    #[test]
    fn handles_bare_tabstops_choices_escapes_and_nesting() {
        let starts: Vec<usize> = expand("f($1, $2)").stops.iter().map(|x| x.start).collect();
        assert_eq!(starts, [2, 4, 5]);
        assert_eq!(expand("${1|alpha,beta|}!").text, "alpha!");
        assert_eq!(expand("cost \\$5 \\} \\\\").text, "cost $5 } \\");
        let nested = expand("${1:foo ${2:bar}} baz");
        assert_eq!(nested.text, "foo bar baz");
        assert_eq!(nested.stops[0], SnippetStop { index: 1, start: 0, end: 7 });
        assert_eq!(nested.stops[1], SnippetStop { index: 2, start: 4, end: 7 });
    }

    #[test]
    fn ends_at_the_text_end_without_0_keeps_literal_dollars_and_indents_lines() {
        let last = *expand("a$1b").stops.last().unwrap();
        assert_eq!((last.index, last.start), (0, 2));
        assert_eq!(expand("price: $ and $-").text, "price: $ and $-");
        let options = SnippetOptions { indent: "  ".into(), unit: "    ".into(), ..SnippetOptions::default() };
        assert_eq!(expand_snippet("if x:\n\tpass$0", &options).text, "if x:\n      pass");
    }

    #[test]
    fn uses_variables_and_prefers_the_occurrence_with_text() {
        let options = SnippetOptions {
            variables: HashMap::from([("NAME".to_string(), "n".to_string())]),
            ..SnippetOptions::default()
        };
        assert_eq!(expand_snippet("${NAME}-$NAME-${MISSING:x}", &options).text, "n-n-x");
        let s = expand("$1 and ${1:text}");
        assert_eq!(s.text, " and text");
        assert_eq!((s.stops[0].start, s.stops[0].end), (5, 9));
    }

    #[test]
    fn counts_stops_in_bytes() {
        let s = expand("é${1:ü}→$0");
        assert_eq!(s.text, "éü→");
        assert_eq!((s.stops[0].start, s.stops[0].end), (2, 4));
        assert_eq!(s.stops[1].start, 7);
        assert_eq!(expand("${1|ä,b|}").text, "ä");
    }
}

mod completion_filter {
    use super::*;

    struct Item {
        label: String,
        sort_text: String,
    }

    impl Rankable for Item {
        fn label(&self) -> &str {
            &self.label
        }
        fn filter_text(&self) -> &str {
            &self.label
        }
        fn sort_text(&self) -> &str {
            &self.sort_text
        }
    }

    fn item(label: &str) -> Item {
        Item { label: label.into(), sort_text: label.into() }
    }

    fn sorted(label: &str, sort_text: &str) -> Item {
        Item { label: label.into(), sort_text: sort_text.into() }
    }

    fn labels(items: Vec<&Item>) -> Vec<&str> {
        items.into_iter().map(|i| i.label.as_str()).collect()
    }

    #[test]
    fn ranks_prefix_over_word_starts_over_substrings_over_subsequences() {
        let items: Vec<Item> = ["account", "getCount", "count", "c_o_u_n_t"].map(item).into();
        assert_eq!(labels(rank_completions(&items, "cou")), ["count", "getCount", "c_o_u_n_t", "account"]);
        let items: Vec<Item> = ["getCount", "get_count", "gcd", "forget"].map(item).into();
        assert_eq!(labels(rank_completions(&items, "gc")), ["gcd", "getCount", "get_count"]);
        let items: Vec<Item> = ["counter", "cnt", "hello"].map(item).into();
        assert_eq!(labels(rank_completions(&items, "cnt")), ["cnt", "counter"]);
    }

    #[test]
    fn prefers_exact_case_and_breaks_ties_by_sort_text() {
        assert!(fuzzy_score("Foo", "Foobar").unwrap() > fuzzy_score("Foo", "foobar").unwrap());
        let items = [sorted("zeta", "2"), sorted("alpha", "1"), sorted("beta", "1.5")];
        assert_eq!(labels(rank_completions(&items, "")), ["alpha", "beta", "zeta"]);
        assert_eq!(fuzzy_score("xyz", "abc"), None);
    }

    #[test]
    fn collects_words_from_a_document_without_the_one_being_typed() {
        let mut words = word_candidates("total = total + count\ncou", "cou", 25);
        words.sort();
        assert_eq!(words, ["count", "total"]);
    }

    #[test]
    fn scores_in_utf16_units_and_skips_words_by_byte_offset() {
        // "é" is one UTF-16 unit, so the slack is (5 - 1) * 0.5.
        assert_eq!(fuzzy_score("é", "éclat"), Some(998.0));
        // A substring at UTF-16 index 2 (byte 3).
        assert_eq!(fuzzy_score("la", "éclat"), Some(500.0 - 2.0 - 1.5));
        // "é = abc" puts `abc` at bytes 5..8.
        assert_eq!(word_candidates("é = abc\nabc_d", "", 8), ["abc_d"]);
    }
}

mod auto_closing_pairs {
    use super::*;

    fn apply(before: &str, after: &str, c: &TypedChange) -> String {
        if c.skip {
            let next = after.chars().next().unwrap();
            return format!("{before}{next}|{}", &after[next.len_utf8()..]);
        }
        let text = format!("{}{}{}", &before[..before.len() - c.delete_before], c.text, &after[c.delete_after..]);
        let at = before.len() - c.delete_before + c.cursor;
        format!("{}|{}", &text[..at], &text[at..])
    }

    fn type_in(source: &str, c: char, language: &str) -> Option<String> {
        let mut parts = source.splitn(2, '|');
        let before = parts.next().unwrap();
        let after = parts.next().unwrap_or("");
        let ctx = TypingContext { language, before, selected: "", after };
        typed_change(&ctx, c).map(|change| apply(before, after, &change))
    }

    fn py(source: &str, c: char) -> Option<String> {
        type_in(source, c, "python")
    }

    fn some(text: &str) -> Option<String> {
        Some(text.to_string())
    }

    #[test]
    fn closes_brackets_before_whitespace_closers_and_the_end_of_the_line() {
        assert_eq!(py("foo|", '('), some("foo(|)"));
        assert_eq!(py("x = |", '['), some("x = [|]"));
        assert_eq!(py("f(|)", '{'), some("f({|})"));
        assert_eq!(py("|abc", '('), None);
    }

    #[test]
    fn types_over_a_closer_that_is_open_not_one_that_is_stray() {
        assert_eq!(py("f(a|)", ')'), some("f(a)|"));
        assert_eq!(py("a|)", ')'), None);
        assert_eq!(py("f(\n  a,\n  b|)", ')'), some("f(\n  a,\n  b)|"));
    }

    #[test]
    fn closes_quotes_except_after_a_word_inside_a_string_or_before_a_word() {
        assert_eq!(py("x = |", '"'), some("x = \"|\""));
        assert_eq!(py("don|", '\''), None);
        assert_eq!(py("f\"|", '"'), None);
        assert_eq!(py("x = f|", '"'), some("x = f\"|\""));
        assert_eq!(py("\"abc|", '"'), None);
        assert_eq!(py("\"abc|\"", '"'), some("\"abc\"|"));
        assert_eq!(py("|word", '"'), None);
        assert_eq!(type_in("|", '`', "plaintext"), None);
        assert_eq!(type_in("x = |", '`', "javascript"), some("x = `|`"));
        assert_eq!(type_in("<", '\'', "rust"), None);
    }

    #[test]
    fn handles_python_triple_quotes() {
        assert_eq!(py("\"\"|", '"'), some("\"\"\"|\"\"\""));
        assert_eq!(py("\"\"\"abc|\"\"\"", '"'), some("\"\"\"abc\"|\"\""));
        assert_eq!(type_in("\"\"|", '"', "javascript"), None);
    }

    #[test]
    fn wraps_a_selection() {
        let change =
            typed_change(&TypingContext { language: "python", before: "x = ", selected: "abc", after: "" }, '(').unwrap();
        assert_eq!((change.text.as_str(), change.select, change.cursor), ("(abc)", Some(1), 4));
        assert_eq!(typed_change(&TypingContext { language: "python", before: "", selected: "abc", after: "" }, 'x'), None);
        let quoted =
            typed_change(&TypingContext { language: "python", before: "", selected: "abc", after: "" }, '"').unwrap();
        assert_eq!(quoted.text, "\"abc\"");
    }

    #[test]
    fn knows_an_empty_pair_for_backspace() {
        assert!(inside_empty_pair("python", "f(", ")"));
        assert!(inside_empty_pair("python", "x = \"", "\""));
        assert!(!inside_empty_pair("python", "f(a", ")"));
        assert!(!inside_empty_pair("plaintext", "'", "'"));
        assert!(!inside_empty_pair("python", "(", "]"));
    }

    #[test]
    fn puts_a_typed_closer_at_its_opener_indentation() {
        let before = "def f():\n    x = {\n        1,\n        ";
        assert_eq!(closer_indent(before, '}', "python").as_deref(), Some("    "));
        assert_eq!(closer_indent("if (a) {\n    b();\n    ", '}', "c").as_deref(), Some(""));
        assert_eq!(closer_indent("x = {1, ", '}', "python"), None);
        assert_eq!(closer_indent("{\n  ", ')', "c"), None);
        let ctx = TypingContext { language: "c", before: "void f() {\n    a();\n    ", selected: "", after: "" };
        let change = typed_change(&ctx, '}').unwrap();
        assert_eq!((change.delete_before, change.text.as_str()), (4, "}"));
    }

    #[test]
    fn reads_whole_characters_next_to_the_cursor() {
        // After a non-ASCII letter: not `\w`, so the quote pairs, as in JavaScript.
        assert_eq!(py("é|", '"'), some("é\"|\""));
        assert_eq!(py("x = |é", '('), None);
        assert_eq!(py("f(é|)", ')'), some("f(é)|"));
        let wrapped =
            typed_change(&TypingContext { language: "python", before: "", selected: "日本", after: "" }, '[').unwrap();
        assert_eq!((wrapped.text.as_str(), wrapped.cursor, wrapped.select), ("[日本]", 7, Some(1)));
        assert!(inside_empty_pair("python", "é(", ")"));
    }
}

mod enter_and_indentation {
    use super::*;

    fn enter_in(before: &str, after: &str, language: &str, indent: IndentConfig) -> EnterText {
        let indent_after = if language == "python" { crate::language("python").indent_after_regex() } else { None };
        enter_text(&EnterContext { language, before, after, indent, indent_after })
    }

    fn enter(before: &str) -> String {
        enter_in(before, "", "python", PY).text
    }

    #[test]
    fn keeps_indentation_and_adds_a_level_after_an_opener_or_a_python_colon() {
        assert_eq!(enter("    x = 1"), "\n    ");
        assert_eq!(enter("def f():"), "\n    ");
        assert_eq!(enter("    if x:  # note"), "\n        ");
        assert_eq!(enter_in("x = [", "", "python", PY).text, "\n    ");
        assert_eq!(enter_in("function f() {", "", "javascript", TWO).text, "\n  ");
        assert_eq!(enter_in("func f() {", "", "go", TABS).text, "\n\t");
    }

    #[test]
    fn does_not_indent_a_colon_inside_brackets_and_outdents_after_return() {
        assert_eq!(enter("d = {1:"), "\n");
        assert_eq!(enter("x = foo(a[1:"), "\n");
        assert_eq!(enter("        return x"), "\n    ");
        assert_eq!(enter_in("return x", "y", "python", PY).text, "\n");
    }

    #[test]
    fn splits_a_bracket_pair_onto_three_lines() {
        let r = enter_in("  if (x) {", "}", "javascript", TWO);
        assert_eq!(r.text, "\n    \n  ");
        assert_eq!(r.cursor, 5);
        assert_eq!(enter_in("f(", ")", "python", PY).text, "\n    \n");
    }

    #[test]
    fn splits_the_line_when_enter_is_inside_its_indentation() {
        assert_eq!(enter_in("  ", "x = 1", "python", PY).text, "\n  ");
    }

    #[test]
    fn computes_backspace_over_indentation() {
        assert_eq!(backspace_indent("        ", PY), 4);
        assert_eq!(backspace_indent("      ", PY), 2);
        assert_eq!(backspace_indent(" ", PY), 1);
        assert_eq!(backspace_indent("    x", PY), 0);
        assert_eq!(backspace_indent("\t", TABS), 0);
        assert_eq!(backspace_indent("", PY), 0);
    }

    #[test]
    fn inserts_up_to_the_next_tab_stop_or_a_tab() {
        assert_eq!(tab_text(PY, 0), "    ");
        assert_eq!(tab_text(PY, 3), " ");
        assert_eq!(tab_text(PY, 5), "   ");
        assert_eq!(tab_text(TABS, 5), "\t");
    }

    #[test]
    fn indents_and_outdents_selected_lines() {
        let (text, selection) = mark("a\n[b\n\nc]\nd");
        assert_eq!(show(&text, &indent_lines(text.as_str(), &[selection], PY)), "a\n[    b\n\n    c]\nd");
        assert_eq!(show("a\n\tb", &indent_lines("a\n\tb", &[range(0, 4)], TABS)), "[\ta\n\t\tb]");
        let outdented = "    a\n  b\n\tc\nd";
        assert_eq!(show(outdented, &outdent_lines(outdented, &[range(0, 14)], PY)), "[a\nb\nc\nd]");
    }

    #[test]
    fn outdents_the_line_of_a_lone_cursor_and_keeps_the_cursor_on_its_text() {
        assert_eq!(show("        x", &outdent_lines("        x", &[cursor(9)], PY)), "    x|");
        assert_eq!(show("  x", &outdent_lines("  x", &[cursor(1)], PY)), "|x");
    }

    #[test]
    fn leaves_a_selection_ending_at_column_0_off_the_last_line() {
        assert_eq!(apply_edits("a\nb\nc", &indent_lines("a\nb\nc", &[range(0, 4)], PY).edits), "    a\n    b\nc");
    }

    #[test]
    fn converts_indentation_between_spaces_and_tabs() {
        let four = "a\n    b\n        c\n      d\n    \n";
        assert_eq!(apply_edits(four, &convert_indentation(four, &[], PY, TWO).edits), "a\n  b\n    c\n    d\n    \n");
        assert_eq!(apply_edits(four, &convert_indentation(four, &[], PY, TABS).edits), "a\n\tb\n\t\tc\n\t  d\n    \n");
        let tabs = "\tb\n\t\tc";
        assert_eq!(apply_edits(tabs, &convert_indentation(tabs, &[], TABS, TWO).edits), "  b\n    c");
        assert!(convert_indentation(four, &[], PY, PY).edits.is_empty());
        assert_eq!(show("    x", &convert_indentation("    x", &[cursor(5)], PY, TWO)), "  x|");
    }

    #[test]
    fn indents_the_same_on_a_rope() {
        let text = "é\nü\n\nx";
        let rope = Rope::from_str(text);
        let selection = [range(0, text.len())];
        assert_eq!(indent_lines(&rope, &selection, PY), indent_lines(text, &selection, PY));
        assert_eq!(show(text, &indent_lines(text, &selection, PY)), "[    é\n    ü\n\n    x]");
    }
}

mod line_comments {
    use super::*;

    fn toggle(source: &str, syntax: CommentSyntax<'_>) -> String {
        let (text, selection) = mark(source);
        let plan = toggle_comment(text.as_str(), &[selection], syntax).unwrap();
        show(&text, &plan)
    }

    fn line(token: &str) -> CommentSyntax<'_> {
        CommentSyntax { line_comment: Some(token), block_comment: None }
    }

    const BLOCK: CommentSyntax<'static> = CommentSyntax { line_comment: None, block_comment: Some(("/*", "*/")) };

    #[test]
    fn comments_at_the_shallowest_indent_and_skips_blank_lines() {
        assert_eq!(toggle("[    a\n\n      b]", line("#")), "[    # a\n\n    #   b]");
    }

    #[test]
    fn comments_everything_when_any_line_is_uncommented_and_uncomments_when_all_are() {
        assert_eq!(toggle("[# a\nb]", line("#")), "[# # a\n# b]");
        assert_eq!(toggle("[# a\n  #b]", line("#")), "[a\n  b]");
        assert_eq!(toggle("x|", line("//")), "// x|");
        assert_eq!(toggle("// x|", line("//")), "x|");
    }

    #[test]
    fn keeps_the_cursor_on_its_text() {
        assert_eq!(toggle("    ab|c", line("#")), "    # ab|c");
    }

    #[test]
    fn wraps_lines_in_block_comments_when_there_is_no_line_comment() {
        assert_eq!(toggle("a: b;|", BLOCK), "/* a: b; */|");
        assert_eq!(toggle("  /* a */|", BLOCK), "  a|");
        assert_eq!(toggle_comment("x", &[cursor(0)], CommentSyntax::default()), None);
    }

    #[test]
    fn does_not_touch_the_last_line_of_a_selection_ending_at_column_0() {
        let plan = toggle_comment("a\nb\nc", &[range(0, 4)], line("#")).unwrap();
        assert_eq!(apply_edits("a\nb\nc", &plan.edits), "# a\n# b\nc");
    }

    #[test]
    fn works_in_bytes_and_from_a_language() {
        assert_eq!(toggle("  é|ü", CommentSyntax::from(crate::language("rust"))), "  // é|ü");
        assert_eq!(toggle("[  // é\n  // ü]", line("//")), "[  é\n  ü]");
        assert_eq!(toggle("<!-- é -->|", CommentSyntax::from(crate::language("html"))), "é|");
        // A no-break space before the token: the edit stays on character boundaries.
        let plan = toggle_comment("\u{a0}#x", &[cursor(0)], line("#")).unwrap();
        assert_eq!(apply_edits("\u{a0}#x", &plan.edits), "#x");
    }
}

mod line_operations {
    use super::*;

    const LINES: &str = "one\ntwo\nthree\nfour";

    #[test]
    fn moves_lines_up_and_down_carrying_the_selection() {
        assert_eq!(show(LINES, &move_lines(LINES, &[cursor(5)], Direction::Down).unwrap()), "one\nthree\nt|wo\nfour");
        assert_eq!(show(LINES, &move_lines(LINES, &[cursor(5)], Direction::Up).unwrap()), "t|wo\none\nthree\nfour");
        assert_eq!(move_lines(LINES, &[cursor(0)], Direction::Up), None);
        assert_eq!(move_lines(LINES, &[cursor(LINES.len())], Direction::Down), None);
    }

    #[test]
    fn moves_a_multi_line_selection_as_one_block() {
        let plan = move_lines(LINES, &[range(4, 10)], Direction::Down).unwrap();
        assert_eq!(apply_edits(LINES, &plan.edits), "one\nfour\ntwo\nthree");
        assert_eq!(plan.selections[0], Selection { tail: 9, head: 15, goal: None });
    }

    #[test]
    fn copies_lines_up_cursor_stays_put_and_down_cursor_follows() {
        assert_eq!(show(LINES, &copy_lines(LINES, &[cursor(5)], Direction::Down)), "one\ntwo\nt|wo\nthree\nfour");
        assert_eq!(show(LINES, &copy_lines(LINES, &[cursor(5)], Direction::Up)), "one\nt|wo\ntwo\nthree\nfour");
        let plan = copy_lines(LINES, &[range(4, 10)], Direction::Down);
        assert_eq!(apply_edits(LINES, &plan.edits), "one\ntwo\nthree\ntwo\nthree\nfour");
    }

    #[test]
    fn deletes_lines() {
        assert_eq!(show(LINES, &delete_lines(LINES, &[cursor(5)])), "one\n|three\nfour");
        assert_eq!(show(LINES, &delete_lines(LINES, &[cursor(LINES.len())])), "one\ntwo\n|three");
        assert_eq!(apply_edits(LINES, &delete_lines(LINES, &[cursor(1), cursor(9)]).edits), "two\nfour");
        assert_eq!(apply_edits("only", &delete_lines("only", &[cursor(2)]).edits), "");
    }

    #[test]
    fn inserts_a_line_below_with_the_right_indent() {
        let text = "def f():\n    x = 1\n";
        let python = crate::language("python");
        let enter = |before: &str, after: &str| {
            enter_text(&EnterContext {
                language: "python",
                before,
                after,
                indent: PY,
                indent_after: python.indent_after_regex(),
            })
        };
        assert_eq!(show(text, &insert_line_below(text, &[cursor(3)], enter)), "def f():\n    |\n    x = 1\n");
        assert_eq!(show(text, &insert_line_below(text, &[cursor(12)], enter)), "def f():\n    x = 1\n    |\n");
    }

    #[test]
    fn work_the_same_on_a_rope_with_wide_characters() {
        let text = "αβ\nγδ\nε\n😀";
        let rope = Rope::from_str(text);
        let selection = [cursor(text.find('δ').unwrap())];
        for direction in [Direction::Up, Direction::Down] {
            assert_eq!(move_lines(&rope, &selection, direction), move_lines(text, &selection, direction));
            assert_eq!(copy_lines(&rope, &selection, direction), copy_lines(text, &selection, direction));
        }
        assert_eq!(show(text, &move_lines(text, &selection, Direction::Down).unwrap()), "αβ\nε\nγ|δ\n😀");
        assert_eq!(delete_lines(&rope, &selection), delete_lines(text, &selection));
        assert_eq!(show(text, &delete_lines(text, &[cursor(text.len())])), "αβ\nγδ\n|ε");
    }
}

mod format_edits {
    use super::*;

    #[test]
    fn reduces_a_whole_file_replacement_to_the_changed_lines() {
        let before = "a = 1\nb  =  2\nc = 3\nd=4\n";
        let after = "a = 1\nb = 2\nc = 3\nd = 4\n";
        let edits = minimal_edits(before, after, 10);
        assert_eq!(edits, [Edit::new(16, 24, "b = 2\n"), Edit::new(30, 34, "d = 4\n")]);
        let shifted: Vec<Edit> = edits.iter().map(|e| Edit::new(e.start - 10, e.end - 10, e.text.clone())).collect();
        assert_eq!(apply_edits(before, &shifted), after);
    }

    #[test]
    fn handles_insertions_deletions_and_no_change() {
        let round_trip = |before: &str, after: &str| apply_edits(before, &minimal_edits(before, after, 0));
        for (a, b) in [
            ("a\nb\nc", "a\nc"),
            ("a\nc", "a\nb\nc"),
            ("a\nb", "a\nb\n"),
            ("a\nb\n", "a\nb"),
            ("", "x\ny"),
            ("x\ny", ""),
            ("p\nq\nr\ns", "s\nr\nq\np"),
            ("é\nü\n", "é\nö\n"),
        ] {
            assert_eq!(round_trip(a, b), b);
        }
        assert_eq!(minimal_edits("same", "same", 0), []);
        assert_eq!(minimal_edits("é\nü\n", "é\nö\n", 0), [Edit::new(3, 6, "ö\n")]);
    }
}

mod brackets {
    use super::*;

    #[test]
    fn pairs_brackets_and_ignores_strings_and_comments() {
        let src = "f(a, \"(\", [1]) # )\n";
        let mut pairs = lex_brackets(src, "python").pairs;
        pairs.sort();
        assert_eq!(pairs, [(1, 13), (10, 12)]);
        assert_eq!(lex_brackets("x = \"((((\" + (y)", "python").pairs, [(13, 15)]);
        assert_eq!(lex_brackets("// (\n(a)", "javascript").pairs, [(5, 7)]);
        assert_eq!(lex_brackets("/* ( */ (a)", "c").pairs, [(8, 10)]);
        assert_eq!(lex_brackets("\"\"\"(\n)\"\"\"\n(x)", "python").pairs, [(10, 12)]);
    }

    #[test]
    fn survives_half_typed_code_and_rust_lifetimes() {
        let unclosed: Vec<char> = lex_brackets("f(a, [b", "python").unclosed.iter().map(|u| u.char).collect();
        assert_eq!(unclosed, ['(', '[']);
        assert_eq!(lex_brackets("fn f<'a>(x: &'a str) {}", "rust").pairs.len(), 2);
        assert_eq!(lex_brackets("x = 'unterminated (\n(y)", "python").pairs, [(20, 22)]);
    }

    #[test]
    fn finds_the_partner_of_the_bracket_by_the_cursor() {
        let src = "if (a[1]) {}";
        assert_eq!(match_bracket(src, 4, "c"), Some((3, 8)));
        assert_eq!(match_bracket(src, 3, "c"), Some((3, 8)));
        assert_eq!(match_bracket(src, 9, "c"), Some((3, 8)));
        assert_eq!(match_bracket(src, 1, "c"), None);
    }

    #[test]
    fn finds_the_call_being_typed() {
        assert_eq!(open_call("print(foo(1), ", 14, "python"), Some(5));
        assert_eq!(open_call("print(foo(1), [2, ", 17, "python"), Some(5));
        assert_eq!(open_call("x = (1, ", 8, "python"), None);
        assert_eq!(open_call("f(a)", 4, "python"), None);
        assert_eq!(open_call("f(\"(\", ", 7, "python"), Some(1));
    }

    #[test]
    fn reports_byte_offsets_past_wide_characters() {
        // "é" is two bytes: the brackets sit at 3 and 9, not 2 and 7.
        assert_eq!(lex_brackets("é (\"ü\" ) ", "python").pairs, [(3, 9)]);
        // A Rust character literal holding a wide character isn't a lifetime.
        assert_eq!(lex_brackets("('é', '(')", "rust").pairs, [(0, 10)]);
        assert_eq!(match_bracket("é(ü)", 3, "c"), Some((2, 5)));
        assert_eq!(open_call("ü(é, ", 7, "python"), None);
        assert_eq!(open_call("fü(é, ", 8, "python"), None);
        assert_eq!(open_call("f(é, ", 6, "python"), Some(1));
    }
}

mod plans {
    use super::*;

    #[test]
    fn maps_offsets_through_edits() {
        let edits = [Edit::new(2, 2, "xx"), Edit::new(5, 8, "y")];
        assert_eq!(map_offset(&edits, 1, Bias::After), 1);
        assert_eq!(map_offset(&edits, 2, Bias::Before), 2);
        assert_eq!(map_offset(&edits, 2, Bias::After), 4);
        assert_eq!(map_offset(&edits, 6, Bias::After), 8);
        assert_eq!(map_offset(&edits, 6, Bias::Before), 7);
        assert_eq!(map_offset(&edits, 10, Bias::After), 10);
    }

    #[test]
    fn tidies_groups_and_selects_rows() {
        let edits = [Edit::new(5, 6, "b"), Edit::new(1, 3, "a"), Edit::new(2, 4, "dropped")];
        assert_eq!(tidy_edits(&edits), [Edit::new(1, 3, "a"), Edit::new(5, 6, "b")]);
        assert_eq!(row_groups(&[0, 1, 3, 5, 6]), [(0, 1), (3, 3), (5, 6)]);
        assert_eq!(selected_rows("a\nb\nc\nd", &[range(6, 2), cursor(0)]), [0, 1, 2]);
        assert_eq!(indent_unit(TABS), "\t");
        assert_eq!(leading_whitespace(" \t x"), " \t ");
    }
}

/// No describe block in the TypeScript: movement and display columns.
mod movement {
    use super::*;
    use crate::movement::*;

    #[test]
    fn steps_whole_characters() {
        let text = "aé😀\nb";
        assert_eq!(char_right(text, 1), 3);
        assert_eq!(char_right(text, 3), 7);
        assert_eq!(char_right(text, 7), 8);
        assert_eq!(char_left(text, 8), 7);
        assert_eq!(char_left(text, 7), 3);
        assert_eq!(char_left(text, 3), 1);
        assert_eq!(char_left(text, 0), 0);
        assert_eq!(char_right(text, text.len()), text.len());
    }

    #[test]
    fn moves_by_words_and_symbols() {
        let text = "foo_bar  += baz\nnext";
        assert_eq!(word_right(text, 0), 7);
        assert_eq!(word_right(text, 7), 11);
        assert_eq!(word_right(text, 15), 16);
        assert_eq!(word_left(text, 15), 12);
        assert_eq!(word_left(text, 12), 9);
        assert_eq!(word_left(text, 16), 15);
        assert_eq!(word_at(text, 3), 0..7);
        assert_eq!(word_at(text, 8), 8..8);
        // Non-ASCII letters aren't `\w`: they are symbols, one run.
        let wide = "x ÄÖ y";
        assert_eq!(word_right(wide, 1), 6);
        assert_eq!(word_left(wide, 6), 2);
    }

    #[test]
    fn goes_home_to_the_indent_then_the_line_start() {
        let text = "a\n    x = 1";
        assert_eq!(line_home(text, 9), 6);
        assert_eq!(line_home(text, 6), 2);
        assert_eq!(line_home(text, 2), 6);
        assert_eq!(crate::movement::line_end(text, 3), text.len());
    }

    #[test]
    fn converts_display_columns_with_tabs_and_wide_characters() {
        assert_eq!(display_column("\tab", 1, 4), 4);
        assert_eq!(display_column("a\tb", 2, 4), 4);
        assert_eq!(display_column("é😀x", 6, 4), 2);
        assert_eq!(buffer_column("\tab", 1, 4), 0);
        assert_eq!(buffer_column("\tab", 2, 4), 1);
        assert_eq!(buffer_column("\tab", 5, 4), 2);
        assert_eq!(buffer_column("é😀x", 2, 4), 6);
        assert_eq!(buffer_column("ab", 9, 4), 2);
    }

    #[test]
    fn moves_vertically_keeping_the_goal_column() {
        let text = "abcdef\nab\n\tabc";
        let (offset, goal) = vertical(text, 5, None, 1, 4);
        assert_eq!((offset, goal), (9, 5));
        assert_eq!(vertical(text, offset, Some(goal), 1, 4), (12, 5));
        assert_eq!(vertical(text, 5, None, -1, 4), (0, 5));
        assert_eq!(vertical(text, 5, None, 3, 4), (text.len(), 5));
        let rope = Rope::from_str(text);
        assert_eq!(vertical(&rope, 5, None, 2, 4), vertical(text, 5, None, 2, 4));
        // Goal columns count characters: "é" is one column.
        assert_eq!(vertical("éé\nabc", 4, None, 1, 4), (7, 2));
    }
}

mod reindent {
    use crate::indent::reindent_rows;
    use crate::plans::IndentConfig;

    const SPACES: IndentConfig = IndentConfig { tabs: false, size: 4 };

    fn run(text: &str, first: usize, last: usize, language: &str) -> String {
        let lang = crate::language_of(match language {
            "rust" => "a.rs",
            "python" => "a.py",
            _ => "a.md",
        });
        let regex = lang.and_then(|l| l.indent_after_regex());
        let mut out = text.to_owned();
        for e in reindent_rows(text, first, last, language, regex, SPACES).iter().rev() {
            out.replace_range(e.start..e.end, &e.text);
        }
        out
    }

    #[test]
    fn brace_languages_indent_by_brackets() {
        let text = "fn f() {\nlet a = [\n1,\n  2,\n];\n        }\n";
        assert_eq!(run(text, 0, 6, "rust"), "fn f() {\n    let a = [\n        1,\n        2,\n    ];\n}\n");
        // A range keeps the depth of what is around it.
        assert_eq!(run("{\n    {\nx\n    }\n}", 2, 2, "rust"), "{\n    {\n        x\n    }\n}");
        // Brackets in strings and comments don't count.
        assert_eq!(run("a(\"(\" // (\n  b", 1, 1, "rust"), "a(\"(\" // (\n    b");
    }

    #[test]
    fn python_follows_colons_and_keeps_dedents() {
        let text = "def f():\nreturn 1\n  x = 2\nprint(\n1)\n";
        assert_eq!(run(text, 0, 5, "python"), "def f():\n    return 1\n  x = 2\nprint(\n    1)\n");
    }

    #[test]
    fn other_languages_keep_their_indentation() {
        assert_eq!(run("- a\n    - b\n   \nc", 0, 3, "markdown"), "- a\n    - b\n\nc");
    }
}
