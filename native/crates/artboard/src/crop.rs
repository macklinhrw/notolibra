//! Crop maths (`src/artboard/editor.ts`): a crop is a region of image pixels,
//! and changing it moves the item by the region's offset, so pixels never
//! move on the board. Also `imagePixel` (`render.ts`).

use crate::geometry::{Point, Rect, apply, box_corners, invert, item_matrix, point};
use crate::model::{Crop, Item, clamp_crop, crop_of};

/// The eight crop and transform-box handles, in the hit test's order
/// (`handleOrder`: corners clockwise from the top-left, then edges).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Handle {
    Nw,
    Ne,
    Se,
    Sw,
    N,
    E,
    S,
    W,
}

impl Handle {
    pub const ORDER: [Handle; 8] = [Handle::Nw, Handle::Ne, Handle::Se, Handle::Sw, Handle::N, Handle::E, Handle::S, Handle::W];
    pub fn index(self) -> usize {
        Self::ORDER.iter().position(|h| *h == self).unwrap_or(0)
    }
    /// The handle across the box (`opposite`).
    pub fn opposite(self) -> usize {
        match self {
            Handle::Nw => 2,
            Handle::Ne => 3,
            Handle::Se => 0,
            Handle::Sw => 1,
            Handle::N => 6,
            Handle::E => 7,
            Handle::S => 4,
            Handle::W => 5,
        }
    }
    fn has(self, side: char) -> bool {
        let name = match self {
            Handle::Nw => "nw",
            Handle::Ne => "ne",
            Handle::Se => "se",
            Handle::Sw => "sw",
            Handle::N => "n",
            Handle::E => "e",
            Handle::S => "s",
            Handle::W => "w",
        };
        name.contains(side)
    }
    pub fn is_corner(self) -> bool {
        matches!(self, Handle::Nw | Handle::Ne | Handle::Se | Handle::Sw)
    }
}

/// `frameHandles`: corners then edge midpoints, in [`Handle::ORDER`].
pub fn frame_handles(points: &[Point; 4]) -> [Point; 8] {
    let mid = |a: Point, b: Point| point((a.x + b.x) / 2., (a.y + b.y) / 2.);
    [
        points[0],
        points[1],
        points[2],
        points[3],
        mid(points[0], points[1]),
        mid(points[1], points[2]),
        mid(points[2], points[3]),
        mid(points[3], points[0]),
    ]
}

/// `imagePixel`: world point → image pixel (0, 0 is the image's top-left).
pub fn image_pixel(item: &Item, p: Point) -> Point {
    let local = apply(&invert(&item_matrix(item)), p);
    let [cx, cy, cw, ch] = item.image().map(crop_of).unwrap_or_default();
    point(local.x + cw / 2. + cx, local.y + ch / 2. + cy)
}

/// `recrop`: sets a new crop and moves the item so the picture stays where it was.
pub fn recrop(item: &Item, crop: Crop) -> Item {
    let Some(image) = item.image() else { return item.clone() };
    let [ox, oy, ow, oh] = crop_of(image);
    let next = clamp_crop(crop, image.w, image.h);
    let shift = point(next[0] + next[2] / 2. - (ox + ow / 2.), next[1] + next[3] / 2. - (oy + oh / 2.));
    let m = item_matrix(item);
    let mut result = item.clone();
    result.x += m[0] * shift.x + m[2] * shift.y;
    result.y += m[1] * shift.x + m[3] * shift.y;
    if let Some(image) = result.image_mut() {
        image.crop = Some(next);
    }
    if next[0] == 0. && next[1] == 0. && next[2] == image.w && next[3] == image.h {
        result.image_mut().expect("image").crop = None;
    }
    result
}

/// `cropToBox`: the visible region shrinks to the part inside `area` (world units).
pub fn crop_to_box(item: &Item, area: &Rect) -> Option<Item> {
    let image = item.image()?;
    let points = box_corners(area).map(|p| image_pixel(item, p));
    let [cx, cy, cw, ch] = crop_of(image);
    let min_x = points.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
    let min_y = points.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
    let max_x = points.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
    let max_y = points.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
    let (x0, y0) = (cx.max(min_x), cy.max(min_y));
    let (x1, y1) = ((cx + cw).min(max_x), (cy + ch).min(max_y));
    if x1 - x0 < 1. || y1 - y0 < 1. {
        return None;
    }
    Some(recrop(item, [x0, y0, x1 - x0, y1 - y0]))
}

/// `panCrop`: the frame stays, the picture slides with the pointer (world delta).
pub fn pan_crop(item: &Item, dx: f64, dy: f64) -> Item {
    let Some(image) = item.image() else { return item.clone() };
    let inverse = invert(&item_matrix(item));
    let local = point(inverse[0] * dx + inverse[2] * dy, inverse[1] * dx + inverse[3] * dy);
    let [cx, cy, cw, ch] = crop_of(image);
    let next = clamp_crop([cx - local.x, cy - local.y, cw, ch], image.w, image.h);
    let mut result = item.clone();
    let whole = next[2] == image.w && next[3] == image.h;
    if let Some(image) = result.image_mut() {
        image.crop = (!whole).then_some(next);
    }
    result
}

/// `zoomCrop`: the frame keeps its size on the board while the picture
/// scales about its centre.
pub fn zoom_crop(item: &Item, factor: f64) -> Item {
    let Some(image) = item.image() else { return item.clone() };
    let [cx, cy, cw, ch] = crop_of(image);
    let factor = factor.max(cw / image.w).max(ch / image.h);
    let (w, h) = (cw / factor, ch / factor);
    let next = clamp_crop([cx + cw / 2. - w / 2., cy + ch / 2. - h / 2., w, h], image.w, image.h);
    let mut result = item.clone();
    result.scale = (item.scale * (cw / next[2])).min(1e5);
    let whole = next[2] == image.w && next[3] == image.h;
    if let Some(image) = result.image_mut() {
        image.crop = (!whole).then_some(next);
    }
    result
}

/// `dragCropHandle`: crop handles move edges in image pixels; `keep_aspect`
/// (⇧) keeps the crop's aspect ratio at corners.
pub fn drag_crop_handle(start: &Item, handle: Handle, pixel: Point, keep_aspect: bool) -> Item {
    let Some(image) = start.image() else { return start.clone() };
    let [cx, cy, cw, ch] = crop_of(image);
    let min = (image.w.min(image.h) / 100.).max(1.);
    let (mut x0, mut y0, mut x1, mut y1) = (cx, cy, cx + cw, cy + ch);
    let px = pixel.x.clamp(0., image.w);
    let py = pixel.y.clamp(0., image.h);
    if handle.has('w') {
        x0 = px.min(x1 - min);
    }
    if handle.has('e') {
        x1 = px.max(x0 + min);
    }
    if handle.has('n') {
        y0 = py.min(y1 - min);
    }
    if handle.has('s') {
        y1 = py.max(y0 + min);
    }
    if keep_aspect && handle.is_corner() {
        let ratio = cw / ch;
        let (w, h) = (x1 - x0, y1 - y0);
        if w / h > ratio {
            let nh = w / ratio;
            if handle.has('n') {
                y0 = y1 - nh;
            } else {
                y1 = y0 + nh;
            }
        } else {
            let nw = h * ratio;
            if handle.has('w') {
                x0 = x1 - nw;
            } else {
                x1 = x0 + nw;
            }
        }
    }
    recrop(start, [x0, y0, x1 - x0, y1 - y0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::rect;
    use crate::test_support::image;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn recrops_without_moving_pixels() {
        let mut photo = image("p", "a0", 100., 100., 400., 200.);
        photo.scale = 0.5;
        photo.rotation = 0.4;
        photo.flip_x = true;
        let at = point(120., 90.);
        let pixel = image_pixel(&photo, at);
        let cropped = recrop(&photo, [100., 50., 150., 80.]);
        let after = image_pixel(&cropped, at);
        assert!(close(after.x, pixel.x) && close(after.y, pixel.y));
        assert_eq!(recrop(&cropped, [0., 0., 400., 200.]).image().unwrap().crop, None);
    }

    #[test]
    fn crops_pans_and_zooms() {
        let plain = image("q", "a0", 0., 0., 400., 200.);
        let cropped = crop_to_box(&plain, &rect(-100., -50., 100., 100.)).unwrap();
        assert_eq!(cropped.image().unwrap().crop, Some([100., 50., 100., 100.]));
        assert!(close(cropped.x, -50.) && close(cropped.y, 0.));
        assert!(crop_to_box(&plain, &rect(1000., 1000., 10., 10.)).is_none());
        assert!(close(pan_crop(&cropped, 30., 0.).image().unwrap().crop.unwrap()[0], 70.));
        assert_eq!(pan_crop(&cropped, 5000., 0.).image().unwrap().crop.unwrap()[0], 0.);
        let zoomed = zoom_crop(&cropped, 2.);
        let crop = zoomed.image().unwrap().crop.unwrap();
        assert!(close(crop[2], 50.) && close(zoomed.scale, 2.));
        assert!(close(crop[2] * zoomed.scale, 100. * cropped.scale));
        assert!(close(crop_of(zoom_crop(&cropped, 0.01).image().unwrap())[3], 200.));
    }

    #[test]
    fn drags_handles_keeping_aspect() {
        let plain = image("q", "a0", 0., 0., 400., 200.);
        assert_eq!(drag_crop_handle(&plain, Handle::Nw, point(100., 20.), false).image().unwrap().crop, Some([100., 20., 300., 180.]));
        let kept = drag_crop_handle(&plain, Handle::Se, point(200., 150.), true).image().unwrap().crop.unwrap();
        assert!(close(kept[2] / kept[3], 2.));
    }
}
