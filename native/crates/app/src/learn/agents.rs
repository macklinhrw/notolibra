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
use chat_runtime::ChatService;
use chat_model::{ChatSettings, Command, ProviderId, RuntimeMode, SettingsPatch};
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
        let command = Command::Send { thread: id.clone(), client_id: format!("resume:{id}:{at}"), text: crate::chat::resume_text(Space::Learn), context: Vec::new(), workspace: None };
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

/// Each role's instructions, for the Learn hub's engine.
pub fn roles() -> HashMap<String, Arc<str>> {
    pipeline::ROLES.iter().map(|r| (r.id.to_owned(), Arc::<str>::from(r.instructions))).collect()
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

/// A lesson's chats' settings: its model (else the new-chat model), and
/// permissions that let its agents write the lesson's notes (Macklin chose
/// automatic changes: at least Edit vault, more when new chats get more).
pub fn settings_for(lesson: &Lesson) -> ChatSettings {
    let (default_provider, default_model) = crate::chat::model_picker::new_chat_model();
    let provider = match lesson.provider.as_deref() {
        Some("codex") => ProviderId::Codex,
        Some("claude") => ProviderId::Claude,
        _ => default_provider,
    };
    let model = lesson.model.clone().or(if provider == default_provider { default_model } else { None });
    let new_mode = crate::chat::model_picker::new_chat_mode();
    let rank = |m: RuntimeMode| RuntimeMode::ALL.iter().position(|x| *x == m).unwrap_or(0);
    let mode = if rank(new_mode) >= rank(RuntimeMode::AutoAcceptEdits) { new_mode } else { RuntimeMode::AutoAcceptEdits };
    ChatSettings { mode, model, provider: Some(provider), ..Default::default() }
}

/// The model a new lesson records: the new-chat model.
pub fn default_model() -> (String, Option<String>) {
    let (provider, model) = crate::chat::model_picker::new_chat_model();
    let id = match provider {
        ProviderId::Codex => "codex",
        ProviderId::Claude => "claude",
    };
    (id.to_owned(), model)
}

/// The app's first message to a new lesson's tutor.
pub fn first_message(lesson: &Lesson) -> String {
    let minutes = lesson.minutes_per_day.map(|m| format!("They have about {m} minutes a day.")).unwrap_or_else(|| "They didn't say how much time they have a day.".into());
    format!(
        "<learn_event type=\"lesson_started\" summary=\"{}\">\nA new lesson: [[{}|{}]] (folder `{}`). The learner's goal, as they wrote it:\n\n> {}\n\n{minutes} Begin: set the stage to clarify, then make the goal unambiguous with them.\n</learn_event>",
        lesson.title.replace('"', "'"),
        lesson.path.trim_end_matches(".md"),
        lesson.title,
        lesson.folder,
        lesson.goal.trim().replace('\n', "\n> ")
    )
}

/// The app's message to the tutor when the learner finishes a test: its
/// score when every answer had a grade, else which answers wait for the
/// tutor's (`grade_answers`).
pub fn test_finished_message(test: &learn::test_atom::TestAtom, grades: &[(learn::test_atom::Grade, String)]) -> String {
    let waiting = test.waiting();
    let link = format!("[[{}]]", test.title);
    let mut body = format!("The learner finished {link} ({}, {} questions).", test.kind.id(), test.questions.len());
    if waiting.is_empty() {
        let score = test.score.map(|s| format!("{}%", (s * 100.).round())).unwrap_or_else(|| "no score".into());
        let skills: Vec<String> = grades
            .iter()
            .map(|(g, next)| {
                let next = if next == learn::grading::UNKNOWN_NEXT { " (not known yet: taught first)".to_owned() } else if next.is_empty() { String::new() } else { format!(", next quiz in {next}") };
                format!("[[{}]] {}/{} rated {}{next}", g.skill, learn::log::tally(g.correct), g.answered, g.rating.label())
            })
            .collect();
        body.push_str(&format!(" Every answer was graded, so it is scored and recorded: {score}. {}. Read the answers and thoughts with read_results, then decide (assess, then act).", skills.join("; ")));
    } else {
        let list: Vec<String> = waiting.iter().map(|&i| format!("{} ({})", i + 1, test.questions[i].kind.id())).collect();
        body.push_str(&format!(
            " Question{} {} wait{} for your grades. Read them with read_results, then grade each with grade_answers: score against the rubric and the reference answer, and use the thoughts and any check output to find the misconception; the feedback is for the learner. The test is scored when the last grade lands. The learner may grade some themselves meanwhile; your grade replaces theirs.",
            if list.len() == 1 { "" } else { "s" },
            list.join(", "),
            if list.len() == 1 { "s" } else { "" }
        ));
    }
    format!("<learn_event type=\"test_finished\" summary=\"{}\">\n{body}\n</learn_event>", test.title.replace('"', "'"))
}

/// Sends `text` to the lesson's tutor (queued if it is working; loaded if
/// it isn't in memory). Nothing happens when the lesson has no tutor.
pub fn tell_tutor(vault: &Path, lesson: &Lesson, text: String, cx: &mut App) {
    let Some(tutor) = lesson.tutor.clone() else { return };
    let Some(hub) = crate::chat::hub_in(vault, Space::Learn, cx) else { return };
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let command = Command::Send { thread: tutor.clone(), client_id: format!("learn-event:{tutor}:{at}"), text, context: Vec::new(), workspace: None };
    hub.update(cx, |hub: &mut ChatHub, cx| {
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
    let settings = settings_for(lesson);
    let patch = SettingsPatch { provider: Some(settings.provider()), mode: Some(settings.mode), model: Some(settings.model.clone()), effort: None, fast: None, context_window: None, thinking: None };
    let errors = hub.update(cx, |hub: &mut ChatHub, cx| {
        let mut errors = Vec::new();
        for command in [Command::Create { id: id.clone(), settings: patch }, Command::SetRole { thread: id.clone(), role: Some(pipeline::TUTOR.to_owned()) }] {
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
    let settings = settings_for(lesson);
    let patch = SettingsPatch { provider: Some(settings.provider()), mode: Some(settings.mode), model: Some(settings.model.clone()), effort: None, fast: None, context_window: None, thinking: None };
    let errors = hub.update(cx, |hub: &mut ChatHub, cx| {
        let mut errors = Vec::new();
        for command in [
            Command::Create { id: id.clone(), settings: patch },
            Command::SetRole { thread: id.clone(), role: Some(pipeline::TUTOR.to_owned()) },
            Command::Send { thread: id.clone(), client_id: format!("learn:{id}"), text: first_message(lesson), context: Vec::new(), workspace: None },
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
        chats.iter().filter_map(|c| summaries.iter().find(|s| &s.id == c)).max_by_key(|s| s.last_activity_at.max(s.updated_at)).map(|s| s.id.clone())
    });
    latest.or_else(|| chats.first().cloned())
}

/// Where the learner is, for each message sent from the tutor popup or a
/// Tutor pane (`ChatPane::set_app_context`): the lesson, its stage, what
/// they're looking at in Learn (`focus`) and what's next for them. The
/// tools give the rest.
pub fn lesson_context(library: &learn::library::Library, lesson: &str, scheduler: &learn::schedule::Scheduler, focus: Option<&str>) -> Option<String> {
    use learn::library::Item;
    let li = library.lesson_at(lesson)?;
    let data = &library.lessons[li];
    let now = chrono::Utc::now();
    let progress = data.progress(scheduler, now);
    let mut lines = vec![
        format!("learn lesson: [[{}|{}]]", data.lesson.path.trim_end_matches(".md"), data.lesson.title),
        format!("lesson stage: {} ({})", data.lesson.stage.label(), data.lesson.stage_summary.clone().unwrap_or_else(|| data.lesson.stage.description().to_owned())),
        format!("lesson progress: {} of {} atoms mastered, {} being learned", progress.mastered, progress.total, progress.learning),
    ];
    if let Some(focus) = focus.filter(|f| !f.is_empty()) {
        lines.push(format!("the learner is looking at: {focus}"));
    }
    let next: Vec<String> = library
        .queue(scheduler, now, Some(li))
        .iter()
        .take(4)
        .map(|q| match q.item {
            Item::Memory(ai) => format!("recall [[{}|{}]]", data.atoms[ai].path.trim_end_matches(".md"), data.atoms[ai].title),
            Item::Skill(ai) if data.atoms[ai].memory.is_new() => format!("learn [[{}|{}]] (its explainer, then a quiz)", data.atoms[ai].path.trim_end_matches(".md"), data.atoms[ai].title),
            Item::Skill(ai) => format!("a new quiz on [[{}|{}]]", data.atoms[ai].path.trim_end_matches(".md"), data.atoms[ai].title),
            Item::Test(ti) => format!("take [[{}|{}]]", data.tests[ti].path.trim_end_matches(".md"), data.tests[ti].title),
        })
        .collect();
    lines.push(if next.is_empty() { "next for the learner: nothing queued today".to_owned() } else { format!("next for the learner: {}", next.join("; ")) });
    Some(lines.join("\n"))
}

/// A passage of an explainer, for Add to Tutor: a quote chip naming the
/// explainer and where the passage is (its section, figure and kind of block).
pub fn explainer_record(explainer: &str, title: &str, lesson: Option<(&str, &str)>, selected: &super::explainer::select::Selected) -> Option<chat_model::ContextRecord> {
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
