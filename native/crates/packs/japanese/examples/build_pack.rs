//! Builds the Japanese pack from its sources.
//!
//! ```sh
//! cargo run --release -p pack_japanese --example build_pack -- <resources dir> [out file]
//!     [--kana-svgs <animCJK svgsJaKana dir>] [--kana-version <commit>] [--tatoeba <jpn-eng.tsv>]
//! ```
//!
//! `<resources dir>` has remlang's `assets/resources` layout (see
//! `Sources::from_resources`). The output defaults to `pack_japanese::default_path()`.

use std::path::PathBuf;

fn main() {
    let mut args = std::env::args().skip(1);
    let mut positional = Vec::new();
    let mut kana = None;
    let mut kana_version = None;
    let mut tatoeba = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--kana-svgs" => kana = args.next().map(PathBuf::from),
            "--kana-version" => kana_version = args.next(),
            "--tatoeba" => tatoeba = args.next().map(PathBuf::from),
            _ => positional.push(PathBuf::from(a)),
        }
    }
    let Some(resources) = positional.first() else {
        eprintln!(
            "usage: build_pack <resources dir> [out file] [--kana-svgs dir] [--kana-version rev] [--tatoeba file]"
        );
        std::process::exit(2);
    };
    let out = positional
        .get(1)
        .cloned()
        .unwrap_or_else(pack_japanese::default_path);
    let mut sources =
        pack_japanese::builder::Sources::from_resources(resources).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(1);
        });
    if kana.is_some() {
        sources.kana_svgs = kana;
    }
    sources.kana_version = kana_version;
    if tatoeba.is_some() {
        sources.tatoeba = tatoeba;
    }
    match pack_japanese::builder::build(&sources, &out, &mut |line| eprintln!("{line}")) {
        Ok(report) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&report.meta).unwrap_or_default()
            );
            println!(
                "wrote {} ({:.1} MB) in {:.1} s",
                out.display(),
                report.bytes as f64 / 1e6,
                report.seconds
            );
        }
        Err(e) => {
            eprintln!("build failed: {e}");
            std::process::exit(1);
        }
    }
}
