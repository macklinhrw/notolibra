//! `functions/delimsizing.ts`: `\big`-style delimiters, `\left…\right`, `\middle`.

use super::{ArgType, Context, FunctionSpec, Registry};
use crate::build_common::make_span;
use crate::build_html::{RealGroup, build_expression, make_null_delimiter};
use crate::delimiter::{make_left_right_delim, make_sized_delim};
use crate::dom::DomNode;
use crate::error::{ParseError, Result};
use crate::macro_expander::MacroDef;
use crate::options::Options;
use crate::parse_node::{Kind, ParseNode, normalize_argument, wrong_type};
use crate::parser::Parser;

/// `delimiterSizes`.
fn delimiter_size(name: &str) -> (&'static str, usize) {
    match name {
        "\\bigl" => ("mopen", 1),
        "\\Bigl" => ("mopen", 2),
        "\\biggl" => ("mopen", 3),
        "\\Biggl" => ("mopen", 4),
        "\\bigr" => ("mclose", 1),
        "\\Bigr" => ("mclose", 2),
        "\\biggr" => ("mclose", 3),
        "\\Biggr" => ("mclose", 4),
        "\\bigm" => ("mrel", 1),
        "\\Bigm" => ("mrel", 2),
        "\\biggm" => ("mrel", 3),
        "\\Biggm" => ("mrel", 4),
        "\\big" => ("mord", 1),
        "\\Big" => ("mord", 2),
        "\\bigg" => ("mord", 3),
        _ => ("mord", 4),
    }
}

/// `delimiters`: what may follow `\left`, `\big` and friends.
fn is_delimiter(text: &str) -> bool {
    matches!(
        text,
        "(" | "\\lparen"
            | ")"
            | "\\rparen"
            | "["
            | "\\lbrack"
            | "]"
            | "\\rbrack"
            | "\\{"
            | "\\lbrace"
            | "\\}"
            | "\\rbrace"
            | "\\lfloor"
            | "\\rfloor"
            | "\u{230a}"
            | "\u{230b}"
            | "\\lceil"
            | "\\rceil"
            | "\u{2308}"
            | "\u{2309}"
            | "<"
            | ">"
            | "\\langle"
            | "\u{27e8}"
            | "\\rangle"
            | "\u{27e9}"
            | "\\lt"
            | "\\gt"
            | "\\lvert"
            | "\\rvert"
            | "\\lVert"
            | "\\rVert"
            | "\\lgroup"
            | "\\rgroup"
            | "\u{27ee}"
            | "\u{27ef}"
            | "\\lmoustache"
            | "\\rmoustache"
            | "\u{23b0}"
            | "\u{23b1}"
            | "/"
            | "\\backslash"
            | "|"
            | "\\vert"
            | "\\|"
            | "\\Vert"
            | "\\uparrow"
            | "\\Uparrow"
            | "\\downarrow"
            | "\\Downarrow"
            | "\\updownarrow"
            | "\\Updownarrow"
            | "."
    )
}

/// `checkDelimiter`.
fn check_delimiter(delim: &ParseNode, c: &Context) -> Result<String> {
    match delim.symbol_text() {
        Some(text) if is_delimiter(text) => Ok(text.to_owned()),
        Some(text) => Err(ParseError::at(format!("Invalid delimiter '{text}' after '{}'", c.func_name), delim.loc)),
        None => Err(ParseError::at(format!("Invalid delimiter type '{}'", delim.type_name()), delim.loc)),
    }
}

pub fn html(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::DelimSizing { size, mclass, delim } = &group.kind else { unreachable!() };
    if delim == "." {
        return Ok(DomNode::Span(make_span(vec![mclass], vec![], None, None)));
    }
    Ok(DomNode::Span(make_sized_delim(delim, *size, options, group.mode, vec![mclass])?))
}

fn delimsizing(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let delim = check_delimiter(&normalize_argument(args.into_iter().next().unwrap()), c)?;
    let (mclass, size) = delimiter_size(&c.func_name);
    Ok(ParseNode::new(p.mode, Kind::DelimSizing { size, mclass, delim }))
}

fn right(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let color = match p.gullet.macros.get("\\current@color") {
        None => None,
        Some(MacroDef::Text(s)) => Some(s),
        Some(MacroDef::Static(s)) => Some(s.into()),
        Some(_) => return Err(ParseError::new("\\current@color set to non-string in \\right")),
    };
    let delim = check_delimiter(&args[0], c)?;
    Ok(ParseNode::new(p.mode, Kind::LeftRightRight { delim, color: color.filter(|c| !c.is_empty()) }))
}

fn left(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let delim = check_delimiter(&args[0], c)?;
    p.leftright_depth += 1;
    let body = p.parse_expression(false, None)?;
    p.leftright_depth -= 1;
    p.expect("\\right", false)?;
    let right = p.parse_function(None, None)?;
    let Some(ParseNode { kind: Kind::LeftRightRight { delim: right, color }, .. }) = right else {
        return Err(wrong_type("leftright-right", right.as_ref()));
    };
    Ok(ParseNode::new(p.mode, Kind::LeftRight { body, left: delim, right, right_color: color }))
}

pub fn html_leftright(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::LeftRight { body, left, right, right_color } = &group.kind else { unreachable!() };
    let mut inner = build_expression(body, options, RealGroup::Yes, (Some("mopen"), Some("mclose")))?;
    let mut inner_height: f64 = 0.0;
    let mut inner_depth: f64 = 0.0;
    let mut had_middle = false;
    for node in &inner {
        if node.as_span().is_some_and(|s| s.is_middle.is_some()) {
            had_middle = true;
        } else {
            inner_height = inner_height.max(node.height());
            inner_depth = inner_depth.max(node.depth());
        }
    }
    inner_height *= options.size_multiplier;
    inner_depth *= options.size_multiplier;
    let left_delim = if left == "." {
        make_null_delimiter(options, vec!["mopen"])
    } else {
        make_left_right_delim(left, inner_height, inner_depth, options, group.mode, vec!["mopen"])?
    };
    inner.insert(0, DomNode::Span(left_delim));
    if had_middle {
        for node in inner.iter_mut().skip(1) {
            let middle = node.as_span().and_then(|s| s.is_middle.clone());
            if let Some(m) = middle {
                let (delim, opts) = *m;
                *node = DomNode::Span(make_left_right_delim(&delim, inner_height, inner_depth, &opts, group.mode, vec![])?);
            }
        }
    }
    let right_delim = if right == "." {
        make_null_delimiter(options, vec!["mclose"])
    } else {
        let color_options = match right_color {
            Some(c) => options.with_color(c.clone()),
            None => options.clone(),
        };
        make_left_right_delim(right, inner_height, inner_depth, &color_options, group.mode, vec!["mclose"])?
    };
    inner.push(DomNode::Span(right_delim));
    Ok(DomNode::Span(make_span(vec!["minner"], inner, Some(options), None)))
}

fn middle(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let delim = check_delimiter(&args[0], c)?;
    if p.leftright_depth == 0 {
        return Err(ParseError::at("\\middle without preceding \\left", args[0].loc));
    }
    Ok(ParseNode::new(p.mode, Kind::Middle { delim }))
}

pub fn html_middle(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Middle { delim } = &group.kind else { unreachable!() };
    if delim == "." {
        return Ok(DomNode::Span(make_null_delimiter(options, vec![])));
    }
    let mut span = make_sized_delim(delim, 1, options, group.mode, vec![])?;
    span.is_middle = Some(Box::new((delim.clone(), options.clone())));
    Ok(DomNode::Span(span))
}

pub fn define(r: &mut Registry) {
    r.def(
        &[
            "\\bigl", "\\Bigl", "\\biggl", "\\Biggl", "\\bigr", "\\Bigr", "\\biggr", "\\Biggr", "\\bigm", "\\Bigm", "\\biggm", "\\Biggm",
            "\\big", "\\Big", "\\bigg", "\\Bigg",
        ],
        FunctionSpec::new(1, delimsizing).args(&[ArgType::Primitive]),
    );
    r.def(&["\\right"], FunctionSpec::new(1, right).primitive());
    r.def(&["\\left"], FunctionSpec::new(1, left).primitive());
    r.def(&["\\middle"], FunctionSpec::new(1, middle).primitive());
}
