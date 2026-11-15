//! A lesson's agents on the chat engine (docs/learn-pipeline.md): the
//! Learn space's hub (`crate::chat::Space::Learn`) runs them with its own
//! store, so they never show in the Chat applet.
//!
//! - **Roles:** each agent's chat names its role; the hub's engine adds the
//!   role's instructions (`learn::pipeline::ROLES`, built from
//!   `crates/learn/prompts/`) to the standing ones.
//! - **The tutor:** one chat per lesson, started with the lesson, on the
//!   lesson's model; the lesson note records it (`tutor`). The other agents
//!   are chats the tutor starts (`start_agent`).
//! - **Tutor → lesson:** the tools find a call's lesson from its tutor;
//!   [`lesson_of_tutor`] keeps what the Learn pane's scans and new lessons
//!   tell it, and scans when it doesn't know.

use crate::chat::{ChatHub, Space};
use chat_model::{ChatSettings, Command, RuntimeMode};
use chat_runtime::ChatService;
use gpui_kit::*;
use learn::lesson::Lesson;
use learn::pipeline;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// The Learn chats that were working when the app closed (their stored
/// status still says so): each is sent [`crate::chat::resume_text`] once it
/// loads, so the tutor and its agents carry on by themselves. An agent's
/// resume reaches the engine before its tutor hears it stopped, so the
/// tutor isn't woken for it.
pub fn resume_closed(service: &mut ChatService) {
    let closed: Vec<String> = service.summaries().into_iter().filter(|s| s.status.busy()).map(|s| s.id).collect();
    if closed.is_empty() {
        return;
    }
    log::info!("learn: resuming {} chat(s) the app closed on: {}", closed.len(), closed.join(", "));
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    for id in closed {
        let command = Command::Send {
            thread: id.clone(),
            client_id: format!("resume:{id}:{at}"),
            text: crate::chat::resume_text(Space::Learn),
            context: Vec::new(),
            workspace: None,
        };
        let _ = service.command_loaded(&id, command);
    }
}

/// At a workspace's start: if a Learn chat was working when the app closed,
/// the Learn hub starts now (and so resumes it, [`resume_closed`]) with no
/// Learn pane open. Read off the UI thread.
pub fn wake_closed(vault: &Path, cx: &mut App) {
    let (root, name, vault) = (Space::Learn.store_root(), vault.to_string_lossy().trim_end_matches('/').to_owned(), vault.to_owned());
    let task = cx.background_executor().spawn(async move {
        let store = chat_store::ThreadStore::open(&root, &name).ok()?;
        store.indexed().iter().any(|s| s.status.busy()).then_some(())
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        if task.await.is_some() {
            let _ = cx.update(|cx| crate::chat::hub_in(&vault, Space::Learn, cx));
        }
    })
    .detach();
}

/// Each role's instructions, for the Learn hub's engine, with
/// `{{NOTOLIBRA_SCRIPTS}}` naming the repository's `scripts` folder.
pub fn roles() -> HashMap<String, Arc<str>> {
    let scripts = scripts_dir();
    pipeline::ROLES.iter().map(|r| (r.id.to_owned(), Arc::<str>::from(r.instructions.replace("{{NOTOLIBRA_SCRIPTS}}", &scripts)))).collect()
}

/// The repository's `scripts` folder, whose Node tools Learn's roles run
/// (`scripts/learn/readings.mjs`): `NOTOLIBRA_SCRIPTS`, else the checkout
/// the app was built from.
fn scripts_dir() -> String {
    std::env::var("NOTOLIBRA_SCRIPTS").unwrap_or_else(|_| {
        let built = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../scripts");
        built.canonicalize().unwrap_or(built).to_string_lossy().into_owned()
    })
}

fn tutors() -> &'static Mutex<HashMap<(PathBuf, String), String>> {
    static TUTORS: OnceLock<Mutex<HashMap<(PathBuf, String), String>>> = OnceLock::new();
    TUTORS.get_or_init(Default::default)
}

/// Remembers which lesson a tutor chat belongs to.
pub fn remember(vault: &Path, tutor: &str, lesson: &str) {
    tutors().lock().unwrap().insert((vault.to_owned(), tutor.to_owned()), lesson.to_owned());
}

/// The lesson note (vault-relative) whose tutor is `tutor`.
pub fn lesson_of_tutor(vault: &Path, tutor: &str) -> Option<String> {
    if let Some(lesson) = tutors().lock().unwrap().get(&(vault.to_owned(), tutor.to_owned())) {
        return Some(lesson.clone());
    }
    let library = learn::library::Library::scan(vault, chrono::Local::now().date_naive());
    let lesson = library.lessons.iter().find(|l| l.lesson.owns_chat(tutor))?.lesson.path.clone();
    remember(vault, tutor, &lesson);
    Some(lesson)
}

/// A lesson's tutor chats' settings: Settings → Chat's Tutor model with
/// its traits (else the new-chat model; a model a lesson note recorded
/// before November 11, 2026 is not used: Macklin chose that lessons follow
/// the setting), and permissions that let its agents write the lesson's
/// notes (Macklin chose automatic changes: at least Edit vault, more when
/// new chats get more). Its agents take the tutor chat's own settings.
pub fn settings_for() -> ChatSettings {
    let new_mode = crate::chat::model_picker::new_chat_mode();
    let rank = |m: RuntimeMode| RuntimeMode::ALL.iter().position(|x| *x == m).unwrap_or(0);
    let mode = if rank(new_mode) >= rank(RuntimeMode::AutoAcceptEdits) { new_mode } else { RuntimeMode::AutoAcceptEdits };
    crate::chat::model_picker::tutor_model().settings(mode)
}

/// The app's first message to a new lesson's tutor.
pub fn first_message(lesson: &Lesson) -> String {
    let mut minutes = lesson
        .minutes_per_day
        .map(|m| format!("They have about {} a day.", learn::lesson::minutes_label(m)))
        .unwrap_or_else(|| "They didn't say how much time they have a day.".into());
    let start = lesson.created.unwrap_or_else(|| chrono::Local::now().date_naive());
    match lesson.finish_by {
        Some(finish) => {
            minutes.push_str(&format!(
                " They want to be done by {} ({} from the start)",
                finish.format("%Y-%m-%d"),
                learn::lesson::span_label(start, finish)
            ));
            match learn::lesson::total_minutes(learn::lesson::Pace { minutes: lesson.minutes_per_day, finish_by: Some(finish) }, start) {
                Some(total) => minutes.push_str(&format!(", {} in all: size the lesson to fit.", learn::lesson::total_label(total))),
                None => minutes.push('.'),
            }
        }
        None => minutes.push_str(" They gave no end date."),
    }
    // A lesson planned before it had a tutor (by hand, or rebuilt) continues
    // from its stage instead of starting over.
    if !matches!(lesson.stage, pipeline::Stage::Goal | pipeline::Stage::Clarify) {
        let summary = lesson.stage_summary.as_deref().map(|s| format!(" Its stage says: {}", s.trim())).unwrap_or_default();
        return format!(
            "<learn_event type=\"lesson_started\" summary=\"{}\">\nYou are this lesson's new tutor: [[{}|{}]] (folder `{}`). It was planned before it had a tutor, and is at the {} stage.{summary} The learner's goal, as they wrote it:\n\n> {}\n\n{minutes} Don't start over: read lesson_status, the lesson note and `Research/Curriculum.md` first, then continue from this stage. Greet the learner in a sentence or two and say what comes next.\n</learn_event>",
            lesson.title.replace('"', "'"),
            lesson.path.trim_end_matches(".md"),
            lesson.title,
            lesson.folder,
            lesson.stage.id(),
            lesson.goal.trim().replace('\n', "\n> ")
        );
    }
    format!(
        "<learn_event type=\"lesson_started\" summary=\"{}\">\nA new lesson: [[{}|{}]] (folder `{}`). The learner's goal, as they wrote it:\n\n> {}\n\n{minutes} Begin: set the stage to clarify, then make the goal unambiguous with them.\n</learn_event>",
        lesson.title.replace('"', "'"),
        lesson.path.trim_end_matches(".md"),
        lesson.title,
        lesson.folder,
        lesson.goal.trim().replace('\n', "\n> ")
    )
}

/// A skill's measure in words, for the tutor: "estimate 0.72 (low 0.55,
/// high 0.86) · passed · needs more evidence · placed" (docs/learn-course-design.md,
/// section 3).
pub fn measure_words(
    data: &learn::library::LessonData,
    scheduler: &learn::schedule::Scheduler,
    ai: usize,
    now: chrono::DateTime<chrono::Utc>,
) -> String {
    let m = data.measure(ai);
    if !m.has_evidence() {
        return if data.is_skipped(ai) { "no evidence yet (skipped)".to_owned() } else { "no evidence yet".to_owned() };
    }
    let threshold = data.lesson.mastery_threshold;
    let mut out = format!("estimate {:.2} (low {:.2}, high {:.2})", m.estimate, m.low, m.high);
    let state = if data.is_mastered(scheduler, ai, now) {
        "mastered".to_owned()
    } else if m.reaches(threshold) {
        format!("at the mastery bar, not yet held a week (held {}%)", (data.held(ai) * 100.).round())
    } else if m.passed() {
        "passed".to_owned()
    } else if m.not_yet() {
        "not yet (its high end is under the pass bar)".to_owned()
    } else {
        "not passed".to_owned()
    };
    out.push_str(&format!(" · {state}"));
    if data.needs_more_evidence(ai) {
        out.push_str(" · needs more evidence");
    }
    if data.is_placed(ai) {
        out.push_str(" · placed (resting on credit through harder skills)");
    }
    out
}

/// The `no_progress` line for a skill, when two occasions in a row on it
/// brought no progress: its estimate didn't rise, or its high end stayed
/// under the pass bar (docs/learn-course-design.md, section 4). Not for a
/// skill at the mastery bar: with slips, a learner doing fine can stay
/// short of it a while, so the trigger is no progress, never "not yet mastered".
pub fn no_progress(data: &learn::library::LessonData, ai: usize) -> Option<String> {
    use learn::measure::{Measure, PASS_BAR};
    let atom = data.atoms.get(ai).filter(|a| a.kind == learn::atom::Kind::Skill)?;
    if data.measure(ai).reaches(data.lesson.mastery_threshold) {
        return None;
    }
    let record = data.record();
    let occasions = record.occasions_of(&atom.title);
    let direct: Vec<usize> = (0..occasions.len()).filter(|&i| occasions[i].1.iter().any(|e| e.direct && e.size() > 0.)).collect();
    if direct.len() < 2 {
        return None;
    }
    let stalled = |i: usize| {
        let (after, before) = (Measure::of(&occasions[i..]), Measure::of(&occasions[i + 1..]));
        !(after.estimate > before.estimate + 0.005) || after.high < PASS_BAR
    };
    let (newest, previous) = (direct[0], direct[1]);
    if !stalled(newest) || !stalled(previous) {
        return None;
    }
    let title = |i: usize| record.occasions[occasions[i].0].title.clone();
    let (from, to) = (Measure::of(&occasions[previous + 1..]), Measure::of(&occasions[newest..]));
    Some(format!(
        "no_progress: [[{}]] made no progress on its last two occasions ({}, then {}): its estimate went from {:.2} to {:.2}, high end {:.2}. Another re-check alone won't do: change what the learner studies (a repair explainer, a different source, a worked example, a smaller assignment, splitting the skill, or a missing prerequisite) with record_decision.",
        atom.title,
        title(previous),
        title(newest),
        from.estimate,
        to.estimate,
        to.high
    ))
}

/// The app's message to the tutor when the learner finishes a test: its
/// score when every answer had a grade, else which answers wait for the
/// tutor's (`grade_answers`), with each skill's new measure and any
/// `no_progress` line, from the lesson after the test (`data`, its test `ti`).
pub fn test_finished_message_in(data: &learn::library::LessonData, ti: usize, grades: &[(learn::test_atom::Grade, String)]) -> String {
    match data.tests.get(ti) {
        Some(test) => finished_message(test, grades, Some(data)),
        None => String::new(),
    }
}

/// The `practice_finished` event: a practice (not a review) with
/// something to correct (a miss, "I don't know", or answers waiting for a
/// grade); `None` when it went cleanly or is a review, so the tutor isn't
/// told of every small success (docs/learn-course-design.md, "Practice
/// inside study").
pub fn practice_finished_message(data: &learn::library::LessonData, ti: usize) -> Option<String> {
    let test = data.tests.get(ti).filter(|t| t.is_practice() && !t.is_review())?;
    let missed = learn::practice::missed(test);
    let waiting = test.waiting();
    if missed.is_empty() && waiting.is_empty() {
        return None;
    }
    let skill = test.tests.first().map(|s| format!(" for [[{s}]]")).unwrap_or_default();
    let after = super::course_page::practice_after_label(data, ti).map(|a| format!(" right after \"{a}\"")).unwrap_or_default();
    let mut body = format!(
        "The learner finished the practice [[{}]]{skill}{after} ({} questions). A practice is practice: it doesn't count toward mastery, and a missed one comes back on its own review schedule.",
        test.title,
        test.questions.len()
    );
    let describe = |i: usize| -> String {
        let q = &test.questions[i];
        let r = q.response.as_ref();
        let how = if r.is_some_and(|r| r.dont_know) {
            "\"I don't know\"".to_owned()
        } else if let Some(check) = r.and_then(|r| r.check.as_ref()) {
            if check.passed {
                "its check passed".to_owned()
            } else if check.status.is_empty() {
                "its check failed".to_owned()
            } else {
                format!("its check failed ({})", check.status)
            }
        } else {
            match q.grade() {
                Some(g) => format!("graded {}", learn::log::tally(g)),
                None => "waiting for a grade".to_owned(),
            }
        };
        format!("{} ({}, {how})", i + 1, q.kind.id())
    };
    if !missed.is_empty() {
        body.push_str(&format!(
            " Missed: question{} {}.",
            if missed.len() == 1 { "" } else { "s" },
            missed.iter().map(|&i| describe(i)).collect::<Vec<_>>().join("; ")
        ));
    }
    if !waiting.is_empty() {
        body.push_str(&format!(
            " Waiting for your grade: question{} {}.",
            if waiting.len() == 1 { "" } else { "s" },
            waiting.iter().map(|&i| describe(i)).collect::<Vec<_>>().join("; ")
        ));
    }
    body.push_str("\nRead the answers, thoughts and check output with read_results, grade any answer waiting with grade_answers (with its state), then correct each miss in one short message: what their answer shows, then the fix, built on what they wrote (a worked step or a tiny example where it helps). Don't write a re-check for a practice alone; when a miss shows a gap or a misconception the skill's check should aim at, record it with record_decision.");
    Some(format!("<learn_event type=\"practice_finished\" summary=\"{}\">\n{body}\n</learn_event>", test.title.replace('"', "'")))
}

fn finished_message(
    test: &learn::test_atom::TestAtom,
    grades: &[(learn::test_atom::Grade, String)],
    data: Option<&learn::library::LessonData>,
) -> String {
    use learn::test_atom::TestKind;
    let waiting = test.waiting();
    let link = format!("[[{}]]", test.title);
    let kind = if test.recheck { "re-check".to_owned() } else { test.kind.id().to_owned() };
    let mut body = format!("The learner finished {link} ({kind}, {} questions).", test.questions.len());
    if test.recheck && !test.targets.is_empty() {
        body.push_str(&format!(" It aimed at: {}.", test.targets.join("; ")));
    }
    let dont_know = test.questions.iter().filter(|q| q.response.as_ref().is_some_and(|r| r.dont_know)).count();
    if dont_know > 0 {
        body.push_str(&format!(" They answered \"I don't know\" to {dont_know}."));
    }
    if waiting.is_empty() {
        let score = test.score.map(|s| format!("{}%", (s * 100.).round())).unwrap_or_else(|| "no score".into());
        let skills: Vec<String> = grades
            .iter()
            .map(|(g, next)| {
                let next = learn::grading::next_words(next).map(|w| format!(", {w}")).unwrap_or_default();
                format!("[[{}]] {}/{} rated {}{next}", g.skill, learn::log::tally(g.correct), g.answered, g.rating.label())
            })
            .collect();
        body.push_str(&format!(" Every answer was graded, so it is scored and recorded: {score}. {}.", skills.join("; ")));
        if let Some(data) = data {
            let scheduler = learn::schedule::Scheduler::default();
            let now = chrono::Utc::now();
            let mut skills: Vec<usize> = test.tests.iter().filter_map(|s| data.atom_named(s)).collect();
            for g in test.questions.iter().filter_map(|q| q.response.as_ref()?.gap.clone()) {
                if let Some(i) = data.atom_named(&g).filter(|i| !skills.contains(i)) {
                    skills.push(i);
                }
            }
            let lines: Vec<String> = skills
                .iter()
                .filter(|&&i| data.atoms[i].kind == learn::atom::Kind::Skill)
                .map(|&i| format!("- [[{}]]: {}", data.atoms[i].title, measure_words(data, &scheduler, i, now)))
                .collect();
            if !lines.is_empty() {
                body.push_str(&format!("\nEach skill's measure now:\n{}", lines.join("\n")));
            }
            for &i in &skills {
                if let Some(line) = no_progress(data, i) {
                    body.push_str(&format!("\n{line}"));
                }
            }
        }
        let next = if matches!(test.kind, TestKind::Placement | TestKind::Diagnostic) {
            "It was a placement: its answers count as evidence, and successes credit the skills below (shown as placed). Read the answers with read_results, give each its state with grade_answers where the thoughts show one (lucky, misconception, gap), then adjust the course with record_decision (credit, retire_atom, add_atom, reorder, assign)."
        } else {
            "Read the answers and thoughts with read_results, give each its state with grade_answers where it matters (a lucky guess counts for nothing; a gap names the missing prerequisite), then decide (assess, then act) with record_decision. A skill still not mastered gets a re-check soon, after its repair."
        };
        body.push_str(&format!("\n{next}"));
    } else {
        let list: Vec<String> = waiting.iter().map(|&i| format!("{} ({})", i + 1, test.questions[i].kind.id())).collect();
        body.push_str(&format!(
            " Question{} {} wait{} for your grades. Read them with read_results, then grade each with grade_answers, with its state: score against the rubric and the reference answer, and use the thoughts and any check output to find the misconception; the feedback is for the learner. The test is scored when the last grade lands, and the answer gives each skill's new measure. The learner may grade some themselves meanwhile; your grade replaces theirs.",
            if list.len() == 1 { "" } else { "s" },
            list.join(", "),
            if list.len() == 1 { "s" } else { "" }
        ));
    }
    format!("<learn_event type=\"test_finished\" summary=\"{}\">\n{body}\n</learn_event>", test.title.replace('"', "'"))
}

/// An assignment's link as the tutor writes it.
fn assignment_link(a: &learn::assignment::Assignment) -> String {
    if a.path.is_empty() { format!("[[{}]]", a.title) } else { format!("[[{}|{}]]", a.path.trim_end_matches(".md"), a.title) }
}

/// The app's message to the tutor when the learner hands in an assignment
/// attempt (`attempt`, an index into `assignment.attempts`): its checks'
/// results, its help and stuck points, and that it waits for `grade_assignment`.
pub fn assignment_submitted_message(assignment: &learn::assignment::Assignment, attempt: usize) -> String {
    use learn::assignment::AttemptKind;
    let a = assignment;
    let Some(t) = a.attempts.get(attempt) else {
        return format!(
            "<learn_event type=\"assignment_submitted\" summary=\"{}\">\nThe learner handed in {}.\n</learn_event>",
            a.title.replace('"', "'"),
            assignment_link(a)
        );
    };
    let kind = match t.kind {
        AttemptKind::First => String::new(),
        AttemptKind::Revision => " (a revision after feedback: it completes the assignment but counts as post-explanation)".to_owned(),
        AttemptKind::Redo => format!(
            " (the cold redo{})",
            if t.parts.is_empty() {
                String::new()
            } else {
                format!(" of parts {}", t.parts.iter().map(usize::to_string).collect::<Vec<_>>().join(", "))
            }
        ),
    };
    let minutes = t.minutes.map(|m| format!(" after {m} minutes")).unwrap_or_default();
    let mut body = format!("The learner handed in attempt {}{kind} of {}{minutes}.", t.number, assignment_link(a));
    if t.checks.is_empty() {
        body.push_str(" No part's check ran.");
    } else {
        let checks: Vec<String> = t
            .checks
            .iter()
            .map(|(n, run)| {
                format!(
                    "part {n} {}",
                    if run.passed {
                        "passed".to_owned()
                    } else if run.status.is_empty() {
                        "failed".to_owned()
                    } else {
                        format!("failed ({})", run.status)
                    }
                )
            })
            .collect();
        body.push_str(&format!(" Checks: {}.", checks.join(", ")));
    }
    let helped: Vec<String> =
        t.help.iter().map(|h| format!("part {} ({})", h.part.map_or("?".to_owned(), |p| p.to_string()), h.label)).collect();
    if !helped.is_empty() {
        body.push_str(&format!(" Help given: {}.", helped.join(", ")));
    }
    if !t.stuck.is_empty() {
        body.push_str(&format!(
            " Stuck points on part{} {}.",
            if t.stuck.len() == 1 { "" } else { "s" },
            t.stuck.iter().map(|(n, _)| n.to_string()).collect::<Vec<_>>().join(", ")
        ));
    }
    if !t.self_critique.trim().is_empty() {
        body.push_str(" They wrote a self-critique against the exemplar.");
    }
    let criteria = a.criteria_for(t).len();
    body.push_str(&format!(
        "\nRead it with read_results (`assignment`): open the files handed in at their snapshot, and read the checks' output, the stuck points and the help. Then grade all {criteria} rubric criteria with grade_assignment: each a grade, its state (`gap` with the skill it names) and feedback tied to the criterion, with overall feedback at the step the work stopped on. It is scored once, when the last criterion is graded; a cold redo is scheduled for any part that failed its check or had help. Read the code or the work itself, not only the checks."
    ));
    format!("<learn_event type=\"assignment_submitted\" summary=\"{}\">\n{body}\n</learn_event>", a.title.replace('"', "'"))
}

/// The app's message when an assignment has been started but its workspace
/// hasn't changed for `days` days: a gentle check-in.
pub fn assignment_idle_message(assignment: &learn::assignment::Assignment, days: i64) -> String {
    let a = assignment;
    let left = a.parts_left();
    let part = left
        .first()
        .and_then(|&n| a.part(n))
        .map(|p| format!(" They are on part {} of {} ({}).", p.number, a.parts.len(), p.title))
        .unwrap_or_default();
    let stuck = a
        .open_attempt()
        .filter(|t| !t.stuck.is_empty())
        .map(|t| {
            format!(
                " They wrote stuck points on part{} {}.",
                if t.stuck.len() == 1 { "" } else { "s" },
                t.stuck.iter().map(|(n, _)| n.to_string()).collect::<Vec<_>>().join(", ")
            )
        })
        .unwrap_or_default();
    let body = format!(
        "{} was started, but its workspace hasn't changed in {days} days.{part}{stuck}\nCheck in once, gently, in a sentence or two: ask how it's going and whether something is blocking them. Offer help at the step they're on, set by its skills' estimates (a worked example early for a skill under the pass bar{}), or a smaller piece of the part. Don't press, grade or change the plan for idleness alone; if they say it's too big or not the right time, shorten or defer it with record_decision (`assign`).",
        assignment_link(a),
        if a.help == learn::assignment::HelpMode::HintsOnly { "; this one is hints-only, so hints, never a worked solution" } else { "" }
    );
    format!("<learn_event type=\"assignment_idle\" summary=\"{}\">\n{body}\n</learn_event>", a.title.replace('"', "'"))
}

/// The app's message when the learner opens a lesson after `days` days
/// away: welcome them, and offer a placement.
pub fn returned_message(lesson: &Lesson, days: i64) -> String {
    let body = format!(
        "The learner opened [[{}|{}]] after {days} days away. Welcome them back in a sentence. Skills may have slipped in that time, and they may have learned related things elsewhere, so offer a short placement before going on: ask whether they studied anything related since, and if they accept, have the quiz-writer write one (`kind: placement`) on the skills near their edge (the most advanced ones they may have, if they studied beyond the lesson). It is an offer, never required: if they'd rather continue, go on with the next step, and let the re-checks and FSRS's reviews catch what slipped.",
        lesson.path.trim_end_matches(".md"),
        lesson.title
    );
    format!("<learn_event type=\"returned\" summary=\"Back after {days} days\">\n{body}\n</learn_event>")
}

/// The app's message when the learner disputes a grade: `note` is the
/// test's or assignment's note title, `place` the question or criterion
/// ("question 3", "criterion 2"), `reason` the learner's words.
pub fn grade_disputed_message(note: &str, place: &str, reason: &str) -> String {
    let regrade = if place.to_lowercase().starts_with("criterion") { "grade_assignment with `regrade: true`" } else { "grade_answers" };
    let body = format!(
        "The learner disputes the grade on {place} of [[{note}]]:\n\n> {}\n\nRe-read their answer or work with this reason in view (read_results), against the rubric and the reference. If they are right, re-grade it with {regrade}, with feedback that says what you missed. If you still judge your grade right, say why in two or three sentences tied to the rubric point, and leave it: their own grade then stands, marked disputed, and you don't argue further. Either way, log it with record_decision (`continue`); if this question was disputed before, start the question-verifier on it.",
        reason.trim().replace('\n', "\n> ")
    );
    format!("<learn_event type=\"grade_disputed\" summary=\"{}\">\n{body}\n</learn_event>", format!("{note}, {place}").replace('"', "'"))
}

/// Sends `text` to the lesson's tutor (queued if it is working; loaded if
/// it isn't in memory). Nothing happens when the lesson has no tutor.
pub fn tell_tutor(vault: &Path, lesson: &Lesson, text: String, cx: &mut App) {
    let Some(tutor) = lesson.tutor.clone() else { return };
    let Some(hub) = crate::chat::hub_in(vault, Space::Learn, cx) else { return };
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let id = format!("learn-event:{tutor}:{at}");
    hub.update(cx, |hub: &mut ChatHub, cx| {
        // A send while the tutor replies (or waits on its agents) is refused,
        // and the event (a finished placement) was lost: it queues instead.
        let busy = hub.service.engine().thread(&tutor).is_some_and(|t| t.record.meta.status.busy());
        let command = if busy {
            Command::Queue {
                thread: tutor.clone(),
                item: chat_model::QueuedMessage {
                    id,
                    text,
                    context: Vec::new(),
                    workspace: None,
                    images: Vec::new(),
                    files: Vec::new(),
                    compact: false,
                },
            }
        } else {
            Command::Send { thread: tutor.clone(), client_id: id, text, context: Vec::new(), workspace: None }
        };
        if hub.service.engine().thread(&tutor).is_some() {
            hub.command(command, cx);
        } else {
            hub.service.command_loaded(&tutor, command);
            cx.notify();
        }
    });
}

/// Starts another chat with the lesson's tutor beside its first one (the
/// popup's New chat): the tutor's role on the lesson's model, without the
/// lesson's history (its instructions say to read the lesson first). Its
/// first message titles it. Returns its id; the caller records it in the
/// lesson's `chats`.
pub fn start_side_chat(vault: &Path, lesson: &Lesson, cx: &mut App) -> Result<String, String> {
    let hub = crate::chat::hub_in(vault, Space::Learn, cx).ok_or("The Learn store couldn't be opened.")?;
    let id = uuid::Uuid::new_v4().to_string();
    let settings = settings_for();
    let patch = crate::chat::model_picker::ModelChoice::of(&settings).patch(settings.mode);
    let errors = hub.update(cx, |hub: &mut ChatHub, cx| {
        let mut errors = Vec::new();
        for command in [
            Command::Create { id: id.clone(), settings: patch },
            Command::SetRole { thread: id.clone(), role: Some(pipeline::TUTOR.to_owned()) },
        ] {
            errors.extend(hub.command(command, cx).errors.clone());
        }
        errors
    });
    if let Some(error) = errors.last() {
        return Err(format!("The chat couldn't start: {error}"));
    }
    remember(vault, &id, &lesson.path);
    Ok(id)
}

/// Starts a lesson's tutor in the Learn hub: a chat with the tutor's role,
/// titled for the lesson, sent the lesson's first message. Returns its id.
pub fn start_tutor(vault: &Path, lesson: &Lesson, cx: &mut App) -> Result<String, String> {
    let hub = crate::chat::hub_in(vault, Space::Learn, cx).ok_or("The Learn store couldn't be opened.")?;
    let id = uuid::Uuid::new_v4().to_string();
    let settings = settings_for();
    let patch = crate::chat::model_picker::ModelChoice::of(&settings).patch(settings.mode);
    let errors = hub.update(cx, |hub: &mut ChatHub, cx| {
        let mut errors = Vec::new();
        for command in [
            Command::Create { id: id.clone(), settings: patch },
            Command::SetRole { thread: id.clone(), role: Some(pipeline::TUTOR.to_owned()) },
            Command::Send {
                thread: id.clone(),
                client_id: format!("learn:{id}"),
                text: first_message(lesson),
                context: Vec::new(),
                workspace: None,
            },
            // After the first message, which would otherwise title it.
            Command::Rename { thread: id.clone(), title: format!("Tutor · {}", lesson.title) },
        ] {
            errors.extend(hub.command(command, cx).errors.clone());
        }
        errors
    });
    if let Some(error) = errors.last() {
        return Err(format!("The tutor couldn't start: {error}"));
    }
    remember(vault, &id, &lesson.path);
    Ok(id)
}

// ---- the lesson's chats with the learner (the tutor popup, Tutor panes) ----

/// Records `chat` in the lesson note's `chats` (once) and returns the
/// lesson's chats with the learner: its tutor, then the others.
pub fn record_chat(vault: &Path, lesson: &str, chat: &str) -> Result<Vec<String>, String> {
    let text = std::fs::read_to_string(vault.join(lesson)).map_err(|e| e.to_string())?;
    let parsed = Lesson::parse(lesson, &text).ok_or("The lesson's note couldn't be read.")?;
    let mut chats = parsed.chats.clone();
    if !chats.iter().any(|c| c == chat) && parsed.tutor.as_deref() != Some(chat) {
        chats.push(chat.to_owned());
        let written = learn::props::set(&text, &[("chats", note_model::frontmatter::PropertyValue::List(chats.clone()))])?;
        std::fs::write(vault.join(lesson), written).map_err(|e| e.to_string())?;
        crate::index::of(vault).touched([lesson.to_owned()]);
    }
    remember(vault, chat, lesson);
    Ok(parsed.tutor.into_iter().chain(chats).collect())
}

/// Whether `chat` is a fork of one of `chats` (an agent's chat isn't).
pub fn is_fork_of(vault: &Path, chats: &[String], chat: &str, cx: &App) -> bool {
    let Some(hub) = crate::chat::hub_in_if_open(vault, Space::Learn, cx) else { return false };
    hub.read(cx).service.engine().thread(chat).is_some_and(|t| {
        let meta = &t.record.meta;
        meta.subagent_of.is_none() && meta.forked_from.as_ref().is_some_and(|f| chats.contains(&f.id))
    })
}

fn last_used() -> &'static Mutex<HashMap<(PathBuf, String), String>> {
    static LAST: OnceLock<Mutex<HashMap<(PathBuf, String), String>>> = OnceLock::new();
    LAST.get_or_init(Default::default)
}

/// The learner is talking in `chat`, one of `lesson`'s chats.
pub fn note_used(vault: &Path, lesson: &str, chat: &str) {
    last_used().lock().unwrap().insert((vault.to_owned(), lesson.to_owned()), chat.to_owned());
}

/// The lesson's chat the learner used last (Add to Tutor goes there): the
/// one shown last in Learn or a Tutor pane, else the one with the latest
/// activity, else the tutor.
pub fn chat_used_last(vault: &Path, lesson: &str, chats: &[String], cx: &App) -> Option<String> {
    if let Some(chat) = last_used().lock().unwrap().get(&(vault.to_owned(), lesson.to_owned())).filter(|c| chats.contains(c)) {
        return Some(chat.clone());
    }
    let latest = crate::chat::hub_in_if_open(vault, Space::Learn, cx).and_then(|hub| {
        let summaries = hub.read(cx).service.summaries();
        chats
            .iter()
            .filter_map(|c| summaries.iter().find(|s| &s.id == c))
            .max_by_key(|s| s.last_activity_at.max(s.updated_at))
            .map(|s| s.id.clone())
    });
    latest.or_else(|| chats.first().cloned())
}

/// The skills a focus line names (`[[path|title]]` links to atoms, tests,
/// assignments or explainers), at most four.
fn skills_in_focus(data: &learn::library::LessonData, focus: &str) -> Vec<usize> {
    use learn::atom::Kind;
    let mut out: Vec<usize> = Vec::new();
    let mut add = |i: usize| {
        if data.atoms[i].kind == Kind::Skill && !out.contains(&i) && out.len() < 4 {
            out.push(i);
        }
    };
    let mut targets = Vec::new();
    let mut rest = focus;
    while let Some(start) = rest.find("[[") {
        let Some(end) = rest[start..].find("]]") else { break };
        let raw = &rest[start + 2..start + end];
        let inner = raw.split('|').next().unwrap_or("").trim();
        // A deck card's link keeps its heading (`Deck.md#Card`): that names the card.
        targets.push(if inner.contains(".md#") { inner.to_owned() } else { learn::props::link_target(&rest[start..start + end + 2]) });
        rest = &rest[start + end + 2..];
    }
    for target in targets {
        let path = target.trim_end_matches(".md");
        let same = |p: &str| p.trim_end_matches(".md") == path;
        if let Some(i) = data.atoms.iter().position(|a| same(&a.path)) {
            add(i);
        } else if let Some(t) = data.tests.iter().find(|t| same(&t.path)) {
            t.tests.iter().filter_map(|s| data.atom_named(s)).for_each(&mut add);
        } else if let Some(a) = data.assignments.iter().find(|a| same(&a.path)) {
            a.tests.iter().filter_map(|s| data.atom_named(s)).for_each(&mut add);
        } else {
            // An explainer or a source: the skills whose content (or explainer) names it.
            let name = target.rsplit('/').next().unwrap_or(&target).to_owned();
            for i in 0..data.atoms.len() {
                let named = data.atoms[i].content.iter().any(|c| c.is_source(&target) || c.is_source(&format!("[[{name}]]")))
                    || data.atoms[i].explainer.as_deref().is_some_and(|e| e == target || e.rsplit('/').next() == Some(name.as_str()));
                if named {
                    add(i);
                }
            }
        }
    }
    out
}

/// Where the learner is, for each message sent from the tutor popup or a
/// Tutor pane (`ChatPane::set_app_context`): the lesson, its stage, the
/// next step, what they're looking at in Learn (`focus`) and the measure of
/// the skills it names, the assignment being worked on and its part, and
/// what's next for them. The tools give the rest.
pub fn lesson_context(
    library: &learn::library::Library,
    lesson: &str,
    scheduler: &learn::schedule::Scheduler,
    focus: Option<&str>,
) -> Option<String> {
    use learn::library::Item;
    let li = library.lesson_at(lesson)?;
    let data = &library.lessons[li];
    let now = chrono::Utc::now();
    let progress = data.progress(scheduler, now);
    let mut lines = vec![
        format!("learn lesson: [[{}|{}]]", data.lesson.path.trim_end_matches(".md"), data.lesson.title),
        format!(
            "lesson stage: {} ({})",
            data.lesson.stage.label(),
            data.lesson.stage_summary.clone().unwrap_or_else(|| data.lesson.stage.description().to_owned())
        ),
        format!("lesson progress: {} of {} atoms mastered, {} being learned", progress.mastered, progress.total, progress.learning),
    ];
    if let Some(step) = data.next_step(scheduler, now) {
        lines.push(format!("lesson next step: {}", data.step_label(&step)));
    }
    if let Some(focus) = focus.filter(|f| !f.is_empty()) {
        lines.push(format!("the learner is looking at: {focus}"));
        for ai in skills_in_focus(data, focus) {
            lines.push(format!(
                "measure of [[{}|{}]]: {}",
                data.atoms[ai].path.trim_end_matches(".md"),
                data.atoms[ai].title,
                measure_words(data, scheduler, ai, now)
            ));
        }
    }
    for a in data.assignments.iter().filter(|a| a.in_progress()) {
        let attempt = a.open_attempt();
        let parts = attempt.map_or(a.parts.len(), |t| if t.parts.is_empty() { a.parts.len() } else { t.parts.len() });
        let left = a.parts_left();
        let part = match left.first().and_then(|&n| a.part(n)) {
            Some(p) => format!("part {} of {parts} ({}; stop when: {})", p.number, p.title, p.stop_when),
            None => "every part's check passes; ready to hand in".to_owned(),
        };
        let help = attempt.map(|t| t.help.len()).filter(|&n| n > 0).map(|n| format!(", {n} help so far")).unwrap_or_default();
        let hints_only = if a.help == learn::assignment::HelpMode::HintsOnly { ", hints-only" } else { "" };
        lines.push(format!("assignment in progress: [[{}|{}]], {part}{help}{hints_only}", a.path.trim_end_matches(".md"), a.title));
    }
    let next: Vec<String> = library
        .queue(scheduler, now, Some(li))
        .iter()
        .take(4)
        .map(|q| match q.item {
            Item::Memory(ai) => format!("recall [[{}|{}]]", data.atoms[ai].path.trim_end_matches(".md"), data.atoms[ai].title),
            Item::Skill(ai) if data.atoms[ai].memory.is_new() => {
                format!("learn [[{}|{}]] (its explainer, then a quiz)", data.atoms[ai].path.trim_end_matches(".md"), data.atoms[ai].title)
            }
            Item::Skill(ai) => format!("a new quiz on [[{}|{}]]", data.atoms[ai].path.trim_end_matches(".md"), data.atoms[ai].title),
            Item::Test(ti) => format!("take [[{}|{}]]", data.tests[ti].path.trim_end_matches(".md"), data.tests[ti].title),
            Item::Assignment(ai) => {
                format!("work on [[{}|{}]]", data.assignments[ai].path.trim_end_matches(".md"), data.assignments[ai].title)
            }
            Item::Study { skill, content } => format!(
                "study for [[{}|{}]]: {}",
                data.atoms[skill].path.trim_end_matches(".md"),
                data.atoms[skill].title,
                data.atoms[skill].content[content].label()
            ),
        })
        .collect();
    lines.push(if next.is_empty() {
        "next for the learner: nothing queued today".to_owned()
    } else {
        format!("next for the learner: {}", next.join("; "))
    });
    let packs = learn::pack::ids_used(&data.decks, None);
    if !packs.is_empty() {
        lines.push(format!("lesson packs: {} (each pack's guide is in lesson_status)", packs.join(", ")));
    }
    Some(lines.join("\n"))
}

/// A passage of an explainer, for Add to Tutor: a quote chip naming the
/// explainer and where the passage is (its section, figure and kind of block).
pub fn explainer_record(
    explainer: &str,
    title: &str,
    lesson: Option<(&str, &str)>,
    selected: &super::explainer::select::Selected,
) -> Option<chat_model::ContextRecord> {
    let text = selected.text.trim();
    if text.is_empty() {
        return None;
    }
    let start = &selected.start;
    let mut value = serde_json::json!({
        "kind": "explainer-selection",
        "id": crate::chat::records::new_id("explainer-selection"),
        "path": explainer,
        "title": title,
        "text": text,
        "block": start.kind,
    });
    if let Some((n, section)) = &start.section {
        value["sectionNumber"] = serde_json::json!(n);
        value["sectionTitle"] = serde_json::json!(section);
    }
    if let Some(figure) = &start.figure {
        value["figure"] = serde_json::json!(figure);
    }
    if let Some((path, name)) = lesson {
        value["lesson"] = serde_json::json!(path);
        value["lessonTitle"] = serde_json::json!(name);
    }
    serde_json::from_value(value).ok()
}

/// A passage selected in a test's question or review, or a review card,
/// for Add to Tutor: a quote chip naming where it is (`learn/text_select.rs`).
pub fn learn_selection_record(
    source: &str,
    path: &str,
    title: &str,
    place: &str,
    lesson: Option<(&str, &str)>,
    text: &str,
) -> Option<chat_model::ContextRecord> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let mut value = serde_json::json!({
        "kind": "learn-selection",
        "id": crate::chat::records::new_id("learn-selection"),
        "source": source,
        "path": path,
        "title": title,
        "where": place,
        "text": text,
    });
    if let Some((path, name)) = lesson {
        value["lesson"] = serde_json::json!(path);
        value["lessonTitle"] = serde_json::json!(name);
    }
    serde_json::from_value(value).ok()
}

/// An atom, for Ask the tutor: an atom chip with its question (or
/// description) and answer, and whether the learner has seen the answer.
pub fn atom_record(atom: &learn::atom::Atom, lesson: &Lesson, from: &str, revealed: bool) -> Option<chat_model::ContextRecord> {
    let value = serde_json::json!({
        "kind": "learn-atom",
        "id": crate::chat::records::new_id("learn-atom"),
        "path": atom.path,
        "title": atom.title,
        "atomKind": atom.kind.label().to_lowercase(),
        "question": atom.question,
        "answer": atom.answer,
        "description": atom.description,
        "lesson": lesson.path,
        "lessonTitle": lesson.title,
        "from": from,
        "revealed": revealed,
    });
    serde_json::from_value(value).ok()
}

thread_local! {
    /// The Learn panes open, so a Tutor pane can say what the learner is looking at.
    static LEARN_PANES: std::cell::RefCell<Vec<WeakEntity<super::LearnPane>>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A Learn pane opened (`LearnPane::new`).
pub fn register_learn_pane(pane: WeakEntity<super::LearnPane>) {
    LEARN_PANES.with(|panes| {
        let mut panes = panes.borrow_mut();
        panes.retain(|p| p.upgrade().is_some());
        panes.push(pane);
    });
}

/// What the learner is looking at in an open Learn pane on `lesson`.
pub fn learn_focus_for(lesson: &str, cx: &App) -> Option<String> {
    let panes: Vec<Entity<super::LearnPane>> = LEARN_PANES.with(|panes| panes.borrow().iter().filter_map(WeakEntity::upgrade).collect());
    panes.into_iter().find_map(|pane| {
        let pane = pane.read(cx);
        (pane.current_lesson().as_deref() == Some(lesson)).then(|| pane.learn_focus()).flatten()
    })
}
