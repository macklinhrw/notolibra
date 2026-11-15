//! The KaTeX fonts (SIL OFL 1.1; see `fonts/README.md`), bundled so the app
//! can register them with its text system.

/// A KaTeX font face: `"Main-Regular"` etc. as `fontMetricsData` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    AMSRegular,
    CaligraphicBold,
    CaligraphicRegular,
    FrakturBold,
    FrakturRegular,
    MainBold,
    MainBoldItalic,
    MainItalic,
    MainRegular,
    MathBoldItalic,
    MathItalic,
    SansSerifBold,
    SansSerifItalic,
    SansSerifRegular,
    ScriptRegular,
    Size1Regular,
    Size2Regular,
    Size3Regular,
    Size4Regular,
    TypewriterRegular,
}

impl Face {
    pub const ALL: [Face; 20] = [
        Face::AMSRegular,
        Face::CaligraphicBold,
        Face::CaligraphicRegular,
        Face::FrakturBold,
        Face::FrakturRegular,
        Face::MainBold,
        Face::MainBoldItalic,
        Face::MainItalic,
        Face::MainRegular,
        Face::MathBoldItalic,
        Face::MathItalic,
        Face::SansSerifBold,
        Face::SansSerifItalic,
        Face::SansSerifRegular,
        Face::ScriptRegular,
        Face::Size1Regular,
        Face::Size2Regular,
        Face::Size3Regular,
        Face::Size4Regular,
        Face::TypewriterRegular,
    ];

    /// KaTeX's name for the face.
    pub fn name(self) -> &'static str {
        match self {
            Face::AMSRegular => "AMS-Regular",
            Face::CaligraphicBold => "Caligraphic-Bold",
            Face::CaligraphicRegular => "Caligraphic-Regular",
            Face::FrakturBold => "Fraktur-Bold",
            Face::FrakturRegular => "Fraktur-Regular",
            Face::MainBold => "Main-Bold",
            Face::MainBoldItalic => "Main-BoldItalic",
            Face::MainItalic => "Main-Italic",
            Face::MainRegular => "Main-Regular",
            Face::MathBoldItalic => "Math-BoldItalic",
            Face::MathItalic => "Math-Italic",
            Face::SansSerifBold => "SansSerif-Bold",
            Face::SansSerifItalic => "SansSerif-Italic",
            Face::SansSerifRegular => "SansSerif-Regular",
            Face::ScriptRegular => "Script-Regular",
            Face::Size1Regular => "Size1-Regular",
            Face::Size2Regular => "Size2-Regular",
            Face::Size3Regular => "Size3-Regular",
            Face::Size4Regular => "Size4-Regular",
            Face::TypewriterRegular => "Typewriter-Regular",
        }
    }

    pub fn from_name(name: &str) -> Option<Face> {
        Face::ALL.into_iter().find(|f| f.name() == name)
    }

    /// The CSS font family (`KaTeX_Main`, …).
    pub fn family(self) -> &'static str {
        match self.name().split('-').next().unwrap() {
            "AMS" => "KaTeX_AMS",
            "Caligraphic" => "KaTeX_Caligraphic",
            "Fraktur" => "KaTeX_Fraktur",
            "Main" => "KaTeX_Main",
            "Math" => "KaTeX_Math",
            "SansSerif" => "KaTeX_SansSerif",
            "Script" => "KaTeX_Script",
            "Size1" => "KaTeX_Size1",
            "Size2" => "KaTeX_Size2",
            "Size3" => "KaTeX_Size3",
            "Size4" => "KaTeX_Size4",
            "Typewriter" => "KaTeX_Typewriter",
            _ => "KaTeX_Main",
        }
    }

    pub fn bold(self) -> bool {
        self.name().ends_with("Bold") || self.name().ends_with("BoldItalic")
    }

    pub fn italic(self) -> bool {
        self.name().ends_with("Italic")
    }

    /// The TrueType file.
    pub fn data(self) -> &'static [u8] {
        match self {
            Face::AMSRegular => include_bytes!("../fonts/KaTeX_AMS-Regular.ttf"),
            Face::CaligraphicBold => include_bytes!("../fonts/KaTeX_Caligraphic-Bold.ttf"),
            Face::CaligraphicRegular => include_bytes!("../fonts/KaTeX_Caligraphic-Regular.ttf"),
            Face::FrakturBold => include_bytes!("../fonts/KaTeX_Fraktur-Bold.ttf"),
            Face::FrakturRegular => include_bytes!("../fonts/KaTeX_Fraktur-Regular.ttf"),
            Face::MainBold => include_bytes!("../fonts/KaTeX_Main-Bold.ttf"),
            Face::MainBoldItalic => include_bytes!("../fonts/KaTeX_Main-BoldItalic.ttf"),
            Face::MainItalic => include_bytes!("../fonts/KaTeX_Main-Italic.ttf"),
            Face::MainRegular => include_bytes!("../fonts/KaTeX_Main-Regular.ttf"),
            Face::MathBoldItalic => include_bytes!("../fonts/KaTeX_Math-BoldItalic.ttf"),
            Face::MathItalic => include_bytes!("../fonts/KaTeX_Math-Italic.ttf"),
            Face::SansSerifBold => include_bytes!("../fonts/KaTeX_SansSerif-Bold.ttf"),
            Face::SansSerifItalic => include_bytes!("../fonts/KaTeX_SansSerif-Italic.ttf"),
            Face::SansSerifRegular => include_bytes!("../fonts/KaTeX_SansSerif-Regular.ttf"),
            Face::ScriptRegular => include_bytes!("../fonts/KaTeX_Script-Regular.ttf"),
            Face::Size1Regular => include_bytes!("../fonts/KaTeX_Size1-Regular.ttf"),
            Face::Size2Regular => include_bytes!("../fonts/KaTeX_Size2-Regular.ttf"),
            Face::Size3Regular => include_bytes!("../fonts/KaTeX_Size3-Regular.ttf"),
            Face::Size4Regular => include_bytes!("../fonts/KaTeX_Size4-Regular.ttf"),
            Face::TypewriterRegular => include_bytes!("../fonts/KaTeX_Typewriter-Regular.ttf"),
        }
    }
}

/// The parts of a TrueType font the layout needs: advances and the cmap.
pub struct Metrics {
    units_per_em: f64,
    /// `hhea` ascender and descender (positive below), in ems.
    pub ascent: f64,
    pub descent: f64,
    advances: Vec<u16>,
    /// `loca` offsets into `glyf` (absolute), and the font data.
    loca: Vec<u32>,
    glyf: usize,
    data: &'static [u8],
    /// (first code point, last code point, glyph id delta or explicit ids), sorted.
    cmap: Vec<(u32, u32, CmapRange)>,
}

enum CmapRange {
    Delta(i64),
    Ids(Vec<u16>),
}

fn be16(d: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([d[o], d[o + 1]])
}

fn be32(d: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn table(d: &[u8], tag: &[u8; 4]) -> Option<usize> {
    let n = be16(d, 4) as usize;
    (0..n).map(|i| 12 + 16 * i).find(|&r| &d[r..r + 4] == tag).map(|r| be32(d, r + 8) as usize)
}

impl Metrics {
    fn parse(d: &'static [u8]) -> Option<Metrics> {
        let head = table(d, b"head")?;
        let units_per_em = be16(d, head + 18) as f64;
        let hhea = table(d, b"hhea")?;
        let n_hmetrics = be16(d, hhea + 34) as usize;
        let ascent = be16(d, hhea + 4) as i16 as f64 / units_per_em;
        let descent = -(be16(d, hhea + 6) as i16 as f64) / units_per_em;
        let hmtx = table(d, b"hmtx")?;
        let advances = (0..n_hmetrics).map(|i| be16(d, hmtx + 4 * i)).collect();
        let long = be16(d, head + 50) == 1;
        let maxp = table(d, b"maxp")?;
        let n_glyphs = be16(d, maxp + 4) as usize;
        let loca_at = table(d, b"loca")?;
        let glyf = table(d, b"glyf")?;
        let loca = (0..=n_glyphs).map(|i| if long { be32(d, loca_at + 4 * i) } else { be16(d, loca_at + 2 * i) as u32 * 2 }).collect();
        let cmap = table(d, b"cmap")?;
        let mut best = None;
        for i in 0..be16(d, cmap + 2) as usize {
            let rec = cmap + 4 + 8 * i;
            let (platform, encoding) = (be16(d, rec), be16(d, rec + 2));
            let sub = cmap + be32(d, rec + 4) as usize;
            let format = be16(d, sub);
            if (platform == 3 && (encoding == 1 || encoding == 10)) || platform == 0 {
                if format == 12 || (format == 4 && best.is_none()) {
                    best = Some(sub);
                }
            }
        }
        let sub = best?;
        let mut ranges = Vec::new();
        match be16(d, sub) {
            4 => {
                let seg2 = be16(d, sub + 6) as usize;
                let ends = sub + 14;
                let starts = ends + seg2 + 2;
                let deltas = starts + seg2;
                let offsets = deltas + seg2;
                for s in (0..seg2).step_by(2) {
                    let (end, start) = (be16(d, ends + s) as u32, be16(d, starts + s) as u32);
                    let delta = be16(d, deltas + s) as i16 as i64;
                    let ro = be16(d, offsets + s) as usize;
                    if start == 0xFFFF {
                        continue;
                    }
                    if ro == 0 {
                        ranges.push((start, end, CmapRange::Delta(delta)));
                    } else {
                        let ids = (start..=end)
                            .map(|c| {
                                let at = offsets + s + ro + 2 * (c - start) as usize;
                                let g = be16(d, at);
                                if g == 0 { 0 } else { ((g as i64 + delta) & 0xFFFF) as u16 }
                            })
                            .collect();
                        ranges.push((start, end, CmapRange::Ids(ids)));
                    }
                }
            }
            12 => {
                let n = be32(d, sub + 12) as usize;
                for i in 0..n {
                    let g = sub + 16 + 12 * i;
                    let (start, end, id) = (be32(d, g), be32(d, g + 4), be32(d, g + 8));
                    ranges.push((start, end, CmapRange::Delta(id as i64 - start as i64)));
                }
            }
            _ => return None,
        }
        ranges.sort_by_key(|r| r.0);
        Some(Metrics { units_per_em, ascent, descent, advances, loca, glyf, data: d, cmap: ranges })
    }

    fn glyph(&self, c: char) -> Option<u16> {
        let c = c as u32;
        let i = self.cmap.partition_point(|r| r.0 <= c).checked_sub(1)?;
        let (start, end, range) = &self.cmap[i];
        if c > *end {
            return None;
        }
        let g = match range {
            CmapRange::Delta(delta) => ((c as i64 + delta) & 0xFFFF) as u16,
            CmapRange::Ids(ids) => ids[(c - start) as usize],
        };
        (g != 0).then_some(g)
    }

    /// The outline of `c` in ems: x right, y up from the baseline. Quadratic
    /// TrueType contours, composite glyphs resolved.
    pub fn outline(&self, c: char) -> Option<Vec<crate::layout::PathCmd>> {
        let mut out = Vec::new();
        self.glyph_outline(self.glyph(c)?, (1.0, 0.0, 0.0, 1.0, 0.0, 0.0), 0, &mut out);
        Some(out)
    }

    fn glyph_outline(&self, g: u16, m: (f64, f64, f64, f64, f64, f64), depth: usize, out: &mut Vec<crate::layout::PathCmd>) {
        use crate::layout::PathCmd;
        let (Some(&start), Some(&end)) = (self.loca.get(g as usize), self.loca.get(g as usize + 1)) else { return };
        if end <= start || depth > 8 {
            return;
        }
        let d = self.data;
        let at = self.glyf + start as usize;
        let n_contours = be16(d, at) as i16;
        let em = self.units_per_em;
        let map = |x: f64, y: f64| ((m.0 * x + m.2 * y + m.4) / em, (m.1 * x + m.3 * y + m.5) / em);
        if n_contours < 0 {
            // Composite: components with offsets (and optional scales).
            let mut p = at + 10;
            loop {
                let flags = be16(d, p);
                let glyph = be16(d, p + 2);
                p += 4;
                let (dx, dy) = if flags & 1 != 0 {
                    let v = (be16(d, p) as i16 as f64, be16(d, p + 2) as i16 as f64);
                    p += 4;
                    v
                } else {
                    let v = (d[p] as i8 as f64, d[p + 1] as i8 as f64);
                    p += 2;
                    v
                };
                let f2 = |o: usize| be16(d, o) as i16 as f64 / 16384.0;
                let (a, b, c2, e) = if flags & 8 != 0 {
                    let s = f2(p);
                    p += 2;
                    (s, 0.0, 0.0, s)
                } else if flags & 0x40 != 0 {
                    let v = (f2(p), 0.0, 0.0, f2(p + 2));
                    p += 4;
                    v
                } else if flags & 0x80 != 0 {
                    let v = (f2(p), f2(p + 2), f2(p + 4), f2(p + 6));
                    p += 8;
                    v
                } else {
                    (1.0, 0.0, 0.0, 1.0)
                };
                // Compose with the parent transform.
                let child = (
                    m.0 * a + m.2 * b,
                    m.1 * a + m.3 * b,
                    m.0 * c2 + m.2 * e,
                    m.1 * c2 + m.3 * e,
                    m.0 * dx + m.2 * dy + m.4,
                    m.1 * dx + m.3 * dy + m.5,
                );
                self.glyph_outline(glyph, child, depth + 1, out);
                if flags & 0x20 == 0 {
                    break;
                }
            }
            return;
        }
        let n = n_contours as usize;
        let ends: Vec<usize> = (0..n).map(|i| be16(d, at + 10 + 2 * i) as usize).collect();
        let n_points = ends.last().map_or(0, |e| e + 1);
        let mut p = at + 10 + 2 * n;
        let instr = be16(d, p) as usize;
        p += 2 + instr;
        let mut flags = Vec::with_capacity(n_points);
        while flags.len() < n_points {
            let f = d[p];
            p += 1;
            flags.push(f);
            if f & 8 != 0 {
                let r = d[p];
                p += 1;
                for _ in 0..r {
                    flags.push(f);
                }
            }
        }
        let coord = |short: u8, same: u8, flags: &[u8], p: &mut usize| -> Vec<f64> {
            let mut v = 0.0;
            flags
                .iter()
                .map(|&f| {
                    if f & short != 0 {
                        let dv = d[*p] as f64;
                        *p += 1;
                        v += if f & same != 0 { dv } else { -dv };
                    } else if f & same == 0 {
                        v += be16(d, *p) as i16 as f64;
                        *p += 2;
                    }
                    v
                })
                .collect()
        };
        let xs = coord(2, 16, &flags, &mut p);
        let ys = coord(4, 32, &flags, &mut p);
        let mut first = 0;
        for &last in &ends {
            let pts: Vec<(f64, f64, bool)> = (first..=last).map(|i| (xs[i], ys[i], flags[i] & 1 != 0)).collect();
            first = last + 1;
            if pts.is_empty() {
                continue;
            }
            // Start on an on-curve point (or the midpoint of two off-curve ones).
            let k = pts.len();
            let s = pts.iter().position(|p| p.2);
            let (start, rot) = match s {
                Some(i) => ((pts[i].0, pts[i].1), i),
                None => (((pts[0].0 + pts[1 % k].0) / 2.0, (pts[0].1 + pts[1 % k].1) / 2.0), 0),
            };
            let (sx, sy) = map(start.0, start.1);
            out.push(PathCmd::MoveTo(sx, sy));
            let mut ctrl: Option<(f64, f64)> = None;
            for j in 1..=k {
                let (x, y, on) = pts[(rot + j) % k];
                if on {
                    let (px, py) = map(x, y);
                    match ctrl.take() {
                        Some((cx, cy)) => {
                            let (qx, qy) = map(cx, cy);
                            out.push(PathCmd::QuadTo(qx, qy, px, py));
                        }
                        None => out.push(PathCmd::LineTo(px, py)),
                    }
                } else {
                    if let Some((cx, cy)) = ctrl {
                        let (mx, my) = ((cx + x) / 2.0, (cy + y) / 2.0);
                        let (qx, qy) = map(cx, cy);
                        let (ex, ey) = map(mx, my);
                        out.push(PathCmd::QuadTo(qx, qy, ex, ey));
                    }
                    ctrl = Some((x, y));
                }
            }
            if let Some((cx, cy)) = ctrl {
                let (qx, qy) = map(cx, cy);
                out.push(PathCmd::QuadTo(qx, qy, sx, sy));
            }
            out.push(PathCmd::Close);
        }
    }

    /// Whether the font has a glyph for `c`.
    pub fn covers(&self, c: char) -> bool {
        self.glyph(c).is_some()
    }

    /// The advance of `c` in ems, if the font has it.
    pub fn advance(&self, c: char) -> Option<f64> {
        let g = self.glyph(c)? as usize;
        let a = self.advances.get(g).or(self.advances.last())?;
        Some(*a as f64 / self.units_per_em)
    }
}

static METRICS: std::sync::LazyLock<Vec<Option<Metrics>>> =
    std::sync::LazyLock::new(|| Face::ALL.iter().map(|f| Metrics::parse(f.data())).collect());

impl Face {
    /// Advance widths and coverage from the bundled font file.
    pub fn metrics(self) -> Option<&'static Metrics> {
        let i = Face::ALL.iter().position(|f| *f == self)?;
        METRICS[i].as_ref()
    }
}
