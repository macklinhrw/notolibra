//! Runs the `stroke` review's matching over every character in the pack:
//! each stroke drawn along its own median (shifted and wobbling a little, as
//! a hand does) must be correct, drawn reversed must be backwards, another
//! stroke drawn in its place should not be, and the time to judge a stroke
//! is printed.
//!
//! ```sh
//! cargo run --release -p pack_japanese --example stroke_check -- [--pack <file>]
//! ```

use pack_japanese::stroke::{Glyph, Miss, Quiz, Tolerance, Verdict, judge, resample};
use std::collections::BTreeMap;
use std::time::Instant;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut path = pack_japanese::default_path();
    if let Some(i) = args.iter().position(|a| a == "--pack") {
        path = args.remove(i + 1).into();
        args.remove(i);
    }
    let pack = pack_japanese::Pack::open(&path).unwrap_or_else(|e| {
        eprintln!("{}: {e}", path.display());
        std::process::exit(1);
    });
    let tol = Tolerance::default();
    let (mut chars, mut strokes, mut correct, mut reversed, mut backwards) = (0, 0, 0, 0, 0);
    let mut wrong: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut times = Vec::new();
    let mut parse = Vec::new();
    let mut short: BTreeMap<u32, usize> = BTreeMap::new();
    let (mut swapped, mut swap_accepted, mut foreign, mut foreign_accepted) = (0, Vec::new(), 0, 0);
    let mut all: Vec<Glyph> = Vec::new();
    let mut hasty_correct = 0;
    for cp in 0x3040u32..0xA000 {
        let Some(ch) = char::from_u32(cp) else {
            continue;
        };
        let Some(k) = pack.kanji(ch) else { continue };
        if k.strokes.is_empty() {
            continue;
        }
        chars += 1;
        let t = Instant::now();
        let glyph = Glyph::new(&k.strokes);
        parse.push(t.elapsed().as_secs_f64() * 1e3);
        let mut quiz = Quiz::new(glyph.clone());
        all.push(glyph.clone());
        for (i, s) in glyph.strokes.iter().enumerate() {
            strokes += 1;
            let hand: Vec<[f32; 2]> = resample(&s.median, 40)
                .iter()
                .enumerate()
                .map(|(n, p)| {
                    [
                        p[0] + 25. + 12. * (n as f32 * 0.35).sin(),
                        p[1] - 20. + 12. * (n as f32 * 0.5).cos(),
                    ]
                })
                .collect();
            let t = Instant::now();
            let v = judge(&glyph, i, &hand, &tol);
            times.push(t.elapsed().as_secs_f64() * 1e3);
            if v == Verdict::Correct {
                correct += 1;
            } else {
                wrong
                    .entry(format!("{v:?}"))
                    .or_default()
                    .push(format!("{ch}{}", i + 1));
                *short.entry((s.length / 100.) as u32).or_default() += 1;
            }
            // A hastier hand: 60 units off, wobbling 20.
            let hasty: Vec<[f32; 2]> = resample(&s.median, 40)
                .iter()
                .enumerate()
                .map(|(n, p)| {
                    [
                        p[0] - 40. + 20. * (n as f32 * 0.35).sin(),
                        p[1] + 45. + 20. * (n as f32 * 0.5).cos(),
                    ]
                })
                .collect();
            if judge(&glyph, i, &hasty, &tol) == Verdict::Correct {
                hasty_correct += 1;
            }
            // Reversed, for strokes long enough to have a way.
            if s.length > 150. {
                reversed += 1;
                let mut back = hand.clone();
                back.reverse();
                if judge(&glyph, i, &back, &tol) == Verdict::Wrong(Miss::Backwards) {
                    backwards += 1;
                }
            }
            // The next stroke drawn instead of this one.
            if let Some(after) = glyph.strokes.get(i + 1) {
                swapped += 1;
                let v = judge(&glyph, i, &resample(&after.median, 40), &tol);
                if v == Verdict::Correct {
                    swap_accepted.push(format!("{ch}{}", i + 1));
                }
            }
            quiz.submit(&resample(&s.median, 40));
        }
    }
    // A far character's stroke of the same number (2,000 characters on, so
    // rarely one sharing a component).
    for (k, glyph) in all.iter().enumerate() {
        let other = &all[(k + 2000) % all.len()];
        for i in 0..glyph.len().min(other.len()) {
            foreign += 1;
            if judge(glyph, i, &resample(&other.strokes[i].median, 40), &tol) == Verdict::Correct {
                foreign_accepted += 1;
            }
        }
    }
    let pct = |a: usize, b: usize| 100. * a as f64 / b.max(1) as f64;
    times.sort_by(f64::total_cmp);
    parse.sort_by(f64::total_cmp);
    let q = |v: &[f64], f: f64| v[((v.len() - 1) as f64 * f) as usize];
    println!("characters {chars}, strokes {strokes}");
    println!(
        "drawn along the median: {correct} correct ({:.2}%)",
        pct(correct, strokes)
    );
    println!(
        "drawn hastier (60 units off, wobbling 20): {hasty_correct} correct ({:.2}%)",
        pct(hasty_correct, strokes)
    );
    println!(
        "reversed (strokes over 150 units): {backwards} of {reversed} backwards ({:.2}%)",
        pct(backwards, reversed)
    );
    for (v, list) in &wrong {
        println!(
            "  {v}: {} e.g. {}",
            list.len(),
            list.iter().take(12).cloned().collect::<Vec<_>>().join(" ")
        );
    }
    println!(
        "the next stroke drawn instead: {} of {swapped} accepted ({:.2}%), e.g. {}",
        swap_accepted.len(),
        pct(swap_accepted.len(), swapped),
        swap_accepted
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join(" ")
    );
    println!(
        "a far character's stroke drawn instead: {foreign_accepted} of {foreign} accepted ({:.2}%)",
        pct(foreign_accepted, foreign)
    );
    println!("misses by median length (100s): {short:?}");
    println!(
        "judge a stroke: median {:.3} ms, p99 {:.3} ms, worst {:.3} ms",
        q(&times, 0.5),
        q(&times, 0.99),
        q(&times, 1.)
    );
    println!(
        "read a character's outlines: median {:.3} ms, worst {:.3} ms",
        q(&parse, 0.5),
        q(&parse, 1.)
    );
}
