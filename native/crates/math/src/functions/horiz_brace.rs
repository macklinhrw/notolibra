//! `functions/horizBrace.ts`: `\overbrace`, `\underbrace` and brackets.

use super::{Context, FunctionSpec, Registry};
use crate::build_common::{Position, VListChild, VListElem, elem, kern, make_span, make_vlist};
use crate::build_html::build_group;
use crate::dom::DomNode;
use crate::error::Result;
use crate::options::Options;
use crate::parse_node::{Kind, ParseNode, wrong_type};
use crate::parser::Parser;
use crate::stretchy::stretchy_svg;
use crate::style::Style;

pub fn html(group: &ParseNode, options: &Options) -> Result<DomNode> {
    build(group, None, options)
}

/// For a `supsub` on the brace's side: the script sits beyond the brace.
pub fn html_supsub(grp: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::SupSub { base: Some(base), sup, sub } = &grp.kind else { unreachable!() };
    let style = options.style;
    let script = match (sup, sub) {
        (Some(sup), _) => build_group(sup, &options.having_style(style.sup()), Some(options))?,
        (None, Some(sub)) => build_group(sub, &options.having_style(style.sub()), Some(options))?,
        (None, None) => DomNode::Span(make_span(vec![], vec![], None, None)),
    };
    if !matches!(base.kind, Kind::HorizBrace { .. }) {
        return Err(wrong_type("horizBrace", Some(base)));
    }
    build(base, Some(script), options)
}

fn build(group: &ParseNode, sup_sub: Option<DomNode>, options: &Options) -> Result<DomNode> {
    let Kind::HorizBrace { is_over, base, .. } = &group.kind else { return Err(wrong_type("horizBrace", Some(group))) };
    let body = build_group(base, &options.having_base_style(Some(Style::DISPLAY)), None)?;
    let brace = stretchy_svg(group, options)?;
    let svg = |b: &crate::dom::Span| VListChild::Elem(VListElem::new(DomNode::Span(b.clone())).with_classes(vec!["svg-align"]));
    let mut vlist = if *is_over {
        make_vlist(Position::FirstBaseline, vec![elem(body), kern(0.1), svg(&brace)], options)
    } else {
        let bottom = body.depth() + 0.1 + brace.height;
        make_vlist(Position::Bottom(bottom), vec![svg(&brace), kern(0.1), elem(body)], options)
    };
    let class = if *is_over { "mover" } else { "munder" };
    if let Some(script) = sup_sub {
        let v_span = DomNode::Span(make_span(vec!["minner", class], vec![DomNode::Span(vlist)], Some(options), None));
        vlist = if *is_over {
            make_vlist(Position::FirstBaseline, vec![elem(v_span), kern(0.2), elem(script)], options)
        } else {
            let bottom = v_span.depth() + 0.2 + script.height() + script.depth();
            make_vlist(Position::Bottom(bottom), vec![elem(script), kern(0.2), elem(v_span)], options)
        };
    }
    Ok(DomNode::Span(make_span(vec!["minner", class], vec![DomNode::Span(vlist)], Some(options), None)))
}

fn horiz_brace(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(ParseNode::new(
        p.mode,
        Kind::HorizBrace {
            label: c.func_name.clone(),
            is_over: c.func_name.contains("\\over"),
            base: Box::new(args.into_iter().next().unwrap()),
        },
    ))
}

pub fn define(r: &mut Registry) {
    r.def(&["\\overbrace", "\\underbrace", "\\overbracket", "\\underbracket"], FunctionSpec::new(1, horiz_brace));
}
