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

#[allow(unused_imports)]
use crate::agent_tools::{Call, Category, Effect, Tool, ToolResult, string};
use futures::channel::oneshot;
use gpui_kit::*;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The pane state key holding the chat that opened a web tab.
pub const OWNER_KEY: &str = "agentChat";
/// How long `request_tab` waits for an answer at most, even while the turn runs.
pub const WAIT_LIMIT: Duration = Duration::from_secs(600);
/// How often the waiting call looks for an answer, the turn and the tab.
pub const POLL: Duration = Duration::from_millis(120);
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
        Some(owner) => format!(
            "Tab [{id}] “{title}” belongs to another chat (“{}”); don't act in it. Read it if you need to, or open your own tab with browse.",
            chat_title(owner)
        ),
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
        Some(owner) => format!(
            "Terminal [{id}] “{title}” belongs to another chat (“{}”); don't act in it. Read it if you need to, or open your own with open_terminal.",
            chat_title(owner)
        ),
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
    pub answer: Option<oneshot::Sender<Answer>>,
}

/// How a request ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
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
        RequestView {
            id: self.id,
            kind: self.kind,
            terminal: self.terminal,
            chat_title: self.chat_title.clone(),
            title: self.title.clone(),
            site: self.site.clone(),
            reason: self.reason.clone(),
        }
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

    pub fn ask(&mut self, mut request: TabRequest, cx: &mut Context<Self>) -> (u64, oneshot::Receiver<Answer>) {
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
    pub fn withdraw(&mut self, id: u64, cx: &mut Context<Self>) {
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
