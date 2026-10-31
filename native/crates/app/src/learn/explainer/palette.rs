//! The explainer format's palette in the app's theme: its six hues as the
//! house style has them, its neutrals from the theme, so a page reads in
//! whatever theme the app is in.

use gpui_kit::*;

/// The palette's colours for one theme.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub ink: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
    pub edge: Hsla,
    pub line: Hsla,
    pub bg: Hsla,
    pub card: Hsla,
    pub raised: Hsla,
}

/// The six hues (the house style's, `explainer.js`'s `HUES`).
pub const HUES: [(&str, u32); 6] = [("blue", 0x60a5fa), ("green", 0x4ade80), ("red", 0xf87171), ("cyan", 0x22d3ee), ("pink", 0xf472b6), ("violet", 0xc4b5fd)];

/// `a` moved `amount` of the way to `b`, opaque.
fn solid_mix(a: Hsla, b: Hsla, amount: f32) -> Hsla {
    let mut c = ui::mix(a, b, amount);
    c.a = 1.;
    c
}

impl Palette {
    /// The neutrals step from the page's background towards its text as
    /// the house style's do (`browser.js`'s `NEUTRALS`: a card 4.5% of the
    /// way, a raised box 8.5%, a line 15%, an edge 24%), opaque, so cards,
    /// boxes and their borders show in every theme. The theme's own surfaces
    /// and border are for the app's chrome: some sit below the background,
    /// and the border is a faint translucent hairline.
    pub fn of(c: &ui::Colors) -> Palette {
        let (bg, fg) = (solid_mix(c.background, c.background, 0.), c.foreground);
        Palette {
            ink: fg,
            muted: c.muted_foreground,
            faint: c.muted_foreground.opacity(0.55),
            edge: solid_mix(bg, fg, 0.24),
            line: solid_mix(bg, fg, 0.15),
            bg,
            card: solid_mix(bg, fg, 0.045),
            raised: solid_mix(bg, fg, 0.085),
        }
    }

    /// A palette name (`blue`, `blue-soft`, `muted`, …), `none`, or `None`
    /// for anything else.
    pub fn color(&self, name: &str) -> Option<Option<Hsla>> {
        if name == "none" {
            return Some(None);
        }
        let (base, soft) = match name.strip_suffix("-soft") {
            Some(base) => (base, true),
            None => (name, false),
        };
        if let Some((_, hex)) = HUES.iter().find(|(n, _)| *n == base) {
            let color: Hsla = rgb(*hex).into();
            return Some(Some(if soft { color.opacity(0.16) } else { color }));
        }
        if soft {
            return None;
        }
        Some(Some(match name {
            "ink" => self.ink,
            "muted" => self.muted,
            "faint" => self.faint,
            "edge" => self.edge,
            "line" => self.line,
            "bg" => self.bg,
            "card" => self.card,
            "raised" => self.raised,
            _ => return None,
        }))
    }

    /// A colour class of the text (`blue`, … `muted`).
    pub fn class(&self, class: &str) -> Option<Hsla> {
        self.color(class).flatten()
    }

    /// TeX with the palette's hues for `\textcolor{blue}` and `\color{blue}`
    /// (the math crate knows CSS's blue, too dark on the house style).
    pub fn tex(tex: &str) -> String {
        let mut out = tex.to_owned();
        for (name, hex) in HUES {
            for command in ["\\textcolor{", "\\color{"] {
                out = out.replace(&format!("{command}{name}}}"), &format!("{command}#{hex:06x}}}"));
            }
        }
        out
    }
}
