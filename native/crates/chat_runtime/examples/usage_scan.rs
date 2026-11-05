//! Times the Usage page's scan on this Mac's real transcript folders, read
//! only; the cache and prices go to the folder given (never the app's).
//! `cargo run --release -p chat_runtime --example usage_scan -- <scratch dir>`

use chat_model::usage::aggregate::local_day;
use chat_model::usage::report::{Filter, Window, summarize};
use chat_runtime::usage::{Dirs, Scanner};

fn main() {
    let support = std::path::PathBuf::from(std::env::args().nth(1).expect("a scratch folder for the cache"));
    let dirs = Dirs::from_env();
    println!("folders: {dirs:?}");
    let now = chrono::Utc::now().timestamp_millis();
    let run = |label: &str, scanner: &mut Scanner, days: u16| {
        let window = Window::new(days, now, &local_day);
        let started = std::time::Instant::now();
        let snapshot = scanner.scan(&window, now, false);
        let scan = started.elapsed();
        let started = std::time::Instant::now();
        let summary = summarize(&snapshot.buckets, Filter::default());
        println!(
            "{label:>22} {days:>2}d: scan {:>7.1} ms, summary {:>5.1} ms; {} buckets, {} records, {} sessions, ${:.2}, {} tokens, read {:?}, pricing {:?}, cached records {}",
            scan.as_secs_f64() * 1000.,
            started.elapsed().as_secs_f64() * 1000.,
            snapshot.buckets.len(),
            summary.records,
            summary.sessions,
            summary.cost_usd,
            summary.tokens,
            snapshot.sources.iter().map(|s| (s.provider.key(), s.read_files, s.scanned_files, s.malformed)).collect::<Vec<_>>(),
            snapshot.pricing,
            scanner.cached_records(),
        );
    };
    let mut cold = Scanner::new(&support, dirs.clone());
    run("cold (no cache)", &mut cold, 90);
    run("same scanner", &mut cold, 90);
    run("same scanner", &mut cold, 30);
    run("same scanner", &mut cold, 1);
    drop(cold);
    let mut warm = Scanner::new(&support, dirs);
    run("new scanner, disk cache", &mut warm, 30);
    if let Ok(meta) = std::fs::metadata(Scanner::cache_path(&support)) {
        println!("cache file: {:.1} MB", meta.len() as f64 / 1e6);
    }
}
