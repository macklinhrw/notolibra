//! Board embed previews (`src/artboard/preview.ts`): the whole board, padded,
//! at the embed's size tier, rendered on the drawing preview threads
//! (`drawing::preview::Previews::with_other`, through `crate::drawing::previews::set_other`) into the same cache, keys and
//! pipeline as drawings, so a note with boards embedded never opens one.
//!
//! Groups, images (cropped, turned, mirrored, faded, grey), notes and ink
//! paint as the canvas paints them (`renderScene` with no grid or
//! selection). Each image is decoded once at about the size it shows
//! (ImageIO scales JPEGs as it decodes), so large photos stay cheap.

use super::rasters::paint_into;
use artboard::geometry::{Rect, expand, item_matrix, union, world_box};
use artboard::model::{Item, Kind, crop_of, image_name, image_path};
use artboard::store::BoardStore;
use canvas_core::raster::kurbo::{Affine, BezPath, Rect as KRect, Shape as _};
use canvas_core::raster::{Pixmap, Raster, Rgba, StrokeStyle};
use canvas_core::text::{Face, Family, shape};
use drawing::preview_cache::{MAX_PIXELS, PADDING};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// `fallbackTheme`: the preview's card, text and muted colours.
const CARD: &str = "#1d1e27";
const TEXT: &str = "#e8e8ee";
const MUTED: &str = "#8a8d9c";

/// Renders the board note `content` (at `path`) for `tier`; `None` when it isn't a board.
pub fn render(path: &Path, content: &str, tier: u32) -> Option<Result<Pixmap, String>> {
    if !artboard::is_artboard(content) {
        return None;
    }
    Some(render_board(path, content, tier))
}

fn render_board(path: &Path, content: &str, tier: u32) -> Result<Pixmap, String> {
    let parsed = artboard::format::parse_artboard(content).map_err(|error| error.to_string())?;
    let store = BoardStore::with(parsed.items);
    let boxes: Vec<Rect> = store.children("").iter().map(|item| world_box(item, &store)).collect();
    let bounds = union(&boxes).map(|b| expand(&b, PADDING)).unwrap_or(Rect { x: 0., y: 0., w: 1., h: 1. });
    let scale = (tier as f64 / bounds.w).min((MAX_PIXELS / (bounds.w * bounds.h)).sqrt());
    let (width, height) = ((bounds.w * scale).ceil().clamp(1., 16_000.) as u16, (bounds.h * scale).ceil().clamp(1., 16_000.) as u16);
    let camera = Affine::scale(scale) * Affine::translate((-bounds.x, -bounds.y));
    let items = store.all();
    let images = decode_images(path, &items, scale);
    let card = Rgba::parse(CARD).expect("card");
    let mut raster = Raster::new(width, height);
    let mut painted: std::collections::HashSet<String> = Default::default();
    for item in items.iter() {
        if item.is_group() {
            if store.children(&item.id).is_empty() {
                paint_group(&mut raster, item, &store, camera, scale, &mut painted, 0);
            }
            continue;
        }
        if let Some(parent) = item.parent.as_ref().and_then(|p| store.get(p)).filter(|p| p.is_group()) {
            paint_group(&mut raster, &parent, &store, camera, scale, &mut painted, 0);
        }
        let m = item_matrix(item);
        let base = camera * Affine::new(m);
        match &item.kind {
            Kind::Image(_) => paint_image(&mut raster, item, base, scale, &images),
            _ => {
                paint_into(&mut raster, item, base, card, item.opacity);
            }
        }
    }
    Ok(raster.finish())
}

/// Each image the board shows, decoded at the largest size it shows (×1.5, never past its own).
fn decode_images(board: &Path, items: &[Arc<Item>], scale: f64) -> HashMap<String, Option<Arc<Pixmap>>> {
    let mut largest: HashMap<String, f64> = HashMap::new();
    for item in items {
        if let Kind::Image(image) = &item.kind {
            let entry = largest.entry(image_path(&image.src)).or_insert(0.);
            *entry = entry.max(item.scale * scale);
        }
    }
    largest
        .into_iter()
        .map(|(src, factor)| {
            let pixmap = file_of(board, &src).and_then(|file| {
                let info = image_cache::decode::probe(&file).ok()?;
                let factor = (factor * 1.5).min(1.);
                let size = if factor < 1. {
                    image_cache::Size::Fit(((info.width.max(info.height) as f64 * factor).round() as u32).max(1))
                } else {
                    image_cache::Size::Natural
                };
                let bitmap = image_cache::decode::decode(&file, size).ok()?;
                let (w, h) = (u16::try_from(bitmap.width).ok()?, u16::try_from(bitmap.height).ok()?);
                let mut rgba = bitmap.bgra;
                for pixel in rgba.chunks_exact_mut(4) {
                    pixel.swap(0, 2);
                }
                canvas_core::raster::pixmap_from_rgba(rgba, w, h).map(Arc::new)
            });
            (src, pixmap)
        })
        .collect()
}

/// The vault file an image names: vault paths, so the vault is the board's ancestor holding it.
fn file_of(board: &Path, src: &str) -> Option<PathBuf> {
    if src.is_empty() || src.split('/').any(|part| part.is_empty() || part == ".." || part.starts_with('.')) {
        return None;
    }
    board.ancestors().skip(1).map(|dir| dir.join(src)).find(|file| file.is_file())
}

/// `paintGroup`: a rounded card under its members (parents first), named when wide enough.
fn paint_group(
    raster: &mut Raster,
    group: &Arc<Item>,
    store: &BoardStore,
    camera: Affine,
    z: f64,
    painted: &mut std::collections::HashSet<String>,
    depth: usize,
) {
    if painted.contains(&group.id) || depth > 32 {
        return;
    }
    if let Some(parent) = group.parent.as_ref().and_then(|p| store.get(p)).filter(|p| p.is_group()) {
        paint_group(raster, &parent, store, camera, z, painted, depth + 1);
    }
    painted.insert(group.id.clone());
    let b = world_box(group, store);
    let info = group.group().cloned().unwrap_or_default();
    raster.set_transform(camera);
    let radius = (8. / z).min(8.);
    let path = KRect::new(b.x, b.y, b.x + b.w, b.y + b.h).to_rounded_rect(radius).to_path(0.1);
    let (fill, alpha) = match info.color {
        Some(color) => (note_color(color.as_str()), 0.55),
        None => (Rgba::parse(CARD).expect("card"), 0.6),
    };
    raster.fill(&path, fill.with_alpha((group.opacity * alpha) as f32));
    if let Some(name) = info.name.filter(|_| b.w * z > 60.) {
        let size = 12. / z;
        let shaped = shape(Face::new(Family::Sans, 600, false), size, &name);
        let ascent = canvas_core::text::metrics(Face::new(Family::Sans, 600, false), size).ascent;
        raster.push_clip(&KRect::new(b.x, b.y, b.x + b.w - 8. / z, b.y + b.h).to_path(0.1));
        raster.text(
            &shaped,
            b.x + 8. / z,
            b.y + 6. / z + ascent,
            Rgba::parse(TEXT).expect("text").with_alpha((group.opacity * 0.85) as f32),
        );
        raster.pop();
    }
}

fn note_color(name: &str) -> Rgba {
    let palette = &drawing::model::DARK_PALETTE;
    Rgba::parse(drawing::model::DrawColor::parse(name).map_or("#888", |c| palette.note(c))).unwrap_or(Rgba::parse(CARD).expect("card"))
}

/// `paintImage`: the crop of the picture over the item's box, or the placeholder of a missing file.
fn paint_image(raster: &mut Raster, item: &Item, base: Affine, z: f64, images: &HashMap<String, Option<Arc<Pixmap>>>) {
    let Kind::Image(image) = &item.kind else { return };
    let [cx, cy, cw, ch] = crop_of(image);
    raster.set_transform(base);
    let frame = KRect::new(-cw / 2., -ch / 2., cw / 2., ch / 2.);
    let Some(pixmap) = images.get(&image_path(&image.src)).cloned().flatten() else {
        raster.fill_rect(frame, Rgba::parse("rgba(128,128,140,0.12)").unwrap_or(Rgba { r: 128, g: 128, b: 140, a: 31 }));
        let px = 1. / (item.scale * z);
        let border = Rgba::parse("rgba(200,120,120,0.7)").unwrap_or(Rgba { r: 200, g: 120, b: 120, a: 179 });
        raster.stroke(&frame.to_path(0.1), border, &StrokeStyle { width: px, dash: Some(vec![6. * px, 4. * px]) });
        if cw / px > 120. {
            let muted = Rgba::parse(MUTED).expect("muted");
            for (text, size, weight, dy) in [("Missing image".to_owned(), 13., 600, -9.), (image_name(&image.src), 11., 500, 9.)] {
                let face = Face::new(Family::Sans, weight, false);
                let shaped = shape(face, size * px, &text);
                let metrics = canvas_core::text::metrics(face, size * px);
                // `textAlign: center`, `textBaseline: middle`.
                let baseline = dy * px + (metrics.ascent - metrics.descent) / 2.;
                raster.text(&shaped, -shaped.width / 2., baseline, muted);
            }
        }
        return;
    };
    let pixmap = if image.gray { Arc::new(grayscale(&pixmap)) } else { pixmap };
    let clip: BezPath = frame.to_path(0.1);
    raster.push_clip(&clip);
    raster.image(&pixmap, KRect::new(-cx - cw / 2., -cy - ch / 2., -cx - cw / 2. + image.w, -cy - ch / 2. + image.h), item.opacity as f32);
    raster.pop();
}

/// `filter: grayscale(1)`: the CSS luminance weights.
fn grayscale(pixmap: &Pixmap) -> Pixmap {
    let mut rgba = canvas_core::raster::rgba(pixmap);
    for pixel in rgba.chunks_exact_mut(4) {
        let (r, g, b) = (pixel[0] as f64, pixel[1] as f64, pixel[2] as f64);
        let y = (0.2126 * r + 0.7152 * g + 0.0722 * b).round().clamp(0., 255.) as u8;
        pixel[..3].fill(y);
    }
    canvas_core::raster::pixmap_from_rgba(rgba, pixmap.width(), pixmap.height()).expect("same size")
}
