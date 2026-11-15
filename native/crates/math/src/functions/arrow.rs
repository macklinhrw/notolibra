//! `functions/arrow.ts`: extensible arrows (`\xrightarrow` and friends).

use super::{Context, FunctionSpec, Registry};
use crate::build_common::{Position, VListChild, VListElem, make_span, make_vlist, wrap_fragment};
use crate::build_html::{build_group, build_optional_group};
use crate::dom::DomNode;
use crate::error::Result;
use crate::options::Options;
use crate::parse_node::{Kind, ParseNode};
use crate::parser::Parser;
use crate::stretchy::stretchy_svg;

pub fn html(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::XArrow { label, body, below } = &group.kind else { unreachable!() };
    let style = options.style;
    let new_options = options.having_style(style.sup());
    let mut upper = wrap_fragment(build_optional_group(body.as_deref(), &new_options, Some(options))?, options);
    let pad = if label.starts_with("\\x") { "x-arrow-pad" } else { "cd-arrow-pad" };
    if let Some(c) = upper.classes_mut() {
        c.push(pad);
    }
    let lower = match below {
        Some(below) => {
            let new_options = options.having_style(style.sub());
            let mut lower = wrap_fragment(build_group(below, &new_options, Some(options))?, options);
            if let Some(c) = lower.classes_mut() {
                c.push(pad);
            }
            Some(lower)
        }
        None => None,
    };
    let arrow_body = stretchy_svg(group, options)?;
    let axis = options.font_metrics().axis_height;
    // The point on the math axis is at half the arrow's height.
    let arrow_shift = -axis + 0.5 * arrow_body.height;
    // 2mu kern (amsmath's \mkern#2mu).
    let mut upper_shift = -axis - 0.5 * arrow_body.height - 0.111;
    if upper.depth() > 0.25 || label == "\\xleftequilibrium" {
        upper_shift -= upper.depth();
    }
    let arrow = VListElem { shift: arrow_shift, wrapper_classes: vec!["svg-align"], ..VListElem::new(DomNode::Span(arrow_body.clone())) };
    let vlist = match lower {
        Some(lower) => {
            let lower_shift = -axis + lower.height() + 0.5 * arrow_body.height + 0.111;
            make_vlist(
                Position::IndividualShift,
                vec![
                    VListChild::Elem(VListElem::shifted(upper, upper_shift)),
                    VListChild::Elem(arrow),
                    VListChild::Elem(VListElem::shifted(lower, lower_shift)),
                ],
                options,
            )
        }
        None => make_vlist(
            Position::IndividualShift,
            vec![VListChild::Elem(VListElem::shifted(upper, upper_shift)), VListChild::Elem(arrow)],
            options,
        ),
    };
    Ok(DomNode::Span(make_span(vec!["mrel", "x-arrow"], vec![DomNode::Span(vlist)], Some(options), None)))
}

fn xarrow(p: &mut Parser, c: &Context, args: Vec<ParseNode>, opt: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(ParseNode::new(
        p.mode,
        Kind::XArrow {
            label: c.func_name.clone(),
            body: args.into_iter().next().map(Box::new),
            below: opt.into_iter().next().flatten().map(Box::new),
        },
    ))
}

pub fn define(r: &mut Registry) {
    r.def(
        &[
            "\\xleftarrow",
            "\\xrightarrow",
            "\\xLeftarrow",
            "\\xRightarrow",
            "\\xleftrightarrow",
            "\\xLeftrightarrow",
            "\\xhookleftarrow",
            "\\xhookrightarrow",
            "\\xmapsto",
            "\\xrightharpoondown",
            "\\xrightharpoonup",
            "\\xleftharpoondown",
            "\\xleftharpoonup",
            "\\xrightleftharpoons",
            "\\xleftrightharpoons",
            "\\xlongequal",
            "\\xtwoheadrightarrow",
            "\\xtwoheadleftarrow",
            "\\xtofrom",
            "\\xrightleftarrows",
            "\\xrightequilibrium",
            "\\xleftequilibrium",
            "\\\\cdrightarrow",
            "\\\\cdleftarrow",
            "\\\\cdlongequal",
        ],
        FunctionSpec::new(1, xarrow).opt(1),
    );
}
