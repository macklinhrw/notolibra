//! Lifting the real replies captured in docs/research/hover-samples
//! (ty 0.0.95, Pyright 1.1.414, tsgo 7.0.2, gopls 0.18.1, Apple clangd 21)
//! and tests/fixtures (rust-analyzer 1.100 nightly, captured; jdtls,
//! constructed from its converter's source: see the fixture's note).

use serde_json::{Value, json};

use crate::*;

const HOVERS: &str = include_str!("../../../../docs/research/hover-samples/hovers.json");
const RUST_ANALYZER: &str = include_str!("../tests/fixtures/rust-analyzer.json");
const JDTLS: &str = include_str!("../tests/fixtures/jdtls.json");
const TORCH: &str = include_str!("../tests/fixtures/torch.json");

fn contents(json: &str, server: Option<&str>, name: &str) -> Value {
    let all: Value = serde_json::from_str(json).unwrap();
    let capture = match server {
        Some(server) => &all[server],
        None => &all,
    };
    capture["hovers"][name]["contents"].clone()
}

fn hover(server: &str, name: &str) -> Doc {
    let (source, language) = match server {
        "ty" => (Source::Ty, "python"),
        "pyright" => (Source::Pyright, "python"),
        "typescript" => (Source::TypeScript, "typescript"),
        "gopls" => (Source::Gopls, "go"),
        "clangd" => (Source::Clangd, "c"),
        _ => unreachable!(),
    };
    from_hover(&contents(HOVERS, Some(server), name), source, language)
}

fn text(inlines: &[Inline]) -> String {
    crate::text::plain(inlines)
}

fn block_text(blocks: &[Block]) -> String {
    blocks
        .iter()
        .map(|b| match b {
            Block::Paragraph(p) => text(p),
            Block::Code(c) => c.text.clone(),
            Block::Preformatted(t) => t.clone(),
            Block::Heading { content, .. } => text(content),
            Block::List { items, .. } => items.iter().map(|i| block_text(i)).collect::<Vec<_>>().join("\n"),
            Block::Quote(inner) => block_text(inner),
            Block::Table { .. } => "<table>".into(),
            Block::Rule => "---".into(),
            Block::Math(t) => format!("$${t}$$"),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn section(doc: &Doc, kind: SectionKind) -> &Section {
    doc.sections.iter().find(|s| s.kind == kind).unwrap_or_else(|| panic!("no {kind:?} in {:#?}", doc.sections))
}

/// (name, ty, description) per entry.
fn entries(doc: &Doc, kind: SectionKind) -> Vec<(Option<String>, Option<String>, String)> {
    section(doc, kind).entries.iter().map(|e| (e.name.clone(), e.ty.clone(), block_text(&e.description))).collect()
}

fn e(name: Option<&str>, ty: Option<&str>, description: &str) -> (Option<String>, Option<String>, String) {
    (name.map(str::to_string), ty.map(str::to_string), description.to_string())
}

fn code_of(section: &Section) -> Vec<&CodeBlock> {
    section.blocks.iter().filter_map(|b| if let Block::Code(c) = b { Some(c) } else { None }).collect()
}

fn links(inlines: &[Inline], out: &mut Vec<Link>) {
    for inline in inlines {
        match inline {
            Inline::Link(l) => out.push(l.clone()),
            Inline::Emphasis(c) | Inline::Strong(c) | Inline::Strike(c) => links(c, out),
            _ => {}
        }
    }
}

fn all_links(doc: &Doc) -> Vec<Link> {
    fn walk(blocks: &[Block], out: &mut Vec<Link>) {
        for b in blocks {
            match b {
                Block::Paragraph(p) => links(p, out),
                Block::List { items, .. } => items.iter().for_each(|i| walk(i, out)),
                Block::Quote(inner) => walk(inner, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    links(&doc.summary, &mut out);
    walk(&doc.body, &mut out);
    for s in &doc.sections {
        walk(&s.blocks, &mut out);
        s.entries.iter().for_each(|e| walk(&e.description, &mut out));
    }
    out
}

// ty

#[test]
fn ty_make_moons() {
    let doc = hover("ty", "make_moons");
    assert_eq!(doc.signature.as_ref().unwrap().text, "Unknown");
    assert_eq!(text(&doc.summary), "Make two interleaving half circles.");
    // The :ref: role shows its title, as text.
    assert_eq!(
        block_text(&doc.body),
        "A simple toy dataset to visualize clustering and classification algorithms. Read more in the User Guide."
    );
    let params = entries(&doc, SectionKind::Parameters);
    assert_eq!(
        params.iter().map(|p| (p.0.as_deref().unwrap(), p.1.as_deref().unwrap())).collect::<Vec<_>>(),
        vec![
            ("n_samples", "int or tuple of shape (2,), dtype=int, default=100"),
            ("shuffle", "bool, default=True"),
            ("noise", "float, default=None"),
            ("random_state", "int, RandomState instance or None, default=None"),
        ]
    );
    // `**Changed in version 0.23:**` stays with the parameter it changed.
    assert_eq!(
        params[0].2,
        "If int, the total number of points generated. If two-element tuple, number of points in each of two moons.\nChanged in version 0.23:\nAdded two-element tuple."
    );
    assert!(params[3].2.ends_with("See Glossary."), "{}", params[3].2);
    assert_eq!(
        entries(&doc, SectionKind::Returns),
        vec![
            e(Some("X"), Some("ndarray of shape (n_samples, 2)"), "The generated samples."),
            e(Some("y"), Some("ndarray of shape (n_samples,)"), "The integer labels (0 or 1) for class membership of each sample."),
        ]
    );
    let example = code_of(section(&doc, SectionKind::Example));
    assert_eq!(example.len(), 1);
    assert_eq!(example[0].language, "python");
    assert!(example[0].text.starts_with(">>> from sklearn.datasets import make_moons\n"));
    assert_eq!(
        doc.sections.iter().map(|s| s.kind.clone()).collect::<Vec<_>>(),
        vec![SectionKind::Parameters, SectionKind::Returns, SectionKind::Example]
    );
}

#[test]
fn ty_google_and_rest() {
    let doc = hover("ty", "google");
    assert_eq!(text(&doc.summary), "Join things, Google style.");
    // ty gives no types here; the signature does.
    assert_eq!(
        entries(&doc, SectionKind::Parameters),
        vec![e(Some("a"), Some("int"), "How many times."), e(Some("b"), Some("str = \"x\""), "What to repeat.")]
    );
    assert_eq!(entries(&doc, SectionKind::Returns), vec![e(None, None, "The repeated strings.")]);
    assert_eq!(entries(&doc, SectionKind::Raises), vec![e(None, Some("ValueError"), "If a is negative.")]);
    // ty's indented doctest, dedented.
    assert_eq!(code_of(section(&doc, SectionKind::Example))[0].text, ">>> google(2, \"hi\")\n['hi', 'hi']");
    assert!(doc.body.is_empty(), "{:?}", doc.body);

    let doc = hover("ty", "rest");
    assert_eq!(entries(&doc, SectionKind::Parameters), vec![e(Some("path"), Some("str"), "Where the file is.")]);
    assert_eq!(entries(&doc, SectionKind::Returns), vec![e(None, Some("str"), "Its text.")]);
    assert_eq!(entries(&doc, SectionKind::Raises), vec![e(None, Some("OSError"), "When it can't be read.")]);
    // A leftover `.. note::` directive.
    assert_eq!(block_text(&section(&doc, SectionKind::Note).blocks), "Slow on network drives.");
}

#[test]
fn ty_reflows_hard_wrapped_lines() {
    let doc = hover("ty", "join");
    assert_eq!(
        text(&doc.summary),
        "Join two or more pathname components, inserting '/' as needed. If any component is an absolute path, all previous path components will be discarded. An empty last part will result in a path that ends with a separator."
    );
    let doc = hover("ty", "dumps");
    assert_eq!(text(&doc.summary), "Serialize `obj` to a JSON formatted `str`.".replace('`', ""));
    assert_eq!(doc.summary[1], Inline::Code("obj".into()));
    assert_eq!(doc.body.len(), 9);
}

// Pyright

#[test]
fn pyright_google() {
    let doc = hover("pyright", "google");
    let sig = doc.signature.as_ref().unwrap();
    assert!(sig.text.starts_with("def google("), "the (function) prefix goes: {}", sig.text);
    assert_eq!(text(&doc.summary), "Join things, Google style.");
    assert_eq!(
        entries(&doc, SectionKind::Parameters),
        vec![e(Some("a"), Some("int"), "How many times."), e(Some("b"), Some("str = \"x\""), "What to repeat.")]
    );
    assert_eq!(entries(&doc, SectionKind::Returns), vec![e(None, None, "The repeated strings.")]);
    assert_eq!(entries(&doc, SectionKind::Raises), vec![e(None, Some("ValueError"), "If a is negative.")]);
    let code = code_of(section(&doc, SectionKind::Example));
    // Pyright's unlabelled doctest fence is Python.
    assert_eq!((code[0].language.as_str(), code[0].text.as_str()), ("python", ">>> google(2, \"hi\")\n['hi', 'hi']"));
    assert!(doc.body.is_empty());
}

#[test]
fn pyright_rest() {
    let doc = hover("pyright", "rest");
    assert_eq!(text(&doc.summary), "Read a file, reST style.");
    // `:type path: str` merges into the parameter.
    assert_eq!(entries(&doc, SectionKind::Parameters), vec![e(Some("path"), Some("str"), "Where the file is.")]);
    assert_eq!(entries(&doc, SectionKind::Returns), vec![e(None, Some("str"), "Its text.")]);
    assert_eq!(entries(&doc, SectionKind::Raises), vec![e(None, Some("OSError"), "When it can't be read.")]);
}

#[test]
fn pyright_numpy() {
    let doc = hover("pyright", "make_moons");
    assert_eq!(text(&doc.summary), "Make two interleaving half circles.");
    // Pyright's `User Guide <sample_generators>` code: the role it dropped.
    assert_eq!(
        block_text(&doc.body),
        "A simple toy dataset to visualize clustering and classification algorithms. Read more in the User Guide."
    );
    let params = entries(&doc, SectionKind::Parameters);
    assert_eq!(
        params[0],
        e(
            Some("n_samples"),
            Some("int or tuple of shape (2,), dtype=int, default=100"),
            "If int, the total number of points generated. If two-element tuple, number of points in each of two moons."
        )
    );
    assert_eq!(params.len(), 4);
    assert_eq!(
        params[3].2,
        "Determines random number generation for dataset shuffling and noise. Pass an int for reproducible output across multiple function calls. See Glossary."
    );
    assert_eq!(entries(&doc, SectionKind::Returns).iter().map(|r| r.0.clone().unwrap()).collect::<Vec<_>>(), ["X", "y"]);
    assert_eq!(code_of(section(&doc, SectionKind::Example))[0].language, "python");
}

#[test]
fn pyright_kind_prefix_and_plain_paragraphs() {
    let doc = hover("pyright", "permutation");
    assert_eq!(doc.signature.unwrap().text, "def permutation(x: int) -> NDArray[long]");
    let doc = hover("pyright", "dumps");
    assert_eq!(doc.body.len(), 9);
    assert!(doc.sections.is_empty());
    // `\*indent\*` is text, not emphasis.
    assert!(block_text(&doc.body).contains("if *indent* is `None`".replace('`', "").as_str()));
}

// TypeScript (tsgo)

#[test]
fn tsgo_add() {
    let doc = hover("typescript", "add");
    assert_eq!(doc.signature.as_ref().unwrap().language, "typescript");
    assert_eq!(text(doc.deprecated.as_ref().unwrap()), "Use sum instead.");
    assert_eq!(doc.deprecated.as_ref().unwrap()[1], Inline::Code("sum".into()));
    assert_eq!(text(&doc.summary), "Adds two numbers.");
    assert_eq!(
        entries(&doc, SectionKind::Parameters),
        vec![e(Some("a"), Some("number"), "The first number."), e(Some("b"), Some("number"), "The second number.")]
    );
    assert_eq!(entries(&doc, SectionKind::Returns), vec![e(None, None, "The sum of a and b.")]);
    assert_eq!(entries(&doc, SectionKind::Raises), vec![e(None, Some("RangeError"), "When a result overflows.")]);
    let code = code_of(section(&doc, SectionKind::Example));
    assert_eq!((code[0].language.as_str(), code[0].text.as_str()), ("typescript", "add(1, 2) // 3"));
    let see = section(&doc, SectionKind::SeeAlso);
    let mut found = Vec::new();
    if let Some(Block::Paragraph(p)) = see.blocks.first() {
        links(p, &mut found);
    }
    assert_eq!(found[0].target, LinkTarget::Web("https://example.com/docs".into()));
    // The `Math.max` link to lib.es5.d.ts, at line 731 column 5.
    let math = all_links(&doc).into_iter().find(|l| text(&l.text) == "Math.max").unwrap();
    let LinkTarget::File { path, line, column } = math.target else { panic!("{math:?}") };
    assert!(path.ends_with("node_modules/@typescript/typescript-darwin-arm64/lib/lib.es5.d.ts"), "{path:?}");
    assert_eq!((line, column), (Some(731), Some(5)));
    assert_eq!(
        doc.sections.iter().map(|s| s.kind.clone()).collect::<Vec<_>>(),
        vec![SectionKind::Parameters, SectionKind::Returns, SectionKind::Raises, SectionKind::Example, SectionKind::SeeAlso]
    );
}

#[test]
fn tsgo_methods() {
    let doc = hover("typescript", "stringify");
    assert!(doc.signature.as_ref().unwrap().text.starts_with("JSON.stringify("));
    assert_eq!(
        entries(&doc, SectionKind::Parameters).iter().map(|p| p.1.clone().unwrap()).collect::<Vec<_>>(),
        ["any", "(this: any, key: string, value: any) => any", "string | number"]
    );
    assert_eq!(entries(&doc, SectionKind::Raises)[0].1.as_deref(), Some("TypeError"));
    let doc = hover("typescript", "map");
    assert_eq!(
        entries(&doc, SectionKind::Parameters)[1],
        e(
            Some("thisArg"),
            Some("any"),
            "An object to which the this keyword can refer in the callbackfn function. If thisArg is omitted, undefined is used as the this value."
        )
    );
}

// gopls

#[test]
fn gopls_greet() {
    let doc = hover("gopls", "Greet");
    assert_eq!(doc.signature.as_ref().unwrap().text, "func Greet(name string) string");
    assert_eq!(text(&doc.summary), "Greet returns a greeting for name.");
    // `For example:` becomes the section's label.
    assert_eq!(block_text(&doc.body), "It trims spaces first.\nSee strings.TrimSpace for what counts as space.");
    let code = code_of(section(&doc, SectionKind::Example));
    assert_eq!((code[0].language.as_str(), code[0].text.as_str()), ("go", "Greet(\" Ada \") // \"Hello, Ada\""));
    let link = doc.docs_link.as_ref().unwrap();
    assert_eq!(link.target, LinkTarget::Web("https://pkg.go.dev/sample#Greet".into()));
    assert_eq!(text(&link.text), "main.Greet on pkg.go.dev");
    assert!(all_links(&doc).iter().any(|l| l.target == LinkTarget::Web("https://pkg.go.dev/strings#TrimSpace".into())));
}

#[test]
fn gopls_escapes_and_rules() {
    let doc = hover("gopls", "Split");
    assert!(block_text(&doc.body).contains("It is equivalent to [SplitN] with a count of -1."));
    assert!(!doc.body.iter().any(|b| matches!(b, Block::Rule)));
    assert_eq!(doc.docs_link.unwrap().target, LinkTarget::Web("https://pkg.go.dev/strings#Split".into()));
}

// clangd

#[test]
fn clangd_add() {
    let doc = hover("clangd", "add");
    assert_eq!(doc.signature.as_ref().unwrap().text, "int add(int a, int b)");
    assert_eq!(text(doc.deprecated.as_ref().unwrap()), "Use add64.");
    assert_eq!(text(&doc.summary), "Adds two numbers.");
    let params = &section(&doc, SectionKind::Parameters).entries;
    assert_eq!((params[0].name.as_deref(), params[0].ty.as_deref(), params[0].tags.len()), (Some("a"), Some("int"), 0));
    assert_eq!(
        (params[1].name.as_deref(), params[1].ty.as_deref(), params[1].tags.clone()),
        (Some("b"), Some("int"), vec!["in".to_string()])
    );
    assert_eq!(block_text(&params[1].description), "The second number.");
    assert_eq!(entries(&doc, SectionKind::Returns), vec![e(None, Some("int"), "The sum.")]);
    assert_eq!(block_text(&section(&doc, SectionKind::Note).blocks), "Overflow is undefined.");
    // `\- one` / `\- two`, restored as a list.
    assert_eq!(doc.body.len(), 2);
    assert_eq!(block_text(&doc.body[..1]), "Longer description with code and a list:");
    let Block::List { ordered: false, items } = &doc.body[1] else { panic!("{:?}", doc.body) };
    assert_eq!(items.iter().map(|i| block_text(i)).collect::<Vec<_>>(), ["one", "two"]);
}

#[test]
fn clangd_provided_by() {
    let doc = hover("clangd", "printf");
    assert_eq!(doc.provided_by.as_deref(), Some("<stdio.h>"));
    assert_eq!(doc.signature.unwrap().text, "int printf(const char *restrict, ...)");
    assert!(doc.summary.is_empty() && doc.body.is_empty() && doc.sections.is_empty());
    let doc = hover("clangd", "strlen");
    assert_eq!(doc.provided_by.as_deref(), Some("<string.h>"));
    // clangd's facts aren't the summary.
    assert!(doc.summary.is_empty());
    assert_eq!(block_text(&section(&doc, SectionKind::Other("Details".into())).blocks), "Value = 1");
}

#[test]
fn clangd_doxygen_forms() {
    let md = "### function `f`  \n\n---\n→ `void`  \n\n\\brief Does f.  \nSee \\c other and \\b bold.  \n@tparam T The type.  \n@param[in,out] buf The buffer,  \nwhich continues.  \n@retval 0 Success.  \n@throws std::bad_alloc When out of memory.  \n@code{.cpp}  \nf(x);  \n@endcode  \n@sa g  \n\n---\n```cpp\nvoid f(char *buf)\n```";
    let doc = from_hover(&json!({"kind": "markdown", "value": md}), Source::Clangd, "cpp");
    assert_eq!(doc.signature.as_ref().unwrap().text, "void f(char *buf)");
    assert_eq!(text(&doc.summary), "Does f.");
    assert_eq!(
        doc.body,
        vec![Block::Paragraph(vec![
            Inline::Text("See ".into()),
            Inline::Code("other".into()),
            Inline::Text(" and ".into()),
            Inline::Strong(vec![Inline::Text("bold".into())]),
            Inline::Text(".".into())
        ])]
    );
    let buf = &section(&doc, SectionKind::Parameters).entries[0];
    assert_eq!(
        (buf.name.as_deref(), buf.ty.as_deref(), buf.tags.clone()),
        (Some("buf"), Some("char *"), vec!["in".to_string(), "out".to_string()])
    );
    assert_eq!(block_text(&buf.description), "The buffer, which continues.");
    assert_eq!(entries(&doc, SectionKind::TypeParameters), vec![e(Some("T"), None, "The type.")]);
    assert_eq!(entries(&doc, SectionKind::Returns), vec![e(Some("0"), None, "Success.")]);
    assert_eq!(entries(&doc, SectionKind::Raises), vec![e(None, Some("std::bad_alloc"), "When out of memory.")]);
    let code = code_of(section(&doc, SectionKind::Example));
    assert_eq!((code[0].language.as_str(), code[0].text.as_str()), ("cpp", "f(x);"));
    assert_eq!(block_text(&section(&doc, SectionKind::SeeAlso).blocks), "g");
}

// rust-analyzer

fn ra(name: &str) -> Doc {
    from_hover(&contents(RUST_ANALYZER, None, name), Source::RustAnalyzer, "rust")
}

#[test]
fn rust_analyzer_rustdoc_sections() {
    let doc = ra("add");
    assert_eq!(doc.signature.as_ref().unwrap().text, "pub fn add(a: u32, b: u32) -> u32");
    assert_eq!(doc.provided_by.as_deref(), Some("ra_sample"));
    assert_eq!(text(&doc.summary), "Adds two numbers.");
    // `# Arguments` as a `* \`a\` - …` list.
    assert_eq!(
        entries(&doc, SectionKind::Parameters),
        vec![e(Some("a"), Some("u32"), "The first number."), e(Some("b"), Some("u32"), "The second number.")]
    );
    assert_eq!(block_text(&section(&doc, SectionKind::Panics).blocks), "Panics when the sum overflows.");
    assert_eq!(code_of(section(&doc, SectionKind::Example))[0].language, "rust");
    // An intra-doc link rust-analyzer couldn't resolve stays text.
    assert!(block_text(&doc.body).contains("See u32::checked_add for"));
    assert!(all_links(&doc).is_empty());

    let doc = ra("unwrap");
    assert_eq!(doc.provided_by.as_deref(), Some("core::option::Option"));
    assert_eq!(doc.signature.as_ref().unwrap().text, "impl<T> Option<T>\npub const fn unwrap(self) -> T");
    assert_eq!(entries(&doc, SectionKind::TypeParameters), vec![e(Some("T"), Some("i32"), "")]);
    assert!(text(&doc.summary).starts_with("Returns the contained Some value"));
    assert_eq!(code_of(section(&doc, SectionKind::Example)).len(), 2);
    // Reference-style links resolve through their definitions.
    let unwrap_or = all_links(&doc).into_iter().find(|l| text(&l.text) == "unwrap_or").unwrap();
    assert_eq!(unwrap_or.target, LinkTarget::Web("https://doc.rust-lang.org/stable/core/option/enum.Option.html#method.unwrap_or".into()));

    let doc = ra("from_utf8");
    // rustdoc's `# Errors` is prose: free blocks of the Raises section.
    let errors = section(&doc, SectionKind::Raises);
    assert!(errors.entries.is_empty() && block_text(&errors.blocks).starts_with("Returns Err if the slice"));
    // An unknown heading stays in the body.
    let doc = ra("push");
    assert!(doc.body.iter().any(|b| matches!(b, Block::Heading { content, .. } if text(content) == "Time complexity")));
}

// jdtls

fn jdtls(name: &str) -> Doc {
    from_hover(&contents(JDTLS, None, name), Source::Jdtls, "java")
}

#[test]
fn jdtls_javadoc_lists() {
    let doc = jdtls("substring");
    assert_eq!(doc.signature.as_ref().unwrap().language, "java");
    assert_eq!(doc.provided_by.as_deref(), Some("Java 21 (module: java.base)"));
    assert!(text(&doc.summary).starts_with("Returns a string that is a substring"));
    assert_eq!(entries(&doc, SectionKind::Parameters), vec![e(Some("beginIndex"), Some("int"), "the beginning index, inclusive.")]);
    assert_eq!(entries(&doc, SectionKind::Returns), vec![e(None, None, "the specified substring.")]);
    assert_eq!(entries(&doc, SectionKind::Raises)[0].1.as_deref(), Some("IndexOutOfBoundsException"));
    let see = all_links(&doc).into_iter().find(|l| text(&l.text) == "String.substring(int, int)").unwrap();
    assert_eq!(see.target, LinkTarget::File { path: "/Users/me/project/src/main/java/String.java".into(), line: Some(1890), column: None });
    // `Examples:` keeps its code; the tag list after it isn't swallowed.
    assert_eq!(code_of(section(&doc, SectionKind::Example)).len(), 1);

    let doc = jdtls("dl_form");
    assert_eq!(
        entries(&doc, SectionKind::Parameters),
        vec![e(Some("a"), Some("int"), "the first number"), e(Some("b"), Some("int"), "the second number")]
    );
    assert_eq!(entries(&doc, SectionKind::Raises), vec![e(None, Some("ArithmeticException"), "on overflow")]);
    assert_eq!(block_text(&section(&doc, SectionKind::Other("Since".into())).blocks), "1.2");
}

// Shapes and edge cases

#[test]
fn plaintext_is_kept_verbatim() {
    let raw = "def f(x):\n    Returns *x*  as_is\n\n        indented # not a heading";
    let doc = from_markup(&Markup::PlainText(raw.into()), Source::Ty, "python");
    assert_eq!(doc.body, vec![Block::Preformatted(raw.into())]);
    assert!(doc.signature.is_none() && doc.summary.is_empty());
    // ty's plaintext hover: signature, a 45-dash line, the docstring.
    let hover = json!({"kind": "plaintext", "value": format!("def f(x: int) -> int\n{}\nDoes *f*.\n  Indented.", "-".repeat(45))});
    let doc = from_hover(&hover, Source::Ty, "python");
    assert_eq!(doc.signature, Some(CodeBlock { language: "python".into(), text: "def f(x: int) -> int".into() }));
    assert_eq!(doc.body, vec![Block::Preformatted("Does *f*.\n  Indented.".into())]);
    // Pyright's: `(function) …`, a blank line, the docstring.
    let doc = from_hover(&json!({"kind": "plaintext", "value": "(function) def f() -> None\n\nDocs."}), Source::Pyright, "python");
    assert_eq!(doc.signature.unwrap().text, "def f() -> None");
    assert_eq!(doc.body, vec![Block::Preformatted("Docs.".into())]);
}

#[test]
fn marked_strings_and_arrays() {
    let doc = from_hover(&json!([{"language": "rust", "value": "fn f()"}, "Does *f*."]), Source::Other, "rust");
    assert_eq!(doc.signature, Some(CodeBlock { language: "rust".into(), text: "fn f()".into() }));
    assert_eq!(doc.summary, vec![Inline::Text("Does ".into()), Inline::Emphasis(vec![Inline::Text("f".into())]), Inline::Text(".".into())]);
    let doc = from_hover(&json!("plain **markdown** string"), Source::Other, "");
    assert_eq!(text(&doc.summary), "plain markdown string");
    assert!(from_hover(&json!(null), Source::Other, "").is_empty());
    assert!(from_hover(&json!({"kind": "markdown", "value": ""}), Source::Other, "").is_empty());
}

#[test]
fn fences() {
    // A four-backtick fence holding a three-backtick one.
    let md = "Text.\n\n````md\n```py\nx = 1\n```\n````\n\n~~~\nplain tilde\n~~~\n\nAfter.";
    let doc = from_markup(&Markup::Markdown(md.into()), Source::Other, "go");
    assert_eq!(doc.body[0], Block::Code(CodeBlock { language: "md".into(), text: "```py\nx = 1\n```".into() }));
    assert_eq!(doc.body[1], Block::Code(CodeBlock { language: "go".into(), text: "plain tilde".into() }));
    assert_eq!(block_text(&doc.body[2..]), "After.");
    // An unterminated fence runs to the end.
    let doc = from_markup(&Markup::Markdown("Text.\n\n```rust\nfn f() {}\n\nstill code".into()), Source::Other, "");
    assert_eq!(doc.body, vec![Block::Code(CodeBlock { language: "rust".into(), text: "fn f() {}\n\nstill code".into() })]);
    // gopls's tab-indented code without `For example:` stays in the body, in Go.
    let doc = from_markup(&Markup::Markdown("Doc.\n\n\tx := 1\n\tif x {\n\t\ty()\n\t}\n\nMore.".into()), Source::Gopls, "go");
    assert_eq!(doc.body[0], Block::Code(CodeBlock { language: "go".into(), text: "x := 1\nif x {\n\ty()\n}".into() }));
}

#[test]
fn unsafe_links_stay_text() {
    let md = "[run](command:_typescript.openJsDocLink?%5B%5D) [x](javascript:alert(1)) [d](data:text/html,hi) [rel](./other.md) [ok](https://a.b)";
    let doc = from_markup(&Markup::Markdown(md.into()), Source::TypeScript, "typescript");
    assert_eq!(text(&doc.summary), "run x d rel ok");
    let found = all_links(&doc);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].target, LinkTarget::Web("https://a.b".into()));
}

#[test]
fn entities_only_in_prose() {
    let md = "a&nbsp;&lt;b&gt; &amp; `x &lt; y` &#39;q&#x27;\n\n```\nif a &lt; b &amp;&amp; c\n```";
    let doc = from_markup(&Markup::Markdown(md.into()), Source::Other, "c");
    assert_eq!(doc.summary, vec![Inline::Text("a\u{a0}<b> & ".into()), Inline::Code("x &lt; y".into()), Inline::Text(" 'q'".into())]);
    assert_eq!(doc.body, vec![Block::Code(CodeBlock { language: "c".into(), text: "if a &lt; b &amp;&amp; c".into() })]);
}

#[test]
fn html_subset() {
    let md = "Use <code>f()</code>, <b>bold</b> and <em>it</em><br>next line; List&lt;T&gt; and Map<K> stay; <span>kept</span> <!-- gone -->\n\n<pre>\nraw &lt;code&gt;\n</pre>\n\n<p>Para <i>html</i></p>";
    let doc = from_markup(&Markup::Markdown(md.into()), Source::Other, "java");
    assert_eq!(
        doc.summary,
        vec![
            Inline::Text("Use ".into()),
            Inline::Code("f()".into()),
            Inline::Text(", ".into()),
            Inline::Strong(vec![Inline::Text("bold".into())]),
            Inline::Text(" and ".into()),
            Inline::Emphasis(vec![Inline::Text("it".into())]),
            Inline::LineBreak,
            Inline::Text("next line; List<T> and Map<K> stay; kept".into()),
        ]
    );
    assert_eq!(doc.body[0], Block::Code(CodeBlock { language: "java".into(), text: "raw <code>".into() }));
    assert_eq!(block_text(&doc.body[1..]), "Para html");
}

#[test]
fn markdown_blocks() {
    let md = "Summary.\n\n# Heading\n\n1. one\n2. two\n   - nested\n\n> quoted *text*\n\n| a | b |\n|---|---|\n| 1 | `2` |\n\nline one\\\nline two  \nline three\nsoft";
    let doc = from_markup(&Markup::Markdown(md.into()), Source::Other, "");
    assert_eq!(doc.body[0], Block::Heading { level: 1, content: vec![Inline::Text("Heading".into())] });
    let Block::List { ordered: true, items } = &doc.body[1] else { panic!() };
    assert!(matches!(&items[1][1], Block::List { ordered: false, .. }));
    assert!(matches!(&doc.body[2], Block::Quote(q) if q.len() == 1));
    assert_eq!(
        doc.body[3],
        Block::Table {
            header: vec![vec![Inline::Text("a".into())], vec![Inline::Text("b".into())]],
            rows: vec![vec![vec![Inline::Text("1".into())], vec![Inline::Code("2".into())]]]
        }
    );
    assert_eq!(
        doc.body[4],
        Block::Paragraph(vec![
            Inline::Text("line one".into()),
            Inline::LineBreak,
            Inline::Text("line two".into()),
            Inline::LineBreak,
            Inline::Text("line three soft".into())
        ])
    );
}

#[test]
fn huge_docs_are_capped() {
    let paragraph = "word ".repeat(40);
    let mut md = String::from("```python\ndef f()\n```\n\n");
    while md.len() < 300_000 {
        md.push_str(&paragraph);
        md.push_str("\n\n```python\nx = 1\n```\n\n");
    }
    let doc = from_hover(&json!({"kind": "markdown", "value": md}), Source::Pyright, "python");
    let size: usize = doc.body.iter().map(|b| block_text(std::slice::from_ref(b)).len()).sum();
    assert!(size < cap::LIMIT && size > cap::LIMIT / 2, "{size}");
    assert_eq!(doc.body.last(), Some(&Block::Paragraph(vec![Inline::Text("…".into())])));
    // Every code block is whole.
    assert!(doc.body.iter().all(|b| !matches!(b, Block::Code(c) if c.text != "x = 1")));
}

#[test]
fn google_and_numpy_variants() {
    let md = "Summary.\n\nArgs:  \n&nbsp;&nbsp;&nbsp;&nbsp;x (int): The x.  \n&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;More about x.  \n&nbsp;&nbsp;&nbsp;&nbsp;\\*args: Extra.\n\nYields:  \n&nbsp;&nbsp;&nbsp;&nbsp;int: Numbers.\n\nNote:  \n&nbsp;&nbsp;&nbsp;&nbsp;Be careful.\n\nAttributes:  \n&nbsp;&nbsp;&nbsp;&nbsp;size: The size.";
    let doc = from_markup(&Markup::Markdown(md.into()), Source::Pyright, "python");
    assert_eq!(
        entries(&doc, SectionKind::Parameters),
        vec![e(Some("x"), Some("int"), "The x. More about x."), e(Some("*args"), None, "Extra.")]
    );
    assert_eq!(entries(&doc, SectionKind::Yields), vec![e(None, Some("int"), "Numbers.")]);
    assert_eq!(block_text(&section(&doc, SectionKind::Note).blocks), "Be careful.");
    assert_eq!(entries(&doc, SectionKind::Other("Attributes".into())), vec![e(Some("size"), None, "The size.")]);
    assert!(doc.body.is_empty());

    let md = "Summary.\n\nRaises\n------\nValueError\n&nbsp;&nbsp;&nbsp;&nbsp;If bad.\n\nSee Also\n--------\nother : Does other things.";
    let doc = from_markup(&Markup::Markdown(md.into()), Source::Pyright, "python");
    assert_eq!(entries(&doc, SectionKind::Raises), vec![e(None, Some("ValueError"), "If bad.")]);
    assert_eq!(block_text(&section(&doc, SectionKind::SeeAlso).blocks), "other : Does other things.");
}

#[test]
fn epytext_and_admonitions() {
    let md = "Summary.\n\n@param x: The x.  \n@type x: int  \n@return: The result.  \n@rtype: str  \n@raise KeyError: Missing.\n\n**Deprecated since version 1.2:**  \nUse g.\n\n**Warning:**  \nCareful.";
    let doc = from_markup(&Markup::Markdown(md.into()), Source::Ty, "python");
    assert_eq!(entries(&doc, SectionKind::Parameters), vec![e(Some("x"), Some("int"), "The x.")]);
    assert_eq!(entries(&doc, SectionKind::Returns), vec![e(None, Some("str"), "The result.")]);
    assert_eq!(entries(&doc, SectionKind::Raises), vec![e(None, Some("KeyError"), "Missing.")]);
    assert_eq!(text(doc.deprecated.as_ref().unwrap()), "Since version 1.2. Use g.");
    assert_eq!(block_text(&section(&doc, SectionKind::Warning).blocks), "Careful.");
    let doc = from_markup(
        &Markup::Markdown("Summary.\n\n.. deprecated:: 2.0\n   Use h.\n\n.. versionadded:: 1.1".into()),
        Source::Pyright,
        "python",
    );
    assert_eq!(text(doc.deprecated.as_ref().unwrap()), "Since version 2.0. Use h.");
    assert_eq!(block_text(&section(&doc, SectionKind::Other("Added".into())).blocks), "Version 1.1.");
}

#[test]
fn go_deprecated_paragraph() {
    let doc = from_markup(&Markup::Markdown("F does f.\n\nDeprecated: Use G instead.".into()), Source::Gopls, "go");
    assert_eq!(text(doc.deprecated.as_ref().unwrap()), "Use G instead.");
    assert!(doc.body.is_empty());
}

#[test]
fn unrecognised_content_stays_in_the_body() {
    let md = "Summary.\n\nSome: thing here.\n\n### Custom\n\nText under it.";
    let doc = from_markup(&Markup::Markdown(md.into()), Source::Other, "");
    assert!(doc.sections.is_empty());
    assert_eq!(block_text(&doc.body), "Some: thing here.\nCustom\nText under it.");
}

#[test]
fn public_link_helpers() {
    assert_eq!(parse_link_fragment("L5,2"), (Some(5), Some(2)));
    assert_eq!(link_target("command:x"), None);
}

#[test]
fn ty_note_inside_an_entry_stays_there() {
    let md = "S.\n\n## Parameters\n**x**: `int`  \nThe x.\n\n**Note:**  \nOnly positive.\n\n**y**: `str`  \nThe y.";
    let doc = from_markup(&Markup::Markdown(md.into()), Source::Ty, "python");
    assert_eq!(
        entries(&doc, SectionKind::Parameters),
        vec![e(Some("x"), Some("int"), "The x.\nNote:\nOnly positive."), e(Some("y"), Some("str"), "The y.")]
    );
    assert_eq!(doc.sections.len(), 1);
}

/// Every captured reply lifts with a signature and without markup leaking
/// into text: no `*@tag*`, `&nbsp;`, `\_`, fence markers or `:role:`.
#[test]
fn no_markup_leaks_from_any_reply() {
    let mut replies: Vec<(Source, &str, Value)> = Vec::new();
    let all: Value = serde_json::from_str(HOVERS).unwrap();
    for (server, capture) in all.as_object().unwrap() {
        let (source, language) = match server.as_str() {
            "ty" => (Source::Ty, "python"),
            "pyright" => (Source::Pyright, "python"),
            "typescript" => (Source::TypeScript, "typescript"),
            "gopls" => (Source::Gopls, "go"),
            _ => (Source::Clangd, "c"),
        };
        for hover in capture["hovers"].as_object().unwrap().values() {
            replies.push((source, language, hover["contents"].clone()));
        }
    }
    for (json, source, language) in [(RUST_ANALYZER, Source::RustAnalyzer, "rust"), (JDTLS, Source::Jdtls, "java")] {
        let all: Value = serde_json::from_str(json).unwrap();
        for hover in all["hovers"].as_object().unwrap().values() {
            replies.push((source, language, hover["contents"].clone()));
        }
    }
    assert_eq!(replies.len(), 28);
    for (source, language, contents) in replies {
        let doc = from_hover(&contents, source, language);
        assert!(doc.signature.is_some(), "{source:?} {contents}");
        let mut prose = text(&doc.summary) + "\n" + &block_text(&doc.body);
        for s in &doc.sections {
            prose += &block_text(&s.blocks.iter().filter(|b| !matches!(b, Block::Code(_))).cloned().collect::<Vec<_>>());
            for entry in &s.entries {
                prose += &block_text(&entry.description);
            }
        }
        for leak in ["*@", "&nbsp;", "\\_", "```", ":ref:", ":term:", "\u{a0}"] {
            assert!(!prose.contains(leak), "{leak:?} in {source:?}: {prose}");
        }
    }
}

/// No input panics: every reply's Markdown cut at many points (mid-fence,
/// mid-tag, mid-entity), plus odd snippets, through every source.
#[test]
fn never_panics() {
    let mut texts: Vec<String> = vec![
        "**".into(),
        "`".into(),
        "<".into(),
        "&#;".into(),
        "&#x110000;".into(),
        "[a](".into(),
        ":param".into(),
        "@param[".into(),
        "*@param* {".into(),
        "\\".into(),
        "İstanbul For example:\n\n\tx".into(),
        "Args:\n  é (ü): ö".into(),
        "→ `".into(),
        "<code>unclosed <b>".into(),
        "</b></code>".into(),
        ".. ::".into(),
        "**:**".into(),
        "- **Parameters:**\n  - ".into(),
        "```\n".into(),
        "~~~~\n~~~".into(),
        "| a |\n|---|\n".into(),
        "`T` = `".into(),
        "@code\n@endcode".into(),
        "\\c".into(),
    ];
    let all: Value = serde_json::from_str(HOVERS).unwrap();
    for capture in all.as_object().unwrap().values() {
        for hover in capture["hovers"].as_object().unwrap().values() {
            texts.push(hover["contents"]["value"].as_str().unwrap_or("").to_string());
        }
    }
    let sources = [
        Source::Ty,
        Source::Pyright,
        Source::TypeScript,
        Source::Gopls,
        Source::Clangd,
        Source::RustAnalyzer,
        Source::Jdtls,
        Source::Other,
    ];
    for text in &texts {
        let cuts: Vec<usize> = text.char_indices().map(|(i, _)| i).step_by(5).chain([text.len()]).collect();
        for cut in cuts {
            for source in sources {
                let _ = from_markup(&Markup::Markdown(text[..cut].to_string()), source, "python");
            }
        }
        for source in sources {
            let _ = from_markup(&Markup::PlainText(text.clone()), source, "c");
        }
    }
}

// Math (reST `.. math::` and `:math:`), named links and a repeated call line,
// from PyTorch's `torch.randn` as ty and Pyright send it.
#[test]
fn torch_math_and_named_links() {
    let fixtures: Value = serde_json::from_str(TORCH).unwrap();
    let doc = from_hover(&fixtures["ty"]["hovers"]["randn"]["contents"], Source::Ty, "python");
    // The docstring's own call line goes: the signature band shows the call.
    assert!(text(&doc.summary).starts_with("Returns a tensor filled with random numbers"), "{:?}", text(&doc.summary));
    let maths: Vec<&String> = doc.body.iter().filter_map(|b| if let Block::Math(m) = b { Some(m) } else { None }).collect();
    assert_eq!(maths.len(), 3, "{:#?}", doc.body);
    assert_eq!(maths[0], r"\text{out}_{i} \sim \mathcal{N}(0, 1)");
    assert!(maths[2].contains(r"\operatorname{Re}") && maths[2].contains('\n'));
    // Inline `:math:` spans.
    let inline: Vec<String> = doc
        .body
        .iter()
        .filter_map(|b| if let Block::Paragraph(p) = b { Some(p) } else { None })
        .flatten()
        .filter_map(|i| if let Inline::Math(m) = i { Some(m.clone()) } else { None })
        .collect();
    assert_eq!(inline, vec![r"(\operatorname{Re})", r"(\operatorname{Im})", r"\text{out}_i"]);
    // `complex normal distribution`_ links to its target, and the target line goes.
    let link = all_links(&doc).into_iter().find(|l| text(&l.text) == "complex normal distribution").expect("named link");
    assert_eq!(link.target, LinkTarget::Web("https://en.wikipedia.org/wiki/Complex_normal_distribution".into()));
    assert!(!block_text(&doc.body).contains(".. _"), "{}", block_text(&doc.body));
    assert!(!block_text(&doc.body).contains("distribution_"));
    // Pyright drops the math blocks but keeps inline TeX in code spans.
    let doc = from_hover(&fixtures["pyright"]["hovers"]["randn"]["contents"], Source::Pyright, "python");
    assert!(text(&doc.summary).starts_with("Returns a tensor"), "{:?}", text(&doc.summary));
    let inline = doc
        .body
        .iter()
        .filter_map(|b| if let Block::Paragraph(p) = b { Some(p) } else { None })
        .flatten()
        .filter(|i| matches!(i, Inline::Math(_)))
        .count();
    assert_eq!(inline, 3);
}
