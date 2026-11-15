//! A generated course the size and shape of a real language course (Macklin's
//! TOBIRA course, November 5, 2026: 392 skills, 88 decks, 3,325 cards, 1,531
//! references to cards in other decks, about 11,000 reviews), made of
//! made-up words, for the Learn check's frame budgets (`check_perf`) and
//! `NOTOLIBRA_LEARN_PERF=generate`.
//!
//! - **Skills:** 29 units, each a "Follow" skill (requiring the unit before's
//!   tasks), its patterns (requiring the Follow skill) and a "Do the tasks"
//!   skill requiring every pattern of the unit; all in the lesson's sequence,
//!   each with one reading in a PDF.
//! - **Decks:** three a unit (words, characters, character words) and one
//!   more; words have four reviews, the others three; every card is taught
//!   at a page of the book; the character-word decks reference earlier
//!   units' words (`## [[id]]`). No schedules: nothing reviewed yet.
//! - **A placement** over the first [`PLACED`] skills, as TOBIRA's (its
//!   lessons 1–8), a question each: the queue asks every atom for the
//!   checks covering it, and the real course's placement made that the
//!   course page's cost in the development build (November 5, 2026).

use std::path::Path;

pub const UNITS: usize = 29;
pub const SKILLS: usize = 392;
pub const DECKS: usize = 88;
pub const CARDS: usize = 3325;
pub const REFERENCES: usize = 1531;
/// Skills the placement covers.
pub const PLACED: usize = 28;

fn skill_note(title: &str, lesson: &str, requires: &[String], page: usize) -> String {
    let requires = requires.iter().map(|r| format!("\"[[{r}]]\"")).collect::<Vec<_>>().join(", ");
    format!(
        "---\ntype: skill-atom\nlesson: \"[[{lesson}]]\"\nbloom: apply\nrequires: [{requires}]\nstability: null\ndifficulty: null\nstability_fast: null\nlast_review: null\ndue: null\nreps: 0\nlapses: 0\n\"knowledge\": \"procedure\"\ncontent:\n  - kind: \"reading\"\n    source: \"[[Big course book.pdf]]\"\n    range: \"pp. {page}–{}\"\n    minutes: 30\n    how: \"read and do the exercises\"\n---\n# {title}\n\nUse it in speech and writing.\n",
        page + 4
    )
}

/// Writes the course into `vault` as `Learning/<title>/`; its note's path.
pub fn write(vault: &Path, title: &str) -> String {
    let folder = vault.join("Learning").join(title);
    let skills_dir = folder.join("Atoms/Skills");
    let decks_dir = folder.join("Atoms/Decks");
    let _ = std::fs::create_dir_all(&skills_dir);
    let _ = std::fs::create_dir_all(&decks_dir);
    // Skills: per unit, Follow, patterns, then Do the tasks.
    let mut sequence: Vec<String> = Vec::new();
    let mut follows: Vec<String> = Vec::new();
    let mut made = 0;
    for u in 0..UNITS {
        // 13 a unit, 14 in the first ones: 392 in all.
        let patterns = if u < SKILLS - UNITS * 13 { 12 } else { 11 };
        let follow = format!("Follow the words of unit {}", u + 1);
        let before = (u > 0).then(|| vec![format!("Do the tasks of unit {u}")]).unwrap_or_default();
        let page = 10 + u * 20;
        let _ = std::fs::write(skills_dir.join(format!("{follow}.md")), skill_note(&follow, title, &before, page));
        sequence.push(follow.clone());
        follows.push(follow.clone());
        let mut unit = Vec::new();
        for k in 0..patterns {
            let name = format!("Use pattern {}.{} (made-up particle)", u + 1, k + 1);
            let _ =
                std::fs::write(skills_dir.join(format!("{name}.md")), skill_note(&name, title, std::slice::from_ref(&follow), page + k));
            sequence.push(name.clone());
            unit.push(name);
        }
        let tasks = format!("Do the tasks of unit {}", u + 1);
        let mut requires = vec![follow.clone()];
        requires.extend(unit);
        let _ = std::fs::write(skills_dir.join(format!("{tasks}.md")), skill_note(&tasks, title, &requires, page + 16));
        sequence.push(tasks);
        made += patterns + 2;
    }
    debug_assert_eq!(made, SKILLS);
    // The placement, over the first skills in the sequence.
    let quizzes = folder.join("Atoms/Quizzes");
    let _ = std::fs::create_dir_all(&quizzes);
    let placed: Vec<String> = sequence.iter().take(PLACED).map(|s| format!("\"[[{s}]]\"")).collect();
    let mut placement = format!(
        "---\ntype: test-atom\nlesson: \"[[{title}]]\"\nkind: placement\ntests: [{}]\nstatus: pending\nstarted: null\ntaken: null\nscore: null\n\"start\": \"middle\"\n---\n# Placement units 1–2\n",
        placed.join(", ")
    );
    for (q, skill) in sequence.iter().take(PLACED).enumerate() {
        placement.push_str(&format!("\n## Question {}\n\n- type: multiple-choice\n- objective: [[{skill}]]\n- bloom: apply\n- difficulty: 3\n- time: 1m\n\nWhich made-up sentence uses it?\n\n- [x] ご{q}の1 です。\n- [ ] ご{q}の2 です。\n", q + 1));
    }
    let _ = std::fs::write(quizzes.join("Placement units 1–2.md"), placement);
    // Decks: words (4 reviews), characters and character words (3).
    let reviews4 = "reviews:\n  - name: recognition\n    front: [word]\n    back: [reading, meaning]\n  - name: reading\n    front: [word]\n    back: [reading]\n  - name: production\n    front: [meaning]\n    back: [word, reading]\n  - name: listening\n    front: [reading]\n    back: [word, meaning]\n";
    let reviews3 = "reviews:\n  - name: recognition\n    front: [word]\n    back: [reading, meaning]\n  - name: reading\n    front: [word]\n    back: [reading]\n  - name: production\n    front: [meaning]\n    back: [word, reading]\n";
    let mut word_ids: Vec<Vec<String>> = Vec::new();
    let mut cards = 0;
    let mut references = 0;
    for d in 0..DECKS {
        let u = (d / 3).min(UNITS - 1);
        let kind = if d == DECKS - 1 { 3 } else { d % 3 };
        let name = match kind {
            0 => format!("Unit {} words", u + 1),
            1 => format!("Unit {} characters", u + 1),
            2 => format!("Unit {} character words", u + 1),
            _ => "Expressions".to_owned(),
        };
        let reviews = if kind == 0 { reviews4 } else { reviews3 };
        // 3,325 cards over 88 decks: 37 or 38 each.
        let count = CARDS / DECKS + usize::from(d < CARDS % DECKS);
        let mut body = format!("---\ntype: memory-deck\nlesson: \"[[{title}]]\"\nrequires: []\nfields: [reading, meaning]\n{reviews}---\n");
        let mut ids = Vec::new();
        for c in 0..count {
            let id = format!("gen-{d}-{c}");
            body.push_str(&format!("\n## 語{d}の{c}\nid: {id}\nreading: ご{d}の{c}\nmeaning: made-up word {c} of deck {d}\ntaught_in: \"[[Big course book.pdf#page={}]]\"\n", 10 + u * 20 + c % 16));
            ids.push(id);
            cards += 1;
        }
        // References to earlier units' words, 1,531 in all.
        if kind == 2 || kind == 3 {
            let want = REFERENCES / 30 + usize::from(d / 3 < REFERENCES % 30);
            for r in 0..want {
                let Some(words) = word_ids.get(r % word_ids.len().max(1)) else { break };
                let id = &words[(r * 7 + d) % words.len()];
                body.push_str(&format!("\n## [[{id}]]\ntaught_in: \"[[Big course book.pdf#page={}]]\"\n", 10 + u * 20 + r % 16));
                references += 1;
            }
        }
        if kind == 0 {
            word_ids.push(ids);
        }
        let _ = std::fs::write(decks_dir.join(format!("{name}.md")), body);
    }
    debug_assert_eq!(cards, CARDS);
    log::info!("learn: generated course {title}: {SKILLS} skills, {DECKS} decks, {cards} cards, {references} references");
    let quoted: Vec<String> = sequence.iter().map(|s| format!("\"[[{s}]]\"")).collect();
    let note = format!(
        "---\ntype: lesson\ngoal: \"A generated course the size of a real language course\"\nstatus: planning\ncreated: 2026-11-05\nminutes_per_day: 30\nnew_per_day: 10\nreviews_per_day: 100\nset_by: {{}}\nmastery_threshold: 0.8\nsequence: [{}]\nstage: \"curriculum\"\n---\n# {title}\n\nA generated course.\n",
        quoted.join(",")
    );
    let path = format!("Learning/{title}/{title}.md");
    let _ = std::fs::write(vault.join(&path), note);
    path
}
