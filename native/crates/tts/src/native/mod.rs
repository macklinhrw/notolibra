//! Our own engine for Paradee v2g: native Rust, no WebAssembly.
//!
//! The network is the release ONNX graph (`paradee_v2g.onnx`), folded: a
//! text encoder (3 shared-weight attention layers), duration and context
//! predictors, an F0/noise predictor at twice the frame rate, a decoder
//! trunk with fixed per-channel norms (4-bit weights), a ConvNeXt vocoder
//! head (4-bit) and a DSP stage: a closed-form harmonic sine bank, a
//! radix-2 300-point STFT, a per-bin filter with added noise, one inverse
//! STFT. Weights come from the bundle's `.pdn` file (`weights`). The
//! semantics were taken from the graph and checked against the pdn engine's
//! renders; `tests/native.rs` compares the two.
//!
//! - `weights`: the `.pdn` file. `gemm`: matrix products (NEON on aarch64).
//! - `ops`: per-row operations and fast functions. `dsp`: FFTs and the
//!   vocoder's signal path. `model`: the layers.

mod dsp;
mod gemm;
pub use gemm::Backend;
mod model;
mod ops;
mod weights;

use model::Model;
use std::fmt;

/// The model's sample rate.
pub const SAMPLE_RATE: u32 = 24_000;
/// The v2g voice (the bundle's `.pdn` weights).
pub const V2G: &[u8] = include_bytes!("../../assets/v2g.pdn");

#[derive(Debug)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// Where the noise comes from: Gaussian draws (speech), or pdn's parity
/// noise `d(k) = 1.3 sin(0.7311 k)` per noise tensor (comparisons).
pub enum Noise {
    Random(Xoshiro),
    Deterministic,
}

/// xoshiro128+ (as pdn's own generator).
pub struct Xoshiro([u32; 4]);

impl Xoshiro {
    pub fn new(seed: u64) -> Xoshiro {
        // SplitMix64 to spread the seed.
        let mut z = seed;
        let mut next = || {
            z = z.wrapping_add(0x9e3779b97f4a7c15);
            let mut x = z;
            x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
            x ^ (x >> 31)
        };
        let (a, b) = (next(), next());
        Xoshiro([a as u32, (a >> 32) as u32, b as u32, (b >> 32) as u32 | 1])
    }

    pub fn next(&mut self) -> u32 {
        let s = &mut self.0;
        let result = s[0].wrapping_add(s[3]);
        let t = s[1] << 9;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(11);
        result
    }
}

/// Rows of standard normal values the random noise is drawn from, as the
/// ONNX graph draws it (2048 rows of 64, a row at a time).
const TABLE_ROWS: usize = 2048;
const TABLE_ROW: usize = 64;

pub(crate) fn noise_table() -> Vec<f32> {
    let mut rng = Xoshiro::new(0x5eed_7ab1e);
    let mut out = Vec::with_capacity(TABLE_ROWS * TABLE_ROW);
    while out.len() < TABLE_ROWS * TABLE_ROW {
        // Box–Muller.
        let u1 = ((rng.next() >> 8) as f64 + 1.) / (1u64 << 24) as f64;
        let u2 = (rng.next() >> 8) as f64 / (1u64 << 24) as f64;
        let r = (-2. * u1.ln()).sqrt();
        let a = 2. * std::f64::consts::PI * u2;
        out.push((r * a.cos()) as f32);
        out.push((r * a.sin()) as f32);
    }
    out
}

/// One sentence's noise: `[2][bins][frames]` per half (even, odd bins).
pub(crate) struct NoiseFill {
    frames: usize,
    even: Vec<f32>,
    odd: Vec<f32>,
}

impl NoiseFill {
    /// Frame `f`'s noise per bin of the 300-point transform (even bins from
    /// the 76-bin tensor, odd from the 75-bin one).
    pub fn frame(&self, f: usize, re: &mut [f32; dsp::BINS], im: &mut [f32; dsp::BINS]) {
        let fr = self.frames;
        for k in 0..dsp::BINS {
            let r = k / 2;
            let (v, bins) = if k % 2 == 0 { (&self.even, dsp::EVEN) } else { (&self.odd, dsp::ODD) };
            re[k] = v[r * fr + f];
            im[k] = v[(bins + r) * fr + f];
        }
    }
}

impl Noise {
    fn fill(&mut self, frames: usize, table: &[f32]) -> NoiseFill {
        let (ne, no) = (2 * dsp::EVEN * frames, 2 * dsp::ODD * frames);
        match self {
            Noise::Deterministic => {
                let d = |n: usize| -> Vec<f32> { (1..=n).map(|k| (1.3 * (0.7311 * k as f64).sin()) as f32).collect() };
                NoiseFill { frames, even: d(ne), odd: d(no) }
            }
            Noise::Random(rng) => {
                let mut all = Vec::with_capacity(ne + no + TABLE_ROW);
                while all.len() < ne + no {
                    let row = (rng.next() as usize) % TABLE_ROWS;
                    all.extend_from_slice(&table[row * TABLE_ROW..(row + 1) * TABLE_ROW]);
                }
                let odd = all[ne..ne + no].to_vec();
                all.truncate(ne);
                NoiseFill { frames, even: all, odd }
            }
        }
    }
}

/// The engine: phoneme ids to 24 kHz audio.
pub struct Engine {
    model: Model,
    rng: Noise,
    pub max_ids: usize,
}

impl Engine {
    /// On Accelerate where there is one (macOS), else our NEON kernel.
    pub fn new(pdn: &[u8]) -> Result<Engine, Error> {
        Engine::with_backend(pdn, Backend::default_for_platform())
    }

    pub fn with_backend(pdn: &[u8], backend: Backend) -> Result<Engine, Error> {
        let model = Model::new(pdn, backend)?;
        let max_ids = model.max_ids;
        Ok(Engine { model, rng: Noise::Random(Xoshiro::new(1)), max_ids })
    }

    fn check(&self, ids: &[i32]) -> Result<(), Error> {
        if ids.len() > self.max_ids {
            return Err(Error(format!("at most {} phonemes per call", self.max_ids)));
        }
        if ids.len() < 2 {
            return Err(Error("too few phonemes".into()));
        }
        Ok(())
    }

    fn run(&mut self, ids: &[i32], speed: f32, deterministic: bool) -> Result<Vec<f32>, Error> {
        self.check(ids)?;
        let text = self.model.text(ids, speed);
        let trunk = self.model.trunk(&text);
        let rows = self.model.head(&trunk, 2 * text.frames);
        let mut det = Noise::Deterministic;
        let noise = if deterministic { &mut det } else { &mut self.rng };
        Ok(self.model.dsp(&rows, &text.f0, noise))
    }

    /// Each stage's output, for comparing with a reference (deterministic
    /// noise): F0, the trunk, the head's rows, the waveform.
    pub fn stages(&mut self, ids: &[i32]) -> Vec<(&'static str, Vec<f32>)> {
        let text = self.model.text(ids, 1.);
        let trunk = self.model.trunk(&text);
        let rows = self.model.head(&trunk, 2 * text.frames);
        let wave = self.model.dsp(&rows, &text.f0, &mut Noise::Deterministic);
        let src = dsp::harmonic_source(&text.f0);
        vec![("src", src), ("trunk_in", text.trunk_in.clone()), ("f0", text.f0.clone()), ("trunk", trunk), ("head", rows), ("wave", wave)]
    }

    /// Milliseconds in each stage: text side, trunk, head, DSP.
    pub fn timings(&mut self, ids: &[i32]) -> [f64; 4] {
        let t0 = std::time::Instant::now();
        let text = self.model.text(ids, 1.);
        let t1 = std::time::Instant::now();
        let trunk = self.model.trunk(&text);
        let t2 = std::time::Instant::now();
        let rows = self.model.head(&trunk, 2 * text.frames);
        let t3 = std::time::Instant::now();
        let _ = self.model.dsp(&rows, &text.f0, &mut self.rng);
        let t4 = std::time::Instant::now();
        let ms = |a: std::time::Instant, b: std::time::Instant| (b - a).as_secs_f64() * 1e3;
        [ms(t0, t1), ms(t1, t2), ms(t2, t3), ms(t3, t4)]
    }

    pub fn synth(&mut self, ids: &[i32], speed: f32) -> Result<Vec<f32>, Error> {
        self.run(ids, speed, false)
    }

    /// Speech with its pitch set by `tune`, which gets each phoneme id's
    /// frames (80 a second) and the predicted F0 (Hz, 160 a second) and
    /// returns the F0 to sing instead (Learn's pitch-accent reviews).
    pub fn synth_tuned(&mut self, ids: &[i32], speed: f32, tune: impl FnOnce(&[usize], &[f32]) -> Vec<f32>) -> Result<Vec<f32>, Error> {
        self.check(ids)?;
        let mut text = self.model.text(ids, speed);
        let f0 = tune(&text.durations, &text.f0);
        self.model.retune(&mut text, f0);
        let trunk = self.model.trunk(&text);
        let rows = self.model.head(&trunk, 2 * text.frames);
        Ok(self.model.dsp(&rows, &text.f0, &mut Noise::Deterministic))
    }

    /// With pdn's parity noise, to compare with its renders.
    pub fn synth_deterministic(&mut self, ids: &[i32], speed: f32) -> Result<Vec<f32>, Error> {
        self.run(ids, speed, true)
    }

    /// A sentence in pieces (`first` frames of 80 per second, then `chunk`).
    pub fn stream(
        &mut self,
        ids: &[i32],
        speed: f32,
        first: usize,
        chunk: usize,
        mut each: impl FnMut(Vec<f32>) -> bool,
    ) -> Result<(), Error> {
        let audio = self.synth(ids, speed)?;
        let mut at = 0;
        let mut size = first.max(1) * 300;
        while at < audio.len() {
            let end = (at + size).min(audio.len());
            if !each(audio[at..end].to_vec()) {
                break;
            }
            at = end;
            size = chunk.max(1) * 300;
        }
        Ok(())
    }
}

/// The v2g weights.
pub fn v2g() -> Result<Engine, Error> {
    Engine::new(V2G)
}
