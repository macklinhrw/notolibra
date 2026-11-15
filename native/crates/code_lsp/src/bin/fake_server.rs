//! A scripted language server for the tests, ported from the Electron
//! tests' `tests/fixtures/fake-lsp.mjs`: JSON-RPC over stdio. Its behaviour
//! comes from the JSON in `FAKE_LSP_CONFIG`; every message it receives is
//! appended to the JSONL file `FAKE_LSP_LOG`.

use serde_json::{Value, json};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

fn main() {
    let config: Value = std::env::var("FAKE_LSP_CONFIG").ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or(json!({}));
    let log_file = std::env::var("FAKE_LSP_LOG").ok();
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let send = {
        let out = out.clone();
        move |message: Value| {
            let body = serde_json::to_vec(&message).unwrap();
            let mut out = out.lock().unwrap();
            let _ = out.write_all(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes());
            let _ = out.write_all(&body);
            let _ = out.flush();
        }
    };
    let log = |message: &Value| {
        if let Some(file) = &log_file
            && let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(file)
        {
            // One write per line: several servers may share the log.
            let _ = file.write_all(format!("{}\n", json!({ "in": message })).as_bytes());
        }
    };
    let delay = config.get("delay").and_then(Value::as_u64).unwrap_or(0);
    let mut decoder = code_lsp::jsonrpc::Decoder::new();
    let mut stdin = std::io::stdin();
    let mut buffer = [0u8; 65536];
    loop {
        let n = match stdin.read(&mut buffer) {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        for message in decoder.push(&buffer[..n]) {
            log(&message);
            let id = message.get("id").cloned();
            let Some(method) = message.get("method").and_then(Value::as_str) else { continue };
            let params = message.get("params").cloned().unwrap_or(Value::Null);
            let reply = |id: Option<Value>, result: Value| json!({ "jsonrpc": "2.0", "id": id, "result": result });
            let later = |id: Option<Value>, result: Value| {
                let send = send.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(delay));
                    send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
                });
            };
            let get = |key: &str| config.get(key).cloned().unwrap_or(Value::Null);
            match method {
                "initialize" => send(reply(id, json!({ "capabilities": config.get("capabilities").cloned().unwrap_or(json!({})) }))),
                "initialized" => {
                    if config.get("askClient").and_then(Value::as_bool) == Some(true) {
                        send(
                            json!({ "jsonrpc": "2.0", "id": 9001, "method": "workspace/configuration", "params": { "items": [{ "section": "python" }, { "section": "python.analysis" }] } }),
                        );
                        send(json!({ "jsonrpc": "2.0", "id": 9002, "method": "bogus/request", "params": {} }));
                        send(json!({ "jsonrpc": "2.0", "method": "window/logMessage", "params": { "type": 3, "message": "hi" } }));
                    }
                }
                "shutdown" => send(reply(id, Value::Null)),
                "exit" => std::process::exit(0),
                "textDocument/didOpen" => {
                    if let Some(push) = config.get("push") {
                        let document = &params["textDocument"];
                        send(
                            json!({ "jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": { "uri": document["uri"], "version": document["version"], "diagnostics": push } }),
                        );
                    }
                }
                "textDocument/diagnostic" => {
                    send(reply(id, json!({ "kind": "full", "items": config.get("pull").cloned().unwrap_or(json!([])) })))
                }
                "textDocument/hover" => {
                    if let Some(marker) = config.get("crashOnHover").and_then(Value::as_str)
                        && !std::path::Path::new(marker).exists()
                    {
                        let _ = std::fs::write(marker, "x");
                        std::process::exit(3);
                    }
                    later(id, get("hover"));
                }
                "textDocument/completion" => later(id, get("completion")),
                "textDocument/signatureHelp" => send(reply(id, get("signature"))),
                "textDocument/definition" => send(reply(id, get("definition"))),
                "textDocument/formatting" => send(reply(id, get("formatting"))),
                _ => {
                    if id.is_some() {
                        send(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": method } }));
                    }
                }
            }
        }
    }
}
