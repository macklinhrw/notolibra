//! Back and forward in Code (⌃− and ⌃⇧−, VS Code's and Zed's; Vim's ⌃O
//! and ⌃I once the engine's jump list has no entry that way; ⌘[ ⌘] stay
//! indent here; docs/keymaps.md → What shipped): where the cursor was
//! before each move of ten lines or more (VS Code's "significant" cursor
//! change), whatever made it: a definition, a search, `G`, a click.
//! Positions are lines and byte columns, so edits elsewhere in the file
//! don't make them point into the middle of a character.

use super::editor::CodeEditor;
use gpui_kit::*;

/// Moves this many lines or more are remembered.
const JUMP_LINES: usize = 10;
/// Places kept each way.
const KEEP: usize = 50;

#[derive(Debug, Default)]
pub struct NavHistory {
    back: Vec<(usize, usize)>,
    forward: Vec<(usize, usize)>,
    last: Option<(usize, usize)>,
    /// A move back or forward is running: it records nothing.
    traversing: bool,
}

impl NavHistory {
    /// The cursor is at `line` and byte `column` now.
    pub fn moved(&mut self, line: usize, column: usize) {
        let here = (line, column);
        if let Some(last) = self.last
            && !self.traversing
            && last.0.abs_diff(line) >= JUMP_LINES
        {
            self.back.push(last);
            if self.back.len() > KEEP {
                self.back.remove(0);
            }
            self.forward.clear();
        }
        self.last = Some(here);
    }

    /// The place to go back (`back`) or forward to, moving through the
    /// history; `None` at its end.
    pub fn step(&mut self, back: bool) -> Option<(usize, usize)> {
        let here = self.last?;
        let (from, to) = if back { (&mut self.back, &mut self.forward) } else { (&mut self.forward, &mut self.back) };
        let target = from.pop()?;
        to.push(here);
        Some(target)
    }

    pub fn can_go(&self, back: bool) -> bool {
        if back { !self.back.is_empty() } else { !self.forward.is_empty() }
    }
}

impl CodeEditor {
    /// Back (`back`) or forward through the places the cursor jumped from;
    /// false when there is none that way.
    pub fn go_in_history(&mut self, back: bool, cx: &mut Context<Self>) -> bool {
        let Some((line, column)) = self.nav.step(back) else { return false };
        let rope = self.rope();
        let line = line.min(rope.len_lines().saturating_sub(1));
        let start = rope.line_to_byte(line);
        let end = start + rope.line(line).len_bytes();
        let at = (start + column).min(end);
        let at = rope.char_to_byte(rope.byte_to_char(at)).max(start);
        let character = rope.byte_slice(start..at).to_string().encode_utf16().count();
        self.nav.traversing = true;
        self.reveal_position(line, character, cx);
        self.nav.traversing = false;
        true
    }

    /// Whether back (`back`) or forward has somewhere to go, for checks.
    pub fn can_go_for_test(&self, back: bool) -> bool {
        self.nav.can_go(back)
    }
}

#[cfg(test)]
mod tests {
    use super::NavHistory;

    #[test]
    fn jumps_are_remembered_and_walked() {
        let mut nav = NavHistory::default();
        nav.moved(0, 0);
        nav.moved(3, 1);
        assert!(!nav.can_go(true), "small moves aren't jumps");
        nav.moved(40, 2);
        nav.moved(80, 0);
        assert_eq!(nav.step(true), Some((40, 2)));
        nav.traversing = true;
        nav.moved(40, 2);
        nav.traversing = false;
        assert_eq!(nav.step(true), Some((3, 1)));
        nav.traversing = true;
        nav.moved(3, 1);
        nav.traversing = false;
        assert_eq!(nav.step(true), None);
        assert_eq!(nav.step(false), Some((40, 2)));
        nav.traversing = true;
        nav.moved(40, 2);
        nav.traversing = false;
        // A new jump drops what was ahead.
        nav.moved(90, 0);
        assert!(!nav.can_go(false));
    }
}
