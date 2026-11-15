//! Embeds a vault with the app's own code (index, passages, store, model)
//! and prints each test query's nearest notes as JSON for
//! scripts/search/eval.py (`--rust name=<file>`):
//!
//!   cargo run --release -p vault_embed --example eval -- \
//!     <vault> <queries.json> <gemma|qwen> <model.gguf> <store.sqlite>
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (vault, queries, which, model_path, store) =
        (PathBuf::from(&args[1]), &args[2], &args[3], PathBuf::from(&args[4]), PathBuf::from(&args[5]));
    let model = if which == "gemma" { embed::Model::EmbeddingGemma2 } else { embed::Model::Qwen3Embedding06B };
    let t = Instant::now();
    let index = vault_index::VaultIndex::open(&vault, vault_index::Options { support: None, watch: false, threads: 0 });
    index.wait_ready(Duration::from_secs(600));
    eprintln!("index ready in {:?}", t.elapsed());
    let t = Instant::now();
    let e = vault_embed::VaultEmbeddings::start(
        &index,
        model,
        &model_path,
        vault_embed::Options { store: Some(store), gpu: true, rest: false },
    )
    .unwrap();
    let mut last = Instant::now();
    while !e.wait_current(Duration::from_secs(1)) {
        if last.elapsed() > Duration::from_secs(30) {
            let s = e.status();
            eprintln!("  {} notes, {} pending, {} embedded, {:?}", s.notes, s.pending, s.embedded, t.elapsed());
            last = Instant::now();
        }
    }
    let s = e.status();
    eprintln!("current: {} notes, {} passages, {} embedded now, in {:?}", s.notes, s.passages, s.embedded, t.elapsed());
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(queries).unwrap()).unwrap();
    let mut out = serde_json::Map::new();
    let mut times = Vec::new();
    for q in v["queries"].as_array().unwrap() {
        let t = Instant::now();
        let hits = e.search(q["query"].as_str().unwrap(), "", 50).unwrap();
        times.push(t.elapsed().as_secs_f64() * 1000.);
        out.insert(q["id"].as_str().unwrap().to_owned(), serde_json::json!(hits.iter().map(|h| &h.path).collect::<Vec<_>>()));
    }
    times.sort_by(f64::total_cmp);
    eprintln!("query ms: median {:.1}, max {:.1}", times[times.len() / 2], times[times.len() - 1]);
    println!("{}", serde_json::Value::Object(out));
    e.shutdown();
}
