//! The smaller function files: `cr`, `def`, `hbox`, `href`, `html`,
//! `htmlmathml`, `includegraphics`, `kern`, `lap`, `math`, `mathchoice`,
//! `mclass`, `overline`, `underline`, `phantom`, `pmb`, `raisebox`,
//! `reflectbox`, `relax`, `rule`, `sizing`, `smash`, `styling`, `vcenter`,
//! `char` and `environment`.

use super::{ArgType, Context, FunctionSpec, Registry};
use crate::build_common::{Position, elem, kern, make_anchor, make_fragment, make_glue, make_line_span, make_span, make_vlist};
use crate::build_html::{RealGroup, build_expression, build_group, style_of};
use crate::dom::{DomNode, Prop};
use crate::error::{ParseError, Result};
use crate::lexer::Token;
use crate::macro_expander::{MacroDef, MacroExpansion};
use crate::options::Options;
use crate::parse_node::{
    Kind, Mode, OpBase, OpNode, ParseNode, StyleStr, assert_character_group, assert_symbol, is_character_box, ordargument, wrong_type,
};
use crate::parser::{ArgsSpec, Parser};
use crate::symbols::Group;
use crate::units::{Measurement, calculate_size};
use std::rc::Rc;

fn internal(p: &Parser) -> ParseNode {
    ParseNode::new(p.mode, Kind::Internal)
}

fn first(args: Vec<ParseNode>) -> ParseNode {
    args.into_iter().next().unwrap()
}

fn size_of(node: &ParseNode) -> Result<Measurement> {
    match &node.kind {
        Kind::Size { value, .. } => Ok(value.clone()),
        _ => Err(wrong_type("size", Some(node))),
    }
}

// cr.ts

fn cr(p: &mut Parser, _: &Context, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let size = if p.gullet.future()?.text == "[" { p.parse_size_group(true)? } else { None };
    let size = match size {
        Some(node) => Some(size_of(&node)?),
        None => None,
    };
    Ok(ParseNode::new(p.mode, Kind::Cr { new_line: true, size }))
}

pub fn html_cr(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Cr { new_line, size } = &group.kind else { unreachable!() };
    let mut span = make_span(vec!["mspace"], vec![], Some(options), None);
    if *new_line {
        span.classes.push("katex-newline");
        if let Some(size) = size {
            span.style.set_em(Prop::MarginTop, calculate_size(size, options)?);
        }
    }
    Ok(DomNode::Span(span))
}

// def.ts

/// `globalMap`.
fn global_map(name: &str) -> Option<&'static str> {
    Some(match name {
        "\\global" => "\\global",
        "\\long" => "\\\\globallong",
        "\\\\globallong" => "\\\\globallong",
        "\\def" => "\\gdef",
        "\\gdef" => "\\gdef",
        "\\edef" => "\\xdef",
        "\\xdef" => "\\xdef",
        "\\let" => "\\\\globallet",
        "\\futurelet" => "\\\\globalfuture",
        _ => return None,
    })
}

fn is_bad_control_sequence(name: &str) -> bool {
    matches!(name, "\\" | "{" | "}" | "$" | "&" | "#" | "^" | "_" | "EOF")
}

fn check_control_sequence(tok: &Token) -> Result<String> {
    if is_bad_control_sequence(&tok.text) {
        return Err(ParseError::at("Expected a control sequence", tok.loc));
    }
    Ok(tok.text.clone())
}

fn get_rhs(p: &mut Parser) -> Result<Token> {
    let mut tok = p.gullet.pop_token()?;
    if tok.text == "=" {
        tok = p.gullet.pop_token()?;
        if tok.text == " " {
            tok = p.gullet.pop_token()?;
        }
    }
    Ok(tok)
}

fn let_command(p: &mut Parser, name: &str, mut tok: Token, global: bool) {
    let def = match p.gullet.macros.get(&tok.text) {
        Some(def) => def,
        None => {
            tok.noexpand = true;
            let unexpandable = !p.gullet.is_expandable(&tok.text);
            MacroDef::Tokens(Rc::new(MacroExpansion { tokens: vec![tok], num_args: 0, delimiters: None, unexpandable }))
        }
    };
    p.gullet.macros.set(name, Some(def), global);
}

fn prefix(p: &mut Parser, c: &Context, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    p.consume_spaces()?;
    let token = p.fetch()?;
    if let Some(global) = global_map(&token.text) {
        if c.func_name == "\\global" || c.func_name == "\\\\globallong" {
            token.text = global.to_owned();
        }
        let node = p.parse_function(None, None)?;
        return match node {
            Some(n @ ParseNode { kind: Kind::Internal, .. }) => Ok(n),
            other => Err(wrong_type("internal", other.as_ref())),
        };
    }
    let loc = token.loc;
    Err(ParseError::at("Invalid token after macro prefix", loc))
}

fn def(p: &mut Parser, c: &Context, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let mut tok = p.gullet.pop_token()?;
    let name = tok.text.clone();
    if is_bad_control_sequence(&name) {
        return Err(ParseError::at("Expected a control sequence", tok.loc));
    }
    let mut num_args = 0;
    let mut insert: Option<Token> = None;
    let mut delimiters: Vec<Vec<String>> = vec![vec![]];
    while p.gullet.future()?.text != "{" {
        tok = p.gullet.pop_token()?;
        if tok.text == "#" {
            if p.gullet.future()?.text == "{" {
                insert = Some(p.gullet.future()?.clone());
                delimiters[num_args].push("{".into());
                break;
            }
            tok = p.gullet.pop_token()?;
            if !(tok.text.len() == 1 && matches!(tok.text.as_bytes()[0], b'1'..=b'9')) {
                return Err(ParseError::new(format!("Invalid argument number \"{}\"", tok.text)));
            }
            if (tok.text.as_bytes()[0] - b'0') as usize != num_args + 1 {
                return Err(ParseError::new(format!("Argument number \"{}\" out of order", tok.text)));
            }
            num_args += 1;
            delimiters.push(vec![]);
        } else if tok.text == "EOF" {
            return Err(ParseError::new("Expected a macro definition"));
        } else {
            delimiters[num_args].push(tok.text.clone());
        }
    }
    let mut tokens = p.gullet.consume_arg(None)?.tokens;
    if let Some(insert) = insert {
        tokens.insert(0, insert);
    }
    if c.func_name == "\\edef" || c.func_name == "\\xdef" {
        tokens = p.gullet.expand_tokens(tokens)?;
        tokens.reverse();
    }
    let global = global_map(&c.func_name) == Some(c.func_name.as_str());
    p.gullet.macros.set(
        &name,
        Some(MacroDef::Tokens(Rc::new(MacroExpansion { tokens, num_args, delimiters: Some(delimiters), unexpandable: false }))),
        global,
    );
    Ok(internal(p))
}

fn let_(p: &mut Parser, c: &Context, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let tok = p.gullet.pop_token()?;
    let name = check_control_sequence(&tok)?;
    p.gullet.consume_spaces()?;
    let rhs = get_rhs(p)?;
    let_command(p, &name, rhs, c.func_name == "\\\\globallet");
    Ok(internal(p))
}

fn futurelet(p: &mut Parser, c: &Context, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let tok = p.gullet.pop_token()?;
    let name = check_control_sequence(&tok)?;
    let middle = p.gullet.pop_token()?;
    let tok = p.gullet.pop_token()?;
    let_command(p, &name, tok.clone(), c.func_name == "\\\\globalfuture");
    p.gullet.push_token(tok);
    p.gullet.push_token(middle);
    Ok(internal(p))
}

// hbox.ts

fn hbox(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(ParseNode::new(p.mode, Kind::Hbox { body: ordargument(first(args)) }))
}

pub fn html_hbox(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Hbox { body } = &group.kind else { unreachable!() };
    Ok(DomNode::Fragment(make_fragment(build_expression(body, &options.with_font(""), RealGroup::No, (None, None))?)))
}

// href.ts, html.ts and includegraphics.ts: untrusted with `trust: false`.

/// `protocolFromUrl` is moot: nothing is trusted, so these always render as
/// the unsupported command.
fn untrusted(p: &mut Parser, c: &Context, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(p.format_unsupported_cmd(&c.func_name))
}

fn html_extension(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let Kind::Raw { string } = &args[0].kind else { return Err(wrong_type("raw", Some(&args[0]))) };
    if c.func_name == "\\htmlData" {
        // Validate the key=value list as KaTeX does before refusing it.
        let mut data = Vec::new();
        let mut current = String::new();
        let mut rest = string.as_str();
        while let Some(ch) = rest.chars().next() {
            if rest.starts_with("{,}") {
                current.push(',');
                rest = &rest[3..];
                continue;
            }
            if ch == ',' {
                data.push(std::mem::take(&mut current));
            } else {
                current.push(ch);
            }
            rest = &rest[ch.len_utf8()..];
        }
        data.push(current);
        for item in data {
            if !item.contains('=') {
                return Err(ParseError::new(format!("\\htmlData key/value '{item}' missing equals sign")));
            }
        }
    }
    Ok(p.format_unsupported_cmd(&c.func_name))
}

pub fn html_href(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Href { href, body } = &group.kind else { unreachable!() };
    let elements = build_expression(body, options, RealGroup::No, (None, None))?;
    Ok(DomNode::Span(make_anchor(href, vec![], elements, options)))
}

/// `\includegraphics`' attribute validation, before refusing the untrusted image.
fn includegraphics(p: &mut Parser, c: &Context, _: Vec<ParseNode>, opt: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    if let Some(Some(node)) = opt.first() {
        let Kind::Raw { string } = &node.kind else { return Err(wrong_type("raw", Some(node))) };
        for attribute in string.split(',') {
            let kv: Vec<&str> = attribute.split('=').collect();
            if kv.len() == 2 {
                let value = kv[1].trim();
                match kv[0].trim() {
                    "alt" => {}
                    "width" | "height" | "totalheight" => size_data(value)?,
                    _ => return Err(ParseError::new(format!("Invalid key: '{}' in \\includegraphics.", kv[0]))),
                }
            }
        }
    }
    Ok(p.format_unsupported_cmd(&c.func_name))
}

fn size_data(s: &str) -> Result<()> {
    let plain = {
        let t = s.strip_prefix(['-', '+']).unwrap_or(s).trim_start_matches(' ');
        !t.is_empty() && t.parse::<f64>().is_ok() && t.chars().all(|c| c.is_ascii_digit() || c == '.')
    };
    if plain {
        return Ok(());
    }
    let unit: String = s.chars().rev().take_while(|c| c.is_ascii_lowercase()).collect::<Vec<_>>().into_iter().rev().collect();
    if unit.len() < 2 || !s.chars().any(|c| c.is_ascii_digit()) {
        return Err(ParseError::new(format!("Invalid size: '{s}' in \\includegraphics")));
    }
    if !crate::units::valid_unit(&unit[..2]) {
        return Err(ParseError::new(format!("Invalid unit: '{}' in \\includegraphics.", &unit[..2])));
    }
    Ok(())
}

// htmlmathml.ts

fn htmlmathml(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(ParseNode::new(p.mode, Kind::HtmlMathml { html: ordargument(first(args)) }))
}

pub fn html_htmlmathml(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::HtmlMathml { html } = &group.kind else { unreachable!() };
    Ok(DomNode::Fragment(make_fragment(build_expression(html, options, RealGroup::No, (None, None))?)))
}

// kern.ts

fn kern_fn(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(ParseNode::new(p.mode, Kind::Kern { dimension: size_of(&args[0])? }))
}

pub fn html_kern(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Kern { dimension } = &group.kind else { unreachable!() };
    Ok(DomNode::Span(make_glue(dimension, options)?))
}

// lap.ts

fn lap(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let alignment = match c.func_name.as_str() {
        "\\mathllap" => "llap",
        "\\mathrlap" => "rlap",
        _ => "clap",
    };
    Ok(ParseNode::new(p.mode, Kind::Lap { alignment, body: Box::new(first(args)) }))
}

pub fn html_lap(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Lap { alignment, body } = &group.kind else { unreachable!() };
    let inner = if *alignment == "clap" {
        let inner = make_span(vec![], vec![build_group(body, options, None)?], None, None);
        make_span(vec!["katex-inner"], vec![DomNode::Span(inner)], Some(options), None)
    } else {
        make_span(vec!["katex-inner"], vec![build_group(body, options, None)?], None, None)
    };
    let fix = make_span(vec!["katex-fix"], vec![], None, None);
    let mut node = make_span(vec![alignment], vec![DomNode::Span(inner), DomNode::Span(fix)], Some(options), None);
    let mut strut = make_span(vec!["katex-strut"], vec![], None, None);
    strut.style.set_em(Prop::Height, node.height + node.depth);
    if node.depth != 0.0 {
        strut.style.set_em(Prop::VerticalAlign, -node.depth);
    }
    node.children.insert(0, DomNode::Span(strut));
    let node = make_span(vec!["katex-thinbox"], vec![DomNode::Span(node)], Some(options), None);
    Ok(DomNode::Span(make_span(vec!["mord", "katex-vbox"], vec![DomNode::Span(node)], Some(options), None)))
}

// math.ts

fn math_shift(p: &mut Parser, c: &Context, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let outer = p.mode;
    p.switch_mode(Mode::Math);
    let close = if c.func_name == "\\(" { "\\)" } else { "$" };
    let body = p.parse_expression(false, Some(close))?;
    p.expect(close, true)?;
    p.switch_mode(outer);
    Ok(ParseNode::new(p.mode, Kind::Styling { style: StyleStr::Text, reset_font: true, body }))
}

fn mismatched(_: &mut Parser, c: &Context, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Err(ParseError::new(format!("Mismatched {}", c.func_name)))
}

// mathchoice.ts

fn mathchoice(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let mut a = args.into_iter().map(ordargument);
    Ok(ParseNode::new(
        p.mode,
        Kind::MathChoice {
            display: a.next().unwrap(),
            text: a.next().unwrap(),
            script: a.next().unwrap(),
            scriptscript: a.next().unwrap(),
        },
    ))
}

pub fn html_mathchoice(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::MathChoice { display, text, script, scriptscript } = &group.kind else { unreachable!() };
    let body = match options.style.size() {
        0 => display,
        1 => text,
        2 => script,
        _ => scriptscript,
    };
    Ok(DomNode::Fragment(make_fragment(build_expression(body, options, RealGroup::No, (None, None))?)))
}

// mclass.ts

/// `binrelClass`.
pub fn binrel_class(arg: &ParseNode) -> &'static str {
    let atom = match &arg.kind {
        Kind::OrdGroup { body, .. } if !body.is_empty() => &body[0],
        _ => arg,
    };
    match &atom.kind {
        Kind::Atom { family: Group::Bin, .. } => "mbin",
        Kind::Atom { family: Group::Rel, .. } => "mrel",
        _ => "mord",
    }
}

pub fn html_mclass(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::MClass { mclass, body, .. } = &group.kind else { unreachable!() };
    Ok(DomNode::Span(make_span(vec![mclass], build_expression(body, options, RealGroup::Yes, (None, None))?, Some(options), None)))
}

fn mclass(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let body = first(args);
    let mclass = match c.func_name.as_str() {
        "\\mathord" => "mord",
        "\\mathbin" => "mbin",
        "\\mathrel" => "mrel",
        "\\mathopen" => "mopen",
        "\\mathclose" => "mclose",
        "\\mathpunct" => "mpunct",
        _ => "minner",
    };
    let is_char = is_character_box(&body);
    Ok(ParseNode::new(p.mode, Kind::MClass { mclass, body: ordargument(body), is_character_box: is_char }))
}

fn binrel(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let mut args = args.into_iter();
    let (a0, a1) = (args.next().unwrap(), args.next().unwrap());
    let is_char = is_character_box(&a1);
    Ok(ParseNode::new(p.mode, Kind::MClass { mclass: binrel_class(&a0), body: ordargument(a1), is_character_box: is_char }))
}

fn stackrel(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let mut args = args.into_iter();
    let (shifted, base_arg) = (args.next().unwrap(), args.next().unwrap());
    let mclass = if c.func_name != "\\stackrel" { binrel_class(&base_arg) } else { "mrel" };
    let base_op = ParseNode::new(
        base_arg.mode,
        Kind::Op(OpNode {
            limits: true,
            always_handle_sup_sub: true,
            parent_is_sup_sub: false,
            suppress_base_shift: c.func_name != "\\stackrel",
            base: OpBase::Body(ordargument(base_arg)),
        }),
    );
    let mode = shifted.mode;
    let supsub = if c.func_name == "\\underset" {
        ParseNode::new(mode, Kind::SupSub { base: Some(Box::new(base_op)), sup: None, sub: Some(Box::new(shifted)) })
    } else {
        ParseNode::new(mode, Kind::SupSub { base: Some(Box::new(base_op)), sup: Some(Box::new(shifted)), sub: None })
    };
    let is_char = is_character_box(&supsub);
    Ok(ParseNode::new(p.mode, Kind::MClass { mclass, body: vec![supsub], is_character_box: is_char }))
}

// overline.ts, underline.ts

fn overline(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(ParseNode::new(p.mode, Kind::Overline { body: Box::new(first(args)) }))
}

pub fn html_overline(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Overline { body } = &group.kind else { unreachable!() };
    let inner = build_group(body, &options.having_cramped_style(), None)?;
    let line = make_line_span("overline-line", options, None);
    let t = options.font_metrics().default_rule_thickness;
    let vlist = make_vlist(Position::FirstBaseline, vec![elem(inner), kern(3.0 * t), elem(DomNode::Span(line)), kern(t)], options);
    Ok(DomNode::Span(make_span(vec!["mord", "katex-overline"], vec![DomNode::Span(vlist)], Some(options), None)))
}

fn underline(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(ParseNode::new(p.mode, Kind::Underline { body: Box::new(first(args)) }))
}

pub fn html_underline(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Underline { body } = &group.kind else { unreachable!() };
    let inner = build_group(body, options, None)?;
    let line = make_line_span("underline-line", options, None);
    let t = options.font_metrics().default_rule_thickness;
    let top = inner.height();
    let vlist = make_vlist(Position::Top(top), vec![kern(t), elem(DomNode::Span(line)), kern(3.0 * t), elem(inner)], options);
    Ok(DomNode::Span(make_span(vec!["mord", "katex-underline"], vec![DomNode::Span(vlist)], Some(options), None)))
}

// phantom.ts

fn phantom(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(ParseNode::new(p.mode, Kind::Phantom { body: ordargument(first(args)) }))
}

pub fn html_phantom(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Phantom { body } = &group.kind else { unreachable!() };
    Ok(DomNode::Fragment(make_fragment(build_expression(body, &options.with_phantom(), RealGroup::No, (None, None))?)))
}

fn vphantom(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(ParseNode::new(p.mode, Kind::VPhantom { body: Box::new(first(args)) }))
}

pub fn html_vphantom(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::VPhantom { body } = &group.kind else { unreachable!() };
    let inner = make_span(vec!["katex-inner"], vec![build_group(body, &options.with_phantom(), None)?], None, None);
    let fix = make_span(vec!["katex-fix"], vec![], None, None);
    Ok(DomNode::Span(make_span(vec!["mord", "rlap"], vec![DomNode::Span(inner), DomNode::Span(fix)], Some(options), None)))
}

// pmb.ts

fn pmb(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let arg = first(args);
    Ok(ParseNode::new(p.mode, Kind::Pmb { mclass: binrel_class(&arg), body: ordargument(arg) }))
}

pub fn html_pmb(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Pmb { mclass, body } = &group.kind else { unreachable!() };
    let elements = build_expression(body, options, RealGroup::Yes, (None, None))?;
    let mut node = make_span(vec![mclass], elements, Some(options), None);
    node.style.set_raw(Prop::TextShadow, "0.02em 0.01em 0.04px");
    Ok(DomNode::Span(node))
}

// raisebox.ts

fn raisebox(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let dy = size_of(&args[0])?;
    let body = args.into_iter().nth(1).unwrap();
    Ok(ParseNode::new(p.mode, Kind::RaiseBox { dy, body: Box::new(body) }))
}

pub fn html_raisebox(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::RaiseBox { dy, body } = &group.kind else { unreachable!() };
    let body = build_group(body, options, None)?;
    let dy = calculate_size(dy, options)?;
    Ok(DomNode::Span(make_vlist(Position::Shift(-dy), vec![elem(body)], options)))
}

// reflectbox.ts

fn reflectbox(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(ParseNode::new(p.mode, Kind::ReflectBox { body: Box::new(first(args)) }))
}

pub fn html_reflectbox(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::ReflectBox { body } = &group.kind else { unreachable!() };
    Ok(DomNode::Span(make_span(vec!["mord", "reflectbox"], vec![build_group(body, options, None)?], Some(options), None)))
}

// relax.ts

fn relax(p: &mut Parser, _: &Context, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(internal(p))
}

// rule.ts

fn rule(p: &mut Parser, _: &Context, args: Vec<ParseNode>, opt: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let shift = match opt.into_iter().next().flatten() {
        Some(node) => Some(size_of(&node)?),
        None => None,
    };
    Ok(ParseNode::new(p.mode, Kind::Rule { shift, width: size_of(&args[0])?, height: size_of(&args[1])? }))
}

pub fn html_rule(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Rule { shift, width, height } = &group.kind else { unreachable!() };
    let mut rule = make_span(vec!["mord", "katex-rule"], vec![], Some(options), None);
    let width = calculate_size(width, options)?;
    let height = calculate_size(height, options)?;
    let shift = match shift {
        Some(s) => calculate_size(s, options)?,
        None => 0.0,
    };
    rule.style.set_em(Prop::BorderRightWidth, width);
    rule.style.set_em(Prop::BorderTopWidth, height);
    rule.style.set_em(Prop::Bottom, shift);
    rule.width = Some(width);
    rule.height = height + shift;
    rule.depth = -shift;
    rule.max_font_size = height * 1.125 * options.size_multiplier;
    Ok(DomNode::Span(rule))
}

// sizing.ts

/// `sizingGroup`.
pub fn sizing_group(value: &[ParseNode], options: &Options, base: &Options) -> Result<DomNode> {
    let mut inner = build_expression(value, options, RealGroup::No, (None, None))?;
    let multiplier = options.size_multiplier / base.size_multiplier;
    for node in &mut inner {
        if let Some(classes) = node.classes_mut() {
            match classes.iter().position(|c| *c == "katex-sizing") {
                None => classes.extend(options.sizing_classes(base)),
                Some(pos) => {
                    if classes.get(pos + 1) == Some(&crate::options::RESET_SIZE[options.size - 1]) {
                        classes[pos + 1] = crate::options::RESET_SIZE[base.size - 1];
                    }
                }
            }
        }
        let (h, d) = (node.height(), node.depth());
        node.set_height(h * multiplier);
        node.set_depth(d * multiplier);
    }
    Ok(DomNode::Fragment(make_fragment(inner)))
}

const SIZE_FUNCS: [&str; 11] = [
    "\\tiny",
    "\\sixptsize",
    "\\scriptsize",
    "\\footnotesize",
    "\\small",
    "\\normalsize",
    "\\large",
    "\\Large",
    "\\LARGE",
    "\\huge",
    "\\Huge",
];

fn sizing(p: &mut Parser, c: &Context, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let body = p.parse_expression(false, c.break_on_token_text)?;
    let size = SIZE_FUNCS.iter().position(|f| *f == c.func_name).unwrap_or(5) + 1;
    Ok(ParseNode::new(p.mode, Kind::Sizing { size, body }))
}

pub fn html_sizing(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Sizing { size, body } = &group.kind else { unreachable!() };
    sizing_group(body, &options.having_size(*size), options)
}

// smash.ts

fn smash(p: &mut Parser, _: &Context, args: Vec<ParseNode>, opt: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let (mut smash_height, mut smash_depth) = (false, false);
    match opt.into_iter().next().flatten() {
        Some(tb) => {
            let Kind::OrdGroup { body, .. } = &tb.kind else { return Err(wrong_type("ordgroup", Some(&tb))) };
            for node in body {
                let letter = assert_symbol(node)?;
                if letter == "t" {
                    smash_height = true;
                } else if letter == "b" {
                    smash_depth = true;
                } else {
                    smash_height = false;
                    smash_depth = false;
                    break;
                }
            }
        }
        None => {
            smash_height = true;
            smash_depth = true;
        }
    }
    Ok(ParseNode::new(p.mode, Kind::Smash { body: Box::new(first(args)), smash_height, smash_depth }))
}

pub fn html_smash(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Smash { body, smash_height, smash_depth } = &group.kind else { unreachable!() };
    let mut node = make_span(vec![], vec![build_group(body, options, None)?], None, None);
    if !*smash_height && !*smash_depth {
        return Ok(DomNode::Span(node));
    }
    if *smash_height {
        node.height = 0.0;
    }
    if *smash_depth {
        node.depth = 0.0;
    }
    if *smash_height && *smash_depth {
        return Ok(DomNode::Span(make_span(vec!["mord", "katex-smash"], vec![DomNode::Span(node)], Some(options), None)));
    }
    for child in &mut node.children {
        if *smash_height {
            child.set_height(0.0);
        }
        if *smash_depth {
            child.set_depth(0.0);
        }
    }
    let smashed = make_vlist(Position::FirstBaseline, vec![elem(DomNode::Span(node))], options);
    Ok(DomNode::Span(make_span(vec!["mord"], vec![DomNode::Span(smashed)], Some(options), None)))
}

// styling.ts

fn styling(p: &mut Parser, c: &Context, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let body = p.parse_expression(true, c.break_on_token_text)?;
    let style = match c.func_name.as_str() {
        "\\displaystyle" => StyleStr::Display,
        "\\textstyle" => StyleStr::Text,
        "\\scriptstyle" => StyleStr::Script,
        _ => StyleStr::Scriptscript,
    };
    Ok(ParseNode::new(p.mode, Kind::Styling { style, reset_font: false, body }))
}

pub fn html_styling(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Styling { style, reset_font, body } = &group.kind else { unreachable!() };
    let mut new_options = options.having_style(style_of(*style));
    if *reset_font {
        new_options = new_options.with_font("");
    }
    sizing_group(body, &new_options, options)
}

// vcenter.ts

fn vcenter(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(ParseNode::new(p.mode, Kind::VCenter { body: Box::new(first(args)) }))
}

pub fn html_vcenter(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::VCenter { body } = &group.kind else { unreachable!() };
    let body = build_group(body, options, None)?;
    let axis = options.font_metrics().axis_height;
    let dy = 0.5 * ((body.height() - axis) - (body.depth() + axis));
    Ok(DomNode::Span(make_vlist(Position::Shift(dy), vec![elem(body)], options)))
}

// char.ts

fn at_char(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let arg = first(args);
    if !matches!(arg.kind, Kind::OrdGroup { .. }) {
        return Err(wrong_type("ordgroup", Some(&arg)));
    }
    let number = assert_character_group(&arg, "\\@char has non-numeric argument", false)?;
    // `parseInt`: leading digits (with sign and whitespace).
    let trimmed = number.trim_start();
    let (neg, digits) = match trimmed.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    let digits: String = digits.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return Err(ParseError::new(format!("\\@char has non-numeric argument {number}")));
    }
    let code: i64 = digits.parse().unwrap_or(i64::MAX);
    let code = if neg { -code } else { code };
    if !(0..=0x10ffff).contains(&code) {
        return Err(ParseError::new(format!("\\@char with invalid code point {number}")));
    }
    let text = match char::from_u32(code as u32) {
        Some(c) => c.to_string(),
        // Lone surrogates can't be Rust strings; KaTeX would render nothing useful.
        None => "\u{fffd}".to_owned(),
    };
    Ok(ParseNode::new(p.mode, Kind::TextOrd { text }))
}

// environment.ts

fn begin_end(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let name_group = first(args);
    if !matches!(name_group.kind, Kind::OrdGroup { .. }) {
        return Err(ParseError::at("Invalid environment name", name_group.loc));
    }
    let env_name = assert_character_group(&name_group, "Environment name should contain only text characters and spaces", true)?;
    if c.func_name == "\\begin" {
        let Some(env) = crate::environments::get(&env_name) else {
            return Err(ParseError::at(format!("No such environment: {env_name}"), name_group.loc));
        };
        let spec = ArgsSpec {
            num_args: env.num_args,
            num_optional_args: env.num_optional_args,
            arg_types: env.arg_types,
            primitive: false,
            is_sqrt: false,
        };
        let (args, opt_args) = p.parse_arguments(&format!("\\begin{{{env_name}}}"), &spec)?;
        let context = crate::environments::EnvContext { mode: p.mode, env_name: env_name.clone() };
        let result = (env.handler)(p, &context, args, opt_args)?;
        p.expect("\\end", false)?;
        let end_loc = p.next_token.as_ref().and_then(|t| t.loc);
        let end = p.parse_function(None, None)?;
        let Some(ParseNode { kind: Kind::Environment { name, .. }, .. }) = &end else {
            return Err(wrong_type("environment", end.as_ref()));
        };
        if *name != env_name {
            return Err(ParseError::at(format!("Mismatch: \\begin{{{env_name}}} matched by \\end{{{name}}}"), end_loc));
        }
        return Ok(result);
    }
    Ok(ParseNode::new(p.mode, Kind::Environment { name: env_name, name_group: Box::new(name_group) }))
}

pub fn define(r: &mut Registry) {
    r.def(&["\\\\"], FunctionSpec::new(0, cr).in_text());
    r.def(&["\\global", "\\long", "\\\\globallong"], FunctionSpec::new(0, prefix).in_text());
    r.def(&["\\def", "\\gdef", "\\edef", "\\xdef"], FunctionSpec::new(0, def).in_text().primitive());
    r.def(&["\\let", "\\\\globallet"], FunctionSpec::new(0, let_).in_text().primitive());
    r.def(&["\\futurelet", "\\\\globalfuture"], FunctionSpec::new(0, futurelet).in_text().primitive());
    r.def(&["\\hbox"], FunctionSpec::new(1, hbox).args(&[ArgType::Text]).in_text().primitive());
    r.def(&["\\href"], FunctionSpec::new(2, untrusted).args(&[ArgType::Url, ArgType::Original]).in_text());
    r.def(&["\\url"], FunctionSpec::new(1, untrusted).args(&[ArgType::Url]).in_text());
    r.def(
        &["\\htmlClass", "\\htmlId", "\\htmlStyle", "\\htmlData"],
        FunctionSpec::new(2, html_extension).args(&[ArgType::Raw, ArgType::Original]).in_text(),
    );
    r.def(&["\\html@mathml"], FunctionSpec::new(2, htmlmathml).in_argument().in_text());
    let mut graphics = FunctionSpec::new(1, includegraphics).opt(1).args(&[ArgType::Raw, ArgType::Url]);
    graphics.allowed_in_text = false;
    r.def(&["\\includegraphics"], graphics);
    r.def(&["\\kern", "\\mkern", "\\hskip", "\\mskip"], FunctionSpec::new(1, kern_fn).args(&[ArgType::Size]).primitive().in_text());
    r.def(&["\\mathllap", "\\mathrlap", "\\mathclap"], FunctionSpec::new(1, lap).in_text());
    r.def(&["\\(", "$"], FunctionSpec::new(0, math_shift).in_text().not_in_math());
    r.def(&["\\)", "\\]"], FunctionSpec::new(0, mismatched).in_text().not_in_math());
    r.def(&["\\mathchoice"], FunctionSpec::new(4, mathchoice).primitive());
    r.def(
        &["\\mathord", "\\mathbin", "\\mathrel", "\\mathopen", "\\mathclose", "\\mathpunct", "\\mathinner"],
        FunctionSpec::new(1, mclass).primitive(),
    );
    r.def(&["\\@binrel"], FunctionSpec::new(2, binrel));
    r.def(&["\\stackrel", "\\overset", "\\underset"], FunctionSpec::new(2, stackrel));
    r.def(&["\\overline"], FunctionSpec::new(1, overline));
    r.def(&["\\underline"], FunctionSpec::new(1, underline).in_text());
    r.def(&["\\phantom"], FunctionSpec::new(1, phantom).in_text());
    r.def(&["\\vphantom"], FunctionSpec::new(1, vphantom).in_text());
    r.def(&["\\pmb"], FunctionSpec::new(1, pmb).in_text());
    r.def(&["\\raisebox"], FunctionSpec::new(2, raisebox).args(&[ArgType::Size, ArgType::Hbox]).in_text());
    r.def(&["\\reflectbox"], FunctionSpec::new(1, reflectbox).args(&[ArgType::Hbox]).in_text());
    r.def(&["\\mathreflectbox"], FunctionSpec::new(1, reflectbox).args(&[ArgType::Math]));
    r.def(&["\\relax"], FunctionSpec::new(0, relax).in_text().in_argument());
    r.def(&["\\rule"], FunctionSpec::new(2, rule).opt(1).in_text().args(&[ArgType::Size, ArgType::Size, ArgType::Size]));
    r.def(&SIZE_FUNCS, FunctionSpec::new(0, sizing).in_text());
    r.def(&["\\smash"], FunctionSpec::new(1, smash).opt(1).in_text());
    r.def(&["\\displaystyle", "\\textstyle", "\\scriptstyle", "\\scriptscriptstyle"], FunctionSpec::new(0, styling).in_text().primitive());
    let mut vc = FunctionSpec::new(1, vcenter).args(&[ArgType::Original]);
    vc.allowed_in_text = false;
    r.def(&["\\vcenter"], vc);
    r.def(&["\\@char"], FunctionSpec::new(1, at_char).in_text());
    r.def(&["\\begin", "\\end"], FunctionSpec::new(1, begin_end).args(&[ArgType::Text]));
}
