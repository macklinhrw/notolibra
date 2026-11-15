//! `buildCommon.ts`: building symbols, spans, vertical lists and glue.

use crate::dom::{CssStyle, CssValue, DomNode, Fragment, Prop, Span, SvgChild, SvgNode, SymbolNode};
use crate::error::Result;
use crate::font_metrics::{CharacterMetrics, get_character_metrics};
use crate::options::Options;
use crate::parse_node::Mode;
use crate::symbols::{self, SymbolFont};
use crate::unicode::wide_character_font;
use crate::units::{Measurement, calculate_size, em_string, js_number, make_em};

/// `lookupSymbol`: the symbol's replacement text and its metrics.
pub fn lookup_symbol(value: &str, font_name: &str, mode: Mode) -> (String, Option<CharacterMetrics>) {
    let value = symbols::get(mode, value).and_then(|s| s.replace).unwrap_or(value);
    (value.to_owned(), get_character_metrics(value, font_name, mode))
}

/// `makeSymbol`.
pub fn make_symbol(value: &str, font_name: &str, mode: Mode, options: Option<&Options>, classes: Vec<&'static str>) -> SymbolNode {
    let (value, metrics) = lookup_symbol(value, font_name, mode);
    let mut node = match metrics {
        Some(m) => {
            let italic = if mode == Mode::Text || options.is_some_and(|o| o.font == "mathit") { 0.0 } else { m.italic };
            SymbolNode::new(&value, m.height, m.depth, italic, m.skew, m.width, classes)
        }
        None => SymbolNode::new(&value, 0.0, 0.0, 0.0, 0.0, 0.0, classes),
    };
    if let Some(options) = options {
        node.max_font_size = options.size_multiplier;
        if options.style.is_tight() {
            node.classes.push("mtight");
        }
        if let Some(color) = options.get_color() {
            node.style.set_raw(Prop::Color, color);
        }
    }
    node
}

/// `mathsym`: a symbol in Main-Regular or AMS-Regular (rel, bin, open, …).
pub fn mathsym(value: &str, mode: Mode, options: &Options, classes: Vec<&'static str>) -> SymbolNode {
    if options.font == "boldsymbol" && lookup_symbol(value, "Main-Bold", mode).1.is_some() {
        let mut classes = classes;
        classes.push("mathbf");
        make_symbol(value, "Main-Bold", mode, Some(options), classes)
    } else if value == "\\" || symbols::get(mode, value).is_some_and(|s| s.font == SymbolFont::Main) {
        make_symbol(value, "Main-Regular", mode, Some(options), classes)
    } else {
        let mut classes = classes;
        classes.push("amsrm");
        make_symbol(value, "AMS-Regular", mode, Some(options), classes)
    }
}

/// `boldSymbol`: Math-BoldItalic where it has the glyph, else Main-Bold.
fn bold_symbol(value: &str, mode: Mode, mathord: bool) -> (&'static str, &'static str) {
    if mathord && lookup_symbol(value, "Math-BoldItalic", mode).1.is_some() {
        ("Math-BoldItalic", "boldsymbol")
    } else {
        ("Main-Bold", "mathbf")
    }
}

/// `fontMap`: a math font command's font.
pub fn font_map(font: &str) -> Option<&'static str> {
    Some(match font {
        "mathbf" => "Main-Bold",
        "mathrm" => "Main-Regular",
        "textit" => "Main-Italic",
        "mathit" => "Main-Italic",
        "mathnormal" => "Math-Italic",
        "mathsfit" => "SansSerif-Italic",
        "mathbb" => "AMS-Regular",
        "mathcal" => "Caligraphic-Regular",
        "mathfrak" => "Fraktur-Regular",
        "mathscr" => "Script-Regular",
        "mathsf" => "SansSerif-Regular",
        "mathtt" => "Typewriter-Regular",
        _ => return None,
    })
}

/// `retrieveTextFontName`.
pub fn retrieve_text_font_name(family: &str, weight: &str, shape: &str) -> &'static str {
    let base = match family {
        "amsrm" => "AMS",
        "textrm" => "Main",
        "textsf" => "SansSerif",
        "texttt" => "Typewriter",
        _ => "Main",
    };
    let style = if weight == "textbf" && shape == "textit" {
        "BoldItalic"
    } else if weight == "textbf" {
        "Bold"
    } else if shape == "textit" {
        "Italic"
    } else {
        "Regular"
    };
    match (base, style) {
        ("AMS", "Regular") => "AMS-Regular",
        ("AMS", "Bold") => "AMS-Bold",
        ("AMS", "Italic") => "AMS-Italic",
        ("AMS", _) => "AMS-BoldItalic",
        ("Main", "Regular") => "Main-Regular",
        ("Main", "Bold") => "Main-Bold",
        ("Main", "Italic") => "Main-Italic",
        ("Main", _) => "Main-BoldItalic",
        ("SansSerif", "Regular") => "SansSerif-Regular",
        ("SansSerif", "Bold") => "SansSerif-Bold",
        ("SansSerif", "Italic") => "SansSerif-Italic",
        ("SansSerif", _) => "SansSerif-BoldItalic",
        ("Typewriter", "Regular") => "Typewriter-Regular",
        ("Typewriter", "Bold") => "Typewriter-Bold",
        ("Typewriter", "Italic") => "Typewriter-Italic",
        _ => "Typewriter-BoldItalic",
    }
}

/// Whether `getCharacterMetrics` can look `font` up without throwing.
fn metrics_or_missing(text: &str, font: &str, mode: Mode) -> Result<Option<CharacterMetrics>> {
    if !crate::font_metrics::has_font(font) {
        return Err(crate::error::ParseError::internal(format!("Font metrics not found for font: {font}.")));
    }
    Ok(lookup_symbol(text, font, mode).1)
}

/// `makeOrd`: a mathord or textord in the right font.
pub fn make_ord(text: &str, mode: Mode, mathord: bool, options: &Options) -> Result<DomNode> {
    let mut classes: Vec<&'static str> = vec!["mord"];
    let use_font = mode == Mode::Math || (mode == Mode::Text && !options.font.is_empty());
    let font_or_family = if use_font { options.font } else { options.font_family };
    let mut wide: Option<(&'static str, &'static str)> = None;
    if crate::font_metrics::char_code_at0(text) == 0xD835 {
        let data = wide_character_font(text)?;
        if !data.font.is_empty() {
            wide = Some((data.font, if mode == Mode::Math { data.math_class } else { data.text_class }));
        }
    }
    if let Some((font, class)) = wide {
        classes.push(class);
        return Ok(DomNode::Symbol(make_symbol(text, font, mode, Some(options), classes)));
    } else if !font_or_family.is_empty() {
        let (font_name, font_classes): (&'static str, Vec<&'static str>) = if font_or_family == "boldsymbol" {
            let (f, c) = bold_symbol(text, mode, mathord);
            (f, vec![c])
        } else if use_font {
            (font_map(options.font).unwrap_or("Main-Regular"), vec![options.font])
        } else {
            (
                retrieve_text_font_name(options.font_family, options.font_weight, options.font_shape),
                vec![options.font_family, options.font_weight, options.font_shape],
            )
        };
        if metrics_or_missing(text, font_name, mode)?.is_some() {
            classes.extend(font_classes);
            return Ok(DomNode::Symbol(make_symbol(text, font_name, mode, Some(options), classes)));
        } else if symbols::is_ligature(text) && font_name.starts_with("Typewriter") {
            // Monospace fonts have no ligatures; split them.
            let mut parts = Vec::new();
            for c in text.chars() {
                let mut cls = classes.clone();
                cls.extend(font_classes.iter().copied());
                parts.push(DomNode::Symbol(make_symbol(&c.to_string(), font_name, mode, Some(options), cls)));
            }
            return Ok(DomNode::Fragment(make_fragment(parts)));
        }
    }
    if mathord {
        classes.push("mathnormal");
        Ok(DomNode::Symbol(make_symbol(text, "Math-Italic", mode, Some(options), classes)))
    } else {
        let font = symbols::get(mode, text).map(|s| s.font);
        let (w, s) = (options.font_weight, options.font_shape);
        if font == Some(SymbolFont::Ams) {
            let font_name = retrieve_text_font_name("amsrm", w, s);
            classes.extend(["amsrm", w, s]);
            metrics_or_missing(text, font_name, mode)?;
            Ok(DomNode::Symbol(make_symbol(text, font_name, mode, Some(options), classes)))
        } else {
            let font_name = retrieve_text_font_name("textrm", w, s);
            classes.extend([w, s]);
            Ok(DomNode::Symbol(make_symbol(text, font_name, mode, Some(options), classes)))
        }
    }
}

/// `canCombine`.
fn can_combine(prev: &SymbolNode, next: &SymbolNode) -> bool {
    if crate::dom::create_class(&prev.classes) != crate::dom::create_class(&next.classes)
        || prev.skew != next.skew
        || prev.max_font_size != next.max_font_size
        || (prev.italic != 0.0 && prev.has_class("mathnormal"))
    {
        return false;
    }
    if prev.classes.len() == 1 && matches!(prev.classes[0], "mbin" | "mord") {
        return false;
    }
    prev.style.same(&next.style)
}

/// `tryCombineChars`: merges adjacent symbols that render alike.
pub fn try_combine_chars(chars: &mut Vec<DomNode>) {
    let mut i = 0;
    while i + 1 < chars.len() {
        let combine = matches!((&chars[i], &chars[i + 1]), (DomNode::Symbol(a), DomNode::Symbol(b)) if can_combine(a, b));
        if combine {
            let DomNode::Symbol(next) = chars.remove(i + 1) else { unreachable!() };
            let DomNode::Symbol(prev) = &mut chars[i] else { unreachable!() };
            prev.text.push_str(&next.text);
            prev.height = prev.height.max(next.height);
            prev.depth = prev.depth.max(next.depth);
            prev.italic = next.italic;
        } else {
            i += 1;
        }
    }
}

fn size_from_children(children: &[DomNode]) -> (f64, f64, f64) {
    let (mut h, mut d, mut m) = (0.0f64, 0.0f64, 0.0f64);
    for child in children {
        if child.height() > h {
            h = child.height();
        }
        if child.depth() > d {
            d = child.depth();
        }
        if child.max_font_size() > m {
            m = child.max_font_size();
        }
    }
    (h, d, m)
}

/// `new Span(classes, children, options, style)` (`initNode`).
pub fn new_span(classes: Vec<&'static str>, children: Vec<DomNode>, options: Option<&Options>, style: Option<CssStyle>) -> Span {
    let mut span = Span { classes, children, style: style.unwrap_or_default(), ..Default::default() };
    if let Some(options) = options {
        if options.style.is_tight() {
            span.classes.push("mtight");
        }
        if let Some(color) = options.get_color() {
            span.style.set_raw(Prop::Color, color);
        }
    }
    span
}

/// `makeSpan`.
pub fn make_span(classes: Vec<&'static str>, children: Vec<DomNode>, options: Option<&Options>, style: Option<CssStyle>) -> Span {
    let mut span = new_span(classes, children, options, style);
    let (h, d, m) = size_from_children(&span.children);
    span.height = h;
    span.depth = d;
    span.max_font_size = m;
    span
}

/// `makeSvgSpan`: no sizing from children.
pub fn make_svg_span(classes: Vec<&'static str>, svg: SvgNode, options: Option<&Options>) -> Span {
    new_span(classes, vec![DomNode::Svg(svg)], options, None)
}

/// `makeLineSpan`.
pub fn make_line_span(class: &'static str, options: &Options, thickness: Option<f64>) -> Span {
    let mut line = make_span(vec![class], vec![], Some(options), None);
    let t = match thickness {
        Some(t) if t != 0.0 => t,
        _ => options.font_metrics().default_rule_thickness,
    };
    line.height = t.max(options.min_rule_thickness);
    line.style.set_em(Prop::BorderBottomWidth, line.height);
    line.max_font_size = 1.0;
    line
}

/// `makeAnchor`.
pub fn make_anchor(href: &str, classes: Vec<&'static str>, children: Vec<DomNode>, options: &Options) -> Span {
    let mut span = make_span(classes, children, Some(options), None);
    span.href = Some(href.to_owned());
    span.attributes.insert(0, ("href", href.to_owned()));
    span
}

/// `makeFragment`.
pub fn make_fragment(children: Vec<DomNode>) -> Fragment {
    let (height, depth, max_font_size) = size_from_children(&children);
    Fragment { children, height, depth, max_font_size }
}

/// `wrapFragment`: wraps a fragment in a span so it can take classes and styles.
pub fn wrap_fragment(group: DomNode, options: &Options) -> DomNode {
    match group {
        DomNode::Fragment(_) => DomNode::Span(make_span(vec![], vec![group], Some(options), None)),
        other => other,
    }
}

/// A `makeVList` element.
#[derive(Clone, Debug)]
pub struct VListElem {
    pub elem: DomNode,
    /// Downward shift, for `individualShift`.
    pub shift: f64,
    pub margin_left: Option<f64>,
    pub margin_right: Option<f64>,
    pub wrapper_classes: Vec<&'static str>,
    pub wrapper_style: CssStyle,
}

impl VListElem {
    pub fn new(elem: DomNode) -> Self {
        VListElem { elem, shift: 0.0, margin_left: None, margin_right: None, wrapper_classes: vec![], wrapper_style: CssStyle::default() }
    }

    pub fn shifted(elem: DomNode, shift: f64) -> Self {
        VListElem { shift, ..Self::new(elem) }
    }

    pub fn with_classes(mut self, classes: Vec<&'static str>) -> Self {
        self.wrapper_classes = classes;
        self
    }
}

#[derive(Clone, Debug)]
pub enum VListChild {
    Elem(VListElem),
    Kern(f64),
}

/// `VListParam.positionType` and its data.
#[derive(Clone, Copy, Debug)]
pub enum Position {
    IndividualShift,
    Top(f64),
    Bottom(f64),
    Shift(f64),
    FirstBaseline,
}

pub fn elem(node: DomNode) -> VListChild {
    VListChild::Elem(VListElem::new(node))
}

pub fn kern(size: f64) -> VListChild {
    VListChild::Kern(size)
}

/// `getVListChildrenAndDepth`.
fn vlist_children_and_depth(position: Position, children: Vec<VListChild>) -> (Vec<VListChild>, f64) {
    if let Position::IndividualShift = position {
        let old: Vec<VListElem> = children.into_iter().filter_map(|c| if let VListChild::Elem(e) = c { Some(e) } else { None }).collect();
        let mut out = Vec::with_capacity(old.len() * 2);
        let depth = -old[0].shift - old[0].elem.depth();
        let mut curr = depth;
        let mut prev_size = old[0].elem.height() + old[0].elem.depth();
        let mut iter = old.into_iter();
        out.push(VListChild::Elem(iter.next().unwrap()));
        for e in iter {
            let diff = -e.shift - curr - e.elem.depth();
            let size = diff - prev_size;
            curr += diff;
            prev_size = e.elem.height() + e.elem.depth();
            out.push(VListChild::Kern(size));
            out.push(VListChild::Elem(e));
        }
        return (out, depth);
    }
    let depth = match position {
        Position::Top(top) => {
            let mut bottom = top;
            for child in &children {
                bottom -= match child {
                    VListChild::Kern(size) => *size,
                    VListChild::Elem(e) => e.elem.height() + e.elem.depth(),
                };
            }
            bottom
        }
        Position::Bottom(b) => -b,
        Position::Shift(s) => {
            let VListChild::Elem(first) = &children[0] else { panic!("First child must have type \"elem\".") };
            -first.elem.depth() - s
        }
        Position::FirstBaseline => {
            let VListChild::Elem(first) = &children[0] else { panic!("First child must have type \"elem\".") };
            -first.elem.depth()
        }
        Position::IndividualShift => unreachable!(),
    };
    (children, depth)
}

/// `makeVList`: stacks elements and kerns bottom to top.
pub fn make_vlist(position: Position, children: Vec<VListChild>, _options: &Options) -> Span {
    let (children, depth) = vlist_children_and_depth(position, children);
    // A strut taller than any item fixes each item's baseline.
    let mut pstrut_size: f64 = 0.0;
    for child in &children {
        if let VListChild::Elem(e) = child {
            pstrut_size = pstrut_size.max(e.elem.max_font_size()).max(e.elem.height());
        }
    }
    pstrut_size += 2.0;
    let mut pstrut = make_span(vec!["pstrut"], vec![], None, None);
    pstrut.style.set_em(Prop::Height, pstrut_size);

    let mut real_children = Vec::new();
    let (mut min_pos, mut max_pos, mut curr_pos) = (depth, depth, depth);
    for child in children {
        match child {
            VListChild::Kern(size) => curr_pos += size,
            VListChild::Elem(e) => {
                let (h, d) = (e.elem.height(), e.elem.depth());
                let mut wrap = make_span(e.wrapper_classes, vec![DomNode::Span(pstrut.clone()), e.elem], None, Some(e.wrapper_style));
                wrap.style.set_em(Prop::Top, -pstrut_size - curr_pos - d);
                if let Some(ml) = e.margin_left {
                    wrap.style.set(Prop::MarginLeft, CssValue::Em(make_em(ml)));
                }
                if let Some(mr) = e.margin_right {
                    wrap.style.set(Prop::MarginRight, CssValue::Em(make_em(mr)));
                }
                real_children.push(DomNode::Span(wrap));
                curr_pos += h + d;
            }
        }
        min_pos = min_pos.min(curr_pos);
        max_pos = max_pos.max(curr_pos);
    }

    let mut vlist = make_span(vec!["vlist"], real_children, None, None);
    vlist.style.set_em(Prop::Height, max_pos);
    let rows = if min_pos < 0.0 {
        let empty = make_span(vec![], vec![], None, None);
        let mut depth_strut = make_span(vec!["vlist"], vec![DomNode::Span(empty)], None, None);
        depth_strut.style.set_em(Prop::Height, -min_pos);
        let top_strut =
            make_span(vec!["vlist-s"], vec![DomNode::Symbol(SymbolNode::new("\u{200b}", 0.0, 0.0, 0.0, 0.0, 0.0, vec![]))], None, None);
        vec![
            DomNode::Span(make_span(vec!["vlist-r"], vec![DomNode::Span(vlist), DomNode::Span(top_strut)], None, None)),
            DomNode::Span(make_span(vec!["vlist-r"], vec![DomNode::Span(depth_strut)], None, None)),
        ]
    } else {
        vec![DomNode::Span(make_span(vec!["vlist-r"], vec![DomNode::Span(vlist)], None, None))]
    };
    let two = rows.len() == 2;
    let mut vtable = make_span(vec!["vlist-t"], rows, None, None);
    if two {
        vtable.classes.push("vlist-t2");
    }
    vtable.height = max_pos;
    vtable.depth = -min_pos;
    vtable
}

/// `makeGlue`: static space as an `mspace` with a right margin.
pub fn make_glue(measurement: &Measurement, options: &Options) -> Result<Span> {
    let mut rule = make_span(vec!["mspace"], vec![], Some(options), None);
    let size = calculate_size(measurement, options)?;
    rule.style.set_em(Prop::MarginRight, size);
    Ok(rule)
}

/// `svgData`: (width, height) of the static SVGs.
fn svg_data(name: &str) -> (&'static str, f64, f64) {
    match name {
        "vec" => ("vec", 0.471, 0.714),
        "oiintSize1" => ("oiintSize1", 0.957, 0.499),
        "oiintSize2" => ("oiintSize2", 1.472, 0.659),
        "oiiintSize1" => ("oiiintSize1", 1.304, 0.499),
        _ => ("oiiintSize2", 1.98, 0.659),
    }
}

pub fn svg_data_width(name: &str) -> f64 {
    svg_data(name).1
}

/// `staticSvg`.
pub fn static_svg(value: &str, options: &Options) -> Span {
    let (path, width, height) = svg_data(value);
    let svg = SvgNode {
        children: vec![SvgChild::Path { name: path, alternate: None }],
        attributes: vec![
            ("width", em_string(width)),
            ("height", em_string(height)),
            ("style", format!("width:{}", em_string(width))),
            ("viewBox", format!("0 0 {} {}", js_number(1000.0 * width), js_number(1000.0 * height))),
            ("preserveAspectRatio", "xMinYMin".into()),
        ],
    };
    let mut span = make_svg_span(vec!["katex-overlay"], svg, Some(options));
    span.height = height;
    span.style.set_em(Prop::Height, height);
    span.style.set_em(Prop::Width, width);
    span
}
