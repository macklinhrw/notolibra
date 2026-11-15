//! Speed of the engines on the bundle's check sentences: seconds of audio
//! per second of compute, one thread, phonemes excluded.
//! `cargo run --release -p tts --features pdn-wasm --example bench [iterations] [native]`
use std::time::Instant;

fn main() {
    let iterations: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(20);
    let check: serde_json::Value = serde_json::from_str(include_str!("../assets/check.json")).unwrap();
    let ids: Vec<Vec<i32>> = check["ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_array().unwrap().iter().map(|v| v.as_i64().unwrap() as i32).collect())
        .collect();
    let mut wasm = tts::engine::Engine::new(tts::native::V2G).unwrap();
    let which = std::env::args().nth(2).unwrap_or_default();
    if which != "native" {
        report("pdn wasm (int8, relaxed)", iterations, &ids, |ids| wasm.synth(ids, 1.).unwrap());
    }
    let mut neon = tts::native::Engine::with_backend(tts::native::V2G, tts::native::Backend::Neon).unwrap();
    report("native, NEON kernel", iterations, &ids, |ids| neon.synth(ids, 1.).unwrap());
    let mut native = tts::native::Engine::with_backend(tts::native::V2G, tts::native::Backend::Accelerate).unwrap();
    report("native, Accelerate", iterations, &ids, |ids| native.synth(ids, 1.).unwrap());
    let mut total = [0f64; 4];
    for _ in 0..iterations {
        for ids in &ids {
            let t = native.timings(ids);
            for i in 0..4 {
                total[i] += t[i] / iterations as f64;
            }
        }
    }
    println!("native per round: text {:.1} ms, trunk {:.1} ms, head {:.1} ms, dsp {:.1} ms", total[0], total[1], total[2], total[3]);
}

fn report(name: &str, iterations: usize, ids: &[Vec<i32>], mut synth: impl FnMut(&[i32]) -> Vec<f32>) {
    for ids in ids {
        synth(ids); // warm-up
    }
    let mut samples = 0usize;
    let mut best = f64::MAX;
    let started = Instant::now();
    for _ in 0..iterations {
        let round = Instant::now();
        let mut n = 0;
        for ids in ids {
            n += synth(ids).len();
        }
        best = best.min(round.elapsed().as_secs_f64());
        samples += n;
    }
    let total = started.elapsed().as_secs_f64();
    let audio = samples as f64 / 24_000.;
    let per_round = audio / iterations as f64;
    println!(
        "{name}: {:.0}x real time (mean), {:.0}x (best round), {:.1} ms per {:.1} s round",
        audio / total,
        per_round / best,
        best * 1e3,
        per_round
    );
}
