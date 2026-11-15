//! `functions/op.ts`, `functions/operatorname.ts` and
//! `functions/utils/assembleSupSub.ts`: big operators and named operators.

use super::{Context, FunctionSpec, Registry};
use crate::build_common::{Position, VListChild, VListElem, kern, make_span, make_symbol, make_vlist, mathsym, static_svg};
use crate::build_html::{RealGroup, build_expression, build_group};
use crate::dom::{DomNode, Prop};
use crate::error::Result;
use crate::options::Options;
use crate::parse_node::{Kind, Mode, OpBase, OpNode, ParseNode, is_character_box, ordargument};
use crate::parser::Parser;
use crate::style::Style;
use crate::units::make_em;

/// `assembleSupSub`: limits above and below an operator.
pub fn assemble_sup_sub(
    base: DomNode,
    sup_group: Option<&ParseNode>,
    sub_group: Option<&ParseNode>,
    options: &Options,
    style: Style,
    slant: f64,
    base_shift: f64,
) -> Result<DomNode> {
    let base = DomNode::Span(make_span(vec![], vec![base], None, None));
    let sub_is_single = sub_group.is_some_and(is_character_box);
    let m = options.font_metrics();
    let sup = match sup_group {
        Some(g) => {
            let elem = build_group(g, &options.having_style(style.sup()), Some(options))?;
            let k = m.big_op_spacing1.max(m.big_op_spacing3 - elem.depth());
            Some((elem, k))
        }
        None => None,
    };
    let sub = match sub_group {
        Some(g) => {
            let elem = build_group(g, &options.having_style(style.sub()), Some(options))?;
            let k = m.big_op_spacing2.max(m.big_op_spacing4 - elem.height());
            Some((elem, k))
        }
        None => None,
    };
    let has_sub = sub.is_some();
    let final_group = match (sup, sub) {
        (Some((sup, sup_kern)), Some((sub, sub_kern))) => {
            let bottom = m.big_op_spacing5 + sub.height() + sub.depth() + sub_kern + base.depth() + base_shift;
            make_vlist(
                Position::Bottom(bottom),
                vec![
                    kern(m.big_op_spacing5),
                    VListChild::Elem(VListElem { margin_left: Some(make_em(-slant)), ..VListElem::new(sub) }),
                    kern(sub_kern),
                    VListChild::Elem(VListElem::new(base)),
                    kern(sup_kern),
                    VListChild::Elem(VListElem { margin_left: Some(make_em(slant)), ..VListElem::new(sup) }),
                    kern(m.big_op_spacing5),
                ],
                options,
            )
        }
        (None, Some((sub, sub_kern))) => {
            let top = base.height() - base_shift;
            make_vlist(
                Position::Top(top),
                vec![
                    kern(m.big_op_spacing5),
                    VListChild::Elem(VListElem { margin_left: Some(make_em(-slant)), ..VListElem::new(sub) }),
                    kern(sub_kern),
                    VListChild::Elem(VListElem::new(base)),
                ],
                options,
            )
        }
        (Some((sup, sup_kern)), None) => {
            let bottom = base.depth() + base_shift;
            make_vlist(
                Position::Bottom(bottom),
                vec![
                    VListChild::Elem(VListElem::new(base)),
                    kern(sup_kern),
                    VListChild::Elem(VListElem { margin_left: Some(make_em(slant)), ..VListElem::new(sup) }),
                    kern(m.big_op_spacing5),
                ],
                options,
            )
        }
        (None, None) => return Ok(base),
    };
    let mut parts = vec![DomNode::Span(final_group)];
    if has_sub && slant != 0.0 && !sub_is_single {
        // The lower limit was shifted left; pad so it doesn't overlap.
        let mut spacer = make_span(vec!["mspace"], vec![], Some(options), None);
        spacer.style.set_em(Prop::MarginRight, slant);
        parts.insert(0, DomNode::Span(spacer));
    }
    Ok(DomNode::Span(make_span(vec!["mop", "op-limits"], parts, Some(options), None)))
}

pub fn html(group: &ParseNode, options: &Options) -> Result<DomNode> {
    html_op(group, None, None, false, options)
}

/// The op builder; `has_limits` when called for a `supsub` it handles.
pub fn html_op(
    group: &ParseNode,
    sup: Option<&ParseNode>,
    sub: Option<&ParseNode>,
    has_limits: bool,
    options: &Options,
) -> Result<DomNode> {
    let Kind::Op(op) = &group.kind else { unreachable!() };
    let style = options.style;
    let large = style.size() == Style::DISPLAY.size() && matches!(&op.base, OpBase::Symbol(n) if n != "\\smallint");
    let mut base: DomNode;
    let name = op.name();
    match &op.base {
        OpBase::Symbol(name) => {
            let font = if large { "Size2-Regular" } else { "Size1-Regular" };
            let stash = match name.as_str() {
                "\\oiint" => Some("oiint"),
                "\\oiiint" => Some("oiiint"),
                _ => None,
            };
            let symbol_name = match stash {
                Some("oiint") => "\\iint",
                Some(_) => "\\iiint",
                None => name.as_str(),
            };
            let sym = make_symbol(
                symbol_name,
                font,
                Mode::Math,
                Some(options),
                vec!["mop", "op-symbol", if large { "large-op" } else { "small-op" }],
            );
            let symbol_italic = sym.italic;
            base = DomNode::Symbol(sym);
            if let Some(stash) = stash {
                let oval_name = match (stash, large) {
                    ("oiint", false) => "oiintSize1",
                    ("oiint", true) => "oiintSize2",
                    (_, false) => "oiiintSize1",
                    (_, true) => "oiiintSize2",
                };
                let oval = static_svg(oval_name, options);
                let mut vlist = make_vlist(
                    Position::IndividualShift,
                    vec![
                        VListChild::Elem(VListElem::shifted(base, 0.0)),
                        VListChild::Elem(VListElem::shifted(DomNode::Span(oval), if large { 0.08 } else { 0.0 })),
                    ],
                    options,
                );
                vlist.classes.insert(0, "mop");
                vlist.italic = symbol_italic;
                base = DomNode::Span(vlist);
            }
        }
        OpBase::Body(body) => {
            let mut inner = build_expression(body, options, RealGroup::Yes, (None, None))?;
            if inner.len() == 1 && matches!(inner[0], DomNode::Symbol(_)) {
                base = inner.pop().unwrap();
                if let DomNode::Symbol(s) = &mut base {
                    if s.classes.is_empty() { s.classes.push("mop") } else { s.classes[0] = "mop" }
                }
            } else {
                base = DomNode::Span(make_span(vec!["mop"], inner, Some(options), None));
            }
        }
        OpBase::Name(name) => {
            let output = name.chars().skip(1).map(|c| DomNode::Symbol(mathsym(&c.to_string(), group.mode, options, vec![]))).collect();
            base = DomNode::Span(make_span(vec!["mop"], output, Some(options), None));
        }
    }

    let mut base_shift = 0.0;
    let mut slant = 0.0;
    let oiint = matches!(name, Some("\\oiint" | "\\oiiint"));
    if (matches!(base, DomNode::Symbol(_)) || oiint) && !op.suppress_base_shift {
        // Center the symbol on the math axis.
        base_shift = (base.height() - base.depth()) / 2.0 - options.font_metrics().axis_height;
        slant = base.italic();
    }
    if has_limits {
        assemble_sup_sub(base, sup, sub, options, style, slant, base_shift)
    } else {
        if base_shift != 0.0
            && let Some(s) = base.style_mut()
        {
            s.set_raw(Prop::Position, "relative");
            s.set_em(Prop::Top, base_shift);
        }
        Ok(base)
    }
}

pub fn html_operatorname(group: &ParseNode, options: &Options) -> Result<DomNode> {
    html_operatorname_with(group, None, None, false, options)
}

pub fn html_operatorname_with(
    group: &ParseNode,
    sup: Option<&ParseNode>,
    sub: Option<&ParseNode>,
    has_limits: bool,
    options: &Options,
) -> Result<DomNode> {
    let Kind::OperatorName { body, .. } = &group.kind else { unreachable!() };
    let base = if !body.is_empty() {
        let body: Vec<ParseNode> = body
            .iter()
            .map(|child| match child.symbol_text() {
                Some(text) => ParseNode::new(child.mode, Kind::TextOrd { text: text.to_owned() }),
                None => child.clone(),
            })
            .collect();
        let mut expression = build_expression(&body, &options.with_font("mathrm"), RealGroup::Yes, (None, None))?;
        for child in &mut expression {
            if let DomNode::Symbol(s) = child {
                s.text = s.text.replacen('\u{2212}', "-", 1).replacen('\u{2217}', "*", 1);
            }
        }
        DomNode::Span(make_span(vec!["mop"], expression, Some(options), None))
    } else {
        DomNode::Span(make_span(vec!["mop"], vec![], Some(options), None))
    };
    if has_limits { assemble_sup_sub(base, sup, sub, options, options.style, 0.0, 0.0) } else { Ok(base) }
}

fn op_node(mode: Mode, limits: bool, base: OpBase) -> ParseNode {
    ParseNode::new(
        mode,
        Kind::Op(OpNode { limits, always_handle_sup_sub: false, suppress_base_shift: false, parent_is_sup_sub: false, base }),
    )
}

fn big_op(p: &mut Parser, c: &Context, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let name = match c.func_name.as_str() {
        "\u{220F}" => "\\prod",
        "\u{2210}" => "\\coprod",
        "\u{2211}" => "\\sum",
        "\u{22c0}" => "\\bigwedge",
        "\u{22c1}" => "\\bigvee",
        "\u{22c2}" => "\\bigcap",
        "\u{22c3}" => "\\bigcup",
        "\u{2a00}" => "\\bigodot",
        "\u{2a01}" => "\\bigoplus",
        "\u{2a02}" => "\\bigotimes",
        "\u{2a04}" => "\\biguplus",
        "\u{2a06}" => "\\bigsqcup",
        other => other,
    };
    Ok(op_node(p.mode, true, OpBase::Symbol(name.to_owned())))
}

fn mathop(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(op_node(p.mode, false, OpBase::Body(ordargument(args.into_iter().next().unwrap()))))
}

fn named(p: &mut Parser, c: &Context, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(op_node(p.mode, false, OpBase::Name(c.func_name.clone())))
}

fn named_limits(p: &mut Parser, c: &Context, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(op_node(p.mode, true, OpBase::Name(c.func_name.clone())))
}

fn integral(p: &mut Parser, c: &Context, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let name = match c.func_name.as_str() {
        "\u{222b}" => "\\int",
        "\u{222c}" => "\\iint",
        "\u{222d}" => "\\iiint",
        "\u{222e}" => "\\oint",
        "\u{222f}" => "\\oiint",
        "\u{2230}" => "\\oiiint",
        other => other,
    };
    Ok(op_node(p.mode, false, OpBase::Symbol(name.to_owned())))
}

fn operatorname(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(ParseNode::new(
        p.mode,
        Kind::OperatorName {
            body: ordargument(args.into_iter().next().unwrap()),
            always_handle_sup_sub: c.func_name == "\\operatornamewithlimits",
            limits: false,
            parent_is_sup_sub: false,
        },
    ))
}

pub fn define(r: &mut Registry) {
    r.def(
        &[
            "\\coprod",
            "\\bigvee",
            "\\bigwedge",
            "\\biguplus",
            "\\bigcap",
            "\\bigcup",
            "\\intop",
            "\\prod",
            "\\sum",
            "\\bigotimes",
            "\\bigoplus",
            "\\bigodot",
            "\\bigsqcup",
            "\\smallint",
            "\u{220F}",
            "\u{2210}",
            "\u{2211}",
            "\u{22c0}",
            "\u{22c1}",
            "\u{22c2}",
            "\u{22c3}",
            "\u{2a00}",
            "\u{2a01}",
            "\u{2a02}",
            "\u{2a04}",
            "\u{2a06}",
        ],
        FunctionSpec::new(0, big_op),
    );
    r.def(&["\\mathop"], FunctionSpec::new(1, mathop).primitive());
    r.def(
        &[
            "\\arcsin", "\\arccos", "\\arctan", "\\arctg", "\\arcctg", "\\arg", "\\ch", "\\cos", "\\cosec", "\\cosh", "\\cot", "\\cotg",
            "\\coth", "\\csc", "\\ctg", "\\cth", "\\deg", "\\dim", "\\exp", "\\hom", "\\ker", "\\lg", "\\ln", "\\log", "\\sec", "\\sin",
            "\\sinh", "\\sh", "\\tan", "\\tanh", "\\tg", "\\th",
        ],
        FunctionSpec::new(0, named),
    );
    r.def(&["\\det", "\\gcd", "\\inf", "\\lim", "\\max", "\\min", "\\Pr", "\\sup"], FunctionSpec::new(0, named_limits));
    r.def(
        &[
            "\\int", "\\iint", "\\iiint", "\\oint", "\\oiint", "\\oiiint", "\u{222b}", "\u{222c}", "\u{222d}", "\u{222e}", "\u{222f}",
            "\u{2230}",
        ],
        FunctionSpec::new(0, integral).in_argument(),
    );
    r.def(&["\\operatorname@", "\\operatornamewithlimits"], FunctionSpec::new(1, operatorname));
}
