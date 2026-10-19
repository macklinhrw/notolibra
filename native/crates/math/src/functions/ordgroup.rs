//! `functions/ordgroup.ts`.

use crate::build_common::{make_fragment, make_span};
use crate::build_html::{RealGroup, build_expression};
use crate::dom::DomNode;
use crate::error::Result;
use crate::options::Options;
use crate::parse_node::{Kind, ParseNode};

pub fn html(group: &ParseNode, options: &Options) -> Result<DomNode> {
    let Kind::OrdGroup { body, semisimple } = &group.kind else { unreachable!() };
    if *semisimple {
        return Ok(DomNode::Fragment(make_fragment(build_expression(body, options, RealGroup::No, (None, None))?)));
    }
    Ok(DomNode::Span(make_span(vec!["mord"], build_expression(body, options, RealGroup::Yes, (None, None))?, Some(options), None)))
}
