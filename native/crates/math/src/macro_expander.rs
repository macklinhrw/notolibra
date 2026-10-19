//! `MacroExpander.ts` (the "gullet"), `Namespace.ts` and `defineMacro.ts`.

use crate::error::{ParseError, Result};
use crate::lexer::{Lexer, Loc, Token};
use crate::parse_node::Mode;
use std::collections::HashMap;
use std::rc::Rc;

/// `MacroExpansion`: tokens in reverse order.
#[derive(Clone, Debug, Default)]
pub struct MacroExpansion {
    pub tokens: Vec<Token>,
    pub num_args: usize,
    pub delimiters: Option<Vec<Vec<String>>>,
    pub unexpandable: bool,
}

/// What a function macro returns.
pub enum MacroResult {
    Text(String),
    Expansion(MacroExpansion),
}

pub type MacroFn = fn(&mut MacroExpander) -> Result<MacroResult>;
pub type MacroClosure = Rc<dyn Fn(&mut MacroExpander) -> Result<MacroResult>>;

/// `MacroDefinition`.
#[derive(Clone)]
pub enum MacroDef {
    Static(&'static str),
    Text(Rc<str>),
    Tokens(Rc<MacroExpansion>),
    Builtin(MacroFn),
    Closure(MacroClosure),
}

/// A built-in macro (Sync, so the table can be static).
#[derive(Clone, Copy)]
pub enum Builtin {
    Str(&'static str),
    Func(MacroFn),
}

/// `Namespace<MacroDefinition>`: definitions with TeX's group undo stack.
pub struct Namespace {
    current: HashMap<String, MacroDef>,
    builtins: &'static HashMap<&'static str, Builtin>,
    undef_stack: Vec<HashMap<String, Option<MacroDef>>>,
}

impl Namespace {
    pub fn new(builtins: &'static HashMap<&'static str, Builtin>) -> Self {
        Namespace { current: HashMap::new(), builtins, undef_stack: Vec::new() }
    }

    pub fn begin_group(&mut self) {
        self.undef_stack.push(HashMap::new());
    }

    pub fn end_group(&mut self) -> Result<()> {
        let Some(undefs) = self.undef_stack.pop() else {
            return Err(ParseError::new("Unbalanced namespace destruction: attempt to pop global namespace; please report this as a bug"));
        };
        for (key, value) in undefs {
            match value {
                None => {
                    self.current.remove(&key);
                }
                Some(v) => {
                    self.current.insert(key, v);
                }
            }
        }
        Ok(())
    }

    pub fn end_groups(&mut self) {
        while !self.undef_stack.is_empty() {
            let _ = self.end_group();
        }
    }

    pub fn has(&self, name: &str) -> bool {
        self.current.contains_key(name) || self.builtins.contains_key(name)
    }

    pub fn get(&self, name: &str) -> Option<MacroDef> {
        if let Some(def) = self.current.get(name) {
            return Some(def.clone());
        }
        self.builtins.get(name).map(|b| match *b {
            Builtin::Str(s) => MacroDef::Static(s),
            Builtin::Func(f) => MacroDef::Builtin(f),
        })
    }

    /// `set`; `None` deletes.
    pub fn set(&mut self, name: &str, value: Option<MacroDef>, global: bool) {
        if global {
            for undefs in &mut self.undef_stack {
                undefs.remove(name);
            }
            if let Some(top) = self.undef_stack.last_mut() {
                top.insert(name.to_owned(), value.clone());
            }
        } else if let Some(top) = self.undef_stack.last_mut()
            && !top.contains_key(name)
        {
            top.insert(name.to_owned(), self.current.get(name).cloned());
        }
        match value {
            None => {
                self.current.remove(name);
            }
            Some(v) => {
                self.current.insert(name.to_owned(), v);
            }
        }
    }

    /// Deletes `name` from the current definitions only (`delete macros.current[name]`).
    pub fn delete_current(&mut self, name: &str) {
        self.current.remove(name);
    }
}

/// `MacroArg`.
pub struct MacroArg {
    pub tokens: Vec<Token>,
    pub start: Token,
    pub end: Token,
}

/// `implicitCommands`.
pub fn is_implicit_command(name: &str) -> bool {
    matches!(name, "^" | "_" | "\\limits" | "\\nolimits")
}

/// `MacroExpander`.
pub struct MacroExpander {
    pub max_expand: usize,
    pub expansion_count: usize,
    pub lexer: Lexer,
    pub macros: Namespace,
    /// Tokens in reverse order.
    pub stack: Vec<Token>,
    pub mode: Mode,
}

impl MacroExpander {
    pub fn new(input: &str, max_expand: usize, mode: Mode) -> Self {
        MacroExpander {
            max_expand,
            expansion_count: 0,
            lexer: Lexer::new(input),
            macros: Namespace::new(crate::macros::builtins()),
            stack: Vec::new(),
            mode,
        }
    }


    pub fn switch_mode(&mut self, mode: Mode) {
        self.mode = mode;
    }

    pub fn begin_group(&mut self) {
        self.macros.begin_group();
    }

    pub fn end_group(&mut self) -> Result<()> {
        self.macros.end_group()
    }

    pub fn end_groups(&mut self) {
        self.macros.end_groups();
    }

    /// `future`: the next unexpanded token, left on the stack.
    pub fn future(&mut self) -> Result<&Token> {
        if self.stack.is_empty() {
            let token = self.lexer.lex()?;
            self.stack.push(token);
        }
        Ok(self.stack.last().unwrap())
    }

    pub fn future_text(&mut self) -> Result<String> {
        Ok(self.future()?.text.clone())
    }

    pub fn pop_token(&mut self) -> Result<Token> {
        self.future()?;
        Ok(self.stack.pop().unwrap())
    }

    pub fn push_token(&mut self, token: Token) {
        self.stack.push(token);
    }

    pub fn push_tokens(&mut self, tokens: Vec<Token>) {
        self.stack.extend(tokens);
    }

    /// `scanArgument`: finds an argument without expanding it and pushes it
    /// back followed by an EOF marker.
    pub fn scan_argument(&mut self, optional: bool) -> Result<Option<Token>> {
        let (start, tokens, end);
        if optional {
            self.consume_spaces()?;
            if self.future()?.text != "[" {
                return Ok(None);
            }
            start = self.pop_token()?;
            let arg = self.consume_arg(Some(&["]".to_owned()]))?;
            tokens = arg.tokens;
            end = arg.end;
        } else {
            let arg = self.consume_arg(None)?;
            tokens = arg.tokens;
            start = arg.start;
            end = arg.end;
        }
        self.push_token(Token::new("EOF", end.loc));
        self.push_tokens(tokens);
        Ok(Some(Token::new("", Loc::range(start.loc, end.loc))))
    }

    pub fn consume_spaces(&mut self) -> Result<()> {
        while self.future()?.text == " " {
            self.stack.pop();
        }
        Ok(())
    }

    /// `consumeArg`.
    pub fn consume_arg(&mut self, delims: Option<&[String]>) -> Result<MacroArg> {
        let delims = delims.filter(|d| !d.is_empty());
        let is_delimited = delims.is_some();
        if !is_delimited {
            self.consume_spaces()?;
        }
        let start = self.future()?.clone();
        let mut tokens: Vec<Token> = Vec::new();
        let mut depth: i32 = 0;
        let mut matched = 0;
        let mut tok;
        loop {
            tok = self.pop_token()?;
            tokens.push(tok.clone());
            if tok.text == "{" {
                depth += 1;
            } else if tok.text == "}" {
                depth -= 1;
                if depth == -1 {
                    return Err(ParseError::at("Extra }", tok.loc));
                }
            } else if tok.text == "EOF" {
                let expected = delims.map_or("}".to_owned(), |d| d[matched].clone());
                return Err(ParseError::at(format!("Unexpected end of input in a macro argument, expected '{expected}'"), tok.loc));
            }
            if let Some(delims) = delims {
                if (depth == 0 || (depth == 1 && delims[matched] == "{")) && tok.text == delims[matched] {
                    matched += 1;
                    if matched == delims.len() {
                        tokens.truncate(tokens.len() - matched);
                        break;
                    }
                } else {
                    matched = 0;
                }
            }
            if !(depth != 0 || is_delimited) {
                break;
            }
        }
        if start.text == "{" && tokens.last().is_some_and(|t| t.text == "}") {
            tokens.pop();
            tokens.remove(0);
        }
        tokens.reverse();
        Ok(MacroArg { tokens, start, end: tok })
    }

    /// `consumeArgs`.
    pub fn consume_args(&mut self, num_args: usize, delimiters: Option<&[Vec<String>]>) -> Result<Vec<Vec<Token>>> {
        if let Some(delimiters) = delimiters {
            if delimiters.len() != num_args + 1 {
                return Err(ParseError::new("The length of delimiters doesn't match the number of args!"));
            }
            for delim in &delimiters[0] {
                let tok = self.pop_token()?;
                if *delim != tok.text {
                    return Err(ParseError::at("Use of the macro doesn't match its definition", tok.loc));
                }
            }
        }
        let mut args = Vec::with_capacity(num_args);
        for i in 0..num_args {
            let delims = delimiters.map(|d| d[i + 1].as_slice());
            args.push(self.consume_arg(delims)?.tokens);
        }
        Ok(args)
    }

    pub fn count_expansion(&mut self, amount: usize) -> Result<()> {
        self.expansion_count += amount;
        if self.expansion_count > self.max_expand {
            return Err(ParseError::new("Too many expansions: infinite loop or need to increase maxExpand setting"));
        }
        Ok(())
    }

    /// `expandOnce`: `None` when the next token is not expandable (it stays
    /// on the stack), else the number of tokens pushed.
    pub fn expand_once(&mut self, expandable_only: bool) -> Result<Option<usize>> {
        let top = self.pop_token()?;
        let name = top.text.clone();
        let expansion = if top.noexpand { None } else { self.get_expansion(&name)? };
        let expansion = match expansion {
            Some(e) if !(expandable_only && e.unexpandable) => e,
            other => {
                if expandable_only && other.is_none() && name.starts_with('\\') && !self.is_defined(&name) {
                    return Err(ParseError::new(format!("Undefined control sequence: {name}")));
                }
                self.push_token(top);
                return Ok(None);
            }
        };
        self.count_expansion(1)?;
        let mut tokens = expansion.tokens.clone();
        let args = self.consume_args(expansion.num_args, expansion.delimiters.as_deref())?;
        if expansion.num_args > 0 {
            let mut i = tokens.len();
            while i > 0 {
                i -= 1;
                if tokens[i].text == "#" {
                    if i == 0 {
                        return Err(ParseError::at("Incomplete placeholder at end of macro body", tokens[i].loc));
                    }
                    i -= 1;
                    let next = tokens[i].text.clone();
                    if next == "#" {
                        tokens.remove(i + 1);
                    } else if next.len() == 1 && matches!(next.as_bytes()[0], b'1'..=b'9') {
                        let n = (next.as_bytes()[0] - b'0') as usize;
                        let Some(arg) = args.get(n - 1) else {
                            return Err(ParseError::new("undefined is not iterable"));
                        };
                        tokens.splice(i..i + 2, arg.iter().cloned());
                    } else {
                        return Err(ParseError::at("Not a valid argument number", tokens[i].loc));
                    }
                }
            }
        }
        let count = tokens.len();
        self.push_tokens(tokens);
        Ok(Some(count))
    }

    /// `expandAfterFuture`.
    pub fn expand_after_future(&mut self) -> Result<Token> {
        self.expand_once(false)?;
        Ok(self.future()?.clone())
    }

    /// `expandNextToken`: the first non-expandable token.
    pub fn expand_next_token(&mut self) -> Result<Token> {
        loop {
            if self.expand_once(false)?.is_none() {
                let mut token = self.stack.pop().unwrap();
                if token.treat_as_relax {
                    token.text = "\\relax".into();
                }
                return Ok(token);
            }
        }
    }

    /// `expandMacro`.
    pub fn expand_macro(&mut self, name: &str) -> Result<Option<Vec<Token>>> {
        if self.macros.has(name) { self.expand_tokens(vec![Token::new(name, None)]).map(Some) } else { Ok(None) }
    }

    /// `expandTokens`: fully expands (reversed) tokens, returning them in order.
    pub fn expand_tokens(&mut self, tokens: Vec<Token>) -> Result<Vec<Token>> {
        let mut output = Vec::new();
        let old = self.stack.len();
        self.push_tokens(tokens);
        while self.stack.len() > old {
            if self.expand_once(true)?.is_none() {
                let mut token = self.stack.pop().unwrap();
                if token.treat_as_relax {
                    token.noexpand = false;
                    token.treat_as_relax = false;
                }
                output.push(token);
            }
        }
        self.count_expansion(output.len())?;
        Ok(output)
    }

    /// `expandMacroAsText`.
    pub fn expand_macro_as_text(&mut self, name: &str) -> Result<Option<String>> {
        Ok(self.expand_macro(name)?.map(|tokens| tokens.iter().map(|t| t.text.as_str()).collect()))
    }

    /// Lexes a macro body into reversed tokens and counts its `#n` arguments.
    pub fn tokenize_body(expansion: &str) -> Result<MacroExpansion> {
        let mut num_args = 0;
        if expansion.contains('#') {
            let stripped = expansion.replace("##", "");
            while stripped.contains(&format!("#{}", num_args + 1)) {
                num_args += 1;
            }
        }
        let mut lexer = Lexer::new(expansion);
        let mut tokens = Vec::new();
        loop {
            let tok = lexer.lex()?;
            if tok.text == "EOF" {
                break;
            }
            tokens.push(tok);
        }
        tokens.reverse();
        Ok(MacroExpansion { tokens, num_args, delimiters: None, unexpandable: false })
    }

    /// `_getExpansion`.
    pub fn get_expansion(&mut self, name: &str) -> Result<Option<Rc<MacroExpansion>>> {
        let Some(definition) = self.macros.get(name) else {
            return Ok(None);
        };
        if name.chars().count() == 1
            && let Some(code) = self.lexer.catcode(name)
            && code != 13
        {
            return Ok(None);
        }
        let result = match definition {
            MacroDef::Static(s) => MacroResult::Text(s.to_owned()),
            MacroDef::Text(s) => MacroResult::Text(s.to_string()),
            MacroDef::Tokens(e) => return Ok(Some(e)),
            MacroDef::Builtin(f) => f(self)?,
            MacroDef::Closure(f) => f(self)?,
        };
        Ok(Some(Rc::new(match result {
            MacroResult::Text(s) => Self::tokenize_body(&s)?,
            MacroResult::Expansion(e) => e,
        })))
    }

    /// `isDefined`.
    pub fn is_defined(&self, name: &str) -> bool {
        self.macros.has(name)
            || crate::functions::get(name).is_some()
            || crate::symbols::get(Mode::Math, name).is_some()
            || crate::symbols::get(Mode::Text, name).is_some()
            || is_implicit_command(name)
    }

    /// `isExpandable`.
    pub fn is_expandable(&self, name: &str) -> bool {
        if let Some(def) = self.macros.get(name) {
            return match def {
                MacroDef::Tokens(e) => !e.unexpandable,
                _ => true,
            };
        }
        crate::functions::get(name).is_some_and(|f| !f.primitive)
    }
}
