//! Phonemes for each line of stdin, one line out per line in (for comparing
//! with misaki-lite in JavaScript; see README.md, Read aloud).
use std::io::BufRead as _;

fn main() {
    let phonemizer = tts::phonemes::Phonemizer::new();
    for line in std::io::stdin().lock().lines() {
        println!("{}", phonemizer.phonemize(&line.unwrap()));
    }
}
