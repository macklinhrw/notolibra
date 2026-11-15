//! Layout parity with KaTeX in Chromium: widths, heights and depths, every
//! glyph's position and advance, rules and SVG path boxes, against
//! measurements from a hidden Electron window
//! (`archive/electron/scripts/native-editor/gen-math-layout-goldens.mjs`).

use math::layout::{LayoutOptions, MathLayout, PathCmd, layout};
use math::{Settings, render};
use serde::Deserialize;

#[derive(Deserialize)]
struct Golden {
    #[serde(rename = "fontSize")]
    font_size: f64,
    #[serde(rename = "displayWidth")]
    display_width: f64,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    tex: String,
    display: u8,
    width: f64,
    height: f64,
    depth: f64,
    #[serde(rename = "lineAscent")]
    line_ascent: f64,
    #[serde(rename = "lineDescent")]
    line_descent: f64,
    /// [char, "family[ bold][ italic]|size|color", x, baseline y, advance]
    glyphs: Vec<(String, String, f64, f64, f64)>,
    rules: Vec<[f64; 4]>,
    paths: Vec<[f64; 4]>,
}

/// Positions within a hundredth of an em at 20px (Chromium lays out in
/// 1/64 px and KaTeX rounds styles to 1e-4 em).
const TOL: f64 = 0.2;

fn face_key(face: math::fonts::Face) -> String {
    let mut s = face.family().to_owned();
    if face.bold() {
        s.push_str(" bold");
    }
    if face.italic() {
        s.push_str(" italic");
    }
    s
}

fn path_box(cmds: &[PathCmd], clip: (f64, f64, f64, f64)) -> Option<[f64; 4]> {
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    let mut add = |x: f64, y: f64| {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    };
    let (mut cx, mut cy) = (0.0, 0.0);
    for c in cmds {
        match *c {
            PathCmd::MoveTo(x, y) | PathCmd::LineTo(x, y) => {
                add(x, y);
                cx = x;
                cy = y;
            }
            PathCmd::QuadTo(a, b, x, y) => {
                for i in 0..=16 {
                    let t = i as f64 / 16.0;
                    let u = 1.0 - t;
                    add(u * u * cx + 2.0 * u * t * a + t * t * x, u * u * cy + 2.0 * u * t * b + t * t * y);
                }
                cx = x;
                cy = y;
            }
            PathCmd::CubicTo(a, b, c2, d, x, y) => {
                for i in 0..=16 {
                    let t = i as f64 / 16.0;
                    let u = 1.0 - t;
                    add(
                        u * u * u * cx + 3.0 * u * u * t * a + 3.0 * u * t * t * c2 + t * t * t * x,
                        u * u * u * cy + 3.0 * u * u * t * b + 3.0 * u * t * t * d + t * t * t * y,
                    );
                }
                cx = x;
                cy = y;
            }
            PathCmd::Close => {}
        }
    }
    if x0 > x1 {
        return None;
    }
    let l = x0.max(clip.0);
    let t = y0.max(clip.1);
    let r = x1.min(clip.0 + clip.2);
    let b = y1.min(clip.1 + clip.3);
    (r - l >= 0.01 && b - t >= 0.01).then_some([l, t, r - l, b - t])
}

/// Whether every character is in a KaTeX font (else the browser used a
/// system fallback font, which the test can't reproduce).
fn katex_fonts_cover(case: &Case, l: &MathLayout) -> bool {
    l.glyphs.iter().all(|g| g.face.metrics().is_some_and(|m| g.text.chars().all(|c| c.is_whitespace() || m.covers(c))))
        && case.glyphs.iter().all(|g| !g.0.is_empty())
}

struct Score {
    fallback: usize,
    formulas: usize,
    exact: usize,
    glyphs: usize,
    glyphs_ok: usize,
    rules: usize,
    rules_ok: usize,
    paths: usize,
    paths_ok: usize,
    size_ok: usize,
}

fn compare(case: &Case, l: &MathLayout, report: &mut Vec<String>) -> (bool, usize, usize, usize, bool) {
    let mut problems = Vec::new();
    let size_ok = (l.width - case.width).abs() <= TOL
        && (l.height - case.height).abs() <= TOL
        && (l.depth - case.depth).abs() <= TOL
        && (l.line_ascent - case.line_ascent).abs() <= TOL
        && (l.line_descent - case.line_descent).abs() <= TOL;
    if !size_ok {
        problems.push(format!(
            "size: got {:.2}x(+{:.2} -{:.2}) line (+{:.2} -{:.2}), want {:.2}x(+{:.2} -{:.2}) line (+{:.2} -{:.2})",
            l.width,
            l.height,
            l.depth,
            l.line_ascent,
            l.line_descent,
            case.width,
            case.height,
            case.depth,
            case.line_ascent,
            case.line_descent
        ));
    }
    // Per-character glyphs from the runs.
    let mut ours: Vec<(String, String, f64, f64, f64, bool)> = Vec::new();
    for g in l.glyphs.iter().filter(|g| !g.synthetic) {
        let mut x = g.x;
        for (c, a) in g.text.chars().zip(&g.advances) {
            if !c.is_whitespace() || c == '\u{a0}' {
                ours.push((c.to_string(), format!("{}|{}", face_key(g.face), (g.size * 100.0).round() / 100.0), x, g.y, *a, false));
            }
            x += a;
        }
    }
    let mut glyphs_ok = 0;
    for (ch, face, x, y, w) in &case.glyphs {
        let mut parts = face.split('|');
        let want = format!("{}|{}", parts.next().unwrap(), (parts.next().unwrap().parse::<f64>().unwrap() * 100.0).round() / 100.0);
        let found = ours.iter_mut().filter(|o| !o.5 && &o.0 == ch).min_by(|a, b| {
            let da = (a.2 - x).abs() + (a.3 - y).abs();
            let db = (b.2 - x).abs() + (b.3 - y).abs();
            da.total_cmp(&db)
        });
        match found {
            Some(o) if (o.2 - x).abs() <= TOL && (o.3 - y).abs() <= TOL && (o.4 - w).abs() <= TOL && o.1 == want => {
                o.5 = true;
                glyphs_ok += 1;
                let err = (o.2 - x).abs().max((o.3 - y).abs());
                MAX_GLYPH_ERR.with(|m| m.borrow_mut().push(err));
            }
            Some(o) => {
                problems.push(format!(
                    "glyph {ch:?} {want} at ({x:.2}, {y:.2}) w {w:.2}: got {} at ({:.2}, {:.2}) w {:.2}",
                    o.1, o.2, o.3, o.4
                ));
                o.5 = true;
            }
            None => problems.push(format!("glyph {ch:?} {want} at ({x:.2}, {y:.2}): missing")),
        }
    }
    for o in ours.iter().filter(|o| !o.5) {
        problems.push(format!("extra glyph {:?} {} at ({:.2}, {:.2})", o.0, o.1, o.2, o.3));
    }
    let mut rules: Vec<([f64; 4], bool)> = l.rules.iter().map(|r| ([r.x, r.y, r.width, r.height], false)).collect();
    let mut rules_ok = 0;
    for want in case.rules.iter().filter(|r| r[2] >= 0.01 && r[3] >= 0.01) {
        let near = rules.iter_mut().filter(|r| !r.1).min_by(|a, b| dist(&a.0, want).total_cmp(&dist(&b.0, want)));
        match near {
            Some(r) if dist(&r.0, want) <= TOL * 4.0 => {
                r.1 = true;
                rules_ok += 1;
            }
            Some(r) => {
                problems.push(format!("rule {want:?}: nearest {:?}", r.0.map(|v| (v * 100.0).round() / 100.0)));
                r.1 = true;
            }
            None => problems.push(format!("rule {want:?}: missing")),
        }
    }
    for r in rules.iter().filter(|r| !r.1) {
        problems.push(format!("extra rule {:?}", r.0.map(|v| (v * 100.0).round() / 100.0)));
    }
    let mut paths: Vec<([f64; 4], bool)> = l.paths.iter().filter_map(|p| path_box(&p.commands, p.clip)).map(|b| (b, false)).collect();
    let mut paths_ok = 0;
    for want in &case.paths {
        let near = paths.iter_mut().filter(|p| !p.1).min_by(|a, b| dist(&a.0, want).total_cmp(&dist(&b.0, want)));
        match near {
            Some(p) if dist(&p.0, want) <= 2.0 => {
                p.1 = true;
                paths_ok += 1;
            }
            Some(p) => {
                problems.push(format!("path {want:?}: nearest {:?}", p.0.map(|v| (v * 100.0).round() / 100.0)));
                p.1 = true;
            }
            None => problems.push(format!("path {want:?}: missing")),
        }
    }
    for p in paths.iter().filter(|p| !p.1) {
        problems.push(format!("extra path {:?}", p.0.map(|v| (v * 100.0).round() / 100.0)));
    }
    let ok = problems.is_empty();
    if !ok {
        report.push(format!("{} {:?}\n  {}", case.display, case.tex, problems.join("\n  ")));
    }
    (ok, glyphs_ok, rules_ok, paths_ok, size_ok)
}

thread_local! {
    static MAX_GLYPH_ERR: std::cell::RefCell<Vec<f64>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn dist(a: &[f64; 4], b: &[f64; 4]) -> f64 {
    (0..4).map(|i| (a[i] - b[i]).abs()).fold(0.0, f64::max)
}

#[test]
fn layout_matches_chromium() {
    let golden: Golden = serde_json::from_str(include_str!("golden/layout.json")).unwrap();
    let mut s =
        Score { fallback: 0, formulas: 0, exact: 0, glyphs: 0, glyphs_ok: 0, rules: 0, rules_ok: 0, paths: 0, paths_ok: 0, size_ok: 0 };
    let mut report = Vec::new();
    for case in &golden.cases {
        let display = case.display == 1;
        let Ok(node) = render(&case.tex, &Settings::display(display)) else {
            report.push(format!("{} {:?}\n  parse failed", case.display, case.tex));
            s.formulas += 1;
            continue;
        };
        let mut options = LayoutOptions::new(golden.font_size);
        if display {
            options.display_width = Some(golden.display_width);
        }
        let l = layout(&node, &options);
        if !katex_fonts_cover(case, &l) {
            s.fallback += 1;
            continue;
        }
        let (ok, g, r, p, size) = compare(case, &l, &mut report);
        s.formulas += 1;
        s.exact += ok as usize;
        s.size_ok += size as usize;
        s.glyphs += case.glyphs.len();
        s.glyphs_ok += g;
        s.rules += case.rules.iter().filter(|r| r[2] >= 0.01 && r[3] >= 0.01).count();
        s.rules_ok += r;
        s.paths += case.paths.len();
        s.paths_ok += p;
    }
    let path = std::env::temp_dir().join("math-layout-failures.txt");
    std::fs::write(&path, report.join("\n")).unwrap();
    println!(
        "layout parity: {}/{} formulas match fully ({} more use system fallback fonts, not compared); sizes {}/{}; glyphs {}/{}; rules {}/{}; paths {}/{} (tolerance {TOL}px at {}px)",
        s.exact,
        s.formulas,
        s.fallback,
        s.size_ok,
        s.formulas,
        s.glyphs_ok,
        s.glyphs,
        s.rules_ok,
        s.rules,
        s.paths_ok,
        s.paths,
        golden.font_size
    );
    MAX_GLYPH_ERR.with(|m| {
        let mut v = m.borrow().clone();
        v.sort_by(f64::total_cmp);
        if !v.is_empty() {
            let pct = |p: f64| v[((v.len() - 1) as f64 * p) as usize];
            println!(
                "glyph position error (px, goldens rounded to 0.01): median {:.3}, p99 {:.3}, max {:.3}",
                pct(0.5),
                pct(0.99),
                v[v.len() - 1]
            );
        }
    });
    println!("details: {}", path.display());
    assert!(s.exact == s.formulas, "{} of {} formulas differ from Chromium", s.formulas - s.exact, s.formulas);
}
