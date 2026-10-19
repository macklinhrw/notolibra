//! `functions/color.ts`: `\textcolor` and `\color`.

use super::{ArgType, Context, FunctionSpec, Registry};
use crate::build_common::make_fragment;
use crate::build_html::{RealGroup, build_expression};
use crate::dom::DomNode;
use crate::error::Result;
use crate::options::Options;
use crate::parse_node::{Kind, ParseNode, ordargument, wrong_type};
use crate::parser::{Parser, set_text_macro};

/// `\color` doesn't change the class of what it colours: its elements join
/// the surrounding list as a fragment.
pub fn html(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Color { color, body } = &group.kind else { unreachable!() };
    let elements = build_expression(body, &options.with_color(color.clone()), RealGroup::No, (None, None))?;
    Ok(DomNode::Fragment(make_fragment(elements)))
}

fn textcolor(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let mut args = args.into_iter();
    let color_arg = args.next().unwrap();
    let Kind::ColorToken { color } = color_arg.kind else { return Err(wrong_type("color-token", Some(&color_arg))) };
    let body = ordargument(args.next().unwrap());
    Ok(ParseNode::new(p.mode, Kind::Color { color, body }))
}

fn color(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let color_arg = args.into_iter().next().unwrap();
    let Kind::ColorToken { color } = color_arg.kind else { return Err(wrong_type("color-token", Some(&color_arg))) };
    set_text_macro(p, "\\current@color", &color, false);
    let body = p.parse_expression(true, c.break_on_token_text)?;
    Ok(ParseNode::new(p.mode, Kind::Color { color, body }))
}

pub fn define(r: &mut Registry) {
    r.def(&["\\textcolor"], FunctionSpec::new(2, textcolor).in_text().args(&[ArgType::Color, ArgType::Original]));
    r.def(&["\\color"], FunctionSpec::new(1, color).in_text().args(&[ArgType::Color]));
}
