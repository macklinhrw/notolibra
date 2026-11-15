//! `preview_decorations_lines` over whole top-level blocks (`block_lines`)
//! gives exactly the whole text's decorations for those lines: over the
//! golden notes and longer ones joined from them, with their selections,
//! focus, bullet focus, embeds and Reading view, and notes with reminders,
//! frontmatter and link definitions.

use live_preview::{
    Decorations, PreviewInput, SelectionRange, block_lines, doc_context, line_ranges, preview_decorations, preview_decorations_lines,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Case {
    doc: String,
    anchor: u32,
    head: u32,
    focused: bool,
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        if n == 0 { 0 } else { (self.0 % n as u64) as usize }
    }
}

/// The whole text's decorations of the bytes `from..=to`; none may cross.
fn restrict(full: &Decorations, from: u32, to: u32, context: &str) -> Decorations {
    let inside = |a: u32, b: u32| {
        let (ain, bin) = (a >= from && a <= to, b >= from && b <= to);
        assert!(ain == bin || (a == b), "decoration {a}..{b} crosses {from}..={to} ({context})");
        ain
    };
    Decorations {
        lines: full.lines.iter().filter(|(at, _)| **at >= from && **at <= to).map(|(k, v)| (*k, v.clone())).collect(),
        marks: full.marks.iter().filter(|m| inside(m.from, m.to)).cloned().collect(),
        replacements: full.replacements.iter().filter(|r| inside(r.from, r.to)).cloned().collect(),
    }
}

fn check(text: &str, input: &PreviewInput, rng: &mut Rng, rounds: usize, context: &str) {
    let tree = markdown::parse(text);
    let full = preview_decorations(text, &tree, input);
    let lines = line_ranges(text);
    let cx = doc_context(text, &tree);
    for round in 0..rounds {
        let a = rng.below(lines.len());
        let b = a + 1 + rng.below((lines.len() - a).min(12));
        let range = block_lines(&tree, &lines, a..b);
        assert!(range.start <= a && range.end >= b, "{range:?} doesn't cover {a}..{b}");
        let (from, to) = (lines[range.start].start, lines[range.end - 1].end);
        let part = preview_decorations_lines(text, &tree, input, &lines, range.clone(), &cx);
        let expected = restrict(&full, from, to, context);
        assert_eq!(part, expected, "lines {range:?} (from {a}..{b}), round {round}, {context}\ntext: {text:?}");
    }
    // Every line, block by block, makes up the whole.
    let mut start = 0;
    let mut joined = Decorations::default();
    while start < lines.len() {
        let range = block_lines(&tree, &lines, start..start + 1);
        let part = preview_decorations_lines(text, &tree, input, &lines, range.clone(), &cx);
        joined.lines.extend(part.lines);
        joined.marks.extend(part.marks);
        joined.replacements.extend(part.replacements);
        start = range.end;
    }
    assert_eq!(joined, full, "blocks joined, {context}\ntext: {text:?}");
}

fn inputs(selection: &[SelectionRange], focused: bool) -> Vec<PreviewInput<'_>> {
    vec![
        PreviewInput { selection, focused, base_depth: 0, focus_anchor: None, embeds: false, reading: false },
        PreviewInput { selection, focused: true, base_depth: 0, focus_anchor: None, embeds: true, reading: false },
        PreviewInput { selection, focused: true, base_depth: 1, focus_anchor: Some(7), embeds: true, reading: false },
        PreviewInput { selection, focused: false, base_depth: 0, focus_anchor: None, embeds: true, reading: true },
    ]
}

#[test]
fn golden_notes_by_lines() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/decorations.json");
    let cases: Vec<Case> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut rng = Rng(0xDEADBEEF);
    for (index, case) in cases.iter().enumerate().step_by(3) {
        let selection = [SelectionRange { from: case.anchor.min(case.head), to: case.anchor.max(case.head) }];
        for input in inputs(&selection, case.focused) {
            check(&case.doc, &input, &mut rng, 4, &format!("case {index}"));
        }
    }
    // Longer notes joined from several, with a selection anywhere.
    for index in 0..300 {
        let doc: Vec<&str> = (0..2 + rng.below(6)).map(|_| cases[rng.below(cases.len())].doc.as_str()).collect();
        let doc = doc.join(["\n", "\n\n"][rng.below(2)]);
        let mut at = rng.below(doc.len() + 1);
        while !doc.is_char_boundary(at) {
            at -= 1;
        }
        let selection = [SelectionRange::caret(at as u32)];
        for input in inputs(&selection, true) {
            check(&doc, &input, &mut rng, 6, &format!("joined {index}"));
        }
    }
}

#[test]
fn reminders_frontmatter_and_definitions_by_lines() {
    let pieces = [
        "---\ntitle: x\n---\n",
        "@reminder 2026-09-27 20:58 Check the oven",
        "@reminder 2026-09-27 20:58:40 x 🔁 every day",
        "```\n",
        "~~~\n",
        "  ```js\n",
        "`@reminder 2026-01-01 10:00 in code`",
        "[a]: /url \"t\"\n",
        "[a] and [b][a] and ![i][a]\n",
        "- [ ] task @reminder 2026-10-01 09:00 go\n",
        "> quote [[link]] #tag\n",
        "| a | b |\n| - | - |\n| @reminder 2026-01-01 10:00 c | ==hi== |\n",
        "text ^block-id\n",
        "$x^2$ and $$y$$\n",
        "\n",
        "\n\n",
        "# Head\n",
        "    code\n",
        "<div>\n",
        "[[Note#^id]] ![[img.png|200]]\n",
    ];
    let mut rng = Rng(77);
    for index in 0..1500 {
        let text: String = (0..1 + rng.below(14)).map(|_| pieces[rng.below(pieces.len())]).collect();
        let mut at = rng.below(text.len() + 1);
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        let selection = [SelectionRange::caret(at as u32)];
        for input in inputs(&selection, rng.below(2) == 0) {
            check(&text, &input, &mut rng, 5, &format!("mixed {index}"));
        }
    }
}

/// Definitions are found where the full walk finds them.
#[test]
fn references_match_every_node() {
    let texts = ["[a]: /1\n\n- [b]: /2\n\n> [c]: /3\n>\n> - [d]: /4\n\n[a]: /5\n", "1. x\n\n   [e]: /6\n\n```\n[f]: /no\n```\n"];
    for text in texts {
        let tree = markdown::parse(text);
        let mut naive = std::collections::HashMap::new();
        for node in tree.iter() {
            if node.is(markdown::NodeKind::LinkReference)
                && let (Some(label), Some(url)) = (node.child(markdown::NodeKind::LinkLabel), node.child(markdown::NodeKind::URL))
            {
                let label = &text[label.from() as usize + 1..label.to() as usize - 1];
                naive.insert(
                    label.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase(),
                    text[url.from() as usize..url.to() as usize].to_owned(),
                );
            }
        }
        assert!(!naive.is_empty());
        assert_eq!(doc_context(text, &tree).references, naive, "{text:?}");
    }
}
