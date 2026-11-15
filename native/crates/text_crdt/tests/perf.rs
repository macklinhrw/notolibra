//! Timings for docs/note-merging.md (Native app → Cost), on a 210 KB note
//! as in Electron's table:
//!
//! ```sh
//! cargo test -p text_crdt --release --test perf -- --ignored --nocapture
//! ```

use std::time::Instant;
use text_crdt::{Edit, FileText};

/// About 210 KB of Markdown: headings, paragraphs, lists and a table.
fn note() -> String {
    let mut text = String::new();
    let mut i = 0;
    while text.len() < 210_000 {
        text.push_str(&format!("## Day {i}\n\nPractised the passage in bars {i}–{}, slower than before; the left hand still rushes the run.\n\n- [ ] Scales in thirds\n- [x] Arpeggios, hands separately\n- Review [[Practice log]] and #piano notes\n\n| Piece | Tempo | Notes |\n| --- | --- | --- |\n| Étude {i} | 72 | evenness |\n\n", i + 4));
        i += 1;
    }
    text
}

fn per(total: std::time::Duration, count: usize) -> f64 {
    total.as_secs_f64() * 1000. / count as f64
}

#[test]
#[ignore]
fn measure() {
    let text = note();
    println!("note: {} bytes", text.len());
    let started = Instant::now();
    let mut file = FileText::new(42, &text);
    println!("open: {:.2} ms", started.elapsed().as_secs_f64() * 1000.);

    // Typing with exact edits: 2,000 keys at a caret in the middle, a
    // Backspace after every tenth, as an editor reports them.
    let mut caret = text.len() / 2;
    while !text.is_char_boundary(caret) {
        caret -= 1;
    }
    let keys = 2000;
    let started = Instant::now();
    for k in 0..keys {
        if k % 10 == 9 {
            file.edit(&[Edit { start: caret - 1, end: caret, text: String::new() }]);
            caret -= 1;
        } else {
            file.edit(&[Edit { start: caret, end: caret, text: "x".into() }]);
            caret += 1;
        }
    }
    println!("typing with exact edits: {:.4} ms a keystroke ({keys} keys)", per(started.elapsed(), keys));

    // The same through `edit_step`, as the editors type now: each key's ops
    // remembered under its undo history step.
    let mut stepped = file.clone();
    let mut at = caret;
    let started = Instant::now();
    for k in 0..keys {
        stepped.edit_step(&[Edit { start: at, end: at, text: "s".into() }], 1_000_000 + k as u64);
        at += 1;
    }
    println!("typing with exact edits and undo steps: {:.4} ms a keystroke ({keys} keys)", per(started.elapsed(), keys));
    // Undoing and redoing a 50-key step through the CRDT.
    let steps: Vec<u64> = (1_000_000 + keys as u64 - 50..1_000_000 + keys as u64).collect();
    let started = Instant::now();
    stepped.undo_steps(&steps, true).expect("known steps");
    let undo = started.elapsed();
    let started = Instant::now();
    stepped.undo_steps(&steps, false).expect("known steps");
    println!("undoing a 50-key step: {:.3} ms, redoing it: {:.3} ms", undo.as_secs_f64() * 1000., started.elapsed().as_secs_f64() * 1000.);

    // Typing through a diff (an editor that only gives its new text).
    let mut draft = file.text().to_owned();
    let keys = 300;
    let started = Instant::now();
    for _ in 0..keys {
        draft.insert(caret, 'y');
        caret += 1;
        file.edit_text(&draft);
    }
    println!("typing through a diff: {:.3} ms a keystroke ({keys} keys)", per(started.elapsed(), keys));
    assert_eq!(file.text(), draft);

    // A disk change merging into those unsaved edits: an agent rewrites a
    // heading near the top, adds a line in the middle and appends at the end.
    let disk =
        text.replacen("## Day 3\n", "## Day 3 (reviewed)\n", 1).replacen("## Day 400\n", "## Day 400\n\nA line from the agent.\n", 1)
            + "\nAppended by the agent.\n";
    let rounds = 20;
    let mut total = std::time::Duration::ZERO;
    for round in 0..rounds {
        let mut copy = file.clone();
        let disk = if round % 2 == 0 { disk.clone() } else { disk.replace("agent", "assistant") };
        let started = Instant::now();
        let change = copy.ingest(&disk);
        total += started.elapsed();
        assert!(!change.is_empty());
        assert!(copy.text().contains("(reviewed)") && copy.text().contains(&"x".repeat(9)));
    }
    println!("merging a disk change: {:.2} ms ({rounds} merges)", per(total, rounds));

    // Saving: the disk replica takes the draft's ops.
    let started = Instant::now();
    let (mark, written) = (file.mark(), file.text().to_owned());
    file.saved(mark, &written);
    println!("saving (the disk replica takes the ops): {:.2} ms", started.elapsed().as_secs_f64() * 1000.);
    println!("fragments after {} edits: {}", 2300, file.buffer().fragment_count());
}
