//! Learn's tools (docs/learn-pipeline.md, "Tools"; docs/learn-course-design.md,
//! section 8, "Tools"), offered only to the Learn space's chats: a lesson's
//! tutor and the agents it starts.
//!
//! - **Which lesson:** a call works on the calling chat's lesson: the
//!   lesson whose `tutor` is the chat, or the chat that started it. A
//!   `lesson` argument (a path or title) names one explicitly (the
//!   developer screen's calls have no chat).
//! - **Tutor only:** `set_stage`, `start_agent`, `set_limits`, `grade_answers`,
//!   `grade_assignment`, `record_evidence`, `record_help` and
//!   `record_decision` (the tutor orchestrates, grades and talks with the
//!   learner; agents start no agents).
//! - **Familiar shapes** (AGENTS.md, "Tools for agents"): an assignment is
//!   a course handout with a Gradescope-style rubric and checks that are
//!   shell commands judged by their exit status; questions and tests are
//!   Markdown in the question format; a decision is PATS's menu of moves
//!   with a plan of at most 50 words. Each tool's description names its
//!   shape and the document that defines it, and an input outside it gets
//!   an error naming what is supported.
//! - **Writing:** files are written off the UI thread and the vault index is
//!   told, so the Learn pane rescans and shows the change, as a hand edit
//!   would. A decision's changes keep snapshots in the Learn store
//!   (`learn::decision`) so the learner can undo them.

use crate::agent_tools::{Call, Category, Effect, Tool, ToolResult, integer, ready, string};
use crate::learn::agents::{measure_words, no_progress};
use gpui_kit::*;
use learn::assignment::{self, Assignment, CriterionInput};
use learn::atom::{self, AtomText, Bloom, Content, ContentKind, Kind, Knowledge, Purpose};
use learn::decision::{self, Draft, Edit, EditText};
use learn::evidence::{self, HelpKind};
use learn::lesson::{GradePart, GradingPart};
use learn::library::{LessonData, Library};
use learn::measure::{Assist, State};
use learn::pipeline::{self, Stage};
use learn::pool;
use learn::props::{self, link, link_name, same_name};
use learn::question::{self, Grader};
use learn::schedule::{Scheduler, short_interval};
use learn::test_atom::{self, TestKind};
use note_model::frontmatter::PropertyValue;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub use crate::agent_tools::LEARN_GUIDE as GUIDE;

fn now() -> chrono::DateTime<chrono::Utc> {
    chrono::Utc::now()
}

fn today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

/// Whose lesson a call works on: the tutor chat behind the caller, whether
/// the caller is that tutor, and an explicit `lesson`.
#[derive(Clone, Debug)]
pub(super) struct Target {
    pub(super) vault: PathBuf,
    pub(super) tutor: Option<String>,
    pub(super) is_tutor: bool,
    pub(super) lesson: Option<String>,
}

pub(super) fn target(call: &Call, cx: &mut App) -> Target {
    let mut t = Target { vault: call.vault.clone(), tutor: None, is_tutor: false, lesson: call.args.text("lesson") };
    if let Some(chat) = &call.chat
        && let Some(hub) = crate::chat::hub_of(&call.vault, chat, cx)
        && let Some(state) = hub.read(cx).service.engine().thread(chat)
    {
        let meta = &state.record.meta;
        if meta.role().as_deref() == Some(pipeline::TUTOR) {
            t.tutor = Some(chat.clone());
            t.is_tutor = true;
        } else {
            t.tutor = meta.delegated_from().map(|d| d.thread);
        }
    }
    // A call with no chat: the developer screen acts as the tutor, a
    // headless run (`--learn-tools`) as the role it names.
    if call.chat.is_none() {
        t.is_tutor = headless_role().is_none_or(|role| role == pipeline::TUTOR);
    }
    t
}

static HEADLESS_ROLE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// The role calls with no chat act as (`notolibra-native --learn-tools`);
/// `None`, the tutor.
pub fn set_headless_role(role: Option<String>) {
    *HEADLESS_ROLE.lock().unwrap() = role;
}

fn headless_role() -> Option<String> {
    HEADLESS_ROLE.lock().unwrap().clone()
}

/// The lesson a call works on, in a fresh scan.
pub(super) fn lesson<'a>(library: &'a Library, t: &Target) -> Result<&'a LessonData, String> {
    if let Some(named) = &t.lesson {
        let named = link_name(named);
        return library
            .lessons
            .iter()
            .find(|l| l.lesson.path == named || l.lesson.path.trim_end_matches(".md") == named || same_name(&l.lesson.title, &named))
            .ok_or_else(|| format!("No lesson named {named} in Learning/."));
    }
    let Some(tutor) = &t.tutor else {
        return Err("This chat isn't a lesson's tutor or one of its agents; name the lesson with `lesson`.".into());
    };
    library
        .lessons
        .iter()
        .find(|l| l.lesson.owns_chat(tutor))
        .ok_or_else(|| "No lesson has this chat's tutor; name the lesson with `lesson`.".into())
}

pub(super) fn write(vault: &Path, files: Vec<(String, String)>) -> Result<(), String> {
    let mut written = Vec::new();
    for (path, text) in files {
        let full = vault.join(&path);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("Couldn't make {path}'s folder: {e}"))?;
        }
        std::fs::write(&full, text).map_err(|e| format!("Couldn't write {path}: {e}"))?;
        written.push(path);
    }
    crate::index::of(vault).touched(written);
    Ok(())
}

pub(super) fn read(vault: &Path, path: &str) -> Result<String, String> {
    std::fs::read_to_string(vault.join(path)).map_err(|e| format!("Couldn't read {path}: {e}"))
}

/// Runs `work` on a fresh scan of the vault's lessons, off the UI thread.
fn with_lesson(
    call: &Call,
    cx: &mut App,
    work: impl FnOnce(&Path, &LessonData, &Target) -> Result<String, String> + Send + 'static,
) -> Task<ToolResult> {
    with_library(call, cx, move |vault, _, data, t| work(vault, data, t))
}

/// [`with_lesson`], with every lesson (for links across lessons).
pub(super) fn with_library(
    call: &Call,
    cx: &mut App,
    work: impl FnOnce(&Path, &Library, &LessonData, &Target) -> Result<String, String> + Send + 'static,
) -> Task<ToolResult> {
    let t = target(call, cx);
    crate::agent_tools::background(cx, move || {
        let library = crate::learn::explainer::reading::scan_library(&t.vault);
        let data = lesson(&library, &t)?;
        work(&t.vault, &library, data, &t)
    })
}

pub(super) fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn list(ns: &[usize]) -> String {
    ns.iter().map(usize::to_string).collect::<Vec<_>>().join(", ")
}

fn percent(x: f32) -> String {
    format!("{}%", (x * 100.).round())
}

/// The lesson's skill atom named `name`, or an error naming the skills.
fn skill_index(data: &LessonData, name: &str) -> Result<usize, String> {
    let name = link_name(name);
    data.atom_named(&name).filter(|&i| data.atoms[i].kind == Kind::Skill).ok_or_else(|| {
        let skills: Vec<String> = data.atoms.iter().filter(|a| a.kind == Kind::Skill).map(|a| link(&a.title)).take(12).collect();
        format!(
            "{name} isn't a skill atom of this lesson (its skills: {}).",
            if skills.is_empty() { "none yet".to_owned() } else { skills.join(", ") }
        )
    })
}

pub(super) fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect())
        .unwrap_or_default()
}

/// The keys of `object` outside `allowed`, as an error naming what is supported.
pub(super) fn unknown_keys(object: &Value, allowed: &[&str], what: &str, doc: &str) -> Result<(), String> {
    if let Some(map) = object.as_object()
        && let Some(key) = map.keys().find(|k| !allowed.contains(&k.as_str()))
    {
        return Err(format!(
            "{what} has no `{key}`: it takes {} ({doc}).",
            allowed.iter().map(|k| format!("`{k}`")).collect::<Vec<_>>().join(", ")
        ));
    }
    Ok(())
}

/// The lesson note's `status: done` when its grade says it is finished
/// (docs/learn-course-design.md, section 6), added to `files`; the words for it.
fn finish_lesson(vault: &Path, after: &LessonData, files: &mut Vec<(String, String)>) -> Result<Option<String>, String> {
    let grade = after.grade(&Scheduler::default(), now());
    if !grade.finished || after.lesson.status == learn::lesson::Status::Done {
        return Ok(None);
    }
    let path = after.lesson.path.clone();
    let text = match files.iter().position(|(p, _)| *p == path) {
        Some(i) => files.remove(i).1,
        None => read(vault, &path)?,
    };
    files.push((path, props::set(&text, &[("status", PropertyValue::Text(learn::lesson::Status::Done.id().into()))])?));
    Ok(Some(format!(
        "The lesson's grade is {} against its threshold of {}, and every required assignment has passed: the lesson is finished (status done). Its memories stay in the reviews and its skills in FSRS, so tell the learner, and suggest a re-check if the grade slips.",
        percent(grade.total),
        percent(grade.threshold)
    )))
}

/// Each skill's measure after an occasion, and the skills that made no
/// progress twice in a row.
fn measures_after(data: &LessonData, skills: &[String]) -> String {
    let scheduler = Scheduler::default();
    let mut out = String::new();
    let mut seen: Vec<usize> = Vec::new();
    for s in skills {
        let Some(ai) = data.atom_named(s).filter(|&i| data.atoms[i].kind == Kind::Skill) else { continue };
        if seen.contains(&ai) {
            continue;
        }
        seen.push(ai);
        out.push_str(&format!("\n- [[{}]]: {}", data.atoms[ai].title, measure_words(data, &scheduler, ai, now())));
    }
    for &ai in &seen {
        if let Some(line) = no_progress(data, ai) {
            out.push_str(&format!("\n{line}"));
        }
    }
    if out.is_empty() { out } else { format!("\nEach skill's measure now:{out}") }
}

// ---- lesson_status ----

fn atom_state(data: &LessonData, scheduler: &Scheduler, ai: usize) -> String {
    let at = now();
    let atom = &data.atoms[ai];
    if atom.kind == Kind::Skill {
        let mut out = measure_words(data, scheduler, ai, at);
        if let Some(due) = atom.memory.due {
            out.push_str(&if due <= at { ", due now".to_owned() } else { format!(", due in {}", short_interval(due - at)) });
        }
        if data.is_skipped(ai) {
            out.push_str(", set aside (\"I already know this\" or retired as known)");
        }
        return out;
    }
    let result = match atom.last_score {
        Some(score) => format!(", last recall {}", if score > 0. { "right" } else { "missed" }),
        None => String::new(),
    };
    if atom.memory.is_new() {
        let waiting = if data.skills_of_memory(ai).is_empty() {
            ", has no skill so it is never reviewed: give it one in `requires` with write_atoms"
        } else if !data.memory_ready(scheduler, ai, at) {
            ", waits for its skill to be begun"
        } else {
            ""
        };
        return format!("new{waiting}");
    }
    let mastery = percent(data.mastery(scheduler, ai, at));
    let due = atom
        .memory
        .due
        .map(|d| if d <= at { "due now".to_owned() } else { format!("due in {}", short_interval(d - at)) })
        .unwrap_or_default();
    let word = if data.is_mastered(scheduler, ai, at) { "mastered" } else { "learning" };
    format!("{word}, recall {mastery}, {due}{result}")
}

/// A skill's measure in detail: its occasions in the full measure, held,
/// and the help that preceded its unaided successes.
fn skill_detail(data: &LessonData, ai: usize) -> String {
    let history = data.history(ai);
    let mut out = String::new();
    let counted: Vec<String> = history
        .iter()
        .filter(|e| e.fraction > 0.)
        .map(|e| {
            let share = if e.fraction < 0.999 { format!(" × {:.2}", e.fraction) } else { String::new() };
            let grade = e.grade.map(|g| format!(" {}", percent(g))).unwrap_or_else(|| " (credit)".into());
            format!("{}{grade}, {:.1} items{share}", e.occasion.title, e.items)
        })
        .collect();
    let m = data.measure(ai);
    if m.has_evidence() {
        out.push_str(&format!("\n  in the measure: {:.1} items ({:.1} inferred) from {}", m.items, m.inferred, counted.join("; ")));
        let older = history.iter().filter(|e| e.fraction <= 0.).count();
        if older > 0 {
            out.push_str(&format!("; {} older (history only)", plural(older, "occasion", "occasions")));
        }
    }
    let stability = data.atoms[ai].memory.state.map(|s| s.stability).unwrap_or(0.);
    out.push_str(&format!(
        "\n  held {} (FSRS stability {:.1} days of {})",
        percent(data.held(ai)),
        stability,
        learn::library::HELD_STABILITY
    ));
    for e in history.iter().filter(|e| e.unaided_success && !e.help_before.is_empty()) {
        let help: Vec<String> =
            e.help_before.iter().map(|h| format!("{} \"{}\"", h.label, h.text.chars().take(80).collect::<String>())).collect();
        out.push_str(&format!("\n  before the unaided success in {}: {}", e.occasion.title, help.join("; ")));
    }
    out
}

fn assignment_state(data: &LessonData, a: &Assignment) -> String {
    let mut parts = vec![a.status.label().to_lowercase()];
    if let Some(attempt) = a.attempts.last() {
        let kind = match attempt.kind {
            assignment::AttemptKind::First => "",
            assignment::AttemptKind::Revision => " (revision)",
            assignment::AttemptKind::Redo => " (redo)",
        };
        parts.push(format!("attempt {}{kind}", attempt.number));
    }
    if let Some(s) = a.score() {
        parts.push(format!("score {}", percent(s)));
    }
    if a.passed(data.lesson.mastery_threshold) {
        parts.push("passed".into());
    }
    if a.waiting() {
        parts.push("waiting for your grades (grade_assignment)".into());
    }
    if a.in_progress() {
        let left = a.parts_left();
        parts.push(if left.is_empty() {
            "every part's check passes: ready to hand in".to_owned()
        } else {
            format!("parts left {}", list(&left))
        });
    }
    if let Some(redo) = &a.redo {
        let due = if redo.due <= today() { "due now".to_owned() } else { format!("due {}", redo.due.format("%Y-%m-%d")) };
        parts.push(format!("redo {due}{}", if redo.parts.is_empty() { String::new() } else { format!(" (parts {})", list(&redo.parts)) }));
    }
    if a.capstone {
        parts.push("capstone".into());
    }
    if a.help == assignment::HelpMode::HintsOnly {
        parts.push("hints-only".into());
    }
    parts.push(format!("{} of {} min", plural(a.parts.len(), "part", "parts"), a.minutes.map_or("?".to_owned(), |m| m.to_string())));
    parts.join(" · ")
}

/// Skills `lesson_status` lists in full; past it, those begun and the next [`SKILL_NEXT`].
const SKILL_WINDOW: usize = 40;
const SKILL_NEXT: usize = 20;

fn lesson_status(call: Call, cx: &mut App) -> Task<ToolResult> {
    let args = call.args.value();
    with_lesson(&call, cx, move |vault, data, _| {
        let scheduler = Scheduler::default();
        let at = now();
        let l = &data.lesson;
        let mut out = format!(
            "Lesson: [[{}|{}]]\nFolder: {}\nStage: {} ({})\nStatus: {}\n",
            l.path.trim_end_matches(".md"),
            l.title,
            l.folder,
            l.stage.id(),
            l.stage.description(),
            l.status.label().to_lowercase()
        );
        match (&l.provider, &l.model) {
            (Some(p), Some(m)) => out.push_str(&format!("Model: {p} {m}\n")),
            _ => out.push_str("Model: the new-chat default\n"),
        }
        out.push_str(&format!("Goal: {}\n", l.goal));
        let time = l.minutes_per_day.map(learn::lesson::minutes_label).unwrap_or_else(|| "not given".into());
        let end = l.finish_by.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_else(|| "none".into());
        out.push_str(&format!("Time a day: {time}; finish by: {end}\n"));
        out.push_str(&format!(
            "Limits: {} new ({}) and {} reviews ({}) a day; across lessons {} new and {} reviews; today {} new, {} reviews\n",
            l.new_per_day,
            l.set_by("new_per_day").label(),
            l.reviews_per_day,
            l.set_by("reviews_per_day").label(),
            data.across.new_per_day,
            data.across.reviews_per_day,
            data.done_today.0,
            data.done_today.1
        ));
        for limit in &l.review_limits {
            out.push_str(&format!(
                "- review {}: {} new, {} reviews a day ({})\n",
                limit.review,
                limit.new_per_day.map_or("-".into(), |n| n.to_string()),
                limit.reviews_per_day.map_or("-".into(), |n| n.to_string()),
                l.set_by("review_limits").label()
            ));
        }
        for rule in &l.stages {
            out.push_str(&format!(
                "- stage: {} ({})\n",
                learn::settings::Change::Stage { review: rule.review.clone(), rule: Some((rule.after.clone(), rule.stability)) }.describe(),
                l.set_by("stages").label()
            ));
        }
        out.push_str(&format!(
            "Bars: passed at a low end of {}, mastered at {} and held a week (FSRS stability {} days)\n",
            learn::measure::PASS_BAR,
            l.mastery_threshold,
            learn::library::HELD_STABILITY
        ));

        // The grade.
        let grade = data.grade(&scheduler, at);
        out.push_str(&format!(
            "\nGrade: {} of {}{}{}\n",
            percent(grade.total),
            percent(grade.threshold),
            if grade.finished { " · finished" } else { " · not finished" },
            grade.holding_back.map(|p| format!(" · held back most by {}", p.label().to_lowercase())).unwrap_or_default()
        ));
        for p in &grade.parts {
            let score = p.score.map(percent).unwrap_or_else(|| "empty, drops out".into());
            out.push_str(&format!(
                "- {} {score} · weight {} (share {}) · {}{}\n",
                p.part.label().to_lowercase(),
                p.weight,
                percent(p.share),
                plural(p.count, "item", "items"),
                if p.required { " · required" } else { "" }
            ));
        }
        if !grade.unpassed.is_empty() {
            out.push_str(&format!(
                "- required assignments not passed yet: {}\n",
                grade.unpassed.iter().map(|&a| link(&data.assignments[a].title)).collect::<Vec<_>>().join(", ")
            ));
        }
        let next = data.next_step(&scheduler, at).map(|s| data.step_label(&s)).unwrap_or_else(|| "nothing to do now".into());
        out.push_str(&format!("Next step: {next}\n"));

        // Skills, memories.
        let order = data.order();
        let skills: Vec<usize> = order.iter().copied().filter(|&i| data.atoms[i].kind == Kind::Skill).collect();
        // A long course lists the skills in play and the next ones, not all
        // (a 400-skill course listed in full is 150 KB); `skill_offset` and
        // `skill_limit` page through the rest, in the lesson's order.
        let (offset, limit) = (
            args.get("skill_offset").and_then(Value::as_u64).map(|n| n.max(1) as usize - 1),
            args.get("skill_limit").and_then(Value::as_u64).map(|n| n as usize),
        );
        let shown: Vec<usize> = if offset.is_some() || limit.is_some() {
            skills.iter().copied().skip(offset.unwrap_or(0)).take(limit.unwrap_or(SKILL_WINDOW)).collect()
        } else if skills.len() <= SKILL_WINDOW {
            skills.clone()
        } else {
            let in_play = |ai: usize| {
                data.content_of(ai).iter().any(|(_, _, studied)| *studied)
                    || data.open_test_of(ai).is_some()
                    || !atom_state(data, &scheduler, ai).starts_with("no evidence yet")
            };
            let mut next = 0;
            skills
                .iter()
                .copied()
                .filter(|&ai| {
                    in_play(ai) || {
                        let take = next < SKILL_NEXT;
                        next += 1;
                        take
                    }
                })
                .collect()
        };
        if shown.len() == skills.len() {
            out.push_str(&format!("\nSkills ({}), in the lesson's order:\n", skills.len()));
        } else {
            out.push_str(&format!(
                "\nSkills ({}), in the lesson's order: {} shown ({}), {} not; `skill_offset` (from 1) and `skill_limit` list others:\n",
                skills.len(),
                shown.len(),
                if offset.is_some() || limit.is_some() { "the page asked for" } else { "those begun, then the next ones" },
                skills.len() - shown.len()
            ));
        }
        for &ai in &shown {
            let a = &data.atoms[ai];
            let mut line = format!("- [[{}]]", a.title);
            if let Some(b) = a.bloom {
                line.push_str(&format!(" · {}", b.id()));
            }
            if let Some(k) = a.knowledge {
                line.push_str(&format!(" · {}", k.id()));
            }
            if !a.requires.is_empty() {
                line.push_str(&format!(" · requires {}", a.requires.join(", ")));
            }
            line.push_str(&format!(" · {}", atom_state(data, &scheduler, ai)));
            let content = data.content_of(ai);
            if !content.is_empty() {
                let studied = content.iter().filter(|(_, _, s)| *s).count();
                // Numbered, with minutes and the practice after each (`after` takes the number).
                let practices = data.practices_of(ai);
                let items: Vec<String> = content
                    .iter()
                    .enumerate()
                    .map(|(i, (c, _, _))| {
                        let minutes = c.minutes.map(|m| format!(", {m} min")).unwrap_or_default();
                        let practice = practices
                            .iter()
                            .find(|(ci, _)| *ci == i)
                            .map(|&(_, t)| format!(", then practice [[{}]]", data.tests[t].title))
                            .unwrap_or_default();
                        format!("{} {}{minutes}{practice}", i + 1, c.label())
                    })
                    .collect();
                line.push_str(&format!(" · content {} ({studied} studied)", items.join("; ")));
                // Where a practice could follow (10 minutes of study since the previous one).
                let practiced: Vec<usize> = practices.iter().map(|(c, _)| *c).collect();
                let mut open: Vec<usize> = Vec::new();
                for i in 0..a.content.len() {
                    let before: Vec<usize> = practiced.iter().chain(open.iter()).copied().collect();
                    if !practiced.contains(&i) && learn::practice::study_before(a, i, &before) >= learn::practice::MIN_STUDY_MINUTES {
                        open.push(i);
                    }
                }
                if !open.is_empty() {
                    line.push_str(&format!(
                        " · a practice could follow item{} {}",
                        if open.len() == 1 { "" } else { "s" },
                        open.iter().map(|i| (i + 1).to_string()).collect::<Vec<_>>().join(", ")
                    ));
                }
            } else {
                line.push_str(" · no content");
            }
            if !a.confusable.is_empty() {
                line.push_str(&format!(" · confusable {}", a.confusable.iter().map(|c| link(c)).collect::<Vec<_>>().join(", ")));
            }
            match data.open_test_of(ai) {
                Some(t) => line.push_str(&format!(" · open test [[{}]]", data.tests[t].title)),
                None => line.push_str(" · no open test"),
            }
            out.push_str(&line);
            out.push_str(&skill_detail(data, ai));
            if let Some(stalled) = no_progress(data, ai) {
                out.push_str(&format!("\n  {stalled}"));
            }
            out.push('\n');
        }
        out.push_str(&memory_summary(data, &scheduler, at));

        // Assignments and tests.
        out.push_str(&format!("\nAssignments ({}):\n", data.assignments.len()));
        for a in &data.assignments {
            out.push_str(&format!(
                "- [[{}]] · tests {} · {}\n",
                a.title,
                a.tests.iter().map(|t| link(t)).collect::<Vec<_>>().join(", "),
                assignment_state(data, a)
            ));
        }
        out.push_str(&format!("\nTests ({}):\n", data.tests.len()));
        for t in &data.tests {
            let state = match (t.status, t.score) {
                (test_atom::Status::Taken, Some(s)) => format!("taken, {}", percent(s)),
                (test_atom::Status::Taken, None) => "taken".into(),
                (test_atom::Status::Started, _) => format!(
                    "started, {} of {} answered",
                    t.questions.iter().filter(|q| q.is_supported() && q.is_answered()).count(),
                    t.questions.len()
                ),
                (test_atom::Status::Grading, _) => format!(
                    "finished, waiting for grades on questions {}",
                    t.waiting().iter().map(|i| (i + 1).to_string()).collect::<Vec<_>>().join(", ")
                ),
                (test_atom::Status::Pending, _) => "not taken".into(),
            };
            let kind = if t.recheck {
                format!("re-check ({})", t.targets.join("; "))
            } else if let Some(p) = &t.review_of {
                format!("practice review of [[{p}]]")
            } else if let Some(after) = &t.after {
                let schedule = if learn::practice::is_scheduled(t) {
                    t.memory.due.map(|d| format!(", missed, review due {}", d.format("%Y-%m-%d"))).unwrap_or_default()
                } else {
                    String::new()
                };
                format!("practice after \"{after}\"{schedule}")
            } else {
                t.kind.id().to_owned()
            };
            out.push_str(&format!("- [[{}]] {kind} · tests {} · {} questions · {state}\n", t.title, t.tests.join(", "), t.questions.len()));
        }

        // Pools.
        out.push_str(&format!("\nQuestion pools ({}):\n", data.pools.len()));
        for p in &data.pools {
            let count = |f: &dyn Fn(&pool::PoolQuestion) -> bool| p.questions.iter().filter(|q| f(q)).count();
            let ready_written =
                count(&|q| q.is_ready() && !q.practice && !matches!(q.question.kind, question::Kind::MultipleChoice { .. }));
            out.push_str(&format!(
                "- [[{}|{}]]: {} questions · {} ready for checks (verified, unused; {ready_written} written or code) · {} ready for practices (`for: practice`) · {} used · {} unverified · {} rejected\n",
                p.path.trim_end_matches(".md"),
                p.objective,
                p.questions.len(),
                p.ready(),
                p.ready_practice(),
                count(&|q| q.used.is_some()),
                count(&|q| !q.verified && !q.rejected),
                count(&|q| q.rejected)
            ));
        }

        // Today's queue.
        let library = Library { lessons: vec![data.clone()], ..Default::default() };
        let queue = library.queue(&scheduler, at, Some(0));
        out.push_str(&format!("\nToday's queue ({}):\n", queue.len()));
        for q in queue.iter().take(20) {
            let what = match q.item {
                learn::library::Item::Memory(i) => format!("recall [[{}]]", data.atoms[i].title),
                learn::library::Item::Skill(i) => format!("[[{}]] needs a new check", data.atoms[i].title),
                learn::library::Item::Test(i) => format!("take [[{}]]", data.tests[i].title),
                learn::library::Item::Assignment(i) => {
                    format!("work on [[{}]] ({})", data.assignments[i].title, data.assignments[i].status.label())
                }
                learn::library::Item::Study { skill, content } => {
                    format!("study for [[{}]]: {}", data.atoms[skill].title, data.atoms[skill].content[content].label())
                }
            };
            let minutes = if q.minutes > 0 { format!(", {} min", q.minutes) } else { String::new() };
            out.push_str(&format!("- {what}{}{minutes}\n", if q.new { " (new)" } else { "" }));
        }

        // Recent decisions.
        let decisions = std::fs::read_to_string(vault.join(decision::path(&l.folder)))
            .map(|t| decision::parse_in(&t, &crate::chat::Space::Learn.store_root()))
            .unwrap_or_default();
        out.push_str(&format!("\nRecent decisions ({} in all):\n", decisions.len()));
        for d in decisions.iter().take(5) {
            let state = if d.undone { " · undone" } else { "" };
            out.push_str(&format!(
                "- {} · {} · moves: {}{state}\n",
                d.when,
                d.title,
                if d.moves.is_empty() { "-".to_owned() } else { d.moves.join(", ") }
            ));
        }
        out.push_str(&pack_guides(vault, &l.folder));
        Ok(out)
    })
}

/// The guides of the packs a lesson's decks use (or its curriculum assigns
/// lists to), for the tutor's `lesson_status` and an agent's task; a pack
/// the app doesn't have is named as such. Empty for a lesson with none.
pub fn pack_guides(vault: &Path, folder: &str) -> String {
    let ids = learn::pack::ids_in_lesson(vault, folder);
    pack_guides_of(&ids)
}

pub fn pack_guides_of(ids: &[String]) -> String {
    if ids.is_empty() {
        return String::new();
    }
    let registry = learn::pack::registry();
    let mut out = String::from("\nPacks this lesson's decks use (follow each guide when writing or fixing their cards):\n\n");
    for id in ids.iter().filter(|id| registry.get(id).is_none()) {
        out.push_str(&format!(
            "- `pack: {id}`: not installed in this app; its review kinds show as flip cards, and it has no linker or lookup here.\n"
        ));
    }
    let guides = learn::pack::guides(&registry, ids);
    if !guides.is_empty() {
        out.push_str(&format!("{guides}\n"));
    }
    out
}

/// The lesson's memory for `lesson_status`: counts, never a list of every
/// card (docs/learn-language-courses.md, section 4): by state and review,
/// the weakest decks, leeches capped, and a strain on the limits if any.
fn memory_summary(data: &LessonData, scheduler: &Scheduler, at: chrono::DateTime<chrono::Utc>) -> String {
    let report = data.memory_report(scheduler, at, 5);
    let c = report.counts;
    let cards: std::collections::HashSet<(&str, &str)> =
        data.atoms.iter().filter_map(|a| a.card.as_ref()).map(|c| (c.deck.as_str(), c.id.as_str())).collect();
    let mut out = format!(
        "\nMemory: {} in {} ({} reviews), counts only (find a card with find_atoms):\n",
        plural(cards.len(), "card", "cards"),
        plural(data.decks.len(), "deck", "decks"),
        c.total()
    );
    let states = |c: &learn::cards::StateCounts| {
        format!(
            "{} new (not taught yet, or waiting for its skill or stage) · {} taught, not started · {} learning · {} due · {} mastered · {} suspended · {} leeches (more than {} lapses) · {} need a sense",
            c.new,
            c.taught_not_started,
            c.learning,
            c.due,
            c.mastered,
            c.suspended,
            c.leeches,
            learn::cards::LEECH_LAPSES,
            c.needs_sense
        )
    };
    out.push_str(&format!("- by state: {}\n", states(&c)));
    for (review, counts) in &report.by_review {
        out.push_str(&format!("- {review}: {}\n", states(counts)));
    }
    if !report.weakest.is_empty() {
        let weakest: Vec<String> = report
            .weakest
            .iter()
            .map(|(deck, recall, n)| {
                format!(
                    "{} recall {} over {}",
                    link(deck.rsplit('/').next().unwrap_or(deck).trim_end_matches(".md")),
                    percent(*recall),
                    plural(*n, "started review", "started reviews")
                )
            })
            .collect();
        out.push_str(&format!("- weakest decks: {}\n", weakest.join("; ")));
    }
    if !report.leeches.is_empty() {
        let leeches: Vec<String> =
            report.leeches.iter().map(|&(ai, lapses)| format!("[[{}]] {lapses} lapses", data.atoms[ai].title)).collect();
        out.push_str(&format!(
            "- leeches, to rework (reword, an example or a mnemonic, or split; write_deck): {}{}\n",
            leeches.join("; "),
            if c.leeches > leeches.len() { format!(" (and {} more)", c.leeches - leeches.len()) } else { String::new() }
        ));
    }
    if report.shared > 0 {
        out.push_str(&format!("- {} of other lessons, referenced by this one's decks\n", plural(report.shared, "card", "cards")));
    }
    // A strain on the limits: say so and propose a change; never change them unasked.
    let l = &data.lesson;
    let mut strain = Vec::new();
    if c.taught_not_started > 3 * l.new_per_day.max(1) as usize {
        strain.push(format!("{} cards taught and waiting, over three days of new_per_day ({})", c.taught_not_started, l.new_per_day));
    }
    if c.due > l.reviews_per_day as usize {
        strain.push(format!("{} reviews due, over reviews_per_day ({})", c.due, l.reviews_per_day));
    }
    if !strain.is_empty() {
        out.push_str(&format!(
            "- strain: {}. Tell the learner and propose a change; change limits with set_limits only if they agree.\n",
            strain.join("; ")
        ));
    }
    // Memories in notes of their own (from before decks): few, so each is listed.
    let notes: Vec<usize> =
        data.order().into_iter().filter(|&i| data.atoms[i].kind == Kind::Memory && data.atoms[i].card.is_none()).collect();
    if !notes.is_empty() {
        out.push_str(&format!("Memories in notes of their own ({}):\n", notes.len()));
        for &ai in notes.iter().take(30) {
            let a = &data.atoms[ai];
            let requires = if a.requires.is_empty() { String::new() } else { format!(" · requires {}", a.requires.join(", ")) };
            out.push_str(&format!("- [[{}]]{requires} · {}\n", a.title, atom_state(data, scheduler, ai)));
        }
        if notes.len() > 30 {
            out.push_str(&format!("- and {} more\n", notes.len() - 30));
        }
    }
    out
}

// ---- set_limits ----

const LIMITS_DOC: &str = "docs/learn-language-courses.md, \"Limits are settings, the defaults a guide\"";

/// A count from a JSON value: a whole number, or null for the default.
fn limit_value(value: &Value, what: &str) -> Result<Option<u32>, String> {
    match value {
        Value::Null => Ok(None),
        Value::Number(n) => n
            .as_u64()
            .filter(|&n| n <= 10_000)
            .map(|n| Some(n as u32))
            .ok_or_else(|| format!("`{what}` is a whole number from 0 to 10000, or null for the default.")),
        _ => Err(format!("`{what}` is a whole number, or null for the default.")),
    }
}

/// The settings changes `set_limits` asks for, and the note they go in.
fn limit_changes(data: &LessonData, args: &Value) -> Result<(String, Vec<learn::settings::Change>, (u32, u32)), String> {
    use learn::settings::{After, Change};
    unknown_keys(
        args,
        &["scope", "new_per_day", "reviews_per_day", "review_limits", "stages", "autoplay_audio", "reason", "lesson"],
        "set_limits",
        LIMITS_DOC,
    )?;
    let scope = args.get("scope").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).unwrap_or("lesson");
    let mut changes = Vec::new();
    for key in ["new_per_day", "reviews_per_day"] {
        if let Some(v) = args.get(key) {
            let v = limit_value(v, key)?;
            changes.push(if key == "new_per_day" { Change::NewPerDay(v) } else { Change::ReviewsPerDay(v) });
        }
    }
    if let Some(items) = args.get("review_limits") {
        let items = items.as_array().ok_or("`review_limits` is a list of {review, new_per_day, reviews_per_day}.")?;
        for item in items {
            unknown_keys(item, &["review", "new_per_day", "reviews_per_day"], "A review limit", LIMITS_DOC)?;
            let review = item
                .get("review")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("Each review limit names its `review` (its name or kind: recognition, stroke).")?;
            let new = item.get("new_per_day").map(|v| limit_value(v, "new_per_day")).transpose()?.flatten();
            let reviews = item.get("reviews_per_day").map(|v| limit_value(v, "reviews_per_day")).transpose()?.flatten();
            changes.push(Change::ReviewLimit { review: review.to_owned(), new_per_day: new, reviews_per_day: reviews });
        }
    }
    if let Some(items) = args.get("stages") {
        let items = items.as_array().ok_or("`stages` is a list of {review, after, stability}.")?;
        for item in items {
            unknown_keys(item, &["review", "after", "stability"], "A stage", LIMITS_DOC)?;
            let review = item
                .get("review")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("Each stage names its `review` (production, pitch, stroke, or sense for new senses).")?;
            let rule = match item.get("after") {
                Some(Value::Null) => None,
                Some(Value::String(after)) => {
                    let stability = match item.get("stability") {
                        Some(v) => {
                            v.as_f64().filter(|s| s.is_finite() && *s >= 0. && *s <= 365.).ok_or("`stability` is days, 0 to 365.")? as f32
                        }
                        None => learn::settings::STAGE_STABILITY,
                    };
                    Some((After::parse(after), stability))
                }
                _ => {
                    return Err(format!(
                        "Stage {review}: `after` is \"start\", another review of the card (\"recognition\"), a place (\"[[Book.pdf#page=80]]\"), or null for the default."
                    ));
                }
            };
            changes.push(Change::Stage { review: review.to_owned(), rule });
        }
    }
    match args.get("autoplay_audio") {
        None => {}
        Some(Value::Null) => changes.push(Change::AutoplayAudio(None)),
        Some(Value::Bool(on)) => changes.push(Change::AutoplayAudio(Some(*on))),
        Some(_) => return Err("`autoplay_audio` is true, false, or null for the default (on).".into()),
    }
    if changes.is_empty() {
        return Err("Give a setting to change: new_per_day, reviews_per_day, review_limits, stages or autoplay_audio.".into());
    }
    let autoplay = changes.iter().any(|c| matches!(c, Change::AutoplayAudio(_)));
    let all = matches!(scope.to_lowercase().as_str(), "all" | "all lessons" | "across lessons");
    if autoplay && !all {
        return Err("`autoplay_audio` is Learn's, across every lesson: give it with scope all lessons.".into());
    }
    match scope.to_lowercase().as_str() {
        "lesson" => Ok((data.lesson.path.clone(), changes, data.lesson.default_limits())),
        "all" | "all lessons" | "across lessons" => {
            if changes.iter().any(|c| !matches!(c, Change::NewPerDay(_) | Change::ReviewsPerDay(_) | Change::AutoplayAudio(_))) {
                return Err("Across lessons, only new_per_day, reviews_per_day and autoplay_audio are set; review_limits and stages belong to a lesson or a deck.".into());
            }
            Ok((learn::settings::path(), changes, (learn::settings::DEFAULT_NEW, learn::settings::DEFAULT_REVIEWS)))
        }
        _ => {
            let name = link_name(scope);
            let deck = data
                .decks
                .iter()
                .find(|d| same_name(&d.title, &name))
                .ok_or_else(|| format!("`scope` is lesson, all lessons, or a deck of this lesson by name; {name} isn't one."))?;
            if changes.iter().any(|c| matches!(c, Change::NewPerDay(_) | Change::ReviewsPerDay(_))) {
                return Err("A deck has review_limits and stages; new_per_day and reviews_per_day are the lesson's (scope lesson) or across lessons (scope all lessons).".into());
            }
            Ok((deck.path.clone(), changes, (0, 0)))
        }
    }
}

fn set_limits(call: Call, cx: &mut App) -> Task<ToolResult> {
    let args = call.args.value().clone();
    with_lesson(&call, cx, move |vault, data, t| {
        if !t.is_tutor {
            return Err("Only the tutor changes the learner's limits, and only when the learner asks.".into());
        }
        let reason = args
            .get("reason")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .ok_or("Give a one-line `reason` (what the learner asked for): it goes in the lesson's log.")?;
        if reason.contains('\n') {
            return Err("`reason` is one line.".into());
        }
        let (path, changes, defaults) = limit_changes(data, &args)?;
        let current = match std::fs::read_to_string(vault.join(&path)) {
            Ok(text) => text,
            Err(_) if path == learn::settings::path() => learn::settings::new_note(),
            Err(e) => return Err(format!("Couldn't read {path}: {e}")),
        };
        let text = learn::settings::apply(&current, &changes, learn::settings::SetBy::Tutor, defaults)?;
        let said: Vec<String> = changes.iter().map(learn::settings::Change::describe).collect();
        let local = chrono::Local::now().naive_local();
        let mut data = data.clone();
        let line = learn::log::settings_line(
            local,
            &format!("{} ({})", said.join("; "), path.rsplit('/').next().unwrap_or(&path).trim_end_matches(".md")),
            learn::settings::SetBy::Tutor.label(),
            reason,
        );
        let existing = std::fs::read_to_string(vault.join(data.log_path())).ok();
        data.log = existing;
        data.append_log(local, &line);
        write(vault, vec![(path.clone(), text), (data.log_path(), data.log.clone().unwrap_or_default())])?;
        Ok(format!(
            "Set {} in [[{}]]; the reason is in the lesson's log. The learner sees each as set by the tutor.",
            said.join("; "),
            path.trim_end_matches(".md")
        ))
    })
}

// ---- set_stage ----

fn set_stage(call: Call, cx: &mut App) -> Task<ToolResult> {
    let stage = match call.args.required("stage").map(|s| Stage::parse(&s).ok_or(s)) {
        Ok(Ok(stage)) => stage,
        Ok(Err(s)) => return ready(Err(format!("`stage` is one of {}, not {s}.", Stage::ALL.map(Stage::id).join(", ")))),
        Err(e) => return ready(Err(e)),
    };
    let summary = call.args.text("summary").unwrap_or_default();
    with_lesson(&call, cx, move |vault, data, t| {
        if !t.is_tutor {
            return Err("Only the lesson's tutor sets its stage.".into());
        }
        super::list_tools::check_stage(vault, data, stage)?;
        let path = data.lesson.path.clone();
        let mut changes = vec![("stage", PropertyValue::Text(stage.id().into())), ("stage_summary", PropertyValue::Text(summary.clone()))];
        // When it reached this stage (kept when the tutor only updates the summary).
        if data.lesson.stage != stage {
            changes.push(("stage_since", props::time_value(chrono::Utc::now())));
        }
        let text = props::set(&read(vault, &path)?, &changes)?;
        write(vault, vec![(path, text)])?;
        Ok(format!("The lesson is at {} ({}).", stage.label(), stage.description()))
    })
}

// ---- start_agent ----

fn start_agent(call: Call, cx: &mut App) -> Task<ToolResult> {
    let t = target(&call, cx);
    if call.chat.is_none() || !t.is_tutor {
        return ready(Err(
            "Only the lesson's tutor starts agents. Do the work yourself, and say in your report what else is needed.".into()
        ));
    }
    let role = match call.args.required("role") {
        Ok(r) => r,
        Err(e) => return ready(Err(e)),
    };
    let Some(spec) = pipeline::role(&role).filter(|r| r.id != pipeline::TUTOR) else {
        let roles: Vec<&str> = pipeline::ROLES.iter().filter(|r| r.id != pipeline::TUTOR).map(|r| r.id).collect();
        return ready(Err(format!("`role` is one of {}, not {role}.", roles.join(", "))));
    };
    let task = match call.args.required("task") {
        Ok(t) => t,
        Err(e) => return ready(Err(e)),
    };
    let hub = match crate::chat::chat_tools::hub(&call, cx) {
        Ok(hub) => hub,
        Err(e) => return ready(Err(e)),
    };
    let tutor = call.chat.clone().unwrap_or_default();
    // The lesson's one model: the tutor's own settings, its permissions included.
    let Some(settings) = hub.read(cx).service.engine().thread(&tutor).map(|s| s.record.meta.settings.clone()) else {
        return ready(Err("The tutor's chat isn't loaded.".into()));
    };
    let lesson = crate::learn::agents::lesson_of_tutor(&call.vault, &tutor).unwrap_or_default();
    let folder = lesson.rsplit_once('/').map(|(f, _)| f).unwrap_or("");
    let mut prompt = format!(
        "You are the lesson's {} (role `{}`).\nLesson: [[{}]] (folder `{folder}`)\n\n{task}",
        spec.name,
        spec.id,
        lesson.trim_end_matches(".md")
    );
    // The guide of a pack the task names, or, for the deck builder, the lesson's decks use.
    let mut packs = learn::pack::ids_named(&task);
    if spec.id == "deck-builder" {
        for id in learn::pack::ids_in_lesson(&call.vault, folder) {
            if !packs.contains(&id) {
                packs.push(id);
            }
        }
    }
    prompt.push_str(&pack_guides_of(&packs));
    let mut call = call;
    // `title` names the agent's chat; the call is in the background (its end wakes the tutor).
    if call.args.text("title").is_none() {
        let mut value = call.args.value();
        value["title"] = json!(format!("{}: {}", spec.name, task.lines().next().unwrap_or("").chars().take(50).collect::<String>()));
        call.args = crate::agent_tools::Args::from_value(&value);
    }
    crate::chat::chat_tools::launch(call, hub, prompt, settings, Some(spec.id.to_owned()), cx)
}

// ---- write_atoms ----

const CONTENT_KEYS: [&str; 7] = ["kind", "source", "range", "minutes", "how", "before", "purpose"];
const CONTENT_DOC: &str = "docs/learn-course-design.md, section 1, \"A skill's content\"";

/// A `content` list, checked: each item's kind, source and fields.
fn content_items(title: &str, value: &Value) -> Result<Vec<Content>, String> {
    let items =
        value.as_array().ok_or_else(|| format!("{title}: `content` is a list of items, each with `kind` and `source` ({CONTENT_DOC})."))?;
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let what = format!("{title}: content item {}", i + 1);
        unknown_keys(item, &CONTENT_KEYS, &what, CONTENT_DOC)?;
        let field = |k: &str| {
            item.get(k)
                .and_then(|v| v.as_str().map(str::to_owned).or_else(|| v.as_f64().map(|n| n.to_string())))
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        };
        let kind_text =
            field("kind").ok_or_else(|| format!("{what} needs its `kind`: {}.", ContentKind::ALL.map(ContentKind::id).join(", ")))?;
        let kind = ContentKind::parse(&kind_text).ok_or_else(|| {
            format!("{what}: `kind` is one of {}, not {kind_text} ({CONTENT_DOC}).", ContentKind::ALL.map(ContentKind::id).join(", "))
        })?;
        let source = field("source").ok_or_else(|| format!("{what} needs its `source`: a web address (a video with its start time) or a vault [[link]] (a PDF, a transcript, an explainer)."))?;
        let minutes = match item.get("minutes") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_f64()
                    .filter(|m| m.is_finite() && *m >= 0.)
                    .ok_or_else(|| format!("{what}: `minutes` is a number of minutes."))?
                    .round() as u32,
            ),
        };
        let purpose = match field("purpose") {
            None => None,
            Some(_) if kind != ContentKind::Explainer => return Err(format!("{what}: only an explainer has a `purpose`.")),
            Some(p) => Some(
                Purpose::parse(&p)
                    .ok_or_else(|| format!("{what}: `purpose` is one of {}, not {p}.", Purpose::ALL.map(Purpose::id).join(", ")))?,
            ),
        };
        out.push(Content { kind, source, range: field("range"), minutes, how: field("how"), before: field("before"), purpose });
    }
    Ok(out)
}

/// The notes `write_atoms` would write for `atoms` and `sequence` (as
/// texts from the notes on disk), and what it did, in words.
fn atom_files(
    vault: &Path,
    library: &Library,
    data: &LessonData,
    atoms: &[Value],
    sequence: Option<Vec<String>>,
) -> Result<(Vec<(String, String)>, Vec<String>, Vec<String>), String> {
    const ATOM_KEYS: [&str; 13] = [
        "kind",
        "title",
        "bloom",
        "description",
        "question",
        "answer",
        "requires",
        "explainer",
        "content",
        "knowledge",
        "confusable",
        "same_as",
        "framing",
    ];
    let lesson = &data.lesson;
    let mut files: Vec<(String, String)> = Vec::new();
    let mut done = Vec::new();
    let mut notes = Vec::new();
    let mut names: Vec<String> = data.atoms.iter().map(|a| a.title.clone()).collect();
    let mut created = Vec::new();
    for spec in atoms {
        unknown_keys(spec, &ATOM_KEYS, "An atom", "docs/learn-pipeline.md, \"Tools\"; docs/learn-course-design.md, section 1")?;
        let field = |k: &str| spec.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        let title = field("title").ok_or("Each atom needs a `title`.")?;
        if props::file_title(&title) != title {
            let long = title.chars().count() > 80;
            return Err(format!(
                "{title}: a title is one line of at most 80 characters{}, without / \\ : * ? \" < > | # ^ [ ].",
                if long { format!(" (this one has {})", title.chars().count()) } else { String::new() }
            ));
        }
        if !names.iter().any(|n| same_name(n, &title)) {
            names.push(title.clone());
            created.push(title.clone());
        }
    }
    // Every atom's kind, after this call: a memory must require a skill.
    let kind_of = |name: &str| -> Option<Kind> {
        let spec = atoms.iter().find(|a| a.get("title").and_then(Value::as_str).is_some_and(|t| same_name(t.trim(), name)));
        match spec.and_then(|a| a.get("kind")).and_then(Value::as_str) {
            Some("skill") => Some(Kind::Skill),
            Some("memory") => Some(Kind::Memory),
            _ => data.atom_named(name).map(|i| data.atoms[i].kind),
        }
    };
    for spec in atoms {
        let field = |k: &str| spec.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        let title = field("title").unwrap_or_default();
        let bloom = match field("bloom") {
            Some(b) => Some(
                Bloom::parse(&b)
                    .ok_or_else(|| format!("{title}: `bloom` is remember, understand, apply, analyze, evaluate or create, not {b}."))?,
            ),
            None => None,
        };
        let requires: Option<Vec<String>> =
            spec.get("requires").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(link_name).collect());
        if let Some(unknown) = requires.iter().flatten().find(|r| !names.iter().any(|n| same_name(n, r))) {
            return Err(format!(
                "{title} requires {unknown}, which isn't an atom of this lesson (create it in the same call, or check the name)."
            ));
        }
        // A memory belongs to a skill: it joins the reviews once that skill is begun.
        let existing_kind = data.atom_named(&title).map(|ai| data.atoms[ai].kind);
        let kind = existing_kind.or_else(|| match field("kind").as_deref() {
            Some("skill") => Some(Kind::Skill),
            Some("memory") => Some(Kind::Memory),
            _ => None,
        });
        let memory = kind == Some(Kind::Memory);
        let new = existing_kind.is_none();
        if memory && new {
            return Err(format!("{title}: memories are cards in decks now: write it with write_deck ({DECK_DOC})."));
        }
        if let Some(card) = data.atom_named(&title).and_then(|ai| data.atoms[ai].card.as_ref()) {
            return Err(format!(
                "{title} is a card in [[{}]]: change it with write_deck.",
                card.deck.rsplit('/').next().unwrap_or(&card.deck).trim_end_matches(".md")
            ));
        }
        if memory && (new || requires.is_some()) && !requires.iter().flatten().any(|r| kind_of(r) == Some(Kind::Skill)) {
            return Err(format!(
                "{title}: a memory needs its skill in `requires` (a skill atom of this lesson, or one created in the same call): it joins the reviews once that skill's explainer is opened or the skill is passed."
            ));
        }
        // A skill's content, kind of knowledge, confusable and same-as skills.
        let content = match spec.get("content") {
            Some(v) if !v.is_null() => Some(content_items(&title, v)?),
            _ => None,
        };
        let knowledge = match field("knowledge") {
            Some(k) => Some(Knowledge::parse(&k).ok_or_else(|| format!("{title}: `knowledge` is concept or procedure, not {k} (docs/learn-course-design.md, \"The first contact with a skill\")."))?),
            None => None,
        };
        let confusable: Option<Vec<String>> = spec.get("confusable").map(|v| strings(Some(v)).iter().map(|s| link_name(s)).collect());
        let same_as: Option<Vec<String>> = spec.get("same_as").map(|v| strings(Some(v)).iter().map(|s| link_name(s)).collect());
        // The study step's opening: why the skill matters now and what to look for.
        let framing = field("framing").map(|f| f.trim().to_owned());
        let skill_only = content.is_some() || knowledge.is_some() || confusable.is_some() || same_as.is_some() || framing.is_some();
        if memory && skill_only {
            return Err(format!(
                "{title}: `content`, `knowledge`, `confusable`, `same_as` and `framing` belong to skills; a memory is a question and answer."
            ));
        }
        for c in confusable.iter().flatten() {
            if same_name(c, &title) {
                return Err(format!("{title} can't be confusable with itself."));
            }
            if kind_of(c) != Some(Kind::Skill) {
                return Err(format!(
                    "{title}: `confusable` names {c}, which isn't a skill of this lesson (create it in the same call, or check the name). Confusable skills are mixed back to back in re-checks."
                ));
            }
        }
        for s in same_as.iter().flatten() {
            let elsewhere = library
                .lessons
                .iter()
                .filter(|l| l.lesson.path != lesson.path)
                .any(|l| l.atoms.iter().any(|a| a.kind == Kind::Skill && same_name(&a.title, s)));
            if !elsewhere {
                return Err(format!(
                    "{title}: `same_as` names {s}, which isn't a skill in another lesson; find it with find_atoms (evidence on either then counts for both)."
                ));
            }
        }
        if knowledge == Some(Knowledge::Concept) && content.as_ref().is_some_and(|c| !c.is_empty() && c[0].before.is_none()) {
            notes.push(format!("{title} is a concept but its first content item has no `before`: a concept starts with the learner's attempt (a prediction or a short problem)."));
        }
        let text = AtomText {
            description: field("description").unwrap_or_default(),
            question: field("question").unwrap_or_default(),
            answer: field("answer").unwrap_or_default(),
        };
        let explainer = field("explainer").map(|e| link(&link_name(&e)));
        // Properties beyond the basic ones: set on an existing note or a new one.
        let extra = |mut content_text: String| -> Result<String, String> {
            let mut changes: Vec<(&str, PropertyValue)> = Vec::new();
            if let Some(k) = knowledge {
                changes.push(("knowledge", PropertyValue::Text(k.id().into())));
            }
            if let Some(f) = &framing {
                changes.push(("framing", if f.is_empty() { PropertyValue::Null } else { PropertyValue::Text(f.clone()) }));
            }
            if let Some(c) = &confusable {
                changes.push(("confusable", PropertyValue::List(c.iter().map(|n| link(n)).collect())));
            }
            if let Some(s) = &same_as {
                changes.push(("same_as", PropertyValue::List(s.iter().map(|n| link(n)).collect())));
            }
            if !changes.is_empty() {
                content_text = props::set(&content_text, &changes)?;
            }
            if let Some(items) = &content {
                content_text = props::set_raw(&content_text, "content", &atom::content_yaml(items))?;
            }
            Ok(content_text)
        };
        match data.atom_named(&title) {
            Some(ai) => {
                let existing = &data.atoms[ai];
                let mut note = read(vault, &existing.path)?;
                let mut changes: Vec<(&str, PropertyValue)> = Vec::new();
                if let Some(b) = bloom {
                    changes.push(("bloom", PropertyValue::Text(b.id().into())));
                }
                if let Some(r) = &requires {
                    changes.push(("requires", PropertyValue::List(r.iter().map(|n| link(n)).collect())));
                }
                if let Some(e) = &explainer {
                    changes.push(("explainer", PropertyValue::Text(e.clone())));
                }
                if !changes.is_empty() {
                    note = props::set(&note, &changes)?;
                }
                note = extra(note)?;
                if text != AtomText::default() {
                    let merged = AtomText {
                        description: if text.description.is_empty() { existing.description.clone() } else { text.description.clone() },
                        question: if text.question.is_empty() { existing.question.clone() } else { text.question.clone() },
                        answer: if text.answer.is_empty() { existing.answer.clone() } else { text.answer.clone() },
                    };
                    note = atom::with_body(&note, &atom::body_of(existing.kind, &existing.title, &merged));
                }
                files.push((existing.path.clone(), note));
                done.push(format!("updated [[{title}]]"));
            }
            None => {
                let kind = match kind {
                    Some(k) => k,
                    None => {
                        return Err(format!(
                            "{title}: a new atom's `kind` is skill or memory, not {}.",
                            field("kind").unwrap_or_else(|| "missing".into())
                        ));
                    }
                };
                if kind == Kind::Skill && bloom.is_none() {
                    return Err(format!("{title}: a skill needs its Bloom level (`bloom`)."));
                }
                if kind == Kind::Memory && (text.question.is_empty() || text.answer.is_empty()) {
                    return Err(format!("{title}: a memory needs its `question` and `answer`."));
                }
                let mut note = atom::new_note(kind, &title, &lesson.title, requires.as_deref().unwrap_or(&[]), bloom);
                note = atom::with_body(&note, &atom::body_of(kind, &title, &text));
                if let Some(e) = &explainer {
                    note = props::set(&note, &[("explainer", PropertyValue::Text(e.clone()))])?;
                }
                note = extra(note)?;
                let path = format!("{}/{title}.md", learn::atoms_folder(&lesson.folder, kind.folder()));
                files.push((path, note));
                done.push(format!("created [[{title}]]"));
            }
        }
    }
    // The sequence: as given, else the lesson's with the new atoms at its end.
    let order: Option<Vec<String>> = match sequence {
        Some(seq) => {
            if let Some(unknown) = seq.iter().find(|s| !names.iter().any(|n| same_name(n, s))) {
                return Err(format!("The sequence names {unknown}, which isn't an atom of this lesson."));
            }
            Some(seq.iter().map(|n| link(n)).collect())
        }
        None if !created.is_empty() => {
            let mut seq = lesson.sequence.clone();
            for c in &created {
                seq = learn::lesson::sequence_with(&seq, c).iter().map(|s| link_name(s)).collect();
            }
            Some(seq.iter().map(|n| link(n)).collect())
        }
        None => None,
    };
    if let Some(order) = order {
        let text = props::set(&read(vault, &lesson.path)?, &[("sequence", PropertyValue::List(order))])?;
        files.push((lesson.path.clone(), text));
        done.push("set the sequence".into());
    }
    Ok((files, done, notes))
}

fn write_atoms(call: Call, cx: &mut App) -> Task<ToolResult> {
    let atoms = call.args.get("atoms").and_then(Value::as_array).cloned().unwrap_or_default();
    let sequence: Option<Vec<String>> =
        call.args.get("sequence").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(link_name).collect());
    if atoms.is_empty() && sequence.is_none() {
        return ready(Err("Give `atoms` to create or update, or a `sequence`.".into()));
    }
    with_library(&call, cx, move |vault, library, data, _| {
        let (files, done, notes) = atom_files(vault, library, data, &atoms, sequence)?;
        write(vault, files)?;
        let mut out = format!("Done: {}.", done.join("; "));
        for n in notes {
            out.push_str(&format!("\nNote: {n}"));
        }
        Ok(out)
    })
}

// ---- write_deck ----

const DECK_DOC: &str = "docs/learn-language-courses.md, section 1";

/// The notes `write_deck` would write: the deck note (made, or changed),
/// and what it did, in words.
fn deck_files(vault: &Path, library: &Library, data: &LessonData, args: &Value) -> Result<(Vec<(String, String)>, Vec<String>), String> {
    unknown_keys(args, &["deck", "requires", "fields", "reviews", "cards", "taught_in", "pack", "lesson"], "write_deck", DECK_DOC)?;
    let name = args
        .get("deck")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("Name the `deck` (its note's title, \"Unit 3 vocabulary\").")?;
    let name = link_name(name);
    if props::file_title(&name) != name {
        return Err(format!("{name}: a deck's name can't contain / \\ : * ? \" < > | # ^ [ ]."));
    }
    let path = format!("{}/{name}.md", learn::atoms_folder(&data.lesson.folder, learn::deck::FOLDER));
    let existing = data.decks.iter().find(|d| d.path == path || same_name(&d.title, &name));
    let path = existing.map_or(path, |d| d.path.clone());
    let skills: Vec<&str> = data.atoms.iter().filter(|a| a.kind == Kind::Skill).map(|a| a.title.as_str()).collect();
    let is_skill = |n: &str| skills.iter().any(|s| same_name(s, n));
    let requires: Option<Vec<String>> = args.get("requires").map(|v| strings(Some(v)).iter().map(|r| link_name(r)).collect());
    for r in requires.iter().flatten() {
        if !is_skill(r) {
            return Err(format!(
                "The deck requires {r}, which isn't a skill of this lesson: a deck's cards wait for the skills it requires."
            ));
        }
    }
    let fields: Option<Vec<String>> = args.get("fields").map(|v| strings(Some(v)));
    // The deck's pack (given, else the deck's own): its review kinds are allowed.
    let pack_arg = args.get("pack").and_then(Value::as_str).map(str::trim).filter(|p| !p.is_empty()).map(str::to_owned);
    let pack_id = pack_arg.clone().or_else(|| existing.and_then(|d| d.pack.clone()));
    let registry = learn::pack::registry();
    let pack_kinds: Vec<String> = match &pack_id {
        Some(id) => match registry.get(id) {
            Some(p) => p.review_kinds(),
            None if pack_arg.is_some() => {
                let ids = registry.ids();
                return Err(format!(
                    "No pack {id} in the app{}.",
                    if ids.is_empty() {
                        " (it has none installed; write the deck without `pack`)".to_owned()
                    } else {
                        format!("; it has {}", ids.join(", "))
                    }
                ));
            }
            None => Vec::new(),
        },
        None => Vec::new(),
    };
    let reviews: Option<Vec<learn::deck::Review>> = match args.get("reviews") {
        Some(Value::Array(items)) => Some(
            items
                .iter()
                .map(|r| {
                    unknown_keys(r, &["name", "kind", "front", "back"], "A review", DECK_DOC)?;
                    let name = r.get("name").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).ok_or("Each review has a `name` (recognition, production, recall).")?;
                    let kind = learn::deck::ReviewKind::parse(r.get("kind").and_then(Value::as_str).unwrap_or(""));
                    if let learn::deck::ReviewKind::Other(k) = &kind
                        && !pack_kinds.iter().any(|p| p.eq_ignore_ascii_case(k))
                    {
                        return Err(format!("Review {name}: `kind` is flip, type or cloze{}, not {k} (a pack adds more, given with `pack`; docs/learn-language-courses.md, section 3).", if pack_kinds.is_empty() { String::new() } else { format!(", or the pack's {}", pack_kinds.join(", ")) }));
                    }
                    let side = |k: &str| match r.get(k) {
                        Some(Value::String(s)) => vec![s.trim().to_owned()],
                        v => strings(v),
                    };
                    let (front, back) = (side("front"), side("back"));
                    if front.is_empty() {
                        return Err(format!("Review {name}: `front` names the fields on its front."));
                    }
                    Ok(learn::deck::Review { name: name.to_owned(), kind, front, back })
                })
                .collect::<Result<_, String>>()?,
        ),
        Some(_) => return Err("`reviews` is a list of {name, kind, front, back}.".into()),
        None => None,
    };
    let cards = args.get("cards").and_then(Value::as_array).cloned().unwrap_or_default();
    if existing.is_none() && cards.is_empty() && reviews.is_none() {
        return Err(format!("{name} is a new deck: give its `cards` (and its `reviews`, or it has one, recall: question then answer)."));
    }
    // The note: the existing one with its properties changed, or a new one.
    let mut text = match existing {
        Some(d) => read(vault, &d.path)?,
        None => learn::deck::new_note(
            &data.lesson.title,
            requires.as_deref().unwrap_or(&[]),
            fields.as_deref().unwrap_or(&[]),
            reviews.as_deref().unwrap_or(&[]),
        ),
    };
    if let Some(id) = &pack_arg {
        text = props::set(&text, &[("pack", PropertyValue::Text(id.to_lowercase()))])?;
    }
    // Where its cards are taught (docs/learn-language-courses.md, section 2).
    match args.get("taught_in") {
        Some(Value::String(place)) if !place.trim().is_empty() => {
            learn::taught::Place::parse(place).ok_or_else(|| {
                format!("`taught_in` is a place: [[Book.pdf#page=74]], [[Explainer.html#section]], a video address with &t=; not {place}.")
            })?;
            text = props::set(&text, &[("taught_in", PropertyValue::Text(place.trim().to_owned()))])?;
        }
        Some(Value::Null) | Some(Value::String(_)) => text = props::set(&text, &[("taught_in", PropertyValue::Null)])?,
        Some(_) => return Err("`taught_in` is a place, as text.".into()),
        None => {}
    }
    if existing.is_some() {
        let mut changes: Vec<(&str, PropertyValue)> = Vec::new();
        if let Some(r) = &requires {
            changes.push(("requires", PropertyValue::List(r.iter().map(|n| link(n)).collect())));
        }
        if let Some(f) = &fields {
            changes.push(("fields", PropertyValue::List(f.clone())));
        }
        if !changes.is_empty() {
            text = props::set(&text, &changes)?;
        }
        if let Some(reviews) = &reviews {
            // `front` and `back` as flow lists, as a new deck has them (not quoted strings).
            text = props::set_raw(&text, "reviews", &learn::deck::reviews_yaml(reviews))?;
        }
    }
    let deck = learn::deck::Deck::parse(&path, &text).ok_or("The deck note couldn't be read back.")?;
    let deck_requires = deck.requires.clone();
    let deck_taught = deck.taught_in.is_some();
    let mut taken: Vec<String> = deck.cards.iter().map(|c| c.id.clone()).collect();
    let (mut added, mut updated, mut referenced) = (0, 0, 0);
    // The cards this call wrote, whose clips are looked for at the end.
    let mut written: Vec<String> = Vec::new();
    // A card's deck anywhere in the vault, by its id.
    let elsewhere = |id: &str| -> Option<(String, String)> {
        library
            .lessons
            .iter()
            .flat_map(|l| l.decks.iter().map(move |d| (l, d)))
            .filter(|(_, d)| d.path != path)
            .find(|(_, d)| d.card(id).is_some())
            .map(|(l, d)| (d.title.clone(), l.lesson.title.clone()))
    };
    let senses_of = |heading: &str, value: &Value| -> Result<Vec<learn::deck::Sense>, String> {
        let items = value.as_array().ok_or_else(|| format!("{heading}: `senses` is a list of {{sense, gloss, example, taught_in}}."))?;
        items
            .iter()
            .map(|item| {
                unknown_keys(item, &["sense", "gloss", "example", "taught_in"], "A sense", DECK_DOC)?;
                let text = |k: &str| {
                    item.get(k)
                        .map(|v| match v {
                            Value::String(s) => s.trim().to_owned(),
                            Value::Null => String::new(),
                            other => other.to_string(),
                        })
                        .filter(|v| !v.is_empty())
                };
                let gloss = text("gloss").unwrap_or_default();
                let key = text("sense")
                    .or_else(|| (!gloss.is_empty()).then(|| learn::deck::slug(&gloss)))
                    .ok_or_else(|| format!("{heading}: each sense has its `sense` (the dictionary's number) or its `gloss`."))?;
                Ok(learn::deck::Sense { key, gloss, example: text("example"), taught_in: text("taught_in"), lesson: None })
            })
            .collect()
    };
    for spec in &cards {
        unknown_keys(
            spec,
            &["id", "heading", "fields", "requires", "text", "taught_in", "senses", "needs_sense", "ref"],
            "A card",
            DECK_DOC,
        )?;
        let field = |k: &str| spec.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        // A reference to a card in another deck (section 5): it counts here too, and may add senses.
        if let Some(target) = field("ref") {
            let target = link_name(&target);
            if deck.card(&target).is_some() {
                return Err(format!("{target} is a card of this deck: update it by its `id`."));
            }
            if elsewhere(&target).is_none() {
                return Err(format!("No card has the id {target}: `ref` names a card of another deck by its `id` (find_atoms finds it)."));
            }
            let current = learn::deck::Deck::parse(&path, &text).ok_or("The deck note couldn't be read back.")?;
            let mut properties = current.references.iter().find(|r| r.id == target).map(|r| r.properties.clone()).unwrap_or_default();
            if let Some(place) = field("taught_in") {
                properties.retain(|(k, _)| k != "taught_in");
                properties.push(("taught_in".into(), note_model::frontmatter::json_string(&place)));
            }
            if let Some(v) = spec.get("senses") {
                properties.retain(|(k, _)| k != "senses");
                properties.push(("senses".into(), learn::deck::senses_value(&senses_of(&target, v)?)));
            }
            text = learn::deck::with_reference(&text, &target, &properties);
            referenced += 1;
            continue;
        }
        let id = field("id");
        let current = learn::deck::Deck::parse(&path, &text).ok_or("The deck note couldn't be read back.")?;
        let old = id
            .as_deref()
            .and_then(|i| current.card(i))
            .or_else(|| field("heading").and_then(|h| current.cards.iter().find(|c| same_name(&c.heading, &h))))
            .cloned();
        let heading = field("heading")
            .or_else(|| old.as_ref().map(|c| c.heading.clone()))
            .ok_or("Each card has a `heading` (the word, term or question it is named by).")?;
        if heading.contains('\n') || heading.starts_with("[[") {
            return Err(format!("{heading}: a card's heading is one line, not a link."));
        }
        // A heading names the card as atoms are named: none elsewhere in the lesson may share it.
        if let Some(other) = data.atoms.iter().find(|a| {
            same_name(&a.title, &heading) && a.card.as_ref().is_none_or(|c| c.deck != path || Some(&c.id) != old.as_ref().map(|o| &o.id))
        }) {
            return Err(format!(
                "{heading} is already {} in this lesson; give the card another heading (\"{heading} (noun)\"), or update that one.",
                if other.card.is_some() { "a card" } else { "an atom" }
            ));
        }
        // One card for one word across the vault: a new card whose id is another deck's is a reference.
        if old.is_none()
            && let Some((other, lesson)) = id.as_deref().and_then(elsewhere)
        {
            let id = id.unwrap_or_default();
            return Err(format!(
                "{id} is already a card in [[{other}]] ({lesson}): reference it with {{\"ref\": \"{id}\"}} (adding `senses` or `taught_in`), not a copy."
            ));
        }
        let mut card = old.clone().unwrap_or_else(|| learn::deck::Card {
            id: id.clone().unwrap_or_else(|| learn::deck::unique_id(&heading, &taken)),
            heading: heading.clone(),
            ..Default::default()
        });
        card.heading = heading.clone();
        if let Some(t) = spec.get("text").and_then(Value::as_str) {
            card.text = t.trim().to_owned();
        }
        if let Some(v) = spec.get("requires") {
            let r: Vec<String> = strings(Some(v)).iter().map(|r| link_name(r)).collect();
            if let Some(bad) = r.iter().find(|r| !is_skill(r)) {
                return Err(format!("{heading} requires {bad}, which isn't a skill of this lesson."));
            }
            card.set_property(
                "requires",
                (!r.is_empty()).then(|| {
                    format!("[{}]", r.iter().map(|n| note_model::frontmatter::json_string(&link(n))).collect::<Vec<_>>().join(", "))
                }),
            );
        }
        match spec.get("fields") {
            Some(Value::Object(map)) => {
                for (key, value) in map {
                    let key = key.trim();
                    let lower = key.to_lowercase();
                    if matches!(lower.as_str(), "id" | "requires") {
                        return Err(format!("{heading}: `{key}` is the card's own key, not a field."));
                    }
                    let value = match value {
                        Value::String(s) => s.trim().to_owned(),
                        Value::Null => String::new(),
                        other => other.to_string(),
                    };
                    // A field already set keeps its place (`Card::set_property`).
                    card.fields.retain(|(h, _)| h.to_lowercase() != lower);
                    if value.is_empty() {
                        card.set_property(&lower, None);
                        continue;
                    }
                    // A clip (learn::audio): one line, always a property, quoted as a link is.
                    if learn::audio::is_field(&lower) {
                        learn::audio::clip_of(&value).map_err(|e| format!("{heading}: {e}"))?;
                        card.set_property(&lower, Some(note_model::frontmatter::json_string(&value)));
                        continue;
                    }
                    // A short one-line value is a property; anything longer a `###` field.
                    let short = !value.contains('\n')
                        && value.chars().count() <= 80
                        && lower.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
                        && lower.chars().next().is_some_and(|c| c.is_ascii_lowercase());
                    if short {
                        card.set_property(&lower, Some(learn::deck::property_value(&value)));
                    } else {
                        card.set_property(&lower, None);
                        card.fields.push((capitalised(key), value));
                    }
                }
            }
            Some(_) => return Err(format!("{heading}: `fields` is an object of field names and their text.")),
            None => {}
        }
        if let Some(place) = spec.get("taught_in") {
            let place = place.as_str().map(str::trim).filter(|p| !p.is_empty());
            if let Some(place) = place {
                learn::taught::Place::parse(place).ok_or_else(|| {
                    format!(
                        "{heading}: `taught_in` is a place: [[Book.pdf#page=74]], [[Explainer.html#section]], a video address with &t=."
                    )
                })?;
            }
            card.set_property("taught_in", place.map(note_model::frontmatter::json_string));
        }
        if let Some(v) = spec.get("senses") {
            let senses = senses_of(&heading, v)?;
            card.set_property("senses", (!senses.is_empty()).then(|| learn::deck::senses_value(&senses)));
        }
        if let Some(v) = spec.get("needs_sense") {
            card.set_property("needs_sense", (v.as_bool() == Some(true)).then(|| "true".to_owned()));
        }
        let card_requires = card.properties.iter().any(|(k, _)| k == "requires");
        let card_taught = card.properties.iter().any(|(k, _)| k == "taught_in");
        if !card_requires && deck_requires.is_empty() && !card_taught && !deck_taught {
            return Err(format!(
                "{heading}: a card needs its skill (in its `requires` or the deck's), or where it is taught (`taught_in`, its own or the deck's): it joins the reviews once that skill is begun, or that place is reached."
            ));
        }
        if old.is_none() {
            taken.push(card.id.clone());
            added += 1;
        } else {
            updated += 1;
        }
        written.push(card.id.clone());
        text = learn::deck::with_card(&text, &card);
    }
    let mut done = vec![format!("{} [[{name}]]", if existing.is_some() { "updated" } else { "created" })];
    if added > 0 {
        done.push(format!("added {}", plural(added, "card", "cards")));
    }
    if updated > 0 {
        done.push(format!("updated {}", plural(updated, "card", "cards")));
    }
    if referenced > 0 {
        done.push(format!("referenced {} of other decks", plural(referenced, "card", "cards")));
    }
    // Clips named but not in the vault: written, and said, so the path can be fixed or the file added.
    if let Some(deck) = learn::deck::Deck::parse(&path, &text) {
        let cards: Vec<learn::deck::Card> = deck.cards.into_iter().filter(|c| written.contains(&c.id)).collect();
        let missing =
            learn::audio::missing(&path, &cards, |p| vault.join(p).is_file(), |name| super::card_audio::files_named(vault, &path, name));
        if !missing.is_empty() {
            let shown: Vec<&str> = missing.iter().take(10).map(String::as_str).collect();
            done.push(format!(
                "but {} of its audio not in the vault (written as given; fix the path or add the file): {}{}",
                plural(missing.len(), "clip", "clips"),
                shown.join("; "),
                if missing.len() > 10 { format!(" (and {} more)", missing.len() - 10) } else { String::new() }
            ));
        }
    }
    Ok((vec![(path, text)], done))
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

fn write_deck(call: Call, cx: &mut App) -> Task<ToolResult> {
    let args = call.args.value().clone();
    with_library(&call, cx, move |vault, library, data, _| {
        let (files, done) = deck_files(vault, library, data, &args)?;
        write(vault, files)?;
        Ok(format!("Done: {}.", done.join("; ")))
    })
}

// ---- find_atoms ----

fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 2).map(str::to_owned).collect()
}

fn find_atoms(call: Call, cx: &mut App) -> Task<ToolResult> {
    let query = match call.args.required("query") {
        Ok(q) => q,
        Err(e) => return ready(Err(e)),
    };
    let limit = call.args.int("limit", 1).ok().flatten().unwrap_or(10).min(50) as usize;
    let vault = call.vault.clone();
    crate::agent_tools::background(cx, move || {
        let library = Library::scan(&vault, today());
        let wanted = words(&query);
        let mut found: Vec<(f32, String)> = Vec::new();
        for data in &library.lessons {
            for a in &data.atoms {
                let title = words(&a.title);
                let body = words(&format!("{} {} {}", a.description, a.question, a.answer));
                let score: f32 = wanted
                    .iter()
                    .map(|w| {
                        if title.contains(w) {
                            2.
                        } else if body.contains(w) {
                            1.
                        } else {
                            0.
                        }
                    })
                    .sum::<f32>()
                    / wanted.len().max(1) as f32;
                if score > 0. {
                    let summary = if a.kind == Kind::Skill {
                        a.description.lines().next().unwrap_or("").to_owned()
                    } else {
                        a.question.lines().next().unwrap_or("").to_owned()
                    };
                    found.push((
                        score,
                        format!(
                            "- [[{}]] {} in [[{}|{}]] ({}): {}",
                            a.path.trim_end_matches(".md"),
                            a.kind.label().to_lowercase(),
                            data.lesson.path.trim_end_matches(".md"),
                            data.lesson.title,
                            a.bloom.map(|b| b.id()).unwrap_or("-"),
                            summary
                        ),
                    ));
                }
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        if found.is_empty() {
            return Ok(format!("No atoms match \"{query}\"."));
        }
        Ok(found.into_iter().take(limit).map(|(_, l)| l).collect::<Vec<_>>().join("\n"))
    })
}

// ---- add_pool_questions ----

fn add_pool_questions(call: Call, cx: &mut App) -> Task<ToolResult> {
    let (objective, questions) = match (call.args.required("objective"), call.args.required("questions")) {
        (Ok(o), Ok(q)) => (link_name(&o), q),
        (Err(e), _) | (_, Err(e)) => return ready(Err(e)),
    };
    with_lesson(&call, cx, move |vault, data, _| {
        let Some(ai) = data.atom_named(&objective) else {
            return Err(format!("{objective} isn't an atom of this lesson; pools belong to its objectives (skill atoms)."));
        };
        let title = data.atoms[ai].title.clone();
        // `uses:` names skills of this lesson.
        for q in question::sections(&questions) {
            if let Some(unknown) = q.question.uses.iter().find(|u| skill_index(data, u).is_err()) {
                return Err(format!("{}: `uses` names {unknown}, which isn't a skill atom of this lesson.", q.question.heading));
            }
        }
        let existing = data.pools.iter().find(|p| same_name(&p.objective, &title));
        let path = existing.map(|p| p.path.clone()).unwrap_or_else(|| pool::path(&data.lesson.folder, &title));
        let content = match existing {
            Some(_) => read(vault, &path)?,
            None => pool::new_note(&data.lesson.title, &title),
        };
        let (text, ids) = pool::add(&content, &questions, &title)?;
        write(vault, vec![(path.clone(), text)])?;
        Ok(format!(
            "Added {} to [[{}]]: {}. They need verifying before any test uses them.",
            if ids.len() == 1 { "1 question".to_owned() } else { format!("{} questions", ids.len()) },
            path.trim_end_matches(".md"),
            ids.join(", ")
        ))
    })
}

// ---- write_test ----

const TEST_DOC: &str = "docs/learn-questions.md; docs/learn-course-design.md, sections 3–5";

/// A practice's rules, as `write_test` states them (`learn::practice`).
const PRACTICE_RULES: &str = "A practice (docs/learn-course-design.md, \"Practice inside study\") is on one skill, right after one of its content items, at least 10 minutes of study since the skill's previous practice (or its first item); it takes at most 10 minutes; its questions are pool questions marked `for: practice` (the source's own exercises first), every code question with a check; one practice per content item.";

fn write_test(call: Call, cx: &mut App) -> Task<ToolResult> {
    let kind = match call.args.text("kind").as_deref() {
        Some("diagnostic") => TestKind::Diagnostic,
        Some("placement") => TestKind::Placement,
        Some("practice") => TestKind::Practice,
        Some("quiz") | None => TestKind::Quiz,
        Some(other) => {
            return ready(Err(format!(
                "`kind` is quiz, placement, diagnostic or practice, not {other} (a re-check is a quiz with `recheck: true`; {TEST_DOC})."
            )));
        }
    };
    // A practice's content item: its number in the skill's `content` (from
    // 1), or its key or source as `content:` writes it.
    let after = call
        .args
        .get("after")
        .and_then(|v| v.as_u64().map(|n| n.to_string()).or_else(|| v.as_str().map(|s| s.trim().to_owned())))
        .filter(|a| !a.is_empty());
    if kind == TestKind::Practice && after.is_none() {
        return ready(Err(format!(
            "A practice needs `after`: the content item it follows, as its number in the skill's content (from 1) or its source (with its range after \" · \" when two items share a source). {}",
            PRACTICE_RULES
        )));
    }
    if kind != TestKind::Practice && after.is_some() {
        return ready(Err("`after` belongs to a practice (`kind: practice`).".into()));
    }
    let picks: Vec<String> = strings(call.args.get("questions"));
    if picks.is_empty() {
        return ready(Err("Give `questions`: pool questions as \"Objective#Q3\".".into()));
    }
    let recheck = call.args.get("recheck").and_then(Value::as_bool).unwrap_or(false);
    // Where a placement starts: `top` when the learner reports study beyond
    // the lesson, else the middle of the graph (docs/learn-course-design.md
    // section 5; `learn::placement`).
    let start = match call.args.get("start").and_then(Value::as_str).map(str::trim) {
        None | Some("") => None,
        Some(s @ ("top" | "middle")) => Some(s.to_owned()),
        Some(other) => {
            return ready(Err(format!(
                "`start` is top or middle, not {other}: a placement starts at the top when the learner reports study beyond the lesson, else in the middle ({TEST_DOC})."
            )));
        }
    };
    if start.is_some() && kind != TestKind::Placement {
        return ready(Err("`start` belongs to a placement (`kind: placement`).".into()));
    }
    let targets: Vec<String> = strings(call.args.get("targets"));
    if recheck && kind == TestKind::Practice {
        return ready(Err(
            "A practice isn't a re-check: a re-check measures (`kind: quiz`, `recheck: true`); a practice is practice.".into()
        ));
    }
    if recheck && kind != TestKind::Quiz {
        return ready(Err("A re-check is a quiz: `recheck: true` goes with `kind: quiz`.".into()));
    }
    if recheck && targets.is_empty() {
        return ready(Err("A re-check needs `targets`: the parts it aims at, as the answers' states showed them (\"a reused node's gradient accumulates\").".into()));
    }
    if !recheck && !targets.is_empty() {
        return ready(Err("`targets` belong to a re-check: add `recheck: true`.".into()));
    }
    let title = call.args.text("title");
    // Soft time limits, groups and uses, by pick ("Objective#Q3").
    let by_pick = |key: &str| -> Vec<(String, Value)> {
        call.args.get(key).and_then(Value::as_object).map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default()
    };
    let times: Vec<(String, String)> = by_pick("times").into_iter().map(|(k, v)| (k, v.as_str().unwrap_or("").to_owned())).collect();
    let groups: Vec<(String, String)> =
        by_pick("groups").into_iter().map(|(k, v)| (k, v.as_str().unwrap_or("").trim().to_owned())).collect();
    let uses: Vec<(String, Vec<String>)> =
        by_pick("uses").into_iter().map(|(k, v)| (k, strings(Some(&v)).iter().map(|s| link_name(s)).collect())).collect();
    with_lesson(&call, cx, move |vault, data, _| {
        for (key, picked) in [
            ("times", times.iter().map(|(k, _)| k).collect::<Vec<_>>()),
            ("groups", groups.iter().map(|(k, _)| k).collect()),
            ("uses", uses.iter().map(|(k, _)| k).collect()),
        ] {
            if let Some(pick) = picked.into_iter().find(|p| !picks.contains(p)) {
                return Err(format!("`{key}` names {pick}, which isn't among `questions`."));
            }
        }
        for (pick, time) in &times {
            if question::parse_time(time).is_none() {
                return Err(format!("`times`: {time} (for {pick}) isn't a time like 90s, 5m or 1h 10m."));
            }
        }
        for (pick, group) in &groups {
            if group.is_empty() {
                return Err(format!("`groups`: {pick} needs a group name."));
            }
            if groups.iter().filter(|(_, g)| g == group).count() < 2 {
                return Err(format!(
                    "`groups`: {group} has only {pick}. A group is questions sharing one stimulus (one code listing with several questions on it); give it two or more."
                ));
            }
        }
        // Candidates of placements not yet finished are spoken for.
        let mut reserved: Vec<(String, String)> = Vec::new();
        for t in data.tests.iter().filter(|t| t.kind == TestKind::Placement && t.status != test_atom::Status::Taken) {
            for q in &t.questions {
                if let Some(target) = q.field("pool") {
                    // `"[[<pool path>#Q3]]"`: the pool's path and the question's id.
                    let inner = target.trim().trim_matches('"').trim_start_matches("[[").trim_end_matches("]]");
                    reserved.push((inner.split('|').next().unwrap_or("").trim().to_owned(), t.title.clone()));
                }
            }
        }
        // Each pick: its pool and question, which must be ready.
        let mut chosen: Vec<(&pool::Pool, &pool::PoolQuestion)> = Vec::new();
        for pick in &picks {
            let (objective, id) = pick.rsplit_once('#').ok_or_else(|| format!("{pick}: name a question as \"Objective#Q3\"."))?;
            let objective = link_name(objective);
            let p = data
                .pools
                .iter()
                .find(|p| same_name(&p.objective, &objective))
                .ok_or_else(|| format!("{objective} has no question pool."))?;
            let q = p.questions.iter().find(|q| q.id == id.trim()).ok_or_else(|| format!("{pick}: no such question in the pool."))?;
            if q.rejected {
                return Err(format!("{pick} was rejected by the verifier."));
            }
            if !q.verified {
                return Err(format!("{pick} isn't verified yet."));
            }
            if let Some(used) = &q.used {
                return Err(format!("{pick} was already used in [[{used}]]; a learner never sees a question twice."));
            }
            let place = format!("{}#{}", p.path.trim_end_matches(".md"), q.id);
            if let Some((_, placement)) = reserved.iter().find(|(r, _)| *r == place) {
                return Err(format!(
                    "{pick} is a candidate in [[{placement}]], which hasn't finished; pick another (the asked candidates are marked used when it finishes)."
                ));
            }
            if chosen.iter().any(|(cp, cq)| cp.path == p.path && cq.id == q.id) {
                return Err(format!("{pick} is chosen twice."));
            }
            // Practice questions and measuring ones are kept apart.
            if kind == TestKind::Practice && !q.practice {
                return Err(format!(
                    "{pick} isn't set aside for practices (`for: practice` in its pool): a practice takes the source's own exercises, added to the pool with `for: practice`, so the measuring questions stay for checks. {PRACTICE_RULES}"
                ));
            }
            if kind != TestKind::Practice && q.practice {
                return Err(format!(
                    "{pick} is set aside for practices (`for: practice`); a {} takes the pool's measuring questions.",
                    kind.id()
                ));
            }
            // Each type's parts, as the pool checked them (a hand edit since included).
            if let Some(why) = q.question.problem() {
                return Err(format!("{pick}: {why}"));
            }
            if let question::Kind::Code { file, .. } = &q.question.kind
                && chosen.iter().any(|(_, cq)| matches!(&cq.question.kind, question::Kind::Code { file: other, .. } if other == file))
            {
                return Err(format!("{pick}: another code question in this test uses `{file}`; each needs its own file."));
            }
            chosen.push((p, q));
        }
        for (pick, names) in &uses {
            let objective = pick.rsplit_once('#').map(|(o, _)| link_name(o)).unwrap_or_default();
            for n in names {
                skill_index(data, n).map_err(|e| format!("`uses` for {pick}: {e}"))?;
                if same_name(n, &objective) {
                    return Err(format!("`uses` for {pick} names its own objective; `uses` is the other skills it exercises."));
                }
            }
        }
        // The skills it tests, in the order they first appear.
        let mut skills: Vec<(String, Option<Bloom>)> = Vec::new();
        for (p, _) in &chosen {
            if !skills.iter().any(|(s, _)| same_name(s, &p.objective)) {
                let bloom = data.atom_named(&p.objective).and_then(|i| data.atoms[i].bloom);
                skills.push((p.objective.clone(), bloom));
            }
        }
        // A placement asks one at a time and never decides on one wrong answer.
        if kind == TestKind::Placement {
            for (s, _) in &skills {
                let n = chosen.iter().filter(|(p, _)| same_name(&p.objective, s)).count();
                if n < 2 {
                    return Err(format!(
                        "A placement is a candidate set: {s} has {}, and one wrong answer never decides, so give each skill two or more (three or four is better).",
                        plural(n, "question", "questions")
                    ));
                }
            }
        }
        // A practice: one skill, after one of its content items, by the rules.
        let mut after_key = None;
        if kind == TestKind::Practice {
            if skills.len() != 1 {
                return Err(format!(
                    "A practice is on one skill, right after one of its content items; these questions are on {}.",
                    skills.iter().map(|(s, _)| s.as_str()).collect::<Vec<_>>().join(", ")
                ));
            }
            let si = skill_index(data, &skills[0].0)?;
            let skill = &data.atoms[si];
            let wanted = after.clone().unwrap_or_default();
            let content = match wanted.parse::<usize>() {
                Ok(n) if n >= 1 && n <= skill.content.len() => Some(n - 1),
                Ok(n) => {
                    return Err(format!(
                        "`after`: {} has {}, so {n} isn't one of them.",
                        skill.title,
                        plural(skill.content.len(), "content item", "content items")
                    ));
                }
                Err(_) => skill.content_named(&wanted),
            };
            let Some(content) = content else {
                let items: Vec<String> = skill.content.iter().enumerate().map(|(i, c)| format!("{} \"{}\"", i + 1, c.key())).collect();
                return Err(format!("`after`: {wanted} isn't one of {}'s content items: {}.", skill.title, items.join("; ")));
            };
            let practiced: Vec<usize> = data.practices_of(si).into_iter().map(|(c, _)| c).collect();
            let questions: Vec<&question::Question> = chosen.iter().map(|(_, q)| &q.question).collect();
            if let Some(why) = learn::practice::problems(skill, content, &practiced, &questions) {
                return Err(why);
            }
            after_key = Some(skill.content[content].key());
        }
        let base = title.unwrap_or_else(|| match (kind, recheck) {
            (TestKind::Practice, _) => format!("Practice {}", skills[0].0),
            (TestKind::Diagnostic, _) => format!("Diagnostic {}", data.lesson.title),
            (TestKind::Placement, _) => format!("Placement {}", data.lesson.title),
            (TestKind::Quiz, true) => format!("Re-check {}", skills[0].0),
            (TestKind::Quiz, false) => format!("Quiz {}", skills[0].0),
        });
        let base = props::file_title(&base);
        // A title not yet taken in the lesson.
        let folder = learn::atoms_folder(&data.lesson.folder, test_atom::FOLDER);
        let mut name = base.clone();
        let mut n = 2;
        while data.tests.iter().any(|t| same_name(&t.title, &name)) || vault.join(format!("{folder}/{name}.md")).exists() {
            name = format!("{base} {n}");
            n += 1;
        }
        let sections: Vec<String> = chosen
            .iter()
            .zip(&picks)
            .enumerate()
            .map(|(i, ((p, q), pick))| {
                let mut section = pool::test_section(&p.path, q, i + 1);
                if let Some((_, time)) = times.iter().find(|(k, _)| k == pick) {
                    section = pool::with_field(&section, "time", time);
                }
                if let Some((_, group)) = groups.iter().find(|(k, _)| k == pick) {
                    section = pool::with_field(&section, "group", group);
                }
                if let Some((_, names)) = uses.iter().find(|(k, _)| k == pick) {
                    let mut all = q.question.uses.clone();
                    for n in names {
                        if !all.iter().any(|a| same_name(a, n)) {
                            all.push(n.clone());
                        }
                    }
                    section = pool::with_field(&section, "uses", &all.iter().map(|n| link(n)).collect::<Vec<_>>().join(", "));
                }
                section
            })
            .collect();
        let mut note = test_atom::new_note(kind, &name, &data.lesson.title, &skills, Some(&sections.join("\n\n")));
        if recheck {
            note = props::set(&note, &test_atom::recheck_properties(&targets))?;
        }
        if let Some(start) = &start {
            note = props::set(&note, &[("start", PropertyValue::Text(start.clone()))])?;
        }
        if let Some(key) = &after_key {
            note = props::set(&note, &[("after", PropertyValue::Text(key.clone()))])?;
        }
        let path = format!("{folder}/{name}.md");
        let mut files = vec![(path.clone(), format!("{}\n", note.trim_end()))];
        // Each pool marks its questions used; a placement's candidates wait
        // for the app, which marks the ones it asked when it finishes.
        if kind != TestKind::Placement {
            let mut pools: Vec<&str> = chosen.iter().map(|(p, _)| p.path.as_str()).collect();
            pools.dedup();
            for pool_path in pools {
                let ids: Vec<String> = chosen.iter().filter(|(p, _)| p.path == pool_path).map(|(_, q)| q.id.clone()).collect();
                files.push((pool_path.to_owned(), pool::mark_used(&read(vault, pool_path)?, &ids, &name)));
            }
        }
        write(vault, files)?;
        let what = if recheck { "re-check".to_owned() } else { kind.id().to_owned() };
        let mut out = format!(
            "Wrote [[{}|{name}]] ({what}, {} on {}).",
            path.trim_end_matches(".md"),
            plural(chosen.len(), "question", "questions"),
            skills.iter().map(|(s, _)| s.as_str()).collect::<Vec<_>>().join(", ")
        );
        if let Some(key) = &after_key {
            out.push_str(&format!(" It follows \"{key}\": the learner is offered it as soon as they mark that item done. It doesn't count toward mastery; a miss goes on its own review schedule, and you hear of it (practice_finished) only when there is something to correct."));
        }
        if kind == TestKind::Placement {
            out.push_str(" Its candidates stay unused in their pools: the app asks them one at a time where an answer settles the most, and marks the ones it asked as used when the placement finishes.");
        }
        // Production first: two-thirds of the weight from written and code answers, from apply up.
        let apply_up = |q: &question::Question| {
            q.bloom.or_else(|| data.atom_named(&q.objective).and_then(|i| data.atoms[i].bloom)).is_some_and(|b| b >= Bloom::Apply)
        };
        let (mut produced, mut total) = (0f32, 0f32);
        for (_, q) in chosen.iter().filter(|(_, q)| apply_up(&q.question)) {
            let w = f32::from(q.question.difficulty) / 3.;
            total += w;
            if !matches!(q.question.kind, question::Kind::MultipleChoice { .. }) {
                produced += w;
            }
        }
        if total > 0. && produced / total < 2. / 3. - 1e-3 {
            out.push_str(&format!(" Note: {} of the weight of its apply-level questions is from written and code answers; the rule is at least two-thirds (production first: multiple choice counts its guess rate and convinces slowly).", percent(produced / total)));
        }
        Ok(out)
    })
}

// ---- write_assignment ----

const ASSIGNMENT_DOC: &str = "docs/learn-course-design.md, section 2, \"The note\"";
const HIDDEN_FOLDERS: [&str; 4] = ["starter", "reference", "checks", "exemplar"];

/// `text` split at its `## ` headings outside code blocks: the lead, then
/// each section with its heading line.
fn md_sections(text: &str) -> (String, Vec<(String, String)>) {
    let mut lead = String::new();
    let mut out: Vec<(String, String)> = Vec::new();
    let mut fence = false;
    for l in text.split_inclusive('\n') {
        if l.trim_start().starts_with("```") || l.trim_start().starts_with("~~~") {
            fence = !fence;
        }
        if !fence && let Some(title) = l.strip_prefix("## ") {
            out.push((title.trim().to_owned(), l.to_owned()));
        } else if let Some((_, body)) = out.last_mut() {
            body.push_str(l);
        } else {
            lead.push_str(l);
        }
    }
    (lead, out)
}

/// `text` with its `## name` section replaced by `section` (whole, with its
/// heading), removed when `None`, or added at the end.
fn with_md_section(text: &str, name: &str, section: Option<&str>) -> String {
    let (lead, mut sections) = md_sections(text);
    let found = sections.iter().position(|(t, _)| t.eq_ignore_ascii_case(name));
    match (found, section) {
        (Some(i), Some(s)) => sections[i].1 = format!("{}\n\n", s.trim_end()),
        (Some(i), None) => {
            sections.remove(i);
        }
        (None, Some(s)) => {
            if let Some(last) = sections.last_mut() {
                last.1 = format!("{}\n\n", last.1.trim_end());
            }
            sections.push((name.to_owned(), format!("{}\n", s.trim_end())));
        }
        (None, None) => {}
    }
    let out = format!("{lead}{}", sections.into_iter().map(|(_, t)| t).collect::<String>());
    format!("{}\n", out.trim_end())
}

fn write_assignment(call: Call, cx: &mut App) -> Task<ToolResult> {
    const KEYS: [&str; 13] = [
        "name",
        "title",
        "tests",
        "source",
        "provenance",
        "adapted",
        "minutes",
        "help",
        "capstone",
        "handout",
        "files",
        "workspace",
        "lesson",
    ];
    let args = call.args.value();
    if let Err(e) = unknown_keys(&args, &KEYS, "write_assignment", ASSIGNMENT_DOC) {
        return ready(Err(e));
    }
    let name = match call.args.required("name") {
        Ok(n) => n.trim().to_owned(),
        Err(e) => return ready(Err(e)),
    };
    let handout = match call.args.required("handout") {
        Ok(h) => h,
        Err(e) => return ready(Err(e)),
    };
    with_lesson(&call, cx, move |vault, data, _| {
        if props::file_title(&name) != name || name.is_empty() {
            return Err(format!("`name` {name:?}: a file name, without / \\ : * ? \" < > | # ^ [ ]."));
        }
        let text_of = |k: &str| args.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        let provenance = text_of("provenance");
        if let Some(p) = &provenance
            && !["course", "textbook", "adapted", "original"].contains(&p.as_str())
        {
            return Err(format!("`provenance` is course, textbook, adapted or original, not {p} (human-written first: {ASSIGNMENT_DOC})."));
        }
        if provenance.as_deref() == Some("adapted") && text_of("adapted").is_none() {
            return Err("An adapted assignment says what changed in `adapted`.".into());
        }
        let help = match text_of("help").as_deref() {
            None | Some("hints") => assignment::HelpMode::Hints,
            Some("hints-only") => assignment::HelpMode::HintsOnly,
            Some(other) => return Err(format!("`help` is hints or hints-only, not {other}.")),
        };
        let minutes = match args.get("minutes") {
            None | Some(Value::Null) => None,
            Some(v) => Some(v.as_f64().filter(|m| m.is_finite() && *m > 0.).ok_or("`minutes` is a number of minutes.")?.round() as u32),
        };
        // The handout: its own `# title` becomes the heading; no properties, attempts or redo.
        let mut body = handout.trim().to_owned();
        if body.starts_with("---") {
            return Err("`handout` is the note's body (from `## Goal` on); its properties come from the other fields.".into());
        }
        let mut heading = text_of("title");
        if let Some(first) = body.lines().next().and_then(|l| l.strip_prefix("# ")) {
            heading = heading.or_else(|| Some(first.trim().to_owned()));
            body = body.lines().skip(1).collect::<Vec<_>>().join("\n").trim().to_owned();
        }
        let (_, sections) = md_sections(&body);
        if let Some((t, _)) = sections.iter().find(|(t, _)| t.eq_ignore_ascii_case("attempts") || t.eq_ignore_ascii_case("redo")) {
            return Err(format!("`## {t}` is the app's: the learner's attempts and redos are written when they work, never in a handout."));
        }
        let existing = data.assignments.iter().position(|a| same_name(&a.title, &name));
        let old = existing.map(|i| &data.assignments[i]);
        let workspace = text_of("workspace")
            .or_else(|| old.map(|a| a.workspace.clone()))
            .unwrap_or_else(|| format!("{}/{name}", assignment::WORKSPACES));
        if !question::is_relative_file(&workspace) {
            return Err(format!("`workspace` {workspace} is a folder inside the lesson's (default {}/{name}).", assignment::WORKSPACES));
        }
        let stub = Assignment {
            path: String::new(),
            title: name.clone(),
            heading: heading.clone().unwrap_or_else(|| name.clone()),
            lesson: data.lesson.title.clone(),
            tests: strings(args.get("tests")).iter().map(|t| link_name(t)).collect(),
            source: text_of("source"),
            provenance: provenance.clone(),
            adapted: text_of("adapted"),
            workspace: workspace.clone(),
            minutes,
            help,
            capstone: args.get("capstone").and_then(Value::as_bool).unwrap_or(false),
            status: old.map_or(assignment::Status::Assigned, |a| a.status),
            goal: String::new(),
            spec: String::new(),
            parts: Vec::new(),
            hand_in: String::new(),
            rubric: Vec::new(),
            attempts: Vec::new(),
            redo: None,
        };
        let mut note = format!("{}\n\n{body}\n", assignment::new_note(&stub).trim_end());
        let path = old
            .map(|a| a.path.clone())
            .unwrap_or_else(|| format!("{}/{name}.md", learn::atoms_folder(&data.lesson.folder, assignment::FOLDER)));
        // An update keeps the learner's attempts and redo.
        if let Some(old) = old {
            let (_, old_sections) = md_sections(&read(vault, &old.path)?);
            for kept in ["Attempts", "Redo"] {
                if let Some((_, s)) = old_sections.iter().find(|(t, _)| t.eq_ignore_ascii_case(kept)) {
                    note = with_md_section(&note, kept, Some(s));
                }
            }
        }
        let mut parsed = Assignment::parse(&path, &note).ok_or("The assignment couldn't be read back.")?;
        // The format, then the lesson's skills.
        let mut problems = assignment::problems(&parsed);
        for p in &parsed.parts {
            if p.check.is_none() {
                problems.push(format!("Part {} has no `check:` (a command run in the workspace, judged by its exit status).", p.number));
            }
            for s in &p.skills {
                if let Err(e) = skill_index(data, s) {
                    problems.push(format!("Part {}: {e}", p.number));
                }
            }
        }
        for (i, c) in parsed.rubric.iter().enumerate() {
            for s in c.skills.iter().chain(&c.uses) {
                if let Err(e) = skill_index(data, s) {
                    problems.push(format!("Rubric criterion {}: {e}", i + 1));
                }
            }
            if c.points <= 0. {
                problems.push(format!("Rubric criterion {} has no points (`(2)` after its text).", i + 1));
            }
        }
        let named: Vec<String> = parsed.rubric.iter().flat_map(|c| c.skills.iter().cloned()).collect();
        if parsed.tests.is_empty() {
            let mut tests: Vec<String> = Vec::new();
            for s in &named {
                if !tests.iter().any(|t| same_name(t, s)) {
                    tests.push(s.clone());
                }
            }
            parsed.tests = tests;
        }
        for t in &parsed.tests {
            if let Err(e) = skill_index(data, t) {
                problems.push(format!("`tests`: {e}"));
            } else if !named.iter().any(|s| same_name(s, t)) {
                problems.push(format!("`tests` names [[{t}]], but no rubric criterion names it: each skill it tests needs a criterion that is evidence for it."));
            }
        }
        if !problems.is_empty() {
            return Err(format!(
                "The assignment isn't in the format ({ASSIGNMENT_DOC}: parts with checks and stopping points, a rubric whose criteria name the lesson's skills):\n- {}",
                problems.join("\n- ")
            ));
        }
        note = props::set(&note, &[("tests", PropertyValue::List(parsed.tests.iter().map(|t| link(t)).collect()))])?;
        // Starter files and hidden material.
        let hidden = parsed.hidden_path(&data.lesson.folder);
        let mut files = vec![(path.clone(), note)];
        let mut written = Vec::new();
        if let Some(map) = args.get("files") {
            let map = map
                .as_object()
                .ok_or("`files` maps a path under the assignment's hidden folder to its text: {\"starter/engine.py\": \"…\"}.")?;
            for (rel, text) in map {
                let rel = rel.trim().trim_start_matches("./");
                let first = rel.split('/').next().unwrap_or("");
                if !HIDDEN_FOLDERS.contains(&first) || !question::is_relative_file(rel) || rel.split('/').count() < 2 {
                    return Err(format!(
                        "`files`: {rel} goes in one of {} (starter/ is copied into the learner's workspace; the others stay hidden in {hidden}/; {ASSIGNMENT_DOC}).",
                        HIDDEN_FOLDERS.map(|f| format!("{f}/")).join(", ")
                    ));
                }
                let text = text.as_str().ok_or_else(|| format!("`files`: {rel}'s text is a string."))?;
                files.push((format!("{hidden}/{rel}"), text.to_owned()));
                written.push(rel.to_owned());
            }
        }
        write(vault, files)?;
        let total: f32 = parsed.rubric.iter().map(|c| c.points).sum();
        let mut out = format!(
            "{} [[{}|{}]]: {} ({} min), a rubric of {} worth {total} points on {}.",
            if old.is_some() { "Updated" } else { "Wrote" },
            path.trim_end_matches(".md"),
            name,
            plural(parsed.parts.len(), "part", "parts"),
            parsed
                .minutes
                .map_or_else(|| parsed.parts.iter().map(|p| parsed.part_minutes(p.number)).sum::<u32>().to_string(), |m| m.to_string()),
            plural(parsed.rubric.len(), "criterion", "criteria"),
            parsed.tests.iter().map(|t| link(t)).collect::<Vec<_>>().join(", ")
        );
        if !written.is_empty() {
            out.push_str(&format!(" Files in {hidden}/: {}.", written.join(", ")));
        }
        if old.is_some() {
            out.push_str(" Its attempts and redo are kept.");
        }
        let starter = vault.join(&hidden).join(assignment::STARTER);
        if !starter.is_dir() {
            out.push_str(
                " Note: it has no starter files, so its workspace will start empty; the parts' checks must be in starter/ to run there.",
            );
        }
        if vault.join(parsed.workspace_path(&data.lesson.folder)).exists() {
            out.push_str(
                " Note: the learner's workspace already exists and keeps its files; a new starter is used for a redo's fresh copy.",
            );
        }
        Ok(out)
    })
}

// ---- read_results ----

fn describe_test(t: &test_atom::TestAtom) -> String {
    let kind = if t.recheck { format!("re-check aimed at {}", t.targets.join("; ")) } else { t.kind.id().to_owned() };
    let mut out = format!("# [[{}]] ({kind}, {})\n", t.title, t.status.label());
    if let Some(s) = t.score {
        out.push_str(&format!("Score {} (weighted by difficulty)\n", percent(s)));
    }
    let waiting = t.waiting();
    if !waiting.is_empty() && !t.is_open() {
        out.push_str(&format!(
            "Waiting for grades: question{} {}. Grade them with grade_answers.\n",
            if waiting.len() == 1 { "" } else { "s" },
            waiting.iter().map(|i| (i + 1).to_string()).collect::<Vec<_>>().join(", ")
        ));
    }
    for (i, q) in t.questions.iter().enumerate() {
        let time = q.time.map(|s| format!(" · time {}", question::time_text(s))).unwrap_or_default();
        let group = q.group.as_ref().map(|g| format!(" · group {g}")).unwrap_or_default();
        let uses = if q.uses.is_empty() {
            String::new()
        } else {
            format!(" · uses {}", q.uses.iter().map(|u| link(u)).collect::<Vec<_>>().join(", "))
        };
        out.push_str(&format!(
            "\n## {} · {} · {} · {} · difficulty {}{time}{group}{uses}\n{}\n",
            i + 1,
            q.kind.id(),
            t.objective_of(q).unwrap_or("?"),
            q.bloom.map(|b| b.id()).unwrap_or("-"),
            q.difficulty,
            q.prompt
        ));
        match &q.kind {
            question::Kind::MultipleChoice { options, correct } => {
                for (o, text) in options.iter().enumerate() {
                    let letter = (b'A' + o as u8) as char;
                    let mark = if o == *correct { " (correct)" } else { "" };
                    let chosen = if q.response.as_ref().is_some_and(|r| r.chosen == Some(o)) { " ← chosen" } else { "" };
                    let why = q.misconceptions.get(o).cloned().flatten().map(|m| format!(" [misconception: {m}]")).unwrap_or_default();
                    out.push_str(&format!("{letter}. {text}{mark}{why}{chosen}\n"));
                }
            }
            question::Kind::Code { language, file, check, .. } => {
                out.push_str(&format!(
                    "Code ({language}) in `{file}` (in the lesson's folder){}.\n",
                    check.as_ref().map(|c| format!("; check: `{c}`")).unwrap_or_default()
                ));
            }
            question::Kind::FreeResponse => {}
            question::Kind::Unsupported(kind) => out.push_str(&format!("(type {kind} isn't supported; not asked)\n")),
        }
        if !q.answer.is_empty() {
            out.push_str(&format!("Reference answer:\n{}\n", q.answer));
        }
        if !q.rubric.is_empty() {
            out.push_str(&format!("Rubric:\n{}\n", q.rubric));
        }
        match &q.response {
            Some(r) => {
                let grade = match (r.grade, r.graded) {
                    _ if r.dont_know => "\"I don't know\" (graded 0, no guess)".to_owned(),
                    (Some(g), Some(by)) => format!("grade {} ({})", (g * 1000.).round() / 1000., by.id()),
                    (Some(g), None) => format!("grade {}", (g * 1000.).round() / 1000.),
                    (None, _) => "waiting for a grade".into(),
                };
                let over = if r.over > 0 { format!(", {}s over its time", r.over) } else { String::new() };
                out.push_str(&format!("Response: {grade}; {}s{over}.\n", r.seconds));
                if let Some(state) = r.state {
                    out.push_str(&format!(
                        "State: {}{}\n",
                        state.id(),
                        r.gap.as_ref().map(|g| format!(" (gap: [[{g}]])")).unwrap_or_default()
                    ));
                }
                if !r.answer.trim().is_empty() {
                    let answer = match &q.kind {
                        question::Kind::Code { language, .. } => question::fenced(&r.answer, language),
                        _ => r.answer.clone(),
                    };
                    out.push_str(&format!("Learner's answer:\n{answer}\n"));
                }
                if let Some(check) = &r.check {
                    out.push_str(&format!(
                        "Check: {}{}\n",
                        if check.passed { "passed" } else { "failed" },
                        if check.status.is_empty() { String::new() } else { format!(" ({})", check.status) }
                    ));
                    if !check.output.trim().is_empty() {
                        out.push_str(&format!("Check output:\n{}\n", question::fenced(&check.output, "")));
                    }
                }
                if !r.feedback.is_empty() {
                    out.push_str(&format!("Feedback: {}\n", r.feedback));
                }
                out.push_str(&format!("Thoughts: {}\n", if r.thoughts.is_empty() { "(none written)" } else { &r.thoughts }));
            }
            None => out.push_str("Not answered.\n"),
        }
        if !q.solution.is_empty() {
            out.push_str(&format!("Solution: {}\n", q.solution.replace('\n', " ")));
        }
    }
    out
}

/// The files under `dir` (vault-relative), relative to it.
fn files_under(vault: &Path, dir: &str) -> Vec<String> {
    fn walk(root: &Path, at: &Path, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(at) else { return };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(root, &p, out);
            } else if let Ok(rel) = p.strip_prefix(root) {
                out.push(rel.to_string_lossy().into_owned());
            }
        }
    }
    let mut out = Vec::new();
    let root = vault.join(dir);
    walk(&root, &root, &mut out);
    out.sort();
    out
}

fn describe_assignment(vault: &Path, data: &LessonData, a: &Assignment) -> String {
    let folder = &data.lesson.folder;
    let mut out = format!("# [[{}]] ({})\n{}\n", a.title, a.heading, assignment_state(data, a));
    out.push_str(&format!(
        "Tests {} · help {} · workspace `{}`\n",
        a.tests.iter().map(|t| link(t)).collect::<Vec<_>>().join(", "),
        a.help.id(),
        a.workspace_path(folder)
    ));
    if let Some(s) = &a.source {
        out.push_str(&format!(
            "Source: {s} ({}{})\n",
            a.provenance.as_deref().unwrap_or("?"),
            a.adapted.as_ref().map(|x| format!(": {x}")).unwrap_or_default()
        ));
    }
    let hidden = a.hidden_path(folder);
    let hidden_files = files_under(vault, &hidden);
    out.push_str(&format!(
        "Hidden material in `{hidden}/`: {}\n",
        if hidden_files.is_empty() { "none".to_owned() } else { hidden_files.join(", ") }
    ));
    out.push_str("\n## Parts\n");
    for p in &a.parts {
        out.push_str(&format!(
            "- Part {} · {} ({} min) · check `{}` · stop when: {} · skills {}\n",
            p.number,
            p.title,
            a.part_minutes(p.number),
            p.check.as_deref().unwrap_or("none"),
            p.stop_when,
            p.skills.iter().map(|s| link(s)).collect::<Vec<_>>().join(", ")
        ));
    }
    out.push_str("\n## Rubric\n");
    for (i, c) in a.rubric.iter().enumerate() {
        let uses = if c.uses.is_empty() {
            String::new()
        } else {
            format!(" · uses {}", c.uses.iter().map(|u| link(u)).collect::<Vec<_>>().join(", "))
        };
        out.push_str(&format!(
            "{}. {} ({}) · skills {}{uses}\n",
            i + 1,
            c.text,
            c.points,
            c.skills.iter().map(|s| link(s)).collect::<Vec<_>>().join(", ")
        ));
    }
    for attempt in &a.attempts {
        let kind = match attempt.kind {
            assignment::AttemptKind::First => "",
            assignment::AttemptKind::Revision => " · revision (post-explanation)",
            assignment::AttemptKind::Redo => " · redo",
        };
        out.push_str(&format!("\n## Attempt {}{kind}\n", attempt.number));
        let when = |t: Option<chrono::DateTime<chrono::Utc>>| {
            t.map(|t| t.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string()).unwrap_or_else(|| "-".into())
        };
        out.push_str(&format!(
            "Started {} · handed in {} · graded {} · {} · assist {}{}\n",
            when(attempt.started),
            when(attempt.submitted),
            when(attempt.graded),
            attempt.minutes.map_or("minutes not recorded".to_owned(), |m| format!("{m} min")),
            attempt.assist.id(),
            if attempt.parts.is_empty() { String::new() } else { format!(" · parts {}", list(&attempt.parts)) }
        ));
        if let Some(s) = attempt.score {
            out.push_str(&format!("Score {}\n", percent(s)));
        }
        let snapshot = format!("{}/{}/{}", a.workspace_path(folder), assignment::ATTEMPTS, attempt.number);
        let handed = files_under(vault, &snapshot);
        if !handed.is_empty() {
            out.push_str(&format!("Files handed in (snapshot in `{snapshot}/`): {}\n", handed.join(", ")));
        } else if attempt.submitted.is_some() {
            out.push_str(&format!("Files handed in: no snapshot at `{snapshot}/`.\n"));
        }
        for (n, run) in &attempt.checks {
            out.push_str(&format!(
                "Check part {n}: {}{}\n",
                if run.passed { "passed" } else { "failed" },
                if run.status.is_empty() { String::new() } else { format!(" ({})", run.status) }
            ));
            if !run.output.trim().is_empty() {
                out.push_str(&format!("{}\n", question::fenced(&run.output, "")));
            }
        }
        let mut grades = attempt.grades.clone();
        grades.sort_by_key(|g| g.criterion);
        for g in &grades {
            out.push_str(&format!(
                "Criterion {}: {} by {}{}{}{}\n",
                g.criterion,
                (g.grade * 1000.).round() / 1000.,
                g.grader.id(),
                g.state.map(|s| format!(" · {}", s.id())).unwrap_or_default(),
                g.gap.as_ref().map(|x| format!(" · gap [[{x}]]")).unwrap_or_default(),
                if g.note.is_empty() { String::new() } else { format!(" · \"{}\"", g.note) }
            ));
        }
        let waiting: Vec<usize> = if attempt.submitted.is_some() && attempt.graded.is_none() {
            a.criteria_for(attempt).into_iter().filter(|&c| attempt.grade_of(c).is_none()).collect()
        } else {
            Vec::new()
        };
        if !waiting.is_empty() {
            out.push_str(&format!("Waiting for grades: criteria {}. Grade them with grade_assignment.\n", list(&waiting)));
        }
        if !attempt.feedback.is_empty() {
            out.push_str(&format!("Feedback: {}\n", attempt.feedback));
        }
        for (n, text) in &attempt.stuck {
            out.push_str(&format!("Stuck on part {n}: {text}\n"));
        }
        for h in &attempt.help {
            out.push_str(&format!(
                "Help on part {}: {} \"{}\" ({})\n",
                h.part.map_or("?".to_owned(), |p| p.to_string()),
                h.label,
                h.text,
                when(h.when)
            ));
        }
        if !attempt.self_critique.is_empty() {
            out.push_str(&format!("Self-critique: {}\n", attempt.self_critique));
        }
    }
    if let Some(redo) = &a.redo {
        out.push_str(&format!(
            "\nRedo due {}{}\n",
            redo.due.format("%Y-%m-%d"),
            if redo.parts.is_empty() { String::new() } else { format!(", parts {}", list(&redo.parts)) }
        ));
    }
    out
}

fn describe_skill(data: &LessonData, ai: usize) -> String {
    let scheduler = Scheduler::default();
    let a = &data.atoms[ai];
    let mut out = format!(
        "[[{}]]: {} · {} reviews, {} lapses{}\n",
        a.title,
        atom_state(data, &scheduler, ai),
        a.memory.reps,
        a.memory.lapses,
        if a.kind == Kind::Skill { skill_detail(data, ai) } else { String::new() }
    );
    if a.kind != Kind::Skill {
        return out;
    }
    if let Some(line) = no_progress(data, ai) {
        out.push_str(&format!("{line}\n"));
    }
    out.push_str("\nHistory, newest first (the full measure takes the newest 15 items' worth):\n");
    for e in data.history(ai) {
        let when =
            e.occasion.when.map(|t| t.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string()).unwrap_or_else(|| "-".into());
        let grade = e.grade.map(|g| format!("grade {}", percent(g))).unwrap_or_else(|| "credit only".into());
        let via = if e.via.is_empty() {
            String::new()
        } else {
            format!(" · credit via {}", e.via.iter().map(|v| link(v)).collect::<Vec<_>>().join(", "))
        };
        let counted = if e.fraction >= 0.999 {
            "in the measure".to_owned()
        } else if e.fraction > 0. {
            format!("{:.0}% in the measure", e.fraction * 100.)
        } else {
            "history only".to_owned()
        };
        out.push_str(&format!(
            "- {when} · {} · {grade} · {:.1} items · {} · {counted}{via}{}\n",
            e.occasion.title,
            e.items,
            e.assist.id(),
            if e.unaided_success { " · unaided success" } else { "" }
        ));
        for h in &e.help_before {
            out.push_str(&format!("  help before it: {} \"{}\"\n", h.label, h.text));
        }
    }
    out
}

fn read_results(call: Call, cx: &mut App) -> Task<ToolResult> {
    let test = call.args.text("test").map(|t| link_name(&t));
    let skill = call.args.text("skill").map(|s| link_name(&s));
    let assignment = call.args.text("assignment").map(|a| link_name(&a));
    if test.is_none() && skill.is_none() && assignment.is_none() {
        return ready(Err("Give a `test`, an `assignment` or a `skill`.".into()));
    }
    with_lesson(&call, cx, move |vault, data, _| {
        if let Some(name) = test {
            let t = data.test_named(&name).ok_or_else(|| format!("No test named {name} in this lesson."))?;
            return Ok(describe_test(&data.tests[t]));
        }
        if let Some(name) = assignment {
            let a = data.assignment_named(&name).ok_or_else(|| format!("No assignment named {name} in this lesson."))?;
            return Ok(describe_assignment(vault, data, &data.assignments[a]));
        }
        let name = skill.unwrap_or_default();
        let ai = data.atom_named(&name).ok_or_else(|| format!("No atom named {name} in this lesson."))?;
        let mut out = describe_skill(data, ai);
        for t in data.tests_of(ai) {
            out.push('\n');
            out.push_str(&describe_test(&data.tests[t]));
        }
        Ok(out)
    })
}

// ---- grade_answers ----

fn parse_state(value: Option<&Value>, what: &str) -> Result<Option<State>, String> {
    match value.and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(s) => State::parse(s).map(Some).ok_or_else(|| {
            format!(
                "{what}: `state` is one of {}, not {s} (docs/learn-pipeline.md, \"Deciding after a quiz\").",
                State::ALL.map(State::id).join(", ")
            )
        }),
    }
}

/// A `gap` with its state: the skill it names (a skill of the lesson), only
/// with `state: gap`, and required with it.
fn parse_gap(data: &LessonData, state: Option<State>, value: Option<&Value>, what: &str) -> Result<Option<String>, String> {
    let gap = value.and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(link_name);
    match (state, gap) {
        (Some(State::Gap), None) => Err(format!("{what}: a `gap` state names the missing prerequisite in `gap` (a skill of this lesson).")),
        (Some(State::Gap), Some(g)) => {
            skill_index(data, &g).map(|i| Some(data.atoms[i].title.clone())).map_err(|e| format!("{what}: `gap`: {e}"))
        }
        (_, Some(_)) => Err(format!("{what}: `gap` goes with `state: gap`.")),
        (_, None) => Ok(None),
    }
}

/// The tutor grades a finished test's free-response and code answers, and
/// gives any answer its state; the last grade scores the test, as finishing
/// does (`learn::grading`).
fn grade_answers(call: Call, cx: &mut App) -> Task<ToolResult> {
    let name = match call.args.required("test") {
        Ok(t) => link_name(&t),
        Err(e) => return ready(Err(e)),
    };
    let grades = call.args.get("grades").and_then(Value::as_array).cloned().unwrap_or_default();
    if grades.is_empty() {
        return ready(Err(
            "Give `grades`: for each answer its `question` number, a `grade` from 0 to 1 and `feedback`, and its `state`.".into()
        ));
    }
    with_lesson(&call, cx, move |vault, data, t| {
        if !t.is_tutor {
            return Err("Only the lesson's tutor grades answers.".into());
        }
        let ti = data.test_named(&name).ok_or_else(|| format!("No test named {name} in this lesson."))?;
        let test = &data.tests[ti];
        if test.is_open() {
            return Err(format!("[[{}]] isn't finished yet: grade it once the learner finishes it (test_finished).", test.title));
        }
        let mut text = read(vault, &test.path)?;
        let mut graded = Vec::new();
        let mut diagnosed = Vec::new();
        for g in &grades {
            let number = g
                .get("question")
                .and_then(Value::as_u64)
                .filter(|&n| n >= 1)
                .ok_or("Each grade needs `question`, the question's number (from 1).")? as usize;
            let what = format!("Question {number}");
            let q = test.questions.get(number - 1).ok_or_else(|| format!("{name} has no question {number}."))?;
            let state = parse_state(g.get("state"), &what)?;
            let gap = parse_gap(data, state, g.get("gap"), &what)?;
            let grade = g.get("grade").and_then(Value::as_f64);
            let feedback = g.get("feedback").and_then(Value::as_str).unwrap_or("").trim().to_owned();
            let by_app = q.kind.graded_by_app() || q.response.as_ref().is_some_and(|r| r.dont_know);
            if grade.is_some() && by_app {
                return Err(format!("{what} is graded by the app (multiple choice or \"I don't know\"); give only its `state`."));
            }
            if grade.is_none() && state.is_none() {
                return Err(format!("{what}: give a `grade` from 0 to 1 with `feedback`, a `state`, or both."));
            }
            let start = text.len() - props::body(&text).len();
            let mut body = text[start..].to_owned();
            if let Some(grade) = grade {
                if feedback.is_empty() {
                    return Err(format!("{what}: give `feedback`, what was right, what was missing and which misconception it shows."));
                }
                body = question::with_grade(&body, number - 1, grade as f32, Grader::Tutor, &feedback)?;
                graded.push(number);
            }
            if state.is_some() {
                body = question::with_diagnosis(&body, number - 1, state, gap.as_deref())?;
                diagnosed.push(number);
            }
            text = format!("{}{body}", &text[..start]);
        }
        let parsed = test_atom::TestAtom::parse(&test.path, &text).ok_or("The test couldn't be read after grading.")?;
        let waiting = parsed.waiting();
        let mut after = data.clone();
        after.tests[ti] = parsed;
        let mut done = Vec::new();
        if !graded.is_empty() {
            done.push(format!("Graded question{} {}", if graded.len() == 1 { "" } else { "s" }, list(&graded)));
        }
        if !diagnosed.is_empty() {
            done.push(format!("set the state{} of {}", if diagnosed.len() == 1 { "" } else { "s" }, list(&diagnosed)));
        }
        let done = format!("{} of [[{}]].", done.join(" and "), test.title);
        if test.status == test_atom::Status::Taken {
            write(vault, vec![(test.path.clone(), text)])?;
            after.refresh_measures();
            return Ok(format!(
                "{done} The test was already scored, so its score stands; the grades, states and feedback are kept on the questions for the learner's review, and the measure reads them.{}",
                measures_after(&after, &test.tests)
            ));
        }
        if !waiting.is_empty() {
            write(vault, vec![(test.path.clone(), text)])?;
            return Ok(format!(
                "{done} Still waiting: question{} {}.",
                if waiting.len() == 1 { "" } else { "s" },
                list(&waiting.iter().map(|i| i + 1).collect::<Vec<_>>())
            ));
        }
        let scored =
            learn::grading::score(&after, ti, &text, &Scheduler::default(), now(), chrono::Local::now().naive_local(), |p| read(vault, p))?;
        let mut files = scored.files.clone();
        let finished = finish_lesson(vault, &scored.data, &mut files)?;
        write(vault, files)?;
        let score = scored.data.tests[ti].score.map(percent).unwrap_or_else(|| "no score".into());
        let skills: Vec<String> = scored
            .grades
            .iter()
            .map(|(g, next)| {
                let next = learn::grading::next_words(next).map(|w| format!(", {w}")).unwrap_or_default();
                format!("[[{}]] {}/{} rated {}{next}", g.skill, learn::log::tally(g.correct), g.answered, g.rating.label())
            })
            .collect();
        let mut out = format!(
            "{done} Every answer is graded, so the test is scored and recorded: {score}. {}.{}",
            skills.join("; "),
            measures_after(&scored.data, &scored.data.tests[ti].tests)
        );
        if let Some(f) = finished {
            out.push_str(&format!("\n{f}"));
        }
        Ok(out)
    })
}

// ---- grade_assignment ----

fn grade_assignment(call: Call, cx: &mut App) -> Task<ToolResult> {
    let name = match call.args.required("assignment") {
        Ok(a) => link_name(&a),
        Err(e) => return ready(Err(e)),
    };
    let criteria = call.args.get("criteria").and_then(Value::as_array).cloned().unwrap_or_default();
    if criteria.is_empty() {
        return ready(Err(
            "Give `criteria`: for each rubric criterion its number, a `grade` from 0 to 1, its `state` and `feedback`.".into()
        ));
    }
    let feedback = call.args.text("feedback").unwrap_or_default();
    let regrade = call.args.get("regrade").and_then(Value::as_bool).unwrap_or(false);
    with_lesson(&call, cx, move |vault, data, t| {
        if !t.is_tutor {
            return Err("Only the lesson's tutor grades assignments.".into());
        }
        let ai = data.assignment_named(&name).ok_or_else(|| format!("No assignment named {name} in this lesson."))?;
        let a = &data.assignments[ai];
        let mut inputs = Vec::new();
        for c in &criteria {
            const KEYS: [&str; 5] = ["criterion", "grade", "state", "gap", "feedback"];
            unknown_keys(c, &KEYS, "A criterion's grade", "docs/learn-course-design.md, \"Grading and redoing\"")?;
            let number = c
                .get("criterion")
                .and_then(Value::as_u64)
                .filter(|&n| n >= 1)
                .ok_or("Each grade needs `criterion`, the rubric criterion's number (from 1).")? as usize;
            let what = format!("Criterion {number}");
            let grade = c.get("grade").and_then(Value::as_f64).ok_or_else(|| format!("{what}: `grade` is a number from 0 to 1."))? as f32;
            let state = parse_state(c.get("state"), &what)?.ok_or_else(|| {
                format!(
                    "{what}: give its `state` ({}): it is evidence, and `lucky` counts for nothing.",
                    State::ALL.map(State::id).join(", ")
                )
            })?;
            let gap = parse_gap(data, Some(state), c.get("gap"), &what)?;
            let note = c.get("feedback").and_then(Value::as_str).unwrap_or("").trim().to_owned();
            if note.is_empty() && grade < 1. {
                return Err(format!("{what}: give `feedback` on what the work misses, tied to the criterion."));
            }
            inputs.push(CriterionInput { criterion: number, grade, state: Some(state), gap, note });
        }
        let text = read(vault, &a.path)?;
        if regrade {
            let next = assignment::regrade(&text, &inputs, Grader::Tutor)?;
            write(vault, vec![(a.path.clone(), next.clone())])?;
            let mut after = data.clone();
            after.assignments[ai] = Assignment::parse(&a.path, &next).ok_or("The assignment couldn't be read after re-grading.")?;
            after.refresh_measures();
            let score = after.assignments[ai].score().map(percent).unwrap_or_default();
            return Ok(format!(
                "Re-graded criteria {} of [[{}]]: its score is now {score}. Its reviews and redo stand; the measure reads the new grades.{}",
                list(&inputs.iter().map(|i| i.criterion).collect::<Vec<_>>()),
                a.title,
                measures_after(&after, &a.tests)
            ));
        }
        if feedback.trim().is_empty() && a.attempts.last().is_none_or(|t| t.feedback.is_empty()) {
            return Err(
                "Give the attempt's overall `feedback`: at the step the work stopped on, what to keep and what to look at next.".into()
            );
        }
        let graded = assignment::grade(
            data,
            ai,
            &text,
            &inputs,
            Grader::Tutor,
            &feedback,
            &Scheduler::default(),
            now(),
            chrono::Local::now().naive_local(),
            |p| read(vault, p),
        )?;
        let numbers = list(&inputs.iter().map(|i| i.criterion).collect::<Vec<_>>());
        if !graded.complete {
            write(vault, graded.files)?;
            return Ok(format!("Graded criteria {numbers} of [[{}]]. Still waiting: criteria {}.", a.title, list(&graded.waiting)));
        }
        let mut files = graded.files.clone();
        let finished = finish_lesson(vault, &graded.data, &mut files)?;
        write(vault, files)?;
        let score = graded.score.map(percent).unwrap_or_default();
        let skills: Vec<String> = graded
            .grades
            .iter()
            .map(|(g, next)| {
                format!(
                    "[[{}]] rated {}{}",
                    g.skill,
                    g.rating.label(),
                    learn::grading::next_words(next).map(|w| format!(", {w}")).unwrap_or_default()
                )
            })
            .collect();
        let redo = match &graded.redo {
            Some(r) => format!(
                " A cold redo is due {}{} (parts that failed their check or had help), in a fresh copy of the starter files.",
                r.due.format("%Y-%m-%d"),
                if r.parts.is_empty() { String::new() } else { format!(", parts {}", list(&r.parts)) }
            ),
            None => " Unaided with every check passing: no redo; it is done.".to_owned(),
        };
        let mut out = format!(
            "Graded criteria {numbers} of [[{}]]: every criterion is graded, so the attempt is scored and recorded once: {score}. {}.{redo}{}",
            a.title,
            skills.join("; "),
            measures_after(&graded.data, &a.tests)
        );
        if let Some(f) = finished {
            out.push_str(&format!("\n{f}"));
        }
        Ok(out)
    })
}

// ---- record_evidence ----

/// Words that only agree: "yes", "that makes sense", "got it".
fn agreement_only(text: &str) -> bool {
    const AGREE: [&str; 40] = [
        "yes",
        "yeah",
        "yep",
        "yup",
        "ok",
        "okay",
        "right",
        "sure",
        "agreed",
        "agree",
        "i",
        "got",
        "it",
        "makes",
        "make",
        "sense",
        "that",
        "this",
        "understood",
        "understand",
        "see",
        "true",
        "exactly",
        "correct",
        "thanks",
        "thank",
        "you",
        "cool",
        "great",
        "perfect",
        "nice",
        "sounds",
        "good",
        "now",
        "oh",
        "ah",
        "so",
        "totally",
        "mhm",
        "alright",
    ];
    let words: Vec<String> =
        text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_owned).collect();
    words.is_empty() || words.len() <= 8 && words.iter().all(|w| AGREE.contains(&w.as_str()))
}

fn normalized(text: &str) -> String {
    text.to_lowercase().replace(['“', '”', '"', '\'', '‘', '’', '`', '*', '_'], "").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The calling chat's learner messages (app events left out) and its
/// replies, when the call has a chat.
fn chat_texts(call: &Call, cx: &mut App) -> Option<(Vec<String>, Vec<String>)> {
    let chat = call.chat.as_ref()?;
    let hub = crate::chat::hub_of(&call.vault, chat, cx)?;
    let hub = hub.read(cx);
    let state = hub.service.engine().thread(chat)?;
    let (mut learner, mut tutor) = (Vec::new(), Vec::new());
    for m in &state.record.messages {
        match m.role {
            chat_model::Role::User if !m.text.trim_start().starts_with("<learn_event") => learner.push(m.text.clone()),
            chat_model::Role::Assistant => tutor.push(m.text.clone()),
            _ => {}
        }
    }
    Some((learner, tutor))
}

fn record_evidence(call: Call, cx: &mut App) -> Task<ToolResult> {
    let transcript = chat_texts(&call, cx);
    let args = call.args.value();
    with_lesson(&call, cx, move |vault, data, t| {
        if !t.is_tutor {
            return Err("Only the lesson's tutor records evidence from conversation.".into());
        }
        const KEYS: [&str; 8] = ["skill", "grade", "kind", "assistance", "difficulty", "note", "quote", "lesson"];
        unknown_keys(&args, &KEYS, "record_evidence", "docs/learn-course-design.md, \"Evidence from conversation\"")?;
        let text_of = |k: &str| args.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        let skill = text_of("skill").ok_or("Give the `skill` the evidence is about.")?;
        let si = skill_index(data, &skill)?;
        let note = text_of("note").ok_or("Refused: the `note` is empty. Say what the learner produced and what it shows (\"explained why C[X] is (32, 3, 2) unprompted\").")?;
        let quote = text_of("quote").ok_or("Refused: give the learner's own words or work in `quote`, verbatim: evidence is what the learner produced, never agreement with you.")?;
        if agreement_only(&quote) || agreement_only(&note) {
            return Err("Refused: that is agreement (\"yes\", \"that makes sense\"), not something the learner produced. Record evidence when they explain, predict, derive or fix something themselves; offer a check otherwise.".into());
        }
        if let Some((learner, tutor)) = &transcript {
            let q = normalized(&quote);
            let in_learner = learner.iter().any(|m| normalized(m).contains(&q));
            let in_tutor = tutor.iter().any(|m| normalized(m).contains(&q));
            if in_tutor && !in_learner {
                return Err("Refused: the quote is from your own messages, not the learner's. Evidence is what the learner produced; quote their words.".into());
            }
        }
        let grade =
            args.get("grade").and_then(Value::as_f64).filter(|g| (0. ..=1.).contains(g)).ok_or("`grade` is a number from 0 to 1.")? as f32;
        let assist = match text_of("assistance") {
            None => Assist::Unaided,
            Some(a) => Assist::parse(&a).ok_or_else(|| format!("`assistance` is unaided, hinted or post-explanation, not {a}."))?,
        };
        let difficulty = match args.get("difficulty") {
            None | Some(Value::Null) => 3,
            Some(v) => v
                .as_u64()
                .filter(|d| (1..=5).contains(d))
                .ok_or("`difficulty` is 1 (easy) to 5 (hard), relative to the skill's objective.")? as u8,
        };
        let kind = text_of("kind").unwrap_or_else(|| "written".into());
        let quoted: String = quote.chars().take(240).collect();
        let entry = evidence::Entry {
            when: None,
            skill: data.atoms[si].title.clone(),
            grade,
            kind: kind.replace('·', ","),
            assist,
            difficulty,
            note: format!("{note} — “{quoted}”"),
            link: None,
        };
        let line = evidence::entry_line(chrono::Local::now().naive_local(), &entry);
        let path = evidence::path(&data.lesson.folder);
        let text = evidence::append_entry(data.evidence_note.as_deref(), &data.lesson.title, &line);
        let mut after = data.clone();
        after.evidence = evidence::parse(&text);
        after.evidence_note = Some(text.clone());
        after.refresh_measures();
        write(vault, vec![(path.clone(), text)])?;
        let weight = if assist == Assist::PostExplanation {
            " (post-explanation: it counts for nothing in the measure, but stays in the history)"
        } else {
            ""
        };
        Ok(format!(
            "Recorded in [[{}]]: [[{}]] grade {grade} · {kind} · {} · difficulty {difficulty}{weight}. It counts as one written answer. [[{}]]: {}.",
            path.trim_end_matches(".md"),
            entry.skill,
            assist.id(),
            entry.skill,
            measure_words(&after, &Scheduler::default(), si, now())
        ))
    })
}

// ---- record_help ----

fn record_help(call: Call, cx: &mut App) -> Task<ToolResult> {
    let args = call.args.value();
    with_lesson(&call, cx, move |vault, data, t| {
        if !t.is_tutor {
            return Err("Only the lesson's tutor records the help it gives.".into());
        }
        const KEYS: [&str; 7] = ["kind", "text", "why", "skill", "assignment", "part", "lesson"];
        unknown_keys(&args, &KEYS, "record_help", "docs/learn-course-design.md, \"Help\"")?;
        let text_of = |k: &str| args.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        let kinds = HelpKind::ALL.map(HelpKind::id).join(", ");
        let kind_text = text_of("kind").ok_or_else(|| format!("Give the help's `kind`: {kinds}."))?;
        let kind = HelpKind::ALL
            .into_iter()
            .find(|k| k.id() == kind_text.to_lowercase().replace(['-', '_'], " "))
            .ok_or_else(|| format!("`kind` is one of {kinds}, not {kind_text} (docs/learn-course-design.md, \"Help\")."))?;
        let help = text_of("text").ok_or("Give the help's `text`: what you said or showed, in a line or two.")?;
        let label = match text_of("why") {
            Some(why) => {
                format!("{} ({})", kind.id(), why.replace(['(', ')', ':', '·'], " ").split_whitespace().collect::<Vec<_>>().join(" "))
            }
            None => kind.id().to_owned(),
        };
        let effect = match kind.assist() {
            Assist::PostExplanation => "post-explanation (it proves nothing about doing it alone)",
            _ => "hinted (half weight)",
        };
        if let Some(name) = text_of("assignment") {
            let ai = data.assignment_named(&link_name(&name)).ok_or_else(|| format!("No assignment named {name} in this lesson."))?;
            let a = &data.assignments[ai];
            let part = args.get("part").and_then(Value::as_u64).ok_or_else(|| {
                format!(
                    "Help in an assignment is on a part: give `part` (its parts: {}).",
                    list(&a.parts.iter().map(|p| p.number).collect::<Vec<_>>())
                )
            })? as usize;
            let text = assignment::record_help(&read(vault, &a.path)?, now(), part, &label, &help)?;
            write(vault, vec![(a.path.clone(), text)])?;
            let skills = a.part(part).map(|p| p.skills.iter().map(|s| link(s)).collect::<Vec<_>>().join(", ")).unwrap_or_default();
            return Ok(format!(
                "Recorded {label} on part {part} of [[{}]]: its criteria on {skills} now count as {effect} for this attempt.",
                a.title
            ));
        }
        let skill = text_of("skill").ok_or("Give the `skill` the help was about, or the `assignment` and `part` it was given on.")?;
        let si = skill_index(data, &skill)?;
        let line = evidence::help_line(chrono::Local::now().naive_local(), &data.atoms[si].title, &label, &help, None);
        let path = evidence::path(&data.lesson.folder);
        let text = evidence::append_help(data.evidence_note.as_deref(), &data.lesson.title, &line);
        write(vault, vec![(path.clone(), text)])?;
        Ok(format!(
            "Recorded {label} on [[{}]] in [[{}]]. When the skill next has an unaided success, this help shows before it in its history.",
            data.atoms[si].title,
            path.trim_end_matches(".md")
        ))
    })
}

// ---- record_decision ----

const DECISION_DOC: &str = "docs/learn-pipeline.md, \"Deciding after a quiz\"; docs/learn-course-design.md, \"Course adjustment\"";

/// A decision's working copy of the files it changes: each path's text
/// after the changes so far (`None`: removed), read from disk first.
struct Work<'a> {
    vault: &'a Path,
    files: Vec<(String, Option<String>, String)>,
}

impl Work<'_> {
    fn get(&mut self, path: &str) -> Result<Option<String>, String> {
        if let Some((_, text, _)) = self.files.iter().find(|(p, _, _)| p == path) {
            return Ok(text.clone());
        }
        match std::fs::read_to_string(self.vault.join(path)) {
            Ok(t) => Ok(Some(t)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("Couldn't read {path}: {e}")),
        }
    }

    fn set(&mut self, path: &str, text: Option<String>, what: &str) {
        match self.files.iter_mut().find(|(p, _, _)| p == path) {
            Some(entry) => {
                entry.1 = text;
                if !entry.2.contains(what) {
                    entry.2 = format!("{}, {what}", entry.2);
                }
            }
            None => self.files.push((path.to_owned(), text, what.to_owned())),
        }
    }
}

fn record_decision(call: Call, cx: &mut App) -> Task<ToolResult> {
    let args = call.args.value();
    let store = crate::chat::Space::Learn.store_root();
    with_library(&call, cx, move |vault, library, data, t| {
        if !t.is_tutor {
            return Err("Only the lesson's tutor records decisions.".into());
        }
        const KEYS: [&str; 6] = ["title", "analysis", "states", "moves", "changes", "lesson"];
        unknown_keys(&args, &KEYS, "record_decision", DECISION_DOC)?;
        let text_of = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        // The draft: title, analysis, states, moves with their plans.
        let mut draft = Draft {
            title: text_of(&args, "title").unwrap_or_default(),
            analysis: text_of(&args, "analysis").unwrap_or_default(),
            ..Default::default()
        };
        for s in args.get("states").and_then(Value::as_array).into_iter().flatten() {
            unknown_keys(s, &["answer", "state", "gap", "note"], "A state", DECISION_DOC)?;
            let answer = text_of(s, "answer").ok_or("Each state names its `answer` (\"Question 3\", \"criterion 2\", \"in the chat\").")?;
            let state = parse_state(s.get("state"), &answer)?.ok_or_else(|| format!("{answer}: give its `state`."))?;
            let mut line = format!("{answer} · {}", state.id());
            if let Some(gap) = text_of(s, "gap") {
                line.push_str(&format!(" · gap: {}", link(&link_name(&gap))));
            }
            if let Some(note) = text_of(s, "note") {
                line.push_str(&format!(" · \"{}\"", note.replace('"', "'")));
            }
            draft.states.push(line);
        }
        for m in args.get("moves").and_then(Value::as_array).into_iter().flatten() {
            unknown_keys(m, &["move", "plan"], "A move", DECISION_DOC)?;
            draft.moves.push((text_of(m, "move").unwrap_or_default(), text_of(m, "plan").unwrap_or_default()));
        }
        let problems = decision::problems(&draft);
        if !problems.is_empty() {
            return Err(problems.join("\n"));
        }
        let made = |m: &str| draft.moves.iter().any(|(id, _)| id == m);
        let changes = args.get("changes").cloned().unwrap_or(Value::Null);
        const CHANGE_KEYS: [&str; 6] = ["atoms", "sequence", "retire", "assignments", "grading", "keep"];
        unknown_keys(&changes, &CHANGE_KEYS, "`changes`", DECISION_DOC)?;
        // Which move each kind of change belongs to.
        let needs = |key: &str, moves: &[&str]| -> Result<(), String> {
            if changes.get(key).is_some_and(|v| !v.is_null()) && !moves.iter().any(|m| made(m)) {
                return Err(format!(
                    "`changes.{key}` belongs to the move{} {}: add it to `moves` with its plan.",
                    if moves.len() == 1 { "" } else { "s" },
                    moves.join(" or ")
                ));
            }
            Ok(())
        };
        needs("atoms", &["add_atom", "split_atom", "change_content"])?;
        needs("sequence", &["reorder", "add_atom", "split_atom"])?;
        needs("retire", &["retire_atom", "split_atom"])?;
        needs("assignments", &["assign"])?;
        needs("grading", &["reweight"])?;
        for (m, key) in [("reorder", "sequence"), ("reweight", "grading"), ("retire_atom", "retire")] {
            if made(m) && changes.get(key).is_none_or(Value::is_null) {
                return Err(format!("`{m}` changes the plan: give `changes.{key}`."));
            }
        }
        let mut work = Work { vault, files: Vec::new() };
        let folder = data.lesson.folder.clone();
        let lesson_path = data.lesson.path.clone();
        // Atoms and the sequence, as write_atoms writes them.
        let atoms = changes.get("atoms").and_then(Value::as_array).cloned().unwrap_or_default();
        let sequence: Option<Vec<String>> =
            changes.get("sequence").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(link_name).collect());
        if !atoms.is_empty() || sequence.is_some() {
            let (files, done, _) = atom_files(vault, library, data, &atoms, sequence)?;
            for ((path, text), what) in files.into_iter().zip(done) {
                work.set(&path, Some(text), &what.replace("[[", "").replace("]]", ""));
            }
        }
        // Retired atoms: set aside as known, or dropped (the note removed); out of the sequence.
        let mut dropped_names: Vec<String> = Vec::new();
        for r in changes.get("retire").and_then(Value::as_array).into_iter().flatten() {
            unknown_keys(r, &["atom", "as"], "A retirement", DECISION_DOC)?;
            let name =
                text_of(r, "atom").map(|n| link_name(&n)).ok_or("Each retirement names its `atom` (a skill, memory or assignment).")?;
            let how = text_of(r, "as").unwrap_or_else(|| "dropped".into());
            if !["known", "dropped"].contains(&how.as_str()) {
                return Err(format!(
                    "{name}: `as` is known (set aside, as \"I already know this\" does) or dropped (removed from the plan), not {how}."
                ));
            }
            if let Some(ai) = data.atom_named(&name) {
                let atom = &data.atoms[ai];
                if how == "known" {
                    if atom.kind != Kind::Skill {
                        return Err(format!("{name} is a memory: a memory can only be dropped."));
                    }
                    let text = work.get(&atom.path)?.ok_or_else(|| format!("{name}'s note is gone."))?;
                    work.set(&atom.path, Some(props::set(&text, &[("skipped", props::time_value(now()))])?), "set aside as known");
                } else if let Some(card) = &atom.card {
                    // A deck card: its section leaves the deck (every review of it).
                    let text = work.get(&card.deck)?.ok_or_else(|| format!("{name}'s deck is gone."))?;
                    if let Some(text) = learn::deck::without_card(&text, &card.id) {
                        work.set(&card.deck, Some(text), "card dropped");
                    }
                } else {
                    work.set(&atom.path, None, "dropped");
                }
                dropped_names.push(atom.title.clone());
            } else if let Some(ai) = data.assignment_named(&name) {
                if how == "known" {
                    return Err(format!("{name} is an assignment: it can only be dropped (or shortened with `assign`)."));
                }
                work.set(&data.assignments[ai].path, None, "assignment dropped");
            } else {
                return Err(format!("{name} isn't an atom or assignment of this lesson."));
            }
        }
        if !dropped_names.is_empty() {
            let text = work.get(&lesson_path)?.ok_or("The lesson's note is gone.")?;
            let lesson = learn::lesson::Lesson::parse(&lesson_path, &text).ok_or("The lesson's note couldn't be read.")?;
            if lesson.sequence.iter().any(|s| dropped_names.iter().any(|d| same_name(d, s))) {
                let kept: Vec<String> =
                    lesson.sequence.iter().filter(|s| !dropped_names.iter().any(|d| same_name(d, s))).map(|s| link(s)).collect();
                work.set(
                    &lesson_path,
                    Some(props::set(&text, &[("sequence", PropertyValue::List(kept))])?),
                    "retired atoms out of the sequence",
                );
            }
        }
        // Assignments: a redo moved or shortened, help, capstone, minutes.
        for c in changes.get("assignments").and_then(Value::as_array).into_iter().flatten() {
            unknown_keys(c, &["assignment", "redo", "help", "capstone", "minutes"], "An assignment change", DECISION_DOC)?;
            let name = text_of(c, "assignment").map(|n| link_name(&n)).ok_or("Each assignment change names its `assignment`.")?;
            let ai = data.assignment_named(&name).ok_or_else(|| format!("No assignment named {name} in this lesson."))?;
            let a = &data.assignments[ai];
            let mut text = work.get(&a.path)?.ok_or_else(|| format!("{name}'s note is gone."))?;
            let mut what = Vec::new();
            let mut set: Vec<(&str, PropertyValue)> = Vec::new();
            if let Some(h) = text_of(c, "help") {
                if !["hints", "hints-only"].contains(&h.as_str()) {
                    return Err(format!("{name}: `help` is hints or hints-only, not {h}."));
                }
                set.push(("help", PropertyValue::Text(h.clone())));
                what.push(format!("help {h}"));
            }
            if let Some(b) = c.get("capstone").and_then(Value::as_bool) {
                set.push(("capstone", PropertyValue::Bool(b)));
                what.push(if b { "made the capstone".into() } else { "no longer the capstone".into() });
            }
            if let Some(m) = c.get("minutes").and_then(Value::as_f64) {
                set.push(("minutes", PropertyValue::Number(m.round())));
                what.push(format!("{} min", m.round()));
            }
            if !set.is_empty() {
                text = props::set(&text, &set)?;
            }
            match c.get("redo") {
                None => {}
                Some(Value::Null) => {
                    text = with_md_section(&text, "Redo", None);
                    what.push("redo removed".into());
                }
                Some(r) => {
                    unknown_keys(r, &["due", "parts"], "A redo", DECISION_DOC)?;
                    let due = text_of(r, "due").ok_or_else(|| format!("{name}: a redo has its `due` date (YYYY-MM-DD)."))?;
                    let due = chrono::NaiveDate::parse_from_str(&due, "%Y-%m-%d")
                        .map_err(|_| format!("{name}: the redo's `due` is a date as YYYY-MM-DD, not {due}."))?;
                    let parts: Vec<usize> = r
                        .get("parts")
                        .and_then(Value::as_array)
                        .map(|p| p.iter().filter_map(Value::as_u64).map(|n| n as usize).collect())
                        .unwrap_or_default();
                    if let Some(bad) = parts.iter().find(|&&n| a.part(n).is_none()) {
                        return Err(format!(
                            "{name} has no part {bad} (its parts: {}).",
                            list(&a.parts.iter().map(|p| p.number).collect::<Vec<_>>())
                        ));
                    }
                    let mut section = format!("## Redo\n\n- due: {}\n", due.format("%Y-%m-%d"));
                    if !parts.is_empty() {
                        section.push_str(&format!("- parts: {}\n", list(&parts)));
                    }
                    text = with_md_section(&text, "Redo", Some(&section));
                    if a.status == assignment::Status::Done {
                        text = props::set(&text, &[("status", PropertyValue::Text(assignment::Status::Graded.id().into()))])?;
                    }
                    what.push(format!(
                        "redo due {}{}",
                        due.format("%Y-%m-%d"),
                        if parts.is_empty() { String::new() } else { format!(" (parts {})", list(&parts)) }
                    ));
                }
            }
            if what.is_empty() {
                return Err(format!("{name}: say what changes (`redo`, `help`, `capstone` or `minutes`)."));
            }
            work.set(&a.path, Some(text), &what.join(", "));
        }
        // The grading breakdown.
        if let Some(parts) = changes.get("grading").and_then(Value::as_array) {
            let mut grading = Vec::new();
            for p in parts {
                unknown_keys(p, &["part", "weight", "required"], "A grading part", "docs/learn-course-design.md, section 6")?;
                let id = text_of(p, "part").unwrap_or_default();
                let part = GradePart::parse(&id)
                    .ok_or_else(|| format!("A grading part is one of {}, not {id}.", GradePart::ALL.map(GradePart::id).join(", ")))?;
                let weight = p
                    .get("weight")
                    .and_then(Value::as_f64)
                    .filter(|w| w.is_finite() && *w > 0.)
                    .ok_or_else(|| format!("{id}: `weight` is a number above 0 (the weights are scaled to 1)."))?
                    as f32;
                grading.push(GradingPart { part, weight, required: p.get("required").and_then(Value::as_bool).unwrap_or(false) });
            }
            if grading.is_empty() {
                return Err("`changes.grading` lists the parts with their weights.".into());
            }
            let text = work.get(&lesson_path)?.ok_or("The lesson's note is gone.")?;
            work.set(
                &lesson_path,
                Some(props::set_raw(&text, "grading", &learn::lesson::grading_yaml(&grading))?),
                "the grading breakdown",
            );
        }
        // Files kept before follow-up work (an explainer's repair section).
        let mut keep = Vec::new();
        for k in strings(changes.get("keep")) {
            let rel =
                k.trim().trim_start_matches("[[").trim_end_matches("]]").split('|').next().unwrap_or("").trim_start_matches('/').to_owned();
            let path = if rel.starts_with(&format!("{folder}/")) { rel } else { format!("{folder}/{rel}") };
            if !vault.join(&path).is_file() {
                return Err(format!("`keep`: {k} isn't a file of the lesson (a path in its folder, such as Content/<Skill>.html)."));
            }
            keep.push(path);
        }
        let mut edits: Vec<Edit> = work
            .files
            .into_iter()
            .map(|(path, text, what)| Edit { path, text: text.map_or(EditText::Delete, EditText::Write), what })
            .collect();
        for path in keep {
            if !edits.iter().any(|e| e.path == path) {
                edits.push(Edit { path, text: EditText::Keep, what: "kept before follow-up work".into() });
            }
        }
        let (recorded, written) = decision::record(vault, &store, &folder, &data.lesson.title, &draft, &edits, now())?;
        crate::index::of(vault).touched(written.clone());
        let changed: Vec<String> = recorded
            .changes
            .iter()
            .map(|c| format!("{} ({})", c.path.strip_prefix(&format!("{folder}/")).unwrap_or(&c.path), c.what))
            .collect();
        let mut out = format!(
            "Recorded the decision {} in [[{}]]: moves {}.",
            recorded.id,
            decision::path(&folder).trim_end_matches(".md"),
            recorded.moves.join(", ")
        );
        if changed.is_empty() {
            out.push_str(" It changes no files itself; carry out its plans (agents, re-checks) now.");
        } else {
            out.push_str(&format!(
                " Changed: {}. The learner can undo it in the Progress panel's Decisions; snapshots of what it replaced are kept.",
                changed.join("; ")
            ));
        }
        Ok(out)
    })
}

// ---- check_explainer ----

/// Checks an explainer against the explainer format, after putting the
/// format's runtime beside it.
fn check_explainer(call: Call, cx: &mut App) -> Task<ToolResult> {
    let file = match call.args.required("file") {
        Ok(f) => f,
        Err(e) => return ready(Err(e)),
    };
    with_lesson(&call, cx, move |vault, data, _| {
        let name = link_name(&file);
        let folder = data.lesson.path.rsplit_once('/').map_or("", |(f, _)| f).to_string();
        let path = if name.contains('/') { name.clone() } else { format!("{}/{name}", learn::content_folder(&folder)) };
        let html = read(vault, &path)?;
        if let Some(parent) = vault.join(&path).parent() {
            learn::explainer::install_runtime(parent).map_err(|e| format!("Couldn't put the format's runtime beside {path}: {e}"))?;
        }
        let components = learn::explainer::uses_components(&html)
            .then(|| vault.join(&path).parent().map(|p| p.join(learn::explainer::COMPONENTS_FILE)))
            .flatten()
            .and_then(|p| std::fs::read_to_string(p).ok());
        let mut problems = learn::explainer::check_with(&html, components.as_deref());
        // Wiki links resolve as a note's do.
        let index = crate::index::of(vault);
        for target in learn::explainer::wiki_links(&html) {
            if let Err(error) = index.link(&path, &target) {
                problems.push(format!(
                    "[[{target}]]: {}",
                    if error.code == "NOT_FOUND" { "matches no note in the vault".to_string() } else { error.message }
                ));
            }
        }
        if problems.is_empty() {
            return Ok(format!("{path}: no problems. The figures' own errors show only when it runs: look at it with view_explainer."));
        }
        let mut out =
            format!("{path}: {} problem{} with the explainer format:\n", problems.len(), if problems.len() == 1 { "" } else { "s" });
        for p in problems {
            out.push_str(&format!("- {p}\n"));
        }
        Ok(out)
    })
}

// ---- view_explainer, explainer_figure ----

/// The explainer a call names, as a vault path: a file in the lesson's
/// Content folder, or a vault path.
fn explainer_path(call: &Call, cx: &mut App) -> Task<Result<String, String>> {
    let file = call.args.required("file");
    let t = target(call, cx);
    cx.background_spawn(async move {
        let file = file?;
        // A vault path, folders and all (`link_name` keeps only the file's name).
        let path = learn::props::link_target(&file);
        if path.contains('/') {
            return Ok(path);
        }
        let name = link_name(&file);
        let library = Library::scan(&t.vault, today());
        let data = lesson(&library, &t)?;
        let folder = data.lesson.path.rsplit_once('/').map_or("", |(f, _)| f).to_string();
        Ok(format!("{}/{name}", learn::content_folder(&folder)))
    })
}

fn view_explainer(call: Call, cx: &mut App) -> Task<ToolResult> {
    let path = explainer_path(&call, cx);
    crate::learn::explainer::agent::view(call, path, cx)
}

fn explainer_figure(call: Call, cx: &mut App) -> Task<ToolResult> {
    let path = explainer_path(&call, cx);
    crate::learn::explainer::agent::figure(call, path, cx)
}

// ---- the catalogue ----

fn lesson_arg() -> Value {
    string("The lesson (its note's path or title). Leave it out to use your own lesson.")
}

fn state_schema() -> Value {
    json!({ "type": "string", "enum": State::ALL.map(State::id), "description": "The answer's state: sound (right, reasoning matches), lucky (right, a guess: counts for nothing), slip (wrong, the method shown), misconception, gap (a missing prerequisite, named in `gap`), confused (no method)." })
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "lesson_status",
            category: Category::Learn,
            effect: Effect::Reads,
            description: "Your lesson as it stands: stage, status, model, goal and limits; its grade (each part's score, weight and share, what holds it back, finished or not) and its next step; every skill in order (in a course of more than 40, those begun and the next 20; `skill_offset` and `skill_limit` page through the rest, as a REST list's offset and limit) with its measure (estimate with its low and high ends, passed, mastered, needs more evidence, placed, held), the occasions in its full measure, the help that preceded its unaided successes, a no-progress warning, its content, kind and confusable skills; memories; assignments (status, attempt, score, waiting, redo due); tests (re-checks with their targets); question pools; today's queue; and recent decisions. The measure is docs/learn-course-design.md, section 3.",
            schema: || {
                (
                    json!({ "lesson": lesson_arg(), "skill_offset": integer("List skills from this one, in the lesson's order (from 1), as a page.", 1), "skill_limit": integer("How many skills to list (a page; 40 by default with skill_offset).", 1) }),
                    &[],
                )
            },
            title: |_, running| (if running { "Reading the lesson" } else { "Read the lesson" }).into(),
            run: lesson_status,
        },
        Tool {
            name: "set_stage",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "Tutor only: moves the lesson to a stage of its making (goal, clarify, research, sources, ingest, curriculum, questions, diagnostic (the first placement), rebuild (a course adjustment), teaching), with a one-line summary the learner sees.",
            schema: || {
                (
                    json!({ "stage": { "type": "string", "enum": Stage::ALL.map(Stage::id), "description": "The stage now beginning." }, "summary": string("One line: what is happening in it."), "lesson": lesson_arg() }),
                    &["stage", "summary"],
                )
            },
            title: |args, _| format!("Stage: {}", args.show("stage")),
            run: set_stage,
        },
        Tool {
            name: "start_agent",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "Tutor only: starts one of the lesson's agents (a chat of yours with its role's instructions, on the lesson's model) with a task. It runs in the background and its end wakes you with its report; don't wait for it or poll it. The task must carry everything it needs: what to do, which atoms, assignments and files, what is known about the learner. At most six run at once.",
            schema: || {
                let roles: Vec<&str> = pipeline::ROLES.iter().filter(|r| r.id != pipeline::TUTOR).map(|r| r.id).collect();
                (
                    json!({ "role": { "type": "string", "enum": roles, "description": "researcher, librarian, curriculum, question-researcher, assignment-builder, question-verifier, quiz-writer, explainer, reviewer-correctness or reviewer-experience." }, "task": string("The agent's task, complete in itself."), "title": string("A short title for its chat.") }),
                    &["role", "task"],
                )
            },
            title: |args, running| format!("{} the {}", if running { "Starting" } else { "Started" }, args.show("role")),
            run: start_agent,
        },
        Tool {
            name: "write_atoms",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "Creates or updates skill atoms in the lesson (Atoms/Skills) and sets its sequence; memories are deck cards, written with write_deck (a memory in its own note, from before decks, can still be updated here). An atom named like an existing one is updated (only the fields given change); otherwise it is created: a skill needs `bloom` and a `description` of what mastery looks like; A skill can also have `content` (what it is learned from, in order: each item a video, reading, code-along, audio or explainer with its source and range, as docs/learn-course-design.md section 1 specifies; replaces the list), `knowledge` (concept: an attempt comes first; procedure: a worked example), `confusable` (skills of this lesson mixed with it in re-checks) and `same_as` (the same skill in another lesson). `requires` lists atoms of this lesson (or created in the same call). Without `sequence`, new atoms join the sequence's end. Search with find_atoms first. Never sets FSRS fields.",
            schema: || {
                let content = json!({ "type": "object", "properties": {
                    "kind": { "type": "string", "enum": ContentKind::ALL.map(ContentKind::id) },
                    "source": string("A web address (a video with its start time) or a vault [[link]]: a PDF, a transcript, an explainer (\"[[Skill.html]]\")."),
                    "range": string("Pages, sections or timestamps, as precise as the content map's (\"§5.5, pp. 255–260\", \"01:48–32:17\")."),
                    "minutes": { "type": "number", "minimum": 0 },
                    "how": string("How to engage: read, watch, code along, listen."),
                    "before": string("A prediction or attempt to write before starting (a concept's first item holds the attempt)."),
                    "purpose": { "type": "string", "enum": Purpose::ALL.map(Purpose::id), "description": "An explainer's purpose." }
                }, "required": ["kind", "source"], "additionalProperties": false });
                let atom = json!({ "type": "object", "properties": {
                    "kind": { "type": "string", "enum": ["skill", "memory"], "description": "For a new atom." },
                    "title": string("The atom's name (its file name): for a skill, a Bloom-style action and its concept."),
                    "bloom": { "type": "string", "enum": ["remember", "understand", "apply", "analyze", "evaluate", "create"], "description": "A skill's Bloom level." },
                    "description": string("A skill's description: what mastering it looks like."),
                    "question": string("A memory's question."),
                    "answer": string("A memory's answer."),
                    "requires": { "type": "array", "items": { "type": "string" }, "description": "The atoms it builds on, by name (replaces the list). A memory's must include its skill." },
                    "explainer": string("A skill's explainer file name in Content/ (\"Apply the chain rule.html\") or vault path (older form of a one-explainer `content`)."),
                    "content": { "type": "array", "items": content, "description": "A skill's content, in the order it is studied (replaces the list): sources first, explainers where the plan needs them." },
                    "knowledge": { "type": "string", "enum": ["concept", "procedure"], "description": "A skill's kind: a concept starts with an attempt, a procedure with a worked example." },
                    "framing": { "type": "string", "description": "A skill's study-step opening: two or three sentences on why it matters now and what to look for in its content (shown above the content). Empty clears it." },
                    "confusable": { "type": "array", "items": { "type": "string" }, "description": "Skills of this lesson easily confused with it (replaces the list)." },
                    "same_as": { "type": "array", "items": { "type": "string" }, "description": "The same skill in other lessons, by name (replaces the list)." }
                }, "required": ["title"], "additionalProperties": false });
                (
                    json!({ "atoms": { "type": "array", "items": atom, "description": "Atoms to create or update." }, "sequence": { "type": "array", "items": { "type": "string" }, "description": "The lesson's full learning order, by atom name (replaces it)." }, "lesson": lesson_arg() }),
                    &[],
                )
            },
            title: |args, running| {
                let n = args.get("atoms").and_then(Value::as_array).map_or(0, Vec::len);
                format!("{} {n} atom{}", if running { "Writing" } else { "Wrote" }, if n == 1 { "" } else { "s" })
            },
            run: write_atoms,
        },
        Tool {
            name: "write_deck",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "Creates or updates a memory deck (Atoms/Decks/<deck>.md): flashcards, many to a note, after Anki's note types (docs/learn-language-courses.md, section 1). A deck has `fields`, and `reviews`, each a way its cards are reviewed: `front` and `back` name fields, `kind` is flip (default), type (the learner types the answer) or cloze (Anki's {{c1::…}} gaps in the front field). With no `reviews` a deck has one, recall: the `question` field (else the heading) on the front, `answer` (else the card's text) on the back. Each review of each card is scheduled on its own, one stage at a time (the first review, then the rest once it has 3 days' stability; `stroke` after `production`). A card has a `heading` (its name, unique in the lesson), `fields` ({name: text}: short one-line values become properties, longer ones `###` sections; Markdown and math allowed), optional `text`, and its skill in `requires` unless the deck's `requires` names it (a card joins the reviews once its skill is begun), or where it is taught, `taught_in`, its own or the deck's (it joins once the learner is past that place, with a first look). A word's `senses` list the senses taught so far; a later deck adds one by referencing the card (`ref`, its id) with that sense: one card per word in the vault, never a copy. Audio: the `audio` field is the card's clip, a vault path or wiki link to an mp3, m4a, aac, wav, aiff or flac file (\"[[Audio/Lesson 1/私.mp3]]\"; Anki's [sound:私.mp3] is read too), resolved from the deck's folder or a folder above it, the vault root, then by file name; list `audio` on a review's side (`back: [reading, meaning, audio]`, or `front: [audio]` for a listening review) and it plays there and on the first look; audio embedded in a field (![[x.mp3]]) plays too. A clip not in the vault is written and reported. A card named by its `id` or `heading` is updated (only the fields given change). Search with find_atoms first.",
            schema: || {
                let review = json!({ "type": "object", "properties": {
                    "name": string("The review's name: recognition, production, recall."),
                    "kind": string("flip (default), type or cloze; or a kind the deck's `pack` adds (its guide names them)."),
                    "front": { "type": "array", "items": { "type": "string" }, "description": "Fields on the front, in order." },
                    "back": { "type": "array", "items": { "type": "string" }, "description": "Fields on the back, in order." }
                }, "required": ["name", "front"], "additionalProperties": false });
                let card = json!({ "type": "object", "properties": {
                    "id": string("The card's id, to update it (it is made from the heading when new)."),
                    "heading": string("The card's name: the word, term or fact (unique in the lesson)."),
                    "fields": { "type": "object", "description": "Field name → text (\"question\", \"answer\", \"reading\", \"meaning\", \"audio\": \"[[Audio/私.mp3]]\"); an empty text removes the field." },
                    "text": string("Text under the heading, before its fields (a note on the card)."),
                    "requires": { "type": "array", "items": { "type": "string" }, "description": "The skills it belongs to (replaces the list); the deck's when left out." },
                    "taught_in": string("Where it is taught, if not the deck's place: [[Book.pdf#page=74]], [[Explainer.html#section-id]], a video address with &t=."),
                    "senses": { "type": "array", "items": { "type": "object", "properties": { "sense": { "type": ["string", "integer"] }, "gloss": { "type": "string" }, "example": { "type": "string" }, "taught_in": { "type": "string" } }, "additionalProperties": false }, "description": "The senses taught so far, in the order taught (replaces the list): the dictionary's sense number, its gloss, an example sentence, and where it is taught (a later place than the card's gets its own review first)." },
                    "needs_sense": { "type": "boolean", "description": "Marks a card whose sense isn't matched yet (Needs a sense)." },
                    "ref": string("Instead of a card: a card of another deck by its id, referenced here (## [[id]]): it counts in this lesson too, and `senses` and `taught_in` add the senses this deck teaches.")
                }, "additionalProperties": false });
                (
                    json!({
                        "deck": string("The deck's name (its note's title): \"Unit 3 memories\", \"Lesson 4 vocabulary\"."),
                        "requires": { "type": "array", "items": { "type": "string" }, "description": "Skills every card waits for, unless a card names its own (replaces the list)." },
                        "fields": { "type": "array", "items": { "type": "string" }, "description": "The deck's field names (replaces the list)." },
                        "reviews": { "type": "array", "items": review, "description": "How its cards are reviewed (replaces the list)." },
                        "cards": { "type": "array", "items": card, "description": "Cards to add or update." },
                        "taught_in": string("Where its cards are taught (a card's own overrides): [[Book.pdf#page=74]], [[Explainer.html#section-id]], a video address with &t=. A card with a place joins the reviews once the learner is past it (an explainer read past that section, else the content item marked done)."),
                        "pack": string("The subject's pack the deck uses (`pack: <id>`): its review kinds, field renderers and dictionary ids. Follow its guide (lesson_status shows it)."),
                        "lesson": lesson_arg()
                    }),
                    &["deck"],
                )
            },
            title: |args, running| {
                let n = args.get("cards").and_then(Value::as_array).map_or(0, Vec::len);
                format!("{} {n} card{} in {}", if running { "Writing" } else { "Wrote" }, if n == 1 { "" } else { "s" }, args.show("deck"))
            },
            run: write_deck,
        },
        Tool {
            name: "set_limits",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "Tutor only, and only when the learner asks (never on your own; when the queue shows a strain, propose a change and let them decide): sets the learner's daily limits and card stages, after Anki's deck options (New cards/day, Maximum reviews/day, per deck). `scope` is lesson (default: the lesson's new_per_day and reviews_per_day, its review_limits and stages), all lessons (new_per_day, reviews_per_day and autoplay_audio across every lesson, in Learning/Settings.md), or a deck by name (its review_limits and stages). `autoplay_audio` (all lessons): whether a card's audio plays by itself on its first look, with the answer, and on a front that has a clip (default true). `review_limits` caps one review a day by its name or kind ({review: \"stroke\", new_per_day: 5}); `stages` says when a card's review starts: after: \"start\", another review (\"recognition\", at `stability` days, 3 by default), or a place (\"[[Book.pdf#page=80]]\"); review \"sense\" sets when a new sense joins. null puts a value back to its default. `reason` (one line: what the learner asked) goes in the lesson's log; the learner sees each value as set by the tutor. docs/learn-language-courses.md, \"Limits are settings\".",
            schema: || {
                let count =
                    || json!({ "type": ["integer", "null"], "minimum": 0, "description": "A whole number, or null for the default." });
                let review_limit = json!({ "type": "object", "properties": { "review": string("The review's name or kind: recognition, production, stroke."), "new_per_day": count(), "reviews_per_day": count() }, "required": ["review"], "additionalProperties": false });
                let stage = json!({ "type": "object", "properties": { "review": string("The review: production, pitch, stroke, or sense (new senses)."), "after": { "type": ["string", "null"], "description": "start; a review of the card (recognition); a place ([[Book.pdf#page=80]]); null for the default." }, "stability": { "type": "number", "minimum": 0, "description": "Days of the `after` review's stability (default 3)." } }, "required": ["review", "after"], "additionalProperties": false });
                (
                    json!({
                        "scope": string("lesson (default), all lessons, or a deck's name."),
                        "new_per_day": count(),
                        "reviews_per_day": count(),
                        "review_limits": { "type": "array", "items": review_limit, "description": "Per-review caps (each replaces that review's)." },
                        "stages": { "type": "array", "items": stage, "description": "When a review starts (each replaces that review's)." },
                        "autoplay_audio": { "type": ["boolean", "null"], "description": "All lessons only: card audio plays by itself (default true); null for the default." },
                        "reason": string("One line: what the learner asked for."),
                        "lesson": lesson_arg()
                    }),
                    &["reason"],
                )
            },
            title: |args, running| {
                format!(
                    "{} limits{}",
                    if running { "Setting" } else { "Set" },
                    args.text("scope").map(|s| format!(" for {s}")).unwrap_or_default()
                )
            },
            run: set_limits,
        },
        Tool {
            name: "find_atoms",
            category: Category::Learn,
            effect: Effect::Reads,
            description: "Searches every lesson's atoms by title and text: duplicates to reuse instead of creating, related atoms to link with `requires`, and the same skill elsewhere for `same_as`.",
            schema: || {
                (
                    json!({ "query": string("What to look for: an objective, a concept, a fact."), "limit": integer("At most this many (default 10).", 1) }),
                    &["query"],
                )
            },
            title: |args, running| format!("{} atoms for {}", if running { "Searching" } else { "Searched" }, args.show("query")),
            run: find_atoms,
        },
        Tool {
            name: "add_pool_questions",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "Adds questions to an objective's question pool (Research/Questions/<objective>.md). `questions` is Markdown in the question format (docs/learn-questions.md): one `## ` section per question (type, objective, bloom, difficulty, optional time, `uses` (the lesson's other skills it exercises, credited on success), source, provenance, adapted; the prompt; then by type: multiple-choice has `- [ ]`/`- [x]` options with `← misconception: …` after each distractor and a `### Solution`; free-response has `### Answer` and `### Rubric`; code has `language`, `file` (relative to the lesson's folder), an optional `check` command, `### Starter` and `### Answer` as fenced code; every type has `### Explanation`). Written and code questions first from the apply level up. `for: practice` sets a question aside for practices (the short exercises right after a content item; the source's own exercises first; a code one needs a `check`): checks never take it, practices take only those. Each gets an id (Q1, Q2, …); leave `verified` out.",
            schema: || {
                (
                    json!({ "objective": string("The skill atom whose pool it is."), "questions": string("The questions, in the pool format."), "lesson": lesson_arg() }),
                    &["objective", "questions"],
                )
            },
            title: |args, running| format!("{} questions for {}", if running { "Adding" } else { "Added" }, args.show("objective")),
            run: add_pool_questions,
        },
        Tool {
            name: "write_test",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "Writes a test atom in Atoms/Quizzes from pool questions that are verified and never used, given as \"Objective#Q3\" in the order asked (docs/learn-questions.md; docs/learn-course-design.md, sections 3–5). `kind`: quiz; placement (a candidate set of two or more questions per skill near the learner's edge, which the app asks one at a time where an answer settles the most; its candidates are not marked used until the app has asked them); diagnostic (older lessons' first placement); or practice (a short exercise right after one content item of one skill, `after`: at least 10 minutes of study since the skill's previous practice, at most 10 minutes, questions marked `for: practice`, never counted toward mastery; a miss is reviewed on its own schedule). A re-check is a quiz with `recheck: true` and `targets` (the parts it aims at). `groups` marks questions sharing one stimulus (counted together as one piece of work), `uses` adds skills a question exercises, `times` sets soft time limits where pacing matters. \"I don't know\" is offered on every question by the app. Checks each type's parts again, that no two code questions share a file, and says when apply-level questions draw under two-thirds of their weight from written and code answers. Marks the questions used (not a placement's).",
            schema: || {
                (
                    json!({
                        "kind": { "type": "string", "enum": ["quiz", "placement", "diagnostic", "practice"] },
                        "after": string("A practice's content item: its number in the skill's content (from 1), or its source (with ` · <range>` when two items share a source)."),
                        "questions": { "type": "array", "items": { "type": "string" }, "description": "Pool questions as \"Objective#Q3\"." },
                        "recheck": crate::agent_tools::boolean("A re-check: a short quiz aimed at the parts that failed (with `targets`)."),
                        "start": { "type": "string", "enum": ["top", "middle"], "description": "A placement's starting point: top when the learner reports study beyond the lesson (\"I took calculus since\"), else middle (the default)." },
                        "targets": { "type": "array", "items": { "type": "string" }, "description": "A re-check's targets: the parts it aims at, as the answers' states showed them." },
                        "groups": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Optional: a group name by pick (\"Objective#Q3\": \"listing-1\") for questions sharing one stimulus; two or more per group." },
                        "uses": { "type": "object", "additionalProperties": { "type": "array", "items": { "type": "string" } }, "description": "Optional: by pick, the lesson's other skills the question exercises (added to the pool's)." },
                        "times": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Optional: a time to spend by pick, as \"Objective#Q3\": \"5m\" (90s, 5m, 1h 10m). Replaces the pool question's own." },
                        "title": string("Its title (default: \"Quiz <first skill>\", \"Re-check <first skill>\" or \"Placement <lesson>\")."),
                        "lesson": lesson_arg()
                    }),
                    &["questions"],
                )
            },
            title: |args, running| {
                let what = if args.get("recheck").and_then(Value::as_bool).unwrap_or(false) {
                    "re-check".to_owned()
                } else {
                    args.text("kind").unwrap_or_else(|| "quiz".into())
                };
                format!("{} a {what}", if running { "Writing" } else { "Wrote" })
            },
            run: write_test,
        },
        Tool {
            name: "write_assignment",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "Creates or updates an assignment atom (Atoms/Assignments/<name>.md): a course handout with a Gradescope-style rubric, whose checks are shell commands judged by their exit status, as an autograder runs them (docs/learn-course-design.md, section 2, \"The note\"). `handout` is the note's Markdown body: `## Goal`, `## Spec`, `## Parts` (each `### Part N · Title (60 min)` with `- check: <command>`, `- stop when: …` and `- skills: [[Skill]], …`), `## Hand in`, and `## Rubric` (each `- criterion (points) · skills: [[Skill]]`, optionally `· uses: [[Skill]]`). Every skill named must be a skill atom of this lesson. `files` writes the starter files (`starter/…`, copied into the learner's workspace Assignments/<name>/ the first time it opens, never overwritten after; the visible checks go here) and hidden material (`reference/…`, `checks/…`, `exemplar/…`) under Research/Assignments/<name>/. Writing it again under the same name updates it and keeps the learner's attempts and redo.",
            schema: || {
                (
                    json!({
                        "name": string("Its file and folder name (\"Rebuild micrograd\")."),
                        "title": string("The handout's title (default: the handout's `# ` heading, else the name)."),
                        "handout": string("The handout's Markdown body: ## Goal, ## Spec, ## Parts, ## Hand in, ## Rubric."),
                        "tests": { "type": "array", "items": { "type": "string" }, "description": "The skills it tests (default: those its rubric names)." },
                        "source": string("Its source as a [[link]] with its range."),
                        "provenance": { "type": "string", "enum": ["course", "textbook", "adapted", "original"] },
                        "adapted": string("What changed from the source (an adapted assignment)."),
                        "minutes": { "type": "number", "minimum": 1, "description": "The whole assignment's minutes." },
                        "help": { "type": "string", "enum": ["hints", "hints-only"], "description": "hints-only: the tutor never gives a worked solution (goals of doing it alone)." },
                        "capstone": crate::agent_tools::boolean("The lesson's capstone (its own part of the grade)."),
                        "workspace": string("The workspace folder in the lesson's (default Assignments/<name>)."),
                        "files": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Path under Research/Assignments/<name>/ (starter/…, reference/…, checks/…, exemplar/…) → its text." },
                        "lesson": lesson_arg()
                    }),
                    &["name", "handout"],
                )
            },
            title: |args, running| format!("{} {}", if running { "Writing" } else { "Wrote" }, args.show("name")),
            run: write_assignment,
        },
        Tool {
            name: "check_explainer",
            category: Category::Learn,
            effect: Effect::Reads,
            description: "Checks an explainer against the explainer format (tags, classes, attributes, references, wiki links that match no note, what its scripts and the lesson's components.js may use) and lists every problem, so the page shows as written; also puts the format's runtime (explainer.js) beside it. Run it after every write. Figures' own errors show only when the page runs: view_explainer shows them.",
            schema: || {
                (
                    json!({ "file": string("The explainer: its file name in Content/ (\"Apply the chain rule.html\") or vault path."), "lesson": lesson_arg() }),
                    &["file"],
                )
            },
            title: |args, running| format!("{} {}", if running { "Checking" } else { "Checked" }, args.show("file")),
            run: check_explainer,
        },
        Tool {
            name: "view_explainer",
            category: Category::Learn,
            effect: Effect::Reads,
            description: "A picture of an explainer as Learn draws it for the learner (not a browser): the part of the page in view, with where that is, the outline (what's above, in view, below), every figure program with its controls (or the error it stopped with), anything outside the format, and layout advice measured as the app draws the figures (text past an edge, over other text, out of its box or too small, colours too close, a mostly empty drawing). `at` scrolls first: top, bottom, down, up, a section's number or title, a figure (\"Figure 3\", \"#id\") or an element's id. Drawn out of sight; the learner's reading place and ticks are untouched. A changed file is read again from its start; figures keep their state between your calls otherwise (`fresh` starts over). `save` keeps the picture with the chat and gives the Markdown that shows it in your reply.",
            schema: || {
                (
                    json!({
                        "file": string("The explainer: its file name in Content/ (\"Apply the chain rule.html\") or vault path."),
                        "at": string("Where to look: top, bottom, down, up, a section's number or title, \"Figure 3\", \"#id\"."),
                        "width": integer("The pane's width in points (480 to 1600; default 960, or your last).", 480),
                        "fresh": crate::agent_tools::boolean("Read and run the page again from its start (figures reset)."),
                        "save": crate::agent_tools::boolean("Also keep the picture with this chat, to show the user in your reply (the answer gives the Markdown)."),
                        "lesson": lesson_arg()
                    }),
                    &["file"],
                )
            },
            title: |args, running| format!("{} {}", if running { "Looking at" } else { "Looked at" }, args.show("file")),
            run: view_explainer,
        },
        Tool {
            name: "explainer_figure",
            category: Category::Learn,
            effect: Effect::Reads,
            description: "Acts on one of an explainer's figures as the learner would, through Learn's figure engine, then gives the figure's controls, drag handles, readout and any error, what the learner can do with it, its layout advice, and a picture of it. `action`: look (default); click a button, play button, toggle or stepper (`control`); next or back (a stepper; `control` names it when there are several); choose an option (`control`, `value`: its label); set a slider, toggle or text field (`control`, `value`); drag a handle (`handle`, its number from look; `to`: [x, y] in the drawing's coordinates; a 3D scene is a handle too: a drag across it, `from` one point `to` another, turns it as OrbitControls does, and look gives its camera's position and target and its objects); wait (`ms`, default 1000) for timers and animation. Controls are named by id or label. Uses the same view as view_explainer, so its state carries over; the learner's own page is untouched.",
            schema: || {
                (
                    json!({
                        "file": string("The explainer: its file name in Content/ or vault path."),
                        "figure": string("The figure: \"Figure 3\", \"3\" or its id (\"#chain\")."),
                        "action": { "type": "string", "enum": ["look", "click", "next", "back", "choose", "set", "drag", "wait"], "description": "What to do (default look)." },
                        "control": string("The control: its id or label."),
                        "value": { "type": ["string", "number", "boolean"], "description": "For choose: the option's label or value. For set: a number (slider), true or false (toggle) or text (field)." },
                        "handle": integer("For drag: the handle's number, as look lists them (default 0).", 0),
                        "to": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "For drag: where to, [x, y] in the drawing's coordinates." },
                        "from": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "For drag: where the press goes down, [x, y] in the drawing's coordinates (default: the handle's own place; a 3D scene's middle)." },
                        "ms": integer("For wait: how long (default 1000, at most 15000).", 0),
                        "fresh": crate::agent_tools::boolean("Read and run the page again from its start first (figures reset)."),
                        "save": crate::agent_tools::boolean("Also keep the picture with this chat, to show the user in your reply."),
                        "lesson": lesson_arg()
                    }),
                    &["file", "figure"],
                )
            },
            title: |args, running| {
                let action = args.text("action").unwrap_or_else(|| "look".into());
                let verb = match (action.as_str(), running) {
                    ("look", true) => "Looking at",
                    ("look", false) => "Looked at",
                    (_, true) => "Trying",
                    (_, false) => "Tried",
                };
                format!("{verb} {} in {}", args.show("figure"), args.show("file"))
            },
            run: explainer_figure,
        },
        Tool {
            name: "read_results",
            category: Category::Learn,
            effect: Effect::Reads,
            description: "For a `test`: its questions with the learner's answers (option chosen, written answer, submitted code or \"I don't know\"), time and time over, a code question's check result and output, each grade and who gave it, its state and gap, the grader's feedback, the written thoughts, each option's misconception, the reference answer, rubric and solution, group and uses; and which answers wait for grades. For an `assignment`: its parts, rubric and hidden material, and each attempt's files handed in (their snapshot paths), checks' output, grades with states, feedback, stuck points, help and self-critique, and the redo. For a `skill`: its measure, its history by occasion (grade, items, what the full measure takes, credit, assistance, the help before each unaided success) and every test that covered it.",
            schema: || {
                (
                    json!({ "test": string("A test atom's title."), "assignment": string("An assignment atom's title."), "skill": string("A skill or memory atom's title."), "lesson": lesson_arg() }),
                    &[],
                )
            },
            title: |args, running| {
                format!(
                    "{} results for {}",
                    if running { "Reading" } else { "Read" },
                    args.text("test").or_else(|| args.text("assignment")).or_else(|| args.text("skill")).unwrap_or_default()
                )
            },
            run: read_results,
        },
        Tool {
            name: "grade_answers",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "Tutor only: grades a finished test's free-response and code answers, and gives any answer its state (multiple choice included; the app grades multiple choice and \"I don't know\"), in the question format's response fields (docs/learn-questions.md; the states are docs/learn-pipeline.md's). Per question: a grade from 0 to 1 against the rubric and the reference answer with feedback for the learner, and its `state` (with `gap`, the missing prerequisite, when the state is gap). Replaces a grade the learner gave themselves. When the last waiting answer is graded, the test is scored and each skill's review recorded, once; the answer reports each skill's new measure, and sets the lesson done when its grade says it is finished.",
            schema: || {
                let grade = json!({ "type": "object", "properties": {
                    "question": { "type": "integer", "minimum": 1, "description": "The question's number in the test (from 1)." },
                    "grade": { "type": "number", "minimum": 0, "maximum": 1, "description": "From 0 (wrong) to 1 (full credit), by the rubric's weights. Not for multiple choice." },
                    "feedback": string("For the learner, with a grade: what was right, what was missing, which misconception it shows, and a question that leads them on."),
                    "state": state_schema(),
                    "gap": string("With state gap: the missing prerequisite, a skill of this lesson.")
                }, "required": ["question"], "additionalProperties": false });
                (
                    json!({ "test": string("The test atom's title."), "grades": { "type": "array", "items": grade, "description": "One per answer graded or diagnosed." }, "lesson": lesson_arg() }),
                    &["test", "grades"],
                )
            },
            title: |args, running| format!("{} answers in {}", if running { "Grading" } else { "Graded" }, args.show("test")),
            run: grade_answers,
        },
        Tool {
            name: "grade_assignment",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "Tutor only: grades a handed-in assignment attempt as a Gradescope-style rubric is graded (docs/learn-course-design.md, \"Grading and redoing\"): per rubric criterion a grade from 0 to 1, its state (with `gap` when the state is gap) and feedback; and overall feedback at the step the work stopped on. When the last criterion is graded the attempt is scored once (rubric points earned of the total), each skill's evidence and FSRS review recorded once, and a cold redo scheduled for parts that failed their check or had help; the answer reports each skill's new measure and sets the lesson done when its grade says it is finished. `regrade: true` re-grades criteria of the latest scored attempt (a dispute): the score is recomputed, its reviews and redo stand.",
            schema: || {
                let criterion = json!({ "type": "object", "properties": {
                    "criterion": { "type": "integer", "minimum": 1, "description": "The rubric criterion's number (from 1)." },
                    "grade": { "type": "number", "minimum": 0, "maximum": 1 },
                    "state": state_schema(),
                    "gap": string("With state gap: the missing prerequisite, a skill of this lesson."),
                    "feedback": string("On this criterion, tied to it and the reference (needed below full credit).")
                }, "required": ["criterion", "grade", "state"], "additionalProperties": false });
                (
                    json!({
                        "assignment": string("The assignment atom's title."),
                        "criteria": { "type": "array", "items": criterion, "description": "One per criterion graded." },
                        "feedback": string("Overall feedback for the learner: at the step the work stopped on, what to keep and what to look at next."),
                        "regrade": crate::agent_tools::boolean("Re-grade criteria of the latest scored attempt (after a dispute)."),
                        "lesson": lesson_arg()
                    }),
                    &["assignment", "criteria"],
                )
            },
            title: |args, running| format!("{} {}", if running { "Grading" } else { "Graded" }, args.show("assignment")),
            run: grade_assignment,
        },
        Tool {
            name: "record_evidence",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "Tutor only: records what the learner produced in conversation (an explanation in their own words, a prediction, a derivation, a fix) as evidence on a skill, a line in the lesson's Evidence.md that counts as one written answer with its assistance and difficulty (docs/learn-course-design.md, \"Evidence from conversation\"). `quote` is the learner's own words or work, verbatim. Refused when the note is empty, when it is agreement (\"yes\", \"that makes sense\"), or when the quote is only in your own messages: evidence is what the learner produced, never agreement with you.",
            schema: || {
                (
                    json!({
                        "skill": string("The skill it is evidence for."),
                        "grade": { "type": "number", "minimum": 0, "maximum": 1, "description": "How right it was, 0 to 1." },
                        "kind": string("What it was: written, explanation, prediction, derivation, code, fix."),
                        "assistance": { "type": "string", "enum": Assist::ALL.map(Assist::id), "description": "unaided (before any help on it), hinted, or post-explanation (after you explained the answer: counts for nothing)." },
                        "difficulty": { "type": "integer", "minimum": 1, "maximum": 5, "description": "1 (easy) to 5 (hard), relative to the skill's objective (default 3)." },
                        "note": string("What it shows, in a line (\"explained why C[X] is (32, 3, 2) unprompted\")."),
                        "quote": string("The learner's own words or work, verbatim."),
                        "lesson": lesson_arg()
                    }),
                    &["skill", "grade", "note", "quote"],
                )
            },
            title: |args, running| format!("{} evidence on {}", if running { "Recording" } else { "Recorded" }, args.show("skill")),
            run: record_evidence,
        },
        Tool {
            name: "record_help",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "Tutor only: records help you gave, with its kind (analogy, subproblem, hint, partial model, worked example, explanation; docs/learn-course-design.md, \"Help\"). During an assignment it goes on the part of the attempt in progress (`assignment`, `part`); otherwise on the `skill`, in Evidence.md. Hint-like help makes the evidence that follows hinted (half weight); a worked example or explanation makes it post-explanation, and is refused on a `help: hints-only` assignment. `why` says why you departed from the default order, when you did. A skill's history then shows which help preceded each later unaided success.",
            schema: || {
                (
                    json!({
                        "kind": { "type": "string", "enum": HelpKind::ALL.map(HelpKind::id) },
                        "text": string("What you said or showed, in a line or two."),
                        "why": string("Why this help now, when you departed from the default order (repeated a level, waited, jumped to a worked example)."),
                        "skill": string("The skill it was about (help outside assignments)."),
                        "assignment": string("The assignment it was given in (its attempt in progress)."),
                        "part": { "type": "integer", "minimum": 1, "description": "The assignment's part it was on." },
                        "lesson": lesson_arg()
                    }),
                    &["kind", "text"],
                )
            },
            title: |args, running| format!("{} {}", if running { "Recording" } else { "Recorded" }, args.show("kind")),
            run: record_help,
        },
        Tool {
            name: "record_decision",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "Tutor only: records a decision in the lesson's Decisions.md, PATS's shape (a strategy from a described menu, each with a plan of at most 50 words; docs/learn-pipeline.md, \"Deciding after a quiz\"; docs/learn-course-design.md, \"Course adjustment\"): the title, the analysis, each answer's state, the moves (continue, extend_explainer, recommend_review, add_atom, split_atom, retire_atom, requiz, credit, reorder, change_content, assign, reweight, reassess) and their changes, which it applies at once: `atoms` (write_atoms' shape: add_atom, split_atom, change_content), `sequence` (reorder), `retire` (retire_atom: an atom or assignment set aside as known or dropped), `assignments` (assign: a redo's due date and parts, help, capstone, minutes), `grading` (reweight), and `keep` (files an agent will change next, such as an explainer getting a repair section). It keeps snapshots of everything it replaces in the Learn store, so the learner can undo it.",
            schema: || {
                let state = json!({ "type": "object", "properties": {
                    "answer": string("Which answer: \"Question 3\", \"criterion 2 of [[Assignment]]\", \"in the chat\"."),
                    "state": state_schema(),
                    "gap": string("With state gap: the missing prerequisite."),
                    "note": string("What showed it, in a few words.")
                }, "required": ["answer", "state"], "additionalProperties": false });
                let moves: Vec<&str> = decision::MOVES.iter().map(|(m, _)| *m).collect();
                let menu: String = decision::MOVES.iter().map(|(m, what)| format!("{m}: {what}")).collect::<Vec<_>>().join("; ");
                let a_move = json!({ "type": "object", "properties": {
                    "move": { "type": "string", "enum": moves, "description": menu },
                    "plan": string("The move's plan, at most 50 words.")
                }, "required": ["move", "plan"], "additionalProperties": false });
                let retire = json!({ "type": "object", "properties": { "atom": string("A skill, memory or assignment."), "as": { "type": "string", "enum": ["known", "dropped"], "description": "known: set aside as \"I already know this\" does (skills); dropped: removed from the plan (default)." } }, "required": ["atom"], "additionalProperties": false });
                let assignment = json!({ "type": "object", "properties": {
                    "assignment": string("The assignment."),
                    "redo": { "type": ["object", "null"], "properties": { "due": string("YYYY-MM-DD"), "parts": { "type": "array", "items": { "type": "integer" } } }, "description": "Its redo, brought forward, deferred or shortened to its failing parts; null removes it." },
                    "help": { "type": "string", "enum": ["hints", "hints-only"] },
                    "capstone": { "type": "boolean" },
                    "minutes": { "type": "number", "minimum": 1 }
                }, "required": ["assignment"], "additionalProperties": false });
                let part = json!({ "type": "object", "properties": { "part": { "type": "string", "enum": GradePart::ALL.map(GradePart::id) }, "weight": { "type": "number", "exclusiveMinimum": 0 }, "required": { "type": "boolean" } }, "required": ["part", "weight"], "additionalProperties": false });
                (
                    json!({
                        "title": string("The decision's heading: \"After [[Quiz Limits]] (56%, not passed)\"."),
                        "analysis": string("What the evidence shows, before the moves."),
                        "states": { "type": "array", "items": state, "description": "Each answer's state." },
                        "moves": { "type": "array", "items": a_move, "description": "The moves, in order, each with its plan." },
                        "changes": { "type": "object", "properties": {
                            "atoms": { "type": "array", "items": { "type": "object" }, "description": "Atoms to create or update, as write_atoms takes them." },
                            "sequence": { "type": "array", "items": { "type": "string" }, "description": "The lesson's full learning order." },
                            "retire": { "type": "array", "items": retire },
                            "assignments": { "type": "array", "items": assignment },
                            "grading": { "type": "array", "items": part, "description": "The lesson's grading breakdown (replaces it)." },
                            "keep": { "type": "array", "items": { "type": "string" }, "description": "Files in the lesson's folder an agent will change next (\"Content/Skill.html\"), kept so Undo restores them." }
                        }, "additionalProperties": false, "description": "What the moves change; applied at once, undoable." },
                        "lesson": lesson_arg()
                    }),
                    &["title", "analysis", "moves"],
                )
            },
            title: |args, running| format!("{} a decision: {}", if running { "Recording" } else { "Recorded" }, args.show("title")),
            run: record_decision,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    // gpui_kit's glob brings its own `test` attribute.
    use core::prelude::v1::test;

    #[test]
    fn agreement_is_not_evidence() {
        assert!(agreement_only("Yes, that makes sense!"));
        assert!(agreement_only("ok got it"));
        assert!(agreement_only("   "));
        assert!(!agreement_only("C[X] is (32, 3, 2) because each of the 32 rows picks 3 embeddings"));
        assert_eq!(normalized("“It  *accumulates*”"), "it accumulates");
    }

    #[test]
    fn sections_are_replaced_added_and_removed() {
        let text = "# A\n\n## Goal\n\nG.\n\n## Rubric\n\n- x (1)\n";
        let added = with_md_section(text, "Redo", Some("## Redo\n\n- due: 2026-11-08\n"));
        assert!(added.ends_with("## Rubric\n\n- x (1)\n\n## Redo\n\n- due: 2026-11-08\n"), "{added}");
        let replaced = with_md_section(&added, "Redo", Some("## Redo\n\n- due: 2026-11-09\n- parts: 1\n"));
        assert!(replaced.contains("- due: 2026-11-09\n- parts: 1") && !replaced.contains("11-08"), "{replaced}");
        let removed = with_md_section(&replaced, "Redo", None);
        assert_eq!(removed, text);
    }
}
