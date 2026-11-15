//! Lays out KaTeX's HTML box tree the way Chromium lays it out with
//! `katex.css` (0.18.7), producing positioned glyphs, rules and paths.
//!
//! Only the CSS KaTeX's markup relies on is modelled: inline and
//! inline-block boxes on a shared baseline (white-space: nowrap), the
//! `vlist` tables that place rows by `top` offsets under a `pstrut`, margins,
//! paddings, borders, relative and absolute positioning, `text-align` in vlist
//! cells, and the SVG viewBox/preserveAspectRatio rules for stretchy images.
//! Coordinates are CSS px with y growing downward; (0, 0) is the formula's
//! left edge on its (first) baseline.

use crate::dom::{CssValue, DomNode, Prop, Span, SvgChild, SvgNode, SymbolNode};
use crate::fonts::Face;
use std::collections::HashMap;
use std::rc::Rc;

/// A run of text in one KaTeX face.
#[derive(Clone, Debug, PartialEq)]
pub struct Glyph {
    pub face: Face,
    pub text: String,
    /// Font size in px.
    pub size: f64,
    /// Pen position of the first character: left edge and baseline.
    pub x: f64,
    pub y: f64,
    /// Advance of each character, px (from the font's `hmtx`).
    pub advances: Vec<f64>,
    /// CSS colour, or `None` for the surrounding text colour.
    pub color: Option<Rc<str>>,
    /// Painted but not text in the DOM: `\pmb`'s text-shadow copy and the
    /// `.eqn-num::before` counter.
    pub synthetic: bool,
}

impl Glyph {
    pub fn width(&self) -> f64 {
        self.advances.iter().sum()
    }
}

/// A filled rectangle (fraction bars, rules, borders), px.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub color: Option<Rc<str>>,
    /// CSS `dashed` borders.
    pub dashed: bool,
}

/// A path command in px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathCmd {
    MoveTo(f64, f64),
    LineTo(f64, f64),
    QuadTo(f64, f64, f64, f64),
    CubicTo(f64, f64, f64, f64, f64, f64),
    Close,
}

/// A filled (or, for SVG `line`s, stroked) path clipped to `clip`
/// (x, y, width, height).
#[derive(Clone, Debug, PartialEq)]
pub struct PathItem {
    pub commands: Vec<PathCmd>,
    pub clip: (f64, f64, f64, f64),
    pub color: Option<Rc<str>>,
    pub stroke: Option<f64>,
}

/// A formula's display list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MathLayout {
    /// Advance width, px.
    pub width: f64,
    /// KaTeX's height and depth (its struts), px.
    pub height: f64,
    pub depth: f64,
    /// The line box Chromium gives the formula: KaTeX's extent, at least the
    /// `.katex` font's strut (line-height 1.2).
    pub line_ascent: f64,
    pub line_descent: f64,
    pub glyphs: Vec<Glyph>,
    pub rules: Vec<Rule>,
    pub paths: Vec<PathItem>,
    /// Backgrounds (`\colorbox`), painted under everything else.
    pub backgrounds: Vec<Rule>,
}

/// Layout parameters.
#[derive(Clone, Copy, Debug)]
pub struct LayoutOptions {
    /// The `.katex` font size, px (the note's `.note-math .katex` is 1.1em).
    pub font_size: f64,
    /// Display math: the width of the `katex-display` block, for centring
    /// and right-aligned tags. `None` uses the formula's own width.
    pub display_width: Option<f64>,
    /// The first automatic equation number (`.eqn-num` CSS counter).
    pub first_equation: usize,
    /// Chromium lays out in device pixels: font extents and half-leading
    /// round to whole device pixels, and borders snap to them.
    pub device_pixel_ratio: f64,
}

impl LayoutOptions {
    pub fn new(font_size: f64) -> Self {
        LayoutOptions { font_size, display_width: None, first_equation: 1, device_pixel_ratio: 2.0 }
    }
}

/// Measures text the KaTeX fonts don't cover (the browser's fallback fonts).
pub type FallbackMeasure<'a> = &'a dyn Fn(&str, Face, f64) -> f64;

/// Lays out `node` (from [`crate::render`]).
pub fn layout(node: &DomNode, options: &LayoutOptions) -> MathLayout {
    layout_with(node, options, None)
}

/// [`layout`] with a measure for characters outside the KaTeX fonts.
pub fn layout_with(node: &DomNode, options: &LayoutOptions, fallback: Option<FallbackMeasure>) -> MathLayout {
    let mut l = Layout {
        out: MathLayout::default(),
        widths: HashMap::new(),
        fallback,
        equation: options.first_equation,
        dpr: options.device_pixel_ratio,
    };
    let ctx = Ctx {
        size: options.font_size,
        family: Family::Main,
        bold: false,
        italic: false,
        color: None,
        align: 0.0,
        cb: Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 },
        clip: None,
        shadow: false,
        child_family: None,
        line_height: 1.2,
    };
    l.root(node, &ctx, options);
    l.out
}

/// KaTeX's font families (`font-family` values in `katex.css`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    Main,
    Math,
    Ams,
    Caligraphic,
    Fraktur,
    SansSerif,
    Script,
    Typewriter,
    Size1,
    Size2,
    Size3,
    Size4,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Rect {
    fn intersect(self, o: Rect) -> Rect {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = (self.x + self.w).min(o.x + o.w);
        let y1 = (self.y + self.h).min(o.y + o.h);
        Rect { x: x0, y: y0, w: (x1 - x0).max(0.0), h: (y1 - y0).max(0.0) }
    }
}

/// Inherited CSS state.
#[derive(Clone, Debug)]
struct Ctx {
    size: f64,
    family: Family,
    bold: bool,
    italic: bool,
    color: Option<Rc<str>>,
    /// `text-align`: 0 left, 0.5 centre, 1 right.
    align: f64,
    /// The containing block for absolutely positioned descendants.
    cb: Rect,
    /// The intersection of `overflow: hidden` ancestors.
    clip: Option<Rect>,
    /// `text-shadow` (`\pmb`).
    shadow: bool,
    /// `.delimsizing.mult .delim-sizeN > span`: the family for children.
    child_family: Option<Family>,
    /// `line-height` as a factor of the font size (`.katex`: 1.2).
    line_height: f64,
}

/// `.katex-sizing.reset-sizeN.sizeM` and `.fontsize-ensurer` multipliers.
const SIZES: [f64; 11] = [0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.2, 1.44, 1.728, 2.074, 2.488];

fn size_index(class: &str, prefix: &str) -> Option<usize> {
    class.strip_prefix(prefix).and_then(|n| n.parse::<usize>().ok()).filter(|n| (1..=11).contains(n))
}

impl Ctx {
    /// The inherited state for an element with `classes` and `style`.
    fn child(&self, classes: &[&str], style: Option<&crate::dom::CssStyle>) -> Ctx {
        let mut c = self.clone();
        let has = |name: &str| classes.contains(&name);
        if let Some(f) = c.child_family.take() {
            c.family = f;
        }
        if has("delim-size1") {
            c.child_family = Some(Family::Size1);
        } else if has("delim-size4") {
            c.child_family = Some(Family::Size4);
        }
        if has("katex-sizing") || has("fontsize-ensurer") {
            let reset = classes.iter().find_map(|c| size_index(c, "reset-size"));
            let size = classes.iter().find_map(|c| if c.starts_with("size") { size_index(c, "size") } else { None });
            if let (Some(r), Some(s)) = (reset, size) {
                // katex.css rounds these ratios to ten places.
                let ratio = SIZES[s - 1] / SIZES[r - 1];
                c.size *= (ratio * 1e10).round() / 1e10;
            }
        }
        // Font rules, in katex.css order.
        let rules: [(&[&str], Option<Family>, Option<bool>, Option<bool>); 18] = [
            (&["textbf"], None, Some(true), None),
            (&["textit"], None, None, Some(true)),
            (&["textrm"], Some(Family::Main), None, None),
            (&["textsf"], Some(Family::SansSerif), None, None),
            (&["texttt"], Some(Family::Typewriter), None, None),
            (&["mathnormal"], Some(Family::Math), None, Some(true)),
            (&["mathit"], Some(Family::Main), None, Some(true)),
            (&["mathrm"], None, None, Some(false)),
            (&["mathbf"], Some(Family::Main), Some(true), None),
            (&["boldsymbol"], Some(Family::Math), Some(true), Some(true)),
            (&["amsrm", "mathbb", "textbb"], Some(Family::Ams), None, None),
            (&["mathcal"], Some(Family::Caligraphic), None, None),
            (&["mathfrak", "textfrak"], Some(Family::Fraktur), None, None),
            (&["mathboldfrak", "textboldfrak"], Some(Family::Fraktur), Some(true), None),
            (&["mathtt"], Some(Family::Typewriter), None, None),
            (&["mathscr", "textscr"], Some(Family::Script), None, None),
            (&["mathsf", "textsf", "mathboldsf", "textboldsf", "mathsfit", "mathitsf", "textitsf"], Some(Family::SansSerif), None, None),
            (&["mainrm"], Some(Family::Main), None, Some(false)),
        ];
        for (names, family, bold, italic) in rules {
            if names.iter().any(|n| has(n)) {
                if let Some(f) = family {
                    c.family = f;
                }
                if let Some(b) = bold {
                    c.bold = b;
                }
                if let Some(i) = italic {
                    c.italic = i;
                }
            }
        }
        if has("mathboldsf") || has("textboldsf") {
            c.bold = true;
        }
        if has("mathsfit") || has("mathitsf") || has("textitsf") {
            c.italic = true;
        }
        // Higher-specificity rules: sized delimiters and big operators.
        if has("delimsizing") {
            for (i, f) in [Family::Size1, Family::Size2, Family::Size3, Family::Size4].into_iter().enumerate() {
                if has(["size1", "size2", "size3", "size4"][i]) {
                    c.family = f;
                }
            }
        }
        if has("op-symbol") {
            if has("small-op") {
                c.family = Family::Size1;
            }
            if has("large-op") {
                c.family = Family::Size2;
            }
        }
        // Text alignment. `.mfrac > span > span`, `.op-limits > .vlist-t` and
        // `.katex-accent > .vlist-t` centre, and inherit like the rest.
        if has("mfrac") || has("op-limits") || has("katex-accent") {
            c.align = 0.5;
        }
        if has("msupsub") || has("svg-align") || has("col-align-l") {
            c.align = 0.0;
        }
        if has("x-arrow") || has("mover") || has("munder") || has("col-align-c") {
            c.align = 0.5;
        }
        if has("col-align-r") {
            c.align = 1.0;
        }
        if has("katex-smash") {
            c.line_height = 0.0;
        }
        if let Some(style) = style {
            if let Some(color) = style.get(Prop::Color).and_then(CssValue::raw) {
                c.color = Some(color.into());
            }
            if style.get(Prop::TextShadow).is_some() {
                c.shadow = true;
            }
        }
        c
    }

    /// The face Chromium's font matching picks for this family, weight and style.
    fn face(&self) -> Face {
        use Face::*;
        match self.family {
            Family::Main => match (self.bold, self.italic) {
                (false, false) => MainRegular,
                (true, false) => MainBold,
                (false, true) => MainItalic,
                (true, true) => MainBoldItalic,
            },
            Family::Math => {
                if self.bold {
                    MathBoldItalic
                } else {
                    MathItalic
                }
            }
            Family::Ams => AMSRegular,
            Family::Caligraphic => {
                if self.bold {
                    CaligraphicBold
                } else {
                    CaligraphicRegular
                }
            }
            Family::Fraktur => {
                if self.bold {
                    FrakturBold
                } else {
                    FrakturRegular
                }
            }
            Family::SansSerif => match (self.bold, self.italic) {
                (true, _) => SansSerifBold,
                (false, true) => SansSerifItalic,
                (false, false) => SansSerifRegular,
            },
            Family::Script => ScriptRegular,
            Family::Typewriter => TypewriterRegular,
            Family::Size1 => Size1Regular,
            Family::Size2 => Size2Regular,
            Family::Size3 => Size3Regular,
            Family::Size4 => Size4Regular,
        }
    }

    fn em(&self, n: f64) -> f64 {
        n * self.size
    }
}

/// How a box takes part in its parent's flow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flow {
    /// `display: inline` (or a bare text node).
    Inline,
    /// An inline-block: `.vlist > span > span`, `.mspace`, struts, rules, …
    InlineBlock,
}

/// Classes that make a span an inline-block (or similar atomic inline).
fn atomic_class(classes: &[&str]) -> bool {
    classes.iter().any(|c| {
        matches!(
            *c,
            "katex-base"
                | "katex-strut"
                | "mspace"
                | "nulldelimiter"
                | "frac-line"
                | "overline-line"
                | "underline-line"
                | "katex-hline"
                | "katex-hdashline"
                | "katex-rule"
                | "vertical-separator"
                | "arraycolsep"
                | "reflectbox"
                | "cd-vert-arrow"
                | "katex-vbox"
                | "katex-thinbox"
                | "katex-overlay"
                | "katex-stretchy"
        )
    })
}

/// Horizontal box edges: margin, border and padding, px.
#[derive(Default, Clone, Copy)]
struct Edges {
    margin_left: f64,
    margin_right: f64,
    border_left: f64,
    border_right: f64,
    padding_left: f64,
    padding_right: f64,
}

impl Edges {
    fn left(&self) -> f64 {
        self.margin_left + self.border_left + self.padding_left
    }
    fn right(&self) -> f64 {
        self.margin_right + self.border_right + self.padding_right
    }
}

fn em_of(v: Option<&CssValue>) -> Option<f64> {
    v.and_then(CssValue::em)
}

/// `0 -0.02em` (the array separator's `margin`): the horizontal part.
fn margin_shorthand_x(v: &CssValue) -> Option<f64> {
    let raw = v.raw()?;
    let parts: Vec<&str> = raw.split_whitespace().collect();
    let x = if parts.len() >= 2 { parts[1] } else { parts.first()? };
    if x == "0" { Some(0.0) } else { x.strip_suffix("em")?.parse().ok() }
}

fn edges(span: &Span, ctx: &Ctx, atomic: bool) -> Edges {
    let has = |n: &str| span.has_class(n);
    let s = &span.style;
    let mut e = Edges::default();
    if let Some(m) = s.get(Prop::Margin).and_then(margin_shorthand_x) {
        e.margin_left = ctx.em(m);
        e.margin_right = ctx.em(m);
    }
    if let Some(m) = em_of(s.get(Prop::MarginLeft)) {
        e.margin_left = ctx.em(m);
    }
    if let Some(m) = em_of(s.get(Prop::MarginRight)) {
        e.margin_right = ctx.em(m);
    }
    if has("vlist-t2") {
        e.margin_right = -2.0;
    }
    if has("katex-root") {
        e.margin_left = ctx.em(0.2777777778);
        e.margin_right = ctx.em(-0.5555555556);
    }
    if has("cancel-lap") {
        e.margin_left = ctx.em(-0.2);
        e.margin_right = ctx.em(-0.2);
    }
    if has("angl") {
        e.margin_right = ctx.em(0.03889);
    }
    let (pl, pr) = if has("x-arrow-pad") {
        (0.5, 0.5)
    } else if has("cd-arrow-pad") {
        (0.27778, 0.55556)
    } else if has("boxpad") {
        (0.3, 0.3)
    } else if has("cancel-pad") {
        (0.2, 0.2)
    } else if has("anglpad") {
        (0.03889, 0.03889)
    } else {
        (0.0, 0.0)
    };
    e.padding_left = ctx.em(pl);
    e.padding_right = ctx.em(pr);
    if let Some(p) = em_of(s.get(Prop::PaddingLeft)) {
        e.padding_left = ctx.em(p);
    }
    if atomic {
        if let Some(b) = border_right(span, ctx) {
            e.border_right = b;
        }
        if has("fbox") || has("fcolorbox") || s.get(Prop::BorderWidth).is_some() {
            let b = border_width(span, ctx);
            e.border_left = b;
            e.border_right = b;
        }
    }
    e
}

/// Chromium snaps border widths to device pixels; layout uses CSS px, where
/// a non-zero border is at least one device pixel. Device scale 2 assumed.
fn snap_border(px: f64) -> f64 {
    if px <= 0.0 { 0.0 } else { ((px * 2.0).floor().max(1.0)) / 2.0 }
}

fn border_width(span: &Span, ctx: &Ctx) -> f64 {
    let w =
        em_of(span.style.get(Prop::BorderWidth)).unwrap_or(if span.has_class("fbox") || span.has_class("fcolorbox") { 0.04 } else { 0.0 });
    snap_border(ctx.em(w))
}

fn border_right(span: &Span, ctx: &Ctx) -> Option<f64> {
    if let Some(w) = em_of(span.style.get(Prop::BorderRightWidth)) {
        return Some(snap_border(ctx.em(w.max(0.0))));
    }
    if span.has_class("angl") {
        return Some(snap_border(ctx.em(0.049)));
    }
    None
}

struct Layout<'a> {
    out: MathLayout,
    widths: HashMap<usize, f64>,
    fallback: Option<FallbackMeasure<'a>>,
    equation: usize,
    dpr: f64,
}

fn key(node: &DomNode) -> usize {
    node as *const DomNode as usize
}

impl Layout<'_> {
    fn root(&mut self, node: &DomNode, ctx: &Ctx, options: &LayoutOptions) {
        let DomNode::Span(outer) = node else { return };
        let display = outer.has_class("katex-display");
        let katex = if display { outer.children.first().and_then(DomNode::as_span) } else { Some(outer) };
        let Some(katex) = katex else { return };
        let Some(html) = katex.children.iter().filter_map(DomNode::as_span).find(|s| s.has_class("katex-html")) else { return };
        let ctx = ctx.child(&katex.classes, Some(&katex.style));

        // Lines split at top-level `katex-newline`s.
        let mut lines: Vec<Vec<&DomNode>> = vec![vec![]];
        let mut gaps = vec![];
        let mut tags = vec![];
        for child in &html.children {
            if child.has_class("katex-newline") {
                gaps.push(child.as_span().and_then(|s| em_of(s.style.get(Prop::MarginTop))).map_or(0.0, |m| ctx.em(m)));
                lines.push(vec![]);
            } else if child.has_class("katex-tag") {
                tags.push(child);
            } else {
                lines.last_mut().unwrap().push(child);
            }
        }
        let widths: Vec<f64> = lines.iter().map(|line| line.iter().map(|n| self.width(n, &ctx, Flow::InlineBlock)).sum()).collect();
        let content_width = widths.iter().copied().fold(0.0, f64::max);
        let container = if display { options.display_width.unwrap_or(content_width) } else { content_width };
        // Each line box: the `.katex` strut and the bases' boxes (CSS 2.1 §10.8).
        let strut = self.strut(&ctx);
        let mut baseline = 0.0;
        let (mut height, mut depth) = (0.0f64, 0.0f64);
        for (i, line) in lines.iter().enumerate() {
            let (mut h, mut d) = (0.0f64, 0.0f64);
            let (mut line_a, mut line_d) = strut;
            for n in line {
                h = h.max(ctx.em(n.height()));
                d = d.max(ctx.em(n.depth()));
                let (a, b) = self.extent(n, &ctx, Flow::InlineBlock);
                line_a = line_a.max(a);
                line_d = line_d.max(b);
            }
            if i > 0 {
                baseline += gaps[i - 1] + line_a;
            }
            let start = if display { ((container - widths[i]) * 0.5).max(0.0) } else { 0.0 };
            let mut x = start;
            for n in line {
                x += self.place(n, &ctx, x, baseline, None, Flow::InlineBlock);
            }
            if i == 0 {
                height = h;
                self.out.line_ascent = line_a;
            }
            depth = baseline + d;
            self.out.line_descent = baseline + line_d;
            baseline += line_d;
        }
        for tag in tags {
            let w = self.width(tag, &ctx, Flow::InlineBlock);
            self.place(tag, &ctx, container - w, 0.0, None, Flow::InlineBlock);
        }
        self.out.width = if display { container } else { content_width };
        self.out.height = height;
        self.out.depth = depth;
    }

    /// An inline box's extent above and below the baseline: the font's
    /// ascent and descent rounded to device pixels, plus half-leading floored
    /// to them (LayoutNG `FontHeight::AddLeading`).
    fn strut(&self, ctx: &Ctx) -> (f64, f64) {
        let Some(m) = ctx.face().metrics() else { return (0.0, 0.0) };
        let dpr = self.dpr;
        let a = (m.ascent * ctx.size * dpr).round();
        let d = (m.descent * ctx.size * dpr).round();
        let lh = (ctx.line_height * ctx.size * dpr * 64.0).round() / 64.0;
        let half = (((lh - (a + d)) / 2.0) * 64.0).floor() / 64.0;
        let asc = a + half.floor();
        ((asc) / dpr, (lh - asc) / dpr)
    }

    /// What a node adds to its line box: (above, below) the baseline, px.
    fn extent(&mut self, node: &DomNode, ctx: &Ctx, flow: Flow) -> (f64, f64) {
        match node {
            DomNode::Symbol(s) => {
                if s.classes.is_empty() && s.style.is_empty() && s.italic <= 0.0 {
                    (0.0, 0.0)
                } else {
                    self.strut(&ctx.child(&s.classes, Some(&s.style)))
                }
            }
            DomNode::Fragment(f) => f.children.iter().fold((0.0, 0.0), |acc, c| {
                let e = self.extent(c, ctx, Flow::Inline);
                (acc.0.max(e.0), acc.1.max(e.1))
            }),
            DomNode::Svg(_) => (0.0, 0.0),
            DomNode::Span(span) => {
                let c = ctx.child(&span.classes, Some(&span.style));
                let atomic = flow == Flow::InlineBlock || atomic_class(&span.classes);
                let va = em_of(span.style.get(Prop::VerticalAlign)).map_or(0.0, |v| c.em(v));
                if span.has_class("vlist-t") {
                    let rows: Vec<&Span> = span.children.iter().filter_map(DomNode::as_span).collect();
                    let cell_h = |row: Option<&&Span>| {
                        row.and_then(|r| r.children.first())
                            .and_then(DomNode::as_span)
                            .and_then(|v| em_of(v.style.get(Prop::Height)))
                            .map_or(0.0, |h| c.em(h).max(0.0))
                    };
                    let mut above = cell_h(rows.first());
                    if rows.len() == 2 {
                        // The 1px `vlist-s` cell's line box.
                        let mut s = c.clone();
                        s.size = 1.0;
                        let (a, b) = self.strut(&s);
                        above = above.max(a + b);
                    }
                    return (above, cell_h(rows.get(1)));
                }
                if atomic {
                    if let Some(h) = em_of(span.style.get(Prop::Height)).map(|h| c.em(h)) {
                        return (h + va, -va);
                    }
                    if span.has_class("katex-rule") {
                        let bt = snap_border(em_of(span.style.get(Prop::BorderTopWidth)).map_or(0.0, |b| c.em(b.max(0.0))));
                        return (1.0 + bt + va, -va);
                    }
                    let empty = span.children.iter().all(|ch| matches!(ch, DomNode::Svg(_)) || self.is_out_of_flow(ch, span));
                    if empty {
                        return (va, -va);
                    }
                }
                let mut e = if atomic || !span.children.is_empty() || true { self.strut(&c) } else { (0.0, 0.0) };
                for child in &span.children {
                    if self.is_out_of_flow(child, span) {
                        continue;
                    }
                    let (a, b) = self.extent(child, &c, Flow::Inline);
                    e.0 = e.0.max(a);
                    e.1 = e.1.max(b);
                }
                (e.0 + va, e.1 - va)
            }
        }
    }

    /// The advance of a node (its margin box width), px.
    fn width(&mut self, node: &DomNode, ctx: &Ctx, flow: Flow) -> f64 {
        let k = key(node);
        if let Some(w) = self.widths.get(&k) {
            return *w;
        }
        let w = match node {
            DomNode::Symbol(s) => self.symbol_width(s, ctx),
            DomNode::Fragment(f) => f.children.iter().map(|c| self.width(c, ctx, Flow::Inline)).sum(),
            DomNode::Svg(_) => 0.0,
            DomNode::Span(span) => self.span_width(span, ctx, flow, None),
        };
        self.widths.insert(k, w);
        w
    }

    fn text_advances(&self, text: &str, face: Face, size: f64) -> Vec<f64> {
        let metrics = face.metrics();
        text.chars()
            .map(|c| match metrics.and_then(|m| m.advance(c)) {
                Some(a) => a * size,
                None => match self.fallback {
                    Some(f) => f(&c.to_string(), face, size),
                    None => {
                        crate::font_metrics::get_character_metrics(&c.to_string(), face.name(), crate::parse_node::Mode::Text)
                            .map_or(0.0, |m| m.width)
                            * size
                    }
                },
            })
            .collect()
    }

    fn symbol_width(&self, s: &SymbolNode, ctx: &Ctx) -> f64 {
        let ctx = ctx.child(&s.classes, Some(&s.style));
        let text: f64 = self.text_advances(&s.text, ctx.face(), ctx.size).iter().sum();
        let mut margin = if s.italic > 0.0 { ctx.em(crate::units::make_em(s.italic)) } else { 0.0 };
        if let Some(m) = em_of(s.style.get(Prop::MarginRight)) {
            margin = ctx.em(m);
        }
        let ml = em_of(s.style.get(Prop::MarginLeft)).map_or(0.0, |m| ctx.em(m));
        text + margin + ml
    }

    /// A span's width; `avail` resolves percentage widths.
    fn span_width(&mut self, span: &Span, parent: &Ctx, flow: Flow, avail: Option<f64>) -> f64 {
        let ctx = parent.child(&span.classes, Some(&span.style));
        let atomic = flow == Flow::InlineBlock || atomic_class(&span.classes);
        let e = edges(span, &ctx, atomic);
        if span.has_class("vlist-t") {
            return e.margin_left + self.vlist_cell_width(span, &ctx) + if span.has_class("vlist-t2") { 2.0 } else { 0.0 } + e.margin_right;
        }
        // An atomic box's shrink-to-fit width can't be negative.
        let content = self.content_width(span, &ctx, atomic);
        let content = if atomic { content.max(0.0) } else { content };
        let inner = match self.box_width(span, &ctx, atomic, avail) {
            Some(w) => w,
            None => content,
        };
        let inner = match self.min_width(span, &ctx, atomic) {
            Some(m) => inner.max(m),
            None => inner,
        };
        e.left() + inner + e.right()
    }

    /// Width of the in-flow content.
    fn content_width(&mut self, span: &Span, ctx: &Ctx, _atomic: bool) -> f64 {
        if is_zero_width_container(span) {
            return 0.0;
        }
        let mut w = 0.0;
        for child in &span.children {
            if self.is_out_of_flow(child, span) {
                continue;
            }
            w += self.width(child, ctx, Flow::Inline);
        }
        w
    }

    fn is_out_of_flow(&self, child: &DomNode, parent: &Span) -> bool {
        match child {
            DomNode::Svg(_) => true,
            DomNode::Span(s) => {
                s.has_class("katex-inner") && (parent.has_class("llap") || parent.has_class("rlap") || parent.has_class("clap"))
                    || s.has_class("halfarrow-left")
                    || s.has_class("halfarrow-right")
                    || s.has_class("brace-left")
                    || s.has_class("brace-center")
                    || s.has_class("brace-right")
                    || s.has_class("cd-label-left")
                    || s.has_class("cd-label-right")
            }
            _ => false,
        }
    }

    /// An explicit content width (`width` style or class rules), if any.
    fn box_width(&mut self, span: &Span, ctx: &Ctx, atomic: bool, avail: Option<f64>) -> Option<f64> {
        if !atomic {
            return None;
        }
        let has = |n: &str| span.has_class(n);
        if has("nulldelimiter") {
            return Some(ctx.em(0.12));
        }
        if has("katex-thinbox") || has("llap") || has("rlap") || has("clap") {
            return Some(0.0);
        }
        if has("accent-body") && !has("accent-full") {
            return Some(0.0);
        }
        if let Some(w) = span.style.get(Prop::Width) {
            if let Some(em) = w.em() {
                return Some(ctx.em(em));
            }
            if let Some(raw) = w.raw()
                && let Some(rest) = raw.strip_prefix("calc(100% - ")
                && let Some(em) = rest.strip_suffix("em)").and_then(|n| n.parse::<f64>().ok())
            {
                return avail.map(|a| a - ctx.em(em));
            }
        }
        let percent = has("hide-tail")
            || has("katex-stretchy")
            || has("frac-line")
            || has("overline-line")
            || has("underline-line")
            || has("katex-hline")
            || has("katex-hdashline");
        if percent {
            return avail.map(|a| a - border_extra(span, ctx));
        }
        None
    }

    fn min_width(&self, span: &Span, ctx: &Ctx, atomic: bool) -> Option<f64> {
        if !atomic {
            return None;
        }
        if let Some(m) = em_of(span.style.get(Prop::MinWidth)) {
            return Some(ctx.em(m) - border_extra(span, ctx));
        }
        if span.has_class("vertical-separator") {
            return Some(1.0);
        }
        if span.has_class("vlist-s") {
            return Some(2.0);
        }
        None
    }

    /// The width of a vlist's main cell: the widest row.
    fn vlist_cell_width(&mut self, table: &Span, ctx: &Ctx) -> f64 {
        let Some(vlist) = vlist_cell(table) else { return 0.0 };
        let vctx = ctx.child(&vlist.classes, Some(&vlist.style));
        let mut w: f64 = 0.0;
        for wrapper in vlist.children.iter().filter_map(DomNode::as_span) {
            let wctx = vctx.child(&wrapper.classes, Some(&wrapper.style));
            let ml = em_of(wrapper.style.get(Prop::MarginLeft)).map_or(0.0, |m| wctx.em(m));
            let mr = em_of(wrapper.style.get(Prop::MarginRight)).map_or(0.0, |m| wctx.em(m));
            let elem = wrapper.children.get(1);
            let ew = elem.map_or(0.0, |e| self.width(e, &wctx, Flow::InlineBlock));
            w = w.max(ml + ew + mr);
        }
        w
    }

    /// Places a node with its margin box's left edge at `x` and its baseline
    /// at `y`; returns its advance.
    fn place(&mut self, node: &DomNode, ctx: &Ctx, x: f64, y: f64, avail: Option<f64>, flow: Flow) -> f64 {
        match node {
            DomNode::Symbol(s) => self.place_symbol(s, ctx, x, y),
            DomNode::Fragment(f) => {
                let mut pen = x;
                for child in &f.children {
                    pen += self.place(child, ctx, pen, y, None, Flow::Inline);
                }
                pen - x
            }
            DomNode::Svg(_) => 0.0,
            DomNode::Span(span) => self.place_span(span, ctx, x, y, avail, flow),
        }
    }

    fn place_symbol(&mut self, s: &SymbolNode, parent: &Ctx, x: f64, y: f64) -> f64 {
        let ctx = parent.child(&s.classes, Some(&s.style));
        let (dx, dy) = relative_offset(&s.style, &ctx);
        let ml = em_of(s.style.get(Prop::MarginLeft)).map_or(0.0, |m| ctx.em(m));
        let advances = self.text_advances(&s.text, ctx.face(), ctx.size);
        let text_width: f64 = advances.iter().sum();
        if ctx.color.as_deref() != Some("transparent") && !s.text.is_empty() {
            let glyph = Glyph {
                face: ctx.face(),
                text: s.text.clone(),
                size: ctx.size,
                x: x + ml + dx,
                y: y + dy,
                advances,
                color: ctx.color.clone(),
                synthetic: false,
            };
            if ctx.shadow {
                // `text-shadow: 0.02em 0.01em 0.04px`.
                let mut shadow = glyph.clone();
                shadow.x += ctx.em(0.02);
                shadow.y += ctx.em(0.01);
                shadow.synthetic = true;
                self.out.glyphs.push(shadow);
            }
            self.out.glyphs.push(glyph);
        }
        let mut margin = if s.italic > 0.0 { ctx.em(crate::units::make_em(s.italic)) } else { 0.0 };
        if let Some(m) = em_of(s.style.get(Prop::MarginRight)) {
            margin = ctx.em(m);
        }
        ml + text_width + margin
    }

    fn place_span(&mut self, span: &Span, parent: &Ctx, x: f64, y: f64, avail: Option<f64>, flow: Flow) -> f64 {
        let mut ctx = parent.child(&span.classes, Some(&span.style));
        let atomic = flow == Flow::InlineBlock || atomic_class(&span.classes);
        let e = edges(span, &ctx, atomic);
        let width = self.span_width(span, parent, flow, avail);
        let (dx, dy) = relative_offset(&span.style, &ctx);
        let (x, y) = (x + dx, y + dy);
        let has = |n: &str| span.has_class(n);
        let border_x = x + e.margin_left;
        let content_x = x + e.left();
        let inner_w = width - e.left() - e.right();

        // Vertical-align on atomic boxes: positive raises.
        let va = em_of(span.style.get(Prop::VerticalAlign)).map_or(0.0, |v| ctx.em(v));
        let y = y - va;

        if has("vlist-t") {
            self.place_vlist(span, &ctx, content_x - e.padding_left - e.border_left, y);
            return width;
        }

        // The box: borders, backgrounds and its containing-block role.
        let height = em_of(span.style.get(Prop::Height)).map(|h| ctx.em(h));
        let positioned = is_positioned(span);
        if atomic {
            self.paint_box(span, &ctx, border_x, y, width - e.margin_left - e.margin_right, height);
        }
        if positioned && atomic {
            let h = height.unwrap_or(ctx.em(span.height + span.depth));
            ctx.cb = Rect { x: border_x, y: y - h, w: width - e.margin_left - e.margin_right, h };
        }
        if atomic && (has("hide-tail") || has("katex-stretchy")) {
            let h = height.unwrap_or(0.0);
            let r = Rect { x: border_x, y: y - h, w: width - e.margin_left - e.margin_right, h };
            ctx.clip = Some(ctx.clip.map_or(r, |c| c.intersect(r)));
        }

        // Lap boxes position their inner content absolutely.
        if has("llap") || has("rlap") || has("clap") {
            for child in &span.children {
                if child.has_class("katex-inner") {
                    let w = self.width(child, &ctx, Flow::InlineBlock);
                    let at = if has("llap") {
                        x - w
                    } else if has("clap") {
                        // `.clap > .katex-inner > span { margin-left: -50% }`.
                        x - w / 2.0
                    } else {
                        x
                    };
                    let inner = child.as_span().unwrap();
                    let ictx = ctx.child(&inner.classes, Some(&inner.style));
                    let mut pen = at;
                    for c in &inner.children {
                        pen += self.place(c, &ictx, pen, y, None, Flow::Inline);
                    }
                }
            }
            return width;
        }

        // Stretchy SVG parts (`halfarrow-*`, `brace-*`): absolute, in percent.
        if has("katex-stretchy") && span.children.iter().any(|c| matches!(c, DomNode::Span(_))) {
            let h = height.unwrap_or(0.0);
            let top = y - h;
            for child in span.children.iter().filter_map(DomNode::as_span) {
                let (left, frac) = if child.has_class("halfarrow-left") {
                    (Some(0.0), 0.502)
                } else if child.has_class("halfarrow-right") {
                    (None, 0.502)
                } else if child.has_class("brace-left") {
                    (Some(0.0), 0.251)
                } else if child.has_class("brace-center") {
                    (Some(0.25), 0.5)
                } else {
                    (None, 0.251)
                };
                let w = inner_w * frac;
                let px = match left {
                    Some(l) => content_x + inner_w * l,
                    None => content_x + inner_w - w,
                };
                let ch = em_of(child.style.get(Prop::Height)).map_or(h, |v| ctx.em(v));
                let r = Rect { x: px, y: top, w, h: ch };
                let mut cctx = ctx.child(&child.classes, Some(&child.style));
                cctx.clip = Some(ctx.clip.map_or(r, |c| c.intersect(r)));
                cctx.cb = r;
                for svg in &child.children {
                    if let DomNode::Svg(svg) = svg {
                        self.place_svg(svg, &cctx, r, Some(ch));
                    }
                }
            }
            return width;
        }

        // SVG children: absolutely positioned at the content box's top-left.
        let box_h = height.unwrap_or(0.0);
        for child in &span.children {
            if let DomNode::Svg(svg) = child {
                let top = y - box_h;
                let cb = if positioned && atomic { ctx.cb } else { parent.cb };
                // Width 100% of the containing block; left at the static position.
                let w = svg_style_width(svg).map_or(cb.w, |w| ctx.em(w));
                let r = Rect { x: content_x, y: top, w, h: box_h };
                self.place_svg(svg, &ctx, r, height);
            }
        }

        // In-flow children.
        let content = if is_zero_width_container(span) { 0.0 } else { self.content_width(span, &ctx, atomic) };
        let mut pen = content_x;
        if atomic && inner_w > content {
            pen += (inner_w - content) * ctx.align;
        }
        if has("reflectbox") {
            // `transform: scaleX(-1)`: mirror about the box centre.
            let start = self.out.glyphs.len();
            for child in &span.children {
                pen += self.place(child, &ctx, pen, y, None, Flow::Inline);
            }
            let centre = content_x + inner_w / 2.0;
            for g in &mut self.out.glyphs[start..] {
                let w = g.width();
                g.x = 2.0 * centre - g.x - w;
                g.advances.reverse();
                g.text = g.text.chars().rev().collect();
            }
            return width;
        }
        if has("cd-vert-arrow") {
            self.place_cd_labels(span, &ctx, content_x, y, inner_w);
        }
        for child in &span.children {
            if self.is_out_of_flow(child, span) || matches!(child, DomNode::Svg(_)) {
                continue;
            }
            if child.has_class("eqn-num") {
                pen += self.place_eqn_num(child, &ctx, pen, y);
                continue;
            }
            pen += self.place(child, &ctx, pen, y, None, Flow::Inline);
        }
        if has("eqn-num") && span.children.is_empty() {
            self.place_eqn_num(&DomNode::Span(span.clone()), parent, x, y);
        }
        width
    }

    /// `{CD}` arrow labels: `position: absolute` in the `cd-vert-arrow`,
    /// `right` (or `left`) `calc(50% + 0.3em)`, with KaTeX's `bottom` offset.
    fn place_cd_labels(&mut self, arrow: &Span, ctx: &Ctx, x: f64, y: f64, w: f64) {
        let (_, below) = self.extent(&DomNode::Span(arrow.clone()), &ctx.clone(), Flow::InlineBlock);
        let cb_bottom = y + below;
        for child in &arrow.children {
            let Some(label) = child.as_span() else { continue };
            let left = label.has_class("cd-label-left");
            if !left && !label.has_class("cd-label-right") {
                continue;
            }
            let lctx = ctx.child(&label.classes, Some(&label.style));
            let lw = self.span_width(label, ctx, Flow::InlineBlock, None);
            let lx = if left { x + w - (w / 2.0 + lctx.em(0.3)) - lw } else { x + w / 2.0 + lctx.em(0.3) };
            let bottom = em_of(label.style.get(Prop::Bottom)).map_or(0.0, |b| lctx.em(b));
            let mut inner = label.clone();
            inner.style.0.retain(|(p, _)| *p != Prop::Bottom);
            let (_, ldesc) = self.extent(&DomNode::Span(inner.clone()), ctx, Flow::InlineBlock);
            let baseline = cb_bottom - bottom - ldesc;
            self.place_span(&inner, ctx, lx, baseline, None, Flow::InlineBlock);
        }
    }

    /// `.eqn-num::before { content: "(" counter(katexEqnNo) ")" }`.
    fn place_eqn_num(&mut self, node: &DomNode, parent: &Ctx, x: f64, y: f64) -> f64 {
        let ctx = match node {
            DomNode::Span(s) => parent.child(&s.classes, Some(&s.style)),
            _ => parent.clone(),
        };
        let text = format!("({})", self.equation);
        self.equation += 1;
        let face = ctx.face();
        let advances = self.text_advances(&text, face, ctx.size);
        let w = advances.iter().sum();
        self.out.glyphs.push(Glyph { face, text, size: ctx.size, x, y, advances, color: ctx.color.clone(), synthetic: true });
        w
    }

    /// Borders and backgrounds of an atomic box whose border box starts at
    /// `x` and whose bottom sits on baseline `y` (no in-flow line boxes) or
    /// whose explicit `height` sets its top.
    fn paint_box(&mut self, span: &Span, ctx: &Ctx, x: f64, y: f64, w: f64, height: Option<f64>) {
        let has = |n: &str| span.has_class(n);
        let s = &span.style;
        let color = s.get(Prop::BorderColor).and_then(CssValue::raw).map(Rc::from).or_else(|| ctx.color.clone());
        let line = has("frac-line") || has("overline-line") || has("underline-line") || has("katex-hline") || has("katex-hdashline");
        if (line || has("katex-sout")) && w > 0.01 {
            // Border-bottom under a 1px min-height content box; the box's
            // bottom margin edge is the baseline.
            let bw = em_of(s.get(Prop::BorderBottomWidth)).map_or(if has("katex-sout") { ctx.em(0.08) } else { 0.0 }, |b| ctx.em(b));
            let bw = snap_border(bw);
            self.out.rules.push(Rule { x, y: y - bw, width: w, height: bw, color, dashed: has("katex-hdashline") });
            return;
        }
        if has("katex-rule") {
            let bw = snap_border(em_of(s.get(Prop::BorderRightWidth)).map_or(0.0, |b| ctx.em(b.max(0.0))));
            let bt = snap_border(em_of(s.get(Prop::BorderTopWidth)).map_or(0.0, |b| ctx.em(b.max(0.0))));
            // Border-top and border-right around an empty, 1px-tall
            // (min-height) content box.
            let h = bt + 1.0;
            if bt > 0.0 && bw > 0.0 {
                self.out.rules.push(Rule { x, y: y - h, width: bw, height: bt, color: color.clone(), dashed: false });
            }
            if bw > 0.0 {
                self.out.rules.push(Rule { x, y: y - h, width: bw, height: h, color, dashed: false });
            }
            return;
        }
        if has("vertical-separator") {
            let bw = border_right(span, ctx).unwrap_or(0.0);
            let h = height.unwrap_or(0.0);
            let dashed = s.get(Prop::BorderRightStyle).and_then(CssValue::raw) == Some("dashed");
            // Border-right after a 1px (min-width) content box.
            self.out.rules.push(Rule { x: x + 1.0, y: y - h, width: bw, height: h, color, dashed });
            return;
        }
        if has("fbox")
            || has("fcolorbox")
            || has("colorbox")
            || has("angl")
            || s.get(Prop::BorderWidth).is_some()
            || s.get(Prop::BackgroundColor).is_some()
        {
            let h = height.unwrap_or(0.0);
            let top = y - h;
            if let Some(bg) = s.get(Prop::BackgroundColor).and_then(CssValue::raw) {
                self.out.backgrounds.push(Rule { x, y: top, width: w, height: h, color: Some(bg.into()), dashed: false });
            }
            if has("angl") {
                let bt = snap_border(em_of(s.get(Prop::BorderTopWidth)).map_or(ctx.em(0.049), |b| ctx.em(b)));
                let br = border_right(span, ctx).unwrap_or(0.0);
                self.out.rules.push(Rule { x, y: top, width: w, height: bt, color: color.clone(), dashed: false });
                self.out.rules.push(Rule { x: x + w - br, y: top, width: br, height: h, color, dashed: false });
                return;
            }
            let has_border = has("fbox") || has("fcolorbox") || s.get(Prop::BorderWidth).is_some();
            if has_border {
                let b = border_width(span, ctx);
                if b > 0.0 {
                    self.out.rules.push(Rule { x, y: top, width: w, height: b, color: color.clone(), dashed: false });
                    self.out.rules.push(Rule { x, y: top + h - b, width: w, height: b, color: color.clone(), dashed: false });
                    self.out.rules.push(Rule { x, y: top, width: b, height: h, color: color.clone(), dashed: false });
                    self.out.rules.push(Rule { x: x + w - b, y: top, width: b, height: h, color, dashed: false });
                }
            }
        }
    }

    /// A `vlist-t`: each row's baseline is its wrapper's `top` plus the
    /// pstrut height below the cell's bottom (the table's baseline).
    fn place_vlist(&mut self, table: &Span, ctx: &Ctx, x: f64, y: f64) {
        let Some(vlist) = vlist_cell(table) else { return };
        let cell_w = self.vlist_cell_width(table, ctx);
        let mut vctx = ctx.child(&vlist.classes, Some(&vlist.style));
        // `.vlist` is position: relative.
        let vh = em_of(vlist.style.get(Prop::Height)).map_or(0.0, |h| vctx.em(h));
        vctx.cb = Rect { x, y: y - vh, w: cell_w, h: vh };
        for wrapper in vlist.children.iter().filter_map(DomNode::as_span) {
            let mut wctx = vctx.child(&wrapper.classes, Some(&wrapper.style));
            let top = em_of(wrapper.style.get(Prop::Top)).map_or(0.0, |t| wctx.em(t));
            let pstrut = wrapper
                .children
                .first()
                .and_then(DomNode::as_span)
                .and_then(|p| em_of(p.style.get(Prop::Height)))
                .map_or(0.0, |h| wctx.em(h));
            let baseline = y + top + pstrut;
            let ml = em_of(wrapper.style.get(Prop::MarginLeft)).map_or(0.0, |m| wctx.em(m));
            let mr = em_of(wrapper.style.get(Prop::MarginRight)).map_or(0.0, |m| wctx.em(m));
            let mut content_w = cell_w - ml - mr;
            if let Some(w) = wrapper.style.get(Prop::Width).and_then(CssValue::raw)
                && let Some(em) = w.strip_prefix("calc(100% - ").and_then(|r| r.strip_suffix("em)")).and_then(|n| n.parse::<f64>().ok())
            {
                content_w = cell_w - wctx.em(em);
            }
            let left = x + ml;
            // The wrapper is position: relative: the containing block for SVGs.
            wctx.cb = Rect { x: left, y: baseline - pstrut, w: content_w, h: pstrut };
            let Some(elem) = wrapper.children.get(1) else { continue };
            let ew = match elem {
                DomNode::Span(s) => self.span_width(s, &wctx, Flow::InlineBlock, Some(content_w)),
                other => self.width(other, &wctx, Flow::InlineBlock),
            };
            let offset = ((content_w - ew) * wctx.align).max(0.0);
            self.place(elem, &wctx, left + offset, baseline, Some(content_w), Flow::InlineBlock);
        }
    }

    /// Draws an `<svg>` into viewport `r` (px), honouring `viewBox` and
    /// `preserveAspectRatio`, clipped to the viewport and `ctx.clip`.
    fn place_svg(&mut self, svg: &SvgNode, ctx: &Ctx, r: Rect, height: Option<f64>) {
        let attr_len =
            |name: &str| svg.attr(name).and_then(|v| v.strip_suffix("em")).and_then(|v| v.parse::<f64>().ok()).map(|v| ctx.em(v));
        let h = height.or_else(|| attr_len("height")).unwrap_or(r.h);
        let r = Rect { h, ..r };
        let (vbx, vby, vbw, vbh) = match svg.attr("viewBox") {
            Some(vb) => {
                let v: Vec<f64> = vb.split_whitespace().filter_map(|n| n.parse().ok()).collect();
                if v.len() == 4 { (v[0], v[1], v[2], v[3]) } else { (0.0, 0.0, r.w, r.h) }
            }
            None => (0.0, 0.0, r.w, r.h),
        };
        let par = svg.attr("preserveAspectRatio").unwrap_or("xMidYMid meet");
        let (sx, sy, tx, ty) = if par == "none" {
            (r.w / vbw, r.h / vbh, r.x - vbx * r.w / vbw, r.y - vby * r.h / vbh)
        } else {
            let slice = par.contains("slice");
            let (ax, ay) = (r.w / vbw, r.h / vbh);
            let s = if slice { ax.max(ay) } else { ax.min(ay) };
            let align = par.split_whitespace().next().unwrap_or("xMidYMid");
            let fx = if align.starts_with("xMin") {
                0.0
            } else if align.starts_with("xMax") {
                1.0
            } else {
                0.5
            };
            let fy = if align.ends_with("YMin") {
                0.0
            } else if align.ends_with("YMax") {
                1.0
            } else {
                0.5
            };
            (s, s, r.x + (r.w - vbw * s) * fx - vbx * s, r.y + (r.h - vbh * s) * fy - vby * s)
        };
        let clip = ctx.clip.map_or(r, |c| c.intersect(r));
        let clip = (clip.x, clip.y, clip.w, clip.h);
        for child in &svg.children {
            match child {
                SvgChild::Path { name, alternate } => {
                    let d = alternate.as_deref().unwrap_or_else(|| crate::svg_geometry::path(name));
                    let commands = parse_path(d, |px, py| (tx + px * sx, ty + py * sy));
                    self.out.paths.push(PathItem { commands, clip, color: ctx.color.clone(), stroke: None });
                }
                SvgChild::Line { attributes } => {
                    let get = |k: &str| attributes.iter().find(|(n, _)| *n == k).map(|(_, v)| v.as_str()).unwrap_or("0");
                    let coord = |v: &str, extent: f64, origin: f64| match v.strip_suffix('%') {
                        Some(p) => origin + p.parse::<f64>().unwrap_or(0.0) / 100.0 * extent,
                        None => origin + v.parse::<f64>().unwrap_or(0.0),
                    };
                    let (x1, y1) = (coord(get("x1"), r.w, r.x), coord(get("y1"), r.h, r.y));
                    let (x2, y2) = (coord(get("x2"), r.w, r.x), coord(get("y2"), r.h, r.y));
                    let stroke = get("stroke-width").strip_suffix("em").and_then(|v| v.parse::<f64>().ok()).map(|v| ctx.em(v));
                    self.out.paths.push(PathItem {
                        commands: vec![PathCmd::MoveTo(x1, y1), PathCmd::LineTo(x2, y2)],
                        clip,
                        color: ctx.color.clone(),
                        stroke: Some(stroke.unwrap_or(1.0)),
                    });
                }
            }
        }
    }
}

/// The `vlist` cell of a `vlist-t`.
fn vlist_cell(table: &Span) -> Option<&Span> {
    table.children.first().and_then(DomNode::as_span).and_then(|row| row.children.first()).and_then(DomNode::as_span)
}

/// Boxes whose in-flow content KaTeX styles to zero width.
fn is_zero_width_container(span: &Span) -> bool {
    span.has_class("katex-thinbox")
}

/// Extra width outside the content box for border-box sizing.
fn border_extra(span: &Span, ctx: &Ctx) -> f64 {
    if span.has_class("fbox") || span.has_class("fcolorbox") || span.has_class("angl") || span.style.get(Prop::BorderWidth).is_some() {
        // box-sizing: border-box: the percentage covers the borders.
        let b = border_width(span, ctx);
        if span.has_class("angl") { border_right(span, ctx).unwrap_or(0.0) } else { 2.0 * b }
    } else {
        0.0
    }
}

fn is_positioned(span: &Span) -> bool {
    span.style.get(Prop::Position).is_some()
        || [
            "hide-tail",
            "katex-stretchy",
            "delimcenter",
            "op-symbol",
            "accent-body",
            "llap",
            "rlap",
            "clap",
            "katex-rule",
            "katex-base",
            "cd-vert-arrow",
        ]
        .iter()
        .any(|c| span.has_class(c))
}

/// `position: relative` offsets (`top`, `left`, `bottom`), px.
fn relative_offset(style: &crate::dom::CssStyle, ctx: &Ctx) -> (f64, f64) {
    let dx = em_of(style.get(Prop::Left)).map_or(0.0, |v| ctx.em(v));
    let dy = match em_of(style.get(Prop::Top)) {
        Some(t) => ctx.em(t),
        None => em_of(style.get(Prop::Bottom)).map_or(0.0, |b| -ctx.em(b)),
    };
    (dx, dy)
}

/// An svg's `style="width:…em"` attribute.
fn svg_style_width(svg: &SvgNode) -> Option<f64> {
    svg.attr("style")?.strip_prefix("width:")?.strip_suffix("em")?.parse().ok()
}

/// Parses SVG path data into absolute commands mapped through `map`.
/// Like browsers, stops at the first error (KaTeX's floor paths contain
/// a stray `MM`).
pub fn parse_path(d: &str, map: impl Fn(f64, f64) -> (f64, f64)) -> Vec<PathCmd> {
    let b = d.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    let (mut cx, mut cy) = (0.0f64, 0.0f64);
    let (mut sx, mut sy) = (0.0f64, 0.0f64);
    let mut last_ctrl: Option<(f64, f64)> = None; // for S
    let mut last_qctrl: Option<(f64, f64)> = None; // for T
    let mut cmd = 0u8;
    let skip = |i: &mut usize| {
        while *i < b.len() && (b[*i].is_ascii_whitespace() || b[*i] == b',') {
            *i += 1;
        }
    };
    let number = |i: &mut usize| -> Option<f64> {
        skip(i);
        let start = *i;
        if *i < b.len() && (b[*i] == b'-' || b[*i] == b'+') {
            *i += 1;
        }
        let mut digits = false;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
            digits = true;
        }
        if *i < b.len() && b[*i] == b'.' {
            *i += 1;
            while *i < b.len() && b[*i].is_ascii_digit() {
                *i += 1;
                digits = true;
            }
        }
        if !digits {
            *i = start;
            return None;
        }
        if *i < b.len() && (b[*i] == b'e' || b[*i] == b'E') {
            let save = *i;
            *i += 1;
            if *i < b.len() && (b[*i] == b'-' || b[*i] == b'+') {
                *i += 1;
            }
            let ds = *i;
            while *i < b.len() && b[*i].is_ascii_digit() {
                *i += 1;
            }
            if *i == ds {
                *i = save;
            }
        }
        d[start..*i].parse().ok()
    };
    loop {
        skip(&mut i);
        if i >= b.len() {
            break;
        }
        if b[i].is_ascii_alphabetic() {
            cmd = b[i];
            i += 1;
            if cmd == b'z' || cmd == b'Z' {
                out.push(PathCmd::Close);
                cx = sx;
                cy = sy;
                last_ctrl = None;
                last_qctrl = None;
                continue;
            }
        } else if cmd == 0 || cmd == b'z' || cmd == b'Z' {
            break;
        }
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { (cx, cy) } else { (0.0, 0.0) };
        macro_rules! num {
            () => {
                match number(&mut i) {
                    Some(n) => n,
                    None => break,
                }
            };
        }
        match cmd.to_ascii_uppercase() {
            b'M' => {
                let (x, y) = (num!() + ox, num!() + oy);
                cx = x;
                cy = y;
                sx = x;
                sy = y;
                let (px, py) = map(x, y);
                out.push(PathCmd::MoveTo(px, py));
                // Subsequent pairs are implicit line-tos.
                cmd = if rel { b'l' } else { b'L' };
                last_ctrl = None;
                last_qctrl = None;
            }
            b'L' => {
                let (x, y) = (num!() + ox, num!() + oy);
                cx = x;
                cy = y;
                let (px, py) = map(x, y);
                out.push(PathCmd::LineTo(px, py));
                last_ctrl = None;
                last_qctrl = None;
            }
            b'H' => {
                let x = num!() + ox;
                cx = x;
                let (px, py) = map(cx, cy);
                out.push(PathCmd::LineTo(px, py));
                last_ctrl = None;
                last_qctrl = None;
            }
            b'V' => {
                let y = num!() + oy;
                cy = y;
                let (px, py) = map(cx, cy);
                out.push(PathCmd::LineTo(px, py));
                last_ctrl = None;
                last_qctrl = None;
            }
            b'C' => {
                let (x1, y1, x2, y2, x, y) = (num!() + ox, num!() + oy, num!() + ox, num!() + oy, num!() + ox, num!() + oy);
                let (a, b2) = map(x1, y1);
                let (c, e) = map(x2, y2);
                let (f, g) = map(x, y);
                out.push(PathCmd::CubicTo(a, b2, c, e, f, g));
                last_ctrl = Some((x2, y2));
                last_qctrl = None;
                cx = x;
                cy = y;
            }
            b'S' => {
                let (x2, y2, x, y) = (num!() + ox, num!() + oy, num!() + ox, num!() + oy);
                let (x1, y1) = match last_ctrl {
                    Some((lx, ly)) => (2.0 * cx - lx, 2.0 * cy - ly),
                    None => (cx, cy),
                };
                let (a, b2) = map(x1, y1);
                let (c, e) = map(x2, y2);
                let (f, g) = map(x, y);
                out.push(PathCmd::CubicTo(a, b2, c, e, f, g));
                last_ctrl = Some((x2, y2));
                last_qctrl = None;
                cx = x;
                cy = y;
            }
            b'Q' => {
                let (x1, y1, x, y) = (num!() + ox, num!() + oy, num!() + ox, num!() + oy);
                let (a, b2) = map(x1, y1);
                let (f, g) = map(x, y);
                out.push(PathCmd::QuadTo(a, b2, f, g));
                last_qctrl = Some((x1, y1));
                last_ctrl = None;
                cx = x;
                cy = y;
            }
            b'T' => {
                let (x, y) = (num!() + ox, num!() + oy);
                let (x1, y1) = match last_qctrl {
                    Some((lx, ly)) => (2.0 * cx - lx, 2.0 * cy - ly),
                    None => (cx, cy),
                };
                let (a, b2) = map(x1, y1);
                let (f, g) = map(x, y);
                out.push(PathCmd::QuadTo(a, b2, f, g));
                last_qctrl = Some((x1, y1));
                last_ctrl = None;
                cx = x;
                cy = y;
            }
            _ => break,
        }
    }
    out
}
