//! SVG path data (`d`) for a figure's `path` shapes: the commands figures
//! use (M L H V Q T C S A Z, absolute and relative), as points and curves
//! to hand to gpui's `PathBuilder` through a transform.

/// One step of a path, in absolute coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Move(f32, f32),
    Line(f32, f32),
    Quad { cx: f32, cy: f32, x: f32, y: f32 },
    Cubic { c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32 },
    Close,
}

fn numbers(text: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c.is_ascii_digit() || c == '-' || c == '+' || c == '.' {
            let start = i;
            i += 1;
            let mut dot = c == '.';
            let mut exp = false;
            while i < bytes.len() {
                let d = bytes[i] as char;
                if d.is_ascii_digit() {
                    i += 1;
                } else if d == '.' && !dot && !exp {
                    dot = true;
                    i += 1;
                } else if (d == 'e' || d == 'E') && !exp {
                    exp = true;
                    i += 1;
                    if i < bytes.len() && (bytes[i] == b'-' || bytes[i] == b'+') {
                        i += 1;
                    }
                } else {
                    break;
                }
            }
            if let Ok(n) = text[start..i].parse::<f32>() {
                out.push(n);
            }
        } else {
            i += 1;
        }
    }
    out
}

/// The path's steps; arcs become cubic curves.
pub fn parse(d: &str) -> Vec<Step> {
    let mut steps = Vec::new();
    let (mut x, mut y, mut sx, mut sy) = (0f32, 0f32, 0f32, 0f32);
    // The last control point, for T and S.
    let (mut qx, mut qy, mut cx2, mut cy2) = (0f32, 0f32, 0f32, 0f32);
    let mut last = ' ';
    let mut chunks: Vec<(char, Vec<f32>)> = Vec::new();
    let mut start = None;
    for (i, c) in d.char_indices() {
        if c.is_ascii_alphabetic() && c != 'e' && c != 'E' {
            if let Some((cmd, from)) = start {
                chunks.push((cmd, numbers(&d[from..i])));
            }
            start = Some((c, i + 1));
        }
    }
    if let Some((cmd, from)) = start {
        chunks.push((cmd, numbers(&d[from..])));
    }
    for (cmd, args) in chunks {
        let rel = cmd.is_ascii_lowercase();
        let upper = cmd.to_ascii_uppercase();
        let ox = |x: f32| if rel { x } else { 0. };
        let take = match upper {
            'M' | 'L' | 'T' => 2,
            'H' | 'V' => 1,
            'Q' | 'S' => 4,
            'C' => 6,
            'A' => 7,
            _ => 0,
        };
        if upper == 'Z' {
            steps.push(Step::Close);
            x = sx;
            y = sy;
            last = 'Z';
            continue;
        }
        if take == 0 {
            continue;
        }
        for (n, a) in args.chunks(take).enumerate() {
            if a.len() < take {
                break;
            }
            let (bx, by) = (if rel { x } else { 0. }, if rel { y } else { 0. });
            let _ = ox;
            match upper {
                'M' if n == 0 => {
                    x = bx + a[0];
                    y = by + a[1];
                    sx = x;
                    sy = y;
                    steps.push(Step::Move(x, y));
                }
                'M' | 'L' => {
                    x = bx + a[0];
                    y = by + a[1];
                    steps.push(Step::Line(x, y));
                }
                'H' => {
                    x = bx + a[0];
                    steps.push(Step::Line(x, y));
                }
                'V' => {
                    y = by + a[0];
                    steps.push(Step::Line(x, y));
                }
                'Q' => {
                    qx = bx + a[0];
                    qy = by + a[1];
                    x = bx + a[2];
                    y = by + a[3];
                    steps.push(Step::Quad { cx: qx, cy: qy, x, y });
                }
                'T' => {
                    let (rx, ry) = if matches!(last, 'Q' | 'T') { (2. * x - qx, 2. * y - qy) } else { (x, y) };
                    qx = rx;
                    qy = ry;
                    x = bx + a[0];
                    y = by + a[1];
                    steps.push(Step::Quad { cx: qx, cy: qy, x, y });
                }
                'C' => {
                    let (c1x, c1y) = (bx + a[0], by + a[1]);
                    cx2 = bx + a[2];
                    cy2 = by + a[3];
                    x = bx + a[4];
                    y = by + a[5];
                    steps.push(Step::Cubic { c1x, c1y, c2x: cx2, c2y: cy2, x, y });
                }
                'S' => {
                    let (c1x, c1y) = if matches!(last, 'C' | 'S') { (2. * x - cx2, 2. * y - cy2) } else { (x, y) };
                    cx2 = bx + a[0];
                    cy2 = by + a[1];
                    x = bx + a[2];
                    y = by + a[3];
                    steps.push(Step::Cubic { c1x, c1y, c2x: cx2, c2y: cy2, x, y });
                }
                'A' => {
                    let (ex, ey) = (bx + a[5], by + a[6]);
                    arc(&mut steps, (x, y), a[0], a[1], a[2], a[3] != 0., a[4] != 0., (ex, ey));
                    x = ex;
                    y = ey;
                }
                _ => {}
            }
            last = upper;
        }
    }
    steps
}

/// An SVG arc as cubic curves (the endpoint parameterisation, SVG 1.1 F.6).
fn arc(steps: &mut Vec<Step>, from: (f32, f32), rx: f32, ry: f32, rotation: f32, large: bool, sweep: bool, to: (f32, f32)) {
    let (x1, y1) = from;
    let (x2, y2) = to;
    if rx == 0. || ry == 0. || (x1 == x2 && y1 == y2) {
        steps.push(Step::Line(x2, y2));
        return;
    }
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    let phi = rotation.to_radians();
    let (sin, cos) = phi.sin_cos();
    let dx = (x1 - x2) / 2.;
    let dy = (y1 - y2) / 2.;
    let x1p = cos * dx + sin * dy;
    let y1p = -sin * dx + cos * dy;
    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1. {
        rx *= lambda.sqrt();
        ry *= lambda.sqrt();
    }
    let num = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
    let den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
    let mut coef = (num / den).max(0.).sqrt();
    if large == sweep {
        coef = -coef;
    }
    let cxp = coef * rx * y1p / ry;
    let cyp = -coef * ry * x1p / rx;
    let cx = cos * cxp - sin * cyp + (x1 + x2) / 2.;
    let cy = sin * cxp + cos * cyp + (y1 + y2) / 2.;
    let angle = |ux: f32, uy: f32, vx: f32, vy: f32| {
        let dot = ux * vx + uy * vy;
        let len = (ux * ux + uy * uy).sqrt() * (vx * vx + vy * vy).sqrt();
        let a = (dot / len).clamp(-1., 1.).acos();
        if ux * vy - uy * vx < 0. { -a } else { a }
    };
    let theta = angle(1., 0., (x1p - cxp) / rx, (y1p - cyp) / ry);
    let mut delta = angle((x1p - cxp) / rx, (y1p - cyp) / ry, (-x1p - cxp) / rx, (-y1p - cyp) / ry);
    if !sweep && delta > 0. {
        delta -= std::f32::consts::TAU;
    } else if sweep && delta < 0. {
        delta += std::f32::consts::TAU;
    }
    let segments = (delta.abs() / std::f32::consts::FRAC_PI_2).ceil().max(1.) as usize;
    let step = delta / segments as f32;
    let k = 4. / 3. * (step / 4.).tan();
    let point = |t: f32| {
        let (s, c) = t.sin_cos();
        (cx + rx * c * cos - ry * s * sin, cy + rx * c * sin + ry * s * cos)
    };
    let deriv = |t: f32| {
        let (s, c) = t.sin_cos();
        (-rx * s * cos - ry * c * sin, -rx * s * sin + ry * c * cos)
    };
    let mut t = theta;
    for _ in 0..segments {
        let (p0, d0) = (point(t), deriv(t));
        let t1 = t + step;
        let (p1, d1) = (point(t1), deriv(t1));
        steps.push(Step::Cubic {
            c1x: p0.0 + k * d0.0,
            c1y: p0.1 + k * d0.1,
            c2x: p1.0 - k * d1.0,
            c2y: p1.1 - k * d1.1,
            x: p1.0,
            y: p1.1,
        });
        t = t1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_commands_figures_use_parse() {
        assert_eq!(parse("M10,20L30,40"), vec![Step::Move(10., 20.), Step::Line(30., 40.)]);
        assert_eq!(
            parse("M0 0 l10 0 v5 h-10 z"),
            vec![Step::Move(0., 0.), Step::Line(10., 0.), Step::Line(10., 5.), Step::Line(0., 5.), Step::Close]
        );
        assert_eq!(parse("M1,2 Q3,4 5,6"), vec![Step::Move(1., 2.), Step::Quad { cx: 3., cy: 4., x: 5., y: 6. }]);
        assert_eq!(parse("M0,0 L1e1,-2.5"), vec![Step::Move(0., 0.), Step::Line(10., -2.5)]);
        // Implicit line-tos after a move, and an arc ends where it says.
        assert_eq!(parse("M0 0 5 5 10 0").len(), 3);
        let arc = parse("M0,0 A10,10 0 0 1 20,0");
        assert!(matches!(arc.last(), Some(Step::Cubic { x, y, .. }) if (x - 20.).abs() < 1e-3 && y.abs() < 1e-3), "{arc:?}");
    }
}
