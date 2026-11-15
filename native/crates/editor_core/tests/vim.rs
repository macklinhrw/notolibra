//! The Vim engine, driven as a host editor drives it: keys go to
//! `Vim::handle_key`, every transaction goes through `Vim::apply`, keys
//! passed to the editor are typed through editor_core's input pipeline,
//! and the prompts are answered. Cases are "text with a ‸ cursor, keys,
//! expected text and cursor", after Zed's vim tests, with Vim's own
//! behaviour as the reference. `«…»` marks a selection.
//!
//! The clock moves a second at each reading, so the history's own typing
//! groups never form: an undo step is exactly what the engine made one.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use editor_core::input::{EditorCommand, insert_text, run_command};
use editor_core::selection::EditorSelection;
use editor_core::state::{Config, EditorState};
use editor_core::view::CommandContext;
use editor_core::vim::{
    CursorShape, HistoryKind, HostOption, HostRequest, Key, KeyCode, Message, Mode, OptionValue, PassTo, Register, RegisterKind, ScreenPos,
    Scroll, Vim, VimHost, parse_keys,
};

struct Host {
    visible: Option<(usize, usize)>,
    clipboard: RefCell<Option<String>>,
    /// What `:r` reads.
    files: HashMap<String, String>,
}

/// The shell the tests' host runs: `sort`, `upper`, `rev` (lines) and
/// `echo …`.
fn fake_shell(command: &str, input: &str) -> String {
    let lines: Vec<&str> = input.lines().collect();
    match command.split_whitespace().next() {
        Some("sort") => {
            let mut l = lines;
            l.sort();
            l.iter().map(|l| format!("{l}\n")).collect()
        }
        Some("upper") => input.to_uppercase(),
        Some("rev") => lines.iter().rev().map(|l| format!("{l}\n")).collect(),
        Some("echo") => format!("{}\n", command[4..].trim()),
        _ => String::new(),
    }
}

impl VimHost for Host {
    fn visible_lines(&self, _: &EditorState) -> Option<(usize, usize)> {
        self.visible
    }

    fn clipboard(&self) -> Option<String> {
        self.clipboard.borrow().clone()
    }
}

#[derive(Default)]
enum Prompt {
    #[default]
    None,
    Search(String),
    Command(String),
}

struct Ed {
    state: EditorState,
    vim: Vim,
    host: Host,
    requests: Vec<HostRequest>,
    messages: Vec<Message>,
    passed: Vec<(PassTo, String)>,
    prompt: Prompt,
}

fn clock() -> editor_core::Clock {
    let time = Arc::new(AtomicU64::new(1_000_000));
    Arc::new(move || time.fetch_add(1_000, Ordering::SeqCst))
}

/// A document with `‸` cursors (several for several ranges).
fn marked(doc: &str, config: Config) -> EditorState {
    let mut text = String::new();
    let mut cursors = vec![];
    for c in doc.chars() {
        if c == '‸' {
            cursors.push(text.len());
        } else {
            text.push(c);
        }
    }
    if cursors.is_empty() {
        cursors.push(0);
    }
    let selection = EditorSelection::create(cursors.iter().map(|&c| EditorSelection::cursor(c, 0)).collect(), 0);
    EditorState::new(&text, config).with_selection(selection).with_clock(clock())
}

fn plain() -> Config {
    Config { history: true, ..Config::bare() }
}

impl Ed {
    fn new(doc: &str) -> Ed {
        Ed::with(doc, plain())
    }

    fn with(doc: &str, config: Config) -> Ed {
        Ed {
            state: marked(doc, config),
            vim: Vim::default(),
            host: Host { visible: None, clipboard: RefCell::new(None), files: HashMap::new() },
            requests: vec![],
            messages: vec![],
            passed: vec![],
            prompt: Prompt::None,
        }
    }

    fn outcome(&mut self, outcome: editor_core::vim::Outcome) {
        assert_eq!(outcome.mode, self.vim.mode());
        for tr in outcome.transactions {
            self.vim.apply(&mut self.state, tr);
        }
        let mut answers = vec![];
        for request in outcome.requests {
            match &request {
                HostRequest::SetClipboard(text) => *self.host.clipboard.borrow_mut() = Some(text.clone()),
                HostRequest::SearchPrompt { .. } => self.prompt = Prompt::Search(String::new()),
                HostRequest::CommandLine { initial } => self.prompt = Prompt::Command(initial.clone()),
                HostRequest::ReadFile { path, after_line } => {
                    let text = path.as_ref().and_then(|p| self.host.files.get(p)).cloned().unwrap_or_default();
                    answers.push((None, *after_line, text));
                }
                HostRequest::ReadCommand { command, after_line } => answers.push((None, *after_line, fake_shell(command, ""))),
                HostRequest::Filter { command, first_line, last_line, input } => {
                    answers.push((Some(*first_line), *last_line, fake_shell(command, input)))
                }
                _ => {}
            }
            self.requests.push(request);
        }
        if let Some(m) = outcome.message {
            self.messages.push(m);
        }
        if let Some(pass) = outcome.pass {
            self.passed.push((pass.to, editor_core::vim::format_keys(&pass.keys)));
            if pass.to == PassTo::Editor {
                for key in pass.keys {
                    self.editor_key(key);
                }
            }
        }
        // The host's answers to `:r` and filters.
        for (first, last, text) in answers {
            let outcome = match first {
                Some(first) => self.vim.filter_text(&self.state, first, last, &text, &self.host),
                None => self.vim.read_text(&self.state, last, &text, &self.host),
            };
            self.outcome(outcome);
        }
    }

    /// Text typed without a key (IME, dictation), as the host applies it.
    fn type_without_key(&mut self, from: usize, to: usize, text: &str) {
        let tr = self.state.update([editor_core::ChangeSpec::replace(from, to, text)]).with_cursor(from + text.len());
        self.vim.apply(&mut self.state, tr);
    }

    /// What the editor does with a key the engine passed on.
    fn editor_key(&mut self, key: Key) {
        let ctx = CommandContext::default();
        let tr = match key.code {
            _ if key.cmd => None,
            KeyCode::Char(c) if !key.ctrl => insert_text(&self.state, &c.to_string()),
            KeyCode::Char('a') => run_command(&self.state, EditorCommand::LineStart { extend: false }, &ctx),
            KeyCode::Char('e') => run_command(&self.state, EditorCommand::LineEnd { extend: false }, &ctx),
            KeyCode::Char('k') => run_command(&self.state, EditorCommand::DeleteToLineEnd, &ctx),
            KeyCode::Char('f') => run_command(&self.state, EditorCommand::CharRight { extend: false }, &ctx),
            KeyCode::Char('b') => run_command(&self.state, EditorCommand::CharLeft { extend: false }, &ctx),
            KeyCode::Enter => run_command(&self.state, EditorCommand::Enter, &ctx),
            KeyCode::Backspace => run_command(&self.state, EditorCommand::Backspace, &ctx),
            KeyCode::Left => run_command(&self.state, EditorCommand::CharLeft { extend: false }, &ctx),
            KeyCode::Right => run_command(&self.state, EditorCommand::CharRight { extend: false }, &ctx),
            KeyCode::Up => run_command(&self.state, EditorCommand::LineUp { extend: false }, &ctx),
            KeyCode::Down => run_command(&self.state, EditorCommand::LineDown { extend: false }, &ctx),
            KeyCode::Tab => run_command(&self.state, EditorCommand::Tab, &ctx),
            _ => None,
        };
        if let Some(tr) = tr {
            self.vim.apply(&mut self.state, tr);
        }
    }

    fn key(&mut self, key: Key) {
        match &mut self.prompt {
            Prompt::None => {
                let outcome = self.vim.handle_key(&self.state, key, &self.host);
                self.outcome(outcome);
            }
            Prompt::Search(text) | Prompt::Command(text) if !key.is_escape() && key.code != KeyCode::Enter => {
                if key.code == KeyCode::Backspace {
                    text.pop();
                } else if let Some(c) = key.plain_char() {
                    text.push(c);
                }
            }
            _ => {
                let outcome = match std::mem::take(&mut self.prompt) {
                    Prompt::Search(text) if !key.is_escape() => self.vim.submit_search(&self.state, &text, &self.host),
                    Prompt::Command(text) if !key.is_escape() => self.vim.submit_command_line(&self.state, &text, &self.host),
                    _ => self.vim.cancel_prompt(&self.state),
                };
                self.outcome(outcome);
            }
        }
    }

    fn keys(&mut self, notation: &str) -> &mut Ed {
        for key in parse_keys(notation).expect("valid notation") {
            self.key(key);
        }
        self
    }

    fn text(&self) -> &str {
        self.state.text()
    }

    /// The text with the cursor marked: `‸` before the Vim cursor (every
    /// cursor in insert mode), `«…»` around a visual selection's ranges.
    fn show(&self) -> String {
        let text = self.state.text();
        let sel = self.state.selection();
        let mut marks: Vec<(usize, char)> = vec![];
        if self.vim.mode().is_visual() {
            for r in sel.ranges() {
                marks.push((r.from, '«'));
                marks.push((r.to, '»'));
            }
        } else if self.vim.mode().is_insert() {
            for r in sel.ranges() {
                marks.push((r.head(), '‸'));
            }
        } else {
            assert_eq!(sel.ranges().len(), 1, "one cursor in normal mode: {:?}", self.state.selection());
            assert!(sel.main().is_empty(), "an empty selection in normal mode");
            marks.push((self.vim.cursor(&self.state), '‸'));
        }
        marks.sort_by_key(|&(p, c)| (p, c == '«'));
        let mut out = String::new();
        let mut last = 0;
        for (p, c) in marks {
            out.push_str(&text[last..p]);
            out.push(c);
            last = p;
        }
        out.push_str(&text[last..]);
        out
    }

    fn undo_steps(&self) -> usize {
        self.state.history().undo_depth()
    }
}

/// Runs "start, keys, expected" cases.
fn check(cases: &[(&str, &str, &str)]) {
    let mut failures = vec![];
    for &(start, keys, expected) in cases {
        let mut ed = Ed::new(start);
        ed.keys(keys);
        let got = ed.show();
        if got != expected {
            failures.push(format!("{start:?} + {keys:?}\n   expected {expected:?}\n        got {got:?} ({:?})", ed.vim.mode()));
        }
    }
    assert!(failures.is_empty(), "{} case(s) failed:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn motions() {
    check(&[
        ("‸hello world", "w", "hello ‸world"),
        ("hello ‸world", "b", "‸hello world"),
        ("‸hello world", "e", "hell‸o world"),
        ("hello ‸world", "ge", "hell‸o world"),
        ("‸foo.bar baz", "w", "foo‸.bar baz"),
        ("‸foo.bar baz", "W", "foo.bar ‸baz"),
        ("‸foo.bar baz", "2w", "foo.‸bar baz"),
        ("foo.bar ‸baz", "B", "‸foo.bar baz"),
        ("‸foo.bar baz", "E", "foo.ba‸r baz"),
        ("foo.bar ‸baz", "gE", "foo.ba‸r baz"),
        ("foo bar\n\n‸baz", "b", "foo bar\n‸\nbaz"),
        ("‸\n\nx", "w", "\n‸\nx"),
        ("foo ba‸r", "w", "foo ba‸r"),
        ("‸foo bar", "$", "foo ba‸r"),
        ("foo b‸ar", "0", "‸foo bar"),
        ("  f‸oo", "^", "  ‸foo"),
        ("  foo  ‸x", "g_", "  foo  ‸x"),
        ("‸  foo  \nx", "g_", "  fo‸o  \nx"),
        ("‸abcdef", "4|", "abc‸def"),
        ("abc‸d\nx\nabcdef", "jj", "abcd\nx\nabc‸def"),
        ("abcdef\nx\n‸abc", "$kk", "abcde‸f\nx\nabc"),
        ("‸a\nb\nc", "G", "a\nb\n‸c"),
        ("a\nb\n‸c", "gg", "‸a\nb\nc"),
        ("a\nb\n‸c", "2G", "a\n‸b\nc"),
        ("‸a\n  b\nc", "2gg", "a\n  ‸b\nc"),
        ("‸a\n  b\nc", "+", "a\n  ‸b\nc"),
        ("a\n  b\n‸c", "-", "a\n  ‸b\nc"),
        ("‸a\n  b\nc", "<CR>", "a\n  ‸b\nc"),
        ("‸a\n  b\nc", "2_", "a\n  ‸b\nc"),
        ("‸a\nb", "3j", "a\n‸b"),
        ("‸a\nb", "k", "‸a\nb"),
        ("a\n‸\nb", "j", "a\n\n‸b"),
        ("a\n‸\nb", "l", "a\n‸\nb"),
        ("‸a b c d e", "3w", "a b c ‸d e"),
        ("‸abcdef", "3l", "abc‸def"),
        ("abc‸def", "2h", "a‸bcdef"),
        ("‸ab", "10l", "a‸b"),
        ("‸a\nb\nc\nd\ne\nf\ng\nh\ni\nj", "50%", "a\nb\nc\nd\n‸e\nf\ng\nh\ni\nj"),
        // Finds.
        ("‸a,b,c", "f,", "a‸,b,c"),
        ("‸a,b,c", "2f,", "a,b‸,c"),
        ("‸a,b,c", "t,", "‸a,b,c"),
        ("‸a,b,c", "t,;", "a,‸b,c"),
        ("a,b,‸c", "F,", "a,b‸,c"),
        ("a,b,‸c", "T,", "a,b,‸c"),
        ("‸a,b,c,d", "f,;", "a,b‸,c,d"),
        ("‸a,b,c,d", "f,;,", "a‸,b,c,d"),
        ("‸a,b", "fz", "‸a,b"),
        // Brackets, paragraphs, sentences.
        ("‸(a [b] c)", "%", "(a [b] c‸)"),
        ("(a [b] ‸c)", "%", "‸(a [b] c)"),
        ("x ‸y (z)", "%", "x y (z‸)"),
        ("(a [‸b] c)", "%", "(a ‸[b] c)"),
        ("‸a\nb\n\nc\n\nd", "}", "a\nb\n‸\nc\n\nd"),
        ("‸a\nb\n\nc\n\nd", "2}", "a\nb\n\nc\n‸\nd"),
        ("‸a\nb\n\nc\n\nd", "3}", "a\nb\n\nc\n\n‸d"),
        ("a\n\nb\n‸c", "{", "a\n‸\nb\nc"),
        ("a\n\nb\n‸c", "2{", "‸a\n\nb\nc"),
        ("‸Hello there. How are you? Fine.", ")", "Hello there. ‸How are you? Fine."),
        ("‸Hello there. How are you? Fine.", "2)", "Hello there. How are you? ‸Fine."),
        ("Hello there. How ‸are you?", "(", "Hello there. ‸How are you?"),
        ("Hello there. ‸How are you?", "(", "‸Hello there. How are you?"),
        // Search.
        ("‸foo bar foo baz", "/foo<CR>", "foo bar ‸foo baz"),
        ("‸foo bar foo baz", "/foo<CR>n", "‸foo bar foo baz"),
        ("‸foo bar foo baz", "/foo<CR>N", "‸foo bar foo baz"),
        ("foo bar ‸foo", "?bar<CR>", "foo ‸bar foo"),
        ("‸a1 a2 a3", "/a\\d<CR>n", "a1 a2 ‸a3"),
        ("‸Foo foo", "/foo<CR>", "Foo ‸foo"),
        ("‸foo Foo", "/Foo<CR>", "foo ‸Foo"),
        ("‸foo bar foo", "*", "foo bar ‸foo"),
        ("foo bar ‸foo", "#", "‸foo bar foo"),
        ("‸foo foobar foo", "*", "foo foobar ‸foo"),
        ("‸foo foobar foo", "g*", "foo ‸foobar foo"),
        ("‸ab ab ab", "2*", "ab ab ‸ab"),
        ("x ‸ (foo) foo", "*", "x  (foo) ‸foo"),
        // Marks.
        ("a‸bc\ndef", "majl`a", "a‸bc\ndef"),
        ("a‸bc\n  def", "jmak'a", "abc\n  ‸def"),
        ("‸a\nb\nc", "G''", "‸a\nb\nc"),
        ("‸a\nb\nc", "G``", "‸a\nb\nc"),
        // Display lines fall back to logical lines without a layout.
        ("‸ab\ncd", "lgj", "ab\nc‸d"),
        ("ab\n‸cd", "gk", "‸ab\ncd"),
        // UTF-8.
        ("‸héllo wörld", "w", "héllo ‸wörld"),
        ("‸héllo", "$", "héll‸o"),
        ("‸日本語 テキスト", "w", "日本語 ‸テキスト"),
        ("‸日本語テキスト", "w", "日本語‸テキスト"),
        ("‸a😀b", "l", "a‸😀b"),
        ("‸a😀b", "ll", "a😀‸b"),
        ("‸👍🏽x", "l", "👍🏽‸x"),
        ("a😀‸b", "h", "a‸😀b"),
        ("‸é\nabc", "$j", "é\nab‸c"),
        ("‸日本\nabcdef", "lj", "日本\na‸bcdef"),
        ("‸a\tb\nabcdefgh", "lj", "a\tb\na‸bcdefgh"),
        ("a‸\tb\nabcdefgh", "lj", "a\tb\nabcd‸efgh"),
    ]);
}

#[test]
fn operators() {
    check(&[
        ("‸foo bar baz", "dw", "‸bar baz"),
        ("‸foo bar baz", "d2w", "‸baz"),
        ("‸foo bar baz", "2dw", "‸baz"),
        ("foo ‸bar", "dw", "foo‸ "),
        ("foo ‸bar\nbaz", "dw", "foo‸ \nbaz"),
        ("foo ‸bar  \nbaz", "dw", "foo‸ \nbaz"),
        ("‸\nbar", "dw", "‸bar"),
        ("‸foo bar", "de", "‸ bar"),
        ("‸foo bar", "d$", "‸"),
        ("f‸oo bar", "D", "‸f"),
        ("f‸oo\nbar\nbaz", "2D", "‸f\nbaz"),
        ("foo ‸bar", "db", "‸bar"),
        ("foo ‸bar", "d0", "‸bar"),
        ("  foo ‸bar", "d^", "  ‸bar"),
        ("‸a,b,c", "dt,", "‸,b,c"),
        ("‸a,b,c", "df,", "‸b,c"),
        ("‸a,b,c", "d2f,", "‸c"),
        ("a,b,‸c", "dF,", "a,b‸c"),
        ("‸(a) b", "d%", "‸ b"),
        ("‸a\nb\nc", "dd", "‸b\nc"),
        ("a\n‸b\nc", "dd", "a\n‸c"),
        ("a\nb\n‸c", "dd", "a\n‸b"),
        ("‸a", "dd", "‸"),
        ("‸a\nb\nc", "2dd", "‸c"),
        ("‸a\nb\nc", "5dd", "‸"),
        ("‸a\n  b\nc", "dj", "‸c"),
        ("a\n  b\n‸c", "dk", "‸a"),
        ("‸foo\nbar", "dG", "‸"),
        ("foo\n‸bar", "dgg", "‸"),
        ("‸a\nb\n\nc", "d}", "‸\nc"),
        ("x ‸a\nb\n\nc", "d}", "x‸ \n\nc"),
        ("‸abc", "x", "‸bc"),
        ("ab‸c", "x", "a‸b"),
        ("‸abc", "3x", "‸"),
        ("a‸bc", "X", "‸bc"),
        ("‸abc", "X", "‸abc"),
        ("‸", "x", "‸"),
        ("‸日本", "x", "‸本"),
        ("‸😀b", "x", "‸b"),
        ("‸👍🏽b", "x", "‸b"),
        ("‸foo bar", "cwxyz<Esc>", "xy‸z bar"),
        ("foo ‸bar", "cwxyz<Esc>", "foo xy‸z"),
        ("‸foo  bar", "cw<Esc>", "‸  bar"),
        ("‸  bar", "cwx<Esc>", "‸xbar"),
        ("‸a b", "cwx<Esc>", "‸x b"),
        ("‸foo bar baz", "c2wx<Esc>", "‸x baz"),
        ("  ‸foo\nbar", "ccx<Esc>", "  ‸x\nbar"),
        ("  ‸foo\nbar", "Sx<Esc>", "  ‸x\nbar"),
        ("‸a\nb\nc", "cjx<Esc>", "‸x\nc"),
        ("f‸oo bar", "Cx<Esc>", "f‸x"),
        ("‸abc", "sX<Esc>", "‸Xbc"),
        ("‸abc", "2sX<Esc>", "‸Xc"),
        ("‸", "sX<Esc>", "‸X"),
        ("‸foo bar", "ywP", "foo‸ foo bar"),
        ("‸foo bar", "ywwp", "foo bfoo‸ ar"),
        ("‸a\nb", "yyp", "a\n‸a\nb"),
        ("a\n‸b", "yyp", "a\nb\n‸b"),
        ("‸  a\nb", "yyjp", "  a\nb\n  ‸a"),
        ("a\n‸b", "yyP", "a\n‸b\nb"),
        ("‸a", "yy3p", "a\n‸a\na\na"),
        ("‸a", "yl3p", "aaa‸a"),
        ("‸a\nb", "yygp", "a\na\n‸b"),
        ("‸ab", "ylgp", "aa‸b"),
        ("f‸oo bar", "Y$p", "foo baroo ba‸r"),
        ("foo ‸bar", "yb", "‸foo bar"),
        ("a\n‸b", "yk", "‸a\nb"),
        ("‸a\nb", "yj", "‸a\nb"),
        ("‸a\nb", ">>", "  ‸a\nb"),
        ("‸a\nb", ">j", "  ‸a\n  b"),
        ("    ‸a", "<<", "  ‸a"),
        (" ‸a", "<<", "‸a"),
        ("\t‸a", "<<", "  ‸a"),
        ("‸a\n\nb", ">2j", "  ‸a\n\n  b"),
        ("‸a\nb\nc", "2>>", "  ‸a\n  b\nc"),
        ("‸hello world", "g~w", "‸HELLO world"),
        ("‸hello world", "gUiw", "‸HELLO world"),
        ("hello ‸WORLD", "guiw", "hello ‸world"),
        ("he‸llo", "gUU", "HE‸LLO"),
        ("he‸llo", "g~~", "HE‸LLO"),
        ("‸hello", "gUgU", "‸HELLO"),
        ("‸straße x", "gUiw", "‸STRASSE x"),
        ("‸abc", "g??", "‸nop"),
        ("‸abc", "~", "A‸bc"),
        ("‸abc", "5~", "AB‸C"),
        ("‸éa", "~", "É‸a"),
        ("‸a\n  b", "J", "a‸ b"),
        ("‸a\nb\nc", "3J", "a b‸ c"),
        ("‸a \nb", "J", "a‸ b"),
        ("‸a\n)b", "J", "a‸)b"),
        ("‸a\n\nb", "J", "‸a\nb"),
        ("‸a\n  b", "gJ", "a‸  b"),
        ("‸a", "J", "‸a"),
        ("‸abc", "rx", "‸xbc"),
        ("‸abc", "3rx", "xx‸x"),
        ("‸abc", "4rx", "‸abc"),
        ("a‸bc", "r<CR>", "a\n‸c"),
        ("‸日本", "rx", "‸x本"),
        ("‸ab", "r日", "‸日b"),
        ("x ‸9 y", "<C-a>", "x 1‸0 y"),
        ("‸abc 5", "3<C-a>", "abc ‸8"),
        ("x -‸1", "2<C-x>", "x -‸3"),
        ("‸1", "<C-x><C-x>", "-‸1"),
        ("‸no number", "<C-a>", "‸no number"),
    ]);
}

#[test]
fn text_objects() {
    check(&[
        ("foo b‸ar baz", "diw", "foo ‸ baz"),
        ("foo b‸ar baz", "daw", "foo ‸baz"),
        ("foo b‸ar", "daw", "fo‸o"),
        ("foo b‸ar baz", "ciwX<Esc>", "foo ‸X baz"),
        ("foo ‸ bar", "diw", "foo‸bar"),
        ("‸foo.bar", "diW", "‸"),
        ("a ‸foo.bar b", "daW", "a ‸b"),
        ("‸foo bar baz", "d2aw", "‸baz"),
        ("‸foo bar baz", "d3iw", "‸ baz"),
        ("‸日本語 テキスト", "diw", "‸ テキスト"),
        ("say \"h‸i there\" ok", "di\"", "say \"‸\" ok"),
        ("say \"h‸i there\" ok", "da\"", "say ‸ok"),
        ("say \"h‸i\"", "da\"", "sa‸y"),
        ("‸x = 'a'", "ci'b<Esc>", "x = '‸b'"),
        ("\"a\" ‸x \"b\"", "di\"", "\"a\"‸\"b\""),
        ("‸\"a\\\"b\" c", "di\"", "\"‸\" c"),
        ("say `c‸ode`", "di`", "say `‸`"),
        ("f(a, ‸b)", "di(", "f(‸)"),
        ("f(a, ‸b)", "da(", "‸f"),
        ("f(a, ‸b)", "dib", "f(‸)"),
        ("f(a, (‸b))", "2di(", "f(‸)"),
        ("f(a, (‸b))", "di)", "f(a, (‸))"),
        ("[‸x]", "ci]y<Esc>", "[‸y]"),
        ("{\n    fo‸o\n}", "di{", "{\n‸}"),
        ("{\n    fo‸o\n}", "diB", "{\n‸}"),
        ("<a‸b>", "di<", "<‸>"),
        ("x (y) ‸z", "di(", "x (y) ‸z"),
        ("‸(abc)", "di)", "(‸)"),
        ("(ab‸c)", "yi(P", "(ab‸cabc)"),
        ("<div><b>h‸i</b></div>", "dit", "<div><b>‸</b></div>"),
        ("<div><b>h‸i</b></div>", "dat", "<div>‸</div>"),
        ("<div><b>h‸i</b></div>", "d2it", "<div>‸</div>"),
        ("<p>a<br/>‸b</p>", "dit", "<p>‸</p>"),
        ("a\nb‸\n\nc", "dip", "‸\nc"),
        ("a\nb‸\n\nc", "dap", "‸c"),
        ("x\n\na\n‸b", "dap", "‸x"),
        ("‸a\nb\n\nc", "yipP", "‸a\nb\na\nb\n\nc"),
        ("a\n‸\n\nb", "dip", "a\n‸b"),
        ("One. T‸wo three. Four.", "dis", "One. ‸ Four."),
        ("One. T‸wo three. Four.", "das", "One. ‸Four."),
    ]);
}

#[test]
fn visual_modes() {
    check(&[
        ("a‸bc", "vl", "a«bc»"),
        ("ab‸c", "vhh", "«abc»"),
        ("‸abc def", "vlld", "‸ def"),
        ("‸abc def", "vey", "‸abc def"),
        ("abc ‸def", "vby", "‸abc def"),
        ("‸abc\nx", "v$", "«abc\n»x"),
        ("‸ab\ncd", "v$d", "‸cd"),
        ("‸a\nb\nc", "Vjd", "‸c"),
        ("‸a\nb\nc", "Vj>", "  ‸a\n  b\nc"),
        ("‸a", "V3>", "      ‸a"),
        ("a‸b\ncd", "Vj", "«ab\ncd»"),
        ("‸foo bar", "viw", "«foo» bar"),
        ("foo b‸ar baz", "vawd", "foo ‸baz"),
        ("a\n‸b\n\nc", "vipd", "‸\nc"),
        ("f(a‸b)", "vi(d", "f(‸)"),
        ("‸abc", "vlx", "‸c"),
        ("‸abc", "vlU", "‸ABc"),
        ("‸ABC", "Vu", "‸abc"),
        ("‸aBc", "vll~", "‸AbC"),
        ("‸abc", "vlrx", "‸xxc"),
        ("‸a\nb\nc", "VjjJ", "a b‸ c"),
        ("‸a\nb", "vJ", "a‸ b"),
        ("a‸bc", "vlohd", "‸"),
        ("‸abc def", "vlywgv", "«ab»c def"),
        ("‸abc", "vv", "‸abc"),
        ("‸ab\ncd", "vV", "«ab»\ncd"),
        ("‸ab\ncd", "Vv", "«a»b\ncd"),
        ("a‸bc\nd", "vD", "‸d"),
        ("a‸bc\nd", "vX", "‸d"),
        ("a‸bc\nd", "vCx<Esc>", "‸x\nd"),
        ("a‸bc\nd", "vSx<Esc>", "‸x\nd"),
        ("a‸bc\nd", "vYjp", "abc\nd\n‸abc"),
        ("‸foo bar", "yiwwviwp", "foo fo‸o"),
        ("‸foo bar", "yiwwviwp0viwp", "ba‸r foo"),
        ("‸foo bar", "yiwwviwP0viwP", "fo‸o foo"),
        ("‸a\nb", "yyjVp", "a\n‸a"),
        ("‸ab cd", "yiwwvep", "ab a‸b"),
        ("‸abc abd", "v/bd<CR>d", "‸d"),
        ("‸a\nb\nc", "Vjc<Esc>", "‸\nc"),
        ("‸abc\nabc", "vjl", "«abc\nab»c"),
        // Blocks.
        ("‸abc\ndef\nghi", "<C-v>jl", "«ab»c\n«de»f\nghi"),
        ("‸abc\ndef\nghi", "<C-v>jld", "‸c\nf\nghi"),
        ("‸abc\nd\nghi", "<C-v>jjld", "‸c\n\ni"),
        ("‸abc\ndef", "<C-v>jIX<Esc>", "‸Xabc\nXdef"),
        ("a‸bc\nd\nefg", "<C-v>jjIX<Esc>", "a‸Xbc\nd\neXfg"),
        ("‸ab\nc\nde", "<C-v>jj$AX<Esc>", "ab‸X\ncX\ndeX"),
        ("‸ab\nc\nde", "<C-v>jjlAX<Esc>", "ab‸X\nc X\ndeX"),
        ("‸abc\ndef", "<C-v>jlcX<Esc>", "‸Xc\nXf"),
        ("‸abc\ndef", "<C-v>jlyP", "‸ababc\ndedef"),
        ("‸abc\ndef", "<C-v>jlrx", "‸xxc\nxxf"),
        ("‸abc\ndef", "<C-v>jlU", "‸ABc\nDEf"),
        ("‸abc\ndef", "<C-v>j$d", "‸\n"),
        ("‸abc\ndef", "<C-v>jlO", "«ab»c\n«de»f"),
        ("‸ab\ncd", "<C-v>jIX<Esc>j.", "Xab\n‸XXcd"),
    ]);
}

#[test]
fn insert_and_replace() {
    check(&[
        ("‸abc", "ix<Esc>", "‸xabc"),
        ("‸abc", "ax<Esc>", "a‸xbc"),
        ("  a‸bc", "Ix<Esc>", "  ‸xabc"),
        ("a‸bc", "Ax<Esc>", "abc‸x"),
        ("a‸bc\nd", "ox<Esc>", "abc\n‸x\nd"),
        ("a\n‸b", "Ox<Esc>", "a\n‸x\nb"),
        ("  ‸a", "ox<Esc>", "  a\n  ‸x"),
        ("  ‸a", "Ox<Esc>", "  ‸x\n  a"),
        ("‸a", "3ix<Esc>", "xx‸xa"),
        ("‸a", "3ax<Esc>", "axx‸x"),
        ("‸a", "3ox<Esc>", "a\nx\nx\n‸x"),
        ("‸a", "2Ax<Esc>", "ax‸x"),
        ("  a‸b", "gIx<Esc>", "‸x  ab"),
        ("‸ab\ncd", "Ax<Esc>jgiy<Esc>", "abx‸y\ncd"),
        ("‸a", "i<Esc>", "‸a"),
        ("a‸b", "i<Esc>", "‸ab"),
        ("‸ab", "a<CR>x<Esc>", "a\n‸xb"),
        ("‸ab", "A<BS>x<Esc>", "a‸x"),
        ("‸foo bar", "A<C-w>x<Esc>", "foo ‸x"),
        ("‸foo bar  ", "A<C-w><Esc>", "foo‸ "),
        ("‸foo.bar", "A<C-w><Esc>", "foo‸."),
        ("a\n‸b", "i<C-w><Esc>", "‸ab"),
        ("  ‸foo bar", "A<C-u>x<Esc>", "  ‸x"),
        ("  ‸foo", "I<C-u>x<Esc>", "‸xfoo"),
        ("‸ab", "A<C-h><Esc>", "‸a"),
        ("‸abc", "A<C-o>0x<Esc>", "‸xabc"),
        ("‸ab", "A<C-o>mxy<Esc>", "ab‸y"),
        ("‸abc", "i<C-o>$<C-o>x<Esc>", "a‸b"),
        ("‸foo", "yiwA <C-r>\"<Esc>", "foo fo‸o"),
        ("‸foo", "\"ayiwA <C-r>a<Esc>", "foo fo‸o"),
        ("‸a", "i<C-v><Tab><Esc>", "‸\ta"),
        ("‸a", "i<C-v>x<Esc>", "‸xa"),
        ("‸a", "i<C-t><Esc>", " ‸ a"),
        ("  ‸a", "i<C-d><Esc>", "‸a"),
        ("a‸bc", "i<C-e>x<Esc>", "abc‸x"),
        ("ab‸c", "i<C-a>x<Esc>", "‸xabc"),
        ("‸abc", "a<C-k><Esc>", "‸a"),
        ("a‸bc", "i<C-b><C-b>x<Esc>", "‸xabc"),
        ("‸héllo", "Aö<Esc>", "héllo‸ö"),
        ("‸日本", "a語<Esc>", "日‸語本"),
        // Replace mode.
        ("‸abc", "Rxy<Esc>", "x‸yc"),
        ("‸ab", "Rxyz<Esc>", "xy‸z"),
        ("‸abc", "Rxy<BS><Esc>", "‸xbc"),
        ("‸ab", "Rxyz<BS><BS><Esc>", "‸xb"),
        ("‸日本", "Rab<Esc>", "a‸b"),
        ("‸abcd", "Rxy<Esc>l.", "xyx‸y"),
    ]);
}

#[test]
fn live_editor_open_lines() {
    let cases = [
        ("- ‸item", "onext<Esc>", "- item\n- nex‸t"),
        ("1. ‸one", "otwo<Esc>", "1. one\n2. tw‸o"),
        ("- [x] ‸done", "onew<Esc>", "- [x] done\n- [ ] ne‸w"),
        ("- ‸item", "Oprev<Esc>", "- pre‸v\n- item"),
        ("> ‸quote", "omore<Esc>", "> quote\n> mor‸e"),
        ("‸plain", "onext<Esc>", "plain\nnex‸t"),
    ];
    for (start, keys, expected) in cases {
        let config = Config { auto_pair: false, ..Config::default() };
        let mut ed = Ed::with(start, config);
        ed.keys(keys);
        assert_eq!(ed.show(), expected, "{start:?} + {keys:?}");
    }
}

#[test]
fn dot_repeat() {
    check(&[
        ("‸a b c d", "dw.", "‸c d"),
        ("‸a b c d", "dw2.", "‸d"),
        ("‸foo foo foo", "cwbar<Esc>w.", "bar ba‸r foo"),
        ("‸one two", "ciwX<Esc>w.", "X ‸X"),
        ("‸a\nb\nc", "A;<Esc>j.j.", "a;\nb;\nc‸;"),
        ("‸abc", "x..", "‸"),
        ("‸abcdef", "2x.", "‸ef"),
        ("‸abcdef", "2x3.", "‸f"),
        ("‸abcdefgh", "2x3..", "‸"),
        ("‸abcdefghi", "2x3.2.", "‸hi"),
        ("‸a\nb", "ix<Esc>j.", "xa\n‸xb"),
        ("‸a\nb\nc\nd\ne", "Vjd.", "‸e"),
        ("‸aaaa", "vlx.", "‸"),
        ("‸a", "ox<Esc>.", "a\nx\n‸x"),
        ("‸a", "3ix<Esc>.", "xxxx‸xxa"),
        ("‸a", ">>.", "    ‸a"),
        ("‸abcd", "rxl.", "x‸xcd"),
        ("‸abcd", "~.", "AB‸cd"),
        ("‸a", "ylp.", "aa‸a"),
        ("‸a\nb\nc", "J.", "a b‸ c"),
        ("‸a b c", "d/c<CR>u.", "‸c"),
        ("‸x1 x2", "cwy<Esc>w.", "y ‸y"),
        ("‸ab\nab", "<C-v>jIX<Esc>l.", "X‸Xab\nXXab"),
        ("‸5 5", "<C-a>w.", "6 ‸6"),
        ("‸foo\nbar\nbaz", "jdd.", "‸foo"),
        ("‸ab", "ix<Left>y<Esc>j.", "‸yyxab"),
    ]);
}

#[test]
fn undo_is_one_step_per_change() {
    check(&[
        ("‸abc", "xu", "‸abc"),
        ("‸abc", "xxu", "‸bc"),
        ("‸abc", "xxuu", "‸abc"),
        ("‸abc", "xxuu<C-r>", "‸bc"),
        ("‸abc", "xx2u", "‸abc"),
        ("‸abc", "xx2u2<C-r>", "‸c"),
        ("‸a", "ifoo bar<Esc>u", "‸a"),
        ("‸a", "ifoo<Esc>ibar<Esc>u", "fo‸oa"),
        ("‸foo bar", "cwxyz<Esc>u", "‸foo bar"),
        ("‸a b c", "dw.u", "‸b c"),
        ("‸a\nb", "ox<CR>y<Esc>u", "‸a\nb"),
        ("‸ab", "ix<Left>y<Esc>u", "‸xab"),
        ("a‸bc", "ddu", "a‸bc"),
        ("‸a b", "qqdwq@qu", "‸b"),
        ("‸abc", "u", "‸abc"),
    ]);
    // Counted in undo steps, with a clock that never lets typing group.
    let mut ed = Ed::new("‸a");
    ed.keys("ifoo bar baz<Esc>");
    assert_eq!(ed.undo_steps(), 1, "an insert session");
    ed.keys("cwxyz<Esc>");
    assert_eq!(ed.undo_steps(), 2, "a change and its typing");
    ed.keys("0.");
    assert_eq!(ed.undo_steps(), 3, "a repeat");
    ed.keys("3ix<Esc>");
    assert_eq!(ed.undo_steps(), 4, "a counted insert");
    ed.keys("uuuu");
    assert_eq!(ed.text(), "a");
}

#[test]
fn registers() {
    check(&[
        ("‸foo bar", "\"ayiww\"ap", "foo bfo‸oar"),
        ("‸foo bar", "\"ayiww\"Ayiw\"aP", "foo fooba‸rbar"),
        ("‸foo bar", "yiww\"_dwP", "foofo‸o "),
        ("‸a\nb\nc", "yyjddk\"0p", "a\n‸a\nc"),
        ("‸a\nb\nc", "dddd\"2p", "c\n‸a"),
        ("‸a\nb\nc", "dddd\"1p", "c\n‸b"),
        ("‸ab", "x\"-p", "b‸a"),
        ("‸a\nb", "\"ayy\"Ayy\"ap", "a\n‸a\na\nb"),
        ("‸ab", "\"ayl\"Ayy\"aP", "‸a\nab\nab"),
    ]);
    let mut ed = Ed::new("‸foo bar");
    ed.keys("yiw");
    assert!(ed.requests.contains(&HostRequest::SetClipboard("foo".into())), "the unnamed register is the clipboard");
    *ed.host.clipboard.borrow_mut() = Some("XYZ".into());
    ed.keys("p");
    assert_eq!(ed.show(), "fXY‸Zoo bar", "a clipboard changed elsewhere is put");
    ed.keys("\"+yy");
    assert_eq!(ed.host.clipboard.borrow().as_deref(), Some("fXYZoo bar\n"));
    ed.keys("\"+p");
    assert_eq!(ed.show(), "fXYZoo bar\n‸fXYZoo bar", "a line-wise yank comes back as lines");
    assert_eq!(ed.vim.register('0'), Some(Register { text: "foo".into(), kind: RegisterKind::Chars }));
    assert_eq!(ed.vim.register('.'), None);
    ed.keys("ihi<Esc>");
    assert_eq!(ed.vim.register('.').map(|r| r.text), Some("hi".into()));

    // Without clipboard syncing, the unnamed register stays internal.
    let mut ed = Ed::new("‸foo bar");
    ed.vim.set_options(editor_core::vim::VimOptions { unnamed_clipboard: false, ..Default::default() });
    *ed.host.clipboard.borrow_mut() = Some("XYZ".into());
    ed.keys("yiwP");
    assert_eq!(ed.show(), "fo‸ofoo bar");
    assert!(ed.requests.iter().all(|r| !matches!(r, HostRequest::SetClipboard(_))));
    ed.keys("\"*P");
    assert_eq!(ed.show(), "foXY‸Zofoo bar");
}

#[test]
fn macros() {
    check(&[
        ("‸a\nb\nc", "qaA!<Esc>jq@a@@", "a!\nb!\nc‸!"),
        ("‸1 2 3 4", "qqdwq2@q", "‸4"),
        ("‸x a x b", "qa/x<CR>rYq@a", "‸Y a Y b"),
        ("‸a\na", "qq:s/a/b/<CR>jq@q", "b\n‸b"),
        ("‸a a\na a", ":s/a/b/<CR>j@:", "b a\n‸b a"),
        ("‸ab\ncd", "qwA<CR>x<Esc>jq@w", "ab\nx\ncd\n‸x"),
        ("‸a", "qwqx@w", "‸"),
    ]);
    let mut ed = Ed::new("‸a\nb");
    ed.keys("qaA!<Esc>jq");
    assert_eq!(ed.vim.register('a').map(|r| r.text), Some("A!<Esc>j".into()));
    assert_eq!(ed.vim.recording(), None);
    ed.keys("qb");
    assert_eq!(ed.vim.recording(), Some('b'));
    ed.keys("q");
    // A register set by hand plays as keys.
    let mut ed = Ed::new("‸abc");
    ed.vim.set_register('z', Register::chars("x$x"));
    ed.keys("@z");
    assert_eq!(ed.show(), "‸b");
}

#[test]
fn ex_commands() {
    check(&[
        ("‸foo foo\nfoo", ":s/foo/bar/<CR>", "‸bar foo\nfoo"),
        ("‸foo foo\nfoo", ":s/foo/bar/g<CR>", "‸bar bar\nfoo"),
        ("‸foo foo\nfoo", ":%s/foo/bar/g<CR>", "bar bar\n‸bar"),
        ("‸a\na\na\na", ":2,3s/a/b/<CR>", "a\nb\n‸b\na"),
        ("‸a\na\na\na", ":.,+1s/a/b/<CR>", "b\n‸b\na\na"),
        ("‸a\na\na\na", ":$s/a/b/<CR>", "a\na\na\n‸b"),
        ("‸a\na\na", "majmb:'a,'bs/a/c/<CR>", "c\n‸c\na"),
        ("‸a\na\na", "Vj:s/a/b/<CR>", "b\n‸b\na"),
        ("‸foo bar", ":s/\\(\\w\\+\\) \\(\\w\\+\\)/\\2 \\1/<CR>", "‸bar foo"),
        ("‸foo bar", ":s/\\v(\\w+) (\\w+)/\\2-\\1/<CR>", "‸bar-foo"),
        ("‸ab", ":s/a/[&]/<CR>", "‸[a]b"),
        ("‸foo", ":s/foo/\\u&/<CR>", "‸Foo"),
        ("‸foo bar", ":s/\\w\\+/\\U&/g<CR>", "‸FOO BAR"),
        ("‸FOO bar", ":s/FOO/\\L&x/<CR>", "‸foox bar"),
        ("‸a/b", ":s#/#-#<CR>", "‸a-b"),
        ("‸a.b", ":s/./x/<CR>", "‸x.b"),
        ("‸a.b", ":s/\\./x/<CR>", "‸axb"),
        ("‸Ab ab", ":s/ab/x/g<CR>", "‸x x"),
        ("‸Ab ab", ":s/ab/x/gI<CR>", "‸Ab x"),
        ("‸a a\na a", ":s/a/b/<CR>j&", "b a\n‸b a"),
        ("‸a a\na a", ":s/a/b/g<CR>j:&&<CR>", "b b\n‸b b"),
        ("‸foo", "/o<CR>:s//0/g<CR>", "‸f00"),
        ("‸a\nb\n  c", ":3<CR>", "a\nb\n  ‸c"),
        ("‸a\nb\nc", ":$<CR>", "a\nb\n‸c"),
        ("‸a\nb\nc", ":2d<CR>", "a\n‸c"),
        ("‸a\nb\nc", ":1,2d<CR>", "‸c"),
        ("‸a\nb", ":2y<CR>P", "‸b\na\nb"),
        ("‸a\nb\nc", ":%j<CR>", "a b‸ c"),
        ("‸a\nb", ":%><CR>", "  ‸a\n  b"),
        ("‸a\nb\nc\nd", "2:s/./x/<CR>", "x\n‸x\nc\nd"),
        ("‸abc", "x:u<CR>", "‸abc"),
    ]);
    let run = |doc: &str, keys: &str| {
        let mut ed = Ed::new(doc);
        ed.keys(keys);
        ed
    };
    let ed = run("‸a", ":w<CR>:q<CR>:q!<CR>:wq<CR>:x<CR>");
    assert_eq!(
        ed.requests.iter().filter(|r| !matches!(r, HostRequest::CommandLine { .. })).collect::<Vec<_>>(),
        [
            &HostRequest::Save,
            &HostRequest::Close { force: false },
            &HostRequest::Close { force: true },
            &HostRequest::Save,
            &HostRequest::Close { force: false },
            &HostRequest::Save,
            &HostRequest::Close { force: false }
        ]
    );
    let ed = run("‸a", ":set wrap nonu rnu! invwrap<CR>");
    assert!(ed.requests.contains(&HostRequest::SetOption(HostOption::Wrap, OptionValue::On)));
    assert!(ed.requests.contains(&HostRequest::SetOption(HostOption::Number, OptionValue::Off)));
    assert!(ed.requests.contains(&HostRequest::SetOption(HostOption::RelativeNumber, OptionValue::Toggle)));
    assert!(ed.requests.contains(&HostRequest::SetOption(HostOption::Wrap, OptionValue::Toggle)));
    let ed = run("‸foo Foo", ":set noic<CR>/foo<CR>");
    assert!(ed.messages.iter().any(|m| m.text().contains("search hit BOTTOM")), "{:?}", ed.messages);
    let ed = run("‸a", ":frobnicate<CR>");
    let message = ed.messages.last().expect("an error");
    assert!(
        matches!(message, Message::Error(t) if t.contains("Not an editor command") && t.contains("Supported:") && t.contains("docs/native-editor.md")),
        "{message:?}"
    );
    let ed = run("‸a", ":s/x/y/<CR>");
    assert!(matches!(ed.messages.last(), Some(Message::Error(t)) if t.contains("E486")));
    let ed = run("‸a", ":s/a/b/x<CR>");
    assert!(matches!(ed.messages.last(), Some(Message::Error(t)) if t.contains("Trailing characters")));
    assert_eq!(ed.text(), "a");
    let ed = run("‸a\na\na\na", ":%s/a/b/<CR>");
    assert!(matches!(ed.messages.last(), Some(Message::Info(t)) if t == "4 substitutions on 4 lines"));
    let ed = run("‸a\nb\nc\nd", "3:");
    assert_eq!(ed.requests.last(), Some(&HostRequest::CommandLine { initial: ".,.+2".into() }));
    let mut ed = run("‸foo", "/o<CR>");
    assert!(matches!(ed.requests.last(), Some(HostRequest::Highlight(Some(q))) if q.search == "o"));
    ed.keys(":noh<CR>");
    assert_eq!(ed.requests.last(), Some(&HostRequest::Highlight(None)));
    assert!(ed.vim.search_highlight().is_none());
}

#[test]
fn keys_the_engine_passes_on() {
    let passed = |doc: &str, keys: &str| {
        let mut ed = Ed::new(doc);
        ed.keys(keys);
        ed.passed.clone()
    };
    let app = |k: &str| vec![(PassTo::App, k.to_string())];
    assert_eq!(passed("‸a", " "), app(" "));
    assert_eq!(passed("‸a", "\\"), app("\\"));
    assert_eq!(passed("‸a", "<C-w>"), app("<C-w>"));
    assert_eq!(passed("‸a", "gt"), app("gt"));
    assert_eq!(passed("‸a", "gT"), app("gT"));
    assert_eq!(passed("‸a", "<Esc>"), app("<Esc>"));
    assert_eq!(passed("‸a", "3 "), app("3 "));
    assert_eq!(passed("‸a", "K"), app("K"));
    assert_eq!(passed("‸a", "zc"), app("zc"));
    assert_eq!(passed("‸a", "mA"), vec![], "global marks are a host request now");
    assert_eq!(passed("‸a", "<C-o>"), app("<C-o>"));
    assert_eq!(passed("‸a", "<F5>"), app("<F5>"));
    assert_eq!(passed("‸a", "<D-s>"), vec![(PassTo::Editor, "<D-s>".to_string())]);
    assert_eq!(passed("‸a", "v "), app(" "), "the leader works in visual mode");
    // A pending command is cancelled, not passed on.
    assert_eq!(passed("‸a", "d<Esc>"), vec![]);
    assert_eq!(passed("‸a", "dx"), vec![]);
    assert_eq!(passed("‸a", "v<Esc>"), vec![]);
    // Insert mode hands typing and Cocoa keys to the editor.
    let ed = {
        let mut ed = Ed::new("‸a");
        ed.keys("ib<C-a><D-v><Left><Esc>");
        ed
    };
    assert_eq!(
        ed.passed,
        vec![
            (PassTo::Editor, "b".into()),
            (PassTo::Editor, "<C-a>".into()),
            (PassTo::Editor, "<D-v>".into()),
            (PassTo::Editor, "<Left>".into())
        ]
    );
    // Escape after Escape: the second goes to the app (the pane takes focus).
    let mut ed = Ed::new("‸a");
    ed.keys("i<Esc><Esc>");
    assert_eq!(ed.passed, app("<Esc>"));
}

#[test]
fn mode_pending_and_cursor_shape() {
    let mut vim = Vim::default();
    let state = EditorState::new("abc", plain());
    let host = editor_core::vim::NoHost;
    let o = vim.handle_key(&state, Key::char('"'), &host);
    assert_eq!((o.mode, o.pending.as_str()), (Mode::Normal, "\""));
    vim.handle_key(&state, Key::char('a'), &host);
    vim.handle_key(&state, Key::char('2'), &host);
    let o = vim.handle_key(&state, Key::char('d'), &host);
    assert_eq!((o.mode, o.cursor_shape, o.pending.as_str()), (Mode::OperatorPending, CursorShape::Underline, "\"a2d"));
    assert_eq!(vim.pending_keys().len(), 4);
    let o = vim.handle_key(&state, Key::esc(), &host);
    assert_eq!((o.mode, o.pending.as_str(), o.cursor_shape), (Mode::Normal, "", CursorShape::Block));
    assert!(o.handled());
    let o = vim.handle_key(&state, Key::char('g'), &host);
    assert_eq!(o.pending, "g");
    vim.handle_key(&state, Key::esc(), &host);

    let mut ed = Ed::new("‸abc");
    ed.keys("i");
    assert_eq!((ed.vim.mode(), ed.vim.cursor_shape()), (Mode::Insert, CursorShape::Bar));
    ed.keys("<Esc>R");
    assert_eq!((ed.vim.mode(), ed.vim.cursor_shape()), (Mode::Replace, CursorShape::Underline));
    ed.keys("<Esc>v");
    assert_eq!((ed.vim.mode(), ed.vim.cursor_shape(), ed.vim.mode().label()), (Mode::Visual, CursorShape::Block, "VISUAL"));
    ed.keys("V");
    assert_eq!(ed.vim.mode(), Mode::VisualLine);
    ed.keys("<C-v>");
    assert_eq!(ed.vim.mode(), Mode::VisualBlock);
    ed.keys("<Esc>i<C-o>");
    assert!(ed.vim.in_insert_command());
    assert_eq!(ed.vim.mode(), Mode::Normal);
    ed.keys("<C-r>");
    assert_eq!(ed.vim.mode(), Mode::Insert, "⌃O ran one command (redo)");
    ed.keys("<C-r>");
    assert_eq!(ed.vim.pending_text(), "^R");
}

#[test]
fn screen_motions_and_scrolling() {
    let doc: String = (1..=30).map(|n| format!("line {n}")).collect::<Vec<_>>().join("\n");
    let mut ed = Ed::new(&format!("‸{doc}"));
    ed.host.visible = Some((1, 10));
    ed.keys("L");
    assert_eq!(ed.state.line_at(ed.vim.cursor(&ed.state)).number, 10);
    ed.keys("M");
    assert_eq!(ed.state.line_at(ed.vim.cursor(&ed.state)).number, 5);
    ed.keys("H");
    assert_eq!(ed.state.line_at(ed.vim.cursor(&ed.state)).number, 1);
    ed.keys("3H");
    assert_eq!(ed.state.line_at(ed.vim.cursor(&ed.state)).number, 3);
    ed.keys("2L");
    assert_eq!(ed.state.line_at(ed.vim.cursor(&ed.state)).number, 9);
    ed.keys("gg<C-d>");
    assert_eq!(ed.requests.last(), Some(&HostRequest::Scroll(Scroll::Lines(5))));
    assert_eq!(ed.state.line_at(ed.vim.cursor(&ed.state)).number, 6);
    ed.keys("<C-u>");
    assert_eq!(ed.requests.last(), Some(&HostRequest::Scroll(Scroll::Lines(-5))));
    ed.keys("<C-f>");
    assert_eq!(ed.requests.last(), Some(&HostRequest::Scroll(Scroll::Lines(8))));
    ed.keys("zz");
    assert_eq!(ed.requests.last(), Some(&HostRequest::Scroll(Scroll::Cursor(ScreenPos::Center))));
    ed.keys("zt");
    assert_eq!(ed.requests.last(), Some(&HostRequest::Scroll(Scroll::Cursor(ScreenPos::Top))));
    ed.keys("gg<C-e>");
    assert_eq!(ed.requests.last(), Some(&HostRequest::Scroll(Scroll::Lines(1))));
    assert_eq!(ed.state.line_at(ed.vim.cursor(&ed.state)).number, 2, "⌃E keeps the cursor in view");
    ed.keys("=j");
    assert!(ed.requests.contains(&HostRequest::Format { first_line: 2, last_line: 3 }));
    // Without a viewport, H M L say what they need.
    let mut ed = Ed::new("‸a\nb");
    ed.keys("L");
    assert!(matches!(ed.messages.last(), Some(Message::Error(t)) if t.contains("visible_lines")));
}

#[test]
fn mouse_selection_enters_visual_mode() {
    let mut ed = Ed::new("‸hello world");
    let tr = ed.state.select(EditorSelection::single(0, 5));
    ed.vim.apply(&mut ed.state, tr);
    assert_eq!(ed.vim.mode(), Mode::Visual);
    assert_eq!(ed.show(), "«hello» world");
    ed.keys("d");
    assert_eq!(ed.show(), "‸ world");
    // A click past a line's end puts the normal cursor on its last grapheme.
    let tr = ed.state.select(EditorSelection::single_cursor(6));
    ed.vim.apply(&mut ed.state, tr);
    assert_eq!(ed.show(), " worl‸d");
    // A collaborator's edit before the cursor maps the marks.
    ed.keys("ma");
    let tr = ed.state.update([editor_core::ChangeSpec::insert(0, "XY")]).add_to_history(false);
    ed.vim.apply(&mut ed.state, tr);
    assert_eq!(ed.vim.mark('a'), Some(7));
    ed.keys("0`a");
    assert_eq!(ed.show(), "XY worl‸d");
}

#[test]
fn large_documents_stay_fast() {
    let line = "The quick brown fox jumps over the lazy dog, again and again.\n";
    let doc: String = line.repeat(4_000);
    assert!(doc.len() > 200_000);
    let mut ed = Ed::new(&format!("‸{doc}"));
    let start = std::time::Instant::now();
    for _ in 0..200 {
        ed.keys("wjb");
    }
    for _ in 0..100 {
        ed.keys("dwjx");
    }
    ed.keys("G/quick<CR>nN*");
    let elapsed = start.elapsed();
    assert!(elapsed.as_secs_f64() < 10.0, "took {elapsed:?}");
}

/// Random keys over random multibyte Markdown: nothing panics, selections
/// stay on character boundaries, normal mode keeps one cursor on a
/// grapheme, and undoing everything restores the start.
#[test]
fn fuzz_keys() {
    struct Rng(u64);
    impl Rng {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n.max(1) as u64) as usize
        }
    }
    const PIECES: &[&str] = &[
        "word ",
        "foo.bar ",
        "\n",
        "\n\n",
        "  ",
        "\t",
        "- item ",
        "1. one ",
        "(a [b] {c}) ",
        "\"q\" ",
        "'s' ",
        "<b>t</b> ",
        "日本語",
        "テキスト ",
        "😀",
        "👍🏽",
        "é",
        "e\u{301}",
        "x",
        "End. Next? ",
    ];
    const KEYS: &[&str] = &[
        "h",
        "j",
        "k",
        "l",
        "w",
        "W",
        "b",
        "B",
        "e",
        "E",
        "ge",
        "0",
        "^",
        "$",
        "g_",
        "gg",
        "G",
        "3G",
        "fx",
        "F.",
        "t ",
        "T(",
        ";",
        ",",
        "%",
        "(",
        ")",
        "{",
        "}",
        "*",
        "#",
        "n",
        "N",
        "/o<CR>",
        "?e<CR>",
        "x",
        "X",
        "dw",
        "dd",
        "D",
        "cwab<Esc>",
        "cc<Esc>",
        "C<Esc>",
        "s<Esc>",
        "S<Esc>",
        "yy",
        "yw",
        "p",
        "P",
        "gp",
        "J",
        "gJ",
        "rz",
        "r<CR>",
        "~",
        "g~w",
        "gUiw",
        "guu",
        ">>",
        "<<",
        "diw",
        "daw",
        "di(",
        "da\"",
        "dip",
        "dap",
        "dit",
        "ci{z<Esc>",
        "das",
        "ia<Esc>",
        "aé<Esc>",
        "I日<Esc>",
        "A😀<Esc>",
        "oz<Esc>",
        "O<Esc>",
        "3ix<Esc>",
        "Rab<BS><Esc>",
        "i<C-w><Esc>",
        "i<C-u><Esc>",
        "i<C-o>$<Esc>",
        "i<C-r>\"<Esc>",
        "v",
        "V",
        "<C-v>",
        "<Esc>",
        "vjd",
        "Vjy",
        "<C-v>jlIq<Esc>",
        "<C-v>j$Aq<Esc>",
        "<C-v>jlcq<Esc>",
        "vp",
        "viwU",
        "o",
        "gv",
        "u",
        "<C-r>",
        ".",
        "2.",
        "qaxq",
        "@a",
        "ma",
        "`a",
        "'a",
        "<C-a>",
        "<C-x>",
        ":s/o/0/g<CR>",
        ":%s/a/b/<CR>",
        ":2<CR>",
        ":d<CR>",
        ":noh<CR>",
        "<C-d>",
        "<C-u>",
        "zz",
        "<C-e>",
        "3",
        "\"ay",
        "\"ap",
        "\"_d",
        " ",
        "<C-w>",
        "gt",
        "J",
        "vip>",
        "Vj<",
        "vi(y",
        "ya\"",
        // The follow-ups (November 3, 2026).
        "gqq",
        "gwip",
        "gqap",
        "dvj",
        "dVw",
        "d<C-v>j",
        "dve",
        "U",
        "g;",
        "g,",
        "<C-o>",
        "<C-i>",
        "ia<C-x><C-n><Esc>",
        "o<C-x><C-l><Esc>",
        "i<C-x><C-p><C-p><C-e><Esc>",
        ":g/o/d<CR>",
        ":v/a/normal Ax<CR>",
        ":g/e/s/e/E/g<CR>",
        ":sort<CR>",
        ":sort! n<CR>",
        ":m0<CR>",
        ":m$<CR>",
        ":t.<CR>",
        ":%norm A.<CR>",
        "dil",
        "dal",
        "dah",
        "dih",
        "cioz<Esc>",
        "yao",
        "dao",
        ":s/o/0/gc<CR>",
        "y",
        "n",
        "a",
        "/o/e<CR>",
        "/o/s-1<CR>",
        "/\\zso<CR>",
        "!!sort<CR>",
        ":%!rev<CR>",
        ":r !echo x<CR>",
        "q:",
        "mA",
        "'A",
        "<C-v>jlrq",
        "<C-v>j$d",
        "ix<BS><BS>y<Esc>",
        "\"1p",
        ":/o/,/e/d<CR>",
    ];
    for seed in 1..=400u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let doc: String = (0..rng.below(14) + 1).map(|_| PIECES[rng.below(PIECES.len())]).collect();
        let mut ed = Ed::new(&doc);
        ed.host.visible = Some((1, 5));
        let mut keys = String::new();
        for _ in 0..60 {
            let k = KEYS[rng.below(KEYS.len())];
            keys.push_str(k);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                ed.keys(k);
                let text = ed.state.text();
                for r in ed.state.selection().ranges() {
                    assert!(
                        r.to <= text.len() && text.is_char_boundary(r.from) && text.is_char_boundary(r.to),
                        "selection {r:?} in {text:?}"
                    );
                }
                ed.show()
            }));
            if result.is_err() {
                panic!("seed {seed}: doc {doc:?}, keys {keys:?}");
            }
        }
        // Back to normal mode, then undo everything.
        ed.keys("<Esc><Esc>");
        ed.prompt = Prompt::None;
        for _ in 0..200 {
            ed.keys("u");
        }
        assert_eq!(ed.text(), doc, "seed {seed}: undoing everything restores the start (keys {keys:?})");
    }
}

#[test]
fn live_editor_typing_is_one_undo_step() {
    // The note editor's configuration: pairing, list repair, the history.
    let mut ed = Ed::with("‸- a", Config::default());
    ed.keys("A (b) **c**<Esc>");
    assert_eq!(ed.text(), "- a (b) **c**");
    let steps = ed.undo_steps();
    ed.keys("o");
    let event = ed.state.history().last_event();
    ed.keys("d<CR>e");
    assert_eq!(ed.state.history().last_event(), event, "typing joins the change that opened the line");
    ed.keys("<Esc>");
    assert_eq!(ed.text(), "- a (b) **c**\n- d\n- e");
    assert_eq!(ed.undo_steps(), steps + 1);
    ed.keys("u");
    assert_eq!(ed.show(), "- a (b) **c*‸*");
    ed.keys("u");
    assert_eq!(ed.text(), "- a");
}

#[test]
fn focus_decides_insert() {
    let mut ed = Ed::new("ab‸c");
    ed.vim.enter_insert(&ed.state);
    assert_eq!(ed.vim.mode(), Mode::Insert);
    ed.keys("xy");
    if let Some(tr) = ed.vim.enter_normal(&ed.state) {
        ed.vim.apply(&mut ed.state, tr);
    }
    assert_eq!(ed.show(), "abx‸yc");
    ed.keys("u");
    assert_eq!(ed.text(), "abc", "focus-driven typing is one undo step too");
}

/// A host that replaces the whole text (a chat composer cleared after
/// sending) keeps the engine: its marks from the old text must not reach
/// past the new one's end (they made the next keystroke panic).
#[test]
fn a_replaced_text_keeps_no_positions_past_its_end() {
    let mut ed = Ed::new("‸");
    ed.keys("ihello world<Esc>");
    assert_eq!(ed.text(), "hello world");
    assert!(ed.vim.mark('^').is_some_and(|m| m > 0));
    // The host replaces the text, as `set_text` does, then tells the engine.
    ed.state = marked("‸", plain());
    ed.vim.text_replaced(&ed.state);
    assert!(ed.vim.mark('^').is_none_or(|m| m == 0));
    ed.keys("iagain<Esc>");
    assert_eq!(ed.text(), "again");
    ed.keys("gi!<Esc>");
    assert_eq!(ed.text(), "again!");
}

#[test]
fn markdown_text_objects() {
    check(&[
        // Links: the text inside, or the whole link.
        ("see [the ‸link](http://x.y) now", "dil", "see [‸](http://x.y) now"),
        ("see [the ‸link](http://x.y) now", "dal", "see ‸ now"),
        ("see [the ‸link](http://x.y) now", "cilnew<Esc>", "see [ne‸w](http://x.y) now"),
        ("see [a](ht‸tp://x.y)", "dil", "see [‸](http://x.y)"),
        ("![al‸t](p.png)", "dil", "![‸](p.png)"),
        ("![al‸t](p.png) x", "dal", "‸ x"),
        ("<http‸s://x.y>", "dil", "<‸>"),
        ("a [[No‸te|alias]] b", "dil", "a [[Note|‸]] b"),
        ("a [[No‸te]] b", "dil", "a [[‸]] b"),
        ("a [[No‸te]] b", "dal", "a ‸ b"),
        ("go https://ex‸ample.com/a. ok", "dal", "go ‸. ok"),
        ("‸a [b](c)", "dil", "a [‸](c)"),
        ("[日本‸語](u)", "dil", "[‸](u)"),
        ("[日本‸語](u)", "vil<Esc>", "[日本‸語](u)"),
        ("‸plain", "dil", "‸plain"),
        // Heading sections.
        ("# A\na1\n## B\n‸b1\n\n## C\nc1", "dah", "# A\na1\n‸## C\nc1"),
        ("# A\na1\n## B\n‸b1\n\n## C\nc1", "dih", "# A\na1\n## B\n‸\n## C\nc1"),
        ("# A\na1\n## B\n‸b1\n\n## C\nc1", "2dah", "‸"),
        ("# A\na1\n## B\n‸b1\n\n## C\nc1", "yahP", "# A\na1\n‸## B\nb1\n\n## B\nb1\n\n## C\nc1"),
        ("# A\na1\n## ‸B\nb1", "dah", "# A\n‸a1"),
        ("Title\n=====\ntext\n\nOther\n-----\n‸x", "dah", "Title\n=====\ntext\n‸"),
        // CommonMark: lines above a setext underline are all its heading.
        ("Title\n=====\ntext\nOther\n-----\n‸x", "dah", "Title\n‸====="),
        ("‸before\n# A\na", "dah", "‸before\n# A\na"),
        ("```\n# not a heading\n```\n# A\n‸a", "dah", "```\n# not a heading\n‸```"),
        // Markdown blocks.
        ("para one\nline two\n\n- item ‸one\n- item two", "dao", "para one\nline two\n\n‸- item two"),
        ("- item ‸one\n- item two", "dio", "-‸ \n- item two"),
        ("- [ ] ta‸sk\n- b", "cioX<Esc>", "- [ ] ‸X\n- b"),
        ("- a\n- ‸b\n\nafter", "2dao", "‸after"),
        ("```\ncode ‸a\ncode b\n```", "dio", "```\n‸```"),
        ("x\n\n```\ncode ‸a\n```\n\ny", "dao", "x\n\n‸y"),
        ("# Ti‸tle #", "cioNew<Esc>", "# Ne‸w #"),
        ("‸one\ntwo\n\nthree", "dao", "‸three"),
        ("> quo‸te\n> more\n\nx", "dao", "‸x"),
        ("a\n\n‸\nb", "dao", "a\n\n‸\nb"),
    ]);
}

#[test]
fn sentences_follow_current_sent() {
    check(&[
        ("Hello there.  How ‸are you?  Fine.", "das", "Hello there.  ‸Fine."),
        ("Hello there.  How ‸are you?  Fine.", "dis", "Hello there.  ‸  Fine."),
        ("One.  ‸ Two.", "dis", "One.‸Two."),
        ("One.  ‸ Two.", "das", "One‸."),
        ("‸One. Two. Three.", "2das", "‸Three."),
        ("One. ‸Two.", "das", "One‸."),
        ("Ein Satz. Zwe‸ite Zeile.", "dis", "Ein Satz.‸ "),
        ("Café ist gut. ‸Ça va.", "das", "Café ist gut‸."),
        // `。` isn't a sentence end in Vim: one sentence.
        ("日本語です。 ‸Next one.", "das", "‸"),
    ]);
}

#[test]
fn global_and_normal() {
    check(&[
        ("‸a1\nb\na2\nc", ":g/a/d<CR>", "b\n‸c"),
        ("‸a1\nb\na2\nc", ":v/a/d<CR>", "a1\n‸a2"),
        ("‸a1\nb\na2\nc", ":g!/a/d<CR>", "a1\n‸a2"),
        ("‸x\nz\nx x", ":g/x/s/x/y/g<CR>", "y\nz\n‸y y"),
        ("‸a\nb\nc", ":g/^/m0<CR>", "‸c\nb\na"),
        ("‸a\nb\na", ":g/a/normal Ax<CR>", "ax\nb\na‸x"),
        ("‸a\nb", ":g/a/t.<CR>", "a\n‸a\nb"),
        ("‸a\nx\nx\nb", ":g/x/.,+1d<CR>", "a\n‸b"),
        ("‸a\nb\nc\nd", ":2,3g/./d<CR>", "a\n‸d"),
        ("‸a\nb", ":g#a#s#a#c#<CR>", "‸c\nb"),
        ("‸é1\nb\né2", ":g/é/d<CR>", "‸b"),
        ("‸a\nb\nc", ":%normal A;<CR>", "a;\nb;\nc‸;"),
        ("‸a b\nc d", ":normal dw<CR>", "‸b\nc d"),
        ("‸a\nb", ":%norm ix<lt>Esc>A!<CR>", "xa!\nxb‸!"),
        ("‸a\nb", ":%normal Ax<CR>u", "‸a\nb"),
        ("‸a\nb", ":normal iunfinished<CR>", "unfinishe‸da\nb"),
        ("‸a\nb\nc", ":g/b/normal ddp<CR>", "a\nc\n‸b"),
    ]);
    let mut ed = Ed::new("‸a1\nb\na2");
    ed.keys(":g/a/d<CR>");
    assert_eq!(ed.text(), "b");
    ed.keys("u");
    assert_eq!(ed.text(), "a1\nb\na2", ":g is one undo step");
    let mut ed = Ed::new("‸a1\nb\na2");
    ed.keys(":g/a<CR>");
    assert!(matches!(ed.messages.last(), Some(Message::Info(t)) if t == "a1\na2"), ":g without a command prints: {:?}", ed.messages);
    ed.keys(":g/zz/d<CR>");
    assert!(matches!(ed.messages.last(), Some(Message::Info(t)) if t.contains("Pattern not found")));
    ed.keys(":g/a/g/b/d<CR>");
    assert!(matches!(ed.messages.last(), Some(Message::Error(t)) if t.contains("E147")));
    let mut ed = Ed::new("‸a\na\na\na");
    ed.keys(":g/a/s//b/<CR>");
    assert!(matches!(ed.messages.last(), Some(Message::Info(t)) if t == "4 substitutions on 4 lines"), "{:?}", ed.messages);
}

#[test]
fn move_copy_and_sort() {
    check(&[
        ("‸a\nb\nc", ":m+1<CR>", "b\n‸a\nc"),
        ("‸a\nb\nc", ":m$<CR>", "b\nc\n‸a"),
        ("a\nb\n‸c", ":m0<CR>", "‸c\na\nb"),
        ("a\nb\n‸c", ":m-2<CR>", "a\n‸c\nb"),
        ("‸a\nb\nc\nd", ":1,2m$<CR>", "c\nd\na\n‸b"),
        ("a\nb\nc\n‸d", ":3,4m0<CR>", "c\n‸d\na\nb"),
        ("‸a\nb", ":m1<CR>", "‸a\nb"),
        ("‸a\nb", ":t$<CR>", "a\nb\n‸a"),
        ("a\n‸b", ":t0<CR>", "‸b\na\nb"),
        ("‸a\nb", ":co.<CR>", "a\n‸a\nb"),
        ("‸a\nb", ":1,2t$<CR>", "a\nb\na\n‸b"),
        ("‸日本\nb", ":m$<CR>", "b\n‸日本"),
        ("‸c\na\nb", ":sort<CR>", "‸a\nb\nc"),
        ("‸c\na\nb", ":sort!<CR>", "‸c\nb\na"),
        ("‸x10\nx9\ny\nx100", ":sort n<CR>", "‸y\nx9\nx10\nx100"),
        ("‸a-3\na2\na-10", ":sort n<CR>", "‸a-10\na-3\na2"),
        ("‸b\nB\na\nA", ":sort i<CR>", "‸a\nA\nb\nB"),
        ("‸b\na\nb\na", ":sort u<CR>", "‸a\nb"),
        ("‸a\nA\nb", ":sort ui<CR>", "‸a\nb"),
        ("‸a3 z\nb1 y\nc2 x", ":sort /\\w\\d /<CR>", "‸c2 x\nb1 y\na3 z"),
        ("‸a3 z\nb1 y\nc2 x", ":sort /\\d/ r<CR>", "‸b1 y\nc2 x\na3 z"),
        ("‸z\nc\nb\na", ":2,3sort<CR>", "z\n‸b\nc\na"),
        ("‸é\ne\nf", ":sort<CR>", "‸e\nf\né"),
    ]);
    let mut ed = Ed::new("‸a\nb\nc");
    ed.keys(":1,2m1<CR>");
    assert!(matches!(ed.messages.last(), Some(Message::Error(t)) if t.contains("E134")));
    ed.keys(":sort x<CR>");
    assert!(matches!(ed.messages.last(), Some(Message::Error(t)) if t.contains("supported: n i u r")));
    ed.keys(":m+1<CR>u");
    assert_eq!(ed.text(), "a\nb\nc", ":m is one undo step");
}

#[test]
fn ranges_by_pattern() {
    check(&[
        ("‸a\nfoo\nb\nbar\nc", ":/foo/,/bar/d<CR>", "a\n‸c"),
        ("a\nfoo\nb\n‸c", ":?foo?d<CR>", "a\n‸b\nc"),
        ("‸a\nx1\nx2", ":/x//x/d<CR>", "a\n‸x1"),
        ("‸a\nfoo\nb\nc", ":/foo/+1d<CR>", "a\nfoo\n‸c"),
        ("‸a\nfoo\nb\nfoo\nc", ":/foo/;/foo/d<CR>", "a\n‸c"),
        ("‸a\nfoo\nb", "/foo<CR>gg:\\/d<CR>", "a\n‸b"),
        ("x\n‸a\nx", ":/x/s/x/y/<CR>", "x\na\n‸y"),
        ("‸a\nb", ":/b/s/b/日本/<CR>", "a\n‸日本"),
    ]);
    let mut ed = Ed::new("‸a\nb");
    ed.keys(":/zz/d<CR>");
    assert!(matches!(ed.messages.last(), Some(Message::Error(t)) if t.contains("E486")));
    assert_eq!(ed.text(), "a\nb");
}

#[test]
fn files_shell_and_filters() {
    let run = |doc: &str, keys: &str| {
        let mut ed = Ed::new(doc);
        ed.host.files.insert("f".into(), "X\nY\n".into());
        ed.keys(keys);
        ed
    };
    for (doc, keys, expected) in [
        ("‸a\nb", ":r f<CR>", "a\n‸X\nY\nb"),
        ("‸a\nb", ":0r f<CR>", "‸X\nY\na\nb"),
        ("‸a\nb", ":$r f<CR>", "a\nb\n‸X\nY"),
        ("‸a\nb", ":r !echo hi<CR>", "a\n‸hi\nb"),
        ("‸c\na\nb", ":%!sort<CR>", "‸a\nb\nc"),
        ("‸c\nb\na\n\nz", "!ipsort<CR>", "‸a\nb\nc\n\nz"),
        ("‸ab\ncd", "!!upper<CR>", "‸AB\ncd"),
        ("‸ab\ncd", "2!!upper<CR>", "‸AB\nCD"),
        ("‸a\nb\nc", "Vj!rev<CR>", "‸b\na\nc"),
        ("x\n‸a\nb", "!jrev<CR>", "x\n‸b\na"),
        ("‸a\nb", ":%!nothing<CR>", "‸"),
    ] {
        let ed = run(doc, keys);
        assert_eq!(ed.show(), expected, "{doc:?} + {keys:?}");
    }
    let ed = run("‸a\nb\nc", "!j");
    assert_eq!(ed.requests.last(), Some(&HostRequest::CommandLine { initial: ".,.+1!".into() }));
    let ed = run("‸a\nb", ":2!sort<CR>");
    assert!(ed.requests.contains(&HostRequest::Filter { command: "sort".into(), first_line: 2, last_line: 2, input: "b\n".into() }));
    let ed = run("‸a", ":!ls -l<CR>:!!<CR>");
    assert_eq!(
        ed.requests.iter().filter(|r| **r == HostRequest::Shell { command: "ls -l".into() }).count(),
        2,
        "`:!!` repeats the last command"
    );
    let ed = run("‸a", ":e notes/x.md<CR>:e!<CR>:r<CR>");
    assert!(ed.requests.contains(&HostRequest::Edit { path: Some("notes/x.md".into()), force: false }));
    assert!(ed.requests.contains(&HostRequest::Edit { path: None, force: true }));
    assert!(ed.requests.contains(&HostRequest::ReadFile { path: None, after_line: 1 }));
    let mut ed = run("‸c\na\nb", ":%!sort<CR>");
    ed.keys("u");
    assert_eq!(ed.text(), "c\na\nb", "a filter is one undo step");
}

#[test]
fn confirm_flag() {
    check(&[
        ("‸a a a", ":s/a/b/gc<CR>yny", "b a ‸b"),
        ("‸a a a", ":s/a/b/gc<CR>a", "b b ‸b"),
        ("‸a a a", ":s/a/b/gc<CR>yq", "b ‸a a"),
        ("‸a a a", ":s/a/b/gc<CR>nl", "a ‸b a"),
        ("‸a a a", ":s/a/b/gc<CR>y<Esc>", "b ‸a a"),
        ("‸a\na", ":%s/a/日本/c<CR>yy", "日本\n‸日本"),
        ("‸a a a", ":s/a/bb/gc<CR>xyy", "bb bb ‸a"),
    ]);
    let mut ed = Ed::new("‸a a a");
    ed.keys(":s/a/b/gc<CR>");
    assert!(
        matches!(ed.requests.last(), Some(HostRequest::ConfirmPrompt { message, from: 0, to: 1 }) if message.contains("replace with b")),
        "{:?}",
        ed.requests.last()
    );
    ed.keys("n");
    assert!(matches!(ed.requests.last(), Some(HostRequest::ConfirmPrompt { from: 2, to: 3, .. })));
    ed.keys("yy");
    assert_eq!(ed.text(), "a b b");
    ed.keys("u");
    assert_eq!(ed.text(), "a a a", "a confirmed :s is one undo step");
    // A macro replays the answers.
    let mut ed = Ed::new("‸a a\na a");
    ed.keys("qq:s/a/b/gc<CR>nyjq@q");
    assert_eq!(ed.text(), "a b\na b");
}

#[test]
fn search_offsets_and_atoms() {
    check(&[
        ("‸foo bar foo", "/bar/e<CR>", "foo ba‸r foo"),
        ("‸foo bar foo", "/bar/s+1<CR>", "foo b‸ar foo"),
        ("‸foo bar foo", "/bar/b-1<CR>", "foo‸ bar foo"),
        ("‸foo bar foo", "/bar/e-1<CR>", "foo b‸ar foo"),
        ("‸a\nfoo\nb\nc", "/foo/+1<CR>", "a\nfoo\n‸b\nc"),
        ("‸a\nfoo\nb\nc", "/foo/-<CR>", "‸a\nfoo\nb\nc"),
        ("‸ab ab ab", "/b/e<CR>n", "ab a‸b ab"),
        ("‸xab xab", "/b/s-1<CR>n", "xab x‸ab"),
        ("‸xab xab", "/b/s-1<CR>nN", "x‸ab xab"),
        ("‸foo bar baz", "d/bar/e<CR>", "‸ baz"),
        ("‸a\nb\nfoo\nc", "d/foo/-1<CR>", "‸foo\nc"),
        ("‸a x b x c", "/x/;/x<CR>", "a x b ‸x c"),
        ("‸ab ab", "/b<CR>//e<CR>", "ab a‸b"),
        ("‸日本語 日本語", "/本/e+1<CR>", "日本‸語 日本語"),
        ("‸日本語 日本語", "?本?e<CR>", "日本語 日‸本語"),
        ("‸foo\nfoo", "/foo/e+1<CR>", "foo\n‸foo"),
        // Atoms.
        ("‸foobar", ":s/foo\\zsbar/X/<CR>", "‸fooX"),
        ("x ‸foobar foo foobar", "/foo\\zebar<CR>", "x foobar foo ‸foobar"),
        ("‸ab cb", ":s/\\(a\\)\\@<=b/X/g<CR>", "‸aX cb"),
        ("‸ab cb", ":s/\\(a\\)\\@<!b/X/g<CR>", "‸ab cX"),
        ("‸foobar foox", ":s/foo\\(bar\\)\\@!/X/g<CR>", "‸foobar Xx"),
        ("‸a b a", ":s/a/b/<CR>:s/~/c/<CR>", "‸c b a"),
        ("‸ab ab ab", "wviw<Esc>:s/\\%Vab/X/g<CR>", "‸ab X ab"),
        ("a\n‸a", ":%s/\\%^a/X/<CR>", "‸X\na"),
        ("a\n‸a", ":%s/a\\%$/X/<CR>", "a\n‸X"),
        ("‸x\nx\nx", ":%s/\\%2lx/y/<CR>", "x\n‸y\nx"),
        ("‸abab", ":s/\\%(ab\\)\\+/X/<CR>", "‸X"),
        ("‸a\nb\nc", ":%s/\\n//<CR>", "‸abc"),
        ("‸日本語", ":s/日\\zs本/X/<CR>", "‸日X語"),
        ("‸the the cat", ":s/\\v<(\\w+)\\s+\\1>/\\1/<CR>", "‸the cat"),
    ]);
    let mut ed = Ed::new("‸a");
    ed.keys("/a\\%[bc]<CR>");
    assert!(matches!(ed.messages.last(), Some(Message::Error(t)) if t.contains("not supported")), "{:?}", ed.messages);
    ed.keys("/x/q<CR>");
    assert!(matches!(ed.messages.last(), Some(Message::Error(t)) if t.contains("E59")), "{:?}", ed.messages);
}

#[test]
fn format_operators() {
    check(&[
        ("‸aaa bbb ccc ddd", ":set tw=7<CR>gqq", "aaa bbb\n‸ccc ddd"),
        ("aaa b‸bb ccc ddd", ":set tw=7<CR>gww", "aaa b‸bb\nccc ddd"),
        ("aaa bbb ccc d‸dd", ":set tw=7<CR>gww", "aaa bbb\nccc d‸dd"),
        ("‸- one two three\n- four", ":set tw=9<CR>gqip", "- one two\n  three\n‸- four"),
        ("‸# a b c\nd e", ":set tw=3<CR>gqj", "# a b c\n‸d e"),
        ("‸```\na b c\n```", ":set tw=3<CR>gqG", "```\na b c\n‸```"),
        ("‸a\nb\nc", "gqG", "‸a b c"),
        ("‸a\nb", "Vjgq", "‸a b"),
        ("‸a\nb\n\nc\nd", "gqapj.", "a b\n\n‸c d"),
        ("‸> aa bb cc\n> dd", ":set tw=8<CR>gqj", "> aa bb\n‸> cc dd"),
        ("‸| a | b |\n|---|---|\n| c | d |", ":set tw=3<CR>gqG", "| a | b |\n|---|---|\n‸| c | d |"),
        ("‸日本 語の 文章", ":set tw=5<CR>gqq", "日本 語の\n‸文章"),
        ("‸a b", "gwgw", "‸a b"),
    ]);
    let line = "word ".repeat(30);
    let mut ed = Ed::new(&format!("‸{}", line.trim_end()));
    ed.keys("gqq");
    assert!(ed.text().lines().all(|l| l.chars().count() <= 80), "the default 'textwidth' is 80: {:?}", ed.text());
    ed.keys(":set tw?<CR>");
    assert!(matches!(ed.messages.last(), Some(Message::Info(t)) if t.contains("textwidth=80")));
}

#[test]
fn forced_motions_line_undo_and_lists() {
    check(&[
        // `:h o_v`.
        ("a‸bc\ndef", "dvj", "a‸ef"),
        ("‸ab cd\nef", "dVw", "‸ef"),
        ("‸abc\ndef", "d<C-v>j", "‸bc\nef"),
        ("‸foo bar", "dve", "‸o bar"),
        ("‸foo bar", "dvw", "‸ar"),
        ("foo b‸ar", "dvb", "foo ‸r"),
        ("‸ab\ncd", "dvip", "‸cd"),
        ("‸日本語\nabc", "d<C-v>j", "‸本語\nbc"),
        ("‸foo bar", "dvwu", "‸foo bar"),
        // `U`.
        ("‸abc", "xxU", "‸abc"),
        ("‸abc", "xxUU", "‸c"),
        ("‸abc", "xxUu", "‸c"),
        ("‸abc", "Afoo<Esc>U", "ab‸c"),
        ("‸a\nb", "xjxU", "\n‸b"),
        ("‸a\nb", "ddU", "‸b"),
        ("‸日本語", "xxU", "‸日本語"),
        // The change list.
        ("‸a\nb\nc", "xjjxg;g;", "‸\nb\n"),
        ("‸a\nb\nc", "xjjxg;g;g,", "\nb\n‸"),
        ("‸a\nb", "Ax<Esc>jg;", "a‸x\nb"),
        ("‸a\nb", "g;", "‸a\nb"),
        // The jump list.
        ("‸a\nb\nc", "Ggg<C-o>", "a\nb\n‸c"),
        ("‸a\nb\nc", "Ggg<C-o><C-i>", "‸a\nb\nc"),
        ("‸a x\nb x", "/x<CR>n<C-o>", "a ‸x\nb x"),
        ("‸a\nb\nc\nd", "2G3G4G2<C-o>", "a\n‸b\nc\nd"),
        ("‸a\nb\nc", "G:1<CR><C-o>", "a\nb\n‸c"),
    ]);
    let mut ed = Ed::new("‸a");
    ed.keys("g;");
    assert!(matches!(ed.messages.last(), Some(Message::Error(t)) if t.contains("E664")));
    ed.keys("xg;g;");
    assert!(matches!(ed.messages.last(), Some(Message::Error(t)) if t.contains("E662")), "{:?}", ed.messages);
    // An exhausted jump list passes ⌃O and ⌃I to the app (its history).
    let mut ed = Ed::new("‸a\nb\nc");
    ed.keys("Ggg<C-o><C-o>");
    assert_eq!(ed.passed, vec![(PassTo::App, "<C-o>".to_string())]);
    ed.keys("<C-i><C-i>2<C-i>");
    assert_eq!(ed.passed.last(), Some(&(PassTo::App, "2<C-i>".to_string())));
}

#[test]
fn histories_and_global_marks() {
    let mut ed = Ed::new("‸a a\nb");
    ed.keys(":s/a/b/<CR>:2<CR>:s/b/c/<CR>/a<CR>/b<CR>/a<CR>");
    assert_eq!(ed.vim.history(HistoryKind::Command).to_vec(), ["s/a/b/", "2", "s/b/c/"].map(String::from));
    assert_eq!(ed.vim.history(HistoryKind::Search).to_vec(), ["b", "a"].map(String::from), "a repeated entry moves to the end");
    assert_eq!(ed.vim.recall(HistoryKind::Command, "", None, true), Some((2, "s/b/c/")));
    assert_eq!(ed.vim.recall(HistoryKind::Command, "", Some(2), true), Some((1, "2")));
    assert_eq!(ed.vim.recall(HistoryKind::Command, "s", Some(2), true), Some((0, "s/a/b/")), "Up matches what was typed");
    assert_eq!(ed.vim.recall(HistoryKind::Command, "", Some(0), true), None);
    assert_eq!(ed.vim.recall(HistoryKind::Command, "", Some(1), false), Some((2, "s/b/c/")));
    assert_eq!(ed.vim.recall(HistoryKind::Command, "", Some(2), false), None, "past the newest: the typed line again");
    // `q:` and `q/` ask for the history window; a chosen line answers it.
    ed.keys("q:");
    assert_eq!(ed.requests.last(), Some(&HostRequest::HistoryWindow(HistoryKind::Command)));
    let outcome = ed.vim.submit_command_line(&ed.state, "1", &ed.host);
    ed.outcome(outcome);
    assert_eq!(ed.state.line_at(ed.vim.cursor(&ed.state)).number, 1);
    ed.keys("q/");
    assert_eq!(ed.requests.last(), Some(&HostRequest::HistoryWindow(HistoryKind::Search)));
    let outcome = ed.vim.submit_search(&ed.state, "c", &ed.host);
    ed.outcome(outcome);
    assert_eq!(ed.show(), "b a\n‸c");
    // Global marks go through the host.
    let mut ed = Ed::new("ab\nc‸d");
    ed.keys("mA'A`B");
    assert!(ed.requests.contains(&HostRequest::SetGlobalMark { name: 'A', pos: 4, line: 2, column: 1 }));
    assert!(ed.requests.contains(&HostRequest::JumpToGlobalMark { name: 'A', linewise: true }));
    assert!(ed.requests.contains(&HostRequest::JumpToGlobalMark { name: 'B', linewise: false }));
    ed.keys("d'A");
    assert!(matches!(ed.messages.last(), Some(Message::Error(t)) if t.contains("E20")));
    let outcome = ed.vim.jump_to(&ed.state, 1, false);
    ed.outcome(outcome);
    assert_eq!(ed.show(), "a‸b\ncd");
    ed.keys("<C-o>");
    assert_eq!(ed.show(), "ab\nc‸d", "jump_to is a jump");
}

#[test]
fn insert_completion() {
    check(&[
        ("foobar fizz\n‸", "ifo<C-x><C-n><Esc>", "foobar fizz\nfooba‸r"),
        ("fa fb fc\n‸", "if<C-x><C-p><Esc>", "fa fb fc\nf‸c"),
        ("fa fb fc\n‸", "if<C-x><C-p><C-p><Esc>", "fa fb fc\nf‸b"),
        ("fa fb fc\n‸", "if<C-x><C-p><C-n><Esc>", "fa fb fc\n‸f"),
        ("fa fb fc\n‸", "if<C-x><C-p><C-p><C-p><C-p><Esc>", "fa fb fc\n‸f"),
        ("fa fb fc\n‸", "if<C-x><C-p><C-e><Esc>", "fa fb fc\n‸f"),
        ("fa fb fc\n‸", "if<C-x><C-p><C-y>x<Esc>", "fa fb fc\nfc‸x"),
        ("fa fb fc\n‸", "if<C-x><C-n>!<Esc>", "fa fb fc\nfa‸!"),
        ("  hello world\n‸", "ihe<C-x><C-l><Esc>", "  hello world\nhello worl‸d"),
        ("one\ntwo\n‸", "i<C-x><C-l><Esc>", "one\ntwo\ntw‸o"),
        ("one\ntwo\n‸", "i<C-x><C-l><C-l><Esc>", "one\ntwo\non‸e"),
        ("日本語 日本\n‸", "i日<C-x><C-n><Esc>", "日本語 日本\n日本‸語"),
        ("Foo\n‸", "if<C-x><C-n><Esc>", "Foo\nFo‸o"),
        ("‸", "izz<C-x><C-n><Esc>", "z‸z"),
        ("foo\n‸", "ifo<C-x><C-n><Esc>u", "foo\n‸"),
        ("foo\n‸\n", "ifo<C-x><C-n><Esc>j.", "foo\nfoo\nfo‸o"),
    ]);
    let mut ed = Ed::new("‸");
    ed.keys("izz<C-x><C-n>");
    assert!(matches!(ed.messages.last(), Some(Message::Error(t)) if t.contains("Pattern not found")));
    let mut ed = Ed::new("fa fb\n‸");
    ed.keys("if<C-x><C-p>");
    assert_eq!(ed.vim.completion_menu(), Some((["fb".to_string(), "fa".to_string()].as_slice(), Some(0))));
    assert!(matches!(ed.messages.last(), Some(Message::Info(t)) if t.contains("match 1 of 2")));
    ed.keys("<C-x>");
    assert_eq!(ed.vim.pending_text(), "^X");
    // Plain ⌃N and ⌃P stay Cocoa's line motions.
    let mut ed = Ed::new("‸ab");
    ed.keys("i<C-n><Esc>");
    assert_eq!(ed.passed.first(), Some(&(PassTo::Editor, "<C-n>".to_string())));
}

#[test]
fn smaller_gaps() {
    check(&[
        // `.` replays Backspace past where the insert began.
        ("ab‸cdef", "ix<BS><BS>y<Esc>ll.", "ay‸ydef"),
        ("ab‸c", "i<BS><BS>z<Esc>", "‸zc"),
        ("日本‸語x", "i<BS>a<Esc>ll.", "日a‸ax"),
        // Tabs cut by a block become spaces.
        ("a‸bcdef\n\txy\nabcdef", "<C-v>jjld", "a‸def\n  xy\nadef"),
        ("a‸bcdef\n\txy\nabcdef", "<C-v>jjIX<Esc>", "a‸Xbcdef\n X   xy\naXbcdef"),
        ("a‸bcdef\n\txy\nabcdef", "<C-v>jjlrZ", "a‸ZZdef\n ZZ xy\naZZdef"),
        ("a‸bcdef\n\txy\nabcdef", "<C-v>jjldu", "a‸bcdef\n\txy\nabcdef"),
        ("‸ab\nab", "<C-v>jdu", "‸ab\nab"),
        // `"1p` then `.` steps to `"2`, `"3`.
        ("‸a\nb\nc\nd", "dddddd\"1p..", "d\nc\nb\n‸a"),
        ("‸a\nb\nc\nd", "dddddd\"1pu.u.", "d\n‸a"),
    ]);
    let mut ed = Ed::new("a‸bcdef\n\txy\nabcdef");
    ed.keys("<C-v>jjly");
    assert_eq!(ed.vim.register('"'), Some(Register { text: "bc\n  \nbc".into(), kind: RegisterKind::Block { width: 2 } }));
    // IME text while recording is recorded, a composition once.
    let mut ed = Ed::new("‸");
    ed.keys("qaix");
    let at = ed.state.selection().main().head();
    ed.type_without_key(at, at, "n");
    ed.type_without_key(at, at + 1, "に");
    ed.type_without_key(at, at + "に".len(), "日本");
    ed.keys("y<Esc>q");
    assert_eq!(ed.text(), "x日本y");
    assert_eq!(ed.vim.register('a').map(|r| r.text), Some("ix日本y<Esc>".into()));
    ed.keys("@a");
    assert_eq!(ed.text(), "x日本x日本yy", "the replay types the IME text too");
}
