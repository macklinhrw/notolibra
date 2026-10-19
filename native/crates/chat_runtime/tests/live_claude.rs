//! The installed Claude Code, initialize only (D12's live smoke test): it
//! starts with every launch flag the driver uses, hidden ones included,
//! answers `initialize`, connects to our in-channel MCP server
//! (`mcp_status`: connected), answers `get_context_usage`,
//! `set_permission_mode`, `reload_skills` and `get_usage`, and exits when
//! its input closes. No message is
//! ever sent, so no model is called and no session is saved; the CLI runs
//! with a temporary `CLAUDE_CONFIG_DIR`, so `~/.claude` is never written.
//!
//! Never run by default: `NOTOLIBRA_LIVE_CLAUDE=1 cargo test -p chat_runtime
//! --test live_claude -- --ignored --nocapture`.

use chat_model::*;
use chat_runtime::claude::{ClaudeSession, TESTED};
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[test]
#[ignore]
fn installed_claude_initializes_without_a_prompt() {
    if std::env::var_os("NOTOLIBRA_LIVE_CLAUDE").is_none() {
        println!("skipped: set NOTOLIBRA_LIVE_CLAUDE=1 to start the installed claude (initialize only)");
        return;
    }
    let root = std::env::temp_dir().join(format!("notolibra-live-claude-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (vault, config) = (root.join("Vault"), root.join("config"));
    std::fs::create_dir_all(&vault).unwrap();
    std::fs::create_dir_all(&config).unwrap();
    // SAFETY: set before the CLI starts; this test binary runs nothing else.
    unsafe {
        std::env::remove_var("NOTOLIBRA_CLAUDE_PATH");
        std::env::set_var("CLAUDE_CONFIG_DIR", &config);
    }
    let launch = chat_runtime::process::resolve_claude().expect("claude is installed");
    println!("claude: {}", launch.program.display());
    let events: Arc<Mutex<Vec<RuntimeEvent>>> = Arc::default();
    let sink_events = events.clone();
    let sink: chat_runtime::codex::Sink = Arc::new(move |event| sink_events.lock().unwrap().push(event));
    // A resume of a session that doesn't exist, at an entry: the CLI must take
    // `--resume-session-at` (it would say "unknown option") and report the
    // session missing, so the driver starts afresh.
    let spec = SessionSpec {
        provider: ProviderId::Claude,
        cwd: vault.to_string_lossy().into_owned(),
        settings: ChatSettings { provider: Some(ProviderId::Claude), effort: Some("low".into()), ..Default::default() },
        resume: Some(uuid::Uuid::new_v4().to_string()),
        fork: None,
        resume_at: Some(uuid::Uuid::new_v4().to_string()),
        instructions: instructions::developer_instructions(&vault.to_string_lossy(), false),
        // Settings → Chat's size, through `--settings {"autoCompactWindow": …}`.
        auto_compact: Some(200_000),
    };
    let started = Instant::now();
    let session = ClaudeSession::start(&launch, &spec, sink).expect("claude initializes");
    let ready = started.elapsed();
    let version = session.version.clone().unwrap_or_default();
    println!("initialize in {:.0} ms (including the missing-session relaunch): Claude Code {version} (tested: {TESTED})", ready.as_secs_f64() * 1000.);
    assert!(!session.info.resumed, "a missing session starts afresh");
    let warnings: Vec<String> = events.lock().unwrap().iter().filter_map(|e| match e { RuntimeEvent::Warning { message } => Some(message.clone()), _ => None }).collect();
    assert!(warnings.is_empty(), "every launch flag accepted: {warnings:?}");
    let initialized = &session.initialized;
    for key in ["commands", "models", "account"] {
        assert!(initialized.get(key).is_some(), "initialize answers {key}");
    }
    let status = chat_runtime::claude::status_of(initialized);
    println!("models: {:?}", status.models.iter().map(|m| (&m.id, &m.efforts, m.fast_mode, &m.context_windows)).collect::<Vec<_>>());
    println!("account state: {:?}; version notice: {:?}; commands: {}", status.state, chat_runtime::claude::version_notice(&version), initialized["commands"].as_array().map(Vec::len).unwrap_or(0));
    println!("manifests: {}", initialized["sdk_mcp_manifests_parked"]);
    // Our MCP server, reached over the control channel.
    let deadline = Instant::now() + Duration::from_secs(10);
    let servers = loop {
        let status = session.control(json!({ "subtype": "mcp_status" })).expect("mcp_status");
        let connected = status["mcpServers"].as_array().is_some_and(|s| s.iter().any(|s| s["name"] == "second-brain" && s["status"] == "connected"));
        if connected || Instant::now() > deadline {
            break status;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    println!("mcp_status after {:.0} ms: {servers}", started.elapsed().as_secs_f64() * 1000.);
    assert!(servers["mcpServers"].as_array().is_some_and(|s| s.iter().any(|s| s["name"] == "second-brain" && s["status"] == "connected")), "{servers}");
    let usage = session.control(json!({ "subtype": "get_context_usage", "detail": "summary" })).expect("get_context_usage");
    println!("context: {} of {} tokens", usage["totalTokens"], usage["maxTokens"]);
    assert!(usage["maxTokens"].as_i64().is_some_and(|m| m > 0));
    let mode = session.control(json!({ "subtype": "set_permission_mode", "mode": "acceptEdits" })).expect("set_permission_mode");
    assert_eq!(mode["mode"], "acceptEdits");
    // Skills and /usage: both read-only, answered without a model call.
    let reloaded = session.control(json!({ "subtype": "reload_skills" })).expect("reload_skills");
    let skills = chat_runtime::claude::skills_of(&reloaded);
    println!("reload_skills: {} skills ({:?}…)", skills.len(), skills.iter().take(4).map(|s| &s.name).collect::<Vec<_>>());
    assert!(reloaded.get("skills").is_some_and(|s| s.is_array()));
    let usage = session.control(json!({ "subtype": "get_usage" })).expect("get_usage");
    println!("get_usage: rate limits {}, {:?}", usage["rate_limits_available"], chat_runtime::claude::limits_of(&usage, 0).map(|l| l.windows.len()));
    assert!(usage.get("rate_limits_available").is_some());
    let closing = Instant::now();
    session.shutdown(Duration::from_secs(2));
    println!("exited {:.0} ms after its input closed", closing.elapsed().as_secs_f64() * 1000.);
    let saved: Vec<_> = walk(&config).into_iter().filter(|p| p.extension().is_some_and(|e| e == "jsonl")).collect();
    assert!(saved.is_empty(), "no session saved: {saved:?}");
    let _ = std::fs::remove_dir_all(&root);
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}
