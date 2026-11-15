//! The reader's page colours (`src/epub/epub.css`): Match app takes the
//! theme's roles (`--note-surface`, `--text`, `--note-link`, `--selection`);
//! Paper, Sepia and Night are the stylesheet's own OKLCH values, converted
//! here as the browser converts them, with the interface roles they
//! override inside the reader. The derived roles mix in OKLab, as the
//! stylesheet's `color-mix(in oklab, …)` does.

use epub::preferences::PageTheme;
use gpui_kit::Hsla;
use note_model::palette::{Color, Palette, Var};

/// Every colour the reader draws with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReaderColors {
    pub bg: Color,
    pub text: Color,
    pub link: Color,
    pub selection: Color,
    pub dark: bool,
    /// `--reader-muted`, `--reader-fill`, `--reader-line`, `--reader-raised`.
    pub muted: Color,
    pub fill: Color,
    pub line: Color,
    pub raised: Color,
    /// The interface roles inside the reader (`--text`, `--muted`, …),
    /// overridden by the light and night pages.
    pub ui_text: Color,
    pub ui_muted: Color,
    pub accent: Color,
    pub accent_soft: Color,
    pub hover: Color,
    pub border: Color,
}

/// `oklch(L C H)`: lightness 0–1, chroma, hue in degrees.
pub fn oklch(l: f32, c: f32, h: f32) -> Color {
    let (a, b) = (c * h.to_radians().cos(), c * h.to_radians().sin());
    oklab(l, a, b)
}

fn oklab(l: f32, a: f32, b: f32) -> Color {
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    let r = 4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3;
    let g = -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3;
    let bl = -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3;
    let encode = |v: f32| {
        let v = v.clamp(0., 1.);
        if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1. / 2.4) - 0.055 }
    };
    Color { r: encode(r), g: encode(g), b: encode(bl), a: 1. }
}

fn to_oklab(color: Color) -> (f32, f32, f32) {
    let decode = |v: f32| if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let (r, g, b) = (decode(color.r), decode(color.g), decode(color.b));
    let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    (
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    )
}

/// `color-mix(in oklab, a p%, b)` of opaque colours.
pub fn mix_oklab(a: Color, p: f32, b: Color) -> Color {
    let (x, y) = (to_oklab(a), to_oklab(b));
    let q = 1. - p;
    oklab(x.0 * p + y.0 * q, x.1 * p + y.1 * q, x.2 * p + y.2 * q)
}

impl ReaderColors {
    pub fn new(theme: PageTheme, palette: &Palette) -> ReaderColors {
        let role = |var: Var| palette.get(var).unwrap_or(Color::TRANSPARENT);
        let (bg, text, link, selection, dark, ui) = match theme {
            PageTheme::App => (role(Var::NoteSurface), role(Var::Text), role(Var::NoteLink), role(Var::Selection), true, None),
            PageTheme::Paper => (
                oklch(0.976, 0.006, 85.),
                oklch(0.23, 0.012, 70.),
                oklch(0.46, 0.13, 268.),
                oklch(0.88, 0.045, 85.),
                false,
                Some([
                    oklch(0.23, 0.012, 70.),
                    oklch(0.47, 0.012, 70.),
                    oklch(0.46, 0.13, 268.),
                    oklch(0.91, 0.03, 268.),
                    oklch(0.925, 0.008, 85.),
                    oklch(0.88, 0.01, 85.),
                ]),
            ),
            PageTheme::Sepia => (
                oklch(0.915, 0.036, 80.),
                oklch(0.28, 0.035, 58.),
                oklch(0.45, 0.1, 40.),
                oklch(0.83, 0.06, 75.),
                false,
                Some([
                    oklch(0.28, 0.035, 58.),
                    oklch(0.44, 0.035, 60.),
                    oklch(0.45, 0.1, 40.),
                    oklch(0.85, 0.05, 60.),
                    oklch(0.865, 0.038, 78.),
                    oklch(0.82, 0.035, 78.),
                ]),
            ),
            PageTheme::Night => (
                oklch(0.13, 0.003, 270.),
                oklch(0.80, 0.006, 80.),
                oklch(0.76, 0.07, 290.),
                oklch(0.32, 0.035, 290.),
                true,
                Some([
                    oklch(0.80, 0.006, 80.),
                    oklch(0.62, 0.006, 80.),
                    oklch(0.78, 0.07, 265.),
                    oklch(0.26, 0.03, 265.),
                    oklch(0.20, 0.004, 270.),
                    oklch(0.24, 0.004, 270.),
                ]),
            ),
        };
        let [ui_text, ui_muted, accent, accent_soft, hover, border] = ui.unwrap_or([
            role(Var::Text),
            role(Var::Muted),
            role(Var::Accent),
            role(Var::AccentSoft),
            role(Var::Hover),
            role(Var::Border),
        ]);
        ReaderColors {
            bg,
            text,
            link,
            selection,
            dark,
            muted: mix_oklab(text, 0.62, bg),
            fill: mix_oklab(text, 0.07, bg),
            line: mix_oklab(text, 0.13, bg),
            raised: mix_oklab(text, 0.04, bg),
            ui_text,
            ui_muted,
            accent,
            accent_soft,
            hover,
            border,
        }
    }

    /// The colours `book_styles` writes into the book, as CSS.
    pub fn css(&self) -> epub::preferences::ReaderColors {
        epub::preferences::ReaderColors {
            bg: css(self.bg),
            text: css(self.text),
            link: css(self.link),
            selection: css(self.selection),
            scheme: if self.dark { "dark".into() } else { "light".into() },
        }
    }
}

pub fn css(color: Color) -> String {
    let q = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    format!("rgb({} {} {})", q(color.r), q(color.g), q(color.b))
}

pub fn hsla(color: Color) -> Hsla {
    crate::appearance::hsla(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oklch_matches_the_browser() {
        // Chromium resolves oklch(97.6% .006 85) to rgb(249, 247, 242).
        let paper = oklch(0.976, 0.006, 85.).quantized();
        let q = |v: f32| (v * 255.).round() as i32;
        assert!((q(paper.r) - 249).abs() <= 1 && (q(paper.g) - 247).abs() <= 1 && (q(paper.b) - 242).abs() <= 1, "{paper:?}");
        // Round trip through OKLab.
        let back = mix_oklab(paper, 1., paper);
        assert!((back.r - paper.r).abs() < 0.01);
    }
}

impl ReaderColors {
    /// The `ui` roles inside the reader: its page, raised panels, lines and
    /// interface text over the app's, so the controls drawn in its
    /// [`ui::themed`] scope match a Sepia or Night page.
    pub fn ui(&self, base: ::ui::Colors) -> ::ui::Colors {
        let h = hsla;
        ::ui::Colors {
            background: h(self.bg),
            surface: h(self.raised),
            surface_sunken: h(self.fill),
            foreground: h(self.ui_text),
            muted_foreground: h(self.ui_muted),
            border: h(self.line),
            input: h(self.line),
            hover: h(self.hover),
            hover_foreground: h(self.ui_text),
            list_hover: h(self.hover),
            list_hover_foreground: h(self.ui_text),
            quiet_hover: h(self.hover),
            tool_hover: h(self.hover),
            tool_hover_foreground: h(self.ui_text),
            accent: h(self.accent),
            accent_soft: h(self.accent_soft),
            ring: h(self.accent),
            selected: h(self.accent_soft),
            selected_foreground: h(self.accent),
            primary: h(self.accent),
            primary_hover: ::ui::mix(h(self.accent), h(self.ui_text), 0.12),
            primary_foreground: h(self.bg),
            selection: h(self.selection),
            document: h(self.bg),
            document_foreground: h(self.text),
            document_link: h(self.link),
            document_muted: h(self.muted),
            document_secondary: h(self.muted),
            ..base
        }
    }
}
