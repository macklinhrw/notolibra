//! Decoded pixels: straight (not premultiplied) alpha, BGRA byte order, rows
//! packed without padding. That is what gpui's `RenderImage` frames hold and
//! its sprite pipeline blends (`SourceAlpha`, `OneMinusSourceAlpha`).

#[derive(Clone, PartialEq, Eq)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl std::fmt::Debug for Bitmap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Bitmap({}×{})", self.width, self.height)
    }
}

impl Bitmap {
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height, bgra: vec![0; width as usize * height as usize * 4] }
    }

    /// From RGBA bytes (the `image` crate's order).
    pub fn from_rgba(width: u32, height: u32, mut rgba: Vec<u8>) -> Self {
        for pixel in rgba.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        Self { width, height, bgra: rgba }
    }

    /// RGBA bytes, for palettes and encoders.
    pub fn to_rgba(&self) -> Vec<u8> {
        let mut rgba = self.bgra.clone();
        for pixel in rgba.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        rgba
    }

    pub fn bytes(&self) -> usize {
        self.bgra.len()
    }

    /// The pixel at (x, y) as RGBA, if inside.
    pub fn rgba_at(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let at = (y as usize * self.width as usize + x as usize) * 4;
        let p = &self.bgra[at..at + 4];
        Some([p[2], p[1], p[0], p[3]])
    }

    /// The rectangle `x, y, w, h` (clamped to the bitmap) as a new bitmap.
    pub fn crop(&self, x: u32, y: u32, w: u32, h: u32) -> Bitmap {
        let x = x.min(self.width);
        let y = y.min(self.height);
        let w = w.min(self.width - x);
        let h = h.min(self.height - y);
        let mut out = Vec::with_capacity(w as usize * h as usize * 4);
        let stride = self.width as usize * 4;
        for row in y..y + h {
            let start = row as usize * stride + x as usize * 4;
            out.extend_from_slice(&self.bgra[start..start + w as usize * 4]);
        }
        Bitmap { width: w, height: h, bgra: out }
    }

    /// Whether every pixel is opaque.
    pub fn opaque(&self) -> bool {
        self.bgra.chunks_exact(4).all(|p| p[3] == 255)
    }
}

/// Premultiplied BGRA (CoreGraphics' bitmap contexts) to straight alpha, in place.
pub fn unpremultiply(bgra: &mut [u8]) {
    for p in bgra.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a == 255 {
            continue;
        }
        if a == 0 {
            p[0] = 0;
            p[1] = 0;
            p[2] = 0;
            continue;
        }
        for c in &mut p[..3] {
            *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
        }
    }
}

/// Straight BGRA to premultiplied, in place (for encoders that take it).
pub fn premultiply(bgra: &mut [u8]) {
    for p in bgra.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a == 255 {
            continue;
        }
        for c in &mut p[..3] {
            *c = ((*c as u32 * a + 127) / 255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgba_round_trip_and_crop() {
        let rgba: Vec<u8> = (0..4 * 3 * 2).map(|i| i as u8).collect();
        let bitmap = Bitmap::from_rgba(3, 2, rgba.clone());
        assert_eq!(bitmap.to_rgba(), rgba);
        assert_eq!(bitmap.rgba_at(1, 1), Some([16, 17, 18, 19]));
        let crop = bitmap.crop(1, 0, 5, 5);
        assert_eq!((crop.width, crop.height), (2, 2));
        assert_eq!(crop.rgba_at(0, 1), Some([16, 17, 18, 19]));
    }

    #[test]
    fn premultiplied_alpha_round_trips() {
        let mut pixels = vec![200, 100, 50, 128, 10, 20, 30, 255, 99, 99, 99, 0];
        premultiply(&mut pixels);
        assert_eq!(&pixels[..4], &[100, 50, 25, 128]);
        unpremultiply(&mut pixels);
        assert_eq!(&pixels[..4], &[199, 100, 50, 128]);
        assert_eq!(&pixels[4..8], &[10, 20, 30, 255]);
        assert_eq!(&pixels[8..], &[0, 0, 0, 0]);
    }
}
