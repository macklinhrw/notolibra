//! A deterministic stand-in for `codex app-server` (newline-delimited
//! JSON-RPC on stdio): a Rust port of `scripts/fake-codex.mjs` with the same
//! prompt keywords, for the chat tests and the hidden chat check
//! (`NOTOLIBRA_CODEX_PATH`). Prompts are appended to `FAKE_CODEX_LOG`.
//!
//! Keywords: RUN COMMAND asks command approval, WRITE FILE file-change
//! approval, USE APP MCP consent the way Computer Use does, ASK ME a
//! question; SLOW streams until interrupted or steered; FAIL fails the turn;
//! PAUSE waits 1.5 s; READ FILES reads two notes; THREAD TURNS lists what
//! the thread remembers. New here: `SPEED=<tokens/s>` streams a long
//! Markdown reply (`WORDS=<n>`, default 5,000) for the performance checks.
//!
//! `thread/revert` and `thread/fork` change what THREAD TURNS remembers;
//! with `FAKE_CODEX_HOME` set, thread histories are kept there so another
//! process (a forked chat's) can resume or fork them.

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
                let _ = writeln!(file, "{entry}");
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
        self.notify("turn/started", json!({ "threadId": thread, "turn": { "id": turn, "items": [], "status": "inProgress", "error": null } }));
        if prompt.contains("FAIL") {
            return self.done(&thread, &turn, "failed");
        }
        if prompt.contains("PAUSE") {
            sleep(1500);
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
            self.notify("item/completed", json!({ "threadId": thread, "turnId": turn, "item": { "type": "agentMessage", "id": item, "text": sent } }));
            let interrupted = self.active_flags().0;
            return self.done(&thread, &turn, if interrupted { "interrupted" } else { "completed" });
        }
        let kinds: Vec<String> = full.match_indices("<context kind=\"").map(|(at, m)| full[at + m.len()..].split('"').next().unwrap_or("").to_owned()).collect();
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
        if prompt.contains("ASK ME") {
            let answer = self.request("item/tool/requestUserInput", json!({ "threadId": thread, "turnId": turn, "itemId": format!("ask-{turn}"), "isBlocking": true, "questions": [
                { "id": "tone", "header": "Tone", "question": "Which tone should the summary take?", "isOther": true, "isSecret": false, "options": [{ "label": "Formal", "description": "For sharing" }, { "label": "Casual", "description": "For yourself" }] }] }));
            self.log(json!({ "method": "user-input-answer", "answer": answer }));
            let chosen: Vec<String> = answer["answers"]["tone"]["answers"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default();
            self.agent(&thread, &turn, &format!("msg-{turn}-ask"), &format!("You chose {}.", if chosen.is_empty() { "nothing".into() } else { chosen.join(" + ") }), 8);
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
            self.agent(&thread, &turn, &format!("msg-{turn}-b"), if accepted { "The folder contains Garden.md." } else { "You declined the command." }, 8);
        }
        if prompt.contains("WRITE FILE") {
            let item = json!({ "type": "fileChange", "id": format!("patch-{turn}"), "changes": [{ "path": "/vault/Ideas/Garden.md", "kind": { "type": "update", "move_path": null }, "diff": "@@\n-old line\n+new line\n" }], "status": "inProgress" });
            self.notify("item/started", json!({ "threadId": thread, "turnId": turn, "item": item }));
            let answer = self.request("item/fileChange/requestApproval", json!({ "threadId": thread, "turnId": turn, "itemId": item["id"], "reason": "Update the garden note?" }));
            let mut done = item.clone();
            done["status"] = json!(if answer["decision"] == "accept" { "completed" } else { "declined" });
            self.notify("item/completed", json!({ "threadId": thread, "turnId": turn, "item": done }));
        }
        if prompt.contains("USE APP") {
            let answer = self.request("mcpServer/elicitation/request", json!({ "serverName": "computer-use", "threadId": thread, "turnId": null, "mode": "form", "message": "Allow Codex to use Zen?",
                "_meta": { "app_name": "Zen", "persist": ["session", "always"] }, "requestedSchema": { "type": "object", "properties": {}, "required": [] } }));
            self.log(json!({ "method": "elicitation-answer", "answer": answer }));
            let persist = answer["_meta"]["persist"].as_str().map(|p| format!(" {p}")).unwrap_or_default();
            self.agent(&thread, &turn, &format!("msg-{turn}-app"), &format!("App answer: {}{persist}.", answer["action"].as_str().unwrap_or("none")), 8);
        }
        if prompt.contains("SLOW") {
            for _ in 0..400 {
                let (interrupted, steered) = self.active_flags();
                if interrupted || steered.is_some() {
                    break;
                }
                sleep(25);
                self.notify("item/agentMessage/delta", json!({ "threadId": thread, "turnId": turn, "itemId": format!("msg-{turn}-a"), "delta": ". " }));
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
            state.tokens
        };
        self.notify("thread/tokenUsage/updated", json!({ "threadId": thread, "turnId": turn, "tokenUsage": { "total": { "totalTokens": tokens * 2 }, "last": { "totalTokens": tokens }, "modelContextWindow": 200000 } }));
        self.done(&thread, &turn, "completed");
    }

    fn compaction(&self, thread: String, turn: String) {
        self.notify("turn/started", json!({ "threadId": thread, "turn": { "id": turn, "items": [], "status": "inProgress", "error": null } }));
        let item = json!({ "type": "contextCompaction", "id": format!("compact-{turn}") });
        self.notify("item/started", json!({ "threadId": thread, "turnId": turn, "item": item }));
        sleep(std::env::var("FAKE_CODEX_COMPACT_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(40));
        self.notify("item/completed", json!({ "threadId": thread, "turnId": turn, "item": item }));
        self.state.lock().unwrap().tokens = 3000;
        self.notify("thread/tokenUsage/updated", json!({ "threadId": thread, "turnId": turn, "tokenUsage": { "total": { "totalTokens": 90000 }, "last": { "totalTokens": 3000 }, "modelContextWindow": 200000 } }));
        self.notify("turn/completed", json!({ "threadId": thread, "turn": { "id": turn, "items": [], "status": "completed", "error": null } }));
    }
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

fn main() {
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
            "initialize" => reply(json!({ "userAgent": "fake_codex/0.0.1 (test)", "codexHome": "/tmp", "platformFamily": "unix", "platformOs": "macos" })),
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
                reply(json!({ "thread": { "id": thread }, "model": params.get("model").cloned().unwrap_or(json!("fake-model")), "cwd": params["cwd"] }));
            }
            "thread/resume" => {
                fake.log(json!({ "method": method, "params": params }));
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
            "account/rateLimits/read" => reply(json!({ "rateLimits": { "limitId": "codex", "primary": { "usedPercent": 18, "windowDurationMins": 300 }, "secondary": { "usedPercent": 42, "windowDurationMins": 10080 }, "planType": "plus" } })),
            "thread/compact/start" => {
                fake.log(json!({ "method": method, "params": params }));
                reply(json!({}));
                let worker = fake.clone();
                let thread = params["threadId"].as_str().unwrap_or("").to_owned();
                let turn = format!("turn-{}-{}", std::process::id(), fake.next_id());
                std::thread::spawn(move || worker.compaction(thread, turn));
            }
            "turn/steer" => {
                let prompt: Vec<String> = params["input"].as_array().cloned().unwrap_or_default().iter().map(|i| i["text"].as_str().unwrap_or("").to_owned()).collect();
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
}
