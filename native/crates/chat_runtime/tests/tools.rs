//! The app tools (docs/native-chat.md, D4) through both drivers: Codex is
//! offered them as `dynamicTools` and calls `item/tool/call`; Claude lists
//! them from our MCP server, calls them without asking, and gets the answer
//! over `mcp_message`. The host answers from another thread, later, as the
//! app's does from its UI thread.

mod common;

use chat_model::*;
use chat_runtime::ChatService;
use chat_runtime::tools::{ToolContext, ToolHost, ToolReply, ToolResult, ToolSpec};
use common::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const CODEX: &str = "7001aa00-0000-4000-8000-0000000000c1";
const CLAUDE: &str = "7001aa00-0000-4000-8000-0000000000c2";

/// Answers `tasks_find` after a pause, from its own thread; fails `task_delete`.
struct Host {
    specs: Vec<ToolSpec>,
    calls: Arc<Mutex<Vec<(String, String, Value)>>>,
}

impl ToolHost for Host {
    fn description(&self) -> &str {
        "Test tools"
    }
    fn specs(&self) -> &[ToolSpec] {
        &self.specs
    }
    fn call(&self, context: ToolContext, name: &str, args: Value, reply: ToolReply) {
        self.calls.lock().unwrap().push((context.chat, name.to_owned(), args.clone()));
        let name = name.to_owned();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(30));
            reply.send(if name == "task_delete" {
                ToolResult::failed("No task has id x.")
            } else {
                ToolResult::ok(format!("found {}", args["query"].as_str().unwrap_or("")))
            });
        });
    }
}

fn spec(name: &str) -> ToolSpec {
    ToolSpec {
        name: name.into(),
        description: format!("{name} for tests"),
        input_schema: json!({ "type": "object", "properties": {} }),
        defer: false,
    }
}

fn tool_rows(service: &ChatService, thread: &str) -> Vec<(String, ActivityStatus)> {
    record(service, thread).activities.iter().filter(|a| a.kind == ActivityKind::Tool).map(|a| (a.title.clone(), a.status)).collect()
}

#[test]
fn both_providers_call_the_app_tools() {
    let root = temp("tools");
    let vault = root.join("Vault");
    std::fs::create_dir_all(&vault).unwrap();
    use_fakes(&root);
    let calls = Arc::new(Mutex::new(Vec::new()));
    // The work log's wording comes from the app's registry; here, a stand-in.
    chat_runtime::tools::set_titles(Arc::new(|tool, _, running| match (tool, running) {
        ("tasks_find", false) => Some("Looked up tasks".into()),
        ("task_delete", false) => Some("Deleted a task".into()),
        _ => None,
    }));
    let mut service = ChatService::open(&vault, &root.join("support"), Arc::new(|| {})).unwrap();
    service.set_tools(
        Arc::new(Host { specs: vec![spec("tasks_find"), spec("task_delete")], calls: calls.clone() }),
        "Tasks and the schedule change through the second_brain task tools: task_add, task_update.",
    );

    // Codex: offered on thread/start, called through item/tool/call.
    command(&mut service, Command::Create { id: CODEX.into(), settings: SettingsPatch::default() });
    send_to(&mut service, CODEX, "u1", r#"TOOL tasks_find {"query":"run"} then TOOL task_delete {"id":"x"}"#);
    wait(&mut service, "Codex's tool calls", |s| idle_with(s, CODEX, 3));
    let log = log_of(&root.join("codex.jsonl"));
    let start = log.iter().find(|e| e["method"] == "thread/start").expect("thread/start");
    let offered = &start["params"]["dynamicTools"][0];
    assert_eq!(offered["name"], "second_brain");
    assert_eq!(
        offered["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect::<Vec<_>>(),
        ["tasks_find", "task_delete"]
    );
    assert!(
        start["params"]["developerInstructions"].as_str().unwrap().contains("task_add, task_update"),
        "the Tasks paragraph is in the instructions"
    );
    let results: Vec<&Value> = log.iter().filter(|e| e["method"] == "tool-result").collect();
    assert_eq!(results[0]["result"], json!({ "contentItems": [{ "type": "inputText", "text": "found run" }], "success": true }));
    assert_eq!(results[1]["result"]["success"], false);
    assert_eq!(replies(&service, CODEX)[1..3], ["Tool tasks_find answered.", "Tool task_delete failed."]);
    assert_eq!(
        tool_rows(&service, CODEX),
        [("Looked up tasks".to_owned(), ActivityStatus::Completed), ("Deleted a task".to_owned(), ActivityStatus::Failed)]
    );

    // Claude: listed by our MCP server, allowed without a card, answered over mcp_message.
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
    send_to(&mut service, CLAUDE, "u1", r#"Plan my day TOOL tasks_find {"query":"walk"}"#);
    wait(&mut service, "Claude's tool call", |s| idle_with(s, CLAUDE, 1));
    assert!(service.engine().thread(CLAUDE).unwrap().approvals.is_empty(), "no approval card for an app tool");
    let log = log_of(&root.join("claude.jsonl"));
    let mcp = log.iter().find(|e| e["type"] == "mcp").expect("the MCP handshake");
    assert_eq!(mcp["tools"], json!(["tasks_find", "task_delete"]));
    let result = log.iter().find(|e| e["type"] == "tool-result").expect("the tool result");
    assert_eq!(
        (result["allowed"].clone(), result["text"].clone(), result["isError"].clone()),
        (json!(true), json!("found walk"), json!(false))
    );
    assert!(replies(&service, CLAUDE)[0].ends_with("Tool tasks_find answered."), "{:?}", replies(&service, CLAUDE));
    assert_eq!(tool_rows(&service, CLAUDE), [("Looked up tasks".to_owned(), ActivityStatus::Completed)]);

    let names: Vec<(String, String)> = calls.lock().unwrap().iter().map(|(chat, n, _)| (chat.clone(), n.clone())).collect();
    assert_eq!(
        names,
        [(CODEX.into(), "tasks_find".into()), (CODEX.into(), "task_delete".into()), (CLAUDE.into(), "tasks_find".into())],
        "each call names its chat"
    );
    service.shutdown();
}
