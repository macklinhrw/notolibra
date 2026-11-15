//! A deterministic stand-in for `codex app-server` (newline-delimited
//! JSON-RPC on stdio): a Rust port of `archive/electron/scripts/fake-codex.mjs` with the same
//! prompt keywords, for the chat tests and the hidden chat check
//! (`NOTOLIBRA_CODEX_PATH`). Prompts are appended to `FAKE_CODEX_LOG`.
//!
//! Keywords: RUN COMMAND asks command approval, WRITE FILE file-change
//! approval, USE APP MCP consent the way Computer Use does, ASK ME a
//! question; `TOOL name {json}` calls an app tool and quotes its reply;
//! SLOW streams until interrupted or steered; BLOCKS streams a paragraph,
//! a list and a long paragraph word by word; FAIL fails the turn;
//! PAUSE waits 1.5 s; READ FILES reads two notes; SPAWN AGENT starts a
//! collab subagent (`collabAgentToolCall` spawnAgent) whose own thread runs
//! a turn and reports back; THREAD TURNS lists what
//! the thread remembers. New here: `SPEED=<tokens/s>` streams a long
//! Markdown reply (`WORDS=<n>`, default 5,000) for the performance checks.
//! `CONTEXT=<tokens>` reports that much context after the turn;
//! `thread/compact/start` compacts (`FAKE_CODEX_COMPACT_MS`), stopped by
//! `turn/interrupt`.
//!
//! `thread/revert` and `thread/fork` change what THREAD TURNS remembers;
//! with `FAKE_CODEX_HOME` set, thread histories are kept there so another
//! process (a forked chat's) can resume or fork them.
//!
//! `IGNORE STOP` streams for a minute ignoring `turn/interrupt`;
//! `RESOLVE ITSELF=<n>` asks n approvals and settles each with
//! `serverRequest/resolved`; `WARN ME` sends Codex's notices
//! (`warning`, `configWarning`, `deprecationNotice`, `model/rerouted`);
//! `RETRY ONCE` reports a stream error with `willRetry` first.
//!
//! With `FAKE_CODEX_LOCKS` set, a thread another live fake has loaded
//! can't be resumed ("already has an active writer"), and `SLOW EXIT` makes
//! the process take 800 ms to exit; a `<thread>.archived` file beside its
//! history makes `thread/resume` fail until `thread/unarchive`. `HOOK STOP`
//! ends the turn by a Stop hook (`hook/completed`), `PLAN` sends
//! `turn/plan/updated` twice, `IMAGE GEN` an `imageGeneration` item, and
//! `LATE AGENT` a subagent that finishes 1 s after the reply; `WARN ME`
//! also reports an MCP server that failed to start.
//!
//! `AT CAPACITY=<n>` ends the turn at capacity (`serverOverloaded`) and the
//! next n-1 continuations (turns with empty input) too; `AUTO REVIEW`
//! sends Auto's reviewer's decisions; `thread/goal/get`, `set` and `clear`
//! keep a goal per thread and report it (`thread/goal/updated`, `cleared`).
//!
//! `exec` answers a title run (generated chat titles; see [`exec`]).

use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Active {
    thread: String,
    turn: String,
    interrupted: bool,
    steered: Option<String>,
}

#[derive(Default)]
struct State {
    next_id: u64,
    pending: HashMap<String, Sender<Value>>,
    active: Option<Active>,
    history: HashMap<String, Vec<(String, String)>>,
    tokens: i64,
    /// Turns still to end at capacity (`AT CAPACITY=<n>`).
    capacity: u64,
    /// Each thread's goal (`thread/goal/*`).
    goals: HashMap<String, Value>,
}

#[derive(Clone)]
struct Fake {
    state: Arc<Mutex<State>>,
    out: Arc<Mutex<std::io::Stdout>>,
}

fn history_file(thread: &str) -> Option<std::path::PathBuf> {
    std::env::var_os("FAKE_CODEX_HOME").map(|home| std::path::PathBuf::from(home).join(format!("{thread}.json")))
}

fn load_history(thread: &str) -> Option<Vec<(String, String)>> {
    let text = std::fs::read_to_string(history_file(thread)?).ok()?;
    serde_json::from_str(&text).ok()
}

fn save_history(thread: &str, turns: &[(String, String)]) {
    if let Some(file) = history_file(thread) {
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
        let _ = std::fs::write(file, serde_json::to_string(turns).unwrap_or_default());
    }
}

/// With `FAKE_CODEX_LOCKS` set, a thread loaded by a live fake can't be
/// resumed by another (Codex's per-thread writer lock).
fn lock_file(thread: &str) -> Option<std::path::PathBuf> {
    std::env::var_os("FAKE_CODEX_LOCKS")?;
    history_file(thread).map(|f| f.with_extension("lock"))
}

/// Takes the thread's writer lock; `false` when another live process holds it.
fn take_lock(thread: &str) -> bool {
    let Some(file) = lock_file(thread) else { return true };
    if let Some(pid) = std::fs::read_to_string(&file).ok().and_then(|p| p.trim().parse::<i32>().ok())
        && pid != std::process::id() as i32
        && unsafe { libc::kill(pid, 0) } == 0
    {
        return false;
    }
    let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
    let _ = std::fs::write(&file, std::process::id().to_string());
    LOCKS.lock().unwrap().push(file);
    true
}

static LOCKS: Mutex<Vec<std::path::PathBuf>> = Mutex::new(Vec::new());
/// `SLOW EXIT` was asked: the process takes 800 ms to exit after its input closes.
static SLOW_EXIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A thread archived in another client (`<thread>.archived` beside its history).
fn archived_file(thread: &str) -> Option<std::path::PathBuf> {
    history_file(thread).map(|f| f.with_extension("archived"))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

impl Fake {
    fn send(&self, message: Value) {
        let mut out = self.out.lock().unwrap();
        let _ = writeln!(out, "{message}");
        let _ = out.flush();
    }

    fn notify(&self, method: &str, params: Value) {
        self.send(json!({ "method": method, "params": params }));
    }

    fn log(&self, entry: Value) {
        if let Ok(path) = std::env::var("FAKE_CODEX_LOG") {
            if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                // One write per line: chats run their own fake at once.
                let _ = file.write_all(format!("{entry}\n").as_bytes());
            }
        }
    }

    fn next_id(&self) -> u64 {
        let mut state = self.state.lock().unwrap();
        state.next_id += 1;
        state.next_id
    }

    /// A server request; waits for the client's answer.
    fn request(&self, method: &str, params: Value) -> Value {
        let id = format!("srv-{}", self.next_id());
        let (tx, rx) = mpsc::channel();
        self.state.lock().unwrap().pending.insert(id.clone(), tx);
        self.send(json!({ "id": id, "method": method, "params": params }));
        rx.recv().unwrap_or(Value::Null)
    }

    fn active_flags(&self) -> (bool, Option<String>) {
        let state = self.state.lock().unwrap();
        state.active.as_ref().map(|a| (a.interrupted, a.steered.clone())).unwrap_or((true, None))
    }

    fn agent(&self, thread: &str, turn: &str, item: &str, text: &str, pause: u64) {
        let empty = json!({ "type": "agentMessage", "id": item, "text": "", "phase": null, "memoryCitation": null, "delivery": null, "questions": null });
        self.notify("item/started", json!({ "threadId": thread, "turnId": turn, "startedAtMs": now_ms(), "item": empty }));
        for word in text.split_inclusive(' ') {
            sleep(pause);
            self.notify("item/agentMessage/delta", json!({ "threadId": thread, "turnId": turn, "itemId": item, "delta": word }));
        }
        let full = json!({ "type": "agentMessage", "id": item, "text": text, "phase": null, "memoryCitation": null, "delivery": null, "questions": null });
        self.notify("item/completed", json!({ "threadId": thread, "turnId": turn, "completedAtMs": now_ms(), "item": full }));
    }

    fn done(&self, thread: &str, turn: &str, status: &str) {
        self.state.lock().unwrap().active = None;
        let error = if status == "failed" { json!({ "message": "The fake model failed on purpose." }) } else { Value::Null };
        self.notify("turn/completed", json!({ "threadId": thread, "turn": { "id": turn, "items": [], "status": status, "error": error } }));
    }

    fn turn(&self, thread: String, turn: String, full: String) {
        // Keywords count in the user's own words, not in quoted or attached context.
        let prompt = full.split("\n\n<vault_context").next().unwrap_or("").to_owned();
        let first: String = prompt.lines().next().unwrap_or("").chars().take(120).collect();
        {
            let mut state = self.state.lock().unwrap();
            state.active = Some(Active { thread: thread.clone(), turn: turn.clone(), ..Default::default() });
            let turns = state.history.entry(thread.clone()).or_default();
            turns.push((turn.clone(), first.chars().take(60).collect()));
            save_history(&thread, turns);
        }
        self.notify(
            "turn/started",
            json!({ "threadId": thread, "turn": { "id": turn, "items": [], "status": "inProgress", "error": null } }),
        );
        if prompt.contains("FAIL") {
            return self.done(&thread, &turn, "failed");
        }
        // Usage limits as codex-cli 0.164.0 reports them (`account/rateLimits/updated`,
        // `ErrorNotification` with `codexErrorInfo`): `LIMITWARN` nears the 5-hour
        // limit; `LIMITHIT=<s>` reaches it, resetting in s seconds.
        let epoch = now_ms() / 1000;
        let window = |used: u64, resets: u64| json!({ "usedPercent": used, "windowDurationMins": 300, "resetsAt": resets });
        let weekly = json!({ "usedPercent": 22, "windowDurationMins": 10080, "resetsAt": epoch + 400_000 });
        if prompt.contains("LIMITWARN") {
            self.notify("account/rateLimits/updated", json!({ "rateLimits": { "limitId": "codex", "limitName": null, "normalModelSlug": null, "primary": window(86, epoch + 7200), "secondary": weekly, "credits": null, "individualLimit": null, "spendControlReached": null, "planType": "plus", "rateLimitReachedType": null } }));
        }
        if let Some(seconds) = keyword_number(&prompt, "LIMITHIT=") {
            self.notify("account/rateLimits/updated", json!({ "rateLimits": { "limitId": "codex", "limitName": null, "normalModelSlug": null, "primary": window(100, epoch + seconds), "secondary": weekly, "credits": null, "individualLimit": null, "spendControlReached": null, "planType": "plus", "rateLimitReachedType": "primary" } }));
            let error = json!({ "message": "You've hit your usage limit. Try again later.", "codexErrorInfo": "usageLimitExceeded", "additionalDetails": null, "misalignment": null });
            self.notify("error", json!({ "error": error, "willRetry": false, "threadId": thread, "turnId": turn }));
            self.state.lock().unwrap().active = None;
            return self.notify(
                "turn/completed",
                json!({ "threadId": thread, "turn": { "id": turn, "items": [], "status": "failed", "error": error } }),
            );
        }
        if prompt.contains("PAUSE") {
            sleep(1500);
        }
        // A continuation (empty input, after a turn ended at capacity).
        if full.trim().is_empty() {
            let left = {
                let mut state = self.state.lock().unwrap();
                state.capacity = state.capacity.saturating_sub(1);
                state.capacity
            };
            if left > 0 {
                return self.capacity_failure(&thread, &turn);
            }
            self.agent(&thread, &turn, &format!("msg-{turn}-continued"), "Continued after the capacity error.", 2);
            return self.done(&thread, &turn, "completed");
        }
        // `AT CAPACITY=<n>`: the turn and the next n-1 continuations end at capacity.
        if let Some(count) = keyword_number(&prompt, "AT CAPACITY=") {
            self.state.lock().unwrap().capacity = count;
            return self.capacity_failure(&thread, &turn);
        }
        // `AUTO REVIEW`: Auto's reviewer approves a command and denies a network call.
        if prompt.contains("AUTO REVIEW") {
            let review = |id: &str, action: Value, status: &str, rationale: Value| json!({ "threadId": thread, "turnId": turn, "reviewId": id, "startedAtMs": now_ms(), "completedAtMs": now_ms(), "decisionSource": "agent", "targetItemId": null, "action": action, "review": { "status": status, "riskLevel": "low", "rationale": rationale } });
            let command = json!({ "type": "command", "command": "ls Ideas", "cwd": "/vault", "source": "shell" });
            let network = json!({ "type": "networkAccess", "host": "example.com", "port": 443, "protocol": "https", "target": "https://example.com" });
            self.notify("item/autoApprovalReview/started", review("r1", command.clone(), "inProgress", Value::Null));
            self.notify("item/autoApprovalReview/completed", review("r1", command, "approved", json!("Lists a folder in the vault.")));
            self.notify("item/autoApprovalReview/completed", review("r2", network, "denied", json!("Not needed for the task.")));
        }
        if prompt.contains("SLOW EXIT") {
            SLOW_EXIT.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        // `HOOK STOP`: a Stop hook stops the turn, saying why.
        if prompt.contains("HOOK STOP") {
            self.notify("hook/completed", json!({ "threadId": thread, "turnId": turn, "run": { "id": "hook-1", "status": "stopped", "eventName": "stop", "source": "user", "entries": [{ "kind": "stop", "text": "Tests must pass first." }],
                "displayOrder": 0, "executionMode": "sync", "handlerType": "command", "scope": "turn", "sourcePath": "/tmp/hooks.json", "startedAt": 0 } }));
            return self.done(&thread, &turn, "interrupted");
        }
        // `PLAN`: the turn's task list, updated as it goes (`turn/plan/updated`).
        if prompt.contains("PLAN") {
            let plan = |a: &str, b: &str| json!({ "threadId": thread, "turnId": turn, "explanation": "Two steps.", "plan": [{ "step": "Read the notes", "status": a }, { "step": "Write the summary", "status": b }] });
            self.notify("turn/plan/updated", plan("inProgress", "pending"));
            sleep(30);
            self.notify("turn/plan/updated", plan("completed", "inProgress"));
        }
        // `IMAGE GEN`: Codex 0.166's `imageGeneration` item, saved to a file
        // (a 1×1 PNG in `FAKE_CODEX_HOME`, else the temp folder).
        if prompt.contains("IMAGE GEN") {
            let folder = std::env::var_os("FAKE_CODEX_HOME")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir)
                .join("generated_images");
            let _ = std::fs::create_dir_all(&folder);
            let saved = folder.join("fox.png");
            let _ = std::fs::write(&saved, PNG_1X1);
            let item = |status: &str, saved: Value| json!({ "type": "imageGeneration", "id": format!("img-{turn}"), "status": status, "revisedPrompt": "A red fox in snow", "savedPath": saved, "failure": null });
            self.notify("item/started", json!({ "threadId": thread, "turnId": turn, "item": item("inProgress", Value::Null) }));
            self.notify("item/completed", json!({ "threadId": thread, "turnId": turn, "item": item("completed", json!(saved)) }));
        }
        // `LATE AGENT`: a subagent that finishes 1 s after the reply ends; nothing in Codex wakes the parent.
        if prompt.contains("LATE AGENT") {
            let child = format!("late-{turn}");
            let call = format!("collab-{turn}");
            self.notify("item/completed", json!({ "threadId": thread, "turnId": turn, "item": { "type": "collabAgentToolCall", "id": call, "tool": "spawnAgent", "status": "completed", "senderThreadId": thread,
                "receiverThreadIds": [child], "prompt": "Check the links.", "model": "fake-model", "reasoningEffort": null, "agentsStates": { child.clone(): { "status": "running", "message": null } } } }));
            self.notify("thread/started", json!({ "thread": { "id": child, "parentThreadId": thread, "agentNickname": "Darwin", "agentRole": "explorer", "preview": "", "ephemeral": false } }));
            let child_turn = format!("{child}-t1");
            self.notify(
                "turn/started",
                json!({ "threadId": child, "turn": { "id": child_turn, "items": [], "status": "inProgress", "error": null } }),
            );
            let worker = self.clone();
            std::thread::spawn(move || {
                sleep(1000);
                worker.agent(&child, &child_turn, &format!("msg-{child}"), "Every link works.", 2);
                worker.notify(
                    "turn/completed",
                    json!({ "threadId": child, "turn": { "id": child_turn, "items": [], "status": "completed", "error": null } }),
                );
            });
        }
        // `IGNORE STOP` streams for a minute and never takes `turn/interrupt`
        // (an agent that loses the stop): only ending the process ends it.
        if prompt.contains("IGNORE STOP") {
            let item = format!("msg-{turn}-a");
            self.notify(
                "item/started",
                json!({ "threadId": thread, "turnId": turn, "item": { "type": "agentMessage", "id": item, "text": "" } }),
            );
            for _ in 0..1200 {
                sleep(50);
                self.notify("item/agentMessage/delta", json!({ "threadId": thread, "turnId": turn, "itemId": item, "delta": ". " }));
            }
            return self.done(&thread, &turn, "completed");
        }
        // `RESOLVE ITSELF=<n>` asks n command approvals and settles each itself
        // (`serverRequest/resolved`), as Codex does when a turn ends or Auto's
        // reviewer decides, without waiting for the client's answer.
        if let Some(count) = keyword_number(&prompt, "RESOLVE ITSELF=") {
            for n in 0..count {
                let id = format!("srv-{}", self.next_id());
                self.send(json!({ "id": id, "method": "item/commandExecution/requestApproval", "params": { "threadId": thread, "turnId": turn, "itemId": format!("cmd-{turn}-{n}"), "command": "ls", "cwd": "/vault" } }));
                sleep(5);
                self.notify("serverRequest/resolved", json!({ "threadId": thread, "requestId": id }));
            }
            self.agent(&thread, &turn, &format!("msg-{turn}-resolved"), &format!("Resolved {count} requests."), 8);
            return self.done(&thread, &turn, "completed");
        }
        // `WARN ME`: Codex's notices (a warning, a config warning, a deprecation, a reroute).
        if prompt.contains("WARN ME") {
            self.notify("warning", json!({ "threadId": thread, "message": "The fake model is warming up." }));
            self.notify("configWarning", json!({ "summary": "Unknown key in config.toml.", "details": "Remove `fake_key`." }));
            self.notify("deprecationNotice", json!({ "summary": "The fake flag is deprecated.", "details": null }));
            self.notify("model/rerouted", json!({ "threadId": thread, "turnId": turn, "fromModel": "fake-large", "toModel": "fake-model", "reason": "highRiskCyberActivity" }));
            self.notify("mcpServer/startupStatus/updated", json!({ "name": "linear", "status": "failed", "error": null, "failureReason": "reauthenticationRequired", "threadId": null }));
        }
        // `RETRY ONCE`: a stream error Codex retries by itself, then the reply.
        if prompt.contains("RETRY ONCE") {
            self.notify("error", json!({ "threadId": thread, "turnId": turn, "willRetry": true, "error": { "message": "stream disconnected before completion", "codexErrorInfo": null, "additionalDetails": null } }));
            sleep(50);
        }
        if let Some(speed) = keyword_number(&prompt, "SPEED=") {
            let words = keyword_number(&prompt, "WORDS=").unwrap_or(5000);
            let pause = 1000.0 / speed.max(1) as f64;
            let item = format!("msg-{turn}-long");
            let empty = json!({ "type": "agentMessage", "id": item, "text": "" });
            self.notify("item/started", json!({ "threadId": thread, "turnId": turn, "item": empty }));
            let text = long_reply(words as usize);
            let started = Instant::now();
            let mut sent = String::new();
            for (index, word) in text.split_inclusive(' ').enumerate() {
                if self.active_flags().0 {
                    break;
                }
                let due = started + Duration::from_secs_f64(pause * index as f64 / 1000.0);
                if let Some(wait) = due.checked_duration_since(Instant::now()) {
                    std::thread::sleep(wait);
                }
                sent.push_str(word);
                self.notify("item/agentMessage/delta", json!({ "threadId": thread, "turnId": turn, "itemId": item, "delta": word }));
            }
            self.notify(
                "item/completed",
                json!({ "threadId": thread, "turnId": turn, "item": { "type": "agentMessage", "id": item, "text": sent } }),
            );
            let interrupted = self.active_flags().0;
            return self.done(&thread, &turn, if interrupted { "interrupted" } else { "completed" });
        }
        let kinds: Vec<String> =
            full.match_indices("<context kind=\"").map(|(at, m)| full[at + m.len()..].split('"').next().unwrap_or("").to_owned()).collect();
        let remembered = if prompt.contains("THREAD TURNS") {
            let state = self.state.lock().unwrap();
            let turns = state.history.get(&thread).cloned().unwrap_or_default();
            let earlier: Vec<String> = turns[..turns.len().saturating_sub(1)].iter().map(|(_, first)| first.clone()).collect();
            format!(" Remembered: {}.", if earlier.is_empty() { "nothing".into() } else { earlier.join(" | ") })
        } else {
            String::new()
        };
        let context = if kinds.is_empty() { String::new() } else { format!(" with {} context", kinds.join(", ")) };
        let workspace = if full.contains("<workspace_state>") { " and workspace state" } else { "" };
        self.agent(&thread, &turn, &format!("msg-{turn}-a"), &format!("Received “{first}”{context}{workspace}.{remembered}"), 8);
        if prompt.contains("READ FILES") {
            let item = json!({ "type": "commandExecution", "id": format!("read-{turn}"), "command": "/bin/zsh -lc 'cat Welcome.md Ideas/Garden.md'", "cwd": "/vault", "status": "inProgress",
                "commandActions": [{ "type": "read", "command": "cat Welcome.md", "name": "Welcome.md", "path": "Welcome.md" }, { "type": "read", "command": "cat Ideas/Garden.md", "name": "Garden.md", "path": "Ideas/Garden.md" }],
                "aggregatedOutput": null, "exitCode": null });
            self.notify("item/started", json!({ "threadId": thread, "turnId": turn, "item": item }));
            let mut done = item.clone();
            done["status"] = json!("completed");
            done["aggregatedOutput"] = json!("# Welcome\n");
            done["exitCode"] = json!(0);
            self.notify("item/completed", json!({ "threadId": thread, "turnId": turn, "item": done }));
        }
        if prompt.contains("SPAWN AGENT") {
            let child = format!("agent-{turn}");
            let call = format!("collab-{turn}");
            let spawn = |status: &str, states: Value| {
                json!({ "type": "collabAgentToolCall", "id": call, "tool": "spawnAgent", "status": status, "senderThreadId": thread,
                "receiverThreadIds": [child], "prompt": "Check the garden notes for broken links.", "model": "fake-model", "reasoningEffort": null, "agentsStates": states })
            };
            self.notify("item/started", json!({ "threadId": thread, "turnId": turn, "item": spawn("inProgress", json!({ child.clone(): { "status": "pendingInit", "message": null } })) }));
            self.notify("thread/started", json!({ "thread": { "id": child, "parentThreadId": thread, "agentNickname": "Darwin", "agentRole": "explorer", "preview": "", "ephemeral": false } }));
            let child_turn = format!("{child}-t1");
            self.notify(
                "turn/started",
                json!({ "threadId": child, "turn": { "id": child_turn, "items": [], "status": "inProgress", "error": null } }),
            );
            self.agent(&child, &child_turn, &format!("msg-{child}-1"), "Checking the garden notes for broken links.", 8);
            let read = json!({ "type": "commandExecution", "id": format!("read-{child}"), "command": "/bin/zsh -lc 'cat Ideas/Garden.md'", "cwd": "/vault", "status": "completed",
                "commandActions": [{ "type": "read", "command": "cat Ideas/Garden.md", "name": "Garden.md", "path": "Ideas/Garden.md" }], "aggregatedOutput": "# Garden\n", "exitCode": 0 });
            self.notify("item/completed", json!({ "threadId": child, "turnId": child_turn, "item": read }));
            sleep(1500);
            self.agent(&child, &child_turn, &format!("msg-{child}-2"), "No broken links in Garden.md.", 8);
            self.notify(
                "turn/completed",
                json!({ "threadId": child, "turn": { "id": child_turn, "items": [], "status": "completed", "error": null } }),
            );
            self.notify("item/completed", json!({ "threadId": thread, "turnId": turn, "item": spawn("completed", json!({ child.clone(): { "status": "completed", "message": "No broken links in Garden.md." } })) }));
            self.agent(&thread, &turn, &format!("msg-{turn}-spawn"), "Darwin found no broken links.", 8);
        }
        // `REPLY WITH <text>` replies with the rest of that line, as given.
        if let Some(at) = prompt.find("REPLY WITH ") {
            let text = prompt[at + "REPLY WITH ".len()..].lines().next().unwrap_or("").to_owned();
            self.agent(&thread, &turn, &format!("msg-{turn}-reply"), &text, 8);
        }
        // `TOOL name {"json":"args"}` calls an app tool and quotes its reply.
        let mut seen = std::collections::HashMap::new();
        for (tool, args) in tool_calls(&prompt) {
            // A tool called again in the turn gets its own item.
            let n = *seen.entry(tool.clone()).and_modify(|n| *n += 1).or_insert(1);
            let again = if n == 1 { String::new() } else { format!("-{n}") };
            let id = format!("tool-{turn}-{tool}{again}");
            let item = json!({ "type": "dynamicToolCall", "id": id, "namespace": "second_brain", "tool": tool, "arguments": args, "status": "inProgress", "contentItems": null, "success": null });
            self.notify("item/started", json!({ "threadId": thread, "turnId": turn, "item": item }));
            let result = self.request("item/tool/call", json!({ "threadId": thread, "turnId": turn, "callId": item["id"], "namespace": "second_brain", "tool": tool, "arguments": args }));
            let success = result["success"] == json!(true);
            let mut done = item.clone();
            done["status"] = json!(if success { "completed" } else { "failed" });
            done["contentItems"] = result["contentItems"].clone();
            done["success"] = json!(success);
            self.notify("item/completed", json!({ "threadId": thread, "turnId": turn, "item": done }));
            self.log(json!({ "method": "tool-result", "tool": tool, "result": result }));
            self.agent(
                &thread,
                &turn,
                &format!("msg-{turn}-{tool}{again}"),
                &format!("Tool {tool} {}.", if success { "answered" } else { "failed" }),
                8,
            );
        }
        if prompt.contains("ASK ME") {
            let answer = self.request("item/tool/requestUserInput", json!({ "threadId": thread, "turnId": turn, "itemId": format!("ask-{turn}"), "isBlocking": true, "questions": [
                { "id": "tone", "header": "Tone", "question": "Which tone should the summary take?", "isOther": true, "isSecret": false, "options": [{ "label": "Formal", "description": "For sharing" }, { "label": "Casual", "description": "For yourself" }] }] }));
            self.log(json!({ "method": "user-input-answer", "answer": answer }));
            let chosen: Vec<String> = answer["answers"]["tone"]["answers"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
                .unwrap_or_default();
            self.agent(
                &thread,
                &turn,
                &format!("msg-{turn}-ask"),
                &format!("You chose {}.", if chosen.is_empty() { "nothing".into() } else { chosen.join(" + ") }),
                8,
            );
        }
        if prompt.contains("RUN COMMAND") {
            let item = json!({ "type": "commandExecution", "id": format!("cmd-{turn}"), "command": "/bin/zsh -lc 'ls Ideas'", "cwd": "/vault", "status": "inProgress",
                "commandActions": [{ "type": "listFiles", "command": "ls Ideas", "path": "Ideas" }], "aggregatedOutput": null, "exitCode": null });
            self.notify("item/started", json!({ "threadId": thread, "turnId": turn, "item": item }));
            let answer = self.request("item/commandExecution/requestApproval", json!({ "kind": "command", "threadId": thread, "turnId": turn, "itemId": item["id"], "reason": "List the Ideas folder?", "command": item["command"], "cwd": "/vault" }));
            let decision = answer["decision"].as_str().unwrap_or("");
            let accepted = decision == "accept" || decision == "acceptForSession";
            self.log(json!({ "method": "command-approval", "decision": decision }));
            let mut done = item.clone();
            done["status"] = json!(if accepted { "completed" } else { "declined" });
            done["aggregatedOutput"] = if accepted { json!("Garden.md\n") } else { Value::Null };
            done["exitCode"] = if accepted { json!(0) } else { Value::Null };
            self.notify("item/completed", json!({ "threadId": thread, "turnId": turn, "item": done }));
            if self.active_flags().0 {
                return self.done(&thread, &turn, "interrupted");
            }
            self.agent(
                &thread,
                &turn,
                &format!("msg-{turn}-b"),
                if accepted { "The folder contains Garden.md." } else { "You declined the command." },
                8,
            );
        }
        if prompt.contains("WRITE FILE") {
            let item = json!({ "type": "fileChange", "id": format!("patch-{turn}"), "changes": [{ "path": "/vault/Ideas/Garden.md", "kind": { "type": "update", "move_path": null }, "diff": "@@\n-old line\n+new line\n" }], "status": "inProgress" });
            self.notify("item/started", json!({ "threadId": thread, "turnId": turn, "item": item }));
            let answer = self.request(
                "item/fileChange/requestApproval",
                json!({ "threadId": thread, "turnId": turn, "itemId": item["id"], "reason": "Update the garden note?" }),
            );
            let mut done = item.clone();
            done["status"] = json!(if answer["decision"] == "accept" { "completed" } else { "declined" });
            self.notify("item/completed", json!({ "threadId": thread, "turnId": turn, "item": done }));
        }
        if prompt.contains("USE APP") {
            let answer = self.request("mcpServer/elicitation/request", json!({ "serverName": "computer-use", "threadId": thread, "turnId": null, "mode": "form", "message": "Allow Codex to use Zen?",
                "_meta": { "app_name": "Zen", "persist": ["session", "always"] }, "requestedSchema": { "type": "object", "properties": {}, "required": [] } }));
            self.log(json!({ "method": "elicitation-answer", "answer": answer }));
            let persist = answer["_meta"]["persist"].as_str().map(|p| format!(" {p}")).unwrap_or_default();
            self.agent(
                &thread,
                &turn,
                &format!("msg-{turn}-app"),
                &format!("App answer: {}{persist}.", answer["action"].as_str().unwrap_or("none")),
                8,
            );
        }
        if prompt.contains("BLOCKS") {
            // A paragraph, a tight list and a long paragraph, word by word.
            let text = format!(
                "Intro paragraph one.\n\n- item one\n- item two\n\nA final paragraph {}ends here.",
                "that streams slowly ".repeat(12)
            );
            self.agent(&thread, &turn, &format!("msg-{turn}-blocks"), &text, 40);
            return self.done(&thread, &turn, "completed");
        }
        if prompt.contains("SLOW") {
            for _ in 0..400 {
                let (interrupted, steered) = self.active_flags();
                if interrupted || steered.is_some() {
                    break;
                }
                sleep(25);
                self.notify(
                    "item/agentMessage/delta",
                    json!({ "threadId": thread, "turnId": turn, "itemId": format!("msg-{turn}-a"), "delta": ". " }),
                );
            }
            let (interrupted, steered) = self.active_flags();
            if let Some(steered) = steered {
                let words: String = steered.lines().next().unwrap_or("").chars().take(80).collect();
                self.agent(&thread, &turn, &format!("msg-{turn}-steer"), &format!("Steered by “{words}”."), 8);
                return self.done(&thread, &turn, "completed");
            }
            return self.done(&thread, &turn, if interrupted { "interrupted" } else { "completed" });
        }
        let tokens = {
            let mut state = self.state.lock().unwrap();
            state.tokens += 12000 + full.len() as i64;
            // `CONTEXT=<tokens>`: the context in use after this turn.
            if let Some(context) = keyword_number(&full, "CONTEXT=") {
                state.tokens = context as i64;
            }
            state.tokens
        };
        self.notify("thread/tokenUsage/updated", json!({ "threadId": thread, "turnId": turn, "tokenUsage": { "total": { "totalTokens": tokens * 2 }, "last": { "totalTokens": tokens }, "modelContextWindow": 200000 } }));
        self.done(&thread, &turn, "completed");
    }

    /// Ends the turn as Codex does when the model is at capacity.
    fn capacity_failure(&self, thread: &str, turn: &str) {
        let error = json!({ "message": "Selected model is at capacity. Please try a different model.", "codexErrorInfo": "serverOverloaded", "additionalDetails": null });
        self.notify("error", json!({ "threadId": thread, "turnId": turn, "willRetry": false, "error": error }));
        self.state.lock().unwrap().active = None;
        self.notify(
            "turn/completed",
            json!({ "threadId": thread, "turn": { "id": turn, "items": [], "status": "failed", "error": error } }),
        );
    }

    /// The goal as Codex reports it, and its notification.
    fn goal_value(&self, thread: &str, objective: &str, status: &str) -> Value {
        json!({ "threadId": thread, "objective": objective, "status": status, "createdAt": 0, "updatedAt": 0, "timeUsedSeconds": 0, "tokensUsed": 0, "tokenBudget": null })
    }

    fn compaction(&self, thread: String, turn: String) {
        self.state.lock().unwrap().active = Some(Active { thread: thread.clone(), turn: turn.clone(), ..Default::default() });
        self.notify(
            "turn/started",
            json!({ "threadId": thread, "turn": { "id": turn, "items": [], "status": "inProgress", "error": null } }),
        );
        let item = json!({ "type": "contextCompaction", "id": format!("compact-{turn}") });
        self.notify("item/started", json!({ "threadId": thread, "turnId": turn, "item": item }));
        // `turn/interrupt` stops it (a message sent past it).
        let mut left: u64 = std::env::var("FAKE_CODEX_COMPACT_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
        while left > 0 && !self.active_flags().0 {
            sleep(left.min(20));
            left = left.saturating_sub(20);
        }
        if self.active_flags().0 {
            return self.done(&thread, &turn, "interrupted");
        }
        self.state.lock().unwrap().active = None;
        self.notify("item/completed", json!({ "threadId": thread, "turnId": turn, "item": item }));
        self.state.lock().unwrap().tokens = 3000;
        self.notify("thread/tokenUsage/updated", json!({ "threadId": thread, "turnId": turn, "tokenUsage": { "total": { "totalTokens": 90000 }, "last": { "totalTokens": 3000 }, "modelContextWindow": 200000 } }));
        self.notify(
            "turn/completed",
            json!({ "threadId": thread, "turn": { "id": turn, "items": [], "status": "completed", "error": null } }),
        );
    }
}

/// A 1×1 transparent PNG.
const PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
    0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0xDA, 0x63,
    0x64, 0x60, 0xF8, 0x5F, 0x0F, 0x00, 0x02, 0x87, 0x01, 0x80, 0xEB, 0x47, 0xBA, 0x92, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44,
    0xAE, 0x42, 0x60, 0x82,
];

/// `TOOL name {json}` calls in a prompt, in order.
fn tool_calls(prompt: &str) -> Vec<(String, Value)> {
    let mut calls = Vec::new();
    let mut rest = prompt;
    while let Some(at) = rest.find("TOOL ") {
        rest = &rest[at + 5..];
        let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        let after = &rest[name.len()..];
        let Some(json) = after.strip_prefix(' ').filter(|j| j.starts_with('{')) else { continue };
        if let Some(Ok(args)) = serde_json::Deserializer::from_str(json).into_iter::<Value>().next()
            && !name.is_empty()
        {
            calls.push((name, args));
        }
    }
    calls
}

fn keyword_number(prompt: &str, key: &str) -> Option<u64> {
    let at = prompt.find(key)?;
    prompt[at + key.len()..].chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok()
}

/// A long reply with the blocks replies have: headings, paragraphs, lists,
/// code, a table, a quote, inline marks and wiki links.
fn long_reply(words: usize) -> String {
    let sentences = [
        "Evergreen notes grow slowly, and each one links to the ideas around it so the garden becomes a map.",
        "A **reading list** is only useful when it says why each book is on it and what question it answers.",
        "The `index` note keeps the [[Ideas/Garden|garden]] tidy, and ==highlights== mark what still needs work.",
        "When a note splits in two, both halves keep the links that pointed at the original, so nothing is lost.",
    ];
    let mut out = String::new();
    let mut count = 0;
    let mut section = 0;
    while count < words {
        section += 1;
        out.push_str(&format!("## Section {section}\n\n"));
        for paragraph in 0..3 {
            for s in 0..4 {
                out.push_str(sentences[(section + paragraph + s) % sentences.len()]);
                out.push(' ');
            }
            out.push_str("\n\n");
        }
        out.push_str("- First point about the garden\n- Second point, with `code`\n  - A nested detail\n- Third point\n\n");
        if section % 2 == 0 {
            out.push_str("```rust\nfn grow(note: &Note) -> Vec<Link> {\n    note.links().filter(|l| l.alive()).collect()\n}\n```\n\n");
        } else {
            out.push_str("| Note | Links | State |\n| --- | --- | --- |\n| Garden | 12 | growing |\n| Index | 40 | tidy |\n\n> A quoted line from the reading.\n\n");
        }
        count = out.split_whitespace().count();
    }
    out
}

/// `codex exec … --output-last-message <file> -` (a title run): the prompt
/// from stdin, the answer `{"title": …}` with the prompt's last
/// `TITLE[words]` written to the file. `TITLEDELAY` waits 3 s first and
/// `TITLEBROKEN` fails. A note-suggestion schema also gets the prompt's last
/// `TAGS[a,b]` and `RELATED[A|B]`. `codex mcp list --json` lists no servers.
fn exec(args: &[String]) {
    let mut prompt = String::new();
    let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut prompt);
    if let Ok(path) = std::env::var("FAKE_CODEX_LOG")
        && let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path)
    {
        let _ = file.write_all(
            format!("{}\n", json!({ "method": "exec", "args": args, "cwd": std::env::current_dir().ok(), "prompt": prompt })).as_bytes(),
        );
    }
    if prompt.contains("TITLEDELAY") {
        std::thread::sleep(Duration::from_millis(3000));
    }
    if prompt.contains("TITLEBROKEN") {
        eprintln!("ERROR: the model is unavailable");
        std::process::exit(1);
    }
    let title = prompt
        .rmatch_indices("TITLE[")
        .find_map(|(at, _)| prompt[at + 6..].find(']').map(|end| prompt[at + 6..at + 6 + end].to_owned()))
        .unwrap_or_default();
    // A note-suggestion schema (one asking for `tags`): `TAGS[a,b]` and `RELATED[A|B]` too.
    let schema = args
        .iter()
        .position(|a| a == "--output-schema")
        .and_then(|i| args.get(i + 1))
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();
    let answer = if schema.contains("\"tags\"") {
        let list = |marker: &str, split: char| -> Vec<String> {
            let inside = prompt
                .rmatch_indices(marker)
                .find_map(|(at, _)| {
                    prompt[at + marker.len()..].find(']').map(|end| prompt[at + marker.len()..at + marker.len() + end].to_owned())
                })
                .unwrap_or_default();
            inside.split(split).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
        };
        json!({ "title": title, "tags": list("TAGS[", ','), "related": list("RELATED[", '|') })
    } else {
        json!({ "title": title })
    };
    let out = args.iter().position(|a| a == "--output-last-message" || a == "-o").and_then(|i| args.get(i + 1));
    if let Some(out) = out {
        let _ = std::fs::write(out, answer.to_string());
    }
    println!("{answer}");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("exec") {
        exec(&args);
        return;
    }
    if args.iter().any(|a| a == "mcp") {
        println!("[]");
        return;
    }
    if std::env::args().nth(1).as_deref() != Some("app-server") {
        eprintln!("usage: fake-codex app-server");
        std::process::exit(2);
    }
    let fake = Fake { state: Arc::new(Mutex::new(State::default())), out: Arc::new(Mutex::new(std::io::stdout())) };
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        let id = message.get("id").cloned();
        let method = message.get("method").and_then(Value::as_str).map(str::to_owned);
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let Some(method) = method else {
            if let Some(id) = id.as_ref().and_then(Value::as_str)
                && let Some(waiter) = fake.state.lock().unwrap().pending.remove(id)
            {
                let _ = waiter.send(message.get("result").cloned().unwrap_or(Value::Null));
            }
            continue;
        };
        let reply = |result: Value| fake.send(json!({ "id": id, "result": result }));
        let fail = |code: i64, message: String| fake.send(json!({ "id": id, "error": { "code": code, "message": message } }));
        match method.as_str() {
            // `FAKE_CODEX_VERSION` stands in for a newer CLI (Auto needs 0.164.0).
            "initialize" => reply(
                json!({ "userAgent": format!("fake_codex/{} (test)", std::env::var("FAKE_CODEX_VERSION").unwrap_or_else(|_| "0.0.1".into())), "codexHome": "/tmp", "platformFamily": "unix", "platformOs": "macos" }),
            ),
            "initialized" => {}
            "account/read" => reply(json!({ "account": { "type": "apiKey" }, "requiresOpenaiAuth": false })),
            "model/list" => reply(json!({ "nextCursor": null, "data": [
                { "id": "fake-model", "model": "fake-model", "displayName": "Fake model", "description": "Deterministic test replies", "hidden": false, "isDefault": true,
                  "supportedReasoningEfforts": [{ "reasoningEffort": "low", "description": "" }, { "reasoningEffort": "high", "description": "" }], "defaultReasoningEffort": "low" },
                { "id": "fake-large", "model": "fake-large", "displayName": "Fake large", "description": "Another test model", "hidden": false, "isDefault": false,
                  "supportedReasoningEfforts": [{ "reasoningEffort": "medium", "description": "" }], "defaultReasoningEffort": "medium" }] })),
            "thread/start" => {
                let thread = format!("thread-{}-{}", now_ms(), fake.next_id());
                fake.log(json!({ "method": method, "params": params }));
                take_lock(&thread);
                reply(
                    json!({ "thread": { "id": thread }, "model": params.get("model").cloned().unwrap_or(json!("fake-model")), "cwd": params["cwd"] }),
                );
            }
            // Goals (`thread/goal/*`), kept per thread in memory.
            "thread/goal/get" => {
                let goal = fake.state.lock().unwrap().goals.get(params["threadId"].as_str().unwrap_or("")).cloned();
                reply(json!({ "goal": goal }));
            }
            "thread/goal/set" => {
                fake.log(json!({ "method": method, "params": params }));
                let thread = params["threadId"].as_str().unwrap_or("").to_owned();
                let current = fake.state.lock().unwrap().goals.get(&thread).cloned();
                let objective = params["objective"]
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| current.as_ref().and_then(|g| g["objective"].as_str().map(str::to_owned)));
                match objective {
                    Some(objective) => {
                        let status = params["status"]
                            .as_str()
                            .or_else(|| current.as_ref().and_then(|g| g["status"].as_str()))
                            .unwrap_or("active")
                            .to_owned();
                        let goal = fake.goal_value(&thread, &objective, &status);
                        fake.state.lock().unwrap().goals.insert(thread.clone(), goal.clone());
                        reply(json!({ "goal": goal }));
                        fake.notify("thread/goal/updated", json!({ "threadId": thread, "turnId": null, "goal": goal }));
                    }
                    None => fail(-32600, "No goal to update.".into()),
                }
            }
            "thread/goal/clear" => {
                fake.log(json!({ "method": method, "params": params }));
                let thread = params["threadId"].as_str().unwrap_or("").to_owned();
                let cleared = fake.state.lock().unwrap().goals.remove(&thread).is_some();
                reply(json!({ "cleared": cleared }));
                if cleared {
                    fake.notify("thread/goal/cleared", json!({ "threadId": thread }));
                }
            }
            "thread/unarchive" => {
                if let Some(file) = params["threadId"].as_str().and_then(archived_file) {
                    let _ = std::fs::remove_file(file);
                }
                reply(json!({}));
            }
            "thread/resume" => {
                fake.log(json!({ "method": method, "params": params }));
                let thread = params["threadId"].as_str().unwrap_or("");
                if archived_file(thread).is_some_and(|f| f.exists()) {
                    fail(-32600, format!("session {thread} is archived; run `codex unarchive {thread}` first"));
                    continue;
                }
                if !take_lock(thread) {
                    fail(-32600, format!("thread {thread} already has an active writer"));
                    continue;
                }
                match params["threadId"].as_str() {
                    Some(thread) if thread.starts_with("thread-") => {
                        if let Some(turns) = load_history(thread) {
                            fake.state.lock().unwrap().history.insert(thread.to_owned(), turns);
                        }
                        reply(json!({ "thread": { "id": thread }, "model": "fake-model", "cwd": params["cwd"] }))
                    }
                    other => fail(-32600, format!("no rollout found for thread id {}", other.unwrap_or(""))),
                }
            }
            "thread/revert" => {
                fake.log(json!({ "method": method, "params": params }));
                let thread = params["threadId"].as_str().unwrap_or("").to_owned();
                let before = params["beforeTurnId"].as_str().unwrap_or("");
                let mut state = fake.state.lock().unwrap();
                let turns = state.history.entry(thread.clone()).or_default();
                match turns.iter().position(|(turn, _)| turn == before) {
                    Some(at) => {
                        turns.truncate(at);
                        save_history(&thread, turns);
                        drop(state);
                        reply(json!({}))
                    }
                    None => {
                        drop(state);
                        fail(-32600, format!("turn {before} not found in thread {thread}"))
                    }
                }
            }
            "thread/fork" => {
                fake.log(json!({ "method": method, "params": params }));
                let source = params["threadId"].as_str().unwrap_or("").to_owned();
                let last = params["lastTurnId"].as_str().map(str::to_owned);
                let known = fake.state.lock().unwrap().history.get(&source).cloned().or_else(|| load_history(&source));
                match known {
                    Some(turns) => {
                        let kept: Vec<(String, String)> = match last.and_then(|l| turns.iter().position(|(turn, _)| *turn == l)) {
                            Some(at) => turns[..=at].to_vec(),
                            None => turns,
                        };
                        let thread = format!("thread-{}-{}", now_ms(), fake.next_id());
                        save_history(&thread, &kept);
                        fake.state.lock().unwrap().history.insert(thread.clone(), kept);
                        reply(json!({ "thread": { "id": thread }, "model": "fake-model", "cwd": params["cwd"] }))
                    }
                    None => fail(-32600, format!("no rollout found for thread id {source}")),
                }
            }
            "turn/start" => {
                let turn = format!("turn-{}-{}", std::process::id(), fake.next_id());
                let input = params["input"].as_array().cloned().unwrap_or_default();
                let prompt: Vec<String> = input.iter().map(|i| i["text"].as_str().unwrap_or("").to_owned()).collect();
                let prompt = prompt.join("\n");
                let images: Vec<Value> = input.iter().filter(|i| i["type"] == "localImage").map(|i| i["path"].clone()).collect();
                let mut logged = params.clone();
                logged["prompt"] = json!(prompt);
                logged["images"] = json!(images);
                fake.log(json!({ "method": method, "turnId": turn, "params": logged }));
                reply(json!({ "turn": { "id": turn, "items": [], "status": "inProgress", "error": null } }));
                let worker = fake.clone();
                let thread = params["threadId"].as_str().unwrap_or("").to_owned();
                std::thread::spawn(move || worker.turn(thread, turn, prompt));
            }
            "skills/list" => reply(json!({ "data": [{ "cwd": params["cwds"][0], "errors": [], "skills": [
                { "name": "brain", "description": "Works with the personal knowledge vault.", "path": "/skills/brain/SKILL.md", "scope": "user", "enabled": true, "interface": { "displayName": "Brain", "shortDescription": "Vault notes and wiki" } }] }] })),
            "account/rateLimits/read" => {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                reply(
                    json!({ "rateLimits": { "limitId": "codex", "primary": { "usedPercent": 18, "windowDurationMins": 300, "resetsAt": now + 270 * 60 }, "secondary": { "usedPercent": 42, "windowDurationMins": 10080, "resetsAt": now + 2 * 86_400 }, "planType": "plus" }, "rateLimitResetCredits": { "availableCount": 1 } }),
                )
            }
            // The Usage page's "Use reset" (T3's reset credits).
            "account/rateLimitResetCredit/consume" => {
                fake.log(json!({ "method": method, "params": params }));
                reply(
                    json!({ "outcome": if params["idempotencyKey"].as_str().is_some_and(|k| !k.is_empty()) { "reset" } else { "noCredit" } }),
                );
            }
            "thread/compact/start" => {
                fake.log(json!({ "method": method, "params": params }));
                reply(json!({}));
                let worker = fake.clone();
                let thread = params["threadId"].as_str().unwrap_or("").to_owned();
                let turn = format!("turn-{}-{}", std::process::id(), fake.next_id());
                std::thread::spawn(move || worker.compaction(thread, turn));
            }
            "turn/steer" => {
                let prompt: Vec<String> = params["input"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .map(|i| i["text"].as_str().unwrap_or("").to_owned())
                    .collect();
                let mut state = fake.state.lock().unwrap();
                match state.active.as_mut().filter(|a| params["expectedTurnId"] == a.turn.as_str()) {
                    Some(active) => {
                        active.steered = Some(prompt.join("\n"));
                        let turn = active.turn.clone();
                        drop(state);
                        reply(json!({ "turnId": turn }));
                    }
                    None => {
                        drop(state);
                        fail(-32600, "No active turn to steer.".into());
                    }
                }
            }
            "turn/interrupt" => {
                fake.log(json!({ "method": method, "params": params }));
                let waiting: Vec<Sender<Value>> = {
                    let mut state = fake.state.lock().unwrap();
                    if let Some(active) = state.active.as_mut() {
                        active.interrupted = true;
                    }
                    state.pending.drain().map(|(_, w)| w).collect()
                };
                for waiter in waiting {
                    let _ = waiter.send(json!({ "decision": "cancel" }));
                }
                reply(json!({}));
            }
            _ => match id {
                Some(_) => fail(-32601, format!("Method not found: {method}")),
                None => {}
            },
        }
    }
    let _ = fake.state.lock().unwrap().active.as_ref().map(|a| (&a.thread, &a.turn));
    // Input closed: the app server exits (slowly, if asked), letting go of its threads.
    if SLOW_EXIT.load(std::sync::atomic::Ordering::SeqCst) {
        sleep(800);
    }
    for file in LOCKS.lock().unwrap().drain(..) {
        let _ = std::fs::remove_file(file);
    }
}
