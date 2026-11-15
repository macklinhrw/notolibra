//! An icon on a tinted tile or circle: a notification's kind, an applet's
//! tile in the launcher, an empty state's picture.
//!
//! ```ignore
//! IconTile::new("bell").tone(Tone::Accent).round().box_size(px(22.))
//! IconTile::new("calendar-days").tone(Tone::Success).box_size(px(40.)).icon_size(IconSize::Lg)
//! ```

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::badge::Tone;
use crate::components::icon::Icon;
use crate::tokens::{IconSize, radius};

#[derive(IntoElement)]
pub struct IconTile {
    icon: Icon,
    tone: Tone,
    color: Option<Hsla>,
    size: Pixels,
    icon_size: Option<Pixels>,
    round: bool,
    solid: bool,
    edged: bool,
    style: StyleRefinement,
}

impl IconTile {
    pub fn new(name: &str) -> IconTile {
        IconTile::from_icon(Icon::new(name))
    }

    pub fn from_icon(icon: Icon) -> IconTile {
        IconTile {
            icon,
            tone: Tone::Neutral,
            color: None,
            size: px(32.),
            icon_size: None,
            round: false,
            solid: false,
            edged: false,
            style: StyleRefinement::default(),
        }
    }

    pub fn tone(mut self, tone: Tone) -> IconTile {
        self.tone = tone;
        self
    }

    /// Any colour instead of a tone's.
    pub fn color(mut self, color: Hsla) -> IconTile {
        self.color = Some(color);
        self
    }

    /// The tile's side (32 px by default); the icon is about half of it.
    pub fn box_size(mut self, size: Pixels) -> IconTile {
        self.size = size;
        self
    }

    pub fn icon_size(mut self, size: IconSize) -> IconTile {
        self.icon_size = Some(size.px());
        self
    }

    /// An off-scale glyph, for large illustrative tiles.
    pub fn glyph(mut self, size: Pixels) -> IconTile {
        self.icon_size = Some(size);
        self
    }

    pub fn round(mut self) -> IconTile {
        self.round = true;
        self
    }

    /// Filled with the tone, the icon on it.
    pub fn solid(mut self) -> IconTile {
        self.solid = true;
        self
    }

    /// A hairline edge in the tile's colour, as the palette's kind tiles
    /// have (`ui::tint`): the tile reads on paper and dark surfaces alike.
    pub fn edged(mut self) -> IconTile {
        self.edged = true;
        self
    }
}

impl Styled for IconTile {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for IconTile {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        let base = self.color.unwrap_or_else(|| if self.tone == Tone::Neutral { c.muted_foreground } else { self.tone.solid(c).0 });
        let neutral = self.tone == Tone::Neutral && self.color.is_none();
        // A tone's tint is 18% of it; where that lands close to the neutral
        // tile (Solarized's lifted danger over its teal pane reads grey), the
        // tint takes more of the tone, up to a third, until the two separate.
        let mut alpha = if neutral { 0.16 } else { 0.18 };
        if !self.solid && !neutral {
            let grey = crate::mix(c.surface, c.muted_foreground, 0.16);
            while alpha < 0.34 && distance(crate::mix(c.surface, base, alpha), grey) < 0.075 {
                alpha += 0.02;
            }
        }
        let (fill, ink) = if self.solid { (base, c.background) } else { (base.opacity(alpha), base) };
        // The glyph keeps its hue but reads at 4.5:1 on the tile as it
        // composites over the surface (Solarized's and Gruvbox's tints sit
        // close to their glyphs).
        let ink = if self.solid { ink } else { crate::tint::lift_to_contrast(ink, crate::mix(c.surface, base, fill.a), 4.5) };
        let side = f32::from(self.size);
        let icon_px = self.icon_size.unwrap_or(px((side * 0.55).round().clamp(12., 24.)));
        let corner = if self.round {
            radius::FULL
        } else if side >= 36. {
            radius::LG
        } else {
            radius::MD
        };
        let edge = self.edged.then(|| base.opacity(if crate::tint::is_light(c) { 0.22 } else { 0.28 }));
        // Every tile catches light on its top rim (a 1 px inset line, T3
        // Code's icon tile), stronger on edged and solid ones.
        let rim = Some(if self.solid {
            crate::Elevation::rim(hsla(0., 0., 1., 1.), 0.25)
        } else {
            if self.edged {
                BoxShadow { offset: point(px(0.), px(2.)), ..crate::Elevation::rim(c.foreground, 0.1) }
            } else {
                crate::Elevation::rim(c.foreground, 0.08)
            }
        });
        let tile = div()
            .flex_none()
            .size(self.size)
            .flex()
            .items_center()
            .justify_center()
            .rounded(corner)
            .bg(fill)
            .when_some(edge, |d, edge| d.border_1().border_color(edge))
            .when_some(rim, |d, rim| d.shadow(vec![rim]))
            .child(self.icon.size_px(icon_px).color(ink));
        gpui_kit::base::StyledExt::refine_style(tile, &self.style)
    }
}

/// How far apart two colours are (RGB, 0 to about 1.7).
fn distance(a: Hsla, b: Hsla) -> f32 {
    let (a, b) = (a.to_rgb(), b.to_rgb());
    ((a.r - b.r).powi(2) + (a.g - b.g).powi(2) + (a.b - b.b).powi(2)).sqrt()
}
