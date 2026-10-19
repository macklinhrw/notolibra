//! Dominant colours of an image (`src/library/palette.ts`), from the RGBA
//! pixels of a small copy (the Electron worker draws the 256-pixel thumbnail
//! at 96 × 96).

use crate::js;
use crate::query::color_distance;
use std::collections::HashMap;

fn hex(r: f64, g: f64, b: f64) -> String {
    format!("{:02x}{:02x}{:02x}", js::round(r) as u8, js::round(g) as u8, js::round(b) as u8)
}

struct Colour {
    hex: String,
    r: f64,
    g: f64,
    b: f64,
    n: f64,
}

/// `extractPalette(pixels, count)`: colours most first, with their share in
/// percent (one decimal). Pixels are bucketed at 5 bits per channel; the
/// largest buckets become colours, and buckets within ΔE 12 of a chosen
/// colour join it (weighted mean), so near-identical shades don't crowd out
/// distinct ones. Pixels less than half opaque are ignored.
pub fn extract_palette(pixels: &[u8], count: usize) -> Vec<(String, f64)> {
    // Buckets in the order they first appear, so equal counts sort as the Map does.
    let mut index: HashMap<u32, usize> = HashMap::new();
    let mut buckets: Vec<[f64; 4]> = Vec::new();
    let mut total = 0f64;
    for pixel in pixels.chunks_exact(4) {
        if pixel[3] < 128 {
            continue;
        }
        let (r, g, b) = (pixel[0], pixel[1], pixel[2]);
        let key = (u32::from(r) >> 3) << 10 | (u32::from(g) >> 3) << 5 | (u32::from(b) >> 3);
        let at = *index.entry(key).or_insert_with(|| {
            buckets.push([0.; 4]);
            buckets.len() - 1
        });
        let bucket = &mut buckets[at];
        bucket[0] += f64::from(r);
        bucket[1] += f64::from(g);
        bucket[2] += f64::from(b);
        bucket[3] += 1.;
        total += 1.;
    }
    if total == 0. {
        return Vec::new();
    }
    buckets.sort_by(|a, b| b[3].total_cmp(&a[3]));
    let mut chosen: Vec<Colour> = Vec::new();
    for [r, g, b, n] in buckets {
        let colour = hex(r / n, g / n, b / n);
        if let Some(near) = chosen.iter_mut().find(|c| color_distance(&c.hex, &colour) < 12.) {
            near.r += r;
            near.g += g;
            near.b += b;
            near.n += n;
            near.hex = hex(near.r / near.n, near.g / near.n, near.b / near.n);
        } else if chosen.len() < count * 3 {
            chosen.push(Colour { hex: colour, r, g, b, n });
        }
    }
    chosen.sort_by(|a, b| b.n.total_cmp(&a.n));
    chosen.into_iter().take(count).map(|c| (c.hex, js::round(c.n / total * 1000.) / 10.)).collect()
}

/// The palette worker's whole job: up to eight colours.
pub fn palette_of(pixels: &[u8]) -> Vec<(String, f64)> {
    extract_palette(pixels, 8)
}
