//! Looks words and kanji up in the pack, printing JSON and timings.
//!
//! ```sh
//! cargo run --release -p pack_japanese --example lookup -- [--pack <file>] <word|kanji|romaji>...
//!     [--kanji <char>] [--examples <id> <sense>] [--bench]
//! ```

use std::path::PathBuf;
use std::time::Instant;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut path = pack_japanese::default_path();
    if let Some(i) = args.iter().position(|a| a == "--pack") {
        path = PathBuf::from(args.remove(i + 1));
        args.remove(i);
    }
    let t = Instant::now();
    let pack = pack_japanese::Pack::open(&path).unwrap_or_else(|e| {
        eprintln!("{}: {e}", path.display());
        std::process::exit(1);
    });
    eprintln!("open: {:.3} ms", t.elapsed().as_secs_f64() * 1e3);
    if args.first().map(String::as_str) == Some("--bench") {
        bench(&pack);
        return;
    }
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        let t = Instant::now();
        if a == "--kanji" {
            let c = args
                .get(i + 1)
                .and_then(|s| s.chars().next())
                .unwrap_or('食');
            let k = pack.kanji(c);
            eprintln!("kanji {c}: {:.3} ms", t.elapsed().as_secs_f64() * 1e3);
            println!("{}", serde_json::to_string_pretty(&k).unwrap_or_default());
            i += 2;
        } else if a == "--examples" {
            let id = args.get(i + 1).cloned().unwrap_or_default();
            let sense: usize = args.get(i + 2).and_then(|s| s.parse().ok()).unwrap_or(0);
            let ex = pack.examples(&id, sense);
            eprintln!(
                "examples {id} {sense}: {:.3} ms",
                t.elapsed().as_secs_f64() * 1e3
            );
            println!("{}", serde_json::to_string_pretty(&ex).unwrap_or_default());
            i += 3;
        } else {
            let r = pack.lookup(a);
            eprintln!(
                "lookup {a}: {} entries, {:.3} ms",
                r.len(),
                t.elapsed().as_secs_f64() * 1e3
            );
            println!(
                "{}",
                serde_json::to_string_pretty(&r.iter().take(3).collect::<Vec<_>>())
                    .unwrap_or_default()
            );
            i += 1;
        }
    }
}

/// Cold and warm lookup times over common words.
fn bench(pack: &pack_japanese::Pack) {
    let words = [
        "食べる",
        "たべる",
        "taberu",
        "する",
        "日本",
        "はし",
        "行く",
        "学生",
        "きれい",
        "テレビ",
        "勉強",
        "neko",
        "先生",
        "見る",
        "大きい",
    ];
    let mut cold = Vec::new();
    for w in words {
        let t = Instant::now();
        let r = pack.lookup(w);
        cold.push(t.elapsed().as_secs_f64() * 1e3);
        assert!(!r.is_empty(), "{w}");
    }
    let t = Instant::now();
    let n = 200;
    for _ in 0..n {
        for w in words {
            std::hint::black_box(pack.lookup(w));
        }
    }
    let warm = t.elapsed().as_secs_f64() * 1e3 / (n * words.len()) as f64;
    cold.sort_by(f64::total_cmp);
    println!(
        "lookup cold: median {:.3} ms, max {:.3} ms; warm (cached chunks): {:.4} ms",
        cold[cold.len() / 2],
        cold[cold.len() - 1],
        warm
    );
    let t = Instant::now();
    for c in "食飲学校日本語".chars() {
        assert!(pack.kanji(c).is_some());
    }
    println!("kanji: {:.3} ms for 7", t.elapsed().as_secs_f64() * 1e3);
    let t = Instant::now();
    let e = pack.examples("1358280", 0);
    println!(
        "examples (sense-linked): {} in {:.3} ms",
        e.len(),
        t.elapsed().as_secs_f64() * 1e3
    );
}
