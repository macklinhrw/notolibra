//! Generated chat titles against `fake-codex` and `fake-claude` (T3 Code's
//! thread titles, behaviour only): the one-shot run's flags, the title
//! naming the conversation note, a rename made meanwhile winning, a failure
//! keeping the first message's words, Regenerate renaming the chat only,
//! and the Settings switch. The fakes answer with the prompt's last
//! `TITLE[words]`.

mod common;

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
    command(&mut service, Command::Create { id: CLAUDE.into(), settings: SettingsPatch { provider: Some(ProviderId::Claude), model: Some(Some("claude-opus-5-5".into())), ..Default::default() } });
    send_to(&mut service, CLAUDE, "u1", "what should I read next TITLE[“Reading list ideas.”]");
    wait(&mut service, "the Claude note", |s| noted(s, CLAUDE).is_some());
    assert_eq!(record(&service, CLAUDE).meta.title, "Reading list ideas");
    assert!(noted(&service, CLAUDE).unwrap().ends_with(" Reading list ideas.md"));
    let run = log_of(&root.join("claude.jsonl")).into_iter().find(|e| e["type"] == "title").expect("a title run");
    let args = run["args"].as_array().unwrap().clone();
    for flag in ["-p", "--no-session-persistence", "--disable-slash-commands", "--strict-mcp-config", "--json-schema"] {
        assert!(args.iter().any(|a| a == flag), "{flag} in {args:?}");
    }
    assert_eq!((arg_after(&args, "--model"), arg_after(&args, "--tools"), arg_after(&args, "--output-format")), (Some("haiku"), Some(""), Some("json")));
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
    service.shutdown();
}
