//! `functions/genfrac.ts`: fractions, binomials, `\over`-style infixes.

use super::{ArgType, Context, FunctionSpec, Registry};
use crate::build_common::{Position, VListChild, VListElem, make_line_span, make_span, make_vlist};
use crate::build_html::{build_group, make_null_delimiter};
use crate::delimiter::make_custom_sized_delim;
use crate::dom::DomNode;
use crate::error::{ParseError, Result};
use crate::options::Options;
use crate::parse_node::{GenfracNode, Kind, ParseNode, StyleStr, normalize_argument, wrong_type};
use crate::parser::Parser;
use crate::style::Style;
use crate::symbols::Group;
use crate::units::calculate_size;

pub fn html(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Genfrac(g) = &group.kind else { unreachable!() };
    let style = options.style;
    let nstyle = style.frac_num();
    let dstyle = style.frac_den();
    let new_options = options.having_style(nstyle);
    let mut numerm = build_group(&g.numer, &new_options, Some(options))?;
    if g.continued {
        // \cfrac inserts a \mathstrut in the numerator and denominator.
        let h_strut = 8.5 / options.font_metrics().pt_per_em;
        let d_strut = 3.5 / options.font_metrics().pt_per_em;
        let (h, d) = (numerm.height(), numerm.depth());
        numerm.set_height(if h < h_strut { h_strut } else { h });
        numerm.set_depth(if d < d_strut { d_strut } else { d });
    }
    let new_options = options.having_style(dstyle);
    let denomm = build_group(&g.denom, &new_options, Some(options))?;

    let (rule, rule_width, rule_spacing) = if g.has_bar_line {
        let rule = match &g.bar_size {
            Some(size) => make_line_span("frac-line", options, Some(calculate_size(size, options)?)),
            None => make_line_span("frac-line", options, None),
        };
        let h = rule.height;
        (Some(rule), h, h)
    } else {
        (None, 0.0, options.font_metrics().default_rule_thickness)
    };

    let metrics = options.font_metrics();
    let (mut num_shift, clearance, mut denom_shift);
    if style.size() == Style::DISPLAY.size() {
        num_shift = metrics.num1;
        clearance = if rule_width > 0.0 { 3.0 * rule_spacing } else { 7.0 * rule_spacing };
        denom_shift = metrics.denom1;
    } else {
        if rule_width > 0.0 {
            num_shift = metrics.num2;
            clearance = rule_spacing;
        } else {
            num_shift = metrics.num3;
            clearance = 3.0 * rule_spacing;
        }
        denom_shift = metrics.denom2;
    }

    let mut frac = match rule {
        None => {
            let candidate = (num_shift - numerm.depth()) - (denomm.height() - denom_shift);
            if candidate < clearance {
                num_shift += 0.5 * (clearance - candidate);
                denom_shift += 0.5 * (clearance - candidate);
            }
            make_vlist(
                Position::IndividualShift,
                vec![VListChild::Elem(VListElem::shifted(denomm, denom_shift)), VListChild::Elem(VListElem::shifted(numerm, -num_shift))],
                options,
            )
        }
        Some(rule) => {
            let axis = metrics.axis_height;
            if (num_shift - numerm.depth()) - (axis + 0.5 * rule_width) < clearance {
                num_shift += clearance - ((num_shift - numerm.depth()) - (axis + 0.5 * rule_width));
            }
            if (axis - 0.5 * rule_width) - (denomm.height() - denom_shift) < clearance {
                denom_shift += clearance - ((axis - 0.5 * rule_width) - (denomm.height() - denom_shift));
            }
            let mid_shift = -(axis - 0.5 * rule_width);
            make_vlist(
                Position::IndividualShift,
                vec![
                    VListChild::Elem(VListElem::shifted(denomm, denom_shift)),
                    VListChild::Elem(VListElem::shifted(DomNode::Span(rule), mid_shift)),
                    VListChild::Elem(VListElem::shifted(numerm, -num_shift)),
                ],
                options,
            )
        }
    };

    let new_options = options.having_style(style);
    frac.height *= new_options.size_multiplier / options.size_multiplier;
    frac.depth *= new_options.size_multiplier / options.size_multiplier;

    let delim_size = if style.size() == Style::DISPLAY.size() {
        metrics.delim1
    } else if style.size() == Style::SCRIPTSCRIPT.size() {
        options.having_style(Style::SCRIPT).font_metrics().delim2
    } else {
        metrics.delim2
    };
    let left = match &g.left_delim {
        None => make_null_delimiter(options, vec!["mopen"]),
        Some(d) => make_custom_sized_delim(d, delim_size, true, &options.having_style(style), group.mode, vec!["mopen"])?,
    };
    let right = if g.continued {
        make_span(vec![], vec![], None, None)
    } else {
        match &g.right_delim {
            None => make_null_delimiter(options, vec!["mclose"]),
            Some(d) => make_custom_sized_delim(d, delim_size, true, &options.having_style(style), group.mode, vec!["mclose"])?,
        }
    };
    let mut classes = vec!["mord"];
    classes.extend(new_options.sizing_classes(options));
    Ok(DomNode::Span(make_span(
        classes,
        vec![DomNode::Span(left), DomNode::Span(make_span(vec!["mfrac"], vec![DomNode::Span(frac)], None, None)), DomNode::Span(right)],
        Some(options),
        None,
    )))
}

/// `wrapWithStyle`.
fn wrap_with_style(frac: ParseNode, style: Option<StyleStr>) -> ParseNode {
    match style {
        None => frac,
        Some(style) => ParseNode::new(frac.mode, Kind::Styling { style, reset_font: false, body: vec![frac] }),
    }
}

fn genfrac(p: &mut Parser, c: &Context, mut args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let denom = args.pop().unwrap();
    let numer = args.pop().unwrap();
    let name = c.func_name.as_str();
    let (has_bar_line, left, right) = match name {
        "\\cfrac" | "\\dfrac" | "\\frac" | "\\tfrac" => (true, None, None),
        "\\\\atopfrac" => (false, None, None),
        "\\dbinom" | "\\binom" | "\\tbinom" => (false, Some("("), Some(")")),
        "\\\\bracefrac" => (false, Some("\\{"), Some("\\}")),
        "\\\\brackfrac" => (false, Some("["), Some("]")),
        _ => return Err(ParseError::internal("Unrecognized genfrac command")),
    };
    let continued = name == "\\cfrac";
    let style = if continued || name.starts_with("\\d") {
        Some(StyleStr::Display)
    } else if name.starts_with("\\t") {
        Some(StyleStr::Text)
    } else {
        None
    };
    let node = ParseNode::new(
        p.mode,
        Kind::Genfrac(GenfracNode {
            continued,
            numer: Box::new(numer),
            denom: Box::new(denom),
            has_bar_line,
            left_delim: left.map(Into::into),
            right_delim: right.map(Into::into),
            bar_size: None,
        }),
    );
    Ok(wrap_with_style(node, style))
}

fn infix(p: &mut Parser, c: &Context, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let replace_with = match c.func_name.as_str() {
        "\\over" => "\\frac",
        "\\choose" => "\\binom",
        "\\atop" => "\\\\atopfrac",
        "\\brace" => "\\\\bracefrac",
        "\\brack" => "\\\\brackfrac",
        _ => return Err(ParseError::internal("Unrecognized infix genfrac command")),
    };
    Ok(ParseNode::new(p.mode, Kind::Infix { replace_with, size: None, token: c.token.clone() }))
}

/// `delimFromValue`.
fn delim_from_value(s: &str) -> Option<String> {
    if s.is_empty() || s == "." { None } else { Some(s.to_owned()) }
}

fn genfrac_full(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let mut args = args.into_iter();
    let (a0, a1, a2, a3, numer, denom) = (
        args.next().unwrap(),
        args.next().unwrap(),
        args.next().unwrap(),
        args.next().unwrap(),
        args.next().unwrap(),
        args.next().unwrap(),
    );
    let left_node = normalize_argument(a0);
    let left = match &left_node.kind {
        Kind::Atom { family: Group::Open, text } => delim_from_value(text),
        _ => None,
    };
    let right_node = normalize_argument(a1);
    let right = match &right_node.kind {
        Kind::Atom { family: Group::Close, text } => delim_from_value(text),
        _ => None,
    };
    let Kind::Size { value, is_blank } = a2.kind else { return Err(wrong_type("size", Some(&a2))) };
    let (has_bar_line, bar_size) = if is_blank { (true, None) } else { (value.number > 0.0, Some(value)) };
    let style_index = |text: &str| -> Option<StyleStr> {
        // `stylArray[Number(text)]`.
        match text.trim() {
            "0" => Some(StyleStr::Display),
            "1" => Some(StyleStr::Text),
            "2" => Some(StyleStr::Script),
            "3" => Some(StyleStr::Scriptscript),
            _ => None,
        }
    };
    let size = match &a3.kind {
        Kind::OrdGroup { body, .. } => match body.first() {
            Some(first) => match &first.kind {
                Kind::TextOrd { text } => style_index(text),
                _ => return Err(wrong_type("textord", Some(first))),
            },
            None => None,
        },
        Kind::TextOrd { text } => style_index(text),
        _ => return Err(wrong_type("textord", Some(&a3))),
    };
    let node = ParseNode::new(
        p.mode,
        Kind::Genfrac(GenfracNode {
            continued: false,
            numer: Box::new(numer),
            denom: Box::new(denom),
            has_bar_line,
            bar_size,
            left_delim: left,
            right_delim: right,
        }),
    );
    Ok(wrap_with_style(node, size))
}

fn above(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let arg = args.into_iter().next().unwrap();
    let Kind::Size { value, .. } = arg.kind else { return Err(wrong_type("size", Some(&arg))) };
    Ok(ParseNode::new(p.mode, Kind::Infix { replace_with: "\\\\abovefrac", size: Some(value), token: c.token.clone() }))
}

fn abovefrac(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let mut args = args.into_iter();
    let (numer, infix, denom) = (args.next().unwrap(), args.next().unwrap(), args.next().unwrap());
    let Kind::Infix { size, .. } = &infix.kind else { return Err(wrong_type("infix", Some(&infix))) };
    let Some(bar_size) = size.clone() else {
        return Err(ParseError::internal("\\\\abovefrac expected size, but got undefined"));
    };
    let has_bar_line = bar_size.number > 0.0;
    Ok(ParseNode::new(
        p.mode,
        Kind::Genfrac(GenfracNode {
            continued: false,
            numer: Box::new(numer),
            denom: Box::new(denom),
            has_bar_line,
            bar_size: Some(bar_size),
            left_delim: None,
            right_delim: None,
        }),
    ))
}

pub fn define(r: &mut Registry) {
    r.def(
        &["\\cfrac", "\\dfrac", "\\frac", "\\tfrac", "\\dbinom", "\\binom", "\\tbinom", "\\\\atopfrac", "\\\\bracefrac", "\\\\brackfrac"],
        FunctionSpec::new(2, genfrac).in_argument(),
    );
    r.def(&["\\over", "\\choose", "\\atop", "\\brace", "\\brack"], FunctionSpec::new(0, infix).infix());
    r.def(
        &["\\genfrac"],
        FunctionSpec::new(6, genfrac_full).in_argument().args(&[
            ArgType::Math,
            ArgType::Math,
            ArgType::Size,
            ArgType::Text,
            ArgType::Math,
            ArgType::Math,
        ]),
    );
    r.def(&["\\above"], FunctionSpec::new(1, above).args(&[ArgType::Size]).infix());
    r.def(&["\\\\abovefrac"], FunctionSpec::new(3, abovefrac).args(&[ArgType::Math, ArgType::Size, ArgType::Math]));
}
