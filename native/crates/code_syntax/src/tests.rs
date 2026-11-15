//! `tests/code-syntax.test.ts`, case for case, plus incremental parsing,
//! styles and the large-file timings.

use super::*;
use std::collections::HashMap;

/// Highlights `code` as the worker does: text of each run to its capture name.
fn highlight(id: &str, code: &str) -> HashMap<String, &'static str> {
    let rope = Rope::from_str(code);
    let mut syntax = Syntax::new(id).unwrap_or_else(|| panic!("{id} has a grammar"));
    syntax.parse(&rope);
    syntax.runs(&rope, 0..code.len()).into_iter().map(|(range, name)| (code[range].to_owned(), name)).collect()
}

#[test]
fn every_grammar_loads_and_its_composed_query_compiles() {
    for id in LANGUAGES {
        if let Err(error) = Grammar::build(id) {
            panic!("{error}");
        }
        assert!(grammar(id).is_some(), "{id}");
    }
    assert!(grammar("plaintext").is_none());
}

#[test]
fn highlights_a_sample_of_each_language() {
    let samples: &[(&str, &str, &[(&str, &str)])] = &[
        (
            "python",
            "def greet(name):\n    # hi\n    return \"x\" + str(1)\n",
            &[("def", "keyword"), ("greet", "function"), ("# hi", "comment"), ("\"x\"", "string"), ("1", "number")],
        ),
        (
            "typescript",
            "interface A { n: number }\nconst f = (x: string): void => { return }; // c\n",
            &[("interface", "keyword"), ("number", "type.builtin"), ("const", "keyword"), ("// c", "comment")],
        ),
        (
            "tsx",
            "const a = <div className=\"x\">hi</div>;\n",
            &[("const", "keyword"), ("div", "tag"), ("className", "attribute"), ("\"x\"", "string")],
        ),
        (
            "javascript",
            "function add(a, b) { return a + 1 } // c\nconst s = `t`;\n",
            &[("function", "keyword"), ("add", "function"), ("1", "number"), ("// c", "comment"), ("`t`", "string")],
        ),
        (
            "java",
            "class A { void run() { String s = \"x\"; } } // c\n",
            &[("class", "keyword"), ("run", "function.method"), ("String", "type"), ("\"x\"", "string"), ("// c", "comment")],
        ),
        (
            "c",
            "int main(void) { return 0; } // c\n",
            &[("int", "type"), ("return", "keyword"), ("0", "number"), ("// c", "comment"), ("main", "function")],
        ),
        (
            "cpp",
            "class A { public: int f() { return 1; } };\nstd::string s = \"x\"; // c\n",
            &[("class", "keyword"), ("1", "number"), ("\"x\"", "string"), ("// c", "comment")],
        ),
        (
            "go",
            "func main() {\n\tx := \"s\" // c\n}\n",
            &[("func", "keyword"), ("main", "function"), ("\"s\"", "string"), ("// c", "comment")],
        ),
        (
            "rust",
            "fn main() { let x: u32 = 1; } // c\n",
            &[("fn", "keyword"), ("main", "function"), ("u32", "type.builtin"), ("1", "number"), ("// c", "comment")],
        ),
        ("json", "{\"a\": [1, true, null]}", &[("\"a\"", "string.special.key"), ("1", "number"), ("true", "constant.builtin")]),
        (
            "css",
            "/* c */\na { color: red; margin: 1px }\n",
            &[("/* c */", "comment"), ("a", "tag"), ("color", "property"), ("1", "number")],
        ),
        (
            "html",
            "<!-- c --><div class=\"x\">hi</div>\n",
            &[("<!-- c -->", "comment"), ("div", "tag"), ("class", "attribute"), ("x", "string")],
        ),
        ("bash", "if true; then echo \"x\"; fi # c\n", &[("if", "keyword"), ("echo", "function"), ("\"x\"", "string"), ("# c", "comment")]),
    ];
    for (id, code, expected) in samples {
        let runs = highlight(id, code);
        for (text, name) in *expected {
            assert_eq!(runs.get(*text).copied(), Some(*name), "{id}: {text} in {runs:?}");
        }
    }
}

#[test]
fn keeps_byte_offsets_after_an_emoji() {
    let runs = highlight("python", "x = \"😀\"  # ok\ndef f(): pass\n");
    assert_eq!(runs.get("\"😀\"").copied(), Some("string"));
    assert_eq!(runs.get("# ok").copied(), Some("comment"));
    assert_eq!(runs.get("def").copied(), Some("keyword"));
}

#[test]
fn paint_lets_inner_and_later_captures_win_and_clips_to_the_range() {
    // b = 0, a = 1, c = 2 as capture indices.
    let runs = paint(&[(2, 4, 1, 0), (0, 6, 0, 1), (2, 4, 2, 2)], 1, 5);
    assert_eq!(runs, vec![(1, 2, 1), (2, 4, 2), (4, 5, 1)]);
}

#[test]
fn styles_follow_the_stylesheet_cascade() {
    assert_eq!(style_for("comment"), Style { color: Color::Comment, italic: true });
    assert_eq!(style_for("comment.documentation"), Style { color: Color::Comment, italic: false });
    assert_eq!(style_for("function.method"), Style { color: Color::Function, italic: false });
    assert_eq!(style_for("function.builtin"), Style { color: Color::Operator, italic: false });
    assert_eq!(style_for("string.special.key"), Style { color: Color::Name, italic: false });
    assert_eq!(style_for("string.special"), Style { color: Color::Operator, italic: false });
    assert_eq!(style_for("variable.builtin"), Style { color: Color::Name, italic: true });
    assert_eq!(style_for("punctuation.bracket"), Style { color: Color::Punctuation, italic: false });
    assert_eq!(style_for("punctuation.special"), Style { color: Color::Operator, italic: false });
    assert_eq!(style_for("type.builtin"), Style { color: Color::Keyword, italic: false });
    assert_eq!(style_for("tag.error"), Style { color: Color::Danger, italic: false });
    assert_eq!(style_for("variable"), Style::PLAIN);
    assert_eq!(style_for("keyword.import"), Style { color: Color::Keyword, italic: false });
}

/// Applies `edits` (byte ranges of the old text) to a rope and the tree,
/// reparses, and checks the result matches a parse from scratch.
fn edit_and_compare(id: &str, before: &str, changes: &[(usize, usize, &str)]) {
    let old = Rope::from_str(before);
    let mut syntax = Syntax::new(id).unwrap();
    syntax.parse(&old);
    let mut new = old.clone();
    let mut shift: isize = 0;
    let mut spans = Vec::new();
    for &(from, to, text) in changes {
        let from_b = (from as isize + shift) as usize;
        let start = new.byte_to_char(from_b);
        let stop = new.byte_to_char((to as isize + shift) as usize);
        new.remove(start..stop);
        new.insert(start, text);
        spans.push((from, to, from_b, from_b + text.len()));
        shift += text.len() as isize - (to - from) as isize;
    }
    for edit in edits(&old, &new, &spans) {
        syntax.edit(&edit);
    }
    assert!(syntax.is_stale());
    syntax.parse(&new);
    let mut fresh = Syntax::new(id).unwrap();
    fresh.parse(&new);
    let all = 0..new.len_bytes();
    assert_eq!(syntax.runs(&new, all.clone()), fresh.runs(&new, all), "{id}: {new}");
}

#[test]
fn incremental_parses_match_fresh_ones() {
    edit_and_compare("python", "def f(x):\n    return x\n", &[(4, 5, "greet")]);
    edit_and_compare("python", "a = 1\nb = 2\n", &[(0, 0, "# note\n"), (6, 11, "c = \"s\nt\"")]);
    edit_and_compare("rust", "fn main() {\n    let x = 1;\n}\n", &[(16, 26, ""), (26, 26, "    // done\n")]);
    edit_and_compare("typescript", "const a = 1;\n", &[(13, 13, "/* open")]);
    edit_and_compare("go", "package main\n\nfunc main() {}\n", &[(14, 14, "// é ✓\n")]);
}

#[test]
fn highlights_only_the_requested_range() {
    let code = "x = 1\n".repeat(1000);
    let rope = Rope::from_str(&code);
    let mut syntax = Syntax::new("python").unwrap();
    syntax.parse(&rope);
    let tokens = syntax.highlight(&rope, 600..660);
    assert!(!tokens.is_empty());
    assert!(tokens.iter().all(|token| token.start >= 600 && token.end <= 660), "{tokens:?}");
}

#[test]
fn large_files_parse_once_then_reparse_quickly() {
    // About 5 MB, the editor's limit: a typical Python file repeated.
    let unit = "def greet(name: str) -> str:\n    \"\"\"Say hello.\"\"\"\n    # A comment.\n    return f\"Hello, {name}!\" + str(42)\n\n";
    let code = unit.repeat(5_000_000 / unit.len());
    let rope = Rope::from_str(&code);
    let mut syntax = Syntax::new("python").unwrap();
    let started = std::time::Instant::now();
    syntax.parse(&rope);
    let first = started.elapsed();
    let middle = code.len() / 2 / unit.len() * unit.len() + 4;
    let mut new = rope.clone();
    new.insert(new.byte_to_char(middle), "x");
    for edit in edits(&rope, &new, &[(middle, middle, middle, middle + 1)]) {
        syntax.edit(&edit);
    }
    let started = std::time::Instant::now();
    syntax.parse(&new);
    let again = started.elapsed();
    let started = std::time::Instant::now();
    let tokens = syntax.highlight(&new, middle.saturating_sub(5000)..middle + 5000);
    let window = started.elapsed();
    eprintln!(
        "code_syntax: {} bytes, first parse {first:?}, reparse after a keystroke {again:?}, 10 KB window {window:?} ({} tokens)",
        code.len(),
        tokens.len()
    );
    assert!(again < first / 4, "reparse {again:?} against {first:?}");
    assert!(!tokens.is_empty());
}

#[test]
fn fences_name_the_code_applet_languages() {
    assert_eq!(language_for_fence("py"), Some("python"));
    assert_eq!(language_for_fence("Python {.numberLines}"), Some("python"));
    assert_eq!(language_for_fence("c++"), Some("cpp"));
    assert_eq!(language_for_fence("shell"), Some("bash"));
    assert_eq!(language_for_fence("sql"), None);
    assert_eq!(language_for_fence(""), None);
}

#[test]
fn snippets_colour_as_the_code_applet_does() {
    let tokens = highlight_snippet("python", "def f(x):\n    return 1  # one\n");
    let keyword = tokens.iter().find(|t| t.start == 0).map(|t| t.style.color);
    assert_eq!(keyword, Some(Color::Keyword));
    assert!(tokens.iter().any(|t| t.style.color == Color::Comment));
    assert!(highlight_snippet("plaintext", "x").is_empty());
}
