//! Generated chat titles against `fake-codex` and `fake-claude` (T3 Code's
//! thread titles, behaviour only): the one-shot run's flags, the title
//! naming the conversation note, a rename made meanwhile winning, a failure
//! keeping the first message's words, Regenerate renaming the chat only,
//! the Settings switch, and Settings → Text generation's model and effort
//! reaching each CLI (with the fallback when its provider is unavailable).
//! The fakes answer with the prompt's last `TITLE[words]`.

mod common;

use chat_model::text_generation::TextModel;
use chat_model::*;
use chat_runtime::ChatService;
use common::*;
use serde_json::Value;
use std::sync::Arc;

const CODEX: &str = "71e1e500-0000-4000-8000-0000000000c1";
const CLAUDE: &str = "71e1e500-0000-4000-8000-0000000000c2";
const RENAMED: &str = "71e1e500-0000-4000-8000-0000000000c3";
const FAILED: &str = "71e1e500-0000-4000-8000-0000000000c4";
const OFF: &str = "71e1e500-0000-4000-8000-0000000000c5";
const CHOSEN_CODEX: &str = "71e1e500-0000-4000-8000-0000000000c6";
const CHOSEN_CLAUDE: &str = "71e1e500-0000-4000-8000-0000000000c7";
const FALLBACK: &str = "71e1e500-0000-4000-8000-0000000000c8";
const REGENERATED: &str = "71e1e500-0000-4000-8000-0000000000c9";

fn noted(service: &ChatService, id: &str) -> Option<String> {
    let r = record(service, id);
    (!r.meta.status.busy()).then(|| r.meta.note.as_ref().map(|n| n.path.clone())).flatten()
}

fn arg_after<'a>(args: &'a [Value], flag: &str) -> Option<&'a str> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).and_then(Value::as_str)
}

#[test]
fn titles_are_generated_name_the_note_and_regenerate() {
    let root = temp("titles");
    let vault = root.join("Vault");
    std::fs::create_dir_all(&vault).unwrap();
    use_fakes(&root);
    let mut service = ChatService::open(&vault, &root.join("support"), Arc::new(|| {})).unwrap();

    // Codex: `codex exec`, ephemeral, read-only, a small model at low effort, in its own folder.
    command(&mut service, Command::Create { id: CODEX.into(), settings: SettingsPatch::default() });
    send_to(&mut service, CODEX, "u1", "help me sort out the garden beds TITLE[Garden Bed Layout]");
    assert_eq!(record(&service, CODEX).meta.title, "help me sort out the garden beds TITLE[Garden Bed Layout]");
    wait(&mut service, "the Codex note", |s| noted(s, CODEX).is_some());
    assert_eq!(record(&service, CODEX).meta.title, "Garden Bed Layout");
    let note = noted(&service, CODEX).unwrap();
    assert!(note.starts_with("Conversations/") && note.ends_with(" Garden Bed Layout.md"), "{note}");
    assert!(vault.join(&note).is_file());
    let exec = log_of(&root.join("codex.jsonl")).into_iter().find(|e| e["method"] == "exec").expect("a title run");
    let args = exec["args"].as_array().unwrap().clone();
    for flag in ["--ephemeral", "--skip-git-repo-check", "-"] {
        assert!(args.iter().any(|a| a == flag), "{flag} in {args:?}");
    }
    assert_eq!((arg_after(&args, "-s"), arg_after(&args, "--model")), (Some("read-only"), Some(chat_runtime::titles::CODEX_TITLE_MODEL)));
    assert!(args.iter().any(|a| a == "model_reasoning_effort=\"low\"") && args.iter().any(|a| a == "features.plugins=false"));
    assert_ne!(exec["cwd"].as_str(), Some(vault.to_str().unwrap()), "not in the vault");
    assert!(exec["prompt"].as_str().unwrap().contains("help me sort out the garden beds"));

    // Claude: `claude -p` with a schema, haiku, no tools and no saved session.
    command(
        &mut service,
        Command::Create {
            id: CLAUDE.into(),
            settings: SettingsPatch {
                provider: Some(ProviderId::Claude),
                model: Some(Some("claude-opus-5-5".into())),
                ..Default::default()
            },
        },
    );
    send_to(&mut service, CLAUDE, "u1", "what should I read next TITLE[“Reading list ideas.”]");
    wait(&mut service, "the Claude note", |s| noted(s, CLAUDE).is_some());
    assert_eq!(record(&service, CLAUDE).meta.title, "Reading list ideas");
    assert!(noted(&service, CLAUDE).unwrap().ends_with(" Reading list ideas.md"));
    let run = log_of(&root.join("claude.jsonl")).into_iter().find(|e| e["type"] == "title").expect("a title run");
    let args = run["args"].as_array().unwrap().clone();
    for flag in ["-p", "--no-session-persistence", "--disable-slash-commands", "--strict-mcp-config", "--json-schema"] {
        assert!(args.iter().any(|a| a == flag), "{flag} in {args:?}");
    }
    assert_eq!(
        (arg_after(&args, "--model"), arg_after(&args, "--tools"), arg_after(&args, "--output-format")),
        (Some("haiku"), Some(""), Some("json"))
    );
    // Haiku at low effort by default (November 3, 2026: it thinks even for a one-shot answer).
    assert_eq!(arg_after(&args, "--effort"), Some(chat_model::text_generation::CLAUDE_TEXT_EFFORT), "{args:?}");
    // The chat's own session isn't the title run.
    assert!(log_of(&root.join("claude.jsonl")).iter().any(|e| e["type"] == "launch"));

    // A rename while the title is generated wins; the note takes the user's name.
    command(&mut service, Command::Create { id: RENAMED.into(), settings: SettingsPatch::default() });
    send_to(&mut service, RENAMED, "u1", "TITLEDELAY budget for October TITLE[Generated name]");
    command(&mut service, Command::Rename { thread: RENAMED.into(), title: "My budget".into() });
    wait(&mut service, "the renamed note", |s| noted(s, RENAMED).is_some());
    wait(&mut service, "the slow title", |s| s.engine().thread(RENAMED).is_some_and(|t| t.titling.is_none()));
    assert_eq!(record(&service, RENAMED).meta.title, "My budget");
    assert!(noted(&service, RENAMED).unwrap().ends_with(" My budget.md"));

    // A failed run keeps the first message's words, silently; the note is still written.
    command(&mut service, Command::Create { id: FAILED.into(), settings: SettingsPatch::default() });
    send_to(&mut service, FAILED, "u1", "TITLEBROKEN plan the trip");
    wait(&mut service, "the note after a failed title", |s| noted(s, FAILED).is_some());
    assert_eq!(record(&service, FAILED).meta.title, "TITLEBROKEN plan the trip");

    // Regenerate title: from the conversation; the note keeps its file name.
    send_to(&mut service, CODEX, "u2", "now also the compost TITLE[Garden Beds and Compost]");
    wait(&mut service, "the second reply", |s| idle_with(s, CODEX, 2));
    command(&mut service, Command::RegenerateTitle { thread: CODEX.into() });
    wait(&mut service, "the regenerated title", |s| record(s, CODEX).meta.title == "Garden Beds and Compost");
    wait(&mut service, "the note's update", |s| noted(s, CODEX).is_some());
    assert_eq!(noted(&service, CODEX).unwrap(), note);
    let regenerated = log_of(&root.join("codex.jsonl")).into_iter().filter(|e| e["method"] == "exec").last().unwrap();
    assert!(regenerated["prompt"].as_str().unwrap().contains("titled \"Garden Bed Layout\""));

    // Settings → Chat off: no title run.
    std::fs::create_dir_all(vault.join(".second-brain")).unwrap();
    std::fs::write(vault.join(".second-brain/settings.md"), "---\nchatGeneratedTitles: false\n---\n").unwrap();
    let runs = log_of(&root.join("codex.jsonl")).into_iter().filter(|e| e["method"] == "exec").count();
    command(&mut service, Command::Create { id: OFF.into(), settings: SettingsPatch::default() });
    send_to(&mut service, OFF, "u1", "no title please TITLE[Should not appear]");
    wait(&mut service, "the note without a generated title", |s| noted(s, OFF).is_some());
    assert_eq!(record(&service, OFF).meta.title, "no title please TITLE[Should not appear]");
    assert_eq!(log_of(&root.join("codex.jsonl")).into_iter().filter(|e| e["method"] == "exec").count(), runs);
    std::fs::write(vault.join(".second-brain/settings.md"), "---\nchatGeneratedTitles: true\n---\n").unwrap();

    // Settings → Text generation: the chosen model and effort, whatever the chat's provider.
    let chosen =
        Arc::new(std::sync::Mutex::new(TextModel { provider: ProviderId::Codex, model: "fake-large".into(), effort: Some("high".into()) }));
    let source = chosen.clone();
    service.set_text_model(Arc::new(move || source.lock().unwrap().clone()));
    command(
        &mut service,
        Command::Create { id: CHOSEN_CODEX.into(), settings: SettingsPatch { provider: Some(ProviderId::Claude), ..Default::default() } },
    );
    send_to(&mut service, CHOSEN_CODEX, "u1", "a Claude chat titled by Codex TITLE[Chosen Codex]");
    wait(&mut service, "the chosen Codex title", |s| record(s, CHOSEN_CODEX).meta.title == "Chosen Codex");
    let exec = log_of(&root.join("codex.jsonl")).into_iter().filter(|e| e["method"] == "exec").last().unwrap();
    let args = exec["args"].as_array().unwrap().clone();
    assert_eq!(arg_after(&args, "--model"), Some("fake-large"));
    assert!(args.iter().any(|a| a == "model_reasoning_effort=\"high\""), "{args:?}");
    assert!(!args.iter().any(|a| a == "model_reasoning_effort=\"low\""), "{args:?}");

    *chosen.lock().unwrap() = TextModel { provider: ProviderId::Claude, model: "claude-sonnet-5-5".into(), effort: Some("low".into()) };
    command(&mut service, Command::Create { id: CHOSEN_CLAUDE.into(), settings: SettingsPatch::default() });
    send_to(&mut service, CHOSEN_CLAUDE, "u1", "a Codex chat titled by Claude TITLE[Chosen Claude]");
    wait(&mut service, "the chosen Claude title", |s| record(s, CHOSEN_CLAUDE).meta.title == "Chosen Claude");
    let run = log_of(&root.join("claude.jsonl")).into_iter().filter(|e| e["type"] == "title").last().unwrap();
    let args = run["args"].as_array().unwrap().clone();
    assert_eq!((arg_after(&args, "--model"), arg_after(&args, "--effort")), (Some("claude-sonnet-5-5"), Some("low")));

    // Regenerate title uses it too.
    *chosen.lock().unwrap() = TextModel { provider: ProviderId::Claude, model: "claude-opus-5-5".into(), effort: Some("max".into()) };
    command(&mut service, Command::Create { id: REGENERATED.into(), settings: SettingsPatch::default() });
    send_to(&mut service, REGENERATED, "u1", "first TITLE[Before]");
    wait(&mut service, "the first title", |s| record(s, REGENERATED).meta.title == "Before" && idle_with(s, REGENERATED, 1));
    send_to(&mut service, REGENERATED, "u2", "more TITLE[After]");
    wait(&mut service, "the second reply", |s| idle_with(s, REGENERATED, 2));
    command(&mut service, Command::RegenerateTitle { thread: REGENERATED.into() });
    wait(&mut service, "the regenerated title", |s| record(s, REGENERATED).meta.title == "After");
    let run = log_of(&root.join("claude.jsonl")).into_iter().filter(|e| e["type"] == "title").last().unwrap();
    let args = run["args"].as_array().unwrap().clone();
    assert_eq!((arg_after(&args, "--model"), arg_after(&args, "--effort")), (Some("claude-opus-5-5"), Some("max")));

    // Its provider unavailable: an available provider's cheap model instead.
    service.claude = ProviderStatus::failed(ProviderState::Unauthenticated, None);
    service.codex.state = ProviderState::Ready;
    assert_eq!(service.text_model(), Some(TextModel::default_for(ProviderId::Codex)));
    command(&mut service, Command::Create { id: FALLBACK.into(), settings: SettingsPatch::default() });
    send_to(&mut service, FALLBACK, "u1", "the fallback TITLE[Fallback Title]");
    wait(&mut service, "the fallback title", |s| record(s, FALLBACK).meta.title == "Fallback Title");
    let exec = log_of(&root.join("codex.jsonl")).into_iter().filter(|e| e["method"] == "exec").last().unwrap();
    let args = exec["args"].as_array().unwrap().clone();
    assert_eq!(arg_after(&args, "--model"), Some(chat_runtime::titles::CODEX_TITLE_MODEL));
    assert!(args.iter().any(|a| a == "model_reasoning_effort=\"low\""), "{args:?}");
    service.shutdown();
}
