//! Normal-mode commands: motions resolved, operators applied to the text
//! they cover, and the commands that aren't operators (`p` `J` `r` `~`
//! `u` `.` `q` `@` `m` the scrolls and the rest).

use crate::change::ChangeSpec;
use crate::selection::EditorSelection;
use crate::state::EditorState;

use super::buf::Buf;
use super::key::{Key, format_keys, parse_keys};
use super::motion::{self, Kind, Motion, Target as MTarget, Want};
use super::object::{self, in_indent};
use super::parse::{Act, Cmd, InsertAt, Op, ScrollCmd, Target, VKind};
use super::registers::{Register, RegisterKind};
use super::{HostRequest, ModeState, Prompt, RepeatRec, Repeatable, Run, Scroll, Vim, VimHost, search};

/// The text an operator works on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Span {
    Chars(usize, usize),
    /// First and last line numbers.
    Lines(usize, usize),
    /// Lines, and screen columns `left..=right` (`to_end`: each line's end).
    Block {
        first: usize,
        last: usize,
        left: usize,
        right: usize,
        to_end: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Region {
    pub span: Span,
    /// Where the cursor goes for operators that leave it at the start.
    pub start: usize,
}

/// The normal-mode cursor: the main head, on a grapheme.
pub(crate) fn cursor(st: &EditorState) -> usize {
    Buf::new(st).clamp_normal(st.selection().main().head())
}

/// `from..to` of a block's columns on `line`, or `None` when the line ends
/// before the block.
pub(crate) fn block_cols(buf: &Buf, line: crate::doc::Line, left: usize, right: usize, to_end: bool) -> Option<(usize, usize)> {
    let width = buf.col(line.to);
    if width <= left {
        return None;
    }
    let start = buf.pos_at_col(line, left, true);
    let end = if to_end { line.to } else { buf.pos_at_col(line, right + 1, true) };
    Some((start, end.max(start)))
}

/// The register contents of a region.
pub(crate) fn region_register(buf: &Buf, span: Span) -> Register {
    match span {
        Span::Chars(a, b) => Register::chars(&buf.text[a..b]),
        // Every line with its break (an empty last line too).
        Span::Lines(f, l) => Register { text: format!("{}\n", &buf.text[buf.line(f).from..buf.line(l).to]), kind: RegisterKind::Lines },
        Span::Block { first, last, left, right, to_end } => {
            let rows: Vec<String> = (first..=last).map(|n| block_row(buf, buf.line(n), left, right, to_end)).collect();
            let width = if to_end { rows.iter().map(|r| r.chars().count()).max().unwrap_or(0) } else { right + 1 - left };
            Register { text: rows.join("\n"), kind: RegisterKind::Block { width } }
        }
    }
}

/// Where the normal cursor lands after deleting `from..to`: on `from`,
/// unless that is now a line end.
fn after_delete(buf: &Buf, from: usize, to: usize) -> usize {
    let start_line = buf.line_at(from);
    let end_line = buf.line_at(to);
    if to >= end_line.to && from > start_line.from { buf.prev(from).max(start_line.from) } else { from }
}

fn toggle_case(s: &str) -> String {
    s.chars()
        .flat_map(|c| -> Box<dyn Iterator<Item = char>> {
            if c.is_lowercase() {
                Box::new(c.to_uppercase())
            } else if c.is_uppercase() {
                Box::new(c.to_lowercase())
            } else {
                Box::new(std::iter::once(c))
            }
        })
        .collect()
}

fn rot13(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'a'..='z' => (((c as u8 - b'a') + 13) % 26 + b'a') as char,
            'A'..='Z' => (((c as u8 - b'A') + 13) % 26 + b'A') as char,
            _ => c,
        })
        .collect()
}

pub(crate) fn transform(op: Op, s: &str) -> String {
    match op {
        Op::Toggle => toggle_case(s),
        Op::Lower => s.to_lowercase(),
        Op::Upper => s.to_uppercase(),
        Op::Rot13 => rot13(s),
        _ => s.to_string(),
    }
}

/// The indent `o` and `O` give a new line, and the list marker that
/// continues a Markdown list item (`- `, `1. `, `- [ ] `).
pub(crate) fn continuation(text: &str, increment: bool) -> String {
    let indent_len = text.len() - text.trim_start_matches([' ', '\t']).len();
    let indent = &text[..indent_len];
    let rest = &text[indent_len..];
    if let Some(end) = crate::text::list_marker_end(rest, 0)
        && rest[end..].starts_with(' ')
    {
        let marker = if increment { crate::text::increment_list_number(&rest[..end]) } else { rest[..end].to_string() };
        let mut out = format!("{indent}{marker} ");
        if crate::text::checkbox_at(rest, end + 1) {
            out.push_str("[ ] ");
        }
        return out;
    }
    if rest.starts_with("> ") || rest == ">" {
        return format!("{indent}> ");
    }
    indent.to_string()
}

impl Vim {
    /// Runs a complete normal-mode command.
    pub(crate) fn normal_command(&mut self, run: &mut Run, cmd: Cmd) {
        self.begin_change();
        let changed = self.normal_inner(run, cmd);
        if changed.is_some_and(|c| c) {
            // Recorded by normal_inner.
        }
        if !matches!(self.mode, ModeState::Insert(_)) {
            self.end_change();
        }
    }

    /// Records `cmd` for `.` (unless `.` is running it).
    pub(crate) fn remember(&mut self, what: Repeatable) {
        if self.replay_depth_dot == 0 {
            self.repeat = Some(RepeatRec { what, inserted: None, replace: false, backspaced: 0 });
        }
    }

    fn normal_inner(&mut self, run: &mut Run, cmd: Cmd) -> Option<bool> {
        let n = cmd.n();
        match cmd.act.clone() {
            Act::Move(m) => {
                self.move_motion(run, &m, cmd.count);
                None
            }
            Act::Operate(op, target) => {
                let ok = self.operate_target(run, &cmd, op, &target);
                if let ModeState::Insert(s) = &mut self.mode {
                    s.begin = Some(Repeatable::Normal(cmd));
                } else if ok && !matches!(op, Op::Yank | Op::Filter) {
                    self.remember(Repeatable::Normal(cmd));
                }
                Some(ok)
            }
            Act::Prompt { forward, .. } => {
                self.open_prompt(run, Prompt::Search { forward, cmd, visual: false }, "");
                None
            }
            Act::Short(c) => {
                let (op, target) = match c {
                    'x' => (Op::Delete, Target::Motion(Motion::Right)),
                    'X' => (Op::Delete, Target::Motion(Motion::Left)),
                    's' => (Op::Change, Target::Motion(Motion::Right)),
                    'S' => (Op::Change, Target::Line),
                    'D' => (Op::Delete, Target::Motion(Motion::LineEnd)),
                    'C' => (Op::Change, Target::Motion(Motion::LineEnd)),
                    _ => (Op::Yank, Target::Motion(Motion::LineEnd)),
                };
                if c == 's' {
                    // `s` on an empty line still inserts.
                    let empty = {
                        let st = run.state();
                        st.line_at(cursor(st)).is_empty()
                    };
                    if empty {
                        let begin = Repeatable::Normal(cmd.clone());
                        self.start_insert(run, InsertAt::Before, 1, Some(begin), false);
                        return Some(true);
                    }
                }
                self.normal_inner(run, Cmd { act: Act::Operate(op, target), ..cmd })
            }
            Act::Put { before, cursor_after } => {
                let ok = self.put(run, cmd.reg, n, before, cursor_after);
                if ok {
                    self.remember(Repeatable::Normal(cmd));
                }
                Some(ok)
            }
            Act::Join { spaces } => {
                let line = {
                    let st = run.state();
                    st.line_at(cursor(st)).number
                };
                let ok = self.join(run, line, line + n.max(2) - 1, spaces);
                if ok {
                    self.remember(Repeatable::Normal(cmd));
                }
                Some(ok)
            }
            Act::ToggleChar => {
                let ok = self.toggle_chars(run, n);
                if ok {
                    self.remember(Repeatable::Normal(cmd));
                }
                Some(ok)
            }
            Act::ReplaceChar(text) => {
                let ok = self.replace_chars(run, &text, n);
                if ok {
                    self.remember(Repeatable::Normal(cmd));
                }
                Some(ok)
            }
            Act::Insert(at) => {
                self.start_insert(run, at, n, Some(Repeatable::Normal(cmd.clone())), false);
                Some(true)
            }
            Act::ReplaceMode => {
                self.start_insert(run, InsertAt::Before, n, Some(Repeatable::Normal(cmd.clone())), true);
                Some(true)
            }
            Act::Visual(kind) => {
                self.enter_visual(run, kind);
                None
            }
            Act::Reselect => {
                self.reselect(run);
                None
            }
            Act::Undo | Act::Redo => {
                let undo = cmd.act == Act::Undo;
                let mut done = 0;
                for _ in 0..n {
                    let st = run.state_with_history();
                    let tr = if undo { crate::history::undo(st) } else { crate::history::redo(st) };
                    match tr {
                        Some(tr) => {
                            self.push(run, tr);
                            done += 1;
                        }
                        None => break,
                    }
                }
                if done == 0 {
                    self.info(if undo { "Already at oldest change" } else { "Already at newest change" });
                }
                None
            }
            Act::Repeat => {
                self.dot(run, cmd.count);
                None
            }
            Act::Record(reg) => {
                match reg {
                    Some(r) => {
                        self.recording = Some((r, vec![]));
                    }
                    None => {
                        if let Some((r, mut keys)) = self.recording.take() {
                            keys.pop();
                            let text = format_keys(&keys);
                            if r == '"' {
                                self.registers.store(None, Register::chars(text), false, false);
                            } else {
                                self.registers.set(r, Register::chars(text));
                            }
                        }
                    }
                }
                None
            }
            Act::Play(reg) => {
                self.play(run, reg, n);
                None
            }
            Act::SetMark(c) if c.is_ascii_uppercase() => {
                let st = run.state();
                let pos = cursor(st);
                let line = st.line_at(pos);
                run.request(HostRequest::SetGlobalMark { name: c, pos, line: line.number, column: pos - line.from });
                None
            }
            Act::SetMark(c) => {
                let pos = cursor(run.state());
                self.marks.insert(if c == '\'' { '`' } else { c }, pos);
                None
            }
            Act::LineUndo => {
                self.line_undo_command(run);
                None
            }
            Act::ChangeList(dir) => {
                self.change_list_move(run, dir * n as i64);
                None
            }
            Act::JumpList(dir) => {
                if !self.jump_list_move(run, dir * n as i64) && !run.replaying {
                    // The list is exhausted: the app's history goes on.
                    run.pass = Some(super::Pass { to: super::PassTo::App, keys: self.last_keys.clone() });
                }
                None
            }
            Act::HistoryWindow(c) => {
                if c == ':' {
                    self.prompt = Some(Prompt::Command);
                    run.request(HostRequest::HistoryWindow(super::HistoryKind::Command));
                } else {
                    let cmd = Cmd { reg: None, count: cmd.count, act: Act::Move(Motion::LineStart) };
                    self.prompt = Some(Prompt::Search { forward: c == '/', cmd, visual: false });
                    run.request(HostRequest::HistoryWindow(super::HistoryKind::Search));
                }
                None
            }
            Act::Scroll(s) => {
                self.scroll(run, s, cmd.count);
                None
            }
            Act::CommandLine => {
                let initial = match cmd.count {
                    Some(1) => ".".to_string(),
                    Some(c) => format!(".,.+{}", c - 1),
                    None => String::new(),
                };
                self.open_prompt(run, Prompt::Command, &initial);
                None
            }
            Act::RepeatSubstitute => {
                self.ex(run, "s");
                None
            }
            Act::Quit { save } => {
                if save {
                    run.request(HostRequest::Save);
                }
                run.request(HostRequest::Close { force: !save });
                None
            }
            Act::Increment(delta) => {
                let ok = self.increment(run, delta * n as i64);
                if ok {
                    self.remember(Repeatable::Normal(cmd));
                }
                Some(ok)
            }
            Act::SwapEnds { .. } | Act::VisualInsert { .. } | Act::VisualPut { .. } | Act::SelectObject(..) | Act::Escape => None,
        }
    }

    /// The remembered column, if it still belongs to `pos`.
    pub(crate) fn want_at(&self, pos: usize) -> Option<usize> {
        self.want.filter(|w| w.0 == pos).map(|w| w.1)
    }

    /// `old`: the column remembered at the motion's start, or that start's
    /// own column.
    pub(crate) fn set_want(&mut self, buf: &Buf, pos: usize, want: Want, old: usize) {
        self.want = match want {
            Want::Reset => Some((pos, buf.col(pos))),
            Want::End => Some((pos, usize::MAX)),
            Want::Keep => Some((pos, old)),
        };
    }

    /// Moves the normal-mode cursor by a motion.
    fn move_motion(&mut self, run: &mut Run, m: &Motion, count: Option<usize>) {
        if let Motion::Mark { name, linewise } = *m
            && (name.is_ascii_uppercase() || name.is_ascii_digit())
        {
            // Global marks are kept by the host (they may be in another file).
            run.request(HostRequest::JumpToGlobalMark { name, linewise });
            return;
        }
        let host = run.host;
        let (sel, jump_from) = {
            let st = run.state();
            let buf = Buf::new(st);
            let from = cursor(st);
            let old_want = self.want_at(from).unwrap_or_else(|| buf.col(from));
            let Some(t) = self.resolve(&buf, host, from, m, count, None, false) else { return };
            let pos = buf.clamp_normal(t.pos);
            self.set_want(&buf, pos, t.want, old_want);
            (st.select(EditorSelection::single_cursor(pos)).scroll().user_event("select"), (t.jump || m.is_jump()).then_some(from))
        };
        if let Some(from) = jump_from {
            self.set_pcmark(from);
        }
        if let Some(pos) = sel.selection.as_ref().map(|s| s.main().head()) {
            self.want = self.want.map(|w| (pos, w.1));
        }
        self.push(run, sel);
    }

    /// Where a motion goes from `from`, or `None` when it can't move (with
    /// a message for errors).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn resolve(
        &mut self,
        buf: &Buf,
        host: &dyn VimHost,
        from: usize,
        motion: &Motion,
        count: Option<usize>,
        op: Option<Op>,
        visual: bool,
    ) -> Option<MTarget> {
        use Kind::*;
        use Motion::*;
        let n = count.unwrap_or(1).max(1);
        let line = buf.line_at(from);
        let lines = buf.lines();
        let fnb = |number: usize| buf.first_non_blank(buf.line(number));
        let vertical = |vim: &Vim, down: bool| -> Option<MTarget> {
            let number = if down { (line.number + n).min(lines) } else { line.number.saturating_sub(n).max(1) };
            if number == line.number {
                return None;
            }
            let target = buf.line(number);
            let pos = match vim.want_at(from) {
                Some(usize::MAX) => {
                    if visual {
                        target.to
                    } else {
                        buf.last_char(target)
                    }
                }
                Some(col) => buf.pos_at_col(target, col, false),
                None => buf.pos_at_col(target, buf.col(from), false),
            };
            Some(MTarget::new(pos, Linewise).want(Want::Keep))
        };
        let t = match motion {
            Left => {
                if from <= line.from {
                    return None;
                }
                let mut p = from;
                for _ in 0..n {
                    if p <= line.from {
                        break;
                    }
                    p = buf.prev(p).max(line.from);
                }
                MTarget::new(p, Exclusive)
            }
            Right => {
                let limit = if op.is_some() { line.to } else { buf.last_char(line) };
                let mut p = from.min(line.to);
                for _ in 0..n {
                    if p >= limit {
                        break;
                    }
                    p = buf.next(p).min(limit);
                }
                if p == from {
                    return None;
                }
                MTarget::new(p, Exclusive)
            }
            Up | Down => vertical(self, *motion == Down)?,
            DisplayUp | DisplayDown => {
                let down = *motion == DisplayDown;
                match host.display_line_move(buf.state, from, down, n) {
                    Some(p) if p != from => MTarget::new(p.min(buf.len()), Exclusive),
                    Some(_) => return None,
                    None => {
                        let mut t = vertical(self, down)?;
                        t.kind = Exclusive;
                        t
                    }
                }
            }
            WordForward { big } => {
                if op == Some(Op::Change) && buf.cls(from, *big) != 0 {
                    MTarget::new(motion::end_word(buf, from, n, *big, true, false)?, Inclusive)
                } else {
                    let p = motion::fwd_word(buf, from, n, *big, op.is_some());
                    if p == from {
                        return None;
                    }
                    MTarget::new(p, Exclusive)
                }
            }
            WordEnd { big } => MTarget::new(motion::end_word(buf, from, n, *big, false, false)?, Inclusive),
            WordBack { big } => MTarget::new(motion::bck_word(buf, from, n, *big, false)?, Exclusive),
            WordEndBack { big } => MTarget::new(motion::bckend_word(buf, from, n, *big)?, Inclusive),
            LineStart => MTarget::new(line.from, Exclusive),
            FirstNonBlank => MTarget::new(buf.first_non_blank(line), Exclusive),
            LineEnd => {
                let target = buf.line(line.number + n - 1);
                let pos = if op.is_some() || visual { target.to } else { buf.last_char(target) };
                let mut t = MTarget::new(pos, Exclusive).want(Want::End);
                t.jump = false;
                return Some(MTarget { kind: if op.is_some() { NoAdjust } else { Exclusive }, ..t });
            }
            LastNonBlank => {
                let target = buf.line(line.number + n - 1);
                if buf.is_blank_line(target) {
                    MTarget::new(target.from, NoAdjust)
                } else {
                    MTarget::new(buf.last_non_blank(target), Inclusive)
                }
            }
            Column => MTarget::new(buf.pos_at_col(line, n - 1, false), Exclusive),
            NextLineStart | PrevLineStart => {
                let number = if *motion == NextLineStart { (line.number + n).min(lines) } else { line.number.saturating_sub(n).max(1) };
                if number == line.number {
                    return None;
                }
                MTarget::new(fnb(number), Linewise)
            }
            CurrentLine => MTarget::new(fnb((line.number + n - 1).min(lines)), Linewise),
            Goto { first } => {
                let number = count.unwrap_or(if *first { 1 } else { lines }).clamp(1, lines);
                MTarget::new(fnb(number), Linewise).jump()
            }
            Percent => match count {
                Some(c) => {
                    let number = ((c * lines).div_ceil(100)).clamp(1, lines);
                    MTarget::new(fnb(number), Linewise).jump()
                }
                None => MTarget::new(motion::match_bracket(buf, from)?, Inclusive).jump(),
            },
            Find { ch, forward, till } => {
                self.last_find = Some((*ch, *forward, *till));
                let p = motion::find_char(buf, from, *ch, *forward, *till, n, false)?;
                MTarget::new(p, if *forward { Inclusive } else { Exclusive })
            }
            RepeatFind { reverse } => {
                let (ch, forward, till) = self.last_find?;
                let forward = forward != *reverse;
                let p = motion::find_char(buf, from, ch, forward, till, n, true)?;
                MTarget::new(p, if forward { Inclusive } else { Exclusive })
            }
            SentenceForward | SentenceBack => {
                let p = motion::find_sentence(buf, from, n, *motion == SentenceForward)?;
                MTarget::new(p.min(buf.len()), Exclusive).jump()
            }
            ParagraphForward | ParagraphBack => {
                let (p, inclusive) = motion::find_paragraph(buf, from, n, *motion == ParagraphForward)?;
                MTarget::new(p, if inclusive { Inclusive } else { Exclusive }).jump()
            }
            ScreenTop | ScreenMiddle | ScreenBottom => {
                let Some((top, bottom)) = host.visible_lines(buf.state) else {
                    self.error("H, M and L need the editor's visible lines (VimHost::visible_lines)");
                    return None;
                };
                let bottom = bottom.clamp(1, lines);
                let top = top.clamp(1, bottom);
                let number = match motion {
                    ScreenTop => (top + n - 1).min(bottom),
                    ScreenBottom => bottom.saturating_sub(n - 1).max(top),
                    _ => (top + bottom) / 2,
                };
                MTarget::new(fnb(number), Linewise).jump()
            }
            SearchNext { reverse } => {
                let Some((pattern, forward)) = self.last_search.clone() else {
                    self.error("E35: No previous regular expression");
                    return None;
                };
                self.highlight = true;
                self.highlight_dirty = true;
                let (pos, kind) = self.search_target(buf, from, &pattern, forward != *reverse, self.last_offset, n)?;
                MTarget::new(pos, kind).jump()
            }
            SearchWord { forward, whole } => {
                let Some((start, end)) = word_under(buf, from) else {
                    self.error("E348: No string under cursor");
                    return None;
                };
                let word = &buf.text[start..end];
                let keyword = word.chars().all(super::buf::is_keyword);
                let pattern = search::word_pattern(word, *whole && keyword);
                self.last_search = Some((pattern.clone(), *forward));
                self.last_offset = Offset::None;
                self.registers.search = Some(pattern.clone());
                self.highlight = true;
                self.highlight_dirty = true;
                // Vim moves to the word's start first, so `*` skips it.
                let origin = start;
                MTarget::new(self.find(buf, &pattern, origin, *forward, n)?.start, Exclusive).jump()
            }
            Search { forward, pattern } => {
                let (pos, kind) = self.search_motion(buf, from, pattern, *forward, n)?;
                MTarget::new(pos, kind).jump()
            }
            Mark { name, linewise } => {
                let key = if matches!(name, '\'' | '`') { '`' } else { *name };
                let Some(&pos) = self.marks.get(&key) else {
                    self.error(if name.is_ascii_uppercase() || name.is_ascii_digit() {
                        format!("E20: Mark not set: {name} (global marks A–Z and 0–9 are kept by the app: only a plain jump reaches them, not an operator or visual mode)")
                    } else {
                        format!("E20: Mark not set: {name}")
                    });
                    return None;
                };
                let pos = buf.floor(pos.min(buf.len()));
                if *linewise {
                    MTarget::new(buf.first_non_blank(buf.line_at(pos)), Linewise).jump()
                } else {
                    MTarget::new(pos, Exclusive).jump()
                }
            }
        };
        Some(t)
    }

    /// Searches `count` times, with Vim's wrap messages.
    pub(crate) fn find(&mut self, buf: &Buf, pattern: &str, from: usize, forward: bool, count: usize) -> Option<search::Hit> {
        self.find_by(buf, pattern, from, forward, count, false)
    }

    /// `find`, a match counting from its end when `by_end` (an `e` offset).
    pub(crate) fn find_by(
        &mut self,
        buf: &Buf,
        pattern: &str,
        from: usize,
        forward: bool,
        count: usize,
        by_end: bool,
    ) -> Option<search::Hit> {
        let compiled = match self.compile(pattern) {
            Ok(p) => p,
            Err(e) => {
                self.error(format!("E486: {e}"));
                return None;
            }
        };
        let ctx = self.match_ctx(buf);
        let mut wrapped = false;
        let mut last = None;
        for _ in 0..count {
            let key_pos = match last {
                Some(search::Hit { start, end, .. }) if by_end && end > start => buf.prev(end).max(start),
                Some(search::Hit { start, .. }) => start,
                None => from,
            };
            match search::search(&compiled, &ctx, key_pos, forward, by_end) {
                Some(hit) => {
                    wrapped |= hit.wrapped;
                    last = Some(hit);
                }
                None => {
                    self.error(format!("E486: Pattern not found: {pattern}"));
                    return None;
                }
            }
        }
        if wrapped {
            self.info(if forward { "search hit BOTTOM, continuing at TOP" } else { "search hit TOP, continuing at BOTTOM" });
        }
        last
    }

    /// What a pattern's `\%V`, `\%#` and line atoms are checked against.
    pub(crate) fn match_ctx<'b>(&self, buf: &'b Buf<'b>) -> search::Ctx<'b> {
        let visual = self.visual().or(self.last_visual).map(|v| {
            let v = super::Visual { anchor: v.anchor.min(buf.len()), head: v.head.min(buf.len()), ..v };
            match super::visual::region(buf, &v, None).span {
                Span::Chars(a, b) => search::Area::Chars(a, b),
                Span::Lines(f, l) => search::Area::Lines(f, l),
                Span::Block { first, last, left, right, to_end } => search::Area::Block { first, last, left, right, to_end },
            }
        });
        search::Ctx {
            buf,
            visual,
            cursor: match &self.mode {
                ModeState::Visual(v) => v.head,
                _ => buf.state.selection().main().head(),
            },
        }
    }

    /// A pattern, compiled once while it stays the same.
    pub(crate) fn compile(&mut self, pattern: &str) -> Result<search::Pattern, String> {
        let replacement = self.last_sub.as_ref().map(|s| s.replacement.clone());
        let key = format!(
            "{}{}{}\0{pattern}",
            u8::from(self.options.ignore_case),
            u8::from(self.options.smart_case),
            replacement.as_deref().unwrap_or("")
        );
        if let Some((k, _, p)) = &self.pattern_cache
            && *k == key
        {
            return Ok(p.clone());
        }
        let compiled =
            search::translate(pattern, self.options.ignore_case, self.options.smart_case, replacement.as_deref()).map_err(|e| e.0)?;
        self.pattern_cache = Some((key, true, compiled.clone()));
        Ok(compiled)
    }

    /// `/pattern/offset;/next/…` from the prompt: an empty pattern is the
    /// last one (with its offset, unless a new one follows the delimiter).
    fn search_motion(&mut self, buf: &Buf, from: usize, raw: &str, forward: bool, count: usize) -> Option<(usize, Kind)> {
        let delimiter = if forward { '/' } else { '?' };
        let (pattern, tail) = split_search(raw, delimiter);
        let (pattern, offset, rest) = if pattern.is_empty() {
            let Some((last, _)) = self.last_search.clone() else {
                self.error("E35: No previous regular expression");
                return None;
            };
            match tail {
                None => (last, self.last_offset, None),
                Some(t) => {
                    let (offset, rest) = match parse_offset(&t) {
                        Ok(o) => o,
                        Err(e) => {
                            self.error(e);
                            return None;
                        }
                    };
                    (last, offset, rest)
                }
            }
        } else {
            let (offset, rest) = match tail.as_deref().map(parse_offset).transpose() {
                Ok(o) => o.unwrap_or((Offset::None, None)),
                Err(e) => {
                    self.error(e);
                    return None;
                }
            };
            (pattern, offset, rest)
        };
        self.last_search = Some((pattern.clone(), forward));
        self.last_offset = offset;
        self.registers.search = Some(pattern.clone());
        self.highlight = true;
        self.highlight_dirty = true;
        let (pos, kind) = self.search_target(buf, from, &pattern, forward, offset, count)?;
        // `;`: another search from where this one landed.
        match rest {
            Some(next) => {
                let mut chars = next.chars();
                let forward = match chars.next() {
                    Some('/') => true,
                    Some('?') => false,
                    _ => {
                        self.error("E386: Expected '?' or '/' after ';'");
                        return None;
                    }
                };
                self.search_motion(buf, pos, chars.as_str(), forward, 1)
            }
            None => Some((pos, kind)),
        }
    }

    /// Where a search with `offset` lands, and how an operator takes it
    /// (`:h search-offset`: a line offset is linewise, `e` inclusive).
    pub(crate) fn search_target(
        &mut self,
        buf: &Buf,
        from: usize,
        pattern: &str,
        forward: bool,
        offset: Offset,
        count: usize,
    ) -> Option<(usize, Kind)> {
        // A character offset is taken back first, so `n` after `/x/s-1`
        // doesn't find the same match (Vim's do_search).
        let origin = match offset {
            Offset::Start(n) | Offset::End(n) if n != 0 => step_chars(buf, from, -n),
            _ => from,
        };
        let by_end = matches!(offset, Offset::End(_));
        let hit = self.find_by(buf, pattern, origin, forward, count, by_end)?;
        Some(match offset {
            Offset::None => (hit.start, Kind::Exclusive),
            Offset::Line(n) => {
                let number = (buf.line_at(hit.start).number as i64 + n).clamp(1, buf.lines() as i64) as usize;
                (buf.line(number).from, Kind::Linewise)
            }
            Offset::Start(n) => (step_chars(buf, hit.start, n), Kind::Exclusive),
            Offset::End(n) => {
                let last = if hit.end > hit.start { buf.prev(hit.end).max(hit.start) } else { hit.start };
                (step_chars(buf, last, n), Kind::Inclusive)
            }
        })
    }

    /// The `/` or `?` prompt's pattern arrived.
    pub(crate) fn search_submitted(&mut self, run: &mut Run, pattern: &str) {
        let Some(Prompt::Search { forward, cmd, visual }) = self.prompt.take() else { return };
        if self.last_search.is_none() && split_search(pattern, if forward { '/' } else { '?' }).0.is_empty() {
            self.error("E35: No previous regular expression");
            self.after_command(run);
            return;
        }
        // The offset (`/foo/e`) and an empty pattern are worked out with the
        // motion.
        let pattern = pattern.to_string();
        let motion = Motion::Search { forward, pattern };
        if visual {
            self.visual_command(run, Cmd { act: Act::Move(motion), ..cmd });
        } else {
            let act = match cmd.act {
                Act::Prompt { op: Some(op), .. } => Act::Operate(op, Target::Motion(motion)),
                _ => Act::Move(motion),
            };
            self.normal_command(run, Cmd { act, ..cmd });
        }
        self.after_command(run);
    }

    /// The region an operator covers from `from` with motion target `t`
    /// (`:h exclusive` adjustments included).
    pub(crate) fn motion_region(buf: &Buf, from: usize, t: MTarget) -> Region {
        let (a, b) = (from.min(t.pos), from.max(t.pos));
        let span = match t.kind {
            Kind::Linewise => Span::Lines(buf.line_at(a).number, buf.line_at(b).number),
            Kind::Inclusive => {
                let line = buf.line_at(b);
                Span::Chars(a, if b >= line.to { b } else { buf.next(b) })
            }
            Kind::NoAdjust => Span::Chars(a, b),
            Kind::Exclusive => {
                let (la, lb) = (buf.line_at(a), buf.line_at(b));
                if b > a && lb.number > la.number && b == lb.from {
                    let prev = buf.line(lb.number - 1);
                    if in_indent(buf, a, 0) { Span::Lines(la.number, prev.number) } else { Span::Chars(a, prev.to) }
                } else {
                    Span::Chars(a, b)
                }
            }
        };
        Region { span, start: a }
    }

    /// An operator over a motion, object or its doubled form.
    fn operate_target(&mut self, run: &mut Run, cmd: &Cmd, op: Op, target: &Target) -> bool {
        let host = run.host;
        let region = {
            let st = run.state();
            let buf = Buf::new(st);
            let from = cursor(st);
            match target {
                Target::Line => {
                    let first = buf.line_at(from).number;
                    let last = first + cmd.n() - 1;
                    if last > buf.lines() && op != Op::Change {
                        // Vim: `5dd` with fewer lines below takes them all.
                    }
                    Some(Region { span: Span::Lines(first, last.min(buf.lines())), start: from })
                }
                Target::Object(object, inner) => object::select(&buf, from, *object, *inner, cmd.n()).map(|r| Region {
                    span: if r.linewise {
                        Span::Lines(buf.line_at(r.from).number, buf.line_at(r.to).number)
                    } else {
                        Span::Chars(r.from, r.to)
                    },
                    start: r.from,
                }),
                Target::Motion(m) => {
                    let t = self.resolve(&buf, host, from, m, cmd.count, Some(op), false);
                    t.map(|t| {
                        if t.jump || m.is_jump() {
                            self.set_pcmark(from);
                        }
                        Self::motion_region(&buf, from, t)
                    })
                }
                Target::Forced(kind, inner) => match &**inner {
                    Target::Motion(m) => {
                        let t = self.resolve(&buf, host, from, m, cmd.count, Some(op), false);
                        t.map(|t| {
                            if t.jump || m.is_jump() {
                                self.set_pcmark(from);
                            }
                            forced_region(&buf, from, t, *kind, *m == Motion::LineEnd)
                        })
                    }
                    Target::Object(object, inner) => object::select(&buf, from, *object, *inner, cmd.n()).map(|r| {
                        let (a, b) = if r.linewise { (r.from, buf.line_at(r.to).to) } else { (r.from, r.to) };
                        let span = match kind {
                            VKind::Line => Span::Lines(buf.line_at(a).number, buf.line_at(b).number),
                            // Inclusive becomes exclusive: the last grapheme stays.
                            VKind::Char if !r.linewise => Span::Chars(a, buf.prev(b).max(a)),
                            // Linewise becomes exclusive, from the first
                            // line's start to the last line's.
                            VKind::Char => Span::Chars(r.from, r.to),
                            VKind::Block => {
                                let end = buf.prev(b).max(a);
                                let (ca, cb) = (buf.col(a), buf.col(end));
                                Span::Block {
                                    first: buf.line_at(a).number,
                                    last: buf.line_at(end).number,
                                    left: ca.min(cb),
                                    right: ca.max(cb),
                                    to_end: false,
                                }
                            }
                        };
                        Region { span, start: a }
                    }),
                    _ => Some(Region { span: Span::Lines(buf.line_at(from).number, buf.line_at(from).number), start: from }),
                },
            }
        };
        let Some(region) = region else { return false };
        self.operate(run, op, region, cmd.reg, 1);
        true
    }

    /// Applies an operator to a region. `amount`: `>`/`<` repeats.
    pub(crate) fn operate(&mut self, run: &mut Run, op: Op, region: Region, reg: Option<char>, amount: usize) {
        match op {
            Op::Delete => self.delete_region(run, region, reg),
            Op::Yank => self.yank_region(run, region, reg),
            Op::Change => self.change_region(run, region, reg),
            Op::Indent | Op::Outdent => self.shift(run, region, op == Op::Indent, amount),
            Op::Format => {
                let (first, last) = {
                    let buf = Buf::new(run.state());
                    lines_of(&buf, region.span)
                };
                run.request(HostRequest::Format { first_line: first, last_line: last });
                let st = run.state();
                let pos = Buf::new(st).first_non_blank(st.line(first));
                let tr = st.select(EditorSelection::single_cursor(pos));
                self.push(run, tr);
            }
            Op::Toggle | Op::Lower | Op::Upper | Op::Rot13 => self.case_region(run, region, op),
            Op::Wrap | Op::WrapKeep => self.wrap_region(run, region, op == Op::WrapKeep),
            Op::Filter => {
                // `!{motion}`: the `:` prompt, with the lines' range, asks
                // for the command (Vim's `:.,.+N!`).
                let (first, last, tr) = {
                    let st = run.state();
                    let buf = Buf::new(st);
                    let (first, last) = lines_of(&buf, region.span);
                    (first, last, st.select(EditorSelection::single_cursor(buf.first_non_blank(buf.line(first)))))
                };
                self.push(run, tr);
                let initial = if first == last { ".!".to_string() } else { format!(".,.+{}!", last - first) };
                self.open_prompt(run, Prompt::Command, &initial);
            }
        }
    }

    fn set_change_marks(&mut self, from: usize, to: usize) {
        self.marks.insert('[', from);
        self.marks.insert(']', to);
    }

    fn delete_region(&mut self, run: &mut Run, region: Region, reg: Option<char>) {
        let (register, tr, mark) = {
            let st = run.state();
            let buf = Buf::new(st);
            let register = region_register(&buf, region.span);
            let (specs, cursor): (Vec<ChangeSpec>, usize) = match region.span {
                Span::Chars(a, b) => {
                    if a == b {
                        return;
                    }
                    (vec![ChangeSpec::delete(a, b)], after_delete(&buf, a, b))
                }
                Span::Lines(f, l) => {
                    let lines = buf.lines();
                    if l < lines {
                        let (from, to) = (buf.line(f).from, buf.line(l + 1).from);
                        let next = buf.line(l + 1);
                        (vec![ChangeSpec::delete(from, to)], buf.first_non_blank(next) - (to - from))
                    } else if f > 1 {
                        let prev = buf.line(f - 1);
                        (vec![ChangeSpec::delete(prev.to, buf.line(l).to)], buf.first_non_blank(prev))
                    } else {
                        (vec![ChangeSpec::delete(0, buf.len())], 0)
                    }
                }
                Span::Block { first, last, left, right, to_end } => {
                    let specs: Vec<_> = (first..=last)
                        .filter_map(|n| block_cols(&buf, buf.line(n), left, right, to_end))
                        .map(|(s, e)| ChangeSpec::delete(s, e))
                        .collect();
                    let top = buf.line(first);
                    let pos = buf.pos_at_col(top, left, true);
                    let end = block_cols(&buf, top, left, right, to_end).map_or(pos, |(_, e)| e);
                    (specs, after_delete(&buf, pos, end))
                }
            };
            let tr = st.update(specs).with_cursor(cursor).user_event("delete").scroll();
            (register, tr, cursor)
        };
        self.store(run, reg, register, true);
        self.push(run, tr);
        self.set_change_marks(mark, mark);
        self.marks.insert('.', mark);
    }

    fn yank_region(&mut self, run: &mut Run, region: Region, reg: Option<char>) {
        let (register, tr, (a, b)) = {
            let st = run.state();
            let buf = Buf::new(st);
            let register = region_register(&buf, region.span);
            let (pos, ends) = match region.span {
                Span::Chars(a, b) => (region.start, (a, b)),
                Span::Lines(f, l) => (region.start, (buf.line(f).from, buf.line(l).to)),
                Span::Block { first, last, left, .. } => {
                    (buf.pos_at_col(buf.line(first), left, false), (buf.line(first).from, buf.line(last).to))
                }
            };
            let pos = buf.clamp_normal(pos);
            (register, st.select(EditorSelection::single_cursor(pos)), ends)
        };
        self.store(run, reg, register, false);
        self.set_change_marks(a, b);
        self.push(run, tr);
    }

    fn change_region(&mut self, run: &mut Run, region: Region, reg: Option<char>) {
        let (register, tr, cursors) = {
            let st = run.state();
            let buf = Buf::new(st);
            let register = region_register(&buf, region.span);
            match region.span {
                Span::Chars(a, b) => (register, st.update([ChangeSpec::delete(a, b)]).with_cursor(a).user_event("delete"), vec![a]),
                Span::Lines(f, l) => {
                    let first = buf.line(f);
                    let indent = buf.first_non_blank(first) - first.from;
                    let from = first.from + indent;
                    let to = buf.line(l).to;
                    (register, st.update([ChangeSpec::delete(from, to.max(from))]).with_cursor(from).user_event("delete"), vec![from])
                }
                Span::Block { first, last, left, right, to_end } => {
                    let mut specs = vec![];
                    let mut cursors = vec![];
                    let mut removed = 0;
                    for n in first..=last {
                        if let Some((s, e)) = block_cols(&buf, buf.line(n), left, right, to_end) {
                            specs.push(ChangeSpec::delete(s, e));
                            cursors.push(s - removed);
                            removed += e - s;
                        }
                    }
                    if cursors.is_empty() {
                        cursors.push(buf.pos_at_col(buf.line(first), left, true));
                    }
                    let sel = EditorSelection::create(cursors.iter().map(|&c| EditorSelection::cursor(c, 0)).collect(), 0);
                    (register, st.update(specs).with_selection(sel).user_event("delete"), cursors)
                }
            }
        };
        self.store(run, reg, register, true);
        self.push(run, tr);
        let block = cursors.len() > 1 || matches!(region.span, Span::Block { .. });
        self.open_session(run, InsertAt::Before, 1, None, false, block);
    }

    fn shift(&mut self, run: &mut Run, region: Region, more: bool, amount: usize) {
        let tr = {
            let st = run.state();
            let buf = Buf::new(st);
            let (first, last) = lines_of(&buf, region.span);
            let unit = st.config().indent_unit.clone();
            let unit_width = crate::text::count_column(&unit, buf.tab, usize::MAX).max(1);
            let mut specs = vec![];
            let mut first_indent = 0;
            for n in first..=last {
                let line = buf.line(n);
                let text = buf.line_text(line);
                let ws = text.len() - text.trim_start_matches([' ', '\t']).len();
                let new_ws = if more {
                    if text.is_empty() {
                        0
                    } else {
                        specs.push(ChangeSpec::insert(line.from, unit.repeat(amount)));
                        ws + unit.len() * amount
                    }
                } else {
                    let cols = crate::text::count_column(&text[..ws], buf.tab, usize::MAX);
                    let target = cols.saturating_sub(unit_width * amount);
                    // Keep the leading whitespace that fits in `target` columns.
                    let mut keep = 0;
                    while keep < ws && crate::text::count_column(&text[..keep + 1], buf.tab, usize::MAX) <= target {
                        keep += 1;
                    }
                    let kept_cols = crate::text::count_column(&text[..keep], buf.tab, usize::MAX);
                    let pad = " ".repeat(target - kept_cols);
                    specs.push(ChangeSpec::replace(line.from + keep, line.from + ws, pad.clone()));
                    keep + pad.len()
                };
                if n == first {
                    first_indent = new_ws;
                }
            }
            let tr = st.update(specs);
            let pos = tr.changes.map_pos(buf.line(first).from, -1) + first_indent;
            let user_event = if more { "input.indent" } else { "delete.dedent" };
            tr.with_cursor(pos).user_event(user_event)
        };
        self.push(run, tr);
    }

    fn case_region(&mut self, run: &mut Run, region: Region, op: Op) {
        let tr = {
            let st = run.state();
            let buf = Buf::new(st);
            match region.span {
                Span::Chars(a, b) => {
                    let new = transform(op, &buf.text[a..b]);
                    st.update([ChangeSpec::replace(a, b, new)]).with_cursor(buf.clamp_normal(a))
                }
                Span::Lines(f, l) => {
                    let (from, to) = (buf.line(f).from, buf.line(l).to);
                    let new = transform(op, &buf.text[from..to]);
                    let start = region.start.max(from).min(to);
                    let pos = from + transform(op, &buf.text[from..start]).len();
                    let tr = st.update([ChangeSpec::replace(from, to, new)]);
                    tr.with_cursor(pos)
                }
                Span::Block { first, last, left, right, to_end } => {
                    let specs: Vec<_> = (first..=last)
                        .filter_map(|n| block_cols(&buf, buf.line(n), left, right, to_end))
                        .map(|(s, e)| ChangeSpec::replace(s, e, transform(op, &buf.text[s..e])))
                        .collect();
                    let pos = buf.pos_at_col(buf.line(first), left, false);
                    st.update(specs).with_cursor(pos)
                }
            }
        };
        let tr = tr.user_event("input");
        self.push(run, tr);
    }

    /// `J` and `gJ` from line `first` to `last`.
    pub(crate) fn join(&mut self, run: &mut Run, first: usize, last: usize, spaces: bool) -> bool {
        let join_spaces = self.options.join_spaces;
        let tr = {
            let st = run.state();
            let buf = Buf::new(st);
            let last = last.min(buf.lines());
            if last <= first {
                return false;
            }
            let start = buf.line(first);
            let mut acc = buf.line_text(start).to_string();
            let mut cursor = acc.len();
            for n in first + 1..=last {
                let text = buf.line_text(buf.line(n));
                if spaces {
                    let trimmed = text.trim_start_matches([' ', '\t']);
                    let sep = if trimmed.is_empty() || acc.ends_with([' ', '\t']) || acc.is_empty() || trimmed.starts_with(')') {
                        ""
                    } else if join_spaces && acc.ends_with(['.', '!', '?']) {
                        "  "
                    } else {
                        " "
                    };
                    cursor = acc.len();
                    if sep.is_empty() && !trimmed.is_empty() && acc.ends_with([' ', '\t']) {
                        cursor = acc.len() - 1;
                    }
                    acc.push_str(sep);
                    acc.push_str(trimmed);
                } else {
                    cursor = acc.len();
                    acc.push_str(text);
                }
            }
            let end = buf.line(last).to;
            let pos = start.from + cursor.min(acc.len());
            let tr = st.update([ChangeSpec::replace(start.from, end, acc.clone())]);
            // On a grapheme of the joined line.
            let line_end = start.from + acc.len();
            let pos = if pos >= line_end && line_end > start.from {
                start.from + crate::text::cluster_break(&acc, acc.len(), false)
            } else {
                pos
            };
            tr.with_cursor(pos).user_event("input")
        };
        self.push(run, tr);
        true
    }

    fn toggle_chars(&mut self, run: &mut Run, n: usize) -> bool {
        let tr = {
            let st = run.state();
            let buf = Buf::new(st);
            let from = cursor(st);
            let line = buf.line_at(from);
            if line.is_empty() {
                return false;
            }
            let mut end = from;
            for _ in 0..n {
                if end >= line.to {
                    break;
                }
                end = buf.next(end).min(line.to);
            }
            let new = toggle_case(&buf.text[from..end]);
            let new_end = from + new.len();
            let pos = if end < line.to { new_end } else { from + crate::text::cluster_break(&new, new.len(), false) };
            st.update([ChangeSpec::replace(from, end, new)]).with_cursor(pos).user_event("input")
        };
        self.push(run, tr);
        true
    }

    fn replace_chars(&mut self, run: &mut Run, text: &str, n: usize) -> bool {
        let tr = {
            let st = run.state();
            let buf = Buf::new(st);
            let from = cursor(st);
            let line = buf.line_at(from);
            let mut end = from;
            for _ in 0..n {
                if end >= line.to {
                    return false;
                }
                end = buf.next(end).min(line.to);
            }
            if text == "\n" {
                // Vim also drops the white space before the break.
                let keep = from - (buf.text[line.from..from].len() - buf.text[line.from..from].trim_end_matches([' ', '\t']).len());
                st.update([ChangeSpec::replace(keep, end, "\n")]).with_cursor(keep + 1)
            } else {
                let new = text.repeat(n);
                let pos = from + new.len() - text.len();
                st.update([ChangeSpec::replace(from, end, new)]).with_cursor(pos)
            }
        };
        self.push(run, tr.user_event("input"));
        true
    }

    fn increment(&mut self, run: &mut Run, delta: i64) -> bool {
        let tr = {
            let st = run.state();
            let buf = Buf::new(st);
            let from = cursor(st);
            let line = buf.line_at(from);
            let text = buf.line_text(line);
            let col = from - line.from;
            let bytes = text.as_bytes();
            // The number under or after the cursor.
            let mut start = col;
            if !bytes.get(col).is_some_and(u8::is_ascii_digit) {
                match bytes[col..].iter().position(u8::is_ascii_digit) {
                    Some(i) => start = col + i,
                    None => return false,
                }
            }
            while start > 0 && bytes[start - 1].is_ascii_digit() {
                start -= 1;
            }
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            let negative = start > 0 && bytes[start - 1] == b'-';
            let from_num = if negative { start - 1 } else { start };
            let Ok(value) = text[from_num..end].parse::<i128>() else { return false };
            let new = (value + delta as i128).to_string();
            let pos = line.from + from_num + new.len() - 1;
            st.update([ChangeSpec::replace(line.from + from_num, line.from + end, new)]).with_cursor(pos).user_event("input")
        };
        self.push(run, tr);
        true
    }

    /// `p` `P` `gp` `gP`.
    pub(crate) fn put(&mut self, run: &mut Run, reg: Option<char>, n: usize, before: bool, cursor_after: bool) -> bool {
        let Some(register) = self.read(run, reg) else {
            self.error(format!("E353: Nothing in register {}", reg.unwrap_or('"')));
            return false;
        };
        let tr = {
            let st = run.state();
            let buf = Buf::new(st);
            let cur = cursor(st);
            let line = buf.line_at(cur);
            match register.kind {
                RegisterKind::Chars => {
                    let text = register.text.repeat(n);
                    if text.is_empty() {
                        return false;
                    }
                    let at = if before || line.is_empty() { cur } else { buf.next(cur).min(line.to) };
                    let pos = if cursor_after {
                        at + text.len()
                    } else if text.contains('\n') {
                        at
                    } else {
                        at + crate::text::cluster_break(&text, text.len(), false)
                    };
                    st.update([ChangeSpec::insert(at, text)]).with_cursor(pos)
                }
                RegisterKind::Lines => {
                    let text = register.text.repeat(n);
                    let indent = text.len() - text.trim_start_matches([' ', '\t']).len();
                    if before {
                        let pos = if cursor_after { line.from + text.len() } else { line.from + indent };
                        st.update([ChangeSpec::insert(line.from, text)]).with_cursor(pos)
                    } else if line.number == buf.lines() {
                        let body = text.strip_suffix('\n').unwrap_or(&text);
                        let insert = format!("\n{body}");
                        let pos = if cursor_after { line.to + insert.len() } else { line.to + 1 + indent };
                        st.update([ChangeSpec::insert(line.to, insert)]).with_cursor(pos)
                    } else {
                        let at = line.to + 1;
                        let pos = if cursor_after { at + text.len() } else { at + indent };
                        st.update([ChangeSpec::insert(at, text)]).with_cursor(pos)
                    }
                }
                RegisterKind::Block { width } => {
                    let rows: Vec<&str> = register.text.split('\n').collect();
                    let col = if before || line.is_empty() { buf.col(cur) } else { buf.col(cur) + 1 };
                    let mut specs = vec![];
                    let mut added = 0;
                    let mut cursor_pos = None;
                    for (i, row) in rows.iter().enumerate() {
                        let piece: String = {
                            let pad = width.saturating_sub(row.chars().count());
                            let mut s = String::new();
                            for k in 0..n {
                                s.push_str(row);
                                if k + 1 < n || true {
                                    s.push_str(&" ".repeat(pad));
                                }
                            }
                            s
                        };
                        let number = line.number + i;
                        if number <= buf.lines() {
                            let l = buf.line(number);
                            let width_now = buf.col(l.to);
                            let at = buf.pos_at_col(l, col, true);
                            let rest_empty = at >= l.to;
                            let piece = if rest_empty { piece.trim_end_matches(' ').to_string() } else { piece };
                            let insert = if width_now < col { format!("{}{}", " ".repeat(col - width_now), piece) } else { piece };
                            if i == 0 {
                                cursor_pos = Some(at + col.saturating_sub(width_now));
                            }
                            specs.push(ChangeSpec::insert(at, insert));
                        } else {
                            let insert = format!("\n{}{}", " ".repeat(col), piece.trim_end_matches(' '));
                            added += insert.len();
                            specs.push(ChangeSpec::insert(buf.len(), insert));
                        }
                    }
                    let _ = added;
                    st.update(specs).with_cursor(cursor_pos.unwrap_or(cur))
                }
            }
        };
        let tr = tr.user_event("input.paste").scroll();
        self.push(run, tr);
        true
    }

    /// `.`: the last change again, `count` replacing its count.
    pub(crate) fn dot(&mut self, run: &mut Run, count: Option<usize>) {
        // `"1p` then `.` puts `"2`, then `"3`… (`:h redo-register`).
        if let Some(RepeatRec { what: Repeatable::Normal(cmd), .. }) = &mut self.repeat
            && matches!(cmd.act, Act::Put { .. })
            && let Some(r @ '1'..='8') = cmd.reg
        {
            cmd.reg = Some((r as u8 + 1) as char);
        }
        let Some(rec) = self.repeat.clone() else { return };
        self.replay_depth_dot += 1;
        self.begin_change();
        match rec.what.clone() {
            Repeatable::Normal(mut cmd) => {
                if count.is_some() {
                    cmd.count = count;
                }
                self.normal_command(run, cmd);
            }
            Repeatable::Visual { cmd, kind, lines, width } => {
                let mut cmd = cmd;
                if count.is_some() {
                    cmd.count = count;
                }
                self.visual_extent(run, kind, lines, width);
                self.visual_command(run, cmd);
            }
        }
        if matches!(self.mode, ModeState::Insert(_)) {
            if rec.backspaced > 0 && !rec.replace {
                self.delete_back(run, rec.backspaced);
            }
            if let Some(text) = &rec.inserted
                && !text.is_empty()
            {
                if rec.replace {
                    self.overwrite(run, text);
                } else {
                    self.insert_literal(run, text);
                }
            }
            self.leave_insert(run);
        }
        self.end_change();
        self.replay_depth_dot -= 1;
        // `.` keeps the record, with the new count.
        if let Some(count) = count
            && let Some(RepeatRec { what: Repeatable::Normal(cmd) | Repeatable::Visual { cmd, .. }, .. }) = &mut self.repeat
        {
            cmd.count = Some(count);
        }
    }

    /// `@x`: a register's keys, `count` times.
    fn play(&mut self, run: &mut Run, reg: char, count: usize) {
        let reg = if reg == '@' {
            match self.last_play {
                Some(r) => r,
                None => {
                    self.error("E748: No previously used register");
                    return;
                }
            }
        } else {
            reg
        };
        if reg == ':' {
            self.last_play = Some(':');
            if let Some(line) = self.registers.command.clone() {
                for _ in 0..count {
                    self.ex(run, &line);
                }
            } else {
                self.error("E30: No previous command line");
            }
            return;
        }
        let Some(register) = self.read(run, Some(reg)) else {
            self.error(format!("E748: Nothing in register {reg}"));
            return;
        };
        self.last_play = Some(reg);
        if self.replay_depth >= 20 {
            self.error("E169: Command too recursive");
            return;
        }
        let keys = parse_keys(&register.text).unwrap_or_else(|_| register.text.chars().map(Key::char).collect());
        let keys: Vec<Key> = if register.kind == RegisterKind::Lines {
            // A line-wise register ends with a line break: Enter.
            keys
        } else {
            keys
        };
        self.replay_depth += 1;
        let replaying = run.replaying;
        run.replaying = true;
        for _ in 0..count {
            for &key in &keys {
                self.key(run, key);
            }
        }
        run.replaying = replaying;
        self.replay_depth -= 1;
    }

    pub(crate) fn scroll(&mut self, run: &mut Run, s: ScrollCmd, count: Option<usize>) {
        let host = run.host;
        let (tr, request) = {
            let st = run.state();
            let buf = Buf::new(st);
            let from = match &self.mode {
                ModeState::Visual(v) => v.head,
                _ => cursor(st),
            };
            let line = buf.line_at(from).number;
            let lines = buf.lines();
            let (top, bottom) = host.visible_lines(st).unwrap_or((line.saturating_sub(15).max(1), (line + 14).min(lines)));
            let height = bottom.saturating_sub(top) + 1;
            let col = self.want_at(from).unwrap_or_else(|| buf.col(from));
            let at_line = |n: usize| -> usize {
                let target = buf.line(n.clamp(1, lines));
                if col == usize::MAX { buf.last_char(target) } else { buf.pos_at_col(target, col, false) }
            };
            match s {
                ScrollCmd::Cursor { at, first_non_blank } => {
                    let number = count.unwrap_or(line).clamp(1, lines);
                    let pos = if first_non_blank {
                        buf.first_non_blank(buf.line(number))
                    } else if number == line {
                        from
                    } else {
                        at_line(number)
                    };
                    (Some(pos), Scroll::Cursor(at))
                }
                ScrollCmd::Lines { down } => {
                    let n = count.unwrap_or(1).max(1);
                    let (new_top, new_bottom) =
                        if down { (top + n, bottom + n) } else { (top.saturating_sub(n).max(1), bottom.saturating_sub(n)) };
                    let pos = if line < new_top {
                        Some(at_line(new_top))
                    } else if line > new_bottom && new_bottom >= 1 {
                        Some(at_line(new_bottom))
                    } else {
                        None
                    };
                    (pos, Scroll::Lines(if down { n as i64 } else { -(n as i64) }))
                }
                ScrollCmd::HalfPage { down } => {
                    let n = count.unwrap_or((height / 2).max(1));
                    let target = if down { (line + n).min(lines) } else { line.saturating_sub(n).max(1) };
                    (Some(at_line(target)), Scroll::Lines(if down { n as i64 } else { -(n as i64) }))
                }
                ScrollCmd::Page { down } => {
                    let n = count.unwrap_or(1).max(1) * height.saturating_sub(2).max(1);
                    let target = if down { (line + n).min(lines) } else { line.saturating_sub(n).max(1) };
                    (Some(at_line(target)), Scroll::Lines(if down { n as i64 } else { -(n as i64) }))
                }
            }
        };
        run.request(HostRequest::Scroll(request));
        if let Some(pos) = tr {
            if let ModeState::Visual(mut v) = self.mode.clone() {
                v.head = pos;
                self.mode = ModeState::Visual(v);
                self.show_visual(run);
            } else {
                let st = run.state();
                let tr = st.select(EditorSelection::single_cursor(pos));
                if let Some(w) = self.want {
                    self.want = Some((pos, w.1));
                }
                self.push(run, tr);
            }
        }
    }
}

/// The first and last lines a span touches.
pub(crate) fn lines_of(buf: &Buf, span: Span) -> (usize, usize) {
    match span {
        Span::Chars(a, b) => (buf.line_at(a).number, buf.line_at(b.max(a)).number),
        Span::Lines(f, l) => (f, l),
        Span::Block { first, last, .. } => (first, last),
    }
}

/// The keyword under or after the cursor on its line (`*`), else the
/// non-blank run.
fn word_under(buf: &Buf, pos: usize) -> Option<(usize, usize)> {
    let line = buf.line_at(pos);
    let text = buf.line_text(line);
    let col = pos - line.from;
    let find = |pred: &dyn Fn(char) -> bool| -> Option<(usize, usize)> {
        // Under the cursor, else the first after it.
        let mut start =
            if text[col..].chars().next().is_some_and(pred) { col } else { col + text[col..].char_indices().find(|&(_, c)| pred(c))?.0 };
        while let Some(c) = text[..start].chars().next_back() {
            if !pred(c) {
                break;
            }
            start -= c.len_utf8();
        }
        let end = start + text[start..].char_indices().find(|&(_, c)| !pred(c)).map_or(text.len() - start, |(i, _)| i);
        Some((line.from + start, line.from + end))
    };
    find(&super::buf::is_keyword).or_else(|| find(&|c: char| !c.is_whitespace()))
}

/// A search offset (`:h search-offset`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Offset {
    #[default]
    None,
    /// `[+-]N`: lines below or above, at the line's start.
    Line(i64),
    /// `s[+-N]`, `b[+-N]`: characters from the match's start.
    Start(i64),
    /// `e[+-N]`: characters from its last character.
    End(i64),
}

/// `pattern/offset`: the pattern, and what follows an unescaped delimiter
/// (`None` without one).
pub(crate) fn split_search(raw: &str, delimiter: char) -> (String, Option<String>) {
    let mut out = String::new();
    let mut chars = raw.char_indices();
    while let Some((i, c)) = chars.next() {
        if c == '\\' {
            out.push(c);
            if let Some((_, n)) = chars.next() {
                out.push(n);
            }
        } else if c == delimiter {
            return (out, Some(raw[i + c.len_utf8()..].to_string()));
        } else {
            out.push(c);
        }
    }
    (out, None)
}

/// An offset, and the search after a `;`.
pub(crate) fn parse_offset(text: &str) -> Result<(Offset, Option<String>), String> {
    let (off, rest) = match text.find(';') {
        Some(i) => (&text[..i], Some(text[i + 1..].to_string())),
        None => (text, None),
    };
    let number = |s: &str| -> Result<i64, String> {
        match s {
            "" => Ok(0),
            "+" => Ok(1),
            "-" => Ok(-1),
            _ => s
                .trim_start_matches('+')
                .parse::<i64>()
                .map_err(|_| format!("E59: invalid search offset: {text} (supported: [+-]N, e[+-N], s[+-N], b[+-N] and ;/next)")),
        }
    };
    let offset = match off.chars().next() {
        None => Offset::None,
        Some('e') => Offset::End(number(&off[1..])?),
        Some('s' | 'b') => Offset::Start(number(&off[1..])?),
        Some(_) => Offset::Line(number(off)?),
    };
    Ok((offset, rest))
}

/// `n` characters on (back when negative), through line breaks as Vim's
/// `incl` and `decl` step.
fn step_chars(buf: &Buf, mut pos: usize, n: i64) -> usize {
    for _ in 0..n.unsigned_abs() {
        let step = if n > 0 { motion::incl(buf, &mut pos) } else { motion::decl(buf, &mut pos) };
        if step == super::buf::Step::Edge {
            break;
        }
    }
    pos
}

/// `dv`, `dV`, `d⌃V` (`:h o_v`): the region a motion covers with its type
/// forced. `to_end`: the motion was `$` (a block to each line's end).
fn forced_region(buf: &Buf, from: usize, t: MTarget, kind: VKind, to_end: bool) -> Region {
    let (a, b) = (from.min(t.pos), from.max(t.pos));
    let span = match kind {
        VKind::Line => Span::Lines(buf.line_at(a).number, buf.line_at(b).number),
        VKind::Char => match t.kind {
            // Linewise becomes exclusive; inclusive and exclusive swap.
            Kind::Linewise | Kind::Inclusive => Span::Chars(a, b),
            Kind::Exclusive | Kind::NoAdjust => Span::Chars(a, super::visual::incl_end(buf, b)),
        },
        VKind::Block => {
            let (ca, cb) = (buf.col(from), buf.col(t.pos));
            Span::Block { first: buf.line_at(a).number, last: buf.line_at(b).number, left: ca.min(cb), right: ca.max(cb), to_end }
        }
    };
    Region { span, start: a }
}

/// A block's row on `line`, with a tab the block's edge cuts through given
/// as the spaces of it that are inside (Vim's `block_prep`).
pub(crate) fn block_row(buf: &Buf, line: crate::doc::Line, left: usize, right: usize, to_end: bool) -> String {
    let mut out = String::new();
    let mut pos = line.from;
    let mut col = 0;
    let hi = if to_end { usize::MAX } else { right + 1 };
    while pos < line.to {
        let next = buf.next(pos).min(line.to);
        let g = &buf.text[pos..next];
        let w = if g == "\t" { buf.tab - col % buf.tab } else { 1 };
        if col + w > left && col < hi {
            if g == "\t" && (col < left || col + w > hi) {
                out.push_str(&" ".repeat((col + w).min(hi) - col.max(left)));
            } else {
                out.push_str(g);
            }
        }
        col += w;
        pos = next;
    }
    out
}

/// The tabs a block's edges cut through, as spaces: Vim splits them before
/// it changes a block, so its columns fall between characters.
pub(crate) fn split_block_tabs(buf: &Buf, first: usize, last: usize, left: usize, right: usize, to_end: bool) -> Vec<ChangeSpec> {
    let mut specs = vec![];
    for n in first..=last {
        let line = buf.line(n);
        let mut pos = line.from;
        let mut col = 0;
        while pos < line.to {
            let next = buf.next(pos).min(line.to);
            let w = if &buf.text[pos..next] == "\t" { buf.tab - col % buf.tab } else { 1 };
            let cuts = |edge: usize| col < edge && edge < col + w;
            if w > 1 && (cuts(left) || !to_end && cuts(right + 1)) {
                specs.push(ChangeSpec::replace(pos, next, " ".repeat(w)));
            }
            col += w;
            pos = next;
        }
    }
    specs
}

/// Whether `line` is kept as it is by `gq`: inside a heading, rule, code
/// or math block, table, HTML block or link reference.
fn verbatim_line(buf: &Buf, line: crate::doc::Line) -> bool {
    use markdown::NodeKind::*;
    if buf.is_blank_line(line) {
        return false;
    }
    let tree = buf.state.tree();
    let node = tree.resolve_inner(buf.first_non_blank(line) as u32, 1);
    std::iter::once(node).chain(node.ancestors()).any(|n| {
        matches!(
            n.kind(),
            FencedCode
                | CodeBlock
                | MathBlock
                | HTMLBlock
                | Table
                | HorizontalRule
                | LinkReference
                | CommentBlock
                | ProcessingInstructionBlock
                | ATXHeading1
                | ATXHeading2
                | ATXHeading3
                | ATXHeading4
                | ATXHeading5
                | ATXHeading6
                | SetextHeading1
                | SetextHeading2
        )
    })
}

impl Vim {
    /// Splits the tabs a visual block's edges cut (before changing it) and
    /// returns the selection, mapped.
    pub(crate) fn split_tabs(&mut self, run: &mut Run, v: super::Visual) -> super::Visual {
        if v.kind != VKind::Block {
            return v;
        }
        let want = self.want_at(v.head);
        let tr = {
            let st = run.state();
            let buf = Buf::new(st);
            let (first, last, left, right, to_end) = super::visual::block_bounds(&buf, &v, want);
            let specs = split_block_tabs(&buf, first, last, left, right, to_end);
            if specs.is_empty() {
                return v;
            }
            st.update(specs).user_event("input")
        };
        let (anchor, head) = (tr.changes.map_pos(v.anchor, -1), tr.changes.map_pos(v.head, -1));
        self.push(run, tr);
        if let Some(w) = want {
            self.want = Some((head, w));
        }
        let v = super::Visual { anchor, head, ..v };
        if matches!(self.mode, ModeState::Visual(_)) {
            self.mode = ModeState::Visual(v);
        }
        v
    }

    /// `U`: the last changed line back as it was before its latest changes
    /// (itself a change, so `U` again redoes them and `u` undoes it).
    fn line_undo_command(&mut self, run: &mut Run) {
        let Some(undo) = self.line_undo.clone() else { return };
        let (tr, current, col) = {
            let st = run.state();
            let buf = Buf::new(st);
            if undo.start > buf.len() {
                return;
            }
            let line = buf.line_at(undo.start);
            if line.from != undo.start {
                return;
            }
            let current = buf.line_text(line).to_string();
            let head = cursor(st);
            let col = if buf.line_at(head).number == line.number { head - line.from } else { 0 };
            let mut at = undo.col.min(undo.original.len());
            while !undo.original.is_char_boundary(at) {
                at -= 1;
            }
            (
                st.update([ChangeSpec::replace(line.from, line.to, undo.original.clone())]).with_cursor(line.from + at).user_event("input"),
                current,
                col,
            )
        };
        self.undoing_line = true;
        self.push(run, tr);
        self.undoing_line = false;
        let fix = {
            let st = run.state();
            let head = st.selection().main().head();
            let pos = Buf::new(st).clamp_normal(head);
            (pos != head).then(|| st.select(EditorSelection::single_cursor(pos)))
        };
        if let Some(fix) = fix {
            self.push(run, fix);
        }
        self.line_undo = Some(super::LineUndo { start: undo.start, original: current, col });
    }

    /// `g;` and `g,`: `delta` entries through the change list.
    fn change_list_move(&mut self, run: &mut Run, delta: i64) {
        let len = self.change_list.len();
        if len == 0 {
            self.error("E664: Changelist is empty");
            return;
        }
        let n = self.change_idx.min(len) as i64;
        let target = if delta < 0 {
            if n == 0 {
                self.error("E662: At start of changelist");
                return;
            }
            (n + delta).max(0)
        } else if n + delta >= len as i64 {
            if n == len as i64 - 1 {
                self.error("E663: At end of changelist");
                return;
            }
            len as i64 - 1
        } else {
            n + delta
        };
        self.change_idx = target as usize;
        let pos = self.change_list[self.change_idx];
        let tr = {
            let st = run.state();
            let buf = Buf::new(st);
            st.select(EditorSelection::single_cursor(buf.clamp_normal(pos))).scroll()
        };
        self.push(run, tr);
    }

    /// `⌃O` and `⌃I`: `delta` entries through the jump list. `false` when
    /// it has no entry there (the app's history takes the key).
    fn jump_list_move(&mut self, run: &mut Run, delta: i64) -> bool {
        let here = {
            let st = run.state();
            let buf = Buf::new(st);
            // Vim's cleanup_jumplist: of the entries on one line, the newest.
            let lines: Vec<usize> = self.jumps.iter().map(|&p| buf.line_at(p.min(buf.len())).number).collect();
            let mut seen = std::collections::HashSet::new();
            let keep: Vec<bool> = lines.iter().rev().map(|l| seen.insert(*l)).collect::<Vec<_>>().into_iter().rev().collect();
            let at_end = self.jump_idx >= self.jumps.len();
            let removed_before = keep[..self.jump_idx.min(keep.len())].iter().filter(|k| !**k).count();
            let mut i = 0;
            self.jumps.retain(|_| {
                i += 1;
                keep[i - 1]
            });
            self.jump_idx = if at_end { self.jumps.len() } else { self.jump_idx - removed_before };
            let head = cursor(st);
            (head, buf.line_at(head).number)
        };
        let (head, line) = here;
        if self.jumps.is_empty() {
            return false;
        }
        let len = self.jumps.len() as i64;
        let idx = self.jump_idx as i64;
        if idx + delta < 0 || idx + delta >= len {
            return false;
        }
        if self.jump_idx == self.jumps.len() {
            // The first ⌃O after a jump: the cursor joins the list, so ⌃I
            // comes back here.
            let st = run.state();
            let buf = Buf::new(st);
            self.jumps.retain(|&p| buf.line_at(p.min(buf.len())).number != line);
            self.set_pcmark(head);
            self.jump_idx -= 1;
            if self.jump_idx as i64 + delta < 0 {
                return false;
            }
        }
        self.jump_idx = (self.jump_idx as i64 + delta) as usize;
        let pos = self.jumps[self.jump_idx];
        let tr = {
            let st = run.state();
            let buf = Buf::new(st);
            st.select(EditorSelection::single_cursor(buf.clamp_normal(pos))).scroll()
        };
        self.push(run, tr);
        true
    }

    /// `gq` (`keep`: `gw`): the region's lines refilled to 'textwidth'.
    fn wrap_region(&mut self, run: &mut Run, region: Region, keep: bool) {
        let width = self.options.text_width;
        let (tr, keep_at) = {
            let st = run.state();
            let buf = Buf::new(st);
            let (first, last) = lines_of(&buf, region.span);
            let rows: Vec<(&str, bool)> = (first..=last).map(|n| (buf.line_text(buf.line(n)), verbatim_line(&buf, buf.line(n)))).collect();
            let new = super::format::format_lines(&rows, width, buf.tab).join("\n");
            let (from, to) = (buf.line(first).from, buf.line(last).to);
            let head = cursor(st);
            // `gw` keeps the cursor on the same text: as many non-blanks in.
            let keep_at = if (from..=to).contains(&head) {
                let k = buf.text[from..head].chars().filter(|c| !c.is_whitespace()).count();
                let mut seen = 0;
                let off = new.char_indices().find(|&(_, c)| {
                    if c.is_whitespace() {
                        return false;
                    }
                    seen += 1;
                    seen > k
                });
                from + off.map_or(new.len(), |(i, _)| i)
            } else {
                head
            };
            let last_start = from + new.rfind('\n').map_or(0, |i| i + 1);
            let tr = st.update([ChangeSpec::replace(from, to, new.clone())]);
            let pos = if keep { if keep_at > to { tr.changes.map_pos(keep_at, 1) } else { keep_at } } else { last_start };
            (tr.with_cursor(pos).user_event("input"), keep)
        };
        self.push(run, tr);
        let fix = {
            let st = run.state();
            let buf = Buf::new(st);
            let head = st.selection().main().head();
            let pos = if keep_at { buf.clamp_normal(head) } else { buf.first_non_blank(buf.line_at(head)) };
            (pos != head).then(|| st.select(EditorSelection::single_cursor(pos)))
        };
        if let Some(fix) = fix {
            self.push(run, fix);
        }
    }

    /// `n` graphemes before the cursor deleted (`.` replaying Backspace
    /// past where an insert began).
    pub(crate) fn delete_back(&mut self, run: &mut Run, n: usize) {
        let tr = {
            let st = run.state();
            let buf = Buf::new(st);
            let head = st.selection().main().head();
            let mut p = head;
            for _ in 0..n {
                if p == 0 {
                    break;
                }
                p = buf.prev(p);
            }
            if p == head {
                return;
            }
            st.update([ChangeSpec::delete(p, head)]).with_cursor(p).user_event("delete.backward")
        };
        self.push(run, tr);
    }
}
