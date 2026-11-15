//! `domTree.ts` and `tree.ts`: the HTML box tree KaTeX builds, with the
//! `toMarkup` serialization (used to check parity with KaTeX's own output).

use crate::options::Options;
use crate::units::{em_string, make_em};
use std::rc::Rc;

/// The `CssStyle` properties KaTeX sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prop {
    BackgroundColor,
    BorderBottomWidth,
    BorderColor,
    BorderRightStyle,
    BorderRightWidth,
    BorderTopWidth,
    BorderStyle,
    BorderWidth,
    Bottom,
    Color,
    Height,
    Left,
    Margin,
    MarginLeft,
    MarginRight,
    MarginTop,
    MinWidth,
    PaddingLeft,
    Position,
    TextShadow,
    Top,
    Width,
    VerticalAlign,
}

impl Prop {
    /// `hyphenate(key)`.
    pub fn css_name(self) -> &'static str {
        match self {
            Prop::BackgroundColor => "background-color",
            Prop::BorderBottomWidth => "border-bottom-width",
            Prop::BorderColor => "border-color",
            Prop::BorderRightStyle => "border-right-style",
            Prop::BorderRightWidth => "border-right-width",
            Prop::BorderTopWidth => "border-top-width",
            Prop::BorderStyle => "border-style",
            Prop::BorderWidth => "border-width",
            Prop::Bottom => "bottom",
            Prop::Color => "color",
            Prop::Height => "height",
            Prop::Left => "left",
            Prop::Margin => "margin",
            Prop::MarginLeft => "margin-left",
            Prop::MarginRight => "margin-right",
            Prop::MarginTop => "margin-top",
            Prop::MinWidth => "min-width",
            Prop::PaddingLeft => "padding-left",
            Prop::Position => "position",
            Prop::TextShadow => "text-shadow",
            Prop::Top => "top",
            Prop::Width => "width",
            Prop::VerticalAlign => "vertical-align",
        }
    }
}

/// A style value: a `makeEm` length (already rounded) or a literal string.
#[derive(Clone, Debug, PartialEq)]
pub enum CssValue {
    Em(f64),
    Raw(Rc<str>),
}

impl CssValue {
    pub fn to_css(&self) -> String {
        match self {
            CssValue::Em(n) => em_string(*n),
            CssValue::Raw(s) => s.to_string(),
        }
    }

    /// The value as a plain `<n>em` length, if it is one.
    pub fn em(&self) -> Option<f64> {
        match self {
            CssValue::Em(n) => Some(*n),
            CssValue::Raw(s) => s.strip_suffix("em").and_then(|n| n.trim().parse().ok()),
        }
    }

    pub fn raw(&self) -> Option<&str> {
        match self {
            CssValue::Raw(s) => Some(s),
            CssValue::Em(_) => None,
        }
    }
}

/// An inline style, in assignment order (JavaScript object key order).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CssStyle(pub Vec<(Prop, CssValue)>);

impl CssStyle {
    pub fn set(&mut self, prop: Prop, value: CssValue) {
        if let Some(entry) = self.0.iter_mut().find(|(p, _)| *p == prop) {
            entry.1 = value;
        } else {
            self.0.push((prop, value));
        }
    }

    /// `style[prop] = makeEm(n)`.
    pub fn set_em(&mut self, prop: Prop, n: f64) {
        self.set(prop, CssValue::Em(make_em(n)));
    }

    pub fn set_raw(&mut self, prop: Prop, s: impl Into<Rc<str>>) {
        self.set(prop, CssValue::Raw(s.into()));
    }

    pub fn get(&self, prop: Prop) -> Option<&CssValue> {
        self.0.iter().find(|(p, _)| *p == prop).map(|(_, v)| v)
    }

    pub fn em(&self, prop: Prop) -> Option<f64> {
        self.get(prop).and_then(CssValue::em)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Equal as JavaScript objects (key order ignored), as `canCombine` checks.
    pub fn same(&self, other: &CssStyle) -> bool {
        self.0.len() == other.0.len() && self.0.iter().all(|(p, v)| other.get(*p) == Some(v))
    }

    /// `cssStyleToString`.
    pub fn to_css(&self) -> String {
        let mut s = String::new();
        for (p, v) in &self.0 {
            s.push_str(p.css_name());
            s.push(':');
            s.push_str(&v.to_css());
            s.push(';');
        }
        s
    }
}

/// `escape` (`utils.ts`).
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '>' => out.push_str("&gt;"),
            '<' => out.push_str("&lt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            c => out.push(c),
        }
    }
    out
}

/// `createClass`: joins non-empty classes.
pub fn create_class(classes: &[&str]) -> String {
    classes.iter().filter(|c| !c.is_empty()).copied().collect::<Vec<_>>().join(" ")
}

/// `Span` (and `Anchor` when `href` is set).
#[derive(Clone, Debug, Default)]
pub struct Span {
    pub classes: Vec<&'static str>,
    pub children: Vec<DomNode>,
    pub attributes: Vec<(&'static str, String)>,
    pub height: f64,
    pub depth: f64,
    pub max_font_size: f64,
    pub width: Option<f64>,
    pub style: CssStyle,
    /// Italic correction carried from a wrapped symbol (`\oiint`).
    pub italic: f64,
    /// `\middle`'s delimiter and options, for the enclosing `\left…\right`.
    pub is_middle: Option<Box<(String, Options)>>,
    pub href: Option<String>,
}

/// `SymbolNode`.
#[derive(Clone, Debug, Default)]
pub struct SymbolNode {
    pub text: String,
    pub height: f64,
    pub depth: f64,
    pub italic: f64,
    pub skew: f64,
    pub width: f64,
    pub max_font_size: f64,
    pub classes: Vec<&'static str>,
    pub style: CssStyle,
}

impl SymbolNode {
    pub fn new(text: &str, height: f64, depth: f64, italic: f64, skew: f64, width: f64, classes: Vec<&'static str>) -> Self {
        let mut node = SymbolNode {
            text: text.to_owned(),
            height,
            depth,
            italic,
            skew,
            width,
            max_font_size: 0.0,
            classes,
            style: CssStyle::default(),
        };
        let code = crate::font_metrics::char_code_at0(text);
        if let Some(class) = crate::unicode::script_fallback_class(code) {
            node.classes.push(class);
        }
        // iCombinations: accented i's use the dotless i.
        if let Some(c) = text.chars().find(|c| matches!(c, 'î' | 'ï' | 'í' | 'ì')) {
            node.text = match c {
                'î' => "\u{0131}\u{0302}",
                'ï' => "\u{0131}\u{0308}",
                'í' => "\u{0131}\u{0301}",
                _ => "\u{0131}\u{0300}",
            }
            .to_owned();
        }
        node
    }

    pub fn has_class(&self, class: &str) -> bool {
        self.classes.contains(&class)
    }
}

/// `SvgNode`'s children.
#[derive(Clone, Debug)]
pub enum SvgChild {
    /// `PathNode`: a named path from `svgGeometry`, or explicit path data.
    Path { name: &'static str, alternate: Option<String> },
    /// `LineNode`.
    Line { attributes: Vec<(&'static str, String)> },
}

/// `SvgNode`.
#[derive(Clone, Debug, Default)]
pub struct SvgNode {
    pub children: Vec<SvgChild>,
    pub attributes: Vec<(&'static str, String)>,
}

impl SvgNode {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(k, _)| *k == name).map(|(_, v)| v.as_str())
    }
}

/// `DocumentFragment`.
#[derive(Clone, Debug, Default)]
pub struct Fragment {
    pub children: Vec<DomNode>,
    pub height: f64,
    pub depth: f64,
    pub max_font_size: f64,
}

/// `HtmlDomNode` (plus `SvgNode`, which only appears inside SVG spans).
#[derive(Clone, Debug)]
pub enum DomNode {
    Span(Span),
    Symbol(SymbolNode),
    Fragment(Fragment),
    Svg(SvgNode),
}

static NO_CLASSES: Vec<&'static str> = Vec::new();

impl DomNode {
    pub fn classes(&self) -> &Vec<&'static str> {
        match self {
            DomNode::Span(s) => &s.classes,
            DomNode::Symbol(s) => &s.classes,
            DomNode::Fragment(_) | DomNode::Svg(_) => &NO_CLASSES,
        }
    }

    /// Mutable classes; fragments have none (pushes to them are dropped).
    pub fn classes_mut(&mut self) -> Option<&mut Vec<&'static str>> {
        match self {
            DomNode::Span(s) => Some(&mut s.classes),
            DomNode::Symbol(s) => Some(&mut s.classes),
            DomNode::Fragment(_) | DomNode::Svg(_) => None,
        }
    }

    pub fn has_class(&self, class: &str) -> bool {
        self.classes().contains(&class)
    }

    pub fn height(&self) -> f64 {
        match self {
            DomNode::Span(s) => s.height,
            DomNode::Symbol(s) => s.height,
            DomNode::Fragment(f) => f.height,
            DomNode::Svg(_) => 0.0,
        }
    }

    pub fn depth(&self) -> f64 {
        match self {
            DomNode::Span(s) => s.depth,
            DomNode::Symbol(s) => s.depth,
            DomNode::Fragment(f) => f.depth,
            DomNode::Svg(_) => 0.0,
        }
    }

    pub fn max_font_size(&self) -> f64 {
        match self {
            DomNode::Span(s) => s.max_font_size,
            DomNode::Symbol(s) => s.max_font_size,
            DomNode::Fragment(f) => f.max_font_size,
            DomNode::Svg(_) => 0.0,
        }
    }

    pub fn set_height(&mut self, h: f64) {
        match self {
            DomNode::Span(s) => s.height = h,
            DomNode::Symbol(s) => s.height = h,
            DomNode::Fragment(f) => f.height = h,
            DomNode::Svg(_) => {}
        }
    }

    pub fn set_depth(&mut self, d: f64) {
        match self {
            DomNode::Span(s) => s.depth = d,
            DomNode::Symbol(s) => s.depth = d,
            DomNode::Fragment(f) => f.depth = d,
            DomNode::Svg(_) => {}
        }
    }

    pub fn set_max_font_size(&mut self, m: f64) {
        match self {
            DomNode::Span(s) => s.max_font_size = m,
            DomNode::Symbol(s) => s.max_font_size = m,
            DomNode::Fragment(f) => f.max_font_size = m,
            DomNode::Svg(_) => {}
        }
    }

    /// The node's inline style; KaTeX's writes to a fragment's style are lost.
    pub fn style_mut(&mut self) -> Option<&mut CssStyle> {
        match self {
            DomNode::Span(s) => Some(&mut s.style),
            DomNode::Symbol(s) => Some(&mut s.style),
            DomNode::Fragment(_) | DomNode::Svg(_) => None,
        }
    }

    pub fn style(&self) -> Option<&CssStyle> {
        match self {
            DomNode::Span(s) => Some(&s.style),
            DomNode::Symbol(s) => Some(&s.style),
            DomNode::Fragment(_) | DomNode::Svg(_) => None,
        }
    }

    /// `node.italic ?? 0` for spans and symbols.
    pub fn italic(&self) -> f64 {
        match self {
            DomNode::Span(s) => s.italic,
            DomNode::Symbol(s) => s.italic,
            _ => 0.0,
        }
    }

    pub fn as_span_mut(&mut self) -> Option<&mut Span> {
        match self {
            DomNode::Span(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_span(&self) -> Option<&Span> {
        match self {
            DomNode::Span(s) => Some(s),
            _ => None,
        }
    }

    /// Children of spans, anchors and fragments (`hasHtmlDomChildren`).
    pub fn html_children(&self) -> Option<&Vec<DomNode>> {
        match self {
            DomNode::Span(s) => Some(&s.children),
            DomNode::Fragment(f) => Some(&f.children),
            _ => None,
        }
    }

    pub fn html_children_mut(&mut self) -> Option<&mut Vec<DomNode>> {
        match self {
            DomNode::Span(s) => Some(&mut s.children),
            DomNode::Fragment(f) => Some(&mut f.children),
            _ => None,
        }
    }

    /// `toMarkup`.
    pub fn to_markup(&self, out: &mut String) {
        match self {
            DomNode::Span(s) => s.to_markup(out),
            DomNode::Symbol(s) => s.to_markup(out),
            DomNode::Fragment(f) => {
                for child in &f.children {
                    child.to_markup(out);
                }
            }
            DomNode::Svg(svg) => svg.to_markup(out),
        }
    }

    pub fn markup(&self) -> String {
        let mut s = String::new();
        self.to_markup(&mut s);
        s
    }
}

impl Span {
    pub fn has_class(&self, class: &str) -> bool {
        self.classes.contains(&class)
    }

    pub fn set_attribute(&mut self, name: &'static str, value: impl Into<String>) {
        let value = value.into();
        if let Some(entry) = self.attributes.iter_mut().find(|(k, _)| *k == name) {
            entry.1 = value;
        } else {
            self.attributes.push((name, value));
        }
    }

    fn to_markup(&self, out: &mut String) {
        let tag = if self.href.is_some() { "a" } else { "span" };
        out.push('<');
        out.push_str(tag);
        if !self.classes.is_empty() {
            out.push_str(" class=\"");
            out.push_str(&escape(&create_class(&self.classes)));
            out.push('"');
        }
        let styles = self.style.to_css();
        if !styles.is_empty() {
            out.push_str(" style=\"");
            out.push_str(&escape(&styles));
            out.push('"');
        }
        for (k, v) in &self.attributes {
            out.push(' ');
            out.push_str(k);
            out.push_str("=\"");
            out.push_str(&escape(v));
            out.push('"');
        }
        out.push('>');
        for child in &self.children {
            child.to_markup(out);
        }
        out.push_str("</");
        out.push_str(tag);
        out.push('>');
    }
}

impl SymbolNode {
    fn to_markup(&self, out: &mut String) {
        let mut needs_span = false;
        let mut markup = String::from("<span");
        if !self.classes.is_empty() {
            needs_span = true;
            markup.push_str(" class=\"");
            markup.push_str(&escape(&create_class(&self.classes)));
            markup.push('"');
        }
        let mut styles = String::new();
        if self.italic > 0.0 {
            styles.push_str(&format!("margin-right:{};", em_string(self.italic)));
        }
        styles.push_str(&self.style.to_css());
        if !styles.is_empty() {
            needs_span = true;
            markup.push_str(" style=\"");
            markup.push_str(&escape(&styles));
            markup.push('"');
        }
        let escaped = escape(&self.text);
        if needs_span {
            out.push_str(&markup);
            out.push('>');
            out.push_str(&escaped);
            out.push_str("</span>");
        } else {
            out.push_str(&escaped);
        }
    }
}

impl SvgNode {
    fn to_markup(&self, out: &mut String) {
        out.push_str("<svg xmlns=\"http://www.w3.org/2000/svg\"");
        for (k, v) in &self.attributes {
            out.push_str(&format!(" {k}=\"{}\"", escape(v)));
        }
        out.push('>');
        for child in &self.children {
            match child {
                SvgChild::Path { name, alternate } => {
                    let d = match alternate {
                        Some(a) => a.as_str(),
                        None => crate::svg_geometry::path(name),
                    };
                    out.push_str(&format!("<path d=\"{}\"/>", escape(d)));
                }
                SvgChild::Line { attributes } => {
                    out.push_str("<line");
                    for (k, v) in attributes {
                        out.push_str(&format!(" {k}=\"{v}\""));
                    }
                    out.push_str("/>");
                }
            }
        }
        out.push_str("</svg>");
    }
}
