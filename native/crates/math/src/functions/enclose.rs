//! `functions/enclose.ts`: `\colorbox`, `\fcolorbox`, `\fbox`, `\cancel`s,
//! `\sout`, `\phase` and `\angl`.

use super::{ArgType, Context, FunctionSpec, Registry};
use crate::build_common::{Position, VListChild, VListElem, make_span, make_svg_span, make_vlist, wrap_fragment};
use crate::build_html::build_group;
use crate::dom::{DomNode, Prop, SvgChild, SvgNode};
use crate::error::Result;
use crate::options::Options;
use crate::parse_node::{Kind, ParseNode, is_character_box, wrong_type};
use crate::parser::Parser;
use crate::stretchy::stretchy_enclose;
use crate::svg_geometry::phase_path;
use crate::units::{Measurement, calculate_size, em_string, make_em};

pub fn html(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Enclose { label, body, background_color, border_color } = &group.kind else { unreachable!() };
    let mut inner = wrap_fragment(build_group(body, options, None)?, options);
    let label = &label[1..];
    let mut scale = options.size_multiplier;
    let is_single_char = is_character_box(body);
    let img;
    let img_shift;
    if label == "sout" {
        let mut span = make_span(vec!["katex-stretchy", "katex-sout"], vec![], None, None);
        span.height = options.font_metrics().default_rule_thickness / scale;
        img = span;
        img_shift = -0.5 * options.font_metrics().x_height;
    } else if label == "phase" {
        let line_weight = calculate_size(&Measurement::new(0.6, "pt"), options)?;
        let clearance = calculate_size(&Measurement::new(0.35, "ex"), options)?;
        let new_options = options.having_base_sizing();
        scale /= new_options.size_multiplier;
        let angle_height = inner.height() + inner.depth() + line_weight + clearance;
        if let Some(s) = inner.style_mut() {
            s.set_em(Prop::PaddingLeft, angle_height / 2.0 + line_weight);
        }
        let view_box_height = (1000.0 * angle_height * scale).floor();
        let path = phase_path(view_box_height);
        let svg = SvgNode {
            children: vec![SvgChild::Path { name: "phase", alternate: Some(path) }],
            attributes: vec![
                ("width", "400em".into()),
                ("height", em_string(view_box_height / 1000.0)),
                ("viewBox", format!("0 0 400000 {}", crate::units::js_number(view_box_height))),
                ("preserveAspectRatio", "xMinYMin slice".into()),
            ],
        };
        let mut span = make_svg_span(vec!["hide-tail"], svg, Some(options));
        span.style.set_em(Prop::Height, angle_height);
        img = span;
        img_shift = inner.depth() + line_weight + clearance;
    } else {
        if label.contains("cancel") {
            if !is_single_char && let Some(c) = inner.classes_mut() {
                c.push("cancel-pad");
            }
        } else if label == "angl" {
            if let Some(c) = inner.classes_mut() {
                c.push("anglpad");
            }
        } else if let Some(c) = inner.classes_mut() {
            c.push("boxpad");
        }
        let m = options.font_metrics();
        let (top_pad, bottom_pad, rule_thickness);
        if label.contains("box") {
            rule_thickness = m.fboxrule.max(options.min_rule_thickness);
            top_pad = m.fboxsep + if label == "colorbox" { 0.0 } else { rule_thickness };
            bottom_pad = top_pad;
        } else if label == "angl" {
            rule_thickness = m.default_rule_thickness.max(options.min_rule_thickness);
            top_pad = 4.0 * rule_thickness;
            bottom_pad = (0.25 - inner.depth()).max(0.0);
        } else {
            rule_thickness = 0.0;
            top_pad = if is_single_char { 0.2 } else { 0.0 };
            bottom_pad = top_pad;
        }
        let mut span = stretchy_enclose(&inner, label, top_pad, bottom_pad, options);
        if label.contains("fbox") || label.contains("boxed") || label.contains("fcolorbox") {
            span.style.set_raw(Prop::BorderStyle, "solid");
            span.style.set_em(Prop::BorderWidth, rule_thickness);
        } else if label == "angl" && rule_thickness != 0.049 {
            span.style.set_em(Prop::BorderTopWidth, rule_thickness);
            span.style.set_em(Prop::BorderRightWidth, rule_thickness);
        }
        img_shift = inner.depth() + bottom_pad;
        if let Some(bg) = background_color {
            span.style.set_raw(Prop::BackgroundColor, bg.clone());
            if let Some(border) = border_color {
                span.style.set_raw(Prop::BorderColor, border.clone());
            }
        }
        img = span;
    }
    let _ = make_em;
    let (inner_h, inner_d) = (inner.height(), inner.depth());
    let mut vlist = if background_color.is_some() {
        make_vlist(
            Position::IndividualShift,
            vec![VListChild::Elem(VListElem::shifted(DomNode::Span(img), img_shift)), VListChild::Elem(VListElem::shifted(inner, 0.0))],
            options,
        )
    } else {
        let classes = if label.contains("cancel") || label.contains("phase") { vec!["svg-align"] } else { vec![] };
        make_vlist(
            Position::IndividualShift,
            vec![
                VListChild::Elem(VListElem::shifted(inner, 0.0)),
                VListChild::Elem(VListElem { shift: img_shift, wrapper_classes: classes, ..VListElem::new(DomNode::Span(img)) }),
            ],
            options,
        )
    };
    if label.contains("cancel") {
        vlist.height = inner_h;
        vlist.depth = inner_d;
    }
    if label.contains("cancel") && !is_single_char {
        Ok(DomNode::Span(make_span(vec!["mord", "cancel-lap"], vec![DomNode::Span(vlist)], Some(options), None)))
    } else {
        Ok(DomNode::Span(make_span(vec!["mord"], vec![DomNode::Span(vlist)], Some(options), None)))
    }
}

fn color_of(node: &ParseNode) -> Result<std::rc::Rc<str>> {
    match &node.kind {
        Kind::ColorToken { color } => Ok(color.clone()),
        _ => Err(wrong_type("color-token", Some(node))),
    }
}

fn colorbox(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let color = color_of(&args[0])?;
    let body = args.into_iter().nth(1).unwrap();
    Ok(ParseNode::new(
        p.mode,
        Kind::Enclose { label: c.func_name.clone(), body: Box::new(body), background_color: Some(color), border_color: None },
    ))
}

fn fcolorbox(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let border = color_of(&args[0])?;
    let background = color_of(&args[1])?;
    let body = args.into_iter().nth(2).unwrap();
    Ok(ParseNode::new(
        p.mode,
        Kind::Enclose { label: c.func_name.clone(), body: Box::new(body), background_color: Some(background), border_color: Some(border) },
    ))
}

fn fbox(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(ParseNode::new(
        p.mode,
        Kind::Enclose {
            label: "\\fbox".into(),
            body: Box::new(args.into_iter().next().unwrap()),
            background_color: None,
            border_color: None,
        },
    ))
}

fn plain(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(ParseNode::new(
        p.mode,
        Kind::Enclose {
            label: c.func_name.clone(),
            body: Box::new(args.into_iter().next().unwrap()),
            background_color: None,
            border_color: None,
        },
    ))
}

pub fn define(r: &mut Registry) {
    r.def(&["\\colorbox"], FunctionSpec::new(2, colorbox).in_text().args(&[ArgType::Color, ArgType::Hbox]));
    r.def(&["\\fcolorbox"], FunctionSpec::new(3, fcolorbox).in_text().args(&[ArgType::Color, ArgType::Color, ArgType::Hbox]));
    r.def(&["\\fbox"], FunctionSpec::new(1, fbox).in_text().args(&[ArgType::Hbox]));
    r.def(&["\\cancel", "\\bcancel", "\\xcancel", "\\phase"], FunctionSpec::new(1, plain));
    r.def(&["\\sout"], FunctionSpec::new(1, plain).in_text());
    r.def(&["\\angl"], FunctionSpec::new(1, plain).args(&[ArgType::Hbox]));
}
