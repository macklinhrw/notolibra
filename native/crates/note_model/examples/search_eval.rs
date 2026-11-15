// Throwaway: load a vault into SearchIndex and print results for queries.
use note_model::search::{SearchIndex, SearchOptions};
use std::time::Instant;

fn walk(dir: &std::path::Path, root: &std::path::Path, out: &mut Vec<(String, String)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        if p.is_dir() {
            walk(&p, root, out);
        } else if name.ends_with(".md") {
            if let Ok(t) = std::fs::read_to_string(&p) {
                out.push((p.strip_prefix(root).unwrap().to_string_lossy().into_owned(), t));
            }
        }
    }
}

fn main() {
    let root = std::path::PathBuf::from(std::env::args().nth(1).unwrap());
    let mut notes = Vec::new();
    walk(&root, &root, &mut notes);
    let mut index = SearchIndex::new();
    let t = Instant::now();
    for (path, text) in &notes {
        let title = path.rsplit('/').next().unwrap().trim_end_matches(".md");
        index.update(path, title, text, &[]);
    }
    index.rank();
    eprintln!("indexed {} notes in {:?}", notes.len(), t.elapsed());
    // QUERIES=<file>: print each query's notes in the palette's order (pages, then blocks' notes) as JSON.
    if let Ok(file) = std::env::var("QUERIES") {
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        let mut out = serde_json::Map::new();
        for q in v["queries"].as_array().unwrap() {
            let r = index.search(q["query"].as_str().unwrap(), &SearchOptions { limit: 100, ..Default::default() });
            let mut seen = std::collections::HashSet::new();
            let ranked: Vec<String> =
                r.pages.iter().chain(&r.blocks).map(|h| h.path.clone()).filter(|p| seen.insert(p.clone())).take(50).collect();
            let pages: Vec<(String, u8)> = r.pages.iter().map(|h| (h.path.clone(), h.score)).collect();
            let mut seen_blocks = std::collections::HashSet::new();
            let blocks: Vec<String> = r.blocks.iter().map(|h| h.path.clone()).filter(|p| seen_blocks.insert(p.clone())).take(50).collect();
            out.insert(q["id"].as_str().unwrap().to_owned(), serde_json::json!({ "ranked": ranked, "pages": pages, "blocks": blocks }));
        }
        println!("{}", serde_json::Value::Object(out));
        return;
    }
    let limit: usize = std::env::var("N").ok().and_then(|v| v.parse().ok()).unwrap_or(8);
    for q in std::env::args().skip(2) {
        let t = Instant::now();
        let r = index.search(&q, &SearchOptions { limit: 100, ..Default::default() });
        let el = t.elapsed();
        println!("\n=== {q:?}  pages {} blocks {}  {:?}", r.page_count, r.block_count, el);
        for h in r.pages.iter().take(limit) {
            println!("  P{} {}", h.score, h.path);
        }
        for h in r.blocks.iter().take(limit) {
            let ex: String = h.text.chars().take(110).collect::<String>().replace('\n', " ");
            println!("  B{} {}  | {}", h.score, h.path, ex);
        }
    }
}
