//! `delimiter.ts`: delimiters of every size (TeXbook pp. 441–442): small
//! (Main font, restyled), large (Size1–4 fonts) and stacked (pieces or SVG).

use crate::build_common::{Position, VListChild, VListElem, kern, make_span, make_svg_span, make_symbol, make_vlist};
use crate::dom::{CssValue, DomNode, Prop, Span, SvgChild, SvgNode, SymbolNode};
use crate::error::{ParseError, Result};
use crate::font_metrics::{CharacterMetrics, get_character_metrics};
use crate::options::Options;
use crate::parse_node::Mode;
use crate::style::Style;
use crate::svg_geometry::{inner_path, sqrt_path, tall_delim};
use crate::symbols;
use crate::units::{em_string, js_number, make_em};

/// `getMetrics`: metrics after symbol replacement; a plain `Error` if missing.
fn get_metrics(symbol: &str, font: &str, mode: Mode) -> Result<CharacterMetrics> {
    let replace = symbols::get(Mode::Math, symbol).and_then(|s| s.replace).filter(|r| !r.is_empty());
    get_character_metrics(replace.unwrap_or(symbol), font, mode)
        .ok_or_else(|| ParseError::internal(format!("Unsupported symbol {symbol} and font size {font}.")))
}

/// `styleWrap`.
fn style_wrap(delim: DomNode, to_style: Style, options: &Options, classes: Vec<&'static str>) -> Span {
    let new_options = options.having_base_style(Some(to_style));
    let mut classes = classes;
    classes.extend(new_options.sizing_classes(options));
    let mut span = make_span(classes, vec![delim], Some(options), None);
    let multiplier = new_options.size_multiplier / options.size_multiplier;
    span.height *= multiplier;
    span.depth *= multiplier;
    span.max_font_size = new_options.size_multiplier;
    span
}

/// `centerSpan`.
fn center_span(span: &mut Span, options: &Options, style: Style) {
    let new_options = options.having_base_style(Some(style));
    let shift = (1.0 - options.size_multiplier / new_options.size_multiplier) * options.font_metrics().axis_height;
    span.classes.push("delimcenter");
    span.style.set_em(Prop::Top, shift);
    span.height -= shift;
    span.depth += shift;
}

/// `makeSmallDelim`.
fn make_small_delim(delim: &str, style: Style, center: bool, options: &Options, mode: Mode, classes: Vec<&'static str>) -> Span {
    let text = make_symbol(delim, "Main-Regular", mode, Some(options), vec![]);
    let mut span = style_wrap(DomNode::Symbol(text), style, options, classes);
    if center {
        center_span(&mut span, options, style);
    }
    span
}

const SIZE_FONTS: [&str; 5] = ["", "Size1-Regular", "Size2-Regular", "Size3-Regular", "Size4-Regular"];
const SIZE_CLASSES: [&str; 5] = ["", "size1", "size2", "size3", "size4"];

/// `mathrmSize`.
fn mathrm_size(value: &str, size: usize, mode: Mode, options: &Options) -> SymbolNode {
    make_symbol(value, SIZE_FONTS[size], mode, Some(options), vec![])
}

/// `makeLargeDelim`.
fn make_large_delim(delim: &str, size: usize, center: bool, options: &Options, mode: Mode, classes: Vec<&'static str>) -> Span {
    let inner = mathrm_size(delim, size, mode, options);
    let wrapped = make_span(vec!["delimsizing", SIZE_CLASSES[size]], vec![DomNode::Symbol(inner)], Some(options), None);
    let mut span = style_wrap(DomNode::Span(wrapped), Style::TEXT, options, classes);
    if center {
        center_span(&mut span, options, Style::TEXT);
    }
    span
}

/// `makeGlyphSpan`.
fn make_glyph_span(symbol: &str, font: &'static str, mode: Mode) -> VListChild {
    let size_class = if font == "Size1-Regular" { "delim-size1" } else { "delim-size4" };
    let inner = make_span(vec![], vec![DomNode::Symbol(make_symbol(symbol, font, mode, None, vec![]))], None, None);
    let corner = make_span(vec!["delimsizinginner", size_class], vec![DomNode::Span(inner)], None, None);
    VListChild::Elem(VListElem::new(DomNode::Span(corner)))
}

/// `makeInner`: the repeated middle as a stretched SVG.
fn make_inner(ch: &str, height: f64, options: &Options) -> VListChild {
    let code = crate::font_metrics::char_code_at0(ch);
    let width = crate::font_metrics::raw_metrics("Size4-Regular", code)
        .or_else(|| crate::font_metrics::raw_metrics("Size1-Regular", code))
        .map_or(0.0, |m| m[4]);
    let vb_height = (1000.0 * height).round();
    let path = SvgChild::Path { name: "inner", alternate: Some(inner_path(ch, vb_height)) };
    let svg = SvgNode {
        children: vec![path],
        attributes: vec![
            ("width", em_string(width)),
            ("height", em_string(height)),
            ("style", format!("width:{}", em_string(width))),
            ("viewBox", format!("0 0 {} {}", js_number(1000.0 * width), js_number(vb_height))),
            ("preserveAspectRatio", "xMinYMin".into()),
        ],
    };
    let mut span = make_svg_span(vec![], svg, Some(options));
    span.height = height;
    span.style.set_em(Prop::Height, height);
    span.style.set_em(Prop::Width, width);
    VListChild::Elem(VListElem::new(DomNode::Span(span)))
}

const LAP_IN_EMS: f64 = 0.008;

/// `makeStackedDelim`: a delimiter at least `height_total` tall, built from
/// pieces (or a single SVG for brackets, bars and parentheses).
fn make_stacked_delim(
    delim: &str,
    height_total: f64,
    center: bool,
    options: &Options,
    mode: Mode,
    classes: Vec<&'static str>,
) -> Result<Span> {
    let (mut top, mut middle, mut repeat, mut bottom) = (delim, None::<&str>, delim, delim);
    let mut svg_label = "";
    let mut view_box_width = 0.0;
    let mut font = "Size1-Regular";
    match delim {
        "\\uparrow" => {
            repeat = "\u{23d0}";
            bottom = "\u{23d0}";
        }
        "\\Uparrow" => {
            repeat = "\u{2016}";
            bottom = "\u{2016}";
        }
        "\\downarrow" => {
            top = "\u{23d0}";
            repeat = "\u{23d0}";
        }
        "\\Downarrow" => {
            top = "\u{2016}";
            repeat = "\u{2016}";
        }
        "\\updownarrow" => {
            top = "\\uparrow";
            repeat = "\u{23d0}";
            bottom = "\\downarrow";
        }
        "\\Updownarrow" => {
            top = "\\Uparrow";
            repeat = "\u{2016}";
            bottom = "\\Downarrow";
        }
        "|" | "\\lvert" | "\\rvert" | "\\vert" => {
            repeat = "\u{2223}";
            svg_label = "vert";
            view_box_width = 333.0;
        }
        "\\|" | "\\lVert" | "\\rVert" | "\\Vert" => {
            repeat = "\u{2225}";
            svg_label = "doublevert";
            view_box_width = 556.0;
        }
        "[" | "\\lbrack" => {
            (top, repeat, bottom, font, svg_label, view_box_width) = ("\u{23a1}", "\u{23a2}", "\u{23a3}", "Size4-Regular", "lbrack", 667.0);
        }
        "]" | "\\rbrack" => {
            (top, repeat, bottom, font, svg_label, view_box_width) = ("\u{23a4}", "\u{23a5}", "\u{23a6}", "Size4-Regular", "rbrack", 667.0);
        }
        "\\lfloor" | "\u{230a}" => {
            (top, repeat, bottom, font, svg_label, view_box_width) = ("\u{23a2}", "\u{23a2}", "\u{23a3}", "Size4-Regular", "lfloor", 667.0);
        }
        "\\lceil" | "\u{2308}" => {
            (top, repeat, bottom, font, svg_label, view_box_width) = ("\u{23a1}", "\u{23a2}", "\u{23a2}", "Size4-Regular", "lceil", 667.0);
        }
        "\\rfloor" | "\u{230b}" => {
            (top, repeat, bottom, font, svg_label, view_box_width) = ("\u{23a5}", "\u{23a5}", "\u{23a6}", "Size4-Regular", "rfloor", 667.0);
        }
        "\\rceil" | "\u{2309}" => {
            (top, repeat, bottom, font, svg_label, view_box_width) = ("\u{23a4}", "\u{23a5}", "\u{23a5}", "Size4-Regular", "rceil", 667.0);
        }
        "(" | "\\lparen" => {
            (top, repeat, bottom, font, svg_label, view_box_width) = ("\u{239b}", "\u{239c}", "\u{239d}", "Size4-Regular", "lparen", 875.0);
        }
        ")" | "\\rparen" => {
            (top, repeat, bottom, font, svg_label, view_box_width) = ("\u{239e}", "\u{239f}", "\u{23a0}", "Size4-Regular", "rparen", 875.0);
        }
        "\\{" | "\\lbrace" => {
            (top, middle, bottom, repeat, font) = ("\u{23a7}", Some("\u{23a8}"), "\u{23a9}", "\u{23aa}", "Size4-Regular");
        }
        "\\}" | "\\rbrace" => {
            (top, middle, bottom, repeat, font) = ("\u{23ab}", Some("\u{23ac}"), "\u{23ad}", "\u{23aa}", "Size4-Regular");
        }
        "\\lgroup" | "\u{27ee}" => {
            (top, bottom, repeat, font) = ("\u{23a7}", "\u{23a9}", "\u{23aa}", "Size4-Regular");
        }
        "\\rgroup" | "\u{27ef}" => {
            (top, bottom, repeat, font) = ("\u{23ab}", "\u{23ad}", "\u{23aa}", "Size4-Regular");
        }
        "\\lmoustache" | "\u{23b0}" => {
            (top, bottom, repeat, font) = ("\u{23a7}", "\u{23ad}", "\u{23aa}", "Size4-Regular");
        }
        "\\rmoustache" | "\u{23b1}" => {
            (top, bottom, repeat, font) = ("\u{23ab}", "\u{23a9}", "\u{23aa}", "Size4-Regular");
        }
        _ => {}
    }
    let top_m = get_metrics(top, font, mode)?;
    let top_total = top_m.height + top_m.depth;
    let repeat_m = get_metrics(repeat, font, mode)?;
    let repeat_total = repeat_m.height + repeat_m.depth;
    let bottom_m = get_metrics(bottom, font, mode)?;
    let bottom_total = bottom_m.height + bottom_m.depth;
    let mut middle_total = 0.0;
    let mut middle_factor = 1.0;
    if let Some(middle) = middle {
        let m = get_metrics(middle, font, mode)?;
        middle_total = m.height + m.depth;
        middle_factor = 2.0;
    }
    let min_height = top_total + bottom_total + middle_total;
    let repeat_count = ((height_total - min_height) / (middle_factor * repeat_total)).ceil().max(0.0);
    let real_total = min_height + repeat_count * middle_factor * repeat_total;
    let mut axis_height = options.font_metrics().axis_height;
    if center {
        axis_height *= options.size_multiplier;
    }
    let depth = real_total / 2.0 - axis_height;

    let mut stack = Vec::new();
    if !svg_label.is_empty() {
        let mid_height = real_total - top_total - bottom_total;
        let vb_height = (real_total * 1000.0).round();
        let path_str = tall_delim(svg_label, (mid_height * 1000.0).round());
        let width = em_string(view_box_width / 1000.0);
        let height = em_string(vb_height / 1000.0);
        let svg = SvgNode {
            children: vec![SvgChild::Path { name: svg_label, alternate: Some(path_str) }],
            attributes: vec![
                ("width", width.clone()),
                ("height", height.clone()),
                ("viewBox", format!("0 0 {} {}", js_number(view_box_width), js_number(vb_height))),
            ],
        };
        let mut wrapper = make_svg_span(vec![], svg, Some(options));
        wrapper.height = vb_height / 1000.0;
        wrapper.style.set(Prop::Width, CssValue::Em(make_em(view_box_width / 1000.0)));
        wrapper.style.set(Prop::Height, CssValue::Em(make_em(vb_height / 1000.0)));
        stack.push(VListChild::Elem(VListElem::new(DomNode::Span(wrapper))));
    } else {
        stack.push(make_glyph_span(bottom, font, mode));
        stack.push(kern(-LAP_IN_EMS));
        match middle {
            None => {
                let inner_height = real_total - top_total - bottom_total + 2.0 * LAP_IN_EMS;
                stack.push(make_inner(repeat, inner_height, options));
            }
            Some(middle) => {
                let inner_height = (real_total - top_total - bottom_total - middle_total) / 2.0 + 2.0 * LAP_IN_EMS;
                stack.push(make_inner(repeat, inner_height, options));
                stack.push(kern(-LAP_IN_EMS));
                stack.push(make_glyph_span(middle, font, mode));
                stack.push(kern(-LAP_IN_EMS));
                stack.push(make_inner(repeat, inner_height, options));
            }
        }
        stack.push(kern(-LAP_IN_EMS));
        stack.push(make_glyph_span(top, font, mode));
    }
    let new_options = options.having_base_style(Some(Style::TEXT));
    let inner = make_vlist(Position::Bottom(depth), stack, &new_options);
    let wrapped = make_span(vec!["delimsizing", "mult"], vec![DomNode::Span(inner)], Some(&new_options), None);
    Ok(style_wrap(DomNode::Span(wrapped), Style::TEXT, options, classes))
}

const VB_PAD: f64 = 80.0;
const EM_PAD: f64 = 0.08;

/// `sqrtSvg`.
fn sqrt_svg(name: &'static str, height: f64, view_box_height: f64, extra_vinculum: f64, options: &Options) -> Span {
    let path = sqrt_path(name, extra_vinculum, view_box_height);
    let svg = SvgNode {
        children: vec![SvgChild::Path { name, alternate: Some(path) }],
        attributes: vec![
            ("width", "400em".into()),
            ("height", em_string(height)),
            ("viewBox", format!("0 0 400000 {}", js_number(view_box_height))),
            ("preserveAspectRatio", "xMinYMin slice".into()),
        ],
    };
    make_svg_span(vec!["hide-tail"], svg, Some(options))
}

/// `makeSqrtImage`: the surd for a body of the given height, with the
/// vinculum's thickness and the surd's advance width.
pub fn make_sqrt_image(height: f64, options: &Options) -> Result<(Span, f64, f64)> {
    let new_options = options.having_base_sizing();
    let delim = traverse_sequence("\\surd", height * new_options.size_multiplier, &STACK_LARGE_SEQUENCE, &new_options)?;
    let mut size_multiplier = new_options.size_multiplier;
    let extra_vinculum = (options.min_rule_thickness - options.font_metrics().sqrt_rule_thickness).max(0.0);
    let (mut span, span_height, tex_height, advance_width);
    match delim {
        Delim::Small(_) => {
            let view_box_height = 1000.0 + 1000.0 * extra_vinculum + VB_PAD;
            if height < 1.0 {
                size_multiplier = 1.0;
            } else if height < 1.4 {
                size_multiplier = 0.7;
            }
            span_height = (1.0 + extra_vinculum + EM_PAD) / size_multiplier;
            tex_height = (1.00 + extra_vinculum) / size_multiplier;
            span = sqrt_svg("sqrtMain", span_height, view_box_height, extra_vinculum, options);
            span.style.set_raw(Prop::MinWidth, "0.853em");
            advance_width = 0.833 / size_multiplier;
        }
        Delim::Large(size) => {
            let view_box_height = (1000.0 + VB_PAD) * SIZE_TO_MAX_HEIGHT[size];
            tex_height = (SIZE_TO_MAX_HEIGHT[size] + extra_vinculum) / size_multiplier;
            span_height = (SIZE_TO_MAX_HEIGHT[size] + extra_vinculum + EM_PAD) / size_multiplier;
            let name = ["", "sqrtSize1", "sqrtSize2", "sqrtSize3", "sqrtSize4"][size];
            span = sqrt_svg(name, span_height, view_box_height, extra_vinculum, options);
            span.style.set_raw(Prop::MinWidth, "1.02em");
            advance_width = 1.0 / size_multiplier;
        }
        Delim::Stack => {
            span_height = height + extra_vinculum + EM_PAD;
            tex_height = height + extra_vinculum;
            let view_box_height = (1000.0 * height + extra_vinculum).floor() + VB_PAD;
            span = sqrt_svg("sqrtTall", span_height, view_box_height, extra_vinculum, options);
            span.style.set_raw(Prop::MinWidth, "0.742em");
            advance_width = 1.056;
        }
    }
    span.height = tex_height;
    span.style.set_em(Prop::Height, span_height);
    let rule_width = (options.font_metrics().sqrt_rule_thickness + extra_vinculum) * size_multiplier;
    Ok((span, rule_width, advance_width))
}

fn stack_large(delim: &str) -> bool {
    matches!(
        delim,
        "(" | "\\lparen"
            | ")"
            | "\\rparen"
            | "["
            | "\\lbrack"
            | "]"
            | "\\rbrack"
            | "\\{"
            | "\\lbrace"
            | "\\}"
            | "\\rbrace"
            | "\\lfloor"
            | "\\rfloor"
            | "\u{230a}"
            | "\u{230b}"
            | "\\lceil"
            | "\\rceil"
            | "\u{2308}"
            | "\u{2309}"
            | "\\surd"
    )
}

fn stack_always(delim: &str) -> bool {
    matches!(
        delim,
        "\\uparrow"
            | "\\downarrow"
            | "\\updownarrow"
            | "\\Uparrow"
            | "\\Downarrow"
            | "\\Updownarrow"
            | "|"
            | "\\|"
            | "\\vert"
            | "\\Vert"
            | "\\lvert"
            | "\\rvert"
            | "\\lVert"
            | "\\rVert"
            | "\\lgroup"
            | "\\rgroup"
            | "\u{27ee}"
            | "\u{27ef}"
            | "\\lmoustache"
            | "\\rmoustache"
            | "\u{23b0}"
            | "\u{23b1}"
    )
}

fn stack_never(delim: &str) -> bool {
    matches!(delim, "<" | ">" | "\\langle" | "\\rangle" | "/" | "\\backslash" | "\\lt" | "\\gt")
}

/// `sizeToMaxHeight`.
pub const SIZE_TO_MAX_HEIGHT: [f64; 5] = [0.0, 1.2, 1.8, 2.4, 3.0];

fn normalize(delim: &str) -> &str {
    match delim {
        "<" | "\\lt" | "\u{27e8}" => "\\langle",
        ">" | "\\gt" | "\u{27e9}" => "\\rangle",
        other => other,
    }
}

/// `makeSizedDelim`: `\big` (size 1) to `\Bigg` (size 4).
pub fn make_sized_delim(delim: &str, size: usize, options: &Options, mode: Mode, classes: Vec<&'static str>) -> Result<Span> {
    let delim = normalize(delim);
    if stack_large(delim) || stack_never(delim) {
        Ok(make_large_delim(delim, size, false, options, mode, classes))
    } else if stack_always(delim) {
        make_stacked_delim(delim, SIZE_TO_MAX_HEIGHT[size], false, options, mode, classes)
    } else {
        Err(ParseError::new(format!("Illegal delimiter: '{delim}'")))
    }
}

/// `Delimiter`: one step of a size sequence.
#[derive(Clone, Copy, Debug)]
enum Delim {
    Small(Style),
    Large(usize),
    Stack,
}

const STACK_NEVER_SEQUENCE: [Delim; 7] = [
    Delim::Small(Style::SCRIPTSCRIPT),
    Delim::Small(Style::SCRIPT),
    Delim::Small(Style::TEXT),
    Delim::Large(1),
    Delim::Large(2),
    Delim::Large(3),
    Delim::Large(4),
];
const STACK_ALWAYS_SEQUENCE: [Delim; 4] =
    [Delim::Small(Style::SCRIPTSCRIPT), Delim::Small(Style::SCRIPT), Delim::Small(Style::TEXT), Delim::Stack];
const STACK_LARGE_SEQUENCE: [Delim; 8] = [
    Delim::Small(Style::SCRIPTSCRIPT),
    Delim::Small(Style::SCRIPT),
    Delim::Small(Style::TEXT),
    Delim::Large(1),
    Delim::Large(2),
    Delim::Large(3),
    Delim::Large(4),
    Delim::Stack,
];

fn delim_type_to_font(d: Delim) -> &'static str {
    match d {
        Delim::Small(_) => "Main-Regular",
        Delim::Large(size) => SIZE_FONTS[size],
        Delim::Stack => "Size4-Regular",
    }
}

/// `traverseSequence`: the first size taller than `height`.
fn traverse_sequence(delim: &str, height: f64, sequence: &[Delim], options: &Options) -> Result<Delim> {
    let start = 2usize.min(3 - options.style.size() as usize);
    for &d in &sequence[start..] {
        if let Delim::Stack = d {
            break;
        }
        let metrics = get_metrics(delim, delim_type_to_font(d), Mode::Math)?;
        let mut height_depth = metrics.height + metrics.depth;
        if let Delim::Small(style) = d {
            height_depth *= options.having_base_style(Some(style)).size_multiplier;
        }
        if height_depth > height {
            return Ok(d);
        }
    }
    Ok(*sequence.last().unwrap())
}

/// `makeCustomSizedDelim`: a delimiter of at least `height` total.
pub fn make_custom_sized_delim(
    delim: &str,
    height: f64,
    center: bool,
    options: &Options,
    mode: Mode,
    classes: Vec<&'static str>,
) -> Result<Span> {
    let delim = normalize(delim);
    let sequence: &[Delim] = if stack_never(delim) {
        &STACK_NEVER_SEQUENCE
    } else if stack_large(delim) {
        &STACK_LARGE_SEQUENCE
    } else {
        &STACK_ALWAYS_SEQUENCE
    };
    match traverse_sequence(delim, height, sequence, options)? {
        Delim::Small(style) => Ok(make_small_delim(delim, style, center, options, mode, classes)),
        Delim::Large(size) => Ok(make_large_delim(delim, size, center, options, mode, classes)),
        Delim::Stack => make_stacked_delim(delim, height, center, options, mode, classes),
    }
}

/// `makeLeftRightDelim`: sized to enclose the given height and depth.
pub fn make_left_right_delim(
    delim: &str,
    height: f64,
    depth: f64,
    options: &Options,
    mode: Mode,
    classes: Vec<&'static str>,
) -> Result<Span> {
    let axis_height = options.font_metrics().axis_height * options.size_multiplier;
    let delimiter_factor = 901.0;
    let delimiter_extend = 5.0 / options.font_metrics().pt_per_em;
    let max_dist = (height - axis_height).max(depth + axis_height);
    let total = (max_dist / 500.0 * delimiter_factor).max(2.0 * max_dist - delimiter_extend);
    make_custom_sized_delim(delim, total, true, options, mode, classes)
}
