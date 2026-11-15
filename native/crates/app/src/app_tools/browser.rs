//! The app's browser for the agents (D14), where the user is signed in:
//! reading a web tab beyond `read_tab` (its links, text matches, controls,
//! a picture; the downloads), showing pages (`browse`, `navigate_tab`,
//! `scroll_page`, `wait_for_page`) and acting on them (`click_on_page`,
//! `type_on_page`, `press_key`, `answer_dialog`, `save_web_page`,
//! `add_bookmark`). History and bookmarks are `web`'s.
//!
//! - **Which tab:** each tool takes `tab` (an id from list_tabs, or the
//!   address it shows), else the focused web tab, else the one viewed last
//!   (`PaneWorkspace::web_tab`). Tools that act in the page (clicks,
//!   typing, scrolling, navigating) work only in tabs the chat controls
//!   (`acting_tab`, `tab_control`).
//! - **In the page:** scripts run in each frame's isolated app world
//!   (`BrowserPane::evaluate_in_frame`): the page's DOM (open shadow roots
//!   too), none of its scripts or globals. Reading tools ask the main frame
//!   and every child frame, cross-origin ones included (`frames`). They
//!   return compact JSON; the text is made here.
//! - **Refs:** `page_elements` numbers elements in each frame's isolated
//!   world's own maps (the page's DOM isn't marked): `14` in the main
//!   frame, `f7:14` in frame 7. A ref lasts while its document does, so a
//!   navigation or reload ends them.
//! - **Clicks** are real presses at the element's centre when the tab is on
//!   screen and nothing covers the element (pages see a trusted click),
//!   else `element.click()`; in a frame, the press goes where the frame
//!   shows it. Typing sets the field's value and sends the input and change
//!   events frameworks listen for, or (`real_keys`) types the characters;
//!   keys (`press_key`, `submit`'s Enter) are real key events (`keys`).
//! - **Dialogs** pause their page: answers mention them, acting tools
//!   refuse, `answer_dialog` answers (`dialogs`).
//! - **Waiting:** a tool that may navigate waits for the load (up to
//!   `LOAD_TIMEOUT`), polling the page's state off the UI thread; `wait`
//!   waits for text, an element or an address (`wait_for`).
//! - **Pictures** for replies: `save` keeps one in the chat's image folder
//!   (`picture`).

use super::{Args, Call, Category, Effect, Tool, ToolResult, boolean, clip, integer, string};
use crate::browser_engine::{MouseInput, MouseKind};
use crate::browser_pane::BrowserPane;
use crate::workspace::WebTab;
use gpui_kit::*;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

mod challenge;
mod dialogs;
mod download;
mod frames;
pub(super) mod human;
mod keys;
pub use crate::chat::pictures as picture;
pub mod site;
mod wait;

pub use dialogs::guarded;
use frames::{FrameAnswer, Ref, evaluate_everywhere, frame_label};

/// How long a page has to answer a script.
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a page has to load.
const LOAD_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a click or key may take to start a navigation.
const NAVIGATION_GRACE: Duration = Duration::from_millis(1500);
/// Pictures are at most this wide.
const PICTURE_WIDTH: u32 = 1600;
/// The longest answer of a list tool.
const LIST_LIMIT: usize = 30_000;

// ---- the tab and its page ----

fn web_tab(call: &Call, cx: &mut App) -> Result<WebTab, String> {
    let (workspace, window) = crate::workspace::for_chat(call.chat.as_deref(), cx).ok_or("No window is open.")?;
    let tab = wake(call, &workspace, window, cx);
    workspace.read(cx).web_tab(tab.as_deref(), cx)
}

/// Readies the tab a call is for while out of sight
/// (`PaneWorkspace::wake_web_tab`: minimized and unloaded tabs work as
/// shown ones do), and names it: `tab`, else `default_tool_tab` (the
/// chat's own), else none (`web_tab`'s default).
fn wake(call: &Call, workspace: &Entity<crate::workspace::PaneWorkspace>, window: AnyWindowHandle, cx: &mut App) -> Option<String> {
    let chat = call.chat.clone();
    let ws = workspace.clone();
    let named = call.args.text("tab");
    let wake_one = |tab: Option<String>, cx: &mut App| {
        let (ws, chat) = (ws.clone(), chat.clone());
        let _ = window.update(cx, |_, window, cx| ws.update(cx, |ws, cx| ws.wake_web_tab(tab.as_deref(), chat.as_deref(), window, cx)));
    };
    wake_one(named.clone(), cx);
    if named.is_some() {
        return named;
    }
    let default = workspace.read(cx).default_tool_tab(call.chat.as_deref(), cx);
    if default.is_some() {
        wake_one(default.clone(), cx);
    }
    default
}

/// The web tab a tool that acts in the page (clicks, typing, scrolling, a
/// navigation) works in: one the calling chat controls (`tab_control`).
fn acting_tab(call: &Call, cx: &mut App) -> Result<WebTab, String> {
    let (workspace, window) = crate::workspace::for_chat(call.chat.as_deref(), cx).ok_or("No window is open.")?;
    let tab = wake(call, &workspace, window, cx);
    workspace.read(cx).acting_web_tab(tab.as_deref(), call.chat.as_deref(), cx)
}

/// What the tab shows now.
#[derive(Clone, Debug, Default)]
struct Shown {
    url: String,
    title: String,
    loading: bool,
    has_page: bool,
}

fn shown(pane: &Entity<BrowserPane>, cx: &App) -> Shown {
    let state = pane.read(cx).page_state();
    let state = state.lock().unwrap();
    Shown { url: state.url.clone(), title: state.title.clone(), loading: state.loading, has_page: state.page.is_some() }
}

/// “Title” (address), tab [id].
fn heading(id: &str, shown: &Shown) -> String {
    let title = if shown.title.is_empty() { "(untitled)" } else { &shown.title };
    format!("“{title}” ({}), tab [{id}]", shown.url)
}

/// Runs `script` in the tab's page; its JSON answer.
fn evaluate_json(pane: &Entity<BrowserPane>, script: String, cx: &App) -> Task<Result<Value, String>> {
    evaluate_json_in(pane, None, script, cx)
}

/// Runs `script` in a frame of the tab's page (`None`: the main frame);
/// its JSON answer. A page a dialog pauses runs nothing: that is the
/// answer then, at once or when the script times out.
fn evaluate_json_in(pane: &Entity<BrowserPane>, frame: Option<&str>, script: String, cx: &App) -> Task<Result<Value, String>> {
    if let Some(dialog) = pane.read(cx).pending_dialog() {
        return Task::ready(Err(dialogs::paused(&dialog)));
    }
    let timeout = if frame.is_some() { frames::FRAME_TIMEOUT } else { SCRIPT_TIMEOUT };
    let answer = pane.read(cx).evaluate_in_frame(frame, &script, timeout, cx);
    let pane = pane.downgrade();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let json = match answer.await {
            Ok(json) => json,
            Err(error) => {
                let dialog = pane.read_with(cx, |pane, _| pane.pending_dialog()).ok().flatten();
                return Err(match dialog {
                    Some(dialog) => dialogs::paused(&dialog),
                    None => format!("The page couldn't be read: {error}"),
                });
            }
        };
        serde_json::from_str(&json).map_err(|e| format!("The page's answer couldn't be read ({e})."))
    })
}

/// Runs `script` in the page's main frame and its child frames, then
/// `answer` on their answers off the UI thread. The main frame must answer.
fn ask_everywhere(
    tab: &WebTab,
    script: String,
    cx: &App,
    answer: impl FnOnce(Vec<FrameAnswer>) -> Result<String, String> + Send + 'static,
) -> Task<ToolResult> {
    let asked = evaluate_everywhere(&tab.pane, script, cx);
    cx.background_spawn(async move { answer(asked.await).map_or_else(ToolResult::failed, ToolResult::ok) })
}

/// The main frame's answer among the frames'.
fn main_answer(answers: &[FrameAnswer]) -> Result<&Value, String> {
    match answers.first() {
        Some(FrameAnswer { frame: None, answer }) => answer.as_ref().map_err(Clone::clone),
        _ => Err("The page couldn't be read.".into()),
    }
}

/// The title and address a script's answer carries.
fn answered(answer: &Value) -> Shown {
    Shown {
        url: answer["url"].as_str().unwrap_or_default().into(),
        title: answer["title"].as_str().unwrap_or_default().into(),
        ..Default::default()
    }
}

/// How a navigation ended.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Settled {
    Loaded,
    StillLoading,
    /// Nothing started within the grace period.
    Unchanged,
}

/// Waits for the tab's page to load. `before` is the address shown before
/// the action: a navigation shows as loading or a new address within
/// `grace`, else nothing happened. `None`: a new tab, whose page is made
/// with its first frame.
async fn settle(pane: &Entity<BrowserPane>, before: Option<&str>, grace: Duration, cx: &mut AsyncApp) -> Settled {
    let started = Instant::now();
    let mut moved = false;
    loop {
        let now = cx.update(|cx| shown(pane, cx));
        if !moved {
            moved = match before {
                Some(before) => now.loading || now.url != before,
                None => now.has_page && (now.loading || !now.url.is_empty()),
            };
        }
        if moved && now.has_page && !now.loading && !now.url.is_empty() {
            // Scripts that run after the load event fill many pages in.
            cx.background_executor().timer(Duration::from_millis(300)).await;
            return Settled::Loaded;
        }
        if !moved && before.is_some() && started.elapsed() >= grace {
            return Settled::Unchanged;
        }
        if started.elapsed() >= LOAD_TIMEOUT {
            return Settled::StillLoading;
        }
        cx.background_executor().timer(Duration::from_millis(20)).await;
    }
}

fn settled_note(settled: Settled) -> &'static str {
    match settled {
        Settled::StillLoading => " (still loading after 20 s)",
        _ => "",
    }
}

/// The script run in the page: the shared helpers, the arguments and the
/// tool's own body (which returns its answer).
fn page_script(body: &str, args: &Value) -> String {
    format!("(() => {{\nconst ARGS = {args};\n{HELPERS}\n{body}\n}})()")
}

/// In every script: element refs (kept in the isolated world, per
/// document), every open shadow root, an element's kind, label and
/// whether it is rendered or in view.
const HELPERS: &str = r#"
const R = self.__notolibraRefs || (self.__notolibraRefs = { next: 1, ids: new WeakMap(), els: new Map() });
const refOf = (el) => { let r = R.ids.get(el); if (!r) { r = R.next++; R.ids.set(el, r); R.els.set(r, new WeakRef(el)); } return r; };
const byRef = (r) => { const w = R.els.get(Number(r)); const el = w && w.deref(); return el && el.isConnected ? el : null; };
const roots = () => { const out = [document]; for (let i = 0; i < out.length; i++) for (const el of out[i].querySelectorAll('*')) if (el.shadowRoot) out.push(el.shadowRoot); return out; };
const all = (selector) => roots().flatMap((root) => Array.from(root.querySelectorAll(selector)));
const clean = (text, n) => { const s = String(text || '').replace(/\s+/g, ' ').trim(); return s.length > n ? s.slice(0, n - 1) + '…' : s; };
const rendered = (el) => { const r = el.getBoundingClientRect(); if (r.width < 1 || r.height < 1) return false; const s = getComputedStyle(el); return s.visibility !== 'hidden' && s.display !== 'none'; };
const inView = (el) => { const r = el.getBoundingClientRect(); return r.bottom > 0 && r.right > 0 && r.top < innerHeight && r.left < innerWidth; };
const kind = (el) => {
  const tag = el.tagName.toLowerCase(), role = el.getAttribute('role'), type = (el.getAttribute('type') || '').toLowerCase();
  if (tag === 'a') return 'link';
  if (tag === 'button' || tag === 'summary') return 'button';
  if (tag === 'input') { if (['submit', 'button', 'reset', 'image'].includes(type)) return 'button'; if (type === 'checkbox' || type === 'radio') return type; return 'textbox'; }
  if (tag === 'select' || tag === 'textarea') return tag;
  if (role) return role;
  if (el.isContentEditable) return 'editable';
  return tag;
};
const label = (el) => {
  const aria = el.getAttribute('aria-label'); if (aria && aria.trim()) return clean(aria, 100);
  const by = el.getAttribute('aria-labelledby');
  if (by) { const t = by.split(/\s+/).map((id) => { const x = document.getElementById(id); return x ? x.innerText || x.textContent : ''; }).join(' '); if (t.trim()) return clean(t, 100); }
  if (el.labels && el.labels.length) { const t = Array.from(el.labels).map((l) => l.innerText).join(' '); if (t.trim()) return clean(t, 100); }
  const tag = el.tagName;
  if (tag === 'INPUT' && ['submit', 'button', 'reset'].includes(el.type)) return clean(el.value, 100);
  if (tag === 'INPUT' && el.type === 'image') return clean(el.alt, 100);
  if (tag !== 'INPUT' && tag !== 'TEXTAREA' && tag !== 'SELECT') {
    const t = clean(el.innerText, 100); if (t) return t;
    const img = el.querySelector('img[alt]'); if (img && img.alt.trim()) return clean(img.alt, 100);
  }
  return clean(el.getAttribute('title') || el.getAttribute('name') || '', 100);
};
const page = () => ({ title: document.title, url: location.href });
"#;

// ---- reads ----

#[derive(Debug, Default, Deserialize)]
struct Link {
    #[serde(default)]
    text: String,
    href: String,
}

/// The links whose text or address holds every word of `query`, at most
/// `limit`; and how many matched.
fn filter_links(links: Vec<Link>, query: &str, limit: usize) -> (Vec<Link>, usize) {
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_owned).collect();
    let matching: Vec<Link> = links
        .into_iter()
        .filter(|l| {
            let hay = format!("{} {}", l.text, l.href).to_lowercase();
            words.iter().all(|w| hay.contains(w))
        })
        .collect();
    let total = matching.len();
    (matching.into_iter().take(limit).collect(), total)
}

const LINKS: &str = r#"
const seen = new Map();
for (const a of all('a[href], area[href]')) {
  const href = a.href;
  if (!href || href.startsWith('javascript:')) continue;
  const text = clean(a.innerText || a.getAttribute('aria-label') || a.getAttribute('title') || (a.querySelector('img[alt]') || {}).alt || '', 120);
  const known = seen.get(href);
  if (known === undefined) seen.set(href, text); else if (!known && text) seen.set(href, text);
  if (seen.size >= 5000) break;
}
return { ...page(), links: Array.from(seen, ([href, text]) => ({ href, text })) };
"#;

fn page_links(call: Call, cx: &mut App) -> Task<ToolResult> {
    let tab = match web_tab(&call, cx) {
        Ok(tab) => tab,
        Err(error) => return super::ready(Err(error)),
    };
    let limit = match call.args.int("limit", 1) {
        Ok(limit) => limit.unwrap_or(100).min(1000) as usize,
        Err(error) => return super::ready(Err(error)),
    };
    let id = tab.id.clone();
    ask_everywhere(&tab, page_script(LINKS, &json!({})), cx, move |answers| {
        let shown = answered(main_answer(&answers)?);
        // Each address once, the main frame's first.
        let mut links: Vec<Link> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for answer in answers.iter().filter_map(|a| a.answer.as_ref().ok()) {
            let found: Vec<Link> = serde_json::from_value(answer["links"].clone()).map_err(|e| e.to_string())?;
            links.extend(found.into_iter().filter(|l| seen.insert(l.href.clone())));
        }
        let query = call.args.text("query").unwrap_or_default();
        let (links, total) = filter_links(links, &query, limit);
        if total == 0 {
            return Ok(format!(
                "No links{} on {}.",
                if query.is_empty() { String::new() } else { format!(" match “{query}”") },
                heading(&id, &shown)
            ));
        }
        let mut out = vec![format!(
            "{total} link{}{} on {}{}:",
            if total == 1 { "" } else { "s" },
            if query.is_empty() { String::new() } else { format!(" matching “{query}”") },
            heading(&id, &shown),
            if total > links.len() { format!(" (first {})", links.len()) } else { String::new() }
        )];
        for link in links {
            out.push(format!("- {} — {}", if link.text.is_empty() { "(no text)" } else { &link.text }, link.href));
        }
        Ok(clip(&out.join("\n"), LIST_LIMIT, "pass a `query` or a smaller `limit`"))
    })
}

/// Where `query` occurs in `text`, ignoring case: each match's character
/// offset and the words around it (`context` characters each side, with
/// the match in **bold** and whitespace runs as one space).
fn find_matches(text: &str, query: &str, context: usize, limit: usize) -> (Vec<(usize, String)>, usize) {
    let fold = |c: char| c.to_lowercase().next().unwrap_or(c);
    let chars: Vec<char> = text.chars().collect();
    let folded: Vec<char> = chars.iter().map(|c| fold(*c)).collect();
    let needle: Vec<char> = query.trim().chars().map(fold).collect();
    if needle.is_empty() {
        return (Vec::new(), 0);
    }
    let squash = |chars: &[char]| chars.iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    let (mut found, mut total, mut at) = (Vec::new(), 0, 0);
    while at + needle.len() <= folded.len() {
        if folded[at..at + needle.len()] == needle[..] {
            total += 1;
            if found.len() < limit {
                let (from, to) = (at.saturating_sub(context), (at + needle.len() + context).min(chars.len()));
                let before = squash(&chars[from..at]);
                let after = squash(&chars[at + needle.len()..to]);
                let space = |c: Option<&char>| if c.is_some_and(|c| c.is_whitespace()) { " " } else { "" };
                found.push((
                    at,
                    format!(
                        "{}{before}{}**{}**{}{after}{}",
                        if from > 0 { "…" } else { "" },
                        if before.is_empty() { "" } else { space(chars.get(at.wrapping_sub(1))) },
                        squash(&chars[at..at + needle.len()]),
                        if after.is_empty() { "" } else { space(chars.get(at + needle.len())) },
                        if to < chars.len() { "…" } else { "" }
                    ),
                ));
            }
            at += needle.len();
        } else {
            at += 1;
        }
    }
    (found, total)
}

const TEXT: &str = r#"
const text = document.body ? document.body.innerText : '';
return { ...page(), text: text.length > 3000000 ? text.slice(0, 3000000) : text };
"#;

fn find_in_page(call: Call, cx: &mut App) -> Task<ToolResult> {
    let tab = match web_tab(&call, cx) {
        Ok(tab) => tab,
        Err(error) => return super::ready(Err(error)),
    };
    let Some(query) = call.args.text("query") else { return super::ready(Err("Give `query`: the text to find.".into())) };
    let (limit, context) = match (call.args.int("limit", 1), call.args.int("context", 0)) {
        (Ok(limit), Ok(context)) => (limit.unwrap_or(20).min(100) as usize, context.unwrap_or(120).min(1000) as usize),
        (Err(error), _) | (_, Err(error)) => return super::ready(Err(error)),
    };
    let id = tab.id.clone();
    ask_everywhere(&tab, page_script(TEXT, &json!({})), cx, move |answers| {
        let shown = answered(main_answer(&answers)?);
        // The main frame's matches, then each frame's, saying where.
        let (mut found, mut total) = (Vec::new(), 0);
        for answer in &answers {
            let Ok(value) = &answer.answer else { continue };
            let (matches, count) =
                find_matches(value["text"].as_str().unwrap_or_default(), &query, context, limit.saturating_sub(found.len()));
            let place = answer.frame.as_ref().map(|f| format!(" (in {})", frame_label(f))).unwrap_or_default();
            found.extend(matches.into_iter().map(|(at, snippet)| (at, format!("{snippet}{place}"))));
            total += count;
        }
        if total == 0 {
            return Ok(format!(
                "“{query}” isn't in the text of {}. (Text in images and canvases isn't seen; read_tab reads the page.)",
                heading(&id, &shown)
            ));
        }
        let mut out = vec![format!(
            "{total} match{} for “{query}” on {}{}:",
            if total == 1 { "" } else { "es" },
            heading(&id, &shown),
            if total > found.len() { format!(" (first {})", found.len()) } else { String::new() }
        )];
        for (n, (_, snippet)) in found.into_iter().enumerate() {
            out.push(format!("{}. {snippet}", n + 1));
        }
        Ok(clip(&out.join("\n"), LIST_LIMIT, "pass a smaller `limit` or `context`"))
    })
}

/// An interactive element as `page_elements` finds it.
#[derive(Debug, Default, Deserialize)]
struct Element {
    #[serde(rename = "ref")]
    id: u64,
    kind: String,
    #[serde(default)]
    label: String,
    /// Out of view (scrolled away).
    #[serde(default)]
    off: bool,
    #[serde(default)]
    disabled: bool,
    href: Option<String>,
    #[serde(rename = "type")]
    input_type: Option<String>,
    checked: Option<bool>,
    expanded: Option<bool>,
    value: Option<String>,
    placeholder: Option<String>,
    #[serde(default)]
    options: Vec<String>,
    /// The child frame it is in (`None`: the main frame).
    #[serde(skip)]
    frame: Option<String>,
}

impl Element {
    fn in_frame(self, frame: Option<String>) -> Element {
        Element { frame, ..self }
    }

    fn reference(&self) -> Ref {
        Ref { frame: self.frame.clone(), n: self.id as i64 }
    }

    fn line(&self) -> String {
        let mut line = format!("[{}] {}", self.reference(), self.kind);
        if let Some(kind) = self.input_type.as_deref().filter(|t| *t != "text") {
            line.push_str(&format!(" ({kind})"));
        }
        if !self.label.is_empty() {
            line.push_str(&format!(" “{}”", self.label));
        }
        if let Some(href) = &self.href {
            line.push_str(&format!(" → {href}"));
        }
        if let Some(value) = self.value.as_deref().filter(|v| !v.is_empty()) {
            line.push_str(&format!(" = “{value}”"));
        }
        if let Some(placeholder) = &self.placeholder {
            line.push_str(&format!(", placeholder “{placeholder}”"));
        }
        if let Some(checked) = self.checked {
            line.push_str(if checked { ", checked" } else { ", not checked" });
        }
        if let Some(expanded) = self.expanded {
            line.push_str(if expanded { ", expanded" } else { ", collapsed" });
        }
        if self.disabled {
            line.push_str(", disabled");
        }
        if self.off {
            line.push_str(", out of view");
        }
        if !self.options.is_empty() {
            line.push_str(&format!(", options: {}", self.options.join(" | ")));
        }
        line
    }

    fn matches(&self, words: &[String]) -> bool {
        let hay = format!(
            "{} {} {} {} {} {}",
            self.kind,
            self.label,
            self.href.as_deref().unwrap_or(""),
            self.placeholder.as_deref().unwrap_or(""),
            self.value.as_deref().unwrap_or(""),
            self.options.join(" ")
        )
        .to_lowercase();
        words.iter().all(|w| hay.contains(w))
    }
}

const ELEMENTS: &str = r#"
const selector = 'a[href], button, input:not([type=hidden]), select, textarea, summary, [role=button], [role=link], [role=checkbox], [role=radio], [role=switch], [role=tab], [role=menuitem], [role=option], [role=textbox], [role=searchbox], [role=combobox], [contenteditable]:not([contenteditable=false])';
const found = [];
for (const el of all(selector)) {
  if (el.isContentEditable && el.parentElement && el.parentElement.isContentEditable) continue;
  if (!rendered(el)) continue;
  const k = kind(el), d = { ref: refOf(el), kind: k, label: label(el) };
  if (!inView(el)) d.off = true;
  if (el.disabled || el.getAttribute('aria-disabled') === 'true') d.disabled = true;
  if (k === 'link' && el.href) d.href = el.href;
  if (el.tagName === 'INPUT' && k === 'textbox') d.type = el.type;
  if (k === 'checkbox' || k === 'radio') d.checked = el.checked;
  else if (el.hasAttribute('aria-checked')) d.checked = el.getAttribute('aria-checked') === 'true';
  if (el.hasAttribute('aria-expanded')) d.expanded = el.getAttribute('aria-expanded') === 'true';
  if (k === 'textbox' || k === 'textarea') { d.value = el.type === 'password' ? (el.value ? '••••' : '') : clean(el.value, 80); if (el.placeholder) d.placeholder = clean(el.placeholder, 60); }
  if (k === 'editable') d.value = clean(el.innerText, 80);
  if (k === 'select') { const o = el.selectedOptions[0]; d.value = o ? clean(o.text, 60) : ''; d.options = Array.from(el.options).slice(0, 25).map((o) => clean(o.text, 40)); }
  found.push(d);
  if (found.length >= 3000) break;
}
return { ...page(), elements: found };
"#;

fn page_elements(call: Call, cx: &mut App) -> Task<ToolResult> {
    let tab = match web_tab(&call, cx) {
        Ok(tab) => tab,
        Err(error) => return super::ready(Err(error)),
    };
    let limit = match call.args.int("limit", 1) {
        Ok(limit) => limit.unwrap_or(150).min(1000) as usize,
        Err(error) => return super::ready(Err(error)),
    };
    let id = tab.id.clone();
    ask_everywhere(&tab, page_script(ELEMENTS, &json!({})), cx, move |answers| {
        let shown = answered(main_answer(&answers)?);
        let query = call.args.text("query").unwrap_or_default();
        let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_owned).collect();
        // The main frame's, then each child frame's (refs `f<frame>:<n>`).
        let mut matching: Vec<(Option<String>, Element)> = Vec::new();
        for answer in &answers {
            let Ok(value) = &answer.answer else { continue };
            let elements: Vec<Element> = serde_json::from_value(value["elements"].clone()).map_err(|e| e.to_string())?;
            let place = answer.frame.as_ref().map(frame_label);
            matching
                .extend(elements.into_iter().map(|e| e.in_frame(answer.id())).filter(|e| e.matches(&words)).map(|e| (place.clone(), e)));
        }
        if matching.is_empty() {
            return Ok(format!(
                "No interactive elements{} on {}.",
                if query.is_empty() { String::new() } else { format!(" match “{query}”") },
                heading(&id, &shown)
            ));
        }
        let mut out = vec![format!(
            "{} interactive element{}{} on {}, in page order{} — [ref] kind “label”:",
            matching.len(),
            if matching.len() == 1 { "" } else { "s" },
            if query.is_empty() { String::new() } else { format!(" matching “{query}”") },
            heading(&id, &shown),
            if matching.len() > limit { format!(" (first {limit}; pass a `query` to narrow)") } else { String::new() }
        )];
        let mut place = None;
        for (frame, element) in matching.iter().take(limit) {
            if frame.is_some() && *frame != place {
                out.push(format!("In {}:", frame.as_deref().unwrap_or_default()));
                place = frame.clone();
            }
            out.push(element.line());
        }
        out.push("click_on_page, type_on_page, press_key and scroll_page take these refs (out-of-view ones too); they end when the page navigates or reloads.".into());
        Ok(clip(&out.join("\n"), LIST_LIMIT, "pass a `query` or a smaller `limit`"))
    })
}

/// A frame (BGRA, full resolution) as a PNG at most `PICTURE_WIDTH` wide:
/// (PNG, width, height).
fn picture(mut bgra: Vec<u8>, width: usize, height: usize) -> Result<(Vec<u8>, u32, u32), String> {
    for pixel in bgra.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let image = image::RgbaImage::from_raw(width as u32, height as u32, bgra).ok_or("The page's picture couldn't be made.")?;
    let image = if image.width() > PICTURE_WIDTH {
        let height = ((image.height() as u64 * PICTURE_WIDTH as u64) / image.width() as u64).max(1) as u32;
        image::imageops::resize(&image, PICTURE_WIDTH, height, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    let rgb = image::DynamicImage::ImageRgba8(image).to_rgb8();
    let (width, height) = rgb.dimensions();
    let mut png = std::io::Cursor::new(Vec::new());
    rgb.write_to(&mut png, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok((png.into_inner(), width, height))
}

fn view_web_page(call: Call, cx: &mut App) -> Task<ToolResult> {
    let tab = match web_tab(&call, cx) {
        Ok(tab) => tab,
        Err(error) => return super::ready(Err(error)),
    };
    let now = shown(&tab.pane, cx);
    let (frame, on_screen) = {
        let pane = tab.pane.read(cx);
        (pane.frame_pixels(), tab.visible && pane.page_shown())
    };
    let Some((bgra, width, height, scale)) = frame else {
        return super::ready(Err(format!(
            "{} hasn't been drawn yet (a tab not shown since the app started has no picture until its page paints). Wait a moment and try again, or ask the user to select its tab.",
            heading(&tab.id, &now)
        )));
    };
    let folder = match picture::folder(&call, cx) {
        Ok(folder) => folder,
        Err(error) => return super::ready(Err(error)),
    };
    cx.background_spawn(async move {
        match picture(bgra, width, height) {
            Ok((png, w, h)) => {
                let points = (width as f32 / scale).round();
                let note =
                    if on_screen { String::new() } else { " The tab isn't on screen, so this picture may be older than the page.".into() };
                let mut caption = format!(
                    "{}: the part of the page in view ({points} points wide), drawn {w} × {h} px.{note} scroll_page moves the view.",
                    heading(&tab.id, &now)
                );
                if let Some(folder) = folder {
                    match picture::save(&folder, &png, if now.title.is_empty() { &now.url } else { &now.title }) {
                        Ok(saved) => caption = format!("{caption}\n{saved}"),
                        Err(error) => return ToolResult::failed(error),
                    }
                }
                use base64::Engine as _;
                ToolResult::ok(caption).with_image("image/png", base64::engine::general_purpose::STANDARD.encode(png))
            }
            Err(error) => ToolResult::failed(error),
        }
    })
}

fn size(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{:.0} KB", b as f64 / 1024.),
        b => format!("{b} bytes"),
    }
}

fn download_line(entry: &crate::browser_engine::DownloadEntry) -> String {
    use crate::browser_engine::DownloadState;
    let state = match entry.state {
        DownloadState::Complete => format!("done, {}", size(entry.received)),
        DownloadState::InProgress => match entry.total.filter(|t| *t > 0) {
            Some(total) => format!("downloading, {}% ({} of {})", entry.received * 100 / total, size(entry.received), size(total)),
            None => format!("downloading, {} so far", size(entry.received)),
        },
        DownloadState::Cancelled => "cancelled".into(),
        DownloadState::Interrupted => "failed".into(),
    };
    let saved = if entry.path.as_os_str().is_empty() { String::new() } else { format!(", at {}", entry.path.display()) };
    format!("- {} — {state}{saved} (from {})", entry.file_name, entry.url)
}

fn web_downloads(call: Call, _: &mut App) -> Task<ToolResult> {
    let limit = match call.args.int("limit", 1) {
        Ok(limit) => limit.unwrap_or(30) as usize,
        Err(error) => return super::ready(Err(error)),
    };
    let downloads = crate::browser_engine::downloads();
    if downloads.is_empty() {
        return super::ready(Ok("Nothing has been downloaded in the app's browser since it started.".into()));
    }
    let mut out =
        vec![format!("{} download{} since the app started, newest first:", downloads.len(), if downloads.len() == 1 { "" } else { "s" })];
    out.extend(downloads.iter().rev().take(limit).map(download_line));
    super::ready(Ok(out.join("\n")))
}

// ---- shows ----

/// Whether the address bar would take `text` as an address rather than
/// search words (as `browser_pane::normalize_url` decides).
fn is_address(text: &str) -> bool {
    let text = text.trim();
    text.contains("://") || text.starts_with("about:") || text.starts_with("data:") || (text.contains('.') && !text.contains(' '))
}

/// An address as the work log names it: its host and path, cut short.
fn short_url(text: &str) -> String {
    let text = text.trim();
    if !is_address(text) {
        return format!("“{text}”");
    }
    let bare = text.split("://").nth(1).unwrap_or(text).trim_start_matches("www.").trim_end_matches('/');
    if bare.chars().count() > 48 { format!("{}…", bare.chars().take(47).collect::<String>()) } else { bare.to_owned() }
}

/// Opens `url` in a new web tab of the chat's, behind the user's tabs
/// (`open_web_for_chat`); the tab, once its view exists.
async fn open_tab(call: &Call, url: &str, cx: &mut AsyncApp) -> Result<WebTab, String> {
    let Some((workspace, window)) = cx.update(|cx| crate::workspace::for_chat(call.chat.as_deref(), cx)) else {
        return Err("No window is open.".into());
    };
    let chat = call.chat.clone();
    let id = window
        .update(cx, |_, window, cx| workspace.update(cx, |ws, cx| ws.open_web_for_chat(url, chat.as_deref(), window, cx)))
        .ok()
        .flatten()
        .ok_or("The page couldn't be opened.")?;
    let started = Instant::now();
    loop {
        if let Ok(tab) = cx.update(|cx| workspace.read(cx).web_tab(Some(&id), cx)) {
            return Ok(tab);
        }
        if started.elapsed() > Duration::from_secs(5) {
            return Err("The new tab didn't appear; is the window hidden?".into());
        }
        cx.background_executor().timer(Duration::from_millis(20)).await;
    }
}

/// [`open_tab`] at a person's pace: after the chat's last load on the
/// site (`human::before_load`).
async fn open_tab_paced(call: &Call, url: &str, cx: &mut AsyncApp) -> Result<WebTab, String> {
    human::before_load(call.chat.as_deref(), url, cx).await;
    open_tab(call, url, cx).await
}

fn browse(call: Call, cx: &mut App) -> Task<ToolResult> {
    let Some(text) = call.args.text("url") else { return super::ready(Err("Give `url`: a web address, or words to search for.".into())) };
    let url = crate::browser_pane::normalize_url(&text);
    let existing = match call.args.text("tab") {
        Some(_) => match acting_tab(&call, cx) {
            Ok(tab) => Some(tab),
            Err(error) => return super::ready(Err(error)),
        },
        None => None,
    };
    cx.spawn(async move |cx: &mut AsyncApp| {
        let (tab, settled) = match existing {
            Some(tab) => {
                let before = cx.update(|cx| shown(&tab.pane, cx));
                if !before.has_page {
                    return ToolResult::failed(format!("Tab [{}] has no page yet; browse without `tab` opens a new one.", tab.id));
                }
                human::before_load(call.chat.as_deref(), &url, cx).await;
                cx.update(|cx| tab.pane.update(cx, |pane, _| pane.navigate_as(&url, browser_data::Transition::Link)));
                let settled = settle(&tab.pane, Some(&before.url), Duration::from_secs(5), cx).await;
                (tab, settled)
            }
            None => match open_tab_paced(&call, &url, cx).await {
                Ok(tab) => {
                    let settled = settle(&tab.pane, None, LOAD_TIMEOUT, cx).await;
                    (tab, settled)
                }
                Err(error) => return ToolResult::failed(error),
            },
        };
        let now = cx.update(|cx| shown(&tab.pane, cx));
        if settled == Settled::Unchanged {
            return ToolResult::failed(format!(
                "{url} didn't start loading in tab [{}]; it still shows {}.",
                tab.id,
                heading(&tab.id, &now)
            ));
        }
        let waited = wait::after(&call, &tab, cx).await;
        let now = if waited.is_empty() { now } else { cx.update(|cx| shown(&tab.pane, cx)) };
        let read = cx.update(|cx| crate::save_page::read_page(tab.pane.read(cx), cx));
        let opened = format!("Opened {}{}{waited}", heading(&tab.id, &now), settled_note(settled));
        match read.await {
            Ok(page) => ToolResult::ok(super::workspace::paged(
                format!("{opened}. As Markdown {}", super::UNTRUSTED_PAGE),
                &page.markdown,
                0,
                &format!("read_tab with tab {} and offset", tab.id),
            )),
            Err(error) => ToolResult::ok(format!("{opened}, but it couldn't be read as text ({error}). view_web_page shows it.")),
        }
    })
}

fn navigate_tab(call: Call, cx: &mut App) -> Task<ToolResult> {
    let tab = match acting_tab(&call, cx) {
        Ok(tab) => tab,
        Err(error) => return super::ready(Err(error)),
    };
    let url = call.args.text("url").map(|u| crate::browser_pane::normalize_url(&u));
    let action = call.args.text("action").unwrap_or_else(|| if url.is_some() { "go".into() } else { String::new() });
    let before = shown(&tab.pane, cx);
    let Some(page) = tab.pane.read(cx).page() else { return super::ready(Err(format!("Tab [{}] has no page yet.", tab.id))) };
    let (can_back, can_forward) = {
        let state = tab.pane.read(cx).page_state();
        let state = state.lock().unwrap();
        (state.can_go_back, state.can_go_forward)
    };
    let (done, grace) = match action.as_str() {
        "back" if !can_back => return super::ready(Err(format!("{} has nothing to go back to.", heading(&tab.id, &before)))),
        "forward" if !can_forward => return super::ready(Err(format!("{} has nothing to go forward to.", heading(&tab.id, &before)))),
        "back" => ("Went back", NAVIGATION_GRACE * 2),
        "forward" => ("Went forward", NAVIGATION_GRACE * 2),
        "reload" => ("Reloaded", NAVIGATION_GRACE),
        "go" if url.is_some() => ("Went", Duration::from_secs(5)),
        "go" => return super::ready(Err("Give `url` to go to.".into())),
        _ => return super::ready(Err("`action` is back, forward, reload or go (with `url`).".into())),
    };
    let reload = action == "reload";
    cx.spawn(async move |cx: &mut AsyncApp| {
        // A person's pace between loads on one site (`human`).
        human::before_load(call.chat.as_deref(), url.as_deref().unwrap_or(&before.url), cx).await;
        match (action.as_str(), &url) {
            ("back", _) => page.go_back(),
            ("forward", _) => page.go_forward(),
            ("reload", _) => page.reload(),
            (_, Some(url)) => cx.update(|cx| tab.pane.update(cx, |pane, _| pane.navigate_as(url, browser_data::Transition::Link))),
            _ => {}
        }
        let settled = settle(&tab.pane, Some(&before.url), grace, cx).await;
        let now = cx.update(|cx| shown(&tab.pane, cx));
        match settled {
            // A quick reload may load before the first look.
            Settled::Unchanged if !reload => ToolResult::failed(format!("Nothing happened: {} is unchanged.", heading(&tab.id, &now))),
            _ => {
                let waited = wait::after(&call, &tab, cx).await;
                ToolResult::ok(format!(
                    "{done}{} — now {}{}.{waited}",
                    if action == "go" { format!(" to {}", url.unwrap_or_default()) } else { String::new() },
                    heading(&tab.id, &now),
                    settled_note(settled)
                ))
            }
        }
    })
}

const SCROLL: &str = r#"
let scroller = document.scrollingElement || document.documentElement, what = '';
if (scroller.scrollHeight <= innerHeight + 1) {
  // Pages that scroll an inner box: the tallest one that scrolls.
  let best = null;
  for (const el of document.querySelectorAll('*')) {
    if (el.scrollHeight > el.clientHeight + 50 && el.clientHeight > 100 && /(auto|scroll)/.test(getComputedStyle(el).overflowY) && (!best || el.clientHeight > best.clientHeight)) best = el;
  }
  if (best) scroller = best;
}
const box = scroller === document.scrollingElement || scroller === document.documentElement ? null : scroller;
if (ARGS.ref) {
  const el = byRef(ARGS.ref);
  if (!el) return { missing: true };
  el.scrollIntoView({ block: 'center', inline: 'nearest', behavior: 'instant' });
  what = kind(el) + (label(el) ? ' “' + label(el) + '”' : '');
} else if (ARGS.text) {
  const needle = ARGS.text.toLowerCase();
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  let node = null;
  while ((node = walker.nextNode())) { if (node.data.toLowerCase().includes(needle) && node.parentElement && rendered(node.parentElement)) { node.parentElement.scrollIntoView({ block: 'center', behavior: 'instant' }); what = '“' + ARGS.text + '”'; break; } }
  if (!node) return { notFound: true };
} else {
  const step = (box ? box.clientHeight : innerHeight) * 0.9 * (ARGS.pages || 1);
  const target = box || window;
  if (ARGS.to === 'top') target.scrollTo({ top: 0, behavior: 'instant' });
  else if (ARGS.to === 'bottom') target.scrollTo({ top: scroller.scrollHeight, behavior: 'instant' });
  else if (ARGS.to === 'up') target.scrollBy({ top: -step, behavior: 'instant' });
  else target.scrollBy({ top: step, behavior: 'instant' });
}
const top = box ? box.scrollTop : scrollY, view = box ? box.clientHeight : innerHeight;
return { ...page(), what, top: Math.round(top), view: Math.round(view), height: Math.round(scroller.scrollHeight) };
"#;

/// Where the view is now, in words.
fn position(top: f64, view: f64, height: f64) -> String {
    if height <= view + 1. {
        return "the whole page is in view".into();
    }
    let bottom = (top + view).min(height);
    let percent = ((bottom / height) * 100.).round();
    let place = if top <= 1. {
        "at the top, "
    } else if bottom >= height - 1. {
        "at the bottom, "
    } else {
        ""
    };
    format!("{place}showing {:.0}–{:.0} of {:.0} px ({percent}% down)", top, bottom, height)
}

fn scroll_page(call: Call, cx: &mut App) -> Task<ToolResult> {
    let tab = match acting_tab(&call, cx) {
        Ok(tab) => tab,
        Err(error) => return super::ready(Err(error)),
    };
    let to = call.args.text("to").unwrap_or_else(|| "down".into());
    if !["top", "bottom", "up", "down"].contains(&to.as_str()) {
        return super::ready(Err("`to` is top, bottom, up or down.".into()));
    }
    let (reference, pages) = match (frames::ref_of(&call), call.args.int("pages", 1)) {
        (Ok(reference), Ok(pages)) => (reference, pages.unwrap_or(1)),
        (Err(error), _) | (_, Err(error)) => return super::ready(Err(error)),
    };
    let args = json!({ "to": to, "pages": pages, "ref": reference.as_ref().map(|r| r.n), "text": call.args.text("text") });
    let script = page_script(SCROLL, &args);
    let main = shown(&tab.pane, cx);
    // Text is looked for in every frame (the first that has it scrolls to
    // it); a ref scrolls in its own frame.
    let answer: Task<Result<Value, String>> = if reference.is_none() && call.args.text("text").is_some() {
        let asked = evaluate_everywhere(&tab.pane, script, cx);
        cx.background_spawn(async move {
            let answers = asked.await;
            main_answer(&answers)?;
            Ok(answers
                .iter()
                .filter_map(|a| a.answer.as_ref().ok())
                .find(|a| a["notFound"] != true)
                .or_else(|| main_answer(&answers).ok())
                .cloned()
                .unwrap_or_default())
        })
    } else {
        evaluate_json_in(&tab.pane, reference.as_ref().and_then(|r| r.frame.as_deref()), script, cx)
    };
    // A person looks at where the page went before saying.
    let looking = cx.background_executor().timer(human::between(human::timing().after));
    cx.background_spawn(async move {
        let answer = match answer.await {
            Ok(answer) => answer,
            Err(error) => return ToolResult::failed(error),
        };
        looking.await;
        // A frame's answer names the frame's document: the tab's is the main one's.
        let shown = Shown { title: main.title, url: main.url, ..Default::default() };
        if answer["missing"] == true {
            return ToolResult::failed(missing(reference.as_ref().map(|r| r.to_string()).unwrap_or_default(), &tab.id, &shown));
        }
        if answer["notFound"] == true {
            return ToolResult::failed(format!("“{}” isn't in the text of {}.", call.args.show("text"), heading(&tab.id, &shown)));
        }
        let what = answer["what"]
            .as_str()
            .filter(|w| !w.is_empty())
            .map(|w| format!(" to {w}"))
            .unwrap_or_else(|| format!(" {}", if to == "top" || to == "bottom" { format!("to the {to}") } else { to.clone() }));
        let at =
            position(answer["top"].as_f64().unwrap_or(0.), answer["view"].as_f64().unwrap_or(0.), answer["height"].as_f64().unwrap_or(0.));
        let hidden =
            if tab.visible { "" } else { " The tab isn't on screen (it is behind the user's tabs); the user sees it when they select it." };
        ToolResult::ok(format!("Scrolled {}{what}: {at}.{hidden}", heading(&tab.id, &shown)))
    })
}

// ---- changes ----

/// Where to press `ARGS.ref`'s element (in view first): a point a little
/// off its centre, well inside it (a person doesn't hit the exact centre),
/// where the element itself is hit; its centre when no such point is. Also
/// what kind of field it is, for typing.
const LOCATE: &str = r#"
const el = byRef(ARGS.ref);
if (!el) return { missing: true };
el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
const r = el.getBoundingClientRect();
const root = el.getRootNode();
const hits = (px, py) => { const h = (root.elementFromPoint ? root : document).elementFromPoint(px, py); return !!h && (h === el || el.contains(h)); };
let x = r.left + r.width / 2, y = r.top + r.height / 2;
for (let i = 0; i < 6; i++) {
  const jx = x + (Math.random() * 2 - 1) * Math.min(r.width * 0.2, 14), jy = y + (Math.random() * 2 - 1) * Math.min(r.height * 0.2, 6);
  if (hits(jx, jy)) { x = jx; y = jy; break; }
}
const fx = x, fy = y;
let reachable = hits(x, y), framed = true;
const tag = el.tagName;
const field = tag === 'SELECT' ? 'select' : tag === 'TEXTAREA' || el.isContentEditable ? 'multiline' : tag === 'INPUT' && !['checkbox', 'radio', 'file', 'submit', 'button', 'image', 'reset', 'range', 'color'].includes(el.type) ? 'line' : 'other';
// In a frame: out through each parent to the top page's coordinates, while
// the parents are same-origin (a cross-origin parent hides its <iframe>).
try {
  for (let w = window; w !== w.parent; w = w.parent) {
    const box = w.frameElement;
    if (!box) { framed = false; break; }
    const b = box.getBoundingClientRect(), s = getComputedStyle(box);
    x += b.left + box.clientLeft + parseFloat(s.paddingLeft); y += b.top + box.clientTop + parseFloat(s.paddingTop);
    if (box.ownerDocument.elementFromPoint(x, y) !== box) reachable = false;
  }
} catch (e) { framed = false; }
return { x, y, fx, fy, framed, reachable, field, link: kind(el) === 'link', what: kind(el) + (label(el) ? ' “' + label(el) + '”' : ''), disabled: !!el.disabled || el.getAttribute('aria-disabled') === 'true', readonly: !!el.readOnly };
"#;

const CLICK: &str = r#"
const el = byRef(ARGS.ref);
if (!el) return { missing: true };
if (el.focus) el.focus({ preventScroll: true });
el.click();
return {};
"#;

/// The ids of the workspace's web tabs.
fn web_tab_ids(call: &Call, cx: &App) -> Vec<String> {
    crate::workspace::for_chat(call.chat.as_deref(), cx)
        .map(|(ws, _)| ws.read(cx).tab_infos(cx).into_iter().filter(|t| t.kind == "browser").map(|t| t.id).collect())
        .unwrap_or_default()
}

/// What a click or key did: a navigation, a new tab, or nothing visible.
async fn aftermath(call: &Call, tab: &WebTab, before: &Shown, tabs_before: &[String], cx: &mut AsyncApp) -> String {
    let settled = settle(&tab.pane, Some(&before.url), NAVIGATION_GRACE, cx).await;
    let now = cx.update(|cx| shown(&tab.pane, cx));
    let opened: Vec<String> = cx.update(|cx| web_tab_ids(call, cx)).into_iter().filter(|id| !tabs_before.contains(id)).collect();
    let mut out = match settled {
        Settled::Unchanged => format!(
            "No navigation: the tab still shows {}. page_elements, find_in_page or view_web_page show what changed on the page.",
            heading(&tab.id, &now)
        ),
        settled => {
            human::loaded(call.chat.as_deref(), &now.url);
            format!("The tab went to {}{}.", heading(&tab.id, &now), settled_note(settled))
        }
    };
    if !opened.is_empty() {
        out.push_str(&format!(" It opened a new tab: [{}].", opened.join("], [")));
    }
    out
}

fn ref_arg(call: &Call) -> Result<Ref, String> {
    frames::ref_of(call)?.ok_or_else(|| "Give `ref`: an element's ref from page_elements.".into())
}

fn missing(reference: impl std::fmt::Display, id: &str, shown: &Shown) -> String {
    format!(
        "There is no element [{reference}] on {} now (refs end when the page navigates or reloads); call page_elements again.",
        heading(id, shown)
    )
}

/// Finds `reference`'s element for a press (`LOCATE`, scrolling it into
/// view), placing a frame's element in the page: the script's answer, and
/// where a real press goes (page points, zoom applied) when one can reach
/// it (the tab on screen, nothing covering it).
async fn locate(tab: &WebTab, reference: &Ref, cx: &mut AsyncApp) -> Result<(Value, Option<(f32, f32)>), String> {
    let frame = reference.frame.clone();
    let located = cx.update(|cx| evaluate_json_in(&tab.pane, frame.as_deref(), page_script(LOCATE, &json!({ "ref": reference.n })), cx));
    let mut found = located.await?;
    if found["missing"] == true {
        return Ok((found, None));
    }
    // A cross-origin frame doesn't know where it is: the main frame's
    // <iframe> showing it does.
    if found["framed"] == false
        && let Some(frame) = &frame
    {
        let url = cx.update(|cx| frames::child_frames(&tab.pane, cx)).into_iter().find(|f| f.id == *frame).map(|f| f.url);
        let boxed = match url {
            Some(url) => cx
                .update(|cx| {
                    evaluate_json(&tab.pane, page_script(frames::FRAME_BOX, &json!({ "url": url, "x": found["fx"], "y": found["fy"] })), cx)
                })
                .await
                .ok(),
            None => None,
        };
        match boxed.filter(|b| b["found"] == true) {
            Some(b) => {
                found["x"] = b["x"].clone();
                found["y"] = b["y"].clone();
                found["reachable"] = json!(found["reachable"] == true && b["reachable"] == true);
            }
            None => found["reachable"] = json!(false),
        }
    }
    // Off screen too (a tab of the chat's opened behind the user's).
    let live = cx.update(|cx| tab.pane.read(cx).takes_real_input());
    let zoom = cx.update(|cx| tab.pane.read(cx).page().map(|page| page.zoom() as f32));
    // Page coordinates are CSS pixels scaled by the page's zoom.
    let at = match (found["reachable"] == true && live, zoom, found["x"].as_f64(), found["y"].as_f64()) {
        (true, Some(zoom), Some(x), Some(y)) => Some((x as f32 * zoom, y as f32 * zoom)),
        _ => None,
    };
    Ok((found, at))
}

fn click_on_page(call: Call, cx: &mut App) -> Task<ToolResult> {
    let tab = match acting_tab(&call, cx) {
        Ok(tab) => tab,
        Err(error) => return super::ready(Err(error)),
    };
    let reference = match ref_arg(&call) {
        Ok(reference) => reference,
        Err(error) => return super::ready(Err(error)),
    };
    let frame = reference.frame.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let before = cx.update(|cx| shown(&tab.pane, cx));
        let tabs_before = cx.update(|cx| web_tab_ids(&call, cx));
        let (found, at) = match locate(&tab, &reference, cx).await {
            Ok(found) => found,
            Err(error) => return ToolResult::failed(error),
        };
        if found["missing"] == true {
            return ToolResult::failed(missing(&reference, &tab.id, &before));
        }
        let what = found["what"].as_str().unwrap_or("element").to_owned();
        if found["disabled"] == true {
            return ToolResult::failed(format!("[{reference}] {what} is disabled; the page may need something else first."));
        }
        // A link loads a page: at a person's pace after the last load there.
        if found["link"] == true {
            human::before_load(call.chat.as_deref(), &before.url, cx).await;
        }
        let live = cx.update(|cx| tab.pane.read(cx).takes_real_input());
        let page = cx.update(|cx| tab.pane.read(cx).page());
        let how = match (at, page) {
            (Some((x, y)), Some(page)) => {
                // The pointer travels there, then presses (`human::click`).
                human::click(&tab.id, &page, x, y, cx).await;
                "a real click"
            }
            _ => {
                let clicked =
                    cx.update(|cx| evaluate_json_in(&tab.pane, frame.as_deref(), page_script(CLICK, &json!({ "ref": reference.n })), cx));
                match clicked.await {
                    Ok(answer) if answer["missing"] == true => return ToolResult::failed(missing(&reference, &tab.id, &before)),
                    Ok(_) => {
                        if live {
                            "covered by something else on the page, so clicked directly"
                        } else {
                            "the tab's page isn't laid out yet, so clicked directly"
                        }
                    }
                    Err(error) => return ToolResult::failed(error),
                }
            }
        };
        human::pause(human::timing().after, cx).await;
        let after = aftermath(&call, &tab, &before, &tabs_before, cx).await;
        let after = format!("{after}{}", wait::after(&call, &tab, cx).await);
        ToolResult::ok(format!("Clicked [{reference}] {what} ({how}). {after}"))
    })
}

const TYPE: &str = r#"
const el = byRef(ARGS.ref);
if (!el) return { missing: true };
const what = kind(el) + (label(el) ? ' “' + label(el) + '”' : '');
if (el.disabled || el.readOnly) return { error: what + ' is ' + (el.disabled ? 'disabled' : 'read-only') + '.' };
el.scrollIntoView({ block: 'center', behavior: 'instant' });
if (el.focus) el.focus({ preventScroll: true });
const text = String(ARGS.text);
let value = '';
if (el.tagName === 'SELECT') {
  const want = text.trim().toLowerCase(), options = Array.from(el.options);
  const option = options.find((o) => o.text.trim().toLowerCase() === want || o.value.toLowerCase() === want) || options.find((o) => o.text.toLowerCase().includes(want));
  if (!option) return { error: what + ' has no option “' + text + '”; its options: ' + options.slice(0, 40).map((o) => clean(o.text, 40)).join(' | ') };
  el.value = option.value;
  el.dispatchEvent(new Event('input', { bubbles: true }));
  el.dispatchEvent(new Event('change', { bubbles: true }));
  value = clean(option.text, 80);
} else if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA') {
  if (['checkbox', 'radio', 'file', 'submit', 'button', 'image', 'reset', 'range', 'color'].includes(el.type)) return { error: what + ' takes no text; click_on_page clicks it.' };
  const proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, ARGS.append ? el.value + text : text);
  el.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertText', data: text }));
  el.dispatchEvent(new Event('change', { bubbles: true }));
  value = el.type === 'password' ? '••••' : clean(el.value, 200);
} else if (el.isContentEditable) {
  const selection = getSelection(), range = document.createRange();
  range.selectNodeContents(el);
  if (ARGS.append) range.collapse(false);
  selection.removeAllRanges(); selection.addRange(range);
  if (!document.execCommand('insertText', false, text)) {
    if (ARGS.append) el.append(text); else el.textContent = text;
    el.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertText', data: text }));
  }
  value = clean(el.innerText, 200);
} else return { error: what + " isn't a text field; page_elements lists the fields." };
let submitted = '';
if (ARGS.submit) {
  const key = (type) => el.dispatchEvent(new KeyboardEvent(type, { key: 'Enter', code: 'Enter', keyCode: 13, which: 13, bubbles: true, cancelable: true }));
  const go = key('keydown'); key('keypress'); key('keyup');
  const form = el.form || el.closest('form');
  if (go && form && el.tagName !== 'TEXTAREA') { if (form.requestSubmit) form.requestSubmit(); else form.submit(); submitted = 'form'; }
  else submitted = 'enter';
}
return { what, value, submitted };
"#;

/// How `type_on_page` puts text in.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// Key by key, as real key presses (`human::type_text`).
    Keys,
    /// Long text as typed text in chunks, as a paste goes in.
    Paste,
    /// The field's value set by the page's script, with the input and
    /// change events (`TYPE`): select menus, and tabs not on screen.
    Fill,
}

/// How text goes in: key by key when the page takes real input (a real
/// click into the field first; `BrowserPane::takes_real_input`, on screen
/// or not), long text (over `human::LONG_TEXT` characters) as a paste,
/// filled in when it doesn't yet. `real_keys` true types keys regardless;
/// false always fills in.
fn way(real_keys: Option<bool>, live: bool, has_page: bool, long: bool) -> Way {
    if real_keys == Some(false) || !has_page || (real_keys.is_none() && !live) {
        Way::Fill
    } else if long {
        Way::Paste
    } else {
        Way::Keys
    }
}

fn type_on_page(call: Call, cx: &mut App) -> Task<ToolResult> {
    let tab = match acting_tab(&call, cx) {
        Ok(tab) => tab,
        Err(error) => return super::ready(Err(error)),
    };
    let reference = match ref_arg(&call) {
        Ok(reference) => reference,
        Err(error) => return super::ready(Err(error)),
    };
    let Some(text) = call.args.get("text").and_then(Value::as_str).map(str::to_owned) else {
        return super::ready(Err("Give `text`: what to type (or the option to choose).".into()));
    };
    let (submit, append) = (call.args.flag("submit"), call.args.flag("append"));
    let real_keys = call.args.get("real_keys").and_then(Value::as_bool);
    let live = tab.pane.read(cx).takes_real_input();
    let chosen = way(real_keys, live, tab.pane.read(cx).page().is_some(), text.chars().count() > human::LONG_TEXT);
    let frame = reference.frame.clone();
    let before = shown(&tab.pane, cx);
    let tabs_before = web_tab_ids(&call, cx);
    cx.spawn(async move |cx: &mut AsyncApp| {
        let mut way = chosen;
        let mut answer = Value::Null;
        if way != Way::Fill {
            let (found, at) = match locate(&tab, &reference, cx).await {
                Ok(found) => found,
                Err(error) => return ToolResult::failed(error),
            };
            if found["missing"] == true {
                return ToolResult::failed(missing(&reference, &tab.id, &before));
            }
            // A select menu chooses an option; what isn't a text field gets
            // the script's answer saying so.
            if !matches!(found["field"].as_str(), Some("line" | "multiline")) {
                way = Way::Fill;
            } else {
                if found["disabled"] == true || found["readonly"] == true {
                    return ToolResult::failed(format!(
                        "[{reference}] {} is disabled or read-only.",
                        found["what"].as_str().unwrap_or("field")
                    ));
                }
                // Into the field as a person goes: a click, then what is
                // replaced selected (or the caret at the end), then the keys.
                let page = cx.update(|cx| tab.pane.read(cx).page());
                if let (Some((x, y)), Some(page)) = (at, page) {
                    human::click(&tab.id, &page, x, y, cx).await;
                }
                if let Err(error) = keys::focus(&tab, &reference, Some(append), cx).await {
                    return ToolResult::failed(error);
                }
                human::pause(human::timing().key_gap, cx).await;
                match way {
                    Way::Paste => human::paste_text(&tab, &text, cx).await,
                    _ => human::type_text(&tab, &text, found["field"] == "multiline", cx).await,
                }
                human::pause(human::timing().after, cx).await;
                let read = cx.update(|cx| {
                    evaluate_json_in(&tab.pane, frame.as_deref(), page_script(keys::VALUE, &json!({ "ref": reference.n })), cx)
                });
                answer = match read.await {
                    Ok(answer) => answer,
                    Err(error) => return ToolResult::failed(error),
                };
            }
        }
        // With real input, Enter is a real key press (pages see a trusted
        // event); otherwise the page's script sends one and submits the form.
        let real_enter = submit && (live || way != Way::Fill);
        if way == Way::Fill {
            if submit && !real_enter {
                human::before_load(call.chat.as_deref(), &before.url, cx).await;
            }
            let args = json!({ "ref": reference.n, "text": text, "append": append, "submit": submit && !real_enter });
            let typed = cx.update(|cx| evaluate_json_in(&tab.pane, frame.as_deref(), page_script(TYPE, &args), cx));
            answer = match typed.await {
                Ok(answer) => answer,
                Err(error) => return ToolResult::failed(error),
            };
        }
        if answer["missing"] == true {
            return ToolResult::failed(missing(&reference, &tab.id, &before));
        }
        if let Some(error) = answer["error"].as_str() {
            return ToolResult::failed(format!("[{reference}] {error}"));
        }
        let what = answer["what"].as_str().unwrap_or("field");
        let how = match way {
            Way::Keys => " (typed key by key)",
            Way::Paste => " (put in as typed text, as a paste)",
            Way::Fill if real_keys == Some(false) => " (filled in)",
            Way::Fill if !live => " (filled in: the tab's page isn't laid out yet)",
            Way::Fill => "",
        };
        let mut out = format!("Typed into [{reference}] {what}{how}: it now reads “{}”.", answer["value"].as_str().unwrap_or_default());
        if submit {
            if real_enter {
                human::pause(human::timing().before_enter, cx).await;
                human::before_load(call.chat.as_deref(), &before.url, cx).await;
                let enter = Keystroke { key: "enter".into(), ..Default::default() };
                cx.update(|cx| tab.pane.read(cx).press_keystroke(&enter));
                out.push_str(" Pressed Enter (a real key press). ");
            } else {
                out.push_str(if answer["submitted"] == "form" { " Pressed Enter and submitted its form. " } else { " Pressed Enter. " });
            }
            out.push_str(&aftermath(&call, &tab, &before, &tabs_before, cx).await);
        }
        out.push_str(&wait::after(&call, &tab, cx).await);
        ToolResult::ok(out)
    })
}

fn save_web_page(call: Call, cx: &mut App) -> Task<ToolResult> {
    let tab = match web_tab(&call, cx) {
        Ok(tab) => tab,
        Err(error) => return super::ready(Err(error)),
    };
    let now = shown(&tab.pane, cx);
    let saving = tab.pane.update(cx, |pane, cx| pane.save_page_as_note(cx));
    cx.background_spawn(async move {
        match saving.await {
            Ok(path) => ToolResult::ok(format!(
                "Saved {}, as the note {path} (link it as [[{}]]).",
                heading(&tab.id, &now),
                path.strip_suffix(".md").unwrap_or(&path)
            )),
            Err(error) => ToolResult::failed(error),
        }
    })
}

/// Tags as given: a list or a comma-separated string, without `#`.
fn tags_arg(args: &Args) -> Vec<String> {
    let raw: Vec<String> = match args.get("tags") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        Some(Value::String(text)) => text.split(',').map(str::to_owned).collect(),
        _ => Vec::new(),
    };
    let mut tags: Vec<String> = Vec::new();
    for tag in raw {
        let tag = tag.trim().trim_start_matches('#').trim().to_owned();
        if !tag.is_empty() && !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    tags
}

fn add_bookmark(call: Call, cx: &mut App) -> Task<ToolResult> {
    let (url, title) = match call.args.text("url") {
        Some(url) => (url, call.args.text("title").unwrap_or_default()),
        None => match web_tab(&call, cx) {
            Ok(tab) => {
                let now = shown(&tab.pane, cx);
                (now.url, call.args.text("title").unwrap_or(now.title))
            }
            Err(error) => return super::ready(Err(error)),
        },
    };
    if !browser_data::url::is_web(&url) {
        return super::ready(Err(format!("{url} isn't a web page; only http and https addresses are bookmarked.")));
    }
    let (Some(index), Some(root)) = (crate::browsing::notes::index(), crate::browsing::notes::root()) else {
        return super::ready(Err("Bookmarks aren't loaded yet; try again in a moment.".into()));
    };
    let tags = tags_arg(&call.args);
    super::background(cx, move || {
        let _lock = crate::browsing::notes::write_lock().lock();
        let (note, added) = match index.notes_for(&url).into_iter().next() {
            Some(note) => (note, false),
            None => {
                let title = if title.is_empty() || title == url { browser_data::url::host(&url) } else { title };
                (crate::browsing::notes::create(&url, &title)?, true)
            }
        };
        let mut all = note.tags.clone();
        let new: Vec<String> = tags.into_iter().filter(|t| !all.iter().any(|x| x.eq_ignore_ascii_case(t))).collect();
        all.extend(new.iter().cloned());
        let path =
            if new.is_empty() { note.path.clone() } else { crate::browsing::notes::edit(&root, &note, &note.title, note.folder(), &all)? };
        let link = path.strip_suffix(".md").unwrap_or(&path).to_owned();
        let tagged = if new.is_empty() {
            String::new()
        } else {
            format!(", tagged {}", new.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" "))
        };
        Ok(if added {
            format!("Bookmarked {url} as the note [[{link}]]{tagged}.")
        } else {
            format!("{url} was bookmarked already, as [[{link}]]{tagged}.")
        })
    })
}

// ---- the catalogue ----

fn running(running: bool, now: &str, done: &str) -> String {
    (if running { now } else { done }).to_owned()
}

fn on_tab(args: &Args) -> String {
    args.text("tab").map(|t| format!(" in {}", short_url(&t))).unwrap_or_default()
}

/// A call's `ref`, for its work-log title.
fn ref_title(args: &Args) -> String {
    args.get("ref").and_then(|r| frames::parse_ref(r).ok()).map(|r| r.to_string()).unwrap_or_else(|| "?".into())
}

fn tab_arg() -> Value {
    string(
        "The web tab: its id from list_tabs, or the address it shows. Default: the focused web tab, else the one viewed last (for clicking, typing, scrolling and navigating: this chat's own or granted tab first).",
    )
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "browse",
            category: Category::Web,
            effect: Effect::Shows,
            description: "Open a web page in the app's browser, where the user is signed in to their sites, in a new tab behind the user's tabs (it never takes them from what they're viewing; with no web page open, a pane beside the chat), and read it. `url` is a web address or search words (searched with the user's search engine). Waits for the page to load (up to 20 s), then gives its title, address, tab id and readable content as Markdown (a long page's rest through read_tab with the tab and `offset`). Pass `tab` to load it in an open web tab instead of a new one, and `wait_for` to wait for text a page fills in after loading. Then page_links, find_in_page, page_elements, click_on_page and type_on_page work in that tab.",
            schema: || {
                (
                    json!({ "url": string("A web address, or words to search for."), "tab": string("Load it in this open web tab (its id from list_tabs, or the address it shows) instead of a new tab."), "wait_for": wait::wait_for_arg() }),
                    &["url"],
                )
            },
            title: |args, now| match args.text("url") {
                Some(url) if !is_address(&url) => format!("{} the web for “{url}”", if now { "Searching" } else { "Searched" }),
                url => format!("{} {}", if now { "Browsing" } else { "Browsed" }, short_url(&url.unwrap_or_default())),
            },
            run: browse,
        },
        Tool {
            name: "navigate_tab",
            category: Category::Web,
            effect: Effect::Shows,
            description: "Move a web tab: `action` back, forward or reload, or go to `url` (an address or search words). Waits for the page to load and gives its new title and address; read_tab reads it.",
            schema: || {
                (
                    json!({ "tab": tab_arg(), "action": { "type": "string", "enum": ["back", "forward", "reload", "go"], "description": "What to do; `go` (the default with `url`) loads `url`." }, "url": string("Where to go: a web address or search words."), "wait_for": wait::wait_for_arg() }),
                    &[],
                )
            },
            title: |args, now| match args.show("action").as_str() {
                "back" => running(now, "Going back", "Went back"),
                "forward" => running(now, "Going forward", "Went forward"),
                "reload" => running(now, "Reloading the page", "Reloaded the page"),
                _ => format!("{} {}", if now { "Going to" } else { "Went to" }, short_url(&args.show("url"))),
            },
            run: navigate_tab,
        },
        Tool {
            name: "page_links",
            category: Category::Web,
            effect: Effect::Reads,
            description: "The links on a web tab (frames inside it too): each link's text and full address, once per address, in page order. `query` keeps those whose text or address holds all its words. Use it to find where to go next (then browse, or click_on_page via page_elements).",
            schema: || {
                (
                    json!({ "tab": tab_arg(), "query": string("Words the link's text or address must hold."), "limit": integer("At most this many (default 100).", 1) }),
                    &[],
                )
            },
            title: |args, now| match args.text("query") {
                Some(q) => format!("{} links to “{q}”{}", if now { "Looking for" } else { "Looked for" }, on_tab(args)),
                None => format!("{}{}", running(now, "Listing the page's links", "Listed the page's links"), on_tab(args)),
            },
            run: page_links,
        },
        Tool {
            name: "find_in_page",
            category: Category::Web,
            effect: Effect::Reads,
            description: "Find text on a web tab as it is rendered (its visible text, frames inside it too, ignoring case): each match with the words around it. Quicker than reading the whole page to locate something; scroll_page with `text` then shows it to the user.",
            schema: || {
                (
                    json!({ "tab": tab_arg(), "query": string("The text to find."), "context": integer("Characters shown each side of a match (default 120).", 0), "limit": integer("At most this many matches (default 20).", 1) }),
                    &["query"],
                )
            },
            title: |args, now| format!("{} the page for “{}”", if now { "Searching" } else { "Searched" }, args.show("query")),
            run: find_in_page,
        },
        Tool {
            name: "page_elements",
            category: Category::Web,
            effect: Effect::Reads,
            description: "The interactive elements on a web tab (links, buttons, text fields, checkboxes, select menus, editable areas) that are rendered, in page order, then those inside its frames (iframes, refs like f7:14): each with a ref, its kind, label, and its value, placeholder or options, and whether it is out of view. click_on_page, type_on_page, press_key and scroll_page take these refs; refs end when the page navigates or reloads, so list again after. `query` keeps those whose label, kind, address or value holds all its words.",
            schema: || {
                (
                    json!({ "tab": tab_arg(), "query": string("Words the element's label, kind, address or value must hold."), "limit": integer("At most this many (default 150).", 1) }),
                    &[],
                )
            },
            title: |args, now| {
                format!("{}{}", running(now, "Looking over the page's controls", "Looked over the page's controls"), on_tab(args))
            },
            run: page_elements,
        },
        Tool {
            name: "view_web_page",
            category: Category::Web,
            effect: Effect::Reads,
            description: "A picture of what a web tab shows now: the part of the page in view, as on screen, up to 1600 px wide. Use it when layout, images, charts or what a click did matter; scroll_page moves the view. `save` keeps the picture with the chat and gives the Markdown that shows it to the user in your reply.",
            schema: || {
                (
                    json!({ "tab": tab_arg(), "save": boolean("Also keep the picture with this chat, to show the user in your reply (the answer gives the Markdown).") }),
                    &[],
                )
            },
            title: |args, now| format!("{}{}", running(now, "Looking at the page", "Looked at the page"), on_tab(args)),
            run: view_web_page,
        },
        Tool {
            name: "scroll_page",
            category: Category::Web,
            effect: Effect::Shows,
            description: "Scroll a web tab to show the user something: `to` top, bottom, up or down (`pages` screens at a time, default 1), or to an element (`ref` from page_elements), or to the first place `text` appears (in the middle of the view). Gives where the view is afterwards.",
            schema: || {
                (
                    json!({ "tab": tab_arg(), "to": { "type": "string", "enum": ["top", "bottom", "up", "down"], "description": "Where to scroll (default down)." }, "pages": integer("Screens to scroll up or down (default 1).", 1), "ref": frames::ref_schema("An element to scroll to"), "text": string("Text to scroll to.") }),
                    &[],
                )
            },
            title: |args, now| {
                let what = if let Some(text) = args.text("text") {
                    format!(" to “{text}”")
                } else if args.get("ref").is_some() {
                    String::new()
                } else {
                    args.text("to")
                        .map(|t| if t == "top" || t == "bottom" { format!(" to the {t}") } else { format!(" {t}") })
                        .unwrap_or_default()
                };
                format!("{}{what}", running(now, "Scrolling the page", "Scrolled the page"))
            },
            run: scroll_page,
        },
        Tool {
            name: "web_downloads",
            category: Category::Web,
            effect: Effect::Reads,
            description: "The files the app's browser downloaded since the app started, newest first: name, progress or state, where each was saved, and the address it came from. To get a file into the vault, use download_file.",
            schema: || (json!({ "limit": integer("At most this many (default 30).", 1) }), &[]),
            title: |_, now| running(now, "Checking downloads", "Checked downloads"),
            run: web_downloads,
        },
        Tool {
            name: "click_on_page",
            category: Category::Web,
            effect: Effect::Changes,
            description: "Click an element on a web tab (in a frame too) by its ref from page_elements, as the user would (a real click when the tab is on screen and nothing covers the element). Waits for any navigation (and `wait_for` text), then says where the tab is and whether a new tab opened. It acts on the website as the user, with their sign-ins: click only what the user asked for or clearly expects, and ask before anything that buys, sends, posts, deletes or changes an account.",
            schema: || (json!({ "tab": tab_arg(), "ref": frames::ref_schema("The element"), "wait_for": wait::wait_for_arg() }), &["ref"]),
            title: |args, now| format!("{} element {} on the page", if now { "Clicking" } else { "Clicked" }, ref_title(args)),
            run: click_on_page,
        },
        Tool {
            name: "type_on_page",
            category: Category::Web,
            effect: Effect::Changes,
            description: "Fill a text field, text area or editable area on a web tab by its ref from page_elements (replacing its text, or adding to it with `append`), or choose a select menu's option by its text. When the tab is on screen it types as a person does: a real click into the field, then the text key by key (long text, over 500 characters, goes in as a paste); otherwise the field is filled in. `submit` presses Enter (a real key press when the tab is on screen), submitting the field's form, and waits for any navigation. It acts on the website as the user: never enter passwords, payment or personal details unless the user gave them for this, and ask before submitting anything that sends, posts or buys.",
            schema: || {
                (
                    json!({ "tab": tab_arg(), "ref": frames::ref_schema("The field"), "text": string("The text to put in, or the option to choose."), "append": boolean("Add to the field's text instead of replacing it."), "submit": boolean("Press Enter afterwards (submits the form)."), "real_keys": boolean("true: type key by key even before the page is laid out; false: fill the field in rather than typing (faster, but some editors ignore it). Default: key by key, on screen or not."), "wait_for": wait::wait_for_arg() }),
                    &["ref", "text"],
                )
            },
            title: |args, now| format!("{} into element {} on the page", if now { "Typing" } else { "Typed" }, ref_title(args)),
            run: type_on_page,
        },
        keys::tool(),
        wait::tool(),
        dialogs::tool(),
        download::tool(),
        Tool {
            name: "save_web_page",
            category: Category::Web,
            effect: Effect::Changes,
            description: "Save a web tab's page as a Markdown note in the vault, as the browser's Save page button does: its readable content, with the address, author and date in its properties (images downloaded when the user's settings say so). Gives the note's path; a page saved already gives its note.",
            schema: || (json!({ "tab": tab_arg() }), &[]),
            title: |_, now| running(now, "Saving the page as a note", "Saved the page as a note"),
            run: save_web_page,
        },
        Tool {
            name: "add_bookmark",
            category: Category::Web,
            effect: Effect::Changes,
            description: "Bookmark a web page as the browser's star does: a bookmark note in the user's bookmarks folder with the address in its properties. Bookmarks a web tab's page (default: the focused web tab), or `url` with an optional `title`; `tags` are added to the note. A page bookmarked already keeps its note and gets the tags.",
            schema: || {
                (
                    json!({ "tab": tab_arg(), "url": string("An http(s) address to bookmark instead of a tab's page."), "title": string("The bookmark's name (default: the page's title)."), "tags": { "type": "array", "items": { "type": "string" }, "description": "Tags to add, without #." } }),
                    &[],
                )
            },
            title: |args, now| {
                format!(
                    "{} {}",
                    if now { "Bookmarking" } else { "Bookmarked" },
                    args.text("url").map(|u| short_url(&u)).unwrap_or_else(|| "the page".into())
                )
            },
            run: add_bookmark,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    // gpui_kit's glob brings its own `test` attribute.
    use core::prelude::v1::test;

    #[test]
    fn matches_come_with_their_context() {
        let text = "Rust is fast.\n\nWriting   Rust is fun; rust everywhere.";
        let (found, total) = find_matches(text, "RUST", 8, 2);
        assert_eq!(total, 3);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0], (0, "**Rust** is fast…".to_owned()));
        // Whitespace runs (line breaks too) read as one space.
        assert_eq!(found[1], (25, "…iting **Rust** is fun;…".to_owned()));
        assert_eq!(find_matches(text, "  ", 8, 2).1, 0);
        // Characters, not bytes: an accented match keeps its offset.
        let (found, _) = find_matches("Café au lait, CAFÉ noir", "café", 3, 5);
        assert_eq!(found.iter().map(|(at, _)| *at).collect::<Vec<_>>(), [0, 14]);
    }

    #[test]
    fn links_filter_by_every_word() {
        let links = vec![
            Link { text: "Rust book".into(), href: "https://doc.rust-lang.org/book/".into() },
            Link { text: "Home".into(), href: "https://example.com/".into() },
            Link { text: String::new(), href: "https://rust-lang.org/learn".into() },
        ];
        let (kept, total) = filter_links(links, "rust learn", 10);
        assert_eq!(total, 1);
        assert_eq!(kept[0].href, "https://rust-lang.org/learn");
    }

    #[test]
    fn elements_read_as_one_line_each() {
        let element: Element = serde_json::from_value(json!({ "ref": 4, "kind": "textbox", "label": "Email", "type": "email", "value": "a@b.c", "placeholder": "you@example.com", "off": true })).unwrap();
        assert_eq!(element.line(), "[4] textbox (email) “Email” = “a@b.c”, placeholder “you@example.com”, out of view");
        let select: Element =
            serde_json::from_value(json!({ "ref": 9, "kind": "select", "label": "Size", "value": "M", "options": ["S", "M", "L"] }))
                .unwrap();
        assert_eq!(select.line(), "[9] select “Size” = “M”, options: S | M | L");
        assert!(select.matches(&["size".into(), "l".into()]) && !select.matches(&["xl".into()]));
    }

    #[test]
    fn arguments_and_titles_read_well() {
        assert!(is_address("example.com/page") && is_address("http://127.0.0.1:8080/") && !is_address("rust borrow checker"));
        assert_eq!(short_url("https://www.example.com/a/b/"), "example.com/a/b");
        assert_eq!(short_url("rust borrow checker"), "“rust borrow checker”");
        assert_eq!(tags_arg(&Args::from_value(&json!({ "tags": "#rust, reading ,rust" }))), ["rust", "reading"]);
        assert_eq!(tags_arg(&Args::from_value(&json!({ "tags": ["a", "#b"] }))), ["a", "b"]);
        let browse = super::super::find("browse").unwrap();
        assert_eq!(
            (browse.title)(&Args::from_value(&json!({ "url": "rust borrow checker" })), true),
            "Searching the web for “rust borrow checker”"
        );
        assert_eq!((browse.title)(&Args::from_value(&json!({ "url": "https://example.com/" })), false), "Browsed example.com");
        let scroll = super::super::find("scroll_page").unwrap();
        assert_eq!((scroll.title)(&Args::from_value(&json!({ "to": "bottom" })), false), "Scrolled the page to the bottom");
        assert_eq!(position(0., 900., 900.), "the whole page is in view");
        assert_eq!(position(2100., 900., 3000.), "at the bottom, showing 2100–3000 of 3000 px (100% down)");
    }

    #[test]
    fn the_page_script_carries_its_arguments() {
        let script = page_script("return ARGS.ref;", &json!({ "ref": 3, "text": "it's \"quoted\"" }));
        assert!(
            script.starts_with("(() => {")
                && script.contains(r#"const ARGS = {"ref":3,"text":"it's \"quoted\""};"#)
                && script.contains("const byRef")
        );
        assert_eq!(size(1536), "2 KB");
        assert_eq!(size(5 * 1024 * 1024), "5.0 MB");
    }
}
