//! Motions: where a key moves the cursor, and how an operator takes the
//! text it moves over (exclusive, inclusive or linewise, as `:h
//! exclusive`). The word, paragraph and sentence motions follow Vim's own
//! algorithms (`fwd_word`, `end_word`, `bck_word`, `bckend_word`,
//! `findpar`, `findsent`) step for step, so their edge cases match.

use super::buf::{Buf, Step};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Motion {
    Left,
    Right,
    Up,
    Down,
    /// `gk` `gj`: display lines, through the host.
    DisplayUp,
    DisplayDown,
    WordForward {
        big: bool,
    },
    WordEnd {
        big: bool,
    },
    WordBack {
        big: bool,
    },
    WordEndBack {
        big: bool,
    },
    /// `0`, Home.
    LineStart,
    /// `^`.
    FirstNonBlank,
    /// `$`, End.
    LineEnd,
    /// `g_`.
    LastNonBlank,
    /// `|`.
    Column,
    /// `+`, Enter.
    NextLineStart,
    /// `-`.
    PrevLineStart,
    /// `_`.
    CurrentLine,
    /// `gg` (first) and `G`.
    Goto {
        first: bool,
    },
    /// `%`: the matching bracket, or with a count that percentage of lines.
    Percent,
    Find {
        ch: char,
        forward: bool,
        till: bool,
    },
    /// `;` and `,`.
    RepeatFind {
        reverse: bool,
    },
    SentenceForward,
    SentenceBack,
    ParagraphForward,
    ParagraphBack,
    /// `H` `M` `L`, through the host's viewport.
    ScreenTop,
    ScreenMiddle,
    ScreenBottom,
    /// `n` and `N`.
    SearchNext {
        reverse: bool,
    },
    /// `*` `#` (`whole`) and `g*` `g#`.
    SearchWord {
        forward: bool,
        whole: bool,
    },
    /// `/` and `?`, once the host's prompt returns the pattern.
    Search {
        forward: bool,
        pattern: String,
    },
    /// `'x` (linewise) and `` `x ``.
    Mark {
        name: char,
        linewise: bool,
    },
}

/// How an operator takes a motion's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Exclusive,
    Inclusive,
    Linewise,
    /// Exclusive, without `:h exclusive`'s adjustments (`d$` on an empty
    /// line takes nothing).
    NoAdjust,
}

/// What happens to the remembered column (Vim's `curswant`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Want {
    /// Taken from where the cursor lands.
    Reset,
    /// Kept (vertical motions).
    Keep,
    /// The line end (`$`).
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    pub pos: usize,
    pub kind: Kind,
    /// Sets the previous-context mark (`` ` ``) first.
    pub jump: bool,
    pub want: Want,
}

impl Target {
    pub fn new(pos: usize, kind: Kind) -> Target {
        Target { pos, kind, jump: false, want: Want::Reset }
    }

    pub fn jump(mut self) -> Target {
        self.jump = true;
        self
    }

    pub fn want(mut self, want: Want) -> Target {
        self.want = want;
        self
    }
}

impl Motion {
    /// Motions that are jumps whatever their result.
    pub fn is_jump(&self) -> bool {
        matches!(
            self,
            Motion::Goto { .. }
                | Motion::Percent
                | Motion::SentenceForward
                | Motion::SentenceBack
                | Motion::ParagraphForward
                | Motion::ParagraphBack
                | Motion::ScreenTop
                | Motion::ScreenMiddle
                | Motion::ScreenBottom
                | Motion::SearchNext { .. }
                | Motion::SearchWord { .. }
                | Motion::Search { .. }
                | Motion::Mark { .. }
        )
    }
}

/// `fwd_word`: `count` words forward. With `eol` (an operator is
/// pending), the last word stops at the end of its line.
pub(crate) fn fwd_word(buf: &Buf, mut pos: usize, count: usize, big: bool, eol: bool) -> usize {
    for i in (0..count).rev() {
        let sclass = buf.cls(pos, big);
        let last_line = buf.line_at(pos).number == buf.lines();
        let (next, step) = buf.inc(pos);
        if step == Step::Edge || step != Step::Same && last_line {
            // At the last character of the document: it stays there, or
            // the operator takes it (Vim's FAIL with the cursor moved).
            return next;
        }
        pos = next;
        if step != Step::Same && eol && i == 0 {
            return pos;
        }
        if sclass != 0 {
            while buf.cls(pos, big) == sclass {
                let (next, step) = buf.inc(pos);
                if step == Step::Edge {
                    return pos;
                }
                pos = next;
                if step != Step::Same && eol && i == 0 {
                    return pos;
                }
            }
        }
        while buf.cls(pos, big) == 0 {
            let line = buf.line_at(pos);
            if pos == line.from && line.is_empty() {
                break;
            }
            let (next, step) = buf.inc(pos);
            if step == Step::Edge {
                return pos;
            }
            pos = next;
            if step != Step::Same && eol && i == 0 {
                return pos;
            }
        }
    }
    pos
}

/// `end_word`: to the end of the word, or of the next one. `stop`: stay
/// on the end of the current word (`cw`). `empty`: stop at empty lines.
pub(crate) fn end_word(buf: &Buf, mut pos: usize, count: usize, big: bool, mut stop: bool, empty: bool) -> Option<usize> {
    for _ in 0..count {
        let sclass = buf.cls(pos, big);
        let (next, step) = buf.inc(pos);
        if step == Step::Edge {
            return None;
        }
        pos = next;
        let mut finished = false;
        if buf.cls(pos, big) == sclass && sclass != 0 {
            while buf.cls(pos, big) == sclass {
                let (next, step) = buf.inc(pos);
                if step == Step::Edge {
                    return None;
                }
                pos = next;
            }
        } else if !stop || sclass == 0 {
            while buf.cls(pos, big) == 0 {
                let line = buf.line_at(pos);
                if pos == line.from && line.is_empty() && empty {
                    finished = true;
                    break;
                }
                let (next, step) = buf.inc(pos);
                if step == Step::Edge {
                    return None;
                }
                pos = next;
            }
            if !finished {
                let class = buf.cls(pos, big);
                while buf.cls(pos, big) == class {
                    let (next, step) = buf.inc(pos);
                    if step == Step::Edge {
                        return None;
                    }
                    pos = next;
                }
            }
        }
        if !finished {
            pos = buf.dec(pos).0;
        }
        stop = false;
    }
    Some(pos)
}

/// `bck_word`: `count` words back.
pub(crate) fn bck_word(buf: &Buf, mut pos: usize, count: usize, big: bool, mut stop: bool) -> Option<usize> {
    'words: for _ in 0..count {
        let sclass = buf.cls(pos, big);
        let (prev, step) = buf.dec(pos);
        if step == Step::Edge {
            return None;
        }
        pos = prev;
        if !stop || sclass == buf.cls(pos, big) || sclass == 0 {
            while buf.cls(pos, big) == 0 {
                let line = buf.line_at(pos);
                if pos == line.from && line.is_empty() {
                    stop = false;
                    continue 'words;
                }
                let (prev, step) = buf.dec(pos);
                if step == Step::Edge {
                    return Some(pos);
                }
                pos = prev;
            }
            let class = buf.cls(pos, big);
            while buf.cls(pos, big) == class {
                let (prev, step) = buf.dec(pos);
                if step == Step::Edge {
                    return Some(pos);
                }
                pos = prev;
            }
        }
        pos = buf.inc(pos).0;
        stop = false;
    }
    Some(pos)
}

/// `bckend_word`: back to the end of the previous word (`ge`).
pub(crate) fn bckend_word(buf: &Buf, mut pos: usize, count: usize, big: bool) -> Option<usize> {
    for _ in 0..count {
        let sclass = buf.cls(pos, big);
        let (prev, step) = buf.dec(pos);
        if step == Step::Edge {
            return None;
        }
        pos = prev;
        if sclass != 0 {
            while buf.cls(pos, big) == sclass {
                let (prev, step) = buf.dec(pos);
                if step == Step::Edge {
                    return Some(pos);
                }
                pos = prev;
            }
        }
        while buf.cls(pos, big) == 0 {
            let line = buf.line_at(pos);
            if pos == line.from && line.is_empty() {
                break;
            }
            let (prev, step) = buf.dec(pos);
            if step == Step::Edge {
                return Some(pos);
            }
            pos = prev;
        }
    }
    Some(pos)
}

/// `findpar`: `count` paragraphs forward or back. Returns the position and
/// whether the motion became inclusive (it ended on the last line).
pub(crate) fn find_paragraph(buf: &Buf, pos: usize, count: usize, forward: bool) -> Option<(usize, bool)> {
    let lines = buf.lines() as isize;
    let mut curr = buf.line_at(pos).number as isize;
    let dir: isize = if forward { 1 } else { -1 };
    let mut count = count;
    while count > 0 {
        count -= 1;
        let mut did_skip = false;
        let mut first = true;
        loop {
            if !buf.line(curr as usize).is_empty() {
                did_skip = true;
            }
            if !first && did_skip && buf.line(curr as usize).is_empty() {
                break;
            }
            first = false;
            curr += dir;
            if curr < 1 || curr > lines {
                if count > 0 {
                    return None;
                }
                curr -= dir;
                break;
            }
        }
    }
    let line = buf.line(curr as usize);
    if curr == lines && forward && !line.is_empty() {
        return Some((buf.last_char(line), true));
    }
    Some((line.from, false))
}

/// Vim's `gchar_pos`: the character at `pos`, `None` on a line end.
fn gchar(buf: &Buf, pos: usize) -> Option<char> {
    let line = buf.line_at(pos);
    if pos >= line.to { None } else { buf.char_at(pos) }
}

/// `incl`: `inc`, skipping a line end it lands on (except an empty line's).
pub(crate) fn incl(buf: &Buf, pos: &mut usize) -> Step {
    let (next, step) = buf.inc(*pos);
    *pos = next;
    if step == Step::OntoEnd || step == Step::Line {
        let line = buf.line_at(*pos);
        if *pos != line.from {
            let (next, step) = buf.inc(*pos);
            *pos = next;
            return step;
        }
    }
    step
}

/// `decl`: `dec`, skipping a line end it lands on (except an empty line's).
pub(crate) fn decl(buf: &Buf, pos: &mut usize) -> Step {
    let (prev, step) = buf.dec(*pos);
    *pos = prev;
    if step == Step::Line {
        let line = buf.line_at(*pos);
        if *pos != line.from {
            let (prev, step) = buf.dec(*pos);
            *pos = prev;
            return step;
        }
    }
    step
}

/// `startPS` for Markdown: an empty line starts a paragraph.
fn starts_paragraph(buf: &Buf, pos: usize) -> bool {
    buf.line_at(pos).is_empty()
}

/// `findsent`: `count` sentences forward or back.
pub(crate) fn find_sentence(buf: &Buf, start: usize, count: usize, forward: bool) -> Option<usize> {
    let mut pos = start;
    let step = |pos: &mut usize| if forward { incl(buf, pos) } else { decl(buf, pos) };
    let mut count = count;
    let mut noskip = false;
    while count > 0 {
        count -= 1;
        'found: {
            if gchar(buf, pos).is_none() && buf.is_empty_line_at(pos) {
                loop {
                    if step(&mut pos) == Step::Edge {
                        break;
                    }
                    if !(gchar(buf, pos).is_none() && buf.is_empty_line_at(pos)) {
                        break;
                    }
                }
                if forward {
                    break 'found;
                }
            } else if forward && pos == buf.line_at(pos).from && starts_paragraph(buf, pos) {
                let line = buf.line_at(pos);
                if line.number == buf.lines() {
                    return None;
                }
                pos = line.to + 1;
                break 'found;
            } else if !forward {
                decl(buf, &mut pos);
            }

            // Back to the previous non-white non-punctuation character.
            let mut found_dot = false;
            while let Some(c) = gchar(buf, pos).or(Some('\0')).filter(|&c| c == ' ' || c == '\t' || ".!?)]\"'".contains(c) && c != '\0') {
                let mut tpos = pos;
                if decl(buf, &mut tpos) == Step::Edge || buf.is_empty_line_at(tpos) && forward {
                    break;
                }
                if found_dot {
                    break;
                }
                if ".!?".contains(c) {
                    found_dot = true;
                }
                if ")]\"'".contains(c) && !gchar(buf, tpos).is_some_and(|t| ".!?)]\"'".contains(t)) {
                    break;
                }
                decl(buf, &mut pos);
            }

            let start_line = buf.line_at(pos).number;
            loop {
                let c = gchar(buf, pos);
                let line = buf.line_at(pos);
                if c.is_none() && line.is_empty() || pos == line.from && starts_paragraph(buf, pos) {
                    if !forward && line.number != start_line && line.number < buf.lines() {
                        pos = line.to + 1;
                    }
                    break;
                }
                if matches!(c, Some('.' | '!' | '?')) {
                    let mut tpos = pos;
                    let mut edge = false;
                    let mut after;
                    loop {
                        let (next, s) = buf.inc(tpos);
                        if s == Step::Edge {
                            edge = true;
                            after = None;
                            break;
                        }
                        tpos = next;
                        after = gchar(buf, tpos);
                        if !after.is_some_and(|a| ")]\"'".contains(a)) {
                            break;
                        }
                    }
                    if edge || after.is_none() || matches!(after, Some(' ' | '\t')) {
                        pos = tpos;
                        if gchar(buf, pos).is_none() {
                            let (next, _) = buf.inc(pos);
                            pos = next;
                        }
                        break;
                    }
                }
                if step(&mut pos) == Step::Edge {
                    if count > 0 {
                        return None;
                    }
                    noskip = true;
                    break;
                }
            }
        }
        while !noskip && matches!(gchar(buf, pos), Some(' ' | '\t')) {
            if incl(buf, &mut pos) == Step::Edge {
                break;
            }
        }
    }
    Some(pos)
}

/// `%` without a count: the bracket under or after the cursor on its line,
/// and its partner (nesting counted, quotes not).
pub(crate) fn match_bracket(buf: &Buf, pos: usize) -> Option<usize> {
    const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
    let line = buf.line_at(pos);
    let text = buf.text;
    let (at, c) =
        text[pos..line.to].char_indices().find(|(_, c)| PAIRS.iter().any(|(o, cl)| c == o || c == cl)).map(|(i, c)| (pos + i, c))?;
    let (open, close, forward) = PAIRS.iter().find_map(|&(o, cl)| {
        if c == o {
            Some((o, cl, true))
        } else if c == cl {
            Some((o, cl, false))
        } else {
            None
        }
    })?;
    let mut depth = 0usize;
    if forward {
        for (i, ch) in text[at..].char_indices() {
            if ch == open {
                depth += 1;
            } else if ch == close {
                depth -= 1;
                if depth == 0 {
                    return Some(at + i);
                }
            }
        }
    } else {
        for (i, ch) in text[..=at].char_indices().rev() {
            if ch == close {
                depth += 1;
            } else if ch == open {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
    }
    None
}

/// `f` `F` `t` `T` on the cursor's line. `skip_adjacent`: a repeated `t`
/// doesn't stop right before the character it is already before.
pub(crate) fn find_char(buf: &Buf, pos: usize, ch: char, forward: bool, till: bool, count: usize, skip_adjacent: bool) -> Option<usize> {
    let line = buf.line_at(pos);
    let mut at = pos;
    let mut found = 0;
    let mut first = true;
    loop {
        let next = if forward {
            let n = buf.next(at);
            if n >= line.to {
                return None;
            }
            n
        } else {
            if at <= line.from {
                return None;
            }
            buf.prev(at).max(line.from)
        };
        at = next;
        let adjacent = first && till && skip_adjacent;
        first = false;
        if buf.char_at(at) == Some(ch) {
            if adjacent && count == 1 {
                // `;` after `t`: skip the match right beside the cursor.
                continue;
            }
            found += 1;
            if found == count {
                break;
            }
        }
    }
    Some(if till { if forward { buf.prev(at).max(pos) } else { buf.next(at) } } else { at })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, EditorState};

    #[test]
    fn words_follow_vim() {
        let state = EditorState::new("foo bar\n\n  baz.qux", Config::bare());
        let buf = Buf::new(&state);
        assert_eq!(fwd_word(&buf, 0, 1, false, false), 4);
        assert_eq!(fwd_word(&buf, 4, 1, false, false), 8, "stops on the empty line");
        assert_eq!(fwd_word(&buf, 4, 1, false, true), 7, "an operator stops at the line end");
        assert_eq!(fwd_word(&buf, 8, 1, false, false), 11);
        assert_eq!(fwd_word(&buf, 11, 1, false, false), 14);
        assert_eq!(fwd_word(&buf, 11, 1, true, false), 18);
        assert_eq!(end_word(&buf, 0, 1, false, false, false), Some(2));
        assert_eq!(end_word(&buf, 2, 1, false, false, false), Some(6));
        assert_eq!(bck_word(&buf, 11, 1, false, false), Some(8));
        assert_eq!(bck_word(&buf, 8, 1, false, false), Some(4));
        assert_eq!(bckend_word(&buf, 11, 1, false), Some(8));
        assert_eq!(bckend_word(&buf, 8, 1, false), Some(6));
    }
}
