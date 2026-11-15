//! Element-wise and per-row operations on time-major activations
//! (`[t][c]`, row-major), and the fast functions they need.

/// LayerNorm over each row of `x` (`c` columns), in place.
pub fn layer_norm(x: &mut [f32], c: usize, g: &[f32], b: &[f32], eps: f32) {
    #[cfg(all(target_arch = "aarch64", not(tts_portable)))]
    if c % 16 == 0 {
        for row in x.chunks_exact_mut(c) {
            neon::layer_norm_row(row, g, b, eps);
        }
        return;
    }
    for row in x.chunks_exact_mut(c) {
        let mean = row.iter().sum::<f32>() / c as f32;
        let var = row.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / c as f32;
        let inv = 1. / (var + eps).sqrt();
        for ((v, g), b) in row.iter_mut().zip(g).zip(b) {
            *v = (*v - mean) * inv * g + b;
        }
    }
}

/// erf without branches, for vectors: x·P(x²)/Q(x²) on [−4, 4] (Eigen's
/// `generic_fast_erf_float`), |error| < 4e-7 in f32. Outside, |erf| rounds to 1.
#[inline(always)]
pub fn erf_fast(x: f32) -> f32 {
    let x = x.clamp(-4., 4.);
    let z = x * x;
    let mut p = -2.72614225801306e-10f32;
    for c in [
        2.77068142495902e-08,
        -2.10102402082508e-06,
        -5.69250639462346e-05,
        -7.34990630326855e-04,
        -2.95459980854025e-03,
        -1.60960333262415e-02,
    ] {
        p = p.mul_add(z, c);
    }
    let mut q = -1.45660718464996e-05f32;
    for c in [-2.13374055278905e-04, -1.68282697438203e-03, -7.37332916720468e-03, -1.42647390514189e-02] {
        q = q.mul_add(z, c);
    }
    x * p / q
}

/// GELU (the exact, erf form) in place.
pub fn gelu(x: &mut [f32]) {
    #[cfg(all(target_arch = "aarch64", not(tts_portable)))]
    let x = {
        let whole = x.len() / 4 * 4;
        let (head, tail) = x.split_at_mut(whole);
        neon::gelu(head);
        tail
    };
    for v in x.iter_mut() {
        *v = 0.5 * *v * (1. + erf_fast(*v * std::f32::consts::FRAC_1_SQRT_2));
    }
}

pub fn leaky(x: &mut [f32]) {
    for v in x.iter_mut() {
        if *v < 0. {
            *v *= 0.2;
        }
    }
}

/// Depthwise convolution over time: `y[t][c] = b[c] + Σ_j w[j][c] x[t + j·dil − pad][c]`,
/// zero outside `x`; `w` is `[k][c]`.
pub fn depthwise(x: &[f32], t: usize, c: usize, w: &[f32], k: usize, b: &[f32], dil: usize) -> Vec<f32> {
    let pad = dil * (k - 1) / 2;
    let mut y = vec![0f32; t * c];
    for (ti, row) in y.chunks_exact_mut(c).enumerate() {
        row.copy_from_slice(b);
        for j in 0..k {
            let src = ti as isize + (j * dil) as isize - pad as isize;
            if src < 0 || src >= t as isize {
                continue;
            }
            let xr = &x[src as usize * c..src as usize * c + c];
            let wr = &w[j * c..j * c + c];
            for ((y, x), w) in row.iter_mut().zip(xr).zip(wr) {
                *y += x * w;
            }
        }
    }
    y
}

/// Depthwise transposed convolution, kernel 3, stride 2, padding 1, output
/// padding 1: `[t][c]` to `[2t][c]`. `w` is `[3][c]`.
pub fn upsample_depthwise(x: &[f32], t: usize, c: usize, w: &[f32], b: &[f32]) -> Vec<f32> {
    let mut y = vec![0f32; 2 * t * c];
    for i in 0..t {
        let xr = &x[i * c..i * c + c];
        // Output 2i gets tap 1 of x[i]; 2i+1 gets tap 2 of x[i] and tap 0 of x[i+1].
        let even = &mut y[2 * i * c..2 * i * c + c];
        for ch in 0..c {
            even[ch] = b[ch] + xr[ch] * w[c + ch];
        }
        let odd = &mut y[(2 * i + 1) * c..(2 * i + 1) * c + c];
        for ch in 0..c {
            odd[ch] = b[ch] + xr[ch] * w[2 * c + ch];
        }
        if i + 1 < t {
            let next = &x[(i + 1) * c..(i + 1) * c + c];
            for ch in 0..c {
                odd[ch] += next[ch] * w[ch];
            }
        }
    }
    y
}

/// Each row twice: `[t][c]` to `[2t][c]` (nearest-neighbour upsampling).
pub fn repeat_rows(x: &[f32], c: usize) -> Vec<f32> {
    let mut y = Vec::with_capacity(x.len() * 2);
    for row in x.chunks_exact(c) {
        y.extend_from_slice(row);
        y.extend_from_slice(row);
    }
    y
}

/// `x` with `pad` zero rows before and after (for convolutions).
pub fn pad_rows(x: &[f32], c: usize, pad: usize) -> Vec<f32> {
    let mut y = vec![0f32; x.len() + 2 * pad * c];
    y[pad * c..pad * c + x.len()].copy_from_slice(x);
    y
}

/// sin and cos, |error| < 3e-7 for |x| < 1e4, without branches (so loops
/// over them vectorize): reduction by π/2 in three parts, minimax
/// polynomials on [−π/4, π/4], quadrant swaps and signs by selects.
#[inline(always)]
pub fn sin_cos(x: f32) -> (f32, f32) {
    let q = (x * std::f32::consts::FRAC_2_PI).round();
    let r = ((x - q * 1.5703125) - q * 4.837512969970703e-4) - q * 7.549789954891882e-8;
    let z = r * r;
    let s = r + r * z * (-1.6666654611e-1 + z * (8.3321608736e-3 + z * -1.9515295891e-4));
    let c = 1. - 0.5 * z + z * z * (4.166664568298827e-2 + z * (-1.388731625493765e-3 + z * 2.443315711809948e-5));
    let qi = q as i32;
    let swap = qi & 1 != 0;
    let (s0, c0) = if swap { (c, s) } else { (s, c) };
    let sn = if qi & 2 != 0 { -s0 } else { s0 };
    let cn = if (qi + 1) & 2 != 0 { -c0 } else { c0 };
    (sn, cn)
}

#[inline(always)]
pub fn sin(x: f32) -> f32 {
    sin_cos(x).0
}

/// e^x, relative error < 2e-7 for x in [−87, 88] (clamped outside):
/// 2^n · e^r with r in [−ln2/2, ln2/2], degree-6 polynomial.
#[inline(always)]
pub fn exp(x: f32) -> f32 {
    let x = x.clamp(-87., 88.);
    let n = (x * std::f32::consts::LOG2_E).round();
    let r = (x - n * 0.693145751953125) - n * 1.428606765330187e-6;
    let p = 1. + r * (1. + r * (0.5 + r * (0.16666666 + r * (0.041666627 + r * (0.008333931 + r * 0.0013904256)))));
    p * f32::from_bits(((n as i32 + 127) as u32) << 23)
}

/// NEON versions of the per-element kernels (four lanes, fused
/// multiply-adds), the same arithmetic as the portable code.
#[cfg(all(target_arch = "aarch64", not(tts_portable)))]
mod neon {
    use std::arch::aarch64::*;

    /// `x.len()` is a multiple of 4. Four vectors per step, so the
    /// polynomial chains overlap; the division is a reciprocal estimate
    /// refined twice by Newton's method (relative error < 1e-7).
    pub fn gelu(x: &mut [f32]) {
        const P: [f32; 7] = [
            -2.72614225801306e-10,
            2.77068142495902e-08,
            -2.10102402082508e-06,
            -5.69250639462346e-05,
            -7.34990630326855e-04,
            -2.95459980854025e-03,
            -1.60960333262415e-02,
        ];
        const Q: [f32; 5] =
            [-1.45660718464996e-05, -2.13374055278905e-04, -1.68282697438203e-03, -7.37332916720468e-03, -1.42647390514189e-02];
        #[inline(always)]
        unsafe fn one(v: float32x4_t) -> float32x4_t {
            unsafe {
                let t = vminq_f32(vmaxq_f32(vmulq_n_f32(v, std::f32::consts::FRAC_1_SQRT_2), vdupq_n_f32(-4.)), vdupq_n_f32(4.));
                let z = vmulq_f32(t, t);
                let mut p = vdupq_n_f32(P[0]);
                for &c in &P[1..] {
                    p = vfmaq_f32(vdupq_n_f32(c), p, z);
                }
                let mut q = vdupq_n_f32(Q[0]);
                for &c in &Q[1..] {
                    q = vfmaq_f32(vdupq_n_f32(c), q, z);
                }
                let mut r = vrecpeq_f32(q);
                r = vmulq_f32(r, vrecpsq_f32(q, r));
                r = vmulq_f32(r, vrecpsq_f32(q, r));
                let erf = vmulq_f32(vmulq_f32(t, p), r);
                vmulq_f32(vmulq_n_f32(v, 0.5), vaddq_f32(vdupq_n_f32(1.), erf))
            }
        }
        // SAFETY: every access is a whole 4-lane chunk within `x`.
        unsafe {
            let mut chunks = x.chunks_exact_mut(16);
            for c in &mut chunks {
                let p = c.as_mut_ptr();
                let (a, b, d, e) = (vld1q_f32(p), vld1q_f32(p.add(4)), vld1q_f32(p.add(8)), vld1q_f32(p.add(12)));
                let (a, b, d, e) = (one(a), one(b), one(d), one(e));
                vst1q_f32(p, a);
                vst1q_f32(p.add(4), b);
                vst1q_f32(p.add(8), d);
                vst1q_f32(p.add(12), e);
            }
            for c in chunks.into_remainder().chunks_exact_mut(4) {
                vst1q_f32(c.as_mut_ptr(), one(vld1q_f32(c.as_ptr())));
            }
        }
    }

    /// One row; `row.len()` is a multiple of 16 and `g`, `b` as long.
    pub fn layer_norm_row(row: &mut [f32], g: &[f32], b: &[f32], eps: f32) {
        let c = row.len();
        assert!(c % 16 == 0 && g.len() >= c && b.len() >= c);
        // SAFETY: indices stay below `c`, a multiple of 16 (asserted).
        unsafe {
            let p = row.as_mut_ptr();
            let mut acc = [vdupq_n_f32(0.); 4];
            for i in (0..c).step_by(16) {
                for (j, a) in acc.iter_mut().enumerate() {
                    *a = vaddq_f32(*a, vld1q_f32(p.add(i + 4 * j)));
                }
            }
            let mean = vaddvq_f32(vaddq_f32(vaddq_f32(acc[0], acc[1]), vaddq_f32(acc[2], acc[3]))) / c as f32;
            let m = vdupq_n_f32(mean);
            let mut acc = [vdupq_n_f32(0.); 4];
            for i in (0..c).step_by(16) {
                for (j, a) in acc.iter_mut().enumerate() {
                    let d = vsubq_f32(vld1q_f32(p.add(i + 4 * j)), m);
                    *a = vfmaq_f32(*a, d, d);
                }
            }
            let var = vaddvq_f32(vaddq_f32(vaddq_f32(acc[0], acc[1]), vaddq_f32(acc[2], acc[3]))) / c as f32;
            let inv = vdupq_n_f32(1. / (var + eps).sqrt());
            for i in (0..c).step_by(4) {
                let d = vmulq_f32(vsubq_f32(vld1q_f32(p.add(i)), m), inv);
                vst1q_f32(p.add(i), vfmaq_f32(vld1q_f32(b.as_ptr().add(i)), d, vld1q_f32(g.as_ptr().add(i))));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erf_is_accurate() {
        let mut worst = 0f64;
        for i in -6000..6000 {
            let x = i as f64 / 1000.;
            let want = libm_erf(x);
            worst = worst.max((erf_fast(x as f32) as f64 - want).abs());
        }
        assert!(worst < 4e-7, "{worst}");
    }

    /// erf by its series and continued fraction, in f64, for the test.
    fn libm_erf(x: f64) -> f64 {
        if x.abs() < 3. {
            let mut sum = x;
            let mut term = x;
            for n in 1..200 {
                term *= -x * x / n as f64;
                sum += term / (2 * n + 1) as f64;
            }
            sum * 2. / std::f64::consts::PI.sqrt()
        } else {
            let a = x.abs();
            let mut f = 0.;
            for n in (1..60).rev() {
                f = n as f64 / 2. / (a + f);
            }
            let erfc = (-a * a).exp() / std::f64::consts::PI.sqrt() / (a + f);
            (1. - erfc) * x.signum()
        }
    }

    #[test]
    fn exp_is_accurate() {
        let mut worst = 0f64;
        for i in -8700..8800 {
            let x = i as f32 * 0.01;
            let want = (x as f64).exp();
            worst = worst.max(((exp(x) as f64 - want) / want).abs());
        }
        assert!(worst < 3e-7, "{worst}");
    }

    #[test]
    fn sin_cos_are_accurate() {
        let mut worst = 0f32;
        for i in -200000..200000 {
            let x = i as f32 * 0.0007;
            let (s, c) = sin_cos(x);
            worst = worst.max((s - (x as f64).sin() as f32).abs()).max((c - (x as f64).cos() as f32).abs());
        }
        assert!(worst < 3e-7, "{worst}");
    }
}
