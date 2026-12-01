//! The installed OpenCode running one chat turn through
//! `chat_runtime::opencode` exactly as the app does: the shared server, a
//! session in a scratch folder, the app tools as its MCP server, one prompt
//! that calls one of them, and the session let go.
//!
//! Never run by default: it uses OpenCode's own sign-ins and calls a model.
//! `NOTOLIBRA_LIVE_OPENCODE=1 cargo test -p chat_runtime --test live_opencode -- --ignored --nocapture`;
//! `NOTOLIBRA_LIVE_OPENCODE_MODEL` picks the model (default
//! `openrouter/openai/gpt-6-luna`, needing an OpenRouter sign-in).

use chat_model::*;
use chat_runtime::tools::{ToolContext, ToolHost, ToolReply, ToolResult, ToolSpec, Tools};
use serde_json::{Value, json};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Clock(Vec<ToolSpec>, Arc<Mutex<Vec<String>>>);

impl ToolHost for Clock {
    fn description(&self) -> &str {
        "Notolibra's app tools (a test clock)"
    }
    fn specs(&self) -> &[ToolSpec] {
        &self.0
    }
    fn call(&self, context: ToolContext, name: &str, _args: Value, reply: ToolReply) {
        self.1.lock().unwrap().push(format!("{} {name}", context.chat));
        reply.send(ToolResult::ok("The vault's clock says 12:34."));
    }
}

#[test]
#[ignore]
fn opencode_runs_a_turn_with_the_app_tools() {
    if std::env::var_os("NOTOLIBRA_LIVE_OPENCODE").is_none() {
        println!("skipped: set NOTOLIBRA_LIVE_OPENCODE=1 to run one turn in the installed opencode");
        return;
    }
    let model = std::env::var("NOTOLIBRA_LIVE_OPENCODE_MODEL").unwrap_or_else(|_| "openrouter/openai/gpt-6-luna".into());
    let launch = chat_runtime::process::resolve_opencode().expect("opencode is installed");
    let dir = std::env::temp_dir().join(format!("notolibra-live-opencode-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let spec = ToolSpec {
        name: "vault_clock".into(),
        description: "The time on the vault's clock.".into(),
        input_schema: json!({ "type": "object", "properties": {} }),
        defer: false,
    };
    let tools = Tools::new(Some(Arc::new(Clock(vec![spec], calls.clone()))), "live-chat");
    let (tx, rx) = mpsc::channel::<RuntimeEvent>();
    let tx = Mutex::new(tx);
    let sink: chat_runtime::codex::Sink = Arc::new(move |event| drop(tx.lock().unwrap().send(event)));
    let settings = ChatSettings {
        provider: Some(ProviderId::OpenCode),
        model: Some(model.clone()),
        mode: RuntimeMode::FullAccess,
        ..Default::default()
    };
    let session_spec = SessionSpec {
        provider: ProviderId::OpenCode,
        cwd: dir.to_string_lossy().into_owned(),
        settings,
        resume: None,
        fork: None,
        resume_at: None,
        instructions: "You are a test. Keep answers to one short sentence.".into(),
        auto_compact: None,
        read_dirs: Vec::new(),
        history: None,
    };
    let started = Instant::now();
    let session = chat_runtime::opencode::OpenCodeSession::start(&launch, &session_spec, sink, tools).expect("the session starts");
    println!("started {} in {} ms (OpenCode {:?})", session.info.provider_thread_id, started.elapsed().as_millis(), session.version);
    let input = TurnInput {
        text: "Call the vault_clock tool, then tell me the time it gave.".into(),
        mode: RuntimeMode::FullAccess,
        model: Some(model),
        effort: None,
        images: Vec::new(),
        files: Vec::new(),
        client_id: None,
    };
    let EffectResult::Turn(Ok(turn)) = session.call(ProviderCall::SendTurn(input)) else { panic!("the turn didn't start") };
    let mut reply = String::new();
    let end = loop {
        let event = rx.recv_timeout(Duration::from_secs(120)).expect("an event within two minutes");
        match &event {
            RuntimeEvent::Item { phase: Phase::Completed, item, .. } => {
                println!("item: {:?} {:?} {}", item.kind, item.status, item.title);
                if item.kind.is_none() {
                    reply = item.text.clone().unwrap_or_default();
                }
            }
            RuntimeEvent::Error { message, .. } => println!("error: {message}"),
            RuntimeEvent::TurnCompleted { turn: done, .. } if *done == turn => break event,
            _ => {}
        }
    };
    println!("reply: {reply}\nend: {end:?}\ntool calls: {:?}", calls.lock().unwrap());
    session.shutdown(Duration::from_secs(1));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(matches!(end, RuntimeEvent::TurnCompleted { state: TurnState::Completed, .. }), "{end:?}");
    assert_eq!(*calls.lock().unwrap(), ["live-chat vault_clock"]);
    assert!(reply.contains("12:34"), "{reply}");
}
