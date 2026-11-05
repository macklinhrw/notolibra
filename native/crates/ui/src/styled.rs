//! Token-aware additions to gpui's `Styled` (which is already Tailwind's
//! vocabulary: `p_2`, `gap_1p5`, `rounded_md`, `w_full`, …).

use gpui_kit::{Hsla, Pixels, Styled, px};

use crate::tokens::{Elevation, FONT, Type};

pub trait StyledExt: Styled + Sized {
    /// Size, line height and weight of `style`.
    fn text_style(self, style: Type) -> Self {
        self.text_size(style.size()).line_height(style.line_height()).font_weight(style.weight())
    }

    /// The interface font.
    fn font_ui(self) -> Self {
        self.font_family(FONT)
    }

    /// Rounded corners that also clip the content to them: the standard way
    /// to round anything with children (docs/design-system.md, Corners and
    /// shadows).
    /// Children's fills, images, hover rows and scrolled lists stop at the
    /// curve, so they can be square and flush with the edge. GPUI Fast
    /// clips to the curve only when both axes clip, which this sets; with
    /// `overflow_y_scroll` alone, content shows square past the corners. Put
    /// the fill, edge and shadow on this same element.
    fn rounded_clip(self, radius: Pixels) -> Self {
        self.rounded(radius).overflow_hidden()
    }

    /// The shadows of `elevation`. A shadow paints outside its element, so
    /// any clipping ancestor cuts it: cast it from the outermost surface of a
    /// layer (a [`Panel`](crate::Panel), a dialog, a toast), never from an
    /// element inside a clip (docs/design-system.md, Corners and shadows).
    fn elevation(self, elevation: Elevation) -> Self {
        self.shadow(elevation.shadows())
    }

    /// Numbers of equal width, for clocks and counts that change.
    fn tabular_nums(self) -> Self {
        self.font_features(tabular())
    }

    /// A one-pixel rule across the element's width: a horizontal separator.
    fn hairline(self, color: Hsla) -> Self {
        self.h(px(1.)).w_full().flex_none().bg(color)
    }
}

impl<T: Styled> StyledExt for T {}

/// `font-variant-numeric: tabular-nums`.
pub fn tabular() -> gpui_kit::FontFeatures {
    gpui_kit::FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]))
}

/// Actions that show while their row is hovered (T3 Code's `opacity-0
/// group-hover:opacity-100`): hidden until the pointer is over the gpui
/// group `group`. A style, so the pointer is read by gpui's own hover
/// pass, never while drawing (docs/design-system.md, Hover and cursor
/// performance). It snaps: a fade would need the group's hover state at
/// draw time.
pub trait Reveal: gpui_kit::InteractiveElement + Styled + Sized {
    fn reveal_on_hover(self, group: impl Into<gpui_kit::SharedString>) -> Self {
        self.opacity(0.).group_hover(group, |s| s.opacity(1.))
    }
}

impl<T: gpui_kit::InteractiveElement + Styled> Reveal for T {}
