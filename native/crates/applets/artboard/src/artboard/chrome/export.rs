//! Copy or export as PNG (`exportPng`): the selection or the whole board,
//! padded 16, at up to 8,192 pixels a side, on the theme's surface. Runs on
//! a background thread: each image decoded at about the size it is drawn,
//! notes and ink painted by the drawings' paint, all through `canvas_core`'s
//! raster.

use artboard::editor::ExportPlan;
use artboard::geometry::{item_matrix, world_box};
use artboard::model::{Item, Kind, crop_of, image_path};
use artboard::store::BoardStore;
use canvas_core::raster::kurbo::{Affine, Rect};
use canvas_core::raster::{Raster, Rgba};
use std::path::Path;
use std::sync::Arc;

pub fn render(items: &[Arc<Item>], plan: &ExportPlan, vault: &Path, background: Rgba, card: Rgba) -> Option<Vec<u8>> {
    let (width, height) = (plan.width.min(8192) as u16, plan.height.min(8192) as u16);
    let mut raster = Raster::new(width.max(1), height.max(1));
    raster.clear(background);
    let view = Affine::scale(plan.scale) * Affine::translate((-plan.area.x, -plan.area.y));
    let store = BoardStore::with(items.iter().map(|i| (**i).clone()).collect());
    for item in store.all().iter() {
        let m = item_matrix(item);
        let item_affine = view * Affine::new(m);
        match &item.kind {
            Kind::Group(group) => {
                let b = world_box(item, &store);
                raster.set_transform(view);
                let radius = (8. / plan.scale).min(8.);
                let path = drawing::paint::round_rect(b.w, b.h, radius, b.x, b.y);
                let fill = match group.color.and_then(|c| drawing::model::DrawColor::parse(c.as_str())) {
                    Some(color) => {
                        Rgba::parse(drawing::model::DARK_PALETTE.note(color)).unwrap_or(card).with_alpha(0.55 * item.opacity as f32)
                    }
                    None => card.with_alpha(0.6 * item.opacity as f32),
                };
                raster.fill(&path, fill);
            }
            Kind::Image(image) => {
                let crop = crop_of(image);
                let drawn = item.scale * plan.scale;
                let side = (image.w.max(image.h) * drawn.min(1.) * 1.5).ceil().max(1.) as u32;
                let Ok(bitmap) = image_cache::decode::decode(&vault.join(image_path(&image.src)), image_cache::Size::Fit(side)) else {
                    continue;
                };
                let Some(pixmap) = canvas_core::raster::pixmap_from_rgba(bitmap.to_rgba(), bitmap.width as u16, bitmap.height as u16)
                else {
                    continue;
                };
                raster.set_transform(item_affine);
                // The crop's frame clips the whole picture, placed so the crop lands centred.
                raster.push_clip(&canvas_core::raster::rect_path(Rect::new(-crop[2] / 2., -crop[3] / 2., crop[2] / 2., crop[3] / 2.)));
                let x0 = -crop[0] - crop[2] / 2.;
                let y0 = -crop[1] - crop[3] / 2.;
                raster.image(&Arc::new(pixmap), Rect::new(x0, y0, x0 + image.w, y0 + image.h), item.opacity as f32);
                raster.pop();
            }
            Kind::Note(_) | Kind::Stroke(_) => {
                let local = artboard::geometry::local_box(item);
                let scale = (item.scale * plan.scale).max(1e-3);
                if let Some(painted) = super::super::rasters::paint_item(item, [local.x, local.y, local.w, local.h], scale, card) {
                    let bytes = painted.texture.0.as_bytes(0).map(|b| b.to_vec()).unwrap_or_default();
                    let size = painted.texture.0.size(0);
                    let mut rgba = bytes;
                    for p in rgba.chunks_exact_mut(4) {
                        p.swap(0, 2);
                    }
                    let Some(pixmap) = canvas_core::raster::pixmap_from_rgba(rgba, size.width.0 as u16, size.height.0 as u16) else {
                        continue;
                    };
                    raster.set_transform(item_affine);
                    let [x, y, w, h] = painted.local;
                    raster.image(&Arc::new(pixmap), Rect::new(x, y, x + w, y + h), item.opacity as f32);
                }
            }
        }
    }
    Some(canvas_core::raster::encode_png(&raster.finish()))
}
