//! The `:` command line: a small parser for the commands the editor
//! supports. Anything else returns an error naming what is supported.

use std::collections::BTreeSet;

use crate::change::{ChangeSet, ChangeSpec};
use crate::selection::EditorSelection;

use super::buf::Buf;
use super::exec::{Region, Span, cursor};
use super::key::{Key, parse_keys};
use super::parse::Op;
use super::search::Found;
use super::{HostOption, HostRequest, Message, ModeState, OptionValue, Prompt, Run, Scroll, Substitution, Vim};

/// What the error for an unknown command lists.
pub(crate) const SUPPORTED: &str = "Supported: :w :q :q! :wq :x :e[!] [file] :r [file] :r !cmd, :s/pattern/replacement/[gceinI&] and :& :&& , :g/pattern/cmd :g! :v, :normal keys, :m :t :co, :sort [n i u r] [/pattern/], :{range}!cmd and :!cmd, :d :y :j :> :< :p :nu, :{N}, :noh, :u :red, :set wrap number relativenumber ignorecase smartcase joinspaces textwidth=N (no… inv… …! forms); ranges % . $ N 'x '<,'> /pat/ ?pat? \\/ \\? \\& with +N -N, a,b and a;b; see docs/native-editor.md → Vim engine";

/// `:s///c` asking about each match.
#[derive(Clone, Debug)]
pub(crate) struct Confirm {
    /// Every match: from, to, its replacement.
    matches: Vec<(usize, usize, String)>,
    /// The one being asked about.
    index: usize,
    /// The replacement as the prompt shows it.
    shown: String,
    /// Where replacements were made.
    done: Vec<usize>,
}

impl Confirm {
    pub fn map(&mut self, changes: &ChangeSet) {
        for m in self.matches.iter_mut().skip(self.index) {
            m.0 = changes.map_pos(m.0, 1);
            m.1 = changes.map_pos(m.1, -1).max(m.0);
        }
        for p in &mut self.done {
            *p = changes.map_pos(*p, -1);
        }
    }
}

/// A parsed range: the addresses as typed (0 is allowed: `:0r`, `:m0`).
struct Range {
    first: usize,
    last: usize,
    given: bool,
}

impl Vim {
    /// A command line, as typed: `":` and `@:` remember it.
    pub(crate) fn ex(&mut self, run: &mut Run, line: &str) {
        let line = line.trim().trim_start_matches(':').trim_start();
        if line.is_empty() {
            return;
        }
        self.registers.command = Some(line.to_string());
        self.ex_cmd(run, line);
    }

    /// One command (also what `:g` runs on each line).
    pub(crate) fn ex_cmd(&mut self, run: &mut Run, line: &str) {
        let line = line.trim().trim_start_matches(':').trim_start();
        if line.is_empty() {
            return;
        }
        let parsed = {
            let st = run.state();
            let buf = Buf::new(st);
            let cur = buf.line_at(cursor(st)).number;
            self.parse_range(&buf, line, cur)
        };
        let (range, rest) = match parsed {
            Ok(r) => r,
            Err(e) => {
                self.error(e);
                return;
            }
        };
        let rest = rest.trim_start();
        let name_len = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len());
        let (mut name, mut args) = (&rest[..name_len], &rest[name_len..]);
        if name.is_empty() && rest.starts_with("&&") {
            name = "&&";
            args = &rest[2..];
        } else if name.is_empty()
            && let Some(c) = rest.chars().next()
            && matches!(c, '&' | '>' | '<' | '~' | '!' | '#')
        {
            name = &rest[..c.len_utf8()];
            args = &rest[c.len_utf8()..];
        }
        let bang = name != "!" && args.starts_with('!');
        if bang {
            args = &args[1..];
        }
        let raw_args = args;
        let args = args.trim();
        let lines = run.state().doc().lines();
        let cur_line = {
            let st = run.state();
            Buf::new(st).line_at(cursor(st)).number
        };
        let (raw_first, raw_last) = match &range {
            Some(r) => (r.first.min(r.last), r.first.max(r.last)),
            None => (cur_line, cur_line),
        };
        let given = range.as_ref().is_some_and(|r| r.given);
        if raw_last > lines {
            self.error("E16: Invalid range");
            return;
        }
        let (first, last) = (raw_first.max(1), raw_last.max(1));
        let is = |full: &str, min: usize| name.len() >= min && full.starts_with(name);
        if name.is_empty() {
            if given {
                // `:{N}`: go to line N.
                let tr = {
                    let st = run.state();
                    let buf = Buf::new(st);
                    let from = cursor(st);
                    self.set_pcmark(from);
                    let pos = buf.first_non_blank(buf.line(last.clamp(1, lines)));
                    st.select(EditorSelection::single_cursor(pos)).scroll()
                };
                self.push(run, tr);
            }
            return;
        }
        if name == "!" {
            self.shell(run, first, last, given, raw_args.trim());
        } else if is("write", 1) && !name.starts_with("wq") && name != "wa" && name != "wall" {
            run.request(HostRequest::Save);
        } else if is("quit", 1) && name != "qa" {
            run.request(HostRequest::Close { force: bang });
        } else if name == "wq" || is("xit", 1) || is("exit", 3) {
            run.request(HostRequest::Save);
            run.request(HostRequest::Close { force: bang });
        } else if is("edit", 1) {
            run.request(HostRequest::Edit { path: (!args.is_empty()).then(|| args.to_string()), force: bang });
        } else if is("read", 1) {
            let after_line = range.as_ref().map_or(cur_line, |r| r.last);
            if let Some(command) = args.strip_prefix('!') {
                match self.expand_bang(command.trim()) {
                    Ok(command) => run.request(HostRequest::ReadCommand { command, after_line }),
                    Err(e) => self.error(e),
                }
            } else {
                run.request(HostRequest::ReadFile { path: (!args.is_empty()).then(|| args.to_string()), after_line });
            }
        } else if is("substitute", 1) || name == "&" || name == "&&" {
            let keep_flags = name == "&&";
            self.substitute(run, first, last, if name.starts_with('&') { "" } else { args }, keep_flags);
        } else if is("global", 1) || is("vglobal", 1) {
            self.global(run, first, last, given, raw_args.trim_start(), bang || name.starts_with('v'));
        } else if is("normal", 4) {
            self.normal_cmd(run, first, last, given, raw_args.strip_prefix(' ').unwrap_or(raw_args));
        } else if name == "m" || is("move", 2) {
            self.move_lines(run, first, last, args, false);
        } else if name == "t" || is("copy", 2) {
            self.move_lines(run, first, last, args, true);
        } else if is("sort", 3) {
            let (first, last) = if given { (first, last) } else { (1, lines) };
            self.sort(run, first, last, bang, args);
        } else if is("print", 1) || is("number", 2) || name == "#" {
            let numbered = !name.starts_with('p');
            let printed: Vec<String> = {
                let st = run.state();
                (first..=last)
                    .map(|n| if numbered { format!("{n:>3} {}", st.line_text(st.line(n))) } else { st.line_text(st.line(n)).to_string() })
                    .collect()
            };
            if self.global_busy {
                self.printed.extend(printed);
            } else {
                self.info(printed.join("\n"));
            }
        } else if is("nohlsearch", 3) {
            self.highlight = false;
            run.request(HostRequest::Highlight(None));
        } else if is("set", 2) {
            self.set(run, args);
        } else if is("delete", 1) || is("yank", 1) {
            let reg = args.chars().next().filter(|c| super::registers::valid_name(*c));
            let op = if name.starts_with('d') { Op::Delete } else { Op::Yank };
            // `:y` leaves the cursor where it is.
            let start = if op == Op::Yank { cursor(run.state()) } else { run.state().line(first).from };
            let region = Region { span: Span::Lines(first, last), start };
            self.begin_change();
            self.operate(run, op, region, reg, 1);
            self.end_change();
        } else if is("join", 1) {
            self.begin_change();
            self.join(run, first, if last == first { first + 1 } else { last }, !bang);
            self.end_change();
        } else if name == ">" || name == "<" {
            let amount = 1 + args.chars().filter(|c| c.to_string() == name).count();
            let region = Region { span: Span::Lines(first, last), start: run.state().line(first).from };
            self.begin_change();
            self.operate(run, if name == ">" { Op::Indent } else { Op::Outdent }, region, None, amount);
            self.end_change();
        } else if is("undo", 1) || is("redo", 3) {
            let undo = name.starts_with('u');
            let tr = {
                let st = run.state_with_history();
                if undo { crate::history::undo(st) } else { crate::history::redo(st) }
            };
            if let Some(tr) = tr {
                self.push(run, tr);
            }
        } else {
            self.error(format!("E492: Not an editor command: {line}. {SUPPORTED}"));
        }
    }

    /// `%`, `addr`, `addr,addr` and `addr;addr` before the command.
    fn parse_range<'l>(&mut self, buf: &Buf, line: &'l str, cur: usize) -> Result<(Option<Range>, &'l str), String> {
        if let Some(rest) = line.strip_prefix('%') {
            return Ok((Some(Range { first: 1, last: buf.lines(), given: true }), rest));
        }
        let (a, rest) = self.parse_address(buf, line, cur)?;
        let Some(a) = a else { return Ok((None, rest)) };
        let rest_trim = rest.trim_start();
        if let Some(after) = rest_trim.strip_prefix([',', ';']) {
            let base = if rest_trim.starts_with(';') { a.max(1) } else { cur };
            let (b, rest) = self.parse_address(buf, after, base)?;
            return Ok((Some(Range { first: a, last: b.unwrap_or(a), given: true }), rest));
        }
        Ok((Some(Range { first: a, last: a, given: true }), rest))
    }

    /// One address: `.` `$` `N` `'x` `/pat/` `?pat?` `\/` `\?` `\&`, then
    /// `+N` `-N`. 0 is allowed (callers that need a line make it 1).
    fn parse_address<'l>(&mut self, buf: &Buf, s: &'l str, cur: usize) -> Result<(Option<usize>, &'l str), String> {
        let s = s.trim_start();
        let mut rest = s;
        let mut base: Option<i64> = None;
        if let Some(r) = rest.strip_prefix('.') {
            base = Some(cur as i64);
            rest = r;
        } else if let Some(r) = rest.strip_prefix('$') {
            base = Some(buf.lines() as i64);
            rest = r;
        } else if let Some(r) = rest.strip_prefix('\'') {
            let Some(c) = r.chars().next() else { return Err("E20: Mark not set".into()) };
            let key = if c == '\'' || c == '`' { '`' } else { c };
            let Some(&pos) = self.marks.get(&key) else { return Err(format!("E20: Mark not set: {c}")) };
            base = Some(buf.line_at(pos.min(buf.len())).number as i64);
            rest = &r[c.len_utf8()..];
        } else if rest.starts_with(['/', '?']) || rest.starts_with("\\/") || rest.starts_with("\\?") || rest.starts_with("\\&") {
            // Patterns, one after another (`/a//b/`): each searches from the
            // line the one before found.
            let mut line = cur;
            while rest.starts_with(['/', '?']) || rest.starts_with("\\/") || rest.starts_with("\\?") || rest.starts_with("\\&") {
                let (pattern, forward, after) = if let Some(r) = rest.strip_prefix('\\') {
                    let kind = r.chars().next().expect("checked");
                    let pattern = if kind == '&' {
                        self.last_sub.as_ref().map(|s| s.pattern.clone())
                    } else {
                        self.last_search.as_ref().map(|s| s.0.clone())
                    };
                    let Some(pattern) = pattern else { return Err("E35: No previous regular expression".into()) };
                    (pattern, kind != '?', &r[1..])
                } else {
                    let delimiter = rest.chars().next().expect("checked");
                    let body = &rest[1..];
                    let (pattern, end) = until_delimiter(body, delimiter);
                    let pattern = if pattern.is_empty() {
                        self.last_search.as_ref().map(|s| s.0.clone()).ok_or_else(|| "E35: No previous regular expression".to_string())?
                    } else {
                        pattern
                    };
                    (pattern, delimiter == '/', &body[end..])
                };
                line = self.search_line(buf, &pattern, line, forward)?;
                self.last_search = Some((pattern.clone(), forward));
                self.registers.search = Some(pattern);
                rest = after;
            }
            base = Some(line as i64);
        } else {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            if digits > 0 {
                base = Some(rest[..digits].parse::<i64>().map_err(|_| "E16: Invalid range".to_string())?);
                rest = &rest[digits..];
            }
        }
        while let Some(sign) = rest.chars().next().filter(|c| matches!(c, '+' | '-')) {
            let after = &rest[1..];
            let digits = after.bytes().take_while(u8::is_ascii_digit).count();
            let n: i64 = if digits == 0 { 1 } else { after[..digits].parse().map_err(|_| "E16: Invalid range".to_string())? };
            let b = base.unwrap_or(cur as i64);
            base = Some(if sign == '+' { b + n } else { b - n });
            rest = &after[digits..];
        }
        match base {
            None => Ok((None, s)),
            Some(n) if n < 0 || n as usize > buf.lines() => Err("E16: Invalid range".into()),
            Some(n) => Ok((Some(n as usize), rest)),
        }
    }

    /// The next line after `from` (or before it) with a match, wrapping.
    fn search_line(&mut self, buf: &Buf, pattern: &str, from: usize, forward: bool) -> Result<usize, String> {
        let compiled = self.compile(pattern).map_err(|e| format!("E486: {e}"))?;
        let ctx = self.match_ctx(buf);
        let line = buf.line(from.max(1));
        let pos = if forward { line.to } else { line.from };
        let hit =
            super::search::search(&compiled, &ctx, pos, forward, false).ok_or_else(|| format!("E486: Pattern not found: {pattern}"))?;
        Ok(buf.line_at(hit.start).number)
    }

    fn set(&mut self, run: &mut Run, args: &str) {
        for arg in args.split_whitespace() {
            if let Some((name, value)) = arg.split_once('=').or_else(|| arg.split_once(':')) {
                if matches!(name, "tw" | "textwidth") {
                    match value.parse::<usize>() {
                        Ok(n) => self.options.text_width = n,
                        Err(_) => {
                            self.error(format!("E521: Number required after =: {arg}"));
                            return;
                        }
                    }
                    continue;
                }
                self.error(format!("E518: Unknown option: {arg} (only textwidth takes a value). {SUPPORTED}"));
                return;
            }
            if let Some(name) = arg.strip_suffix('?') {
                if matches!(name, "tw" | "textwidth") {
                    self.info(format!("  textwidth={}", self.options.text_width));
                    continue;
                }
                self.error(format!("E518: Unknown option: {arg} (only textwidth? shows a value). {SUPPORTED}"));
                return;
            }
            let (name, value) = if let Some(n) = arg.strip_suffix('!') {
                (n, OptionValue::Toggle)
            } else if let Some(n) = arg.strip_prefix("inv") {
                (n, OptionValue::Toggle)
            } else if let Some(n) = arg.strip_prefix("no") {
                (n, OptionValue::Off)
            } else {
                (arg, OptionValue::On)
            };
            let host = match name {
                "wrap" => Some(HostOption::Wrap),
                "number" | "nu" => Some(HostOption::Number),
                "relativenumber" | "rnu" => Some(HostOption::RelativeNumber),
                _ => None,
            };
            if let Some(option) = host {
                run.request(HostRequest::SetOption(option, value));
                continue;
            }
            let flag = match name {
                "ignorecase" | "ic" => &mut self.options.ignore_case,
                "smartcase" | "scs" => &mut self.options.smart_case,
                "joinspaces" | "js" => &mut self.options.join_spaces,
                _ => {
                    self.error(format!("E518: Unknown option: {name}. {SUPPORTED}"));
                    return;
                }
            };
            *flag = match value {
                OptionValue::On => true,
                OptionValue::Off => false,
                OptionValue::Toggle => !*flag,
            };
            self.pattern_cache = None;
        }
    }

    /// `:s/pattern/replacement/flags` over lines `first..=last`.
    fn substitute(&mut self, run: &mut Run, first: usize, last: usize, args: &str, keep_flags: bool) {
        let (pattern, replacement, flags) = if args.is_empty() || args.starts_with(|c: char| c.is_ascii_alphabetic() || c == '&') {
            let Some(last_sub) = self.last_sub.clone() else {
                self.error("E35: No previous regular expression");
                return;
            };
            let flags = if keep_flags || args.starts_with('&') {
                format!("{}{}", if last_sub.global { "g" } else { "" }, args.trim_start_matches('&'))
            } else {
                args.to_string()
            };
            (last_sub.pattern, last_sub.replacement, flags)
        } else {
            let delimiter = args.chars().next().expect("non-empty");
            if delimiter.is_alphanumeric() || delimiter == '\\' || delimiter == '"' || delimiter == '|' {
                self.error("E146: Regular expressions can't be delimited by letters");
                return;
            }
            let parts = split_delimited(&args[delimiter.len_utf8()..], delimiter);
            let pattern = parts.first().cloned().unwrap_or_default();
            let replacement = parts.get(1).cloned().unwrap_or_default();
            let flags = parts.get(2).cloned().unwrap_or_default();
            let pattern = if pattern.is_empty() {
                match &self.last_search {
                    Some((p, _)) => p.clone(),
                    None => {
                        self.error("E35: No previous regular expression");
                        return;
                    }
                }
            } else {
                pattern
            };
            let replacement =
                if replacement == "~" { self.last_sub.as_ref().map(|s| s.replacement.clone()).unwrap_or_default() } else { replacement };
            (pattern, replacement, flags)
        };
        let flags = flags.trim();
        if let Some(bad) = flags.chars().find(|c| !matches!(c, 'g' | 'c' | 'i' | 'I' | 'e' | 'n' | '&' | ' ')) {
            self.error(format!("E488: Trailing characters: {bad}. {SUPPORTED}"));
            return;
        }
        let confirm = flags.contains('c') && !flags.contains('n');
        if confirm && self.global_busy {
            self.error(format!("E488: the c (confirm) flag can't be used inside :g here. {SUPPORTED}"));
            return;
        }
        let global = flags.contains('g');
        let saved = (self.options.ignore_case, self.options.smart_case);
        if flags.contains('i') {
            self.options.ignore_case = true;
            self.options.smart_case = false;
        } else if flags.contains('I') {
            self.options.ignore_case = false;
        }
        // `~` in the pattern is the previous replacement, so compile first.
        let compiled = self.compile(&pattern);
        (self.options.ignore_case, self.options.smart_case) = saved;
        let compiled = match compiled {
            Ok(c) => c,
            Err(e) => {
                self.error(format!("E486: {e}"));
                return;
            }
        };
        self.last_sub = Some(Substitution { pattern: pattern.clone(), replacement: replacement.clone(), global });
        self.last_search = Some((pattern.clone(), true));
        self.registers.search = Some(pattern.clone());
        let found: Vec<(usize, usize, String, usize)> = {
            let st = run.state();
            let buf = Buf::new(st);
            let ctx = self.match_ctx(&buf);
            let text = buf.text;
            let mut found = vec![];
            // A match may run past its line (`\n`); the lines it took aren't
            // matched again.
            let mut consumed = 0;
            for n in first..=last.min(buf.lines()) {
                let line = buf.line(n);
                let mut at = line.from.max(consumed);
                while at <= line.to {
                    let Some(f) = compiled.find_at(text, at, &ctx) else { break };
                    if f.start > line.to {
                        break;
                    }
                    found.push((f.start, f.end, expand_replacement(&replacement, &f, text), n));
                    consumed = f.end;
                    if !global {
                        break;
                    }
                    at = f.next_from(text);
                }
            }
            found
        };
        let count = found.len();
        let lines_changed = found.iter().map(|f| f.3).collect::<BTreeSet<_>>().len();
        let Some(last_line) = found.last().map(|f| f.3) else {
            if !flags.contains('e') && !self.global_busy {
                self.error(format!("E486: Pattern not found: {pattern}"));
            }
            return;
        };
        if flags.contains('n') {
            self.info(format!(
                "{count} match{} on {lines_changed} line{}",
                if count == 1 { "" } else { "es" },
                if lines_changed == 1 { "" } else { "s" }
            ));
            return;
        }
        if confirm {
            self.begin_change();
            let shown = replacement.clone();
            self.prompt = Some(Prompt::Confirm(Box::new(Confirm {
                matches: found.into_iter().map(|(a, b, r, _)| (a, b, r)).collect(),
                index: 0,
                shown,
                done: vec![],
            })));
            self.confirm_show(run);
            return;
        }
        self.begin_change();
        let tr = {
            let st = run.state();
            let tr = st.update(found.into_iter().map(|(a, b, r, _)| ChangeSpec::replace(a, b, r)));
            let line_start = tr.changes.map_pos(st.line(last_line).from, -1);
            tr.with_cursor(line_start).user_event("input.replace")
        };
        self.push(run, tr);
        // The first non-blank of the last line changed.
        let fix = {
            let st = run.state();
            let buf = Buf::new(st);
            let pos = buf.first_non_blank(buf.line_at(st.selection().main().head()));
            st.select(EditorSelection::single_cursor(pos))
        };
        self.push(run, fix);
        self.end_change();
        if self.global_busy {
            self.global_subs.0 += count;
            self.global_subs.1 += lines_changed;
        } else if lines_changed > 2 {
            self.info(format!("{count} substitution{} on {lines_changed} lines", if count == 1 { "" } else { "s" }));
        }
    }

    /// Asks about the current match of `:s///c`.
    fn confirm_show(&mut self, run: &mut Run) {
        let Some(Prompt::Confirm(c)) = &self.prompt else { return };
        let Some((from, to, _)) = c.matches.get(c.index).cloned() else {
            self.confirm_finish(run);
            return;
        };
        let message = format!("replace with {} (y/n/a/q/l/^E/^Y)?", c.shown);
        let tr = {
            let st = run.state();
            st.select(EditorSelection::single_cursor(Buf::new(st).clamp_normal(from))).scroll()
        };
        self.push(run, tr);
        run.request(HostRequest::ConfirmPrompt { message, from, to });
    }

    fn confirm_replace(&mut self, run: &mut Run) {
        let Some(Prompt::Confirm(c)) = &mut self.prompt else { return };
        let Some((from, to, rep)) = c.matches.get(c.index).cloned() else { return };
        c.done.push(from);
        let tr = run.state().update([ChangeSpec::replace(from, to, rep)]).with_cursor(from).user_event("input.replace");
        self.push(run, tr);
    }

    /// The answer to the confirm prompt.
    pub(crate) fn confirm_key(&mut self, run: &mut Run, key: Key) {
        let next = |vim: &mut Vim| {
            if let Some(Prompt::Confirm(c)) = &mut vim.prompt {
                c.index += 1;
            }
        };
        if key.is_escape() {
            self.confirm_finish(run);
            return;
        }
        if key.is_ctrl('e') || key.is_ctrl('y') {
            run.request(HostRequest::Scroll(Scroll::Lines(if key.is_ctrl('e') { 1 } else { -1 })));
            self.confirm_show(run);
            return;
        }
        match key.plain_char() {
            Some('y') => {
                self.confirm_replace(run);
                next(self);
                self.confirm_show(run);
            }
            Some('n') => {
                next(self);
                self.confirm_show(run);
            }
            Some('l') => {
                self.confirm_replace(run);
                self.confirm_finish(run);
            }
            Some('a') => {
                while let Some(Prompt::Confirm(c)) = &self.prompt
                    && c.index < c.matches.len()
                {
                    self.confirm_replace(run);
                    next(self);
                }
                self.confirm_finish(run);
            }
            Some('q') => self.confirm_finish(run),
            // Anything else asks again (Vim beeps).
            _ => self.confirm_show(run),
        }
    }

    fn confirm_finish(&mut self, run: &mut Run) {
        let Some(Prompt::Confirm(c)) = self.prompt.take() else { return };
        self.end_change();
        let (count, lines) = {
            let st = run.state();
            let len = st.doc().len();
            (c.done.len(), c.done.iter().map(|&p| st.line_at(p.min(len)).number).collect::<BTreeSet<_>>().len())
        };
        let fix = {
            let st = run.state();
            let head = st.selection().main().head();
            let pos = Buf::new(st).clamp_normal(head);
            (pos != head).then(|| st.select(EditorSelection::single_cursor(pos)))
        };
        if let Some(fix) = fix {
            self.push(run, fix);
        }
        if lines > 2 {
            self.info(format!("{count} substitution{} on {lines} lines", if count == 1 { "" } else { "s" }));
        }
    }

    /// `:g/pattern/cmd` (and `:g!`, `:v`): `cmd` on every line that
    /// matches (or doesn't), as one undo step. Lines a command deletes are
    /// skipped.
    fn global(&mut self, run: &mut Run, first: usize, last: usize, given: bool, args: &str, invert: bool) {
        if self.global_busy {
            self.error("E147: Cannot do :global recursive");
            return;
        }
        let Some(delimiter) = args.chars().next() else {
            self.error("E35: No previous regular expression");
            return;
        };
        if delimiter.is_alphanumeric() || matches!(delimiter, '\\' | '"' | '|') {
            self.error("E146: Regular expressions can't be delimited by letters");
            return;
        }
        let body = &args[delimiter.len_utf8()..];
        let (pattern, end) = until_delimiter(body, delimiter);
        let command = body[end..].trim().to_string();
        let pattern = if pattern.is_empty() {
            match &self.last_search {
                Some((p, _)) => p.clone(),
                None => {
                    self.error("E35: No previous regular expression");
                    return;
                }
            }
        } else {
            pattern
        };
        let compiled = match self.compile(&pattern) {
            Ok(c) => c,
            Err(e) => {
                self.error(format!("E486: {e}"));
                return;
            }
        };
        self.last_search = Some((pattern.clone(), true));
        self.registers.search = Some(pattern.clone());
        let marks: Vec<Option<usize>> = {
            let st = run.state();
            let buf = Buf::new(st);
            let ctx = self.match_ctx(&buf);
            let (first, last) = if given { (first, last) } else { (1, buf.lines()) };
            // Each line is tried from its start; a match further on skips
            // the lines before it.
            let mut matched = BTreeSet::new();
            let mut n = first;
            while n <= last {
                let line = buf.line(n);
                let Some(f) = compiled.find_at(buf.text, line.from, &ctx) else { break };
                let at = buf.line_at(f.start).number;
                if f.start <= line.to {
                    matched.insert(n);
                    n += 1;
                } else {
                    n = at.max(n + 1);
                }
            }
            (first..=last).filter(|n| matched.contains(n) != invert).map(|n| Some(buf.line(n).from)).collect()
        };
        if marks.is_empty() {
            self.info(if invert { format!("Pattern found in every line: {pattern}") } else { format!("Pattern not found: {pattern}") });
            return;
        }
        let command = if command.is_empty() { "p".to_string() } else { command };
        let from = cursor(run.state());
        self.set_pcmark(from);
        self.line_marks.push(marks);
        let frame = self.line_marks.len() - 1;
        self.global_busy = true;
        self.global_subs = (0, 0);
        self.printed.clear();
        self.begin_change();
        let mut first_error = None;
        let mut i = 0;
        while let Some(&mark) = self.line_marks[frame].get(i) {
            i += 1;
            let Some(pos) = mark else { continue };
            let tr = {
                let st = run.state();
                let buf = Buf::new(st);
                st.select(EditorSelection::single_cursor(buf.line_at(pos.min(buf.len())).from))
            };
            self.push(run, tr);
            self.ex_cmd(run, &command);
            if let Some(Message::Error(e)) = &self.message {
                first_error.get_or_insert_with(|| e.clone());
                self.message = None;
            }
        }
        self.end_change();
        self.line_marks.truncate(frame);
        self.global_busy = false;
        let fix = {
            let st = run.state();
            let head = st.selection().main().head();
            let pos = Buf::new(st).clamp_normal(head);
            (pos != head || st.selection().ranges().len() > 1).then(|| st.select(EditorSelection::single_cursor(pos)))
        };
        if let Some(fix) = fix {
            self.push(run, fix);
        }
        let printed = std::mem::take(&mut self.printed);
        if !printed.is_empty() {
            self.info(printed.join("\n"));
        }
        let (subs, lines) = self.global_subs;
        if lines > 2 {
            self.info(format!("{subs} substitution{} on {lines} lines", if subs == 1 { "" } else { "s" }));
        }
        if let Some(e) = first_error {
            self.error(e);
        }
    }

    /// `:normal keys`: the keys run in normal mode (on each line of a
    /// range, from its start), as one undo step. They are read as Vim key
    /// notation, as macros store them (`<Esc>`, `<CR>`); text that isn't is
    /// typed as is. An unfinished command ends as if Escape were typed.
    fn normal_cmd(&mut self, run: &mut Run, first: usize, last: usize, given: bool, text: &str) {
        let keys = parse_keys(text).unwrap_or_else(|_| text.chars().map(Key::char).collect());
        if keys.is_empty() {
            return;
        }
        if self.replay_depth >= 20 {
            self.error("E169: Command too recursive");
            return;
        }
        self.begin_change();
        let frame = given.then(|| {
            let st = run.state();
            self.line_marks.push((first..=last).map(|n| Some(st.line(n).from)).collect());
            self.line_marks.len() - 1
        });
        let mut i = 0;
        loop {
            if let Some(frame) = frame {
                let Some(&mark) = self.line_marks[frame].get(i) else { break };
                i += 1;
                let Some(pos) = mark else { continue };
                let tr = {
                    let st = run.state();
                    let buf = Buf::new(st);
                    st.select(EditorSelection::single_cursor(buf.line_at(pos.min(buf.len())).from))
                };
                self.push(run, tr);
            } else if i > 0 {
                break;
            } else {
                i = 1;
            }
            self.replay_depth += 1;
            let replaying = run.replaying;
            run.replaying = true;
            for &key in &keys {
                self.key(run, key);
            }
            self.abort_pending(run);
            run.replaying = replaying;
            self.replay_depth -= 1;
        }
        if let Some(frame) = frame {
            self.line_marks.truncate(frame);
        }
        self.end_change();
    }

    /// Ends whatever a replayed command left open, as Escape would.
    pub(crate) fn abort_pending(&mut self, run: &mut Run) {
        if matches!(self.prompt, Some(Prompt::Confirm(_))) {
            self.confirm_finish(run);
        }
        self.collect = None;
        self.prompt = None;
        self.pending.clear();
        self.insert_pending = None;
        self.completion = None;
        match self.mode {
            ModeState::Insert(_) => self.leave_insert(run),
            ModeState::Visual(_) => self.leave_visual(run, None),
            ModeState::Normal => {}
        }
        if let Some(mut session) = self.resume.take() {
            // `⌃O` in the replay: back to insert, then out of it.
            session.start = cursor(run.state());
            session.end = session.start;
            self.begin_change();
            self.mode = ModeState::Insert(session);
            self.leave_insert(run);
        }
    }

    /// `:m {address}` and `:t {address}` (`copy`): lines `first..=last`
    /// moved or copied below line `address` (0: above the first).
    fn move_lines(&mut self, run: &mut Run, first: usize, last: usize, args: &str, copy: bool) {
        let dest = {
            let st = run.state();
            let buf = Buf::new(st);
            let cur = buf.line_at(cursor(st)).number;
            match self.parse_address(&buf, args, cur) {
                Ok((Some(d), rest)) if rest.trim().is_empty() => d,
                Ok(_) => {
                    self.error(format!("E14: Invalid address: {args}"));
                    return;
                }
                Err(e) => {
                    self.error(e);
                    return;
                }
            }
        };
        if !copy && dest >= first && dest < last {
            self.error("E134: Cannot move a range of lines into itself");
            return;
        }
        let count = last - first + 1;
        let (tr, new_last) = {
            let st = run.state();
            let buf = Buf::new(st);
            let lines = buf.lines();
            let (from, to) = (buf.line(first).from, buf.line(last).to);
            let body = &buf.text[from..to];
            let insert = if dest == 0 {
                ChangeSpec::insert(0, format!("{body}\n"))
            } else if dest == lines {
                ChangeSpec::insert(buf.len(), format!("\n{body}"))
            } else {
                ChangeSpec::insert(buf.line(dest + 1).from, format!("{body}\n"))
            };
            let mut specs = vec![];
            let new_last = if copy || dest < first { dest + count } else { dest };
            if copy {
                specs.push(insert);
            } else if dest + 1 != first && dest != last {
                specs.push(insert);
                specs.push(if last < lines { ChangeSpec::delete(from, buf.line(last + 1).from) } else { ChangeSpec::delete(from - 1, to) });
            }
            (st.update(specs).user_event(if copy { "input" } else { "move.line" }), new_last)
        };
        self.begin_change();
        self.push(run, tr);
        let sel = {
            let st = run.state();
            let buf = Buf::new(st);
            st.select(EditorSelection::single_cursor(buf.first_non_blank(buf.line(new_last.clamp(1, buf.lines()))))).scroll()
        };
        self.push(run, sel);
        self.end_change();
    }

    /// `:sort [n i u r] [/pattern/]` (`reverse` for `:sort!`).
    fn sort(&mut self, run: &mut Run, first: usize, last: usize, reverse: bool, args: &str) {
        let (mut numeric, mut icase, mut unique, mut by_match) = (false, false, false, false);
        let mut pattern: Option<String> = None;
        let mut rest = args;
        while let Some(c) = rest.chars().next() {
            rest = &rest[c.len_utf8()..];
            match c {
                ' ' | '\t' => {}
                'n' => numeric = true,
                'i' => icase = true,
                'u' => unique = true,
                'r' => by_match = true,
                c if c.is_ascii_alphabetic() => {
                    self.error(format!("E474: Invalid argument: the {c} sort flag is not supported (supported: n i u r and /pattern/; see docs/native-editor.md → Vim engine)"));
                    return;
                }
                '"' | '\\' | '|' => {
                    self.error(format!("E474: Invalid argument: {args}"));
                    return;
                }
                delimiter => {
                    let (p, end) = until_delimiter(rest, delimiter);
                    rest = &rest[end..];
                    pattern = Some(if p.is_empty() {
                        match &self.last_search {
                            Some((p, _)) => p.clone(),
                            None => {
                                self.error("E35: No previous regular expression");
                                return;
                            }
                        }
                    } else {
                        p
                    });
                }
            }
        }
        let compiled = match pattern.as_deref().map(|p| self.compile(p)).transpose() {
            Ok(c) => c,
            Err(e) => {
                self.error(format!("E486: {e}"));
                return;
            }
        };
        #[derive(PartialEq, Eq, PartialOrd, Ord, Clone)]
        enum SortKey {
            Number(Option<i128>),
            Text(String),
        }
        let tr = {
            let st = run.state();
            let buf = Buf::new(st);
            let ctx = self.match_ctx(&buf);
            let mut matched: Vec<(SortKey, &str)> = vec![];
            let mut unmatched: Vec<&str> = vec![];
            for n in first..=last {
                let line = buf.line(n);
                let text = buf.line_text(line);
                let key = match &compiled {
                    None => Some(text),
                    Some(p) => p
                        .find_at(buf.text, line.from, &ctx)
                        .filter(|f| f.start <= line.to)
                        .map(|f| if by_match { &buf.text[f.start..f.end.min(line.to)] } else { &buf.text[f.end.min(line.to)..line.to] }),
                };
                let Some(key) = key else {
                    unmatched.push(text);
                    continue;
                };
                let key = if numeric {
                    SortKey::Number(first_number(key))
                } else if icase {
                    SortKey::Text(key.to_lowercase())
                } else {
                    SortKey::Text(key.to_string())
                };
                matched.push((key, text));
            }
            // Stable: equal keys keep their order, reversed or not.
            matched.sort_by(|a, b| if reverse { b.0.cmp(&a.0) } else { a.0.cmp(&b.0) });
            if unique {
                matched.dedup_by(|b, a| a.0 == b.0);
            }
            let sorted = matched.into_iter().map(|(_, t)| t);
            let out: Vec<&str> =
                if reverse { sorted.chain(unmatched.into_iter().rev()).collect() } else { unmatched.into_iter().chain(sorted).collect() };
            let (from, to) = (buf.line(first).from, buf.line(last).to);
            st.update([ChangeSpec::replace(from, to, out.join("\n"))]).with_cursor(from).user_event("input")
        };
        self.begin_change();
        self.push(run, tr);
        let sel = {
            let st = run.state();
            let buf = Buf::new(st);
            st.select(EditorSelection::single_cursor(buf.first_non_blank(buf.line(first))))
        };
        self.push(run, sel);
        self.end_change();
    }

    /// `!` in a shell command is the previous command (`\!` a `!`).
    fn expand_bang(&mut self, command: &str) -> Result<String, String> {
        let mut out = String::new();
        let mut chars = command.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' if command.contains("\\!") => match chars.next() {
                    Some('!') => out.push('!'),
                    Some(n) => {
                        out.push('\\');
                        out.push(n);
                    }
                    None => out.push('\\'),
                },
                '!' => out.push_str(self.last_shell.as_deref().ok_or("E34: No previous command")?),
                c => out.push(c),
            }
        }
        if out.trim().is_empty() {
            return Err("E471: Argument required".into());
        }
        self.last_shell = Some(out.clone());
        Ok(out)
    }

    /// `:{range}!cmd` filters the lines through `cmd`; `:!cmd` runs it.
    fn shell(&mut self, run: &mut Run, first: usize, last: usize, given: bool, command: &str) {
        let command = match self.expand_bang(command) {
            Ok(c) => c,
            Err(e) => {
                self.error(e);
                return;
            }
        };
        if given {
            let input = {
                let st = run.state();
                let (from, to) = (st.line(first).from, st.line(last).to);
                format!("{}\n", st.slice(from, to))
            };
            run.request(HostRequest::Filter { command, first_line: first, last_line: last, input });
        } else {
            run.request(HostRequest::Shell { command });
        }
    }

    /// `:r`'s answer: `text` as lines below `after_line`.
    pub(crate) fn insert_lines(&mut self, run: &mut Run, after_line: usize, text: &str) {
        let text = crate::doc::normalize_line_breaks(text).into_owned();
        if text.is_empty() {
            return;
        }
        let body = text.strip_suffix('\n').unwrap_or(&text);
        let (tr, line) = {
            let st = run.state();
            let buf = Buf::new(st);
            let lines = buf.lines();
            let after = after_line.min(lines);
            let spec = if after == 0 {
                ChangeSpec::insert(0, format!("{body}\n"))
            } else if after == lines {
                ChangeSpec::insert(buf.len(), format!("\n{body}"))
            } else {
                ChangeSpec::insert(buf.line(after + 1).from, format!("{body}\n"))
            };
            (st.update([spec]).user_event("input"), after + 1)
        };
        self.begin_change();
        self.push(run, tr);
        let sel = {
            let st = run.state();
            let buf = Buf::new(st);
            st.select(EditorSelection::single_cursor(buf.first_non_blank(buf.line(line)))).scroll()
        };
        self.push(run, sel);
        self.end_change();
    }

    /// A filter's answer: lines `first..=last` become `output` (deleted
    /// when it is empty).
    pub(crate) fn replace_lines(&mut self, run: &mut Run, first: usize, last: usize, output: &str) {
        let output = crate::doc::normalize_line_breaks(output).into_owned();
        let body = output.strip_suffix('\n').unwrap_or(&output);
        let (tr, count) = {
            let st = run.state();
            let buf = Buf::new(st);
            let lines = buf.lines();
            let (first, last) = (first.clamp(1, lines), last.clamp(1, lines));
            let (first, last) = (first.min(last), first.max(last));
            let (from, to) = (buf.line(first).from, buf.line(last).to);
            let spec = if !output.is_empty() {
                ChangeSpec::replace(from, to, body.to_string())
            } else if last < lines {
                ChangeSpec::delete(from, buf.line(last + 1).from)
            } else if first > 1 {
                ChangeSpec::delete(buf.line(first - 1).to, to)
            } else {
                ChangeSpec::delete(0, buf.len())
            };
            (st.update([spec]).user_event("input"), last - first + 1)
        };
        self.begin_change();
        self.push(run, tr);
        let sel = {
            let st = run.state();
            let buf = Buf::new(st);
            st.select(EditorSelection::single_cursor(buf.first_non_blank(buf.line(first.clamp(1, buf.lines())))))
        };
        self.push(run, sel);
        self.end_change();
        if count > 2 {
            self.info(format!("{count} lines filtered"));
        }
    }
}

/// The first decimal number in `s` (with a `-` before it), for `:sort n`.
fn first_number(s: &str) -> Option<i128> {
    let start = s.find(|c: char| c.is_ascii_digit())?;
    let digits = s[start..].bytes().take_while(u8::is_ascii_digit).count();
    let value: i128 = s[start..start + digits].parse().ok()?;
    Some(if s[..start].ends_with('-') { -value } else { value })
}

/// The text up to an unescaped `delimiter` (an escaped one loses its
/// backslash), and where the rest starts in `s`.
fn until_delimiter(s: &str, delimiter: char) -> (String, usize) {
    let mut out = String::new();
    let mut chars = s.char_indices();
    while let Some((i, c)) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some((_, n)) if n == delimiter => out.push(n),
                Some((_, n)) => {
                    out.push('\\');
                    out.push(n);
                }
                None => out.push('\\'),
            }
        } else if c == delimiter {
            return (out, i + c.len_utf8());
        } else {
            out.push(c);
        }
    }
    (out, s.len())
}

/// Splits `s` at unescaped `delimiter`s (an escaped delimiter loses its
/// backslash).
fn split_delimited(s: &str, delimiter: char) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some(n) if n == delimiter => parts.last_mut().expect("one").push(n),
                Some(n) => {
                    let part = parts.last_mut().expect("one");
                    part.push('\\');
                    part.push(n);
                }
                None => parts.last_mut().expect("one").push('\\'),
            }
        } else if c == delimiter && parts.len() < 3 {
            parts.push(String::new());
        } else {
            parts.last_mut().expect("one").push(c);
        }
    }
    parts
}

/// Vim's replacement string: `&` and `\0` the match, `\1`–`\9` groups,
/// `\r` and `\n` a line break, `\t` a tab, `\u` `\l` the next character's
/// case, `\U` `\L` until `\E`, `\&` and `\\` literal.
fn expand_replacement(rep: &str, found: &Found, text: &str) -> String {
    #[derive(Clone, Copy, PartialEq)]
    enum Case {
        None,
        Upper,
        Lower,
    }
    let mut out = String::new();
    let mut one: Case = Case::None;
    let mut all: Case = Case::None;
    let push = |out: &mut String, s: &str, one: &mut Case, all: Case| {
        for c in s.chars() {
            let mode = if *one != Case::None { std::mem::replace(one, Case::None) } else { all };
            match mode {
                Case::Upper => out.extend(c.to_uppercase()),
                Case::Lower => out.extend(c.to_lowercase()),
                Case::None => out.push(c),
            }
        }
    };
    let mut chars = rep.chars();
    while let Some(c) = chars.next() {
        match c {
            '&' => push(&mut out, found.group(text, 0), &mut one, all),
            '\\' => match chars.next() {
                Some(d @ '0'..='9') => push(&mut out, found.group(text, d as usize - '0' as usize), &mut one, all),
                Some('n' | 'r') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('u') => one = Case::Upper,
                Some('l') => one = Case::Lower,
                Some('U') => all = Case::Upper,
                Some('L') => all = Case::Lower,
                Some('E' | 'e') => all = Case::None,
                Some(other) => push(&mut out, &other.to_string(), &mut one, all),
                None => out.push('\\'),
            },
            c => push(&mut out, &c.to_string(), &mut one, all),
        }
    }
    out
}
