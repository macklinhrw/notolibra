//! `functions/sqrt.ts`: square roots and `\sqrt[n]{…}` (TeXbook rule 11).

use super::{Context, FunctionSpec, Registry};
use crate::build_common::{Position, VListChild, VListElem, elem, kern, make_span, make_vlist, wrap_fragment};
use crate::build_html::build_group;
use crate::delimiter::make_sqrt_image;
use crate::dom::{DomNode, Prop};
use crate::error::Result;
use crate::options::Options;
use crate::parse_node::{Kind, ParseNode};
use crate::parser::Parser;
use crate::style::Style;

pub fn html(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Sqrt { body, index } = &group.kind else { unreachable!() };
    let mut inner = build_group(body, &options.having_cramped_style(), None)?;
    if inner.height() == 0.0 {
        // Render a small surd even with no body.
        inner.set_height(options.font_metrics().x_height);
    }
    let mut inner = wrap_fragment(inner, options);
    let metrics = options.font_metrics();
    let theta = metrics.default_rule_thickness;
    let mut phi = theta;
    if options.style.id() < Style::TEXT.id() {
        phi = options.font_metrics().x_height;
    }
    let mut line_clearance = theta + phi / 4.0;
    let min_delimiter_height = inner.height() + inner.depth() + line_clearance + theta;
    let (img, rule_width, advance_width) = make_sqrt_image(min_delimiter_height, options)?;
    let delim_depth = img.height - rule_width;
    if delim_depth > inner.height() + inner.depth() + line_clearance {
        line_clearance = (line_clearance + delim_depth - inner.height() - inner.depth()) / 2.0;
    }
    let img_shift = img.height - inner.height() - line_clearance - rule_width;
    if let Some(s) = inner.style_mut() {
        s.set_em(Prop::PaddingLeft, advance_width);
    }
    let inner_height = inner.height();
    let body = make_vlist(
        Position::FirstBaseline,
        vec![
            VListChild::Elem(VListElem::new(inner).with_classes(vec!["svg-align"])),
            kern(-(inner_height + img_shift)),
            elem(DomNode::Span(img)),
            kern(rule_width),
        ],
        options,
    );
    match index {
        None => Ok(DomNode::Span(make_span(vec!["mord", "sqrt"], vec![DomNode::Span(body)], Some(options), None))),
        Some(index) => {
            let new_options = options.having_style(Style::SCRIPTSCRIPT);
            let rootm = build_group(index, &new_options, Some(options))?;
            // The amount the index is shifted by: TeX's \r@@t.
            let to_shift = 0.6 * (body.height - body.depth);
            let root_vlist = make_vlist(Position::Shift(-to_shift), vec![elem(rootm)], options);
            let root_wrap = make_span(vec!["katex-root"], vec![DomNode::Span(root_vlist)], None, None);
            Ok(DomNode::Span(make_span(vec!["mord", "sqrt"], vec![DomNode::Span(root_wrap), DomNode::Span(body)], Some(options), None)))
        }
    }
}

fn sqrt(p: &mut Parser, _: &Context, args: Vec<ParseNode>, opt: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(ParseNode::new(
        p.mode,
        Kind::Sqrt { body: Box::new(args.into_iter().next().unwrap()), index: opt.into_iter().next().flatten().map(Box::new) },
    ))
}

pub fn define(r: &mut Registry) {
    let mut spec = FunctionSpec::new(1, sqrt).opt(1);
    spec.is_sqrt = true;
    r.def(&["\\sqrt"], spec);
}
