//! `Parser.ts` and `parseTree.ts`.

use crate::Settings;
use crate::error::{ParseError, Result};
use crate::functions::{self, ArgType, Context, FunctionSpec};
use crate::lexer::{Loc, Token};
use crate::macro_expander::{MacroDef, MacroExpander, is_implicit_command};
use crate::parse_node::{Kind, Mode, ParseNode, StyleStr};
use crate::symbols;
use crate::unicode;
use crate::units::{Measurement, valid_unit};
use std::rc::Rc;

/// The deepest expression nesting accepted.
const MAX_DEPTH: usize = 300;

/// `Parser.endOfExpression`.
fn end_of_expression(text: &str) -> bool {
    matches!(text, "}" | "\\endgroup" | "\\end" | "\\right" | "&")
}

pub struct Parser<'s> {
    pub mode: Mode,
    pub gullet: MacroExpander,
    pub settings: &'s Settings,
    pub leftright_depth: usize,
    pub next_token: Option<Token>,
    /// Expression nesting, bounded so deep input can't exhaust the stack
    /// (where KaTeX would throw a RangeError).
    depth: usize,
}

impl<'s> Parser<'s> {
    pub fn new(input: &str, settings: &'s Settings) -> Self {
        Parser {
            mode: Mode::Math,
            gullet: MacroExpander::new(input, settings.max_expand, Mode::Math),
            settings,
            leftright_depth: 0,
            next_token: None,
            depth: 0,
        }
    }

    /// `expect`.
    pub fn expect(&mut self, text: &str, consume: bool) -> Result<()> {
        let tok = self.fetch()?;
        if tok.text != text {
            let got = tok.text.clone();
            return Err(ParseError::at(format!("Expected '{text}', got '{got}'"), tok.loc));
        }
        if consume {
            self.consume();
        }
        Ok(())
    }

    pub fn consume(&mut self) {
        self.next_token = None;
    }

    /// `fetch`: the lookahead token, fully expanded.
    pub fn fetch(&mut self) -> Result<&mut Token> {
        if self.next_token.is_none() {
            self.next_token = Some(self.gullet.expand_next_token()?);
        }
        Ok(self.next_token.as_mut().unwrap())
    }

    pub fn fetch_text(&mut self) -> Result<String> {
        Ok(self.fetch()?.text.clone())
    }

    pub fn switch_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.gullet.switch_mode(mode);
    }

    /// `parse`.
    pub fn parse(&mut self) -> Result<Vec<ParseNode>> {
        self.gullet.begin_group();
        let result = (|| {
            let parse = self.parse_expression(false, None)?;
            self.expect("EOF", true)?;
            self.gullet.end_group()?;
            Ok(parse)
        })();
        self.gullet.end_groups();
        result
    }

    /// `subparse`: parses (reversed) tokens as a separate job.
    pub fn subparse(&mut self, tokens: Vec<Token>) -> Result<Vec<ParseNode>> {
        let old = self.next_token.take();
        self.gullet.push_token(Token::new("}", None));
        self.gullet.push_tokens(tokens);
        let parse = self.parse_expression(false, None)?;
        self.expect("}", true)?;
        self.next_token = old;
        Ok(parse)
    }

    /// `parseExpression`: a list of atoms up to `break_on` or an expression end.
    pub fn parse_expression(&mut self, break_on_infix: bool, break_on: Option<&'static str>) -> Result<Vec<ParseNode>> {
        if self.depth >= MAX_DEPTH {
            return Err(ParseError::internal("Maximum call stack size exceeded"));
        }
        self.depth += 1;
        let result = self.parse_expression_inner(break_on_infix, break_on);
        self.depth -= 1;
        result
    }

    fn parse_expression_inner(&mut self, break_on_infix: bool, break_on: Option<&'static str>) -> Result<Vec<ParseNode>> {
        let mut body = Vec::new();
        loop {
            if self.mode == Mode::Math {
                self.consume_spaces()?;
            }
            let lex = self.fetch_text()?;
            if end_of_expression(&lex) {
                break;
            }
            if break_on.is_some_and(|b| lex == b) {
                break;
            }
            if break_on_infix && functions::get(&lex).is_some_and(|f| f.infix) {
                break;
            }
            let Some(atom) = self.parse_atom(break_on)? else { break };
            if matches!(atom.kind, Kind::Internal) {
                continue;
            }
            body.push(atom);
        }
        if self.mode == Mode::Text {
            form_ligatures(&mut body);
        }
        self.handle_infix_nodes(body)
    }

    /// `handleInfixNodes`: rewrites `a \over b` as `\frac{a}{b}`.
    fn handle_infix_nodes(&mut self, body: Vec<ParseNode>) -> Result<Vec<ParseNode>> {
        let mut over_index = None;
        for (i, node) in body.iter().enumerate() {
            if let Kind::Infix { token, .. } = &node.kind {
                if over_index.is_some() {
                    return Err(ParseError::at("only one infix operator per group", token.as_ref().and_then(|t| t.loc)));
                }
                over_index = Some(i);
            }
        }
        let Some(over) = over_index else { return Ok(body) };
        let mut body = body;
        let denom_body = body.split_off(over + 1);
        let infix = body.pop().unwrap();
        let numer_body = body;
        let Kind::Infix { replace_with, .. } = &infix.kind else { unreachable!() };
        let replace_with = *replace_with;
        let wrap = |mut nodes: Vec<ParseNode>, mode: Mode| {
            if nodes.len() == 1 && matches!(nodes[0].kind, Kind::OrdGroup { .. }) {
                nodes.pop().unwrap()
            } else {
                ParseNode::ordgroup(mode, nodes)
            }
        };
        let numer = wrap(numer_body, self.mode);
        let denom = wrap(denom_body, self.mode);
        let node = if replace_with == "\\\\abovefrac" {
            self.call_function(replace_with, vec![numer, infix, denom], vec![], None, None)?
        } else {
            self.call_function(replace_with, vec![numer, denom], vec![], None, None)?
        };
        Ok(vec![node])
    }

    /// `handleSupSubscript`.
    fn handle_sup_subscript(&mut self, name: &str) -> Result<ParseNode> {
        let symbol_token = self.fetch()?.clone();
        self.consume();
        self.consume_spaces()?;
        let group = loop {
            let group = self.parse_group(name, None)?;
            match group {
                Some(ParseNode { kind: Kind::Internal, .. }) => continue,
                other => break other,
            }
        };
        group.ok_or_else(|| ParseError::at(format!("Expected group after '{}'", symbol_token.text), symbol_token.loc))
    }

    /// `formatUnsupportedCmd`: the command's text in the error colour.
    pub fn format_unsupported_cmd(&self, text: &str) -> ParseNode {
        let ords =
            text.encode_utf16().map(|u| ParseNode::new(Mode::Text, Kind::TextOrd { text: String::from_utf16_lossy(&[u]) })).collect();
        let text_node = ParseNode::new(self.mode, Kind::Text { body: ords, font: None });
        ParseNode::new(self.mode, Kind::Color { color: self.settings.error_color.clone(), body: vec![text_node] })
    }

    /// `parseAtom`: a group with optional super/subscripts.
    fn parse_atom(&mut self, break_on: Option<&'static str>) -> Result<Option<ParseNode>> {
        let mut base = self.parse_group("atom", break_on)?;
        if matches!(base, Some(ParseNode { kind: Kind::Internal, .. })) {
            return Ok(base);
        }
        if self.mode == Mode::Text {
            return Ok(base);
        }
        let mut superscript: Option<ParseNode> = None;
        let mut subscript: Option<ParseNode> = None;
        loop {
            self.consume_spaces()?;
            let lex = self.fetch()?.clone();
            if lex.text == "\\limits" || lex.text == "\\nolimits" {
                let limits = lex.text == "\\limits";
                match base.as_mut().map(|b| &mut b.kind) {
                    Some(Kind::Op(op)) => {
                        op.limits = limits;
                        op.always_handle_sup_sub = true;
                    }
                    Some(Kind::OperatorName { always_handle_sup_sub, limits: l, .. }) => {
                        if *always_handle_sup_sub {
                            *l = limits;
                        }
                    }
                    _ => return Err(ParseError::at("Limit controls must follow a math operator", lex.loc)),
                }
                self.consume();
            } else if lex.text == "^" {
                if superscript.is_some() {
                    return Err(ParseError::at("Double superscript", lex.loc));
                }
                superscript = Some(self.handle_sup_subscript("superscript")?);
            } else if lex.text == "_" {
                if subscript.is_some() {
                    return Err(ParseError::at("Double subscript", lex.loc));
                }
                subscript = Some(self.handle_sup_subscript("subscript")?);
            } else if lex.text == "'" {
                if superscript.is_some() {
                    return Err(ParseError::at("Double superscript", lex.loc));
                }
                let prime = ParseNode::new(self.mode, Kind::TextOrd { text: "\\prime".into() });
                let mut primes = vec![prime.clone()];
                self.consume();
                while self.fetch()?.text == "'" {
                    primes.push(prime.clone());
                    self.consume();
                }
                if self.fetch()?.text == "^" {
                    primes.push(self.handle_sup_subscript("superscript")?);
                }
                superscript = Some(ParseNode::ordgroup(self.mode, primes));
            } else if let Some(plain) = unicode::sub_or_sup(&lex.text) {
                let is_sub = unicode::is_unicode_sub(&lex.text);
                let mut tokens = vec![Token::new(plain, None)];
                self.consume();
                loop {
                    let token = self.fetch_text()?;
                    let Some(plain) = unicode::sub_or_sup(&token) else { break };
                    if unicode::is_unicode_sub(&token) != is_sub {
                        break;
                    }
                    tokens.insert(0, Token::new(plain, None));
                    self.consume();
                }
                let body = self.subparse(tokens)?;
                let group = ParseNode::ordgroup(Mode::Math, body);
                if is_sub {
                    subscript = Some(group);
                } else {
                    superscript = Some(group);
                }
            } else {
                break;
            }
        }
        if superscript.is_some() || subscript.is_some() {
            Ok(Some(ParseNode::new(
                self.mode,
                Kind::SupSub { base: base.map(Box::new), sup: superscript.map(Box::new), sub: subscript.map(Box::new) },
            )))
        } else {
            Ok(base)
        }
    }

    /// `parseFunction`.
    pub fn parse_function(&mut self, break_on: Option<&'static str>, name: Option<&str>) -> Result<Option<ParseNode>> {
        let token = self.fetch()?.clone();
        let func = token.text.clone();
        let Some(spec) = functions::get(&func) else { return Ok(None) };
        self.consume();
        if let Some(name) = name
            && name != "atom"
            && !spec.allowed_in_argument
        {
            return Err(ParseError::at(format!("Got function '{func}' with no arguments as {name}"), token.loc));
        } else if self.mode == Mode::Text && !spec.allowed_in_text {
            return Err(ParseError::at(format!("Can't use function '{func}' in text mode"), token.loc));
        } else if self.mode == Mode::Math && !spec.allowed_in_math {
            return Err(ParseError::at(format!("Can't use function '{func}' in math mode"), token.loc));
        }
        let (args, opt_args) = self.parse_arguments(&func, &ArgsSpec::of(spec))?;
        self.call_function(&func, args, opt_args, Some(token), break_on).map(Some)
    }

    /// `callFunction`.
    pub fn call_function(
        &mut self,
        name: &str,
        args: Vec<ParseNode>,
        opt_args: Vec<Option<ParseNode>>,
        token: Option<Token>,
        break_on: Option<&'static str>,
    ) -> Result<ParseNode> {
        let Some(spec) = functions::get(name) else {
            return Err(ParseError::new(format!("No function handler for {name}")));
        };
        let context = Context { func_name: name.to_owned(), token, break_on_token_text: break_on };
        (spec.handler)(self, &context, args, opt_args)
    }

    /// `parseArguments`.
    pub fn parse_arguments(&mut self, func: &str, spec: &ArgsSpec) -> Result<(Vec<ParseNode>, Vec<Option<ParseNode>>)> {
        let total = spec.num_args + spec.num_optional_args;
        let mut args = Vec::new();
        let mut opt_args: Vec<Option<ParseNode>> = Vec::new();
        for i in 0..total {
            let mut arg_type = spec.arg_types.get(i).copied();
            let is_optional = i < spec.num_optional_args;
            if (spec.primitive && arg_type.is_none()) || (spec.is_sqrt && i == 1 && opt_args.first().is_none_or(|o| o.is_none())) {
                arg_type = Some(ArgType::Primitive);
            }
            let arg = self.parse_group_of_type(&format!("argument to '{func}'"), arg_type, is_optional)?;
            if is_optional {
                opt_args.push(arg);
            } else if let Some(arg) = arg {
                args.push(arg);
            } else {
                return Err(ParseError::new("Null argument, please report this as a bug"));
            }
        }
        Ok((args, opt_args))
    }

    /// `parseGroupOfType`.
    fn parse_group_of_type(&mut self, name: &str, ty: Option<ArgType>, optional: bool) -> Result<Option<ParseNode>> {
        match ty {
            Some(ArgType::Color) => self.parse_color_group(optional),
            Some(ArgType::Size) => self.parse_size_group(optional),
            Some(ArgType::Url) => self.parse_url_group(optional),
            Some(ArgType::Math) => self.parse_argument_group(optional, Some(Mode::Math)),
            Some(ArgType::Text) => self.parse_argument_group(optional, Some(Mode::Text)),
            Some(ArgType::Hbox) => {
                let group = self.parse_argument_group(optional, Some(Mode::Text))?;
                Ok(group.map(|g| {
                    let mode = g.mode;
                    ParseNode::new(mode, Kind::Styling { style: StyleStr::Text, reset_font: true, body: vec![g] })
                }))
            }
            Some(ArgType::Raw) => {
                let token = self.parse_string_group(optional)?;
                Ok(token.map(|t| ParseNode::new(Mode::Text, Kind::Raw { string: t.text })))
            }
            Some(ArgType::Primitive) => {
                if optional {
                    return Err(ParseError::new("A primitive argument cannot be optional"));
                }
                let group = self.parse_group(name, None)?;
                match group {
                    Some(g) => Ok(Some(g)),
                    None => {
                        let loc = self.fetch()?.loc;
                        Err(ParseError::at(format!("Expected group as {name}"), loc))
                    }
                }
            }
            Some(ArgType::Original) | None => self.parse_argument_group(optional, None),
        }
    }

    /// `consumeSpaces`.
    pub fn consume_spaces(&mut self) -> Result<()> {
        while self.fetch()?.text == " " {
            self.consume();
        }
        Ok(())
    }

    /// `parseStringGroup`.
    fn parse_string_group(&mut self, optional: bool) -> Result<Option<Token>> {
        let Some(mut arg_token) = self.gullet.scan_argument(optional)? else { return Ok(None) };
        let mut s = String::new();
        loop {
            let next = self.fetch()?;
            if next.text == "EOF" {
                break;
            }
            s.push_str(&next.text);
            self.consume();
        }
        self.consume();
        arg_token.text = s;
        Ok(Some(arg_token))
    }

    /// `parseRegexGroup` for the size regex
    /// `/^[-+]? *(?:$|\d+|\d+\.\d*|\.\d*) *[a-z]{0,2} *$/`.
    fn parse_size_regex_group(&mut self) -> Result<Token> {
        let first = self.fetch()?.clone();
        let mut last = first.clone();
        let mut s = String::new();
        loop {
            let next = self.fetch()?.clone();
            if next.text == "EOF" || !size_prefix_ok(&format!("{s}{}", next.text)) {
                break;
            }
            s.push_str(&next.text);
            last = next;
            self.consume();
        }
        if s.is_empty() {
            return Err(ParseError::at(format!("Invalid size: '{}'", first.text), first.loc));
        }
        Ok(first.range(&last, s))
    }

    /// `parseColorGroup`.
    fn parse_color_group(&mut self, optional: bool) -> Result<Option<ParseNode>> {
        let Some(res) = self.parse_string_group(optional)? else { return Ok(None) };
        let text = res.text.as_str();
        let hex = |s: &str| s.chars().all(|c| c.is_ascii_hexdigit());
        let valid = (text.starts_with('#') && matches!(text.len(), 4 | 5 | 7 | 9) && hex(&text[1..]))
            || (text.len() == 6 && hex(text))
            || (!text.is_empty() && text.chars().all(|c| c.is_ascii_alphabetic()));
        if !valid {
            return Err(ParseError::at(format!("Invalid color: '{text}'"), res.loc));
        }
        let color = if text.len() == 6 && hex(text) { format!("#{text}") } else { text.to_owned() };
        Ok(Some(ParseNode::new(self.mode, Kind::ColorToken { color: color.into() })))
    }

    /// `parseSizeGroup`.
    pub fn parse_size_group(&mut self, optional: bool) -> Result<Option<ParseNode>> {
        self.gullet.consume_spaces()?;
        let res = if !optional && self.gullet.future()?.text != "{" {
            Some(self.parse_size_regex_group()?)
        } else {
            self.parse_string_group(optional)?
        };
        let Some(mut res) = res else { return Ok(None) };
        let mut is_blank = false;
        if !optional && res.text.is_empty() {
            res.text = "0pt".into();
            is_blank = true;
        }
        let Some((number, unit)) = parse_size(&res.text) else {
            return Err(ParseError::at(format!("Invalid size: '{}'", res.text), res.loc));
        };
        if !valid_unit(&unit) {
            return Err(ParseError::at(format!("Invalid unit: '{unit}'"), res.loc));
        }
        Ok(Some(ParseNode::new(self.mode, Kind::Size { value: Measurement { number, unit }, is_blank })))
    }

    /// `parseUrlGroup`.
    fn parse_url_group(&mut self, optional: bool) -> Result<Option<ParseNode>> {
        self.gullet.lexer.set_catcode('%', 13);
        self.gullet.lexer.set_catcode('~', 12);
        let res = self.parse_string_group(optional);
        self.gullet.lexer.set_catcode('%', 14);
        self.gullet.lexer.set_catcode('~', 13);
        let Some(res) = res? else { return Ok(None) };
        let mut url = String::new();
        let mut chars = res.text.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\\' && chars.peek().is_some_and(|n| "#$%&~_^{}".contains(*n)) {
                url.push(chars.next().unwrap());
            } else {
                url.push(c);
            }
        }
        Ok(Some(ParseNode::new(self.mode, Kind::Url { url })))
    }

    /// `parseArgumentGroup`.
    fn parse_argument_group(&mut self, optional: bool, mode: Option<Mode>) -> Result<Option<ParseNode>> {
        let Some(arg_token) = self.gullet.scan_argument(optional)? else { return Ok(None) };
        let outer = self.mode;
        if let Some(mode) = mode {
            self.switch_mode(mode);
        }
        self.gullet.begin_group();
        let expression = self.parse_expression(false, Some("EOF"))?;
        self.expect("EOF", true)?;
        self.gullet.end_group()?;
        let result = ParseNode::with_loc(self.mode, arg_token.loc, Kind::OrdGroup { body: expression, semisimple: false });
        if mode.is_some() {
            self.switch_mode(outer);
        }
        Ok(Some(result))
    }

    /// `parseGroup`: a nucleus, a braced expression, or a function.
    pub fn parse_group(&mut self, name: &str, break_on: Option<&'static str>) -> Result<Option<ParseNode>> {
        let first = self.fetch()?.clone();
        let text = first.text.clone();
        if text == "{" || text == "\\begingroup" {
            self.consume();
            let group_end = if text == "{" { "}" } else { "\\endgroup" };
            self.gullet.begin_group();
            let expression = self.parse_expression(false, Some(group_end))?;
            let last = self.fetch()?.clone();
            self.expect(group_end, true)?;
            self.gullet.end_group()?;
            return Ok(Some(ParseNode::with_loc(
                self.mode,
                Loc::range(first.loc, last.loc),
                Kind::OrdGroup { body: expression, semisimple: text == "\\begingroup" },
            )));
        }
        let mut result = self.parse_function(break_on, Some(name))?;
        if result.is_none() {
            result = self.parse_symbol()?;
        }
        if result.is_none() && text.starts_with('\\') && !is_implicit_command(&text) {
            result = Some(self.format_unsupported_cmd(&text));
            self.consume();
        }
        Ok(result)
    }

    /// `parseSymbol`: a single character or `\verb`.
    fn parse_symbol(&mut self) -> Result<Option<ParseNode>> {
        let nucleus = self.fetch()?.clone();
        let mut text = nucleus.text.clone();
        if let Some(rest) = text.strip_prefix("\\verb")
            && rest.chars().next().is_some_and(|c| !c.is_ascii_alphabetic())
        {
            self.consume();
            let mut arg = rest.to_owned();
            let star = arg.starts_with('*');
            if star {
                arg.remove(0);
            }
            let first = arg.chars().next();
            if arg.chars().count() < 2 || first != arg.chars().last() {
                return Err(ParseError::new("\\verb assertion failed --\n                    please report what input caused this bug"));
            }
            let inner: String = {
                let mut c = arg.chars();
                c.next();
                c.next_back();
                c.collect()
            };
            return Ok(Some(ParseNode::new(Mode::Text, Kind::Verb { body: inner, star })));
        }
        // Expand an accented base symbol per `unicodeSymbols`.
        if let Some(first) = text.chars().next()
            && let Some(decomposed) = unicode::unicode_symbol(first)
            && symbols::get(self.mode, &first.to_string()).is_none()
        {
            text = format!("{decomposed}{}", &text[first.len_utf8()..]);
        }
        // Strip combining characters.
        let marks_start = text.char_indices().rev().take_while(|(_, c)| unicode::is_combining(*c)).last().map(|(i, _)| i);
        let mut marks = String::new();
        if let Some(start) = marks_start {
            marks = text[start..].to_owned();
            text.truncate(start);
            if text == "i" {
                text = "\u{0131}".into();
            } else if text == "j" {
                text = "\u{0237}".into();
            }
        }
        let loc = nucleus.loc;
        let mut symbol = if let Some(sym) = symbols::get(self.mode, &text) {
            let kind = if sym.group.is_atom() {
                Kind::Atom { family: sym.group, text }
            } else {
                match sym.group {
                    symbols::Group::AccentToken => Kind::AccentToken { text },
                    symbols::Group::MathOrd => Kind::MathOrd { text },
                    symbols::Group::OpToken => Kind::OpToken { text },
                    symbols::Group::Spacing => Kind::Spacing { text },
                    _ => Kind::TextOrd { text },
                }
            };
            ParseNode::with_loc(self.mode, loc, kind)
        } else if crate::font_metrics::char_code_at0(&text) >= 0x80 {
            ParseNode::with_loc(Mode::Text, loc, Kind::TextOrd { text })
        } else {
            return Ok(None);
        };
        self.consume();
        for accent in marks.chars() {
            let Some((text_cmd, math_cmd)) = unicode::unicode_accent(accent) else {
                return Err(ParseError::at(format!("Unknown accent ' {accent}'"), loc));
            };
            let command = if self.mode == Mode::Math { math_cmd.unwrap_or(text_cmd) } else { text_cmd };
            symbol = ParseNode::with_loc(
                self.mode,
                loc,
                Kind::Accent { label: command.into(), is_stretchy: false, is_shifty: true, base: Box::new(symbol) },
            );
        }
        Ok(Some(symbol))
    }
}

/// The argument-parsing part of a function or environment spec.
pub struct ArgsSpec {
    pub num_args: usize,
    pub num_optional_args: usize,
    pub arg_types: &'static [ArgType],
    pub primitive: bool,
    pub is_sqrt: bool,
}

impl ArgsSpec {
    pub fn of(spec: &FunctionSpec) -> ArgsSpec {
        ArgsSpec {
            num_args: spec.num_args,
            num_optional_args: spec.num_optional_args,
            arg_types: spec.arg_types,
            primitive: spec.primitive,
            is_sqrt: spec.is_sqrt,
        }
    }
}

/// `formLigatures`: `--`, `---`, ` `` ` and `''` in text mode.
fn form_ligatures(group: &mut Vec<ParseNode>) {
    let text_of = |n: &ParseNode| if let Kind::TextOrd { text } = &n.kind { Some(text.clone()) } else { None };
    let mut n = group.len() as isize - 1;
    let mut i: isize = 0;
    while i < n {
        let iu = i as usize;
        let Some(v) = text_of(&group[iu]) else {
            i += 1;
            continue;
        };
        let Some(next) = group.get(iu + 1).and_then(text_of) else {
            i += 1;
            continue;
        };
        if v == "-" && next == "-" {
            let three = i + 1 < n && group.get(iu + 2).and_then(text_of).is_some_and(|t| t == "-");
            let (count, text) = if three { (3, "---") } else { (2, "--") };
            let loc = Loc::range(group[iu].loc, group[iu + count - 1].loc);
            group.splice(iu..iu + count, [ParseNode::with_loc(Mode::Text, loc, Kind::TextOrd { text: text.into() })]);
            n -= count as isize - 1;
        }
        // Re-read after a possible splice, as KaTeX checks `v` (the old text) and `next.text`.
        if (v == "'" || v == "`")
            && let Some(nt) = group.get(iu + 1).and_then(text_of)
            && nt == v
        {
            let loc = Loc::range(group[iu].loc, group[iu + 1].loc);
            group.splice(iu..iu + 2, [ParseNode::with_loc(Mode::Text, loc, Kind::TextOrd { text: format!("{v}{v}") })]);
            n -= 1;
        }
        i += 1;
    }
}

/// `/^[-+]? *(?:$|\d+|\d+\.\d*|\.\d*) *[a-z]{0,2} *$/`.
fn size_prefix_ok(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        i += 1;
    }
    while i < b.len() && b[i] == b' ' {
        i += 1;
    }
    let digits = |i: &mut usize| {
        let start = *i;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
        *i - start
    };
    if i == b.len() {
        return true;
    }
    let d = digits(&mut i);
    if i < b.len() && b[i] == b'.' {
        i += 1;
        digits(&mut i);
    } else if d == 0 {
        return false;
    }
    while i < b.len() && b[i] == b' ' {
        i += 1;
    }
    let mut letters = 0;
    while i < b.len() && b[i].is_ascii_lowercase() && letters < 2 {
        i += 1;
        letters += 1;
    }
    while i < b.len() && b[i] == b' ' {
        i += 1;
    }
    i == b.len()
}

/// `/([-+]?) *(\d+(?:\.\d*)?|\.\d+) *([a-z]{2})/` (unanchored).
fn parse_size(text: &str) -> Option<(f64, String)> {
    let b = text.as_bytes();
    for start in 0..b.len() {
        let mut i = start;
        let mut sign = "";
        if b[i] == b'-' || b[i] == b'+' {
            sign = if b[i] == b'-' { "-" } else { "+" };
            i += 1;
        }
        while i < b.len() && b[i] == b' ' {
            i += 1;
        }
        let num_start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i > num_start {
            if i < b.len() && b[i] == b'.' {
                i += 1;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
            }
        } else if i < b.len() && b[i] == b'.' && i + 1 < b.len() && b[i + 1].is_ascii_digit() {
            i += 1;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
        } else {
            continue;
        }
        let number = &text[num_start..i];
        while i < b.len() && b[i] == b' ' {
            i += 1;
        }
        if i + 2 <= b.len() && b[i].is_ascii_lowercase() && b[i + 1].is_ascii_lowercase() {
            let unit = &text[i..i + 2];
            let value: f64 = format!("{sign}{number}").parse().ok()?;
            return Some((value, unit.to_owned()));
        }
    }
    None
}

/// `parseTree`.
pub fn parse_tree(input: &str, settings: &Settings) -> Result<Vec<ParseNode>> {
    let mut parser = Parser::new(input, settings);
    parser.gullet.macros.delete_current("\\df@tag");
    let mut tree = parser.parse()?;
    parser.gullet.macros.delete_current("\\current@color");
    parser.gullet.macros.delete_current("\\color");
    let has_tag = parser.gullet.macros.get("\\df@tag").is_some_and(|d| !crate::macros::macro_is_empty_string(&d));
    if has_tag {
        if !settings.display_mode {
            return Err(ParseError::new("\\tag works only in display equations"));
        }
        let tag = parser.subparse(vec![Token::new("\\df@tag", None)])?;
        tree = vec![ParseNode::new(Mode::Text, Kind::Tag { body: tree, tag })];
    }
    Ok(tree)
}

/// Sets a string-valued macro (`macros.set(name, "…")`).
pub fn set_text_macro(parser: &mut Parser, name: &str, value: &str, global: bool) {
    parser.gullet.macros.set(name, Some(MacroDef::Text(Rc::from(value))), global);
}
