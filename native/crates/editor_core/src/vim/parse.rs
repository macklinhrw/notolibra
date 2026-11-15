//! Normal- and visual-mode key sequences parsed into commands:
//! `["x][count]{command}`, `["x][count]{operator}[count]{motion|object|operator}`.
//! A sequence is complete, needs more keys, is no command (cancelled), or
//! isn't the engine's and goes to the app.

use super::key::{Key, KeyCode};
use super::motion::Motion;
use super::object::Object;
use super::registers::valid_name;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Parsed {
    /// Wait for more keys.
    More,
    /// Not a command: drop the keys (Vim beeps).
    Bad,
    /// Not the engine's: the app gets the keys.
    App,
    Done(Cmd),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Cmd {
    pub reg: Option<char>,
    /// The count typed (before and after an operator, multiplied).
    pub count: Option<usize>,
    pub act: Act,
}

impl Cmd {
    pub fn n(&self) -> usize {
        self.count.unwrap_or(1).max(1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Op {
    Delete,
    Change,
    Yank,
    Indent,
    Outdent,
    /// `=`: the host formats the lines.
    Format,
    /// `g~`.
    Toggle,
    /// `gu`.
    Lower,
    /// `gU`.
    Upper,
    /// `g?`.
    Rot13,
    /// `gq`: format to 'textwidth', cursor on the last line.
    Wrap,
    /// `gw`: format, cursor kept.
    WrapKeep,
    /// `!`: filter the lines through a command (the `:` prompt asks which).
    Filter,
}

impl Op {
    pub fn keys(self) -> &'static str {
        match self {
            Op::Delete => "d",
            Op::Change => "c",
            Op::Yank => "y",
            Op::Indent => ">",
            Op::Outdent => "<",
            Op::Format => "=",
            Op::Toggle => "g~",
            Op::Lower => "gu",
            Op::Upper => "gU",
            Op::Rot13 => "g?",
            Op::Wrap => "gq",
            Op::WrapKeep => "gw",
            Op::Filter => "!",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Motion(Motion),
    Object(Object, bool),
    /// The operator doubled (`dd`, `g~~`): whole lines.
    Line,
    /// `dv`, `dV`, `d⌃V` (`:h o_v`): the motion or object made
    /// characterwise (exclusive and inclusive swapped), linewise or
    /// blockwise.
    Forced(VKind, Box<Target>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InsertAt {
    /// `i`
    Before,
    /// `a`
    After,
    /// `I`
    LineStart,
    /// `gI`
    Column0,
    /// `A`
    LineEnd,
    /// `o`
    Below,
    /// `O`
    Above,
    /// `gi`
    LastInsert,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScrollCmd {
    /// `zz` `zt` `zb` (and `z.` `z<CR>` `z-`, which go to the first non-blank).
    Cursor { at: super::ScreenPos, first_non_blank: bool },
    /// `⌃E` `⌃Y`.
    Lines { down: bool },
    /// `⌃D` `⌃U`.
    HalfPage { down: bool },
    /// `⌃F` `⌃B`.
    Page { down: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VKind {
    Char,
    Line,
    Block,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Move(Motion),
    Operate(Op, Target),
    /// `/` or `?` with an optional operator: the host's prompt supplies
    /// the pattern.
    Prompt {
        forward: bool,
        op: Option<Op>,
    },
    /// `x` `X` `s` `S` `D` `C` `Y`: shorthands for operators.
    Short(char),
    Put {
        before: bool,
        cursor_after: bool,
    },
    Join {
        spaces: bool,
    },
    /// `~`
    ToggleChar,
    /// `r{char}`
    ReplaceChar(String),
    Insert(InsertAt),
    /// `R`
    ReplaceMode,
    Visual(VKind),
    /// `gv`
    Reselect,
    Undo,
    Redo,
    /// `.`
    Repeat,
    /// `q{reg}`, or `q` to stop.
    Record(Option<char>),
    /// `@{reg}`; `@@` is `@` again.
    Play(char),
    SetMark(char),
    Scroll(ScrollCmd),
    /// `:`
    CommandLine,
    /// `&`
    RepeatSubstitute,
    /// `ZZ` (`save: true`), `ZQ`.
    Quit {
        save: bool,
    },
    /// `⌃A` `⌃X`.
    Increment(i64),
    // Visual mode only.
    /// `o`, or `O` in block mode (`horizontal`).
    SwapEnds {
        horizontal: bool,
    },
    /// `U`: the last changed line as it was.
    LineUndo,
    /// `g;` (-1, older) and `g,` (+1) through the change list.
    ChangeList(i64),
    /// `⌃O` (-1) and `⌃I` (+1) through the jump list.
    JumpList(i64),
    /// `q:` `q/` `q?`: the history window.
    HistoryWindow(char),
    /// `I` and `A` in visual mode.
    VisualInsert {
        append: bool,
    },
    /// Visual `p` and `P`.
    VisualPut {
        keep_register: bool,
    },
    /// `iw`, `a(` and the rest in visual mode.
    SelectObject(Object, bool),
    Escape,
}

/// Parses `keys`. `recording`: a lone `q` stops the recording.
pub(crate) fn parse(keys: &[Key], visual: bool, recording: bool) -> Parsed {
    let mut i = 0;
    let mut reg = None;
    let get = |i: usize| keys.get(i).copied();
    // A key that isn't text ends any command: ⌘ and ⌥ chords, F keys.
    if let Some(k) = keys.last()
        && (k.cmd || k.alt || matches!(k.code, KeyCode::Function(_)))
    {
        return if keys.len() == 1 { Parsed::App } else { Parsed::Bad };
    }
    if keys.len() > 1 && keys.last().is_some_and(|k| k.is_escape()) {
        return Parsed::Bad;
    }
    if get(0).and_then(|k| k.plain_char()) == Some('"') {
        let Some(k) = get(1) else { return Parsed::More };
        match k.plain_char() {
            Some(c) if valid_name(c) => reg = Some(c),
            _ => return Parsed::Bad,
        }
        i = 2;
    }
    let (count1, next) = parse_count(keys, i);
    i = next;
    let Some(key) = get(i) else { return Parsed::More };
    let done = |count: Option<usize>, act: Act| Parsed::Done(Cmd { reg, count, act });

    // Operators.
    let op = match (key.plain_char(), get(i + 1).and_then(|k| k.plain_char())) {
        (Some('d'), _) => Some((Op::Delete, 1)),
        (Some('c'), _) => Some((Op::Change, 1)),
        (Some('y'), _) => Some((Op::Yank, 1)),
        (Some('>'), _) => Some((Op::Indent, 1)),
        (Some('<'), _) => Some((Op::Outdent, 1)),
        (Some('='), _) => Some((Op::Format, 1)),
        (Some('g'), Some('~')) => Some((Op::Toggle, 2)),
        (Some('g'), Some('u')) => Some((Op::Lower, 2)),
        (Some('g'), Some('U')) => Some((Op::Upper, 2)),
        (Some('g'), Some('?')) => Some((Op::Rot13, 2)),
        (Some('g'), Some('q')) => Some((Op::Wrap, 2)),
        (Some('g'), Some('w')) => Some((Op::WrapKeep, 2)),
        (Some('!'), _) => Some((Op::Filter, 1)),
        _ => None,
    };
    if visual {
        if let Some((op, len)) = op {
            if i + len < keys.len() {
                return Parsed::Bad;
            }
            return done(count1, Act::Operate(op, Target::Line));
        }
        return parse_visual(keys, i, reg, count1);
    }
    if let Some((op, len)) = op {
        let (count2, mut j) = parse_count(keys, i + len);
        let mut count = multiply(count1, count2);
        let Some(mut k) = get(j) else { return Parsed::More };
        // `dv`, `dV`, `d⌃V`: a forced motion type, then the motion.
        let force = match k.plain_char() {
            Some('v') => Some(VKind::Char),
            Some('V') => Some(VKind::Line),
            _ if k.is_ctrl('v') || k.is_ctrl('q') => Some(VKind::Block),
            _ => None,
        };
        if let Some(kind) = force {
            let (count3, next) = parse_count(keys, j + 1);
            count = multiply(count, count3);
            j = next;
            let Some(next_key) = get(j) else { return Parsed::More };
            k = next_key;
            let wrap = |t: Target| Target::Forced(kind, Box::new(t));
            return match k.plain_char() {
                Some(c @ ('i' | 'a')) => {
                    let Some(k2) = get(j + 1) else { return Parsed::More };
                    match k2.plain_char().and_then(Object::from_key) {
                        Some(object) => done(count, Act::Operate(op, wrap(Target::Object(object, c == 'i')))),
                        None => Parsed::Bad,
                    }
                }
                _ => match parse_motion(keys, j) {
                    MotionParse::Done(motion) => done(count, Act::Operate(op, wrap(Target::Motion(motion)))),
                    MotionParse::More => Parsed::More,
                    MotionParse::Bad | MotionParse::NotMotion => Parsed::Bad,
                },
            };
        }
        let op_keys: Vec<char> = op.keys().chars().collect();
        // Doubled: `dd`, `g~~`, `g~g~`.
        if op_keys.len() == 1 && k.plain_char() == Some(op_keys[0]) {
            return done(count, Act::Operate(op, Target::Line));
        }
        if op_keys.len() == 2 {
            if k.plain_char() == Some(op_keys[1]) {
                return done(count, Act::Operate(op, Target::Line));
            }
            if k.plain_char() == Some('g') {
                match get(j + 1) {
                    None => return Parsed::More,
                    Some(k2) if k2.plain_char() == Some(op_keys[1]) => return done(count, Act::Operate(op, Target::Line)),
                    _ => {}
                }
            }
        }
        match k.plain_char() {
            Some(c @ ('i' | 'a')) => {
                let Some(k2) = get(j + 1) else { return Parsed::More };
                return match k2.plain_char().and_then(Object::from_key) {
                    Some(object) => done(count, Act::Operate(op, Target::Object(object, c == 'i'))),
                    None => Parsed::Bad,
                };
            }
            Some(c @ ('/' | '?')) => return done(count, Act::Prompt { forward: c == '/', op: Some(op) }),
            _ => {}
        }
        // `cw` is `ce` on a word (Vim's special case), handled when run.
        return match parse_motion(keys, j) {
            MotionParse::Done(motion) => done(count, Act::Operate(op, Target::Motion(motion))),
            MotionParse::More => Parsed::More,
            MotionParse::Bad | MotionParse::NotMotion => Parsed::Bad,
        };
    }
    match parse_motion(keys, i) {
        MotionParse::Done(motion) => return done(count1, Act::Move(motion)),
        MotionParse::More => return Parsed::More,
        MotionParse::Bad => return Parsed::Bad,
        MotionParse::NotMotion => {}
    }
    let next_char = |j: usize| -> Result<char, Parsed> {
        match get(j) {
            None => Err(Parsed::More),
            Some(k) => k.plain_char().ok_or(Parsed::Bad),
        }
    };
    let only = |act: Act| if i + 1 == keys.len() { done(count1, act) } else { Parsed::Bad };
    if let Some(c) = key.plain_char() {
        let act = match c {
            'x' | 'X' | 's' | 'S' | 'D' | 'C' | 'Y' => Act::Short(c),
            'p' => Act::Put { before: false, cursor_after: false },
            'P' => Act::Put { before: true, cursor_after: false },
            'J' => Act::Join { spaces: true },
            '~' => Act::ToggleChar,
            'r' => {
                let Some(k) = get(i + 1) else { return Parsed::More };
                let text = match k.code {
                    KeyCode::Enter if !k.ctrl => "\n".to_string(),
                    KeyCode::Tab if !k.ctrl => "\t".to_string(),
                    _ => match k.plain_char() {
                        Some(c) => c.to_string(),
                        None => return Parsed::Bad,
                    },
                };
                return done(count1, Act::ReplaceChar(text));
            }
            'i' => Act::Insert(InsertAt::Before),
            'a' => Act::Insert(InsertAt::After),
            'I' => Act::Insert(InsertAt::LineStart),
            'A' => Act::Insert(InsertAt::LineEnd),
            'o' => Act::Insert(InsertAt::Below),
            'O' => Act::Insert(InsertAt::Above),
            'R' => Act::ReplaceMode,
            'v' => Act::Visual(VKind::Char),
            'V' => Act::Visual(VKind::Line),
            'u' => Act::Undo,
            'U' => Act::LineUndo,
            '.' => Act::Repeat,
            ':' => Act::CommandLine,
            '&' => Act::RepeatSubstitute,
            '/' | '?' => Act::Prompt { forward: c == '/', op: None },
            'q' => {
                if recording {
                    return only(Act::Record(None));
                }
                return match next_char(i + 1) {
                    Ok(c @ (':' | '/' | '?')) => done(count1, Act::HistoryWindow(c)),
                    Ok(c) if c.is_ascii_alphanumeric() || c == '"' => done(count1, Act::Record(Some(c))),
                    Ok(_) => Parsed::Bad,
                    Err(p) => p,
                };
            }
            '@' => {
                return match next_char(i + 1) {
                    Ok(c) if c.is_ascii_alphanumeric() || matches!(c, '@' | ':' | '"' | '.' | '+' | '*') => done(count1, Act::Play(c)),
                    Ok(_) => Parsed::Bad,
                    Err(p) => p,
                };
            }
            'm' => {
                return match next_char(i + 1) {
                    // Global marks (A–Z) go to the host as a request.
                    Ok(c) if c.is_ascii_alphabetic() || matches!(c, '\'' | '`' | '<' | '>' | '[' | ']') => done(count1, Act::SetMark(c)),
                    Ok(_) => Parsed::Bad,
                    Err(p) => p,
                };
            }
            'z' => {
                let Some(k) = get(i + 1) else { return Parsed::More };
                use super::ScreenPos::*;
                let scroll = match (k.plain_char(), k.code) {
                    (Some('z'), _) => ScrollCmd::Cursor { at: Center, first_non_blank: false },
                    (Some('t'), _) => ScrollCmd::Cursor { at: Top, first_non_blank: false },
                    (Some('b'), _) => ScrollCmd::Cursor { at: Bottom, first_non_blank: false },
                    (Some('.'), _) => ScrollCmd::Cursor { at: Center, first_non_blank: true },
                    (Some('-'), _) => ScrollCmd::Cursor { at: Bottom, first_non_blank: true },
                    (_, KeyCode::Enter) => ScrollCmd::Cursor { at: Top, first_non_blank: true },
                    // Folds (`za` `zc` `zo` `zM` `zR`…) are the editor's.
                    _ => return Parsed::App,
                };
                return done(count1, Act::Scroll(scroll));
            }
            'Z' => {
                return match next_char(i + 1) {
                    Ok('Z') => done(count1, Act::Quit { save: true }),
                    Ok('Q') => done(count1, Act::Quit { save: false }),
                    Ok(_) => Parsed::Bad,
                    Err(p) => p,
                };
            }
            'g' => {
                let Some(k) = get(i + 1) else { return Parsed::More };
                let act = match k.plain_char() {
                    Some('J') => Act::Join { spaces: false },
                    Some('p') => Act::Put { before: false, cursor_after: true },
                    Some('P') => Act::Put { before: true, cursor_after: true },
                    Some('i') => Act::Insert(InsertAt::LastInsert),
                    Some('I') => Act::Insert(InsertAt::Column0),
                    Some('v') => Act::Reselect,
                    Some(';') => Act::ChangeList(-1),
                    Some(',') => Act::ChangeList(1),
                    // `gt` `gT` and the rest of `g` are the app's.
                    _ => return Parsed::App,
                };
                if i + 2 != keys.len() {
                    return Parsed::Bad;
                }
                return done(count1, act);
            }
            // Leaders and everything unbound go to the app.
            _ => return Parsed::App,
        };
        return only(act);
    }
    let act = if key.is_ctrl('v') || key.is_ctrl('q') {
        Act::Visual(VKind::Block)
    } else if key.is_ctrl('r') {
        Act::Redo
    } else if key.is_ctrl('e') {
        Act::Scroll(ScrollCmd::Lines { down: true })
    } else if key.is_ctrl('y') {
        Act::Scroll(ScrollCmd::Lines { down: false })
    } else if key.is_ctrl('d') {
        Act::Scroll(ScrollCmd::HalfPage { down: true })
    } else if key.is_ctrl('u') {
        Act::Scroll(ScrollCmd::HalfPage { down: false })
    } else if key.is_ctrl('f') || key.code == KeyCode::PageDown && !key.ctrl {
        Act::Scroll(ScrollCmd::Page { down: true })
    } else if key.is_ctrl('b') || key.code == KeyCode::PageUp && !key.ctrl {
        Act::Scroll(ScrollCmd::Page { down: false })
    } else if key.is_ctrl('o') {
        Act::JumpList(-1)
    } else if key.is_ctrl('i') {
        Act::JumpList(1)
    } else if key.is_ctrl('a') {
        Act::Increment(1)
    } else if key.is_ctrl('x') {
        Act::Increment(-1)
    } else if key.code == KeyCode::Delete && !key.ctrl {
        Act::Short('x')
    } else if key.code == KeyCode::Escape || key.is_escape() {
        // Escape with nothing pending: the app's (the pane takes focus).
        return if keys.len() == 1 { Parsed::App } else { Parsed::Bad };
    } else {
        // ⌃W, ⌃G, ⌃] and the rest: the app's.
        return Parsed::App;
    };
    only(act)
}

fn parse_visual(keys: &[Key], i: usize, reg: Option<char>, count: Option<usize>) -> Parsed {
    let get = |i: usize| keys.get(i).copied();
    let key = keys[i];
    let done = |act: Act| Parsed::Done(Cmd { reg, count, act });
    if let Some(c) = key.plain_char() {
        match c {
            'i' | 'a' => {
                let Some(k) = get(i + 1) else { return Parsed::More };
                return match k.plain_char().and_then(Object::from_key) {
                    Some(object) => done(Act::SelectObject(object, c == 'i')),
                    None => Parsed::Bad,
                };
            }
            _ => {}
        }
    }
    match parse_motion(keys, i) {
        MotionParse::Done(motion) => return done(Act::Move(motion)),
        MotionParse::More => return Parsed::More,
        MotionParse::Bad => return Parsed::Bad,
        MotionParse::NotMotion => {}
    }
    let only = |act: Act| if i + 1 == keys.len() { done(act) } else { Parsed::Bad };
    if let Some(c) = key.plain_char() {
        let act = match c {
            'x' | 'X' | 's' | 'S' | 'D' | 'C' | 'Y' | 'R' => Act::Short(c),
            'u' => Act::Operate(Op::Lower, Target::Line),
            'U' => Act::Operate(Op::Upper, Target::Line),
            '~' => Act::Operate(Op::Toggle, Target::Line),
            'J' => Act::Join { spaces: true },
            'r' => {
                let Some(k) = get(i + 1) else { return Parsed::More };
                let text = match k.code {
                    KeyCode::Enter => "\n".to_string(),
                    KeyCode::Tab => "\t".to_string(),
                    _ => match k.plain_char() {
                        Some(c) => c.to_string(),
                        None => return Parsed::Bad,
                    },
                };
                return done(Act::ReplaceChar(text));
            }
            'p' => Act::VisualPut { keep_register: false },
            'P' => Act::VisualPut { keep_register: true },
            'o' => Act::SwapEnds { horizontal: false },
            'O' => Act::SwapEnds { horizontal: true },
            'I' => Act::VisualInsert { append: false },
            'A' => Act::VisualInsert { append: true },
            'v' => Act::Visual(VKind::Char),
            'V' => Act::Visual(VKind::Line),
            ':' => Act::CommandLine,
            '/' | '?' => Act::Prompt { forward: c == '/', op: None },
            'g' => {
                let Some(k) = get(i + 1) else { return Parsed::More };
                let act = match k.plain_char() {
                    Some('J') => Act::Join { spaces: false },
                    Some('v') => Act::Reselect,
                    _ => return Parsed::App,
                };
                return if i + 2 == keys.len() { done(act) } else { Parsed::Bad };
            }
            'z' => {
                let Some(k) = get(i + 1) else { return Parsed::More };
                use super::ScreenPos::*;
                let at = match (k.plain_char(), k.code) {
                    (Some('z'), _) => Center,
                    (Some('t'), _) => Top,
                    (Some('b'), _) => Bottom,
                    _ => return Parsed::App,
                };
                return done(Act::Scroll(ScrollCmd::Cursor { at, first_non_blank: false }));
            }
            _ => return Parsed::App,
        };
        return only(act);
    }
    let act = if key.is_escape() {
        Act::Escape
    } else if key.is_ctrl('v') || key.is_ctrl('q') {
        Act::Visual(VKind::Block)
    } else if key.is_ctrl('e') {
        Act::Scroll(ScrollCmd::Lines { down: true })
    } else if key.is_ctrl('y') {
        Act::Scroll(ScrollCmd::Lines { down: false })
    } else if key.is_ctrl('d') {
        Act::Scroll(ScrollCmd::HalfPage { down: true })
    } else if key.is_ctrl('u') {
        Act::Scroll(ScrollCmd::HalfPage { down: false })
    } else if key.is_ctrl('f') || key.code == KeyCode::PageDown {
        Act::Scroll(ScrollCmd::Page { down: true })
    } else if key.is_ctrl('b') || key.code == KeyCode::PageUp {
        Act::Scroll(ScrollCmd::Page { down: false })
    } else if key.code == KeyCode::Delete {
        Act::Short('x')
    } else {
        return Parsed::App;
    };
    only(act)
}

fn parse_count(keys: &[Key], mut i: usize) -> (Option<usize>, usize) {
    let mut count: Option<usize> = None;
    while let Some(c) = keys.get(i).and_then(|k| k.plain_char()) {
        match c.to_digit(10) {
            Some(d) if d > 0 || count.is_some() => {
                count = Some(count.unwrap_or(0).saturating_mul(10).saturating_add(d as usize).min(999_999));
                i += 1;
            }
            _ => break,
        }
    }
    (count, i)
}

fn multiply(a: Option<usize>, b: Option<usize>) -> Option<usize> {
    match (a, b) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or(1).saturating_mul(b.unwrap_or(1)).min(999_999)),
    }
}

enum MotionParse {
    Done(Motion),
    More,
    Bad,
    NotMotion,
}

fn parse_motion(keys: &[Key], i: usize) -> MotionParse {
    let Some(key) = keys.get(i).copied() else { return MotionParse::More };
    let end = |m: Motion, len: usize| if i + len == keys.len() { MotionParse::Done(m) } else { MotionParse::Bad };
    let arg = |m: &dyn Fn(char) -> Motion| match keys.get(i + 1) {
        None => MotionParse::More,
        Some(k) => match k.plain_char() {
            Some(c) if i + 2 == keys.len() => MotionParse::Done(m(c)),
            _ => MotionParse::Bad,
        },
    };
    if key.ctrl && !key.cmd && !key.alt {
        return match key.code {
            KeyCode::Char('h') => end(Motion::Left, 1),
            KeyCode::Char('n' | 'j') => end(Motion::Down, 1),
            KeyCode::Char('p') => end(Motion::Up, 1),
            KeyCode::Char('m') => end(Motion::NextLineStart, 1),
            _ => MotionParse::NotMotion,
        };
    }
    if key.cmd || key.alt {
        return MotionParse::NotMotion;
    }
    let motion = match key.code {
        KeyCode::Left | KeyCode::Backspace => Motion::Left,
        KeyCode::Right => Motion::Right,
        KeyCode::Up => Motion::Up,
        KeyCode::Down => Motion::Down,
        KeyCode::Home => Motion::LineStart,
        KeyCode::End => Motion::LineEnd,
        KeyCode::Enter => Motion::NextLineStart,
        KeyCode::Char(c) => match c {
            'h' => Motion::Left,
            'l' => Motion::Right,
            'j' => Motion::Down,
            'k' => Motion::Up,
            'w' => Motion::WordForward { big: false },
            'W' => Motion::WordForward { big: true },
            'b' => Motion::WordBack { big: false },
            'B' => Motion::WordBack { big: true },
            'e' => Motion::WordEnd { big: false },
            'E' => Motion::WordEnd { big: true },
            '0' => Motion::LineStart,
            '^' => Motion::FirstNonBlank,
            '$' => Motion::LineEnd,
            '|' => Motion::Column,
            '+' => Motion::NextLineStart,
            '-' => Motion::PrevLineStart,
            '_' => Motion::CurrentLine,
            'G' => Motion::Goto { first: false },
            '%' => Motion::Percent,
            ';' => Motion::RepeatFind { reverse: false },
            ',' => Motion::RepeatFind { reverse: true },
            '(' => Motion::SentenceBack,
            ')' => Motion::SentenceForward,
            '{' => Motion::ParagraphBack,
            '}' => Motion::ParagraphForward,
            'H' => Motion::ScreenTop,
            'M' => Motion::ScreenMiddle,
            'L' => Motion::ScreenBottom,
            'n' => Motion::SearchNext { reverse: false },
            'N' => Motion::SearchNext { reverse: true },
            '*' => Motion::SearchWord { forward: true, whole: true },
            '#' => Motion::SearchWord { forward: false, whole: true },
            'f' => return arg(&|ch| Motion::Find { ch, forward: true, till: false }),
            'F' => return arg(&|ch| Motion::Find { ch, forward: false, till: false }),
            't' => return arg(&|ch| Motion::Find { ch, forward: true, till: true }),
            'T' => return arg(&|ch| Motion::Find { ch, forward: false, till: true }),
            '\'' => return arg(&|name| Motion::Mark { name, linewise: true }),
            '`' => return arg(&|name| Motion::Mark { name, linewise: false }),
            'g' => {
                let Some(k) = keys.get(i + 1) else { return MotionParse::More };
                let m = match (k.plain_char(), k.code) {
                    (Some('g'), _) => Motion::Goto { first: true },
                    (Some('_'), _) => Motion::LastNonBlank,
                    (Some('e'), _) => Motion::WordEndBack { big: false },
                    (Some('E'), _) => Motion::WordEndBack { big: true },
                    (Some('j'), _) | (_, KeyCode::Down) => Motion::DisplayDown,
                    (Some('k'), _) | (_, KeyCode::Up) => Motion::DisplayUp,
                    (Some('*'), _) => Motion::SearchWord { forward: true, whole: false },
                    (Some('#'), _) => Motion::SearchWord { forward: false, whole: false },
                    _ => return MotionParse::NotMotion,
                };
                return end(m, 2);
            }
            _ => return MotionParse::NotMotion,
        },
        _ => return MotionParse::NotMotion,
    };
    end(motion, 1)
}
