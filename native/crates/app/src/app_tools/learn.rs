//! Learn's tools (docs/learn-pipeline.md, "Tools"), offered only to the
//! Learn space's chats: a lesson's tutor and the agents it starts.
//!
//! - **Which lesson:** a call works on the calling chat's lesson: the
//!   lesson whose `tutor` is the chat, or the chat that started it. A
//!   `lesson` argument (a path or title) names one explicitly (the
//!   developer screen's calls have no chat).
//! - **Tutor only:** `set_stage` and `start_agent` (the tutor orchestrates;
//!   agents start no agents).
//! - **Writing:** files are written off the UI thread and the vault index is
//!   told, so the Learn pane rescans and shows the change, as a hand edit
//!   would.

use super::{Call, Category, Effect, Tool, ToolResult, integer, ready, string};
use gpui_kit::*;
use learn::atom::{self, AtomText, Bloom, Kind};
use learn::library::{Library, LessonData};
use learn::pipeline::{self, Stage};
use learn::pool;
use learn::props::{self, link, link_name, same_name};
use learn::schedule::{Scheduler, short_interval};
use learn::question::{self, Grader};
use learn::test_atom::{self, TestKind};
use note_model::frontmatter::PropertyValue;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The instructions' paragraph for Learn's tools.
pub const GUIDE: &str = "The second_brain Learn tools work on your lesson (the lesson whose tutor you are, or whose tutor started you): lesson_status shows its stage, atoms with their mastery, tests, question pools and today's queue; find_atoms searches every lesson's atoms (search before creating one); write_atoms creates and updates skill and memory atoms and the lesson's sequence; add_pool_questions adds questions to an objective's pool; write_test assembles a diagnostic or quiz from verified, unused pool questions (multiple-choice, free-response and code); read_results reads a test's answers, check output, grades and feedback with the learner's thoughts, or a skill's history. The tutor alone has set_stage, start_agent and grade_answers (grading the free-response and code answers a finished test waits on). Use these rather than writing atom, pool or test notes by hand: they check the format and keep the app's lesson consistent.";

fn now() -> chrono::DateTime<chrono::Utc> {
    chrono::Utc::now()
}

fn today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

/// Whose lesson a call works on: the tutor chat behind the caller, whether
/// the caller is that tutor, and an explicit `lesson`.
#[derive(Clone, Debug)]
struct Target {
    vault: PathBuf,
    tutor: Option<String>,
    is_tutor: bool,
    lesson: Option<String>,
}

fn target(call: &Call, cx: &mut App) -> Target {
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
    // The developer screen acts as the tutor.
    if call.chat.is_none() {
        t.is_tutor = true;
    }
    t
}

/// The lesson a call works on, in a fresh scan.
fn lesson<'a>(library: &'a Library, t: &Target) -> Result<&'a LessonData, String> {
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
    library.lessons.iter().find(|l| l.lesson.owns_chat(tutor)).ok_or_else(|| "No lesson has this chat's tutor; name the lesson with `lesson`.".into())
}

fn write(vault: &Path, files: Vec<(String, String)>) -> Result<(), String> {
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

fn read(vault: &Path, path: &str) -> Result<String, String> {
    std::fs::read_to_string(vault.join(path)).map_err(|e| format!("Couldn't read {path}: {e}"))
}

/// Runs `work` on a fresh scan of the vault's lessons, off the UI thread.
fn with_lesson(call: &Call, cx: &mut App, work: impl FnOnce(&Path, &LessonData, &Target) -> Result<String, String> + Send + 'static) -> Task<ToolResult> {
    let t = target(call, cx);
    super::background(cx, move || {
        let library = Library::scan(&t.vault, today());
        let data = lesson(&library, &t)?;
        work(&t.vault, data, &t)
    })
}

// ---- lesson_status ----

fn atom_state(data: &LessonData, scheduler: &Scheduler, ai: usize) -> String {
    let at = now();
    let atom = &data.atoms[ai];
    // The last result and, for a skill, the questions behind it.
    let result = match (atom.last_score, atom.kind) {
        (Some(score), learn::atom::Kind::Skill) => format!(", last test {}% on {} question{} so far", (score * 100.).round(), atom.evidence, if atom.evidence == 1 { "" } else { "s" }),
        (Some(score), _) => format!(", last recall {}", if score > 0. { "right" } else { "missed" }),
        (None, _) => String::new(),
    };
    if atom.memory.is_new() {
        let lock = if data.is_unlocked(scheduler, ai, at) { "new, unlocked" } else { "new, locked" };
        return format!("{lock}{}", if atom.evidence > 0 { format!(" (not known in the diagnostic{result})") } else { String::new() });
    }
    let mastery = (data.mastery(scheduler, ai, at) * 100.).round();
    let due = atom.memory.due.map(|d| if d <= at { "due now".to_owned() } else { format!("due in {}", short_interval(d - at)) }).unwrap_or_default();
    let word = if data.is_mastered(scheduler, ai, at) {
        "mastered"
    } else if data.is_passed(scheduler, ai, at) {
        "passed (what builds on it is unlocked)"
    } else {
        "learning"
    };
    format!("{word} {mastery}%, {due}{result}")
}

fn lesson_status(call: Call, cx: &mut App) -> Task<ToolResult> {
    with_lesson(&call, cx, |_, data, _| {
        let scheduler = Scheduler::default();
        let l = &data.lesson;
        let mut out = format!("Lesson: [[{}|{}]]\nFolder: {}\nStage: {} ({})\n", l.path.trim_end_matches(".md"), l.title, l.folder, l.stage.id(), l.stage.description());
        match (&l.provider, &l.model) {
            (Some(p), Some(m)) => out.push_str(&format!("Model: {p} {m}\n")),
            _ => out.push_str("Model: the new-chat default\n"),
        }
        out.push_str(&format!("Goal: {}\n", l.goal));
        out.push_str(&format!("Limits: {} new and {} reviews a day; today {} new, {} reviews\n", l.new_per_day, l.reviews_per_day, data.done_today.0, data.done_today.1));
        out.push_str(&format!("\nAtoms ({}), in the lesson's order:\n", data.atoms.len()));
        for ai in data.order() {
            let a = &data.atoms[ai];
            let mut line = format!("- [[{}]] {}", a.title, a.kind.label().to_lowercase());
            if let Some(b) = a.bloom {
                line.push_str(&format!(" · {}", b.id()));
            }
            if !a.requires.is_empty() {
                line.push_str(&format!(" · requires {}", a.requires.join(", ")));
            }
            line.push_str(&format!(" · {}", atom_state(data, &scheduler, ai)));
            if a.kind == Kind::Skill {
                line.push_str(if data.explainer_of(ai).is_some() { " · explainer" } else { " · no explainer" });
                match data.open_test_of(ai) {
                    Some(t) => line.push_str(&format!(" · open quiz [[{}]]", data.tests[t].title)),
                    None => line.push_str(" · no open quiz"),
                }
            }
            out.push_str(&line);
            out.push('\n');
        }
        out.push_str(&format!("\nTests ({}):\n", data.tests.len()));
        for t in &data.tests {
            let state = match (t.status, t.score) {
                (test_atom::Status::Taken, Some(s)) => format!("taken, {}%", (s * 100.).round()),
                (test_atom::Status::Taken, None) => "taken".into(),
                (test_atom::Status::Started, _) => format!("started, {} of {} answered", t.questions.iter().filter(|q| q.is_supported() && q.is_answered()).count(), t.questions.len()),
                (test_atom::Status::Grading, _) => format!("finished, waiting for grades on questions {}", t.waiting().iter().map(|i| (i + 1).to_string()).collect::<Vec<_>>().join(", ")),
                (test_atom::Status::Pending, _) => "not taken".into(),
            };
            out.push_str(&format!("- [[{}]] {} · tests {} · {} questions · {state}\n", t.title, t.kind.id(), t.tests.join(", "), t.questions.len()));
        }
        out.push_str(&format!("\nQuestion pools ({}):\n", data.pools.len()));
        for p in &data.pools {
            let count = |f: &dyn Fn(&pool::PoolQuestion) -> bool| p.questions.iter().filter(|q| f(q)).count();
            out.push_str(&format!(
                "- [[{}|{}]]: {} questions · {} ready (verified, unused) · {} used · {} unverified · {} rejected\n",
                p.path.trim_end_matches(".md"),
                p.objective,
                p.questions.len(),
                p.ready(),
                count(&|q| q.used.is_some()),
                count(&|q| !q.verified && !q.rejected),
                count(&|q| q.rejected)
            ));
        }
        let library = Library { lessons: vec![data.clone()] };
        let queue = library.queue(&scheduler, now(), Some(0));
        out.push_str(&format!("\nToday's queue ({}):\n", queue.len()));
        for q in queue.iter().take(20) {
            let what = match q.item {
                learn::library::Item::Memory(i) => format!("recall [[{}]]", data.atoms[i].title),
                learn::library::Item::Skill(i) => format!("[[{}]] needs a new quiz", data.atoms[i].title),
                learn::library::Item::Test(i) => format!("take [[{}]]", data.tests[i].title),
            };
            out.push_str(&format!("- {what}{}\n", if q.new { " (new)" } else { "" }));
        }
        Ok(out)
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
        return ready(Err("Only the lesson's tutor starts agents. Do the work yourself, and say in your report what else is needed.".into()));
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
    let hub = match super::chats::hub(&call, cx) {
        Ok(hub) => hub,
        Err(e) => return ready(Err(e)),
    };
    let tutor = call.chat.clone().unwrap_or_default();
    // The lesson's one model: the tutor's own settings, its permissions included.
    let Some(settings) = hub.read(cx).service.engine().thread(&tutor).map(|s| s.record.meta.settings.clone()) else {
        return ready(Err("The tutor's chat isn't loaded.".into()));
    };
    let lesson = crate::learn::agents::lesson_of_tutor(&call.vault, &tutor).unwrap_or_default();
    let prompt = format!("You are the lesson's {} (role `{}`).\nLesson: [[{}]] (folder `{}`)\n\n{task}", spec.name, spec.id, lesson.trim_end_matches(".md"), lesson.rsplit_once('/').map(|(f, _)| f).unwrap_or(""));
    let mut call = call;
    // `title` names the agent's chat; the call is in the background (its end wakes the tutor).
    if call.args.text("title").is_none() {
        let mut value = call.args.value();
        value["title"] = json!(format!("{}: {}", spec.name, task.lines().next().unwrap_or("").chars().take(50).collect::<String>()));
        call.args = super::Args::from_value(&value);
    }
    super::chats::launch(call, hub, prompt, settings, Some(spec.id.to_owned()), cx)
}

// ---- write_atoms ----

fn write_atoms(call: Call, cx: &mut App) -> Task<ToolResult> {
    let atoms = call.args.get("atoms").and_then(Value::as_array).cloned().unwrap_or_default();
    let sequence: Option<Vec<String>> = call.args.get("sequence").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(link_name).collect());
    if atoms.is_empty() && sequence.is_none() {
        return ready(Err("Give `atoms` to create or update, or a `sequence`.".into()));
    }
    with_lesson(&call, cx, move |vault, data, _| {
        let lesson = &data.lesson;
        let mut files: Vec<(String, String)> = Vec::new();
        let mut done = Vec::new();
        let mut names: Vec<String> = data.atoms.iter().map(|a| a.title.clone()).collect();
        let mut created = Vec::new();
        for spec in &atoms {
            let field = |k: &str| spec.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
            let title = field("title").ok_or("Each atom needs a `title`.")?;
            if props::file_title(&title) != title {
                return Err(format!("{title}: a title can't contain / \\ : * ? \" < > | # ^ [ ]."));
            }
            if !names.iter().any(|n| same_name(n, &title)) {
                names.push(title.clone());
                created.push(title.clone());
            }
        }
        for spec in atoms {
            let field = |k: &str| spec.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
            let title = field("title").unwrap_or_default();
            let bloom = match field("bloom") {
                Some(b) => Some(Bloom::parse(&b).ok_or_else(|| format!("{title}: `bloom` is remember, understand, apply, analyze, evaluate or create, not {b}."))?),
                None => None,
            };
            let requires: Option<Vec<String>> = spec.get("requires").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(link_name).collect());
            if let Some(unknown) = requires.iter().flatten().find(|r| !names.iter().any(|n| same_name(n, r))) {
                return Err(format!("{title} requires {unknown}, which isn't an atom of this lesson (create it in the same call, or check the name)."));
            }
            let text = AtomText { description: field("description").unwrap_or_default(), question: field("question").unwrap_or_default(), answer: field("answer").unwrap_or_default() };
            let explainer = field("explainer").map(|e| link(&link_name(&e)));
            match data.atom_named(&title) {
                Some(ai) => {
                    let existing = &data.atoms[ai];
                    let mut content = read(vault, &existing.path)?;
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
                        content = props::set(&content, &changes)?;
                    }
                    if text != AtomText::default() {
                        let merged = AtomText {
                            description: if text.description.is_empty() { existing.description.clone() } else { text.description.clone() },
                            question: if text.question.is_empty() { existing.question.clone() } else { text.question.clone() },
                            answer: if text.answer.is_empty() { existing.answer.clone() } else { text.answer.clone() },
                        };
                        content = atom::with_body(&content, &atom::body_of(existing.kind, &existing.title, &merged));
                    }
                    files.push((existing.path.clone(), content));
                    done.push(format!("updated [[{title}]]"));
                }
                None => {
                    let kind = match field("kind").as_deref() {
                        Some("skill") => Kind::Skill,
                        Some("memory") => Kind::Memory,
                        other => return Err(format!("{title}: a new atom's `kind` is skill or memory, not {}.", other.unwrap_or("missing"))),
                    };
                    if kind == Kind::Skill && bloom.is_none() {
                        return Err(format!("{title}: a skill needs its Bloom level (`bloom`)."));
                    }
                    if kind == Kind::Memory && (text.question.is_empty() || text.answer.is_empty()) {
                        return Err(format!("{title}: a memory needs its `question` and `answer`."));
                    }
                    let mut content = atom::new_note(kind, &title, &lesson.title, requires.as_deref().unwrap_or(&[]), bloom);
                    content = atom::with_body(&content, &atom::body_of(kind, &title, &text));
                    if let Some(e) = &explainer {
                        content = props::set(&content, &[("explainer", PropertyValue::Text(e.clone()))])?;
                    }
                    let path = format!("{}/{title}.md", learn::atoms_folder(&lesson.folder, kind.folder()));
                    files.push((path, content));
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
    super::background(cx, move || {
        let library = Library::scan(&vault, today());
        let wanted = words(&query);
        let mut found: Vec<(f32, String)> = Vec::new();
        for data in &library.lessons {
            for a in &data.atoms {
                let title = words(&a.title);
                let body = words(&format!("{} {} {}", a.description, a.question, a.answer));
                let score: f32 = wanted.iter().map(|w| if title.contains(w) { 2. } else if body.contains(w) { 1. } else { 0. }).sum::<f32>() / wanted.len().max(1) as f32;
                if score > 0. {
                    let summary = if a.kind == Kind::Skill { a.description.lines().next().unwrap_or("").to_owned() } else { a.question.lines().next().unwrap_or("").to_owned() };
                    found.push((score, format!("- [[{}]] {} in [[{}|{}]] ({}): {}", a.path.trim_end_matches(".md"), a.kind.label().to_lowercase(), data.lesson.path.trim_end_matches(".md"), data.lesson.title, a.bloom.map(|b| b.id()).unwrap_or("-"), summary)));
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
        let existing = data.pools.iter().find(|p| same_name(&p.objective, &title));
        let path = existing.map(|p| p.path.clone()).unwrap_or_else(|| pool::path(&data.lesson.folder, &title));
        let content = match existing {
            Some(_) => read(vault, &path)?,
            None => pool::new_note(&data.lesson.title, &title),
        };
        let (text, ids) = pool::add(&content, &questions, &title)?;
        write(vault, vec![(path.clone(), text)])?;
        Ok(format!("Added {} to [[{}]]: {}. They need verifying before any test uses them.", if ids.len() == 1 { "1 question".to_owned() } else { format!("{} questions", ids.len()) }, path.trim_end_matches(".md"), ids.join(", ")))
    })
}

// ---- write_test ----

fn write_test(call: Call, cx: &mut App) -> Task<ToolResult> {
    let kind = match call.args.text("kind").as_deref() {
        Some("diagnostic") => TestKind::Diagnostic,
        Some("quiz") | None => TestKind::Quiz,
        Some(other) => return ready(Err(format!("`kind` is quiz or diagnostic, not {other}."))),
    };
    let picks: Vec<String> = call.args.get("questions").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default();
    if picks.is_empty() {
        return ready(Err("Give `questions`: pool questions as \"Objective#Q3\".".into()));
    }
    let title = call.args.text("title");
    // Soft time limits by pick ("Objective#Q3": "5m").
    let times: Vec<(String, String)> = call.args.get("times").and_then(Value::as_object).map(|m| m.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_owned())).collect()).unwrap_or_default();
    with_lesson(&call, cx, move |vault, data, _| {
        for (pick, time) in &times {
            if !picks.contains(pick) {
                return Err(format!("`times` names {pick}, which isn't among `questions`."));
            }
            if question::parse_time(time).is_none() {
                return Err(format!("`times`: {time} (for {pick}) isn't a time like 90s, 5m or 1h 10m."));
            }
        }
        // Each pick: its pool and question, which must be ready.
        let mut chosen: Vec<(&pool::Pool, &pool::PoolQuestion)> = Vec::new();
        for pick in &picks {
            let (objective, id) = pick.rsplit_once('#').ok_or_else(|| format!("{pick}: name a question as \"Objective#Q3\"."))?;
            let objective = link_name(objective);
            let p = data.pools.iter().find(|p| same_name(&p.objective, &objective)).ok_or_else(|| format!("{objective} has no question pool."))?;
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
            if chosen.iter().any(|(cp, cq)| cp.path == p.path && cq.id == q.id) {
                return Err(format!("{pick} is chosen twice."));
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
        // The skills it tests, in the order they first appear.
        let mut skills: Vec<(String, Option<Bloom>)> = Vec::new();
        for (p, _) in &chosen {
            if !skills.iter().any(|(s, _)| same_name(s, &p.objective)) {
                let bloom = data.atom_named(&p.objective).and_then(|i| data.atoms[i].bloom);
                skills.push((p.objective.clone(), bloom));
            }
        }
        let base = title.unwrap_or_else(|| match kind {
            TestKind::Diagnostic => format!("Diagnostic {}", data.lesson.title),
            TestKind::Quiz => format!("Quiz {}", skills[0].0),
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
                let section = pool::test_section(&p.path, q, i + 1);
                match times.iter().find(|(k, _)| k == pick) {
                    Some((_, time)) => pool::with_field(&section, "time", time),
                    None => section,
                }
            })
            .collect();
        let note = test_atom::new_note(kind, &name, &data.lesson.title, &skills, Some(&sections.join("\n\n")));
        let path = format!("{folder}/{name}.md");
        let mut files = vec![(path.clone(), format!("{}\n", note.trim_end()))];
        // Each pool marks its questions used.
        let mut pools: Vec<&str> = chosen.iter().map(|(p, _)| p.path.as_str()).collect();
        pools.dedup();
        for pool_path in pools {
            let ids: Vec<String> = chosen.iter().filter(|(p, _)| p.path == pool_path).map(|(_, q)| q.id.clone()).collect();
            files.push((pool_path.to_owned(), pool::mark_used(&read(vault, pool_path)?, &ids, &name)));
        }
        write(vault, files)?;
        Ok(format!("Wrote [[{}|{name}]] ({}, {} questions on {}).", path.trim_end_matches(".md"), kind.id(), chosen.len(), skills.iter().map(|(s, _)| s.as_str()).collect::<Vec<_>>().join(", ")))
    })
}

// ---- read_results ----

fn describe_test(t: &test_atom::TestAtom) -> String {
    let mut out = format!("# [[{}]] ({}, {})\n", t.title, t.kind.id(), t.status.label());
    if let Some(s) = t.score {
        out.push_str(&format!("Score {}% (weighted by difficulty)\n", (s * 100.).round()));
    }
    let waiting = t.waiting();
    if !waiting.is_empty() && !t.is_open() {
        out.push_str(&format!("Waiting for grades: question{} {}. Grade them with grade_answers.\n", if waiting.len() == 1 { "" } else { "s" }, waiting.iter().map(|i| (i + 1).to_string()).collect::<Vec<_>>().join(", ")));
    }
    for (i, q) in t.questions.iter().enumerate() {
        let time = q.time.map(|s| format!(" · time {}", question::time_text(s))).unwrap_or_default();
        out.push_str(&format!("\n## {} · {} · {} · {} · difficulty {}{time}\n{}\n", i + 1, q.kind.id(), t.objective_of(q).unwrap_or("?"), q.bloom.map(|b| b.id()).unwrap_or("-"), q.difficulty, q.prompt));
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
                out.push_str(&format!("Code ({language}) in `{file}` (in the lesson's folder){}.\n", check.as_ref().map(|c| format!("; check: `{c}`")).unwrap_or_default()));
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
                    (Some(g), Some(by)) => format!("grade {} ({})", (g * 1000.).round() / 1000., by.id()),
                    (Some(g), None) => format!("grade {}", (g * 1000.).round() / 1000.),
                    (None, _) => "waiting for a grade".into(),
                };
                let over = if r.over > 0 { format!(", {}s over its time", r.over) } else { String::new() };
                out.push_str(&format!("Response: {grade}; {}s{over}.\n", r.seconds));
                if !r.answer.trim().is_empty() {
                    let answer = match &q.kind {
                        question::Kind::Code { language, .. } => question::fenced(&r.answer, language),
                        _ => r.answer.clone(),
                    };
                    out.push_str(&format!("Learner's answer:\n{answer}\n"));
                }
                if let Some(check) = &r.check {
                    out.push_str(&format!("Check: {}{}\n", if check.passed { "passed" } else { "failed" }, if check.status.is_empty() { String::new() } else { format!(" ({})", check.status) }));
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

fn read_results(call: Call, cx: &mut App) -> Task<ToolResult> {
    let test = call.args.text("test").map(|t| link_name(&t));
    let skill = call.args.text("skill").map(|s| link_name(&s));
    if test.is_none() && skill.is_none() {
        return ready(Err("Give a `test` or a `skill`.".into()));
    }
    with_lesson(&call, cx, move |_, data, _| {
        if let Some(name) = test {
            let t = data.test_named(&name).ok_or_else(|| format!("No test named {name} in this lesson."))?;
            return Ok(describe_test(&data.tests[t]));
        }
        let name = skill.unwrap_or_default();
        let ai = data.atom_named(&name).ok_or_else(|| format!("No atom named {name} in this lesson."))?;
        let scheduler = Scheduler::default();
        let mut out = format!("[[{}]]: {} · {} reviews, {} lapses\n", data.atoms[ai].title, atom_state(data, &scheduler, ai), data.atoms[ai].memory.reps, data.atoms[ai].memory.lapses);
        for t in data.tests_of(ai) {
            out.push('\n');
            out.push_str(&describe_test(&data.tests[t]));
        }
        Ok(out)
    })
}

// ---- grade_answers ----

/// The tutor grades a finished test's free-response and code answers; the
/// last grade scores the test, as finishing does (`learn::grading`).
fn grade_answers(call: Call, cx: &mut App) -> Task<ToolResult> {
    let name = match call.args.required("test") {
        Ok(t) => link_name(&t),
        Err(e) => return ready(Err(e)),
    };
    let grades = call.args.get("grades").and_then(Value::as_array).cloned().unwrap_or_default();
    if grades.is_empty() {
        return ready(Err("Give `grades`: for each answer its `question` number, a `grade` from 0 to 1 and `feedback`.".into()));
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
        for g in &grades {
            let number = g.get("question").and_then(Value::as_u64).filter(|&n| n >= 1).ok_or("Each grade needs `question`, the question's number (from 1).")? as usize;
            let grade = g.get("grade").and_then(Value::as_f64).ok_or_else(|| format!("Question {number}: `grade` is a number from 0 to 1."))?;
            let feedback = g.get("feedback").and_then(Value::as_str).unwrap_or("").trim().to_owned();
            if feedback.is_empty() {
                return Err(format!("Question {number}: give `feedback`, what was right, what was missing and which misconception it shows."));
            }
            let start = text.len() - props::body(&text).len();
            let body = question::with_grade(&text[start..], number - 1, grade as f32, Grader::Tutor, &feedback)?;
            text = format!("{}{body}", &text[..start]);
            graded.push(number);
        }
        let parsed = test_atom::TestAtom::parse(&test.path, &text).ok_or("The test couldn't be read after grading.")?;
        let waiting = parsed.waiting();
        let mut after = data.clone();
        after.tests[ti] = parsed;
        let list = |ns: &[usize]| ns.iter().map(usize::to_string).collect::<Vec<_>>().join(", ");
        let done = format!("Graded question{} {} of [[{}]].", if graded.len() == 1 { "" } else { "s" }, list(&graded), test.title);
        if test.status == test_atom::Status::Taken {
            write(vault, vec![(test.path.clone(), text)])?;
            return Ok(format!("{done} The test was already scored, so its score stands; the grades and feedback are kept on the questions for the learner's review."));
        }
        if !waiting.is_empty() {
            write(vault, vec![(test.path.clone(), text)])?;
            return Ok(format!("{done} Still waiting: question{} {}.", if waiting.len() == 1 { "" } else { "s" }, list(&waiting.iter().map(|i| i + 1).collect::<Vec<_>>())));
        }
        let scored = learn::grading::score(&after, ti, &text, &Scheduler::default(), now(), chrono::Local::now().naive_local(), |p| read(vault, p))?;
        write(vault, scored.files.clone())?;
        let score = scored.data.tests[ti].score.map(|s| format!("{}%", (s * 100.).round())).unwrap_or_else(|| "no score".into());
        let skills: Vec<String> = scored
            .grades
            .iter()
            .map(|(g, next)| {
                let next = if next == learn::grading::UNKNOWN_NEXT { " (not known yet: taught first)".to_owned() } else if next.is_empty() { String::new() } else { format!(", next quiz in {next}") };
                format!("[[{}]] {}/{} rated {}{next}", g.skill, learn::log::tally(g.correct), g.answered, g.rating.label())
            })
            .collect();
        Ok(format!("{done} Every answer is graded, so the test is scored and recorded: {score}. {}.", skills.join("; ")))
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
        let components = learn::explainer::uses_components(&html).then(|| vault.join(&path).parent().map(|p| p.join(learn::explainer::COMPONENTS_FILE))).flatten().and_then(|p| std::fs::read_to_string(p).ok());
        let mut problems = learn::explainer::check_with(&html, components.as_deref());
        // Wiki links resolve as a note's do.
        let index = crate::index::of(vault);
        for target in learn::explainer::wiki_links(&html) {
            if let Err(error) = index.link(&path, &target) {
                problems.push(format!("[[{target}]]: {}", if error.code == "NOT_FOUND" { "matches no note in the vault".to_string() } else { error.message }));
            }
        }
        if problems.is_empty() {
            return Ok(format!("{path}: no problems. The figures' own errors show only when it runs: open it with `browse` and look with `view_web_page`."));
        }
        let mut out = format!("{path}: {} problem{} with the explainer format:\n", problems.len(), if problems.len() == 1 { "" } else { "s" });
        for p in problems {
            out.push_str(&format!("- {p}\n"));
        }
        Ok(out)
    })
}

// ---- the catalogue ----

fn lesson_arg() -> Value {
    string("The lesson (its note's path or title). Leave it out to use your own lesson.")
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "lesson_status",
            category: Category::Learn,
            effect: Effect::Reads,
            description: "Your lesson as it stands: stage, model, goal and limits; every atom in order with its kind, Bloom level, prerequisites, mastery or state and due date, explainer and open quiz; its tests with their scores; its question pools (ready, used, unverified, rejected); and today's queue.",
            schema: || (json!({ "lesson": lesson_arg() }), &[]),
            title: |_, running| (if running { "Reading the lesson" } else { "Read the lesson" }).into(),
            run: lesson_status,
        },
        Tool {
            name: "set_stage",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "Tutor only: moves the lesson to a stage of its making (goal, clarify, research, sources, ingest, curriculum, questions, diagnostic, rebuild, teaching), with a one-line summary the learner sees.",
            schema: || (json!({ "stage": { "type": "string", "enum": Stage::ALL.map(Stage::id), "description": "The stage now beginning." }, "summary": string("One line: what is happening in it."), "lesson": lesson_arg() }), &["stage", "summary"]),
            title: |args, _| format!("Stage: {}", args.show("stage")),
            run: set_stage,
        },
        Tool {
            name: "start_agent",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "Tutor only: starts one of the lesson's agents (a chat of yours with its role's instructions, on the lesson's model) with a task. It runs in the background and its end wakes you with its report; don't wait for it or poll it. The task must carry everything it needs: what to do, which atoms and files, what is known about the learner. At most six run at once.",
            schema: || {
                let roles: Vec<&str> = pipeline::ROLES.iter().filter(|r| r.id != pipeline::TUTOR).map(|r| r.id).collect();
                (json!({ "role": { "type": "string", "enum": roles, "description": "researcher, librarian, curriculum, question-researcher, question-verifier, quiz-writer, explainer, reviewer-correctness or reviewer-experience." }, "task": string("The agent's task, complete in itself."), "title": string("A short title for its chat.") }), &["role", "task"])
            },
            title: |args, running| format!("{} the {}", if running { "Starting" } else { "Started" }, args.show("role")),
            run: start_agent,
        },
        Tool {
            name: "write_atoms",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "Creates or updates skill and memory atoms in the lesson (Atoms/Skills, Atoms/Memory) and sets its sequence. An atom named like an existing one is updated (only the fields given change); otherwise it is created: a skill needs `bloom` and a `description` of what mastery looks like; a memory needs `question` and `answer`. `requires` lists atoms of this lesson (or created in the same call). Without `sequence`, new atoms join the sequence's end. Search with find_atoms first. Never sets FSRS fields.",
            schema: || {
                let atom = json!({ "type": "object", "properties": {
                    "kind": { "type": "string", "enum": ["skill", "memory"], "description": "For a new atom." },
                    "title": string("The atom's name (its file name): for a skill, a Bloom-style action and its concept."),
                    "bloom": { "type": "string", "enum": ["remember", "understand", "apply", "analyze", "evaluate", "create"], "description": "A skill's Bloom level." },
                    "description": string("A skill's description: what mastering it looks like."),
                    "question": string("A memory's question."),
                    "answer": string("A memory's answer."),
                    "requires": { "type": "array", "items": { "type": "string" }, "description": "The atoms it builds on, by name (replaces the list)." },
                    "explainer": string("A skill's explainer file name in Content/ (\"Apply the chain rule.html\") or vault path.")
                }, "required": ["title"], "additionalProperties": false });
                (json!({ "atoms": { "type": "array", "items": atom, "description": "Atoms to create or update." }, "sequence": { "type": "array", "items": { "type": "string" }, "description": "The lesson's full learning order, by atom name (replaces it)." }, "lesson": lesson_arg() }), &[])
            },
            title: |args, running| {
                let n = args.get("atoms").and_then(Value::as_array).map_or(0, Vec::len);
                format!("{} {n} atom{}", if running { "Writing" } else { "Wrote" }, if n == 1 { "" } else { "s" })
            },
            run: write_atoms,
        },
        Tool {
            name: "find_atoms",
            category: Category::Learn,
            effect: Effect::Reads,
            description: "Searches every lesson's atoms by title and text: duplicates to reuse instead of creating, and related atoms to link with `requires`.",
            schema: || (json!({ "query": string("What to look for: an objective, a concept, a fact."), "limit": integer("At most this many (default 10).", 1) }), &["query"]),
            title: |args, running| format!("{} atoms for {}", if running { "Searching" } else { "Searched" }, args.show("query")),
            run: find_atoms,
        },
        Tool {
            name: "add_pool_questions",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "Adds questions to an objective's question pool (Research/Questions/<objective>.md). `questions` is Markdown: one `## ` section per question in the pool format (type, objective, bloom, difficulty, optional time, source, provenance, adapted; the prompt; then by type: multiple-choice has `- [ ]`/`- [x]` options with `← misconception: …` after each distractor and a `### Solution`; free-response has `### Answer` and `### Rubric`; code has `language`, `file` (relative to the lesson's folder), an optional `check` command, `### Starter` and `### Answer` as fenced code; every type has `### Explanation`). Each gets an id (Q1, Q2, …); leave `verified` out.",
            schema: || (json!({ "objective": string("The skill atom whose pool it is."), "questions": string("The questions, in the pool format."), "lesson": lesson_arg() }), &["objective", "questions"]),
            title: |args, running| format!("{} questions for {}", if running { "Adding" } else { "Added" }, args.show("objective")),
            run: add_pool_questions,
        },
        Tool {
            name: "write_test",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "Writes a diagnostic or quiz (a test atom in Atoms/Quizzes) from pool questions that are verified and never used, given as \"Objective#Q3\" in the order asked; marks them used. Checks each type's parts again, and that no two code questions share a file. The skills it tests follow from the questions. `times` sets soft time limits where pacing matters (a guide the learner sees, never a penalty).",
            schema: || (json!({ "kind": { "type": "string", "enum": ["quiz", "diagnostic"] }, "questions": { "type": "array", "items": { "type": "string" }, "description": "Pool questions as \"Objective#Q3\"." }, "times": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Optional: a time to spend by pick, as \"Objective#Q3\": \"5m\" (90s, 5m, 1h 10m). Replaces the pool question's own." }, "title": string("Its title (default: \"Quiz <first skill>\" or \"Diagnostic <lesson>\")."), "lesson": lesson_arg() }), &["questions"]),
            title: |args, running| format!("{} a {}", if running { "Writing" } else { "Wrote" }, args.text("kind").unwrap_or_else(|| "quiz".into())),
            run: write_test,
        },
        Tool {
            name: "check_explainer",
            category: Category::Learn,
            effect: Effect::Reads,
            description: "Checks an explainer against the explainer format (tags, classes, attributes, references, wiki links that match no note, what its scripts and the lesson's components.js may use) and lists every problem, so the page shows as written; also puts the format's runtime (explainer.js) beside it. Run it after every write. Figures' own errors show only when the page runs in the browser.",
            schema: || (json!({ "file": string("The explainer: its file name in Content/ (\"Apply the chain rule.html\") or vault path."), "lesson": lesson_arg() }), &["file"]),
            title: |args, running| format!("{} {}", if running { "Checking" } else { "Checked" }, args.show("file")),
            run: check_explainer,
        },
        Tool {
            name: "read_results",
            category: Category::Learn,
            effect: Effect::Reads,
            description: "A test's questions with the learner's answers (option chosen, written answer or submitted code), time and time over, a code question's check result and output, each grade and who gave it, the grader's feedback, the written thoughts, each option's misconception, the reference answer, rubric and solution; which answers wait for grades; or, for a `skill`, its mastery and every test that covered it.",
            schema: || (json!({ "test": string("A test atom's title."), "skill": string("A skill or memory atom's title."), "lesson": lesson_arg() }), &[]),
            title: |args, running| format!("{} results for {}", if running { "Reading" } else { "Read" }, args.text("test").or_else(|| args.text("skill")).unwrap_or_default()),
            run: read_results,
        },
        Tool {
            name: "grade_answers",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "Tutor only: grades a finished test's free-response and code answers (multiple choice is graded by the app). Per question: a grade from 0 to 1 against the rubric and the reference answer, and feedback for the learner (what was right, what was missing, the misconception, a question that leads them on). Replaces a grade the learner gave themselves. When the last waiting answer is graded, the test is scored and each skill's review recorded, once.",
            schema: || {
                let grade = json!({ "type": "object", "properties": {
                    "question": { "type": "integer", "minimum": 1, "description": "The question's number in the test (from 1)." },
                    "grade": { "type": "number", "minimum": 0, "maximum": 1, "description": "From 0 (wrong) to 1 (full credit), by the rubric's weights." },
                    "feedback": string("For the learner: what was right, what was missing, which misconception it shows, and a question that leads them on.")
                }, "required": ["question", "grade", "feedback"], "additionalProperties": false });
                (json!({ "test": string("The test atom's title."), "grades": { "type": "array", "items": grade, "description": "One per answer graded." }, "lesson": lesson_arg() }), &["test", "grades"])
            },
            title: |args, running| format!("{} answers in {}", if running { "Grading" } else { "Graded" }, args.show("test")),
            run: grade_answers,
        },
    ]
}
