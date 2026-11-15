//! The hidden check's section for lessons shaped like courses
//! (docs/learn-course-design.md, section 8: the tutor's tools, events and
//! decisions with Undo), run from `check.rs` with the pipeline's tutor on
//! the fake Claude, never a real model.
//!
//! It makes a lesson of its own by hand (`Learning/Course check`, removed
//! at the end, so the checks after it see the vault as before) and calls
//! the tools on it by name through the tutor: `write_atoms` with content,
//! knowledge and confusable skills (and a refused content kind);
//! `write_assignment` (and a refused malformed one); an attempt started,
//! helped (`record_help` on its part), handed in with one check failing,
//! as the assignment page does; `read_results` on the attempt;
//! `grade_assignment` scoring once and scheduling the redo; `record_help`
//! and `record_evidence` on a skill (and evidence refused: an empty note,
//! agreement, a quote only the tutor said); placement, quiz and re-check
//! tests with groups and uses (and the refusals); the re-check taken and
//! graded with states and a gap (`grade_answers`); `lesson_status` with the
//! measure and grade; `record_decision` with a reorder and its Undo;
//! practices (`for: practice` pool questions, `write_test`'s rules and
//! refusals, `lesson_status`'s practice points); and the events' texts,
//! `no_progress` included.

use crate::app_tools::{Args, Call};
use crate::checks::code::check::Driver;
use gpui_kit::*;
use learn::assignment::{self, Assignment};
use learn::question::{CheckRun, Response};
use serde_json::{Value, json};
use std::path::Path;

const TITLE: &str = "Course check";

fn read(vault: &Path, path: &str) -> String {
    std::fs::read_to_string(vault.join(path)).unwrap_or_default()
}

fn put(vault: &Path, path: &str, text: &str) {
    let full = vault.join(path);
    if let Some(parent) = full.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(full, text);
}

/// The fake Claude's log lines of one type, as JSON.
fn logged(log: &Path, kind: &str) -> Vec<Value> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v["type"] == kind)
        .collect()
}

/// Calls `tool` through the tutor, as the model would (`TOOL name {json}`
/// to the fake Claude), on this check's lesson; its answer and whether it failed.
async fn tool(d: &Driver, vault: &Path, log: &Path, tutor: &str, name: &str, mut args: Value, cx: &mut AsyncApp) -> (String, bool) {
    args["lesson"] = json!(TITLE);
    d.until(20_000, cx, |cx| cx.update(|cx| crate::chat::chat_busy(vault, tutor, cx)) == Some(false)).await;
    d.frames(20, cx).await;
    let skip = logged(log, "tool-result").len();
    let text = format!("TOOL {name} {args}");
    cx.update(|cx| {
        if let Some(hub) = crate::chat::hub_in(vault, crate::chat::Space::Learn, cx) {
            hub.update(cx, |hub, cx| {
                hub.command(
                    chat_model::Command::Send {
                        thread: tutor.to_owned(),
                        client_id: format!("check-course-{}", uuid::Uuid::new_v4()),
                        text,
                        context: Vec::new(),
                        workspace: None,
                    },
                    cx,
                );
            });
        }
    });
    let find = || logged(log, "tool-result").into_iter().skip(skip).find(|v| v["tool"] == name);
    d.until(30_000, cx, |_| find().is_some()).await;
    match find() {
        Some(v) => (v["text"].as_str().unwrap_or("").to_owned(), v["isError"] == true),
        None => ("(no result)".to_owned(), true),
    }
}

/// Calls `tool` directly as the tutor's chat (the developer screen's way),
/// when the message itself mustn't carry the arguments.
async fn direct(vault: &Path, tutor: &str, name: &str, mut args: Value, cx: &mut AsyncApp) -> (String, bool) {
    args["lesson"] = json!(TITLE);
    let task = cx.update(|cx| {
        let tool = crate::app_tools::find(name)?;
        let call = Call { name: name.to_owned(), args: Args::from_value(&args), vault: vault.to_owned(), chat: Some(tutor.to_owned()) };
        Some((tool.run)(call, cx))
    });
    match task {
        Some(task) => {
            let r = task.await;
            (r.text, !r.success)
        }
        None => ("(no such tool)".to_owned(), true),
    }
}

fn scan(vault: &Path) -> learn::library::LessonData {
    let library = learn::library::Library::scan(vault, chrono::Local::now().date_naive());
    library.lessons.into_iter().find(|l| l.lesson.title == TITLE).unwrap_or_default()
}

const HANDOUT: &str = "# Rebuild the engine\n\n## Goal\n\nWrite `Value` with `+` and `*` from an empty file, and its backward pass.\n\n## Spec\n\n- `Value(a) * Value(b)` and `+` build a graph; `backward()` fills `grad` on every node.\n\n## Parts\n\n### Part 1 · The engine (30 min)\n\n- check: python3 check_engine.py\n- stop when: the engine check passes.\n- skills: [[Engine closures]]\n\n### Part 2 · The order (20 min)\n\n- check: python3 check_order.py\n- stop when: the order check passes.\n- skills: [[Topological order]]\n\n## Hand in\n\n`engine.py`, and a line on what you'd test next.\n\n## Rubric\n\n- Each operation's local derivative is right (2) · skills: [[Engine closures]]\n- A reused node's gradient accumulates (`+=`) (1) · skills: [[Engine closures]]\n- `backward()` runs each node after everything that uses it (2) · skills: [[Topological order]] · uses: [[Engine closures]]\n";

fn pool(objective: &str, n: usize) -> String {
    (1..=n)
        .map(|i| {
            let uses = if objective == "Engine closures" && i == 1 { "- uses: [[Network classes]]\n" } else { "" };
            format!("## {objective} {i}\n\n- type: free-response\n- bloom: apply\n- difficulty: 3\n{uses}- source: \"https://karpathy.ai/zero-to-hero.html#{i}\"\n- provenance: course\n\nWhy does `{objective}` matter in case {i}?\n\n### Answer\n\nBecause of case {i}.\n\n### Rubric\n\n- Names case {i} (1).\n\n### Explanation\n\nCase {i}.\n")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub async fn run(d: &mut Driver, vault: &Path, log: &Path, tutor: &str, cx: &mut AsyncApp) {
    let folder = format!("Learning/{TITLE}");
    let lesson_path = format!("{folder}/{TITLE}.md");
    let today = chrono::Local::now().date_naive();
    put(
        vault,
        &lesson_path,
        &learn::lesson::new_note(
            TITLE,
            "Rebuild a tiny autograd engine",
            learn::lesson::Pace { minutes: Some(60), finish_by: None },
            None,
            today,
        ),
    );

    // Skills with content, kind of knowledge and confusable skills.
    let atoms = json!({ "atoms": [
        { "kind": "skill", "title": "Engine closures", "bloom": "apply", "description": "Write each operation's `_backward` closure.", "knowledge": "concept",
          "content": [{ "kind": "video", "source": "https://www.youtube.com/watch?v=VMj-3S1tku0", "range": "00:00–25:00", "minutes": 25, "how": "code along", "before": "Predict a.grad for out = a*b." }, { "kind": "explainer", "source": "[[Engine closures.html]]", "minutes": 5, "purpose": "bridge" }] },
        { "kind": "skill", "title": "Topological order", "bloom": "apply", "description": "Order the graph so each node runs after its users.", "knowledge": "procedure", "requires": ["Engine closures"], "confusable": ["Network classes"] },
        { "kind": "skill", "title": "Network classes", "bloom": "apply", "description": "Compose Neuron, Layer and MLP.", "requires": ["Engine closures"] }
    ] });
    let (text, failed) = tool(d, vault, log, tutor, "write_atoms", atoms, cx).await;
    let data = scan(vault);
    let engine = data.atom_named("Engine closures").map(|i| data.atoms[i].clone());
    let order = data.atom_named("Topological order").map(|i| data.atoms[i].clone());
    let shaped =
        engine.as_ref().is_some_and(|a| {
            a.content.len() == 2
                && a.knowledge == Some(learn::atom::Knowledge::Concept)
                && a.content[0].range.as_deref() == Some("00:00–25:00")
                && a.content[1].purpose == Some(learn::atom::Purpose::Bridge)
        }) && order.as_ref().is_some_and(|a| a.confusable == ["Network classes"] && a.knowledge == Some(learn::atom::Knowledge::Procedure));
    d.ok(
        "write_atoms writes a skill's content (sources at their ranges, an explainer's purpose), knowledge and confusable skills",
        !failed && shaped,
        format!("{text} / {engine:?}"),
    );
    let bad = json!({ "atoms": [{ "title": "Engine closures", "content": [{ "kind": "podcast", "source": "https://example.com" }] }] });
    let (text, failed) = tool(d, vault, log, tutor, "write_atoms", bad, cx).await;
    d.ok(
        "write_atoms refuses a content kind it doesn't know, naming the supported ones and their doc",
        failed
            && text.contains("`kind` is one of video, reading, code-along, audio, explainer")
            && text.contains("docs/learn-course-design.md"),
        &text,
    );

    // An assignment, and a malformed one.
    let name = "Rebuild the engine";
    let files = json!({ "starter/engine.py": "class Value:\n    ...\n", "starter/check_engine.py": "import sys\nsys.exit(1)\n", "reference/engine.py": "class Value:\n    pass\n" });
    let args = json!({ "name": name, "handout": HANDOUT, "provenance": "adapted", "adapted": "micrograd's engine, two operations", "minutes": 50, "help": "hints", "capstone": true, "files": files });
    let (text, failed) = tool(d, vault, log, tutor, "write_assignment", args, cx).await;
    let a_path = format!("{folder}/Atoms/Assignments/{name}.md");
    let parsed = Assignment::parse(&a_path, &read(vault, &a_path));
    let hidden = format!("{folder}/Research/Assignments/{name}");
    let laid = parsed.as_ref().is_some_and(|a| {
        a.parts.len() == 2
            && a.rubric.len() == 3
            && a.tests == ["Engine closures", "Topological order"]
            && a.capstone
            && a.heading == "Rebuild the engine"
            && a.rubric[2].uses == ["Engine closures"]
    });
    d.ok(
        "write_assignment writes the handout, its tests from the rubric, and the starter and reference under Research/Assignments/",
        !failed
            && laid
            && vault.join(format!("{hidden}/starter/engine.py")).is_file()
            && vault.join(format!("{hidden}/reference/engine.py")).is_file(),
        format!("{text} / {parsed:?}"),
    );
    let broken = HANDOUT
        .replace("- stop when: the order check passes.\n", "")
        .replace(" · skills: [[Topological order]] · uses: [[Engine closures]]", " · skills: [[Calculus]]");
    let (text, failed) = tool(
        d,
        vault,
        log,
        tutor,
        "write_assignment",
        json!({ "name": "Broken engine", "handout": broken, "files": { "solutions/x.py": "x" } }),
        cx,
    )
    .await;
    d.ok(
        "write_assignment refuses a part with no stopping point and a criterion naming no skill of the lesson",
        failed
            && text.contains("Part 2 has no `stop when:`")
            && text.contains("Calculus isn't a skill atom")
            && !vault.join(format!("{folder}/Atoms/Assignments/Broken engine.md")).exists(),
        &text,
    );

    // The learner starts it (the assignment page's Open workspace), is helped, and hands it in.
    let started = chrono::Utc::now() - chrono::Duration::hours(2);
    if let Some(a) = &parsed {
        let _ = assignment::ensure_workspace(vault, &folder, a);
        if let Ok(next) = assignment::start(&read(vault, &a_path), started) {
            put(vault, &a_path, &next);
        }
    }
    let (text, failed) = tool(
        d,
        vault,
        log,
        tutor,
        "record_help",
        json!({ "kind": "hint", "text": "Draw the graph for a*b+a first.", "assignment": name, "part": 1 }),
        cx,
    )
    .await;
    let helped =
        Assignment::parse(&a_path, &read(vault, &a_path)).and_then(|a| a.open_attempt().map(|t| t.help.clone())).unwrap_or_default();
    d.ok(
        "record_help puts a hint on the part of the attempt in progress",
        !failed
            && text.contains("part 1")
            && helped.len() == 1
            && helped[0].part == Some(1)
            && helped[0].kind == learn::evidence::HelpKind::Hint,
        format!("{text} / {helped:?}"),
    );
    let (text, failed) =
        tool(d, vault, log, tutor, "record_help", json!({ "kind": "nudge", "text": "x", "skill": "Engine closures" }), cx).await;
    d.ok(
        "record_help refuses a kind it doesn't know, naming the kinds",
        failed && text.contains("analogy, subproblem, hint, partial model, worked example, explanation"),
        &text,
    );
    let mut handed = read(vault, &a_path);
    if let Ok(next) = assignment::record_stuck(&handed, 2, "The order comes out reversed.") {
        handed = next;
    }
    let pass = CheckRun { passed: true, status: String::new(), output: "ok engine".into() };
    let fail = CheckRun { passed: false, status: "exit 1".into(), output: "FAIL order: expected [a, b], got [b, a]".into() };
    if let Ok(next) = assignment::hand_in(&handed, chrono::Utc::now() - chrono::Duration::hours(1), &[(1, pass), (2, fail)], Some(55)) {
        put(vault, &a_path, &next);
    }
    if let Some(a) = Assignment::parse(&a_path, &read(vault, &a_path)) {
        let _ = std::fs::write(vault.join(a.workspace_path(&folder)).join("engine.py"), "class Value:\n    def __mul__(self, o): ...\n");
        let _ = assignment::snapshot(vault, &folder, &a, 1);
    }
    let submitted = Assignment::parse(&a_path, &read(vault, &a_path));
    let message = submitted.as_ref().map(|a| crate::learn::agents::assignment_submitted_message(a, 0)).unwrap_or_default();
    d.ok(
        "assignment_submitted tells the tutor the attempt's checks, help and stuck points, and to grade every criterion",
        message.starts_with("<learn_event type=\"assignment_submitted\"")
            && message.contains("attempt 1 of [[")
            && message.contains("part 1 passed, part 2 failed (exit 1)")
            && message.contains("Help given: part 1 (hint)")
            && message.contains("Stuck points on part 2")
            && message.contains("grade all 3 rubric criteria with grade_assignment"),
        &message,
    );
    let (text, failed) = tool(d, vault, log, tutor, "read_results", json!({ "assignment": name }), cx).await;
    d.ok(
        "read_results shows an attempt: the files handed in at their snapshot, checks' output, help, stuck points, and what waits for grades",
        !failed && text.contains("Files handed in (snapshot in") && text.contains("engine.py") && text.contains("Check part 2: failed (exit 1)") && text.contains("FAIL order") && text.contains("Help on part 1: hint") && text.contains("Stuck on part 2") && text.contains("Waiting for grades: criteria 1, 2, 3"),
        &text,
    );

    // The tutor grades it: scored once, a redo for the helped and the failed part.
    let grades = json!({ "assignment": name, "feedback": "The engine is right; the order is reversed at the step where you append before visiting children.", "criteria": [
        { "criterion": 1, "grade": 1, "state": "sound" },
        { "criterion": 2, "grade": 0.5, "state": "slip", "feedback": "`+=` on one operand only." },
        { "criterion": 3, "grade": 0, "state": "gap", "gap": "Engine closures", "feedback": "The order needs each node's users first." }
    ] });
    let (text, failed) = tool(d, vault, log, tutor, "grade_assignment", grades.clone(), cx).await;
    let graded = Assignment::parse(&a_path, &read(vault, &a_path));
    let redo = graded.as_ref().and_then(|a| a.redo.clone());
    let attempt = graded.as_ref().and_then(|a| a.attempts.first().cloned());
    d.ok(
        "grade_assignment scores the attempt once, with each criterion's state and gap, and schedules the redo of the helped and failed parts",
        !failed && text.contains("scored and recorded once") && text.contains("Each skill's measure now") && redo.as_ref().is_some_and(|r| r.parts == [1, 2]) && attempt.as_ref().is_some_and(|t| t.graded.is_some() && t.score.is_some_and(|s| (s - 0.5).abs() < 1e-3) && t.grades.iter().any(|g| g.criterion == 3 && g.gap.as_deref() == Some("Engine closures"))),
        format!("{text} / {redo:?}"),
    );
    let (text, failed) = tool(d, vault, log, tutor, "grade_assignment", grades, cx).await;
    d.ok("grade_assignment refuses an attempt already graded", failed && text.contains("already graded"), &text);

    // Help and evidence from conversation.
    let (text, failed) = tool(d, vault, log, tutor, "record_help", json!({ "kind": "worked example", "text": "A Layer of two Neurons, built step by step.", "skill": "Network classes", "why": "its estimate is under the pass bar" }), cx).await;
    let evidence_path = format!("{folder}/Evidence.md");
    d.ok(
        "record_help on a skill writes a help line with its kind in Evidence.md",
        !failed
            && read(vault, &evidence_path)
                .contains("[[Network classes]] · worked example (its estimate is under the pass bar) · \"A Layer of two Neurons"),
        format!("{text} / {}", read(vault, &evidence_path)),
    );
    let evidence = json!({ "skill": "Network classes", "grade": 1, "kind": "explanation", "assistance": "unaided", "difficulty": 3, "note": "explained why parameters() must gather every layer", "quote": "MLP.parameters has to collect each Layer's neurons' w and b, or the step never updates them" });
    let (text, failed) = tool(d, vault, log, tutor, "record_evidence", evidence.clone(), cx).await;
    let log_text = read(vault, &evidence_path);
    d.ok("record_evidence writes what the learner produced as an Evidence.md entry, and reports the skill's measure", !failed && log_text.contains("[[Network classes]] · grade 1 · explanation · unaided · difficulty 3 · \"explained why parameters() must gather every layer") && text.contains("estimate"), format!("{text} / {log_text}"));
    let mut empty = evidence.clone();
    empty["note"] = json!("");
    let (text, failed) = tool(d, vault, log, tutor, "record_evidence", empty, cx).await;
    d.ok("record_evidence refuses an empty note", failed && text.contains("the `note` is empty"), &text);
    let mut agreed = evidence.clone();
    agreed["quote"] = json!("Yes, that makes sense!");
    let (text, failed) = tool(d, vault, log, tutor, "record_evidence", agreed, cx).await;
    d.ok("record_evidence refuses agreement as evidence", failed && text.contains("agreement"), &text);
    let mut parroted = evidence.clone();
    parroted["quote"] = json!("Tool record_evidence failed");
    let (text, failed) = direct(vault, tutor, "record_evidence", parroted, cx).await;
    d.ok(
        "record_evidence refuses a quote found only in the tutor's own messages",
        failed && text.contains("from your own messages"),
        &text,
    );

    // Pools; a placement's candidates, a quiz refused one of them, a re-check with groups and uses.
    for objective in ["Engine closures", "Topological order"] {
        let _ =
            tool(d, vault, log, tutor, "add_pool_questions", json!({ "objective": objective, "questions": pool(objective, 3) }), cx).await;
        let path = format!("{folder}/Research/Questions/{objective}.md");
        put(vault, &path, &read(vault, &path).replace("- provenance: course", "- provenance: course\n- verified: 2026-11-02"));
    }
    let placement = json!({ "kind": "placement", "questions": ["Engine closures#Q1", "Engine closures#Q2", "Topological order#Q1", "Topological order#Q2"] });
    let (text, failed) = tool(d, vault, log, tutor, "write_test", placement, cx).await;
    let placement_note = read(vault, &format!("{folder}/Atoms/Quizzes/Placement {TITLE}.md"));
    let pools_unused = !read(vault, &format!("{folder}/Research/Questions/Engine closures.md")).contains("- used:");
    d.ok(
        "write_test writes a placement as a candidate set, leaving its candidates unused in their pools",
        !failed
            && placement_note.contains("kind: placement")
            && placement_note.matches("## Question").count() == 4
            && pools_unused
            && text.contains("stay unused"),
        &text,
    );
    let (text, failed) = tool(
        d,
        vault,
        log,
        tutor,
        "write_test",
        json!({ "kind": "placement", "questions": ["Engine closures#Q3", "Topological order#Q3"] }),
        cx,
    )
    .await;
    d.ok("write_test refuses a placement with one candidate for a skill", failed && text.contains("two or more"), &text);
    let (text, failed) = tool(d, vault, log, tutor, "write_test", json!({ "questions": ["Engine closures#Q1"] }), cx).await;
    d.ok(
        "write_test refuses a question that is a candidate in an unfinished placement",
        failed && text.contains("is a candidate in"),
        &text,
    );
    let (text, failed) =
        tool(d, vault, log, tutor, "write_test", json!({ "recheck": true, "questions": ["Engine closures#Q3"] }), cx).await;
    d.ok("write_test refuses a re-check without targets", failed && text.contains("needs `targets`"), &text);
    let recheck = json!({ "recheck": true, "targets": ["a reused node's gradient accumulates"], "questions": ["Engine closures#Q3", "Topological order#Q3"], "groups": { "Engine closures#Q3": "listing", "Topological order#Q3": "listing" }, "uses": { "Topological order#Q3": ["Engine closures"] } });
    let (text, failed) = tool(d, vault, log, tutor, "write_test", recheck, cx).await;
    let recheck_path = format!("{folder}/Atoms/Quizzes/Re-check Engine closures.md");
    let parsed_test = learn::test_atom::TestAtom::parse(&recheck_path, &read(vault, &recheck_path));
    let shaped = parsed_test.as_ref().is_some_and(|t| {
        t.recheck
            && t.targets == ["a reused node's gradient accumulates"]
            && t.questions.iter().all(|q| q.group.as_deref() == Some("listing"))
            && t.questions[1].uses == ["Engine closures"]
    });
    d.ok(
        "write_test writes a re-check with its targets, a group and uses, and marks its questions used",
        !failed
            && shaped
            && read(vault, &format!("{folder}/Research/Questions/Topological order.md"))
                .contains("- used: \"[[Re-check Engine closures]]\""),
        format!("{text} / {parsed_test:?}"),
    );

    // Practices: their own pool questions, written after a content item by the rules.
    let practice_pool = |n: usize, extra: &str| {
        (1..=n)
            .map(|i| format!("## Practice {i}\n\n- type: free-response\n- bloom: apply\n- difficulty: 2\n- time: 4m\n{extra}- source: \"https://karpathy.ai/zero-to-hero.html#p{i}\"\n- provenance: course\n\nWrite the `_backward` for `*` in case {i}.\n\n### Answer\n\n`self.grad += other.data * out.grad`.\n\n### Rubric\n\n- Accumulates with `+=` (1).\n\n### Explanation\n\nThe local derivative times the output's gradient.\n"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let (text, failed) = tool(
        d,
        vault,
        log,
        tutor,
        "add_pool_questions",
        json!({ "objective": "Engine closures", "questions": practice_pool(1, "- for: drill\n") }),
        cx,
    )
    .await;
    d.ok("add_pool_questions refuses a `for:` other than practice", failed && text.contains("`for:` is practice"), &text);
    let measuring = scan(vault).pools.iter().find(|p| p.objective == "Engine closures").map(|p| p.ready()).unwrap_or(0);
    let (text, failed) = tool(
        d,
        vault,
        log,
        tutor,
        "add_pool_questions",
        json!({ "objective": "Engine closures", "questions": practice_pool(3, "- for: practice\n") }),
        cx,
    )
    .await;
    let pool_path = format!("{folder}/Research/Questions/Engine closures.md");
    put(
        vault,
        &pool_path,
        &read(vault, &pool_path).replace("\n\nWrite the `_backward`", "\n- verified: 2026-11-02\n\nWrite the `_backward`"),
    );
    let ready = scan(vault).pools.iter().find(|p| p.objective == "Engine closures").map(|p| (p.ready(), p.ready_practice()));
    d.ok(
        "add_pool_questions keeps practice questions apart: checks don't count them",
        !failed && ready == Some((measuring, 3)),
        format!("{text} / {ready:?}"),
    );
    let (text, failed) =
        tool(d, vault, log, tutor, "write_test", json!({ "kind": "practice", "questions": ["Engine closures#Q4"] }), cx).await;
    d.ok("write_test refuses a practice without `after`", failed && text.contains("A practice needs `after`"), &text);
    let (text, failed) = tool(
        d,
        vault,
        log,
        tutor,
        "write_test",
        json!({ "kind": "practice", "after": 1, "questions": ["Engine closures#Q4", "Engine closures#Q5", "Engine closures#Q6"] }),
        cx,
    )
    .await;
    d.ok("write_test refuses a practice over 10 minutes", failed && text.contains("at most 10 minutes"), &text);
    let (text, failed) = tool(d, vault, log, tutor, "write_test", json!({ "questions": ["Engine closures#Q4"] }), cx).await;
    d.ok("write_test refuses a practice question in a check", failed && text.contains("set aside for practices"), &text);
    let (text, failed) = tool(d, vault, log, tutor, "write_test", json!({ "kind": "practice", "after": "https://www.youtube.com/watch?v=VMj-3S1tku0 · 00:00–25:00", "questions": ["Engine closures#Q4", "Engine closures#Q5"] }), cx).await;
    let practice_path = format!("{folder}/Atoms/Quizzes/Practice Engine closures.md");
    let practice = learn::test_atom::TestAtom::parse(&practice_path, &read(vault, &practice_path));
    d.ok(
        "write_test writes a practice after its content item, and says it never counts toward mastery",
        !failed
            && practice.as_ref().is_some_and(|t| {
                t.is_practice()
                    && t.after.as_deref() == Some("https://www.youtube.com/watch?v=VMj-3S1tku0 · 00:00–25:00")
                    && t.questions.len() == 2
            })
            && text.contains("doesn't count toward mastery"),
        format!("{text} / {practice:?}"),
    );
    let (text, failed) =
        tool(d, vault, log, tutor, "write_test", json!({ "kind": "practice", "after": 1, "questions": ["Engine closures#Q6"] }), cx).await;
    d.ok("write_test refuses a second practice after the same item", failed && text.contains("one per content item"), &text);
    let (text, failed) =
        tool(d, vault, log, tutor, "write_test", json!({ "kind": "practice", "after": 2, "questions": ["Engine closures#Q6"] }), cx).await;
    d.ok(
        "write_test refuses a practice after under 10 minutes of study since the previous one",
        failed && text.contains("at least 10 minutes of study") && text.contains("there are 5"),
        &text,
    );
    let (text, _) = tool(d, vault, log, tutor, "lesson_status", json!({}), cx).await;
    d.ok(
        "lesson_status numbers a skill's content with its minutes and the practice after an item",
        text.contains("1 Watch")
            && text.contains(", 25 min, then practice [[Practice Engine closures]]")
            && text.contains("ready for practices"),
        &text,
    );

    // The learner takes the re-check (the test page's answers), then the tutor grades with states.
    let mut test_text = read(vault, &recheck_path);
    for (i, answer) in ["Each `+=` adds the path's contribution.", "Visit the node, then its children."].iter().enumerate() {
        let start = test_text.len() - learn::props::body(&test_text).len();
        let response = Response {
            answered: Some(chrono::Utc::now()),
            answer: (*answer).to_owned(),
            seconds: 90,
            thoughts: "I think so.".into(),
            ..Default::default()
        };
        if let Some(body) = learn::question::with_response(&test_text[start..], i, &response) {
            test_text = format!("{}{body}", &test_text[..start]);
        }
    }
    let mut data = scan(vault);
    if let Some(ti) = data.test_named("Re-check Engine closures")
        && let Some(answered) = learn::test_atom::TestAtom::parse(&recheck_path, &test_text)
    {
        data.tests[ti] = answered;
    }
    if let Some(ti) = data.test_named("Re-check Engine closures")
        && let Ok(learn::grading::Finished::Waiting { files, .. }) = learn::grading::finish(
            &data,
            ti,
            &test_text,
            &learn::schedule::Scheduler::default(),
            chrono::Utc::now(),
            chrono::Local::now().naive_local(),
            |p| Ok(read(vault, p)),
        )
    {
        for (path, text) in files {
            put(vault, &path, &text);
        }
    }
    let (text, failed) = tool(
        d,
        vault,
        log,
        tutor,
        "grade_answers",
        json!({ "test": "Re-check Engine closures", "grades": [{ "question": 2, "grade": 0, "feedback": "x", "state": "gap" }] }),
        cx,
    )
    .await;
    d.ok(
        "grade_answers refuses a gap state without the prerequisite it names",
        failed && text.contains("names the missing prerequisite"),
        &text,
    );
    let grades = json!({ "test": "Re-check Engine closures", "grades": [
        { "question": 1, "grade": 1, "feedback": "Right: each path adds.", "state": "sound" },
        { "question": 2, "grade": 0, "feedback": "Children come first. Which node can run first?", "state": "gap", "gap": "Engine closures" }
    ] });
    let (text, failed) = tool(d, vault, log, tutor, "grade_answers", grades, cx).await;
    let note = read(vault, &recheck_path);
    d.ok(
        "grade_answers grades with states and a gap, scores the re-check, and reports each skill's measure and no progress",
        !failed
            && text.contains("scored and recorded")
            && text.contains("Each skill's measure now")
            && text.contains("no_progress: [[Topological order]]")
            && note.contains("- state: sound")
            && note.contains("- state: gap\n- gap: [[Engine closures]]"),
        format!("{text} / {note}"),
    );

    // The lesson as the tutor reads it.
    let (text, failed) = tool(d, vault, log, tutor, "lesson_status", json!({}), cx).await;
    d.ok(
        "lesson_status shows the grade and its parts, the next step, each skill's measure and history, the assignment's redo, the re-check's targets",
        !failed && text.contains("Grade: ") && text.contains("- capstone ") && text.contains("Next step: ") && text.contains("estimate ") && text.contains("(low ") && text.contains("in the measure:") && text.contains("[[Rebuild the engine]]") && text.contains("redo ") && text.contains("re-check (a reused node's gradient accumulates)") && text.contains("Recent decisions"),
        &text,
    );
    let (text, failed) = tool(d, vault, log, tutor, "read_results", json!({ "skill": "Network classes" }), cx).await;
    d.ok(
        "read_results on a skill shows its history, with the help that preceded an unaided success",
        !failed && text.contains("conversation: ") && text.contains("unaided success") && text.contains("help before it: worked example"),
        &text,
    );

    // A decision with a reorder, and its Undo.
    let before = read(vault, &lesson_path);
    let decision = json!({
        "title": "After [[Re-check Engine closures]] (50%)",
        "analysis": "Topological order failed twice in a row: the learner visits a node before its children.",
        "states": [{ "answer": "Question 2", "state": "gap", "gap": "Engine closures", "note": "visits the node first" }],
        "moves": [{ "move": "reorder", "plan": "Network classes before Topological order, so the order is met on a built graph." }, { "move": "requiz", "plan": "A re-check on the order after the repair." }],
        "changes": { "sequence": ["Engine closures", "Network classes", "Topological order"] }
    });
    let (text, failed) = tool(d, vault, log, tutor, "record_decision", decision.clone(), cx).await;
    let after = read(vault, &lesson_path);
    let store = crate::chat::Space::Learn.store_root();
    let decisions = learn::decision::parse_in(&read(vault, &learn::decision::path(&folder)), &store);
    let first = decisions.first().cloned().unwrap_or_default();
    let order = |text: &str| learn::lesson::Lesson::parse(&lesson_path, text).map(|l| l.sequence).unwrap_or_default();
    d.ok(
        "record_decision logs the analysis, states and moves in Decisions.md, applies the reorder, and keeps it undoable",
        !failed
            && order(&after) == ["Engine closures", "Network classes", "Topological order"]
            && first.moves == ["reorder", "requiz"]
            && first.undoable
            && first.states.iter().any(|s| s.contains("gap: [[Engine closures]]"))
            && first.changes.iter().any(|c| c.path == lesson_path),
        format!("{text} / {first:?}"),
    );
    let mut bad = decision.clone();
    bad["moves"] = json!([{ "move": "teleport", "plan": "x" }]);
    let (text, failed) = tool(d, vault, log, tutor, "record_decision", bad, cx).await;
    d.ok(
        "record_decision refuses a move outside the menu, naming the menu and its doc",
        failed && text.contains("`teleport` isn't a move") && text.contains("docs/learn-pipeline.md"),
        &text,
    );
    let mut unbacked = decision.clone();
    unbacked["moves"] = json!([{ "move": "requiz", "plan": "Soon." }]);
    let (text, failed) = tool(d, vault, log, tutor, "record_decision", unbacked, cx).await;
    d.ok("record_decision refuses a change no move makes", failed && text.contains("belongs to the move"), &text);
    let undone = learn::decision::undo(vault, &store, &folder, &first.id);
    let restored = read(vault, &lesson_path);
    let marked =
        learn::decision::parse(&read(vault, &learn::decision::path(&folder))).first().is_some_and(|d| d.id == first.id && d.undone);
    d.ok(
        "Undo restores the files the decision changed and marks it undone",
        undone.is_ok() && order(&restored) == order(&before) && marked,
        format!("{undone:?} / {:?}", order(&restored)),
    );

    // The events' texts.
    let data = scan(vault);
    let ti = data.test_named("Re-check Engine closures");
    let finished = ti.map(|ti| crate::learn::agents::test_finished_message_in(&data, ti, &[])).unwrap_or_default();
    d.ok(
        "test_finished carries each skill's new measure and a no_progress line when two occasions in a row made none",
        finished.contains("type=\"test_finished\"")
            && finished.contains("re-check")
            && finished.contains("It aimed at: a reused node's gradient accumulates")
            && finished.contains("Each skill's measure now")
            && finished.contains("no_progress: [[Topological order]]")
            && finished.contains("change what the learner studies"),
        &finished,
    );
    let idle = data.assignments.first().map(|a| crate::learn::agents::assignment_idle_message(a, 3)).unwrap_or_default();
    d.ok(
        "assignment_idle is a gentle check-in",
        idle.contains("type=\"assignment_idle\"")
            && idle.contains("hasn't changed in 3 days")
            && idle.contains("Check in once, gently")
            && idle.contains("Don't press"),
        &idle,
    );
    let returned = crate::learn::agents::returned_message(&data.lesson, 15);
    d.ok(
        "returned offers a placement, never forces one",
        returned.contains("type=\"returned\"")
            && returned.contains("after 15 days away")
            && returned.contains("offer a short placement")
            && returned.contains("never required"),
        &returned,
    );
    let disputed = crate::learn::agents::grade_disputed_message("Re-check Engine closures", "question 2", "I did name the children first.");
    let criterion = crate::learn::agents::grade_disputed_message(name, "criterion 3", "It was a slip.");
    d.ok(
        "grade_disputed asks for a re-grade with the reason in view, or the learner's grade stands",
        disputed.contains("type=\"grade_disputed\"")
            && disputed.contains("> I did name the children first.")
            && disputed.contains("re-grade it with grade_answers")
            && disputed.contains("their own grade then stands")
            && criterion.contains("grade_assignment with `regrade: true`"),
        &disputed,
    );
    let (text, failed) = tool(
        d,
        vault,
        log,
        tutor,
        "grade_assignment",
        json!({ "assignment": name, "regrade": true, "criteria": [{ "criterion": 2, "grade": 1, "state": "sound" }] }),
        cx,
    )
    .await;
    let regraded = Assignment::parse(&a_path, &read(vault, &a_path)).and_then(|a| a.attempts.first().and_then(|t| t.score));
    d.ok(
        "grade_assignment re-grades a disputed criterion of a scored attempt, recomputing its score",
        !failed && text.contains("Re-graded criteria 2") && regraded.is_some_and(|s| (s - 0.6).abs() < 1e-3),
        format!("{text} / {regraded:?}"),
    );
    let focus = format!("the lesson's graph, with [[{folder}/Atoms/Skills/Topological order|Topological order]] selected");
    let context = crate::learn::agents::lesson_context(
        &learn::library::Library { lessons: vec![data.clone()], ..Default::default() },
        &lesson_path,
        &learn::schedule::Scheduler::default(),
        Some(&focus),
    )
    .unwrap_or_default();
    d.ok(
        "the lesson context carries the next step and the measure of the skill being looked at",
        context.contains("lesson next step: ") && context.contains("measure of [[") && context.contains("Topological order]]: estimate"),
        &context,
    );

    // Leave the vault as the checks after this one expect it.
    let _ = std::fs::remove_dir_all(vault.join(&folder));
    crate::index::of(vault).touched([lesson_path]);
}
