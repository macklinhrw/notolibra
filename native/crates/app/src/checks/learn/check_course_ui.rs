//! The hidden check of lessons shaped like courses (docs/learn-course-design.md;
//! part of `NOTOLIBRA_LEARN_TEST=1`, alone with `NOTOLIBRA_LEARN_ONLY=course`):
//! a scratch lesson written as the agents write one, driven through the
//! pages with real keys where the pages have them.
//!
//! - **A placement** asked adaptively: it starts in the middle of the
//!   graph, chooses each question after the last answer, takes "I don't
//!   know" (D), and stops; finishing leaves only the questions asked in the
//!   note, marks them used in their pools and leaves the rest unused.
//! - **A skill's page** and its card: the estimate, range and history.
//! - **A study step:** a prediction typed and kept in the skill's note, an
//!   item marked done (D).
//! - **A practice** after that item (`learn::practice`): offered at once
//!   (the focus stays, P opens it), taken with one miss, scored with its
//!   own review schedule and no evidence or review for the skill, told to
//!   the tutor (`practice_finished`); the Practice tab lists it by scope
//!   and unit; a review asks the miss again and moves its schedule.
//! - **An assignment** from fresh to handed in: Start, a part's check run
//!   with R (failing, then passing once the workspace is fixed), a stuck
//!   point typed and noted, Hand in with H and Return (the workspace
//!   snapshotted, every check run), a tutor's grade, Grade it myself on the
//!   rest (a redo scheduled for the part that had help), Disagree on the
//!   tutor's grade, and Start redo (a fresh copy of the starter files).
//! - **An idle assignment** told once (`idle_told` written).
//! - **Finishing:** a self-graded assignment that leaves the lesson's grade
//!   finished writes `status: done`.
//! - **The dashboard's grade and next step, and the Decisions tab** with Undo.
//!
//! Pictures: `native-learn-window-course-*.png`, at full size, and the
//! assignment page at 520 pt.

use crate::capture::mac;
use crate::checks::code::check::{Driver, key_code};
use crate::learn::LearnPane;
use crate::learn::pane::Page;
use gpui_kit::*;
use std::path::Path;

/// `NOTOLIBRA_LEARN_ONLY=course`: only this check runs.
pub fn only() -> bool {
    std::env::var("NOTOLIBRA_LEARN_ONLY").is_ok_and(|v| v == "course")
}

pub(super) fn look<R>(view: &Entity<LearnPane>, cx: &mut AsyncApp, f: impl FnOnce(&LearnPane, &App) -> R) -> R {
    cx.update(|cx| f(view.read(cx), cx))
}

pub(super) fn with<R>(
    d: &Driver,
    view: &Entity<LearnPane>,
    cx: &mut AsyncApp,
    f: impl FnOnce(&mut LearnPane, &mut Window, &mut Context<LearnPane>) -> R,
) -> Option<R> {
    let view = view.clone();
    d.with_window(cx, |window, cx| view.update(cx, |pane, cx| f(pane, window, cx)))
}

/// A note's property, as the notes are read (quoted or not).
fn prop(vault: &Path, path: &str, key: &str) -> Option<String> {
    learn::props::Props::read(&read(vault, path)).text(key).map(str::to_owned)
}

fn read(vault: &Path, path: &str) -> String {
    std::fs::read_to_string(vault.join(path)).unwrap_or_default()
}

fn write(vault: &Path, path: &str, text: &str) {
    if let Some(parent) = vault.join(path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(vault.join(path), text);
}

/// A key by its character (letters and digits), through the window.
fn press(d: &Driver, ch: char) {
    if let Some((code, _)) = key_code(ch) {
        d.key(code, &ch.to_string(), 0);
    }
}

/// Scrolls the page under the study column down by `by` points (the
/// practice card sits under its item, below the fold in a picture).
fn scroll_down(d: &Driver, by: f32, cx: &mut AsyncApp) {
    let event = PlatformInput::ScrollWheel(ScrollWheelEvent {
        position: point(px(800.), px(600.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-by))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
    });
    d.with_window(cx, |window, cx| window.dispatch_event(event, cx));
    d.draw();
}

fn enter(d: &Driver) {
    d.key(36, "\r", 0);
}

fn escape(d: &Driver) {
    d.key(53, "\u{1b}", 0);
}

/// Writes `paths` (already on disk) into the index and waits for a scan.
pub(super) async fn rescan(d: &Driver, view: &Entity<LearnPane>, vault: &Path, paths: Vec<String>, cx: &mut AsyncApp) {
    let scans = look(view, cx, |p, _| p.scans);
    crate::index::of(vault).touched(paths);
    d.until(6000, cx, |cx| look(view, cx, |p, _| p.scans > scans)).await;
    d.frames(120, cx).await;
}

pub(super) const LESSON: &str = "Course pages";
const SKILLS: [&str; 5] = ["Read shapes", "Index tensors", "Build the table", "Train the model", "Sample names"];

pub(super) fn folder() -> String {
    format!("Learning/{LESSON}")
}

/// The scratch lesson: five skills in a chain (the first with content to
/// study), a placement on all five drawn from their pools, an assignment
/// with starter files and checks, and an idle one.
pub(super) fn write_fixture(vault: &Path) -> Vec<String> {
    let f = folder();
    let mut written = Vec::new();
    let sequence = SKILLS.iter().map(|s| format!("\"[[{s}]]\"")).collect::<Vec<_>>().join(", ");
    let lesson = format!(
        "---\ntype: lesson\ngoal: \"I want to build a character-level language model\"\nstatus: active\ncreated: 2026-11-01\nminutes_per_day: 60\nnew_per_day: 10\nreviews_per_day: 100\nmastery_threshold: 0.8\nsequence: [{sequence}]\n---\n# {LESSON}\n"
    );
    write(vault, &format!("{f}/{LESSON}.md"), &lesson);
    written.push(format!("{f}/{LESSON}.md"));
    for (i, name) in SKILLS.iter().enumerate() {
        let requires = if i == 0 { "[]".to_owned() } else { format!("[\"[[{}]]\"]", SKILLS[i - 1]) };
        let extra = if i == 0 {
            "knowledge: concept\nframing: \"Every later step reads and reshapes tensors: get the shapes right first, and the rest is bookkeeping. Watch how the batch dimension travels.\"\ncontent:\n  - kind: reading\n    source: \"[[Sources/Shapes notes.pdf]]\"\n    range: \"§2, pp. 5–7\"\n    minutes: 20\n    how: read\n    before: \"Predict the shape of `C[X]` when `X` is (32, 3) and `C` is (27, 2).\"\n  - kind: video\n    source: \"https://www.youtube.com/watch?v=TCH_1BHY58I\"\n    range: \"01:48–32:17\"\n    minutes: 31\n    how: code along\n".to_owned()
        } else {
            String::new()
        };
        let note = format!(
            "---\ntype: skill-atom\nlesson: \"[[{LESSON}]]\"\nbloom: apply\nrequires: {requires}\n{extra}---\nUse {} in real code, unaided, and explain each step.\n",
            name.to_lowercase()
        );
        let path = format!("{f}/Atoms/Skills/{name}.md");
        write(vault, &path, &note);
        written.push(path);
    }
    // The placement's candidates: four multiple-choice per skill, each from its pool.
    let mut questions = String::new();
    let mut n = 0;
    for name in SKILLS {
        let mut pool = format!("---\ntype: question-pool\nlesson: \"[[{LESSON}]]\"\nobjective: \"[[{name}]]\"\n---\n# Questions: {name}\n");
        for k in 1..=4 {
            n += 1;
            let fields = format!(
                "- type: multiple-choice\n- objective: [[{name}]]\n- bloom: apply\n- difficulty: 3\n- source: \"[[Sources/Shapes notes.pdf]]\"\n"
            );
            let rest = format!(
                "\nOn {name}, question {k}: which is right?\n\n- [x] The right one\n- [ ] A near miss\n- [ ] Another\n- [ ] A third\n\n### Explanation\n\nThe first.\n"
            );
            pool.push_str(&format!("\n## Q{k}\n\n{fields}- provenance: original\n- verified: 2026-11-01\n{rest}"));
            questions.push_str(&format!("## Question {n}\n\n{fields}- pool: \"[[{f}/Research/Questions/{name}#Q{k}]]\"\n{rest}"));
            questions.push('\n');
        }
        let path = format!("{f}/Research/Questions/{name}.md");
        write(vault, &path, &pool);
        written.push(path);
    }
    let tests = SKILLS.iter().map(|s| format!("\"[[{s}]]\"")).collect::<Vec<_>>().join(", ");
    let placement = format!(
        "---\ntype: test-atom\nlesson: \"[[{LESSON}]]\"\nkind: placement\ntests: [{tests}]\nstatus: pending\nstarted: null\ntaken: null\nscore: null\n---\n# Placement {LESSON}\n\n{questions}"
    );
    let path = format!("{f}/Atoms/Quizzes/Placement {LESSON}.md");
    write(vault, &path, &placement);
    written.push(path);
    // The assignment, its starter files and checks.
    let assignment = format!(
        "---\ntype: assignment-atom\nlesson: \"[[{LESSON}]]\"\ntests: [\"[[Train the model]]\", \"[[Sample names]]\"]\nsource: \"[[Sources/Shapes notes.pdf]]\"\nprovenance: adapted\nadapted: \"the lecture's exercise E02, split into a loop and sampling\"\nworkspace: \"Assignments/Build the loop\"\nminutes: 90\nhelp: hints\ncapstone: false\nstatus: assigned\n---\n# Build the training loop and sample from it\n\n## Goal\n\nWrite the training loop from an empty file, train it until the loss falls under **2.5**, then sample names from the model.\n\n## Spec\n\n- `loop.py` trains for 200 steps on `names.txt`.\n- The loss after training is under $2.5$.\n- `sample.py` prints ten names.\n\n## Parts\n\n### Part 1 · The loop (50 min)\n\n- check: sh check1.sh\n- stop when: the check says the loop is done.\n- skills: [[Train the model]]\n\nZero the gradients before each backward pass (the skill: [[{f}/Atoms/Skills/Train the model|Train the model]]).\n\n### Part 2 · Sampling (40 min)\n\n- check: sh check2.sh\n- stop when: ten names print.\n- skills: [[Sample names]]\n\n## Hand in\n\n`loop.py` and `sample.py`, and a line on what you'd try next.\n\n## Rubric\n\n- The loop zeroes gradients, rebuilds the loss each step, and the loss falls (2) · skills: [[Train the model]]\n- Sampling draws from the model's distribution with `torch.multinomial` (1) · skills: [[Sample names]]\n- The learning rate is chosen from a sweep, not guessed (1) · skills: [[Train the model]]\n"
    );
    let path = format!("{f}/Atoms/Assignments/Build the loop.md");
    write(vault, &path, &assignment);
    written.push(path);
    let hidden = format!("{f}/Research/Assignments/Build the loop");
    write(vault, &format!("{hidden}/starter/loop.py"), "# Write the training loop here.\n");
    write(vault, &format!("{hidden}/starter/sample.py"), "# Sample ten names here.\n");
    write(
        vault,
        &format!("{hidden}/starter/check1.sh"),
        "if grep -q 'done' loop.py; then echo 'ok: the loop is done'; exit 0; fi\necho 'FAIL: loop.py has no training loop yet (expected the loss to fall under 2.5)'\nexit 1\n",
    );
    write(vault, &format!("{hidden}/starter/check2.sh"), "echo 'ok: ten names'\nexit 0\n");
    write(vault, &format!("{hidden}/reference.py"), "# The reference loop.\n");
    // A practice after Read shapes' reading (20 minutes of study, at least the 10 a practice needs): two questions, 4 minutes.
    let mc = |n: usize, prompt: &str, right: &str, wrong: &str| {
        format!(
            "## Question {n}\n\n- type: multiple-choice\n- objective: [[Read shapes]]\n- bloom: apply\n- difficulty: 2\n- time: 2m\n- source: \"[[Sources/Shapes notes.pdf]]\"\n\n{prompt}\n\n- [x] {right}\n- [ ] {wrong}\n- [ ] (27, 3, 2)\n\n### Explanation\n\nEach index in `X` picks a row of `C`.\n"
        )
    };
    let practice = format!(
        "---\ntype: test-atom\nlesson: \"[[{LESSON}]]\"\nkind: practice\nafter: \"[[Sources/Shapes notes.pdf]] · §2, pp. 5–7\"\ntests: [\"[[Read shapes]]\"]\nstatus: pending\nstarted: null\ntaken: null\nscore: null\n---\n# Practice Read shapes\n\n{}\n{}",
        mc(1, "What is the shape of `C[X]` when `X` is (32, 3) and `C` is (27, 2)?", "(32, 3, 2)", "(32, 2)"),
        mc(2, "What is the shape of `C[X]` when `X` is (5,) and `C` is (27, 2)?", "(5, 2)", "(27, 5)")
    );
    let path = format!("{f}/Atoms/Quizzes/Practice Read shapes.md");
    write(vault, &path, &practice);
    written.push(path);
    // An assignment started five days ago, untouched since.
    let started = (chrono::Utc::now() - chrono::Duration::days(5)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let idle = format!(
        "---\ntype: assignment-atom\nlesson: \"[[{LESSON}]]\"\ntests: [\"[[Read shapes]]\"]\nworkspace: \"Assignments/Idle work\"\nminutes: 30\nstatus: started\n---\n# Idle work\n\n## Goal\n\nSomething started and left.\n\n## Parts\n\n### Part 1 · All of it (30 min)\n\n- stop when: it's done.\n- skills: [[Read shapes]]\n\n## Rubric\n\n- It's done (1) · skills: [[Read shapes]]\n\n## Attempts\n\n### Attempt 1\n\n- started: {started}\n"
    );
    let path = format!("{f}/Atoms/Assignments/Idle work.md");
    write(vault, &path, &idle);
    written.push(path);
    let file = vault.join(format!("{f}/Assignments/Idle work/notes.md"));
    write(vault, &format!("{f}/Assignments/Idle work/notes.md"), "Started.\n");
    if let Ok(handle) = std::fs::File::options().write(true).open(&file) {
        let _ = handle.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(5 * 86_400));
    }
    written
}

/// The practice after Read shapes' reading: offered once the item is done,
/// taken with one miss (scored, scheduled, never evidence), on the Practice
/// tab, then reviewed.
async fn practice(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, lesson_path: &str, shapes: &str, cx: &mut AsyncApp) {
    let practice_path = format!("{}/Atoms/Quizzes/Practice Read shapes.md", folder());
    let skill = |p: &LearnPane| -> Option<(usize, usize, usize)> {
        let library = p.library_for_test();
        let li = library.lesson_at(lesson_path)?;
        let data = &library.lessons[li];
        Some((li, data.atom_named("Read shapes")?, data.test_named("Practice Read shapes")?))
    };
    let (step, before) = look(view, cx, |p, _| {
        let (li, ai, _) = skill(p)?;
        let data = &p.library_for_test().lessons[li];
        let step = data.next_step(&p.scheduler, chrono::Utc::now()).map(|s| data.step_label(&s));
        let measure = data.measure(ai);
        Some((step, (measure.items, data.atoms[ai].memory.reps)))
    })
    .unzip();
    d.ok(
        "course: once its item is done, the practice is offered before the next item",
        look(view, cx, |p, _| {
            skill(p).and_then(|(li, ai, t)| (p.library_for_test().lessons[li].practice_now(ai) == Some(t)).then_some(()))
        })
        .is_some(),
        format!("{step:?}"),
    );
    with(d, view, cx, |p, window, cx| p.open_skill(shapes, window, cx));
    d.frames(150, cx).await;
    scroll_down(d, 700., cx);
    d.frames(80, cx).await;
    d.shot("course-study-practice", None, cx).await;
    // P opens it; a miss on the first question, the second right.
    press(d, 'p');
    d.frames(150, cx).await;
    let opened = look(view, cx, |p, _| p.test_for_test().map(|t| t.0));
    d.ok("course: P on the study page opens the item's practice", opened.as_deref() == Some("Practice Read shapes"), format!("{opened:?}"));
    press(d, '2');
    d.frames(40, cx).await;
    enter(d);
    d.frames(80, cx).await;
    press(d, '1');
    d.frames(40, cx).await;
    enter(d);
    d.frames(250, cx).await;
    d.shot("course-practice-results", None, cx).await;
    let note = learn::test_atom::TestAtom::parse(&practice_path, &read(vault, &practice_path));
    let scheduled = note
        .as_ref()
        .is_some_and(|t| t.status == learn::test_atom::Status::Taken && learn::practice::is_scheduled(t) && t.memory.due.is_some());
    d.ok("course: a missed practice is scored and gets its own review schedule in its note", scheduled, format!("{note:?}"));
    let (after, message) = look(view, cx, |p, _| {
        let (li, ai, t) = skill(p)?;
        let data = &p.library_for_test().lessons[li];
        Some(((data.measure(ai).items, data.atoms[ai].memory.reps), crate::learn::agents::practice_finished_message(data, t)))
    })
    .unzip();
    d.ok(
        "course: a practice never counts toward mastery: no evidence and no review for its skill",
        after.is_some() && after == before,
        format!("{before:?} → {after:?}"),
    );
    let message = message.flatten().unwrap_or_default();
    d.ok(
        "course: practice_finished tells the tutor the miss, the item it followed, and to correct it briefly",
        message.starts_with("<learn_event type=\"practice_finished\"")
            && message.contains("Missed: question 1 (multiple-choice")
            && message.contains("right after \"Read")
            && message.contains("correct each miss in one short message"),
        &message,
    );
    escape(d);
    d.frames(120, cx).await;
    d.shot("course-skill-top", None, cx).await;
    scroll_down(d, 700., cx);
    d.frames(80, cx).await;
    d.shot("course-study-practice-missed", None, cx).await;
    // A skill page keeps its place across a workspace switch. Its pane isn't
    // drawn meanwhile, and gpui used to drop a hidden view's element state
    // (its scroll among them), so the page came back at its top (gpui-fast's
    // parked element state, native/vendor/README.md).
    let home = d.read(cx, |ws, _| ws.active_workspace().id.clone());
    let other = d.act(cx, |ws, window, cx| ws.create_workspace("Elsewhere", "", window, cx)).flatten();
    d.frames(30, cx).await;
    d.act(cx, |ws, window, cx| {
        ws.switch_workspace(&home, window, cx);
    });
    d.frames(30, cx).await;
    d.shot("course-skill-after-switch", None, cx).await;
    let picture = |name: &str| image::open(d.dir.join(format!("native-{}-window-{name}.png", d.tag))).ok().map(|i| i.to_rgba8());
    // The share of pixels that differ between two pictures (1 when either is missing).
    let differ = |a: &Option<image::RgbaImage>, b: &Option<image::RgbaImage>| match (a, b) {
        (Some(a), Some(b)) if a.dimensions() == b.dimensions() => {
            a.pixels().zip(b.pixels()).filter(|(p, q)| p != q).count() as f64 / (a.width() * a.height()).max(1) as f64
        }
        _ => 1.,
    };
    let (top, scrolled, after) =
        (picture("course-skill-top"), picture("course-study-practice-missed"), picture("course-skill-after-switch"));
    let (moved, kept) = (differ(&top, &scrolled), differ(&scrolled, &after));
    d.ok(
        "course: a skill page keeps its scroll across a workspace switch",
        moved > 0.01 && kept < 0.001,
        format!("scrolling changed {:.1}% of the window, the switch {:.2}%", moved * 100., kept * 100.),
    );
    if let Some(other) = other {
        d.act(cx, |ws, window, cx| {
            ws.delete_workspace(&other, window, cx);
        });
        d.frames(10, cx).await;
    }
    with(d, view, cx, |p, _, cx| p.close_skill(cx));
    d.frames(60, cx).await;

    // The Practice tab: missed, by unit.
    with(d, view, cx, |p, _, cx| p.show_course(lesson_path, cx));
    with(d, view, cx, |p, _, cx| {
        p.set_course_tab_for_test(crate::learn::course_page::PRACTICE, cx);
        p.set_practice_view_for_test(crate::learn::practice_view::MISSED, None, crate::learn::practice_view::BY_UNIT, cx);
    });
    d.frames(150, cx).await;
    let li = look(view, cx, |p, _| p.library_for_test().lesson_at(lesson_path)).unwrap_or(0);
    let rows = look(view, cx, |p, _| p.practice_rows_for_test(li));
    d.ok(
        "course: the Practice tab lists the missed practice with its skill and unit",
        rows.len() == 1 && rows[0].0 == "Read shapes" && rows[0].1.is_some() && rows[0].2,
        format!("{rows:?}"),
    );
    d.shot("course-practice-tab", None, cx).await;
    let unit = rows.first().and_then(|r| r.1);
    with(d, view, cx, |p, _, cx| {
        p.set_practice_view_for_test(crate::learn::practice_view::ALL, unit.map(|u| u + 1), crate::learn::practice_view::BY_DUE, cx)
    });
    let other = look(view, cx, |p, _| p.practice_rows_for_test(li));
    with(d, view, cx, |p, _, cx| {
        p.set_practice_view_for_test(crate::learn::practice_view::MISSED, None, crate::learn::practice_view::BY_DUE, cx)
    });
    d.ok("course: the Practice tab filters by unit", other.is_empty(), format!("{other:?}"));

    // A review: the miss asked again, its result the practice's next review.
    let t = look(view, cx, |p, _| skill(p).map(|s| s.2)).unwrap_or(0);
    let reps = note.as_ref().map_or(0, |n| n.memory.reps);
    with(d, view, cx, |p, window, cx| p.start_practice_review(li, t, window, cx));
    d.frames(150, cx).await;
    let review = look(view, cx, |p, _| p.test_for_test().map(|t| t.0)).unwrap_or_default();
    let questions = look(view, cx, |p, _| {
        let (li, ti) = p.library_for_test().lessons.iter().enumerate().find_map(|(li, d)| d.test_named(&review).map(|ti| (li, ti)))?;
        Some(p.library_for_test().lessons[li].tests[ti].questions.len())
    });
    d.ok(
        "course: Review asks the practice's missed question again",
        review.starts_with("Review Practice Read shapes") && questions == Some(1),
        format!("{review} / {questions:?}"),
    );
    d.shot("course-practice-review", None, cx).await;
    press(d, '1');
    d.frames(40, cx).await;
    enter(d);
    d.frames(250, cx).await;
    let next = learn::test_atom::TestAtom::parse(&practice_path, &read(vault, &practice_path)).map(|t| t.memory.reps);
    let quiet = look(view, cx, |p, _| {
        p.library_for_test()
            .lessons
            .get(li)
            .and_then(|d| d.test_named(&review).map(|ti| crate::learn::agents::practice_finished_message(d, ti)))
    })
    .flatten();
    d.ok(
        "course: a review's result is the practice's next review, and isn't reported to the tutor",
        next.is_some_and(|r| r > reps) && quiet.is_none(),
        format!("reps {reps} → {next:?}"),
    );
    escape(d);
    d.frames(100, cx).await;
    with(d, view, cx, |p, _, cx| p.set_course_tab_for_test(crate::learn::course_page::HOME, cx));
}

/// A lesson graded on one assignment alone, to see one finish.
fn write_finish_fixture(vault: &Path) -> Vec<String> {
    let f = "Learning/Finish check";
    let lesson = format!(
        "---\ntype: lesson\ngoal: \"Write one essay\"\nstatus: active\nmastery_threshold: 0.8\ngrading:{}\n---\n# Finish check\n",
        learn::lesson::grading_yaml(&[learn::lesson::GradingPart {
            part: learn::lesson::GradePart::Assignments,
            weight: 1.,
            required: true
        }])
    );
    write(vault, &format!("{f}/Finish check.md"), &lesson);
    write(
        vault,
        &format!("{f}/Atoms/Skills/Argue.md"),
        "---\ntype: skill-atom\nlesson: \"[[Finish check]]\"\nbloom: create\n---\nArgue a point.\n",
    );
    write(
        vault,
        &format!("{f}/Atoms/Assignments/Essay.md"),
        "---\ntype: assignment-atom\nlesson: \"[[Finish check]]\"\ntests: [\"[[Argue]]\"]\nworkspace: \"Assignments/Essay\"\nminutes: 40\nstatus: assigned\n---\n# Write the essay\n\n## Goal\n\nOne page arguing a point.\n\n## Parts\n\n### Part 1 · The essay (40 min)\n\n- stop when: it's one page.\n- skills: [[Argue]]\n\n## Rubric\n\n- A claim, its reasons and an objection answered (1) · skills: [[Argue]]\n",
    );
    vec![format!("{f}/Finish check.md"), format!("{f}/Atoms/Skills/Argue.md"), format!("{f}/Atoms/Assignments/Essay.md")]
}

pub async fn run(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, cx: &mut AsyncApp) {
    let f = folder();
    let lesson_path = format!("{f}/{LESSON}.md");
    let written = write_fixture(vault);
    rescan(d, view, vault, written, cx).await;
    let found = look(view, cx, |p, _| {
        p.library_for_test().lesson_at(&lesson_path).map(|li| {
            let data = &p.library_for_test().lessons[li];
            (data.atoms.len(), data.tests.len(), data.assignments.len())
        })
    });
    d.ok("course: the lesson's skills, placement, practice and assignments are read", found == Some((5, 2, 2)), format!("{found:?}"));

    // ---------- the idle assignment: told once, recorded ----------
    let idle_path = format!("{f}/Atoms/Assignments/Idle work.md");
    let today = chrono::Local::now().date_naive().format("%Y-%m-%d").to_string();
    let idled = d.until(5000, cx, |_| prop(vault, &idle_path, "idle_told").as_deref() == Some(today.as_str())).await.is_some();
    d.ok(
        "course: a started assignment untouched for 3 days is told to the tutor once, recorded as idle_told",
        idled,
        read(vault, &idle_path),
    );

    // ---------- the dashboard: the grade and the next step ----------
    with(d, view, cx, |p, _, cx| p.show_course(&lesson_path, cx));
    d.frames(200, cx).await;
    let (grade, step) = look(view, cx, |p, _| {
        let li = p.library_for_test().lesson_at(&lesson_path)?;
        let data = &p.library_for_test().lessons[li];
        let grade = data.grade(&p.scheduler, chrono::Utc::now());
        Some((grade.clone(), data.next_step(&p.scheduler, chrono::Utc::now()).map(|s| data.step_label(&s))))
    })
    .unzip();
    let grade = grade.unwrap_or_else(|| learn::lesson_grade::LessonGrade {
        parts: Vec::new(),
        total: 0.,
        threshold: 0.8,
        holding_back: None,
        unpassed: Vec::new(),
        finished: false,
    });
    d.ok(
        "course: the dashboard's grade has its parts (assignments required, checks, memory), the total under the threshold and the part holding it back",
        grade.parts.iter().any(|p| p.part == learn::lesson::GradePart::Assignments && p.required) && !grade.finished && grade.holding_back.is_some() && (grade.threshold - 0.8).abs() < 1e-4,
        format!("{grade:?}"),
    );
    // Work in progress comes first: the assignment started (and idle) before the placement.
    d.ok(
        "course: the dashboard's one next step is the model's: work in progress first",
        step.clone().flatten().is_some_and(|s| s == "Continue Idle work · part 1 of 1"),
        format!("{step:?}"),
    );
    d.shot("course-dashboard", None, cx).await;

    // ---------- a placement, asked adaptively ----------
    let placement = format!("{f}/Atoms/Quizzes/Placement {LESSON}.md");
    with(d, view, cx, |p, window, cx| p.start_test(&placement, window, cx));
    d.frames(150, cx).await;
    let objective = |cx: &mut AsyncApp| {
        look(view, cx, |p, _| {
            let (_, index, ..) = p.test_for_test()?;
            let (li, ti) = p.find_test(&placement)?;
            Some(p.library_for_test().lessons[li].tests[ti].questions[index].objective.clone())
        })
    };
    let first = objective(cx);
    d.ok("course: a placement starts in the middle of the graph", first.as_deref() == Some("Build the table"), format!("{first:?}"));
    let mut asked_skills = vec![first.clone().unwrap_or_default()];
    let mut grew = true;
    let mut stopped = false;
    for step in 0..20 {
        let before = look(view, cx, |p, _| p.placement_for_test()).map_or(0, |p| p.0.len());
        if step == 2 {
            press(d, 'd');
        } else {
            press(d, '1');
        }
        d.frames(60, cx).await;
        if step == 2 {
            d.shot("course-placement-dont-know", None, cx).await;
        }
        enter(d);
        d.frames(120, cx).await;
        let Some((asked, decided, total, stop)) = look(view, cx, |p, _| p.placement_for_test()) else { break };
        if step == 3 {
            d.shot("course-placement", None, cx).await;
        }
        if stop {
            stopped = true;
            log::info!("learn: course: the placement stopped after {} questions, {decided} of {total} skills decided", asked.len());
            break;
        }
        grew &= asked.len() == before + 1;
        if let Some(o) = objective(cx) {
            asked_skills.push(o);
        }
    }
    let distinct: std::collections::HashSet<&String> = asked_skills.iter().collect();
    d.ok(
        "course: each placement question is chosen after the last answer, on more than one skill",
        grew && distinct.len() >= 2,
        format!("{asked_skills:?}"),
    );
    d.ok(
        "course: the placement stops once its skills are decided (or out of questions), within 20 questions",
        stopped,
        format!("{asked_skills:?}"),
    );
    let dont_know = read(vault, &placement).contains("- dont_know: yes");
    d.ok("course: I don't know (D) is recorded as an answer", dont_know, "no dont_know in the note");
    d.shot("course-placement-done", None, cx).await;
    let asked = look(view, cx, |p, _| p.placement_for_test()).map(|p| p.0).unwrap_or_default();
    // Each asked question by its place in its pool, in the order asked.
    let asked_refs: Vec<String> = look(view, cx, |p, _| {
        let (li, ti) = p.find_test(&placement)?;
        let questions = &p.library.lessons[li].tests[ti].questions;
        Some(asked.iter().filter_map(|&i| questions.get(i).and_then(|q| q.field("pool")).map(str::to_owned)).collect())
    })
    .unwrap_or_default();
    enter(d);
    d.frames(300, cx).await;
    let note = read(vault, &placement);
    let kept = learn::test_atom::TestAtom::parse(&placement, &note).map(|t| (t.questions.len(), t.status));
    d.ok(
        "course: finishing the placement leaves only the questions asked in its note, and scores it",
        kept == Some((asked.len(), learn::test_atom::Status::Taken)) && !asked.is_empty(),
        format!("{kept:?}, asked {}", asked.len()),
    );
    // The note is one version: the questions asked, in that order, each once
    // and answered (November 2, 2026: a finish that read the note back before
    // the trimmed one landed spliced the two together, answers on the wrong questions).
    let written: Vec<(String, bool)> = learn::test_atom::TestAtom::parse(&placement, &note)
        .map(|t| t.questions.iter().map(|q| (q.field("pool").unwrap_or("").to_owned(), q.is_answered())).collect())
        .unwrap_or_default();
    let in_order =
        written.iter().map(|(r, _)| r.clone()).collect::<Vec<_>>() == asked_refs && written.iter().all(|(_, answered)| *answered);
    let once = note.matches("## Question ").count() == asked.len() && note.matches("### Response").count() == asked.len();
    d.ok(
        "course: the finished placement's note holds the questions asked, in order, each once with its answer",
        in_order && once && !asked_refs.is_empty(),
        format!("asked {asked_refs:?}, written {written:?}, {} headings", note.matches("## Question ").count()),
    );
    let used: usize = SKILLS.iter().map(|s| read(vault, &format!("{f}/Research/Questions/{s}.md")).matches("- used:").count()).sum();
    d.ok(
        "course: the questions asked are marked used in their pools, the rest left unused",
        used == asked.len() && used < 20,
        format!("{used} used of 20, {} asked", asked.len()),
    );
    d.shot("course-placement-results", None, cx).await;
    escape(d);
    d.frames(100, cx).await;

    // ---------- after the placement: the queue and the Course tab keep the course's order ----------
    // A placement gives every skill it asked evidence, misses too; an
    // assignment still waits until its skills pass (or are placed or skipped).
    let order = look(view, cx, |p, _| {
        let library = p.library_for_test();
        let li = library.lesson_at(&lesson_path)?;
        let data = &library.lessons[li];
        let now = chrono::Utc::now();
        let early = library
            .queue(&p.scheduler, now, Some(li))
            .iter()
            .filter_map(|q| {
                if let learn::library::Item::Assignment(a) = q.item {
                    Some(data.assignment_waits_on(&p.scheduler, a, now).len())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        let units = data.outline();
        let closed = units.iter().filter(|u| matches!(u.last(), Some(learn::library::Entry::Assignment(_)))).count();
        Some((early, units.len(), closed))
    });
    d.ok(
        "course: after the placement, no assignment is suggested before its skills pass",
        order.as_ref().is_some_and(|(early, _, _)| early.iter().all(|&w| w == 0)),
        format!("{order:?}"),
    );
    d.ok(
        "course: the outline closes units with their assignments",
        order.as_ref().is_some_and(|(_, units, closed)| *units >= 1 && *closed >= 1),
        format!("{order:?}"),
    );
    // The map's unit popup: the unit being worked on, its rows, the next step.
    with(d, view, cx, |p, _, cx| {
        p.show_lesson(&lesson_path, cx);
        p.toggle_progress(cx);
    });
    d.frames(150, cx).await;
    let popup = look(view, cx, |p, _| p.unit_popup_for_test());
    d.ok(
        "course: the map's popup shows the unit being worked on, its skills and assignment",
        popup.as_ref().is_some_and(|(_, name, rows)| !name.is_empty() && rows.len() >= 2),
        format!("{popup:?}"),
    );
    d.shot("course-unit-popup", None, cx).await;
    escape(d);
    d.frames(100, cx).await;
    // The course page: every tab draws; Home shows the same unit.
    with(d, view, cx, |p, _, cx| p.show_course(&lesson_path, cx));
    for (tab, name) in crate::learn::course_page::TABS.iter().enumerate() {
        with(d, view, cx, move |p, _, cx| p.set_course_tab_for_test(tab, cx));
        d.frames(120, cx).await;
        d.shot(&format!("course-page-{}", name.to_lowercase()), None, cx).await;
    }
    let shown = look(view, cx, |p, _| p.course_for_test().map(|r| r.unit));
    d.ok(
        "course: the course page's Home is on the popup's unit",
        shown.as_ref().zip(popup.as_ref()).is_some_and(|(page, (unit, _, _))| *page == Some(*unit)),
        format!("{shown:?} vs {popup:?}"),
    );
    with(d, view, cx, |p, _, cx| p.set_course_tab_for_test(crate::learn::course_page::HOME, cx));

    // ---------- a skill's page and card: the estimate, its range, its evidence ----------
    let table = format!("{f}/Atoms/Skills/Build the table.md");
    with(d, view, cx, |p, window, cx| p.open_skill(&table, window, cx));
    d.frames(200, cx).await;
    let skill = look(view, cx, |p, _| p.skill_for_test());
    let measure = look(view, cx, |p, _| p.find_atom(&table).map(|(li, ai)| p.library_for_test().lessons[li].measure(ai).into_owned()));
    d.ok(
        "course: a skill's page shows its standing and its evidence by occasion (the placement)",
        skill.as_ref().is_some_and(|(_, standing, history)| *history >= 1 && !standing.is_empty())
            && measure.as_ref().is_some_and(|m| m.has_evidence() && m.low <= m.estimate && m.estimate <= m.high),
        format!("{skill:?} {measure:?}"),
    );
    d.shot("course-skill", None, cx).await;
    escape(d);
    d.frames(80, cx).await;
    // A skill's assignments, by unit: the one closing its unit under "In this unit".
    let train = format!("{f}/Atoms/Skills/Train the model.md");
    let groups = look(view, cx, |p, _| p.skill_assignments_for_test(&train));
    d.ok(
        "course: a skill's assignments show by unit, the one in its own unit under In this unit",
        groups.first().is_some_and(|(title, rows)| {
            title.starts_with("In this unit · Unit ") && rows.iter().any(|r| r.starts_with("Build the training loop"))
        }),
        format!("{groups:?}"),
    );
    with(d, view, cx, |p, window, cx| p.open_skill(&train, window, cx));
    d.frames(200, cx).await;
    d.shot("course-skill-assignments", None, cx).await;
    escape(d);
    d.frames(80, cx).await;
    with(d, view, cx, |p, _, cx| {
        p.show_lesson(&lesson_path, cx);
        p.select_atom(Some(table.clone()), cx);
    });
    d.frames(400, cx).await;
    d.shot("course-card", None, cx).await;

    // ---------- a study step ----------
    let shapes = format!("{f}/Atoms/Skills/Read shapes.md");
    with(d, view, cx, |p, window, cx| p.open_skill(&shapes, window, cx));
    d.frames(200, cx).await;
    d.shot("course-study", None, cx).await;
    let editor = look(view, cx, |p, _| p.before_box_for_test(0));
    if let Some(editor) = editor {
        d.with_window(cx, |window, cx| {
            let handle = editor.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        });
        d.frames(60, cx).await;
        d.type_text("Thirty two by three by two");
        d.frames(100, cx).await;
    }
    // Escape leaves the box for the page, whose keys then work.
    escape(d);
    d.frames(60, cx).await;
    let page_focused = d.with_window(cx, |window, cx| view.read(cx).focus_handle.is_focused(window)).unwrap_or(false);
    d.ok("course: Escape in an embedded editor returns focus to the page", page_focused, "the editor kept focus");
    if !page_focused {
        with(d, view, cx, |p, window, cx| p.focus(window, cx));
    }
    press(d, 'd');
    d.frames(150, cx).await;
    let study = look(view, cx, |p, _| p.study_for_test());
    d.ok(
        "course: Done (D) marks the study step's item studied, and stays on it when a practice follows it",
        study.as_ref().is_some_and(|s| s.2 == 1 && s.1 == 0),
        format!("{study:?}"),
    );
    d.shot("course-study-done", None, cx).await;
    escape(d);
    d.frames(150, cx).await;
    let saved = read(vault, &shapes);
    d.ok(
        "course: the prediction is kept in the skill's note under ## Before",
        saved.contains("## Before")
            && saved.contains("Thirty two by three by two")
            && !learn::props::Props::read(&saved).list("studied").is_empty(),
        &saved,
    );

    // ---------- a practice right after the item ----------
    practice(d, view, vault, &lesson_path, &shapes, cx).await;

    // ---------- an assignment, from fresh to handed in ----------
    let assignment = format!("{f}/Atoms/Assignments/Build the loop.md");
    let workspace = format!("{f}/Assignments/Build the loop");
    with(d, view, cx, |p, window, cx| p.open_assignment(&assignment, window, cx));
    d.frames(200, cx).await;
    let fresh = look(view, cx, |p, _| p.assignment_for_test());
    d.ok(
        "course: an assignment opens on its page, not started, its workspace not made yet",
        fresh.as_ref().is_some_and(|a| a.0 == learn::assignment::Status::Assigned) && !vault.join(&workspace).exists(),
        format!("{fresh:?}"),
    );

    // ---------- the assignment page's text: selectable, its links followed and given their menu ----------
    let train = format!("{f}/Atoms/Skills/Train the model.md");
    let part_doc = |cx: &mut AsyncApp| {
        look(view, cx, |p, _| {
            p.docs
                .borrow()
                .iter()
                .find(|(k, d)| k.starts_with(&format!("{assignment}#part1#text")) && !d.borrow().link_rects_for_test().is_empty())
                .map(|(_, d)| d.clone())
        })
    };
    let doc = part_doc(cx);
    d.ok("course: a link in an assignment's part is drawn as a link", doc.is_some(), "no part text with a link");
    if let Some(doc) = doc {
        let link = doc.borrow().link_rects_for_test().first().map(|r| r.center());
        if let Some(at) = link {
            crate::checks::learn::explainer::checks::click_at(d, at, 1, false, cx).await;
        }
        let followed = d.until(4000, cx, |cx| look(view, cx, |p, _| p.selected.clone()).as_deref() == Some(train.as_str())).await.is_some();
        let learn_panes = d.read(cx, |ws, _| ws.panes_of_kind("learn").len());
        d.ok(
            "course: a click on a skill's link in an assignment shows it in this Learn tab",
            followed && learn_panes == 1,
            format!("{:?}, {learn_panes} Learn panes", look(view, cx, |p, _| p.selected.clone())),
        );
    }
    with(d, view, cx, |p, window, cx| p.open_assignment(&assignment, window, cx));
    d.frames(200, cx).await;
    if let Some(doc) = part_doc(cx) {
        let (from, to) = (doc.borrow().point_for(0), doc.borrow().point_for(12));
        if let (Some(from), Some(to)) = (from, to) {
            crate::checks::learn::explainer::checks::drag(d, from, to, 6, cx).await;
        }
        let selected = doc.borrow().selected_text().map(str::to_owned);
        d.ok(
            "course: a drag selects an assignment's text",
            selected.as_deref().is_some_and(|t| t.starts_with("Zero the")),
            format!("{selected:?}"),
        );
        d.shot("course-assignment-selection", None, cx).await;
        with(d, view, cx, |p, _, cx| p.press_elsewhere(cx));
    }
    // The link menu's Open in new tab, and a skill chip's Open beside: another Learn pane, on the skill's page.
    let layout = d.read(cx, |ws, _| ws.layout_for_test());
    for (what, beside) in [("the link menu's Open in new tab", false), ("a skill chip's Open beside", true)] {
        let own = d.read(cx, |ws, _| ws.first_of_kind("learn"));
        if beside {
            let path = train.clone();
            with(d, view, cx, move |_, _, cx| cx.emit(crate::learn::pane::LearnEvent::OpenPage { path: path.clone(), beside: true }));
        } else {
            let from = assignment.clone();
            d.act(cx, |ws, window, cx| {
                ws.link_action(
                    &from,
                    &format!("{f}/Atoms/Skills/Train the model"),
                    crate::file_actions::LinkAction::OpenInNewTab,
                    own.as_deref(),
                    window,
                    cx,
                )
            });
        }
        let opened = d.until(5000, cx, |cx| d.read(cx, |ws, _| ws.panes_of_kind("learn").len()) == 2).await.is_some();
        let other = d.read(cx, |ws, _| ws.panes_of_kind("learn").into_iter().find(|id| Some(id) != own.as_ref()));
        let page = match other.as_ref().and_then(|id| d.read(cx, |ws, _| ws.learn_view(id))) {
            Some(other_view) => d
                .until(5000, cx, |cx| look(&other_view, cx, |p, _| p.skill_for_test()).is_some())
                .await
                .and_then(|_| look(&other_view, cx, |p, _| p.skill_for_test()).map(|s| s.0)),
            None => None,
        };
        d.ok(
            &format!("course: {what} opens another Learn pane on the skill's page"),
            opened && page.as_deref() == Some("Train the model"),
            format!("{page:?}"),
        );
        d.shot(if beside { "course-skill-beside" } else { "course-skill-new-tab" }, None, cx).await;
        if let Some(other) = other {
            d.act(cx, |ws, window, cx| ws.close(&other, window, cx));
            d.frames(100, cx).await;
        }
        // The layout as it was and Learn active again, as the checks after this expect.
        let layout = layout.clone();
        d.act(cx, |ws, window, cx| ws.restore_layout_for_test(layout, window, cx));
        d.frames(100, cx).await;
        if let Some(own) = own {
            d.act(cx, |ws, window, cx| ws.activate(&own, true, window, cx));
            d.frames(100, cx).await;
        }
    }
    with(d, view, cx, |p, window, cx| p.open_assignment(&assignment, window, cx));
    d.frames(150, cx).await;
    d.shot("course-assignment-fresh", None, cx).await;
    with(d, view, cx, |p, _, cx| p.start_assignment(cx));
    d.frames(150, cx).await;
    let started = look(view, cx, |p, _| p.assignment_for_test());
    d.ok(
        "course: Start makes the workspace from the starter files and starts attempt 1",
        started.as_ref().is_some_and(|a| a.0 == learn::assignment::Status::Started)
            && vault.join(&workspace).join("loop.py").exists()
            && vault.join(&workspace).join("check1.sh").exists(),
        format!("{started:?}"),
    );
    // R runs part 1's check: failing.
    with(d, view, cx, |p, window, cx| p.focus(window, cx));
    press(d, 'r');
    let ran = d
        .until(8000, cx, |cx| {
            look(view, cx, |p, _| p.assignment_for_test().is_some_and(|a| a.2 == 0)) && read(vault, &assignment).contains("part 1 fail")
        })
        .await
        .is_some();
    d.ok(
        "course: R runs the part's check off the UI thread and keeps a failing result with its output",
        ran && read(vault, &assignment).contains("FAIL: loop.py has no training loop yet"),
        read(vault, &assignment),
    );
    d.frames(100, cx).await;
    // A stuck point, typed and noted.
    let focused = with(d, view, cx, |p, window, cx| p.stuck_box_for_test(1, window, cx)).unwrap_or(false);
    d.frames(60, cx).await;
    d.type_text("The loss stays at 3.3 after the first step");
    d.frames(100, cx).await;
    d.shot("course-assignment-failing", None, cx).await;
    with(d, view, cx, |p, _, cx| p.note_stuck(1, cx));
    d.frames(100, cx).await;
    d.ok(
        "course: a stuck point typed in the part's box is kept in the attempt",
        focused && read(vault, &assignment).contains("The loss stays at 3.3 after the first step"),
        read(vault, &assignment),
    );
    // The tutor's help on part 2 (as `record_help` writes it), then the loop fixed.
    let helped =
        learn::assignment::record_help(&read(vault, &assignment), chrono::Utc::now(), 2, "hint", "draw from the model's probabilities")
            .unwrap_or_default();
    write(vault, &assignment, &helped);
    write(vault, &format!("{workspace}/loop.py"), "# the loop\nprint('done')\n");
    rescan(d, view, vault, vec![assignment.clone()], cx).await;
    with(d, view, cx, |p, window, cx| p.focus(window, cx));
    press(d, 'r');
    let passing = d.until(8000, cx, |_| read(vault, &assignment).contains("part 1 pass")).await.is_some();
    d.ok("course: once the workspace is fixed, the check passes", passing, read(vault, &assignment));
    d.frames(100, cx).await;
    // H, then Return: hand in.
    press(d, 'h');
    d.frames(120, cx).await;
    let confirming = look(view, cx, |p, _| p.assignment_for_test()).is_some_and(|a| a.4);
    d.ok("course: H asks to hand in, inside the page", confirming, "no confirmation");
    d.shot("course-assignment-confirm", None, cx).await;
    enter(d);
    let submitted = d
        .until(10000, cx, |cx| {
            look(view, cx, |p, _| p.assignment_for_test().is_some_and(|a| a.0 == learn::assignment::Status::Submitted && !a.3))
        })
        .await
        .is_some();
    d.frames(200, cx).await;
    let note = read(vault, &assignment);
    d.ok(
        "course: Return hands in: the workspace snapshotted into .attempts/1, every check run, the attempt submitted",
        submitted
            && vault.join(&workspace).join(".attempts/1/loop.py").exists()
            && prop(vault, &assignment, "status").as_deref() == Some("submitted")
            && note.contains("part 2 pass"),
        &note,
    );
    d.shot("course-assignment-waiting", None, cx).await;
    // The tutor grades criterion 1; you grade the rest.
    let tutor = look(view, cx, |p, _| {
        let li = p.library_for_test().lesson_at(&lesson_path)?;
        let data = p.library_for_test().lessons[li].clone();
        let ai = data.assignment_named("Build the loop")?;
        Some((data, ai))
    });
    if let Some((data, ai)) = tutor {
        let input = [learn::assignment::CriterionInput {
            criterion: 1,
            grade: 0.5,
            state: Some(learn::measure::State::Slip),
            gap: None,
            note: "The loss falls, but the gradients aren't zeroed before the second backward pass.".into(),
        }];
        let read_note = |p: &str| -> Result<String, String> { std::fs::read_to_string(vault.join(p)).map_err(|e| e.to_string()) };
        let scheduler = look(view, cx, |p, _| p.scheduler.clone());
        match learn::assignment::grade(
            &data,
            ai,
            &read(vault, &assignment),
            &input,
            learn::question::Grader::Tutor,
            "",
            &scheduler,
            chrono::Utc::now(),
            chrono::Local::now().naive_local(),
            read_note,
        ) {
            Ok(graded) => {
                let paths: Vec<String> = graded.files.iter().map(|(p, _)| p.clone()).collect();
                for (path, text) in &graded.files {
                    write(vault, path, text);
                }
                rescan(d, view, vault, paths, cx).await;
            }
            Err(error) => d.ok("course: the tutor's grade lands", false, error),
        }
    }
    with(d, view, cx, |p, _, cx| p.toggle_self_grade_criterion(2, cx));
    d.frames(100, cx).await;
    d.shot("course-assignment-grade-myself", None, cx).await;
    with(d, view, cx, |p, _, cx| p.self_grade_criterion(2, 1., cx));
    d.frames(100, cx).await;
    with(d, view, cx, |p, _, cx| p.self_grade_criterion(3, 0.5, cx));
    let graded = d.until(5000, cx, |_| prop(vault, &assignment, "status").as_deref() == Some("graded")).await.is_some();
    d.frames(200, cx).await;
    let note = read(vault, &assignment);
    d.ok(
        "course: grading the rest yourself records the attempt, and a redo is scheduled for the part that had help",
        graded && note.contains("## Redo") && note.contains("- parts: 2"),
        &note,
    );
    d.shot("course-assignment-graded", None, cx).await;
    // Disagree on the tutor's grade.
    with(d, view, cx, |p, window, cx| p.start_dispute(1, window, cx));
    d.frames(80, cx).await;
    d.type_text("I zero them in zero_grad, called at the top of each step");
    d.frames(100, cx).await;
    let typed = look(view, cx, |p, cx| p.dispute_box_for_test().map(|e| e.read(cx).text().to_owned()));
    d.shot("course-assignment-disagree", None, cx).await;
    with(d, view, cx, |p, _, cx| p.send_dispute(cx));
    d.frames(100, cx).await;
    let disputes = crate::learn::course_store::disputes(vault);
    d.ok(
        "course: Disagree takes a reason and sends the dispute (kept until the tutor grades again)",
        typed.as_deref().is_some_and(|t| t.contains("zero_grad")) && disputes.values().any(|x| x.reason.contains("zero_grad")),
        format!("{typed:?} {disputes:?}"),
    );
    // Start redo: a fresh copy of the starter files.
    with(d, view, cx, |p, _, cx| p.start_redo(cx));
    d.frames(200, cx).await;
    let redo = look(view, cx, |p, _| p.assignment_for_test());
    let fresh_loop = read(vault, &format!("{workspace}/loop.py"));
    d.ok(
        "course: Start redo starts attempt 2 on part 2 in a fresh copy of the starter files, the old files kept",
        redo.as_ref().is_some_and(|a| a.0 == learn::assignment::Status::Started && a.1 == 2)
            && !fresh_loop.contains("done")
            && vault.join(&workspace).join(".attempts/2 before redo/loop.py").exists()
            && read(vault, &assignment).contains("### Attempt 2 · redo"),
        format!("{redo:?} {fresh_loop:?}"),
    );
    d.shot("course-assignment-redo", None, cx).await;
    // At 520 pt: the Learn pane alone (maximized), the window sized so the pane is 520 wide.
    d.act(cx, |ws, window, cx| ws.maximize_active(true, window, cx));
    d.frames(200, cx).await;
    let pane = look(view, cx, |p, _| p.width.get());
    let window_width = d.with_window(cx, |window, _| f32::from(window.viewport_size().width)).unwrap_or(1400.);
    let target = (window_width - (pane - 520.)).max(400.);
    d.with_window(cx, |window, _| window.resize(size(px(target), px(900.))));
    mac::set_content_size(d.ns(), f64::from(target), 900.);
    d.frames(300, cx).await;
    let narrow = look(view, cx, |p, _| p.width.get());
    d.ok("course: the pages are pictured with the Learn pane 520 pt wide", (narrow - 520.).abs() < 24., narrow);
    d.shot("course-assignment-narrow", None, cx).await;
    with(d, view, cx, |p, window, cx| p.open_skill(&shapes, window, cx));
    d.frames(200, cx).await;
    d.shot("course-study-narrow", None, cx).await;
    with(d, view, cx, |p, _, cx| p.close_skill(cx));
    with(d, view, cx, |p, _, cx| p.show_course(&lesson_path, cx));
    d.frames(200, cx).await;
    d.shot("course-dashboard-narrow", None, cx).await;
    d.with_window(cx, |window, _| window.resize(size(px(1400.), px(900.))));
    mac::set_content_size(d.ns(), 1400., 900.);
    d.frames(300, cx).await;
    with(d, view, cx, |p, window, cx| p.open_assignment(&assignment, window, cx));
    d.frames(100, cx).await;
    with(d, view, cx, |p, _, cx| p.close_assignment(cx));
    d.frames(100, cx).await;

    // ---------- the dashboard again, with work done ----------
    with(d, view, cx, |p, _, cx| p.show_course(&lesson_path, cx));
    d.frames(250, cx).await;
    d.shot("course-dashboard-grade", None, cx).await;

    // ---------- the Decisions tab, with Undo ----------
    let store = crate::chat::Space::Learn.store_root();
    let lesson_before = read(vault, &lesson_path);
    let reordered = learn::props::set(
        &lesson_before,
        &[("sequence", note_model::frontmatter::PropertyValue::List(SKILLS.iter().rev().map(|s| format!("[[{s}]]")).collect()))],
    )
    .unwrap_or_default();
    let draft = learn::decision::Draft {
        title: "After [[Placement Course pages]] (placed at Build the table)".into(),
        analysis: "The placement passed Build the table and placed what it builds on; the rest waits.".into(),
        states: vec!["Question 3 · gap · didn't know the table's shape".into()],
        moves: vec![
            ("reorder".into(), "Put the later skills first while the placed ones wait.".into()),
            ("credit".into(), "Record the placement's credit on Read shapes and Index tensors.".into()),
        ],
    };
    let edits = [learn::decision::Edit {
        path: lesson_path.clone(),
        text: learn::decision::EditText::Write(reordered),
        what: "the sequence".into(),
    }];
    match learn::decision::record(vault, &store, &f, LESSON, &draft, &edits, chrono::Utc::now()) {
        Ok((_, paths)) => rescan(d, view, vault, paths, cx).await,
        Err(error) => d.ok("course: a decision is recorded", false, error),
    }
    with(d, view, cx, |p, _, cx| {
        p.show_course(&lesson_path, cx);
        p.set_course_tab_for_test(crate::learn::course_page::CHANGES, cx);
    });
    d.frames(300, cx).await;
    let decisions = look(view, cx, |p, _| p.decisions_for_test());
    d.ok(
        "course: the course page's Changes tab lists the decision, undoable",
        decisions.len() == 1 && decisions[0].1 && !decisions[0].2,
        format!("{decisions:?}"),
    );
    d.shot("course-decisions", None, cx).await;
    let id = learn::decision::parse(&read(vault, &learn::decision::path(&f))).first().map(|d| d.id.clone()).unwrap_or_default();
    with(d, view, cx, |p, _, cx| {
        p.undo_confirm = Some(id.clone());
        cx.notify();
    });
    d.frames(120, cx).await;
    d.shot("course-decisions-undo", None, cx).await;
    let scans = look(view, cx, |p, _| p.scans);
    with(d, view, cx, |p, _, cx| p.undo_decision(&id, cx));
    d.until(6000, cx, |cx| look(view, cx, |p, _| p.scans > scans)).await;
    d.frames(150, cx).await;
    let after = look(view, cx, |p, _| p.decisions_for_test());
    let sequence = look(view, cx, |p, _| {
        p.library_for_test().lesson_at(&lesson_path).map(|li| p.library_for_test().lessons[li].lesson.sequence.clone())
    });
    d.ok(
        "course: Undo restores what the decision changed and marks it undone",
        after.first().is_some_and(|x| x.2) && sequence.as_ref().is_some_and(|s| s.first().map(String::as_str) == Some("Read shapes")),
        format!("{after:?} {sequence:?}"),
    );
    with(d, view, cx, |p, _, cx| p.toggle_progress(cx));

    // ---------- finishing: a self-graded assignment finishes its lesson ----------
    let finish = write_finish_fixture(vault);
    rescan(d, view, vault, finish, cx).await;
    let essay = "Learning/Finish check/Atoms/Assignments/Essay.md";
    with(d, view, cx, |p, window, cx| p.open_assignment(essay, window, cx));
    d.frames(100, cx).await;
    with(d, view, cx, |p, _, cx| p.start_assignment(cx));
    d.frames(100, cx).await;
    with(d, view, cx, |p, window, cx| p.focus(window, cx));
    press(d, 'h');
    d.frames(80, cx).await;
    enter(d);
    let handed = d.until(8000, cx, |_| prop(vault, essay, "status").as_deref() == Some("submitted")).await.is_some();
    d.frames(100, cx).await;
    with(d, view, cx, |p, _, cx| p.self_grade_criterion(1, 1., cx));
    let done =
        d.until(5000, cx, |_| prop(vault, "Learning/Finish check/Finish check.md", "status").as_deref() == Some("done")).await.is_some();
    d.ok(
        "course: an unaided, fully passing self-graded assignment finishes a lesson graded on it: status: done",
        handed && done,
        read(vault, "Learning/Finish check/Finish check.md"),
    );
    d.frames(150, cx).await;
    d.shot("course-finished-assignment", None, cx).await;
    with(d, view, cx, |p, _, cx| {
        p.close_assignment(cx);
        p.show_course("Learning/Finish check/Finish check.md", cx);
    });
    d.frames(200, cx).await;
    d.shot("course-finished-dashboard", None, cx).await;
    with(d, view, cx, |p, _, cx| p.show_today(cx));
    d.frames(150, cx).await;
    d.shot("course-today", None, cx).await;
    let _ = Page::Today;
}
