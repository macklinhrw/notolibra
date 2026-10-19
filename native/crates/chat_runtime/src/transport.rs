//! Newline-delimited JSON-RPC over a child's stdio, as `codex app-server`
//! speaks it (no `jsonrpc` field; behaviour after T3 Code's
//! `effect-codex-app-server` protocol through the Electron port, upstream
//! 371b52d, MIT; reimplemented). One reader thread routes responses to
//! their waiting callers and hands requests and notifications to the
//! session; one writer thread owns stdin. Nothing here blocks the reader on
//! the user: server requests are answered later through [`Connection::respond`].

use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{ChildStdin, ChildStdout};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// At most this many server requests wait at once (Electron's cap); more get `-32001`.
pub const MAX_ACTIVE_REQUESTS: usize = 32;

#[derive(Clone, Debug, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

impl RpcError {
    pub fn closed(message: impl Into<String>) -> Self {
        RpcError { code: -32099, message: message.into() }
    }
}

pub enum Incoming {
    Notification { method: String, params: Value },
    Request { id: Value, method: String, params: Value },
}

type Waiter = Sender<Result<Value, RpcError>>;

struct Shared {
    pending: Mutex<HashMap<u64, Waiter>>,
    closed: AtomicBool,
    /// Why the connection ended, once it has.
    reason: Mutex<Option<String>>,
    active_requests: AtomicU64,
}

#[derive(Clone)]
pub struct Connection {
    shared: Arc<Shared>,
    writer: Sender<Option<Vec<u8>>>,
    next_id: Arc<AtomicU64>,
}

impl Connection {
    /// Starts the reader and writer threads. `handle` runs on the reader
    /// thread for each request and notification and must not block;
    /// `ended` runs once when the stream ends, with the reason.
    pub fn start(
        stdin: ChildStdin,
        stdout: ChildStdout,
        handle: impl Fn(Incoming) + Send + 'static,
        ended: impl FnOnce(&str) + Send + 'static,
        describe_end: impl FnOnce() -> String + Send + 'static,
    ) -> Connection {
        let shared = Arc::new(Shared { pending: Mutex::new(HashMap::new()), closed: AtomicBool::new(false), reason: Mutex::new(None), active_requests: AtomicU64::new(0) });
        let (writer, lines): (Sender<Option<Vec<u8>>>, Receiver<Option<Vec<u8>>>) = mpsc::channel();
        std::thread::Builder::new()
            .name("chat-writer".into())
            .spawn(move || {
                let mut stdin = stdin;
                while let Ok(Some(line)) = lines.recv() {
                    if stdin.write_all(&line).and_then(|_| stdin.flush()).is_err() {
                        break;
                    }
                }
                // Dropping stdin closes it: the CLI exits when its input ends.
            })
            .expect("spawn the writer");
        let reader_shared = shared.clone();
        let reply = writer.clone();
        std::thread::Builder::new()
            .name("chat-reader".into())
            .spawn(move || {
                let mut reader = BufReader::with_capacity(64 * 1024, stdout);
                let mut line = Vec::new();
                loop {
                    line.clear();
                    match reader.read_until(b'\n', &mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                    let text = trim(&line);
                    if text.is_empty() {
                        continue;
                    }
                    let Ok(message) = serde_json::from_slice::<Value>(text) else {
                        log::warn!("chat: an unreadable line from the agent ({} bytes)", text.len());
                        continue;
                    };
                    route(&reader_shared, &reply, message, &handle);
                }
                let reason = describe_end();
                reader_shared.closed.store(true, Ordering::SeqCst);
                *reader_shared.reason.lock().unwrap() = Some(reason.clone());
                for (_, waiter) in reader_shared.pending.lock().unwrap().drain() {
                    let _ = waiter.send(Err(RpcError::closed(reason.clone())));
                }
                ended(&reason);
            })
            .expect("spawn the reader");
        Connection { shared, writer, next_id: Arc::new(AtomicU64::new(1)) }
    }

    fn send(&self, message: &Value) -> Result<(), RpcError> {
        if self.shared.closed.load(Ordering::SeqCst) {
            return Err(RpcError::closed(self.shared.reason.lock().unwrap().clone().unwrap_or_else(|| "The agent stopped.".into())));
        }
        let mut bytes = serde_json::to_vec(message).map_err(|e| RpcError { code: -32700, message: e.to_string() })?;
        bytes.push(b'\n');
        self.writer.send(Some(bytes)).map_err(|_| RpcError::closed("The agent's input is closed."))
    }

    /// Sends a request; the answer arrives on the returned channel.
    pub fn request_async(&self, method: &str, params: Value) -> Receiver<Result<Value, RpcError>> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel();
        self.shared.pending.lock().unwrap().insert(id, tx.clone());
        let message = if params.is_null() { json!({ "id": id, "method": method }) } else { json!({ "id": id, "method": method, "params": params }) };
        if let Err(error) = self.send(&message) {
            self.shared.pending.lock().unwrap().remove(&id);
            let _ = tx.send(Err(error));
        }
        rx
    }

    /// A request, waiting up to `limit` for its answer.
    pub fn request(&self, method: &str, params: Value, limit: Duration) -> Result<Value, RpcError> {
        self.request_async(method, params)
            .recv_timeout(limit)
            .unwrap_or_else(|_| Err(RpcError { code: -32098, message: format!("The agent didn't answer {method} in time.") }))
    }

    pub fn notify(&self, method: &str, params: Value) -> Result<(), RpcError> {
        self.send(&if params.is_null() { json!({ "method": method }) } else { json!({ "method": method, "params": params }) })
    }

    /// Answers a server request.
    pub fn respond(&self, id: &Value, result: Result<Value, RpcError>) {
        self.shared.active_requests.fetch_sub(1, Ordering::SeqCst);
        let message = match result {
            Ok(result) => json!({ "id": id, "result": result }),
            Err(error) => json!({ "id": id, "error": { "code": error.code, "message": error.message } }),
        };
        let _ = self.send(&message);
    }

    pub fn is_closed(&self) -> bool {
        self.shared.closed.load(Ordering::SeqCst)
    }

    /// Closes stdin; the CLI exits when its input ends.
    pub fn close(&self) {
        let _ = self.writer.send(None);
    }
}

fn trim(line: &[u8]) -> &[u8] {
    let mut end = line.len();
    while end > 0 && matches!(line[end - 1], b'\n' | b'\r' | b' ' | b'\t') {
        end -= 1;
    }
    &line[..end]
}

fn route(shared: &Shared, writer: &Sender<Option<Vec<u8>>>, mut message: Value, handle: &impl Fn(Incoming)) {
    let method = message.get("method").and_then(Value::as_str).map(str::to_owned);
    let id = message.get("id").cloned().filter(|id| id.is_number() || id.is_string());
    match (method, id) {
        (Some(method), Some(id)) => {
            if shared.active_requests.fetch_add(1, Ordering::SeqCst) as usize >= MAX_ACTIVE_REQUESTS {
                shared.active_requests.fetch_sub(1, Ordering::SeqCst);
                let reply = json!({ "id": id, "error": { "code": -32001, "message": "Too many requests are already waiting." } });
                let mut bytes = serde_json::to_vec(&reply).unwrap();
                bytes.push(b'\n');
                let _ = writer.send(Some(bytes));
                return;
            }
            let params = message.get_mut("params").map(Value::take).unwrap_or(Value::Null);
            handle(Incoming::Request { id, method, params });
        }
        (Some(method), None) => {
            let params = message.get_mut("params").map(Value::take).unwrap_or(Value::Null);
            handle(Incoming::Notification { method, params });
        }
        (None, Some(id)) => {
            let Some(key) = id.as_u64().or_else(|| id.as_str().and_then(|s| s.parse().ok())) else { return };
            let Some(waiter) = shared.pending.lock().unwrap().remove(&key) else { return };
            let result = match message.get("error") {
                Some(error) if !error.is_null() => Err(RpcError {
                    code: error.get("code").and_then(Value::as_i64).unwrap_or(-32603),
                    message: error.get("message").and_then(Value::as_str).unwrap_or("The agent reported an error.").to_owned(),
                }),
                _ => Ok(message.get_mut("result").map(Value::take).unwrap_or(Value::Null)),
            };
            let _ = waiter.send(result);
        }
        (None, None) => {}
    }
}
