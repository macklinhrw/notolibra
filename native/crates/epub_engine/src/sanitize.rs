//! Book documents keep only inert content, as `src/epub/security.ts` keeps
//! it: DOMPurify 3.4.15's element allow-lists (HTML, SVG, SVG filters,
//! MathML, plus `link` and `style`), the reader's forbidden tags, and
//! DOMPurify's rule for the rest: a disallowed element is removed and its
//! children kept in its place, unless its content is forbidden too.
//!
//! Matching that pass matters beyond safety: Electron computes every CFI on
//! the sanitized document, so removing or unwrapping the same elements keeps
//! positions and highlights identical in both apps. Blitz runs no scripts at
//! all and fetches only through [`crate::net::BookNet`], so attributes need
//! no rewriting; `src`/`href` outside the book are refused there.

use blitz_dom::node::NodeData;
use blitz_dom::{BaseDocument, NodeId};

/// DOMPurify `html$1`, `svg$1`, `svgFilters`, `mathMl$1` (lower-cased, as
/// its `addToSet` stores them), with security.ts's `ADD_TAGS`.
const ALLOWED: &[&str] = &[
    // html$1
    "a",
    "abbr",
    "acronym",
    "address",
    "area",
    "article",
    "aside",
    "audio",
    "b",
    "bdi",
    "bdo",
    "big",
    "blink",
    "blockquote",
    "body",
    "br",
    "button",
    "canvas",
    "caption",
    "center",
    "cite",
    "code",
    "col",
    "colgroup",
    "content",
    "data",
    "datalist",
    "dd",
    "decorator",
    "del",
    "details",
    "dfn",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "element",
    "em",
    "fieldset",
    "figcaption",
    "figure",
    "font",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hgroup",
    "hr",
    "html",
    "i",
    "img",
    "input",
    "ins",
    "kbd",
    "label",
    "legend",
    "li",
    "main",
    "map",
    "mark",
    "marquee",
    "menu",
    "menuitem",
    "meter",
    "nav",
    "nobr",
    "ol",
    "optgroup",
    "option",
    "output",
    "p",
    "picture",
    "pre",
    "progress",
    "q",
    "rp",
    "rt",
    "ruby",
    "s",
    "samp",
    "search",
    "section",
    "select",
    "shadow",
    "slot",
    "small",
    "source",
    "spacer",
    "span",
    "strike",
    "strong",
    "style",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "template",
    "textarea",
    "tfoot",
    "th",
    "thead",
    "time",
    "tr",
    "track",
    "tt",
    "u",
    "ul",
    "var",
    "video",
    "wbr",
    // svg$1
    "svg",
    "altglyph",
    "altglyphdef",
    "altglyphitem",
    "animatecolor",
    "animatemotion",
    "animatetransform",
    "circle",
    "clippath",
    "defs",
    "desc",
    "ellipse",
    "enterkeyhint",
    "exportparts",
    "filter",
    "g",
    "glyph",
    "glyphref",
    "hkern",
    "image",
    "inputmode",
    "line",
    "lineargradient",
    "marker",
    "mask",
    "metadata",
    "mpath",
    "part",
    "path",
    "pattern",
    "polygon",
    "polyline",
    "radialgradient",
    "rect",
    "stop",
    "switch",
    "symbol",
    "text",
    "textpath",
    "title",
    "tref",
    "tspan",
    "view",
    "vkern",
    // svgFilters
    "feblend",
    "fecolormatrix",
    "fecomponenttransfer",
    "fecomposite",
    "feconvolvematrix",
    "fediffuselighting",
    "fedisplacementmap",
    "fedistantlight",
    "fedropshadow",
    "feflood",
    "fefunca",
    "fefuncb",
    "fefuncg",
    "fefuncr",
    "fegaussianblur",
    "feimage",
    "femerge",
    "femergenode",
    "femorphology",
    "feoffset",
    "fepointlight",
    "fespecularlighting",
    "fespotlight",
    "fetile",
    "feturbulence",
    // mathMl$1
    "math",
    "menclose",
    "merror",
    "mfenced",
    "mfrac",
    "mglyph",
    "mi",
    "mlabeledtr",
    "mmultiscripts",
    "mn",
    "mo",
    "mover",
    "mpadded",
    "mphantom",
    "mroot",
    "mrow",
    "ms",
    "mspace",
    "msqrt",
    "mstyle",
    "msub",
    "msup",
    "msubsup",
    "mtable",
    "mtd",
    "mtext",
    "mtr",
    "munder",
    "munderover",
    "mprescripts",
    // ADD_TAGS
    "link",
];

/// security.ts `FORBID_TAGS`.
const FORBIDDEN: &[&str] = &[
    "script",
    "iframe",
    "object",
    "embed",
    "form",
    "input",
    "button",
    "textarea",
    "select",
    "base",
    "meta",
    "audio",
    "video",
    "foreignobject",
];

/// DOMPurify `DEFAULT_FORBID_CONTENTS`: removed with their content.
const FORBID_CONTENTS: &[&str] = &[
    "annotation-xml",
    "audio",
    "colgroup",
    "desc",
    "foreignobject",
    "head",
    "iframe",
    "math",
    "mi",
    "mn",
    "mo",
    "ms",
    "mtext",
    "noembed",
    "noframes",
    "noscript",
    "plaintext",
    "script",
    "selectedcontent",
    "style",
    "svg",
    "template",
    "thead",
    "title",
    "video",
    "xmp",
];

fn tag_policy(name: &str) -> Policy {
    let name = name.to_ascii_lowercase();
    if FORBIDDEN.contains(&name.as_str()) || !ALLOWED.contains(&name.as_str()) {
        if FORBID_CONTENTS.contains(&name.as_str()) { Policy::Remove } else { Policy::Unwrap }
    } else {
        Policy::Keep
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Policy {
    Keep,
    Unwrap,
    Remove,
}

/// Removes or unwraps every element the reader doesn't allow, and comments
/// and processing instructions (which CFIs ignore anyway). Returns how many
/// elements were taken out.
pub fn sanitize(doc: &mut BaseDocument) -> usize {
    let mut actions: Vec<(NodeId, Policy)> = Vec::new();
    let root = doc.root_node().id;
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        let node = &doc.tree()[id];
        let policy = match &node.data {
            NodeData::Element(element) => tag_policy(&element.name.local),
            NodeData::Comment { .. } => Policy::Remove,
            _ => Policy::Keep,
        };
        if policy != Policy::Keep {
            actions.push((id, policy));
        }
        // An element removed with its content needs no visit inside.
        if policy != Policy::Remove {
            stack.extend(node.children.iter().rev().copied());
        }
    }
    let removed = actions.len();
    let mut mutator = doc.mutate();
    // Innermost first, so an unwrapped element's children are final when
    // they move up.
    for (id, policy) in actions.into_iter().rev() {
        match policy {
            Policy::Remove => {
                mutator.remove_and_drop_node(id);
            }
            Policy::Unwrap => {
                let children = mutator.child_ids(id);
                if !children.is_empty() {
                    mutator.insert_nodes_before(id, &children);
                }
                mutator.remove_and_drop_node(id);
            }
            Policy::Keep => {}
        }
    }
    drop(mutator);
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_matches_dompurify_with_the_reader_config() {
        assert_eq!(tag_policy("p"), Policy::Keep);
        assert_eq!(tag_policy("svg"), Policy::Keep);
        assert_eq!(tag_policy("linearGradient"), Policy::Keep);
        assert_eq!(tag_policy("link"), Policy::Keep);
        assert_eq!(tag_policy("style"), Policy::Keep);
        assert_eq!(tag_policy("script"), Policy::Remove);
        assert_eq!(tag_policy("iframe"), Policy::Remove);
        assert_eq!(tag_policy("video"), Policy::Remove);
        assert_eq!(tag_policy("form"), Policy::Unwrap);
        assert_eq!(tag_policy("button"), Policy::Unwrap);
        assert_eq!(tag_policy("object"), Policy::Unwrap);
        assert_eq!(tag_policy("epub:switch"), Policy::Unwrap);
        assert_eq!(tag_policy("noscript"), Policy::Remove);
    }
}
