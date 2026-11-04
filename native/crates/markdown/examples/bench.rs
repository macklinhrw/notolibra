//! Times `markdown::parse` on the input-latency fixture: the 100-section,
//! 15,605-word note that `archive/electron/scripts/test-input-latency.mjs` types into (its
//! generator, copied here without the optional math and PDF parts).
//!
//! cargo run --release --example bench -p markdown [-- iterations]

use std::time::Instant;

fn latency_note(sections: usize) -> String {
    let prose = "Explain the **important details** in your own words, using the surrounding context and [[Other]] references. ";
    let mut note = String::from("# Welcome\n\nType here.\n\n");
    for i in 0..sections {
        note += &format!(
            "## Section {i}\n\n{}\n\n- Parent {i}\n  - A nested observation {prose}\n    - A deeper observation.\n  - Another observation.\n\n> [!info] Feedback {i}\n> {prose}\n\n| Habit | Response |\n| --- | --- |\n| Morning | {prose} |\n\n",
            prose.repeat(5)
        );
    }
    note
}

fn main() {
    let iterations: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(300);
    let note = latency_note(100);
    // JS `content.split(/\s+/).length`: the trailing "\n\n" adds one empty piece.
    let words = note.split_ascii_whitespace().count() + 1;
    assert_eq!(
        words, 15_605,
        "fixture drifted from archive/electron/scripts/test-input-latency.mjs"
    );

    let nodes = markdown::parse(&note).len();
    for _ in 0..20 {
        std::hint::black_box(markdown::parse(std::hint::black_box(&note)));
    }
    let mut times: Vec<f64> = (0..iterations)
        .map(|_| {
            let start = Instant::now();
            std::hint::black_box(markdown::parse(std::hint::black_box(&note)));
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    let pct = |p: f64| times[((times.len() - 1) as f64 * p).round() as usize];
    println!(
        "latency note: {} bytes, {words} words, {nodes} nodes; {iterations} parses: median {:.3} ms, min {:.3} ms, p90 {:.3} ms, max {:.3} ms ({:.0} MB/s at the median)",
        note.len(),
        pct(0.5),
        pct(0.0),
        pct(0.9),
        pct(1.0),
        note.len() as f64 / 1e6 / (pct(0.5) / 1000.0)
    );
}
