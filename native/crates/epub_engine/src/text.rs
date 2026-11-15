//! Text for the toolkit's own glyph renderer.
//!
//! A page's text in a system font goes to the reader as glyph runs, which
//! gpui draws through its Core Text glyph atlas, as crisp and as heavy as
//! Chromium draws it and with no picture to upload. Everything else on the
//! page (images, rules, backgrounds, decorations, text in a book's own or
//! synthesised font, text under a clip or an effect) stays in the page's
//! picture, which is left out entirely when a page has nothing else (most
//! pages of most books).
//!
//! A face qualifies when it is a font of the system collection (the same
//! file Core Text loads by family name: `FontInfo::load` returns the blob
//! the document used, from the shared source cache). The reader checks each
//! face again against gpui's text system (a few characters' glyph ids) and
//! asks for pictures only if one doesn't match.

use anyrender::recording::RenderCommand;
use blitz_dom::FontContext;
use peniko::FontData;
use skrifa::raw::TableProvider as _;
use skrifa::{FontRef, MetadataProvider as _};
use std::collections::HashMap;
use std::sync::Arc;

/// A system face, as the toolkit names it.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub family: String,
    /// CSS weight, 1–1000.
    pub weight: f32,
    pub italic: bool,
    /// Glyph ids of a few characters, to confirm the toolkit's face is the
    /// same file.
    pub probe: Vec<(char, u32)>,
}

/// A run of glyphs in one face: size and positions in device pixels from
/// the page's top-left (positions are baselines), colour RGBA.
#[derive(Clone, Debug, PartialEq)]
pub struct TextRun {
    pub face: Arc<Face>,
    pub size: f32,
    pub color: [u8; 4],
    pub glyphs: Vec<(u32, f32, f32)>,
}

const PROBE: &str = "aemnoRT0.";

/// Known faces by font blob and index.
#[derive(Default)]
pub struct Faces {
    known: HashMap<(u64, u32), Option<Arc<Face>>>,
}

impl Faces {
    /// The system face of a font, if it is one.
    pub fn system_face(&mut self, fonts: &mut FontContext, font: &FontData) -> Option<Arc<Face>> {
        let key = (font.data.id(), font.index);
        if let Some(known) = self.known.get(&key) {
            return known.clone();
        }
        let face = describe(fonts, font);
        self.known.insert(key, face.clone());
        face
    }
}

fn describe(fonts: &mut FontContext, font: &FontData) -> Option<Arc<Face>> {
    let data = font.data.data();
    let font_ref = FontRef::from_index(data, font.index).ok()?;
    let name = |id| font_ref.localized_strings(id).english_or_first().map(|s| s.chars().collect::<String>());
    let family = name(skrifa::string::StringId::TYPOGRAPHIC_FAMILY_NAME).or_else(|| name(skrifa::string::StringId::FAMILY_NAME))?;
    // The same file and face as the system collection's family of that name.
    let info = fonts.collection.family_by_name(&family)?;
    let system = info.fonts().iter().any(|candidate| {
        candidate.index() == font.index && candidate.load(Some(&mut fonts.source_cache)).is_some_and(|blob| blob.id() == font.data.id())
    });
    if !system {
        return None;
    }
    // gpui's macOS text system doesn't load fonts without an "m" (Geeza
    // Pro, other non-Latin system fonts): their text stays in pictures.
    if font_ref.charmap().map('m').is_none() {
        return None;
    }
    let attributes = font_ref.attributes();
    let italic = !matches!(attributes.style, skrifa::attribute::Style::Normal);
    let charmap = font_ref.charmap();
    let probe = PROBE.chars().filter_map(|c| charmap.map(c).map(|glyph| (c, glyph.to_u32()))).collect();
    let _ = font_ref.head().ok()?;
    Some(Arc::new(Face { family, weight: attributes.weight.value(), italic, probe }))
}

/// Takes a page's eligible text out of its scene: runs in system faces,
/// drawn plainly (solid colour, no synthetic bold or slant, no rotation)
/// directly under the page's own clip. Returns the runs and whether the
/// scene still draws anything.
pub fn split(scene: &mut anyrender::Scene, faces: &mut Faces, fonts: &mut FontContext, limit: f32) -> (Vec<TextRun>, bool) {
    let mut runs = Vec::new();
    let mut kept = Vec::with_capacity(scene.commands.len());
    let mut depth = 0usize;
    let mut drawing = false;
    for command in std::mem::take(&mut scene.commands) {
        match &command {
            RenderCommand::PushLayer(_) | RenderCommand::PushClipLayer(_) => depth += 1,
            RenderCommand::PopLayer => depth = depth.saturating_sub(1),
            RenderCommand::GlyphRun(run) => {
                let t = run.transform.as_coeffs();
                let plain = depth == 1
                    && run.glyph_transform.is_none()
                    && run.embolden == kurbo::Vec2::ZERO
                    && run.brush_alpha >= 1.
                    && matches!(run.style, peniko::Style::Fill(_))
                    && t[1] == 0.
                    && t[2] == 0.
                    && (t[0] - t[3]).abs() < 1e-6
                    && t[0] > 0.;
                let solid = match &run.brush {
                    anyrender::Paint::Solid(color) => Some(color.to_rgba8().to_u8_array()),
                    _ => None,
                };
                if plain
                    && let Some(color) = solid
                    && let Some(face) = faces.system_face(fonts, &run.font_data)
                {
                    let glyphs: Vec<(u32, f32, f32)> = run
                        .glyphs
                        .iter()
                        .map(|g| {
                            let p = run.transform * kurbo::Point::new(g.x as f64, g.y as f64);
                            (g.id, p.x as f32, p.y as f32)
                        })
                        // The page's clip: lines below its cut belong to the next.
                        .filter(|g| g.2 >= 0. && g.2 <= limit + run.font_size * 0.3)
                        .collect();
                    if !glyphs.is_empty() {
                        runs.push(TextRun { face, size: run.font_size * t[0] as f32, color, glyphs });
                    }
                    continue;
                }
                drawing = true;
            }
            // Transparent fills (an unset page background) draw nothing.
            RenderCommand::Fill(fill) if matches!(&fill.brush, anyrender::Paint::Solid(color) if color.components[3] == 0.) => continue,
            RenderCommand::Fill(_) | RenderCommand::Stroke(_) | RenderCommand::BoxShadow(_) => drawing = true,
        }
        kept.push(command);
    }
    scene.commands = kept;
    (runs, drawing)
}
