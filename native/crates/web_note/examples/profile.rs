//! Converts a corpus over and over, for a sampling profiler.
//!
//!   cargo run --release -p web_note --example profile -- <input.json> <seconds>
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

fn main() {
    let mut args = std::env::args().skip(1);
    let input = args.next().expect("input.json");
    let seconds: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(10);
    let pages: BTreeMap<String, String> = serde_json::from_str(&std::fs::read_to_string(input).unwrap()).unwrap();
    let until = Instant::now() + Duration::from_secs(seconds);
    let mut rounds = 0;
    while Instant::now() < until {
        for html in pages.values() {
            std::hint::black_box(web_note::convert(html, Some("https://example.com/")));
        }
        rounds += 1;
    }
    println!("{rounds} rounds");
}
