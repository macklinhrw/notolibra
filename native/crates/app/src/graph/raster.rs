//! The edge layer's picture: antialiased lines rasterized off the main
//! thread into one image, drawn while the layout is at rest.
//!
//! Every frame of the window replays what the stage painted, so a live path
//! of 26,000 edges (158,000 vertices) cost about 5 ms of each editor frame
//! beside a resting graph. One image costs a sprite. Each pixel keeps the
//! largest coverage of the lines over it, as one canvas `stroke()` of many
//! subpaths does: crossing edges don't darken. The stage draws it at the
//! canvas's edge opacity (0.3, or 0.12 while a node is hovered).

use gpui_kit::*;
use std::sync::Arc;

/// Lines (x0, y0, x1, y1) in image pixels, `width` pixels thick, in `color`
/// at `opacity` (straight alpha), into a `w` × `h` BGRA image.
pub fn lines(segments: &[[f32; 4]], w: u32, h: u32, width: f32, color: Rgba, opacity: f32) -> Option<Arc<RenderImage>> {
    let (wu, hu) = (w as usize, h as usize);
    let mut coverage = vec![0u8; wu * hu];
    let half = width / 2.;
    for &[x0, y0, x1, y1] in segments {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let length2 = dx * dx + dy * dy;
        if length2 < 0.25 {
            continue;
        }
        let steep = dy.abs() > dx.abs();
        // Walk the major axis one pixel at a time; cover the minor axis
        // around the line by the pixel centre's distance to the segment.
        let (a0, a1) = if steep { (y0.min(y1), y0.max(y1)) } else { (x0.min(x1), x0.max(x1)) };
        let limit = if steep { h as f32 } else { w as f32 };
        let start = (a0 - half - 1.).floor().max(0.) as i64;
        let end = (a1 + half + 1.).ceil().min(limit - 1.) as i64;
        let reach = half + 1.5;
        for major in start..=end {
            let m = major as f32 + 0.5;
            // The line's minor coordinate here.
            let t = if steep { (m - y0) / dy } else { (m - x0) / dx };
            let t = t.clamp(0., 1.);
            let c = if steep { x0 + dx * t } else { y0 + dy * t };
            // Widen the window for shallow-but-not-flat lines.
            let slope = if steep { (dx / dy).abs() } else { (dy / dx).abs() };
            let spread = reach * (1. + slope * slope).sqrt();
            let lo = (c - spread).floor().max(0.) as i64;
            let hi = (c + spread).ceil().min(if steep { w as f32 } else { h as f32 } - 1.) as i64;
            for minor in lo..=hi {
                let (px, py) = if steep { (minor as f32 + 0.5, m) } else { (m, minor as f32 + 0.5) };
                // Distance from the pixel centre to the segment.
                let u = (((px - x0) * dx + (py - y0) * dy) / length2).clamp(0., 1.);
                let (qx, qy) = (x0 + dx * u - px, y0 + dy * u - py);
                let d = (qx * qx + qy * qy).sqrt();
                let cover = (half + 0.5 - d).clamp(0., 1.);
                if cover > 0. {
                    let (x, y) = if steep { (minor as usize, major as usize) } else { (major as usize, minor as usize) };
                    if x < wu && y < hu {
                        let value = (cover * 255.).round() as u8;
                        let slot = &mut coverage[y * wu + x];
                        if value > *slot {
                            *slot = value;
                        }
                    }
                }
            }
        }
    }
    let (b, g, r) = ((color.b * 255.).round() as u8, (color.g * 255.).round() as u8, (color.r * 255.).round() as u8);
    let mut bgra = Vec::with_capacity(wu * hu * 4);
    for alpha in coverage {
        bgra.extend_from_slice(&[b, g, r, (f32::from(alpha) * opacity).round() as u8]);
    }
    let buffer = image::RgbaImage::from_raw(w, h, bgra)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

/// The same picture with its opacity multiplied by `factor`.
pub fn scaled(image: &RenderImage, factor: f32) -> Option<Arc<RenderImage>> {
    let size = image.size(0);
    let mut bytes = image.as_bytes(0)?.to_vec();
    for pixel in bytes.chunks_exact_mut(4) {
        pixel[3] = (f32::from(pixel[3]) * factor).round() as u8;
    }
    let buffer = image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, bytes)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would replace the standard one.
    use super::lines;
    use gpui_kit::Rgba;

    #[test]
    fn covers_lines_without_darkening_crossings() {
        let color = Rgba { r: 1., g: 0.5, b: 0.25, a: 1. };
        let image = lines(&[[2., 10., 30., 10.], [16., 2., 16., 30.], [2., 2., 30., 30.]], 32, 32, 1.6, color, 1.).unwrap();
        let bytes = image.as_bytes(0).unwrap();
        let alpha = |x: usize, y: usize| bytes[(y * 32 + x) * 4 + 3];
        // On the horizontal line, beside it, at a crossing.
        assert!(alpha(8, 9) > 200 && alpha(8, 10) > 200, "{} {}", alpha(8, 9), alpha(8, 10));
        assert_eq!(alpha(8, 14), 0);
        // Where the vertical line crosses the horizontal one, no darker.
        assert_eq!(alpha(16, 10), alpha(8, 10));
        // The colour is straight, in BGRA order.
        assert_eq!(&bytes[(10 * 32 + 8) * 4..(10 * 32 + 8) * 4 + 3], &[64, 128, 255]);
        // A diagonal is continuous.
        assert!((4..28).all(|i| alpha(i, i) > 200));
        // A dimmed copy keeps colour and scales opacity.
        let dim = super::scaled(&image, 0.4).unwrap();
        assert_eq!(dim.as_bytes(0).unwrap()[(20 * 32 + 20) * 4 + 3], 102);
    }
}
