//! The terminal in Vim mode (docs/keymaps.md → The terminal in Vim mode;
//! docs/research/keymaps.md §4.3, §5.8): always insert, every key the
//! shell's (Esc and ⌃W included) except ⌃H ⌃J ⌃K ⌃L, which go to the next
//! pane unless a full-screen program has the alternate screen
//! (vim-tmux-navigator; Macklin, November 3, 2026), until ⌃\ ⌃N enters
//! terminal-normal, Neovim's escape hatch.
//!
//! Terminal-normal reads the scrollback with a cursor of its own:
//! - `j` `k` `h` `l` (and the arrows), `0` `$`, ⌃D ⌃U ⌃F ⌃B, `gg` `G`, counts;
//! - `w` `b` `e` and `W` `B` `E`, Vim's word motions across rows;
//! - `[[` `]]` to the previous and next prompt, where the shell marks them
//!   with OSC 133 (Ghostty records the marks; a shell without them says so);
//! - `/` and `?` search (the Vim layer's prompt), `n` `N` again;
//! - `v` and `V` select by character and by line, `y` copies (`yy` the line);
//! - `i` `a` `I` `A` go back to the shell, at the bottom.
//!
//! The leader, ⌃W, ⌃hjkl, `:` and `gt` go to the app's Vim layer. Every
//! other key is swallowed, so nothing types into the shell.

use super::TerminalPane;
use crate::vim_mode::EditorKey;
use editor_core::vim::{Key, KeyCode};
use gpui_kit::*;

/// What a key typed in terminal-normal begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pending {
    G,
    Previous,
    Next,
    Yank,
}

/// Terminal-normal's state.
#[derive(Clone, Debug, Default)]
pub struct Normal {
    /// (column, screen row).
    cursor: (u16, u64),
    /// Visual mode's anchor, and whether it selects whole lines.
    visual: Option<((u16, u64), bool)>,
    pending: Option<Pending>,
    count: Option<usize>,
    /// The last search and its direction (`true` forward).
    search: Option<(String, bool)>,
}

/// The pane's Vim state: insert (`normal` None) or terminal-normal, and
/// whether ⌃\ began ⌃\ ⌃N.
#[derive(Default)]
pub struct TermVim {
    normal: Option<Normal>,
    escape: bool,
}

/// The mode's badge for the pane header.
pub fn badge(normal: bool, visual: bool) -> (&'static str, ::ui::Tone) {
    match (normal, visual) {
        (true, true) => ("VISUAL", ::ui::Tone::Warning),
        (true, false) => ("NORMAL", ::ui::Tone::Neutral),
        _ => ("INSERT", ::ui::Tone::Accent),
    }
}

/// The row of the next match of `needle` from `from` (exclusive), wrapping
/// around: `forward` down, else up. Case-insensitive unless `needle` has a
/// capital (Vim's `smartcase`).
pub fn find_row(rows: &[String], needle: &str, from: u64, forward: bool) -> Option<u64> {
    if needle.is_empty() || rows.is_empty() {
        return None;
    }
    let smart = needle.chars().any(char::is_uppercase);
    let needle_lower = needle.to_lowercase();
    let hit = |row: &String| if smart { row.contains(needle) } else { row.to_lowercase().contains(&needle_lower) };
    let n = rows.len() as u64;
    (1..=n).map(|step| if forward { (from + step) % n } else { (from + n * 2 - step) % n }).find(|&row| hit(&rows[row as usize]))
}

/// Vim's word motions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    /// `w`: the next word's start.
    Next,
    /// `b`: this or the previous word's start.
    Back,
    /// `e`: this or the next word's end.
    End,
}

/// Where a word motion from `(column, row)` lands in `rows`, `count`
/// times: words are runs of letters, digits and `_`, or runs of other
/// non-blank characters; `big` (`W` `B` `E`) makes every non-blank run a
/// word. Row ends are blanks, so motions cross rows, as in Vim.
pub fn word_motion(rows: &[String], from: (u16, u64), motion: Word, big: bool, count: usize) -> (u16, u64) {
    // Every cell in order, with a blank at each row's end.
    let mut cells: Vec<(u16, u64, char)> = Vec::new();
    let mut at = None;
    for (r, text) in rows.iter().enumerate() {
        for (c, ch) in text.chars().enumerate() {
            if (c as u16, r as u64) == from {
                at = Some(cells.len());
            }
            cells.push((c as u16, r as u64, ch));
        }
        if at.is_none() && r as u64 == from.1 {
            // Past the row's text: its end.
            at = Some(cells.len());
        }
        cells.push((text.chars().count() as u16, r as u64, '\n'));
    }
    let Some(mut i) = at else { return from };
    let class = |ch: char| {
        if ch.is_whitespace() {
            0
        } else if big || ch.is_alphanumeric() || ch == '_' {
            1
        } else {
            2
        }
    };
    let last = cells.len().saturating_sub(1);
    for _ in 0..count.max(1) {
        match motion {
            Word::Next => {
                let start = class(cells[i].2);
                if start != 0 {
                    while i < last && class(cells[i].2) == start {
                        i += 1;
                    }
                }
                while i < last && class(cells[i].2) == 0 {
                    i += 1;
                }
            }
            Word::End => {
                if i < last {
                    i += 1;
                }
                while i < last && class(cells[i].2) == 0 {
                    i += 1;
                }
                let run = class(cells[i].2);
                while i < last && class(cells[i + 1].2) == run && run != 0 {
                    i += 1;
                }
            }
            Word::Back => {
                i = i.saturating_sub(1);
                while i > 0 && class(cells[i].2) == 0 {
                    i -= 1;
                }
                let run = class(cells[i].2);
                while i > 0 && run != 0 && class(cells[i - 1].2) == run {
                    i -= 1;
                }
            }
        }
    }
    (cells[i].0, cells[i].1)
}

/// The prompt before (`forward` false) or after `row`.
pub fn prompt_from(prompts: &[u64], row: u64, forward: bool) -> Option<u64> {
    if forward { prompts.iter().copied().find(|&p| p > row) } else { prompts.iter().rev().copied().find(|&p| p < row) }
}

impl TerminalPane {
    /// Registers the terminal with `vim_mode`'s interceptor: in Vim mode,
    /// its keys come to [`Self::vim_key`] first.
    pub(super) fn register_vim(&self, cx: &mut Context<Self>) {
        let pane = cx.entity().downgrade();
        crate::vim_mode::register_own_pane_keys(&self.focus_handle, move |keystroke, window, cx| {
            pane.update(cx, |pane, cx| pane.vim_key(keystroke, window, cx)).unwrap_or(EditorKey::Own)
        });
    }

    /// Whether terminal-normal is on (text input stays out then).
    pub fn in_normal(&self) -> bool {
        self.vim.normal.is_some()
    }

    /// The pane header's badge.
    pub fn vim_badge(&self) -> (&'static str, ::ui::Tone) {
        badge(self.vim.normal.is_some(), self.vim.normal.as_ref().is_some_and(|n| n.visual.is_some()))
    }

    /// Terminal-normal's cursor, (column, screen row), for verification runs.
    pub fn normal_cursor_for_test(&self) -> Option<(u16, u64)> {
        self.vim.normal.as_ref().map(|n| n.cursor)
    }

    /// The normal-mode cursor's cell in view, (row, column), to draw.
    pub(super) fn normal_cursor(&self) -> Option<(usize, usize)> {
        let normal = self.vim.normal.as_ref()?;
        let (_, offset, len) = self.terminal.as_ref()?.scroll_position();
        let (column, row) = normal.cursor;
        (row >= offset && row < offset + len).then(|| ((row - offset) as usize, column as usize))
    }

    fn vim_key(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> EditorKey {
        let m = &keystroke.modifiers;
        if m.platform {
            return EditorKey::Own;
        }
        let Some(key) = crate::vim_mode::key_of(keystroke) else { return EditorKey::Own };
        if self.vim.normal.is_none() {
            // ⌃\ ⌃N: Neovim's escape hatch; ⌃\ and any other key go to the shell.
            let ctrl_backslash = key.ctrl && key.code == KeyCode::Char('\\');
            if self.vim.escape {
                self.vim.escape = false;
                if key.ctrl && key.code == KeyCode::Char('n') {
                    self.enter_normal(cx);
                    return EditorKey::Taken;
                }
                if let Some(terminal) = &self.terminal {
                    terminal.write(vec![0x1c]);
                }
                return if ctrl_backslash { EditorKey::Taken } else { EditorKey::Own };
            }
            if ctrl_backslash {
                self.vim.escape = true;
                return EditorKey::Taken;
            }
            // ⌃H ⌃J ⌃K ⌃L go to the next pane from the shell, as
            // vim-tmux-navigator does; while a full-screen program (Vim,
            // less, htop: the alternate screen) runs, they are its.
            let pane_key = key.ctrl && !key.alt && !key.shift && !key.cmd && matches!(key.code, KeyCode::Char('h' | 'j' | 'k' | 'l'));
            if pane_key && !self.terminal.as_ref().is_some_and(|t| t.alt_screen()) {
                return EditorKey::App(vec![key]);
            }
            return EditorKey::Own;
        }
        self.normal_key(key, window, cx)
    }

    fn enter_normal(&mut self, cx: &mut Context<Self>) {
        let Some(terminal) = self.terminal.clone() else { return };
        log::info!("terminal: terminal-normal");
        self.vim.normal = Some(Normal { cursor: terminal.cursor_on_screen(), ..Normal::default() });
        cx.emit(super::TerminalPaneEvent::VimMode);
        cx.notify();
    }

    /// Back to the shell (`i`, `a`): at the bottom, nothing selected.
    pub(super) fn leave_normal(&mut self, cx: &mut Context<Self>) {
        if self.vim.normal.take().is_none() {
            return;
        }
        if let Some(terminal) = &self.terminal {
            terminal.clear_selection();
            terminal.scroll_to_bottom();
        }
        cx.emit(super::TerminalPaneEvent::VimMode);
        cx.notify();
    }

    fn normal_key(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) -> EditorKey {
        let Some(terminal) = self.terminal.clone() else { return EditorKey::Taken };
        let Some(mut normal) = self.vim.normal.clone() else { return EditorKey::Own };
        let (total, offset, len) = terminal.scroll_position();
        let (columns, _) = terminal.size();
        let last_row = total.saturating_sub(1);
        let count = normal.count.take();
        let n = count.unwrap_or(1) as u64;
        let pending = normal.pending.take();
        let plain = !key.ctrl && !key.alt;
        let mut leave = false;
        let mut copy = None;
        let mut passed = None;
        match (pending, key.code) {
            (Some(Pending::G), KeyCode::Char('g')) if plain => {
                normal.cursor.1 = count.map_or(0, |c| (c as u64).saturating_sub(1).min(last_row))
            }
            (Some(Pending::G), _) => passed = Some(vec![Key::char('g'), key]),
            (Some(Pending::Previous), KeyCode::Char('[')) | (Some(Pending::Next), KeyCode::Char(']')) if plain => {
                let forward = pending == Some(Pending::Next);
                let prompts = terminal.prompt_rows();
                if prompts.is_empty() {
                    crate::vim_layer::say("No prompt marks here: the shell doesn’t send OSC 133", window, cx);
                } else if let Some(row) = (0..n).try_fold(normal.cursor.1, |row, _| prompt_from(&prompts, row, forward)) {
                    normal.cursor = (0, row);
                }
            }
            (Some(Pending::Previous), _) => passed = Some(vec![Key::char('['), key]),
            (Some(Pending::Next), _) => passed = Some(vec![Key::char(']'), key]),
            (Some(Pending::Yank), KeyCode::Char('y')) if plain => {
                let end = (normal.cursor.1 + n - 1).min(last_row);
                terminal.select_between((0, normal.cursor.1), (0, end), true);
                copy = terminal.selection_text();
                terminal.clear_selection();
            }
            (Some(Pending::Yank), _) => {}
            (None, KeyCode::Char(c)) if plain && c.is_ascii_digit() && (c != '0' || count.is_some()) => {
                normal.count = Some(count.unwrap_or(0).saturating_mul(10).saturating_add(c as usize - '0' as usize));
            }
            (None, KeyCode::Char('j') | KeyCode::Down | KeyCode::Enter) if plain => normal.cursor.1 = (normal.cursor.1 + n).min(last_row),
            (None, KeyCode::Char('n')) if key.ctrl => normal.cursor.1 = (normal.cursor.1 + n).min(last_row),
            (None, KeyCode::Char('k') | KeyCode::Up) if plain => normal.cursor.1 = normal.cursor.1.saturating_sub(n),
            (None, KeyCode::Char('p')) if key.ctrl => normal.cursor.1 = normal.cursor.1.saturating_sub(n),
            (None, KeyCode::Char('h') | KeyCode::Left) if plain => normal.cursor.0 = normal.cursor.0.saturating_sub(n as u16),
            (None, KeyCode::Char('l') | KeyCode::Right) if plain => {
                normal.cursor.0 = (normal.cursor.0 + n as u16).min(columns.saturating_sub(1) as u16)
            }
            (None, KeyCode::Char('0') | KeyCode::Home) if plain => normal.cursor.0 = 0,
            (None, KeyCode::Char('^')) if plain => normal.cursor.0 = 0,
            (None, KeyCode::Char('$') | KeyCode::End) if plain => {
                let rows = terminal.row_text();
                let width = rows.get(normal.cursor.1 as usize).map_or(0, |r| r.chars().count());
                normal.cursor.0 = width.saturating_sub(1).min(columns.saturating_sub(1)) as u16;
            }
            (None, KeyCode::Char('d')) if key.ctrl => normal.cursor.1 = (normal.cursor.1 + (len / 2).max(1) * n).min(last_row),
            (None, KeyCode::Char('u')) if key.ctrl => normal.cursor.1 = normal.cursor.1.saturating_sub((len / 2).max(1) * n),
            (None, KeyCode::Char('f') | KeyCode::PageDown) if key.ctrl || key.code == KeyCode::PageDown => {
                normal.cursor.1 = (normal.cursor.1 + len.max(1) * n).min(last_row)
            }
            (None, KeyCode::Char('b') | KeyCode::PageUp) if key.ctrl || key.code == KeyCode::PageUp => {
                normal.cursor.1 = normal.cursor.1.saturating_sub(len.max(1) * n)
            }
            (None, KeyCode::Char('g')) if plain => normal.pending = Some(Pending::G),
            (None, KeyCode::Char('G')) if plain => normal.cursor.1 = count.map_or(last_row, |c| (c as u64).saturating_sub(1).min(last_row)),
            (None, KeyCode::Char(c @ ('w' | 'b' | 'e' | 'W' | 'B' | 'E'))) if plain => {
                let motion = match c.to_ascii_lowercase() {
                    'w' => Word::Next,
                    'b' => Word::Back,
                    _ => Word::End,
                };
                normal.cursor = word_motion(&terminal.row_text(), normal.cursor, motion, c.is_ascii_uppercase(), n as usize);
            }
            (None, KeyCode::Char('[')) if plain => normal.pending = Some(Pending::Previous),
            (None, KeyCode::Char(']')) if plain => normal.pending = Some(Pending::Next),
            (None, KeyCode::Char('v')) if plain => {
                normal.visual = if normal.visual.is_some_and(|(_, lines)| !lines) { None } else { Some((normal.cursor, false)) }
            }
            (None, KeyCode::Char('V')) if plain => {
                normal.visual = if normal.visual.is_some_and(|(_, lines)| lines) { None } else { Some((normal.cursor, true)) }
            }
            (None, KeyCode::Char('y')) if plain => {
                if normal.visual.take().is_some() {
                    copy = terminal.selection_text();
                    terminal.clear_selection();
                } else {
                    normal.pending = Some(Pending::Yank);
                }
            }
            (None, KeyCode::Escape) => {
                if normal.visual.take().is_some() {
                    terminal.clear_selection();
                }
            }
            (None, KeyCode::Char(c @ ('/' | '?'))) if plain => {
                self.vim.normal = Some(normal);
                self.open_search(c == '/', window, cx);
                return EditorKey::Taken;
            }
            (None, KeyCode::Char(c @ ('n' | 'N'))) if plain => {
                if let Some((needle, forward)) = normal.search.clone() {
                    let forward = if c == 'n' { forward } else { !forward };
                    match find_row(&terminal.row_text(), &needle, normal.cursor.1, forward) {
                        Some(row) => normal.cursor = (0, row),
                        None => crate::vim_layer::say(&format!("E486: Pattern not found: {needle}"), window, cx),
                    }
                }
            }
            (None, KeyCode::Char('i' | 'a' | 'I' | 'A')) if plain => leave = true,
            // The leader, ⌃W, ⌃hjkl, `:` and `?`: the app's Vim layer. Other
            // keys are swallowed (`x` here is no Close tab).
            (None, KeyCode::Char(' ' | '\\' | ':' | '?')) if !key.alt => passed = Some(vec![key]),
            (None, KeyCode::Char('w' | 'h' | 'j' | 'k' | 'l' | 'o' | 'i')) if key.ctrl && !key.alt => passed = Some(vec![key]),
            (None, _) => {}
        }
        if leave {
            self.vim.normal = Some(normal);
            self.leave_normal(cx);
            return EditorKey::Taken;
        }
        if let Some(text) = copy {
            crate::app_clipboard::write_text(text, cx);
            crate::vim_layer::say("Copied", window, cx);
        }
        // Keep the cursor in view, and the selection following it.
        let (_, row) = normal.cursor;
        if row < offset {
            terminal.scroll_to_row(row);
        } else if len > 0 && row >= offset + len {
            terminal.scroll_to_row(row + 1 - len);
        }
        if let Some((anchor, lines)) = normal.visual {
            terminal.select_between(anchor, normal.cursor, lines);
        }
        let was_visual = self.vim.normal.as_ref().is_some_and(|n| n.visual.is_some());
        let is_visual = normal.visual.is_some();
        self.vim.normal = Some(normal);
        if was_visual != is_visual {
            cx.emit(super::TerminalPaneEvent::VimMode);
        }
        cx.notify();
        match passed {
            Some(keys) => EditorKey::App(keys),
            None => EditorKey::Taken,
        }
    }

    /// `/` and `?`: the Vim layer's prompt, then the match's row.
    fn open_search(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let pane = cx.entity().downgrade();
        let focus = self.focus_handle.clone();
        crate::vim_layer::open_prompt(
            crate::vim_mode::PromptKind::Search { forward },
            move |answer, window, cx| {
                window.focus(&focus, cx);
                let crate::vim_mode::Answer::Submit(_, needle) = answer else { return };
                let _ = pane.update(cx, |pane, cx| {
                    let (Some(terminal), Some(normal)) = (pane.terminal.clone(), pane.vim.normal.as_mut()) else { return };
                    normal.search = Some((needle.clone(), forward));
                    match find_row(&terminal.row_text(), &needle, normal.cursor.1, forward) {
                        Some(row) => {
                            normal.cursor = (0, row);
                            let (_, offset, len) = terminal.scroll_position();
                            if row < offset || row >= offset + len {
                                terminal.scroll_to_row(row.saturating_sub(len / 2));
                            }
                        }
                        None => crate::vim_layer::say(&format!("E486: Pattern not found: {needle}"), window, cx),
                    }
                    cx.notify();
                });
            },
            window,
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would replace the standard one.
    use super::{Word, find_row, prompt_from, word_motion};

    #[test]
    fn word_motions_cross_rows_as_in_vim() {
        let rows: Vec<String> = ["foo.bar baz", "  qux-quux", ""].iter().map(|s| s.to_string()).collect();
        // w: `foo` → `.` → `bar` → `baz` → `qux` (the next row).
        assert_eq!(word_motion(&rows, (0, 0), Word::Next, false, 1), (3, 0));
        assert_eq!(word_motion(&rows, (3, 0), Word::Next, false, 1), (4, 0));
        assert_eq!(word_motion(&rows, (0, 0), Word::Next, false, 3), (8, 0));
        assert_eq!(word_motion(&rows, (8, 0), Word::Next, false, 1), (2, 1));
        // W: whole non-blank runs.
        assert_eq!(word_motion(&rows, (0, 0), Word::Next, true, 1), (8, 0));
        assert_eq!(word_motion(&rows, (8, 0), Word::Next, true, 1), (2, 1));
        // e: the end of this or the next word.
        assert_eq!(word_motion(&rows, (0, 0), Word::End, false, 1), (2, 0));
        assert_eq!(word_motion(&rows, (2, 0), Word::End, false, 1), (3, 0));
        assert_eq!(word_motion(&rows, (0, 0), Word::End, true, 1), (6, 0));
        assert_eq!(word_motion(&rows, (10, 0), Word::End, false, 1), (4, 1));
        // b: back to a word's start, across the row's start.
        assert_eq!(word_motion(&rows, (2, 1), Word::Back, false, 1), (8, 0));
        assert_eq!(word_motion(&rows, (6, 1), Word::Back, false, 1), (5, 1));
        assert_eq!(word_motion(&rows, (6, 1), Word::Back, true, 1), (2, 1));
        assert_eq!(word_motion(&rows, (6, 0), Word::Back, false, 1), (4, 0));
        assert_eq!(word_motion(&rows, (0, 0), Word::Back, false, 1), (0, 0));
    }

    #[test]
    fn search_wraps_and_is_smart_about_case() {
        let rows: Vec<String> = ["$ ls", "Alpha", "beta", "alpha two", "$ "].iter().map(|s| s.to_string()).collect();
        assert_eq!(find_row(&rows, "alpha", 0, true), Some(1));
        assert_eq!(find_row(&rows, "alpha", 1, true), Some(3));
        assert_eq!(find_row(&rows, "alpha", 3, true), Some(1));
        assert_eq!(find_row(&rows, "Alpha", 1, true), Some(1));
        assert_eq!(find_row(&rows, "alpha", 1, false), Some(3));
        assert_eq!(find_row(&rows, "gamma", 0, true), None);
    }

    #[test]
    fn prompts_before_and_after() {
        let prompts = [2, 10, 30];
        assert_eq!(prompt_from(&prompts, 12, false), Some(10));
        assert_eq!(prompt_from(&prompts, 10, false), Some(2));
        assert_eq!(prompt_from(&prompts, 2, false), None);
        assert_eq!(prompt_from(&prompts, 12, true), Some(30));
        assert_eq!(prompt_from(&prompts, 30, true), None);
    }
}
