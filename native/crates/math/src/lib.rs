//! TeX math for the native editor: a Rust port of KaTeX 0.18.7 (MIT, Khan
//! Academy and contributors), with its mhchem extension (Apache-2.0).
//!
//! [`render`] parses and builds KaTeX's HTML box tree (`katex.ts`
//! `renderToDomTree`, `output: "html"`), and [`layout`] lays that tree out as
//! KaTeX's CSS does in Chromium, giving a display list of glyphs, rules and
//! paths. The Electron app's settings (`src/math/render.ts`) are the defaults.

mod build_common;
mod build_html;
pub mod color;
mod delimiter;
pub mod dom;
mod environments;
pub mod error;
mod font_metrics;
pub mod fonts;
mod functions;
pub mod layout;
mod lexer;
mod macro_expander;
mod macros;
pub mod mhchem;
mod options;
mod parse_node;
mod parser;
mod spacing;
mod stretchy;
mod style;
mod svg_geometry;
mod symbols;
mod tables;
mod unicode;
mod units;

pub use error::ParseError;
pub use layout::{Glyph, MathLayout, PathCmd, PathItem, Rule, layout};

use std::rc::Rc;

/// The `katex.renderToString` options the Electron app uses.
#[derive(Clone, Debug)]
pub struct Settings {
    pub display_mode: bool,
    pub leqno: bool,
    pub fleqn: bool,
    pub error_color: Rc<str>,
    pub min_rule_thickness: f64,
    pub max_size: f64,
    pub max_expand: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            display_mode: false,
            leqno: false,
            fleqn: false,
            error_color: "#e5ad70".into(),
            min_rule_thickness: 0.0,
            max_size: 20.0,
            max_expand: 500,
        }
    }
}

impl Settings {
    pub fn display(display_mode: bool) -> Self {
        Settings { display_mode, ..Default::default() }
    }
}

/// `buildTree` with `output: "html"`: the `katex` span (in `katex-display`
/// for display math). Parse errors are returned rather than rendered; with
/// `throwOnError: false` KaTeX shows the source in `error_color` instead.
pub fn render(source: &str, settings: &Settings) -> Result<dom::DomNode, ParseError> {
    let tree = parser::parse_tree(source, settings)?;
    let style = if settings.display_mode { style::Style::DISPLAY } else { style::Style::TEXT };
    let options = options::Options::new(style, settings.max_size, settings.min_rule_thickness);
    let html = build_html::build_html(tree, &options)?;
    let katex = build_common::make_span(vec!["katex"], vec![dom::DomNode::Span(html)], None, None);
    if settings.display_mode {
        let mut classes = vec!["katex-display"];
        if settings.leqno {
            classes.push("leqno");
        }
        if settings.fleqn {
            classes.push("fleqn");
        }
        Ok(dom::DomNode::Span(build_common::make_span(classes, vec![dom::DomNode::Span(katex)], None, None)))
    } else {
        Ok(dom::DomNode::Span(katex))
    }
}

/// `katex.renderToString(source, {output: "html", throwOnError: false, …})`.
/// Internal errors (KaTeX's plain `Error`s) are returned as `Err`, as they
/// escape KaTeX too.
pub fn render_to_string(source: &str, settings: &Settings) -> Result<String, ParseError> {
    match render(source, settings) {
        Ok(node) => Ok(node.markup()),
        Err(e) if e.internal => Err(e),
        Err(e) => {
            // `renderError`.
            let mut span = build_common::make_span(
                vec!["katex-error"],
                vec![dom::DomNode::Symbol(dom::SymbolNode::new(source, 0.0, 0.0, 0.0, 0.0, 0.0, vec![]))],
                None,
                None,
            );
            span.set_attribute("title", e.to_string());
            span.set_attribute("style", format!("color:{}", settings.error_color));
            Ok(dom::DomNode::Span(span).markup())
        }
    }
}

/// Every command, macro and environment name this port defines (for tests).
pub fn defined_names() -> (Vec<&'static str>, Vec<&'static str>, Vec<&'static str>) {
    (functions::names().collect(), macros::builtins().keys().copied().collect(), environments::names().collect())
}

/// KaTeX's own lists, from the generated tables (for tests).
pub fn katex_names() -> (&'static [&'static str], &'static [&'static str], &'static [&'static str]) {
    (tables::FUNCTION_NAMES, tables::FUNCTION_MACROS, tables::ENVIRONMENT_NAMES)
}

/// What the Electron app's `MathRenderer.render` shows for a formula.
#[derive(Clone, Debug)]
pub enum Typeset {
    /// KaTeX's output, laid out.
    Math(layout::MathLayout),
    /// A parse error: KaTeX shows the source in the error colour, in the
    /// surrounding text's font (`.katex-error`, outside `.katex`).
    ParseError(ParseError),
    /// `.math-error`: a formula over 16,000 characters ("Formula is too large
    /// to preview") or one KaTeX throws on ("Unable to render this formula"),
    /// shown as monospace source in `--warning`.
    Unrenderable { too_large: bool },
}

/// `MathRenderer.render` (`src/math/render.ts`) without the cache: KaTeX with
/// the app's options, then the layout.
pub fn typeset(source: &str, display: bool, options: &layout::LayoutOptions, fallback: Option<layout::FallbackMeasure>) -> Typeset {
    if source.encode_utf16().count() > 16000 {
        return Typeset::Unrenderable { too_large: true };
    }
    // KaTeX's recursion is bounded by its input; guard the stack anyway.
    let rendered = std::panic::catch_unwind(|| render(source, &Settings::display(display)));
    match rendered {
        Ok(Ok(node)) => Typeset::Math(layout::layout_with(&node, options, fallback)),
        Ok(Err(e)) if !e.internal => Typeset::ParseError(e),
        _ => Typeset::Unrenderable { too_large: false },
    }
}
