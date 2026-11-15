//! Mermaid diagrams (docs/diagrams.md) and sheet music (docs/sheet-music.md)
//! in Live preview and Reading view: a closed fenced `mermaid` block becomes
//! an image of its diagram, drawn by the `diagrams` crate (Merman), and a
//! `lilypond` block its engraving, drawn by the `score` crate (Verovio) as
//! wide as the column, both in the note's colours and rasterized by gpui's
//! SVG renderer off the UI thread. Until a picture is ready, and when its
//! source can't be drawn, the block stays code. As with `$$` math, the caret
//! or a selection in the block reveals its source, and a click on the
//! picture puts the caret on its first line.

use super::theme::Theme;
use gpui::{Hsla, RenderImage, SvgRenderer};
use gpui_kit::gpui;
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

/// What a fence draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FenceKind {
    Mermaid,
    /// LilyPond (the app's subset), engraved.
    Music,
}

impl FenceKind {
    /// The fence's language (its info string's first word).
    pub fn of(language: &str) -> Option<FenceKind> {
        if language.eq_ignore_ascii_case("mermaid") {
            Some(FenceKind::Mermaid)
        } else if language.eq_ignore_ascii_case("lilypond") || language.eq_ignore_ascii_case("ly") {
            Some(FenceKind::Music)
        } else {
            None
        }
    }
}

/// The widths music is engraved at: the column's, rounded down to 40px, so
/// a resize engraves again only when it crosses a step.
pub fn music_width(column: f32) -> f32 {
    ((column / 40.).floor() * 40.).clamp(240., 1200.)
}

/// A fenced `mermaid` or `lilypond` block: its whole range and source.
#[derive(Clone, Debug)]
pub struct Fence {
    pub kind: FenceKind,
    pub from: u32,
    pub to: u32,
    /// The definition's start: where a click puts the caret.
    pub body: u32,
    pub source: String,
}

/// Closed fenced `mermaid` and `lilypond` blocks among `nodes`, outside
/// quotes and callouts.
pub fn fences_in(text: &str, tree: &markdown::Tree, nodes: std::ops::Range<usize>) -> Vec<Fence> {
    closed_fences(text, tree, nodes, FenceKind::of)
}

/// A Piano recording's `midi-notes` block (docs/piano.md), played in place
/// as a piano roll (`score_editor::roll`).
#[derive(Clone, Debug)]
pub struct RollFence {
    pub from: u32,
    pub to: u32,
    pub body: u32,
    pub source: String,
}

/// Closed `midi-notes` fences among `nodes`, outside quotes and callouts.
pub fn midi_fences_in(text: &str, tree: &markdown::Tree, nodes: std::ops::Range<usize>) -> Vec<RollFence> {
    // Any kind stands for "this language"; only the ranges are kept.
    closed_fences(text, tree, nodes, |language| language.eq_ignore_ascii_case("midi-notes").then_some(FenceKind::Mermaid))
        .into_iter()
        .map(|f| RollFence { from: f.from, to: f.to, body: f.body, source: f.source })
        .collect()
}

fn closed_fences(
    text: &str,
    tree: &markdown::Tree,
    nodes: std::ops::Range<usize>,
    kind_of: impl Fn(&str) -> Option<FenceKind>,
) -> Vec<Fence> {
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
        let Some(kind) = kind_of(language) else { continue };
        let (from, to) = (node.from() as usize, node.to() as usize);
        let body = text[from..to].find('\n').map(|i| from + i + 1).unwrap_or(to);
        let last_line = text[..to].rfind('\n').map(|i| i + 1).unwrap_or(from);
        let end = last_line.saturating_sub(1).max(body);
        fences.push(Fence { kind, from: from as u32, to: to as u32, body: body as u32, source: text[body..end].to_owned() });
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

    /// A fence's key: music also by the width it's engraved at.
    pub fn fence_key(fence: &Fence, palette: &diagrams::Palette, width: f32) -> u64 {
        match fence.kind {
            FenceKind::Mermaid => Self::key(&fence.source, palette),
            FenceKind::Music => {
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                ("lilypond", &fence.source, palette, width.to_bits()).hash(&mut hasher);
                hasher.finish()
            }
        }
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

/// Draws a fence's picture (off the UI thread): music `width` wide.
pub fn render_fence(kind: FenceKind, source: &str, palette: &diagrams::Palette, width: f32, svg: &SvgRenderer) -> Diagram {
    match kind {
        FenceKind::Mermaid => render(source, palette, svg),
        FenceKind::Music => match score::engrave_lilypond(source, &score::Palette { text: palette.text.clone() }, width) {
            Ok(engraving) => rasterize(engraving.svg, svg),
            Err(message) => Diagram::Failed(message),
        },
    }
}

/// Draws a definition and rasterizes it (off the UI thread).
pub fn render(source: &str, palette: &diagrams::Palette, svg: &SvgRenderer) -> Diagram {
    match diagrams::render_svg(source, palette) {
        Ok(markup) => rasterize(markup, svg),
        Err(message) => Diagram::Failed(message),
    }
}

/// Rasterizes an SVG at twice its size.
fn rasterize(markup: String, svg: &SvgRenderer) -> Diagram {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fences() {
        let text = "a\n\n```mermaid\nflowchart LR\n  A --> B\n```\n\n```lilypond\n{ c'4 d' }\n```\n\n```ly\n{ e'1 }\n```\n\n```rust\nfn x() {}\n```\n\n```lilypond\n{ open\n";
        let tree = markdown::parse(text);
        let found = fences_in(text, &tree, 0..tree.len());
        let kinds: Vec<(FenceKind, &str)> = found.iter().map(|f| (f.kind, f.source.as_str())).collect();
        assert_eq!(
            kinds,
            vec![(FenceKind::Mermaid, "flowchart LR\n  A --> B"), (FenceKind::Music, "{ c'4 d' }"), (FenceKind::Music, "{ e'1 }")]
        );
        assert_eq!(music_width(700.), 680.);
        assert_eq!(music_width(100.), 240.);
        let palette = diagrams::Palette {
            dark: false,
            background: "#fff".into(),
            text: "#000".into(),
            fill: "#eee".into(),
            border: "#ccc".into(),
            line: "#ccc".into(),
            accent: "#00f".into(),
        };
        assert_ne!(DiagramCache::fence_key(&found[1], &palette, 680.), DiagramCache::fence_key(&found[1], &palette, 640.));
    }
}
