//! Line commands of the note editor (docs/keymaps.md → What shipped):
//! Toggle task (⌥⌘↵, `Space e x`), Move line (⌥↑ ⌥↓, `[e` `]e`), Comment
//! (⌘/, `gcc`, visual `gc`) and Vim's `=` for lists. Each works on the
//! whole lines a selection touches and returns the edit and the selection
//! after it; the view applies it as one transaction (one undo step).
//!
//! Comments are Obsidian's `%%…%%`, which the vault's notes came from
//! (docs/research/keymaps.md §5.4: "Comment `%%`"); Reading view and other
//! Markdown readers that don't know them show them as text.

use std::ops::Range;

/// An edit of the text: replacements (ascending, not overlapping) and the
/// selection afterwards, as (anchor, head) in the new text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineEdit {
    pub changes: Vec<(usize, usize, String)>,
    pub selection: (usize, usize),
}

/// The byte range of the lines `from..to` touches, without the last line
/// break; a selection ending at a line's start leaves that line out.
pub fn touched_lines(text: &str, from: usize, to: usize) -> Range<usize> {
    let (from, mut to) = (from.min(to).min(text.len()), from.max(to).min(text.len()));
    if to > from && text[..to].ends_with('\n') {
        to -= 1;
    }
    let start = text[..from].rfind('\n').map_or(0, |i| i + 1);
    let end = text[to..].find('\n').map_or(text.len(), |i| to + i);
    start..end
}

/// A list item's parts: indent, marker (`-`, `1.`), the space after it, and
/// a checkbox's state (`Some(checked)`) with the space after the box.
struct Item<'a> {
    indent: &'a str,
    marker: &'a str,
    space: &'a str,
    checkbox: Option<(bool, usize)>,
}

fn item(line: &str) -> Option<Item<'_>> {
    let indent_len = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = &line[indent_len..];
    let marker_len = if rest.starts_with(['-', '*', '+']) {
        1
    } else {
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        if digits == 0 || digits > 9 || !rest[digits..].starts_with(['.', ')']) {
            return None;
        }
        digits + 1
    };
    let after = &rest[marker_len..];
    let space_len = after.len() - after.trim_start_matches([' ', '\t']).len();
    if space_len == 0 && !after.is_empty() {
        return None;
    }
    let body = &after[space_len..];
    let checkbox = match body.as_bytes() {
        [b'[', c @ (b' ' | b'x' | b'X'), b']', rest @ ..] if rest.is_empty() || rest[0] == b' ' => {
            Some((*c != b' ', 3 + usize::from(!rest.is_empty())))
        }
        _ => None,
    };
    Some(Item { indent: &line[..indent_len], marker: &rest[..marker_len], space: &after[..space_len], checkbox })
}

/// Maps a position in the old text through `changes` (ascending).
fn map_pos(pos: usize, changes: &[(usize, usize, String)]) -> usize {
    let mut delta: isize = 0;
    for (from, to, insert) in changes {
        if *to <= pos {
            delta += insert.len() as isize - (*to - *from) as isize;
        } else if *from < pos {
            // Inside a replaced range: its end.
            return (*from as isize + delta) as usize + insert.len().min(pos - *from);
        } else {
            break;
        }
    }
    (pos as isize + delta).max(0) as usize
}

fn finish(changes: Vec<(usize, usize, String)>, anchor: usize, head: usize) -> Option<LineEdit> {
    if changes.is_empty() {
        return None;
    }
    let selection = (map_pos(anchor, &changes), map_pos(head, &changes));
    Some(LineEdit { changes, selection })
}

/// Each line's start and text in `range`.
fn lines_in(text: &str, range: Range<usize>) -> impl Iterator<Item = (usize, &str)> {
    let start = range.start;
    text[range].split('\n').scan(start, |at, line| {
        let here = *at;
        *at += line.len() + 1;
        Some((here, line))
    })
}

/// Toggle task: a task's box is checked or unchecked, a list item gets a
/// box, and any other line becomes a task (`- [ ] `). Blank lines stay.
pub fn toggle_task(text: &str, anchor: usize, head: usize) -> Option<LineEdit> {
    let mut changes = Vec::new();
    for (start, line) in lines_in(text, touched_lines(text, anchor, head)) {
        if line.trim().is_empty() {
            continue;
        }
        match item(line) {
            Some(Item { indent, marker, space, checkbox: Some((checked, _)) }) => {
                let at = start + indent.len() + marker.len() + space.len() + 1;
                changes.push((at, at + 1, if checked { " " } else { "x" }.to_owned()));
            }
            Some(Item { indent, marker, space, checkbox: None }) => {
                let at = start + indent.len() + marker.len() + space.len();
                changes.push((at, at, if space.is_empty() { " [ ] " } else { "[ ] " }.to_owned()));
            }
            None => {
                let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
                changes.push((start + indent, start + indent, "- [ ] ".to_owned()));
            }
        }
    }
    finish(changes, anchor, head)
}

/// Move line: the lines the selection touches swap with the line above
/// (`up`) or below; the selection moves with them.
pub fn move_lines(text: &str, anchor: usize, head: usize, up: bool) -> Option<LineEdit> {
    let block = touched_lines(text, anchor, head);
    if up {
        let prev_end = block.start.checked_sub(1)?;
        let prev_start = text[..prev_end].rfind('\n').map_or(0, |i| i + 1);
        let moved = format!("{}\n{}", &text[block.clone()], &text[prev_start..prev_end]);
        let shift = block.start - prev_start;
        Some(LineEdit { changes: vec![(prev_start, block.end, moved)], selection: (anchor - shift, head - shift) })
    } else {
        if block.end >= text.len() {
            return None;
        }
        let next_start = block.end + 1;
        let next_end = text[next_start..].find('\n').map_or(text.len(), |i| next_start + i);
        let moved = format!("{}\n{}", &text[next_start..next_end], &text[block.clone()]);
        let shift = next_end - next_start + 1;
        Some(LineEdit { changes: vec![(block.start, next_end, moved)], selection: (anchor + shift, head + shift) })
    }
}

const OPEN: &str = "%%";
const CLOSE: &str = "%%";

/// A line's comment: its indent, and the text inside `%% … %%`.
fn commented(line: &str) -> Option<(usize, &str)> {
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = line[indent..].trim_end();
    let inner = rest.strip_prefix(OPEN)?.strip_suffix(CLOSE)?;
    (rest.len() >= OPEN.len() + CLOSE.len()).then_some((indent, inner))
}

/// Comment: each non-blank line becomes `%% line %%` after its indent, or,
/// when every one already is, is uncommented. On a blank line it opens an
/// empty comment with the caret inside.
pub fn toggle_comment(text: &str, anchor: usize, head: usize) -> Option<LineEdit> {
    let range = touched_lines(text, anchor, head);
    let lines: Vec<(usize, &str)> = lines_in(text, range.clone()).filter(|(_, l)| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        let at = range.start;
        let insert = format!("{OPEN}  {CLOSE}");
        let caret = at + OPEN.len() + 1;
        return Some(LineEdit { changes: vec![(at, range.end, insert)], selection: (caret, caret) });
    }
    let all = lines.iter().all(|(_, l)| commented(l).is_some());
    let mut changes = Vec::new();
    for (start, line) in lines {
        if all {
            let (indent, inner) = commented(line).unwrap_or((0, line));
            let inner = inner.strip_prefix(' ').unwrap_or(inner);
            let inner = inner.strip_suffix(' ').unwrap_or(inner);
            changes.push((start + indent, start + line.len(), inner.to_owned()));
        } else {
            let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
            let body = line[indent..].trim_end();
            changes.push((start + indent, start + line.len(), format!("{OPEN} {body} {CLOSE}")));
        }
    }
    finish(changes, anchor, head)
}

/// Vim's `=` in a note: list items in lines `first..=last` (1-based) are
/// indented to their parent item's text column (CommonMark's, and where
/// the editor puts a new child), top-level items keep their indent, and
/// continuation lines move with their item. Nesting is read from where the
/// list begins, so a range inside a list keeps its depth. Code fences are
/// left alone.
pub fn reindent_lists(text: &str, first: usize, last: usize) -> Vec<(usize, usize, String)> {
    let lines: Vec<(usize, &str)> = lines_in(text, 0..text.len()).collect();
    let (first, last) = (first.max(1) - 1, last.max(1).min(lines.len()) - 1);
    if first > last {
        return Vec::new();
    }
    // Back to the list's start: past items, their continuation lines and
    // blank lines between them.
    let mut begin = first;
    while begin > 0 {
        let line = lines[begin - 1].1;
        let indented = line.starts_with([' ', '\t']);
        if item(line).is_some() || indented || line.trim().is_empty() {
            begin -= 1;
        } else {
            break;
        }
    }
    let width = |s: &str| s.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>();
    // Open items: their text column as written, and as it will be.
    let mut stack: Vec<(usize, usize)> = Vec::new();
    // The indent top-level items get: the list's first item's.
    let mut base: Option<usize> = None;
    // The last item's shift, for its continuation lines.
    let mut shift: isize = 0;
    let mut fence: Option<&str> = None;
    let mut blank = false;
    let mut changes = Vec::new();
    for (index, (start, line)) in lines.iter().enumerate().take(last + 1).skip(begin) {
        let trimmed = line.trim_start();
        if let Some(marker) = fence {
            if trimmed.starts_with(marker) {
                fence = None;
            }
            continue;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence = Some(&trimmed[..3]);
            continue;
        }
        if line.trim().is_empty() {
            blank = true;
            continue;
        }
        let indent_len = line.len() - trimmed.len();
        let old = width(&line[..indent_len]);
        let new = if let Some(it) = item(line) {
            // CommonMark: an item is a child while it starts at or past
            // its parent's text column.
            while stack.last().is_some_and(|(column, _)| old < *column) {
                stack.pop();
            }
            let new = match stack.last() {
                Some((_, column)) => *column,
                None => *base.get_or_insert(old),
            };
            let space = width(it.space).max(1);
            stack.push((old + it.marker.len() + space, new + it.marker.len() + space));
            shift = new as isize - old as isize;
            new
        } else if indent_len == 0 && (blank || stack.is_empty()) {
            // A paragraph after the list ends it.
            stack.clear();
            base = None;
            shift = 0;
            old
        } else {
            (old as isize + shift).max(0) as usize
        };
        blank = false;
        if index >= first && new != old {
            changes.push((*start, start + indent_len, " ".repeat(new)));
        }
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(text: &str, edit: &LineEdit) -> String {
        let mut out = text.to_owned();
        for (from, to, insert) in edit.changes.iter().rev() {
            out.replace_range(*from..*to, insert);
        }
        out
    }

    fn changes(text: &str, changes: Vec<(usize, usize, String)>) -> String {
        apply(text, &LineEdit { changes, selection: (0, 0) })
    }

    #[test]
    fn tasks_toggle_and_lines_become_tasks() {
        let text = "- [ ] a\n- [x] b\n- c\nplain\n\n  1. d";
        let edit = toggle_task(text, 0, text.len()).unwrap();
        assert_eq!(apply(text, &edit), "- [x] a\n- [ ] b\n- [ ] c\n- [ ] plain\n\n  1. [ ] d");
        // The caret stays in its text.
        let edit = toggle_task("- c", 3, 3).unwrap();
        assert_eq!(apply("- c", &edit), "- [ ] c");
        assert_eq!(edit.selection, (7, 7));
    }

    #[test]
    fn lines_move_up_and_down_with_the_selection() {
        let text = "one\ntwo\nthree";
        let down = move_lines(text, 1, 1, false).unwrap();
        assert_eq!(apply(text, &down), "two\none\nthree");
        assert_eq!(down.selection, (5, 5));
        let up = move_lines(text, 9, 9, true).unwrap();
        assert_eq!(apply(text, &up), "one\nthree\ntwo");
        assert_eq!(up.selection, (5, 5));
        // Two lines selected move together; the ends stay put.
        let block = move_lines(text, 0, 6, false).unwrap();
        assert_eq!(apply(text, &block), "three\none\ntwo");
        assert!(move_lines(text, 0, 0, true).is_none());
        assert!(move_lines(text, 10, 10, false).is_none());
        // A selection ending at a line's start leaves that line.
        assert_eq!(touched_lines(text, 0, 4), 0..3);
    }

    #[test]
    fn comments_wrap_and_unwrap() {
        let text = "  alpha\n\nbeta";
        let edit = toggle_comment(text, 0, text.len()).unwrap();
        let commented = apply(text, &edit);
        assert_eq!(commented, "  %% alpha %%\n\n%% beta %%");
        let back = toggle_comment(&commented, 0, commented.len()).unwrap();
        assert_eq!(apply(&commented, &back), text);
        // A blank line gets an empty comment, the caret inside.
        let empty = toggle_comment("a\n\nb", 2, 2).unwrap();
        assert_eq!(apply("a\n\nb", &empty), "a\n%%  %%\nb");
        assert_eq!(empty.selection, (5, 5));
    }

    #[test]
    fn lists_reindent_to_their_parents_text() {
        let text = "- a\n     - b\n       more\n - c\n1. d\n - e\nafter";
        let out = changes(text, reindent_lists(text, 1, 7));
        assert_eq!(out, "- a\n  - b\n    more\n- c\n1. d\n- e\nafter");
        // A range inside a list keeps its depth from the lines above it.
        let text = "- a\n  - b\n        - c";
        assert_eq!(changes(text, reindent_lists(text, 3, 3)), "- a\n  - b\n    - c");
        // Code blocks and plain text are left as they are.
        let text = "```\n   - x\n```\n    code";
        assert!(reindent_lists(text, 1, 4).is_empty());
    }
}
