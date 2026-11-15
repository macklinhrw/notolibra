//! sRGB and linear light.

use std::sync::OnceLock;

/// An sRGB channel (0–1) in linear light.
pub fn srgb_to_linear(v: f64) -> f64 {
    if !(v > 0.0) {
        0.0
    } else if v >= 1.0 {
        1.0
    } else if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// A linear channel (0–1) as sRGB.
pub fn linear_to_srgb(v: f64) -> f64 {
    if !(v > 0.0) {
        0.0
    } else if v >= 1.0 {
        1.0
    } else if v <= 0.0031308 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

pub(crate) const ENCODE_STEPS: usize = 16383;
pub(crate) const DECODE_STEPS: usize = 4095;

/// Linear light, in 16384 steps, to an sRGB byte.
pub(crate) fn encode_table() -> &'static [u8] {
    static T: OnceLock<Vec<u8>> = OnceLock::new();
    T.get_or_init(|| (0..=ENCODE_STEPS).map(|i| (linear_to_srgb(i as f64 / ENCODE_STEPS as f64) * 255.0 + 0.5).floor() as u8).collect())
}

/// sRGB, in 4096 steps, to linear light (MeshNormalMaterial's colours, per sample).
pub(crate) fn decode_table() -> &'static [f64] {
    static T: OnceLock<Vec<f64>> = OnceLock::new();
    T.get_or_init(|| (0..=DECODE_STEPS).map(|i| srgb_to_linear(i as f64 / DECODE_STEPS as f64)).collect())
}
