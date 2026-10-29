//! Mermaid diagrams for notes: fenced `mermaid` blocks rendered to SVG by
//! Merman, a headless Rust implementation of Mermaid (12.1.0), in its
//! resvg-safe form (HTML labels become SVG text), so gpui's SVG rasterizer
//! draws them. Rules from docs/diagrams.md: strict parsing, no
//! document-supplied configuration beyond Mermaid's own directives, at most
//! 20,000 characters and 300 edges.

use merman::svg::{SvgPipeline, SvgRenderOptions};
use merman::{Engine, MermaidConfig, OperationControl, ParseOptions, RenderOutput, RenderRequest, Renderer, SvgRequest};

/// The longest definition rendered (`MAX_DEFINITION` in the Electron app).
pub const MAX_CHARS: usize = 20_000;
/// The most edges (`-->`, `---`, `==>`, `-.->`…) a definition may draw.
pub const MAX_EDGES: usize = 300;

/// The note's colours, as `#rrggbb`, that the diagram takes.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct Palette {
    pub dark: bool,
    /// The note's background.
    pub background: String,
    /// Body text.
    pub text: String,
    /// Node fills (the code background).
    pub fill: String,
    /// Node borders.
    pub border: String,
    /// Edges and arrowheads.
    pub line: String,
    /// The accent (links): highlighted notes and actors.
    pub accent: String,
}

/// Renders a definition to SVG, or says why it can't.
pub fn render_svg(source: &str, palette: &Palette) -> Result<String, String> {
    if source.chars().count() > MAX_CHARS {
        return Err(format!("This diagram is longer than {MAX_CHARS} characters."));
    }
    if edge_count(source) > MAX_EDGES {
        return Err(format!("This diagram has more than {MAX_EDGES} connections."));
    }
    if source.trim().is_empty() {
        return Err("This diagram is empty.".into());
    }
    let config = MermaidConfig::from_value(serde_json::json!({
        "theme": "base",
        "darkMode": palette.dark,
        "themeVariables": {
            "darkMode": palette.dark,
            "background": palette.background,
            "primaryColor": palette.fill,
            "primaryTextColor": palette.text,
            "primaryBorderColor": palette.border,
            "secondaryColor": palette.fill,
            "tertiaryColor": palette.background,
            "lineColor": palette.line,
            "textColor": palette.text,
            "mainBkg": palette.fill,
            "nodeBorder": palette.border,
            "clusterBkg": palette.background,
            "clusterBorder": palette.border,
            "edgeLabelBackground": palette.background,
            "actorBkg": palette.fill,
            "actorBorder": palette.border,
            "actorTextColor": palette.text,
            "signalColor": palette.text,
            "signalTextColor": palette.text,
            "labelBoxBkgColor": palette.fill,
            "labelBoxBorderColor": palette.border,
            "labelTextColor": palette.text,
            "loopTextColor": palette.text,
            "noteBkgColor": palette.background,
            "noteBorderColor": palette.accent,
            "noteTextColor": palette.text,
            "activationBkgColor": palette.fill,
            "activationBorderColor": palette.border,
        }
    }));
    let renderer = Renderer::new()
        .with_engine(Engine::new().with_site_config(config))
        .with_parse_options(ParseOptions::strict());
    let request = SvgRequest {
        options: SvgRenderOptions { diagram_id: Some("note-diagram".into()), ..Default::default() },
        pipeline: Some(SvgPipeline::resvg_safe()),
        ..Default::default()
    };
    match renderer.render(RenderRequest::svg(source, OperationControl::new(), request)) {
        Ok(RenderOutput::Svg(Some(svg))) => Ok(svg.svg().to_owned()),
        Ok(_) => Err("No Mermaid diagram found.".into()),
        Err(error) => Err(first_line(&error.to_string())),
    }
}

/// Connections, counted as the links that draw them (`-->`, `---`, `-.->`,
/// `==>`, `~~~`); a chain (`A --> B --> C`) counts each link.
fn edge_count(source: &str) -> usize {
    ["--", "==", "-.", "~~~"].iter().map(|link| source.matches(link).count()).sum()
}

fn first_line(message: &str) -> String {
    let line = message.lines().next().unwrap_or(message).trim();
    if line.is_empty() { "This diagram can't be drawn.".into() } else { line.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn palette() -> Palette {
        Palette {
            dark: true,
            background: "#1f2128".into(),
            text: "#d4d4d8".into(),
            fill: "#2a2d36".into(),
            border: "#4b5060".into(),
            line: "#9a9fae".into(),
            accent: "#7aa2f7".into(),
        }
    }

    #[test]
    fn flowchart_with_html_labels_is_resvg_safe() {
        let svg = render_svg(
            "flowchart BT\n  R[\"<b>1 · Remember</b><br/>retrieve facts\"] --> U[\"<b>2</b>\"]\n  classDef lower fill:#dbeafe\n  class R lower",
            &palette(),
        )
        .unwrap();
        assert!(svg.starts_with("<svg") || svg.contains("<svg"));
        assert!(!svg.contains("foreignObject"), "HTML labels must become SVG text");
        assert!(svg.contains("Remember"));
        assert!(svg.contains("#dbeafe"), "classDef fills survive");
    }

    #[test]
    fn sequence_diagram_renders() {
        let svg = render_svg("sequenceDiagram\n  Alice->>Bob: Hello\n  Bob-->>Alice: Hi", &palette()).unwrap();
        assert!(svg.contains("Alice") && svg.contains("Hello"));
    }

    #[test]
    fn errors_are_one_readable_line() {
        let error = render_svg("flowchart LR\n  A --> (", &palette()).unwrap_err();
        assert!(!error.is_empty() && !error.contains('\n'), "{error}");
        assert!(render_svg("not a diagram at all", &palette()).is_err());
        assert!(render_svg("  \n", &palette()).is_err());
    }

    #[test]
    fn limits() {
        let long = format!("flowchart LR\n{}", "  A --> B\n".repeat(400));
        assert!(render_svg(&long, &palette()).unwrap_err().contains("300"));
        let huge = format!("flowchart LR\n  A[\"{}\"]", "x".repeat(MAX_CHARS));
        assert!(render_svg(&huge, &palette()).unwrap_err().contains("20000"));
    }
}
