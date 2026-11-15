//! `functions/accent.ts` and `functions/accentunder.ts`.

use super::{ArgType, Context, FunctionSpec, Registry};
use crate::build_common::{Position, VListChild, VListElem, elem, kern, make_ord, make_span, make_vlist, static_svg, svg_data_width};
use crate::build_html::build_group;
use crate::dom::{CssStyle, CssValue, DomNode, Prop};
use crate::error::Result;
use crate::options::Options;
use crate::parse_node::{Kind, Mode, ParseNode, is_character_box, normalize_argument, wrong_type};
use crate::parser::Parser;
use crate::stretchy::stretchy_svg;
use crate::units::em_string;

/// `getBaseSymbol`: the symbol at the bottom of single-child spans.
fn base_symbol_skew(node: &DomNode) -> Option<f64> {
    match node {
        DomNode::Symbol(s) => Some(s.skew),
        _ => match node.html_children() {
            Some(children) if children.len() == 1 => base_symbol_skew(&children[0]),
            _ => None,
        },
    }
}

pub fn html(group: &ParseNode, options: &Options) -> Result<DomNode> {
    build(group, None, options)
}

/// The accent builder for a `supsub` whose base is an accented character box:
/// the scripts attach to the character, then the accent goes on top.
pub fn html_supsub(grp: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::SupSub { base: Some(accent), sup, sub } = &grp.kind else { unreachable!() };
    let Kind::Accent { base, .. } = &accent.kind else { return Err(wrong_type("accent", Some(accent))) };
    let replaced = ParseNode { kind: Kind::SupSub { base: Some(base.clone()), sup: sup.clone(), sub: sub.clone() }, ..grp.clone() };
    let built = build_group(&replaced, options, None)?;
    let DomNode::Span(supsub) = built else {
        return Err(crate::error::ParseError::internal("Expected span<HtmlDomNode>"));
    };
    build(accent, Some(supsub), options)
}

fn build(group: &ParseNode, sup_sub_group: Option<crate::dom::Span>, options: &Options) -> Result<DomNode> {
    let Kind::Accent { label, is_stretchy, is_shifty, base } = &group.kind else { return Err(wrong_type("accent", Some(group))) };
    let body = build_group(base, &options.having_cramped_style(), None)?;
    let must_shift = *is_shifty && is_character_box(base);
    let skew = if must_shift { base_symbol_skew(&body).unwrap_or(0.0) } else { 0.0 };
    let accent_below = label == "\\c";
    let mut clearance = if accent_below { body.height() + body.depth() } else { body.height().min(options.font_metrics().x_height) };

    let accent_body = if !*is_stretchy {
        let (accent, width) = if label == "\\vec" {
            (DomNode::Span(static_svg("vec", options)), svg_data_width("vec"))
        } else {
            let mut accent = make_ord(label, group.mode, false, options)?;
            let DomNode::Symbol(sym) = &mut accent else {
                return Err(crate::error::ParseError::internal("Expected symbolNode"));
            };
            sym.italic = 0.0;
            let width = sym.width;
            if accent_below {
                clearance += sym.depth;
            }
            (accent, width)
        };
        let mut accent_body = make_span(vec!["accent-body"], vec![accent], None, None);
        let full = label == "\\textcircled";
        if full {
            accent_body.classes.push("accent-full");
            clearance = body.height();
        }
        let mut left = skew;
        if !full {
            left -= width / 2.0;
        }
        accent_body.style.set_em(Prop::Left, left);
        if label == "\\textcircled" {
            accent_body.style.set_raw(Prop::Top, ".2em");
        }
        make_vlist(Position::FirstBaseline, vec![elem(body), kern(-clearance), elem(DomNode::Span(accent_body))], options)
    } else {
        let accent_body = stretchy_svg(group, options)?;
        let mut wrapper_style = CssStyle::default();
        if skew > 0.0 {
            wrapper_style.set_raw(Prop::Width, format!("calc(100% - {})", em_string(2.0 * skew)));
            wrapper_style.set(Prop::MarginLeft, CssValue::Em(crate::units::make_em(2.0 * skew)));
        }
        make_vlist(
            Position::FirstBaseline,
            vec![
                elem(body),
                VListChild::Elem(VListElem {
                    wrapper_classes: vec!["svg-align"],
                    wrapper_style,
                    ..VListElem::new(DomNode::Span(accent_body))
                }),
            ],
            options,
        )
    };
    let accent_wrap = make_span(vec!["mord", "katex-accent"], vec![DomNode::Span(accent_body)], Some(options), None);
    match sup_sub_group {
        Some(mut supsub) => {
            supsub.height = accent_wrap.height.max(supsub.height);
            supsub.children[0] = DomNode::Span(accent_wrap);
            if supsub.classes.is_empty() {
                supsub.classes.push("mord");
            } else {
                supsub.classes[0] = "mord";
            }
            Ok(DomNode::Span(supsub))
        }
        None => Ok(DomNode::Span(accent_wrap)),
    }
}

/// `NON_STRETCHY_ACCENT_REGEX`.
fn non_stretchy(name: &str) -> bool {
    matches!(
        name,
        "\\acute" | "\\grave" | "\\ddot" | "\\tilde" | "\\bar" | "\\breve" | "\\check" | "\\hat" | "\\vec" | "\\dot" | "\\mathring"
    )
}

fn math_accent(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let base = normalize_argument(args.into_iter().next().unwrap());
    let is_stretchy = !non_stretchy(&c.func_name);
    let is_shifty = !is_stretchy || matches!(c.func_name.as_str(), "\\widehat" | "\\widetilde" | "\\widecheck");
    Ok(ParseNode::new(p.mode, Kind::Accent { label: c.func_name.clone(), is_stretchy, is_shifty, base: Box::new(base) }))
}

fn text_accent(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let base = args.into_iter().next().unwrap();
    // A text accent in math mode is set as text (non-strict).
    let _ = p.mode;
    Ok(ParseNode::new(Mode::Text, Kind::Accent { label: c.func_name.clone(), is_stretchy: false, is_shifty: true, base: Box::new(base) }))
}

pub fn html_under(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::AccentUnder { label, base } = &group.kind else { unreachable!() };
    let inner = build_group(base, options, None)?;
    let accent_body = stretchy_svg(group, options)?;
    let k = if label == "\\utilde" { 0.12 } else { 0.0 };
    let h = inner.height();
    let vlist = make_vlist(
        Position::Top(h),
        vec![VListChild::Elem(VListElem::new(DomNode::Span(accent_body)).with_classes(vec!["svg-align"])), kern(k), elem(inner)],
        options,
    );
    Ok(DomNode::Span(make_span(vec!["mord", "accentunder"], vec![DomNode::Span(vlist)], Some(options), None)))
}

fn accent_under(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(ParseNode::new(p.mode, Kind::AccentUnder { label: c.func_name.clone(), base: Box::new(args.into_iter().next().unwrap()) }))
}

pub fn define(r: &mut Registry) {
    r.def(
        &[
            "\\acute",
            "\\grave",
            "\\ddot",
            "\\tilde",
            "\\bar",
            "\\breve",
            "\\check",
            "\\hat",
            "\\vec",
            "\\dot",
            "\\mathring",
            "\\widecheck",
            "\\widehat",
            "\\widetilde",
            "\\overrightarrow",
            "\\overleftarrow",
            "\\Overrightarrow",
            "\\overleftrightarrow",
            "\\overgroup",
            "\\overlinesegment",
            "\\overleftharpoon",
            "\\overrightharpoon",
        ],
        FunctionSpec::new(1, math_accent),
    );
    r.def(
        &["\\'", "\\`", "\\^", "\\~", "\\=", "\\u", "\\.", "\\\"", "\\c", "\\r", "\\H", "\\v", "\\textcircled"],
        FunctionSpec::new(1, text_accent).in_text().args(&[ArgType::Primitive]),
    );
    r.def(
        &["\\underleftarrow", "\\underrightarrow", "\\underleftrightarrow", "\\undergroup", "\\underlinesegment", "\\utilde"],
        FunctionSpec::new(1, accent_under),
    );
}
