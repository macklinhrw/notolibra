//! `buildHTML.ts`: the parse tree to the HTML box tree.

use crate::build_common::{make_glue, make_span};
use crate::dom::{DomNode, Prop, Span};
use crate::error::Result;
use crate::functions as f;
use crate::options::Options;
use crate::parse_node::{Kind, ParseNode, StyleStr};
use crate::style::Style;
use crate::units::Measurement;

/// `binLeftCanceller` / `binRightCanceller` (TeXbook rules 5 and 6).
fn bin_left_canceller(class: &str) -> bool {
    matches!(class, "leftmost" | "mbin" | "mopen" | "mrel" | "mop" | "mpunct")
}
fn bin_right_canceller(class: &str) -> bool {
    matches!(class, "rightmost" | "mrel" | "mclose" | "mpunct")
}

pub fn style_of(style: StyleStr) -> Style {
    match style {
        StyleStr::Display => Style::DISPLAY,
        StyleStr::Text => Style::TEXT,
        StyleStr::Script => Style::SCRIPT,
        StyleStr::Scriptscript => Style::SCRIPTSCRIPT,
    }
}

/// `DomEnum` membership: the math classes.
fn dom_type(class: &str) -> Option<&'static str> {
    Some(match class {
        "mord" => "mord",
        "mop" => "mop",
        "mbin" => "mbin",
        "mrel" => "mrel",
        "mopen" => "mopen",
        "mclose" => "mclose",
        "mpunct" => "mpunct",
        "minner" => "minner",
        _ => return None,
    })
}

/// `checkPartialGroup`: fragments, anchors and `enclosing` spans don't
/// affect spacing; their children take part directly.
fn is_partial_group(node: &DomNode) -> bool {
    match node {
        DomNode::Fragment(_) => true,
        DomNode::Span(s) => s.href.is_some() || s.has_class("enclosing"),
        _ => false,
    }
}

/// `getOutermostNode`.
fn outermost(node: &DomNode, right: bool) -> &DomNode {
    if is_partial_group(node)
        && let Some(children) = node.html_children()
        && !children.is_empty()
    {
        return outermost(if right { children.last().unwrap() } else { &children[0] }, right);
    }
    node
}

/// `getTypeOfDomTree`; `side` is `Some(true)` for right, `Some(false)` for left.
pub fn get_type_of_dom_tree(node: &DomNode, side: Option<bool>) -> Option<&'static str> {
    let node = match side {
        Some(right) => outermost(node, right),
        None => node,
    };
    node.classes().first().and_then(|c| dom_type(c))
}

fn node_at<'a>(root: &'a mut [DomNode], path: &[usize]) -> &'a mut DomNode {
    let mut node = &mut root[path[0]];
    for &i in &path[1..] {
        node = &mut node.html_children_mut().unwrap()[i];
    }
    node
}

/// One leaf of `traverseNonSpaceNodes`'s walk.
struct Leaf {
    path: Vec<usize>,
    space: bool,
    newline: bool,
}

fn collect_leaves(nodes: &[DomNode], prefix: &mut Vec<usize>, out: &mut Vec<Leaf>) {
    for (i, node) in nodes.iter().enumerate() {
        prefix.push(i);
        if is_partial_group(node) {
            collect_leaves(node.html_children().unwrap(), prefix, out);
        } else {
            out.push(Leaf { path: prefix.clone(), space: node.has_class("mspace"), newline: node.has_class("katex-newline") });
        }
        prefix.pop();
    }
}

/// `buildExpression`: builds `expression`, flattening fragments, then
/// cancels binary atoms and inserts inter-atom glue when `is_real_group`.
/// `surrounding` names the classes of the atoms beside the group.
pub fn build_expression(
    expression: &[ParseNode],
    options: &Options,
    is_real_group: RealGroup,
    surrounding: (Option<&'static str>, Option<&'static str>),
) -> Result<Vec<DomNode>> {
    let mut groups = Vec::new();
    for node in expression {
        match build_group(node, options, None)? {
            DomNode::Fragment(frag) => groups.extend(frag.children),
            other => groups.push(other),
        }
    }
    crate::build_common::try_combine_chars(&mut groups);
    if is_real_group == RealGroup::No {
        return Ok(groups);
    }

    let mut glue_options = options.clone();
    if expression.len() == 1 {
        match &expression[0].kind {
            Kind::Sizing { size, .. } => glue_options = options.having_size(*size),
            Kind::Styling { style, .. } => glue_options = options.having_style(style_of(*style)),
            _ => {}
        }
    }
    let dummy_prev = make_span(vec![surrounding.0.unwrap_or("leftmost")], vec![], Some(options), None);
    let dummy_next = make_span(vec![surrounding.1.unwrap_or("rightmost")], vec![], Some(options), None);
    let is_root = is_real_group == RealGroup::Root;

    let mut leaves = Vec::new();
    collect_leaves(&groups, &mut Vec::new(), &mut leaves);
    let next_class = dummy_next.classes[0];

    // Bin cancellation. `prev` is a leaf path, or a dummy's class.
    enum Prev {
        Dummy,
        At(usize),
    }
    let class_of = |groups: &mut Vec<DomNode>, leaves: &[Leaf], p: &Prev, dummy: &str| -> String {
        match p {
            Prev::Dummy => dummy.to_owned(),
            Prev::At(i) => node_at(groups, &leaves[*i].path).classes().first().copied().unwrap_or("").to_owned(),
        }
    };
    {
        let mut prev = Prev::Dummy;
        let mut prev_dummy_class = dummy_prev.classes[0].to_owned();
        for i in 0..=leaves.len() {
            let at_end = i == leaves.len();
            if !at_end && leaves[i].space {
                if is_root && leaves[i].newline {
                    prev = Prev::Dummy;
                    prev_dummy_class = "leftmost".into();
                }
                continue;
            }
            let prev_type = class_of(&mut groups, &leaves, &prev, &prev_dummy_class);
            let ty = if at_end {
                next_class.to_owned()
            } else {
                node_at(&mut groups, &leaves[i].path).classes().first().copied().unwrap_or("").to_owned()
            };
            if prev_type == "mbin" && bin_right_canceller(&ty) {
                match prev {
                    Prev::At(j) => node_at(&mut groups, &leaves[j].path).classes_mut().unwrap()[0] = "mord",
                    Prev::Dummy => prev_dummy_class = "mord".into(),
                }
            } else if ty == "mbin" && bin_left_canceller(&prev_type) && !at_end {
                node_at(&mut groups, &leaves[i].path).classes_mut().unwrap()[0] = "mord";
            }
            if !at_end {
                prev = Prev::At(i);
            }
        }
    }

    // Spacing: glue goes after the last leaf visited (space or not), or at
    // the front of the current leaf's array before any.
    enum Insert {
        After(Vec<usize>),
        Front(Vec<usize>),
    }
    let mut inserts: Vec<(Insert, DomNode)> = Vec::new();
    {
        let mut prev: Option<usize> = None; // None: the dummy (or a newline's leftmost).
        let mut prev_dummy: DomNode = DomNode::Span(dummy_prev.clone());
        let mut last_leaf: Option<usize> = None;
        for i in 0..=leaves.len() {
            let at_end = i == leaves.len();
            if !at_end && leaves[i].space {
                if is_root && leaves[i].newline {
                    prev = None;
                    prev_dummy = DomNode::Span(make_span(vec!["leftmost"], vec![], None, None));
                }
                last_leaf = Some(i);
                continue;
            }
            let prev_type = match prev {
                Some(j) => get_type_of_dom_tree(node_at(&mut groups, &leaves[j].path), None),
                None => get_type_of_dom_tree(&prev_dummy, None),
            };
            let (ty, tight) = if at_end {
                (get_type_of_dom_tree(&DomNode::Span(dummy_next.clone()), None), dummy_next.has_class("mtight"))
            } else {
                let node = node_at(&mut groups, &leaves[i].path);
                (get_type_of_dom_tree(node, None), node.has_class("mtight"))
            };
            if let (Some(p), Some(t)) = (prev_type, ty)
                && let Some(mu) = crate::spacing::spacing(p, t, tight)
            {
                let glue = DomNode::Span(make_glue(&Measurement::new(mu, "mu"), &glue_options)?);
                let at = match last_leaf {
                    Some(j) => Insert::After(leaves[j].path.clone()),
                    None if at_end => Insert::Front(vec![]),
                    None => {
                        let mut parent = leaves[i].path.clone();
                        parent.pop();
                        Insert::Front(parent)
                    }
                };
                inserts.push((at, glue));
            }
            if !at_end {
                prev = Some(i);
                last_leaf = Some(i);
            }
        }
    }
    for (at, glue) in inserts.into_iter().rev() {
        let (parent, index) = match at {
            Insert::After(mut path) => {
                let idx = path.pop().unwrap() + 1;
                (path, idx)
            }
            Insert::Front(parent) => (parent, 0),
        };
        if parent.is_empty() {
            groups.insert(index, glue);
        } else {
            node_at(&mut groups, &parent).html_children_mut().unwrap().insert(index, glue);
        }
    }
    Ok(groups)
}

/// `isRealGroup`: `false`, `true` or `"root"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RealGroup {
    No,
    Yes,
    Root,
}

/// `makeNullDelimiter`.
pub fn make_null_delimiter(options: &Options, classes: Vec<&'static str>) -> Span {
    let mut classes = classes;
    classes.push("nulldelimiter");
    classes.extend(options.base_sizing_classes());
    make_span(classes, vec![], None, None)
}

/// `buildGroup`: builds one node, wrapping it in sizing classes when its size
/// differs from `base_options`'.
pub fn build_group(group: &ParseNode, options: &Options, base_options: Option<&Options>) -> Result<DomNode> {
    let mut node = build_node(group, options)?;
    if let Some(base) = base_options
        && options.size != base.size
    {
        let mut span = make_span(options.sizing_classes(base), vec![node], Some(options), None);
        let multiplier = options.size_multiplier / base.size_multiplier;
        span.height *= multiplier;
        span.depth *= multiplier;
        node = DomNode::Span(span);
    }
    Ok(node)
}

/// `buildGroup` for an optional group (`makeSpan()` when absent).
pub fn build_optional_group(group: Option<&ParseNode>, options: &Options, base: Option<&Options>) -> Result<DomNode> {
    match group {
        Some(g) => build_group(g, options, base),
        None => Ok(DomNode::Span(make_span(vec![], vec![], None, None))),
    }
}

/// The `_htmlGroupBuilders` dispatch.
fn build_node(group: &ParseNode, options: &Options) -> Result<DomNode> {
    use crate::error::ParseError;
    match &group.kind {
        Kind::MathOrd { text } => crate::build_common::make_ord(text, group.mode, true, options),
        Kind::TextOrd { text } => crate::build_common::make_ord(text, group.mode, false, options),
        Kind::Atom { .. } => f::symbols::html_atom(group, options),
        Kind::Spacing { .. } => f::symbols::html_spacing(group, options),
        Kind::OrdGroup { .. } => f::ordgroup::html(group, options),
        Kind::SupSub { .. } => f::supsub::html(group, options),
        Kind::Genfrac(_) => f::genfrac::html(group, options),
        Kind::Op(_) => f::op::html(group, options),
        Kind::OperatorName { .. } => f::op::html_operatorname(group, options),
        Kind::Accent { .. } => f::accent::html(group, options),
        Kind::AccentUnder { .. } => f::accent::html_under(group, options),
        Kind::XArrow { .. } => f::arrow::html(group, options),
        Kind::Color { .. } => f::color::html(group, options),
        Kind::Cr { .. } => f::misc::html_cr(group, options),
        Kind::DelimSizing { .. } => f::delimsizing::html(group, options),
        Kind::LeftRight { .. } => f::delimsizing::html_leftright(group, options),
        Kind::Middle { .. } => f::delimsizing::html_middle(group, options),
        Kind::Enclose { .. } => f::enclose::html(group, options),
        Kind::Font { .. } => f::font::html(group, options),
        Kind::Hbox { .. } => f::misc::html_hbox(group, options),
        Kind::HorizBrace { .. } => f::horiz_brace::html(group, options),
        Kind::Href { .. } => f::misc::html_href(group, options),
        Kind::HtmlMathml { .. } => f::misc::html_htmlmathml(group, options),
        Kind::Kern { .. } => f::misc::html_kern(group, options),
        Kind::Lap { .. } => f::misc::html_lap(group, options),
        Kind::MathChoice { .. } => f::misc::html_mathchoice(group, options),
        Kind::MClass { .. } => f::misc::html_mclass(group, options),
        Kind::Overline { .. } => f::misc::html_overline(group, options),
        Kind::Underline { .. } => f::misc::html_underline(group, options),
        Kind::Phantom { .. } => f::misc::html_phantom(group, options),
        Kind::VPhantom { .. } => f::misc::html_vphantom(group, options),
        Kind::Pmb { .. } => f::misc::html_pmb(group, options),
        Kind::RaiseBox { .. } => f::misc::html_raisebox(group, options),
        Kind::ReflectBox { .. } => f::misc::html_reflectbox(group, options),
        Kind::Rule { .. } => f::misc::html_rule(group, options),
        Kind::Sizing { .. } => f::misc::html_sizing(group, options),
        Kind::Styling { .. } => f::misc::html_styling(group, options),
        Kind::Smash { .. } => f::misc::html_smash(group, options),
        Kind::Sqrt { .. } => f::sqrt::html(group, options),
        Kind::Text { .. } => f::text::html(group, options),
        Kind::Verb { .. } => f::text::html_verb(group, options),
        Kind::VCenter { .. } => f::misc::html_vcenter(group, options),
        Kind::Array(_) => crate::environments::array::html(group, options),
        Kind::CdLabel { .. } => crate::environments::cd::html_label(group, options),
        Kind::CdLabelParent { .. } => crate::environments::cd::html_label_parent(group, options),
        _ => Err(ParseError::new(format!("Got group of unknown type: '{}'", group.type_name()))),
    }
}

/// `buildHTMLUnbreakable`: a `katex-base` with a strut fixing its extent.
fn build_html_unbreakable(children: Vec<DomNode>, options: &Options) -> Span {
    let mut body = make_span(vec!["katex-base"], children, Some(options), None);
    let mut strut = make_span(vec!["katex-strut"], vec![], None, None);
    strut.style.set_em(Prop::Height, body.height + body.depth);
    if body.depth != 0.0 {
        strut.style.set_em(Prop::VerticalAlign, -body.depth);
    }
    body.children.insert(0, DomNode::Span(strut));
    body
}

/// `buildHTML`: the `katex-html` span, split into unbreakable bases.
pub fn build_html(tree: Vec<ParseNode>, options: &Options) -> Result<Span> {
    let (tree, tag) = match tree.as_slice() {
        [ParseNode { kind: Kind::Tag { .. }, .. }] => {
            let Kind::Tag { body, tag } = tree.into_iter().next().unwrap().kind else { unreachable!() };
            (body, Some(tag))
        }
        _ => (tree, None),
    };
    let mut expression = build_expression(&tree, options, RealGroup::Root, (None, None))?;
    let eqn_num = if expression.len() == 2 && expression[1].has_class("katex-tag") { expression.pop() } else { None };

    let mut children = Vec::new();
    let mut parts = Vec::new();
    let mut i = 0;
    let n = expression.len();
    let mut iter = expression.into_iter().peekable();
    while let Some(node) = iter.next() {
        let breakable = node.has_class("mbin") || node.has_class("mrel") || node.has_class("allowbreak");
        let newline = node.has_class("katex-newline");
        if breakable {
            parts.push(node);
            let mut nobreak = false;
            while i < n - 1 && iter.peek().is_some_and(|next| next.has_class("mspace") && !next.has_class("katex-newline")) {
                i += 1;
                let next = iter.next().unwrap();
                if next.has_class("nobreak") {
                    nobreak = true;
                }
                parts.push(next);
            }
            if !nobreak {
                children.push(DomNode::Span(build_html_unbreakable(std::mem::take(&mut parts), options)));
            }
        } else if newline {
            if !parts.is_empty() {
                children.push(DomNode::Span(build_html_unbreakable(std::mem::take(&mut parts), options)));
            }
            children.push(node);
        } else {
            parts.push(node);
        }
        i += 1;
    }
    if !parts.is_empty() {
        children.push(DomNode::Span(build_html_unbreakable(parts, options)));
    }

    let mut has_tag = false;
    if let Some(tag) = tag {
        let mut tag_child = build_html_unbreakable(build_expression(&tag, options, RealGroup::Yes, (None, None))?, options);
        tag_child.classes = vec!["katex-tag"];
        children.push(DomNode::Span(tag_child));
        has_tag = true;
    } else if let Some(eqn) = eqn_num {
        children.push(eqn);
    }

    let mut html = make_span(vec!["katex-html"], children, None, None);
    html.set_attribute("aria-hidden", "true");
    if has_tag {
        let (h, d) = (html.height, html.depth);
        let tag_child = html.children.last_mut().unwrap().as_span_mut().unwrap();
        let strut = tag_child.children[0].as_span_mut().unwrap();
        strut.style.set_em(Prop::Height, h + d);
        if d != 0.0 {
            strut.style.set_em(Prop::VerticalAlign, -d);
        }
    }
    Ok(html)
}
