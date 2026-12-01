//! Generated chat titles (docs/native-chat.md, "Generated titles"), and any
//! other one-shot question to a small model ([`ask_json`]; note
//! suggestions): one short run of the chat's own provider through its local CLI login, after
//! T3 Code's thread titles (`apps/server/src/textGeneration`, read at
//! 125b619; behaviour only, nothing copied).
//!
//! - **Claude Code:** `claude -p` with a JSON schema for the answer, the
//!   model (`--model`, `haiku` by default) and effort (`--effort`, `low` by
//!   default), [`ONE_SHOT`] added to the system prompt, no tools, no slash
//!   commands, no MCP servers, hooks off and no
//!   saved session, in an empty folder of its own.
//! - **Codex:** `codex exec --ephemeral` with the model (`--model`,
//!   `gpt-6-luna` by default) and effort (`model_reasoning_effort`, `low` by
//!   default), read-only, plugins, apps and the user's MCP servers off, the
//!   answer's schema in a file and the last message written to another.
//! - **OpenCode:** a session of the shared server's that may use no tools,
//!   asked once (`generate`) with the answer's schema in the prompt, and
//!   deleted after (`opencode::one_shot`).
//! - **Antigravity:** an `agy acp` session of its own on the model and
//!   thinking level (`gemini-3.8-flash` at low by default), every request
//!   refused, the answer's schema in the prompt; closed and removed from
//!   agy's history after (`antigravity::one_shot`).
//!
//! The model is Settings → Text generation's ([`TextModel`],
//! `chat_model::text_generation`); the constants below are the defaults.
//!
//! The prompt goes in on stdin. A run that outlives its timeout is stopped
//! (its whole process group) and reported as failed; the engine then keeps
//! the provisional title.

use crate::process::Launch;
use chat_model::text_generation::TextModel;
use chat_model::{ProviderId, TitleRequest};
use serde_json::Value;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Claude's small, fast model (an alias the CLI resolves to the current
/// Haiku): the default when nothing is chosen.
pub const CLAUDE_TITLE_MODEL: &str = chat_model::text_generation::CLAUDE_TEXT_MODEL;
/// Codex's small model for text generation (T3 Code's default) and its effort.
pub const CODEX_TITLE_MODEL: &str = chat_model::text_generation::CODEX_TEXT_MODEL;
pub const CODEX_TITLE_EFFORT: &str = chat_model::text_generation::CODEX_TEXT_EFFORT;

/// Added to Claude Code's system prompt for every one-shot run: Haiku 5.5
/// thinks at length even at low effort, and this cuts it to none or a few
/// hundred tokens: a note suggestion in 2–5 s instead of 6–9, with picks as
/// good (archive/electron/scripts/research/tag-suggest, "Speed").
pub const ONE_SHOT: &str = "Answer at once: this is a quick, low-stakes request. Do not deliberate; pick from the lists given, if any, and call StructuredOutput immediately.";

/// [`ONE_SHOT`] for a model told the answer's schema in words (OpenCode, Antigravity).
const ONE_SHOT_PLAIN: &str = "Answer at once: this is a quick, low-stakes request. Do not deliberate; pick from the lists given, if any.";

/// The JSON object in a model's text answer (alone, or in a code fence).
fn json_object(reply: &str) -> Option<Value> {
    let trimmed = reply.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
    let start = trimmed.find('{')?;
    let end = trimmed.rfind('}')?;
    serde_json::from_str::<Value>(&trimmed[start..=end]).ok().filter(Value::is_object)
}

const SCHEMA: &str = r#"{"type":"object","properties":{"title":{"type":"string"}},"required":["title"],"additionalProperties":false}"#;

/// Runs the title request with `launch` (the provider's CLI); the model's
/// answer, raw (the engine sanitises it).
pub fn generate(launch: &Launch, request: &TitleRequest) -> Result<String, String> {
    let answer = run_once(launch, &request.text_model(), &request.prompt, SCHEMA, &request.images, request.timeout_ms)?;
    Ok(match answer {
        Answer::Object(object) => object.get("title").and_then(Value::as_str).map(str::to_owned).unwrap_or_else(|| object.to_string()),
        Answer::Text(text) => text,
    })
}

/// A title for something other than a chat (a new lesson): `prompt` run
/// as a title request with `model`, the answer cleaned
/// (`instructions::sanitize_title`). Blocks; run it off the UI thread.
pub fn generate_title(model: &TextModel, prompt: String, timeout_ms: u64) -> Result<String, String> {
    let launch = resolve(model.provider)?;
    let request = TitleRequest {
        provider: model.provider,
        model: Some(model.model.clone()),
        effort: model.effort.clone(),
        prompt,
        images: Vec::new(),
        timeout_ms,
    };
    let raw = generate(&launch, &request)?;
    chat_model::instructions::sanitize_title(&raw).ok_or_else(|| "The model gave no usable title.".to_owned())
}

/// One short question to `model` through its provider's local CLI login, answered as JSON matching `schema` (a JSON Schema object whose
/// properties are all required, as Codex's structured output wants): the
/// same run as a title's (no tools, an empty folder, nothing saved, stopped
/// after `timeout_ms`). Note suggestions use it (`note_model::suggest`).
/// Blocks; run it off the UI thread.
pub fn ask_json(model: &TextModel, prompt: &str, schema: &str, timeout_ms: u64) -> Result<Value, String> {
    let launch = resolve(model.provider)?;
    match run_once(&launch, model, prompt, schema, &[], timeout_ms)? {
        Answer::Object(object) => Ok(object),
        Answer::Text(text) => serde_json::from_str::<Value>(text.trim())
            .ok()
            .filter(Value::is_object)
            .ok_or_else(|| "The model answered in an unexpected format.".to_owned()),
    }
}

fn resolve(provider: ProviderId) -> Result<Launch, String> {
    match provider {
        ProviderId::Codex => crate::process::resolve_codex(),
        ProviderId::Claude => crate::process::resolve_claude(),
        ProviderId::OpenCode => crate::process::resolve_opencode(),
        ProviderId::Antigravity => crate::process::resolve_antigravity(),
    }
}

/// What a one-shot run answered: the structured object (Claude Code's
/// `structured_output`), or the text it wrote (Codex's last message, or
/// Claude's result without one).
enum Answer {
    Object(Value),
    Text(String),
}

fn run_once(launch: &Launch, model: &TextModel, prompt: &str, schema: &str, images: &[String], timeout_ms: u64) -> Result<Answer, String> {
    let folder = Scratch::new()?;
    let limit = Duration::from_millis(timeout_ms);
    match model.provider {
        ProviderId::Claude => claude(launch, model, prompt, schema, &folder.0, limit),
        ProviderId::Codex => codex(launch, model, prompt, schema, images, &folder.0, limit).map(Answer::Text),
        // OpenCode's shared server answers in a session of its own, deleted after.
        ProviderId::OpenCode => {
            let prompt = format!(
                "{ONE_SHOT_PLAIN}\n\n{prompt}\n\nAnswer with only a JSON object matching this JSON Schema, and nothing else: {schema}"
            );
            let reply = crate::opencode::one_shot(launch, &folder.0, &model.model, model.effort.as_deref(), &prompt, limit)?;
            Ok(json_object(&reply).map(Answer::Object).unwrap_or(Answer::Text(reply)))
        }
        ProviderId::Antigravity => {
            let prompt = format!(
                "{ONE_SHOT_PLAIN}\n\n{prompt}\n\nAnswer with only a JSON object matching this JSON Schema, and nothing else: {schema}"
            );
            let reply = crate::antigravity::one_shot(launch, &folder.0, &model.model, model.effort.as_deref(), &prompt, limit)?;
            Ok(json_object(&reply).map(Answer::Object).unwrap_or(Answer::Text(reply)))
        }
    }
}

/// An empty folder for one run, removed after it.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Scratch, String> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!("notolibra-title-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).map_err(|e| format!("Could not make a folder for the title run: {e}"))?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn claude(launch: &Launch, model: &TextModel, prompt: &str, schema: &str, cwd: &Path, limit: Duration) -> Result<Answer, String> {
    let mut args = vec![
        "-p",
        "--output-format",
        "json",
        "--json-schema",
        schema,
        "--model",
        model.model.as_str(),
        "--tools",
        "",
        "--disable-slash-commands",
        "--strict-mcp-config",
        "--permission-mode",
        "dontAsk",
        "--no-session-persistence",
        "--settings",
        r#"{"disableAllHooks":true}"#,
        "--append-system-prompt",
        ONE_SHOT,
    ];
    // As a chat passes it (`claude::launch_args`); the model's default otherwise.
    if let Some(effort) = &model.effort {
        args.extend(["--effort", effort.as_str()]);
    }
    let env = [("CLAUDE_CODE_AUTO_CONNECT_IDE", "0"), ("ENABLE_CLAUDEAI_MCP_SERVERS", "false")];
    let output = run(launch, &args, cwd, &env, prompt, limit)?;
    let stdout = output.stdout.trim();
    let parsed: Option<Value> = serde_json::from_str(stdout).ok();
    // One result object, or (with --verbose) every message with the result last.
    let result = match &parsed {
        Some(Value::Array(messages)) => messages.iter().rev().find(|m| m.get("type").and_then(Value::as_str) == Some("result")).cloned(),
        Some(object) => Some(object.clone()),
        None => None,
    };
    if !output.success || result.as_ref().is_some_and(|r| r.get("is_error") == Some(&Value::Bool(true))) {
        let detail = result
            .as_ref()
            .and_then(|r| r.get("result"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .map(str::to_owned);
        return Err(format!("Claude Code could not answer: {}", detail.unwrap_or_else(|| output.detail())));
    }
    let result = result.ok_or_else(|| "Claude Code answered in an unexpected format.".to_owned())?;
    if let Some(object) = result.get("structured_output").filter(|s| s.is_object()) {
        return Ok(Answer::Object(object.clone()));
    }
    result
        .get("result")
        .and_then(Value::as_str)
        .map(|text| Answer::Text(text.to_owned()))
        .ok_or_else(|| "Claude Code gave no answer.".to_owned())
}

fn codex(
    launch: &Launch,
    model: &TextModel,
    prompt: &str,
    schema_text: &str,
    images: &[String],
    cwd: &Path,
    limit: Duration,
) -> Result<String, String> {
    let started = Instant::now();
    let schema = cwd.join("schema.json");
    let answer = cwd.join("answer.json");
    std::fs::write(&schema, schema_text).map_err(|e| e.to_string())?;
    std::fs::write(&answer, "").map_err(|e| e.to_string())?;
    // A user's MCP server could act on the prompt: those enabled are turned
    // off by name (Codex merges `mcp_servers={}` rather than replacing it).
    let servers = codex_mcp_servers(launch, cwd, Duration::from_secs(10).min(limit));
    let off = (!servers.is_empty()).then(|| {
        format!(
            "mcp_servers={{{}}}",
            servers
                .iter()
                .map(|name| format!("{}={{enabled=false}}", serde_json::to_string(name).unwrap_or_default()))
                .collect::<Vec<_>>()
                .join(",")
        )
    });
    let effort =
        model.effort.as_ref().map(|effort| format!("model_reasoning_effort={}", serde_json::to_string(effort).unwrap_or_default()));
    let mut args: Vec<&str> = vec!["exec", "--config", "features.plugins=false", "--config", "features.apps=false"];
    if let Some(off) = &off {
        args.extend(["--config", off.as_str()]);
    }
    let (schema_path, answer_path) = (schema.to_string_lossy().into_owned(), answer.to_string_lossy().into_owned());
    args.extend(["--ephemeral", "--skip-git-repo-check", "-s", "read-only", "--model", model.model.as_str()]);
    if let Some(effort) = &effort {
        args.extend(["--config", effort.as_str()]);
    }
    args.extend(["--output-schema", schema_path.as_str(), "--output-last-message", answer_path.as_str()]);
    for image in images {
        args.extend(["--image", image.as_str()]);
    }
    args.push("-");
    let output = run(launch, &args, cwd, &[], prompt, limit.saturating_sub(started.elapsed()))?;
    if !output.success {
        return Err(format!("Codex could not answer: {}", output.detail()));
    }
    let text = std::fs::read_to_string(&answer).map_err(|e| format!("Codex's answer could not be read: {e}"))?;
    if text.trim().is_empty() {
        return Err("Codex gave no answer.".into());
    }
    Ok(text)
}

/// The MCP servers Codex would start, enabled ones only (`codex mcp list
/// --json`); none when that fails or is slow.
fn codex_mcp_servers(launch: &Launch, cwd: &Path, limit: Duration) -> Vec<String> {
    let args = ["--config", "features.plugins=false", "--config", "features.apps=false", "mcp", "list", "--json"];
    let Ok(output) = run(launch, &args, cwd, &[], "", limit) else { return Vec::new() };
    if !output.success {
        log::warn!("chat titles: `codex mcp list` failed; the title run keeps Codex's MCP servers");
        return Vec::new();
    }
    let Ok(Value::Array(servers)) = serde_json::from_str::<Value>(output.stdout.trim()) else { return Vec::new() };
    servers
        .iter()
        .filter(|s| s.get("enabled").and_then(Value::as_bool).unwrap_or(true))
        .filter_map(|s| s.get("name").and_then(Value::as_str).map(str::to_owned))
        .collect()
}

struct Output {
    success: bool,
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Output {
    fn detail(&self) -> String {
        let text = if self.stderr.trim().is_empty() { self.stdout.trim() } else { self.stderr.trim() };
        // The last lines say what went wrong.
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        let tail = lines[lines.len().saturating_sub(3)..].join(" ");
        if tail.is_empty() {
            format!("it stopped with code {}", self.code.map(|c| c.to_string()).unwrap_or_else(|| "?".into()))
        } else {
            tail.chars().take(400).collect()
        }
    }
}

/// Runs `launch args` in `cwd` in its own process group with `input` on
/// stdin; stops the group after `limit`.
fn run(launch: &Launch, args: &[&str], cwd: &Path, env: &[(&str, &str)], input: &str, limit: Duration) -> Result<Output, String> {
    // Under the group watchdog, as sessions are: a run the app quits during stops with it.
    let all: Vec<String> = launch.args.iter().cloned().chain(args.iter().map(|a| (*a).to_owned())).collect();
    let crate::process::Watched { mut command, read, write: _watch } =
        crate::process::watched(&launch.program, &all).map_err(|e| format!("Could not start {}: {e}", launch.program.display()))?;
    command.current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    crate::process::clean_env(&mut command);
    for (key, value) in env {
        command.env(key, value);
    }
    let spawned = command.spawn();
    drop(read);
    let mut child = spawned.map_err(|e| format!("Could not start {}: {e}", launch.program.display()))?;
    let pid = child.id() as i32;
    let mut stdin = child.stdin.take();
    let input = input.to_owned();
    let writer = std::thread::spawn(move || {
        if let Some(stdin) = stdin.as_mut() {
            let _ = stdin.write_all(input.as_bytes());
        }
        // Dropping stdin closes it: the CLI reads to its end.
    });
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            // Read whole and lossily: a byte that isn't UTF-8 never cuts the output short.
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
    };
    let stdout = read(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let stderr = read(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < limit => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                unsafe { libc::kill(-pid, libc::SIGTERM) };
                let grace = Instant::now();
                while grace.elapsed() < Duration::from_secs(1) && matches!(child.try_wait(), Ok(None)) {
                    std::thread::sleep(Duration::from_millis(20));
                }
                unsafe { libc::kill(-pid, libc::SIGKILL) };
                let _ = child.wait();
                let _ = writer.join();
                return Err(format!("The run took longer than {} s and was stopped.", limit.as_secs()));
            }
            Err(error) => return Err(error.to_string()),
        }
    };
    let _ = writer.join();
    Ok(Output {
        success: status.success(),
        code: status.code(),
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    })
}
