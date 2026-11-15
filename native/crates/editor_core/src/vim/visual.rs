//! Visual modes (charwise `v`, linewise `V`, block `⌃V`): the selection
//! shown as editor selections (one range per line for blocks), motions and
//! objects that move its head, and the commands that act on it. Block
//! insert, append and change are multi-cursor edits.

use crate::change::ChangeSpec;
use crate::selection::EditorSelection;

use super::buf::Buf;
use super::exec::{Region, Span, block_cols, cursor, region_register};
use super::motion::Want;
use super::object;
use super::parse::{Act, Cmd, InsertAt, Op, VKind};
use super::registers::RegisterKind;
use super::{ModeState, Prompt, Repeatable, Run, Vim, Visual};

/// The end of an inclusive selection ending on the grapheme at `pos` (its
/// line break, at a line end).
pub(crate) fn incl_end(buf: &Buf, pos: usize) -> usize {
    let line = buf.line_at(pos);
    if pos >= line.to { (pos + 1).min(buf.len()) } else { buf.next(pos) }
}

/// The editor selection that shows `v`. `want`: the remembered column
/// (`usize::MAX` after `$`, which takes blocks to each line's end).
pub(crate) fn selection(buf: &Buf, v: &Visual, want: Option<usize>) -> EditorSelection {
    let (a, h) = (v.anchor.min(buf.len()), v.head.min(buf.len()));
    match v.kind {
        VKind::Char => {
            if h >= a {
                EditorSelection::single(a, incl_end(buf, h))
            } else {
                EditorSelection::single(incl_end(buf, a), h)
            }
        }
        VKind::Line => {
            let (la, lh) = (buf.line_at(a), buf.line_at(h));
            if h >= a { EditorSelection::single(la.from, lh.to) } else { EditorSelection::single(la.to, lh.from) }
        }
        VKind::Block => {
            let (first, last, left, right, to_end) = block_bounds(buf, v, want);
            let head_line = buf.line_at(h).number;
            let leftward = buf.col(h) < buf.col(a);
            let mut ranges = vec![];
            let mut main = 0;
            for n in first..=last {
                if let Some((s, e)) = block_cols(buf, buf.line(n), left, right, to_end) {
                    if n == head_line {
                        main = ranges.len();
                    }
                    ranges.push(if leftward { EditorSelection::range(e, s) } else { EditorSelection::range(s, e) });
                }
            }
            if ranges.is_empty() {
                return EditorSelection::single_cursor(h);
            }
            EditorSelection::create(ranges, main)
        }
    }
}

/// A block's lines and columns.
pub(crate) fn block_bounds(buf: &Buf, v: &Visual, want: Option<usize>) -> (usize, usize, usize, usize, bool) {
    let (la, lh) = (buf.line_at(v.anchor).number, buf.line_at(v.head).number);
    let (ca, ch) = (buf.col(v.anchor), buf.col(v.head));
    let to_end = want == Some(usize::MAX);
    (la.min(lh), la.max(lh), ca.min(ch), ca.max(ch), to_end)
}

/// Vim's anchor and head graphemes for an editor selection.
pub(crate) fn from_selection(buf: &Buf, anchor: usize, head: usize) -> (usize, usize) {
    if head > anchor {
        (anchor, buf.prev(head).max(anchor))
    } else if head < anchor {
        (buf.prev(anchor).max(head), head)
    } else {
        (anchor, head)
    }
}

/// The region a visual selection covers.
pub(crate) fn region(buf: &Buf, v: &Visual, want: Option<usize>) -> Region {
    let (lo, hi) = (v.anchor.min(v.head), v.anchor.max(v.head));
    match v.kind {
        VKind::Char => Region { span: Span::Chars(lo, incl_end(buf, hi)), start: lo },
        VKind::Line => {
            let first = buf.line_at(lo);
            Region { span: Span::Lines(first.number, buf.line_at(hi).number), start: first.from }
        }
        VKind::Block => {
            let (first, last, left, right, to_end) = block_bounds(buf, v, want);
            Region { span: Span::Block { first, last, left, right, to_end }, start: buf.pos_at_col(buf.line(first), left, false) }
        }
    }
}

impl Vim {
    pub(crate) fn visual(&self) -> Option<Visual> {
        match &self.mode {
            ModeState::Visual(v) => Some(*v),
            _ => None,
        }
    }

    fn visual_want(&self, v: &Visual) -> Option<usize> {
        self.want_at(v.head)
    }

    /// Shows the visual selection.
    pub(crate) fn show_visual(&mut self, run: &mut Run) {
        let Some(v) = self.visual() else { return };
        let want = self.visual_want(&v);
        let tr = {
            let st = run.state();
            let buf = Buf::new(st);
            st.select(selection(&buf, &v, want)).scroll().user_event("select")
        };
        self.push(run, tr);
    }

    pub(crate) fn enter_visual(&mut self, run: &mut Run, kind: VKind) {
        let pos = cursor(run.state());
        if let Some(w) = self.want {
            self.want = Some((pos, if w.0 == pos { w.1 } else { Buf::new(run.state()).col(pos) }));
        }
        self.mode = ModeState::Visual(Visual { kind, anchor: pos, head: pos });
        self.show_visual(run);
    }

    /// Leaves visual mode, setting `'<` `'>` and `gv`'s selection; the
    /// cursor goes to `to` (default: the head).
    pub(crate) fn leave_visual(&mut self, run: &mut Run, to: Option<usize>) {
        let Some(v) = self.visual() else { return };
        self.mark_visual(run, &v);
        self.mode = ModeState::Normal;
        let tr = {
            let st = run.state();
            let buf = Buf::new(st);
            let pos = buf.clamp_normal(to.unwrap_or(v.head));
            st.select(EditorSelection::single_cursor(pos)).user_event("select")
        };
        self.push(run, tr);
    }

    fn mark_visual(&mut self, run: &mut Run, v: &Visual) {
        let (lo, hi) = (v.anchor.min(v.head), v.anchor.max(v.head));
        let buf = Buf::new(run.state());
        let (start, end) = match v.kind {
            VKind::Line => (buf.line_at(lo).from, buf.last_char(buf.line_at(hi))),
            _ => (lo, hi),
        };
        self.marks.insert('<', start);
        self.marks.insert('>', end);
        self.last_visual = Some(*v);
    }

    /// `gv`: the last visual selection again (in visual mode, swapped with
    /// the current one).
    pub(crate) fn reselect(&mut self, run: &mut Run) {
        let Some(last) = self.last_visual else { return };
        let current = self.visual();
        let len = run.state().doc().len();
        let last = Visual { anchor: last.anchor.min(len), head: last.head.min(len), ..last };
        self.mode = ModeState::Visual(last);
        if let Some(cur) = current {
            self.last_visual = Some(cur);
        }
        self.show_visual(run);
    }

    /// Recreates a visual selection of the recorded size at the cursor
    /// (for `.` after a visual command).
    pub(crate) fn visual_extent(&mut self, run: &mut Run, kind: VKind, lines: usize, width: usize) {
        let (anchor, head) = {
            let st = run.state();
            let buf = Buf::new(st);
            let cur = cursor(st);
            let line = buf.line_at(cur);
            let last = buf.line((line.number + lines.max(1) - 1).min(buf.lines()));
            let head = match kind {
                VKind::Char if lines <= 1 => {
                    let mut p = cur;
                    for _ in 1..width.max(1) {
                        if p >= line.to {
                            break;
                        }
                        p = buf.next(p).min(line.to);
                    }
                    p
                }
                VKind::Char => buf.pos_at_col(last, width, false),
                VKind::Line => last.from,
                VKind::Block => buf.pos_at_col(last, buf.col(cur) + width.max(1) - 1, false),
            };
            (cur, head)
        };
        self.mode = ModeState::Visual(Visual { kind, anchor, head });
    }

    /// What `.` needs to redo a visual command.
    fn visual_repeat(&self, buf: &Buf, v: &Visual, cmd: Cmd) -> Repeatable {
        let (lo, hi) = (v.anchor.min(v.head), v.anchor.max(v.head));
        let lines = buf.line_at(hi).number - buf.line_at(lo).number + 1;
        let width = match v.kind {
            VKind::Char if lines == 1 => {
                let mut n = 1;
                let mut p = lo;
                while p < hi {
                    p = buf.next(p);
                    n += 1;
                }
                n
            }
            VKind::Char => buf.col(hi),
            VKind::Line => 0,
            VKind::Block => {
                let (_, _, left, right, _) = block_bounds(buf, v, self.want_at(v.head));
                right + 1 - left
            }
        };
        Repeatable::Visual { cmd, kind: v.kind, lines, width }
    }

    pub(crate) fn visual_command(&mut self, run: &mut Run, cmd: Cmd) {
        let Some(v) = self.visual() else { return };
        let n = cmd.n();
        let host = run.host;
        match cmd.act.clone() {
            Act::Move(m) => {
                let jump = {
                    let st = run.state();
                    let buf = Buf::new(st);
                    let old_want = self.want_at(v.head).unwrap_or_else(|| buf.col(v.head));
                    let Some(t) = self.resolve(&buf, host, v.head, &m, cmd.count, None, true) else { return };
                    let line = buf.line_at(t.pos);
                    // `l` and the rest stop on the last grapheme; `$` reaches the line end.
                    let pos = if t.want == Want::End || old_want == usize::MAX && t.want == Want::Keep {
                        t.pos
                    } else {
                        t.pos.min(buf.last_char(line).max(line.from))
                    };
                    self.set_want(&buf, pos, t.want, old_want);
                    self.mode = ModeState::Visual(Visual { head: pos, ..v });
                    (t.jump || m.is_jump()).then_some(v.head)
                };
                if let Some(from) = jump {
                    self.set_pcmark(from);
                }
                self.show_visual(run);
            }
            Act::SelectObject(obj, inner) => {
                let selected = {
                    let buf = Buf::new(run.state());
                    object::select(&buf, v.head, obj, inner, n).map(|r| (r, buf.prev(r.to).max(r.from), buf.line_at(r.to).from))
                };
                let Some((r, last_char, last_line)) = selected else { return };
                let nv = if r.linewise {
                    let anchor = if v.anchor == v.head || v.kind != VKind::Line { r.from } else { v.anchor.min(r.from) };
                    Visual { kind: VKind::Line, anchor, head: last_line }
                } else if v.anchor == v.head {
                    Visual { kind: if v.kind == VKind::Line { VKind::Char } else { v.kind }, anchor: r.from, head: last_char.max(r.from) }
                } else {
                    Visual { head: last_char.max(r.from), anchor: v.anchor.min(r.from), ..v }
                };
                self.mode = ModeState::Visual(nv);
                self.show_visual(run);
            }
            Act::Operate(op, _) => {
                let amount = if matches!(op, Op::Indent | Op::Outdent) { n } else { 1 };
                self.visual_operate(run, &v, op, None, cmd.reg, amount, cmd.clone());
            }
            Act::Short(c) => {
                let block = v.kind == VKind::Block;
                let (op, kind, to_end) = match c {
                    'x' => (Op::Delete, v.kind, false),
                    's' => (Op::Change, v.kind, false),
                    'X' | 'D' if block && c == 'D' => (Op::Delete, VKind::Block, true),
                    'X' | 'D' => (Op::Delete, VKind::Line, false),
                    'C' if block => (Op::Change, VKind::Block, true),
                    'S' | 'R' | 'C' => (Op::Change, VKind::Line, false),
                    _ if block => (Op::Yank, VKind::Block, false),
                    _ => (Op::Yank, VKind::Line, false),
                };
                let v2 = Visual { kind, ..v };
                if to_end {
                    self.want = Some((v.head, usize::MAX));
                }
                self.visual_operate(run, &v2, op, Some(()), cmd.reg, 1, cmd.clone());
            }
            Act::Join { spaces } => {
                let (first, last, rep) = {
                    let buf = Buf::new(run.state());
                    let (lo, hi) = (v.anchor.min(v.head), v.anchor.max(v.head));
                    (buf.line_at(lo).number, buf.line_at(hi).number, self.visual_repeat(&buf, &v, cmd.clone()))
                };
                self.mark_visual(run, &v);
                self.mode = ModeState::Normal;
                self.begin_change();
                if !self.join(run, first, last.max(first + 1), spaces) {
                    self.leave_to_cursor(run);
                }
                self.end_change();
                self.remember(rep);
            }
            Act::ReplaceChar(text) => {
                self.begin_change();
                let v = self.split_tabs(run, v);
                let (tr, rep) = {
                    let st = run.state();
                    let buf = Buf::new(st);
                    let want = self.want_at(v.head);
                    let r = region(&buf, &v, want);
                    let ranges: Vec<(usize, usize)> = match r.span {
                        Span::Chars(a, b) => vec![(a, b)],
                        Span::Lines(f, l) => vec![(buf.line(f).from, buf.line(l).to)],
                        Span::Block { first, last, left, right, to_end } => {
                            (first..=last).filter_map(|n| block_cols(&buf, buf.line(n), left, right, to_end)).collect()
                        }
                    };
                    let mut specs = vec![];
                    for (a, b) in ranges {
                        let mut p = a;
                        while p < b {
                            let next = buf.next(p).min(b);
                            if &buf.text[p..next] != "\n" {
                                specs.push(ChangeSpec::replace(p, next, text.clone()));
                            }
                            p = next;
                        }
                    }
                    let start = buf.clamp_normal(r.start);
                    (st.update(specs).with_cursor(start).user_event("input"), self.visual_repeat(&buf, &v, cmd.clone()))
                };
                self.mark_visual(run, &v);
                self.mode = ModeState::Normal;
                self.begin_change();
                self.push(run, tr);
                self.end_change();
                self.end_change();
                self.remember(rep);
            }
            Act::VisualPut { keep_register } => self.visual_put(run, &v, cmd, keep_register),
            Act::SwapEnds { horizontal } => {
                let nv = if horizontal && v.kind == VKind::Block {
                    let buf = Buf::new(run.state());
                    let (ca, ch) = (buf.col(v.anchor), buf.col(v.head));
                    Visual {
                        anchor: buf.pos_at_col(buf.line_at(v.anchor), ch, false),
                        head: buf.pos_at_col(buf.line_at(v.head), ca, false),
                        ..v
                    }
                } else {
                    Visual { anchor: v.head, head: v.anchor, ..v }
                };
                self.want = None;
                self.mode = ModeState::Visual(nv);
                self.show_visual(run);
            }
            Act::VisualInsert { append } => self.visual_insert(run, &v, append, cmd),
            Act::Visual(kind) => {
                if kind == v.kind {
                    self.leave_visual(run, None);
                } else {
                    self.mode = ModeState::Visual(Visual { kind, ..v });
                    self.show_visual(run);
                }
            }
            Act::CommandLine => {
                self.leave_visual(run, None);
                self.open_prompt(run, Prompt::Command, "'<,'>");
            }
            Act::Prompt { forward, .. } => {
                self.open_prompt(
                    run,
                    Prompt::Search { forward, cmd: Cmd { act: Act::Move(super::motion::Motion::LineStart), ..cmd }, visual: true },
                    "",
                );
            }
            Act::Reselect => self.reselect(run),
            Act::Escape => self.leave_visual(run, None),
            Act::Scroll(s) => self.scroll(run, s, cmd.count),
            _ => {}
        }
    }

    fn leave_to_cursor(&mut self, run: &mut Run) {
        let tr = {
            let st = run.state();
            st.select(EditorSelection::single_cursor(cursor(st)))
        };
        self.push(run, tr);
    }

    /// An operator on the selection. `short`: from `x` `D` `C` and the like
    /// (the kind already adjusted).
    #[allow(clippy::too_many_arguments)]
    fn visual_operate(&mut self, run: &mut Run, v: &Visual, op: Op, _short: Option<()>, reg: Option<char>, amount: usize, cmd: Cmd) {
        // Tabs the block's edges cut become spaces first (not for a yank).
        self.begin_change();
        let v = &if matches!(op, Op::Delete | Op::Change | Op::Toggle | Op::Lower | Op::Upper | Op::Rot13) {
            self.split_tabs(run, *v)
        } else {
            *v
        };
        let (r, rep) = {
            let buf = Buf::new(run.state());
            let want = self.want_at(v.head);
            (region(&buf, v, want), self.visual_repeat(&buf, v, cmd))
        };
        self.mark_visual(run, v);
        self.mode = ModeState::Normal;
        self.begin_change();
        self.operate(run, op, r, reg, amount);
        if !matches!(op, Op::Yank | Op::Filter) {
            if let ModeState::Insert(s) = &mut self.mode {
                s.begin = Some(rep);
            } else {
                self.remember(rep);
            }
        }
        if !matches!(self.mode, ModeState::Insert(_)) {
            self.end_change();
        }
        self.end_change();
    }

    fn visual_put(&mut self, run: &mut Run, v: &Visual, cmd: Cmd, keep_register: bool) {
        let Some(register) = self.read(run, cmd.reg) else {
            self.error(format!("E353: Nothing in register {}", cmd.reg.unwrap_or('"')));
            return;
        };
        self.begin_change();
        let v = &self.split_tabs(run, *v);
        let (tr, deleted, rep) = {
            let st = run.state();
            let buf = Buf::new(st);
            let want = self.want_at(v.head);
            let r = region(&buf, v, want);
            let deleted = region_register(&buf, r.span);
            let text = register.text.repeat(cmd.n());
            let (specs, pos): (Vec<ChangeSpec>, usize) = match (r.span, register.kind) {
                (Span::Chars(a, b), RegisterKind::Lines) => {
                    let insert = format!("\n{text}");
                    (vec![ChangeSpec::replace(a, b, insert)], a + 1)
                }
                (Span::Chars(a, b), _) => {
                    let pos =
                        if text.contains('\n') || text.is_empty() { a } else { a + crate::text::cluster_break(&text, text.len(), false) };
                    (vec![ChangeSpec::replace(a, b, text.clone())], pos)
                }
                (Span::Lines(f, l), kind) => {
                    let (from, to) = (buf.line(f).from, buf.line(l).to);
                    let body =
                        if kind == RegisterKind::Lines { text.strip_suffix('\n').unwrap_or(&text).to_string() } else { text.clone() };
                    let indent = body.len() - body.trim_start_matches([' ', '\t']).len();
                    (vec![ChangeSpec::replace(from, to, body)], from + indent)
                }
                (Span::Block { first, last, left, right, to_end }, kind) => {
                    let single = kind == RegisterKind::Chars && !text.contains('\n');
                    let mut specs = vec![];
                    for (i, n) in (first..=last).enumerate() {
                        if let Some((s, e)) = block_cols(&buf, buf.line(n), left, right, to_end) {
                            let insert = if single || i == 0 { text.trim_end_matches('\n').to_string() } else { String::new() };
                            specs.push(ChangeSpec::replace(s, e, insert));
                        }
                    }
                    (specs, r.start)
                }
            };
            let tr = st.update(specs).with_cursor(pos).user_event("input.paste");
            (tr, deleted, self.visual_repeat(&buf, v, cmd.clone()))
        };
        self.mark_visual(run, v);
        self.mode = ModeState::Normal;
        self.begin_change();
        self.push(run, tr);
        self.end_change();
        self.end_change();
        if !keep_register {
            self.store(run, None, deleted, true);
        }
        self.remember(rep);
        // On a grapheme.
        let fix = {
            let st = run.state();
            let pos = cursor(st);
            (pos != st.selection().main().head()).then(|| st.select(EditorSelection::single_cursor(pos)))
        };
        if let Some(fix) = fix {
            self.push(run, fix);
        }
    }

    /// `I` and `A`: block insert and append as several cursors; in the
    /// other visual modes, insert before or after the selection.
    fn visual_insert(&mut self, run: &mut Run, v: &Visual, append: bool, cmd: Cmd) {
        self.begin_change();
        let v = &self.split_tabs(run, *v);
        let (tr, block, rep) = {
            let st = run.state();
            let buf = Buf::new(st);
            let want = self.want_at(v.head);
            let rep = self.visual_repeat(&buf, v, cmd);
            let (lo, hi) = (v.anchor.min(v.head), v.anchor.max(v.head));
            match v.kind {
                VKind::Block => {
                    let (first, last, left, right, to_end) = block_bounds(&buf, v, want);
                    let mut specs = vec![];
                    let mut cursors = vec![];
                    let mut shift = 0;
                    for n in first..=last {
                        let line = buf.line(n);
                        let width = buf.col(line.to);
                        if append {
                            if to_end {
                                cursors.push(line.to + shift);
                            } else if width > right {
                                cursors.push(buf.pos_at_col(line, right + 1, true) + shift);
                            } else {
                                let pad = " ".repeat(right + 1 - width);
                                specs.push(ChangeSpec::insert(line.to, pad.clone()));
                                shift += pad.len();
                                cursors.push(line.to + shift);
                            }
                        } else if width > left {
                            cursors.push(buf.pos_at_col(line, left, true) + shift);
                        }
                    }
                    if cursors.is_empty() {
                        cursors.push(buf.pos_at_col(buf.line(first), left, true));
                    }
                    let sel = EditorSelection::create(cursors.into_iter().map(|c| EditorSelection::cursor(c, 0)).collect(), 0);
                    (st.update(specs).with_selection(sel), true, rep)
                }
                VKind::Char => {
                    let pos = if append { incl_end(&buf, hi) } else { lo };
                    (st.select(EditorSelection::single_cursor(pos)), false, rep)
                }
                VKind::Line => {
                    let pos = if append { buf.line_at(hi).to } else { buf.first_non_blank(buf.line_at(lo)) };
                    (st.select(EditorSelection::single_cursor(pos)), false, rep)
                }
            }
        };
        self.mark_visual(run, v);
        self.mode = ModeState::Normal;
        self.begin_change();
        self.push(run, tr.user_event("input"));
        let at = if append { InsertAt::After } else { InsertAt::Before };
        self.open_session(run, at, 1, Some(rep), false, block);
        self.end_change();
    }
}
