//! A fragment of HTML or an SVG drawn once at a given width: the Code
//! applet's notebook outputs (`text/html`, `image/svg+xml`), as JupyterLab's
//! output area shows them, without a browser.
//!
//! The reader's machinery, used one-shot: the fragment is wrapped in a
//! document with output-area defaults, parsed with scripting off,
//! sanitized as book sections are (`crate::sanitize`: no scripts, frames or
//! forms), laid out by Blitz and rastered by vello_cpu. Its only resource
//! loader is [`crate::net::BookNet`] over no files, so `data:` URLs load (an
//! inline base64 PNG is common in HTML outputs) and nothing else does, and
//! nothing waits on the network. Each call builds its own document, so
//! calls are independent and can run on any thread; the system font
//! collection is shared (`crate::book::system_fonts`).

use crate::net::{BookFiles, BookNet};
use anyrender::ImageRenderer as _;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::node::NodeData;
use blitz_dom::{BaseDocument, DocumentConfig, NodeId, local_name};
use blitz_html::DocumentHtmlParser;
use blitz_traits::shell::{ColorScheme, Viewport};
use html5ever::tendril::TendrilSink as _;
use std::sync::Arc;
use style::values::computed::Display;
use style::values::specified::box_::DisplayOutside;

pub struct SnippetStyle {
    /// Extra CSS appended after the defaults (the app passes its theme:
    /// text colour, background, link colour, font family/size, table
    /// borders).
    pub css: String,
    /// Layout width in CSS px.
    pub width: f32,
    /// Device pixels per CSS px (2.0 on Retina).
    pub scale: f32,
    /// Taller content is cut here (CSS px), and `truncated` set.
    pub max_height: f32,
}

pub struct Snippet {
    /// Device pixels.
    pub width: u32,
    pub height: u32,
    /// CSS px (`height / scale`, before rounding).
    pub css_width: f32,
    pub css_height: f32,
    /// Straight (not premultiplied) BGRA, rows top to bottom,
    /// `width * height * 4` bytes; transparent where the snippet paints
    /// nothing (the app draws it over its own background).
    pub bgra: Vec<u8>,
    /// The visible text in document order (for copying the output as text):
    /// blocks and table rows on their own lines, cells separated by tabs.
    pub text: String,
    /// Links: (x, y, w, h in CSS px, href).
    pub links: Vec<(f32, f32, f32, f32, String)>,
    pub truncated: bool,
}

impl std::fmt::Debug for Snippet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Snippet({}×{}, {} links, truncated: {})", self.width, self.height, self.links.len(), self.truncated)
    }
}

/// JupyterLab's output area, roughly (`.jp-RenderedHTMLCommon`): no body
/// margin, the system UI font at 13px, collapsed tables with thin rules and
/// right-aligned cells (numbers line up), images no wider than the output. The snippet's own `<style>` comes
/// later in the document and wins where it sets the same thing (pandas
/// right-aligns its header cells itself).
const DEFAULT_CSS: &str = r#"
html, body { margin: 0; padding: 0; background: transparent; }
body { font-family: system-ui, -apple-system, "Helvetica Neue", sans-serif; font-size: 13px; line-height: 1.4; color: #000; overflow-wrap: break-word; }
p { margin: 0 0 0.6em; }
h1, h2, h3, h4, h5, h6 { margin: 0.6em 0 0.4em; line-height: 1.25; }
pre, code, kbd, samp { font-family: ui-monospace, Menlo, monospace; font-size: 12px; }
pre { margin: 0; white-space: pre-wrap; }
table { border-collapse: collapse; border-spacing: 0; font-size: 12px; }
th, td { border: 1px solid rgba(128, 128, 128, 0.35); padding: 3px 8px; text-align: right; vertical-align: middle; }
th { font-weight: bold; }
img, svg, video, canvas { max-width: 100%; height: auto; }
"#;

/// A data URL may name anything; there are no files behind `epub://book/`.
struct NoFiles;

impl BookFiles for NoFiles {
    fn read(&self, _: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(None)
    }
}

/// Lays out and paints an HTML fragment at `style.width`; the height is the
/// content's, up to `style.max_height`.
pub fn render_html(html: &str, style: &SnippetStyle) -> Result<Snippet, String> {
    check(style)?;
    let source = format!(
        "<!DOCTYPE html><html><head><style>{DEFAULT_CSS}</style></head><body>{html}<style>{}</style></body></html>",
        escape_style(&style.css)
    );
    render(&source, style, style.width)
}

/// Draws an SVG at its intrinsic size (its `width`/`height`, else its
/// `viewBox`), scaled down to fit `style.width`, never up. The snippet is
/// as wide as the drawing.
pub fn render_svg(svg: &str, style: &SnippetStyle) -> Result<Snippet, String> {
    check(style)?;
    let (width, height, text) = svg_facts(svg)?;
    let fit = (style.width / width).min(1.);
    let (width, height) = (width * fit, height * fit);
    use base64::Engine as _;
    let data = base64::engine::general_purpose::STANDARD.encode(svg.as_bytes());
    // As an image rather than inline, so the drawing keeps its own
    // coordinate system and none of the wrapper's CSS reaches inside it.
    let source = format!(
        "<!DOCTYPE html><html><head><style>{DEFAULT_CSS}</style><style>{}</style><style>html, body {{ background: transparent; }} img {{ display: block; width: {width}px; height: {height}px; max-width: none; }}</style></head><body><img src=\"data:image/svg+xml;base64,{data}\"></body></html>",
        escape_style(&style.css)
    );
    let mut snippet = render(&source, style, width)?;
    snippet.css_height = snippet.css_height.max(height.min(style.max_height));
    snippet.text = text;
    Ok(snippet)
}

fn check(style: &SnippetStyle) -> Result<(), String> {
    if !(style.width.is_finite()
        && style.width >= 1.
        && style.scale.is_finite()
        && style.scale > 0.
        && style.max_height.is_finite()
        && style.max_height > 0.)
    {
        return Err(format!("snippet: bad size {}×{} at {}", style.width, style.max_height, style.scale));
    }
    Ok(())
}

/// The theme's CSS can't end the `<style>` element it is placed in.
fn escape_style(css: &str) -> String {
    css.replace("</", "<\\/")
}

fn render(source: &str, style: &SnippetStyle, width: f32) -> Result<Snippet, String> {
    let scale = style.scale;
    let device_width = (width * scale).ceil().max(1.) as u32;
    // The viewport is as tall as the cut, so `vh` means something sensible
    // and the root's height doesn't stretch the content.
    let net = Arc::new(BookNet::new(Arc::new(NoFiles)));
    let config = DocumentConfig {
        viewport: Some(Viewport::new(device_width, (style.max_height * scale).ceil() as u32, scale, ColorScheme::Light)),
        base_url: Some(format!("{}snippet.html", crate::net::BASE)),
        net_provider: Some(net),
        font_ctx: Some(crate::book::system_fonts()),
        ..Default::default()
    };
    let mut doc = BaseDocument::new(config);
    {
        let mut mutator = doc.mutate();
        let sink = DocumentHtmlParser::new(&mut mutator);
        let opts = html5ever::ParseOpts {
            tree_builder: html5ever::tree_builder::TreeBuilderOpts { scripting_enabled: false, drop_doctype: true, ..Default::default() },
            ..Default::default()
        };
        html5ever::parse_document(sink, opts).from_utf8().read_from(&mut source.as_bytes()).map_err(|error| format!("snippet: {error}"))?;
    }
    crate::sanitize::sanitize(&mut doc);
    // Data URLs arrive synchronously; a few passes let images and fonts
    // land, as `Chapter::resolve` does.
    for _ in 0..4 {
        doc.resolve(0.);
        if !doc.has_pending_critical_resources() {
            break;
        }
    }
    doc.resolve(0.);

    let content_height = content_height(&doc);
    let truncated = content_height > style.max_height;
    let css_height = content_height.min(style.max_height).max(1. / scale);
    let device_height = (css_height * scale).ceil().max(1.) as u32;

    let mut scene = anyrender::Scene::new();
    {
        use anyrender::PaintScene as _;
        let clip = kurbo::Rect::new(0., 0., device_width as f64, device_height as f64);
        scene.push_clip_layer(peniko::Fill::NonZero, kurbo::Affine::IDENTITY, &clip);
        blitz_paint::paint_scene(&mut scene, &mut doc, scale as f64, device_width, device_height, 0, 0);
        scene.pop_layer();
    }
    let mut renderer = VelloCpuImageRenderer::new(device_width, device_height);
    let mut bgra = Vec::new();
    renderer.render_to_vec(move |painter| anyrender::PaintScene::append_scene(painter, scene, kurbo::Affine::IDENTITY), &mut bgra);
    crate::paint::to_straight_bgra(&mut bgra);

    Ok(Snippet {
        width: device_width,
        height: device_height,
        css_width: width,
        css_height,
        bgra,
        text: text_of(&doc),
        links: links_of(&doc, css_height),
        truncated,
    })
}

/// The bottom of the laid-out content: the root's box, or whatever
/// overflows it (floats, positioned boxes).
fn content_height(doc: &BaseDocument) -> f32 {
    let root = doc.root_element().id;
    let mut bottom: f32 = doc.get_client_bounding_rect(root).map_or(0., |rect| (rect.y + rect.height) as f32);
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        let node = &doc.tree()[id];
        if node.is_element()
            && let Some(rect) = doc.get_client_bounding_rect(id)
        {
            bottom = bottom.max((rect.y + rect.height) as f32);
        }
        if let Some(children) = node.layout_children.borrow().as_ref() {
            stack.extend(children.iter().copied());
        }
    }
    bottom.ceil()
}

/// Every `<a href>`'s boxes that show above the cut.
fn links_of(doc: &BaseDocument, height: f32) -> Vec<(f32, f32, f32, f32, String)> {
    let mut out = Vec::new();
    let mut stack = vec![doc.root_node().id];
    while let Some(id) = stack.pop() {
        let node = &doc.tree()[id];
        if let Some(element) = node.element_data()
            && &*element.name.local == "a"
            && let Some(href) = element.attr(local_name!("href"))
        {
            for rect in doc.node_client_rects(id) {
                if rect.width > 0. && rect.height > 0. && (rect.y as f32) < height {
                    out.push((rect.x as f32, rect.y as f32, rect.width as f32, rect.height as f32, href.to_owned()));
                }
            }
        }
        stack.extend(node.children.iter().rev().copied());
    }
    out
}

/// The text a reader would copy: hidden elements, styles and images left
/// out, whitespace collapsed outside preformatted text, blocks and table
/// rows on their own lines, table cells separated by tabs.
fn text_of(doc: &BaseDocument) -> String {
    enum Step {
        Enter(NodeId, bool),
        Line,
    }
    let mut out = String::new();
    let mut stack = vec![Step::Enter(doc.root_element().id, false)];
    let line = |out: &mut String| {
        let kept = out.trim_end_matches([' ', '\t']).len();
        out.truncate(kept);
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
    };
    while let Some(step) = stack.pop() {
        let (id, pre) = match step {
            Step::Line => {
                line(&mut out);
                continue;
            }
            Step::Enter(id, pre) => (id, pre),
        };
        let node = &doc.tree()[id];
        let element = match &node.data {
            NodeData::Text(text) => {
                if pre {
                    out.push_str(&text.content);
                } else {
                    for c in text.content.chars() {
                        if c.is_whitespace() {
                            if !(out.is_empty() || out.ends_with([' ', '\n', '\t'])) {
                                out.push(' ');
                            }
                        } else {
                            out.push(c);
                        }
                    }
                }
                continue;
            }
            NodeData::Element(element) => element,
            _ => continue,
        };
        let name = &*element.name.local;
        if matches!(name, "head" | "style" | "script" | "title" | "img" | "noscript") {
            continue;
        }
        if name == "br" {
            line(&mut out);
            continue;
        }
        let display = node.primary_styles().map(|style| style.clone_display()).unwrap_or(Display::inline());
        if display == Display::None {
            continue;
        }
        if display == Display::TableCell {
            // Cells after the first in their row start with a tab.
            let first =
                node.parent.is_none_or(|row| doc.tree()[row].children.iter().find(|&&child| doc.tree()[child].is_element()) == Some(&id));
            let kept = out.trim_end_matches(' ').len();
            out.truncate(kept);
            if !first {
                out.push('\t');
            }
        }
        let block = display.outside() == DisplayOutside::Block || display == Display::TableRow || matches!(name, "tr" | "table" | "li");
        if block {
            line(&mut out);
            stack.push(Step::Line);
        }
        let pre = pre || matches!(name, "pre" | "textarea");
        for &child in node.children.iter().rev() {
            stack.push(Step::Enter(child, pre));
        }
    }
    out.trim_end().to_owned()
}

/// An SVG's intrinsic size in CSS px, and the text of its `<text>`
/// elements. Without a width or height, the `viewBox` gives the size (as
/// Jupyter shows a viewBox-only drawing at its natural size), else 300×150,
/// a replaced element's default.
fn svg_facts(svg: &str) -> Result<(f32, f32, String), String> {
    let document =
        usvg::roxmltree::Document::parse_with_options(svg, usvg::roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() })
            .map_err(|error| format!("snippet: SVG: {error}"))?;
    let root = document.root_element();
    if root.tag_name().name() != "svg" {
        return Err("snippet: not an SVG".to_owned());
    }
    let view_box = root.attribute("viewBox").and_then(|value| {
        let numbers: Vec<f32> =
            value.split([' ', ',', '\t', '\n']).filter(|part| !part.is_empty()).filter_map(|part| part.parse().ok()).collect();
        (numbers.len() == 4 && numbers[2] > 0. && numbers[3] > 0.).then(|| (numbers[2], numbers[3]))
    });
    let width = root.attribute("width").and_then(length);
    let height = root.attribute("height").and_then(length);
    let (width, height) = match (width, height, view_box) {
        (Some(w), Some(h), _) => (w, h),
        (Some(w), None, Some((vw, vh))) => (w, w * vh / vw),
        (None, Some(h), Some((vw, vh))) => (h * vw / vh, h),
        (None, None, Some((vw, vh))) => (vw, vh),
        (Some(w), None, None) => (w, 150.),
        (None, Some(h), None) => (300., h),
        (None, None, None) => (300., 150.),
    };
    if !(width > 0. && height > 0.) {
        return Err("snippet: SVG has no size".to_owned());
    }
    let mut text = String::new();
    for node in root.descendants().filter(|node| node.is_element() && node.tag_name().name() == "text") {
        let words: Vec<&str> =
            node.descendants().filter(|child| child.is_text()).filter_map(|child| child.text()).flat_map(str::split_whitespace).collect();
        if !words.is_empty() {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&words.join(" "));
        }
    }
    Ok((width, height, text))
}

/// An absolute SVG length in CSS px (matplotlib writes `pt`); percentages
/// and font-relative units have nothing to resolve against here.
fn length(value: &str) -> Option<f32> {
    let value = value.trim();
    let split = value.find(|c: char| c.is_ascii_alphabetic() || c == '%').unwrap_or(value.len());
    let number: f32 = value[..split].trim().parse().ok()?;
    let factor = match value[split..].trim() {
        "" | "px" => 1.,
        "pt" => 96. / 72.,
        "pc" => 16.,
        "in" => 96.,
        "cm" => 96. / 2.54,
        "mm" => 96. / 25.4,
        _ => return None,
    };
    (number > 0.).then_some(number * factor)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(width: f32) -> SnippetStyle {
        SnippetStyle { css: String::new(), width, scale: 2., max_height: 2000. }
    }

    /// Whether any pixel in the CSS-px rectangle is painted.
    fn painted(snippet: &Snippet, x: f32, y: f32, w: f32, h: f32) -> bool {
        let scale = 2.;
        let (x0, y0) = ((x * scale) as u32, (y * scale) as u32);
        let (x1, y1) = ((((x + w) * scale) as u32).min(snippet.width), (((y + h) * scale) as u32).min(snippet.height));
        (y0..y1).any(|row| (x0..x1).any(|col| snippet.bgra[((row * snippet.width + col) * 4 + 3) as usize] > 0))
    }

    /// `DataFrame._repr_html_()` of pandas 2.2 (a 60 × 10 frame of floats
    /// for the timing check, a small one for the rest).
    fn dataframe(rows: usize, columns: usize) -> String {
        let mut html = String::from(
            r#"<div>
<style scoped>
    .dataframe tbody tr th:only-of-type {
        vertical-align: middle;
    }

    .dataframe tbody tr th {
        vertical-align: top;
    }

    .dataframe thead th {
        text-align: right;
    }
</style>
<table border="1" class="dataframe">
  <thead>
    <tr style="text-align: right;">
      <th></th>
"#,
        );
        for column in 0..columns {
            html.push_str(&format!("      <th>col{column}</th>\n"));
        }
        html.push_str("    </tr>\n  </thead>\n  <tbody>\n");
        for row in 0..rows {
            html.push_str(&format!("    <tr>\n      <th>{row}</th>\n"));
            for column in 0..columns {
                html.push_str(&format!("      <td>{:.6}</td>\n", (row * 31 + column * 7) as f64 / 13.0 - 2.5));
            }
            html.push_str("    </tr>\n");
        }
        html.push_str(&format!("  </tbody>\n</table>\n<p>{rows} rows × {columns} columns</p>\n</div>"));
        html
    }

    const CIRCLE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100"><rect x="0" y="0" width="200" height="100" fill="#eef"/><circle cx="100" cy="50" r="40" fill="#c33"/><text x="10" y="95" font-size="12">A circle</text></svg>"##;

    /// A 4 × 4 opaque red PNG.
    const RED_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAIAAAAmkwkpAAAAEElEQVR4nGP4z8AARwzEcQCukw/x0F8jngAAAABJRU5ErkJggg==";

    #[test]
    fn snippet_pandas_table() {
        let snippet = render_html(&dataframe(3, 2), &style(400.)).unwrap();
        assert_eq!(snippet.width, 800);
        assert_eq!(snippet.css_width, 400.);
        assert!(snippet.css_height > 60. && snippet.css_height < 200., "{}", snippet.css_height);
        assert_eq!(snippet.height, (snippet.css_height * 2.).ceil() as u32);
        assert_eq!(snippet.bgra.len(), (snippet.width * snippet.height * 4) as usize);
        assert!(!snippet.truncated);
        assert!(painted(&snippet, 0., 0., 200., 30.));
        let lines: Vec<&str> = snippet.text.lines().collect();
        assert_eq!(lines[0], "\tcol0\tcol1", "{:?}", snippet.text);
        assert_eq!(lines[1], "0\t-2.500000\t-1.961538");
        assert_eq!(lines[4], "3 rows × 2 columns");
        // Transparent beside the table (it is narrower than the width).
        assert!(!painted(&snippet, 380., 0., 20., 20.));
    }

    #[test]
    fn snippet_bold_and_links() {
        let html = r#"<p>Some <b>bold</b> text and <a href="https://example.com/docs">a link</a>.</p>"#;
        let snippet = render_html(html, &style(300.)).unwrap();
        assert_eq!(snippet.text, "Some bold text and a link.");
        assert_eq!(snippet.links.len(), 1);
        let (x, y, w, h, href) = &snippet.links[0];
        assert_eq!(href, "https://example.com/docs");
        assert!(*x > 50. && *w > 10. && *h > 10. && *y >= 0., "{:?}", snippet.links);
        assert!(painted(&snippet, *x, *y, *w, *h));
        assert!(snippet.css_height < 40.);
    }

    #[test]
    fn snippet_data_image_loads() {
        let html = format!(r#"<img src="data:image/png;base64,{RED_PNG}" width="40" height="40">"#);
        let snippet = render_html(&html, &style(200.)).unwrap();
        assert!(snippet.css_height >= 40., "{}", snippet.css_height);
        let pixel = &snippet.bgra[((20 * 2 * snippet.width + 20 * 2) * 4) as usize..][..4];
        assert_eq!(pixel, [0, 0, 255, 255]);
    }

    #[test]
    fn snippet_scripts_never_run() {
        let html =
            r#"<p id="x">before</p><script>document.getElementById("x").textContent = "after";</script><noscript>no script</noscript>"#;
        let snippet = render_html(html, &style(200.)).unwrap();
        assert_eq!(snippet.text, "before");
    }

    #[test]
    fn snippet_network_is_refused() {
        let started = std::time::Instant::now();
        let html = r#"<p>caption</p><img src="https://example.com/huge.png" width="50" height="50"><link rel="stylesheet" href="https://example.com/x.css"><iframe src="https://example.com"></iframe>"#;
        let snippet = render_html(html, &style(200.)).unwrap();
        assert!(started.elapsed().as_secs() < 5);
        assert_eq!(snippet.text, "caption");
        // The image box keeps its size, but nothing is drawn in it.
        assert!(!painted(&snippet, 0., 25., 50., 50.));
    }

    #[test]
    fn snippet_truncates() {
        let snippet = render_html(&dataframe(40, 3), &SnippetStyle { max_height: 100., ..style(400.) }).unwrap();
        assert!(snippet.truncated);
        assert_eq!(snippet.css_height, 100.);
        assert_eq!(snippet.height, 200);
        // The text is still all of it.
        assert!(snippet.text.contains("40 rows × 3 columns"));
    }

    #[test]
    fn snippet_theme_css_applies() {
        let html = "<p>text</p>";
        let snippet = render_html(html, &SnippetStyle { css: "body { background: rgb(0, 0, 255); }".into(), ..style(100.) }).unwrap();
        assert_eq!(&snippet.bgra[..4], [255, 0, 0, 255]);
        let plain = render_html(html, &style(100.)).unwrap();
        assert_eq!(plain.bgra[3], 0);
    }

    #[test]
    fn snippet_svg_sizes() {
        let snippet = render_svg(CIRCLE, &style(600.)).unwrap();
        assert_eq!((snippet.css_width, snippet.css_height), (200., 100.));
        assert_eq!((snippet.width, snippet.height), (400, 200));
        assert_eq!(snippet.text, "A circle");
        // The circle's centre is red.
        let pixel = &snippet.bgra[((100 * snippet.width + 200) * 4) as usize..][..4];
        assert_eq!(pixel, [0x33, 0x33, 0xcc, 255]);

        let narrow = render_svg(CIRCLE, &style(100.)).unwrap();
        assert_eq!((narrow.css_width, narrow.css_height), (100., 50.));
        assert_eq!((narrow.width, narrow.height), (200, 100));
        let pixel = &narrow.bgra[((50 * narrow.width + 100) * 4) as usize..][..4];
        assert_eq!(pixel, [0x33, 0x33, 0xcc, 255]);

        // Matplotlib's points.
        let points = r#"<svg xmlns="http://www.w3.org/2000/svg" width="72pt" height="36pt" viewBox="0 0 72 36"><rect width="72" height="36"/></svg>"#;
        let snippet = render_svg(points, &style(600.)).unwrap();
        assert_eq!((snippet.css_width, snippet.css_height), (96., 48.));
        assert!(render_svg("<p>not svg</p>", &style(100.)).is_err());
    }

    #[test]
    fn snippet_pandas_table_is_fast() {
        let html = dataframe(60, 10);
        let _ = render_html("<p>warm</p>", &style(800.)).unwrap();
        let started = std::time::Instant::now();
        let snippet = render_html(&html, &style(800.)).unwrap();
        let elapsed = started.elapsed();
        eprintln!("60 × 10 table: {:.1} ms, {}×{} px", elapsed.as_secs_f64() * 1e3, snippet.width, snippet.height);
        assert!(!snippet.truncated);
        assert!(snippet.text.lines().count() >= 62);
    }

    /// `SNIPPET_PNGS=1 cargo test -p epub_engine snippet_pngs -- --nocapture`
    /// writes pictures to look at, over white.
    #[test]
    fn snippet_pngs() {
        if std::env::var_os("SNIPPET_PNGS").is_none() {
            return;
        }
        let dir = std::env::temp_dir().join("epub_engine_snippets");
        std::fs::create_dir_all(&dir).unwrap();
        let save = |name: &str, snippet: &Snippet| {
            let page = crate::paint::PageImage { width: snippet.width, height: snippet.height, bgra: snippet.bgra.clone() };
            let rgba = crate::paint::over_color(&page, [255, 255, 255]);
            let path = dir.join(name);
            image::save_buffer(&path, &rgba, snippet.width, snippet.height, image::ExtendedColorType::Rgba8).unwrap();
            println!("{}", path.display());
        };
        save("table.png", &render_html(&dataframe(8, 6), &style(700.)).unwrap());
        save("links.png", &render_html(r#"<h3>Heading</h3><p>Some <b>bold</b>, <i>italic</i> and <a href="https://example.com">a link</a>.</p><pre>code block</pre><ul><li>one</li><li>two</li></ul>"#, &style(400.)).unwrap());
        save("inline-svg.png", &render_html(&format!("<p>Inline:</p>{CIRCLE}"), &style(300.)).unwrap());
        save("circle.png", &render_svg(CIRCLE, &style(600.)).unwrap());
        save("circle-narrow.png", &render_svg(CIRCLE, &style(120.)).unwrap());
    }
}
