//! Learn's tools, headless: `notolibra-native --learn-tools <vault>
//! [--as <role>] [--read-only] <calls.jsonl | ->`. Each line is one call,
//! `{"tool": "import_deck", "args": {…}, "as": "deck-builder"}`, run through
//! the same handlers a lesson's chats call (`app_tools::host::run`), in
//! order, each answered before the next starts. No window opens, no browser
//! engine starts and no model is called: the caller plays the tutor or an
//! agent, as the fake Claude does in the Learn check.
//!
//! - **Role:** a call acts as `as` (else `--as`, else the tutor), so tutor-only
//!   tools (`set_stage`, `import_report`'s `seen`) refuse an agent as they
//!   would in a chat. Name the lesson with `lesson` in `args`.
//! - **Permissions:** Edit vault, as a lesson's chats run by default;
//!   `--read-only` refuses every tool that changes the vault.
//! - **Tools:** those a Learn chat is offered (Learn, notes, search, a pack's
//!   while its data is installed), plus `start_lesson` (`title`, `goal`,
//!   `minutes_per_day`): the lesson's folder and note as New lesson makes
//!   them, without a tutor chat (the course page offers Start the tutor).
//! - **Output:** each call's result on stdout, `### <n> <tool> (as <role>): ok|failed`
//!   then its text; the exit status is 1 when any call failed.
//! - **Support folder:** `NOTOLIBRA_SUPPORT_DIR` (else the app's), where the
//!   packs' data is read and the vault index keeps its cache. With the vault
//!   the daily app has open, give a scratch one with `packs/` linked in, so
//!   the two processes never share an index cache.

use crate::{agent_tools, app_tools, appearance, kind_notes, learn};
use agent_tools::{Call, Effect, ToolResult};
use gpui_kit::*;
use serde_json::Value;
use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};

/// The run the command line asks for, if it asks for one.
pub struct Run {
    vault: PathBuf,
    input: String,
    role: Option<String>,
    read_only: bool,
}

pub fn wanted() -> Option<Result<Run, String>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("--learn-tools") {
        return None;
    }
    Some(parse(&args[1..]))
}

const USAGE: &str = "notolibra-native --learn-tools <vault> [--as <role>] [--read-only] <calls.jsonl | ->";

fn parse(args: &[String]) -> Result<Run, String> {
    let (mut positional, mut role, mut read_only) = (Vec::new(), None, false);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--as" => role = Some(it.next().ok_or("--as takes a role")?.clone()),
            "--read-only" => read_only = true,
            other if other.starts_with("--") => return Err(format!("{other} isn't an option. Usage: {USAGE}")),
            other => positional.push(other.to_owned()),
        }
    }
    let [vault, input] = positional.as_slice() else { return Err(format!("Usage: {USAGE}")) };
    let vault = std::fs::canonicalize(vault).map_err(|e| format!("No vault at {vault}: {e}"))?;
    if let Some(role) = &role {
        check_role(role)?;
    }
    Ok(Run { vault, input: input.clone(), role, read_only })
}

fn check_role(role: &str) -> Result<(), String> {
    match ::learn::pipeline::role(role) {
        Some(_) => Ok(()),
        None => Err(format!(
            "{role} isn't a role; the roles are {}.",
            ::learn::pipeline::ROLES.iter().map(|r| r.id).collect::<Vec<_>>().join(", ")
        )),
    }
}

struct Line {
    tool: String,
    args: Value,
    role: Option<String>,
}

fn read_calls(input: &str) -> Result<Vec<Line>, String> {
    let text = if input == "-" {
        let mut text = String::new();
        for line in std::io::stdin().lock().lines() {
            text.push_str(&line.map_err(|e| e.to_string())?);
            text.push('\n');
        }
        text
    } else {
        std::fs::read_to_string(input).map_err(|e| format!("Couldn't read {input}: {e}"))?
    };
    let mut calls = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let value: Value = serde_json::from_str(line).map_err(|e| format!("line {}: {e}", n + 1))?;
        let tool = value.get("tool").and_then(Value::as_str).ok_or_else(|| format!("line {}: no \"tool\"", n + 1))?.to_owned();
        if let Some(key) = value.as_object().and_then(|o| o.keys().find(|k| !["tool", "args", "as"].contains(&k.as_str()))) {
            return Err(format!("line {}: a call takes \"tool\", \"args\" and \"as\", not \"{key}\"", n + 1));
        }
        let role = value.get("as").and_then(Value::as_str).map(str::to_owned);
        if let Some(role) = &role {
            check_role(role).map_err(|e| format!("line {}: {e}", n + 1))?;
        }
        calls.push(Line { tool, args: value.get("args").cloned().unwrap_or(Value::Object(Default::default())), role });
    }
    Ok(calls)
}

/// Runs the calls and quits; the process's exit status says whether all answered.
pub fn run(run: Run) -> anyhow::Result<()> {
    let calls = read_calls(&run.input).map_err(anyhow::Error::msg)?;
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        cx.set_activation_policy(ActivationPolicy::Accessory);
        appearance::set_follower(crate::embeddings::sync);
        appearance::init(&run.vault, cx);
        agent_tools::set_catalogue(app_tools::catalogue);
        app_tools::install_titles();
        cx.spawn(async move |cx: &mut AsyncApp| {
            for (n, line) in calls.into_iter().enumerate() {
                let role = line.role.clone().or_else(|| run.role.clone());
                let shown = role.clone().unwrap_or_else(|| ::learn::pipeline::TUTOR.into());
                let task = cx.update(|cx| call(&run.vault, &line, role, run.read_only, cx));
                let result = task.await;
                if !result.success {
                    done.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                let mut out = std::io::stdout().lock();
                let _ = writeln!(
                    out,
                    "### {} {} (as {shown}): {}\n{}\n",
                    n + 1,
                    line.tool,
                    if result.success { "ok" } else { "failed" },
                    result.text
                );
                let _ = out.flush();
            }
            learn::learn_tools::set_headless_role(None);
            // Writes the index was told of reach its cache before the process ends.
            crate::index::of(&run.vault).flush();
            // gpui's run doesn't return on macOS, so the status is set here.
            std::process::exit(if done.load(std::sync::atomic::Ordering::Relaxed) { 1 } else { 0 });
        })
        .detach();
    });
    Ok(())
}

fn call(vault: &Path, line: &Line, role: Option<String>, read_only: bool, cx: &mut App) -> Task<ToolResult> {
    if line.tool == "start_lesson" {
        return if read_only {
            Task::ready(ToolResult::failed("start_lesson changes the vault, and this run is --read-only."))
        } else {
            Task::ready(start_lesson(vault, &line.args))
        };
    }
    let Some(tool) = app_tools::find(&line.tool) else {
        return Task::ready(ToolResult::failed(format!("Notolibra has no tool named {}.", line.tool)));
    };
    if !tool.category.offered_in(true) {
        return Task::ready(ToolResult::failed(format!("{} isn't offered to a lesson's chats.", tool.name)));
    }
    if !learn::packs::offered(tool.name) {
        return Task::ready(ToolResult::failed(learn::packs::unavailable(tool.name).unwrap_or_default()));
    }
    if read_only && tool.effect == Effect::Changes {
        return Task::ready(ToolResult::failed(format!("{} changes the vault, and this run is --read-only.", tool.name)));
    }
    learn::learn_tools::set_headless_role(role);
    app_tools::host::run(
        Call { name: line.tool.clone(), args: app_tools::Args::from_value(&line.args), vault: vault.to_owned(), chat: None },
        cx,
    )
}

/// A lesson's folder and note, as New lesson makes them (`learn::lesson::new_note`), with no tutor.
fn start_lesson(vault: &Path, args: &Value) -> ToolResult {
    let text = |key: &str| args.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    if let Some(key) =
        args.as_object().and_then(|o| o.keys().find(|k| !["title", "goal", "minutes_per_day", "finish_by"].contains(&k.as_str())))
    {
        return ToolResult::failed(format!(
            "start_lesson has no `{key}`: it takes `title`, `goal`, `minutes_per_day` and `finish_by` (YYYY-MM-DD)."
        ));
    }
    let Some(goal) = text("goal") else { return ToolResult::failed("start_lesson needs `goal`.") };
    let title = text("title").map(::learn::props::file_title).unwrap_or_else(|| ::learn::lesson::title_from_goal(goal));
    let minutes = args.get("minutes_per_day").and_then(Value::as_u64).map(|m| m as u32);
    let finish_by = match text("finish_by").map(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d")) {
        Some(Err(e)) => return ToolResult::failed(format!("finish_by: {e} (YYYY-MM-DD)")),
        Some(Ok(d)) => Some(d),
        None => None,
    };
    let (folder, _) = ::learn::lesson::paths(&title);
    if vault.join(&folder).exists() {
        return ToolResult::failed(format!("{folder} exists already."));
    }
    let content =
        ::learn::lesson::new_note(&title, goal, ::learn::lesson::Pace { minutes, finish_by }, None, chrono::Local::now().date_naive());
    match kind_notes::create(vault, &folder, &title, &content, chrono::Local::now().naive_local(), kind_notes::Taken::Refuse) {
        Ok(created) => {
            crate::index::of(vault).touched([created.path.clone()]);
            ToolResult::ok(format!("Created the lesson {} ([[{}]]), at the goal stage, with no tutor chat yet.", created.path, title))
        }
        Err(error) => ToolResult::failed(error),
    }
}
