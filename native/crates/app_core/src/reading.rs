//! What reading views share (the ebook reader, Learn's explainers): how
//! time left is worded, and the thin progress track at a reader's foot.

use gpui_kit::*;

/// Minutes as the reader words them: "Less than a minute", "6 min", "1 h",
/// "1 h 5 min".
pub fn duration(minutes: f64) -> String {
    let rounded = minutes.round() as i64;
    if rounded < 1 {
        return "Less than a minute".into();
    }
    if rounded < 60 {
        format!("{rounded} min")
    } else if rounded % 60 == 0 {
        format!("{} h", rounded / 60)
    } else {
        format!("{} h {} min", rounded / 60, rounded % 60)
    }
}

/// The track: a 3 px line across `bounds`' middle in `track`, filled to
/// `fraction` in `done`.
pub fn paint_track(bounds: Bounds<Pixels>, fraction: f32, track: Hsla, done: Hsla, window: &mut Window) {
    let line = Bounds::new(point(bounds.left(), bounds.center().y - px(1.5)), size(bounds.size.width, px(3.)));
    window.paint_quad(gpui_kit::fill(line, track).corner_radii(px(2.)));
    let filled = Bounds::new(line.origin, size(line.size.width * fraction.clamp(0., 1.), line.size.height));
    window.paint_quad(gpui_kit::fill(filled, done).corner_radii(px(2.)));
}

/// Where in a track the pointer is, 0 to 1.
pub fn track_fraction(bounds: Bounds<Pixels>, x: Pixels) -> f32 {
    if bounds.size.width <= px(0.) {
        return 0.;
    }
    (f32::from(x - bounds.left()) / f32::from(bounds.size.width)).clamp(0., 1.)
}

#[cfg(test)]
mod tests {
    #[test]
    fn durations_read_as_the_reader_says_them() {
        assert_eq!(super::duration(0.3), "Less than a minute");
        assert_eq!(super::duration(6.2), "6 min");
        assert_eq!(super::duration(60.), "1 h");
        assert_eq!(super::duration(65.), "1 h 5 min");
    }
}
