//! `functions/text.ts` and `functions/verb.ts`.

use super::{ArgType, Context, FunctionSpec, Registry};
use crate::build_common::{make_span, make_symbol, try_combine_chars};
use crate::build_html::{RealGroup, build_expression};
use crate::dom::DomNode;
use crate::error::{ParseError, Result};
use crate::options::Options;
use crate::parse_node::{Kind, ParseNode, ordargument};
use crate::parser::Parser;

/// `optionsWithFont`.
fn options_with_font(font: Option<&str>, options: &Options) -> Options {
    match font {
        None => options.clone(),
        Some("\\textrm") | Some("\\textnormal") => options.with_text_font_family("textrm"),
        Some("\\textsf") => options.with_text_font_family("textsf"),
        Some("\\texttt") => options.with_text_font_family("texttt"),
        Some("\\textbf") => options.with_text_font_weight("textbf"),
        Some("\\textmd") => options.with_text_font_weight("textmd"),
        Some("\\emph") => {
            if options.font_shape == "textit" {
                options.with_text_font_shape("textup")
            } else {
                options.with_text_font_shape("textit")
            }
        }
        Some("\\textit") => options.with_text_font_shape("textit"),
        Some("\\textup") => options.with_text_font_shape("textup"),
        // `\text` (and any other name) sets no family: `withTextFontShape(undefined)`.
        Some(_) => options.with_text_font_shape(""),
    }
}

pub fn html(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Text { body, font } = &group.kind else { unreachable!() };
    let new_options = options_with_font(*font, options);
    let inner = build_expression(body, &new_options, RealGroup::Yes, (None, None))?;
    Ok(DomNode::Span(make_span(vec!["mord", "text"], inner, Some(&new_options), None)))
}

fn static_name(name: &str) -> &'static str {
    match name {
        "\\text" => "\\text",
        "\\textrm" => "\\textrm",
        "\\textsf" => "\\textsf",
        "\\texttt" => "\\texttt",
        "\\textnormal" => "\\textnormal",
        "\\textbf" => "\\textbf",
        "\\textmd" => "\\textmd",
        "\\textit" => "\\textit",
        "\\textup" => "\\textup",
        _ => "\\emph",
    }
}

fn text(p: &mut Parser, c: &Context, args: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Ok(ParseNode::new(p.mode, Kind::Text { body: ordargument(args.into_iter().next().unwrap()), font: Some(static_name(&c.func_name)) }))
}

/// `makeVerb`: spaces become U+2423 (`\verb*`) or no-break spaces.
pub fn html_verb(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Verb { body, star } = &group.kind else { unreachable!() };
    let text = body.replace(' ', if *star { "\u{2423}" } else { "\u{a0}" });
    let new_options = options.having_style(options.style.text());
    let mut chars: Vec<DomNode> = text
        .encode_utf16()
        .map(|u| {
            let c = String::from_utf16_lossy(&[u]);
            let c = if c == "~" { "\\textasciitilde".to_owned() } else { c };
            DomNode::Symbol(make_symbol(&c, "Typewriter-Regular", group.mode, Some(&new_options), vec!["mord", "texttt"]))
        })
        .collect();
    try_combine_chars(&mut chars);
    let mut classes = vec!["mord", "text"];
    classes.extend(new_options.sizing_classes(options));
    Ok(DomNode::Span(make_span(classes, chars, Some(&new_options), None)))
}

fn verb(_: &mut Parser, _: &Context, _: Vec<ParseNode>, _: Vec<Option<ParseNode>>) -> Result<ParseNode> {
    Err(ParseError::new("\\verb ended by end of line instead of matching delimiter"))
}

pub fn define(r: &mut Registry) {
    r.def(
        &["\\text", "\\textrm", "\\textsf", "\\texttt", "\\textnormal", "\\textbf", "\\textmd", "\\textit", "\\textup", "\\emph"],
        FunctionSpec::new(1, text).args(&[ArgType::Text]).in_argument().in_text(),
    );
    r.def(&["\\verb"], FunctionSpec::new(0, verb).in_text());
}
