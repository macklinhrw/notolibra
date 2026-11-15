//! Vim's search patterns, translated to the regular expressions the
//! editor's search uses (`fancy-regex`, which has lookaround, atomic groups,
//! backreferences and `\K`), and the searches `/`, `?`, `n`, `N`, `*`, `#`,
//! `:s`, `:g` and `:sort` run.
//!
//! Supported (`:h pattern`): the four magic levels (`\v` `\m` `\M` `\V`)
//! with Vim's table of which characters are special in each; `\c` `\C`;
//! groups `\(` `\)` and `\%(` `\)`, `\|`, `\&`; the multis `*` `\+` `\=`
//! `\?` `\{n,m}` `\{-n,m}` and `\@=` `\@!` `\@<=` `\@<!` `\@>`; `\zs` and
//! `\ze`; `^` `$` (at a branch's start or end, else literal) and `\_^`
//! `\_$`; `\%^` `\%$` `\%V` `\%#` `\%23l` `\%<23l` `\%>23l` `\%23c` `\%23v`
//! and `\%d123` `\%x2a` `\%u20AC` `\%o40`; `\<` `\>`; `.` `\_.` and `[]`
//! collections (with `\_[]`); the classes `\s \S \d \D \w \W \a \A \l \L
//! \u \U \x \X \o \O \h \H \i \k \f \p` (and their `\_x` forms); `\n \t
//! \e \r \b`; backreferences `\1`–`\9`; and `~`, the last substitute
//! string.
//!
//! How the atoms that a regular expression lacks are done: `\zs` is
//! fancy-regex's `\K`; `\ze`, `\%V`, `\%#` and the line and column atoms are
//! empty marker groups, and a match is kept only if every marker that took
//! part satisfies its condition (a rejected match is retried one character
//! later, so `\%V` constrains where a match starts rather than steering
//! backtracking). Vim's group numbers are mapped onto the regex's, which has
//! the marker groups too. Not supported, with an error naming them: `\%[]`,
//! `\%'m`, `\z(` and the other `\z` items.

use crate::search::SearchQuery;

use super::buf::Buf;

/// A translated pattern.
#[derive(Clone, Debug)]
pub(crate) struct Pattern {
    /// The regular expression, without case flags.
    pub source: String,
    pub case_sensitive: bool,
    pub regex: fancy_regex::Regex,
    /// The regex group of Vim's group `n` at `groups[n - 1]`.
    groups: Vec<usize>,
    /// The `\ze` marker's group.
    ze: Option<usize>,
    /// An empty group at the very start: where the regex match began (with
    /// `\zs` the match itself starts later).
    start_group: Option<usize>,
    /// Marker groups and what must hold where they matched.
    checks: Vec<(usize, Check)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cmp {
    Eq,
    Lt,
    Gt,
}

impl Cmp {
    fn holds(self, value: usize, n: usize) -> bool {
        match self {
            Cmp::Eq => value == n,
            Cmp::Lt => value < n,
            Cmp::Gt => value > n,
        }
    }
}

/// A zero-width condition (`\%V` and friends).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Check {
    /// `\%V`: inside the visual area.
    Visual,
    /// `\%#`: at the cursor.
    Cursor,
    /// `\%23l`: the line (1-based).
    Line(Cmp, usize),
    /// `\%23c`: the byte column (1-based).
    Col(Cmp, usize),
    /// `\%23v`: the screen column (1-based).
    VCol(Cmp, usize),
}

/// The visual area `\%V` matches inside: the current one, or the one `gv`
/// would reselect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Area {
    Chars(usize, usize),
    Lines(usize, usize),
    Block { first: usize, last: usize, left: usize, right: usize, to_end: bool },
}

/// What the zero-width conditions are checked against.
#[derive(Clone, Copy)]
pub(crate) struct Ctx<'a> {
    pub buf: &'a Buf<'a>,
    pub visual: Option<Area>,
    pub cursor: usize,
}

impl Ctx<'_> {
    fn holds(&self, check: Check, pos: usize) -> bool {
        let buf = self.buf;
        let line = buf.line_at(pos);
        match check {
            Check::Visual => match self.visual {
                None => false,
                Some(Area::Chars(a, b)) => pos >= a && pos < b,
                Some(Area::Lines(f, l)) => (f..=l).contains(&line.number),
                Some(Area::Block { first, last, left, right, to_end }) => {
                    let col = buf.col(pos);
                    (first..=last).contains(&line.number) && col >= left && (to_end || col <= right) && pos < line.to.max(line.from + 1)
                }
            },
            Check::Cursor => pos == self.cursor,
            Check::Line(cmp, n) => cmp.holds(line.number, n),
            Check::Col(cmp, n) => cmp.holds(pos - line.from + 1, n),
            Check::VCol(cmp, n) => cmp.holds(buf.col(pos) + 1, n),
        }
    }
}

/// One match: where it starts and ends (after `\zs` and `\ze`), where the
/// regex match itself began, and Vim's groups `\0`–`\9`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    pub start: usize,
    pub end: usize,
    raw_start: usize,
    pub groups: [Option<(usize, usize)>; 10],
}

impl Found {
    pub fn group<'t>(&self, text: &'t str, n: usize) -> &'t str {
        self.groups.get(n).copied().flatten().map_or("", |(a, b)| &text[a..b])
    }

    /// Where the next match may start (after this one, always moving on).
    pub(crate) fn next_from(&self, text: &str) -> usize {
        let mut next = if self.end > self.start { self.end } else { next_char(text, self.end) };
        if next <= self.raw_start {
            next = next_char(text, self.raw_start);
        }
        next
    }
}

impl Pattern {
    /// The query the host highlights matches with.
    pub fn query(&self) -> SearchQuery {
        SearchQuery {
            search: self.source.clone(),
            case_sensitive: self.case_sensitive,
            regexp: true,
            whole_word: false,
            replace: String::new(),
        }
    }

    /// The first match whose regex match starts at or after `from`.
    pub fn find_at(&self, text: &str, from: usize, ctx: &Ctx) -> Option<Found> {
        let mut at = from;
        loop {
            if at > text.len() {
                return None;
            }
            // An error is a backtracking limit: no match rather than a panic.
            let caps = match self.regex.captures_from_pos(text, at) {
                Ok(Some(c)) => c,
                _ => return None,
            };
            let whole = caps.get(0).expect("group 0");
            let raw_start = self.start_group.and_then(|g| caps.get(g)).map_or(whole.start(), |m| m.start());
            let ok = self.checks.iter().all(|&(g, check)| caps.get(g).is_none_or(|m| ctx.holds(check, m.start())));
            if ok {
                let start = whole.start();
                let end = self.ze.and_then(|g| caps.get(g)).map_or(whole.end(), |m| m.start()).max(start);
                let mut groups = [None; 10];
                groups[0] = Some((start, end));
                for (i, &g) in self.groups.iter().take(9).enumerate() {
                    groups[i + 1] = caps.get(g).map(|m| (m.start(), m.end()));
                }
                return Some(Found { start, end, raw_start, groups });
            }
            at = next_char(text, raw_start);
        }
    }

    /// Every match from `from` on, in order.
    pub fn iter<'p>(&'p self, text: &'p str, from: usize, ctx: &'p Ctx<'p>) -> impl Iterator<Item = Found> + 'p {
        let mut at = Some(from);
        std::iter::from_fn(move || {
            let found = self.find_at(text, at?, ctx);
            at = found.as_ref().map(|f| f.next_from(text));
            found
        })
    }
}

fn next_char(text: &str, at: usize) -> usize {
    at + text.get(at..).and_then(|t| t.chars().next()).map_or(1, char::len_utf8)
}

/// An unsupported or invalid pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PatternError(pub String);

fn err<T>(text: impl Into<String>) -> Result<T, PatternError> {
    Err(PatternError(text.into()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Magic {
    Very,
    Default,
    No,
    VeryNo,
}

impl Magic {
    /// Whether `c` (escaped or not) has its special meaning at this level
    /// (`:h /magic`'s table).
    fn special(self, c: char, escaped: bool) -> bool {
        const ALWAYS_ESCAPED: &str = "()|+?={@%<>&";
        match (self, escaped) {
            (_, false) if c == '^' || c == '$' => true,
            (Magic::Very, false) => "()|+?={@%<>&.*[~".contains(c),
            (Magic::Very, true) => false,
            (Magic::Default, false) => ".*[~".contains(c),
            (Magic::Default, true) => ALWAYS_ESCAPED.contains(c),
            (Magic::No | Magic::VeryNo, false) => false,
            (Magic::No | Magic::VeryNo, true) => ALWAYS_ESCAPED.contains(c) || ".*[~".contains(c),
        }
    }
}

struct Frame {
    /// Where the group's `(` is in the output.
    open: usize,
    /// The enclosing branch's start, restored at the `)`.
    outer_branch: usize,
}

#[derive(Default)]
struct Out {
    out: String,
    groups: usize,
    vim_groups: Vec<usize>,
    stack: Vec<Frame>,
    branch_start: usize,
    /// Where the last atom starts, for a multi after it.
    atom: Option<usize>,
    ze: Option<usize>,
    checks: Vec<(usize, Check)>,
}

impl Out {
    fn atom(&mut self, text: &str) {
        self.atom = Some(self.out.len());
        self.out.push_str(text);
    }

    fn literal(&mut self, c: char) {
        self.atom = Some(self.out.len());
        push_literal(&mut self.out, c);
    }

    fn marker(&mut self) -> usize {
        self.groups += 1;
        self.out.push_str("()");
        self.atom = None;
        self.groups
    }

    fn open(&mut self, capture: bool) {
        self.stack.push(Frame { open: self.out.len(), outer_branch: self.branch_start });
        if capture {
            self.groups += 1;
            self.vim_groups.push(self.groups);
            self.out.push('(');
        } else {
            self.out.push_str("(?:");
        }
        self.branch_start = self.out.len();
        self.atom = None;
    }

    fn close(&mut self) -> Result<(), PatternError> {
        let Some(frame) = self.stack.pop() else { return err("E54: Unmatched \\)") };
        self.out.push(')');
        self.branch_start = frame.outer_branch;
        self.atom = Some(frame.open);
        Ok(())
    }

    /// Wraps the last atom (`\@=` and friends).
    fn wrap_atom(&mut self, prefix: &str) -> Result<(), PatternError> {
        let Some(at) = self.atom else { return err("E64: \\@ follows nothing") };
        self.out.insert_str(at, prefix);
        self.out.push(')');
        Ok(())
    }

    fn multi(&mut self, text: &str, c: char) -> Result<(), PatternError> {
        if self.atom.is_none() {
            // Vim: a multi at the start of a branch is the character itself.
            push_literal(&mut self.out, c);
            return Ok(());
        }
        self.out.push_str(text);
        Ok(())
    }
}

/// A class item (`\s`, `\d`…): the set and whether it is negated.
fn class_set(k: char) -> Option<(&'static str, bool, bool)> {
    // (set, negated, letters: unaffected by ignorecase)
    Some(match k {
        's' => (" \\t", false, false),
        'S' => (" \\t", true, false),
        'd' => ("0-9", false, false),
        'D' => ("0-9", true, false),
        'w' => ("0-9A-Za-z_", false, true),
        'W' => ("0-9A-Za-z_", true, true),
        'a' => ("A-Za-z", false, true),
        'A' => ("A-Za-z", true, true),
        'l' => ("a-z", false, true),
        'L' => ("a-z", true, true),
        'u' => ("A-Z", false, true),
        'U' => ("A-Z", true, true),
        'x' => ("0-9A-Fa-f", false, true),
        'X' => ("0-9A-Fa-f", true, true),
        'o' => ("0-7", false, false),
        'O' => ("0-7", true, false),
        'h' => ("A-Za-z_", false, true),
        'H' => ("A-Za-z_", true, true),
        // Keyword and identifier characters: words in any script.
        'i' | 'k' => ("\\w", false, false),
        'I' | 'K' => ("\\w&&[^0-9]", false, false),
        'f' => (" \\t", true, false),
        'F' => (" \\t0-9", true, false),
        'p' => ("\\x00-\\x1f", true, false),
        'P' => ("\\x00-\\x1f0-9", true, false),
        _ => return None,
    })
}

fn class_text(k: char, newline: bool) -> Option<String> {
    let (set, negated, letters) = class_set(k)?;
    let body = match (negated, newline) {
        (true, false) => format!("[^{set}\\n]"),
        (true, true) => format!("[^{set}]"),
        (false, false) => format!("[{set}]"),
        (false, true) => format!("[{set}\\n]"),
    };
    // `:h /\l`: 'ignorecase' doesn't apply to character classes.
    Some(if letters { format!("(?-i:{body})") } else { body })
}

/// A `[]` collection from `chars[i]` (just past the `[`). `None` when it
/// isn't closed (then `[` is literal).
fn collection(chars: &[char], mut i: usize, newline: bool) -> Option<(String, usize)> {
    let mut body = String::new();
    let negated = chars.get(i) == Some(&'^');
    if negated {
        body.push('^');
        i += 1;
    }
    if chars.get(i) == Some(&']') {
        body.push_str("\\]");
        i += 1;
    }
    loop {
        let &c = chars.get(i)?;
        i += 1;
        match c {
            ']' => break,
            '\\' => {
                let &n = chars.get(i)?;
                i += 1;
                match n {
                    'e' => body.push_str("\\x1b"),
                    't' => body.push_str("\\t"),
                    'r' => body.push_str("\\r"),
                    'n' => body.push_str("\\n"),
                    'b' => body.push_str("\\x08"),
                    '\\' | ']' | '^' | '-' => {
                        body.push('\\');
                        body.push(n);
                    }
                    'd' | 'o' | 'x' | 'u' | 'U' => {
                        let (ch, used) = numeric_char(n, &chars[i..])?;
                        i += used;
                        push_literal(&mut body, ch);
                    }
                    _ => {
                        // A backslash before anything else is itself.
                        body.push_str("\\\\");
                        i -= 1;
                    }
                }
            }
            '[' if chars.get(i) == Some(&':') => {
                let rest: String = chars[i..].iter().collect();
                let end = rest.find(":]")?;
                body.push('[');
                body.push_str(&rest[..end + 2]);
                i += rest[..end + 2].chars().count();
            }
            '[' | '&' | '~' => {
                body.push('\\');
                body.push(c);
            }
            _ => body.push(c),
        }
    }
    if negated && !newline {
        // Vim matches within lines: a negated collection never takes "\n".
        body.push_str("\\n");
    } else if !negated && newline {
        body.push_str("\\n");
    }
    Some((format!("[{body}]"), i))
}

/// `\%d123`, `\%x2a`, `\%u20AC`, `\%U…`, `\%o40`: the character and the
/// digits used.
fn numeric_char(kind: char, rest: &[char]) -> Option<(char, usize)> {
    let (radix, max) = match kind {
        'd' => (10, 10),
        'o' => (8, 11),
        'x' => (16, 2),
        'u' => (16, 4),
        'U' => (16, 8),
        _ => return None,
    };
    let digits: String = rest.iter().take(max).take_while(|c| c.is_digit(radix)).collect();
    if digits.is_empty() {
        return None;
    }
    let value = u32::from_str_radix(&digits, radix).ok()?;
    Some((char::from_u32(value)?, digits.chars().count()))
}

/// Translates Vim pattern `pattern`. `ignore_case` and `smart_case` are
/// Vim's options: with both, a pattern with a capital letter matches case.
/// `last_replacement` is what `~` matches.
pub(crate) fn translate(
    pattern: &str,
    ignore_case: bool,
    smart_case: bool,
    last_replacement: Option<&str>,
) -> Result<Pattern, PatternError> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut t = Out::default();
    let mut start_group = None;
    if pattern.contains("zs") || pattern.contains('%') {
        start_group = Some(t.marker());
        t.branch_start = t.out.len();
    }
    let mut case: Option<bool> = None;
    let mut has_upper = false;
    let mut magic = Magic::Default;
    let mut i = 0;
    // Whether what follows `chars[j..]` ends a branch (for `$`).
    let ends_branch = |j: usize, magic: Magic| -> bool {
        match chars.get(j) {
            None => true,
            Some('\\') => {
                matches!(chars.get(j + 1), Some('|' | ')' | '&' | 'n')) && magic != Magic::Very || matches!(chars.get(j + 1), Some('n'))
            }
            Some('|' | ')' | '&') => magic == Magic::Very,
            _ => false,
        }
    };
    while i < chars.len() {
        let c = chars[i];
        let (escaped, ch) = if c == '\\' {
            match chars.get(i + 1) {
                Some(&n) => {
                    i += 2;
                    (true, n)
                }
                None => {
                    i += 1;
                    t.literal('\\');
                    continue;
                }
            }
        } else {
            i += 1;
            (false, c)
        };
        if escaped && (ch.is_ascii_alphanumeric() || ch == '_') {
            match ch {
                'c' => case = Some(false),
                'C' => case = Some(true),
                'v' => magic = Magic::Very,
                'm' => magic = Magic::Default,
                'M' => magic = Magic::No,
                'V' => magic = Magic::VeryNo,
                'z' => match chars.get(i) {
                    Some('s') => {
                        i += 1;
                        t.out.push_str("\\K");
                        t.atom = None;
                    }
                    Some('e') => {
                        i += 1;
                        t.ze = Some(t.marker());
                    }
                    other => {
                        return err(format!(
                            "\\z{} is not supported (only \\zs and \\ze)",
                            other.map(|c| c.to_string()).unwrap_or_default()
                        ));
                    }
                },
                '1'..='9' => {
                    let n = ch as usize - '0' as usize;
                    let Some(&g) = t.vim_groups.get(n - 1) else { return err(format!("E65: Illegal back reference \\{n}")) };
                    t.atom(&format!("\\{g}"));
                }
                'n' => t.atom("\\n"),
                't' => t.atom("\\t"),
                'e' => t.atom("\\x1b"),
                'r' => t.atom("\\r"),
                'b' => t.atom("\\x08"),
                '_' => {
                    let Some(&k) = chars.get(i) else { return err("E63: invalid use of \\_") };
                    i += 1;
                    match k {
                        '.' => t.atom("(?s:.)"),
                        '^' => {
                            t.out.push('^');
                            t.atom = None;
                        }
                        '$' => {
                            t.out.push('$');
                            t.atom = None;
                        }
                        '[' => match collection(&chars, i, true) {
                            Some((class, next)) => {
                                i = next;
                                t.atom(&class);
                            }
                            None => return err("E769: Missing ] after \\_["),
                        },
                        k => match class_text(k, true) {
                            Some(class) => t.atom(&class),
                            None => return err(format!("E63: invalid use of \\_{k}")),
                        },
                    }
                }
                k => match class_text(k, false) {
                    Some(class) => t.atom(&class),
                    // Unknown letters after a backslash are the letter.
                    None => t.literal(k),
                },
            }
            continue;
        }
        if !magic.special(ch, escaped) {
            if !escaped && ch.is_uppercase() {
                has_upper = true;
            }
            t.literal(ch);
            continue;
        }
        match ch {
            '^' => {
                if t.out.len() == t.branch_start {
                    t.out.push('^');
                    t.atom = None;
                } else {
                    t.literal('^');
                }
            }
            '$' => {
                if ends_branch(i, magic) {
                    t.out.push('$');
                    t.atom = None;
                } else {
                    t.literal('$');
                }
            }
            '.' => t.atom("."),
            '[' => match collection(&chars, i, false) {
                Some((class, next)) => {
                    i = next;
                    t.atom(&class);
                }
                None => t.literal('['),
            },
            '~' => match last_replacement {
                Some(rep) => {
                    t.atom = Some(t.out.len());
                    t.out.push_str("(?:");
                    for c in rep.chars() {
                        push_literal(&mut t.out, c);
                    }
                    t.out.push(')');
                }
                None => return err("E33: No previous substitute regular expression"),
            },
            '(' => t.open(true),
            ')' => t.close()?,
            '|' => {
                t.out.push('|');
                t.branch_start = t.out.len();
                t.atom = None;
            }
            '&' => {
                // `a\&b`: b, where a also matches.
                let at = t.branch_start;
                t.out.insert_str(at, "(?=");
                t.out.push(')');
                t.atom = None;
            }
            '*' => t.multi("*", '*')?,
            '+' => t.multi("+", '+')?,
            '=' | '?' => t.multi("?", ch)?,
            '{' => {
                let mut lazy = false;
                if chars.get(i) == Some(&'-') {
                    i += 1;
                    lazy = true;
                }
                let mut body = String::new();
                while let Some(&d) = chars.get(i) {
                    if d.is_ascii_digit() || d == ',' {
                        body.push(d);
                        i += 1;
                    } else {
                        break;
                    }
                }
                if chars.get(i) == Some(&'\\') {
                    i += 1;
                }
                if chars.get(i) != Some(&'}') {
                    return err("E554: unclosed \\{");
                }
                i += 1;
                if body.is_empty() {
                    body.push_str("0,");
                } else if body.starts_with(',') {
                    body.insert(0, '0');
                }
                let text = format!("{{{body}}}{}", if lazy { "?" } else { "" });
                t.multi(&text, '{')?;
            }
            '@' => {
                while chars.get(i).is_some_and(|c| c.is_ascii_digit()) {
                    i += 1;
                }
                let prefix = match (chars.get(i), chars.get(i + 1)) {
                    (Some('='), _) => {
                        i += 1;
                        "(?="
                    }
                    (Some('!'), _) => {
                        i += 1;
                        "(?!"
                    }
                    (Some('>'), _) => {
                        i += 1;
                        "(?>"
                    }
                    (Some('<'), Some('=')) => {
                        i += 2;
                        "(?<="
                    }
                    (Some('<'), Some('!')) => {
                        i += 2;
                        "(?<!"
                    }
                    _ => return err("E64: \\@ needs = ! > <= or <!"),
                };
                t.wrap_atom(prefix)?;
                t.atom = None;
            }
            '<' | '>' => {
                t.out.push_str("\\b");
                t.atom = None;
            }
            '%' => {
                let Some(&k) = chars.get(i) else { return err("E71: Invalid character after \\%") };
                i += 1;
                match k {
                    '(' => t.open(false),
                    '^' => {
                        t.out.push_str("\\A");
                        t.atom = None;
                    }
                    '$' => {
                        t.out.push_str("\\z");
                        t.atom = None;
                    }
                    'V' => {
                        let g = t.marker();
                        t.checks.push((g, Check::Visual));
                    }
                    '#' => {
                        let g = t.marker();
                        t.checks.push((g, Check::Cursor));
                    }
                    'd' | 'o' | 'x' | 'u' | 'U' => {
                        let Some((c, used)) = numeric_char(k, &chars[i..]) else {
                            return err(format!("E678: Invalid character after \\%{k}"));
                        };
                        i += used;
                        t.literal(c);
                    }
                    '[' => return err("\\%[] (optional sequence) is not supported; see docs/native-editor.md → Vim engine"),
                    '\'' => return err("\\%'m (mark position) is not supported; see docs/native-editor.md → Vim engine"),
                    _ => {
                        let mut j = i - 1;
                        let cmp = match chars.get(j) {
                            Some('<') => {
                                j += 1;
                                Cmp::Lt
                            }
                            Some('>') => {
                                j += 1;
                                Cmp::Gt
                            }
                            _ => Cmp::Eq,
                        };
                        let digits: String = chars[j..].iter().take_while(|c| c.is_ascii_digit()).collect();
                        j += digits.len();
                        let n: usize = digits.parse().map_err(|_| PatternError(format!("E71: Invalid character after \\%: {k}")))?;
                        let check = match chars.get(j) {
                            Some('l') => Check::Line(cmp, n),
                            Some('c') => Check::Col(cmp, n),
                            Some('v') => Check::VCol(cmp, n),
                            _ => return err(format!("E71: Invalid character after \\%: {k}")),
                        };
                        i = j + 1;
                        let g = t.marker();
                        t.checks.push((g, check));
                    }
                }
            }
            other => t.literal(other),
        }
    }
    if !t.stack.is_empty() {
        return err("E54: Unmatched \\(");
    }
    let case_sensitive = case.unwrap_or(!ignore_case || smart_case && has_upper);
    let flags = if case_sensitive { "(?m)" } else { "(?mi)" };
    let regex = fancy_regex::Regex::new(&format!("{flags}{}", t.out)).map_err(|e| PatternError(format!("invalid pattern: {e}")))?;
    Ok(Pattern { source: t.out, case_sensitive, regex, groups: t.vim_groups, ze: t.ze, start_group, checks: t.checks })
}

fn push_literal(out: &mut String, c: char) {
    if "\\.+*?()|[]{}^$".contains(c) {
        out.push('\\');
    }
    out.push(c);
}

/// A literal word for `*` and `#`: escaped, between word boundaries when
/// it is made of keyword characters (`whole`).
pub(crate) fn word_pattern(word: &str, whole: bool) -> String {
    let mut out = String::new();
    if whole {
        out.push_str("\\<");
    }
    for c in word.chars() {
        if "\\.*[]~/^$".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    if whole {
        out.push_str("\\>");
    }
    out
}

/// A match found by [`search`]: its start and end, and whether the search
/// wrapped around the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Hit {
    pub start: usize,
    pub end: usize,
    pub wrapped: bool,
}

/// Searches `text` from `pos`, forward or backward, wrapping once (Vim's
/// `wrapscan`). `by_end`: a match counts from its last character, as with
/// an `e` offset (Vim's `SEARCH_END`).
pub(crate) fn search(pattern: &Pattern, ctx: &Ctx, pos: usize, forward: bool, by_end: bool) -> Option<Hit> {
    let text = ctx.buf.text;
    let key =
        |f: &Found| if by_end && f.end > f.start { f.end - text[..f.end].chars().next_back().map_or(0, char::len_utf8) } else { f.start };
    let hit = |f: &Found, wrapped: bool| Hit { start: f.start, end: f.end, wrapped };
    if forward {
        // From the cursor's line start, so a match that begins before the
        // cursor but starts (after `\zs`) beyond it is found.
        let line_start = text[..pos.min(text.len())].rfind('\n').map_or(0, |i| i + 1);
        if let Some(f) = pattern.iter(text, line_start, ctx).find(|f| key(f) > pos) {
            return Some(hit(&f, false));
        }
        pattern.iter(text, 0, ctx).next().filter(|f| key(f) <= pos).map(|f| hit(&f, true))
    } else {
        let mut before = None;
        let mut last = None;
        for f in pattern.iter(text, 0, ctx) {
            if key(&f) < pos {
                before = Some(f.clone());
            }
            last = Some(f);
        }
        if let Some(f) = before {
            return Some(hit(&f, false));
        }
        last.filter(|f| key(f) >= pos).map(|f| hit(&f, true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, EditorState};

    fn src(p: &str) -> String {
        translate(p, false, false, None).unwrap().source
    }

    fn matches(p: &str, text: &str) -> Vec<String> {
        let state = EditorState::new(text, Config::bare());
        let buf = Buf::new(&state);
        let ctx = Ctx { buf: &buf, visual: None, cursor: 0 };
        let pattern = translate(p, false, false, Some("REP")).unwrap();
        pattern.iter(text, 0, &ctx).map(|f| text[f.start..f.end].to_string()).collect()
    }

    #[test]
    fn translates_magic() {
        assert_eq!(src("a\\(b\\|c\\)\\+"), "a(b|c)+");
        assert_eq!(src("(x)+?"), "\\(x\\)\\+\\?");
        assert_eq!(src("\\<foo\\>"), "\\bfoo\\b");
        assert_eq!(src("a\\{2,3}"), "a{2,3}");
        assert_eq!(src("\\v(a|b)+"), "(a|b)+");
        assert_eq!(src("\\Va.b"), "a\\.b");
        assert!(translate("Foo", true, true, None).unwrap().case_sensitive);
        assert!(!translate("foo", true, true, None).unwrap().case_sensitive);
        assert!(translate("foo\\C", true, true, None).unwrap().case_sensitive);
        assert!(translate("a\\%[bc]", false, false, None).is_err());
        assert!(translate("a~", false, false, None).is_err(), "~ needs a previous substitute");
    }

    #[test]
    fn atoms_beyond_regular_expressions() {
        assert_eq!(matches("foo\\zsbar", "foobar bar foobar"), ["bar", "bar"]);
        assert_eq!(matches("foo\\zebar", "foobar foo foobar"), ["foo", "foo"]);
        assert_eq!(matches("\\(foo\\)\\@<=bar", "foobar xbar"), ["bar"]);
        assert_eq!(matches("\\(foo\\)\\@<!bar", "foobar xbar"), ["bar"]);
        assert_eq!(matches("foo\\(bar\\)\\@=", "foobar foox"), ["foo"]);
        assert_eq!(matches("foo\\(bar\\)\\@!", "foobar foox"), ["foo"]);
        assert_eq!(matches("\\%(ab\\)\\+", "ababx"), ["abab"]);
        assert_eq!(matches("\\%^a", "a a\na"), ["a"]);
        assert_eq!(matches("a\\%$", "a a\na"), ["a"]);
        assert_eq!(matches("x~", "xREP xrep"), ["xREP"]);
        assert_eq!(matches("\\%2lx", "x\nx\nx"), ["x"]);
        assert_eq!(matches("\\%>1lx", "x\nx\nx").len(), 2);
        assert_eq!(matches("\\%2cx", "xx\nxx"), ["x", "x"]);
        assert_eq!(matches("\\v<(\\w+)\\s+\\1>", "the the cat"), ["the the"]);
        assert_eq!(matches("a\\s", "a\nb a b"), ["a "], "\\s is a space or tab, not a line break");
        assert_eq!(matches("[^x]", "a\n"), ["a"], "a negated collection doesn't take the line break");
        assert_eq!(matches("\\_[^x]", "a\n"), ["a", "\n"]);
        assert_eq!(matches(".*Bob\\&.*Al", "Al and Bob"), ["Al"]);
        assert_eq!(matches("a$b", "a$b"), ["a$b"], "$ inside a branch is literal");
        assert_eq!(matches("日\\zs本", "日本語"), ["本"]);
        assert_eq!(matches("\\%u65e5", "日本"), ["日"]);
    }

    #[test]
    fn searches_wrap() {
        let state = EditorState::new("ab cd ab", Config::bare());
        let buf = Buf::new(&state);
        let ctx = Ctx { buf: &buf, visual: None, cursor: 0 };
        let p = translate("ab", false, false, None).unwrap();
        let at = |pos, forward| search(&p, &ctx, pos, forward, false).map(|h| (h.start, h.wrapped));
        assert_eq!(at(0, true), Some((6, false)));
        assert_eq!(at(6, true), Some((0, true)));
        assert_eq!(at(6, false), Some((0, false)));
        assert_eq!(at(0, false), Some((6, true)));
        // A `\zs` match whose regex match begins before the cursor.
        let state = EditorState::new("foobar foobar", Config::bare());
        let buf = Buf::new(&state);
        let ctx = Ctx { buf: &buf, visual: None, cursor: 0 };
        let p = translate("foo\\zsbar", false, false, None).unwrap();
        assert_eq!(search(&p, &ctx, 1, true, false).map(|h| h.start), Some(3));
    }
}
