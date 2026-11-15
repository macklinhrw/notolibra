//! The `.pdn` weight file, read into the shapes our kernels want.
//!
//! The file (`PDN1`, a little-endian header length, a JSON header, then one
//! blob) holds each tensor as `f32`, `f16`, `i32`, or quantized codes with
//! scales: `q8` is one signed code per byte (6- or 8-bit grids) with an `f16`
//! scale per row, `q4` is two signed (two's complement) codes per byte, low
//! nibble first, with an `f16` scale per row per group of 32 inputs.
//! Matrices are stored `[out][in]`; convolutions `[out][in][tap]`. Decoded
//! values equal the release ONNX file's weights exactly.

use super::Error;
use std::collections::HashMap;

pub struct Tensor {
    pub shape: Vec<usize>,
    /// Row-major in `shape` order, except matrices (`perm` [1, 0]), which
    /// are kept `[out][in]` as stored: see [`Weights::linear`].
    pub data: Vec<f32>,
    /// Stored as `[out][in]` (a matrix whose shape is `[in, out]`).
    pub transposed: bool,
}

pub struct Weights {
    tensors: HashMap<String, Tensor>,
    /// Where the matrix products run (chosen by the engine).
    pub backend: super::gemm::Backend,
    pub ints: HashMap<String, Vec<i32>>,
    pub config: serde_json::Value,
}

fn f16(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = ((bits >> 10) & 0x1f) as i32;
    let frac = (bits & 0x3ff) as f32;
    match exp {
        0 => sign * frac * (2f32).powi(-24),
        31 => {
            if frac == 0. {
                sign * f32::INFINITY
            } else {
                f32::NAN
            }
        }
        _ => sign * (1. + frac / 1024.) * (2f32).powi(exp - 15),
    }
}

fn halves(bytes: &[u8]) -> impl Iterator<Item = f32> + '_ {
    bytes.chunks_exact(2).map(|c| f16(u16::from_le_bytes([c[0], c[1]])))
}

impl Weights {
    pub fn parse(pdn: &[u8]) -> Result<Weights, Error> {
        let err = |m: &str| Error(m.to_owned());
        if pdn.len() < 8 || &pdn[..4] != b"PDN1" {
            return Err(err("not a .pdn file"));
        }
        let n = u32::from_le_bytes(pdn[4..8].try_into().unwrap()) as usize;
        let header: serde_json::Value =
            serde_json::from_slice(pdn.get(8..8 + n).ok_or_else(|| err("short header"))?).map_err(|e| Error(e.to_string()))?;
        let blob = &pdn[8 + n..];
        let mut tensors = HashMap::new();
        let mut ints = HashMap::new();
        for t in header["tensors"].as_array().ok_or_else(|| err("no tensors"))? {
            let name = t["name"].as_str().unwrap_or_default().to_owned();
            let int = |k: &str| t[k].as_u64().unwrap_or(0) as usize;
            let off = int("off");
            let raw = blob.get(off..off + int("nbytes")).ok_or_else(|| err("tensor out of range"))?;
            let shape: Vec<usize> =
                t["shape"].as_array().map(|s| s.iter().map(|v| v.as_u64().unwrap_or(0) as usize).collect()).unwrap_or_default();
            let transposed = t["perm"].as_array().is_some_and(|p| p.len() == 2 && p[0] == 1);
            let data: Vec<f32> = match t["dtype"].as_str().unwrap_or("") {
                "f32" => raw.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect(),
                "f16" => halves(raw).collect(),
                "i32" => {
                    ints.insert(name, raw.chunks_exact(4).map(|c| i32::from_le_bytes(c.try_into().unwrap())).collect());
                    continue;
                }
                kind @ ("q8" | "q4") => {
                    let (rows, cols, soff, group, ngroups) = (int("rows"), int("cols"), int("soff"), int("group"), int("ngroups"));
                    let scales: Vec<f32> = halves(&raw[soff..soff + 2 * rows * ngroups]).collect();
                    let code = |i: usize| -> f32 {
                        if kind == "q8" {
                            raw[i] as i8 as f32
                        } else {
                            let nibble = (raw[i / 2] >> (4 * (i % 2))) & 15;
                            (if nibble >= 8 { nibble as i32 - 16 } else { nibble as i32 }) as f32
                        }
                    };
                    let mut out = vec![0f32; rows * cols];
                    for r in 0..rows {
                        for c in 0..cols {
                            out[r * cols + c] = code(r * cols + c) * scales[r * ngroups + c / group];
                        }
                    }
                    out
                }
                other => return Err(Error(format!("unknown tensor type {other}"))),
            };
            tensors.insert(name, Tensor { shape, data, transposed });
        }
        Ok(Weights { tensors, ints, config: header["cfg"].clone(), backend: super::gemm::Backend::Neon })
    }

    pub fn get(&self, name: &str) -> &Tensor {
        self.tensors.get(name).unwrap_or_else(|| panic!("pdn: no tensor {name}"))
    }

    pub fn vec(&self, name: &str) -> Vec<f32> {
        self.get(name).data.clone()
    }

    /// A linear layer's weight as `[in][out]` (row-major), whatever its
    /// stored order.
    pub fn linear(&self, name: &str) -> (usize, usize, Vec<f32>) {
        let t = self.get(name);
        let (kin, kout) = (t.shape[0], t.shape[1]);
        if !t.transposed {
            return (kin, kout, t.data.clone());
        }
        let mut out = vec![0f32; kin * kout];
        for o in 0..kout {
            for i in 0..kin {
                out[i * kout + o] = t.data[o * kin + i];
            }
        }
        (kin, kout, out)
    }

    /// A dense convolution `[out][in][k]` as a linear layer over a window of
    /// `k` time-major rows: `[k * in][out]`, tap-major (`j * in + c`).
    pub fn conv(&self, name: &str) -> (usize, usize, usize, Vec<f32>) {
        let t = self.get(name);
        let (cout, cin, k) = (t.shape[0], t.shape[1], t.shape[2]);
        let mut out = vec![0f32; k * cin * cout];
        for o in 0..cout {
            for c in 0..cin {
                for j in 0..k {
                    out[(j * cin + c) * cout + o] = t.data[(o * cin + c) * k + j];
                }
            }
        }
        (cin, k, cout, out)
    }

    /// A depthwise convolution `[c][1][k]` as `[k][c]`.
    pub fn depthwise(&self, name: &str) -> (usize, usize, Vec<f32>) {
        let t = self.get(name);
        let (c, k) = (t.shape[0], t.shape[2]);
        let mut out = vec![0f32; k * c];
        for ch in 0..c {
            for j in 0..k {
                out[j * c + ch] = t.data[ch * k + j];
            }
        }
        (c, k, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_decode() {
        assert_eq!(f16(0x3c00), 1.0);
        assert_eq!(f16(0xc000), -2.0);
        assert_eq!(f16(0x3555), 0.33325195);
        assert_eq!(f16(0x0001), 5.9604645e-8);
    }
}
