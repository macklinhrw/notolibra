//! Every editing command, typed text and paste, at random carets and
//! selections in random Markdown full of multibyte characters (emoji, CJK,
//! accents, zero-width joiners): none may panic, and each result must be
//! valid (selections on character boundaries inside the text). Byte offsets
//! ported from UTF-16 code once split characters (Enter beside `日`,
//! Backspace beside `😀`; found by the editor's fuzz check, October 20, 2026).

use editor_core::input::{EditorCommand, insert_text, paste, run_command};
use editor_core::selection::EditorSelection;
use editor_core::state::{Config, EditorState};
use editor_core::view::CommandContext;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        if n == 0 { 0 } else { (self.0 % n as u64) as usize }
    }
}

const PIECES: &[&str] = &[
    "- ",
    "* ",
    "+ ",
    "1. ",
    "2) ",
    "> ",
    ">",
    "# ",
    "## ",
    "- [ ] ",
    "- [x] ",
    "  ",
    "    ",
    "\t",
    "\n",
    "\n\n",
    "```",
    "```js\n",
    "~~~",
    "$$",
    "$",
    "|",
    "| a | 😀 |\n| - | - |\n",
    "**",
    "*",
    "_",
    "`",
    "==",
    "~~",
    "[",
    "]",
    "(",
    ")",
    "{",
    "}",
    "[[",
    "]]",
    "![[x.png]]",
    "<div>",
    "\\",
    "😀",
    "👍🏽",
    "日本",
    "é",
    "e\u{301}",
    "\u{200d}",
    "> 😀 quote\n😀 lazy",
    "- 日本\n  😀 more",
    "> - 😀\n> 😀",
    "👨\u{200d}👩\u{200d}👧",
    "text",
    "word ",
    "@reminder 2026-10-21 09:00 x",
    "^id",
    "#tag",
    "---",
    "===",
];

fn commands() -> Vec<EditorCommand> {
    use EditorCommand::*;
    let mut all = vec![
        Enter,
        ShiftEnter,
        InsertBlankLine,
        Tab,
        ShiftTab,
        IndentMore,
        IndentLess,
        Backspace,
        Delete,
        DeleteCharBackward,
        DeleteGroupBackward,
        DeleteGroupForward,
        DeleteLineBoundaryBackward,
        DeleteLineBoundaryForward,
        DeleteToLineEnd,
        SelectAll,
        SelectLine,
        SimplifySelection,
        Undo,
        Redo,
    ];
    for extend in [false, true] {
        all.extend([
            CharLeft { extend },
            CharRight { extend },
            GroupLeft { extend },
            GroupRight { extend },
            LineUp { extend },
            LineDown { extend },
            Home { extend },
            End { extend },
            LineStart { extend },
            LineEnd { extend },
            DocStart { extend },
            DocEnd { extend },
        ]);
    }
    all
}

fn boundary(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn valid(state: &EditorState) -> Result<(), String> {
    let text = state.text();
    for range in state.selection().ranges() {
        if range.from > range.to {
            return Err(format!("reversed selection {range:?} in {text:?}"));
        }
        for pos in [range.anchor(), range.head()] {
            if pos > text.len() || !text.is_char_boundary(pos) {
                return Err(format!("selection end {pos} isn't a character boundary of {text:?}"));
            }
        }
    }
    Ok(())
}

#[test]
fn commands_never_split_characters() {
    let commands = commands();
    let ctx = CommandContext::default();
    let mut rng = Rng(0xC0FFEE);
    let mut failures: Vec<String> = Vec::new();
    let mut changed = 0usize;
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    for _ in 0..4000 {
        let text: String = (0..1 + rng.below(10)).map(|_| PIECES[rng.below(PIECES.len())]).collect();
        let config = match rng.below(3) {
            0 => Config::default(),
            1 => Config { auto_pair: false, ..Config::default() },
            _ => Config { live: !Config::default().live, ..Config::default() },
        };
        let mut state = EditorState::new(&text, config);
        // A few steps on the same state, so commands meet each other's results.
        for _ in 0..12 {
            let len = state.text().len();
            let a = boundary(state.text(), rng.below(len + 1));
            let b = if rng.below(3) == 0 { boundary(state.text(), rng.below(len + 1)) } else { a };
            state = state.with_selection(EditorSelection::single(a, b));
            let before = (state.text().to_owned(), a, b);
            let step = rng.below(commands.len() + 3);
            let label;
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut state = state.clone();
                if step < commands.len() {
                    state.run(|s| run_command(s, commands[step], &ctx));
                } else if step == commands.len() {
                    let typed = ["*", "`", "[", "(", "=", "~", "$", "_", "😀", "a", " ", "-", ">", "#", "1", ".", "\n", "]", ")", "x"]
                        [rng.below(20)];
                    state.run(|s| insert_text(s, typed));
                } else if step == commands.len() + 1 {
                    let pasted = PIECES[rng.below(PIECES.len())];
                    state.run(|s| paste(s, pasted, None));
                } else {
                    // An outside edit (the file changed on disk), outside the history.
                    let text = state.text().to_owned();
                    let from = boundary(&text, rng.below(text.len() + 1));
                    let to = boundary(&text, from + rng.below(12)).max(from);
                    let changed = format!("{}{}{}", &text[..from], PIECES[rng.below(PIECES.len())], &text[to..]);
                    if let Some(tr) = editor_core::diff::draft_update(&state, &changed) {
                        state.apply(tr);
                    }
                }
                state
            }));
            label = if step < commands.len() {
                format!("{:?}", commands[step])
            } else {
                ["typing", "paste", "outside edit"][step - commands.len()].to_owned()
            };
            match result {
                Ok(next) => {
                    changed += usize::from(next.text() != before.0);
                    if let Err(problem) = valid(&next) {
                        failures.push(format!("{label} on {:?} with {}..{}: {problem}", before.0, before.1, before.2));
                    }
                    state = next;
                }
                Err(panic) => {
                    let message = panic
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                        .unwrap_or_default();
                    failures.push(format!("{label} on {:?} with {}..{} panicked: {message}", before.0, before.1, before.2));
                }
            }
        }
    }
    std::panic::set_hook(previous);
    failures.sort();
    failures.dedup();
    assert!(
        failures.is_empty(),
        "{} failures, first ones:\n{}",
        failures.len(),
        failures.iter().take(12).cloned().collect::<Vec<_>>().join("\n")
    );
    // The commands did edit (the rest moved the caret).
    assert!(changed > 10000, "only {changed} steps changed the text");
}
