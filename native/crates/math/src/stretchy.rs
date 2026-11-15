//! `stretchy.ts`: wide accents, extensible arrows, braces and enclosures as
//! SVG images that stretch to their content.

use crate::build_common::{make_span, make_svg_span};
use crate::dom::{DomNode, Prop, Span, SvgChild, SvgNode};
use crate::error::{ParseError, Result};
use crate::options::Options;
use crate::parse_node::{Kind, ParseNode};
use crate::units::{em_string, js_number};

/// `katexImagesData`: path names, minimum width (em), viewBox height, and the
/// alignment for single-path images.
fn images_data(label: &str) -> Option<(&'static [&'static str], f64, f64, &'static str)> {
    Some(match label {
        "overrightarrow" => (&["rightarrow"], 0.888, 522.0, "xMaxYMin"),
        "overleftarrow" => (&["leftarrow"], 0.888, 522.0, "xMinYMin"),
        "underrightarrow" => (&["rightarrow"], 0.888, 522.0, "xMaxYMin"),
        "underleftarrow" => (&["leftarrow"], 0.888, 522.0, "xMinYMin"),
        "xrightarrow" => (&["rightarrow"], 1.469, 522.0, "xMaxYMin"),
        "\\cdrightarrow" => (&["rightarrow"], 3.0, 522.0, "xMaxYMin"),
        "xleftarrow" => (&["leftarrow"], 1.469, 522.0, "xMinYMin"),
        "\\cdleftarrow" => (&["leftarrow"], 3.0, 522.0, "xMinYMin"),
        "Overrightarrow" => (&["doublerightarrow"], 0.888, 560.0, "xMaxYMin"),
        "xRightarrow" => (&["doublerightarrow"], 1.526, 560.0, "xMaxYMin"),
        "xLeftarrow" => (&["doubleleftarrow"], 1.526, 560.0, "xMinYMin"),
        "overleftharpoon" => (&["leftharpoon"], 0.888, 522.0, "xMinYMin"),
        "xleftharpoonup" => (&["leftharpoon"], 0.888, 522.0, "xMinYMin"),
        "xleftharpoondown" => (&["leftharpoondown"], 0.888, 522.0, "xMinYMin"),
        "overrightharpoon" => (&["rightharpoon"], 0.888, 522.0, "xMaxYMin"),
        "xrightharpoonup" => (&["rightharpoon"], 0.888, 522.0, "xMaxYMin"),
        "xrightharpoondown" => (&["rightharpoondown"], 0.888, 522.0, "xMaxYMin"),
        "xlongequal" => (&["longequal"], 0.888, 334.0, "xMinYMin"),
        "\\cdlongequal" => (&["longequal"], 3.0, 334.0, "xMinYMin"),
        "xtwoheadleftarrow" => (&["twoheadleftarrow"], 0.888, 334.0, "xMinYMin"),
        "xtwoheadrightarrow" => (&["twoheadrightarrow"], 0.888, 334.0, "xMaxYMin"),
        "overleftrightarrow" => (&["leftarrow", "rightarrow"], 0.888, 522.0, ""),
        "overbrace" => (&["leftbrace", "midbrace", "rightbrace"], 1.6, 548.0, ""),
        "underbrace" => (&["leftbraceunder", "midbraceunder", "rightbraceunder"], 1.6, 548.0, ""),
        "underleftrightarrow" => (&["leftarrow", "rightarrow"], 0.888, 522.0, ""),
        "xleftrightarrow" => (&["leftarrow", "rightarrow"], 1.75, 522.0, ""),
        "xLeftrightarrow" => (&["doubleleftarrow", "doublerightarrow"], 1.75, 560.0, ""),
        "xrightleftharpoons" => (&["leftharpoondownplus", "rightharpoonplus"], 1.75, 716.0, ""),
        "xleftrightharpoons" => (&["leftharpoonplus", "rightharpoondownplus"], 1.75, 716.0, ""),
        "xhookleftarrow" => (&["leftarrow", "righthook"], 1.08, 522.0, ""),
        "xhookrightarrow" => (&["lefthook", "rightarrow"], 1.08, 522.0, ""),
        "overlinesegment" => (&["leftlinesegment", "rightlinesegment"], 0.888, 522.0, ""),
        "underlinesegment" => (&["leftlinesegment", "rightlinesegment"], 0.888, 522.0, ""),
        "overbracket" => (&["leftbracketover", "rightbracketover"], 1.6, 440.0, ""),
        "underbracket" => (&["leftbracketunder", "rightbracketunder"], 1.6, 410.0, ""),
        "overgroup" => (&["leftgroup", "rightgroup"], 0.888, 342.0, ""),
        "undergroup" => (&["leftgroupunder", "rightgroupunder"], 0.888, 342.0, ""),
        "xmapsto" => (&["leftmapsto", "rightarrow"], 1.5, 522.0, ""),
        "xtofrom" => (&["leftToFrom", "rightToFrom"], 1.75, 528.0, ""),
        "xrightleftarrows" => (&["baraboveleftarrow", "rightarrowabovebar"], 1.75, 901.0, ""),
        "xrightequilibrium" => (&["baraboveshortleftharpoon", "rightharpoonaboveshortbar"], 1.75, 716.0, ""),
        "xleftequilibrium" => (&["shortbaraboveleftharpoon", "shortrightharpoonabovebar"], 1.75, 716.0, ""),
        _ => return None,
    })
}

/// `stretchySvg`.
pub fn stretchy_svg(group: &ParseNode, options: &Options) -> Result<Span> {
    let (label, base) = match &group.kind {
        Kind::Accent { label, base, .. } | Kind::AccentUnder { label, base } | Kind::HorizBrace { label, base, .. } => {
            (label.as_str(), Some(base))
        }
        Kind::XArrow { label, .. } => (label.as_str(), None),
        _ => return Err(ParseError::internal("stretchySvg: unexpected group")),
    };
    let label = &label[1..];
    let (mut span, min_width, height) = if matches!(label, "widehat" | "widecheck" | "widetilde" | "utilde")
        && let Some(base) = base
    {
        let num_chars = match &base.kind {
            Kind::OrdGroup { body, .. } => body.len(),
            _ => 1,
        };
        let hat = label == "widehat" || label == "widecheck";
        let (view_box_width, view_box_height, height, path_name): (f64, f64, f64, &'static str) = if num_chars > 5 {
            if hat {
                (2364.0, 420.0, 0.42, if label == "widehat" { "widehat4" } else { "widecheck4" })
            } else {
                (2340.0, 312.0, 0.34, "tilde4")
            }
        } else {
            let img_index = [1, 1, 2, 2, 3, 3][num_chars];
            if hat {
                let names = if label == "widehat" {
                    ["", "widehat1", "widehat2", "widehat3"]
                } else {
                    ["", "widecheck1", "widecheck2", "widecheck3"]
                };
                (
                    [0.0, 1062.0, 2364.0, 2364.0, 2364.0][img_index],
                    [0.0, 239.0, 300.0, 360.0, 420.0][img_index],
                    [0.0, 0.24, 0.3, 0.3, 0.36, 0.42][img_index],
                    names[img_index],
                )
            } else {
                (
                    [0.0, 600.0, 1033.0, 2339.0, 2340.0][img_index],
                    [0.0, 260.0, 286.0, 306.0, 312.0][img_index],
                    [0.0, 0.26, 0.286, 0.3, 0.306, 0.34][img_index],
                    ["", "tilde1", "tilde2", "tilde3"][img_index],
                )
            }
        };
        let svg = SvgNode {
            children: vec![SvgChild::Path { name: path_name, alternate: None }],
            attributes: vec![
                ("width", "100%".into()),
                ("height", em_string(height)),
                ("viewBox", format!("0 0 {} {}", js_number(view_box_width), js_number(view_box_height))),
                ("preserveAspectRatio", "none".into()),
            ],
        };
        (make_svg_span(vec![], svg, Some(options)), 0.0, height)
    } else {
        let Some((paths, min_width, view_box_height, align)) = images_data(label) else {
            return Err(ParseError::internal(format!("No SVG data for \"{label}\".")));
        };
        let height = view_box_height / 1000.0;
        let (width_classes, aligns): (&[&'static str], [&str; 3]) = match paths.len() {
            1 => (&["hide-tail"], [align, "", ""]),
            2 => (&["halfarrow-left", "halfarrow-right"], ["xMinYMin", "xMaxYMin", ""]),
            _ => (&["brace-left", "brace-center", "brace-right"], ["xMinYMin", "xMidYMin", "xMaxYMin"]),
        };
        let mut spans = Vec::new();
        let mut single = None;
        for (i, path) in paths.iter().enumerate() {
            let svg = SvgNode {
                children: vec![SvgChild::Path { name: path, alternate: None }],
                attributes: vec![
                    ("width", "400em".into()),
                    ("height", em_string(height)),
                    ("viewBox", format!("0 0 400000 {}", js_number(view_box_height))),
                    ("preserveAspectRatio", format!("{} slice", aligns[i])),
                ],
            };
            let mut span = make_svg_span(vec![width_classes[i]], svg, Some(options));
            if paths.len() == 1 {
                single = Some(span);
                break;
            }
            span.style.set_em(Prop::Height, height);
            spans.push(DomNode::Span(span));
        }
        let span = match single {
            Some(s) => s,
            None => make_span(vec!["katex-stretchy"], spans, Some(options), None),
        };
        (span, min_width, height)
    };
    span.height = height;
    span.style.set_em(Prop::Height, height);
    if min_width > 0.0 {
        span.style.set_em(Prop::MinWidth, min_width);
    }
    Ok(span)
}

/// `stretchyEnclose`: the box or strike-through lines around `inner`.
pub fn stretchy_enclose(inner: &DomNode, label: &str, top_pad: f64, bottom_pad: f64, options: &Options) -> Span {
    let total_height = inner.height() + inner.depth() + top_pad + bottom_pad;
    let mut img = if label.contains("fbox") || label.contains("color") || label.contains("angl") {
        let class = match label {
            "fbox" => "fbox",
            "colorbox" => "colorbox",
            "fcolorbox" => "fcolorbox",
            _ => "angl",
        };
        let mut img = make_span(vec!["katex-stretchy", class], vec![], Some(options), None);
        if label == "fbox"
            && options.color.is_some()
            && let Some(color) = options.get_color()
        {
            img.style.set_raw(Prop::BorderColor, color);
        }
        img
    } else {
        let mut lines = Vec::new();
        let line = |x1: &str, y1: &str, x2: &str, y2: &str| SvgChild::Line {
            attributes: vec![
                ("x1", x1.into()),
                ("y1", y1.into()),
                ("x2", x2.into()),
                ("y2", y2.into()),
                ("stroke-width", "0.046em".into()),
            ],
        };
        if label == "bcancel" || label == "xcancel" {
            lines.push(line("0", "0", "100%", "100%"));
        }
        if label == "cancel" || label == "xcancel" {
            lines.push(line("0", "100%", "100%", "0"));
        }
        let svg = SvgNode { children: lines, attributes: vec![("width", "100%".into()), ("height", em_string(total_height))] };
        make_svg_span(vec![], svg, Some(options))
    };
    img.height = total_height;
    img.style.set_em(Prop::Height, total_height);
    img
}
