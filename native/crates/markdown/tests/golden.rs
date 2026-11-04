//! Parity with the Electron editor's parser: every document in
//! `tests/golden/*.json` (written by `archive/electron/scripts/native-editor/dump-lezer-trees.mjs`
//! from the real `@lezer/markdown` configuration) must parse to exactly the
//! golden tree: the same node names, nesting and byte offsets.

use markdown::{Tree, parse};
use serde::Deserialize;

#[derive(Deserialize)]
struct GoldenFile {
    corpus: String,
    kinds: Vec<String>,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    text: String,
    /// Pre-order `[kind, from, to, depth]` quadruples.
    nodes: Vec<u32>,
    /// `tree.resolveInner(pos, side)` as node indices, for every character
    /// boundary `pos` and sides -1, 0, 1.
    #[serde(default)]
    resolve: Option<Vec<u32>>,
}

#[derive(Clone, PartialEq, Eq)]
struct Flat {
    name: String,
    from: u32,
    to: u32,
    depth: u32,
}

impl std::fmt::Display for Flat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}({}..{})", self.name, self.from, self.to)
    }
}

fn flat_tree(tree: &Tree) -> Vec<Flat> {
    let raw = tree.raw();
    let mut depth = vec![0u32; raw.len()];
    raw.iter()
        .enumerate()
        .map(|(i, n)| {
            if i > 0 {
                depth[i] = depth[n.parent as usize] + 1;
            }
            Flat {
                name: n.kind.name().to_string(),
                from: n.from,
                to: n.to,
                depth: depth[i],
            }
        })
        .collect()
}

fn flat_golden(kinds: &[String], nodes: &[u32]) -> Vec<Flat> {
    nodes
        .chunks_exact(4)
        .map(|c| Flat {
            name: kinds[c[0] as usize].clone(),
            from: c[1],
            to: c[2],
            depth: c[3],
        })
        .collect()
}

/// The ancestor path of node `index`, like `Document > Paragraph > Emphasis(3..7)`.
fn path(nodes: &[Flat], index: usize) -> String {
    let mut chain = vec![nodes[index].to_string()];
    let mut depth = nodes[index].depth;
    for node in nodes[..index].iter().rev() {
        if node.depth < depth {
            chain.push(node.to_string());
            depth = node.depth;
        }
    }
    chain.reverse();
    chain.join(" > ")
}

fn describe(case: &Case, expected: &[Flat], actual: &[Flat]) -> String {
    let i = expected
        .iter()
        .zip(actual)
        .position(|(e, a)| e != a)
        .unwrap_or(expected.len().min(actual.len()));
    let mut out = format!(
        "{} ({} golden nodes, {} parsed)\n  text: {:?}\n",
        case.name,
        expected.len(),
        actual.len(),
        {
            let t: String = case.text.chars().take(300).collect();
            t
        }
    );
    match expected.get(i) {
        Some(_) => out += &format!("  golden: {}\n", path(expected, i)),
        None => out += "  golden: <end>\n",
    }
    match actual.get(i) {
        Some(_) => out += &format!("  parsed: {}\n", path(actual, i)),
        None => out += "  parsed: <end>\n",
    }
    out
}

/// Compares `Tree::resolve_inner` with Lezer's `resolveInner`.
fn check_resolve(tree: &Tree, text: &str, expected: &[u32]) -> Option<String> {
    let positions = text.char_indices().map(|(i, _)| i).chain([text.len()]);
    let mut k = 0;
    for pos in positions {
        for side in [-1i8, 0, 1] {
            let got = tree.resolve_inner(pos as u32, side);
            if got.index() != expected[k] {
                let want = tree.node(expected[k]);
                return Some(format!(
                    "resolve_inner({pos}, {side}) = {got:?}, Lezer gives {want:?}"
                ));
            }
            k += 1;
        }
    }
    (k != expected.len()).then(|| {
        format!(
            "{} resolve positions, golden has {}",
            k / 3,
            expected.len() / 3
        )
    })
}

fn check_corpus(file: &str) {
    check_file(&format!(
        "{}/tests/golden/{file}.json",
        env!("CARGO_MANIFEST_DIR")
    ));
}

fn check_file(path: &str) {
    let json = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let golden: GoldenFile = serde_json::from_str(&json).unwrap();
    let mut failures = Vec::new();
    for case in &golden.cases {
        let expected = flat_golden(&golden.kinds, &case.nodes);
        let result = std::panic::catch_unwind(|| parse(&case.text));
        match result {
            Ok(tree) => {
                let actual = flat_tree(&tree);
                if actual != expected {
                    failures.push(describe(case, &expected, &actual));
                } else if let Some(resolve) = &case.resolve {
                    if let Some(error) = check_resolve(&tree, &case.text, resolve) {
                        failures.push(format!("{}: {error}", case.name));
                    }
                }
            }
            Err(_) => failures.push(format!("{} panicked\n  text: {:?}\n", case.name, case.text)),
        }
    }
    let passed = golden.cases.len() - failures.len();
    eprintln!(
        "{}: {passed}/{} documents match",
        golden.corpus,
        golden.cases.len()
    );
    if !failures.is_empty() {
        let shown: Vec<_> = failures.iter().take(15).cloned().collect();
        panic!(
            "{}: {} of {} documents differ from the golden trees:\n{}",
            golden.corpus,
            failures.len(),
            golden.cases.len(),
            shown.join("\n")
        );
    }
}

#[test]
fn spec() {
    check_corpus("spec");
}

#[test]
fn extension() {
    check_corpus("extension");
}

#[test]
fn obsidian() {
    check_corpus("obsidian");
}

#[test]
fn edge() {
    check_corpus("edge");
}

#[test]
fn latency() {
    check_corpus("latency");
}

#[test]
fn fuzz() {
    check_corpus("fuzz");
}

/// A large random corpus outside the repo, written by
/// `node archive/electron/scripts/native-editor/dump-lezer-trees.mjs --stress <file> <count> [seed]`
/// and checked with `MARKDOWN_STRESS_GOLDEN=<file>`. Skipped when unset.
#[test]
fn stress() {
    if let Ok(path) = std::env::var("MARKDOWN_STRESS_GOLDEN") {
        check_file(&path);
    }
}
