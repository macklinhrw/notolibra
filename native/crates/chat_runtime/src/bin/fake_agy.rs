//! A scripted `agy acp` (Antigravity's Agent Client Protocol server, as
//! 1.5.13 speaks it: the recorded sessions in
//! `tests/fixtures/antigravity`), for the hidden chat check
//! (`NOTOLIBRA_CHAT_TEST=antigravity`). No model and no Google account.
//!
//! - `initialize` reports `FAKE_AGY_VERSION` (default 1.5.13) and system
//!   prompt appending; `session/new` and `session/resume` answer three
//!   models (Gemini 4 Neon with four thinking levels, Gemini 3.8 Flash, Claude
//!   Opus 5.5), agy's modes, then its commands and one skill.
//! - A prompt replies "Antigravity received “<text>” on <model> at <level>."
//!   in three chunks after a thought. One that says "run" first runs
//!   `ls Garden`, asking permission; allowed, it prints `Garden.md`.
//!   `/compact` shrinks the meter. `session/cancel` ends a waiting prompt
//!   as cancelled.
//! - `FAKE_AGY_LOG`: one JSON line per request (method and params).

use serde_json::{Value, json};
use std::io::{BufRead, Write};

struct Agent {
    out: std::io::Stdout,
    log: Option<std::fs::File>,
    mcp_url: Option<String>,
    model: String,
    level: String,
    mode: String,
    sessions: u32,
    asks: u32,
    used: i64,
}

impl Agent {
    fn send(&mut self, message: Value) {
        let mut line = serde_json::to_vec(&message).unwrap();
        line.push(b'\n');
        let _ = self.out.write_all(&line);
        let _ = self.out.flush();
    }

    fn update(&mut self, session: &str, update: Value) {
        self.send(json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": session, "update": update } }));
    }

    fn note(&mut self, message: &Value) {
        if let Some(log) = self.log.as_mut() {
            let _ = writeln!(log, "{}", json!({ "method": message["method"], "params": message["params"] }));
        }
    }

    fn config(&self) -> Value {
        let levels: Vec<Value> = match self.model.as_str() {
            "gemini-4-neon" => ["low", "medium", "high", "xhigh"].iter().map(|l| json!({ "value": l, "name": l })).collect(),
            _ => ["low", "medium", "high"].iter().map(|l| json!({ "value": l, "name": l })).collect(),
        };
        json!([
            { "id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": self.model, "options": [
                { "value": "gemini-4-neon", "name": "Gemini 4 Neon" },
                { "value": "gemini-3.8-flash", "name": "Gemini 3.8 Flash" },
                { "value": "claude-opus-5-5", "name": "Claude Opus 5.5" }
            ] },
            { "id": "thought_level", "name": "Thinking Level", "category": "thought_level", "type": "select", "currentValue": self.level, "options": levels },
            { "id": "mode", "name": "Mode", "category": "mode", "type": "select", "currentValue": self.mode, "options": [
                { "value": "default", "name": "Default" }, { "value": "accept-edits", "name": "Accept edits" },
                { "value": "auto", "name": "Auto" }, { "value": "plan", "name": "Plan" }
            ] }
        ])
    }

    fn opened(&mut self, id: &Value, session: &str) {
        let available: Vec<Value> = ["neon-high", "neon-xhigh", "neon-medium", "neon-low"]
            .iter()
            .map(|l| format!("gemini-4-{l}"))
            .chain(["gemini-3.8-flash-high", "gemini-3.8-flash-medium", "gemini-3.8-flash-low"].map(str::to_owned))
            .chain(["claude-opus-5-5-low", "claude-opus-5-5-medium", "claude-opus-5-5-high"].map(str::to_owned))
            .map(|m| json!({ "modelId": m, "name": m }))
            .collect();
        let result = json!({
            "sessionId": session,
            "models": { "availableModels": available, "currentModelId": "gemini-4-neon-high" },
            "modes": { "currentModeId": self.mode, "availableModes": [{ "id": "default" }, { "id": "accept-edits" }, { "id": "auto" }, { "id": "plan" }] },
            "configOptions": self.config(),
        });
        self.send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
        self.update(
            session,
            json!({ "sessionUpdate": "available_commands_update", "availableCommands": [
                { "name": "goal", "description": "Run until the specified goal is completely finished." },
                { "name": "compact", "description": "Compact the conversation now." },
                { "name": "plan", "description": "Plan carefully before executing a task." },
                { "name": "garden-skill", "description": "Tends the garden notes." }
            ] }),
        );
        self.update(session, json!({ "sessionUpdate": "usage_update", "used": 0, "size": 1_048_576 }));
    }

    /// Waits for the answer to our request `id`; `None` when the prompt was cancelled first.
    fn answer(&mut self, lines: &mut impl Iterator<Item = String>, id: &str) -> Option<Value> {
        for line in lines.by_ref() {
            let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
            if message.get("method").and_then(Value::as_str) == Some("session/cancel") {
                self.note(&message);
                return None;
            }
            if message.get("id").and_then(Value::as_str) == Some(id) && message.get("method").is_none() {
                return message.get("result").cloned();
            }
        }
        None
    }

    fn prompt(&mut self, id: &Value, params: &Value, lines: &mut impl Iterator<Item = String>) {
        let session = params["sessionId"].as_str().unwrap_or("").to_owned();
        let text: String = params["prompt"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["type"] == "text")
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        // The user's words come first; the app's context blocks follow.
        let words = text.split("\n\n").next().unwrap_or(&text).trim().to_owned();
        // A title or suggestion run (`antigravity::one_shot`): a JSON answer.
        if words.starts_with("Use only the input below.") {
            let reply = json!({ "title": "Garden listing" }).to_string();
            self.update(&session, json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": reply } }));
            return self.send(json!({ "jsonrpc": "2.0", "id": id, "result": { "stopReason": "end_turn" } }));
        }
        if words == "/compact" {
            self.used = (self.used / 4).max(1000);
            self.update(&session, json!({ "sessionUpdate": "usage_update", "used": self.used, "size": 1_048_576 }));
            return self.send(json!({ "jsonrpc": "2.0", "id": id, "result": { "stopReason": "end_turn" } }));
        }
        self.update(
            &session,
            json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "Looking at the garden." } }),
        );
        if words.to_lowercase().contains("run") {
            let call = "call_fake_ls";
            let tool = json!({ "toolCallId": call, "name": "run_command", "kind": "execute", "title": "ls Garden", "rawInput": { "CommandLine": "ls Garden", "toolSummary": "List the garden" } });
            let mut pending = tool.clone();
            pending["sessionUpdate"] = json!("tool_call");
            pending["status"] = json!("pending");
            self.update(&session, pending.clone());
            self.asks += 1;
            let ask = self.asks.to_string();
            self.send(json!({ "jsonrpc": "2.0", "id": ask, "method": "session/request_permission", "params": {
                "sessionId": session, "toolCall": pending,
                "options": [{ "optionId": "allow", "name": "Allow", "kind": "allow_once" }, { "optionId": "deny", "name": "Deny", "kind": "reject_once" }]
            } }));
            let Some(answer) = self.answer(lines, &ask) else {
                return self.send(json!({ "jsonrpc": "2.0", "id": id, "result": { "stopReason": "cancelled" } }));
            };
            let allowed = answer.pointer("/outcome/optionId").and_then(Value::as_str) == Some("allow");
            let mut done = tool.clone();
            done["sessionUpdate"] = json!("tool_call_update");
            if allowed {
                done["status"] = json!("completed");
                done["rawOutput"] =
                    json!({ "output": "Created At: now\nCommand exited with code 0.\n\nCommand output:\nGarden.md\r\n", "exit_code": 0 });
            } else {
                done["status"] = json!("failed");
            }
            self.update(&session, done);
        }
        if words.to_lowercase().contains("visual")
            && let Some(url) = self.mcp_url.clone()
        {
            let call = "call_fake_visual";
            let html = "<figure>\n<script>\nfigure({ width: 520, height: 180 }, f => {\n  return () => {\n    f.rect(20, 20, 480, 140, { rx: 8, fill: 'card', stroke: 'line' });\n    f.text(260, 95, 'BatchNorm visual', { 'text-anchor': 'middle', 'font-family': 'sans', 'font-size': 16, fill: 'ink' });\n  };\n});\n</script>\n</figure>";
            let input = json!({ "html": html, "title": "BatchNorm visual", "toolSummary": "Show BatchNorm visual" });
            let tool = json!({ "toolCallId": call, "name": "mcp_second-brain_html_render", "kind": "other", "title": "Run mcp_second-brain_html_render", "rawInput": input });
            let mut pending = tool.clone();
            pending["sessionUpdate"] = json!("tool_call");
            pending["status"] = json!("pending");
            self.update(&session, pending.clone());
            self.asks += 1;
            let ask = self.asks.to_string();
            self.send(json!({ "jsonrpc": "2.0", "id": ask, "method": "session/request_permission", "params": {
                "sessionId": session, "toolCall": pending,
                "options": [{ "optionId": "allow", "name": "Allow", "kind": "allow_once" }, { "optionId": "deny", "name": "Deny", "kind": "reject_once" }]
            } }));
            let Some(answer) = self.answer(lines, &ask) else {
                return self.send(json!({ "jsonrpc": "2.0", "id": id, "result": { "stopReason": "cancelled" } }));
            };
            let allowed = answer.pointer("/outcome/optionId").and_then(Value::as_str) == Some("allow");
            if allowed {
                let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
                let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "html_render", "arguments": { "html": html, "title": "BatchNorm visual" } } });
                let _ = agent.post(&url).header("Content-Type", "application/json").send(body.to_string());
            }
            // Match real agy 1.5.13: MCP tool_call_update omits content and rawOutput.
            let mut done = tool.clone();
            done["sessionUpdate"] = json!("tool_call_update");
            done["status"] = json!(if allowed { "completed" } else { "failed" });
            self.update(&session, done);
        }
        let reply = format!("Antigravity received “{words}” on {} at {}.", self.model, self.level);
        let chars: Vec<char> = reply.chars().collect();
        for part in chars.chunks(chars.len().div_ceil(3)) {
            let chunk: String = part.iter().collect();
            self.update(&session, json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": chunk } }));
        }
        self.used += 14_000;
        self.update(&session, json!({ "sessionUpdate": "usage_update", "used": self.used, "size": 1_048_576 }));
        self.send(json!({ "jsonrpc": "2.0", "id": id, "result": { "stopReason": "end_turn", "usage": { "inputTokens": 1200, "outputTokens": 40 } } }));
    }
}

fn main() {
    let version = std::env::var("FAKE_AGY_VERSION").unwrap_or_else(|_| "1.5.13".into());
    let log = std::env::var_os("FAKE_AGY_LOG").and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok());
    let mut agent = Agent {
        out: std::io::stdout(),
        log,
        mcp_url: None,
        model: "gemini-4-neon".into(),
        level: "high".into(),
        mode: "default".into(),
        sessions: 0,
        asks: 0,
        used: 0,
    };
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines().map_while(Result::ok);
    while let Some(line) = lines.next() {
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        let Some(method) = message.get("method").and_then(Value::as_str).map(str::to_owned) else { continue };
        agent.note(&message);
        let id = message.get("id").cloned().unwrap_or(Value::Null);
        let params = message.get("params").cloned().unwrap_or(json!({}));
        match method.as_str() {
            "initialize" => agent.send(json!({ "jsonrpc": "2.0", "id": id, "result": {
                "protocolVersion": 1,
                "agentCapabilities": { "loadSession": true, "promptCapabilities": { "image": true, "embeddedContext": true },
                    "sessionCapabilities": { "resume": {}, "close": {} }, "_meta": { "antigravity": { "systemPrompt": { "append": true } } } },
                "agentInfo": { "name": "Antigravity ACP Server", "version": version },
                "authMethods": [{ "id": "oauth-personal", "name": "Log in with Google" }]
            } })),
            "session/new" => {
                agent.mcp_url = params["mcpServers"]
                    .as_array()
                    .and_then(|list| list.iter().find(|s| s["name"] == "second-brain"))
                    .and_then(|s| s["url"].as_str())
                    .map(str::to_owned);
                agent.sessions += 1;
                let session = format!("00000000-0000-4000-8000-{:012}", agent.sessions);
                agent.opened(&id, &session);
            }
            "session/resume" => {
                if let Some(url) = params["mcpServers"]
                    .as_array()
                    .and_then(|list| list.iter().find(|s| s["name"] == "second-brain"))
                    .and_then(|s| s["url"].as_str())
                {
                    agent.mcp_url = Some(url.to_owned());
                }
                let session = params["sessionId"].as_str().unwrap_or("").to_owned();
                agent.opened(&id, &session);
            }
            "session/set_config_option" => {
                let value = params["value"].as_str().unwrap_or("").to_owned();
                match params["configId"].as_str() {
                    Some("model") => agent.model = value,
                    Some("thought_level") => agent.level = value,
                    Some("mode") => agent.mode = value,
                    _ => {}
                }
                let config = agent.config();
                agent.send(json!({ "jsonrpc": "2.0", "id": id, "result": { "configOptions": config } }));
            }
            "session/set_mode" => {
                agent.mode = params["modeId"].as_str().unwrap_or("default").to_owned();
                agent.send(json!({ "jsonrpc": "2.0", "id": id, "result": {} }));
            }
            "session/prompt" => agent.prompt(&id, &params, &mut lines),
            "session/close" => agent.send(json!({ "jsonrpc": "2.0", "id": id, "result": {} })),
            "session/cancel" => {}
            _ if !id.is_null() => {
                agent.send(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("Method not found: {method}") } }))
            }
            _ => {}
        }
    }
}
