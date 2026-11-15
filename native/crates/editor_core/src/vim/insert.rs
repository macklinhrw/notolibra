//! Insert and replace modes. Typing, Enter, Backspace, arrows and the
//! Cocoa ⌃ keys go to the editor's own input handling (so IME, pairing,
//! list continuation and math aids behave as without Vim); the engine
//! takes Escape, Vim's ⌃W ⌃U ⌃H ⌃T ⌃D ⌃O ⌃R ⌃V, completion (⌃X⌃L whole
//! lines, ⌃X⌃N and ⌃X⌃P keywords from the text, then ⌃N ⌃P ⌃L to cycle,
//! ⌃E to cancel and ⌃Y to accept), and in replace mode the typed
//! characters. During replays (macros) it types itself, through
//! [`super::VimHost::type_text`] and [`super::VimHost::editor_command`].

use crate::change::ChangeSpec;
use crate::input::EditorCommand;
use crate::selection::EditorSelection;
use crate::state::RangeChange;

use super::buf::Buf;
use super::exec::{continuation, cursor};
use super::key::{Key, KeyCode};
use super::parse::InsertAt;
use super::{ModeState, Pass, PassTo, RepeatRec, Repeatable, Run, Scroll, Session, Vim};

/// Insert-mode completion in progress.
#[derive(Clone, Debug)]
pub(crate) struct Completion {
    line: bool,
    /// Where the completed text is (mapped through edits).
    pub start: usize,
    pub end: usize,
    original: String,
    pub items: Vec<String>,
    /// 0: the original text; `i`: `items[i - 1]`.
    pub index: usize,
    /// The list runs forward through the text (⌃X⌃N) rather than back.
    forward: bool,
}

impl Completion {
    fn label(&self) -> &'static str {
        if self.line { "-- Whole line completion (^L^N^P)" } else { "-- Keyword Local completion (^N^P)" }
    }
}

impl Vim {
    /// Enters insert (or replace) mode for command `at`, opening a line for
    /// `o` and `O`.
    pub(crate) fn start_insert(&mut self, run: &mut Run, at: InsertAt, count: usize, begin: Option<Repeatable>, replace: bool) {
        let tr = {
            let st = run.state();
            let buf = Buf::new(st);
            let cur = cursor(st);
            let line = buf.line_at(cur);
            let live = st.config().live;
            let cont = |above: bool| {
                let text = buf.line_text(line);
                if live { continuation(text, !above) } else { continuation_indent(text) }
            };
            match at {
                InsertAt::Below => {
                    let c = cont(false);
                    let pos = line.to + 1 + c.len();
                    st.update([ChangeSpec::insert(line.to, format!("\n{c}"))]).with_cursor(pos).user_event("input")
                }
                InsertAt::Above => {
                    let c = cont(true);
                    let pos = line.from + c.len();
                    st.update([ChangeSpec::insert(line.from, format!("{c}\n"))]).with_cursor(pos).user_event("input")
                }
                _ => {
                    let pos = match at {
                        InsertAt::Before => cur,
                        InsertAt::After => {
                            if line.is_empty() {
                                cur
                            } else {
                                buf.next(cur).min(line.to)
                            }
                        }
                        InsertAt::LineStart => buf.first_non_blank(line),
                        InsertAt::Column0 => line.from,
                        InsertAt::LineEnd => line.to,
                        _ => self.marks.get(&'^').map_or(cur, |&p| buf.floor(p.min(buf.len()))),
                    };
                    st.select(EditorSelection::single_cursor(pos))
                }
            }
        };
        self.push(run, tr);
        self.open_session(run, at, count, begin, replace, false);
    }

    /// Insert mode from here on (the selection is already where typing goes).
    pub(crate) fn open_session(
        &mut self,
        run: &mut Run,
        at: InsertAt,
        count: usize,
        begin: Option<Repeatable>,
        replace: bool,
        block: bool,
    ) {
        let head = run.state().selection().main().head();
        self.want = None;
        self.mode = ModeState::Insert(Session {
            begin,
            at,
            count: count.max(1),
            start: head,
            end: head,
            replace,
            replaced: vec![],
            block,
            backspaced: 0,
        });
    }

    pub(crate) fn insert_key(&mut self, run: &mut Run, key: Key) {
        let ModeState::Insert(session) = &self.mode else { return };
        let replace = session.replace;
        if self.completion.is_some() {
            if key.is_ctrl('n') || key.is_ctrl('p') || key.is_ctrl('l') {
                self.completion_step(run, key.is_ctrl('n'));
                return;
            }
            if key.is_ctrl('e') {
                self.completion_cancel(run);
                return;
            }
            self.completion = None;
            if key.is_ctrl('y') {
                return;
            }
            // Any other key accepts the completion and does what it does.
        }
        if self.insert_pending.is_some_and(|k| k.is_ctrl('x')) {
            self.insert_pending = None;
            if key.is_ctrl('l') || key.is_ctrl('n') || key.is_ctrl('p') {
                self.completion_start(run, key.is_ctrl('l'), key.is_ctrl('n'));
                return;
            }
            if key.is_ctrl('e') || key.is_ctrl('y') {
                run.request(super::HostRequest::Scroll(Scroll::Lines(if key.is_ctrl('e') { 1 } else { -1 })));
                return;
            }
            // ⌃X then another key: that key, as usual.
        }
        if let Some(prefix) = self.insert_pending.take() {
            if prefix.is_ctrl('r') {
                // `⌃R ⌃W` and the other ⌃ forms name no register here.
                let name = key.plain_char();
                if let Some(name) = name
                    && let Some(reg) = self.read(run, Some(name))
                {
                    self.insert_literal(run, &reg.text);
                }
            } else if let Some(text) = key.typed_text() {
                if replace { self.overwrite(run, &text) } else { self.insert_literal(run, &text) }
            }
            return;
        }
        if key.is_escape() {
            self.leave_insert(run);
            return;
        }
        let editor = |vim: &mut Vim, run: &mut Run, command: Option<EditorCommand>| {
            if run.replaying {
                if let Some(command) = command {
                    let host = run.host;
                    let tr = host.editor_command(run.state(), command);
                    if let Some(tr) = tr {
                        vim.push(run, tr);
                    }
                }
            } else {
                run.pass = Some(Pass { to: PassTo::Editor, keys: vec![key] });
            }
        };
        if key.cmd || key.alt {
            if !run.replaying {
                run.pass = Some(Pass { to: PassTo::Editor, keys: vec![key] });
            }
            return;
        }
        if key.ctrl {
            let KeyCode::Char(c) = key.code else {
                editor(self, run, None);
                return;
            };
            match c {
                'o' => {
                    let ModeState::Insert(session) = std::mem::replace(&mut self.mode, ModeState::Normal) else { return };
                    let head = run.state().selection().main().head();
                    self.resume_pos = Some(head);
                    self.resume = Some(session);
                    self.end_change();
                    // The cursor stays put, even past the line's end.
                }
                'r' | 'v' | 'q' => self.insert_pending = Some(if c == 'r' { Key::ctrl('r') } else { Key::ctrl('v') }),
                'x' => self.insert_pending = Some(Key::ctrl('x')),
                'w' => self.delete_before(run, true),
                'u' => self.delete_before(run, false),
                'h' => {
                    if replace {
                        self.replace_backspace(run);
                    } else {
                        let host = run.host;
                        let tr = host.editor_command(run.state(), EditorCommand::DeleteCharBackward);
                        if let Some(tr) = tr {
                            self.push(run, tr);
                        }
                    }
                }
                't' | 'd' => {
                    let tr = {
                        let st = run.state();
                        if c == 't' { crate::commands::indent_more(st) } else { crate::commands::indent_less(st) }
                    };
                    if let Some(tr) = tr {
                        self.push(run, tr);
                    }
                }
                'a' => editor(self, run, Some(EditorCommand::LineStart { extend: false })),
                'e' => editor(self, run, Some(EditorCommand::LineEnd { extend: false })),
                'f' => editor(self, run, Some(EditorCommand::CharRight { extend: false })),
                'b' => editor(self, run, Some(EditorCommand::CharLeft { extend: false })),
                'n' => editor(self, run, Some(EditorCommand::LineDown { extend: false })),
                'p' => editor(self, run, Some(EditorCommand::LineUp { extend: false })),
                'k' => editor(self, run, Some(EditorCommand::DeleteToLineEnd)),
                'j' | 'm' => editor(self, run, Some(EditorCommand::Enter)),
                _ => {
                    // ⌃W-style app keys can't reach here (⌃W is Vim's in
                    // insert mode); the rest are the editor's.
                    editor(self, run, None);
                }
            }
            return;
        }
        match key.code {
            KeyCode::Char(c) if replace => self.overwrite(run, &c.to_string()),
            KeyCode::Char(c) => {
                if run.replaying {
                    let host = run.host;
                    let tr = host.type_text(run.state(), &c.to_string());
                    if let Some(tr) = tr {
                        self.push(run, tr);
                    }
                } else {
                    run.pass = Some(Pass { to: PassTo::Editor, keys: vec![key] });
                }
            }
            KeyCode::Backspace if replace => self.replace_backspace(run),
            KeyCode::Backspace => editor(self, run, Some(EditorCommand::Backspace)),
            KeyCode::Enter => editor(self, run, Some(if key.shift { EditorCommand::ShiftEnter } else { EditorCommand::Enter })),
            KeyCode::Tab => editor(self, run, Some(if key.shift { EditorCommand::ShiftTab } else { EditorCommand::Tab })),
            KeyCode::Delete => editor(self, run, Some(EditorCommand::Delete)),
            KeyCode::Left => editor(self, run, Some(EditorCommand::CharLeft { extend: key.shift })),
            KeyCode::Right => editor(self, run, Some(EditorCommand::CharRight { extend: key.shift })),
            KeyCode::Up => editor(self, run, Some(EditorCommand::LineUp { extend: key.shift })),
            KeyCode::Down => editor(self, run, Some(EditorCommand::LineDown { extend: key.shift })),
            KeyCode::Home => editor(self, run, Some(EditorCommand::Home { extend: key.shift })),
            KeyCode::End => editor(self, run, Some(EditorCommand::End { extend: key.shift })),
            KeyCode::PageUp => editor(self, run, Some(EditorCommand::PageUp { extend: key.shift })),
            KeyCode::PageDown => editor(self, run, Some(EditorCommand::PageDown { extend: key.shift })),
            _ => editor(self, run, None),
        }
    }

    /// Escape: the count's repeats, `.`'s record, the cursor one left.
    pub(crate) fn leave_insert(&mut self, run: &mut Run) {
        let ModeState::Insert(session) = std::mem::replace(&mut self.mode, ModeState::Normal) else { return };
        self.insert_pending = None;
        let text = {
            let st = run.state();
            let len = st.doc().len();
            st.slice(session.start.min(len), session.end.min(len)).to_string()
        };
        if session.count > 1 && (!text.is_empty() || matches!(session.at, InsertAt::Below | InsertAt::Above)) {
            for _ in 1..session.count {
                match session.at {
                    InsertAt::Below | InsertAt::Above => {
                        let tr = {
                            let st = run.state();
                            let buf = Buf::new(st);
                            let head = st.selection().main().head();
                            let line = buf.line_at(head);
                            if session.at == InsertAt::Below {
                                let insert = format!("\n{text}");
                                st.update([ChangeSpec::insert(line.to, insert.clone())])
                                    .with_cursor(line.to + insert.len())
                                    .user_event("input")
                            } else {
                                let insert = format!("{text}\n");
                                st.update([ChangeSpec::insert(line.from, insert)]).with_cursor(line.from + text.len()).user_event("input")
                            }
                        };
                        self.push(run, tr);
                    }
                    _ => {
                        if session.replace {
                            self.overwrite(run, &text);
                        } else {
                            self.insert_literal(run, &text);
                        }
                    }
                }
            }
        }
        self.registers.inserted = Some(text.clone());
        if let Some(begin) = session.begin.clone()
            && self.replay_depth_dot == 0
        {
            self.repeat = Some(RepeatRec { what: begin, inserted: Some(text), replace: session.replace, backspaced: session.backspaced });
        }
        let tr = {
            let st = run.state();
            let buf = Buf::new(st);
            let head = if session.block { session.start.min(buf.len()) } else { st.selection().main().head() };
            self.marks.insert('^', head);
            self.marks.insert('.', head.saturating_sub(0));
            let line = buf.line_at(head);
            let pos = if head > line.from && !session.block { buf.prev(head).max(line.from) } else { buf.clamp_normal(head) };
            st.select(EditorSelection::single_cursor(pos)).user_event("select")
        };
        self.push(run, tr);
        self.want = None;
        self.end_change();
    }

    /// Text as is, at every cursor (no pairing or list repair).
    pub(crate) fn insert_literal(&mut self, run: &mut Run, text: &str) {
        let tr = run.state().replace_selection(text).user_event("input.type");
        self.push(run, tr);
    }

    /// Replace mode: `text` overwrites graphemes up to the line end, then
    /// extends the line; a line break splits it.
    pub(crate) fn overwrite(&mut self, run: &mut Run, text: &str) {
        let (tr, replaced) = {
            let st = run.state();
            let buf = Buf::new(st);
            let mut p = st.selection().main().head();
            let mut specs = vec![];
            let mut replaced = vec![];
            for g in unicode_segmentation::UnicodeSegmentation::graphemes(text, true) {
                let line = buf.line_at(p);
                if g == "\n" {
                    specs.push(ChangeSpec::insert(p, "\n"));
                } else if p < line.to {
                    let next = buf.next(p).min(line.to);
                    replaced.push(buf.text[p..next].to_string());
                    specs.push(ChangeSpec::replace(p, next, g));
                    p = next;
                } else {
                    replaced.push(String::new());
                    specs.push(ChangeSpec::insert(p, g));
                }
            }
            let tr = st.update(specs);
            let pos = tr.changes.map_pos(p, 1);
            (tr.with_cursor(pos).user_event("input.type"), replaced)
        };
        self.push(run, tr);
        if let ModeState::Insert(s) = &mut self.mode {
            s.replaced.extend(replaced);
        }
    }

    /// Backspace in replace mode: the overwritten grapheme comes back.
    fn replace_backspace(&mut self, run: &mut Run) {
        let original = match &mut self.mode {
            ModeState::Insert(s) => s.replaced.pop(),
            _ => None,
        };
        let tr = {
            let st = run.state();
            let buf = Buf::new(st);
            let head = st.selection().main().head();
            let line = buf.line_at(head);
            if head <= line.from {
                return;
            }
            let prev = buf.prev(head).max(line.from);
            match original {
                Some(orig) => st.update([ChangeSpec::replace(prev, head, orig)]).with_cursor(prev).user_event("delete.backward"),
                None => st.select(EditorSelection::single_cursor(prev)),
            }
        };
        self.push(run, tr);
    }

    /// `⌃W` (`word`) and `⌃U`, at every cursor.
    fn delete_before(&mut self, run: &mut Run, word: bool) {
        let tr = {
            let st = run.state();
            let buf = Buf::new(st);
            st.change_by_range(|state, range| {
                let c = range.head();
                let line = buf.line_at(c);
                let target = if c == line.from {
                    if line.number > 1 { c - 1 } else { c }
                } else if word {
                    let mut p = c;
                    while p > line.from && buf.cls(buf.prev(p), false) == 0 {
                        p = buf.prev(p).max(line.from);
                    }
                    if p > line.from {
                        let class = buf.cls(buf.prev(p), false);
                        while p > line.from && buf.cls(buf.prev(p).max(line.from), false) == class {
                            p = buf.prev(p).max(line.from);
                        }
                    }
                    p
                } else {
                    let fnb = buf.first_non_blank(line);
                    if c > fnb { fnb } else { line.from }
                };
                if target == c {
                    return RangeChange::keep(state, range);
                }
                RangeChange {
                    changes: state.changes([ChangeSpec::delete(target, c)]),
                    range: EditorSelection::cursor(target, 0),
                    effects: vec![],
                }
            })
            .user_event("delete.backward")
        };
        self.push(run, tr);
    }
}

impl Vim {
    /// ⌃X⌃L (`line`), ⌃X⌃N (`forward`) and ⌃X⌃P.
    fn completion_start(&mut self, run: &mut Run, line: bool, forward: bool) {
        let ignore_case = self.options.ignore_case;
        let found = {
            let st = run.state();
            let buf = Buf::new(st);
            let head = st.selection().main().head();
            let cur = buf.line_at(head);
            let fold = |s: &str| if ignore_case { s.to_lowercase() } else { s.to_string() };
            if line {
                // Lines that begin (after their indent) with what is typed
                // before the cursor, nearest above first.
                let start = buf.first_non_blank(cur).min(head);
                let typed = buf.text[start..head].to_string();
                let want = fold(&typed);
                let n = buf.lines();
                let order: Vec<usize> = if forward {
                    (cur.number + 1..=n).chain(1..cur.number).collect()
                } else {
                    (1..cur.number).rev().chain((cur.number + 1..=n).rev()).collect()
                };
                let mut items: Vec<String> = vec![];
                for number in order {
                    let text = buf.line_text(buf.line(number)).trim_start();
                    if !text.trim().is_empty() && fold(text).starts_with(&want) && text != typed && !items.iter().any(|i| i == text) {
                        items.push(text.to_string());
                    }
                }
                (start, head, typed, items)
            } else {
                // Keywords that begin with the one before the cursor,
                // nearest first in the direction asked.
                let mut start = head;
                while start > cur.from && buf.text[..start].chars().next_back().is_some_and(super::buf::is_keyword) {
                    start -= buf.text[..start].chars().next_back().map_or(1, char::len_utf8);
                }
                let typed = buf.text[start..head].to_string();
                let want = fold(&typed);
                let mut words: Vec<(usize, &str)> = vec![];
                let mut at = None;
                for (i, c) in buf.text.char_indices() {
                    match (super::buf::is_keyword(c), at) {
                        (true, None) => at = Some(i),
                        (false, Some(s)) => {
                            words.push((s, &buf.text[s..i]));
                            at = None;
                        }
                        _ => {}
                    }
                }
                if let Some(s) = at {
                    words.push((s, &buf.text[s..]));
                }
                let (before, after): (Vec<_>, Vec<_>) = words.into_iter().filter(|&(s, _)| s != start).partition(|&(s, _)| s < start);
                let ordered: Vec<&str> = if forward {
                    after.iter().chain(before.iter()).map(|w| w.1).collect()
                } else {
                    before.iter().rev().chain(after.iter().rev()).map(|w| w.1).collect()
                };
                let mut items: Vec<String> = vec![];
                for w in ordered {
                    if w.len() > typed.len() && fold(w).starts_with(&want) && !items.iter().any(|i| i == w) {
                        items.push(w.to_string());
                    }
                }
                (start, head, typed, items)
            }
        };
        let (start, end, original, items) = found;
        let completion = Completion { line, start, end, original, items, index: 0, forward };
        if completion.items.is_empty() {
            let label = completion.label();
            self.error(format!("{label} Pattern not found"));
            return;
        }
        self.completion = Some(completion);
        self.completion_step(run, forward);
    }

    /// Cycles: ⌃N goes on in the text, ⌃P (and ⌃L) back, through the
    /// original text as Vim does.
    fn completion_step(&mut self, run: &mut Run, next_key: bool) {
        let Some(c) = &mut self.completion else { return };
        let total = c.items.len() + 1;
        c.index = if next_key == c.forward { (c.index + 1) % total } else { (c.index + total - 1) % total };
        let text = if c.index == 0 { c.original.clone() } else { c.items[c.index - 1].clone() };
        let message = if c.index == 0 {
            format!("{} Back at original", c.label())
        } else {
            format!("{} match {} of {}", c.label(), c.index, c.items.len())
        };
        let (start, end) = (c.start, c.end);
        self.replace_completed(run, start, end, &text);
        self.info(message);
    }

    /// ⌃E: the text as it was typed.
    fn completion_cancel(&mut self, run: &mut Run) {
        let Some(c) = self.completion.take() else { return };
        self.replace_completed(run, c.start, c.end, &c.original);
    }

    fn replace_completed(&mut self, run: &mut Run, start: usize, end: usize, text: &str) {
        let tr = run.state().update([ChangeSpec::replace(start, end, text)]).with_cursor(start + text.len()).user_event("input.complete");
        self.push(run, tr);
        if let Some(c) = &mut self.completion {
            c.start = start;
            c.end = start + text.len();
        }
    }
}

/// `o`/`O` outside the live Markdown editor: the line's indent.
fn continuation_indent(text: &str) -> String {
    text[..text.len() - text.trim_start_matches([' ', '\t']).len()].to_string()
}
