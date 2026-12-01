//! The installed Antigravity CLI running chat turns through
//! `chat_runtime::antigravity` exactly as the app does: `agy acp` in a
//! scratch folder, the app tools as its HTTP MCP server, and
//! - a turn in Ask first whose model calls an app tool (never asked),
//! - a turn that runs a shell command, asked and allowed,
//! - the session resumed in a new process, remembering the first turn,
//! - a fresh session told an earlier conversation (a rewind or fork).
//!
//! Never run by default: it uses agy's own Google sign-in and calls a model.
//! `NOTOLIBRA_LIVE_ANTIGRAVITY=1 cargo test -p chat_runtime --test live_antigravity -- --ignored --nocapture`;
//! `NOTOLIBRA_LIVE_ANTIGRAVITY_MODEL` picks the model (default `gemini-3.8-flash`).

use chat_model::*;
use chat_runtime::antigravity::AntigravitySession;
use chat_runtime::tools::{ToolContext, ToolHost, ToolReply, ToolResult, ToolSpec, Tools};
use serde_json::{Value, json};
use std::sync::mpsc::{self, Receiver};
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

/// One turn's events until it ends: (its reply, its end, requests asked).
fn run(
    session: &AntigravitySession,
    rx: &Receiver<RuntimeEvent>,
    text: &str,
    model: &str,
    allow: bool,
) -> (String, RuntimeEvent, Vec<PendingRequest>) {
    let input = TurnInput {
        text: text.into(),
        mode: RuntimeMode::ApprovalRequired,
        model: Some(model.into()),
        effort: Some("low".into()),
        images: Vec::new(),
        files: Vec::new(),
        client_id: None,
    };
    let EffectResult::Turn(Ok(turn)) = session.call(ProviderCall::SendTurn(input)) else { panic!("the turn didn't start") };
    let mut reply = String::new();
    let mut asked = Vec::new();
    let end = loop {
        let event = rx.recv_timeout(Duration::from_secs(180)).expect("an event within three minutes");
        match &event {
            RuntimeEvent::Item { phase: Phase::Completed, item, .. } => {
                println!(
                    "  item: {:?} {:?} {} {:?}",
                    item.kind,
                    item.status,
                    item.title,
                    item.output.as_deref().map(|o| o.chars().take(80).collect::<String>())
                );
                if item.kind.is_none() {
                    reply.push_str(&item.text.clone().unwrap_or_default());
                }
            }
            RuntimeEvent::RequestOpened(request) => {
                println!("  asked: {:?} {:?}", request.kind, request.command);
                asked.push(request.clone());
                let decision = if allow { ApprovalDecision::Accept } else { ApprovalDecision::Decline };
                let answered = session.call(ProviderCall::Respond { request: request.request_id.clone(), decision, answers: None });
                assert_eq!(answered, EffectResult::Responded(true));
            }
            RuntimeEvent::Warning { message } | RuntimeEvent::Error { message, .. } => println!("  notice: {message}"),
            RuntimeEvent::TurnCompleted { turn: done, .. } if *done == turn => break event,
            _ => {}
        }
    };
    println!("  reply: {reply}");
    (reply, end, asked)
}

#[test]
#[ignore]
fn antigravity_runs_turns_with_the_app_tools_and_approvals() {
    if std::env::var_os("NOTOLIBRA_LIVE_ANTIGRAVITY").is_none() {
        println!("skipped: set NOTOLIBRA_LIVE_ANTIGRAVITY=1 to run turns in the installed agy");
        return;
    }
    let model = std::env::var("NOTOLIBRA_LIVE_ANTIGRAVITY_MODEL").unwrap_or_else(|_| "gemini-3.8-flash".into());
    let launch = chat_runtime::process::resolve_antigravity().expect("agy is installed");
    let dir = std::env::temp_dir().join(format!("notolibra-live-antigravity-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let clock = ToolSpec {
        name: "vault_clock".into(),
        description: "The time on the vault's clock.".into(),
        input_schema: json!({ "type": "object", "properties": {} }),
        defer: false,
    };
    let host: Arc<dyn ToolHost> = Arc::new(Clock(vec![clock], calls.clone()));
    let open = |resume: Option<String>, history: Option<String>| {
        let (tx, rx) = mpsc::channel::<RuntimeEvent>();
        let tx = Mutex::new(tx);
        let sink: chat_runtime::codex::Sink = Arc::new(move |event| drop(tx.lock().unwrap().send(event)));
        let spec = SessionSpec {
            provider: ProviderId::Antigravity,
            cwd: dir.to_string_lossy().into_owned(),
            settings: ChatSettings { provider: Some(ProviderId::Antigravity), model: Some(model.clone()), ..Default::default() },
            resume,
            fork: None,
            resume_at: None,
            instructions: "You are a test. Keep answers to one short sentence.".into(),
            auto_compact: None,
            read_dirs: Vec::new(),
            history,
        };
        let started = Instant::now();
        let session =
            AntigravitySession::start(&launch, &spec, sink, Tools::new(Some(host.clone()), "live-chat")).expect("the session starts");
        println!(
            "started {} in {} ms (Antigravity {:?}, resumed {})",
            session.info.provider_thread_id,
            started.elapsed().as_millis(),
            session.version,
            session.info.resumed
        );
        (session, rx)
    };

    println!("1. An app tool in Ask first:");
    let (session, rx) = open(None, None);
    let id = session.info.provider_thread_id.clone();
    let (reply, end, asked) = run(&session, &rx, "Call the vault_clock tool, then tell me the time it gave.", &model, false);
    assert!(matches!(end, RuntimeEvent::TurnCompleted { state: TurnState::Completed, .. }), "{end:?}");
    assert_eq!(*calls.lock().unwrap(), ["live-chat vault_clock"]);
    assert!(asked.is_empty(), "the app's tools never ask: {asked:?}");
    assert!(reply.contains("12:34"), "{reply}");

    println!("2. A shell command, asked and allowed:");
    let (reply, end, asked) =
        run(&session, &rx, "Run the shell command `echo agy-live-ok` and tell me exactly what it printed.", &model, true);
    assert!(matches!(end, RuntimeEvent::TurnCompleted { state: TurnState::Completed, .. }), "{end:?}");
    assert!(asked.iter().any(|r| r.kind == ApprovalKind::Command), "{asked:?}");
    assert!(reply.contains("agy-live-ok"), "{reply}");
    session.shutdown(Duration::from_secs(1));

    println!("3. Resumed in a new process:");
    let (session, rx) = open(Some(id), None);
    assert!(session.info.resumed);
    let (reply, _, _) =
        run(&session, &rx, "What time did the vault's clock give earlier? Answer from memory, without tools.", &model, false);
    assert!(reply.contains("12:34"), "{reply}");
    session.shutdown(Duration::from_secs(1));

    println!("4. A fresh session told an earlier conversation:");
    let history = "This conversation continues an earlier one, which is below as it stood. Read it as the history so far, then answer the message after it.\n\n<conversation>\nUser:\nThe secret word is apricot.\n\nAssistant:\nNoted: apricot.\n</conversation>";
    let (session, rx) = open(None, Some(history.into()));
    let (reply, _, _) = run(&session, &rx, "What is the secret word? One word, no tools.", &model, false);
    assert!(reply.to_lowercase().contains("apricot"), "{reply}");
    session.shutdown(Duration::from_secs(1));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The status probe: agy's version, models with their thinking levels,
/// skills and `/` commands, and no conversation left in agy's history.
/// `NOTOLIBRA_LIVE_ANTIGRAVITY=1 cargo test -p chat_runtime --test live_antigravity status -- --ignored --nocapture`.
#[test]
#[ignore]
fn antigravity_reports_its_status() {
    if std::env::var_os("NOTOLIBRA_LIVE_ANTIGRAVITY").is_none() {
        println!("skipped: set NOTOLIBRA_LIVE_ANTIGRAVITY=1 to probe the installed agy");
        return;
    }
    let launch = chat_runtime::process::resolve_antigravity().expect("agy is installed");
    let home = std::env::var_os("GEMINI_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap()).join(".gemini"));
    let conversations = home.join("antigravity-cli/conversations");
    let count = || std::fs::read_dir(&conversations).map(|d| d.count()).unwrap_or(0);
    let before = count();
    let dir = std::env::temp_dir();
    let started = Instant::now();
    let status = chat_runtime::antigravity::probe(&launch, &dir);
    println!(
        "{:?} in {} ms: version {:?}, {} models, {} skills, {} commands",
        status.state,
        started.elapsed().as_millis(),
        status.version,
        status.models.len(),
        status.skills.len(),
        status.commands.len()
    );
    for model in &status.models {
        println!(
            "  {}{} — {} {:?} (default {:?})",
            model.id,
            if model.is_default { " *" } else { "" },
            model.label,
            model.efforts,
            model.default_effort
        );
    }
    println!("  commands: {:?}", status.commands.iter().map(|c| c.name.as_str()).collect::<Vec<_>>());
    assert_eq!(status.state, ProviderState::Ready, "{:?}", status.message);
    assert!(status.models.iter().any(|m| m.is_default));
    assert!(status.commands.iter().any(|c| c.name == "compact"));
    assert_eq!(count(), before, "the probe's session stays out of agy's history");
}
