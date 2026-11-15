//! Paradee v2g, layer by layer (the release ONNX graph, folded), on
//! time-major activations. See `mod.rs` for the overview.

use super::dsp::{self, BINS, EVEN, HOP, L4, LANES, Real300};
use super::gemm::{Backend, Packed};
use super::ops::{self, gelu, layer_norm, leaky};
use super::weights::Weights;
use super::{Error, Noise};

const RES: f32 = std::f32::consts::FRAC_1_SQRT_2;

struct Norm {
    g: Vec<f32>,
    b: Vec<f32>,
}

impl Norm {
    fn new(w: &Weights, p: &str) -> Norm {
        Norm { g: w.vec(&format!("{p}.g")), b: w.vec(&format!("{p}.b")) }
    }
    fn apply(&self, x: &mut [f32], eps: f32) {
        layer_norm(x, self.g.len(), &self.g, &self.b, eps);
    }
}

/// A dense convolution over time-major rows (kernel `k`, "same" padding).
struct Conv {
    k: usize,
    cin: usize,
    w: Packed,
}

impl Conv {
    fn new(w: &Weights, name: &str, bias: Option<&str>) -> Conv {
        let (cin, k, cout, data) = w.conv(name);
        let b = bias.map(|b| w.vec(b));
        Conv { k, cin, w: Packed::with(k * cin, cout, &data, b.as_deref(), w.backend) }
    }
    fn cout(&self) -> usize {
        self.w.n
    }
    fn apply(&self, x: &[f32], t: usize) -> Vec<f32> {
        let mut y = vec![0f32; t * self.cout()];
        self.apply_into(x, t, &mut y, false);
        y
    }
    fn apply_into(&self, x: &[f32], t: usize, y: &mut [f32], accumulate: bool) {
        let pad = (self.k - 1) / 2;
        if pad == 0 {
            self.w.apply(x, self.cin, t, y, self.cout(), accumulate);
        } else {
            let xp = ops::pad_rows(x, self.cin, pad);
            self.w.apply(&xp, self.cin, t, y, self.cout(), accumulate);
        }
    }
}

struct Linear(Packed);

impl Linear {
    fn new(w: &Weights, name: &str, bias: Option<&str>) -> Linear {
        let (k, n, data) = w.linear(name);
        let b = bias.map(|b| w.vec(b));
        Linear(Packed::with(k, n, &data, b.as_deref(), w.backend))
    }
    fn apply(&self, x: &[f32], t: usize) -> Vec<f32> {
        let mut y = vec![0f32; t * self.0.n];
        self.0.apply(x, self.0.k, t, &mut y, self.0.n, false);
        y
    }
}

/// Depthwise conv, LayerNorm, pointwise up, GELU, pointwise down (× gamma),
/// residual.
struct Block {
    k: usize,
    c: usize,
    dw: Vec<f32>,
    dw_b: Vec<f32>,
    ln: Norm,
    pw1: Linear,
    pw2: Linear,
    gamma: Option<Vec<f32>>,
}

impl Block {
    fn new(w: &Weights, p: &str, gamma: bool) -> Block {
        let (c, k, dw) = w.depthwise(&format!("{p}.dw.w"));
        Block {
            k,
            c,
            dw,
            dw_b: w.vec(&format!("{p}.dw.b")),
            ln: Norm::new(w, &format!("{p}.ln")),
            pw1: Linear::new(w, &format!("{p}.pw1"), Some(&format!("{p}.pw1.b"))),
            pw2: Linear::new(w, &format!("{p}.pw2"), Some(&format!("{p}.pw2.b"))),
            gamma: gamma.then(|| w.vec(&format!("{p}.gamma"))),
        }
    }
    fn apply(&self, x: &mut [f32], t: usize, dil: usize) {
        let mut h = ops::depthwise(x, t, self.c, &self.dw, self.k, &self.dw_b, dil);
        self.ln.apply(&mut h, 1e-5);
        let mut u = self.pw1.apply(&h, t);
        gelu(&mut u);
        let d = self.pw2.apply(&u, t);
        match &self.gamma {
            Some(g) => {
                for (row, drow) in x.chunks_exact_mut(self.c).zip(d.chunks_exact(self.c)) {
                    for ((v, dv), g) in row.iter_mut().zip(drow).zip(g) {
                        *v += dv * g;
                    }
                }
            }
            None => {
                for (v, dv) in x.iter_mut().zip(&d) {
                    *v += dv;
                }
            }
        }
    }
}

/// The trunk's fixed per-channel norm, `x·a + c`, then LeakyReLU.
struct Affine {
    a: Vec<f32>,
    c: Vec<f32>,
}

impl Affine {
    fn new(w: &Weights, p: &str) -> Affine {
        Affine { a: w.vec(&format!("{p}.a")), c: w.vec(&format!("{p}.c")) }
    }
    fn apply_leaky(&self, x: &[f32]) -> Vec<f32> {
        let n = self.a.len();
        let mut y = x.to_vec();
        for row in y.chunks_exact_mut(n) {
            for ((v, a), c) in row.iter_mut().zip(&self.a).zip(&self.c) {
                let z = *v * a + c;
                *v = if z < 0. { 0.2 * z } else { z };
            }
        }
        y
    }
}

/// A trunk residual block: norm+leaky, conv k3, leaky, conv k3, plus a 1×1
/// shortcut of the block's input, scaled by 1/√2. `up` doubles the rate
/// with a depthwise transposed conv first (and a repeated shortcut).
struct ResBlock {
    norm: Affine,
    up: Option<(Vec<f32>, Vec<f32>)>,
    c1: Conv,
    c2: Conv,
    sc: Conv,
}

impl ResBlock {
    fn new(w: &Weights, p: &str, up: bool) -> ResBlock {
        ResBlock {
            norm: Affine::new(w, &format!("{p}.n1")),
            up: up.then(|| {
                let (_, _, dw) = w.depthwise(&format!("{p}.pool.w"));
                (dw, w.vec(&format!("{p}.pool.b")))
            }),
            c1: Conv::new(w, &format!("{p}.c1.w"), Some(&format!("{p}.c1.b"))),
            c2: Conv::new(w, &format!("{p}.c2.w"), Some(&format!("{p}.c2.b"))),
            sc: Conv::new(w, &format!("{p}.sc.w"), None),
        }
    }
    /// `x` is `[t][cin]`; returns `[t or 2t][cout]`.
    fn apply(&self, x: &[f32], t: usize) -> (Vec<f32>, usize) {
        let cin = self.c1.cin;
        let mut h = self.norm.apply_leaky(x);
        let mut tt = t;
        if let Some((w, b)) = &self.up {
            h = ops::upsample_depthwise(&h, t, cin, w, b);
            tt = 2 * t;
        }
        let mut y = self.c1.apply(&h, tt);
        leaky(&mut y);
        let mut y = self.c2.apply(&y, tt);
        let s = self.sc.apply(x, t);
        let s = if self.up.is_some() { ops::repeat_rows(&s, self.sc.cout()) } else { s };
        for (v, s) in y.iter_mut().zip(&s) {
            *v = (*v + s) * RES;
        }
        (y, tt)
    }
}

/// The F0/noise predictor's residual blocks (LayerNorm, LeakyReLU, conv).
struct F0Block {
    n1: Norm,
    up: Option<(Vec<f32>, Vec<f32>, Conv)>,
    c1: Conv,
    n2: Norm,
    c2: Conv,
}

impl F0Block {
    fn new(w: &Weights, p: &str, up: bool) -> F0Block {
        F0Block {
            n1: Norm::new(w, &format!("{p}.n1")),
            up: up.then(|| {
                let (_, _, dw) = w.depthwise(&format!("{p}.pool.w"));
                (dw, w.vec(&format!("{p}.pool.b")), Conv::new(w, &format!("{p}.sc.w"), None))
            }),
            c1: Conv::new(w, &format!("{p}.c1.w"), Some(&format!("{p}.c1.b"))),
            n2: Norm::new(w, &format!("{p}.n2")),
            c2: Conv::new(w, &format!("{p}.c2.w"), Some(&format!("{p}.c2.b"))),
        }
    }
    fn apply(&self, x: &[f32], t: usize) -> (Vec<f32>, usize) {
        let cin = self.c1.cin;
        let mut h = x.to_vec();
        self.n1.apply(&mut h, 1e-5);
        leaky(&mut h);
        let mut tt = t;
        if let Some((w, b, _)) = &self.up {
            h = ops::upsample_depthwise(&h, t, cin, w, b);
            tt = 2 * t;
        }
        let mut y = self.c1.apply(&h, tt);
        self.n2.apply(&mut y, 1e-5);
        leaky(&mut y);
        let mut y = self.c2.apply(&y, tt);
        let s = match &self.up {
            Some((_, _, sc)) => ops::repeat_rows(&sc.apply(x, t), sc.cout()),
            None => x.to_vec(),
        };
        for (v, s) in y.iter_mut().zip(&s) {
            *v = (*v + s) * RES;
        }
        (y, tt)
    }
}

/// Per bin of the 300-point transform (`k ≤ 150`; even bins come from the
/// graph's 76-bin set, odd from its 75-bin set): which two of the head's 80
/// bands it interpolates for the filter (`mt`) and the noise gain (`mn`),
/// its sign, angular frequency and noise scales.
struct BinTables {
    mt: [(usize, f32, f32); BINS],
    mn: [(usize, f32, f32); BINS],
    sgn: [f32; BINS],
    omega: [f32; BINS],
    scale_re: [f32; BINS],
    scale_im: [f32; BINS],
}

impl BinTables {
    fn new(w: &Weights) -> BinTables {
        let map = |p: &str| -> Vec<(usize, f32, f32)> {
            let i = &w.ints[&format!("{p}.i")];
            let (w0, w1) = (w.vec(&format!("{p}.w0")), w.vec(&format!("{p}.w1")));
            (0..i.len()).map(|r| (i[r] as usize, w0[r], w1[r])).collect()
        };
        let (mt0, mt1, mn0, mn1) = (map("h.Mt0"), map("h.Mt1"), map("h.Mn0"), map("h.Mn1"));
        let (sgn0, sgn1) = (w.vec("h.sgn0"), w.vec("h.sgn1"));
        let (om0, om1) = (w.vec("h.fr2pi0"), w.vec("h.fr2pi1"));
        let mut t = BinTables {
            mt: [(0, 0., 0.); BINS],
            mn: [(0, 0., 0.); BINS],
            sgn: [0.; BINS],
            omega: [0.; BINS],
            scale_re: [0.; BINS],
            scale_im: [0.; BINS],
        };
        let (s150, s300) = (150f32.sqrt(), 300f32.sqrt());
        for k in 0..BINS {
            let r = k / 2;
            if k % 2 == 0 {
                t.mt[k] = mt0[r];
                t.mn[k] = mn0[r];
                t.sgn[k] = sgn0[r];
                t.omega[k] = om0[r];
                let edge = r == 0 || r == EVEN - 1;
                t.scale_re[k] = if edge { s300 } else { s150 };
                t.scale_im[k] = if edge { 0. } else { s150 };
            } else {
                t.mt[k] = mt1[r];
                t.mn[k] = mn1[r];
                t.sgn[k] = sgn1[r];
                t.omega[k] = om1[r];
                t.scale_re[k] = s150;
                t.scale_im[k] = s150;
            }
        }
        t
    }
}

#[inline]
fn band(bands: &[f32], (i, w0, w1): (usize, f32, f32)) -> f32 {
    let next = if i + 1 < bands.len() { bands[i + 1] } else { 0. };
    w0 * bands[i] + w1 * next
}

pub struct Model {
    // Text side.
    emb: Vec<f32>,
    pos: Vec<f32>,
    ln: Norm,
    inp: Linear,
    qkv: Linear,
    o: Linear,
    ln1: Norm,
    f1: Linear,
    f2: Linear,
    ln2: Norm,
    asr1: Linear,
    asr2: Linear,
    din: Linear,
    db: Vec<Block>,
    dnorm: Norm,
    ub: Block,
    durp: Linear,
    ctxin: Conv,
    cb: Vec<Block>,
    f0: Vec<F0Block>,
    f0p: (Vec<f32>, f32),
    np: (Vec<f32>, f32),
    f0c: (Vec<f32>, f32),
    nc: (Vec<f32>, f32),
    // Trunk.
    enc: ResBlock,
    asr_res: Conv,
    dec: Vec<ResBlock>,
    // Head.
    h_inp: Conv,
    norm0: Norm,
    hb: Vec<Block>,
    norm1: Norm,
    h_out: Linear,
    // DSP.
    bins: BinTables,
    real: Real300,
    window_g: [f32; HOP],
    window_i: [f32; HOP],
    noise_table: Vec<f32>,
    backend: Backend,
    pub max_ids: usize,
}

/// One sentence's text side: what the trunk and the DSP need.
pub struct TextOut {
    /// `[F][514]`: aligned ASR features, then the downsampled F0 and noise.
    pub trunk_in: Vec<f32>,
    /// F0 (Hz) at twice the frame rate.
    pub f0: Vec<f32>,
    pub frames: usize,
    /// Frames per phoneme id (the duration predictor's), in order.
    pub durations: Vec<usize>,
}

impl Model {
    pub fn new(pdn: &[u8], backend: Backend) -> Result<Model, Error> {
        let mut w = Weights::parse(pdn)?;
        w.backend = backend;
        let scalar = |name: &str| w.vec(name)[0];
        let max_ids = w.config["text"]["max_pos"].as_u64().unwrap_or(512) as usize;
        Ok(Model {
            emb: w.vec("t.emb"),
            pos: w.vec("t.pos"),
            ln: Norm::new(&w, "t.ln"),
            inp: Linear::new(&w, "t.inp", Some("t.inp.b")),
            qkv: Linear::new(&w, "t.qkv", Some("t.qkv.b")),
            o: Linear::new(&w, "t.o", Some("t.o.b")),
            ln1: Norm::new(&w, "t.ln1"),
            f1: Linear::new(&w, "t.f1", Some("t.f1.b")),
            f2: Linear::new(&w, "t.f2", Some("t.f2.b")),
            ln2: Norm::new(&w, "t.ln2"),
            asr1: Linear::new(&w, "t.asr1", Some("t.asr1.b")),
            asr2: Linear::new(&w, "t.asr2", Some("t.asr2.b")),
            din: Linear::new(&w, "t.din", Some("t.din.b")),
            db: (0..3).map(|i| Block::new(&w, &format!("t.db{i}"), false)).collect(),
            dnorm: Norm::new(&w, "t.dnorm"),
            ub: Block::new(&w, "t.ub0", false),
            durp: Linear::new(&w, "t.durp", Some("t.durp.b")),
            ctxin: Conv::new(&w, "t.ctxin.w", Some("t.ctxin.b")),
            cb: (0..4).map(|i| Block::new(&w, &format!("t.cb{i}"), false)).collect(),
            f0: vec![F0Block::new(&w, "t.f0", false), F0Block::new(&w, "t.f1", true), F0Block::new(&w, "t.f2", false)],
            f0p: (w.vec("t.F0p.w"), scalar("t.F0p.b")),
            np: (w.vec("t.Np.w"), scalar("t.Np.b")),
            f0c: (w.vec("d.F0c.w"), scalar("d.F0c.b")),
            nc: (w.vec("d.Nc.w"), scalar("d.Nc.b")),
            enc: ResBlock::new(&w, "d.enc", false),
            asr_res: Conv::new(&w, "d.asr_res.w", Some("d.asr_res.b")),
            dec: (0..4).map(|i| ResBlock::new(&w, &format!("d.dec{i}"), i == 3)).collect(),
            h_inp: Conv::new(&w, "h.inp.w", Some("h.inp.b")),
            norm0: Norm::new(&w, "h.norm0"),
            hb: (0..4).map(|i| Block::new(&w, &format!("h.b{i}"), true)).collect(),
            norm1: Norm::new(&w, "h.norm1"),
            h_out: Linear::new(&w, "h.out", Some("h.out.b")),
            bins: BinTables::new(&w),
            real: Real300::new(),
            window_g: std::array::from_fn(|n| w.get("dsp.w300.0").data[n]),
            window_i: std::array::from_fn(|n| w.get("dsp.w300.1").data[n]),
            noise_table: super::noise_table(),
            backend,
            max_ids,
        })
    }

    /// Phoneme ids to the trunk's input, the F0 curve and the frame count.
    pub fn text(&self, ids: &[i32], speed: f32) -> TextOut {
        let t = ids.len();
        let mut x = vec![0f32; t * 128];
        for (i, &id) in ids.iter().enumerate() {
            let id = (id.max(0) as usize).min(177);
            for c in 0..128 {
                x[i * 128 + c] = self.emb[id * 128 + c] + self.pos[i * 128 + c];
            }
        }
        self.ln.apply(&mut x, 1e-12);
        let mut h = self.inp.apply(&x, t);
        for _ in 0..3 {
            let qkv = self.qkv.apply(&h, t);
            let mut att = vec![0f32; t * 192];
            let mut scores = vec![0f32; t * t];
            let mut kt = vec![0f32; 48 * t];
            let mut v = vec![0f32; t * 48];
            for head in 0..4 {
                // Kᵀ and V of this head, then softmax(Q Kᵀ / √48) V.
                for j in 0..t {
                    for d in 0..48 {
                        kt[d * t + j] = qkv[j * 576 + 192 + head * 48 + d] * 0.14433756;
                        v[j * 48 + d] = qkv[j * 576 + 384 + head * 48 + d];
                    }
                }
                Packed::with(48, t, &kt, None, self.backend).apply(&qkv[head * 48..], 576, t, &mut scores, t, false);
                for row in scores.chunks_exact_mut(t) {
                    let max = row.iter().copied().fold(f32::MIN, f32::max);
                    let mut sum = 0.;
                    for s in row.iter_mut() {
                        *s = ops::exp(*s - max);
                        sum += *s;
                    }
                    let inv = 1. / sum;
                    for s in row.iter_mut() {
                        *s *= inv;
                    }
                }
                Packed::with(t, 48, &v, None, self.backend).apply(&scores, t, t, &mut att[head * 48..], 192, false);
            }
            let a = self.o.apply(&att, t);
            for (v, a) in h.iter_mut().zip(&a) {
                *v += a;
            }
            self.ln1.apply(&mut h, 1e-12);
            let mut f = self.f1.apply(&h, t);
            gelu(&mut f);
            let f = self.f2.apply(&f, t);
            for (v, f) in h.iter_mut().zip(&f) {
                *v += f;
            }
            self.ln2.apply(&mut h, 1e-12);
        }
        // ASR features (per token) and the duration predictor.
        let mut asr = self.asr1.apply(&h, t);
        gelu(&mut asr);
        let asr = self.asr2.apply(&asr, t);
        let mut d = self.din.apply(&h, t);
        for (i, b) in self.db.iter().enumerate() {
            b.apply(&mut d, t, 1 << i);
        }
        self.dnorm.apply(&mut d, 1e-5);
        let pa = d.clone();
        self.ub.apply(&mut d, t, 1);
        let logits = self.durp.apply(&d, t);
        let dur: Vec<usize> = logits
            .chunks_exact(50)
            .map(|row| {
                let s: f32 = row.iter().map(|v| 1. / (1. + (-v).exp())).sum();
                ((s / speed + 0.5).floor().max(1.)) as usize
            })
            .collect();
        let frames: usize = dur.iter().sum();
        // Alignment: each frame's token, position within it, and the mean.
        let mut tok = Vec::with_capacity(frames);
        let mut q2 = Vec::with_capacity(frames * 3);
        for (i, &n) in dur.iter().enumerate() {
            for j in 0..n {
                tok.push(i);
                q2.extend([(j as f32 + 0.5) / n as f32, n as f32 / 10., 1. / n as f32]);
            }
        }
        let mut mean = vec![0f32; 128];
        for row in pa.chunks_exact(128) {
            for (m, v) in mean.iter_mut().zip(row) {
                *m += v;
            }
        }
        for m in mean.iter_mut() {
            *m /= t as f32;
        }
        let mut qn = vec![0f32; frames * 259];
        for f in 0..frames {
            let row = &mut qn[f * 259..f * 259 + 259];
            row[..128].copy_from_slice(&pa[tok[f] * 128..tok[f] * 128 + 128]);
            row[128..131].copy_from_slice(&q2[f * 3..f * 3 + 3]);
            row[131..].copy_from_slice(&mean);
        }
        let mut c = self.ctxin.apply(&qn, frames);
        for (i, b) in self.cb.iter().enumerate() {
            b.apply(&mut c, frames, 1 << i);
        }
        // F0 and noise curves at twice the frame rate.
        let (mut y, mut tt) = (c, frames);
        for b in &self.f0 {
            (y, tt) = b.apply(&y, tt);
        }
        let proj = |(w, b): &(Vec<f32>, f32)| -> Vec<f32> {
            y.chunks_exact(48).map(|row| row.iter().zip(w).map(|(a, b)| a * b).sum::<f32>() + b).collect()
        };
        let f0: Vec<f32> = proj(&self.f0p).iter().map(|v| v * 100.).collect();
        let nn = proj(&self.np);
        let f0d = down(&f0, &self.f0c, frames);
        let nd = down(&nn, &self.nc, frames);
        let mut trunk_in = vec![0f32; frames * 514];
        for f in 0..frames {
            let row = &mut trunk_in[f * 514..f * 514 + 514];
            row[..512].copy_from_slice(&asr[tok[f] * 512..tok[f] * 512 + 512]);
            row[512] = f0d[f];
            row[513] = nd[f];
        }
        TextOut { trunk_in, f0, frames, durations: dur }
    }

    /// `text` with its F0 curve replaced (Hz, at twice the frame rate, as
    /// `text.f0`): the trunk's input follows it, so the voice sings it.
    pub fn retune(&self, text: &mut TextOut, f0: Vec<f32>) {
        let mut f0 = f0;
        f0.resize(2 * text.frames, f0.last().copied().unwrap_or(0.));
        let f0d = down(&f0, &self.f0c, text.frames);
        for (f, v) in f0d.into_iter().enumerate() {
            text.trunk_in[f * 514 + 512] = v;
        }
        text.f0 = f0;
    }

    /// The decoder trunk: `[F][514]` to `[2F][64]`.
    pub fn trunk(&self, text: &TextOut) -> Vec<f32> {
        let f = text.frames;
        let s5 = &text.trunk_in;
        let (mut x, _) = self.enc.apply(s5, f);
        // The ASR residual, 512 → 64, and the F0/noise columns.
        let asr: Vec<f32> = s5.chunks_exact(514).flat_map(|r| r[..512].iter().copied()).collect();
        let res = self.asr_res.apply(&asr, f);
        let mut tt = f;
        for b in &self.dec {
            let mut sf = vec![0f32; f * 194];
            for i in 0..f {
                let row = &mut sf[i * 194..i * 194 + 194];
                row[..128].copy_from_slice(&x[i * 128..i * 128 + 128]);
                row[128..192].copy_from_slice(&res[i * 64..i * 64 + 64]);
                row[192] = s5[i * 514 + 512];
                row[193] = s5[i * 514 + 513];
            }
            (x, tt) = b.apply(&sf, f);
        }
        debug_assert_eq!(tt, 2 * f);
        x
    }

    /// The vocoder head: `[2F][64]` to `[2F][642]`.
    pub fn head(&self, x: &[f32], t: usize) -> Vec<f32> {
        let mut h = self.h_inp.apply(x, t);
        self.norm0.apply(&mut h, 1e-5);
        for b in &self.hb {
            b.apply(&mut h, t, 1);
        }
        self.norm1.apply(&mut h, 1e-5);
        self.h_out.apply(&h, t)
    }

    /// The head's rows and F0 to the waveform (`300` samples per row).
    pub fn dsp(&self, rows: &[f32], f0: &[f32], noise: &mut Noise) -> Vec<f32> {
        let t2 = f0.len();
        let frames = 2 * t2 + 1; // STFT frames at hop 150
        let n = t2 * 300;
        // Source, reflect-padded by one hop each side.
        let src = dsp::harmonic_source(f0);

        let mut padded = vec![0f32; n + 2 * HOP];
        for i in 0..HOP {
            padded[i] = src[HOP - i];
            padded[HOP + n + i] = src[n - 2 - i];
        }
        padded[HOP..HOP + n].copy_from_slice(&src);
        let noise = noise.fill(frames, &self.noise_table);
        let (g, wi) = (&self.window_g, &self.window_i);
        let t = &self.bins;
        let mut out = vec![0f32; HOP * (frames + 1)];
        // Four frames at a time, one per lane (the last batch repeats its
        // last frame in unused lanes, which are not written out).
        let mut x = [[0f32; LANES]; 2 * HOP];
        let (mut xr, mut xi) = ([[0f32; LANES]; BINS], [[0f32; LANES]; BINS]);
        let (mut re, mut im, mut log_mag, mut log_gain) =
            ([[0f32; LANES]; BINS], [[0f32; LANES]; BINS], [[0f32; LANES]; BINS], [[0f32; LANES]; BINS]);
        let (mut nr, mut ni) = ([[0f32; LANES]; BINS], [[0f32; LANES]; BINS]);
        let (mut nr1, mut ni1) = ([0f32; BINS], [0f32; BINS]);
        for first in (0..frames).step_by(LANES) {
            let lane_frame = |l: usize| (first + l).min(frames - 1);
            let mut tau: L4 = [0.; LANES];
            for l in 0..LANES {
                let fr = lane_frame(l);
                let r = &rows[fr.min(2 * t2 - 1) * 321..][..321];
                let (amp, rre, rim, ng) = (&r[..80], &r[80..160], &r[160..240], &r[240..320]);
                tau[l] = (r[320].tanh() * 0.5) / f0[(fr / 2).min(t2 - 1)].max(60.);
                let block = &padded[fr * HOP..fr * HOP + 2 * HOP];
                for i in 0..HOP {
                    x[i][l] = block[i] * g[i];
                    x[HOP + i][l] = block[HOP + i] * wi[i];
                }
                for k in 0..BINS {
                    re[k][l] = band(rre, t.mt[k]);
                    im[k][l] = band(rim, t.mt[k]) * t.sgn[k];
                    log_mag[k][l] = band(amp, t.mt[k]);
                    log_gain[k][l] = band(ng, t.mn[k]);
                }
                noise.frame(fr, &mut nr1, &mut ni1);
                for k in 0..BINS {
                    nr[k][l] = nr1[k];
                    ni[k][l] = ni1[k];
                }
            }
            self.real.forward4(&x, &mut xr, &mut xi);
            dsp::filter4(&mut xr, &mut xi, &re, &im, &log_mag, &log_gain, &t.omega, tau, &nr, &ni, &t.scale_re, &t.scale_im);
            self.real.inverse4(&xr, &xi, &mut x);
            for l in 0..LANES {
                let fr = first + l;
                if fr >= frames {
                    break;
                }
                let (a, b) = out[fr * HOP..(fr + 2) * HOP].split_at_mut(HOP);
                for i in 0..HOP {
                    a[i] += x[i][l] * g[i];
                    b[i] += x[HOP + i][l] * wi[i];
                }
            }
        }
        // Window normalization (sin² + cos² of the overlapping halves).
        let mut wave = vec![0f32; n];
        for (s, w) in wave.iter_mut().enumerate() {
            let k = s + HOP;
            let (blk, i) = (k / HOP, k % HOP);
            let mut norm = 0.;
            if blk < frames {
                norm += g[i] * g[i];
            }
            if blk >= 1 {
                norm += wi[i] * wi[i];
            }
            *w = out[k] / norm.max(1e-8);
        }
        wave
    }
}

/// A curve at twice the frame rate down to the frame rate (the model's
/// strided convolution of width 3).
fn down(x: &[f32], (w, b): &(Vec<f32>, f32), frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|f| {
            let at = |i: isize| if i >= 0 && (i as usize) < x.len() { x[i as usize] } else { 0. };
            let c = 2 * f as isize;
            b + w[0] * at(c - 1) + w[1] * at(c) + w[2] * at(c + 1)
        })
        .collect()
}
