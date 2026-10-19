//! Levels too large for one texture page cut into tiles.
//!
//! gpui's sprite atlas allocates 1024² pages, and a texture larger than one
//! gets a page of its own; a 6000 × 4000 level would also have to reach the
//! GPU whole before any of it shows. Levels up to [`SINGLE`] texels a side
//! stay whole. Larger ones become tiles of [`CORE`] texels with a texel of
//! the neighbouring pixels around each (1024 in all, one page), so only the
//! tiles on screen are uploaded and bilinear sampling at a tile's edge reads
//! real neighbours: tiles meet without a seam.

use crate::bitmap::Bitmap;

/// The longest side kept in one piece.
pub const SINGLE: u32 = 2048;
/// A tile's own texels a side; with a texel of gutter around, 1024.
pub const CORE: u32 = 1022;

/// One piece of a level.
#[derive(Clone, Debug)]
pub struct Tile<T> {
    /// The tile's own region, in the level's pixels.
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    /// Where that region starts in the payload's pixels (the gutter before it).
    pub inset_x: u32,
    pub inset_y: u32,
    pub payload: T,
    /// The payload's decoded size in bytes.
    pub bytes: usize,
}

/// The pieces of `bitmap`, each with its gutter: one when it fits [`SINGLE`].
pub fn split(bitmap: Bitmap) -> Vec<Tile<Bitmap>> {
    if bitmap.width <= SINGLE && bitmap.height <= SINGLE {
        let (w, h, bytes) = (bitmap.width, bitmap.height, bitmap.bytes());
        return vec![Tile { x: 0, y: 0, w, h, inset_x: 0, inset_y: 0, payload: bitmap, bytes }];
    }
    let mut tiles = Vec::new();
    let mut y = 0;
    while y < bitmap.height {
        let h = CORE.min(bitmap.height - y);
        let mut x = 0;
        while x < bitmap.width {
            let w = CORE.min(bitmap.width - x);
            let (gx, gy) = (x.saturating_sub(1), y.saturating_sub(1));
            let gw = (x + w + 1).min(bitmap.width) - gx;
            let gh = (y + h + 1).min(bitmap.height) - gy;
            let piece = bitmap.crop(gx, gy, gw, gh);
            let bytes = piece.bytes();
            tiles.push(Tile { x, y, w, h, inset_x: x - gx, inset_y: y - gy, payload: piece, bytes });
            x += w;
        }
        y += h;
    }
    tiles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_levels_stay_whole() {
        let tiles = split(Bitmap::new(2048, 100));
        assert_eq!(tiles.len(), 1);
        assert_eq!((tiles[0].w, tiles[0].h, tiles[0].inset_x), (2048, 100, 0));
    }

    #[test]
    fn large_levels_tile_with_gutters() {
        let mut bitmap = Bitmap::new(2500, 1100);
        // Mark each pixel with its column so gutters can be checked.
        for y in 0..bitmap.height {
            for x in 0..bitmap.width {
                let at = ((y * bitmap.width + x) * 4) as usize;
                bitmap.bgra[at] = (x % 251) as u8;
            }
        }
        let tiles = split(bitmap);
        assert_eq!(tiles.len(), 3 * 2);
        // The cores cover the level exactly.
        let area: u32 = tiles.iter().map(|t| t.w * t.h).sum();
        assert_eq!(area, 2500 * 1100);
        let second = &tiles[1];
        assert_eq!((second.x, second.y, second.w, second.inset_x, second.inset_y), (1022, 0, 1022, 1, 0));
        assert_eq!((second.payload.width, second.payload.height), (1024, 1023));
        // The gutter column is the neighbour's last column.
        assert_eq!(second.payload.bgra[0], (1021 % 251) as u8);
        let last = tiles.last().unwrap();
        assert_eq!((last.x, last.y, last.w, last.h), (2044, 1022, 456, 78));
        assert_eq!((last.payload.width, last.payload.height), (457, 79));
    }
}
