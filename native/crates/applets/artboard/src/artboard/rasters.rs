//! Notes and ink as pictures: each is painted by the Drawing applet's own
//! paint (`drawing::paint`, Electron's `paintShape` for the note's text and
//! the stroke's perfect-freehand outline, `render.ts`'s `paintItem`) into a
//! bitmap on a decoding thread, and drawn as a sprite with the item's
//! transform, like an image. So a rotated, mirrored or faded note costs the
//! GPU what an image does, and panning never paints anything.
//!
//! Bitmaps are kept per item at scales √2 apart (screen pixels per item
//! unit), at most 4096 pixels a side; while the scale a zoom needs paints,
//! the nearest one ready stands in, stretched. An item's bitmaps are keyed by
//! what they show (text, size, colours, points), so moving an item reuses
//! them and editing its text paints anew.

use crate::images::Texture;
use artboard::model::{DrawColor, Item, Kind, NOTE_MARGIN_COMFORTABLE, NOTE_MARGIN_COMPACT};
use canvas_core::raster::kurbo::Affine as KAffine;
use canvas_core::raster::{Raster, Rgba};
use drawing::model::{DrawFill, DrawFont, Shape, ShapeKind, TextAlign};
use image_cache::pool::{Pool, Priority};
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};

/// The largest bitmap side.
const MAX_SIDE: f64 = 4096.;

/// A painted item: its bitmap covers `local` (item units, the item's own
/// box before its transform) at `scale` pixels per unit.
pub struct Painted {
    pub texture: Texture,
    pub local: [f64; 4],
}

enum Slot {
    Pending,
    Ready(Arc<Painted>),
}

struct Entry {
    key: u64,
    levels: BTreeMap<i32, Slot>,
    used: u64,
}

#[derive(Default)]
struct State {
    entries: HashMap<String, Entry>,
    tick: u64,
    retired: Vec<Texture>,
    listeners: Vec<(u64, Arc<dyn Fn() + Send + Sync>)>,
    next_listener: u64,
    bytes: usize,
}

/// Bitmaps kept for items not drawn lately, before the oldest go.
const BUDGET: usize = 192 * 1024 * 1024;

/// The board's painted notes and ink (one per app; items have unique ids).
pub struct Rasters {
    state: Mutex<State>,
    pool: Pool,
}

pub fn rasters() -> &'static Rasters {
    static RASTERS: OnceLock<Rasters> = OnceLock::new();
    RASTERS.get_or_init(|| Rasters { state: Mutex::default(), pool: Pool::new("artboard-paint", 2) })
}

/// What an item looks like, as a key: everything its bitmap depends on.
fn content_key(item: &Item, card: Rgba) -> u64 {
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    match &item.kind {
        Kind::Note(note) => {
            0u8.hash(&mut hash);
            note.text.hash(&mut hash);
            note.w.to_bits().hash(&mut hash);
            note.h.to_bits().hash(&mut hash);
            note.compact.hash(&mut hash);
            note.color.map(DrawColor::as_str).hash(&mut hash);
            (card.r, card.g, card.b, card.a).hash(&mut hash);
        }
        Kind::Stroke(stroke) => {
            1u8.hash(&mut hash);
            (Arc::as_ptr(&stroke.points) as *const f64 as usize).hash(&mut hash);
            stroke.points.len().hash(&mut hash);
            stroke.color.as_str().hash(&mut hash);
            stroke.size.as_str().hash(&mut hash);
            stroke.dash.as_str().hash(&mut hash);
        }
        _ => {}
    }
    hash.finish()
}

/// The bucket for `scale` pixels per unit: √2 steps.
fn bucket(scale: f64) -> i32 {
    (scale.max(1e-4).log2() * 2.).round() as i32
}

impl Rasters {
    pub fn subscribe(&self, listener: impl Fn() + Send + Sync + 'static) -> u64 {
        let mut state = self.state.lock().unwrap();
        state.next_listener += 1;
        let id = state.next_listener;
        state.listeners.push((id, Arc::new(listener)));
        id
    }

    pub fn unsubscribe(&self, id: u64) {
        self.state.lock().unwrap().listeners.retain(|(other, _)| *other != id);
    }

    /// The best bitmap of a note or stroke for drawing at `scale` screen
    /// pixels per item unit (`local` is its box); asks for a sharper one.
    pub fn get(&'static self, item: &Arc<Item>, local: [f64; 4], scale: f64, card: Rgba) -> Option<Arc<Painted>> {
        let side = local[2].max(local[3]).max(1.);
        let scale = scale.min(MAX_SIDE / side);
        let want = bucket(scale);
        let key = content_key(item, card);
        let mut state = self.state.lock().unwrap();
        let tick = state.tick;
        let entry = state.entries.entry(item.id.clone()).or_insert_with(|| Entry { key, levels: BTreeMap::new(), used: tick });
        if entry.key != key {
            // The item changed: its old bitmaps stand in until the new one paints.
            let old = std::mem::take(&mut entry.levels);
            entry.key = key;
            let stand_in = old.into_iter().rev().find_map(|(_, slot)| match slot {
                Slot::Ready(painted) => Some(painted),
                Slot::Pending => None,
            });
            if let Some(painted) = stand_in {
                entry.levels.insert(i32::MIN, Slot::Ready(painted));
            }
        }
        entry.used = tick;
        let request = !entry.levels.contains_key(&want);
        if request {
            entry.levels.insert(want, Slot::Pending);
        }
        let best = match entry.levels.get(&want) {
            Some(Slot::Ready(painted)) => Some(painted.clone()),
            _ => entry
                .levels
                .iter()
                .filter_map(|(level, slot)| match slot {
                    Slot::Ready(painted) => Some((*level, painted.clone())),
                    Slot::Pending => None,
                })
                // The stand-in sits at `i32::MIN`: widen before subtracting.
                .min_by_key(|(level, _)| (i64::from(*level) - i64::from(want)).abs())
                .map(|(_, painted)| painted),
        };
        drop(state);
        if request {
            let item = item.clone();
            let real = 2f64.powf(want as f64 / 2.).min(MAX_SIDE / side);
            self.pool.push(Priority::First, move || rasters().paint(item, key, want, local, real, card));
        }
        best
    }

    /// Once per drawn frame; past the budget, items not drawn lately let go.
    pub fn tick(&self) {
        let mut state = self.state.lock().unwrap();
        state.tick += 1;
        if state.bytes <= BUDGET {
            return;
        }
        let tick = state.tick;
        let mut old: Vec<(u64, String)> =
            state.entries.iter().filter(|(_, e)| tick - e.used > 8).map(|(id, e)| (e.used, id.clone())).collect();
        old.sort();
        for (_, id) in old {
            if state.bytes <= BUDGET / 4 * 3 {
                break;
            }
            if let Some(entry) = state.entries.remove(&id) {
                for slot in entry.levels.into_values() {
                    if let Slot::Ready(painted) = slot {
                        state.bytes -= painted.texture.bytes();
                        state.retired.push(painted.texture.clone());
                    }
                }
            }
        }
    }

    /// Textures let go of since the last call, for the atlas to drop.
    pub fn drain_retired(&self) -> Vec<Texture> {
        match self.state.try_lock() {
            Ok(mut state) => std::mem::take(&mut state.retired),
            Err(_) => Vec::new(),
        }
    }

    fn paint(&self, item: Arc<Item>, key: u64, level: i32, local: [f64; 4], scale: f64, card: Rgba) {
        let painted = paint_item(&item, local, scale, card).map(Arc::new);
        let listeners = {
            let mut state = self.state.lock().unwrap();
            let Some(entry) = state.entries.get_mut(&item.id).filter(|e| e.key == key) else { return };
            match painted {
                Some(painted) => {
                    // The stand-in goes once the item's own bitmap is here.
                    let mut freed = 0;
                    if let Some(Slot::Ready(old)) = entry.levels.remove(&i32::MIN) {
                        freed = old.texture.bytes();
                        state.retired.push(old.texture.clone());
                    }
                    let bytes = painted.texture.bytes();
                    let entry = state.entries.get_mut(&item.id).expect("entry");
                    entry.levels.insert(level, Slot::Ready(painted));
                    state.bytes = state.bytes + bytes - freed;
                }
                None => {
                    entry.levels.remove(&level);
                    return;
                }
            }
            state.listeners.iter().map(|(_, l)| l.clone()).collect::<Vec<_>>()
        };
        for listener in listeners {
            listener();
        }
    }
}

/// The drawings' text shape a note's Markdown is painted as (`noteText`).
pub fn note_shape(item: &Item, note: &artboard::model::Note) -> Shape {
    let margin = if note.compact { NOTE_MARGIN_COMPACT } else { NOTE_MARGIN_COMFORTABLE };
    Shape {
        id: item.id.clone(),
        index: "a0".into(),
        x: -note.w / 2. + margin,
        y: -note.h / 2. + margin,
        rotation: 0.,
        opacity: 1.,
        color: drawing::model::DrawColor::Black,
        size: drawing::model::DrawSize::S,
        fill: DrawFill::None,
        dash: drawing::model::DrawDash::Draw,
        locked: false,
        groups: Vec::new(),
        frame: None,
        page: None,
        link: None,
        kind: ShapeKind::Text {
            text: note.text.clone(),
            w: note.w - margin * 2.,
            h: note.h - margin * 2.,
            font: DrawFont::Sans,
            align: TextAlign::Start,
            auto_size: false,
            scale: 1.,
        },
    }
}

/// The drawings' freehand shape a stroke is painted as (`strokeShape`).
fn stroke_shape(item: &Item, stroke: &artboard::model::Stroke) -> Shape {
    let pick = |name: &str| name.to_owned();
    Shape {
        id: item.id.clone(),
        index: "a0".into(),
        x: 0.,
        y: 0.,
        rotation: 0.,
        opacity: 1.,
        color: drawing::model::DrawColor::parse(&pick(stroke.color.as_str())).unwrap_or(drawing::model::DrawColor::Black),
        size: drawing::model::DrawSize::parse(&pick(stroke.size.as_str())).unwrap_or(drawing::model::DrawSize::M),
        fill: DrawFill::None,
        dash: drawing::model::DrawDash::parse(&pick(stroke.dash.as_str())).unwrap_or(drawing::model::DrawDash::Draw),
        locked: false,
        groups: Vec::new(),
        frame: None,
        page: None,
        link: None,
        kind: ShapeKind::Draw { points: stroke.points.to_vec(), pen: false, closed: false },
    }
}

fn no_images(_: &str) -> Option<Arc<canvas_core::raster::Pixmap>> {
    None
}

/// Paints a note (its card and text) or a stroke into a bitmap covering
/// `local` at `scale` pixels per unit (`paintItem`, without the transform).
pub fn paint_item(item: &Item, local: [f64; 4], scale: f64, card: Rgba) -> Option<Painted> {
    let width = (local[2] * scale).ceil().clamp(1., MAX_SIDE) as u16;
    let height = (local[3] * scale).ceil().clamp(1., MAX_SIDE) as u16;
    let mut raster = Raster::new(width, height);
    let base = KAffine::scale(scale) * KAffine::translate((-local[0], -local[1]));
    if !paint_into(&mut raster, item, base, card, 1.) {
        return None;
    }
    let pixmap = raster.finish();
    let bitmap = image_cache::Bitmap { width: width as u32, height: height as u32, bgra: canvas_core::raster::bgra(&pixmap) };
    Some(Painted { texture: Texture::from_bitmap(bitmap), local: [local[0], local[1], width as f64 / scale, height as f64 / scale] })
}

/// Paints a note or a stroke into `raster`, `base` taking the item's own
/// units to pixels, at `opacity` (`paintItem`'s body; previews pass the
/// item's opacity, the canvas fades the bitmap instead). False for other kinds.
pub fn paint_into(raster: &mut Raster, item: &Item, base: KAffine, card: Rgba, opacity: f64) -> bool {
    let palette = &drawing::model::DARK_PALETTE;
    let images: &(dyn Fn(&str) -> Option<Arc<canvas_core::raster::Pixmap>> + Sync) = &no_images;
    match &item.kind {
        Kind::Note(note) => {
            raster.set_transform(base);
            let radius = 6f64.min(note.w / 8.);
            let path = drawing::paint::round_rect(note.w, note.h, radius, -note.w / 2., -note.h / 2.);
            let fill = match note.color {
                Some(color) => {
                    Rgba::parse(drawing::model::DrawColor::parse(color.as_str()).map_or("#888", |c| palette.note(c))).unwrap_or(card)
                }
                None => card,
            };
            raster.fill(&path, fill.with_alpha(opacity as f32));
            let shape = note_shape(item, note);
            drawing::render::render_paint(raster, &drawing::paint::paint_shape(&shape, palette), base, images, opacity, false);
        }
        Kind::Stroke(stroke) => {
            let shape = stroke_shape(item, stroke);
            drawing::render::render_paint(raster, &drawing::paint::paint_shape(&shape, palette), base, images, opacity, false);
        }
        _ => return false,
    }
    true
}
