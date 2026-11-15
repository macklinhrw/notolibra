//! The Electron app's `tests/note-replica.test.ts`: the word and character
//! diffs, merging disk changes into a draft, saving, forced texts, and
//! collaborators converging.

use text_crdt::{DiffOptions, Edit, FileText, apply_edits, diff_text, merge3};

const BASE: &str = "# Plan\n\nIntro line.\n\n- first\n- second\n\nClosing words.\n";

/// A draft with unsaved edits: `type_` is what an editor reporting only its
/// new text does.
fn editing(text: &str) -> FileText {
    FileText::new(7, text)
}

fn type_(file: &mut FileText, after: &str) {
    file.edit_text(after);
}

/// The draft after a disk change, or `None` when the disk replica already had it.
fn ingest(file: &mut FileText, disk: &str) -> Option<String> {
    let change = file.ingest(disk);
    (!change.is_empty()).then(|| file.text().to_owned())
}

fn edit(start: usize, end: usize, text: &str) -> Edit {
    Edit { start, end, text: text.into() }
}

#[test]
fn diff_reproduces_the_target_with_small_separate_edits() {
    let mut seed: u64 = 11;
    let mut random = || {
        seed = (seed * 1103515245 + 12345) % 2147483648;
        seed as f64 / 2147483648.
    };
    let chars = ['a', 'b', ' ', '\n', '#', '-'];
    for _ in 0..2000 {
        let mut a = String::new();
        let n = random() * 80.;
        while (a.len() as f64) < n {
            a.push(chars[(random() * 6.) as usize]);
        }
        let mut b: Vec<char> = a.chars().collect();
        let changes = random() * 6.;
        let mut j = 0.;
        while j < changes {
            let at = (random() * (b.len() + 1) as f64) as usize;
            let insert: Vec<char> =
                if random() < 0.6 { vec![chars[(random() * 6.) as usize], chars[(random() * 6.) as usize]] } else { vec![] };
            let cut = (at + (random() * 3.) as usize).min(b.len());
            b.splice(at..cut, insert);
            j += 1.;
        }
        let b: String = b.into_iter().collect();
        for words in [false, true] {
            let edits = diff_text(&a, &b, DiffOptions { words, ..DiffOptions::default() });
            assert_eq!(apply_edits(&a, &edits), b);
            for k in 1..edits.len() {
                assert!(edits[k].start >= edits[k - 1].end);
            }
        }
    }
}

#[test]
fn merges_keep_unsaved_edits_and_take_changes_elsewhere_in_the_file() {
    let mut file = editing(BASE);
    type_(&mut file, &BASE.replace("Closing words.", "Closing words, typed here."));
    let merged = ingest(&mut file, &BASE.replace("Intro line.", "Intro line, rewritten by the agent."));
    assert_eq!(
        merged.as_deref(),
        Some(
            BASE.replace("Intro line.", "Intro line, rewritten by the agent.")
                .replace("Closing words.", "Closing words, typed here.")
                .as_str()
        )
    );
    assert!(file.has_unsaved());
}

#[test]
fn merges_edits_on_the_same_line_when_they_touch_different_words() {
    let mut file = editing("the quick brown fox\n");
    type_(&mut file, "the quick red fox\n");
    assert_eq!(ingest(&mut file, "the slow brown fox\n").as_deref(), Some("the slow red fox\n"));
}

#[test]
fn keeps_both_sides_text_when_both_changed_the_same_words() {
    let mut file = editing(BASE);
    type_(&mut file, &BASE.replace("- second", "- second, by me"));
    let merged = ingest(&mut file, &BASE.replace("- second", "- second, by the agent"));
    assert_eq!(merged.as_deref(), Some(BASE.replace("- second", "- second, by me, by the agent").as_str()));
}

#[test]
fn keeps_text_written_inside_text_the_other_side_deleted_whichever_side_did_what() {
    let merged = "# Plan\n\nIntro line.\n\n (edited)\nClosing words.\n";
    let mut file = editing(BASE);
    type_(&mut file, &BASE.replace("- first\n- second\n", ""));
    assert_eq!(ingest(&mut file, &BASE.replace("- first", "- first (edited)")).as_deref(), Some(merged));
    let mut other = editing(BASE);
    type_(&mut other, &BASE.replace("- first", "- first (edited)"));
    assert_eq!(ingest(&mut other, &BASE.replace("- first\n- second\n", "")).as_deref(), Some(merged));
}

#[test]
fn keeps_an_edit_typed_beside_a_word_the_disk_replaced() {
    let mut file = editing("Second paragraph.\n");
    // Typed right after "Second", as the editor reports it.
    file.edit(&[edit(6, 6, " (mine)")]);
    assert_eq!(ingest(&mut file, "Third paragraph.\n").as_deref(), Some("Third (mine) paragraph.\n"));
}

#[test]
fn keeps_both_insertions_at_the_same_place_in_an_order_every_replica_agrees_on() {
    let mut file = editing("a\n");
    type_(&mut file, "a\nmine\n");
    assert_eq!(ingest(&mut file, "a\ntheirs\n").as_deref(), Some("a\nmine\ntheirs\n"));
}

#[test]
fn combines_two_deletions_of_the_same_text() {
    let mut file = editing(BASE);
    type_(&mut file, &BASE.replace("Intro line.\n\n", ""));
    let disk = BASE.replace("Intro line.\n\n- first\n", "");
    assert_eq!(ingest(&mut file, &disk).as_deref(), Some(disk.as_str()));
}

#[test]
fn takes_a_disk_change_into_a_clean_draft_whole() {
    let mut file = editing(BASE);
    let disk = "completely\ndifferent\n";
    assert_eq!(ingest(&mut file, disk).as_deref(), Some(disk));
    assert!(!file.has_unsaved());
    assert!(file.ingest(disk).is_empty());
}

#[test]
fn saving_hands_saved_edits_to_the_disk_replica_keeping_edits_typed_during_the_write_unsaved() {
    let mut file = editing(BASE);
    type_(&mut file, &format!("{BASE}one\n"));
    let (mark, written) = (file.mark(), file.text().to_owned());
    type_(&mut file, &format!("{BASE}one\ntwo\n")); // typed while the write was in flight
    file.saved(mark, &written);
    assert!(file.has_unsaved());
    assert_eq!(file.disk_text(), written);
    // A later disk change near the saved text, not the new line, merges.
    let merged = ingest(&mut file, &written.replace("# Plan", "# Plan (agent)"));
    assert_eq!(merged.as_deref(), Some(format!("{BASE}one\ntwo\n").replace("# Plan", "# Plan (agent)").as_str()));
}

#[test]
fn saving_starts_over_from_the_written_text_if_the_replicas_ever_disagree_with_it() {
    let mut file = editing(BASE);
    type_(&mut file, &format!("{BASE}x"));
    let mark = file.mark();
    file.saved(mark, "something else");
    assert_eq!(file.text(), format!("{BASE}x"));
    assert!(file.ingest("something else").is_empty());
}

#[test]
fn forces_texts_from_outside_the_merge_such_as_a_rename_rewriting_links() {
    let mut file = editing("See [[Old]].\n");
    type_(&mut file, "See [[Old]]. Draft.\n");
    file.force("See [[New]].\n", "See [[New]]. Draft.\n");
    assert_eq!(file.text(), "See [[New]]. Draft.\n");
    assert_eq!(ingest(&mut file, "See [[New]].\nAgent line.\n").as_deref(), Some("See [[New]]. Draft.\nAgent line.\n"));
    file.force("fresh\n", "fresh\n");
    assert!(!file.has_unsaved());
    assert!(!file.dirty());
}

#[test]
fn exact_editor_edits_and_diffing_reach_the_same_text() {
    let mut exact = editing("Second paragraph.\n");
    exact.edit(&[edit(6, 6, " (mine)")]);
    let mut diffed = editing("Second paragraph.\n");
    diffed.edit_text("Second (mine) paragraph.\n");
    assert_eq!(exact.text(), diffed.text());
    // Several edits from one editor transaction (offsets in the text before it).
    exact.edit(&[edit(0, 0, "> "), edit(25, 25, "More.\n")]);
    assert_eq!(exact.text(), "> Second (mine) paragraph.\nMore.\n");
}

#[test]
fn converges_two_people_editing_one_note_and_a_disk_change_for_both() {
    let (mut alice, mut bob) = (FileText::new(101, BASE), FileText::new(202, BASE));
    let to_bob = alice.edit_text(&alice.text().replace("Intro line.", "Intro line, Alice.")).ops;
    let to_alice = bob.edit_text(&bob.text().replace("Closing words.", "Closing words, Bob.")).ops;
    bob.receive(&to_bob);
    alice.receive(&to_alice);
    assert_eq!(alice.text(), bob.text());
    assert!(alice.text().contains("Alice") && alice.text().contains("Bob"));
    // The owner's disk change reaches both.
    let disk = BASE.replace("# Plan", "# Plan v2");
    alice.ingest(&disk);
    bob.ingest(&disk);
    assert_eq!(alice.text(), bob.text());
    assert!(alice.text().starts_with("# Plan v2"));
}

#[test]
fn converges_whatever_order_concurrent_ops_arrive_in() {
    let (mut alice, mut bob) = (FileText::new(101, "ab"), FileText::new(202, "ab"));
    let from_alice = alice.edit_text("aXb").ops;
    let from_bob = bob.edit_text("aYb").ops;
    alice.receive(&from_bob);
    bob.receive(&from_alice);
    assert_eq!(alice.text(), bob.text());
    assert_eq!(alice.text().len(), 4);
}

#[test]
fn three_way_merges_keep_both_writers_changes() {
    let base = "---\ntags: [a]\n---\nBody line.\n";
    // A writer that read `base`, set a property and writes back, while the user typed.
    let theirs = "---\ntags: [a]\nchats: [x]\n---\nBody line.\n";
    let ours = "---\ntags: [a]\n---\nBody line, edited.\n";
    assert_eq!(merge3(base, ours, theirs), "---\ntags: [a]\nchats: [x]\n---\nBody line, edited.\n");
    assert_eq!(merge3(base, base, theirs), theirs);
    assert_eq!(merge3(base, ours, base), ours);
}

#[test]
fn multibyte_disk_changes_merge_at_character_boundaries() {
    let mut file = editing("café au lait\nnaïve 日本\n");
    file.edit(&[edit("café".len(), "café".len(), " ☕")]);
    let merged = ingest(&mut file, "café au lait\nnaïve 日本語\n");
    assert_eq!(merged.as_deref(), Some("café ☕ au lait\nnaïve 日本語\n"));
}

/// Random typing (several edits per transaction), saves (some with typing
/// during the write) and disk changes: a draft with nothing unsaved always
/// takes a disk change exactly, and saving always leaves the disk replica
/// with the written text.
#[test]
fn random_saves_and_disk_changes_keep_the_replicas_naming_the_same() {
    let mut seed: u64 = 7;
    let mut next = |n: usize| -> usize {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n.max(1) as u64) as usize
    };
    let pieces = ["a", "bc", "\n", " ", "é", "word", ", sys", ""];
    for round in 0..300 {
        let mut file = FileText::new(5 + round, "import os\n\ndef f():\n    return 1\n");
        for step in 0..60 {
            let text = file.text().to_owned();
            let boundary = |at: usize| {
                let mut at = at.min(text.len());
                while !text.is_char_boundary(at) {
                    at -= 1;
                }
                at
            };
            match next(6) {
                0 | 1 | 2 => {
                    let mut points: Vec<usize> = (0..1 + next(3) * 2).map(|_| boundary(next(text.len() + 1))).collect();
                    points.sort();
                    points.dedup();
                    let mut edits = Vec::new();
                    let mut i = 0;
                    while i < points.len() {
                        let end = if next(2) == 0 || i + 1 >= points.len() { points[i] } else { points[i + 1] };
                        edits.push(edit(points[i], end, pieces[next(pieces.len())]));
                        i += 2;
                    }
                    let edits: Vec<Edit> = edits.into_iter().filter(|e| !e.text.is_empty() || e.end > e.start).collect();
                    if !edits.is_empty() {
                        file.edit(&edits);
                    }
                }
                3 => {
                    let (mark, written) = (file.mark(), file.text().to_owned());
                    if next(2) == 0 {
                        let at = boundary(next(text.len() + 1));
                        file.edit(&[edit(at, at, "z")]);
                    }
                    file.saved(mark, &written);
                    assert_eq!(file.disk_text(), written, "round {round} step {step}");
                }
                _ => {
                    let disk = file.disk_text().to_owned();
                    let clean = file.text() == disk;
                    let mut changed = disk.clone();
                    let at = {
                        let mut at = next(changed.len() + 1);
                        while !changed.is_char_boundary(at) {
                            at -= 1;
                        }
                        at
                    };
                    changed.insert_str(at, pieces[next(pieces.len() - 1)]);
                    file.ingest(&changed);
                    assert_eq!(file.disk_text(), changed);
                    if clean {
                        assert_eq!(file.text(), changed, "round {round} step {step}: a clean draft takes the disk exactly");
                    }
                }
            }
        }
    }
}

#[test]
fn a_draft_reading_as_the_disk_takes_a_disk_change_exactly_even_after_undone_edits() {
    // A line moved down and back as new insertions (an editor's undo makes
    // new ops): the draft reads as the disk, but names the line anew.
    let disk = "import os\n\ndef f():\n    pass\n";
    let mut file = FileText::new(9, disk);
    file.edit(&[edit(0, 10, "")]);
    file.edit(&[edit(1, 1, "import os\n")]);
    file.edit(&[edit(1, 11, "")]);
    file.edit(&[edit(0, 0, "import os\n")]);
    assert_eq!(file.text(), disk);
    assert!(file.has_unsaved());
    let changed = disk.replacen("import os", "import os, sys", 1);
    file.ingest(&changed);
    assert_eq!(file.text(), changed);
    assert!(!file.has_unsaved());
}
