//! Editors undo through the CRDT's own undo (docs/note-merging.md, Native app
//! → Undo and naming): undoing flips the replica's own ops instead of making
//! new ones, so the characters keep their identity and a later disk change
//! lands where it should.

use text_crdt::{Edit, FileText, TextBuffer};

fn edit(start: usize, end: usize, text: &str) -> Edit {
    Edit { start, end, text: text.into() }
}

/// An editor's undo of the edits it made at `step`, through the CRDT. (Until
/// October 30, 2026 the editors made the inverse edits as new ops, which is
/// what made the first test below fail.)
fn undo(file: &mut FileText, step: u64) {
    file.undo_steps(&[step], true).expect("the step is known");
}

fn redo(file: &mut FileText, step: u64) {
    file.undo_steps(&[step], false).expect("the step is known");
}

#[test]
fn text_deleted_and_restored_by_undo_takes_a_disk_change_in_place() {
    let disk = "alpha beta gamma\n";
    let mut file = FileText::new(7, disk);
    // The draft differs elsewhere: typing at the end.
    file.edit_step(&[edit(16, 16, " delta")], 1);
    // "beta " deleted, then undone.
    file.edit_step(&[edit(6, 11, "")], 2);
    undo(&mut file, 2);
    assert_eq!(file.text(), "alpha beta gamma delta\n");
    // Meanwhile the file's "beta" became "BETA".
    file.ingest("alpha BETA gamma\n");
    assert_eq!(file.text(), "alpha BETA gamma delta\n");
}

#[test]
fn undo_after_a_disk_change_keeps_the_disk_change_and_redo_puts_the_edit_back() {
    let mut file = FileText::new(7, "one two three\n");
    file.edit_step(&[edit(4, 7, "TWO")], 1);
    file.edit_step(&[edit(13, 13, "!")], 2);
    assert_eq!(file.text(), "one TWO three!\n");
    // Another program edits around the typing.
    file.ingest("zero one two three four\n");
    assert_eq!(file.text(), "zero one TWO three! four\n");
    undo(&mut file, 2);
    assert_eq!(file.text(), "zero one TWO three four\n");
    undo(&mut file, 1);
    assert_eq!(file.text(), "zero one two three four\n");
    redo(&mut file, 1);
    assert_eq!(file.text(), "zero one TWO three four\n");
    redo(&mut file, 2);
    assert_eq!(file.text(), "zero one TWO three! four\n");
    // Undoing twice is still one undo.
    undo(&mut file, 2);
    undo(&mut file, 2);
    assert_eq!(file.text(), "zero one TWO three four\n");
    // And it saves: the disk replica takes the undo ops.
    let mark = file.mark();
    let written = file.text().to_owned();
    file.saved(mark, &written);
    assert_eq!(file.disk_text(), written);
}

#[test]
fn undo_takes_back_only_its_own_steps() {
    let mut file = FileText::new(7, "abc\n");
    // Two views share the draft: steps 1 and 2 are one view's, 3 the other's.
    file.edit_step(&[edit(3, 3, "1")], 1);
    file.edit_step(&[edit(0, 0, "X")], 3);
    file.edit_step(&[edit(5, 5, "2")], 2);
    assert_eq!(file.text(), "Xabc12\n");
    file.undo_steps(&[1, 2], true).unwrap();
    assert_eq!(file.text(), "Xabc\n");
}

#[test]
fn unknown_steps_and_started_afresh_replicas_ask_for_new_ops() {
    let mut file = FileText::new(7, "abc\n");
    assert!(file.undo_steps(&[9], true).is_none());
    file.edit_step(&[edit(0, 0, "x")], 1);
    file.restart("abc\n", "xabc\n");
    // The step named characters the new replicas don't have.
    assert!(file.undo_steps(&[1], true).is_none());
    assert_eq!(file.text(), "xabc\n");
}

/// Replicas exchanging edits and undos converge, in any order of delivery.
#[test]
fn undos_through_the_crdt_converge_across_replicas() {
    for seed in 0..200u64 {
        let mut state = seed * 7919 + 13;
        let mut random = move |n: usize| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((state >> 33) as usize) % n.max(1)
        };
        let mut replicas: Vec<TextBuffer> = (1..=3).map(TextBuffer::new).collect();
        // A relay: every op in the order made; each replica reads it at its own pace.
        let mut log: Vec<text_crdt::Op> = Vec::new();
        let mut applied = vec![0usize; 3];
        let mut done: Vec<Vec<Vec<text_crdt::Id>>> = vec![Vec::new(); 3];
        let mut undone: Vec<Vec<Vec<text_crdt::Id>>> = vec![Vec::new(); 3];
        for _ in 0..60 {
            let r = random(3);
            let change = match random(5) {
                0 if !done[r].is_empty() => {
                    let ids = done[r].pop().unwrap();
                    let change = replicas[r].set_undone(&ids, true);
                    undone[r].push(ids);
                    change
                }
                1 if !undone[r].is_empty() => {
                    let ids = undone[r].pop().unwrap();
                    let change = replicas[r].set_undone(&ids, false);
                    done[r].push(ids);
                    change
                }
                2 => {
                    // Deliver the next few ops from the relay.
                    let end = (applied[r] + 1 + random(4)).min(log.len());
                    replicas[r].apply(&log[applied[r]..end]);
                    applied[r] = end;
                    continue;
                }
                _ => {
                    let current = replicas[r].text();
                    let snap = |mut at: usize| {
                        while !current.is_char_boundary(at) {
                            at -= 1;
                        }
                        at
                    };
                    let len = current.len();
                    let start = snap(random(len + 1));
                    let end = snap((start + random(3)).min(len)).max(start);
                    let text = ["a", "bc", "", "é"][random(4)];
                    if start == end && text.is_empty() {
                        continue;
                    }
                    let change = replicas[r].edit(&[edit(start, end, text)]);
                    done[r].push(change.ops.iter().map(text_crdt::Op::id).collect());
                    undone[r].clear();
                    change
                }
            };
            // Its own ops come back from the relay later, and are skipped.
            log.extend(change.ops);
        }
        for r in 0..3 {
            replicas[r].apply(&log[applied[r]..]);
        }
        let text = replicas[0].text();
        assert!(replicas.iter().all(|replica| replica.text() == text), "seed {seed}");
    }
}
