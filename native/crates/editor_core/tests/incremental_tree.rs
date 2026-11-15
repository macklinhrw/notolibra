//! The state's tree, parsed incrementally from the last one, is always the
//! full parse of its text: through transactions with several changes, and
//! several transactions between asking for the tree.

use editor_core::ChangeSpec;
use editor_core::state::{Config, EditorState};

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        if n == 0 { 0 } else { (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) % n as u64) as usize }
    }
}

const PIECES: &[&str] = &[
    "\n",
    "\n\n",
    "- ",
    "> ",
    "# ",
    "```\n",
    "$$\n",
    "| a |\n| - |\n",
    "---\n",
    "===\n",
    "    ",
    "[a]: /u\n",
    "text",
    "*",
    "`",
    "1. ",
    "[ ] ",
];

fn boundary(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

#[test]
fn tree_follows_every_change() {
    let mut rng = Rng(7);
    let mut text = String::new();
    for i in 0..60 {
        text.push_str(&format!("## Section {i}\n\nA paragraph with *emphasis* and `code`.\n\n- item\n  - nested\n\n> quote\n\n```\ncode\n```\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\n"));
    }
    let mut state = EditorState::new(&text, Config::default());
    for step in 0..2000 {
        let len = state.text().len();
        // One to three non-overlapping changes in one transaction.
        let mut cuts: Vec<usize> = (0..2 * (1 + rng.below(3))).map(|_| boundary(state.text(), rng.below(len + 1))).collect();
        cuts.sort();
        let specs: Vec<ChangeSpec> = cuts
            .chunks(2)
            .map(|pair| {
                let to = if rng.below(3) == 0 { pair[1] } else { pair[0] };
                ChangeSpec::replace(pair[0], to, PIECES[rng.below(PIECES.len())])
            })
            .collect();
        let tr = state.update(specs);
        state.apply(tr);
        // Ask for the tree only some of the time, so changes pile up.
        if rng.below(3) == 0 || step == 1999 {
            assert_eq!(state.tree(), &markdown::parse(state.text()), "step {step}: {:?}", state.text());
        }
    }
}

/// Enter beside a multibyte character (the fuzz check found a byte slice
/// splitting `日`), and between brackets, which it splits apart.
#[test]
fn enter_beside_multibyte_characters() {
    use editor_core::input::{EditorCommand, run_command};
    use editor_core::selection::EditorSelection;
    let ctx = editor_core::view::CommandContext::default();
    for (text, at) in [("日本", 3), ("a日", 1), ("日", 0), ("é(", 2), ("x()", 2), ("[]日", 1)] {
        let mut state = EditorState::new(text, Config::default()).with_selection(EditorSelection::single(at, at));
        assert!(state.run(|state| run_command(state, EditorCommand::Enter, &ctx)), "{text:?} at {at}");
        let lines: Vec<&str> = state.text().split('\n').collect();
        assert_eq!(
            lines.concat().replace(char::is_whitespace, ""),
            text.replace(char::is_whitespace, ""),
            "{text:?} at {at}: {:?}",
            state.text()
        );
    }
    // Between brackets the closer goes to a line of its own.
    let mut state = EditorState::new("x()", Config::default()).with_selection(EditorSelection::single(2, 2));
    state.run(|state| run_command(state, EditorCommand::Enter, &ctx));
    assert_eq!(state.text().matches('\n').count(), 2, "{:?}", state.text());
}

/// A selection whose whole text another change replaces stays a valid
/// range (it selects the replacement), and typing into it works.
#[test]
fn selection_replaced_whole_stays_valid() {
    use editor_core::selection::EditorSelection;
    let state = EditorState::new("abcdef", Config::default()).with_selection(EditorSelection::single(2, 4));
    // Replace 1..5 (around the selection) with "XYZ".
    let tr = state.update([ChangeSpec::replace(1, 5, "XYZ")]);
    let mapped = state.selection().map(tr.changes.desc(), -1);
    let range = mapped.main();
    assert!(range.from <= range.to, "{range:?}");
    assert_eq!((range.from, range.to), (1, 4));
    let mut state = state;
    state.apply(tr);
    let mut state = state.with_selection(mapped);
    let typed = editor_core::input::insert_text(&state, " ").expect("typing applies");
    state.apply(typed);
    assert_eq!(state.text(), "a f");
}
