//! Mermaid diagrams in Live preview and Reading view (docs/diagrams.md): a
//! closed fenced `mermaid` block becomes an image of its diagram, drawn by
//! the `diagrams` crate (Merman) in the note's colours and rasterized by
//! gpui's SVG renderer off the UI thread. Until a diagram is ready, and when
//! its definition can't be drawn, the block stays code. As with `$$` math,
//! the caret or a selection in the block reveals its source, and a click on
//! the diagram puts the caret on its first line.

use super::theme::Theme;
use gpui_kit::gpui;
use gpui::{Hsla, RenderImage, SvgRenderer};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// `.lp-diagram`: space above and below a diagram.
pub const MARGIN: f32 = 12.;

#[derive(Debug)]
pub enum Diagram {
    /// The rasterized diagram and its size in points.
    Image { image: Arc<RenderImage>, natural: (f32, f32) },
    /// Why the definition can't be drawn (the block stays code).
    Failed(String),
}

/// A fenced `mermaid` block: its whole range and definition.
#[derive(Clone, Debug)]
pub struct Fence {
    pub from: u32,
    pub to: u32,
    /// The definition's start: where a click puts the caret.
    pub body: u32,
    pub source: String,
}

/// Closed fenced `mermaid` blocks among `nodes`, outside quotes and callouts.
pub fn fences_in(text: &str, tree: &markdown::Tree, nodes: std::ops::Range<usize>) -> Vec<Fence> {
    let mut fences = Vec::new();
    for node in nodes.map(|index| tree.node(index as u32)) {
        if !node.is(markdown::NodeKind::FencedCode)
            || node.ancestors().any(|a| a.is(markdown::NodeKind::Blockquote))
            || node.children().filter(|c| c.is(markdown::NodeKind::CodeMark)).count() < 2
        {
            continue;
        }
        let Some(info) = node.child(markdown::NodeKind::CodeInfo) else { continue };
        let language = text[info.from() as usize..info.to() as usize].split_whitespace().next().unwrap_or("");
        if !language.eq_ignore_ascii_case("mermaid") {
            continue;
        }
        let (from, to) = (node.from() as usize, node.to() as usize);
        let body = text[from..to].find('\n').map(|i| from + i + 1).unwrap_or(to);
        let last_line = text[..to].rfind('\n').map(|i| i + 1).unwrap_or(from);
        let end = last_line.saturating_sub(1).max(body);
        fences.push(Fence { from: from as u32, to: to as u32, body: body as u32, source: text[body..end].to_owned() });
    }
    fences
}

fn hex(color: Hsla) -> String {
    let rgba = gpui::Rgba::from(color);
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(rgba.r), byte(rgba.g), byte(rgba.b))
}

/// The note's colours for diagrams.
pub fn palette(theme: &Theme) -> diagrams::Palette {
    diagrams::Palette {
        dark: theme.surface.l < 0.5,
        background: hex(theme.surface),
        text: hex(theme.text),
        fill: hex(theme.code_background),
        border: hex(theme.muted),
        line: hex(theme.muted),
        accent: hex(theme.link),
    }
}

/// Rendered diagrams by definition and palette, shared by an editor's
/// refreshes; renders run one at a time per diagram.
#[derive(Default)]
pub struct DiagramCache {
    done: HashMap<u64, Arc<Diagram>>,
    pending: HashSet<u64>,
    /// Images no longer cached, for the sprite atlas to release.
    pub retired: Vec<Arc<RenderImage>>,
}

impl DiagramCache {
    pub fn key(source: &str, palette: &diagrams::Palette) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (source, palette).hash(&mut hasher);
        hasher.finish()
    }

    pub fn get(&self, key: u64) -> Option<Arc<Diagram>> {
        self.done.get(&key).cloned()
    }

    /// Marks `key` as rendering; false if it already is.
    pub fn start(&mut self, key: u64) -> bool {
        self.pending.insert(key)
    }

    pub fn finish(&mut self, key: u64, diagram: Diagram) {
        self.pending.remove(&key);
        self.done.insert(key, Arc::new(diagram));
    }

    /// Keeps the diagrams `used` (by a refresh of every line) and a few more.
    pub fn trim(&mut self, used: &HashSet<u64>) {
        if self.done.len() <= used.len() + 32 {
            return;
        }
        let stale: Vec<u64> = self.done.keys().filter(|key| !used.contains(key)).copied().collect();
        for key in stale {
            if let Some(diagram) = self.done.remove(&key)
                && let Diagram::Image { image, .. } = &*diagram
            {
                self.retired.push(image.clone());
            }
        }
    }
}

/// Draws a definition and rasterizes it (off the UI thread).
pub fn render(source: &str, palette: &diagrams::Palette, svg: &SvgRenderer) -> Diagram {
    let markup = match diagrams::render_svg(source, palette) {
        Ok(markup) => markup,
        Err(message) => return Diagram::Failed(message),
    };
    let image = gpui::Image::from_bytes(gpui::ImageFormat::Svg, markup.into_bytes());
    match image.to_image_data(svg.clone()) {
        Ok(image) => {
            let pixels = image.size(0);
            // gpui rasterizes SVGs at twice their size.
            let scale = gpui::SMOOTH_SVG_SCALE_FACTOR;
            let natural = (pixels.width.0 as f32 / scale, pixels.height.0 as f32 / scale);
            if natural.0 <= 0. || natural.1 <= 0. {
                return Diagram::Failed("This diagram is empty.".into());
            }
            Diagram::Image { image, natural }
        }
        Err(error) => Diagram::Failed(format!("This diagram can't be drawn: {error}")),
    }
}
