//! Converts a corpus of Defuddle outputs (`{id: html}` JSON, as
//! docs/research/web-clipper/bench writes `data/md/input.json`) and writes
//! `{id: markdown}` beside it, with per-page times.
//!
//!   cargo run --release -p web_note --example corpus -- <input.json> <output.json>
use std::collections::BTreeMap;
use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let (input, output) = (args.next().expect("input.json"), args.next().expect("output.json"));
    let pages: BTreeMap<String, String> = serde_json::from_str(&std::fs::read_to_string(input).unwrap()).unwrap();
    let mut out = BTreeMap::new();
    let mut times = Vec::new();
    for (id, html) in &pages {
        let started = Instant::now();
        let converted = web_note::convert(html, Some("https://example.com/"));
        times.push(started.elapsed().as_secs_f64() * 1000.);
        out.insert(id.clone(), converted.markdown);
    }
    std::fs::write(output, serde_json::to_string(&out).unwrap()).unwrap();
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let q = |p: f64| times[((p * times.len() as f64) as usize).min(times.len() - 1)];
    println!(
        "web_note: {} pages, p50 {:.2} / p95 {:.2} / max {:.2} ms, total {:.0} ms",
        times.len(),
        q(0.5),
        q(0.95),
        q(1.0),
        times.iter().sum::<f64>()
    );
}
