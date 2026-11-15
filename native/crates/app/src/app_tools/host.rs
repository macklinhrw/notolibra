//! The app tools' host (D14): calls arrive on a session's reader thread and
//! run on the UI thread, where the app's state lives; the answer goes
//! straight back to the session's writer. Each call is checked against the
//! chat's permission for the tool's effect and recorded for the developer
//! screen ([`CallLog`]).

use super::{Call, Effect, ToolResult, catalogue, find};
use chat_model::RuntimeMode;
use chat_runtime::tools::{ToolContext, ToolHost, ToolReply, ToolSpec};
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui_kit::*;
use serde_json::Value;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

/// The namespace's description (`chatToolDescription`).
pub const DESCRIPTION: &str = "Read and act on the Notolibra app: its open tabs and their contents, notes with their links and mentions, the vault's search, PDFs and EPUB books, its web browser (with the user's sign-ins: open, read, click and type in pages; history, bookmarks, downloads), the Tasks applet (schedule, routines, completions; changes sync to Macklin Life when sync is on), its visible terminal tabs (only when the user asks for one), and the user's other chats (start, read, search, wait on, schedule).";

struct Request {
    context: ToolContext,
    name: String,
    args: Value,
    reply: ToolReply,
}

struct AppTools {
    specs: Vec<ToolSpec>,
    requests: UnboundedSender<Request>,
}

impl ToolHost for AppTools {
    fn description(&self) -> &str {
        DESCRIPTION
    }

    fn specs(&self) -> &[ToolSpec] {
        &self.specs
    }

    fn call(&self, context: ToolContext, name: &str, args: Value, reply: ToolReply) {
        if let Err(error) = self.requests.unbounded_send(Request { context, name: name.to_owned(), args, reply }) {
            error.into_inner().reply.send(ToolResult::failed("Notolibra is closing; try again after it restarts."));
        }
    }
}

/// The tools for a vault's chats, answered on the UI thread for as long as
/// a session can call them.
pub fn host(vault: PathBuf, space: crate::chat::Space, cx: &mut App) -> Arc<dyn ToolHost> {
    super::install_titles();
    let (requests, mut received) = unbounded::<Request>();
    cx.spawn(async move |cx: &mut AsyncApp| {
        use futures::StreamExt as _;
        while let Some(request) = received.next().await {
            let Request { context, name, args, reply } = request;
            let call = Call { name, args: super::Args::from_value(&args), vault: vault.clone(), chat: Some(context.chat) };
            // A tool this space's chats aren't offered (a name guessed or remembered) is refused.
            let task = match find(&call.name) {
                Some(tool) if !tool.category.offered_in(space == crate::chat::Space::Learn) => {
                    Task::ready(ToolResult::failed(format!("{} isn't available to this chat.", call.name)))
                }
                // A pack's tool while its data isn't installed.
                Some(tool) if !crate::learn::packs::offered(tool.name) => {
                    Task::ready(ToolResult::failed(crate::learn::packs::unavailable(tool.name).unwrap_or_default()))
                }
                _ => cx.update(|cx| run(call, cx)),
            };
            // Each call answers on its own, so a slow one holds up no other.
            cx.spawn(async move |_| reply.send(task.await)).detach();
        }
    })
    .detach();
    Arc::new(AppTools {
        specs: catalogue()
            .iter()
            .filter(|tool| tool.category.offered_in(space == crate::chat::Space::Learn) && crate::learn::packs::offered(tool.name))
            .map(|tool| tool.spec(&super::chats::DEFERRED))
            .collect(),
        requests,
    })
}

/// Runs a call: from a chat (checked against its permission) or from the
/// developer screen. Recorded in the [`CallLog`] when it answers.
pub fn run(call: Call, cx: &mut App) -> Task<ToolResult> {
    let started = Instant::now();
    let record = CallRecord {
        at: chrono::Local::now().format("%H:%M:%S").to_string(),
        chat: call.chat.clone(),
        tool: call.name.clone(),
        args: call.args.value(),
        ms: 0.,
        result: None,
    };
    let task = match find(&call.name) {
        None => Task::ready(ToolResult::failed(format!("Notolibra has no tool named {}.", call.name))),
        Some(tool) => match refusal(tool, &call, cx) {
            Some(why) => Task::ready(ToolResult::failed(why)),
            None if crate::appearance::vault(cx) != Some(call.vault.as_path()) => {
                Task::ready(ToolResult::failed("This chat's vault isn't the one open in Notolibra."))
            }
            None => super::browser::guarded(tool, call, cx),
        },
    };
    let log = CallLog::entity(cx);
    cx.spawn(async move |cx: &mut AsyncApp| {
        let result = task.await;
        let ms = started.elapsed().as_secs_f64() * 1000.;
        log::info!("app tools: {} answered in {ms:.1} ms ({})", record.tool, if result.success { "ok" } else { "failed" });
        let entry = CallRecord { ms, result: Some(result.clone()), ..record };
        let _ = log.update(cx, |log, cx| log.push(entry, cx));
        result
    })
}

/// Why the chat may not call `tool` now, if it may not. Changing tools
/// other than Tasks' (the browser's clicks and typing among them) need
/// Edit vault or Full access (D14).
fn refusal(tool: &super::Tool, call: &Call, cx: &App) -> Option<String> {
    // Chats a chat starts run with its permissions or lower (`chats`).
    if tool.effect != Effect::Changes || matches!(tool.category, super::Category::Tasks | super::Category::Chats) {
        return None;
    }
    let chat = call.chat.as_deref()?;
    let mode = crate::chat::chat_mode(&call.vault, chat, cx)?;
    (mode == RuntimeMode::ApprovalRequired).then(|| match tool.category {
        super::Category::Terminal => format!("{} runs commands or sends keys in a terminal the user sees, and this chat's permissions are Ask first. Tell the user what you would run and ask them to switch the chat to Edit vault (or run it themselves).", tool.name),
        super::Category::Web => format!("{} acts on a website or the vault for the user, and this chat's permissions are Ask first. Tell the user what you would do and ask them to switch the chat to Edit vault (or do it themselves).", tool.name),
        _ => format!("{} changes the vault, and this chat's permissions are Ask first. Tell the user what you would change and ask them to switch the chat to Edit vault (or make the change themselves).", tool.name),
    })
}

/// One call, for the developer screen.
#[derive(Clone, Debug)]
pub struct CallRecord {
    pub at: String,
    /// The chat that made it; `None` from the developer screen.
    pub chat: Option<String>,
    pub tool: String,
    pub args: Value,
    pub ms: f64,
    pub result: Option<ToolResult>,
}

/// The latest calls, newest last.
#[derive(Default)]
pub struct CallLog {
    pub calls: VecDeque<CallRecord>,
}

struct LogGlobal(Entity<CallLog>);

impl Global for LogGlobal {}

const KEPT: usize = 200;

impl CallLog {
    pub fn entity(cx: &mut App) -> Entity<CallLog> {
        if let Some(global) = cx.try_global::<LogGlobal>() {
            return global.0.clone();
        }
        let log = cx.new(|_| CallLog::default());
        cx.set_global(LogGlobal(log.clone()));
        log
    }

    fn push(&mut self, record: CallRecord, cx: &mut Context<Self>) {
        self.calls.push_back(record);
        while self.calls.len() > KEPT {
            self.calls.pop_front();
        }
        cx.notify();
    }
}
