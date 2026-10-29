//! Our engine against the bundle's own (pdn, WebAssembly; feature
//! `pdn-wasm`). First pdn itself against `check.json` (its SIMD128 build's
//! fp32 renders with parity noise are byte for byte the native pdn
//! engine's; the relaxed build within 1e-3 relative RMS), then ours, on
//! both backends, against pdn's renders: within the same 1e-3 (pdn's own
//! relaxed build differs from its SIMD128 build by up to 7.4e-4 on these
//! sentences; the high bins' phases amplify tiny differences in the delay).

use sha2::{Digest as _, Sha256};
use tts::engine::Engine;
use tts::native::V2G;

fn check() -> serde_json::Value {
    serde_json::from_str(include_str!("../assets/check.json")).unwrap()
}

fn ids(value: &serde_json::Value) -> Vec<i32> {
    value.as_array().unwrap().iter().map(|v| v.as_i64().unwrap() as i32).collect()
}

fn rel_rms(a: &[f32], b: &[f32]) -> f64 {
    let (mut e, mut s) = (0f64, 0f64);
    for (x, y) in a.iter().zip(b) {
        e += ((x - y) as f64).powi(2);
        s += (*y as f64).powi(2);
    }
    (e / s).sqrt()
}

#[test]
fn pdn_renders_match_its_reference() {
    let check = check();
    let mut plain = Engine::with(V2G, false, false).unwrap();
    let mut relaxed = Engine::with(V2G, true, false).unwrap();
    for (i, reference) in check["models"]["v2g"].as_array().unwrap().iter().enumerate() {
        let ids = ids(&check["ids"][i]);
        let y = plain.synth_deterministic(&ids, 1.).unwrap();
        assert_eq!(y.len() as u64, reference["n"].as_u64().unwrap());
        let bytes: Vec<u8> = y.iter().flat_map(|v| v.to_le_bytes()).collect();
        let sha: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(sha, reference["sha256"].as_str().unwrap(), "render {i}");
        if relaxed.relaxed {
            let z = relaxed.synth_deterministic(&ids, 1.).unwrap();
            assert!(z.len() == y.len() && rel_rms(&z, &y) < 1e-3, "relaxed render {i}: {}", rel_rms(&z, &y));
        }
    }
}

#[test]
fn ours_matches_pdn() {
    let check = check();
    let mut pdn = Engine::with(V2G, false, false).unwrap();
    for backend in [tts::native::Backend::Neon, tts::native::Backend::Accelerate] {
        let mut ours = tts::native::Engine::with_backend(V2G, backend).unwrap();
        for value in check["ids"].as_array().unwrap() {
            let ids = ids(value);
            let want = pdn.synth_deterministic(&ids, 1.).unwrap();
            let got = ours.synth_deterministic(&ids, 1.).unwrap();
            assert_eq!(got.len(), want.len());
            let e = rel_rms(&got, &want);
            eprintln!("{backend:?}: {} samples, rel rms {e:.2e}", got.len());
            assert!(e < 1e-3, "{backend:?}: rel rms {e}");
        }
    }
}
