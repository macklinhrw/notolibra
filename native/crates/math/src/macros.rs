//! `macros.ts`: KaTeX's built-in macros. String macros are generated into
//! `tables.rs`; the function macros are ported here, plus mhchem's `\ce`,
//! `\pu` and `\tripledash` (`contrib/mhchem`, loaded by the Electron app).

use crate::error::{ParseError, Result};
use crate::lexer::Token;
use crate::macro_expander::{Builtin, MacroDef, MacroExpander, MacroExpansion, MacroResult};
use crate::parse_node::Mode;
use crate::symbols::Group;
use crate::tables::STRING_MACROS;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::LazyLock;

static BUILTINS: LazyLock<HashMap<&'static str, Builtin>> = LazyLock::new(|| {
    let mut map: HashMap<&'static str, Builtin> = STRING_MACROS.iter().map(|&(k, v)| (k, Builtin::Str(v))).collect();
    let functions: [(&'static str, crate::macro_expander::MacroFn); 22] = [
        ("\\noexpand", noexpand),
        ("\\expandafter", expandafter),
        ("\\@firstoftwo", firstoftwo),
        ("\\@secondoftwo", secondoftwo),
        ("\\@ifnextchar", ifnextchar),
        ("\\TextOrMath", text_or_math),
        ("\\char", char_macro),
        ("\\newcommand", |c| newcommand(c, false, true, false)),
        ("\\renewcommand", |c| newcommand(c, true, false, false)),
        ("\\providecommand", |c| newcommand(c, true, true, true)),
        ("\\message", consume_one),
        ("\\errmessage", consume_one),
        ("\\show", show),
        ("\\dots", dots),
        ("\\dotso", dotso),
        ("\\dotsc", dotsc),
        ("\\cdots", cdots),
        ("\\tag@literal", tag_literal),
        ("\\bra@ket", |c| braket(c, false)),
        ("\\bra@set", |c| braket(c, true)),
        ("\\ce", |c| chem(c, "ce")),
        ("\\pu", |c| chem(c, "pu")),
    ];
    for (name, f) in functions {
        map.insert(name, Builtin::Func(f));
    }
    map.insert("\\tripledash", Builtin::Str(crate::mhchem::TRIPLEDASH));
    map
});

pub fn builtins() -> &'static HashMap<&'static str, Builtin> {
    &BUILTINS
}

fn tokens(tokens: Vec<Token>) -> MacroResult {
    MacroResult::Expansion(MacroExpansion { tokens, num_args: 0, delimiters: None, unexpandable: false })
}

fn text(s: &str) -> MacroResult {
    MacroResult::Text(s.to_owned())
}

fn noexpand(c: &mut MacroExpander) -> Result<MacroResult> {
    let mut t = c.pop_token()?;
    if c.is_expandable(&t.text) {
        t.noexpand = true;
        t.treat_as_relax = true;
    }
    Ok(tokens(vec![t]))
}

fn expandafter(c: &mut MacroExpander) -> Result<MacroResult> {
    let t = c.pop_token()?;
    c.expand_once(true)?;
    Ok(tokens(vec![t]))
}

fn firstoftwo(c: &mut MacroExpander) -> Result<MacroResult> {
    let mut args = c.consume_args(2, None)?;
    Ok(tokens(args.swap_remove(0)))
}

fn secondoftwo(c: &mut MacroExpander) -> Result<MacroResult> {
    let mut args = c.consume_args(2, None)?;
    Ok(tokens(args.swap_remove(1)))
}

fn ifnextchar(c: &mut MacroExpander) -> Result<MacroResult> {
    let mut args = c.consume_args(3, None)?;
    c.consume_spaces()?;
    let next = c.future_text()?;
    let matched = args[0].len() == 1 && args[0][0].text == next;
    Ok(tokens(if matched { args.swap_remove(1) } else { args.swap_remove(2) }))
}

fn text_or_math(c: &mut MacroExpander) -> Result<MacroResult> {
    let mut args = c.consume_args(2, None)?;
    Ok(tokens(if c.mode == Mode::Text { args.swap_remove(0) } else { args.swap_remove(1) }))
}

fn digit(text: &str) -> Option<u32> {
    let mut chars = text.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    c.to_digit(16)
}

/// The UTF-16 code unit at `index`, as `charCodeAt`.
fn char_code_at(text: &str, index: usize) -> u32 {
    text.encode_utf16().nth(index).map_or(0, |u| u as u32)
}

fn char_macro(c: &mut MacroExpander) -> Result<MacroResult> {
    let mut token = c.pop_token()?;
    let mut base = 0;
    let mut number: u32 = 0;
    if token.text == "'" {
        base = 8;
        token = c.pop_token()?;
    } else if token.text == "\"" {
        base = 16;
        token = c.pop_token()?;
    } else if token.text == "`" {
        token = c.pop_token()?;
        if token.text.starts_with('\\') {
            number = char_code_at(&token.text, 1);
        } else if token.text == "EOF" {
            return Err(ParseError::new("\\char` missing argument"));
        } else {
            number = char_code_at(&token.text, 0);
        }
    } else {
        base = 10;
    }
    if base > 0 {
        number = match digit(&token.text) {
            Some(d) if d < base => d,
            _ => return Err(ParseError::new(format!("Invalid base-{base} digit {}", token.text))),
        };
        while let Some(d) = digit(&c.future_text()?).filter(|&d| d < base) {
            number = number.wrapping_mul(base).wrapping_add(d);
            c.pop_token()?;
        }
    }
    Ok(MacroResult::Text(format!("\\@char{{{number}}}")))
}

fn newcommand(c: &mut MacroExpander, exists_ok: bool, nonexists_ok: bool, skip_if_exists: bool) -> Result<MacroResult> {
    let mut arg = c.consume_arg(None)?.tokens;
    if arg.len() != 1 {
        return Err(ParseError::new("\\newcommand's first argument must be a macro name"));
    }
    let name = arg[0].text.clone();
    let exists = c.is_defined(&name);
    if exists && !exists_ok {
        return Err(ParseError::new(format!("\\newcommand{{{name}}} attempting to redefine {name}; use \\renewcommand")));
    }
    if !exists && !nonexists_ok {
        return Err(ParseError::new(format!("\\renewcommand{{{name}}} when command {name} does not yet exist; use \\newcommand")));
    }
    let mut num_args = 0;
    arg = c.consume_arg(None)?.tokens;
    if arg.len() == 1 && arg[0].text == "[" {
        let mut arg_text = String::new();
        let mut token = c.expand_next_token()?;
        while token.text != "]" && token.text != "EOF" {
            arg_text.push_str(&token.text);
            token = c.expand_next_token()?;
        }
        let trimmed = arg_text.trim_matches(|ch: char| ch.is_whitespace());
        if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
            return Err(ParseError::new(format!("Invalid number of arguments: {arg_text}")));
        }
        num_args = trimmed.parse().unwrap_or(0);
        arg = c.consume_arg(None)?.tokens;
    }
    if !(exists && skip_if_exists) {
        c.macros.set(
            &name,
            Some(MacroDef::Tokens(Rc::new(MacroExpansion { tokens: arg, num_args, delimiters: None, unexpandable: false }))),
            false,
        );
    }
    Ok(text(""))
}

fn consume_one(c: &mut MacroExpander) -> Result<MacroResult> {
    c.consume_args(1, None)?;
    Ok(text(""))
}

fn show(c: &mut MacroExpander) -> Result<MacroResult> {
    c.pop_token()?;
    Ok(text(""))
}

/// `dotsByToken`.
fn dots_by_token(next: &str) -> Option<&'static str> {
    Some(match next {
        "," => "\\dotsc",
        "\\not"
        | "+"
        | "="
        | "<"
        | ">"
        | "-"
        | "*"
        | ":"
        | "\\DOTSB"
        | "\\coprod"
        | "\\bigvee"
        | "\\bigwedge"
        | "\\biguplus"
        | "\\bigcap"
        | "\\bigcup"
        | "\\prod"
        | "\\sum"
        | "\\bigotimes"
        | "\\bigoplus"
        | "\\bigodot"
        | "\\bigsqcup"
        | "\\And"
        | "\\longrightarrow"
        | "\\Longrightarrow"
        | "\\longleftarrow"
        | "\\Longleftarrow"
        | "\\longleftrightarrow"
        | "\\Longleftrightarrow"
        | "\\mapsto"
        | "\\longmapsto"
        | "\\hookrightarrow"
        | "\\doteq"
        | "\\mathbin"
        | "\\mathrel"
        | "\\relbar"
        | "\\Relbar"
        | "\\xrightarrow"
        | "\\xleftarrow" => "\\dotsb",
        "\\DOTSI" | "\\int" | "\\oint" | "\\iint" | "\\iiint" | "\\iiiint" | "\\idotsint" => "\\dotsi",
        "\\DOTSX" => "\\dotsx",
        _ => return None,
    })
}

fn dots(c: &mut MacroExpander) -> Result<MacroResult> {
    let next = c.expand_after_future()?.text;
    let thedots = if let Some(d) = dots_by_token(&next) {
        d
    } else if next.starts_with("\\not") {
        "\\dotsb"
    } else if let Some(sym) = crate::symbols::get(Mode::Math, &next)
        && matches!(sym.group, Group::Bin | Group::Rel)
    {
        "\\dotsb"
    } else {
        "\\dotso"
    };
    Ok(text(thedots))
}

/// `spaceAfterDots`.
fn space_after_dots(next: &str) -> bool {
    matches!(
        next,
        ")" | "]"
            | "\\rbrack"
            | "\\}"
            | "\\rbrace"
            | "\\rangle"
            | "\\rceil"
            | "\\rfloor"
            | "\\rgroup"
            | "\\rmoustache"
            | "\\right"
            | "\\bigr"
            | "\\biggr"
            | "\\Bigr"
            | "\\Biggr"
            | "$"
            | ";"
            | "."
            | ","
    )
}

fn dotso(c: &mut MacroExpander) -> Result<MacroResult> {
    let next = c.future_text()?;
    Ok(text(if space_after_dots(&next) { "\\ldots\\," } else { "\\ldots" }))
}

fn dotsc(c: &mut MacroExpander) -> Result<MacroResult> {
    let next = c.future_text()?;
    Ok(text(if space_after_dots(&next) && next != "," { "\\ldots\\," } else { "\\ldots" }))
}

fn cdots(c: &mut MacroExpander) -> Result<MacroResult> {
    let next = c.future_text()?;
    Ok(text(if space_after_dots(&next) { "\\@cdots\\," } else { "\\@cdots" }))
}

fn tag_literal(c: &mut MacroExpander) -> Result<MacroResult> {
    if c.macros.get("\\df@tag").is_some_and(|d| !macro_is_empty_string(&d)) {
        return Err(ParseError::new("Multiple \\tag"));
    }
    Ok(text("\\gdef\\df@tag{\\text{#1}}"))
}

/// JS truthiness of a macro value: only the empty string is falsy.
pub fn macro_is_empty_string(def: &MacroDef) -> bool {
    match def {
        MacroDef::Static(s) => s.is_empty(),
        MacroDef::Text(s) => s.is_empty(),
        _ => false,
    }
}

/// `braketHelper`: `\bra@ket` and `\bra@set`, which redefine `|` (and `\|`)
/// as `\middle` delimiters within their argument.
fn braket(c: &mut MacroExpander, one: bool) -> Result<MacroResult> {
    let left = c.consume_arg(None)?.tokens;
    let middle = Rc::new(c.consume_arg(None)?.tokens);
    let middle_double = Rc::new(c.consume_arg(None)?.tokens);
    let right = c.consume_arg(None)?.tokens;
    let old_middle = c.macros.get("|");
    let old_middle_double = c.macros.get("\\|");
    c.macros.begin_group();
    let mid_macro = |double: bool| -> MacroDef {
        let (middle, middle_double, old_middle, old_middle_double) =
            (middle.clone(), middle_double.clone(), old_middle.clone(), old_middle_double.clone());
        MacroDef::Closure(Rc::new(move |c: &mut MacroExpander| {
            if one {
                c.macros.set("|", old_middle.clone(), false);
                if !middle_double.is_empty() {
                    c.macros.set("\\|", old_middle_double.clone(), false);
                }
            }
            let mut doubled = double;
            if !double && !middle_double.is_empty() && c.future_text()? == "|" {
                c.pop_token()?;
                doubled = true;
            }
            Ok(tokens(if doubled { (*middle_double).clone() } else { (*middle).clone() }))
        }))
    };
    c.macros.set("|", Some(mid_macro(false)), false);
    if !middle_double.is_empty() {
        c.macros.set("\\|", Some(mid_macro(true)), false);
    }
    let arg = c.consume_arg(None)?.tokens;
    let mut reversed = right;
    reversed.extend(arg);
    reversed.extend(left);
    let mut expanded = c.expand_tokens(reversed)?;
    c.macros.end_group()?;
    expanded.reverse();
    Ok(tokens(expanded))
}

/// `chemParse` (`contrib/mhchem/mhchem.js`): rebuilds the argument's source
/// text from its tokens, then translates it to TeX.
fn chem(c: &mut MacroExpander, machine: &str) -> Result<MacroResult> {
    let args = c.consume_args(1, None)?;
    let toks = &args[0];
    let mut s = String::new();
    let mut expected = toks.last().and_then(|t| t.loc).map_or(0, |l| l.start);
    for tok in toks.iter().rev() {
        let start = tok.loc.map_or(0, |l| l.start);
        if start > expected {
            s.push(' ');
            expected = start;
        }
        s.push_str(&tok.text);
        expected += tok.text.len();
    }
    crate::mhchem::chem_parse(&s, machine).map(MacroResult::Text).map_err(ParseError::new)
}
