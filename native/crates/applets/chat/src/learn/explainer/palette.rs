//! The explainer format's palette in the app's theme: its eight hues as the
//! house style has them, its neutrals from the theme, so a page reads in
//! whatever theme the app is in.

use gpui_kit::*;

/// The palette's colours for one theme.
#[derive(Clone, Copy, Debug, PartialEq)]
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

/// The eight hues (the house style's, `explainer.js`'s `HUES`).
pub const HUES: [(&str, u32); 8] = [
    ("blue", 0x60a5fa),
    ("green", 0x4ade80),
    ("red", 0xf87171),
    ("cyan", 0x22d3ee),
    ("pink", 0xf472b6),
    ("violet", 0xc4b5fd),
    ("orange", 0xfb923c),
    ("yellow", 0xfacc15),
];

/// A colour as the engine takes and gives one: `#rrggbb`, or `#rrggbbaa`
/// when it isn't opaque.
pub fn hex(color: Hsla) -> String {
    let c = Rgba::from(color);
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    if c.a >= 0.998 {
        format!("#{:02x}{:02x}{:02x}", byte(c.r), byte(c.g), byte(c.b))
    } else {
        format!("#{:02x}{:02x}{:02x}{:02x}", byte(c.r), byte(c.g), byte(c.b), byte(c.a))
    }
}

/// `#rgb`, `#rrggbb` or `#rrggbbaa` (a colour the engine computed), as
/// (r, g, b, a) bytes.
pub fn parse_hex(text: &str) -> Option<[u8; 4]> {
    let hex = text.strip_prefix('#')?;
    let at = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
    match hex.len() {
        3 => {
            let d = |i: usize| u8::from_str_radix(hex.get(i..i + 1)?, 16).ok().map(|n| n * 17);
            Some([d(0)?, d(1)?, d(2)?, 255])
        }
        6 => Some([at(0)?, at(2)?, at(4)?, 255]),
        8 => Some([at(0)?, at(2)?, at(4)?, at(6)?]),
        _ => None,
    }
}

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

    /// The theme's palette as the engine's `host.palette()` gives it (the
    /// engine computes every shade, scale and gradient stop from it): each
    /// hue and neutral by name, as `#rrggbb[aa]`.
    pub fn host_json(&self) -> String {
        let mut map = serde_json::Map::new();
        for (name, rgb) in HUES {
            map.insert(name.into(), format!("#{rgb:06x}").into());
        }
        for name in ["ink", "muted", "faint", "edge", "line", "bg", "card", "raised"] {
            if let Some(Some(color)) = self.color(name) {
                map.insert(name.into(), hex(color).into());
            }
        }
        serde_json::Value::Object(map).to_string()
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
