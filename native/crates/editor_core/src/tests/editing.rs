//! Editor-level tests: the key and input pipeline in the live editor's
//! configuration, the CodeMirror fallbacks it reaches, and plain commands.
//! Expectations follow CodeMirror 6's behaviour for the same input.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{marked, run, show};
use crate::commands::{copied, group_at, line_range_at};
use crate::input::{
    CompositionPhase, EditorCommand as K, compose, insert_text, paste, run_command,
};
use crate::{CommandContext, Config, EditorState, FocusTarget, NoView, ViewHooks};

fn live(doc: &str) -> EditorState {
    marked(doc, Config::default())
}

fn source(doc: &str) -> EditorState {
    marked(
        doc,
        Config {
            live: false,
            ..Config::default()
        },
    )
}

fn key(state: &mut EditorState, command: K) -> bool {
    let ctx = CommandContext::default();
    run(state, |s| run_command(s, command, &ctx))
}

fn typed(state: &mut EditorState, text: &str) {
    for c in text.chars() {
        let c = c.to_string();
        assert!(run(state, |s| insert_text(s, &c)));
    }
}

fn after(doc: &str, command: K) -> String {
    let mut state = live(doc);
    key(&mut state, command);
    show(&state)
}

#[test]
fn enter_continues_quotes_and_renumbers_ordered_lists() {
    assert_eq!(after("> a‸", K::Enter), "> a\n> ‸");
    assert_eq!(after("1. a‸\n2. b", K::Enter), "1. a\n2. ‸\n3. b");
    assert_eq!(after("plain‸", K::Enter), "plain\n‸");
    assert_eq!(after("  indented‸", K::Enter), "  indented\n  ‸");
    // insertNewlineAndIndent splits brackets onto their own line.
    assert_eq!(after("f(‸)", K::Enter), "f(\n‸\n)");
    // Two empty quoted lines in a row leave the quote.
    let mut state = live("> a‸");
    key(&mut state, K::Enter);
    key(&mut state, K::Enter);
    assert_eq!(show(&state), "> a\n>\n> ‸");
    key(&mut state, K::Enter);
    assert_eq!(show(&state), "> a\n\n‸");
}

#[test]
fn enter_in_a_code_block_keeps_indentation_only() {
    assert_eq!(after("```\n  - x‸\n```", K::Enter), "```\n  - x\n  ‸\n```");
}

#[test]
fn source_editor_enter_uses_lang_markdown_with_loose_lists() {
    // Without the live list keymap, lang-markdown's own Enter runs.
    let mut state = source("- a‸");
    key(&mut state, K::Enter);
    assert_eq!(show(&state), "- a\n- ‸");
    // On an empty second item it makes the list loose rather than leave it.
    key(&mut state, K::Enter);
    assert_eq!(show(&state), "- a\n\n- ‸");
}

#[test]
fn pairing_runs_before_list_commands() {
    let mut state = live("‸");
    typed(&mut state, "*");
    assert_eq!(show(&state), "*‸*");
    // Space after a generated star at line start makes a bullet.
    typed(&mut state, " ");
    assert_eq!(show(&state), "* ‸");
    typed(&mut state, "x");
    key(&mut state, K::Enter);
    assert_eq!(show(&state), "* x\n* ‸");
    // Only generated fences close on Enter; a typed-out one just breaks the line.
    let mut state = live("```‸");
    key(&mut state, K::Enter);
    assert_eq!(show(&state), "```\n‸");
    let mut state = live("‸");
    typed(&mut state, "```");
    key(&mut state, K::Enter);
    assert_eq!(show(&state), "```\n‸\n```");
}

#[test]
fn backspace_falls_through_pairing_lists_and_markup() {
    // A generated pair goes in one step.
    let mut state = live("a ‸");
    typed(&mut state, "_");
    assert_eq!(show(&state), "a _‸_");
    key(&mut state, K::Backspace);
    assert_eq!(show(&state), "a ‸");
    // deleteMarkupBackward removes a quote marker.
    assert_eq!(after("> ‸", K::Backspace), "‸");
    assert_eq!(after("> a\n> ‸", K::Backspace), "> a\n‸");
    // Smart backspace within indentation removes an indent unit.
    assert_eq!(after("    ‸x", K::Backspace), "  ‸x");
    assert_eq!(after("ab‸", K::Backspace), "a‸");
    assert_eq!(after("a\n‸b", K::Backspace), "a‸b");
}

#[test]
fn backspace_deletes_whole_graphemes() {
    assert_eq!(after("a👍🏽‸", K::Backspace), "a‸");
    assert_eq!(after("ae\u{301}‸", K::Backspace), "a‸");
    assert_eq!(after("‸e\u{301}x", K::Delete), "‸x");
    assert_eq!(after("🇯🇵🇫🇷‸", K::Backspace), "🇯🇵‸");
}

#[test]
fn word_and_line_deletion_follow_macos_bindings() {
    assert_eq!(after("hello world‸", K::DeleteGroupBackward), "hello ‸");
    // A single space before the cursor goes with the word before it.
    assert_eq!(after("hello ‸", K::DeleteGroupBackward), "‸");
    assert_eq!(after("foo.bar‸", K::DeleteGroupBackward), "foo.‸");
    assert_eq!(after("‸foo bar", K::DeleteGroupForward), "‸ bar");
    assert_eq!(after("a\n‸b", K::DeleteGroupBackward), "a‸b");
    assert_eq!(
        after("one\nfoo bar‸", K::DeleteLineBoundaryBackward),
        "one\n‸"
    );
    assert_eq!(after("one\n‸foo", K::DeleteLineBoundaryBackward), "one‸foo");
    assert_eq!(after("fo‸o bar\nx", K::DeleteLineBoundaryForward), "fo‸\nx");
    assert_eq!(after("ab‸\ncd", K::DeleteToLineEnd), "ab‸cd");
    assert_eq!(after("he«llo» world", K::DeleteGroupBackward), "he‸ world");
}

#[test]
fn cursor_motion_by_grapheme_word_line_and_document() {
    assert_eq!(after("a‸é b", K::CharRight { extend: false }), "aé‸ b");
    assert_eq!(after("a‸\nb", K::CharRight { extend: false }), "a\n‸b");
    assert_eq!(after("a«bc»d", K::CharLeft { extend: false }), "a‸bcd");
    assert_eq!(
        after("‸foo bar", K::GroupRight { extend: false }),
        "foo‸ bar"
    );
    assert_eq!(
        after("foo‸ bar", K::GroupRight { extend: false }),
        "foo bar‸"
    );
    assert_eq!(
        after("foo‸\n bar", K::GroupRight { extend: false }),
        "foo\n bar‸"
    );
    assert_eq!(
        after("foo bar‸", K::GroupLeft { extend: false }),
        "foo ‸bar"
    );
    assert_eq!(after("a, b‸", K::GroupLeft { extend: false }), "a, ‸b");
    assert_eq!(after("  ab‸c", K::Home { extend: false }), "  ‸abc");
    assert_eq!(after("  ‸abc", K::Home { extend: false }), "‸  abc");
    assert_eq!(after("a‸bc\nd", K::End { extend: false }), "abc‸\nd");
    assert_eq!(after("x\nab‸c", K::DocStart { extend: false }), "‸x\nabc");
    assert_eq!(after("x‸\nabc", K::DocEnd { extend: false }), "x\nabc‸");
    assert_eq!(after("ab‸c", K::GroupLeft { extend: true }), "«ab»c");
}

#[test]
fn selection_extension_keeps_the_anchor() {
    let mut state = live("ab‸cd");
    key(&mut state, K::CharRight { extend: true });
    key(&mut state, K::CharRight { extend: true });
    let main = state.selection().main();
    assert_eq!((main.anchor(), main.head()), (2, 4));
    key(&mut state, K::GroupLeft { extend: true });
    let main = state.selection().main();
    assert_eq!((main.anchor(), main.head()), (2, 0));
    key(&mut state, K::SimplifySelection);
    assert_eq!(show(&state), "‸abcd");
}

#[test]
fn vertical_motion_falls_back_to_logical_columns() {
    let mut state = live("abc‸def\nx\nabcdefg");
    key(&mut state, K::LineDown { extend: false });
    assert_eq!(show(&state), "abcdef\nx‸\nabcdefg");
    key(&mut state, K::LineDown { extend: false });
    assert_eq!(
        show(&state),
        "abcdef\nx\nabc‸defg",
        "the goal column is kept"
    );
    key(&mut state, K::LineDown { extend: false });
    assert_eq!(show(&state), "abcdef\nx\nabcdefg‸");
}

#[test]
fn home_goes_to_list_text_and_extends_without_it() {
    assert_eq!(
        after("- [ ] ta‸sk", K::Home { extend: false }),
        "- [ ] ‸task"
    );
    assert_eq!(after("- ta‸sk", K::LineStart { extend: false }), "- ‸task");
    let mut state = live("- ta‸sk");
    key(&mut state, K::Home { extend: true });
    let main = state.selection().main();
    assert_eq!((main.anchor(), main.head()), (4, 0));
}

#[test]
fn select_all_word_and_line() {
    let mut state = live("one two‸\nthree");
    key(&mut state, K::SelectAll);
    assert_eq!(show(&state), "«one two\nthree»");
    let state = live("‸hello, world");
    let word = group_at(&state, 9, 1);
    assert_eq!((word.from, word.to), (7, 12));
    let punctuation = group_at(&state, 5, 1);
    assert_eq!((punctuation.from, punctuation.to), (5, 6));
    let end = group_at(&state, 12, 1);
    assert_eq!((end.from, end.to), (7, 12));
    let line = line_range_at(&live("‸a\nbc\nd"), 3);
    assert_eq!((line.from, line.to), (2, 5));
    let mut state = live("a\nb‸c\nd");
    key(&mut state, K::SelectLine);
    assert_eq!(show(&state), "a\n«bc\n»d");
}

#[test]
fn tab_indents_lists_and_otherwise_indents_the_line() {
    assert_eq!(after("- a\n- b‸", K::Tab), "- a\n  - b‸");
    assert_eq!(after("- a\n  - b‸", K::ShiftTab), "- a\n- b‸");
    assert_eq!(after("pro‸se", K::Tab), "  pro‸se");
    // indentLess removes one unit of columns: three spaces leave one.
    assert_eq!(after("   pro‸se", K::ShiftTab), " pro‸se");
    // The first item can't indent: handled, nothing changes.
    let mut state = live("- a‸");
    assert!(key(&mut state, K::Tab));
    assert_eq!(show(&state), "- a‸");
}

#[test]
fn typing_at_a_bare_marker_adds_the_separator() {
    let mut state = live("-‸");
    typed(&mut state, "x");
    assert_eq!(show(&state), "- x‸");
    let mut state = live("1.‸");
    typed(&mut state, "a");
    assert_eq!(show(&state), "1. a‸");
    let mut state = live("-‸");
    typed(&mut state, "--");
    assert_eq!(show(&state), "---‸", "hyphens stay source syntax");
}

#[test]
fn paste_repairs_bare_markers_and_respects_the_table_boundary() {
    let mut state = live("-‸");
    assert!(run(&mut state, |s| paste(s, "item", None)));
    assert_eq!(show(&state), "- item‸");
    let mut state = live("-‸");
    assert!(run(&mut state, |s| paste(s, " spaced", None)));
    assert_eq!(show(&state), "- spaced‸");
    let mut state = live("| a |\n|---|\n‸\n");
    assert!(run(&mut state, |s| paste(s, "text", None)));
    assert_eq!(show(&state), "| a |\n|---|\n\ntext‸\n");
}

#[test]
fn paste_distributes_lines_over_cursors_and_inserts_linewise_copies() {
    let mut state = live("a‸\nb");
    let copy = copied(&state);
    assert!(copy.linewise);
    assert_eq!(copy.text, "a");
    assert!(run(&mut state, |s| paste(s, &copy.text, Some(&copy.text))));
    assert_eq!(state.text(), "a\na\nb");
    let mut state = live("x‸");
    assert!(run(&mut state, |s| paste(s, "one\r\ntwo", None)));
    assert_eq!(show(&state), "xone\ntwo‸");
}

struct Clock(Arc<AtomicU64>);

fn clocked(doc: &str) -> (EditorState, Clock) {
    let time = Arc::new(AtomicU64::new(1_000_000));
    let source = time.clone();
    let state = live(doc).with_clock(Arc::new(move || source.load(Ordering::SeqCst)));
    (state, Clock(time))
}

impl Clock {
    fn tick(&self, ms: u64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

#[test]
fn typing_groups_into_undo_steps_and_pairing_isolates() {
    let (mut state, clock) = clocked("‸");
    for c in ["h", "i", " "] {
        typed(&mut state, c);
        clock.tick(100);
    }
    clock.tick(1_000);
    typed(&mut state, "there ");
    // No pair directly after a word character.
    typed(&mut state, "a*");
    assert_eq!(show(&state), "hi there a*‸");
    clock.tick(1_000);
    typed(&mut state, " *x");
    assert_eq!(show(&state), "hi there a* *x‸*");
    // The pair is isolated only before it, so the typing after joins it.
    key(&mut state, K::Undo);
    assert_eq!(show(&state), "hi there a* ‸");
    key(&mut state, K::Undo);
    assert_eq!(show(&state), "hi there a*‸");
    key(&mut state, K::Undo);
    assert_eq!(show(&state), "hi ‸");
    key(&mut state, K::Undo);
    assert_eq!(show(&state), "‸");
    key(&mut state, K::Redo);
    assert_eq!(show(&state), "hi ‸");
}

#[test]
fn list_enter_is_its_own_undo_step() {
    let (mut state, _clock) = clocked("- a‸\n  - child");
    key(&mut state, K::Enter);
    assert_eq!(show(&state), "- a\n  - ‸\n  - child");
    typed(&mut state, "b");
    key(&mut state, K::Undo);
    assert_eq!(show(&state), "- a\n  - ‸\n  - child");
    key(&mut state, K::Undo);
    assert_eq!(show(&state), "- a‸\n  - child");
}

#[test]
fn ime_composition_is_one_undo_step_without_pairing() {
    let (mut state, clock) = clocked("ab‸");
    let at = state.selection().main().head();
    assert!(run(&mut state, |s| compose(
        s,
        at,
        at,
        "*",
        None,
        CompositionPhase::Start
    )));
    clock.tick(2_000);
    assert!(run(&mut state, |s| compose(
        s,
        at,
        at + 1,
        "か",
        None,
        CompositionPhase::Update
    )));
    clock.tick(2_000);
    assert!(run(&mut state, |s| compose(
        s,
        at,
        at + "か".len(),
        "漢字",
        Some((0, "漢字".len())),
        CompositionPhase::Update
    )));
    assert_eq!(show(&state), "ab«漢字»");
    key(&mut state, K::Undo);
    assert_eq!(show(&state), "ab‸");
}

/// Logseq: in a focused (zoomed) item, Enter keeps the new item in its
/// branch, as its first child, even when the item has no children yet.
#[test]
fn enter_in_a_focused_item_stays_in_its_branch() {
    for (doc, expected) in [("- a‸\n  - child", "- a\n  - ‸\n  - child"), ("- a‸\n- b", "- a\n  - ‸\n- b")] {
        let mut state = live(doc);
        let ctx = CommandContext {
            focus: Some(FocusTarget { anchor: 0, to: 3 }),
            ..CommandContext::default()
        };
        let tr = run_command(&state, K::Enter, &ctx).unwrap();
        state.apply(tr);
        assert_eq!(show(&state), expected);
    }
}

#[test]
fn read_only_documents_ignore_edits_but_allow_motion() {
    let mut state = marked(
        "a‸b",
        Config {
            read_only: true,
            ..Config::default()
        },
    );
    for command in [
        K::Enter,
        K::Backspace,
        K::Delete,
        K::Tab,
        K::DeleteGroupBackward,
    ] {
        assert!(!key(&mut state, command), "{command:?}");
    }
    assert!(!run(&mut state, |s| insert_text(s, "x")));
    assert!(key(&mut state, K::CharRight { extend: false }));
    assert_eq!(show(&state), "ab‸");
}

/// Hidden syntax is atomic: motion and deletion skip it.
struct HiddenRange(usize, usize);

impl ViewHooks for HiddenRange {
    fn skip_atomic(&self, _state: &EditorState, pos: usize, forward: bool) -> usize {
        if pos > self.0 && pos < self.1 {
            if forward { self.1 } else { self.0 }
        } else {
            pos
        }
    }
}

#[test]
fn atomic_ranges_are_skipped_by_hooks() {
    let view = HiddenRange(1, 3);
    let ctx = CommandContext::with_view(&view);
    let mut state = live("a**‸b");
    // Deleting backward from after "**" (an atomic range 1..3) removes it whole.
    assert!(run(&mut state, |s| run_command(
        s,
        K::CharLeft { extend: false },
        &ctx
    )));
    assert_eq!(show(&state), "a‸**b");
    let mut state = live("a‸**b");
    assert!(run(&mut state, |s| run_command(
        s,
        K::CharRight { extend: false },
        &ctx
    )));
    assert_eq!(show(&state), "a**‸b");
    let mut state = live("a**‸b");
    assert!(run(&mut state, |s| run_command(
        s,
        K::DeleteCharBackward,
        &ctx
    )));
    assert_eq!(show(&state), "a‸b");
    let _ = NoView;
}

#[test]
fn platform_replacements_outside_the_selection_map_the_cursor() {
    // Autocorrect replacing an earlier word keeps the cursor after it.
    let mut state = live("teh cat‸");
    assert!(run(&mut state, |s| crate::input::insert_text_in_range(
        s, 0, 3, "the"
    )));
    assert_eq!(show(&state), "the cat‸");
}

/// Enter in front matter edits YAML: the keys after a tag list stay where
/// they are, in the source editor and the live one (Macklin, October 25,
/// 2026: "pressing enter caused the next section to go under the bullet i
/// just created").
#[test]
fn enter_in_front_matter_continues_the_yaml_list() {
    let doc = "---\ndate: \"2026-10-24\"\ntags:\n  - unique-note‸\naliases: []\nrelated:\n  - \"[[2026-10-24]]\"\n---\n\n# Heading\n";
    for mut state in [source(doc), live(doc)] {
        assert!(key(&mut state, K::Enter));
        assert_eq!(state.text(), "---\ndate: \"2026-10-24\"\ntags:\n  - unique-note\n  - \naliases: []\nrelated:\n  - \"[[2026-10-24]]\"\n---\n\n# Heading\n");
        typed(&mut state, "teaching");
        // Enter on the next, empty item clears it: the list ends.
        assert!(key(&mut state, K::Enter));
        assert!(key(&mut state, K::Enter));
        assert_eq!(state.text(), "---\ndate: \"2026-10-24\"\ntags:\n  - unique-note\n  - teaching\n\naliases: []\nrelated:\n  - \"[[2026-10-24]]\"\n---\n\n# Heading\n");
    }
    // A key keeps its indentation; Tab indents rather than nesting a list.
    let mut state = source("---\nmeta:\n  name: x‸\n---\n");
    assert!(key(&mut state, K::Enter));
    assert_eq!(state.text(), "---\nmeta:\n  name: x\n  \n---\n");
    // After the front matter, Markdown lists continue as before.
    let mut state = live("---\na: 1\n---\n- item‸\n");
    assert!(key(&mut state, K::Enter));
    assert_eq!(state.text(), "---\na: 1\n---\n- item\n- \n");
}
