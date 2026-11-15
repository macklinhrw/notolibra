//! Embeds a query and three passages with each model and prints cosines:
//! `cargo run --release -p embed --example smoke -- <models dir>`.
use embed::{Embedder, Model, cosine};

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("models dir"));
    let docs = [
        "Reverse a singly linked list in place by walking it and flipping each next pointer.",
        "Dijkstra's algorithm finds shortest paths with a priority queue.",
        "Bought groceries and practised piano scales for twenty minutes.",
    ];
    for model in Model::ALL {
        let t = std::time::Instant::now();
        let mut e = Embedder::open(model, &dir.join(model.file()), true).unwrap();
        let load = t.elapsed();
        let mut texts = vec![model.query("how do I reverse a linked list")];
        texts.extend(docs.iter().map(|d| model.document("", d)));
        let t = std::time::Instant::now();
        let v = e.embed(&texts).unwrap();
        println!(
            "{:?} dim {} load {load:?} embed {:?}: {:?}",
            model,
            e.dim(),
            t.elapsed(),
            v[1..].iter().map(|d| (cosine(&v[0], d) * 1000.).round() / 1000.).collect::<Vec<_>>()
        );
        for d in &v {
            print!("{:.4} ", d[..3].iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","));
        }
        println!();
    }
}
