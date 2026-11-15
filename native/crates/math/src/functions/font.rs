//! `functions/font.ts`: math fonts, `\boldsymbol`, and the old `\rm`-style switches.

use super::{Context, FunctionSpec, Registry, misc::binrel_class};
use crate::build_html::build_group;
use crate::dom::DomNode;
use crate::error::Result;
use crate::options::Options;
use crate::parse_node::{Kind, ParseNode, is_character_box, normalize_argument};
use crate::parser::Parser;

pub fn html(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Font { font, body } = &group.kind else { unreachable!() };
    build_group(body, &options.with_font(font), None)
}

fn static_font(name: &str) -> &'static str {
    match name {
        "\\mathrm" => "mathrm",
        "\\mathit" => "mathit",
        "\\mathbf" | "\\bold" => "mathbf",
        "\\mathnormal" => "mathnormal",
        "\\mathsfit" => "mathsfit",
        "\\mathbb" | "\\Bbb" => "mathbb",
        "\\mathcal" => "mathcal",
        "\\mathfrak" | "\\frak" => "mathfrak",
        "\\mathscr" => "mathscr",
        "\\mathsf" => "mathsf",
        "\\mathtt" => "mathtt",
        // \rm, \sf, \tt, \bf, \it, \cal
        "\\rm" => "mathrm",
        "\\sf" => "mathsf",
        "\\tt" => "mathtt",
        "\\bf" => "mathbf",
        "\\it" => "mathit",
        _ => "mathcal",
    }
}

fn font(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let body = normalize_argument(args.into_iter().next().unwrap());
    Ok(ParseNode::new(p.mode, Kind::Font { font: static_font(&c.func_name), body: Box::new(body) }))
}

fn boldsymbol(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let body = args.into_iter().next().unwrap();
    let mclass = binrel_class(&body);
    let is_char = is_character_box(&body);
    let font = ParseNode::new(p.mode, Kind::Font { font: "boldsymbol", body: Box::new(body) });
    Ok(ParseNode::new(p.mode, Kind::MClass { mclass, body: vec![font], is_character_box: is_char }))
}

fn old_font(p: &mut Parser, c: &Context, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let mode = p.mode;
    let body = p.parse_expression(true, c.break_on_token_text)?;
    Ok(ParseNode::new(mode, Kind::Font { font: static_font(&c.func_name), body: Box::new(ParseNode::ordgroup(p.mode, body)) }))
}

pub fn define(r: &mut Registry) {
    r.def(
        &[
            "\\mathrm",
            "\\mathit",
            "\\mathbf",
            "\\mathnormal",
            "\\mathsfit",
            "\\mathbb",
            "\\mathcal",
            "\\mathfrak",
            "\\mathscr",
            "\\mathsf",
            "\\mathtt",
            "\\Bbb",
            "\\bold",
            "\\frak",
        ],
        FunctionSpec::new(1, font).in_argument(),
    );
    r.def(&["\\boldsymbol", "\\bm"], FunctionSpec::new(1, boldsymbol));
    r.def(&["\\rm", "\\sf", "\\tt", "\\bf", "\\it", "\\cal"], FunctionSpec::new(0, old_font).in_text());
}
