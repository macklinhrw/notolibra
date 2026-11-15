//! Matrix products: `C[m×n] = A[m×k] · B[k×n] (+ bias)`, with B packed once
//! at load into panels of [`NR`] columns. On aarch64 a 6×16 NEON micro-kernel
//! (24 accumulators, fused multiply-adds by lane); elsewhere portable code.
//!
//! A's rows have a stride (`lda`) that may be shorter than `k`: a dense
//! convolution over time-major rows reads `k` = taps × channels values from
//! row `t`, which overlaps the next rows. That is im2col without a copy.
//!
//! On macOS the products can go to Accelerate's `cblas_sgemm` instead
//! (Apple's matrix coprocessor, about ten times the NEON kernel's rate on
//! these shapes), on the calling thread only ([`Backend`]).

pub const NR: usize = 16;
pub const MR: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// Our NEON kernel (portable code off aarch64).
    Neon,
    /// Accelerate's single-threaded `cblas_sgemm` (macOS).
    Accelerate,
}

impl Backend {
    pub fn default_for_platform() -> Backend {
        if cfg!(target_os = "macos") { Backend::Accelerate } else { Backend::Neon }
    }
}

/// B, laid out for its backend: NEON panels (panel `p` holds columns
/// `p*NR ..` as `k` rows of `NR` floats, zeros past `n`), or row-major
/// `[k][n]` for Accelerate.
pub struct Packed {
    pub k: usize,
    pub n: usize,
    data: Vec<f32>,
    pub bias: Vec<f32>,
    backend: Backend,
}

impl Packed {
    /// `w` is `[k][n]` row-major.
    pub fn with(k: usize, n: usize, w: &[f32], bias: Option<&[f32]>, backend: Backend) -> Packed {
        assert_eq!(w.len(), k * n);
        let backend = if cfg!(target_os = "macos") { backend } else { Backend::Neon };
        let bias = bias.map(<[f32]>::to_vec).unwrap_or_else(|| vec![0.; n]);
        if backend == Backend::Accelerate {
            return Packed { k, n, data: w.to_vec(), bias, backend };
        }
        let panels = n.div_ceil(NR);
        let mut data = vec![0f32; panels * k * NR];
        for p in 0..panels {
            for kk in 0..k {
                for j in 0..NR {
                    let col = p * NR + j;
                    if col < n {
                        data[(p * k + kk) * NR + j] = w[kk * n + col];
                    }
                }
            }
        }
        Packed { k, n, data, bias, backend }
    }

    fn panel(&self, p: usize) -> &[f32] {
        &self.data[p * self.k * NR..(p + 1) * self.k * NR]
    }

    /// `c[i*ldc + j] = (accumulate ? c : 0) + bias[j] + Σ a[i*lda + kk] b[kk][j]`
    /// for `i < m`, `j < n`.
    pub fn apply(&self, a: &[f32], lda: usize, m: usize, c: &mut [f32], ldc: usize, accumulate: bool) {
        if m == 0 {
            return;
        }
        assert!(a.len() >= (m - 1) * lda + self.k, "A too short");
        assert!(c.len() >= (m - 1) * ldc + self.n, "C too short");
        #[cfg(target_os = "macos")]
        if self.backend == Backend::Accelerate {
            self.accelerate(a, lda, m, c, ldc, accumulate);
            return;
        }
        let mut ap = vec![0f32; self.k * 8];
        let panels = self.n.div_ceil(NR);
        let mut i = 0;
        while i < m {
            let rows = (m - i).min(MR);
            // A block, k-major: ap[kk*8 + r] = a[(i+r)*lda + kk].
            for r in 0..MR {
                if r < rows {
                    let row = &a[(i + r) * lda..(i + r) * lda + self.k];
                    for (kk, v) in row.iter().enumerate() {
                        ap[kk * 8 + r] = *v;
                    }
                } else {
                    for kk in 0..self.k {
                        ap[kk * 8 + r] = 0.;
                    }
                }
            }
            for p in 0..panels {
                let col = p * NR;
                let cols = (self.n - col).min(NR);
                let mut tile = [0f32; MR * NR];
                kernel(self.k, &ap, self.panel(p), &mut tile);
                for r in 0..rows {
                    let out = &mut c[(i + r) * ldc + col..(i + r) * ldc + col + cols];
                    let bias = &self.bias[col..col + cols];
                    let t = &tile[r * NR..r * NR + cols];
                    if accumulate {
                        for j in 0..cols {
                            out[j] += t[j] + bias[j];
                        }
                    } else {
                        for j in 0..cols {
                            out[j] = t[j] + bias[j];
                        }
                    }
                }
            }
            i += MR;
        }
    }
}

#[cfg(target_os = "macos")]
impl Packed {
    /// C (bias first) then one `cblas_sgemm` per tap when A's rows overlap
    /// (a convolution: `lda` < `k`, `k` a multiple of `lda`), else one.
    fn accelerate(&self, a: &[f32], lda: usize, m: usize, c: &mut [f32], ldc: usize, accumulate: bool) {
        accelerate::single_threaded();
        for i in 0..m {
            let row = &mut c[i * ldc..i * ldc + self.n];
            if accumulate {
                for (v, b) in row.iter_mut().zip(&self.bias) {
                    *v += b;
                }
            } else {
                row.copy_from_slice(&self.bias);
            }
        }
        let (kk, taps) = if lda >= self.k { (self.k, 1) } else { (lda, self.k / lda) };
        debug_assert_eq!(kk * taps, self.k);
        for j in 0..taps {
            // SAFETY: A reads rows `i*lda + j*kk .. + kk` for i < m, within
            // `a` (asserted in `apply`); B is `[k][n]`; C rows `i*ldc .. + n`.
            unsafe {
                accelerate::cblas_sgemm(
                    101, // row-major
                    111, // no transpose
                    111,
                    m as i32,
                    self.n as i32,
                    kk as i32,
                    1.,
                    a.as_ptr().add(j * kk),
                    lda as i32,
                    self.data.as_ptr().add(j * kk * self.n),
                    self.n as i32,
                    1.,
                    c.as_mut_ptr(),
                    ldc as i32,
                );
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod accelerate {
    use std::ffi::{c_char, c_void};

    #[link(name = "Accelerate", kind = "framework")]
    unsafe extern "C" {
        pub fn cblas_sgemm(
            order: i32,
            ta: i32,
            tb: i32,
            m: i32,
            n: i32,
            k: i32,
            alpha: f32,
            a: *const f32,
            lda: i32,
            b: *const f32,
            ldb: i32,
            beta: f32,
            c: *mut f32,
            ldc: i32,
        );
    }

    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    thread_local! {
        static SINGLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// `BLASSetThreading(BLAS_THREADING_SINGLE_THREADED)` for this thread,
    /// once (macOS 15 and later; looked up so older systems still run).
    pub fn single_threaded() {
        SINGLE.with(|done| {
            if done.get() {
                return;
            }
            done.set(true);
            // SAFETY: RTLD_DEFAULT lookup of a C function taking an
            // unsigned enum and returning int; called only if present.
            unsafe {
                let f = dlsym(-2isize as *mut c_void, c"BLASSetThreading".as_ptr());
                if !f.is_null() {
                    let f: extern "C" fn(u32) -> i32 = std::mem::transmute(f);
                    f(1);
                }
            }
        });
    }
}

/// `tile[r][j] = Σ_kk ap[kk][r] · bp[kk][j]`.
#[cfg(all(target_arch = "aarch64", not(tts_portable)))]
fn kernel(k: usize, ap: &[f32], bp: &[f32], tile: &mut [f32; MR * NR]) {
    use std::arch::aarch64::*;
    assert!(ap.len() >= k * 8 && bp.len() >= k * NR);
    // SAFETY: NEON is baseline on aarch64; every load is within `ap`/`bp`
    // (checked above) and every store within `tile`.
    unsafe {
        let mut acc = [vdupq_n_f32(0.); 24];
        let mut a = ap.as_ptr();
        let mut b = bp.as_ptr();
        for _ in 0..k {
            let a0 = vld1q_f32(a);
            let a1 = vld1q_f32(a.add(4));
            let b0 = vld1q_f32(b);
            let b1 = vld1q_f32(b.add(4));
            let b2 = vld1q_f32(b.add(8));
            let b3 = vld1q_f32(b.add(12));
            macro_rules! row {
                ($r:expr, $av:expr, $lane:expr) => {
                    acc[$r * 4] = vfmaq_laneq_f32::<$lane>(acc[$r * 4], b0, $av);
                    acc[$r * 4 + 1] = vfmaq_laneq_f32::<$lane>(acc[$r * 4 + 1], b1, $av);
                    acc[$r * 4 + 2] = vfmaq_laneq_f32::<$lane>(acc[$r * 4 + 2], b2, $av);
                    acc[$r * 4 + 3] = vfmaq_laneq_f32::<$lane>(acc[$r * 4 + 3], b3, $av);
                };
            }
            row!(0, a0, 0);
            row!(1, a0, 1);
            row!(2, a0, 2);
            row!(3, a0, 3);
            row!(4, a1, 0);
            row!(5, a1, 1);
            a = a.add(8);
            b = b.add(NR);
        }
        for (i, v) in acc.iter().enumerate() {
            vst1q_f32(tile.as_mut_ptr().add(i * 4), *v);
        }
    }
}

#[cfg(any(not(target_arch = "aarch64"), tts_portable))]
fn kernel(k: usize, ap: &[f32], bp: &[f32], tile: &mut [f32; MR * NR]) {
    for kk in 0..k {
        let a = &ap[kk * 8..kk * 8 + MR];
        let b = &bp[kk * NR..kk * NR + NR];
        for r in 0..MR {
            for j in 0..NR {
                tile[r * NR + j] += a[r] * b[j];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_naive_with_strides_and_edges() {
        for backend in [Backend::Neon, Backend::Accelerate] {
            check(backend, 13, 37, 21, 40);
            // A convolution: rows overlap (lda < k).
            check(backend, 9, 3 * 8, 21, 8);
        }
    }

    fn check(backend: Backend, m: usize, k: usize, n: usize, lda: usize) {
        let w: Vec<f32> = (0..k * n).map(|i| ((i * 7) % 11) as f32 - 5.).collect();
        let bias: Vec<f32> = (0..n).map(|i| i as f32 * 0.5).collect();
        let a: Vec<f32> = (0..(m - 1) * lda + k).map(|i| ((i * 3) % 13) as f32 * 0.25 - 1.).collect();
        let p = Packed::with(k, n, &w, Some(&bias), backend);
        let mut c = vec![0f32; m * n];
        p.apply(&a, lda, m, &mut c, n, false);
        for i in 0..m {
            for j in 0..n {
                let want: f32 = bias[j] + (0..k).map(|kk| a[i * lda + kk] * w[kk * n + j]).sum::<f32>();
                assert!((c[i * n + j] - want).abs() < 1e-3, "{backend:?} {i},{j}: {} vs {want}", c[i * n + j]);
            }
        }
    }
}
