use super::*;

fn page(body: &str) -> Doc {
    parse(&format!("<!doctype html>\n<meta charset=\"utf-8\">\n<title>A page</title>\n<script src=\"explainer.js\"></script>\n{body}"))
}

fn t(s: &str) -> Inline {
    Inline::Text(s.into())
}

fn para(inlines: Inlines) -> Block {
    Block::Paragraph { kind: ParagraphKind::Plain, inlines }
}

/// The inlines of a page that is one paragraph.
fn only_paragraph(body: &str) -> Inlines {
    match page(body).blocks.as_slice() {
        [Block::Paragraph { inlines, .. }] => inlines.clone(),
        other => panic!("not one paragraph: {other:#?}"),
    }
}

fn link(href: &str, kind: LinkKind, text: &str) -> Inline {
    Inline::Link { href: href.into(), kind, inlines: vec![t(text)] }
}

fn reference(id: &str, text: &str) -> Inline {
    link(&format!("#{id}"), LinkKind::Ref { id: id.into() }, text)
}

const NUMBERED: &str = r##"<header>
  <p class="kicker">Lesson · area</p>
  <h1>The <b>title</b></h1>
  <p class="byline">By $x$.</p>
</header>
<p>Refs: <a href="#two"></a>, <a href="#fig-b"></a>, <a href="#sub"></a>, <a href="#def"></a>, <a href="#ans"></a>, <a href="#nowhere"></a>, <a href="#two">own text</a>.</p>
<section id="one"><h2>One</h2>
<figure id="fig-a"><script>figure(f => { f.rect(0, 0, 1, 1); });</script></figure>
<figure id="fig-b"><script>figure(f => {});</script><figcaption>B</figcaption></figure>
</section>
<section id="unheaded"><p>No h2: not numbered.</p></section>
<section id="two"><h2>Two</h2>
<h3 id="sub">tanh: why $1 - o^2$</h3>
<aside class="definition" id="def"><h4>Definition: [[Gradient|gradient]]</h4><p>x</p></aside>
<details id="ans"><summary>Answer</summary>
<figure id="fig-c"><table><tr><td>1</td></tr></table><figcaption>C</figcaption></figure>
<figure><script>figure(f => {});</script></figure>
</details>
</section>
<div class="card"><section id="nested"><h2>Nested</h2></section></div>
<section id="three"><h2>Three</h2></section>
<script>const shared = 1;</script>
"##;

#[test]
fn the_header_title_and_scripts() {
    let doc = parse(&format!(
        "<!doctype html>\n<meta charset=\"utf-8\">\n<title>  The   page\n</title>\n<script src=\"explainer.js\"></script>\n<script src=\"components.js\"></script>\n{NUMBERED}"
    ));
    assert_eq!(doc.title, "The page");
    assert_eq!(doc.kicker, Some(vec![t("Lesson · area")]));
    assert_eq!(doc.heading, Some(vec![t("The "), Inline::Bold(vec![t("title")])]));
    assert_eq!(doc.byline, Some(vec![t("By "), Inline::Math("x".into()), t(".")]));
    assert!(doc.uses_components);
    assert_eq!(doc.page_script.as_deref(), Some("const shared = 1;"));
    assert!(!page("<p>x</p>").uses_components);
    assert_eq!(page("<p>x</p>").page_script, None);
}

#[test]
fn sections_and_figures_are_numbered_as_the_runtime_does() {
    let doc = page(NUMBERED);
    let mut sections = Vec::new();
    let mut figures = Vec::new();
    doc.visit(&mut |b| match b {
        Block::Section { id, number, .. } => sections.push((id.clone().unwrap_or_default(), *number)),
        Block::Figure(f) => figures.push((f.id.clone(), f.index, f.number)),
        _ => {}
    });
    assert_eq!(
        sections,
        [("one".into(), Some(1)), ("unheaded".into(), None), ("two".into(), Some(2)), ("nested".into(), None), ("three".into(), Some(3))]
    );
    assert_eq!(
        figures,
        [(Some("fig-a".into()), 0, None), (Some("fig-b".into()), 1, Some(1)), (Some("fig-c".into()), 2, Some(2)), (None, 3, None)]
    );
    let Block::Section { title, .. } = &doc.blocks[1] else { panic!() };
    assert_eq!(title, &vec![t("One")]);

    let labels: Vec<(&str, &str)> = doc.labels.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(
        labels,
        [
            ("ans", "Answer"),
            ("def", "Definition: gradient"),
            ("fig-b", "Figure 1"),
            ("fig-c", "Figure 2"),
            ("one", "Section 1"),
            ("sub", "tanh: why $1 - o^2$"),
            ("three", "Section 3"),
            ("two", "Section 2")
        ]
    );

    // Each figure program, in page order, with its figure's place.
    let scripts: Vec<(usize, Option<usize>, bool)> =
        doc.figures.iter().map(|s| (s.figure, s.number, s.script.contains("figure("))).collect();
    assert_eq!(scripts, [(0, None, true), (1, Some(1), true), (3, None, true)]);
    let mut contents = Vec::new();
    doc.visit(&mut |b| {
        if let Block::Figure(f) = b {
            contents.push(match &f.content {
                FigureContent::Program(i) => format!("program {i}"),
                FigureContent::Table(_) => "table".into(),
                _ => "other".into(),
            });
        }
    });
    assert_eq!(contents, ["program 0", "program 1", "table", "program 2"]);
}

#[test]
fn empty_references_show_their_labels() {
    let doc = page(NUMBERED);
    let Block::Paragraph { inlines, .. } = &doc.blocks[0] else { panic!("{:#?}", doc.blocks[0]) };
    assert_eq!(
        inlines,
        &vec![
            t("Refs: "),
            reference("two", "Section 2"),
            t(", "),
            reference("fig-b", "Figure 1"),
            t(", "),
            Inline::Link {
                href: "#sub".into(),
                kind: LinkKind::Ref { id: "sub".into() },
                inlines: vec![t("tanh: why "), Inline::Math("1 - o^2".into())]
            },
            t(", "),
            reference("def", "Definition: gradient"),
            t(", "),
            reference("ans", "Answer"),
            t(", "),
            reference("nowhere", "#nowhere"),
            t(", "),
            reference("two", "own text"),
            t("."),
        ]
    );
}

#[test]
fn a_label_is_the_first_60_characters() {
    let long = "a".repeat(70);
    let doc = page(&format!(
        "<aside class=\"checkpoint\" id=\"cp\"><p>  {long}</p></aside><details id=\"d\"><summary> </summary><p>x</p></details>"
    ));
    assert_eq!(doc.labels.get("cp").map(String::len), Some(60));
    assert!(!doc.labels.contains_key("d"), "an empty label isn't one");
}

#[test]
fn every_inline_kind() {
    let inlines = only_paragraph(
        r#"<p>a <b class="blue">b</b> <strong>s</strong> <i>i</i> <em class="pink">e</em> <code>c  d</code> <span class="green">g</span> <span>plain</span> x<sub>1</sub>y<sup>2</sup> <kbd>K</kbd> <s>no</s> <u>yes</u><br>
  <term-link term="upstream gradient">upstream</term-link> <term-link>local  term</term-link> <a href="https://x.org">web</a> <a href="Notes/A.md">vault</a> <code class="red">r</code></p>"#,
    );
    assert_eq!(
        inlines,
        vec![
            t("a "),
            Inline::Colour(Colour::Blue, vec![Inline::Bold(vec![t("b")])]),
            t(" "),
            Inline::Bold(vec![t("s")]),
            t(" "),
            Inline::Italic(vec![t("i")]),
            t(" "),
            Inline::Colour(Colour::Pink, vec![Inline::Italic(vec![t("e")])]),
            t(" "),
            Inline::Code(vec![t("c d")]),
            t(" "),
            Inline::Colour(Colour::Green, vec![t("g")]),
            t(" plain x"),
            Inline::Sub(vec![t("1")]),
            t("y"),
            Inline::Sup(vec![t("2")]),
            t(" "),
            Inline::Kbd(vec![t("K")]),
            t(" "),
            Inline::Strike(vec![t("no")]),
            t(" "),
            Inline::Underline(vec![t("yes")]),
            Inline::Break,
            Inline::Term { term: "upstream gradient".into(), inlines: vec![t("upstream")] },
            t(" "),
            Inline::Term { term: "local term".into(), inlines: vec![t("local term")] },
            t(" "),
            link("https://x.org", LinkKind::Web, "web"),
            t(" "),
            link("Notes/A.md", LinkKind::Vault, "vault"),
            t(" "),
            Inline::Colour(Colour::Red, vec![Inline::Code(vec![t("r")])]),
        ]
    );
}

#[test]
fn whitespace_collapses_as_in_html() {
    assert_eq!(
        only_paragraph("<p>\n   Hello\n\n   <b> world </b>  again  \n</p>"),
        vec![t("Hello "), Inline::Bold(vec![t("world ")]), t("again")]
    );
    assert_eq!(only_paragraph("<p>before  <br>\n   after <b> </b></p>"), vec![t("before"), Inline::Break, t("after")]);
    assert_eq!(only_paragraph("<p>a\u{a0}\u{a0}b</p>"), vec![t("a\u{a0}\u{a0}b")], "no-break spaces stay");
    // Bare text beside blocks is a paragraph of its own.
    let doc = page("<section><h2>S</h2>\n  loose   text\n<p>p</p>\n</section>");
    let Block::Section { blocks, .. } = &doc.blocks[0] else { panic!() };
    assert_eq!(blocks, &vec![para(vec![t("loose text")]), para(vec![t("p")])]);
}

#[test]
fn math_is_split_out_of_text() {
    let doc = page(
        r"<p>Costs \$5 and \$6, $a + b$ and $\{x\}$, $x^{a$b}$, $$\frac{1}{2}$$ then $unclosed</p><p><code>$x$</code> <code>\$</code></p>",
    );
    assert_eq!(
        doc.blocks,
        vec![
            para(vec![
                t("Costs $5 and $6, "),
                Inline::Math("a + b".into()),
                t(" and "),
                Inline::Math(r"\{x\}".into()),
                t(", "),
                Inline::Math("x^{a$b}".into()),
                t(",")
            ]),
            Block::DisplayMath(r"\frac{1}{2}".into()),
            para(vec![t("then $unclosed")]),
            para(vec![Inline::Code(vec![t("$x$")]), t(" "), Inline::Code(vec![t("$")])]),
        ]
    );
    let doc = page("<section><h2>S</h2><p>a</p>\n$$x =\n 1$$\n<p>b</p></section>");
    let Block::Section { blocks, .. } = &doc.blocks[0] else { panic!() };
    assert_eq!(blocks, &vec![para(vec![t("a")]), Block::DisplayMath("x =\n 1".into()), para(vec![t("b")])]);
    // Display math inside inline content is inline math on its own line.
    assert_eq!(only_paragraph("<p><b>see $$y$$</b></p>"), vec![Inline::Bold(vec![t("see"), Inline::Break, Inline::Math("y".into())])]);
}

#[test]
fn wiki_links_are_split_out_of_text() {
    let wiki = |target: &str, shown: &str| link(target, LinkKind::Wiki { target: target.into() }, shown);
    assert_eq!(
        only_paragraph(
            r#"<p>See [[Chain rule]], [[Chain rule#Paths|the paths]], [[Backprop#Seed]], [[ Note#^block ]], not ![[Pic.png]], <code>[[x]]</code>, <a href="https://a">[[y]]</a> or [[a|]].</p>"#
        ),
        vec![
            t("See "),
            wiki("Chain rule", "Chain rule"),
            t(", "),
            wiki("Chain rule#Paths", "the paths"),
            t(", "),
            wiki("Backprop#Seed", "Backprop > Seed"),
            t(", "),
            wiki("Note#^block", "Note > block"),
            t(", not ![[Pic.png]], "),
            Inline::Code(vec![t("[[x]]")]),
            t(", "),
            link("https://a", LinkKind::Web, "[[y]]"),
            t(" or [[a|]]."),
        ]
    );
}

#[test]
fn code_listings_keep_their_lines_and_colours() {
    let doc = page(
        "<pre id=\"src\"><code class=\"language-python\">def f():\n    <span class=\"green\">x  = 1</span>  # ok\n<span class=\"muted\"># a\n# b</span>\n</code></pre>\n<pre class=\"output\">plain \\$ and $x$\n\nend</pre>",
    );
    assert_eq!(
        doc.blocks,
        vec![
            Block::Code(Code {
                id: Some("src".into()),
                language: Some("python".into()),
                output: false,
                lines: vec![
                    vec![t("def f():")],
                    vec![t("    "), Inline::Colour(Colour::Green, vec![t("x  = 1")]), t("  # ok")],
                    vec![Inline::Colour(Colour::Muted, vec![t("# a")])],
                    vec![Inline::Colour(Colour::Muted, vec![t("# b")])],
                ],
            }),
            Block::Code(Code { id: None, language: None, output: true, lines: vec![vec![t("plain $ and $x$")], vec![], vec![t("end")]] }),
        ]
    );
}

#[test]
fn tables_with_spans_colours_and_the_current_row() {
    let doc = page(
        r#"<table class="numbers" id="t"><thead><tr><th>n</th><th colspan="2">value</th></tr></thead><tbody><tr class="current"><td>1</td><td class="green">$x$</td><td rowspan="2">r</td></tr><tr><td colspan="0">z</td></tr></tbody></table>"#,
    );
    let cell = |header, colspan, rowspan, colour, inlines| Cell { header, colspan, rowspan, colour, inlines };
    assert_eq!(
        doc.blocks,
        vec![Block::Table(Table {
            id: Some("t".into()),
            numbers: true,
            rows: vec![
                Row {
                    head: true,
                    current: false,
                    cells: vec![cell(true, 1, 1, None, vec![t("n")]), cell(true, 2, 1, None, vec![t("value")])]
                },
                Row {
                    head: false,
                    current: true,
                    cells: vec![
                        cell(false, 1, 1, None, vec![t("1")]),
                        cell(false, 1, 1, Some(Colour::Green), vec![Inline::Math("x".into())]),
                        cell(false, 1, 2, None, vec![t("r")])
                    ],
                },
                Row { head: false, current: false, cells: vec![cell(false, 1, 1, None, vec![t("z")])] },
            ],
        })]
    );
    // Rows written straight into the table (the parser adds the tbody).
    let doc = page("<table><tr><th>a</th></tr><tr><td>b</td></tr></table>");
    let Block::Table(table) = &doc.blocks[0] else { panic!() };
    assert_eq!(table.rows.len(), 2);
    assert!(table.rows[0].cells[0].header && !table.rows[0].head);
}

#[test]
fn columns_and_cards() {
    let doc = page(
        r#"<div class="columns" data-widths="2 1"><div class="card" id="c1"><h4>After</h4><ol><li>one</li></ol></div><div class="card"><p>two</p></div></div><div class="columns" id="three"><p>a</p><p>b</p><div>c</div></div><div class="card" id="alone"><p>set up</p></div>"#,
    );
    assert_eq!(
        doc.blocks,
        vec![
            Block::Columns {
                id: None,
                widths: vec![2.0, 1.0],
                columns: vec![
                    vec![Block::Card {
                        id: Some("c1".into()),
                        blocks: vec![
                            Block::Heading { level: 4, id: None, inlines: vec![t("After")] },
                            Block::List { ordered: true, items: vec![vec![para(vec![t("one")])]] }
                        ]
                    }],
                    vec![Block::Card { id: None, blocks: vec![para(vec![t("two")])] }],
                ],
            },
            Block::Columns {
                id: Some("three".into()),
                widths: vec![1.0, 1.0, 1.0],
                columns: vec![vec![para(vec![t("a")])], vec![para(vec![t("b")])], vec![para(vec![t("c")])]]
            },
            Block::Card { id: Some("alone".into()), blocks: vec![para(vec![t("set up")])] },
        ]
    );
}

#[test]
fn grids_and_wide_figures() {
    let doc = page(
        r#"<div class="grid" data-columns="4" data-gap="tight" id="g"><div class="card"><p>a</p></div><figure id="in"><img src="a.png" alt="A"></figure><p>c</p></div><div class="grid"><p>x</p><p>y</p></div><figure class="wide"><img src="b.png" alt="B"></figure>"#,
    );
    let Block::Grid { id, columns, gap, cells } = &doc.blocks[0] else { panic!("{:?}", doc.blocks[0]) };
    assert_eq!((id.as_deref(), *columns, *gap, cells.len()), (Some("g"), 4, GridGap::Tight, 3));
    assert!(
        matches!(cells[0].as_slice(), [Block::Card { .. }])
            && matches!(cells[1].as_slice(), [Block::Figure(f)] if !f.wide)
            && cells[2] == vec![para(vec![t("c")])]
    );
    // Without `data-columns`: three to a row, or two for two or four cells; the gap is the normal one.
    assert!(matches!(&doc.blocks[1], Block::Grid { columns: 2, gap: GridGap::Normal, cells, .. } if cells.len() == 2));
    assert!(matches!(&doc.blocks[2], Block::Figure(f) if f.wide && !f.small));
    // A grid's blocks are the page's: its figure is counted, and found by a walk.
    let mut figures = 0;
    doc.visit(&mut |b| figures += usize::from(matches!(b, Block::Figure(_))));
    assert_eq!(figures, 2);
}

#[test]
fn checklists_with_minutes_and_nested_lists() {
    let doc = page(
        r#"<ul class="checklist" id="spec"><li data-minutes="8"><b>1.</b> Fields</li><li>No time</li></ul><ul><li>a<ul><li>b</li></ul></li><li><p>c</p></li></ul>"#,
    );
    assert_eq!(
        doc.blocks,
        vec![
            Block::Checklist {
                id: Some("spec".into()),
                items: vec![(vec![para(vec![Inline::Bold(vec![t("1.")]), t(" Fields")])], Some(8)), (vec![para(vec![t("No time")])], None)]
            },
            Block::List {
                ordered: false,
                items: vec![
                    vec![para(vec![t("a")]), Block::List { ordered: false, items: vec![vec![para(vec![t("b")])]] }],
                    vec![para(vec![t("c")])]
                ]
            },
        ]
    );
}

#[test]
fn figures_with_and_without_captions() {
    let doc = page(
        r#"<figure class="small" id="fig-code"><pre><code>x</code></pre><figcaption>The <b>code</b>.</figcaption></figure><figure><img src="a.png" alt="A" width="300"></figure><figure id="words"><p>Some <b>words</b> here</p><figcaption>W</figcaption></figure>"#,
    );
    let figures: Vec<&Figure> = doc.blocks.iter().filter_map(|b| if let Block::Figure(f) = b { Some(f) } else { None }).collect();
    assert_eq!(
        figures[0],
        &Figure {
            id: Some("fig-code".into()),
            index: 0,
            number: Some(1),
            small: true,
            wide: false,
            content: FigureContent::Code(Code { id: None, language: None, output: false, lines: vec![vec![t("x")]] }),
            caption: Some(vec![t("The "), Inline::Bold(vec![t("code")]), t(".")])
        }
    );
    assert_eq!(
        figures[1],
        &Figure {
            id: None,
            index: 1,
            number: None,
            small: false,
            wide: false,
            content: FigureContent::Image(Image { src: "a.png".into(), alt: "A".into(), width: Some(300.0) }),
            caption: None
        }
    );
    assert_eq!(figures[2].number, Some(2));
    assert_eq!(figures[2].content, FigureContent::Blocks(vec![para(vec![t("Some "), Inline::Bold(vec![t("words")]), t(" here")])]));
    assert_eq!(doc.labels.get("fig-code").map(String::as_str), Some("Figure 1"));
    assert_eq!(doc.labels.get("words").map(String::as_str), Some("Figure 2"));
}

#[test]
fn asides_details_and_the_components() {
    let doc = page(
        r##"<aside class="definition" id="d"><h4>Definition: <i>gradient</i></h4><p>x</p></aside>
<aside class="checkpoint"><p>Check.</p></aside>
<aside class="remark"><h4>Trap</h4><p>y</p></aside>
<details open id="ans"><summary>Answer</summary><p>z</p></details>
<details><p>no summary</p></details>
<hr>
<img src="Pics/b.png" alt="B">
<quiz-link>When you're <b>ready</b></quiz-link>
<quiz-link skill="Other skill"></quiz-link>
<stop-watch laps="Part A done; Part B ;" id="sw"></stop-watch>
<p class="note">small</p><p class="legend"><b class="blue">blue</b> <b class="pink">pink</b></p><p class="kicker">k</p>"##,
    );
    assert_eq!(
        doc.blocks,
        vec![
            Block::Aside {
                kind: AsideKind::Definition,
                id: Some("d".into()),
                title: Some(vec![t("Definition: "), Inline::Italic(vec![t("gradient")])]),
                blocks: vec![para(vec![t("x")])]
            },
            Block::Aside { kind: AsideKind::Checkpoint, id: None, title: None, blocks: vec![para(vec![t("Check.")])] },
            Block::Aside { kind: AsideKind::Remark, id: None, title: Some(vec![t("Trap")]), blocks: vec![para(vec![t("y")])] },
            Block::Details { id: Some("ans".into()), open: true, summary: vec![t("Answer")], blocks: vec![para(vec![t("z")])] },
            Block::Details { id: None, open: false, summary: vec![t("Details")], blocks: vec![para(vec![t("no summary")])] },
            Block::Rule,
            Block::Image(Image { src: "Pics/b.png".into(), alt: "B".into(), width: None }),
            Block::QuizLink { skill: None, inlines: vec![t("When you're "), Inline::Bold(vec![t("ready")])] },
            Block::QuizLink { skill: Some("Other skill".into()), inlines: vec![t("Take the quiz on this skill")] },
            Block::StopWatch { id: Some("sw".into()), laps: vec!["Part A done".into(), "Part B".into()] },
            Block::Paragraph { kind: ParagraphKind::Note, inlines: vec![t("small")] },
            Block::Paragraph {
                kind: ParagraphKind::Legend,
                inlines: vec![
                    Inline::Colour(Colour::Blue, vec![Inline::Bold(vec![t("blue")])]),
                    t(" "),
                    Inline::Colour(Colour::Pink, vec![Inline::Bold(vec![t("pink")])])
                ]
            },
            Block::Paragraph { kind: ParagraphKind::Kicker, inlines: vec![t("k")] },
        ]
    );
}

#[test]
fn download_and_copy_links() {
    let doc = page(
        r##"<pre id="check-src">print(1)</pre><p><a download="check.py" href="#check-src"></a> · <a data-copy href="#check-src">Copy check.py</a> <a data-copy href="#check-src"></a> <a download href="#missing"></a></p>"##,
    );
    let Block::Paragraph { inlines, .. } = &doc.blocks[1] else { panic!() };
    assert_eq!(
        inlines,
        &vec![
            link("#check-src", LinkKind::Download { file: "check.py".into(), target_id: "check-src".into() }, "Download check.py"),
            t(" · "),
            link("#check-src", LinkKind::Copy { target_id: "check-src".into() }, "Copy check.py"),
            t(" "),
            link("#check-src", LinkKind::Copy { target_id: "check-src".into() }, "Copy"),
            // Its target is missing, so it stays empty (and the space before it ends the line).
            Inline::Link {
                href: "#missing".into(),
                kind: LinkKind::Download { file: "file.txt".into(), target_id: "missing".into() },
                inlines: vec![]
            },
        ]
    );
}

#[test]
fn what_the_format_lacks_is_skipped_keeping_its_text() {
    let doc = page(
        r#"<marquee>old <b>x</b></marquee><div style="x"><p>kept</p></div><style>p {}</style><svg><text>no</text></svg><blockquote>quoted</blockquote>"#,
    );
    assert_eq!(doc.blocks, vec![para(vec![t("old "), Inline::Bold(vec![t("x")])]), para(vec![t("kept")]), para(vec![t("quoted")])]);
    for odd in [
        "",
        "<p>",
        "$$",
        "[[",
        "[[a|",
        "<table><td>orphan",
        "<pre>",
        "<a href>x</a>",
        "<a href=\"#\"></a>",
        "<a download href=\"%zz\"></a>",
        "<details>",
        "<ul class=\"checklist\"><li data-minutes=\"x\">a",
        "<div class=\"columns\" data-widths=\"a -1\">",
        "<figure><figure><script>figure()</script></figure></figure>",
        "\\$\\$\\",
        "<p>é$x$é</p>",
    ] {
        let _ = page(odd);
        let _ = parse(odd);
    }
    let deep = "<div>".repeat(300) + "deep" + &"</div>".repeat(300);
    assert_eq!(page(&deep).blocks, vec![para(vec![t("deep")])]);
}

/// `LEARN_EXPLAINERS=<folder>`: every explainer there parses as the browser
/// runtime builds it (counts printed with `--nocapture`).
#[test]
fn explainers_in_a_folder_parse() {
    let Ok(folder) = std::env::var("LEARN_EXPLAINERS") else { return };
    let mut paths: Vec<_> =
        std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "html")).collect();
    paths.sort();
    assert!(!paths.is_empty(), "no explainers in {folder}");
    for path in paths {
        let html = std::fs::read_to_string(&path).unwrap();
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let doc = parse(&html);

        // What the file says, counted from the DOM (and its text) independently of the model.
        let dom = html5ever::parse_document(RcDom::default(), Default::default()).one(html.as_str());
        let (mut figure_elements, mut figures_with_scripts) = (0, 0);
        fn count(node: &Handle, figures: &mut usize, scripted: &mut usize) {
            for child in node.children.borrow().iter() {
                if tag(child) == Some("figure") {
                    *figures += 1;
                    if element_children(child).any(|c| tag(&c) == Some("script")) {
                        *scripted += 1;
                    }
                }
                count(child, figures, scripted);
            }
        }
        count(&dom.document, &mut figure_elements, &mut figures_with_scripts);
        let captions = html.matches("<figcaption>").count();
        let body = find(&dom.document, "body").unwrap();
        let headed_sections =
            element_children(&body).filter(|s| tag(s) == Some("section") && element_children(s).any(|h| tag(&h) == Some("h2"))).count();

        let (mut sections, mut figures, mut numbered, mut programs, mut refs, mut blocks) = (Vec::new(), 0, Vec::new(), 0, Vec::new(), 0);
        doc.visit(&mut |b| {
            blocks += 1;
            match b {
                Block::Section { number: Some(n), .. } => sections.push(*n),
                Block::Figure(f) => {
                    figures += 1;
                    numbered.extend(f.number);
                    if let FigureContent::Program(i) = f.content {
                        programs += 1;
                        assert_eq!(doc.figures[i].figure, f.index, "{name}: a figure's program is its own");
                    }
                }
                _ => {}
            }
            for inlines in b.inlines() {
                visit_inlines(inlines, &mut |i| {
                    if let Inline::Link { kind: LinkKind::Ref { id }, .. } = i {
                        refs.push(id.clone());
                    }
                });
            }
        });
        assert_eq!(figures, figure_elements, "{name}: every <figure> is a figure");
        assert_eq!(programs, figures_with_scripts, "{name}: every figure program is found");
        assert_eq!(doc.figures.len(), figures_with_scripts, "{name}: one script per program");
        assert!(doc.figures.iter().all(|s| s.script.contains("figure(")), "{name}");
        assert_eq!(sections, (1..=headed_sections).collect::<Vec<_>>(), "{name}: sections 1, 2, …");
        assert_eq!(numbered, (1..=captions).collect::<Vec<_>>(), "{name}: figures numbered by caption");
        let unlabelled: Vec<_> = refs.iter().filter(|id| !doc.labels.contains_key(*id)).collect();
        assert!(unlabelled.is_empty(), "{name}: references without a label: {unlabelled:?}");
        if name.starts_with("Apply the chain rule") {
            assert_eq!((sections.len(), numbered.len()), (7, 10), "the chain-rule page");
        }
        println!(
            "{name}: {} sections, {figures} figures ({} numbered, {programs} programs), {} references, {} labels, {blocks} blocks, page script {}, components {}",
            sections.len(),
            numbered.len(),
            refs.len(),
            doc.labels.len(),
            doc.page_script.as_ref().map_or(0, String::len),
            doc.uses_components,
        );
    }
}

#[test]
fn fragments_from_figures_resolve_references_math_and_tables() {
    let labels: BTreeMap<String, String> = [("fig-a".to_string(), "Figure 2".to_string())].into_iter().collect();
    let blocks = parse_fragment(
        "See <a href=\"#fig-a\"></a>: <b class=\"green\">$x^2$</b> and [[Note|a note]].<table class=\"numbers\"><tr class=\"current\"><td>1</td></tr></table>",
        &labels,
    );
    match blocks.as_slice() {
        [Block::Paragraph { inlines, .. }, Block::Table(table)] => {
            assert_eq!(inlines[0], t("See "));
            assert_eq!(inlines[1], reference("fig-a", "Figure 2"));
            assert_eq!(inlines[3], Inline::Colour(Colour::Green, vec![Inline::Bold(vec![Inline::Math("x^2".into())])]));
            assert!(matches!(&inlines[5], Inline::Link { kind: LinkKind::Wiki { target }, .. } if target == "Note"));
            assert!(table.numbers && table.rows[0].current);
        }
        other => panic!("{other:#?}"),
    }
    assert_eq!(parse_inline_fragment("<b>Next</b> ▶", &labels), vec![Inline::Bold(vec![t("Next")]), t(" ▶")]);
    // Code lines keep their spaces.
    match parse_fragment("<pre>  a = 1 <span class=\"muted\"># one</span>\nb</pre>", &labels).as_slice() {
        [Block::Code(code)] => {
            assert_eq!(code.lines, vec![vec![t("  a = 1 "), Inline::Colour(Colour::Muted, vec![t("# one")])], vec![t("b")]])
        }
        other => panic!("{other:#?}"),
    }
}
