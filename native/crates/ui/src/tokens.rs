//! The scales (docs/design-system.md, Tokens → Scales).
//!
//! Spacing is Tailwind's 4 px grid through gpui's own utilities (`p_2` is
//! 8 px, `gap_1p5` 6 px); radii are gpui's `rounded_sm` (2 px is too small
//! here, so [`radius`] names ours). What a dense desktop interface needs that
//! Tailwind's defaults don't fit (type, control and icon sizes, elevation,
//! motion) is here.

use std::time::Duration;

use gpui_kit::{BoxShadow, FontWeight, Hsla, Pixels, hsla, point, px};

/// The interface font: the system's.
pub const FONT: &str = ".SystemUIFont";

/// The weight of a control's label (buttons, segments, tabs, menu
/// triggers): medium, so a control reads as one next to body text (T3
/// Code's controls are 500; November 4, 2026).
pub const CONTROL_WEIGHT: FontWeight = FontWeight::MEDIUM;

/// A disabled control's opacity: dimmed but still readable (T3 Code's .64;
/// half opacity put quiet and link labels near 2.5:1).
pub const DISABLED_OPACITY: f32 = 0.64;

/// Code, paths and raw text.
pub const MONO: &str = "Menlo";

/// A text style: size, line height and weight together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    /// 11 / 16: counts, timestamps, keyboard hints.
    Caption,
    /// 12 / 16: secondary text, descriptions, small controls.
    Small,
    /// 13 / 20: the interface's text, and controls at the default size.
    Body,
    /// `Body`, semibold.
    BodyStrong,
    /// 14 / 20: large controls, prominent rows.
    Large,
    /// 16 / 24, semibold: section and pane titles.
    Title,
    /// 20 / 28, semibold: dialog and page headings.
    Heading,
    /// 24 / 32, semibold: empty states, the gallery's page titles.
    Display,
}

impl Type {
    pub const ALL: [Type; 8] =
        [Type::Caption, Type::Small, Type::Body, Type::BodyStrong, Type::Large, Type::Title, Type::Heading, Type::Display];

    pub fn size(self) -> Pixels {
        px(match self {
            Type::Caption => 11.,
            Type::Small => 12.,
            Type::Body | Type::BodyStrong => 13.,
            Type::Large => 14.,
            Type::Title => 16.,
            Type::Heading => 20.,
            Type::Display => 24.,
        })
    }

    pub fn line_height(self) -> Pixels {
        px(match self {
            // On the 4 px grid (November 4, 2026; T3 Code's 12/16 and
            // 14/20). 15, 18 and 19.5 left rows a half pixel off.
            Type::Caption => 16.,
            Type::Small => 16.,
            Type::Body | Type::BodyStrong => 20.,
            Type::Large => 20.,
            Type::Title => 24.,
            Type::Heading => 28.,
            Type::Display => 32.,
        })
    }

    pub fn weight(self) -> FontWeight {
        match self {
            Type::Caption | Type::Small | Type::Body | Type::Large => FontWeight::NORMAL,
            Type::BodyStrong | Type::Title | Type::Heading | Type::Display => FontWeight::SEMIBOLD,
        }
    }

    /// The style's name in code (`Type::Body` → `body`).
    pub fn name(self) -> &'static str {
        match self {
            Type::Caption => "caption",
            Type::Small => "small",
            Type::Body => "body",
            Type::BodyStrong => "body_strong",
            Type::Large => "large",
            Type::Title => "title",
            Type::Heading => "heading",
            Type::Display => "display",
        }
    }
}

/// A control's size. One size fixes height, padding, gap, text and icon, so
/// a button, a select and a field of one size line up in a row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Size {
    /// 20 px: inline controls in dense rows.
    Xs,
    /// 24 px: toolbars, pane headers.
    Sm,
    /// 28 px: the default.
    #[default]
    Md,
    /// 32 px: dialog controls.
    Lg,
    /// 36 px: prominent fields and actions.
    Xl,
}

impl Size {
    pub const ALL: [Size; 5] = [Size::Xs, Size::Sm, Size::Md, Size::Lg, Size::Xl];

    pub fn height(self) -> Pixels {
        px(match self {
            Size::Xs => 20.,
            Size::Sm => 24.,
            Size::Md => 28.,
            Size::Lg => 32.,
            Size::Xl => 36.,
        })
    }

    /// Horizontal padding around a text label.
    pub fn padding_x(self) -> Pixels {
        px(match self {
            Size::Xs => 6.,
            Size::Sm => 8.,
            Size::Md => 10.,
            Size::Lg => 12.,
            Size::Xl => 14.,
        })
    }

    /// The gap between an icon and its label.
    pub fn gap(self) -> Pixels {
        px(match self {
            Size::Xs => 4.,
            Size::Sm | Size::Md => 6.,
            Size::Lg | Size::Xl => 8.,
        })
    }

    pub fn text(self) -> Type {
        match self {
            Size::Xs => Type::Caption,
            Size::Sm => Type::Small,
            Size::Md | Size::Lg => Type::Body,
            Size::Xl => Type::Large,
        }
    }

    pub fn icon(self) -> IconSize {
        match self {
            Size::Xs => IconSize::Xs,
            Size::Sm => IconSize::Sm,
            Size::Md | Size::Lg | Size::Xl => IconSize::Md,
        }
    }

    pub fn radius(self) -> Pixels {
        match self {
            Size::Xs => radius::SM,
            Size::Sm | Size::Md | Size::Lg | Size::Xl => radius::MD,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Size::Xs => "xs",
            Size::Sm => "sm",
            Size::Md => "md",
            Size::Lg => "lg",
            Size::Xl => "xl",
        }
    }
}

/// Components that come in [`Size`]s: `.with_size(Size::Sm)`, or the
/// shorthands (`.small()`). (Not `size`: that's `Styled`'s width and height.)
pub trait Sizable: Sized {
    fn with_size(self, size: Size) -> Self;

    fn xsmall(self) -> Self {
        self.with_size(Size::Xs)
    }

    fn small(self) -> Self {
        self.with_size(Size::Sm)
    }

    fn medium(self) -> Self {
        self.with_size(Size::Md)
    }

    fn large(self) -> Self {
        self.with_size(Size::Lg)
    }

    fn xlarge(self) -> Self {
        self.with_size(Size::Xl)
    }
}

/// Gives a component with a `size: Size` field `with_size` and the
/// shorthands as inherent methods (no trait import needed), and
/// [`Sizable`] for generic code.
#[macro_export]
macro_rules! sizable {
    ($t:ty) => {
        impl $t {
            pub fn with_size(mut self, size: $crate::Size) -> Self {
                self.size = size;
                self
            }
            pub fn xsmall(self) -> Self {
                self.with_size($crate::Size::Xs)
            }
            pub fn small(self) -> Self {
                self.with_size($crate::Size::Sm)
            }
            pub fn medium(self) -> Self {
                self.with_size($crate::Size::Md)
            }
            pub fn large(self) -> Self {
                self.with_size($crate::Size::Lg)
            }
            pub fn xlarge(self) -> Self {
                self.with_size($crate::Size::Xl)
            }
        }
        impl $crate::Sizable for $t {
            fn with_size(self, size: $crate::Size) -> Self {
                <$t>::with_size(self, size)
            }
        }
    };
}

/// Lucide icon sizes (the stroke stays 1.7 in the 24-unit viewBox).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum IconSize {
    Xs,
    Sm,
    #[default]
    Md,
    Lg,
}

impl IconSize {
    pub const ALL: [IconSize; 4] = [IconSize::Xs, IconSize::Sm, IconSize::Md, IconSize::Lg];

    pub fn px(self) -> Pixels {
        px(match self {
            IconSize::Xs => 12.,
            IconSize::Sm => 14.,
            IconSize::Md => 16.,
            IconSize::Lg => 18.,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            IconSize::Xs => "xs",
            IconSize::Sm => "sm",
            IconSize::Md => "md",
            IconSize::Lg => "lg",
        }
    }
}

/// Corner radii. Round an element with content through
/// [`StyledExt::rounded_clip`](crate::StyledExt::rounded_clip), and give
/// anything drawn inside it [`inside`] corners (docs/design-system.md,
/// Corners and shadows).
pub mod radius {
    use gpui_kit::{Pixels, px};

    /// Checkboxes, badges, keyboard hints, extra-small controls.
    pub const SM: Pixels = px(4.);
    /// Controls, rows, menus' items.
    pub const MD: Pixels = px(6.);
    /// Cards, menus, popovers, tooltips.
    pub const LG: Pixels = px(8.);
    /// Dialogs and large panels.
    pub const XL: Pixels = px(12.);
    /// Pills, switches, avatars.
    pub const FULL: Pixels = px(9999.);

    pub const ALL: [(&str, Pixels); 5] = [("sm", SM), ("md", MD), ("lg", LG), ("xl", XL), ("full", FULL)];

    /// The radius for a shape `inset` inside one with corners of `outer`,
    /// so the two curves share a centre (concentric corners): a selected
    /// segment 2 px inside its track, a fill inside a 1 px edge. A child
    /// with the outer radius looks pinched; one with a smaller radius than
    /// this, flush with the edge, pokes out of the curve.
    pub fn inside(outer: Pixels, inset: Pixels) -> Pixels {
        (outer - inset).max(Pixels::ZERO)
    }
}

/// How far a surface floats above the one below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Elevation {
    /// Raised cards.
    Sm,
    /// Menus, popovers, tooltips.
    Md,
    /// Dialogs.
    Lg,
}

impl Elevation {
    pub const ALL: [Elevation; 3] = [Elevation::Sm, Elevation::Md, Elevation::Lg];

    /// The drop shadows. GPUI's blur radius is the gaussian's deviation,
    /// half of CSS's blur, so the CSS values each comment names are halved
    /// here. Dark only, below the surface, pulled in at the sides by a
    /// negative spread so they read as depth, not a halo (no glows;
    /// docs/design-system.md, Corners and shadows).
    pub fn shadows(self) -> Vec<BoxShadow> {
        let shadow = |y: f32, blur: f32, spread: f32, alpha: f32| BoxShadow {
            color: hsla(0., 0., 0., alpha),
            offset: point(px(0.), px(y)),
            blur_radius: px(blur),
            spread_radius: px(spread),
            inset: false,
        };
        match self {
            // CSS 0 1px 2px / 24% + 0 4px 8px -2px / 24%: a tooltip, the
            // current segment.
            Elevation::Sm => vec![shadow(1., 1., 0., 0.24), shadow(4., 4., -2., 0.24)],
            // CSS 0 1px 2px / 16% + 0 18px 44px -18px / 80% (T3 Code's
            // menus): a contact line, then a deep drop that falls below.
            Elevation::Md => vec![shadow(1., 1., 0., 0.16), shadow(18., 22., -18., 0.8)],
            // CSS 0 2px 4px / 20% + 0 24px 72px -20px / 90% (T3 Code's
            // dialogs). A longer drop (32 / 80) ran past what GPUI draws
            // for a shadow and ended in a hard line (November 4, 2026).
            Elevation::Lg => vec![shadow(2., 2., 0., 0.2), shadow(24., 36., -20., 0.9)],
        }
    }

    /// A 1 px inner highlight along the top edge (a lit rim): raised
    /// surfaces and filled controls, drawn as an inset shadow so it takes
    /// no room. `ink` is the theme's text colour; `strength` its alpha.
    /// It reaches 2 px down because GPUI paints a border over inset
    /// shadows: under a 1 px border (every surface and button here) the
    /// lower pixel is the one that shows (group C, November 4, 2026).
    pub fn rim(ink: Hsla, strength: f32) -> BoxShadow {
        BoxShadow { color: ink.opacity(strength), offset: point(px(0.), px(2.)), blur_radius: px(0.), spread_radius: px(0.), inset: true }
    }

    /// [`rim`](Self::rim) for a surface with no border: 1 px.
    pub fn rim_flush(ink: Hsla, strength: f32) -> BoxShadow {
        BoxShadow { offset: point(px(0.), px(1.)), ..Self::rim(ink, strength) }
    }

    /// A dark contact line under a filled control (`shadow-xs`): `alpha`
    /// black, 1 px down. Never tinted (no glows).
    pub fn contact(alpha: f32) -> BoxShadow {
        BoxShadow {
            color: hsla(0., 0., 0., alpha),
            offset: point(px(0.), px(1.)),
            blur_radius: px(1.),
            spread_radius: px(0.),
            inset: false,
        }
    }

    /// A pressed control's dark inner top line (`inset-shadow-control-pressed`).
    pub fn pressed() -> BoxShadow {
        BoxShadow { color: hsla(0., 0., 0., 0.18), offset: point(px(0.), px(1.)), blur_radius: px(0.), spread_radius: px(0.), inset: true }
    }

    pub fn name(self) -> &'static str {
        match self {
            Elevation::Sm => "sm",
            Elevation::Md => "md",
            Elevation::Lg => "lg",
        }
    }
}

/// Durations; components ease out (`ease_out_quint`-like) and skip motion
/// when the system asks for reduced motion.
pub mod motion {
    use super::Duration;

    /// Hover and press feedback.
    pub const FAST: Duration = Duration::from_millis(120);
    /// Popovers, menus, switches.
    pub const NORMAL: Duration = Duration::from_millis(180);
    /// Dialogs, sheets.
    pub const SLOW: Duration = Duration::from_millis(260);

    /// The longest frame a timed motion advances by: after a slow frame (a
    /// note laid out the first time) it carries on from where it was rather
    /// than skipping ahead.
    pub const MAX_STEP: f32 = 0.034;

    /// Motion slowed by `NOTOLIBRA_MOTION_SCALE` (checks picture animations
    /// frame by frame at 10); 1 otherwise.
    pub fn scale() -> f32 {
        static SCALE: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
        *SCALE.get_or_init(|| {
            std::env::var("NOTOLIBRA_MOTION_SCALE").ok().and_then(|v| v.parse::<f32>().ok()).filter(|v| *v > 0.).unwrap_or(1.)
        })
    }

    /// A timed motion's clock: seconds since it started, counting each
    /// frame as at most [`MAX_STEP`] and slowed by [`scale`].
    #[derive(Clone, Debug, Default)]
    pub struct Clock {
        elapsed: std::cell::Cell<f32>,
        last: std::cell::Cell<Option<std::time::Instant>>,
    }

    impl Clock {
        pub fn start() -> Clock {
            Clock { elapsed: std::cell::Cell::new(0.), last: std::cell::Cell::new(Some(std::time::Instant::now())) }
        }

        /// Seconds of motion so far, advanced to now.
        pub fn seconds(&self) -> f32 {
            let now = std::time::Instant::now();
            if let Some(last) = self.last.get() {
                let step = now.duration_since(last).as_secs_f32().min(MAX_STEP);
                self.elapsed.set(self.elapsed.get() + step / scale());
            }
            self.last.set(Some(now));
            self.elapsed.get()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every control size is on the 4 px grid, and its icon and text fit
    /// inside it.
    #[test]
    fn sizes_fit_their_contents() {
        for size in Size::ALL {
            let height = f32::from(size.height());
            assert_eq!(height % 4., 0., "{size:?}");
            assert!(f32::from(size.icon().px()) < height);
            assert!(f32::from(size.text().line_height()) <= height, "{size:?}");
        }
        assert!(Size::ALL.windows(2).all(|pair| pair[0].height() < pair[1].height()));
    }

    #[test]
    fn inner_corners_share_the_outer_centre() {
        assert_eq!(radius::inside(radius::MD, px(2.)), px(4.));
        assert_eq!(radius::inside(radius::SM, px(6.)), px(0.));
    }

    #[test]
    fn the_type_ramp_rises() {
        let sizes: Vec<f32> = Type::ALL.iter().filter(|s| **s != Type::BodyStrong).map(|s| f32::from(s.size())).collect();
        assert!(sizes.windows(2).all(|pair| pair[0] < pair[1]), "{sizes:?}");
        for style in Type::ALL {
            assert!(style.line_height() > style.size());
        }
    }
}
