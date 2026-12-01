//! Chats the agents start, read, search and wait on, and scheduled runs
//! (docs/native-chat.md, October 28, 2026). After T3 Code's orchestrator
//! and thread toolkits at 125b619 (`delegate_task`, `t3_thread_launch`,
//! `t3_thread_send`, `t3_thread_read`, `t3_thread_search`,
//! `t3_thread_wait`, `task_status`, `task_cancel`, `schedule_task`,
//! `list_scheduled_tasks`, `delete_scheduled_task`, `run_scheduled_task_now`);
//! behaviour only, nothing copied. The rules are T3's:
//!
//! - **Permissions:** a chat started here runs with permissions no broader
//!   than the calling chat's: asked for higher, it's refused; left to the
//!   new-chat default, that is lowered to the caller's. Its model defaults
//!   to the user's new-chat model.
//! - **Background** (T3's `mode: "async"`, the default): the call returns at
//!   once and the chat's end wakes the caller (`engine::delegation`). Not in
//!   the background, the call waits (10 minutes by default, at most 60) and
//!   a timeout leaves it running, its end then waking the caller.
//! - **Messaging:** a chat this chat started takes follow-ups freely; any
//!   other chat only after the user allows it in a card (T3 lets any chat
//!   message any thread within its modes; ours asks).
//! - **Limits:** T3 has no hard depth or count limit (its instructions tell
//!   a child to start none unless its task says to); here a chat started by
//!   another's agent may start chats one level further at most
//!   (`delegation::MAX_DEPTH`), and a chat runs at most
//!   `delegation::MAX_RUNNING` chats at once.
//! - **Schedules:** agents create and change them without asking (T3's
//!   `schedule_task` needs no confirmation either); they run at the caller's
//!   permissions or lower, and an agent may change or run only schedules
//!   whose runs are no broader than its own chat's.

use crate::agent_tools::{Args, Call, Category, Effect, Tool, ToolResult, boolean, integer, ready, string};
use crate::chat::ChatHub;
use chat_model::Role;
use chat_model::delegation::{self, DelegatedFrom, MAX_DEPTH, MAX_RUNNING};
use chat_model::schedules::{self as sched, CreatedBy, RunStatus, Schedule, ScheduleKind, ScheduleTarget};
use chat_model::*;
use futures::channel::oneshot;
use gpui_kit::*;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// T3's wait: 10 minutes by default, an hour at most.
const WAIT_DEFAULT_MS: i64 = 10 * 60_000;
const WAIT_MAX_MS: i64 = 60 * 60_000;
/// T3's prompt cap.
const MAX_PROMPT: usize = 120_000;
/// `read_chat`'s defaults and caps (T3: 50 items default, 100 max; 50,000 characters an item).
const READ_DEFAULT: usize = 20;
const READ_MAX: usize = 100;
const ITEM_DEFAULT_CHARS: usize = 4_000;
const ITEM_MAX_CHARS: usize = 50_000;
/// T3's `next` for a chat whose end will wake the caller.
const WAKES: &str = "Its end wakes this chat with its final reply: end your turn or go on with other work. Don't wait on it or poll it.";

fn now_ms() -> Millis {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as Millis).unwrap_or(0)
}

pub fn hub(call: &Call, cx: &mut App) -> Result<Entity<ChatHub>, String> {
    // The caller's own hub (a Learn agent's is Learn's), else the Chat applet's.
    match &call.chat {
        Some(chat) => crate::chat::hub_of(&call.vault, chat, cx),
        None => crate::chat::hub(&call.vault, cx),
    }
    .ok_or_else(|| "The chat store isn't available.".to_owned())
}

/// How much a mode allows (T3's `runtimeModeRank`).
fn rank(mode: RuntimeMode) -> usize {
    RuntimeMode::ALL.iter().position(|m| *m == mode).unwrap_or(0)
}

fn parse_mode(text: &str) -> Option<RuntimeMode> {
    match text.trim().to_ascii_lowercase().replace([' ', '_'], "-").as_str() {
        "ask-first" | "approval-required" | "supervised" => Some(RuntimeMode::ApprovalRequired),
        "edit-vault" | "auto-accept-edits" => Some(RuntimeMode::AutoAcceptEdits),
        "auto" => Some(RuntimeMode::Auto),
        "full-access" => Some(RuntimeMode::FullAccess),
        _ => None,
    }
}

#[cfg_attr(not(test), allow(dead_code))]
fn mode_id(mode: RuntimeMode) -> &'static str {
    match mode {
        RuntimeMode::ApprovalRequired => "ask-first",
        RuntimeMode::AutoAcceptEdits => "edit-vault",
        RuntimeMode::Auto => "auto",
        RuntimeMode::FullAccess => "full-access",
    }
}

/// The caller's permissions (the developer screen's calls are the user's: Full access).
pub fn caller_mode(call: &Call, cx: &App) -> RuntimeMode {
    call.chat.as_deref().and_then(|chat| crate::chat::chat_mode(&call.vault, chat, cx)).unwrap_or(RuntimeMode::FullAccess)
}

/// A new chat's settings from the arguments: the user's new-chat model and
/// permissions unless given, never above the caller's (T3's
/// `resolveRuntimeMode`: asked above is refused, a default steps down).
fn settings_from(args: &Args, caller: RuntimeMode, hub: &Entity<ChatHub>, cx: &App) -> Result<ChatSettings, String> {
    let default = crate::chat::model_picker::new_chat_model();
    let default_provider = default.provider;
    let service = &hub.read(cx).service;
    let model = args.text("model");
    let provider = match args.text("provider").map(|p| p.to_ascii_lowercase()) {
        Some(p) if p == "codex" => ProviderId::Codex,
        Some(p) if p == "claude" => ProviderId::Claude,
        Some(p) if p == "opencode" => ProviderId::OpenCode,
        Some(p) if p == "antigravity" => ProviderId::Antigravity,
        Some(other) => return Err(format!("`provider` is codex, claude, opencode or antigravity, not {other}.")),
        // A model alone names its provider.
        None => model
            .as_ref()
            .and_then(|m| ProviderId::ALL.into_iter().find(|p| service.status(*p).models.iter().any(|o| &o.id == m)))
            .unwrap_or(default_provider),
    };
    // The default's traits come with its model; a model or provider given starts them over.
    let given_model = model.is_some();
    let model = model.or_else(|| (provider == default_provider).then(|| default.model.clone()).flatten());
    let traits = (!given_model && provider == default_provider).then(|| default.clone());
    let mode = match args.text("permissions") {
        Some(text) => {
            let asked =
                parse_mode(&text).ok_or_else(|| format!("`permissions` is ask-first, edit-vault, auto or full-access, not {text}."))?;
            if rank(asked) > rank(caller) {
                return Err(format!(
                    "{} is broader than this chat's permissions ({}): a chat you start can't do more than you. Ask the user to start it themselves, or use {} or lower.",
                    asked.label(),
                    caller.label(),
                    caller.label()
                ));
            }
            asked
        }
        None => {
            let default = crate::chat::model_picker::new_chat_mode();
            if rank(default) > rank(caller) { caller } else { default }
        }
    };
    let base = traits.map(|t| t.settings(mode)).unwrap_or_default();
    Ok(ChatSettings { mode, model, effort: args.text("effort").or(base.effort.clone()), provider: Some(provider), ..base })
}

fn patch(settings: &ChatSettings) -> SettingsPatch {
    crate::chat::model_picker::ModelChoice::of(settings).patch(settings.mode)
}

/// "Codex · gpt-5.6 · Edit vault".
fn describe_settings(settings: &ChatSettings) -> String {
    let mut parts = vec![settings.provider().name().to_owned()];
    parts.extend(settings.model.clone());
    parts.extend(settings.effort.clone());
    parts.push(settings.mode.label().to_owned());
    parts.join(" · ")
}

/// Where a chat is, for the tools.
#[derive(Clone, Debug)]
enum Progress {
    /// Not in memory yet (it is being read).
    Loading,
    Working,
    /// An approval or a question waits on the user (T3: it ends a wait).
    NeedsUser(String),
    /// Its last turn ended.
    Ended {
        status: SubagentStatus,
        turn: String,
        reply: Option<String>,
    },
    /// It has never run.
    Idle,
}

fn progress(hub: &Entity<ChatHub>, chat: &str, cx: &mut App) -> Result<Progress, String> {
    let known = hub.read(cx).service.summaries().iter().any(|s| s.id == chat);
    let Some(state) = hub.read(cx).service.engine().thread(chat) else {
        if !known {
            return Err(format!("There is no chat {chat}. search_chats finds chats; a chat's id is in its brain-chat: link."));
        }
        hub.update(cx, |hub, _| hub.service.load(chat));
        return Ok(Progress::Loading);
    };
    if let Some(approval) = state.approvals.first() {
        let what = match approval.kind {
            ApprovalKind::Question => "a question for the user".to_owned(),
            _ => format!("the user's approval{}", approval.command.as_ref().map(|c| format!(" to run `{c}`")).unwrap_or_default()),
        };
        return Ok(Progress::NeedsUser(what));
    }
    let record = &state.record;
    let queued = !record.meta.queued.is_empty() && !state.held;
    if record.meta.status.busy() || record.running_turn().is_some() || state.compacting || queued {
        return Ok(Progress::Working);
    }
    match record.turns.iter().rev().find(|t| !t.kind.is_some_and(TurnKind::is_automatic)) {
        Some(turn) => Ok(Progress::Ended {
            status: delegation::status_of(turn),
            turn: turn.id.clone(),
            reply: delegation::final_reply(record, Some(&turn.id)).or(turn.error.clone()),
        }),
        None => Ok(Progress::Idle),
    }
}

/// The caller started `chat` (it's the caller's to message, wait on, stop).
fn owned(hub: &Entity<ChatHub>, caller: Option<&str>, chat: &str, cx: &App) -> Option<DelegatedFrom> {
    let caller = caller?;
    hub.read(cx).service.engine().thread(chat)?.record.meta.delegated_from().filter(|d| d.thread == caller)
}

fn set_origin(hub: &Entity<ChatHub>, chat: &str, origin: DelegatedFrom, cx: &mut App) {
    hub.update(cx, |hub, cx| {
        hub.command(Command::SetOrigin { thread: chat.to_owned(), delegated: Some(Some(origin)), scheduled: None }, cx)
    });
}

fn clip(text: &str, limit: usize) -> String {
    crate::agent_tools::clip(text, limit, "read_chat with a larger max_chars for more")
}

/// What a wait or a status says about a chat.
fn report(chat: &str, title: &str, progress: &Progress, reply_chars: usize) -> String {
    let head = format!("chat: {chat}\nlink: brain-chat:{chat}\ntitle: {title}");
    match progress {
        Progress::Loading | Progress::Working => format!("{head}\nstatus: working"),
        Progress::NeedsUser(what) => {
            format!("{head}\nstatus: waiting for {what}. The user answers it in that chat (the chat list shows it needs them); you can't.")
        }
        Progress::Idle => format!("{head}\nstatus: idle (it hasn't run)"),
        Progress::Ended { status, reply, .. } => match reply {
            Some(reply) => format!("{head}\nstatus: {}\nfinal reply:\n{}", delegation::status_word(*status), clip(reply, reply_chars)),
            None => format!("{head}\nstatus: {} (no reply)", delegation::status_word(*status)),
        },
    }
}

fn title_of(hub: &Entity<ChatHub>, chat: &str, cx: &App) -> String {
    hub.read(cx).service.summaries().into_iter().find(|s| s.id == chat).map(|s| s.title).unwrap_or_else(|| "New chat".into())
}

/// Waits until `chat` ends or needs the user, or `timeout` passes (T3's
/// `t3_thread_wait`). While the caller waits on a chat it started, the
/// chat's end wakes nobody; the answer delivers its reply. A timeout or a
/// question hands its end back to the wake.
fn wait_on(hub: Entity<ChatHub>, caller: Option<String>, chat: String, timeout: Duration, cx: &mut App) -> Task<ToolResult> {
    let mine = owned(&hub, caller.as_deref(), &chat, cx);
    if let Some(origin) = mine.clone().filter(|o| o.wake) {
        set_origin(&hub, &chat, DelegatedFrom { wake: false, ..origin }, cx);
    }
    let started = Instant::now();
    cx.spawn(async move |cx: &mut AsyncApp| {
        loop {
            let seen = cx.update(|cx| progress(&hub, &chat, cx));
            let progress = match seen {
                Ok(p) => p,
                Err(error) => return ToolResult::failed(error),
            };
            let title = cx.update(|cx| title_of(&hub, &chat, cx));
            let done = matches!(progress, Progress::Ended { .. } | Progress::NeedsUser(_) | Progress::Idle);
            if done || started.elapsed() >= timeout {
                let mut text = report(&chat, &title, &progress, 16_000);
                if let Some(origin) = &mine {
                    cx.update(|cx| {
                        let now = hub
                            .read(cx)
                            .service
                            .engine()
                            .thread(&chat)
                            .and_then(|t| t.record.meta.delegated_from())
                            .unwrap_or_else(|| origin.clone());
                        match &progress {
                            // Its reply reached the caller: no wake for this turn.
                            Progress::Ended { turn, .. } => {
                                set_origin(&hub, &chat, DelegatedFrom { delivered: Some(turn.clone()), wake: origin.wake, ..now }, cx)
                            }
                            // T3's upgrade: an unfinished wait leaves the end to the wake.
                            _ => set_origin(&hub, &chat, DelegatedFrom { wake: true, ..now }, cx),
                        }
                    });
                    if !done {
                        text = format!("{text}\nStill working after {:.1} s; it goes on. {WAKES}", started.elapsed().as_secs_f64());
                    } else if matches!(progress, Progress::NeedsUser(_)) {
                        text = format!("{text}\nOnce the user answers it goes on; {}", WAKES.to_lowercase());
                    }
                } else if !done {
                    text = format!(
                        "{text}\nStill working after {:.1} s; call wait_for_chat again or end your turn.",
                        started.elapsed().as_secs_f64()
                    );
                }
                return ToolResult::ok(text);
            }
            cx.background_executor().timer(Duration::from_millis(200)).await;
        }
    })
}

fn timeout_arg(args: &Args, default: i64) -> Result<Duration, String> {
    let ms = args.int("timeout_ms", 0)?.unwrap_or(default).min(WAIT_MAX_MS);
    Ok(Duration::from_millis(ms as u64))
}

// ---- start_chat ----

fn start_chat(call: Call, cx: &mut App) -> Task<ToolResult> {
    let hub = match hub(&call, cx) {
        Ok(hub) => hub,
        Err(error) => return ready(Err(error)),
    };
    let prompt = match call.args.required("prompt") {
        Ok(p) if p.chars().count() > MAX_PROMPT => return ready(Err(format!("`prompt` is longer than {MAX_PROMPT} characters."))),
        Ok(p) => p,
        Err(error) => return ready(Err(error)),
    };
    let mode = caller_mode(&call, cx);
    let settings = match settings_from(&call.args, mode, &hub, cx) {
        Ok(s) => s,
        Err(error) => return ready(Err(error)),
    };
    launch(call, hub, prompt, settings, None, cx)
}

/// Starts a chat as `call`'s agent with `settings` (already no broader than
/// the caller's) and, for Learn's agents, a role: `start_chat`'s rules for
/// depth, the running cap, the parent's record, waking and waiting
/// (`background`, `timeout_ms` and `title` from the call's arguments).
pub fn launch(
    call: Call,
    hub: Entity<ChatHub>,
    prompt: String,
    settings: ChatSettings,
    role: Option<String>,
    cx: &mut App,
) -> Task<ToolResult> {
    let caller = call.chat.clone();
    let caller_record = caller.as_ref().and_then(|c| hub.read(cx).service.engine().thread(c)).map(|t| t.record.clone());
    let depth = caller_record.as_ref().map_or(0, |r| r.meta.depth()) + 1;
    if caller.is_some() && depth > MAX_DEPTH {
        return ready(Err(format!(
            "This chat was started by another chat's agent; chats it starts can't start more (at most {MAX_DEPTH} levels). Do the work yourself."
        )));
    }
    if let Some(c) = &caller
        && hub.read(cx).service.engine().running_chats(c) >= MAX_RUNNING
    {
        return ready(Err(format!("This chat already runs {MAX_RUNNING} chats. Wait for one to end (or stop_chat one) first.")));
    }
    let background = call.args.get("background").and_then(Value::as_bool).unwrap_or(true);
    let timeout = match timeout_arg(&call.args, WAIT_DEFAULT_MS) {
        Ok(t) => t,
        Err(error) => return ready(Err(error)),
    };
    let title = call.args.text("title");
    let child = uuid::Uuid::new_v4().to_string();
    let task = delegation::task_id(&child);
    let text = match &caller_record {
        Some(parent) => format!("{}\n\n{prompt}", delegation::child_preface(&parent.meta.title, &parent.meta.id)),
        None => prompt.clone(),
    };
    // The call's own row in the caller's work log shows the chat (D13's agent rows).
    let running_title = (find_title("start_chat"))(&call.args, true);
    let tool_use = caller_record.as_ref().and_then(|r| {
        r.activities
            .iter()
            .rev()
            .find(|a| a.kind == ActivityKind::Tool && a.status == ActivityStatus::Running && a.title == running_title)
            .map(|a| a.id.clone())
    });
    let turn = caller_record.as_ref().and_then(|r| r.running_turn().map(|t| t.id.clone()));
    let errors = hub.update(cx, |hub, cx| {
        let mut errors = Vec::new();
        let mut run =
            |command: Command, hub: &mut ChatHub, cx: &mut Context<ChatHub>| errors.extend(hub.command(command, cx).errors.clone());
        run(Command::Create { id: child.clone(), settings: patch(&settings) }, hub, cx);
        if role.is_some() {
            run(Command::SetRole { thread: child.clone(), role: role.clone() }, hub, cx);
        }
        if let Some(parent) = &caller {
            run(
                Command::SetOrigin {
                    thread: child.clone(),
                    delegated: Some(Some(DelegatedFrom {
                        thread: parent.clone(),
                        task: task.clone(),
                        depth,
                        wake: background,
                        reported: None,
                        delivered: None,
                    })),
                    scheduled: None,
                },
                hub,
                cx,
            );
            let agent = Subagent {
                id: task.clone(),
                tool_use: tool_use.clone(),
                child: Some(child.clone()),
                kind: TaskKind::Agent,
                title: title.clone().unwrap_or_else(|| prompt.lines().next().unwrap_or("Chat").chars().take(60).collect()),
                agent_type: Some(delegation::CHAT_AGENT.into()),
                prompt: Some(prompt.clone()),
                model: settings.model.clone(),
                status: SubagentStatus::Pending,
                background,
                started_at: now_ms(),
                turn: turn.clone(),
                depth: Some(depth as i64),
                ..Default::default()
            };
            run(Command::Delegated { thread: parent.clone(), agent: Box::new(agent) }, hub, cx);
        }
        run(
            Command::Send {
                thread: child.clone(),
                client_id: format!("delegate:{child}"),
                text: text.clone(),
                context: Vec::new(),
                workspace: None,
            },
            hub,
            cx,
        );
        if let Some(title) = &title {
            run(Command::Rename { thread: child.clone(), title: title.clone() }, hub, cx);
        }
        errors
    });
    if let Some(error) = errors.last() {
        return ready(Err(format!("The chat couldn't start: {error}")));
    }
    log::info!(
        "chat tools: {} started chat {child} ({})",
        caller.as_deref().unwrap_or("the developer screen"),
        describe_settings(&settings)
    );
    let head = format!("chat: {child}\nlink: brain-chat:{child}\nmodel: {}", describe_settings(&settings));
    if background {
        let next = if caller.is_some() { WAKES } else { "Use wait_for_chat or read_chat to follow it." };
        return ready(Ok(format!("{head}\nstatus: working\n{next}")));
    }
    let task = wait_on(hub, caller, child, timeout, cx);
    cx.background_spawn(async move {
        let result = task.await;
        ToolResult { text: format!("model: {}\n{}", describe_settings(&settings), result.text), ..result }
    })
}

fn find_title(name: &str) -> fn(&Args, bool) -> String {
    crate::agent_tools::find(name).map(|t| t.title).unwrap_or(|_, _| String::new())
}

// ---- send_to_chat ----

/// Messages to chats the caller didn't start, waiting on the user.
pub struct ChatAsk {
    pub id: u64,
    /// The asking chat.
    pub chat: String,
    pub target: String,
    pub target_title: String,
    pub message: String,
    answer: Option<oneshot::Sender<bool>>,
}

/// Every chat's asks, and the pairs the user allowed (for this run of the app).
#[derive(Default)]
pub struct ChatAsks {
    asks: Vec<ChatAsk>,
    allowed: HashSet<(String, String)>,
    next: u64,
}

struct AsksGlobal(Entity<ChatAsks>);

impl Global for AsksGlobal {}

impl ChatAsks {
    pub fn entity(cx: &mut App) -> Entity<ChatAsks> {
        if let Some(global) = cx.try_global::<AsksGlobal>() {
            return global.0.clone();
        }
        let asks = cx.new(|_| ChatAsks::default());
        cx.set_global(AsksGlobal(asks.clone()));
        asks
    }

    /// The first ask `chat` has waiting: (id, the target's title, the message).
    pub fn of(chat: &str, cx: &App) -> Option<(u64, String, String)> {
        let asks = cx.try_global::<AsksGlobal>()?.0.read(cx);
        asks.asks.iter().find(|a| a.chat == chat).map(|a| (a.id, a.target_title.clone(), a.message.clone()))
    }

    pub fn answer(&mut self, id: u64, allow: bool, cx: &mut Context<Self>) {
        let Some(at) = self.asks.iter().position(|a| a.id == id) else { return };
        let mut ask = self.asks.remove(at);
        if allow {
            self.allowed.insert((ask.chat.clone(), ask.target.clone()));
        }
        if let Some(answer) = ask.answer.take() {
            let _ = answer.send(allow);
        }
        cx.notify();
    }

    /// The chat was stopped: its asks end unanswered.
    pub fn stop_chat(&mut self, chat: &str, cx: &mut Context<Self>) {
        let before = self.asks.len();
        self.asks.retain(|a| a.chat != chat);
        if self.asks.len() != before {
            cx.notify();
        }
    }

    fn ask(
        &mut self,
        chat: String,
        target: String,
        target_title: String,
        message: String,
        cx: &mut Context<Self>,
    ) -> oneshot::Receiver<bool> {
        let (sender, receiver) = oneshot::channel();
        self.next += 1;
        self.asks.retain(|a| a.chat != chat);
        self.asks.push(ChatAsk { id: self.next, chat, target, target_title, message, answer: Some(sender) });
        cx.notify();
        receiver
    }
}

fn send_to_chat(call: Call, cx: &mut App) -> Task<ToolResult> {
    let hub = match hub(&call, cx) {
        Ok(hub) => hub,
        Err(error) => return ready(Err(error)),
    };
    let (chat, message) = match (call.args.required("chat"), call.args.required("message")) {
        (Ok(c), Ok(m)) => (c, m),
        (Err(e), _) | (_, Err(e)) => return ready(Err(e)),
    };
    if message.chars().count() > MAX_PROMPT {
        return ready(Err(format!("`message` is longer than {MAX_PROMPT} characters.")));
    }
    let delivery = call.args.text("mode").unwrap_or_else(|| "auto".into());
    if !["auto", "queue", "steer"].contains(&delivery.as_str()) {
        return ready(Err("`mode` is auto, queue or steer.".into()));
    }
    let known = hub.read(cx).service.summaries().into_iter().find(|s| s.id == chat);
    let Some(summary) = known else { return ready(Err(format!("There is no chat {chat}. search_chats finds chats."))) };
    if call.chat.as_deref() == Some(chat.as_str()) {
        return ready(Err("That is this chat.".into()));
    }
    let mine = owned(&hub, call.chat.as_deref(), &chat, cx).is_some()
        || summary.origin.as_ref().and_then(|o| o.parent.as_deref()) == call.chat.as_deref() && call.chat.is_some();
    let caller = caller_mode(&call, cx);
    let target_mode = hub.read(cx).service.engine().thread(&chat).map(|t| t.record.meta.settings.mode);
    if let Some(mode) = target_mode.filter(|m| rank(*m) > rank(caller)) {
        return ready(Err(format!(
            "That chat runs with {} permissions, broader than this chat's ({}); you can't message it.",
            mode.label(),
            caller.label()
        )));
    }
    let asks = ChatAsks::entity(cx);
    let asked = match call.chat.clone().filter(|_| !mine) {
        Some(asker) if !asks.read(cx).allowed.contains(&(asker.clone(), chat.clone())) => {
            Some(asks.update(cx, |asks, cx| asks.ask(asker, chat.clone(), summary.title.clone(), message.chars().take(280).collect(), cx)))
        }
        _ => None,
    };
    let caller_chat = call.chat.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        if let Some(answer) = asked {
            match answer.await {
                Ok(true) => {}
                Ok(false) => {
                    return ToolResult::failed(
                        "The user declined: this chat may not message that chat. Tell them what you wanted to send instead.",
                    );
                }
                Err(_) => return ToolResult::failed("The request was withdrawn (the reply was stopped)."),
            }
        }
        // Loaded first (a chat out of memory takes its message once read).
        let loaded = cx.update(|cx| {
            let present = hub.read(cx).service.engine().thread(&chat).is_some();
            if !present {
                hub.update(cx, |hub, _| hub.service.load(&chat));
            }
            present
        });
        if !loaded {
            let started = Instant::now();
            while !cx.update(|cx| hub.read(cx).service.engine().thread(&chat).is_some()) {
                if started.elapsed() > Duration::from_secs(10) {
                    return ToolResult::failed("That chat couldn't be read from the store.");
                }
                cx.background_executor().timer(Duration::from_millis(50)).await;
            }
        }
        cx.update(|cx| {
            let state = hub.read(cx).service.engine().thread(&chat).cloned();
            let Some(state) = state else { return ToolResult::failed("That chat is gone.") };
            let busy = state.record.meta.status.busy();
            let id = format!("send:{}:{}", caller_chat.as_deref().unwrap_or("user"), uuid::Uuid::new_v4());
            let item = QueuedMessage {
                id: id.clone(),
                text: message.clone(),
                context: Vec::new(),
                workspace: None,
                images: Vec::new(),
                files: Vec::new(),
                compact: false,
            };
            let (command, how) = match (delivery.as_str(), busy) {
                ("queue", true) => (Command::Queue { thread: chat.clone(), item }, "queued after its reply"),
                ("steer", true) | ("auto", true) => (Command::Steer { thread: chat.clone(), item }, "steered into its running reply"),
                _ => (
                    Command::Send { thread: chat.clone(), client_id: id, text: message.clone(), context: Vec::new(), workspace: None },
                    "started a reply",
                ),
            };
            let update = hub.update(cx, |hub, cx| hub.command(command, cx));
            if let Some(error) = update.errors.last() {
                return ToolResult::failed(format!("Not sent: {error}"));
            }
            let next = if mine && owned(&hub, caller_chat.as_deref(), &chat, cx).is_some_and(|o| o.wake) {
                WAKES
            } else {
                "Use wait_for_chat to wait for its reply."
            };
            ToolResult::ok(format!("Sent to chat {chat} (brain-chat:{chat}); {how}. {next}"))
        })
    })
}

// ---- read_chat ----

fn read_chat(call: Call, cx: &mut App) -> Task<ToolResult> {
    let hub = match hub(&call, cx) {
        Ok(hub) => hub,
        Err(error) => return ready(Err(error)),
    };
    let chat = match call.args.required("chat") {
        Ok(c) => c,
        Err(e) => return ready(Err(e)),
    };
    let (limit, offset, chars) = match (call.args.int("limit", 1), call.args.int("offset", 0), call.args.int("max_chars", 1)) {
        (Ok(l), Ok(o), Ok(c)) => (
            l.map_or(READ_DEFAULT, |l| (l as usize).min(READ_MAX)),
            o.map(|o| o as usize),
            c.map_or(ITEM_DEFAULT_CHARS, |c| (c as usize).min(ITEM_MAX_CHARS)),
        ),
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => return ready(Err(e)),
    };
    let summaries = hub.read(cx).service.summaries();
    let summary = summaries.iter().find(|s| s.id == chat).cloned();
    if hub.read(cx).service.engine().thread(&chat).is_none() && summary.is_none() {
        return ready(Err(format!("There is no chat {chat}. search_chats finds chats.")));
    }
    let parent_title = move |id: &str| summaries.iter().find(|s| s.id == id).map(|s| s.title.clone()).unwrap_or_else(|| id.to_owned());
    let origin_line = summary.as_ref().and_then(|s| s.origin.clone()).map(|o| {
        let mut parts = Vec::new();
        if let Some(parent) = &o.parent {
            parts.push(format!("started by the chat “{}” (chat {parent})", parent_title(parent)));
        }
        if let Some(schedule) = &o.schedule {
            parts.push(format!("runs the schedule “{schedule}”"));
        }
        parts.join("; ")
    });
    let caller = call.chat.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        // A chat out of memory is read from the store first.
        let started = Instant::now();
        let record = loop {
            let found = cx.update(|cx| {
                let record = hub.read(cx).service.engine().thread(&chat).map(|t| t.record.clone());
                if record.is_none() {
                    hub.update(cx, |hub, _| hub.service.load(&chat));
                }
                record
            });
            match found {
                Some(record) => break record,
                None if started.elapsed() > Duration::from_secs(10) => {
                    return ToolResult::failed("That chat couldn't be read from the store.");
                }
                None => cx.background_executor().timer(Duration::from_millis(50)).await,
            }
        };
        let progress = cx.update(|cx| {
            let progress = progress(&hub, &chat, cx).ok();
            // Reading a chat it started delivers its reply (T3).
            if let (Some(origin), Some(Progress::Ended { turn, .. })) = (owned(&hub, caller.as_deref(), &chat, cx), &progress)
                && origin.delivered.as_deref() != Some(turn.as_str())
            {
                set_origin(&hub, &chat, DelegatedFrom { delivered: Some(turn.clone()), ..origin }, cx);
            }
            progress
        });
        let messages: Vec<&std::sync::Arc<ChatMessage>> = record.messages.iter().collect();
        let total = messages.len();
        let start = offset.unwrap_or(total.saturating_sub(limit)).min(total);
        let end = (start + limit).min(total);
        let status = match &progress {
            Some(Progress::Working) | Some(Progress::Loading) => "working".to_owned(),
            Some(Progress::NeedsUser(what)) => format!("waiting for {what}"),
            Some(Progress::Ended { status, .. }) => delegation::status_word(*status).to_owned(),
            _ => {
                if record.meta.status.busy() {
                    "working".into()
                } else {
                    "idle".into()
                }
            }
        };
        let mut text = format!(
            "chat: {chat}\nlink: brain-chat:{chat}\ntitle: {}\nmodel: {}\nstatus: {status}\nmessages: {total}",
            record.meta.title,
            describe_settings(&record.meta.settings)
        );
        if let Some(origin) = origin_line {
            text.push_str(&format!("\n{origin}"));
        }
        if let Some(note) = &record.meta.note {
            text.push_str(&format!("\nconversation note: {}", note.path));
        }
        text.push_str(&format!("\n\nmessages {}–{} of {total}:", if total == 0 { 0 } else { start + 1 }, end));
        let agent = record.provider().name();
        for (n, message) in messages[start..end].iter().enumerate() {
            let who = if message.role == Role::User { "You" } else { agent };
            let when = chrono::DateTime::from_timestamp_millis(message.created_at)
                .map(|t| t.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())
                .unwrap_or_default();
            let body = chat_model::context::plain_prompt(&message.text);
            text.push_str(&format!("\n\n[{}] {who} · {when}\n{}", start + n + 1, clip(&body, chars)));
        }
        if start > 0 {
            text.push_str(&format!("\n\n(Earlier messages: offset {}.)", start.saturating_sub(limit)));
        }
        if end < total {
            text.push_str(&format!("\n\n(More: offset {end}.)"));
        }
        ToolResult::ok(text)
    })
}

// ---- search_chats ----

fn search_chats(call: Call, cx: &mut App) -> Task<ToolResult> {
    let hub = match hub(&call, cx) {
        Ok(hub) => hub,
        Err(error) => return ready(Err(error)),
    };
    let query = match call.args.required("query") {
        Ok(q) => q,
        Err(e) => return ready(Err(e)),
    };
    let limit = match call.args.int("limit", 1) {
        Ok(l) => l.map_or(10, |l| (l as usize).min(20)),
        Err(e) => return ready(Err(e)),
    };
    let Some(index) = hub.read(cx).service.search().cloned() else { return ready(Err("Searching chats isn't available.".into())) };
    let summaries = hub.read(cx).service.summaries();
    let this = call.chat.clone();
    cx.background_spawn(async move {
        let Some(results) = index.search_blocking(&query, limit + 1, Duration::from_secs(5)) else {
            return ToolResult::failed("The search took too long; try again.");
        };
        let hits: Vec<_> = results.hits.into_iter().filter(|h| Some(&h.thread) != this.as_ref()).take(limit).collect();
        if hits.is_empty() {
            return ToolResult::ok(format!(
                "No chats match “{query}”.{}",
                if results.indexing { " (Still reading the chats: try again in a moment.)" } else { "" }
            ));
        }
        let mut text = format!("{} chats match “{query}” (title, then messages; newest first among equals):", hits.len());
        for hit in hits {
            let summary = summaries.iter().find(|s| s.id == hit.thread);
            let when = chrono::DateTime::from_timestamp_millis(hit.at)
                .map(|t| t.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string())
                .unwrap_or_default();
            let source = match hit.role {
                None => "title".to_owned(),
                Some(Role::User) => "your message".to_owned(),
                Some(_) => "a reply".to_owned(),
            };
            let status = summary.map(|s| if s.status.busy() { " · working" } else { "" }).unwrap_or("");
            text.push_str(&format!(
                "\n\n- “{}” (chat {}, brain-chat:{}) · {when}{status}\n  {source}: {}",
                hit.title, hit.thread, hit.thread, hit.snippet
            ));
        }
        text.push_str("\n\nread_chat reads one.");
        ToolResult::ok(text)
    })
}

// ---- wait_for_chat, stop_chat ----

fn wait_for_chat(call: Call, cx: &mut App) -> Task<ToolResult> {
    let hub = match hub(&call, cx) {
        Ok(hub) => hub,
        Err(error) => return ready(Err(error)),
    };
    let chat = match call.args.required("chat") {
        Ok(c) => c,
        Err(e) => return ready(Err(e)),
    };
    let timeout = match timeout_arg(&call.args, WAIT_DEFAULT_MS) {
        Ok(t) => t,
        Err(e) => return ready(Err(e)),
    };
    if let Err(error) = progress(&hub, &chat, cx) {
        return ready(Err(error));
    }
    wait_on(hub, call.chat.clone(), chat, timeout, cx)
}

fn stop_chat(call: Call, cx: &mut App) -> Task<ToolResult> {
    let hub = match hub(&call, cx) {
        Ok(hub) => hub,
        Err(error) => return ready(Err(error)),
    };
    let chat = match call.args.required("chat") {
        Ok(c) => c,
        Err(e) => return ready(Err(e)),
    };
    let Some(caller) = call.chat.clone() else {
        hub.update(cx, |hub, cx| hub.command(Command::Interrupt { thread: chat.clone() }, cx));
        return ready(Ok(format!("Stopped chat {chat}.")));
    };
    if owned(&hub, Some(&caller), &chat, cx).is_none() {
        return ready(Err("You can stop only chats this chat started. Ask the user to stop that one.".into()));
    }
    let was = progress(&hub, &chat, cx).ok();
    hub.update(cx, |hub, cx| hub.command(Command::StopTask { thread: caller, task: delegation::task_id(&chat) }, cx));
    ready(Ok(match was {
        Some(Progress::Ended { status, .. }) => {
            format!("Chat {chat} had already ended ({}); its result stays.", delegation::status_word(status))
        }
        _ => format!("Stopped chat {chat}. Its end won't wake this chat."),
    }))
}

// ---- schedules ----

fn schedule_line(s: &Schedule, now: Millis, titles: &dyn Fn(&str) -> String) -> String {
    let target = match &s.target {
        ScheduleTarget::NewChat => "a new chat each run".to_owned(),
        ScheduleTarget::Chat { id } => format!("the chat “{}” (chat {id})", titles(id)),
    };
    let mut line = format!(
        "- {} (schedule_id {}): {}, into {target}; {}{}",
        s.title,
        s.id,
        s.kind.describe(),
        describe_settings(&s.settings),
        if s.enabled { "" } else { "; paused" }
    );
    if let Some(next) = s.next_run_at.filter(|_| s.enabled) {
        line.push_str(&format!("; next {}", sched::when(next, now)));
    }
    if let Some(last) = s.last_run_at {
        line.push_str(&format!("; last {} ({})", sched::when(last, now), s.last_run_status.label()));
    }
    if let Some(chat) = &s.last_chat {
        line.push_str(&format!(", in chat {chat}"));
    }
    if let Some(error) = &s.last_run_error {
        line.push_str(&format!("; {error}"));
    }
    line
}

/// The schedule `id` if the caller may change it: its runs no broader than the caller's (T3's `loadScheduledTask`).
fn changeable(hub: &Entity<ChatHub>, id: &str, caller: RuntimeMode, cx: &mut App) -> Result<Schedule, String> {
    let schedule = hub
        .update(cx, |hub, _| hub.service.schedule(id))
        .ok_or_else(|| format!("There is no schedule {id}; manage_schedules with action list lists them."))?;
    let bound = schedule.bound_chat().and_then(|c| hub.read(cx).service.engine().thread(c)).map(|t| t.record.meta.settings.mode);
    if rank(schedule.mode()) > rank(caller) || bound.is_some_and(|m| rank(m) > rank(caller)) {
        return Err(format!(
            "“{}” runs with permissions broader than this chat's ({}); only the user can change it.",
            schedule.title,
            caller.label()
        ));
    }
    Ok(schedule)
}

fn kind_from(args: &Args) -> Result<Option<ScheduleKind>, String> {
    let every = args.int("every_minutes", 1)?;
    let at = args.text("at");
    match (every, at) {
        (Some(_), Some(_)) => Err("Give `every_minutes` or `at`, not both.".into()),
        (Some(m), None) => Ok(Some(ScheduleKind::Interval { every_ms: m * 60_000 })),
        (None, Some(at)) => {
            let (hour, minute) = sched::parse_time(&at).ok_or("`at` is a local time, HH:MM (\"09:30\").")?;
            let weekdays = match args.get("weekdays") {
                Some(Value::Array(days)) => days
                    .iter()
                    .map(|d| d.as_u64().filter(|d| *d < 7).map(|d| d as u32).ok_or("`weekdays` are 0 (Sunday) to 6 (Saturday).".to_owned()))
                    .collect::<Result<Vec<_>, _>>()?,
                _ => Vec::new(),
            };
            Ok(Some(ScheduleKind::FixedTime { hour, minute, weekdays }))
        }
        (None, None) => Ok(None),
    }
}

fn schedule_chat(call: Call, cx: &mut App) -> Task<ToolResult> {
    let hub = match hub(&call, cx) {
        Ok(hub) => hub,
        Err(error) => return ready(Err(error)),
    };
    let caller = caller_mode(&call, cx);
    let now = now_ms();
    let kind = match kind_from(&call.args) {
        Ok(k) => k,
        Err(e) => return ready(Err(e)),
    };
    let existing = match call.args.text("schedule_id") {
        Some(id) => match changeable(&hub, &id, caller, cx) {
            Ok(s) => Some(s),
            Err(e) => return ready(Err(e)),
        },
        None => None,
    };
    let in_this_chat = call.args.get("in_this_chat").and_then(Value::as_bool);
    let target = match (in_this_chat, &existing, &call.chat) {
        (Some(true), _, Some(chat)) | (None, None, Some(chat)) => ScheduleTarget::Chat { id: chat.clone() },
        (Some(true), _, None) => return ready(Err("`in_this_chat` needs a chat.".into())),
        (Some(false), _, _) | (None, None, None) => ScheduleTarget::NewChat,
        (None, Some(old), _) => old.target.clone(),
    };
    let settings_given = ["provider", "model", "effort", "permissions"].iter().any(|k| call.args.get(k).is_some());
    let settings = match (&existing, settings_given) {
        (Some(old), false) => old.settings.clone(),
        _ => match settings_from(&call.args, caller, &hub, cx) {
            Ok(s) => s,
            Err(e) => return ready(Err(e)),
        },
    };
    let schedule = match existing {
        Some(old) => Schedule {
            title: call.args.text("title").unwrap_or(old.title.clone()),
            prompt: call.args.text("prompt").unwrap_or(old.prompt.clone()),
            enabled: call.args.get("enabled").and_then(Value::as_bool).unwrap_or(old.enabled),
            kind: kind.unwrap_or(old.kind.clone()),
            target,
            settings,
            ..old
        },
        None => {
            let Some(prompt) = call.args.text("prompt") else { return ready(Err("Give `prompt`: what each run asks.".into())) };
            let Some(kind) = kind else {
                return ready(Err("Give `every_minutes` (an interval) or `at` (a local time, with `weekdays` if not daily).".into()));
            };
            Schedule {
                id: uuid::Uuid::new_v4().to_string(),
                title: call.args.text("title").unwrap_or_default(),
                prompt,
                enabled: call.args.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                kind,
                target,
                settings,
                created_by: CreatedBy { chat: call.chat.clone() },
                created_at: now,
                updated_at: now,
                next_run_at: None,
                last_run_at: None,
                last_run_status: RunStatus::Never,
                last_run_error: None,
                last_chat: None,
                run_count: 0,
            }
        }
    };
    let saved = hub.update(cx, |hub, cx| {
        let saved = hub.service.save_schedule(schedule, now);
        cx.emit(crate::chat::HubUpdate(std::rc::Rc::new(Default::default())));
        saved
    });
    ready(saved.map(|s| {
        let titles = |id: &str| title_of(&hub, id, cx);
        let next = s.next_run_at.map(|n| format!(" Next run: {}.", sched::when(n, now))).unwrap_or_else(|| " It is paused.".into());
        format!("Saved.\n{}\n{next} Runs fire only while Notolibra is open; a time-of-day run missed while it is closed is skipped, an interval one runs once on opening.", schedule_line(&s, now, &titles))
    }))
}

fn manage_schedules(call: Call, cx: &mut App) -> Task<ToolResult> {
    let hub = match hub(&call, cx) {
        Ok(hub) => hub,
        Err(error) => return ready(Err(error)),
    };
    let action = call.args.text("action").unwrap_or_else(|| "list".into());
    let now = now_ms();
    let caller = caller_mode(&call, cx);
    match action.as_str() {
        "list" => {
            let list = hub.update(cx, |hub, _| hub.service.schedules());
            if list.is_empty() {
                return ready(Ok("No schedules.".into()));
            }
            let titles = |id: &str| title_of(&hub, id, cx);
            let lines: Vec<String> = list.iter().map(|s| schedule_line(s, now, &titles)).collect();
            ready(Ok(lines.join("\n")))
        }
        "delete" | "run_now" | "pause" | "resume" => {
            let id = match call.args.required("schedule_id") {
                Ok(id) => id,
                Err(e) => return ready(Err(e)),
            };
            let schedule = match changeable(&hub, &id, caller, cx) {
                Ok(s) => s,
                Err(e) => return ready(Err(e)),
            };
            let result = hub.update(cx, |hub, cx| {
                let result = match action.as_str() {
                    "delete" => {
                        hub.service.delete_schedule(&id);
                        Ok(format!("Deleted “{}”.", schedule.title))
                    }
                    "pause" | "resume" => hub
                        .service
                        .save_schedule(Schedule { enabled: action == "resume", ..schedule.clone() }, now)
                        .map(|s| format!("{} “{}”.", if s.enabled { "Resumed" } else { "Paused" }, s.title)),
                    _ => match hub.service.run_schedule(&id, now, true) {
                        Ok((Some(chat), update)) => {
                            cx.emit(crate::chat::HubUpdate(std::rc::Rc::new(update)));
                            Ok(format!("Started “{}” in chat {chat} (brain-chat:{chat}). Started, not finished.", schedule.title))
                        }
                        Ok((None, _)) => Ok("It waits for a usage limit's reset.".into()),
                        Err(e) => Err(e),
                    },
                };
                cx.emit(crate::chat::HubUpdate(std::rc::Rc::new(Default::default())));
                result
            });
            ready(result)
        }
        other => ready(Err(format!("`action` is list, run_now, pause, resume or delete, not {other}."))),
    }
}

// ---- the catalogue ----

fn chat_arg() -> Value {
    string("The chat's id (from start_chat, search_chats or a brain-chat: link).")
}

fn settings_props() -> [(&'static str, Value); 4] {
    [
        (
            "provider",
            json!({ "type": "string", "enum": ["codex", "claude", "opencode", "antigravity"], "description": "Default: the user's new-chat model's. OpenCode's models are provider/model, e.g. openrouter/z-ai/glm-5.2; Antigravity's are agy's, e.g. gemini-4-neon." }),
        ),
        ("model", string("A model id; default the user's new-chat model.")),
        ("effort", string("Reasoning effort, e.g. low, medium, high.")),
        (
            "permissions",
            json!({ "type": "string", "enum": ["ask-first", "edit-vault", "auto", "full-access"], "description": "Not above this chat's. Default: the new-chat default, lowered to this chat's." }),
        ),
    ]
}

fn with(mut base: Value, extra: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    if let Some(map) = base.as_object_mut() {
        for (k, v) in extra {
            map.insert(k.into(), v);
        }
    }
    base
}

fn short(text: String) -> String {
    let line = text.lines().next().unwrap_or("").trim();
    let cut: String = line.chars().take(48).collect();
    if cut.chars().count() < line.chars().count() { format!("{cut}…") } else { cut }
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "start_chat",
            category: Category::Chats,
            effect: Effect::Changes,
            description: "Start a new chat in the user's chat list with `prompt` (its agent has no history of this chat). Background by default: returns at once and its end wakes you with its final reply. `background:false` waits for it (`timeout_ms`, default 10 min).",
            schema: || {
                (
                    with(
                        json!({ "prompt": string("The task, complete in itself."), "title": string("The chat's title."), "background": boolean("Default true."), "timeout_ms": integer("Waiting only.", 0) }),
                        settings_props(),
                    ),
                    &["prompt"],
                )
            },
            title: |args, running| {
                format!(
                    "{} a chat: {}",
                    if running { "Starting" } else { "Started" },
                    short(args.text("title").or(args.text("prompt")).unwrap_or_default())
                )
            },
            run: start_chat,
        },
        Tool {
            name: "send_to_chat",
            category: Category::Chats,
            effect: Effect::Changes,
            description: "Send a follow-up to a chat. Chats you started take it at once; any other chat only after the user allows it. `mode`: auto (start an idle chat, steer a running one), queue, steer.",
            schema: || {
                (
                    json!({ "chat": chat_arg(), "message": string("The message."), "mode": { "type": "string", "enum": ["auto", "queue", "steer"] } }),
                    &["chat", "message"],
                )
            },
            title: |args, running| {
                format!("{} a message to a chat: {}", if running { "Sending" } else { "Sent" }, short(args.show("message")))
            },
            run: send_to_chat,
        },
        Tool {
            name: "read_chat",
            category: Category::Chats,
            effect: Effect::Reads,
            description: "Read a chat: its status, model, origin and messages, the latest `limit` (default 20) unless `offset` is given. Reading a chat you started delivers its reply.",
            schema: || {
                (
                    json!({ "chat": chat_arg(), "offset": integer("First message, from 0.", 0), "limit": integer("At most 100.", 1), "max_chars": integer("Per message; default 4000.", 1) }),
                    &["chat"],
                )
            },
            title: |_, running| (if running { "Reading a chat" } else { "Read a chat" }).into(),
            run: read_chat,
        },
        Tool {
            name: "search_chats",
            category: Category::Chats,
            effect: Effect::Reads,
            description: "Search the user's chats by title, then message text (the chat list's search). Skips subagents' chats.",
            schema: || (json!({ "query": string("Words or a phrase."), "limit": integer("At most 20; default 10.", 1) }), &["query"]),
            title: |args, running| format!("{} chats for “{}”", if running { "Searching" } else { "Searched" }, args.show("query")),
            run: search_chats,
        },
        Tool {
            name: "wait_for_chat",
            category: Category::Chats,
            effect: Effect::Reads,
            description: "Wait for a chat's reply to end (or for it to need the user) and get its final reply. `timeout_ms` 0 gives its status now. On a timeout it keeps running.",
            schema: || (json!({ "chat": chat_arg(), "timeout_ms": integer("Default 10 min, at most 60.", 0) }), &["chat"]),
            title: |args, running| {
                if args.int("timeout_ms", 0).ok().flatten() == Some(0) {
                    "Checked a chat".into()
                } else if running {
                    "Waiting for a chat".into()
                } else {
                    "Waited for a chat".into()
                }
            },
            run: wait_for_chat,
        },
        Tool {
            name: "stop_chat",
            category: Category::Chats,
            effect: Effect::Changes,
            description: "Stop a chat you started. Its end then wakes nobody; a finished chat keeps its result.",
            schema: || (json!({ "chat": chat_arg() }), &["chat"]),
            title: |_, running| (if running { "Stopping a chat" } else { "Stopped a chat" }).into(),
            run: stop_chat,
        },
        Tool {
            name: "schedule_chat",
            category: Category::Chats,
            effect: Effect::Changes,
            description: "Create a schedule that sends `prompt` every `every_minutes` or at `at` (local HH:MM, `weekdays` 0=Sun…6, default daily), into this chat (default) or a new chat each run (`in_this_chat:false`). With `schedule_id`, change only the given fields. Runs only while the app is open.",
            schema: || {
                (
                    with(
                        json!({ "schedule_id": string("Changes this schedule."), "prompt": string("What each run asks."), "title": string("Its name."), "every_minutes": integer("At least 1.", 1), "at": string("HH:MM."), "weekdays": { "type": "array", "items": { "type": "integer", "minimum": 0, "maximum": 6 } }, "in_this_chat": boolean("Default true."), "enabled": boolean("False pauses it.") }),
                        settings_props(),
                    ),
                    &[],
                )
            },
            title: |args, running| {
                format!(
                    "{} a schedule: {}",
                    if running { "Saving" } else { "Saved" },
                    short(args.text("title").or(args.text("prompt")).unwrap_or_default())
                )
            },
            run: schedule_chat,
        },
        Tool {
            name: "manage_schedules",
            category: Category::Chats,
            effect: Effect::Changes,
            description: "The user's chat schedules: `action` list (default; ids, next and last runs), run_now, pause, resume or delete (with `schedule_id`).",
            schema: || {
                (
                    json!({ "action": { "type": "string", "enum": ["list", "run_now", "pause", "resume", "delete"] }, "schedule_id": string("For all but list.") }),
                    &[],
                )
            },
            title: |args, running| match args.text("action").as_deref() {
                Some("run_now") => (if running { "Running a schedule" } else { "Ran a schedule" }).into(),
                Some("delete") => (if running { "Deleting a schedule" } else { "Deleted a schedule" }).into(),
                Some("pause") | Some("resume") => (if running { "Changing a schedule" } else { "Changed a schedule" }).into(),
                _ => (if running { "Listing schedules" } else { "Listed schedules" }).into(),
            },
            run: manage_schedules,
        },
    ]
}

/// Tools Codex loads only when its tool search asks for them
/// (`deferLoading`): rarely used, so their schemas don't ride every turn.
pub const DEFERRED: [&str; 2] = ["schedule_chat", "manage_schedules"];

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn modes_rank_and_parse_as_t3s() {
        assert!(rank(RuntimeMode::FullAccess) > rank(RuntimeMode::Auto) && rank(RuntimeMode::Auto) > rank(RuntimeMode::AutoAcceptEdits));
        for mode in RuntimeMode::ALL {
            assert_eq!(parse_mode(mode_id(mode)), Some(mode));
        }
        assert_eq!(parse_mode("approval-required"), Some(RuntimeMode::ApprovalRequired));
        assert_eq!(parse_mode("root"), None);
    }

    /// D14's per-turn cost: what these tools add to every turn's tool text
    /// (Codex's `dynamicTools` without the deferred ones; Claude's
    /// `tools/list`; the instructions' paragraph). `--nocapture` prints it.
    #[test]
    fn the_chat_tools_cost_little_per_turn() {
        let spec = |t: &Tool| {
            serde_json::to_string(
                &json!({ "type": "function", "name": t.name, "description": t.description, "inputSchema": t.input_schema() }),
            )
            .unwrap()
            .len()
        };
        let all: usize = crate::agent_tools::catalogue().iter().map(spec).sum();
        let ours: Vec<(&str, usize)> =
            crate::agent_tools::catalogue().iter().filter(|t| t.category == Category::Chats).map(|t| (t.name, spec(t))).collect();
        let claude: usize = ours.iter().map(|(_, n)| n).sum();
        let codex: usize = ours.iter().filter(|(n, _)| !DEFERRED.contains(n)).map(|(_, n)| n).sum();
        let guide = Category::Chats.guide().len();
        for (name, bytes) in &ours {
            let description = crate::agent_tools::find(name).unwrap().description.len();
            println!("{name}: {bytes} bytes (description {description})");
        }
        println!("catalogue {all} bytes; chats {claude} (Claude), {codex} (Codex, {} deferred); guide {guide}", DEFERRED.len());
        assert!(claude + guide < 6_500, "{claude} + {guide}");
    }

    #[test]
    fn kinds_come_from_every_minutes_or_at() {
        let args = |v: Value| Args::from_value(&v);
        assert_eq!(kind_from(&args(json!({ "every_minutes": 30 }))).unwrap(), Some(ScheduleKind::Interval { every_ms: 1_800_000 }));
        assert_eq!(
            kind_from(&args(json!({ "at": "07:45", "weekdays": [1, 5] }))).unwrap(),
            Some(ScheduleKind::FixedTime { hour: 7, minute: 45, weekdays: vec![1, 5] })
        );
        assert!(kind_from(&args(json!({ "at": "7pm" }))).is_err());
        assert!(kind_from(&args(json!({ "at": "07:45", "every_minutes": 5 }))).is_err());
        assert_eq!(kind_from(&args(json!({}))).unwrap(), None);
    }
}
