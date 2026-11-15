//! `environments/cd.ts`: commutative diagrams.

use crate::build_common::wrap_fragment;
use crate::build_html::build_group;
use crate::dom::{DomNode, Prop};
use crate::error::{ParseError, Result};
use crate::functions::{Context, FunctionSpec, Registry};
use crate::options::Options;
use crate::parse_node::{AlignSpec, ArrayNode, ColSeparation, Kind, Mode, ParseNode, StyleStr, assert_symbol};
use crate::parser::{Parser, set_text_macro};
use crate::symbols::Group;

fn new_cell() -> ParseNode {
    ParseNode::new(Mode::Math, Kind::Styling { style: StyleStr::Display, reset_font: true, body: vec![] })
}

fn is_start_of_arrow(node: &ParseNode) -> bool {
    matches!(&node.kind, Kind::TextOrd { text } if text == "@")
}

fn is_label_end(node: &ParseNode, end: &str) -> bool {
    matches!(&node.kind, Kind::MathOrd { text } | Kind::Atom { text, .. } if text == end)
}

/// `cdArrow`.
fn cd_arrow(arrow: &str, labels: [ParseNode; 2], p: &mut Parser) -> Result<ParseNode> {
    let [l0, l1] = labels;
    match arrow {
        ">" => p.call_function("\\\\cdrightarrow", vec![l0], vec![Some(l1)], None, None),
        "<" => p.call_function("\\\\cdleftarrow", vec![l0], vec![Some(l1)], None, None),
        "A" | "V" => {
            let name = if arrow == "A" { "\\uparrow" } else { "\\downarrow" };
            let left = p.call_function("\\\\cdleft", vec![l0], vec![], None, None)?;
            let bare = ParseNode::new(Mode::Math, Kind::Atom { family: Group::Rel, text: name.into() });
            let sized = p.call_function("\\Big", vec![bare], vec![], None, None)?;
            let right = p.call_function("\\\\cdright", vec![l1], vec![], None, None)?;
            let group = ParseNode::ordgroup(Mode::Math, vec![left, sized, right]);
            p.call_function("\\\\cdparent", vec![group], vec![], None, None)
        }
        "=" => p.call_function("\\\\cdlongequal", vec![], vec![], None, None),
        "|" => {
            let arrow = ParseNode::new(Mode::Math, Kind::TextOrd { text: "\\Vert".into() });
            p.call_function("\\Big", vec![arrow], vec![], None, None)
        }
        _ => Ok(ParseNode::new(Mode::Math, Kind::TextOrd { text: " ".into() })),
    }
}

fn push_body(cell: &mut ParseNode, node: ParseNode) {
    if let Kind::Styling { body, .. } = &mut cell.kind {
        body.push(node);
    }
}

/// `parseCD`.
pub fn parse_cd(p: &mut Parser) -> Result<ParseNode> {
    let mut parsed_rows: Vec<Vec<ParseNode>> = Vec::new();
    p.gullet.begin_group();
    set_text_macro(p, "\\cr", "\\\\\\relax", false);
    p.gullet.begin_group();
    loop {
        parsed_rows.push(p.parse_expression(false, Some("\\\\"))?);
        p.gullet.end_group()?;
        p.gullet.begin_group();
        let next = p.fetch_text()?;
        if next == "&" || next == "\\\\" {
            p.consume();
        } else if next == "\\end" {
            if parsed_rows.last().is_some_and(Vec::is_empty) {
                parsed_rows.pop();
            }
            break;
        } else {
            let loc = p.next_token.as_ref().and_then(|t| t.loc);
            return Err(ParseError::at("Expected \\\\ or \\cr or \\end", loc));
        }
    }
    let mut body: Vec<Vec<ParseNode>> = vec![vec![]];
    for (i, row_nodes) in parsed_rows.into_iter().enumerate() {
        let mut cell = new_cell();
        let mut j = 0;
        while j < row_nodes.len() {
            if !is_start_of_arrow(&row_nodes[j]) {
                push_body(&mut cell, row_nodes[j].clone());
            } else {
                body.last_mut().unwrap().push(cell);
                j += 1;
                let Some(arrow_node) = row_nodes.get(j) else {
                    return Err(ParseError::internal("Expected node of symbol group type, but got undefined"));
                };
                let arrow_char = assert_symbol(arrow_node)?.to_owned();
                let mut labels = [ParseNode::ordgroup(Mode::Math, vec![]), ParseNode::ordgroup(Mode::Math, vec![])];
                if "=|.".contains(arrow_char.as_str()) {
                } else if "<>AV".contains(arrow_char.as_str()) {
                    for label in &mut labels {
                        let mut in_label = true;
                        let mut k = j + 1;
                        while k < row_nodes.len() {
                            if is_label_end(&row_nodes[k], &arrow_char) {
                                in_label = false;
                                j = k;
                                break;
                            }
                            if is_start_of_arrow(&row_nodes[k]) {
                                return Err(ParseError::at(
                                    format!("Missing a {arrow_char} character to complete a CD arrow."),
                                    row_nodes[k].loc,
                                ));
                            }
                            if let Kind::OrdGroup { body, .. } = &mut label.kind {
                                body.push(row_nodes[k].clone());
                            }
                            k += 1;
                        }
                        if in_label {
                            return Err(ParseError::at(
                                format!("Missing a {arrow_char} character to complete a CD arrow."),
                                row_nodes[j].loc,
                            ));
                        }
                    }
                } else {
                    return Err(ParseError::at("Expected one of \"<>AV=|.\" after @", row_nodes[j].loc));
                }
                let arrow = cd_arrow(&arrow_char, labels, p)?;
                let wrapped = ParseNode::new(Mode::Math, Kind::Styling { style: StyleStr::Display, reset_font: true, body: vec![arrow] });
                body.last_mut().unwrap().push(wrapped);
                cell = new_cell();
            }
            j += 1;
        }
        if i % 2 == 0 {
            body.last_mut().unwrap().push(cell);
        } else {
            let row = body.last_mut().unwrap();
            if !row.is_empty() {
                row.remove(0);
            }
        }
        body.push(vec![]);
    }
    p.gullet.end_group()?;
    p.gullet.end_group()?;
    let ncols = body[0].len();
    let cols = vec![AlignSpec::Align { align: "c".into(), pregap: Some(0.25), postgap: Some(0.25) }; ncols];
    let nrows = body.len();
    Ok(ParseNode::new(
        Mode::Math,
        Kind::Array(Box::new(ArrayNode {
            col_separation_type: Some(ColSeparation::Cd),
            hskip_before_and_after: false,
            add_jot: true,
            cols: Some(cols),
            arraystretch: 1.0,
            body,
            row_gaps: vec![None],
            h_lines_before_row: vec![vec![]; nrows + 1],
            tags: None,
            leqno: false,
        })),
    ))
}

fn cdlabel(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let side = if c.func_name == "\\\\cdleft" { "left" } else { "right" };
    Ok(ParseNode::new(p.mode, Kind::CdLabel { side, label: Box::new(args.into_iter().next().unwrap()) }))
}

pub fn html_label(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::CdLabel { side, label } = &group.kind else { unreachable!() };
    let new_options = options.having_style(options.style.sup());
    let mut label = wrap_fragment(build_group(label, &new_options, Some(options))?, options);
    if let Some(classes) = label.classes_mut() {
        classes.push(if *side == "left" { "cd-label-left" } else { "cd-label-right" });
    }
    let depth = label.depth();
    if let Some(s) = label.style_mut() {
        s.set_em(Prop::Bottom, 0.8 - depth);
    }
    label.set_height(0.0);
    label.set_depth(0.0);
    Ok(label)
}

fn cdparent(p: &mut Parser, _: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(ParseNode::new(p.mode, Kind::CdLabelParent { fragment: Box::new(args.into_iter().next().unwrap()) }))
}

pub fn html_label_parent(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::CdLabelParent { fragment } = &group.kind else { unreachable!() };
    let mut parent = wrap_fragment(build_group(fragment, options, None)?, options);
    if let Some(classes) = parent.classes_mut() {
        classes.push("cd-vert-arrow");
    }
    Ok(parent)
}

pub fn define(r: &mut Registry) {
    r.def(&["\\\\cdleft", "\\\\cdright"], FunctionSpec::new(1, cdlabel));
    r.def(&["\\\\cdparent"], FunctionSpec::new(1, cdparent));
}
