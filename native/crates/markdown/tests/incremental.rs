//! `parse_incremental` gives exactly `parse`'s tree: random edits, chained
//! (each incremental tree is the next edit's old tree) and composed, over
//! the golden corpora and a long note of every block type. Its sync points
//! must be a full parse's (the same places and block counts), with horizons
//! no nearer than the true ones.

use markdown::{Edit, Tree, parse, parse_incremental};
use serde::Deserialize;

#[derive(Deserialize)]
struct GoldenFile {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    text: String,
}

fn corpus() -> Vec<String> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let mut texts = Vec::new();
    for name in ["spec", "edge", "extension", "fuzz", "obsidian", "latency"] {
        let file: GoldenFile = serde_json::from_str(&std::fs::read_to_string(dir.join(format!("{name}.json"))).unwrap()).unwrap();
        texts.extend(file.cases.into_iter().map(|c| c.text));
    }
    texts
}

/// xorshift64*: deterministic, no dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next() % n as u64) as usize }
    }
}

/// Markdown that changes block structure, and plain text.
const PIECES: &[&str] = &[
    "\n",
    "\n\n",
    "\n\n\n",
    "- ",
    "* ",
    "+ ",
    "1. ",
    "2) ",
    "> ",
    ">",
    "# ",
    "## ",
    "###### ",
    "#",
    "```",
    "```rust\n",
    "~~~",
    "$$",
    "$$\n",
    "$",
    "|",
    "| a | b |\n| - | - |\n",
    "|---|",
    "---",
    "***",
    "===",
    "--",
    "    ",
    "  ",
    "\t",
    "[",
    "]",
    "(",
    ")",
    "[a]: /url\n",
    "[a]",
    "![[x.png]]",
    "[[Note]]",
    "<div>",
    "</div>",
    "<!--",
    "-->",
    "<?",
    "?>",
    "<pre>",
    "</pre>",
    "`",
    "``",
    "*",
    "_",
    "**",
    "~~",
    "==",
    "\\",
    "[ ] ",
    "[x] ",
    "- [ ] ",
    "#tag ",
    "^id",
    "word",
    "some text",
    " ",
    "x",
    "é",
    "日本",
    "> [!info] T\n",
    "\n> ",
    "\n- ",
    "\n    ",
    "<",
    ">",
    "&amp;",
    "http://a.b ",
    "\r",
];

fn boundary(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// A random edit of `text`: the new text and the `Edit`.
fn random_edit(rng: &mut Rng, text: &str) -> (String, Edit) {
    let from = boundary(text, rng.below(text.len() + 1));
    let delete = match rng.below(4) {
        0 => 0,
        1 => rng.below(3),
        2 => rng.below(12),
        _ => rng.below(80),
    };
    let to = boundary(text, from + delete).max(from);
    let mut insert = String::new();
    for _ in 0..rng.below(4) {
        insert.push_str(PIECES[rng.below(PIECES.len())]);
    }
    let new = format!("{}{}{}", &text[..from], insert, &text[to..]);
    (new, Edit { from, old_to: to, new_to: from + insert.len() })
}

#[track_caller]
fn check(text: &str, old: &Tree, edit: Edit, context: &str) -> Tree {
    let incremental = parse_incremental(text, old, edit);
    let full = parse(text);
    if incremental.raw() != full.raw() {
        panic!(
            "incremental parse differs ({context}) after {edit:?}\ntext: {text:?}\nincremental: {:?}\nfull: {:?}",
            incremental.raw(),
            full.raw()
        );
    }
    let (a, b) = (incremental.sync_points_for_test(), full.sync_points_for_test());
    let places = |points: &[(u32, u32, u32)]| points.iter().map(|&(pos, _, child)| (pos, child)).collect::<Vec<_>>();
    assert_eq!(places(&a), places(&b), "sync points ({context}) after {edit:?}\ntext: {text:?}");
    for (inc, full) in a.iter().zip(&b) {
        assert!(inc.1 >= full.1, "horizon {} nearer than {} ({context}) after {edit:?}\ntext: {text:?}", inc.1, full.1);
    }
    incremental
}

#[test]
fn chained_edits_match_full_parses() {
    let texts = corpus();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    // Single cases, and longer documents joined from several.
    let mut docs: Vec<String> = texts.iter().filter(|t| !t.is_empty()).cloned().collect();
    for _ in 0..400 {
        let joined: Vec<&str> = (0..2 + rng.below(8)).map(|_| texts[rng.below(texts.len())].as_str()).collect();
        let separator = ["\n", "\n\n", ""][rng.below(3)];
        docs.push(joined.join(separator));
    }
    let mut parses = 0;
    for (index, doc) in docs.iter().enumerate() {
        let mut text = doc.clone();
        let mut tree = parse(&text);
        for step in 0..24 {
            let (new, edit) = random_edit(&mut rng, &text);
            tree = check(&new, &tree, edit, &format!("doc {index}, step {step}"));
            text = new;
            parses += 1;
        }
    }
    assert!(parses > 10_000);
}

#[test]
fn composed_edits_match_full_parses() {
    let texts = corpus();
    let mut rng = Rng(0x1234_5678_9ABC_DEF1);
    for index in 0..3000 {
        let parts: Vec<&str> = (0..1 + rng.below(6)).map(|_| texts[rng.below(texts.len())].as_str()).collect();
        let text = parts.join("\n\n");
        let tree = parse(&text);
        // Several edits before the tree is asked for, as typing between frames.
        let mut current = text.clone();
        let mut edit: Option<Edit> = None;
        for _ in 0..1 + rng.below(4) {
            let (new, next) = random_edit(&mut rng, &current);
            edit = Some(edit.map_or(next, |e| e.then(next)));
            current = new;
        }
        check(&current, &tree, edit.unwrap(), &format!("composed {index}"));
    }
}

/// A long note of every block type, as the latency vault's (`archive/electron/scripts/native-editor/large-vault.mjs`).
fn long_note(sections: usize) -> String {
    let prose = "Explain the **important details** in your own words, using [[Other 12]] references, with `inline code`, ==highlights== and #research tags. ";
    let mut out = String::from("---\ntags: [a]\n---\n# Welcome\n\nType here.\n\n");
    for i in 0..sections {
        out.push_str(&format!(
            "## Section {i}\n\n{p}{p}\n\n![[pic-{a}.png|360]]\n\n- Parent {i}\n  - A nested observation {p}\n    - Deeper with [[Other {b}]].\n  - Another.\n- [ ] A task\n- [x] Done\n\n1. First\n2. Second with $E=mc^2$\n\n> [!info] Feedback {i}\n> {p}\n\n![[Other {b}]]\n\n| Habit | Response |\n| --- | --- |\n| Morning | {p} |\n\n$$\n\\int_0^1 x^2\\,dx\n$$\n\n```rust\nfn main() {{\n    println!(\"{i}\");\n}}\n```\n\n> A quote.\n\n---\n\n    indented code\n\n<div>\nhtml\n</div>\n\nSetext\n===\n\n[ref{i}]: /url{i}\n\n",
            p = prose,
            a = i % 10,
            b = i * 7,
        ));
    }
    out
}

#[test]
fn long_note_edits_match_full_parses() {
    let mut rng = Rng(42);
    let mut text = long_note(40);
    let mut tree = parse(&text);
    for step in 0..600 {
        let (new, edit) = random_edit(&mut rng, &text);
        tree = check(&new, &tree, edit, &format!("long note, step {step}"));
        text = new;
    }
}

/// Typing a character at a time reparses only around the caret: the tree
/// stays right, and the parse stops soon after the change.
#[test]
fn typing_reuses_the_rest() {
    let mut text = long_note(40);
    let mut tree = parse(&text);
    let mut caret = text.find("Type here.").unwrap() + "Type here.".len();
    for ch in " typing should always feel immediate".chars() {
        let mut buf = [0u8; 4];
        let insert = ch.encode_utf8(&mut buf);
        text.insert_str(caret, insert);
        let edit = Edit { from: caret, old_to: caret, new_to: caret + insert.len() };
        caret += insert.len();
        tree = check(&text, &tree, edit, "typing");
        let (from, to) = markdown::last_reparse_for_test().expect("reused");
        assert!(to - from < 200, "typing in a paragraph reparsed {from}..{to} of {}", text.len());
    }
    // Typing at the end of the last block reparses only that block.
    let end = text.len();
    text.push('x');
    check(&text, &tree, Edit { from: end, old_to: end, new_to: end + 1 }, "at the end");
    let (from, _) = markdown::last_reparse_for_test().expect("reused");
    assert!(text.len() - from < 200);
}
