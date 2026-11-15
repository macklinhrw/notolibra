//! A lesson checker and placement writer for authoring lessons by hand
//! (outside the app, whose Learn tools run on its UI thread).
//!
//!     cargo run -p learn --example lesson_tool -- check <vault> "<Lesson>" [--run-checks]
//!     cargo run -p learn --example lesson_tool -- placement <vault> "<Lesson>" [--start top|middle] "Objective#Q3" …
//!     cargo run -p learn --example lesson_tool -- explainer <file.html>
//!     cargo run -p learn --example lesson_tool -- points <vault> "<Lesson>" ["<Skill>"]
//!     cargo run -p learn --example lesson_tool -- add-questions <vault> "<Lesson>" "<Skill>" <questions.md>
//!     cargo run -p learn --example lesson_tool -- practice <vault> "<Lesson>" --after <n> [--title "<Title>"] "Skill#Q7" …
//!     cargo run -p learn --example lesson_tool -- run-check <vault> "<Lesson>" "Skill#Q7"
//!     cargo run -p learn --example lesson_tool -- migrate-memories <vault> [--apply]
//!
//! `check` reads the lesson as the app's scan does and lists every problem
//! the Learn tools would have refused: atoms that don't parse or link to
//! nothing, content items the app can't read, pool questions missing their
//! parts, tests and assignments out of format. With `--run-checks`, each
//! assignment's part checks run on a copy of its starter (they must fail)
//! and on the starter with the reference laid over it (they must pass).
//!
//! `placement` writes a placement test atom from verified pool questions,
//! with the same functions `write_test` uses.
//!
//! Practices (`learn::practice`, docs/learn-course-design.md, "Practice
//! inside study"):
//!
//! - `points` lists each skill in the course's order, by unit, with its
//!   content items and minutes, its practices, where a practice could
//!   follow, and its pool's verified practice questions.
//! - `add-questions` adds `##` questions to a skill's pool as
//!   `add_pool_questions` does (`pool::add`: ids, required parts).
//! - `practice` writes a practice after content item `n` (from 1) from
//!   verified `for: practice` questions, refused as `write_test` refuses
//!   it (`practice::problems`), and marks the questions used.
//! - `run-check` runs a code question's check on its starter (it must
//!   fail) and on its answer (it must pass), in a scratch copy of the
//!   question's folder; `check --run-checks` does it for every unused
//!   practice code question.
//!
//! `migrate-memories` moves every lesson's memory atoms (one note each)
//! into decks (`learn::deck::migration`): it lists what it would write and
//! move, and does it with `--apply`, then reads the vault again and checks
//! every memory kept its title, question and schedule.

use chrono::Utc;
use learn::assignment::{self, Assignment};
use learn::atom::{ContentKind, Kind, Knowledge};
use learn::library::{LessonData, Library};
use learn::props::{self, link_name, same_name};
use learn::question;
use learn::schedule::Scheduler;
use learn::test_atom::{self, TestKind};
use learn::{code, pool};
use note_model::frontmatter::PropertyValue;
use std::path::{Path, PathBuf};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("check") if args.len() >= 3 => check(Path::new(&args[1]), &args[2], args.iter().any(|a| a == "--run-checks")),
        Some("placement") if args.len() >= 4 => placement(Path::new(&args[1]), &args[2], &args[3..]),
        Some("explainer") if args.len() >= 2 => explainer(Path::new(&args[1])),
        Some("queue") if args.len() >= 3 => queue(Path::new(&args[1]), &args[2]),
        Some("time") if args.len() >= 3 => time(Path::new(&args[1]), &args[2]),
        Some("points") if args.len() >= 3 => points(Path::new(&args[1]), &args[2], args.get(3).map(String::as_str)),
        Some("add-questions") if args.len() >= 5 => add_questions(Path::new(&args[1]), &args[2], &args[3], Path::new(&args[4])),
        Some("practice") if args.len() >= 4 => practice(Path::new(&args[1]), &args[2], &args[3..]),
        Some("run-check") if args.len() >= 4 => run_check_cmd(Path::new(&args[1]), &args[2], &args[3]),
        Some("migrate-memories") if args.len() >= 2 => migrate_memories(Path::new(&args[1]), args.iter().any(|a| a == "--apply")),
        _ => Err("usage: lesson_tool check <vault> <lesson> [--run-checks] | placement <vault> <lesson> [--start top|middle] <Objective#Q1> … | queue <vault> <lesson> | points <vault> <lesson> [<skill>] | add-questions <vault> <lesson> <skill> <file.md> | practice <vault> <lesson> --after <n> [--title <t>] <Skill#Q1> … | run-check <vault> <lesson> <Skill#Q1>".into()),
    };
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn lesson(library: &Library, title: &str) -> Result<LessonData, String> {
    library.lessons.iter().find(|l| same_name(&l.lesson.title, title)).cloned().ok_or_else(|| {
        format!(
            "No lesson titled {title} under Learning/. Lessons: {}",
            library.lessons.iter().map(|l| l.lesson.title.as_str()).collect::<Vec<_>>().join(", ")
        )
    })
}

fn vault_link_exists(vault: &Path, folder: &str, source: &str) -> bool {
    let inner = source.trim().trim_start_matches("[[").trim_end_matches("]]");
    let target = inner.split('|').next().unwrap_or("").split('#').next().unwrap_or("").trim();
    if target.is_empty() {
        return false;
    }
    let candidates = [
        vault.join(target),
        vault.join(format!("{target}.md")),
        vault.join(folder).join(target),
        vault.join(folder).join(format!("{target}.md")),
        vault.join(folder).join("Content").join(target),
        vault.join(folder).join("Research/Sources").join(target),
        vault.join(folder).join("Research/Sources").join(format!("{target}.md")),
    ];
    if candidates.iter().any(|c| c.exists()) {
        return true;
    }
    // Obsidian resolves a bare name anywhere in the vault: every file's name, read once.
    static NAMES: std::sync::OnceLock<std::collections::HashSet<String>> = std::sync::OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let mut names = std::collections::HashSet::new();
        fn walk(dir: &Path, names: &mut std::collections::HashSet<String>) {
            let Ok(entries) = std::fs::read_dir(dir) else { return };
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    walk(&e.path(), names);
                } else {
                    names.insert(name.to_lowercase());
                }
            }
        }
        walk(vault, &mut names);
        names
    });
    let name = Path::new(target).file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    names.contains(&name) || names.contains(&format!("{name}.md")) || find_named(&vault.join(folder), &name)
}

fn find_named(dir: &Path, name: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    entries.flatten().any(|e| {
        let p = e.path();
        e.file_name().to_string_lossy() == name || (p.is_dir() && find_named(&p, name))
    })
}

fn check(vault: &Path, title: &str, run_checks: bool) -> Result<(), String> {
    let library = Library::scan(vault, Utc::now().date_naive());
    let data = lesson(&library, title)?;
    let l = &data.lesson;
    let mut problems: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let skills: Vec<usize> = (0..data.atoms.len()).filter(|&i| data.atoms[i].kind == Kind::Skill).collect();
    let memories: Vec<usize> = (0..data.atoms.len()).filter(|&i| data.atoms[i].kind == Kind::Memory).collect();
    println!("# {} ({})", l.title, l.path);
    println!(
        "stage {} · threshold {} · {} skills · {} memories · {} tests · {} assignments · {} pools",
        l.stage.id(),
        l.mastery_threshold,
        skills.len(),
        memories.len(),
        data.tests.len(),
        data.assignments.len(),
        data.pools.len()
    );
    println!(
        "grading: {}",
        l.grading
            .iter()
            .map(|g| format!("{:?} {}{}", g.part, g.weight, if g.required { " required" } else { "" }))
            .collect::<Vec<_>>()
            .join(", ")
    );
    if l.grading.is_empty() {
        problems.push("The lesson note has no `grading:` breakdown.".into());
    }
    // Every card's clip (`audio`, and audio embedded in its fields) is in the vault.
    let mut clips = 0;
    for deck in &data.decks {
        clips += deck.cards.iter().map(|c| learn::audio::card_clips(c).len()).sum::<usize>();
        let named = |name: &str| -> Vec<String> {
            let mut found = Vec::new();
            fn walk(vault: &Path, dir: &Path, name: &str, found: &mut Vec<String>) {
                let Ok(entries) = std::fs::read_dir(dir) else { return };
                for e in entries.flatten() {
                    let file = e.file_name().to_string_lossy().to_string();
                    if file.starts_with('.') {
                        continue;
                    }
                    if e.file_type().is_ok_and(|t| t.is_dir()) {
                        walk(vault, &e.path(), name, found);
                    } else if file == name
                        && let Ok(rel) = e.path().strip_prefix(vault)
                    {
                        found.push(rel.to_string_lossy().replace('\\', "/"));
                    }
                }
            }
            walk(vault, vault, name, &mut found);
            found
        };
        for missing in learn::audio::missing(&deck.path, &deck.cards, |p| vault.join(p).is_file(), named) {
            problems.push(format!("{}: {missing}", deck.title));
        }
    }
    if clips > 0 {
        println!("audio: {clips} clips on the decks' cards");
    }
    // The sequence names atoms.
    for s in &l.sequence {
        if data.atom_named(&link_name(s)).is_none() {
            problems.push(format!("The sequence names {s}, which isn't an atom of this lesson."));
        }
    }
    for (i, a) in data.atoms.iter().enumerate() {
        // A deck's cards are queued as they are taught, not by the sequence.
        if a.card.is_none() && !l.sequence.iter().any(|s| same_name(&link_name(s), &a.title)) {
            notes.push(format!("{} isn't in the sequence.", a.title));
        }
        for r in &a.requires {
            if data.atom_named(r).is_none() {
                problems.push(format!("{} requires {r}, which isn't an atom of this lesson.", a.title));
            }
        }
        match a.kind {
            Kind::Skill => {
                if a.bloom.is_none() {
                    problems.push(format!("{}: a skill needs `bloom`.", a.title));
                }
                if a.knowledge.is_none() {
                    problems.push(format!("{}: no `knowledge` (concept or procedure).", a.title));
                }
                if a.content.is_empty() {
                    problems.push(format!("{}: no `content` the app can read.", a.title));
                }
                if a.description.trim().is_empty() {
                    problems.push(format!("{}: no description.", a.title));
                }
                let text = std::fs::read_to_string(vault.join(&a.path)).unwrap_or_default();
                if props::Props::read(&text).text("framing").is_none() {
                    problems.push(format!("{}: no `framing`.", a.title));
                }
                if a.knowledge == Some(Knowledge::Concept) && a.content.first().is_some_and(|c| c.before.is_none()) {
                    problems.push(format!("{}: a concept's first content item needs a `before` (the learner's attempt).", a.title));
                }
                for (ci, c) in a.content.iter().enumerate() {
                    let src = c.source.trim();
                    if src.starts_with("[[") {
                        if !vault_link_exists(vault, &l.folder, src) {
                            problems.push(format!("{}: content {} links {src}, which isn't in the vault.", a.title, ci + 1));
                        }
                    } else if !src.starts_with("http") {
                        problems.push(format!("{}: content {}'s source {src} is neither a web address nor a [[link]].", a.title, ci + 1));
                    }
                    if c.range.is_none() && c.kind != ContentKind::Explainer {
                        notes.push(format!("{}: content {} has no range.", a.title, ci + 1));
                    }
                    if c.minutes.is_none() {
                        problems.push(format!("{}: content {} has no minutes.", a.title, ci + 1));
                    }
                    if data.content_path(i, ci).is_none() && src.starts_with("[[") {
                        notes.push(format!("{}: content {} doesn't resolve to a vault path in the app.", a.title, ci + 1));
                    }
                }
                for c in &a.confusable {
                    if data.atom_named(c).is_none_or(|j| data.atoms[j].kind != Kind::Skill) {
                        problems.push(format!("{}: confusable {c} isn't a skill of this lesson.", a.title));
                    }
                }
            }
            Kind::Memory => {
                if a.question.trim().is_empty() || a.answer.trim().is_empty() {
                    problems.push(format!("{}: a memory needs its question and answer.", a.title));
                }
                // A card taught at a place needs no skill (docs/learn-language-courses.md, section 2).
                let placed = a.card.as_ref().is_some_and(|c| !c.places.is_empty());
                if !placed && !a.requires.iter().any(|r| data.atom_named(r).is_some_and(|j| data.atoms[j].kind == Kind::Skill)) {
                    problems.push(format!("{}: a memory needs its skill in `requires`, or a card its place (`taught_in`).", a.title));
                }
            }
        }
    }
    // Pools.
    for s in &skills {
        let a = &data.atoms[*s];
        match data.pools.iter().find(|p| same_name(&p.objective, &a.title)) {
            None => problems.push(format!("{} has no question pool.", a.title)),
            Some(p) => {
                let ready = p.questions.iter().filter(|q| q.is_ready()).count();
                let written = p
                    .questions
                    .iter()
                    .filter(|q| q.is_ready() && !matches!(q.question.kind, question::Kind::MultipleChoice { .. }))
                    .count();
                println!(
                    "pool {}: {} questions, {} ready ({} written or code), {} rejected",
                    a.title,
                    p.questions.len(),
                    ready,
                    written,
                    p.questions.iter().filter(|q| q.rejected).count()
                );
                if ready < 4 {
                    notes.push(format!("{}'s pool has only {ready} ready questions.", a.title));
                }
            }
        }
    }
    for p in &data.pools {
        if data.atom_named(&p.objective).is_none() {
            problems.push(format!("{}: its objective {} isn't an atom of this lesson.", p.path, p.objective));
        }
        for q in &p.questions {
            let q2 = &q.question;
            let why = q2
                .problem()
                .or_else(|| q2.source.is_none().then(|| "no `source:`".to_owned()))
                .or_else(|| {
                    (!q2.field("provenance").is_some_and(|v| pool::PROVENANCE.contains(&v)))
                        .then(|| "`provenance:` missing or unknown".to_owned())
                })
                .or_else(|| {
                    (q2.field("provenance") == Some("adapted") && q2.field("adapted").is_none())
                        .then(|| "adapted without `adapted:`".to_owned())
                })
                .or_else(|| (q2.kind.graded_by_app() && q2.solution.trim().is_empty()).then(|| "no `### Solution`".to_owned()))
                .or_else(|| q2.explanation.trim().is_empty().then(|| "no `### Explanation`".to_owned()))
                .or_else(|| {
                    (!q2.kind.graded_by_app() && q2.rubric.trim().is_empty())
                        .then(|| "a written or code question without a `### Rubric`".to_owned())
                })
                .or_else(|| {
                    (!q2.objective.is_empty() && !same_name(&q2.objective, &p.objective))
                        .then(|| format!("its objective is {}", q2.objective))
                });
            if let Some(why) = why {
                problems.push(format!("{} {}: {why}", p.path, q.id));
            }
            for u in &q2.uses {
                if data.atom_named(u).is_none() {
                    problems.push(format!("{} {}: `uses` names {u}, not a skill of this lesson.", p.path, q.id));
                }
            }
            if let question::Kind::Code { .. } = &q2.kind {
                let _ = q2;
            }
        }
    }
    // Tests.
    for t in &data.tests {
        println!("test {} ({}, {} questions, {:?})", t.title, t.kind.id(), t.questions.len(), t.status);
        for q in &t.questions {
            if let Some(why) = q.problem() {
                problems.push(format!("{}: {why}", t.title));
            }
        }
        if t.kind == TestKind::Placement {
            for s in &t.tests {
                let n = t.questions.iter().filter(|q| same_name(&q.objective, s)).count();
                if n < 2 {
                    problems.push(format!("{}: {s} has {n} candidates; a placement needs two or more per skill.", t.title));
                }
            }
        }
    }
    // Practices: each by `write_test`'s rules, its questions set aside for practice.
    for (t, test) in data.tests.iter().enumerate() {
        if !test.is_practice() || test.is_review() {
            continue;
        }
        let [skill] = test.tests.as_slice() else {
            problems.push(format!("{}: a practice is on one skill; it tests {}.", test.title, test.tests.join(", ")));
            continue;
        };
        let Some(si) = data.atom_named(skill) else {
            problems.push(format!("{}: its skill {skill} isn't an atom of this lesson.", test.title));
            continue;
        };
        let atom = &data.atoms[si];
        let Some(content) = test.after.as_deref().and_then(|a| atom.content_named(a)) else {
            problems.push(format!(
                "{}: `after: {}` isn't one of {}'s content items.",
                test.title,
                test.after.as_deref().unwrap_or("(none)"),
                atom.title
            ));
            continue;
        };
        let others: Vec<usize> = data.practices_of(si).into_iter().filter(|&(_, o)| o != t).map(|(c, _)| c).collect();
        let questions: Vec<&question::Question> = test.questions.iter().collect();
        if let Some(why) = learn::practice::problems(atom, content, &others, &questions) {
            problems.push(format!("{}: {why}", test.title));
        }
        for q in &test.questions {
            let from = q.field("pool").and_then(|target| pool_question(&data, target));
            match from {
                Some((_, pq)) if pq.practice => {}
                Some((p, pq)) => problems.push(format!(
                    "{} {}: {}#{} isn't set aside for practices (`for: practice`).",
                    test.title, q.heading, p.objective, pq.id
                )),
                None => problems.push(format!("{} {}: its `pool:` doesn't name a pool question.", test.title, q.heading)),
            }
        }
        println!(
            "practice {} · after {} \"{}\" · {} min · {:?}",
            test.title,
            content + 1,
            atom.content[content].key(),
            questions.iter().map(|q| q.time.unwrap_or(test_atom::DEFAULT_QUESTION_MINUTES * 60)).sum::<u32>().div_ceil(60),
            test.status
        );
    }
    for p in &data.pools {
        for q in &p.questions {
            if let Some(other) = q.question.field(learn::practice::POOL_FIELD).filter(|f| *f != "practice") {
                problems.push(format!("{} {}: `for: {other}`; `for:` is practice or left out.", p.path, q.id));
            }
            if run_checks && q.practice && q.used.is_none() && !q.rejected && matches!(q.question.kind, question::Kind::Code { .. }) {
                match code_question_checks(vault, &l.folder, &q.question) {
                    Ok(line) => println!("  {}#{}: {line}", p.objective, q.id),
                    Err(why) => problems.push(format!("{}#{}: {why}", p.objective, q.id)),
                }
            }
        }
    }
    // Assignments.
    for a in &data.assignments {
        let total: f32 = a.rubric.iter().map(|c| c.points).sum();
        println!(
            "assignment {} · {} parts · {} min · rubric {} criteria, {total} points · help {:?} · capstone {} · tests {}",
            a.title,
            a.parts.len(),
            a.minutes.unwrap_or(0),
            a.rubric.len(),
            a.help,
            a.capstone,
            a.tests.join(", ")
        );
        for p in assignment::problems(a) {
            problems.push(format!("{}: {p}", a.title));
        }
        for p in &a.parts {
            if p.check.is_none() {
                problems.push(format!("{}: part {} has no check.", a.title, p.number));
            }
            for s in &p.skills {
                if data.atom_named(s).is_none() {
                    problems.push(format!("{}: part {} names {s}, not a skill of this lesson.", a.title, p.number));
                }
            }
        }
        for (i, c) in a.rubric.iter().enumerate() {
            for s in c.skills.iter().chain(&c.uses) {
                if data.atom_named(s).is_none() {
                    problems.push(format!("{}: criterion {} names {s}, not a skill of this lesson.", a.title, i + 1));
                }
            }
            if c.points <= 0. {
                problems.push(format!("{}: criterion {} has no points.", a.title, i + 1));
            }
        }
        for t in &a.tests {
            if !a.rubric.iter().any(|c| c.skills.iter().any(|s| same_name(s, t))) {
                problems.push(format!("{}: tests {t}, but no criterion is evidence for it.", a.title));
            }
        }
        let hidden = vault.join(a.hidden_path(&l.folder));
        if !hidden.join(assignment::STARTER).is_dir() {
            problems.push(format!("{}: no starter/ in {}.", a.title, hidden.display()));
        }
        if !hidden.join("reference").is_dir() {
            problems.push(format!("{}: no reference/ in {}.", a.title, hidden.display()));
        }
        if vault.join(a.workspace_path(&l.folder)).exists() {
            notes.push(format!("{}: its workspace already exists.", a.title));
        }
        if run_checks {
            run_assignment_checks(&hidden, a, &mut problems);
        }
    }
    // Every skill is exercised somewhere: an assignment, or at least a pool.
    for s in &skills {
        let a = &data.atoms[*s];
        if !data.assignments.iter().any(|x| x.tests.iter().any(|t| same_name(t, &a.title))) {
            notes.push(format!("{} is in no assignment's rubric.", a.title));
        }
    }
    let scheduler = Scheduler::default();
    match data.next_step(&scheduler, Utc::now()) {
        Some(step) => println!("next step: {}", data.step_label(&step)),
        None => println!("next step: none"),
    }
    for n in &notes {
        println!("note: {n}");
    }
    if problems.is_empty() {
        println!("OK: no problems.");
        Ok(())
    } else {
        for p in &problems {
            println!("PROBLEM: {p}");
        }
        Err(format!("{} problems.", problems.len()))
    }
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn run_assignment_checks(hidden: &Path, a: &Assignment, problems: &mut Vec<String>) {
    let scratch: PathBuf = std::env::temp_dir().join(format!("lesson-tool-{}", std::process::id())).join(&a.title);
    let _ = std::fs::remove_dir_all(&scratch);
    let starter = scratch.join("starter");
    let solved = scratch.join("solved");
    if copy_dir(&hidden.join(assignment::STARTER), &starter).is_err()
        || copy_dir(&hidden.join(assignment::STARTER), &solved).is_err()
        || copy_dir(&hidden.join("reference"), &solved).is_err()
    {
        problems.push(format!("{}: couldn't copy starter and reference to {}.", a.title, scratch.display()));
        return;
    }
    for p in &a.parts {
        let Some(check) = &p.check else { continue };
        let on_starter = code::run_check(check, &starter, code::CHECK_TIMEOUT);
        let on_reference = code::run_check(check, &solved, code::CHECK_TIMEOUT);
        let last = |s: &str| s.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").to_owned();
        println!(
            "  part {} `{check}`: starter {} ({}) · reference {} ({})",
            p.number,
            if on_starter.passed { "PASSES" } else { "fails" },
            last(&on_starter.output),
            if on_reference.passed { "passes" } else { "FAILS" },
            last(&on_reference.output)
        );
        if on_starter.passed {
            problems.push(format!("{}: part {}'s check passes on the starter.", a.title, p.number));
        }
        if !on_reference.passed {
            problems.push(format!(
                "{}: part {}'s check fails on the reference: {} {}",
                a.title,
                p.number,
                on_reference.status,
                on_reference.output.chars().take(600).collect::<String>()
            ));
        }
    }
}

fn placement(vault: &Path, title: &str, rest: &[String]) -> Result<(), String> {
    let library = Library::scan(vault, Utc::now().date_naive());
    let data = lesson(&library, title)?;
    let mut start: Option<String> = None;
    let mut picks: Vec<String> = Vec::new();
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        if a == "--start" {
            start = it.next().cloned();
        } else {
            picks.push(a.clone());
        }
    }
    let mut chosen: Vec<(&pool::Pool, &pool::PoolQuestion)> = Vec::new();
    for pick in &picks {
        let (objective, id) = pick.rsplit_once('#').ok_or_else(|| format!("{pick}: name a question as \"Objective#Q3\"."))?;
        let objective = link_name(objective);
        let p =
            data.pools.iter().find(|p| same_name(&p.objective, &objective)).ok_or_else(|| format!("{objective} has no question pool."))?;
        let q = p.questions.iter().find(|q| q.id == id.trim()).ok_or_else(|| format!("{pick}: no such question in the pool."))?;
        if !q.is_ready() {
            return Err(format!("{pick} isn't ready (verified, not rejected, unused)."));
        }
        if let Some(why) = q.question.problem() {
            return Err(format!("{pick}: {why}"));
        }
        if let question::Kind::Code { file, .. } = &q.question.kind
            && chosen.iter().any(|(_, cq)| matches!(&cq.question.kind, question::Kind::Code { file: other, .. } if other == file))
        {
            return Err(format!("{pick}: another code question uses `{file}`."));
        }
        chosen.push((p, q));
    }
    let mut skills: Vec<(String, Option<learn::atom::Bloom>)> = Vec::new();
    for (p, _) in &chosen {
        if !skills.iter().any(|(s, _)| same_name(s, &p.objective)) {
            skills.push((p.objective.clone(), data.atom_named(&p.objective).and_then(|i| data.atoms[i].bloom)));
        }
    }
    for (s, _) in &skills {
        let n = chosen.iter().filter(|(p, _)| same_name(&p.objective, s)).count();
        if n < 2 {
            return Err(format!("{s} has {n} candidates; give each skill two or more."));
        }
    }
    let name = props::file_title(&format!("Placement {}", data.lesson.title));
    let folder = learn::atoms_folder(&data.lesson.folder, test_atom::FOLDER);
    let path = format!("{folder}/{name}.md");
    if vault.join(&path).exists() {
        return Err(format!("{path} exists already."));
    }
    let sections: Vec<String> = chosen.iter().enumerate().map(|(i, (p, q))| pool::test_section(&p.path, q, i + 1)).collect();
    let mut note = test_atom::new_note(TestKind::Placement, &name, &data.lesson.title, &skills, Some(&sections.join("\n\n")));
    if let Some(s) = start {
        note = props::set(&note, &[("start", PropertyValue::Text(s))])?;
    }
    std::fs::create_dir_all(vault.join(&folder)).map_err(|e| e.to_string())?;
    std::fs::write(vault.join(&path), format!("{}\n", note.trim_end())).map_err(|e| e.to_string())?;
    println!("Wrote {path}: {} candidates on {} skills.", chosen.len(), skills.len());
    Ok(())
}

/// The pool question a test question's `pool:` field names
/// (`"[[<pool path>#Q3]]"`).
fn pool_question<'a>(data: &'a LessonData, target: &str) -> Option<(&'a pool::Pool, &'a pool::PoolQuestion)> {
    let inner = target.trim().trim_matches('"').trim_start_matches("[[").trim_end_matches("]]");
    let (path, id) = inner.split('|').next()?.rsplit_once('#')?;
    let p = data.pools.iter().find(|p| p.path.trim_end_matches(".md") == path.trim().trim_end_matches(".md"))?;
    Some((p, p.questions.iter().find(|q| q.id == id.trim())?))
}

/// Runs a code question's check in a scratch copy of its folder: on the
/// starter it must fail, on the answer it must pass. Returns a line saying
/// both, or why it isn't right.
fn code_question_checks(vault: &Path, folder: &str, q: &question::Question) -> Result<String, String> {
    let question::Kind::Code { file, check, starter, .. } = &q.kind else { return Err("not a code question".into()) };
    let Some(check) = check else { return Err("no `check:`".into()) };
    let path = code::file_path(folder, file).ok_or_else(|| format!("`file: {file}` isn't inside the lesson's folder"))?;
    let dir = code::check_dir(vault, &path);
    if !dir.is_dir() {
        return Err(format!("its folder {} doesn't exist (the check goes there)", dir.display()));
    }
    let name = Path::new(&path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if dir.join(&name).exists() {
        return Err(format!(
            "{} exists already: the app writes the starter there when the question opens, and never overwrites a file",
            dir.join(&name).display()
        ));
    }
    let scratch = std::env::temp_dir().join(format!("lesson-tool-q-{}", std::process::id()));
    let last = |s: &str| s.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").to_owned();
    let run = |code: &str| -> Result<question::CheckRun, String> {
        let _ = std::fs::remove_dir_all(&scratch);
        copy_dir(&dir, &scratch).map_err(|e| e.to_string())?;
        std::fs::write(scratch.join(&name), code).map_err(|e| e.to_string())?;
        Ok(code::run_check(check, &scratch, code::CHECK_TIMEOUT))
    };
    let on_starter = run(starter)?;
    let on_answer = run(&question::code_of(&q.answer))?;
    let _ = std::fs::remove_dir_all(&scratch);
    if on_starter.passed {
        return Err(format!("its check passes on the starter: {}", last(&on_starter.output)));
    }
    if !on_answer.passed {
        return Err(format!("its check fails on the answer: {}", on_answer.output.chars().take(800).collect::<String>()));
    }
    Ok(format!("starter fails ({}) · answer passes ({})", last(&on_starter.output), last(&on_answer.output)))
}

fn run_check_cmd(vault: &Path, title: &str, pick: &str) -> Result<(), String> {
    let library = Library::scan(vault, Utc::now().date_naive());
    let data = lesson(&library, title)?;
    let (objective, id) = pick.rsplit_once('#').ok_or_else(|| format!("{pick}: name a question as \"Skill#Q3\"."))?;
    let p = data
        .pools
        .iter()
        .find(|p| same_name(&p.objective, &link_name(objective)))
        .ok_or_else(|| format!("{objective} has no question pool."))?;
    let q = p.questions.iter().find(|q| q.id == id.trim()).ok_or_else(|| format!("{pick}: no such question in the pool."))?;
    let line = code_question_checks(vault, &data.lesson.folder, &q.question)?;
    println!("{pick}: {line}");
    Ok(())
}

/// Each skill in the course's order, by unit: its content items with their
/// minutes, its practices, where one could follow, and its pool's practice
/// questions (verified and unused / all).
fn points(vault: &Path, title: &str, only: Option<&str>) -> Result<(), String> {
    let library = Library::scan(vault, Utc::now().date_naive());
    let data = lesson(&library, title)?;
    let (mut skills, mut with, mut practices) = (0, 0, 0);
    for (u, unit) in data.outline().iter().enumerate() {
        if only.is_none() {
            println!("## Unit {}", u + 1);
        }
        for e in unit {
            let learn::library::Entry::Atom(si) = *e else {
                if let learn::library::Entry::Assignment(a) = *e
                    && only.is_none()
                {
                    println!("  (assignment {})", data.assignments[a].heading);
                }
                continue;
            };
            let atom = &data.atoms[si];
            if atom.kind != Kind::Skill || only.is_some_and(|o| !same_name(o, &atom.title)) {
                continue;
            }
            skills += 1;
            let done = data.practices_of(si);
            let practiced: Vec<usize> = done.iter().map(|&(c, _)| c).collect();
            practices += done.len();
            if !done.is_empty() {
                with += 1;
            }
            let pool = data.pools.iter().find(|p| same_name(&p.objective, &atom.title));
            let (ready, all) = pool.map_or((0, 0), |p| (p.ready_practice(), p.questions.iter().filter(|q| q.practice).count()));
            println!(
                "### {} ({} min of content; practice questions {ready} ready / {all})",
                atom.title,
                atom.content.iter().map(|c| c.minutes.unwrap_or(learn::library::DEFAULT_STUDY_MINUTES)).sum::<u32>()
            );
            for (ci, c) in atom.content.iter().enumerate() {
                let study = learn::practice::study_before(atom, ci, &practiced);
                let mark = match done.iter().find(|&&(c2, _)| c2 == ci) {
                    Some(&(_, t)) => format!("  → practice [[{}]] ({:?})", data.tests[t].title, data.tests[t].status),
                    None if study >= learn::practice::MIN_STUDY_MINUTES => format!("  ← a practice could follow ({study} min of study)"),
                    None => String::new(),
                };
                println!("  {}. {} · {} min{mark}", ci + 1, c.key(), c.minutes.map_or("?".to_owned(), |m| m.to_string()));
            }
        }
    }
    println!("{skills} skills · {with} with practices · {practices} practices");
    Ok(())
}

fn add_questions(vault: &Path, title: &str, skill: &str, file: &Path) -> Result<(), String> {
    let library = Library::scan(vault, Utc::now().date_naive());
    let data = lesson(&library, title)?;
    let ai = data
        .atom_named(&link_name(skill))
        .ok_or_else(|| format!("{skill} isn't an atom of this lesson; pools belong to its objectives (skill atoms)."))?;
    let objective = data.atoms[ai].title.clone();
    let questions = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    for q in question::sections(&questions) {
        if let Some(unknown) = q.question.uses.iter().find(|u| data.atom_named(u).is_none_or(|j| data.atoms[j].kind != Kind::Skill)) {
            return Err(format!("{}: `uses` names {unknown}, which isn't a skill atom of this lesson.", q.question.heading));
        }
    }
    let existing = data.pools.iter().find(|p| same_name(&p.objective, &objective));
    let path = existing.map(|p| p.path.clone()).unwrap_or_else(|| pool::path(&data.lesson.folder, &objective));
    let content = match existing {
        Some(_) => std::fs::read_to_string(vault.join(&path)).map_err(|e| e.to_string())?,
        None => pool::new_note(&data.lesson.title, &objective),
    };
    let (text, ids) = pool::add(&content, &questions, &objective)?;
    std::fs::write(vault.join(&path), text).map_err(|e| e.to_string())?;
    println!("Added {} to {path}: {}. They need verifying before a practice uses them.", ids.len(), ids.join(", "));
    Ok(())
}

/// A practice from verified `for: practice` questions after content item
/// `--after n`, as `write_test` writes one (`kind: practice`).
fn practice(vault: &Path, title: &str, rest: &[String]) -> Result<(), String> {
    let library = Library::scan(vault, Utc::now().date_naive());
    let data = lesson(&library, title)?;
    let (mut after, mut name, mut picks) = (None, None, Vec::new());
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--after" => after = it.next().and_then(|n| n.parse::<usize>().ok()),
            "--title" => name = it.next().cloned(),
            _ => picks.push(a.clone()),
        }
    }
    let after = after.ok_or("Give `--after <n>`: the content item it follows, from 1.")?;
    if picks.is_empty() {
        return Err("Give the questions as \"Skill#Q3\".".into());
    }
    let mut chosen: Vec<(&pool::Pool, &pool::PoolQuestion)> = Vec::new();
    for pick in &picks {
        let (objective, id) = pick.rsplit_once('#').ok_or_else(|| format!("{pick}: name a question as \"Skill#Q3\"."))?;
        let p = data
            .pools
            .iter()
            .find(|p| same_name(&p.objective, &link_name(objective)))
            .ok_or_else(|| format!("{objective} has no question pool."))?;
        let q = p.questions.iter().find(|q| q.id == id.trim()).ok_or_else(|| format!("{pick}: no such question in the pool."))?;
        if q.rejected {
            return Err(format!("{pick} was rejected by the verifier."));
        }
        if !q.verified {
            return Err(format!("{pick} isn't verified yet."));
        }
        if let Some(used) = &q.used {
            return Err(format!("{pick} was already used in [[{used}]]."));
        }
        if !q.practice {
            return Err(format!("{pick} isn't set aside for practices (`for: practice`)."));
        }
        if let Some(why) = q.question.problem() {
            return Err(format!("{pick}: {why}"));
        }
        if chosen.iter().any(|(cp, cq)| cp.path == p.path && cq.id == q.id) {
            return Err(format!("{pick} is chosen twice."));
        }
        if let question::Kind::Code { file, .. } = &q.question.kind
            && chosen.iter().any(|(_, cq)| matches!(&cq.question.kind, question::Kind::Code { file: other, .. } if other == file))
        {
            return Err(format!("{pick}: another code question in this practice uses `{file}`."));
        }
        chosen.push((p, q));
    }
    let skill = &chosen[0].0.objective;
    if chosen.iter().any(|(p, _)| !same_name(&p.objective, skill)) {
        return Err("A practice is on one skill; these questions are from more than one pool.".into());
    }
    let si = data.atom_named(skill).ok_or_else(|| format!("{skill} isn't an atom of this lesson."))?;
    let atom = &data.atoms[si];
    if after == 0 || after > atom.content.len() {
        return Err(format!("`--after`: {} has {} content items.", atom.title, atom.content.len()));
    }
    let content = after - 1;
    let practiced: Vec<usize> = data.practices_of(si).into_iter().map(|(c, _)| c).collect();
    let questions: Vec<&question::Question> = chosen.iter().map(|(_, q)| &q.question).collect();
    if let Some(why) = learn::practice::problems(atom, content, &practiced, &questions) {
        return Err(why);
    }
    let folder = learn::atoms_folder(&data.lesson.folder, test_atom::FOLDER);
    let base = props::file_title(&name.unwrap_or_else(|| format!("Practice {}", atom.title)));
    let mut name = base.clone();
    let mut n = 2;
    while data.tests.iter().any(|t| same_name(&t.title, &name)) || vault.join(format!("{folder}/{name}.md")).exists() {
        name = format!("{base} {n}");
        n += 1;
    }
    let skills = vec![(atom.title.clone(), atom.bloom)];
    let sections: Vec<String> = chosen.iter().enumerate().map(|(i, (p, q))| pool::test_section(&p.path, q, i + 1)).collect();
    let mut note = test_atom::new_note(TestKind::Practice, &name, &data.lesson.title, &skills, Some(&sections.join("\n\n")));
    let key = atom.content[content].key();
    note = props::set(&note, &[("after", PropertyValue::Text(key.clone()))])?;
    let path = format!("{folder}/{name}.md");
    std::fs::create_dir_all(vault.join(&folder)).map_err(|e| e.to_string())?;
    std::fs::write(vault.join(&path), format!("{}\n", note.trim_end())).map_err(|e| e.to_string())?;
    let mut pools: Vec<&str> = chosen.iter().map(|(p, _)| p.path.as_str()).collect();
    pools.dedup();
    for pool_path in pools {
        let ids: Vec<String> = chosen.iter().filter(|(p, _)| p.path == pool_path).map(|(_, q)| q.id.clone()).collect();
        let text = std::fs::read_to_string(vault.join(pool_path)).map_err(|e| e.to_string())?;
        std::fs::write(vault.join(pool_path), pool::mark_used(&text, &ids, &name)).map_err(|e| e.to_string())?;
    }
    let minutes = questions.iter().map(|q| q.time.unwrap_or(test_atom::DEFAULT_QUESTION_MINUTES * 60)).sum::<u32>().div_ceil(60);
    println!("Wrote {path}: {} questions, {minutes} min, after {after} \"{key}\".", chosen.len());
    Ok(())
}

/// `check_explainer`'s format check (wiki links aren't resolved here) and
/// the runtime written beside the page.
/// Prints the lesson's Next list as the app builds it, then each skill in
/// the lesson's order with where it stands.
fn queue(vault: &Path, title: &str) -> Result<(), String> {
    use learn::library::Item;
    let library = Library::scan(vault, Utc::now().date_naive());
    let li = library.lessons.iter().position(|l| same_name(&l.lesson.title, title)).ok_or_else(|| format!("No lesson titled {title}"))?;
    let data = &library.lessons[li];
    let scheduler = Scheduler::default();
    let now = Utc::now();
    println!("Next:");
    for q in library.queue(&scheduler, now, Some(li)) {
        let what = match q.item {
            Item::Test(t) => format!("test {}", data.tests[t].title),
            Item::Skill(a) => format!("skill {}", data.atoms[a].title),
            Item::Memory(a) => format!("memory {}", data.atoms[a].title),
            Item::Assignment(a) => format!("assignment {}", data.assignments[a].heading),
            Item::Study { skill, content } => format!("study {} · {}", data.atoms[skill].title, data.atoms[skill].content[content].label()),
        };
        println!(
            "  {what}{}{}",
            if q.new { " (new)" } else { "" },
            if q.minutes > 0 { format!(" · {} min", q.minutes) } else { String::new() }
        );
    }
    println!("Skills in order (current: {}):", data.current_skill(&scheduler, now).map_or("none", |s| data.atoms[s].title.as_str()));
    for s in data.skill_order() {
        let m = data.measure(s);
        let state = if data.is_passed(&scheduler, s, now) {
            "passed"
        } else if data.is_placed(s) {
            "placed"
        } else if data.is_skipped(s) {
            "skipped"
        } else if m.has_evidence() {
            "evidence"
        } else {
            "new"
        };
        println!(
            "  {state:8} est {:.2} low {:.2} items {:.1} reviewed {} · {}",
            m.estimate,
            m.low,
            m.items,
            !data.atoms[s].memory.is_new(),
            data.atoms[s].title
        );
    }
    for (a, assignment) in data.assignments.iter().enumerate() {
        println!("assignment {} · ready {} · {:?}", assignment.heading, data.assignment_ready(&scheduler, a, now), assignment.status);
    }
    println!("Grade: {:?}", data.grade(&scheduler, now));
    println!("Outline:");
    for (u, unit) in data.outline().iter().enumerate() {
        println!("unit {}", u + 1);
        for e in unit {
            match *e {
                learn::library::Entry::Atom(ai) => {
                    let atom = &data.atoms[ai];
                    let content: Vec<String> = atom
                        .content
                        .iter()
                        .enumerate()
                        .map(|(i, c)| {
                            format!(
                                "{}{}{}",
                                if data.is_studied(ai, i) { "[x] " } else { "" },
                                c.label(),
                                c.minutes.map(|m| format!(" ({m}m)")).unwrap_or_default()
                            )
                        })
                        .collect();
                    let state = if data.is_mastered(&scheduler, ai, now) {
                        "mastered"
                    } else if data.is_passed(&scheduler, ai, now) {
                        "passed"
                    } else if data.is_placed(ai) {
                        "placed"
                    } else if !atom.memory.is_new() {
                        "reviewed"
                    } else {
                        "new"
                    };
                    println!("  {:?} {} [{state}] {:.2} | {}", atom.kind, atom.title, data.measure(ai).estimate, content.join(" ; "));
                }
                learn::library::Entry::Assignment(a) => {
                    let x = &data.assignments[a];
                    println!(
                        "  ASSIGNMENT {} ({} min, {} parts, {:?}, waits on {})",
                        x.heading,
                        x.minutes.unwrap_or(0),
                        x.parts.len(),
                        x.status,
                        data.assignment_waits_on(&scheduler, a, now).len()
                    );
                }
            }
        }
    }
    Ok(())
}

/// Times what the lesson's pages compute on each draw (`--release` for real numbers).
fn time(vault: &Path, title: &str) -> Result<(), String> {
    let library = Library::scan(vault, Utc::now().date_naive());
    let li = library.lessons.iter().position(|l| same_name(&l.lesson.title, title)).ok_or_else(|| format!("No lesson titled {title}"))?;
    let data = &library.lessons[li];
    let scheduler = Scheduler::default();
    let now = Utc::now();
    let t = |name: &str, f: &dyn Fn()| {
        let start = std::time::Instant::now();
        for _ in 0..20 {
            f();
        }
        println!("{name}: {:.2} ms", start.elapsed().as_secs_f64() * 1000. / 20.);
    };
    t("scan (every lesson)", &|| {
        Library::scan(vault, Utc::now().date_naive());
    });
    t("queue", &|| {
        library.queue(&scheduler, now, Some(li));
    });
    t("outline", &|| {
        data.outline();
    });
    t("current_skill", &|| {
        data.current_skill(&scheduler, now);
    });
    t("grade", &|| {
        data.grade(&scheduler, now);
    });
    t("progress", &|| {
        data.progress(&scheduler, now);
    });
    t("next_step", &|| {
        data.next_step(&scheduler, now);
    });
    t("units", &|| {
        data.units(&scheduler, now);
    });
    t("memory_summary", &|| {
        data.memory_summary(&scheduler, now);
    });
    t("card_groups_by_atom", &|| {
        data.card_groups_by_atom(&scheduler, now);
    });
    t("measure x atoms", &|| {
        for i in 0..data.atoms.len() {
            data.measure(i);
        }
    });
    t("is_mastered x atoms", &|| {
        for i in 0..data.atoms.len() {
            data.is_mastered(&scheduler, i, now);
        }
    });
    t("waits_on x assignments", &|| {
        for a in 0..data.assignments.len() {
            data.assignment_waits_on(&scheduler, a, now);
        }
    });
    println!("measures cached: {} of {}", data.measures.len(), data.atoms.len());
    Ok(())
}

fn explainer(path: &Path) -> Result<(), String> {
    let html = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if let Some(parent) = path.parent() {
        learn::explainer::install_runtime(parent).map_err(|e| e.to_string())?;
    }
    let components = learn::explainer::uses_components(&html)
        .then(|| path.parent().map(|p| p.join(learn::explainer::COMPONENTS_FILE)))
        .flatten()
        .and_then(|p| std::fs::read_to_string(p).ok());
    let problems = learn::explainer::check_with(&html, components.as_deref());
    if problems.is_empty() {
        println!("{}: no problems with the explainer format.", path.display());
        return Ok(());
    }
    for p in &problems {
        println!("PROBLEM: {p}");
    }
    Err(format!("{} problems.", problems.len()))
}

/// Every lesson's memory atoms into decks; a dry run unless `apply`.
fn migrate_memories(vault: &Path, apply: bool) -> Result<(), String> {
    let today = chrono::Local::now().date_naive();
    let library = Library::scan(vault, today);
    let key = |a: &learn::atom::Atom| {
        (
            a.title.clone(),
            a.question.clone(),
            a.answer.clone(),
            a.requires.clone(),
            a.last_score.map(|s| (s * 1000.).round() as i64),
            a.memory.reps,
            a.memory.due.map(|d| d.timestamp()),
            a.memory.state.map(|s| (s.stability * 1000.).round() as i64),
        )
    };
    let mut before: Vec<_> = library.lessons.iter().flat_map(|l| l.atoms.iter().filter(|a| a.kind == Kind::Memory).map(key)).collect();
    let read = |p: &str| std::fs::read_to_string(vault.join(p)).ok();
    let mut total = 0;
    for data in &library.lessons {
        let plan = learn::deck::migration(data, &read);
        if plan.moves.is_empty() {
            continue;
        }
        total += plan.moves.len();
        println!("{}: {} memories into {} decks", data.lesson.title, plan.moves.len(), plan.decks.len());
        for (path, cards) in &plan.decks {
            println!("  deck {path} ({cards} cards)");
        }
        for (from, to) in &plan.moves {
            println!("  move {from} -> {to}");
        }
        if apply {
            for (path, text) in &plan.writes {
                let file = vault.join(path);
                std::fs::create_dir_all(file.parent().ok_or("no folder")?).map_err(|e| e.to_string())?;
                std::fs::write(&file, text).map_err(|e| format!("{path}: {e}"))?;
            }
            for (from, to) in &plan.moves {
                let target = vault.join(to);
                if target.exists() {
                    return Err(format!("{to} already exists; nothing more was moved"));
                }
                std::fs::create_dir_all(target.parent().ok_or("no folder")?).map_err(|e| e.to_string())?;
                std::fs::rename(vault.join(from), &target).map_err(|e| format!("{from}: {e}"))?;
            }
        }
    }
    if total == 0 {
        println!("No memory atoms to migrate.");
        return Ok(());
    }
    if !apply {
        println!("Dry run: {total} memories. Run again with --apply to migrate.");
        return Ok(());
    }
    let after = Library::scan(vault, today);
    let mut now: Vec<_> = after.lessons.iter().flat_map(|l| l.atoms.iter().filter(|a| a.kind == Kind::Memory).map(key)).collect();
    before.sort();
    now.sort();
    if before != now {
        return Err(format!(
            "After migrating, the memories read differently: {} before, {} after. The archived notes are in each lesson's Archive/Memory.",
            before.len(),
            now.len()
        ));
    }
    println!("Migrated {total} memories; every one reads back with its title, question, answer, requirements and schedule.");
    Ok(())
}
