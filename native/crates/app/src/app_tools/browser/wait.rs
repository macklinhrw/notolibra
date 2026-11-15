//! Waiting for a page (`wait_for_page`, and `wait_for` on the tools that
//! navigate or click): until text appears in its rendered text (child
//! frames too, ignoring case), an interactive element matching a query
//! exists, its address holds a string, or it has loaded. The page is looked
//! at every `POLL` (the engine's isolated-world scripts can't await a
//! promise, so there is no observer to wait on); a dialog stops the wait.

use super::frames::{FrameAnswer, evaluate_everywhere, frame_label};
use super::*;

/// The default wait and the longest.
pub(super) const DEFAULT: Duration = Duration::from_secs(10);
const LONGEST: Duration = Duration::from_secs(60);
/// How often the page is looked at.
const POLL: Duration = Duration::from_millis(250);

/// What to wait for; every condition given must hold.
#[derive(Clone, Debug, Default)]
pub(super) struct Wanted {
    pub text: Option<String>,
    pub query: Option<String>,
    pub url: Option<String>,
    pub loaded: bool,
}

impl Wanted {
    fn needs_script(&self) -> bool {
        self.text.is_some() || self.query.is_some()
    }

    /// The conditions, in words.
    fn said(&self) -> String {
        let mut parts = Vec::new();
        if let Some(text) = &self.text {
            parts.push(format!("“{text}” to appear"));
        }
        if let Some(query) = &self.query {
            parts.push(format!("an element matching “{query}”"));
        }
        if let Some(url) = &self.url {
            parts.push(format!("an address holding “{url}”"));
        }
        if self.loaded || parts.is_empty() {
            parts.push("the page to load".into());
        }
        parts.join(" and ")
    }
}

/// The text and elements check, run in every frame.
fn script(wanted: &Wanted) -> String {
    let body = format!(
        r#"
const out = {{ ...page() }};
if (ARGS.text) {{
  const t = document.body ? document.body.innerText : '';
  const i = t.toLowerCase().indexOf(ARGS.text.toLowerCase());
  out.found = i >= 0;
  out.snippet = i >= 0 ? clean(t.slice(Math.max(0, i - 100), i + ARGS.text.length + 100), 260) : '';
  out.seen = clean(t, 300);
}}
if (ARGS.query) out.elements = (() => {{ {ELEMENTS} }})().elements;
return out;
"#
    );
    page_script(&body, &json!({ "text": wanted.text, "query": wanted.query.is_some() }))
}

/// How the last look went.
#[derive(Default)]
struct Look {
    text: Option<String>,
    elements: Vec<String>,
    seen: String,
    held: bool,
}

fn look(wanted: &Wanted, now: &Shown, answers: Option<&[FrameAnswer]>) -> Look {
    let mut look = Look::default();
    let mut held = true;
    if let Some(url) = &wanted.url {
        held &= now.url.to_lowercase().contains(&url.to_lowercase());
    }
    if wanted.loaded || !(wanted.needs_script() || wanted.url.is_some()) {
        held &= now.has_page && !now.loading;
    }
    if let Some(answers) = answers {
        let words: Vec<String> = wanted.query.as_deref().unwrap_or_default().to_lowercase().split_whitespace().map(str::to_owned).collect();
        for answer in answers {
            let Ok(value) = &answer.answer else { continue };
            let place = answer.frame.as_ref().map(|f| format!(" (in {})", frame_label(f))).unwrap_or_default();
            if look.text.is_none() && value["found"] == true {
                look.text = Some(format!("{}{place}", value["snippet"].as_str().unwrap_or_default()));
            }
            if answer.frame.is_none() {
                look.seen = value["seen"].as_str().unwrap_or_default().to_owned();
            }
            if wanted.query.is_some() {
                let elements: Vec<Element> = serde_json::from_value(value["elements"].clone()).unwrap_or_default();
                look.elements.extend(elements.into_iter().map(|e| e.in_frame(answer.id())).filter(|e| e.matches(&words)).map(|e| e.line()));
            }
        }
        if wanted.text.is_some() {
            held &= look.text.is_some();
        }
        if wanted.query.is_some() {
            held &= !look.elements.is_empty();
        }
    }
    look.held = held;
    look
}

/// Waits for `wanted` on the tab, up to `timeout`: what matched, or what
/// was last seen (`Err`).
pub(super) async fn until(tab: &WebTab, wanted: &Wanted, timeout: Duration, cx: &mut AsyncApp) -> Result<String, String> {
    let started = Instant::now();
    let args_script = wanted.needs_script().then(|| script(wanted));
    loop {
        let now = cx.update(|cx| shown(&tab.pane, cx));
        if let Some(dialog) = cx.update(|cx| tab.pane.read(cx).pending_dialog()) {
            return Err(format!(
                "While waiting for {}, {} opened {}; its page is paused until answer_dialog answers it.",
                wanted.said(),
                heading(&tab.id, &now),
                super::dialogs::describe(&dialog)
            ));
        }
        let answers = match &args_script {
            Some(script) if now.has_page => Some(cx.update(|cx| evaluate_everywhere(&tab.pane, script.clone(), cx)).await),
            _ => None,
        };
        let now = cx.update(|cx| shown(&tab.pane, cx));
        let seen = look(wanted, &now, answers.as_deref());
        let waited = started.elapsed().as_secs_f64();
        if seen.held {
            let mut out = format!("After {waited:.1} s, {}: ", heading(&tab.id, &now));
            let mut parts = Vec::new();
            if let Some(text) = seen.text {
                parts.push(format!("“{}” appeared — {text}", wanted.text.clone().unwrap_or_default()));
            }
            if !seen.elements.is_empty() {
                let more = if seen.elements.len() > 8 { format!(" (and {} more)", seen.elements.len() - 8) } else { String::new() };
                parts.push(format!(
                    "elements matching “{}”{more}:\n{}",
                    wanted.query.clone().unwrap_or_default(),
                    seen.elements.iter().take(8).cloned().collect::<Vec<_>>().join("\n")
                ));
            }
            if let Some(url) = &wanted.url {
                parts.push(format!("the address holds “{url}”"));
            }
            if parts.is_empty() {
                parts.push("it has loaded".into());
            }
            out.push_str(&parts.join("; "));
            return Ok(out);
        }
        if started.elapsed() >= timeout {
            let state = if now.loading { "still loading" } else { "loaded" };
            let seen_text = if seen.seen.is_empty() { String::new() } else { format!(" Its text begins: “{}”", seen.seen) };
            return Err(format!(
                "Waited {:.0} s for {}: it didn't happen. The tab shows {} ({state}).{seen_text}",
                timeout.as_secs_f64(),
                wanted.said(),
                heading(&tab.id, &now)
            ));
        }
        cx.background_executor().timer(POLL).await;
    }
}

/// The `timeout_ms` argument, within the longest wait.
fn timeout_arg(call: &Call) -> Result<Duration, String> {
    Ok(call.args.int("timeout_ms", 0)?.map(|ms| Duration::from_millis(ms as u64)).unwrap_or(DEFAULT).min(LONGEST))
}

/// After a tool's action: waits for `wait_for` text, if the call gives one;
/// the line to add to its answer.
pub(super) async fn after(call: &Call, tab: &WebTab, cx: &mut AsyncApp) -> String {
    // A bot check is waited out first (or reported for the user to complete).
    let check = super::challenge::note(tab, cx).await;
    let Some(text) = call.args.text("wait_for") else { return check };
    let wanted = Wanted { text: Some(text), ..Default::default() };
    match until(tab, &wanted, DEFAULT, cx).await {
        Ok(found) => format!("{check}\n{found}"),
        Err(why) => format!("{check}\n{why}"),
    }
}

/// The schema of `wait_for`.
pub(super) fn wait_for_arg() -> Value {
    string(
        "Then wait (up to 10 s) until this text appears on the page (ignoring case); the answer says whether it did. For pages that fill in after loading.",
    )
}

fn wait_for_page(call: Call, cx: &mut App) -> Task<ToolResult> {
    let tab = match web_tab(&call, cx) {
        Ok(tab) => tab,
        Err(error) => return super::super::ready(Err(error)),
    };
    let timeout = match timeout_arg(&call) {
        Ok(timeout) => timeout,
        Err(error) => return super::super::ready(Err(error)),
    };
    let wanted = Wanted {
        text: call.args.text("text"),
        query: call.args.text("query"),
        url: call.args.text("url"),
        loaded: call.args.flag("loaded"),
    };
    cx.spawn(async move |cx: &mut AsyncApp| match until(&tab, &wanted, timeout, cx).await {
        Ok(found) => ToolResult::ok(found),
        Err(why) => ToolResult::failed(why),
    })
}

pub(super) fn tool() -> Tool {
    Tool {
        name: "wait_for_page",
        category: Category::Web,
        effect: Effect::Reads,
        description: "Wait until something holds on a web tab: `text` appears in its rendered text (ignoring case, frames included), an interactive element matching `query` exists (as page_elements matches; the answer lists them with their refs), the address holds `url`, or (`loaded`, or with nothing else given) the page has finished loading. Every condition given must hold. Waits up to `timeout_ms` (default 10000, at most 60000); then says what matched, or what the page showed when time ran out. Use it after a click or typing when the page changes by itself (search results, a sign-in, a spinner).",
        schema: || {
            (
                json!({
                    "tab": tab_arg(),
                    "text": string("Text that must appear on the page (ignoring case)."),
                    "query": string("Words an interactive element's label, kind, address or value must hold (as page_elements' query)."),
                    "url": string("Text the tab's address must hold."),
                    "loaded": boolean("Wait for the page to finish loading (the default when nothing else is given)."),
                    "timeout_ms": integer("How long to wait, in milliseconds (default 10000, at most 60000).", 100)
                }),
                &[],
            )
        },
        title: |args, now| {
            let what = args
                .text("text")
                .or_else(|| args.text("query"))
                .map(|t| format!("“{t}”"))
                .or_else(|| args.text("url").map(|u| format!("an address with “{u}”")))
                .unwrap_or_else(|| "the page to load".into());
            format!("{} {what}", if now { "Waiting for" } else { "Waited for" })
        },
        run: wait_for_page,
    }
}
