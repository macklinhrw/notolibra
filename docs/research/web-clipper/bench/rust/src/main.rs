//! Runs dom_smoothie, rs-trafilatura and trafilatura-rs over the WCXB test
//! split, writing `{file_id: text}` for evaluate.py and per-page times
//! (parsing included: these take raw HTML).
//!
//!   wcxb-rust <data dir>
use std::collections::BTreeMap;
use std::io::Read;
use std::path::PathBuf;
use std::time::Instant;

fn main() {
    let data = PathBuf::from(std::env::args().nth(1).expect("data dir"));
    if std::env::args().nth(2).as_deref() == Some("markdown") {
        markdown(&data);
        return;
    }
    if std::env::args().nth(2).as_deref() == Some("structure") {
        structure(&data);
        return;
    }
    let test = data.join("wcxb/test");
    let out = data.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let mut files: Vec<_> = std::fs::read_dir(test.join("html")).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).collect();
    files.sort();
    let names = ["dom_smoothie", "rs-trafilatura", "trafilatura-rs"];
    let mut texts: Vec<BTreeMap<String, String>> = vec![BTreeMap::new(); 3];
    let mut times: Vec<BTreeMap<String, f64>> = vec![BTreeMap::new(); 3];
    for path in files {
        let id = path.file_name().unwrap().to_string_lossy().replace(".html.gz", "");
        let mut html = String::new();
        let mut bytes = Vec::new();
        flate2::read::GzDecoder::new(std::fs::File::open(&path).unwrap()).read_to_end(&mut bytes).unwrap();
        html.push_str(&String::from_utf8_lossy(&bytes));
        let truth: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(test.join("ground-truth").join(format!("{id}.json"))).unwrap()).unwrap();
        let url = truth["url"].as_str().unwrap_or("https://example.com/").to_owned();

        let started = Instant::now();
        let text = dom_smoothie::Readability::new(html.as_str(), Some(&url), None).and_then(|mut r| r.parse()).map(|a| a.text_content.to_string()).unwrap_or_default();
        times[0].insert(id.clone(), started.elapsed().as_secs_f64() * 1000.);
        texts[0].insert(id.clone(), text);

        let started = Instant::now();
        let text = rs_trafilatura::extract(&html).map(|r| r.content_text).unwrap_or_default();
        times[1].insert(id.clone(), started.elapsed().as_secs_f64() * 1000.);
        texts[1].insert(id.clone(), text);

        let started = Instant::now();
        let text = trafilatura::extract(&html, &trafilatura::Options::default()).map(|r| r.content_text).unwrap_or_default();
        times[2].insert(id.clone(), started.elapsed().as_secs_f64() * 1000.);
        texts[2].insert(id.clone(), text);
    }
    for (i, name) in names.iter().enumerate() {
        std::fs::write(out.join(format!("{name}.json")), serde_json::to_string(&texts[i]).unwrap()).unwrap();
        std::fs::write(out.join(format!("{name}-times.json")), serde_json::to_string(&times[i]).unwrap()).unwrap();
        let mut t: Vec<f64> = times[i].values().copied().collect();
        t.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let q = |p: f64| t[((p * t.len() as f64) as usize).min(t.len() - 1)];
        println!("{name}: {} pages, p50 {:.1} / p95 {:.1} / max {:.1} ms", t.len(), q(0.5), q(0.95), q(1.0));
    }
}

/// The structure pages (rendered HTML saved by run-structure.mjs): each
/// extractor's HTML output, with links, images and tables kept where that
/// is an option, and its time.
fn structure(data: &std::path::Path) {
    let dir = data.join("structure");
    let reference: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("reference.json")).unwrap()).unwrap();
    let pages: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(data.join("../bench/structure-pages.json")).unwrap()).unwrap();
    let names = ["dom_smoothie", "rs-trafilatura", "trafilatura-rs"];
    let mut outputs: Vec<BTreeMap<String, String>> = vec![BTreeMap::new(); 3];
    let mut times: Vec<BTreeMap<String, f64>> = vec![BTreeMap::new(); 3];
    for page in pages.as_array().unwrap() {
        let (name, url) = (page[0].as_str().unwrap(), page[1].as_str().unwrap());
        if reference.get(name).is_none() {
            continue;
        }
        let html = std::fs::read_to_string(dir.join(format!("{name}.html"))).unwrap();
        let started = Instant::now();
        let out = dom_smoothie::Readability::new(html.as_str(), Some(url), None).and_then(|mut r| r.parse()).map(|a| a.content.to_string()).unwrap_or_default();
        times[0].insert(name.into(), started.elapsed().as_secs_f64() * 1000.);
        outputs[0].insert(name.into(), out);

        let started = Instant::now();
        let options = rs_trafilatura::Options { include_tables: true, include_images: true, include_links: true, ..Default::default() };
        let out = rs_trafilatura::extract_with_options(&html, &options).ok().and_then(|r| r.content_html).unwrap_or_default();
        times[1].insert(name.into(), started.elapsed().as_secs_f64() * 1000.);
        outputs[1].insert(name.into(), out);

        let started = Instant::now();
        let options = trafilatura::Options::default().with_links(true).with_images(true);
        let out = trafilatura::extract(&html, &options).map(|r| r.content_html).unwrap_or_default();
        times[2].insert(name.into(), started.elapsed().as_secs_f64() * 1000.);
        outputs[2].insert(name.into(), out);
    }
    for (i, name) in names.iter().enumerate() {
        std::fs::write(dir.join(format!("out-{name}.json")), serde_json::to_string(&outputs[i]).unwrap()).unwrap();
        let t: Vec<String> = times[i].iter().map(|(k, v)| format!("{k} {v:.0}")).collect();
        println!("{name}: {}", t.join(", "));
    }
}

/// Defuddle's cleaned HTML (the structure pages and the WCXB test split)
/// through each Rust HTML-to-Markdown converter, timed.
fn markdown(data: &std::path::Path) {
    let mut inputs: BTreeMap<String, String> = BTreeMap::new();
    let structure: BTreeMap<String, String> = serde_json::from_str(&std::fs::read_to_string(data.join("structure/out-defuddle.json")).unwrap()).unwrap();
    inputs.extend(structure.into_iter().map(|(k, v)| (format!("s:{k}"), v)));
    let wcxb: BTreeMap<String, String> = serde_json::from_str(&std::fs::read_to_string(data.join("out/chrome-defuddle-output.json")).unwrap()).unwrap();
    inputs.extend(wcxb.into_iter().map(|(k, v)| (format!("w:{k}"), v)));
    let out = data.join("md");
    std::fs::create_dir_all(&out).unwrap();
    type Convert = fn(&str) -> String;
    let converters: [(&str, Convert); 6] = [
        ("parse only (html5ever)", |h| {
            use html5ever::tendril::TendrilSink as _;
            let dom = html5ever::parse_document(markup5ever_rcdom::RcDom::default(), Default::default()).one(h);
            std::hint::black_box(&dom);
            String::new()
        }),
        ("web_note", |h| web_note::convert(h, Some("https://example.com/")).markdown),
        ("htmd", |h| htmd::convert(h).unwrap_or_default()),
        ("html-to-markdown-rs", |h| html_to_markdown_rs::convert(h, None).ok().and_then(|r| r.content).unwrap_or_default()),
        ("fast_html2md", |h| html2md::rewrite_html(h, false)),
        ("mdka", |h| mdka::html_to_markdown(h)),
    ];
    std::fs::write(out.join("input.json"), serde_json::to_string(&inputs).unwrap()).unwrap();
    for (name, convert) in converters {
        let mut outputs: BTreeMap<String, String> = BTreeMap::new();
        let mut times: Vec<f64> = Vec::new();
        for (id, html) in &inputs {
            let started = Instant::now();
            let md = std::panic::catch_unwind(|| convert(html)).unwrap_or_else(|_| "<<panic>>".into());
            times.push(started.elapsed().as_secs_f64() * 1000.);
            outputs.insert(id.clone(), md);
        }
        if !name.starts_with("parse") {
            std::fs::write(out.join(format!("{name}.json")), serde_json::to_string(&outputs).unwrap()).unwrap();
        }
        times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let q = |p: f64| times[((p * times.len() as f64) as usize).min(times.len() - 1)];
        println!("{name}: {} pages, p50 {:.2} / p95 {:.2} / max {:.2} ms, total {:.0} ms", times.len(), q(0.5), q(0.95), q(1.0), times.iter().sum::<f64>());
    }
}
