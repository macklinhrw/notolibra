//! A Language Server Protocol client over a child process's stdin and
//! stdout (`electron/code/lsp.ts`). Each message is JSON after a
//! `Content-Length` header; nothing a server sends can make it fail.
//!
//! Three threads per server keep the pipes moving whatever the callers do:
//! a writer (calls only queue their bytes, so a server busy writing never
//! blocks the app), a reader (answers, notifications, and the questions
//! servers ask, answered at once) and one draining stderr for error
//! messages. The server runs in a process group of its own, so stopping it
//! ends whatever it started too, and nothing else.

use crate::jsonrpc::{Decoder, frame};
use crate::slot;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// A failed request, carrying the server's error code.
#[derive(Clone, Debug, PartialEq)]
pub struct LspError {
    pub code: i64,
    pub message: String,
}

pub const METHOD_NOT_FOUND: i64 = -32601;
const INTERNAL_ERROR: i64 = -32603;
const STDERR_LIMIT: usize = 4096;

/// A request's answer: `Some(Ok(result))`, `Some(Err(error))`, or `None`
/// if the client went away. Dropping it unanswered cancels the request.
pub type Response = slot::Receiver<Result<Value, LspError>>;

type Notification = Arc<dyn Fn(&str, Value) + Send + Sync>;
type Question = Arc<dyn Fn(&str, &Value) -> Option<Value> + Send + Sync>;

pub struct ClientOptions {
    /// Variables added to the app's environment.
    pub env: Vec<(String, String)>,
    /// Every notification the server sends, such as publishDiagnostics.
    /// Logs and progress are filtered out first. Called on the reader
    /// thread: keep it short.
    pub on_notification: Notification,
    /// Questions the server asks. `Some(result)` answers; `None` falls back
    /// to the defaults, then MethodNotFound.
    pub on_request: Question,
    /// The process ended: why, and the end of what it wrote to stderr.
    /// Called once.
    pub on_exit: Box<dyn FnOnce(String, String) + Send>,
}

impl Default for ClientOptions {
    fn default() -> Self {
        ClientOptions {
            env: Vec::new(),
            on_notification: Arc::new(|_, _| {}),
            on_request: Arc::new(|_, _| None),
            on_exit: Box::new(|_, _| {}),
        }
    }
}

struct Inner {
    writer: Mutex<Option<mpsc::Sender<Vec<u8>>>>,
    pending: Mutex<HashMap<i64, slot::Sender<Result<Value, LspError>>>>,
    next_id: AtomicI64,
    done: AtomicBool,
    stderr: Mutex<String>,
    pid: i32,
    exit: Mutex<Option<Box<dyn FnOnce(String, String) + Send>>>,
}

#[derive(Clone)]
pub struct LspClient {
    inner: Arc<Inner>,
}

impl LspClient {
    /// Starts `command` in `cwd`. Fails only if the process can't start.
    pub fn spawn(command: &Path, args: &[String], cwd: &Path, options: ClientOptions) -> std::io::Result<LspClient> {
        let mut child = Command::new(command)
            .args(args)
            .current_dir(cwd)
            .envs(options.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()?;
        let (stdin, mut stdout, mut stderr) =
            (child.stdin.take().expect("piped"), child.stdout.take().expect("piped"), child.stderr.take().expect("piped"));
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        let inner = Arc::new(Inner {
            writer: Mutex::new(Some(tx)),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicI64::new(1),
            done: AtomicBool::new(false),
            stderr: Mutex::new(String::new()),
            pid: child.id() as i32,
            exit: Mutex::new(Some(options.on_exit)),
        });
        // A dead server's stdin fails to write: the reader reports the exit.
        std::thread::Builder::new().name("lsp writer".into()).spawn(move || {
            let mut stdin = stdin;
            while let Ok(bytes) = rx.recv() {
                if stdin.write_all(&bytes).and_then(|_| stdin.flush()).is_err() {
                    break;
                }
            }
        })?;
        let tail = inner.clone();
        std::thread::Builder::new().name("lsp stderr".into()).spawn(move || {
            let mut buffer = [0u8; 4096];
            while let Ok(n) = stderr.read(&mut buffer) {
                if n == 0 {
                    break;
                }
                let mut text = tail.stderr.lock().unwrap();
                text.push_str(&String::from_utf8_lossy(&buffer[..n]));
                if text.len() > STDERR_LIMIT {
                    let mut cut = text.len() - STDERR_LIMIT;
                    while !text.is_char_boundary(cut) {
                        cut += 1;
                    }
                    text.drain(..cut);
                }
            }
        })?;
        let reader = inner.clone();
        let (on_notification, on_request) = (options.on_notification, options.on_request);
        std::thread::Builder::new().name("lsp reader".into()).spawn(move || {
            let client = LspClient { inner: reader };
            let mut decoder = Decoder::new();
            let mut buffer = vec![0u8; 64 * 1024];
            loop {
                match stdout.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        for message in decoder.push(&buffer[..n]) {
                            client.handle(message, &on_notification, &on_request);
                        }
                    }
                }
            }
            let reason = match child.wait() {
                Ok(status) => match (status.code(), std::os::unix::process::ExitStatusExt::signal(&status)) {
                    (_, Some(signal)) => format!("The language server exited (signal {signal})"),
                    (Some(code), _) => format!("The language server exited ({code})"),
                    _ => "The language server exited".to_owned(),
                },
                Err(error) => format!("The language server exited ({error})"),
            };
            client.finish(reason);
        })?;
        Ok(LspClient { inner })
    }

    /// The process id (also its process group).
    pub fn pid(&self) -> i32 {
        self.inner.pid
    }

    pub fn exited(&self) -> bool {
        self.inner.done.load(Ordering::SeqCst)
    }

    /// The last few KB the server wrote to stderr, for error messages.
    pub fn stderr_tail(&self) -> String {
        self.inner.stderr.lock().unwrap().trim().to_owned()
    }

    pub fn request(&self, method: &str, params: Value) -> Response {
        if self.exited() {
            return slot::ready(Err(LspError { code: INTERNAL_ERROR, message: "The language server exited".into() }));
        }
        let id = self.inner.next_id.fetch_add(1, Ordering::SeqCst);
        let (sender, receiver) = slot::channel();
        self.inner.pending.lock().unwrap().insert(id, sender);
        // It may have exited since the check, after `finish` answered the rest.
        if self.exited()
            && let Some(sender) = self.inner.pending.lock().unwrap().remove(&id)
        {
            sender.send(Err(LspError { code: INTERNAL_ERROR, message: "The language server exited".into() }));
        }
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let inner = self.inner.clone();
        receiver.on_cancel(move || {
            let removed = inner.pending.lock().unwrap().remove(&id).is_some();
            if removed {
                LspClient { inner }.notify("$/cancelRequest", json!({ "id": id }));
            }
        })
    }

    pub fn notify(&self, method: &str, params: Value) {
        self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// Asks the server to shut down, then kills it if it hasn't gone within
    /// the timeout. Blocks the calling thread for at most `timeout`.
    pub fn dispose(&self, timeout: Duration) {
        if self.exited() {
            return;
        }
        let deadline = Instant::now() + timeout;
        if self.request("shutdown", Value::Null).wait(timeout).is_some() {
            self.notify("exit", Value::Null);
        }
        while !self.exited() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.kill();
        // The reader thread reaps it; until then it is a zombie.
        let reaped = Instant::now() + Duration::from_secs(1);
        while !self.exited() && Instant::now() < reaped {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Ends the server's process group at once.
    pub fn kill(&self) {
        if !self.exited() {
            // SAFETY: signals only the process group this client started.
            unsafe {
                libc::killpg(self.inner.pid, libc::SIGKILL);
            }
        }
    }

    fn send(&self, message: &Value) {
        if self.exited() {
            return;
        }
        if let Some(writer) = self.inner.writer.lock().unwrap().as_ref() {
            let _ = writer.send(frame(message));
        }
    }

    fn finish(&self, reason: String) {
        if self.inner.done.swap(true, Ordering::SeqCst) {
            return;
        }
        self.inner.writer.lock().unwrap().take();
        let pending: Vec<_> = self.inner.pending.lock().unwrap().drain().map(|(_, sender)| sender).collect();
        for sender in pending {
            sender.send(Err(LspError { code: INTERNAL_ERROR, message: reason.clone() }));
        }
        // The stderr thread may still be reading the last of it.
        std::thread::sleep(Duration::from_millis(20));
        if let Some(exit) = self.inner.exit.lock().unwrap().take() {
            exit(reason, self.stderr_tail());
        }
    }

    fn handle(&self, message: Value, on_notification: &Notification, on_request: &Question) {
        let Value::Object(object) = &message else { return };
        let method = object.get("method").and_then(Value::as_str);
        let id = object.get("id").filter(|id| !id.is_null());
        match (method, id) {
            (Some(method), Some(id)) => {
                let params = object.get("params").cloned().unwrap_or(Value::Null);
                let answer = match on_request(method, &params).or_else(|| default_answer(method, &params)) {
                    Some(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                    None => {
                        json!({ "jsonrpc": "2.0", "id": id, "error": { "code": METHOD_NOT_FOUND, "message": format!("Unsupported request {method}") } })
                    }
                };
                self.send(&answer);
            }
            (Some(method), None) => {
                if matches!(method, "window/logMessage" | "$/progress" | "window/showMessage" | "$/logTrace") {
                    return;
                }
                on_notification(method, object.get("params").cloned().unwrap_or(Value::Null));
            }
            (None, Some(id)) => {
                let Some(id) = id.as_i64().or_else(|| id.as_str().and_then(|s| s.parse().ok())) else { return };
                let Some(sender) = self.inner.pending.lock().unwrap().remove(&id) else { return };
                match object.get("error") {
                    Some(error) if !error.is_null() => sender.send(Err(LspError {
                        code: error.get("code").and_then(Value::as_i64).unwrap_or(INTERNAL_ERROR),
                        message: error
                            .get("message")
                            .map(|m| m.as_str().map(str::to_owned).unwrap_or_else(|| m.to_string()))
                            .unwrap_or_default(),
                    })),
                    _ => sender.send(Ok(object.get("result").cloned().unwrap_or(Value::Null))),
                }
            }
            (None, None) => {}
        }
    }
}

/// Answers to the questions servers ask while starting up and running.
fn default_answer(method: &str, params: &Value) -> Option<Value> {
    match method {
        "workspace/configuration" => {
            let items = params.get("items").and_then(Value::as_array).map_or(0, Vec::len);
            Some(Value::Array(vec![Value::Null; items]))
        }
        "client/registerCapability"
        | "client/unregisterCapability"
        | "window/workDoneProgress/create"
        | "window/showMessageRequest"
        | "workspace/diagnostic/refresh"
        | "workspace/semanticTokens/refresh"
        | "workspace/inlayHint/refresh"
        | "workspace/codeLens/refresh" => Some(Value::Null),
        "window/showDocument" => Some(json!({ "success": false })),
        "workspace/applyEdit" => Some(json!({ "applied": false })),
        _ => None,
    }
}
