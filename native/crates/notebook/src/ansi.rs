//! ANSI colour codes in outputs (tracebacks, coloured logs, progress
//! bars): the text in runs, each with the colours and weight its SGR codes
//! set (`ansi_up`, as JupyterLab uses). Other escape sequences are dropped.

/// A colour: one of the 256 indexed colours (0–15 the theme's), or RGB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnsiColor {
    Indexed(u8),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AnsiStyle {
    pub fg: Option<AnsiColor>,
    pub bg: Option<AnsiColor>,
    pub bold: bool,
    pub faint: bool,
    pub italic: bool,
    pub underline: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnsiRun {
    pub text: String,
    pub style: AnsiStyle,
}

/// Text without its escape sequences.
pub fn strip_ansi(text: &str) -> String {
    ansi_runs(text).into_iter().map(|r| r.text).collect()
}

/// The text in runs of one style.
pub fn ansi_runs(text: &str) -> Vec<AnsiRun> {
    let mut runs: Vec<AnsiRun> = Vec::new();
    let mut style = AnsiStyle::default();
    let mut current = String::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut plain_from = 0;
    while i < bytes.len() {
        if bytes[i] != 0x1b {
            i += 1;
            continue;
        }
        current.push_str(&text[plain_from..i]);
        // ESC [ params final: CSI. Anything else after ESC: drop ESC and the next char.
        if bytes.get(i + 1) == Some(&b'[') {
            let mut j = i + 2;
            while j < bytes.len() && !(0x40..=0x7e).contains(&bytes[j]) {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'm' {
                let next = apply_sgr(style, &text[i + 2..j]);
                if next != style {
                    if !current.is_empty() {
                        runs.push(AnsiRun { text: std::mem::take(&mut current), style });
                    }
                    style = next;
                }
            }
            i = (j + 1).min(bytes.len());
        } else if bytes.get(i + 1) == Some(&b']') {
            // OSC (hyperlinks, titles): to BEL or ESC \.
            let mut j = i + 2;
            while j < bytes.len() && bytes[j] != 0x07 && !(bytes[j] == 0x1b && bytes.get(j + 1) == Some(&b'\\')) {
                j += 1;
            }
            i = if j < bytes.len() && bytes[j] == 0x1b { j + 2 } else { j + 1 }.min(bytes.len());
        } else {
            i = (i + 2).min(bytes.len());
            while i < bytes.len() && !text.is_char_boundary(i) {
                i += 1;
            }
        }
        plain_from = i;
    }
    current.push_str(&text[plain_from.min(text.len())..]);
    if !current.is_empty() {
        runs.push(AnsiRun { text: current, style });
    }
    runs
}

fn apply_sgr(mut style: AnsiStyle, params: &str) -> AnsiStyle {
    let codes: Vec<u32> = if params.is_empty() { vec![0] } else { params.split(';').map(|p| p.parse().unwrap_or(0)).collect() };
    let mut k = 0;
    while k < codes.len() {
        let code = codes[k];
        match code {
            0 => style = AnsiStyle::default(),
            1 => style.bold = true,
            2 => style.faint = true,
            3 => style.italic = true,
            4 => style.underline = true,
            22 => {
                style.bold = false;
                style.faint = false;
            }
            23 => style.italic = false,
            24 => style.underline = false,
            30..=37 => style.fg = Some(AnsiColor::Indexed((code - 30) as u8)),
            39 => style.fg = None,
            40..=47 => style.bg = Some(AnsiColor::Indexed((code - 40) as u8)),
            49 => style.bg = None,
            90..=97 => style.fg = Some(AnsiColor::Indexed((code - 90 + 8) as u8)),
            100..=107 => style.bg = Some(AnsiColor::Indexed((code - 100 + 8) as u8)),
            38 | 48 => {
                let color = match codes.get(k + 1) {
                    Some(5) => {
                        let c = codes.get(k + 2).copied().unwrap_or(0).min(255) as u8;
                        k += 2;
                        Some(AnsiColor::Indexed(c))
                    }
                    Some(2) => {
                        let channel = |n: usize| codes.get(k + n).copied().unwrap_or(0).min(255) as u8;
                        let c = AnsiColor::Rgb(channel(2), channel(3), channel(4));
                        k += 4;
                        Some(c)
                    }
                    _ => None,
                };
                if code == 38 {
                    style.fg = color;
                } else {
                    style.bg = color;
                }
            }
            _ => {}
        }
        k += 1;
    }
    style
}

/// An indexed colour as RGB: 0–15 xterm's, then the 6×6×6 cube and the
/// grey ramp. (The app maps 0–15 to its theme's colours instead.)
pub fn indexed_rgb(index: u8) -> (u8, u8, u8) {
    const BASE: [(u8, u8, u8); 16] = [
        (0, 0, 0),
        (205, 49, 49),
        (13, 188, 121),
        (229, 229, 16),
        (36, 114, 200),
        (188, 63, 188),
        (17, 168, 205),
        (229, 229, 229),
        (102, 102, 102),
        (241, 76, 76),
        (35, 209, 139),
        (245, 245, 67),
        (59, 142, 234),
        (214, 112, 214),
        (41, 184, 219),
        (255, 255, 255),
    ];
    match index {
        0..=15 => BASE[index as usize],
        16..=231 => {
            let i = index - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            (level(i / 36), level((i / 6) % 6), level(i % 6))
        }
        _ => {
            let v = 8 + (index - 232) * 10;
            (v, v, v)
        }
    }
}
