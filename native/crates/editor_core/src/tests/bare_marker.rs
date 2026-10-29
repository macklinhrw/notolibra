//! Text put after a bare list marker (`-` with nothing after it) gets the
//! marker's separator, whatever handles the key. Markdown pairing, closed
//! brackets and the math aids each insert their own text before plain
//! typing would, which once left `-[[]]` and `` -`` `` (October 20, 2026).
//! These run every printable character through the app's typing path
//! (`input::type_text`, which the note editor calls), so an aid added
//! there later is covered too.

use super::state_at;
use crate::history::undo;
use crate::input::{paste, type_text};
use crate::math::MathSettings;
use crate::{Config, EditorState};

/// Types `keys` one character at a time, as the note editor does.
fn typed(state: &mut EditorState, keys: &str) {
    for c in keys.chars() {
        let text = c.to_string();
        let main = state.selection().main();
        let edit = type_text(state, main.from, main.to, &text, &MathSettings::default()).expect("typing is handled");
        state.apply(edit.tr);
    }
}

fn after(doc: &str, keys: &str) -> (String, usize) {
    let mut state = state_at(doc, doc.len(), Config::default());
    typed(&mut state, keys);
    (state.text().to_string(), state.selection().main().head())
}

/// Every printable ASCII character but space after each kind of bare
/// marker, top-level and nested, starts the item's text after one
/// separator, and one undo puts the bare marker back.
#[test]
fn every_character_after_a_bare_marker_gets_the_separator() {
    let markers = ["-", "*", "+", "1.", "2)", "  -", "- one\n\t*", "- one\n-", "1. one\n2."];
    for marker in markers {
        let line_start = marker.rfind('\n').map_or(0, |i| i + 1);
        let bare = &marker[line_start..];
        for c in '!'..='~' {
            // `---` is source syntax: hyphens after `-` stay together.
            if bare.trim() == "-" && c == '-' {
                continue;
            }
            let mut state = state_at(marker, marker.len(), Config::default());
            typed(&mut state, &c.to_string());
            let text = state.text().to_string();
            let line = &text[line_start..];
            assert!(
                line.starts_with(&format!("{bare} {c}")),
                "{marker:?} then {c:?} gave {text:?}"
            );
            assert!(state.selection().main().head() > marker.len() + 1, "{marker:?} then {c:?}: caret");
            let tr = undo(&state).expect("undo");
            state.apply(tr);
            assert_eq!(state.text().to_string(), marker, "{marker:?} then {c:?}: undo");
        }
    }
}

#[test]
fn links_code_and_math_after_a_bare_bullet() {
    assert_eq!(after("", "-[["), ("- [[]]".into(), 4));
    assert_eq!(after("", "- [["), ("- [[]]".into(), 4));
    assert_eq!(after("- one\n", "-[[x"), ("- one\n- [[x]]".into(), 11));
    assert_eq!(after("", "-`"), ("- ``".into(), 3));
    // Whatever pairing does with `**`, it does as if the space were typed.
    assert_eq!(after("", "-**"), after("", "- **"));
    assert_eq!(after("", "-$"), after("", "- $"));
    assert_eq!(after("", "-("), ("- ()".into(), 3));
}

#[test]
fn spaces_hyphens_and_non_markers_stay_as_typed() {
    // A space supplies the separator itself, once.
    assert_eq!(after("", "- a"), ("- a".into(), 3));
    assert_eq!(after("", "-  a"), ("-  a".into(), 4));
    // Dividers and YAML fences.
    assert_eq!(after("", "---"), ("---".into(), 3));
    // Under a paragraph a bare `-` is a heading underline, not an item.
    assert_eq!(after("Text\n", "-a"), ("Text\n-a".into(), 7));
    // Inside a word or code, a hyphen isn't a marker.
    assert_eq!(after("a", "-["), ("a-[]".into(), 3));
    assert_eq!(after("```\n", "-["), ("```\n-[]".into(), 6));
}

#[test]
fn paste_after_a_bare_marker_gets_the_separator_once() {
    let mut state = state_at("-", 1, Config::default());
    let tr = paste(&state, "[[Note]]", None).expect("paste");
    state.apply(tr);
    assert_eq!(state.text().to_string(), "- [[Note]]");
    let mut state = state_at("-", 1, Config::default());
    let tr = paste(&state, " already spaced", None).expect("paste");
    state.apply(tr);
    assert_eq!(state.text().to_string(), "- already spaced");
}
