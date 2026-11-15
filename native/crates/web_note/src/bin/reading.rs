//! `reading build` and `reading check`: JSON on stdin, JSON on stdout
//! (`scripts/learn/readings.mjs` drives it; docs/learn-readings.md).
//!
//! - `build`: a source note's pages, as the Save page script read their
//!   snapshots ([`web_note::reading::BuildInput`]), to the note's text, the
//!   pictures to store and the problems found.
//! - `check`: `{name, note, inbound}` to the problems a note has.

use std::io::Read;

use web_note::reading::{BuildInput, Inbound, build, check_text};

#[derive(serde::Deserialize)]
struct CheckInput {
    note: String,
    #[serde(default)]
    inbound: Vec<Inbound>,
}

fn main() {
    let command = std::env::args().nth(1).unwrap_or_default();
    let mut input = String::new();
    if let Err(error) = std::io::stdin().read_to_string(&mut input) {
        eprintln!("reading: couldn't read the input: {error}");
        std::process::exit(2);
    }
    let output = match command.as_str() {
        "build" => match serde_json::from_str::<BuildInput>(&input) {
            Ok(input) => serde_json::to_string(&build(&input)),
            Err(error) => fail(&format!("the build input isn't valid: {error}")),
        },
        "check" => match serde_json::from_str::<CheckInput>(&input) {
            Ok(input) => serde_json::to_string(
                &serde_json::json!({ "problems": check_text(&input.note, &input.inbound), "link_fixes": web_note::reading::link_fixes(&input.note, &input.inbound) }),
            ),
            Err(error) => fail(&format!("the check input isn't valid: {error}")),
        },
        _ => fail("usage: reading build|check < input.json (docs/learn-readings.md)"),
    };
    println!("{}", output.expect("the output serializes"));
}

fn fail(message: &str) -> ! {
    eprintln!("reading: {message}");
    std::process::exit(2);
}
