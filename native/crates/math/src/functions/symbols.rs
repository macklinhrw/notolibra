//! `functions/symbolsOp.ts` and `functions/symbolsSpacing.ts`: atoms and spaces.

use crate::build_common::{make_ord, make_span, mathsym};
use crate::dom::DomNode;
use crate::error::{ParseError, Result};
use crate::options::Options;
use crate::parse_node::{Kind, Mode, ParseNode};
use crate::symbols::Group;

/// The `m<family>` class of an atom.
pub fn atom_class(family: Group) -> &'static str {
    match family {
        Group::Bin => "mbin",
        Group::Close => "mclose",
        Group::Inner => "minner",
        Group::Open => "mopen",
        Group::Punct => "mpunct",
        _ => "mrel",
    }
}

pub fn html_atom(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Atom { family, text } = &group.kind else { unreachable!() };
    Ok(DomNode::Symbol(mathsym(text, group.mode, options, vec![atom_class(*family)])))
}

pub fn html_spacing(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::Spacing { text } = &group.kind else { unreachable!() };
    // `regularSpace`: spaces made of a real space character.
    let regular = match text.as_str() {
        " " | "\\ " | "\\space" => Some(""),
        "~" | "\\nobreakspace" => Some("nobreak"),
        _ => None,
    };
    if let Some(class) = regular {
        if group.mode == Mode::Text {
            let mut ord = make_ord(text, group.mode, false, options)?;
            if let Some(classes) = ord.classes_mut() {
                classes.push(class);
            }
            Ok(ord)
        } else {
            Ok(DomNode::Span(make_span(
                vec!["mspace", class],
                vec![DomNode::Symbol(mathsym(text, group.mode, options, vec![]))],
                Some(options),
                None,
            )))
        }
    } else if text == "\\nobreak" || text == "\\allowbreak" {
        let class = if text == "\\nobreak" { "nobreak" } else { "allowbreak" };
        Ok(DomNode::Span(make_span(vec!["mspace", class], vec![], Some(options), None)))
    } else {
        Err(ParseError::new(format!("Unknown type of space \"{text}\"")))
    }
}
