//! The canvas camera: which page point sits at the viewport's top-left and how
//! far it's zoomed. Ported from the Drawing editor (`editor.ts`) as pure values,
//! so views own the camera and apply these transitions to it; each returns the
//! camera to adopt. Zoom is clamped to [`MIN_ZOOM`, `MAX_ZOOM`] wherever the
//! editor's `setCamera` clamps it.

use crate::geom::{Point, Rect, js_hypot, js_max, js_min};

pub const MIN_ZOOM: f64 = 0.05;
pub const MAX_ZOOM: f64 = 8.0;

/// `x`/`y`: the page point at the viewport's top-left; `z`: screen pixels per page unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, z: 1.0 }
    }
}

/// A zoom level limited to [`MIN_ZOOM`, `MAX_ZOOM`].
pub fn clamp_zoom(z: f64) -> f64 {
    js_min(MAX_ZOOM, js_max(MIN_ZOOM, z))
}

impl Camera {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }
    /// The same camera with its zoom clamped (what `setCamera` stores).
    pub fn clamped(self) -> Self {
        Self { z: clamp_zoom(self.z), ..self }
    }
    pub fn screen_to_page(&self, point: Point) -> Point {
        Point { x: point.x / self.z + self.x, y: point.y / self.z + self.y }
    }
    pub fn page_to_screen(&self, point: Point) -> Point {
        Point { x: (point.x - self.x) * self.z, y: (point.y - self.y) * self.z }
    }
    /// The page area a `width`×`height` viewport shows.
    pub fn view(&self, width: f64, height: f64) -> Rect {
        Rect { x: self.x, y: self.y, w: width / self.z, h: height / self.z }
    }
    /// Zooms to `z` (clamped) keeping the page point under `screen` in place.
    /// The editor's default `screen` is the viewport's center.
    pub fn zoom_at(&self, z: f64, screen: Point) -> Self {
        let next = clamp_zoom(z);
        let page = self.screen_to_page(screen);
        Self { x: page.x - screen.x / next, y: page.y - screen.y / next, z: next }
    }
    /// Centers `bounds` in a `width`×`height` viewport with padding, zooming in no
    /// further than `max_z` (the editor uses 2, or 1 for the first fit). With no
    /// bounds, centers the page origin at zoom 1; with no width, keeps the camera.
    /// As in the editor, x/y come from the unclamped zoom and only `z` is clamped.
    pub fn fit(&self, bounds: Option<Rect>, width: f64, height: f64, max_z: f64) -> Self {
        if width == 0.0 || width.is_nan() {
            return *self;
        }
        let Some(b) = bounds else { return Self { x: -width / 2.0, y: -height / 2.0, z: 1.0 } };
        let padding = js_min(64.0, js_min(width / 8.0, height / 8.0));
        let z = js_min(max_z, js_min((width - padding * 2.0) / js_max(b.w, 1.0), (height - padding * 2.0) / js_max(b.h, 1.0)));
        Self { x: b.x + b.w / 2.0 - width / 2.0 / z, y: b.y + b.h / 2.0 - height / 2.0 / z, z }.clamped()
    }
    /// A wheel or trackpad scroll of `dx`/`dy` screen pixels at `at`. With `zoom`
    /// (ctrl/⌘ or a pinch gesture) `dy` zooms about `at`; otherwise it pans, and
    /// `shift` with no horizontal delta turns vertical scrolling into horizontal.
    pub fn wheel(&self, dx: f64, dy: f64, at: Point, zoom: bool, shift: bool) -> Self {
        if zoom {
            return self.zoom_at(self.z * (-js_max(-40.0, js_min(40.0, dy)) * 0.012).exp(), at);
        }
        let sideways = shift && (dx == 0.0 || dx.is_nan());
        Self { x: self.x + (if sideways { dy } else { dx }) / self.z, y: self.y + (if sideways { 0.0 } else { dy }) / self.z, z: self.z }
            .clamped()
    }
    /// After the viewport changes from `old_w`×`old_h` to `new_w`×`new_h`, keeps the
    /// same page point at its center. A zero old width (never sized) keeps the camera.
    pub fn resized(&self, old_w: f64, old_h: f64, new_w: f64, new_h: f64) -> Self {
        if old_w == 0.0 || old_w.is_nan() {
            return *self;
        }
        Self { x: self.x + (old_w - new_w) / 2.0 / self.z, y: self.y + (old_h - new_h) / 2.0 / self.z, z: self.z }
    }
    /// A two-finger pinch: `start` is the camera when it began, with the fingers
    /// `start_distance` apart around `start_middle` (screen); they're now `distance`
    /// apart around `middle`. The page point first under the middle follows it.
    pub fn pinch(start: Camera, start_distance: f64, start_middle: Point, distance: f64, middle: Point) -> Self {
        let z = clamp_zoom(start.z * distance / js_max(1.0, start_distance));
        let anchor = start.screen_to_page(start_middle);
        Self { x: anchor.x - middle.x / z, y: anchor.y - middle.y / z, z }
    }
}

/// The distance and midpoint of two touches, the inputs [`Camera::pinch`] takes.
pub fn touch_span(a: Point, b: Point) -> (f64, Point) {
    (js_hypot(a.x - b.x, a.y - b.y), Point { x: (a.x + b.x) / 2.0, y: (a.y + b.y) / 2.0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn maps_between_screen_and_page() {
        let camera = Camera::new(100.0, -50.0, 2.0);
        let page = camera.screen_to_page(Point::new(40.0, 10.0));
        assert_eq!(page, Point::new(120.0, -45.0));
        assert_eq!(camera.page_to_screen(page), Point::new(40.0, 10.0));
        assert_eq!(camera.view(800.0, 600.0), Rect::new(100.0, -50.0, 400.0, 300.0));
    }

    #[test]
    fn zooms_about_a_point_and_clamps() {
        let camera = Camera::new(10.0, 20.0, 1.0);
        let at = Point::new(300.0, 200.0);
        let before = camera.screen_to_page(at);
        let zoomed = camera.zoom_at(3.0, at);
        assert_eq!(zoomed.z, 3.0);
        let after = zoomed.screen_to_page(at);
        assert!(close(before.x, after.x) && close(before.y, after.y));
        assert_eq!(camera.zoom_at(100.0, at).z, MAX_ZOOM);
        assert_eq!(camera.zoom_at(0.0, at).z, MIN_ZOOM);
    }

    #[test]
    fn fits_bounds() {
        let camera = Camera::default();
        assert_eq!(camera.fit(None, 1000.0, 800.0, 2.0), Camera::new(-500.0, -400.0, 1.0));
        assert_eq!(camera.fit(Some(Rect::new(0.0, 0.0, 10.0, 10.0)), 0.0, 800.0, 2.0), camera);
        // Padding 64: (1000 − 128) / 436 = 2 and (800 − 128) / 336 = 2.
        let fitted = camera.fit(Some(Rect::new(0.0, 0.0, 436.0, 336.0)), 1000.0, 800.0, 4.0);
        assert_eq!(fitted, Camera::new(218.0 - 250.0, 168.0 - 200.0, 2.0));
        // Tiny content stops at max_z; huge content clamps to MIN_ZOOM with x/y from the unclamped zoom.
        assert_eq!(camera.fit(Some(Rect::new(0.0, 0.0, 1.0, 1.0)), 1000.0, 800.0, 2.0).z, 2.0);
        let huge = camera.fit(Some(Rect::new(0.0, 0.0, 1e7, 1e7)), 1000.0, 800.0, 2.0);
        let z = (800.0 - 128.0) / 1e7;
        assert_eq!(huge, Camera::new(5e6 - 500.0 / z, 5e6 - 400.0 / z, MIN_ZOOM));
        // Small viewports pad by an eighth.
        let small = camera.fit(Some(Rect::new(0.0, 0.0, 100.0, 100.0)), 160.0, 400.0, 8.0);
        assert_eq!(small.z, (160.0 - 40.0) / 100.0);
    }

    #[test]
    fn wheel_pans_and_zooms() {
        let camera = Camera::new(0.0, 0.0, 2.0);
        assert_eq!(camera.wheel(10.0, 20.0, Point::default(), false, false), Camera::new(5.0, 10.0, 2.0));
        assert_eq!(camera.wheel(0.0, 20.0, Point::default(), false, true), Camera::new(10.0, 0.0, 2.0));
        assert_eq!(camera.wheel(4.0, 20.0, Point::default(), false, true), Camera::new(2.0, 10.0, 2.0));
        let zoomed = camera.wheel(0.0, -10.0, Point::new(50.0, 50.0), true, false);
        assert!(close(zoomed.z, 2.0 * (0.12f64).exp()));
        // Large deltas are capped at 40.
        assert_eq!(camera.wheel(0.0, 400.0, Point::default(), true, false).z, camera.wheel(0.0, 40.0, Point::default(), true, false).z);
        let at = Point::new(50.0, 50.0);
        let (a, b) = (camera.screen_to_page(at), zoomed.screen_to_page(at));
        assert!(close(a.x, b.x) && close(a.y, b.y));
    }

    #[test]
    fn resizing_keeps_the_center() {
        let camera = Camera::new(0.0, 0.0, 2.0);
        let resized = camera.resized(800.0, 600.0, 1000.0, 500.0);
        assert_eq!(camera.screen_to_page(Point::new(400.0, 300.0)), resized.screen_to_page(Point::new(500.0, 250.0)));
        assert_eq!(camera.resized(0.0, 0.0, 1000.0, 500.0), camera);
    }

    #[test]
    fn pinch_follows_the_fingers() {
        let start = Camera::new(10.0, 10.0, 1.0);
        let (d0, m0) = touch_span(Point::new(100.0, 100.0), Point::new(200.0, 100.0));
        assert_eq!((d0, m0), (100.0, Point::new(150.0, 100.0)));
        let (d1, m1) = touch_span(Point::new(50.0, 150.0), Point::new(250.0, 150.0));
        let next = Camera::pinch(start, d0, m0, d1, m1);
        assert_eq!(next.z, 2.0);
        assert_eq!(next.screen_to_page(m1), start.screen_to_page(m0));
        assert_eq!(Camera::pinch(start, 0.0, m0, 1000.0, m0).z, MAX_ZOOM, "start distance floors at 1");
    }
}
