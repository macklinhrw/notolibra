//! Our MCP server over HTTP, for OpenCode chats: OpenCode reaches MCP
//! servers by URL, so the app tools (`tools`) are served on 127.0.0.1 too.
//! Each chat registers its [`Tools`] under a path of its own with a random
//! token (`/mcp/<token>`); its OpenCode session is given that URL as a
//! remote server and may call only its own (T3 Code's per-thread MCP server
//! with its rules, d897d3f3f; behaviour only).
//!
//! It speaks MCP's Streamable HTTP in its plainest form: each POST carries
//! one JSON-RPC message (or a batch) and gets JSON back; notifications get
//! 202; there is no server-sent stream (GET is 405). A tool call waits on
//! its connection's own thread until the app answers.

use crate::tools::{ToolReply, ToolResult, Tools};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// An app tool may take this long (a long PDF read, a page fetch).
const CALL_LIMIT: Duration = Duration::from_secs(10 * 60);
/// The largest request read.
const MAX_BODY: usize = 64 * 1024 * 1024;

/// A finished app tool call's outcome, kept for drivers whose provider omits
/// or summarizes MCP tool results on its event stream (Antigravity).
#[derive(Clone, Debug, PartialEq)]
pub struct CallOutcome {
    pub name: String,
    pub args: Value,
    pub output: String,
    pub success: bool,
}

/// Runs on the MCP bridge thread right before an app tool's HTTP answer is
/// written back to the provider, so the outcome is recorded before any
/// subsequent `tool_call_update` can arrive from the provider.
pub type CallObserver = Arc<dyn Fn(CallOutcome) + Send + Sync>;

#[derive(Clone)]
struct Entry {
    tools: Tools,
    observer: Option<CallObserver>,
}

pub struct Bridge {
    port: u16,
    chats: Mutex<HashMap<String, Entry>>,
}

/// A chat's place on the bridge, removed when dropped.
pub struct Registration {
    bridge: Arc<Bridge>,
    pub token: String,
    pub url: String,
}

impl Drop for Registration {
    fn drop(&mut self) {
        self.bridge.chats.lock().unwrap().remove(&self.token);
    }
}

static BRIDGE: OnceLock<Result<Arc<Bridge>, String>> = OnceLock::new();

/// The bridge, listening from its first use until the app quits.
pub fn bridge() -> Result<Arc<Bridge>, String> {
    BRIDGE
        .get_or_init(|| {
            let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("Could not serve the app tools to OpenCode: {e}"))?;
            let port = listener.local_addr().map_err(|e| e.to_string())?.port();
            let bridge = Arc::new(Bridge { port, chats: Mutex::new(HashMap::new()) });
            let serving = bridge.clone();
            std::thread::Builder::new()
                .name("mcp-http".into())
                .spawn(move || {
                    for stream in listener.incoming().flatten() {
                        let bridge = serving.clone();
                        let _ = std::thread::Builder::new().name("mcp-http-call".into()).spawn(move || bridge.serve(stream));
                    }
                })
                .map_err(|e| e.to_string())?;
            Ok(bridge)
        })
        .clone()
}

impl Bridge {
    /// Serves `tools` at a URL of their own.
    pub fn register(self: &Arc<Self>, tools: Tools) -> Registration {
        self.register_observed(tools, None)
    }

    /// Serves `tools` at a URL of their own and reports each finished call to
    /// `observer` before its HTTP response is sent.
    pub fn register_observed(self: &Arc<Self>, tools: Tools, observer: Option<CallObserver>) -> Registration {
        let token = uuid::Uuid::new_v4().simple().to_string();
        self.chats.lock().unwrap().insert(token.clone(), Entry { tools, observer });
        Registration { bridge: self.clone(), url: format!("http://127.0.0.1:{}/mcp/{token}", self.port), token }
    }

    fn serve(&self, stream: TcpStream) {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
        let mut reader = BufReader::new(match stream.try_clone() {
            Ok(s) => s,
            Err(_) => return,
        });
        let mut writer = stream;
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() {
            return;
        }
        let mut parts = line.split_whitespace();
        let (method, path) = (parts.next().unwrap_or("").to_owned(), parts.next().unwrap_or("").to_owned());
        let mut length = 0usize;
        loop {
            let mut header = String::new();
            if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
                break;
            }
            if let Some((name, value)) = header.split_once(':')
                && name.trim().eq_ignore_ascii_case("content-length")
            {
                length = value.trim().parse().unwrap_or(0);
            }
        }
        let entry = path.strip_prefix("/mcp/").and_then(|token| self.chats.lock().unwrap().get(token).cloned());
        let Some(entry) = entry else { return respond(&mut writer, 404, None) };
        match method.as_str() {
            "POST" if length <= MAX_BODY => {
                let mut body = vec![0; length];
                if reader.read_exact(&mut body).is_err() {
                    return respond(&mut writer, 400, None);
                }
                let Ok(message) = serde_json::from_slice::<Value>(&body) else { return respond(&mut writer, 400, None) };
                let answer = match message {
                    Value::Array(batch) => {
                        let answers: Vec<Value> = batch.iter().filter_map(|m| answer(m, &entry)).collect();
                        (!answers.is_empty()).then_some(Value::Array(answers))
                    }
                    message => answer(&message, &entry),
                };
                match answer {
                    Some(answer) => respond(&mut writer, 200, Some(&answer)),
                    None => respond(&mut writer, 202, None),
                }
            }
            "POST" => respond(&mut writer, 413, None),
            // A session's end: nothing is kept per session.
            "DELETE" => respond(&mut writer, 200, None),
            _ => respond(&mut writer, 405, None),
        }
    }
}

/// One JSON-RPC message's answer (`None` for a notification): app tool
/// calls wait for the app; the rest is `claude::mcp_reply`'s.
fn answer(message: &Value, entry: &Entry) -> Option<Value> {
    if let Some((id, name, args)) = crate::claude::mcp_call(message, &entry.tools) {
        let (tx, rx) = mpsc::channel();
        entry.tools.call(&name, args.clone(), ToolReply::new(move |result| drop(tx.send(result))));
        let result = rx.recv_timeout(CALL_LIMIT).unwrap_or_else(|_| ToolResult::failed("The app didn’t answer in time."));
        let mcp = result.mcp();
        if let Some(observer) = &entry.observer {
            observer(CallOutcome { name, args, output: result.text, success: result.success });
        }
        return Some(json!({ "jsonrpc": "2.0", "id": id, "result": mcp }));
    }
    crate::claude::mcp_reply(message, &entry.tools)
}

fn respond(writer: &mut TcpStream, status: u16, body: Option<&Value>) {
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Payload Too Large",
    };
    let body = body.map(Value::to_string).unwrap_or_default();
    let kind = if body.is_empty() { "" } else { "Content-Type: application/json\r\n" };
    let _ = write!(writer, "HTTP/1.1 {status} {reason}\r\n{kind}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    let _ = writer.flush();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{ToolContext, ToolHost, ToolResult, ToolSpec};

    struct Echo(Vec<ToolSpec>);

    impl ToolHost for Echo {
        fn description(&self) -> &str {
            "Echo"
        }
        fn specs(&self) -> &[ToolSpec] {
            &self.0
        }
        fn call(&self, context: ToolContext, name: &str, args: Value, reply: ToolReply) {
            // Answered from another thread, as the app does.
            let name = name.to_owned();
            std::thread::spawn(move || reply.send(ToolResult::ok(format!("{} {name} {args}", context.chat))));
        }
    }

    fn post(url: &str, body: &Value) -> (u16, String) {
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
        let mut response = agent.post(url).header("Content-Type", "application/json").send(body.to_string()).unwrap();
        (response.status().as_u16(), response.body_mut().read_to_string().unwrap_or_default())
    }

    #[test]
    fn a_chat_reaches_its_own_tools_and_no_one_elses() {
        let spec = ToolSpec {
            name: "read_note".into(),
            description: "Reads a note".into(),
            input_schema: json!({ "type": "object" }),
            defer: false,
        };
        let tools = Tools::new(Some(Arc::new(Echo(vec![spec]))), "chat-1");
        let registration = bridge().unwrap().register(tools);
        let (status, body) = post(&registration.url, &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }));
        assert_eq!(status, 200);
        assert!(body.contains("read_note"), "{body}");
        let (_, body) = post(
            &registration.url,
            &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "read_note", "arguments": { "path": "a.md" } } }),
        );
        assert!(body.contains(r#"chat-1 read_note {\"path\":\"a.md\"}"#), "{body}");
        assert_eq!(post(&registration.url, &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).0, 202);
        let url = registration.url.clone();
        drop(registration);
        assert_eq!(post(&url, &json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" })).0, 404);
    }

    #[test]
    fn observer_records_each_call_outcome_before_http_returns() {
        let spec = ToolSpec {
            name: "html_render".into(),
            description: "Render a visual".into(),
            input_schema: json!({ "type": "object" }),
            defer: false,
        };
        let tools = Tools::new(Some(Arc::new(Echo(vec![spec]))), "chat-2");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let recorded = seen.clone();
        let registration = bridge().unwrap().register_observed(tools, Some(Arc::new(move |outcome| recorded.lock().unwrap().push(outcome))));
        let (status, _) = post(
            &registration.url,
            &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "html_render", "arguments": { "title": "Chart" } } }),
        );
        assert_eq!(status, 200);
        assert_eq!(
            *seen.lock().unwrap(),
            vec![CallOutcome {
                name: "html_render".into(),
                args: json!({ "title": "Chart" }),
                output: "chat-2 html_render {\"title\":\"Chart\"}".into(),
                success: true,
            }]
        );
    }
}
