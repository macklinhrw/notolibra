//! The few surfaces and shadows the ⌘K palette's Lens design
//! (docs/design/launcher, chosen October 22, 2026) layers, derived from the
//! theme. The palette has no colours of its own: kinds of rows take the
//! theme's accent, warning, info and success colours (Macklin, October 22,
//! 2026: "should match the theme colors, not have its own theme").

use gpui_kit::{Hsla, hsla};

use crate::theme::{Colors, mix};

/// Whether the theme is light: its surfaces are lighter than its text.
pub fn is_light(c: &Colors) -> bool {
    luminance(c.surface) > luminance(c.foreground)
}

fn luminance(color: Hsla) -> f32 {
    let rgb = color.to_rgb();
    0.2126 * rgb.r + 0.7152 * rgb.g + 0.0722 * rgb.b
}

/// WCAG relative luminance of an opaque colour.
pub fn relative_luminance(color: Hsla) -> f32 {
    let rgb = color.to_rgb();
    let lin = |c: f32| if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    0.2126 * lin(rgb.r) + 0.7152 * lin(rgb.g) + 0.0722 * lin(rgb.b)
}

/// The WCAG contrast ratio of `fg` drawn over `bg` (a translucent `fg` is
/// composited over `bg` first): 1 to 21. Body text wants 4.5, large text
/// and control edges 3.
pub fn contrast(fg: Hsla, bg: Hsla) -> f32 {
    let fg = mix(bg.opacity(1.), fg.opacity(1.), fg.a);
    let (a, b) = (relative_luminance(fg), relative_luminance(bg.opacity(1.)));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Of `candidates`, the one that reads best on `fill` (ink for a filled
/// control: the theme's own ink unless it reads poorly).
pub fn best_ink(fill: Hsla, candidates: &[Hsla]) -> Hsla {
    candidates
        .iter()
        .copied()
        .fold(None::<(Hsla, f32)>, |best, ink| {
            let ratio = contrast(ink, fill);
            match best {
                Some((_, r)) if r >= ratio => best,
                _ => Some((ink, ratio)),
            }
        })
        .map(|(ink, _)| ink)
        .unwrap_or(fill)
}

/// `color` with its lightness moved away from `bg` (same hue and
/// saturation) until it reaches `min` contrast on it, or as far as it goes:
/// a theme's red kept red but readable as text.
pub fn lift_to_contrast(color: Hsla, bg: Hsla, min: f32) -> Hsla {
    let lighter = relative_luminance(bg.opacity(1.)) < 0.18;
    let mut out = color;
    for _ in 0..50 {
        if contrast(out, bg) >= min {
            break;
        }
        out.l = if lighter { (out.l + 0.01).min(1.) } else { (out.l - 0.01).max(0.) };
    }
    out
}

/// How strongly tinted fills read on this theme: `light` in light themes,
/// `dark` in dark ones (dark surfaces need a little more).
pub fn alpha(c: &Colors, light: f32, dark: f32) -> f32 {
    if is_light(c) { light } else { dark }
}

/// A surface lifted above `surface`: white paper in light themes (a
/// preview's sheet, a selected segment, a key cap), a lighter step in dark.
pub fn raised(c: &Colors) -> Hsla {
    if is_light(c) { mix(c.surface, hsla(0., 0., 1., 1.), 0.8) } else { mix(c.surface, c.foreground, 0.09) }
}

/// A well below `surface`: the sunken track of segmented filters, a list or
/// a footer set into a panel.
pub fn sunken(c: &Colors) -> Hsla {
    if is_light(c) { mix(c.surface, c.foreground, 0.05) } else { mix(c.surface, c.background, 0.6) }
}

/// The shadow of a large floating panel (the ⌘K palette), lifted and
/// spread by `lift`: 0 at rest, 1 at the start of a settle entrance, when
/// it reaches 14 px further out (`DialogEntrance::Settle`).
pub fn floating_shadow(c: &Colors, lift: f32) -> Vec<gpui_kit::BoxShadow> {
    use gpui_kit::{BoxShadow, point, px};
    let lift = lift.clamp(0., 1.);
    let (tint, near, far) = if is_light(c) { (hsla(0., 0., 0., 1.), 0.10, 0.20) } else { (hsla(0., 0., 0., 1.), 0.35, 0.6) };
    let shadow = |y: f32, blur: f32, alpha: f32| BoxShadow {
        color: tint.opacity(alpha),
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(14. * lift),
        inset: false,
    };
    vec![shadow(10. + 14. * lift, 30. + 20. * lift, near + 0.04 * lift), shadow(40. + 30. * lift, 100. + 50. * lift, far + 0.06 * lift)]
}

/// The shadow of a sheet of paper on a panel (the palette's preview of a
/// note): a soft drop and a hairline in light themes, a faint inner
/// rim and a deep drop in dark ones.
pub fn sheet_shadow(c: &Colors) -> Vec<gpui_kit::BoxShadow> {
    use gpui_kit::{BoxShadow, point, px};
    let shadow = |color: Hsla, y: f32, blur: f32, spread: f32| BoxShadow {
        color,
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    };
    if is_light(c) {
        vec![
            shadow(hsla(0., 0., 0., 0.045), 0., 0., 1.),
            shadow(hsla(0., 0., 0., 0.06), 1., 2., 0.),
            shadow(hsla(0., 0., 0., 0.10), 16., 40., 0.),
        ]
    } else {
        vec![shadow(hsla(0., 0., 1., 0.06), 0., 0., 1.), shadow(hsla(0., 0., 0., 0.35), 22., 50., 0.)]
    }
}
