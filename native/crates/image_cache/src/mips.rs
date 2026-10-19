//! Mip levels after PureRef, as `src/artboard/images.ts` defines them: level
//! k shows the image at 0.4ᵏ of its size and is stored half again larger, so
//! a level stays sharp until the next one takes over.

/// PureRef's mip ratio.
pub const MIP_RATIO: f64 = 0.4;
/// Levels kept per image (`maxLevels`).
pub const MAX_LEVELS: u32 = 10;
/// Levels are stored this much larger than their nominal scale (`mipMargin`).
pub const MIP_MARGIN: f64 = 1.5;

/// `mipLevel`: the level for an on-screen scale (screen pixels per image
/// pixel): 0 while above 0.4, 1 down to 0.16, and so on.
pub fn mip_level(lod: f64, levels: u32) -> u32 {
    if !(lod > 0.) {
        return levels - 1;
    }
    let mut level = 0;
    while level < levels - 1 && MIP_RATIO.powi(level as i32 + 1) >= lod {
        level += 1;
    }
    level
}

/// `sharpLevel`: the smallest level that still has at least one stored
/// pixel per screen pixel.
pub fn sharp_level(lod: f64, levels: u32) -> u32 {
    if !(lod > 0.) {
        return levels - 1;
    }
    let mut level = 0;
    while level < levels - 1 && MIP_RATIO.powi(level as i32 + 1) * MIP_MARGIN >= lod {
        level += 1;
    }
    level
}

/// `mipSize`: a side's length at a level (JavaScript's `Math.round`).
pub fn mip_size(side: u32, level: u32) -> u32 {
    if level == 0 {
        return side;
    }
    let nominal = js_round(side as f64 * MIP_RATIO.powi(level as i32));
    (js_round(nominal * MIP_MARGIN) as u32).max(1)
}

/// `Math.round`: halves round toward +∞.
pub fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/artboard.test.ts, "picks mip levels at 0.4ᵏ", then more.
    #[test]
    fn levels_and_sizes() {
        assert_eq!(mip_level(1., MAX_LEVELS), 0);
        assert_eq!(mip_level(0.5, MAX_LEVELS), 0);
        assert_eq!(mip_level(0.3, MAX_LEVELS), 1);
        assert_eq!(mip_level(0.1, MAX_LEVELS), 2);
        assert_eq!(mip_level(1e-9, MAX_LEVELS), 9);
        assert_eq!(mip_size(1000, 0), 1000);
        assert_eq!(mip_size(1000, 1), 600);
        assert_eq!(mip_level(0.41, MAX_LEVELS), 0);
        assert_eq!(mip_level(0.4, MAX_LEVELS), 1);
        assert_eq!(mip_level(0.17, MAX_LEVELS), 1);
        assert_eq!(mip_level(0.16, MAX_LEVELS), 2);
        assert_eq!(mip_level(0., MAX_LEVELS), MAX_LEVELS - 1);
        assert_eq!(mip_level(1e-9, MAX_LEVELS), MAX_LEVELS - 1);
        // Levels are stored 1.5× larger, so the sharp level steps down later.
        assert_eq!(sharp_level(0.61, MAX_LEVELS), 0);
        assert_eq!(sharp_level(0.6, MAX_LEVELS), 1);
        assert_eq!(sharp_level(0.24, MAX_LEVELS), 2);
        assert_eq!(mip_size(4000, 0), 4000);
        assert_eq!(mip_size(4000, 1), 2400);
        assert_eq!(mip_size(4000, 3), 384);
        assert_eq!(mip_size(1, 9), 1);
        // The first level a board decodes for a 4000 px photo (256 px wanted).
        assert_eq!(mip_level(256. / 4000., MAX_LEVELS), 3);
    }
}
