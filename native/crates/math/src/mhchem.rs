//! KaTeX's mhchem extension (`\ce`, `\pu`): the pure part of `chemParse` in
//! `katex/contrib/mhchem/mhchem.js` (KaTeX 0.18.7, mhchem 3.3.0), i.e.
//! `texify.go(mhchemParser.go(str, stateMachine))`. The caller rebuilds the
//! argument string from tokens (the loop at the top of `chemParse`) and parses
//! the returned TeX.
//!
//! The JS regexes (lookaheads included) run on a small backtracking matcher
//! ([`rx`]) with JS semantics (`\s`, `.`, greedy quantifiers, capture groups).
//! Strings are handled as Unicode scalar values, not UTF-16 code units, which
//! only differs from JS where JS would split a surrogate pair (an astral
//! character directly after `^`/`_`, or one matched by `.`/`[^…]` next to a
//! pattern boundary); those inputs make mhchem.js emit lone surrogates.
//!
//! Port of code under these notices:
//!
//! ```text
//! KaTeX mhchem.js
//! This file implements a KaTeX version of mhchem version 3.3.0.
//! It is adapted from MathJax/extensions/TeX/mhchem.js
//! This code, as other KaTeX code, is released under the MIT license.
//!
//! MathJax/extensions/TeX/mhchem.js
//! Implements the \ce command for handling chemical formulas
//! from the mhchem LaTeX package.
//!
//! Copyright (c) 2011-2015 The MathJax Consortium
//! Copyright (c) 2015-2018 Martin Hensel
//!
//! Licensed under the Apache License, Version 2.0 (the "License");
//! you may not use this file except in compliance with the License.
//! You may obtain a copy of the License at
//!
//!     http://www.apache.org/licenses/LICENSE-2.0
//!
//! Unless required by applicable law or agreed to in writing, software
//! distributed under the License is distributed on an "AS IS" BASIS,
//! WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
//! See the License for the specific language governing permissions and
//! limitations under the License.
//! ```

use std::collections::HashMap;
use std::sync::OnceLock;

/// Expansion of the `\tripledash` macro that mhchem.js defines (used by `\bond{~…}`).
pub const TRIPLEDASH: &str = r"{\vphantom{-}\raisebox{2.56mu}{$\mkern2mu\tiny\text{-}\mkern1mu\text{-}\mkern1mu\text{-}\mkern2mu$}}";

/// `mhchem.js` `chemParse` after argument reconstruction: the TeX that `\ce{…}` (machine "ce") or `\pu{…}` (machine "pu") expands to.
pub fn chem_parse(input: &str, machine: &str) -> Result<String, String> {
    let parsed = go(input, machine)?;
    tex_go(&parsed, false)
}

type R<T> = Result<T, String>;

const BUG_T: &str = "mhchem bug T. Please report.";
const BUG_U: &str = "mhchem bug U. Please report.";
const EXTRA_CLOSE: &str = "Extra close brace or missing open brace";

/// JS `\s` (WhiteSpace and LineTerminator); also what `String.prototype.trim` strips.
fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// JS truthiness of an optional string buffer field.
fn t(o: &Option<String>) -> bool {
    o.as_deref().is_some_and(|s| !s.is_empty())
}

/// `buffer.x = (buffer.x || "") + m`.
fn app(f: &mut Option<String>, m: &str) {
    let mut s = f.take().unwrap_or_default();
    s.push_str(m);
    *f = Some(s);
}

fn opt_str(o: &Option<String>) -> &str {
    o.as_deref().unwrap_or("")
}

// ------------------------------------------------------------------ data model

/// A pattern match (`match_` result): a string, or an array of (possibly undefined) strings.
#[derive(Clone, Debug)]
enum M {
    S(String),
    A(Vec<Option<String>>),
}

impl M {
    /// JS `"" + m`.
    fn s(&self) -> String {
        match self {
            M::S(s) => s.clone(),
            M::A(v) => v
                .iter()
                .map(|x| x.clone().unwrap_or_default())
                .collect::<Vec<_>>()
                .join(","),
        }
    }
    /// JS `m[i]` (a character when `m` is a string).
    fn at(&self, i: usize) -> Option<String> {
        match self {
            M::A(v) => v.get(i).cloned().flatten(),
            M::S(s) => s.chars().nth(i).map(String::from),
        }
    }
}

/// `ParserOutput`: a raw TeX string or a typed node for `texify._go2`.
#[derive(Clone, Debug)]
enum O {
    S(String),
    Five(Box<Five>),
    /// Payload-free node (`{ type_: "hyphen" }` …).
    T(&'static str),
    /// Node with a string `p1` (`rm`, `text`, `bond` kind, `operator` kind, `color0` …).
    P(&'static str, String),
    /// `state of aggregation` (subscript) with parsed `p1`.
    L(&'static str, Vec<O>),
    /// Two parsed parts: `frac-ce`, `overset`, `underset`, `underbrace`, `pu-frac`.
    L2(&'static str, Vec<O>, Vec<O>),
    Frac(String, String),
    Color(String, Vec<O>),
    Arrow(String, Vec<O>, Vec<O>),
}

/// The `chemfive` node.
#[derive(Clone, Debug)]
struct Five {
    a: Vec<O>,
    b: Vec<O>,
    p: Vec<O>,
    o: Vec<O>,
    q: Vec<O>,
    d: Vec<O>,
    dtype: Option<&'static str>,
}

/// mhchemParser.go's `buffer`.
#[derive(Default)]
struct Buf {
    a: Option<String>,
    b: Option<String>,
    p: Option<String>,
    o: Option<String>,
    q: Option<String>,
    d: Option<String>,
    r: Option<String>,
    rdt: Option<String>,
    rd: Option<String>,
    rqt: Option<String>,
    rq: Option<String>,
    text: Option<String>,
    rm: Option<String>,
    dtype: Option<&'static str>,
    sb: bool,
    begins_with_bond: bool,
    paren: i32,
}

impl Buf {
    /// `for (p in buffer) if (p !== 'parenthesisLevel' && p !== 'beginsWithBond') delete buffer[p]`.
    fn clear_keep(&mut self) {
        let (paren, bond) = (self.paren, self.begins_with_bond);
        *self = Buf {
            paren,
            begins_with_bond: bond,
            ..Buf::default()
        };
    }
    /// `for (p in buffer) delete buffer[p]`.
    fn clear(&mut self) {
        *self = Buf::default();
    }
}

// ------------------------------------------------------------------ state machines

/// An action's `option`.
#[derive(Clone, Copy)]
enum Opt {
    N,
    Os(&'static str),
    Oi(u8),
    Ob(bool),
}
use Opt::*;

/// A transition `task`.
struct Task {
    acts: &'static [(&'static str, Opt)],
    next: &'static str,
    revisit: bool,
    cont: bool,
}

/// `{ 'pattern|…': { 'state|…': task } }` as passed to `createTransitions`.
type Def = [(&'static str, &'static [(&'static str, Task)])];

macro_rules! t {
    ([$($a:expr),* $(,)?]) => { Task { acts: &[$($a),*], next: "", revisit: false, cont: false } };
    ([$($a:expr),* $(,)?], $n:expr) => { Task { acts: &[$($a),*], next: $n, revisit: false, cont: false } };
    ([$($a:expr),* $(,)?], $n:expr, $rv:expr, $tc:expr) => { Task { acts: &[$($a),*], next: $n, revisit: $rv, cont: $tc } };
}

static CE: &Def = &[
    ("empty", &[("*", t!([("output", N)]))]),
    (
        "else",
        &[("0|1|2", t!([("beginsWithBond=false", N)], "", true, true))],
    ),
    ("oxidation$", &[("0", t!([("oxidation-output", N)]))]),
    (
        "CMT",
        &[
            ("r", t!([("rdt=", N)], "rt")),
            ("rd", t!([("rqt=", N)], "rdt")),
        ],
    ),
    (
        "arrowUpDown",
        &[(
            "0|1|2|as",
            t!([("sb=false", N), ("output", N), ("operator", N)], "1"),
        )],
    ),
    (
        "uprightEntities",
        &[("0|1|2", t!([("o=", N), ("output", N)], "1"))],
    ),
    ("orbital", &[("0|1|2|3", t!([("o=", N)], "o"))]),
    (
        "->",
        &[
            ("0|1|2|3", t!([("r=", N)], "r")),
            ("a|as", t!([("output", N), ("r=", N)], "r")),
            ("*", t!([("output", N), ("r=", N)], "r")),
        ],
    ),
    (
        "+",
        &[
            ("o", t!([("d= kv", N)], "d")),
            ("d|D", t!([("d=", N)], "d")),
            ("q", t!([("d=", N)], "qd")),
            ("qd|qD", t!([("d=", N)], "qd")),
            ("dq", t!([("output", N), ("d=", N)], "d")),
            (
                "3",
                t!([("sb=false", N), ("output", N), ("operator", N)], "0"),
            ),
        ],
    ),
    ("amount", &[("0|2", t!([("a=", N)], "a"))]),
    (
        "pm-operator",
        &[(
            "0|1|2|a|as",
            t!(
                [("sb=false", N), ("output", N), ("operator", Os("\\pm"))],
                "0"
            ),
        )],
    ),
    (
        "operator",
        &[(
            "0|1|2|a|as",
            t!([("sb=false", N), ("output", N), ("operator", N)], "0"),
        )],
    ),
    (
        "-$",
        &[
            ("o|q", t!([("charge or bond", N), ("output", N)], "qd")),
            ("d", t!([("d=", N)], "d")),
            ("D", t!([("output", N), ("bond", Os("-"))], "3")),
            ("q", t!([("d=", N)], "qd")),
            ("qd", t!([("d=", N)], "qd")),
            ("qD|dq", t!([("output", N), ("bond", Os("-"))], "3")),
        ],
    ),
    (
        "-9",
        &[("3|o", t!([("output", N), ("insert", Os("hyphen"))], "3"))],
    ),
    (
        "- orbital overlap",
        &[
            ("o", t!([("output", N), ("insert", Os("hyphen"))], "2")),
            ("d", t!([("output", N), ("insert", Os("hyphen"))], "2")),
        ],
    ),
    (
        "-",
        &[
            (
                "0|1|2",
                t!(
                    [
                        ("output", Oi(1)),
                        ("beginsWithBond=true", N),
                        ("bond", Os("-"))
                    ],
                    "3"
                ),
            ),
            ("3", t!([("bond", Os("-"))])),
            ("a", t!([("output", N), ("insert", Os("hyphen"))], "2")),
            ("as", t!([("output", Oi(2)), ("bond", Os("-"))], "3")),
            ("b", t!([("b=", N)])),
            ("o", t!([("- after o/d", Ob(false))], "2")),
            ("q", t!([("- after o/d", Ob(false))], "2")),
            ("d|qd|dq", t!([("- after o/d", Ob(true))], "2")),
            ("D|qD|p", t!([("output", N), ("bond", Os("-"))], "3")),
        ],
    ),
    ("amount2", &[("1|3", t!([("a=", N)], "a"))]),
    (
        "letters",
        &[
            ("0|1|2|3|a|as|b|p|bp|o", t!([("o=", N)], "o")),
            ("q|dq", t!([("output", N), ("o=", N)], "o")),
            ("d|D|qd|qD", t!([("o after d", N)], "o")),
        ],
    ),
    (
        "digits",
        &[
            ("o", t!([("q=", N)], "q")),
            ("d|D", t!([("q=", N)], "dq")),
            ("q", t!([("output", N), ("o=", N)], "o")),
            ("a", t!([("o=", N)], "o")),
        ],
    ),
    ("space A", &[("b|p|bp", t!([]))]),
    (
        "space",
        &[
            ("a", t!([], "as")),
            ("0", t!([("sb=false", N)])),
            ("1|2", t!([("sb=true", N)])),
            ("r|rt|rd|rdt|rdq", t!([("output", N)], "0")),
            ("*", t!([("output", N), ("sb=true", N)], "1")),
        ],
    ),
    (
        "1st-level escape",
        &[
            (
                "1|2",
                t!([("output", N), ("insert+p1", Os("1st-level escape"))]),
            ),
            (
                "*",
                t!([("output", N), ("insert+p1", Os("1st-level escape"))], "0"),
            ),
        ],
    ),
    (
        "[(...)]",
        &[
            ("r|rt", t!([("rd=", N)], "rd")),
            ("rd|rdt", t!([("rq=", N)], "rdq")),
        ],
    ),
    (
        "...",
        &[
            (
                "o|d|D|dq|qd|qD",
                t!([("output", N), ("bond", Os("..."))], "3"),
            ),
            (
                "*",
                t!([("output", Oi(1)), ("insert", Os("ellipsis"))], "1"),
            ),
        ],
    ),
    (
        ". |* ",
        &[(
            "*",
            t!([("output", N), ("insert", Os("addition compound"))], "1"),
        )],
    ),
    (
        "state of aggregation $",
        &[("*", t!([("output", N), ("state of aggregation", N)], "1"))],
    ),
    (
        "{[(",
        &[
            (
                "a|as|o",
                t!([("o=", N), ("output", N), ("parenthesisLevel++", N)], "2"),
            ),
            (
                "0|1|2|3",
                t!([("o=", N), ("output", N), ("parenthesisLevel++", N)], "2"),
            ),
            (
                "*",
                t!(
                    [
                        ("output", N),
                        ("o=", N),
                        ("output", N),
                        ("parenthesisLevel++", N)
                    ],
                    "2"
                ),
            ),
        ],
    ),
    (
        ")]}",
        &[
            (
                "0|1|2|3|b|p|bp|o",
                t!([("o=", N), ("parenthesisLevel--", N)], "o"),
            ),
            (
                "a|as|d|D|q|qd|qD|dq",
                t!([("output", N), ("o=", N), ("parenthesisLevel--", N)], "o"),
            ),
        ],
    ),
    (", ", &[("*", t!([("output", N), ("comma", N)], "0"))]),
    ("^_", &[("*", t!([]))]),
    (
        "^{(...)}|^($...$)",
        &[
            ("0|1|2|as", t!([("b=", N)], "b")),
            ("p", t!([("b=", N)], "bp")),
            ("3|o", t!([("d= kv", N)], "D")),
            ("q", t!([("d=", N)], "qD")),
            ("d|D|qd|qD|dq", t!([("output", N), ("d=", N)], "D")),
        ],
    ),
    (
        "^a|^\\x{}{}|^\\x{}|^\\x|'",
        &[
            ("0|1|2|as", t!([("b=", N)], "b")),
            ("p", t!([("b=", N)], "bp")),
            ("3|o", t!([("d= kv", N)], "d")),
            ("q", t!([("d=", N)], "qd")),
            ("d|qd|D|qD", t!([("d=", N)])),
            ("dq", t!([("output", N), ("d=", N)], "d")),
        ],
    ),
    (
        "_{(state of aggregation)}$",
        &[("d|D|q|qd|qD|dq", t!([("output", N), ("q=", N)], "q"))],
    ),
    (
        "_{(...)}|_($...$)|_9|_\\x{}{}|_\\x{}|_\\x",
        &[
            ("0|1|2|as", t!([("p=", N)], "p")),
            ("b", t!([("p=", N)], "bp")),
            ("3|o", t!([("q=", N)], "q")),
            ("d|D", t!([("q=", N)], "dq")),
            ("q|qd|qD|dq", t!([("output", N), ("q=", N)], "q")),
        ],
    ),
    (
        "=<>",
        &[(
            "0|1|2|3|a|as|o|q|d|D|qd|qD|dq",
            t!([("output", Oi(2)), ("bond", N)], "3"),
        )],
    ),
    (
        "#",
        &[(
            "0|1|2|3|a|as|o",
            t!([("output", Oi(2)), ("bond", Os("#"))], "3"),
        )],
    ),
    ("{}", &[("*", t!([("output", Oi(1))], "1"))]),
    (
        "{...}",
        &[
            ("0|1|2|3|a|as|b|p|bp", t!([("o=", N)], "o")),
            ("o|d|D|q|qd|qD|dq", t!([("output", N), ("o=", N)], "o")),
        ],
    ),
    (
        "$...$",
        &[
            ("a", t!([("a=", N)])),
            ("0|1|2|3|as|b|p|bp|o", t!([("o=", N)], "o")),
            ("as|o", t!([("o=", N)])),
            ("q|d|D|qd|qD|dq", t!([("output", N), ("o=", N)], "o")),
        ],
    ),
    (
        "\\bond{(...)}",
        &[("*", t!([("output", Oi(2)), ("bond", N)], "3"))],
    ),
    (
        "\\frac{(...)}",
        &[("*", t!([("output", Oi(1)), ("frac-output", N)], "3"))],
    ),
    (
        "\\overset{(...)}",
        &[("*", t!([("output", Oi(2)), ("overset-output", N)], "3"))],
    ),
    (
        "\\underset{(...)}",
        &[("*", t!([("output", Oi(2)), ("underset-output", N)], "3"))],
    ),
    (
        "\\underbrace{(...)}",
        &[("*", t!([("output", Oi(2)), ("underbrace-output", N)], "3"))],
    ),
    (
        "\\color{(...)}{(...)}1|\\color(...){(...)}2",
        &[("*", t!([("output", Oi(2)), ("color-output", N)], "3"))],
    ),
    (
        "\\color{(...)}0",
        &[("*", t!([("output", Oi(2)), ("color0-output", N)]))],
    ),
    (
        "\\ce{(...)}",
        &[("*", t!([("output", Oi(2)), ("ce", N)], "3"))],
    ),
    ("\\,", &[("*", t!([("output", Oi(1)), ("copy", N)], "1"))]),
    (
        "\\x{}{}|\\x{}|\\x",
        &[
            (
                "0|1|2|3|a|as|b|p|bp|o|c0",
                t!([("o=", N), ("output", N)], "3"),
            ),
            ("*", t!([("output", N), ("o=", N), ("output", N)], "3")),
        ],
    ),
    (
        "others",
        &[("*", t!([("output", Oi(1)), ("copy", N)], "3"))],
    ),
    (
        "else2",
        &[
            ("a", t!([("a to o", N)], "o", true, false)),
            ("as", t!([("output", N), ("sb=true", N)], "1", true, false)),
            ("r|rt|rd|rdt|rdq", t!([("output", N)], "0", true, false)),
            ("*", t!([("output", N), ("copy", N)], "3")),
        ],
    ),
];

static A_: &Def = &[
    ("empty", &[("*", t!([]))]),
    ("1/2$", &[("0", t!([("1/2", N)]))]),
    ("else", &[("0", t!([], "1", true, false))]),
    ("$(...)$", &[("*", t!([("tex-math tight", N)], "1"))]),
    (",", &[("*", t!([("insert", Os("commaDecimal"))]))]),
    ("else2", &[("*", t!([("copy", N)]))]),
];

static O_: &Def = &[
    ("empty", &[("*", t!([]))]),
    ("1/2$", &[("0", t!([("1/2", N)]))]),
    ("else", &[("0", t!([], "1", true, false))]),
    ("letters", &[("*", t!([("rm", N)]))]),
    ("\\ca", &[("*", t!([("insert", Os("circa"))]))]),
    ("\\x{}{}|\\x{}|\\x", &[("*", t!([("copy", N)]))]),
    ("${(...)}$|$(...)$", &[("*", t!([("tex-math", N)]))]),
    ("{(...)}", &[("*", t!([("{text}", N)]))]),
    ("else2", &[("*", t!([("copy", N)]))]),
];

static TEXT: &Def = &[
    ("empty", &[("*", t!([("output", N)]))]),
    ("{...}", &[("*", t!([("text=", N)]))]),
    ("${(...)}$|$(...)$", &[("*", t!([("tex-math", N)]))]),
    ("\\greek", &[("*", t!([("output", N), ("rm", N)]))]),
    (
        "\\,|\\x{}{}|\\x{}|\\x",
        &[("*", t!([("output", N), ("copy", N)]))],
    ),
    ("else", &[("*", t!([("text=", N)]))]),
];

static PQ: &Def = &[
    ("empty", &[("*", t!([]))]),
    (
        "state of aggregation $",
        &[("*", t!([("state of aggregation", N)]))],
    ),
    ("i$", &[("0", t!([], "!f", true, false))]),
    ("(KV letters),", &[("0", t!([("rm", N)], "0"))]),
    ("formula$", &[("0", t!([], "f", true, false))]),
    ("1/2$", &[("0", t!([("1/2", N)]))]),
    ("else", &[("0", t!([], "!f", true, false))]),
    ("${(...)}$|$(...)$", &[("*", t!([("tex-math", N)]))]),
    ("{(...)}", &[("*", t!([("text", N)]))]),
    ("a-z", &[("f", t!([("tex-math", N)]))]),
    ("letters", &[("*", t!([("rm", N)]))]),
    ("-9.,9", &[("*", t!([("9,9", N)]))]),
    (
        ",",
        &[("*", t!([("insert+p1", Os("comma enumeration S"))]))],
    ),
    (
        "\\color{(...)}{(...)}1|\\color(...){(...)}2",
        &[("*", t!([("color-output", N)]))],
    ),
    ("\\color{(...)}0", &[("*", t!([("color0-output", N)]))]),
    ("\\ce{(...)}", &[("*", t!([("ce", N)]))]),
    ("\\,|\\x{}{}|\\x{}|\\x", &[("*", t!([("copy", N)]))]),
    ("else2", &[("*", t!([("copy", N)]))]),
];

static BD: &Def = &[
    ("empty", &[("*", t!([]))]),
    ("x$", &[("0", t!([], "!f", true, false))]),
    ("formula$", &[("0", t!([], "f", true, false))]),
    ("else", &[("0", t!([], "!f", true, false))]),
    ("-9.,9 no missing 0", &[("*", t!([("9,9", N)]))]),
    (".", &[("*", t!([("insert", Os("electron dot"))]))]),
    ("a-z", &[("f", t!([("tex-math", N)]))]),
    ("x", &[("*", t!([("insert", Os("KV x"))]))]),
    ("letters", &[("*", t!([("rm", N)]))]),
    ("'", &[("*", t!([("insert", Os("prime"))]))]),
    ("${(...)}$|$(...)$", &[("*", t!([("tex-math", N)]))]),
    ("{(...)}", &[("*", t!([("text", N)]))]),
    (
        "\\color{(...)}{(...)}1|\\color(...){(...)}2",
        &[("*", t!([("color-output", N)]))],
    ),
    ("\\color{(...)}0", &[("*", t!([("color0-output", N)]))]),
    ("\\ce{(...)}", &[("*", t!([("ce", N)]))]),
    ("\\,|\\x{}{}|\\x{}|\\x", &[("*", t!([("copy", N)]))]),
    ("else2", &[("*", t!([("copy", N)]))]),
];

static OXIDATION: &Def = &[
    ("empty", &[("*", t!([]))]),
    ("roman numeral", &[("*", t!([("roman-numeral", N)]))]),
    ("${(...)}$|$(...)$", &[("*", t!([("tex-math", N)]))]),
    ("else", &[("*", t!([("copy", N)]))]),
];

static TEX_MATH: &Def = &[
    ("empty", &[("*", t!([("output", N)]))]),
    ("\\ce{(...)}", &[("*", t!([("output", N), ("ce", N)]))]),
    ("{...}|\\,|\\x{}{}|\\x{}|\\x", &[("*", t!([("o=", N)]))]),
    ("else", &[("*", t!([("o=", N)]))]),
];

static TEX_MATH_TIGHT: &Def = &[
    ("empty", &[("*", t!([("output", N)]))]),
    ("\\ce{(...)}", &[("*", t!([("output", N), ("ce", N)]))]),
    ("{...}|\\,|\\x{}{}|\\x{}|\\x", &[("*", t!([("o=", N)]))]),
    ("-|+", &[("*", t!([("tight operator", N)]))]),
    ("else", &[("*", t!([("o=", N)]))]),
];

static NINE_NINE: &Def = &[
    ("empty", &[("*", t!([]))]),
    (",", &[("*", t!([("comma", N)]))]),
    ("else", &[("*", t!([("copy", N)]))]),
];

static PU: &Def = &[
    ("empty", &[("*", t!([("output", N)]))]),
    ("space$", &[("*", t!([("output", N), ("space", N)]))]),
    ("{[(|)]}", &[("0|a", t!([("copy", N)]))]),
    ("(-)(9)^(-9)", &[("0", t!([("number^", N)], "a"))]),
    ("(-)(9.,9)(e)(99)", &[("0", t!([("enumber", N)], "a"))]),
    ("space", &[("0|a", t!([]))]),
    (
        "pm-operator",
        &[("0|a", t!([("operator", Os("\\pm"))], "0"))],
    ),
    ("operator", &[("0|a", t!([("copy", N)], "0"))]),
    ("//", &[("d", t!([("o=", N)], "/"))]),
    ("/", &[("d", t!([("o=", N)], "/"))]),
    (
        "{...}|else",
        &[
            ("0|d", t!([("d=", N)], "d")),
            ("a", t!([("space", N), ("d=", N)], "d")),
            ("/|q", t!([("q=", N)], "q")),
        ],
    ),
];

static PU_2: &Def = &[
    ("empty", &[("*", t!([("output", N)]))]),
    ("*", &[("*", t!([("output", N), ("cdot", N)], "0"))]),
    ("\\x", &[("*", t!([("rm=", N)]))]),
    ("space", &[("*", t!([("output", N), ("space", N)], "0"))]),
    ("^{(...)}|^(-1)", &[("1", t!([("^(-1)", N)]))]),
    (
        "-9.,9",
        &[("0", t!([("rm=", N)], "0")), ("1", t!([("^(-1)", N)], "0"))],
    ),
    ("{...}|else", &[("*", t!([("rm=", N)], "1"))]),
];

static PU_9_9: &Def = &[
    (
        "empty",
        &[("0", t!([("output-0", N)])), ("o", t!([("output-o", N)]))],
    ),
    (",", &[("0", t!([("output-0", N), ("comma", N)], "o"))]),
    (".", &[("0", t!([("output-0", N), ("copy", N)], "o"))]),
    ("else", &[("*", t!([("text=", N)]))]),
];

/// `machine.transitions`: state => ordered (pattern, task) list.
struct Machine {
    trans: HashMap<&'static str, Vec<(&'static str, &'static Task)>>,
}

/// JS own-property order: integer-like keys ascending first, then insertion order.
fn js_order<T>(items: &'static [(&'static str, T)]) -> Vec<&'static (&'static str, T)> {
    let index = |k: &str| -> Option<u32> {
        let canonical = k == "0"
            || (!k.starts_with('0')
                && !k.is_empty()
                && k.len() < 10
                && k.bytes().all(|b| b.is_ascii_digit()));
        if canonical { k.parse().ok() } else { None }
    };
    let mut ints: Vec<_> = items.iter().filter(|(k, _)| index(k).is_some()).collect();
    ints.sort_by_key(|(k, _)| index(k));
    ints.extend(items.iter().filter(|(k, _)| index(k).is_none()));
    ints
}

/// `mhchemParser.createTransitions`.
fn create_transitions(def: &'static Def) -> Machine {
    let mut trans: HashMap<&'static str, Vec<(&'static str, &'static Task)>> = HashMap::new();
    for (_, states) in def.iter() {
        for (state, _) in states.iter() {
            for s in state.split('|') {
                trans.insert(s, Vec::new());
            }
        }
    }
    let all: Vec<&'static str> = trans.keys().copied().collect();
    for (pattern, states) in js_order(def) {
        for (state, task) in js_order(states) {
            for s in state.split('|') {
                for p in pattern.split('|') {
                    if s == "*" {
                        for k in &all {
                            trans.get_mut(k).unwrap().push((p, task));
                        }
                    } else {
                        trans.get_mut(s).unwrap().push((p, task));
                    }
                }
            }
        }
    }
    Machine { trans }
}

/// `mhchemParser.stateMachines[name]`.
fn machine(name: &str) -> Option<&'static Machine> {
    static MACHINES: OnceLock<HashMap<&'static str, Machine>> = OnceLock::new();
    MACHINES
        .get_or_init(|| {
            let defs: [(&'static str, &'static Def); 13] = [
                ("ce", CE),
                ("a", A_),
                ("o", O_),
                ("text", TEXT),
                ("pq", PQ),
                ("bd", BD),
                ("oxidation", OXIDATION),
                ("tex-math", TEX_MATH),
                ("tex-math tight", TEX_MATH_TIGHT),
                ("9,9", NINE_NINE),
                ("pu", PU),
                ("pu-2", PU_2),
                ("pu-9,9", PU_9_9),
            ];
            defs.into_iter()
                .map(|(n, d)| (n, create_transitions(d)))
                .collect()
        })
        .get(name)
}

/// `mhchemParser.go`.
fn go(input: &str, state_machine: &str) -> R<Vec<O>> {
    if input.is_empty() {
        return Ok(Vec::new());
    }
    let mach = machine(state_machine)
        .ok_or_else(|| "Cannot read properties of undefined (reading 'transitions')".to_string())?;
    let mut input: String = {
        let mut s = String::with_capacity(input.len());
        for c in input.chars() {
            match c {
                '\n' => s.push(' '),
                '\u{2212}' | '\u{2013}' | '\u{2014}' | '\u{2010}' => s.push('-'),
                '\u{2026}' => s.push_str("..."),
                c => s.push(c),
            }
        }
        s
    };
    let mut state: &'static str = "0";
    let mut buffer = Buf::default();
    let mut output = Vec::new();
    let mut last_input: Option<String> = None;
    let mut watchdog = 10;
    loop {
        if last_input.as_deref() != Some(input.as_str()) {
            watchdog = 10;
            last_input = Some(input.clone());
        } else {
            watchdog -= 1;
        }
        let ts = mach
            .trans
            .get(state)
            .or_else(|| mach.trans.get("*"))
            .ok_or(BUG_U)?;
        for &(pattern, task) in ts {
            let Some((m, len)) = match_(pattern, &input)? else {
                continue;
            };
            for &(name, option) in task.acts {
                output.extend(action(state_machine, name, &mut buffer, &m, option)?);
            }
            if !task.next.is_empty() {
                state = task.next;
            }
            if input.is_empty() {
                return Ok(output);
            }
            if !task.revisit {
                input = input[len..].to_string();
            }
            if !task.cont {
                break;
            }
        }
        if watchdog <= 0 {
            return Err(BUG_U.into());
        }
    }
}

// ------------------------------------------------------------------ patterns

/// A `findObserveGroups` delimiter: literal prefix or regex.
#[derive(Clone, Copy)]
enum P {
    S(&'static str),
    R(&'static str),
}

impl P {
    fn truthy(self) -> bool {
        !matches!(self, P::S(""))
    }
    /// `_match`: length of the delimiter at the start of `input`.
    fn at(self, input: &str) -> Option<usize> {
        match self {
            P::S(s) => input.starts_with(s).then_some(s.len()),
            P::R(r) => rx::re(r).exec(input).map(|c| c[0].map_or(0, str::len)),
        }
    }
}

/// `_findObserveGroups`: (endMatchBegin, endMatchEnd) of `end` at brace level 0.
fn observe_end(input: &str, start: usize, end: P) -> R<Option<(usize, usize)>> {
    let mut braces = 0u32;
    let mut i = start;
    while i < input.len() {
        let a = input[i..].chars().next().unwrap();
        let found = end.at(&input[i..]);
        match found {
            Some(l) if braces == 0 => return Ok(Some((i, i + l))),
            _ => {}
        }
        if a == '{' {
            braces += 1;
        } else if a == '}' {
            if braces == 0 {
                return Err(EXTRA_CLOSE.into());
            }
            braces -= 1;
        }
        i += a.len_utf8();
    }
    Ok(None)
}

/// `mhchemParser.patterns.findObserveGroups`; returns the match and the consumed length.
fn find_observe_groups(
    input: &str,
    beg_excl: P,
    beg_incl: P,
    end_incl: P,
    end_excl: P,
    second: Option<(P, P, P, P)>,
    combine: bool,
) -> R<Option<(M, usize)>> {
    let Some(l0) = beg_excl.at(input) else {
        return Ok(None);
    };
    let input = &input[l0..];
    let Some(l1) = beg_incl.at(input) else {
        return Ok(None);
    };
    let end = if end_incl.truthy() {
        end_incl
    } else {
        end_excl
    };
    let Some((e_begin, e_end)) = observe_end(input, l1, end)? else {
        return Ok(None);
    };
    let match1 = &input[..if end_incl.truthy() { e_end } else { e_begin }];
    let Some((b2e, b2i, e2i, e2e)) = second else {
        return Ok(Some((M::S(match1.to_string()), l0 + e_end)));
    };
    let Some((group2, l2)) = find_observe_groups(&input[e_end..], b2e, b2i, e2i, e2e, None, false)?
    else {
        return Ok(None);
    };
    let group2 = group2.s();
    let m = if combine {
        M::S(format!("{match1}{group2}"))
    } else {
        M::A(vec![Some(match1.to_string()), Some(group2)])
    };
    Ok(Some((m, l0 + e_end + l2)))
}

/// `match_` on a RegExp pattern: `[m1, m2]` if group 2 matched, else group 1, else the whole match.
fn rx_match(src: &'static str, s: &str) -> Option<(M, usize)> {
    let c = rx::re(src).exec(s)?;
    let g = |i: usize| c.get(i).copied().flatten();
    let truthy = |i: usize| g(i).is_some_and(|x| !x.is_empty());
    let m = if truthy(2) {
        M::A(vec![g(1).map(String::from), g(2).map(String::from)])
    } else if truthy(1) {
        M::S(g(1).unwrap().to_string())
    } else {
        M::S(g(0).unwrap().to_string())
    };
    Some((m, g(0).unwrap().len()))
}

/// `'\\greek'`; also the macro alternative of `'letters'`.
const GREEK_MACRO: &str = concat!(
    r"^\\(?:",
    "alpha|beta|gamma|delta|epsilon|zeta|eta|theta|iota|kappa|lambda|mu|nu|xi|omicron|pi|rho|sigma|tau|upsilon|phi|chi|psi|omega|Gamma|Delta|Theta|Lambda|Xi|Pi|Sigma|Upsilon|Phi|Psi|Omega",
    r")(?:\s+|\{\}|(?![a-zA-Z]))"
);
const NUM_GROUPS_E: &str = r"^(\+\-|\+\/\-|\+|\-|\\pm\s?)?([0-9]+(?:[,.][0-9]+)?|[0-9]*(?:\.[0-9]+))?(\((?:[0-9]+(?:[,.][0-9]+)?|[0-9]*(?:\.[0-9]+))\))?(?:([eE]|\s*(\*|x|\\times|×)\s*10\^)([+\-]?[0-9]+|\{[+\-]?[0-9]+\}))?";
const NUM_GROUPS_POW: &str = r"^(\+\-|\+\/\-|\+|\-|\\pm\s?)?([0-9]+(?:[,.][0-9]+)?|[0-9]*(?:\.[0-9]+)?)\^([+\-]?[0-9]+|\{[+\-]?[0-9]+\})";
const AMOUNT: &str = r"^(?:(?:(?:\([+\-]?[0-9]+\/[0-9]+\)|[+\-]?(?:[0-9]+|\$[a-z]\$|[a-z])\/[0-9]+|[+\-]?[0-9]+[.,][0-9]+|[+\-]?\.[0-9]+|[+\-]?[0-9]+)(?:[a-z](?=\s*[A-Z]))?)|[+\-]?[a-z](?=\s*[A-Z])|\+(?!\s))";
const AMOUNT_MATH: &str =
    r"^\$(?:\(?[+\-]?(?:[0-9]*[a-z]?[+\-])?[0-9]*[a-z](?:[+\-][0-9]*[a-z]?)?\)?|\+|-)\$$";
const MACRO_BRACE: P = P::R(r"^\\[a-zA-Z]+\{");
const SECOND_BRACED: Option<(P, P, P, P)> = Some((P::S("{"), P::S(""), P::S(""), P::S("}")));
const SECOND_INCL: Option<(P, P, P, P)> = Some((P::S(""), P::S("{"), P::S("}"), P::S("")));

/// `mhchemParser.patterns.match_`: the match and the consumed length, or `None`.
fn match_(name: &str, s: &str) -> R<Option<(M, usize)>> {
    use P::S as L;
    let fog = |be, bi, ei, ee| find_observe_groups(s, be, bi, ei, ee, None, false);
    let fog2 =
        |be, bi, ei, ee, second, combine| find_observe_groups(s, be, bi, ei, ee, second, combine);
    let rx = |src: &'static str| rx_match(src, s);
    Ok(match name {
        "empty" => rx(r"^$"),
        "else" | "else2" => rx(r"^."),
        "space" => rx(r"^\s"),
        "space A" => rx(r"^\s(?=[A-Z\\$])"),
        "space$" => rx(r"^\s$"),
        "a-z" => rx(r"^[a-z]"),
        "x" => rx(r"^x"),
        "x$" => rx(r"^x$"),
        "i$" => rx(r"^i$"),
        "letters" => {
            // /^(?:[a-zA-Zα-ωΑ-Ω?@]|(?:<\greek>))+/ as a loop: nothing follows
            // the `+`, so JS's first match is the greedy one (and long runs need no recursion).
            let mut i = 0;
            while let Some(c) = s[i..].chars().next() {
                if c.is_ascii_alphabetic()
                    || ('\u{3B1}'..='\u{3C9}').contains(&c)
                    || ('\u{391}'..='\u{3A9}').contains(&c)
                    || c == '?'
                    || c == '@'
                {
                    i += c.len_utf8();
                } else if let Some(g) = rx::re(GREEK_MACRO).exec(&s[i..]) {
                    i += g[0].map_or(0, str::len);
                } else {
                    break;
                }
            }
            (i > 0).then(|| (M::S(s[..i].to_string()), i))
        }
        "\\greek" => rx(GREEK_MACRO),
        "one lowercase latin letter $" => rx(r"^(?:([a-z])(?:$|[^a-zA-Z]))$"),
        "$one lowercase latin letter$ $" => rx(r"^\$(?:([a-z])(?:$|[^a-zA-Z]))\$$"),
        "one lowercase greek letter $" => rx(concat!(
            r"^(?:\$?[α-ω]\$?|\$?\\(?:",
            "alpha|beta|gamma|delta|epsilon|zeta|eta|theta|iota|kappa|lambda|mu|nu|xi|omicron|pi|rho|sigma|tau|upsilon|phi|chi|psi|omega",
            r")\s*\$?)(?:\s+|\{\}|(?![a-zA-Z]))$"
        )),
        "digits" => rx(r"^[0-9]+"),
        "-9.,9" => rx(r"^[+\-]?(?:[0-9]+(?:[,.][0-9]+)?|[0-9]*(?:\.[0-9]+))"),
        "-9.,9 no missing 0" => rx(r"^[+\-]?[0-9]+(?:[.,][0-9]+)?"),
        "(-)(9.,9)(e)(99)" | "(-)(9)^(-9)" => {
            let src = if name == "(-)(9)^(-9)" {
                NUM_GROUPS_POW
            } else {
                NUM_GROUPS_E
            };
            match rx::re(src).exec(s) {
                Some(c) if c[0].is_some_and(|x| !x.is_empty()) => Some((
                    M::A(c[1..].iter().map(|x| x.map(String::from)).collect()),
                    c[0].unwrap().len(),
                )),
                _ => None,
            }
        }
        "state of aggregation $" => {
            // (aq), (aq,$\infty$), (aq, sat) AND end of 'phrase'; OR crystal system ($o$) (\ca$c$)
            let a = fog(L(""), P::R(r"^\([a-z]{1,3}(?=[\),])"), L(")"), L(""))?;
            match a {
                Some((m, l)) if rx::re(r"^($|[\s,;\)\]\}])").exec(&s[l..]).is_some() => {
                    Some((m, l))
                }
                _ => rx(r"^(?:\((?:\\ca\s?)?\$[amothc]\$\))"),
            }
        }
        "_{(state of aggregation)}$" => rx(r"^_\{(\([a-z]{1,3}\))\}"),
        "{[(" => rx(r"^(?:\\\{|\[|\()"),
        ")]}" => rx(r"^(?:\)|\]|\\\})"),
        ", " => rx(r"^[,;]\s*"),
        "," => rx(r"^[,;]"),
        "." => rx(r"^[.]"),
        ". " => rx(r"^([.⋅·•])\s*"),
        "..." => rx(r"^\.\.\.(?=$|[^.])"),
        "* " => rx(r"^([*])\s*"),
        "^{(...)}" => fog(L("^{"), L(""), L(""), L("}"))?,
        "^($...$)" => fog(L("^"), L("$"), L("$"), L(""))?,
        "^a" => rx(r"^\^([0-9]+|[^\\_])"),
        "^\\x{}{}" => fog2(L("^"), MACRO_BRACE, L("}"), L(""), SECOND_INCL, true)?,
        "^\\x{}" => fog(L("^"), MACRO_BRACE, L("}"), L(""))?,
        "^\\x" => rx(r"^\^(\\[a-zA-Z]+)\s*"),
        "^(-1)" => rx(r"^\^(-?\d+)"),
        "'" => rx(r"^'"),
        "_{(...)}" => fog(L("_{"), L(""), L(""), L("}"))?,
        "_($...$)" => fog(L("_"), L("$"), L("$"), L(""))?,
        "_9" => rx(r"^_([+\-]?[0-9]+|[^\\])"),
        "_\\x{}{}" => fog2(L("_"), MACRO_BRACE, L("}"), L(""), SECOND_INCL, true)?,
        "_\\x{}" => fog(L("_"), MACRO_BRACE, L("}"), L(""))?,
        "_\\x" => rx(r"^_(\\[a-zA-Z]+)\s*"),
        "^_" => rx(r"^(?:\^(?=_)|\_(?=\^)|[\^_]$)"),
        "{}" => rx(r"^\{\}"),
        "{...}" => fog(L(""), L("{"), L("}"), L(""))?,
        "{(...)}" => fog(L("{"), L(""), L(""), L("}"))?,
        "$...$" => fog(L(""), L("$"), L("$"), L(""))?,
        "${(...)}$" => fog(L("${"), L(""), L(""), L("}$"))?,
        "$(...)$" => fog(L("$"), L(""), L(""), L("$"))?,
        "=<>" => rx(r"^[=<>]"),
        "#" => rx(r"^[#≡]"),
        "+" => rx(r"^\+"),
        "-$" => rx(r"^-(?=[\s_},;\]/]|$|\([a-z]+\))"),
        "-9" => rx(r"^-(?=[0-9])"),
        "- orbital overlap" => rx(r"^-(?=(?:[spd]|sp)(?:$|[\s,;\)\]\}]))"),
        "-" => rx(r"^-"),
        "pm-operator" => rx(r"^(?:\\pm|\$\\pm\$|\+-|\+\/-)"),
        "operator" => rx(r"^(?:\+|(?:[\-=<>]|<<|>>|\\approx|\$\\approx\$)(?=\s|$|-?[0-9]))"),
        "arrowUpDown" => rx(r"^(?:v|\(v\)|\^|\(\^\))(?=$|[\s,;\)\]\}])"),
        "\\bond{(...)}" => fog(L("\\bond{"), L(""), L(""), L("}"))?,
        "->" => rx(r"^(?:<->|<-->|->|<-|<=>>|<<=>|<=>|[→⟶⇌])"),
        "CMT" => rx(r"^[CMT](?=\[)"),
        "[(...)]" => fog(L("["), L(""), L(""), L("]"))?,
        "1st-level escape" => rx(r"^(&|\\\\|\\hline)\s*"),
        "\\," => rx(r"^(?:\\[,\ ;:])"),
        "\\x{}{}" => fog2(L(""), MACRO_BRACE, L("}"), L(""), SECOND_INCL, true)?,
        "\\x{}" => fog(L(""), MACRO_BRACE, L("}"), L(""))?,
        "\\ca" => rx(r"^\\ca(?:\s+|(?![a-zA-Z]))"),
        "\\x" => rx(r"^(?:\\[a-zA-Z]+\s*|\\[_&{}%])"),
        "orbital" => rx(r"^(?:[0-9]{1,2}[spdfgh]|[0-9]{0,2}sp)(?=$|[^a-zA-Z])"),
        "others" => rx(r"^[\/~|]"),
        "\\frac{(...)}" => fog2(L("\\frac{"), L(""), L(""), L("}"), SECOND_BRACED, false)?,
        "\\overset{(...)}" => fog2(L("\\overset{"), L(""), L(""), L("}"), SECOND_BRACED, false)?,
        "\\underset{(...)}" => fog2(L("\\underset{"), L(""), L(""), L("}"), SECOND_BRACED, false)?,
        "\\underbrace{(...)}" => fog2(
            L("\\underbrace{"),
            L(""),
            L(""),
            L("}_"),
            SECOND_BRACED,
            false,
        )?,
        "\\color{(...)}0" => fog(L("\\color{"), L(""), L(""), L("}"))?,
        "\\color{(...)}{(...)}1" => {
            fog2(L("\\color{"), L(""), L(""), L("}"), SECOND_BRACED, false)?
        }
        "\\color(...){(...)}2" => fog2(
            L("\\color"),
            L("\\"),
            L(""),
            P::R(r"^(?=\{)"),
            SECOND_BRACED,
            false,
        )?,
        "\\ce{(...)}" => fog(L("\\ce{"), L(""), L(""), L("}"))?,
        "oxidation$" => rx(r"^(?:[+-][IVX]+|\\pm\s*0|\$\\pm\$\s*0)$"),
        "d-oxidation$" => rx(r"^(?:[+-]?\s?[IVX]+|\\pm\s*0|\$\\pm\$\s*0)$"),
        "roman numeral" => rx(r"^[IVX]+"),
        "1/2$" => rx(r"^[+\-]?(?:[0-9]+|\$[a-z]\$|[a-z])\/[0-9]+(?:\$[a-z]\$|[a-z])?$"),
        "amount" | "amount2" => {
            // e.g. 2, 0.5, 1/2, -2, n/2, +;  $a$ could be added later in parsing
            if let Some(c) = rx::re(AMOUNT).exec(s) {
                let m0 = c[0].unwrap();
                return Ok(Some((M::S(m0.to_string()), m0.len())));
            }
            match fog(L(""), L("$"), L("$"), L(""))? {
                // e.g. $2n-1$, $-$
                Some((a, _)) => {
                    let a = a.s();
                    rx::re(AMOUNT_MATH).exec(&a).map(|c| {
                        let m0 = c[0].unwrap();
                        (M::S(m0.to_string()), m0.len())
                    })
                }
                None => None,
            }
        }
        "(KV letters)," => rx(r"^(?:[A-Z][a-z]{0,2}|i)(?=,)"),
        "formula$" => {
            if rx::re(r"^\([a-z]+\)$").exec(s).is_some() {
                None // state of aggregation = no formula
            } else {
                // /^(?:[a-z]|(?:[0-9\ \+\-\,\.\(\)]+[a-z])+[0-9\ \+\-\,\.\(\)]*|(?:[a-z][0-9\ \+\-\,\.\(\)]+)+[a-z]?)$/
                // accepts exactly: only [a-z] and [0-9 +\-,.()], at least one letter, no two
                // letters adjacent. Tested directly so long scripts need no recursion.
                let other = |c: char| c.is_ascii_digit() || " +-,.()".contains(c);
                let mut letters = 0;
                let mut prev_letter = false;
                let mut ok = true;
                for c in s.chars() {
                    let letter = c.is_ascii_lowercase();
                    if !(letter || other(c)) || (letter && prev_letter) {
                        ok = false;
                        break;
                    }
                    letters += usize::from(letter);
                    prev_letter = letter;
                }
                (ok && letters > 0).then(|| (M::S(s.to_string()), s.len()))
            }
        }
        "uprightEntities" => rx(r"^(?:pH|pOH|pC|pK|iPr|iBu)(?=$|[^a-zA-Z])"),
        "/" => rx(r"^\s*(\/)\s*"),
        "//" => rx(r"^\s*(\/\/)\s*"),
        "*" => rx(r"^\s*[*.]\s*"),
        _ => return Err(format!("mhchem bug P. Please report. ({name})")),
    })
}

// ------------------------------------------------------------------ actions

/// `concatArray(output, m)` for an action returning a bare string.
fn str_out(s: String) -> Vec<O> {
    if s.is_empty() {
        Vec::new()
    } else {
        vec![O::S(s)]
    }
}

fn opt_or(option: Opt, m: &M) -> String {
    match option {
        Os(s) if !s.is_empty() => s.to_string(),
        _ => m.s(),
    }
}

/// Executes action `name`: the machine's own `actions` first, then `mhchemParser.actions`.
fn action(sm: &str, name: &str, b: &mut Buf, m: &M, option: Opt) -> R<Vec<O>> {
    if let Some(out) = machine_action(sm, name, b, m, option)? {
        return Ok(out);
    }
    Ok(match name {
        "a=" => {
            app(&mut b.a, &m.s());
            vec![]
        }
        "b=" => {
            app(&mut b.b, &m.s());
            vec![]
        }
        "p=" => {
            app(&mut b.p, &m.s());
            vec![]
        }
        "o=" => {
            app(&mut b.o, &m.s());
            vec![]
        }
        "q=" => {
            app(&mut b.q, &m.s());
            vec![]
        }
        "d=" => {
            app(&mut b.d, &m.s());
            vec![]
        }
        "rm=" => {
            app(&mut b.rm, &m.s());
            vec![]
        }
        "text=" => {
            app(&mut b.text, &m.s());
            vec![]
        }
        "insert" => match option {
            Os(s) => vec![O::T(s)],
            _ => return Err(BUG_T.into()),
        },
        "insert+p1" => match option {
            Os(s) => vec![O::P(s, m.s())],
            _ => return Err(BUG_T.into()),
        },
        "copy" => match m {
            M::S(s) => str_out(s.clone()),
            M::A(v) => v
                .iter()
                .map(|x| O::S(x.clone().unwrap_or_default()))
                .collect(),
        },
        "rm" => vec![O::P("rm", m.s())],
        "text" => go(&m.s(), "text")?,
        "{text}" => {
            let mut ret = vec![O::S("{".into())];
            ret.extend(go(&m.s(), "text")?);
            ret.push(O::S("}".into()));
            ret
        }
        "tex-math" => go(&m.s(), "tex-math")?,
        "tex-math tight" => go(&m.s(), "tex-math tight")?,
        "bond" => vec![O::P("bond", opt_or(option, m))],
        "color0-output" => vec![O::P(
            "color0",
            m.at(0).unwrap_or_else(|| "undefined".into()),
        )],
        "ce" => go(&m.s(), "ce")?,
        "1/2" => {
            let mut ret = Vec::new();
            let mut s = m.s();
            if s.starts_with(['+', '-']) {
                ret.push(O::S(s[..1].to_string()));
                s = s[1..].to_string();
            }
            let n = rx::re(r"^([0-9]+|\$[a-z]\$|[a-z])\/([0-9]+)(\$[a-z]\$|[a-z])?$")
                .exec(&s)
                .ok_or("Cannot read properties of null (reading '1')")?;
            ret.push(O::Frac(
                n[1].unwrap_or("").replace('$', ""),
                n[2].unwrap_or("").to_string(),
            ));
            if let Some(n3) = n[3].filter(|x| !x.is_empty()) {
                ret.push(O::P("tex-math", n3.replace('$', "")));
            }
            ret
        }
        "9,9" => go(&m.s(), "9,9")?,
        _ => return Err(format!("mhchem bug A. Please report. ({name})")),
    })
}

/// A state machine's own `actions`; `None` when it has no action `name`.
fn machine_action(sm: &str, name: &str, b: &mut Buf, m: &M, option: Opt) -> R<Option<Vec<O>>> {
    let none = Vec::new;
    Ok(Some(match (sm, name) {
        ("ce", "o after d") => {
            let ret = if b
                .d
                .as_deref()
                .is_some_and(|d| !d.is_empty() && d.bytes().all(|c| c.is_ascii_digit()))
            {
                let tmp = b.d.take();
                let ret = ce_output(b, N)?;
                b.b = tmp;
                ret
            } else {
                ce_output(b, N)?
            };
            app(&mut b.o, &m.s());
            ret
        }
        ("ce", "d= kv") => {
            b.d = Some(m.s());
            b.dtype = Some("kv");
            none()
        }
        ("ce", "charge or bond") => {
            if b.begins_with_bond {
                let mut ret = ce_output(b, N)?;
                ret.push(O::P("bond", "-".into()));
                ret
            } else {
                b.d = Some(m.s());
                none()
            }
        }
        ("ce", "- after o/d") => {
            let o = b.o.clone().unwrap_or_default();
            let c1 = match_("orbital", &o)?;
            let c2 = match_("one lowercase greek letter $", &o)?.is_some();
            let c3 = match_("one lowercase latin letter $", &o)?.is_some();
            let c4 = match_("$one lowercase latin letter$ $", &o)?.is_some();
            let c1_whole = c1.as_ref().is_some_and(|(_, l)| *l == o.len());
            let hyphen_follows = m.s() == "-" && (c1_whole || c2 || c3 || c4);
            if hyphen_follows
                && !t(&b.a)
                && !t(&b.b)
                && !t(&b.p)
                && !t(&b.d)
                && !t(&b.q)
                && c1.is_none()
                && c3
            {
                b.o = Some(format!("${o}$"));
            }
            let mut ret = Vec::new();
            if hyphen_follows {
                ret.extend(ce_output(b, N)?);
                ret.push(O::T("hyphen"));
            } else {
                let d = opt_str(&b.d).to_string();
                let digits_whole = match_("digits", &d)?.is_some_and(|(_, l)| l == d.len());
                if matches!(option, Ob(true)) && digits_whole {
                    app(&mut b.d, &m.s());
                    ret.extend(ce_output(b, N)?);
                } else {
                    ret.extend(ce_output(b, N)?);
                    ret.push(O::P("bond", "-".into()));
                }
            }
            ret
        }
        ("ce", "a to o") => {
            b.o = b.a.take();
            none()
        }
        ("ce", "sb=true") => {
            b.sb = true;
            none()
        }
        ("ce", "sb=false") => {
            b.sb = false;
            none()
        }
        ("ce", "beginsWithBond=true") => {
            b.begins_with_bond = true;
            none()
        }
        ("ce", "beginsWithBond=false") => {
            b.begins_with_bond = false;
            none()
        }
        ("ce", "parenthesisLevel++") => {
            b.paren += 1;
            none()
        }
        ("ce", "parenthesisLevel--") => {
            b.paren -= 1;
            none()
        }
        ("ce", "state of aggregation") => vec![O::L("state of aggregation", go(&m.s(), "o")?)],
        ("ce", "comma") => {
            let ms = m.s();
            let a = ms.trim_end_matches(is_js_space);
            if a.len() != ms.len() && b.paren == 0 {
                vec![O::P("comma enumeration L", a.to_string())]
            } else {
                vec![O::P("comma enumeration M", a.to_string())]
            }
        }
        ("ce", "output") => ce_output(b, option)?,
        ("ce", "oxidation-output") => {
            let mut ret = vec![O::S("{".into())];
            ret.extend(go(&m.s(), "oxidation")?);
            ret.push(O::S("}".into()));
            ret
        }
        ("ce", "frac-output" | "overset-output" | "underset-output" | "underbrace-output") => {
            let kind = match name {
                "frac-output" => "frac-ce",
                "overset-output" => "overset",
                "underset-output" => "underset",
                _ => "underbrace",
            };
            let p1 = go(&m.at(0).unwrap_or_default(), "ce")?;
            let p2 = go(&m.at(1).unwrap_or_default(), "ce")?;
            vec![O::L2(kind, p1, p2)]
        }
        ("ce" | "pq" | "bd", "color-output") => {
            let inner = if sm == "ce" { "ce" } else { sm };
            let color2 = go(&m.at(1).unwrap_or_default(), inner)?;
            vec![O::Color(
                m.at(0).unwrap_or_else(|| "undefined".into()),
                color2,
            )]
        }
        ("ce", "r=") => {
            b.r = Some(m.s());
            none()
        }
        ("ce", "rdt=") => {
            b.rdt = Some(m.s());
            none()
        }
        ("ce", "rd=") => {
            b.rd = Some(m.s());
            none()
        }
        ("ce", "rqt=") => {
            b.rqt = Some(m.s());
            none()
        }
        ("ce", "rq=") => {
            b.rq = Some(m.s());
            none()
        }
        ("ce" | "pu", "operator") => vec![O::P("operator", opt_or(option, m))],
        ("text", "output") => {
            if t(&b.text) {
                let ret = O::P("text", b.text.take().unwrap());
                b.clear();
                vec![ret]
            } else {
                none()
            }
        }
        ("pq", "state of aggregation") => {
            vec![O::L("state of aggregation subscript", go(&m.s(), "o")?)]
        }
        ("oxidation", "roman-numeral") => vec![O::P("roman numeral", m.s())],
        ("tex-math" | "tex-math tight", "output") => {
            if t(&b.o) {
                let ret = O::P("tex-math", b.o.take().unwrap());
                b.clear();
                vec![ret]
            } else {
                none()
            }
        }
        ("tex-math tight", "tight operator") => {
            app(&mut b.o, &format!("{{{}}}", m.s()));
            none()
        }
        ("9,9" | "pu-9,9", "comma") => vec![O::T("commaDecimal")],
        ("pu", "enumber") => {
            let mut ret = Vec::new();
            push_sign(&mut ret, m.at(0));
            let mut m3 = m.at(3);
            if t(&m.at(1)) {
                ret.extend(go(&m.at(1).unwrap(), "pu-9,9")?);
                if let Some(m2) = m.at(2).filter(|x| !x.is_empty()) {
                    if m2.contains([',', '.']) {
                        ret.extend(go(&m2, "pu-9,9")?);
                    } else {
                        ret.push(O::S(m2));
                    }
                }
                m3 = if t(&m.at(4)) { m.at(4) } else { m3 };
                if let Some(x) = m3.as_mut().filter(|x| !x.is_empty()) {
                    *x = x.trim_matches(is_js_space).to_string();
                    if x == "e" || x.starts_with('*') {
                        ret.push(O::T("cdot"));
                    } else {
                        ret.push(O::T("times"));
                    }
                }
            }
            if t(&m3) {
                ret.push(O::S(format!(
                    "10^{{{}}}",
                    m.at(5).unwrap_or_else(|| "undefined".into())
                )));
            }
            ret
        }
        ("pu", "number^") => {
            let mut ret = Vec::new();
            push_sign(&mut ret, m.at(0));
            ret.extend(go(&m.at(1).unwrap_or_default(), "pu-9,9")?);
            ret.push(O::S(format!(
                "^{{{}}}",
                m.at(2).unwrap_or_else(|| "undefined".into())
            )));
            ret
        }
        ("pu", "space") => vec![O::T("pu-space-1")],
        ("pu", "output") => pu_output(b)?,
        ("pu-2", "cdot") => vec![O::T("tight cdot")],
        ("pu-2", "^(-1)") => {
            let mut rm = b.rm.take().unwrap_or_else(|| "undefined".into());
            rm.push_str(&format!("^{{{}}}", m.s()));
            b.rm = Some(rm);
            none()
        }
        ("pu-2", "space") => vec![O::T("pu-space-2")],
        ("pu-2", "output") => {
            let mut ret = Vec::new();
            if t(&b.rm) {
                let rm = b.rm.clone().unwrap();
                match match_("{(...)}", &rm)? {
                    Some((inner, l)) if l == rm.len() => ret = go(&inner.s(), "pu")?,
                    _ => ret = vec![O::P("rm", rm)],
                }
            }
            b.clear();
            ret
        }
        ("pu-9,9", "output-0") => {
            let text: Vec<char> = b.text.take().unwrap_or_default().chars().collect();
            let mut ret = Vec::new();
            let n = text.len();
            if n > 4 {
                let a = if n.is_multiple_of(3) { 3 } else { n % 3 };
                let mut i = n as isize - 3;
                while i > 0 {
                    let u = i as usize;
                    ret.push(O::S(text[u..u + 3].iter().collect()));
                    ret.push(O::T("1000 separator"));
                    i -= 3;
                }
                ret.push(O::S(text[..a].iter().collect()));
                ret.reverse();
            } else {
                ret.push(O::S(text.iter().collect()));
            }
            b.clear();
            ret
        }
        ("pu-9,9", "output-o") => {
            let text: Vec<char> = b.text.take().unwrap_or_default().chars().collect();
            let mut ret = Vec::new();
            let n = text.len();
            if n > 4 {
                let a = n - 3;
                let mut i = 0;
                while i < a {
                    ret.push(O::S(text[i..i + 3].iter().collect()));
                    ret.push(O::T("1000 separator"));
                    i += 3;
                }
                ret.push(O::S(text[i..].iter().collect()));
            } else {
                ret.push(O::S(text.iter().collect()));
            }
            b.clear();
            ret
        }
        _ => return Ok(None),
    }))
}

/// The sign handling shared by the `enumber` and `number^` actions.
fn push_sign(ret: &mut Vec<O>, sign: Option<String>) {
    match sign.as_deref() {
        Some("+-" | "+/-") => ret.push(O::S("\\pm ".into())),
        Some(s) if !s.is_empty() => ret.push(O::S(s.to_string())),
        _ => {}
    }
}

/// The `ce` machine's `output` action.
fn ce_output(b: &mut Buf, entity_follows: Opt) -> R<Vec<O>> {
    let follows = match entity_follows {
        N => false,
        Oi(n) => n != 0,
        Ob(x) => x,
        Os(s) => !s.is_empty(),
    };
    let follows2 = matches!(entity_follows, Oi(2));
    let ret = if !t(&b.r) {
        let mut ret = Vec::new();
        if t(&b.a) || t(&b.b) || t(&b.p) || t(&b.o) || t(&b.q) || t(&b.d) || follows {
            if b.sb {
                ret.push(O::T("entitySkip"));
            }
            if !t(&b.o) && !t(&b.q) && !t(&b.d) && !t(&b.b) && !t(&b.p) && !follows2 {
                b.o = b.a.take();
            } else if !t(&b.o) && !t(&b.q) && !t(&b.d) && (t(&b.b) || t(&b.p)) {
                b.o = b.a.take();
                b.d = b.b.take();
                b.q = b.p.take();
            } else if t(&b.o)
                && b.dtype == Some("kv")
                && match_("d-oxidation$", opt_str(&b.d))?.is_some()
            {
                b.dtype = Some("oxidation");
            } else if t(&b.o) && b.dtype == Some("kv") && !t(&b.q) {
                b.dtype = None;
            }
            let five = Five {
                a: go(opt_str(&b.a), "a")?,
                b: go(opt_str(&b.b), "bd")?,
                p: go(opt_str(&b.p), "pq")?,
                o: go(opt_str(&b.o), "o")?,
                q: go(opt_str(&b.q), "pq")?,
                d: go(
                    opt_str(&b.d),
                    if b.dtype == Some("oxidation") {
                        "oxidation"
                    } else {
                        "bd"
                    },
                )?,
                dtype: b.dtype,
            };
            ret.push(O::Five(Box::new(five)));
        }
        ret
    } else {
        let script = |kind: &Option<String>, text: &Option<String>| -> R<Vec<O>> {
            match kind.as_deref() {
                Some("M") => go(opt_str(text), "tex-math"),
                Some("T") => Ok(vec![O::P("text", opt_str(text).to_string())]),
                _ => go(opt_str(text), "ce"),
            }
        };
        let rd = script(&b.rdt, &b.rd)?;
        let rq = script(&b.rqt, &b.rq)?;
        vec![O::Arrow(b.r.clone().unwrap(), rd, rq)]
    };
    b.clear_keep();
    Ok(ret)
}

/// `°C`, `^oC`, `^{o}C` (and the `F` forms) to `{}^{\circ}C` in `\pu`.
fn degrees(s: &str) -> String {
    let mut s = s.to_string();
    for unit in ['C', 'F'] {
        let pats = [
            format!("\u{b0}{unit}"),
            format!("^o{unit}"),
            format!("^{{o}}{unit}"),
        ];
        let mut out = String::with_capacity(s.len());
        let mut i = 0;
        'scan: while i < s.len() {
            for p in &pats {
                if s[i..].starts_with(p.as_str()) {
                    out.push_str(&format!("{{}}^{{\\circ}}{unit}"));
                    i += p.len();
                    continue 'scan;
                }
            }
            let c = s[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
        s = out;
    }
    s
}

/// The `pu` machine's `output` action.
fn pu_output(b: &mut Buf) -> R<Vec<O>> {
    for field in [&mut b.d, &mut b.q] {
        let v = opt_str(field).to_string();
        if let Some((inner, l)) = match_("{(...)}", &v)?
            && l == v.len()
        {
            *field = Some(inner.s());
        }
    }
    if t(&b.d) {
        b.d = Some(degrees(opt_str(&b.d)));
    }
    let ret = if t(&b.q) {
        // fraction
        b.q = Some(degrees(opt_str(&b.q)));
        let d = go(opt_str(&b.d), "pu")?;
        let q = go(opt_str(&b.q), "pu")?;
        if b.o.as_deref() == Some("//") {
            vec![O::L2("pu-frac", d, q)]
        } else {
            let mut ret = d;
            if ret.len() > 1 || q.len() > 1 {
                ret.push(O::T(" / "));
            } else {
                ret.push(O::T("/"));
            }
            ret.extend(q);
            ret
        }
    } else {
        // no fraction
        go(opt_str(&b.d), "pu-2")?
    };
    b.clear();
    Ok(ret)
}

// ------------------------------------------------------------------ texify

/// `texify.go`.
fn tex_go(input: &[O], is_inner: bool) -> R<String> {
    let mut res = String::new();
    let mut cee = false;
    for x in input {
        match x {
            O::S(s) => res.push_str(s),
            _ => {
                res.push_str(&tex2(x)?);
                if matches!(x, O::P("1st-level escape", _)) {
                    cee = true;
                }
            }
        }
    }
    if !is_inner && !cee && !res.is_empty() {
        res = format!("{{{res}}}");
    }
    Ok(res)
}

/// `texify._goInner`.
fn inner(v: &[O]) -> R<String> {
    tex_go(v, true)
}

/// `texify._go2`.
fn tex2(x: &O) -> R<String> {
    Ok(match x {
        O::S(s) => s.clone(),
        O::Five(f) => {
            let mut res = String::new();
            let mut a = inner(&f.a)?;
            let b = inner(&f.b)?;
            let p = inner(&f.p)?;
            let mut o = inner(&f.o)?;
            let q = inner(&f.q)?;
            let d = inner(&f.d)?;
            if !a.is_empty() {
                if a.starts_with(['+', '-']) {
                    a = format!("{{{a}}}");
                }
                res += &a;
                res += "\\,";
            }
            if !b.is_empty() || !p.is_empty() {
                res += "{\\vphantom{X}}";
                res += &format!("^{{\\hphantom{{{b}}}}}_{{\\hphantom{{{p}}}}}");
                res += "{\\vphantom{X}}";
                res += &format!("^{{\\smash[t]{{\\vphantom{{2}}}}\\mathllap{{{b}}}}}");
                res += &format!("_{{\\vphantom{{2}}\\mathllap{{\\smash[t]{{{p}}}}}}}");
            }
            if !o.is_empty() {
                if o.starts_with(['+', '-']) {
                    o = format!("{{{o}}}");
                }
                res += &o;
            }
            match f.dtype {
                Some("kv") => {
                    if !d.is_empty() || !q.is_empty() {
                        res += "{\\vphantom{X}}";
                    }
                    if !d.is_empty() {
                        res += &format!("^{{{d}}}");
                    }
                    if !q.is_empty() {
                        res += &format!("_{{\\smash[t]{{{q}}}}}");
                    }
                }
                Some("oxidation") => {
                    if !d.is_empty() {
                        res += "{\\vphantom{X}}";
                        res += &format!("^{{{d}}}");
                    }
                    if !q.is_empty() {
                        res += "{\\vphantom{X}}";
                        res += &format!("_{{\\smash[t]{{{q}}}}}");
                    }
                }
                _ => {
                    if !q.is_empty() {
                        res += "{\\vphantom{X}}";
                        res += &format!("_{{\\smash[t]{{{q}}}}}");
                    }
                    if !d.is_empty() {
                        res += "{\\vphantom{X}}";
                        res += &format!("^{{{d}}}");
                    }
                }
            }
            res
        }
        O::P(kind, p1) => match *kind {
            "rm" | "roman numeral" => format!("\\mathrm{{{p1}}}"),
            "text" => {
                if p1.contains(['^', '_']) {
                    let p = p1.replacen(' ', "~", 1).replacen('-', "\\text{-}", 1);
                    format!("\\mathrm{{{p}}}")
                } else {
                    format!("\\text{{{p1}}}")
                }
            }
            "bond" => bond(p1)?.to_string(),
            "tex-math" => format!("{p1} "),
            "color0" => format!("\\color{{{p1}}}"),
            "operator" => operator(p1)?.to_string(),
            "1st-level escape" => format!("{p1} "),
            "comma enumeration L" => format!("{{{p1}}}\\mkern6mu "),
            "comma enumeration M" => format!("{{{p1}}}\\mkern3mu "),
            "comma enumeration S" => format!("{{{p1}}}\\mkern1mu "),
            _ => return Err(BUG_T.into()),
        },
        O::T(kind) => match *kind {
            "space" => " ",
            "entitySkip" => "~",
            "pu-space-1" => "~",
            "pu-space-2" => "\\mkern3mu ",
            "1000 separator" => "\\mkern2mu ",
            "commaDecimal" => "{,}",
            "hyphen" => "\\text{-}",
            "addition compound" => "\\,{\\cdot}\\,",
            "electron dot" => "\\mkern1mu \\bullet\\mkern1mu ",
            "KV x" => "{\\times}",
            "prime" => "\\prime ",
            "cdot" => "\\cdot ",
            "tight cdot" => "\\mkern1mu{\\cdot}\\mkern1mu ",
            "times" => "\\times ",
            "circa" => "{\\sim}",
            "^" => "uparrow",
            "v" => "downarrow",
            "ellipsis" => "\\ldots ",
            "/" => "/",
            " / " => "\\,/\\,",
            _ => return Err(BUG_T.into()),
        }
        .to_string(),
        O::L(kind, p1) => {
            let space = if *kind == "state of aggregation" {
                "\\mskip2mu "
            } else {
                "\\mskip1mu "
            };
            format!("{space}{}", inner(p1)?)
        }
        O::L2(kind, p1, p2) => {
            let (p1, p2) = (inner(p1)?, inner(p2)?);
            match *kind {
                "frac-ce" => format!("\\frac{{{p1}}}{{{p2}}}"),
                "overset" => format!("\\overset{{{p1}}}{{{p2}}}"),
                "underset" => format!("\\underset{{{p1}}}{{{p2}}}"),
                "underbrace" => format!("\\underbrace{{{p1}}}_{{{p2}}}"),
                _ => mathchoice(&format!("\\frac{{{p1}}}{{{p2}}}")),
            }
        }
        O::Frac(p1, p2) => mathchoice(&format!("\\frac{{{p1}}}{{{p2}}}")),
        O::Color(color1, color2) => format!("{{\\color{{{color1}}}{{{}}}}}", inner(color2)?),
        O::Arrow(r, rd, rq) => {
            let (rd, rq) = (inner(rd)?, inner(rq)?);
            let mut arrow = format!("\\x{}", arrow_name(r)?);
            if !rq.is_empty() {
                arrow += &format!("[{{{rq}}}]");
            }
            if !rd.is_empty() {
                arrow += &format!("{{{rd}}}");
            } else {
                arrow += "{}";
            }
            arrow
        }
    })
}

fn mathchoice(c: &str) -> String {
    format!("\\mathchoice{{\\textstyle{c}}}{{{c}}}{{{c}}}{{{c}}}")
}

/// `texify._getArrow`.
fn arrow_name(a: &str) -> R<&'static str> {
    Ok(match a {
        "->" | "\u{2192}" | "\u{27F6}" => "rightarrow",
        "<-" => "leftarrow",
        "<->" => "leftrightarrow",
        "<-->" => "rightleftarrows",
        "<=>" | "\u{21CC}" => "rightleftharpoons",
        "<=>>" => "rightequilibrium",
        "<<=>" => "leftequilibrium",
        _ => return Err(BUG_T.into()),
    })
}

/// `texify._getBond`.
fn bond(a: &str) -> R<&'static str> {
    Ok(match a {
        "-" | "1" => "{-}",
        "=" | "2" => "{=}",
        "#" | "3" => "{\\equiv}",
        "~" => "{\\tripledash}",
        "~-" => r"{\mathrlap{\raisebox{-.1em}{$-$}}\raisebox{.1em}{$\tripledash$}}",
        "~=" | "~--" => {
            r"{\mathrlap{\raisebox{-.2em}{$-$}}\mathrlap{\raisebox{.2em}{$\tripledash$}}-}"
        }
        "-~-" => r"{\mathrlap{\raisebox{-.2em}{$-$}}\mathrlap{\raisebox{.2em}{$-$}}\tripledash}",
        "..." => "{{\\cdot}{\\cdot}{\\cdot}}",
        "...." => "{{\\cdot}{\\cdot}{\\cdot}{\\cdot}}",
        "->" => "{\\rightarrow}",
        "<-" => "{\\leftarrow}",
        "<" => "{<}",
        ">" => "{>}",
        _ => return Err(BUG_T.into()),
    })
}

/// `texify._getOperator`.
fn operator(a: &str) -> R<&'static str> {
    Ok(match a {
        "+" => " {}+{} ",
        "-" => " {}-{} ",
        "=" => " {}={} ",
        "<" => " {}<{} ",
        ">" => " {}>{} ",
        "<<" => " {}\\ll{} ",
        ">>" => " {}\\gg{} ",
        "\\pm" => " {}\\pm{} ",
        "\\approx" | "$\\approx$" => " {}\\approx{} ",
        "v" | "(v)" => " \\downarrow{} ",
        "^" | "(^)" => " \\uparrow{} ",
        _ => return Err(BUG_T.into()),
    })
}

// ------------------------------------------------------------------ regex

/// A backtracking matcher for the JS RegExp subset mhchem.js uses: anchors, `.`,
/// classes (`\s`, `\d`, `\uXXXX`, ranges, negation), capturing and non-capturing
/// groups, `(?=…)`/`(?!…)`, alternation and greedy `* + ? {m,n}`. Patterns are
/// anchored with `^`, so matching is only attempted at offset 0.
mod rx {
    use std::cell::RefCell;
    use std::collections::HashMap;

    pub(super) struct Re {
        node: Node,
        groups: usize,
    }

    enum Node {
        Ch(char),
        Any,
        Set(bool, Vec<Item>),
        Start,
        End,
        Group(Box<Node>, Option<usize>),
        Look(Box<Node>, bool),
        Cat(Vec<Node>),
        Alt(Vec<Node>),
        Rep(Box<Node>, usize, usize),
    }

    enum Item {
        R(char, char),
        Space,
        Digit,
    }

    type Caps = Vec<Option<(usize, usize)>>;

    /// Compiled pattern for `src` (cached; patterns are `'static` literals).
    pub(super) fn re(src: &'static str) -> &'static Re {
        thread_local! {
            static CACHE: RefCell<HashMap<&'static str, &'static Re>> = RefCell::new(HashMap::new());
        }
        CACHE.with(|c| {
            *c.borrow_mut()
                .entry(src)
                .or_insert_with(|| Box::leak(Box::new(compile(src))))
        })
    }

    fn compile(src: &str) -> Re {
        let mut p = Parser {
            c: src.chars().collect(),
            i: 0,
            groups: 0,
        };
        let node = p.alt();
        assert!(p.i == p.c.len(), "mhchem regex: trailing input in {src}");
        Re {
            node,
            groups: p.groups,
        }
    }

    struct Parser {
        c: Vec<char>,
        i: usize,
        groups: usize,
    }

    impl Parser {
        fn peek(&self) -> Option<char> {
            self.c.get(self.i).copied()
        }
        fn eat(&mut self, c: char) -> bool {
            let hit = self.peek() == Some(c);
            if hit {
                self.i += 1;
            }
            hit
        }
        fn bump(&mut self) -> char {
            let c = self.c[self.i];
            self.i += 1;
            c
        }
        fn alt(&mut self) -> Node {
            let mut v = vec![self.cat()];
            while self.eat('|') {
                v.push(self.cat());
            }
            if v.len() == 1 {
                v.pop().unwrap()
            } else {
                Node::Alt(v)
            }
        }
        fn cat(&mut self) -> Node {
            let mut v = Vec::new();
            while let Some(c) = self.peek() {
                if c == '|' || c == ')' {
                    break;
                }
                let atom = self.atom();
                v.push(self.quant(atom));
            }
            Node::Cat(v)
        }
        fn atom(&mut self) -> Node {
            match self.bump() {
                '^' => Node::Start,
                '$' => Node::End,
                '.' => Node::Any,
                '(' => {
                    let rest = &self.c[self.i..];
                    let node = if rest.starts_with(&['?', ':']) {
                        self.i += 2;
                        Node::Group(Box::new(self.alt()), None)
                    } else if rest.starts_with(&['?', '=']) || rest.starts_with(&['?', '!']) {
                        let negative = rest[1] == '!';
                        self.i += 2;
                        Node::Look(Box::new(self.alt()), negative)
                    } else {
                        self.groups += 1;
                        let g = self.groups;
                        Node::Group(Box::new(self.alt()), Some(g))
                    };
                    assert!(self.eat(')'), "mhchem regex: unbalanced group");
                    node
                }
                '[' => {
                    let negated = self.eat('^');
                    let mut items = Vec::new();
                    while !self.eat(']') {
                        let lo = self.class_atom();
                        if self.peek() == Some('-') && self.c.get(self.i + 1) != Some(&']') {
                            self.i += 1;
                            let hi = self.class_atom();
                            match (lo, hi) {
                                (Item::R(a, _), Item::R(b, _)) => items.push(Item::R(a, b)),
                                _ => panic!("mhchem regex: class escape in range"),
                            }
                        } else {
                            items.push(lo);
                        }
                    }
                    Node::Set(negated, items)
                }
                '\\' => match self.escape() {
                    Item::R(c, _) => Node::Ch(c),
                    item => Node::Set(false, vec![item]),
                },
                c => Node::Ch(c),
            }
        }
        fn escape(&mut self) -> Item {
            match self.bump() {
                's' => Item::Space,
                'd' => Item::Digit,
                'u' => {
                    let hex: String = self.c[self.i..self.i + 4].iter().collect();
                    self.i += 4;
                    let c = char::from_u32(u32::from_str_radix(&hex, 16).unwrap()).unwrap();
                    Item::R(c, c)
                }
                c => Item::R(c, c),
            }
        }
        fn class_atom(&mut self) -> Item {
            match self.bump() {
                '\\' => self.escape(),
                c => Item::R(c, c),
            }
        }
        fn number(&mut self) -> Option<usize> {
            let start = self.i;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.i += 1;
            }
            (self.i > start).then(|| {
                self.c[start..self.i]
                    .iter()
                    .collect::<String>()
                    .parse()
                    .unwrap()
            })
        }
        /// `{n}`, `{n,}`, `{n,m}`; anything else leaves `{` literal (Annex B).
        fn braces(&mut self) -> Option<(usize, usize)> {
            let save = self.i;
            self.i += 1;
            let r = self.number().and_then(|lo| {
                let hi = if self.eat(',') {
                    self.number().unwrap_or(usize::MAX)
                } else {
                    lo
                };
                self.eat('}').then_some((lo, hi))
            });
            if r.is_none() {
                self.i = save;
            }
            r
        }
        fn quant(&mut self, atom: Node) -> Node {
            let (min, max) = match self.peek() {
                Some('*') => (0, usize::MAX),
                Some('+') => (1, usize::MAX),
                Some('?') => (0, 1),
                Some('{') => match self.braces() {
                    Some(r) => return Node::Rep(Box::new(atom), r.0, r.1),
                    None => return atom,
                },
                _ => return atom,
            };
            self.i += 1;
            Node::Rep(Box::new(atom), min, max)
        }
    }

    impl Re {
        /// `input.match(re)`: captures (0 = whole match) or `None`.
        pub(super) fn exec<'s>(&self, s: &'s str) -> Option<Vec<Option<&'s str>>> {
            let mut caps: Caps = vec![None; self.groups + 1];
            let mut found: Option<(usize, Caps)> = None;
            m(&self.node, s, 0, &mut caps, &mut |end, c| {
                found = Some((end, c.clone()));
                true
            });
            let (end, mut caps) = found?;
            caps[0] = Some((0, end));
            Some(caps.into_iter().map(|x| x.map(|(a, b)| &s[a..b])).collect())
        }
    }

    fn item_matches(item: &Item, c: char) -> bool {
        match item {
            Item::R(a, b) => *a <= c && c <= *b,
            Item::Space => super::is_js_space(c),
            Item::Digit => c.is_ascii_digit(),
        }
    }

    type K<'a> = &'a mut dyn FnMut(usize, &mut Caps) -> bool;

    fn m(n: &Node, s: &str, pos: usize, caps: &mut Caps, k: K) -> bool {
        let next = s[pos..].chars().next();
        match n {
            Node::Ch(c) => next == Some(*c) && k(pos + c.len_utf8(), caps),
            Node::Any => match next {
                Some(c) if !matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}') => {
                    k(pos + c.len_utf8(), caps)
                }
                _ => false,
            },
            Node::Set(negated, items) => match next {
                Some(c) if items.iter().any(|it| item_matches(it, c)) != *negated => {
                    k(pos + c.len_utf8(), caps)
                }
                _ => false,
            },
            Node::Start => pos == 0 && k(pos, caps),
            Node::End => pos == s.len() && k(pos, caps),
            Node::Group(inner, None) => m(inner, s, pos, caps, k),
            Node::Group(inner, Some(g)) => {
                let g = *g;
                m(inner, s, pos, caps, &mut |end, c| {
                    let old = c[g];
                    c[g] = Some((pos, end));
                    if k(end, c) {
                        true
                    } else {
                        c[g] = old;
                        false
                    }
                })
            }
            Node::Look(inner, negative) => {
                let mut inner_caps = caps.clone();
                let found = m(inner, s, pos, &mut inner_caps, &mut |_, _| true);
                if *negative {
                    !found && k(pos, caps)
                } else if found {
                    let saved = std::mem::replace(caps, inner_caps);
                    if k(pos, caps) {
                        true
                    } else {
                        *caps = saved;
                        false
                    }
                } else {
                    false
                }
            }
            Node::Cat(v) => cat(v, s, pos, caps, k),
            Node::Alt(v) => {
                for alt in v {
                    let saved = caps.clone();
                    if m(alt, s, pos, caps, k) {
                        return true;
                    }
                    *caps = saved;
                }
                false
            }
            Node::Rep(inner, min, max) => rep(inner, *min, *max, 0, s, pos, caps, k),
        }
    }

    fn cat(v: &[Node], s: &str, pos: usize, caps: &mut Caps, k: K) -> bool {
        match v.split_first() {
            None => k(pos, caps),
            Some((head, tail)) => m(head, s, pos, caps, &mut |p, c| cat(tail, s, p, c, k)),
        }
    }

    /// Greedy repetition; an iteration matching empty after `min` fails (ES RepeatMatcher).
    #[allow(clippy::too_many_arguments)]
    fn rep(
        inner: &Node,
        min: usize,
        max: usize,
        count: usize,
        s: &str,
        pos: usize,
        caps: &mut Caps,
        k: K,
    ) -> bool {
        if count == 0 && matches!(inner, Node::Ch(_) | Node::Any | Node::Set(..)) {
            // Single-character body: collect the run, then backtrack from the longest.
            let mut ends = vec![pos];
            while ends.len() - 1 < max {
                let mut step = None;
                m(inner, s, *ends.last().unwrap(), caps, &mut |e, _| {
                    step = Some(e);
                    true
                });
                match step {
                    Some(e) => ends.push(e),
                    None => break,
                }
            }
            return (min..ends.len()).rev().any(|i| k(ends[i], caps));
        }
        if count < max {
            let more = m(inner, s, pos, caps, &mut |p, c| {
                if p == pos && count >= min {
                    return false;
                }
                rep(inner, min, max, count + 1, s, p, c, k)
            });
            if more {
                return true;
            }
        }
        count >= min && k(pos, caps)
    }
}
