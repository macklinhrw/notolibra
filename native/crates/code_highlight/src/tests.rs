use super::*;

/// Prints each token of a few snippets: `cargo test -p code_highlight dump -- --ignored --nocapture`.
#[test]
#[ignore]
fn dump() {
    for (info, code) in SAMPLES {
        let language = language_for_info(info).unwrap();
        println!("== {info}");
        for (range, class) in highlight(&language, code) {
            println!("  {:?} {:?}", &code[range], class);
        }
    }
}

const SAMPLES: &[(&str, &str)] = &[
    (
        "python",
        "import os\n@decorator\ndef area(w, h=1):\n    \"\"\"Doc.\"\"\"\n    return w * h  # note\nclass Foo(Bar):\n    x = len('a\\n') if True else None\n",
    ),
    (
        "rust",
        "#[derive(Debug)]\nfn main() -> Result<(), E> {\n    let x: u32 = 5; // c\n    println!(\"{}\", x.len());\n    Some(self.a)\n}\n",
    ),
    (
        "ts",
        "import { a } from './a';\ninterface P { name: string }\nfunction f(a: number): void { const b = `x${a}`; console.log(/re/g, b?.c); }\n",
    ),
    ("tsx", "const C = (p: P) => <div className=\"x\">{p.a}</div>;\n"),
    ("javascript", "class A extends B { m() { return this.x + 1; } }\nlet y = null; // c\n"),
    ("json", "{\"a\": 1, \"b\": [true, null, \"s\\n\"]}\n"),
    ("sh", "#!/bin/sh\nfor f in *.md; do echo \"$f\" | grep -v x; done # c\nexport A=1\n"),
    ("html", "<!DOCTYPE html>\n<div class=\"a\">&amp; hi<!-- c --></div>\n<script>let x = 1;</script>\n<style>a { color: red; }</style>\n"),
    ("css", "@media screen { .a > #b:hover { color: #fff; margin: 0 2px !important; } }\n"),
    ("go", "package main\nimport \"fmt\"\nfunc main() { x := 1; fmt.Println(x) } // c\n"),
    ("java", "@Override\npublic class A { private int x = 0; void m() { System.out.println(\"s\"); } }\n"),
    ("c", "#include <stdio.h>\n#define N 10\nint main(void) { printf(\"%d\\n\", N); return 0; } /* c */\n"),
    (
        "cpp",
        "#include <vector>\nnamespace a { template<typename T> class B { public: T x; }; }\nauto v = std::vector<int>{}; v.push_back(1);\n",
    ),
    ("yaml", "# c\nkey: value\nother: \"quoted\"\nn: 1\nlist:\n  - &a item\n"),
    ("toml", "# c\n[table]\nkey = \"v\"\na.b = 1\nflag = true\n"),
    (
        "markdown",
        "# Heading\n\nSome *em* and `code` [link](http://x.y \"t\") \\* &amp;\n\n> quote\n\n- item\n\n```py\nx = 1\n```\n<div>html</div>\n",
    ),
    ("sql", "SELECT a, COUNT(*) FROM t WHERE b = 'x' AND c > 1; -- c\n"),
    ("ruby", "require 'x'\nclass A < B\n  def m(a)\n    x = :sym\n    puts \"s #{a}\" if x # c\n  end\nend\n"),
    ("swift", "import UIKit\n@objc class A: B { func f(x: Int) -> String { let s = \"a\\(x)\"; return s } } // c\n"),
];

#[test]
fn every_grammar_compiles() {
    let failures: Vec<_> = grammars::Grammar::ALL
        .iter()
        .filter_map(|grammar| grammar.try_build().err().map(|error| format!("{grammar:?}: {error}")))
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

// Info strings (tests/code-highlight.test.ts, "finds the language an info string names").

fn name(info: &str) -> Option<&'static str> {
    description_for_info(info).map(|description| description.name)
}

#[test]
fn finds_the_language_an_info_string_names() {
    assert_eq!(name("python"), Some("Python"));
    assert_eq!(name("ts title=\"a.ts\""), Some("TypeScript"));
    assert_eq!(name("{.rust}"), Some("Rust"));
    assert_eq!(name("sh"), Some("Shell"));
    assert_eq!(name("mermaid"), None);
    assert_eq!(name(""), None);

    assert_eq!(language_for_info("python"), Some(Language::Python));
    assert_eq!(language_for_info("ts title=\"a.ts\""), Some(Language::TypeScript));
    assert_eq!(language_for_info("{.rust}"), Some(Language::Rust));
    assert_eq!(language_for_info("sh"), Some(Language::Shell));
    assert_eq!(language_for_info("mermaid"), None);
    assert_eq!(language_for_info(""), None);
}

#[test]
fn info_string_parsing_follows_the_electron_regexes() {
    // trim, then /^\{?\.?/, then the first piece of /[\s{},]/, lowercased.
    assert_eq!(info_language_name("  Python  ").as_deref(), Some("python"));
    assert_eq!(info_language_name("\u{feff}python\u{3000}").as_deref(), Some("python"));
    assert_eq!(info_language_name("{.python .numberLines}").as_deref(), Some("python"));
    assert_eq!(info_language_name("{python}").as_deref(), Some("python"));
    assert_eq!(info_language_name(".rust").as_deref(), Some("rust"));
    assert_eq!(info_language_name("js,linenums").as_deref(), Some("js"));
    assert_eq!(info_language_name("ts{1,3}").as_deref(), Some("ts"));
    assert_eq!(info_language_name("python\tx").as_deref(), Some("python"));
    assert_eq!(info_language_name("RUST").as_deref(), Some("rust"));
    // Only one `{` and then one `.` are stripped.
    assert_eq!(info_language_name("..rust").as_deref(), Some(".rust"));
    assert_eq!(info_language_name(".{rust}"), None);
    assert_eq!(info_language_name("{}"), None);
    assert_eq!(info_language_name("   "), None);
    // U+0085 isn't JavaScript whitespace.
    assert_eq!(info_language_name("rust\u{85}").as_deref(), Some("rust\u{85}"));
}

#[test]
fn names_and_aliases_but_not_extensions() {
    for (info, language) in [
        ("c", Language::C),
        ("cpp", Language::Cpp),
        ("c++", Language::Cpp),
        ("css", Language::Css),
        ("go", Language::Go),
        ("html", Language::Html),
        ("xhtml", Language::Html),
        ("java", Language::Java),
        ("javascript", Language::JavaScript),
        ("js", Language::JavaScript),
        ("node", Language::JavaScript),
        ("ecmascript", Language::JavaScript),
        ("jsx", Language::Jsx),
        ("json", Language::Json),
        ("json5", Language::Json),
        ("jsonld", Language::Json),
        ("markdown", Language::Markdown),
        ("python", Language::Python),
        ("ruby", Language::Ruby),
        ("rb", Language::Ruby),
        ("rake", Language::Ruby),
        ("rust", Language::Rust),
        ("bash", Language::Shell),
        ("zsh", Language::Shell),
        ("shell", Language::Shell),
        ("sql", Language::Sql),
        ("mysql", Language::Sql),
        ("postgresql", Language::Sql),
        ("sqlite", Language::Sql),
        ("plsql", Language::Sql),
        ("swift", Language::Swift),
        ("toml", Language::Toml),
        ("tsx", Language::Tsx),
        ("typescript", Language::TypeScript),
        ("ts", Language::TypeScript),
        ("yaml", Language::Yaml),
        ("yml", Language::Yaml),
    ] {
        assert_eq!(language_for_info(info), Some(language), "{info}");
    }
    // Dialects keep their catalog names.
    assert_eq!(name("mysql"), Some("MySQL"));
    assert_eq!(name("jsonld"), Some("JSON-LD"));
    // Extensions aren't names: the Electron app leaves these plain too.
    for info in ["py", "rs", "md", "h", "hpp", "mjs", "kt", "golang", "text", "plain"] {
        assert_eq!(language_for_info(info), None, "{info}");
    }
    // Known to the catalog but without a native grammar: plain.
    assert_eq!(name("csharp"), Some("C#"));
    assert_eq!(language_for_info("csharp"), None);
    assert_eq!(name("kotlin"), Some("Kotlin"));
    assert_eq!(language_for_info("kotlin"), None);
    // Aliases with spaces can never match, since the name ends at whitespace.
    assert_eq!(name("mariadb sql"), None);
    assert_eq!(match_language_name("MariaDB SQL").map(|d| d.name), Some("MariaDB SQL"));
    // Ties go to the earlier entry: "m" files are Mathematica's before Objective-C's.
    assert_eq!(description_for_filename("a.m").map(|d| d.name), Some("Mathematica"));
}

#[test]
fn the_catalog_is_language_data_6_5_2() {
    assert_eq!(CATALOG.len(), 143);
    assert_eq!(CATALOG[0].name, "C");
    assert_eq!(CATALOG[142].name, "Angular Template");
    for description in CATALOG {
        assert!(description.alias.contains(&description.name.to_lowercase().as_str()), "{}", description.name);
    }
    for language in Language::ALL {
        assert!(CATALOG.iter().any(|d| d.name == language.name() && d.language == Some(language)), "{language:?}");
    }
}

#[test]
fn filenames_match_patterns_then_extensions() {
    let name = |file: &str| description_for_filename(file).map(|d| d.name);
    assert_eq!(name("main.rs"), Some("Rust"));
    assert_eq!(name("a.b.py"), Some("Python"));
    assert_eq!(name("BUILD"), Some("Python"));
    assert_eq!(name("Gemfile"), Some("Ruby"));
    assert_eq!(name("PKGBUILD"), Some("Shell"));
    assert_eq!(name("Dockerfile"), Some("Dockerfile"));
    assert_eq!(name("CMakeLists.txt"), Some("CMake"));
    assert_eq!(name("my-nginx-site.conf"), Some("Nginx"));
    assert_eq!(name("x.R"), Some("R"));
    assert_eq!(name("x.RS"), None);
    assert_eq!(name("README"), None);
    assert_eq!(name("x."), None);
    // As in CodeMirror, only the last extension counts: "cmake.in" never matches.
    assert_eq!(name("x.cmake.in"), Some("Properties files"));
    assert_eq!(description_for_filename("main.rs").and_then(|d| d.language), Some(Language::Rust));
}

// Tokens (tests/code-highlight.test.ts, "colours code once its language has loaded").

/// The class of the token covering `needle`'s first occurrence, if one covers all of it. A
/// needle such as `"this.|x|"` finds `this.x` and looks at the `x`.
fn class_of(info: &str, code: &str, needle: &str) -> Option<TokenClass> {
    let mut parts = needle.split('|');
    let (before, target, after) = match (parts.next(), parts.next(), parts.next()) {
        (Some(before), Some(target), Some(after)) => (before, target, after),
        _ => ("", needle, ""),
    };
    let found = code.find(&format!("{before}{target}{after}")).unwrap_or_else(|| panic!("{needle:?} not in {code:?}"));
    let start = found + before.len();
    let end = start + target.len();
    let language = language_for_info(info).unwrap();
    highlight(&language, code).into_iter().find(|(range, _)| range.start <= start && end <= range.end).map(|(_, class)| class)
}

#[test]
fn colours_a_python_keyword_and_comment() {
    let code = "def area(w, h=1):\n    return w * h  # note\n";
    let tokens = highlight(&Language::Python, code);
    let text = |name: &str| tokens.iter().filter(|(range, _)| &code[range.clone()] == name).collect::<Vec<_>>();
    assert_eq!(text("def").len(), 1);
    assert_eq!(text("# note").len(), 1);
    // Keyword and comment get different classes.
    assert_eq!(text("def")[0].1, TokenClass::Keyword);
    assert_eq!(text("# note")[0].1, TokenClass::Comment);
    // Highlighting again gives the same tokens.
    assert_eq!(highlight(&Language::Python, code), tokens);
}

#[test]
fn colours_each_language() {
    use TokenClass::*;
    type Case = (&'static str, &'static str, &'static [(&'static str, TokenClass)]);
    let cases: &[Case] = &[
        (
            "python",
            "import os\n@cache\ndef area(w):\n    return len(w) if True else None  # c\n",
            &[
                ("import", Keyword),
                ("os", Name),
                ("@", Comment),
                ("cache", Name),
                ("area", Function),
                ("len", Function),
                ("True", Number),
                ("None", Number),
                ("# c", Comment),
            ],
        ),
        (
            "javascript",
            "class A extends B { m() { return this.x + 1; } }\nlet s = 'a\\n'; // c\n",
            &[
                ("class", Keyword),
                ("A", Number),
                ("m", Function),
                ("this", Number),
                ("this.|x|", Name),
                ("+", Operator),
                ("1", Number),
                ("'a", String),
                ("\\n", Operator),
                ("// c", Comment),
            ],
        ),
        ("jsx", "const e = <div className=\"x\">{a}</div>;\n", &[("div", Number), ("className", Name), ("\"x\"", String)]),
        (
            "ts",
            "interface P { name: string }\nconst f = (p: P): void => p.go(/re/g);\n",
            &[("interface", Keyword), ("P", Number), ("name", Name), ("string", Number), ("go", Function), ("/re/g", Operator)],
        ),
        ("tsx", "const C = (p: P) => <b title=\"t\">{p.a}</b>;\n", &[("const", Keyword), ("P", Number), ("b", Number), ("\"t\"", String)]),
        (
            "rust",
            "#[derive(Debug)]\nfn main() { let x: u32 = 5; println!(\"{}\", x); } // c\n",
            &[
                ("#", Comment),
                ("fn", Keyword),
                ("main", Function),
                ("u32", Number),
                ("5", Number),
                ("println!", Name),
                ("\"{}\"", String),
                ("// c", Comment),
            ],
        ),
        ("json", "{\"a\": 1, \"b\": [true, null, \"s\"]}\n", &[("\"a\"", Name), ("1", Number), ("true", Number), ("\"s\"", String)]),
        ("sh", "for f in *.md; do echo \"$f\"; done # c\n", &[("for", Keyword), ("echo", Function), ("done", Keyword), ("# c", Comment)]),
        (
            "html",
            "<!DOCTYPE html>\n<p class=\"a\">&amp;<!-- c --></p>\n<script>let x = 1;</script>\n<style>a { color: red; }</style>\n",
            &[
                ("<!DOCTYPE html", Comment),
                ("p", Number),
                ("class", Name),
                ("\"a\"", String),
                ("&amp;", Name),
                ("<!-- c -->", Comment),
                ("let", Keyword),
                ("color", Name),
            ],
        ),
        (
            "css",
            "@media screen { .a > #b:hover { color: #fff; margin: 2px !important; } }\n",
            &[
                ("@media", Keyword),
                (".|a| ", Number),
                (">", Operator),
                ("b", Function),
                ("hover", Number),
                ("color", Name),
                ("fff", Number),
                ("px", Keyword),
                ("!important", Keyword),
            ],
        ),
        (
            "go",
            "package main\nfunc main() { x := 1; fmt.Println(x) } // c\n",
            &[("package", Keyword), ("func |main|", Function), ("x", Name), (":=", Operator), ("Println", Function), ("// c", Comment)],
        ),
        (
            "java",
            "@Override\npublic class A { void m() { System.out.println(\"s\"); } }\n",
            &[
                ("Override", Number),
                ("public", Keyword),
                ("A", Number),
                ("void", Number),
                ("m", Function),
                ("println", Function),
                ("\"s\"", String),
            ],
        ),
        (
            "c",
            "#include <stdio.h>\nint main(void) { printf(\"%d\", 1); return 0; } /* c */\n",
            &[("#include", String), ("int", Number), ("main", Function), ("printf", Function), ("return", Keyword), ("/* c */", Comment)],
        ),
        (
            "cpp",
            "namespace a { template<typename T> class B { public: T x; }; }\n",
            &[("namespace", Keyword), ("template", Keyword), ("T", Number), ("B", Number), ("x", Name)],
        ),
        (
            "yaml",
            "# c\nkey: value\nq: \"s\"\nn: 1\na: &anchor x\n",
            &[("# c", Comment), ("key", Name), ("\"s\"", String), ("1", Number), ("anchor", Function)],
        ),
        ("toml", "# c\n[table]\nkey = \"v\"\nflag = true\n", &[("# c", Comment), ("key", Name), ("\"v\"", String), ("true", Number)]),
        (
            "markdown",
            "# Title\n\n*em* `c` [t](http://x.y) \\* &amp;\n\n- item\n\n```py\nx\n```\n",
            &[
                ("#", String),
                ("*", String),
                ("`", String),
                ("[|t|]", Operator),
                ("http://x.y", Operator),
                ("\\*", Operator),
                ("&amp;", Name),
                ("- ", String),
                ("```", String),
                ("py", Function),
            ],
        ),
        (
            "sql",
            "SELECT a, COUNT(*) FROM t WHERE b = 'x' AND c > 1.5; -- c\n",
            &[("SELECT", Keyword), ("COUNT", Function), ("'x'", String), ("AND", Keyword), ("1.5", Number), ("-- c", Comment)],
        ),
        (
            "ruby",
            "class A < B\n  def m(a)\n    puts \"s #{a}\" if :sym # c\n  end\nend\n",
            &[("class", Keyword), ("A", Number), ("def", Keyword), ("m", Function), ("\"s ", String), (":sym", Number), ("# c", Comment)],
        ),
        (
            "swift",
            "import UIKit\nclass A: B { func f(x: Int) -> String { return \"a\" } } // c\n",
            &[
                ("import", Keyword),
                ("class", Keyword),
                ("A", Number),
                ("func", Keyword),
                ("func |f|(", Function),
                ("Int", Number),
                ("\"a\"", String),
                ("// c", Comment),
            ],
        ),
    ];
    let mut failures = Vec::new();
    for (info, code, expected) in cases {
        for (needle, class) in *expected {
            let actual = class_of(info, code, needle);
            if actual != Some(*class) {
                failures.push(format!("{info}: {needle:?} is {actual:?}, expected {class:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn plain_text_stays_plain() {
    // Punctuation, Markdown prose and headings, YAML plain values.
    assert_eq!(class_of("python", "f(a, b)\n", "("), None);
    assert_eq!(class_of("python", "f(a, b)\n", ","), None);
    assert_eq!(class_of("markdown", "# Title\n\nSome prose.\n", "Title"), None);
    assert_eq!(class_of("markdown", "# Title\n\nSome prose.\n", "prose"), None);
    assert_eq!(class_of("yaml", "key: value\n", "value"), None);
    // A Markdown example's own fenced code isn't coloured as its language.
    assert_eq!(class_of("markdown", "```python\ndef f(): pass\n```\n", "def"), None);
}

#[test]
fn marks_invalid_end_tags() {
    assert_eq!(class_of("html", "<p>a</b></p>\n", "b"), Some(TokenClass::Invalid));
}

#[test]
fn tokens_are_ordered_disjoint_and_on_char_boundaries() {
    let mut code = SAMPLES.iter().map(|(_, code)| *code).collect::<Vec<_>>().join("\n");
    code.push_str("s = 'héllo 😀'\n");
    for language in Language::ALL {
        let tokens = highlight(&language, &code);
        let mut end = 0;
        for (range, _) in &tokens {
            assert!(range.start >= end && range.start < range.end && range.end <= code.len(), "{language:?} {range:?}");
            assert!(code.is_char_boundary(range.start) && code.is_char_boundary(range.end), "{language:?}");
            end = range.end;
        }
    }
    // Broken code still colours, without panicking.
    assert!(!highlight(&Language::Python, "def (:\n  return ]]] # c\n").is_empty());
    assert!(highlight(&Language::Python, "").is_empty());
}

#[test]
fn unknown_languages_stay_plain() {
    for info in ["mermaid", "dataview", "nonsense", "py", "", "   "] {
        assert_eq!(language_for_info(info), None, "{info}");
    }
}

#[test]
fn code_over_the_size_limit_stays_plain() {
    let block = |len: usize| {
        let mut code = String::from("x = 1 # c\n");
        code.push_str(&"a".repeat(len - code.len()));
        code
    };
    assert!(!highlight(&Language::Python, &block(SIZE_LIMIT)).is_empty());
    assert!(highlight(&Language::Python, &block(SIZE_LIMIT + 1)).is_empty());
    // The limit counts UTF-16 units, as JavaScript's `length` does, not bytes.
    let wide = format!("x = 1 # {}\n", "é".repeat(150_000));
    assert!(wide.len() > SIZE_LIMIT && within_size_limit(&wide));
    assert!(!highlight(&Language::Python, &wide).is_empty());
    let astral = format!("x = 1 # {}\n", "😀".repeat(100_000));
    assert!(!within_size_limit(&astral));
    assert!(highlight(&Language::Python, &astral).is_empty());
}

#[test]
fn colours_on_several_threads() {
    let threads: Vec<_> = (0..4)
        .map(|i| {
            std::thread::spawn(move || {
                let language = Language::ALL[i * 5];
                language.preload();
                assert!(language.is_loaded());
                highlight(&Language::Python, "def f(): pass # c\n").len()
            })
        })
        .collect();
    for thread in threads {
        assert!(thread.join().unwrap() > 0);
    }
}

// Speed: a 200-line block should colour in well under 5 ms.

fn two_hundred_lines(language: Language) -> String {
    let unit: &[&str] = match language {
        Language::Python => &[
            "def area(width, height=1):",
            "    \"\"\"Return the area.\"\"\"",
            "    total = width * height  # product",
            "    if total > 100 and not False:",
            "        print(f\"big {total}\", [1, 2.5, 'x'])",
            "    return total",
            "",
            "class Shape(Base):",
            "    sides: int = 4",
            "",
        ],
        Language::TypeScript => &[
            "export interface Point { x: number; y?: string }",
            "// A function that adds things.",
            "export function add(a: Point, b: Point): Point {",
            "  const total = a.x + b.x * 2;",
            "  if (total > 10 && !a.y) { console.log(`big ${total}`); }",
            "  return { x: total, y: /re+/g.source };",
            "}",
            "class Box<T> extends Base implements I { private v: T[] = []; }",
            "type U = 'a' | 'b';",
            "",
        ],
        Language::Rust => &[
            "#[derive(Debug, Clone)]",
            "pub struct Point { x: f64, y: f64 }",
            "/// Adds two points.",
            "fn add(a: &Point, b: &Point) -> Point {",
            "    let total = a.x + b.x * 2.0; // sum",
            "    if total > 10.0 { println!(\"big {}\", total); }",
            "    Point { x: total, y: a.y.max(b.y) }",
            "}",
            "impl<T: Into<String>> From<T> for Name { fn from(t: T) -> Self { Name(t.into()) } }",
            "",
        ],
        Language::Markdown => &[
            "## Heading with `code`",
            "",
            "Some *emphasis*, **strong** and a [link](https://example.com \"title\").",
            "- a list item with \\* an escape",
            "- another &amp; entity",
            "> a quote that goes on",
            "> and on",
            "1. ordered <span>html</span>",
            "",
            "Plain prose to finish the unit off nicely.",
        ],
        Language::Html => &[
            "<div class=\"card\" id=\"main\">",
            "  <!-- a comment -->",
            "  <p>Some <b>bold</b> &amp; text</p>",
            "  <a href=\"https://example.com\">link</a>",
            "  <img src=\"a.png\" alt=\"x\" />",
            "</div>",
            "<script>",
            "  const total = items.reduce((a, b) => a + b, 0);",
            "</script>",
            "<style>.card { color: #333; margin: 0 2px; }</style>",
        ],
        _ => unreachable!(),
    };
    let mut code = String::new();
    while code.lines().count() < 200 {
        for line in unit {
            code.push_str(line);
            code.push('\n');
        }
    }
    code
}

#[test]
fn colours_two_hundred_lines_quickly() {
    let mut report = Vec::new();
    for language in [Language::Python, Language::TypeScript, Language::Rust, Language::Markdown, Language::Html] {
        let code = two_hundred_lines(language);
        let start = std::time::Instant::now();
        language.preload();
        let compile = start.elapsed();
        let tokens = highlight(&language, &code).len();
        let mut times: Vec<_> = (0..30)
            .map(|_| {
                let start = std::time::Instant::now();
                std::hint::black_box(highlight(&language, &code));
                start.elapsed()
            })
            .collect();
        times.sort();
        let median = times[times.len() / 2];
        report.push(format!(
            "{:<10} {} lines, {:>6} bytes, {tokens:>5} tokens: median {:>6.3} ms, max {:>6.3} ms (queries compiled in {:.1} ms)",
            language.name(),
            code.lines().count(),
            code.len(),
            median.as_secs_f64() * 1e3,
            times.last().unwrap().as_secs_f64() * 1e3,
            compile.as_secs_f64() * 1e3,
        ));
        assert!(median.as_secs_f64() < 0.005, "{}", report.last().unwrap());
    }
    println!("{}", report.join("\n"));
}
