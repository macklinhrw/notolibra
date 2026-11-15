//! `environments/array.ts`: array, matrices, cases, aligned, gathered,
//! equation and the `CD` environment's table.

use super::{EnvContext, EnvSpec};
use crate::build_common::{Position, VListChild, VListElem, make_fragment, make_line_span, make_span, make_vlist};
use crate::build_html::{RealGroup, build_expression, build_group};
use crate::dom::{DomNode, Prop};
use crate::error::{ParseError, Result};
use crate::functions::{Context, FunctionSpec, Registry};
use crate::lexer::Token;
use crate::macro_expander::MacroDef;
use crate::options::Options;
use crate::parse_node::{
    AlignSpec, ArrayNode, ColSeparation, Kind, Mode, ParseNode, StyleStr, Tag, assert_character_group, assert_symbol, wrong_type,
};
use crate::parser::{Parser, set_text_macro};
use crate::style::Style;
use crate::units::{Measurement, calculate_size, em_string};
use std::collections::HashMap;

/// `getHLines`.
fn get_hlines(p: &mut Parser) -> Result<Vec<bool>> {
    let mut info = Vec::new();
    p.consume_spaces()?;
    let mut nxt = p.fetch_text()?;
    if nxt == "\\relax" {
        p.consume();
        p.consume_spaces()?;
        nxt = p.fetch_text()?;
    }
    while nxt == "\\hline" || nxt == "\\hdashline" {
        p.consume();
        info.push(nxt == "\\hdashline");
        p.consume_spaces()?;
        nxt = p.fetch_text()?;
    }
    Ok(info)
}

fn validate_ams(p: &Parser, name: &str) -> Result<()> {
    if !p.settings.display_mode {
        return Err(ParseError::new(format!("{{{name}}} can be used only in display mode.")));
    }
    Ok(())
}

/// `getAutoTag`.
fn get_auto_tag(name: &str) -> Option<bool> {
    if !name.contains("ed") { Some(!name.contains('*')) } else { None }
}

#[derive(Default)]
struct ArrayOptions {
    hskip_before_and_after: bool,
    add_jot: bool,
    cols: Option<Vec<AlignSpec>>,
    arraystretch: f64,
    col_separation_type: Option<ColSeparation>,
    auto_tag: Option<bool>,
    single_row: bool,
    empty_single_row: bool,
    max_num_cols: Option<usize>,
    leqno: bool,
}

fn macro_is_one(def: Option<MacroDef>) -> bool {
    match def {
        Some(MacroDef::Text(s)) => &*s == "1",
        Some(MacroDef::Static(s)) => s == "1",
        _ => false,
    }
}

fn macro_truthy(def: Option<MacroDef>) -> bool {
    def.is_some_and(|d| !crate::macros::macro_is_empty_string(&d))
}

/// `parseArray`: rows split by `\\`, columns by `&`, each cell in `style`.
fn parse_array(p: &mut Parser, mut o: ArrayOptions, style: StyleStr) -> Result<ParseNode> {
    p.gullet.begin_group();
    if !o.single_row {
        set_text_macro(p, "\\cr", "\\\\\\relax", false);
    }
    if o.arraystretch == 0.0 {
        match p.gullet.expand_macro_as_text("\\arraystretch")? {
            None => o.arraystretch = 1.0,
            Some(stretch) => {
                let value = parse_float(&stretch);
                if !(value > 0.0) {
                    return Err(ParseError::new(format!("Invalid \\arraystretch: {stretch}")));
                }
                o.arraystretch = value;
            }
        }
    }
    p.gullet.begin_group();
    let mut body: Vec<Vec<ParseNode>> = vec![vec![]];
    let mut row_gaps = Vec::new();
    let mut h_lines_before_row = Vec::new();
    let mut tags: Option<Vec<Tag>> = o.auto_tag.map(|_| Vec::new());
    let begin_row = |p: &mut Parser| {
        if o.auto_tag == Some(true) {
            set_text_macro(p, "\\@eqnsw", "1", true);
        }
    };
    let end_row = |p: &mut Parser, tags: &mut Option<Vec<Tag>>| -> Result<()> {
        if let Some(tags) = tags {
            if macro_truthy(p.gullet.macros.get("\\df@tag")) {
                tags.push(Tag::Manual(p.subparse(vec![Token::new("\\df@tag", None)])?));
                p.gullet.macros.set("\\df@tag", None, true);
            } else {
                tags.push(Tag::Auto(o.auto_tag == Some(true) && macro_is_one(p.gullet.macros.get("\\@eqnsw"))));
            }
        }
        Ok(())
    };
    begin_row(p);
    h_lines_before_row.push(get_hlines(p)?);
    loop {
        let cell_body = p.parse_expression(false, Some(if o.single_row { "\\end" } else { "\\\\" }))?;
        p.gullet.end_group()?;
        p.gullet.begin_group();
        let mut cell = ParseNode::ordgroup(p.mode, cell_body);
        cell = ParseNode::new(p.mode, Kind::Styling { style, reset_font: true, body: vec![cell] });
        body.last_mut().unwrap().push(cell);
        let next = p.fetch_text()?;
        if next == "&" {
            if let Some(max) = o.max_num_cols
                && body.last().unwrap().len() == max
                && (o.single_row || o.col_separation_type.is_some())
            {
                let loc = p.next_token.as_ref().and_then(|t| t.loc);
                return Err(ParseError::at("Too many tab characters: &", loc));
            }
            p.consume();
        } else if next == "\\end" {
            end_row(p, &mut tags)?;
            let row = body.last().unwrap();
            let empty_cell = row.len() == 1
                && matches!(&row[0].kind, Kind::Styling { body: b, .. } if b.len() == 1 && matches!(&b[0].kind, Kind::OrdGroup { body: inner, .. } if inner.is_empty()));
            let last_tag_manual = matches!(tags.as_ref().and_then(|t| t.last()), Some(Tag::Manual(_)));
            if empty_cell && (body.len() > 1 || !o.empty_single_row) && !last_tag_manual {
                body.pop();
            }
            if h_lines_before_row.len() < body.len() + 1 {
                h_lines_before_row.push(vec![]);
            }
            break;
        } else if next == "\\\\" {
            p.consume();
            let size = if p.gullet.future()?.text != " " { p.parse_size_group(true)? } else { None };
            row_gaps.push(match size {
                Some(ParseNode { kind: Kind::Size { value, .. }, .. }) => Some(value),
                _ => None,
            });
            end_row(p, &mut tags)?;
            h_lines_before_row.push(get_hlines(p)?);
            body.push(vec![]);
            begin_row(p);
        } else {
            let loc = p.next_token.as_ref().and_then(|t| t.loc);
            return Err(ParseError::at("Expected & or \\\\ or \\cr or \\end", loc));
        }
    }
    p.gullet.end_group()?;
    p.gullet.end_group()?;
    Ok(ParseNode::new(
        p.mode,
        Kind::Array(Box::new(ArrayNode {
            col_separation_type: o.col_separation_type,
            hskip_before_and_after: o.hskip_before_and_after,
            add_jot: o.add_jot,
            cols: o.cols,
            arraystretch: o.arraystretch,
            body,
            row_gaps,
            h_lines_before_row,
            tags,
            leqno: o.leqno,
        })),
    ))
}

/// `parseFloat`: the longest numeric prefix.
fn parse_float(s: &str) -> f64 {
    let s = s.trim_start();
    let mut end = 0;
    let b = s.as_bytes();
    if end < b.len() && (b[end] == b'+' || b[end] == b'-') {
        end += 1;
    }
    while end < b.len() && b[end].is_ascii_digit() {
        end += 1;
    }
    if end < b.len() && b[end] == b'.' {
        end += 1;
        while end < b.len() && b[end].is_ascii_digit() {
            end += 1;
        }
    }
    s[..end].parse().unwrap_or(f64::NAN)
}

/// `dCellStyle`.
fn d_cell_style(name: &str) -> StyleStr {
    if name.starts_with('d') { StyleStr::Display } else { StyleStr::Text }
}

struct OutRow {
    cells: Vec<Option<DomNode>>,
    height: f64,
    depth: f64,
    pos: f64,
}

pub fn html(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Array(a) = &group.kind else { unreachable!() };
    let nr = a.body.len();
    let mut nc = 0;
    let mut hlines: Vec<(f64, bool)> = Vec::new();
    let m = options.font_metrics();
    let rule_thickness = m.array_rule_width.max(options.min_rule_thickness);
    let pt = 1.0 / m.pt_per_em;
    let mut arraycolsep = 5.0 * pt;
    if a.col_separation_type == Some(ColSeparation::Small) {
        let local = options.having_style(Style::SCRIPT).size_multiplier;
        arraycolsep = 0.2778 * (local / options.size_multiplier);
    }
    let baselineskip =
        if a.col_separation_type == Some(ColSeparation::Cd) { calculate_size(&Measurement::new(3.0, "ex"), options)? } else { 12.0 * pt };
    let jot = 3.0 * pt;
    let arrayskip = a.arraystretch * baselineskip;
    let arstrut_height = 0.7 * arrayskip;
    let arstrut_depth = 0.3 * arrayskip;
    let mut total_height = 0.0;
    let set_hline_pos = |total_height: &mut f64, hlines_in_gap: &[bool], hlines: &mut Vec<(f64, bool)>| {
        for (i, dashed) in hlines_in_gap.iter().enumerate() {
            if i > 0 {
                *total_height += 0.25;
            }
            hlines.push((*total_height, *dashed));
        }
    };
    set_hline_pos(&mut total_height, &a.h_lines_before_row[0], &mut hlines);
    let mut body: Vec<OutRow> = Vec::with_capacity(nr);
    for r in 0..nr {
        let inrow = &a.body[r];
        let mut height = arstrut_height;
        let mut depth = arstrut_depth;
        nc = nc.max(inrow.len());
        let mut cells = Vec::with_capacity(inrow.len());
        for cell in inrow {
            let elt = build_group(cell, options, None)?;
            if depth < elt.depth() {
                depth = elt.depth();
            }
            if height < elt.height() {
                height = elt.height();
            }
            cells.push(Some(elt));
        }
        let mut gap = 0.0;
        if let Some(Some(row_gap)) = a.row_gaps.get(r) {
            gap = calculate_size(row_gap, options)?;
            if gap > 0.0 {
                gap += arstrut_depth;
                if depth < gap {
                    depth = gap;
                }
                gap = 0.0;
            }
        }
        if a.add_jot && r < nr - 1 {
            depth += jot;
        }
        total_height += height;
        let pos = total_height;
        total_height += depth + gap;
        body.push(OutRow { cells, height, depth, pos });
        set_hline_pos(&mut total_height, a.h_lines_before_row.get(r + 1).map_or(&[][..], |v| v), &mut hlines);
    }
    let offset = total_height / 2.0 + m.axis_height;
    let col_descriptions: &[AlignSpec] = a.cols.as_deref().unwrap_or(&[]);
    let mut cols: Vec<DomNode> = Vec::new();
    let mut tag_spans: Vec<VListChild> = Vec::new();
    if let Some(tags) = &a.tags
        && tags.iter().any(|t| !matches!(t, Tag::Auto(false)))
    {
        for (r, rw) in body.iter().enumerate() {
            let shift = rw.pos - offset;
            let mut span = match tags.get(r) {
                Some(Tag::Auto(true)) => make_span(vec!["eqn-num"], vec![], Some(options), None),
                Some(Tag::Manual(tag)) => {
                    make_span(vec![], build_expression(tag, options, RealGroup::Yes, (None, None))?, Some(options), None)
                }
                _ => make_span(vec![], vec![], Some(options), None),
            };
            span.depth = rw.depth;
            span.height = rw.height;
            tag_spans.push(VListChild::Elem(VListElem::shifted(DomNode::Span(span), shift)));
        }
    }
    let mut c = 0;
    let mut descr = 0;
    while c < nc || descr < col_descriptions.len() {
        let mut col_descr = col_descriptions.get(descr);
        let mut first_separator = true;
        while let Some(AlignSpec::Separator(sep)) = col_descr {
            if !first_separator {
                let mut col_sep = make_span(vec!["arraycolsep"], vec![], None, None);
                col_sep.style.set_em(Prop::Width, m.double_rule_sep);
                cols.push(DomNode::Span(col_sep));
            }
            if sep == "|" || sep == ":" {
                let line_type = if sep == "|" { "solid" } else { "dashed" };
                let mut separator = make_span(vec!["vertical-separator"], vec![], Some(options), None);
                separator.style.set_em(Prop::Height, total_height);
                separator.style.set_em(Prop::BorderRightWidth, rule_thickness);
                separator.style.set_raw(Prop::BorderRightStyle, line_type);
                separator.style.set_raw(Prop::Margin, format!("0 {}", em_string(-rule_thickness / 2.0)));
                let shift = total_height - offset;
                if shift != 0.0 {
                    separator.style.set_em(Prop::VerticalAlign, -shift);
                }
                cols.push(DomNode::Span(separator));
            } else {
                return Err(ParseError::new(format!("Invalid separator type: {sep}")));
            }
            descr += 1;
            col_descr = col_descriptions.get(descr);
            first_separator = false;
        }
        if c >= nc {
            c += 1;
            descr += 1;
            continue;
        }
        let (pregap, postgap, align) = match col_descr {
            Some(AlignSpec::Align { align, pregap, postgap }) => (*pregap, *postgap, Some(align.as_str())),
            _ => (None, None, None),
        };
        if c > 0 || a.hskip_before_and_after {
            let sepwidth = pregap.unwrap_or(arraycolsep);
            if sepwidth != 0.0 {
                let mut col_sep = make_span(vec!["arraycolsep"], vec![], None, None);
                col_sep.style.set_em(Prop::Width, sepwidth);
                cols.push(DomNode::Span(col_sep));
            }
        }
        let mut col_elems = Vec::new();
        for row in body.iter_mut() {
            let Some(Some(mut el)) = row.cells.get_mut(c).map(Option::take) else { continue };
            let shift = row.pos - offset;
            el.set_depth(row.depth);
            el.set_height(row.height);
            col_elems.push(VListChild::Elem(VListElem::shifted(el, shift)));
        }
        let col_vlist = make_vlist(Position::IndividualShift, col_elems, options);
        let class = match align.unwrap_or("c") {
            "l" => "col-align-l",
            "r" => "col-align-r",
            _ => "col-align-c",
        };
        cols.push(DomNode::Span(make_span(vec![class], vec![DomNode::Span(col_vlist)], None, None)));
        if c + 1 < nc || a.hskip_before_and_after {
            let sepwidth = postgap.unwrap_or(arraycolsep);
            if sepwidth != 0.0 {
                let mut col_sep = make_span(vec!["arraycolsep"], vec![], None, None);
                col_sep.style.set_em(Prop::Width, sepwidth);
                cols.push(DomNode::Span(col_sep));
            }
        }
        c += 1;
        descr += 1;
    }
    let mut table_body = DomNode::Span(make_span(vec!["mtable"], cols, None, None));
    if !hlines.is_empty() {
        let line = make_line_span("katex-hline", options, Some(rule_thickness));
        let dashes = make_line_span("katex-hdashline", options, Some(rule_thickness));
        let mut elems = vec![VListChild::Elem(VListElem::shifted(table_body, 0.0))];
        while let Some((pos, dashed)) = hlines.pop() {
            let shift = pos - offset;
            let l = if dashed { dashes.clone() } else { line.clone() };
            elems.push(VListChild::Elem(VListElem::shifted(DomNode::Span(l), shift)));
        }
        table_body = DomNode::Span(make_vlist(Position::IndividualShift, elems, options));
    }
    if tag_spans.is_empty() {
        Ok(DomNode::Span(make_span(vec!["mord"], vec![table_body], Some(options), None)))
    } else {
        let eqn_num_col = make_vlist(Position::IndividualShift, tag_spans, options);
        let tag_col = make_span(vec!["katex-tag"], vec![DomNode::Span(eqn_num_col)], Some(options), None);
        Ok(DomNode::Fragment(make_fragment(vec![table_body, DomNode::Span(tag_col)])))
    }
}

fn aligned_handler(p: &mut Parser, c: &EnvContext, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let name = c.env_name.as_str();
    if !name.contains("ed") {
        validate_ams(p, name)?;
    }
    let is_split = name == "split";
    let leqno = p.settings.leqno;
    let mut res = parse_array(
        p,
        ArrayOptions {
            cols: Some(vec![]),
            add_jot: true,
            auto_tag: if is_split { None } else { get_auto_tag(name) },
            empty_single_row: true,
            col_separation_type: Some(if name.contains("at") { ColSeparation::Alignat } else { ColSeparation::Align }),
            max_num_cols: if is_split { Some(2) } else { None },
            leqno,
            ..Default::default()
        },
        StyleStr::Display,
    )?;
    let mut num_maths = 0;
    let mut num_cols = 0;
    if let Some(arg) = args.first()
        && matches!(arg.kind, Kind::OrdGroup { .. })
    {
        let message = "Number of columns should be a positive integer";
        let n = assert_character_group(arg, message, false)?;
        if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) || n.parse::<usize>().unwrap_or(0) < 1 {
            return Err(ParseError::at(message, arg.loc));
        }
        num_maths = n.parse::<usize>().unwrap_or(0);
        num_cols = num_maths * 2;
    }
    let is_aligned = num_cols == 0;
    let Kind::Array(arr) = &mut res.kind else { unreachable!() };
    for row in arr.body.iter_mut() {
        for i in (1..row.len()).step_by(2) {
            let Kind::Styling { body, .. } = &mut row[i].kind else { return Err(wrong_type("styling", Some(&row[i]))) };
            let Kind::OrdGroup { body: inner, .. } = &mut body[0].kind else { return Err(wrong_type("ordgroup", Some(&body[0]))) };
            inner.insert(0, ParseNode::ordgroup(c.mode, vec![]));
        }
        if !is_aligned {
            let cur = row.len() / 2;
            if num_maths < cur {
                return Err(ParseError::at(format!("Too many math in a row: expected {num_maths}, but got {cur}"), row[0].loc));
            }
        } else if num_cols < row.len() {
            num_cols = row.len();
        }
    }
    let mut cols = Vec::with_capacity(num_cols);
    for i in 0..num_cols {
        let mut align = "r";
        let mut pregap = 0.0;
        if i % 2 == 1 {
            align = "l";
        } else if i > 0 && is_aligned {
            pregap = 1.0; // a \quad
        }
        cols.push(AlignSpec::Align { align: align.into(), pregap: Some(pregap), postgap: Some(0.0) });
    }
    arr.cols = Some(cols);
    arr.col_separation_type = Some(if is_aligned { ColSeparation::Align } else { ColSeparation::Alignat });
    Ok(res)
}

/// The column letters of `{array}` (`separators`) or `{subarray}`.
fn column_specs(arg: &ParseNode, separators: bool) -> Result<Vec<AlignSpec>> {
    let nodes: Vec<&ParseNode> = if arg.is_symbol() {
        vec![arg]
    } else {
        match &arg.kind {
            Kind::OrdGroup { body, .. } => body.iter().collect(),
            _ => return Err(wrong_type("ordgroup", Some(arg))),
        }
    };
    let letters = if separators { "lcr" } else { "lc" };
    nodes
        .into_iter()
        .map(|node| {
            let ca = assert_symbol(node)?;
            if letters.contains(ca) {
                Ok(AlignSpec::Align { align: ca.into(), pregap: None, postgap: None })
            } else if separators && (ca == "|" || ca == ":") {
                Ok(AlignSpec::Separator(ca.into()))
            } else {
                Err(ParseError::at(format!("Unknown column alignment: {ca}"), node.loc))
            }
        })
        .collect()
}

fn array_env(p: &mut Parser, c: &EnvContext, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let cols = column_specs(&args[0], true)?;
    let max = cols.len();
    parse_array(
        p,
        ArrayOptions { cols: Some(cols), hskip_before_and_after: true, max_num_cols: Some(max), ..Default::default() },
        d_cell_style(&c.env_name),
    )
}

fn matrix_env(p: &mut Parser, c: &EnvContext, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let base = c.env_name.replacen('*', "", 1);
    let delimiters = match base.as_str() {
        "matrix" => None,
        "pmatrix" => Some(("(", ")")),
        "bmatrix" => Some(("[", "]")),
        "Bmatrix" => Some(("\\{", "\\}")),
        "vmatrix" => Some(("|", "|")),
        _ => Some(("\\Vert", "\\Vert")),
    };
    let mut col_align = "c".to_owned();
    let mut o = ArrayOptions {
        hskip_before_and_after: false,
        cols: Some(vec![AlignSpec::Align { align: "c".into(), pregap: None, postgap: None }]),
        ..Default::default()
    };
    if c.env_name.ends_with('*') {
        p.consume_spaces()?;
        if p.fetch()?.text == "[" {
            p.consume();
            p.consume_spaces()?;
            col_align = p.fetch_text()?;
            if !matches!(col_align.as_str(), "l" | "c" | "r" | "") {
                let loc = p.next_token.as_ref().and_then(|t| t.loc);
                return Err(ParseError::at("Expected l or c or r", loc));
            }
            p.consume();
            p.consume_spaces()?;
            p.expect("]", true)?;
            p.consume();
            o.cols = Some(vec![AlignSpec::Align { align: col_align.clone(), pregap: None, postgap: None }]);
        }
    }
    let mut res = parse_array(p, o, d_cell_style(&c.env_name))?;
    let Kind::Array(arr) = &mut res.kind else { unreachable!() };
    let num_cols = arr.body.iter().map(Vec::len).max().unwrap_or(0);
    arr.cols = Some(vec![AlignSpec::Align { align: col_align, pregap: None, postgap: None }; num_cols]);
    Ok(match delimiters {
        Some((l, r)) => ParseNode::new(c.mode, Kind::LeftRight { body: vec![res], left: l.into(), right: r.into(), right_color: None }),
        None => res,
    })
}

fn smallmatrix_env(p: &mut Parser, _: &EnvContext, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let mut res = parse_array(p, ArrayOptions { arraystretch: 0.5, ..Default::default() }, StyleStr::Script)?;
    if let Kind::Array(arr) = &mut res.kind {
        arr.col_separation_type = Some(ColSeparation::Small);
    }
    Ok(res)
}

fn subarray_env(p: &mut Parser, _: &EnvContext, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let cols = column_specs(&args[0], false)?;
    if cols.len() > 1 {
        return Err(ParseError::new("{subarray} can contain only one column"));
    }
    let res = parse_array(
        p,
        ArrayOptions { cols: Some(cols), hskip_before_and_after: false, arraystretch: 0.5, ..Default::default() },
        StyleStr::Script,
    )?;
    if let Kind::Array(arr) = &res.kind
        && !arr.body.is_empty()
        && arr.body[0].len() > 1
    {
        return Err(ParseError::new("{subarray} can contain only one column"));
    }
    Ok(res)
}

fn cases_env(p: &mut Parser, c: &EnvContext, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    let o = ArrayOptions {
        arraystretch: 1.2,
        cols: Some(vec![
            AlignSpec::Align { align: "l".into(), pregap: Some(0.0), postgap: Some(1.0) },
            AlignSpec::Align { align: "l".into(), pregap: Some(0.0), postgap: Some(0.0) },
        ]),
        ..Default::default()
    };
    let res = parse_array(p, o, d_cell_style(&c.env_name))?;
    let r = c.env_name.contains('r');
    Ok(ParseNode::new(
        c.mode,
        Kind::LeftRight {
            body: vec![res],
            left: if r { "." } else { "\\{" }.into(),
            right: if r { "\\}" } else { "." }.into(),
            right_color: None,
        },
    ))
}

fn gathered_env(p: &mut Parser, c: &EnvContext, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    if c.env_name == "gather" || c.env_name == "gather*" {
        validate_ams(p, &c.env_name)?;
    }
    let leqno = p.settings.leqno;
    let o = ArrayOptions {
        cols: Some(vec![AlignSpec::Align { align: "c".into(), pregap: None, postgap: None }]),
        add_jot: true,
        col_separation_type: Some(ColSeparation::Gather),
        auto_tag: get_auto_tag(&c.env_name),
        empty_single_row: true,
        leqno,
        ..Default::default()
    };
    parse_array(p, o, StyleStr::Display)
}

fn equation_env(p: &mut Parser, c: &EnvContext, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    validate_ams(p, &c.env_name)?;
    let leqno = p.settings.leqno;
    let o = ArrayOptions {
        auto_tag: get_auto_tag(&c.env_name),
        empty_single_row: true,
        single_row: true,
        max_num_cols: Some(1),
        leqno,
        ..Default::default()
    };
    parse_array(p, o, StyleStr::Display)
}

fn cd_env(p: &mut Parser, c: &EnvContext, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    validate_ams(p, &c.env_name)?;
    super::cd::parse_cd(p)
}

fn hline(_: &mut Parser, c: &Context, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Err(ParseError::new(format!("{} valid only within array environment", c.func_name)))
}

pub fn define_functions(r: &mut Registry) {
    r.def(&["\\hline", "\\hdashline"], FunctionSpec::new(0, hline).in_text());
}

pub fn define(map: &mut HashMap<&'static str, EnvSpec>) {
    let env = |num_args, handler| EnvSpec { num_args, arg_types: &[], num_optional_args: 0, handler };
    for name in ["array", "darray"] {
        map.insert(name, env(1, array_env));
    }
    for name in [
        "matrix", "pmatrix", "bmatrix", "Bmatrix", "vmatrix", "Vmatrix", "matrix*", "pmatrix*", "bmatrix*", "Bmatrix*", "vmatrix*",
        "Vmatrix*",
    ] {
        map.insert(name, env(0, matrix_env));
    }
    map.insert("smallmatrix", env(0, smallmatrix_env));
    map.insert("subarray", env(1, subarray_env));
    for name in ["cases", "dcases", "rcases", "drcases"] {
        map.insert(name, env(0, cases_env));
    }
    for name in ["align", "align*", "aligned", "split"] {
        map.insert(name, env(0, aligned_handler));
    }
    for name in ["gathered", "gather", "gather*"] {
        map.insert(name, env(0, gathered_env));
    }
    for name in ["alignat", "alignat*", "alignedat"] {
        map.insert(name, env(1, aligned_handler));
    }
    for name in ["equation", "equation*"] {
        map.insert(name, env(0, equation_env));
    }
    map.insert("CD", env(0, cd_env));
}

/// Unused helper kept for `Mode` import symmetry.
#[allow(dead_code)]
fn math_mode() -> Mode {
    Mode::Math
}
