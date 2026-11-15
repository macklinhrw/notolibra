//! The vocoder's signal processing: the head's rows become a harmonic
//! filter and a noise gain per frequency bin; a sine bank driven by F0 is
//! analysed by a 300-point STFT (hop 150, sine window), filtered, noise is
//! added, and one inverse STFT overlap-adds the waveform.
//!
//! The ONNX graph splits the 300-point transforms radix-2 into even bins
//! (76, the 150-point DFT of `a + b`) and odd bins (75, of
//! `(a − b)·e^{−iπn/150}`), as dense matrices. Here each frame is one real
//! 300-point FFT (a 150-point complex FFT and a split step) each way, which
//! gives the same bins: bin `k` of the 300-point transform is even bin
//! `k/2` or odd bin `(k−1)/2`.

use super::ops::{exp, sin, sin_cos};

pub const HOP: usize = 150;
const N: usize = 150;
pub const EVEN: usize = 76;
pub const ODD: usize = 75;
/// Bins of the 300-point real transform: 0..=150.
pub const BINS: usize = 151;

/// A 150-point complex FFT (Stockham, radices 5, 5, 3, 2), unscaled,
/// forward `e^{−i}` or inverse `e^{+i}`, on split real/imaginary arrays.
pub struct Fft {
    /// Per stage: (radix, stride `s` before it, twiddles `W_n^{qk}` as
    /// [q][k] for k < radix, where `n` is that stage's length).
    stages: Vec<(usize, usize, Vec<(f32, f32)>)>,
}

impl Fft {
    pub fn new() -> Fft {
        let mut stages = Vec::new();
        let (mut n, mut s) = (N, 1);
        for p in [5, 5, 3, 2] {
            let m = n / p;
            let mut tw = Vec::with_capacity(m * p);
            for q in 0..m {
                for k in 0..p {
                    let a = -2. * std::f64::consts::PI * (q * k) as f64 / n as f64;
                    tw.push((a.cos() as f32, a.sin() as f32));
                }
            }
            stages.push((p, s, tw));
            n = m;
            s *= p;
        }
        Fft { stages }
    }
}

impl Default for Fft {
    fn default() -> Self {
        Fft::new()
    }
}

/// Four frames at once, one per lane: `[f32; 4]` per point. The arithmetic
/// is written lane by lane in fixed loops of four, which compile to SIMD.
pub type L4 = [f32; 4];
pub const LANES: usize = 4;

impl Fft {
    /// In place, four transforms at once (one per lane), unscaled.
    pub fn run4(&self, re: &mut [L4; N], im: &mut [L4; N], inverse: bool) {
        let mut xr = *re;
        let mut xi = *im;
        let mut yr = [[0f32; 4]; N];
        let mut yi = [[0f32; 4]; N];
        let sign = if inverse { -1f32 } else { 1. };
        let mut n = N;
        for (p, s, tw) in &self.stages {
            let (p, s) = (*p, *s);
            let m = n / p;
            for q in 0..m {
                for t in 0..s {
                    let mut ar = [[0f32; 4]; 5];
                    let mut ai = [[0f32; 4]; 5];
                    for j in 0..p {
                        ar[j] = xr[t + s * (q + m * j)];
                        ai[j] = xi[t + s * (q + m * j)];
                    }
                    let (br, bi) = match p {
                        2 => butterfly4::<2>(&ar, &ai, sign),
                        3 => butterfly4::<3>(&ar, &ai, sign),
                        _ => butterfly4::<5>(&ar, &ai, sign),
                    };
                    for k in 0..p {
                        let (wr, wi) = tw[q * p + k];
                        let wi = wi * sign;
                        let o = t + s * (p * q + k);
                        for l in 0..4 {
                            yr[o][l] = br[k][l] * wr - bi[k][l] * wi;
                            yi[o][l] = br[k][l] * wi + bi[k][l] * wr;
                        }
                    }
                }
            }
            std::mem::swap(&mut xr, &mut yr);
            std::mem::swap(&mut xi, &mut yi);
            n = m;
        }
        *re = xr;
        *im = xi;
    }
}

/// [`butterfly`] lane by lane.
#[inline(always)]
fn butterfly4<const P: usize>(ar: &[L4; 5], ai: &[L4; 5], sign: f32) -> ([L4; 5], [L4; 5]) {
    let mut br = [[0f32; 4]; 5];
    let mut bi = [[0f32; 4]; 5];
    for l in 0..4 {
        let a: [f32; 5] = std::array::from_fn(|j| ar[j][l]);
        let b: [f32; 5] = std::array::from_fn(|j| ai[j][l]);
        let (r, i) = butterfly(P, &a, &b, sign);
        for k in 0..P {
            br[k][l] = r[k];
            bi[k][l] = i[k];
        }
    }
    (br, bi)
}

/// A radix-2, 3 or 5 DFT (`sign` 1 forward, −1 inverse).
#[inline(always)]
fn butterfly(p: usize, ar: &[f32; 5], ai: &[f32; 5], sign: f32) -> ([f32; 5], [f32; 5]) {
    let mut br = [0f32; 5];
    let mut bi = [0f32; 5];
    match p {
        2 => {
            br[0] = ar[0] + ar[1];
            bi[0] = ai[0] + ai[1];
            br[1] = ar[0] - ar[1];
            bi[1] = ai[0] - ai[1];
        }
        3 => {
            const S: f32 = 0.866_025_4; // sin 60°
            let (tr, ti) = (ar[1] + ar[2], ai[1] + ai[2]);
            let (ur, ui) = (ar[0] - 0.5 * tr, ai[0] - 0.5 * ti);
            let (vr, vi) = (S * sign * (ar[1] - ar[2]), S * sign * (ai[1] - ai[2]));
            br[0] = ar[0] + tr;
            bi[0] = ai[0] + ti;
            // y1 = u − i v, y2 = u + i v (forward).
            br[1] = ur + vi;
            bi[1] = ui - vr;
            br[2] = ur - vi;
            bi[2] = ui + vr;
        }
        _ => {
            const C1: f32 = 0.309_017; // cos 72°
            const C2: f32 = -0.809_017; // cos 144°
            const S1: f32 = 0.951_056_5; // sin 72°
            const S2: f32 = 0.587_785_25; // sin 144°
            let (t1r, t1i) = (ar[1] + ar[4], ai[1] + ai[4]);
            let (t2r, t2i) = (ar[2] + ar[3], ai[2] + ai[3]);
            let (t3r, t3i) = (ar[1] - ar[4], ai[1] - ai[4]);
            let (t4r, t4i) = (ar[2] - ar[3], ai[2] - ai[3]);
            br[0] = ar[0] + t1r + t2r;
            bi[0] = ai[0] + t1i + t2i;
            let (a1r, a1i) = (ar[0] + C1 * t1r + C2 * t2r, ai[0] + C1 * t1i + C2 * t2i);
            let (a2r, a2i) = (ar[0] + C2 * t1r + C1 * t2r, ai[0] + C2 * t1i + C1 * t2i);
            let (b1r, b1i) = (sign * (S1 * t3r + S2 * t4r), sign * (S1 * t3i + S2 * t4i));
            let (b2r, b2i) = (sign * (S2 * t3r - S1 * t4r), sign * (S2 * t3i - S1 * t4i));
            // y_k = a − i b for k = 1, 2; conjugate pairs for 4, 3.
            br[1] = a1r + b1i;
            bi[1] = a1i - b1r;
            br[4] = a1r - b1i;
            bi[4] = a1i + b1r;
            br[2] = a2r + b2i;
            bi[2] = a2i - b2r;
            br[3] = a2r - b2i;
            bi[3] = a2i + b2r;
        }
    }
    (br, bi)
}

/// Real 300-point transforms through the 150-point complex FFT.
pub struct Real300 {
    fft: Fft,
    /// e^{−2πik/300}, k ≤ 150.
    w: Vec<(f32, f32)>,
}

impl Real300 {
    pub fn new() -> Real300 {
        let w = (0..=N)
            .map(|k| {
                let a = -2. * std::f64::consts::PI * k as f64 / 300.;
                (a.cos() as f32, a.sin() as f32)
            })
            .collect();
        Real300 { fft: Fft::new(), w }
    }
}

impl Real300 {
    /// `X[k] = Σ_n x[n] e^{−2πikn/300}` for k ≤ 150, for four frames, one
    /// per lane: the 150-point FFT of the even and odd samples as one
    /// complex sequence, then the split.
    pub fn forward4(&self, x: &[L4; 2 * N], re: &mut [L4; BINS], im: &mut [L4; BINS]) {
        let mut zr = [[0f32; 4]; N];
        let mut zi = [[0f32; 4]; N];
        for n in 0..N {
            zr[n] = x[2 * n];
            zi[n] = x[2 * n + 1];
        }
        self.fft.run4(&mut zr, &mut zi, false);
        for k in 0..=N {
            let (wr, wi) = self.w[k];
            let (a, b) = (k % N, (N - k) % N);
            for l in 0..4 {
                let (ar, ai) = (zr[a][l], zi[a][l]);
                let (br, bi) = (zr[b][l], -zi[b][l]);
                let (er, ei) = (0.5 * (ar + br), 0.5 * (ai + bi));
                let (or, oi) = (0.5 * (ai - bi), -0.5 * (ar - br));
                re[k][l] = er + or * wr - oi * wi;
                im[k][l] = ei + or * wi + oi * wr;
            }
        }
    }

    /// `x[n] = (1/300) Σ_{k<300} X[k] e^{2πikn/300}` for a Hermitian
    /// spectrum given by `k ≤ 150` (the imaginary parts at 0 and 150 are
    /// ignored, as taking the real part does), for four frames.
    pub fn inverse4(&self, re: &[L4; BINS], im: &[L4; BINS], x: &mut [L4; 2 * N]) {
        let mut zr = [[0f32; 4]; N];
        let mut zi = [[0f32; 4]; N];
        for k in 0..N {
            let j = N - k;
            let (wr, wi) = (self.w[k].0, -self.w[k].1);
            for l in 0..4 {
                let (ar, ai) = (re[k][l], if k == 0 { 0. } else { im[k][l] });
                let (br, bi) = (re[j][l], if j == N { 0. } else { -im[j][l] });
                let (er, ei) = (ar + br, ai + bi);
                let (dr, di) = (ar - br, ai - bi);
                let (or, oi) = (dr * wr - di * wi, dr * wi + di * wr);
                zr[k][l] = er - oi;
                zi[k][l] = ei + or;
            }
        }
        self.fft.run4(&mut zr, &mut zi, true);
        let scale = 1. / 300.;
        for n in 0..N {
            for l in 0..4 {
                x[2 * n][l] = zr[n][l] * scale;
                x[2 * n + 1][l] = zi[n][l] * scale;
            }
        }
    }
}

impl Default for Real300 {
    fn default() -> Self {
        Real300::new()
    }
}

/// The harmonic excitation: `0.1 Σ_{k=1..K} sin(2πk·phase)`, closed form,
/// with K the harmonics below 11 kHz (none where F0 ≤ 10 Hz). `f0` is per
/// 300-sample frame; the phase is interpolated linearly within each frame.
pub fn harmonic_source(f0: &[f32]) -> Vec<f32> {
    let frames = f0.len();
    let n = frames * 300;
    let vo: Vec<f64> = f0.iter().map(|&f| f as f64 * 300. / 24000.).collect();
    // Phase (cycles) at the end of each frame, wrapped.
    let mut acc = 0f64;
    let frac: Vec<f32> = vo
        .iter()
        .map(|&v| {
            acc += v;
            (acc - acc.floor()) as f32
        })
        .collect();
    let next: Vec<f32> = (0..frames).map(|f| if f + 1 < frames { vo[f + 1] as f32 } else { 0. }).collect();
    let harmonics: Vec<f32> =
        f0.iter().map(|&f| if f > 10. { (1..=64).filter(|&k| f * (k as f32) < 11000.).count() as f32 } else { 0. }).collect();
    let mut out = vec![0f32; n];
    let mut theta = [0f32; 150];
    for (frame, block) in out.chunks_exact_mut(300).enumerate() {
        // The harmonic count goes by the sample's own frame, the phase by
        // the half-frame-offset one (as the graph has it): within each half
        // of the frame that one is fixed, so each half is a straight run.
        let k = harmonics[frame];
        for (half, block) in block.chunks_exact_mut(150).enumerate() {
            let base = frame * 300 + half * 150;
            let fl = if half == 0 { frame.saturating_sub(1) } else { frame };
            let fl = fl.min(frames - 1);
            let (start, step) = (frac[fl], next[fl]);
            for (j, th) in theta.iter_mut().enumerate() {
                let vc = ((base + j) as f32 + 0.5) / 300. - 0.5;
                let w = (vc - fl as f32).clamp(0., 1.);
                let phase = start + w * step;
                let wrapped = phase - (phase + 0.5).floor();
                *th = wrapped * std::f32::consts::PI;
            }
            for (o, &th) in block.iter_mut().zip(&theta) {
                let sd = sin(th);
                let sd = if sd == 0. { 1. } else { sd };
                *o = sin(k * th) * 0.1 * sin((k + 1.) * th) / sd;
            }
        }
    }
    out
}

/// Four frames' filter and noise (one per lane), applied to their spectra
/// (`k ≤ 150`): `X ← H·X + gain·noise·scale`, with
/// `H = mag·(re + i·im)/|re + i·im|·e^{iωτ}`; `tau` per lane, tables per bin.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn filter4(
    xr: &mut [L4; BINS],
    xi: &mut [L4; BINS],
    re: &[L4; BINS],
    im: &[L4; BINS],
    log_mag: &[L4; BINS],
    log_gain: &[L4; BINS],
    omega: &[f32; BINS],
    tau: L4,
    noise_re: &[L4; BINS],
    noise_im: &[L4; BINS],
    scale_re: &[f32; BINS],
    scale_im: &[f32; BINS],
) {
    for k in 0..BINS {
        for l in 0..4 {
            let (s, c) = sin_cos(omega[k] * tau[l]);
            let mag = exp(log_mag[k][l].min(6.));
            let (r, i) = (re[k][l], im[k][l]);
            let nrm = (r * r + i * i).sqrt().max(1e-4);
            let j = mag / nrm;
            let hr = j * (r * c - i * s);
            let hi = j * (r * s + i * c);
            let gain = exp(log_gain[k][l].min(6.));
            let (a, b) = (xr[k][l], xi[k][l]);
            xr[k][l] = hr * a - hi * b + gain * noise_re[k][l] * scale_re[k];
            xi[k][l] = hr * b + hi * a + gain * noise_im[k][l] * scale_im[k];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real300_matches_dft_and_round_trips() {
        let r = Real300::new();
        let x: [L4; 300] = std::array::from_fn(|n| std::array::from_fn(|l| ((n * 7 + l) % 13) as f32 - 6. + (n as f32 * 0.1).sin()));
        let (mut re, mut im) = ([[0f32; 4]; BINS], [[0f32; 4]; BINS]);
        r.forward4(&x, &mut re, &mut im);
        for l in 0..4 {
            for k in [0, 1, 2, 37, 75, 149, 150] {
                let (mut wr, mut wi) = (0f64, 0f64);
                for (n, v) in x.iter().enumerate() {
                    let a = -2. * std::f64::consts::PI * (k * n) as f64 / 300.;
                    wr += v[l] as f64 * a.cos();
                    wi += v[l] as f64 * a.sin();
                }
                assert!(
                    (re[k][l] as f64 - wr).abs() < 2e-3 && (im[k][l] as f64 - wi).abs() < 2e-3,
                    "{k}: {} {} vs {wr} {wi}",
                    re[k][l],
                    im[k][l]
                );
            }
        }
        let mut back = [[0f32; 4]; 300];
        r.inverse4(&re, &im, &mut back);
        for n in 0..300 {
            for l in 0..4 {
                assert!((back[n][l] - x[n][l]).abs() < 1e-4, "{n}: {} vs {}", back[n][l], x[n][l]);
            }
        }
    }
}
