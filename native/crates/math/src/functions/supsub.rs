//! `functions/supsub.ts`: super- and subscripts (TeXbook rules 18a–f).

use crate::build_common::{Position, VListChild, VListElem, make_span, make_vlist};
use crate::build_html::{build_group, build_optional_group, get_type_of_dom_tree};
use crate::dom::DomNode;
use crate::error::Result;
use crate::options::Options;
use crate::parse_node::{Kind, OpBase, ParseNode, is_character_box};
use crate::style::Style;
use crate::units::make_em;

/// `htmlBuilderDelegate`: whether the base builds the scripts itself.
fn delegates(base: &ParseNode, has_sub: bool, options: &Options) -> bool {
    match &base.kind {
        Kind::Op(op) => op.limits && (options.style.size() == Style::DISPLAY.size() || op.always_handle_sup_sub),
        Kind::OperatorName { always_handle_sup_sub, limits, .. } => {
            *always_handle_sup_sub && (options.style.size() == Style::DISPLAY.size() || *limits)
        }
        Kind::Accent { base, .. } => is_character_box(base),
        Kind::HorizBrace { is_over, .. } => !has_sub == *is_over,
        _ => false,
    }
}

pub fn html(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::SupSub { base: value_base, sup: value_sup, sub: value_sub } = &group.kind else { unreachable!() };
    if let Some(base) = value_base.as_deref()
        && delegates(base, value_sub.is_some(), options)
    {
        return match &base.kind {
            Kind::Op(_) => super::op::html_op(base, value_sup.as_deref(), value_sub.as_deref(), true, options),
            Kind::OperatorName { .. } => super::op::html_operatorname_with(base, value_sup.as_deref(), value_sub.as_deref(), true, options),
            Kind::Accent { .. } => super::accent::html_supsub(group, options),
            _ => super::horiz_brace::html_supsub(group, options),
        };
    }

    let base = build_optional_group(value_base.as_deref(), options, None)?;
    let metrics = options.font_metrics();
    let mut sup_shift = 0.0;
    let mut sub_shift = 0.0;
    let is_char_box = value_base.as_deref().is_some_and(is_character_box);
    let mut supm = None;
    let mut subm = None;
    if let Some(sup) = value_sup.as_deref() {
        let new_options = options.having_style(options.style.sup());
        let built = build_group(sup, &new_options, Some(options))?;
        if !is_char_box {
            sup_shift = base.height() - new_options.font_metrics().sup_drop * new_options.size_multiplier / options.size_multiplier;
        }
        supm = Some(built);
    }
    if let Some(sub) = value_sub.as_deref() {
        let new_options = options.having_style(options.style.sub());
        let built = build_group(sub, &new_options, Some(options))?;
        if !is_char_box {
            sub_shift = base.depth() + new_options.font_metrics().sub_drop * new_options.size_multiplier / options.size_multiplier;
        }
        subm = Some(built);
    }
    let min_sup_shift = if options.style == Style::DISPLAY {
        metrics.sup1
    } else if options.style.cramped() {
        metrics.sup3
    } else {
        metrics.sup2
    };
    // \scriptspace, scaled to the current size.
    let margin_right = make_em((0.5 / metrics.pt_per_em) / options.size_multiplier);
    let mut margin_left = None;
    if subm.is_some() {
        let is_oiint = value_base
            .as_deref()
            .is_some_and(|b| matches!(&b.kind, Kind::Op(op) if matches!(&op.base, OpBase::Symbol(n) if n == "\\oiint" || n == "\\oiiint")));
        if matches!(base, DomNode::Symbol(_)) || is_oiint {
            margin_left = Some(make_em(-base.italic()));
        }
    }
    let supsub = match (supm, subm) {
        (Some(supm), Some(subm)) => {
            sup_shift = sup_shift.max(min_sup_shift).max(supm.depth() + 0.25 * metrics.x_height);
            sub_shift = sub_shift.max(metrics.sub2);
            let rule_width = metrics.default_rule_thickness;
            let max_width = 4.0 * rule_width;
            if (sup_shift - supm.depth()) - (subm.height() - sub_shift) < max_width {
                sub_shift = max_width - (sup_shift - supm.depth()) + subm.height();
                let psi = 0.8 * metrics.x_height - (sup_shift - supm.depth());
                if psi > 0.0 {
                    sup_shift += psi;
                    sub_shift -= psi;
                }
            }
            let sub_elem = VListElem { shift: sub_shift, margin_right: Some(margin_right), margin_left, ..VListElem::new(subm) };
            let sup_elem = VListElem { shift: -sup_shift, margin_right: Some(margin_right), ..VListElem::new(supm) };
            make_vlist(Position::IndividualShift, vec![VListChild::Elem(sub_elem), VListChild::Elem(sup_elem)], options)
        }
        (None, Some(subm)) => {
            sub_shift = sub_shift.max(metrics.sub1).max(subm.height() - 0.8 * metrics.x_height);
            let e = VListElem { margin_left, margin_right: Some(margin_right), ..VListElem::new(subm) };
            make_vlist(Position::Shift(sub_shift), vec![VListChild::Elem(e)], options)
        }
        (Some(supm), None) => {
            sup_shift = sup_shift.max(min_sup_shift).max(supm.depth() + 0.25 * metrics.x_height);
            let e = VListElem { margin_right: Some(margin_right), ..VListElem::new(supm) };
            make_vlist(Position::Shift(-sup_shift), vec![VListChild::Elem(e)], options)
        }
        (None, None) => return Err(crate::error::ParseError::internal("supsub must have either sup or sub.")),
    };
    let mclass = get_type_of_dom_tree(&base, Some(true)).unwrap_or("mord");
    Ok(DomNode::Span(make_span(
        vec![mclass],
        vec![base, DomNode::Span(make_span(vec!["msupsub"], vec![DomNode::Span(supsub)], None, None))],
        Some(options),
        None,
    )))
}
