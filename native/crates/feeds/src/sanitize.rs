//! Article HTML is other people's markup: `sanitizeArticle` in
//! `src/feeds/article.ts` passes it through DOMPurify 3.4.15 with these
//! rules, ported here as they decide what the saved note and the reader
//! show:
//!
//! - **Elements:** DOMPurify's allow-lists (HTML, SVG, SVG filters,
//!   MathML), minus the article's forbidden tags (style, script, frames,
//!   objects, forms and their controls, link, meta, base, svg, math, video,
//!   audio, source, track, noscript). A disallowed element is removed with
//!   its content when DOMPurify's `FORBID_CONTENTS` names it, and otherwise
//!   replaced by its children.
//! - **Attributes:** styles, classes, ids, sizes and presentational
//!   attributes go (`FORBID_ATTR`); URLs must match the allowed-URI pattern,
//!   then `href`, `src` and `poster` are made absolute against the article's
//!   address, keeping only http, https and mailto.
//!
//! Nothing here executes or loads: the result is turned into Markdown
//! (`crate::turndown`) for both the reader and the saved note.

use crate::dom::{Data, Dom, Id};
use regex::Regex;
use std::sync::LazyLock;
use url::Url;

/// DOMPurify `html$1`, `svg$1`, `svgFilters`, `mathMl$1` (lower-cased).
const ALLOWED: &[&str] = &[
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
];

/// article.ts `FORBID_TAGS`.
const FORBIDDEN: &[&str] = &[
    "style", "script", "iframe", "frame", "object", "embed", "form", "input", "button", "textarea", "select", "link", "meta", "base",
    "svg", "math", "video", "audio", "source", "track", "noscript",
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
    "style",
    "svg",
    "template",
    "thead",
    "title",
    "video",
    "xmp",
];

/// article.ts `FORBID_ATTR`.
const FORBID_ATTR: &[&str] = &["style", "class", "id", "width", "height", "align", "bgcolor", "color", "face", "target"];

/// The attributes the Markdown keeps; the others can't change it.
const KEPT_ATTR: &[&str] = &["href", "src", "title", "alt", "start", "poster"];

/// DOMPurify `DEFAULT_URI_SAFE_ATTRIBUTES` among [`KEPT_ATTR`].
const URI_SAFE: &[&str] = &["alt", "title"];

/// DOMPurify `DEFAULT_DATA_URI_TAGS`.
const DATA_URI_TAGS: &[&str] = &["audio", "video", "img", "source", "image", "track"];

static ALLOWED_URI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:https?:|mailto:|[^a-z]|[a-z+.\-]+(?:[^a-z+.:\-]|$))").unwrap());
static UNSAFE_VALUE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)((--!?|\])>)|</(style|script|title|xmp|textarea|noscript|iframe|noembed|noframes)").unwrap());

enum Policy {
    Keep,
    Unwrap,
    Remove,
}

fn policy(name: &str) -> Policy {
    if FORBIDDEN.contains(&name) || !ALLOWED.contains(&name) {
        if FORBID_CONTENTS.contains(&name) { Policy::Remove } else { Policy::Unwrap }
    } else {
        Policy::Keep
    }
}

/// `ATTR_WHITESPACE` removed, for the URI check.
fn without_attr_whitespace(value: &str) -> String {
    value
        .chars()
        .filter(
            |c| !matches!(*c, '\u{0}'..='\u{20}' | '\u{a0}' | '\u{1680}' | '\u{180e}' | '\u{2000}'..='\u{2029}' | '\u{205f}' | '\u{3000}'),
        )
        .collect()
}

/// An attribute's value as DOMPurify and the hook leave it, or `None` when removed.
fn clean_attribute(tag: &str, name: &str, value: &str, base: Option<&Url>) -> Option<String> {
    if FORBID_ATTR.contains(&name) || !KEPT_ATTR.contains(&name) {
        return None;
    }
    let value = crate::js::trim(value);
    if UNSAFE_VALUE.is_match(value) || value.contains("/>") {
        return None;
    }
    if !URI_SAFE.contains(&name) {
        let probe = without_attr_whitespace(value);
        let data = matches!(name, "src" | "href") && value.starts_with("data:") && DATA_URI_TAGS.contains(&tag);
        if !ALLOWED_URI.is_match(&probe) && !data && !value.is_empty() {
            return None;
        }
    }
    if matches!(name, "href" | "src" | "poster") {
        let resolved = match base {
            Some(base) => base.join(value).ok()?,
            None => Url::parse(value).ok()?,
        };
        return matches!(resolved.scheme(), "http" | "https" | "mailto").then(|| resolved.to_string());
    }
    Some(value.to_owned())
}

/// Sanitizes `dom` in place, below its root.
fn sanitize_children(dom: &mut Dom, parent: Id, base: Option<&Url>) {
    let mut child = dom.nodes[parent].first;
    while let Some(id) = child {
        let Some(name) = dom.name(id).map(str::to_owned) else {
            child = dom.nodes[id].next;
            continue;
        };
        match policy(&name) {
            Policy::Remove => {
                let prev = dom.nodes[id].prev;
                dom.remove(id);
                // Text either side may have joined: carry on after what precedes.
                child = match prev {
                    Some(prev) if dom.nodes[prev].parent == Some(parent) => dom.nodes[prev].next,
                    _ => dom.nodes[parent].first,
                };
            }
            Policy::Unwrap => {
                // Its children take its place and are looked at in turn.
                let prev = dom.nodes[id].prev;
                dom.unwrap(id);
                child = match prev {
                    Some(prev) if dom.nodes[prev].parent == Some(parent) => {
                        if dom.is_text(prev) {
                            Some(prev)
                        } else {
                            dom.nodes[prev].next
                        }
                    }
                    _ => dom.nodes[parent].first,
                };
            }
            Policy::Keep => {
                if let Data::Element { attrs, .. } = &mut dom.nodes[id].data {
                    let kept: Vec<(String, String)> = attrs
                        .iter()
                        .filter_map(|(key, value)| clean_attribute(&name, key, value, base).map(|v| (key.clone(), v)))
                        .collect();
                    *attrs = kept;
                }
                sanitize_children(dom, id, base);
                child = dom.nodes[id].next;
            }
        }
    }
}

/// `sanitizeArticle(html, address)` as a DOM: the body of `<remove></remove>`
/// and `html` (DOMPurify's string path), sanitized.
pub fn sanitize(html: &str, address: Option<&str>) -> Dom {
    let mut dom = Dom::parse_body(&format!("<remove></remove>{html}"));
    let base = address.filter(|a| !a.is_empty()).and_then(|a| Url::parse(a).ok());
    sanitize_children(&mut dom, Dom::ROOT, base.as_ref());
    dom
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outline(dom: &Dom, id: Id) -> String {
        dom.children(id)
            .into_iter()
            .map(|c| match &dom.nodes[c].data {
                Data::Text(text) => text.clone(),
                Data::Element { name, attrs, .. } => {
                    let attrs: String = attrs.iter().map(|(k, v)| format!(" {k}=\"{v}\"")).collect();
                    format!("<{name}{attrs}>{}</{name}>", outline(dom, c))
                }
                Data::Root => String::new(),
            })
            .collect()
    }

    #[test]
    fn keeps_inert_content_with_absolute_addresses() {
        let dom = sanitize(
            r#"<p style="x" class="c">First <strong>bold</strong> with <a href="/about" onclick="x()" target="_blank">a link</a>.</p><script>document.title="hacked"</script><img src="/img.png" alt="Pixel" onerror="alert(1)"><p style="position:fixed">Styled</p><a href="javascript:alert(1)">bad</a><img src="data:image/png;base64,AA"><form>Typed <input value="x"><button>Go</button></form><svg><text>vector</text></svg><x-card>custom</x-card>"#,
            Some("http://127.0.0.1:9/posts/1"),
        );
        assert_eq!(
            outline(&dom, Dom::ROOT),
            r#"<p>First <strong>bold</strong> with <a href="http://127.0.0.1:9/about">a link</a>.</p><img src="http://127.0.0.1:9/img.png" alt="Pixel"></img><p>Styled</p><a>bad</a><img></img>Typed Gocustom"#
        );
    }
}
