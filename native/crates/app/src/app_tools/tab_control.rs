//! Who may act in a web tab or a terminal (docs/native-chat.md, Status,
//! "October 22, 2026: tab ownership" and "terminal tools"; after T3 Code's
//! `SessionControl`, reimplemented). The app's browser is the user's own,
//! signed in to their sites, and a terminal is their shell, so a chat
//! clicks, types, scrolls, navigates or runs commands only in tabs it
//! controls; reading works on every tab.
//!
//! - **Terminals** follow the same rules (`app_tools::terminal`): a
//!   terminal `open_terminal` opened is its chat's (the same [`OWNER_KEY`]
//!   in its state), every other is the user's, and `request_tab`,
//!   `hand_over_tab`, Take back and Take over work on them as on web tabs
//!   (`PaneWorkspace::acting_terminal`, [`terminal_refusal`]).
//!
//! - **Controllers:** a tab is the user's (every tab they opened), or a
//!   chat's (the tabs `browse` opened for it; kept in the pane's state under
//!   [`OWNER_KEY`], so it survives a restart). A user's tab may be granted to
//!   one chat at a time, in memory: the grant ends when the user takes the
//!   tab back, the tab closes or the app quits.
//! - **Asking:** `request_tab` puts a request on the chat (a card over its
//!   composer) and on the tab (a strip under its toolbar); Allow or Deny in
//!   either answers it. The call waits while the chat's turn runs (at most
//!   [`WAIT_LIMIT`]), and is withdrawn when the turn ends or the tab closes.
//! - **Handing over** (Macklin, October 22, 2026, after the human-browser
//!   skill's "Some steps are the person's"): `hand_over_tab` asks the user
//!   to do a step in a tab themselves (a CAPTCHA or bot check, a sign-in, a
//!   two-factor code, paying or agreeing to terms) with the same card and
//!   strip, Done and Skip; the tab comes on screen, keyboard focus stays
//!   where the user is, and nothing is granted.
//! - **One check:** `PaneWorkspace::acting_web_tab` resolves the tab an
//!   acting tool works in and refuses it with [`refusal`]. The developer
//!   screen's runner (no chat) may act anywhere.
//! - **Tabs a page opens** (a link to a new tab, a sign-in popup) are the
//!   chat's when they open from its own tab, or from a user's tab it was
//!   granted and acted in within [`CAUSED_WITHIN`] ([`note_acting`]); a tab
//!   the agent's click opened is part of its work (Macklin, October 22,
//!   2026, after the human-browser skill: "a page the site opens in a new
//!   tab becomes the current one"). Otherwise they are the user's.

use super::{Call, Category, Effect, Tool, ToolResult, string};
use crate::browser_pane::BrowserPane;
use futures::channel::oneshot;
use gpui_kit::*;
use serde_json::json;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The pane state key holding the chat that opened a web tab.
pub const OWNER_KEY: &str = "agentChat";
/// How long `request_tab` waits for an answer at most, even while the turn runs.
pub const WAIT_LIMIT: Duration = Duration::from_secs(600);
/// How often the waiting call looks for an answer, the turn and the tab.
const POLL: Duration = Duration::from_millis(120);
/// A tab opened from a granted tab this soon after its chat acted there is
/// taken to come from the chat's action.
pub const CAUSED_WITHIN: Duration = Duration::from_secs(15);

/// The chat that last acted in each web tab, and when.
static ACTED: std::sync::LazyLock<std::sync::Mutex<HashMap<EntityId, (String, Instant)>>> = std::sync::LazyLock::new(Default::default);

/// `chat` is acting in tab `pane` (an acting tool resolved it).
pub fn note_acting(pane: EntityId, chat: &str) {
    ACTED.lock().unwrap().insert(pane, (chat.to_owned(), Instant::now()));
}

/// The chat a tab opened from tab `pane` (controlled as `control`) belongs
/// to: its owner, or the chat granted it that acted there moments ago.
pub fn opened_from(pane: EntityId, control: &Control) -> Option<String> {
    if let Some(owner) = &control.owner {
        return Some(owner.clone());
    }
    let granted = control.granted.as_ref()?;
    let acted = ACTED.lock().unwrap();
    acted.get(&pane).filter(|(chat, at)| chat == granted && at.elapsed() <= CAUSED_WITHIN).map(|(chat, _)| chat.clone())
}

/// A web tab's controller.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Control {
    /// The chat that opened it with `browse`; `None`: the user's.
    pub owner: Option<String>,
    /// The chat the user let act in their tab.
    pub granted: Option<String>,
}

impl Control {
    /// Whether `chat` may click, type, scroll or navigate in the tab.
    pub fn lets(&self, chat: &str) -> bool {
        match &self.owner {
            Some(owner) => owner == chat,
            None => self.granted.as_deref() == Some(chat),
        }
    }

    /// The chat acting in it, if any: its owner, else the one granted it.
    pub fn agent(&self) -> Option<&str> {
        self.owner.as_deref().or(self.granted.as_deref())
    }

    /// list_tabs' words for it, as `chat` sees it (`None`: the developer
    /// screen); `title` names another chat.
    pub fn describe(&self, chat: Option<&str>, title: impl Fn(&str) -> String) -> String {
        match (&self.owner, &self.granted, chat) {
            (Some(owner), _, Some(chat)) if owner == chat => "this chat's tab (you may act in it)".into(),
            (Some(owner), _, _) => format!("chat “{}”'s tab", title(owner)),
            (None, Some(granted), Some(chat)) if granted == chat => "the user's, granted to this chat (you may act in it)".into(),
            (None, Some(granted), _) => format!("the user's, granted to chat “{}”", title(granted)),
            (None, None, Some(_)) => "the user's (request_tab before acting in it)".into(),
            (None, None, None) => "the user's".into(),
        }
    }
}

/// Why `chat` may not act in tab `id` (titled `title`), if it may not.
pub fn refusal(control: &Control, chat: &str, id: &str, title: &str, chat_title: impl Fn(&str) -> String) -> Option<String> {
    if control.lets(chat) {
        return None;
    }
    Some(match &control.owner {
        Some(owner) => format!("Tab [{id}] “{title}” belongs to another chat (“{}”); don't act in it. Read it if you need to, or open your own tab with browse.", chat_title(owner)),
        None => format!(
            "Tab [{id}] “{title}” is the user's. Reading tools work on it, but before clicking, typing, scrolling or navigating in it call request_tab (with `tab` and a one-line `reason`) and wait for the user's answer, or open your own tab with browse."
        ),
    })
}

/// Why `chat` may not run commands or send keys in terminal `id` (titled
/// `title`), if it may not.
pub fn terminal_refusal(control: &Control, chat: &str, id: &str, title: &str, chat_title: impl Fn(&str) -> String) -> Option<String> {
    if control.lets(chat) {
        return None;
    }
    Some(match &control.owner {
        Some(owner) => format!("Terminal [{id}] “{title}” belongs to another chat (“{}”); don't act in it. Read it if you need to, or open your own with open_terminal.", chat_title(owner)),
        None => format!(
            "Terminal [{id}] “{title}” is the user's. read_terminal works on it, but before running commands or sending keys in it call request_tab (with `tab` and a one-line `reason`) and wait for the user's answer, or open your own terminal with open_terminal."
        ),
    })
}

/// What a request asks of the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestKind {
    /// Let the chat act in the tab (Allow, Deny).
    Use,
    /// Do a step in the tab themselves (Done, Skip).
    HandOver,
}

/// A request waiting on the user.
pub struct TabRequest {
    pub id: u64,
    pub kind: RequestKind,
    pub chat: String,
    /// The chat's title, as the tab's strip names it.
    pub chat_title: String,
    /// The tab's view: a web page or a terminal.
    pub pane: AnyWeakEntity,
    /// Whether the tab is a terminal.
    pub terminal: bool,
    pub title: String,
    /// A web tab's site, a terminal's folder.
    pub site: String,
    pub reason: String,
    answer: Option<oneshot::Sender<Answer>>,
}

/// How a request ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Allowed,
    Denied,
    /// The chat asked again (for this tab or another).
    Replaced,
    /// The user stopped the chat's turn.
    Stopped,
}

/// A request as the cards show it.
#[derive(Clone, Debug)]
pub struct RequestView {
    pub id: u64,
    pub kind: RequestKind,
    pub terminal: bool,
    pub chat_title: String,
    pub title: String,
    pub site: String,
    pub reason: String,
}

impl TabRequest {
    fn view(&self) -> RequestView {
        RequestView { id: self.id, kind: self.kind, terminal: self.terminal, chat_title: self.chat_title.clone(), title: self.title.clone(), site: self.site.clone(), reason: self.reason.clone() }
    }
}

/// A controller changed in a way the pane's state keeps (its owner).
pub enum ControlEvent {
    Owner { pane: EntityId, owner: Option<String> },
}

/// Every web tab's controller and the requests waiting, app wide.
#[derive(Default)]
pub struct TabControl {
    tabs: HashMap<EntityId, Control>,
    requests: Vec<TabRequest>,
    next: u64,
}

impl EventEmitter<ControlEvent> for TabControl {}

struct ControlGlobal(Entity<TabControl>);

impl Global for ControlGlobal {}

impl TabControl {
    pub fn entity(cx: &mut App) -> Entity<TabControl> {
        if let Some(global) = cx.try_global::<ControlGlobal>() {
            return global.0.clone();
        }
        let control = cx.new(|_| TabControl::default());
        cx.set_global(ControlGlobal(control.clone()));
        control
    }

    pub fn get(cx: &App) -> Option<Entity<TabControl>> {
        cx.try_global::<ControlGlobal>().map(|g| g.0.clone())
    }

    /// The controller of the tab whose view is `pane`.
    pub fn of(pane: EntityId, cx: &App) -> Control {
        Self::get(cx).and_then(|c| c.read(cx).tabs.get(&pane).cloned()).unwrap_or_default()
    }

    /// The request waiting on tab `pane`, oldest first.
    pub fn request_on(pane: EntityId, cx: &App) -> Option<RequestView> {
        Self::get(cx).and_then(|c| c.read(cx).requests.iter().find(|r| r.pane.entity_id() == pane).map(TabRequest::view))
    }

    /// The requests `chat` has waiting.
    pub fn requests_of(chat: &str, cx: &App) -> Vec<RequestView> {
        Self::get(cx).map(|c| c.read(cx).requests.iter().filter(|r| r.chat == chat).map(TabRequest::view).collect()).unwrap_or_default()
    }

    /// A tab's view was made: its owner from the pane's state.
    pub fn restore(&mut self, pane: EntityId, owner: Option<String>) {
        if owner.is_some() {
            self.tabs.entry(pane).or_default().owner = owner;
        }
    }

    /// `browse` opened the tab for `chat`.
    pub fn set_owner(&mut self, pane: EntityId, owner: Option<String>, cx: &mut Context<Self>) {
        let control = self.tabs.entry(pane).or_default();
        if control.owner == owner {
            return;
        }
        control.owner = owner.clone();
        control.granted = None;
        cx.emit(ControlEvent::Owner { pane, owner });
        cx.notify();
    }

    fn ask(&mut self, mut request: TabRequest, cx: &mut Context<Self>) -> (u64, oneshot::Receiver<Answer>) {
        let (sender, receiver) = oneshot::channel();
        self.next += 1;
        request.id = self.next;
        request.answer = Some(sender);
        // A chat asks for one tab at a time: a newer request replaces its older one.
        self.end_requests(&request.chat.clone(), Answer::Replaced);
        self.requests.push(request);
        cx.notify();
        (self.next, receiver)
    }

    /// The user's answer to request `id` (Allow or Deny, in the chat's card
    /// or on the tab). Allow grants the tab to the chat, taking it from any
    /// chat it was granted to.
    pub fn answer(&mut self, id: u64, allow: bool, cx: &mut Context<Self>) {
        let Some(at) = self.requests.iter().position(|r| r.id == id) else { return };
        let mut request = self.requests.remove(at);
        if allow && request.kind == RequestKind::Use {
            self.tabs.entry(request.pane.entity_id()).or_default().granted = Some(request.chat.clone());
        }
        if let Some(answer) = request.answer.take() {
            let _ = answer.send(if allow { Answer::Allowed } else { Answer::Denied });
        }
        cx.notify();
    }

    fn end_requests(&mut self, chat: &str, how: Answer) -> bool {
        let before = self.requests.len();
        for request in self.requests.iter_mut().filter(|r| r.chat == chat) {
            if let Some(answer) = request.answer.take() {
                let _ = answer.send(how);
            }
        }
        self.requests.retain(|r| r.chat != chat);
        self.requests.len() != before
    }

    /// The user stopped `chat`'s turn: its requests end unanswered (a
    /// provider may not end a tool call it is waiting on until it answers).
    pub fn stop_chat(&mut self, chat: &str, cx: &mut Context<Self>) {
        if self.end_requests(chat, Answer::Stopped) {
            cx.notify();
        }
    }

    /// Withdraws request `id` unanswered (the turn ended, the tab closed).
    fn withdraw(&mut self, id: u64, cx: &mut Context<Self>) {
        let before = self.requests.len();
        self.requests.retain(|r| r.id != id);
        if self.requests.len() != before {
            cx.notify();
        }
    }

    /// The user takes their tab back from the chat it was granted to.
    pub fn take_back(&mut self, pane: EntityId, cx: &mut Context<Self>) {
        if let Some(control) = self.tabs.get_mut(&pane)
            && control.granted.take().is_some()
        {
            cx.notify();
        }
    }

    /// The user takes over a tab a chat opened: it becomes theirs.
    pub fn take_over(&mut self, pane: EntityId, cx: &mut Context<Self>) {
        self.set_owner(pane, None, cx);
    }
}

/// A tab's site, for the cards: its host, else its address.
pub fn site(url: &str) -> String {
    let host = browser_data::url::host(url);
    let host = host.trim_start_matches("www.");
    if host.is_empty() { url.to_owned() } else { host.to_owned() }
}

/// The name a chat goes by on the tab: its title, else "A chat".
pub fn chat_title(vault: Option<&std::path::Path>, chat: &str, cx: &App) -> String {
    vault.and_then(|vault| crate::chat::chat_title(vault, chat, cx)).unwrap_or_else(|| "A chat".into())
}

/// The tab a request is about: a web tab, or a terminal when `tab` names one.
struct Target {
    id: String,
    pane: AnyWeakEntity,
    terminal: bool,
    title: String,
    site: String,
    /// The tab in the answers: tab [id] “title” (address), or terminal [id] “title” (in folder).
    named: String,
}

fn target(call: &Call, cx: &App) -> Result<Target, String> {
    let (workspace, _) = crate::chat::notify::workspace_for(call.chat.as_deref(), cx).ok_or("No window is open.")?;
    let workspace = workspace.read(cx);
    let tab = call.args.text("tab");
    if let Some(name) = tab.as_deref().filter(|tab| workspace.is_terminal_tab(tab))
        && let Ok(terminal) = workspace.terminal_tab(Some(name), cx)
    {
        let cwd = terminal.pane.read(cx).terminal().and_then(|t| t.cwd());
        let folder = cwd.as_deref().map(super::terminal::folder_name).unwrap_or_else(|| "terminal".into());
        // The cards name its folder by its last part.
        let site = cwd.as_deref().and_then(|cwd| cwd.file_name()).map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| folder.clone());
        let named = format!("terminal [{}] “{}” (in {folder})", terminal.id, terminal.title);
        return Ok(Target { id: terminal.id, pane: terminal.pane.downgrade().into(), terminal: true, title: terminal.title, site, named });
    }
    let tab = workspace.web_tab(tab.as_deref(), cx)?;
    let (title, url) = {
        let pane = tab.pane.read(cx);
        (pane.title.to_string(), pane.page.lock().unwrap().url.clone())
    };
    let title = if title.is_empty() { "(untitled)".to_owned() } else { title };
    let named = format!("tab [{}] “{title}” ({url})", tab.id);
    Ok(Target { id: tab.id, pane: tab.pane.downgrade().into(), terminal: false, title, site: site(&url), named })
}

fn request_tab(call: Call, cx: &mut App) -> Task<ToolResult> {
    let Some(reason) = call.args.text("reason").map(|r| r.trim().to_owned()).filter(|r| !r.is_empty()) else {
        return super::ready(Err("Give `reason`: one short line the user sees beside Allow and Deny (what you'll do in the tab).".into()));
    };
    let tab = match target(&call, cx) {
        Ok(tab) => tab,
        Err(error) => return super::ready(Err(error)),
    };
    let named = tab.named.clone();
    let Some(chat) = call.chat.clone() else {
        return super::ready(Ok(format!("Granted: the developer screen may act in any tab, {named} included.")));
    };
    let (works, own) = if tab.terminal { ("run_in_terminal, send_terminal_keys and close_terminal work in it", "open_terminal opens a terminal of your own") } else { ("click_on_page, type_on_page, scroll_page and navigate_tab work in it", "browse opens a tab of your own") };
    let control = TabControl::of(tab.pane.entity_id(), cx);
    if control.lets(&chat) {
        let whose = if control.owner.is_some() { "is this chat's own tab" } else { "is granted to this chat already" };
        return super::ready(Ok(format!("Granted: {named} {whose}; {works}.")));
    }
    if let Some(owner) = &control.owner {
        let other = chat_title(Some(&call.vault), owner, cx);
        return super::ready(Err(format!("{named} belongs to another chat (“{other}”); don't act in it. {}.", capitalized(own))));
    }
    let control_entity = TabControl::entity(cx);
    let request = TabRequest {
        id: 0,
        kind: RequestKind::Use,
        chat: chat.clone(),
        chat_title: chat_title(Some(&call.vault), &chat, cx),
        pane: tab.pane.clone(),
        terminal: tab.terminal,
        title: tab.title.clone(),
        site: tab.site.clone(),
        reason,
        answer: None,
    };
    let (id, mut answer) = control_entity.update(cx, |control, cx| control.ask(request, cx));
    let pane = tab.pane;
    let vault = call.vault.clone();
    let instead = if tab.terminal { "read it with read_terminal, open your own with open_terminal" } else { "read it, open your own tab with browse" };
    cx.spawn(async move |cx: &mut AsyncApp| {
        let started = Instant::now();
        loop {
            match answer.try_recv() {
                Ok(Some(Answer::Allowed)) => return ToolResult::ok(format!("Granted: the user let this chat act in {named}; {works}. Do only what you said; they can take the tab back at any time.")),
                Ok(Some(Answer::Denied)) => return ToolResult::ok(format!("Denied: the user declined to let this chat act in {named}. Don't act in it; {instead}, or ask the user in your reply.")),
                Ok(Some(Answer::Replaced)) | Err(_) => return ToolResult::failed(format!("The request for {named} was replaced by a newer one from this chat.")),
                Ok(Some(Answer::Stopped)) => return ToolResult::failed("The user stopped this turn before answering; don't act in the tab.".to_owned()),
                Ok(None) => {}
            }
            let (open, busy) = cx.update(|cx| (pane.upgrade().is_some(), crate::chat::chat_busy(&vault, &chat, cx)));
            let ended = if !open {
                Some(format!("{named} was closed before the user answered."))
            } else if busy == Some(false) {
                Some("The turn ended before the user answered.".into())
            } else if started.elapsed() > WAIT_LIMIT {
                Some(format!("The user didn't answer within {} minutes; ask them in your reply instead.", WAIT_LIMIT.as_secs() / 60))
            } else {
                None
            };
            if let Some(ended) = ended {
                cx.update(|cx| control_entity.update(cx, |control, cx| control.withdraw(id, cx)));
                return ToolResult::failed(ended);
            }
            cx.background_executor().timer(POLL).await;
        }
    })
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

fn hand_over_tab(call: Call, cx: &mut App) -> Task<ToolResult> {
    let Some(task) = call.args.text("task").map(|r| r.trim().to_owned()).filter(|r| !r.is_empty()) else {
        return super::ready(Err("Give `task`: one short line telling the user what to do in the tab (\"Sign in to example.com\").".into()));
    };
    let tab = match target(&call, cx) {
        Ok(tab) => tab,
        Err(error) => return super::ready(Err(error)),
    };
    let named = tab.named.clone();
    let Some(chat) = call.chat.clone() else {
        return super::ready(Err(format!("The developer screen has no user to hand {named} to.")));
    };
    // The tab comes on screen for the user; the keyboard stays where they are.
    if let Some((workspace, window)) = crate::chat::notify::workspace_for(call.chat.as_deref(), cx) {
        let _ = window.update(cx, |_, window, cx| workspace.update(cx, |workspace, cx| workspace.show_tab_quietly(&tab.id, window, cx)));
    }
    let control_entity = TabControl::entity(cx);
    let request = TabRequest {
        id: 0,
        kind: RequestKind::HandOver,
        chat: chat.clone(),
        chat_title: chat_title(Some(&call.vault), &chat, cx),
        pane: tab.pane.clone(),
        terminal: tab.terminal,
        title: tab.title.clone(),
        site: tab.site.clone(),
        reason: task.clone(),
        answer: None,
    };
    let (id, mut answer) = control_entity.update(cx, |control, cx| control.ask(request, cx));
    let pane = tab.pane;
    let terminal = tab.terminal;
    let vault = call.vault.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let started = Instant::now();
        loop {
            match answer.try_recv() {
                Ok(Some(Answer::Allowed)) => {
                    if terminal {
                        return ToolResult::ok(format!("Done: the user says they finished “{task}” in {named}. Read it again with read_terminal before going on."));
                    }
                    let now = cx.update(|cx| pane.upgrade().and_then(|pane| pane.downcast::<BrowserPane>().ok()).map(|pane| {
                        let pane = pane.read(cx);
                        let state = pane.page.lock().unwrap();
                        format!("“{}” ({})", state.title, state.url)
                    }));
                    let now = now.map(|now| format!(" The tab now shows {now}.")).unwrap_or_default();
                    return ToolResult::ok(format!("Done: the user says they finished “{task}” in {named}.{now} Read the page again before going on."));
                }
                Ok(Some(Answer::Denied)) => return ToolResult::ok(format!("Skipped: the user didn't do “{task}” in {named}. Don't try to do it yourself; carry on without it or tell them what's blocked.")),
                Ok(Some(Answer::Replaced)) | Err(_) => return ToolResult::failed(format!("The hand-over of {named} was replaced by a newer request from this chat.")),
                Ok(Some(Answer::Stopped)) => return ToolResult::failed("The user stopped this turn before finishing.".to_owned()),
                Ok(None) => {}
            }
            let (open, busy) = cx.update(|cx| (pane.upgrade().is_some(), crate::chat::chat_busy(&vault, &chat, cx)));
            let ended = if !open {
                Some(format!("{named} was closed before the user finished."))
            } else if busy == Some(false) {
                Some("The turn ended before the user finished.".into())
            } else if started.elapsed() > WAIT_LIMIT {
                Some(format!("The user didn't finish within {} minutes; ask them in your reply instead.", WAIT_LIMIT.as_secs() / 60))
            } else {
                None
            };
            if let Some(ended) = ended {
                cx.update(|cx| control_entity.update(cx, |control, cx| control.withdraw(id, cx)));
                return ToolResult::failed(ended);
            }
            cx.background_executor().timer(POLL).await;
        }
    })
}

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "hand_over_tab",
        category: Category::Web,
        effect: Effect::Shows,
        description: "Hand a web tab or a terminal to the user for a step that is theirs to do: a CAPTCHA or bot check that didn't clear, signing in, a two-factor code, a password or passphrase prompt in a terminal (sudo, ssh, gh auth), or anything that pays, sends money or agrees to terms. `task` (one short line) is shown with Done and Skip, in the chat and on the tab, which comes on screen; the call waits while your turn runs and returns Done (read the page or terminal again, it has changed) or Skipped. Never try to solve these steps yourself or ask for passwords or codes in the chat.",
        schema: || {
            (
                json!({
                    "tab": string("The web tab or terminal: its id from list_tabs, or the address a web tab shows. Default: the focused web tab, else the one viewed last."),
                    "task": string("One short line: what the user should do in the tab (\"Sign in to example.com\", \"Complete the site's check\")."),
                }),
                &["task"],
            )
        },
        title: |_, now| (if now { "Waiting for you in a tab" } else { "Handed a tab to you" }).to_owned(),
        run: hand_over_tab,
    }, Tool {
        name: "request_tab",
        category: Category::Web,
        effect: Effect::Shows,
        description: "Ask the user to let this chat act in one of their web tabs or terminals: click_on_page, type_on_page, scroll_page and navigate_tab work only in web tabs this chat opened with browse or was granted, and run_in_terminal, send_terminal_keys and close_terminal only in terminals it opened with open_terminal or was granted. Reading tools work on every tab without asking. `reason` (one short line, what you'll do) is shown to the user with Allow and Deny, in the chat and on the tab; the call waits for their answer while your turn runs and returns Granted or Denied. A grant lasts until the user takes the tab back. Never ask for another chat's tab, and ask for a terminal only when the user wants you to use it.",
        schema: || {
            (
                json!({
                    "tab": string("The web tab or terminal: its id from list_tabs, or the address a web tab shows. Default: the focused web tab, else the one viewed last."),
                    "reason": string("One short line the user sees: what you will do in the tab (\"Fill in the shipping form\")."),
                }),
                &["reason"],
            )
        },
        title: |_, now| (if now { "Asking to use a tab" } else { "Asked to use a tab" }).to_owned(),
        run: request_tab,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn name(chat: &str) -> String {
        format!("Chat {chat}")
    }

    #[test]
    fn chats_act_only_in_their_tabs() {
        let user = Control::default();
        let own = Control { owner: Some("a".into()), granted: None };
        let granted = Control { owner: None, granted: Some("a".into()) };
        assert!(!user.lets("a") && own.lets("a") && !own.lets("b") && granted.lets("a") && !granted.lets("b"));
        let refused = refusal(&user, "a", "t1", "Mail", name).unwrap();
        assert!(refused.contains("request_tab") && refused.contains("browse"), "{refused}");
        let other = refusal(&own, "b", "t1", "Mail", name).unwrap();
        assert!(other.contains("another chat") && other.contains("Chat a") && !other.contains("request_tab"), "{other}");
        assert!(refusal(&own, "a", "t1", "Mail", name).is_none() && refusal(&granted, "a", "t1", "Mail", name).is_none());
    }

    #[test]
    fn list_tabs_names_the_controller() {
        let own = Control { owner: Some("a".into()), granted: None };
        let granted = Control { owner: None, granted: Some("a".into()) };
        assert_eq!(own.describe(Some("a"), name), "this chat's tab (you may act in it)");
        assert_eq!(own.describe(Some("b"), name), "chat “Chat a”'s tab");
        assert!(granted.describe(Some("a"), name).contains("granted to this chat"));
        assert!(granted.describe(Some("b"), name).contains("granted to chat “Chat a”"));
        assert!(Control::default().describe(Some("a"), name).contains("request_tab"));
        assert_eq!(Control::default().describe(None, name), "the user's");
    }
}
