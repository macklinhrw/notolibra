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
    /// Server requests not yet answered or released, by id (at most
    /// [`MAX_ACTIVE_REQUESTS`]). A set, not a count: answering or releasing
    /// one twice never frees another's slot.
    active: Mutex<std::collections::HashSet<String>>,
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
        let shared = Arc::new(Shared {
            pending: Mutex::new(HashMap::new()),
            closed: AtomicBool::new(false),
            reason: Mutex::new(None),
            active: Mutex::new(Default::default()),
        });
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
                    match read_line(&mut reader, &mut line, MAX_LINE_BYTES) {
                        Ok(Line::End) | Err(_) => break,
                        Ok(Line::TooLong(bytes)) => {
                            log::warn!("chat: skipped a line from the agent over {MAX_LINE_BYTES} bytes ({bytes} bytes)");
                            continue;
                        }
                        Ok(Line::Read) => {}
                    }
                    let text = trim(&line);
                    if text.is_empty() {
                        continue;
                    }
                    let Some(message) = parse_line(text) else {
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
        self.request_with_id(method, params).1
    }

    fn request_with_id(&self, method: &str, params: Value) -> (u64, Receiver<Result<Value, RpcError>>) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel();
        self.shared.pending.lock().unwrap().insert(id, tx.clone());
        let message =
            if params.is_null() { json!({ "id": id, "method": method }) } else { json!({ "id": id, "method": method, "params": params }) };
        if let Err(error) = self.send(&message) {
            self.shared.pending.lock().unwrap().remove(&id);
            let _ = tx.send(Err(error));
        }
        (id, rx)
    }

    /// A request, waiting up to `limit` for its answer.
    pub fn request(&self, method: &str, params: Value, limit: Duration) -> Result<Value, RpcError> {
        let (id, rx) = self.request_with_id(method, params);
        rx.recv_timeout(limit).unwrap_or_else(|_| {
            // Its waiter goes (an answer after this is dropped).
            self.shared.pending.lock().unwrap().remove(&id);
            Err(RpcError { code: -32098, message: format!("The agent didn't answer {method} in time.") })
        })
    }

    pub fn notify(&self, method: &str, params: Value) -> Result<(), RpcError> {
        self.send(&if params.is_null() { json!({ "method": method }) } else { json!({ "method": method, "params": params }) })
    }

    /// Answers a server request.
    pub fn respond(&self, id: &Value, result: Result<Value, RpcError>) {
        self.release(id);
        let message = match result {
            Ok(result) => json!({ "id": id, "result": result }),
            Err(error) => json!({ "id": id, "error": { "code": error.code, "message": error.message } }),
        };
        let _ = self.send(&message);
    }

    /// Frees a server request's slot without answering it: the agent
    /// settled it itself (Codex's `serverRequest/resolved`, T3 `13c7de296`).
    pub fn release(&self, id: &Value) {
        self.shared.active.lock().unwrap().remove(&id.to_string());
    }

    /// How many server requests wait for an answer.
    pub fn waiting_requests(&self) -> usize {
        self.shared.active.lock().unwrap().len()
    }

    pub fn is_closed(&self) -> bool {
        self.shared.closed.load(Ordering::SeqCst)
    }

    /// Closes stdin; the CLI exits when its input ends.
    pub fn close(&self) {
        let _ = self.writer.send(None);
    }
}

/// The longest line read from an agent (T3's `MAX_INCOMING_MESSAGE_BYTES`,
/// 128 MB); a longer one is skipped rather than grown without bound.
pub const MAX_LINE_BYTES: usize = 128 * 1024 * 1024;

/// What [`read_line`] read.
#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    /// A line (its newline included, or the last one without) is in the buffer.
    Read,
    /// A line longer than the cap was read past and dropped (its length).
    TooLong(usize),
    /// The stream ended.
    End,
}

/// Reads one newline-delimited line into `line` (cleared first), at most
/// `cap` bytes of it; a longer line is consumed to its end and reported.
pub fn read_line(reader: &mut impl BufRead, line: &mut Vec<u8>, cap: usize) -> std::io::Result<Line> {
    line.clear();
    let mut skipped = 0usize;
    loop {
        let (done, used) = {
            let available = match reader.fill_buf() {
                Ok(available) => available,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            if available.is_empty() {
                return Ok(match (skipped, line.is_empty()) {
                    (0, true) => Line::End,
                    (0, false) => Line::Read,
                    (n, _) => Line::TooLong(n),
                });
            }
            let (done, used) = match available.iter().position(|b| *b == b'\n') {
                Some(at) => (true, at + 1),
                None => (false, available.len()),
            };
            if skipped > 0 || line.len() + used > cap {
                skipped += line.len() + used;
                line.clear();
            } else {
                line.extend_from_slice(&available[..used]);
            }
            (done, used)
        };
        reader.consume(used);
        if done {
            return Ok(if skipped > 0 { Line::TooLong(skipped) } else { Line::Read });
        }
    }
}

/// One JSON line. Claude Code is JavaScript: a string it cut by UTF-16
/// units can end in half a surrogate pair (`"\ud83d"`), which `serde_json`
/// rejects with the whole line; such a lone half becomes U+FFFD and the
/// line is read again.
pub fn parse_line(text: &[u8]) -> Option<Value> {
    match serde_json::from_slice::<Value>(text) {
        Ok(value) => Some(value),
        Err(_) => {
            let repaired = repair_surrogates(text)?;
            serde_json::from_slice::<Value>(&repaired).ok()
        }
    }
}

/// Replaces `\uD800`–`\uDFFF` escapes that aren't a high-low pair with
/// `\uFFFD`; `None` when there are none.
fn repair_surrogates(text: &[u8]) -> Option<Vec<u8>> {
    let hex = |at: usize| -> Option<u16> {
        let digits = text.get(at..at + 4)?;
        u16::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()
    };
    // An escape `\uXXXX` starting at `at`.
    let escape =
        |at: usize| -> Option<u16> { (text.get(at) == Some(&b'\\') && text.get(at + 1) == Some(&b'u')).then(|| hex(at + 2)).flatten() };
    let mut out = Vec::with_capacity(text.len());
    let mut changed = false;
    let mut i = 0;
    while i < text.len() {
        if text[i] != b'\\' {
            out.push(text[i]);
            i += 1;
            continue;
        }
        match escape(i) {
            Some(0xD800..=0xDBFF) if matches!(escape(i + 6), Some(0xDC00..=0xDFFF)) => {
                out.extend_from_slice(&text[i..i + 12]);
                i += 12;
            }
            Some(0xD800..=0xDFFF) => {
                out.extend_from_slice(b"\\uFFFD");
                changed = true;
                i += 6;
            }
            // Any other escape, kept whole (so `\\` never starts one).
            _ => {
                let end = (i + 2).min(text.len());
                out.extend_from_slice(&text[i..end]);
                i = end;
            }
        }
    }
    changed.then_some(out)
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
            let full = {
                let mut active = shared.active.lock().unwrap();
                let full = active.len() >= MAX_ACTIVE_REQUESTS;
                if !full {
                    active.insert(id.to_string());
                }
                full
            };
            if full {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lone_surrogate_escape_no_longer_drops_the_line() {
        let line = br#"{"type":"user","text":"cut \ud83d","pair":"\ud83d\ude00","slash":"\\ud83d"}"#;
        assert!(serde_json::from_slice::<Value>(line).is_err());
        let value = parse_line(line).expect("read after repair");
        assert_eq!(value["text"], "cut \u{fffd}");
        assert_eq!(value["pair"], "\u{1f600}");
        // An escaped backslash before "ud83d" is text, not an escape.
        assert_eq!(value["slash"], "\\ud83d");
        assert_eq!(parse_line(br#"{"low":"\ude00 x"}"#).unwrap()["low"], "\u{fffd} x");
        assert!(parse_line(b"not json").is_none());
    }

    #[test]
    fn a_line_over_the_cap_is_skipped_and_the_next_one_read() {
        let input = format!("{}\n{{\"ok\":1}}\nlast", "x".repeat(100));
        let mut reader = std::io::BufReader::with_capacity(16, input.as_bytes());
        let mut line = Vec::new();
        assert_eq!(read_line(&mut reader, &mut line, 50).unwrap(), Line::TooLong(101));
        assert_eq!(read_line(&mut reader, &mut line, 50).unwrap(), Line::Read);
        assert_eq!(line, b"{\"ok\":1}\n");
        assert_eq!(read_line(&mut reader, &mut line, 50).unwrap(), Line::Read);
        assert_eq!(line, b"last");
        assert_eq!(read_line(&mut reader, &mut line, 50).unwrap(), Line::End);
    }
}
