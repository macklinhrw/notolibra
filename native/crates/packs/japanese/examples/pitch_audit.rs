//! The pitch audit, after remlang's `audit-ja-pitch-accent-import.ts`: the
//! build's merge statistics and suspicious buckets (entries whose UniDic
//! accents come from more than one lemma), focused rows for given words,
//! and, only with `--ojad`, OJAD's accents for those rows to compare
//! (fetched with `curl`, one page at a time, a second apart).
//!
//! ```sh
//! cargo run --release -p pack_japanese --example pitch_audit -- [--pack <file>] [--limit 25] [--ojad] [word...]
//! ```

use std::path::PathBuf;
use std::process::Command;

use pack_japanese::Pack;
use pack_japanese::ojad::{self, LocalPitch};

fn fetch(term: &str) -> Result<String, String> {
    let url = ojad::search_url(term);
    std::thread::sleep(std::time::Duration::from_secs(1));
    let out = Command::new("curl")
        .args(["-sS", "-m", "20", "-f", &url])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn check(local: &LocalPitch) -> String {
    let Some(term) = ojad::lookup_term(local) else {
        return "ojad-parse-uncertain (no lookup term)".into();
    };
    let (parsed, error) = match fetch(&term) {
        Ok(html) => (ojad::parse_search_html(&html), None),
        Err(e) => (Default::default(), Some(e)),
    };
    let c = ojad::compare(local, &parsed, error.as_deref());
    serde_json::to_string(&c).unwrap_or_default()
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut take = |flag: &str| -> Option<String> {
        let i = args.iter().position(|a| a == flag)?;
        let v = args.get(i + 1).cloned();
        args.drain(i..(i + 2).min(args.len()));
        v
    };
    let path = take("--pack")
        .map(PathBuf::from)
        .unwrap_or_else(pack_japanese::default_path);
    let limit: usize = take("--limit").and_then(|s| s.parse().ok()).unwrap_or(25);
    let use_ojad = args.iter().any(|a| a == "--ojad");
    args.retain(|a| a != "--ojad");
    let pack = Pack::open(&path).unwrap_or_else(|e| {
        eprintln!("{}: {e}", path.display());
        std::process::exit(1);
    });
    let report = &pack.meta().pitch;
    println!("JA pitch accent import audit");
    println!(
        "  UniDic: {}",
        serde_json::to_string(&report.unidic).unwrap_or_default()
    );
    println!(
        "  Kanjium: {}",
        serde_json::to_string(&report.kanjium).unwrap_or_default()
    );
    let a = &report.audit;
    println!(
        "  total ambiguous same-reading buckets: {}",
        a.total_ambiguous
    );
    println!("  Kanjium-only buckets: {}", a.kanjium_only);
    println!(
        "  suspicious UniDic multi-lemma buckets: {}",
        a.suspicious_unidic_multi_lemma
    );
    println!(
        "  UniDic single-lemma multi-variant buckets: {}",
        a.unidic_single_lemma_multi_variant
    );
    println!("\nSample suspicious UniDic buckets");
    for s in a.samples.iter().take(limit) {
        println!("  {}", serde_json::to_string(s).unwrap_or_default());
        if use_ojad {
            let local = LocalPitch {
                canonical_form: Some(s.canonical_form.clone()),
                canonical_reading: Some(s.canonical_reading.clone()),
                display_reading: Some(s.display_reading.clone()),
                accent_numbers: s.accents.clone(),
            };
            println!("    OJAD: {}", check(&local));
        }
    }
    for term in &args {
        println!("\nFocused rows for {term}");
        for e in pack.lookup(term) {
            for p in &e.pitch {
                println!(
                    "  {} {}【{}】 drop {} of {} ({:?}, {:?}, form {})",
                    e.id,
                    e.headword(),
                    p.reading,
                    p.drop,
                    p.mora,
                    p.pattern,
                    p.source,
                    p.form
                );
            }
            if use_ojad && !e.pitch.is_empty() {
                let local = LocalPitch {
                    canonical_form: Some(e.headword().to_string()),
                    canonical_reading: Some(e.first_reading().to_string()),
                    display_reading: e.pitch.first().map(|p| p.reading.clone()),
                    accent_numbers: e.pitch.iter().map(|p| p.drop).collect(),
                };
                println!("    OJAD: {}", check(&local));
            }
        }
    }
}
